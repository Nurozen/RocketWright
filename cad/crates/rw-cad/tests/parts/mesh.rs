//! The triangles of files and of the screen: closed, right to the tolerance and
//! no more of them than that takes.

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

use rw_part::mesh::MeshFile;

use super::*;

/// A closed outline of lines and arcs through `corners`: `arcs` has the centre
/// of each arc with the corners it runs between, counter-clockwise; what is
/// left is lines.
fn outline(corners: &[[f64; 2]], arcs: &[([f64; 2], usize, usize)]) -> String {
    let mut out = "\n[[features]]\nid = \"f1\"\nname = \"Outline\"\nkind = \"sketch\"\non = { plane = \"xy\" }\nentities = [\n".to_owned();
    for (i, [x, y]) in (1..).zip(corners) {
        out += &format!("  {{ id = \"p{i}\", type = \"point\", at = [{x:?}, {y:?}] }},\n");
    }
    for (k, ([x, y], a, b)) in (1..).zip(arcs) {
        let [a, b] = [a + 1, b + 1];
        out += &format!("  {{ id = \"q{k}\", type = \"point\", at = [{x:?}, {y:?}] }},\n");
        out += &format!(
            "  {{ id = \"a{k}\", type = \"arc\", center = \"q{k}\", start = \"p{a}\", end = \"p{b}\" }},\n"
        );
    }
    for i in 0..corners.len() {
        let j = (i + 1) % corners.len();
        // Two corners have a line and an arc between them.
        let is_arc = |a: usize, b: usize| [a, b] == [i, j] || [b, a] == [i, j];
        let is_arc = arcs.iter().any(|(_, a, b)| is_arc(*a, *b));
        if !is_arc || (corners.len() == 2 && i == 0) {
            out += &format!(
                "  {{ id = \"l{0}\", type = \"line\", start = \"p{0}\", end = \"p{1}\" }},\n",
                i + 1,
                j + 1
            );
        }
    }
    out + "]\n"
}

/// The outline turned about the part's x axis.
fn turned(corners: &[[f64; 2]], arcs: &[([f64; 2], usize, usize)], more: &str) -> Vec<String> {
    vec![outline(corners, arcs), revolve(more)]
}

fn revolve(more: &str) -> String {
    let what = "profiles = { sketch = \"f1\", pick = \"material\" }\naxis = { axis = \"x\" }\n";
    feature("f2", "revolve", &format!("{what}{more}"))
}

/// A round bar or hole along z through all of the part, from `z` = -50 to 50.
fn bar(n: usize, operation: &str, at: [f64; 3]) -> Vec<String> {
    let low = format!("f{}", n + 1);
    vec![
        feature(
            &format!("f{n}"),
            "plane",
            "base = { plane = \"xy\" }\noffset = \"-50 mm\"",
        ),
        circles(&low, &format!("{{ plane = \"f{n}\" }}"), &[at]),
        extrude(&format!("f{}", n + 2), &low, operation, 100.0),
    ]
}

/// The mesh of the one body, with everything about it that must hold.
pub fn checked(what: &str, built: &Built, chord: f64) -> MeshFile {
    let mut meshes = built.meshes(chord).unwrap();
    assert_eq!(meshes.len(), 1, "{what}");
    let m = meshes.remove(0).1;
    let bits = |i: u32| m.positions[i as usize].map(|c| (c + 0.0).to_bits());
    let mut ways: HashMap<_, i32> = HashMap::new();
    let mut six = 0.0;
    for t in &m.triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *ways.entry((bits(a), bits(b))).or_default() += 1;
        }
        let [a, b, c] = t.map(|i| m.positions[i as usize].map(f64::from));
        six += a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
    }
    let open = (ways.iter()).filter(|((a, b), n)| **n != 1 || ways.get(&(*b, *a)) != Some(&1));
    assert_eq!(open.count(), 0, "{what} at {chord} is not closed");
    let off = six / 6.0 / volume(built) - 1.0;
    println!(
        "{what} at {chord}: {} triangles, volume {:+.4} %",
        m.triangles.len(),
        off * 100.0
    );
    assert!(
        off.abs() < 1e-3 * (chord / 0.02).max(1.0),
        "{what} at {chord}: {off}"
    );
    let b = &built.body_reports().unwrap()[0];
    for i in 0..3 {
        let of = m.positions.iter().map(|p| f64::from(p[i]));
        let (low, high) = of.fold((f64::MAX, f64::MIN), |(l, h), c| (l.min(c), h.max(c)));
        let size = (b.min[i] - low).abs().max((b.max[i] - high).abs());
        assert!(
            size < 0.05_f64.max(chord),
            "{what} at {chord}: {size} on axis {i}"
        );
    }
    m
}

