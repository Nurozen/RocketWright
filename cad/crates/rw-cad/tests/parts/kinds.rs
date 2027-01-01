//! Each feature kind against a volume or position worked out by hand.

use std::f64::consts::PI;

use rw_cad::sketch::Freedom;

use super::*;

/// Volume added to or taken from the block by one feature on it.
fn change(more: impl IntoIterator<Item = String>) -> f64 {
    volume(&sound(&with(block(), more))) - BLOCK
}

#[test]
fn extrude_every_extent_and_operation() {
    deep(|| {
        close(volume(&sound(&doc(&block()))), BLOCK);
        let on = |fields: &str| {
            let sketch = rect("f3", "{ plane = \"xy\" }", [10.0, 10.0, 20.0, 30.0]);
            let all = "profiles = { sketch = \"f3\", pick = \"every_region\" }";
            change([
                sketch,
                feature("f4", "extrude", &format!("{all}\n{fields}")),
            ])
        };
        // Area 200 throughout; the block is z 0 to 10.
        close(
            on("operation = \"add\"\ndistance = \"25 mm\""),
            200.0 * 15.0,
        );
        close(
            on("operation = \"add\"\nextent = \"symmetric\"\ndistance = \"25 mm\""),
            200.0 * 15.0,
        );
        close(
            on("operation = \"add\"\ndistance = \"4 mm\"\nflip = true"),
            200.0 * 4.0,
        );
        close(
            on("operation = \"add\"\ndistance = \"4 mm\"\nstart_offset = \"8 mm\""),
            200.0 * 2.0,
        );
        close(
            on("operation = \"remove\"\ndistance = \"4 mm\""),
            -200.0 * 4.0,
        );
        close(
            on("operation = \"remove\"\ndistance = \"4 mm\"\nstart_offset = \"3 mm\""),
            -200.0 * 4.0,
        );
        close(
            on("operation = \"remove\"\nextent = \"through_all\""),
            -200.0 * 10.0,
        );
        close(
            on("operation = \"remove\"\nextent = \"through_all\"\nboth_sides = true"),
            -200.0 * 10.0,
        );
        close(
            on("operation = \"remove\"\nextent = \"through_all\"\nstart_offset = \"4 mm\""),
            -200.0 * 6.0,
        );
        close(
            on("operation = \"intersect\"\ndistance = \"4 mm\""),
            200.0 * 4.0 - BLOCK,
        );
        close(
            on("operation = \"new_body\"\ndistance = \"4 mm\"\nstart_offset = \"20 mm\""),
            800.0,
        );
        // Up to a plane at z = 14, stopping 1 short of it.
        let up = change([
            rect("f3", XY, [10.0, 10.0, 20.0, 30.0]),
            feature(
                "f5",
                "plane",
                "base = { plane = \"xy\" }\noffset = \"14 mm\"",
            ),
            feature(
                "f4",
                "extrude",
                "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"add\"\nextent = \"up_to_face\"\nto = { plane = \"f5\" }\nto_offset = \"-1 mm\"",
            ),
        ]);
        close(up, 200.0 * 3.0);
    });
}

#[test]
fn a_cavity_is_made_and_mentioned() {
    deep(|| {
        let cut = |id: &str, sketch: &str, from: f64| {
            feature(
                id,
                "extrude",
                &format!(
                    "profiles = {{ sketch = \"{sketch}\", pick = \"material\" }}\noperation = \"remove\"\ndistance = \"4 mm\"\nstart_offset = \"{from} mm\""
                ),
            )
        };
        let inside = [
            rect("f3", XY, [10.0, 10.0, 20.0, 30.0]),
            cut("f4", "f3", 3.0),
        ];
        let b = sound(&with(block(), inside.clone()));
        close(volume(&b), BLOCK - 800.0);
        let [w] = b.warnings.as_slice() else {
            panic!("{:?}", b.warnings);
        };
        assert_eq!(w.feature.as_deref(), Some("f4"));
        assert!(w.message.contains("closed cavity inside `f2`"), "{w:?}");
        // Opened by a later cut, it is no longer one.
        let more = [
            rect("f5", XY, [12.0, 12.0, 14.0, 14.0]),
            cut("f6", "f5", 0.0),
        ];
        let b = sound(&with(block(), inside.into_iter().chain(more)));
        assert!(b.warnings.is_empty(), "{:?}", b.warnings);
    });
}

