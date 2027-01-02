//! Shapes drawn in one go and the tools that change a sketch: where everything
//! is once the changed sketch is solved.

use std::collections::BTreeMap;

use rw_cad::Fault;
use rw_cad::sketch::{Outside, Projection, Sketcher};
use rw_cad::sketch_tools::{Applied, apply};
use rw_part::document::Sketch;
use rw_part::document::draw::{NewShape, Size, Spot};
use rw_part::document::sketch::Geometry;
use rw_part::worker::{PatternRow, RuleState, SketchState, SketchStatus, SketchTool};

use super::sketch::{P2, arc, circle, drag, line, points, sketch};
use super::*;

const PI: f64 = std::f64::consts::PI;

/// A sketch and what its values come to.
#[derive(Clone)]
struct Drawn {
    sketch: Sketch,
    values: BTreeMap<String, f64>,
    outside: Outside,
}

fn drawn(entities: &str, rules: &str) -> Drawn {
    let doc = sketch(entities, rules);
    let values = values::resolve(&doc, &[]).unwrap();
    let own = values.into_iter().filter_map(|(at, v)| {
        let at = at.strip_prefix("/features/0/")?;
        Some((at.to_owned(), v))
    });
    Drawn {
        sketch: doc.features[0].sketch.clone().unwrap(),
        values: own.collect(),
        outside: Outside::default(),
    }
}

impl Drawn {
    fn value(&self, at: &str) -> Result<f64, Fault> {
        (self.values.get(at).copied()).ok_or_else(|| Fault::input(format!("no {at}")))
    }

    fn try_tool(&self, tool: &SketchTool) -> Result<Applied, Fault> {
        apply(&self.sketch, &self.outside, &|at| self.value(at), tool, 100)
    }

    /// The sketch after the tool: it stands, and says nothing twice.
    #[track_caller]
    fn tool(&self, tool: &SketchTool) -> Change {
        let done = self
            .try_tool(tool)
            .unwrap_or_else(|e| panic!("{tool:?}: {e:?}"));
        let state = done.solved.state.clone();
        for (id, r) in &state.rules {
            assert_eq!(*r, RuleState::Satisfied, "{id} in {:#?}", done.sketch);
        }
        assert!(matches!(
            state.status,
            SketchStatus::Full | SketchStatus::Under
        ));
        Change {
            after: Drawn {
                sketch: done.sketch.clone(),
                values: done.values.clone(),
                outside: self.outside.clone(),
            },
            done,
            state,
        }
    }

    fn open(&self) -> Sketcher {
        Sketcher::new(&self.sketch, &self.outside, &|at| self.value(at)).unwrap()
    }
}

struct Change {
    done: Applied,
    after: Drawn,
    state: SketchState,
}

impl Change {
    fn at(&self, p: &str) -> P2 {
        self.state.points[p]
    }

    /// The two ends of a line or arc, and an arc's radius.
    fn curve(&self, id: &str) -> (P2, P2, f64) {
        ends(&self.after.sketch, &self.state, id)
    }

    fn of(&self, kind: &str) -> Vec<&str> {
        let new = self.done.added.iter();
        new.filter(|id| {
            let s = &self.after.sketch;
            s.entity(id).is_some_and(|e| e.geometry.kind() == kind)
                || s.constraints.iter().any(|c| c.id == **id && c.kind == kind)
        })
        .map(String::as_str)
        .collect()
    }

    fn area(&self) -> f64 {
        let regions = self.done.solved.regions.as_ref().unwrap();
        regions.closed.iter().map(|r| r.area).sum()
    }
}

fn ends(s: &Sketch, state: &SketchState, id: &str) -> (P2, P2, f64) {
    let at = |p: &String| state.points[p];
    match &s.entity(id).unwrap_or_else(|| panic!("no {id}")).geometry {
        Geometry::Line { start, end } => (at(start), at(end), 0.0),
        Geometry::Arc { center, start, end } => (at(start), at(end), far(at(center), at(start))),
        other => panic!("{other:?}"),
    }
}

