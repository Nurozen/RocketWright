//! Draft, variable fillet, thicken, offset face, thread, emboss and helix, each
//! against a volume or a position worked out by hand.

use std::f64::consts::PI;

use rw_cad::{Code, Given, fonts};
use rw_part::worker::ThreadReport;

use super::*;

const TEXT: &str = r#"
[[features]]
id = "f3"
name = "Text"
kind = "sketch"
on = { plane = "ON" }
entities = [
  { id = "p1", type = "point", at = [AT] },
  { id = "t2", type = "text", at = "p1", text = "RW8", font = "Liberation Sans", height = "8 mm" },
]
"#;

fn at_height(id: &str, z: f64) -> String {
    feature(
        id,
        "plane",
        &format!("base = {{ plane = \"xy\" }}\noffset = \"{z} mm\""),
    )
}

/// A rod about Z: `f1` its sketch, `f2` the rod.
fn rod(radius: f64, long: f64) -> Vec<String> {
    vec![
        circles("f1", XY, &[[0.0, 0.0, radius]]),
        extrude("f2", "f1", "new_body", long),
    ]
}

/// A 20 x 20 block with a hole through it: `f2` the block, `f4` the hole.
fn bored(radius: f64, long: f64) -> Vec<String> {
    vec![
        rect("f1", XY, [-10.0, -10.0, 10.0, 10.0]),
        extrude("f2", "f1", "new_body", long),
        circles("f3", XY, &[[0.0, 0.0, radius]]),
        extrude("f4", "f3", "remove", long),
    ]
}

#[track_caller]
fn refused(built: &Built, id: &str, code: Code, says: &str) {
    let e = failure(built, id);
    assert_eq!(e.code, code, "{e:?}");
    assert!(e.message.contains(says), "{e:?}");
}

#[track_caller]
fn near(got: f64, want: f64, by: f64) {
    assert!((got - want).abs() <= by * want.abs(), "{got} is not {want}");
}

fn centre(b: &Built) -> [f64; 3] {
    b.body_reports().unwrap()[0].center
}

/// How far the only body goes, along each axis.
fn span(b: &Built) -> [[f64; 2]; 3] {
    let r = &b.body_reports().unwrap()[0];
    [0, 1, 2].map(|i| [r.min[i], r.max[i]])
}

// ---- draft -----------------------------------------------------------------------

#[test]
fn drafts_lean_about_the_neutral_plane() {
    deep(|| {
        let of = |more: &str| {
            let sides = ["l1", "l2", "l3", "l4"].map(|l| format!("{{ face = \"f2:side:{l}\" }}"));
            let fields = format!("faces = [{}]\nangle = \"5 deg\"\n{more}", sides.join(", "));
            sound(&doc(&[
                rect("f1", XY, [0.0, 0.0, 40.0, 30.0]),
                extrude("f2", "f1", "new_body", 20.0),
                feature("f3", "draft", &fields),
            ]))
        };
        // A frustum, by the prismatoid rule.
        let lean = 5.0_f64.to_radians().tan();
        let at = |h: f64| (40.0 - 2.0 * h * lean) * (30.0 - 2.0 * h * lean);
        let solid =
            |a: f64, b: f64| (b - a) / 6.0 * (at(a) + 4.0 * at(f64::midpoint(a, b)) + at(b));
        close(
            volume(&of("neutral = { plane = \"xy\" }")),
            solid(0.0, 20.0),
        );
        close(
            volume(&of("neutral = { plane = \"xy\" }\nflip = true")),
            solid(-20.0, 0.0),
        );
        // The top keeps its size.
        let top = of("neutral = { face = \"f2:top\" }");
        close(volume(&top), solid(-20.0, 0.0));
        // One side only.
        let one = sound(&with(
            block(),
            [feature(
                "f3",
                "draft",
                "faces = [{ face = \"f2:side:l2\" }]\nneutral = { plane = \"xy\" }\nangle = \"10 deg\"",
            )],
        ));
        close(
            volume(&one),
            BLOCK - 40.0 * 10.0 * 10.0 * 10.0_f64.to_radians().tan() / 2.0,
        );
        // The faces keep their names, so what comes later finds them.
        let names = one.names().faces;
        assert!(names.iter().any(|f| f.name == "f2:side:l2" && f.exact));
    });
}

