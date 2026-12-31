//! The thinnest wall of a solid.
//!
//! From points all over each face a line goes straight into the material until
//! it comes out again. Where it comes out of a face that looks the other way,
//! the two are the sides of a wall. That is done on triangles, which are as fine
//! as needed; the thinnest few pairs of faces are then measured by the kernel,
//! exactly.

use std::collections::{BTreeMap, BTreeSet};

use rw_part::worker::{MESH_CHORD_MM, ThinWall};
use solidcraft_kernel::query::Query;
use solidcraft_kernel::{self as kernel, Body, FaceSurface, PointClass};

use super::Piece;
use crate::mesh::{self, Cut};
use crate::vector::{V3, add, cross, dist, dot, from_vec3, len, scale, sub, unit, vec3};

/// The sides of a wall look away from each other, but for a taper of so much:
/// the cosine of 45 degrees.
const OPPOSITE: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Two faces that meet are an edge and no wall, unless they are back to back
/// where they are measured, as the halves of a rod are: within a degree.
const BACK_TO_BACK: f64 = 0.999_848;

/// A line starts this far inside, in mm, and this far from a triangle's corner.
const IN: f64 = 1e-4;
const FROM_CORNER: f64 = 0.02;

/// About as many places of a solid are looked from, not counting the corners of
/// its triangles.
const PLACES: f64 = 20_000.0;

/// So many pairs of faces are measured exactly.
const MEASURED: usize = 24;

struct Triangle {
    face: usize,
    corners: [V3; 3],
    normal: V3,
}

/// The triangles in boxes of boxes, to find the ones a line meets.
struct Tree {
    /// A box, then either its two halves or its triangles.
    nodes: Vec<(V3, V3, Node)>,
    order: Vec<usize>,
}

enum Node {
    Halves(usize, usize),
    Leaf(usize, usize),
}

impl Tree {
    fn new(all: &[Triangle]) -> Tree {
        let mut tree = Tree {
            nodes: Vec::new(),
            order: (0..all.len()).collect(),
        };
        tree.split(all, 0, all.len());
        tree
    }

    fn split(&mut self, all: &[Triangle], from: usize, to: usize) -> usize {
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for t in &self.order[from..to] {
            for c in all[*t].corners {
                for i in 0..3 {
                    min[i] = min[i].min(c[i]);
                    max[i] = max[i].max(c[i]);
                }
            }
        }
        let here = self.nodes.len();
        self.nodes.push((min, max, Node::Leaf(from, to)));
        if to - from > 8 {
            let size = sub(max, min);
            let k = (0..3).fold(0, |a, b| if size[b] > size[a] { b } else { a });
            let middle = |t: &usize| all[*t].corners.iter().map(|c| c[k]).sum::<f64>();
            let half = (to - from) / 2;
            self.order[from..to]
                .select_nth_unstable_by(half, |a, b| middle(a).total_cmp(&middle(b)));
            let a = self.split(all, from, from + half);
            let b = self.split(all, from + half, to);
            self.nodes[here].2 = Node::Halves(a, b);
        }
        here
    }

    /// Where the line from `o` along `d` first comes out of the material.
    fn way_out(&self, all: &[Triangle], o: V3, d: V3) -> Option<(f64, usize)> {
        let mut best: Option<(f64, usize)> = None;
        let mut open = vec![0];
        while let Some(n) = open.pop() {
            let (min, max, what) = &self.nodes[n];
            let far = best.map_or(f64::INFINITY, |(t, _)| t);
            if !meets_box(o, d, *min, *max, far) {
                continue;
            }
            match what {
                Node::Halves(a, b) => open.extend([*a, *b]),
                Node::Leaf(from, to) => {
                    for t in &self.order[*from..*to] {
                        let tri = &all[*t];
                        if dot(tri.normal, d) <= 0.0 {
                            continue;
                        }
                        if let Some(s) = meets(tri, o, d)
                            && best.is_none_or(|(b, _)| s < b)
                        {
                            best = Some((s, *t));
                        }
                    }
                }
            }
        }
        best
    }
}

fn meets_box(o: V3, d: V3, min: V3, max: V3, far: f64) -> bool {
    const SLACK: f64 = 1e-9;
    let (mut from, mut to) = (0.0f64, far);
    for i in 0..3 {
        if d[i].abs() < 1e-15 {
            if o[i] < min[i] - SLACK || o[i] > max[i] + SLACK {
                return false;
            }
            continue;
        }
        let (a, b) = (
            (min[i] - SLACK - o[i]) / d[i],
            (max[i] + SLACK - o[i]) / d[i],
        );
        (from, to) = (from.max(a.min(b)), to.min(a.max(b)));
    }
    from <= to
}

