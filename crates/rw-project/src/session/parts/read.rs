//! Reading custom parts: what there is, one of them, what is on it, and what
//! it measures. Where the CAD worker's last answer is at hand nothing is
//! asked; a list and a document never need one.

use std::collections::BTreeMap;

use rw_api::{
    ApiError, ApiErrorCode, PartAxes, PartBody, PartBodyFile, PartBuildState, PartCandidate,
    PartEntry, PartFeature, PartFeatureStatus, PartFeatureValue, PartFrameOut, PartGetIn,
    PartGetOut, PartListOut, PartLostReference, PartMeasureIn, PartMeasureOut, PartMesh, PartName,
    PartNameKind, PartNamesIn, PartNamesOut, PartNumbers, PartParam, PartRound, PartThread,
    PartUpgrade, PartUpgradeResult,
};
use rw_model::parts::{PartUse, build_key, rounded};
use rw_model::{PartFrame, PartRow, PlacedPart};
use rw_part::document::{
    self, Feature, FeatureKind, FieldType, FieldValue, PartDoc, Preset, QuantityKind, RefKind,
    Value as Number, appearance_to_json, feature_to_json, id_of,
};
use rw_part::worker::{
    BodyReport, Call, FeatureReport, FeatureStatus, LostReference, MeasurePart, Named, Output,
    PartBuilt, PartSummary, Round, Target, ThreadReport,
};
use rw_part::{looks, plane};
use serde_json::{Map, Value};

use super::ask::Looked;
use super::axes;
use super::find::{Stop, Use, Wrong, feature, of_the_shape};
use super::settle::source;
use super::upgrade::{self, Look};
use super::{PartState, Session, bad_answer, err, placed, used_parts, with_hint};

/// Names on a page when the caller does not say.
const PAGE: u32 = 100;
/// Significant digits of a volume or an area in an answer.
pub(super) const DIGITS: usize = 9;

/// A place in mm, to a thousandth of a micrometre.
pub(super) fn mm(v: [f64; 3]) -> [f64; 3] {
    v.map(|x| (x * 1e6).round() / 1e6 + 0.0)
}

pub(super) fn numbers(s: &PartSummary) -> PartNumbers {
    PartNumbers {
        bodies: s.bodies,
        volume_mm3: rounded(s.volume, DIGITS),
        area_mm2: rounded(s.area, DIGITS),
        center_mm: mm(s.center),
        min_mm: mm(s.min),
        max_mm: mm(s.max),
    }
}

/// The same from the part lock, which has metres.
pub(super) fn numbers_of_row(r: &PartRow) -> PartNumbers {
    let metres = |v: [f64; 3]| mm(v.map(|x| x * 1000.0));
    PartNumbers {
        bodies: r.bodies,
        volume_mm3: rounded(r.volume * 1e9, DIGITS),
        area_mm2: rounded(r.area * 1e6, DIGITS),
        center_mm: metres(r.center),
        min_mm: metres(r.min),
        max_mm: metres(r.max),
    }
}

pub(super) fn body(b: &BodyReport) -> PartBody {
    PartBody {
        name: b.name.clone(),
        label: b.label.clone(),
        volume_mm3: rounded(b.volume, DIGITS),
        area_mm2: rounded(b.area, DIGITS),
        center_mm: mm(b.center),
        min_mm: mm(b.min),
        max_mm: mm(b.max),
    }
}

pub(super) fn status(s: FeatureStatus) -> PartFeatureStatus {
    match s {
        FeatureStatus::Ok => PartFeatureStatus::Ok,
        FeatureStatus::Suppressed => PartFeatureStatus::Suppressed,
        FeatureStatus::Failed => PartFeatureStatus::Failed,
    }
}

pub(super) fn lost(l: &LostReference) -> PartLostReference {
    PartLostReference {
        kind: l.kind.key().to_owned(),
        name: l.name.clone(),
        label: l.label.clone(),
        candidates: (l.candidates.iter())
            .map(|c| PartCandidate {
                name: c.name.clone(),
                label: c.label.clone(),
            })
            .collect(),
    }
}

