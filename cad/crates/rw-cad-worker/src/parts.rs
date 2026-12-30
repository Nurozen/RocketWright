//! Answers a request to build a part.

use std::collections::BTreeMap;

use rw_cad::{Built, Fault, Status, build};
use rw_part::document::{PartDoc, parse, path_of};
use rw_part::worker::{
    Answer, BodyMesh, BuildPart, CadError, CadErrorCode, FeatureReport, FeatureStatus, Output,
    PartBuilt, PartWarning,
};

use crate::clock;

/// How far a triangle may be from the real surface, in mm: a tenth of what a
/// printer can show.
const CHORD_MM: f64 = 0.02;

/// Builds the part of `request`. What is wrong with a feature is in the
/// answer; an error is a request that cannot be read, or a result that cannot
/// be measured at all.
pub fn answer(request: &BuildPart) -> Answer {
    let source = &request.part;
    let doc = parse(&path_of(&source.id), &source.document).map_err(|found| {
        let first = found.first().map(|d| d.message.clone());
        let what = format!(
            "the document of `{}` does not read: {}",
            source.id,
            first.unwrap_or_default()
        );
        CadError::new(CadErrorCode::BadRequest, what)
    })?;
    let built = build(&doc, &source.values, &clock::cpu_ms);
    let unusable = |e: Fault| {
        let what = format!(
            "`{}` was built but cannot be used: {}",
            source.id, e.message
        );
        CadError::new(CadErrorCode::BadRequest, what)
    };
    let mut files = Vec::new();
    let mut meshes = Vec::new();
    for (body, mesh) in built.meshes(CHORD_MM).map_err(unusable)? {
        let file = mesh.encode().map_err(|e| {
            let what = format!("the mesh of `{body}` does not fit its file: {e}");
            CadError::new(CadErrorCode::TooLarge, what)
        })?;
        meshes.push(BodyMesh {
            body,
            key: blake3::hash(&file).to_hex().to_string(),
            bytes: file.len() as u64,
        });
        files.extend(file);
    }
    let answer = PartBuilt {
        summary: built.summary().map_err(unusable)?,
        features: built.outcomes.iter().map(report).collect(),
        records: new_records(&doc, &built),
        meshes,
        warnings: (built.warnings.iter())
            .map(|w| PartWarning {
                feature: w.feature.clone(),
                message: w.message.clone(),
            })
            .collect(),
    };
    Ok((Output::PartBuilt(Box::new(answer)), files))
}

fn report(o: &rw_cad::Outcome) -> FeatureReport {
    let (status, message) = match &o.status {
        Status::Ok => (FeatureStatus::Ok, None),
        Status::Suppressed => (FeatureStatus::Suppressed, None),
        Status::Failed(e) => (FeatureStatus::Failed, Some(e.message.clone())),
    };
    FeatureReport {
        id: o.id.clone(),
        status,
        message,
        ms: o.ms.max(0.0).round() as u32,
    }
}

/// The records the document does not have yet, or has otherwise.
fn new_records(
    doc: &PartDoc,
    built: &Built,
) -> BTreeMap<String, serde_json::Map<String, serde_json::Value>> {
    let had = |id: &str| doc.feature(id).and_then(|f| f.record.as_ref());
    let all = built.records.iter();
    all.filter(|(id, r)| had(id) != Some(r))
        .map(|(id, r)| (id.clone(), r.clone()))
        .collect()
}
