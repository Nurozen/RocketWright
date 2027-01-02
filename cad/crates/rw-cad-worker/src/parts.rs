//! Answers the requests about a part: what it comes out as, what it measures,
//! what is at a point of it, and its files.

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use rw_cad::fonts;
use rw_cad::outside::{FromFile, Solids, of_file, of_part};
use rw_cad::placed::{Placed, Scene, Source, counted_twice};
use rw_cad::result::Meshed;
use rw_cad::sketch::Outside;
use rw_cad::{Built, Fault, Given, Status, build_with, result, typed};
use rw_part::document::{PartDoc, RefKind, Reference, parse, path_of};
use rw_part::worker::{
    Answer, ApplySketchTool, BodyFile, BodyMesh, BuildPart, BuildShape, CadError, CadErrorCode,
    Call, CheckPlate, CheckSolids, ComponentShape, ExportPart, ExportSolids, ExportedPart,
    FeatureReport, FeatureStatus, MESH_CHORD_MM, MadeWith, MeasurePart, OutlineFace, Output,
    PartBuilt, PartExported, PartFormat, PartSource, PartWarning, PickPart, Picked, ReadBody,
    SolidScene, SolidSource, SolidsChecked, SolidsExported, SolveSketch, Step, Target,
};

use crate::sketch::{self, Sketches};
use crate::step;

/// How many finished parts, and how many components, are held: an edit asks
/// about the part before and after it, and about it cut short at the feature a
/// reference is for; a check of the rocket about every part in it.
const HELD: usize = 12;

/// How many documents of one part are among them. Every rebuild of an edit is
/// another, and one build of a part holds ten megabytes and more.
const VERSIONS: usize = 4;

/// What was built last, so that a question about it does not build it again.
#[derive(Default)]
pub struct Parts {
    /// The newest last.
    held: VecDeque<Held>,
    components: VecDeque<(ComponentShape, Source)>,
    /// Parts that other parts are made with, by what each was built from.
    used: VecDeque<(BuildPart, Solids)>,
    /// What was read in files, by their digests.
    files: VecDeque<(String, Result<Rc<FromFile>, Fault>)>,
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

