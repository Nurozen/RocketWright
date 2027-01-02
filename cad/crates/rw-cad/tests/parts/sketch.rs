//! The sketcher: where each constraint puts things, what a sketch says of
//! itself, and what happens under the pointer.

use std::f64::consts::PI;

use rw_cad::Code;
use rw_cad::sketch::{Outside, Projection, Sketcher};
use rw_part::worker::{
    LoopFaultKind, OutlineCurve, RuleState, SketchDrag, SketchSolved, SketchState, SketchStatus,
};

use super::examples::SLED;
use super::*;

pub(super) type P2 = [f64; 2];

/// The sketch `id` of `doc`, solved as the worker solves it.
fn open(doc: &PartDoc, id: &str, outside: &Outside) -> Sketcher {
    let values = values::resolve(doc, &[]).unwrap();
    let i = doc.features.iter().position(|f| f.id == id).unwrap();
    let value = |at: &str| Ok(values[&format!("/features/{i}/{at}")]);
    Sketcher::new(doc.features[i].sketch.as_ref().unwrap(), outside, &value).unwrap()
}

/// The sketch `f1` of a document that has nothing else, as it solves.
pub(super) fn solve_of(doc: &PartDoc) -> SketchState {
    open(doc, "f1", &Outside::default()).at_rest().state
}

/// A sketch by its lists, as lines of TOML.
pub(super) fn sketch(entities: &str, rules: &str) -> PartDoc {
    doc(&[format!(
        "\n[[features]]\nid = \"f1\"\nname = \"Sketch\"\nkind = \"sketch\"\non = {XY}\nentities = [\n{entities}\n]\n{rules}\n"
    )])
}

fn solved(entities: &str, rules: &str) -> SketchSolved {
    open(&sketch(entities, rules), "f1", &Outside::default()).at_rest()
}

pub(super) fn points(list: &[(&str, P2)]) -> String {
    let one = |(id, [x, y]): &(&str, P2)| {
        format!("{{ id = \"{id}\", type = \"point\", at = [{x:?}, {y:?}] }},\n")
    };
    list.iter().map(one).collect()
}

pub(super) fn line(id: &str, a: &str, b: &str) -> String {
    format!("{{ id = \"{id}\", type = \"line\", start = \"{a}\", end = \"{b}\" }},\n")
}

pub(super) fn circle(id: &str, center: &str, r: f64) -> String {
    format!("{{ id = \"{id}\", type = \"circle\", center = \"{center}\", radius = {r:?} }},\n")
}

pub(super) fn arc(id: &str, center: &str, a: &str, b: &str) -> String {
    format!(
        "{{ id = \"{id}\", type = \"arc\", center = \"{center}\", start = \"{a}\", end = \"{b}\" }},\n"
    )
}

fn constraint(kind: &str, of: &str) -> String {
    format!("constraints = [{{ id = \"k1\", type = \"{kind}\", of = [{of}] }}]")
}

fn apart(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn off(p: P2, a: P2, b: P2) -> f64 {
    ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / apart(a, b)
}

#[track_caller]
fn near(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-7, "{got} is not {want}");
}

/// Two crooked lines, two circles and an arc, with every constraint in turn: it
/// holds afterwards, and it takes away the freedom it should.
#[test]
fn every_constraint_puts_things_where_it_says() {
    let things = points(&[
        ("p1", [1.0, 2.0]),
        ("p2", [21.0, 5.0]),
        ("p3", [3.0, 14.0]),
        ("p4", [20.0, 19.0]),
        ("p5", [40.0, 3.0]),
        ("p6", [44.0, 21.0]),
        ("p7", [60.0, 0.0]),
        ("p8", [66.0, 1.0]),
        ("p9", [60.5, 6.0]),
    ]) + &line("l1", "p1", "p2")
        + &line("l2", "p3", "p4")
        + &circle("c1", "p5", 6.0)
        + &circle("c2", "p6", 7.0)
        + &arc("a1", "p7", "p8", "p9");
    // Nine points, two radii; an arc's ends are one distance from its centre.
    let all = 2 * 9 + 2 - 1;
    type Check = fn(&SketchState);
    let at = |s: &SketchState, p: &str| s.points[p];
    let _ = at;
    let table: [(&str, &str, u32, Check); 22] = [
        ("coincident", "\"p2\", \"p3\"", 2, |s| {
            near(apart(s.points["p2"], s.points["p3"]), 0.0);
        }),
        ("coincident", "\"p1\", \"origin\"", 2, |s| {
            near(apart(s.points["p1"], [0.0; 2]), 0.0);
        }),
        ("coincident", "\"p3\", \"l1\"", 1, |s| {
            near(off(s.points["p3"], s.points["p1"], s.points["p2"]), 0.0);
        }),
        ("coincident", "\"p4\", \"c1\"", 1, |s| {
            near(apart(s.points["p4"], s.points["p5"]), s.radii["c1"]);
        }),
        ("horizontal", "\"l1\"", 1, |s| {
            near(s.points["p1"][1], s.points["p2"][1]);
        }),
        ("horizontal", "\"p2\", \"p5\"", 1, |s| {
            near(s.points["p2"][1], s.points["p5"][1]);
        }),
        ("vertical", "\"l2\"", 1, |s| {
            near(s.points["p3"][0], s.points["p4"][0]);
        }),
        ("vertical", "\"p2\", \"p4\"", 1, |s| {
            near(s.points["p2"][0], s.points["p4"][0]);
        }),
        ("parallel", "\"l1\", \"l2\"", 1, |s| near(turn(s), 0.0)),
        ("perpendicular", "\"l1\", \"l2\"", 1, |s| {
            near(turn(s).abs(), PI / 2.0);
        }),
        ("tangent", "\"l1\", \"c1\"", 1, |s| {
            let d = off(s.points["p5"], s.points["p1"], s.points["p2"]);
            near(d.abs(), s.radii["c1"]);
        }),
        ("tangent", "\"c1\", \"c2\"", 1, |s| {
            let d = apart(s.points["p5"], s.points["p6"]);
            near(d, s.radii["c1"] + s.radii["c2"]);
        }),
        ("equal", "\"l1\", \"l2\"", 1, |s| {
            near(
                apart(s.points["p1"], s.points["p2"]),
                apart(s.points["p3"], s.points["p4"]),
            );
        }),
        ("equal", "\"c1\", \"a1\"", 1, |s| {
            near(s.radii["c1"], apart(s.points["p7"], s.points["p8"]));
        }),
        ("concentric", "\"c2\", \"a1\"", 2, |s| {
            near(apart(s.points["p6"], s.points["p7"]), 0.0);
        }),
        ("midpoint", "\"p3\", \"l1\"", 2, |s| {
            let [a, b] = [s.points["p1"], s.points["p2"]];
            let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            near(apart(s.points["p3"], middle), 0.0);
        }),
        ("symmetric", "\"p2\", \"p4\", \"x_axis\"", 2, |s| {
            let [a, b] = [s.points["p2"], s.points["p4"]];
            near(apart(a, [b[0], -b[1]]), 0.0);
        }),
        ("symmetric", "\"l1\", \"l2\", \"y_axis\"", 2, |s| {
            // The same line in the mirror, ends where they like.
            let flip = |p: P2| [-p[0], p[1]];
            let [a, b] = [flip(s.points["p1"]), flip(s.points["p2"])];
            near(off(s.points["p3"], a, b), 0.0);
            near(off(s.points["p4"], a, b), 0.0);
        }),
        ("collinear", "\"l1\", \"l2\"", 2, |s| {
            near(off(s.points["p3"], s.points["p1"], s.points["p2"]), 0.0);
            near(off(s.points["p4"], s.points["p1"], s.points["p2"]), 0.0);
        }),
        ("fix", "\"p3\"", 2, |s| {
            assert_eq!(s.points["p3"], [3.0, 14.0]);
        }),
        ("fix", "\"l1\"", 4, |s| {
            assert_eq!(s.points["p1"], [1.0, 2.0]);
            assert_eq!(s.points["p2"], [21.0, 5.0]);
        }),
        ("fix", "\"c1\"", 3, |s| {
            assert_eq!(s.points["p5"], [40.0, 3.0]);
            assert_eq!(s.radii["c1"], 6.0);
        }),
    ];
    deep(|| {
        let loose = solved(&things, "").state;
        assert_eq!(
            (loose.status, loose.freedom),
            (SketchStatus::Under, all),
            "{loose:?}"
        );
        assert_eq!(loose.free.len(), 9 + 5);
        for (kind, of, takes, check) in table {
            let s = solved(&things, &constraint(kind, of)).state;
            println!("{kind} on {of}: {} left", s.freedom);
            assert_eq!(s.rules["k1"], RuleState::Satisfied, "{kind} on {of}");
            assert_eq!(s.freedom, all - takes, "{kind} on {of}");
            check(&s);
        }
    });
}

