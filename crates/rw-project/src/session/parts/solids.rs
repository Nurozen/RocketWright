//! The checks only solids can answer: whether custom parts run into what is
//! near them, fit their tubes, keep their openings clear and can be printed.
//!
//! A check asks for none of it itself. It works out what there is to ask
//! ([`Session::solids`]), takes the answers that are kept (`PartCache::told`),
//! and says which are missing; those are asked for without the session's lock,
//! by the command that waits for them or by the filler.
//!
//! Each question is by itself and in the axes of the part it is about, so that
//! moving a tube with all that is in it asks nothing again, and an answer that
//! takes too long takes no other with it.

use std::collections::{BTreeMap, BTreeSet};

use rw_api::{ApiError, ApiErrorCode, Origin};
use rw_check::{
    CheckReport, SolidCover, SolidFit, SolidLimits, SolidMeeting, SolidMeets, SolidOpening,
    SolidOpeningEnd, SolidRef, SolidWall, SolidsReport, SolidsState, solid_diags,
};
use rw_geom::{ComponentGeometry, Geometry};
use rw_model::anchors::inner_radius;
use rw_model::diag::Diagnostic;
use rw_model::parts::{PartUse, Rocket};
use rw_model::{
    AnchorKind, CadSettings, EvalComponent, EvalShape, EvaluatedModel, MountStatus, PartStatus,
    PlacedPart, SourceDoc, SourceSet,
};
use rw_part::document::{FeatureKind, FieldValue, PartDoc, RefKind};
use rw_part::looks::faces_of;
use rw_part::worker::{
    Bore, BuildPart, Call, CheckSolids, ComponentShape, Meets, Motion, Named, Output, PlacedSolid,
    STAY, SolidAnswer, SolidAsk, SolidScene, SolidSource,
};
use rw_solid::tree::compose;
use rw_units::{Qty, UnitDim};

use super::settle::{Kernel, asked, request};
use super::shapes::{self, Taken};
use super::{BuildTicket, Missing, Session, Task, err, with_hint};
use crate::cad::{CadError, CadRole};
use crate::export_parts::six;
use crate::store::TomlStore;

/// How far from the mouth of an opening something covers it, in mm (R9.1).
const REACH_MM: f64 = 5.0;
/// How many questions the filler has answered before it looks what else there is
/// to do.
const AT_ONCE: usize = 8;

/// Something to ask the kernel, whose answer is kept under a name of its own.
pub(super) enum Question {
    /// The names of a part's faces, from its build.
    Build(Box<BuildPart>),
    Check(String, Box<CheckSolids>),
}

impl Question {
    fn name(&self) -> &str {
        match self {
            Question::Build(b) => &b.key,
            Question::Check(key, _) => key,
        }
    }

    fn ask(self, kernel: &Kernel<'_>) -> Result<(), CadError> {
        match self {
            Question::Build(b) => kernel.get(*b).map(|_| ()),
            Question::Check(key, call) => kernel.tell(&key, || Call::CheckSolids(call)).map(|_| ()),
        }
    }
}

/// Has all of `questions` answered. One that ends in a fault is noted, and the
/// check then says that it was not checked; only for want of a worker is there
/// nothing to go on with.
pub(super) fn answer(questions: Vec<Question>, kernel: &Kernel<'_>) -> Result<(), CadError> {
    for q in questions {
        match q.ask(kernel) {
            Err(e) if super::unavailable(&e) => {
                kernel.cache.set_worker_gone(true);
                return Err(e);
            }
            _ => kernel.cache.set_worker_gone(false),
        }
    }
    Ok(())
}

/// The holes a call asks about: of this part document, those of these features
/// or faces.
#[derive(Debug, Clone, Default)]
pub(in crate::session) struct AskedOpenings {
    pub part: String,
    pub of: Vec<String>,
}

/// What is known of the solids of a rocket, and what is not.
pub(in crate::session) struct Looked {
    pub report: SolidsReport,
    pub diagnostics: Vec<Diagnostic>,
    pub(super) missing: Vec<Question>,
    /// Of the openings asked about, those the part has no round hole for.
    pub unknown: Vec<String>,
}

/// The settings of the project's manifest, and what cannot be read in them.
struct Settings {
    limits: SolidLimits,
    timeout: Option<f64>,
    memory_mb: Option<u32>,
    wrong: Vec<Diagnostic>,
}

