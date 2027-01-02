//! From parts without rows to a lock that has them: what a build is asked for,
//! and what is made of its answer.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rw_model::expr::{ExprError, ExprErrorKind};
use rw_model::parts::{
    self, FaceUse, LockedFace, PartLock, PartUse, Rocket, USES_COMPONENT, rounded,
};
use rw_model::{PartFrame, PartRow, PartStatus};
use rw_part::document::{PartDoc, QuantityKind, format, path_of};
use rw_part::looks::land;
use rw_part::worker::{
    BodyFile, BuildPart, BuildShape, Call, ComponentShape, DeadlineClass, MadeWith, Output,
    PartBuilt, PartSource, STAY, ShapeBuilt,
};
use rw_solid::tree::compose;

use super::shapes::{self, Taken};
use super::{refreshed, unavailable, used_bodies, used_parts};
use crate::cad::cache::PartCache;
use crate::cad::{CadError, CadErrorCode, CadRole, CadService};
use crate::store::TomlStore;

/// Significant digits of a volume, an area and an inertia in the lock.
const DIGITS: usize = 10;
/// Decimals of a length in metres (a nanometre) and of an axis.
const DECIMALS: usize = 9;

/// A build that did not come to an answer.
#[derive(Debug)]
pub(super) struct Fault {
    /// The part being built; `None` when something else was asked.
    pub part: Option<String>,
    pub error: CadError,
}

/// Where results come from.
pub(super) struct Kernel<'a> {
    pub cache: &'a PartCache,
    pub pin: &'a str,
    /// Who to ask for one that is not in the cache.
    pub worker: Option<(&'a dyn CadService, CadRole)>,
}

impl Kernel<'_> {
    /// What is kept of the build `key`, if its meshes are too: they are part of
    /// the answer, and may have been swept.
    fn whole(&self, key: &str) -> Option<Arc<PartBuilt>> {
        let held = self.cache.get(key);
        held.filter(|b| self.cache.meshes.has_all(&b.meshes))
    }

    /// The answer to `request`; `None` when there is nobody to ask.
    pub(super) fn get(&self, request: BuildPart) -> Result<Option<Arc<PartBuilt>>, CadError> {
        let key = request.key.clone();
        let Some((cad, role)) = self.worker else {
            return Ok(self.cache.get(&key));
        };
        if let Some(b) = self.whole(&key) {
            return Ok(Some(b));
        }
        let _turn = self.cache.turn(role);
        if let Some(b) = self.whole(&key) {
            return Ok(Some(b));
        }
        let _making = self.cache.making(&key);
        let build = |request: BuildPart| {
            let call = Call::BuildPart(Box::new(request));
            let request = self.cache.request(role, call)?;
            let answer = cad.call(request.with_deadline(DeadlineClass::Call))?;
            match answer.output {
                Output::PartBuilt(b) => Ok((*b, answer.payload)),
                _ => Err(bad_reply("the worker answered a build with something else")),
            }
        };
        let answer = build(request).and_then(|(b, payload)| {
            self.cache.meshes.put(&b.meshes, &payload)?;
            Ok(Arc::new(b))
        });
        match answer {
            Ok(b) => {
                self.cache.put(&key, b.clone());
                Ok(Some(b))
            }
            Err(e) => {
                if !unavailable(&e) {
                    self.cache.note_error(&key, &e, e.to_string());
                }
                Err(e)
            }
        }
    }

    /// `call`, whose answer is kept for the next time ([`PartCache::told`]).
    /// `None` when there is nobody to ask. What the worker refuses is not asked
    /// again. Any other fault is noted for who does not ask, like the filler.
    pub(super) fn tell(
        &self,
        key: &str,
        call: impl FnOnce() -> Call,
    ) -> Result<Option<Arc<Output>>, CadError> {
        if let Some(o) = self.cache.told(key) {
            return Ok(Some(o));
        }
        if let Some(how) = self.cache.lasting_fault(key) {
            return Err(CadError::new(CadErrorCode::BadRequest, how));
        }
        let Some((cad, role)) = self.worker else {
            return Ok(None);
        };
        match cad.call(self.cache.request(role, call())?) {
            Ok(a) => {
                let output = Arc::new(a.output);
                self.cache.tell(key, output.clone());
                Ok(Some(output))
            }
            Err(e) => {
                if !unavailable(&e) {
                    self.cache.note_error(key, &e, e.message.clone());
                }
                Err(e)
            }
        }
    }
}

