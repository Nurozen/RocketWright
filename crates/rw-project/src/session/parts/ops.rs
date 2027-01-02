//! The ops of `part_edit`, applied to a copy of a part's document. Whatever an
//! op names is looked up here: a feature by its name, a face by its label or by
//! a point on it, an item of a sketch by the id the caller gave it.

use std::collections::{BTreeMap, BTreeSet};

use rw_api::{PartCandidate, PartOp, PartSketchChange};
use rw_model::patch::valid_id;
use rw_part::diag::E_FIELD;
use rw_part::document::sketch::{ORIGIN, X_AXIS, Y_AXIS, id_prefix};
use rw_part::document::{
    Feature, FeatureKind, Param, PartDoc, QuantityKind, RefKind, Value as Number,
    appearance_from_json, feature_from_json, feature_to_json,
};
use serde_json::{Map, Value, json};

use super::Session;
use super::find::{Stop, Use, Wrong, feature, nearest, of_the_shape};
use super::sketch::give_way;

/// The lists of a sketch whose items have ids.
const LISTS: [&str; 4] = ["entities", "constraints", "dimensions", "shapes"];

/// A part while ops are applied to it.
#[derive(Debug, Default)]
pub(super) struct Draft {
    pub doc: PartDoc,
    /// What the caller's names became: a feature's name, `<feature>/<item>`.
    pub ids: BTreeMap<String, String>,
    pub moved: BTreeSet<String>,
    /// What each sketch tool did.
    pub sketches: Vec<PartSketchChange>,
}

impl Session {
    /// `ops` on the part `part`, whose document is `doc` (a new one is empty).
    /// The error says which op it is about.
    pub(super) fn apply_ops(
        &mut self,
        part: &str,
        doc: PartDoc,
        ops: &[PartOp],
    ) -> Result<Draft, (usize, Stop)> {
        let had: BTreeSet<String> = doc.params.keys().cloned().collect();
        let mut d = Draft {
            doc,
            ..Draft::default()
        };
        for (i, op) in ops.iter().enumerate() {
            self.apply_op(part, &mut d, op).map_err(|s| (i, s))?;
        }
        match unasked(&had, &d.doc, ops) {
            Some((i, wrong)) => Err((i, wrong.into())),
            None => Ok(d),
        }
    }

    fn apply_op(&mut self, part: &str, d: &mut Draft, op: &PartOp) -> Result<(), Stop> {
        match op {
            PartOp::CreatePart { name, description } => {
                d.doc.name.clone_from(name);
                d.doc.description = description.clone().unwrap_or_default();
            }
            PartOp::DescribePart { name, description } => {
                if let Some(n) = name {
                    d.doc.name.clone_from(n);
                }
                if let Some(t) = description {
                    d.doc.description.clone_from(t);
                }
            }
            PartOp::DeletePart {} | PartOp::AcceptRebuilt {} => {
                return Err(Wrong::new(
                    "this op is the only one of its call",
                    "send it in a call of its own",
                )
                .into());
            }
            PartOp::AddFeature {
                name,
                after,
                before,
                feature,
            } => self.add(part, d, name.as_deref(), (after, before), feature)?,
            PartOp::ChangeFeature { feature: f, set } => self.change(part, d, f, set)?,
            PartOp::MoveFeature {
                feature: f,
                after,
                before,
            } => {
                let from = feature(&d.doc, f)?;
                if after.is_none() && before.is_none() {
                    return Err(Wrong::new(
                        "the op does not say where to",
                        "give `after` or `before` a feature",
                    )
                    .into());
                }
                let to = place(&d.doc, after, before)?;
                let f = d.doc.features.remove(from);
                d.moved.insert(f.id.clone());
                d.doc.features.insert(to - usize::from(to > from), f);
            }
            PartOp::SuppressFeature {
                feature: f,
                suppressed,
            } => {
                let i = feature(&d.doc, f)?;
                d.doc.features[i].suppressed = *suppressed;
            }
            PartOp::DeleteFeature { feature: f } => {
                let i = feature(&d.doc, f)?;
                d.doc.features.remove(i);
            }
            PartOp::RenameFeature { feature: f, name } => {
                let i = feature(&d.doc, f)?;
                free(&d.doc, name, Some(i))?;
                d.doc.features[i].name.clone_from(name);
            }
            PartOp::SetParam {
                name,
                value,
                kind,
                description,
                add: _,
            } => set_param(
                &mut d.doc,
                name,
                value.as_ref(),
                kind.as_deref(),
                description.as_ref(),
            )?,
            PartOp::DeleteParam { name } => delete_param(&mut d.doc, name)?,
            PartOp::EditSketch {
                feature: f,
                entities,
                constraints,
                dimensions,
                shapes,
                remove,
                set,
            } => {
                let added = [entities, constraints, dimensions, shapes];
                self.draw(part, d, f, added, remove, set)?;
            }
            PartOp::SketchTool { feature: f, tool } => self.use_tool(part, d, f, tool)?,
            PartOp::SetAppearance { on, look } => self.paint(part, d, on, look)?,
        }
        Ok(())
    }

