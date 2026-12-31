//! What a step did to the custom parts ([`rw_api::HistoryStep::parts`]).
//!
//! The features come from the documents before and after, so every step has
//! them, an edit by hand and a restore too. What a call expected of the part,
//! and what is newly wrong with it, only a `part_edit` can say.

use rw_api::{PartFeatureChangeKind as Kind, PartStepFeature, PartStepRecord};
use rw_model::EvaluatedModel;
use rw_part::document::{Feature, PartDoc};

use super::read::numbers_of_row;
use crate::store::TomlStore;

/// Whether two states of a feature say the same: what a build wrote down in it
/// is nobody's change.
pub(super) fn same(a: &Feature, b: &Feature) -> bool {
    (&a.name, a.suppressed, &a.fields, &a.sketch) == (&b.name, b.suppressed, &b.fields, &b.sketch)
}

/// What a step that leads from `was` to `next`, evaluated as `model`, did to
/// each part. `None` for `was`: it is not known, so nothing is said.
pub(in crate::session) fn steps(
    was: Option<&TomlStore>,
    next: &TomlStore,
    model: &EvaluatedModel,
    mut edited: Option<PartStepRecord>,
) -> Vec<PartStepRecord> {
    let Some(was) = was else {
        return Vec::new();
    };
    let mut ids: Vec<&str> = (was.parts().chain(next.parts()))
        .map(|(id, _)| id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut out = Vec::new();
    for id in ids {
        let (before, after) = (was.part(id), next.part(id));
        let told = edited.take_if(|e| e.part == id);
        if told.is_none() && before.map(plain) == after.map(plain) {
            continue;
        }
        let row = (model.parts.get(id)).and_then(|p| p.row.as_ref());
        let mut record = told.unwrap_or_else(|| PartStepRecord {
            part: id.to_owned(),
            features: Vec::new(),
            numbers: None,
            expect: None,
            problems: Vec::new(),
        });
        record.features = features(before, after);
        record.numbers = record.numbers.or_else(|| row.map(numbers_of_row));
        out.push(record);
    }
    out
}

/// The document without what builds wrote down in it.
fn plain(doc: &PartDoc) -> PartDoc {
    let mut doc = doc.clone();
    for f in &mut doc.features {
        f.record = None;
    }
    doc
}

fn features(before: Option<&PartDoc>, after: Option<&PartDoc>) -> Vec<PartStepFeature> {
    let of = |f: &Feature, change| PartStepFeature {
        id: f.id.clone(),
        name: f.name.clone(),
        change,
    };
    let mut out = Vec::new();
    for f in after.into_iter().flat_map(|d| &d.features) {
        match before.and_then(|d| d.feature(&f.id)) {
            None => out.push(of(f, Kind::Added)),
            Some(old) if !same(old, f) => out.push(of(f, Kind::Changed)),
            Some(_) => {}
        }
    }
    let gone = (before.into_iter().flat_map(|d| &d.features))
        .filter(|f| after.is_none_or(|d| d.feature(&f.id).is_none()));
    out.extend(gone.map(|f| of(f, Kind::Deleted)));
    out
}