/// Names an answer of this kernel to `what`.
pub(super) fn asked(what: &impl serde::Serialize, pin: &str) -> String {
    // The types of the wire hold nothing JSON cannot.
    let text = serde_json::to_string(what).unwrap_or_default();
    parts::build_key(&blake3::hash(text.as_bytes()).to_hex(), pin)
}

fn bad_reply(message: impl Into<String>) -> CadError {
    CadError::new(CadErrorCode::BadReply, message)
}

/// What a settle brings rows for, by [`PartUse::id`] and, for the faces parts are
/// mounted on, [`FaceUse::id`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Wanted {
    /// These, as far as they are pending, and what they need.
    Only(BTreeSet<String>),
    /// All that is pending by then but these, unless another one needs them.
    /// More may be pending in the end than at the start: a build that adds
    /// records changes the key of every use of its document.
    AllBut(BTreeSet<String>),
    /// The kernel's own answer about this one, row or no row, and what it
    /// needs.
    Answer(String),
}

impl Wanted {
    pub(super) fn names(&self, id: &String) -> bool {
        match self {
            Wanted::Only(ids) => ids.contains(id),
            Wanted::AllBut(ids) => !ids.contains(id),
            Wanted::Answer(a) => a == id,
        }
    }
}

/// A build is gone through again when a later one changed its key, but not for
/// ever.
const ROUNDS: u32 = 2;

/// Gives everything `wanted` its row, each after what it needs. `rocket`
/// follows: a placed part has its length from its row, and may hold what
/// another part is made with. Returns the uses and faces nobody could be asked
/// for.
pub(super) fn settle(
    store: &mut TomlStore,
    rocket: &mut Rocket,
    wanted: &Wanted,
    kernel: &Kernel<'_>,
) -> Result<Vec<String>, Fault> {
    let mut left: Vec<String> = Vec::new();
    let mut rounds: BTreeMap<String, u32> = BTreeMap::new();
    loop {
        // First: where a tool is mounted is part of what is made with it. A row
        // that is filed below may change what cuts a component.
        measure_faces(store, rocket, wanted, kernel, &mut left)?;
        let Some(Next { id, used, key }) = next(store.lock(), rocket, wanted, &rounds, &left)
        else {
            break;
        };
        *rounds.entry(id.clone()).or_default() += 1;
        let needs = rocket.needs(store.lock(), &used);
        let request = (!left.iter().any(|l| needs.contains(l)))
            .then(|| request(store, rocket, &used, &key, kernel.pin))
            .flatten();
        let fault = |error| Fault {
            part: Some(id.clone()),
            error,
        };
        let built = match request {
            Some(r) => {
                let asked = r.key.clone();
                kernel.get(r).map_err(fault)?.map(|b| (asked, b))
            }
            None => None,
        };
        let Some((asked, built)) = built else {
            left.push(id);
            continue;
        };
        file(store, rocket, &used, &built, kernel).map_err(|e| {
            // An answer that cannot be used is no better the next time.
            kernel.cache.note_fault(&asked, e.to_string());
            fault(e)
        })?;
        rocket.refresh(store.lock());
    }
    Ok(left)
}

/// Has the faces that parts are mounted on measured, on the components as they
/// are now. One that is not there keeps its mount waiting ([`no_such_face`]).
fn measure_faces(
    store: &mut TomlStore,
    rocket: &mut Rocket,
    wanted: &Wanted,
    kernel: &Kernel<'_>,
    left: &mut Vec<String>,
) -> Result<(), Fault> {
    let mut seen: BTreeSet<FaceUse> = BTreeSet::new();
    // A mount that is worked out moves what is attached to its part.
    while let Some(u) = rocket.faces().into_iter().find(|u| {
        !seen.contains(u)
            && wanted.names(&u.id())
            && !left.contains(&u.id())
            && store.lock().face(&u.component, &u.face, &u.key).is_none()
    }) {
        seen.insert(u.clone());
        let Some(shape) = component_shape(store.lock(), rocket, &u.component) else {
            continue;
        };
        let frame = match measured(shape, kernel) {
            Ok(None) => {
                left.push(u.id());
                continue;
            }
            Ok(Some(built)) => (built.frames.iter())
                .find(|f| f.face == u.face)
                .map(|f| f.frame.clone()),
            Err(e) if kernel.worker.is_some() && e.code != CadErrorCode::BadRequest => {
                return Err(Fault {
                    part: None,
                    error: e,
                });
            }
            // It cannot be made: said by [`no_such_face`].
            Err(_) => None,
        };
        let Some(f) = frame else { continue };
        let mut lock = store.lock().clone();
        lock.put_face(LockedFace {
            component: u.component,
            face: u.face,
            key: u.key,
            pin: kernel.pin.to_owned(),
            frame: in_si(&f),
        });
        store.set_lock(lock);
        rocket.refresh(store.lock());
    }
    Ok(())
}

