//! Shell, sweep, loft, split, transform, delete body and regular polygons,
//! each against a volume or a position worked out by hand.

use std::f64::consts::PI;

use rw_cad::Code;
use rw_cad::sketch::Freedom;
use rw_part::document::{Across, QuantityKind, RegularPolygon, Value};

use super::mesh::checked;
use super::*;

const XZ: &str = "{ plane = \"xz\" }";
const MATERIAL: &str = "pick = \"material\"";

fn at_height(id: &str, z: f64) -> String {
    feature(
        id,
        "plane",
        &format!("base = {{ plane = \"xy\" }}\noffset = \"{z} mm\""),
    )
}

/// Points `p1`, `p2`, ... joined by lines `l1`, `l2`, ...; open.
fn chain(id: &str, on: &str, points: &[[f64; 2]]) -> String {
    let mut out = format!(
        "\n[[features]]\nid = \"{id}\"\nname = \"Path\"\nkind = \"sketch\"\non = {on}\nentities = [\n"
    );
    for (i, [x, y]) in points.iter().enumerate() {
        out += &format!(
            "  {{ id = \"p{}\", type = \"point\", at = [{x:?}, {y:?}] }},\n",
            i + 1
        );
    }
    for i in 1..points.len() {
        out += &format!(
            "  {{ id = \"l{i}\", type = \"line\", start = \"p{i}\", end = \"p{}\" }},\n",
            i + 1
        );
    }
    out + "]\n"
}

/// 20 mm up, a quarter turn of radius 15 mm toward +X, 20 mm along +X.
const BEND: &str = r#"
[[features]]
id = "f2"
name = "Path"
kind = "sketch"
on = { plane = "xz" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "p2", type = "point", at = [0, 20] },
  { id = "p3", type = "point", at = [15, 35] },
  { id = "p4", type = "point", at = [35, 35] },
  { id = "p5", type = "point", at = [15, 20] },
  { id = "l1", type = "line", start = "p1", end = "p2" },
  { id = "a2", type = "arc", center = "p5", start = "p3", end = "p2" },
  { id = "l3", type = "line", start = "p3", end = "p4" },
]
"#;

fn swept(id: &str, path: &[&str], more: &str) -> String {
    let path: Vec<String> = (path.iter())
        .map(|c| format!("{{ sketch_curve = \"{c}\" }}"))
        .collect();
    feature(
        id,
        "sweep",
        &format!(
            "profiles = {{ sketch = \"f1\", {MATERIAL} }}\npath = [{}]\n{more}",
            path.join(", ")
        ),
    )
}

fn lofted(id: &str, sections: &[&str], more: &str) -> String {
    let sections: Vec<String> = (sections.iter())
        .map(|s| {
            let key = if s.contains('/') {
                "sketch_point"
            } else {
                "sketch"
            };
            format!("{{ {key} = \"{s}\" }}")
        })
        .collect();
    feature(
        id,
        "loft",
        &format!("sections = [{}]\n{more}", sections.join(", ")),
    )
}

fn faces(built: &Built) -> Vec<String> {
    let mut out: Vec<String> = built.names().faces.iter().map(|f| f.name.clone()).collect();
    out.sort();
    out
}

/// Where the face `name` is.
fn spot(b: &Built, name: &str) -> [f64; 3] {
    let all = b.named().unwrap();
    all.iter().find(|n| n.name == name).unwrap().at.unwrap()
}

#[track_caller]
fn all_exact(built: &Built) {
    let n = built.names();
    for x in n.faces.iter().chain(&n.edges).chain(&n.vertices) {
        assert!(x.exact, "{}", x.name);
        assert!(!x.name.contains('~'), "{}", x.name);
    }
}

#[track_caller]
fn refused(built: &Built, id: &str, code: Code, says: &str) {
    let e = failure(built, id);
    assert_eq!(e.code, code, "{e:?}");
    assert!(e.message.contains(says), "{e:?}");
}

// ---- shell -----------------------------------------------------------------------

#[test]
fn shells_on_every_side() {
    deep(|| {
        let of = |fields: &str| {
            let more = format!("body = {{ body = \"f2\" }}\nthickness = \"2 mm\"\n{fields}");
            let b = sound(&with(block(), [feature("f3", "shell", &more)]));
            all_exact(&b);
            assert!(b.warnings.is_empty(), "{:?}", b.warnings);
            volume(&b)
        };
        let top = "open = [{ face = \"f2:top\" }]";
        close(of(top), BLOCK - 56.0 * 36.0 * 8.0);
        close(of(""), BLOCK - 56.0 * 36.0 * 6.0);
        close(
            of("open = [{ face = \"f2:top\" }, { face = \"f2:start\" }]"),
            BLOCK - 56.0 * 36.0 * 10.0,
        );
        close(
            of(&format!("{top}\nside = \"outside\"")),
            64.0 * 44.0 * 12.0 - BLOCK,
        );
        close(
            of(&format!("{top}\nside = \"both\"")),
            62.0 * 42.0 * 11.0 - 58.0 * 38.0 * 9.0,
        );
    });
}