#[test]
fn a_draft_that_cannot_be_says_so() {
    deep(|| {
        let two = with(
            block(),
            [
                rect("f3", XY, [100.0, 0.0, 110.0, 10.0]),
                extrude("f4", "f3", "new_body", 10.0),
                feature(
                    "f5",
                    "draft",
                    "faces = [{ face = \"f2:side:l2\" }, { face = \"f4:side:l2\" }]\nneutral = { plane = \"xy\" }\nangle = \"5 deg\"",
                ),
            ],
        );
        refused(&make(&two), "f5", Code::Input, "not all of one body");
        let flat = with(
            block(),
            [feature(
                "f3",
                "draft",
                "faces = [{ face = \"f2:top\" }]\nneutral = { plane = \"xy\" }\nangle = \"5 deg\"",
            )],
        );
        assert!(matches!(make(&flat).status("f3"), Some(Status::Failed(_))));
    });
}

// ---- variable fillet --------------------------------------------------------------

#[test]
fn a_variable_fillet_grows_along_its_edge() {
    deep(|| {
        let of = |r: [f64; 2], start: &str| {
            let b = sound(&with(block(), []));
            let e = edge(&b, "f2:side:l1", "f2:top");
            let corner = |x: f64| {
                let all = b.named().unwrap();
                let hit = all.iter().find(|n| {
                    n.name.matches('|').count() == 2
                        && n.at
                            .is_some_and(|p| (p[0] - x).abs() < 1e-9 && p[1] == 0.0 && p[2] == 10.0)
                });
                hit.unwrap().name.clone()
            };
            let start = corner(if start == "left" { 0.0 } else { 60.0 });
            let fields = format!(
                "edges = [{{ edge = \"{e}\" }}]\nradius = \"{} mm\"\nend_radius = \"{} mm\"\nstart = {{ vertex = \"{start}\" }}",
                r[0], r[1]
            );
            sound(&with(block(), [feature("f3", "variable_fillet", &fields)]))
        };
        // The corner left by a round is (1 - pi/4) of its radius squared; the
        // radius goes evenly from one end to the other.
        let gone = |a: f64, b: f64| (1.0 - PI / 4.0) * 60.0 * (a * a + a * b + b * b) / 3.0;
        let left = of([2.0, 5.0], "left");
        near(BLOCK - volume(&left), gone(2.0, 5.0), 2e-3);
        // More is gone where the radius is large, so the middle of what is left
        // moves away from there.
        assert!(centre(&left)[0] < 30.0, "{:?}", centre(&left));
        let right = of([2.0, 5.0], "right");
        near(volume(&right), volume(&left), 1e-6);
        assert!(centre(&right)[0] > 30.0, "{:?}", centre(&right));
    });
}

// ---- thicken ----------------------------------------------------------------------

const ARC: &str = r#"
[[features]]
id = "f1"
name = "Arc"
kind = "sketch"
on = { plane = "xy" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "p2", type = "point", at = [20, 0] },
  { id = "p3", type = "point", at = [0, 20] },
  { id = "p4", type = "point", at = [-20, 20] },
  { id = "a1", type = "arc", center = "p1", start = "p2", end = "p3" },
  { id = "l2", type = "line", start = "p3", end = "p4" },
]
"#;

fn wall(curves: &[&str], more: &str) -> PartDoc {
    let curves: Vec<String> = (curves.iter())
        .map(|c| format!("{{ sketch_curve = \"f1/{c}\" }}"))
        .collect();
    doc(&[
        ARC.to_owned(),
        feature(
            "f2",
            "thicken",
            &format!(
                "curves = [{}]\nheight = \"30 mm\"\nthickness = \"2 mm\"\n{more}",
                curves.join(", ")
            ),
        ),
    ])
}

