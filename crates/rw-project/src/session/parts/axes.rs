//! Where a sketch lies on its part.
//!
//! The worker says it of every sketch it builds. Of one that is being drawn it
//! is worked out here where no kernel is needed ([`rw_part::plane`]), or taken
//! from the last build; for the rest (a face, a plane through points, a mate
//! frame) the part before the sketch is built with a bare sketch on the same
//! plane, once: what comes back is kept as any build is, and turning or flipping
//! the sketch asks nothing new.

use std::collections::BTreeMap;

use rw_api::{ApiError, ApiErrorCode, PartSketchFrame};
use rw_model::PartFrame;
use rw_model::parts::PartUse;
use rw_part::document::{Feature, PartDoc, feature_from_json};
use rw_part::plane;
use rw_part::worker::BuildPart;
use serde_json::{Map, Value};

use super::ops::fields_of;
use super::read::mm;
use super::settle::Kernel;
use super::{Session, err};
use crate::cad::cache::PartCache;
use crate::cad::{CadRole, CadService, api_error};

/// The fields of a sketch that say where it lies.
const LAID_BY: [&str; 4] = ["on", "origin", "flip", "turn"];

/// What is known of where a sketch lies.
#[derive(Debug, Clone)]
pub(super) enum Place {
    Known(PartFrame),
    /// This build has the plane, as its last feature.
    Built {
        request: Box<BuildPart>,
        flip: bool,
        turn: f64,
    },
}

impl Place {
    /// The axes, when they are at hand or `wanted` enough to build for them.
    pub(super) fn frame(
        &self,
        cad: &dyn CadService,
        cache: &PartCache,
        wanted: bool,
    ) -> Result<Option<PartSketchFrame>, ApiError> {
        let (request, flip, turn) = match self {
            Place::Known(f) => return Ok(Some(told(f))),
            Place::Built {
                request,
                flip,
                turn,
            } => (request, *flip, *turn),
        };
        let built = match cache.get(&request.key) {
            Some(b) => b,
            None if !wanted => return Ok(None),
            None => {
                // Not the worker of the sketches: a person draws on meanwhile.
                let kernel = Kernel {
                    cache,
                    pin: cad.kernel_pin(),
                    worker: Some((cad, CadRole::Build)),
                };
                match kernel.get((**request).clone()).map_err(api_error)? {
                    Some(b) => b,
                    None => return Ok(None),
                }
            }
        };
        let bare = built.features.last();
        match bare.and_then(|r| r.sketch.as_ref()) {
            Some(s) => Ok(Some(told(&plane::laid(s.frame.clone(), flip, turn)))),
            None if !wanted => Ok(None),
            None => {
                let why = bare.and_then(|r| r.message.clone());
                Err(err(
                    ApiErrorCode::InvalidInput,
                    format!(
                        "where the sketch lies cannot be worked out: {}",
                        why.unwrap_or_else(|| "it was not built".to_owned())
                    ),
                ))
            }
        }
    }
}

/// What of a sketch says where it lies, without the words that go with it.
fn laid_by(f: &Feature) -> Map<String, Value> {
    let mut all = fields_of(f);
    all.retain(|k, _| LAID_BY.contains(&k.as_str()));
    for o in all.values_mut().filter_map(Value::as_object_mut) {
        o.remove("label");
    }
    all
}

/// A frame as the API has it.
pub(super) fn told(f: &PartFrame) -> PartSketchFrame {
    let unit = |v: [f64; 3]| v.map(|x| (x * 1e12).round() / 1e12 + 0.0);
    PartSketchFrame {
        origin_mm: mm(f.origin),
        x: unit(f.x),
        y: unit(plane::side(f)),
        normal: unit(f.z),
    }
}

impl Session {
    /// Where the sketch at `at` of `doc` lies, which the project need not have
    /// so. `values` has the document's numbers up to it.
    pub(super) fn sketch_place(
        &self,
        part: &str,
        doc: &PartDoc,
        at: usize,
        values: &BTreeMap<String, f64>,
    ) -> Result<Place, ApiError> {
        if let Some(f) = plane::of_sketch(doc, at, values) {
            return Ok(Place::Known(f));
        }
        let f = &doc.features[at];
        // What comes before it is as it is saved, and what is drawn in it does not
        // say where it lies.
        let saved = self.store.part(part).and_then(|d| d.feature(&f.id));
        let as_saved = |s: &Feature| laid_by(s) == laid_by(f);
        if saved.is_some_and(as_saved)
            && let Some(built) = self.part_built(part)
            && let Some(s) =
                (built.features.iter().find(|r| r.id == f.id)).and_then(|r| r.sketch.as_ref())
        {
            return Ok(Place::Known(s.frame.clone()));
        }
        let mut before = doc.clone();
        before.features.truncate(at);
        // The build is found again by everything in it, so nothing of it may come
        // from what is drawn: not the sketch's name or number, nor how far the
        // document has counted.
        before.next_id = 1;
        before.count_ids();
        let id = before.new_feature_id();
        let mut bare = laid_by(f);
        bare.retain(|k, _| k == "on" || k == "origin");
        bare.insert("kind".to_owned(), f.kind.name().into());
        let bare = feature_from_json(&id, "Axes", &Value::Object(bare));
        let bare = bare.map_err(|_| err(ApiErrorCode::Internal, "a bare sketch does not read"))?;
        before.features.push(bare);
        before.appearances.clear();
        let request = self.planned(&PartUse::plain(part), &before)?.request;
        Ok(Place::Built {
            request: Box::new(request),
            flip: f.flag("flip"),
            turn: (values.get(&format!("/features/{at}/turn")).copied()).unwrap_or(0.0),
        })
    }
}
