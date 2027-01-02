//! Which bodies are plates, and the outlines their drawings are made from.

use std::f64::consts::PI;

use rw_part::worker::{FaceOutline, OutlineCurve, Plate};

use super::examples::{CARRIER, LED, SLED, STRIP};
use super::*;

/// `text` with only its first `n` features.
fn first(text: &str, n: usize) -> PartDoc {
    let mut d = parse(text);
    d.features.truncate(n);
    d
}

#[track_caller]
fn plate(b: &Built) -> Plate {
    let said = b.plate(&b.bodies()[0]).unwrap();
    assert_eq!(said.why, None);
    said.plate.unwrap()
}

/// Why the first body is no plate.
#[track_caller]
fn none(b: &Built) -> String {
    let said = b.plate(&b.bodies()[0]).unwrap();
    assert_eq!(said.plate, None);
    said.why.unwrap()
}

fn outline(b: &Built, face: &str) -> FaceOutline {
    let o = b.outline(&face_ref(face)).unwrap();
    for l in &o.loops {
        let next = l.curves.iter().cycle().skip(1);
        for (a, b) in l.curves.iter().zip(next) {
            let ([_, to], [from, _]) = (a.ends(), b.ends());
            assert!((to[0] - from[0]).hypot(to[1] - from[1]) < 1e-6, "{l:?}");
        }
    }
    o
}

/// How many lines, arcs, circles and splines are in it.
fn count(o: &FaceOutline) -> [usize; 4] {
    let mut n = [0; 4];
    for c in o.loops.iter().flat_map(|l| &l.curves) {
        n[match c {
            OutlineCurve::Line { .. } => 0,
            OutlineCurve::Arc { .. } => 1,
            OutlineCurve::Circle { .. } => 2,
            OutlineCurve::Spline { .. } => 3,
        }] += 1;
    }
    n
}

/// The plate the sled starts from, 150 x 58 x 3 with corners of 1 mm.
#[test]
fn the_sled_s_plate_is_one_and_the_sled_is_not() {
    deep(|| {
        let b = sound(&first(SLED, 3));
        let p = plate(&b);
        close(p.thickness, 3.0);
        assert_eq!(
            (p.face.as_str(), p.opposite.as_str()),
            ("f18:start", "f18:bottom")
        );
        for face in [&p.face, &p.opposite] {
            let o = outline(&b, face);
            assert_eq!((o.loops.len(), count(&o)), (1, [4, 4, 0, 0]));
            for c in &o.loops[0].curves {
                match c {
                    OutlineCurve::Line { from, to } => {
                        let long = (from[0] - to[0]).hypot(from[1] - to[1]);
                        assert!((long - 148.0).abs() < 1e-9 || (long - 56.0).abs() < 1e-9);
                    }
                    OutlineCurve::Arc {
                        center,
                        radius,
                        ccw,
                        ..
                    } => {
                        // The outer loop turns left, and so do its round corners.
                        assert!(ccw);
                        close(*radius, 1.0);
                        close(center[1].abs(), 28.0);
                    }
                    other => panic!("{other:?}"),
                }
            }
        }
        // The upper side is seen in the axes of a sketch on it.
        let o = outline(&b, &p.face);
        assert_eq!((o.frame.x, o.frame.z), ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
        close(volume(&b), 3.0 * (150.0 * 58.0 - (4.0 - PI)));

        // With rails and standoffs on it, nothing about it is a plate.
        let b = sound(&parse(SLED));
        let why = none(&b);
        assert!(why.contains("different heights"), "{why}");
        // Each flat face still has its outline, with everything cut in it.
        let mut most = 0;
        for f in b.named().unwrap() {
            if f.kind == RefKind::Face && f.shape.as_deref() == Some("plane") {
                most = most.max(outline(&b, &f.name).loops.len());
            }
        }
        assert!(most > 4, "{most}");
    });
}

#[test]
fn the_strip_is_a_plate_until_its_lights_are_on_it() {
    deep(|| {
        let p = plate(&sound(&first(STRIP, 2)));
        close(p.thickness, 0.3);
        let under = p.opposite;
        let b = sound(&parse(STRIP));
        let why = none(&b);
        assert!(why.contains("different heights"), "{why}");
        let o = outline(&b, &under);
        assert_eq!((o.loops.len(), count(&o)), (1, [4, 0, 0, 0]));
        // Seen from below, the strip's length still runs along x.
        assert_eq!((o.frame.x, o.frame.z), ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]));
    });
}

