//! The thinnest wall of a solid.
//!
//! From points all over each face a line goes straight into the material until
//! it comes out again. Where it comes out of a face that looks the other way,
//! the two are the sides of a wall. At the bottom of a groove, the corner of a
//! hole or the end of a drill's tip no face looks the way the wall is thin, so
//! from there the nearest other face is looked for. That is done on triangles,
//! which are as fine as needed; the thinnest few pairs of faces are then measured
//! by the kernel, exactly.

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

/// Rounding puts two faces in one place this far past each other, in mm.
const PAST: f64 = 1e-6;
const FROM_CORNER: f64 = 0.02;

/// About as many places of a solid are looked from, not counting the corners of
/// its triangles.
const PLACES: f64 = 20_000.0;

/// So many pairs of faces are measured exactly.
const MEASURED: usize = 24;

/// Faces that turn by more than this where they meet may both lean too far from
/// the wall between that line and another face: the cosine of 40 degrees. And the
/// same for a tip, from the middle of what is round it: of 20 degrees.
const FOLDED: f64 = 0.766;
const POINTED: f64 = 0.94;

struct Triangle {
    face: usize,
    /// The numbers of its corners, one for each place.
    of: [usize; 3],
    /// The same as its face numbers them.
    own: [usize; 3],
    corners: [V3; 3],
    normal: V3,
    /// The sides it has in the bottom of a groove, each from a corner to the next.
    groove: [bool; 3],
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

    /// Where the line from `o`, [`IN`] inside the material, along `d` first comes
    /// out of it: behind `o` when the material ends sooner than that.
    fn way_out(&self, all: &[Triangle], o: V3, d: V3) -> Option<(f64, usize)> {
        let back = -IN - PAST;
        let mut best: Option<(f64, usize)> = None;
        let mut behind: Option<(f64, usize)> = None;
        // Where it comes in: before it is out only if it starts outside.
        let mut comes_in = f64::INFINITY;
        let mut open = vec![0];
        while let Some(n) = open.pop() {
            let (min, max, what) = &self.nodes[n];
            let far = best.map_or(f64::INFINITY, |(t, _)| t);
            if !meets_box(o, d, *min, *max, [back, far]) {
                continue;
            }
            match what {
                Node::Halves(a, b) => open.extend([*a, *b]),
                Node::Leaf(from, to) => {
                    for t in &self.order[*from..*to] {
                        let tri = &all[*t];
                        let Some(s) = meets(tri, o, d).filter(|s| *s >= back) else {
                            continue;
                        };
                        let out = dot(tri.normal, d);
                        if s <= 0.0 {
                            if out >= OPPOSITE && behind.is_none_or(|(b, _)| s < b) {
                                behind = Some((s, *t));
                            }
                        } else if out > 0.0 {
                            if best.is_none_or(|(b, _)| s < b) {
                                best = Some((s, *t));
                            }
                        } else {
                            comes_in = comes_in.min(s);
                        }
                    }
                }
            }
        }
        let outside = best.is_none_or(|(s, _)| comes_in < s);
        behind.filter(|_| outside).or(best)
    }

    /// The place nearest to `p` and nearer than `far` that `is_wall` takes, by
    /// its triangle.
    fn nearest(
        &self,
        all: &[Triangle],
        p: V3,
        mut far: f64,
        is_wall: &dyn Fn(&Triangle, V3) -> bool,
    ) -> Option<(usize, V3)> {
        let mut best = None;
        let mut open = vec![0];
        while let Some(n) = open.pop() {
            let (min, max, what) = &self.nodes[n];
            let off = [0, 1, 2].map(|i| (min[i] - p[i]).max(p[i] - max[i]).max(0.0));
            if len(off) >= far {
                continue;
            }
            match what {
                Node::Halves(a, b) => open.extend([*a, *b]),
                Node::Leaf(from, to) => {
                    for t in &self.order[*from..*to] {
                        let q = on_triangle(p, all[*t].corners);
                        if dist(p, q) < far && is_wall(&all[*t], q) {
                            far = dist(p, q);
                            best = Some((*t, q));
                        }
                    }
                }
            }
        }
        best
    }
}

