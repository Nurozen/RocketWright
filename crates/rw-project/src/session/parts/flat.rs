//! A flat custom part as a drawing to cut along. The CAD worker says whether a
//! body is a plate and gives the outline of its face as the shape has it; here
//! that becomes the outline the writers of components' DXF and SVG files take.

use rw_api::ApiError;
use rw_part::document::{PartDoc, RefKind};
use rw_part::worker::{
    BodyReport, BuildPart, Call, CheckPlate, FaceOutline, OutlineCurve, OutlineFace, OutlineLoop,
    Output, PartBuilt, Plate,
};
use rw_solid::outline::Outline;
use rw_solid::tree::{Contour2, Point2, Region2, Seg2, contour_moved};

use super::{Session, bad_answer};

/// How often a stretch of a spline is halved at most.
const HALVINGS: u32 = 12;

impl Session {
    /// The two flat faces of every body of the part `id`, or a sentence, without
    /// its full stop, that says why it is no plate.
    pub(super) fn plates(
        &mut self,
        id: &str,
        part: &BuildPart,
        built: &PartBuilt,
    ) -> Result<Result<Vec<Plate>, String>, ApiError> {
        let mut out = Vec::new();
        for b in &built.bodies {
            let call = Call::CheckPlate(Box::new(CheckPlate {
                part: part.clone(),
                body: b.name.clone(),
            }));
            let answer = self.ask(call)?;
            let Output::Plate(said) = &answer.output else {
                return Err(bad_answer("the worker was asked for a plate"));
            };
            match (&said.plate, &said.why) {
                (Some(p), _) => out.push(p.clone()),
                (None, why) => {
                    let why = why.as_deref().unwrap_or("it is not a plate");
                    return Ok(Err(not_flat(self.document(id)?, built, b, why)));
                }
            }
        }
        Ok(Ok(out))
    }

    /// The drawing of the face `plate` names, its lower left corner at the
    /// origin, within `tolerance` mm of the face where a curve is none that a
    /// drawing has.
    pub(super) fn drawing(
        &mut self,
        part: &BuildPart,
        plate: &Plate,
        tolerance: f64,
    ) -> Result<Outline, ApiError> {
        let call = Call::OutlineFace(Box::new(OutlineFace {
            part: part.clone(),
            face: plate.face.clone(),
        }));
        let answer = self.ask(call)?;
        match &answer.output {
            Output::Outline(o) => outline(o, tolerance)
                .ok_or_else(|| bad_answer(&format!("`{}` came without an outline", plate.face))),
            _ => Err(bad_answer("the worker was asked for an outline")),
        }
    }
}

/// Why the body `b` is no plate, for a person. The worker has a face by its
/// label, which quotes the feature and the sketch's entities; here it is the
/// feature's name alone.
fn not_flat(doc: &PartDoc, built: &PartBuilt, b: &BodyReport, why: &str) -> String {
    let who = match built.bodies.len() {
        1 => doc.name.clone(),
        _ => format!("{} of {}", b.label, doc.name),
    };
    let heights = why
        .strip_prefix("its flat faces are at ")
        .and_then(|w| w.strip_suffix(" different heights, not two"));
    let because = if let Some(n) = heights {
        format!("it has flat faces at {n} heights instead of two")
    } else if let Some(face) = why.strip_suffix(" is not square to its flat faces") {
        let what = match face.strip_prefix('"').and_then(|f| f.strip_suffix('"')) {
            Some(label) => face_of(doc, built, &b.name, label),
            None => face.to_owned(),
        };
        format!("{what} is not square to its flat sides")
    } else {
        why.to_owned()
    };
    format!("{who} is not flat, because {because}")
}

fn face_of(doc: &PartDoc, built: &PartBuilt, body: &str, label: &str) -> String {
    let named = (built.named.iter())
        .find(|n| n.kind == RefKind::Face && n.body == body && n.label == label);
    let kind = match named.and_then(|n| n.shape.as_deref()) {
        Some("plane") => "a flat face",
        Some("cylinder") => "a round face",
        _ => "a face",
    };
    let feature = named.and_then(|n| {
        let id = n.feature.as_deref()?;
        doc.features.iter().find(|f| f.id == id)
    });
    feature.map_or_else(|| kind.to_owned(), |f| format!("{kind} of {}", f.name))
}

