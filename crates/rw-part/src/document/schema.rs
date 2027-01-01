//! The feature table as JSON Schema, for whoever writes features without
//! seeing a dialog.

use serde_json::{Map, Value as Json, json};

use super::def::{FeatureDef, FeatureKind, FieldDef, FieldType, Limit, Preset, RefKind, When};
use super::read::PICKS;
use super::sketch::{
    ALIGN, ALONG, CONSTRAINTS, DIMENSIONS, ENTITIES, KindDef, On, PROJECTED, RuleDef, SHAPES,
};
use super::value::{QuantityKind, Value};
use super::{FieldValue, SIDES};

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

/// The schema of one feature as an edit gives it: its kind and its fields.
#[must_use]
pub fn feature_schema(kind: FeatureKind) -> Json {
    let mut defs = Defs::default();
    let mut out = feature(kind.def(), &mut defs);
    out.insert("$schema".into(), DRAFT.into());
    out.insert("$defs".into(), defs.0.into());
    out.into()
}

/// The schema of the "add feature" operation of a batch of edits. The feature
/// gets its id from whoever applies the batch.
#[must_use]
pub fn add_feature_schema() -> Json {
    let mut defs = Defs::default();
    let kinds: Vec<Json> = FeatureKind::ALL
        .iter()
        .map(|k| {
            let schema = feature(k.def(), &mut defs);
            defs.add(&format!("feature_{}", k.name()), schema.into())
        })
        .collect();
    json!({
        "$schema": DRAFT,
        "type": "object",
        "description": "Adds a feature to a part.",
        "properties": {
            "op": { "const": "add_feature" },
            "name": {
                "type": "string",
                "minLength": 1,
                "description": "What to call it. Left out: its kind and a number.",
            },
            "after": {
                "type": "string",
                "description": "The id of the feature it comes after. Left out: the end of the list.",
            },
            "before": {
                "type": "string",
                "description": "The id of the feature it comes before.",
            },
            "feature": { "oneOf": kinds },
        },
        "required": ["op", "feature"],
        "additionalProperties": false,
        "$defs": defs.0,
    })
}

/// Schemas used more than once, by name.
#[derive(Default)]
struct Defs(Map<String, Json>);

impl Defs {
    fn add(&mut self, name: &str, schema: Json) -> Json {
        self.0.entry(name).or_insert(schema);
        json!({ "$ref": format!("#/$defs/{name}") })
    }
}

fn object(properties: Map<String, Json>, required: Vec<&str>) -> Map<String, Json> {
    let Json::Object(m) = json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    }) else {
        return Map::new();
    };
    m
}

/// `schema` with a description.
fn told(mut schema: Json, what: &str) -> Json {
    if let Json::Object(m) = &mut schema {
        m.insert("description".into(), what.into());
    }
    schema
}

fn feature(def: &FeatureDef, defs: &mut Defs) -> Map<String, Json> {
    let mut properties = Map::new();
    let mut required = vec!["kind"];
    properties.insert("kind".into(), json!({ "const": def.kind.name() }));
    for d in def.fields {
        properties.insert(d.name.into(), field(d, defs));
        if d.default.is_none() && d.when.is_empty() {
            required.push(d.name);
        }
    }
    if def.kind == FeatureKind::Sketch {
        sketch(&mut properties, defs);
    }
    let mut out = object(properties, required);
    out.insert("title".into(), def.title.into());
    out.insert("description".into(), def.summary.into());

    // Fields that share their conditions share a rule.
    let mut rules: Vec<(&[When], Vec<&FieldDef>)> = Vec::new();
    for d in def.fields.iter().filter(|d| !d.when.is_empty()) {
        match rules.iter_mut().find(|(when, _)| *when == d.when) {
            Some((_, fields)) => fields.push(d),
            None => rules.push((d.when, vec![d])),
        }
    }
    let rules: Vec<Json> = rules
        .into_iter()
        .map(|(when, fields)| {
            let needed: Vec<&str> = (fields.iter())
                .filter(|d| d.default.is_none())
                .map(|d| d.name)
                .collect();
            let ruled_out: Map<String, Json> = fields
                .iter()
                .map(|d| (d.name.to_owned(), Json::Bool(false)))
                .collect();
            let holds: Vec<Json> = when.iter().map(|w| condition(def, w)).collect();
            json!({
                "if": { "allOf": holds },
                "then": { "required": needed },
                "else": { "properties": ruled_out },
            })
        })
        .collect();
    if !rules.is_empty() {
        out.insert("allOf".into(), rules.into());
    }
    out
}

