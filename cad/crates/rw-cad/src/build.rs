//! Builds a part document, one feature after another.
//!
//! Every build starts from nothing, so that the same document gives the same
//! bytes whatever was built before it. The kernel's own document grows by one
//! solid feature at a time: a feature is worked out on the model as it is,
//! handed over, and checked. One that fails is taken out again and the rest
//! goes on without it.

mod size;
mod variable;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rw_part::document::sketch::Geometry;
use rw_part::document::{
    Feature, FeatureKind as Kind, FieldType, FieldValue, PartDoc, QuantityKind, RefKind, Reference,
};
use rw_part::mesh::MeshFile;
use rw_part::worker::{Candidate, ComponentShape, ThreadReport};
use serde_json::{Map, Value};
use solidcraft_doc as kdoc;
use solidcraft_doc::persistent_name::{Base, FaceName, Role};
use solidcraft_doc::{Document, FeatureKind, Model, ModelState, Touching};

use crate::blend;
use crate::fault::{Code, Fault, each};
use crate::finishing;
use crate::label::{self, Says};
use crate::names::{History, Index, base};
use crate::outside::Given;
use crate::place::{Directions, Frame, Line, Made, Scene, through};
use crate::record::{Bodies, Record};
use crate::sketch::{self, Freedom, Outside, SketchReport};
use crate::solids::{self, Fields, Plan, Spread, Through};
use crate::trust::{self, Asked, Measured};
use crate::typed::{Components, Linked};
use crate::vector::{V3, Z, cross, dist, dot, from_vec3, len, neg, squared, sub, unit};

/// How a feature came out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    Suppressed,
    Failed(Fault),
}

/// One feature's result.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub id: String,
    pub status: Status,
    /// What it took, by the caller's clock.
    pub ms: f64,
}

/// Something worth knowing that stopped nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub feature: Option<String>,
    pub message: String,
}

/// A part that was built, with everything that can be asked of it.
pub struct Built {
    /// In document order.
    pub outcomes: Vec<Outcome>,
    /// One for every sketch the solver ran on.
    pub sketches: Vec<SketchReport>,
    /// Every thread, cut or only told of, by its feature.
    pub threads: BTreeMap<String, ThreadReport>,
    /// The new `[record]` of every feature that needs one, by id.
    pub records: BTreeMap<String, Map<String, Value>>,
    pub warnings: Vec<Warning>,
    pub(crate) state: Arc<ModelState>,
    pub(crate) index: Index,
    pub(crate) made: Made,
    pub(crate) measured: Vec<Measured>,
    pub(crate) titles: BTreeMap<u64, String>,
    pub(crate) history: History,
    pub(crate) mate_frames: BTreeMap<String, Frame>,
}

struct Builder<'a> {
    doc: &'a PartDoc,
    values: &'a BTreeMap<String, f64>,
    components: Components<'a>,
    kernel: Document,
    model: Model,
    state: Arc<ModelState>,
    index: Index,
    history: History,
    /// The stored name of each body by the kernel's.
    bodies: BTreeMap<String, String>,
    made: Made,
    mate_frames: BTreeMap<String, Frame>,
    measured: Vec<Measured>,
    status: BTreeMap<String, Status>,
    sketches: Vec<SketchReport>,
    threads: BTreeMap<String, ThreadReport>,
    records: BTreeMap<String, Map<String, Value>>,
    /// Of the feature being built.
    directions: Directions,
    warnings: Vec<Warning>,
    /// The cuts through everything, by the kernel's number.
    through: BTreeMap<u64, Through>,
    /// For each of them and each pattern of them: where they start.
    starts: BTreeMap<u64, Vec<Starts>>,
    watch: &'a dyn Watch,
    /// For other sizes of the features that failed.
    search: size::Search,
}

/// Where a cut through everything, or any of its copies, may start.
#[derive(Clone, Copy)]
struct Starts {
    /// The kernel's number of the cut.
    of: u64,
    at: V3,
    /// How far from `at`, in mm.
    within: f64,
}

impl Starts {
    /// Where it may start as well when it is put there.
    fn spread(&self, by: &[Spread]) -> Starts {
        by.iter().fold(*self, |s, by| match by {
            Spread::Along(far) => Starts {
                within: s.within + far,
                ..s
            },
            Spread::About(p) => Starts {
                within: s.within + dist(s.at, *p),
                at: *p,
                ..s
            },
        })
    }
}

/// A model to go back to.
struct Mark {
    state: Arc<ModelState>,
    index: Index,
    bodies: BTreeMap<String, String>,
    measured: Vec<Measured>,
    history: History,
    warnings: usize,
    /// The numbers of everything the feature puts into the kernel's document.
    added: Vec<u64>,
    id: String,
}

/// What the kernel says about a result that is still the one asked for; it is
/// passed on. Its other warnings mean it made something else, and are errors
/// here.
const HARMLESS: &[&str] = &["the cut leaves a closed cavity"];

/// What whoever has a part built is asked, and told, while it goes on. A closure
/// that reads a clock is one that does not listen.
pub trait Watch {
    /// The time spent so far in milliseconds; this crate reads no clock itself.
    fn ms(&self) -> f64;

    /// The build starts on `feature`, on another size of it after it failed, or
    /// on what is of no feature.
    fn starts(&self, _feature: Option<&str>) {}
}

impl<F: Fn() -> f64> Watch for F {
    fn ms(&self) -> f64 {
        self()
    }
}

/// Builds `doc` with the numbers in `values` (by JSON pointer, in millimetres,
/// degrees and plain numbers, as `PartDoc::values` lists them).
///
/// Every kernel call needs a deep stack: run it on a thread with 64 MiB.
pub fn build(doc: &PartDoc, values: &BTreeMap<String, f64>, watch: &dyn Watch) -> Built {
    build_with(doc, values, Given::default(), watch)
}