#[test]
fn curves_become_walls() {
    deep(|| {
        let ring = |a: f64, b: f64| PI / 4.0 * (b * b - a * a) * 30.0;
        let of = |curves: &[&str], more: &str| {
            let b = sound(&wall(curves, more));
            assert_eq!(b.body_reports().unwrap().len(), 1);
            b
        };
        // Counter-clockwise, its right side is the outside.
        let out = of(&["a1"], "");
        close(volume(&out), ring(20.0, 22.0));
        close(span(&out)[0][1], 22.0);
        close(span(&out)[2][1], 30.0);
        close(volume(&of(&["a1"], "side = \"left\"")), ring(18.0, 20.0));
        close(volume(&of(&["a1"], "side = \"both\"")), ring(19.0, 21.0));
        // Which side is which does not change with the way it is drawn out.
        let down = of(&["a1"], "flip = true");
        close(volume(&down), ring(20.0, 22.0));
        close(span(&down)[2][0], -30.0);
        // A line, and a line after an arc that it runs on from.
        let line = of(&["l2"], "");
        close(volume(&line), 20.0 * 2.0 * 30.0);
        close(span(&line)[1][1], 22.0);
        let both = of(&["a1", "l2"], "");
        close(volume(&both), ring(20.0, 22.0) + 1200.0);
        let turned = of(&["l2", "a1"], "");
        close(volume(&turned), ring(20.0, 22.0) + 1200.0);
    });
}

#[test]
fn the_faces_of_a_wall_keep_their_names() {
    deep(|| {
        let names = |b: &Built| {
            let n = b.names();
            for x in n.faces.iter().chain(&n.edges).chain(&n.vertices) {
                assert!(x.exact, "{}", x.name);
            }
            let mut all: Vec<String> = n.faces.into_iter().map(|f| f.name).collect();
            all.sort();
            all
        };
        let own = |curve: &str| {
            [
                format!("f2:side:{curve}"),
                format!("f2:inner(f2:side:{curve})"),
            ]
        };
        let of = |curves: &[&str], ends: [&str; 2]| {
            let mut all: Vec<String> = curves.iter().flat_map(|c| own(c)).collect();
            all.extend(ends.map(|p| format!("f2:side:{p}")));
            all.extend(["f2:start".to_owned(), "f2:end".to_owned()]);
            all.sort();
            all
        };
        let both = of(&["a1", "l2"], ["p2", "p4"]);
        for more in ["", "side = \"left\"", "side = \"both\"", "flip = true"] {
            for order in [["a1", "l2"], ["l2", "a1"]] {
                let b = sound(&wall(&order, more));
                assert_eq!(names(&b), both, "{more}");
                let at = |name: &str| {
                    let all = b.named().unwrap();
                    all.iter().find(|n| n.name == name).unwrap().at.unwrap()
                };
                // The start is where the curves are drawn, and an end is at its point.
                let far = if more.starts_with("flip") {
                    -30.0
                } else {
                    30.0
                };
                assert!(at("f2:start")[2].abs() < 1e-6, "{more}");
                close(at("f2:end")[2], far);
                assert!(at("f2:side:p2")[1].abs() < 1e-6, "{more}");
                close(at("f2:side:p4")[0], -20.0);
            }
            assert_eq!(
                names(&sound(&wall(&["a1"], more))),
                of(&["a1"], ["p2", "p3"])
            );
            assert_eq!(
                names(&sound(&wall(&["l2"], more))),
                of(&["l2"], ["p3", "p4"])
            );
        }
        // So something can be made on one.
        let mut all = wall(&["a1", "l2"], "");
        let hole = with(
            vec![],
            [
                circles("f3", "{ face = \"f2:side:l2\" }", &[[-10.0, 15.0, 2.0]]),
                feature(
                    "f4",
                    "extrude",
                    "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"",
                ),
            ],
        );
        all.features.extend(hole.features);
        let b = make(&all);
        assert_eq!(b.status("f3"), Some(&Status::Ok), "{:?}", b.status("f3"));
    });
}

