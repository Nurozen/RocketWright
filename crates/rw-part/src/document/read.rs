//! Text to document, with every mistake found named and located.

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

use rw_model::diag::{self as model_diag, Diagnostic};
use serde_json::{Map, Value as Json};

use super::def::{FeatureKind, FieldDef, FieldType, Limit, RefKind};
use super::sketch::{
    ALIGN, ALONG, CONSTRAINTS, Constraint, DIMENSIONS, Dimension, ENTITIES, Entity, Geometry,
    KindDef, PROJECTED, RuleDef, SHAPES, Shape,
};
use super::tree::{Entry, Node, Note, Val, from_toml};
use super::value::{QuantityKind, Value};
use super::{
    Appearance, Comments, FORMAT, Feature, FieldValue, Param, PartDoc, Pick, Profiles, Reference,
    Region, SIDES, Sketch, id_of, is_item_id,
};
use crate::diag::{self, placed};

// ---- entry points ---------------------------------------------------------------

/// Reads the part document at the project-relative `path`. Every mistake is
/// reported with its place, not only the first.
pub fn parse(path: &str, text: &str) -> Result<PartDoc, Vec<Diagnostic>> {
    read(path, text).map(|(doc, _)| doc)
}

/// Everything wrong with the text of a part document: what stops it from
/// being read, or what [`PartDoc::check`] finds, each with its line.
#[must_use]
pub fn validate(path: &str, text: &str) -> Vec<Diagnostic> {
    match read(path, text) {
        Err(ds) => ds,
        Ok((doc, tree)) => doc
            .check()
            .into_iter()
            .map(|d| {
                let span = d.path.as_deref().and_then(|p| tree.nearest(p).span.clone());
                placed(d, path, text, span)
            })
            .collect(),
    }
}

fn read(path: &str, text: &str) -> Result<(PartDoc, Node), Vec<Diagnostic>> {
    let tree = from_toml(text).map_err(|e| {
        let d = Diagnostic::new(model_diag::E_PARSE, None, e.message().to_string())
            .with_hint("fix the TOML syntax; `rw fmt` rewrites a valid file canonically");
        vec![placed(d, path, text, e.span())]
    })?;
    let mut cx = Cx::default();
    if id_of(path).is_none() {
        cx.report(
            diag::E_ID,
            "",
            None,
            format!("`{path}` is not a name a part document can have"),
            "name it parts/<id>.part.toml, the id in lower-case letters, digits and `_`, starting with a letter",
        );
    }
    let doc = document(&mut cx, &tree);
    if cx.found.is_empty() {
        Ok((doc, tree))
    } else {
        Err(cx
            .found
            .into_iter()
            .map(|(d, span)| placed(d, path, text, span))
            .collect())
    }
}

/// Reads one feature from the form an edit gives it in: a `kind` and its
/// fields, as in a document but without an id. `id` and `name` are given by
/// whoever applies the edit; a `name` in the JSON is refused, so that there is
/// one place to say it.
pub fn feature_from_json(id: &str, name: &str, json: &Json) -> Result<Feature, Vec<Diagnostic>> {
    let node = Node::from_json(json);
    let mut cx = Cx::default();
    let feature = match &node.val {
        Val::Table(_) => {
            let mut t = Fields::of(&mut cx, &node, "", "").unwrap_or_default();
            feature_body(&mut cx, &mut t, id.to_owned(), name.to_owned())
        }
        _ => {
            cx.wrong_type("", &node, "a table with a `kind`");
            None
        }
    };
    match feature {
        Some(f) if cx.found.is_empty() => Ok(f),
        _ => Err(cx.found.into_iter().map(|(d, _)| d).collect()),
    }
}

/// Reads a look in the form an edit gives it in, as in a document.
pub fn appearance_from_json(json: &Json) -> Result<Appearance, Vec<Diagnostic>> {
    let node = Node::from_json(json);
    let mut cx = Cx::default();
    match appearance(&mut cx, &node, "") {
        Some(a) if cx.found.is_empty() => Ok(a),
        _ => Err(cx.found.into_iter().map(|(d, _)| d).collect()),
    }
}

// ---- reading a tree --------------------------------------------------------------

#[derive(Default)]
struct Cx {
    found: Vec<(Diagnostic, Option<Range<usize>>)>,
    comments: Comments,
}

impl Cx {
    fn report(
        &mut self,
        code: &str,
        ptr: &str,
        span: Option<Range<usize>>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) {
        self.found
            .push((diag::error(code, ptr, message, hint), span));
    }

    fn wrong_type(&mut self, ptr: &str, node: &Node, want: &str) {
        self.report(
            model_diag::E_SCHEMA,
            ptr,
            node.span.clone(),
            format!("expected {want}, found {}", node.what()),
            format!("write {want}"),
        );
    }

    /// A table in a field is met twice, as the field and as the table.
    fn keep(&mut self, place: String, note: &Note) {
        if !note.is_empty() && self.comments.get(&place) != Some(note) {
            self.comments.entry(place).or_default().join(note.clone());
        }
    }
}

/// The fields of one table, each taken once; what is left over is reported.
#[derive(Default)]
struct Fields<'n> {
    ptr: String,
    /// Where comments beside its fields are kept: `ptr` with ids for numbers.
    place: String,
    entries: &'n [Entry],
    span: Option<Range<usize>>,
    taken: Vec<&'n str>,
    /// Every name asked for, to suggest one for a misspelt field.
    known: Vec<&'static str>,
}

impl<'n> Fields<'n> {
    fn of(cx: &mut Cx, node: &'n Node, ptr: &str, place: &str) -> Option<Fields<'n>> {
        let Val::Table(entries) = &node.val else {
            cx.wrong_type(ptr, node, "a table");
            return None;
        };
        cx.keep(place.to_owned(), &node.note);
        Some(Fields {
            ptr: ptr.to_owned(),
            place: place.to_owned(),
            entries,
            span: node.span.clone(),
            taken: Vec::new(),
            known: Vec::new(),
        })
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.ptr)
    }