#[test]
fn a_shell_s_inner_walls_have_names() {
    deep(|| {
        let shell = |t: f64| {
            feature(
                "f3",
                "shell",
                &format!(
                    "body = {{ body = \"f2\" }}\nopen = [{{ face = \"f2:top\" }}]\nthickness = \"{t} mm\""
                ),
            )
        };
        let b = sound(&with(block(), [shell(2.0)]));
        let floor = "f3:inner(f2:start)";
        let all = faces(&b);
        assert!(all.iter().any(|f| f == floor), "{all:?}");
        assert!(all.iter().any(|f| f == "f3:inner(f2:side:l3)"), "{all:?}");
        let label = b.names().faces.into_iter().find(|f| f.name == floor);
        let label = label.unwrap().label;
        assert_eq!(label, "inner flat face of \"Feature f3\", facing +Z");
        // A boss on the floor stands on it however thick the walls are.
        let on = format!("{{ face = \"{floor}\" }}");
        for t in [2.0, 3.0] {
            let boss = [
                circles("f4", &on, &[[30.0, 20.0, 4.0]]),
                extrude("f5", "f4", "add", 5.0),
            ];
            let b = sound(&with(block(), [shell(t)].into_iter().chain(boss)));
            let hollow = (60.0 - 2.0 * t) * (40.0 - 2.0 * t) * (10.0 - t);
            close(volume(&b), BLOCK - hollow + PI * 16.0 * 5.0);
        }
        let b = make(&with(block(), [shell(30.0)]));
        assert!(matches!(b.status("f3"), Some(Status::Failed(_))));
        close(volume(&b), BLOCK);
    });
}

// ---- sweep -----------------------------------------------------------------------

#[test]
fn a_sweep_is_its_section_times_its_path() {
    deep(|| {
        let rod = PI * 9.0;
        let bend = 40.0 + 7.5 * PI;
        let b = sound(&doc(&[
            circles("f1", XY, &[[0.0, 0.0, 3.0]]),
            BEND.to_owned(),
            swept("f3", &["f2/l1", "f2/a2", "f2/l3"], ""),
        ]));
        close(volume(&b), rod * bend);
        all_exact(&b);
        // The order of the list does not matter.
        let b = sound(&doc(&[
            circles("f1", XY, &[[0.0, 0.0, 3.0]]),
            BEND.to_owned(),
            swept("f3", &["f2/l3", "f2/l1", "f2/a2"], ""),
        ]));
        close(volume(&b), rod * bend);
        // A tube, its hole swept with it.
        let b = sound(&doc(&[
            circles("f1", XY, &[[0.0, 0.0, 3.0], [0.0, 0.0, 2.0]]),
            BEND.to_owned(),
            swept("f3", &["f2/l1", "f2/a2", "f2/l3"], ""),
        ]));
        close(volume(&b), PI * 5.0 * bend);
        all_exact(&b);
        // A corner is mitred.
        let b = sound(&doc(&[
            circles("f1", XY, &[[0.0, 0.0, 3.0]]),
            chain("f2", XZ, &[[0.0, 0.0], [0.0, 20.0], [20.0, 20.0]]),
            swept("f3", &["f2/l1", "f2/l2"], ""),
        ]));
        close(volume(&b), rod * 40.0);
        // Its edge at the corner is in two halves that nothing tells apart.
        assert!(b.names().faces.iter().all(|f| f.exact));
        // A profile beside its path keeps its distance from it.
        let b = sound(&doc(&[
            circles("f1", XY, &[[8.0, 0.0, 3.0]]),
            BEND.to_owned(),
            swept("f3", &["f2/l1", "f2/a2", "f2/l3"], ""),
        ]));
        close(volume(&b), rod * (40.0 + 7.0 * PI / 2.0));
        // Held as drawn, a square 10 mm wide that rises 40 mm sideways.
        let b = sound(&doc(&[
            rect("f1", XY, [-5.0, -5.0, 5.0, 5.0]),
            chain("f2", XZ, &[[0.0, 0.0], [30.0, 40.0]]),
            swept("f3", &["f2/l1"], "orientation = \"keep\""),
        ]));
        close(volume(&b), 100.0 * 40.0);
    });
}