/// A cylinder's facets run from end to end, whatever is cut into the rest of
/// the part, and all are as wide as each other.
#[test]
fn a_cylinder_is_divided_round_and_never_along() {
    deep(|| {
        let mut parts = vec![circles("f1", XY, &[[0.0, 0.0, 20.0], [0.0, 0.0, 17.5]])];
        parts.push(extrude("f2", "f1", "new_body", 200.0));
        let tube = sound(&doc(&parts));
        let plain = checked("a tube", &tube, 0.02);
        // Two rims inside and two outside; a facet has two triangles, and so
        // has each step of a rim on the end face it runs round.
        let around: Vec<usize> = plain.edges.iter().map(|e| e.points.len() - 1).collect();
        assert_eq!(plain.triangles.len(), 2 * around.iter().sum::<usize>());
        assert!(around.iter().all(|n| (60..120).contains(n)), "{around:?}");
        // Four holes across the wall: the facets beside them stay whole.
        parts.extend(circles_across());
        let holed = checked("a tube with holes", &sound(&doc(&parts)), 0.02);
        assert!(holed.triangles.len() < 2_000, "{}", holed.triangles.len());
        for e in &holed.edges {
            even(&e.points);
        }
    });
}

fn circles_across() -> [String; 2] {
    let two = "{ plane = \"xz\" }";
    [
        circles("f3", two, &[[0.0, 40.0, 1.5], [0.0, 160.0, 1.5]]),
        feature(
            "f4",
            "extrude",
            "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"\nboth_sides = true",
        ),
    ]
}

/// The steps along an edge are as long as each other, to the rounding of the
/// file; a straight edge is one step.
#[track_caller]
fn even(points: &[[f32; 3]]) {
    let step = |w: &[[f32; 3]]| {
        let of = |i: usize| f64::from(w[0][i] - w[1][i]).powi(2);
        (of(0) + of(1) + of(2)).sqrt()
    };
    let steps: Vec<f64> = points.windows(2).map(step).collect();
    let least = steps.iter().copied().fold(f64::MAX, f64::min);
    let most = steps.iter().copied().fold(0.0, f64::max);
    assert!(most - least < 0.02 * most + 1e-4, "{steps:?}");
}

#[test]
fn small_holes_get_even_facets() {
    deep(|| {
        let mut parts = block();
        parts.push(circles("f3", XY, &[[20.0, 20.0, 1.1], [40.0, 20.0, 3.0]]));
        parts.push(feature(
            "f4",
            "extrude",
            "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"",
        ));
        let m = checked("a block with two holes", &sound(&doc(&parts)), 0.02);
        for e in &m.edges {
            even(&e.points);
        }
        let round = m.edges.iter().filter(|e| e.points.len() > 2);
        assert_eq!(round.clone().count(), 4);
        for e in round {
            // Quarters of the circle fall on corners.
            assert!((e.points.len() - 1).is_multiple_of(4), "{}", e.points.len());
        }
    });
}

