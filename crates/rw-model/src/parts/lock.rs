//! The part lock: types, text form, and the rows it keeps.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use rw_units::DimKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::types::{Appearance, PartFrame, PartRow};

/// The format this version writes, and the newest it reads.
pub const LOCK_FORMAT: u32 = 1;

/// What the file says about itself.
pub const HEADER: &str = "\
# What RocketWright built from each custom part. Keep it with the parts: with
# it a project has its numbers on a machine that cannot build them. It is
# written for you; an edit here is lost.
";

/// `parts/parts.lock.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartLock {
    pub format: u32,
    /// By document id.
    #[serde(default)]
    pub parts: BTreeMap<String, LockedPart>,
    /// Faces of other components that parts are mounted on, sorted.
    #[serde(default)]
    pub faces: Vec<LockedFace>,
}

/// Where a face of a component that is no custom part is: what a mount onto it
/// needs, and an evaluator, which has no solid, cannot work out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LockedFace {
    pub component: String,
    /// The face's lasting name.
    pub face: String,
    /// The solid it was measured on ([`super::FaceUse::key`]). On another one
    /// the row says nothing.
    pub key: String,
    /// The kernel source that measured it.
    pub pin: String,
    /// In the component's own axes, from its fore end: x aft, z out of the
    /// solid.
    pub frame: PartFrame,
}

impl Default for PartLock {
    fn default() -> Self {
        PartLock {
            format: LOCK_FORMAT,
            parts: BTreeMap::new(),
            faces: Vec::new(),
        }
    }
}

/// What an evaluator has to know of a part document, and the rows built from
/// it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LockedPart {
    /// What people call the part: a component that places it and has no name
    /// of its own goes by this. Empty in a lock from before it was kept.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Hash of the document without its records.
    pub document: String,
    /// Hash of the records.
    pub record: String,
    /// What else the shape depends on, sorted: the expressions features read
    /// from the rocket (`rocket.params.gap`, `c.body.od`), and the shapes they
    /// use ([`super::USES_COMPONENT`], [`super::USES_PART`]), and the files of
    /// the project it is made with ([`super::USES_BODY`], [`super::USES_FONT`]),
    /// each with its digest. What only a
    /// parameter reads is not here: its value tells.
    #[serde(default)]
    pub uses: Vec<String>,
    #[serde(default)]
    pub params: BTreeMap<String, LockedParam>,
    /// Sorted by key.
    #[serde(default)]
    pub rows: Vec<PartRow>,
}

/// A parameter's default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockedParam {
    /// As the document has it: a quantity, a number, or an expression that
    /// reads the names of a part.
    pub value: String,
    pub dim: DimKind,
}

impl LockedPart {
    #[must_use]
    pub fn row(&self, key: &str) -> Option<&PartRow> {
        self.rows.iter().find(|r| r.key == key)
    }

    /// Adds `row`, in the place of one with the same key.
    pub fn put_row(&mut self, row: PartRow) {
        self.rows.retain(|r| r.key != row.key);
        self.rows.push(row);
        self.rows.sort_by(|a, b| a.key.cmp(&b.key));
    }

    /// Drops the rows whose keys are not in `used`.
    pub fn keep_rows(&mut self, used: &BTreeSet<&str>) {
        self.rows.retain(|r| used.contains(r.key.as_str()));
    }
}

impl PartLock {
    #[must_use]
    pub fn face(&self, component: &str, face: &str, key: &str) -> Option<&LockedFace> {
        (self.faces.iter()).find(|f| f.component == component && f.face == face && f.key == key)
    }

    /// Adds what was measured of faces no part is mounted on yet, for a preview
    /// of one that is. A row that is here stays.
    pub fn lend_faces(&mut self, rows: Vec<LockedFace>) {
        for r in rows {
            if self.face(&r.component, &r.face, &r.key).is_none() {
                self.faces.push(r);
            }
        }
    }

    /// Adds `row`, in the place of every other row of its face.
    pub fn put_face(&mut self, row: LockedFace) {
        (self.faces).retain(|f| (&f.component, &f.face) != (&row.component, &row.face));
        self.faces.push(row);
        (self.faces).sort_by(|a, b| (&a.component, &a.face).cmp(&(&b.component, &b.face)));
    }