#[test]
fn a_sweep_joins_and_cuts() {
    deep(|| {
        // A groove 4 mm wide and 3 mm deep along the block's whole length, and a
        // rail of the same size on top of it.
        let on = |z: f64| {
            [
                rect("f1", "{ plane = \"yz\" }", [18.0, z, 22.0, z + 3.0]),
                chain("f2", XY, &[[0.0, 20.0], [60.0, 20.0]]),
            ]
        };
        let block = || {
            [
                rect("f11", XY, [0.0, 0.0, 60.0, 40.0]),
                extrude("f12", "f11", "new_body", 10.0),
            ]
        };
        let of = |z: f64, operation: &str| {
            let all = block().into_iter().chain(on(z)).chain([swept(
                "f3",
                &["f2/l1"],
                &format!("operation = \"{operation}\""),
            )]);
            make(&doc(&all.collect::<Vec<_>>()))
        };
        for (z, operation, want) in [
            (7.0, "remove", BLOCK - 720.0),
            (10.0, "add", BLOCK + 720.0),
            (7.0, "intersect", 720.0),
        ] {
            let b = of(z, operation);
            all_ok(&b);
            close(volume(&b), want);
            all_exact(&b);
        }
        refused(&of(20.0, "add"), "f3", Code::Warning, "doesn't touch");
        refused(
            &of(20.0, "remove"),
            "f3",
            Code::Warning,
            "removes no material",
        );
    });
}

#[test]
fn a_path_that_is_none_is_refused() {
    deep(|| {
        let of = |path: String, curves: &[&str]| {
            make(&doc(&[
                circles("f1", XY, &[[0.0, 0.0, 3.0]]),
                path,
                swept("f3", curves, ""),
            ]))
        };
        let off = of(chain("f2", XZ, &[[0.0, 5.0], [0.0, 25.0]]), &["f2/l1"]);
        refused(&off, "f3", Code::Input, "neither end");
        let flat = of(chain("f2", XY, &[[0.0, 0.0], [20.0, 0.0]]), &["f2/l1"]);
        refused(&flat, "f3", Code::Input, "runs in the plane");
        let gap = [[0.0, 0.0], [0.0, 20.0], [10.0, 40.0], [20.0, 60.0]];
        let gap = of(chain("f2", XZ, &gap), &["f2/l1", "f2/l3"]);
        refused(&gap, "f3", Code::Input, "end to end");
        let round = of(circles("f2", XZ, &[[20.0, 0.0, 20.0]]), &["f2/c1"]);
        refused(&round, "f3", Code::Unsupported, "closes");
        let gone = of(chain("f2", XZ, &[[0.0, 0.0], [0.0, 25.0]]), &["f2/l7"]);
        assert!(!failure(&gone, "f3").lost.is_empty());
    });
}

// ---- loft ------------------------------------------------------------------------

#[test]
fn lofts_with_a_closed_form() {
    deep(|| {
        // A cone cut off, from 15 to 10 mm.
        let b = sound(&doc(&[
            circles("f1", XY, &[[0.0, 0.0, 15.0]]),
            at_height("f2", 30.0),
            circles("f3", "{ plane = \"f2\" }", &[[0.0, 0.0, 10.0]]),
            lofted("f4", &["f1", "f3"], ""),
        ]));
        close(volume(&b), PI * 10.0 * (225.0 + 150.0 + 100.0));
        all_exact(&b);
        assert_eq!(faces(&b), ["f4:end", "f4:side:f1/c1", "f4:start"]);
        // One that ends in a tip.
        let b = sound(&doc(&[
            circles("f1", XY, &[[0.0, 0.0, 15.0]]),
            at_height("f2", 30.0),
            circles("f3", "{ plane = \"f2\" }", &[[0.0, 0.0, 0.0]]),
            lofted("f4", &["f1", "f3/p1"], ""),
        ]));
        close(volume(&b), PI * 225.0 * 10.0);
        // A pyramid cut off, joined to the block it stands on and cut from it.
        let pyramid = |operation: &str, z: f64| {
            let b = sound(&with(
                block(),
                [
                    at_height("f3", 10.0),
                    rect("f4", "{ plane = \"f3\" }", [10.0, 10.0, 30.0, 30.0]),
                    at_height("f5", z),
                    rect("f6", "{ plane = \"f5\" }", [15.0, 15.0, 25.0, 25.0]),
                    lofted("f7", &["f4", "f6"], &format!("operation = \"{operation}\"")),
                ],
            ));
            all_exact(&b);
            volume(&b)
        };
        let frustum = |h: f64| h / 3.0 * (400.0 + 100.0 + 200.0);
        close(pyramid("add", 22.0), BLOCK + frustum(12.0));
        close(pyramid("remove", 4.0), BLOCK - frustum(6.0));
        close(pyramid("new_body", 22.0), BLOCK + frustum(12.0));
        // Through three in a row it stays straight.
        let b = sound(&doc(&[
            rect("f1", XY, [-10.0, -10.0, 10.0, 10.0]),
            at_height("f2", 10.0),
            rect("f3", "{ plane = \"f2\" }", [-8.0, -8.0, 8.0, 8.0]),
            at_height("f4", 20.0),
            rect("f5", "{ plane = \"f4\" }", [-6.0, -6.0, 6.0, 6.0]),
            lofted("f6", &["f1", "f3", "f5"], ""),
        ]));
        close(volume(&b), 20.0 / 3.0 * (400.0 + 144.0 + 240.0));
        all_exact(&b);
    });
}

