//! Holds a round or a chamfer against the edge it was asked for.
//!
//! The kernel gives a sound solid also where a round is larger than what it
//! rounds: on a wall of 2 mm with one edge rounded already, 6 mm on the other
//! edge takes the first round and the top of the wall with it. The volume fits,
//! so [`crate::trust`] sees nothing. What a good one leaves is known without
//! knowing its shape:
//!
//! - A face that does not touch a rounded edge is still there, if smaller.
//! - With `keep_edges`, the far edge of each face beside a rounded edge is where
//!   it was. The new face may end on it and not pass it.
//! - The new face touches one of the two faces at least.
//!
//! An edge only counts as far where the face ends with it: the rim of a hole
//! that a round cuts into is no end of the face.

use solidcraft_doc::{ModelBody, ModelState, naming};
use solidcraft_kernel::query::Query;
use solidcraft_kernel::{self as kernel, Members};

use crate::fault::{Code, Fault};
use crate::label::place;
use crate::trust::suspect;
use crate::vector::{V3, add, dist, dot, from_vec3, scale, sub, unit, vec3};

/// Closer than this to a face is on it, in mm.
const ON: f64 = 1e-4;
/// Two normals with this cosine between them are one.
const SMOOTH: f64 = 0.999;
/// A round takes nothing farther from its edge than this many times its size. An
/// edge has to be sharper than 15 degrees for more.
const REACH: f64 = 8.0;
/// Where along an edge it is looked at.
const ALONG: [f64; 5] = [0.1, 0.3, 0.5, 0.7, 0.9];
/// How many places behind an edge are looked at for the rest of its face.
const BEHIND: usize = 24;
/// The sag of the chords that stand for an edge, in mm.
const SAG: f64 = 0.05;

/// What was asked for.
#[derive(Clone, Debug)]
pub struct Blend {
    /// The picked edges: the body, and the edge in it.
    pub spots: Vec<(usize, usize)>,
    /// Edges that go on smoothly from them are taken too.
    pub chain: bool,
    /// `overflow` is `keep_edges`.
    pub keep: bool,
    /// The largest radius or distance.
    pub size: f64,
    /// `fillet` or `chamfer`.
    pub what: &'static str,
}

/// An edge of the body as it was.
struct Edge {
    at: usize,
    ends: Option<[u32; 2]>,
    faces: Vec<usize>,
    points: Vec<V3>,
}

impl Edge {
    fn touches(&self, other: &Edge) -> bool {
        let (Some(a), Some(b)) = (self.ends, other.ends) else {
            return false;
        };
        a.iter().any(|v| b.contains(v))
    }

    fn closes(&self) -> bool {
        self.ends.is_none_or(|[a, b]| a == b)
    }

    /// The nearest point of it to `p`, by its chords.
    fn near(&self, p: V3) -> f64 {
        let all = self.points.windows(2).map(|w| {
            let d = sub(w[1], w[0]);
            let t = (dot(sub(p, w[0]), d) / dot(d, d).max(1e-18)).clamp(0.0, 1.0);
            dist(p, add(w[0], scale(d, t)))
        });
        all.fold(f64::INFINITY, f64::min)
    }
}

fn edge(q: &Query<'_>, body: &kernel::Body, at: usize) -> Option<Edge> {
    let points = q.edge_points(at, SAG)?;
    Some(Edge {
        at,
        ends: body.topology().edge_vertices(at),
        faces: q.edge_faces(at),
        points: points.into_iter().map(|(_, p)| from_vec3(p)).collect(),
    })
}

/// Everything about one body: as it was, and with what was made of it.
struct Look<'a> {
    asked: &'a Blend,
    old: &'a ModelBody,
    was: Query<'a>,
    now: Query<'a>,
    /// Those that were to be rounded.
    rounded: Vec<Edge>,
}

