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

/// A length that is already in millimetres, rounded to the same 1e-6 mm
/// grid as [`mm`], with a negative zero turned positive: for a length
/// computed from grid values (a radial offset turned by a roll), so that an
/// instance a quarter turn round sits exactly on its axis.
/// cite: n/a fixed rounding, no physics
#[must_use]
pub fn snap_mm(millimetres: f64) -> f64 {
    (millimetres * 1.0e6).round() / 1.0e6 + 0.0
}

fn point_mm(p: Point2) -> Point2 {
    [mm(p[0]), mm(p[1])]
}

/// A contour in metres (as `rw-geom` gives it) as the same contour in
/// millimetres, every coordinate through [`mm`]. Sample parameters are kept;
/// a sampled segment's deviation bound is rounded up, so it stays a bound.
/// cite: n/a unit conversion with fixed rounding, no physics
#[must_use]
pub fn contour_mm(contour: &Contour2) -> Contour2 {
    match contour {
        Contour2::Circle { center, r } => Contour2::Circle {
            center: point_mm(*center),
            r: mm(*r),
        },
        Contour2::Path { start, segs } => Contour2::Path {
            start: point_mm(*start),
            segs: segs
                .iter()
                .map(|s| match s {
                    Seg2::Line { to } => Seg2::Line { to: point_mm(*to) },
                    Seg2::Arc {
                        to,
                        center,
                        radius,
                        ccw,
                    } => Seg2::Arc {
                        to: point_mm(*to),
                        center: point_mm(*center),
                        radius: mm(*radius),
                        ccw: *ccw,
                    },
                    Seg2::Sampled {
                        points,
                        params,
                        max_dev,
                    } => Seg2::Sampled {
                        points: points.iter().map(|p| point_mm(*p)).collect(),
                        params: params.clone(),
                        max_dev: (max_dev * 1.0e9).ceil() / 1.0e6,
                    },
                })
                .collect(),
        },
    }
}

/// A region in metres as the same region in millimetres ([`contour_mm`]).
/// cite: n/a unit conversion with fixed rounding, no physics
#[must_use]
pub fn region_mm(region: &Region2) -> Region2 {
    Region2 {
        outer: contour_mm(&region.outer),
        holes: region.holes.iter().map(contour_mm).collect(),
    }
}

/// A contour shifted by `by`, every point and arc centre alike.
/// cite: n/a translation of a contour, no physics
#[must_use]
pub fn contour_moved(contour: &Contour2, by: Point2) -> Contour2 {
    let at = |p: &Point2| [p[0] + by[0], p[1] + by[1]];
    match contour {
        Contour2::Circle { center, r } => Contour2::Circle {
            center: at(center),
            r: *r,
        },
        Contour2::Path { start, segs } => Contour2::Path {
            start: at(start),
            segs: segs
                .iter()
                .map(|s| match s {
                    Seg2::Line { to } => Seg2::Line { to: at(to) },
                    Seg2::Arc {
                        to,
                        center,
                        radius,
                        ccw,
                    } => Seg2::Arc {
                        to: at(to),
                        center: at(center),
                        radius: *radius,
                        ccw: *ccw,
                    },
                    Seg2::Sampled {
                        points,
                        params,
                        max_dev,
                    } => Seg2::Sampled {
                        points: points.iter().map(at).collect(),
                        params: params.clone(),
                        max_dev: *max_dev,
                    },
                })
                .collect(),
        },
    }
}