    fn add(
        &mut self,
        part: &str,
        d: &mut Draft,
        name: Option<&str>,
        (after, before): (&Option<String>, &Option<String>),
        given: &Map<String, Value>,
    ) -> Result<(), Stop> {
        let at = match (after, before) {
            (None, None) => d.doc.features.len(),
            _ => place(&d.doc, after, before)?,
        };
        let kind = (given.get("kind").and_then(Value::as_str)).and_then(FeatureKind::from_name);
        let name = match (name, kind) {
            (Some(n), _) => {
                free(&d.doc, n, None)?;
                n.to_owned()
            }
            (None, Some(k)) => d.doc.free_name(k.def().title),
            (None, None) => String::new(),
        };
        if given.contains_key("name") {
            return Err(Wrong::new(
                "the name of a feature is not one of its fields",
                "put `name` beside `feature`, in the op itself",
            )
            .into());
        }
        let id = d.doc.new_feature_id();
        let mut given = given.clone();
        let has = BTreeSet::new();
        renumber(d, &id, &mut given, &has)?;
        self.resolve_all(part, d, at, &mut given)?;
        let mut made = feature_from_json(&id, &name, &given.into()).map_err(|ds| Wrong::of(&ds))?;
        give_way(&mut made);
        d.doc.features.insert(at, made);
        d.ids.insert(name, id);
        Ok(())
    }

    fn change(
        &mut self,
        part: &str,
        d: &mut Draft,
        called: &str,
        set: &Map<String, Value>,
    ) -> Result<(), Stop> {
        let at = feature(&d.doc, called)?;
        let old = d.doc.features[at].clone();
        for (key, op) in [
            ("name", "rename_feature"),
            ("suppressed", "suppress_feature"),
        ] {
            if set.contains_key(key) {
                return Err(Wrong::new(
                    format!("`{key}` is not one of a feature's fields"),
                    format!("use the op {op}"),
                )
                .into());
            }
        }
        if set.get("kind").is_some_and(|k| *k != old.kind.name()) {
            return Err(Wrong::new(
                format!("`{}` is {}, and stays one", old.name, old.kind.name()),
                "delete it and add another feature in its place (`before` or `after`)",
            )
            .into());
        }
        let mut set = set.clone();
        let has: BTreeSet<String> = (old.sketch.iter().flat_map(|s| s.ids()))
            .map(str::to_owned)
            .collect();
        renumber(d, &old.id, &mut set, &has)?;
        self.resolve_all(part, d, at, &mut set)?;
        let mut whole = fields_of(&old);
        for (k, v) in &set {
            match v {
                Value::Null => whole.remove(k),
                v => whole.insert(k.clone(), v.clone()),
            };
        }
        let mut new = loop {
            let ds = match feature_from_json(&old.id, &old.name, &whole.clone().into()) {
                Ok(f) => break f,
                Err(ds) => ds,
            };
            // What the feature had for an option it no longer has goes with it.
            let left: Vec<&str> = (ds.iter().filter(|d| d.code == E_FIELD))
                .filter_map(|d| d.path.as_deref()?.strip_prefix('/'))
                .filter(|k| !set.contains_key(*k) && whole.contains_key(*k))
                .collect();
            if left.is_empty() {
                return Err(Wrong::of(&ds).into());
            }
            for k in left {
                whole.remove(k);
            }
        };
        give_way(&mut new);
        d.doc.features[at] = Feature {
            suppressed: old.suppressed,
            record: old.record,
            ..new
        };
        Ok(())
    }