#[test]
fn a_loft_s_sides_are_named_after_the_section_with_the_most_curves() {
    deep(|| {
        // A circle below a square: the square's lines are what tells the sides
        // apart, and they are in the second sketch.
        let of = |side: f64, more: Vec<String>| {
            let mut all = vec![
                circles("f1", XY, &[[0.0, 0.0, 10.0]]),
                at_height("f2", 30.0),
                rect("f3", "{ plane = \"f2\" }", [-side, -side, side, side]),
                lofted("f4", &["f1", "f3"], ""),
            ];
            all.extend(more);
            sound(&doc(&all))
        };
        let b = of(15.0, Vec::new());
        all_exact(&b);
        assert_eq!(
            faces(&b),
            [
                "f4:end",
                "f4:side:f3/l1",
                "f4:side:f3/l2",
                "f4:side:f3/l3",
                "f4:side:f3/l4",
                "f4:start"
            ]
        );
        // An edge taken by such a name is the same one when the shape changes.
        let rim = edge(&b, "f4:end", "f4:side:f3/l2");
        for side in [15.0, 12.0] {
            let whole = volume(&of(side, Vec::new()));
            let cut = feature(
                "f5",
                "chamfer",
                &format!(
                    "edges = [{{ edge = \"{rim}\" }}]\ndistance = \"1 mm\"\ntangent_chain = false"
                ),
            );
            let b = of(side, vec![cut]);
            assert!(volume(&b) < whole);
            let cut = faces(&b).into_iter().find(|f| f.starts_with("f5:round"));
            assert!(spot(&b, &cut.unwrap())[0] > side - 1.0);
        }
    });
}

#[test]
fn sections_that_make_no_loft_are_refused() {
    deep(|| {
        let of = |sections: &[&str]| {
            make(&doc(&[
                circles("f1", XY, &[[0.0, 0.0, 15.0]]),
                at_height("f2", 30.0),
                circles(
                    "f3",
                    "{ plane = \"f2\" }",
                    &[[0.0, 0.0, 10.0], [40.0, 0.0, 5.0]],
                ),
                at_height("f5", 60.0),
                circles("f6", "{ plane = \"f5\" }", &[[0.0, 0.0, 10.0]]),
                lofted("f4", sections, ""),
            ]))
        };
        refused(&of(&["f1", "f1"]), "f4", Code::Input, "twice");
        refused(
            &of(&["f1", "f3/p1", "f6"]),
            "f4",
            Code::Input,
            "first or the last",
        );
        refused(&of(&["f1/p1", "f6/p1"]), "f4", Code::Input, "outline");
        // Two outlines in one section.
        assert!(matches!(
            of(&["f1", "f3"]).status("f4"),
            Some(Status::Failed(_))
        ));
    });
}

// ---- polygon ---------------------------------------------------------------------

