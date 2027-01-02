//! The sketch tools without a kernel. Shapes are drawn as the worker draws them,
//! because both ask [`NewShape::draw`](crate::document::draw::NewShape::draw).
//! A trim takes the whole curve, a mirror in an axis and a row along one copy
//! without a constraint, and every other tool is refused.

use std::collections::BTreeMap;

use serde_json::Value;

use super::sketch::{points, solve};
use crate::document::sketch::{Entity, Geometry, Sketch, X_AXIS, Y_AXIS, id_prefix};
use crate::document::{feature_from_json, feature_to_json};
use crate::worker::{
    ApplySketchTool, CadError, CadErrorCode, PatternRow, SketchChanged, SketchTool, SolveSketch,
};

type P2 = [f64; 2];

/// What the stand-in makes of a sketch and a tool.
///
/// # Errors
/// When the sketch does not read, what is picked is not in it, or the tool needs
/// a kernel.
pub fn apply(request: &ApplySketchTool) -> Result<SketchChanged, CadError> {
    let ask = &request.sketch;
    let json = Value::Object(ask.sketch.clone());
    let mut feature = feature_from_json(&ask.feature, &ask.feature, &json)
        .map_err(|e| bad(format!("the sketch does not read: {}", e[0].message)))?;
    let mut sketch =
        (feature.sketch.take()).ok_or_else(|| bad(format!("`{}` is no sketch", ask.feature)))?;
    let mut values = ask.values.clone();
    let mut next_id = request.next_id;
    let mut id = |prefix: &'static str| {
        next_id += 1;
        format!("{prefix}{}", next_id - 1)
    };
    let at = points(&sketch);
    let (mut added, mut removed) = (Vec::new(), Vec::new());
    match &request.tool {
        SketchTool::Draw { shape, name } => {
            let place = |p: &str| at.get(p).copied();
            let new = shape.draw(name, &sketch, &place, &mut id).map_err(bad)?;
            added.extend(new.ids().map(str::to_owned));
            for d in new.dimensions {
                if let Some(is) = d.value.as_ref().and_then(|v| shape.number_of(v)) {
                    let n = sketch.dimensions.len();
                    values.insert(format!("dimensions/{n}/value"), is);
                }
                sketch.dimensions.push(d);
            }
            sketch.entities.extend(new.entities);
            sketch.constraints.extend(new.constraints);
            sketch.shapes.extend(new.shapes);
        }
        SketchTool::Trim { of, .. } => {
            known(&sketch, of)?;
            removed.push(of.clone());
            sketch.entities.retain(|e| e.id != *of);
            let keeps = |named: &[String]| !named.contains(of);
            sketch.constraints.retain(|c| keeps(&c.of));
            values.retain(|at, _| !at.starts_with("dimensions/"));
            let all = std::mem::take(&mut sketch.dimensions).into_iter();
            for (n, d) in all.enumerate().filter(|(_, d)| keeps(&d.of)) {
                let was = ask.values.get(&format!("dimensions/{n}/value"));
                let n = sketch.dimensions.len();
                values.extend(was.map(|v| (format!("dimensions/{n}/value"), *v)));
                sketch.dimensions.push(d);
            }
        }
        SketchTool::Mirror { of, line } => {
            let flip = match line.as_str() {
                X_AXIS => |[x, y]: P2| [x, -y],
                Y_AXIS => |[x, y]: P2| [-x, y],
                _ => return Err(kernel()),
            };
            added = copy(&mut sketch, of, &flip, true, &mut id)?;
        }
        SketchTool::LinearPattern {
            of,
            along:
                PatternRow {
                    line,
                    count,
                    spacing,
                    ..
                },
            across: None,
        } => {
            let step = match line.as_str() {
                X_AXIS => [spacing.is, 0.0],
                Y_AXIS => [0.0, spacing.is],
                _ => return Err(kernel()),
            };
            for i in 1..*count {
                let k = f64::from(i);
                let on = move |[x, y]: P2| [x + k * step[0], y + k * step[1]];
                added.extend(copy(&mut sketch, of, &on, false, &mut id)?);
            }
        }
        _ => return Err(kernel()),
    }
    feature.sketch = Some(sketch);
    let Value::Object(sketch) = feature_to_json(&feature) else {
        return Err(bad("the sketch cannot be written".into()));
    };
    let solved = solve(&SolveSketch {
        feature: ask.feature.clone(),
        sketch: sketch.clone(),
        record: None,
        values: values.clone(),
        part: None,
        fonts: Vec::new(),
        drag: None,
    })?;
    Ok(SketchChanged {
        sketch,
        values,
        next_id,
        added,
        changed: Vec::new(),
        removed,
        notes: Vec::new(),
        solved,
    })
}

fn bad(what: String) -> CadError {
    CadError::new(CadErrorCode::BadRequest, what)
}

fn kernel() -> CadError {
    bad("the stand-in worker has no kernel for that tool".into())
}

fn known<'a>(sketch: &'a Sketch, id: &str) -> Result<&'a Entity, CadError> {
    let e = sketch.entity(id);
    e.ok_or_else(|| bad(format!("there is no curve `{id}`")))
}

/// Copies curves through `f`; the ids of what is new.
fn copy(
    sketch: &mut Sketch,
    of: &[String],
    f: &dyn Fn(P2) -> P2,
    flips: bool,
    id: &mut dyn FnMut(&'static str) -> String,
) -> Result<Vec<String>, CadError> {
    let at = points(sketch);
    let mut twin: BTreeMap<String, String> = BTreeMap::new();
    let mut new = Vec::new();
    for curve in of {
        let mut e = known(sketch, curve)?.clone();
        let names: Vec<&mut String> = match &mut e.geometry {
            Geometry::Line { start, end } => vec![start, end],
            Geometry::Circle { center, .. } => vec![center],
            Geometry::Arc { center, start, end } => {
                if flips {
                    std::mem::swap(start, end);
                }
                vec![center, start, end]
            }
            _ => return Err(kernel()),
        };
        for p in names {
            if !twin.contains_key(p) {
                let copy = Entity {
                    id: id(id_prefix("entities", "point")),
                    construction: false,
                    geometry: Geometry::Point {
                        at: f(at.get(p).copied().unwrap_or_default()),
                    },
                };
                twin.insert(p.clone(), copy.id.clone());
                new.push(copy);
            }
            p.clone_from(&twin[p]);
        }
        e.id = id(id_prefix("entities", e.geometry.kind()));
        new.push(e);
    }
    let ids = new.iter().map(|e| e.id.clone()).collect();
    sketch.entities.extend(new);
    Ok(ids)
}
