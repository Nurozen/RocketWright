//! `part_help`: how to write a feature or an op. An answer is read by a model
//! at every use, so it is a line for each field and one example, with the rest
//! under a topic of its own. The JSON Schema of the same definitions comes only
//! when it is asked for, as the dialogs of the app do.

use rw_api::{
    ApiError, ApiErrorCode, PartHelpAnswer, PartHelpIn, PartHelpOut, PartHelpTopic, PartOpHelp,
};
use rw_part::document::sketch::{
    ALONG, CONSTRAINTS, DIMENSIONS, ENTITIES, KindDef, On, RuleDef, SHAPES, SHIPPED_FONT,
};
use rw_part::document::{
    FeatureDef, FeatureKind, FieldDef, FieldType, KINDS, Preset, QuantityKind, RefKind, example,
    feature_schema,
};
use serde_json::{Value, json};

use super::find::of_the_shape;
use super::{err, with_hint};

/// What is under a topic of its own, because few uses of a kind need it.
const MORE: [(&str, &str); 5] = [
    (
        "profiles",
        "Which regions of a sketch a feature uses, when that is not all that is drawn.",
    ),
    ("sketch_entities", "The points and curves of a sketch."),
    (
        "sketch_constraints",
        "What the things in a sketch keep to, and what each is put on.",
    ),
    (
        "sketch_dimensions",
        "The sizes of a sketch, and what each is put on.",
    ),
    (
        "sketch_shapes",
        "Slots, polygons and other things drawn as one.",
    ),
];

/// A note of its own, so that several topics in one answer have it once.
const EXPRESSION: &str = "A value can also be an expression such as \"= params.width / 2\", which can use the rocket's rocket.params.<name> and c.<id>.<field> too.";

fn topic(name: &str, summary: &str) -> PartHelpTopic {
    PartHelpTopic {
        name: name.to_owned(),
        summary: summary.to_owned(),
    }
}

/// How a value of this kind is written.
fn unit(q: QuantityKind) -> (&'static str, &'static str) {
    match q {
        QuantityKind::Length => ("length", "a length is \"54 mm\""),
        QuantityKind::Angle => ("angle", "an angle is \"45 deg\""),
        QuantityKind::Count => ("count", "a count is a whole number, 4"),
        QuantityKind::Ratio => ("ratio", "a ratio is a plain number"),
    }
}

fn default(p: Preset) -> String {
    match p {
        Preset::Quantity(t) | Preset::Choice(t) | Preset::Text(t) => t.to_owned(),
        Preset::Boolean(b) => b.to_string(),
        Preset::Reference(k, n) => json!({ k.key(): n }).to_string(),
        Preset::Empty => "[]".to_owned(),
    }
}

/// `distance (length, above 0 mm; only when extent is blind or symmetric): The
/// whole depth.`
fn row(d: &FieldDef) -> String {
    let kinds = |of: &[RefKind]| of.iter().map(|k| k.key()).collect::<Vec<_>>().join("|");
    let (mut is, mut told) = (String::new(), d.summary.to_owned());
    match d.ty {
        FieldType::Quantity { quantity } => is.push_str(unit(quantity).0),
        FieldType::Boolean => is.push_str("true or false"),
        FieldType::Text => is.push_str("text"),
        FieldType::Choice { options } => {
            is.push_str("a choice");
            for o in options {
                told.push_str(&format!(" {}: {}", o.name, o.summary));
            }
        }
        FieldType::Reference {
            of, max: Some(1), ..
        } => is.push_str(&format!("reference {}", kinds(of))),
        FieldType::Reference { of, min, max } => {
            is.push_str(&format!("list of references {}", kinds(of)));
            match max {
                Some(n) if n == min => is.push_str(&format!(", {n} of them")),
                Some(n) => is.push_str(&format!(", {min} to {n} of them")),
                None if min > 1 => is.push_str(&format!(", at least {min}")),
                None => {}
            }
        }
        FieldType::Profiles => {
            is.push_str("{\"sketch\": \"<name>\"}");
            told.push_str(" That is all that is drawn, an outline inside another being its hole; for less, or for every region, see the topic profiles.");
        }
    }
    for (limit, open, closed) in [(d.min, "above", "at least"), (d.max, "below", "at most")] {
        let Some(l) = limit else { continue };
        let of = match d.ty {
            FieldType::Quantity { quantity } => quantity.unit(),
            _ => "",
        };
        let word = if l.inclusive { closed } else { open };
        is.push_str(&format!(", {word} {} {of}", l.value));
        is.truncate(is.trim_end().len());
    }
    match d.default {
        Some(p) => is.push_str(&format!(", default {}", default(p))),
        None => is.push_str(", required"),
    }
    for (n, w) in d.when.iter().enumerate() {
        let join = if n == 0 { "; only when" } else { " and" };
        is.push_str(&format!("{join} {} is {}", w.field, w.is.join(" or ")));
    }
    format!("{} ({is}): {told}", d.name)
}