#[test]
fn regions_of_a_sketch() {
    deep(|| {
        let rings = [[0.0, 0.0, 10.0], [0.0, 0.0, 6.0]];
        let of = |pick: &str| {
            volume(&sound(&doc(&[
                circles("f1", XY, &rings),
                feature(
                    "f2",
                    "extrude",
                    &format!("profiles = {{ sketch = \"f1\", {pick} }}\ndistance = \"5 mm\""),
                ),
            ])))
        };
        close(of("pick = \"material\""), PI * 64.0 * 5.0);
        close(
            of("pick = \"regions\", regions = [{ outer = [\"c2\"] }]"),
            PI * 36.0 * 5.0,
        );
        close(
            of("pick = \"regions\", regions = [{ outer = [\"c1\"], holes = [[\"c2\"]] }]"),
            PI * 64.0 * 5.0,
        );
    });
}

#[test]
fn revolve_full_partial_and_symmetric() {
    deep(|| {
        // A ring of section 10 x 5 about the part's X axis, 10 to 20 out.
        let make = |fields: &str| {
            sound(&doc(&[
                rect("f1", XY, [0.0, 10.0, 5.0, 20.0]),
                feature(
                    "f2",
                    "revolve",
                    &format!(
                        "profiles = {{ sketch = \"f1\", pick = \"material\" }}\naxis = {{ axis = \"x\" }}\n{fields}"
                    ),
                ),
            ]))
        };
        let ring = PI * 300.0 * 5.0;
        close(volume(&make("")), ring);
        let quarter = make("extent = \"partial\"\nangle = \"90 deg\"");
        close(volume(&quarter), ring / 4.0);
        // Forward about +X takes +Y towards +Z.
        let b = &quarter.body_reports().unwrap()[0];
        assert!(b.min[2] > -1e-6 && (b.max[2] - 20.0).abs() < 1e-6, "{b:?}");
        let back = make("extent = \"partial\"\nangle = \"90 deg\"\nflip = true");
        let b = &back.body_reports().unwrap()[0];
        assert!(b.max[2] < 1e-6 && (b.min[2] + 20.0).abs() < 1e-6, "{b:?}");
        // The other side of the axis goes the other way.
        let below = sound(&doc(&[
            rect("f1", XY, [0.0, -20.0, 5.0, -10.0]),
            feature(
                "f2",
                "revolve",
                "profiles = { sketch = \"f1\", pick = \"material\" }\naxis = { axis = \"x\" }\nextent = \"partial\"\nangle = \"90 deg\"",
            ),
        ]));
        let b = &below.body_reports().unwrap()[0];
        assert!(b.max[2] < 1e-6 && b.max[1] < 1e-6, "{b:?}");
        let both = make("extent = \"symmetric\"\nangle = \"90 deg\"");
        close(volume(&both), ring / 4.0);
        let b = &both.body_reports().unwrap()[0];
        assert!(
            (b.max[2] + b.min[2]).abs() < 1e-6 && b.min[1] > 0.0,
            "{b:?}"
        );
    });
}

#[test]
fn hole_every_mouth_and_extent() {
    deep(|| {
        let top = feature(
            "f3",
            "plane",
            "base = { plane = \"xy\" }\noffset = \"10 mm\"",
        );
        let at = circles(
            "f4",
            "{ plane = \"f3\" }",
            &[[15.0, 20.0, 0.0], [45.0, 20.0, 0.0]],
        );
        let hole = |fields: &str| {
            let points = "points = [{ sketch_point = \"f4/p1\" }, { sketch_point = \"f4/p2\" }]";
            let one = feature(
                "f5",
                "hole",
                &format!("{points}\ndiameter = \"5 mm\"\n{fields}"),
            );
            change([top.clone(), at.clone(), one]) / -2.0
        };
        let bore = PI * 6.25;
        close(hole(""), bore * 10.0);
        close(hole("extent = \"blind\"\ndepth = \"4 mm\""), bore * 4.0);
        // A 90 degree tip is a cone as deep as the radius.
        close(
            hole("extent = \"blind\"\ndepth = \"4 mm\"\ntip_angle = \"90 deg\""),
            bore * 4.0 + bore * 2.5 / 3.0,
        );
        close(
            hole("mouth = \"counterbore\"\nrecess_diameter = \"9 mm\"\nrecess_depth = \"3 mm\""),
            PI * 20.25 * 3.0 + bore * 7.0,
        );
        // From 9 wide to 5 wide at 90 degrees is 2 deep.
        let cone = PI * 2.0 / 3.0 * (4.5 * 4.5 + 4.5 * 2.5 + 2.5 * 2.5);
        close(
            hole("mouth = \"countersink\"\nsink_diameter = \"9 mm\"\nsink_angle = \"90 deg\""),
            cone + bore * 8.0,
        );
        close(
            hole("extent = \"up_to_face\"\nto = { plane = \"xy\" }"),
            bore * 10.0,
        );
        // Placed by a point and a direction instead: from the middle of the
        // end face along X.
        let along = change([
            feature("f3", "point", "y = \"20 mm\"\nz = \"5 mm\""),
            feature(
                "f4",
                "hole",
                "place = \"position\"\nat = { point = \"f3\" }\nalong = { axis = \"x\" }\ndiameter = \"5 mm\"\nextent = \"blind\"\ndepth = \"12 mm\"",
            ),
        ]);
        close(along, -bore * 12.0);
    });
}

