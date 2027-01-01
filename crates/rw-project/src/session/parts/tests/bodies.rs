//! STEP files in `lib/bodies/`: taken in, used by a part, changed, undone, and
//! refused.

use rw_api::{PartImportBodyIn, PartImportBodyOut, PartListIn};
use rw_model::parts::{body_used, uses_body};
use rw_part::bodies::path_of as body_path;
use rw_part::worker::BodyFile;

use super::commands::edit;
use super::told::{copies, open_keeping, turn};
use super::*;

/// Not STEP: the stand-in makes up a cube from how long a file is.
pub(super) const SMALL: &str = "a file of a cube";
const LARGE: &str = "a file of a cube, and it is longer";

fn step(d: &TempDir, name: &str, text: &str) -> String {
    let path = d.path().parent().unwrap().join(format!(
        "{}-{name}",
        d.path().file_name().unwrap().to_string_lossy()
    ));
    std::fs::write(&path, text).unwrap();
    path.to_string_lossy().into_owned()
}

fn ask(path: &str) -> PartImportBodyIn {
    PartImportBodyIn {
        path: path.into(),
        id: Some("battery".into()),
        replace: false,
        dry_run: false,
    }
}

fn import(s: &mut Session, i: PartImportBodyIn) -> Result<PartImportBodyOut, ApiError> {
    match s.execute(&Command::PartImportBody(i), &ctx())? {
        Response::PartImportBody(o) => Ok(o),
        other => panic!("{other:?}"),
    }
}

fn digest(text: &str) -> String {
    BodyFile::new("x", text.as_bytes()).digest
}

/// A project with the body `battery` and a part that is cut with it, both
/// brought by the session's own commands.
fn with_battery(tag: &str) -> (TempDir, Arc<Fake>, Session) {
    let (d, cad, mut s) = project(tag, &[("tray", plain("10 mm"))]);
    let from = step(&d, "b.step", SMALL);
    import(&mut s, ask(&from)).unwrap();
    std::fs::write(d.path().join(file("tray")), cut_with("10 mm", "battery")).unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    s.fill_parts().unwrap();
    assert_eq!(status(&s, "tray"), PartStatus::Current);
    cad.asked();
    (d, cad, s)
}

#[test]
fn an_import_reports_the_file_and_is_one_step() {
    let (d, cad, mut s) = project("bd-in", &[("a", plain("10 mm"))]);
    let from = step(&d, "Battery Pack (v2).STEP", SMALL);
    let before = steps(&s).len();
    let run = s.model.model_hash.clone();

    let dry = PartImportBodyIn {
        dry_run: true,
        ..ask(&from)
    };
    let said = import(&mut s, dry).unwrap();
    assert_eq!((said.body_count, steps(&s).len()), (1, before));
    assert!(!d.path().join(&said.path).exists());

    let out = import(&mut s, ask(&from)).unwrap();
    assert_eq!(
        (&*out.id, &*out.path),
        ("battery", "lib/bodies/battery.step")
    );
    let edge = (1.0 + SMALL.len() as f64).cbrt();
    assert_eq!(out.body_count, 1);
    assert_eq!(out.bodies.len(), 1);
    assert!((out.volume_mm3 - edge.powi(3)).abs() < 1e-3, "{out:?}");
    assert!((out.max_mm[2] - edge).abs() < 1e-3, "{out:?}");
    assert_eq!(out.surfaces["plane"], 6);
    assert!(!out.replaced);
    assert_eq!(disk(&d)[&out.path], SMALL);
    assert_eq!(steps(&s).last().unwrap().1, "Import the body battery");
    assert_eq!(steps(&s).len(), before + 1);
    // It is read once, and no part is built for it.
    assert_eq!(cad.questions().len(), 1);
    assert_eq!(cad.asked(), [""; 0]);
    // The rocket flies as it did.
    assert_eq!(s.model.model_hash, run);
    assert_true(&d, &s);

    // The same file again changes nothing.
    let again = import(&mut s, ask(&from)).unwrap();
    assert!(!again.replaced && again.mutation.files.is_empty());
    assert_eq!(steps(&s).len(), before + 1);

    // Without an id it is called by its file.
    let i = PartImportBodyIn {
        id: None,
        ..ask(&from)
    };
    let id = import(&mut s, i).unwrap().id;
    assert!(id.ends_with("battery_pack_v2"), "{id}");
}

