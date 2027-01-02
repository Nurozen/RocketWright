//! The plain tree between a document's text and its types: what a TOML file
//! and a JSON message both are, with where each value was written and the
//! comments around it.

use std::ops::Range;

use rw_units::format_number;
use serde_json::{Map, Value as Json};
use toml_edit::{Decor, Item, RawString, Table, Value as TomlValue};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Val {
    Text(String),
    /// Written without a decimal point.
    Int(i64),
    Number(f64),
    Bool(bool),
    List(Vec<Node>),
    Table(Vec<Entry>),
    /// Something a document never holds (a date, `null`), by name.
    Other(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub key: String,
    pub key_span: Option<Range<usize>>,
    pub node: Node,
}

/// Comments of one value.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Note {
    /// Whole lines before it, `#` included; an empty string is a blank line.
    pub before: Vec<String>,
    /// At the end of its line.
    pub after: Option<String>,
    /// For a list or the whole document: lines after the last item.
    pub end: Vec<String>,
}

impl Note {
    pub fn is_empty(&self) -> bool {
        *self == Note::default()
    }

    /// Takes in what was said of the same thing at another place.
    pub fn join(&mut self, other: Note) {
        self.before.extend(other.before);
        match self.after {
            None => self.after = other.after,
            Some(_) => self.before.extend(other.after),
        }
        self.end.extend(other.end);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Node {
    pub val: Val,
    pub span: Option<Range<usize>>,
    pub note: Note,
}

impl From<Val> for Node {
    fn from(val: Val) -> Node {
        Node {
            val,
            span: None,
            note: Note::default(),
        }
    }
}

impl Node {
    pub fn what(&self) -> &'static str {
        match &self.val {
            Val::Text(_) => "text",
            Val::Int(_) | Val::Number(_) => "a number",
            Val::Bool(_) => "true or false",
            Val::List(_) => "a list",
            Val::Table(_) => "a table",
            Val::Other(what) => what,
        }
    }

    /// The node at a JSON pointer, or the deepest one on the way to it.
    pub fn nearest(&self, pointer: &str) -> &Node {
        let mut at = self;
        for token in pointer.split('/').skip(1) {
            let token = token.replace("~1", "/").replace("~0", "~");
            let next = match &at.val {
                Val::Table(entries) => entries.iter().find(|e| e.key == token).map(|e| &e.node),
                Val::List(items) => token.parse::<usize>().ok().and_then(|i| items.get(i)),
                _ => None,
            };
            match next {
                Some(n) => at = n,
                None => break,
            }
        }
        at
    }

    pub fn from_json(v: &Json) -> Node {
        Node::from(match v {
            Json::Null => Val::Other("null"),
            Json::Bool(b) => Val::Bool(*b),
            Json::Number(n) => match (n.as_i64(), n.as_f64()) {
                (Some(i), _) => Val::Int(i),
                (None, Some(x)) => Val::Number(x),
                (None, None) => Val::Other("a number out of range"),
            },
            Json::String(s) => Val::Text(s.clone()),
            Json::Array(a) => Val::List(a.iter().map(Node::from_json).collect()),
            Json::Object(m) => Val::Table(
                m.iter()
                    .map(|(k, v)| Entry {
                        key: k.clone(),
                        key_span: None,
                        node: Node::from_json(v),
                    })
                    .collect(),
            ),
        })
    }

    pub fn to_json(&self) -> Json {
        match &self.val {
            Val::Text(s) => Json::from(s.as_str()),
            Val::Int(i) => Json::from(*i),
            Val::Number(n) => Json::from(*n),
            Val::Bool(b) => Json::from(*b),
            Val::List(l) => l.iter().map(Node::to_json).collect(),
            Val::Table(t) => t
                .iter()
                .map(|e| (e.key.clone(), e.node.to_json()))
                .collect::<Map<_, _>>()
                .into(),
            Val::Other(_) => Json::Null,
        }
    }
}

impl Val {
    /// A number of the document's own fields: whole numbers have no decimal
    /// point, whichever way they were written.
    pub fn number(n: f64) -> Val {
        #[allow(clippy::cast_possible_truncation)] // whole and within range
        if n.fract() == 0.0 && n.abs() < 1e15 {
            Val::Int(n as i64)
        } else {
            Val::Number(n)
        }
    }

    #[allow(clippy::cast_precision_loss)] // no document needs more than 2^53
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Val::Int(i) => Some(*i as f64),
            Val::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }
}

// ---- from TOML ----------------------------------------------------------------

