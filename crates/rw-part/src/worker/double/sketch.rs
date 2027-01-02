//! Sketches without a solver: everything stays where it is drawn.
//!
//! Each constraint and each dimension takes one freedom away. Two dimensions of
//! one kind on the same things say it twice, or clash when their numbers
//! differ. What is dragged goes where the pointer is as long as anything is
//! free, and takes nothing with it but its own points.

use std::collections::BTreeMap;

use rw_model::PartFrame;
use serde_json::Value;

use crate::document::sketch::{Entity, Geometry, Sketch};
use crate::document::{PartDoc, feature_from_json};
use crate::plane::of_sketch;
use crate::worker::{
    BuiltSketch, CadError, CadErrorCode, Dragged, LoopFault, LoopFaultKind, OutlineCurve,
    OutlineLoop, RuleState, SketchDrag, SketchRegion, SketchRegions, SketchSolved, SketchState,
    SketchStatus, SolveSketch,
};

type P2 = [f64; 2];

/// What the stand-in makes of a sketch.
///
/// # Errors
/// When it does not read, a dimension has no number, or what is dragged is not
/// there.
pub fn solve(request: &SolveSketch) -> Result<SketchSolved, CadError> {
    let bad = |what: String| CadError::new(CadErrorCode::BadRequest, what);
    let json = Value::Object(request.sketch.clone());
    let feature = feature_from_json(&request.feature, &request.feature, &json)
        .map_err(|e| bad(format!("the sketch does not read: {}", e[0].message)))?;
    let sketch = feature
        .sketch
        .ok_or_else(|| bad(format!("`{}` is no sketch", request.feature)))?;
    let state = state(&sketch, &|at| request.values.get(at).copied());
    if let Some(what) = missing(&sketch, &|at| request.values.get(at).copied()) {
        return Err(bad(format!("{what} has no value")));
    }
    let solves = !matches!(state.status, SketchStatus::Conflict | SketchStatus::Failed);
    let Some(drag) = &request.drag else {
        return Ok(SketchSolved {
            regions: solves.then(|| regions(&sketch)),
            state,
            drag: None,
        });
    };
    dragged(&sketch, state, drag)
        .ok_or_else(|| bad(format!("there is no `{}` in the sketch", drag.of)))
}

/// The sketch of the feature at `i` as a build leaves it. One whose place takes
/// a kernel to say lies on `xy`.
pub(super) fn built(
    doc: &PartDoc,
    i: usize,
    values: &BTreeMap<String, f64>,
) -> Option<BuiltSketch> {
    let sketch = doc.features[i].sketch.as_ref()?;
    let value = |at: &str| values.get(&format!("/features/{i}/{at}")).copied();
    Some(BuiltSketch {
        frame: of_sketch(doc, i, values).unwrap_or(PartFrame {
            origin: [0.0; 3],
            x: [1.0, 0.0, 0.0],
            z: [0.0, 0.0, 1.0],
        }),
        state: state(sketch, &value),
        faults: regions(sketch).faults,
    })
}

fn missing(sketch: &Sketch, value: &dyn Fn(&str) -> Option<f64>) -> Option<String> {
    (0..sketch.dimensions.len())
        .filter(|n| !sketch.dimensions[*n].is_driven())
        .map(|n| format!("dimensions/{n}/value"))
        .find(|at| value(at).is_none())
}

fn state(sketch: &Sketch, value: &dyn Fn(&str) -> Option<f64>) -> SketchState {
    let points = points(sketch);
    let mut radii = BTreeMap::new();
    for e in &sketch.entities {
        if let Geometry::Circle { radius: r, .. }
        | Geometry::Ellipse {
            minor_radius: r, ..
        } = &e.geometry
        {
            radii.insert(e.id.clone(), *r);
        }
    }
    let mut rules: BTreeMap<String, RuleState> = (sketch.constraints.iter())
        .map(|c| (c.id.clone(), RuleState::Satisfied))
        .collect();
    let mut worst = RuleState::Satisfied;
    let mut driven = BTreeMap::new();
    for (n, d) in sketch.dimensions.iter().enumerate() {
        if d.is_driven() {
            driven.insert(d.id.clone(), 1.0);
            continue;
        }
        let of = |m: usize| value(&format!("dimensions/{m}/value"));
        let twin = (sketch.dimensions[..n].iter().enumerate())
            .find(|(_, o)| !o.is_driven() && (o.kind, &o.of, o.along) == (d.kind, &d.of, d.along));
        let how = match twin {
            None => RuleState::Satisfied,
            Some((m, _)) if of(m) == of(n) => RuleState::Redundant,
            Some((_, o)) => {
                rules.insert(o.id.clone(), RuleState::Conflicting);
                RuleState::Conflicting
            }
        };
        if how != RuleState::Satisfied && worst != RuleState::Conflicting {
            worst = how;
        }
        rules.insert(d.id.clone(), how);
    }
    // Two numbers for each point of its own and one for each radius.
    let numbers = 2 * (points.len() - 1) + radii.len();
    let held = rules.values().filter(|r| **r == RuleState::Satisfied);
    let freedom = numbers.saturating_sub(held.count());
    let status = match worst {
        RuleState::Conflicting => SketchStatus::Conflict,
        RuleState::Redundant => SketchStatus::Over,
        RuleState::Satisfied if freedom > 0 => SketchStatus::Under,
        RuleState::Satisfied => SketchStatus::Full,
    };
    SketchState {
        status,
        freedom: freedom as u32,
        free: match freedom {
            0 => Vec::new(),
            _ => sketch.entities.iter().map(|e| e.id.clone()).collect(),
        },
        points,
        radii,
        driven,
        rules,
        message: (status == SketchStatus::Conflict)
            .then(|| "the sketch cannot be solved: two dimensions differ".to_owned()),
        ..SketchState::default()
    }
}