/// `feature`: whose it is, where the answer does not say.
pub(super) fn thread(t: &ThreadReport, feature: Option<String>) -> PartThread {
    PartThread {
        feature,
        size: t.size.clone(),
        diameter_mm: t.diameter,
        pitch_mm: t.pitch,
        length_mm: t.length,
        internal: t.internal,
        left_handed: t.left_handed,
        modelled: t.modelled,
    }
}

/// What a failed feature says of itself; the first lost reference stands in
/// where the worker gave no hint.
pub(super) fn hint(r: &FeatureReport) -> Option<String> {
    r.hint.clone().or_else(|| {
        let l = r.lost.first()?;
        Some(match l.candidates.first() {
            Some(c) => format!(
                "point it at something that is there, such as {{\"{}\": \"{}\"}} ({})",
                l.kind.key(),
                c.name,
                c.label
            ),
            None => "point it at something that is there; part_names lists what is".to_owned(),
        })
    })
}

fn frame(f: &PartFrame, to_mm: f64) -> PartFrameOut {
    PartFrameOut {
        origin_mm: mm(f.origin.map(|x| x * to_mm)),
        x: f.x,
        z: f.z,
    }
}

impl Session {
    /// The mesh file `key` names, of a custom part or a component. The app server
    /// asks for one that is not on the disk ([`crate::cad::MESH_CACHE`]).
    pub fn part_mesh(&self, key: &str) -> Option<Vec<u8>> {
        self.parts.cache.meshes.read(key)
    }

    pub(crate) fn part_list(&self) -> PartListOut {
        let states = self.part_states();
        let mut parts: Vec<PartEntry> = (self.store.parts())
            .map(|(id, doc)| {
                let (state, state_message) = self.stands(id, states.get(id));
                PartEntry {
                    id: id.to_owned(),
                    name: doc.name.clone(),
                    revision: self.part_revision(id),
                    state,
                    state_message,
                    features: doc.features.len() as u32,
                    numbers: self.row(id).map(numbers_of_row),
                    used_by: (self.store.parts())
                        .filter(|(other, _)| used_parts(self.store.lock(), other).any(|u| u == id))
                        .map(|(other, _)| other.to_owned())
                        .collect(),
                    placed_by: self.placed_by(id),
                    upgrade: self.upgrade(id),
                }
            })
            .collect();
        for id in self.external.keys().filter_map(|p| id_of(p)) {
            parts.retain(|p| p.id != id);
            let (state, state_message) = self.standing(id, None, None);
            parts.push(PartEntry {
                id: id.to_owned(),
                name: self
                    .store
                    .part(id)
                    .map_or_else(|| id.to_owned(), |d| d.name.clone()),
                revision: None,
                state,
                state_message,
                features: 0,
                numbers: None,
                used_by: Vec::new(),
                placed_by: self.placed_by(id),
                upgrade: None,
            });
        }
        parts.sort_by(|a, b| a.id.cmp(&b.id));
        let bodies = (self.store.bodies())
            .map(|(b, _)| PartBodyFile {
                id: b.id.clone(),
                path: rw_part::bodies::path_of(&b.id),
                bytes: b.bytes,
                used_by: self.body_used_by(&b.id),
            })
            .collect();
        PartListOut { parts, bodies }
    }

    /// The part's numbers as the lock has them.
    pub(super) fn row_numbers(&self, id: &str) -> Option<PartNumbers> {
        self.row(id).map(numbers_of_row)
    }

    fn row(&self, id: &str) -> Option<&PartRow> {
        self.model.parts.get(id)?.row.as_ref()
    }

    /// How its rows that another kernel made compare, at its own values and at
    /// those it is placed with.
    fn upgrade(&self, id: &str) -> Option<PartUpgrade> {
        let pin = self.cad.kernel_pin();
        let cache = &self.parts.cache;
        // What the tests' stand-in made up agrees with nothing.
        let compared =
            |key: &str| cache.is_confirmed(key) && !cache.get(key).is_some_and(|b| b.is_made_up());
        let look = |r: &PartRow| match self.parts.differs.get(&r.key) {
            Some(d) => Look::Rebuilt(d),
            None if compared(&build_key(&r.key, pin)) => Look::Agrees,
            None => Look::NotYet,
        };
        let own = self.row(id).map(|r| (None, r));
        let placed = placed(&self.model).filter(|(_, p)| p.document == id);
        let placed = placed.filter_map(|(c, p)| Some((Some(c), self.placed_row(p)?)));
        let rows = own.into_iter().chain(placed);
        upgrade::report(pin, rows.map(|(at, r)| (at, r, look(r))))
    }