/// [`build`] of a part that is made with something else: components of the
/// rocket, other parts, bodies from files.
pub fn build_with(
    doc: &PartDoc,
    values: &BTreeMap<String, f64>,
    given: Given<'_>,
    watch: &dyn Watch,
) -> Built {
    let model = Model::new();
    let mut b = Builder {
        doc,
        values,
        components: Components::new(given),
        kernel: Document::new(&doc.name),
        state: model.state(),
        model,
        index: Index::default(),
        history: History::default(),
        bodies: BTreeMap::new(),
        made: Made::default(),
        mate_frames: BTreeMap::new(),
        measured: Vec::new(),
        status: BTreeMap::new(),
        sketches: Vec::new(),
        threads: BTreeMap::new(),
        records: BTreeMap::new(),
        warnings: Vec::new(),
        directions: Directions::default(),
        through: BTreeMap::new(),
        starts: BTreeMap::new(),
        watch,
        search: size::Search::new(),
    };
    let mut outcomes = Vec::new();
    for (i, f) in doc.features.iter().enumerate() {
        let start = watch.ms();
        let status = if f.suppressed {
            Status::Suppressed
        } else {
            watch.starts(Some(&f.id));
            b.directions = Directions {
                known: Record::read(f.record.as_ref()).ways,
                ..Directions::default()
            };
            match b.feature(i, f) {
                Ok(()) => {
                    b.keep_directions(f);
                    Status::Ok
                }
                Err(fault) => Status::Failed(b.with_candidates(fault)),
            }
        };
        b.status.insert(f.id.clone(), status.clone());
        outcomes.push(Outcome {
            id: f.id.clone(),
            status,
            ms: watch.ms() - start,
        });
    }
    watch.starts(None);
    let said = b.harmless();
    b.warnings.extend(said);
    b.finish(outcomes)
}

/// The meshes of the bodies a boolean is given, before it runs: what another
/// program needs to check the outcome. The target comes first, then the tools
/// in the document's order.
///
/// # Errors
/// When `id` is no boolean, or a body it names is not there.
pub fn operands(
    doc: &PartDoc,
    values: &BTreeMap<String, f64>,
    id: &str,
    chord: f64,
) -> Result<Vec<(String, MeshFile)>, Fault> {
    let is_it = |f: &Feature| f.id == id && f.kind == Kind::Boolean;
    let at = (doc.features.iter().position(is_it))
        .ok_or_else(|| Fault::input(format!("`{id}` is no boolean")))?;
    let mut before = doc.clone();
    let of = before.features.split_off(at).swap_remove(0);
    let built = build(&before, values, &|| 0.0);
    let given: Vec<&Reference> = (of.references("target").iter())
        .chain(of.references("tools"))
        .collect();
    let scene = Scene {
        state: &built.state,
        index: &built.index,
        made: &built.made,
        components: None,
        directions: None,
    };
    each(given, |r| {
        let b = scene.body(r)?;
        Ok((
            built.index.bodies[b].name.clone(),
            built.meshed(b, chord)?.file,
        ))
    })
}

/// The most things offered in the place of a lost one.
const OFFERED: usize = 3;

/// Every reference a feature holds.
fn references(f: &Feature) -> Vec<Reference> {
    let mut out = Vec::new();
    for value in f.fields.values() {
        match value {
            FieldValue::References(list) => out.extend(list.iter().cloned()),
            FieldValue::Profiles(p) => out.push(Reference::new(RefKind::Sketch, &p.sketch)),
            _ => {}
        }
    }
    for e in f.sketch.iter().flat_map(|s| &s.entities) {
        if let Geometry::Projected { from } = &e.geometry {
            out.push(from.clone());
        }
    }
    let curves = f.sketch.iter().flat_map(|s| &s.constraints);
    out.extend(curves.filter_map(|c| c.curve.clone()));
    out
}

