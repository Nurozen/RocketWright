//! What a person wrote by hand outlives every restore: files the history has no
//! step of, files that are not UTF-8, library files, and a part that did not
//! parse when a step was made. And a restore is a step one can go on from.

use rw_api::FileStatus;

use super::bodies::SMALL;
use super::told::{copies, last_step, open_keeping, put_back, turn};
use super::*;

const ROCKET: &str = "rocket.rw.toml";
const BODY: &str = "lib/bodies/batt.step";

fn span(s: &mut Session, value: &str) -> MutationOut {
    patched(s.execute(&set("/params/span/value", value), &ctx())).unwrap()
}

fn at(d: &TempDir, rel: &str) -> Vec<u8> {
    std::fs::read(d.path().join(rel)).unwrap()
}

/// What the copies `warnings` speak of hold, by the file they were made of.
fn kept(d: &TempDir, warnings: &[String]) -> BTreeMap<String, Vec<u8>> {
    (warnings.iter().flat_map(|w| w.split('`')))
        .filter(|p| p.starts_with(".rw/conflicts/"))
        .map(|p| (p.splitn(4, '/').last().unwrap().to_owned(), at(d, p)))
        .collect()
}

// ---- text no step has -----------------------------------------------------------

/// The rocket's file is changed by hand while a new part is half typed, so the
/// session reads neither. Going back to an earlier step writes over the first.
#[test]
fn a_restore_keeps_a_copy_of_a_file_held_back() {
    let (d, _, mut s) = project("kept-held", &[("a", plain("10 mm"))]);
    let version = last(&s);
    let good = disk(&d)[ROCKET].clone();
    span(&mut s, "61 mm");
    let by_hand = format!("{}\n# by hand\n", disk(&d)[ROCKET]);
    write(&d, ROCKET, &by_hand);
    write(&d, &file("new"), "name = \"half");
    let out = restore(&mut s, &version);
    assert_eq!(disk(&d)[ROCKET], good);
    assert_eq!(
        kept(&d, &out.warnings),
        [(ROCKET.to_owned(), by_hand.into_bytes())].into()
    );
    assert_eq!(s.take_conflicts(), [], "the file itself was replaced");
    // What is half typed is nobody's to touch.
    assert_eq!(at(&d, &file("new")), b"name = \"half");
}

/// Both files were changed while nobody had the project open.
#[test]
fn a_restore_keeps_a_copy_of_what_was_read_but_is_in_no_step() {
    let (d, cad, mut s) = project("kept-open", &[("a", plain("10 mm"))]);
    let version = last(&s);
    span(&mut s, "61 mm");
    drop(s);
    let by_hand = format!("{}\n# by hand\n", disk(&d)[ROCKET]);
    write(&d, ROCKET, &by_hand);
    write(&d, &file("a"), "name = \"half");
    let mut s = open_with(&d, &cad);
    let out = restore(&mut s, &version);
    assert!(!disk(&d)[ROCKET].contains("by hand"));
    let expected = [
        (ROCKET.to_owned(), by_hand.into_bytes()),
        (file("a"), b"name = \"half".to_vec()),
    ];
    assert_eq!(kept(&d, &out.warnings), expected.into());
}

/// Nothing is copied of what a step has.
#[test]
fn a_restore_makes_no_copy_of_what_the_history_has() {
    let (d, _, mut s) = project("kept-none", &[("a", plain("10 mm"))]);
    let version = last(&s);
    span(&mut s, "61 mm");
    hand_edit(&d, &mut s, "a", &plain("12 mm"));
    let out = restore(&mut s, &version);
    assert_eq!(out.warnings, [""; 0]);
    assert!(!d.path().join(crate::journal::CONFLICTS).exists());
}

/// A file somebody saves while a restore of one file is being written is left
/// as it was saved, as in every commit of several.
#[test]
fn a_restore_of_one_file_does_not_write_over_a_save() {
    let (d, _, mut s) = project("kept-race", &[("a", plain("10 mm"))]);
    let version = last(&s);
    span(&mut s, "61 mm");
    let by_hand = format!("{}\n# by hand\n", disk(&d)[ROCKET]);
    let (path, text) = (d.path().join(ROCKET), by_hand.clone());
    on_point(Some(Box::new(move |p| match p {
        Point::Journaled => std::fs::write(&path, &text),
        _ => Ok(()),
    })));
    let out = restore(&mut s, &version);
    on_point(None);
    assert_eq!(disk(&d)[ROCKET], by_hand);
    assert!(out.warnings[0].contains(ROCKET), "{:?}", out.warnings);
}