/// The point of a side nearest to `p`.
fn on_side(p: V3, a: V3, b: V3) -> V3 {
    let along = sub(b, a);
    let long = dot(along, along);
    let k = if long > 0.0 {
        (dot(sub(p, a), along) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    add(a, scale(along, k))
}

/// The point of a triangle nearest to `p`.
fn on_triangle(p: V3, [a, b, c]: [V3; 3]) -> V3 {
    let normal = cross(sub(b, a), sub(c, a));
    let over = |a: V3, b: V3| dot(cross(sub(b, a), sub(p, a)), normal) >= 0.0;
    if let Some(n) = unit(normal)
        && over(a, b)
        && over(b, c)
        && over(c, a)
    {
        return sub(p, scale(n, dot(sub(p, a), n)));
    }
    let sides = [on_side(p, a, b), on_side(p, b, c), on_side(p, c, a)];
    sides[1..].iter().fold(
        sides[0],
        |m, q| {
            if dist(p, *q) < dist(p, m) { *q } else { m }
        },
    )
}

fn meets_box(o: V3, d: V3, min: V3, max: V3, [mut from, mut to]: [f64; 2]) -> bool {
    const SLACK: f64 = 1e-9;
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
    inside.then_some(s)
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
    /// It was seen from where faces meet, and not from the middle of one.
    from_edge: bool,
}

type Pair = (usize, usize);

/// Two faces, the lesser first.
fn pair(f: usize, g: usize) -> Pair {
    (f.min(g), f.max(g))
}

fn triangles(cut: &Cut) -> Vec<Triangle> {
    // The kernel's own triangles have a corner for each face that meets there.
    let mut at: BTreeMap<[u64; 3], usize> = BTreeMap::new();
    let one: Vec<usize> = (cut.points.iter().enumerate())
        .map(|(i, p)| *at.entry(p.map(|c| (c + 0.0).to_bits())).or_insert(i))
        .collect();
    let mut all = Vec::new();
    for (face, triangles) in cut.faces.iter().enumerate() {
        for t in triangles {
            let corners = t.map(|i| cut.points[i]);
            let normal = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
            if let Some(normal) = unit(normal) {
                all.push(Triangle {
                    face,
                    of: t.map(|i| one[i]),
                    own: *t,
                    corners,
                    normal,
                    groove: [false; 3],
                });
            }
        }
    }
    all
}

/// Places where faces meet with the material on the far side of them.
struct Folds {
    /// Along the bottom of a groove: its line, and for the face on either side a
    /// triangle and the way along it, off the line.
    grooves: Vec<([V3; 2], [(usize, V3); 2])>,
    /// At the bottom of a pit: where, and the triangles round it.
    pits: Vec<(V3, Vec<usize>)>,
    /// The faces that end in a tip of their own.
    pointed: BTreeSet<usize>,
}

impl Folds {
    fn of(all: &mut [Triangle]) -> Folds {
        let mut out = Folds {
            grooves: Vec::new(),
            pits: Vec::new(),
            pointed: BTreeSet::new(),
        };
        let mut sides: BTreeMap<[usize; 2], (usize, usize)> = BTreeMap::new();
        let mut round: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (t, tri) in all.iter().enumerate() {
            for k in 0..3 {
                sides.insert([tri.of[k], tri.of[(k + 1) % 3]], (t, k));
                round.entry(tri.of[k]).or_default().push(t);
            }
        }
        for ([a, b], (t, k)) in &sides {
            let Some((u, l)) = sides.get(&[*b, *a]).filter(|_| a < b) else {
                continue;
            };
            let (p, q) = (&all[*t], &all[*u]);
            let ends = [p.corners[*k], p.corners[(k + 1) % 3]];
            let over = dot(sub(q.corners[(l + 2) % 3], ends[0]), p.normal);
            let Some(along) = unit(sub(ends[1], ends[0])) else {
                continue;
            };
            if over > 0.0 && dot(p.normal, q.normal) < FOLDED {
                let off = [(*t, cross(p.normal, along)), (*u, cross(along, q.normal))];
                out.grooves.push((ends, off));
                (all[*t].groove[*k], all[*u].groove[*l]) = (true, true);
            }
        }
        for (i, near) in round {
            let normals = near.iter().map(|t| all[*t].normal);
            let Some(middle) = unit(normals.clone().fold([0.0; 3], add)) else {
                continue;
            };
            if normals.map(|n| dot(n, middle)).fold(1.0, f64::min) >= POINTED {
                continue;
            }
            let (mut high, mut low, mut at) = (f64::INFINITY, f64::NEG_INFINITY, None);
            for t in &near {
                let tri = &all[*t];
                let own = (0..3).find(|k| tri.of[*k] == i).unwrap_or(0);
                for k in [1, 2] {
                    let up = dot(sub(tri.corners[(own + k) % 3], tri.corners[own]), middle);
                    (high, low) = (high.min(up), low.max(up));
                }
                at = Some(tri.corners[own]);
            }
            let face = near.first().map(|t| all[*t].face);
            if let (true, Some(at)) = (high > 0.0, at) {
                out.pits.push((at, near));
            } else if low < 0.0
                && let Some(f) = face.filter(|f| near.iter().all(|t| all[*t].face == *f))
            {
                out.pointed.insert(f);
            }
        }
        out
    }
}

struct Look<'a> {
    cut: &'a Cut,
    all: Vec<Triangle>,
    folds: Folds,
    tree: Tree,
    near: &'a BTreeSet<Pair>,
    /// The thinnest place between each two faces, seen from a face and from
    /// where faces meet.
    best: BTreeMap<(Pair, bool), Seen>,
    /// The widest place across a face that ends in a tip.
    across: Option<(Pair, Seen)>,
}

impl Look<'_> {
    fn new<'a>(cut: &'a Cut, near: &'a BTreeSet<Pair>) -> Look<'a> {
        let mut all = triangles(cut);
        Look {
            cut,
            folds: Folds::of(&mut all),
            tree: Tree::new(&all),
            all,
            near,
            best: BTreeMap::new(),
            across: None,
        }
    }

    fn keep(&mut self, pair: Pair, seen: Seen) {
        let kept = self.best.entry((pair, seen.from_edge)).or_insert(seen);
        if seen.thickness < kept.thickness {
            *kept = seen;
        }
    }

    /// The normal of the surface at a place on a triangle.
    fn normal(&self, t: &Triangle, p: V3) -> V3 {
        let [a, b, c] = t.corners;
        let part = |a: V3, b: V3| dot(cross(sub(b, a), sub(p, a)), t.normal);
        let parts = [part(b, c), part(c, a), part(a, b)];
        let known = &self.cut.normals[t.face];
        let sum = (0..3).fold([0.0; 3], |n, k| {
            let of = known.get(&t.own[k]).copied().unwrap_or(t.normal);
            add(n, scale(of, parts[k]))
        });
        unit(sum).unwrap_or(t.normal)
    }

    /// From places all over the faces, straight in.
    fn from_faces(&mut self) {
        let area = |t: &Triangle| {
            let [a, b, c] = t.corners;
            len(cross(sub(b, a), sub(c, a))) / 2.0
        };
        let whole: f64 = self.all.iter().map(area).sum();
        let apart = (2.0 * whole / PLACES).sqrt().max(0.05);
        for i in 0..self.all.len() {
            let t = &self.all[i];
            let (face, into) = (t.face, scale(t.normal, -1.0));
            for p in places(t.corners, apart) {
                let (t, o) = (&self.all[i], add(p, scale(into, IN)));
                let Some((s, out)) = self.tree.way_out(&self.all, o, into) else {
                    continue;
                };
                let other = &self.all[out];
                let pair = pair(face, other.face);
                let looks = dot(other.normal, into);
                let to = add(o, scale(into, s));
                // Of two round faces that touch the facets lean, where the faces
                // themselves do not.
                let back_to_back = || {
                    let m = self.normal(t, p);
                    -dot(m, self.normal(other, to)) >= BACK_TO_BACK
                };
                let meet = face != other.face && self.near.contains(&pair);
                if looks < OPPOSITE || meet && looks < BACK_TO_BACK && !back_to_back() {
                    continue;
                }
                let seen = Seen {
                    thickness: (s + IN).max(0.0),
                    from: p,
                    to,
                    from_edge: false,
                };
                // Across its own tip a face is as thin as one likes.
                if face == other.face && self.folds.pointed.contains(&face) && !back_to_back() {
                    if (self.across).is_none_or(|(_, w)| seen.thickness > w.thickness) {
                        self.across = Some((pair, seen));
                    }
                    continue;
                }
                self.keep(pair, seen);
            }
        }
    }

    /// From the bottoms of grooves and pits to the nearest other face. Only what
    /// may be thinner than all that is known is looked for.
    fn from_folds(&mut self) {
        let least = self.best.values().map(|s| s.thickness);
        let far = 1.1 * least.fold(f64::INFINITY, f64::min) + MESH_CHORD_MM;
        for i in 0..self.folds.grooves.len() {
            let ([a, b], sides) = self.folds.grooves[i];
            let Some(along) = unit(sub(b, a)) else {
                continue;
            };
            let faces = sides.map(|(t, _)| self.all[t].face);
            let long = dist(a, b);
            let edge = (FROM_CORNER / long).min(0.3);
            let parts = (long / 0.5).ceil().clamp(1.0, 1000.0) as usize;
            let middles = (0..parts).map(|k| (k as f64 + 0.5) / parts as f64);
            for k in middles.chain([edge, 1.0 - edge]) {
                let p = add(a, scale(sub(b, a), k));
                // A face that meets both where the groove ends is no wall.
                let other = |t: &Triangle| {
                    !faces.contains(&t.face)
                        && !faces.iter().all(|f| self.near.contains(&pair(*f, t.face)))
                };
                let shortest = |d: V3| {
                    dot(d, along).abs() <= OPPOSITE && sides.iter().all(|(_, w)| dot(*w, d) < PAST)
                };
                self.from_fold(p, faces[0], far, &other, &shortest);
            }
        }
        for i in 0..self.folds.pits.len() {
            let (p, round) = &self.folds.pits[i];
            let (p, round) = (*p, round.clone());
            let faces: BTreeSet<usize> = round.iter().map(|t| self.all[*t].face).collect();
            let corners: Vec<V3> = round.iter().flat_map(|t| self.all[*t].corners).collect();
            let other = |t: &Triangle| !faces.contains(&t.face);
            let shortest = |d: V3| corners.iter().all(|c| dot(sub(*c, p), d) < PAST);
            let Some(face) = faces.first() else { continue };
            self.from_fold(p, *face, far, &other, &shortest);
        }
    }

    fn from_fold(
        &mut self,
        p: V3,
        face: usize,
        far: f64,
        other: &dyn Fn(&Triangle) -> bool,
        shortest: &dyn Fn(V3) -> bool,
    ) {
        let found = self.tree.nearest(&self.all, p, far, &|t, q| {
            // Two places that touch have no way between them to look along.
            let d = unit(sub(q, p)).filter(|_| dist(p, q) > PAST);
            let Some(d) = d else { return other(t) };
            // Of a groove across from it no face looks this way either.
            let groove = |k: usize| {
                let [a, b] = [t.corners[k], t.corners[(k + 1) % 3]];
                t.groove[k] && dist(on_side(q, a, b), q) < PAST
            };
            let faces_it = dot(t.normal, d) >= OPPOSITE || (0..3).any(groove);
            faces_it && other(t) && shortest(d)
        });
        let Some((t, q)) = found else { return };
        let thickness = dist(p, q);
        // All of it has to be inside.
        if let Some(d) = unit(sub(q, p)).filter(|_| thickness > 2.0 * IN) {
            let out = self.tree.way_out(&self.all, add(p, scale(d, IN)), d);
            if out.is_none_or(|(s, _)| s + IN < thickness - PAST) {
                return;
            }
        }
        let pair = pair(face, self.all[t].face);
        self.keep(
            pair,
            Seen {
                thickness,
                from: p,
                to: q,
                from_edge: true,
            },
        );
    }
}