#[test]
fn regular_polygons_are_held_by_their_size() {
    deep(|| {
        for (sides, across, diameter) in [
            (6, Across::Flats, 10.0),
            (6, Across::Corners, 10.0),
            (3, Across::Corners, 24.0),
            (5, Across::Flats, 12.0),
            (8, Across::Flats, 30.0),
        ] {
            let mut d = doc(&[circles("f1", XY, &[]), extrude("f2", "f1", "new_body", 4.0)]);
            let mut next = 0;
            let mut id = |prefix: &str| {
                next += 1;
                format!("{prefix}{next}")
            };
            let polygon = RegularPolygon {
                name: "Nut".into(),
                sides,
                center: [0.0; 2],
                across,
                size: Value::parse(&format!("{diameter} mm"), QuantityKind::Length).unwrap(),
                // Drawn far from the size it is given.
                drawn: diameter * 0.7,
            };
            let sketch = d.features[0].sketch.as_mut().unwrap();
            let lines = polygon.draw(sketch, &mut id).unwrap();
            assert_eq!(lines.len(), sides);
            // As it is saved and read again.
            let d = parse(&rw_part::document::format(&d));
            let b = sound(&d);
            assert_eq!(b.sketches[0].freedom, Freedom::Full, "{sides} {across:?}");
            let n = sides as f64;
            let area = match across {
                Across::Flats => n / 4.0 * diameter * diameter * (PI / n).tan(),
                Across::Corners => n / 8.0 * diameter * diameter * (2.0 * PI / n).sin(),
            };
            close(volume(&b), area * 4.0);
            all_exact(&b);
            assert!(faces(&b).contains(&format!("f2:side:{}", lines[0])));
        }
    });
}

// ---- split, transform, delete ----------------------------------------------------

fn plane_at_x(id: &str, x: &str) -> String {
    feature(
        id,
        "plane",
        &format!("base = {{ plane = \"yz\" }}\noffset = \"{x} mm\""),
    )
}

const SPLIT: &str = "body = { body = \"f2\" }\nplane = { plane = \"f3\" }";

fn body_volume(b: &Built, name: &str) -> f64 {
    let all = b.body_reports().unwrap();
    all.iter().find(|r| r.name == name).unwrap().volume
}

#[test]
fn a_split_leaves_two_bodies_with_names() {
    deep(|| {
        // Whichever side is larger, the one the plane faces keeps the name.
        for x in [20.0, 50.0] {
            let of = |more: Vec<String>| {
                let mut all = vec![
                    plane_at_x("f3", &x.to_string()),
                    feature("f4", "split", SPLIT),
                ];
                all.extend(more);
                sound(&with(block(), all))
            };
            let b = of(Vec::new());
            close(volume(&b), BLOCK);
            close(body_volume(&b, "f2"), (60.0 - x) * 400.0);
            close(body_volume(&b, "f4"), x * 400.0);
            all_exact(&b);
            assert!(b.records.is_empty(), "{:?}", b.records);
            let all = faces(&b);
            for name in ["f4:section&f2", "f4:section&f4", "f2:top&f4", "f2:side:l2"] {
                assert!(all.iter().any(|f| f == name), "{name} in {all:?}");
            }
            // An edge of one side is rounded and the other stays.
            let rim = edge(&b, "f2:top&f4", "f4:section&f4");
            let b = of(vec![feature(
                "f5",
                "fillet",
                &format!("edges = [{{ edge = \"{rim}\" }}]\nradius = \"2 mm\""),
            )]);
            close(body_volume(&b, "f2"), (60.0 - x) * 400.0);
            let off = 40.0 * (4.0 - PI);
            close(body_volume(&b, "f4"), x * 400.0 - off);
            // One side is taken out. What is left has its plain names again.
            let b = of(vec![feature(
                "f5",
                "delete_body",
                "bodies = [{ body = \"f2\" }]",
            )]);
            close(volume(&b), x * 400.0);
            all_exact(&b);
            assert!(faces(&b).iter().any(|f| f == "f4:section"));
        }
    });
}

#[test]
fn a_round_bar_splits_along_its_axis() {
    deep(|| {
        let b = sound(&doc(&[
            circles("f1", XY, &[[0.0, 0.0, 10.0]]),
            extrude("f2", "f1", "new_body", 30.0),
            feature(
                "f3",
                "split",
                "body = { body = \"f2\" }\nplane = { plane = \"xz\" }",
            ),
        ]));
        close(body_volume(&b, "f2"), PI * 1500.0);
        close(body_volume(&b, "f3"), PI * 1500.0);
        for f in b.names().faces {
            assert!(f.exact, "{}", f.name);
        }
        let front = b.body_reports().unwrap();
        let front = front.iter().find(|r| r.name == "f2").unwrap();
        // The plane faces -Y.
        assert!(front.max[1] < 1e-6, "{front:?}");
    });
}

#[test]
fn a_plane_beside_the_body_splits_nothing() {
    deep(|| {
        let b = make(&with(
            block(),
            [plane_at_x("f3", "70"), feature("f4", "split", SPLIT)],
        ));
        assert!(matches!(b.status("f4"), Some(Status::Failed(_))));
        close(volume(&b), BLOCK);
    });
}

fn bounds(b: &Built, name: &str) -> [f64; 6] {
    let all = b.body_reports().unwrap();
    let r = all.iter().find(|r| r.name == name).unwrap();
    [r.min, r.max].concat().try_into().unwrap()
}