fn settings(sources: &SourceSet) -> Settings {
    let mut out = Settings {
        limits: SolidLimits::default(),
        timeout: None,
        memory_mb: None,
        wrong: Vec::new(),
    };
    let manifest = sources.docs.iter().find_map(|(path, d)| match d {
        SourceDoc::Project(m) => Some((path, m.cad.as_ref()?)),
        _ => None,
    });
    let Some((path, cad)) = manifest else {
        return out;
    };
    let CadSettings {
        clearance,
        interference,
        min_wall,
        bed,
        timeout,
        memory_mb,
    } = cad;
    let mut wrong = Vec::new();
    let mut set = |name: &str, got: Result<Option<f64>, (&str, String)>, to: &mut f64| match got {
        Ok(Some(v)) => *to = v,
        Ok(None) => {}
        Err((code, message)) => {
            let mut d = Diagnostic::new(
                code,
                Some(format!("/project/cad/{name}")),
                format!("`{name}` of [cad]: {message}"),
            )
            .with_hint("write a quantity with its unit, like \"0.2 mm\"");
            d.file = Some(path.clone());
            wrong.push(d);
        }
    };
    set("clearance", si(clearance), &mut out.limits.clearance);
    set(
        "interference",
        si(interference),
        &mut out.limits.interference,
    );
    set("min_wall", si(min_wall), &mut out.limits.min_wall);
    for (i, side) in bed.iter().flatten().enumerate() {
        set("bed", si(&Some(side.clone())), &mut out.limits.bed[i]);
    }
    let mut seconds = 0.0;
    set("timeout", si(timeout), &mut seconds);
    out.timeout = (seconds > 0.0).then_some(seconds);
    out.memory_mb = *memory_mb;
    out.wrong = wrong;
    out
}

/// A setting in SI, none below zero.
fn si<D: UnitDim>(q: &Option<Qty<D>>) -> Result<Option<f64>, (&'static str, String)> {
    use rw_model::diag::E_UNIT_SYNTAX;
    let Some(q) = q else { return Ok(None) };
    match q.literal() {
        Ok(Some(v)) if v.value >= 0.0 && v.value.is_finite() => Ok(Some(v.value)),
        Ok(Some(_)) => Err((E_UNIT_SYNTAX, "it is below zero".to_owned())),
        Ok(None) => Err((E_UNIT_SYNTAX, "expressions are not read here".to_owned())),
        Err(e) => Err((e.code(), e.to_string())),
    }
}

/// The custom parts and components of a rocket, and where they reach; mm in the
/// rocket's axes.
pub(super) struct Body<'m> {
    c: &'m EvalComponent,
    /// `None`: the component with all of its copies.
    copy: Option<u32>,
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// Nothing of it is closer to the rocket's axis than this.
    hollow: f64,
    /// For a custom part: where this copy is, and its place in [`Table::uses`].
    part: Option<(Motion, usize)>,
}

impl Body<'_> {
    fn is(&self) -> SolidRef {
        let several = self.c.instances.len() > 1;
        SolidRef {
            component: self.c.id.clone(),
            copy: self.copy.filter(|_| several),
        }
    }

    /// Its name in a question: what an export calls it.
    fn id(&self) -> String {
        match self.is() {
            SolidRef {
                component,
                copy: Some(n),
            } => format!("{component}-{n}"),
            one => one.component,
        }
    }

    /// The farthest any corner of its box is from the rocket's axis.
    fn far(&self) -> f64 {
        let most = |k: usize| self.min[k].abs().max(self.max[k].abs());
        most(1).hypot(most(2))
    }

    /// Whether the two can be within `gap` of one another.
    fn near(&self, o: &Body<'_>, gap: f64) -> bool {
        (0..3).all(|k| self.min[k] - gap <= o.max[k] && o.min[k] - gap <= self.max[k])
            && self.far() + gap >= o.hollow
            && o.far() + gap >= self.hollow
    }
}

/// A part at the values of one row, as it is sent.
struct Used<'m> {
    first: &'m EvalComponent,
    placed: &'m PlacedPart,
    request: BuildPart,
    doc: &'m PartDoc,
}

/// Answers from the cache, and what is not in it.
struct Table<'a> {
    kernel: &'a Kernel<'a>,
    model: &'a EvaluatedModel,
    uses: Vec<Used<'a>>,
    /// The model from the station of each part asked about, by its bits.
    from: BTreeMap<u64, EvaluatedModel>,
    missing: BTreeMap<String, Question>,
    unknown: BTreeSet<String>,
}