/// Its depth is counted from where the drill goes in, whatever the sketch lies
/// on, and the face named is where it ends.
#[test]
fn a_hole_up_to_a_face_ends_on_that_face() {
    deep(|| {
        let level = |id: &str, z: f64| {
            let on = format!("base = {{ plane = \"xy\" }}\noffset = \"{z} mm\"");
            feature(id, "plane", &on)
        };
        let bore = PI * 6.25;
        // The block is z 0 to 10.
        let from = |start: f64, more: &str| {
            let fields = format!(
                "points = [{{ sketch_point = \"f5/p1\" }}]\ndiameter = \"5 mm\"\nextent = \"up_to_face\"\nto = {{ plane = \"f4\" }}\n{more}"
            );
            change([
                level("f3", start),
                level("f4", 4.0),
                circles("f5", "{ plane = \"f3\" }", &[[15.0, 20.0, 0.0]]),
                feature("f6", "hole", &fields),
            ])
        };
        for start in [10.0, 15.0, 30.0, 7.0] {
            close(from(start, ""), -bore * 6.0);
            // The recess is counted from the surface.
            let recess =
                "mouth = \"counterbore\"\nrecess_diameter = \"9 mm\"\nrecess_depth = \"2 mm\"";
            close(from(start, recess), -bore * 4.0 - PI * 20.25 * 2.0);
        }
        let stepped = |more: Vec<String>| {
            let mut all = vec![
                rect("f3", XY, [30.0, 0.0, 60.0, 40.0]),
                extrude("f4", "f3", "add", 20.0),
                level("f5", 30.0),
                level("f6", 4.0),
            ];
            all.extend(more);
            change(all) - 12_000.0
        };
        // Two points over two steps end at one height.
        let deep = bore * (6.0 + 16.0);
        let over = stepped(vec![
            circles(
                "f7",
                "{ plane = \"f5\" }",
                &[[15.0, 20.0, 0.0], [45.0, 20.0, 0.0]],
            ),
            feature(
                "f8",
                "hole",
                "points = [{ sketch_point = \"f7/p1\" }, { sketch_point = \"f7/p2\" }]\ndiameter = \"5 mm\"\nextent = \"up_to_face\"\nto = { plane = \"f6\" }",
            ),
        ]);
        close(over, -deep);
        // So do a hole at a position and its copy.
        let copied = stepped(vec![
            feature("f7", "point", "x = \"15 mm\"\ny = \"20 mm\"\nz = \"25 mm\""),
            feature(
                "f8",
                "hole",
                "place = \"position\"\nat = { point = \"f7\" }\nalong = { axis = \"z\" }\nflip = true\ndiameter = \"5 mm\"\nextent = \"up_to_face\"\nto = { plane = \"f6\" }",
            ),
            feature(
                "f9",
                "linear_pattern",
                "features = [{ feature = \"f8\" }]\ndirection = { axis = \"x\" }\ncount = 2\nspacing = \"30 mm\"",
            ),
        ]);
        close(copied, -deep);
    });
}

/// Half of a nose about X: 27 wide at x = 0, its tip at x = 150. `curve` is its
/// outside, from `p2` to `p3`.
fn nose(curve: &str) -> String {
    format!(
        r#"
[[features]]
id = "f1"
name = "Nose"
kind = "sketch"
on = {{ plane = "xy" }}
entities = [
  {{ id = "p1", type = "point", at = [0, 0] }},
  {{ id = "p2", type = "point", at = [0, 27] }},
  {{ id = "p3", type = "point", at = [150, 0] }},
  {{ id = "l1", type = "line", start = "p1", end = "p2" }},
  {{ id = "l2", type = "line", start = "p3", end = "p1" }},
{curve}
]
"#
    )
}

