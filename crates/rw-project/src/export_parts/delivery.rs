//! Where an export may write, and what it must refuse before writing, on
//! copies of `fixtures/printable-kit`: a read-only session (A8), the
//! project's own files and state (A7), two targets that are one file (A6),
//! a write bound to the dry run the person approved (A3), and a model whose
//! evaluation has an error in what the part depends on (A4).

use std::collections::BTreeMap;
use std::path::Path;

use rw_api::{CallCtx, Command, ExportApproval, Origin, Response};

use super::*;
use crate::testutil::TempDir;
use crate::{Session, SessionOptions};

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

/// A temp copy of the kit whose model text `edit` has changed.
fn kit_with(tag: &str, edit: impl FnOnce(String) -> String) -> TempDir {
    let d = TempDir::new(tag);
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/printable-kit");
    copy_dir(&from, d.path());
    let source = d.path().join("rocket.rw.toml");
    let text = std::fs::read_to_string(&source).unwrap();
    std::fs::write(&source, edit(text)).unwrap();
    d
}

fn kit(tag: &str) -> TempDir {
    kit_with(tag, |t| t)
}

/// `text` with `from` replaced once; `from` must be there.
fn replaced(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "the kit no longer holds {from:?}");
    text.replacen(from, to, 1)
}

fn ctx() -> CallCtx {
    CallCtx {
        origin: Origin::Cli,
        thread: None,
        tool_call: None,
        label: None,
    }
}

fn of(format: ExportFormat, ids: &[&str], path: Option<&str>) -> ExportFileIn {
    ExportFileIn {
        format,
        path: path.map(String::from),
        components: ids.iter().map(|s| (*s).to_string()).collect(),
        ..ExportFileIn::default()
    }
}

fn export(s: &mut Session, i: ExportFileIn) -> Result<ExportOut, ApiError> {
    match s.execute(&Command::ExportFile(i), &ctx())? {
        Response::ExportFile(o) => Ok(o),
        other => panic!("{other:?}"),
    }
}

/// Every file under `root`, `.rw/` included (its lock aside), with its bytes.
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

// ---- A8: a read-only session writes nothing ------------------------------

#[test]
fn a_read_only_session_refuses_every_export_that_writes() {
    let d = kit("ed-ro");
    let mut s = Session::open(d.path(), SessionOptions::read_only()).unwrap();
    let before = tree(d.path());
    for i in [
        of(ExportFormat::Stl, &["fins"], Some("out/fins.stl")),
        of(ExportFormat::Stl, &[], Some("out/rocket.stl")),
        of(ExportFormat::Glb, &[], Some("out/rocket.glb")),
    ] {
        let e = export(&mut s, i).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::Locked, "{e:?}");
    }
    assert_eq!(tree(d.path()), before, "nothing was written");
    // A dry run writes nothing, so a read-only session answers it.
    let dry = ExportFileIn {
        dry_run: true,
        ..of(ExportFormat::Stl, &["fins"], None)
    };
    assert!(export(&mut s, dry).unwrap().dry_run);
}

// ---- A7, G3: the project's own files are never a destination -----------

