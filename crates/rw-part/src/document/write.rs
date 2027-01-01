//! Document to text: one text for one document.

use std::collections::BTreeSet;

use rw_model::diag::Diagnostic;
use serde_json::{Map, Value as Json};

use super::def::FieldType;
use super::sketch::{Constraint, Dimension, Entity, Geometry, Shape};
use super::tree::{Entry, Node, Note, Val, bare, inline};
use super::value::Value;
use super::{
    Appearance, FORMAT, Feature, FieldValue, PartDoc, Pick, Profiles, Reference, Region, read,
};

/// The text of a document. Reading it back gives the same document, and equal
/// documents have equal texts.
#[must_use]
pub fn format(doc: &PartDoc) -> String {
    text(doc, true)
}

/// The text of the document in `source`, as `rw fmt` writes it.
pub fn format_text(path: &str, source: &str) -> Result<String, Vec<Diagnostic>> {
    read::parse(path, source).map(|doc| format(&doc))
}

/// The document as JSON: the same keys and values as the text.
#[must_use]
pub fn to_json(doc: &PartDoc) -> Json {
    let mut out = head(doc);
    let params = doc
        .params
        .keys()
        .map(|k| (k.as_str(), table(param(doc, k))))
        .collect();
    let features = doc.features.iter().map(|f| {
        let mut entries = feature(f, &|_| false);
        entries.extend(record(f).map(|r| ("record", r)));
        table(entries)
    });
    out.push(("params", table(params)));
    out.push(("features", list(features)));
    out.push((
        "appearances",
        list(doc.appearances.iter().map(|a| table(appearance(a)))),
    ));
    Node::from(table(out)).to_json()
}

/// A feature in the form [`super::feature_from_json`] reads: its kind and
/// fields, without its id, name, switch or record.
#[must_use]
pub fn feature_to_json(f: &Feature) -> Json {
    let mut out = vec![("kind", said(f.kind.name()))];
    out.extend(fields(f, &|_| false));
    Node::from(table(out)).to_json()
}

/// A look in the form [`super::appearance_from_json`] reads.
#[must_use]
pub fn appearance_to_json(a: &Appearance) -> Json {
    Node::from(table(appearance(a))).to_json()
}

/// What [`PartDoc::content_hash`] is taken over.
pub(super) fn content(doc: &PartDoc) -> String {
    text(doc, false)
}

/// What [`PartDoc::record_hash`] is taken over.
pub(super) fn records(doc: &PartDoc) -> String {
    let mut rows: Vec<String> = doc
        .features
        .iter()
        .filter_map(|f| record(f).map(|r| format!("{} = {}\n", f.id, inline(&r))))
        .collect();
    rows.sort();
    rows.concat()
}

/// A hash of `text`, different for each use it is put to.
pub(super) fn hash(of: &str, text: &str) -> String {
    let mut h = blake3::Hasher::new();
    h.update(format!("rw-part {of} {FORMAT}\n").as_bytes());
    h.update(text.as_bytes());
    h.finalize().to_hex().to_string()
}

// ---- layout --------------------------------------------------------------------

struct Out<'d> {
    text: String,
    /// `None` leaves out comments and records.
    doc: Option<&'d PartDoc>,
    /// Places whose comments are written: two things with one place, such as an
    /// edge that is listed twice, share them.
    said: BTreeSet<String>,
}