/// Every surface that is known by its numbers, in the ways a part can be cut
/// from it, with the most triangles each may take at 0.02 mm.
#[test]
fn round_shapes_close_and_hold_their_volume() {
    deep(|| {
        let ball = || turned(&[[10.0, 0.0], [-10.0, 0.0]], &[([0.0; 2], 0, 1)], "");
        let ring = |more: &str| {
            let at = circles("f1", XY, &[[0.0, 20.0, 5.0]]);
            vec![at, revolve(more)]
        };
        let nose = [[0.0, 0.0], [60.0, 0.0], [0.0, 15.0]];
        let bulge = [([0.0, -112.5], 1, 2)];
        let quarter = "extent = \"partial\"\nangle = \"90 deg\"";
        let most = "extent = \"partial\"\nangle = \"300 deg\"";
        let cone = [[0.0, 0.0], [30.0, 0.0], [0.0, 10.0]];
        let two = |a: Vec<String>, b: Vec<String>| a.into_iter().chain(b).collect::<Vec<_>>();
        let bar_10 = || {
            vec![
                circles("f1", XY, &[[0.0, 0.0, 10.0]]),
                extrude("f2", "f1", "new_body", 40.0),
            ]
        };
        let across = |r: f64| {
            vec![
                feature(
                    "f3",
                    "plane",
                    "base = { plane = \"xz\" }\noffset = \"-30 mm\"",
                ),
                circles("f4", "{ plane = \"f3\" }", &[[0.0, 20.0, r]]),
                extrude("f5", "f4", "add", 60.0),
            ]
        };
        for (what, parts, limit) in [
            ("a cone", turned(&cone, &[], ""), Some(400)),
            ("a third of a cone", turned(&cone, &[], quarter), Some(150)),
            (
                "a cone's foot",
                turned(
                    &[[0.0, 0.0], [15.0, 0.0], [15.0, 5.0], [0.0, 10.0]],
                    &[],
                    "",
                ),
                Some(600),
            ),
            ("a ball", ball(), Some(22_000)),
            (
                "a ball with a flat",
                turned(
                    &[[-8.0, 0.0], [10.0, 0.0], [-8.0, 6.0]],
                    &[([0.0; 2], 1, 2)],
                    "",
                ),
                Some(22_000),
            ),
            (
                "a slice of a ball",
                turned(&[[10.0, 0.0], [-10.0, 0.0]], &[([0.0; 2], 0, 1)], quarter),
                Some(12_000),
            ),
            (
                "a ball with a hole",
                two(ball(), bar(3, "remove", [2.0, 1.0, 3.0])),
                Some(25_000),
            ),
            ("a nose", turned(&nose, &bulge, ""), Some(12_000)),
            (
                "a slice of a nose",
                turned(&nose, &bulge, quarter),
                Some(6_000),
            ),
            (
                "a nose with a hole",
                two(
                    turned(&nose, &bulge, ""),
                    bar(3, "remove", [20.0, 0.0, 2.0]),
                ),
                Some(15_000),
            ),
            ("a ring", ring(""), Some(60_000)),
            ("a pipe's bend", ring(quarter), Some(16_000)),
            ("a long bend", ring(most), None),
            (
                "a ring with a hole",
                two(ring(""), bar(3, "remove", [0.0, 20.0, 2.0])),
                None,
            ),
            (
                "equal bars across",
                two(bar_10(), across(10.0)),
                Some(2_500),
            ),
            ("bars across", two(bar_10(), across(6.0)), Some(2_500)),
        ] {
            let built = sound(&doc(&parts));
            checked(what, &built, 0.1);
            // The largest take long on the unoptimised kernel of these tests.
            if let Some(limit) = limit {
                let m = checked(what, &built, 0.02);
                assert!(m.triangles.len() < limit, "{what}: {}", m.triangles.len());
            }
        }
        close(volume(&sound(&doc(&ring("")))), TAU * PI * 20.0 * 25.0);
    });
}

/// Rounded edges, which are parts of cylinders, balls and rings, and one the
/// kernel has only as a spline.
#[test]
fn rounded_edges_close_and_hold_their_volume() {
    deep(|| {
        let b = sound(&with(block(), []));
        let round = |edges: &[String], r: f64| {
            let edges = edges.iter().map(|e| format!("{{ edge = \"{e}\" }}"));
            let edges = edges.collect::<Vec<_>>().join(", ");
            feature(
                "f9",
                "fillet",
                &format!("edges = [{edges}]\nradius = \"{r} mm\""),
            )
        };
        let side = |n: u32| format!("f2:side:l{n}");
        let corner = [
            edge(&b, &side(1), &side(2)),
            edge(&b, &side(1), "f2:top"),
            edge(&b, &side(2), "f2:top"),
        ];
        let m = checked(
            "a round corner",
            &sound(&with(block(), [round(&corner, 3.0)])),
            0.02,
        );
        assert!(m.triangles.len() < 1_000, "{}", m.triangles.len());

        let bar = vec![
            circles("f1", XY, &[[0.0, 0.0, 20.0]]),
            extrude("f2", "f1", "new_body", 60.0),
        ];
        let rim = edge(&sound(&doc(&bar)), "f2:side:c1", "f2:top");
        let m = checked(
            "a round rim",
            &sound(&with(bar, [round(&[rim], 4.0)])),
            0.02,
        );
        assert!(m.triangles.len() < 5_000, "{}", m.triangles.len());

        // Where a bar stands on a round bar the fillet has no numbers of its own.
        let cross = vec![
            circles("f1", XY, &[[0.0, 0.0, 10.0]]),
            extrude("f2", "f1", "new_body", 40.0),
            circles("f3", "{ plane = \"xz\" }", &[[0.0, 20.0, 5.0]]),
            extrude("f4", "f3", "add", 30.0),
        ];
        let foot = edge(&sound(&doc(&cross)), "f2:side:c1", "f4:side:c1");
        let built = sound(&with(cross, [round(&[foot], 2.0)]));
        checked("a round foot", &built, 0.02);
    });
}
