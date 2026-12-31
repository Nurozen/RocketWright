//! The shapes a person draws in a sketch in one go, as the points, curves and
//! constraints they are held as.
//!
//! Nothing here solves anything: positions are worked out so that every
//! constraint added already holds.

use serde::{Deserialize, Serialize};

use super::polygon::{Across, RegularPolygon};
use super::sketch::{Constraint, Dimension, Entity, Geometry, ORIGIN, Shape, Sketch, id_prefix};
use super::value::{QuantityKind, Value};

type P2 = [f64; 2];

/// Shorter than this, in mm, is nothing: the solver takes such ends for one.
const NOTHING: f64 = 1e-6;

/// Where a corner, an end or a middle of a new shape is: a place, or a point
/// that is there already and becomes part of the shape (`"p3"`, `"origin"`,
/// `"j1.start"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Spot {
    At(P2),
    Point(String),
}

/// A size that was typed in. It becomes a dimension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Size {
    /// As a document writes it: `54 mm`, `= params.width / 2`.
    pub value: String,
    /// What that comes to now, in mm or degrees.
    pub is: f64,
}

impl Size {
    /// The value for a document.
    ///
    /// # Errors
    /// In words, when it does not read, or says another number than `is`.
    pub fn read(&self, kind: QuantityKind) -> Result<Value, String> {
        let value = Value::parse(&self.value, kind).map_err(|e| e.message)?;
        let says = value.literal_in(kind);
        if says.is_some_and(|v| (v - self.is).abs() > 1e-6 * self.is.abs().max(1.0)) {
            return Err(format!("`{}` is not {}", self.value, self.is));
        }
        Ok(value)
    }
}

/// Something to draw. Every size is optional: without it the shape is as large
/// as it was drawn, and can still change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum NewShape {
    /// From corner to corner, along the sketch's axes.
    Rectangle {
        from: Spot,
        to: Spot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<Size>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<Size>,
    },
    /// From its middle to one corner.
    CenterRectangle {
        center: Spot,
        corner: Spot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<Size>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<Size>,
    },
    /// Two round ends, `from` and `to` their middles.
    Slot {
        from: Spot,
        to: Spot,
        /// Across it, as drawn.
        across: f64,
        /// Between the middles.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<Size>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<Size>,
    },
    /// Equal sides and equal angles, its first side along the sketch's x axis.
    Polygon {
        center: Spot,
        sides: usize,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        across_flats: bool,
        /// Across the corners, or the flats.
        size: Size,
    },
    /// From `start` to `end` by way of `through`.
    Arc {
        start: Spot,
        end: Spot,
        through: P2,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius: Option<Size>,
    },
    /// About `center` from `start` to the direction of `end`.
    CenterArc {
        center: Spot,
        start: Spot,
        end: Spot,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        clockwise: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius: Option<Size>,
    },
    /// Goes on smoothly from the end `start` of the line or arc `from`.
    TangentArc {
        from: String,
        start: String,
        end: Spot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius: Option<Size>,
    },
    /// About its middle.
    Circle {
        center: Spot,
        /// As drawn.
        radius: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diameter: Option<Size>,
    },
    /// Across two places that face each other.
    TwoPointCircle {
        from: Spot,
        to: Spot,
    },
    ThreePointCircle {
        through: [Spot; 3],
    },
}

/// Gives a new item its id, from the letters it begins with.
pub type NewId<'a> = dyn FnMut(&'static str) -> String + 'a;

impl NewShape {
    /// What `value`, of a dimension this shape was drawn with, comes to.
    #[must_use]
    pub fn number_of(&self, value: &Value) -> Option<f64> {
        let sizes: Vec<&Size> = match self {
            NewShape::Rectangle { width, height, .. }
            | NewShape::CenterRectangle { width, height, .. } => {
                width.iter().chain(height).collect()
            }
            NewShape::Slot { length, width, .. } => length.iter().chain(width).collect(),
            NewShape::Polygon { size, .. } => vec![size],
            NewShape::Arc { radius, .. }
            | NewShape::CenterArc { radius, .. }
            | NewShape::TangentArc { radius, .. } => radius.iter().collect(),
            NewShape::Circle { diameter, .. } => diameter.iter().collect(),
            NewShape::TwoPointCircle { .. } | NewShape::ThreePointCircle { .. } => Vec::new(),
        };
        let read = |s: &&Size| s.read(QuantityKind::Length).ok().as_ref() == Some(value);
        sizes.into_iter().find(read).map(|s| s.is)
    }

