//! The triangles of files and of the screen: closed, right to the tolerance and
//! no more of them than that takes.

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

use rw_cad::vector::{add, cross, dot, len, sub};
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
        assert!(holed.triangles.len() < 1_100, "{}", holed.triangles.len());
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
            ("a cone", turned(&cone, &[], ""), 200),
            ("a third of a cone", turned(&cone, &[], quarter), 60),
            (
                "a cone's foot",
                turned(
                    &[[0.0, 0.0], [15.0, 0.0], [15.0, 5.0], [0.0, 10.0]],
                    &[],
                    "",
                ),
                400,
            ),
            ("a ball", ball(), 3500),
            (
                "a ball with a flat",
                turned(
                    &[[-8.0, 0.0], [10.0, 0.0], [-8.0, 6.0]],
                    &[([0.0; 2], 1, 2)],
                    "",
                ),
                3000,
            ),
            (
                "a slice of a ball",
                turned(&[[10.0, 0.0], [-10.0, 0.0]], &[([0.0; 2], 0, 1)], quarter),
                1200,
            ),
            (
                "a ball with a hole",
                two(ball(), bar(3, "remove", [2.0, 1.0, 3.0])),
                3300,
            ),
            ("a nose", turned(&nose, &bulge, ""), 3000),
            ("a slice of a nose", turned(&nose, &bulge, quarter), 1000),
            (
                "a nose with a hole",
                two(
                    turned(&nose, &bulge, ""),
                    bar(3, "remove", [20.0, 0.0, 2.0]),
                ),
                3200,
            ),
            ("a ring", ring(""), 12_000),
            ("a pipe's bend", ring(quarter), 3300),
            ("a long bend", ring(most), 10_000),
            (
                "a ring with a hole",
                two(ring(""), bar(3, "remove", [0.0, 20.0, 2.0])),
                12_000,
            ),
            ("equal bars across", two(bar_10(), across(10.0)), 1200),
            ("bars across", two(bar_10(), across(6.0)), 1200),
        ] {
            let built = sound(&doc(&parts));
            let coarse = checked(what, &built, 0.1).triangles.len();
            let n = checked(what, &built, 0.02).triangles.len();
            assert!(n < limit && coarse < n / 2, "{what}: {coarse} and {n}");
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
        assert!(m.triangles.len() < 300, "{}", m.triangles.len());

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
        assert!(m.triangles.len() < 2_400, "{}", m.triangles.len());

        // Where a bar stands on a round bar the fillet has no numbers of its own.
        let cross = vec![
            circles("f1", XY, &[[0.0, 0.0, 10.0]]),
            extrude("f2", "f1", "new_body", 40.0),
            circles("f3", "{ plane = \"xz\" }", &[[0.0, 20.0, 5.0]]),
            extrude("f4", "f3", "add", 30.0),
        ];
        let foot = edge(&sound(&doc(&cross)), "f2:side:c1", "f4:side:c1");
        let built = sound(&with(cross, [round(&[foot], 2.0)]));
        let m = checked("a round foot", &built, 0.02);
        assert!(m.triangles.len() < 1_800, "{}", m.triangles.len());
    });
}

/// A sketch `f3` on a plane `f2`, `up` mm over the first.
fn above(up: f64, drawn: impl Fn(&str, &str) -> String) -> [String; 2] {
    let plane = format!("base = {{ plane = \"xy\" }}\noffset = \"{up} mm\"");
    [
        feature("f2", "plane", &plane),
        drawn("f3", "{ plane = \"f2\" }"),
    ]
}

fn loft(id: &str, sections: &[&str]) -> String {
    let all = sections.iter().map(|s| format!("{{ sketch = \"{s}\" }}"));
    let all = all.collect::<Vec<_>>().join(", ");
    feature(id, "loft", &format!("sections = [{all}]"))
}

/// How far the middles of the triangles and of their sides are from a surface.
fn farthest(m: &MeshFile, off: impl Fn([f64; 3]) -> Option<f64>) -> f64 {
    let mut far = 0.0_f64;
    for t in &m.triangles {
        let at = t.map(|i| m.positions[i as usize].map(f64::from));
        for w in [[3, 3, 0], [0, 3, 3], [3, 0, 3], [2, 2, 2]] {
            let all: i32 = w.iter().sum();
            let p = [0, 1, 2].map(|k| {
                let sum: f64 = (0..3).map(|i| f64::from(w[i]) * at[i][k]).sum();
                sum / f64::from(all)
            });
            far = off(p).map_or(far, |d| far.max(d.abs()));
        }
    }
    far
}

