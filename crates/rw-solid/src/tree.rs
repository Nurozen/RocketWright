//! The solid tree: what a part is, before any backend turns it into triangles
//! or faces.
//!
//! A tree is plain data (`serde`), in millimetres. Its leaves hold typed 2D
//! contours ([`Contour2`], [`Region2`]): lines stay lines, arcs keep their
//! centre and radius, and every other curve is dense samples. Nothing is a
//! polygon until [`crate::mesh::evaluate`] samples it at a chord tolerance,
//! and [`crate::brep::lower`] maps the same nodes to exact surfaces.
//!
//! Frames. Each node builds its solid in a local frame; [`Op::Transform`]
//! moves a child into its parent's frame.
//! - [`Op::Revolve`]: the profile is `[x, r]` with `r >= 0`, revolved a full
//!   turn about the local +X axis. Profile point `[x, r]` at angle `a` is
//!   `(x, r cos a, r sin a)`, so the first column of vertices lies on +Y.
//! - [`Op::Extrude`]: the region lies in the local XY plane and is swept from
//!   `z = 0` to `z = height`.
//! - [`Op::Loft`]: each section's `frame` maps its contour point `[u, v]`
//!   (as `(u, v, 0)`) into the node's frame.
//!
//! Producers build parts in the body frame (+X aft from the nose tip, +Z up,
//! roll about +X from +Y), so a tree with no outer transform is the part in
//! `design` placement.

use serde::{Deserialize, Serialize};

use rw_geom::det;
pub use rw_geom::segments::{Contour2, ContourError, Point2, Region2, Seg2};

/// A rigid transform as three rows of `[r0, r1, r2, t]`: the point `p` maps
/// to `R p + t`. Lengths are millimetres.
pub type Mat34 = [[f64; 4]; 3];

/// The transform that moves nothing.
pub const IDENTITY: Mat34 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// One node of a solid tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Unique within its tree, and stable for a given model and request, so
    /// an error can name the node that failed (`body`, `body/slot/fins-2`).
    pub id: String,
    /// The component this node came from, when it came from one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub op: Op,
}

/// What a node builds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// A closed `[x, r]` profile revolved a full turn about +X.
    Revolve { profile: Contour2 },
    /// A plane region (with holes) swept along +Z by `height`, which is
    /// positive.
    Extrude { region: Region2, height: f64 },
    /// A solid through two or more planar sections, in order. Every section
    /// has the same segment list (kinds, and sample parameters for sampled
    /// segments), so neighbouring sections are joined by ruled surfaces
    /// between corresponding points; the first and last sections are capped.
    Loft { sections: Vec<LoftSection> },
    /// A closed triangle mesh with outward winding. No producer in this
    /// feature emits one, and the B-rep backend refuses it.
    Mesh {
        positions: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
    },
    /// The child, moved by the rigid transform `m`.
    Transform { m: Mat34, child: Box<Node> },
    /// Everything in any of the nodes.
    Union(Vec<Node>),
    /// `base` with every cutter removed.
    Difference { base: Box<Node>, cutters: Vec<Node> },
    /// What all the nodes share.
    Intersection(Vec<Node>),
}

/// One planar section of an [`Op::Loft`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoftSection {
    /// Maps the contour's plane into the loft's frame: `[u, v]` goes to
    /// `frame * (u, v, 0)`.
    pub frame: Mat34,
    pub contour: Contour2,
}

/// An axis-aligned box, millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bbox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Bbox {
    /// Edge lengths `[x, y, z]`.
    /// cite: n/a accessor, no physics
    #[must_use]
    pub fn size(&self) -> [f64; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }
}

impl Node {
    /// A node with the given id, source component and operation.
    /// cite: n/a constructor, no physics
    #[must_use]
    pub fn new(id: impl Into<String>, source: Option<&str>, op: Op) -> Node {
        Node {
            id: id.into(),
            source: source.map(str::to_string),
            op,
        }
    }

    /// This node moved by `m`, as a new [`Op::Transform`] node named
    /// `<id>/placed` with the same source.
    /// cite: n/a constructor, no physics
    #[must_use]
    pub fn moved(self, m: Mat34) -> Node {
        Node {
            id: format!("{}/placed", self.id),
            source: self.source.clone(),
            op: Op::Transform {
                m,
                child: Box::new(self),
            },
        }
    }
}