/// The component `id`, in the axes a row of `[[faces]]` is told in. `None` when
/// it has no solid.
pub(super) fn component_shape(
    lock: &PartLock,
    rocket: &Rocket,
    id: &str,
) -> Option<ComponentShape> {
    let axes = shapes::motion(&rocket.axes_of(id)?);
    let model = rocket.model(lock);
    let x = (model.components.iter().find(|c| c.id == id))?.x_fore;
    let along = [[1.0, 0.0, 0.0, x * 1000.0], STAY[1], STAY[2]];
    let to = shapes::settled(&compose(&shapes::back(&axes), &along));
    let model = shapes::from_station(model, x);
    shapes::shape(&model, id, &to, Taken::Cuts).ok()
}

fn measured(
    shape: ComponentShape,
    kernel: &Kernel<'_>,
) -> Result<Option<Arc<ShapeBuilt>>, CadError> {
    let ask = BuildShape { shape };
    let key = asked(&ask, kernel.pin);
    let answer = kernel.tell(&key, || Call::BuildShape(Box::new(ask)))?;
    answer.map_or(Ok(None), |o| match &*o {
        Output::ShapeBuilt(b) => Ok(Some(Arc::new((**b).clone()))),
        _ => Err(bad_reply(
            "the worker answered a component with something else",
        )),
    })
}

/// The name of the question [`measured`] asks about the component of `u`.
pub(super) fn face_question(
    lock: &PartLock,
    rocket: &Rocket,
    u: &FaceUse,
    pin: &str,
) -> Option<String> {
    let shape = component_shape(lock, rocket, &u.component)?;
    Some(asked(&BuildShape { shape }, pin))
}

/// Why the face `u` is not one a part can be mounted on, when that is known: a
/// mount that waits for ever has to say so. Only what is in the cache is looked
/// at.
pub(super) fn no_such_face(
    lock: &PartLock,
    rocket: &Rocket,
    u: &FaceUse,
    kernel: &Kernel<'_>,
) -> Option<String> {
    if lock.face(&u.component, &u.face, &u.key).is_some() {
        return None;
    }
    let Some(shape) = component_shape(lock, rocket, &u.component) else {
        let c = &u.component;
        return Some(format!("`{c}` has no solid, so it has no face to mount on"));
    };
    let unknown = |why: &str| format!("the faces of `{}` are not known: {why}", u.component);
    match measured(shape, kernel) {
        // The worker may have been lost over it, which has to be said too.
        Ok(None) => {
            let fault = (kernel.cache).fault(&face_question(lock, rocket, u, kernel.pin)?);
            fault.map(|why| unknown(&why))
        }
        Ok(Some(built)) => {
            let names: Vec<String> = (built.frames.iter())
                .map(|f| format!("`{}`", f.face))
                .collect();
            Some(format!(
                "`{}` has no face `{}` that a part can be mounted on; it has {}",
                u.component,
                u.face,
                names.join(", ")
            ))
        }
        Err(e) => Some(unknown(&e.message)),
    }
}

/// A frame of the worker as the lock has it.
pub(super) fn in_si(f: &PartFrame) -> PartFrame {
    PartFrame {
        origin: f.origin.map(|x| decimals(x / 1000.0, DECIMALS)),
        x: f.x.map(|x| decimals(x, DECIMALS)),
        z: f.z.map(|x| decimals(x, DECIMALS)),
    }
}

struct Next {
    id: String,
    used: PartUse,
    key: String,
}