    /// The mesh of each body, no farther than `chord` mm from it unless it says
    /// so, and its file.
    fn meshes(&self, chord: f64) -> Result<Vec<(Meshed, Vec<u8>)>, CadError> {
        let bodies = self.built.bodies();
        let meshes = (bodies.into_iter().enumerate())
            .map(|(b, body)| {
                step::starts(Step::Mesh { body });
                let m = self.built.meshed(b, chord);
                let m = m.map_err(|e| self.unusable(e))?;
                let file = m.file.encode().map_err(|e| {
                    let what = format!("the mesh of `{}` does not fit its file: {e}", m.body);
                    CadError::new(CadErrorCode::TooLarge, what)
                })?;
                Ok((m, file))
            })
            .collect();
        step::starts(Step::Rest);
        meshes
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
                let doc = read(source)?;
                let given = self.given(&request.uses);
                let built = build_with(&doc, &source.values, given, &step::Of { part: &source.id });
                Held {
                    request: request.clone(),
                    doc,
                    built,
                }
            }
        };
        self.held.push_back(part);
        keep_newest(&mut self.held, HELD, |h| &h.request.part);
        let last = self.held.len() - 1;
        Ok(&self.held[last])
    }

    /// Reads the files that came with a request. One that cannot be read fails
    /// what names it.
    pub fn receive(&mut self, call: &Call, payload: &[u8]) -> Result<(), CadError> {
        let sent = call.split(payload)?;
        let fonts = call.fonts();
        let is_font = |digest: &str| fonts.iter().any(|f| f.digest == digest);
        let (fonts, sent): (Vec<_>, Vec<_>) =
            (sent.into_iter()).partition(|(f, _)| is_font(&f.digest));
        fonts::keep(fonts.iter().map(|(f, bytes)| (f.digest.as_str(), *bytes)));
        let most = HELD.max(sent.len());
        for (file, bytes) in sent {
            let known = self.files.iter().position(|(d, _)| *d == file.digest);
            let found = match known.and_then(|i| self.files.remove(i)) {
                Some(found) => found,
                None => (file.digest.clone(), of_file(bytes).map(Rc::new)),
            };
            self.files.push_back(found);
        }
        let old = self.files.len().saturating_sub(most);
        self.files.drain(..old);
        Ok(())
    }

    fn file(&self, digest: &str) -> Result<Rc<FromFile>, Fault> {
        let known = self.files.iter().find(|(d, _)| d == digest);
        let missing = || Err(Fault::input("its file was not sent"));
        known.map_or_else(missing, |(_, found)| found.clone())
    }

    pub fn body(&self, request: &ReadBody) -> Answer {
        let found = self.file(&request.file.digest).map_err(refused)?;
        Ok((Output::BodyRead(Box::new(found.read.clone())), Vec::new()))
    }

    /// The solids of everything a part is made with. The parts are built in the
    /// order they are sent, each with those before it, so none is built inside
    /// another and a ring of them cannot be.
    fn given<'r>(&mut self, uses: &'r MadeWith) -> Given<'r> {
        let mut given = Given::from(uses.components.as_slice());
        for b in &uses.bodies {
            let solids = self.file(&b.digest).map(|f| Rc::clone(&f.solids));
            let solids = solids.map_err(|e| {
                let what = format!("the body `{}` cannot be used: {}", b.id, e.message);
                Fault::input(what)
            });
            given.others.insert(b.id.clone(), solids);
        }
        given.fonts = named(&uses.fonts);
        let most = HELD.max(uses.parts.len());
        for (i, source) in uses.parts.iter().enumerate() {
            if given.others.contains_key(&source.id) {
                let what = format!("two things are called `{}`", source.id);
                given
                    .others
                    .insert(source.id.clone(), Err(Fault::input(what)));
                continue;
            }
            let request = BuildPart {
                key: String::new(),
                part: source.clone(),
                uses: MadeWith {
                    parts: uses.parts[..i].to_vec(),
                    components: uses.components.clone(),
                    bodies: uses.bodies.clone(),
                    fonts: uses.fonts.clone(),
                },
            };
            let known = self.used.iter().position(|(r, _)| *r == request);
            let found = match known.and_then(|i| self.used.remove(i)) {
                Some(found) => found,
                None => {
                    let solids =
                        read(source)
                            .map_err(|e| Fault::input(e.message))
                            .and_then(|doc| {
                                let with = given.clone();
                                let built = build_with(
                                    &doc,
                                    &source.values,
                                    with,
                                    &step::Of { part: &source.id },
                                );
                                of_part(&source.id, &built).map(Rc::new)
                            });
                    (request, solids)
                }
            };
            given.others.insert(source.id.clone(), found.1.clone());
            self.used.push_back(found);
        }
        keep_newest(&mut self.used, most, |(r, _)| &r.part);
        given
    }

    /// Builds a part. An error is a request that cannot be read, or a result
    /// that cannot be measured at all.
    pub fn build(&mut self, request: &BuildPart) -> Answer {
        let part = self.part(request)?;
        let (doc, built) = (&part.doc, &part.built);
        let mut files = Vec::new();
        let mut meshes = Vec::new();
        let mut rough = Vec::new();
        for (mesh, file) in part.meshes(MESH_CHORD_MM)? {
            rough.extend(mesh.short_of.map(|why| PartWarning {
                feature: mesh.body.split('.').next().map(str::to_owned),
                message: format!("a rough mesh of {why}"),
            }));
            meshes.push(BodyMesh {
                body: mesh.body,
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
            warnings: (built.warnings.iter().cloned())
                .chain(counted_twice(built))
                .map(|w| PartWarning {
                    feature: w.feature,
                    message: w.message,
                })
                .chain(rough)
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
        let answer = sketches.solve(request, |r| self.around(r));
        self.sketches = sketches;
        answer
    }

    /// The sketch that a drag holds is not touched: the changed one is another.
    pub fn change_sketch(&mut self, request: &ApplySketchTool) -> Answer {
        sketch::change(request, |r| self.around(r))
    }

    /// What a sketch takes from the part it is drawn on, when it does.
    fn around(&mut self, r: &SolveSketch) -> Result<Outside, CadError> {
        let fonts = named(&r.fonts);
        if !sketch::looks_out(r)? {
            return Ok(Outside {
                fonts,
                ..Outside::default()
            });
        }
        let Some(part) = &r.part else {
            let what = "the part the sketch takes edges from was not sent";
            return Err(CadError::new(CadErrorCode::BadRequest, what));
        };
        let seen = sketch::around(r, &self.part(part)?.built)?;
        Ok(Outside { fonts, ..seen })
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
                for (mesh, file) in part.meshes(*chord_mm)? {
                    if let Some(why) = mesh.short_of {
                        let what = format!("no mesh at {chord_mm} mm of {why}");
                        let hint = "give a larger `tolerance`, or export it as step";
                        return Err(CadError::new(CadErrorCode::TooLarge, what).with_hint(hint));
                    }
                    files.push(ExportedPart {
                        body: Some(mesh.body),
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

/// Drops the oldest of `all` until there are no more than `most`, and those
/// whose document is not one of the newest [`VERSIONS`] of its part. One document
/// at several values is one version: a rocket may have all of them in it.
fn keep_newest<T>(all: &mut VecDeque<T>, most: usize, of: impl Fn(&T) -> &PartSource) {
    all.drain(..all.len().saturating_sub(most));
    let mut seen: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut keep = vec![true; all.len()];
    for (part, keep) in all.iter().map(of).zip(&mut keep).rev() {
        let versions = seen.entry(&part.id).or_default();
        if !versions.contains(&part.document.as_str()) {
            versions.push(&part.document);
        }
        let nth = versions.iter().position(|d| *d == part.document);
        *keep = nth.is_some_and(|n| n < VERSIONS);
    }
    let mut keep = keep.into_iter();
    all.retain(|_| keep.next().unwrap_or(true));
}

/// The digests of files by what a document calls them.
fn named(files: &[BodyFile]) -> BTreeMap<String, String> {
    (files.iter())
        .map(|f| (f.id.clone(), f.digest.clone()))
        .collect()
}

fn read(source: &PartSource) -> Result<PartDoc, CadError> {
    parse(&path_of(&source.id), &source.document).map_err(|found| {
        let first = found.first().map(|d| d.message.clone());
        let what = format!(
            "the document of `{}` does not read: {}",
            source.id,
            first.unwrap_or_default()
        );
        CadError::new(CadErrorCode::BadRequest, what)
    })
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
        thread: built.threads.get(&o.id).cloned().map(Box::new),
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
