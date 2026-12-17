//! Part export through a session, on a copy of `fixtures/printable-kit`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use rw_api::{CallCtx, Command, Origin, Response};

use super::*;
use crate::testutil::TempDir;
use crate::{History, Session, SessionOptions};

thread_local! {
    /// The solid whose evaluation panics, standing in for the kernel (R4.6).
    static PANIC_IN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Called where the kernel is: panics for the solid a test has named.
pub(super) fn kernel_hook(solid: &str) {
    let hit = PANIC_IN.with(|p| p.borrow().as_deref() == Some(solid));
    assert!(!hit, "injected kernel panic in {solid}");
}

fn panic_in(solid: Option<&str>) {
    PANIC_IN.with(|p| *p.borrow_mut() = solid.map(String::from));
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

/// A temp copy of the printable kit.
fn kit(tag: &str) -> TempDir {
    let d = TempDir::new(tag);
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/printable-kit");
    copy_dir(&from, d.path());
    d
}

fn ctx() -> CallCtx {
    CallCtx {
        origin: Origin::Cli,
        thread: None,
        tool_call: None,
        label: None,
    }
}

fn stl_of(id: &str, path: Option<&str>) -> ExportFileIn {
    ExportFileIn {
        format: ExportFormat::Stl,
        path: path.map(String::from),
        components: vec![id.into()],
        ..ExportFileIn::default()
    }
}

fn export(s: &mut Session, i: ExportFileIn) -> Result<ExportOut, ApiError> {
    match s.execute(&Command::ExportFile(i), &ctx())? {
        Response::ExportFile(o) => Ok(o),
        other => panic!("{other:?}"),
    }
}

/// Every file under `root`, `.rw/` included, with its bytes.
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else if !p.ends_with(".rw/lock") {
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                out.insert(rel, std::fs::read(&p).unwrap_or_default());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn steps(root: &Path) -> usize {
    History::open(root).unwrap().steps().unwrap().len()
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

/// R6.1, R7.2: one id to STL writes the file and describes it in full.
#[test]
fn export_parts_writes_one_kit_fin_and_reports_it() {
    let d = kit("ep-fin");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let o = export(&mut s, stl_of("fins", Some("out/fins.stl"))).unwrap();

    let bytes = std::fs::read(d.path().join("out/fins.stl")).unwrap();
    // 80-byte header, a count, 28 triangles of 50 bytes.
    assert_eq!(bytes.len(), 84 + 28 * 50);
    assert!(bytes.starts_with(b"RocketWright STL fins (mm)"));
    assert_eq!(o.path, "out/fins.stl");
    assert_eq!(o.bytes, bytes.len() as u64);
    assert_eq!(o.sha256, sha256_hex(&bytes));
    assert!(!o.dry_run);
    assert!(o.skipped.is_empty() && o.approximated.is_empty() && o.diagnostics.is_empty());

    assert_eq!(o.files.len(), 1);
    let f = &o.files[0];
    assert_eq!(
        (f.path.as_str(), f.bytes, f.sha256.as_str()),
        ("out/fins.stl", o.bytes, o.sha256.as_str())
    );
    assert_eq!(f.component_ids, ["fins"]);
    assert_eq!(f.solids, ["fins"]);
    assert!(f.entities.is_empty());

    assert_eq!(o.solids.len(), 1);
    let solid = &o.solids[0];
    assert_eq!(solid.name, "fins");
    assert_eq!(solid.component_ids, ["fins"]);
    assert_eq!(solid.instance, None);
    // R8's table: the fin lies flat, 100 x 84 x 3 mm, on z = 0 and centred.
    assert_eq!(solid.size_mm, [100.0, 84.0, 3.0]);
    assert_eq!(solid.min_mm, [-50.0, -42.0, 0.0]);
    assert_eq!(solid.max_mm, [50.0, 42.0, 3.0]);
    assert_eq!(solid.volume_mm3, 17_520.0);
    assert_eq!(solid.parts, 1);
    assert_eq!(solid.triangles, Some(28));
    assert_eq!((solid.cuts, solid.tab_slots), (0, 0));
    assert_eq!(solid.faces, None);

    let used = o.options.as_ref().unwrap();
    assert_eq!(used.placement, ExportPlacement::Print);
    assert_eq!(used.tolerance_mm, 0.01);
    assert!(used.tab_slots && !used.merge && !used.include_children);
    assert_eq!(used.instances, ExportInstances::One);
    assert_eq!(used.min_wall_mm, 0.8);
    assert_eq!(used.bed_mm, [256.0, 256.0, 256.0]);

    // For this selection, a flat fin: every part format, STEP only in a
    // build with the backend (and without it, the format says why not).
    let formats: Vec<(ExportFormat, bool)> =
        o.formats.iter().map(|f| (f.format, f.writable)).collect();
    assert_eq!(
        formats,
        [
            (ExportFormat::Stl, true),
            (ExportFormat::ThreeMf, true),
            (ExportFormat::Step, STEP_BACKEND),
            (ExportFormat::Dxf, true),
            (ExportFormat::Svg, true),
        ]
    );
    assert!(
        o.formats.iter().all(|f| f.writable == f.reason.is_none()),
        "{:?}",
        o.formats
    );
    let mut writable = vec![
        ExportFormat::Ork,
        ExportFormat::Rasp,
        ExportFormat::Glb,
        ExportFormat::Stl,
        ExportFormat::Csv,
        ExportFormat::ThreeMf,
        ExportFormat::Dxf,
        ExportFormat::Svg,
    ];
    if STEP_BACKEND {
        writable.insert(6, ExportFormat::Step);
    }
    assert_eq!(o.writable_formats, writable);

    // The same call again gives the same bytes (R4.7).
    let again = export(&mut s, stl_of("fins", Some("out/again.stl"))).unwrap();
    assert_eq!(again.sha256, o.sha256);
}

/// R2.5, R7.2: a tube stands on its aft end; a folder target names the file
/// after the solid; the options given are the options reported.
#[test]
fn export_parts_takes_a_folder_and_options() {
    let d = kit("ep-folder");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let o = export(
        &mut s,
        ExportFileIn {
            tolerance: Some(QLength::text("0.05 mm")),
            placement: Some(ExportPlacement::Print),
            min_wall: Some(QLength::text("1 mm")),
            bed: Some([
                QLength::text("180 mm"),
                QLength::text("180 mm"),
                QLength::text("200 mm"),
            ]),
            ..stl_of("coupler", Some("out/"))
        },
    )
    .unwrap();
    assert_eq!(o.path, "out/coupler.stl");
    assert!(d.path().join("out/coupler.stl").is_file());
    let solid = &o.solids[0];
    assert_eq!(solid.size_mm, [94.0, 94.0, 30.0]);
    assert_eq!(solid.min_mm[2], 0.0);
    assert_eq!(solid.parts, 1);
    let used = o.options.unwrap();
    assert_eq!(used.tolerance_mm, 0.05);
    assert_eq!(used.min_wall_mm, 1.0);
    assert_eq!(used.bed_mm, [180.0, 180.0, 200.0]);

    // An existing folder needs no trailing slash.
    let o = export(&mut s, stl_of("ring_aft", Some("out"))).unwrap();
    assert_eq!(o.path, "out/ring_aft.stl");
    // Design placement leaves the part where the rocket has it.
    let design = export(
        &mut s,
        ExportFileIn {
            placement: Some(ExportPlacement::Design),
            ..stl_of("ring_aft", Some("out/design.stl"))
        },
    )
    .unwrap();
    assert_eq!(design.options.unwrap().placement, ExportPlacement::Design);
    assert_ne!(design.solids[0].min_mm, o.solids[0].min_mm);
    assert_eq!(design.solids[0].volume_mm3, o.solids[0].volume_mm3);
}

/// R7.1: a dry run returns the full result and writes nothing, with a path
/// or without one, on a writer or a read-only session; and no history step.
#[test]
fn export_parts_dry_run_writes_nothing() {
    let d = kit("ep-dry");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    let recorded = steps(d.path());

    let bare = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..stl_of("fins", None)
        },
    )
    .unwrap();
    assert!(bare.dry_run);
    assert_eq!(bare.path, "fins.stl");
    assert_eq!(bare.files[0].path, "fins.stl");
    assert_eq!(bare.solids[0].triangles, Some(28));
    assert_eq!(bare.bytes, 1484);

    let placed = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..stl_of("fins", Some("out/fins.stl"))
        },
    )
    .unwrap();
    assert_eq!(placed.path, "out/fins.stl");
    assert_eq!(placed.sha256, bare.sha256);
    // With a path it is still checked: outside the project is refused.
    let e = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..stl_of("fins", Some("../fins.stl"))
        },
    )
    .unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert!(e.message.contains("outside the project"), "{}", e.message);

    assert_eq!(tree(d.path()), before, "a dry run writes no file");
    assert_eq!(steps(d.path()), recorded, "a dry run records no step");

    // The real export writes exactly what the dry run described, and an
    // export is not a history step either.
    let real = export(&mut s, stl_of("fins", Some("out/fins.stl"))).unwrap();
    assert!(!real.dry_run);
    assert_eq!(real.sha256, bare.sha256);
    assert_eq!(real.solids, bare.solids);
    assert_eq!(steps(d.path()), recorded);
    drop(s);

    // A read-only session can dry-run too, and leaves a fresh copy as it was.
    let fresh = kit("ep-dry-ro");
    let before = tree(fresh.path());
    let mut ro = Session::open(fresh.path(), SessionOptions::read_only()).unwrap();
    let o = export(
        &mut ro,
        ExportFileIn {
            dry_run: true,
            ..stl_of("fins", None)
        },
    )
    .unwrap();
    assert_eq!(o.sha256, bare.sha256);
    drop(ro);
    assert_eq!(tree(fresh.path()), before);
}

