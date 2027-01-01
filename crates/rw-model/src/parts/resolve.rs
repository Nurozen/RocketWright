//! From a lock header and the rocket to a key, and from the key to a row.

use std::collections::{BTreeMap, BTreeSet};

use rw_units::{DimKind, parse_quantity};
use serde_json::Value;

use super::mount::own_axes;
use super::placed::{look_in, shape_digest, solid_digest};
use super::{
    KEY_DIGITS, LockedParam, LockedPart, PartLock, USES_BODY, USES_COMPONENT, USES_FONT, USES_PART,
    body_used, digest, font_used,
};
use crate::eval::{eval_with_parts, overridden};
use crate::expr::{self, ExprError, ExprErrorKind, Resolve, Roots, Scope, Val};
use crate::patch::merge;
use crate::types::{
    EvalComponent, EvalOptions, EvalPart, EvalShape, EvaluatedModel, PartPose, PartStatus,
    PlacedPart, SourceSet,
};

/// Parameters given another value than the document's, already worked out.
pub type Overrides = BTreeMap<String, Val>;

/// What an input reads that cannot be worked out: a parameter that is gone, a
/// component that is not there. The part still has a key, so the state it is
/// in is built once and not again.
const UNRESOLVED: &str = "unresolved";

/// Every part of `lock` at its default values.
pub fn evaluate(
    lock: &PartLock,
    rocket: &mut Scope<'_>,
    components: &[EvalComponent],
) -> BTreeMap<String, EvalPart> {
    if lock.parts.is_empty() {
        return BTreeMap::new();
    }
    let shape = |id: &str| shape_digest(&|id| look_in(components, id), id);
    let mut resolver = Resolver::new(lock, rocket, &shape);
    (lock.parts.keys())
        .map(|id| (id.clone(), resolver.look_up(id, &Overrides::new())))
        .collect()
}

/// A part document at one set of values: what there is one row for.
#[derive(Debug, Clone, PartialEq)]
pub struct PartUse {
    pub document: String,
    /// The values that are not the document's own.
    pub values: Overrides,
}

impl PartUse {
    /// The document as it is.
    #[must_use]
    pub fn plain(document: impl Into<String>) -> Self {
        PartUse {
            document: document.into(),
            values: Overrides::new(),
        }
    }

    /// Names it, whatever its key is by now: `strip`, `strip (length = 0.05 m)`.
    #[must_use]
    pub fn id(&self) -> String {
        if self.values.is_empty() {
            return self.document.clone();
        }
        let values: Vec<String> = (self.values.iter())
            .map(|(name, v)| format!("{name} = {}", value_text(Ok(*v))))
            .collect();
        format!("{} ({})", self.document, values.join(", "))
    }
}

/// An evaluated rocket as the parts of its project read it, for a caller that
/// works out keys and values outside an evaluation, and files rows meanwhile.
#[derive(Debug, Clone)]
pub struct Rocket {
    sources: SourceSet,
    options: EvalOptions,
    value: Value,
    components: Vec<EvalComponent>,
}

impl Rocket {
    /// `model` is `sources`, evaluated with no options.
    #[must_use]
    pub fn new(sources: SourceSet, model: &EvaluatedModel) -> Self {
        Rocket::with_options(sources, EvalOptions::default(), model)
    }

    /// `model` is `sources`, evaluated with `options`.
    #[must_use]
    pub fn with_options(sources: SourceSet, options: EvalOptions, model: &EvaluatedModel) -> Self {
        Rocket {
            value: overridden(merge(&sources).0.0, &options, &mut Vec::new()).0,
            components: model.components.clone(),
            options,
            sources,
        }
    }

    /// Takes in what `lock` says now. A row gives a placed part its length,
    /// which moves what is attached to it, which may be what another part is
    /// made with. Costs nothing when no part is placed.
    pub fn refresh(&mut self, lock: &PartLock) {
        if self.placed().next().is_some() {
            self.components = self.model(lock).components;
        }
    }

    /// The whole model with what `lock` says, for whoever makes solids of its
    /// components.
    #[must_use]
    pub fn model(&self, lock: &PartLock) -> EvaluatedModel {
        eval_with_parts(&self.sources, lock, &self.options)
    }

    /// Where the axes a row of `[[faces]]` is told in lie in the rocket.
    #[must_use]
    pub fn axes_of(&self, component: &str) -> Option<PartPose> {
        look_in(&self.components, component).map(|c| own_axes(&c))
    }

    /// The components that place a part.
    pub fn placed(&self) -> impl Iterator<Item = (&EvalComponent, &PlacedPart)> {
        self.components.iter().filter_map(|c| match &c.shape {
            EvalShape::Part(p) => Some((c, &**p)),
            _ => None,
        })
    }

