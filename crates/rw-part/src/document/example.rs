//! One worked example of every kind of feature, made from its definition: the
//! fields that have to be given, each with a value its type and limits allow.
//! Only a drawing is written out, once, because the table does not say what to
//! draw.

use serde_json::{Map, Value as Json, json};

use super::def::{FeatureKind, FieldDef, FieldType, RefKind};
use super::value::QuantityKind;
use super::{Feature, FieldValue, Preset};

/// A feature of this kind as an edit gives it. Names in `<...>` stand for
/// those of the part at hand.
#[must_use]
pub fn example(kind: FeatureKind) -> Json {
    let mut out = Map::from_iter([("kind".to_owned(), Json::from(kind.name()))]);
    // The options decide which fields exist.
    let mut f = Feature::new(kind, "f1", "");
    for d in kind.def().fields {
        if !f.applies(d) {
            continue;
        }
        if d.default.is_none() {
            out.insert(d.name.to_owned(), field(d));
        } else if let Some(p @ (Preset::Choice(_) | Preset::Boolean(_))) = d.default {
            f.fields.insert(d.name, FieldValue::from(p));
        }
    }
    if kind == FeatureKind::Sketch {
        drawing(&mut out);
    }
    out.into()
}

fn field(d: &FieldDef) -> Json {
    match d.ty {
        FieldType::Quantity { quantity } => number(d, quantity),
        FieldType::Boolean => false.into(),
        // The first one its help gives.
        FieldType::Text => d.summary.split('`').nth(1).unwrap_or(d.title).into(),
        FieldType::Choice { options } => options[0].name.into(),
        FieldType::Reference {
            of, max: Some(1), ..
        } => reference(of[0]),
        // Several sketches are several, `f1`, `f2` and so on.
        FieldType::Reference { of, min, .. } if of[0] == RefKind::Sketch => (1..=min.max(1))
            .map(|n| json!({ "sketch": format!("f{n}") }))
            .collect(),
        FieldType::Reference { of, min, .. } => (0..min.max(1)).map(|_| reference(of[0])).collect(),
        FieldType::Profiles => json!({ "sketch": "f1", "pick": "material" }),
    }
}

/// A round number inside the field's limits.
fn number(d: &FieldDef, quantity: QuantityKind) -> Json {
    let usual = match quantity {
        QuantityKind::Length => 5.0,
        QuantityKind::Angle => 45.0,
        QuantityKind::Count => 4.0,
        QuantityKind::Ratio => 0.5,
    };
    let low = d.min.map_or(f64::NEG_INFINITY, |l| l.value);
    let high = d.max.map_or(f64::INFINITY, |l| l.value);
    let x = if low < usual && usual < high {
        usual
    } else if high.is_finite() && low.is_finite() {
        f64::midpoint(low, high)
    } else if low.is_finite() {
        low + 1.0
    } else {
        high - 1.0
    };
    match quantity.unit() {
        "" if x.fract() == 0.0 => json!(x as i64),
        "" => json!(x),
        unit => format!("{x} {unit}").into(),
    }
}

fn reference(kind: RefKind) -> Json {
    let name = match kind {
        RefKind::Face => "<a face>",
        RefKind::Edge => "<an edge>",
        RefKind::Vertex => "<a corner>",
        RefKind::Body => "<a body>",
        RefKind::Sketch => "f1",
        RefKind::SketchPoint => "f1/p2",
        RefKind::SketchCurve => "f1/l6",
        RefKind::Feature => "f10",
        RefKind::Component => "<a component>",
        RefKind::Part => "<another part>",
        RefKind::Plane | RefKind::Axis | RefKind::Point | RefKind::Frame => kind.built_in()[0],
    };
    json!({ kind.key(): name })
}

/// A 40 by 20 mm rectangle with one corner on the origin, every freedom taken.
/// The ids are the caller's own.
fn drawing(out: &mut Map<String, Json>) {
    let Json::Object(drawn) = json!({
        "entities": [
            { "id": "p1", "type": "point", "at": [0, 0] },
            { "id": "p2", "type": "point", "at": [40, 0] },
            { "id": "p3", "type": "point", "at": [40, 20] },
            { "id": "p4", "type": "point", "at": [0, 20] },
            { "id": "l5", "type": "line", "start": "p1", "end": "p2" },
            { "id": "l6", "type": "line", "start": "p2", "end": "p3" },
            { "id": "l7", "type": "line", "start": "p3", "end": "p4" },
            { "id": "l8", "type": "line", "start": "p4", "end": "p1" },
        ],
        "constraints": [
            { "id": "k9", "type": "coincident", "of": ["p1", "origin"] },
            { "id": "k10", "type": "horizontal", "of": ["l5"] },
            { "id": "k11", "type": "vertical", "of": ["l6"] },
            { "id": "k12", "type": "horizontal", "of": ["l7"] },
            { "id": "k13", "type": "vertical", "of": ["l8"] },
        ],
        "dimensions": [
            { "id": "d14", "name": "Width", "type": "length", "of": ["l5"], "value": "40 mm" },
            { "id": "d15", "name": "Depth", "type": "length", "of": ["l6"], "value": "20 mm" },
        ],
    }) else {
        return;
    };
    out.extend(drawn);
}

#[cfg(test)]
mod tests {
    use super::super::{feature_from_json, feature_schema};
    use super::*;

    /// Whoever sends an example back gets a feature.
    #[test]
    fn every_example_reads_and_fits_its_schema() {
        for kind in FeatureKind::ALL {
            let e = example(*kind);
            feature_from_json("f20", "Example", &e)
                .unwrap_or_else(|d| panic!("{}: {e}\n{d:?}", kind.name()));
            let schema = feature_schema(*kind);
            let v = jsonschema::validator_for(&schema).unwrap();
            let wrong: Vec<String> = v.iter_errors(&e).map(|e| e.to_string()).collect();
            assert!(wrong.is_empty(), "{}: {wrong:?}", kind.name());
        }
        assert_eq!(
            example(FeatureKind::Fillet),
            json!({"kind": "fillet", "edges": [{"edge": "<an edge>"}], "radius": "5 mm"})
        );
        assert_eq!(example(FeatureKind::Thread)["size"], "M6");
    }
}