    fn take(&mut self, cx: &mut Cx, name: &'static str) -> Option<&'n Node> {
        self.known.push(name);
        let e = self.entries.iter().find(|e| e.key == name)?;
        self.taken.push(&e.key);
        cx.keep(format!("{}/{name}", self.place), &e.node.note);
        Some(&e.node)
    }

    fn need(&mut self, cx: &mut Cx, name: &'static str, what: &str) -> Option<&'n Node> {
        let n = self.take(cx, name);
        if n.is_none() {
            cx.report(
                model_diag::E_SCHEMA,
                &self.at(name),
                self.span.clone(),
                format!("missing field `{name}`"),
                what,
            );
        }
        n
    }

    fn text(&mut self, cx: &mut Cx, name: &'static str) -> Option<String> {
        let n = self.take(cx, name)?;
        match &n.val {
            Val::Text(s) => Some(s.clone()),
            _ => {
                cx.wrong_type(&self.at(name), n, "text");
                None
            }
        }
    }

    fn need_text(&mut self, cx: &mut Cx, name: &'static str, what: &str) -> Option<String> {
        let had = cx.found.len();
        let t = self.text(cx, name);
        if t.is_none() && cx.found.len() == had {
            self.need(cx, name, what);
        }
        t
    }

    fn flag(&mut self, cx: &mut Cx, name: &'static str) -> bool {
        match self.take(cx, name).map(|n| (n, &n.val)) {
            None => false,
            Some((_, Val::Bool(b))) => *b,
            Some((n, _)) => {
                cx.wrong_type(&self.at(name), n, "true or false");
                false
            }
        }
    }

    fn number(&mut self, cx: &mut Cx, name: &'static str) -> Option<f64> {
        let n = self.take(cx, name)?;
        let x = n.val.as_number();
        if x.is_none() {
            cx.wrong_type(&self.at(name), n, "a number");
        }
        x
    }

    /// One of `options`; `None` when it is absent or wrong.
    fn option(
        &mut self,
        cx: &mut Cx,
        name: &'static str,
        options: &[&'static str],
    ) -> Option<&'static str> {
        let n = self.take(cx, name)?;
        let ptr = self.at(name);
        option(cx, n, &ptr, options)
    }

    fn list(&mut self, cx: &mut Cx, name: &'static str) -> &'n [Node] {
        match self.take(cx, name).map(|n| (n, &n.val)) {
            None => &[],
            Some((_, Val::List(items))) => items,
            Some((n, _)) => {
                cx.wrong_type(&self.at(name), n, "a list");
                &[]
            }
        }
    }

    /// A list of ids.
    fn ids(&mut self, cx: &mut Cx, name: &'static str) -> Vec<String> {
        let ptr = self.at(name);
        let items = self.list(cx, name);
        texts(cx, items, &ptr, "the id of a sketch item")
    }

    /// Reports the fields nobody asked for. `because` says more about one
    /// that exists elsewhere.
    fn finish(self, cx: &mut Cx, because: impl Fn(&str) -> Option<String>) {
        for e in self.entries {
            if self.taken.contains(&e.key.as_str()) {
                continue;
            }
            let (message, hint) = match because(&e.key) {
                Some(why) => (
                    format!("`{}` does not apply here: {why}", e.key),
                    "remove it".into(),
                ),
                None => (
                    format!("`{}` is not a field here", e.key),
                    match closest(&e.key, &self.known) {
                        Some(k) => format!("did you mean `{k}`?"),
                        None => format!("the fields are {}", listed(&self.known)),
                    },
                ),
            };
            cx.report(
                diag::E_FIELD,
                &format!("{}/{}", self.ptr, escape(&e.key)),
                e.key_span.clone(),
                message,
                hint,
            );
        }
    }
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn listed(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("`{n}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The name in `known` a misspelt one most likely means.
fn closest<'a>(name: &str, known: &[&'a str]) -> Option<&'a str> {
    known
        .iter()
        .map(|k| (distance(name, k), *k))
        .min()
        .filter(|(d, k)| *d <= 2.min(k.len() / 2))
        .map(|(_, k)| k)
}

/// How many letters to add, drop or change to turn one word into the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let change = diagonal + usize::from(ca != *cb);
            diagonal = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

fn option(cx: &mut Cx, n: &Node, ptr: &str, options: &[&'static str]) -> Option<&'static str> {
    let Val::Text(s) = &n.val else {
        cx.wrong_type(ptr, n, &format!("one of {}", listed(options)));
        return None;
    };
    let known = options.iter().copied().find(|o| o == s);
    if known.is_none() {
        cx.report(
            diag::E_KIND,
            ptr,
            n.span.clone(),
            format!("`{s}` is not one of {}", listed(options)),
            match closest(s, options) {
                Some(k) => format!("did you mean `{k}`?"),
                None => "use one of those".to_owned(),
            },
        );
    }
    known
}

fn texts(cx: &mut Cx, items: &[Node], ptr: &str, want: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, n) in items.iter().enumerate() {
        match &n.val {
            Val::Text(s) => out.push(s.clone()),
            _ => cx.wrong_type(&format!("{ptr}/{i}"), n, want),
        }
    }
    out
}

fn names<T>(defs: &'static [T], name: impl Fn(&T) -> &'static str) -> Vec<&'static str> {
    defs.iter().map(name).collect()
}

fn kind_names(defs: &'static [KindDef]) -> Vec<&'static str> {
    names(defs, |d| d.name)
}

fn rule_names(defs: &'static [RuleDef]) -> Vec<&'static str> {
    names(defs, |d| d.name)
}

fn nothing_more(_: &str) -> Option<String> {
    None
}

fn quantity(cx: &mut Cx, n: &Node, ptr: &str, kind: QuantityKind) -> Option<Value> {
    let read = match &n.val {
        Val::Text(t) => Value::parse(t, kind),
        v => match v.as_number() {
            Some(x) => Value::number(x, kind),
            None => {
                cx.wrong_type(ptr, n, "a number with its unit, or an expression");
                return None;
            }
        },
    };
    read.map_err(|e| cx.report(e.code, ptr, n.span.clone(), e.message, e.hint))
        .ok()
}

fn color(cx: &mut Cx, t: &mut Fields<'_>, name: &'static str) -> Option<String> {
    let c = t.text(cx, name)?;
    let ok = c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit());
    if !ok {
        let span = t
            .entries
            .iter()
            .find(|e| e.key == name)
            .and_then(|e| e.node.span.clone());
        cx.report(
            model_diag::E_APPEARANCE,
            &t.at(name),
            span,
            format!("`{c}` is not a colour"),
            "write it as #rrggbb, such as \"#e8e4d8\"",
        );
    }
    Some(c.to_ascii_lowercase())
}

// ---- the document -------------------------------------------------------------------

fn document(cx: &mut Cx, tree: &Node) -> PartDoc {
    let mut doc = PartDoc::default();
    let Some(mut t) = Fields::of(cx, tree, "", "") else {
        return doc;
    };
    let format = t.take(cx, "format");
    if format.is_none_or(|n| n.val != Val::Int(i64::from(FORMAT))) {
        cx.report(
            diag::E_FORMAT,
            "/format",
            format.map_or(t.span.clone(), |n| n.span.clone()),
            match format.map(|n| &n.val) {
                None => "missing field `format`".to_owned(),
                Some(v) => format!(
                    "format {} is not one this version reads",
                    super::tree::inline(v)
                ),
            },
            format!(
                "write `format = {FORMAT}`; a file with a higher number needs a newer RocketWright"
            ),
        );
        if format.is_some() {
            // Whatever else it says is not ours to judge.
            return doc;
        }
    }
    doc.name = t
        .need_text(
            cx,
            "name",
            "give the part a name, such as `name = \"Electronics sled\"`",
        )
        .unwrap_or_default();
    doc.description = t.text(cx, "description").unwrap_or_default();
    let next = t.number(cx, "next_id").unwrap_or(0.0);
    if let Some(n) = t.take(cx, "params") {
        params(cx, n, &mut doc.params);
    }
    let features = t.list(cx, "features");
    for (i, n) in features.iter().enumerate() {
        doc.features
            .extend(feature(cx, n, &format!("/features/{i}")));
    }
    unique(cx, features, "/features", "id", "features");
    unique(cx, features, "/features", "name", "features");
    for (i, n) in t.list(cx, "appearances").iter().enumerate() {
        let ptr = format!("/appearances/{i}");
        doc.appearances.extend(appearance(cx, n, &ptr));
    }
    t.finish(cx, nothing_more);

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )] // clamped
    {
        doc.next_id = next.clamp(1.0, super::MAX_ID as f64) as u64;
    }
    // A hand edit may have used a number without counting it.
    doc.count_ids();
    doc.comments = std::mem::take(&mut cx.comments);
    doc
}

/// Reports items of `list` that share the text of `field` with an earlier one.
fn unique(cx: &mut Cx, list: &[Node], ptr: &str, field: &str, of: &str) {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, n) in list.iter().enumerate() {
        let Val::Table(entries) = &n.val else {
            continue;
        };
        let Some(Entry { node, .. }) = entries.iter().find(|e| e.key == field) else {
            continue;
        };
        let Val::Text(s) = &node.val else { continue };
        if s.is_empty() {
            continue;
        }
        if let Some(first) = seen.get(s.as_str()) {
            cx.report(
                diag::E_DUPLICATE,
                &format!("{ptr}/{i}/{field}"),
                node.span.clone(),
                format!("two {of} have the {field} `{s}` (the other is {ptr}/{first})"),
                format!("give one of them another {field}"),
            );
        } else {
            seen.insert(s, i);
        }
    }
}

fn params(cx: &mut Cx, n: &Node, out: &mut BTreeMap<String, Param>) {
    let Val::Table(entries) = &n.val else {
        cx.wrong_type("/params", n, "a table for each parameter");
        return;
    };
    for e in entries {
        let ptr = format!("/params/{}", escape(&e.key));
        if !rw_model::patch::valid_id(&e.key) {
            cx.report(
                diag::E_ID,
                &ptr,
                e.key_span.clone(),
                format!("`{}` is not a name a parameter can have", e.key),
                "use lower-case letters, digits and `_`, starting with a letter",
            );
        }
        let Some(mut t) = Fields::of(cx, &e.node, &ptr, &ptr) else {
            continue;
        };
        let kinds = names(&QuantityKind::ALL, |k| k.name());
        let kind = match t.need(
            cx,
            "kind",
            &format!("say what it measures: one of {}", listed(&kinds)),
        ) {
            Some(n) => option(cx, n, &t.at("kind"), &kinds).and_then(QuantityKind::from_name),
            None => None,
        };
        let value = t.need(cx, "value", "give it a value, such as `value = \"150 mm\"`");
        // Without a kind there is nothing to judge the value by.
        let value = match (value, kind) {
            (Some(n), Some(k)) => quantity(cx, n, &t.at("value"), k),
            _ => None,
        };
        let description = t.text(cx, "description").unwrap_or_default();
        t.finish(cx, nothing_more);
        if let (Some(value), Some(kind)) = (value, kind) {
            out.insert(
                e.key.clone(),
                Param {
                    value,
                    kind,
                    description,
                },
            );
        }
    }
}

/// The id of a feature or sketch item.
fn item_id(cx: &mut Cx, t: &mut Fields<'_>, example: &str) -> Option<String> {
    let hint = format!(
        "ids are lower-case letters and a number, such as `{example}`; use the document's `next_id` as the number and raise it by one"
    );
    let id = t.need_text(cx, "id", &hint)?;
    if !is_item_id(&id) {
        let span = t
            .entries
            .iter()
            .find(|e| e.key == "id")
            .and_then(|e| e.node.span.clone());
        cx.report(
            diag::E_ID,
            &t.at("id"),
            span,
            format!("`{id}` is not an id"),
            hint,
        );
    }
    Some(id)
}

/// Where comments of a list's item are kept: by its id, or by what it points
/// at, so that they stay with it when others come and go.
pub(super) fn place_of(list: &str, n: &Node, i: usize) -> String {
    let text = |is: &dyn Fn(&str) -> bool| {
        let Val::Table(entries) = &n.val else {
            return None;
        };
        entries.iter().find_map(|e| match &e.node.val {
            Val::Text(t) if is(&e.key) => Some((e.key.as_str(), t)),
            _ => None,
        })
    };
    if let Some((_, id)) = text(&|k| k == "id") {
        return format!("{list}/{id}");
    }
    match text(&|k| RefKind::from_key(k).is_some()) {
        Some((kind, name)) => format!("{list}/{kind} {name}"),
        None => format!("{list}/{i}"),
    }
}

fn feature(cx: &mut Cx, n: &Node, ptr: &str) -> Option<Feature> {
    let i = ptr
        .rsplit('/')
        .next()
        .and_then(|i| i.parse().ok())
        .unwrap_or(0);
    let mut t = Fields::of(cx, n, ptr, &place_of("/features", n, i))?;
    let id = item_id(cx, &mut t, "f3");
    let name = t.need_text(
        cx,
        "name",
        "give the feature a name, such as `name = \"Plate\"`",
    );
    if name.as_ref().is_some_and(|n| n.trim().is_empty()) {
        cx.report(
            model_diag::E_SCHEMA,
            &t.at("name"),
            t.span.clone(),
            "a feature's name is empty",
            "give the feature a name, such as `name = \"Plate\"`",
        );
    }
    let suppressed = t.flag(cx, "suppressed");
    let record = t.take(cx, "record").and_then(|r| match r.to_json() {
        Json::Object(m) if storable(r) => Some(m),
        _ => {
            cx.wrong_type(
                &t.at("record"),
                r,
                "a table of text, numbers, switches and lists",
            );
            None
        }
    });
    let mut f = feature_body(cx, &mut t, id.unwrap_or_default(), name.unwrap_or_default())?;
    f.suppressed = suppressed;
    f.record = record.filter(|m: &Map<String, Json>| !m.is_empty());
    Some(f)
}

/// Whether a record holds only what TOML and JSON both can.
fn storable(n: &Node) -> bool {
    match &n.val {
        Val::Text(_) | Val::Int(_) | Val::Bool(_) => true,
        Val::Number(x) => x.is_finite(),
        Val::List(items) => items.iter().all(storable),
        Val::Table(entries) => entries.iter().all(|e| storable(&e.node)),
        Val::Other(_) => false,
    }
}

/// The kind of a feature and the fields its definition gives it.
fn feature_body(cx: &mut Cx, t: &mut Fields<'_>, id: String, name: String) -> Option<Feature> {
    let kinds = names(FeatureKind::ALL, |k| k.name());
    let what = format!("say what it is: one of {}", listed(&kinds));
    let n = t.need(cx, "kind", &what)?;
    let kind = FeatureKind::from_name(option(cx, n, &t.at("kind"), &kinds)?)?;
    let mut f = Feature {
        id,
        name,
        kind,
        suppressed: false,
        fields: BTreeMap::new(),
        sketch: None,
        record: None,
    };
    // Fields that are there but that another field rules out, or whose
    // presence depends on one that could not be read.
    let mut ruled_out: Vec<(&'static str, String)> = Vec::new();
    for d in kind.def().fields {
        if !f.applies(d) {
            ruled_out.push((d.name, conditions(d)));
            continue;
        }
        let had = cx.found.len();
        let value = match t.take(cx, d.name) {
            Some(n) => field(cx, n, d, &t.at(d.name), &format!("{}/{}", t.place, d.name)),
            None => d.default.map(FieldValue::from),
        };
        match value {
            Some(v) => {
                f.fields.insert(d.name, v);
            }
            None if cx.found.len() == had => {
                t.need(cx, d.name, d.summary);
            }
            None => {}
        }
    }
    if kind == FeatureKind::Sketch {
        f.sketch = Some(sketch(cx, t));
    }
    // One mistake is enough: what depends on a field that could not be read
    // is not judged.
    for (name, _) in &ruled_out {
        let d = kind.def().field(name);
        if d.is_some_and(|d| d.when.iter().any(|w| !f.fields.contains_key(w.field)))
            && let Some(e) = t.entries.iter().find(|e| e.key == *name)
            && controller_failed(cx, t, d)
        {
            t.taken.push(&e.key);
        }
    }
    let t = std::mem::take(t);
    t.finish(cx, |key| {
        ruled_out
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, why)| why.clone())
    });
    Some(f)
}