impl Table<'_> {
    /// `a` where its own axes are, and `others` around it. Why there is no such
    /// scene, when one of them has no shape.
    fn scene(&mut self, a: &Body<'_>, others: &[&Body<'_>]) -> Result<SolidScene, String> {
        let Some((at, of)) = a.part else {
            return Err("it is no custom part".to_owned());
        };
        let home = shapes::back(&at);
        let mut scene = SolidScene {
            parts: vec![self.uses[of].request.clone()],
            shapes: Vec::new(),
            solids: vec![PlacedSolid {
                id: a.id(),
                of: SolidSource::Part {
                    part: 0,
                    body: None,
                },
                pose: STAY,
            }],
        };
        for o in others {
            let (source, pose) = match o.part {
                Some((other, of)) => {
                    let request = &self.uses[of].request;
                    let i = (scene.parts.iter().position(|p| p.key == request.key)).unwrap_or_else(
                        || {
                            scene.parts.push(request.clone());
                            scene.parts.len() - 1
                        },
                    );
                    let part = SolidSource::Part {
                        part: i as u32,
                        body: None,
                    };
                    (part, settled(&compose(&home, &other)))
                }
                None => {
                    let shape = self.shape(&o.c.id, &at, &home)?;
                    scene.shapes.push(shape);
                    let shape = SolidSource::Shape {
                        shape: scene.shapes.len() as u32 - 1,
                    };
                    (shape, STAY)
                }
            };
            scene.solids.push(PlacedSolid {
                id: o.id(),
                of: source,
                pose,
            });
        }
        Ok(scene)
    }

    /// A component in the axes of the part that sits at `at`.
    fn shape(&mut self, id: &str, at: &Motion, home: &Motion) -> Result<ComponentShape, String> {
        let x = (at[0][3] * 1e6).round() / 1e9;
        let model = (self.from.entry(x.to_bits()))
            .or_insert_with(|| shapes::from_station(self.model.clone(), x));
        let along = [[1.0, 0.0, 0.0, x * 1000.0], STAY[1], STAY[2]];
        let to = settled(&compose(home, &along));
        shapes::shape(model, id, &to, Taken::CutsAndSlots)
            .map_err(|e| format!("`{id}` has no solid: {}", e.message))
    }

    /// The answer to one question; `None` while there is none.
    fn ask(&mut self, scene: Result<SolidScene, String>, ask: SolidAsk) -> Option<SolidAnswer> {
        let scene = match scene {
            Ok(s) => s,
            Err(why) => return Some(SolidAnswer::NotChecked(why)),
        };
        let call = CheckSolids {
            scene,
            asks: vec![ask],
        };
        let key = asked(&call, self.kernel.pin);
        if let Some(why) = self.kernel.cache.fault(&key) {
            return Some(SolidAnswer::NotChecked(why));
        }
        match self.kernel.cache.told(&key).as_deref() {
            Some(Output::SolidsChecked(c)) => match &c.answers[..] {
                [one] => Some(one.clone()),
                _ => Some(SolidAnswer::NotChecked(
                    "the CAD worker's answer cannot be read".to_owned(),
                )),
            },
            _ => {
                let q = Question::Check(key.clone(), Box::new(call));
                self.missing.insert(key, q);
                None
            }
        }
    }

    /// The faces of a part, by name; `None` while its build is not at hand.
    fn faces(&mut self, of: usize) -> Option<Result<Vec<Named>, String>> {
        let request = &self.uses[of].request;
        if let Some(b) = self.kernel.cache.get(&request.key) {
            let faces = b.named.iter().filter(|n| n.kind == RefKind::Face);
            return Some(Ok(faces.cloned().collect()));
        }
        if let Some(why) = self.kernel.cache.fault(&request.key) {
            return Some(Err(why));
        }
        let q = Question::Build(Box::new(request.clone()));
        self.missing.insert(request.key.clone(), q);
        None
    }
}

/// `m` without the bits a composition leaves: turns to a part in 10^12, places
/// to a femtometre's worth less than any kernel looks at.
fn settled(m: &Motion) -> Motion {
    m.map(|r| {
        let turn = |v: f64| (v * 1e12).round() / 1e12 + 0.0;
        let [x, y, z, at] = r;
        [turn(x), turn(y), turn(z), (at * 1e9).round() / 1e9 + 0.0]
    })
}

pub(super) fn apply(m: &Motion, p: [f64; 3]) -> [f64; 3] {
    m.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
}

/// A length of the worker's (mm) in m, to a nanometre.
fn metres(v: f64) -> f64 {
    (v * 1e6).round() / 1e9 + 0.0
}

/// A point told in the axes that `at` leads out of.
fn in_rocket(at: &Motion, p: [f64; 3]) -> [f64; 3] {
    apply(at, p).map(metres)
}