/// From the first line's direction to the second's.
fn turn(s: &SketchState) -> f64 {
    let along = |a: &str, b: &str| {
        let [a, b] = [s.points[a], s.points[b]];
        [b[0] - a[0], b[1] - a[1]]
    };
    let (u, v) = (along("p1", "p2"), along("p3", "p4"));
    (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1])
}

#[test]
fn every_dimension_sets_its_size() {
    let things = points(&[
        ("p1", [1.0, 2.0]),
        ("p2", [21.0, 5.0]),
        ("p3", [3.0, 14.0]),
        ("p4", [20.0, 19.0]),
        ("p5", [40.0, 3.0]),
        ("p6", [45.0, 3.0]),
    ]) + &line("l1", "p1", "p2")
        + &line("l2", "p3", "p4")
        + &circle("c1", "p5", 6.0)
        + "{ id = \"e1\", type = \"ellipse\", center = \"p5\", major = \"p6\", minor_radius = 2.0 },\n";
    let rule = |kind: &str, of: &str, more: &str, value: &str| {
        let k = "constraints = [{ id = \"k1\", type = \"parallel\", of = [\"l1\", \"l2\"] }]\n";
        let k = if of == "\"l1\", \"l2\"" && kind == "distance" {
            k
        } else {
            ""
        };
        format!(
            "{k}dimensions = [{{ id = \"d1\", type = \"{kind}\", of = [{of}]{more}, value = \"{value}\" }}]"
        )
    };
    deep(|| {
        let of = |kind, of, more, value| solved(&things, &rule(kind, of, more, value)).state;
        let s = of("length", "\"l1\"", "", "30 mm");
        near(apart(s.points["p1"], s.points["p2"]), 30.0);
        let s = of("distance", "\"p1\", \"p3\"", "", "9 mm");
        near(apart(s.points["p1"], s.points["p3"]), 9.0);
        let s = of("distance", "\"p1\", \"p2\"", ", along = \"x\"", "25 mm");
        near(s.points["p2"][0] - s.points["p1"][0], 25.0);
        let s = of("distance", "\"p1\", \"p3\"", ", along = \"y\"", "7 mm");
        near(s.points["p3"][1] - s.points["p1"][1], 7.0);
        let s = of("distance", "\"p4\", \"l1\"", "", "11 mm");
        near(off(s.points["p4"], s.points["p1"], s.points["p2"]), 11.0);
        let s = of("distance", "\"l1\", \"l2\"", "", "8 mm");
        near(off(s.points["p4"], s.points["p1"], s.points["p2"]), 8.0);
        let s = of("radius", "\"c1\"", "", "4.5 mm");
        near(s.radii["c1"], 4.5);
        let s = of("diameter", "\"c1\"", "", "8 mm");
        near(s.radii["c1"], 4.0);
        let s = of("radius", "\"e1\"", "", "3 mm");
        near(s.radii["e1"], 3.0);
        let s = of("angle", "\"l1\", \"l2\"", "", "30 deg");
        near(turn(&s).to_degrees(), 30.0);
        let s = of("angle", "\"l1\", \"l2\"", ", supplement = true", "150 deg");
        near(turn(&s).to_degrees(), 30.0);
        // A driven one only says what it is.
        let driven =
            "dimensions = [{ id = \"d1\", type = \"length\", of = [\"l1\"], driven = true }]";
        let s = solved(&things, driven).state;
        near(s.driven["d1"], 20f64.hypot(3.0));
        assert!(s.rules.is_empty());
    });
}