    fn draw(
        &mut self,
        part: &str,
        d: &mut Draft,
        called: &str,
        added: [&Vec<Value>; 4],
        remove: &[String],
        set: &BTreeMap<String, Value>,
    ) -> Result<(), Stop> {
        let at = feature(&d.doc, called)?;
        let old = d.doc.features[at].clone();
        let Some(sketch) = &old.sketch else {
            return Err(Wrong::new(
                format!("`{}` is {}, not a sketch", old.name, old.kind.name()),
                "change its fields with the op change_feature",
            )
            .into());
        };
        let mut whole = fields_of(&old);
        let has: BTreeSet<String> = sketch.ids().map(str::to_owned).collect();

        let mut gone: BTreeSet<String> = BTreeSet::new();
        for id in remove {
            let id = drawn_id(d, &old.id, id);
            if !has.contains(&id) {
                return Err(no_item(&old, &id).into());
            }
            gone.insert(id);
        }
        let used = |v: &Value, list: &str| {
            (v.get(list).and_then(Value::as_array).into_iter().flatten())
                .filter_map(Value::as_str)
                .any(|id| gone.contains(base(id)))
        };
        for list in LISTS {
            let Some(Value::Array(items)) = whole.get_mut(list) else {
                continue;
            };
            // What is said of an item goes with it.
            items.retain(|v| {
                let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
                !gone.contains(id) && !used(v, "of") && !used(v, "members")
            });
        }

        let mut new: Map<String, Value> = (LISTS.iter().zip(added))
            .filter(|(_, items)| !items.is_empty())
            .map(|(list, items)| ((*list).to_owned(), items.clone().into()))
            .collect();
        let left: BTreeSet<String> = has.difference(&gone).cloned().collect();
        for v in new.values().filter_map(Value::as_array).flatten() {
            if let Some(id) = v.get("id").and_then(Value::as_str)
                && (has.contains(id) || left.contains(&drawn_id(d, &old.id, id)))
            {
                return Err(Wrong::new(
                    format!("`{}` has an item `{id}` already", old.name),
                    "give the new one another id, or leave the id out",
                )
                .into());
            }
        }
        renumber(d, &old.id, &mut new, &left)?;
        self.resolve_all(part, d, at, &mut new)?;
        for (list, items) in new {
            let (Some(Value::Array(all)), Value::Array(items)) =
                (Some(whole.entry(list).or_insert_with(|| json!([]))), items)
            else {
                continue;
            };
            all.extend(items);
        }

        for (called, value) in set {
            let id = drawn_id(d, &old.id, called);
            let all = whole.get_mut("dimensions").and_then(Value::as_array_mut);
            let found = (all.into_iter().flatten()).find(|v| {
                v["id"] == id.as_str() || (!called.is_empty() && v["name"] == called.as_str())
            });
            let Some(Value::Object(dim)) = found else {
                let mut wrong = Wrong::new(
                    format!("`{}` has no dimension `{called}`", old.name),
                    "name a dimension by its id or its name",
                );
                let all = sketch.dimensions.iter().map(|d| PartCandidate {
                    name: d.id.clone(),
                    label: match d.name.as_str() {
                        "" => d.kind.to_owned(),
                        n => n.to_owned(),
                    },
                });
                wrong.candidates = nearest(called, all.collect());
                return Err(wrong.into());
            };
            dim.remove("driven");
            dim.insert("value".to_owned(), value.clone());
        }

        let mut new =
            feature_from_json(&old.id, &old.name, &whole.into()).map_err(|ds| Wrong::of(&ds))?;
        give_way(&mut new);
        d.doc.features[at] = Feature {
            suppressed: old.suppressed,
            record: old.record,
            ..new
        };
        Ok(())
    }