fn cross2(a: Point2, b: Point2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// Where a contour with sampled curves crosses itself, if it does: the first
/// proper crossing of two of its edges that do not share a vertex, with a
/// sampled curve taken as the polyline through its samples and an arc left
/// out (its chord is not its curve). Contours with no sampled curve give
/// `None`. A mesh fills such a section by its winding and a face cannot be
/// made of it, so a section that crosses itself is never built (the plain
/// offset of a wall thicker than the bend it follows folds over this way).
/// cite: n/a segment intersection by orientation tests, elementary geometry
#[must_use]
pub fn contour_crossing(contour: &Contour2) -> Option<Point2> {
    let Contour2::Path { start, segs } = contour else {
        return None;
    };
    if !segs.iter().any(|s| matches!(s, Seg2::Sampled { .. })) {
        return None;
    }
    // Edges as (from, to, kept), in wire order.
    let mut edges: Vec<(Point2, Point2, bool)> = Vec::new();
    let mut at = *start;
    for seg in segs {
        match seg {
            Seg2::Line { to } => {
                edges.push((at, *to, true));
                at = *to;
            }
            Seg2::Arc { to, .. } => {
                edges.push((at, *to, false));
                at = *to;
            }
            Seg2::Sampled { points, .. } => {
                for p in points.iter().skip(1) {
                    edges.push((at, *p, true));
                    at = *p;
                }
            }
        }
    }
    let n = edges.len();
    let orient = |a: Point2, b: Point2, c: Point2| {
        cross2([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]])
    };
    let lo = |e: &(Point2, Point2, bool)| e.0[0].min(e.1[0]);
    let hi = |e: &(Point2, Point2, bool)| e.0[0].max(e.1[0]);
    let mut order: Vec<usize> = (0..n).filter(|&i| edges[i].2).collect();
    order.sort_by(|&i, &j| lo(&edges[i]).total_cmp(&lo(&edges[j])));
    for (k, &i) in order.iter().enumerate() {
        let (a, b, _) = edges[i];
        for &j in &order[k + 1..] {
            if lo(&edges[j]) > hi(&edges[i]) {
                break;
            }
            let gap = i.abs_diff(j);
            if gap <= 1 || gap == n - 1 {
                continue;
            }
            let (c, d, _) = edges[j];
            let (o1, o2) = (orient(a, b, c), orient(a, b, d));
            let (o3, o4) = (orient(c, d, a), orient(c, d, b));
            if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
                let t = o3 / (o3 - o4);
                return Some([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
            }
        }
    }
    None
}

/// True when the direction `d` from an arc's centre points at the arc that
/// runs from direction `a` to direction `b`, counter-clockwise when `ccw`.
fn on_arc(a: Point2, b: Point2, d: Point2, ccw: bool) -> bool {
    let (a, b) = if ccw { (a, b) } else { (b, a) };
    if cross2(a, b) >= 0.0 {
        // Half a turn or less.
        cross2(a, d) >= 0.0 && cross2(d, b) >= 0.0
    } else {
        // More than half a turn: everything but the short way back.
        !(cross2(b, d) > 0.0 && cross2(d, a) > 0.0)
    }
}

/// The lower-left and upper-right corners of the box around a contour's
/// true curve. An arc reaches past its end points wherever it crosses a
/// direction of its centre's axes.
/// cite: n/a bounding box of lines and circular arcs, elementary geometry
#[must_use]
pub fn contour_box(contour: &Contour2) -> (Point2, Point2) {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut take = |p: Point2| {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    };
    match contour {
        Contour2::Circle { center, r } => {
            take([center[0] - r, center[1] - r]);
            take([center[0] + r, center[1] + r]);
        }
        Contour2::Path { start, segs } => {
            let mut at = *start;
            take(at);
            for s in segs {
                match s {
                    Seg2::Line { to } => take(*to),
                    Seg2::Arc {
                        to,
                        center,
                        radius,
                        ccw,
                    } => {
                        take(*to);
                        let a = [at[0] - center[0], at[1] - center[1]];
                        let b = [to[0] - center[0], to[1] - center[1]];
                        for d in [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]] {
                            if on_arc(a, b, d, *ccw) {
                                take([center[0] + radius * d[0], center[1] + radius * d[1]]);
                            }
                        }
                    }
                    Seg2::Sampled { points, .. } => points.iter().for_each(|p| take(*p)),
                }
                if let Some(end) = s.end() {
                    at = end;
                }
            }
        }
    }
    (lo, hi)
}

/// Points whose convex hull holds the contour: its corners when it is made
/// of lines and samples alone, and otherwise the corners of [`contour_box`].
fn contour_hull(contour: &Contour2) -> Vec<Point2> {
    if let Contour2::Path { start, segs } = contour
        && segs.iter().all(|s| !matches!(s, Seg2::Arc { .. }))
    {
        let mut out = vec![*start];
        for s in segs {
            match s {
                Seg2::Line { to } => out.push(*to),
                Seg2::Sampled { points, .. } => out.extend(points.iter().copied()),
                Seg2::Arc { .. } => {}
            }
        }
        return out;
    }
    let (lo, hi) = contour_box(contour);
    vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]]
}