/// A loft between two circles is a cone, though the kernel says a spline: it
/// is cut like one, with facets from rim to rim.
#[test]
fn a_cone_is_cut_as_one_whatever_made_it() {
    deep(|| {
        let mut parts = vec![circles("f1", XY, &[[0.0, 0.0, 15.0]])];
        parts.extend(above(40.0, |id, on| circles(id, on, &[[0.0, 0.0, 8.0]])));
        parts.push(loft("f4", &["f1", "f3"]));
        let lofted = checked("a lofted cone", &sound(&doc(&parts)), 0.02);
        let around: Vec<usize> = lofted.edges.iter().map(|e| e.points.len() - 1).collect();
        assert_eq!(around.len(), 2);
        assert_eq!(around[0], around[1]);
        assert_eq!(lofted.triangles.len(), 4 * around[0] - 4);
        assert!(around[0] < 100, "{around:?}");
        for e in &lofted.edges {
            even(&e.points);
        }
        let foot = [[0.0, 0.0], [40.0, 0.0], [40.0, 8.0], [0.0, 15.0]];
        let turned = checked("a turned cone", &sound(&doc(&turned(&foot, &[], ""))), 0.02);
        assert_eq!(turned.triangles.len(), lofted.triangles.len());
    });
}

/// A pipe's bend is a ring wherever it comes from: as many triangles as the
/// tolerance asks for and none farther off than it says.
#[test]
fn a_swept_bend_follows_the_tolerance() {
    deep(|| {
        let path = "\n[[features]]\nid = \"f2\"\nname = \"Path\"\nkind = \"sketch\"\non = { plane = \"xy\" }\nentities = [\n  { id = \"p1\", type = \"point\", at = [0, 0] },\n  { id = \"p2\", type = \"point\", at = [30, 0] },\n  { id = \"p3\", type = \"point\", at = [30, 12] },\n  { id = \"p4\", type = \"point\", at = [42, 12] },\n  { id = \"p5\", type = \"point\", at = [42, 40] },\n  { id = \"l1\", type = \"line\", start = \"p1\", end = \"p2\" },\n  { id = \"a1\", type = \"arc\", center = \"p3\", start = \"p2\", end = \"p4\" },\n  { id = \"l2\", type = \"line\", start = \"p4\", end = \"p5\" },\n]\n";
        let sweep = "profiles = { sketch = \"f1\", pick = \"material\" }\npath = [{ sketch_curve = \"f2/l1\" }, { sketch_curve = \"f2/a1\" }, { sketch_curve = \"f2/l2\" }]";
        let rod = sound(&doc(&[
            circles("f1", "{ plane = \"yz\" }", &[[0.0, 0.0, 5.0]]),
            path.to_owned(),
            feature("f3", "sweep", sweep),
        ]));
        let ring = |[x, y, z]: [f64; 3]| {
            let (x, y) = (x - 30.0, 12.0 - y);
            let bend = x > 0.0 && y > 0.0;
            bend.then(|| (x.hypot(y) - 12.0).hypot(z) - 5.0)
        };
        let mut before = 0;
        for (chord, most) in [(0.1, 800), (0.02, 3_000), (0.005, 9_500)] {
            let m = checked("a bent rod", &rod, chord);
            let n = m.triangles.len();
            assert!(n < most && n > 2 * before, "{n} at {chord}");
            let far = farthest(&m, ring);
            assert!(far < 1.02 * chord, "{far} at {chord}");
            before = n;
        }
    });
}