/// Metres to millimetres, rounded to 1e-6 mm. Every model length enters a
/// tree through this one function, so platform differences in the last bits
/// of model evaluation never reach a backend, and a stated dimension such as
/// 98 mm is exactly `98.0` in the tree.
/// cite: n/a unit conversion with fixed rounding, no physics
#[must_use]
pub fn mm(metres: f64) -> f64 {
    (metres * 1.0e9).round() / 1.0e6
}

/// An angle in radians rounded to 1e-12 rad, for the same reason as [`mm`]:
/// a rotation in a tree is rebuilt from its rounded angle with deterministic
/// trigonometry ([`rot_x`], [`rot_y`], [`rot_z`]).
/// cite: n/a fixed rounding, no physics
#[must_use]
pub fn snap_angle(radians: f64) -> f64 {
    (radians * 1.0e12).round() / 1.0e12
}

/// A translation by `t`.
/// cite: n/a rigid transform, no physics
#[must_use]
pub fn translation(t: [f64; 3]) -> Mat34 {
    let mut m = IDENTITY;
    m[0][3] = t[0];
    m[1][3] = t[1];
    m[2][3] = t[2];
    m
}

/// A rotation by `angle` radians about +X (turns +Y towards +Z), with
/// deterministic sine and cosine.
/// cite: n/a rigid transform, no physics
#[must_use]
pub fn rot_x(angle: f64) -> Mat34 {
    let (s, c) = det::sin_cos(angle);
    [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, 0.0]]
}

/// A rotation by `angle` radians about +Y (turns +Z towards +X).
/// cite: n/a rigid transform, no physics
#[must_use]
pub fn rot_y(angle: f64) -> Mat34 {
    let (s, c) = det::sin_cos(angle);
    [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0]]
}

/// A rotation by `angle` radians about +Z (turns +X towards +Y).
/// cite: n/a rigid transform, no physics
#[must_use]
pub fn rot_z(angle: f64) -> Mat34 {
    let (s, c) = det::sin_cos(angle);
    [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]
}

/// An exact rotation about +Y by `quarters` quarter turns (any sign), with
/// entries of exactly 0 and 1, where [`rot_y`] would leave `cos(pi / 2)` at
/// 6e-17. One quarter turn sends +Z to +X and +X to -Z.
/// cite: n/a rigid transform, no physics
#[must_use]
pub fn quarter_turns_y(quarters: i32) -> Mat34 {
    let (s, c) = match quarters.rem_euclid(4) {
        0 => (0.0, 1.0),
        1 => (1.0, 0.0),
        2 => (0.0, -1.0),
        _ => (-1.0, 0.0),
    };
    [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0]]
}

/// The transform that applies `b` first and then `a`.
/// cite: n/a rigid transform composition, no physics
#[must_use]
pub fn compose(a: &Mat34, b: &Mat34) -> Mat34 {
    let mut out = [[0.0; 4]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            let mut v = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
            if c == 3 {
                v += a[r][3];
            }
            *cell = v;
        }
    }
    out
}