/// The next one to build. A document as it is comes before its placed values,
/// so that they find its records.
fn next(
    lock: &PartLock,
    rocket: &Rocket,
    wanted: &Wanted,
    rounds: &BTreeMap<String, u32>,
    left: &[String],
) -> Option<Next> {
    let uses = rocket.uses(lock);
    let mut keys: BTreeMap<&String, String> = BTreeMap::new();
    for (id, u) in &uses {
        let part = rocket.part(lock, u).0;
        let asked = *wanted == Wanted::Answer(id.clone()) && !rounds.contains_key(id);
        if asked || part.status == PartStatus::Pending {
            keys.extend(part.key.map(|k| (id, k)));
        }
    }
    let mut open: Vec<String> = (keys.keys())
        .filter(|id| wanted.names(id))
        .map(|id| (*id).clone())
        .collect();
    let mut todo: BTreeSet<String> = BTreeSet::new();
    while let Some(id) = open.pop() {
        if keys.contains_key(&id) && !todo.contains(&id) {
            open.extend(rocket.needs(lock, &uses[&id]));
            todo.insert(id);
        }
    }
    todo.retain(|id| !left.contains(id) && rounds.get(id).is_none_or(|n| *n < ROUNDS));
    let order = parts::order(lock).ids;
    let plain = order.iter().filter(|id| todo.contains(*id));
    let placed = todo.iter().filter(|id| !order.contains(id));
    let mut all = plain.chain(placed).peekable();
    let first = all.peek().copied()?;
    let ready = |id: &&String| rocket.needs(lock, &uses[*id]).is_disjoint(&todo);
    let id = all.find(ready).unwrap_or(first);
    Some(Next {
        id: id.clone(),
        used: uses[id].clone(),
        key: keys.remove(id)?,
    })
}

/// What to send for `used` with the row key `key`. `None` when its document is
/// not at hand.
pub(super) fn request(
    store: &TomlStore,
    rocket: &Rocket,
    used: &PartUse,
    key: &str,
    pin: &str,
) -> Option<BuildPart> {
    let mut made_with = BTreeSet::new();
    let mut components = BTreeSet::new();
    let mut bodies = BTreeSet::new();
    let mut open = vec![used.document.clone()];
    while let Some(p) = open.pop() {
        bodies.extend(used_bodies(store.lock(), &p));
        let of = store.lock().parts.get(&p).into_iter().flat_map(|p| &p.uses);
        components.extend(of.filter_map(|u| u.strip_prefix(USES_COMPONENT)));
        for u in used_parts(store.lock(), &p) {
            if made_with.insert(u.to_owned()) {
                open.push(u.to_owned());
            }
        }
    }
    let docs = made_with.iter().chain([&used.document]);
    let docs = docs.filter_map(|p| store.part(p));
    // One that is not in the project fails the feature that names it, and so does
    // a component that has no solid. What the solids of the others are made from is
    // in `key` already ([`rw_model::parts`], the digest of a shape).
    let uses = MadeWith {
        parts: (parts::order(store.lock()).ids.iter())
            .filter(|u| made_with.contains(*u))
            .filter_map(|u| source(store, rocket, &PartUse::plain(u)))
            .map(|s| s.source)
            .collect(),
        components: match components.is_empty() {
            true => Vec::new(),
            false => shapes::in_rocket(&rocket.model(store.lock()), components),
        },
        bodies: (bodies.into_iter())
            .filter_map(|b| store.body(b).cloned())
            .collect(),
        fonts: font_files(store, docs),
    };
    Some(BuildPart {
        key: parts::build_key(key, pin),
        part: source(store, rocket, used)?.source,
        uses,
    })
}

/// The fonts of the project that the texts of `docs` name, each once.
pub(super) fn font_files<'d>(
    store: &TomlStore,
    docs: impl Iterator<Item = &'d PartDoc>,
) -> Vec<BodyFile> {
    let names: BTreeSet<&str> = docs.flat_map(PartDoc::fonts).collect();
    let fonts = names.into_iter().filter_map(|f| store.fonts().get(f));
    fonts.map(|f| f.file.clone()).collect()
}

/// A part to send, and which of its numbers could not be worked out.
pub(super) struct Source {
    pub source: PartSource,
    pub unresolved: Vec<(String, ExprError)>,
}

