//! The whole rocket as closed solids (R7.5), on every committed project: each
//! project under `fixtures/` and `templates/` exports as one STL of closed
//! solids, checked with the product's own check, and as one 3MF of the same
//! solids; and its volume is the sum of its parts exported one by one.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rw_api::{
    ApiErrorCode, CallCtx, Command, ExportFileIn, ExportFormat, ExportInstances, ExportOut,
    ExportPlacement, Origin, Response,
};
use rw_project::testutil::TempDir;
use rw_project::{Session, SessionOptions};
use rw_solid::mesh::check::{check_closed, signed_volume};

/// Projects with no component that has a solid: the export is an error that
/// says so (an STL of no triangles is not a file a slicer takes).
const NO_SOLID: &[&str] = &["templates/empty"];

/// The whole rocket's volume against the sum of its parts. The two differ
/// only where the whole rocket gives coaxial solids one shared segment count
/// (R3.2) that a part alone does not: both are within the chord tolerance
/// of the same surfaces, a few parts in 10^5 on these projects.
const VOLUME_REL: f64 = 1.0e-4;

fn ctx() -> CallCtx {
    CallCtx {
        origin: Origin::Cli,
        thread: None,
        tool_call: None,
        label: None,
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every project under `fixtures/` and `templates/`, as `fixtures/case1`.
fn projects() -> Vec<String> {
    let mut out = Vec::new();
    for dir in ["fixtures", "templates"] {
        for e in std::fs::read_dir(root().join(dir)).unwrap() {
            let p = e.unwrap().path();
            if p.join("rocketwright.toml").is_file() {
                out.push(format!(
                    "{dir}/{}",
                    p.file_name().unwrap().to_string_lossy()
                ));
            }
        }
    }
    out.sort();
    out
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dst = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dst);
        } else {
            std::fs::copy(e.path(), &dst).unwrap();
        }
    }
}

fn export(s: &mut Session, i: ExportFileIn) -> Result<ExportOut, rw_api::ApiError> {
    match s.execute(&Command::ExportFile(i), &ctx())? {
        Response::ExportFile(o) => Ok(o),
        other => panic!("{other:?}"),
    }
}

/// The triangles of a binary STL as corner positions.
fn stl_triangles(bytes: &[u8]) -> (String, Vec<[[f32; 3]; 3]>) {
    let header = &bytes[..80];
    let end = header.iter().position(|b| *b == 0).unwrap_or(80);
    let name = String::from_utf8(header[..end].to_vec()).unwrap();
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 84 + 50 * count, "{name}: size and count agree");
    let f = |o: usize| f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let tris = (0..count)
        .map(|t| {
            let at = 84 + 50 * t + 12;
            [0, 1, 2].map(|c| [0, 1, 2].map(|a| f(at + 12 * c + 4 * a)))
        })
        .collect();
    (name, tris)
}

/// Triangles as an indexed mesh, corners at one f32 position made one
/// vertex, as a reader of the file sees them.
fn indexed(tris: &[[[f32; 3]; 3]]) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let mut at: HashMap<[u32; 3], u32> = HashMap::new();
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let triangles = tris
        .iter()
        .map(|t| {
            t.map(|p| {
                *at.entry(p.map(f32::to_bits)).or_insert_with(|| {
                    positions.push(p.map(f64::from));
                    (positions.len() - 1) as u32
                })
            })
        })
        .collect();
    (positions, triangles)
}