/// Holds for a feature that meets `w`.
fn condition(def: &FeatureDef, w: &When) -> Json {
    let Some(d) = def.field(w.field) else {
        return Json::Bool(false);
    };
    let (has, by_default) = match (d.ty, d.default) {
        (FieldType::Boolean, default) => {
            let is: Vec<bool> = w.is.iter().map(|v| *v == "true").collect();
            let by_default = matches!(default, Some(Preset::Boolean(b)) if is.contains(&b));
            (json!({ "enum": is }), by_default)
        }
        (FieldType::Reference { .. }, default) => {
            let any: Vec<Json> = w.is.iter().map(|k| json!({ "required": [k] })).collect();
            let by_default =
                matches!(default, Some(Preset::Reference(k, _)) if w.is.contains(&k.key()));
            (json!({ "anyOf": any }), by_default)
        }
        (_, default) => {
            let by_default = matches!(default, Some(Preset::Choice(c)) if w.is.contains(&c));
            (json!({ "enum": w.is }), by_default)
        }
    };
    let mut out = json!({ "properties": { w.field: has } });
    if !by_default && let Json::Object(m) = &mut out {
        m.insert("required".into(), json!([w.field]));
    }
    out
}

fn field(d: &FieldDef, defs: &mut Defs) -> Json {
    let mut schema = match d.ty {
        FieldType::Quantity { quantity } => number(quantity, d.min, d.max),
        FieldType::Boolean => json!({ "type": "boolean" }),
        FieldType::Text => json!({ "type": "string" }),
        FieldType::Choice { options } => options_of(options.iter().map(|o| (o.name, o.summary))),
        FieldType::Reference {
            of, max: Some(1), ..
        } => any_of(of, defs),
        FieldType::Reference { of, min, max } => {
            let mut s = json!({ "type": "array", "items": any_of(of, defs), "minItems": min });
            if let (Some(max), Json::Object(m)) = (max, &mut s) {
                m.insert("maxItems".into(), max.into());
            }
            s
        }
        FieldType::Profiles => {
            let region = object(
                Map::from_iter([
                    (
                        "outer".into(),
                        told(id_list(1, None), "The curves around the region."),
                    ),
                    (
                        "holes".into(),
                        json!({ "type": "array", "items": id_list(1, None), "description": "The curves around each hole in it." }),
                    ),
                    (
                        "sides".into(),
                        json!({ "type": "array", "items": { "enum": SIDES }, "description": "For each curve of `outer`, the side the region lies on. Needed where curves cross." }),
                    ),
                ]),
                vec!["outer"],
            );
            let mut s = object(
                Map::from_iter([
                    (
                        "sketch".into(),
                        json!({ "type": "string", "description": "The id of the sketch." }),
                    ),
                    (
                        "pick".into(),
                        options_of(
                            [
                                (
                                    PICKS[0],
                                    "All material drawn: an outline inside another is its hole.",
                                ),
                                (PICKS[1], "Every closed region, those inside others too."),
                                (PICKS[2], "Those listed in `regions`."),
                            ]
                            .into_iter(),
                        ),
                    ),
                    (
                        "regions".into(),
                        json!({ "type": "array", "items": region, "minItems": 1 }),
                    ),
                ]),
                vec!["sketch"],
            );
            s.insert(
                "if".into(),
                json!({ "properties": { "pick": { "const": PICKS[2] } }, "required": ["pick"] }),
            );
            s.insert("then".into(), json!({ "required": ["regions"] }));
            s.insert("else".into(), json!({ "properties": { "regions": false } }));
            s.into()
        }
    };
    let mut what = d.summary.to_owned();
    for w in d.when {
        what.push_str(&format!(
            " Only when `{}` is {}.",
            w.field,
            w.is.join(" or ")
        ));
    }
    if let Json::Object(m) = &mut schema {
        m.insert("title".into(), d.title.into());
        if let Some(p) = d.default {
            m.insert("default".into(), default(p));
        }
        // An option list has already told what its options are.
        if let Some(options) = m.get("description").and_then(Json::as_str) {
            what = format!("{what} {options}");
        }
        m.insert("description".into(), what.into());
    }
    schema
}