/// Whether a field that `d` depends on was reported.
fn controller_failed(cx: &Cx, t: &Fields<'_>, d: Option<&FieldDef>) -> bool {
    d.is_some_and(|d| {
        d.when.iter().any(|w| {
            let ptr = t.at(w.field);
            cx.found.iter().any(|(f, _)| {
                f.path
                    .as_deref()
                    .is_some_and(|p| p == ptr || p.starts_with(&format!("{ptr}/")))
            })
        })
    })
}

/// When a field exists, in words.
pub(super) fn conditions(d: &FieldDef) -> String {
    let parts: Vec<String> = d
        .when
        .iter()
        .map(|w| format!("only when `{}` is {}", w.field, w.is.join(" or ")))
        .collect();
    parts.join(", and ")
}

fn field(cx: &mut Cx, n: &Node, d: &FieldDef, ptr: &str, place: &str) -> Option<FieldValue> {
    match d.ty {
        FieldType::Quantity { quantity: kind } => {
            quantity(cx, n, ptr, kind).map(FieldValue::Quantity)
        }
        FieldType::Boolean => match n.val {
            Val::Bool(b) => Some(FieldValue::Boolean(b)),
            _ => {
                cx.wrong_type(ptr, n, "true or false");
                None
            }
        },
        FieldType::Text => match &n.val {
            Val::Text(s) => Some(FieldValue::Text(s.clone())),
            _ => {
                cx.wrong_type(ptr, n, "text");
                None
            }
        },
        FieldType::Choice { options } => {
            let options: Vec<&'static str> = options.iter().map(|o| o.name).collect();
            option(cx, n, ptr, &options).map(FieldValue::Choice)
        }
        FieldType::Reference {
            of, max: Some(1), ..
        } => reference(cx, n, ptr, place, of).map(|r| FieldValue::References(vec![r])),
        FieldType::Reference { of, min, max } => {
            let Val::List(items) = &n.val else {
                cx.wrong_type(ptr, n, "a list of references");
                return None;
            };
            let had = cx.found.len();
            let mut out = Vec::new();
            for (i, n) in items.iter().enumerate() {
                let (ptr, place) = (format!("{ptr}/{i}"), place_of(place, n, i));
                out.extend(reference(cx, n, &ptr, &place, of));
            }
            let len = items.len();
            if len < min as usize || max.is_some_and(|m| len > m as usize) {
                let want = match max {
                    Some(m) if m == min => format!("{min}"),
                    Some(m) => format!("{min} to {m}"),
                    None => format!("at least {min}"),
                };
                cx.report(
                    model_diag::E_SCHEMA,
                    ptr,
                    n.span.clone(),
                    format!("`{}` needs {want} reference(s) and has {len}", d.name),
                    d.summary,
                );
            }
            (cx.found.len() == had).then_some(FieldValue::References(out))
        }
        FieldType::Profiles => profiles(cx, n, ptr, place).map(FieldValue::Profiles),
    }
}