/// R4.6: a panic in the kernel is an export error naming the component. The
/// session is not poisoned, nothing is written, and the next export works.
#[test]
fn a_kernel_panic_is_an_export_error() {
    let d = kit("ep-panic");
    let shared = Session::open_shared(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());

    panic_in(Some("fins"));
    let e = export(
        &mut shared.lock().unwrap(),
        stl_of("fins", Some("out/fins.stl")),
    )
    .unwrap_err();
    panic_in(None);
    assert_eq!(e.code, ApiErrorCode::Internal);
    assert!(
        e.message
            .starts_with("could not build `fins`: the geometry kernel stopped unexpectedly"),
        "{}",
        e.message
    );
    assert!(e.message.contains("injected kernel panic"), "{}", e.message);
    assert!(
        e.message.ends_with("; nothing was written"),
        "{}",
        e.message
    );
    assert_eq!(tree(d.path()), before, "nothing was written");

    // The session's mutex was never poisoned: the panic stopped at the solid.
    assert!(!shared.is_poisoned());
    let mut s = shared.lock().unwrap();
    // A dry run is guarded the same way.
    panic_in(Some("coupler"));
    let e = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..stl_of("coupler", None)
        },
    )
    .unwrap_err();
    panic_in(None);
    assert!(
        e.message.starts_with("could not build `coupler`"),
        "{}",
        e.message
    );

    // The second export of the part that panicked succeeds.
    let o = export(&mut s, stl_of("fins", Some("out/fins.stl"))).unwrap();
    assert_eq!(o.solids[0].triangles, Some(28));
    assert_eq!(o.solids[0].volume_mm3, 17_520.0);
    assert!(d.path().join("out/fins.stl").is_file());
}

/// R6.3 for STL: each request error, its code, and nothing written.
#[test]
fn export_parts_request_errors() {
    let d = kit("ep-errors");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    let mut fails = |i: ExportFileIn| export(&mut s, i).unwrap_err();

    let e = fails(stl_of("nope", Some("out/nope.stl")));
    assert_eq!(e.code, ApiErrorCode::NotFound);
    assert_eq!(e.message, "no component `nope`");
    let hint = e.hint.unwrap();
    assert!(hint.contains("fins") && hint.contains("coupler"), "{hint}");
    assert!(!hint.contains("vents"), "a cut is not a part: {hint}");

    // A kind with no solid, and a cut, which belongs to its parent.
    let e = fails(stl_of("chute", Some("out/chute.stl")));
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert!(
        e.message.starts_with("`chute` cannot be exported: "),
        "{}",
        e.message
    );
    let e = fails(stl_of("vents", Some("out/vents.stl")));
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert!(
        e.message.starts_with("`vents` cannot be exported: a cut"),
        "{}",
        e.message
    );

    // Options out of range, and one that is not a literal length.
    let e = fails(ExportFileIn {
        tolerance: Some(QLength::text("5 mm")),
        ..stl_of("fins", Some("out/fins.stl"))
    });
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert!(
        e.message.contains("tolerance must be from"),
        "{}",
        e.message
    );
    let e = fails(ExportFileIn {
        slot_clearance: Some(QLength::text("3 mm")),
        ..stl_of("fins", Some("out/fins.stl"))
    });
    assert!(
        e.message.contains("slot clearance must be"),
        "{}",
        e.message
    );
    let e = fails(ExportFileIn {
        tolerance: Some(QLength::text("= wall / 2")),
        ..stl_of("fins", Some("out/fins.stl"))
    });
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert_eq!(
        e.message,
        "`tolerance` must be a literal quantity, not an expression"
    );
    let e = fails(ExportFileIn {
        min_wall: Some(QLength::text("2 kg")),
        ..stl_of("fins", Some("out/fins.stl"))
    });
    assert!(e.message.starts_with("`min_wall`: "), "{}", e.message);

    // Outside the project; and a real export with no path.
    let e = fails(stl_of("fins", Some("/tmp/rw-ep-outside/fins.stl")));
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert!(e.message.contains("outside the project; nothing written"));
    let e = fails(stl_of("fins", None));
    assert_eq!(e.message, "export needs a path");

    assert_eq!(tree(d.path()), before, "nothing was written");
    assert!(!Path::new("/tmp/rw-ep-outside").exists());
}