    /// The row of a part as a component places it.
    fn placed_row(&self, p: &PlacedPart) -> Option<&PartRow> {
        let part = self.store.lock().parts.get(&p.document)?;
        part.row(p.key.as_deref()?)
    }

    /// Whether this kernel gave up on a part whose numbers another one made.
    pub(super) fn cannot_build(&self, id: &str) -> bool {
        (self.upgrade(id)).is_some_and(|u| u.result == PartUpgradeResult::CannotBuild)
    }

    /// The components that place the part `id`.
    pub(super) fn placed_by(&self, id: &str) -> Vec<String> {
        placed(&self.model)
            .filter(|(_, p)| p.document == id)
            .map(|(c, _)| c.to_owned())
            .collect()
    }

    /// [`Session::standing`] of a part and of every component that places it:
    /// the first of those that is not as it should be, when the part itself is.
    fn stands(&self, id: &str, state: Option<&PartState>) -> (PartBuildState, Option<String>) {
        let held = self.row(id).map(|r| r.pin.as_str());
        let own = self.standing(id, state, held);
        if own.0 != PartBuildState::Current {
            return own;
        }
        let all = self.placed_states();
        let placed = all.iter().filter(|(_, (p, _))| p.document == id);
        for (component, (p, state)) in placed {
            // One without a key has an error in the rocket's own check.
            if p.key.is_none() || *state == PartState::Current {
                continue;
            }
            let held = self.placed_row(p).map(|r| r.pin.as_str());
            let (state, why) = self.standing(id, Some(state), held);
            let at = format!("as `{component}` places it");
            return (
                state,
                Some(why.map_or(at.clone(), |w| format!("{at}: {w}"))),
            );
        }
        own
    }

    /// Where a part stands, and why when that needs saying.
    /// `held`: the kernel its numbers are from.
    fn standing(
        &self,
        id: &str,
        state: Option<&PartState>,
        held: Option<&str>,
    ) -> (PartBuildState, Option<String>) {
        if let Some(ds) = self.external.get(&document::path_of(id)) {
            let first = ds.first().map(|d| match d.line {
                Some(l) => format!("line {l}: {}", d.message),
                None => d.message.clone(),
            });
            return (PartBuildState::Unreadable, first);
        }
        match state {
            None | Some(PartState::Pending) => (PartBuildState::Pending, None),
            Some(PartState::Current) => (PartBuildState::Current, None),
            Some(PartState::Building) => (PartBuildState::Building, None),
            Some(PartState::Failed(why)) => (PartBuildState::Failed, Some(why.clone())),
            Some(PartState::Cyclic) => (
                PartBuildState::Cyclic,
                Some("it is made from itself".to_owned()),
            ),
            Some(PartState::Differs(r)) => (
                PartBuildState::Differs,
                Some(upgrade::message(held, self.cad.kernel_pin(), r)),
            ),
        }
    }

    /// [`Session::part_get`], with the meshes made again if they are asked for
    /// and gone. A part that waits for its build is not built by a read.
    pub(crate) fn part_shown(&mut self, i: &PartGetIn) -> Result<PartGetOut, ApiError> {
        if i.meshes && self.row(&i.part).is_some() {
            let doc = self.document(&i.part)?.clone();
            let built = self.part_built(&i.part);
            self.want_meshes(&i.part, &doc, built.as_deref())?;
        }
        self.part_get(i)
    }

