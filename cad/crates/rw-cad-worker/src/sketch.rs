//! Answers what a sketch solves to, and keeps the last one for the frames of a
//! drag.

use rw_cad::sketch::{Outside, Sketcher};
use rw_cad::{Built, Fault};
use rw_part::document::feature_from_json;
use rw_part::document::sketch::Geometry;
use rw_part::worker::{Answer, CadError, CadErrorCode, Output, SolveSketch};
use serde_json::Value;

/// The sketch that was solved last, by its request without the drag.
#[derive(Default)]
pub struct Sketches {
    held: Option<(SolveSketch, Sketcher)>,
}

impl Sketches {
    /// `part` builds what the sketch is drawn on, when it needs it.
    pub fn solve(
        &mut self,
        mut request: SolveSketch,
        part: impl FnOnce(&SolveSketch) -> Result<Option<Outside>, CadError>,
    ) -> Answer {
        let drag = request.drag.take();
        let known = self.held.take().filter(|(r, _)| *r == request);
        let (request, mut sketcher) = match known {
            Some(held) => held,
            None => {
                let sketcher = open(&request, part)?;
                (request, sketcher)
            }
        };
        let answer = match &drag {
            None => Ok(sketcher.at_rest()),
            Some(d) => sketcher.drag(d).map_err(refused),
        };
        self.held = Some((request, sketcher));
        Ok((Output::SketchSolved(Box::new(answer?)), Vec::new()))
    }
}

fn open(
    request: &SolveSketch,
    part: impl FnOnce(&SolveSketch) -> Result<Option<Outside>, CadError>,
) -> Result<Sketcher, CadError> {
    let feature = feature(request)?;
    let Some(content) = &feature.sketch else {
        return Err(bad(format!("`{}` is no sketch", request.feature)));
    };
    let outside = part(request)?.unwrap_or_default();
    let value = |at: &str| match request.values.get(at) {
        Some(v) if v.is_finite() => Ok(*v),
        _ => Err(Fault::input(format!("{at} has no value"))),
    };
    Sketcher::new(content, &outside, &value).map_err(refused)
}

fn feature(request: &SolveSketch) -> Result<rw_part::document::Feature, CadError> {
    let json = Value::Object(request.sketch.clone());
    feature_from_json(&request.feature, &request.feature, &json).map_err(|found| {
        let first = found.first().map(|d| d.message.clone());
        let what = format!(
            "the sketch `{}` does not read: {}",
            request.feature,
            first.unwrap_or_default()
        );
        bad(what)
    })
}

/// What the sketch of `request` takes from `built`, the part it is drawn on.
pub fn around(request: &SolveSketch, built: &Built) -> Result<Outside, CadError> {
    let turn = request.values.get("turn").copied().unwrap_or(0.0);
    let components = (request.part.as_ref()).map_or(&[][..], |p| &p.uses.components);
    let found = built.around(&feature(request)?, turn, components);
    found.map_err(refused)
}

/// Whether anything in it comes from outside.
pub fn looks_out(request: &SolveSketch) -> Result<bool, CadError> {
    let feature = feature(request)?;
    Ok(feature.sketch.is_some_and(|s| {
        let projected = |g: &Geometry| matches!(g, Geometry::Projected { .. });
        s.entities.iter().any(|e| projected(&e.geometry))
            || s.constraints.iter().any(|c| c.curve.is_some())
    }))
}

fn bad(what: String) -> CadError {
    CadError::new(CadErrorCode::BadRequest, what)
}

fn refused(e: Fault) -> CadError {
    bad(e.message)
}