pub(super) fn boxed(points: impl Iterator<Item = [f64; 3]>) -> ([f64; 3], [f64; 3]) {
    points.fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(a, b), p| {
        (
            [0, 1, 2].map(|i| a[i].min(p[i])),
            [0, 1, 2].map(|i| b[i].max(p[i])),
        )
    })
}

/// A component that is no custom part, if an export has a solid of it.
pub(super) fn typed<'m>(c: &'m EvalComponent, g: &ComponentGeometry) -> Option<Body<'m>> {
    if c.cut || !rw_solid::produce::exportable(c.component_type()) {
        return None;
    }
    // Shoulders are in the box.
    let (mut min, mut max) = (g.bbox.min, g.bbox.max);
    if g.fins.is_some() {
        // A tab reaches in to the mount.
        for k in [1, 2] {
            (min[k], max[k]) = (min[k].min(0.0), max[k].max(0.0));
        }
    }
    let on_axis =
        g.instances.len() == 1 && (g.instances[0].offset[1..].iter()).all(|v| v.abs() < 1e-9);
    let bore = match c.shape {
        EvalShape::BodyTube { .. }
        | EvalShape::InnerTube { .. }
        | EvalShape::Coupler { .. }
        | EvalShape::CenteringRing { .. }
        | EvalShape::EngineBlock { .. }
            if on_axis =>
        {
            inner_radius(&c.shape)
        }
        _ => 0.0,
    };
    Some(Body {
        c,
        copy: None,
        min: min.map(|v| v * 1000.0),
        max: max.map(|v| v * 1000.0),
        hollow: bore * 1000.0,
        part: None,
    })
}

/// The tube whose bore `c` is in: the first one above it that has one.
fn tube_of<'m>(model: &'m EvaluatedModel, c: &EvalComponent) -> Option<&'m EvalComponent> {
    if c.containment != AnchorKind::Inner {
        return None;
    }
    let mut up = c.parent.as_deref();
    while let Some(id) = up {
        let t = model.components.iter().find(|c| c.id == id)?;
        if matches!(
            t.shape,
            EvalShape::BodyTube { .. } | EvalShape::InnerTube { .. } | EvalShape::Coupler { .. }
        ) {
            return Some(t);
        }
        up = t.parent.as_deref();
    }
    None
}

/// Which ends of a tube have nothing after them. A tube in another one has the
/// room of that one.
fn open_ends(model: &EvaluatedModel, tube: &EvalComponent) -> [bool; 2] {
    if !matches!(tube.shape, EvalShape::BodyTube { .. }) {
        return [false; 2];
    }
    let goes_on = |x: f64, end: fn(&EvalComponent) -> f64| {
        (model.components.iter()).any(|c| {
            c.id != tube.id
                && matches!(
                    c.shape,
                    EvalShape::BodyTube { .. }
                        | EvalShape::NoseCone { .. }
                        | EvalShape::Transition { .. }
                )
                && (end(c) - x).abs() < 1e-6
        })
    };
    [
        !goes_on(tube.x_fore, |c| c.x_aft),
        !goes_on(tube.x_aft, |c| c.x_fore),
    ]
}

/// The features of a part whose mouths nothing may cover.
fn kept_clear(doc: &PartDoc) -> impl Iterator<Item = &str> {
    (doc.features.iter())
        .filter(|f| f.kind == FeatureKind::Hole && !f.suppressed)
        .filter(|f| matches!(f.fields.get("keep_clear"), Some(FieldValue::Boolean(true))))
        .map(|f| f.id.as_str())
}