/// R7.5: with no ids, STL and 3MF are the whole rocket through the solid
/// layer: every component with a solid where the model puts it, every
/// instance, cuts and tab slots applied, one file. What has no solid is
/// skipped with a reason; a cut is never listed.
#[test]
fn export_parts_writes_the_whole_rocket_as_solids() {
    let d = kit("ep-whole");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let whole = |format, path: Option<&str>| ExportFileIn {
        format,
        path: path.map(String::from),
        ..ExportFileIn::default()
    };
    let o = export(&mut s, whole(ExportFormat::Stl, Some("out/rocket.stl"))).unwrap();
    let bytes = std::fs::read(d.path().join("out/rocket.stl")).unwrap();
    assert_eq!(
        (o.path.as_str(), o.bytes),
        ("out/rocket.stl", bytes.len() as u64)
    );
    assert_eq!(o.sha256, sha256_hex(&bytes));
    assert!(bytes.starts_with(b"RocketWright STL rocket (mm)\0"));
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
    let triangles: u64 = o.solids.iter().map(|x| x.triangles.unwrap()).sum();
    assert_eq!(u64::from(count), triangles);
    assert_eq!(bytes.len(), 84 + 50 * count as usize);

    let solids: Vec<&str> = o.solids.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(
        solids,
        [
            "nose",
            "body",
            "lug",
            "bulkhead",
            "coupler",
            "fins-1",
            "fins-2",
            "fins-3",
            "fins_airfoil-1",
            "fins_airfoil-2",
            "fins_airfoil-3",
            "mount",
            "ring_fwd",
            "button",
            "ring_aft",
            "boattail"
        ],
        "model order, every instance; the cut `vents` is in `ring_fwd`"
    );
    assert_eq!(o.files.len(), 1);
    assert_eq!(o.files[0].solids, solids);
    assert_eq!(o.skipped, ["chute"]);
    assert_eq!(
        o.skipped_reasons[0].reason,
        "A parachute has no solid to export."
    );
    let named = |n: &str| o.solids.iter().find(|x| x.name == n).unwrap();
    assert_eq!(named("ring_fwd").cuts, 3, "the three vents are cut");
    assert!(named("body").tab_slots > 0, "the fin tabs have slots");
    // In the body frame: nose tip at x = 0, the fins about the axis.
    assert_eq!(named("nose").min_mm[0], 0.0);
    let used = o.options.as_ref().unwrap();
    assert_eq!(
        (
            used.placement,
            used.instances,
            used.merge,
            used.include_children
        ),
        (ExportPlacement::Design, ExportInstances::All, false, false)
    );
    let writable: Vec<(&str, bool)> = o
        .formats
        .iter()
        .map(|f| (f.format.name(), f.writable))
        .collect();
    assert_eq!(
        writable,
        [
            ("stl", true),
            ("3mf", true),
            ("step", false),
            ("dxf", false),
            ("svg", false)
        ]
    );
    assert!(
        !o.diagnostics.iter().any(|x| x.code == "RW-W301"),
        "no bed warning for an assembled rocket"
    );

    // 3MF: the same solids, one object each, no build-item offset; a folder
    // takes the file by its name.
    let t = export(&mut s, whole(ExportFormat::ThreeMf, Some("out/"))).unwrap();
    assert_eq!(t.path, "out/rocket.3mf");
    let model = unzip(&std::fs::read(d.path().join("out/rocket.3mf")).unwrap());
    let xml = &model["3D/3dmodel.model"];
    assert_eq!(xml.matches("<object ").count(), solids.len());
    assert!(xml.contains("name=\"Fins (fins-2)\""), "{xml}");
    for (a, b) in t.solids.iter().zip(&o.solids) {
        assert_eq!(
            (&a.name, a.min_mm, a.volume_mm3),
            (&b.name, b.min_mm, b.volume_mm3)
        );
    }

    // A dry run computes the same bytes and writes nothing.
    let before = tree(d.path());
    let dry = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..whole(ExportFormat::Stl, None)
        },
    )
    .unwrap();
    assert_eq!((dry.path.as_str(), &dry.sha256), ("rocket.stl", &o.sha256));
    assert_eq!(tree(d.path()), before);

    // The options that act on every solid apply; those that choose or place
    // parts need components.
    let coarse = export(
        &mut s,
        ExportFileIn {
            tolerance: Some(QLength::text("0.1 mm")),
            tab_slots: Some(false),
            min_wall: Some(QLength::text("0 mm")),
            placement: Some(ExportPlacement::Design),
            instances: Some(ExportInstances::All),
            dry_run: true,
            ..whole(ExportFormat::Stl, None)
        },
    )
    .unwrap();
    assert!(coarse.bytes < o.bytes);
    assert!(coarse.solids.iter().all(|x| x.tab_slots == 0));
    for (option, call) in [
        (
            "merge",
            ExportFileIn {
                merge: true,
                ..whole(ExportFormat::Stl, None)
            },
        ),
        (
            "include_children",
            ExportFileIn {
                include_children: true,
                ..whole(ExportFormat::ThreeMf, None)
            },
        ),
        (
            "instances",
            ExportFileIn {
                instances: Some(ExportInstances::One),
                ..whole(ExportFormat::Stl, None)
            },
        ),
        (
            "placement",
            ExportFileIn {
                placement: Some(ExportPlacement::Print),
                ..whole(ExportFormat::Stl, None)
            },
        ),
        (
            "bed",
            ExportFileIn {
                bed: Some(["200 mm", "200 mm", "200 mm"].map(QLength::text)),
                ..whole(ExportFormat::ThreeMf, None)
            },
        ),
    ] {
        let e = export(
            &mut s,
            ExportFileIn {
                dry_run: true,
                ..call
            },
        )
        .unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{option}");
        assert_eq!(
            e.message,
            format!("`{option}` needs `components`: it applies to exported parts")
        );
        assert!(e.hint.is_some());
    }
}

/// R7.5: a component that should be a solid and cannot be built fails the
/// whole rocket by name, and nothing is written.
#[test]
fn export_parts_the_whole_rocket_fails_by_name() {
    let d = kit("ep-whole-tangent");
    let src = d.path().join("rocket.rw.toml");
    let text = std::fs::read_to_string(&src).unwrap();
    // The 18 mm vent holes at 38 mm from the axis touch the 47 mm rim.
    let edited = text.replace("radial = \"33 mm\"", "radial = \"38 mm\"");
    assert_ne!(edited, text);
    std::fs::write(&src, edited).unwrap();
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    for format in [ExportFormat::Stl, ExportFormat::ThreeMf] {
        let e = export(
            &mut s,
            ExportFileIn {
                format,
                path: Some(format!("out/rocket.{}", format.name())),
                ..ExportFileIn::default()
            },
        )
        .unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput);
        assert!(
            e.message.starts_with("`ring_fwd` cannot be exported: "),
            "{}",
            e.message
        );
    }
    assert_eq!(tree(d.path()), before, "nothing was written");

    // A kernel failure in one solid is the whole export's, named.
    let d = kit("ep-whole-panic");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    panic_in(Some("fins-2"));
    let e = export(
        &mut s,
        ExportFileIn {
            format: ExportFormat::Stl,
            path: Some("out/rocket.stl".into()),
            ..ExportFileIn::default()
        },
    )
    .unwrap_err();
    panic_in(None);
    assert_eq!(e.code, ApiErrorCode::Internal);
    assert!(
        e.message.starts_with("could not build `fins`: "),
        "{}",
        e.message
    );
    assert_eq!(tree(d.path()), before, "nothing was written");
}