/// How the values of these fields are written: only what they have.
fn notes(def: &FeatureDef) -> Vec<String> {
    let mut units: Vec<&str> = Vec::new();
    let mut refs: Vec<RefKind> = Vec::new();
    for f in def.fields {
        match f.ty {
            FieldType::Quantity { quantity } => units.push(unit(quantity).1),
            FieldType::Reference { of, .. } => refs.extend(of),
            _ => {}
        }
    }
    if def.kind == FeatureKind::Sketch {
        units.push(unit(QuantityKind::Length).1);
    }
    let mut out = Vec::new();
    if !units.is_empty() {
        units.sort_unstable();
        units.dedup();
        out.push(format!("Values: {}.", units.join(", ")));
        out.push(EXPRESSION.to_owned());
    }
    refs.sort_unstable();
    refs.dedup();
    let (shape, named): (Vec<RefKind>, Vec<RefKind>) =
        refs.into_iter().partition(|k| of_the_shape(*k));
    if let Some(k) = shape.first() {
        let k = k.key();
        out.push(format!(
            "A reference to a {} has that as its key: {{\"{k}\": \"<name or label as part_names lists it>\"}}, or {{\"{k}\": [x, y, z]}} with a point on it in mm, on the part as the features before this one leave it.",
            shape.iter().map(|k| k.key()).collect::<Vec<_>>().join(" or ")
        ));
    }
    if !named.is_empty() {
        let each = named.iter().map(|k| {
            let is = match k {
                RefKind::Plane => "xy, yz, xz or a plane feature",
                RefKind::Axis => "x, y, z or an axis feature",
                RefKind::Point => "origin or a point feature",
                RefKind::Frame => "origin or a mate_frame feature",
                RefKind::Sketch => "a sketch",
                RefKind::SketchPoint => "<sketch>/<point>",
                RefKind::SketchCurve => "<sketch>/<curve>",
                RefKind::Feature => "a feature",
                RefKind::Component => "a component of the rocket",
                _ => "another part of the project, or a body of part_import_body",
            };
            format!("{{\"{}\": \"<{is}>\"}}", k.key())
        });
        out.push(format!(
            "By name or id: {}.",
            each.collect::<Vec<_>>()
                .join(", ")
                .replace("<<", "<")
                .replace(">>", ">")
        ));
    }
    if def.kind == FeatureKind::Hole {
        out.push(ONE_WAY.to_owned());
    }
    if (def.fields.iter()).any(|f| f.name == "on" || (f.name == "plane" || f.name == "base")) {
        out.push(PLANES.to_owned());
    }
    out
}

/// The kernel moves the mouth of a hole to the surface of the wall its sketch is
/// in, so that wall goes whole; what is past a gap behind it does not, unless
/// the hole goes both ways.
const ONE_WAY: &str = "A through hole starts at the surface of the wall its sketch lies in, so that wall is drilled whole. From a sketch in a gap between two walls, as between the ears of a fork, it goes one way, through one of them: backward, or forward with \"flip\": true. For both set \"both_sides\": true, which needs the mouth simple.";