/// A reference: `{ <kind> = "<name>", label = "..." }`.
fn reference(cx: &mut Cx, n: &Node, ptr: &str, place: &str, of: &[RefKind]) -> Option<Reference> {
    // Only a sketch can take an edge from elsewhere in the rocket. There
    // `component` says where the edge is.
    let on_component = of == PROJECTED;
    let wanted: Vec<&str> = of.iter().map(|k| k.key()).collect();
    let form = format!(
        "write it as {{ {} = \"...\", label = \"...\" }}",
        wanted.first().unwrap_or(&"face")
    );
    let Val::Table(entries) = &n.val else {
        cx.report(
            model_diag::E_SCHEMA,
            ptr,
            n.span.clone(),
            format!("expected a reference, found {}", n.what()),
            form,
        );
        return None;
    };
    let mut t = Fields::of(cx, n, ptr, place)?;
    let kinds: Vec<(&Entry, RefKind)> = entries
        .iter()
        .filter(|e| !(on_component && e.key == RefKind::Component.key()))
        .filter_map(|e| RefKind::from_key(&e.key).map(|k| (e, k)))
        .collect();
    let [(entry, kind)] = kinds[..] else {
        cx.report(
            model_diag::E_SCHEMA,
            ptr,
            n.span.clone(),
            if kinds.is_empty() {
                format!(
                    "the reference names nothing; it can be one of {}",
                    listed(&wanted)
                )
            } else {
                "the reference names more than one thing".to_owned()
            },
            form,
        );
        return None;
    };
    let name = t.text(cx, kind.key())?;
    let label = t.text(cx, "label").unwrap_or_default();
    let component = if on_component {
        t.text(cx, "component")
    } else {
        None
    };
    t.finish(cx, nothing_more);
    if !of.contains(&kind) {
        cx.report(
            diag::E_REF_KIND,
            ptr,
            entry.key_span.clone().or_else(|| n.span.clone()),
            format!("this needs {}, not {}", either(&wanted), kind.key()),
            form,
        );
        return None;
    }
    if !well_named(kind, &name)
        || component
            .as_ref()
            .is_some_and(|c| !rw_model::patch::valid_id(c))
    {
        cx.report(
            diag::E_ID,
            &format!("{ptr}/{}", kind.key()),
            entry.node.span.clone(),
            format!("`{name}` does not name a {}", kind.key()),
            format!("give the {}", kind.names()),
        );
        return None;
    }
    Some(Reference {
        kind,
        name,
        label,
        component,
    })
}