/// The faces that share an edge or a corner.
fn neighbours(body: &Body) -> BTreeSet<Pair> {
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
fn rod(body: &Body, (f, g): Pair, seen: &Seen) -> Option<Seen> {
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
fn between(body: &Body, (f, g): Pair, seen: &Seen) -> Result<Option<Seen>, String> {
    let found = kernel::faces_closest(body, &[f], body, &[g]).map_err(|e| e.to_string())?;
    let Some(d) = found.filter(|d| d.distance <= seen.thickness + MESH_CHORD_MM) else {
        return Ok(None);
    };
    let (from, to) = (from_vec3(d.from), from_vec3(d.to));
    let exact = Some(Seen {
        thickness: d.distance,
        from,
        to,
        ..*seen
    });
    // What was seen from a groove is as good as measured: the kernel's answer is
    // the same place or one along the same line. So is one where they touch.
    if seen.from_edge || d.distance < PAST {
        let same = (d.distance - seen.thickness).abs() <= 2.0 * MESH_CHORD_MM;
        return Ok(exact.filter(|_| same));
    }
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
    Ok(exact.filter(|_| class != PointClass::Outside && through))
}

/// # Errors
/// Why it cannot be told.
pub fn thinnest(id: &str, pieces: &[Piece]) -> Result<ThinWall, String> {
    let mut best: Option<(Seen, [String; 2])> = None;
    let mut across: Option<(Seen, [String; 2])> = None;
    let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in pieces {
        let (a, b) = p.reach.ok_or("the kernel gives no box for it")?;
        for i in 0..3 {
            (min[i], max[i]) = (min[i].min(a[i]), max[i].max(b[i]));
        }
        let cut = mesh::cut(&p.body, MESH_CHORD_MM).map_err(|e| e.message)?;
        let near = neighbours(&p.body);
        let mut look = Look::new(&cut, &near);
        look.from_faces();
        look.from_folds();
        let mut seen: Vec<(Pair, Seen)> = look.best.iter().map(|(k, s)| (k.0, *s)).collect();
        // Of two that are as thin the one between the faces themselves says more.
        let rank = |s: &Seen| s.thickness + if s.from_edge { PAST } else { 0.0 };
        seen.sort_by(|a, b| rank(&a.1).total_cmp(&rank(&b.1)));
        let mut thin: Option<(Pair, Seen)> = None;
        for (pair, s) in seen.into_iter().take(MEASURED) {
            // Between two places the wall may be thinner than at either, but
            // not by that much.
            if thin.is_some_and(|(_, t)| s.thickness > 2.0 * t.thickness + 1.0) {
                break;
            }
            let meet = pair.0 == pair.1 || near.contains(&pair);
            // Two that meet are nowhere apart, which says something only of a
            // wall that is next to nothing where it was seen.
            let touch = pair.0 != pair.1 && s.thickness <= 2.0 * MESH_CHORD_MM;
            let exact = match meet {
                true => rod(&p.body, pair, &s),
                false => None,
            };
            let exact = match exact {
                None if !meet || touch => between(&p.body, pair, &s)?,
                known => known,
            };
            let s = exact.unwrap_or(s);
            if thin.is_none_or(|(_, t)| rank(&s) < rank(&t)) {
                thin = Some((pair, s));
            }
        }
        let named = |((f, g), s): (Pair, Seen)| (s, [p.face(f), p.face(g)]);
        if let Some(t) = thin
            && best
                .as_ref()
                .is_none_or(|(b, _)| t.1.thickness < b.thickness)
        {
            best = Some(named(t));
        }
        if let Some(t) = look.across
            && (across.as_ref()).is_none_or(|(b, _)| t.1.thickness > b.thickness)
        {
            across = Some(named(t));
        }
    }
    // A cone has no sides of a wall and is as thick as it is wide.
    let (s, faces) = (best.or(across))
        .ok_or_else(|| format!("no two faces of `{id}` are the sides of a wall"))?;
    Ok(ThinWall {
        thickness: s.thickness,
        between: [s.from, s.to],
        faces,
        min,
        max,
    })
}