const PLANES: &str = "Plane xy: x is the part's +X, y its +Y, forward (the normal) +Z. Plane yz: +Y, +Z, +X. Plane xz: +X, +Z, forward -Y.";

/// `[point, point] or [point, curve]`.
fn sets(r: &RuleDef) -> String {
    let each = r.of.iter().map(|set| {
        let on: Vec<&str> = (set.iter())
            .map(|on| match on {
                On::Round => "circle|arc",
                On::Centered => "circle|arc|ellipse",
                on => on.words(),
            })
            .collect();
        format!("[{}]", on.join(", "))
    });
    each.collect::<Vec<_>>().join(" or ")
}

fn choices(list: &[KindDef]) -> String {
    let each = list.iter().map(|k| format!("{}: {}", k.name, k.summary));
    each.collect::<Vec<_>>().join(" ")
}

/// The fields of an entity beside `id` and `type`, from its schema.
fn entity(name: &str) -> String {
    let schema = feature_schema(FeatureKind::Sketch);
    let of = &schema["$defs"][format!("entity_{name}")];
    let required = of["required"].as_array().cloned().unwrap_or_default();
    let fields = of["properties"].as_object().into_iter().flatten();
    let each = fields
        .filter(|(k, _)| !matches!(k.as_str(), "id" | "type" | "construction"))
        .map(|(k, _)| match required.iter().any(|r| r == k) {
            true => k.clone(),
            false => format!("{k}?"),
        });
    each.collect::<Vec<_>>().join(", ")
}

/// The lists of a sketch, each item in as few words as say how it is written.
fn sketch_rows() -> Vec<String> {
    let entities = ENTITIES
        .iter()
        .map(|k| format!("{} {{{}}}", k.name, entity(k.name)));
    let rules = |list: &[RuleDef]| {
        let each = list.iter().map(|r| format!("{} {}", r.name, sets(r)));
        each.collect::<Vec<_>>().join("; ")
    };
    vec![
        format!(
            "entities (list of {{\"id\", \"type\", ...}}): Points and curves, by type: {}. `at` is [x, y] in mm; start, end and center are ids of points in this list; an arc runs counter-clockwise from start to end; radius is a plain number in mm. \"construction\": true makes it a help line that bounds nothing.",
            entities.collect::<Vec<_>>().join("; ")
        ),
        format!(
            "constraints (list of {{\"type\", \"of\": [ids]}}): What they keep to, and what each is put on in that order: {}. `of` can also name origin, x_axis and y_axis.",
            rules(CONSTRAINTS)
        ),
        format!(
            "dimensions (list of {{\"name\", \"type\", \"of\": [ids], \"value\"}}): The sizes: {}. A distance between points also takes \"along\": shortest, x or y.",
            rules(DIMENSIONS)
        ),
        "shapes (list, may be left out): Entities drawn as one thing.".to_owned(),
    ]
}

fn sketch_notes() -> Vec<String> {
    vec![
        "The ids of entities are your own words; each gets a lasting id, and `ids` of the reply says which. Constraints and dimensions need none.".to_owned(),
        "`at` only says where a point is drawn. Tie the drawing to origin and give it dimensions until nothing can move.".to_owned(),
    ]
}