    fn paint(
        &mut self,
        part: &str,
        d: &mut Draft,
        on: &[Value],
        look: &Map<String, Value>,
    ) -> Result<(), Stop> {
        let mut on: Value = on.to_vec().into();
        let end = d.doc.features.len();
        self.resolve(part, d, end, &mut on)?;
        let mut given = look.clone();
        given.insert("on".to_owned(), on);
        let new = appearance_from_json(&given.into()).map_err(|ds| Wrong::of(&ds))?;
        let on = new.on.clone();
        d.doc.paint(&on, (!look.is_empty()).then_some(new));
        Ok(())
    }

    /// The references in the fields of the feature at `at`.
    fn resolve_all(
        &mut self,
        part: &str,
        d: &Draft,
        at: usize,
        fields: &mut Map<String, Value>,
    ) -> Result<(), Stop> {
        for (key, v) in fields {
            self.resolve(part, d, at, v).map_err(|s| match s {
                Stop::Wrong(mut w) => {
                    for m in &mut w.messages {
                        *m = format!("{key}: {m}");
                    }
                    Stop::Wrong(w)
                }
                s => s,
            })?;
        }
        Ok(())
    }

    /// Puts names where `v` has labels, points and the caller's own ids. A
    /// reference is a table with the kind as its key, wherever it stands.
    fn resolve(&mut self, part: &str, d: &Draft, at: usize, v: &mut Value) -> Result<(), Stop> {
        let o = match v {
            Value::Array(items) => {
                for i in items {
                    self.resolve(part, d, at, i)?;
                }
                return Ok(());
            }
            Value::Object(o) => o,
            _ => return Ok(()),
        };
        let kind = o.keys().find_map(|k| RefKind::from_key(k));
        let Some(kind) = kind else {
            for v in o.values_mut() {
                self.resolve(part, d, at, v)?;
            }
            return Ok(());
        };
        if let Some(c) = o.get("component").and_then(Value::as_str) {
            // Of the rocket, which only the build looks at.
            return self.component(c).map_err(Stop::from);
        }
        let asked = o[kind.key()].clone();
        if of_the_shape(kind) {
            let found = self.find(part, &d.doc, at, kind, &asked, Use::Store)?;
            o.insert(kind.key().to_owned(), found.name.into());
            if !found.label.is_empty() {
                o.insert("label".to_owned(), found.label.into());
            }
            return Ok(());
        }
        let Some(name) = asked.as_str() else {
            return Err(Wrong::new(
                format!("{asked} does not name a {}", kind.key()),
                format!("give the {}", kind.names()),
            )
            .into());
        };
        let name = match kind {
            _ if kind.built_in().contains(&name) => name.to_owned(),
            RefKind::Part => {
                self.other_part(part, name)?;
                name.to_owned()
            }
            RefKind::SketchPoint | RefKind::SketchCurve => {
                let Some((sketch, item)) = name.rsplit_once('/') else {
                    return Err(Wrong::new(
                        format!("`{name}` does not say which sketch"),
                        format!("give {}", kind.names()),
                    )
                    .into());
                };
                let f = &d.doc.features[feature(&d.doc, sketch)?];
                let item = drawn_id(d, &f.id, item);
                if f.sketch.as_ref().is_some_and(|s| s.entity(&item).is_none()) {
                    return Err(no_item(f, &item).into());
                }
                format!("{}/{item}", f.id)
            }
            _ => d.doc.features[feature(&d.doc, name)?].id.clone(),
        };
        // The regions of a sketch are told by its curves.
        if kind == RefKind::Sketch
            && let Some(Value::Array(regions)) = o.get_mut("regions")
        {
            for r in regions.iter_mut().filter_map(Value::as_object_mut) {
                for list in ["outer", "holes"] {
                    if let Some(ids) = r.get_mut(list) {
                        each_text(ids, &mut |t| *t = drawn_id(d, &name, t));
                    }
                }
            }
        }
        o.insert(kind.key().to_owned(), name.into());
        Ok(())
    }