#[test]
fn an_export_never_replaces_a_project_source_or_its_state() {
    let d = kit("ed-src");
    std::fs::create_dir_all(d.path().join(".git")).unwrap();
    std::fs::write(d.path().join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    let paths = [
        "rocket.rw.toml",
        "rocketwright.toml",
        "configs/default.rw.toml",
        ".rw/lock",
        ".rw/fins.stl",
        ".git/HEAD",
        ".git/fins.stl",
        "lib/motors/x.eng",
    ];
    for path in paths {
        for i in [
            of(ExportFormat::Stl, &["fins"], Some(path)),
            of(ExportFormat::Stl, &[], Some(path)),
            of(ExportFormat::Glb, &[], Some(path)),
        ] {
            let e = export(&mut s, i.clone()).unwrap_err();
            assert_eq!(e.code, ApiErrorCode::InvalidInput, "{path}: {e:?}");
            assert!(e.message.contains("nothing written"), "{path}: {e:?}");
            // A dry run that names the path is refused the same way.
            let dry = ExportFileIn { dry_run: true, ..i };
            assert!(export(&mut s, dry).is_err(), "{path}");
        }
        // As a folder too: `.rw/` and `.git/`.
        if let Some(dir) = path.strip_suffix("/lock") {
            let i = of(ExportFormat::Stl, &["fins"], Some(&format!("{dir}/")));
            assert!(export(&mut s, i).is_err(), "{dir}/");
        }
    }
    assert_eq!(tree(d.path()), before, "nothing was written");
}

/// On a disk that ignores case (macOS by default) `ROCKET.RW.TOML` is the
/// model and `.RW/` is the session's state: refused on any disk.
#[test]
fn a_destination_that_differs_only_in_case_is_still_refused() {
    let d = kit("ed-case");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    for path in [
        "Rocket.RW.toml",
        "ROCKETWRIGHT.TOML",
        ".RW/fins.stl",
        ".Git/x.stl",
    ] {
        let e = export(&mut s, of(ExportFormat::Stl, &["fins"], Some(path))).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{path}: {e:?}");
    }
    assert_eq!(tree(d.path()), before);
}

// ---- A6: two targets that are one file -----------------------------------

#[cfg(unix)]
#[test]
fn two_files_that_resolve_to_one_are_refused_before_any_write() {
    let d = kit("ed-link");
    std::fs::create_dir_all(d.path().join("out")).unwrap();
    std::fs::write(d.path().join("out/ring_fwd.dxf"), "old").unwrap();
    std::os::unix::fs::symlink("ring_fwd.dxf", d.path().join("out/ring_aft.dxf")).unwrap();
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let e = export(
        &mut s,
        of(ExportFormat::Dxf, &["ring_fwd", "ring_aft"], Some("out/")),
    )
    .unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    assert!(e.message.contains("ring_fwd.dxf"), "{e:?}");
    assert_eq!(
        std::fs::read(d.path().join("out/ring_fwd.dxf")).unwrap(),
        b"old"
    );
}

#[test]
fn names_that_differ_only_in_case_are_one_file() {
    let d = kit("ed-names");
    let names = vec!["Fins.stl".to_string(), "fins.stl".to_string()];
    let e = targets(d.path(), Some("out/"), &names, false, true).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    // A dry run with no path writes nowhere, so names alone pass there.
    assert!(targets(d.path(), None, &names, false, true).is_ok());
}

// ---- A3: the write is the dry run the person approved --------------------

#[test]
fn a_write_bound_to_its_dry_run_refuses_a_changed_model_or_file_list() {
    let d = kit("ed-approve");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let all = ExportFileIn {
        instances: Some(ExportInstances::All),
        ..of(ExportFormat::Stl, &["fins"], None)
    };
    let dry = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..all.clone()
        },
    )
    .unwrap();
    let approval = dry
        .approval
        .clone()
        .expect("a dry run reports its approval");
    assert_eq!(approval.model_hash, s.model().model_hash);
    assert_eq!(approval.files, ["fins-1.stl", "fins-2.stl", "fins-3.stl"]);

    // Another selection than the approved one: conflict, nothing written.
    let one = ExportFileIn {
        path: Some("out/".into()),
        approved: Some(approval.clone()),
        ..of(ExportFormat::Stl, &["fins"], None)
    };
    let e = export(&mut s, one).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
    assert!(!d.path().join("out").exists());

    // Another model than the approved one: conflict, nothing written.
    let stale = ExportApproval {
        model_hash: "0".repeat(64),
        ..approval.clone()
    };
    let e = export(
        &mut s,
        ExportFileIn {
            path: Some("out/".into()),
            approved: Some(stale),
            ..all.clone()
        },
    )
    .unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
    assert!(!d.path().join("out").exists());

    // The approved request writes, and reports the same approval.
    let o = export(
        &mut s,
        ExportFileIn {
            path: Some("out/".into()),
            approved: Some(approval.clone()),
            ..all
        },
    )
    .unwrap();
    assert_eq!(o.approval, Some(approval));
    for n in 1..=3 {
        assert!(d.path().join(format!("out/fins-{n}.stl")).is_file());
    }
}

#[test]
fn a_whole_rocket_write_is_bound_to_its_dry_run_too() {
    let d = kit("ed-approve-glb");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let dry = export(
        &mut s,
        ExportFileIn {
            dry_run: true,
            ..of(ExportFormat::Glb, &[], None)
        },
    )
    .unwrap();
    let approval = dry.approval.expect("a dry run reports its approval");
    assert_eq!(approval.files, ["rocket.glb"]);
    // The file may be saved under any name: the binding is to what is
    // written, not where.
    let o = export(
        &mut s,
        ExportFileIn {
            approved: Some(approval.clone()),
            ..of(ExportFormat::Glb, &[], Some("out/my.glb"))
        },
    )
    .unwrap();
    assert_eq!(o.path, "out/my.glb");
    let stale = ExportApproval {
        model_hash: "f".repeat(64),
        ..approval
    };
    let e = export(
        &mut s,
        ExportFileIn {
            approved: Some(stale),
            ..of(ExportFormat::Glb, &[], Some("out/other.glb"))
        },
    )
    .unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
    assert!(!d.path().join("out/other.glb").exists());
}

// ---- A4: an evaluation error in what the part depends on -----------------