    /// Everything a row is kept for, by [`PartUse::id`]: every document as it
    /// is, and at the values each component gives it. A component whose part
    /// has no key is left out: there is nothing to build.
    #[must_use]
    pub fn uses(&self, lock: &PartLock) -> BTreeMap<String, PartUse> {
        let plain = lock.parts.keys().map(PartUse::plain);
        let placed = (self.placed())
            .filter(|(_, p)| p.key.is_some())
            .map(|(_, p)| used_by(p));
        plain.chain(placed).map(|u| (u.id(), u)).collect()
    }

    /// What has to be built before `used` can be, by [`PartUse::id`]: the parts
    /// it is made with, and those that give a component it is made with its
    /// shape or its place.
    #[must_use]
    pub fn needs(&self, lock: &PartLock, used: &PartUse) -> BTreeSet<String> {
        let find = |id: &str| self.components.iter().find(|c| c.id == id);
        let mut out = BTreeSet::new();
        for u in (lock.parts.get(&used.document).into_iter()).flat_map(|p| &p.uses) {
            if let Some(other) = u.strip_prefix(USES_PART) {
                out.insert(other.to_owned());
            }
            let mut open: Vec<&str> = u.strip_prefix(USES_COMPONENT).into_iter().collect();
            // What cuts it is part of how it looks, and sits where it is
            // attached.
            let tool = open.first().and_then(|t| find(t));
            open.extend(tool.iter().flat_map(|t| &t.children).map(String::as_str));
            let mut seen = BTreeSet::new();
            while let Some(c) = open.pop().and_then(find) {
                if !seen.insert(&c.id) {
                    continue;
                }
                if let EvalShape::Part(p) = &c.shape
                    && p.key.is_some()
                {
                    out.insert(used_by(p).id());
                }
                open.extend(c.parent.as_deref());
                let on = c.attach.as_ref().and_then(|a| a.to.split_once('.'));
                open.extend(on.map(|(id, _)| id));
                if let EvalShape::Part(p) = &c.shape {
                    open.extend(p.mount.as_ref().map(|m| m.on.as_str()));
                }
            }
        }
        out.remove(&used.id());
        out
    }

    /// Every part of `lock` at its default values, as an evaluation has them.
    #[must_use]
    pub fn parts(&self, lock: &PartLock) -> BTreeMap<String, EvalPart> {
        evaluate(lock, &mut self.scope(), &self.components)
    }

    fn scope(&self) -> Scope<'_> {
        let mut scope = Scope::new(&self.value);
        let parents = self.components.iter();
        scope.set_parents(
            (parents.filter_map(|c| Some((c.id.clone(), c.parent.clone()?)))).collect(),
        );
        scope
    }

    /// Names the solid of `component` as it is now ([`FaceUse::key`]).
    #[must_use]
    pub fn solid_key(&self, component: &str) -> Option<String> {
        solid_digest(&|id| look_in(&self.components, id), component)
    }

    /// The faces parts are mounted on, each once.
    #[must_use]
    pub fn faces(&self) -> Vec<FaceUse> {
        let mounts = self.placed().filter_map(|(_, p)| p.mount.as_ref());
        let mut out: Vec<FaceUse> = (mounts.filter(|m| m.face))
            .filter_map(|m| {
                Some(FaceUse {
                    component: m.on.clone(),
                    face: m.at.clone(),
                    key: self.solid_key(&m.on)?,
                })
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// One use of a part, and what its key is made from.
    #[must_use]
    pub fn part(&self, lock: &PartLock, used: &PartUse) -> (EvalPart, BTreeMap<String, String>) {
        let shape = |id: &str| shape_digest(&|id| look_in(&self.components, id), id);
        let mut scope = self.scope();
        let mut resolver = Resolver::new(lock, &mut scope, &shape);
        let part = resolver.look_up(&used.document, &used.values);
        let inputs = resolver.inputs(&used.document, &used.values);
        (part, inputs.unwrap_or_default())
    }

    /// What each of `fields`, a text and what it measures, comes to inside
    /// `part` at `overrides`, in SI.
    pub fn values<'f>(
        &self,
        part: &LockedPart,
        overrides: &Overrides,
        fields: impl IntoIterator<Item = (&'f str, DimKind)>,
    ) -> Vec<Result<f64, ExprError>> {
        let mut scope = self.scope();
        let mut values = PartValues::new(&part.params, overrides, &mut scope);
        (fields.into_iter())
            .map(|(text, dim)| values.value(text, dim))
            .collect()
    }
}

impl FaceUse {
    /// Names it for people: `` `bore` of `tube` ``.
    #[must_use]
    pub fn id(&self) -> String {
        format!("`{}` of `{}`", self.face, self.component)
    }
}

/// A face a part is mounted on, which the lock has a row for
/// ([`PartLock::face`]) once somebody has measured the solid.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FaceUse {
    pub component: String,
    pub face: String,
    /// Names the solid as it is now: what shapes it and what cuts it.
    pub key: String,
}

/// The use a component makes of its part.
#[must_use]
pub fn used_by(p: &PlacedPart) -> PartUse {
    PartUse {
        document: p.document.clone(),
        values: (p.params.iter())
            .map(|(name, v)| (name.clone(), Val::new(v.value, v.dim.dimension())))
            .collect(),
    }
}

/// Works out keys. `shape` gives the digest of a component's shape, `None`
/// when there is no such component.
pub struct Resolver<'l, 's, 'a> {
    lock: &'l PartLock,
    rocket: &'s mut Scope<'a>,
    shape: &'s dyn Fn(&str) -> Option<String>,
    /// Keys at default values; `None` for a part that uses itself.
    keys: BTreeMap<String, Option<String>>,
    /// The parts whose keys are being worked out, each used by the one before.
    open: Vec<String>,
}