fn default(p: Preset) -> Json {
    match FieldValue::from(p) {
        FieldValue::Quantity(Value::Number(n)) => n.into(),
        FieldValue::Quantity(v) => v.to_string().into(),
        FieldValue::Boolean(b) => b.into(),
        FieldValue::Text(t) => t.into(),
        FieldValue::Choice(c) => c.into(),
        FieldValue::References(r) => match r.first() {
            Some(r) => json!({ r.kind.key(): r.name }),
            None => json!([]),
        },
        FieldValue::Profiles(_) => Json::Null,
    }
}

fn options_of<'a>(options: impl Iterator<Item = (&'a str, &'a str)>) -> Json {
    let (names, words): (Vec<&str>, Vec<String>) =
        options.map(|(n, s)| (n, format!("{n}: {s}"))).unzip();
    json!({ "enum": names, "description": words.join(" ") })
}

/// A number with its unit, or an expression.
fn number(kind: QuantityKind, min: Option<Limit>, max: Option<Limit>) -> Json {
    let (form, plain) = match kind {
        QuantityKind::Length => ("A length with its unit (\"54 mm\")", json!({ "const": 0 })),
        QuantityKind::Angle => ("An angle with its unit (\"45 deg\")", json!({ "const": 0 })),
        QuantityKind::Count => ("A whole number", json!({ "type": "integer", "minimum": 0 })),
        QuantityKind::Ratio => ("A plain number", json!({ "type": "number" })),
    };
    let unit = kind.unit();
    let mut plain = plain;
    let mut what = format!(
        "{form}, or an expression (\"= params.width / 2\"; the rocket is rocket.params.<name> and c.<id>.<field>)."
    );
    for (limit, open, closed, open_key, closed_key) in [
        (min, "Above", "At least", "exclusiveMinimum", "minimum"),
        (max, "Below", "At most", "exclusiveMaximum", "maximum"),
    ] {
        let Some(l) = limit else { continue };
        let word = if l.inclusive { closed } else { open };
        what.push_str(&format!(
            " {word} {}{}{unit}.",
            l.value,
            if unit.is_empty() { "" } else { " " }
        ));
        if let (true, Json::Object(m)) = (unit.is_empty(), &mut plain) {
            m.insert(
                if l.inclusive { closed_key } else { open_key }.into(),
                l.value.into(),
            );
        }
    }
    let text = if unit.is_empty() {
        json!({ "type": "string", "pattern": "^\\s*=" })
    } else {
        json!({ "type": "string" })
    };
    json!({
        "anyOf": [text, plain],
        "description": what,
        rw_units::X_UNIT_DIMENSION: kind.dimension().name(),
        rw_units::X_EXPR: true,
    })
}

fn any_of(of: &[RefKind], defs: &mut Defs) -> Json {
    let refs: Vec<Json> = of.iter().map(|k| reference(*k, false, defs)).collect();
    json!({ "anyOf": refs })
}

fn reference(k: RefKind, on_component: bool, defs: &mut Defs) -> Json {
    let mut properties = Map::from_iter([
        (
            k.key().to_owned(),
            json!({ "type": "string", "minLength": 1, "description": k.names() }),
        ),
        (
            "label".to_owned(),
            json!({ "type": "string", "description": "The same thing in words." }),
        ),
    ]);
    let mut name = format!("ref_{}", k.key());
    if on_component {
        name.push_str("_projected");
        properties.insert(
            "component".into(),
            json!({ "type": "string", "description": "The component of the rocket it is on. Left out: this part." }),
        );
    }
    defs.add(&name, object(properties, vec![k.key()]).into())
}