/// One of [`MORE`].
fn more(name: &str) -> (Vec<String>, Vec<String>, Value) {
    let schema = || feature_schema(FeatureKind::Sketch);
    match name {
        "profiles" => (
            vec![
                "sketch (name or id, required): The sketch.".to_owned(),
                "pick (a choice, default material): Which of its regions. material: All material drawn: an outline inside another is its hole. every_region: Every closed region, those inside others too. regions: Those listed in `regions`.".to_owned(),
                "regions (list, required; only when pick is regions): Each {\"outer\": [ids of the curves around it], \"holes\": [[ids of the curves around a hole], ...], \"sides\": [one of inside, outside, left, right for each curve of outer]}. holes and sides may be left out; sides says on which side of each curve the region lies, and is needed where curves cross.".to_owned(),
            ],
            vec!["The curves go by your own ids in the call that draws them, and later by the lasting ones: `ids` of its reply, or part_get.".to_owned()],
            json!({"op": "add_feature", "name": "Post", "feature": {"kind": "extrude", "distance": "5 mm",
                "profiles": {"sketch": "Outline", "pick": "regions", "regions": [{"outer": ["c4"], "holes": [["c6"]]}]}}}),
        ),
        "sketch_entities" => {
            let schema = schema();
            let rows = ENTITIES.iter().map(|k| {
                let of = &schema["$defs"][format!("entity_{}", k.name)]["properties"];
                let needed = entity(k.name);
                let fields = of.as_object().into_iter().flatten();
                let fields =
                    fields.filter(|(f, _)| !matches!(f.as_str(), "id" | "type" | "construction"));
                let told = fields.map(|(f, p)| match p["description"].as_str() {
                    // Of a size only that it is one; how it is written is a note.
                    Some(d) if p["x-expr"] == true => {
                        format!("{f}: {}", d.split(',').next().unwrap_or(d))
                    }
                    Some(d) => format!("{f}: {}", d.trim_end_matches('.')),
                    None if p["type"] == "boolean" => format!("{f}: true or false"),
                    None if f == "from" => format!(
                        "{f}: {{\"edge\"|\"vertex\"|\"sketch_curve\": \"<name>\", \"component\": \"<id>\" when it is on one}}"
                    ),
                    None => format!("{f}: text"),
                });
                format!("{} {{{needed}}}: {} {}.", k.name, k.summary, told.collect::<Vec<_>>().join("; "))
            });
            (
                rows.collect(),
                vec![
                    "Each has an \"id\" of your own and its \"type\". A field with ? may be left out. \"construction\": true makes it a help line that bounds nothing.".to_owned(),
                    format!("Values: {}, {}. Radii are plain numbers in mm as drawn; dimensions set them.", unit(QuantityKind::Length).1, unit(QuantityKind::Angle).1),
                    EXPRESSION.to_owned(),
                    "Of a projected one the points are <id>.start, <id>.end and <id>.center.".to_owned(),
                    format!("`bold` of a text is refused unless its font has bold letters: a bold or a variable font file of the project. `{SHIPPED_FONT}` has none. `italic` works with every font."),
                ],
                json!({"op": "edit_sketch", "feature": "Sketch", "entities": [
                    {"id": "middle", "type": "point", "at": [0, 0]}, {"id": "from", "type": "point", "at": [10, 0]},
                    {"id": "to", "type": "point", "at": [0, 10]},
                    {"id": "bow", "type": "arc", "center": "middle", "start": "from", "end": "to"},
                    {"id": "chord", "type": "line", "start": "to", "end": "from"}]}),
            )
        }
        "sketch_constraints" => (
            (CONSTRAINTS.iter())
                .map(|r| format!("{} {}: {}", r.name, sets(r), r.summary))
                .collect(),
            vec![
                "Each is {\"type\", \"of\"}. `of` lists ids of entities, or origin (a point), x_axis and y_axis (lines), in the order shown.".to_owned(),
                "pierce also has \"curve\": {\"sketch_curve\": \"<sketch>/<curve>\"}, or an edge or axis.".to_owned(),
                "One too many is an error that names those that cannot be met; each may stand against others it does not name.".to_owned(),
                "Lines need not be drawn nearly square for perpendicular: of two along each other one is turned.".to_owned(),
            ],
            json!({"op": "edit_sketch", "feature": "Sketch", "constraints": [
                {"type": "midpoint", "of": ["origin", "l5"]}, {"type": "equal", "of": ["l6", "l8"]},
                {"type": "symmetric", "of": ["p1", "p2", "y_axis"]}]}),
        ),
        "sketch_dimensions" => (
            (DIMENSIONS.iter())
                .map(|r| format!("{} {}: {}", r.name, sets(r), r.summary))
                .collect(),
            vec![
                "Each is {\"name\", \"type\", \"of\", \"value\"}. The name is how edit_sketch's `set` and the person refer to it.".to_owned(),
                format!("Values: {}, {}, not below 0; an angle is at most 180 deg.", unit(QuantityKind::Length).1, unit(QuantityKind::Angle).1),
                EXPRESSION.to_owned(),
                format!("A distance takes \"along\" (default shortest). {}", choices(ALONG)),
                "An angle takes \"supplement\": true for the other angle the two lines make. \"driven\": true with no value only shows what it measures.".to_owned(),
                "Which side a thing lies on comes from where it is drawn.".to_owned(),
            ],
            json!({"op": "edit_sketch", "feature": "Sketch", "dimensions": [
                {"name": "Hole from the end", "type": "distance", "of": ["p9", "y_axis"], "value": "= params.edge"},
                {"name": "Between the holes", "type": "distance", "of": ["p9", "p11"], "along": "x", "value": "20 mm"}],
                "set": {"Width": "44 mm"}}),
        ),
        _ => (
            (SHAPES.iter())
                .map(|k| format!("{}: {}", k.name, k.summary))
                .collect(),
            vec!["Each is {\"id\", \"type\", \"name\", \"members\": [ids]}. It names what belongs together and fixes nothing: the lines, constraints and dimensions are given as ever.".to_owned()],
            json!({"op": "edit_sketch", "feature": "Sketch", "shapes": [
                {"id": "outline", "type": "rectangle", "name": "Outline", "members": ["l5", "l6", "l7", "l8"]}]}),
        ),
    }
}

