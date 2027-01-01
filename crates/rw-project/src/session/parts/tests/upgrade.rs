//! Parts made with another CAD version (R12.2): each is built again and told
//! about, and nothing is written over until somebody says so.

use rw_api::{PartBuildState as State, PartUpgradeResult as Result_};

use super::commands::{done, edit, get, with_shroud};
use super::*;

fn of(s: &Session, id: &str) -> rw_api::PartEntry {
    let all = s.part_list().parts;
    all.into_iter().find(|p| p.id == id).unwrap()
}

/// `a`, `b` and `c` built by `pin-1`, and what is on disk then.
fn made(tag: &str) -> (TempDir, BTreeMap<String, String>) {
    let parts = [
        ("a", plain("10 mm")),
        ("b", plain("20 mm")),
        ("c", plain("30 mm")),
    ];
    let (d, _, s) = project(tag, &parts);
    assert_eq!(of(&s, "a").upgrade, None, "its own numbers");
    let was = disk(&d);
    (d, was)
}

#[test]
fn a_planted_difference_is_reported_and_nothing_is_written_over() {
    let (d, was) = made("pu-planted");
    let cad = Fake::of("pin-2", 1.0);
    // One part comes out a little larger, and another one not at all.
    *cad.rework.lock().unwrap() = Some(Box::new(|b, built, _| {
        if b.part.id == "a" {
            built.summary.volume *= 1.001;
            built.summary.max[0] += 0.5;
        }
    }));
    cad.during(|b| (b.part.id == "b").then_some(CadErrorCode::Deadline));
    let mut s = open_with(&d, &cad);
    let steps_before = steps(&s);
    let up = of(&s, "a").upgrade.unwrap();
    assert_eq!(up.result, Result_::Waiting);
    assert_eq!(
        (up.built_with.as_str(), up.now.as_str()),
        ("pin-1", "pin-2")
    );
    assert_eq!(of(&s, "a").state, State::Current);

    s.fill_parts().unwrap();
    let a = of(&s, "a");
    let up = a.upgrade.unwrap();
    assert_eq!((a.state, up.result), (State::Differs, Result_::Differs));
    assert_eq!(up.changes.len(), 2, "{up:?}");
    assert_eq!(up.changes[0], "volume 21.021 mm^3, was 21 mm^3 (+0.1%)");
    assert!(up.changes[1].starts_with("box "), "{up:?}");
    let said = a.state_message.unwrap();
    for part in ["pin-1", "pin-2", &up.changes[0]] {
        assert!(said.contains(part), "{said}");
    }
    let b = of(&s, "b");
    let up = b.upgrade.unwrap();
    assert_eq!((b.state, up.result), (State::Differs, Result_::CannotBuild));
    assert!(up.changes[0].contains("cad_deadline"), "{up:?}");
    let c = of(&s, "c");
    assert_eq!(c.state, State::Current);
    assert_eq!(c.upgrade.unwrap().result, Result_::Agrees);

    assert_eq!(disk(&d), was, "told, not written");
    assert_eq!(steps(&s), steps_before);
    assert_eq!(volume(&s, "a"), 21e-9);
    assert!(get(&mut s, "b").rebuilt.is_none());

    // There is nothing to take of a part that cannot be built.
    let accept = json!([{ "op": "accept_rebuilt" }]);
    let no = edit(&mut s, "b", accept.clone()).refused.unwrap();
    assert!(no.messages[0].contains("cannot build"), "{no:?}");
    assert_eq!(disk(&d), was);
    done(&mut s, "a", accept);
    assert_eq!(volume(&s, "a"), 21.021e-9);
    assert_eq!(of(&s, "a").upgrade, None);
    assert_eq!(volume(&s, "b"), 41e-9, "only the one that was asked for");
    assert_true(&d, &s);
}