impl<'l, 's, 'a> Resolver<'l, 's, 'a> {
    pub fn new(
        lock: &'l PartLock,
        rocket: &'s mut Scope<'a>,
        shape: &'s dyn Fn(&str) -> Option<String>,
    ) -> Self {
        Resolver {
            lock,
            rocket,
            shape,
            keys: BTreeMap::new(),
            open: Vec::new(),
        }
    }

    /// The part `id` with some parameters set: its key, and its row when that
    /// is there. A part the lock does not have is pending without a key.
    pub fn look_up(&mut self, id: &str, overrides: &Overrides) -> EvalPart {
        let Some(part) = self.lock.parts.get(id) else {
            return EvalPart {
                status: PartStatus::Pending,
                key: None,
                row: None,
            };
        };
        let key = self.key(id, overrides);
        let row = key.as_ref().and_then(|k| part.row(k)).cloned();
        EvalPart {
            status: match (&key, &row) {
                (None, _) => PartStatus::Cyclic,
                (_, None) => PartStatus::Pending,
                _ => PartStatus::Current,
            },
            key,
            row,
        }
    }

    /// The key of the part `id` of the lock; `None` when the part uses itself
    /// or is not there.
    pub fn key(&mut self, id: &str, overrides: &Overrides) -> Option<String> {
        if overrides.is_empty()
            && let Some(k) = self.keys.get(id)
        {
            return k.clone();
        }
        let part = self.lock.parts.get(id)?;
        let key = self
            .inputs(id, overrides)
            .map(|inputs| row_key(part, &inputs));
        // Found from inside a circle, "none" depends on where one started.
        if overrides.is_empty() && (key.is_some() || self.open.is_empty()) {
            self.keys.insert(id.to_owned(), key.clone());
        }
        key
    }

    /// Everything the key of the part `id` is made from besides its document;
    /// `None` when the part uses itself.
    pub fn inputs(&mut self, id: &str, overrides: &Overrides) -> Option<BTreeMap<String, String>> {
        let part = self.lock.parts.get(id)?;
        if self.open.iter().any(|p| p == id) {
            return None;
        }
        let mut out = BTreeMap::new();
        let mut values = PartValues::new(&part.params, overrides, self.rocket);
        for name in part.params.keys() {
            let v = values.param(name);
            out.insert(format!("params.{name}"), value_text(v));
        }
        self.open.push(id.to_owned());
        let mut whole = true;
        for u in &part.uses {
            if let Some((body, digest)) = body_used(u) {
                out.insert(format!("{USES_BODY}{body}"), digest.to_owned());
                continue;
            }
            let v = if let Some(other) = u.strip_prefix(USES_PART) {
                if self.lock.parts.contains_key(other) {
                    self.key(other, &Overrides::new()).unwrap_or_else(|| {
                        whole = false;
                        String::new()
                    })
                } else {
                    UNRESOLVED.to_owned()
                }
            } else if let Some(component) = u.strip_prefix(USES_COMPONENT) {
                (self.shape)(component).unwrap_or_else(|| UNRESOLVED.to_owned())
            } else if let Some((font, digest)) = font_used(u) {
                let digest = digest.unwrap_or(UNRESOLVED);
                out.insert(format!("{USES_FONT}{font}"), digest.to_owned());
                continue;
            } else {
                value_text(PartValues::new(&part.params, overrides, self.rocket).resolve(u))
            };
            out.insert(u.clone(), v);
        }
        self.open.pop();
        whole.then_some(out)
    }
}

fn row_key(part: &LockedPart, inputs: &BTreeMap<String, String>) -> String {
    let inputs = inputs.iter().flat_map(|(k, v)| [k.as_str(), v.as_str()]);
    digest(
        "rw-part-row",
        [part.document.as_str(), part.record.as_str()]
            .into_iter()
            .chain(inputs),
    )
}