/// An arc of a large radius has its middle far on the other side of the axis,
/// and a guide point can be there too. Neither says where the region is.
#[test]
fn part_of_a_turn_begins_at_the_sketch_whatever_the_outline() {
    deep(|| {
        let radius = (27.0f64 * 27.0 + 150.0 * 150.0) / 54.0;
        let curves = [
            "  { id = \"l3\", type = \"line\", start = \"p2\", end = \"p3\" },".to_owned(),
            format!(
                "  {{ id = \"p4\", type = \"point\", at = [0, {:?}] }},\n  {{ id = \"a3\", type = \"arc\", center = \"p4\", start = \"p3\", end = \"p2\" }},",
                27.0 - radius
            ),
            "  { id = \"p4\", type = \"point\", at = [80, 18] },\n  { id = \"p5\", type = \"point\", at = [20, -300] },\n  { id = \"b3\", type = \"spline\", through = [\"p2\", \"p4\", \"p3\"] },".to_owned(),
        ];
        for curve in &curves {
            let turned = |fields: &str| {
                let all = format!(
                    "profiles = {{ sketch = \"f1\", pick = \"material\" }}\naxis = {{ axis = \"x\" }}\nangle = \"60 deg\"\n{fields}"
                );
                let b = sound(&doc(&[nose(curve), feature("f2", "revolve", &all)]));
                b.body_reports().unwrap()[0].clone()
            };
            // Its base is a sixth of a disc, from +Y towards +Z.
            let b = turned("extent = \"partial\"");
            assert!(
                b.min[2].abs() < 1e-6 && (b.max[1] - 27.0).abs() < 1e-6,
                "{curve}: {b:?}"
            );
            let b = turned("extent = \"partial\"\nflip = true");
            assert!(
                b.max[2].abs() < 1e-6 && (b.max[1] - 27.0).abs() < 1e-6,
                "{curve}: {b:?}"
            );
            let b = turned("extent = \"symmetric\"");
            assert!(
                (b.max[2] - 13.5).abs() < 1e-6 && (b.min[2] + 13.5).abs() < 1e-6,
                "{curve}: {b:?}"
            );
        }
    });
}

#[test]
fn fillet_and_chamfer() {
    deep(|| {
        let base = sound(&doc(&block()));
        let edge = edge(&base, "f2:side:l1", "f2:side:l2");
        // The upright edge is 10 long.
        let one = |kind: &str, fields: &str| {
            let on = format!("edges = [{{ edge = \"{edge}\" }}]\n{fields}");
            change([feature("f3", kind, &on)])
        };
        close(
            one("fillet", "radius = \"3 mm\""),
            -(1.0 - PI / 4.0) * 9.0 * 10.0,
        );
        close(one("chamfer", "distance = \"3 mm\""), -4.5 * 10.0);
        let two = "size = \"two_distances\"\ndistance = \"3 mm\"\nsecond_distance = \"5 mm\"";
        close(one("chamfer", two), -7.5 * 10.0);
        let angle = "size = \"distance_angle\"\ndistance = \"3 mm\"\nangle = \"30 deg\"";
        let other = 3.0 * 30f64.to_radians().tan();
        close(one("chamfer", angle), -1.5 * other * 10.0);
        // The first distance goes along the face named first: l1 at y = 0.
        for (flip, x) in [("false", 57.0), ("true", 55.0)] {
            let on = format!("edges = [{{ edge = \"{edge}\" }}]\n{two}\nflip = {flip}");
            let b = sound(&with(block(), [feature("f3", "chamfer", &on)]));
            let front = b.measure(&face_ref("f2:side:l1"), None).unwrap();
            close(front.area.unwrap(), x * 10.0);
        }
        // A face stands for its edges: all four around the top.
        let top = base
            .names()
            .faces
            .iter()
            .find(|f| f.label.ends_with("+Z"))
            .unwrap()
            .name
            .clone();
        let on = format!("edges = [{{ face = \"{top}\" }}]\ndistance = \"1 mm\"");
        // Two long and two short prisms, less a third of a cube counted twice
        // at each mitred corner.
        let want = 0.5 * 200.0 - 4.0 / 3.0 * 0.5;
        let got = -change([feature("f3", "chamfer", &on)]);
        assert!((got - want).abs() < 0.7, "{got} {want}");
    });
}

