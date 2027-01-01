//! Where a sketch lies, for the planes that need no kernel: the part's own
//! three, its origin frame, and planes offset from those. The rest (a face, a
//! plane through points, a mate frame) is the worker's to say
//! ([`crate::worker::BuiltSketch::frame`]).
//!
//! The rules are the worker's: `xz` looks along -y, `flip` turns the x axis and
//! the normal around, and `turn` goes counter-clockwise about the normal that
//! leaves.

use std::collections::BTreeMap;

use rw_model::PartFrame;

use crate::document::{FeatureKind, FieldValue, PartDoc, RefKind, Reference};

type V3 = [f64; 3];

/// The axes of the sketch at `at` in the feature list, in mm. `values` has the
/// numbers of the document by the pointers of [`PartDoc::values`]. `None` when it
/// takes a kernel to say, or when the plane is not there.
#[must_use]
pub fn of_sketch(doc: &PartDoc, at: usize, values: &BTreeMap<String, f64>) -> Option<PartFrame> {
    let f = doc.features.get(at)?;
    let on = plane(doc, reference(doc, at, "on")?, at, values)?;
    let turn = *values.get(&format!("/features/{at}/turn"))?;
    Some(laid(on, f.flag("flip"), turn))
}

/// The axes of a sketch on the plane `on`.
#[must_use]
pub fn laid(mut on: PartFrame, flip: bool, turn: f64) -> PartFrame {
    if flip {
        on.x = scaled(on.x, -1.0);
        on.z = scaled(on.z, -1.0);
    }
    let (sin, cos) = sin_cos(turn);
    let y = side(&on);
    on.x = [0, 1, 2].map(|i| on.x[i] * cos + y[i] * sin + 0.0);
    on
}

/// The y axis of a frame.
#[must_use]
pub fn side(f: &PartFrame) -> V3 {
    let (z, x) = (f.z, f.x);
    [
        z[1] * x[2] - z[2] * x[1] + 0.0,
        z[2] * x[0] - z[0] * x[2] + 0.0,
        z[0] * x[1] - z[1] * x[0] + 0.0,
    ]
}

fn reference<'d>(doc: &'d PartDoc, at: usize, field: &str) -> Option<&'d Reference> {
    match doc.features.get(at)?.fields.get(field)? {
        FieldValue::References(all) => all.first(),
        _ => None,
    }
}