pub(super) fn source(store: &TomlStore, rocket: &Rocket, used: &PartUse) -> Option<Source> {
    let id = used.document.as_str();
    let doc = store.part(id)?;
    let header = store.lock().parts.get(id)?;
    let fields = doc.values();
    let texts: Vec<String> = fields.iter().map(|(_, _, v)| v.to_string()).collect();
    let numbers = rocket.values(
        header,
        &used.values,
        (fields.iter().zip(&texts)).map(|((_, q, _), t)| (t.as_str(), q.dimension())),
    );
    let mut values = BTreeMap::new();
    let mut unresolved = Vec::new();
    for ((at, quantity, _), si) in fields.iter().zip(numbers) {
        // The document's own value is not the one that is built.
        let given = (used.values.iter()).find(|(p, _)| *at == format!("/params/{p}/value"));
        let si = given.map_or(si, |(_, v)| Ok(v.value));
        let v = match si {
            Ok(x) => in_document_units(*quantity, x),
            Err(e) => {
                unresolved.push((at.clone(), e));
                continue;
            }
        };
        if v.is_finite() && (*quantity != QuantityKind::Count || v.fract() == 0.0) {
            values.insert(at.clone(), v);
        } else {
            let e = ExprError {
                kind: ExprErrorKind::Domain,
                message: format!("it comes to {v}, which is no {}", quantity.name()),
                hint: None,
            };
            unresolved.push((at.clone(), e));
        }
    }
    let source = PartSource {
        id: id.to_owned(),
        document: format(doc),
        values,
    };
    Some(Source { source, unresolved })
}

/// Millimetres and degrees. Rounded as a key is, so that one key is one
/// request, and 54.1 mm is not 54.10000000000001.
fn in_document_units(quantity: QuantityKind, si: f64) -> f64 {
    let v = match quantity {
        QuantityKind::Length => si * 1000.0,
        QuantityKind::Angle => si.to_degrees(),
        QuantityKind::Count | QuantityKind::Ratio => si,
    };
    rounded(v, parts::KEY_DIGITS)
}

/// Writes a result down: the records into the document, the numbers into the
/// lock under the key of the state that leaves.
fn file(
    store: &mut TomlStore,
    rocket: &Rocket,
    used: &PartUse,
    built: &PartBuilt,
    kernel: &Kernel<'_>,
) -> Result<(), CadError> {
    let id = used.document.as_str();
    // The document has one record of a feature, made at its own values. Placed
    // values may add one, and never change one: two uses would take turns.
    let has = |f: &str| {
        let mut features = store.part(id).into_iter().flat_map(|d| &d.features);
        features.any(|x| x.id == f && x.record.is_some())
    };
    let records: Vec<_> = (built.records.iter())
        .filter(|(f, _)| used.values.is_empty() || !has(f))
        .collect();
    let recorded = !records.is_empty();
    if recorded {
        let mut doc = (store.part(id).cloned())
            .ok_or_else(|| bad_reply(format!("{} is gone", path_of(id))))?;
        for (feature, record) in records {
            let f = doc.feature_mut(feature).ok_or_else(|| {
                bad_reply(format!(
                    "the worker recorded a feature `{feature}` that is not in the part"
                ))
            })?;
            f.record = Some(record.clone());
        }
        let (next, _) = store.preview_part(id, Some(&doc)).map_err(|ds| {
            let why = ds.first().map_or_else(String::new, |d| d.message.clone());
            bad_reply(format!(
                "the worker recorded what a document cannot hold: {why}"
            ))
        })?;
        *store = next;
        if let Some(lock) = refreshed(store, &|_| true) {
            store.set_lock(lock);
        }
    }
    let (part, inputs) = rocket.part(store.lock(), used);
    let key = part
        .key
        .ok_or_else(|| bad_reply(format!("`{id}` has no key")))?;
    if recorded {
        // The same state is asked for under this key from now on.
        let plain = PartBuilt {
            records: BTreeMap::new(),
            ..built.clone()
        };
        let left = parts::build_key(&key, kernel.pin);
        if kernel.cache.get(&left).is_none() {
            kernel.cache.put(&left, Arc::new(plain));
        }
    }
    let row = row(key, kernel.pin, inputs, built, store.part(id))
        .ok_or_else(|| bad_reply("the worker measured something that is not a number"))?;
    let mut lock = store.lock().clone();
    if let Some(p) = lock.parts.get_mut(id) {
        p.put_row(row);
    }
    store.set_lock(lock);
    Ok(())
}

