//! The small rules that need no kernel, as the worker uses them.

use rw_cad::kernel_versions;
use rw_cad::names::{Copies, History, add_neighbour, faces_in, likeness};
use rw_cad::record::{Bodies, Record, Seen, Ways};
use serde_json::json;
use solidcraft_doc::persistent_name::FaceName;

#[test]
fn the_pin_names_the_version_that_was_built() {
    let v = kernel_versions();
    assert_eq!(v.pin_tag.strip_prefix('v'), Some(v.solidcraft));
    assert_eq!(v.pin_commit.len(), 40);
    assert!(!v.solidcore.is_empty());
    // `v0.79.0@5aa5a232...+0f3a91c2d4e5.1`: our patches and our own code are in
    // it too. What moves each of them is tested in `cargo xtask`, which reads the
    // same file.
    let pin = v.pin();
    let ours = pin.strip_prefix(&format!("{}@{}+", v.pin_tag, v.pin_commit));
    let (patches, revision) = ours.unwrap().split_once('.').unwrap();
    assert!(patches.len() == 12 && patches.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(revision.parse::<u32>().unwrap() > 0);
}

fn face(h: &History, kernel: &str) -> Option<String> {
    h.face(&FaceName::parse(kernel).unwrap())
}

#[test]
fn a_copy_is_named_by_its_steps() {
    let mut h = History {
        ids: [(2, "f2"), (4, "f4")]
            .map(|(n, id)| (n, id.to_owned()))
            .into(),
        ..History::default()
    };
    h.copies.insert(4, Copies::Grid { across: 3 });
    assert_eq!(face(&h, "F2:side:l1@F4.5").unwrap(), "f2:side:l1@f4(1,2)");
    h.copies.insert(4, Copies::Row);
    assert_eq!(face(&h, "F2:side:l1@F4.5").unwrap(), "f2:side:l1@f4(5)");
}

#[test]
fn what_is_likest_shares_the_most_faces() {
    let lost = faces_in("f2:side:l1|f9:round(f2:side:l1|f2:side:l2)<f2:top;f2:bottom>");
    assert_eq!(lost, ["f2:side:l1", "f9:round(f2:side:l1|f2:side:l2)"]);
    let of = |other: &str| likeness(&lost, &faces_in(other));
    assert_eq!(of("f2:side:l1|f2:side:l2"), 16);
    assert_eq!(of("f2:side:l1#[f3:side:l1]|f7:top"), 12);
    assert_eq!(of("f2:side:l3|f2:top"), 1);
    assert_eq!(of("f7:top"), 0);
}

#[test]
fn a_neighbour_goes_in_its_place() {
    let one = add_neighbour("a|b|c", "a|b|c", "x");
    assert_eq!(one, "a|b|c<x>");
    assert_eq!(add_neighbour(&one, "a|b|c", "d"), "a|b|c<d;x>");
}

#[test]
fn a_record_reads_back() {
    let b = Bodies::from([("f6".to_owned(), "f1:side:l2".to_owned())]);
    let w = Ways::from([("f2:side:l2|f2:top".to_owned(), [-0.02, 0.999_96, 0.0])]);
    let short = Ways::from([("f2:side:l2|f2:top".to_owned(), [-0.02, 1.0, 0.0])]);
    let seen = Seen::from([("j1".to_owned(), vec![[30.0, 0.0], [30.0, 20.5]])]);
    let all = Record {
        bodies: b,
        ways: w,
        seen,
    };
    let back = Record {
        ways: short,
        ..all.clone()
    };
    assert_eq!(Record::read(all.write().as_ref()), back);
    // Each says nothing of the others where they have nothing to keep.
    let only = |r: Record| r.write().unwrap().keys().cloned().collect::<Vec<_>>();
    let none = Record::default;
    let (bodies, ways, seen) = (all.bodies.clone(), all.ways.clone(), all.seen.clone());
    assert_eq!(only(Record { bodies, ..none() }), ["v", "bodies"]);
    assert_eq!(only(Record { ways, ..none() }), ["v", "ways"]);
    assert_eq!(only(Record { seen, ..none() }), ["v", "seen"]);
    assert_eq!(none().write(), None);
    let mut other = all.write().unwrap();
    other.insert("v".to_owned(), json!(2));
    assert_eq!(Record::read(Some(&other)), none());
}