/// R7.2: the number of files, not the path, decides the layout.
#[test]
fn export_parts_several_files_need_a_folder() {
    let d = TempDir::new("ep-targets");
    let root = d.path();
    std::fs::create_dir_all(root.join("parts")).unwrap();
    let two = names(&["fins-1.stl", "fins-2.stl"]);
    let shown = |t: Vec<Target>| -> Vec<String> { t.into_iter().map(|t| t.shown).collect() };

    // No path: bare names, nothing checked.
    let bare = targets(root, None, &two, false).unwrap();
    assert!(bare.iter().all(|t| t.abs.is_none()));
    assert_eq!(shown(bare), two);

    // One file for two solids is the error.
    let e = targets(root, Some("out/fins.stl"), &two, false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert_eq!(
        e.message,
        "`out/fins.stl` is one file, but this export writes 2 (fins-1.stl, fins-2.stl); nothing written"
    );
    assert!(e.hint.unwrap().contains("ending in `/`"));

    // A folder: one that exists, or a path ending in `/` (made on write).
    for folder in ["parts", "parts/", "new/"] {
        let t = targets(root, Some(folder), &two, false).unwrap();
        let dir = folder.trim_end_matches('/');
        assert_eq!(
            shown(t),
            [format!("{dir}/fins-1.stl"), format!("{dir}/fins-2.stl")]
        );
    }
    assert!(!root.join("new").exists(), "placing files creates nothing");
    // The project root itself is a folder like any other.
    let abs = root.display().to_string();
    let t = targets(root, Some(&abs), &two, false).unwrap();
    assert_eq!(shown(t), two);

    // One solid: the path is the file, unless it is a folder.
    let one = names(&["fins.stl"]);
    let t = targets(root, Some("out/tail.stl"), &one, false).unwrap();
    assert_eq!(shown(t), ["out/tail.stl"]);
    let t = targets(root, Some("parts"), &one, false).unwrap();
    assert_eq!(shown(t), ["parts/fins.stl"]);
    // A whole-rocket export takes a folder the same way: its one file
    // inside it, so a dry run and the write name the same file.
    let t = targets(root, Some("parts"), &names(&["rocket.glb"]), false).unwrap();
    assert_eq!(shown(t), ["parts/rocket.glb"]);

    // Outside the project: refused, unless the person's own export allows it.
    let e = targets(root, Some("/tmp/rw-ep-elsewhere/"), &two, false).unwrap_err();
    assert!(e.message.contains("outside the project; nothing written"));
    let t = targets(root, Some("/tmp/rw-ep-elsewhere/"), &two, true).unwrap();
    assert_eq!(
        shown(t),
        [
            "/tmp/rw-ep-elsewhere/fins-1.stl",
            "/tmp/rw-ep-elsewhere/fins-2.stl"
        ]
    );
}

/// Deviation 12: every byte exists before the first write, and a write that
/// fails part-way says what is already on disk.
#[test]
fn export_parts_a_failed_write_lists_what_was_written() {
    let d = TempDir::new("ep-deliver");
    let root = d.path();
    // `blocked` is a file, so nothing can be written inside it; `out/b.stl`
    // is a folder with a file in it, which no write can replace.
    std::fs::write(root.join("blocked"), b"x").unwrap();
    let file = |name: &str| FileBytes {
        name: name.into(),
        bytes: name.as_bytes().to_vec(),
    };
    let computed = || Computed {
        out: ExportOut::default(),
        files: vec![file("a.stl"), file("b.stl"), file("c.stl")],
    };
    let target = |rel: &str| Target {
        abs: Some(root.join(rel)),
        shown: rel.into(),
        what: rel.into(),
        again: None,
    };
    let blocked = [
        target("out/a.stl"),
        target("blocked/b.stl"),
        target("out/c.stl"),
    ];

    // A dry run touches nothing, whatever the targets.
    let dry = deliver(computed(), &blocked, true).unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.path, "out/a.stl");
    assert_eq!(dry.bytes, 5);
    assert!(!root.join("out").exists());

    // A folder that cannot be made fails before the first write, and the
    // folders made for the others are taken away again.
    let e = deliver(computed(), &blocked, false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Io);
    assert!(e.message.starts_with("blocked/b.stl: "), "{}", e.message);
    assert!(!e.message.contains("already written"), "{}", e.message);
    assert!(!root.join("out").exists(), "nothing was written");

    std::fs::create_dir_all(root.join("out/b.stl")).unwrap();
    std::fs::write(root.join("out/b.stl/keep"), b"k").unwrap();
    let to = [
        target("out/a.stl"),
        target("out/b.stl"),
        target("out/c.stl"),
    ];
    let e = deliver(computed(), &to, false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Io);
    assert!(e.message.starts_with("out/b.stl: "), "{}", e.message);
    assert!(
        e.message.ends_with("; already written: out/a.stl"),
        "{}",
        e.message
    );
    assert_eq!(std::fs::read(root.join("out/a.stl")).unwrap(), b"a.stl");
    assert!(
        !root.join("out/c.stl").exists(),
        "it stopped at the failure"
    );

    // The first write failing has nothing to list.
    let e = deliver(computed(), &to[1..], false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Internal, "files and paths must match");
    let one = Computed {
        out: ExportOut::default(),
        files: vec![file("b.stl")],
    };
    let e = deliver(one, &to[1..2], false).unwrap_err();
    assert!(!e.message.contains("already written"), "{}", e.message);
}

/// R6.3: every solid-layer error has a code a caller can branch on, and a
/// failed solid names its component.
#[test]
fn export_parts_solid_errors_become_api_errors() {
    use SolidErrorKind as K;
    let of = |kind: K| api_error(&SolidError::new(kind, "why").for_component("body"));
    for (kind, code) in [
        (K::UnknownComponent, ApiErrorCode::NotFound),
        (K::NotExportable, ApiErrorCode::InvalidInput),
        (K::InvalidRequest, ApiErrorCode::InvalidInput),
        (K::WrongFormat, ApiErrorCode::InvalidInput),
        (K::NoSharedVolume, ApiErrorCode::InvalidInput),
        (K::StepUnavailable, ApiErrorCode::InvalidInput),
        (K::ZeroThickness, ApiErrorCode::InvalidInput),
        (K::Unsupported, ApiErrorCode::InvalidInput),
        (K::NotImplemented, ApiErrorCode::NotImplemented),
        (K::FormatUnavailable, ApiErrorCode::NotImplemented),
        (K::InvalidTree, ApiErrorCode::Internal),
        (K::Kernel, ApiErrorCode::Internal),
        (K::KernelPanic, ApiErrorCode::Internal),
        (K::CheckFailed, ApiErrorCode::Internal),
        (K::Brep, ApiErrorCode::Internal),
    ] {
        let e = of(kind);
        assert_eq!(e.code, code, "{kind:?}");
        if code == ApiErrorCode::Internal {
            assert_eq!(
                e.message,
                "could not build `body`: why; nothing was written"
            );
        }
    }
    assert_eq!(of(K::StepUnavailable).message, STEP_UNAVAILABLE);
    assert_eq!(of(K::WrongFormat).message, "`body`: why");
    let check = SolidError::new(K::CheckFailed, "an edge is shared by 4 triangles")
        .for_component("body")
        .at_node("body/slot/fins-2");
    assert_eq!(
        api_error(&check).message,
        "could not build `body` (node body/slot/fins-2): an edge is shared by 4 triangles; nothing was written"
    );
    let bare = SolidError::new(
        K::InvalidRequest,
        "the tolerance must be from 0.001 mm to 1 mm",
    );
    assert_eq!(
        api_error(&bare).message,
        "the tolerance must be from 0.001 mm to 1 mm"
    );
    // A part whose cut has no solid: the part has one, so the hint is about
    // the cut.
    let own = of(K::NotExportable).hint.unwrap();
    assert!(own.contains("solid of its own"), "{own}");
    let cut = SolidError::new(K::NotExportable, "its cut `vents` has no solid: no volume")
        .for_component("ring_fwd")
        .at_node("ring_fwd/cut/vents");
    let e = api_error(&cut);
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    let hint = e.hint.unwrap();
    assert!(hint.starts_with("give the cut a length"), "{hint}");
    assert!(!hint.contains("solid of its own"), "{hint}");
    // A cut that takes the whole part, found at the part's difference: the
    // same hint, which also says to move or shrink the cut.
    let whole = SolidError::new(
        K::NotExportable,
        "the solid has no volume: nothing is left of it",
    )
    .for_component("ring_fwd")
    .at_node("ring_fwd/cut");
    let e = api_error(&whole);
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    let hint = e.hint.unwrap();
    assert!(
        hint.contains("move or shrink it if it takes the whole part"),
        "{hint}"
    );
}