fn codes(e: &ApiError) -> Vec<&str> {
    e.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

#[test]
fn an_evaluation_error_on_the_part_refuses_export_and_preview() {
    // `38 kg` is not a length: the model records the error and evaluates
    // the bore as zero, a disc the model never meant.
    let d = kit_with("ed-eval", |t| {
        replaced(
            &t,
            "offset = \"88 mm\" }\nlength = \"6 mm\"\nod = \"94 mm\"\nid = \"38 mm\"",
            "offset = \"88 mm\" }\nlength = \"6 mm\"\nod = \"94 mm\"\nid = \"38 kg\"",
        )
    });
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let errors: Vec<String> = s
        .model()
        .diagnostics
        .iter()
        .filter(|d| d.severity == rw_model::Severity::Error)
        .map(|d| d.path.clone().unwrap_or_default())
        .collect();
    assert!(
        errors.iter().any(|p| p.starts_with("/c/ring_aft/")),
        "{errors:?}"
    );
    let before = tree(d.path());
    for format in [ExportFormat::Dxf, ExportFormat::Svg, ExportFormat::Stl] {
        for dry_run in [false, true] {
            let i = ExportFileIn {
                dry_run,
                ..of(format, &["ring_aft"], Some("out/ring_aft"))
            };
            let e = export(&mut s, i).unwrap_err();
            assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
            assert!(e.message.contains("ring_aft"), "{e:?}");
            assert!(
                e.diagnostics.iter().any(|d| d
                    .path
                    .as_deref()
                    .is_some_and(|p| p.starts_with("/c/ring_aft/"))),
                "the model's own diagnostics: {e:?}"
            );
        }
    }
    let e = s
        .export_preview(&of(ExportFormat::Dxf, &["ring_aft"], None))
        .unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    assert!(!codes(&e).is_empty());
    // The whole rocket holds the ring: refused too.
    assert!(export(&mut s, of(ExportFormat::Stl, &[], Some("out/rocket.stl"))).is_err());
    assert_eq!(tree(d.path()), before, "nothing was written");

    // A part that does not depend on the ring exports as before.
    export(
        &mut s,
        of(ExportFormat::Dxf, &["ring_fwd"], Some("out/ring_fwd.dxf")),
    )
    .unwrap();
    export(
        &mut s,
        of(ExportFormat::Stl, &["fins"], Some("out/fins.stl")),
    )
    .unwrap();
    s.export_preview(&of(ExportFormat::Stl, &["nose"], None))
        .unwrap();
}

#[test]
fn an_evaluation_error_in_a_cut_child_refuses_the_part_it_cuts() {
    // The vents cut `ring_fwd`; a broken vent radius would put them at the
    // centre, inside the bore, and leave the ring with no vents.
    let d = kit_with("ed-eval-cut", |t| {
        replaced(&t, "radial = \"33 mm\"", "radial = \"33 kg\"")
    });
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let e = export(
        &mut s,
        of(ExportFormat::Dxf, &["ring_fwd"], Some("out/ring_fwd.dxf")),
    )
    .unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    assert!(e.message.contains("vents"), "{e:?}");
    assert!(!d.path().join("out").exists());
    // The aft ring has no vents.
    export(
        &mut s,
        of(ExportFormat::Dxf, &["ring_aft"], Some("out/ring_aft.dxf")),
    )
    .unwrap();
}

#[test]
fn an_evaluation_error_in_a_tabbed_fin_refuses_the_body_it_slots() {
    let d = kit_with("ed-eval-tab", |t| {
        replaced(&t, "tab = { height = \"4 mm\"", "tab = { height = \"4 kg\"")
    });
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let e = export(
        &mut s,
        of(ExportFormat::Stl, &["body"], Some("out/body.stl")),
    )
    .unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    assert!(e.message.contains("fins"), "{e:?}");
    // The nose holds no fin and no cut of them.
    export(
        &mut s,
        of(ExportFormat::Stl, &["nose"], Some("out/nose.stl")),
    )
    .unwrap();
}

// ---- G4: one of a set says how many the set has --------------------------

#[test]
fn one_instance_of_a_set_reports_how_many_the_set_has() {
    let d = kit("ed-count");
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let count = |s: &Session, id: &str| {
        let c = s.model().components.iter().find(|c| c.id == id).unwrap();
        u32::try_from(c.instances.len()).unwrap()
    };
    let n = count(&s, "fins");
    assert!(n > 1);
    let dry = |ids: &[&str]| ExportFileIn {
        dry_run: true,
        ..of(ExportFormat::Stl, ids, None)
    };
    let o = export(&mut s, dry(&["fins", "body"])).unwrap();
    let fins = o.solids.iter().find(|x| x.name == "fins").unwrap();
    assert_eq!((fins.instance, fins.instance_count), (None, Some(n)));
    let body = o.solids.iter().find(|x| x.name == "body").unwrap();
    assert_eq!(count(&s, "body"), 1);
    assert_eq!(body.instance_count, None);
    let all = export(
        &mut s,
        ExportFileIn {
            instances: Some(ExportInstances::All),
            ..dry(&["fins"])
        },
    )
    .unwrap();
    assert_eq!(all.solids.len(), n as usize);
    for (k, x) in all.solids.iter().enumerate() {
        assert_eq!(
            (x.instance, x.instance_count),
            (Some(k as u32 + 1), Some(n))
        );
    }
    let merged = export(
        &mut s,
        ExportFileIn {
            merge: true,
            ..dry(&["body", "fins"])
        },
    )
    .unwrap();
    assert_eq!(merged.solids[0].instance_count, None);
}