fn text(doc: &PartDoc, all: bool) -> String {
    let mut out = Out {
        text: String::new(),
        doc: all.then_some(doc),
        said: BTreeSet::new(),
    };
    let top = out.note("");
    out.lines(&top.before, "");
    for (key, v) in head(doc) {
        out.entry("", key, &v);
    }
    for name in doc.params.keys() {
        let place = format!("/params/{name}");
        out.header(&place, &format!("[params.{}]", bare(name)));
        for (key, v) in param(doc, name) {
            out.entry(&place, key, &v);
        }
    }
    for f in &doc.features {
        let place = format!("/features/{}", f.id);
        out.header(&place, "[[features]]");
        // A field that is left out at its default is written when something is
        // said of it.
        let noted = |name: &str| all && doc.comments.contains_key(&format!("{place}/{name}"));
        for (key, v) in feature(f, &noted) {
            out.entry(&place, key, &v);
        }
        if let (true, Some(Val::Table(entries))) = (all, record(f)) {
            let place = format!("{place}/record");
            out.header(&place, "[features.record]");
            for e in entries {
                out.entry(&place, &e.key, &e.node.val);
            }
        }
    }
    for (i, a) in doc.appearances.iter().enumerate() {
        let place = format!("/appearances/{i}");
        out.header(&place, "[[appearances]]");
        for (key, v) in appearance(a) {
            out.entry(&place, key, &v);
        }
    }
    if !top.end.is_empty() {
        out.text.push('\n');
        out.lines(&top.end, "");
    }
    out.text
}

impl Out<'_> {
    fn note(&mut self, place: &str) -> Note {
        if !self.said.insert(place.to_owned()) {
            return Note::default();
        }
        self.doc
            .and_then(|d| d.comments.get(place))
            .cloned()
            .unwrap_or_default()
    }

    fn lines(&mut self, lines: &[String], indent: &str) {
        for l in lines {
            if !l.is_empty() {
                self.text.push_str(indent);
                self.text.push_str(l);
            }
            self.text.push('\n');
        }
    }

    /// Ends a line, with the comment that belongs on it.
    fn end(&mut self, note: &Note) {
        if let Some(c) = &note.after {
            self.text.push(' ');
            self.text.push_str(c);
        }
        self.text.push('\n');
    }

    fn header(&mut self, place: &str, header: &str) {
        let note = self.note(place);
        self.text.push('\n');
        self.lines(&note.before, "");
        self.text.push_str(header);
        self.end(&note);
    }

    /// `key = value`. A list of tables has a line for each, so that a change
    /// to one shows as one changed line.
    fn entry(&mut self, place: &str, key: &str, v: &Val) {
        let place = format!("{place}/{key}");
        let note = self.note(&place);
        self.lines(&note.before, "");
        self.text.push_str(&bare(key));
        self.text.push_str(" = ");
        match v {
            Val::List(items) if items.iter().any(|n| matches!(n.val, Val::Table(_))) => {
                self.text.push_str("[\n");
                for (i, n) in items.iter().enumerate() {
                    let note = self.note(&read::place_of(&place, n, i));
                    self.lines(&note.before, "  ");
                    self.text.push_str("  ");
                    self.text.push_str(&inline(&n.val));
                    self.text.push(',');
                    self.end(&note);
                }
                self.lines(&note.end, "  ");
                self.text.push(']');
            }
            v => self.text.push_str(&inline(v)),
        }
        self.end(&note);
    }
}

// ---- types to values -------------------------------------------------------------

type Entries<'k> = Vec<(&'k str, Val)>;

fn table(entries: Entries<'_>) -> Val {
    Val::Table(
        entries
            .into_iter()
            .map(|(key, val)| Entry {
                key: key.to_owned(),
                key_span: None,
                node: Node::from(val),
            })
            .collect(),
    )
}

fn list(items: impl IntoIterator<Item = Val>) -> Val {
    Val::List(items.into_iter().map(Node::from).collect())
}

fn said(s: &str) -> Val {
    Val::Text(s.to_owned())
}

fn ids(ids: &[String]) -> Val {
    list(ids.iter().map(|s| said(s)))
}

fn value(v: &Value) -> Val {
    match v {
        Value::Number(n) => Val::number(*n),
        Value::Quantity(t) | Value::Expr(t) => said(t),
    }
}