// ---- library files ----------------------------------------------------------------

#[test]
fn a_library_file_a_copy_replaces_is_kept() {
    let (d, cad, s) = project("kept-lib", &[("a", plain("10 mm"))]);
    drop(s);
    let folder = TempDir::new("kept-lib-copies");
    let mut s = open_keeping(&d, &cad, &folder);
    let (motor, other) = ("lib/motors/x.eng", "lib/motors/y.eng");
    std::fs::create_dir_all(d.path().join("lib/motors")).unwrap();
    std::fs::write(d.path().join(motor), "as it was").unwrap();
    std::fs::write(d.path().join(other), "the same").unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    s.execute(&set("/params/span/value", "70 mm"), &turn("one"))
        .unwrap();
    std::fs::write(d.path().join(motor), [b'5', 0xb0]).unwrap();
    let id = copies(&mut s)[0].id.clone();
    let out = put_back(&mut s, &id, Origin::Ui, false).unwrap();
    assert_eq!(at(&d, motor), b"as it was");
    assert_eq!(
        kept(&d, &out.warnings),
        [(motor.to_owned(), vec![b'5', 0xb0])].into()
    );
}

// ---- a step that changes nothing -----------------------------------------------------

/// Between two steps there may be nothing but what the engine works out again.
/// Undo goes back over them one by one, so each has to be a step it can stand on.
#[test]
fn going_back_over_what_the_engine_worked_out_is_a_step() {
    let (d, _, mut s) = project("kept-lock", &[("a", plain("10 mm"))]);
    span(&mut s, "61 mm");
    let target = last(&s);
    std::fs::remove_file(d.path().join(PART_LOCK)).unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    s.fill_parts().unwrap();
    let before = (disk(&d), steps(&s).len());
    let out = restore(&mut s, &target);
    assert_eq!(out.step, Some(last(&s)), "{:?}", out.warnings);
    assert_eq!((disk(&d), steps(&s).len()), (before.0, before.1 + 1));
    let step = last_step(&s);
    assert_eq!(step.tool.as_deref(), Some("history_restore"));
    assert_eq!(
        (step.title, step.files),
        (format!("Restore {target}"), vec![])
    );
    // Who asks for it again is there already.
    assert_eq!(restore(&mut s, &target).step, None);
    assert_eq!(steps(&s).len(), before.1 + 1);
}

/// To go back to where the history stands is no step.
#[test]
fn going_back_to_where_it_stands_is_no_step() {
    let (d, _, mut s) = project("kept-here", &[("a", plain("10 mm"))]);
    hand_edit(&d, &mut s, "a", &plain("12 mm"));
    let here = last(&s);
    s.fill_parts().unwrap();
    assert_ne!(last(&s), here, "a fill");
    for version in [here, last(&s)] {
        assert_eq!(restore(&mut s, &version).step, None, "{version}");
    }
}

// ---- a part that does not parse when a step is made ------------------------------------

/// Nobody deleted it: the step has the text it last had.
#[test]
fn a_part_that_did_not_parse_at_open_is_not_deleted_in_a_step() {
    let (d, cad, s) = project("kept-typo", &[("a", plain("10 mm")), ("b", plain("5 mm"))]);
    drop(s);
    let good = disk(&d)[&file("a")].clone();
    write(&d, &file("a"), &good.replace("name = ", "name "));
    let mut s = open_with(&d, &cad);
    let out = span(&mut s, "61 mm");
    let version = out.step.unwrap();
    let step = last_step(&s);
    let changed: Vec<_> = step.files.iter().map(|f| (&*f.path, f.status)).collect();
    assert_eq!(changed, [(ROCKET, FileStatus::M)]);
    // Mended, and somebody goes back to that step.
    let mended = good.replace("Block", "Mended");
    hand_edit(&d, &mut s, "a", &mended);
    s.fill_parts().unwrap();
    span(&mut s, "62 mm");
    restore(&mut s, &version);
    assert_eq!(disk(&d)[&file("a")], good);
    s.fill_parts().unwrap();
    assert_eq!(status(&s, "a"), PartStatus::Current);
    assert_true(&d, &s);
}

