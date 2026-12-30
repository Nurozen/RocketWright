//! From a lock header and the rocket to a key, and from the key to a row.

use std::collections::{BTreeMap, BTreeSet};

use rw_units::{DimKind, parse_quantity};
use serde_json::Value;

use super::{KEY_DIGITS, LockedParam, LockedPart, PartLock, USES_COMPONENT, USES_PART, digest};
use crate::expr::{self, ExprError, ExprErrorKind, Resolve, Roots, Scope, Val};
use crate::patch::merge;
use crate::types::{EvalComponent, EvalPart, EvaluatedModel, PartStatus, SourceSet};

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
    let shape = |id: &str| shape_digest(components, id);
    let mut resolver = Resolver::new(lock, rocket, &shape);
    (lock.parts.keys())
        .map(|id| (id.clone(), resolver.look_up(id, &Overrides::new())))
        .collect()
}

/// An evaluated rocket as the parts of its project read it, for a caller that
/// works out keys and values outside an evaluation.
#[derive(Debug, Clone)]
pub struct Rocket {
    value: Value,
    components: Vec<EvalComponent>,
}

impl Rocket {
    /// `model` is `sources`, evaluated with no options.
    #[must_use]
    pub fn new(sources: &SourceSet, model: &EvaluatedModel) -> Self {
        Rocket {
            value: merge(sources).0.0,
            components: model.components.clone(),
        }
    }

    /// Every part of `lock` at its default values, as an evaluation has them.
    #[must_use]
    pub fn parts(&self, lock: &PartLock) -> BTreeMap<String, EvalPart> {
        evaluate(lock, &mut Scope::new(&self.value), &self.components)
    }

    /// One of them, and what its key is made from.
    #[must_use]
    pub fn part(&self, lock: &PartLock, id: &str) -> (EvalPart, BTreeMap<String, String>) {
        let shape = |id: &str| shape_digest(&self.components, id);
        let mut scope = Scope::new(&self.value);
        let mut resolver = Resolver::new(lock, &mut scope, &shape);
        let part = resolver.look_up(id, &Overrides::new());
        let inputs = resolver.inputs(id, &Overrides::new());
        (part, inputs.unwrap_or_default())
    }

    /// What each of `fields`, a text and what it measures, comes to inside
    /// `part`, in SI.
    pub fn values<'f>(
        &self,
        part: &LockedPart,
        fields: impl IntoIterator<Item = (&'f str, DimKind)>,
    ) -> Vec<Result<f64, ExprError>> {
        let mut scope = Scope::new(&self.value);
        let none = Overrides::new();
        let mut values = PartValues::new(&part.params, &none, &mut scope);
        (fields.into_iter())
            .map(|(text, dim)| values.value(text, dim))
            .collect()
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
            return expr::evaluate(&e, self);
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

/// What a component looks like from outside, for a part that is cut with it
/// or drawn from it: its shape, the components that cut it, and where they all
/// sit. Not its mass, its name or its finish.
fn shape_digest(components: &[EvalComponent], id: &str) -> Option<String> {
    let mut out = String::new();
    describe(components, id, &mut out)?;
    Some(digest("rw-shape", [out.as_str()]))
}

fn describe(components: &[EvalComponent], id: &str, out: &mut String) -> Option<()> {
    let c = components.iter().find(|c| c.id == id)?;
    let facts = (&c.shape, c.x_fore, c.radial, c.roll, &c.instances);
    let text = serde_json::to_string(&facts).ok()?;
    canonical(&serde_json::from_str(&text).ok()?, out);
    for child in &c.children {
        let cuts = |k: &EvalComponent| k.id == *child && k.cut;
        if components.iter().any(cuts) {
            describe(components, child, out);
        }
    }
    Some(())
}

/// JSON with sorted keys and numbers of [`KEY_DIGITS`] digits.
fn canonical(v: &Value, out: &mut String) {
    use std::fmt::Write;
    match v {
        Value::Number(n) => {
            let x = n.as_f64().unwrap_or(f64::NAN);
            let _ = write!(out, "{:?},", super::rounded(x, KEY_DIGITS));
        }
        Value::Array(items) => {
            out.push('[');
            items.iter().for_each(|v| canonical(v, out));
            out.push(']');
        }
        Value::Object(m) => {
            let sorted: BTreeMap<&String, &Value> = m.iter().collect();
            out.push('{');
            for (k, v) in sorted {
                let _ = write!(out, "{k:?}:");
                canonical(v, out);
            }
            out.push('}');
        }
        other => {
            let _ = write!(out, "{other},");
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
