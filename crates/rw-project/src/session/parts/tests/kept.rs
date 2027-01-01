//! What a person wrote by hand outlives every restore.

use super::bodies::SMALL;
use super::told::{copies, open_keeping, put_back, turn};
use super::*;

const ROCKET: &str = "rocket.rw.toml";
const BODY: &str = "lib/bodies/batt.step";

fn span(s: &mut Session, value: &str) -> MutationOut {
    patched(s.execute(&set("/params/span/value", value), &ctx())).unwrap()
}

fn at(d: &TempDir, rel: &str) -> Vec<u8> {
    std::fs::read(d.path().join(rel)).unwrap()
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