    /// What to add to `sketch` for this shape. `name` is for the shape as a
    /// whole and for the dimension of a polygon; `place` gives where a point
    /// of the sketch is, one that is projected too.
    ///
    /// # Errors
    /// In words, when there is no such shape.
    pub fn draw(
        &self,
        name: &str,
        sketch: &Sketch,
        place: &dyn Fn(&str) -> Option<P2>,
        id: &mut NewId<'_>,
    ) -> Result<Sketch, String> {
        let mut pen = Pen {
            sketch,
            place,
            id,
            out: Sketch::default(),
        };
        pen.draw(self, name)?;
        Ok(pen.out)
    }
}

struct Pen<'a, 'b> {
    sketch: &'a Sketch,
    place: &'a dyn Fn(&str) -> Option<P2>,
    id: &'a mut NewId<'b>,
    out: Sketch,
}

impl Pen<'_, '_> {
    fn draw(&mut self, what: &NewShape, name: &str) -> Result<(), String> {
        match what {
            NewShape::Rectangle {
                from,
                to,
                width,
                height,
            } => {
                let a = self.at(from)?;
                let c = sized(a, self.at(to)?, [width, height], 1.0)?;
                let lines = self.rectangle([a, c], [Some(from), Some(to)], [width, height])?;
                self.shape("rectangle", name, lines);
            }
            NewShape::CenterRectangle {
                center,
                corner,
                width,
                height,
            } => {
                let m = self.at(center)?;
                let c = sized(m, self.at(corner)?, [width, height], 0.5)?;
                let a = [2.0 * m[0] - c[0], 2.0 * m[1] - c[1]];
                let middle = self.point(center, m);
                let lines = self.rectangle([a, c], [None, Some(corner)], [width, height])?;
                let ends = [&lines[0], &lines[2]].map(|l| self.start_of(l));
                let across = self.line(&ends[0], &ends[1], true);
                self.rule("midpoint", &[&middle, &across]);
                self.shape("center_rectangle", name, lines);
            }
            NewShape::Slot {
                from,
                to,
                across,
                length,
                width,
            } => self.slot([from, to], *across, length, width, name)?,
            NewShape::Polygon {
                center,
                sides,
                across_flats,
                size,
            } => self.polygon(center, *sides, *across_flats, size, name)?,
            NewShape::Arc {
                start,
                end,
                through,
                radius,
            } => {
                let (a, b) = (self.at(start)?, self.at(end)?);
                let c = around([a, *through, b])
                    .ok_or("these three places lie in line: there is no arc through them")?;
                let left = turn(sub(*through, a), sub(b, a)) > 0.0;
                let ends = [self.point(start, a), self.point(end, b)];
                self.arc(None, c, ends, left, radius)?;
            }
            NewShape::CenterArc {
                center,
                start,
                end,
                clockwise,
                radius,
            } => {
                let c = self.at(center)?;
                let a = self.at(start)?;
                let r = match radius {
                    Some(s) => positive(s.is)?,
                    None => apart(c, a)?,
                };
                let a = add(c, scale(unit(sub(a, c))?, r));
                let b = add(c, scale(unit(sub(self.at(end)?, c))?, r));
                apart(a, b).map_err(|_| "the arc has no length")?;
                let middle = self.point(center, c);
                let ends = [self.point(start, a), self.point(end, b)];
                self.arc(Some(middle), c, ends, !clockwise, radius)?;
            }
            NewShape::TangentArc {
                from,
                start,
                end,
                radius,
            } => self.tangent_arc(from, start, end, radius)?,
            NewShape::Circle {
                center,
                radius,
                diameter,
            } => {
                let c = self.at(center)?;
                let r = match diameter {
                    Some(d) => positive(d.is)? / 2.0,
                    None => positive(*radius)?,
                };
                let middle = self.point(center, c);
                let circle = self.add(Geometry::Circle {
                    center: middle,
                    radius: r,
                });
                self.dimension("diameter", &[&circle], diameter)?;
            }
            NewShape::TwoPointCircle { from, to } => {
                let (a, b) = (self.at(from)?, self.at(to)?);
                let radius = apart(a, b)? / 2.0;
                let center = self.new_point(scale(add(a, b), 0.5));
                let circle = self.add(Geometry::Circle {
                    center: center.clone(),
                    radius,
                });
                self.on_circle(&[from, to], &circle);
                if let (Spot::Point(a), Spot::Point(b)) = (from, to) {
                    let across = self.line(a, b, true);
                    self.rule("midpoint", &[&center, &across]);
                }
            }
            NewShape::ThreePointCircle { through } => {
                let [a, b, c] = through;
                let at = [self.at(a)?, self.at(b)?, self.at(c)?];
                let middle = around(at)
                    .ok_or("these three places lie in line: there is no circle through them")?;
                let center = self.new_point(middle);
                let circle = self.add(Geometry::Circle {
                    center,
                    radius: apart(middle, at[0])?,
                });
                self.on_circle(&[a, b, c], &circle);
            }
        }
        Ok(())
    }