/// From a sketch in the middle of the part a hole through all goes one way, and
/// with `both_sides` all the way, whichever way it is said to go.
#[test]
fn a_hole_from_the_middle_goes_through_both_sides() {
    deep(|| {
        let plane = |at: &str| {
            let fields = format!("base = {{ plane = \"xy\" }}\noffset = \"{at} mm\"");
            feature("f3", "plane", &fields)
        };
        let points = circles(
            "f4",
            "{ plane = \"f3\" }",
            &[[15.0, 20.0, 0.0], [45.0, 20.0, 0.0]],
        );
        let hole = |at: &str, fields: &str| {
            let on = "points = [{ sketch_point = \"f4/p1\" }, { sketch_point = \"f4/p2\" }]";
            let fields = format!("{on}\ndiameter = \"5 mm\"\n{fields}");
            change([plane(at), points.clone(), feature("f5", "hole", &fields)]) / -2.0
        };
        let bore = PI * 6.25;
        close(hole("4", "both_sides = true"), bore * 10.0);
        close(hole("4", "both_sides = true\nflip = true"), bore * 10.0);
        // From a face it is the hole it was.
        close(hole("10", "both_sides = true"), bore * 10.0);
        // From a point in the middle, along the block.
        let along = change([
            feature("f3", "point", "x = \"25 mm\"\ny = \"20 mm\"\nz = \"5 mm\""),
            feature(
                "f4",
                "hole",
                "place = \"position\"\nat = { point = \"f3\" }\nalong = { axis = \"x\" }\ndiameter = \"5 mm\"\nboth_sides = true",
            ),
        ]);
        close(along, -bore * 60.0);
        // A start in the air between walls goes one way only without it. Out of
        // the bore of a tube: both walls, each as one way takes it.
        let tube = |fields: &str| {
            let on = "points = [{ sketch_point = \"f3/p1\" }]\ndiameter = \"5 mm\"";
            volume(&sound(&doc(&[
                circles("f1", XY, &[[0.0, 0.0, 15.0], [0.0, 0.0, 13.0]]),
                extrude("f2", "f1", "new_body", 40.0),
                circles("f3", "{ plane = \"xz\" }", &[[0.0, 20.0, 0.0]]),
                feature("f4", "hole", &format!("{on}\n{fields}")),
            ])))
        };
        let whole = PI * (225.0 - 169.0) * 40.0;
        let one = whole - tube("");
        assert!((35.0..45.0).contains(&one), "{one}");
        close(whole - tube("both_sides = true"), 2.0 * one);
    });
}

/// A 5 mm hole through the block at (10, 10).
fn drilled() -> Vec<String> {
    let mut all = block();
    all.push(circles("f3", XY, &[[10.0, 10.0, 2.5]]));
    all.push(feature(
        "f4",
        "extrude",
        "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"",
    ));
    all
}

#[test]
fn patterns_and_mirror_of_features() {
    deep(|| {
        let hole = PI * 62.5;
        let holes = |more: String| (BLOCK - volume(&sound(&with(drilled(), [more])))) / hole;
        let of = "features = [{ feature = \"f4\" }]";
        let row = |rest: &str| {
            holes(feature(
                "f5",
                "linear_pattern",
                &format!("{of}\ndirection = {{ axis = \"x\" }}\n{rest}"),
            ))
        };
        close(row("count = 4\nspacing = \"10 mm\""), 4.0);
        close(row("count = 1\nspacing = \"10 mm\""), 1.0);
        close(
            row("count = 5\nspacing_is = \"total\"\nspacing = \"40 mm\""),
            5.0,
        );
        let grid = "second = true\nsecond_direction = { axis = \"y\" }\nsecond_count = 2\nsecond_spacing = \"20 mm\"";
        close(row(&format!("count = 3\nspacing = \"15 mm\"\n{grid}")), 6.0);
        close(row(&format!("count = 1\nspacing = \"15 mm\"\n{grid}")), 2.0);
        let middle = "[[features]]\nid = \"f6\"\nname = \"Middle\"\nkind = \"point\"\nx = \"30 mm\"\ny = \"20 mm\"\n\n[[features]]\nid = \"f7\"\nname = \"Up\"\nkind = \"axis\"\nby = \"normal\"\nplane = { plane = \"xy\" }\nthrough = { point = \"f6\" }\n";
        let round = |rest: &str| {
            holes(format!(
                "\n{middle}{}",
                feature(
                    "f5",
                    "circular_pattern",
                    &format!("{of}\naxis = {{ axis = \"f7\" }}\n{rest}")
                )
            ))
        };
        close(round("count = 2"), 2.0);
        // A quarter turn on takes the hole to (40, 0), half of it off the edge.
        close(
            round("count = 2\nspread = \"step\"\nangle = \"90 deg\""),
            1.5,
        );
        close(
            round("count = 2\nspread = \"total\"\nangle = \"180 deg\""),
            2.0,
        );
        let mirrored = holes(format!(
            "\n[[features]]\nid = \"f6\"\nname = \"Middle\"\nkind = \"plane\"\nbase = {{ plane = \"yz\" }}\noffset = \"30 mm\"\n{}",
            feature(
                "f5",
                "mirror",
                &format!("{of}\nplane = {{ plane = \"f6\" }}")
            )
        ));
        close(mirrored, 2.0);
    });
}