    fn component(&self, id: &str) -> Result<(), Wrong> {
        if self.model.components.iter().any(|c| c.id == id) {
            return Ok(());
        }
        let mut wrong = Wrong::new(
            format!("the rocket has no component `{id}`"),
            "give the component's id, as model_get lists it",
        );
        let all = self.model.components.iter().map(|c| PartCandidate {
            name: c.id.clone(),
            label: c.name.clone(),
        });
        wrong.candidates = nearest(id, all.collect());
        Err(wrong)
    }

    fn other_part(&self, part: &str, id: &str) -> Result<(), Wrong> {
        if id != part && (self.store.part(id).is_some() || self.store.body(id).is_some()) {
            return Ok(());
        }
        let mut wrong = Wrong::new(
            match id == part {
                true => format!("`{id}` is the part itself"),
                false => format!("the project has no part or imported body `{id}`"),
            },
            "give the id of another part or body; part_list lists them",
        );
        let others = self.store.parts().filter(|(o, _)| *o != part);
        let all = others.map(|(id, doc)| PartCandidate {
            name: id.to_owned(),
            label: doc.name.clone(),
        });
        let bodies = self.store.bodies().map(|(b, _)| PartCandidate {
            name: b.id.clone(),
            label: rw_part::bodies::path_of(&b.id),
        });
        let all = all.chain(bodies);
        wrong.candidates = nearest(id, all.collect());
        Err(wrong)
    }
}

/// Where a feature goes that comes after or before another.
pub(super) fn place(
    doc: &PartDoc,
    after: &Option<String>,
    before: &Option<String>,
) -> Result<usize, Wrong> {
    match (after, before) {
        (Some(_), Some(_)) => Err(Wrong::new(
            "`after` and `before` are both given",
            "give one of them",
        )),
        (Some(a), None) => Ok(feature(doc, a)? + 1),
        (None, Some(b)) => feature(doc, b),
        (None, None) => Ok(doc.features.len()),
    }
}

/// Refuses a name that another feature has.
fn free(doc: &PartDoc, name: &str, except: Option<usize>) -> Result<(), Wrong> {
    if name.trim().is_empty() {
        return Err(Wrong::new("the name is empty", "give a name"));
    }
    let taken = (doc.features.iter().enumerate())
        .any(|(i, f)| Some(i) != except && (f.name == name || f.id == name));
    if taken {
        return Err(Wrong::new(
            format!("another feature is called `{name}`"),
            format!("`{}` is free", doc.free_name(name)),
        ));
    }
    Ok(())
}