fn meets(t: &Triangle, o: V3, d: V3) -> Option<f64> {
    let [a, b, c] = t.corners;
    let (u, v) = (sub(b, a), sub(c, a));
    let p = cross(d, v);
    let det = dot(u, p);
    if det == 0.0 {
        return None;
    }
    let from = sub(o, a);
    let q = cross(from, u);
    let (x, y) = (dot(from, p) / det, dot(d, q) / det);
    let s = dot(v, q) / det;
    let inside = x >= -1e-9 && y >= -1e-9 && x + y <= 1.0 + 1e-9;
    (inside && s > 0.0).then_some(s)
}

/// Places on a triangle: near its corners, in its middle, and in the middle of
/// the pieces it is cut into until none is longer than `apart`.
fn places(corners: [V3; 3], apart: f64) -> Vec<V3> {
    let middle = |t: [V3; 3]| scale(add(add(t[0], t[1]), t[2]), 1.0 / 3.0);
    let centre = middle(corners);
    let mut out: Vec<V3> = corners
        .iter()
        .map(|c| {
            let far = dist(*c, centre);
            let k = if far > 0.0 {
                (FROM_CORNER / far).min(0.3)
            } else {
                0.0
            };
            add(*c, scale(sub(centre, *c), k))
        })
        .collect();
    let mut open = vec![corners];
    while let Some([a, b, c]) = open.pop() {
        let sides = [dist(a, b), dist(b, c), dist(c, a)];
        let k = (0..3).fold(0, |i, j| if sides[j] > sides[i] { j } else { i });
        if sides[k] <= apart {
            out.push(middle([a, b, c]));
            continue;
        }
        let [p, q, r] = [[a, b, c], [b, c, a], [c, a, b]][k];
        let m = scale(add(p, q), 0.5);
        open.extend([[p, m, r], [m, q, r]]);
    }
    out
}

/// A wall as the triangles have it.
#[derive(Clone, Copy)]
struct Seen {
    thickness: f64,
    from: V3,
    to: V3,
}

/// The thinnest place between each two faces, the lesser first.
fn walls(cut: &Cut, near: &BTreeSet<(usize, usize)>) -> Vec<((usize, usize), Seen)> {
    let mut all = Vec::new();
    for (face, triangles) in cut.faces.iter().enumerate() {
        for t in triangles {
            let corners = t.map(|i| cut.points[i]);
            let normal = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
            if let Some(normal) = unit(normal) {
                all.push(Triangle {
                    face,
                    corners,
                    normal,
                });
            }
        }
    }
    let area = |t: &Triangle| {
        let [a, b, c] = t.corners;
        len(cross(sub(b, a), sub(c, a))) / 2.0
    };
    let whole: f64 = all.iter().map(area).sum();
    let apart = (2.0 * whole / PLACES).sqrt().max(0.05);
    let tree = Tree::new(&all);
    let mut best: BTreeMap<(usize, usize), Seen> = BTreeMap::new();
    for t in &all {
        let into = scale(t.normal, -1.0);
        for p in places(t.corners, apart) {
            let o = add(p, scale(into, IN));
            let Some((s, out)) = tree.way_out(&all, o, into) else {
                continue;
            };
            let other = &all[out];
            let pair = (t.face.min(other.face), t.face.max(other.face));
            let least = match t.face != other.face && near.contains(&pair) {
                true => BACK_TO_BACK,
                false => OPPOSITE,
            };
            if dot(other.normal, into) < least {
                continue;
            }
            let seen = Seen {
                thickness: s + IN,
                from: p,
                to: add(o, scale(into, s)),
            };
            let kept = best.entry(pair).or_insert(seen);
            if seen.thickness < kept.thickness {
                *kept = seen;
            }
        }
    }
    best.into_iter().collect()
}