/// A line whose ends are one point has no direction: what would be measured from
/// it is left out, and every number that is sent is one.
#[test]
fn what_cannot_be_measured_is_left_out() {
    let things = points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [0.0, 0.0]),
        ("p3", [3.0, 4.0]),
        ("p4", [30.0, 5.0]),
        ("p5", [20.0, 0.0]),
    ]) + &line("l1", "p1", "p2")
        + &line("l2", "p3", "p4")
        + &line("l3", "p1", "p5")
        + "{ id = \"e1\", type = \"ellipse\", center = \"p1\", major = \"p2\", minor_radius = 2.0 },\n";
    let asked = [
        ("d1", "distance", "\"p3\", \"l1\""),
        ("d2", "distance", "\"p1\", \"l1\""),
        ("d3", "distance", "\"l2\", \"l1\""),
        ("d4", "angle", "\"l1\", \"l2\""),
        ("d5", "angle", "\"l2\", \"l1\""),
        // These can be: nothing is a length too, and the other lines are lines.
        ("d6", "length", "\"l1\""),
        ("d7", "distance", "\"l1\", \"l3\""),
        ("d8", "distance", "\"p3\", \"l3\""),
    ];
    let one = |(id, kind, of): (&str, &str, &str)| {
        format!("{{ id = \"{id}\", type = \"{kind}\", of = [{of}], driven = true }},\n")
    };
    let driven: String = asked.into_iter().map(one).collect();
    let driven = format!("dimensions = [\n{driven}]");
    let held = "constraints = [{ id = \"k1\", type = \"fix\", of = [\"l3\"] },
  { id = \"k2\", type = \"coincident\", of = [\"p1\", \"p2\"] }]\n";
    let reads = |s: &SketchSolved| {
        let sent = serde_json::to_string(s).unwrap();
        assert_eq!(&serde_json::from_str::<SketchSolved>(&sent).unwrap(), s);
        let keys: Vec<&str> = s.state.driven.keys().map(String::as_str).collect();
        assert_eq!(keys, ["d6", "d7", "d8"], "{:?}", s.state.driven);
        near(s.state.driven["d6"], 0.0);
        near(s.state.driven["d8"], s.state.points["p3"][1]);
    };
    deep(|| {
        for held in ["", held] {
            let mut s = open(
                &sketch(&things, &format!("{held}{driven}")),
                "f1",
                &Outside::default(),
            );
            reads(&s.at_rest());
            for end in [[9.0, 9.0], [0.0, 0.0]] {
                reads(&s.drag(&to("p3", [3.0, 4.0], end)).unwrap());
            }
        }
    });
}

/// The sides of an angle are where they are drawn, so its number is at most half
/// a turn; a larger one was solved as another angle, on the other side each time.
#[test]
fn an_angle_is_half_a_turn_at_most() {
    let things = points(&[("p1", [0.0, 0.0]), ("p2", [20.0, 0.0]), ("p3", [18.0, 7.0])])
        + &line("l1", "p1", "p2")
        + &line("l2", "p1", "p3");
    let rule = |value: &str, more: &str| {
        format!(
            "constraints = [{{ id = \"k1\", type = \"fix\", of = [\"l1\"] }}]
dimensions = [
  {{ id = \"d1\", name = \"Lean\", type = \"angle\", of = [\"l1\", \"l2\"], value = \"{value}\"{more} }},
  {{ id = \"d2\", type = \"angle\", of = [\"l1\", \"l2\"], driven = true }},
]"
        )
    };
    let solve = |value: &str, more: &str| {
        let doc = sketch(&things, &rule(value, more));
        let v: f64 = value.split(' ').next().unwrap().parse().unwrap();
        // As the worker is asked, whatever the document's own check says.
        let value = |at: &str| Ok(if at == "dimensions/0/value" { v } else { 0.0 });
        Sketcher::new(
            doc.features[0].sketch.as_ref().unwrap(),
            &Outside::default(),
            &value,
        )
        .map(|mut s| s.at_rest().state)
    };
    deep(|| {
        for (value, more, is) in [
            ("0 deg", "", 0.0),
            ("160 deg", "", 160.0),
            ("180 deg", "", 180.0),
            ("180 deg", ", supplement = true", 0.0),
            ("20 deg", ", supplement = true", 160.0),
        ] {
            near(solve(value, more).unwrap().driven["d2"], is);
        }
        for (value, more) in [
            ("180.001 deg", ""),
            ("200 deg", ""),
            ("200 deg", ", supplement = true"),
            ("380 deg", ""),
            ("540 deg", ", supplement = true"),
        ] {
            let e = solve(value, more).unwrap_err();
            assert_eq!(e.code, Code::Value, "{value}{more}");
            assert!(e.message.starts_with("dimension \"Lean\": "), "{e:?}");
            assert!(e.message.contains("0 to 180 deg"), "{e:?}");
        }
    });
}

/// The sled's cradle, whole and with two of its dimensions taken out.
#[test]
fn a_sketch_says_what_is_left_open() {
    deep(|| {
        let id = |d: &PartDoc| {
            let cradle = d.features.iter().find(|f| f.name == "Battery cradle");
            cradle.unwrap().id.clone()
        };
        let whole = parse(SLED);
        let f = id(&whole);
        let all = open(&whole, &f, &Outside::default()).at_rest();
        assert_eq!(all.state.status, SketchStatus::Full);
        assert_eq!((all.state.freedom, all.state.free.len()), (0, 0));
        let regions = all.regions.unwrap();
        let mut names: Vec<_> = regions.closed.iter().map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Left strap slot", "Right strap slot"]);
        near(regions.closed[0].area, 36.0);
        assert!(regions.faults.is_empty(), "{:?}", regions.faults);

        let mut less = whole;
        let at = less.features.iter_mut().find(|x| x.id == f).unwrap();
        let dims = &mut at.sketch.as_mut().unwrap().dimensions;
        dims.retain(|d| d.name != "Strap slot width" && d.name != "Left strap slot from middle");
        let open = open(&less, &f, &Outside::default()).at_rest().state;
        assert_eq!((open.status, open.freedom), (SketchStatus::Under, 2));
        // The width is shared by both slots, the middle of the right one stays.
        for moves in ["p79", "l80", "l90", "p85"] {
            assert!(open.free.iter().any(|e| e == moves), "{:?}", open.free);
        }
        for stays in ["p58", "l62", "p89", "p74"] {
            assert!(!open.free.iter().any(|e| e == stays), "{:?}", open.free);
        }
    });
}

#[test]
fn what_clashes_and_what_is_said_twice_is_named() {
    let bar = points(&[("p1", [0.0, 0.0]), ("p2", [20.0, 1.0])]) + &line("l1", "p1", "p2");
    let two = |value: &str| {
        format!(
            "constraints = [{{ id = \"k1\", type = \"horizontal\", of = [\"l1\"] }}]\ndimensions = [\n  {{ id = \"d1\", name = \"Long\", type = \"length\", of = [\"l1\"], value = \"20 mm\" }},\n  {{ id = \"d2\", name = \"Reach\", type = \"distance\", of = [\"p1\", \"p2\"], along = \"x\", value = \"{value}\" }},\n]"
        )
    };
    deep(|| {
        let clash = solved(&bar, &two("25 mm"));
        let s = &clash.state;
        assert_eq!(s.status, SketchStatus::Conflict);
        let bad = |id: &str| s.rules[id] == RuleState::Conflicting;
        // A length is never less than its reach, whichever way the line runs.
        assert!(bad("d1") && bad("d2") && !bad("k1"), "{:?}", s.rules);
        let what = s.message.as_deref().unwrap();
        for name in [r#""Long""#, r#""Reach""#] {
            assert!(what.contains(name), "{what}");
        }
        assert!(clash.regions.is_none());
        // A feature that needs the sketch says the same.
        let built = make(&sketch(&bar, &two("25 mm")));
        assert_eq!(failure(&built, "f1").message, what);
        assert_eq!(built.sketches[0].state.rules, s.rules);

        let again = solved(&bar, &two("20 mm")).state;
        assert_eq!(again.status, SketchStatus::Over);
        assert_eq!(again.rules["d2"], RuleState::Redundant);
        assert_eq!(again.rules["d1"], RuleState::Satisfied);
        // It still says how much can move.
        assert_eq!(again.freedom, 2);
        assert!(again.message.is_none());
    });
}

/// What has nothing to do with a conflict is not named, and a curve that only its
/// `fix` holds can move when that is left out.
#[test]
fn only_what_takes_part_in_a_conflict_is_named() {
    let two = points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [20.0, 0.0]),
        ("p3", [0.0, 50.0]),
        ("p4", [30.0, 50.0]),
    ]) + &line("l1", "p1", "p2")
        + &line("l2", "p3", "p4");
    let rules = r#"constraints = [
  { id = "k1", type = "fix", of = ["l1"] },
  { id = "k2", type = "horizontal", of = ["l2"] },
  { id = "k3", type = "vertical", of = ["p1", "p3"] },
]
dimensions = [
  { id = "d1", type = "length", of = ["l1"], value = "25 mm" },
  { id = "d2", type = "length", of = ["l2"], value = "30 mm" },
]"#;
    deep(|| {
        let s = solved(&two, rules).state;
        assert_eq!(s.status, SketchStatus::Conflict);
        let bad = (s.rules.iter()).filter(|(_, r)| **r == RuleState::Conflicting);
        let bad: Vec<&str> = bad.map(|(id, _)| id.as_str()).collect();
        assert_eq!(bad, ["d1", "k1"]);
    });
}