impl Builder<'_> {
    fn scene(&self) -> Scene<'_> {
        Scene {
            state: &self.state,
            index: &self.index,
            made: &self.made,
            components: Some(&self.components),
            directions: Some(&self.directions),
        }
    }

    fn finish(self, outcomes: Vec<Outcome>) -> Built {
        Built {
            outcomes,
            titles: self.titles(),
            sketches: self.sketches,
            threads: self.threads,
            records: self.records,
            warnings: self.warnings,
            state: self.state,
            index: self.index,
            made: self.made,
            measured: self.measured,
            history: self.history,
            mate_frames: self.mate_frames,
        }
    }

    /// The names of the features by the kernel's numbers.
    fn titles(&self) -> BTreeMap<u64, String> {
        let all = self.history.ids.iter();
        all.filter_map(|(n, id)| Some((*n, self.doc.feature(id)?.name.clone())))
            .collect()
    }

    fn feature(&mut self, i: usize, f: &Feature) -> Result<(), Fault> {
        self.check_needs(f)?;
        let numbers = self.numbers(i, f)?;
        let number = solids::feature_number(&f.id)
            .ok_or_else(|| Fault::input(format!("`{}` has no usable number", f.id)))?;
        if let Some(other) = self.history.ids.get(&number) {
            let what = format!("`{}` has the same number as `{other}`", f.id);
            return Err(Fault::input(what));
        }
        self.history.ids.insert(number, f.id.clone());
        let fields = Fields {
            feature: f,
            number,
            numbers,
        };
        match f.kind {
            Kind::Sketch => self.sketch(i, &fields),
            Kind::Plane => {
                let p = plane(&fields, &self.scene())?;
                self.made.planes.insert(f.id.clone(), p);
                Ok(())
            }
            Kind::Axis => {
                let l = axis(&fields, &self.scene())?;
                self.made.axes.insert(f.id.clone(), l);
                Ok(())
            }
            Kind::Point => {
                let p = point(&fields, &self.scene())?;
                self.made.points.insert(f.id.clone(), p);
                Ok(())
            }
            Kind::MateFrame => {
                let m = mate_frame(&fields, &self.scene())?;
                self.made.frames.insert(f.id.clone(), m);
                self.mate_frames.insert(f.id.clone(), m);
                Ok(())
            }
            Kind::Thread => {
                let (plan, report) = finishing::thread(&fields, &self.scene())?;
                match plan {
                    Some(plan) => self.solid(&fields, plan)?,
                    None => drop(self.made.idle.insert(f.id.clone())),
                }
                self.threads.insert(f.id.clone(), report);
                Ok(())
            }
            Kind::VariableFillet if let Some(e) = self.halfway(&fields) => Err(e),
            _ => match solids::plan(&fields, &self.scene())? {
                Some(plan) => self.solid(&fields, plan),
                None => {
                    self.made.idle.insert(f.id.clone());
                    Ok(())
                }
            },
        }
    }

    /// Adds to each lost reference what it may have become, on the model the
    /// feature was refused on.
    fn with_candidates(&self, mut fault: Fault) -> Fault {
        let titles = self.titles();
        let says = Says {
            titles: &titles,
            history: &self.history,
        };
        for l in &mut fault.lost {
            let like = self.index.alike(l.kind, &l.name);
            l.candidates = (like.into_iter().take(OFFERED))
                .map(|(spot, name)| Candidate {
                    name: name.to_owned(),
                    label: label::spot(&self.state, &self.index, l.kind, spot, says),
                })
                .collect();
        }
        fault
    }

    /// Writes the directions `f` took from edges and round faces into its record,
    /// beside what else it has there.
    fn keep_directions(&mut self, f: &Feature) {
        let ways = self.directions.used.take();
        if ways.is_empty() {
            return;
        }
        let noted = self.records.get(&f.id).or(f.record.as_ref());
        let all = Record {
            ways,
            ..Record::read(noted)
        };
        if let Some(r) = all.write() {
            self.records.insert(f.id.clone(), r);
        }
    }

    /// Refuses a feature that uses one that is not there.
    fn check_needs(&self, f: &Feature) -> Result<(), Fault> {
        for r in references(f) {
            let Some(id) = r.feature_id() else { continue };
            let named = |id: &str| {
                let other = self.doc.feature(id);
                other.map_or_else(|| format!("`{id}`"), |o| format!("\"{}\"", o.name))
            };
            let why = match self.status.get(id) {
                Some(Status::Ok) => continue,
                Some(Status::Suppressed) => "which is suppressed",
                Some(Status::Failed(_)) => "which could not be built",
                None if self.doc.feature(id).is_some() => "which comes after it",
                None => "which is no longer there",
            };
            let what = format!("it needs {}, {why}", named(id));
            return Err(Fault::new(Code::Depends, what));
        }
        Ok(())
    }

    fn value(&self, at: &str) -> Result<f64, Fault> {
        match self.values.get(at) {
            Some(v) if v.is_finite() => Ok(*v),
            Some(_) => Err(Fault::new(Code::Value, format!("{at} is not a number"))),
            None => Err(Fault::new(Code::Value, format!("{at} has no value"))),
        }
    }

    /// The feature's numbers, each inside what its field allows. The document
    /// checks plain numbers itself; what an expression comes to is first known
    /// here.
    fn numbers(&self, i: usize, f: &Feature) -> Result<BTreeMap<&'static str, f64>, Fault> {
        let mut out = BTreeMap::new();
        for d in f.kind.def().fields {
            let (FieldType::Quantity { quantity }, Some(FieldValue::Quantity(_))) =
                (d.ty, f.fields.get(d.name))
            else {
                continue;
            };
            let v = self.value(&format!("/features/{i}/{}", d.name))?;
            let refuse = |what: String| {
                let what = format!("{} is {v}, but must be {what}", d.title);
                Err(Fault::new(Code::Value, what))
            };
            if let Some(min) = d.min {
                if min.inclusive && v < min.value {
                    return refuse(format!("at least {}", min.value));
                }
                if !min.inclusive && v <= min.value {
                    return refuse(format!("more than {}", min.value));
                }
            }
            if let Some(max) = d.max {
                if max.inclusive && v > max.value {
                    return refuse(format!("at most {}", max.value));
                }
                if !max.inclusive && v >= max.value {
                    return refuse(format!("less than {}", max.value));
                }
            }
            if quantity == QuantityKind::Count && v.fract() != 0.0 {
                return refuse("a whole number".to_owned());
            }
            if v.abs() > 1e6 {
                return refuse("within a million".to_owned());
            }
            out.insert(d.name, v);
        }
        Ok(out)
    }

    fn sketch(&mut self, i: usize, f: &Fields<'_>) -> Result<(), Fault> {
        let id = &f.feature.id;
        let Some(content) = &f.feature.sketch else {
            return Err(Fault::input("the sketch is empty"));
        };
        let (frame, outside) = surroundings(&self.scene(), f, content)?;
        let value = |at: &str| self.value(&format!("/features/{i}/{at}"));
        let (report, drawing) = sketch::solve(id, &frame, content, &outside, &value);
        if let Some(r) = report {
            if let Freedom::Over(what) = &r.freedom {
                let names: Vec<String> = what.iter().map(ToString::to_string).collect();
                self.warnings.push(Warning {
                    feature: Some(id.clone()),
                    message: format!("{} say what others already say", names.join(", ")),
                });
            }
            let sides = Record {
                seen: r.seen.clone(),
                ..Record::default()
            };
            if let Some(sides) = sides.write() {
                self.records.insert(id.clone(), sides);
            }
            self.sketches.push(r);
        }
        self.made.drawings.insert(id.clone(), (frame, drawing?));
        Ok(())
    }

    fn solid(&mut self, f: &Fields<'_>, plan: Plan) -> Result<(), Fault> {
        let before = self.mark(f, &plan);
        let made = self.try_solid(f, plan);
        made.map_err(|e| {
            self.back_to(before);
            self.with_size(f, e)
        })
    }

    /// Whether the kernel makes `plan`. The model is as before then.
    fn tentative(&mut self, f: &Fields<'_>, plan: Plan) -> Result<(), Fault> {
        let before = self.mark(f, &plan);
        let made = self.try_solid(f, plan);
        self.back_to(before);
        made
    }

    /// The model as it is before `plan`, the feature `f`, is put into it.
    fn mark(&self, f: &Fields<'_>, plan: &Plan) -> Mark {
        let imports: Vec<u64> = plan.imports.iter().map(|(n, _)| *n).collect();
        Mark {
            state: self.state.clone(),
            index: self.index.clone(),
            bodies: self.bodies.clone(),
            measured: self.measured.clone(),
            history: self.history.clone(),
            warnings: self.warnings.len(),
            added: (plan.helpers.iter().map(|(n, _)| *n))
                .chain(imports)
                .chain(plan.sheet.iter().map(|s| s.number))
                .chain([f.number])
                .chain(plan.sheet.iter().map(|s| s.gone))
                .collect(),
            id: f.feature.id.clone(),
        }
    }

    fn back_to(&mut self, before: Mark) {
        for n in before.added.iter().rev() {
            // Not there when it was refused before it went in.
            let _ = self.kernel.delete_feature(*n);
        }
        self.history = before.history;
        self.state = before.state;
        self.index = before.index;
        self.bodies = before.bodies;
        self.measured = before.measured;
        self.warnings.truncate(before.warnings);
        self.records.remove(&before.id);
        self.model.evaluate(&self.kernel);
    }

    fn try_solid(&mut self, f: &Fields<'_>, plan: Plan) -> Result<(), Fault> {
        let title = &f.feature.name;
        for (n, kind) in plan.helpers {
            self.insert(feature(n, title, kind))?;
        }
        let mut kind = plan.kind;
        let before = if plan.imports.is_empty() {
            None
        } else {
            let tools = self.take_in(&f.feature.id, title, plan.imports)?;
            if let FeatureKind::Combine { tools: all, .. } | FeatureKind::Move { bodies: all, .. } =
                &mut kind
            {
                all.extend(tools);
            }
            // The tools are weighed too: a union may be as large as all of them.
            Some(trust::measure(&self.state, &self.measured)?)
        };
        if let (
            FeatureKind::Hole {
                points: Some(points),
                ..
            },
            Some(way),
        ) = (&mut kind, plan.drill)
        {
            // The kernel picks the side to drill by where the material is; the
            // document says it. So ask, and turn it round when they differ.
            self.model.evaluate(&self.kernel);
            let state = self.model.state();
            let own = kdoc::sketch_hole_direction(&state, points.sketch.0, &points.ids, false);
            let own = own.ok_or_else(|| Fault::kernel("the hole's points are not there"))?;
            points.flip = dot(from_vec3(own), way) < 0.0;
        }
        if matches!(
            f.feature.kind,
            Kind::Fillet | Kind::VariableFillet | Kind::Chamfer
        ) {
            let edges = self.index.edges_by_kernel_name(&self.state);
            self.history.rounded.insert(f.number, edges);
            if let Some(edges) = self.index.edges_before(&self.state) {
                self.history.rounded_before.insert(f.number, edges);
            }
        }
        if let Some(c) = plan.copies {
            self.history.copies.insert(f.number, c);
            let h = &mut self.history;
            let mixed = |n: u64| h.blended.contains_key(&n) || h.blended_copies.contains(&n);
            let mut of = f.feature.references("features").iter();
            if of.any(|r| solids::feature_number(&r.name).is_some_and(mixed)) {
                h.blended_copies.insert(f.number);
            }
        }
        let traced = self.traced(f.feature);
        if !traced.is_empty() {
            self.history.traced.insert(f.number, traced);
        }
        if f.choice("of") == "features" {
            self.reach_copies(f, &plan.spread)?;
        }
        if plan.backwards {
            self.history.backwards.insert(f.number);
        }
        if let Some(s) = plan.sections {
            self.history.sections.insert(f.number, s);
        }
        let mut gone = None;
        if let Some(s) = plan.sheet {
            self.history.ids.insert(s.number, f.feature.id.clone());
            let mut sheet = feature(s.number, title, s.kind);
            sheet.body_names = vec![s.name.clone()];
            sheet.face_names = s.faces;
            self.insert(sheet)?;
            let bodies = vec![s.name.into()];
            let body_features = Vec::new();
            gone = Some((
                s.gone,
                FeatureKind::Remove {
                    bodies,
                    body_features,
                },
            ));
        }
        let mut own = feature(f.number, title, kind);
        own.participants = plan.participants;
        own.face_names = plan.faces;
        for e in plan.edges {
            own.edge_refs.push(e.reference);
            own.edge_names.push(e.name);
        }
        self.insert(own)?;
        if let Some((n, kind)) = gone {
            self.insert(feature(n, title, kind))?;
        }
        let old = self.state.clone();
        let was = self.index.clone();
        self.evaluate()?;
        if let Some(w) = &plan.wall {
            self.name_wall(f, w);
        }
        if let Some(b) = &plan.blend {
            self.sort_rims(f.number, b, &old, &was)?;
        }
        if let Some(side) = &plan.first_side {
            let wrong = solids::lies_wrong(side, &self.scene())?;
            if wrong {
                if let Some(FeatureKind::Chamfer { flip, .. }) =
                    self.kernel.feature_mut(f.number).map(|f| &mut f.kind)
                {
                    *flip = true;
                }
                self.evaluate()?;
                if solids::lies_wrong(side, &self.scene())? {
                    let what = "result not trusted: the chamfer is not the size asked for";
                    return Err(Fault::new(Code::NotTrusted, what));
                }
            }
        }
        let after = trust::measure(&self.state, &self.measured)?;
        let mut told = asked(f);
        // What is brought in and moved is counted before: it is not one more.
        told.copy &= before.is_none();
        if let Some(b) = plan.blend.as_ref().filter(|b| b.cuts.is_none()) {
            told.sharp = blend::sharp(b, &old)?;
        }
        trust::check(&told, before.as_deref().unwrap_or(&self.measured), &after)?;
        if let Some(proof) = &plan.proof {
            finishing::prove(proof, &old, &self.scene())?;
        }
        if let Some(b) = &plan.blend {
            blend::holds(b, &old, &self.state)?;
        }
        let front = match &plan.divide {
            Some(d) => self.front(d, &after)?,
            None => None,
        };
        let called = self.bodies.clone();
        self.name_bodies(f, &after, front);
        // Faces can only say which body they are on when it has its name.
        if self.bodies != called && after.len() > 1 {
            self.index = Index::new(&self.state, &self.history, &self.bodies);
        }
        self.keep_homes(f, &was, &after);
        self.measured = after;
        // What is copied later is copied from where its body has gone.
        if f.feature.kind == Kind::Transform {
            for s in self.starts.values_mut().flatten() {
                *s = s.spread(&plan.spread);
            }
        }
        if let Some(t) = plan.through {
            let own = Starts {
                of: f.number,
                at: t.start,
                within: 0.0,
            };
            self.through.insert(f.number, t);
            self.starts.insert(f.number, vec![own]);
        }
        Ok(())
    }

    /// Makes every cut through everything that the pattern `f` repeats long enough
    /// for its copies, whichever way they go: the kernel copies it as it is, and the
    /// model may have grown since. The cut itself ends in the open either way.
    fn reach_copies(&mut self, f: &Fields<'_>, by: &[Spread]) -> Result<(), Fault> {
        let of = f.feature.references("features").iter();
        let of = of.filter_map(|r| self.starts.get(&solids::feature_number(&r.name)?));
        let moved: Vec<Starts> = of.flatten().map(|s| s.spread(by)).collect();
        for s in &moved {
            let far = self.measured.iter().map(|m| {
                let way =
                    [0, 1, 2].map(|i| (s.at[i] - m.min[i]).abs().max((s.at[i] - m.max[i]).abs()));
                len(way)
            });
            let far = far.fold(0.0, f64::max) + s.within + solids::PAST;
            let Some(t) = self.through.get_mut(&s.of) else {
                continue;
            };
            if t.ahead >= far && t.back.is_none_or(|b| b >= far) {
                continue;
            }
            t.ahead = far;
            t.back = t.back.map(|_| far);
            let gone = || Fault::kernel("the cut it copies is not there");
            let cut = self.kernel.feature_mut(s.of).ok_or_else(gone)?;
            let FeatureKind::Extrude { sketch, extent, .. } = &mut cut.kind else {
                return Err(gone());
            };
            extent.distance = solids::mm(t.length());
            let under = sketch.0;
            let under = self.kernel.feature_mut(under).ok_or_else(gone)?;
            if let FeatureKind::Sketch { plane, .. } = &mut under.kind {
                *plane = solids::plane_ref(&t.on());
            }
        }
        self.starts.insert(f.number, moved);
        Ok(())
    }

    /// The curves of the sketches `f` is made from that are pieces of a
    /// projected outline.
    fn traced(&self, f: &Feature) -> BTreeSet<String> {
        let all = references(f).into_iter();
        all.filter(|r| matches!(r.kind, RefKind::Sketch | RefKind::SketchCurve))
            .filter_map(|r| {
                let sketch = r.name.split('/').next()?;
                Some(&self.made.drawings.get(sketch)?.1.traced)
            })
            .flatten()
            .cloned()
            .collect()
    }

    /// Puts solids from outside the part into the model for the feature `id`, and gives the kernel's names of their bodies.
    fn take_in(
        &mut self,
        id: &str,
        title: &str,
        all: Vec<(u64, Linked)>,
    ) -> Result<Vec<kdoc::BodyName>, Fault> {
        let numbers: Vec<u64> = all.iter().map(|(n, _)| *n).collect();
        for (n, l) in all {
            self.history.ids.insert(n, id.to_owned());
            for (link, name) in l.names {
                self.history.linked.insert((n, role_of(&link)), name);
            }
            let mut own = feature(n, title, l.kind);
            own.link_faces = l.links;
            self.insert(own)?;
        }
        self.evaluate()?;
        let new = |b: &&kdoc::ModelBody| numbers.contains(&b.feature);
        let bodies: Vec<&kdoc::ModelBody> = self.state.bodies.iter().filter(new).collect();
        for b in &bodies {
            for name in kdoc::naming::face_names(b).iter() {
                let known = FaceName::parse(name).ok().and_then(|f| match f.base {
                    Base::Made {
                        feature,
                        role: Role::Other(role),
                    } => self.history.link(feature.0, &role).map(|_| ()),
                    _ => None,
                });
                if known.is_none() {
                    return Err(Fault::kernel(
                        "the faces of a body from outside lost their names",
                    ));
                }
            }
        }
        if bodies.len() != numbers.len() {
            return Err(Fault::kernel(
                "a body from outside did not come in as one solid",
            ));
        }
        Ok(bodies.iter().map(|b| b.name.clone().into()).collect())
    }

    fn insert(&mut self, f: kdoc::Feature) -> Result<(), Fault> {
        let given = self.kernel.insert_feature(f, Vec::new());
        given.map(|_| ()).map_err(Fault::kernel)
    }

    /// Runs the kernel and takes over its model when it has nothing to say
    /// against it.
    fn evaluate(&mut self) -> Result<(), Fault> {
        self.model.evaluate(&self.kernel);
        if let Some((what, why)) = self.model.param_errors.iter().next() {
            return Err(Fault::kernel(format!("{what}: {why}")));
        }
        for r in &self.model.results {
            if let Some(e) = &r.error {
                return Err(Fault::kernel(self.in_our_names(e)));
            }
            if r.skipped || r.stale {
                return Err(Fault::kernel("the kernel did not build it"));
            }
            let known = |w: &str| HARMLESS.iter().any(|h| w.trim().starts_with(h));
            if let Some(w) = &r.warning
                && !w.split("; ").all(known)
            {
                return Err(Fault::new(Code::Warning, self.in_our_names(w)));
            }
        }
        self.state = self.model.state();
        self.index = Index::new(&self.state, &self.history, &self.bodies);
        Ok(())
    }

    /// The kernel's words with the stored names of the bodies in them.
    fn in_our_names(&self, said: &str) -> String {
        self.bodies
            .iter()
            .fold(said.to_owned(), |all, (theirs, ours)| {
                all.replace(&format!("`{theirs}`"), &format!("`{ours}`"))
            })
    }

    /// What the kernel has to say about the finished part. A cavity one cut
    /// leaves can be opened by a later one, so this waits for the end.
    fn harmless(&self) -> Vec<Warning> {
        let said = self.model.results.iter().filter_map(|r| {
            Some(Warning {
                feature: self.history.ids.get(&r.id).cloned(),
                message: self.in_our_names(r.warning.as_ref()?),
            })
        });
        said.collect()
    }

    /// True when the feature being built made or changed the body.
    fn is_new(&self, body: &Measured) -> bool {
        !self.measured.iter().any(|m| m.is_same(body))
    }

    /// For a split into two: the body on the side the plane faces, and the name
    /// it keeps. The kernel gives the name to the larger one, which a change of
    /// size can turn round.
    fn front(
        &self,
        (name, plane): &(String, Frame),
        after: &[Measured],
    ) -> Result<Option<(usize, String)>, Fault> {
        let pieces: Vec<usize> = (0..after.len())
            .filter(|b| self.is_new(&after[*b]))
            .collect();
        let mut ahead = Vec::new();
        for b in &pieces {
            if plane.height(from_vec3(after[*b].mass()?.centroid)) > 0.0 {
                ahead.push(*b);
            }
        }
        Ok(match (pieces.as_slice(), ahead.as_slice()) {
            ([_, _], [b]) => Some((*b, name.clone())),
            _ => None,
        })
    }

    /// Names the faces round the wall `f`.
    fn name_wall(&mut self, f: &Fields<'_>, wall: &finishing::Wall) {
        let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let scene = self.scene();
        for (b, body) in self.state.bodies.iter().enumerate() {
            for (i, name) in kdoc::naming::face_names(body).iter().enumerate() {
                let Ok(name) = FaceName::parse(name) else {
                    continue;
                };
                let of_it = match &name.base {
                    Base::Made { feature, .. } | Base::Blend { feature, .. } => {
                        feature.0 == f.number
                    }
                    _ => false,
                };
                if of_it && let Some(role) = scene.flat((b, i)).and_then(|is| wall.role(&is)) {
                    found.entry(role).or_default().push(base(&name));
                }
            }
        }
        for (role, faces) in found {
            // Two of them would be one name for two faces.
            if let [one] = faces.as_slice() {
                let text = format!("{}:{role}", f.feature.id);
                self.history.rims.insert(one.clone(), text);
            }
        }
        self.index = Index::new(&self.state, &self.history, &self.bodies);
    }

    /// Notes the edges of the round or chamfer `of` where the kernel has named the
    /// face of one after another. `old` and `was` are the model before it.
    fn sort_rims(
        &mut self,
        of: u64,
        asked: &blend::Blend,
        old: &ModelState,
        was: &Index,
    ) -> Result<(), Fault> {
        let rims = was.rims(old, &blend::edges(asked, old)?);
        if Index::mixed_up(&self.state, &self.history, of, &rims) {
            self.history.blended.insert(of, rims);
            self.index = Index::new(&self.state, &self.history, &self.bodies);
        }
        Ok(())
    }

    /// Notes for every face name that several bodies have now whose it was
    /// before `f`. `was` has the names then.
    fn keep_homes(&mut self, f: &Fields<'_>, was: &Index, after: &[Measured]) {
        let named = |m: &Measured| self.bodies.get(&m.name).cloned();
        let changed = after.iter().filter(|m| self.is_new(m)).filter_map(named);
        let own = (asked(f).operation == "new_body").then_some(f.feature.id.as_str());
        let changed: BTreeSet<String> = changed.collect();
        let homes = (self.index).homes(was, &self.history.homes, &changed, own);
        if homes != self.history.homes {
            self.history.homes = homes;
            self.index = Index::new(&self.state, &self.history, &self.bodies);
        }
    }

    /// Gives every body of the new model its stored name. `kept` is a body
    /// whose name the feature itself says.
    fn name_bodies(&mut self, f: &Fields<'_>, after: &[Measured], kept: Option<(usize, String)>) {
        let id = &f.feature.id;
        let new: Vec<usize> = (0..after.len())
            .filter(|b| !self.bodies.contains_key(&after[*b].name))
            .collect();
        // A face only this body has.
        let marks: Vec<Option<String>> = (self.index.bodies.iter())
            .map(|b| {
                let exact = b.faces.iter().filter(|f| f.exact).map(|f| &f.text);
                // What says which body it is on does not find the body again.
                exact.min_by_key(|f| (f.contains('&'), *f)).cloned()
            })
            .collect();
        // The oldest thing a body is made of. Ids only rise, so a body that is
        // made from something drawn later comes after those that were there.
        let age = |b: usize| {
            let exact = self.index.bodies[b].faces.iter().filter(|f| f.exact);
            exact.map(|f| oldest_first(&f.text)).min()
        };
        let settled = kept.is_some();
        let mut names: Vec<Option<String>> = vec![None; after.len()];
        if let Some((b, name)) = kept {
            names[b] = Some(name);
        }
        let kept = if settled {
            Bodies::new()
        } else {
            Record::read(f.feature.record.as_ref()).bodies
        };
        if !new.is_empty() {
            for (name, face) in &kept {
                if let Ok((b, _)) = self.index.face(face) {
                    names[b] = Some(name.clone());
                }
            }
            if !kept.is_empty() && names.iter().flatten().count() < kept.len() {
                self.warnings.push(Warning {
                    feature: Some(id.clone()),
                    message: "a body it left before is not among the ones it leaves now; \
                              its bodies may have changed names"
                        .to_owned(),
                });
            }
        }
        // Those that were there keep their names, then the new ones are
        // counted by their age.
        for (b, m) in after.iter().enumerate() {
            if let Some(old) = self.bodies.get(&m.name)
                && names[b].is_none()
                && !names.iter().flatten().any(|n| n == old)
            {
                names[b] = Some(old.clone());
            }
        }
        let mut left: Vec<usize> = (0..after.len()).filter(|b| names[*b].is_none()).collect();
        left.sort_by_cached_key(|b| (marks[*b].is_none(), age(*b), *b));
        for b in left {
            let free = (1..).map(|k: u32| match k {
                1 => id.clone(),
                k => format!("{id}.{k}"),
            });
            let taken = |n: &String| names.iter().flatten().any(|t| t == n);
            names[b] = free.into_iter().find(|n| !taken(n));
        }
        let makes = matches!(asked(f).operation, "new_body");
        if !settled && (new.len() > 1 || (!new.is_empty() && !makes)) {
            let touched = (0..after.len()).filter(|b| self.is_new(&after[*b]));
            let bodies: Bodies = touched
                .filter_map(|b| Some((names[b].clone()?, marks[b].clone()?)))
                .collect();
            let all = Record {
                bodies,
                ..Record::default()
            };
            if let Some(r) = all.write() {
                self.records.insert(id.clone(), r);
            }
        }
        self.bodies.clear();
        for (b, name) in names.into_iter().enumerate() {
            let name = name.unwrap_or_default();
            self.index.bodies[b].name.clone_from(&name);
            self.bodies.insert(after[b].name.clone(), name);
        }
    }
}

