//! The part document: what `parts/<id>.part.toml` holds.
//!
//! A part is an ordered list of features with parameters. The file is TOML in
//! terms RocketWright owns; the CAD kernel's own document is made from it in
//! memory and never saved, so a file outlives any one kernel.
//!
//! - [`def`]: what each kind of feature is made of. The parser, the formatter
//!   and the schemas all read that table.
//! - [`sketch`], [`value`]: sketch content, and numbers with units.
//! - [`parse`] and [`format()`]: text to document and back. The text of a
//!   document is one text: keys in a fixed order, every option written out,
//!   units spelt one way. Comments stay with what they were written beside.
//! - [`PartDoc::content_hash`], [`PartDoc::record_hash`]: what the part is,
//!   and what a kernel wrote down about it, told apart.
//!
//! # Ids
//!
//! Every feature and sketch item has an id (`f3`, `l12`): letters and a
//! number, given once from the document's `next_id` and never given again, so
//! a name made from one never comes to mean something else. Names are for
//! people and can change; positions mean nothing.

pub mod def;
pub mod draw;
mod example;
mod polygon;
mod read;
mod schema;
pub mod sketch;
mod tree;
pub mod value;
mod write;

use std::collections::{BTreeMap, BTreeSet};

use rw_model::diag::Diagnostic;
use rw_model::parts::{LockedParam, LockedPart, USES_COMPONENT, USES_PART};
use serde_json::{Map, Value as Json};

pub use def::{
    Choice, FeatureDef, FeatureKind, FieldDef, FieldType, KINDS, MAX_HELIX_TURNS, MAX_THREAD_TURNS,
    Preset, RefKind,
};
pub use example::example;
pub use polygon::{Across, RegularPolygon};
pub use read::{appearance_from_json, feature_from_json, parse, validate};
pub use schema::{add_feature_schema, feature_schema};
pub use sketch::Sketch;
pub use value::{QuantityKind, Value};
pub use write::{appearance_to_json, feature_to_json, format, format_text, to_json};

/// The format this version writes, and the newest it reads.
pub const FORMAT: u32 = 1;
/// The folder part documents live in, and what their file names end with.
pub const DIR: &str = "parts/";
pub const SUFFIX: &str = ".part.toml";

/// No id has a greater number: every one below it is a number exactly in JSON
/// too, and there is room to count on.
const MAX_ID: u64 = 9_000_000_000_000_000;

/// The path of the document `id`.
#[must_use]
pub fn path_of(id: &str) -> String {
    format!("{DIR}{id}{SUFFIX}")
}

/// The document id a path stands for: `None` when it is not
/// `parts/<id>.part.toml` with an id spelt as component ids are.
#[must_use]
pub fn id_of(path: &str) -> Option<&str> {
    path.strip_prefix(DIR)?
        .strip_suffix(SUFFIX)
        .filter(|id| rw_model::patch::valid_id(id))
}

/// Whether `id` is spelt as the id of a feature or sketch item: lower-case
/// letters, then a number without leading zeros.
#[must_use]
pub fn is_item_id(id: &str) -> bool {
    id_number(id).is_some() && id.starts_with(|c: char| c.is_ascii_lowercase())
}

/// The number at the end of an item's id.
fn id_number(id: &str) -> Option<u64> {
    let digits = id.trim_start_matches(|c: char| c.is_ascii_lowercase());
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| *n <= MAX_ID)
}

/// A part document.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PartDoc {
    pub name: String,
    pub description: String,
    /// The number the next id gets. Every id in the document is below it.
    pub next_id: u64,
    pub params: BTreeMap<String, Param>,
    /// In the order they are built.
    pub features: Vec<Feature>,
    pub appearances: Vec<Appearance>,
    comments: Comments,
}

/// Comments by the place they belong to (a pointer that uses ids, so they
/// follow a feature that moves).
type Comments = BTreeMap<String, tree::Note>;

/// `[params.<name>]`: a number the part is driven by.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub value: Value,
    pub kind: QuantityKind,
    pub description: String,
}