    pub(crate) fn part_get(&self, i: &PartGetIn) -> Result<PartGetOut, ApiError> {
        let id = i.part.as_str();
        let doc = self.document(id)?;
        let states = self.part_states();
        let (state, state_message) = self.stands(id, states.get(id));
        let built = self.part_built(id);
        let source = source(&self.store, &self.rocket(), &PartUse::plain(id));
        let values = source.map(|s| s.source.values).unwrap_or_default();
        let only = (i.feature.as_deref())
            .map(|f| feature(doc, f).map_err(refused))
            .transpose()?;
        let features = (doc.features.iter().enumerate())
            .filter(|(k, _)| only.is_none_or(|o| o == *k))
            .map(|(k, f)| {
                let report = (built.iter().flat_map(|b| &b.features)).find(|r| r.id == f.id);
                let at = format!("/features/{k}");
                let mut fields = match feature_to_json(f) {
                    Value::Object(m) if !i.outline => m,
                    _ => Map::new(),
                };
                fields.remove("kind");
                let resolved = (doc.values().into_iter())
                    .filter(|(_, _, v)| !i.outline && v.expr().is_some())
                    .filter_map(|(p, _, _)| {
                        let v = *values.get(&p)?;
                        let p = p.strip_prefix(&at)?;
                        p.starts_with('/').then(|| (p.to_owned(), v))
                    })
                    .collect();
                PartFeature {
                    id: f.id.clone(),
                    name: f.name.clone(),
                    kind: f.kind.name().to_owned(),
                    status: report.map_or(
                        match f.suppressed {
                            true => PartFeatureStatus::Suppressed,
                            false => PartFeatureStatus::Unknown,
                        },
                        |r| status(r.status),
                    ),
                    message: report.and_then(|r| r.message.clone()),
                    hint: report.and_then(hint),
                    lost: report.map_or_else(Vec::new, |r| r.lost.iter().map(lost).collect()),
                    fields,
                    resolved,
                    values: match i.outline {
                        true => sizes(f, &at, &values),
                        false => Vec::new(),
                    },
                    thread: (report.and_then(|r| r.thread.as_deref())).map(|t| thread(t, None)),
                    frame: (!i.outline && f.sketch.is_some())
                        .then(|| match report.and_then(|r| r.sketch.as_ref()) {
                            Some(s) => Some(s.frame.clone()),
                            None => plane::of_sketch(doc, k, &values),
                        })
                        .flatten()
                        .map(|f| axes::told(&f)),
                }
            })
            .collect();
        let row = self.row(id);
        let frames = match (&built, row) {
            (Some(b), _) => (b.summary.frames.iter())
                .map(|(k, f)| (k.clone(), frame(f, 1.0)))
                .collect(),
            (None, Some(r)) => (r.frames.iter())
                .map(|(k, f)| (k.clone(), frame(f, 1000.0)))
                .collect(),
            (None, None) => BTreeMap::new(),
        };
        Ok(PartGetOut {
            part: id.to_owned(),
            name: doc.name.clone(),
            description: doc.description.clone(),
            revision: self.part_revision(id).unwrap_or_default(),
            state,
            state_message,
            params: (doc.params.iter())
                .map(|(name, p)| PartParam {
                    name: name.clone(),
                    value: written(p.kind, &p.value),
                    kind: p.kind.name().to_owned(),
                    description: p.description.clone(),
                    resolved: values.get(&format!("/params/{name}/value")).copied(),
                })
                .collect(),
            features,
            appearances: match i.outline {
                true => Vec::new(),
                false => doc.appearances.iter().map(appearance_to_json).collect(),
            },
            numbers: row.map(numbers_of_row),
            bodies: (built.iter().flat_map(|b| &b.bodies)).map(body).collect(),
            frames,
            meshes: built.as_deref().map_or_else(Vec::new, |b| self.meshes(b)),
            rebuilt: match states.get(id) {
                Some(PartState::Differs(r)) => r.row.as_ref().map(numbers_of_row),
                _ => None,
            },
            upgrade: self.upgrade(id),
            warnings: (built.iter().flat_map(|b| &b.warnings))
                .map(|w| w.message.clone())
                .collect(),
            diagnostics: {
                let mut all = doc.check_with(&values);
                if let Some(b) = &built {
                    let landed = looks::land(doc, &b.bodies, &b.named);
                    all.extend(looks::problems(doc, &landed));
                }
                all
            },
        })
    }

