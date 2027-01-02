//! Rounds and chamfers that are larger than what they are on: refused, with a
//! size that builds.

use std::f64::consts::PI;

use rw_cad::Code;

use super::*;

/// A wall 60 long, 2 thick and 20 high: `f1`, `f2`. The long edges of its top
/// are at `l1` and `l3`.
fn wall() -> Vec<String> {
    vec![
        rect("f1", XY, [0.0, 0.0, 60.0, 2.0]),
        extrude("f2", "f1", "new_body", 20.0),
    ]
}

/// A blend of the long edges `sides` of the top.
fn blend(id: &str, kind: &str, sides: &[&str], fields: &str) -> String {
    let edges: Vec<String> = (sides.iter())
        .map(|l| format!("{{ edge = \"f2:side:{l}|f2:top\" }}"))
        .collect();
    let edges = edges.join(", ");
    feature(id, kind, &format!("edges = [{edges}]\n{fields}"))
}

fn height(b: &Built) -> f64 {
    b.body_reports().unwrap()[0].max[2]
}

/// The size in `it builds with a radius of 1.9 mm`.
#[track_caller]
fn size(hint: Option<&str>, field: &str) -> f64 {
    let hint = hint.expect("no size is named");
    let size = hint.strip_prefix(&format!("it builds with {field} of "));
    let size = size.and_then(|h| h.split_once(" mm").map(|(size, _)| size));
    size.and_then(|r| r.parse().ok())
        .unwrap_or_else(|| panic!("{hint}"))
}

/// Refused at every one of `sizes`, and the size it names builds.
fn names_one(
    before: &[String],
    of: &dyn Fn(f64) -> String,
    sizes: &[f64],
    field: &str,
    fits: std::ops::RangeInclusive<f64>,
) {
    for &r in sizes {
        let built = make(&with(before.to_vec(), [of(r)]));
        let e = failure(&built, "f9");
        assert!(
            matches!(e.code, Code::Kernel | Code::NotTrusted | Code::Warning),
            "{r}: {e:?}"
        );
        println!("{r}: {} ({:?})", e.message, e.hint);
        let named = size(e.hint.as_deref(), field);
        assert!(fits.contains(&named), "{r}: {named}");
        sound(&with(before.to_vec(), [of(named)]));
    }
}

/// The far edge of the top is rounded already. A round of more than what is left
/// of it took that round, and the top of the wall with it.
#[test]
fn a_round_does_not_eat_the_wall() {
    deep(|| {
        let mut before = wall();
        before.push(blend("f3", "fillet", &["l1"], "radius = \"1 mm\""));
        for overflow in ["keep_edges", "roll_past"] {
            let of = |r: f64| {
                let fields = format!("radius = \"{r} mm\"\noverflow = \"{overflow}\"");
                blend("f9", "fillet", &["l3"], &fields)
            };
            // Both rounds meet at the top, where there is nothing left of it.
            let b = sound(&with(before.clone(), [of(1.0)]));
            near(height(&b), 20.0);
            near(volume(&b), 2400.0 - 2.0 * (1.0 - PI / 4.0) * 60.0);
            names_one(
                &before,
                &of,
                &[1.5, 3.0, 6.0, 9.0, 12.0],
                "a radius",
                0.95..=1.0,
            );
        }
    });
}

#[track_caller]
fn near(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-3, "{got} is not {want}");
}

