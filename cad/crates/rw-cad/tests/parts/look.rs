//! What is said of single things: where they are, what they measure, and
//! which of them is at a point.

use std::collections::{BTreeMap, BTreeSet};

use rw_cad::result::step_faces;
use rw_part::worker::{Measurement, Named, PICK_MM};

use super::*;

/// The block with a bore along z in it, and a round on an upright corner.
fn drilled() -> Built {
    let base = doc(&block());
    let e = edge(&sound(&base), "f2:side:l1", "f2:side:l2");
    sound(&with(
        block(),
        [
            circles("f3", XY, &[[10.0, 10.0, 2.5]]),
            feature(
                "f4",
                "extrude",
                "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"",
            ),
            feature(
                "f5",
                "fillet",
                &format!("edges = [{{ edge = \"{e}\" }}]\nradius = \"2 mm\""),
            ),
        ],
    ))
}

fn at(kind: RefKind, name: &str) -> Reference {
    Reference::new(kind, name)
}

#[track_caller]
fn far(b: &Built, x: &Reference, y: &Reference) -> Measurement {
    let there = b.measure(x, Some(y)).unwrap();
    let back = b.measure(y, Some(x)).unwrap();
    close(back.distance.unwrap(), there.distance.unwrap());
    there
}

#[test]
fn everything_named_is_found_again_at_its_point() {
    deep(|| {
        let b = drilled();
        let named = b.named().unwrap();
        let kinds = [RefKind::Face, RefKind::Edge, RefKind::Vertex];
        let count = |k: RefKind| named.iter().filter(|n| n.kind == k).count();
        // The seams of the bore and of the round are not edges of the part.
        assert_eq!(kinds.map(count), [8, 17, 10], "{named:#?}");
        assert!(named.is_sorted_by_key(|n| n.kind));
        for n in &named {
            assert!(n.exact, "{n:?}");
            let found = b.pick(n.kind, n.at.unwrap()).unwrap();
            let names: Vec<&str> = found.iter().map(|c| c.name.as_str()).collect();
            assert_eq!(names, [n.name.as_str()], "{n:?}");
            assert_eq!(found[0].label, n.label);
        }
        let face = |name: &str| -> &Named { named.iter().find(|n| n.name == name).unwrap() };
        let bore = face("f4:side:c1");
        assert_eq!(bore.shape.as_deref(), Some("cylinder"));
        assert_eq!(bore.feature.as_deref(), Some("f4"));
        close(bore.size.unwrap(), std::f64::consts::PI * 50.0);
        let [x, y, _] = bore.at.unwrap();
        close((x - 10.0).hypot(y - 10.0), 2.5);
        // An edge is of the later of the features that made its faces.
        let rim = edge(&b, "f4:side:c1", "f2:top");
        let rim = face(&rim);
        assert_eq!(rim.shape.as_deref(), Some("circle"));
        assert_eq!(rim.feature.as_deref(), Some("f4"));
        close(rim.size.unwrap(), std::f64::consts::PI * 5.0);
        // Bodies are found by any point of them, and nothing by one outside.
        let body = b.pick(RefKind::Body, [30.0, 20.0, 5.0]).unwrap();
        assert_eq!(
            (body[0].name.as_str(), body[0].label.as_str()),
            ("f2", "Feature f2")
        );
        let near = [30.0, -0.9 * PICK_MM, 5.0];
        assert_eq!(b.pick(RefKind::Body, near).unwrap().len(), 1);
        assert_eq!(b.pick(RefKind::Face, near).unwrap()[0].name, "f2:side:l1");
        let past = [30.0, -1.1 * PICK_MM, 5.0];
        for k in kinds.into_iter().chain([RefKind::Body]) {
            assert!(b.pick(k, past).unwrap().is_empty());
            assert!(b.pick(k, [10.0, 10.0, 5.0]).unwrap().is_empty(), "{k:?}");
        }
        // On an edge two faces meet, and a point cannot say which.
        assert_eq!(b.pick(RefKind::Face, [30.0, 0.0, 0.0]).unwrap().len(), 2);
        assert!(b.pick(RefKind::Plane, near).is_err());
    });
}

