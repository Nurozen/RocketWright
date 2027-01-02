//! Part builds without a kernel, for tests: numbers made up from the request,
//! so that another request has other numbers, and one request always the same.
//!
//! A line of the part's description asks for trouble: `double: hang`,
//! `double: crash`, `double: slow 500` (milliseconds), `double: fail f18` (that
//! feature fails, which is an ordinary answer).
//!
//! `double: kernel` has it play a kernel: its answer does not say that it is made
//! up ([`PartBuilt::is_made_up`]), so it is compared with what another one made.
//!
//! Two things fail on their own, so that a test can cause them by an edit: a
//! fillet of more than [`MOST_MM`], which says so, and a reference to a face,
//! edge or corner written as `<feature>/...` that no feature before it made.
//!
//! Every body is a cube, in a row along x. Every feature that makes a shape
//! gives its body two flat faces, a round one, two edges and a corner.

mod sketch;
mod solids;
mod tools;

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{
    Answer, Axes, BodyFile, BodyMesh, BodyRead, BodyReport, BuildPart, CadError, CadErrorCode,
    Call, Candidate, CheckPlate, ComponentShape, ExportPart, ExportedPart, FaceFrame, FaceOutline,
    FeatureReport, FeatureStatus, LostReference, MadeWith, MeasurePart, Measurement, Named,
    OutlineCurve, OutlineFace, OutlineLoop, Output, PICK_MM, PartBuilt, PartExported, PartFormat,
    PartSummary, PartWarning, PickPart, Picked, Plate, PlateCheck, Round, ShapeBuilt, Step, Target,
    ThreadReport,
};
use crate::document::sketch::{Geometry, SHIPPED_FONT};
use crate::document::{Feature, FeatureKind, FieldValue, PartDoc, RefKind, parse, path_of};
use crate::mesh::{Edge, Face, MeshFile, Vertex};
use rw_model::{PartFrame, PartNames};

pub use sketch::solve;
pub use solids::{check, export_solids};
pub use tools::apply;

/// The largest radius a fillet can have here.
pub const MOST_MM: f64 = 10.0;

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

/// What the stand-in says it is at when it goes on no more: the last feature of
/// the part.
#[must_use]
pub fn last_step(request: &BuildPart) -> Step {
    let part = &request.part;
    let doc = parse(&path_of(&part.id), &part.document).ok();
    let last = doc.as_ref().and_then(|d| d.features.last());
    last.map_or(Step::Rest, |f| Step::Feature {
        part: part.id.clone(),
        id: f.id.clone(),
    })
}

