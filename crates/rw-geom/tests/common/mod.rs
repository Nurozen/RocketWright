//! Shared helpers for the rw-geom integration tests. Inputs are embedded with
//! `include_str!`, so the tests touch no filesystem API (I5).
#![allow(dead_code)]

use std::f64::consts::PI;

use rw_geom::segments::{Contour2, Point2, Seg2};
use rw_model::EvaluatedModel;
use serde_json::{Value, json};

/// The M1.5 contract fixture model (`fixtures/contracts/evaluated-model.json`).
pub fn fixture_model() -> EvaluatedModel {
    let v: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/contracts/evaluated-model.json"
    )))
    .expect("fixture json");
    serde_json::from_value(v["payload"].clone()).expect("fixture model")
}

/// One evaluated component as JSON (`shape` already tagged with `type`).
pub fn comp(id: &str, parent: Option<&str>, x_fore: f64, x_aft: f64, shape: Value) -> Value {
    json!({
        "id": id,
        "name": id,
        "parent": parent,
        "children": [],
        "containment": "axial",
        "aero": true,
        "cut": false,
        "x_fore": x_fore,
        "x_aft": x_aft,
        "radial": 0.0,
        "roll": 0.0,
        "instances": [{ "index": 0, "offset": [0.0, 0.0, 0.0], "roll": 0.0 }],
        "anchors": [],
        "shape": shape
    })
}

/// A model with the fixture's envelope and the given components.
pub fn model(components: Vec<Value>, ref_diameter: f64) -> EvaluatedModel {
    let mut m = fixture_model();
    m.components = components
        .into_iter()
        .map(|c| serde_json::from_value(c).expect("component"))
        .collect();
    m.reference.diameter = ref_diameter;
    m.reference.area = std::f64::consts::PI * ref_diameter * ref_diameter / 4.0;
    m
}

pub fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * b.abs().max(1.0)
}

pub fn close3(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
}

/// A path's start and segments; panics on a circle.
pub fn path(c: &Contour2) -> (Point2, &[Seg2]) {
    match c {
        Contour2::Path { start, segs } => (*start, segs),
        Contour2::Circle { .. } => panic!("not a path"),
    }
}

/// A path's start and every segment's end, the closing point included.
pub fn ends(c: &Contour2) -> Vec<Point2> {
    let (start, segs) = path(c);
    let mut v = vec![start];
    v.extend(segs.iter().map(|s| s.end().unwrap()));
    v
}

/// Volume swept by a counter-clockwise polygon in `(x, r)` turned once about
/// the x axis (Green's theorem on `V = 2 pi * integral of r dA`).
pub fn revolved_volume(p: &[Point2]) -> f64 {
    let n = p.len();
    -PI / 3.0
        * (0..n)
            .map(|i| {
                let (a, b) = (p[i], p[(i + 1) % n]);
                (b[0] - a[0]) * (a[1] * a[1] + a[1] * b[1] + b[1] * b[1])
            })
            .sum::<f64>()
}