fn head(doc: &PartDoc) -> Entries<'static> {
    vec![
        ("format", Val::Int(i64::from(FORMAT))),
        ("name", said(&doc.name)),
        ("description", said(&doc.description)),
        (
            "next_id",
            Val::Int(i64::try_from(doc.next_id).unwrap_or(i64::MAX)),
        ),
    ]
}

fn param(doc: &PartDoc, name: &str) -> Entries<'static> {
    let Some(p) = doc.params.get(name) else {
        return Vec::new();
    };
    vec![
        ("value", value(&p.value)),
        ("kind", said(p.kind.name())),
        ("description", said(&p.description)),
    ]
}

/// `noted`: whether to write a field that could be left out.
fn feature(f: &Feature, noted: &dyn Fn(&str) -> bool) -> Entries<'static> {
    let mut out = vec![
        ("id", said(&f.id)),
        ("name", said(&f.name)),
        ("kind", said(f.kind.name())),
        ("suppressed", Val::Bool(f.suppressed)),
    ];
    out.extend(fields(f, noted));
    out
}

/// The fields of a feature in the order of its definition, then its drawing.
fn fields(f: &Feature, noted: &dyn Fn(&str) -> bool) -> Entries<'static> {
    let mut out: Entries<'static> = Vec::new();
    for d in f.kind.def().fields {
        let Some(v) = f.fields.get(d.name) else {
            continue;
        };
        let default = || d.default.is_some_and(|p| FieldValue::from(p) == *v);
        if d.later && default() && !noted(d.name) {
            continue;
        }
        let single = matches!(d.ty, FieldType::Reference { max: Some(1), .. });
        out.push((
            d.name,
            match v {
                FieldValue::Quantity(v) => value(v),
                FieldValue::Boolean(b) => Val::Bool(*b),
                FieldValue::Text(t) => said(t),
                FieldValue::Choice(c) => said(c),
                FieldValue::References(r) => match r.first() {
                    Some(r) if single => reference(r),
                    _ => list(r.iter().map(reference)),
                },
                FieldValue::Profiles(p) => profiles(p),
            },
        ));
    }
    if let Some(s) = &f.sketch {
        out.push(("entities", list(s.entities.iter().map(entity))));
        out.push(("constraints", list(s.constraints.iter().map(constraint))));
        out.push(("dimensions", list(s.dimensions.iter().map(dimension))));
        out.push(("shapes", list(s.shapes.iter().map(shape))));
    }
    out
}

/// A record with its keys sorted, or `None` when there is nothing in it.
fn record(f: &Feature) -> Option<Val> {
    let r = f.record.as_ref().filter(|r| !r.is_empty())?;
    Some(Node::from_json(&Json::Object(sorted(r))).val)
}

fn sorted(m: &Map<String, Json>) -> Map<String, Json> {
    fn walk(v: &Json) -> Json {
        match v {
            Json::Object(m) => Json::Object(sorted(m)),
            Json::Array(a) => a.iter().filter(|v| !v.is_null()).map(walk).collect(),
            v => v.clone(),
        }
    }
    let mut keys: Vec<&String> = m
        .iter()
        .filter(|(_, v)| !v.is_null())
        .map(|(k, _)| k)
        .collect();
    keys.sort();
    keys.into_iter().map(|k| (k.clone(), walk(&m[k]))).collect()
}

fn reference(r: &Reference) -> Val {
    let mut out = vec![(r.kind.key(), said(&r.name))];
    if !r.label.is_empty() {
        out.push(("label", said(&r.label)));
    }
    if let Some(c) = &r.component {
        out.push(("component", said(c)));
    }
    table(out)
}

fn profiles(p: &Profiles) -> Val {
    let [material, every_region, regions] = read::PICKS;
    let mut out = vec![("sketch", said(&p.sketch))];
    match &p.pick {
        Pick::Material => out.push(("pick", said(material))),
        Pick::EveryRegion => out.push(("pick", said(every_region))),
        Pick::Regions(r) => {
            out.push(("pick", said(regions)));
            out.push(("regions", list(r.iter().map(region))));
        }
    }
    table(out)
}

