//! The mesh backend against closed forms: every primitive and boolean has a
//! volume that follows from its sampled polygons alone, so the kernel's
//! answer is compared with a number and not with another mesh.

use std::f64::consts::PI;

use rw_geom::segments::circle_segments;
use rw_solid::mesh::check::{check_closed, part_count, shell_count, signed_volume};
use rw_solid::mesh::sample::contour_polygon;
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::tree::{
    Contour2, IDENTITY, LoftSection, Node, Op, Region2, Seg2, compose, quarter_turns_y, rot_x,
    rot_y, translation,
};
use rw_solid::{SolidError, SolidErrorKind};

const TOL: f64 = 0.01;

fn opts(segments: u32) -> MeshOptions {
    MeshOptions {
        tolerance_mm: TOL,
        segments,
    }
}

/// Area of a regular `n`-gon inscribed in a circle of radius `r`.
fn ngon_area(n: u32, r: f64) -> f64 {
    let n = f64::from(n);
    0.5 * n * r * r * (2.0 * PI / n).sin()
}

fn close(got: f64, want: f64) {
    assert!(
        (got - want).abs() <= 1e-9 * want.abs().max(1.0),
        "got {got}, want {want}"
    );
}

/// R3.4: the mesh volume is within `2 x tolerance x area` of the analytic one.
fn within_bound(solid: &MeshSolid, analytic: f64) {
    let bound = 2.0 * TOL * solid.area;
    let off = (solid.volume - analytic).abs();
    assert!(
        off <= bound,
        "volume {} is {off} from {analytic}, bound {bound}",
        solid.volume
    );
}