/// The plane `r` as the feature at `before` finds it.
fn plane(
    doc: &PartDoc,
    r: &Reference,
    before: usize,
    values: &BTreeMap<String, f64>,
) -> Option<PartFrame> {
    let axes = |x: V3, z: V3| PartFrame {
        origin: [0.0; 3],
        x,
        z,
    };
    match (r.kind, r.name.as_str()) {
        (RefKind::Plane, "xy") | (RefKind::Frame, "origin") => {
            return Some(axes([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
        }
        (RefKind::Plane, "yz") => return Some(axes([0.0, 1.0, 0.0], [1.0, 0.0, 0.0])),
        (RefKind::Plane, "xz") => return Some(axes([1.0, 0.0, 0.0], [0.0, -1.0, 0.0])),
        (RefKind::Plane, _) => {}
        _ => return None,
    }
    // Only one that comes earlier is there, so this ends.
    let at = doc.features[..before].iter().position(|f| f.id == r.name)?;
    let f = &doc.features[at];
    if f.kind != FeatureKind::Plane || f.suppressed || f.choice("by") != Some("offset") {
        return None;
    }
    let mut on = plane(doc, reference(doc, at, "base")?, at, values)?;
    let by = scaled(on.z, *values.get(&format!("/features/{at}/offset"))?);
    on.origin = [0, 1, 2].map(|i| on.origin[i] + by[i] + 0.0);
    Some(laid(on, f.flag("flip"), 0.0))
}

fn scaled(a: V3, k: f64) -> V3 {
    // One zero: a negative one would be another text.
    a.map(|x| x * k + 0.0)
}

/// Quarter turns are exact.
fn sin_cos(degrees: f64) -> (f64, f64) {
    let turn = degrees.rem_euclid(360.0);
    match turn {
        0.0 => (0.0, 1.0),
        90.0 => (1.0, 0.0),
        180.0 => (0.0, -1.0),
        270.0 => (-1.0, 0.0),
        _ => turn.to_radians().sin_cos(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::document::feature_from_json;

    /// The axes of the last of `features`, each with the numbers it has.
    fn last(features: Vec<(&str, Value)>) -> Option<PartFrame> {
        let mut doc = PartDoc::new("Plate");
        for (id, f) in features {
            doc.features.push(feature_from_json(id, id, &f).unwrap());
        }
        let number = |v: &crate::document::Value| v.to_string().split(' ').next()?.parse().ok();
        let values = (doc.values().into_iter())
            .filter_map(|(at, _, v)| Some((at, number(v)?)))
            .collect();
        of_sketch(&doc, doc.features.len() - 1, &values)
    }

    fn axes(o: V3, x: V3, z: V3) -> Option<PartFrame> {
        Some(PartFrame { origin: o, x, z })
    }

    const X: V3 = [1.0, 0.0, 0.0];
    const Y: V3 = [0.0, 1.0, 0.0];
    const Z: V3 = [0.0, 0.0, 1.0];
    const O: V3 = [0.0; 3];

    fn back(a: V3) -> V3 {
        scaled(a, -1.0)
    }

    #[test]
    fn a_sketch_lies_as_its_plane_does_then_flipped_then_turned() {
        let on = |on: Value| last(vec![("f1", json!({ "kind": "sketch", "on": on }))]);
        assert_eq!(on(json!({ "plane": "xy" })), axes(O, X, Z));
        assert_eq!(on(json!({ "frame": "origin" })), axes(O, X, Z));
        assert_eq!(on(json!({ "plane": "yz" })), axes(O, Y, X));
        assert_eq!(on(json!({ "plane": "xz" })), axes(O, X, back(Y)));
        assert_eq!(side(&on(json!({ "plane": "xz" })).unwrap()), Z);
        assert_eq!(on(json!({ "face": "f1:top" })), None);

        let laid = last(vec![(
            "f1",
            json!({ "kind": "sketch", "on": { "plane": "xy" }, "flip": true, "turn": "90 deg" }),
        )]);
        assert_eq!(laid, axes(O, Y, back(Z)));
    }

    #[test]
    fn planes_are_followed_back_as_far_as_no_kernel_is_needed() {
        let up =
            json!({ "kind": "plane", "base": { "plane": "xz" }, "offset": "5 mm", "flip": true });
        let further = json!({ "kind": "plane", "base": { "plane": "f1" }, "offset": "2 mm" });
        let on = |id: &str| json!({ "kind": "sketch", "on": { "plane": id } });
        // Away from -y, and then back, as the first is flipped.
        let got = last(vec![("f1", up.clone()), ("f2", further), ("f3", on("f2"))]);
        assert_eq!(got, axes([0.0, -3.0, 0.0], back(X), Y));
        // One that comes later, one that is not there, one on a face.
        assert_eq!(last(vec![("f3", on("f9"))]), None);
        let face = json!({ "kind": "plane", "base": { "face": "f1:top" }, "offset": "5 mm" });
        assert_eq!(last(vec![("f2", face), ("f3", on("f2"))]), None);
        let mut doc = PartDoc::new("Plate");
        for (id, f) in [("f3", on("f1")), ("f1", up)] {
            doc.features.push(feature_from_json(id, id, &f).unwrap());
        }
        let numbers = ["/features/0/turn", "/features/1/offset"].map(|p| (p.to_owned(), 0.0));
        assert_eq!(of_sketch(&doc, 0, &numbers.into()), None);
    }
}
