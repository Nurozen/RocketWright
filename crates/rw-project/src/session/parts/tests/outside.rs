//! Files that somebody edits by hand while the project is open, and that the
//! session has not taken in: because they do not parse, because another file
//! does not, or because they were saved this instant. Nothing written there is
//! lost, and no command says it wrote what it did not.

use super::commands::{done, get, try_edit, with_shroud};
use super::*;

const ROCKET: &str = "rocket.rw.toml";

fn height(value: &str) -> serde_json::Value {
    json!({ "part": "shroud", "ops": [{ "op": "set_param", "name": "height", "value": value }] })
}

/// Saves `text` as an editor would and lets the session look.
fn saved(d: &TempDir, s: &mut Session, rel: &str, text: &str) {
    write(d, rel, text);
    let r = s.sync_from_disk(Origin::Watcher).unwrap();
    assert!(matches!(r, SyncOutcome::ParseError(_)), "{r:?}");
}

#[test]
fn a_file_that_does_not_parse_is_not_written_over() {
    let (d, _, mut s) = with_shroud("out-broken");
    let path = file("shroud");
    let good = disk(&d)[&path].clone();
    let half = good.replace(
        "description = \"\"",
        "description = \"typed by hand\"\nvalue = ",
    );
    saved(&d, &mut s, &path, &half);
    let before = steps(&s);
    for input in [
        height("30 mm"),
        json!({ "part": "shroud", "ops": [{ "op": "describe_part", "name": "New" }] }),
        json!({ "part": "shroud", "ops": [{ "op": "delete_part" }] }),
        json!({ "part": "shroud", "ops": [{ "op": "describe_part", "name": "New" }], "dry_run": true }),
    ] {
        let e = try_edit(&mut s, input).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
        assert!(
            e.message.contains(&path) && !e.diagnostics.is_empty(),
            "{e:?}"
        );
    }
    assert_eq!(disk(&d)[&path], half);

    // The same for the rocket's own file.
    let good = disk(&d)[ROCKET].clone();
    let half = format!("{good}\n[params.typed]\nvalue = ");
    saved(&d, &mut s, ROCKET, &half);
    let e = s.execute(&set("/params/span/value", "61 mm"), &ctx());
    let e = e.unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    assert!(e.message.contains(ROCKET), "{e:?}");
    assert_eq!(disk(&d)[ROCKET], half);
    assert_eq!(steps(&s), before);
}

#[test]
fn a_restore_keeps_a_copy_of_what_did_not_parse() {
    let (d, _, mut s) = with_shroud("out-restore");
    let path = file("shroud");
    let good = disk(&d)[&path].clone();
    let version = last(&s);
    done(&mut s, "shroud", height("30 mm")["ops"].clone());
    let half = "name = \"typed by hand";
    saved(&d, &mut s, &path, half);
    let out = restore(&mut s, &version);
    assert_eq!(disk(&d)[&path], good);
    let [said] = &out.warnings[..] else {
        panic!("{:?}", out.warnings)
    };
    let copy = said.split('`').find(|p| p.starts_with(".rw/conflicts/"));
    let copy = copy.unwrap_or_else(|| panic!("{said}"));
    assert_eq!(std::fs::read_to_string(d.path().join(copy)).unwrap(), half);
    assert_eq!(s.take_conflicts(), [], "the file itself was replaced");
}

/// One file that does not parse keeps the session from reading the others.
#[test]
fn a_file_held_back_by_another_is_not_written() {
    let (d, _, mut s) = with_shroud("out-held");
    let path = file("shroud");
    let revision = get(&mut s, "shroud").revision;
    let rocket = disk(&d)[ROCKET].clone();
    let by_hand = disk(&d)[&path].replace("\"20 mm\"", "\"25 mm\"");
    write(&d, &path, &by_hand);
    saved(&d, &mut s, ROCKET, "name = \"half");

    let before = steps(&s);
    let mut input = height("30 mm");
    input["if_revision"] = json!(revision);
    let e = try_edit(&mut s, input).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict, "{e:?}");
    assert!(e.message.contains(&path), "{e:?}");
    assert!(e.hint.as_deref().unwrap().contains(ROCKET), "{e:?}");
    assert_eq!(
        (disk(&d)[&path].as_str(), steps(&s)),
        (by_hand.as_str(), before)
    );

    // A part nobody touched is free meanwhile, and the edit is taken in when
    // the other file is mended.
    write(&d, ROCKET, &rocket);
    s.sync_from_disk(Origin::Watcher).unwrap();
    assert_eq!(get(&mut s, "shroud").params[0].value, "25 mm");
    done(&mut s, "shroud", height("30 mm")["ops"].clone());
    assert_eq!(get(&mut s, "shroud").params[0].value, "30 mm");
}

/// Saved between the look at the disk and the write.
#[test]
fn an_edit_that_met_another_does_not_say_it_is_written() {
    let (d, _, mut s) = with_shroud("out-met");
    let path = file("shroud");
    let by_hand = disk(&d)[&path].replace("\"20 mm\"", "\"25 mm\"");
    let (at, text) = (d.path().join(&path), by_hand.clone());
    on_point(Some(Box::new(move |p| match p {
        Point::Journaled => std::fs::write(&at, &text),
        _ => Ok(()),
    })));
    let out = try_edit(&mut s, height("30 mm"));
    on_point(None);
    let out = out.unwrap();
    assert!(!out.applied, "{}", out.summary);
    assert!(out.summary.contains(&path), "{}", out.summary);
    assert!(
        out.mutation.warnings.iter().any(|w| w.contains(&path)),
        "{:?}",
        out.mutation.warnings
    );
    assert_eq!(disk(&d)[&path], by_hand);
}