    fn at(&self, s: &Spot) -> Result<P2, String> {
        let at = match s {
            Spot::At(at) => *at,
            Spot::Point(id) => {
                (self.place)(id).ok_or_else(|| format!("there is no point `{id}` in the sketch"))?
            }
        };
        if at.iter().all(|v| v.is_finite()) {
            Ok(at)
        } else {
            Err("a place is two numbers".into())
        }
    }

    fn add(&mut self, geometry: Geometry) -> String {
        self.entity(geometry, false)
    }

    fn entity(&mut self, geometry: Geometry, construction: bool) -> String {
        let id = (self.id)(id_prefix("entities", geometry.kind()));
        self.out.entities.push(Entity {
            id: id.clone(),
            construction,
            geometry,
        });
        id
    }

    fn new_point(&mut self, at: P2) -> String {
        self.add(Geometry::Point {
            // One zero.
            at: at.map(|v| v + 0.0),
        })
    }

    /// The point of `s`, a new one at `at` unless it is there.
    fn point(&mut self, s: &Spot, at: P2) -> String {
        match s {
            Spot::Point(id) => id.clone(),
            Spot::At(_) => self.new_point(at),
        }
    }

    fn line(&mut self, start: &str, end: &str, construction: bool) -> String {
        let line = Geometry::Line {
            start: start.to_owned(),
            end: end.to_owned(),
        };
        self.entity(line, construction)
    }

    fn start_of(&self, line: &str) -> String {
        match self.out.entity(line).map(|e| &e.geometry) {
            Some(Geometry::Line { start, .. }) => start.clone(),
            _ => String::new(),
        }
    }

    fn rule(&mut self, kind: &'static str, of: &[&str]) {
        let id = (self.id)(id_prefix("constraints", kind));
        self.out.constraints.push(Constraint {
            id,
            kind,
            of: of.iter().map(|s| (*s).to_owned()).collect(),
            curve: None,
        });
    }

    fn dimension(
        &mut self,
        kind: &'static str,
        of: &[&str],
        size: &Option<Size>,
    ) -> Result<(), String> {
        let Some(size) = size else { return Ok(()) };
        let value = size.read(QuantityKind::Length)?;
        let id = (self.id)(id_prefix("dimensions", kind));
        self.out.dimensions.push(Dimension {
            id,
            name: String::new(),
            kind,
            of: of.iter().map(|s| (*s).to_owned()).collect(),
            along: if kind == "distance" { "shortest" } else { "" },
            supplement: false,
            value: Some(value),
        });
        Ok(())
    }

    fn shape(&mut self, kind: &'static str, name: &str, members: Vec<String>) {
        let id = (self.id)(id_prefix("shapes", kind));
        self.out.shapes.push(Shape {
            id,
            name: name.to_owned(),
            kind,
            members,
        });
    }

    /// Puts the points that were there already on the new `circle`.
    fn on_circle(&mut self, through: &[&Spot], circle: &str) {
        for s in through {
            if let Spot::Point(p) = s {
                self.rule("coincident", &[p, circle]);
            }
        }
    }