/// Everything about the solids of `model`, as far as the cache has it.
fn look(
    store: &TomlStore,
    rocket: &Rocket,
    model: &EvaluatedModel,
    kernel: &Kernel<'_>,
    limits: &SolidLimits,
    openings: &AskedOpenings,
) -> Looked {
    let geometry: Geometry = rw_geom::build(model);
    let of = |id: &str| geometry.components.iter().find(|g| g.id == id);
    let skip = rw_mass::inactive_members(model);
    let uses: Vec<PartUse> = rocket.uses(store.lock()).into_values().collect();
    let keys: Vec<Option<String>> = (uses.iter())
        .map(|u| rocket.part(store.lock(), u).0.key)
        .collect();

    let mut table = Table {
        kernel,
        model,
        uses: Vec::new(),
        from: BTreeMap::new(),
        missing: BTreeMap::new(),
        unknown: BTreeSet::new(),
    };
    let mut parts: Vec<Body<'_>> = Vec::new();
    let mut others: Vec<Body<'_>> = Vec::new();
    for c in model
        .components
        .iter()
        .filter(|c| !skip.contains(c.id.as_str()))
    {
        let Some(g) = of(&c.id) else { continue };
        let EvalShape::Part(p) = &c.shape else {
            others.extend(typed(c, g));
            continue;
        };
        // One that is not built, or not where it belongs, is in a warning of its
        // own (`RW-W151`, `RW-W153`): there is nothing yet to look at.
        let waits = (p.mount.as_ref()).is_some_and(|m| m.status != MountStatus::Current);
        let (PartStatus::Current, Some(solid), Some(key), false) =
            (p.status, &p.solid, &p.key, waits)
        else {
            continue;
        };
        let known = |u: &Used<'_>| u.placed.document == p.document && u.placed.key == p.key;
        let i = match table.uses.iter().position(known) {
            Some(i) => i,
            None => {
                let used = (uses.iter().zip(&keys))
                    .find(|(u, k)| u.document == p.document && k.as_ref() == Some(key));
                let request = used.and_then(|(u, _)| request(store, rocket, u, key, kernel.pin));
                let (Some(request), Some(doc)) = (request, store.part(&p.document)) else {
                    continue;
                };
                table.uses.push(Used {
                    first: c,
                    placed: p,
                    request,
                    doc,
                });
                table.uses.len() - 1
            }
        };
        let pose = p.pose(c.x_fore);
        for (n, copy) in g.instances.iter().enumerate() {
            let at = super::rocket::at(&pose, copy);
            let at: Motion = [0, 1, 2].map(|i| {
                let [x, y, z] = at.turn[i];
                [x, y, z, at.at[i]]
            });
            let (min, max) =
                boxed((solid.corners().into_iter()).map(|q| apply(&at, q.map(|v| v * 1000.0))));
            parts.push(Body {
                c,
                copy: Some(n as u32 + 1),
                min,
                max,
                hollow: 0.0,
                part: Some((at, i)),
            });
        }
    }

    let mut out = SolidsReport::default();
    for (i, a) in parts.iter().enumerate() {
        let rest = parts[i + 1..].iter().chain(&others);
        for b in rest.filter(|b| a.near(b, 0.0)) {
            out.meetings.extend(table.meeting(a, b, limits));
        }
        if let Some(tube) = tube_of(model, a.c)
            && let Some(g) = of(&tube.id)
        {
            out.fits.extend(table.fit(a, tube, g));
        }
        let near: Vec<&Body<'_>> = (parts.iter().enumerate())
            .filter(|(k, _)| *k != i)
            .map(|(_, b)| b)
            .chain(&others)
            .filter(|b| a.near(b, REACH_MM))
            .collect();
        out.openings.extend(table.openings(a, &near, openings));
    }
    for i in 0..table.uses.len() {
        out.walls.extend(table.wall(i));
    }
    let missing: Vec<Question> = table.missing.into_values().collect();
    out.state = match (missing.is_empty(), kernel.cache.is_worker_gone()) {
        (true, _) => SolidsState::Done,
        (false, true) => SolidsState::Unavailable,
        (false, false) => SolidsState::Pending,
    };
    Looked {
        diagnostics: solid_diags(&out, limits),
        report: out,
        missing,
        unknown: table.unknown.into_iter().collect(),
    }
}