/// Sorts the names of faces by the numbers of the ids in them, `f4:side:l6` before
/// `f4:side:l16`, and those that say no more than the feature last.
fn oldest_first(face: &str) -> (bool, Vec<u64>, String) {
    let numbers = face.split(|c: char| !c.is_ascii_digit());
    let numbers: Vec<u64> = numbers.filter_map(|n| n.parse().ok()).collect();
    (numbers.len() < 2, numbers, face.to_owned())
}

/// What the kernel calls an imported face that was given the name `link`: its
/// digest of the name, FNV-1a.
fn role_of(link: &str) -> String {
    let digest = (link.bytes()).fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("link:{digest:016x}")
}

/// The axes of a sketch, and what it takes from the shape around it.
fn surroundings(
    scene: &Scene<'_>,
    f: &Fields<'_>,
    content: &rw_part::document::sketch::Sketch,
) -> Result<(Frame, Outside), Fault> {
    let on = f.reference("on")?;
    let mut frame = scene.plane(on)?;
    if on.kind == RefKind::Face && f.choice("origin") == "center" {
        let spot = scene.face(on)?;
        let middle = scene.flat(spot).map(|f| f.origin);
        frame.origin = middle.ok_or_else(|| Fault::lost(on, "it is not flat"))?;
    }
    if f.flag("flip") {
        frame = frame.flipped();
    }
    frame = frame.spun(f.number("turn"));
    let mut outside = Outside {
        fonts: (scene.components.map(Components::fonts).cloned()).unwrap_or_default(),
        seen: Record::read(f.feature.record.as_ref()).seen,
        ..Outside::default()
    };
    for e in &content.entities {
        if let Geometry::Projected { from } = &e.geometry {
            match scene.project(from, &frame) {
                Ok(seen) => drop(outside.projections.insert(e.id.clone(), seen)),
                Err(why) => drop(outside.unseen.insert(e.id.clone(), why)),
            }
        }
    }
    each(&content.constraints, |c| {
        if let Some(curve) = &c.curve {
            let at = scene.pierce(curve, &frame)?;
            outside.pierced.insert(c.id.clone(), at);
        }
        Ok(())
    })?;
    Ok((frame, outside))
}

