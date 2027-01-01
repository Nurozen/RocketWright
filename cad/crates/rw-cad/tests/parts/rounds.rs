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