#[track_caller]
fn near(got: [f64; 6], want: [f64; 6]) {
    let off = got.iter().zip(want).map(|(a, b)| (a - b).abs());
    assert!(off.fold(0.0, f64::max) < 1e-3, "{got:?} is not {want:?}");
}

#[test]
fn a_body_is_turned_and_then_moved() {
    deep(|| {
        let of = |fields: &str| {
            sound(&with(
                block(),
                [feature(
                    "f3",
                    "transform",
                    &format!("bodies = [{{ body = \"f2\" }}]\n{fields}"),
                )],
            ))
        };
        let b = of("x = \"5 mm\"\ny = \"-3 mm\"\nz = \"2 mm\"");
        close(volume(&b), BLOCK);
        near(bounds(&b, "f2"), [5.0, -3.0, 2.0, 65.0, 37.0, 12.0]);
        all_exact(&b);
        let turn = "rotate = true\naxis = { axis = \"z\" }\nangle = \"90 deg\"";
        let b = of(&format!("{turn}\nx = \"5 mm\""));
        close(volume(&b), BLOCK);
        near(bounds(&b, "f2"), [-35.0, 0.0, 0.0, 5.0, 60.0, 10.0]);
        // Names stay with the faces: `l2` was at x = 60 and is now at y = 60.
        assert!((spot(&b, "f2:side:l2")[1] - 60.0).abs() < 1e-3);
        // About an edge of the body itself.
        let first = sound(&doc(&block()));
        let e = edge(&first, "f2:side:l2", "f2:start");
        let b = of(&format!(
            "rotate = true\naxis = {{ edge = \"{e}\" }}\nangle = \"90 deg\""
        ));
        near(bounds(&b, "f2"), [60.0, 0.0, 0.0, 70.0, 40.0, 60.0]);
        // Nothing to do is nothing done.
        close(volume(&of("")), BLOCK);
    });
}

#[test]
fn a_copy_is_a_body_of_its_own() {
    deep(|| {
        let copy = |x: f64| {
            feature(
                "f3",
                "transform",
                &format!("bodies = [{{ body = \"f2\" }}]\nx = \"{x} mm\"\ncopy = true"),
            )
        };
        let b = sound(&with(block(), [copy(100.0)]));
        close(volume(&b), 2.0 * BLOCK);
        near(bounds(&b, "f2"), [0.0, 0.0, 0.0, 60.0, 40.0, 10.0]);
        near(bounds(&b, "f3"), [100.0, 0.0, 0.0, 160.0, 40.0, 10.0]);
        all_exact(&b);
        assert!(
            faces(&b).iter().any(|f| f == "f2:top@f3(1)"),
            "{:?}",
            faces(&b)
        );
        // A hole in the copy, found by the copy's own face.
        let b = sound(&with(
            block(),
            [
                copy(100.0),
                circles("f4", "{ face = \"f2:top@f3(1)\" }", &[[120.0, 20.0, 0.0]]),
                feature(
                    "f5",
                    "hole",
                    "points = [{ sketch_point = \"f4/p1\" }]\ndiameter = \"6 mm\"",
                ),
            ],
        ));
        close(body_volume(&b, "f3"), BLOCK - PI * 90.0);
        close(body_volume(&b, "f2"), BLOCK);
        let b = make(&with(block(), [copy(0.0)]));
        refused(&b, "f3", Code::Input, "lie on the original");
    });
}

#[test]
fn a_part_keeps_at_least_one_body() {
    deep(|| {
        let two = |of: &str| {
            make(&with(
                block(),
                [
                    rect("f3", XY, [100.0, 0.0, 110.0, 10.0]),
                    extrude("f4", "f3", "new_body", 5.0),
                    feature("f5", "delete_body", &format!("bodies = [{of}]")),
                ],
            ))
        };
        let b = two("{ body = \"f2\" }");
        all_ok(&b);
        close(volume(&b), 500.0);
        let b = two("{ body = \"f2\" }, { body = \"f4\" }");
        refused(&b, "f5", Code::Input, "everything");
        close(volume(&b), BLOCK + 500.0);
    });
}