/// The faces that share an edge or a corner.
fn neighbours(body: &Body) -> BTreeSet<(usize, usize)> {
    let topology = body.topology();
    let mut at: BTreeMap<u64, BTreeSet<usize>> = BTreeMap::new();
    let mut out = BTreeSet::new();
    let mut together = |faces: &BTreeSet<usize>| {
        for a in faces {
            out.extend(faces.range(a + 1..).map(|b| (*a, *b)));
        }
    };
    for e in 0..topology.edge_count() {
        let faces: BTreeSet<usize> = topology.edge_faces(e).into_iter().collect();
        together(&faces);
        for v in topology.edge_vertices(e).into_iter().flatten() {
            at.entry(u64::from(v)).or_default().extend(&faces);
        }
    }
    at.values().for_each(together);
    out
}

/// The faces of a rod or a ball, which are as far apart as it is wide.
fn rod(body: &Body, (f, g): (usize, usize), seen: &Seen) -> Option<Seen> {
    let radius = |f: usize| match kernel::face_surface(body, f)? {
        FaceSurface::Cylinder { radius, .. } | FaceSurface::Sphere { radius, .. } => Some(radius),
        _ => None,
    };
    let (r, other) = (radius(f)?, radius(g)?);
    let near = (2.0 * r - seen.thickness).abs() < 5.0 * MESH_CHORD_MM;
    (near && (r - other).abs() < 1e-6).then_some(Seen {
        thickness: 2.0 * r,
        ..*seen
    })
}

/// The distance the kernel measures between the two faces, if that is through a
/// wall: from one face straight into the material and out of the other. Round a
/// pipe it may be somewhere else than where the wall was seen.
fn between(body: &Body, (f, g): (usize, usize), seen: &Seen) -> Result<Option<Seen>, String> {
    let found = kernel::faces_closest(body, &[f], body, &[g]).map_err(|e| e.to_string())?;
    let Some(d) = found.filter(|d| d.distance <= seen.thickness + MESH_CHORD_MM) else {
        return Ok(None);
    };
    let (from, to) = (from_vec3(d.from), from_vec3(d.to));
    let Some(along) = unit(sub(to, from)) else {
        return Ok(None);
    };
    let look = Query::of(body);
    let outward = |f: usize, p: V3| {
        let uv = look.face_uv(f, vec3(p), 1e-3)?;
        look.face_normal(f, uv).map(from_vec3)
    };
    let (Some(m), Some(n)) = (outward(f, from), outward(g, to)) else {
        return Ok(None);
    };
    let middle = vec3(scale(add(from, to), 0.5));
    let class = body.classify_point(middle).map_err(|e| e.to_string())?;
    let through = dot(m, along) <= -OPPOSITE && dot(n, along) >= OPPOSITE;
    // On the surface it may be: two rims are as near as the walls below them.
    Ok((class != PointClass::Outside && through).then_some(Seen {
        thickness: d.distance,
        from,
        to,
    }))
}

/// # Errors
/// Why it cannot be told.
pub fn thinnest(id: &str, pieces: &[Piece]) -> Result<ThinWall, String> {
    let mut best: Option<(Seen, [String; 2])> = None;
    let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in pieces {
        let (a, b) = p.reach.ok_or("the kernel gives no box for it")?;
        for i in 0..3 {
            (min[i], max[i]) = (min[i].min(a[i]), max[i].max(b[i]));
        }
        let cut = mesh::cut(&p.body, MESH_CHORD_MM).map_err(|e| e.message)?;
        let near = neighbours(&p.body);
        let mut seen = walls(&cut, &near);
        seen.sort_by(|a, b| a.1.thickness.total_cmp(&b.1.thickness));
        let mut thin: Option<((usize, usize), Seen)> = None;
        for (pair, s) in seen.into_iter().take(MEASURED) {
            // Between two places the wall may be thinner than at either, but
            // not by that much.
            if thin.is_some_and(|(_, t)| s.thickness > 2.0 * t.thickness + 1.0) {
                break;
            }
            let exact = match pair.0 == pair.1 || near.contains(&pair) {
                true => rod(&p.body, pair, &s),
                false => between(&p.body, pair, &s)?,
            };
            let s = exact.unwrap_or(s);
            if thin.is_none_or(|(_, t)| s.thickness < t.thickness) {
                thin = Some((pair, s));
            }
        }
        if let Some(((f, g), s)) = thin
            && best.as_ref().is_none_or(|(b, _)| s.thickness < b.thickness)
        {
            best = Some((s, [p.face(f), p.face(g)]));
        }
    }
    let (s, faces) =
        best.ok_or_else(|| format!("no two faces of `{id}` are the sides of a wall"))?;
    Ok(ThinWall {
        thickness: s.thickness,
        between: [s.from, s.to],
        faces,
        min,
        max,
    })
}
