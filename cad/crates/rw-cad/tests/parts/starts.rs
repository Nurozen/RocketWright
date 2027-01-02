//! What a sketch solves to when it is drawn where a solver finds no way, or where
//! nothing but a line without a length would do; and the sides of an edge that has
//! moved.

use rw_part::worker::{RuleState, SketchState, SketchStatus};

use super::sketch::{P2, arc, circle, line, points, sketch, solve_of};
use super::*;

/// A sketch as it is solved by itself.
fn solved(entities: &str, rules: &str) -> SketchState {
    solve_of(&sketch(entities, rules))
}

/// Constraints `k1`, `k2`, ...
fn rules(all: &[(&str, &str)]) -> String {
    let one = |(n, (kind, of)): (usize, &(&str, &str))| {
        format!(
            "  {{ id = \"k{}\", type = \"{kind}\", of = [{of}] }},\n",
            n + 1
        )
    };
    let all: String = all.iter().enumerate().map(one).collect();
    format!("constraints = [\n{all}]")
}

fn apart(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn bad(s: &SketchState) -> Vec<&str> {
    let bad = (s.rules.iter()).filter(|(_, r)| **r == RuleState::Conflicting);
    bad.map(|(id, _)| id.as_str()).collect()
}

/// Two lines drawn square to each other, a circle with a line through its middle.
fn crossed() -> String {
    points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [40.0, 0.0]),
        ("p3", [60.0, 5.0]),
        ("p4", [60.0, 25.0]),
        ("p5", [20.0, 0.0]),
        ("p6", [90.0, 0.0]),
        ("p7", [99.0, 0.0]),
        ("p8", [90.0, 9.0]),
        ("p9", [110.0, 0.0]),
    ]) + &line("l1", "p1", "p2")
        + &line("l2", "p3", "p4")
        + &circle("c1", "p5", 6.0)
        + &circle("c2", "p5", 2.0)
        + &arc("a1", "p6", "p7", "p8")
        + &line("l3", "p6", "p7")
        + &line("l5", "p7", "p9")
}