// ---- sketches -----------------------------------------------------------------

fn item_id() -> Json {
    json!({
        "type": "string",
        "pattern": "^[a-z]+[1-9][0-9]*$",
        "description": "Letters and a number, such as l3; each used once in the sketch.",
    })
}

fn id_list(min: usize, max: Option<usize>) -> Json {
    let mut s = json!({ "type": "array", "items": { "type": "string" }, "minItems": min });
    if let (Some(max), Json::Object(m)) = (max, &mut s) {
        m.insert("maxItems".into(), max.into());
    }
    s
}

fn sketch(properties: &mut Map<String, Json>, defs: &mut Defs) {
    let entities: Vec<Json> = ENTITIES.iter().map(|k| entity(k, defs)).collect();
    let constraints: Vec<Json> = CONSTRAINTS
        .iter()
        .map(|r| {
            let mut more = Map::new();
            let mut required = Vec::new();
            if r.name == "pierce" {
                let of = [RefKind::SketchCurve, RefKind::Edge, RefKind::Axis];
                more.insert("curve".into(), any_of(&of, defs));
                required.push("curve");
            }
            rule("constraint", r, more, required, defs)
        })
        .collect();
    let dimensions: Vec<Json> = DIMENSIONS
        .iter()
        .map(|r| {
            let quantity = if r.name == "angle" {
                QuantityKind::Angle
            } else {
                QuantityKind::Length
            };
            let zero = Limit {
                value: 0.0,
                inclusive: true,
            };
            let mut more = Map::from_iter([
                (
                    "name".into(),
                    json!({ "type": "string", "description": "What the size is called, such as Width." }),
                ),
                ("value".into(), number(quantity, Some(zero), None)),
                (
                    "driven".into(),
                    json!({ "type": "boolean", "default": false, "description": "Only shows what it measures; it has no `value` then." }),
                ),
            ]);
            if r.name == "distance" {
                more.insert(
                    "along".into(),
                    options_of(ALONG.iter().map(|k| (k.name, k.summary))),
                );
            }
            if r.name == "angle" {
                more.insert(
                    "supplement".into(),
                    json!({ "type": "boolean", "default": false, "description": "Measures the other angle the two lines make." }),
                );
            }
            rule("dimension", r, more, Vec::new(), defs)
        })
        .collect();
    let shapes = object(
        Map::from_iter([
            ("id".into(), item_id()),
            (
                "type".into(),
                options_of(SHAPES.iter().map(|k| (k.name, k.summary))),
            ),
            ("name".into(), json!({ "type": "string" })),
            (
                "members".into(),
                told(id_list(0, None), "The entities it is made of."),
            ),
        ]),
        vec!["id", "type"],
    );
    for (name, items, what) in [
        (
            "entities",
            json!({ "oneOf": entities }),
            "Points and curves. Every curve is given by points of the same list.",
        ),
        (
            "constraints",
            json!({ "oneOf": constraints }),
            "What the entities keep to. `of` lists entities, or origin, x_axis, y_axis.",
        ),
        (
            "dimensions",
            json!({ "oneOf": dimensions }),
            "The sizes of the drawing.",
        ),
        (
            "shapes",
            shapes.into(),
            "Entities that were drawn as one thing.",
        ),
    ] {
        properties.insert(
            name.into(),
            json!({ "type": "array", "items": items, "default": [], "description": what }),
        );
    }
}