/// The entries of a 3MF zip, by name.
fn unzip(bytes: &[u8]) -> BTreeMap<String, String> {
    use std::io::Read as _;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = BTreeMap::new();
    for k in 0..zip.len() {
        let mut entry = zip.by_index(k).unwrap();
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        out.insert(entry.name().unwrap().to_string(), text);
    }
    out
}

/// R2.2, R2.4, R1.5, R6.1: children and every instance are exported, each
/// solid in its own STL file, with the parts that have no solid listed with
/// a reason.
#[test]
fn export_parts_children_and_all_instances_write_a_file_each() {
    let d = kit("ep-children");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let o = export(
        &mut s,
        ExportFileIn {
            include_children: true,
            ..stl_of("body", Some("out/"))
        },
    )
    .unwrap();
    let ids: Vec<&str> = o.solids.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        ids,
        [
            "body",
            "lug",
            "bulkhead",
            "coupler",
            "fins",
            "fins_airfoil",
            "mount",
            "ring_fwd",
            "button",
            "ring_aft"
        ]
    );
    assert_eq!(o.files.len(), 10);
    for (file, id) in o.files.iter().zip(&ids) {
        assert_eq!(file.path, format!("out/{id}.stl"));
        assert!(d.path().join(&file.path).is_file(), "{id}");
    }
    assert_eq!(o.skipped, ["chute"]);
    assert_eq!(o.skipped_reasons.len(), 1);
    assert!(o.skipped_reasons[0].reason.ends_with('.'));
    assert!(o.options.unwrap().include_children);
    let ring = o.solids.iter().find(|s| s.name == "ring_fwd").unwrap();
    assert_eq!(ring.cuts, 3);
    assert_eq!(o.solids[0].tab_slots, 3);

    let o = export(
        &mut s,
        ExportFileIn {
            instances: Some(ExportInstances::All),
            ..stl_of("fins", Some("out/each/"))
        },
    )
    .unwrap();
    assert_eq!(o.files.len(), 3);
    for (k, (file, solid)) in o.files.iter().zip(&o.solids).enumerate() {
        let n = k + 1;
        assert_eq!(file.path, format!("out/each/fins-{n}.stl"));
        assert_eq!(solid.name, format!("fins-{n}"));
        assert_eq!(solid.instance, Some(n as u32));
        assert_eq!(solid.component_ids, ["fins"]);
        assert_eq!(solid.triangles, Some(28));
        assert!(d.path().join(&file.path).is_file());
    }
}

/// R5.2, R7.2, R6.1: 3MF is one file with one named object per solid and a
/// build item each, 10 mm apart; the boxes are the file's, after the
/// offset; the bytes are the same on every run.
#[test]
fn export_parts_writes_3mf() {
    let d = kit("ep-3mf");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let three = |id: &str, path: Option<&str>| ExportFileIn {
        format: ExportFormat::ThreeMf,
        ..stl_of(id, path)
    };
    let o = export(&mut s, three("fins", Some("out/fins.3mf"))).unwrap();
    let bytes = std::fs::read(d.path().join("out/fins.3mf")).unwrap();
    assert_eq!(o.path, "out/fins.3mf");
    assert_eq!(o.sha256, sha256_hex(&bytes));
    assert_eq!(o.solids[0].triangles, Some(28));
    assert!(o.files[0].entities.is_empty());
    let entries = unzip(&bytes);
    assert_eq!(
        entries.keys().collect::<Vec<_>>(),
        ["3D/3dmodel.model", "[Content_Types].xml", "_rels/.rels"]
    );
    let xml = &entries["3D/3dmodel.model"];
    assert!(xml.contains("unit=\"millimeter\""), "{xml}");
    assert!(xml.contains("<metadata name=\"Title\">Printable kit: fins</metadata>"));
    assert!(xml.contains(&format!(
        "<metadata name=\"Application\">RocketWright {}</metadata>",
        env!("CARGO_PKG_VERSION")
    )));
    assert!(xml.contains("name=\"Fins (fins)\""), "{xml}");
    assert_eq!(xml.matches("<item ").count(), 1);
    assert!(
        o.formats
            .iter()
            .any(|f| f.format == ExportFormat::ThreeMf && f.writable)
    );
    // The same export again: the same bytes.
    let again = export(&mut s, three("fins", Some("out/fins.3mf"))).unwrap();
    assert_eq!(again.sha256, o.sha256);

    // A part and its children: one file, ten objects in a row on the bed.
    let o = export(
        &mut s,
        ExportFileIn {
            include_children: true,
            ..three("body", Some("out/kit.3mf"))
        },
    )
    .unwrap();
    assert_eq!(o.files.len(), 1);
    assert_eq!(o.files[0].path, "out/kit.3mf");
    assert_eq!(o.files[0].solids.len(), 10);
    assert_eq!(o.solids.len(), 10);
    assert_eq!(o.skipped, ["chute"]);
    let xml = &unzip(&std::fs::read(d.path().join("out/kit.3mf")).unwrap())["3D/3dmodel.model"];
    assert_eq!(xml.matches("<object ").count(), 10);
    assert_eq!(xml.matches("<item ").count(), 10);
    assert!(xml.contains("name=\"Launch lug (lug)\""));
    for pair in o.solids.windows(2) {
        let gap = pair[1].min_mm[0] - pair[0].max_mm[0];
        assert!(
            (gap - 10.0).abs() < 1e-6,
            "{} to {}: {gap}",
            pair[0].name,
            pair[1].name
        );
    }
    assert!(
        o.solids
            .iter()
            .all(|s| s.min_mm[2] == 0.0 && s.triangles.is_some())
    );

    // A dry run with no path names the file after the first id.
    let dry = export(
        &mut s,
        ExportFileIn {
            include_children: true,
            dry_run: true,
            ..three("body", None)
        },
    )
    .unwrap();
    assert_eq!(dry.path, "body.3mf");
    assert_eq!(dry.sha256, o.sha256);

    // Merged: one object holding both components.
    let o = export(
        &mut s,
        ExportFileIn {
            merge: true,
            ..ExportFileIn {
                components: names(&["body", "fins"]),
                ..three("", Some("out/"))
            }
        },
    )
    .unwrap();
    assert_eq!(o.path, "out/body-merged.3mf");
    let xml = &unzip(&std::fs::read(d.path().join(&o.path)).unwrap())["3D/3dmodel.model"];
    assert!(
        xml.contains("name=\"Body tube + Fins (body-merged)\""),
        "{xml}"
    );
}