/// One entry of the feature list.
#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    pub id: String,
    pub name: String,
    pub kind: FeatureKind,
    pub suppressed: bool,
    /// By [`FieldDef::name`]. See [`Feature::settle`].
    pub fields: BTreeMap<&'static str, FieldValue>,
    /// What is drawn, for a sketch.
    pub sketch: Option<Sketch>,
    /// What the kernel's adapter wrote down about this feature. Nothing else
    /// reads it, and it is not part of what the document says. The file has no
    /// `null`: one is left out when it is written.
    pub record: Option<Map<String, Json>>,
}

/// What a field holds, as its [`FieldType`] says.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Quantity(Value),
    Boolean(bool),
    Text(String),
    Choice(&'static str),
    /// One reference for a field that takes one.
    References(Vec<Reference>),
    Profiles(Profiles),
}

/// Something a feature points at.
#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    pub kind: RefKind,
    /// A persistent name, or an id. A persistent name is the kernel
    /// adapter's; nothing else may read meaning into it.
    pub name: String,
    /// The same thing in words, as it was when it was picked.
    pub label: String,
    /// The component of the rocket it is on, for a projected edge that is not
    /// the part's own.
    pub component: Option<String>,
}

impl Reference {
    #[must_use]
    pub fn new(kind: RefKind, name: impl Into<String>) -> Reference {
        Reference {
            kind,
            name: name.into(),
            label: String::new(),
            component: None,
        }
    }

    /// The feature the reference names by id, if its kind does.
    #[must_use]
    pub fn feature_id(&self) -> Option<&str> {
        match self.kind {
            RefKind::Plane
            | RefKind::Axis
            | RefKind::Point
            | RefKind::Frame
            | RefKind::Sketch
            | RefKind::Feature => {
                (!self.kind.built_in().contains(&self.name.as_str())).then_some(&self.name)
            }
            RefKind::SketchPoint | RefKind::SketchCurve => {
                self.name.split_once('/').map(|(sketch, _)| sketch)
            }
            RefKind::Face
            | RefKind::Edge
            | RefKind::Vertex
            | RefKind::Body
            | RefKind::Component
            | RefKind::Part => None,
        }
    }
}

/// Closed regions of a sketch.
#[derive(Debug, Clone, PartialEq)]
pub struct Profiles {
    /// The sketch's id.
    pub sketch: String,
    pub pick: Pick,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// Everything drawn, an outline inside another being its hole.
    Material,
    /// Every closed region, those inside others too.
    EveryRegion,
    Regions(Vec<Region>),
}

/// A region by the curves around it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Region {
    pub outer: Vec<String>,
    pub holes: Vec<Vec<String>>,
    /// For each curve of `outer`, the side of it the region lies on; empty
    /// when the curves alone tell. It is needed where curves cross, as when a
    /// line cuts a circle in two halves with the same curves around them.
    pub sides: Vec<&'static str>,
}

/// The sides of a curve: of a circle or arc, then of a line from its start.
pub const SIDES: [&str; 4] = ["inside", "outside", "left", "right"];

/// How bodies or faces look. It changes pictures and coloured exports, never
/// the shape or the mass. A later entry wins, and what an entry leaves out
/// comes from the body's look, then the component's material.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Appearance {
    /// Faces or bodies.
    pub on: Vec<Reference>,
    /// `#rrggbb`.
    pub color: Option<String>,
    /// 0 to 1.
    pub roughness: Option<f64>,
    /// 0 to 1.
    pub metalness: Option<f64>,
    /// How much light passes through, 0 to 1.
    pub transmission: Option<f64>,
    /// 1 to 3.
    pub refractive_index: Option<f64>,
    /// `#rrggbb`: the colour light takes on inside.
    pub tint: Option<String>,
    /// `#rrggbb`: the colour it gives off.
    pub emission: Option<String>,
    /// How strongly, 1 being as bright as white paper in daylight.
    pub emission_strength: Option<f64>,
}

impl PartDoc {
    /// An empty part.
    #[must_use]
    pub fn new(name: impl Into<String>) -> PartDoc {
        PartDoc {
            name: name.into(),
            next_id: 1,
            ..PartDoc::default()
        }
    }