/// The numbers of a build as the lock has them: SI, and rounded, so that the
/// last bits of an integral do not change a file people keep. `None` when one
/// is not finite.
pub(super) fn row(
    key: String,
    pin: &str,
    inputs: BTreeMap<String, String>,
    built: &PartBuilt,
    doc: Option<&PartDoc>,
) -> Option<PartRow> {
    let s = &built.summary;
    let length = |v: [f64; 3]| v.map(|x| decimals(x / 1000.0, DECIMALS));
    // The small terms of a tensor are only as good as its large ones.
    let largest = s.inertia.iter().fold(0.0_f64, |a, x| a.max(x.abs())) * 1e-15;
    let places = if largest > 0.0 {
        (DIGITS as i32 - 1 - largest.log10().floor() as i32).max(0) as usize
    } else {
        0
    };
    let row = PartRow {
        key,
        pin: pin.to_owned(),
        inputs,
        bodies: s.bodies,
        volume: rounded(s.volume * 1e-9, DIGITS),
        area: rounded(s.area * 1e-6, DIGITS),
        center: length(s.center),
        inertia: s.inertia.map(|x| decimals(x * 1e-15, places)),
        min: length(s.min),
        max: length(s.max),
        frames: (s.frames.iter())
            .map(|(id, f)| (id.clone(), in_si(f)))
            .collect(),
        looks: doc.map_or_else(Vec::new, |d| land(d, &built.bodies, &built.named).looks),
        names: s.names.clone(),
    };
    let frames = (row.frames.values()).flat_map(|f| [f.origin, f.x, f.z]);
    let numbers = [row.volume, row.area].into_iter().chain(row.inertia).chain(
        [row.center, row.min, row.max]
            .into_iter()
            .chain(frames)
            .flatten(),
    );
    numbers.into_iter().all(f64::is_finite).then_some(row)
}

/// `x` with so many decimals, and one zero.
fn decimals(x: f64, places: usize) -> f64 {
    format!("{x:.places$}").parse::<f64>().unwrap_or(x) + 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_model::PartNames;
    use rw_part::worker::PartSummary;

    fn made(summary: PartSummary) -> Option<PartRow> {
        let built = PartBuilt {
            summary,
            features: Vec::new(),
            records: BTreeMap::new(),
            meshes: Vec::new(),
            warnings: Vec::new(),
            bodies: Vec::new(),
            named: Vec::new(),
        };
        row("k".into(), "pin", BTreeMap::new(), &built, None)
    }

    fn summary() -> PartSummary {
        PartSummary {
            bodies: 1,
            volume: 31_337.123_456_789_123,
            area: 9_000.0,
            center: [54.1, -0.0, 1e-9],
            inertia: [2.0e7 / 3.0, 5.0e6, 4.0e6, 3.0e-9, -0.0, 0.0],
            min: [0.0; 3],
            max: [108.2, 20.0, 10.0],
            frames: BTreeMap::new(),
            names: PartNames {
                count: 3,
                hash: "n".into(),
            },
        }
    }

    #[test]
    fn a_row_is_in_si_and_has_no_noise() {
        let r = made(summary()).unwrap();
        assert_eq!(r.volume, 3.133712346e-5);
        assert_eq!(r.area, 9.0e-3);
        assert_eq!(r.center, [0.0541, 0.0, 0.0]);
        assert!(r.center[1].is_sign_positive());
        assert_eq!(r.max, [0.1082, 0.02, 0.01]);
        // 6.67e6 mm^5 at 1 kg/m^3; a product of 3e-9 is nothing beside it.
        assert_eq!(r.inertia, [6.666666667e-9, 5e-9, 4e-9, 0.0, 0.0, 0.0]);
        let bad = PartSummary {
            volume: f64::NAN,
            ..summary()
        };
        assert_eq!(made(bad), None);
    }

    #[test]
    fn requests_are_in_the_units_of_a_document() {
        assert_eq!(in_document_units(QuantityKind::Length, 0.0541), 54.1);
        assert_eq!(
            in_document_units(QuantityKind::Angle, std::f64::consts::FRAC_PI_6),
            30.0
        );
        assert_eq!(in_document_units(QuantityKind::Count, 4.0), 4.0);
    }
}
