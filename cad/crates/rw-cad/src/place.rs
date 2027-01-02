//! What a reference stands for in space: a plane, a line, a position, a
//! frame, or something seen in a sketch's plane.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use rw_model::PartFrame;
use rw_part::document::{RefKind, Reference};
use solidcraft_doc::{ModelBody, ModelState};

use solidcraft_kernel::{self as kernel, EdgeCurveKind, FaceSurface};

use crate::fault::Fault;
use crate::names::{Index, Spot};
use crate::record::Ways;
use crate::sketch::{Curve, Drawing, P2};
use crate::typed::Components;
use crate::vector::{
    ORIGIN, SAME_DIRECTION, V3, X, Y, Z, add, cross, dist, dot, foot, from_vec3, neg, scale,
    squared, sub, turned, unit,
};

/// The kernel gives a face's middle and an edge's length to this, in mm.
const MEASURE: f64 = 1e-3;

/// An origin with three unit axes square to each other, right-handed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub origin: V3,
    pub x: V3,
    pub y: V3,
    pub z: V3,
}

/// A line with a direction of length one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub point: V3,
    pub along: V3,
}

/// The features that make no solid, as they came out, by feature id.
#[derive(Clone, Debug, Default)]
pub struct Made {
    pub planes: BTreeMap<String, Frame>,
    pub axes: BTreeMap<String, Line>,
    pub points: BTreeMap<String, V3>,
    pub frames: BTreeMap<String, Frame>,
    /// Each sketch with the plane it lies on.
    pub drawings: BTreeMap<String, (Frame, Drawing)>,
    /// The features of solids that had nothing to do: a pattern of one, a thread
    /// that is only told of.
    pub idle: BTreeSet<String>,
}

impl Made {
    /// Whether the feature `id` is one of those that make no solid.
    pub fn no_solid(&self, id: &str) -> bool {
        self.planes.contains_key(id)
            || self.axes.contains_key(id)
            || self.points.contains_key(id)
            || self.frames.contains_key(id)
            || self.drawings.contains_key(id)
    }
}

/// The directions a feature takes from things that have none of their own.
#[derive(Debug, Default)]
pub struct Directions {
    /// As they were when the part was last built.
    pub known: Ways,
    /// Those it takes now.
    pub used: RefCell<Ways>,
}

/// The model as it is when a feature looks at it.
pub struct Scene<'a> {
    pub state: &'a ModelState,
    pub index: &'a Index,
    pub made: &'a Made,
    /// The components of the rocket the part was sent with.
    pub components: Option<&'a Components<'a>>,
    /// Of the feature that looks. `None` for somebody who only looks.
    pub directions: Option<&'a Directions>,
}

impl Frame {
    pub const XY: Frame = Frame {
        origin: ORIGIN,
        x: X,
        y: Y,
        z: Z,
    };

    /// At `origin` with z along the unit vector `z`; x is the part's X axis,
    /// or its Y axis where z runs along X, squared to z.
    pub fn facing(origin: V3, z: V3) -> Frame {
        let x = squared(X, z).or_else(|| squared(Y, z)).unwrap_or(X);
        Frame {
            origin,
            x,
            y: cross(z, x).map(|c| c + 0.0),
            z,
        }
    }

    /// Seen from behind: the x axis and the normal turn around.
    #[must_use]
    pub fn flipped(self) -> Frame {
        Frame {
            x: neg(self.x),
            z: neg(self.z),
            ..self
        }
    }

    #[must_use]
    pub fn spun(self, degrees: f64) -> Frame {
        Frame {
            x: turned(self.x, self.z, degrees),
            y: turned(self.y, self.z, degrees),
            ..self
        }
    }

    #[must_use]
    pub fn moved(self, by: V3) -> Frame {
        let [x, y, z] = by;
        let along = add(scale(self.x, x), scale(self.y, y));
        Frame {
            origin: add(add(self.origin, along), scale(self.z, z)),
            ..self
        }
    }

    /// The point of the plane at `p`.
    pub fn at(&self, p: P2) -> V3 {
        self.moved([p[0], p[1], 0.0]).origin
    }

    /// `p` dropped square onto the plane, in its axes.
    pub fn drop(&self, p: V3) -> P2 {
        let d = sub(p, self.origin);
        [dot(d, self.x), dot(d, self.y)]
    }