fn answer(request: &BuildPart, doc: &PartDoc, asked: &[&str]) -> PartBuilt {
    let all = std::iter::once(&request.part).chain(&request.uses.parts);
    let size = 1.0
        + all
            .flat_map(|p| p.values.values())
            .map(|v| v.abs())
            .sum::<f64>();
    let told = |id: &str| asked.iter().any(|a| a.strip_prefix("fail ") == Some(id));
    let mut named: Vec<Named> = Vec::new();
    let mut bodies: Vec<String> = Vec::new();
    let mut features = Vec::new();
    for (i, f) in doc.features.iter().enumerate() {
        let mut report = FeatureReport {
            id: f.id.clone(),
            status: FeatureStatus::Ok,
            code: None,
            message: None,
            hint: None,
            lost: lost(f, &named),
            ms: 1,
            sketch: None,
            thread: None,
        };
        let mut fail = |code: &str, message: String| {
            report.status = FeatureStatus::Failed;
            report.code = Some(code.to_owned());
            report.message = Some(message);
        };
        let radius = request.part.values.get(&format!("/features/{i}/radius"));
        if f.suppressed {
            report.status = FeatureStatus::Suppressed;
            report.lost.clear();
        } else if told(&f.id) {
            fail("kernel", "it was asked to fail".to_owned());
        } else if !report.lost.is_empty() {
            let what = format!("reference lost, {} missing", report.lost.len());
            fail("reference_lost", what);
        } else if f.kind == FeatureKind::Fillet && radius.is_some_and(|r| *r > MOST_MM) {
            let what = "the radius does not fit beside these edges";
            fail("kernel", what.to_owned());
            report.hint = Some(format!("the largest radius that builds is {MOST_MM} mm"));
        } else if makes_a_shape(f) {
            if bodies.is_empty() || f.choice("operation") == Some("new_body") {
                bodies.push(f.id.clone());
            }
            named.extend(made(f, i, &bodies[bodies.len() - 1]));
            report.thread = thread(f, i, &request.part.values).map(Box::new);
        } else if let Some(font) = not_sent(f, &request.uses) {
            fail("input", format!("the font file `{font}` was not sent"));
        } else if f.kind == FeatureKind::Sketch {
            report.sketch = sketch::built(doc, i, &request.part.values).map(Box::new);
        }
        features.push(report);
    }
    if bodies.is_empty() {
        bodies.push("f0".to_owned());
    }
    named.sort_by_key(|n| n.kind);

    // Rounded: the last bit of a cube root is the platform's own, and the
    // files made from it are named by their bytes.
    let edge = ((size / bodies.len() as f64).cbrt() * 1e6).round() / 1e6;
    let bodies: Vec<BodyReport> = (bodies.into_iter().enumerate())
        .map(|(i, name)| {
            let x = 2.0 * edge * i as f64;
            BodyReport {
                label: format!("Body {}", i + 1),
                name,
                volume: edge * edge * edge,
                area: 6.0 * edge * edge,
                center: [x + edge / 2.0, edge / 2.0, edge / 2.0],
                min: [x, 0.0, 0.0],
                max: [x + edge, edge, edge],
            }
        })
        .collect();
    let far = bodies.last().map_or(edge, |b| b.max[0]);
    let meshes = bodies.iter().map(|b| {
        let file = mesh(b);
        BodyMesh {
            body: b.name.clone(),
            key: blake3::hash(&file).to_hex().to_string(),
            bytes: file.len() as u64,
        }
    });
    let record = |id: &str| Map::from_iter([("made".to_owned(), Value::from(id))]);
    let frames = (doc.features.iter()).filter(|f| f.kind == FeatureKind::MateFrame);
    PartBuilt {
        summary: PartSummary {
            bodies: bodies.len() as u32,
            volume: size,
            area: 6.0 * edge * edge * bodies.len() as f64,
            center: [far / 2.0, edge / 2.0, edge / 2.0],
            inertia: [size * edge * edge / 6.0, size, size, 0.0, 0.0, 0.0],
            min: [0.0; 3],
            max: [far, edge, edge],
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
        features,
        records: (doc.features.iter())
            .filter(|f| f.record.is_none())
            .map(|f| (f.id.clone(), record(&f.id)))
            .collect(),
        meshes: meshes.collect(),
        warnings: (!asked.contains(&"kernel"))
            .then(|| PartWarning {
                feature: None,
                message: PartBuilt::MADE_UP.into(),
            })
            .into_iter()
            .collect(),
        bodies,
        named,
    }
}

fn makes_a_shape(f: &Feature) -> bool {
    use FeatureKind as K;
    !matches!(
        f.kind,
        K::Sketch | K::Plane | K::Axis | K::Point | K::MateFrame
    )
}

fn made(f: &Feature, i: usize, body: &str) -> Vec<Named> {
    use RefKind::{Edge, Face, Vertex};
    let one = |k: usize, kind, name: &str, shape: Option<&str>, size: Option<f64>| Named {
        kind,
        body: body.to_owned(),
        name: format!("{}/{name}", f.id),
        label: format!("{} \u{b7} {}", f.name, name.replace('+', " and ")),
        exact: name != "seam",
        shape: shape.map(str::to_owned),
        size,
        at: Some([i as f64, k as f64, 0.0]),
        feature: Some(f.id.clone()),
    };
    vec![
        one(0, Face, "start", Some("plane"), Some(4.0)),
        one(1, Face, "end", Some("plane"), Some(4.0)),
        one(2, Face, "side", Some("cylinder"), Some(12.5)),
        one(3, Edge, "end+side", Some("circle"), Some(6.25)),
        one(4, Edge, "seam", Some("line"), Some(2.0)),
        one(5, Vertex, "corner", None, None),
    ]
}

/// A font that a text of `f` names and that is not there.
fn not_sent<'f>(f: &'f Feature, uses: &MadeWith) -> Option<&'f str> {
    let entities = f.sketch.iter().flat_map(|s| &s.entities);
    let mut fonts = entities.filter_map(|e| match &e.geometry {
        Geometry::Text { font, .. } => Some(font.as_str()),
        _ => None,
    });
    fonts.find(|font| *font != SHIPPED_FONT && !uses.fonts.iter().any(|f| f.id == *font))
}

