//! Answers the requests about a part: what it comes out as, what it measures,
//! what is at a point of it, and its files.

use std::collections::{BTreeMap, VecDeque};

use rw_cad::placed::{Placed, Scene, Source};
use rw_cad::{Built, Fault, Status, build_with, result, typed};
use rw_part::document::{PartDoc, RefKind, Reference, parse, path_of};
use rw_part::worker::{
    Answer, BodyMesh, BuildPart, BuildShape, CadError, CadErrorCode, CheckPlate, CheckSolids,
    ComponentShape, ExportPart, ExportSolids, ExportedPart, FeatureReport, FeatureStatus,
    MESH_CHORD_MM, MeasurePart, OutlineFace, Output, PartBuilt, PartExported, PartFormat,
    PartWarning, PickPart, Picked, SolidScene, SolidSource, SolidsChecked, SolidsExported,
    SolveSketch, Target,
};

use crate::clock;
use crate::sketch::{self, Sketches};

/// How many finished parts, and how many components, are held: an edit asks
/// about the part before and after it, and about it cut short at the feature a
/// reference is for; a check of the rocket about every part in it.
const HELD: usize = 12;

/// What was built last, so that a question about it does not build it again.
#[derive(Default)]
pub struct Parts {
    /// The newest last.
    held: VecDeque<Held>,
    components: VecDeque<(ComponentShape, Source)>,
    sketches: Sketches,
}

struct Held {
    request: BuildPart,
    doc: PartDoc,
    built: Built,
}

impl Held {
    /// What went wrong with the part as a whole. What is wrong with a feature
    /// is in the answer to a build.
    fn unusable(&self, e: Fault) -> CadError {
        let id = &self.request.part.id;
        let what = format!("`{id}` was built but cannot be used: {}", e.message);
        CadError::new(CadErrorCode::BadRequest, what)
    }

    /// The mesh file of each body, no farther than `chord` mm from it.
    fn meshes(&self, chord: f64) -> Result<Vec<(String, Vec<u8>)>, CadError> {
        let all = self.built.meshes(chord).map_err(|e| self.unusable(e))?;
        (all.into_iter())
            .map(|(body, mesh)| match mesh.encode() {
                Ok(file) => Ok((body, file)),
                Err(e) => {
                    let what = format!("the mesh of `{body}` does not fit its file: {e}");
                    Err(CadError::new(CadErrorCode::TooLarge, what))
                }
            })
            .collect()
    }
}

impl Parts {
    /// The part of `request`, built unless it is one of the last.
    fn part(&mut self, request: &BuildPart) -> Result<&Held, CadError> {
        let known = self.held.iter().position(|h| h.request == *request);
        let part = match known.and_then(|i| self.held.remove(i)) {
            Some(h) => h,
            None => {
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
                let made_with = &request.uses.components;
                let built = build_with(&doc, &source.values, made_with, &clock::cpu_ms);
                Held {
                    request: request.clone(),
                    doc,
                    built,
                }
            }
        };
        if self.held.len() == HELD {
            self.held.pop_front();
        }
        self.held.push_back(part);
        let last = self.held.len() - 1;
        Ok(&self.held[last])
    }

    /// Builds a part. An error is a request that cannot be read, or a result
    /// that cannot be measured at all.
    pub fn build(&mut self, request: &BuildPart) -> Answer {
        let part = self.part(request)?;
        let (doc, built) = (&part.doc, &part.built);
        let mut files = Vec::new();
        let mut meshes = Vec::new();
        for (body, file) in part.meshes(MESH_CHORD_MM)? {
            meshes.push(BodyMesh {
                body,
                key: blake3::hash(&file).to_hex().to_string(),
                bytes: file.len() as u64,
            });
            files.extend(file);
        }
        let unusable = |e| part.unusable(e);
        let answer = PartBuilt {
            summary: built.summary().map_err(unusable)?,
            features: built.outcomes.iter().map(|o| report(o, built)).collect(),
            records: new_records(doc, built),
            meshes,
            warnings: (built.warnings.iter())
                .map(|w| PartWarning {
                    feature: w.feature.clone(),
                    message: w.message.clone(),
                })
                .collect(),
            bodies: built.bodies_sent().map_err(unusable)?,
            named: built.named().map_err(unusable)?,
        };
        Ok((Output::PartBuilt(Box::new(answer)), files))
    }

    pub fn measure(&mut self, request: &MeasurePart) -> Answer {
        let part = self.part(&request.part)?;
        let of = |t: &Target| Reference::new(t.kind, &t.name);
        let b = request.b.as_ref().map(of);
        let found = part.built.measure(&of(&request.a), b.as_ref());
        Ok((Output::Measured(found.map_err(refused)?), Vec::new()))
    }

    pub fn pick(&mut self, request: &PickPart) -> Answer {
        let part = self.part(&request.part)?;
        let found = part.built.pick(request.what, request.at).map_err(refused)?;
        Ok((Output::Picked(Picked { found }), Vec::new()))
    }

    pub fn plate(&mut self, request: &CheckPlate) -> Answer {
        let part = self.part(&request.part)?;
        let found = part.built.plate(&request.body).map_err(refused)?;
        Ok((Output::Plate(found), Vec::new()))
    }