    pub fn height(&self, p: V3) -> f64 {
        dot(sub(p, self.origin), self.z)
    }

    pub fn wire(&self) -> PartFrame {
        PartFrame {
            origin: self.origin,
            x: self.x,
            z: self.z,
        }
    }
}

/// The part's axis called `name`.
fn built_in_axis(name: &str) -> Option<V3> {
    match name {
        "x" => Some(X),
        "y" => Some(Y),
        "z" => Some(Z),
        _ => None,
    }
}

fn built_in_plane(name: &str) -> Option<Frame> {
    let [x, y, z] = match name {
        "xy" => [X, Y, Z],
        "yz" => [Y, Z, X],
        "xz" => [X, Z, neg(Y)],
        _ => return None,
    };
    Some(Frame {
        origin: ORIGIN,
        x,
        y,
        z,
    })
}

/// One way for a line that has none of its own: its first part that is not
/// nothing is positive, whichever way the kernel runs along it. That is only good
/// for a start, because a line near to an axis plane turns round when it tilts
/// through it: see [`Scene::axis`].
fn one_way(d: V3) -> V3 {
    let first = d.into_iter().find(|c| c.abs() > SAME_DIRECTION);
    if first.is_some_and(|c| c < 0.0) {
        neg(d)
    } else {
        d
    }
}

pub(crate) fn missing(r: &Reference) -> Fault {
    Fault::lost(r, "it is no longer there")
}

impl<'a> Scene<'a> {
    pub fn body(&self, r: &Reference) -> Result<usize, Fault> {
        self.index.body(&r.name).map_err(|why| Fault::lost(r, why))
    }

    pub fn face(&self, r: &Reference) -> Result<Spot, Fault> {
        self.index.face(&r.name).map_err(|why| Fault::lost(r, why))
    }

    pub fn edge(&self, r: &Reference) -> Result<Spot, Fault> {
        self.index.edge(&r.name).map_err(|why| Fault::lost(r, why))
    }