/// Reads TOML, keeping spans and comments.
pub(crate) fn from_toml(src: &str) -> Result<Node, toml_edit::TomlError> {
    let doc = toml_edit::Document::parse(src)?;
    let mut node = table(src, doc.as_table());
    node.span.get_or_insert(0..0);
    node.note.end = lines(raw(src, Some(doc.trailing())));
    settle_comments(&mut node);
    Ok(node)
}

/// Moves comments of places the writer has no line for to where they will be
/// found again: what opens the file stays at its top, whichever key it was
/// written over, what stands over a whole list goes with its first item, and
/// what is written inside a thing that gets one line goes over that line.
fn settle_comments(doc: &mut Node) {
    let Val::Table(entries) = &mut doc.val else {
        return;
    };
    for list in entries.iter_mut() {
        if let ("features" | "appearances", Val::List(items)) =
            (list.key.as_str(), &mut list.node.val)
        {
            items.iter_mut().for_each(one_line_each);
        }
    }
    let mut lost = Vec::new();
    for e in entries.iter_mut() {
        let note = match &e.node.val {
            Val::Table(_) => std::mem::take(&mut e.node.note),
            Val::List(items) if items.iter().all(|n| matches!(n.val, Val::Table(_))) => {
                std::mem::take(&mut e.node.note)
            }
            _ => continue,
        };
        let mut own = note.before;
        own.extend(note.after);
        let first = match &mut e.node.val {
            Val::Table(t) => t.first_mut().map(|e| &mut e.node),
            Val::List(l) => l.first_mut(),
            _ => None,
        };
        match first {
            Some(n) => {
                n.note.before.splice(0..0, own);
            }
            None => lost.extend(own),
        }
        lost.extend(note.end);
    }
    let end = std::mem::take(&mut doc.note.end);
    doc.note.end = lost.into_iter().chain(end).collect();
    if let Val::Table(entries) = &mut doc.val
        && let Some(first) = entries.first_mut()
        && !matches!(first.node.val, Val::Table(_) | Val::List(_))
    {
        doc.note.before = std::mem::take(&mut first.node.note.before);
    }
}

fn raw<'a>(src: &'a str, r: Option<&'a RawString>) -> &'a str {
    let Some(r) = r else { return "" };
    r.as_str()
        .or_else(|| r.span().and_then(|s| src.get(s)))
        .unwrap_or("")
}

/// Takes every comment in and under `node`.
fn gather(node: &mut Node, out: &mut Vec<String>) {
    let note = std::mem::take(&mut node.note);
    out.extend(note.before);
    out.extend(note.after);
    match &mut node.val {
        Val::List(items) => items.iter_mut().for_each(|n| gather(n, out)),
        Val::Table(entries) => entries.iter_mut().for_each(|e| gather(&mut e.node, out)),
        _ => {}
    }
    out.extend(note.end);
}

/// The fields of a feature or look are written on one line, or on one for each
/// table of a list, in whichever form the file has them. A record is not ours.
fn one_line_each(item: &mut Node) {
    let Val::Table(fields) = &mut item.val else {
        return;
    };
    for f in fields.iter_mut().filter(|f| f.key != "record") {
        match &mut f.node.val {
            Val::Table(_) => fold(&mut f.node),
            Val::List(items) => (items.iter_mut())
                .filter(|n| matches!(n.val, Val::Table(_)))
                .for_each(fold),
            _ => {}
        }
    }
}

/// Puts the comments under a table before it, after its own.
fn fold(node: &mut Node) {
    let after = node.note.after.take();
    let mut all = Vec::new();
    gather(node, &mut all);
    node.note.before = all;
    node.note.after = after;
}