/// A thread as its fields say it. The stand-in has no table of sizes, and takes
/// each for a metric one of pitch 1.
fn thread(f: &Feature, i: usize, values: &BTreeMap<String, f64>) -> Option<ThreadReport> {
    let size = f.text("size").filter(|_| f.kind == FeatureKind::Thread)?;
    let length = values.get(&format!("/features/{i}/length"));
    Some(ThreadReport {
        size: size.to_owned(),
        diameter: size.trim_start_matches('M').parse().unwrap_or(6.0),
        pitch: 1.0,
        length: length.copied().unwrap_or(10.0),
        internal: false,
        left_handed: f.flag("left_handed"),
        modelled: f.choice("style") != Some("cosmetic"),
    })
}

/// The references of `f` written as a feature's that nothing in `named` is.
fn lost(f: &Feature, named: &[Named]) -> Vec<LostReference> {
    let of_a_shape = [RefKind::Face, RefKind::Edge, RefKind::Vertex];
    (f.fields.values())
        .filter_map(|v| match v {
            FieldValue::References(r) => Some(r),
            _ => None,
        })
        .flatten()
        .filter(|r| of_a_shape.contains(&r.kind) && r.name.contains('/'))
        .filter(|r| !named.iter().any(|n| n.name == r.name))
        .map(|r| LostReference {
            kind: r.kind,
            name: r.name.clone(),
            label: r.label.clone(),
            why: "nothing has this name any more".to_owned(),
            candidates: (named.iter())
                .filter(|n| n.kind == r.kind && n.exact)
                .take(2)
                .map(|n| Candidate {
                    name: n.name.clone(),
                    label: n.label.clone(),
                })
                .collect(),
        })
        .collect()
}

/// The mesh files of `built`, as its reply carries them.
#[must_use]
pub fn payload(built: &PartBuilt) -> Vec<u8> {
    built.bodies.iter().flat_map(mesh).collect()
}

/// A cube: each face with corners of its own, as the format asks.
fn mesh(b: &BodyReport) -> Vec<u8> {
    #[allow(clippy::cast_possible_truncation)]
    let corner = |bits: usize| {
        let at = |axis: usize| if bits >> axis & 1 == 1 { b.max } else { b.min }[axis] as f32;
        [at(0), at(1), at(2)]
    };
    let mut out = MeshFile::default();
    for axis in 0..3 {
        for side in 0..2 {
            // The other two axes, in the order that turns left seen from outside.
            let (u, v) = match side {
                0 => ((axis + 2) % 3, (axis + 1) % 3),
                _ => ((axis + 1) % 3, (axis + 2) % 3),
            };
            let mut normal = [0.0; 3];
            normal[axis] = if side == 1 { 1.0 } else { -1.0 };
            let first = out.positions.len() as u32;
            let base = side << axis;
            for bits in [base, base | 1 << u, base | 1 << u | 1 << v, base | 1 << v] {
                out.positions.push(corner(bits));
                out.normals.push(normal);
            }
            let start = out.triangles.len() as u32;
            out.triangles.push([first, first + 1, first + 2]);
            out.triangles.push([first, first + 2, first + 3]);
            out.faces.push(Face {
                triangles: start..start + 2,
                name: format!("{}/{axis}{side}", b.name),
                label: format!("{}, side {}", b.label, 2 * axis + side + 1),
            });
        }
    }
    out.edges.push(Edge {
        points: vec![corner(0), corner(1)],
        name: format!("{}/edge", b.name),
    });
    out.vertices.push(Vertex {
        position: corner(0),
        name: format!("{}/corner", b.name),
    });
    out.encode().unwrap_or_default()
}