impl Table<'_> {
    fn meeting(
        &mut self,
        a: &Body<'_>,
        b: &Body<'_>,
        limits: &SolidLimits,
    ) -> Option<SolidMeeting> {
        let at = a.part?.0;
        let scene = self.scene(a, &[b]);
        let pair = SolidAsk::Meetings {
            pairs: Some(vec![[a.id(), b.id()]]),
        };
        let mut out = SolidMeeting {
            a: a.is(),
            b: b.is(),
            how: SolidMeets::NotChecked,
            volume: None,
            at: None,
            why: None,
        };
        match self.ask(scene, pair)? {
            SolidAnswer::Meetings(m) => match m.into_iter().next().map(|m| m.how) {
                Some(Meets::Apart) => out.how = SolidMeets::Apart,
                Some(Meets::Contact) => out.how = SolidMeets::Contact,
                Some(Meets::Overlap { volume, at: p }) => {
                    // mm^3 in m^3, to a millionth of one.
                    let volume = (volume * 1e6).round() * 1e-15;
                    out.how = match volume > limits.interference {
                        true => SolidMeets::Overlap,
                        false => SolidMeets::Contact,
                    };
                    out.volume = Some(volume);
                    out.at = Some(in_rocket(&at, p));
                }
                Some(Meets::NotChecked { why }) => out.why = Some(why),
                None => {}
            },
            SolidAnswer::NotChecked(why) => out.why = Some(why),
            _ => {}
        }
        Some(out)
    }

    fn fit(
        &mut self,
        a: &Body<'_>,
        tube: &EvalComponent,
        g: &ComponentGeometry,
    ) -> Option<SolidFit> {
        let at = a.part?.0;
        let radius = inner_radius(&tube.shape) * 1000.0;
        let middle = [1, 2].map(|k| (a.min[k] + a.max[k]) / 2.0);
        // Of several tubes, the one it is in.
        let off = |o: [f64; 3]| (middle[0] - o[1] * 1000.0).hypot(middle[1] - o[2] * 1000.0);
        let axis =
            (g.instances.iter().map(|i| i.offset)).min_by(|a, b| off(*a).total_cmp(&off(*b)))?;
        // Mounted on its outside, or beside it.
        if radius <= 0.0 || off(axis) > radius {
            return None;
        }
        let end = |x: f64| [(x + axis[0]) * 1000.0, axis[1] * 1000.0, axis[2] * 1000.0];
        let home = shapes::back(&at);
        let clean = |p: [f64; 3]| p.map(|v| (v * 1e9).round() / 1e9 + 0.0);
        let bore = Bore {
            from: clean(apply(&home, end(tube.x_fore))),
            to: clean(apply(&home, end(tube.x_aft))),
            radius: (radius * 1e9).round() / 1e9,
        };
        let scene = self.scene(a, &[]);
        let ask = SolidAsk::BoreFit {
            solid: a.id(),
            bore,
        };
        let mut out = SolidFit {
            a: a.is(),
            tube: tube.id.clone(),
            clearance: None,
            beyond: [0.0; 2],
            open: open_ends(self.model, tube),
            at: None,
            why: None,
        };
        match self.ask(scene, ask)? {
            SolidAnswer::Fit(f) => {
                out.clearance = Some(metres(f.clearance));
                out.beyond = f.beyond.map(metres);
                out.at = Some(in_rocket(&at, f.at));
            }
            SolidAnswer::NotChecked(why) => out.why = Some(why),
            _ => {}
        }
        Some(out)
    }

    fn openings(
        &mut self,
        a: &Body<'_>,
        near: &[&Body<'_>],
        also: &AskedOpenings,
    ) -> Vec<SolidOpening> {
        let Some((at, of)) = a.part else {
            return Vec::new();
        };
        let doc = self.uses[of].doc;
        let clear: Vec<&str> = kept_clear(doc).collect();
        let also: &[String] = match self.uses[of].placed.document == also.part {
            true => &also.of,
            false => &[],
        };
        if clear.is_empty() && also.is_empty() {
            return Vec::new();
        }
        let unchecked = |face: &str, keep_clear: bool, why: String| SolidOpening {
            a: a.is(),
            face: face.to_owned(),
            keep_clear,
            diameter: None,
            ends: Vec::new(),
            why: Some(why),
        };
        let faces = match self.faces(of) {
            None => return Vec::new(),
            Some(Err(why)) => {
                return (clear.iter().map(|f| unchecked(f, true, why.clone()))).collect();
            }
            Some(Ok(faces)) => faces,
        };
        let round = |f: &Named| f.shape.as_deref() == Some("cylinder");
        let mut wanted: Vec<(String, bool)> = Vec::new();
        for f in &clear {
            let of_it = faces_of(&faces, f).into_iter().filter(|n| round(n));
            wanted.extend(of_it.map(|n| (n.name.clone(), true)));
        }
        for f in also {
            let named = faces.iter().filter(|n| n.name == *f);
            let of_it = faces_of(&faces, f).into_iter().filter(|n| round(n));
            let before = wanted.len();
            wanted.extend(named.chain(of_it).map(|n| (n.name.clone(), false)));
            if wanted.len() == before {
                self.unknown.insert(f.clone());
            }
        }
        let mut told: BTreeSet<String> = BTreeSet::new();
        let mut out = Vec::new();
        for (face, keep_clear) in wanted {
            if told.contains(&face) {
                continue;
            }
            let scene = self.scene(a, near);
            let ask = SolidAsk::Openings {
                solid: a.id(),
                face: Some(face.clone()),
                reach: REACH_MM,
            };
            told.insert(face.clone());
            let holes = match self.ask(scene, ask) {
                None => continue,
                Some(SolidAnswer::Openings(holes)) if !holes.is_empty() => holes,
                Some(SolidAnswer::NotChecked(why)) => {
                    out.push(unchecked(&face, keep_clear, why));
                    continue;
                }
                Some(_) => {
                    let why = "it is not the wall of a round hole".to_owned();
                    out.push(unchecked(&face, keep_clear, why));
                    continue;
                }
            };
            for h in holes {
                let what = |id: &str| {
                    let all = std::iter::once(a).chain(near.iter().copied());
                    let found = all.map(|b| (b.id(), b.is())).find(|(name, _)| name == id);
                    found.map_or_else(
                        || SolidRef {
                            component: id.to_owned(),
                            copy: None,
                        },
                        |(_, is)| is,
                    )
                };
                let ends = h.ends.iter().map(|e| SolidOpeningEnd {
                    at: in_rocket(&at, e.at),
                    covered: e.covered(),
                    by: (e.covers.iter())
                        .map(|c| SolidCover {
                            b: what(&c.solid),
                            gap: metres(c.gap),
                        })
                        .collect(),
                    not_checked: e.not_checked.clone(),
                });
                out.push(SolidOpening {
                    a: a.is(),
                    face: face.clone(),
                    keep_clear,
                    diameter: Some(metres(h.diameter)),
                    ends: ends.collect(),
                    why: None,
                });
                told.extend(h.faces);
            }
        }
        out
    }

    /// The thinnest wall of a part that is printed: a stated mass is that of
    /// something bought.
    fn wall(&mut self, of: usize) -> Option<SolidWall> {
        let Used { first, placed, .. } = self.uses[of];
        let solid = placed.solid.as_ref()?;
        if placed.mass.is_some() {
            return None;
        }
        let mut out = SolidWall {
            component: first.id.clone(),
            thickness: None,
            faces: None,
            size: [0, 1, 2].map(|k| metres((solid.max[k] - solid.min[k]) * 1000.0)),
            why: None,
        };
        // By its document, so that two components of one part are one question.
        let id = placed.document.clone();
        let scene = SolidScene {
            parts: vec![self.uses[of].request.clone()],
            shapes: Vec::new(),
            solids: vec![PlacedSolid {
                id: id.clone(),
                of: SolidSource::Part {
                    part: 0,
                    body: None,
                },
                pose: STAY,
            }],
        };
        match self.ask(Ok(scene), SolidAsk::ThinnestWall { solid: id })? {
            SolidAnswer::Wall(w) => {
                out.thickness = Some(metres(w.thickness));
                out.faces = Some(w.faces);
            }
            SolidAnswer::NotChecked(why) => out.why = Some(why),
            _ => {}
        }
        Some(out)
    }
}