/// The same for one that no step ever had: there is nothing to go back to, so
/// it is left as it is.
#[test]
fn a_part_no_step_could_have_is_left_alone() {
    let d = TempDir::new("kept-first");
    fixture_project(d.path());
    write(&d, &file("a"), "name = \"half");
    let cad = Fake::new();
    let mut s = open_with(&d, &cad);
    let version = span(&mut s, "61 mm").step.unwrap();
    hand_edit(&d, &mut s, "a", &plain("10 mm"));
    s.fill_parts().unwrap();
    let other = span(&mut s, "62 mm").step.unwrap();
    let now = disk(&d)[&file("a")].clone();
    restore(&mut s, &version);
    assert_eq!(disk(&d)[&file("a")], now);
    assert_eq!(status(&s, "a"), PartStatus::Current);
    assert_true(&d, &s);
    restore(&mut s, &other);
    assert_true(&d, &s);
}

// ---- files that are not UTF-8 -----------------------------------------------------------

/// A STEP file with a name in Latin-1, as some programs write it.
fn latin() -> Vec<u8> {
    [SMALL.as_bytes(), b" 'Batterietr\xe4ger'"].concat()
}

#[test]
fn a_restore_leaves_the_bytes_of_a_file_it_does_not_change() {
    let (d, _, mut s) = project("kept-bytes", &[("a", plain("10 mm"))]);
    std::fs::create_dir_all(d.path().join("lib/bodies")).unwrap();
    std::fs::write(d.path().join(BODY), latin()).unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    let with = last(&s);
    span(&mut s, "61 mm");
    let out = restore(&mut s, &with);
    let files: Vec<&str> = out.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, [ROCKET]);
    assert_eq!(at(&d, BODY), latin());

    // One that was deleted comes back as it was, byte for byte.
    std::fs::remove_file(d.path().join(BODY)).unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    restore(&mut s, &with);
    assert_eq!(at(&d, BODY), latin());
    assert_eq!(
        s.sync_from_disk(Origin::Watcher).unwrap(),
        SyncOutcome::Unchanged
    );
}

/// A comment in Latin-1 in the rocket's own file outlives an edit, its undo and
/// the copy from before an agent's turn.
#[test]
fn a_source_that_is_not_utf8_keeps_its_bytes() {
    let (d, cad, s) = project("kept-latin", &[("a", plain("10 mm"))]);
    drop(s);
    let folder = TempDir::new("kept-latin-copies");
    let mut text = at(&d, ROCKET);
    text.extend(b"\n# Tr\xe4ger \xf4\x8f\x9f\xa4\n");
    std::fs::write(d.path().join(ROCKET), &text).unwrap();
    let mut s = open_keeping(&d, &cad, &folder);
    let version = last(&s);
    let note = b"# Tr\xe4ger \xf4\x8f\x9f\xa4\n";
    s.execute(&set("/params/span/value", "70 mm"), &turn("one"))
        .unwrap();
    assert!(at(&d, ROCKET).ends_with(note));
    assert_ne!(at(&d, ROCKET), text);
    restore(&mut s, &version);
    assert_eq!(at(&d, ROCKET), text);
    span(&mut s, "71 mm");
    let id = copies(&mut s)[0].id.clone();
    put_back(&mut s, &id, Origin::Ui, false).unwrap();
    assert_eq!(at(&d, ROCKET), text);
}

/// Steps from before the history held bytes have U+FFFD in place of what they
/// could not say. Going back to one does not write that.
#[test]
fn a_step_that_could_not_hold_the_bytes_does_not_replace_them() {
    let (d, cad, mut s) = project("kept-lossy", &[("a", plain("10 mm"))]);
    std::fs::create_dir_all(d.path().join("lib/bodies")).unwrap();
    let lossy = String::from_utf8_lossy(&latin()).into_owned();
    std::fs::write(d.path().join(BODY), &lossy).unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    let with = last(&s);
    drop(s);
    std::fs::write(d.path().join(BODY), latin()).unwrap();
    let mut s = open_with(&d, &cad);
    span(&mut s, "61 mm");
    restore(&mut s, &with);
    assert_eq!(at(&d, BODY), latin());
    assert_true(&d, &s);
}