#[test]
fn faces_get_a_layer() {
    deep(|| {
        let of = |faces: &str, more: &str| {
            sound(&with(
                block(),
                [feature(
                    "f3",
                    "thicken",
                    &format!("of = \"faces\"\nfaces = [{faces}]\nthickness = \"2 mm\"\n{more}"),
                )],
            ))
        };
        let top = "{ face = \"f2:top\" }";
        let own = of(top, "");
        assert_eq!(own.body_reports().unwrap().len(), 2);
        close(volume(&own), BLOCK + 4800.0);
        let on = of(top, "operation = \"add\"");
        assert_eq!(on.body_reports().unwrap().len(), 1);
        close(volume(&on), BLOCK + 4800.0);
        let cut = of(top, "operation = \"remove\"\nside = \"left\"");
        close(volume(&cut), BLOCK - 4800.0);
        // Round the edge between two of them.
        let two = of(
            &format!("{top}, {{ face = \"f2:side:l2\" }}"),
            "operation = \"add\"",
        );
        close(volume(&two), BLOCK + 40.0 * (62.0 * 12.0 - 600.0));
    });
}

// ---- offset face ------------------------------------------------------------------

#[test]
fn faces_move_out_and_in() {
    deep(|| {
        let of = |base: Vec<String>, face: &str, by: &str| {
            sound(&with(
                base,
                [feature(
                    "f9",
                    "offset_face",
                    &format!("faces = [{{ face = \"{face}\" }}]\ndistance = \"{by} mm\""),
                )],
            ))
        };
        close(volume(&of(block(), "f2:top", "3")), BLOCK * 1.3);
        close(volume(&of(block(), "f2:top", "-3")), BLOCK * 0.7);
        close(volume(&of(block(), "f2:top", "0")), BLOCK);
        let thin = of(rod(10.0, 20.0), "f2:side:c1", "-1.5");
        close(volume(&thin), PI * 8.5 * 8.5 * 20.0);
        // Out of the material is into the hole.
        let hole = of(bored(5.0, 10.0), "f4:side:c1", "1");
        close(volume(&hole), 4000.0 - PI * 16.0 * 10.0);
    });
}

// ---- thread -----------------------------------------------------------------------

/// The volume of an M6 thread's teeth, for each mm of its length: each radius
/// keeps what the groove leaves of a turn. `more` is how far the whole profile
/// lies from its own place.
fn m6(more: f64) -> f64 {
    // ISO 68-1: a sharp V of 60 degrees, cut off at a quarter of its height at
    // the minor diameter and at an eighth at the major.
    let (r, p) = (3.0, 1.0);
    let h = 3.0_f64.sqrt() / 2.0 * p;
    let minor = r - 5.0 / 8.0 * h;
    // How much of a pitch is metal at radius x.
    let metal = |x: f64| p / 8.0 + 2.0 * (r - x) * (PI / 6.0).tan();
    let steps = 4000;
    let mut all = 0.0;
    for i in 0..steps {
        let x = minor + (r - minor) * (f64::from(i) + 0.5) / f64::from(steps);
        let full = metal(x) / p;
        all += full * 2.0 * PI * (x + more) * (r - minor) / f64::from(steps);
    }
    let core = PI * (minor + more).powi(2);
    core + all
}

#[test]
fn a_rod_and_a_hole_are_threaded() {
    deep(|| {
        let on = |face: &str, more: &str| {
            feature(
                "f9",
                "thread",
                &format!("face = {{ face = \"{face}\" }}\nsize = \"M6\"\n{more}"),
            )
        };
        let bolt = sound(&with(rod(3.0, 6.0), [on("f2:side:c1", "")]));
        let loose = sound(&with(
            rod(3.0, 6.0),
            [on("f2:side:c1", "clearance = \"0.1 mm\"")],
        ));
        let nut = sound(&with(bored(2.5, 6.0), [on("f4:side:c1", "")]));
        near(volume(&bolt), 6.0 * m6(0.0), 2e-3);
        near(volume(&loose), 6.0 * m6(-0.1), 2e-3);
        near(volume(&nut), 2400.0 - 6.0 * m6(0.0), 2e-3);
        // Left-handed it is the same amount, the other way round.
        let left = sound(&with(
            rod(3.0, 6.0),
            [on("f2:side:c1", "left_handed = true")],
        ));
        near(volume(&left), volume(&bolt), 1e-6);
        let (a, b) = (centre(&bolt), centre(&left));
        assert!(
            (a[1] + b[1]).abs() < 1e-3 || (a[0] + b[0]).abs() < 1e-3,
            "{a:?} {b:?}"
        );
        // Nothing may refer to a flank.
        let names = bolt.names().faces;
        assert!(names.iter().any(|f| f.name == "f2:top" && f.exact));
        assert!(
            names
                .iter()
                .filter(|f| f.name.starts_with("f9:"))
                .all(|f| !f.exact)
        );
    });
}