#[test]
fn patterns_and_mirror_of_bodies() {
    deep(|| {
        let of = "of = \"bodies\"\nbodies = [{ body = \"f2\" }]";
        let row = |rest: &str| {
            sound(&with(
                block(),
                [feature(
                    "f3",
                    "linear_pattern",
                    &format!("{of}\ndirection = {{ axis = \"x\" }}\ncount = 3\n{rest}"),
                )],
            ))
        };
        let apart = row("spacing = \"70 mm\"");
        assert_eq!(apart.bodies(), ["f2", "f3", "f3.2"]);
        close(volume(&apart), 3.0 * BLOCK);
        let joined = row("spacing = \"50 mm\"\njoin = true");
        assert_eq!(joined.bodies(), ["f2"]);
        close(volume(&joined), 160.0 * 400.0);
        let other = sound(&with(
            block(),
            [feature(
                "f3",
                "mirror",
                &format!("{of}\nplane = {{ plane = \"yz\" }}\njoin = true"),
            )],
        ));
        assert_eq!(other.bodies(), ["f2"]);
        close(volume(&other), 2.0 * BLOCK);
        close(other.body_reports().unwrap()[0].min[0], -60.0);
    });
}

#[test]
fn boolean_operations() {
    deep(|| {
        // The second block covers x 50 to 80 of the first one's 60.
        let two = || {
            let mut all = block();
            all.push(rect("f3", XY, [50.0, 0.0, 80.0, 40.0]));
            all.push(extrude("f4", "f3", "new_body", 10.0));
            all
        };
        let make = |operation: &str, more: &str| {
            sound(&with(
                two(),
                [feature(
                    "f5",
                    "boolean",
                    &format!(
                        "operation = \"{operation}\"\ntarget = {{ body = \"f2\" }}\ntools = [{{ body = \"f4\" }}]\n{more}"
                    ),
                )],
            ))
        };
        close(volume(&make("union", "")), 80.0 * 400.0);
        close(volume(&make("subtract", "")), 50.0 * 400.0);
        close(volume(&make("intersect", "")), 10.0 * 400.0);
        let kept = make("subtract", "keep_tools = true");
        assert_eq!(kept.bodies(), ["f2", "f4"]);
        close(volume(&kept), 80.0 * 400.0);
        // What went in, for another program to check the outcome with.
        let d = with(
            two(),
            [feature(
                "f5",
                "boolean",
                "target = { body = \"f2\" }\ntools = [{ body = \"f4\" }]",
            )],
        );
        let values = values::resolve(&d, &[]).unwrap();
        let given = rw_cad::operands(&d, &values, "f5", 0.02).unwrap();
        let names: Vec<_> = given
            .iter()
            .map(|(n, m)| (n.as_str(), m.triangles.len()))
            .collect();
        assert_eq!(names, [("f2", 12), ("f4", 12)]);
        assert!(rw_cad::operands(&d, &values, "f4", 0.02).is_err());
    });
}