/// Surfaces that are nothing but splines take the triangles they need too: few
/// along what is straight, more where it is round, more for a finer mesh.
#[test]
fn spline_surfaces_follow_the_tolerance() {
    deep(|| {
        let mut round = vec![rect("f1", XY, [-10.0, -10.0, 10.0, 10.0])];
        round.extend(above(25.0, |id, on| circles(id, on, &[[0.0, 0.0, 8.0]])));
        round.push(loft("f4", &["f1", "f3"]));

        let mut barrel = vec![circles("f1", XY, &[[0.0, 0.0, 10.0]])];
        barrel.extend(above(20.0, |id, on| circles(id, on, &[[0.0, 0.0, 14.0]])));
        let top = "base = { plane = \"xy\" }\noffset = \"40 mm\"";
        barrel.push(feature("f4", "plane", top));
        barrel.push(circles("f5", "{ plane = \"f4\" }", &[[0.0, 0.0, 9.0]]));
        barrel.push(loft("f6", &["f1", "f3", "f5"]));

        let wing = [
            [0.0, 0.0],
            [5.0, 2.4],
            [20.0, 3.0],
            [40.0, 1.6],
            [60.0, 0.0],
            [40.0, -1.0],
            [20.0, -1.6],
            [5.0, -1.5],
        ];
        let mut outline = circles("f1", XY, &wing.map(|[x, y]| [x, y, 0.0]));
        outline.truncate(outline.len() - 2);
        outline += "  { id = \"b1\", type = \"spline\", through = [\"p1\", \"p2\", \"p3\", \"p4\", \"p5\", \"p6\", \"p7\", \"p8\"], closed = true },\n]\n";
        let wing = vec![outline, extrude("f2", "f1", "new_body", 80.0)];

        for (what, parts, most) in [
            ("a square to a circle", round, [1_000, 3_600]),
            ("a barrel", barrel, [3_600, 14_000]),
            ("a wing", wing, [350, 450]),
        ] {
            let built = sound(&doc(&parts));
            let [m, fine] = [0.02, 0.005].map(|c| checked(what, &built, c));
            let n = [m.triangles.len(), fine.triangles.len()];
            assert!(n[0] < most[0] && n[1] < most[1], "{what}: {n:?}");
            assert!(n[1] > n[0], "{what}: {n:?}");
            if what == "a wing" {
                // Two rims and nothing between them.
                let rims: usize = m.edges.iter().map(|e| e.points.len() - 1).sum();
                assert_eq!(m.triangles.len(), 2 * rims - 4, "{what}");
            }
        }
    });
}

/// A round wire about z: its radius, that of the coil, the pitch and the turns.
pub fn spring([wire, coil, pitch, turns]: [f64; 4]) -> Built {
    sound(&doc(&[
        circles("f1", "{ plane = \"xz\" }", &[[coil, 0.0, wire]]),
        feature(
            "f2",
            "helix",
            &format!(
                "profiles = {{ sketch = \"f1\", pick = \"material\" }}\naxis = {{ axis = \"z\" }}\npitch = \"{pitch} mm\"\nturns = {turns}"
            ),
        ),
    ]))
}

/// How a triangle looks against the normals at its corners: 1 the same way.
fn against(m: &MeshFile, t: [u32; 3]) -> f64 {
    let [a, b, c] = t.map(|i| m.positions[i as usize].map(f64::from));
    let (u, v) = (sub(b, a), sub(c, a));
    let own = cross(u, v);
    let sum = t.iter().fold([0.0; 3], |n, i| {
        add(n, m.normals[*i as usize].map(f64::from))
    });
    dot(own, sum) / (len(own) * len(sum)).max(1e-300)
}

/// The facets of a coil lie on its surface the way it looks, also where it is
/// twisted most, and a longer one takes as many more of them and no more work
/// for each.
#[test]
fn a_spring_is_cut_evenly_however_long_it_is() {
    deep(|| {
        let mut each = Vec::new();
        for (of, chord) in [
            ([1.0, 10.0, 3.0, 1.0], 0.02),
            ([1.0, 10.0, 3.0, 5.0], 0.02),
            ([2.0, 20.0, 6.0, 1.0], 0.05),
            ([0.6, 5.0, 2.5, 10.0], 0.02),
            ([0.5, 10.0, 2.0, 7.0], 0.02),
            ([0.5, 10.0, 2.0, 10.0], 0.02),
            ([0.5, 10.0, 2.0, 30.0], 0.02),
        ] {
            let start = std::time::Instant::now();
            let m = checked(&format!("{of:?}"), &spring(of), chord);
            println!("  in {:.1} s", start.elapsed().as_secs_f64());
            for t in &m.triangles {
                let c = against(&m, *t);
                assert!(c > 0.9, "{of:?}: a facet is turned by {c}");
            }
            if of[0] == 0.5 {
                each.push(m.triangles.len() as f64 / of[3]);
            }
        }
        let [few, more, many] = each[..] else {
            panic!("{each:?}")
        };
        assert!((more / few - 1.0).abs() < 0.02 && (many / few - 1.0).abs() < 0.02);
    });
}

/// More than there may be is cut less finely, which is said.
#[test]
fn a_mesh_has_a_limit_and_says_when_it_is_reached() {
    deep(|| {
        let built = spring([0.5, 50.0, 2.0, 40.0]);
        let m = built.meshed(0, 0.02).unwrap();
        let why = m.short_of.expect("it is as fine as it was asked for");
        assert!(why.contains("`f2`") && why.contains("0.04 mm"), "{why}");
        println!("{why}: {} triangles", m.file.triangles.len());
        assert!(m.file.triangles.len() < 130_000);
    });
}