    /// Takes the next id, with `prefix` before its number.
    pub fn take_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}{}", self.next_id);
        self.next_id += 1;
        id
    }

    /// The id for a new feature. One that is the name of a feature is passed
    /// over: whoever says it means that feature.
    pub fn new_feature_id(&mut self) -> String {
        loop {
            let id = self.take_id("f");
            if self.features.iter().all(|f| f.name != id) {
                return id;
            }
        }
    }

    /// Raises `next_id` above every id in the document. For whoever puts in a
    /// feature whose sketch came with ids of its own.
    pub fn count_ids(&mut self) {
        let drawn = self.features.iter().filter_map(|f| f.sketch.as_ref());
        let used = (self.features.iter().map(|f| f.id.as_str()))
            .chain(drawn.flat_map(Sketch::ids))
            .filter_map(id_number)
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(used + 1);
    }

    /// Gives what `on` names the look `look`, or none. What had another look
    /// loses it, and a look that is on nothing any more goes. Its comments go
    /// too, or to the look that takes its place.
    pub fn paint(&mut self, on: &[Reference], look: Option<Appearance>) {
        let named = |r: &Reference| on.iter().any(|n| n.kind == r.kind && n.name == r.name);
        let mut comments = std::mem::take(&mut self.comments);
        let put = |comments: &mut Comments, notes: Comments, i: usize| {
            for (at, note) in notes {
                let place = format!("/appearances/{i}{at}");
                comments.entry(place).or_default().join(note);
            }
        };
        let mut replaced = Comments::new();
        let mut kept: Vec<Appearance> = Vec::new();
        let mut moved = Comments::new();
        for (i, mut a) in std::mem::take(&mut self.appearances)
            .into_iter()
            .enumerate()
        {
            let head = format!("/appearances/{i}");
            let notes: Comments = comments
                .iter()
                .filter_map(|(at, note)| {
                    let rest = at.strip_prefix(&head)?;
                    (rest.is_empty() || rest.starts_with('/'))
                        .then(|| (rest.to_owned(), note.clone()))
                })
                .collect();
            a.on.retain(|r| !named(r));
            if a.on.is_empty() {
                for (at, note) in notes {
                    replaced.entry(at).or_default().join(note);
                }
            } else {
                put(&mut moved, notes, kept.len());
                kept.push(a);
            }
        }
        if let Some(look) = look {
            put(&mut moved, replaced, kept.len());
            kept.push(look);
        }
        comments.retain(|at, _| !at.starts_with("/appearances/"));
        comments.extend(moved);
        self.comments = comments;
        self.appearances = kept;
    }

    /// A name no feature has: `Fillet`, then `Fillet 2`, and so on.
    #[must_use]
    pub fn free_name(&self, base: &str) -> String {
        let taken = |n: &str| self.features.iter().any(|f| f.name == n);
        if !taken(base) {
            return base.to_owned();
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|n| !taken(n))
            .unwrap_or_default()
    }

    #[must_use]
    pub fn feature(&self, id: &str) -> Option<&Feature> {
        self.features.iter().find(|f| f.id == id)
    }

    pub fn feature_mut(&mut self, id: &str) -> Option<&mut Feature> {
        self.features.iter_mut().find(|f| f.id == id)
    }

    /// The feature a person calls `name`.
    #[must_use]
    pub fn feature_named(&self, name: &str) -> Option<&Feature> {
        self.features.iter().find(|f| f.name == name)
    }

    /// Every value in the document with the pointer to it and what it
    /// measures: parameters, then features in order.
    #[must_use]
    pub fn values(&self) -> Vec<(String, QuantityKind, &Value)> {
        let mut out: Vec<(String, QuantityKind, &Value)> = self
            .params
            .iter()
            .map(|(name, p)| (format!("/params/{name}/value"), p.kind, &p.value))
            .collect();
        for (i, f) in self.features.iter().enumerate() {
            for d in f.kind.def().fields {
                if let (FieldType::Quantity { quantity }, Some(FieldValue::Quantity(v))) =
                    (d.ty, f.fields.get(d.name))
                {
                    out.push((format!("/features/{i}/{}", d.name), quantity, v));
                }
            }
            let Some(sk) = &f.sketch else { continue };
            for (n, e) in sk.entities.iter().enumerate() {
                if let sketch::Geometry::Text { height, turn, .. } = &e.geometry {
                    let at = format!("/features/{i}/entities/{n}");
                    out.push((format!("{at}/height"), QuantityKind::Length, height));
                    out.push((format!("{at}/turn"), QuantityKind::Angle, turn));
                }
            }
            for (n, d) in sk.dimensions.iter().enumerate() {
                if let Some(v) = &d.value {
                    let at = format!("/features/{i}/dimensions/{n}/value");
                    out.push((at, d.quantity(), v));
                }
            }
        }
        out
    }

    /// What the part reads from the rocket (`rocket.params.<name>`,
    /// `c.<id>.<field>`), sorted, without repeats.
    #[must_use]
    pub fn rocket_refs(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .values()
            .into_iter()
            .flat_map(|(_, _, v)| v.refs())
            .filter(|r| !r.starts_with("params."))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Every reference in the document, looks aside.
    pub fn references(&self) -> impl Iterator<Item = &Reference> {
        self.features.iter().flat_map(|f| {
            let fields = f.fields.values().flat_map(|v| match v {
                FieldValue::References(r) => r.as_slice(),
                _ => &[],
            });
            let drawn = f.sketch.iter().flat_map(|sk| {
                let projected = sk.entities.iter().filter_map(|e| match &e.geometry {
                    sketch::Geometry::Projected { from } => Some(from),
                    _ => None,
                });
                projected.chain(sk.constraints.iter().filter_map(|c| c.curve.as_ref()))
            });
            fields.chain(drawn)
        })
    }

    /// What the part lock says of this document (`rw_model::parts`): enough
    /// for an evaluator to tell which of its rows is current. No rows.
    #[must_use]
    pub fn lock_header(&self) -> LockedPart {
        let mut uses: Vec<String> = (self.values().into_iter())
            .filter(|(at, _, _)| !at.starts_with("/params/"))
            .flat_map(|(_, _, v)| v.refs())
            .filter(|r| !r.starts_with("params."))
            .collect();
        for r in self.references() {
            let component = match r.kind {
                RefKind::Component => Some(&r.name),
                _ => r.component.as_ref(),
            };
            uses.extend(component.map(|c| format!("{USES_COMPONENT}{c}")));
            if r.kind == RefKind::Part {
                uses.push(format!("{USES_PART}{}", r.name));
            }
        }
        uses.sort();
        uses.dedup();
        LockedPart {
            name: self.name.clone(),
            document: self.content_hash(),
            record: self.record_hash(),
            uses,
            params: (self.params.iter())
                .map(|(name, p)| {
                    let value = LockedParam {
                        value: p.value.to_string(),
                        dim: p.kind.dimension(),
                    };
                    (name.clone(), value)
                })
                .collect(),
            rows: Vec::new(),
        }
    }

    /// The fonts its texts name, but for the one that is always there.
    #[must_use]
    pub fn fonts(&self) -> BTreeSet<&str> {
        let entities =
            (self.features.iter()).flat_map(|f| f.sketch.iter().flat_map(|s| &s.entities));
        entities
            .filter_map(|e| match &e.geometry {
                sketch::Geometry::Text { font, .. } => Some(font.as_str()),
                _ => None,
            })
            .filter(|f| *f != sketch::SHIPPED_FONT)
            .collect()
    }

    /// Hash of everything the document says: not the records, and not the
    /// comments.
    #[must_use]
    pub fn content_hash(&self) -> String {
        write::hash("content", &write::content(self))
    }

    /// Hash of the records alone. It does not depend on the order of the
    /// features.
    #[must_use]
    pub fn record_hash(&self) -> String {
        write::hash("record", &write::records(self))
    }

    /// What is wrong with a document that reads well: references to features
    /// that are not there, not yet there, or of another kind, parameters that
    /// do not exist, and numbers outside their range. Such a part is kept and
    /// can be edited; it does not build whole.
    #[must_use]
    pub fn check(&self) -> Vec<Diagnostic> {
        read::check(self, &BTreeMap::new())
    }

    /// [`PartDoc::check`], and whether what the expressions come to is in
    /// range. `values` is by the pointers of [`PartDoc::values`], in mm,
    /// degrees and plain numbers.
    #[must_use]
    pub fn check_with(&self, values: &BTreeMap<String, f64>) -> Vec<Diagnostic> {
        read::check(self, values)
    }
}

