//! Draft, variable fillet, thicken, offset face, thread, emboss and helix, each
//! against a volume or a position worked out by hand.

use rw_cad::Code;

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