/// Refuses a round or chamfer that is larger than what it is on.
///
/// # Errors
/// Which edge it was too large for, and what it took with it.
pub fn holds(asked: &Blend, before: &ModelState, after: &ModelState) -> Result<(), Fault> {
    let mut bodies: Vec<usize> = asked.spots.iter().map(|(b, _)| *b).collect();
    bodies.dedup();
    for b in bodies {
        let old = &before.bodies[b];
        let new = after.bodies.iter().find(|n| n.name == old.name);
        let new = new.ok_or_else(|| suspect("the body is gone"))?;
        let picked = asked.spots.iter().filter(|(of, _)| *of == b);
        let mut edges: Vec<usize> = picked.map(|(_, e)| *e).collect();
        if asked.chain {
            edges = chain(&old.body, &edges)?;
        }
        let was = Query::of(&old.body);
        let rounded = edges.iter().filter_map(|e| edge(&was, &old.body, *e));
        let look = Look {
            asked,
            old,
            now: Query::of(&new.body),
            rounded: rounded.collect(),
            was,
        };
        look.far_edges_stay()?;
        look.other_faces_stay(new)?;
    }
    Ok(())
}

/// The edges with those that go on from them.
pub fn chain(body: &kernel::Body, edges: &[usize]) -> Result<Vec<usize>, Fault> {
    let middle = |e: &usize| {
        let at = kernel::edge_middle(body, *e).map_err(Fault::kernel)?;
        at.ok_or_else(|| Fault::kernel("an edge has no middle"))
    };
    let at = edges.iter().map(middle).collect::<Result<Vec<_>, _>>()?;
    kernel::tangent_chain_edges(body, &at).map_err(Fault::kernel)
}