impl sketch::Dimension {
    /// What the dimension measures.
    #[must_use]
    pub fn quantity(&self) -> QuantityKind {
        if self.kind == "angle" {
            QuantityKind::Angle
        } else {
            QuantityKind::Length
        }
    }
}

impl Feature {
    /// A feature with every default filled in. Fields without one are left
    /// for the caller.
    #[must_use]
    pub fn new(kind: FeatureKind, id: impl Into<String>, name: impl Into<String>) -> Feature {
        let mut f = Feature {
            id: id.into(),
            name: name.into(),
            kind,
            suppressed: false,
            fields: BTreeMap::new(),
            sketch: (kind == FeatureKind::Sketch).then(Sketch::default),
            record: None,
        };
        f.settle();
        f
    }

    /// Whether the field exists with the options the feature has now.
    #[must_use]
    pub fn applies(&self, field: &FieldDef) -> bool {
        field.when.iter().all(|w| {
            let have = match self.fields.get(w.field) {
                Some(FieldValue::Choice(c)) => c,
                Some(FieldValue::Boolean(true)) => "true",
                Some(FieldValue::Boolean(false)) => "false",
                Some(FieldValue::References(r)) if r.len() == 1 => r[0].kind.key(),
                _ => return false,
            };
            w.is.contains(&have)
        })
    }