#[test]
fn distances_to_planes_axes_corners_and_bodies() {
    deep(|| {
        let mut all = block();
        all.push(rect("f3", XY, [70.0, 0.0, 80.0, 40.0]));
        all.push(extrude("f4", "f3", "new_body", 10.0));
        all.push(feature(
            "f5",
            "plane",
            "by = \"offset\"\nbase = { plane = \"xy\" }\noffset = \"25 mm\"",
        ));
        let b = sound(&doc(&all));
        let plane = |n: &str| at(RefKind::Plane, n);
        let axis = |n: &str| at(RefKind::Axis, n);
        let body = |n: &str| at(RefKind::Body, n);
        let origin = at(RefKind::Point, "origin");
        let top = face_ref("f2:top");
        let long = at(RefKind::Edge, &edge(&b, "f2:side:l3", "f2:top"));
        let corner = |x: [f64; 3]| {
            at(
                RefKind::Vertex,
                &b.pick(RefKind::Vertex, x).unwrap()[0].name,
            )
        };
        for (x, y, want) in [
            (body("f2"), body("f4"), 10.0),
            (body("f2"), body("f2"), 0.0),
            (body("f2"), origin.clone(), 0.0),
            (body("f4"), origin.clone(), 70.0),
            (body("f2"), face_ref("f4:side:l4"), 10.0),
            (body("f2"), top.clone(), 0.0),
            (body("f4"), plane("f5"), 15.0),
            (body("f4"), plane("yz"), 70.0),
            (body("f4"), axis("y"), 70.0),
            (body("f4"), axis("x"), 0.0),
            (top.clone(), plane("f5"), 15.0),
            (top.clone(), plane("yz"), 0.0),
            (top.clone(), axis("x"), 10.0),
            (long.clone(), axis("x"), 40f64.hypot(10.0)),
            (long.clone(), plane("f5"), 15.0),
            (long.clone(), plane("xz"), 40.0),
            (plane("f5"), plane("xy"), 25.0),
            (plane("f5"), plane("xz"), 0.0),
            (plane("f5"), axis("x"), 25.0),
            (axis("x"), axis("z"), 0.0),
            (corner([60.0, 40.0, 10.0]), axis("z"), 60f64.hypot(40.0)),
            (corner([60.0, 40.0, 10.0]), plane("f5"), 15.0),
            (corner([60.0, 40.0, 10.0]), origin.clone(), 5300f64.sqrt()),
        ] {
            let got = far(&b, &x, &y).distance.unwrap();
            assert!((got - want).abs() < 1e-7, "{x:?} {y:?}: {got}, not {want}");
        }
        assert_eq!(far(&b, &body("f2"), &body("f4")).angle, None);
        close(far(&b, &top, &plane("yz")).angle.unwrap(), 90.0);
        let gone = b.measure(&body("f9"), None).unwrap_err();
        assert_eq!(gone.code, rw_cad::Code::ReferenceLost);
    });
}

/// Round pieces that nothing but their place tells apart can be looked at.
#[test]
fn what_has_no_lasting_name_can_still_be_measured() {
    deep(|| {
        // The bar crosses the block and sticks out of both its sides: its flat
        // faces are in two pieces each.
        let b = sound(&with(
            block(),
            [
                rect("f3", XY, [20.0, -10.0, 30.0, 50.0]),
                extrude("f4", "f3", "add", 10.0),
            ],
        ));
        let named = b.named().unwrap();
        let names: BTreeSet<(RefKind, &str)> =
            named.iter().map(|n| (n.kind, n.name.as_str())).collect();
        assert_eq!(names.len(), named.len(), "every name is one thing's");
        for n in &named {
            let m = b.measure(&at(n.kind, &n.name), None).unwrap();
            assert_eq!(m.area.or(m.length), n.size, "{n:?}");
        }
    });
}

#[test]
fn a_step_file_says_what_its_faces_are() {
    deep(|| {
        let b = drilled();
        let faces = step_faces(&b.step("Block").unwrap());
        assert_eq!(faces["plane"], 6, "{faces:?}");
        // The kernel may write the bore as two halves.
        assert!((2..=3).contains(&faces["cylinder"]), "{faces:?}");
        assert_eq!(faces.len(), 2, "{faces:?}");
        assert_eq!(step_faces("ISO-10303-21;\n"), BTreeMap::new());
    });
}

/// What a drawing gives for holes: between their axes, not wall to wall.
#[test]
fn holes_are_measured_between_their_axes() {
    deep(|| {
        let mut all = block();
        let holes = [[10.0, 10.0, 2.5], [40.0, 10.0, 4.0]];
        all.push(circles("f3", XY, &holes));
        let through = "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"";
        all.push(feature("f4", "extrude", through));
        // One across both, 5 mm up.
        all.push(circles("f5", "{ plane = \"yz\" }", &[[25.0, 5.0, 1.0]]));
        all.push(feature("f6", "extrude", &through.replace("f3", "f5")));
        let b = sound(&doc(&all));
        let [one, two] = ["f4:side:c1", "f4:side:c2"].map(face_ref);
        let across = face_ref("f6:side:c1");

        let m = b.measure(&one, None).unwrap();
        let round = m.round.unwrap();
        close(round.diameter.unwrap(), 5.0);
        assert_eq!(round.along, [0.0, 0.0, 1.0]);
        for (got, want) in round.at.into_iter().zip([10.0, 10.0, 5.0]) {
            assert!((got - want).abs() < 1e-3, "{round:?}");
        }
        assert_eq!((m.other_round, m.axes), (None, None));

        let m = far(&b, &one, &two);
        close(m.distance.unwrap(), 30.0 - 2.5 - 4.0);
        let axes = m.axes.unwrap();
        close(axes.distance, 30.0);
        assert!(axes.parallel);
        close(m.other_round.unwrap().diameter.unwrap(), 8.0);

        // A rim is as good as the hole, and a line of the part as the other.
        let rim = at(RefKind::Edge, &edge(&b, "f4:side:c2", "f2:top"));
        let m = far(&b, &one, &rim);
        close(m.axes.unwrap().distance, 30.0);
        let m = far(&b, &two, &at(RefKind::Axis, "z"));
        close(m.axes.unwrap().distance, 40f64.hypot(10.0));

        let m = far(&b, &one, &across);
        let axes = m.axes.unwrap();
        close(axes.distance, 15.0);
        assert!(!axes.parallel);
        close(m.angle.unwrap(), 90.0);

        // Between a hole and a flat face there is no second axis.
        let m = far(&b, &one, &face_ref("f2:side:l1"));
        assert_eq!((m.axes, m.other_round), (None, None));
        close(m.distance.unwrap(), 7.5);
    });
}
