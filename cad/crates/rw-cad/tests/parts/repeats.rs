//! Features and bodies that are repeated: copies that go as far as the original
//! was told to, features that left nothing to repeat, and things named twice.

use std::f64::consts::PI;

use rw_cad::Code;

use super::*;

#[test]
fn a_feature_that_left_nothing_is_repeated_as_nothing() {
    deep(|| {
        let bore = PI * 1.25 * 1.25 * 10.0;
        let cut = || {
            vec![
                circles("f3", XY, &[[10.0, 10.0, 1.25]]),
                extrude("f4", "f3", "remove", 10.0),
            ]
        };
        let row = |id: &str, count: u32, of: &str| {
            feature(
                id,
                "linear_pattern",
                &format!(
                    "features = [{of}]\ndirection = {{ axis = \"x\" }}\ncount = {count}\nspacing = \"10 mm\""
                ),
            )
        };
        let mirror = |of: &str| {
            feature(
                "f7",
                "mirror",
                &format!("features = [{of}]\nplane = {{ plane = \"f6\" }}"),
            )
        };
        let middle = feature(
            "f6",
            "plane",
            "base = { plane = \"xz\" }\noffset = \"-20 mm\"",
        );
        let both = "{ feature = \"f4\" }, { feature = \"f5\" }";
        let holes = |more: Vec<String>| {
            let b = sound(&with(block(), cut().into_iter().chain(more)));
            (BLOCK - volume(&b)) / bore
        };
        // A row of one is no copy, and a mirror of it and the cut mirrors the cut.
        for (count, want) in [(2, 4.0), (1, 2.0)] {
            let all = vec![
                row("f5", count, "{ feature = \"f4\" }"),
                middle.clone(),
                mirror(both),
            ];
            close(holes(all), want);
        }
        let alone = vec![
            row("f5", 1, "{ feature = \"f4\" }"),
            middle.clone(),
            mirror("{ feature = \"f5\" }"),
        ];
        close(holes(alone), 1.0);
        // A tapped hole whose thread is only told of.
        let tap = feature(
            "f5",
            "thread",
            "face = { face = \"f4:side:c1\" }\nsize = \"M3\"\nstyle = \"cosmetic\"",
        );
        close(holes(vec![tap, row("f8", 3, both)]), 3.0);
        // A face that is moved by nothing, and a body.
        let still = "faces = [{ face = \"f4:side:c1\" }]\ndistance = \"0 mm\"";
        let still = feature("f5", "offset_face", still);
        close(holes(vec![still, row("f8", 3, both)]), 3.0);
        let still = feature("f5", "transform", "bodies = [{ body = \"f2\" }]");
        close(holes(vec![still, row("f8", 3, both)]), 3.0);
        // A sketch is no solid, and is called by its own name.
        let b = make(&with(
            block(),
            cut()
                .into_iter()
                .chain([row("f8", 3, "{ feature = \"f3\" }")]),
        ));
        let e = failure(&b, "f8");
        assert!(e.message.contains("`f3` makes no solid"), "{e:?}");
    });
}

#[test]
fn a_body_named_twice_is_one_body() {
    deep(|| {
        let of = |more: String| {
            make(&with(
                block(),
                [
                    rect("f3", XY, [100.0, 0.0, 110.0, 10.0]),
                    extrude("f4", "f3", "new_body", 10.0),
                    more,
                ],
            ))
        };
        let twice = "bodies = [{ body = \"f4\" }, { body = \"f4\" }]";
        let b = of(feature(
            "f5",
            "transform",
            &format!("{twice}\ny = \"30 mm\"\ncopy = true"),
        ));
        all_ok(&b);
        assert_eq!(b.bodies(), ["f2", "f4", "f5"]);
        close(volume(&b), BLOCK + 2000.0);
        let b = of(feature("f5", "delete_body", twice));
        all_ok(&b);
        assert_eq!(b.bodies(), ["f2"]);
        let b = of(feature(
            "f5",
            "linear_pattern",
            &format!(
                "of = \"bodies\"\n{twice}\ndirection = {{ axis = \"y\" }}\ncount = 2\nspacing = \"30 mm\""
            ),
        ));
        all_ok(&b);
        close(volume(&b), BLOCK + 2000.0);
        // As a tool, kept or not.
        let b = of(feature(
            "f5",
            "boolean",
            "operation = \"subtract\"\ntarget = { body = \"f2\" }\ntools = [{ body = \"f4\" }, { body = \"f4\" }]\nkeep_tools = true",
        ));
        let e = failure(&b, "f5");
        assert_ne!(e.code, Code::NotTrusted, "{e:?}");
    });
}