    /// Puts the fields in order after an option changed: drops those that no
    /// longer exist and gives new ones their default. A field that needs a
    /// value and has none is left out, and returned.
    pub fn settle(&mut self) -> Vec<&'static FieldDef> {
        let mut missing = Vec::new();
        for d in self.kind.def().fields {
            if !self.applies(d) {
                self.fields.remove(d.name);
            } else if !self.fields.contains_key(d.name) {
                match d.default {
                    Some(v) => {
                        self.fields.insert(d.name, FieldValue::from(v));
                    }
                    None => missing.push(d),
                }
            }
        }
        missing
    }

    #[must_use]
    pub fn value(&self, field: &str) -> Option<&Value> {
        match self.fields.get(field) {
            Some(FieldValue::Quantity(v)) => Some(v),
            _ => None,
        }
    }

    /// A switch; `false` when the field does not exist.
    #[must_use]
    pub fn flag(&self, field: &str) -> bool {
        matches!(self.fields.get(field), Some(FieldValue::Boolean(true)))
    }

    #[must_use]
    pub fn choice(&self, field: &str) -> Option<&'static str> {
        match self.fields.get(field) {
            Some(FieldValue::Choice(c)) => Some(c),
            _ => None,
        }
    }

    #[must_use]
    pub fn text(&self, field: &str) -> Option<&str> {
        match self.fields.get(field) {
            Some(FieldValue::Text(t)) => Some(t),
            _ => None,
        }
    }

    /// The references of a field; empty when it does not exist.
    #[must_use]
    pub fn references(&self, field: &str) -> &[Reference] {
        match self.fields.get(field) {
            Some(FieldValue::References(r)) => r,
            _ => &[],
        }
    }

    /// The reference of a field that takes one.
    #[must_use]
    pub fn reference(&self, field: &str) -> Option<&Reference> {
        self.references(field).first()
    }

    #[must_use]
    pub fn profiles(&self) -> Option<&Profiles> {
        self.fields.values().find_map(|v| match v {
            FieldValue::Profiles(p) => Some(p),
            _ => None,
        })
    }
}

impl From<Preset> for FieldValue {
    fn from(d: Preset) -> FieldValue {
        match d {
            Preset::Quantity(t) => FieldValue::Quantity(Value::Quantity(t.to_owned())),
            Preset::Boolean(b) => FieldValue::Boolean(b),
            Preset::Text(t) => FieldValue::Text(t.to_owned()),
            Preset::Choice(c) => FieldValue::Choice(c),
            Preset::Reference(kind, name) => {
                FieldValue::References(vec![Reference::new(kind, name)])
            }
            Preset::Empty => FieldValue::References(Vec::new()),
        }
    }
}
