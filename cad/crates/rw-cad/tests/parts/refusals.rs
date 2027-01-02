//! Input that must come back as a coded refusal, never a wrong solid or a
//! crash.

use rw_cad::Code;

use super::*;

fn code(more: impl IntoIterator<Item = String>, id: &str) -> Code {
    let b = make(&with(block(), more));
    assert_eq!(b.status("f2"), Some(&Status::Ok));
    close(volume(&b), BLOCK);
    failure(&b, id).code
}

#[test]
fn rounds_and_cuts_that_cannot_be_made() {
    deep(|| {
        let base = sound(&doc(&block()));
        let e = edge(&base, "f2:side:l1", "f2:side:l2");
        let round = |r: f64| {
            feature(
                "f3",
                "fillet",
                &format!("edges = [{{ edge = \"{e}\" }}]\nradius = \"{r} mm\""),
            )
        };
        assert_eq!(code([round(500.0)], "f3"), Code::Kernel);
        // The size it offers instead builds.
        let refused = make(&with(block(), [round(500.0)]));
        let hint = failure(&refused, "f3").hint.clone().unwrap();
        let fits = hint
            .strip_prefix("it builds with a radius of ")
            .and_then(|h| h.strip_suffix(" mm"))
            .and_then(|r| r.parse::<f64>().ok());
        let fits = fits.unwrap_or_else(|| panic!("{hint}"));
        assert!((20.0..500.0).contains(&fits), "{hint}");
        sound(&with(block(), [round(fits)]));
        // Off to the side of everything.
        let away = rect("f3", XY, [100.0, 0.0, 110.0, 10.0]);
        for operation in ["remove", "intersect", "add"] {
            let c = code([away.clone(), extrude("f4", "f3", operation, 5.0)], "f4");
            assert!(
                matches!(c, Code::Kernel | Code::Input | Code::Warning),
                "{operation}: {c:?}"
            );
        }
        // A cut that takes the whole body.
        let all = rect("f3", XY, [-1.0, -1.0, 61.0, 41.0]);
        let c = code([all, extrude("f4", "f3", "remove", 20.0)], "f4");
        assert!(
            matches!(c, Code::Kernel | Code::Input | Code::Warning),
            "{c:?}"
        );
    });
}

#[test]
fn bad_numbers_and_missing_features() {
    deep(|| {
        // An expression can come to a number the field does not allow.
        let mut d = with(block(), []);
        let set = |d: &PartDoc, v: Option<f64>| {
            let mut values = values::resolve(d, &[]).unwrap();
            match v {
                Some(v) => values.insert("/features/1/distance".into(), v),
                None => values.remove("/features/1/distance"),
            };
            build(d, &values, &|| 0.0)
        };
        for v in [
            Some(0.0),
            Some(-4.0),
            Some(f64::NAN),
            Some(f64::INFINITY),
            Some(1e9),
            None,
        ] {
            assert_eq!(failure(&set(&d, v), "f2").code, Code::Value, "{v:?}");
        }
        d.features[1].suppressed = true;
        d.features.extend(
            doc(&[feature(
                "f9",
                "mirror",
                "features = [{ feature = \"f2\" }]\nplane = { plane = \"yz\" }",
            )])
            .features,
        );
        let b = make(&d);
        assert_eq!(failure(&b, "f9").code, Code::Depends);
        assert!(failure(&b, "f9").message.contains("suppressed"));
        assert!(b.bodies().is_empty());
        assert!(b.step("Nothing").is_err());
    });
}

#[test]
fn sketches_that_do_not_close() {
    deep(|| {
        let open = rect("f3", XY, [10.0, 10.0, 20.0, 20.0]).replace(
            "  { id = \"l4\", type = \"line\", start = \"p4\", end = \"p1\" },\n",
            "",
        );
        let c = code([open, extrude("f4", "f3", "remove", 5.0)], "f4");
        assert!(
            matches!(c, Code::Kernel | Code::Input | Code::Warning),
            "{c:?}"
        );
        // Two lines that cross each other.
        let bow = rect("f3", XY, [10.0, 10.0, 20.0, 20.0])
            .replace(
                "start = \"p2\", end = \"p3\"",
                "start = \"p2\", end = \"p4\"",
            )
            .replace(
                "start = \"p3\", end = \"p4\"",
                "start = \"p4\", end = \"p3\"",
            )
            .replace(
                "start = \"p4\", end = \"p1\"",
                "start = \"p3\", end = \"p1\"",
            );
        let b = make(&with(block(), [bow, extrude("f4", "f3", "remove", 20.0)]));
        // Either is honest: a refusal, or both triangles.
        if b.status("f4") == Some(&Status::Ok) {
            close(volume(&b), BLOCK - 50.0 * 10.0);
        }
    });
}

#[test]
fn what_is_not_there_yet_says_so() {
    deep(|| {
        let turned = feature(
            "f3",
            "circular_pattern",
            "of = \"bodies\"\nbodies = [{ body = \"f2\" }]\naxis = { axis = \"z\" }\ncount = 2\nturn_copies = false",
        );
        assert_eq!(code([turned], "f3"), Code::Unsupported);
        let rocket = feature(
            "f3",
            "boolean",
            "target = { body = \"f2\" }\ntools = [{ component = \"tube\" }]",
        );
        assert_eq!(code([rocket], "f3"), Code::Unsupported);
    });
}