fn either(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

fn well_named(kind: RefKind, name: &str) -> bool {
    match kind {
        RefKind::Face | RefKind::Edge | RefKind::Vertex | RefKind::Body => !name.trim().is_empty(),
        RefKind::Plane
        | RefKind::Axis
        | RefKind::Point
        | RefKind::Frame
        | RefKind::Sketch
        | RefKind::Feature => kind.built_in().contains(&name) || is_item_id(name),
        RefKind::SketchPoint | RefKind::SketchCurve => name
            .split_once('/')
            .is_some_and(|(s, item)| is_item_id(s) && is_item_id(item)),
        RefKind::Component | RefKind::Part => rw_model::patch::valid_id(name),
    }
}

fn profiles(cx: &mut Cx, n: &Node, ptr: &str, place: &str) -> Option<Profiles> {
    let mut t = Fields::of(cx, n, ptr, place)?;
    let had = cx.found.len();
    let sketch = t
        .need_text(
            cx,
            "sketch",
            "give the id of the sketch, such as `sketch = \"f1\"`",
        )
        .unwrap_or_default();
    if cx.found.len() == had && !is_item_id(&sketch) {
        cx.report(
            diag::E_ID,
            &t.at("sketch"),
            n.span.clone(),
            format!("`{sketch}` does not name a sketch"),
            "give the id of a sketch feature",
        );
    }
    let pick = t.option(cx, "pick", &PICKS).unwrap_or(PICKS[0]);
    let mut regions = Vec::new();
    if pick == PICKS[2] {
        let ptr = t.at("regions");
        let items = t.list(cx, "regions");
        if items.is_empty() {
            cx.report(
                model_diag::E_SCHEMA,
                &ptr,
                n.span.clone(),
                "no region is picked",
                "list each region as { outer = [the ids of the curves around it] }, or use pick = \"material\"",
            );
        }
        for (i, n) in items.iter().enumerate() {
            regions.extend(region(
                cx,
                n,
                &format!("{ptr}/{i}"),
                &format!("{place}/regions/{i}"),
            ));
        }
    }
    t.finish(cx, |key| {
        (key == "regions").then(|| "only when `pick` is regions".to_owned())
    });
    (cx.found.len() == had).then_some(Profiles {
        sketch,
        pick: match pick {
            "every_region" => Pick::EveryRegion,
            "regions" => Pick::Regions(regions),
            _ => Pick::Material,
        },
    })
}

/// The spellings of [`Pick`].
pub(super) const PICKS: [&str; 3] = ["material", "every_region", "regions"];

fn region(cx: &mut Cx, n: &Node, ptr: &str, place: &str) -> Option<Region> {
    let mut t = Fields::of(cx, n, ptr, place)?;
    let outer = t.ids(cx, "outer");
    if outer.is_empty() {
        t.need(cx, "outer", "list the ids of the curves around the region");
    }
    let mut holes = Vec::new();
    let at = t.at("holes");
    for (i, n) in t.list(cx, "holes").iter().enumerate() {
        let at = format!("{at}/{i}");
        match &n.val {
            Val::List(items) => holes.push(texts(cx, items, &at, "the id of a curve")),
            _ => cx.wrong_type(&at, n, "a list of curve ids"),
        }
    }
    let mut sides = Vec::new();
    let at = t.at("sides");
    let given = t.list(cx, "sides");
    for (i, n) in given.iter().enumerate() {
        sides.extend(option(cx, n, &format!("{at}/{i}"), &SIDES));
    }
    if !given.is_empty() && given.len() != outer.len() {
        cx.report(
            model_diag::E_SCHEMA,
            &at,
            n.span.clone(),
            format!("{} sides for {} curves", given.len(), outer.len()),
            "give one side for each curve of `outer`, or none",
        );
    }
    t.finish(cx, nothing_more);
    Some(Region {
        outer,
        holes,
        sides,
    })
}

// ---- sketches -------------------------------------------------------------------------

fn sketch(cx: &mut Cx, t: &mut Fields<'_>) -> Sketch {
    let mut out = Sketch::default();
    let place = t.place.clone();
    let mut ids: Vec<Node> = Vec::new();
    // Entities first: the rest is judged against them.
    let at = t.at("entities");
    for (i, n) in t.list(cx, "entities").iter().enumerate() {
        ids.push(n.clone());
        let mut e = Fields::of(
            cx,
            n,
            &format!("{at}/{i}"),
            &place_of(&format!("{place}/entities"), n, i),
        );
        if let Some(e) = &mut e {
            out.entities.extend(entity(cx, e));
        }
    }
    unique(cx, &ids, &at, "id", "items of the sketch");
    for (i, e) in out.entities.iter().enumerate() {
        for (field, id) in points_of(&e.geometry) {
            if !out.fits(id, super::sketch::On::Point) {
                missing_or_wrong(cx, &out, id, &format!("{at}/{i}/{field}"), &ids[i], "point");
            }
        }
    }

    let at = t.at("constraints");
    let constraints = t.list(cx, "constraints");
    for (i, n) in constraints.iter().enumerate() {
        let ptr = format!("{at}/{i}");
        let item = place_of(&format!("{place}/constraints"), n, i);
        let Some(mut c) = Fields::of(cx, n, &ptr, &item) else {
            continue;
        };
        let id = item_id(cx, &mut c, "c9");
        let kind = need_option(cx, &mut c, "type", &rule_names(CONSTRAINTS));
        let of = c.ids(cx, "of");
        let curve = if kind == Some("pierce") {
            c.need(
                cx,
                "curve",
                "name the edge, sketch curve or axis that passes through the plane",
            )
            .and_then(|n| {
                let of = [RefKind::SketchCurve, RefKind::Edge, RefKind::Axis];
                let place = format!("{}/curve", c.place);
                reference(cx, n, &format!("{ptr}/curve"), &place, &of)
            })
        } else {
            None
        };
        c.finish(cx, |key| {
            (key == "curve").then(|| "only when `type` is pierce".to_owned())
        });
        let (Some(id), Some(kind)) = (id, kind) else {
            continue;
        };
        targets(cx, &out, CONSTRAINTS, kind, &of, &format!("{ptr}/of"), n);
        out.constraints.push(Constraint {
            id,
            kind,
            of,
            curve,
        });
    }
    ids.extend(constraints.iter().cloned());

    let at = t.at("dimensions");
    let dimensions = t.list(cx, "dimensions");
    for (i, n) in dimensions.iter().enumerate() {
        let ptr = format!("{at}/{i}");
        let item = place_of(&format!("{place}/dimensions"), n, i);
        if let Some(mut d) = Fields::of(cx, n, &ptr, &item) {
            out.dimensions.extend(dimension(cx, &mut d, &out, n));
        }
    }
    unique(cx, dimensions, &at, "name", "dimensions of the sketch");
    ids.extend(dimensions.iter().cloned());

    let at = t.at("shapes");
    let shapes = t.list(cx, "shapes");
    for (i, n) in shapes.iter().enumerate() {
        let ptr = format!("{at}/{i}");
        let item = place_of(&format!("{place}/shapes"), n, i);
        let Some(mut s) = Fields::of(cx, n, &ptr, &item) else {
            continue;
        };
        let id = item_id(cx, &mut s, "s9");
        let kind = need_option(cx, &mut s, "type", &kind_names(SHAPES));
        let name = s.text(cx, "name").unwrap_or_default();
        let members = s.ids(cx, "members");
        s.finish(cx, nothing_more);
        for (k, m) in members.iter().enumerate() {
            if out.entity(m).is_none() {
                missing(cx, m, &format!("{ptr}/members/{k}"), n);
            }
        }
        if let (Some(id), Some(kind)) = (id, kind) {
            out.shapes.push(Shape {
                id,
                name,
                kind,
                members,
            });
        }
    }
    ids.extend(shapes.iter().cloned());
    shared_ids(cx, &t.ptr, &out, &ids);
    out
}

/// Ids are one namespace over all of a sketch's lists. Within the entities
/// they are already judged, with their exact place.
fn shared_ids(cx: &mut Cx, ptr: &str, s: &Sketch, nodes: &[Node]) {
    let entities: HashSet<&str> = s.entities.iter().map(|e| e.id.as_str()).collect();
    let mut seen = entities.clone();
    let lists = [
        (
            "constraints",
            s.constraints
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
        ),
        (
            "dimensions",
            s.dimensions.iter().map(|d| d.id.as_str()).collect(),
        ),
        ("shapes", s.shapes.iter().map(|s| s.id.as_str()).collect()),
    ];
    for (list, ids) in lists {
        for (i, id) in ids.into_iter().enumerate() {
            if !seen.insert(id) {
                let span = nodes
                    .iter()
                    .rev()
                    .find(|n| match &n.val {
                        Val::Table(es) => es
                            .iter()
                            .any(|e| e.key == "id" && e.node.val == Val::Text(id.to_owned())),
                        _ => false,
                    })
                    .and_then(|n| n.span.clone());
                cx.report(
                    diag::E_DUPLICATE,
                    &format!("{ptr}/{list}/{i}/id"),
                    span,
                    format!("two items of the sketch have the id `{id}`"),
                    "give one of them another id",
                );
            }
        }
    }
}

fn need_option(
    cx: &mut Cx,
    t: &mut Fields<'_>,
    name: &'static str,
    options: &[&'static str],
) -> Option<&'static str> {
    let n = t.need(cx, name, &format!("give one of {}", listed(options)))?;
    option(cx, n, &t.at(name), options)
}

/// The points a curve is given by, each with the field that names it.
fn points_of(g: &Geometry) -> Vec<(String, &str)> {
    match g {
        Geometry::Point { .. } | Geometry::Projected { .. } => Vec::new(),
        Geometry::Line { start, end } => {
            vec![("start".into(), start.as_str()), ("end".into(), end)]
        }
        Geometry::Circle { center, .. } => vec![("center".into(), center)],
        Geometry::Arc { center, start, end } => vec![
            ("center".into(), center),
            ("start".into(), start),
            ("end".into(), end),
        ],
        Geometry::Ellipse { center, major, .. } => {
            vec![("center".into(), center), ("major".into(), major)]
        }
        Geometry::Spline { through, .. } => through
            .iter()
            .enumerate()
            .map(|(i, p)| (format!("through/{i}"), p.as_str()))
            .collect(),
        Geometry::Text { at, .. } => vec![("at".into(), at)],
    }
}

fn missing(cx: &mut Cx, id: &str, ptr: &str, n: &Node) {
    cx.report(
        diag::E_REF_MISSING,
        ptr,
        n.span.clone(),
        format!("the sketch has no `{id}`"),
        "use the id of one of the sketch's entities, `origin`, `x_axis` or `y_axis`",
    );
}

fn missing_or_wrong(cx: &mut Cx, s: &Sketch, id: &str, ptr: &str, n: &Node, want: &str) {
    if s.has(id) {
        cx.report(
            diag::E_REF_KIND,
            ptr,
            n.span.clone(),
            format!("`{id}` is not a {want}"),
            format!("use the id of a {want}"),
        );
    } else {
        missing(cx, id, ptr, n);
    }
}

fn entity(cx: &mut Cx, t: &mut Fields<'_>) -> Option<Entity> {
    let had = cx.found.len();
    let id = item_id(cx, t, "l9");
    let kind = need_option(cx, t, "type", &kind_names(ENTITIES))?;
    let construction = t.flag(cx, "construction");
    let id_of = |cx: &mut Cx, t: &mut Fields<'_>, name: &'static str| {
        t.need_text(cx, name, "give the id of a point")
            .unwrap_or_default()
    };
    let geometry = match kind {
        "point" => {
            let mut at = [0.0; 2];
            if let Some(n) = t.need(cx, "at", "give its place in mm, such as `at = [10, 4.5]`") {
                let xy: Option<Vec<f64>> = match &n.val {
                    Val::List(l) if l.len() == 2 => l.iter().map(|n| n.val.as_number()).collect(),
                    _ => None,
                };
                match xy {
                    // One zero: `-0` is written `0`.
                    Some(xy) => at = [xy[0] + 0.0, xy[1] + 0.0],
                    None => cx.wrong_type(&t.at("at"), n, "two numbers, x and y in mm"),
                }
            }
            Geometry::Point { at }
        }
        "line" => Geometry::Line {
            start: id_of(cx, t, "start"),
            end: id_of(cx, t, "end"),
        },
        "circle" => Geometry::Circle {
            center: id_of(cx, t, "center"),
            radius: positive(cx, t, "radius"),
        },
        "arc" => Geometry::Arc {
            center: id_of(cx, t, "center"),
            start: id_of(cx, t, "start"),
            end: id_of(cx, t, "end"),
        },
        "ellipse" => Geometry::Ellipse {
            center: id_of(cx, t, "center"),
            major: id_of(cx, t, "major"),
            minor_radius: positive(cx, t, "minor_radius"),
        },
        "spline" => {
            let through = t.ids(cx, "through");
            if through.len() < 2 && cx.found.len() == had {
                cx.report(
                    model_diag::E_SCHEMA,
                    &t.at("through"),
                    t.span.clone(),
                    "a spline needs at least two points",
                    "list the ids of the points it passes through",
                );
            }
            Geometry::Spline {
                through,
                closed: t.flag(cx, "closed"),
            }
        }
        "text" => {
            let at = id_of(cx, t, "at");
            let text = t
                .need_text(cx, "text", "give the words")
                .unwrap_or_default();
            let font = t
                .need_text(
                    cx,
                    "font",
                    "name `Liberation Sans`, or a font file in the project, as `lib/fonts/Name.ttf`",
                )
                .unwrap_or_default();
            let height = t
                .need(
                    cx,
                    "height",
                    "give the height of its capitals, such as \"6 mm\"",
                )
                .and_then(|n| quantity(cx, n, &t.at("height"), QuantityKind::Length));
            let turn = t
                .take(cx, "turn")
                .and_then(|n| quantity(cx, n, &t.at("turn"), QuantityKind::Angle));
            let zero = |k: QuantityKind| Value::Quantity(format!("0 {}", k.unit()));
            let aligns = kind_names(ALIGN);
            Geometry::Text {
                at,
                text,
                font,
                height: height.unwrap_or_else(|| zero(QuantityKind::Length)),
                turn: turn.unwrap_or_else(|| zero(QuantityKind::Angle)),
                align: t
                    .option(cx, "align", &aligns)
                    .unwrap_or(aligns[0])
                    .to_owned(),
                bold: t.flag(cx, "bold"),
                italic: t.flag(cx, "italic"),
            }
        }
        _ => {
            let from = t.need(cx, "from", "name the edge, corner or flat face to project")?;
            let place = format!("{}/from", t.place);
            Geometry::Projected {
                from: reference(cx, from, &t.at("from"), &place, PROJECTED)?,
            }
        }
    };
    let t = std::mem::take(t);
    t.finish(cx, nothing_more);
    Some(Entity {
        id: id?,
        construction,
        geometry,
    })
}

/// A drawn size in mm.
fn positive(cx: &mut Cx, t: &mut Fields<'_>, name: &'static str) -> f64 {
    let had = cx.found.len();
    let x = t.number(cx, name);
    match x {
        Some(x) if x > 0.0 => return x,
        Some(_) => cx.report(
            diag::E_RANGE,
            &t.at(name),
            t.span.clone(),
            format!("`{name}` must be above 0"),
            "give the size it is drawn at, in mm",
        ),
        None if cx.found.len() == had => {
            t.need(cx, name, "give the size it is drawn at, in mm");
        }
        None => {}
    }
    0.0
}

/// Judges what a constraint or dimension is put on.
fn targets(
    cx: &mut Cx,
    s: &Sketch,
    defs: &'static [RuleDef],
    kind: &str,
    of: &[String],
    ptr: &str,
    n: &Node,
) {
    let Some(def) = defs.iter().find(|d| d.name == kind) else {
        return;
    };
    for (k, id) in of.iter().enumerate() {
        if !s.has(id) {
            missing(cx, id, &format!("{ptr}/{k}"), n);
            return;
        }
    }
    let fits = def
        .of
        .iter()
        .any(|set| set.len() == of.len() && set.iter().zip(of).all(|(on, id)| s.fits(id, *on)));
    if !fits {
        let sets: Vec<String> = def
            .of
            .iter()
            .map(|set| {
                let words: Vec<&str> = set.iter().map(|on| on.words()).collect();
                format!("[{}]", words.join(", "))
            })
            .collect();
        cx.report(
            diag::E_REF_KIND,
            ptr,
            n.span.clone(),
            format!(
                "`{kind}` cannot be put on {}",
                listed(&of.iter().map(String::as_str).collect::<Vec<_>>())
            ),
            format!("it goes on {}", sets.join(" or ")),
        );
    }
}

fn dimension(cx: &mut Cx, t: &mut Fields<'_>, s: &Sketch, n: &Node) -> Option<Dimension> {
    let id = item_id(cx, t, "d9");
    let name = t.text(cx, "name").unwrap_or_default();
    let kind = need_option(cx, t, "type", &rule_names(DIMENSIONS))?;
    let of = t.ids(cx, "of");
    let mut out = Dimension {
        id: id.unwrap_or_default(),
        name,
        kind,
        of,
        along: "",
        supplement: false,
        value: None,
    };
    if kind == "distance" {
        let options = kind_names(ALONG);
        out.along = t.option(cx, "along", &options).unwrap_or(options[0]);
        let between_points = out.of.iter().all(|id| s.fits(id, super::sketch::On::Point));
        if out.along != options[0] && !between_points {
            cx.report(
                diag::E_FIELD,
                &t.at("along"),
                t.span.clone(),
                format!("`along = \"{}\"` measures between two points", out.along),
                "leave `along` out, or put the dimension on two points",
            );
        }
    }
    if kind == "angle" {
        out.supplement = t.flag(cx, "supplement");
    }
    let driven = t.flag(cx, "driven");
    if !driven {
        out.value = t
            .need(
                cx,
                "value",
                "give the size, or `driven = true` to only show what it measures",
            )
            .and_then(|n| quantity(cx, n, &t.at("value"), out.quantity()));
    }
    targets(cx, s, DIMENSIONS, kind, &out.of, &t.at("of"), n);
    let t = std::mem::take(t);
    t.finish(cx, |key| {
        Some(match key {
            "along" => "only when `type` is distance".to_owned(),
            "supplement" => "only when `type` is angle".to_owned(),
            "value" => "a driven dimension only shows what it measures".to_owned(),
            _ => return None,
        })
    });
    Some(out)
}

// ---- appearances --------------------------------------------------------------------

fn appearance(cx: &mut Cx, n: &Node, ptr: &str) -> Option<Appearance> {
    let mut t = Fields::of(cx, n, ptr, ptr)?;
    let mut on = Vec::new();
    let at = t.at("on");
    let items = t.list(cx, "on");
    for (i, n) in items.iter().enumerate() {
        let of = [RefKind::Face, RefKind::Body];
        on.extend(reference(
            cx,
            n,
            &format!("{at}/{i}"),
            &place_of(&at, n, i),
            &of,
        ));
    }
    if items.is_empty() {
        cx.report(
            model_diag::E_SCHEMA,
            &at,
            n.span.clone(),
            "the appearance is on nothing",
            "list the faces or bodies it is for, as `on = [{ body = \"...\" }]`",
        );
    }
    let out = Appearance {
        on,
        color: color(cx, &mut t, "color"),
        roughness: t.number(cx, "roughness"),
        metalness: t.number(cx, "metalness"),
        transmission: t.number(cx, "transmission"),
        refractive_index: t.number(cx, "refractive_index"),
        tint: color(cx, &mut t, "tint"),
        emission: color(cx, &mut t, "emission"),
        emission_strength: t.number(cx, "emission_strength"),
    };
    t.finish(cx, nothing_more);
    Some(out)
}

// ---- what reads well but is not right --------------------------------------------------

pub(super) fn check(doc: &PartDoc, values: &BTreeMap<String, f64>) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (ptr, _, v) in doc.values() {
        for r in v.refs() {
            if let Some(name) = r.strip_prefix("params.")
                && !doc.params.contains_key(name)
            {
                let known: Vec<&str> = doc.params.keys().map(String::as_str).collect();
                out.push(diag::error(
                    model_diag::E_EXPR_UNKNOWN_REF,
                    &ptr,
                    format!("the part has no parameter `{name}`"),
                    match closest(name, &known) {
                        Some(k) => format!("did you mean `params.{k}`? A parameter of the rocket is `rocket.params.<name>`"),
                        None => "add it under [params]; a parameter of the rocket is `rocket.params.<name>`".to_owned(),
                    },
                ));
            }
        }
    }
    for (i, f) in doc.features.iter().enumerate() {
        let at = format!("/features/{i}");
        for d in f.kind.def().fields {
            let ptr = format!("{at}/{}", d.name);
            match f.fields.get(d.name) {
                Some(FieldValue::References(refs)) => {
                    let single = matches!(d.ty, FieldType::Reference { max: Some(1), .. });
                    for (k, r) in refs.iter().enumerate() {
                        let ptr = if single {
                            ptr.clone()
                        } else {
                            format!("{ptr}/{k}")
                        };
                        out.extend(target(doc, i, r, &ptr));
                    }
                }
                Some(FieldValue::Profiles(p)) => {
                    let r = Reference::new(RefKind::Sketch, p.sketch.as_str());
                    let found = target(doc, i, &r, &format!("{ptr}/sketch"));
                    if found.is_none() {
                        out.extend(curves(doc, p, &ptr));
                    }
                    out.extend(found);
                }
                Some(FieldValue::Quantity(v)) => {
                    if let FieldType::Quantity { quantity } = d.ty {
                        let known = values.get(&ptr).copied();
                        out.extend(range(v, known, quantity, (d.min, d.max), &ptr, d.title));
                    }
                }
                _ => {}
            }
        }
        let Some(sk) = &f.sketch else { continue };
        for (k, e) in sk.entities.iter().enumerate() {
            if let Geometry::Projected { from } = &e.geometry {
                out.extend(target(doc, i, from, &format!("{at}/entities/{k}/from")));
            }
        }
        for (k, c) in sk.constraints.iter().enumerate() {
            if let Some(r) = &c.curve {
                out.extend(target(doc, i, r, &format!("{at}/constraints/{k}/curve")));
            }
        }
        for (k, d) in sk.dimensions.iter().enumerate() {
            if let Some(v) = &d.value {
                let zero = Some(Limit {
                    value: 0.0,
                    inclusive: true,
                });
                let ptr = format!("{at}/dimensions/{k}/value");
                let known = values.get(&ptr).copied();
                out.extend(range(
                    v,
                    known,
                    d.quantity(),
                    (zero, None),
                    &ptr,
                    "Dimension",
                ));
            }
        }
    }
    for (i, a) in doc.appearances.iter().enumerate() {
        for (name, x, max) in [
            ("roughness", a.roughness, 1.0),
            ("metalness", a.metalness, 1.0),
            ("transmission", a.transmission, 1.0),
            ("refractive_index", a.refractive_index, 3.0),
            ("emission_strength", a.emission_strength, f64::INFINITY),
        ] {
            let min = if name == "refractive_index" { 1.0 } else { 0.0 };
            if x.is_some_and(|x| !(min..=max).contains(&x)) {
                let range = if max.is_finite() {
                    format!("between {min} and {max}")
                } else {
                    format!("{min} or more")
                };
                out.push(diag::error(
                    model_diag::E_APPEARANCE,
                    &format!("/appearances/{i}/{name}"),
                    format!("`{name}` must be {range}"),
                    format!("give a number {range}"),
                ));
            }
        }
    }
    out
}