/// With nothing in its way a round may be as large as what it is on, and with
/// `roll_past` larger.
#[test]
fn a_round_that_has_the_room_is_made() {
    deep(|| {
        let of = |r: f64, overflow: &str| {
            let fields = format!("radius = \"{r} mm\"\noverflow = \"{overflow}\"");
            sound(&with(wall(), [blend("f9", "fillet", &["l3"], &fields)]))
        };
        let all = of(2.0, "keep_edges");
        near(volume(&all), 2400.0 - (1.0 - PI / 4.0) * 4.0 * 60.0);
        near(height(&all), 20.0);
        // Past the other edge of the top: what is left ends where the round is
        // over it.
        let past = of(3.0, "roll_past");
        near(height(&past), 17.0 + 8f64.sqrt());
        // A rod with a ball for its end, and one with a tip.
        let end = |kind: &str, field: &str| {
            let rod = vec![
                circles("f1", XY, &[[0.0, 0.0, 10.0]]),
                extrude("f2", "f1", "new_body", 20.0),
            ];
            let fields =
                format!("edges = [{{ edge = \"f2:side:c1|f2:top\" }}]\n{field} = \"10 mm\"");
            volume(&sound(&with(rod, [feature("f9", kind, &fields)])))
        };
        near(end("fillet", "radius"), PI * (1000.0 + 2000.0 / 3.0));
        near(end("chamfer", "distance"), PI * (1000.0 + 1000.0 / 3.0));
    });
}

/// Two rounds that run into each other are the kernel's to refuse, and it names
/// no size.
#[test]
fn rounds_that_meet_get_a_size() {
    deep(|| {
        let of = |r: f64| {
            let fields = format!("radius = \"{r} mm\"");
            blend("f9", "fillet", &["l1", "l3"], &fields)
        };
        names_one(&wall(), &of, &[2.5], "a radius", 0.9..=1.0);
        let of = |r: f64| blend("f9", "chamfer", &["l3"], &format!("distance = \"{r} mm\""));
        names_one(&wall(), &of, &[3.0, 25.0], "a distance", 1.8..=2.0);
        let of = |r: f64| {
            let fields = format!(
                "size = \"two_distances\"\ndistance = \"{r} mm\"\nsecond_distance = \"{} mm\"",
                2.0 * r
            );
            blend("f9", "chamfer", &["l1", "l3"], &fields)
        };
        let built = make(&with(wall(), [of(3.0)]));
        let hint = failure(&built, "f9").hint.clone().unwrap();
        println!("{hint}");
        let sizes = hint.strip_prefix("it builds when they are ").unwrap();
        let (a, b) = sizes.split_once(" mm and ").unwrap();
        let (a, b): (f64, f64) = (
            a.parse().unwrap(),
            b.trim_end_matches(" mm").parse().unwrap(),
        );
        assert!(a > 0.4 && a <= 2.0 && (b - 2.0 * a).abs() < 0.11, "{a} {b}");
    });
}

/// A plate with one corner rounded to 2 mm, 45 degrees of it: the edge at
/// `(40, 0)` has the straight side `l1` one way and the short round `a1` the
/// other.
fn rounded_corner() -> Vec<String> {
    let (s, x) = (2f64.sqrt(), 38.585_786_437_626_9);
    let (x1, y1) = (x + 2.0, s);
    let sketch = format!(
        r#"
[[features]]
id = "f1"
name = "Plate"
kind = "sketch"
on = {XY}
entities = [
  {{ id = "p1", type = "point", at = [0, 0] }},
  {{ id = "p2", type = "point", at = [40, 0] }},
  {{ id = "p3", type = "point", at = [{x1:?}, {y1:?}] }},
  {{ id = "p4", type = "point", at = [{x1:?}, 30] }},
  {{ id = "p5", type = "point", at = [0, 30] }},
  {{ id = "p6", type = "point", at = [{x:?}, {y1:?}] }},
  {{ id = "l1", type = "line", start = "p1", end = "p2" }},
  {{ id = "a1", type = "arc", center = "p6", start = "p2", end = "p3" }},
  {{ id = "l2", type = "line", start = "p3", end = "p4" }},
  {{ id = "l3", type = "line", start = "p4", end = "p5" }},
  {{ id = "l4", type = "line", start = "p5", end = "p1" }},
]
"#
    );
    vec![sketch, extrude("f2", "f1", "new_body", 10.0)]
}