/// The comment lines of a stretch between tokens, with blank lines between
/// them kept as one empty string.
fn lines(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in raw.split('\n') {
        let line = line.trim();
        if line.starts_with('#') {
            out.push(line.to_owned());
        } else if out.last().is_some_and(|l| !l.is_empty()) {
            out.push(String::new());
        }
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

fn note(src: &str, before: Option<&RawString>, after: Option<&RawString>) -> Note {
    Note {
        before: lines(raw(src, before)),
        after: lines(raw(src, after)).into_iter().next(),
        end: Vec::new(),
    }
}

fn decor_note(src: &str, d: &Decor) -> Note {
    note(src, d.prefix(), d.suffix())
}

fn table(src: &str, t: &Table) -> Node {
    let mut entries = Vec::new();
    for (name, item) in t.iter() {
        let key = t.key(name);
        let mut node = match item {
            Item::None => continue,
            Item::Value(v) => {
                let mut n = value(src, v);
                let own = note(
                    src,
                    key.and_then(|k| k.leaf_decor().prefix()),
                    v.decor().suffix(),
                );
                n.note.before.splice(0..0, own.before);
                n.note.after = own.after;
                n
            }
            Item::Table(sub) => {
                let mut n = table(src, sub);
                n.note = decor_note(src, sub.decor());
                n
            }
            Item::ArrayOfTables(list) => Node::from(Val::List(
                list.iter()
                    .map(|sub| {
                        let mut n = table(src, sub);
                        n.note = decor_note(src, sub.decor());
                        n
                    })
                    .collect(),
            )),
        };
        if node.span.is_none() {
            node.span = item.span();
        }
        entries.push(Entry {
            key: name.to_owned(),
            key_span: key.and_then(toml_edit::Key::span),
            node,
        });
    }
    Node {
        val: Val::Table(entries),
        span: t.span(),
        note: Note::default(),
    }
}

fn value(src: &str, v: &TomlValue) -> Node {
    let mut own = Note::default();
    let val = match v {
        TomlValue::String(s) => Val::Text(s.value().clone()),
        TomlValue::Integer(i) => Val::Int(*i.value()),
        TomlValue::Float(f) => Val::Number(*f.value()),
        TomlValue::Boolean(b) => Val::Bool(*b.value()),
        TomlValue::Datetime(_) => Val::Other("a date"),
        TomlValue::Array(a) => {
            let mut items: Vec<Node> = Vec::new();
            // A comment on the line an item ends on follows its comma, so it
            // comes with the next item.
            let before = |items: &mut Vec<Node>, raw: &str| {
                let (same_line, rest) = raw.split_once('\n').unwrap_or((raw, ""));
                match (items.last_mut(), lines(same_line).pop()) {
                    (Some(last), Some(c)) => {
                        last.note.after = Some(c);
                        lines(rest)
                    }
                    _ => lines(raw),
                }
            };
            for v in a.iter() {
                let lead = before(&mut items, raw(src, v.decor().prefix()));
                let mut n = value(src, v);
                n.note.before.splice(0..0, lead);
                n.note.after = lines(raw(src, v.decor().suffix())).into_iter().next();
                items.push(n);
            }
            own.end = before(&mut items, raw(src, Some(a.trailing())));
            // Items written on one line have no line of their own for
            // comments.
            if !items.iter().any(|n| matches!(n.val, Val::Table(_))) {
                for n in &mut items {
                    let note = std::mem::take(&mut n.note);
                    own.before.extend(note.before);
                    own.before.extend(note.after);
                }
                own.before.append(&mut own.end);
            }
            Val::List(items)
        }
        TomlValue::InlineTable(t) => {
            let mut entries = Vec::new();
            for (name, v) in t.iter() {
                let mut node = value(src, v);
                let key = t.key(name);
                // A one-line table has no room for the comments inside it.
                for d in [
                    key.and_then(|k| k.leaf_decor().prefix()),
                    v.decor().prefix(),
                    v.decor().suffix(),
                ] {
                    own.before.extend(lines(raw(src, d)));
                }
                gather(&mut node, &mut own.before);
                entries.push(Entry {
                    key: name.to_owned(),
                    key_span: key.and_then(toml_edit::Key::span),
                    node,
                });
            }
            own.before.extend(lines(raw(src, Some(t.trailing()))));
            Val::Table(entries)
        }
    };
    Node {
        val,
        span: v.span(),
        note: own,
    }
}

// ---- to TOML ------------------------------------------------------------------

/// `text` as a TOML string.
pub(crate) fn quoted(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `key` as a TOML key.
pub(crate) fn bare(key: &str) -> String {
    let plain = !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if plain { key.to_owned() } else { quoted(key) }
}

/// A value on one line.
pub(crate) fn inline(v: &Val) -> String {
    match v {
        Val::Text(s) => quoted(s),
        Val::Int(i) => i.to_string(),
        // The point keeps it a number of the same kind when read again.
        Val::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{n:.1}"),
        Val::Number(n) => format_number(*n),
        Val::Bool(b) => b.to_string(),
        Val::List(items) => {
            let items: Vec<String> = items.iter().map(|n| inline(&n.val)).collect();
            format!("[{}]", items.join(", "))
        }
        Val::Table(t) if t.is_empty() => "{}".to_owned(),
        Val::Table(t) => {
            let entries: Vec<String> = t
                .iter()
                .map(|e| format!("{} = {}", bare(&e.key), inline(&e.node.val)))
                .collect();
            format!("{{ {} }}", entries.join(", "))
        }
        // Refused when read; never made by the writer.
        Val::Other(_) => quoted(""),
    }
}
