//! The destination and model guards of an export, on copies of
//! `fixtures/printable-kit`: protection that errs towards a source in any
//! letter case, a destination judged again right before the write, two
//! names the disk takes for one file, component ids that a diagnostic's
//! path spells ambiguously, and which model errors refuse which export.

use std::collections::BTreeMap;
use std::path::Path;

use rw_api::{CallCtx, Command, Origin, Response};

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

fn dry(i: ExportFileIn) -> ExportFileIn {
    ExportFileIn {
        dry_run: true,
        path: None,
        ..i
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

fn codes(e: &ApiError) -> Vec<&str> {
    e.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

/// True when the disk under `dir` takes `a` and `b` for one name.
fn one_name_on_disk(dir: &Path, a: &str, b: &str) -> bool {
    let probe = dir.join("probe");
    std::fs::create_dir_all(&probe).unwrap();
    std::fs::write(probe.join(a), b"a").unwrap();
    let same = probe.join(b).exists();
    std::fs::remove_dir_all(&probe).unwrap();
    same
}

// ---- protection errs towards a source, in any letter case ----------------

/// `target/` never holds sources, but `Target/` does: a manifest may put
/// the model there. Its folder is judged under the name the disk gives it.
#[test]
fn a_source_folder_named_like_an_output_folder_is_still_protected() {
    let d = kit_with("eg-case-top", |t| t);
    let root = d.path();
    std::fs::create_dir_all(root.join("Target")).unwrap();
    std::fs::rename(
        root.join("rocket.rw.toml"),
        root.join("Target/rocket.rw.toml"),
    )
    .unwrap();
    let manifest = root.join("rocketwright.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        replaced(
            &text,
            "format = 1\n",
            "format = 1\nmodel = \"Target/rocket.rw.toml\"\n",
        ),
    )
    .unwrap();
    let mut s = Session::open(root, SessionOptions::writer()).unwrap();
    assert!(
        s.model().components.iter().any(|c| c.id == "fins"),
        "the model loads from Target/"
    );
    let before = tree(root);
    let mut paths = vec!["Target/rocket.rw.toml", "Target/ROCKET.RW.TOML"];
    // On a disk that ignores case, `target/` is the folder `Target/`.
    if one_name_on_disk(root, "Q", "q") {
        paths.extend(["target/rocket.rw.toml", "TARGET/Rocket.rw.toml"]);
    }
    for path in paths {
        for i in [
            of(ExportFormat::Stl, &["fins"], Some(path)),
            of(ExportFormat::Glb, &[], Some(path)),
        ] {
            let e = export(&mut s, i).unwrap_err();
            assert_eq!(e.code, ApiErrorCode::InvalidInput, "{path}: {e:?}");
            assert!(e.message.contains("a project source file"), "{path}: {e:?}");
        }
    }
    assert_eq!(tree(root), before, "nothing was written");
}

/// An output folder under its exact name holds no source: a file there is
/// an export like any other.
#[test]
fn an_output_folder_under_its_own_name_takes_any_file() {
    let d = kit_with("eg-case-out", |t| t);
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    export(
        &mut s,
        of(ExportFormat::Stl, &["fins"], Some("renders/rocket.rw.toml")),
    )
    .unwrap();
    assert!(d.path().join("renders/rocket.rw.toml").is_file());
}

/// The rule that decides it, on paths alone.
#[test]
fn protection_judges_the_top_folder_by_its_exact_name() {
    let d = TempDir::new("eg-case-rule");
    let root = d.path().canonicalize().unwrap();
    for (rel, protect) in [
        ("rocket.rw.toml", true),
        ("ROCKET.RW.TOML", true),
        ("Target/rocket.rw.toml", true),
        ("Target/Parts/x.RW.toml", true),
        ("target/rocket.rw.toml", false),
        ("renders/rocket.rw.toml", false),
        ("Renders/rocket.rw.toml", true),
        ("exports/fins.stl", false),
        ("configs/x.rw.json", true),
    ] {
        assert_eq!(
            protected(&root, &root.join(rel)).is_some(),
            protect,
            "{rel}"
        );
    }
    // A folder in another case beside an output folder's exact name: the
    // disk may resolve the one to the other, so the name is not trusted.
    std::fs::create_dir_all(root.join("Runs")).unwrap();
    if !root.join("runs").exists() {
        assert!(protected(&root, &root.join("runs/rocket.rw.toml")).is_some());
    }
}

// ---- the destination is judged again right before the write ------------

/// A folder replaced by a link into the project while the export was built
/// is a conflict: the write never follows it to the model.
#[cfg(unix)]
#[test]
fn a_folder_replaced_by_a_link_before_the_write_is_a_conflict() {
    let d = kit_with("eg-race-link", |t| t);
    let root = d.path();
    std::fs::create_dir_all(root.join("renders")).unwrap();
    let names = vec!["rocket.rw.toml".to_string()];
    let to = targets(root, Some("renders/"), &names, false).unwrap();
    let model = std::fs::read(root.join("rocket.rw.toml")).unwrap();
    // Meanwhile: the folder becomes a link to the project.
    std::fs::remove_dir(root.join("renders")).unwrap();
    std::os::unix::fs::symlink(root, root.join("renders")).unwrap();
    let computed = Computed {
        out: ExportOut::default(),
        files: vec![FileBytes {
            name: names[0].clone(),
            bytes: b"solid".to_vec(),
        }],
    };
    let e = deliver(computed.clone(), &to, false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
    assert!(e.message.contains("renders/rocket.rw.toml"), "{e:?}");
    assert_eq!(std::fs::read(root.join("rocket.rw.toml")).unwrap(), model);
    // A dry run writes nowhere and still answers.
    assert!(deliver(computed, &to, true).is_ok());
}

/// The same for a folder replaced by another folder, and for a target
/// outside the project when outside is not allowed.
#[cfg(unix)]
#[test]
fn a_folder_swapped_before_the_write_is_a_conflict() {
    let d = kit_with("eg-race-dir", |t| t);
    let root = d.path();
    std::fs::create_dir_all(root.join("out")).unwrap();
    let names = vec!["a.stl".to_string(), "b.stl".to_string()];
    let to = targets(root, Some("out/"), &names, false).unwrap();
    std::fs::rename(root.join("out"), root.join("old")).unwrap();
    std::fs::create_dir_all(root.join("out")).unwrap();
    let computed = Computed {
        out: ExportOut::default(),
        files: names
            .iter()
            .map(|n| FileBytes {
                name: n.clone(),
                bytes: b"x".to_vec(),
            })
            .collect(),
    };
    let e = deliver(computed.clone(), &to, false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
    assert!(!root.join("out/a.stl").exists() && !root.join("old/a.stl").exists());

    // A folder of the project that becomes a link outside it.
    let away = TempDir::new("eg-race-away");
    std::fs::remove_dir(root.join("out")).unwrap();
    let to = targets(root, Some("old/"), &names, false).unwrap();
    std::fs::remove_dir(root.join("old")).unwrap();
    std::os::unix::fs::symlink(away.path(), root.join("old")).unwrap();
    let e = deliver(computed, &to, false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
    assert_eq!(std::fs::read_dir(away.path()).unwrap().count(), 0);
}

// ---- two names the disk takes for one file -------------------------------

const NFC: &str = "caf\u{e9}";
const NFD: &str = "cafe\u{301}";

/// Names in two Unicode forms are one file on a disk that normalizes
/// (macOS by default): asked of the disk before anything is written, in a
/// folder that exists and in one the write makes.
#[test]
fn names_the_disk_takes_for_one_are_refused_before_any_write() {
    let d = kit_with("eg-nfd", |t| t);
    let root = d.path();
    let one = one_name_on_disk(root, &format!("{NFC}.stl"), &format!("{NFD}.stl"));
    let names = vec![format!("{NFC}.stl"), format!("{NFD}.stl")];
    let computed = || Computed {
        out: ExportOut::default(),
        files: names
            .iter()
            .map(|n| FileBytes {
                name: n.clone(),
                bytes: n.as_bytes().to_vec(),
            })
            .collect(),
    };
    for folder in ["new/deeper/", "out/"] {
        if folder == "out/" {
            std::fs::create_dir_all(root.join("out")).unwrap();
        }
        let to = targets(root, Some(folder), &names, false).unwrap();
        let before = tree(root);
        let r = deliver(computed(), &to, false);
        if one {
            let e = r.unwrap_err();
            assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
            assert!(e.message.contains("one file on this disk"), "{e:?}");
            assert_eq!(tree(root), before, "{folder}: nothing written");
            assert!(!root.join("new").exists(), "the folders made are gone");
        } else {
            r.unwrap();
            assert_eq!(std::fs::read_dir(root.join(folder)).unwrap().count(), 2);
        }
    }
}

/// The same through the session: two components whose ids differ only in
/// Unicode form, exported with their parent's children.
#[test]
fn components_whose_names_the_disk_takes_for_one_are_refused() {
    let d = kit_with("eg-nfd-kit", |t| {
        let t = replaced(&t, "[c.bulkhead]", &format!("[c.\"{NFC}\"]"));
        replaced(&t, "[c.ring_aft]", &format!("[c.\"{NFD}\"]"))
    });
    let root = d.path();
    let one = one_name_on_disk(root, &format!("{NFC}.stl"), &format!("{NFD}.stl"));
    let mut s = Session::open(root, SessionOptions::writer()).unwrap();
    let before = tree(root);
    let i = ExportFileIn {
        include_children: true,
        ..of(ExportFormat::Stl, &["body"], Some("out/"))
    };
    let r = export(&mut s, i);
    if one {
        let e = r.unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
        assert_eq!(tree(root), before, "nothing written");
        assert!(!root.join("out").exists());
    } else {
        r.unwrap();
    }
}

// ---- a diagnostic is matched to every id its path may spell --------------

/// A dotted id is spelled with `/` in a diagnostic's path
/// (`/c/ring/aft/id`); the error still refuses the part.
#[test]
fn an_error_in_a_component_with_a_dot_or_slash_in_its_id_refuses_it() {
    for id in ["ring.aft", "ring/aft", "ring~aft"] {
        let d = kit_with("eg-dotted", |t| {
            let t = replaced(&t, "[c.ring_aft]", &format!("[c.\"{id}\"]"));
            replaced(
                &t,
                "offset = \"88 mm\" }\nlength = \"6 mm\"\nod = \"94 mm\"\nid = \"38 mm\"",
                "offset = \"88 mm\" }\nlength = \"6 mm\"\nod = \"94 mm\"\nid = \"38 kg\"",
            )
        });
        let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
        assert!(s.model().components.iter().any(|c| c.id == id), "{id}");
        let before = tree(d.path());
        for format in [ExportFormat::Dxf, ExportFormat::Stl] {
            let i = of(format, &[id], Some("out/"));
            let e = export(&mut s, i.clone()).unwrap_err();
            assert_eq!(e.code, ApiErrorCode::InvalidInput, "{id}: {e:?}");
            assert!(codes(&e).contains(&"RW-E023"), "{id}: {e:?}");
            assert!(e.message.contains(&format!("`{id}`")), "{id}: {e:?}");
            assert!(export(&mut s, dry(i.clone())).is_err(), "{id}");
            assert!(s.export_preview(&i).is_err(), "{id}");
        }
        // The body's children bring it.
        let i = ExportFileIn {
            include_children: true,
            ..of(ExportFormat::Stl, &["body"], Some("out/"))
        };
        assert!(export(&mut s, i).is_err(), "{id}");
        assert_eq!(tree(d.path()), before, "{id}: nothing written");
        // A part that does not hold it exports.
        export(&mut s, of(ExportFormat::Stl, &["nose"], Some("out/"))).unwrap();
    }
}

// ---- which model errors refuse which export ------------------------------

/// An error that names no component refuses every format, the whole-rocket
/// ones that are not solids too; an error inside a component keeps their
/// behaviour.
#[test]
fn an_error_that_names_no_component_refuses_every_format() {
    let d = kit_with("eg-include", |t| {
        format!("include = [\"parts/vents.rw.toml\"]\n{t}")
    });
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = tree(d.path());
    for format in [
        ExportFormat::Glb,
        ExportFormat::Ork,
        ExportFormat::Rasp,
        ExportFormat::Csv,
    ] {
        let i = ExportFileIn {
            run: (format == ExportFormat::Csv).then(|| "flight".to_string()),
            ..of(format, &[], Some(&format!("out/rocket.{}", format.name())))
        };
        let e = export(&mut s, i.clone()).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{format:?}: {e:?}");
        assert!(e.message.contains("`/include`"), "{format:?}: {e:?}");
        assert!(export(&mut s, dry(i)).is_err(), "{format:?}");
    }
    assert_eq!(tree(d.path()), before, "nothing written");

    // A value error inside a component: glb exports.
    let d = kit_with("eg-inside", |t| {
        replaced(&t, "radial = \"33 mm\"", "radial = \"33 kg\"")
    });
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    export(&mut s, of(ExportFormat::Glb, &[], Some("out/rocket.glb"))).unwrap();
    export(&mut s, of(ExportFormat::Ork, &[], Some("out/rocket.ork"))).unwrap();
}

/// A model file that does not load answers with its load error, for a
/// part, the whole rocket, a whole-rocket format and the preview.
#[test]
fn a_model_file_that_does_not_load_answers_with_its_load_error() {
    for (tag, edit) in [
        (
            "eg-load-field",
            ("od = \"94 mm\"\nid = \"38 mm\"", "od = \"94 mm\""),
        ),
        (
            "eg-load-parse",
            ("name = \"Body tube\"", "name = \"Body tube"),
        ),
    ] {
        let d = kit_with(tag, |t| replaced(&t, edit.0, edit.1));
        let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
        for i in [
            of(ExportFormat::Stl, &["nose"], Some("out/")),
            of(ExportFormat::Stl, &[], Some("out/rocket.stl")),
            of(ExportFormat::Glb, &[], Some("out/rocket.glb")),
        ] {
            let e = export(&mut s, dry(i)).unwrap_err();
            assert_eq!(e.code, ApiErrorCode::InvalidInput, "{tag}: {e:?}");
            assert!(e.message.contains("rocket.rw.toml"), "{tag}: {e:?}");
            assert!(!e.diagnostics.is_empty(), "{tag}: {e:?}");
            assert!(
                e.diagnostics
                    .iter()
                    .all(|d| d.file.as_deref() == Some("rocket.rw.toml")),
                "{tag}: {e:?}"
            );
        }
        let e = s
            .export_preview(&of(ExportFormat::Stl, &["nose"], None))
            .unwrap_err();
        assert!(e.message.contains("rocket.rw.toml"), "{tag}: {e:?}");
    }
}

/// A simulation or a configuration the export does not use has no part in
/// any solid: its error refuses nothing.
#[test]
fn an_error_in_a_sim_or_a_config_refuses_no_part_export() {
    let d = kit_with("eg-sim", |t| t);
    let root = d.path();
    std::fs::create_dir_all(root.join("sims")).unwrap();
    std::fs::write(
        root.join("sims/windy.rw.toml"),
        "name = \"Windy\"\nconfig = \"default\"\n\n[launch]\nrail_length = \"1 kg\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("configs/other.rw.toml"),
        "name = \"Other\"\n\n[deploy.chute]\nevent = \"apogee\"\ndelay = \"2 kg\"\n",
    )
    .unwrap();
    let mut s = Session::open(root, SessionOptions::writer()).unwrap();
    let errors: Vec<String> = s
        .model()
        .diagnostics
        .iter()
        .filter(|d| d.severity == rw_model::Severity::Error)
        .filter_map(|d| d.path.clone())
        .collect();
    assert!(
        errors.iter().any(|p| p.starts_with("/sims/windy/"))
            && errors.iter().any(|p| p.starts_with("/configs/other/")),
        "{errors:?}"
    );
    for i in [
        of(ExportFormat::Stl, &["nose"], Some("out/")),
        of(ExportFormat::ThreeMf, &[], Some("out/rocket.3mf")),
        of(ExportFormat::Stl, &[], Some("out/rocket.stl")),
        of(ExportFormat::Glb, &[], Some("out/rocket.glb")),
    ] {
        export(&mut s, dry(i)).unwrap();
    }
    s.export_preview(&of(ExportFormat::Stl, &["nose"], None))
        .unwrap();
}

/// `include_children` brings what the planner brings: never the next
/// section of the axial chain. An error there refuses nothing.
#[test]
fn an_error_in_the_next_section_does_not_refuse_a_parent_with_children() {
    let d = kit_with("eg-axial", |t| {
        replaced(
            &t,
            "length = \"60 mm\"\nfore_od",
            "length = \"60 kg\"\nfore_od",
        )
    });
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let i = ExportFileIn {
        include_children: true,
        ..of(ExportFormat::Stl, &["body"], None)
    };
    export(&mut s, dry(i)).unwrap();
    // The boattail itself is refused.
    assert!(export(&mut s, dry(of(ExportFormat::Stl, &["boattail"], None))).is_err());
}

/// Only a fin set with a tab cuts a slot, and only when slots are on: an
/// error in a fin set without one, or with slots off, leaves its host.
#[test]
fn an_error_in_a_fin_set_that_cuts_no_slot_does_not_refuse_its_host() {
    let d = kit_with("eg-untabbed", |t| {
        replaced(
            &t,
            "sweep = \"50 mm\"\nthickness = \"6 mm\"",
            "sweep = \"50 kg\"\nthickness = \"6 mm\"",
        )
    });
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    export(&mut s, dry(of(ExportFormat::Stl, &["body"], None))).unwrap();
    let e = export(&mut s, dry(of(ExportFormat::Stl, &["fins_airfoil"], None))).unwrap_err();
    assert!(e.message.contains("`fins_airfoil`"), "{e:?}");

    let d = kit_with("eg-noslots", |t| {
        replaced(&t, "span = \"80 mm\"\nsweep", "span = \"80 kg\"\nsweep")
    });
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let e = export(&mut s, dry(of(ExportFormat::Stl, &["body"], None))).unwrap_err();
    assert!(e.message.contains("`fins`"), "{e:?}");
    let i = ExportFileIn {
        tab_slots: Some(false),
        ..of(ExportFormat::Stl, &["body"], None)
    };
    export(&mut s, dry(i)).unwrap();
}