#[test]
fn part_of_a_rod_is_threaded() {
    deep(|| {
        let plain = sound(&with(rod(3.0, 12.0), []));
        let of = |end: &str, more: &str| {
            let e = edge(&plain, "f2:side:c1", end);
            let fields = format!(
                "face = {{ face = \"f2:side:c1\" }}\nsize = \"M6\"\nextent = \"length\"\nlength = \"5 mm\"\nfrom = {{ edge = \"{e}\" }}\n{more}"
            );
            sound(&with(rod(3.0, 12.0), [feature("f9", "thread", &fields)]))
        };
        // The groove ends a part of a turn before the length does or after it.
        let want = 5.0 * m6(0.0) + 7.0 * PI * 9.0;
        let (top, foot) = (of("f2:top", ""), of("f2:start", ""));
        near(volume(&top), want, 1e-2);
        near(volume(&foot), want, 1e-2);
        assert!(centre(&top)[2] < 5.9 && centre(&foot)[2] > 6.1);
        let sharp = volume(&of("f2:top", "chamfer = true"));
        assert!(sharp < volume(&top) - 1.0, "{sharp}");
    });
}

#[test]
fn a_thread_that_does_not_fit_is_refused() {
    deep(|| {
        let of = |base: Vec<String>, more: &str| {
            let face = "face = { face = \"f2:side:c1\" }";
            make(&with(
                base,
                [feature("f9", "thread", &format!("{face}\n{more}"))],
            ))
        };
        let says = |b: Built, code: Code, what: &str| refused(&b, "f9", code, what);
        says(
            of(rod(4.0, 6.0), "size = \"M6\""),
            Code::Input,
            "an M6 thread goes in a rod 6 mm across, and this one is 8 mm",
        );
        says(of(rod(3.0, 6.0), "size = \"M6.3q\""), Code::Input, "M6.3q");
        for other in ["M16xPh3P1.5", "1/8-27 NPT"] {
            let b = of(rod(3.0, 6.0), &format!("size = \"{other}\""));
            says(b, Code::Unsupported, "one start");
        }
        says(
            of(rod(3.0, 61.0), "size = \"M6\""),
            Code::Unsupported,
            "it would have 61 turns, and more than 60 take",
        );
        let long = of(rod(3.0, 61.0), "size = \"M6\"");
        let hint = failure(&long, "f9").hint.clone().unwrap();
        assert!(
            hint.contains("`cosmetic`") && hint.contains("61 mm"),
            "{hint}"
        );
        assert!(long.threads.is_empty());
        // What fits nowhere fits no less for being only told of.
        says(
            of(rod(4.0, 6.0), "size = \"M6\"\nstyle = \"cosmetic\""),
            Code::Input,
            "a rod 6 mm across",
        );
        says(of(block(), "size = \"M6\""), Code::ReferenceLost, "");
    });
}

/// A cosmetic thread changes no shape and no name, at any length, and is told
/// of with the size, pitch and length it would have been cut with.
#[test]
fn a_cosmetic_thread_is_told_and_cuts_nothing() {
    deep(|| {
        let on = |face: &str, more: &str| {
            let fields = format!("face = {{ face = \"{face}\" }}\nstyle = \"cosmetic\"\n{more}");
            feature("f9", "thread", &fields)
        };
        let told = |b: &Built| b.threads["f9"].clone();
        let plain = sound(&with(rod(3.0, 60.0), []));
        let rod_of = |more: &str| sound(&with(rod(3.0, 60.0), [on("f2:side:c1", more)]));
        let long = rod_of("size = \"M6\"");
        close(volume(&long), PI * 9.0 * 60.0);
        assert_eq!(long.names().faces, plain.names().faces);
        let want = ThreadReport {
            size: "M6".into(),
            diameter: 6.0,
            pitch: 1.0,
            length: 60.0,
            internal: false,
            left_handed: false,
            modelled: false,
        };
        assert_eq!(told(&long), want);
        let e = edge(&plain, "f2:side:c1", "f2:top");
        let part = rod_of(&format!(
            "size = \"M6x0.75\"\nleft_handed = true\nextent = \"length\"\nlength = \"12 mm\"\nfrom = {{ edge = \"{e}\" }}"
        ));
        close(volume(&part), PI * 9.0 * 60.0);
        let t = told(&part);
        assert_eq!((t.pitch, t.length, t.left_handed), (0.75, 12.0, true));
        let nut = sound(&with(bored(2.5, 6.0), [on("f4:side:c1", "size = \"M6\"")]));
        close(volume(&nut), 2400.0 - PI * 2.5 * 2.5 * 6.0);
        assert!(told(&nut).internal);
        // A cut one says the same of itself.
        let cut = sound(&with(
            rod(3.0, 6.0),
            [feature(
                "f9",
                "thread",
                "face = { face = \"f2:side:c1\" }\nsize = \"M6\"",
            )],
        ));
        let want = ThreadReport {
            length: 6.0,
            modelled: true,
            ..want
        };
        assert_eq!(told(&cut), want);
    });
}