/// Deviation 12: a multi-file export may go to the project root, by `.` or
/// by its absolute path; a new folder named with a trailing `/` is made.
#[test]
fn export_parts_writes_to_the_project_root_and_new_folders() {
    let d = kit("ep-root");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let ids = ["fins", "lug"];
    let o = export(&mut s, stl_of_all(&ids, Some("."))).unwrap();
    assert_eq!(
        o.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        ["fins.stl", "lug.stl"]
    );
    assert!(d.path().join("fins.stl").is_file() && d.path().join("lug.stl").is_file());
    let abs = d.path().display().to_string();
    let o = export(&mut s, stl_of_all(&ids, Some(&abs))).unwrap();
    assert_eq!(o.path, "fins.stl");
    let o = export(&mut s, stl_of_all(&ids, Some("brand/new/"))).unwrap();
    assert_eq!(o.path, "brand/new/fins.stl");
    assert!(d.path().join("brand/new/lug.stl").is_file());
    // Without the slash, a folder that does not exist is one file.
    let e = export(&mut s, stl_of_all(&ids, Some("brand/other"))).unwrap_err();
    assert!(
        e.message.starts_with("`brand/other` is one file"),
        "{}",
        e.message
    );
}

fn stl_of_all(ids: &[&str], path: Option<&str>) -> ExportFileIn {
    ExportFileIn {
        components: names(ids),
        ..stl_of("", path)
    }
}

/// R2.1, R7.2, R6.1: several ids give a solid and a file each, in the
/// caller's order, with their cut and slot counts; one STL path for them is
/// an error that writes nothing.
#[test]
fn export_parts_several_ids_write_a_file_each() {
    let d = kit("ep-several");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    let ids = ["body", "fins", "ring_fwd"];

    let e = export(&mut s, stl_of_all(&ids, Some("out/parts.stl"))).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert_eq!(
        e.message,
        "`out/parts.stl` is one file, but this export writes 3 (body.stl, fins.stl, ring_fwd.stl); nothing written"
    );
    assert_eq!(tree(d.path()), before, "nothing was written");

    let o = export(&mut s, stl_of_all(&ids, Some("out/"))).unwrap();
    assert_eq!(o.path, "out/body.stl");
    assert_eq!(o.files.len(), 3);
    assert_eq!(o.solids.len(), 3);
    for ((file, solid), id) in o.files.iter().zip(&o.solids).zip(ids) {
        assert_eq!(file.path, format!("out/{id}.stl"));
        assert_eq!(file.component_ids, [id]);
        assert_eq!(file.solids, [id]);
        assert_eq!(solid.name, id);
        assert_eq!(solid.component_ids, [id]);
        assert_eq!(solid.instance, None);
        assert_eq!(solid.parts, 1, "{id}");
        assert_eq!(solid.min_mm[2], 0.0, "{id} rests on the bed");
        let bytes = std::fs::read(d.path().join(&file.path)).unwrap();
        assert_eq!(bytes.len() as u64, file.bytes);
        assert_eq!(sha256_hex(&bytes), file.sha256);
        assert!(bytes.starts_with(format!("RocketWright STL {id} (mm)").as_bytes()));
        assert_eq!(
            Some(u64::from(u32::from_le_bytes(
                bytes[80..84].try_into().unwrap()
            ))),
            solid.triangles
        );
    }
    assert_eq!((o.bytes, &o.sha256), (o.files[0].bytes, &o.files[0].sha256));
    // The tube has a slot per fin tab, the ring its three vent holes.
    let counts: Vec<(u32, u32)> = o.solids.iter().map(|s| (s.cuts, s.tab_slots)).collect();
    assert_eq!(counts, [(0, 3), (0, 0), (3, 0)]);
    assert_eq!(o.solids[0].size_mm, [98.0, 98.0, 240.0]);
    assert!((o.solids[0].volume_mm3 - 143_684.4).abs() < 60.0);
    assert_eq!(o.solids[1].volume_mm3, 17_520.0);
    assert!((o.solids[2].volume_mm3 - 30_253.5).abs() < 10.0);

    // Each file is what the part's own export writes.
    for (k, id) in ids.iter().enumerate() {
        let alone = export(
            &mut s,
            ExportFileIn {
                dry_run: true,
                ..stl_of(id, None)
            },
        )
        .unwrap();
        assert_eq!(alone.sha256, o.files[k].sha256, "{id}");
        assert_eq!(alone.solids[0], o.solids[k], "{id}");
    }
    // An id given twice is one part; an unknown one fails the whole call.
    let twice = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..stl_of_all(&["fins", "fins"], None)
        },
    )
    .unwrap();
    assert_eq!(twice.files.len(), 1);
    let e = export(&mut s, stl_of_all(&["fins", "nope"], Some("out/more/"))).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::NotFound);
    assert_eq!(e.message, "no component `nope`");
    assert!(!d.path().join("out/more").exists());
}

/// R1.8: `tab_slots` and `slot_clearance` change the slots and nothing else.
#[test]
fn export_parts_tab_slot_options_reach_the_solid() {
    let d = kit("ep-slots");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let mut dry = |i: ExportFileIn| export(&mut s, ExportFileIn { dry_run: true, ..i }).unwrap();
    let slotted = dry(stl_of("body", None));
    assert_eq!(slotted.solids[0].tab_slots, 3);
    assert!(slotted.options.as_ref().unwrap().tab_slots);

    let plain = dry(ExportFileIn {
        tab_slots: Some(false),
        ..stl_of("body", None)
    });
    assert_eq!(plain.solids[0].tab_slots, 0);
    assert!(!plain.options.as_ref().unwrap().tab_slots);
    // Three slots of 60 x 3 mm through the 2 mm wall.
    let removed = plain.solids[0].volume_mm3 - slotted.solids[0].volume_mm3;
    assert!((removed - 1_080.0).abs() < 0.5, "{removed}");

    let loose = dry(ExportFileIn {
        slot_clearance: Some(QLength::text("0.2 mm")),
        ..stl_of("body", None)
    });
    assert_eq!(loose.solids[0].tab_slots, 3);
    assert_eq!(loose.options.as_ref().unwrap().slot_clearance_mm, 0.2);
    // Each slot is now 60.4 x 3.4 mm.
    let removed = plain.solids[0].volume_mm3 - loose.solids[0].volume_mm3;
    assert!((removed - 1_232.16).abs() < 0.5, "{removed}");
    assert!((loose.solids[0].volume_mm3 - 143_532.2).abs() < 60.0);
    for o in [&slotted, &plain, &loose] {
        assert_eq!(o.solids[0].size_mm, [98.0, 98.0, 240.0]);
        assert_eq!(o.solids[0].parts, 1);
    }
    // The clearance is for tab slots only: a ring's vent holes do not grow.
    let ring = dry(stl_of("ring_fwd", None));
    let ring_loose = dry(ExportFileIn {
        slot_clearance: Some(QLength::text("0.2 mm")),
        ..stl_of("ring_fwd", None)
    });
    assert_eq!(ring.solids[0].cuts, 3);
    assert_eq!(ring.sha256, ring_loose.sha256);
}