/// Nothing that reads the design's documents is handed a STEP file, and the
/// list of parts tells of it.
#[test]
fn a_body_is_listed_and_is_no_document() {
    let (_d, _, mut s) = with_battery("bd-list");
    let Response::PartList(l) = s
        .execute(&Command::PartList(PartListIn {}), &ctx())
        .unwrap()
    else {
        unreachable!()
    };
    let [b] = &l.bodies[..] else {
        panic!("{:?}", l.bodies)
    };
    assert_eq!((&*b.id, b.bytes), ("battery", SMALL.len() as u64));
    assert_eq!(b.used_by, ["tray"]);
    let files = serde_json::to_string(&s.files()).unwrap();
    assert!(files.contains("tray"), "{files}");
    assert!(!files.contains("battery.step"), "{files}");
    assert!(!files.contains(SMALL), "{files}");
}

/// The contents of the file are in the key of the part, in the lock, and in
/// what identifies the project. A replaced file leaves the part waiting.
#[test]
fn a_replaced_file_leaves_its_parts_pending() {
    let (d, cad, mut s) = with_battery("bd-replace");
    let entry = |s: &Session| s.store.lock().parts["tray"].clone();
    assert!((entry(&s).uses.iter()).any(|u| body_used(u) == Some(("battery", &*digest(SMALL)))));
    let was = (s.model.parts["tray"].key.clone(), s.project_revision());

    let from = step(&d, "b2.step", LARGE);
    let no = import(&mut s, ask(&from)).unwrap_err();
    assert_eq!(no.code, ApiErrorCode::Conflict);
    assert!(no.hint.unwrap().contains("replace"));
    let i = PartImportBodyIn {
        replace: true,
        ..ask(&from)
    };
    let out = import(&mut s, i).unwrap();
    assert!(out.replaced);
    assert_eq!(out.used_by, ["tray"]);
    assert_eq!(cad.asked(), [""; 0]);
    assert_eq!(status(&s, "tray"), PartStatus::Pending);
    assert_ne!(s.model.parts["tray"].key, was.0);
    assert_ne!(s.project_revision(), was.1);
    assert!(
        entry(&s)
            .uses
            .contains(&uses_body("battery", &digest(LARGE)))
    );
    assert_true(&d, &s);
    s.fill_parts().unwrap();
    assert_eq!(cad.asked(), ["tray"]);
    assert_eq!(status(&s, "tray"), PartStatus::Current);

    // A program that saves over the file does the same.
    write(&d, &body_path("battery"), SMALL);
    let r = s.sync_from_disk(Origin::Watcher).unwrap();
    assert!(matches!(r, SyncOutcome::Applied(Some(_))), "{r:?}");
    assert_eq!(status(&s, "tray"), PartStatus::Pending);
    assert_eq!(s.model.parts["tray"].key, was.0);
    s.fill_parts().unwrap();
    assert_eq!(status(&s, "tray"), PartStatus::Current);
    assert_true(&d, &s);
}

/// The bytes are in the project's history: an undo puts them back, and the copy
/// kept before a chat turn has them.
#[test]
fn an_undo_and_a_copy_hold_the_file() {
    let (d, cad, s) = with_battery("bd-undo");
    drop(s);
    let kept = TempDir::new("bd-undo-kept");
    let mut s = open_keeping(&d, &cad, &kept);
    let before = last(&s);
    let from = step(&d, "b2.step", LARGE);
    let i = PartImportBodyIn {
        replace: true,
        ..ask(&from)
    };
    s.execute(&Command::PartImportBody(i), &turn("one"))
        .unwrap();
    let [copy] = &copies(&mut s)[..] else {
        panic!("no copy")
    };
    let held = s.snapshot_files(&copy.id).unwrap();
    assert_eq!(held.sources[&body_path("battery")], SMALL);
    restore(&mut s, &before);
    assert_eq!(disk(&d)[&body_path("battery")], SMALL);
    assert_eq!(status(&s, "tray"), PartStatus::Current);
    assert_true(&d, &s);

    // Without the file the part says what it misses.
    std::fs::remove_file(d.path().join(body_path("battery"))).unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    assert_ne!(status(&s, "tray"), PartStatus::Current);
}