fn box_of(points: impl IntoIterator<Item = [f64; 3]>) -> Option<Bbox> {
    let mut b: Option<Bbox> = None;
    for p in points {
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        let a = b.get_or_insert(Bbox { min: p, max: p });
        for (k, v) in p.iter().enumerate() {
            a.min[k] = a.min[k].min(*v);
            a.max[k] = a.max[k].max(*v);
        }
    }
    b
}

/// The box around the solid `node` builds, once it is moved by `m`, without
/// evaluating it: what a print placement is planned from.
///
/// It is the box of the true solid, and equals the box of the evaluated mesh
/// in the cases a placement relies on: an extrude or loft of straight
/// outlines under any transform; a revolve whose profile reaches its ends at
/// corners, under transforms that keep its axis along a coordinate axis
/// (shifts, quarter turns) and with a segment count that is a multiple of 4.
/// Elsewhere it is never smaller than the solid: a revolve turned to any
/// other angle, or an outline with arcs, takes the corners of its own box.
/// A difference has the box of its base, so a cut that takes off a face is
/// not seen here: an export corrects the placement from the evaluated mesh
/// ([`crate::plan::ExportPlan::settle`]). An intersection has the overlap of
/// its operands' boxes. `None` for a tree that holds no solid (an empty
/// boolean or mesh) or a value that is not finite.
/// cite: n/a bounding box of swept outlines, elementary geometry
#[must_use]
pub fn bounds(node: &Node, m: &Mat34) -> Option<Bbox> {
    match &node.op {
        Op::Revolve { profile } => {
            let (lo, hi) = contour_box(profile);
            let r = hi[1];
            let corners = [lo[0], hi[0]].into_iter().flat_map(move |x| {
                [[-r, -r], [r, -r], [r, r], [-r, r]]
                    .into_iter()
                    .map(move |yz| [x, yz[0], yz[1]])
            });
            box_of(corners.map(|p| apply(m, p)))
        }
        Op::Extrude { region, height } => {
            let outline = contour_hull(&region.outer);
            box_of(
                outline
                    .iter()
                    .flat_map(|p| [[p[0], p[1], 0.0], [p[0], p[1], *height]])
                    .map(|p| apply(m, p)),
            )
        }
        Op::Loft { sections } => box_of(sections.iter().flat_map(|s| {
            let to_node = compose(m, &s.frame);
            contour_hull(&s.contour)
                .into_iter()
                .map(move |p| apply(&to_node, [p[0], p[1], 0.0]))
        })),
        Op::Mesh { positions, .. } => box_of(positions.iter().map(|p| apply(m, *p))),
        Op::Transform { m: own, child } => bounds(child, &compose(m, own)),
        Op::Union(nodes) => {
            let mut all: Option<Bbox> = None;
            for n in nodes {
                let b = bounds(n, m)?;
                all = Some(match all {
                    None => b,
                    Some(a) => Bbox {
                        min: [0, 1, 2].map(|k| a.min[k].min(b.min[k])),
                        max: [0, 1, 2].map(|k| a.max[k].max(b.max[k])),
                    },
                });
            }
            all
        }
        Op::Difference { base, .. } => bounds(base, m),
        Op::Intersection(nodes) => {
            let mut all: Option<Bbox> = None;
            for n in nodes {
                let b = bounds(n, m)?;
                all = Some(match all {
                    None => b,
                    Some(a) => Bbox {
                        min: [0, 1, 2].map(|k| a.min[k].max(b.min[k])),
                        max: [0, 1, 2].map(|k| a.max[k].min(b.max[k])),
                    },
                });
            }
            all.filter(|b| (0..3).all(|k| b.min[k] <= b.max[k]))
        }
    }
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
    fn tree_snap_mm_rounds_to_the_grid_and_drops_negative_zero() {
        assert_eq!(snap_mm(33.000_000_4), 33.0);
        assert_eq!(snap_mm(-6.6e-15), 0.0);
        assert!(snap_mm(-6.6e-15).is_sign_positive());
        assert_eq!(snap_mm(-28.578_838_4), -28.578_838);
    }

    #[test]
    fn tree_contour_mm_converts_every_coordinate_once() {
        // The kit's body tube meridian in metres.
        let metres = Contour2::Path {
            start: [0.0, 0.047],
            segs: vec![
                Seg2::Line { to: [0.24, 0.047] },
                Seg2::Line { to: [0.24, 0.049] },
                Seg2::Line { to: [0.0, 0.049] },
                Seg2::Line { to: [0.0, 0.047] },
            ],
        };
        let Contour2::Path { start, segs } = contour_mm(&metres) else {
            panic!("a path stays a path");
        };
        assert_eq!(start, [0.0, 47.0]);
        assert_eq!(segs[1], Seg2::Line { to: [240.0, 49.0] });
        // Arcs and samples keep their kind; a deviation bound rounds up.
        let curved = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Arc {
                    to: [0.002, 0.0],
                    center: [0.001, 0.0],
                    radius: 0.001,
                    ccw: true,
                },
                Seg2::Sampled {
                    points: vec![[0.002, 0.0], [0.001, -0.0005], [0.0, 0.0]],
                    params: vec![0.0, 0.5, 1.0],
                    max_dev: 1.2e-10,
                },
            ],
        };
        let Contour2::Path { segs, .. } = contour_mm(&curved) else {
            panic!("a path stays a path");
        };
        assert_eq!(
            segs[0],
            Seg2::Arc {
                to: [2.0, 0.0],
                center: [1.0, 0.0],
                radius: 1.0,
                ccw: true,
            }
        );
        assert_eq!(
            segs[1],
            Seg2::Sampled {
                points: vec![[2.0, 0.0], [1.0, -0.5], [0.0, 0.0]],
                params: vec![0.0, 0.5, 1.0],
                max_dev: 1.0e-6,
            }
        );
        let circle = Contour2::Circle {
            center: [0.0, 0.033],
            r: 0.009,
        };
        assert_eq!(
            contour_mm(&circle),
            Contour2::Circle {
                center: [0.0, 33.0],
                r: 9.0,
            }
        );
        let region = region_mm(&Region2 {
            outer: metres,
            holes: vec![circle],
        });
        assert_eq!(region.holes.len(), 1);
        assert_eq!(region.outer.validate(0.0), Ok(()));
    }

    #[test]
    fn tree_contour_moved_shifts_points_and_centres() {
        let Node {
            op: Op::Revolve { profile },
            ..
        } = tube()
        else {
            panic!("the tube is a revolve");
        };
        let moved = contour_moved(&profile, [180.0, 0.0]);
        assert_eq!(contour_box(&moved), ([180.0, 47.0], [220.0, 49.0]));
        let circle = Contour2::Circle {
            center: [1.0, 2.0],
            r: 3.0,
        };
        assert_eq!(
            contour_moved(&circle, [10.0, -2.0]),
            Contour2::Circle {
                center: [11.0, 0.0],
                r: 3.0,
            }
        );
    }

    #[test]
    fn tree_contour_box_follows_arcs_past_their_ends() {
        // A half disc on the x axis: the arc from (2, 0) round the top to
        // (-2, 0) reaches y = 2, which neither end point does.
        let half = |ccw: bool, to_y: f64| Contour2::Path {
            start: [2.0, 0.0],
            segs: vec![
                Seg2::Arc {
                    to: [-2.0, 0.0],
                    center: [0.0, 0.0],
                    radius: 2.0,
                    ccw,
                },
                Seg2::Line { to: [2.0, to_y] },
            ],
        };
        assert_eq!(contour_box(&half(true, 0.0)), ([-2.0, 0.0], [2.0, 2.0]));
        // The same end points the other way round go under.
        assert_eq!(contour_box(&half(false, 0.0)), ([-2.0, -2.0], [2.0, 0.0]));
        // A quarter arc stays within its end points.
        let quarter = Contour2::Path {
            start: [1.0, 0.0],
            segs: vec![
                Seg2::Arc {
                    to: [0.0, 1.0],
                    center: [0.0, 0.0],
                    radius: 1.0,
                    ccw: true,
                },
                Seg2::Line { to: [0.0, 0.0] },
                Seg2::Line { to: [1.0, 0.0] },
            ],
        };
        assert_eq!(contour_box(&quarter), ([0.0, 0.0], [1.0, 1.0]));
        // Three quarters of a turn, the long way from +x to +y clockwise.
        let long = Contour2::Path {
            start: [1.0, 0.0],
            segs: vec![
                Seg2::Arc {
                    to: [0.0, 1.0],
                    center: [0.0, 0.0],
                    radius: 1.0,
                    ccw: false,
                },
                Seg2::Line { to: [1.0, 0.0] },
            ],
        };
        assert_eq!(contour_box(&long), ([-1.0, -1.0], [1.0, 1.0]));
        let circle = Contour2::Circle {
            center: [5.0, 1.0],
            r: 2.0,
        };
        assert_eq!(contour_box(&circle), ([3.0, -1.0], [7.0, 3.0]));
    }

    #[test]
    fn tree_bounds_of_a_revolve_and_its_placements() {
        let b = bounds(&tube(), &IDENTITY).unwrap();
        assert_eq!(b.min, [0.0, -49.0, -49.0]);
        assert_eq!(b.max, [40.0, 49.0, 49.0]);
        // Stood on its aft end: x goes to -z, exactly.
        let stood = bounds(&tube(), &quarter_turns_y(1)).unwrap();
        assert_eq!(stood.min, [-49.0, -49.0, -40.0]);
        assert_eq!(stood.max, [49.0, 49.0, 0.0]);
        // A transform node inside composes with the one outside.
        let shifted = tube().moved(translation([180.0, 0.0, 0.0]));
        let b = bounds(&shifted, &quarter_turns_y(-1)).unwrap();
        assert_eq!(b.min, [-49.0, -49.0, 180.0]);
        assert_eq!(b.max, [49.0, 49.0, 220.0]);
    }

    #[test]
    fn tree_bounds_of_an_extrude_are_its_corners_under_any_turn() {
        let plate = Node::new(
            "plate",
            None,
            Op::Extrude {
                region: Region2 {
                    outer: Contour2::Path {
                        start: [0.0, 0.0],
                        segs: vec![
                            Seg2::Line { to: [100.0, 0.0] },
                            Seg2::Line { to: [90.0, 80.0] },
                            Seg2::Line { to: [50.0, 80.0] },
                            Seg2::Line { to: [0.0, 0.0] },
                        ],
                    },
                    holes: vec![],
                },
                height: 3.0,
            },
        );
        let b = bounds(&plate, &IDENTITY).unwrap();
        assert_eq!(b.min, [0.0, 0.0, 0.0]);
        assert_eq!(b.max, [100.0, 80.0, 3.0]);
        // Rolled a third of a turn about X, the box is that of the eight
        // turned corners and not of the turned box.
        let m = rot_x(2.0 * PI / 3.0);
        let b = bounds(&plate, &m).unwrap();
        let (sin, cos) = (2.0 * PI / 3.0).sin_cos();
        assert!((b.min[1] - 80.0 * cos - -3.0 * sin).abs() < 1e-9, "{b:?}");
        assert!((b.max[2] - 80.0 * sin).abs() < 1e-9, "{b:?}");
        assert!((b.min[2] - 3.0 * cos).abs() < 1e-9, "{b:?}");
        assert_eq!(b.max[1], 0.0);
    }

    #[test]
    fn tree_bounds_of_booleans() {
        let far = tube().moved(translation([30.0, 0.0, 0.0]));
        let union = Node::new("u", None, Op::Union(vec![tube(), far.clone()]));
        let b = bounds(&union, &IDENTITY).unwrap();
        assert_eq!((b.min[0], b.max[0]), (0.0, 70.0));
        // A cut never grows a part: the base alone sets the box.
        let cut = Node::new(
            "d",
            None,
            Op::Difference {
                base: Box::new(tube()),
                cutters: vec![far.clone()],
            },
        );
        assert_eq!(bounds(&cut, &IDENTITY), bounds(&tube(), &IDENTITY));
        let common = Node::new("i", None, Op::Intersection(vec![tube(), far]));
        let b = bounds(&common, &IDENTITY).unwrap();
        assert_eq!((b.min[0], b.max[0]), (30.0, 40.0));
        // Nothing to bound.
        assert_eq!(
            bounds(&Node::new("e", None, Op::Union(vec![])), &IDENTITY),
            None
        );
        let apart = tube().moved(translation([500.0, 0.0, 0.0]));
        let none = Node::new("n", None, Op::Intersection(vec![tube(), apart]));
        assert_eq!(bounds(&none, &IDENTITY), None);
        let mesh = Node::new(
            "m",
            None,
            Op::Mesh {
                positions: vec![[0.0, 0.0, 0.0], [1.0, 2.0, 3.0], [-1.0, 0.5, 0.0]],
                triangles: vec![[0, 1, 2]],
            },
        );
        let b = bounds(&mesh, &translation([10.0, 0.0, 0.0])).unwrap();
        assert_eq!(b.min, [9.0, 0.0, 0.0]);
        assert_eq!(b.max, [11.0, 2.0, 3.0]);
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