impl Built {
    /// What the sketch `f` would take from this part, as its next feature.
    /// `turn` is the number of its field of that name.
    ///
    /// # Errors
    /// What it is drawn on, or what a constraint names, is not there. An entity
    /// that cannot be projected is no error: [`Outside::unseen`] has it.
    pub fn around(
        &self,
        f: &Feature,
        turn: f64,
        components: &[ComponentShape],
    ) -> Result<Outside, Fault> {
        let content = (f.sketch.as_ref()).ok_or_else(|| Fault::input("the sketch is empty"))?;
        let components = Components::new(components.into());
        let scene = Scene {
            state: &self.state,
            index: &self.index,
            made: &self.made,
            components: Some(&components),
            directions: None,
        };
        let fields = Fields {
            feature: f,
            number: 0,
            numbers: BTreeMap::from([("turn", turn)]),
        };
        Ok(surroundings(&scene, &fields, content)?.1)
    }
}

/// The solids of the component `id` as a part that has nothing else. Its bodies
/// are named after it.
///
/// # Errors
/// What the kernel would not take in.
pub(crate) fn imported(id: &str, first: u64, all: Vec<Linked>) -> Result<Built, Fault> {
    let doc = PartDoc::default();
    let model = Model::new();
    let mut b = Builder {
        doc: &doc,
        values: &BTreeMap::new(),
        components: Components::new(Given::default()),
        kernel: Document::new(id),
        state: model.state(),
        model,
        index: Index::default(),
        history: History::default(),
        bodies: BTreeMap::new(),
        made: Made::default(),
        mate_frames: BTreeMap::new(),
        measured: Vec::new(),
        status: BTreeMap::new(),
        sketches: Vec::new(),
        threads: BTreeMap::new(),
        records: BTreeMap::new(),
        warnings: Vec::new(),
        directions: Directions::default(),
        through: BTreeMap::new(),
        starts: BTreeMap::new(),
        watch: &|| 0.0,
        search: size::Search::new(),
    };
    b.take_in("", id, (first..).zip(all).collect())?;
    b.measured = trust::measure(&b.state, &[])?;
    b.bodies = (b.state.bodies.iter().enumerate())
        .map(|(i, body)| {
            let name = match i {
                0 => id.to_owned(),
                i => format!("{id}.{}", i + 1),
            };
            (body.name.clone(), name)
        })
        .collect();
    b.index = Index::new(&b.state, &b.history, &b.bodies);
    Ok(b.finish(Vec::new()))
}

