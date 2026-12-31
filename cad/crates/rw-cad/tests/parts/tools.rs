//! Shapes drawn in one go and the tools that change a sketch: where everything
//! is once the changed sketch is solved.

use std::collections::BTreeMap;

use rw_cad::Fault;
use rw_cad::sketch::{Outside, Projection, Sketcher};
use rw_cad::sketch_tools::{Applied, apply};
use rw_part::document::Sketch;
use rw_part::document::draw::{NewShape, Size, Spot};
use rw_part::document::sketch::Geometry;
use rw_part::worker::{RuleState, SketchState, SketchStatus, SketchTool};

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