/// Turning either way from there is no better for the solver.
#[test]
fn lines_drawn_along_each_other_are_made_square() {
    let two = points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [20.0, 0.0]),
        ("p3", [5.0, 10.0]),
        ("p4", [25.0, 10.0]),
    ]) + &line("l1", "p1", "p2")
        + &line("l2", "p3", "p4");
    for rules in [
        r#"constraints = [
  { id = "k1", type = "perpendicular", of = ["l1", "l2"] },
]"#,
        r#"constraints = [
  { id = "k1", type = "perpendicular", of = ["l1", "l2"] },
  { id = "k2", type = "horizontal", of = ["l2"] },
]"#,
    ] {
        deep(|| {
            let s = solved(&two, rules).state;
            assert_eq!(s.status, SketchStatus::Under, "{:?}", s.message);
            let way = |a: &str, b: &str| {
                let (a, b) = (s.points[a], s.points[b]);
                [b[0] - a[0], b[1] - a[1]]
            };
            let (a, b) = (way("p1", "p2"), way("p3", "p4"));
            near(a[0] * b[0] + a[1] * b[1], 0.0);
            near(apart(s.points["p1"], s.points["p2"]), 20.0);
            sound(&sketch(&two, rules));
        });
    }
}

#[test]
fn regions_have_names_and_can_be_picked() {
    // A circle cut in two by a line, and a square with a hole.
    let things = points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [-10.0, 0.0]),
        ("p3", [10.0, 0.0]),
        ("p4", [30.0, 0.0]),
        ("p5", [40.0, 0.0]),
        ("p6", [40.0, 10.0]),
        ("p7", [30.0, 10.0]),
        ("p8", [35.0, 5.0]),
    ]) + &circle("c1", "p1", 5.0)
        + &line("l1", "p2", "p3")
        + &line("l2", "p4", "p5")
        + &line("l3", "p5", "p6")
        + &line("l4", "p6", "p7")
        + &line("l5", "p7", "p4")
        + &circle("c2", "p8", 2.0);
    deep(|| {
        let d = sketch(
            &things,
            "shapes = [{ id = \"s1\", type = \"rectangle\", name = \"Window\", members = [\"l2\", \"l3\", \"l4\", \"l5\"] }]",
        );
        let found = open(&d, "f1", &Outside::default()).at_rest();
        let regions = found.regions.unwrap();
        let mut names: Vec<_> = (regions.closed.iter())
            .map(|r| (r.name.as_str(), (r.area * 1e3).round() / 1e3))
            .collect();
        names.sort_by(|a, b| a.0.cmp(b.0));
        let half = (PI * 12.5 * 1e3).round() / 1e3;
        assert_eq!(names.len(), 4, "{names:?}");
        assert_eq!(names[0].0, "Window");
        near(names[0].1, 87.434);
        assert_eq!(names[1], ("c1, l1", half));
        assert_eq!(names[2], ("c1, l1 (2)", half));
        assert_eq!(names[3], ("c2", 12.566));
        // The line's ends beyond the circle are loose.
        assert_eq!(regions.faults.len(), 1);
        assert_eq!(regions.faults[0].what, LoopFaultKind::Open);
        assert_eq!(regions.faults[0].curves, ["l1"]);

        // Each can be written into a document as it is.
        for r in &regions.closed {
            let list = |l: &[String]| format!("[\"{}\"]", l.join("\", \""));
            let holes: Vec<String> = r.holes.iter().map(|h| list(h)).collect();
            let sides = match r.sides.len() {
                0 => String::new(),
                _ => format!(", sides = {}", list(&r.sides)),
            };
            let pick = feature(
                "f2",
                "extrude",
                &format!(
                    "profiles = {{ sketch = \"f1\", pick = \"regions\", regions = [{{ outer = {}, holes = [{}]{sides} }}] }}\ndistance = \"2 mm\"",
                    list(&r.outer),
                    holes.join(", ")
                ),
            );
            let text = rw_part::document::format(&d) + &pick;
            close(volume(&sound(&parse(&text))), 2.0 * r.area);
        }
        let sides: Vec<_> = (regions.closed.iter()).map(|r| r.sides.join(" ")).collect();
        assert!(sides.iter().any(|s| s == "inside left"), "{sides:?}");
        assert!(sides.iter().any(|s| s == "inside right"), "{sides:?}");
    });
}