// ---- emboss -----------------------------------------------------------------------

fn text(on: &str, at: &str) -> String {
    TEXT.replace("ON", on).replace("AT", at)
}

/// The area of the letters.
fn letters() -> f64 {
    volume(&sound(&doc(&[
        text("xy", "0, 0"),
        extrude("f4", "f3", "new_body", 1.0),
    ])))
}

fn put_on(face: &str, more: &str) -> String {
    feature(
        "f5",
        "emboss",
        &format!(
            "profiles = {{ sketch = \"f3\", pick = \"material\" }}\non = {{ face = \"{face}\" }}\n{more}"
        ),
    )
}

#[test]
fn text_stands_out_of_a_face_or_is_cut_into_it() {
    deep(|| {
        let area = letters();
        assert!((40.0..200.0).contains(&area), "{area}");
        let on = |at: &str, more: &str| {
            with(
                block(),
                [
                    at_height("f4", 10.0),
                    text("f4", at),
                    put_on("f2:top", more),
                ],
            )
        };
        let raised = sound(&on("20, 10", "depth = \"0.6 mm\""));
        close(volume(&raised), BLOCK + 0.6 * area);
        close(span(&raised)[2][1], 10.6);
        let cut = sound(&on("20, 10", "effect = \"engrave\"\ndepth = \"0.6 mm\""));
        close(volume(&cut), BLOCK - 0.6 * area);
        close(span(&cut)[2][1], 10.0);
        // The last letter over the edge.
        for more in [
            "depth = \"0.6 mm\"",
            "effect = \"engrave\"\ndepth = \"0.6 mm\"",
        ] {
            let over = make(&on("37, 10", more));
            refused(&over, "f5", Code::Kernel, "lies off it");
            // A hole under a letter.
            let holed = with(
                block(),
                [
                    circles("f6", XY, &[[30.0, 14.0, 2.0]]),
                    extrude("f7", "f6", "remove", 10.0),
                    at_height("f4", 10.0),
                    text("f4", "20, 10"),
                    put_on("f2:top", more),
                ],
            );
            refused(&make(&holed), "f5", Code::Kernel, "lies off it");
        }
        // The sketch is elsewhere.
        let off = with(
            block(),
            [
                at_height("f4", 12.0),
                text("f4", "20, 10"),
                put_on("f2:top", "depth = \"0.6 mm\""),
            ],
        );
        refused(&make(&off), "f5", Code::Input, "does not lie on the face");
    });
}

#[test]
fn text_is_wrapped_around_a_rod() {
    deep(|| {
        let area = letters();
        // A plane that touches the rod at y = -25.
        let plane = feature(
            "f4",
            "plane",
            "base = { plane = \"xz\" }\noffset = \"25 mm\"",
        );
        let of = |more: &str| {
            sound(&with(
                rod(25.0, 40.0),
                [
                    plane.clone(),
                    text("f4", "-9, 15"),
                    put_on("f2:side:c1", more),
                ],
            ))
        };
        let whole = PI * 625.0 * 40.0;
        let shell = |d: f64| area * ((25.0 + d).powi(2) - 625.0).abs() / 50.0;
        near(volume(&of("depth = \"0.5 mm\"")) - whole, shell(0.5), 1e-4);
        near(
            whole - volume(&of("effect = \"engrave\"\ndepth = \"0.5 mm\"")),
            shell(-0.5),
            1e-4,
        );
        let high = with(
            rod(25.0, 40.0),
            [
                plane.clone(),
                text("f4", "-9, 36"),
                put_on("f2:side:c1", "depth = \"0.5 mm\""),
            ],
        );
        assert!(matches!(make(&high).status("f5"), Some(Status::Failed(_))));
    });
}