#[test]
fn halves_can_be_split_joined_and_copied() {
    deep(|| {
        let of = |more: Vec<String>| {
            let mut all = vec![plane_at_x("f3", "20"), feature("f4", "split", SPLIT)];
            all.extend(more);
            sound(&with(block(), all))
        };
        // Joined again, the part is what it was, its names included.
        let b = of(vec![feature(
            "f5",
            "boolean",
            "operation = \"union\"\ntarget = { body = \"f2\" }\ntools = [{ body = \"f4\" }]",
        )]);
        close(volume(&b), BLOCK);
        assert_eq!(faces(&b), faces(&sound(&doc(&block()))));
        // One half is halved.
        let b = of(vec![
            feature(
                "f5",
                "plane",
                "base = { plane = \"xz\" }\noffset = \"-10 mm\"",
            ),
            feature(
                "f6",
                "split",
                "body = { body = \"f4\" }\nplane = { plane = \"f5\" }",
            ),
        ]);
        close(body_volume(&b, "f4"), 2000.0);
        close(body_volume(&b, "f6"), 6000.0);
        all_exact(&b);
        // A face taken while the split went through it is found by the same
        // name when it no longer does.
        let on = "{ face = \"f2:side:l2&f2\" }";
        let b = of(vec![
            circles("f5", on, &[[20.0, 5.0, 2.0]]),
            extrude("f6", "f5", "add", 3.0),
        ]);
        close(volume(&b), BLOCK + PI * 12.0);
        // Both are copied at once.
        let b = of(vec![feature(
            "f5",
            "transform",
            "bodies = [{ body = \"f2\" }, { body = \"f4\" }]\ny = \"50 mm\"\ncopy = true",
        )]);
        close(volume(&b), 2.0 * BLOCK);
        assert_eq!(b.bodies(), ["f2", "f4", "f5", "f5.2"]);
        close(body_volume(&b, "f5"), 16_000.0);
        all_exact(&b);
    });
}

// ---- together with the rest ------------------------------------------------------

#[test]
fn sweeps_and_lofts_repeat_and_mesh() {
    deep(|| {
        let studs = with(
            block(),
            [
                at_height("f3", 10.0),
                circles("f4", "{ plane = \"f3\" }", &[[10.0, 10.0, 4.0]]),
                at_height("f5", 20.0),
                circles("f6", "{ plane = \"f5\" }", &[[10.0, 10.0, 2.0]]),
                lofted("f7", &["f4", "f6"], "operation = \"add\""),
                feature(
                    "f8",
                    "linear_pattern",
                    "features = [{ feature = \"f7\" }]\ndirection = { axis = \"x\" }\ncount = 3\nspacing = \"15 mm\"",
                ),
            ],
        );
        let b = sound(&studs);
        close(volume(&b), BLOCK + PI * 10.0 * 28.0);
        all_exact(&b);
        checked("tapered studs", &b, 0.02);
        let rod = doc(&[
            circles("f1", XY, &[[0.0, 0.0, 3.0]]),
            BEND.to_owned(),
            swept("f3", &["f2/l1", "f2/a2", "f2/l3"], ""),
        ]);
        checked("a bent rod", &sound(&rod), 0.02);
        let hood = doc(&[
            circles("f1", XY, &[[0.0, 0.0, 10.0]]),
            at_height("f2", 30.0),
            rect("f3", "{ plane = \"f2\" }", [-15.0, -15.0, 15.0, 15.0]),
            lofted("f4", &["f1", "f3"], ""),
        ]);
        checked("a round to square loft", &sound(&hood), 0.02);
        let shell =
            "body = { body = \"f2\" }\nopen = [{ face = \"f2:top\" }]\nthickness = \"2 mm\"";
        checked(
            "a box",
            &sound(&with(block(), [feature("f3", "shell", shell)])),
            0.02,
        );
    });
}

/// A flat of the xy plane at `z`.
fn level(id: &str, z: f64) -> String {
    let fields = format!("base = {{ plane = \"xy\" }}\noffset = \"{z} mm\"");
    feature(id, "plane", &fields)
}

/// A box of its own sketch `s<n>` on the plane `p<n>`: the feature `b<n>`.
fn brick(n: u32, operation: &str, [lo, hi]: [[f64; 3]; 2]) -> Vec<String> {
    let (plane, sketch) = (format!("f{n}0"), format!("f{n}1"));
    let on = format!("{{ plane = \"{plane}\" }}");
    vec![
        level(&plane, lo[2]),
        rect(&sketch, &on, [lo[0], lo[1], hi[0], hi[1]]),
        extrude(&format!("f{n}2"), &sketch, operation, hi[2] - lo[2]),
    ]
}

/// The edges between the top of `f12` and the sides of other features.
fn foot(kind: &str, size: f64, sides: &[&str], built: &Built) -> String {
    let all: Vec<_> = (sides.iter())
        .map(|side| format!("{{ edge = \"{}\" }}", edge(built, "f12:top", side)))
        .collect();
    let of = if kind == "fillet" {
        "radius"
    } else {
        "distance"
    };
    let fields = format!("edges = [{}]\n{of} = \"{size} mm\"", all.join(", "));
    feature("f99", kind, &fields)
}