    pub fn at(&self, b: usize) -> &'a ModelBody {
        &self.state.bodies[b]
    }

    fn vertex(&self, r: &Reference) -> Result<V3, Fault> {
        let spot = self.index.vertex(&r.name);
        let (b, v) = spot.map_err(|why| Fault::lost(r, why))?;
        let p = self.at(b).body.vertex_point(v);
        p.map(from_vec3).ok_or_else(|| missing(r))
    }

    /// `<sketch>/<item>` taken apart.
    pub(crate) fn drawn<'r>(
        &self,
        r: &'r Reference,
    ) -> Result<(&(Frame, Drawing), &'r str), Fault> {
        let (sketch, item) = r.name.split_once('/').unwrap_or((&r.name, ""));
        let drawn = self.made.drawings.get(sketch).ok_or_else(|| missing(r))?;
        if drawn.1.traced.contains(item) {
            let what = "a piece of a projected outline has no name that lasts";
            return Err(Fault::lost(r, what));
        }
        Ok((drawn, item))
    }

    pub fn sketch_point(&self, r: &Reference) -> Result<V3, Fault> {
        let ((frame, d), item) = self.drawn(r)?;
        let p = d.points.get(item).ok_or_else(|| missing(r))?;
        Ok(frame.at(*p))
    }

    /// The sketch and the id in it of a curve that is there.
    pub fn curve<'r>(&self, r: &'r Reference) -> Result<(&'r str, &'r str), Fault> {
        let (sketch, id) = r.name.split_once('/').ok_or_else(|| missing(r))?;
        let ((_, d), _) = self.drawn(r)?;
        if d.curves.contains_key(id) {
            Ok((sketch, id))
        } else {
            Err(missing(r))
        }
    }

    /// A flat face's own plane: its outward normal, at the middle of its area.
    pub fn flat(&self, spot: Spot) -> Option<Frame> {
        let (b, f) = spot;
        let FaceSurface::Plane { normal, .. } = kernel::face_surface(&self.at(b).body, f)? else {
            return None;
        };
        let n = unit(from_vec3(normal.vec()))?;
        Some(Frame::facing(middle(self.at(b), f)?, n))
    }

    /// A flat plane. A face's origin is the part's, dropped onto it.
    pub fn plane(&self, r: &Reference) -> Result<Frame, Fault> {
        let found = match r.kind {
            RefKind::Plane => {
                built_in_plane(&r.name).or_else(|| self.made.planes.get(&r.name).copied())
            }
            RefKind::Frame if r.name == "origin" => Some(Frame::XY),
            RefKind::Frame => self.made.frames.get(&r.name).copied(),
            RefKind::Face => {
                let spot = self.face(r)?;
                let Some(f) = self.flat(spot) else {
                    return Err(Fault::lost(r, "it is not flat"));
                };
                let onto = scale(f.z, dot(f.origin, f.z));
                Some(Frame { origin: onto, ..f })
            }
            _ => return Err(wrong_kind(r, "a plane")),
        };
        found.ok_or_else(|| missing(r))
    }

    /// A line with a direction. That of an edge or a round face stays the one a
    /// feature took first, as near as the line still is to it.
    pub fn axis(&self, r: &Reference) -> Result<Line, Fault> {
        let mut line = self.line(r)?;
        let own = match r.kind {
            RefKind::Edge => false,
            RefKind::Face => self.flat(self.face(r)?).is_some(),
            _ => true,
        };
        if let (false, Some(all)) = (own, self.directions) {
            let before = all.known.get(&r.name);
            if before.is_some_and(|d| dot(*d, line.along) < -SAME_DIRECTION) {
                line.along = neg(line.along);
            }
            (all.used.borrow_mut()).insert(r.name.clone(), line.along);
        }
        Ok(line)
    }

    /// A line whose direction means nothing where it has none of its own.
    fn line(&self, r: &Reference) -> Result<Line, Fault> {
        match r.kind {
            RefKind::Axis => {
                let built_in = built_in_axis(&r.name).map(|along| Line {
                    point: ORIGIN,
                    along,
                });
                let made = || self.made.axes.get(&r.name).copied();
                built_in.or_else(made).ok_or_else(|| missing(r))
            }
            RefKind::Frame => {
                let f = self.plane(r)?;
                Ok(Line {
                    point: f.origin,
                    along: f.z,
                })
            }
            RefKind::SketchCurve => {
                let ((frame, d), item) = self.drawn(r)?;
                match d.curves.get(item) {
                    Some(Curve::Line(a, b)) => {
                        let (a, b) = (frame.at(*a), frame.at(*b));
                        let along = unit(sub(b, a));
                        let along = along.ok_or_else(|| Fault::lost(r, "it has no length"))?;
                        Ok(Line { point: a, along })
                    }
                    Some(Curve::Round(c, _)) => Ok(Line {
                        point: frame.at(*c),
                        along: frame.z,
                    }),
                    Some(Curve::Other) => Err(Fault::lost(r, "it has no direction")),
                    None => Err(missing(r)),
                }
            }
            RefKind::Edge => {
                let (b, e) = self.edge(r)?;
                let body = &self.at(b).body;
                match body.edge_curve_kind(e) {
                    EdgeCurveKind::Line => {
                        let ends = body.topology().edge_vertices(e).ok_or_else(|| missing(r))?;
                        let at = |v: u32| body.vertex_point(v as usize).map(from_vec3);
                        let (Some(a), Some(b)) = (at(ends[0]), at(ends[1])) else {
                            return Err(missing(r));
                        };
                        let along = unit(sub(b, a)).ok_or_else(|| missing(r))?;
                        Ok(Line {
                            point: a,
                            along: one_way(along),
                        })
                    }
                    EdgeCurveKind::Circle { center, axis, .. } => {
                        let along = unit(from_vec3(axis.vec())).ok_or_else(|| missing(r))?;
                        Ok(Line {
                            point: from_vec3(center),
                            along: one_way(along),
                        })
                    }
                    _ => Err(Fault::lost(r, "it is neither straight nor round")),
                }
            }
            RefKind::Face => {
                let spot = self.face(r)?;
                if let Some(f) = self.flat(spot) {
                    return Ok(Line {
                        point: f.origin,
                        along: f.z,
                    });
                }
                let line = self.round_axis(spot);
                line.ok_or_else(|| Fault::lost(r, "it has no middle line"))
            }
            _ => Err(wrong_kind(r, "a direction")),
        }
    }

    /// The middle line of a face that has one.
    pub fn round_axis(&self, (b, f): Spot) -> Option<Line> {
        let (point, axis) = match kernel::face_surface(&self.at(b).body, f)? {
            FaceSurface::Cylinder { origin, axis, .. } => (origin, axis),
            FaceSurface::Cone { apex, axis, .. } => (apex, axis),
            FaceSurface::Torus { center, axis, .. } => (center, axis),
            FaceSurface::Plane { .. } | FaceSurface::Sphere { .. } => return None,
        };
        Some(Line {
            point: from_vec3(point),
            along: one_way(unit(from_vec3(axis.vec()))?),
        })
    }

    /// A position: a round edge or face gives its centre, a straight edge its
    /// middle, a flat face the middle of its area.
    pub fn point(&self, r: &Reference) -> Result<V3, Fault> {
        match r.kind {
            RefKind::Point if r.name == "origin" => Ok(ORIGIN),
            RefKind::Point => (self.made.points.get(&r.name).copied()).ok_or_else(|| missing(r)),
            RefKind::Vertex => self.vertex(r),
            RefKind::SketchPoint => self.sketch_point(r),
            RefKind::Frame => Ok(self.plane(r)?.origin),
            RefKind::Edge => {
                let (b, e) = self.edge(r)?;
                self.edge_centre(b, e).ok_or_else(|| missing(r))
            }
            RefKind::Face => {
                let spot = self.face(r)?;
                self.face_centre(spot).ok_or_else(|| missing(r))
            }
            // The point of the line nearest the part's origin.
            RefKind::Axis => {
                let l = self.line(r)?;
                Ok(foot(ORIGIN, l.point, l.along))
            }
            _ => Err(wrong_kind(r, "a position")),
        }
    }

    pub fn edge_centre(&self, b: usize, e: usize) -> Option<V3> {
        let body = &self.at(b).body;
        if let EdgeCurveKind::Circle { center, .. } = body.edge_curve_kind(e) {
            return Some(from_vec3(center));
        }
        kernel::edge_middle(body, e).ok()?.map(from_vec3)
    }

    pub fn face_centre(&self, spot: Spot) -> Option<V3> {
        let (b, f) = spot;
        let mid = middle(self.at(b), f)?;
        Some(match kernel::face_surface(&self.at(b).body, f) {
            Some(FaceSurface::Sphere { center, .. } | FaceSurface::Torus { center, .. }) => {
                from_vec3(center)
            }
            Some(FaceSurface::Cylinder { .. } | FaceSurface::Cone { .. }) => {
                let l = self.round_axis(spot)?;
                foot(mid, l.point, l.along)
            }
            _ => mid,
        })
    }

    /// Where the straight curve `r` passes through `on`.
    pub fn pierce(&self, r: &Reference, on: &Frame) -> Result<P2, Fault> {
        let l = self.line(r)?;
        let round = matches!(r.kind, RefKind::Edge)
            && !matches!(self.edge(r), Ok((b, e))
                if self.at(b).body.edge_curve_kind(e) == EdgeCurveKind::Line);
        if round {
            let what = "only a straight curve can be followed to where it passes the sketch";
            return Err(Fault::unsupported(what));
        }
        let rise = dot(l.along, on.z);
        if rise.abs() < SAME_DIRECTION {
            return Err(Fault::input(
                "the curve never passes through the sketch's plane",
            ));
        }
        let t = -on.height(l.point) / rise;
        Ok(on.drop(add(l.point, scale(l.along, t))))
    }
}

/// The middle of a face's area.
pub fn middle(b: &ModelBody, f: usize) -> Option<V3> {
    let faces = b.body.faces(MEASURE).ok()?;
    let at = faces.iter().find(|i| i.index == f)?.centroid;
    let at = from_vec3(at);
    at.iter().all(|c| c.is_finite()).then_some(at)
}

fn wrong_kind(r: &Reference, wanted: &str) -> Fault {
    Fault::input(format!("a {} does not give {wanted}", r.kind.key()))
}

/// The plane through three points: the origin, a point on the x axis and a
/// point on the side y points to.
pub fn through(o: V3, x: V3, side: V3) -> Option<Frame> {
    if dist(o, x) < 1e-6 {
        return None;
    }
    let x = unit(sub(x, o))?;
    let y = squared(sub(side, o), x)?;
    Some(Frame {
        origin: o,
        x,
        y,
        z: unit(cross(x, y))?,
    })
}