// ---- helix ------------------------------------------------------------------------

#[test]
fn a_helix_winds_a_region_around_an_axis() {
    deep(|| {
        let of = |more: &str| {
            sound(&doc(&[
                circles("f1", "{ plane = \"xz\" }", &[[10.0, 0.0, 1.0]]),
                feature(
                    "f2",
                    "helix",
                    &format!(
                        "profiles = {{ sketch = \"f1\", pick = \"material\" }}\naxis = {{ axis = \"z\" }}\npitch = \"4 mm\"\n{more}"
                    ),
                ),
            ]))
        };
        // Every point of the section goes round once a turn: Pappus.
        let turn = PI * 2.0 * PI * 10.0;
        let spring = of("turns = 5");
        close(volume(&spring), 5.0 * turn);
        close(span(&spring)[2][1], 21.0);
        close(span(&spring)[2][0], -1.0);
        // A quarter turn from +X goes to +Y while it climbs, as a screw does.
        let quarter = of("turns = 0.25");
        close(volume(&quarter), turn / 4.0);
        let c = centre(&quarter);
        assert!(c[1] > 1.0 && c[2] > 0.1, "{c:?}");
        let c = centre(&of("turns = 0.25\nleft_handed = true"));
        assert!(c[1] < -1.0 && c[2] > 0.1, "{c:?}");
        // Against the axis it is still a right-handed one.
        let c = centre(&of("turns = 0.25\nflip = true"));
        assert!(c[1] < -1.0 && c[2] < -0.1, "{c:?}");
    });
}

#[test]
fn a_helix_that_runs_into_itself_is_refused() {
    deep(|| {
        let of = |x: f64, axis: &str, pitch: f64| {
            make(&doc(&[
                circles("f1", "{ plane = \"xz\" }", &[[x, 0.0, 1.0]]),
                feature(
                    "f2",
                    "helix",
                    &format!(
                        "profiles = {{ sketch = \"f1\", pick = \"material\" }}\naxis = {{ axis = \"{axis}\" }}\npitch = \"{pitch} mm\"\nturns = 3"
                    ),
                ),
            ]))
        };
        refused(&of(10.0, "y", 4.0), "f2", Code::Input, "does not lie in");
        let tight = of(10.0, "z", 1.9);
        refused(&tight, "f2", Code::Input, "runs into the next one");
        let across = of(0.5, "z", 4.0);
        refused(&across, "f2", Code::Input, "the axis crosses");
        assert_eq!(of(10.0, "z", 2.1).status("f2"), Some(&Status::Ok));
    });
}

#[test]
fn a_helix_cuts_a_groove() {
    deep(|| {
        let b = sound(&with(
            rod(10.0, 30.0),
            [
                circles("f3", "{ plane = \"xz\" }", &[[10.0, 8.0, 1.0]]),
                feature(
                    "f4",
                    "helix",
                    "profiles = { sketch = \"f3\", pick = \"material\" }\naxis = { axis = \"z\" }\npitch = \"5 mm\"\nturns = 2\noperation = \"remove\"",
                ),
            ],
        ));
        // The half of the section inside the rod: the circle about its middle.
        let inside = |x: f64| 2.0 * (1.0 - (x - 10.0).powi(2)).max(0.0).sqrt() * x;
        let steps = 200_000;
        let half: f64 = (0..steps)
            .map(|i| inside(9.0 + (f64::from(i) + 0.5) / f64::from(steps)) / f64::from(steps))
            .sum();
        near(PI * 100.0 * 30.0 - volume(&b), 2.0 * 2.0 * PI * half, 1e-5);
    });
}