/// A pocket with upright walls beside a foot, a round or chamfer of the foot that
/// is wider than the floor in between: it stands on the floor and stays open over
/// the pocket. SolidCraft v0.78.0 refuses it or, with a hole under the blend, opens
/// that; `third_party/solidcraft/patches/0004-upright-openings-together.patch`.
#[test]
fn a_blend_stays_open_over_a_pocket_beside_it() {
    deep(|| {
        // The whole foot of a boss of 20 x 20, 3 mm from a pocket 10 mm wide.
        let mut boss = brick(1, "new_body", [[-30.0, -30.0, 0.0], [30.0, 30.0, 10.0]]);
        boss.extend(brick(2, "add", [[-10.0, -10.0, 10.0], [10.0, 10.0, 20.0]]));
        boss.extend(brick(3, "remove", [[13.0, -5.0, 5.0], [21.0, 5.0, 30.0]]));
        let sides = ["f22:side:l1", "f22:side:l2", "f22:side:l3", "f22:side:l4"];
        let before = sound(&doc(&boss));
        close(volume(&before), 36_000.0 + 4_000.0 - 400.0);
        for d in [2.0, 4.0, 6.0_f64] {
            let b = sound(&with(boss.clone(), [foot("chamfer", d, &sides, &before)]));
            let over = (d - 3.0).max(0.0).powi(2) / 2.0 * 10.0;
            let around = 40.0 * d * d + 4.0 / 3.0 * d.powi(3);
            close(volume(&b), 39_600.0 + around - over);
        }

        // The feet of two walls that meet, 52 and 30 mm long, and a pocket 3 mm
        // from one of them.
        let mut walls = brick(1, "new_body", [[0.0, -40.0, 0.0], [60.0, 0.0, 12.0]]);
        walls.extend(brick(2, "add", [[0.0, -10.0, 12.0], [60.0, 0.0, 26.0]]));
        walls.extend(brick(3, "add", [[0.0, -40.0, 12.0], [8.0, -10.0, 26.0]]));
        walls.extend(brick(
            4,
            "remove",
            [[28.0, -18.0, 6.0], [33.0, -13.0, 46.0]],
        ));
        let before = sound(&doc(&walls));
        let of = |kind: &str| {
            let sides = ["f22:side:l1", "f32:side:l2"];
            let b = sound(&with(walls.clone(), [foot(kind, 4.0, &sides, &before)]));
            volume(&b) - volume(&before)
        };
        // The section times both lengths, less where the two meet, less the pocket's.
        close(of("chamfer"), 8.0 * 82.0 - 64.0 / 3.0 - 2.5);
        let both = 64.0 * (5.0 / 3.0 - PI / 2.0);
        let over = 4.0 - (15f64.sqrt() + 16.0 * 0.25f64.asin()) / 2.0;
        close(
            of("fillet"),
            16.0 * (1.0 - PI / 4.0) * 82.0 - both - 5.0 * over,
        );
    });
}

/// Where the blend also covers a boss with a hole from below it takes faces away
/// that it does not touch, and that is refused (`rounds.rs`). Without the patch the
/// kernel cut the blend so that the hole came out open, and by hand it is
/// 16,800 - 48 - 10.5 pi / 4 + 1,280 - 6 mm³ with the hole closed.
#[test]
fn a_blend_beside_a_pocket_keeps_a_covered_hole_closed() {
    deep(|| {
        let mut part = brick(1, "new_body", [[0.0, -30.0, 0.0], [40.0, 0.0, 10.0]]);
        part.extend(brick(2, "add", [[0.0, -10.0, 10.0], [40.0, 0.0, 22.0]]));
        part.extend([
            circles("f31", "{ plane = \"f20\" }", &[[10.0, -13.0, 1.0]]),
            extrude("f32", "f31", "add", 1.0),
            circles("f41", XY, &[[10.0, -13.0, 0.5]]),
            extrude("f42", "f41", "remove", 10.5),
        ]);
        part.extend(brick(
            5,
            "remove",
            [[24.0, -20.0, 6.0], [27.0, -16.0, 46.0]],
        ));
        let before = sound(&doc(&part));
        for kind in ["chamfer", "fillet"] {
            let all = part.clone();
            let b = make(&with(all, [foot(kind, 8.0, &["f22:side:l1"], &before)]));
            refused(&b, "f99", Code::NotTrusted, "it would take the face at");
            close(volume(&b), volume(&before));
        }
    });
}
