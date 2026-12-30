//! Part builds without a kernel, for tests: numbers made up from the request,
//! so that another request has other numbers, and one request always the same.
//!
//! A line of the part's description asks for trouble: `double: hang`,
//! `double: crash`, `double: slow 500` (milliseconds), `double: fail f18` (that
//! feature fails, which is an ordinary answer).

use serde_json::{Map, Value};

use super::{BuildPart, FeatureReport, FeatureStatus, PartBuilt, PartSummary, PartWarning};
use crate::document::{FeatureKind, PartDoc, parse, path_of};
use rw_model::{PartFrame, PartNames};

/// What a stand-in does with a request.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Answer(Box<PartBuilt>),
    /// Answers after so many milliseconds.
    Slow(u64, Box<PartBuilt>),
    Hang,
    Crash,
}

/// What the stand-in makes of `request`.
///
/// # Panics
/// When a document of the request does not parse: the session sends none.
#[must_use]
pub fn build(request: &BuildPart) -> Act {
    let part = &request.part;
    let doc = parse(&path_of(&part.id), &part.document)
        .unwrap_or_else(|e| panic!("the request's document does not parse: {e:?}"));
    let asked: Vec<&str> = (doc.description.lines())
        .filter_map(|l| l.trim().strip_prefix("double: "))
        .collect();
    let built = Box::new(answer(request, &doc, &asked));
    for a in asked {
        match a.split_once(' ').unwrap_or((a, "")) {
            ("hang", _) => return Act::Hang,
            ("crash", _) => return Act::Crash,
            ("slow", ms) => return Act::Slow(ms.parse().unwrap_or(0), built),
            _ => {}
        }
    }
    Act::Answer(built)
}

fn answer(request: &BuildPart, doc: &PartDoc, asked: &[&str]) -> PartBuilt {
    let all = std::iter::once(&request.part).chain(&request.uses);
    let size = 1.0
        + all
            .flat_map(|p| p.values.values())
            .map(|v| v.abs())
            .sum::<f64>();
    let edge = size.cbrt();
    let fails = |id: &str| asked.iter().any(|a| a.strip_prefix("fail ") == Some(id));
    let features = doc.features.iter().map(|f| FeatureReport {
        id: f.id.clone(),
        status: match (f.suppressed, fails(&f.id)) {
            (true, _) => FeatureStatus::Suppressed,
            (false, true) => FeatureStatus::Failed,
            (false, false) => FeatureStatus::Ok,
        },
        message: fails(&f.id).then(|| "it was asked to fail".to_owned()),
        ms: 1,
    });
    let made = |id: &str| Map::from_iter([("made".to_owned(), Value::from(id))]);
    let frames = (doc.features.iter()).filter(|f| f.kind == FeatureKind::MateFrame);
    PartBuilt {
        summary: PartSummary {
            bodies: 1,
            volume: size,
            area: 6.0 * edge * edge,
            center: [edge / 2.0; 3],
            inertia: [size * edge * edge / 6.0, size, size, 0.0, 0.0, 0.0],
            min: [0.0; 3],
            max: [edge; 3],
            frames: frames
                .map(|f| {
                    let frame = PartFrame {
                        origin: [edge, 0.0, 0.0],
                        x: [1.0, 0.0, 0.0],
                        z: [0.0, 0.0, 1.0],
                    };
                    (f.id.clone(), frame)
                })
                .collect(),
            names: PartNames {
                count: doc.features.len() as u32,
                hash: doc.content_hash(),
            },
        },
        features: features.collect(),
        records: (doc.features.iter())
            .filter(|f| f.record.is_none())
            .map(|f| (f.id.clone(), made(&f.id)))
            .collect(),
        meshes: Vec::new(),
        warnings: vec![PartWarning {
            feature: None,
            message: "this part was not built: a stand-in made its numbers up".into(),
        }],
    }
}