impl Session {
    /// What is known of the solids of `model`, which is made from the files
    /// `known`. `None` when no custom part is placed.
    pub(in crate::session) fn solids(
        &self,
        model: &EvaluatedModel,
        known: &BTreeMap<String, String>,
        openings: &AskedOpenings,
    ) -> Option<Looked> {
        super::placed(model).next()?;
        let read;
        let store = if *known == self.known {
            &self.store
        } else {
            read = TomlStore::load(known.clone()).ok()?;
            &read
        };
        let s = settings(store.sources());
        let rocket = Rocket::new(self.library.eval_sources(store.sources()), model);
        let mut looked = look(store, &rocket, model, &self.at_hand(), &s.limits, openings);
        looked.diagnostics.extend(s.wrong);
        Some(looked)
    }

    /// The printer's bed as the manifest has it, in mm.
    pub(super) fn bed_mm(&self) -> [f64; 3] {
        (settings(self.store.sources()).limits.bed).map(|side| six(side * 1000.0))
    }

    /// Gives the CAD worker what the manifest says it may take.
    pub(in crate::session) fn limit_worker(&self) {
        let s = settings(self.store.sources());
        self.cad.limit(
            s.timeout.map(std::time::Duration::from_secs_f64),
            s.memory_mb.map(|mb| u64::from(mb) << 20),
        );
    }