fn asked<'a>(f: &Fields<'a>) -> Asked<'a> {
    Asked {
        kind: f.feature.kind,
        operation: match f.choice("effect") {
            "raise" => "add",
            "engrave" => "remove",
            _ => f.choice("operation"),
        },
        size: ["radius", "end_radius", "distance", "second_distance"]
            .map(|n| f.number(n))
            .into_iter()
            .fold(0.0, f64::max),
        of_features: f.choice("of") == "features",
        keep_tools: f.flag("keep_tools"),
        tools: (solids::once(f.feature.references("tools")).iter())
            .filter(|r| r.kind == RefKind::Body)
            .count(),
        join: f.flag("join"),
        copy: f.flag("copy"),
        bodies: solids::once(f.feature.references("bodies")).len(),
        sharp: 0.0,
        inside: f.choice("side") == "inside",
        outward: (f.feature.kind == Kind::OffsetFace).then(|| f.number("distance") > 0.0),
    }
}

/// A feature of the kernel's document. Every switch is off that keeps an
/// older file's behaviour. One of them, `guessed_side_names`, came after our first
/// pin, so that off is not quite as before there. It adds further names to a side
/// drawn as several lines that are a hair off straight, and we read only the first,
/// which is the same with it on and off.
fn feature(id: u64, name: &str, kind: FeatureKind) -> kdoc::Feature {
    kdoc::Feature {
        id,
        name: name.to_owned(),
        suppressed: false,
        body_names: Vec::new(),
        requested_body_names: Vec::new(),
        param_names: Vec::new(),
        component: 0,
        started_component: 0,
        edge_refs: Vec::new(),
        edge_names: Vec::new(),
        face_names: Vec::new(),
        plain_face_names: false,
        piece_face_names: false,
        sheet_by_order: false,
        old_cap_names: Vec::new(),
        require_sheet_faces: false,
        exact_box_pick: false,
        participants: Vec::new(),
        participant_features: Vec::new(),
        shell_piece_order: false,
        kernel_piece_order: false,
        least_face_piece_order: false,
        numbered_piece_order: false,
        name_kept_by: None,
        section_face_order: false,
        section_whole_sides: false,
        continuous_pipe_seat: false,
        sheet_walls: Vec::new(),
        plate_face_history: false,
        closed_surface_models: false,
        complex_unit_factors: false,
        network_face_history: false,
        guessed_side_names: false,
        copy_places: Vec::new(),
        piece_axes: Vec::new(),
        equal_piece_by_place: false,
        geometry_face_names: false,
        link_face_numbers: Default::default(),
        pattern_names_in_order: false,
        pattern_names_by_place: false,
        inactive_pattern_pieces: None,
        made_component: None,
        link_faces: Arc::default(),
        link_threads: Vec::new(),
        touching: Touching::Separate,
        keep_removed: false,
        kept_names: Vec::new(),
        requested_kept_names: Vec::new(),
        split_names: Vec::new(),
        profile_frame: None,
        added_by_open: None,
        kind,
    }
}