    /// Four lines around the box of `corners`, the first one along x.
    fn rectangle(
        &mut self,
        corners: [P2; 2],
        spots: [Option<&Spot>; 2],
        [width, height]: [&Option<Size>; 2],
    ) -> Result<Vec<String>, String> {
        let [a, c] = corners;
        if (0..2).any(|i| (a[i] - c[i]).abs() < NOTHING) {
            return Err("a rectangle needs a width and a height".into());
        }
        let mut corner = |s: Option<&Spot>, at: P2| match s {
            Some(s) => self.point(s, at),
            None => self.new_point(at),
        };
        let p = [
            corner(spots[0], a),
            corner(None, [c[0], a[1]]),
            corner(spots[1], c),
            corner(None, [a[0], c[1]]),
        ];
        let lines: Vec<String> = (0..4)
            .map(|i| self.line(&p[i], &p[(i + 1) % 4], false))
            .collect();
        for (i, l) in lines.iter().enumerate() {
            self.rule(["horizontal", "vertical"][i % 2], &[l]);
        }
        self.dimension("length", &[&lines[0]], width)?;
        self.dimension("length", &[&lines[1]], height)?;
        Ok(lines)
    }

    fn slot(
        &mut self,
        ends: [&Spot; 2],
        across: f64,
        length: &Option<Size>,
        width: &Option<Size>,
        name: &str,
    ) -> Result<(), String> {
        let a = self.at(ends[0])?;
        let mut b = self.at(ends[1])?;
        let u = unit(sub(b, a)).map_err(|_| "a slot needs a length")?;
        if let Some(l) = length {
            b = add(a, scale(u, positive(l.is)?));
        }
        let r = match width {
            Some(w) => positive(w.is)?,
            None => positive(across)?,
        } / 2.0;
        let n = scale([-u[1], u[0]], r);
        let middle = [self.point(ends[0], a), self.point(ends[1], b)];
        let side = [
            self.new_point(add(a, n)),
            self.new_point(sub(a, n)),
            self.new_point(sub(b, n)),
            self.new_point(add(b, n)),
        ];
        let mut round = |c: usize, start: usize| {
            self.add(Geometry::Arc {
                center: middle[c].clone(),
                start: side[start].clone(),
                end: side[start + 1].clone(),
            })
        };
        let arcs = [round(0, 0), round(1, 2)];
        let lines = [
            self.line(&side[1], &side[2], false),
            self.line(&side[3], &side[0], false),
        ];
        for l in &lines {
            for c in &arcs {
                self.rule("tangent", &[l, c]);
            }
        }
        self.rule("equal", &[&arcs[0], &arcs[1]]);
        self.dimension("distance", &[&middle[0], &middle[1]], length)?;
        self.dimension("diameter", &[&arcs[0]], width)?;
        let [a0, a1] = arcs;
        let [l0, l1] = lines;
        self.shape("slot", name, vec![a0, l0, a1, l1]);
        Ok(())
    }

    fn polygon(
        &mut self,
        center: &Spot,
        sides: usize,
        across_flats: bool,
        size: &Size,
        name: &str,
    ) -> Result<(), String> {
        let polygon = RegularPolygon {
            name: name.to_owned(),
            sides,
            center: self.at(center)?,
            across: if across_flats {
                Across::Flats
            } else {
                Across::Corners
            },
            size: size.read(QuantityKind::Length)?,
            drawn: size.is,
        };
        let new = self.out.entities.len();
        polygon.draw(&mut self.out, self.id)?;
        // The polygon puts a middle of its own on the origin by itself.
        if let Spot::Point(p) = center
            && !(p == ORIGIN && polygon.center == [0.0; 2])
        {
            let own = self.out.entities[new].id.clone();
            self.rule("coincident", &[&own, p]);
        }
        Ok(())
    }

    /// An arc about `c`, to the left from the first of `ends` when `left`.
    fn arc(
        &mut self,
        center: Option<String>,
        c: P2,
        ends: [String; 2],
        left: bool,
        radius: &Option<Size>,
    ) -> Result<String, String> {
        if let Some(r) = radius {
            positive(r.is)?;
        }
        let center = center.unwrap_or_else(|| self.new_point(c));
        let [a, b] = ends;
        let (start, end) = if left { (a, b) } else { (b, a) };
        let arc = self.add(Geometry::Arc { center, start, end });
        self.dimension("radius", &[&arc], radius)?;
        Ok(arc)
    }