#[test]
fn every_project_exports_the_whole_rocket_as_closed_solids() {
    let projects = projects();
    assert!(projects.len() >= 14, "{projects:?}");
    for project in &projects {
        let d = TempDir::new("whole");
        copy_dir(&root().join(project), d.path());
        let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
        let stl = ExportFileIn {
            format: ExportFormat::Stl,
            path: Some("out/rocket.stl".into()),
            ..ExportFileIn::default()
        };

        if NO_SOLID.contains(&project.as_str()) {
            let e = export(&mut s, stl).expect_err(project);
            assert_eq!(e.code, ApiErrorCode::InvalidInput, "{project}");
            assert_eq!(
                e.message,
                "the rocket has no component with a solid to export"
            );
            assert!(e.hint.is_some());
            assert!(!d.path().join("out").exists(), "{project}: nothing written");
            continue;
        }

        let out = export(&mut s, stl).unwrap_or_else(|e| panic!("{project}: {e:?}"));
        let bytes = std::fs::read(d.path().join("out/rocket.stl")).unwrap();
        assert_eq!(out.bytes, bytes.len() as u64, "{project}");
        assert_eq!(out.files.len(), 1, "{project}");
        assert_eq!(out.files[0].path, "out/rocket.stl");
        let names: Vec<&str> = out.solids.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(
            out.files[0].solids, names,
            "{project}: the file holds every solid"
        );
        let options = out.options.as_ref().unwrap();
        assert_eq!(options.placement, ExportPlacement::Design);
        assert_eq!(options.instances, ExportInstances::All);

        // Every component either gave solids, is a cut, or is skipped with
        // a reason; every instance of each is there.
        let (model, _) = s.evaluated(None).unwrap();
        for c in &model.components {
            let solids = out
                .solids
                .iter()
                .filter(|x| x.component_ids == [c.id.clone()])
                .count();
            let skipped = out.skipped_reasons.iter().any(|x| x.id == c.id);
            assert_eq!(out.skipped.contains(&c.id), skipped, "{project}: {}", c.id);
            if c.cut {
                assert!(
                    solids == 0 && !skipped,
                    "{project}: cut {} is never listed",
                    c.id
                );
            } else if !skipped {
                let instances = c.instances.len().max(1);
                assert!(
                    solids >= instances && solids % instances == 0,
                    "{project}: {} has {instances} instances and {solids} solids",
                    c.id
                );
            }
        }

        // The file: one header, then each solid's triangles in turn, each
        // a closed solid by the product's own check, of the volume reported.
        let (header, tris) = stl_triangles(&bytes);
        assert_eq!(header, "RocketWright STL rocket (mm)", "{project}");
        let mut from = 0;
        let mut total = 0.0;
        for solid in &out.solids {
            let n = solid.triangles.unwrap() as usize;
            let (positions, triangles) = indexed(&tris[from..from + n]);
            from += n;
            check_closed(&positions, &triangles)
                .unwrap_or_else(|e| panic!("{project}: {} is not closed: {e}", solid.name));
            let volume = signed_volume(&positions, &triangles);
            assert!(
                (volume - solid.volume_mm3).abs() <= 1.0e-4 * solid.volume_mm3.abs() + 1.0e-3,
                "{project}: {} is {volume} mm^3 in the file, {} reported",
                solid.name,
                solid.volume_mm3
            );
            total += solid.volume_mm3;
        }
        assert_eq!(from, tris.len(), "{project}: no triangle outside a solid");

        // The 3MF holds the same solids, one object each, in the same frame.
        let tmf = export(
            &mut s,
            ExportFileIn {
                format: ExportFormat::ThreeMf,
                path: Some("out/rocket.3mf".into()),
                ..ExportFileIn::default()
            },
        )
        .unwrap_or_else(|e| panic!("{project} 3mf: {e:?}"));
        assert_eq!(tmf.files.len(), 1);
        assert_eq!(tmf.files[0].path, "out/rocket.3mf");
        assert_eq!(tmf.solids.len(), out.solids.len(), "{project}");
        for (a, b) in tmf.solids.iter().zip(&out.solids) {
            assert_eq!(
                (&a.name, a.volume_mm3, a.min_mm),
                (&b.name, b.volume_mm3, b.min_mm)
            );
        }

        // The sum of the parts, each exported on its own where the model
        // puts it, every instance.
        let mut ids: Vec<&str> = Vec::new();
        for id in out.solids.iter().flat_map(|x| &x.component_ids) {
            if !ids.contains(&id.as_str()) {
                ids.push(id);
            }
        }
        let mut parts = 0.0;
        for id in ids {
            let one = export(
                &mut s,
                ExportFileIn {
                    format: ExportFormat::Stl,
                    components: vec![id.to_string()],
                    placement: Some(ExportPlacement::Design),
                    instances: Some(ExportInstances::All),
                    dry_run: true,
                    ..ExportFileIn::default()
                },
            )
            .unwrap_or_else(|e| panic!("{project} part {id}: {e:?}"));
            parts += one.solids.iter().map(|x| x.volume_mm3).sum::<f64>();
        }
        assert!(
            (total - parts).abs() <= VOLUME_REL * parts,
            "{project}: the rocket is {total} mm^3, its parts {parts} mm^3"
        );
    }
}