/// A chamfer that is longer than the round beside it went on past the end of
/// the round: 4 mm came out as 11.2.
#[test]
fn a_chamfer_is_as_long_as_was_asked() {
    deep(|| {
        for overflow in ["keep_edges", "roll_past"] {
            let of = |d: f64| {
                feature(
                    "f9",
                    "chamfer",
                    &format!(
                        "edges = [{{ edge = \"f2:side:a1|f2:side:l1\" }}]\ndistance = \"{d} mm\"\noverflow = \"{overflow}\""
                    ),
                )
            };
            // From the edge straight to where it ends on the round.
            let b = sound(&with(rounded_corner(), [of(1.0)]));
            let far = (b.named().unwrap().iter())
                .filter(|n| n.kind == RefKind::Vertex && n.name.contains("f9"))
                .filter_map(|n| n.at)
                .map(|p| (p[0] - 40.0).hypot(p[1]))
                .collect::<Vec<_>>();
            assert_eq!(far.len(), 4, "{:?}", b.named().unwrap());
            far.iter().for_each(|d| near(*d, 1.0));
            names_one(
                &rounded_corner(),
                &of,
                &[3.0, 4.0, 5.0],
                "a distance",
                1.4..=1.8,
            );
        }
    });
}

/// The two sizes of a round that changes along its edge are told apart.
#[test]
fn a_variable_fillet_says_which_end_is_too_large() {
    deep(|| {
        let corner = |before: &[String], at: [f64; 3]| {
            let b = sound(&doc(before));
            let named = b.named().unwrap();
            let hit = named.iter().find(|n| {
                let away = |p: [f64; 3]| (0..3).map(|i| (p[i] - at[i]).abs()).sum::<f64>();
                n.kind == RefKind::Vertex && n.at.is_some_and(|p| away(p) < 1e-6)
            });
            hit.unwrap().name.clone()
        };
        let of = |before: &[String], from: [f64; 3], r: [f64; 2], sides: &[&str]| {
            let start = corner(before, from);
            let fields = format!(
                "radius = \"{} mm\"\nend_radius = \"{} mm\"\nstart = {{ vertex = \"{start}\" }}",
                r[0], r[1]
            );
            let f = blend("f9", "variable_fillet", sides, &fields);
            with(before.to_vec(), [f])
        };
        let why = |d: &PartDoc| {
            let built = make(d);
            let e = failure(&built, "f9");
            println!("{} ({:?})", e.message, e.hint);
            e.clone()
        };
        let mut rounded = wall();
        rounded.push(blend("f3", "fillet", &["l1"], "radius = \"1 mm\""));
        for before in [wall(), rounded] {
            let (left, right) = ([0.0, 2.0, 20.0], [60.0, 2.0, 20.0]);
            let e = why(&of(&before, left, [0.5, 9.0], &["l3"]));
            let at = "the end radius of 9 mm, at (60, 2, 20), is too large";
            assert!(e.message.starts_with(at), "{}", e.message);
            let fits = size(e.hint.as_deref(), "an end_radius");
            let b = sound(&of(&before, left, [0.5, fits], &["l3"]));
            near(height(&b), 20.0);
            let e = why(&of(&before, right, [9.0, 0.5], &["l3"]));
            let at = "the radius of 9 mm, at (60, 2, 20), is too large";
            assert!(e.message.starts_with(at), "{}", e.message);
            assert!((size(e.hint.as_deref(), "a radius") - fits).abs() < 1e-9);
            let e = why(&of(&before, left, [8.0, 9.0], &["l3"]));
            assert!(e.message.contains("are both too large"), "{}", e.message);
            let hint = e.hint.unwrap();
            assert!(hint.starts_with("it builds when they are "), "{hint}");
        }
        // Past the far edge of a side 10 mm high, which is allowed only if asked.
        let past = |d: &PartDoc| {
            let mut d = d.clone();
            let f = d.features.last_mut().unwrap();
            (f.fields).insert("overflow", FieldValue::Choice("roll_past"));
            d
        };
        let d = of(&block(), [0.0, 0.0, 10.0], [6.0, 15.0], &["l1"]);
        let e = why(&d);
        assert_eq!(size(e.hint.as_deref(), "an end_radius"), 10.0);
        let hint = e.hint.unwrap();
        let other = ", or with `overflow` set to `roll_past`";
        assert!(hint.ends_with(other), "{hint}");
        sound(&past(&d));
        // From both sides of a top 40 mm wide.
        let d = of(&block(), [0.0, 0.0, 10.0], [6.0, 25.0], &["l1", "l3"]);
        let e = why(&past(&d));
        let each = "each edge alone takes it, but the rounds run into each other";
        assert!(e.message.contains(each), "{}", e.message);
        assert_eq!(size(e.hint.as_deref(), "an end_radius"), 20.0);
        // A start that is no end of the edge.
        let sketch = format!(
            r#"
[[features]]
id = "f1"
name = "Roof"
kind = "sketch"
on = {XY}
entities = [
  {{ id = "p1", type = "point", at = [0, 0] }},
  {{ id = "p2", type = "point", at = [60, 0] }},
  {{ id = "p3", type = "point", at = [30, 40] }},
  {{ id = "l1", type = "line", start = "p1", end = "p2" }},
  {{ id = "l2", type = "line", start = "p2", end = "p3" }},
  {{ id = "l3", type = "line", start = "p3", end = "p1" }},
]
"#
        );
        let roof = vec![sketch, extrude("f2", "f1", "new_body", 10.0)];
        let e = why(&of(&roof, [30.0, 40.0, 10.0], [1.0, 2.0], &["l1"]));
        assert_eq!(e.code, Code::Input);
        assert!(
            e.message.contains("as near to one end of the edge"),
            "{}",
            e.message
        );
    });
}