#[test]
fn planes_axes_points_and_frames() {
    deep(|| {
        let base = sound(&doc(&block()));
        let far = edge(&base, "f2:side:l2", "f2:side:l3");
        let b = sound(&with(
            block(),
            [
                feature("f3", "plane", "by = \"face\"\nface = { face = \"f2:side:l2\" }"),
                feature("f4", "plane", "base = { plane = \"xz\" }\noffset = \"5 mm\"\nflip = true"),
                feature("f5", "point", "from = { face = \"f2:side:l2\" }\nx = \"1 mm\""),
                feature(
                    "f6",
                    "plane",
                    "by = \"points\"\npoints = [{ point = \"origin\" }, { point = \"f5\" }, { edge = \"EDGE\" }]"
                        .replace("EDGE", &far)
                        .as_str(),
                ),
                feature("f7", "axis", &format!("line = {{ edge = \"{far}\" }}\nflip = true")),
                feature("f8", "axis", "by = \"two_points\"\npoints = [{ point = \"origin\" }, { face = \"f2:side:l2\" }]"),
                feature("f9", "mate_frame", "origin = { face = \"f2:side:l2\" }\noffset_z = \"2 mm\""),
                feature(
                    "f10",
                    "mate_frame",
                    "origin = { frame = \"f9\" }\nx_from = \"reference\"\nx = { axis = \"z\" }\nturn = \"90 deg\"\nflip = true",
                ),
            ],
        ));
        let p = b.planes();
        assert_eq!((p["f3"].z, p["f3"].x), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
        assert_eq!(p["f3"].origin, [60.0, 0.0, 0.0]);
        // The xz plane looks along -Y; flipped it looks along +Y.
        assert_eq!(
            (p["f4"].origin, p["f4"].z),
            ([0.0, -5.0, 0.0], [0.0, 1.0, 0.0])
        );
        assert!(p["f6"].z[2] > 0.0, "{:?}", p["f6"]);
        let axes = b.axes();
        assert_eq!(axes["f7"].1, [0.0, 0.0, -1.0]);
        assert!((axes["f8"].1[0] - 60.0 / (3600f64 + 400.0 + 25.0).sqrt()).abs() < 1e-9);
        let f = &b.frames()["f9"];
        assert!((f.origin[0] - 62.0).abs() < 1e-9 && (f.origin[1] - 20.0).abs() < 1e-9);
        assert_eq!((f.z, f.x), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
        // z turned to -X keeping x = +Z, then a quarter turn about it.
        let f = &b.frames()["f10"];
        assert_eq!(f.z, [-1.0, 0.0, 0.0]);
        assert!((f.x[1] - 1.0).abs() < 1e-12, "{f:?}");
    });
}

#[test]
fn a_sketch_is_solved_and_reported() {
    deep(|| {
        let mut text = rect("f1", XY, [0.0, 0.0, 50.0, 30.0]);
        text += r#"constraints = [
  { id = "k1", type = "coincident", of = ["p1", "origin"] },
  { id = "k2", type = "horizontal", of = ["l1"] },
  { id = "k3", type = "vertical", of = ["l2"] },
  { id = "k4", type = "horizontal", of = ["l3"] },
  { id = "k5", type = "vertical", of = ["l4"] },
]
dimensions = [
  { id = "d1", name = "Wide", type = "length", of = ["l1"], value = "60 mm" },
  { id = "d2", name = "High", type = "distance", of = ["l1", "l3"], value = "40 mm" },
  { id = "d3", name = "Across", type = "distance", of = ["p1", "p3"], driven = true },
]
"#;
        let solid = extrude("f2", "f1", "new_body", 10.0);
        let b = sound(&doc(&[text.clone(), solid.clone()]));
        close(volume(&b), BLOCK);
        assert_eq!(b.sketches[0].freedom, Freedom::Full);
        close(b.sketches[0].state.driven["d3"], 5200f64.sqrt());
        let less = text.replace("  { id = \"d2\", name = \"High\", type = \"distance\", of = [\"l1\", \"l3\"], value = \"40 mm\" },\n", "");
        assert_eq!(
            sound(&doc(&[less, solid.clone()])).sketches[0].freedom,
            Freedom::Under(1)
        );
        let more = |value: &str| {
            let extra = format!(
                "dimensions = [\n  {{ id = \"d4\", name = \"Again\", type = \"length\", of = [\"l3\"], value = \"{value}\" }},"
            );
            make(&doc(&[
                text.replace("dimensions = [", &extra),
                solid.clone(),
            ]))
        };
        let same = more("60 mm");
        all_ok(&same);
        assert!(
            matches!(same.sketches[0].freedom, Freedom::Over(_)),
            "{:?}",
            same.sketches[0].freedom
        );
        let clash = more("61 mm");
        let Freedom::Conflict(which) = &clash.sketches[0].freedom else {
            panic!("{:?}", clash.sketches[0].freedom);
        };
        assert!(
            which.iter().any(|c| c.name == "Again" || c.name == "Wide"),
            "{which:?}"
        );
        assert_eq!(failure(&clash, "f1").code, rw_cad::Code::SketchConflict);
        assert_eq!(failure(&clash, "f2").code, rw_cad::Code::Depends);
    });
}

#[test]
fn measures_between_named_things() {
    deep(|| {
        let b = sound(&with(drilled(), []));
        let (front, back) = (face_ref("f2:side:l1"), face_ref("f2:side:l3"));
        let m = b.measure(&front, Some(&back)).unwrap();
        close(m.distance.unwrap(), 40.0);
        assert!(m.angle.unwrap().abs() < 1e-9);
        let bore = face_ref("f4:side:c1");
        let m = b.measure(&bore, Some(&front)).unwrap();
        close(m.radius.unwrap(), 2.5);
        close(m.distance.unwrap(), 7.5);
        assert!(
            m.angle.unwrap().abs() < 1e-9,
            "the bore runs along the face"
        );
        let side = b.measure(&front, Some(&face_ref("f2:side:l2"))).unwrap();
        close(side.angle.unwrap(), 90.0);
        let gone = b.measure(&face_ref("f2:side:l9"), None).unwrap_err();
        assert_eq!(gone.code, rw_cad::Code::ReferenceLost);
    });
}

/// Volume, centre and inertia (as `BodyReport` has them) of boxes that do not
/// overlap, each given by its two corners.
fn boxes(list: &[[[f64; 3]; 2]]) -> (f64, [f64; 3], [f64; 6]) {
    let one = |[lo, hi]: &[[f64; 3]; 2]| {
        let side = [0, 1, 2].map(|i| hi[i] - lo[i]);
        let mid = [0, 1, 2].map(|i| (hi[i] + lo[i]) / 2.0);
        (side.iter().product::<f64>(), side, mid)
    };
    let v: f64 = list.iter().map(|b| one(b).0).sum();
    let c = [0, 1, 2].map(|i| list.iter().map(|b| one(b).0 * one(b).2[i]).sum::<f64>() / v);
    let mut inertia = [0.0; 6];
    for (m, s, mid) in list.iter().map(one) {
        let d = [0, 1, 2].map(|i| mid[i] - c[i]);
        for (n, (a, b)) in [(1, 2), (0, 2), (0, 1)].into_iter().enumerate() {
            inertia[n] += m * ((s[a] * s[a] + s[b] * s[b]) / 12.0 + d[a] * d[a] + d[b] * d[b]);
        }
        for (n, (a, b)) in [(0, 1), (0, 2), (1, 2)].into_iter().enumerate() {
            inertia[3 + n] -= m * d[a] * d[b];
        }
    }
    (v, c, inertia)
}

#[test]
fn mass_properties_of_a_lopsided_part() {
    deep(|| {
        // A foot on one corner of the block, and a second body beside it.
        let b = sound(&with(
            block(),
            [
                rect("f3", XY, [0.0, 0.0, 10.0, 20.0]),
                extrude("f4", "f3", "add", 30.0),
                rect("f5", XY, [70.0, 50.0, 80.0, 55.0]),
                extrude("f6", "f5", "new_body", 4.0),
            ],
        ));
        let one = [
            [[0.0, 0.0, 0.0], [60.0, 40.0, 10.0]],
            [[0.0, 0.0, 10.0], [10.0, 20.0, 30.0]],
        ];
        let other = [[70.0, 50.0, 0.0], [80.0, 55.0, 4.0]];
        let (v, c, i) = boxes(&one);
        let got = &b.body_reports().unwrap()[0];
        close(got.volume, v);
        (0..3).for_each(|n| close(got.center[n], c[n]));
        (0..6).for_each(|n| close(got.inertia[n], i[n]));
        let (v, c, i) = boxes(&[one[0], one[1], other]);
        let got = b.summary().unwrap();
        assert_eq!(got.bodies, 2);
        close(got.volume, v);
        (0..3).for_each(|n| close(got.center[n], c[n]));
        (0..6).for_each(|n| close(got.inertia[n], i[n]));
        assert_eq!((got.min, got.max), ([0.0; 3], [80.0, 55.0, 30.0]));
    });
}
