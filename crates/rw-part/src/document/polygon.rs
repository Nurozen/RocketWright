//! A regular polygon, drawn as the points, lines and constraints it is held as.

use std::f64::consts::PI;

use super::sketch::{
    Constraint, Dimension, Entity, Geometry, ORIGIN, Shape, Sketch, X_AXIS, id_prefix,
};
use super::value::Value;

/// What the size of a polygon is measured across.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Across {
    /// The circle through its corners.
    Corners,
    /// The circle its sides touch: a nut's or a bolt head's size, for an even
    /// number of sides.
    Flats,
}

/// A polygon with equal sides and equal angles.
#[derive(Debug, Clone, PartialEq)]
pub struct RegularPolygon {
    pub name: String,
    pub sides: usize,
    /// In mm. At `[0, 0]` it stays on the sketch's origin; anywhere else it
    /// is left for a dimension to hold.
    pub center: [f64; 2],
    pub across: Across,
    /// The diameter of that circle.
    pub size: Value,
    /// What `size` comes to now, in mm.
    pub drawn: f64,
}

/// The fewest and the most sides: beyond the most it is a circle to every
/// printer, and slow to solve.
const SIDES: std::ops::RangeInclusive<usize> = 3..=64;

impl RegularPolygon {
    /// Adds the polygon to `sketch`, its first side at the bottom along the
    /// sketch's x axis. `id` gives each new item its id, from the letters it
    /// begins with. Returns the ids of its sides in turn, counter-clockwise.
    ///
    /// The corners lie on a construction circle and the sides are equal; across
    /// flats, the first side also touches a second circle, which has the size.
    /// So the diameter, the centre and the first side's direction take every
    /// freedom it has. (Sides that all touch one circle would not do: an even
    /// number of equal ones can still lean, as a rhombus does.)
    ///
    /// # Errors
    /// In words, when there is no such polygon.
    pub fn draw(
        &self,
        sketch: &mut Sketch,
        id: &mut dyn FnMut(&'static str) -> String,
    ) -> Result<Vec<String>, String> {
        let n = self.sides;
        if !SIDES.contains(&n) {
            let (least, most) = (SIDES.start(), SIDES.end());
            return Err(format!("a polygon has {least} to {most} sides, not {n}"));
        }
        if !(self.drawn.is_finite() && self.drawn > 0.0) {
            return Err(format!("{} mm is no size for a polygon", self.drawn));
        }
        let mut entity = |sketch: &mut Sketch, geometry: Geometry, construction| {
            let id = id(id_prefix("entities", geometry.kind()));
            sketch.entities.push(Entity {
                id: id.clone(),
                construction,
                geometry,
            });
            id
        };
        let half = PI / n as f64;
        let to_corner = match self.across {
            Across::Corners => self.drawn / 2.0,
            Across::Flats => self.drawn / 2.0 / half.cos(),
        };
        let center = entity(sketch, Geometry::Point { at: self.center }, false);
        let round = |radius| Geometry::Circle {
            center: center.clone(),
            radius,
        };
        let outer = entity(sketch, round(to_corner), true);
        let inner = match self.across {
            Across::Corners => None,
            Across::Flats => Some(entity(sketch, round(self.drawn / 2.0), true)),
        };
        let corners: Vec<String> = (0..n)
            .map(|i| {
                // The first two corners are the ends of the side at the bottom.
                let turn = -PI / 2.0 + half * (2.0 * i as f64 - 1.0);
                let at = [
                    self.center[0] + to_corner * turn.cos(),
                    self.center[1] + to_corner * turn.sin(),
                ];
                entity(sketch, Geometry::Point { at }, false)
            })
            .collect();
        let lines: Vec<String> = (0..n)
            .map(|i| {
                let line = Geometry::Line {
                    start: corners[i].clone(),
                    end: corners[(i + 1) % n].clone(),
                };
                entity(sketch, line, false)
            })
            .collect();

        let mut rule = |kind: &'static str, of: [&str; 2]| {
            sketch.constraints.push(Constraint {
                id: id(id_prefix("constraints", kind)),
                kind,
                of: of.map(str::to_owned).to_vec(),
                curve: None,
            });
        };
        if self.center == [0.0; 2] {
            rule("coincident", [&center, ORIGIN]);
        }
        rule("parallel", [&lines[0], X_AXIS]);
        for c in &corners {
            rule("coincident", [c, &outer]);
        }
        for two in lines.windows(2) {
            rule("equal", [&two[0], &two[1]]);
        }
        if let Some(inner) = &inner {
            rule("tangent", [&lines[0], inner]);
        }
        sketch.dimensions.push(Dimension {
            id: id(id_prefix("dimensions", "diameter")),
            name: self.name.clone(),
            kind: "diameter",
            of: vec![inner.clone().unwrap_or_else(|| outer.clone())],
            along: "",
            supplement: false,
            value: Some(self.size.clone()),
        });
        let mut members = lines.clone();
        members.push(outer);
        members.extend(inner);
        sketch.shapes.push(Shape {
            id: id(id_prefix("shapes", "polygon")),
            name: self.name.clone(),
            kind: "polygon",
            members,
        });
        Ok(lines)
    }
}