/// On a sharp edge a round takes more than the square of its radius for each mm.
#[test]
fn a_sharp_rim_is_rounded() {
    deep(|| {
        // A cone, and a flange with a bevelled rim: the half of a section about Z.
        let turned = |outline: &[[f64; 2]], rim: &str, r: f64| {
            let n = outline.len();
            let mut drawn = String::from(
                "\n[[features]]\nid = \"f1\"\nname = \"Half\"\nkind = \"sketch\"\non = { plane = \"xz\" }\nentities = [\n",
            );
            for (i, [x, z]) in outline.iter().enumerate() {
                drawn += &format!(
                    "  {{ id = \"p{}\", type = \"point\", at = [{x:?}, {z:?}] }},\n  {{ id = \"l{}\", type = \"line\", start = \"p{}\", end = \"p{}\" }},\n",
                    i + 1,
                    i + 1,
                    i + 1,
                    (i + 1) % n + 1
                );
            }
            drawn += "]\n";
            let solid = feature(
                "f2",
                "revolve",
                "profiles = { sketch = \"f1\", pick = \"material\" }\naxis = { axis = \"z\" }",
            );
            let round = feature(
                "f3",
                "fillet",
                &format!("edges = [{{ edge = \"{rim}\" }}]\nradius = \"{r} mm\""),
            );
            let whole = volume(&sound(&doc(&[drawn.clone(), solid.clone()])));
            whole - volume(&sound(&doc(&[drawn, solid, round])))
        };
        // What it takes: its section, turned about the axis at its own middle.
        let want = |rim: f64, angle: f64, r: f64| {
            let half = angle / 2.0;
            let kite = r * r / half.tan();
            let pie = r * r * (std::f64::consts::PI - angle) / 2.0;
            // How far the middles of both are from the edge, along the bisector.
            let far = r / half.sin();
            let corners = (r / half.tan()) * half.cos();
            let kite_at = (far + corners) / 3.0;
            let open = (std::f64::consts::PI - angle) / 2.0;
            let pie_at = far - 2.0 * r * open.sin() / (3.0 * open);
            let at = (kite * kite_at - pie * pie_at) / (kite - pie);
            2.0 * PI * (rim - at * half.cos()) * (kite - pie)
        };
        for r in [0.3, 1.0] {
            for h in [12.0, 20.0, 5.0] {
                let cone = [[0.0, 0.0], [20.0, 0.0], [0.0, h]];
                let took = turned(&cone, "f2:side:l1|f2:side:l2", r);
                near(took, want(20.0, (h / 20.0).atan(), r));
            }
            let flange = [[0.0, 0.0], [30.0, 0.0], [12.0, 10.0], [0.0, 10.0]];
            let took = turned(&flange, "f2:side:l1|f2:side:l2", r);
            near(took, want(30.0, (10.0f64 / 18.0).atan(), r));
        }
    });
}