pub(super) fn points(sketch: &Sketch) -> BTreeMap<String, P2> {
    let own = sketch.entities.iter().filter_map(|e| match &e.geometry {
        Geometry::Point { at } => Some((e.id.clone(), *at)),
        _ => None,
    });
    std::iter::once(("origin".to_owned(), [0.0; 2]))
        .chain(own)
        .collect()
}

/// The points a curve moves with.
fn points_of(e: &Entity) -> Vec<&String> {
    match &e.geometry {
        Geometry::Point { .. } => vec![&e.id],
        Geometry::Line { start, end } => vec![start, end],
        Geometry::Arc { center, start, end } => vec![center, start, end],
        Geometry::Circle { center, .. } => vec![center],
        Geometry::Ellipse { center, major, .. } => vec![center, major],
        Geometry::Spline { through, .. } => through.iter().collect(),
        Geometry::Text { at, .. } => vec![at],
        Geometry::Projected { .. } => Vec::new(),
    }
}

fn dragged(sketch: &Sketch, mut state: SketchState, drag: &SketchDrag) -> Option<SketchSolved> {
    let e = sketch.entity(&drag.of);
    if e.is_none() && !matches!(drag.of.as_str(), "origin" | "x_axis" | "y_axis") {
        return None;
    }
    let own = state.points.get(&drag.of).copied();
    let from = own.or(drag.from).unwrap_or(drag.to);
    let goes = e.is_some() && state.freedom > 0 && state.status != SketchStatus::Conflict;
    for p in e.filter(|_| goes).map(points_of).unwrap_or_default() {
        if let Some(at) = state.points.get_mut(p).filter(|_| p != "origin") {
            *at = [at[0] + drag.to[0] - from[0], at[1] + drag.to[1] - from[1]];
        }
    }
    Some(SketchSolved {
        state,
        regions: None,
        drag: Some(Dragged {
            at: if goes { drag.to } else { from },
            reached: goes || from == drag.to,
            more: false,
        }),
    })
}

/// Each circle, and each row of lines and arcs that share their ends.
fn regions(sketch: &Sketch) -> SketchRegions {
    let at = points(sketch);
    let mut out = SketchRegions::default();
    let mut rows: Vec<Vec<&Entity>> = Vec::new();
    for e in sketch.entities.iter().filter(|e| !e.construction) {
        match &e.geometry {
            Geometry::Circle { center, radius } => {
                let circle = OutlineCurve::Circle {
                    center: at.get(center).copied().unwrap_or_default(),
                    radius: *radius,
                    ccw: true,
                };
                let area = std::f64::consts::PI * radius * radius;
                out.closed
                    .push(region(sketch, vec![e.id.clone()], area, vec![circle]));
            }
            Geometry::Line { .. } | Geometry::Arc { .. } => {
                let ends = ends(e);
                let meets = |row: &Vec<&Entity>| {
                    row.iter()
                        .any(|o| self::ends(o).iter().any(|p| ends.contains(p)))
                };
                let (mut with, apart): (Vec<_>, Vec<_>) = rows.into_iter().partition(meets);
                rows = apart;
                with.push(vec![e]);
                rows.push(with.concat());
            }
            _ => {}
        }
    }
    for mut row in rows {
        row.sort_by_key(|e| sketch.entities.iter().position(|o| o.id == e.id));
        let curves: Vec<String> = row.iter().map(|e| e.id.clone()).collect();
        let mut meet: BTreeMap<&String, usize> = BTreeMap::new();
        for p in row.iter().flat_map(|e| ends(e)) {
            *meet.entry(p).or_default() += 1;
        }
        let loose: Vec<P2> = (meet.iter().filter(|(_, n)| **n == 1))
            .filter_map(|(p, _)| at.get(*p).copied())
            .collect();
        if loose.is_empty() {
            let line = |e: &&Entity| {
                let [from, to] = ends(e).map(|p| at.get(p).copied().unwrap_or_default());
                OutlineCurve::Line { from, to }
            };
            let around: Vec<OutlineCurve> = row.iter().map(line).collect();
            let twice: f64 = (around.iter().map(OutlineCurve::ends))
                .map(|[a, b]| a[0] * b[1] - a[1] * b[0])
                .sum();
            out.closed
                .push(region(sketch, curves, twice.abs() / 2.0, around));
        } else {
            out.faults.push(LoopFault {
                what: LoopFaultKind::Open,
                message: format!("the loop of {} is not closed", curves.join(", ")),
                curves,
                at: loose,
            });
        }
    }
    out
}

fn ends(e: &Entity) -> [&String; 2] {
    match &e.geometry {
        Geometry::Line { start, end } | Geometry::Arc { start, end, .. } => [start, end],
        _ => [&e.id; 2],
    }
}

fn region(
    sketch: &Sketch,
    outer: Vec<String>,
    area: f64,
    curves: Vec<OutlineCurve>,
) -> SketchRegion {
    let shape = sketch.shapes.iter().find(|s| s.members == outer);
    SketchRegion {
        name: shape.map_or_else(|| outer.join(", "), |s| s.name.clone()),
        outer,
        holes: Vec::new(),
        sides: Vec::new(),
        area,
        loops: vec![OutlineLoop { curves }],
    }
}