    /// The meshes of a build that are still on disk.
    pub(super) fn meshes(&self, built: &PartBuilt) -> Vec<PartMesh> {
        (built.meshes.iter())
            .filter(|m| self.parts.cache.meshes.has(&m.key))
            .map(|m| PartMesh {
                body: m.body.clone(),
                key: m.key.clone(),
                bytes: m.bytes,
            })
            .collect()
    }

    pub(crate) fn part_names(&mut self, i: &PartNamesIn) -> Result<PartNamesOut, ApiError> {
        let looked = self.look_now(&i.part)?;
        let built = answered(looked)?.1;
        let doc = self.document(&i.part)?;
        let made_by = (i.feature.as_deref())
            .map(|f| feature(doc, f).map(|k| doc.features[k].id.clone()))
            .transpose()
            .map_err(refused)?;
        if let Some(b) = &i.body
            && !built.bodies.iter().any(|r| r.name == *b || r.label == *b)
        {
            let all: Vec<String> = built
                .bodies
                .iter()
                .map(|b| format!("`{}`", b.name))
                .collect();
            return Err(with_hint(
                err(
                    ApiErrorCode::NotFound,
                    format!("the part has no body `{b}`"),
                ),
                format!("its bodies are {}", all.join(", ")),
            ));
        }
        let text = i.text.as_ref().map(|t| t.to_lowercase());
        let on = |body: Option<&String>| {
            let Some(b) = &i.body else { return true };
            body.is_some_and(|n| {
                n == b || (built.bodies.iter()).any(|r| r.name == *n && r.label == *b)
            })
        };
        let names: Vec<PartName> = (everything(doc, &built).into_iter())
            .filter(|n| i.kind.is_none_or(|k| k == n.kind))
            .filter(|n| made_by.is_none() || n.feature == made_by)
            .filter(|n| on(n.body.as_ref()))
            .filter(|n| (text.as_ref()).is_none_or(|t| n.label.to_lowercase().contains(t)))
            .collect();
        let total = names.len() as u32;
        let from = i.offset.unwrap_or(0).min(total);
        let limit = i.limit.unwrap_or(PAGE).clamp(1, 1000);
        let to = from.saturating_add(limit).min(total);
        Ok(PartNamesOut {
            part: i.part.clone(),
            revision: self.part_revision(&i.part).unwrap_or_default(),
            total,
            next_offset: (to < total).then_some(to),
            names: (names.into_iter())
                .skip(from as usize)
                .take((to - from) as usize)
                .collect(),
        })
    }