    /// The file. One text for one content: fixed order, one line for each
    /// fact, so that a rebuilt part is a small diff.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = format!("{HEADER}format = {}\n", self.format);
        for (id, p) in &self.parts {
            let at = format!("parts.{}", key(id));
            let _ = write!(out, "\n[{at}]\n");
            if !p.name.is_empty() {
                let _ = writeln!(out, "name = {}", text(&p.name));
            }
            let _ = write!(
                out,
                "document = {}\nrecord = {}\nuses = [{}]\n",
                text(&p.document),
                text(&p.record),
                p.uses
                    .iter()
                    .map(|u| text(u))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            if !p.params.is_empty() {
                let _ = write!(out, "\n[{at}.params]\n");
                for (name, v) in &p.params {
                    let _ = writeln!(
                        out,
                        "{} = {{ value = {}, dim = {} }}",
                        key(name),
                        text(&v.value),
                        text(v.dim.name())
                    );
                }
            }
            for r in &p.rows {
                out.push('\n');
                write_row(&mut out, &format!("{at}.rows"), r);
            }
        }
        for f in &self.faces {
            let _ = write!(
                out,
                "\n[[faces]]\ncomponent = {}\nface = {}\nkey = {}\npin = {}\nframe = {}\n",
                text(&f.component),
                text(&f.face),
                text(&f.key),
                text(&f.pin),
                frame(&f.frame),
            );
        }
        out
    }
}

/// One row as an entry of the array of tables `at`.
pub(super) fn write_row(out: &mut String, at: &str, r: &PartRow) {
    let _ = write!(
        out,
        "[[{at}]]\nkey = {}\npin = {}\nbodies = {}\nvolume = {}\narea = {}\n",
        text(&r.key),
        text(&r.pin),
        r.bodies,
        number(r.volume),
        number(r.area),
    );
    for (name, v) in [
        ("center", &r.center[..]),
        ("inertia", &r.inertia),
        ("min", &r.min),
        ("max", &r.max),
    ] {
        let _ = writeln!(out, "{name} = {}", numbers(v));
    }
    let _ = writeln!(
        out,
        "names = {{ count = {}, hash = {} }}",
        r.names.count,
        text(&r.names.hash)
    );
    if !r.inputs.is_empty() {
        let _ = write!(out, "\n[{at}.inputs]\n");
        for (name, v) in &r.inputs {
            let _ = writeln!(out, "{} = {}", key(name), text(v));
        }
    }
    if !r.frames.is_empty() {
        let _ = write!(out, "\n[{at}.frames]\n");
        for (id, f) in &r.frames {
            let _ = writeln!(out, "{} = {}", key(id), frame(f));
        }
    }
    for l in &r.looks {
        let _ = write!(out, "\n[[{at}.looks]]\n");
        for (name, of) in [("bodies", &l.bodies), ("faces", &l.faces)] {
            if !of.is_empty() {
                let of: Vec<String> = of.iter().map(|n| text(n)).collect();
                let _ = writeln!(out, "{name} = [{}]", of.join(", "));
            }
        }
        let _ = writeln!(out, "look = {{ {} }}", look(&l.look));
    }
}

fn look(a: &Appearance) -> String {
    let said = |v: &Option<String>| v.as_ref().map(|v| text(v));
    let part = |v: Option<f64>| v.map(number);
    let all = [
        ("color", said(&a.color)),
        ("roughness", part(a.roughness)),
        ("metalness", part(a.metalness)),
        ("transmission", part(a.transmission)),
        ("refractive_index", part(a.refractive_index)),
        ("tint", said(&a.tint)),
        ("emission", said(&a.emission)),
        ("emission_strength", part(a.emission_strength)),
    ];
    let given = all
        .into_iter()
        .filter_map(|(k, v)| Some(format!("{k} = {}", v?)));
    given.collect::<Vec<_>>().join(", ")
}

fn frame(PartFrame { origin, x, z }: &PartFrame) -> String {
    format!(
        "{{ origin = {}, x = {}, z = {} }}",
        numbers(origin),
        numbers(x),
        numbers(z)
    )
}

/// The shortest text that reads back as `x`. `Debug` always has a point or an
/// exponent, which TOML needs to see a float.
fn number(x: f64) -> String {
    format!("{x:?}")
}

fn numbers(v: &[f64]) -> String {
    let v: Vec<String> = v.iter().map(|x| number(*x)).collect();
    format!("[{}]", v.join(", "))
}

fn key(k: &str) -> String {
    let bare = !k.is_empty()
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if bare { k.to_owned() } else { text(k) }
}

/// A TOML string.
fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