    fn tangent_arc(
        &mut self,
        from: &str,
        start: &str,
        end: &Spot,
        radius: &Option<Size>,
    ) -> Result<(), String> {
        let along = self.leaving(from, start)?;
        let a = self.at(&Spot::Point(start.to_owned()))?;
        let b = self.at(end)?;
        let way = sub(b, a);
        apart(a, b).map_err(|_| "the arc has no length")?;
        let side = turn(along, way);
        if side.abs() < NOTHING * len(way) {
            return Err(format!(
                "that end lies straight on from `{from}`: a line goes there, not an arc"
            ));
        }
        // The middle is square to the way it leaves, as far from both ends.
        let n = [-along[1], along[0]];
        let r = dot(way, way) / (2.0 * dot(way, n));
        let c = add(a, scale(n, r));
        let ends = [start.to_owned(), self.point(end, b)];
        let arc = self.arc(None, c, ends, side > 0.0, radius)?;
        self.rule("tangent", &[from, &arc]);
        Ok(())
    }

    /// The direction the curve `of` has where it stops at the point `end`.
    fn leaving(&self, of: &str, end: &str) -> Result<P2, String> {
        let at = |id: &str| self.at(&Spot::Point(id.to_owned()));
        let other = || format!("`{end}` is not an end of `{of}`");
        let e = (self.sketch.entity(of)).ok_or_else(|| format!("there is no curve `{of}`"))?;
        let d = match &e.geometry {
            Geometry::Line { start, end: to } if end == to => sub(at(to)?, at(start)?),
            Geometry::Line { start, end: to } if end == start => sub(at(start)?, at(to)?),
            Geometry::Arc {
                center,
                start,
                end: to,
            } if end == start || end == to => {
                let r = sub(at(end)?, at(center)?);
                if end == to {
                    [-r[1], r[0]]
                } else {
                    [r[1], -r[0]]
                }
            }
            Geometry::Line { .. } | Geometry::Arc { .. } => return Err(other()),
            _ => {
                return Err(format!(
                    "an arc can go on smoothly from a line or an arc, and `{of}` is neither"
                ));
            }
        };
        unit(d)
    }
}

/// `to`, moved so that the box from `from` has the sizes given; `part` of a size
/// lies between the two.
fn sized(from: P2, to: P2, sizes: [&Option<Size>; 2], part: f64) -> Result<P2, String> {
    let mut out = to;
    for i in 0..2 {
        if let Some(s) = sizes[i] {
            let way = if to[i] < from[i] { -1.0 } else { 1.0 };
            out[i] = from[i] + way * part * positive(s.is)?;
        }
    }
    Ok(out)
}

fn positive(v: f64) -> Result<f64, String> {
    if v.is_finite() && v > NOTHING {
        Ok(v)
    } else {
        Err(format!("a size is more than zero, not {v} mm"))
    }
}

/// The middle of the circle through three places.
fn around([a, b, c]: [P2; 3]) -> Option<P2> {
    let (u, v) = (sub(b, a), sub(c, a));
    let twice = 2.0 * turn(u, v);
    if twice.abs() < NOTHING * len(u).max(len(v)).max(len(sub(c, b))) {
        return None;
    }
    let (uu, vv) = (dot(u, u), dot(v, v));
    Some([
        a[0] + (v[1] * uu - u[1] * vv) / twice,
        a[1] + (u[0] * vv - v[0] * uu) / twice,
    ])
}

fn add(a: P2, b: P2) -> P2 {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn scale(a: P2, k: f64) -> P2 {
    [a[0] * k, a[1] * k]
}

fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn turn(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn len(a: P2) -> f64 {
    a[0].hypot(a[1])
}

fn apart(a: P2, b: P2) -> Result<f64, String> {
    let d = len(sub(a, b));
    if d > NOTHING {
        Ok(d)
    } else {
        Err("two of these places are one".into())
    }
}

fn unit(a: P2) -> Result<P2, String> {
    let l = len(a);
    if l > NOTHING {
        Ok(scale(a, 1.0 / l))
    } else {
        Err("two of these places are one".into())
    }
}