    pub(crate) fn part_measure(&mut self, i: &PartMeasureIn) -> Result<PartMeasureOut, ApiError> {
        if i.b.is_some() && i.a.is_none() {
            return Err(with_hint(
                err(ApiErrorCode::InvalidInput, "`b` is measured from `a`"),
                "give `a` as well",
            ));
        }
        if i.density_kg_m3.is_some_and(|d| !(d > 0.0 && d.is_finite())) {
            return Err(with_hint(
                err(ApiErrorCode::InvalidInput, "a density is above 0 kg/m^3"),
                "PLA is about 1240, plywood 630, aluminium 2700; library_search lists materials",
            ));
        }
        let (request, built) = answered(self.look_now(&i.part)?)?;
        let doc = self.document(&i.part)?.clone();
        let mut target = |v: &Option<Value>| -> Result<Option<(Target, PartCandidate)>, ApiError> {
            let Some(v) = v else { return Ok(None) };
            let (kind, name, label) = (self.target(&i.part, &doc, v)).map_err(|s| match s {
                Stop::Wrong(w) => refused(w),
                Stop::Error(e) => e,
            })?;
            let shown = PartCandidate {
                name: name.clone(),
                label,
            };
            Ok(Some((Target { kind, name }, shown)))
        };
        let (a, b) = (target(&i.a)?, target(&i.b)?);
        let mut out = PartMeasureOut {
            part: i.part.clone(),
            revision: self.part_revision(&i.part).unwrap_or_default(),
            a: a.as_ref().map(|a| a.1.clone()),
            b: b.as_ref().map(|b| b.1.clone()),
            distance_mm: None,
            angle_deg: None,
            radius_mm: None,
            length_mm: None,
            area_mm2: None,
            round: None,
            other_round: None,
            axes: None,
            numbers: None,
            mass_kg: None,
        };
        out.numbers = match &a {
            None => Some(numbers(&built.summary)),
            Some((t, _)) if t.kind == RefKind::Body && b.is_none() => {
                let found = built.bodies.iter().find(|r| r.name == t.name);
                found.map(|r| PartNumbers {
                    bodies: 1,
                    volume_mm3: rounded(r.volume, DIGITS),
                    area_mm2: rounded(r.area, DIGITS),
                    center_mm: mm(r.center),
                    min_mm: mm(r.min),
                    max_mm: mm(r.max),
                })
            }
            Some(_) => None,
        };
        out.mass_kg = (i.density_kg_m3.zip(out.numbers.as_ref()))
            .map(|(d, n)| rounded(d * n.volume_mm3 * 1e-9, DIGITS));
        let Some((a, _)) = a else { return Ok(out) };
        if a.kind == RefKind::Body && b.is_none() {
            return Ok(out);
        }
        let call = Call::MeasurePart(Box::new(MeasurePart {
            part: request,
            a,
            b: b.map(|b| b.0),
        }));
        let answer = self.ask(call)?;
        let Output::Measured(m) = &answer.output else {
            return Err(bad_answer(
                "the worker answered a measurement with something else",
            ));
        };
        let round = |x: Option<f64>| x.map(|x| rounded(x, DIGITS));
        out.distance_mm = round(m.distance);
        out.angle_deg = round(m.angle);
        out.radius_mm = round(m.radius);
        out.length_mm = round(m.length);
        out.area_mm2 = round(m.area);
        let axis = |r: Option<Round>| {
            r.map(|r| PartRound {
                at_mm: mm(r.at),
                along: r.along.map(|x| (x * 1e9).round() / 1e9 + 0.0),
                diameter_mm: round(r.diameter),
            })
        };
        (out.round, out.other_round) = (axis(m.round), axis(m.other_round));
        out.axes = m.axes.map(|x| PartAxes {
            distance_mm: rounded(x.distance, DIGITS),
            parallel: x.parallel,
        });
        Ok(out)
    }

    /// What a measurement is taken of: `{"face": ...}` and the like, or a
    /// plane, an axis, a point or a frame of the part.
    fn target(
        &mut self,
        part: &str,
        doc: &PartDoc,
        v: &Value,
    ) -> Result<(RefKind, String, String), Stop> {
        let form = "write it as {\"face\": \"<name, label or [x, y, z]>\"}; the kinds are face, edge, vertex, body, plane, axis, point, frame";
        let mut entries = v.as_object().into_iter().flatten();
        let (Some((key, asked)), None) = (entries.next(), entries.next()) else {
            return Err(Wrong::new(format!("{v} does not say what to measure"), form).into());
        };
        let kind = RefKind::from_key(key).filter(|k| {
            of_the_shape(*k)
                || matches!(
                    k,
                    RefKind::Plane | RefKind::Axis | RefKind::Point | RefKind::Frame
                )
        });
        let Some(kind) = kind else {
            return Err(Wrong::new(format!("`{key}` cannot be measured"), form).into());
        };
        if of_the_shape(kind) {
            let found = self.find(part, doc, doc.features.len(), kind, asked, Use::Look)?;
            return Ok((kind, found.name, found.label));
        }
        let name = asked.as_str().unwrap_or_default();
        if kind.built_in().contains(&name) {
            return Ok((kind, name.to_owned(), name.to_owned()));
        }
        let f = &doc.features[feature(doc, name)?];
        Ok((kind, f.id.clone(), f.name.clone()))
    }
}