/// How long threads of more and more turns take.
#[test]
#[ignore = "a measurement"]
fn the_time_a_thread_takes() {
    deep(|| {
        for turns in [10, 30, 60] {
            for (name, base, face) in [
                ("rod", rod(3.0, f64::from(turns)), "f2:side:c1"),
                ("hole", bored(2.5, f64::from(turns)), "f4:side:c1"),
            ] {
                let fields =
                    format!("face = {{ face = \"{face}\" }}\nsize = \"M6\"\nchamfer = true");
                let from = std::time::Instant::now();
                let b = make(&with(base, [feature("f9", "thread", &fields)]));
                println!(
                    "{name} {turns} turns: {:.1?} {:?}",
                    from.elapsed(),
                    b.status("f9")
                );
            }
        }
    });
}

/// A text in `font`, 10 mm tall and 1 mm thick, with `files` of the project.
fn sign(font: &str, words: &str, more: &str, files: &[(&str, &[u8])]) -> Built {
    let text = TEXT
        .replace("ON", "xy")
        .replace("AT", "0, 0")
        .replace("Liberation Sans", font)
        .replace("RW8", words)
        .replace("height = \"8 mm\"", &format!("height = \"10 mm\"{more}"));
    let d = doc(&[text, extrude("f4", "f3", "new_body", 1.0)]);
    let digest = |file: &[u8]| format!("d{}-{}", file.len(), file[file.len() / 2]);
    let all: Vec<_> = files.iter().map(|(_, f)| (digest(f), *f)).collect();
    fonts::keep(all.iter().map(|(d, f)| (d.as_str(), *f)));
    let given = Given {
        fonts: files
            .iter()
            .map(|(n, f)| ((*n).to_owned(), digest(f)))
            .collect(),
        ..Given::default()
    };
    build_with(&d, &values::resolve(&d, &[]).unwrap(), given, &|| 0.0)
}

/// A font of the project is used from its file, another font than the shipped
/// one gives other letters, and nothing is taken from the computer: no font by
/// its name or path, and no letter that the font does not have.
#[test]
fn a_text_is_set_in_a_font_file_of_the_project() {
    deep(|| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../");
        let read = |p: &str| std::fs::read(format!("{root}{p}")).unwrap();
        let inter = read("crates/rw-cli/assets/fonts/Inter-Regular.ttf");
        let shipped = read(
            "third_party/solidcraft/src/crates/sketch/assets/fonts/liberation-sans/LiberationSans-Regular.ttf",
        );
        let files: [(&str, &[u8]); 3] = [
            ("lib/fonts/Inter.ttf", &inter),
            ("lib/fonts/Copy.ttf", &shipped),
            ("lib/fonts/None.ttf", b"no font at all"),
        ];
        let of = |font: &str| {
            let b = sign(font, "RW8", "", &files);
            all_ok(&b);
            volume(&b)
        };
        let own = of("Liberation Sans");
        // The same letters under another name.
        close(of("lib/fonts/Copy.ttf"), own);
        let other = of("lib/fonts/Inter.ttf");
        assert!((other - own).abs() > 0.5, "{other} {own}");

        let says = |font: &str, words: &str, more: &str, what: &str, hint: &str| {
            let b = sign(font, words, more, &files);
            refused(&b, "f3", Code::Input, what);
            let said = failure(&b, "f3").hint.clone().unwrap_or_default();
            assert!(said.contains(hint), "{said}");
        };
        let installed = "installed on a computer are not used";
        says("Helvetica", "A", "", installed, "`lib/fonts/Helvetica.ttf`");
        for path in [
            "/System/Library/Fonts/Helvetica.ttc",
            "/usr/share/fonts/a.ttf",
            "fonts/b.otf",
        ] {
            says(path, "A", "", "not one of the project's", "lib/fonts/");
        }
        says("lib/fonts/None.ttf", "A", "", "TrueType", "");
        let bold = ", bold = true";
        for font in ["Liberation Sans", "lib/fonts/Inter.ttf"] {
            says(font, "A", bold, "no bold letters", "bold file");
        }
        for font in ["Liberation Sans", "lib/fonts/Inter.ttf"] {
            says(
                font,
                "A\u{6f22}A",
                "",
                "no letter for `\u{6f22}`",
                "other letters",
            );
        }
    });
}