/// R2.3, R2.4, R2.5, R7.2: a merge is one solid in one file named after the
/// first id, every instance in it, standing on its aft end.
#[test]
fn export_parts_merge_writes_one_solid() {
    let d = kit("ep-merge");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let can = |path: Option<&str>| ExportFileIn {
        merge: true,
        ..stl_of_all(&["body", "fins"], path)
    };
    let o = export(&mut s, can(Some("out/"))).unwrap();
    assert_eq!(o.path, "out/body-merged.stl");
    assert_eq!(o.files.len(), 1);
    assert_eq!(o.files[0].component_ids, ["body", "fins"]);
    assert_eq!(o.files[0].solids, ["body-merged"]);
    assert!(o.options.as_ref().unwrap().merge);
    assert_eq!(o.solids.len(), 1);
    let solid = &o.solids[0];
    assert_eq!(solid.name, "body-merged");
    assert_eq!(solid.component_ids, ["body", "fins"]);
    assert_eq!(solid.instance, None);
    assert_eq!(solid.parts, 1, "the fins are fused to the tube");
    // The fins are in the solid, so the tube has no slots for them.
    assert_eq!((solid.cuts, solid.tab_slots), (0, 0));
    assert_eq!(solid.min_mm[2], 0.0);
    assert_eq!(solid.size_mm[2], 240.0);
    assert!((190.0..=230.0).contains(&solid.size_mm[0]), "{solid:?}");
    assert!((190.0..=230.0).contains(&solid.size_mm[1]), "{solid:?}");
    assert!((solid.volume_mm3 - 196_247.2).abs() < 60.0, "{solid:?}");
    let bytes = std::fs::read(d.path().join("out/body-merged.stl")).unwrap();
    assert!(bytes.starts_with(b"RocketWright STL body-merged (mm)"));
    assert_eq!(sha256_hex(&bytes), o.sha256);

    // One solid, so a file path is as good as a folder; and with no path a
    // dry run names the file.
    let named = export(&mut s, can(Some("out/can.stl"))).unwrap();
    assert_eq!(named.path, "out/can.stl");
    assert_eq!(named.sha256, o.sha256);
    let dry = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..can(None)
        },
    )
    .unwrap();
    assert_eq!(dry.path, "body-merged.stl");
    assert_eq!(dry.sha256, o.sha256);

    // Parts that do not touch stay apart: the export succeeds and says how
    // many there are. Cut children are subtracted in a merge too.
    let rings = export(
        &mut s,
        ExportFileIn {
            merge: true,
            dry_run: true,
            ..stl_of_all(&["ring_fwd", "ring_aft"], None)
        },
    )
    .unwrap();
    assert_eq!(rings.path, "ring_fwd-merged.stl");
    assert_eq!(rings.solids[0].parts, 2);
    assert_eq!(rings.solids[0].cuts, 3);
    assert_eq!(rings.solids[0].size_mm[2], 94.0, "88 mm apart, 6 mm long");
}

/// Deviation 37: a merged solid's expected solid count is the part count
/// its evaluation found, written into the plan; and parts that touch along a
/// line are an error naming the two, with nothing written.
#[test]
fn export_parts_merge_counts_parts_and_refuses_line_contact() {
    let d = kit("ep-merge-count");
    let s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let (model, _) = s.evaluated(None).unwrap();
    let i = ExportFileIn {
        merge: true,
        ..stl_of_all(&["bulkhead", "ring_fwd", "ring_aft"], None)
    };
    let mut plan = plan_parts(&model, &i, false).unwrap();
    assert_eq!(plan.solids.len(), 1);
    assert_eq!(plan.solids[0].expect, rw_solid::Topology::SIMPLE);
    let computed = compute(&model, &mut plan, ExportFormat::Stl, Vec::new()).unwrap();
    assert_eq!(computed.out.solids[0].parts, 3);
    assert_eq!(
        plan.solids[0].expect,
        rw_solid::Topology {
            solids: 3,
            shells: 3
        }
    );
    // A part on its own keeps the count its producer expects.
    let mut plan = plan_parts(&model, &stl_of("ring_fwd", None), false).unwrap();
    compute(&model, &mut plan, ExportFormat::Stl, Vec::new()).unwrap();
    assert_eq!(plan.solids[0].expect, rw_solid::Topology::SIMPLE);
    drop(s);

    // Two 20 mm tubes side by side in the body, 10 mm either side of the
    // axis: they touch along one line and share no volume.
    let d = kit("ep-merge-touch");
    let source = d.path().join("rocket.rw.toml");
    let mut text = std::fs::read_to_string(&source).unwrap();
    text.push_str(
        r#"
[c.stuffer_a]
type = "inner_tube"
name = "Stuffer A"
attach = { to = "body.fore", at = "fore", offset = "10 mm", radial = "10 mm" }
length = "20 mm"
od = "20 mm"
id = "18 mm"

[c.stuffer_b]
type = "inner_tube"
name = "Stuffer B"
attach = { to = "body.fore", at = "fore", offset = "10 mm", radial = "10 mm", spin = "180 deg" }
length = "20 mm"
od = "20 mm"
id = "18 mm"
"#,
    );
    std::fs::write(&source, text).unwrap();
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    let touching = ExportFileIn {
        merge: true,
        ..stl_of_all(&["stuffer_a", "stuffer_b"], Some("out/"))
    };
    let e = export(&mut s, touching.clone()).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert_eq!(
        e.message,
        "`stuffer_a` and `stuffer_b`: these parts share no volume; they cannot be merged into one solid"
    );
    assert!(e.hint.unwrap().contains("without merge"));
    // A dry run is refused the same way.
    let e = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            path: None,
            ..touching
        },
    )
    .unwrap_err();
    assert!(e.message.contains("share no volume"), "{}", e.message);
    assert_eq!(tree(d.path()), before, "nothing was written");
    // Unmerged, they are two good parts.
    let o = export(
        &mut s,
        stl_of_all(&["stuffer_a", "stuffer_b"], Some("out/")),
    )
    .unwrap();
    assert_eq!(o.files.len(), 2);
}

fn outline_of(format: ExportFormat, ids: &[&str], path: Option<&str>) -> ExportFileIn {
    ExportFileIn {
        format,
        path: path.map(String::from),
        components: names(ids),
        ..ExportFileIn::default()
    }
}