#[test]
fn round_and_stepped_parts_are_no_plates() {
    deep(|| {
        for text in [LED, CARRIER] {
            let why = none(&sound(&parse(text)));
            assert!(!why.is_empty());
        }
        let base = doc(&block());
        let e = edge(&sound(&base), "f2:side:l1", "f2:top");
        let chamfer = format!("edges = [{{ edge = \"{e}\" }}]\ndistance = \"2 mm\"");
        let b = sound(&with(block(), [feature("f3", "chamfer", &chamfer)]));
        let why = none(&b);
        assert!(why.contains("not square"), "{why}");
        let b = sound(&with(
            block(),
            [
                rect("f3", XY, [10.0, 10.0, 20.0, 20.0]),
                extrude("f4", "f3", "remove", 4.0),
            ],
        ));
        let why = none(&b);
        assert!(why.contains("3 different heights"), "{why}");
        // A plate has to be thinner than it is anything else: a block is one.
        close(plate(&sound(&base)).thickness, 10.0);
        // What is not there, or not flat, is said.
        assert!(b.plate("f9").is_err());
        let round = sound(&doc(&[
            circles("f1", XY, &[[5.0, 0.0, 4.0]]),
            extrude("f2", "f1", "new_body", 2.0),
        ]));
        let e = round.outline(&face_ref("f2:side:c1")).unwrap_err();
        assert!(e.message.contains("not flat"), "{e}");
        assert!(round.outline(&face_ref("f2:side:c7")).is_err());
        let o = outline(&round, &plate(&round).face);
        let circle = OutlineCurve::Circle {
            center: [5.0, 0.0],
            radius: 4.0,
            ccw: true,
        };
        assert_eq!(o.loops[0].curves, [circle]);
    });
}

/// Every kind of curve a sketch can draw comes back as what it is.
#[test]
fn an_outline_keeps_circles_ellipses_and_splines() {
    deep(|| {
        let holes = r#"
[[features]]
id = "f1"
name = "Shape"
kind = "sketch"
on = { plane = "xy" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "p2", type = "point", at = [80, 0] },
  { id = "p3", type = "point", at = [80, 40] },
  { id = "p4", type = "point", at = [0, 40] },
  { id = "l1", type = "line", start = "p1", end = "p2" },
  { id = "a2", type = "arc", center = "p20", start = "p2", end = "p3" },
  { id = "p20", type = "point", at = [80, 20] },
  { id = "l3", type = "line", start = "p3", end = "p4" },
  { id = "l4", type = "line", start = "p4", end = "p1" },
  { id = "p5", type = "point", at = [10, 10] },
  { id = "c6", type = "circle", center = "p5", radius = 3 },
  { id = "p7", type = "point", at = [30, 20] },
  { id = "p8", type = "point", at = [38, 20] },
  { id = "e9", type = "ellipse", center = "p7", major = "p8", minor_radius = 4 },
  { id = "p10", type = "point", at = [50, 10] },
  { id = "p11", type = "point", at = [60, 12] },
  { id = "p12", type = "point", at = [62, 25] },
  { id = "p13", type = "point", at = [52, 22] },
  { id = "b14", type = "spline", through = ["p10", "p11", "p12", "p13"], closed = true },
]
"#;
        let b = sound(&doc(&[
            holes.to_owned(),
            extrude("f2", "f1", "new_body", 2.5),
        ]));
        let p = plate(&b);
        close(p.thickness, 2.5);
        let o = outline(&b, &p.face);
        assert_eq!(o.loops.len(), 4);
        assert_eq!(count(&o)[..3], [3, 1, 1]);
        let circle = OutlineCurve::Circle {
            center: [10.0, 10.0],
            radius: 3.0,
            ccw: false,
        };
        assert!(o.loops.iter().any(|l| l.curves == [circle.clone()]));
        assert!(o.loops[0].curves.iter().any(|c| matches!(
            c,
            OutlineCurve::Arc { center, radius, ccw: true, .. }
                if center == &[80.0, 20.0] && (radius - 20.0).abs() < 1e-9
        )));
        // The ellipse is one exact curve, not many points: every span of it has
        // weights.
        let splines = o.loops.iter().flat_map(|l| &l.curves);
        let exact = splines.filter(|c| {
            matches!(c, OutlineCurve::Spline { points, weights, .. }
                if !weights.is_empty() && points.len() <= 9)
        });
        assert!(exact.count() >= 1);
        // Seen from the other side it is the mirror image, still turning left.
        let under = outline(&b, &p.opposite);
        assert_eq!(count(&under), count(&o));
    });
}