fn far(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[track_caller]
fn same(got: P2, want: P2) {
    assert!(far(got, want) < 1e-6, "{got:?} is not {want:?}");
}

#[track_caller]
fn both(got: (P2, P2, f64), a: P2, b: P2) {
    same(got.0, a);
    same(got.1, b);
}

fn draw(shape: NewShape) -> SketchTool {
    SketchTool::Draw {
        shape,
        name: "Shape 1".into(),
    }
}

fn mm(v: f64) -> Size {
    Size {
        value: format!("{v} mm"),
        is: v,
    }
}

fn at(x: f64, y: f64) -> Spot {
    Spot::At([x, y])
}

fn point(id: &str) -> Spot {
    Spot::Point(id.into())
}

#[test]
fn every_shape_is_drawn_where_it_was_picked_and_as_large_as_asked() {
    deep(|| {
        let empty = drawn("", "");
        // What is drawn, how many numbers it leaves open, the area it encloses.
        let cases = [
            (
                NewShape::Rectangle {
                    from: at(31.0, 12.0),
                    to: at(1.0, 2.0),
                    width: None,
                    height: None,
                },
                4,
                300.0,
            ),
            (
                NewShape::Rectangle {
                    from: point("origin"),
                    to: at(-7.0, 9.0),
                    width: Some(mm(30.0)),
                    height: Some(mm(12.5)),
                },
                0,
                375.0,
            ),
            (
                NewShape::CenterRectangle {
                    center: point("origin"),
                    corner: at(5.0, 5.0),
                    width: Some(mm(40.0)),
                    height: Some(mm(20.0)),
                },
                0,
                800.0,
            ),
            (
                NewShape::CenterRectangle {
                    center: at(3.0, 4.0),
                    corner: at(-5.0, 5.0),
                    width: None,
                    height: None,
                },
                4,
                32.0,
            ),
            (
                NewShape::Slot {
                    from: at(2.0, 1.0),
                    to: at(14.0, 17.0),
                    across: 10.0,
                    length: None,
                    width: None,
                },
                5,
                200.0 + 25.0 * PI,
            ),
            (
                NewShape::Slot {
                    from: point("origin"),
                    to: at(0.0, 7.0),
                    across: 3.0,
                    length: Some(mm(20.0)),
                    width: Some(mm(8.0)),
                },
                1,
                160.0 + 16.0 * PI,
            ),
            (
                NewShape::Polygon {
                    center: point("origin"),
                    sides: 6,
                    across_flats: true,
                    size: mm(8.0),
                },
                0,
                64.0 * 0.75f64.sqrt(),
            ),
            (
                NewShape::Polygon {
                    center: at(20.0, 3.0),
                    sides: 4,
                    across_flats: false,
                    size: mm(10.0),
                },
                2,
                50.0,
            ),
            (
                NewShape::Circle {
                    center: at(4.0, 4.0),
                    radius: 3.0,
                    diameter: None,
                },
                3,
                9.0 * PI,
            ),
            (
                NewShape::Circle {
                    center: point("origin"),
                    radius: 3.0,
                    diameter: Some(mm(10.0)),
                },
                0,
                25.0 * PI,
            ),
            (
                NewShape::TwoPointCircle {
                    from: at(0.0, 0.0),
                    to: at(6.0, 8.0),
                },
                3,
                25.0 * PI,
            ),
            (
                NewShape::ThreePointCircle {
                    through: [at(5.0, 0.0), at(0.0, 5.0), at(-5.0, 0.0)],
                },
                3,
                25.0 * PI,
            ),
        ];
        for (shape, freedom, area) in cases {
            let c = empty.tool(&draw(shape.clone()));
            assert_eq!(c.state.freedom, freedom, "{shape:?}");
            close(c.area(), area);
            let named = c.after.sketch.shapes.iter().all(|s| s.name == "Shape 1");
            assert!(named && c.done.next_id > 100, "{shape:?}");
            // It is saved, read and solved again as it is.
            assert_eq!(c.after.open().at_rest(), c.done.solved, "{shape:?}");
        }
        for (shape, why) in [
            (
                NewShape::Rectangle {
                    from: at(0.0, 0.0),
                    to: at(10.0, 0.0),
                    width: None,
                    height: None,
                },
                "a width and a height",
            ),
            (
                NewShape::ThreePointCircle {
                    through: [at(0.0, 0.0), at(1.0, 1.0), at(2.0, 2.0)],
                },
                "in line",
            ),
            (
                NewShape::Circle {
                    center: point("p9"),
                    radius: 1.0,
                    diameter: None,
                },
                "no point `p9`",
            ),
        ] {
            let Err(e) = empty.try_tool(&draw(shape)) else {
                panic!("{why}")
            };
            assert!(e.message.contains(why), "{e:?}");
        }
    });
}

#[test]
fn every_arc_runs_the_way_it_was_drawn() {
    deep(|| {
        let empty = drawn("", "");
        let r = 50f64.sqrt();
        let the_arc = |c: &Change| c.curve(c.of("arc")[0]);
        // Through three places: to the left, then the same places the long way.
        for (through, start, end) in [
            ([r, r], [10.0, 0.0], [0.0, 10.0]),
            ([-r, -r], [0.0, 10.0], [10.0, 0.0]),
        ] {
            let c = empty.tool(&draw(NewShape::Arc {
                start: at(10.0, 0.0),
                end: at(0.0, 10.0),
                through,
                radius: None,
            }));
            let got = the_arc(&c);
            both(got, start, end);
            close(got.2, 10.0);
            assert_eq!(c.state.freedom, 5);
        }
        // About its middle: the last place only says how far round.
        for (clockwise, start, end) in [
            (false, [3.0, 0.0], [0.0, 3.0]),
            (true, [0.0, 3.0], [3.0, 0.0]),
        ] {
            let c = empty.tool(&draw(NewShape::CenterArc {
                center: point("origin"),
                start: at(8.0, 0.0),
                end: at(0.0, 20.0),
                clockwise,
                radius: Some(mm(3.0)),
            }));
            both(the_arc(&c), start, end);
            assert_eq!(c.state.freedom, 2);
        }
        // Smoothly on from a line, and on from that arc.
        let line = drawn(
            &(points(&[("p1", [0.0, 0.0]), ("p2", [10.0, 0.0])]) + &line("l1", "p1", "p2")),
            "",
        );
        let c = line.tool(&draw(NewShape::TangentArc {
            from: "l1".into(),
            start: "p2".into(),
            end: at(20.0, 10.0),
            radius: None,
        }));
        let got = the_arc(&c);
        both(got, [10.0, 0.0], [20.0, 10.0]);
        close(got.2, 10.0);
        assert_eq!(c.state.freedom, 6);
        let from = c.of("arc")[0].to_owned();
        let Geometry::Arc { end, .. } = &c.after.sketch.entity(&from).unwrap().geometry else {
            unreachable!()
        };
        let d = c.after.tool(&draw(NewShape::TangentArc {
            from,
            start: end.clone(),
            end: at(10.0, 20.0),
            radius: None,
        }));
        // The same circle goes on: a half turn from where the line ends.
        let got = the_arc(&d);
        both(got, [20.0, 10.0], [10.0, 20.0]);
        close(got.2, 10.0);
    });
}

/// `l1` along x from 0 to 40, crossed by `l2` at 12 and `l3` at 30.
fn crossed() -> Drawn {
    drawn(
        &(points(&[
            ("p1", [0.0, 0.0]),
            ("p2", [40.0, 0.0]),
            ("p3", [12.0, -5.0]),
            ("p4", [12.0, 5.0]),
            ("p5", [30.0, -5.0]),
            ("p6", [30.0, 5.0]),
        ]) + &line("l1", "p1", "p2")
            + &line("l2", "p3", "p4")
            + &line("l3", "p5", "p6")),
        "constraints = [\n{ id = \"k1\", type = \"horizontal\", of = [\"l1\"] },\n{ id = \"k2\", type = \"vertical\", of = [\"l2\"] },\n]\ndimensions = [\n{ id = \"d1\", type = \"length\", of = [\"l1\"], value = \"40 mm\" },\n]",
    )
}

fn trim(of: &str, at: P2) -> SketchTool {
    SketchTool::Trim { of: of.into(), at }
}

fn extend(of: &str, at: P2) -> SketchTool {
    SketchTool::Extend { of: of.into(), at }
}

#[test]
fn a_trimmed_curve_ends_on_the_crossing_and_stays_there() {
    deep(|| {
        let start = crossed();
        // Beyond the last crossing.
        let c = start.tool(&trim("l1", [36.0, 0.3]));
        both(c.curve("l1"), [0.0, 0.0], [30.0, 0.0]);
        assert_eq!(c.done.removed, ["p2", "d1"]);
        // The end goes with the line it was cut at.
        let mut open = c.after.open();
        let moved = drag(&mut open, "l3", [30.0, 0.0], [34.0, 1.0], 8, |s| {
            let (a, b, _) = ends(&c.after.sketch, s, "l3");
            let q = ends(&c.after.sketch, s, "l1").1;
            let across = (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
            assert!(across.abs() < 1e-5, "{across}");
        });
        assert!((ends(&c.after.sketch, &moved.state, "l1").1[0] - 34.0).abs() < 1e-5);

        // Between two crossings: what is left stays on one line, as long as it was.
        let c = start.tool(&trim("l1", [20.0, 0.0]));
        both(c.curve("l1"), [0.0, 0.0], [12.0, 0.0]);
        let other = c.of("line")[0];
        both(c.curve(other), [30.0, 0.0], [40.0, 0.0]);
        assert_eq!(c.of("collinear").len(), 1);
        let kept = &c.after.sketch.dimensions[0];
        assert_eq!(
            (kept.kind, &kept.of[..]),
            ("distance", &["p1".to_owned(), "p2".to_owned()][..])
        );

        // What nothing crosses goes whole, and takes what was said of it along.
        let c = start.tool(&trim("l2", [12.0, 4.0]));
        both(c.curve("l2"), [12.0, -5.0], [12.0, 0.0]);
        let c = c.after.tool(&trim("l1", [5.0, 0.0]));
        let c = c.after.tool(&trim("l1", [15.0, 0.0]));
        let c = c.after.tool(&trim("l1", [35.0, 0.0]));
        assert!(c.after.sketch.entity("l1").is_none());
        assert!(c.after.sketch.entity("p1").is_none());
    });
}

#[test]
fn a_circle_and_a_bar_become_a_keyhole() {
    deep(|| {
        // A circle of 10 about the origin with a bar of 12 across its top.
        let start = drawn(
            &(points(&[
                ("p1", [0.0, 0.0]),
                ("p2", [-6.0, 0.0]),
                ("p3", [-6.0, 20.0]),
                ("p4", [6.0, 20.0]),
                ("p5", [6.0, 0.0]),
            ]) + &circle("c1", "p1", 10.0)
                + &line("l1", "p2", "p3")
                + &line("l2", "p3", "p4")
                + &line("l3", "p4", "p5")),
            "dimensions = [\n{ id = \"d1\", type = \"diameter\", of = [\"c1\"], value = \"20 mm\" },\n]",
        );
        let c = start.tool(&trim("c1", [1.0, 9.0]));
        let got = c.curve("c1");
        both(got, [-6.0, 8.0], [6.0, 8.0]);
        close(got.2, 10.0);
        assert_eq!(c.after.sketch.dimensions[0].kind, "diameter");
        let c = c.after.tool(&trim("l1", [-6.0, 1.0]));
        let c = c.after.tool(&trim("l3", [6.0, 1.0]));
        // The big part of the circle and the bar above its chord.
        let part = 100.0 * (PI - 0.6f64.asin()) + 48.0;
        close(c.area(), part + 12.0 * 12.0);
        assert!(c.done.solved.regions.as_ref().unwrap().faults.is_empty());
        // A wider hole is still closed.
        let mut wider = c.after.clone();
        wider.values.insert("dimensions/0/value".into(), 22.0);
        let now = wider.open().at_rest();
        assert!(now.regions.unwrap().faults.is_empty());
    });
}

#[test]
fn curves_split_where_they_are_told_and_stay_in_one_piece() {
    deep(|| {
        let start = crossed();
        let split = |of: &str, at: &[P2]| SketchTool::Split {
            of: of.into(),
            at: at.to_vec(),
        };
        let c = start.tool(&split("l1", &[[20.0, 3.0], [12.0, 0.0]]));
        both(c.curve("l1"), [0.0, 0.0], [12.0, 0.0]);
        let new = c.of("line");
        both(c.curve(new[0]), [12.0, 0.0], [20.0, 0.0]);
        both(c.curve(new[1]), [20.0, 0.0], [40.0, 0.0]);
        // The one at the crossing is held on it, the other one slides.
        assert_eq!(c.of("coincident").len(), 1);
        assert_eq!(c.state.freedom, start.open().at_rest().state.freedom + 1);

        let round = drawn(
            &(points(&[("p1", [0.0, 0.0])]) + &circle("c1", "p1", 5.0)),
            "",
        );
        let c = round.tool(&split("c1", &[[0.0, 9.0], [5.0, 0.0]]));
        both(c.curve("c1"), [5.0, 0.0], [0.0, 5.0]);
        both(c.curve(c.of("arc")[0]), [0.0, 5.0], [5.0, 0.0]);
        assert_eq!(c.state.freedom, 5);
        close(c.area(), 25.0 * PI);
        let one = round.try_tool(&split("c1", &[[0.0, 9.0]]));
        assert!(one.err().unwrap().message.contains("two places"));
    });
}

#[test]
fn an_extended_end_reaches_the_next_curve() {
    deep(|| {
        let start = drawn(
            &(points(&[
                ("p1", [0.0, 0.0]),
                ("p2", [10.0, 0.0]),
                ("p3", [30.0, 0.0]),
                ("p4", [40.0, -9.0]),
                ("p5", [40.0, 9.0]),
                ("p6", [0.0, 5.0]),
                ("p7", [-5.0, 0.0]),
            ]) + &line("l1", "p1", "p2")
                + &circle("c1", "p3", 5.0)
                + &line("l2", "p4", "p5")
                + &arc("a1", "p1", "p6", "p7")),
            "",
        );
        let c = start.tool(&extend("l1", [9.0, 1.0]));
        both(c.curve("l1"), [0.0, 0.0], [25.0, 0.0]);
        // The other way it meets the arc about its own start.
        let c = start.tool(&extend("l1", [1.0, 0.0]));
        same(c.curve("l1").1, [10.0, 0.0]);
        same(c.curve("l1").0, [-5.0, 0.0]);
        assert_eq!(c.after.sketch.entity("p1").unwrap().id, "p1");
        // The arc goes on round its middle to the line.
        let c = start.tool(&extend("a1", [0.0, 6.0]));
        let got = c.curve("a1");
        both(got, [5.0, 0.0], [-5.0, 0.0]);
        close(got.2, 5.0);

        // A line that has a length keeps it.
        let mut long = start.clone();
        let fixed = drawn(
            &(points(&[("p1", [0.0, 0.0]), ("p2", [10.0, 0.0])]) + &line("l1", "p1", "p2")),
            "dimensions = [\n{ id = \"d1\", type = \"length\", of = [\"l1\"], value = \"10 mm\" },\n]",
        );
        long.sketch.dimensions = fixed.sketch.dimensions;
        long.values = fixed.values;
        let c = long.tool(&extend("l1", [9.0, 1.0]));
        both(c.curve("l1"), [0.0, 0.0], [10.0, 0.0]);
        both(c.curve(c.of("line")[0]), [10.0, 0.0], [25.0, 0.0]);
        assert_eq!(c.done.notes.len(), 1);

        let e = start.try_tool(&extend("l2", [40.0, 9.0])).err().unwrap();
        assert!(e.message.contains("nothing lies in the way"), "{e:?}");
        let e = start.try_tool(&extend("c1", [30.0, 5.0])).err().unwrap();
        assert!(e.message.contains("no end"), "{e:?}");
    });
}

#[test]
fn a_curve_from_outside_cuts_and_is_not_cut() {
    deep(|| {
        let mut start = drawn(
            &(points(&[("p1", [0.0, 0.0]), ("p2", [40.0, 0.0])])
                + &line("l1", "p1", "p2")
                + "{ id = \"j1\", type = \"projected\", from = { edge = \"x\" } },\n{ id = \"j2\", type = \"projected\", from = { edge = \"y\" } },\n"),
            "",
        );
        start.outside.projections = [
            ("j1".into(), Projection::Line([25.0, 0.0], [25.0, 9.0])),
            (
                "j2".into(),
                Projection::Ellipse([10.0, 0.0], [10.0, 6.0], 4.0),
            ),
        ]
        .into();
        let c = start.tool(&trim("l1", [30.0, 0.0]));
        both(c.curve("l1"), [0.0, 0.0], [25.0, 0.0]);
        // It ends on the end that is there, not on a point beside it.
        assert!(c.done.added.is_empty(), "{:?}", c.done.added);
        let c = c.after.tool(&trim("l1", [20.0, 0.0]));
        same(c.curve("l1").1, [14.0, 0.0]);
        let e = start.try_tool(&trim("j1", [25.0, 5.0])).err().unwrap();
        assert!(e.message.contains("outside the sketch"), "{e:?}");
    });
}

fn fillet(a: &str, b: &str, radius: f64) -> SketchTool {
    SketchTool::Fillet {
        of: [a.into(), b.into()],
        near: None,
        radius: mm(radius),
    }
}

fn chamfer(a: &str, b: &str, distance: f64, second: Option<f64>) -> SketchTool {
    SketchTool::Chamfer {
        of: [a.into(), b.into()],
        near: None,
        distance: mm(distance),
        second: second.map(mm),
    }
}

/// 30 by 20 from the origin: `l1` at the bottom, on to the right.
fn plate(rules: &str) -> Drawn {
    drawn(
        &(points(&[
            ("p1", [0.0, 0.0]),
            ("p2", [30.0, 0.0]),
            ("p3", [30.0, 20.0]),
            ("p4", [0.0, 20.0]),
        ]) + &line("l1", "p1", "p2")
            + &line("l2", "p2", "p3")
            + &line("l3", "p3", "p4")
            + &line("l4", "p4", "p1")),
        &format!(
            "constraints = [\n{{ id = \"k1\", type = \"horizontal\", of = [\"l1\"] }},\n{{ id = \"k2\", type = \"vertical\", of = [\"l2\"] }},\n{{ id = \"k3\", type = \"horizontal\", of = [\"l3\"] }},\n{{ id = \"k4\", type = \"vertical\", of = [\"l4\"] }},\n]\ndimensions = [\n{rules}]"
        ),
    )
}

const SIZES: &str = "{ id = \"d1\", type = \"length\", of = [\"l1\"], value = \"30 mm\" },\n{ id = \"d2\", type = \"length\", of = [\"l2\"], value = \"20 mm\" },\n";

/// How far the line through `l` is from `c`.
fn off(l: (P2, P2, f64), c: P2) -> f64 {
    let (a, b, _) = l;
    let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    (cross / far(a, b)).abs()
}

fn middle(c: &Change, arc: &str) -> P2 {
    match &c.after.sketch.entity(arc).unwrap().geometry {
        Geometry::Arc { center, .. } | Geometry::Circle { center, .. } => c.at(center),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_rounded_corner_is_tangent_to_both_sides() {
    deep(|| {
        let start = plate(SIZES);
        let was = start.open().at_rest().state.freedom;
        let c = start.tool(&fillet("l2", "l1", 5.0));
        both(c.curve("l1"), [0.0, 0.0], [25.0, 0.0]);
        both(c.curve("l2"), [30.0, 5.0], [30.0, 20.0]);
        let round = c.of("arc")[0].to_owned();
        both(c.curve(&round), [25.0, 0.0], [30.0, 5.0]);
        same(middle(&c, &round), [25.0, 5.0]);
        close(c.area(), 600.0 - 25.0 * (1.0 - PI / 4.0));
        // The plate is as large as it was said to be, to where its sides meet.
        assert_eq!(c.state.freedom, was);
        assert_eq!(c.after.sketch.dimensions.len(), 3);
        let mut other = c.after.clone();
        let of = |kind: &str| {
            let all = &c.after.sketch.dimensions;
            let n = all.iter().position(|d| d.kind == kind).unwrap();
            format!("dimensions/{n}/value")
        };
        other.values.insert(of("radius"), 8.0);
        other.values.insert(of("distance"), 40.0);
        let now = other.open().at_rest();
        let regions = now.regions.unwrap();
        close(regions.closed[0].area, 800.0 - 64.0 * (1.0 - PI / 4.0));
        for l in ["l1", "l2"] {
            let l = ends(&other.sketch, &now.state, l);
            let Geometry::Arc { center, .. } = &other.sketch.entity(&round).unwrap().geometry
            else {
                unreachable!()
            };
            assert!((off(l, now.state.points[center]) - 8.0).abs() < 1e-7);
        }

        // Nothing measured to the corner: the corner goes.
        let c = plate("").tool(&fillet("l1", "l2", 5.0));
        assert!(c.after.sketch.entity("p2").is_none());
        close(c.area(), 600.0 - 25.0 * (1.0 - PI / 4.0));

        // All four, one after the other, on a plate with equal sides.
        let square = drawn(
            &(points(&[
                ("p1", [0.0, 0.0]),
                ("p2", [20.0, 0.0]),
                ("p3", [20.0, 20.0]),
                ("p4", [0.0, 20.0]),
            ]) + &line("l1", "p1", "p2")
                + &line("l2", "p2", "p3")
                + &line("l3", "p3", "p4")
                + &line("l4", "p4", "p1")),
            "constraints = [\n{ id = \"k1\", type = \"equal\", of = [\"l1\", \"l2\"] },\n{ id = \"k2\", type = \"equal\", of = [\"l2\", \"l3\"] },\n{ id = \"k3\", type = \"horizontal\", of = [\"l1\"] },\n]",
        );
        let mut c = square.tool(&fillet("l1", "l2", 4.0));
        for (a, b) in [("l2", "l3"), ("l3", "l4"), ("l4", "l1")] {
            c = c.after.tool(&fillet(a, b, 2.0));
        }
        close(c.area(), 400.0 - (16.0 + 3.0 * 4.0) * (1.0 - PI / 4.0));

        for (tool, why) in [
            (fillet("l1", "l2", 25.0), "less than 20.0000 mm"),
            (fillet("l1", "l3", 2.0), "do not meet"),
            (fillet("l1", "l1", 2.0), "two curves"),
            (fillet("l1", "l2", 0.0), "more than zero"),
        ] {
            let e = start.try_tool(&tool).err().unwrap();
            assert!(e.message.contains(why), "{e:?}");
        }
    });
}

#[test]
fn a_line_and_an_arc_are_rounded_too() {
    deep(|| {
        // A half disc of 10 on a line along x.
        let half = drawn(
            &(points(&[
                ("p1", [0.0, 0.0]),
                ("p2", [10.0, 0.0]),
                ("p3", [-10.0, 0.0]),
            ]) + &line("l1", "p3", "p2")
                + &arc("a1", "p1", "p2", "p3")),
            "",
        );
        let meets_twice = half.try_tool(&fillet("l1", "a1", 2.0)).err().unwrap();
        assert!(meets_twice.message.contains("say which"));
        let c = half.tool(&SketchTool::Fillet {
            of: ["l1".into(), "a1".into()],
            near: Some([9.0, 1.0]),
            radius: mm(2.0),
        });
        let round = c.of("arc")[0].to_owned();
        // The middle is 2 above the line and 10 - 2 from the middle of the disc.
        let m = middle(&c, &round);
        same(m, [60f64.sqrt(), 2.0]);
        same(c.curve("l1").1, [60f64.sqrt(), 0.0]);
        same(c.curve("a1").0, [m[0] * 1.25, 2.5]);
        close(c.curve(&round).2, 2.0);
    });
}

#[test]
fn a_chamfer_is_as_far_along_each_side_as_it_says() {
    deep(|| {
        let start = plate(SIZES);
        let was = start.open().at_rest().state.freedom;
        let c = start.tool(&chamfer("l1", "l2", 5.0, None));
        both(c.curve("l1"), [0.0, 0.0], [25.0, 0.0]);
        both(c.curve("l2"), [30.0, 5.0], [30.0, 20.0]);
        close(c.area(), 600.0 - 12.5);
        assert_eq!(c.state.freedom, was);
        let c = start.tool(&chamfer("l2", "l3", 6.0, Some(2.0)));
        both(c.curve("l2"), [30.0, 0.0], [30.0, 14.0]);
        both(c.curve("l3"), [28.0, 20.0], [0.0, 20.0]);
        close(c.area(), 600.0 - 6.0);
        let e = start.try_tool(&chamfer("l1", "l2", 20.0, None)).err();
        assert!(e.unwrap().message.contains("only 20.0000 mm long"));
    });
}

/// Else the corner would be an outline of its own.
#[test]
fn a_corner_between_construction_lines_is_construction() {
    deep(|| {
        let corner = |second: &str| {
            drawn(
                &(points(&[
                    ("p1", [0.0, 0.0]),
                    ("p2", [30.0, 0.0]),
                    ("p3", [30.0, 20.0]),
                ]) + "  { id = \"l1\", type = \"line\", start = \"p1\", end = \"p2\", construction = true },\n"
                    + &format!(
                        "  {{ id = \"l2\", type = \"line\", start = \"p2\", end = \"p3\"{second} }},\n"
                    )),
                "",
            )
        };
        for (second, guide) in [(", construction = true", true), ("", false)] {
            for tool in [fillet("l1", "l2", 5.0), chamfer("l1", "l2", 5.0, None)] {
                let c = corner(second).tool(&tool);
                let new = (c.after.sketch.entities.iter()).find(|e| {
                    c.done.added.contains(&e.id) && matches!(e.geometry.kind(), "line" | "arc")
                });
                assert_eq!(new.unwrap().construction, guide, "{tool:?}");
            }
        }
    });
}

fn offset(of: &[&str], distance: f64, toward: P2) -> SketchTool {
    SketchTool::Offset {
        of: of.iter().map(|s| (*s).to_owned()).collect(),
        distance: mm(distance),
        toward,
        alone: false,
    }
}

/// Places along a line or arc.
fn along(s: &Sketch, state: &SketchState, id: &str) -> Vec<P2> {
    let (a, b, r) = ends(s, state, id);
    let place = |k: i32| {
        let t = f64::from(k) / 10.0;
        let Geometry::Arc { center, .. } = &s.entity(id).unwrap().geometry else {
            return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        };
        let c = state.points[center];
        let from = (a[1] - c[1]).atan2(a[0] - c[0]);
        let to = (b[1] - c[1]).atan2(b[0] - c[0]);
        let at = from + (to - from).rem_euclid(2.0 * PI) * t;
        [c[0] + r * at.cos(), c[1] + r * at.sin()]
    };
    (0..=10).map(place).collect()
}

/// How near `q` is to the line or arc `id`.
fn near(s: &Sketch, state: &SketchState, id: &str, q: P2) -> f64 {
    let (a, b, r) = ends(s, state, id);
    let ends_at = far(a, q).min(far(b, q));
    let Geometry::Arc { center, .. } = &s.entity(id).unwrap().geometry else {
        let u = [(b[0] - a[0]) / far(a, b), (b[1] - a[1]) / far(a, b)];
        let t = (q[0] - a[0]) * u[0] + (q[1] - a[1]) * u[1];
        return if (0.0..=far(a, b)).contains(&t) {
            off((a, b, 0.0), q)
        } else {
            ends_at
        };
    };
    let c = state.points[center];
    let turn = |p: P2| (p[1] - c[1]).atan2(p[0] - c[0]);
    let from_start = |p: P2| (turn(p) - turn(a)).rem_euclid(2.0 * PI);
    if from_start(q) <= from_start(b) {
        (far(c, q) - r).abs()
    } else {
        ends_at
    }
}

/// Every place of a copy is `d` from the sources, and never nearer.
#[track_caller]
fn apart(c: &Change, state: &SketchState, sources: &[&str], d: f64) {
    let s = &c.after.sketch;
    let copies = c.done.added.iter().filter(|id| {
        let e = s.entity(id);
        e.is_some_and(|e| !e.construction && matches!(e.geometry.kind(), "line" | "arc"))
    });
    let mut some = 0;
    for id in copies {
        some += 1;
        for q in along(s, state, id) {
            let least = sources.iter().map(|o| near(s, state, o, q));
            let least = least.fold(f64::INFINITY, f64::min);
            assert!((least - d).abs() < 1e-5, "{id} at {q:?} is {least} away");
        }
    }
    assert!(some > 0);
}

#[test]
fn an_offset_is_as_far_away_everywhere() {
    deep(|| {
        let sides = ["l1", "l2", "l3", "l4"];
        let start = plate(SIZES);
        let was = start.open().at_rest().state.freedom;
        // Inwards it keeps sharp corners, and every side is the distance away.
        let c = start.tool(&offset(&["l1"], 3.0, [15.0, 2.0]));
        assert_eq!(c.of("line").len(), 4);
        apart(&c, &c.state, &sides, 3.0);
        close(c.area(), 600.0);
        assert_eq!(c.state.freedom, was);
        // It follows when the plate gets larger.
        let mut wide = c.after.clone();
        wide.values.insert("dimensions/0/value".into(), 50.0);
        let now = wide.open().at_rest();
        apart(&c, &now.state, &sides, 3.0);

        // Outwards, around rounded corners.
        let mut c = start.tool(&fillet("l1", "l2", 5.0));
        let first = c.of("arc")[0].to_owned();
        c = c.after.tool(&fillet("l2", "l3", 4.0));
        let second = c.of("arc")[0].to_owned();
        let all = ["l1", "l2", "l3", "l4", first.as_str(), second.as_str()];
        let rounded = c.after.clone();
        let was = c.state.freedom;
        let c = rounded.tool(&offset(&["l2"], 2.0, [35.0, 10.0]));
        assert_eq!((c.of("line").len(), c.of("arc").len()), (4, 2));
        assert_eq!(c.state.freedom, was);
        for id in c.of("arc") {
            let r = c.curve(id).2;
            assert!((r - 7.0).abs() < 1e-6 || (r - 6.0).abs() < 1e-6, "{r}");
        }
        // Inwards past a round: the sides meet in a corner, as they were rounded.
        let c = rounded.tool(&offset(&["l2"], 4.5, [15.0, 10.0]));
        assert_eq!((c.of("line").len(), c.of("arc").len()), (4, 1));
        apart(&c, &c.state, &all, 4.5);

        // A row that is open, and only one of its curves.
        let open = drawn(
            &(points(&[
                ("p1", [0.0, 0.0]),
                ("p2", [10.0, 0.0]),
                ("p3", [15.0, 5.0]),
                ("p4", [10.0, 5.0]),
                ("p5", [15.0, 12.0]),
            ]) + &line("l1", "p1", "p2")
                + &arc("a1", "p4", "p2", "p3")
                + &line("l2", "p3", "p5")),
            "constraints = [\n{ id = \"k1\", type = \"tangent\", of = [\"l1\", \"a1\"] },\n{ id = \"k2\", type = \"tangent\", of = [\"a1\", \"l2\"] },\n]",
        );
        let c = open.tool(&offset(&["l1"], 1.0, [5.0, -3.0]));
        apart(&c, &c.state, &["l1", "a1", "l2"], 1.0);
        let c = open.tool(&SketchTool::Offset {
            of: vec!["a1".into()],
            distance: mm(1.0),
            toward: [12.0, 4.0],
            alone: true,
        });
        apart(&c, &c.state, &["a1"], 1.0);
        close(c.curve(c.of("arc")[0]).2, 4.0);

        // A circle, held in the middle and as far when it grows.
        let round = drawn(
            &(points(&[("p1", [3.0, 4.0])]) + &circle("c1", "p1", 5.0)),
            "dimensions = [\n{ id = \"d1\", type = \"radius\", of = [\"c1\"], value = \"5 mm\" },\n]",
        );
        let c = round.tool(&offset(&["c1"], 2.0, [3.0, 4.5]));
        close(c.state.radii[c.of("circle")[0]], 3.0);
        assert_eq!(c.state.freedom, 2);
        let mut more = c.after.clone();
        more.values.insert("dimensions/0/value".into(), 9.0);
        close(more.open().at_rest().state.radii[c.of("circle")[0]], 7.0);

        for (from, tool, why) in [
            (&start, offset(&["l1"], 11.0, [15.0, 2.0]), "further than"),
            (&round, offset(&["c1"], 5.0, [3.0, 4.5]), "further than"),
            (&start, offset(&["l1"], 1.0, [15.0, 0.0]), "beside"),
        ] {
            let e = from.try_tool(&tool).err().unwrap();
            assert!(e.message.contains(why), "{e:?}");
        }
    });
}

/// A round, a line, an arc and a spline to the right of the y axis.
fn mixed() -> Drawn {
    drawn(
        &(points(&[
            ("p1", [20.0, 5.0]),
            ("p2", [10.0, 0.0]),
            ("p3", [14.0, 8.0]),
            ("p4", [10.0, 8.0]),
            ("p5", [10.0, 12.0]),
            ("p6", [16.0, 15.0]),
            ("p7", [0.0, 12.0]),
        ]) + &circle("c1", "p1", 3.0)
            + &line("l1", "p2", "p3")
            + &arc("a1", "p4", "p3", "p5")
            + &line("l2", "p5", "p7")
            + "{ id = \"s1\", type = \"spline\", through = [\"p3\", \"p6\", \"p1\"] },\n"),
        "",
    )
}

const MIXED: [&str; 5] = ["c1", "l1", "a1", "l2", "s1"];

fn picks(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_mirrored_sketch_stays_mirrored() {
    deep(|| {
        let start = mixed();
        let was = start.open().at_rest().state.freedom;
        let c = start.tool(&SketchTool::Mirror {
            of: picks(&MIXED),
            line: "y_axis".into(),
        });
        // The end on the axis is one point for both sides, held on the axis.
        assert_eq!(c.state.freedom, was - 1);
        let twins = |s: &SketchState, tight: f64| {
            let of = |id: &str| {
                let copy = c.of(c.after.sketch.entity(id).unwrap().geometry.kind());
                let lines = ["l1", "l2"].iter().position(|l| *l == id).unwrap_or(0);
                copy[lines].to_owned()
            };
            let flip = |p: P2| [-p[0], p[1]];
            let sk = &c.after.sketch;
            for (id, turns) in [("l1", false), ("l2", false), ("a1", true)] {
                let (a, b, r) = ends(sk, s, id);
                let (p, q, t) = ends(sk, s, &of(id));
                let (p, q) = if turns { (q, p) } else { (p, q) };
                assert!(far(p, flip(a)) < tight && far(q, flip(b)) < tight, "{id}");
                assert!((r - t).abs() < tight);
            }
            assert!((s.radii["c1"] - s.radii[&of("c1")]).abs() < tight);
        };
        twins(&c.state, 1e-6);
        let mut open = c.after.open();
        drag(&mut open, "p5", [10.0, 12.0], [13.0, 16.0], 8, |s| {
            twins(s, 1e-5);
        });
        drag(&mut open, "p1", [20.0, 5.0], [26.0, 3.0], 8, |s| {
            twins(s, 1e-5);
        });

        // About a line that leans.
        let leaning = drawn(
            &(points(&[
                ("p1", [0.0, 0.0]),
                ("p2", [10.0, 10.0]),
                ("p3", [8.0, 2.0]),
                ("p4", [12.0, 2.0]),
                ("p5", [8.0, 6.0]),
            ]) + &line("l1", "p1", "p2")
                + &arc("a1", "p3", "p4", "p5")),
            "",
        );
        let c = leaning.tool(&SketchTool::Mirror {
            of: picks(&["a1"]),
            line: "l1".into(),
        });
        let new = c.of("arc")[0];
        both(c.curve(new), [6.0, 8.0], [2.0, 12.0]);
        assert_eq!(c.state.freedom, leaning.open().at_rest().state.freedom);
        let e = leaning.try_tool(&SketchTool::Mirror {
            of: picks(&["l1"]),
            line: "l1".into(),
        });
        assert!(e.err().unwrap().message.contains("pick what to copy"));
    });
}

/// `at` turned by `deg` about the origin and moved.
fn put(at: P2, deg: f64, by: P2) -> P2 {
    let (s, c) = deg.to_radians().sin_cos();
    [at[0] * c - at[1] * s + by[0], at[0] * s + at[1] * c + by[1]]
}

/// Every copy of `mixed` is where `places` says, in the order they were made.
#[track_caller]
fn copied(c: &Change, s: &SketchState, places: &[(f64, P2)], tight: f64) {
    let sk = &c.after.sketch;
    let new = |kind: &str| -> Vec<&String> {
        let all = sk.entities.iter().filter(|e| {
            !e.construction && e.geometry.kind() == kind && c.done.added.contains(&e.id)
        });
        all.map(|e| &e.id).collect()
    };
    let (lines, arcs, rounds) = (new("line"), new("arc"), new("circle"));
    assert_eq!(
        [lines.len(), arcs.len(), rounds.len()],
        [2 * places.len(), places.len(), places.len()]
    );
    for (n, (deg, by)) in places.iter().enumerate() {
        for (id, copy) in [
            ("l1", lines[2 * n]),
            ("l2", lines[2 * n + 1]),
            ("a1", arcs[n]),
        ] {
            let (a, b, r) = ends(sk, s, id);
            let (p, q, t) = ends(sk, s, copy);
            assert!(far(p, put(a, *deg, *by)) < tight, "{copy} of {id}");
            assert!(far(q, put(b, *deg, *by)) < tight, "{copy} of {id}");
            assert!((r - t).abs() < tight);
        }
        assert!((s.radii["c1"] - s.radii[rounds[n]]).abs() < tight);
    }
}

fn row(line: &str, count: u32, spacing: f64) -> PatternRow {
    PatternRow {
        line: line.into(),
        reversed: false,
        count,
        spacing: mm(spacing),
    }
}

#[test]
fn copies_in_a_row_are_one_spacing_apart() {
    deep(|| {
        let start = mixed();
        let was = start.open().at_rest().state.freedom;
        let c = start.tool(&SketchTool::LinearPattern {
            of: picks(&MIXED),
            along: row("x_axis", 3, 30.0),
            across: Some(row("y_axis", 2, 25.0)),
        });
        let places = |x: f64, y: f64| {
            [[x, 0.0], [2.0 * x, 0.0], [0.0, y], [x, y], [2.0 * x, y]].map(|by| (0.0, by))
        };
        copied(&c, &c.state, &places(30.0, 25.0), 1e-6);
        assert_eq!(c.state.freedom, was);
        assert_eq!(c.after.sketch.dimensions.len(), 2);
        let mut open = c.after.open();
        drag(&mut open, "p3", [14.0, 8.0], [15.0, 6.0], 6, |s| {
            copied(&c, s, &places(30.0, 25.0), 1e-4);
        });
        // One number spreads all of them.
        let mut wide = c.after.clone();
        wide.values.insert("dimensions/0/value".into(), 35.0);
        copied(&c, &wide.open().at_rest().state, &places(35.0, 25.0), 1e-5);

        // Along a line of the sketch, the other way.
        let c = start.tool(&SketchTool::LinearPattern {
            of: picks(&["c1"]),
            along: PatternRow {
                reversed: true,
                ..row("l1", 2, 80f64.sqrt())
            },
            across: None,
        });
        same(middle(&c, c.of("circle")[0]), [16.0, -3.0]);

        for (along, across, why) in [
            (row("x_axis", 1, 5.0), None, "second copy"),
            (row("x_axis", 201, 5.0), None, "1 to 200"),
            (row("x_axis", 2, 0.0), None, "more than zero"),
            (row("c1", 2, 5.0), None, "no line"),
            (
                row("x_axis", 2, 5.0),
                Some(row("x_axis", 2, 5.0)),
                "are one",
            ),
        ] {
            let tool = SketchTool::LinearPattern {
                of: picks(&["c1"]),
                along,
                across,
            };
            let e = start.try_tool(&tool).err().unwrap();
            assert!(e.message.contains(why), "{e:?}");
        }
    });
}

fn around(of: &[&str], count: u32, step: f64, clockwise: bool) -> SketchTool {
    SketchTool::CircularPattern {
        of: picks(of),
        center: "origin".into(),
        count,
        step: Size {
            value: format!("{step} deg"),
            is: step,
        },
        clockwise,
    }
}

#[test]
fn copies_around_a_point_are_one_angle_apart() {
    deep(|| {
        let start = mixed();
        let was = start.open().at_rest().state.freedom;
        for (count, step, clockwise) in [
            (4, 90.0, false),
            (3, 40.0, true),
            (6, 60.0, false),
            (2, 180.0, false),
            (3, 120.0, false),
        ] {
            let c = start.tool(&around(&MIXED, count, step, clockwise));
            let sign = if clockwise { -1.0 } else { 1.0 };
            let places: Vec<(f64, P2)> = (1..count)
                .map(|i| (sign * step * f64::from(i), [0.0, 0.0]))
                .collect();
            copied(&c, &c.state, &places, 1e-6);
            assert_eq!(c.state.freedom, was, "{count} at {step}");
            let mut open = c.after.open();
            drag(&mut open, "p5", [10.0, 12.0], [11.0, 13.0], 4, |s| {
                copied(&c, s, &places, 1e-4);
            });
        }
        // A bolt circle: one dimension for each hole after the first.
        let c = start.tool(&around(&["c1"], 8, 45.0, false));
        assert_eq!(c.after.sketch.dimensions.len(), 7);
        for (tool, why) in [
            (around(&["c1"], 9, 45.0, false), "lie on the first"),
            (around(&["c1"], 2, 200.0, false), "at most 180"),
        ] {
            let e = start.try_tool(&tool).err().unwrap();
            assert!(e.message.contains(why), "{e:?}");
        }
    });
}