/// A command run by itself, as `rw part edit` is: no filler has looked at the
/// parts, and the session ends with it.
#[test]
fn a_difference_nobody_has_looked_at_yet_is_compared_and_taken_at_once() {
    let (d, was) = made("pu-alone");
    let accept = json!([{ "op": "accept_rebuilt" }]);
    let cad = Fake::of("pin-2", 1.0);
    *cad.rework.lock().unwrap() = Some(Box::new(|b, built, _| {
        if b.part.id == "a" {
            built.summary.volume *= 1.001;
        }
    }));
    cad.during(|b| (b.part.id == "b").then_some(CadErrorCode::Deadline));

    let no = edit(&mut open_with(&d, &cad), "b", accept.clone()).refused;
    let no = no.unwrap();
    assert!(no.messages[0].contains("cannot build"), "{no:?}");
    let no = edit(&mut open_with(&d, &cad), "c", accept.clone()).refused;
    assert!(no.is_some(), "it comes out the same");
    assert_eq!(disk(&d), was);

    let mut s = open_with(&d, &cad);
    done(&mut s, "a", accept);
    assert_eq!(volume(&s, "a"), 21.021e-9);
    assert_eq!(of(&s, "a").upgrade, None);
    assert_eq!(cad.asked(), ["b", "c", "a"], "only what was asked for");
    assert_true(&d, &s);
}

/// What was found is kept with the build: another session, which builds nothing,
/// says the same.
#[test]
fn what_was_compared_is_known_to_the_next_session() {
    let (d, was) = made("pu-kept");
    let cad = Fake::of("pin-2", 1.0);
    *cad.rework.lock().unwrap() = Some(Box::new(|b, built, _| {
        if b.part.id == "a" {
            built.summary.volume *= 1.001;
        }
    }));
    cad.during(|b| (b.part.id == "b").then_some(CadErrorCode::Deadline));
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    let all = |s: &Session| ["a", "b", "c"].map(|id| of(s, id));
    let found = all(&s);
    drop(s);
    cad.asked();

    // Also one that may not write.
    for options in [SessionOptions::writer(), SessionOptions::read_only()] {
        let s = Session::open(d.path(), options.with_cad(cad.clone())).unwrap();
        assert_eq!(all(&s), found);
        assert_eq!(cad.asked().len(), 0, "nothing is built to say so");
    }
    assert_eq!(disk(&d), was);

    // One that could not be built is tried again, and may be built by then.
    cad.unhook();
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    assert_eq!(cad.asked(), ["b"]);
    let b = of(&s, "b");
    assert_eq!(b.state, State::Current);
    assert_eq!(b.upgrade.unwrap().result, Result_::Agrees);
    drop(s);
    let s = open_with(&d, &cad);
    assert_eq!(of(&s, "b").upgrade.unwrap().result, Result_::Agrees);
    assert_eq!(of(&s, "a"), found[0]);
    drop(s);

    // A third kernel has compared nothing.
    let s = open_with(&d, &Fake::of("pin-3", 1.0));
    assert!(
        all(&s)
            .iter()
            .all(|p| p.upgrade.as_ref().unwrap().result == Result_::Waiting)
    );
}

#[test]
fn the_same_numbers_with_one_other_name_are_reported() {
    let (d, _, s) = with_shroud("pu-name");
    drop(s);
    let was = disk(&d);

    let cad = Fake::of("pin-2", 1.0);
    *cad.rework.lock().unwrap() = Some(Box::new(|_, built, _| {
        built.named[0].name = "f2:end/2".to_owned();
        built.summary.names.hash = "another".to_owned();
    }));
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    let p = of(&s, "shroud");
    let up = p.upgrade.unwrap();
    assert_eq!((p.state, up.result), (State::Differs, Result_::Differs));
    assert_eq!(up.changes.len(), 3, "{up:?}");
    assert!(up.changes[0].contains("not all are the same"), "{up:?}");
    assert!(
        up.changes[1].starts_with("names that are gone: `"),
        "{up:?}"
    );
    assert_eq!(up.changes[2], "names that are new: `f2:end/2`");
    assert_eq!(disk(&d), was);
    drop(s);

    // On a machine that never built it, all that is known is that one differs.
    std::fs::remove_dir_all(d.path().join(".rw/parts")).unwrap();
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    assert_eq!(of(&s, "shroud").upgrade.unwrap().changes.len(), 1);
    assert_eq!(disk(&d), was);
}