// ---- features that make no solid ---------------------------------------------

fn plane(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Frame, Fault> {
    let p = match f.choice("by") {
        "points" => {
            let at = each(f.feature.references("points"), |r| scene.point(r))?;
            let [o, x, side] = at.as_slice() else {
                return Err(Fault::input("a plane needs three points"));
            };
            let p = through(*o, *x, *side);
            p.ok_or_else(|| Fault::input("the three points lie on one line"))?
        }
        "face" => scene.plane(f.reference("face")?)?,
        _ => {
            let base = scene.plane(f.reference("base")?)?;
            base.moved([0.0, 0.0, f.number("offset")])
        }
    };
    Ok(if f.flag("flip") { p.flipped() } else { p })
}

fn axis(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Line, Fault> {
    let l = match f.choice("by") {
        "round_face" => {
            let r = f.reference("face")?;
            if scene.flat(scene.face(r)?).is_some() {
                return Err(Fault::lost(r, "it has no middle line"));
            }
            scene.axis(r)?
        }
        "two_points" => {
            let at = each(f.feature.references("points"), |r| scene.point(r))?;
            let [a, b] = at.as_slice() else {
                return Err(Fault::input("an axis needs two points"));
            };
            let along = unit(sub(*b, *a));
            Line {
                point: *a,
                along: along.ok_or_else(|| Fault::input("the two points are one"))?,
            }
        }
        "normal" => Line {
            point: scene.point(f.reference("through")?)?,
            along: scene.plane(f.reference("plane")?)?.z,
        },
        _ => scene.axis(f.reference("line")?)?,
    };
    let along = if f.flag("flip") {
        neg(l.along)
    } else {
        l.along
    };
    Ok(Line { along, ..l })
}

fn point(f: &Fields<'_>, scene: &Scene<'_>) -> Result<V3, Fault> {
    let from = f.reference("from")?;
    let base = if from.kind == RefKind::Frame {
        scene.plane(from)?
    } else {
        Frame {
            origin: scene.point(from)?,
            ..Frame::XY
        }
    };
    Ok(base.moved(["x", "y", "z"].map(|n| f.number(n))).origin)
}

fn mate_frame(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Frame, Fault> {
    let on = f.reference("origin")?;
    let origin = scene.point(on)?;
    let z = if f.choice("z_from") == "reference" {
        scene.axis(f.reference("z")?)?.along
    } else {
        match on.kind {
            RefKind::Point | RefKind::Vertex | RefKind::SketchPoint => Z,
            _ => scene.axis(on)?.along,
        }
    };
    let mut m = Frame::facing(origin, z);
    if f.choice("x_from") == "reference" {
        let along = scene.axis(f.reference("x")?)?.along;
        let x = squared(along, z);
        m.x = x.ok_or_else(|| Fault::input("the x axis would run along the z axis"))?;
        m.y = cross(m.z, m.x);
    }
    if f.flag("flip") {
        m.z = neg(m.z);
        m.y = neg(m.y);
    }
    let m = m.spun(f.number("turn"));
    Ok(m.moved(["offset_x", "offset_y", "offset_z"].map(|n| f.number(n))))
}
