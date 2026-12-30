//! The small rules that need no kernel. They are here and not beside the code
//! because a test build of the crate itself would be one more program to link.

use rw_cad::kernel_versions;
use rw_cad::names::{Copies, History, add_neighbour, faces_in, likeness};
use rw_cad::record::{Bodies, read, write};
use serde_json::json;
use solidcraft_doc::persistent_name::FaceName;

#[test]
fn the_pin_names_the_version_that_was_built() {
    let v = kernel_versions();
    assert_eq!(v.pin_tag.strip_prefix('v'), Some(v.solidcraft));
    assert_eq!(v.pin_commit.len(), 40);
    assert!(!v.solidcore.is_empty());
    assert_eq!(v.pin(), format!("{}@{}", v.pin_tag, v.pin_commit));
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
    assert_eq!(read(write(&b).as_ref()), b);
    assert_eq!(write(&Bodies::new()), None);
    let mut other = write(&b).unwrap();
    other.insert("v".to_owned(), json!(2));
    assert!(read(Some(&other)).is_empty());
}