/// A release of ours that changes only its patches to the kernel, or its own code
/// around it, goes the way of another kernel: its parts are not those of the one
/// before. And so does one whose rows are from before any of that was in the pin.
#[test]
fn a_build_that_differs_only_in_what_is_ours_is_compared() {
    let names = [
        "v1.0.0@0123456789",
        "v1.0.0@0123456789+aaaaaaaaaaaa.1",
        "v1.0.0@0123456789+bbbbbbbbbbbb.1",
        "v1.0.0@0123456789+bbbbbbbbbbbb.2",
    ];
    let (d, _, s) = project("pu-ours", &[("a", plain("10 mm"))]);
    // As a release from before it wrote them.
    let lock = disk(&d)[PART_LOCK].replace("\"pin-1\"", &format!("\"{}\"", names[0]));
    write(&d, PART_LOCK, &lock);
    assert!(disk(&d)[PART_LOCK].contains(&format!("pin = \"{}\"", names[0])));
    drop(s);
    let (mut was, mut scale) = (disk(&d), 1.0);
    for pair in names.windows(2) {
        // The same numbers: kept as they are, name and all.
        let same = Fake::of(pair[1], scale);
        let mut s = open_with(&d, &same);
        assert_eq!(of(&s, "a").state, State::Current, "not refused");
        let up = of(&s, "a").upgrade.unwrap();
        assert_eq!(
            (up.built_with.as_str(), up.now.as_str()),
            (pair[0], pair[1])
        );
        assert_eq!(up.result, Result_::Waiting, "not trusted");
        s.fill_parts().unwrap();
        s.fill_parts().unwrap();
        assert_eq!(same.asked(), ["a"], "built once: the key is another");
        assert_eq!(of(&s, "a").upgrade.unwrap().result, Result_::Agrees);
        assert_eq!(disk(&d), was, "nothing is written over");
        drop(s);
        // The next session asks for nothing more.
        let mut s = open_with(&d, &same);
        s.fill_parts().unwrap();
        assert!(same.asked().is_empty());
        drop(s);
        std::fs::remove_dir_all(d.path().join(".rw/parts")).unwrap();

        // Other numbers: told, and taken when somebody says so.
        scale += 0.01;
        let mut s = open_with(&d, &Fake::of(pair[1], scale));
        s.fill_parts().unwrap();
        let a = of(&s, "a");
        assert_eq!(a.state, State::Differs);
        let said = a.state_message.unwrap();
        for pin in pair {
            let short = pin.replace("0123456789", "01234567");
            assert!(
                said.contains(&format!("{short}.")) || said.contains(&format!("{short} ")),
                "{said}"
            );
        }
        assert_eq!(disk(&d), was);
        done(&mut s, "a", json!([{ "op": "accept_rebuilt" }]));
        assert_eq!(of(&s, "a").upgrade, None);
        was = disk(&d);
        assert!(was[PART_LOCK].contains(&format!("pin = \"{}\"", pair[1])));
    }
}

/// The tests' stand-in has the pin of the program that starts it, and builds no
/// part. The rows a kernel made before are as good with it as they were without.
#[test]
fn what_a_stand_in_makes_up_is_held_against_no_row() {
    let (d, was) = made("pu-stand-in");
    let made_up = || {
        let cad = Fake::of("pin-2", 3.0);
        *cad.rework.lock().unwrap() = Some(Box::new(|_, built, _| {
            built.warnings.push(rw_part::worker::PartWarning {
                feature: None,
                message: PartBuilt::MADE_UP.into(),
            });
        }));
        cad
    };
    let as_it_was = |s: &Session| {
        for id in ["a", "b", "c"] {
            let p = of(s, id);
            assert_eq!((p.state, p.state_message), (State::Current, None));
            // And no kernel has said that it makes the same.
            assert_eq!(p.upgrade.unwrap().result, Result_::Waiting);
        }
        assert_eq!(volume(s, "a"), 21e-9);
    };
    let cad = made_up();
    let mut s = open_with(&d, &cad);
    as_it_was(&s);
    s.fill_parts().unwrap();
    s.fill_parts().unwrap();
    as_it_was(&s);
    assert_eq!(cad.asked().len(), 3, "each once");
    // There is nothing in it to take.
    let no = edit(&mut s, "a", json!([{ "op": "accept_rebuilt" }])).refused;
    assert!(no.is_some());
    drop(s);
    // The next session finds the answers on the disk.
    let cad = made_up();
    let mut s = open_with(&d, &cad);
    as_it_was(&s);
    s.fill_parts().unwrap();
    as_it_was(&s);
    assert!(cad.asked().is_empty());
    assert_eq!(disk(&d), was);
}