/// Whether the feature a reference names is there, comes before feature `i`,
/// and is what the reference takes it for.
fn target(doc: &PartDoc, i: usize, r: &Reference, ptr: &str) -> Option<Diagnostic> {
    let id = r.feature_id()?;
    let missing =
        |message: String, hint: &str| Some(diag::error(diag::E_REF_MISSING, ptr, message, hint));
    let Some(at) = doc.features.iter().position(|f| f.id == id) else {
        return missing(
            format!("the part has no feature `{id}`"),
            "point it at a feature that exists, or remove the feature that uses it",
        );
    };
    let f = &doc.features[at];
    if at >= i {
        return missing(
            format!("`{}` ({id}) comes later in the feature list", f.name),
            "a feature can only use those before it; move it, or point it at an earlier one",
        );
    }
    let want = match r.kind {
        RefKind::Plane => FeatureKind::Plane,
        RefKind::Axis => FeatureKind::Axis,
        RefKind::Point => FeatureKind::Point,
        RefKind::Frame => FeatureKind::MateFrame,
        RefKind::Sketch | RefKind::SketchPoint | RefKind::SketchCurve => FeatureKind::Sketch,
        _ => return None,
    };
    if f.kind != want {
        return Some(diag::error(
            diag::E_REF_KIND,
            ptr,
            format!(
                "`{}` ({id}) is {}, not {}",
                f.name,
                f.kind.def().title.to_lowercase(),
                want.def().title.to_lowercase()
            ),
            format!("give the {}", r.kind.names()),
        ));
    }
    if let (Some((_, item)), Some(sk)) = (r.name.split_once('/'), &f.sketch) {
        let ok = sk.entity(item).is_some_and(|e| {
            matches!(e.geometry, Geometry::Point { .. }) == (r.kind == RefKind::SketchPoint)
        });
        if !ok {
            return missing(
                format!(
                    "`{}` ({id}) has no {} `{item}`",
                    f.name,
                    if r.kind == RefKind::SketchPoint {
                        "point"
                    } else {
                        "curve"
                    }
                ),
                "use the id of one of that sketch's items",
            );
        }
    }
    None
}