    pub fn outline(&mut self, request: &OutlineFace) -> Answer {
        let part = self.part(&request.part)?;
        let face = Reference::new(RefKind::Face, &request.face);
        let found = part.built.outline(&face).map_err(refused)?;
        Ok((Output::Outline(found), Vec::new()))
    }

    pub fn sketch(&mut self, request: SolveSketch) -> Answer {
        let mut sketches = std::mem::take(&mut self.sketches);
        let answer = sketches.solve(request, |r| {
            if !sketch::looks_out(r)? {
                return Ok(None);
            }
            let Some(part) = &r.part else {
                let what = "the part the sketch takes edges from was not sent";
                return Err(CadError::new(CadErrorCode::BadRequest, what));
            };
            Ok(Some(sketch::around(r, &self.part(part)?.built)?))
        });
        self.sketches = sketches;
        answer
    }

    fn component(&mut self, shape: &ComponentShape) -> Source {
        let known = self.components.iter().position(|(s, _)| s == shape);
        let found = match known.and_then(|i| self.components.remove(i)) {
            Some(found) => found,
            None => (shape.clone(), Source::component(typed::lower(shape))),
        };
        if self.components.len() == HELD {
            self.components.pop_front();
        }
        let source = found.1.clone();
        self.components.push_back(found);
        source
    }

    fn scene(&mut self, asked: &SolidScene) -> Result<Scene, CadError> {
        let gone = |what: &str, i: u32| {
            let what = format!("a solid is of {what} {i}, which was not sent");
            CadError::new(CadErrorCode::BadRequest, what)
        };
        let mut placed = Vec::new();
        for s in &asked.solids {
            let source = match &s.of {
                SolidSource::Part { part, body } => {
                    let request = asked.parts.get(*part as usize);
                    let request = request.ok_or_else(|| gone("part", *part))?;
                    let built = &self.part(request)?.built;
                    Source::part(&request.part.id, built, body.as_deref()).map_err(refused)?
                }
                SolidSource::Shape { shape } => {
                    let found = asked.shapes.get(*shape as usize);
                    self.component(found.ok_or_else(|| gone("shape", *shape))?)
                }
            };
            placed.push(Placed::new(&s.id, &source, &s.pose).map_err(refused)?);
        }
        Scene::new(placed).map_err(refused)
    }

    pub fn check(&mut self, request: &CheckSolids) -> Answer {
        let scene = self.scene(&request.scene)?;
        let answers = request.asks.iter().map(|a| scene.answer(a));
        let answers = answers.collect::<Result<_, _>>().map_err(refused)?;
        Ok((Output::SolidsChecked(SolidsChecked { answers }), Vec::new()))
    }

    pub fn export_solids(&mut self, request: &ExportSolids) -> Answer {
        let scene = self.scene(&request.scene)?;
        let (text, bodies) = scene.step(&request.product).map_err(refused)?;
        let said = SolidsExported {
            bytes: text.len() as u64,
            bodies,
            faces_by_surface: result::step_faces(&text),
        };
        Ok((Output::SolidsExported(said), text.into_bytes()))
    }

    pub fn export(&mut self, request: &ExportPart) -> Answer {
        let part = self.part(&request.part)?;
        if part.built.bodies().is_empty() {
            let what = format!("`{}` has no body to write", request.part.part.id);
            return Err(CadError::new(CadErrorCode::BadRequest, what));
        }
        let mut files = Vec::new();
        let mut bytes = Vec::new();
        match &request.format {
            PartFormat::Step { product } => {
                let text = part.built.step(product).map_err(|e| part.unusable(e))?;
                files.push(ExportedPart {
                    body: None,
                    bytes: text.len() as u64,
                    faces_by_surface: result::step_faces(&text),
                });
                bytes = text.into_bytes();
            }
            PartFormat::Mesh { chord_mm } => {
                for (body, file) in part.meshes(*chord_mm)? {
                    files.push(ExportedPart {
                        body: Some(body),
                        bytes: file.len() as u64,
                        faces_by_surface: BTreeMap::new(),
                    });
                    bytes.extend(file);
                }
            }
        }
        Ok((Output::PartExported(PartExported { files }), bytes))
    }
}

pub fn shape(request: &BuildShape) -> Answer {
    let built = typed::shape(&request.shape).map_err(refused)?;
    Ok((Output::ShapeBuilt(Box::new(built)), Vec::new()))
}

/// A question the part has no answer to.
fn refused(e: Fault) -> CadError {
    CadError::new(CadErrorCode::BadRequest, e.message)
}

fn report(o: &rw_cad::Outcome, built: &Built) -> FeatureReport {
    let (status, fault) = match &o.status {
        Status::Ok => (FeatureStatus::Ok, None),
        Status::Suppressed => (FeatureStatus::Suppressed, None),
        Status::Failed(e) => (FeatureStatus::Failed, Some(e)),
    };
    FeatureReport {
        id: o.id.clone(),
        status,
        code: fault.map(|e| e.code.name().to_owned()),
        message: fault.map(|e| e.message.clone()),
        hint: fault.and_then(|e| e.hint.clone()),
        lost: fault.map_or_else(Vec::new, |e| e.lost.clone()),
        ms: o.ms.max(0.0).round() as u32,
        sketch: (built.sketches.iter())
            .find(|s| s.id == o.id)
            .map(|s| Box::new(s.wire())),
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