/// The fields of an op, from the schema its Rust type gives.
fn op_rows(schema: &Value) -> Vec<String> {
    let required = schema["required"].as_array().cloned().unwrap_or_default();
    let fields = schema["properties"].as_object().into_iter().flatten();
    fields
        .filter(|(k, _)| *k != "op")
        .map(|(k, p)| {
            let one = |t: &Value| match t.as_str() {
                Some("string") => "text",
                Some("array") => "list",
                Some("boolean") => "true or false",
                Some(_) => "object",
                None => "value",
            };
            let is = match p["type"].as_array() {
                Some(any) => any.first().map_or("value", one),
                None => one(&p["type"]),
            };
            let needed = if required.iter().any(|r| r == k) {
                "required"
            } else {
                "may be left out"
            };
            let told = p["description"].as_str().unwrap_or_default();
            format!("{k} ({is}, {needed}): {}", told.replace('\n', " "))
                .trim_end_matches([':', ' '])
                .to_owned()
        })
        .collect()
}

/// The example of a kind as an op. In a call only entities need ids.
fn example_op(def: &FeatureDef) -> Value {
    let mut feature = example(def.kind);
    for list in ["constraints", "dimensions"] {
        for item in feature[list].as_array_mut().into_iter().flatten() {
            if let Some(m) = item.as_object_mut() {
                m.remove("id");
            }
        }
    }
    if let Some(m) = feature.as_object_mut() {
        m.retain(|_, v| !v.is_null());
    }
    json!({ "op": "add_feature", "name": def.title, "feature": feature })
}