/// R5.3, R5.4, R6.1, R7.2: flat parts to DXF and SVG, one file each, with
/// the writer's bytes for the plan's outline, its census as the file's
/// entities, and the drawing's box as the solid's.
#[test]
fn export_parts_writes_dxf_and_svg_outlines() {
    let d = kit("ep-outline");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let (model, _) = s.evaluated(None).unwrap();
    for format in [ExportFormat::Dxf, ExportFormat::Svg] {
        let ext = format.name();
        let i = outline_of(format, &["fins", "ring_fwd"], Some("out/"));
        let o = export(&mut s, i.clone()).unwrap();
        let paths: Vec<&str> = o.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [format!("out/fins.{ext}"), format!("out/ring_fwd.{ext}")]
        );

        // The bytes are the writer's, for the outline the plan holds.
        let plan = plan_parts(&model, &i, false).unwrap();
        for (file, solid) in o.files.iter().zip(&plan.solids) {
            let region = solid.outline.as_ref().unwrap();
            let want = match format {
                ExportFormat::Dxf => rw_solid::write::dxf(region, 0.01).unwrap(),
                _ => rw_solid::write::svg(region, 0.01).unwrap(),
            };
            let bytes = std::fs::read(d.path().join(&file.path)).unwrap();
            assert_eq!(bytes, want.text.as_bytes(), "{}", file.path);
            assert_eq!(file.sha256, sha256_hex(&bytes));
            let census: Vec<(String, String, u32)> = want
                .entities
                .into_iter()
                .map(|e| (e.layer, e.kind, e.count))
                .collect();
            let listed: Vec<(String, String, u32)> = file
                .entities
                .iter()
                .map(|e| (e.layer.clone(), e.kind.clone(), e.count))
                .collect();
            assert_eq!(listed, census, "{}", file.path);
        }
        let circles = if format == ExportFormat::Dxf {
            "LWPOLYLINE"
        } else {
            "PATH"
        };
        assert_eq!(
            o.files[0]
                .entities
                .iter()
                .map(|e| (e.layer.as_str(), e.kind.as_str(), e.count))
                .collect::<Vec<_>>(),
            [("OUTLINE", circles, 1)]
        );
        assert_eq!(
            o.files[1]
                .entities
                .iter()
                .map(|e| (e.layer.as_str(), e.kind.as_str(), e.count))
                .collect::<Vec<_>>(),
            [("HOLES", "CIRCLE", 4), ("OUTLINE", "CIRCLE", 1)]
        );

        // The solid is described in the drawing's frame; its volume is the
        // part's, as an STL of it reports.
        let fin = &o.solids[0];
        assert_eq!(fin.size_mm, [100.0, 84.0, 0.0]);
        assert_eq!((fin.min_mm, fin.max_mm), ([0.0; 3], [100.0, 84.0, 0.0]));
        assert_eq!(fin.volume_mm3, 17520.0);
        assert_eq!((fin.parts, fin.triangles), (1, None));
        let ring = &o.solids[1];
        assert_eq!(ring.size_mm, [94.0, 94.0, 0.0]);
        assert_eq!(ring.cuts, 3);
        assert!(o.formats.iter().all(|f| f.writable == f.reason.is_none()));
    }
    // Same call, same bytes (R4.7); a dry run reports them and writes nothing.
    let before = tree(d.path());
    let real = std::fs::read(d.path().join("out/fins.svg")).unwrap();
    let dry = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..outline_of(ExportFormat::Svg, &["fins"], None)
        },
    )
    .unwrap();
    assert_eq!((dry.path.as_str(), dry.dry_run), ("fins.svg", true));
    assert_eq!(dry.sha256, sha256_hex(&real));
    assert_eq!(tree(d.path()), before);
}

/// R5.5: an outline of a part that is not flat, or of a merge, is an error
/// that names the flat kinds; a missing outline in the plan is a planner
/// bug, reported as internal with nothing written.
#[test]
fn export_parts_outlines_need_flat_parts() {
    let d = kit("ep-outline-flat");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    for i in [
        outline_of(ExportFormat::Dxf, &["nose"], Some("out/nose.dxf")),
        outline_of(ExportFormat::Svg, &["fins", "body"], Some("out/")),
        ExportFileIn {
            merge: true,
            ..outline_of(ExportFormat::Svg, &["ring_fwd", "ring_aft"], Some("out/"))
        },
    ] {
        let e = export(&mut s, i.clone()).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
        assert!(
            e.message.contains("DXF and SVG require flat parts"),
            "{}",
            e.message
        );
        let hint = e.hint.unwrap();
        for kind in [
            "trapezoidal_fin_set",
            "elliptical_fin_set",
            "freeform_fin_set",
            "centering_ring",
            "bulkhead",
            "engine_block",
        ] {
            assert!(hint.contains(kind), "{hint}");
        }
    }
    let e = export(
        &mut s,
        outline_of(ExportFormat::Dxf, &["nose"], Some("out/nose.dxf")),
    )
    .unwrap_err();
    assert!(e.message.starts_with("`nose`: "), "{}", e.message);
    assert_eq!(tree(d.path()), before, "nothing written");

    let (model, _) = s.evaluated(None).unwrap();
    let mut plan = plan_parts(
        &model,
        &outline_of(ExportFormat::Dxf, &["fins"], None),
        false,
    )
    .unwrap();
    plan.solids[0].outline = None;
    let e = compute(&model, &mut plan, ExportFormat::Dxf, Vec::new()).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Internal);
    assert!(e.message.contains("no flat outline"), "{}", e.message);
}

// ---- build without the lock, once per plan -------

/// A write that follows its dry run reuses the bytes the dry run built: the
/// kernel does not run again. Another plan (another tolerance) builds.
#[test]
fn a_write_after_its_dry_run_reuses_the_built_bytes() {
    let d = kit("ep-cache");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let dry = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..stl_of("fins", None)
        },
    )
    .unwrap();
    panic_in(Some("fins"));
    let wrote = export(&mut s, stl_of("fins", Some("out/fins.stl")));
    let other = export(
        &mut s,
        ExportFileIn {
            tolerance: Some(QLength::text("0.5 mm")),
            ..stl_of("fins", Some("out/coarse.stl"))
        },
    );
    panic_in(None);
    let wrote = wrote.unwrap();
    assert_eq!(wrote.sha256, dry.sha256);
    assert_eq!(wrote.files[0].path, "out/fins.stl");
    assert_eq!(wrote.approval, dry.approval);
    assert_eq!(
        std::fs::read(d.path().join("out/fins.stl"))
            .map(|b| sha256_hex(&b))
            .unwrap(),
        dry.sha256
    );
    let e = other.unwrap_err();
    assert!(e.message.contains("injected kernel panic"), "{e:?}");
    assert!(!d.path().join("out/coarse.stl").exists());
}

/// The single-writer rule holds across the unlocked build: a write whose
/// model changed while its solids were built is refused, and writes
/// nothing; a dry run still answers.
#[test]
fn a_model_change_during_the_build_refuses_the_write() {
    use crate::session::interop_cmd::ExportStart;
    let d = kit("ep-race");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let start = |s: &mut Session, dry_run: bool| match s
        .export_start(&ExportFileIn {
            dry_run,
            ..stl_of("fins", Some("out/fins.stl"))
        })
        .unwrap()
    {
        ExportStart::Parts(t) => t,
        ExportStart::Done(_) => panic!("a part export is a job"),
    };
    let mut write = start(&mut s, false);
    let mut dry = start(&mut s, true);
    let w = write.compute().unwrap();
    let dr = dry.compute().unwrap();
    // Someone edits the model while the solids are built.
    let ops = [rw_model::PatchOp::Replace {
        path: "/c/fins/span".into(),
        value: serde_json::json!("70 mm"),
    }];
    s.patch(&ops, false, &ctx(), "model_patch", "span".into())
        .unwrap();
    let e = s.export_end(write, w).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
    assert!(!d.path().join("out").exists());
    assert!(s.export_end(dry, dr).unwrap().dry_run);
}

/// The sidecar's path: the shared session is locked to plan and to write,
/// not while the solids are built, and gives what the session gives.
#[test]
fn a_shared_session_export_matches_the_locked_one() {
    let d = kit("ep-shared");
    let shared = Session::open_shared(d.path(), SessionOptions::writer()).unwrap();
    let i = ExportFileIn {
        dry_run: true,
        ..stl_of("ring_fwd", None)
    };
    let a = crate::session::export_file_shared(&shared, &i).unwrap();
    let b = export(&mut shared.lock().unwrap(), i).unwrap();
    assert_eq!(a, b);
    let o = crate::session::export_file_shared(&shared, &stl_of("ring_fwd", Some("out/r.stl")))
        .unwrap();
    assert!(d.path().join("out/r.stl").is_file());
    assert_eq!(o.sha256, a.sha256);
    // Whole-rocket formats answer in one piece.
    let g = ExportFileIn {
        format: ExportFormat::Glb,
        dry_run: true,
        ..ExportFileIn::default()
    };
    assert!(
        crate::session::export_file_shared(&shared, &g)
            .unwrap()
            .dry_run
    );
}
