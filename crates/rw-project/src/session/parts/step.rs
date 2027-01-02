//! What a step did to the custom parts ([`rw_api::HistoryStep::parts`]).
//!
//! The features, and the sizes with what they were, come from the documents
//! before and after, so every step has them, an edit by hand and a restore too.
//! What a call expected of the part, and what is newly wrong with it, only a
//! `part_edit` can say.

use std::collections::BTreeMap;

use rw_api::{
    PartFeatureChangeKind as Kind, PartStepFeature, PartStepRecord, PartStepSize, PartStepValue,
};
use rw_model::EvaluatedModel;
use rw_model::parts::{PartUse, Rocket};
use rw_part::document::{Feature, PartDoc, QuantityKind, Value};

use super::read::numbers_of_row;
use super::settle::source;
use crate::library::Library;
use crate::store::TomlStore;

/// The files at one end of a step, and what they come to.
#[derive(Clone, Copy)]
pub(in crate::session) struct End<'a> {
    pub store: &'a TomlStore,
    pub model: &'a EvaluatedModel,
}

/// Whether two states of a feature say the same: what a build wrote down in it
/// is nobody's change.
pub(super) fn same(a: &Feature, b: &Feature) -> bool {
    (&a.name, a.suppressed, &a.fields, &a.sketch) == (&b.name, b.suppressed, &b.fields, &b.sketch)
}

/// What a step that leads from `was` to `next` did to each part. `None` for
/// `was`: it is not known, so nothing is said.
pub(in crate::session) fn steps(
    was: Option<End<'_>>,
    next: End<'_>,
    library: &Library,
    mut edited: Option<PartStepRecord>,
) -> Vec<PartStepRecord> {
    let Some(was) = was else {
        return Vec::new();
    };
    let mut ids: Vec<&str> = (was.store.parts().chain(next.store.parts()))
        .map(|(id, _)| id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut out = Vec::new();
    for id in ids {
        let (before, after) = (was.store.part(id), next.store.part(id));
        let told = edited.take_if(|e| e.part == id);
        if told.is_none() && before.map(plain) == after.map(plain) {
            continue;
        }
        let row = (next.model.parts.get(id)).and_then(|p| p.row.as_ref());
        let mut record = told.unwrap_or_else(|| PartStepRecord {
            part: id.to_owned(),
            features: Vec::new(),
            params: Vec::new(),
            numbers: None,
            expect: None,
            problems: Vec::new(),
        });
        record.features = features(before, after);
        if let (Some(before), Some(after)) = (before, after) {
            let (old, new) = (sizes(before), sizes(after));
            let set: Vec<_> = (new.iter())
                .filter_map(|n| Some((old.iter().find(|o| o.place == n.place)?, n)))
                .filter(|(o, n)| o.kind == n.kind && o.set != n.set)
                .collect();
            // What they come to takes the rocket, and most steps set no size.
            if !set.is_empty() {
                let values = [was, next].map(|end| values(end, id, library));
                say_sizes(&mut record, &set, &values);
            }
        }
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
        sizes: Vec::new(),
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

/// A size as a document has it.
struct Size<'d> {
    place: Place<'d>,
    /// The dimension's own name.
    name: Option<&'d str>,
    kind: QuantityKind,
    set: &'d Value,
    /// Its pointer, by which its value is found.
    at: String,
}

/// What a size is the size of, whatever moves or is renamed.
#[derive(PartialEq)]
struct Place<'d> {
    /// None for a parameter.
    feature: Option<&'d str>,
    /// The dimension or the text of a sketch.
    item: Option<&'d str>,
    /// The parameter, or the field of the feature or the item.
    field: String,
}

fn sizes(doc: &PartDoc) -> Vec<Size<'_>> {
    (doc.values().into_iter())
        .filter_map(|(at, kind, set)| {
            let parts: Vec<&str> = at.split('/').skip(1).collect();
            let of = |i: &str| doc.features.get(i.parse::<usize>().ok()?);
            let (feature, item, name, field) = match parts[..] {
                ["params", name, _] => (None, None, None, name),
                ["features", f, "dimensions", n, field] => {
                    let f = of(f)?;
                    let d = (f.sketch.as_ref()?.dimensions).get(n.parse::<usize>().ok()?)?;
                    let name = Some(d.name.as_str()).filter(|n| !n.is_empty());
                    (Some(f), Some(&d.id), Some(name.unwrap_or(&d.id)), field)
                }
                ["features", f, "entities", n, field] => {
                    let f = of(f)?;
                    let e = (f.sketch.as_ref()?.entities).get(n.parse::<usize>().ok()?)?;
                    (Some(f), Some(&e.id), None, field)
                }
                ["features", f, field] => (Some(of(f)?), None, None, field),
                _ => return None,
            };
            let place = Place {
                feature: feature.map(|f| f.id.as_str()),
                item: item.map(String::as_str),
                field: field.to_owned(),
            };
            Some(Size {
                place,
                name,
                kind,
                set,
                at,
            })
        })
        .collect()
}

/// What the sizes of the part come to, by pointer, in mm, degrees and plain
/// numbers.
fn values(end: End<'_>, id: &str, library: &Library) -> BTreeMap<String, f64> {
    let rocket = Rocket::new(library.eval_sources(end.store.sources()), end.model);
    source(end.store, &rocket, &PartUse::plain(id))
        .map(|s| s.source.values)
        .unwrap_or_default()
}

/// Puts the sizes that are written otherwise, and do not come to the same, into
/// the record.
fn say_sizes(
    record: &mut PartStepRecord,
    set: &[(&Size<'_>, &Size<'_>)],
    [old, new]: &[BTreeMap<String, f64>; 2],
) {
    let told = |s: &Size<'_>, values: &BTreeMap<String, f64>| PartStepValue {
        value: values.get(&s.at).copied(),
        expression: s.set.expr().map(|_| s.set.to_string()),
    };
    for (o, n) in set {
        let (from, to) = (told(o, old), told(n, new));
        if from.value.is_some() && from.value == to.value {
            continue;
        }
        let size = PartStepSize {
            name: n.name.unwrap_or(&n.place.field).to_owned(),
            item: n.place.item.map(str::to_owned),
            kind: n.kind.name().to_owned(),
            from,
            to,
        };
        let Some(id) = n.place.feature else {
            record.params.push(size);
            continue;
        };
        if let Some(f) = record.features.iter_mut().find(|f| f.id == id) {
            f.sizes.push(size);
        }
    }
}