/// One id is a part or a body, never both.
#[test]
fn a_body_and_a_part_do_not_share_an_id() {
    let (d, _, mut s) = with_battery("bd-twin");
    let from = step(&d, "b.step", SMALL);
    let i = PartImportBodyIn {
        id: Some("tray".into()),
        ..ask(&from)
    };
    let no = import(&mut s, i).unwrap_err();
    assert_eq!(no.code, ApiErrorCode::Conflict);
    let twin = json!({ "command": "part_edit", "input": {
        "part": "battery", "ops": [{ "op": "create_part", "name": "Battery" }]
    }});
    let no = s.execute(&serde_json::from_value(twin).unwrap(), &ctx());
    let no = no.unwrap_err();
    assert_eq!(no.code, ApiErrorCode::Conflict, "{no:?}");
    assert!(no.message.contains("lib/bodies/battery.step"), "{no:?}");
}

#[test]
fn a_feature_names_a_body_the_project_has() {
    let (_d, _, mut s) = with_battery("bd-names");
    let tools = |id: &str| {
        json!([{ "op": "change_feature", "feature": "Cut",
                 "set": { "tools": [{ "part": id }] } }])
    };
    let out = edit(&mut s, "tray", tools("batery"));
    let no = out.refused.unwrap();
    assert_eq!(no.candidates[0].name, "battery", "{no:?}");
    assert!(edit(&mut s, "tray", tools("battery")).applied);
}

/// A file the reader refuses, or that ends the worker, comes out as a finding
/// with a code; nothing is written, and asking again asks again.
#[test]
fn a_file_the_kernel_cannot_read_is_refused() {
    let (d, cad, mut s) = project("bd-bad", &[("a", plain("10 mm"))]);
    let from = step(&d, "nose.step", SMALL);
    let was = (disk(&d), steps(&s));
    cad.gone.store(true, Ordering::SeqCst);
    let no = import(&mut s, ask(&from)).unwrap_err();
    assert_ne!(no.code, ApiErrorCode::InvalidInput, "{no:?}");
    cad.gone.store(false, Ordering::SeqCst);

    for (code, said) in [
        (CadErrorCode::BadRequest, "as told"),
        (CadErrorCode::WorkerDied, "the CAD worker stopped"),
        (CadErrorCode::Deadline, "longer than a call may"),
    ] {
        *cad.failing.lock().unwrap() = Some(code);
        let no = import(&mut s, ask(&from)).unwrap_err();
        assert_eq!(no.code, ApiErrorCode::InvalidInput);
        assert_eq!(no.diagnostics[0].code, "RW-E079");
        assert!(no.message.contains(said), "{no:?}");
        assert!(no.message.contains("nose.step"), "{no:?}");
    }
    assert_eq!((disk(&d), steps(&s)), was);
    assert!(!d.path().join("lib/bodies").exists());
    *cad.failing.lock().unwrap() = None;
    import(&mut s, ask(&from)).unwrap();

    let no = import(&mut s, ask("nowhere.step")).unwrap_err();
    assert_eq!(no.code, ApiErrorCode::NotFound);
    let i = PartImportBodyIn {
        id: Some("Nose".into()),
        ..ask(&from)
    };
    assert_eq!(
        import(&mut s, i).unwrap_err().code,
        ApiErrorCode::InvalidInput
    );
}

/// A file put there by hand under a name no part can say.
#[test]
fn a_badly_named_file_is_reported() {
    let (d, _, mut s) = project("bd-name", &[("a", plain("10 mm"))]);
    std::fs::create_dir_all(d.path().join("lib/bodies")).unwrap();
    std::fs::write(d.path().join("lib/bodies/Battery 2.step"), SMALL).unwrap();
    let found = match s.sync_from_disk(Origin::Watcher) {
        Ok(_) => format!("{:?}", s.report.diagnostics),
        Err(e) => format!("{e:?}"),
    };
    assert!(found.contains("lib/bodies/<id>.step"), "{found}");
}