/// The curves a profile names that its sketch does not have.
fn curves(doc: &PartDoc, p: &Profiles, ptr: &str) -> Option<Diagnostic> {
    let sk = doc.feature(&p.sketch)?.sketch.as_ref()?;
    let Pick::Regions(regions) = &p.pick else {
        return None;
    };
    regions.iter().enumerate().find_map(|(i, r)| {
        let lost = (r.outer.iter().chain(r.holes.iter().flatten())).find(|id| {
            !sk.entity(id)
                .is_some_and(|e| !matches!(e.geometry, Geometry::Point { .. }))
        })?;
        Some(diag::error(
            diag::E_REF_MISSING,
            &format!("{ptr}/regions/{i}"),
            format!("the sketch has no curve `{lost}`"),
            "pick the region again",
        ))
    })
}

/// `known`: what an expression comes to.
fn range(
    v: &Value,
    known: Option<f64>,
    kind: QuantityKind,
    (min, max): (Option<Limit>, Option<Limit>),
    ptr: &str,
    title: &str,
) -> Option<Diagnostic> {
    let x = v.literal_in(kind).or(known)?;
    // The unit's own arithmetic must not push a limit past itself.
    let slack = 1e-9 * x.abs().max(1.0);
    let low = min.filter(|l| {
        if l.inclusive {
            x < l.value - slack
        } else {
            x <= l.value
        }
    });
    let high = max.filter(|l| {
        if l.inclusive {
            x > l.value + slack
        } else {
            x >= l.value - slack
        }
    });
    let unit = if kind.unit().is_empty() {
        String::new()
    } else {
        format!(" {}", kind.unit())
    };
    let want = match (low, high) {
        (Some(l), _) if l.inclusive => format!("at least {}{unit}", l.value),
        (Some(l), _) => format!("above {}{unit}", l.value),
        (_, Some(l)) if l.inclusive => format!("at most {}{unit}", l.value),
        (_, Some(l)) => format!("below {}{unit}", l.value),
        _ => return None,
    };
    Some(diag::error(
        diag::E_RANGE,
        ptr,
        match v {
            Value::Expr(_) => format!("{title} is {x}{unit} ({v}); it must be {want}"),
            _ => format!("{title} is {v}; it must be {want}"),
        },
        format!("give a value {want}"),
    ))
}