fn outline(face: &FaceOutline, tolerance: f64) -> Option<Outline> {
    let mut contours = face.loops.iter().map(|l| contour(l, tolerance));
    let outer = contours.next()??;
    let holes = contours.collect::<Option<Vec<_>>>()?;
    let (lo, _) = Outline::one(Region2 {
        outer: outer.clone(),
        holes: Vec::new(),
    })
    .bbox();
    let by = [-lo[0], -lo[1]];
    Some(Outline::one(Region2 {
        outer: contour_moved(&outer, by),
        holes: holes.iter().map(|h| contour_moved(h, by)).collect(),
    }))
}

fn contour(l: &OutlineLoop, tolerance: f64) -> Option<Contour2> {
    if let [OutlineCurve::Circle { center, radius, .. }] = &l.curves[..] {
        return Some(Contour2::Circle {
            center: *center,
            r: *radius,
        });
    }
    let start = l.curves.first()?.ends()[0];
    let mut segs = Vec::with_capacity(l.curves.len());
    let mut at = start;
    for (i, c) in l.curves.iter().enumerate() {
        // The kernel's ends meet to its own tolerance, and here to the bit.
        let to = match i + 1 == l.curves.len() {
            true => start,
            false => c.ends()[1],
        };
        segs.push(match c {
            OutlineCurve::Line { .. } => Seg2::Line { to },
            OutlineCurve::Arc {
                center,
                radius,
                ccw,
                ..
            } => Seg2::Arc {
                to,
                center: *center,
                radius: *radius,
                ccw: *ccw,
            },
            // A circle closes by itself.
            OutlineCurve::Circle { .. } => return None,
            OutlineCurve::Spline {
                degree,
                knots,
                points,
                weights,
            } => {
                let s = Spline {
                    degree: *degree as usize,
                    knots,
                    points,
                    weights,
                };
                let (mut points, params) = s.sampled(tolerance / 2.0)?;
                *points.first_mut()? = at;
                *points.last_mut()? = to;
                Seg2::Sampled {
                    points,
                    params,
                    max_dev: tolerance / 2.0,
                }
            }
        });
        at = to;
    }
    Some(Contour2::Path { start, segs })
}

struct Spline<'a> {
    degree: usize,
    knots: &'a [f64],
    points: &'a [[f64; 2]],
    weights: &'a [f64],
}