/// A constraint or dimension: how many things it is put on follows from its
/// kind.
fn rule(
    what: &str,
    r: &RuleDef,
    more: Map<String, Json>,
    more_required: Vec<&str>,
    defs: &mut Defs,
) -> Json {
    let lens = || r.of.iter().map(|set| set.len());
    let sets: Vec<String> =
        r.of.iter()
            .map(|set| {
                set.iter()
                    .map(|on: &On| on.words())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .collect();
    let of = id_list(lens().min().unwrap_or(0), lens().max());
    let mut properties = Map::from_iter([
        ("id".into(), item_id()),
        ("type".into(), json!({ "const": r.name })),
        (
            "of".into(),
            told(of, &format!("In this order: {}.", sets.join("; or "))),
        ),
    ]);
    properties.extend(more);
    let mut required = vec!["id", "type", "of"];
    required.extend(more_required);
    let mut out = object(properties, required);
    out.insert("description".into(), r.summary.into());
    defs.add(&format!("{what}_{}", r.name), out.into())
}

fn entity(k: &KindDef, defs: &mut Defs) -> Json {
    let point = |what: &str| json!({ "type": "string", "description": what });
    let size = |what: &str| json!({ "type": "number", "exclusiveMinimum": 0, "description": what });
    let switch = || json!({ "type": "boolean", "default": false });
    let says = |mut of: Json, what: &str| {
        of["description"] = json!(what);
        of
    };
    // Name, schema, whether it must be given.
    let fields: Vec<(&str, Json, bool)> = match k.name {
        "point" => vec![(
            "at",
            json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "x and y in mm." }),
            true,
        )],
        "line" => vec![
            ("start", point("The id of a point."), true),
            ("end", point("The id of a point."), true),
        ],
        "circle" => vec![
            ("center", point("The id of a point."), true),
            (
                "radius",
                size("As drawn, in mm; a dimension sets it."),
                true,
            ),
        ],
        "arc" => vec![
            ("center", point("The id of a point."), true),
            ("start", point("The id of a point."), true),
            (
                "end",
                point("The id of a point, counter-clockwise from the start."),
                true,
            ),
        ],
        "ellipse" => vec![
            ("center", point("The id of a point."), true),
            (
                "major",
                point("The id of a point at one end of the long axis."),
                true,
            ),
            (
                "minor_radius",
                size("Half the short axis as drawn, in mm."),
                true,
            ),
        ],
        "spline" => vec![
            (
                "through",
                told(id_list(2, None), "The ids of its points."),
                true,
            ),
            ("closed", switch(), false),
        ],
        "text" => vec![
            ("at", point("The id of a point on the baseline."), true),
            ("text", json!({ "type": "string" }), true),
            (
                "font",
                point(
                    "`Liberation Sans`, which comes with RocketWright, or a font file of the project, as `lib/fonts/Name.ttf`.",
                ),
                true,
            ),
            ("height", number(QuantityKind::Length, None, None), true),
            ("turn", number(QuantityKind::Angle, None, None), false),
            (
                "align",
                options_of(ALIGN.iter().map(|k| (k.name, k.summary))),
                false,
            ),
            (
                "bold",
                says(
                    switch(),
                    "True for bold letters, where `font` has them: a bold font file, or a variable one. `Liberation Sans` has none, and none are made up.",
                ),
                false,
            ),
            (
                "italic",
                says(
                    switch(),
                    "True for letters that lean; a font without such letters has its own slanted.",
                ),
                false,
            ),
        ],
        _ => {
            let refs: Vec<Json> = (PROJECTED.iter())
                .map(|k| reference(*k, true, defs))
                .collect();
            let kinds: Vec<String> = (PROJECTED.iter())
                .map(|k| format!("\"{}\"", k.key()))
                .collect();
            let what = format!(
                "{{{}: \"<name>\"}}, with \"component\": \"<id>\" when it is on a component of the rocket. A face gives its whole outline.",
                kinds.join("|")
            );
            vec![("from", told(json!({ "anyOf": refs }), &what), true)]
        }
    };
    let mut properties = Map::from_iter([
        ("id".into(), item_id()),
        ("type".into(), json!({ "const": k.name })),
        (
            "construction".into(),
            json!({ "type": "boolean", "default": false, "description": "Helps to place other entities and bounds no profile." }),
        ),
    ]);
    let mut required = vec!["id", "type"];
    for (name, schema, needed) in fields {
        properties.insert(name.into(), schema);
        if needed {
            required.push(name);
        }
    }
    let mut out = object(properties, required);
    out.insert("description".into(), k.summary.into());
    defs.add(&format!("entity_{}", k.name), out.into())
}