/// What the stand-in answers to a question about finished parts: every call but
/// [`Call::BuildPart`], which can misbehave ([`Act`]), and those that are about
/// the worker itself. `None` for these.
#[must_use]
pub fn answer_to(call: &Call) -> Option<Answer> {
    let plain = |output| Ok((output, Vec::new()));
    Some(match call {
        Call::MeasurePart(r) => measure(r).map(|m| (Output::Measured(m), Vec::new())),
        Call::PickPart(r) => plain(Output::Picked(pick(r))),
        Call::ExportPart(r) => {
            let (said, files) = export(r);
            Ok((Output::PartExported(said), files))
        }
        Call::CheckPlate(r) => plate(r).map(|p| (Output::Plate(p), Vec::new())),
        Call::OutlineFace(r) => outline(r).map(|o| (Output::Outline(o), Vec::new())),
        Call::BuildShape(r) => plain(Output::ShapeBuilt(Box::new(shape(&r.shape)))),
        Call::CheckSolids(r) => check(r).map(|c| (Output::SolidsChecked(c), Vec::new())),
        Call::SolveSketch(r) => solve(r).map(|s| (Output::SketchSolved(Box::new(s)), Vec::new())),
        Call::ApplySketchTool(r) => {
            apply(r).map(|s| (Output::SketchChanged(Box::new(s)), Vec::new()))
        }
        Call::ReadBody(r) => plain(Output::BodyRead(Box::new(read_body(&r.file)))),
        Call::ExportSolids(r) => {
            export_solids(r).map(|(said, file)| (Output::SolidsExported(said), file))
        }
        _ => return None,
    })
}

fn no_such(name: &str) -> CadError {
    let what = format!("the part has no `{name}`");
    CadError::new(CadErrorCode::BadRequest, what)
}

fn whole(request: &BuildPart) -> PartBuilt {
    match build(request) {
        Act::Answer(b) | Act::Slow(_, b) => *b,
        Act::Hang | Act::Crash => panic!("a part that does not build is not asked about"),
    }
}

/// What the stand-in measures.
///
/// # Errors
/// When a target is not in the part.
pub fn measure(request: &MeasurePart) -> Result<Measurement, CadError> {
    let built = whole(&request.part);
    let find = |t: &Target| {
        let body = (t.kind == RefKind::Body)
            .then(|| built.bodies.iter().find(|b| b.name == t.name))
            .flatten()
            .map(|b| (b.min, None));
        let named = built.named.iter().find(|n| n.name == t.name);
        body.or_else(|| named.and_then(|n| n.at.map(|at| (at, Some(n)))))
            .ok_or_else(|| no_such(&t.name))
    };
    // Every round thing here has its axis along z, through its own point.
    let round = |at, n: Option<&Named>| {
        let shape = n.and_then(|n| n.shape.as_deref());
        matches!(shape, Some("cylinder" | "circle")).then_some(Round {
            at,
            along: [0.0, 0.0, 1.0],
            diameter: Some(2.0),
        })
    };
    let (at, first) = find(&request.a)?;
    let mut out = Measurement {
        round: round(at, first),
        ..Measurement::default()
    };
    if let Some(n) = first {
        match n.kind {
            RefKind::Face => out.area = n.size,
            _ => out.length = n.size,
        }
        out.radius = out.round.map(|_| 1.0);
    }
    if let Some(b) = &request.b {
        let (to, second) = find(b)?;
        let d: f64 = at.iter().zip(to).map(|(a, b)| (a - b) * (a - b)).sum();
        out.distance = Some(d.sqrt());
        out.angle = second.map(|_| 90.0);
        out.other_round = round(to, second);
        if out.round.and(out.other_round).is_some() {
            out.angle = Some(0.0);
            out.axes = Some(Axes {
                distance: (at[0] - to[0]).hypot(at[1] - to[1]),
                parallel: true,
            });
        }
    }
    Ok(out)
}