#[test]
fn loops_that_enclose_nothing_are_named() {
    deep(|| {
        let square = |bow: bool| {
            let (c, d) = if bow {
                ([0.0, 10.0], [10.0, 10.0])
            } else {
                ([10.0, 10.0], [0.0, 10.0])
            };
            points(&[
                ("p1", [0.0, 0.0]),
                ("p2", [10.0, 0.0]),
                ("p3", c),
                ("p4", d),
            ]) + &line("l1", "p1", "p2")
                + &line("l2", "p2", "p3")
                + &line("l3", "p3", "p4")
        };
        let faults = |entities: String| {
            let found = solved(&entities, "").regions.unwrap();
            assert_eq!(found.faults.len(), 1, "{:#?}", found.faults);
            (found.closed.len(), found.faults[0].clone())
        };
        let (closed, open) = faults(square(false));
        assert_eq!((closed, open.what), (0, LoopFaultKind::Open));
        assert_eq!(open.curves, ["l1", "l2", "l3"]);
        assert_eq!(open.at, [[0.0, 0.0], [0.0, 10.0]]);
        assert!(open.message.contains("not closed, at [0.000, 0.000]"));

        let (closed, bow) = faults(square(true) + &line("l4", "p4", "p1"));
        assert_eq!((closed, bow.what), (2, LoopFaultKind::Crossing));
        assert!(apart(bow.at[0], [5.0, 5.0]) < 1e-9, "{bow:?}");
        assert!(bow.message.contains("`l2` and `l4`"), "{}", bow.message);

        // There and back again.
        let thin = points(&[("p1", [0.0, 0.0]), ("p2", [10.0, 0.0]), ("p3", [4.0, 0.0])])
            + &line("l1", "p1", "p2")
            + &line("l2", "p2", "p3")
            + &line("l3", "p3", "p1");
        let (closed, empty) = faults(thin);
        assert_eq!((closed, empty.what), (0, LoopFaultKind::Empty));

        // A spline that goes through itself.
        let eight = points(&[
            ("p1", [0.0, 0.0]),
            ("p2", [10.0, 10.0]),
            ("p3", [20.0, 0.0]),
            ("p4", [0.0, 12.0]),
        ]) + "{ id = \"b1\", type = \"spline\", through = [\"p1\", \"p2\", \"p3\", \"p4\"], closed = true },\n";
        assert_eq!(faults(eight).1.what, LoopFaultKind::Crossing);

        // A feature that needs a region says the same.
        let open = sketch(&square(false), "");
        let text = rw_part::document::format(&open) + &extrude("f2", "f1", "new_body", 3.0);
        let b = make(&parse(&text));
        all_ok_but(&b, "f2");
        let why = &failure(&b, "f2").message;
        assert!(why.contains("l1, l2, l3 is not closed"), "{why}");
        assert_eq!(b.sketches[0].faults[0].what, LoopFaultKind::Open);
    });
}

fn all_ok_but(built: &Built, id: &str) {
    for o in built.outcomes.iter().filter(|o| o.id != id) {
        assert_eq!(o.status, Status::Ok, "{}", o.id);
    }
}

fn to(of: &str, from: P2, to: P2) -> SketchDrag {
    SketchDrag {
        of: of.to_owned(),
        from: Some(from),
        to,
    }
}

/// Drags `of` from `from` to `end` in `n` frames; every frame stays on the
/// constraints, which `sound` looks at.
pub(super) fn drag(
    s: &mut Sketcher,
    of: &str,
    from: P2,
    end: P2,
    n: usize,
    sound: impl Fn(&SketchState),
) -> SketchSolved {
    let mut last = None;
    for i in 1..=n {
        let t = i as f64 / n as f64;
        let at = [
            from[0] + (end[0] - from[0]) * t,
            from[1] + (end[1] - from[1]) * t,
        ];
        let now = s.drag(&to(of, from, at)).unwrap();
        sound(&now.state);
        last = Some(now);
    }
    last.unwrap()
}