fn value_text(v: Result<Val, ExprError>) -> String {
    match v {
        Ok(v) => format!("{:?} {}", super::rounded(v.value, KEY_DIGITS), v.dim)
            .trim_end()
            .to_owned(),
        Err(_) => UNRESOLVED.to_owned(),
    }
}

/// The names an expression inside a part can read: its own parameters, and
/// the rocket's.
pub struct PartValues<'p, 's, 'a> {
    params: &'p BTreeMap<String, LockedParam>,
    overrides: &'p Overrides,
    rocket: &'s mut Scope<'a>,
    known: BTreeMap<String, Result<Val, ExprError>>,
    open: Vec<String>,
}

impl<'p, 's, 'a> PartValues<'p, 's, 'a> {
    pub fn new(
        params: &'p BTreeMap<String, LockedParam>,
        overrides: &'p Overrides,
        rocket: &'s mut Scope<'a>,
    ) -> Self {
        PartValues {
            params,
            overrides,
            rocket,
            known: BTreeMap::new(),
            open: Vec::new(),
        }
    }

    /// The value of the part's own parameter `name`, in SI.
    pub fn param(&mut self, name: &str) -> Result<Val, ExprError> {
        if let Some(v) = self.known.get(name) {
            return v.clone();
        }
        let Some(p) = self.params.get(name) else {
            return Err(ExprError {
                kind: ExprErrorKind::UnknownRef,
                message: format!("the part has no parameter `{name}`"),
                hint: Some(format!("add `[params.{name}]`, or use one it has")),
            });
        };
        if self.open.iter().any(|n| n == name) {
            return Err(ExprError {
                kind: ExprErrorKind::Cycle,
                message: format!(
                    "expression cycle: params.{} -> params.{name}",
                    self.open.join(" -> params.")
                ),
                hint: Some("give one of these a plain value".into()),
            });
        }
        self.open.push(name.to_owned());
        let v = match self.overrides.get(name) {
            Some(v) => Ok(*v),
            None => self.read(&p.value),
        };
        self.open.pop();
        let v = v
            .and_then(|v| expr::expect_dim(v, p.dim))
            .map(|x| Val::new(x, p.dim.dimension()));
        if v.is_ok() || self.open.is_empty() {
            self.known.insert(name.to_owned(), v.clone());
        }
        v
    }

    /// The value of a field that measures `dim`, in SI.
    pub fn value(&mut self, text: &str, dim: DimKind) -> Result<f64, ExprError> {
        self.read(text).and_then(|v| expr::expect_dim(v, dim))
    }

    fn read(&mut self, text: &str) -> Result<Val, ExprError> {
        if expr::is_expr(text) {
            let e = expr::parse_in(text, Roots::Part)?;
            return expr::evaluate_in(&e, text, self, |s| s.rocket.open());
        }
        parse_quantity(text)
            .map(|q| Val {
                value: q.value,
                dim: q.dim,
                any_dim: q.value == 0.0 && q.dim.is_none(),
            })
            .map_err(|e| ExprError {
                kind: ExprErrorKind::NotNumeric,
                message: e.to_string(),
                hint: None,
            })
    }
}

impl Resolve for PartValues<'_, '_, '_> {
    fn resolve(&mut self, path: &str) -> Result<Val, ExprError> {
        match path.strip_prefix("params.") {
            Some(name) => self.param(name),
            None => (self.rocket).value_of(path.strip_prefix("rocket.").unwrap_or(path)),
        }
    }
}

/// The parts of a lock in the order they can be built.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Order {
    /// Every part, after the parts it uses.
    pub ids: Vec<String>,
    /// Parts that use one another in a circle, the first one named again at
    /// the end.
    pub cycle: Option<Vec<String>>,
}

#[must_use]
pub fn order(lock: &PartLock) -> Order {
    fn visit(
        lock: &PartLock,
        id: &str,
        open: &mut Vec<String>,
        done: &mut BTreeSet<String>,
        out: &mut Order,
    ) {
        if done.contains(id) {
            return;
        }
        if let Some(at) = open.iter().position(|p| p == id) {
            let circle = open[at..].iter().cloned().chain([id.to_owned()]);
            out.cycle.get_or_insert_with(|| circle.collect());
            return;
        }
        let Some(part) = lock.parts.get(id) else {
            return;
        };
        open.push(id.to_owned());
        for other in part.uses.iter().filter_map(|u| u.strip_prefix(USES_PART)) {
            visit(lock, other, open, done, out);
        }
        open.pop();
        if done.insert(id.to_owned()) {
            out.ids.push(id.to_owned());
        }
    }
    let mut out = Order::default();
    let mut done = BTreeSet::new();
    for id in lock.parts.keys() {
        visit(lock, id, &mut Vec::new(), &mut done, &mut out);
    }
    out
}