impl Look<'_> {
    /// Refuses with `why` what is too large for the edge `e`.
    fn too_large(&self, e: &Edge, why: &str) -> Fault {
        let at = kernel::edge_middle(&self.old.body, e.at).ok().flatten();
        let at = at.map_or(e.points[e.points.len() / 2], from_vec3);
        Fault::new(
            Code::NotTrusted,
            format!(
                "the {} is larger than the faces beside its edges allow, at the edge at {}: {why}",
                self.asked.what,
                place(at)
            ),
        )
    }

    fn far_edges_stay(&self) -> Result<(), Fault> {
        for e in &self.rounded {
            let mut touched = Vec::new();
            for f in &e.faces {
                touched.push(self.far_edges_of(e, *f)?);
            }
            if touched.len() == 2 && !touched.contains(&true) {
                let why = "it would touch neither of the two faces";
                return Err(self.too_large(e, why));
            }
        }
        Ok(())
    }

    /// Whether the new face at `e` touches the face `f`, as far as the other edges
    /// of `f` tell.
    fn far_edges_of(&self, e: &Edge, f: usize) -> Result<bool, Fault> {
        let mut seen = false;
        let mut touches = false;
        for i in kernel::face_edge_indices(&self.old.body, f) {
            if self.rounded.iter().any(|r| r.at == i) {
                continue;
            }
            let Some(far) = edge(&self.was, &self.old.body, i) else {
                continue;
            };
            // A seam is no end of its face.
            if far.faces.iter().all(|g| *g == f) && far.faces.len() > 1 {
                continue;
            }
            for q in self.places(i) {
                let away = e.near(q);
                if away > REACH * self.asked.size {
                    touches = true;
                    continue;
                }
                let Some((p, inside)) = self.foot(e, q)? else {
                    continue;
                };
                if !inside {
                    continue;
                }
                seen = true;
                let there = self.now.faces_at(vec3(q), ON);
                if there.is_empty() {
                    if self.asked.keep
                        && !far.touches(e)
                        && !self.by_another(e, &far, q, away)?
                        && !self.goes_on(f, p, q)
                    {
                        let why = format!("it would take the edge at {} away", place(q));
                        return Err(self.too_large(e, &why));
                    }
                    continue;
                }
                let own = normal(&self.was, f, q);
                let same = |g: usize| {
                    let (Some(a), Some(b)) = (own, normal(&self.now, g, q)) else {
                        return true;
                    };
                    dot(a, b) > SMOOTH
                };
                touches |= there.iter().any(|(_, g)| same(*g));
            }
        }
        Ok(touches || !seen)
    }

    /// Places on the edge `i`.
    fn places(&self, i: usize) -> Vec<V3> {
        let Some([a, b]) = self.was.edge_interval(i) else {
            return Vec::new();
        };
        let at = ALONG.iter().map(|k| a + k * (b - a));
        at.filter_map(|t| self.was.edge_at(i, t))
            .map(|(p, _)| from_vec3(p))
            .collect()
    }

    /// The point of `e` nearest to `q`, and whether it is between its ends.
    fn foot(&self, e: &Edge, q: V3) -> Result<Option<(V3, bool)>, Fault> {
        let found = kernel::edge_closest_point(&self.old.body, e.at, vec3(q));
        let Some(p) = found.map_err(Fault::kernel)?.map(from_vec3) else {
            return Ok(None);
        };
        let end = |p: V3| {
            let [a, b] = [e.points[0], e.points[e.points.len() - 1]];
            dist(p, a).min(dist(p, b)) < 1e-6
        };
        Ok(Some((p, e.closes() || !end(p))))
    }

    /// Whether `q`, on the edge `far`, may have gone with another of the rounded
    /// edges, one that `far` ends at or that ends before `q`.
    fn by_another(&self, e: &Edge, far: &Edge, q: V3, away: f64) -> Result<bool, Fault> {
        for o in self.rounded.iter().filter(|o| o.at != e.at) {
            if o.near(q) > away + 1e-6 {
                continue;
            }
            if far.touches(o) || self.foot(o, q)?.is_some_and(|(_, inside)| !inside) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the face `f` goes on behind `q`, seen from `p`.
    fn goes_on(&self, f: usize, p: V3, q: V3) -> bool {
        let Some(way) = unit(sub(q, p)) else {
            return false;
        };
        let Ok(b) = self.old.body.exact_bounds() else {
            return false;
        };
        let step = dist(from_vec3(b.min), from_vec3(b.max)) / BEHIND as f64;
        (1..=BEHIND).any(|k| {
            let x = add(q, scale(way, step * k as f64));
            self.was.face_contains(f, vec3(x), ON)
        })
    }

    fn other_faces_stay(&self, new: &ModelBody) -> Result<(), Fault> {
        let body = &self.old.body;
        let names = naming::face_names(self.old);
        let left = naming::face_names(new);
        let ends: Vec<u32> = self
            .rounded
            .iter()
            .filter_map(|e| e.ends)
            .flatten()
            .collect();
        let mut beside: Vec<usize> = self.rounded.iter().flat_map(|e| e.faces.clone()).collect();
        for i in 0..body.topology().edge_count() {
            let at = body.topology().edge_vertices(i);
            if at.is_some_and(|at| at.iter().any(|v| ends.contains(v))) {
                beside.extend(self.was.edge_faces(i));
            }
        }
        // What is left of a face can have another name. It lies on the old one.
        let renamed = (0..left.len()).filter(|i| !names.contains(&left[*i]));
        let renamed: Vec<_> = renamed
            .filter_map(|i| new.body.point_inside_face(i).ok())
            .collect();
        for f in (0..names.len()).filter(|f| !beside.contains(f)) {
            let stays = left.contains(&names[f])
                || (renamed.iter()).any(|p| self.was.face_contains(f, *p, ON));
            if stays {
                continue;
            }
            let at = body.point_inside_face(f).map_err(Fault::kernel)?;
            let near = |e: &Edge| {
                let d = kernel::point_closest(at, body, Members::Edges(&[e.at]));
                d.ok().flatten().map_or(f64::INFINITY, |d| d.distance)
            };
            let all = self.rounded.iter();
            let e = all.min_by(|a, b| near(a).total_cmp(&near(b)));
            let why = format!("it would take the face at {} away", place(from_vec3(at)));
            return Err(match e {
                Some(e) => self.too_large(e, &why),
                None => suspect(why),
            });
        }
        Ok(())
    }
}

fn normal(q: &Query<'_>, face: usize, p: V3) -> Option<V3> {
    let uv = q.face_uv(face, vec3(p), 10.0 * ON)?;
    unit(from_vec3(q.face_normal(face, uv)?))
}