/// The sizes of the feature `f` at `at` that an edit can set by name
/// ([`rw_api::PartFeatureValue`]).
fn sizes(f: &Feature, at: &str, values: &BTreeMap<String, f64>) -> Vec<PartFeatureValue> {
    let one = |name: &str, place: String, kind, v: &Number| PartFeatureValue {
        name: name.to_owned(),
        value: written(kind, v),
        resolved: (values.get(&place).copied()).filter(|_| v.expr().is_some()),
    };
    let fields = f.kind.def().fields.iter().filter_map(|d| {
        let (FieldType::Quantity { quantity }, Some(FieldValue::Quantity(v))) =
            (d.ty, f.fields.get(d.name))
        else {
            return None;
        };
        let preset = matches!(d.default, Some(Preset::Quantity(p))
            if Number::parse(p, quantity).is_ok_and(|p| p == *v));
        (!preset).then(|| one(d.name, format!("{at}/{}", d.name), quantity, v))
    });
    let drawn = f
        .sketch
        .iter()
        .flat_map(|s| s.dimensions.iter().enumerate());
    let drawn = drawn.filter_map(|(n, d)| {
        let name = match d.name.as_str() {
            "" => &d.id,
            n => n,
        };
        let place = format!("{at}/dimensions/{n}/value");
        Some(one(name, place, d.quantity(), d.value.as_ref()?))
    });
    fields.chain(drawn).collect()
}

/// A value as `part_edit` takes it.
fn written(kind: QuantityKind, v: &Number) -> Value {
    match v.literal() {
        Some(x) if kind.unit().is_empty() => json_number(x),
        _ => v.to_string().into(),
    }
}

fn json_number(x: f64) -> Value {
    #[allow(clippy::cast_possible_truncation)]
    match x.fract() == 0.0 && x.abs() < 1e15 {
        true => Value::from(x as i64),
        false => Value::from(x),
    }
}

/// The answer of [`Session::look_now`], which has one or was an error.
fn answered(
    l: Looked,
) -> Result<(rw_part::worker::BuildPart, std::sync::Arc<PartBuilt>), ApiError> {
    match l.built {
        Some(b) => Ok((l.request, b)),
        None => Err(bad_answer("a part was looked at and is not there")),
    }
}

/// A read that names something the part does not have.
fn refused(w: Wrong) -> ApiError {
    let offered: Vec<String> = (w.candidates.iter())
        .map(|c| format!("`{}` ({})", c.name, c.label))
        .collect();
    let mut hint = w.hint.unwrap_or_default();
    if !offered.is_empty() {
        hint.push_str(&format!("; there are {}", offered.join(", ")));
    }
    with_hint(err(ApiErrorCode::NotFound, w.messages.join("; ")), hint)
}

/// Everything in a part that has a name.
fn everything(doc: &PartDoc, built: &PartBuilt) -> Vec<PartName> {
    let plain = |kind, name: &str, label: &str| PartName {
        kind,
        name: name.to_owned(),
        label: label.to_owned(),
        exact: true,
        body: None,
        feature: None,
        shape: None,
        area_mm2: None,
        length_mm: None,
        at_mm: None,
    };
    let bodies = built.bodies.iter().map(|b| PartName {
        at_mm: Some(mm(b.center)),
        ..plain(PartNameKind::Body, &b.name, &b.label)
    });
    let shape = built.named.iter().filter_map(|n: &Named| {
        let kind = match n.kind {
            RefKind::Face => PartNameKind::Face,
            RefKind::Edge => PartNameKind::Edge,
            RefKind::Vertex => PartNameKind::Vertex,
            _ => return None,
        };
        let size = n.size.map(|x| rounded(x, DIGITS));
        Some(PartName {
            exact: n.exact,
            body: Some(n.body.clone()),
            feature: n.feature.clone(),
            shape: n.shape.clone(),
            area_mm2: size.filter(|_| kind == PartNameKind::Face),
            length_mm: size.filter(|_| kind == PartNameKind::Edge),
            at_mm: n.at.map(mm),
            ..plain(kind, &n.name, &n.label)
        })
    });
    let drawn = doc.features.iter().filter_map(|f| {
        let kind = match f.kind {
            FeatureKind::Sketch => PartNameKind::Profile,
            FeatureKind::MateFrame => PartNameKind::Frame,
            _ => return None,
        };
        let at = built.summary.frames.get(&f.id).map(|x| mm(x.origin));
        Some(PartName {
            feature: Some(f.id.clone()),
            at_mm: at,
            ..plain(kind, &f.id, &f.name)
        })
    });
    bodies.chain(shape).chain(drawn).collect()
}