fn path(points: &[[f64; 2]]) -> Contour2 {
    Contour2::Path {
        start: points[0],
        segs: points[1..]
            .iter()
            .chain([&points[0]])
            .map(|p| Seg2::Line { to: *p })
            .collect(),
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour2 {
    path(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

fn revolve(id: &str, profile: Contour2) -> Node {
    Node::new(id, Some(id), Op::Revolve { profile })
}

/// A box from `min` to `max`, as an extrude moved into place.
fn block(id: &str, min: [f64; 3], max: [f64; 3]) -> Node {
    Node::new(
        format!("{id}/slab"),
        Some(id),
        Op::Extrude {
            region: Region2 {
                outer: rect(min[0], min[1], max[0], max[1]),
                holes: vec![],
            },
            height: max[2] - min[2],
        },
    )
    .moved(translation([0.0, 0.0, min[2]]))
}

/// The 98 x 94 mm tube, 40 mm long, of the tree module's own tests.
fn tube() -> Node {
    revolve("body", rect(0.0, 47.0, 40.0, 49.0))
}

fn eval(node: &Node, segments: u32) -> MeshSolid {
    let solid = evaluate(node, &opts(segments)).unwrap_or_else(|e| panic!("{e}"));
    // What `evaluate` promises, checked from outside.
    check_closed(&solid.positions, &solid.triangles).unwrap();
    assert_eq!(
        solid.volume,
        signed_volume(&solid.positions, &solid.triangles)
    );
    assert!(solid.volume > 0.0 && solid.area > 0.0);
    solid
}

fn fails(node: &Node, segments: u32) -> SolidError {
    evaluate(node, &opts(segments)).unwrap_err()
}

#[test]
fn revolved_tube_matches_its_closed_form() {
    let n = circle_segments(49.0, TOL);
    assert_eq!(n, 156);
    let solid = eval(&tube(), n);
    close(
        solid.volume,
        (ngon_area(n, 49.0) - ngon_area(n, 47.0)) * 40.0,
    );
    within_bound(&solid, PI * (49.0_f64.powi(2) - 47.0_f64.powi(2)) * 40.0);
    // Stated dimensions are exact at vertices and never exceeded (R3.3).
    assert_eq!(solid.bbox.min, [0.0, -49.0, -49.0]);
    assert_eq!(solid.bbox.max, [40.0, 49.0, 49.0]);
    assert_eq!(solid.bbox.size(), [40.0, 98.0, 98.0]);
    for p in &solid.positions {
        let r = p[1].hypot(p[2]);
        assert!(
            (r - 49.0).abs() < 1e-12 || (r - 47.0).abs() < 1e-12,
            "{p:?}"
        );
        assert!(p[0] == 0.0 || p[0] == 40.0);
    }
    // Four rings of 156 vertices; two walls and two end rings of 2 x 156.
    assert_eq!(solid.positions.len(), 4 * 156);
    assert_eq!(solid.triangles.len(), 8 * 156);
    assert_eq!(solid.parts, 1);
    // The first column of vertices is on +Y.
    assert!(solid.positions.contains(&[0.0, 49.0, 0.0]));
    assert!(solid.positions.contains(&[40.0, 0.0, 47.0]));
}

#[test]
fn revolved_solids_on_the_axis_match_their_closed_forms() {
    let n = 64;
    // A solid cylinder: two profile points on the axis.
    let rod = eval(&revolve("rod", rect(5.0, 0.0, 25.0, 9.0)), n);
    close(rod.volume, ngon_area(n, 9.0) * 20.0);
    within_bound(&rod, PI * 81.0 * 20.0);
    assert_eq!(rod.bbox.size(), [20.0, 18.0, 18.0]);

    // A cone: its tip is one vertex on the axis.
    let cone = eval(
        &revolve("cone", path(&[[0.0, 0.0], [30.0, 0.0], [30.0, 10.0]])),
        n,
    );
    close(cone.volume, ngon_area(n, 10.0) * 30.0 / 3.0);
    within_bound(&cone, PI * 100.0 * 30.0 / 3.0);
    assert_eq!(cone.positions.len(), 2 + 64);

    // A frustum with a bore: a transition's shape.
    let shell = eval(
        &revolve(
            "shell",
            path(&[[0.0, 10.0], [50.0, 20.0], [50.0, 24.0], [0.0, 12.0]]),
        ),
        n,
    );
    let frustum = |r0: f64, r1: f64| 50.0 / 3.0 * (r0 * r0 + r0 * r1 + r1 * r1);
    close(
        shell.volume,
        ngon_area(n, 1.0) * (frustum(12.0, 24.0) - frustum(10.0, 20.0)),
    );
}

#[test]
fn revolved_arc_profile_is_a_sphere_within_the_bound() {
    let r = 25.0;
    let n = circle_segments(r, TOL);
    let profile = Contour2::Path {
        start: [0.0, 0.0],
        segs: vec![
            Seg2::Arc {
                to: [2.0 * r, 0.0],
                center: [r, 0.0],
                radius: r,
                ccw: false,
            },
            Seg2::Line { to: [0.0, 0.0] },
        ],
    };
    let ball = eval(&revolve("ball", profile.clone()), n);
    within_bound(&ball, 4.0 / 3.0 * PI * r.powi(3));
    assert!(ball.volume < 4.0 / 3.0 * PI * r.powi(3), "inscribed");
    // The closed form of what was asked for: frustums between the sampled
    // profile points, each with an n-gon for its circle.
    let polygon = contour_polygon(&profile, TOL).unwrap();
    let mut sum = 0.0;
    for (i, a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        sum += (b[0] - a[0]) * (a[1] * a[1] + a[1] * b[1] + b[1] * b[1]);
    }
    close(ball.volume, ngon_area(n, 1.0) * sum.abs() / 3.0);
    // The arc's own points reach the stated radius and never pass it.
    let top = ball.positions.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
    assert!(top <= r && top > r - 1e-9, "{top}");
    assert_eq!(ball.bbox.min[0], 0.0);
    assert_eq!(ball.bbox.max[0], 2.0 * r);
}

#[test]
fn revolved_sampled_profile_keeps_within_the_bound() {
    // A paraboloid nose, r = R sqrt(x / L), as dense samples evenly spaced
    // in r: the polyline through them is within L / (4 N^2) of the curve.
    let (len, radius, count) = (100.0, 20.0, 2000_u32);
    let points: Vec<[f64; 2]> = (0..=count)
        .map(|i| {
            let u = f64::from(i) / f64::from(count);
            [len * u * u, radius * u]
        })
        .collect();
    let profile = Contour2::Path {
        start: [0.0, 0.0],
        segs: vec![
            Seg2::Sampled {
                points: points.clone(),
                params: (0..=count).map(f64::from).collect(),
                max_dev: 1.0e-5,
            },
            Seg2::Line { to: [len, 0.0] },
            Seg2::Line { to: [0.0, 0.0] },
        ],
    };
    let n = circle_segments(radius, TOL);
    let nose = eval(&revolve("nose", profile), n);
    within_bound(&nose, PI * radius * radius * len / 2.0);
    // Far fewer rings than samples, and every ring is one of the samples.
    let rings = nose.positions.len() / n as usize;
    assert!(rings < 120, "{rings} rings");
    for p in &nose.positions {
        let r = p[1].hypot(p[2]);
        let on_curve = points
            .iter()
            .any(|q| q[0] == p[0] && (q[1] - r).abs() < 1e-12);
        // The one other vertex is the centre of the base.
        assert!(on_curve || *p == [len, 0.0, 0.0], "{p:?} is not a sample");
    }
    assert_eq!(nose.bbox.size(), [len, 2.0 * radius, 2.0 * radius]);
}

#[test]
fn revolves_reach_their_stated_radius_at_every_segment_count() {
    // R3.3 for every count `circle_segments` can give: the diameter across
    // each axis is the stated one, exactly.
    for n in (32..=1024).step_by(4) {
        let rod = eval(&revolve("rod", rect(0.0, 0.0, 1.0, 49.0)), n);
        assert_eq!(rod.bbox.min, [0.0, -49.0, -49.0], "{n} segments");
        assert_eq!(rod.bbox.max, [1.0, 49.0, 49.0], "{n} segments");
        close(rod.volume, ngon_area(n, 49.0));
    }
}

#[test]
fn a_slotted_and_vented_tube_is_one_closed_part() {
    // The kit's body in miniature: a 98 x 94 mm tube, 300 long, three tab
    // slots at 120 degrees and one vent hole, at the default tolerance.
    let n = circle_segments(49.0, TOL);
    let body = revolve("body", rect(0.0, 47.0, 300.0, 49.0));
    let mut cutters = Vec::new();
    for k in 0..3 {
        // Each slot is a box through the wall, 1 mm proud of the outside.
        let slot = block(
            &format!("fins-{k}"),
            [200.0, -1.5, 40.0],
            [260.0, 1.5, 50.0],
        );
        cutters.push(slot.moved(rot_x(f64::from(k) * 2.0 * PI / 3.0)));
    }
    cutters.push(revolve("vent", rect(-50.0, 0.0, -40.0, 2.0)).moved(compose(
        &translation([50.0, 0.0, 0.0]),
        &quarter_turns_y(-1),
    )));
    let tree = Node::new(
        "body",
        Some("body"),
        Op::Difference {
            base: Box::new(body),
            cutters,
        },
    )
    .moved(compose(
        &translation([0.0, 0.0, 300.0]),
        &quarter_turns_y(1),
    ));
    let solid = eval(&tree, n);
    assert_eq!(solid.parts, 1);
    assert_eq!(shell_count(&solid.positions, &solid.triangles).unwrap(), 1);
    assert_eq!(solid.bbox.min, [-49.0, -49.0, 0.0]);
    assert_eq!(solid.bbox.max, [49.0, 49.0, 300.0]);
    // Each slot takes a 3 x 60 mm window out of the 2 mm wall, and the vent
    // a 2 mm radius plug: near 360 mm^3 and 25 mm^3 (the wall is curved and
    // faceted, so not exactly).
    let whole = (ngon_area(n, 49.0) - ngon_area(n, 47.0)) * 300.0;
    let removed = whole - solid.volume;
    let want = 3.0 * 360.0 + PI * 4.0 * 2.0;
    assert!(
        (removed - want).abs() < 0.01 * want,
        "removed {removed}, want about {want}"
    );
    // Slot walls put vertices strictly between the end planes.
    let inner = solid
        .positions
        .iter()
        .filter(|p| p[2] > 0.0 && p[2] < 300.0)
        .count();
    assert!(inner >= 3 * 8, "{inner} vertices between the ends");
}

#[test]
fn extruded_plates_match_their_closed_forms() {
    // The outline of a fin with a tab: eight vertices, so 28 triangles.
    let fin = [
        [0.0, 0.0],
        [20.0, 0.0],
        [20.0, -8.0],
        [60.0, -8.0],
        [60.0, 0.0],
        [80.0, 0.0],
        [70.0, 50.0],
        [30.0, 50.0],
    ];
    let node = Node::new(
        "fins",
        Some("fins"),
        Op::Extrude {
            region: Region2 {
                outer: path(&fin),
                holes: vec![],
            },
            height: 3.0,
        },
    );
    let plate = eval(&node, 32);
    // A trapezoid of bases 80 and 40, height 50, plus the 40 x 8 tab.
    let area = 0.5 * (80.0 + 40.0) * 50.0 + 320.0;
    close(plate.volume, area * 3.0);
    assert_eq!(plate.triangles.len(), 28);
    assert_eq!(plate.positions.len(), 16);
    assert_eq!(plate.bbox.min, [0.0, -8.0, 0.0]);
    assert_eq!(plate.bbox.max, [80.0, 50.0, 3.0]);
    // Every vertex is one of the outline's, top or bottom: none moved.
    for p in &plate.positions {
        assert!(fin.contains(&[p[0], p[1]]) && (p[2] == 0.0 || p[2] == 3.0));
    }

    // A centering ring with four vent holes: circles keep their own counts.
    let mut holes = vec![Contour2::Circle {
        center: [0.0, 0.0],
        r: 19.0,
    }];
    for center in [[33.0, 0.0], [0.0, 33.0], [-33.0, 0.0], [0.0, -33.0]] {
        holes.push(Contour2::Circle { center, r: 3.0 });
    }
    let ring = Node::new(
        "ring_fwd",
        Some("ring_fwd"),
        Op::Extrude {
            region: Region2 {
                outer: Contour2::Circle {
                    center: [0.0, 0.0],
                    r: 47.0,
                },
                holes,
            },
            height: 5.0,
        },
    );
    let ring = eval(&ring, 32);
    let (n_out, n_in, n_vent) = (
        circle_segments(47.0, TOL),
        circle_segments(19.0, TOL),
        circle_segments(3.0, TOL),
    );
    let want = ngon_area(n_out, 47.0) - ngon_area(n_in, 19.0) - 4.0 * ngon_area(n_vent, 3.0);
    close(ring.volume, want * 5.0);
    within_bound(
        &ring,
        PI * (47.0_f64.powi(2) - 19.0_f64.powi(2) - 4.0 * 9.0) * 5.0,
    );
    assert_eq!(ring.bbox.size(), [94.0, 94.0, 5.0]);
    assert_eq!(ring.parts, 1);
}

#[test]
fn booleans_of_boxes_match_their_closed_forms() {
    let a = || block("a", [0.0, 0.0, 0.0], [10.0, 8.0, 6.0]);
    let b = || block("b", [4.0, 2.0, 1.0], [14.0, 12.0, 9.0]);
    // The overlap is 6 x 6 x 5.
    let (va, vb, both) = (480.0, 800.0, 180.0);

    let union = eval(&Node::new("u", None, Op::Union(vec![a(), b()])), 32);
    close(union.volume, va + vb - both);
    assert_eq!(union.bbox.min, [0.0, 0.0, 0.0]);
    assert_eq!(union.bbox.max, [14.0, 12.0, 9.0]);
    assert_eq!(union.parts, 1);

    let diff = eval(
        &Node::new(
            "d",
            None,
            Op::Difference {
                base: Box::new(a()),
                cutters: vec![b()],
            },
        ),
        32,
    );
    close(diff.volume, va - both);

    let common = eval(&Node::new("i", None, Op::Intersection(vec![a(), b()])), 32);
    close(common.volume, both);
    assert_eq!(common.bbox.min, [4.0, 2.0, 1.0]);
    assert_eq!(common.bbox.max, [10.0, 8.0, 6.0]);

    // Several cutters, one of which misses: each is applied, none is lost.
    let cut = eval(
        &Node::new(
            "d3",
            None,
            Op::Difference {
                base: Box::new(a()),
                cutters: vec![
                    block("c1", [-1.0, -1.0, -1.0], [2.0, 9.0, 7.0]),
                    block("c2", [50.0, 50.0, 50.0], [51.0, 51.0, 51.0]),
                    block("c3", [8.0, -1.0, -1.0], [11.0, 9.0, 7.0]),
                ],
            },
        ),
        32,
    );
    close(cut.volume, va - 2.0 * 2.0 * 8.0 * 6.0);
    assert_eq!(cut.bbox.size(), [6.0, 8.0, 6.0]);

    // A union of one part is that part.
    let alone = eval(&Node::new("one", None, Op::Union(vec![a()])), 32);
    close(alone.volume, va);
}

#[test]
fn a_drilled_wall_loses_the_hole_and_off_axis_revolves_take_their_own_count() {
    // A 6 mm wall with a 3 mm radius hole through it along Z. The cutter is
    // a revolve stood on end and moved off the body axis, 1 mm proud of both
    // faces.
    let wall = block("wall", [0.0, 0.0, 0.0], [40.0, 30.0, 6.0]);
    let drill = revolve("vents", rect(-1.0, 0.0, 7.0, 3.0)).moved(compose(
        &translation([20.0, 15.0, 0.0]),
        &quarter_turns_y(-1),
    ));
    let tree = Node::new(
        "wall",
        Some("wall"),
        Op::Difference {
            base: Box::new(wall),
            cutters: vec![drill],
        },
    );
    // The file-wide count is 156; the hole still takes its own 40.
    let solid = eval(&tree, 156);
    let n = circle_segments(3.0, TOL);
    assert_eq!(n, 40);
    close(solid.volume, 40.0 * 30.0 * 6.0 - ngon_area(n, 3.0) * 6.0);
    assert_eq!(solid.parts, 1);
    // 8 box corners and a ring of 40 on each face.
    assert_eq!(solid.positions.len(), 8 + 2 * 40);
}

#[test]
fn placement_moves_a_part_without_changing_its_triangles() {
    // The body count is passed in, and holds whatever stands the part up.
    let n = 64;
    let design = eval(&tube().moved(IDENTITY), n);
    let stood = compose(&translation([0.0, 0.0, 40.0]), &quarter_turns_y(1));
    let print = eval(&tube().moved(stood), n);
    let rolled = eval(&tube().moved(rot_x(0.3)).moved(stood), n);
    for solid in [&design, &print, &rolled] {
        assert_eq!(solid.positions.len(), 4 * 64);
        close(
            solid.volume,
            (ngon_area(n, 49.0) - ngon_area(n, 47.0)) * 40.0,
        );
    }
    assert_eq!(design.triangles, print.triangles);
    // Aft end down: +X went to -Z, then up by the length.
    assert_eq!(print.bbox.min, [-49.0, -49.0, 0.0]);
    assert_eq!(print.bbox.max, [49.0, 49.0, 40.0]);

    // Inside one body, coaxial revolves share the count and a tilted one
    // does not.
    let coupler = || revolve("coupler", rect(30.0, 45.0, 60.0, 47.0));
    let merged = Node::new("body-merged", None, Op::Union(vec![tube(), coupler()]));
    let merged = eval(&merged.moved(stood), n);
    close(
        merged.volume,
        (ngon_area(n, 49.0) - ngon_area(n, 47.0)) * 40.0
            + (ngon_area(n, 47.0) - ngon_area(n, 45.0)) * 30.0,
    );
    assert_eq!(merged.parts, 1);

    let tilted = Node::new(
        "pair",
        None,
        Op::Union(vec![
            tube(),
            coupler().moved(compose(&translation([0.0, 200.0, 0.0]), &rot_y(0.5))),
        ]),
    );
    let tilted = eval(&tilted, n);
    let own = circle_segments(47.0, TOL);
    assert_eq!(own, 156);
    close(
        tilted.volume,
        (ngon_area(n, 49.0) - ngon_area(n, 47.0)) * 40.0
            + (ngon_area(own, 47.0) - ngon_area(own, 45.0)) * 30.0,
    );
    assert_eq!(tilted.parts, 2);
}

#[test]
fn failed_operand_is_error() {
    // A box with one triangle missing: the kernel cannot import it, and a
    // union that dropped it would still report success.
    let good = eval(&block("good", [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]), 32);
    let open = Node::new(
        "lug/import",
        Some("lug"),
        Op::Mesh {
            positions: good.positions.clone(),
            triangles: good.triangles[1..].to_vec(),
        },
    );
    for tree in [
        Node::new(
            "body-merged",
            Some("body"),
            Op::Union(vec![tube(), open.clone()]),
        ),
        Node::new(
            "body-merged",
            Some("body"),
            Op::Difference {
                base: Box::new(tube()),
                cutters: vec![open.clone()],
            },
        ),
        Node::new(
            "body-merged",
            Some("body"),
            Op::Intersection(vec![open.clone().moved(IDENTITY), tube()]),
        ),
    ] {
        let e = fails(&tree, 64);
        assert_eq!(e.kind, SolidErrorKind::Kernel, "{e}");
        // The innermost node and its component, not the boolean around it.
        assert_eq!(e.node.as_deref(), Some("lug/import"));
        assert_eq!(e.component.as_deref(), Some("lug"));
        assert!(e.message.contains("Not Manifold"), "{e}");
    }
    // An inside-out mesh imports cleanly into the kernel; it is refused too.
    let flipped = Node::new(
        "lug/import",
        Some("lug"),
        Op::Mesh {
            positions: good.positions.clone(),
            triangles: good
                .triangles
                .iter()
                .map(|[a, b, c]| [*a, *c, *b])
                .collect(),
        },
    );
    let e = fails(&Node::new("u", None, Op::Union(vec![tube(), flipped])), 64);
    assert_eq!(e.kind, SolidErrorKind::Kernel);
    assert_eq!(e.node.as_deref(), Some("lug/import"));
    // A sound mesh is taken as a solid.
    let sound = Node::new(
        "cube",
        None,
        Op::Mesh {
            positions: good.positions.clone(),
            triangles: good.triangles.clone(),
        },
    );
    close(eval(&sound, 32).volume, 1.0);
}

#[test]
fn clockwise_contour_is_corrected() {
    let ccw = [[0.0, 0.0], [30.0, 0.0], [30.0, 20.0], [0.0, 20.0]];
    let cw = [[0.0, 0.0], [0.0, 20.0], [30.0, 20.0], [30.0, 0.0]];
    let plate = |points: &[[f64; 2]], hole: Contour2| {
        Node::new(
            "plate",
            None,
            Op::Extrude {
                region: Region2 {
                    outer: path(points),
                    holes: vec![hole],
                },
                height: 4.0,
            },
        )
    };
    let hole_ccw = rect(5.0, 5.0, 10.0, 10.0);
    let hole_cw = path(&[[5.0, 5.0], [5.0, 10.0], [10.0, 10.0], [10.0, 5.0]]);
    let reference = eval(&plate(&ccw, hole_cw.clone()), 32);
    close(reference.volume, (600.0 - 25.0) * 4.0);
    for (outer, hole) in [(&cw, hole_ccw.clone()), (&cw, hole_cw), (&ccw, hole_ccw)] {
        // The same solid, down to the bits, whichever way round it came.
        assert_eq!(eval(&plate(outer, hole), 32), reference);
    }

    // A tube wall profile in both directions, and a cone.
    let wall_ccw = [[0.0, 47.0], [40.0, 47.0], [40.0, 49.0], [0.0, 49.0]];
    let wall_cw = [[0.0, 47.0], [0.0, 49.0], [40.0, 49.0], [40.0, 47.0]];
    let a = eval(&revolve("body", path(&wall_ccw)), 64);
    let b = eval(&revolve("body", path(&wall_cw)), 64);
    assert_eq!(a, b);
    close(a.volume, (ngon_area(64, 49.0) - ngon_area(64, 47.0)) * 40.0);
    let cone = eval(
        &revolve("cone", path(&[[30.0, 10.0], [30.0, 0.0], [0.0, 0.0]])),
        64,
    );
    close(cone.volume, ngon_area(64, 10.0) * 10.0);
}

#[test]
fn parts_count_solids_not_shells() {
    // A tank: a closed box with a sealed cavity. One solid, two shells.
    let tank = Node::new(
        "tank",
        Some("tank"),
        Op::Difference {
            base: Box::new(block("tank", [0.0, 0.0, 0.0], [20.0, 20.0, 20.0])),
            cutters: vec![block("tank/cavity", [2.0, 2.0, 2.0], [18.0, 18.0, 18.0])],
        },
    );
    let solid = eval(&tank, 32);
    close(solid.volume, 8000.0 - 4096.0);
    assert_eq!(solid.parts, 1);
    assert_eq!(shell_count(&solid.positions, &solid.triangles).unwrap(), 2);
    assert_eq!(part_count(&solid.positions, &solid.triangles).unwrap(), 1);

    // A capped tube from revolves, as a tank is built: still one part.
    let capped = Node::new(
        "tank",
        Some("tank"),
        Op::Difference {
            base: Box::new(revolve("tank", rect(0.0, 0.0, 100.0, 30.0))),
            cutters: vec![revolve("tank/cavity", rect(3.0, 0.0, 97.0, 28.0))],
        },
    );
    let solid = eval(&capped, 64);
    close(
        solid.volume,
        ngon_area(64, 30.0) * 100.0 - ngon_area(64, 28.0) * 94.0,
    );
    assert_eq!(solid.parts, 1);
    assert_eq!(shell_count(&solid.positions, &solid.triangles).unwrap(), 2);

    // Two pieces that do not touch: two parts.
    let apart = Node::new(
        "pair",
        None,
        Op::Union(vec![
            block("a", [0.0, 0.0, 0.0], [5.0, 5.0, 5.0]),
            block("b", [9.0, 0.0, 0.0], [12.0, 5.0, 5.0]),
        ]),
    );
    let solid = eval(&apart, 32);
    close(solid.volume, 125.0 + 75.0);
    assert_eq!(solid.parts, 2);

    // Two pieces that overlap: one.
    let joined = Node::new(
        "pair",
        None,
        Op::Union(vec![
            block("a", [0.0, 0.0, 0.0], [5.0, 5.0, 5.0]),
            block("b", [4.0, 0.0, 0.0], [12.0, 5.0, 5.0]),
        ]),
    );
    assert_eq!(eval(&joined, 32).parts, 1);

    // A loose piece in the tank's cavity is a second part.
    let rattle = Node::new(
        "tank+",
        None,
        Op::Union(vec![
            tank,
            block("nut", [8.0, 8.0, 8.0], [12.0, 12.0, 12.0]),
        ]),
    );
    let solid = eval(&rattle, 32);
    assert_eq!(solid.parts, 2);
    assert_eq!(shell_count(&solid.positions, &solid.triangles).unwrap(), 3);
}

#[test]
fn evaluation_is_repeatable() {
    // The same tree gives the same bits each time, whatever else the kernel
    // has been asked to do in between.
    let drill = revolve("vents", rect(-1.0, 0.0, 50.0, 3.0)).moved(compose(
        &translation([20.0, 0.0, 0.0]),
        &quarter_turns_y(-1),
    ));
    let tree = Node::new(
        "body",
        Some("body"),
        Op::Difference {
            base: Box::new(tube()),
            cutters: vec![drill, block("slot", [5.0, -1.0, 40.0], [15.0, 1.0, 55.0])],
        },
    );
    let first = eval(&tree, 156);
    let _ = eval(&block("other", [0.0; 3], [1.0, 2.0, 3.0]), 32);
    let second = eval(&tree, 156);
    assert_eq!(first, second);
    let bits =
        |s: &MeshSolid| -> Vec<u64> { s.positions.iter().flatten().map(|v| v.to_bits()).collect() };
    assert_eq!(bits(&first), bits(&second));
    assert_eq!(first.parts, 1);
    // One vent through the top wall and one slot: the volume went down.
    assert!(first.volume < (ngon_area(156, 49.0) - ngon_area(156, 47.0)) * 40.0 - 50.0);
}

#[test]
fn errors_name_the_node_and_the_component() {
    // An open profile deep in a tree.
    let open = Contour2::Path {
        start: [0.0, 1.0],
        segs: vec![Seg2::Line { to: [5.0, 1.0] }, Seg2::Line { to: [5.0, 2.0] }],
    };
    let tree = Node::new(
        "body",
        Some("body"),
        Op::Difference {
            base: Box::new(tube()),
            cutters: vec![revolve("vents", open).moved(translation([1.0, 0.0, 0.0]))],
        },
    );
    let e = fails(&tree, 64);
    assert_eq!(e.kind, SolidErrorKind::InvalidTree);
    assert_eq!(e.node.as_deref(), Some("vents"));
    assert_eq!(e.component.as_deref(), Some("vents"));
    assert_eq!(
        e.to_string(),
        "vents: the contour does not end where it starts"
    );

    // A cut that removes the whole part leaves nothing to export.
    let gone = Node::new(
        "ring",
        Some("ring_aft"),
        Op::Difference {
            base: Box::new(block("ring", [0.0; 3], [1.0, 1.0, 1.0])),
            cutters: vec![block("cut", [-1.0; 3], [2.0, 2.0, 2.0])],
        },
    );
    let e = fails(&gone, 32);
    assert_eq!(e.kind, SolidErrorKind::NotExportable);
    assert_eq!(e.node.as_deref(), Some("ring"));
    assert_eq!(e.component.as_deref(), Some("ring_aft"));

    for (tree, kind) in [
        (
            Node::new("u", None, Op::Union(vec![])),
            SolidErrorKind::InvalidTree,
        ),
        (
            Node::new("i", None, Op::Intersection(vec![])),
            SolidErrorKind::InvalidTree,
        ),
        (
            // A scale is not a rigid transform.
            tube().moved([
                [2.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ]),
            SolidErrorKind::InvalidTree,
        ),
        (
            // A profile below the axis.
            revolve("r", rect(0.0, -1.0, 5.0, 2.0)),
            SolidErrorKind::InvalidTree,
        ),
        (
            Node::new(
                "e",
                None,
                Op::Extrude {
                    region: Region2 {
                        outer: rect(0.0, 0.0, 1.0, 1.0),
                        holes: vec![],
                    },
                    height: 0.0,
                },
            ),
            SolidErrorKind::InvalidTree,
        ),
    ] {
        let e = fails(&tree, 32);
        assert_eq!(e.kind, kind, "{e}");
        assert!(e.node.is_some());
    }

    // Options out of range are the request's fault, not the tree's.
    for bad in [
        MeshOptions {
            tolerance_mm: 0.0,
            segments: 64,
        },
        MeshOptions {
            tolerance_mm: f64::NAN,
            segments: 64,
        },
        MeshOptions {
            tolerance_mm: 0.01,
            segments: 2,
        },
    ] {
        assert_eq!(
            evaluate(&tube(), &bad).unwrap_err().kind,
            SolidErrorKind::InvalidRequest
        );
    }
}

#[test]
fn a_loft_of_two_squares_is_a_box() {
    let section = |z: f64, contour: Contour2| LoftSection {
        frame: translation([0.0, 0.0, z]),
        contour,
    };
    let loft = |sections: Vec<LoftSection>| {
        Node::new("fins_airfoil", Some("fins_airfoil"), Op::Loft { sections })
    };
    let unit = || rect(0.0, 0.0, 1.0, 1.0);
    let solid = evaluate(
        &loft(vec![section(0.0, unit()), section(5.0, unit())]),
        &MeshOptions {
            tolerance_mm: 0.01,
            segments: 32,
        },
    )
    .unwrap();
    assert_eq!(solid.triangles.len(), 12);
    assert!((solid.volume - 5.0).abs() < 1e-12, "{}", solid.volume);
    assert_eq!(solid.bbox.size(), [1.0, 1.0, 5.0]);
    // Sections whose segment lists differ cannot be ruled together.
    let e = fails(
        &loft(vec![
            section(0.0, unit()),
            section(
                5.0,
                Contour2::Circle {
                    center: [0.0, 0.0],
                    r: 1.0,
                },
            ),
        ]),
        32,
    );
    assert_eq!(e.kind, SolidErrorKind::InvalidTree);
    assert_eq!(e.node.as_deref(), Some("fins_airfoil"));
}