/// What is at a point: the things whose own point ([`Named::at`]) it is, and the
/// bodies whose box it is in.
#[must_use]
pub fn pick(request: &PickPart) -> Picked {
    let built = whole(&request.part);
    let near = |a: [f64; 3]| (a.iter().zip(request.at)).all(|(a, b)| (a - b).abs() <= PICK_MM);
    let named = (built.named.iter())
        .filter(|n| n.kind == request.what && n.at.is_some_and(near))
        .map(|n| (&n.name, &n.label));
    let inside = |b: &BodyReport| {
        (0..3).all(|k| b.min[k] - PICK_MM <= request.at[k] && request.at[k] <= b.max[k] + PICK_MM)
    };
    let bodies = (built.bodies.iter())
        .filter(|b| request.what == RefKind::Body && inside(b))
        .map(|b| (&b.name, &b.label));
    let found = named.chain(bodies).map(|(name, label)| Candidate {
        name: name.clone(),
        label: label.clone(),
    });
    Picked {
        found: found.collect(),
    }
}

/// The files the stand-in writes, and what it says of them.
#[must_use]
pub fn export(request: &ExportPart) -> (PartExported, Vec<u8>) {
    let built = whole(&request.part);
    match &request.format {
        PartFormat::Mesh { .. } => {
            let files = (built.meshes.iter()).map(|m| ExportedPart {
                body: Some(m.body.clone()),
                bytes: m.bytes,
                faces_by_surface: BTreeMap::new(),
            });
            let files = files.collect();
            (PartExported { files }, payload(&built))
        }
        PartFormat::Step { product } => {
            let bodies: Vec<String> = (built.bodies.iter().enumerate())
                .map(|(i, b)| format!("#{}=STAND_IN('{}',{});\n", i + 1, b.name, b.max[1]))
                .collect();
            let text = format!(
                "ISO-10303-21;\nHEADER;\nFILE_NAME('{product}','',(''),(''),'','','');\nENDSEC;\nDATA;\n{}ENDSEC;\nEND-ISO-10303-21;\n",
                bodies.concat()
            );
            let file = ExportedPart {
                body: None,
                bytes: text.len() as u64,
                faces_by_surface: BTreeMap::from([(
                    "plane".to_owned(),
                    6 * built.bodies.len() as u32,
                )]),
            };
            (PartExported { files: vec![file] }, text.into_bytes())
        }
    }
}

/// Whether a body is a plate: one with a fillet on it is none, any other is as
/// thick as its cube, between the two flat faces of its first feature.
///
/// # Errors
/// When the part has no such body.
pub fn plate(request: &CheckPlate) -> Result<PlateCheck, CadError> {
    let built = whole(&request.part);
    let body = built.bodies.iter().find(|b| b.name == request.body);
    let body = body.ok_or_else(|| no_such(&request.body))?;
    let part = &request.part.part;
    let rounded = parse(&path_of(&part.id), &part.document).is_ok_and(|doc| {
        (doc.features.iter()).any(|f| f.kind == FeatureKind::Fillet && !f.suppressed)
    });
    if rounded {
        return Ok(PlateCheck {
            plate: None,
            why: Some("a round face is not square to its flat faces".to_owned()),
        });
    }
    Ok(PlateCheck {
        plate: Some(Plate {
            thickness: body.max[2] - body.min[2],
            face: format!("{}/end", body.name),
            opposite: format!("{}/start", body.name),
        }),
        why: None,
    })
}