    /// Fails and leaves a ticket when a command that may wait does without an
    /// answer about solids: about `model`, and about the project as it is, which
    /// the result is compared with.
    pub(in crate::session) fn wait_for_solids(
        &mut self,
        model: &EvaluatedModel,
        known: &BTreeMap<String, String>,
        openings: &AskedOpenings,
    ) -> Result<(), ApiError> {
        let role = match self.parts.missing {
            Missing::Ask { role, .. } if !self.unfinished => role,
            _ => {
                self.look_again();
                return Ok(());
            }
        };
        let mut missing: BTreeMap<String, Question> = BTreeMap::new();
        let waits =
            |r: &CheckReport| (r.solids.as_ref()).is_some_and(|s| s.state != SolidsState::Done);
        if waits(&self.report) {
            let before = self.solids(&self.model, &self.known, &AskedOpenings::default());
            let all = before.into_iter().flat_map(|l| l.missing);
            missing.extend(all.map(|q| (q.name().to_owned(), q)));
        }
        let after = self.solids(model, known, openings);
        let all = after.into_iter().flat_map(|l| l.missing);
        missing.extend(all.map(|q| (q.name().to_owned(), q)));
        if missing.is_empty() {
            self.look_again();
            return Ok(());
        }
        let names: Vec<&str> = missing.keys().map(String::as_str).collect();
        let what = format!("solids {}", names.join(" "));
        self.parts.ticket = Some(self.solids_ticket(what, missing.into_values().collect(), role));
        Err(err(
            ApiErrorCode::Internal,
            "the solids of the rocket have to be measured first",
        ))
    }

    fn solids_ticket(
        &self,
        what: String,
        questions: Vec<Question>,
        role: CadRole,
    ) -> Box<BuildTicket> {
        Box::new(BuildTicket {
            revision: self.project_revision(),
            what,
            task: Task::Solids(questions),
            cad: self.cad.clone(),
            cache: self.parts.cache.clone(),
            role,
            spare: false,
        })
    }

    /// Makes the report again when answers about solids have come in since. True
    /// when it says something else now.
    pub(in crate::session) fn look_again(&mut self) -> bool {
        let done = (self.report.solids.as_ref()).is_none_or(|s| s.state == SolidsState::Done);
        if done {
            return false;
        }
        let report = self.check(&self.model, &self.known);
        let changed = report != self.report;
        self.report = report;
        changed
    }

    /// The next questions for the filler, when the report waits for some.
    pub(super) fn next_solids(&self) -> Option<Box<BuildTicket>> {
        let waits = (self.report.solids.as_ref()).is_some_and(|s| s.state != SolidsState::Done);
        if !waits {
            return None;
        }
        let looked = self.solids(&self.model, &self.known, &AskedOpenings::default())?;
        let mut missing = looked.missing;
        missing.truncate(AT_ONCE);
        (!missing.is_empty()).then(|| self.solids_ticket(String::new(), missing, CadRole::Batch))
    }

    /// Whether the command that commits waits until the solids are checked: an
    /// agent goes by the reply, and a person sees the check follow.
    pub(in crate::session) fn waits_for_solids(origin: Origin, tool: Option<&str>) -> bool {
        origin != Origin::Ui && tool.is_some_and(|t| t != "part_edit")
    }

    /// The openings a design check asks about, each a feature or a face of `part`
    /// ([`rw_api::DesignCheckIn`]).
    pub(in crate::session) fn asked_openings(
        &self,
        part: Option<&str>,
        of: &[String],
    ) -> Result<AskedOpenings, ApiError> {
        if of.is_empty() {
            return Ok(AskedOpenings::default());
        }
        let bad =
            |what: String, hint: &str| Err(with_hint(err(ApiErrorCode::InvalidInput, what), hint));
        let Some(part) = part else {
            return bad(
                "`openings` are those of one part".to_owned(),
                "name it in `part`",
            );
        };
        if self.placed_by(part).is_empty() && self.store.part(part).is_some() {
            return bad(
                format!("no component places `{part}`, so nothing is near its openings"),
                "place it with part_place, then check again",
            );
        }
        Ok(AskedOpenings {
            part: part.to_owned(),
            of: of.to_vec(),
        })
    }
}

/// `before` and `after` as far as they can be compared: while the solids of one
/// of them are not checked, a finding about solids is no change.
pub(in crate::session) fn comparable(
    before: &CheckReport,
    after: &CheckReport,
) -> Option<(CheckReport, CheckReport)> {
    use rw_check::diag as codes;
    const OF_SOLIDS: [&str; 7] = [
        codes::E_SOLIDS_OVERLAP,
        codes::E_PART_BORE_FIT,
        codes::W_PART_CLEARANCE,
        codes::W_OPENING_COVERED,
        codes::W_PART_THIN_WALL,
        codes::W_PART_TOO_BIG,
        codes::W_SOLIDS_UNCHECKED,
    ];
    let done = |r: &CheckReport| (r.solids.as_ref()).is_none_or(|s| s.state == SolidsState::Done);
    if done(before) && done(after) {
        return None;
    }
    let without = |r: &CheckReport| {
        let mut r = r.clone();
        (r.diagnostics).retain(|d| !OF_SOLIDS.contains(&d.code.as_str()));
        r
    };
    Some((without(before), without(after)))
}