impl Spline<'_> {
    /// Points on it, each stretch halved until its middle is within `tolerance`
    /// of the straight line across. `None` when the numbers make no spline.
    fn sampled(&self, tolerance: f64) -> Option<(Vec<Point2>, Vec<f64>)> {
        let (p, n) = (self.degree, self.points.len());
        let sized = p > 0
            && n > p
            && self.knots.len() == n + p + 1
            && (self.weights.is_empty() || self.weights.len() == n)
            && self.knots.windows(2).all(|w| w[0] <= w[1]);
        if !sized {
            return None;
        }
        let first = self.knots[p];
        let (mut points, mut params) = (vec![self.at(p, first)], vec![first]);
        for span in p..n {
            let (a, b) = (self.knots[span], self.knots[span + 1]);
            if b <= a {
                continue;
            }
            // Quarters first: the middle of an S is on the line across it.
            let quarter = (b - a) / 4.0;
            let mut from = a;
            for k in 1..=4 {
                let to = if k == 4 {
                    b
                } else {
                    a + quarter * f64::from(k)
                };
                self.halve(
                    span,
                    [from, to],
                    tolerance,
                    HALVINGS,
                    &mut points,
                    &mut params,
                );
                from = to;
            }
        }
        (points.len() > 1).then_some((points, params))
    }

    fn halve(
        &self,
        span: usize,
        [a, b]: [f64; 2],
        tolerance: f64,
        left: u32,
        points: &mut Vec<Point2>,
        params: &mut Vec<f64>,
    ) {
        let (from, to) = (self.at(span, a), self.at(span, b));
        let middle = (a + b) / 2.0;
        let on = self.at(span, middle);
        let across = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
        let off = (on[0] - across[0]).hypot(on[1] - across[1]);
        if off > tolerance && left > 0 {
            self.halve(span, [a, middle], tolerance, left - 1, points, params);
            self.halve(span, [middle, b], tolerance, left - 1, points, params);
            return;
        }
        points.push(to);
        params.push(b);
    }

    /// The point at `t`, which is in the knot span `span` (de Boor).
    fn at(&self, span: usize, t: f64) -> Point2 {
        let p = self.degree;
        let mut d: Vec<[f64; 3]> = (span - p..=span)
            .map(|i| {
                let w = self.weights.get(i).copied().unwrap_or(1.0);
                let [x, y] = self.points[i];
                [x * w, y * w, w]
            })
            .collect();
        for r in 1..=p {
            for j in (r..=p).rev() {
                let i = j + span - p;
                let (lo, hi) = (self.knots[i], self.knots[i + p - r + 1]);
                let f = if hi > lo { (t - lo) / (hi - lo) } else { 0.0 };
                let before = d[j - 1];
                d[j] = [0, 1, 2].map(|k| (1.0 - f) * before[k] + f * d[j][k]);
            }
        }
        let [x, y, w] = d[p];
        [x / w, y / w]
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_part_that_is_not_flat_is_told_in_plain_words() {
        let text = include_str!("../../../../../fixtures/night-launch-lit/parts/carrier.part.toml");
        let doc = rw_part::document::parse("parts/carrier.part.toml", text).unwrap();
        let bore = doc.features.iter().find(|f| f.name == "Bore").unwrap();
        let label = "round face of \"Bore\" from `c6`, diameter 35 mm";
        let body = |name: &str, label: &str| {
            json!({ "name": name, "label": label, "volume": 1.0, "area": 1.0,
                "center": [0, 0, 0], "min": [0, 0, 0], "max": [1, 1, 1] })
        };
        let built: PartBuilt = serde_json::from_value(json!({
            "summary": { "bodies": 1, "volume": 1.0, "area": 1.0, "center": [0, 0, 0],
                "inertia": [0, 0, 0, 0, 0, 0], "min": [0, 0, 0], "max": [1, 1, 1], "names": { "count": 1, "hash": "" } },
            "features": [],
            "bodies": [body("b1", "Ring")],
            "named": [{ "kind": "face", "body": "b1", "name": "f1/side", "label": label,
                "exact": true, "shape": "cylinder", "feature": bore.id }]
        }))
        .unwrap();
        let said = |built: &PartBuilt, why: &str| not_flat(&doc, built, &built.bodies[0], why);
        assert_eq!(
            said(
                &built,
                &format!("\"{label}\" is not square to its flat faces")
            ),
            "Light carrier is not flat, because a round face of Bore is not square to its flat sides"
        );
        assert_eq!(
            said(&built, "\"\" is not square to its flat faces"),
            "Light carrier is not flat, because a face is not square to its flat sides"
        );
        let mut two = built.clone();
        two.bodies.push(two.bodies[0].clone());
        assert_eq!(
            said(&two, "its flat faces are at 3 different heights, not two"),
            "Ring of Light carrier is not flat, because it has flat faces at 3 heights instead \
             of two"
        );
    }

    /// A quarter of a circle as a rational spline, and the two lines that close
    /// it.
    #[test]
    fn a_spline_is_drawn_within_the_tolerance() {
        let l = OutlineLoop {
            curves: vec![
                OutlineCurve::Line {
                    from: [0.0, 0.0],
                    to: [10.0, 0.0],
                },
                OutlineCurve::Spline {
                    degree: 2,
                    knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    points: vec![[10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
                    weights: vec![1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0],
                },
                OutlineCurve::Line {
                    from: [0.0, 10.0],
                    to: [0.0, 0.0],
                },
            ],
        };
        let Some(Contour2::Path { segs, .. }) = contour(&l, 0.02) else {
            panic!("no contour");
        };
        let Seg2::Sampled { points, .. } = &segs[1] else {
            panic!("{segs:?}");
        };
        assert!((points.len() > 8) && points.len() < 60, "{}", points.len());
        for w in points.windows(2) {
            let middle = [(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0];
            assert!((w[0][0].hypot(w[0][1]) - 10.0).abs() < 1e-9, "{w:?}");
            assert!(10.0 - middle[0].hypot(middle[1]) < 0.01, "{w:?}");
        }
        let face = FaceOutline {
            frame: rw_model::PartFrame {
                origin: [0.0; 3],
                x: [1.0, 0.0, 0.0],
                z: [0.0, 0.0, 1.0],
            },
            loops: vec![l],
        };
        let drawn = outline(&face, 0.02).unwrap();
        rw_solid::write::dxf(&drawn, 0.02).unwrap();
        rw_solid::write::svg(&drawn, 0.02).unwrap();
    }
}