/// The outline of a flat face: the square of its body's cube, with a round hole
/// in the middle.
///
/// # Errors
/// When the part has no such face, or it is round.
pub fn outline(request: &OutlineFace) -> Result<FaceOutline, CadError> {
    let built = whole(&request.part);
    let face = (built.named.iter()).find(|n| n.kind == RefKind::Face && n.name == request.face);
    let face = face.ok_or_else(|| no_such(&request.face))?;
    if face.shape.as_deref() != Some("plane") {
        let what = format!("`{}` is not flat", request.face);
        return Err(CadError::new(CadErrorCode::BadRequest, what));
    }
    let body = built.bodies.iter().find(|b| b.name == face.body);
    let body = body.ok_or_else(|| no_such(&face.body))?;
    let ([x0, y0, _], [x1, y1, z]) = (body.min, body.max);
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let around = (0..4).map(|i| OutlineCurve::Line {
        from: corners[i],
        to: corners[(i + 1) % 4],
    });
    let hole = OutlineCurve::Circle {
        center: [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
        radius: (x1 - x0) / 4.0,
        ccw: false,
    };
    Ok(FaceOutline {
        frame: PartFrame {
            origin: [0.0, 0.0, z],
            x: [1.0, 0.0, 0.0],
            z: [0.0, 0.0, 1.0],
        },
        loops: vec![
            OutlineLoop {
                curves: around.collect(),
            },
            OutlineLoop { curves: vec![hole] },
        ],
    })
}

/// What the stand-in reads in a file: one cube, whose size is made up from how
/// long the file is.
#[must_use]
pub fn read_body(file: &BodyFile) -> BodyRead {
    let edge = ((1.0 + file.bytes as f64).cbrt() * 1e6).round() / 1e6;
    let (volume, area) = (edge * edge * edge, 6.0 * edge * edge);
    BodyRead {
        bodies: vec![BodyReport {
            name: "1".to_owned(),
            label: file.id.clone(),
            volume,
            area,
            center: [edge / 2.0; 3],
            min: [0.0; 3],
            max: [edge; 3],
        }],
        volume,
        area,
        min: [0.0; 3],
        max: [edge; 3],
        surfaces: BTreeMap::from([("plane".to_owned(), 6)]),
        notes: Vec::new(),
    }
}

/// A component as the stand-in builds it: every copy of every solid is a tube
/// about the x axis of its own place, however it was made, and has a tube's four
/// faces. Its size is made up from the numbers of the program.
#[must_use]
pub fn shape(component: &ComponentShape) -> ShapeBuilt {
    fn sum(v: &Value) -> f64 {
        match v {
            Value::Number(n) => n.as_f64().unwrap_or(0.0).abs(),
            Value::Array(all) => all.iter().map(sum).sum(),
            Value::Object(all) => all.values().map(sum).sum(),
            _ => 0.0,
        }
    }
    let mut out = ShapeBuilt {
        bodies: Vec::new(),
        named: Vec::new(),
        frames: Vec::new(),
    };
    for solid in &component.solids {
        let made = serde_json::to_value(&solid.program).map_or(0.0, |v| sum(&v));
        let edge = ((1.0 + made).cbrt() * 1e6).round() / 1e6;
        let front = match solid.name.as_str() {
            "" => String::new(),
            name => format!("{name}/"),
        };
        for (i, copy) in solid.copies.iter().enumerate() {
            let tail = match i {
                0 => String::new(),
                n => format!(".{}", n + 1),
            };
            let at = [copy[0][3], copy[1][3], copy[2][3]];
            let half = edge / 2.0;
            let body = match out.bodies.len() {
                0 => component.id.clone(),
                n => format!("{}.{}", component.id, n + 1),
            };
            out.bodies.push(BodyReport {
                label: body.clone(),
                name: body.clone(),
                volume: edge * edge * edge,
                area: 6.0 * edge * edge,
                center: [at[0] + half, at[1], at[2]],
                min: [at[0], at[1] - half, at[2] - half],
                max: [at[0] + edge, at[1] + half, at[2] + half],
            });
            let faces = [
                (
                    "fore",
                    "plane",
                    [0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [-1.0, 0.0, 0.0],
                ),
                (
                    "aft",
                    "plane",
                    [edge, 0.0],
                    [0.0, 1.0, 0.0],
                    [1.0, 0.0, 0.0],
                ),
                (
                    "outer",
                    "cylinder",
                    [0.0, half],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                ),
                (
                    "bore",
                    "cylinder",
                    [0.0, half / 2.0],
                    [1.0, 0.0, 0.0],
                    [0.0, -1.0, 0.0],
                ),
            ];
            for (name, shape, [along, up], x, z) in faces {
                let name = format!("{front}{name}{tail}");
                let origin = [at[0] + along, at[1] + up, at[2]];
                out.named.push(Named {
                    kind: RefKind::Face,
                    body: body.clone(),
                    label: name.clone(),
                    name: name.clone(),
                    exact: true,
                    shape: Some(shape.to_owned()),
                    size: Some(edge * edge),
                    at: Some(origin),
                    feature: None,
                });
                out.frames.push(FaceFrame {
                    face: name,
                    frame: PartFrame { origin, x, z },
                });
            }
        }
    }
    out.frames.sort_by(|a, b| a.face.cmp(&b.face));
    out
}