pub(super) fn fields_of(f: &Feature) -> Map<String, Value> {
    match feature_to_json(f) {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// `p3` of `p3.start`.
pub(super) fn base(id: &str) -> &str {
    id.split_once('.').map_or(id, |(b, _)| b)
}

/// The id of an item of the sketch `sketch` that the caller calls `id`, which
/// may be one of their own from this call. `id.start` stays that end.
pub(super) fn drawn_id(d: &Draft, sketch: &str, id: &str) -> String {
    let b = base(id);
    match d.ids.get(&format!("{sketch}/{b}")) {
        Some(new) => format!("{new}{}", &id[b.len()..]),
        None => id.to_owned(),
    }
}

pub(super) fn no_item(f: &Feature, id: &str) -> Wrong {
    let mut wrong = Wrong::new(
        format!("the sketch `{}` has no `{id}`", f.name),
        "give the id of one of its items; part_get lists them",
    );
    let items = f.sketch.iter().flat_map(|s| &s.entities);
    let all = items.map(|e| PartCandidate {
        name: e.id.clone(),
        label: e.geometry.kind().to_owned(),
    });
    wrong.candidates = nearest(id, all.collect());
    wrong
}

pub(super) fn each_text(v: &mut Value, f: &mut dyn FnMut(&mut String)) {
    match v {
        Value::String(t) => f(t),
        Value::Array(items) => items.iter_mut().for_each(|v| each_text(v, f)),
        _ => {}
    }
}

/// Gives the items of a sketch their ids. One the sketch `has` keeps its own;
/// any other id is the caller's, and stands for the new one from here on.
fn renumber(
    d: &mut Draft,
    sketch: &str,
    fields: &mut Map<String, Value>,
    has: &BTreeSet<String>,
) -> Result<(), Wrong> {
    let mut seen = BTreeSet::new();
    let mut fresh = Vec::new();
    for list in LISTS {
        let Some(Value::Array(items)) = fields.get_mut(list) else {
            continue;
        };
        for item in items.iter_mut().filter_map(Value::as_object_mut) {
            let own = item.get("id").and_then(Value::as_str).map(str::to_owned);
            if let Some(own) = &own {
                if own.is_empty() || own.contains(['.', '/']) || built_in(own) {
                    return Err(Wrong::new(
                        format!("`{own}` cannot be the id of an item"),
                        "use letters, digits and `_`",
                    ));
                }
                // As a reference to it is read, also when another item has got
                // what the caller calls this one as its id.
                let real = drawn_id(d, sketch, own);
                let kept = has.contains(&real);
                let id = if kept { &real } else { own };
                if !seen.insert((kept, id.clone())) {
                    return Err(Wrong::new(
                        format!("two items have the id `{own}`"),
                        "give one of them another id",
                    ));
                }
                if kept {
                    item.insert("id".to_owned(), real.into());
                    continue;
                }
            }
            let ty = item.get("type").and_then(Value::as_str).unwrap_or_default();
            let id = d.doc.take_id(id_prefix(list, ty));
            item.insert("id".to_owned(), id.clone().into());
            if let Some(own) = own {
                fresh.push((format!("{sketch}/{own}"), id));
            }
        }
    }
    d.ids.extend(fresh);
    for list in LISTS {
        let Some(Value::Array(items)) = fields.get_mut(list) else {
            continue;
        };
        for item in items.iter_mut().filter_map(Value::as_object_mut) {
            for key in [
                "start", "end", "center", "major", "at", "through", "of", "members",
            ] {
                if let Some(v) = item.get_mut(key) {
                    each_text(v, &mut |t| *t = drawn_id(d, sketch, t));
                }
            }
        }
    }
    Ok(())
}

fn built_in(id: &str) -> bool {
    matches!(id, ORIGIN | X_AXIS | Y_AXIS)
}

fn set_param(
    doc: &mut PartDoc,
    name: &str,
    value: Option<&Value>,
    kind: Option<&str>,
    description: Option<&String>,
) -> Result<(), Wrong> {
    if !valid_id(name) {
        return Err(Wrong::new(
            format!("`{name}` is not a name a parameter can have"),
            "use lower-case letters, digits and `_`, starting with a letter",
        ));
    }
    let old = doc.params.get(name);
    let text = match (value, old) {
        (Some(Value::String(t)), _) => t.clone(),
        (Some(Value::Number(n)), _) => n.to_string(),
        (Some(v), _) => {
            return Err(Wrong::new(
                format!("{v} is not a value"),
                "write it with its unit, such as \"54 mm\", as a number, or as an expression such as \"= params.width / 2\"",
            ));
        }
        (None, Some(p)) => p.value.to_string(),
        (None, None) => {
            return Err(Wrong::new(
                format!("the part has no parameter `{name}`, and the op gives no value"),
                "give `value` to add it",
            ));
        }
    };
    let kind = match (kind, old) {
        (Some(k), _) => QuantityKind::from_name(k).ok_or_else(|| {
            Wrong::new(
                format!("`{k}` is not a kind of parameter"),
                "the kinds are length, angle, count and ratio",
            )
        })?,
        (None, Some(p)) => p.kind,
        (None, None) => {
            let fits = [QuantityKind::Length, QuantityKind::Angle]
                .into_iter()
                .filter(|k| Number::parse(&text, *k).is_ok_and(|v| v.expr().is_none()));
            // A bare zero is a length and an angle.
            match fits.collect::<Vec<_>>()[..] {
                [k] => k,
                _ => {
                    return Err(Wrong::new(
                        format!(
                            "the part has no parameter `{name}` yet, and `{text}` does not tell what `{name}` measures"
                        ),
                        "to add it, give `kind`: length, angle, count or ratio",
                    ));
                }
            }
        }
    };
    let value = Number::parse(&text, kind).map_err(|e| Wrong::new(e.message, e.hint))?;
    let description = (description.cloned())
        .or_else(|| old.map(|p| p.description.clone()))
        .unwrap_or_default();
    doc.params.insert(
        name.to_owned(),
        Param {
            value,
            kind,
            description,
        },
    );
    Ok(())
}

/// The first op that adds a parameter nothing uses, and does not say that it
/// means to: a name that is misspelt would otherwise be taken for a new one,
/// and the part would stay as it was.
fn unasked(had: &BTreeSet<String>, doc: &PartDoc, ops: &[PartOp]) -> Option<(usize, Wrong)> {
    let (i, name) = ops.iter().enumerate().find_map(|(i, op)| match op {
        PartOp::SetParam {
            name, add: false, ..
        } if !had.contains(name)
            && doc.params.contains_key(name)
            && param_users(doc, name).is_empty() =>
        {
            Some((i, name))
        }
        _ => None,
    })?;
    let mut wrong = Wrong::new(
        format!("the part has no parameter `{name}`, and nothing in this call uses it"),
        format!(
            "{}; to add a parameter, have a dimension or a field follow it in the same call (`\"= params.{name}\"`), or say `\"add\": true`",
            match had.is_empty() {
                true => "the part has no parameters".to_owned(),
                false => {
                    let all: Vec<String> = had.iter().map(|n| format!("`{n}`")).collect();
                    format!("its parameters are {}", all.join(", "))
                }
            }
        ),
    );
    let there = doc.params.iter().filter(|(k, _)| had.contains(*k));
    let there = there.map(|(k, p)| PartCandidate {
        name: k.clone(),
        label: p.description.clone(),
    });
    wrong.candidates = nearest(name, there.collect());
    Some((i, wrong))
}

/// What in `doc` has an expression with the parameter `name` in it, in words.
fn param_users(doc: &PartDoc, name: &str) -> BTreeSet<String> {
    let asked = format!("params.{name}");
    (doc.values().into_iter())
        .filter(|(at, _, v)| v.refs().contains(&asked) && *at != format!("/params/{name}/value"))
        .map(|(at, _, _)| place_in_words(doc, &at))
        .collect()
}

fn delete_param(doc: &mut PartDoc, name: &str) -> Result<(), Wrong> {
    if !doc.params.contains_key(name) {
        let mut wrong = Wrong::new(
            format!("the part has no parameter `{name}`"),
            "name one of its parameters",
        );
        let all = doc.params.iter().map(|(k, p)| PartCandidate {
            name: k.clone(),
            label: p.description.clone(),
        });
        wrong.candidates = nearest(name, all.collect());
        return Err(wrong);
    }
    let users = param_users(doc, name);
    if !users.is_empty() {
        let users: Vec<&str> = users.iter().map(String::as_str).collect();
        return Err(Wrong::new(
            format!("`{name}` is used by {}", users.join(", ")),
            "give those another value first, in the same call",
        ));
    }
    doc.params.remove(name);
    Ok(())
}

/// `` `Shell` `` for `/features/2/distance`.
fn place_in_words(doc: &PartDoc, at: &str) -> String {
    let mut parts = at.trim_start_matches('/').split('/');
    match (parts.next(), parts.next()) {
        (Some("features"), Some(i)) => (i.parse().ok())
            .and_then(|i: usize| doc.features.get(i))
            .map_or_else(|| at.to_owned(), |f| format!("`{}`", f.name)),
        (Some("params"), Some(p)) => format!("the parameter `{p}`"),
        _ => at.to_owned(),
    }
}