/// The point `p` moved by `m`.
/// cite: n/a rigid transform, no physics
#[must_use]
pub fn apply(m: &Mat34, p: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

/// The direction `v` turned by `m` (its translation is ignored).
/// cite: n/a rigid transform, no physics
#[must_use]
pub fn apply_dir(m: &Mat34, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// True when `m` is a proper rotation plus a translation to within `tol`:
/// its rows are unit length and mutually perpendicular, its determinant is
/// +1, and every entry is finite. A tree may hold no other transform.
/// cite: n/a rigid transform test, no physics
#[must_use]
pub fn is_rigid(m: &Mat34, tol: f64) -> bool {
    if !m.iter().flatten().all(|v| v.is_finite()) {
        return false;
    }
    let dot = |a: usize, b: usize| m[a][0] * m[b][0] + m[a][1] * m[b][1] + m[a][2] * m[b][2];
    let orthonormal = (0..3).all(|a| {
        (0..3).all(|b| {
            let want = if a == b { 1.0 } else { 0.0 };
            (dot(a, b) - want).abs() <= tol
        })
    });
    let det3 = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    orthonormal && (det3 - 1.0).abs() <= tol
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-12)
    }

    fn tube() -> Node {
        // A 98 x 94 mm tube, 40 mm long, as a revolved rectangle.
        Node::new(
            "body",
            Some("body"),
            Op::Revolve {
                profile: Contour2::Path {
                    start: [0.0, 47.0],
                    segs: vec![
                        Seg2::Line { to: [40.0, 47.0] },
                        Seg2::Line { to: [40.0, 49.0] },
                        Seg2::Line { to: [0.0, 49.0] },
                        Seg2::Line { to: [0.0, 47.0] },
                    ],
                },
            },
        )
    }

    #[test]
    fn tree_mm_rounds_to_a_nanometre() {
        assert_eq!(mm(0.098), 98.0);
        assert_eq!(mm(1.0e-5), 0.01);
        assert_eq!(mm(0.0254), 25.4);
        assert_eq!(mm(-0.0015), -1.5);
        // One part in 1e16 of noise from model evaluation disappears.
        assert_eq!(mm(0.098 * (1.0 + 4.0 * f64::EPSILON)), 98.0);
        assert_eq!(mm(0.049_000_000_4), 49.000_000);
        assert_eq!(mm(0.049_000_000_6), 49.000_001);
    }

    #[test]
    fn tree_snap_angle_rounds_to_a_picoradian() {
        assert_eq!(snap_angle(0.0), 0.0);
        assert_eq!(snap_angle(0.700_000_000_000_4), 0.7);
        assert_eq!(snap_angle(-0.123_456_789_012_6), -0.123_456_789_013);
        // A quarter turn is 1.570796326794897 rad: the thirteenth digit rounds up.
        let quarter = snap_angle(FRAC_PI_2);
        assert_eq!(quarter, 1_570_796_326_795.0 / 1.0e12);
        assert_eq!(snap_angle(FRAC_PI_2 * (1.0 + 2.0 * f64::EPSILON)), quarter);
        assert_eq!(snap_angle(-PI), -3_141_592_653_590.0 / 1.0e12);
    }

    #[test]
    fn tree_rotations_follow_the_right_hand_rule() {
        assert!(close(
            apply(&rot_x(FRAC_PI_2), [0.0, 1.0, 0.0]),
            [0.0, 0.0, 1.0]
        ));
        assert!(close(
            apply(&rot_y(FRAC_PI_2), [0.0, 0.0, 1.0]),
            [1.0, 0.0, 0.0]
        ));
        assert!(close(
            apply(&rot_z(FRAC_PI_2), [1.0, 0.0, 0.0]),
            [0.0, 1.0, 0.0]
        ));
        for m in [rot_x(0.3), rot_y(-1.1), rot_z(2.9)] {
            assert!(is_rigid(&m, 1e-12));
        }
    }

    #[test]
    fn tree_quarter_turns_are_exact() {
        assert_eq!(quarter_turns_y(0), IDENTITY);
        assert_eq!(quarter_turns_y(4), IDENTITY);
        // +X (aft) goes to -Z: the aft end is down.
        assert_eq!(
            apply(&quarter_turns_y(1), [1.0, 0.0, 0.0]),
            [0.0, 0.0, -1.0]
        );
        assert_eq!(
            apply(&quarter_turns_y(-1), [1.0, 0.0, 0.0]),
            [0.0, 0.0, 1.0]
        );
        assert_eq!(quarter_turns_y(-1), quarter_turns_y(3));
        for q in -4..=4 {
            let m = quarter_turns_y(q);
            assert!(is_rigid(&m, 0.0));
            let near = rot_y(f64::from(q) * FRAC_PI_2);
            for r in 0..3 {
                for c in 0..4 {
                    assert!((m[r][c] - near[r][c]).abs() < 1e-15);
                }
            }
        }
    }

    #[test]
    fn tree_compose_applies_the_right_hand_transform_first() {
        let turn = rot_z(FRAC_PI_2);
        let shift = translation([10.0, 0.0, 0.0]);
        let p = [1.0, 0.0, 0.0];
        // Shift then turn: (11, 0, 0) -> (0, 11, 0).
        assert!(close(apply(&compose(&turn, &shift), p), [0.0, 11.0, 0.0]));
        // Turn then shift: (0, 1, 0) -> (10, 1, 0).
        assert!(close(apply(&compose(&shift, &turn), p), [10.0, 1.0, 0.0]));
        assert!(close(
            apply_dir(&compose(&shift, &turn), p),
            [0.0, 1.0, 0.0]
        ));
        assert_eq!(compose(&IDENTITY, &shift), shift);
        assert_eq!(compose(&shift, &IDENTITY), shift);
    }

    #[test]
    fn tree_is_rigid_rejects_scale_mirror_and_nan() {
        assert!(is_rigid(&IDENTITY, 0.0));
        assert!(is_rigid(&translation([1.0, 2.0, 3.0]), 0.0));
        let mut scaled = IDENTITY;
        scaled[0][0] = 1.001;
        assert!(!is_rigid(&scaled, 1e-9));
        let mut mirrored = IDENTITY;
        mirrored[2][2] = -1.0;
        assert!(!is_rigid(&mirrored, 1e-9));
        let mut nan = IDENTITY;
        nan[1][3] = f64::NAN;
        assert!(!is_rigid(&nan, 1e-9));
    }

    #[test]
    fn tree_moved_wraps_and_keeps_the_source() {
        let placed = tube().moved(quarter_turns_y(1));
        assert_eq!(placed.id, "body/placed");
        assert_eq!(placed.source.as_deref(), Some("body"));
        match placed.op {
            Op::Transform { m, child } => {
                assert_eq!(m, quarter_turns_y(1));
                assert_eq!(*child, tube());
            }
            other => panic!("expected a transform, got {other:?}"),
        }
    }

    #[test]
    fn tree_serde_shape_is_stable() {
        let ring = Node::new(
            "ring",
            Some("ring_fwd"),
            Op::Difference {
                base: Box::new(Node::new(
                    "ring/disc",
                    None,
                    Op::Extrude {
                        region: Region2 {
                            outer: Contour2::Circle {
                                center: [0.0, 0.0],
                                r: 47.0,
                            },
                            holes: vec![Contour2::Circle {
                                center: [0.0, 0.0],
                                r: 19.0,
                            }],
                        },
                        height: 5.0,
                    },
                )),
                cutters: vec![tube().moved(translation([0.0, 30.0, 0.0]))],
            },
        );
        let json = serde_json::to_string(&ring).unwrap();
        assert!(
            json.starts_with(
                r#"{"id":"ring","source":"ring_fwd","op":{"difference":{"base":{"id":"ring/disc","op":{"extrude":{"region":{"outer":{"circle":{"center":[0.0,0.0],"r":47.0}},"holes":[{"circle":{"center":[0.0,0.0],"r":19.0}}]},"height":5.0}}},"cutters":[{"id":"body/placed","source":"body","op":{"transform":{"m":[[1.0,0.0,0.0,0.0],[0.0,1.0,0.0,30.0],[0.0,0.0,1.0,0.0]],"child":{"id":"body","source":"body","op":{"revolve":{"profile":{"path":"#
            ),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<Node>(&json).unwrap(), ring);

        let others = Node::new(
            "all",
            None,
            Op::Union(vec![
                Node::new(
                    "mesh",
                    None,
                    Op::Mesh {
                        positions: vec![[0.0; 3]],
                        triangles: vec![[0, 0, 0]],
                    },
                ),
                Node::new(
                    "loft",
                    None,
                    Op::Loft {
                        sections: vec![LoftSection {
                            frame: IDENTITY,
                            contour: Contour2::Circle {
                                center: [0.0, 0.0],
                                r: 1.0,
                            },
                        }],
                    },
                ),
                Node::new("common", None, Op::Intersection(vec![])),
            ]),
        );
        let json = serde_json::to_string(&others).unwrap();
        assert!(json.contains(r#""op":{"union":[{"id":"mesh","op":{"mesh":{"positions""#));
        assert!(json.contains(r#"{"loft":{"sections":[{"frame":[[1.0,"#));
        assert!(json.contains(r#"{"intersection":[]}"#));
        assert_eq!(serde_json::from_str::<Node>(&json).unwrap(), others);
    }

    #[test]
    fn tree_bbox_size() {
        let b = Bbox {
            min: [-49.0, -49.0, 0.0],
            max: [49.0, 49.0, 300.0],
        };
        assert_eq!(b.size(), [98.0, 98.0, 300.0]);
    }
}