/// Every one of these can be met, and is, by lines and circles as long and as wide
/// as they were drawn, or nearly.
#[test]
fn what_can_be_met_is_met_from_wherever_it_is_drawn() {
    let all: [&[(&str, &str)]; 12] = [
        &[("parallel", "\"l1\", \"l2\"")],
        &[("parallel", "\"l1\", \"y_axis\"")],
        &[("collinear", "\"l1\", \"l2\"")],
        &[("collinear", "\"l2\", \"x_axis\"")],
        &[("vertical", "\"l1\"")],
        &[("horizontal", "\"l2\"")],
        &[("vertical", "\"p1\", \"p2\"")],
        &[("tangent", "\"l1\", \"c1\"")],
        &[("tangent", "\"c1\", \"l1\""), ("fix", "\"l1\"")],
        &[("tangent", "\"x_axis\", \"c1\"")],
        &[("tangent", "\"l5\", \"a1\"")],
        &[("perpendicular", "\"l1\", \"x_axis\"")],
    ];
    let mut wrong = Vec::new();
    for of in all {
        let s = solved(&crossed(), &rules(of));
        let long = |a: &str, b: &str| apart(s.points[a], s.points[b]);
        let sizes = [
            (long("p1", "p2"), 40.0),
            (long("p3", "p4"), 20.0),
            (long("p7", "p9"), 11.0),
            (s.radii["c1"], 6.0),
        ];
        let kept = sizes.iter().all(|(now, was)| *now > was * 0.5);
        if s.status != SketchStatus::Under || !kept {
            wrong.push(format!("{of:?}: {:?} {sizes:?} {:?}", s.status, s.message));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A line without a length runs every way and a circle without a radius touches
/// everything, so a solver can meet what says two things. That is no answer.
#[test]
fn rules_that_only_nothing_meets_are_in_a_conflict() {
    let box_ = points(&[
        ("p1", [0.0, 0.0]),
        ("p2", [40.0, 0.0]),
        ("p3", [40.0, 20.0]),
        ("p4", [0.0, 20.0]),
    ]) + &line("l1", "p1", "p2")
        + &line("l2", "p2", "p3")
        + &line("l3", "p3", "p4")
        + &line("l4", "p4", "p1");
    let held = rules(&[
        ("coincident", "\"p1\", \"origin\""),
        ("horizontal", "\"l1\""),
        ("vertical", "\"l2\""),
        ("horizontal", "\"l3\""),
        ("vertical", "\"l4\""),
        ("vertical", "\"l1\""),
    ]) + "\ndimensions = [{ id = \"d1\", type = \"length\", of = [\"l2\"], value = \"20 mm\" }]";
    let s = solved(&box_, &held);
    assert_eq!(s.status, SketchStatus::Conflict, "{s:?}");
    assert_eq!(bad(&s), ["k2", "k6"]);
    let what = s.message.as_deref().unwrap();
    assert!(what.contains("`k2`") && what.contains("`k6`"), "{what}");
    // Nothing that is shown or kept of it has shrunk.
    assert_eq!(s.points["p2"], [40.0, 0.0]);

    let s = solved(
        &crossed(),
        &rules(&[
            ("horizontal", "\"p6\", \"p7\""),
            ("vertical", "\"p6\", \"p7\""),
        ]),
    );
    assert_eq!(
        (s.status, bad(&s)),
        (SketchStatus::Conflict, vec!["k1", "k2"])
    );
    let s = solved(
        &crossed(),
        &rules(&[
            ("parallel", "\"l1\", \"l2\""),
            ("coincident", "\"p2\", \"c1\""),
            ("coincident", "\"p2\", \"p5\""),
        ]),
    );
    assert_eq!(
        (s.status, bad(&s)),
        (SketchStatus::Conflict, vec!["k2", "k3"])
    );
    assert_eq!(s.radii["c1"], 6.0);

    // A size that somebody gave is another matter: nothing is a size too.
    let s = solved(
        &box_,
        &(rules(&[("horizontal", "\"l1\""), ("vertical", "\"l2\"")])
            + "\ndimensions = [{ id = \"d1\", type = \"distance\", along = \"x\", of = [\"p1\", \"p2\"], value = \"0 mm\" }]"),
    );
    assert_eq!(s.status, SketchStatus::Under, "{s:?}");
}

/// People and agents write two or three decimals, and no arc that is written so
/// has its two ends exactly as far from its centre.
#[test]
fn an_arc_is_fixed_where_it_is_drawn_whatever_its_last_decimal() {
    let bow = |x: f64| {
        points(&[("p1", [0.0, 0.0]), ("p2", [10.0, 0.0]), ("p3", [x, x])])
            + &arc("a1", "p1", "p2", "p3")
    };
    let three = [("fix", "\"p1\""), ("fix", "\"p2\""), ("fix", "\"p3\"")];
    for x in [7.1, 7.07, 7.071, 7.0711, 7.071_07, 7.071_068] {
        for of in [&[("fix", "\"a1\"")][..], &three] {
            let s = solved(&bow(x), &rules(of));
            assert_eq!(s.status, SketchStatus::Full, "{x}: {:?}", s.message);
            assert_eq!(s.points["p2"], [10.0, 0.0]);
            let p = s.points["p3"];
            assert!((apart(p, [0.0; 2]) - 10.0).abs() < 1e-9, "{p:?}");
            assert!(
                (p[0] - p[1]).abs() < 1e-9 && apart(p, [x, x]) < 0.06,
                "{p:?}"
            );
        }
    }
    // What does not go with it says so by name.
    let s = solved(
        &(bow(7.071) + &points(&[("p4", [3.0, 0.0])])),
        &(rules(&[
            ("fix", "\"a1\""),
            ("fix", "\"p4\""),
            ("coincident", "\"p4\", \"a1\""),
        ])),
    );
    assert_eq!(s.status, SketchStatus::Conflict, "{s:?}");
    assert_eq!(bad(&s), ["k1", "k2", "k3"]);
}

/// The solver calls its rules `k1`, `k2` as a document does, and means others.
#[test]
fn a_sketch_that_would_turn_over_names_its_own_rules() {
    let things = points(&[
        ("p2", [-17.08, 17.45]),
        ("p3", [-1.01, 0.53]),
        ("p4", [2.56, -18.81]),
        ("p5", [-12.93, 16.57]),
        ("p6", [1.56, 16.2]),
        ("p7", [-6.56277, 3.54866]),
    ]) + &line("l7", "p6", "p2")
        + &line("l9", "p3", "p4")
        + &arc("a12", "p5", "p6", "p7");
    let s = solved(
        &things,
        "constraints = [
  { id = \"k800\", type = \"collinear\", of = [\"l9\", \"y_axis\"] },
  { id = \"k801\", type = \"tangent\", of = [\"l7\", \"a12\"] },
  { id = \"k802\", type = \"horizontal\", of = [\"p4\", \"p2\"] },
]",
    );
    assert_eq!(
        s.message.as_deref(),
        Some("the new values would flip the sketch over (`k801` would change sides)")
    );
    assert_eq!(s.status, SketchStatus::Conflict);
    assert!(bad(&s).contains(&"k801"), "{s:?}");
}

/// A plate with a step that begins at `edge`, and a 4 mm hole 5 mm from the step,
/// drawn on the low side.
fn stepped(edge: f64, hole: &str) -> PartDoc {
    with(
        vec![
            rect("f1", XY, [0.0, 0.0, 100.0, 20.0]),
            extrude("f2", "f1", "new_body", 5.0),
            rect("f3", "{ face = \"f2:top\" }", [edge, 0.0, 100.0, 20.0]),
            extrude("f4", "f3", "add", 10.0),
        ],
        [
            format!(
                "\n[[features]]\nid = \"f5\"\nname = \"Hole\"\nkind = \"sketch\"\non = {XY}\nentities = [\n{}{}{{ id = \"j1\", type = \"projected\", construction = true, from = {{ edge = \"f2:top|f4:side:l4\" }} }},\n]\n{hole}\n",
                points(&[("p1", [25.0, 10.0])]),
                circle("c1", "p1", 2.0),
            ),
            feature(
                "f6",
                "extrude",
                "profiles = { sketch = \"f5\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"",
            ),
        ],
    )
}

/// The side of an edge a point is drawn on is the side of the edge where it was
/// then, and not of where the edge has come to.
#[test]
fn a_point_stays_on_its_side_of_an_edge_that_moves() {
    let rules = [
        "dimensions = [{ id = \"d1\", type = \"distance\", of = [\"p1\", \"j1\"], value = \"5 mm\" }]",
        "constraints = [{ id = \"k1\", type = \"horizontal\", of = [\"p1\", \"j1.start\"] }]\ndimensions = [{ id = \"d1\", type = \"distance\", along = \"x\", of = [\"p1\", \"j1.start\"], value = \"5 mm\" }]",
    ];
    deep(|| {
        for rule in rules {
            let first = sound(&stepped(30.0, rule));
            let at = |b: &Built| b.sketches.last().unwrap().state.points["p1"][0];
            assert!((at(&first) - 25.0).abs() < 1e-7, "{}", at(&first));
            let of = |edge: f64, had: &Built| {
                let mut d = stepped(edge, rule);
                d.feature_mut("f5").unwrap().record = had.records.get("f5").cloned();
                sound(&d)
            };
            let second = of(24.0, &first);
            assert!((at(&second) - 19.0).abs() < 1e-7, "{}", at(&second));
            // And on from there, and back.
            let third = of(12.0, &second);
            assert!((at(&third) - 7.0).abs() < 1e-7, "{}", at(&third));
            assert_eq!(third.records, first.records);
            let back = of(60.0, &third);
            assert!((at(&back) - 55.0).abs() < 1e-7, "{}", at(&back));
        }
    });
}