fn region(r: &Region) -> Val {
    let mut out = vec![("outer", ids(&r.outer))];
    if !r.holes.is_empty() {
        out.push(("holes", list(r.holes.iter().map(|h| ids(h)))));
    }
    if !r.sides.is_empty() {
        out.push(("sides", list(r.sides.iter().map(|s| said(s)))));
    }
    table(out)
}

fn entity(e: &Entity) -> Val {
    let mut out = vec![("id", said(&e.id)), ("type", said(e.geometry.kind()))];
    match &e.geometry {
        Geometry::Point { at } => out.push(("at", list(at.map(Val::number)))),
        Geometry::Line { start, end } => {
            out.extend([("start", said(start)), ("end", said(end))]);
        }
        Geometry::Circle { center, radius } => {
            out.extend([("center", said(center)), ("radius", Val::number(*radius))]);
        }
        Geometry::Arc { center, start, end } => {
            out.extend([
                ("center", said(center)),
                ("start", said(start)),
                ("end", said(end)),
            ]);
        }
        Geometry::Ellipse {
            center,
            major,
            minor_radius,
        } => out.extend([
            ("center", said(center)),
            ("major", said(major)),
            ("minor_radius", Val::number(*minor_radius)),
        ]),
        Geometry::Spline { through, closed } => {
            out.extend([("through", ids(through)), ("closed", Val::Bool(*closed))]);
        }
        Geometry::Text {
            at,
            text,
            font,
            height,
            turn,
            align,
            bold,
            italic,
        } => out.extend([
            ("at", said(at)),
            ("text", said(text)),
            ("font", said(font)),
            ("height", value(height)),
            ("turn", value(turn)),
            ("align", said(align)),
            ("bold", Val::Bool(*bold)),
            ("italic", Val::Bool(*italic)),
        ]),
        Geometry::Projected { from } => out.push(("from", reference(from))),
    }
    if e.construction {
        out.push(("construction", Val::Bool(true)));
    }
    table(out)
}

fn constraint(c: &Constraint) -> Val {
    let mut out = vec![
        ("id", said(&c.id)),
        ("type", said(c.kind)),
        ("of", ids(&c.of)),
    ];
    if let Some(r) = &c.curve {
        out.push(("curve", reference(r)));
    }
    table(out)
}

fn dimension(d: &Dimension) -> Val {
    let mut out = vec![("id", said(&d.id))];
    if !d.name.is_empty() {
        out.push(("name", said(&d.name)));
    }
    out.extend([("type", said(d.kind)), ("of", ids(&d.of))]);
    if !d.along.is_empty() {
        out.push(("along", said(d.along)));
    }
    if d.supplement {
        out.push(("supplement", Val::Bool(true)));
    }
    match &d.value {
        Some(v) => out.push(("value", value(v))),
        None => out.push(("driven", Val::Bool(true))),
    }
    table(out)
}

fn shape(s: &Shape) -> Val {
    let mut out = vec![("id", said(&s.id)), ("type", said(s.kind))];
    if !s.name.is_empty() {
        out.push(("name", said(&s.name)));
    }
    out.push(("members", ids(&s.members)));
    table(out)
}

fn appearance(a: &Appearance) -> Entries<'static> {
    let mut out = vec![("on", list(a.on.iter().map(reference)))];
    let color = |c: &Option<String>| c.as_ref().map(|c| said(c));
    let number = |x: Option<f64>| x.map(Val::number);
    for (key, v) in [
        ("color", color(&a.color)),
        ("roughness", number(a.roughness)),
        ("metalness", number(a.metalness)),
        ("transmission", number(a.transmission)),
        ("refractive_index", number(a.refractive_index)),
        ("tint", color(&a.tint)),
        ("emission", color(&a.emission)),
        ("emission_strength", number(a.emission_strength)),
    ] {
        out.extend(v.map(|v| (key, v)));
    }
    out
}