/// A plate 200 by 200 by 20 with `n` by `n` round holes through it.
fn perforated(n: u32) -> Vec<String> {
    let at = |i: u32| 200.0 * (f64::from(i) + 0.5) / f64::from(n);
    let holes: Vec<[f64; 3]> = (0..n * n).map(|i| [at(i % n), at(i / n), 2.0]).collect();
    vec![
        rect("f1", XY, [0.0, 0.0, 200.0, 200.0]),
        extrude("f2", "f1", "new_body", 20.0),
        circles("f3", XY, &holes),
        feature(
            "f4",
            "extrude",
            "profiles = { sketch = \"f3\", pick = \"every_region\" }\noperation = \"remove\"\nextent = \"through_all\"",
        ),
    ]
}

/// What is said of a round that is too large is the same on a slow machine, and
/// where the search for a size has to stop it says so and still knows the other
/// way out.
#[test]
fn the_hint_of_a_round_does_not_hang_on_the_machine() {
    deep(|| {
        // Every look at the clock finds it `slow` ms later.
        let hint = |d: &PartDoc, slow: f64| {
            let now = std::cell::Cell::new(0.0);
            let clock = || {
                now.set(now.get() + slow);
                now.get()
            };
            let b = build(d, &values::resolve(d, &[]).unwrap(), &clock);
            failure(&b, "f9").hint.clone().unwrap()
        };
        let too_large = blend("f9", "fillet", &["l1"], "radius = \"40 mm\"");
        let past = "or with `overflow` set to `roll_past`";
        let d = with(perforated(3), [too_large.clone()]);
        let quick = hint(&d, 0.0);
        println!("{quick}");
        assert!(quick.starts_with("it builds with a radius of ") && quick.ends_with(past));
        assert_eq!(hint(&d, 600.0), quick);
        let cut = hint(&d, 4000.0);
        println!("{cut}");
        assert!(
            cut.contains("`roll_past`") && cut.contains("cut short"),
            "{cut}"
        );

        // Many faces make each try dear, whatever the clock says.
        let d = with(perforated(15), [too_large]);
        let many = hint(&d, 0.0);
        println!("{many}");
        assert!(many.starts_with("it builds with a radius of 20 mm, or with"));
        assert!(many.contains("cut short"), "{many}");
    });
}

/// A part with one size that is too large in many places comes back, with every
/// one of them named, before it has cost much more than the part.
#[test]
fn the_search_for_sizes_is_one_for_the_whole_part() {
    deep(|| {
        let mut all = perforated(2);
        let edges = ["l1", "l3"];
        for i in 0..24 {
            let side = [edges[i % 2]];
            let id = format!("f{}", 9 + i);
            all.push(blend(&id, "fillet", &side, "radius = \"40 mm\""));
        }
        let d = doc(&all);
        // A second for every look at it.
        let now = std::cell::Cell::new(0.0);
        let clock = || {
            now.set(now.get() + 1000.0);
            now.get()
        };
        let b = build(&d, &values::resolve(&d, &[]).unwrap(), &clock);
        println!("{} s", now.get() / 1e3);
        // Six looks for each feature, and a search of 20 s: on its own each of them
        // takes ten.
        assert!(now.get() < 180e3, "{}", now.get());
        for i in 0..24 {
            let e = failure(&b, &format!("f{}", 9 + i));
            let hint = e.hint.as_deref().unwrap();
            assert!(
                hint.contains("it builds with") || hint.contains("cut short"),
                "{hint}"
            );
        }
    });
}