/// `part_help`. It needs no project.
pub fn part_help(i: &PartHelpIn) -> Result<PartHelpOut, ApiError> {
    let mut asked: Vec<&str> = Vec::new();
    for t in i.topic.iter().chain(i.topics.iter().flatten()) {
        let t = t.trim();
        if !t.is_empty() && !asked.contains(&t) {
            asked.push(t);
        }
    }
    let all_ops = rw_api::part_op_schemas();
    if asked.is_empty() {
        return Ok(PartHelpOut {
            summary: "A part is an ordered list of features. part_edit takes a list of ops; add_feature takes a feature of one of these kinds. Ask for kinds, ops and the other topics by name, all you need in one call as `topics`, for their fields and an example of each."
                .to_owned(),
            kinds: (KINDS.iter()).map(|d| topic(d.kind.name(), d.summary)).collect(),
            ops: (all_ops.iter()).map(|o| topic(&o.name, &o.summary)).collect(),
            topics: (MORE.iter()).map(|(n, s)| topic(n, s)).collect(),
            ..PartHelpOut::default()
        });
    }
    let found = asked.iter().map(|t| (*t, about(t, i.schema, &all_ops)));
    let (known, unknown): (Vec<_>, Vec<_>) = found.partition(|(_, a)| a.is_some());
    if !unknown.is_empty() {
        let list = |names: Vec<&str>| names.join(", ");
        let unknown = unknown.iter().map(|(t, _)| format!("`{t}`"));
        return Err(with_hint(
            err(
                ApiErrorCode::NotFound,
                format!(
                    "there is no help on {}",
                    unknown.collect::<Vec<_>>().join(", ")
                ),
            ),
            format!(
                "the kinds of feature are {}; the ops are {}; the other topics are {}",
                list(KINDS.iter().map(|d| d.kind.name()).collect()),
                list(all_ops.iter().map(|o| o.name.as_str()).collect()),
                list(MORE.iter().map(|(n, _)| *n).collect())
            ),
        ));
    }
    let mut answers: Vec<PartHelpAnswer> = known.into_iter().filter_map(|(_, a)| a).collect();
    if answers.len() == 1 {
        let a = answers.remove(0);
        return Ok(PartHelpOut {
            topic: Some(a.topic),
            summary: a.summary,
            topics: a.topics,
            fields: a.fields,
            schema: a.schema,
            notes: a.notes,
            example: a.example,
            ..PartHelpOut::default()
        });
    }
    // What holds for more than one of them is said once.
    let mut shared: Vec<String> = Vec::new();
    for (n, a) in answers.iter().enumerate() {
        for note in &a.notes {
            let again = answers[n + 1..].iter().any(|b| b.notes.contains(note));
            if again && !shared.contains(note) {
                shared.push(note.clone());
            }
        }
    }
    for a in &mut answers {
        a.notes.retain(|n| !shared.contains(n));
    }
    let names: Vec<&str> = answers.iter().map(|a| a.topic.as_str()).collect();
    Ok(PartHelpOut {
        summary: format!("Help on {}.", names.join(", ")),
        notes: shared,
        answers,
        ..PartHelpOut::default()
    })
}

/// The help on one topic, however its words are joined.
fn about(asked: &str, schema: bool, all_ops: &[PartOpHelp]) -> Option<PartHelpAnswer> {
    let name = asked.to_lowercase().replace([' ', '-', '.', '/'], "_");
    if let Some(kind) = FeatureKind::from_name(&name) {
        let def = kind.def();
        let mut out = PartHelpAnswer {
            topic: name,
            summary: def.summary.to_owned(),
            fields: def.fields.iter().map(row).collect(),
            notes: notes(def),
            schema: schema.then(|| feature_schema(kind)),
            example: Some(example_op(def)),
            topics: Vec::new(),
        };
        if kind == FeatureKind::Sketch {
            out.fields.extend(sketch_rows());
            out.notes.extend(sketch_notes());
            out.topics = (MORE.iter()).map(|(n, s)| topic(n, s)).collect();
        }
        return Some(out);
    }
    if let Some(op) = all_ops.iter().find(|o| o.name == name) {
        let (tools, notes) = match name.as_str() {
            "sketch_tool" => super::sketch::tool_help(),
            _ => Default::default(),
        };
        return Some(PartHelpAnswer {
            topic: name,
            summary: op.summary.clone(),
            fields: op_rows(&op.schema).into_iter().chain(tools).collect(),
            notes,
            schema: schema.then(|| op.schema.clone()),
            example: Some(op.example.clone()),
            ..PartHelpAnswer::default()
        });
    }
    let (_, summary) = MORE.iter().find(|(n, _)| *n == name)?;
    let (fields, notes, example) = more(&name);
    Some(PartHelpAnswer {
        topic: name,
        summary: (*summary).to_owned(),
        fields,
        notes,
        example: Some(example),
        ..PartHelpAnswer::default()
    })
}