#[test]
fn what_is_dragged_follows_the_pointer_and_the_rest_its_constraints() {
    // A rectangle on the origin with nothing but its directions given.
    let corner = points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [20.0, 0.0]),
        ("p3", [20.0, 10.0]),
        ("p4", [0.0, 10.0]),
    ]) + &line("l1", "p1", "p2")
        + &line("l2", "p2", "p3")
        + &line("l3", "p3", "p4")
        + &line("l4", "p4", "p1");
    let square = "constraints = [
  { id = \"k1\", type = \"coincident\", of = [\"p1\", \"origin\"] },
  { id = \"k2\", type = \"horizontal\", of = [\"l1\"] },
  { id = \"k3\", type = \"vertical\", of = [\"l2\"] },
  { id = \"k4\", type = \"horizontal\", of = [\"l3\"] },
  { id = \"k5\", type = \"vertical\", of = [\"l4\"] },
]";
    let holds = |s: &SketchState| {
        near(s.points["p1"][0], 0.0);
        near(s.points["p2"][1], 0.0);
        near(s.points["p2"][0], s.points["p3"][0]);
        near(s.points["p3"][1], s.points["p4"][1]);
        near(s.points["p4"][0], 0.0);
    };
    deep(|| {
        let mut s = open(&sketch(&corner, square), "f1", &Outside::default());
        let still = s.at_rest();
        assert_eq!(still.state.freedom, 2);
        let end = drag(&mut s, "p3", [20.0, 10.0], [35.0, 4.0], 20, holds);
        let how = end.drag.unwrap();
        assert!(how.reached && !how.more, "{how:?}");
        near(apart(end.state.points["p3"], [35.0, 4.0]), 0.0);
        assert_eq!((end.state.freedom, end.regions.is_none()), (2, true));
        // A side follows with the place it was taken at, three tenths up, and
        // grows to do so: its foot stays on the axis.
        let end = drag(&mut s, "l2", [20.0, 3.0], [28.0, 5.0], 5, holds);
        near(end.state.points["p2"][0], 28.0);
        near(end.state.points["p3"][1], 5.0 / 0.3);
        // Another drag begins where the sketch was sent, not where the last one
        // ended; so does letting go.
        assert_eq!(s.at_rest(), still);
        // One frame over the whole way ends at the same place as many.
        let jump = s.drag(&to("p3", [20.0, 10.0], [35.0, 4.0])).unwrap();
        near(apart(jump.state.points["p3"], [35.0, 4.0]), 0.0);
        // What is held does not move, and says so.
        let held = s.drag(&to("p1", [0.0, 0.0], [5.0, 5.0])).unwrap();
        assert_eq!(held.drag.unwrap().at, [0.0, 0.0]);
        assert!(!held.drag.unwrap().reached);
        assert_eq!(held.state.points, still.state.points);
        assert!(s.drag(&to("p9", [0.0, 0.0], [5.0, 5.0])).is_err());
    });
}

#[test]
fn a_drag_goes_as_near_as_the_sketch_lets_it() {
    // A bar of 20 mm that turns about the origin, with a second one on it.
    let arm = points(&[("p1", [0.0, 0.0]), ("p2", [20.0, 0.0]), ("p3", [32.0, 5.0])])
        + &line("l1", "p1", "p2")
        + &line("l2", "p2", "p3");
    let sizes = "constraints = [{ id = \"k1\", type = \"coincident\", of = [\"p1\", \"origin\"] }]
dimensions = [
  { id = \"d1\", type = \"length\", of = [\"l1\"], value = \"20 mm\" },
  { id = \"d2\", type = \"length\", of = [\"l2\"], value = \"13 mm\" },
]";
    let holds = |s: &SketchState| {
        near(apart(s.points["p1"], s.points["p2"]), 20.0);
        near(apart(s.points["p2"], s.points["p3"]), 13.0);
    };
    deep(|| {
        let mut s = open(&sketch(&arm, sizes), "f1", &Outside::default());
        // It does not fold over on the way: the elbow stays on its own side.
        let near_by = drag(&mut s, "p3", [32.0, 5.0], [20.0, 20.0], 40, holds);
        assert!(near_by.drag.unwrap().reached);
        let p = &near_by.state.points;
        assert!(off(p["p2"], p["p1"], p["p3"]) < 0.0, "{p:?}");
        // Stretched out at the pointer: no place is nearer than 17 mm, and the
        // solver stops looking when a step gains next to nothing.
        let end = drag(&mut s, "p3", [32.0, 5.0], [0.0, 50.0], 60, holds);
        let how = end.drag.unwrap();
        assert!(!how.reached, "{how:?}");
        assert!(apart(how.at, [0.0, 50.0]) < 17.01, "{how:?}");
        // The bar itself turns about its end.
        let turned = drag(&mut s, "l1", [10.0, 0.0], [0.0, 10.0], 30, holds);
        assert!(apart(turned.state.points["p2"], [0.0, 20.0]) < 1.0);
    });
}

#[test]
fn a_large_blocked_drag_settles_when_the_pointer_rests() {
    // Forty circles of one size, the first with its middle on the x axis.
    let mut all = String::new();
    let mut rules = String::from(
        "constraints = [\n  { id = \"k1\", type = \"coincident\", of = [\"p1\", \"x_axis\"] },\n",
    );
    for i in 1..=40 {
        all += &points(&[(format!("p{i}").as_str(), [20.0 * f64::from(i - 1), 0.0])]);
        all +=
            &format!("{{ id = \"c{i}\", type = \"circle\", center = \"p{i}\", radius = 5.0 }},\n");
        if i > 1 {
            rules +=
                &format!("  {{ id = \"k{i}\", type = \"equal\", of = [\"c1\", \"c{i}\"] }},\n");
        }
    }
    let holds = |s: &SketchState| near(s.points["p1"][1], 0.0);
    deep(|| {
        let mut s = open(
            &sketch(&all, &(rules.clone() + "]")),
            "f1",
            &Outside::default(),
        );
        // While the pointer goes on, a frame looks only at what is near by.
        let moving = drag(&mut s, "p1", [0.0, 0.0], [30.0, 40.0], 20, holds);
        let how = moving.drag.unwrap();
        assert!(!how.reached && how.more, "{how:?}");
        near(apart(how.at, [30.0, 0.0]), 0.0);
        // The same frame again, until there is no more to do.
        let mut rest = moving;
        for _ in 0..5 {
            if !rest.drag.unwrap().more {
                break;
            }
            rest = s.drag(&to("p1", [0.0, 0.0], [30.0, 40.0])).unwrap();
            holds(&rest.state);
        }
        let how = rest.drag.unwrap();
        assert!(!how.reached && !how.more, "{how:?}");
        near(apart(how.at, [30.0, 0.0]), 0.0);
        // And back to where it can go.
        let back = drag(&mut s, "p1", [0.0, 0.0], [-10.0, 0.0], 1, holds);
        assert!(back.drag.unwrap().reached, "{:?}", back.drag);
    });
}

#[test]
fn round_things_take_the_pointer_for_their_radius_or_their_place() {
    let things = points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [50.0, 0.0]),
        ("p3", [60.0, 0.0]),
        ("p4", [50.0, 10.0]),
        ("p5", [80.0, 0.0]),
    ]) + &circle("c1", "p1", 5.0)
        + &arc("a1", "p2", "p3", "p4")
        + &circle("c2", "p5", 4.0);
    let given =
        "dimensions = [{ id = \"d1\", type = \"radius\", of = [\"c2\"], value = \"4 mm\" }]";
    deep(|| {
        let mut s = open(&sketch(&things, given), "f1", &Outside::default());
        let end = drag(&mut s, "c1", [5.0, 0.0], [0.0, 9.0], 10, |s| {
            near(apart(s.points["p1"], [0.0; 2]), 0.0);
        });
        near(end.state.radii["c1"], 9.0);
        assert!(end.drag.unwrap().reached);
        let end = drag(&mut s, "a1", [57.0, 7.0], [62.0, 9.0], 10, |s| {
            near(apart(s.points["p2"], [50.0, 0.0]), 0.0);
        });
        let r = 12f64.hypot(9.0);
        near(apart(end.state.points["p3"], [50.0 + r, 0.0]), 0.0);
        near(apart(end.state.points["p4"], [50.0, r]), 0.0);
        // Its radius is given, so the whole circle goes.
        let end = drag(&mut s, "c2", [84.0, 0.0], [90.0, 7.0], 10, |s| {
            near(s.radii["c2"], 4.0);
        });
        near(apart(end.state.points["p5"], [86.0, 7.0]), 0.0);
        near(apart(end.drag.unwrap().at, [90.0, 7.0]), 0.0);
    });
}

/// The corners of a rounded plate stay round corners while it is pulled about.
#[test]
fn fillets_keep_their_corners_in_a_drag() {
    let plate = points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [30.0, 0.0]),
        ("p3", [30.0, 14.0]),
        ("p4", [24.0, 20.0]),
        ("p5", [24.0, 14.0]),
        ("p6", [0.0, 20.0]),
    ]) + &line("l1", "p1", "p2")
        + &line("l2", "p2", "p3")
        + &arc("a1", "p5", "p3", "p4")
        + &line("l3", "p4", "p6")
        + &line("l4", "p6", "p1");
    let rules = "constraints = [
  { id = \"k1\", type = \"coincident\", of = [\"p1\", \"origin\"] },
  { id = \"k2\", type = \"horizontal\", of = [\"l1\"] },
  { id = \"k3\", type = \"vertical\", of = [\"l2\"] },
  { id = \"k4\", type = \"horizontal\", of = [\"l3\"] },
  { id = \"k5\", type = \"vertical\", of = [\"l4\"] },
  { id = \"k6\", type = \"tangent\", of = [\"l2\", \"a1\"] },
  { id = \"k7\", type = \"tangent\", of = [\"l3\", \"a1\"] },
]
dimensions = [{ id = \"d1\", type = \"radius\", of = [\"a1\"], value = \"6 mm\" }]";
    deep(|| {
        let mut s = open(&sketch(&plate, rules), "f1", &Outside::default());
        assert_eq!(s.at_rest().state.freedom, 2);
        let round = |s: &SketchState| {
            let p = &s.points;
            near(apart(p["p5"], p["p3"]), 6.0);
            near(apart(p["p5"], [p["p3"][0] - 6.0, p["p3"][1]]), 0.0);
            near(apart(p["p5"], [p["p4"][0], p["p4"][1] - 6.0]), 0.0);
            assert!(s.turned.is_empty());
        };
        drag(&mut s, "p4", [24.0, 20.0], [44.0, 33.0], 25, round);
        // Past where the round has no more room.
        let end = drag(&mut s, "p4", [24.0, 20.0], [-15.0, -12.0], 40, round);
        assert!(!end.drag.unwrap().reached, "{:?}", end.drag);
        let p = &end.state.points;
        assert!(p["p3"][1] > 0.1 && p["p4"][0] > 0.1, "{p:?}");
        // The same drag finds its way out of there again.
        let mut back = end;
        for i in 1..=40 {
            let t = f64::from(i) / 40.0;
            let at = [-15.0 + 59.0 * t, -12.0 + 45.0 * t];
            back = s.drag(&to("p4", [24.0, 20.0], at)).unwrap();
            round(&back.state);
        }
        assert!(back.drag.unwrap().reached, "{:?}", back.drag);
    });
}

#[test]
fn what_points_do_not_say_is_drawn() {
    let things = points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [10.0, 8.0]),
        ("p3", [20.0, 0.0]),
        ("p4", [0.0, 30.0]),
    ]) + "{ id = \"b1\", type = \"spline\", through = [\"p1\", \"p2\", \"p3\"] },\n{ id = \"t1\", type = \"text\", at = \"p4\", text = \"O\", font = \"Liberation Sans\", height = \"10 mm\" },\n";
    deep(|| {
        let mut s = open(&sketch(&things, ""), "f1", &Outside::default());
        let still = s.at_rest();
        let [OutlineCurve::Spline { points, knots, .. }] = &still.state.drawn["b1"][..] else {
            panic!("{:?}", still.state.drawn);
        };
        assert_eq!((points.len(), knots.len()), (7, 11));
        near(apart(points[3], [10.0, 8.0]), 0.0);
        assert!(!still.state.drawn["t1"].is_empty());
        // The letter is a ring and what is in it.
        let regions = still.regions.unwrap();
        assert_eq!(regions.closed.len(), 2, "{:?}", regions.closed);
        let end = drag(&mut s, "b1", [10.0, 8.0], [15.0, 9.0], 4, |_| {});
        near(apart(end.state.points["p1"], [5.0, 1.0]), 0.0);
        let [OutlineCurve::Spline { points, .. }] = &end.state.drawn["b1"][..] else {
            panic!("{:?}", end.state.drawn);
        };
        near(apart(points[0], [5.0, 1.0]), 0.0);
        // A text goes with its point.
        let end = drag(&mut s, "t1", [1.0, 31.0], [4.0, 32.0], 4, |_| {});
        near(apart(end.state.points["p4"], [4.0, 32.0]), 0.0);
    });
}

/// What a sketch takes from outside is where the part has it, and stays there.
#[test]
fn what_comes_from_outside_is_part_of_the_drawing() {
    let mut outside = Outside::default();
    let edge = Projection::Line([0.0, 5.0], [30.0, 5.0]);
    outside.projections.insert("j1".to_owned(), edge);
    outside.pierced.insert("k1".to_owned(), [12.0, 9.0]);
    let things = points(&[("p1", [1.0, 1.0]), ("p2", [7.0, 7.0])])
        + "{ id = \"j1\", type = \"projected\", from = { edge = \"f1:side:l1\" } },\n";
    let rules = "constraints = [
  { id = \"k1\", type = \"pierce\", of = [\"p1\"], curve = { axis = \"z\" } },
  { id = \"k2\", type = \"coincident\", of = [\"p2\", \"j1.end\"] },
]";
    deep(|| {
        let mut s = open(&sketch(&things, rules), "f1", &outside);
        let still = s.at_rest().state;
        assert_eq!(still.status, SketchStatus::Full);
        assert_eq!(still.points["p1"], [12.0, 9.0]);
        near(apart(still.points["p2"], [30.0, 5.0]), 0.0);
        assert_eq!(still.points["j1.start"], [0.0, 5.0]);
        assert_eq!(still.drawn["j1"].len(), 1);
        let held = s.drag(&to("j1", [9.0, 5.0], [9.0, 9.0])).unwrap();
        assert!(!held.drag.unwrap().reached);
        assert_eq!(held.state.points, still.points);
    });
}

/// The same on the built part: a pierce and a projected edge are looked up there.
#[test]
fn a_sketch_finds_what_it_takes_on_the_part_before_it() {
    deep(|| {
        let b = sound(&with(block(), []));
        let on_top = format!(
            "\n[[features]]\nid = \"f3\"\nname = \"On top\"\nkind = \"sketch\"\non = {{ face = \"f2:top\" }}\nentities = [\n{}{{ id = \"j1\", type = \"projected\", from = {{ edge = \"{}\" }} }},\n]\n",
            points(&[("p1", [5.0, 5.0])]),
            edge(&b, "f2:side:l2", "f2:top"),
        );
        let d = with(block(), [on_top]);
        let f = d.features.last().unwrap();
        let outside = b.around(f, 0.0, &[]).unwrap();
        let s = open(&d, "f3", &outside).at_rest().state;
        near(apart(s.points["j1.start"], s.points["j1.end"]), 40.0);
        // The build says the same, with the axes the numbers are in.
        let built = sound(&d);
        let said = built.sketches.last().unwrap().wire();
        assert_eq!(said.state, s);
        assert_eq!(said.frame.origin[2], 10.0);
        assert_eq!(said.frame.z, [0.0, 0.0, 1.0]);
    });
}

/// A sketch `f9` on `on` with these things in it.
fn drawn_on(on: &str, entities: &str, rules: &str) -> String {
    format!(
        "\n[[features]]\nid = \"f9\"\nname = \"Seen\"\nkind = \"sketch\"\non = {on}\nentities = [\n{entities}]\n{rules}\n"
    )
}

fn projected(id: &str, from: &str) -> String {
    format!("{{ id = \"{id}\", type = \"projected\", from = {{ {from} }} }},\n")
}

/// What cannot be projected is told of by itself: the rest is there, and what is
/// put on it has to wait.
#[test]
fn what_cannot_be_projected_leaves_the_rest_standing() {
    deep(|| {
        let b = sound(&with(block(), []));
        let (across, up) = (
            edge(&b, "f2:side:l2", "f2:top"),
            edge(&b, "f2:side:l1", "f2:side:l2"),
        );
        let things = [
            points(&[("p1", [5.0, 5.0])]),
            projected("j1", &format!("edge = \"{across}\"")),
            projected("j2", r#"edge = "f2:gone|f2:top""#),
            projected("j3", r#"face = "f2:side:l1""#),
            projected("j4", &format!("edge = \"{up}\"")),
        ];
        let rules = r#"constraints = [
  { id = "k1", type = "coincident", of = ["p1", "j2.end"] },
  { id = "k2", type = "coincident", of = ["p1", "j1"] },
]"#;
        let on = r#"{ face = "f2:top" }"#;
        let d = with(block(), [drawn_on(on, &things.concat(), rules)]);
        let f = d.features.last().unwrap();
        let outside = b.around(f, 0.0, &[]).unwrap();
        let s = open(&d, "f9", &outside).at_rest().state;
        assert_eq!(s.unseen.keys().collect::<Vec<_>>(), ["j2", "j3"]);
        assert!(s.unseen["j2"].contains("`f2:gone|f2:top`"), "{s:?}");
        let side = "the face `f2:side:l1` cannot be projected: ";
        assert!(s.unseen["j3"].starts_with(side), "{s:?}");
        assert_eq!(s.status, SketchStatus::Under);
        assert_eq!(s.rules.keys().collect::<Vec<_>>(), ["k2"]);
        near(apart(s.points["j1.start"], s.points["j1.end"]), 40.0);
        // An edge on its end is a point.
        assert!(s.points.contains_key("j4"));
        // A build does not go on without them, and has the same to show.
        let built = make(&d);
        let e = failure(&built, "f9");
        assert!(matches!(e.code, Code::ReferenceLost | Code::Unsupported));
        assert_eq!(built.sketches.last().unwrap().state, s);
        // A curve that ends on one is nowhere.
        let hung = things.concat() + &line("l1", "p1", "j2.start");
        let d = with(block(), [drawn_on(on, &hung, "")]);
        let e = failure(&make(&d), "f9").message.clone();
        assert!(e.contains("`f2:gone|f2:top`"), "{e}");
    });
}

/// A round edge on its side is a line, and what is neither straight nor round is
/// a spline.
#[test]
fn edges_are_projected_as_what_is_seen_of_them() {
    deep(|| {
        let seen = |on: &str, body: Vec<String>, a: &str, b: &str| {
            let from = edge(&sound(&doc(&body)), a, b);
            let from = projected("j1", &format!("edge = \"{from}\""));
            let built = sound(&with(body, [drawn_on(on, &from, "")]));
            built.sketches.last().unwrap().state.clone()
        };
        let ends = |s: &SketchState| [s.points["j1.start"], s.points["j1.end"]];
        let is_line = |s: &SketchState| matches!(s.drawn["j1"][..], [OutlineCurve::Line { .. }]);
        let (side, across) = (r#"{ plane = "xz" }"#, r#"{ plane = "yz" }"#);

        // A whole rim: as wide as the rod, at its height.
        let rod = vec![
            circles("f1", XY, &[[3.0, 0.0, 10.0]]),
            extrude("f2", "f1", "new_body", 20.0),
        ];
        let s = seen(side, rod, "f2:side:c1", "f2:top");
        assert!(is_line(&s), "{s:?}");
        let [a, b] = ends(&s);
        near(apart(a, b), 20.0);
        near(a[1].abs(), 20.0);
        near(a[1], b[1]);

        let solid = |outline: String| {
            vec![
                format!(
                    "\n[[features]]\nid = \"f1\"\nname = \"Base\"\nkind = \"sketch\"\non = {XY}\nentities = [\n{outline}]\n"
                ),
                extrude("f2", "f1", "new_body", 5.0),
            ]
        };
        // A quarter of one, seen along X: from 30 to 120 degrees it goes past its
        // highest place, and from 0 to 90 it ends there.
        for (from, to, want) in [(30.0_f64, 120.0_f64, [5.0, 10.0]), (0.0, 90.0, [0.0, 10.0])] {
            let at = |deg: f64| {
                let (sin, cos) = deg.to_radians().sin_cos();
                [10.0 * cos, 10.0 * sin]
            };
            let slice = points(&[("p1", [0.0, 0.0]), ("p2", at(from)), ("p3", at(to))])
                + &arc("a1", "p1", "p2", "p3")
                + &line("l1", "p1", "p2")
                + &line("l2", "p3", "p1");
            let s = seen(across, solid(slice), "f2:side:a1", "f2:top");
            assert!(is_line(&s), "{s:?}");
            let mut got = ends(&s).map(|p| p[0].abs());
            got.sort_by(f64::total_cmp);
            near(got[0], want[0]);
            near(got[1], want[1]);
        }

        // A spline in its own plane is itself, and a line on its side.
        let wave = || {
            let outline = points(&[
                ("p1", [0.0, 0.0]),
                ("p2", [15.0, 6.0]),
                ("p3", [30.0, 0.0]),
                ("p4", [30.0, 20.0]),
                ("p5", [0.0, 20.0]),
            ]) + r#"{ id = "s1", type = "spline", through = ["p1", "p2", "p3"] },"#
                + "\n"
                + &line("l1", "p3", "p4")
                + &line("l2", "p4", "p5")
                + &line("l3", "p5", "p1");
            solid(outline)
        };
        let s = seen(XY, wave(), "f2:side:s1", "f2:top");
        let [OutlineCurve::Spline { .. }] = &s.drawn["j1"][..] else {
            panic!("{s:?}");
        };
        let [a, b] = ends(&s);
        near(apart(a, b), 30.0);
        near(a[1].abs() + b[1].abs(), 0.0);
        let s = seen(side, wave(), "f2:side:s1", "f2:top");
        assert!(is_line(&s), "{s:?}");
        near(apart(ends(&s)[0], ends(&s)[1]), 30.0);
    });
}
