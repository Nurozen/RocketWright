//! The part document: text and back, hashes, located mistakes, and the
//! feature table against its schemas.

use std::collections::BTreeMap;

use rw_model::diag::Diagnostic;
use rw_part::document::sketch::{CONSTRAINTS, DIMENSIONS, ENTITIES, Geometry, SHAPES};
use rw_part::document::{
    Across, Appearance, FeatureKind, FieldDef, FieldType, FieldValue, KINDS, PartDoc, Preset,
    QuantityKind, RefKind, Reference, RegularPolygon, Value, add_feature_schema, feature_from_json,
    feature_schema, feature_to_json, format, format_text, id_of, is_item_id, parse, path_of,
    to_json, validate,
};
use serde_json::{Map, Value as Json, json};

const SLED: &str = include_str!("data/electronics_sled.part.toml");
const CARRIER: &str = include_str!("data/carrier_tube.part.toml");
const FIXTURES: [(&str, &str); 2] = [
    ("parts/electronics_sled.part.toml", SLED),
    ("parts/carrier_tube.part.toml", CARRIER),
];
const PATH: &str = "parts/bracket.part.toml";

fn doc(text: &str) -> PartDoc {
    parse(PATH, text).unwrap_or_else(|e| panic!("{e:#?}\n{text}"))
}

/// A document with these features.
fn part(features: &str) -> String {
    format!("format = 1\nname = \"Bracket\"\n{features}")
}

const TRIANGLE: &str = r#"
[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
on = { plane = "xy" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "p2", type = "point", at = [10, 0] },
  { id = "p3", type = "point", at = [0, 5] },
  { id = "l1", type = "line", start = "p1", end = "p2" },
  { id = "l2", type = "line", start = "p2", end = "p3" },
  { id = "l3", type = "line", start = "p3", end = "p1" },
]
"#;

// ---- text ------------------------------------------------------------------------

#[test]
fn the_fixtures_come_back_byte_for_byte() {
    for (path, text) in FIXTURES {
        let d = parse(path, text).unwrap_or_else(|e| panic!("{path}: {e:#?}"));
        assert_eq!(format(&d), text, "{path}");
        assert_eq!(validate(path, text), [], "{path}");
        // Every hash and the JSON form too.
        assert_eq!(parse(path, &format(&d)).unwrap(), d);
        assert_eq!(
            to_json(&d)["features"].as_array().unwrap().len(),
            d.features.len()
        );
    }
}

#[test]
fn the_fixtures_name_the_sizes_the_example_changes() {
    let sled = doc(SLED);
    assert_eq!(sled.params["sled_length"].value.to_string(), "150 mm");
    let dims = |feature: &str| {
        let f = sled.feature_named(feature).unwrap();
        let s = f.sketch.as_ref().unwrap();
        move |name: &str| {
            s.dimension_named(name)
                .unwrap()
                .value
                .as_ref()
                .unwrap()
                .to_string()
        }
    };
    assert_eq!(dims("Switch position")("Switch hole from end"), "6 mm");
    assert_eq!(
        dims("Battery cradle")("Left strap slot from middle"),
        "12 mm"
    );
    assert_eq!(
        dims("Battery cradle")("Right strap slot from middle"),
        "12 mm"
    );
    assert_eq!(
        dims("Battery cradle")("Cradle far end"),
        "= params.sled_length - 2 mm"
    );
    assert_eq!(dims("Wall section")("Wall height"), "= params.wall_height");
    let rounds: Vec<_> = (sled.features.iter())
        .filter(|f| f.kind == FeatureKind::Fillet)
        .map(|f| f.references("edges").len())
        .collect();
    assert_eq!(rounds, [4]);
    let carrier = doc(CARRIER);
    let holes = carrier.feature_named("Wire hole position").unwrap();
    let from_end = holes
        .sketch
        .as_ref()
        .unwrap()
        .dimension_named("Wire hole from end");
    assert_eq!(
        from_end.unwrap().value.as_ref().unwrap().literal(),
        Some(0.015)
    );
}

/// `v` as TOML with the keys of every table the other way round, no space to
/// spare, and every list on one line.
fn scrambled(v: &Json) -> String {
    fn value(v: &Json) -> String {
        match v {
            Json::Object(m) => {
                let e: Vec<String> = m
                    .iter()
                    .rev()
                    .map(|(k, v)| format!("{k}={}", value(v)))
                    .collect();
                format!("{{{}}}", e.join(","))
            }
            Json::Array(a) => format!("[{}]", a.iter().map(value).collect::<Vec<_>>().join(",")),
            v => v.to_string(),
        }
    }
    let m = v.as_object().unwrap();
    m.iter()
        .rev()
        .map(|(k, v)| format!("{k}   =   {}\n\n\n", value(v)))
        .collect()
}

#[test]
fn equal_documents_have_equal_texts() {
    for (path, text) in FIXTURES {
        let d = parse(path, text).unwrap();
        let other = scrambled(&to_json(&d));
        assert_ne!(other, text);
        let again = parse(path, &other).unwrap_or_else(|e| panic!("{e:#?}"));
        // Everything but the comments, which the scrambled text has none of.
        let bare: String = (text.lines().filter(|l| !l.starts_with('#')))
            .flat_map(|l| [l, "\n"])
            .collect();
        assert_eq!(format(&again), bare);
        assert_eq!(again.content_hash(), d.content_hash());
    }
}

#[test]
fn spellings_and_defaults_come_to_one_text() {
    let short = part(
        "[params.w]\nvalue=\"54mm\"\nkind=\"length\"\n[[features]]\nid=\"f1\"\nname=\"Up\"\nkind=\"plane\"\nbase={plane=\"xy\"}\noffset=0\n",
    );
    let text = format(&doc(&short));
    assert_eq!(
        text,
        r#"format = 1
name = "Bracket"
description = ""
next_id = 2

[params.w]
value = "54 mm"
kind = "length"
description = ""

[[features]]
id = "f1"
name = "Up"
kind = "plane"
suppressed = false
by = "offset"
base = { plane = "xy" }
offset = "0 mm"
flip = false
"#
    );
    assert_eq!(format(&doc(&text)), text);
}

#[test]
fn one_change_is_one_line() {
    let mut d = doc(SLED);
    let p = d.params.get_mut("sled_length").unwrap();
    p.value = Value::parse("170 mm", QuantityKind::Length).unwrap();
    let text = format(&d);
    let changed: Vec<_> = SLED
        .lines()
        .zip(text.lines())
        .filter(|(a, b)| a != b)
        .collect();
    assert_eq!(changed, [("value = \"150 mm\"", "value = \"170 mm\"")]);
    assert_eq!(SLED.lines().count(), text.lines().count());

    // The same for one point of a sketch.
    let moved = SLED.replace("at = [113, 0]", "at = [114, 0]");
    let text = format(&doc(&moved));
    assert_eq!(
        SLED.lines()
            .zip(text.lines())
            .filter(|(a, b)| a != b)
            .count(),
        1
    );
}

#[test]
fn comments_stay_with_what_they_are_beside() {
    let text = r#"# About the file.

# More about it.
format = 1
name = "Bracket" # a working title
description = ""
next_id = 10

# How wide.
[params.w] # the width
# From the drawing.
value = "54 mm"
kind = "length"
description = ""

# The outline.
[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
suppressed = false
# Seen from above.
on = { plane = "xy" }
flip = false
turn = "0 deg"
entities = [
  # The corner everything is measured from.
  { id = "p1", type = "point", at = [0, 0] }, # corner
  { id = "p2", type = "point", at = [10, 0] },
  # Not finished.
]
constraints = []
dimensions = []
shapes = []

[[features]]
id = "f9"
name = "Rounds"
kind = "fillet"
suppressed = false
edges = [
  { edge = "a", label = "" }, # the front one
  { edge = "b" },
]
radius = "1 mm" # must stay under half the wall
tangent_chain = true
overflow = "keep_edges"

# The end.
"#
    .replace(", label = \"\"", "");
    assert_eq!(format_text(PATH, &text).unwrap(), text);

    // They follow the feature when it moves, and do not count as content.
    let mut d = doc(&text);
    let hash = d.content_hash();
    d.features.swap(0, 1);
    let moved = format(&d);
    let outline = moved
        .find("# The outline.\n[[features]]\nid = \"f1\"")
        .unwrap();
    assert!(moved.find("# the front one").unwrap() < outline, "{moved}");
    let bare: String = text
        .lines()
        .filter(|l| !l.trim().starts_with('#'))
        .flat_map(|l| [l, "\n"])
        .collect();
    assert_eq!(doc(&bare).content_hash(), hash);
}

#[test]
fn a_comment_on_a_list_or_inside_a_one_line_value_is_kept() {
    let text = part(
        "# The sizes.\n[params]\nw = { value = \"1 mm\", kind = \"length\" } # wide\n[[features]]\nid = \"f1\"\nname = \"Rounds\"\nkind = \"fillet\"\nradius = \"1 mm\"\nedges = [ # which\n { edge = \"a\" }]\n",
    );
    let once = format_text(PATH, &text).unwrap();
    for c in ["# The sizes.", "# wide", "# which"] {
        assert_eq!(once.matches(c).count(), 1, "{c}\n{once}");
    }
    assert_eq!(format_text(PATH, &once).unwrap(), once);
}

/// A document with a comment at every place somebody can put one, in the forms
/// TOML has for the same thing.
const NOTED: &str = r##"# header: who drew this
# header: and its licence

format = 1
name = "Bracket"

[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
on.plane = "xy" # on the floor

# the corner
[[features.entities]] # beside the corner
id = "p1"
type = "point"
at = [1, 2] # measured on the real sled

[[features.entities]]
id = "p2"
type = "point"
# over the second corner
at = [
  10, # as the drawing says
  0,
]

[[features.entities]]
id = "j1"
type = "projected"
# before from
from = { edge = "f0:x" } # the rail edge

[[features.constraints]]
id = "c1"
type = "pierce"
of = ["p1"]
# before curve
curve = { axis = "z" } # the long axis

[[features]]
id = "f2"
name = "Hole"
kind = "hole"
points = [{ sketch_point = "f1/p2" }]
diameter = "5 mm"
# before both sides
both_sides = false # one is enough

[[features]]
id = "f5"
name = "Plate"
kind = "extrude"
distance = "3 mm"
# over profiles
[features.profiles] # beside profiles
# above sketch
sketch = "f1" # beside sketch

[[appearances]]
color = "#ff0000"
# over on
[[appearances.on]]
# above face
face = "f5:start" # beside face

# trailing note
"##;

#[test]
fn no_comment_outside_a_record_is_lost() {
    let once = format_text(PATH, NOTED).unwrap();
    let comments = NOTED.lines().filter_map(|l| {
        let at = l.find("# ")?;
        Some(&l[at..])
    });
    for c in comments {
        assert_eq!(once.matches(c).count(), 1, "{c}\n{once}");
    }
    assert!(
        once.starts_with("# header: who drew this\n# header: and its licence\n"),
        "{once}"
    );
    assert!(once.ends_with("\n# trailing note\n"), "{once}");
    // Each stands over the line that its item now is.
    let lines: Vec<&str> = once.lines().map(str::trim).collect();
    for (c, item) in [
        ("# measured on the real sled", "{ id = \"p1\""),
        ("# the rail edge", "{ id = \"j1\""),
        ("# the long axis", "{ id = \"c1\""),
        ("# beside sketch", "profiles = "),
        ("# beside face", "{ face = \"f5:start\""),
    ] {
        let at = lines.iter().position(|l| *l == c).unwrap();
        assert!(lines[at + 1].starts_with(item), "{c}\n{once}");
    }
    assert_eq!(format_text(PATH, &once).unwrap(), once);
}

/// A comment belongs to what a look or a reference is about, not to its number
/// in the list.
#[test]
fn a_comment_goes_with_its_look_and_its_reference() {
    let look = |at: &str, color: &str| {
        format!(
            "\n# why {at}\n[[appearances]]\non = [\n  {{ face = \"{at}\" }},\n]\ncolor = \"{color}\"\n"
        )
    };
    let text = part(&(look("a", "#ff0000") + &look("b", "#ffffff") + &look("c", "#0000ff")));
    let face = |n: &str| Reference::new(RefKind::Face, n);

    let mut d = doc(&text);
    d.paint(&[face("a")], None);
    let out = format(&d);
    assert!(!out.contains("why a"), "{out}");
    for l in [look("b", "#ffffff"), look("c", "#0000ff")] {
        assert!(out.contains(&l), "{out}");
    }

    // Painted again, a face keeps what was said of it.
    let mut d = doc(&text);
    let green = Appearance {
        on: vec![face("a")],
        color: Some("#00ff00".to_owned()),
        ..Appearance::default()
    };
    d.paint(&[face("a")], Some(green));
    let out = format(&d);
    for l in [
        look("b", "#ffffff"),
        look("c", "#0000ff"),
        look("a", "#00ff00"),
    ] {
        assert!(out.contains(&l), "{out}");
    }

    // One of two things a look is on goes, with its own comment.
    let mut d = doc(&part(
        "# both\n[[appearances]]\non = [\n { face = \"a\" }, # first\n { face = \"b\" }, # second\n]\ncolor = \"#ff0000\"\n",
    ));
    d.paint(&[face("a")], None);
    let out = format(&d);
    assert!(out.contains("# both\n[[appearances]]"), "{out}");
    assert!(out.contains("{ face = \"b\" }, # second"), "{out}");
    assert!(!out.contains("# first"), "{out}");

    // The same for the edges of a fillet.
    let mut d = doc(&part(
        "[[features]]\nid = \"f9\"\nname = \"Rounds\"\nkind = \"fillet\"\nradius = \"1 mm\"\nedges = [\n { edge = \"a\" }, # front\n { edge = \"b\" }, # back\n]\n",
    ));
    let b = Reference::new(RefKind::Edge, "b");
    (d.features[0].fields).insert("edges", FieldValue::References(vec![b]));
    let out = format(&d);
    assert!(out.contains("{ edge = \"b\" }, # back"), "{out}");
    assert!(!out.contains("# front"), "{out}");
}

// ---- hashes ------------------------------------------------------------------------

#[test]
fn a_record_changes_only_its_own_hash() {
    let mut d = doc(SLED);
    let (content, record) = (d.content_hash(), d.record_hash());
    let rec = json!({ "z": 1, "ids": ["a", "b"], "made": { "b": 1.0, "a": true, "none": null } });
    d.features[1].record = rec.as_object().cloned();
    assert_eq!(d.content_hash(), content);
    assert_ne!(d.record_hash(), record);

    let text = format(&d);
    let written = "[features.record]\nids = [\"a\", \"b\"]\nmade = { a = true, b = 1.0 }\nz = 1\n";
    assert!(text.contains(written), "{text}");
    let again = doc(&text);
    assert_eq!(format(&again), text);
    assert_eq!(again.record_hash(), d.record_hash());
    assert_eq!(again.content_hash(), content);

    // The order of the record's keys and of the features is not part of it.
    let mut other = again.clone();
    other.features.reverse();
    let mut keys: Vec<_> = other
        .features
        .iter_mut()
        .find_map(|f| f.record.take())
        .unwrap()
        .into_iter()
        .collect();
    keys.reverse();
    let fx = &again.features[1].id;
    other.feature_mut(fx).unwrap().record = Some(keys.into_iter().collect());
    assert_eq!(other.record_hash(), again.record_hash());
    assert_ne!(other.content_hash(), content);

    // Whose record it is, is.
    let mut other = again.clone();
    let r = other.features[1].record.take();
    other.features[2].record = r;
    assert_ne!(other.record_hash(), again.record_hash());
}

#[test]
fn every_change_of_content_changes_its_hash() {
    let d = doc(SLED);
    let edits: [fn(&mut PartDoc); 5] = [
        |d| d.name.push('!'),
        |d| d.features[3].suppressed = true,
        |d| d.features.swap(2, 3),
        |d| {
            let s = d.features[0].sketch.as_mut().unwrap();
            s.dimensions[0].name.push('!');
        },
        |d| {
            d.new_feature_id();
        },
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut e = d.clone();
        edit(&mut e);
        assert_ne!(e.content_hash(), d.content_hash(), "{i}");
        assert_eq!(e.record_hash(), d.record_hash(), "{i}");
    }
}

/// A field that came after documents were saved is written only when it says
/// something, so those keep their text and their hash.
#[test]
fn a_later_field_leaves_saved_documents_as_they_are() {
    let with = |more: &str| {
        let hole = "\n[[features]]\nid = \"f2\"\nname = \"Hole\"\nkind = \"hole\"\npoints = [{ sketch_point = \"f1/p2\" }]\ndiameter = \"5 mm\"\n";
        doc(&part(&format!("{TRIANGLE}{hole}{more}")))
    };
    let saved = with("");
    assert!(!format(&saved).contains("both_sides"));
    let no = with("both_sides = false\n");
    assert_eq!(format(&no), format(&saved));
    assert_eq!(no.content_hash(), saved.content_hash());
    let yes = with("both_sides = true\n");
    assert!(format(&yes).contains("\nboth_sides = true\n"));
    assert_eq!(doc(&format(&yes)), yes);
    assert_ne!(yes.content_hash(), saved.content_hash());
    // Every other default is written.
    assert!(format(&saved).contains("\nflip = false\n"));
}

// ---- ids --------------------------------------------------------------------------

#[test]
fn ids_are_given_once() {
    assert_eq!(path_of("sled"), "parts/sled.part.toml");
    assert_eq!(id_of("parts/sled.part.toml"), Some("sled"));
    for bad in [
        "parts/Sled.part.toml",
        "parts/a/b.part.toml",
        "sled.part.toml",
        "parts/.part.toml",
    ] {
        assert_eq!(id_of(bad), None, "{bad}");
    }
    assert!(["f1", "l20", "seg3"].iter().all(|i| is_item_id(i)));
    assert!(
        !["f", "1", "f01", "F1", "f1a", "f_1", ""]
            .iter()
            .any(|i| is_item_id(i))
    );
    // A number no count can go past is no id, and is no reason to stop.
    for huge in ["f18446744073709551615", "f99999999999999999999999"] {
        assert!(!is_item_id(huge));
        let found = parse(
            PATH,
            &part(&TRIANGLE.replace("\"f1\"", &format!("\"{huge}\""))),
        );
        let found = found.expect_err("refused");
        assert_eq!(found[0].code, "RW-E076", "{found:?}");
    }

    let mut d = doc(&part(TRIANGLE));
    assert_eq!(d.next_id, 4, "above every id in use");
    assert_eq!(d.new_feature_id(), "f4");
    // A removed feature's id does not come back.
    d.features.clear();
    assert_eq!(doc(&format(&d)).new_feature_id(), "f5");
    assert_eq!(doc(SLED).free_name("Plate"), "Plate 2");
}

// ---- values ------------------------------------------------------------------------

#[test]
fn values_reach_the_part_and_the_rocket() {
    let text = part(
        "[params.w]\nvalue = \"=2*params.t + rocket.params.gap\"\nkind = \"length\"\n[params.t]\nvalue = \"= c.body.od / 4\"\nkind = \"length\"\n[params.n]\nvalue = 4\nkind = \"count\"\n",
    );
    let d = doc(&text);
    assert_eq!(d.check(), []);
    assert_eq!(
        d.params["w"].value.refs(),
        ["params.t", "rocket.params.gap"]
    );
    assert_eq!(d.rocket_refs(), ["c.body.od", "rocket.params.gap"]);
    assert_eq!(
        d.params["w"].value.to_string(),
        "= 2*params.t + rocket.params.gap"
    );
    assert_eq!(d.params["n"].value, Value::Number(4.0));
}

/// What the lock says a part depends on: what its features read and use, and
/// not what only a parameter reads, whose value tells.
#[test]
fn the_lock_header_names_what_the_shape_depends_on() {
    let d = doc(&part(
        r#"[params.w]
value = "= rocket.params.gap * 2"
kind = "length"
[params.n]
value = 4
kind = "count"
[[features]]
id = "f1"
name = "Up"
kind = "plane"
base = { plane = "xy" }
offset = "= c.body.od + params.w"
[[features]]
id = "f2"
name = "Cut"
kind = "boolean"
operation = "subtract"
target = { body = "b" }
tools = [{ component = "nose" }, { part = "cutter" }, { body = "a" }]
[[features]]
id = "f3"
name = "Placed"
kind = "transform"
bodies = [{ part = "peg" }]
[[features]]
id = "f4"
name = "Outline"
kind = "sketch"
on = { plane = "xy" }
entities = [{ id = "j1", type = "projected", from = { face = "flat_a", component = "fins" } }]
"#,
    ));
    let h = d.lock_header();
    assert_eq!(
        h.uses,
        [
            "c.body.od",
            "component:fins",
            "component:nose",
            "part:cutter",
            "part:peg"
        ]
    );
    assert_eq!(h.document, d.content_hash());
    assert_eq!(h.record, d.record_hash());
    let params: Vec<(&str, &str, &str)> = (h.params.iter())
        .map(|(k, v)| (k.as_str(), v.value.as_str(), v.dim.name()))
        .collect();
    assert_eq!(
        params,
        [
            ("n", "4", "dimensionless"),
            ("w", "= rocket.params.gap * 2", "length")
        ]
    );
    assert!(h.rows.is_empty());
}

// ---- mistakes ------------------------------------------------------------------------

/// The one mistake of a text: code, line, column.
fn mistake(text: &str) -> Diagnostic {
    let found = validate(PATH, text);
    assert_eq!(found.len(), 1, "{text}\n{found:#?}");
    let d = found.into_iter().next().unwrap();
    assert_eq!(d.file.as_deref(), Some(PATH));
    assert!(d.path.is_some() || d.code == "RW-E001", "{d:?}");
    assert!(d.hint.as_ref().is_some_and(|h| !h.is_empty()), "{d:?}");
    d
}

#[test]
fn each_mistake_has_its_code_and_place() {
    let sketch = |change: (&str, &str)| part(&TRIANGLE.replace(change.0, change.1));
    let fillet = |more: &str| {
        part(&format!(
            "[[features]]\nid = \"f1\"\nname = \"Rounds\"\nkind = \"fillet\"\n{more}"
        ))
    };
    let extrude = |more: &str| {
        part(&format!(
            "{TRIANGLE}\n[[features]]\nid = \"f2\"\nname = \"Block\"\nkind = \"extrude\"\n{more}"
        ))
    };
    let edge = "edges = [{ edge = \"a\" }]\n";
    // What it is, the text, the code, a piece of the line it is on, a word of
    // the message.
    let cases: Vec<(&str, String, &str, &str, &str)> = vec![
        ("syntax", part("oops"), "RW-E001", "oops", ""),
        (
            "no format",
            "name = \"x\"\n".into(),
            "RW-E075",
            "",
            "format",
        ),
        (
            "newer format",
            "format = 2\nname = \"x\"\nfuture = 1\n".into(),
            "RW-E075",
            "format = 2",
            "2",
        ),
        ("no name", "format = 1\n".into(), "RW-E002", "", "name"),
        (
            "unknown kind",
            part("[[features]]\nid = \"f1\"\nname = \"X\"\nkind = \"extrud\"\n"),
            "RW-E070",
            "extrud",
            "extrud",
        ),
        (
            "no kind",
            part("[[features]]\nid = \"f1\"\nname = \"X\"\n"),
            "RW-E002",
            "[[features]]",
            "kind",
        ),
        (
            "missing field",
            fillet(edge),
            "RW-E002",
            "[[features]]",
            "radius",
        ),
        (
            "missing field an option asks for",
            extrude("profiles = { sketch = \"f1\" }\nextent = \"symmetric\"\n"),
            "RW-E002",
            "[[features]]",
            "distance",
        ),
        (
            "no unit",
            fillet(&format!("{edge}radius = 4\n")),
            "RW-E021",
            "radius = 4",
            "",
        ),
        (
            "unknown unit",
            fillet(&format!("{edge}radius = \"4 mn\"\n")),
            "RW-E022",
            "4 mn",
            "mn",
        ),
        (
            "unit of the wrong kind",
            fillet(&format!("{edge}radius = \"4 deg\"\n")),
            "RW-E023",
            "4 deg",
            "",
        ),
        (
            "not a whole number",
            part("[params.n]\nvalue = 2.5\nkind = \"count\"\n"),
            "RW-E002",
            "2.5",
            "whole",
        ),
        (
            "bad expression",
            fillet(&format!("{edge}radius = \"= 2 mm *\"\n")),
            "RW-E040",
            "= 2 mm *",
            "",
        ),
        (
            "name of nothing",
            fillet(&format!("{edge}radius = \"= wall / 2\"\n")),
            "RW-E041",
            "wall",
            "wall",
        ),
        (
            "unknown parameter",
            fillet(&format!("{edge}radius = \"= params.wall / 2\"\n")),
            "RW-E041",
            "params.wall",
            "wall",
        ),
        (
            "unknown parameter kind",
            part("[params.n]\nvalue = 2\nkind = \"counts\"\n"),
            "RW-E070",
            "counts",
            "counts",
        ),
        (
            "bad parameter name",
            part("[params.Wide]\nvalue = \"2 mm\"\nkind = \"length\"\n"),
            "RW-E076",
            "Wide",
            "Wide",
        ),
        (
            "unknown field",
            fillet(&format!("{edge}radius = \"1 mm\"\nradios = 2\n")),
            "RW-E074",
            "radios",
            "radios",
        ),
        (
            "field an option rules out",
            extrude(
                "profiles = { sketch = \"f1\" }\ndistance = \"3 mm\"\nto = { plane = \"xy\" }\n",
            ),
            "RW-E074",
            "to = ",
            "extent",
        ),
        (
            "unknown option",
            extrude("profiles = { sketch = \"f1\" }\ndistance = \"3 mm\"\noperation = \"cut\"\n"),
            "RW-E070",
            "cut",
            "cut",
        ),
        (
            "no edges",
            fillet("edges = []\nradius = \"1 mm\"\n"),
            "RW-E002",
            "edges = []",
            "at least 1",
        ),
        (
            "wrong kind of reference",
            fillet("edges = [{ body = \"a\" }]\nradius = \"1 mm\"\n"),
            "RW-E072",
            "body = ",
            "edge or face",
        ),
        (
            "empty reference",
            fillet("edges = [{ label = \"a\" }]\nradius = \"1 mm\"\n"),
            "RW-E002",
            "label = ",
            "nothing",
        ),
        (
            "two references in one",
            fillet("edges = [{ edge = \"a\", face = \"b\" }]\nradius = \"1 mm\"\n"),
            "RW-E002",
            "face = ",
            "more than one",
        ),
        (
            "feature that is not there",
            extrude("profiles = { sketch = \"f7\" }\ndistance = \"3 mm\"\n"),
            "RW-E073",
            "f7",
            "f7",
        ),
        (
            "feature that comes later",
            extrude("profiles = { sketch = \"f2\" }\ndistance = \"3 mm\"\n"),
            "RW-E073",
            "sketch = \"f2\"",
            "later",
        ),
        (
            "feature of another kind",
            part(&format!(
                "{TRIANGLE}\n[[features]]\nid = \"f2\"\nname = \"Up\"\nkind = \"plane\"\noffset = \"1 mm\"\nbase = {{ plane = \"f1\" }}\n"
            )),
            "RW-E072",
            "plane = \"f1\"",
            "sketch",
        ),
        (
            "curve that is not there",
            extrude(
                "profiles = { sketch = \"f1\", pick = \"regions\", regions = [{ outer = [\"l1\", \"l9\"] }] }\ndistance = \"3 mm\"\n",
            ),
            "RW-E073",
            "l9",
            "l9",
        ),
        (
            "range",
            fillet(&format!("{edge}radius = \"0 mm\"\n")),
            "RW-E077",
            "0 mm",
            "above 0 mm",
        ),
        (
            "two features, one id",
            part(&format!(
                "{TRIANGLE}{}",
                TRIANGLE.replace("Outline", "Other")
            )),
            "RW-E071",
            "id = \"f1\"",
            "f1",
        ),
        (
            "two features, one name",
            part(&format!(
                "{TRIANGLE}{}",
                TRIANGLE.replace("\"f1\"", "\"f2\"")
            )),
            "RW-E071",
            "Outline",
            "Outline",
        ),
        (
            "bad id",
            sketch(("id = \"f1\"", "id = \"plate\"")),
            "RW-E076",
            "plate",
            "plate",
        ),
        (
            "no id",
            part("[[features]]\nname = \"X\"\nkind = \"point\"\n"),
            "RW-E002",
            "[[features]]",
            "id",
        ),
        (
            "two entities, one id",
            sketch(("id = \"l3\"", "id = \"l2\"")),
            "RW-E071",
            "p3\", end = \"p1",
            "l2",
        ),
        (
            "unknown entity",
            sketch((
                "type = \"line\", start = \"p3\"",
                "type = \"lines\", start = \"p3\"",
            )),
            "RW-E070",
            "lines",
            "lines",
        ),
        (
            "point that is not there",
            sketch(("start = \"p3\"", "start = \"p8\"")),
            "RW-E073",
            "p8",
            "p8",
        ),
        (
            "line where a point goes",
            sketch(("start = \"p3\"", "start = \"l1\"")),
            "RW-E072",
            "start = \"l1\"",
            "point",
        ),
        (
            "constraint on a face's outline",
            sketch((
                "\n]\n",
                "\n  { id = \"j4\", type = \"projected\", from = { face = \"b/top\" } },\n]\nconstraints = [{ id = \"k1\", type = \"parallel\", of = [\"l1\", \"j4\"] }]\n",
            )),
            "RW-E072",
            "\"j4\"",
            "parallel",
        ),
        (
            "place in words",
            sketch(("[0, 5]", "[0, \"5 mm\"]")),
            "RW-E002",
            "5 mm",
            "two numbers",
        ),
        (
            "file of another colour",
            part("[[appearances]]\non = [{ body = \"a\" }]\ncolor = \"red\"\n"),
            "RW-E066",
            "red",
            "red",
        ),
        (
            "appearance out of range",
            part("[[appearances]]\non = [{ body = \"a\" }]\nroughness = 2\n"),
            "RW-E066",
            "roughness = 2",
            "between 0 and 1",
        ),
        (
            "appearance on nothing",
            part("[[appearances]]\ncolor = \"#ffffff\"\n"),
            "RW-E002",
            "[[appearances]]",
            "nothing",
        ),
        (
            "record that is no table",
            fillet(&format!("{edge}radius = \"1 mm\"\nrecord = 3\n")),
            "RW-E002",
            "record = 3",
            "",
        ),
        (
            "text where a table goes",
            part("params = 3\n"),
            "RW-E002",
            "params = 3",
            "",
        ),
        (
            "date",
            part("description = 2020-01-01\n"),
            "RW-E002",
            "2020",
            "date",
        ),
    ];
    for (what, text, code, on_line, word) in cases {
        let d = mistake(&text);
        assert_eq!(d.code, code, "{what}: {d:?}");
        assert!(d.message.contains(word), "{what}: {d:?}");
        let line = d.line.unwrap_or_else(|| panic!("{what}: no line in {d:?}"));
        let line = text.lines().nth(line as usize - 1).unwrap_or("");
        assert!(line.contains(on_line), "{what}: on `{line}`: {d:?}");
        assert!(d.col.is_some());
    }
}

#[test]
fn sketch_rules_name_what_they_go_on() {
    let with = |more: &str| part(&format!("{TRIANGLE}{more}"));
    for (more, code, word) in [
        (
            "constraints = [{ id = \"k1\", type = \"parallel\", of = [\"l1\", \"p1\"] }]",
            "RW-E072",
            "[line, line]",
        ),
        (
            "constraints = [{ id = \"k1\", type = \"parallel\", of = [\"l1\"] }]",
            "RW-E072",
            "[line, line]",
        ),
        (
            "constraints = [{ id = \"k1\", type = \"paralel\", of = [\"l1\", \"l2\"] }]",
            "RW-E070",
            "parallel",
        ),
        (
            "constraints = [{ id = \"k1\", type = \"horizontal\", of = [\"l7\"] }]",
            "RW-E073",
            "l7",
        ),
        (
            "constraints = [{ id = \"l1\", type = \"horizontal\", of = [\"l1\"] }]",
            "RW-E071",
            "l1",
        ),
        (
            "constraints = [{ id = \"k1\", type = \"pierce\", of = [\"p1\"] }]",
            "RW-E002",
            "curve",
        ),
        (
            "dimensions = [{ id = \"d1\", type = \"length\", of = [\"l1\"] }]",
            "RW-E002",
            "driven",
        ),
        (
            "dimensions = [{ id = \"d1\", type = \"length\", of = [\"l1\"], value = \"1 mm\", driven = true }]",
            "RW-E074",
            "driven",
        ),
        (
            "dimensions = [{ id = \"d1\", type = \"length\", of = [\"l1\"], value = \"1 mm\", along = \"x\" }]",
            "RW-E074",
            "distance",
        ),
        (
            "dimensions = [{ id = \"d1\", type = \"distance\", of = [\"p1\", \"l2\"], value = \"1 mm\", along = \"x\" }]",
            "RW-E074",
            "two points",
        ),
        (
            "dimensions = [{ id = \"d1\", type = \"angle\", of = [\"l1\", \"l2\"], value = \"1 mm\" }]",
            "RW-E023",
            "deg",
        ),
        (
            "dimensions = [{ id = \"d1\", type = \"length\", of = [\"l1\"], value = \"-1 mm\" }]",
            "RW-E077",
            "at least 0",
        ),
        (
            "shapes = [{ id = \"s1\", type = \"slot\", members = [\"l9\"] }]",
            "RW-E073",
            "l9",
        ),
    ] {
        let d = mistake(&with(more));
        assert_eq!(d.code, code, "{more}\n{d:?}");
        let said = format!("{} {}", d.message, d.hint.as_deref().unwrap());
        assert!(said.contains(word), "{more}\n{d:?}");
        assert_eq!(d.line, Some(17), "{more}\n{d:?}");
    }
    let driven =
        with("dimensions = [{ id = \"d1\", type = \"length\", of = [\"l1\"], driven = true }]");
    let d = doc(&driven);
    assert!(d.features[0].sketch.as_ref().unwrap().dimensions[0].is_driven());
}

#[test]
fn every_mistake_is_reported_at_once() {
    let text = part(
        "[[features]]\nid = \"f1\"\nname = \"Rounds\"\nkind = \"fillet\"\nedges = [{ body = \"a\" }, { edge = \"\" }]\nradius = \"4 mn\"\nspam = 1\n",
    );
    let codes: Vec<String> = validate(PATH, &text).into_iter().map(|d| d.code).collect();
    assert_eq!(codes, ["RW-E072", "RW-E076", "RW-E022", "RW-E074"]);
}

#[test]
fn a_file_name_that_is_no_id_is_a_mistake() {
    let found = validate("parts/My Part.part.toml", &part(""));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].code, "RW-E076");
}

// ---- the table -----------------------------------------------------------------------

fn sample(d: &FieldDef) -> FieldValue {
    match d.ty {
        FieldType::Quantity { quantity } => FieldValue::Quantity(
            match quantity {
                QuantityKind::Length => Value::parse("3 mm", quantity),
                QuantityKind::Angle => Value::parse("30 deg", quantity),
                QuantityKind::Count => Value::number(3.0, quantity),
                QuantityKind::Ratio => Value::number(0.5, quantity),
            }
            .unwrap(),
        ),
        FieldType::Boolean => FieldValue::Boolean(true),
        FieldType::Text => FieldValue::Text("Text".into()),
        FieldType::Choice { options } => FieldValue::Choice(options[0].name),
        FieldType::Reference { of, min, .. } => {
            FieldValue::References(vec![refer(of[0]); min.max(1) as usize])
        }
        FieldType::Profiles => unreachable!("read from text"),
    }
}

fn refer(k: RefKind) -> Reference {
    let mut r = Reference::new(
        k,
        match k {
            RefKind::Plane => "f3",
            RefKind::Axis => "f4",
            RefKind::Point => "f5",
            RefKind::Frame => "f6",
            RefKind::Sketch | RefKind::Feature => "f1",
            RefKind::SketchPoint => "f1/p1",
            RefKind::SketchCurve => "f1/l1",
            RefKind::Component => "nose",
            RefKind::Part => "cutter",
            RefKind::Face | RefKind::Edge | RefKind::Vertex | RefKind::Body => "x/y:1",
        },
    );
    r.label = "The one meant".into();
    r
}

/// The features the samples refer to: a sketch with everything a sketch can
/// hold, and one of each kind that can be named.
fn grounds() -> String {
    let d = doc(&part(&format!(
        "{}{}",
        include_str!("data/every_sketch_item.toml"),
        r#"
[[features]]
id = "f3"
name = "Up"
kind = "plane"
base = { plane = "xy" }
offset = "1 mm"

[[features]]
id = "f4"
name = "Across"
kind = "axis"
by = "normal"
plane = { plane = "xy" }

[[features]]
id = "f5"
name = "There"
kind = "point"

[[features]]
id = "f6"
name = "Mount"
kind = "mate_frame"
origin = { point = "f5" }
"#
    )));
    format(&d)
}

/// Every way a feature of this kind can be set up: each option of each choice,
/// each switch, each kind of thing its references take.
fn ways(kind: FeatureKind) -> Vec<Json> {
    let def = kind.def();
    let start = || {
        let mut m = Map::new();
        m.insert("kind".into(), kind.name().into());
        m
    };
    let fill = |fixed: Option<(&FieldDef, FieldValue)>| -> Json {
        let mut f = rw_part::document::Feature::new(kind, "f9", "Sample");
        f.sketch = None;
        if let Some((d, v)) = &fixed {
            f.fields.insert(d.name, v.clone());
        }
        // A field that depends on an option gets that option.
        for w in fixed.iter().flat_map(|(d, _)| d.when) {
            let by = def.field(w.field).unwrap();
            let v = match by.ty {
                FieldType::Boolean => FieldValue::Boolean(w.is[0] == "true"),
                FieldType::Choice { options } => {
                    let o = options.iter().find(|o| o.name == w.is[0]).unwrap();
                    FieldValue::Choice(o.name)
                }
                _ => FieldValue::References(vec![refer(RefKind::from_key(w.is[0]).unwrap())]),
            };
            f.fields.insert(by.name, v);
        }
        for d in f.settle() {
            if d.ty != FieldType::Profiles {
                f.fields.insert(d.name, sample(d));
            }
        }
        // Filling one in can make room for another.
        for d in f.settle() {
            assert_eq!(d.ty, FieldType::Profiles, "{kind:?} {}", d.name);
        }
        let mut m = start();
        m.extend(feature_to_json(&f).as_object().unwrap().clone());
        if def.field("profiles").is_some() {
            m.insert(
                "profiles".into(),
                json!({ "sketch": "f1", "pick": "material" }),
            );
        }
        if kind == FeatureKind::Sketch {
            for k in ["entities", "constraints", "dimensions", "shapes"] {
                m.insert(k.into(), json!([]));
            }
        }
        m.into()
    };
    let mut out = vec![fill(None)];
    for d in def.fields {
        match d.ty {
            FieldType::Choice { options } => {
                out.extend(
                    options
                        .iter()
                        .map(|o| fill(Some((d, FieldValue::Choice(o.name))))),
                );
            }
            FieldType::Boolean => {
                out.extend([false, true].map(|b| fill(Some((d, FieldValue::Boolean(b))))));
            }
            FieldType::Reference { of, min, .. } => out.extend(of.iter().map(|k| {
                let r = vec![refer(*k); min.max(1) as usize];
                fill(Some((d, FieldValue::References(r))))
            })),
            FieldType::Profiles => {
                for p in [
                    json!({ "sketch": "f1", "pick": "every_region" }),
                    json!({ "sketch": "f1", "pick": "regions", "regions": [
                        { "outer": ["l1", "l2", "l3"], "holes": [["c4"]], "sides": ["left", "left", "left"] },
                    ] }),
                ] {
                    let mut f = fill(None);
                    f["profiles"] = p;
                    out.push(f);
                }
            }
            _ => out.push(fill(Some((d, sample(d))))),
        }
    }
    out
}

#[test]
fn every_kind_with_every_field_parses_and_fits_its_schema() {
    let add = add_feature_schema();
    let add = jsonschema::validator_for(&add).expect("the add operation's schema");
    let grounds = grounds();
    assert_eq!(validate(PATH, &grounds), []);
    for def in KINDS {
        let schema = feature_schema(def.kind);
        assert!(jsonschema::meta::is_valid(&schema), "{}", def.kind.name());
        let valid = jsonschema::validator_for(&schema).unwrap();
        let mut seen: Vec<&str> = Vec::new();
        for way in ways(def.kind) {
            let errors: Vec<String> = valid.iter_errors(&way).map(|e| e.to_string()).collect();
            assert!(errors.is_empty(), "{way:#}\n{errors:?}");
            let op =
                json!({ "op": "add_feature", "name": "Sample", "after": "f6", "feature": way });
            assert!(add.is_valid(&op), "{way:#}");

            let f = feature_from_json("f9", "Sample", &way)
                .unwrap_or_else(|e| panic!("{way:#}\n{e:#?}"));
            assert_eq!(feature_to_json(&f), way);
            seen.extend(f.fields.keys());
            // In a document, among what it refers to.
            let mut d = doc(&grounds);
            d.features.push(f);
            d.count_ids();
            let text = format(&d);
            assert_eq!(validate(PATH, &text), [], "{text}");
            let again = doc(&text);
            assert_eq!(again.features.last(), d.features.last());
            assert_eq!(format(&again), text);
        }
        for f in def.fields {
            assert!(
                seen.contains(&f.name),
                "{}.{} never tried",
                def.kind.name(),
                f.name
            );
        }
    }
}

#[test]
fn the_schema_refuses_what_the_parser_refuses() {
    for (kind, bad) in [
        (
            FeatureKind::Extrude,
            json!({ "kind": "extrude", "profiles": { "sketch": "f1" } }),
        ),
        (
            FeatureKind::Extrude,
            json!({ "kind": "extrude", "profiles": { "sketch": "f1" }, "distance": "1 mm", "to": { "plane": "xy" } }),
        ),
        (
            FeatureKind::Extrude,
            json!({ "kind": "extrude", "profiles": { "sketch": "f1" }, "distance": "1 mm", "bodies": [] }),
        ),
        (
            FeatureKind::Extrude,
            json!({ "kind": "extrude", "profiles": { "sketch": "f1", "pick": "regions" }, "distance": "1 mm" }),
        ),
        (
            FeatureKind::Extrude,
            json!({ "kind": "extrude", "profiles": { "sketch": "f1" }, "distance": 3 }),
        ),
        (
            FeatureKind::Fillet,
            json!({ "kind": "fillet", "edges": [], "radius": "1 mm" }),
        ),
        (
            FeatureKind::Fillet,
            json!({ "kind": "fillet", "edges": [{ "body": "a" }], "radius": "1 mm" }),
        ),
        (
            FeatureKind::Fillet,
            json!({ "kind": "chamfer", "edges": [{ "edge": "a" }], "distance": "1 mm", "id": "f1" }),
        ),
        (
            FeatureKind::Sketch,
            json!({ "kind": "sketch", "on": { "plane": "xy" }, "origin": "center" }),
        ),
        (
            FeatureKind::Sketch,
            json!({ "kind": "sketch", "on": { "plane": "xy" }, "entities": [{ "id": "p1", "type": "point" }] }),
        ),
        (
            FeatureKind::LinearPattern,
            json!({ "kind": "linear_pattern", "features": [{ "feature": "f1" }], "direction": { "axis": "x" }, "count": 2.5, "spacing": "1 mm" }),
        ),
        (
            FeatureKind::Shell,
            json!({ "kind": "shell", "open": [{ "face": "f1" }], "thickness": "1 mm" }),
        ),
        (
            FeatureKind::Sweep,
            json!({ "kind": "sweep", "profiles": { "sketch": "f1" }, "path": [] }),
        ),
        (
            FeatureKind::Loft,
            json!({ "kind": "loft", "sections": [{ "sketch": "f1" }] }),
        ),
        (
            FeatureKind::Loft,
            json!({ "kind": "loft", "sections": vec![json!({ "sketch": "f1" }); 51] }),
        ),
        (
            FeatureKind::Split,
            json!({ "kind": "split", "body": { "body": "f1" } }),
        ),
        (
            FeatureKind::Transform,
            json!({ "kind": "transform", "bodies": [{ "body": "f1" }], "angle": "5 deg" }),
        ),
        (
            FeatureKind::Transform,
            json!({ "kind": "transform", "bodies": [{ "body": "f1" }], "rotate": true, "angle": "5 deg" }),
        ),
        (
            FeatureKind::DeleteBody,
            json!({ "kind": "delete_body", "bodies": [] }),
        ),
        (
            FeatureKind::Draft,
            json!({ "kind": "draft", "faces": [{ "face": "a" }], "angle": "5 deg" }),
        ),
        (
            FeatureKind::VariableFillet,
            json!({ "kind": "variable_fillet", "edges": [{ "edge": "a" }], "radius": "1 mm", "end_radius": "2 mm" }),
        ),
        (
            FeatureKind::Thicken,
            json!({ "kind": "thicken", "of": "faces", "faces": [{ "face": "a" }], "height": "5 mm", "thickness": "1 mm" }),
        ),
        (
            FeatureKind::Thicken,
            json!({ "kind": "thicken", "curves": [{ "sketch_curve": "f1/l5" }], "thickness": "1 mm" }),
        ),
        (
            FeatureKind::OffsetFace,
            json!({ "kind": "offset_face", "faces": [], "distance": "1 mm" }),
        ),
        (
            FeatureKind::Thread,
            json!({ "kind": "thread", "face": { "face": "a" } }),
        ),
        (
            FeatureKind::Thread,
            json!({ "kind": "thread", "face": { "face": "a" }, "size": "M6", "length": "8 mm" }),
        ),
        (
            FeatureKind::Emboss,
            json!({ "kind": "emboss", "profiles": { "sketch": "f1" }, "on": { "body": "f2" }, "depth": "1 mm" }),
        ),
        (
            FeatureKind::Helix,
            json!({ "kind": "helix", "profiles": { "sketch": "f1" }, "axis": { "axis": "z" }, "turns": 5 }),
        ),
    ] {
        let schema = feature_schema(kind);
        assert!(!jsonschema::is_valid(&schema, &bad), "{bad}");
        assert!(feature_from_json("f1", "X", &bad).is_err(), "{bad}");
    }
}

#[test]
fn every_sketch_item_is_in_the_sample_and_fits_the_schema() {
    let d = doc(&grounds());
    let s = d.features[0].sketch.as_ref().unwrap();
    for k in ENTITIES {
        assert!(
            s.entities.iter().any(|e| e.geometry.kind() == k.name),
            "{}",
            k.name
        );
    }
    for r in CONSTRAINTS {
        assert!(s.constraints.iter().any(|c| c.kind == r.name), "{}", r.name);
    }
    for r in DIMENSIONS {
        assert!(s.dimensions.iter().any(|c| c.kind == r.name), "{}", r.name);
    }
    for k in SHAPES {
        assert!(s.shapes.iter().any(|c| c.kind == k.name), "{}", k.name);
    }
    let v = feature_to_json(&d.features[0]);
    let schema = feature_schema(FeatureKind::Sketch);
    let validator = jsonschema::validator_for(&schema).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(&v)
        .map(|e| format!("{e} at {}", e.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert_eq!(feature_from_json("f1", "All of it", &v).unwrap(), {
        let mut f = d.features[0].clone();
        f.name = "All of it".into();
        f
    });
}

#[test]
fn a_polygon_is_drawn_as_lines_around_a_circle() {
    let polygon = |sides, across, center| RegularPolygon {
        name: format!("Nut across {across:?}"),
        sides,
        center,
        across,
        size: Value::parse("8 mm", QuantityKind::Length).unwrap(),
        drawn: 8.0,
    };
    let mut d = doc(&part(TRIANGLE));
    for (across, center, on_circle, tangent) in [
        (Across::Corners, [0.0, 0.0], 7, 0),
        (Across::Flats, [20.0, 5.0], 6, 1),
    ] {
        d.count_ids();
        let mut next = d.next_id;
        let mut id = |prefix: &str| {
            next += 1;
            format!("{prefix}{next}")
        };
        let sketch = d.features[0].sketch.as_mut().unwrap();
        let (points, rules) = (sketch.entities.len(), sketch.constraints.len());
        let lines = (polygon(6, across, center).draw(sketch, &mut id)).unwrap();
        assert_eq!(lines.len(), 6);
        let rules = &sketch.constraints[rules..];
        let of = |k: &str| rules.iter().filter(|c| c.kind == k).count();
        assert_eq!((of("coincident"), of("tangent")), (on_circle, tangent));
        assert_eq!((of("equal"), of("parallel")), (5, 1));
        // Every side is as long as the next, and the first lies at the bottom.
        let at = |id: &String| match &sketch.entity(id).unwrap().geometry {
            Geometry::Point { at } => *at,
            other => panic!("{other:?}"),
        };
        let long: Vec<f64> = (sketch.entities[points..].iter())
            .filter_map(|e| match &e.geometry {
                Geometry::Line { start, end } => Some((at(start), at(end))),
                _ => None,
            })
            .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
            .collect();
        let side = match across {
            Across::Corners => 4.0,
            Across::Flats => 8.0 / 3f64.sqrt(),
        };
        assert!(long.iter().all(|l| (l - side).abs() < 1e-9), "{long:?}");
        let shape = sketch.shapes.last().unwrap();
        assert_eq!((shape.kind, shape.members.len()), ("polygon", 7 + tangent));
        // It is an ordinary drawing: it is saved and read as one.
        d.count_ids();
        assert_eq!(validate(PATH, &format(&d)), []);
        assert_eq!(doc(&format(&d)), d);
    }
    let sketch = d.features[0].sketch.as_mut().unwrap();
    let before = sketch.clone();
    for bad in [
        polygon(2, Across::Flats, [0.0; 2]),
        polygon(65, Across::Flats, [0.0; 2]),
        RegularPolygon {
            drawn: 0.0,
            ..polygon(6, Across::Flats, [0.0; 2])
        },
    ] {
        assert!(bad.draw(sketch, &mut |p| p.to_owned()).is_err());
    }
    assert_eq!(*sketch, before);
}

#[test]
fn the_table_is_in_order() {
    for def in KINDS {
        assert_eq!(FeatureKind::from_name(def.kind.name()), Some(def.kind));
        for (i, f) in def.fields.iter().enumerate() {
            let at = format!("{}.{}", def.kind.name(), f.name);
            assert!(
                ![
                    "id",
                    "name",
                    "kind",
                    "suppressed",
                    "record",
                    "entities",
                    "constraints",
                    "dimensions",
                    "shapes"
                ]
                .contains(&f.name),
                "{at} is taken"
            );
            assert!(
                def.fields[..i].iter().all(|o| o.name != f.name),
                "{at} twice"
            );
            assert!(f.summary.ends_with('.') && !f.title.is_empty(), "{at}");
            for w in f.when {
                let by = def.fields[..i].iter().find(|o| o.name == w.field);
                let by = by.unwrap_or_else(|| panic!("{at} depends on a field not before it"));
                let known = |v: &str| match by.ty {
                    FieldType::Boolean => matches!(v, "true" | "false"),
                    FieldType::Choice { options } => options.iter().any(|o| o.name == v),
                    FieldType::Reference {
                        of, max: Some(1), ..
                    } => of.iter().any(|k| k.key() == v),
                    _ => false,
                };
                assert!(w.is.iter().all(|v| known(v)), "{at}");
            }
            // A default is written the way the formatter writes it, and is
            // within the limits.
            match (f.default, f.ty) {
                (None, _) => {}
                (Some(Preset::Quantity(t)), FieldType::Quantity { quantity }) => {
                    assert_eq!(Value::parse(t, quantity).unwrap().to_string(), t, "{at}");
                }
                (Some(Preset::Boolean(_)), FieldType::Boolean)
                | (Some(Preset::Text(_)), FieldType::Text)
                | (Some(Preset::Empty), FieldType::Reference { min: 0, .. }) => {}
                (Some(Preset::Choice(c)), FieldType::Choice { options }) => {
                    assert!(options.iter().any(|o| o.name == c), "{at}");
                }
                (
                    Some(Preset::Reference(k, n)),
                    FieldType::Reference {
                        of, max: Some(1), ..
                    },
                ) => {
                    assert!(of.contains(&k) && k.built_in().contains(&n), "{at}");
                }
                other => panic!("{at}: {other:?}"),
            }
        }
    }
    // The table itself can be sent to a dialog.
    let v = serde_json::to_value(KINDS).unwrap();
    assert_eq!(v[1]["kind"], "extrude");
    assert_eq!(v[1]["fields"][4]["type"], "quantity");
    assert_eq!(v[1]["fields"][4]["quantity"], "length");
}

/// An expression that comes to a number its field does not allow is found once
/// its value is known.
#[test]
fn what_an_expression_comes_to_is_in_range_too() {
    let text = r#"format = 1
name = "Round"
next_id = 3
[params.r]
value = "2 mm"
kind = "length"
[[features]]
id = "f1"
name = "Round"
kind = "fillet"
edges = [{ edge = "e" }]
radius = "= params.r - 3 mm"
"#;
    let doc = parse("parts/round.part.toml", text).unwrap();
    assert_eq!(doc.check(), []);
    let values = BTreeMap::from([("/features/0/radius".to_owned(), -1.0)]);
    let found = doc.check_with(&values);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].code, rw_part::diag::E_RANGE);
    assert_eq!(
        found[0].message,
        "Radius is -1 mm (= params.r - 3 mm); it must be above 0 mm"
    );
}

/// Two lines make an angle of half a turn at most. More than that is another
/// angle than the one somebody wrote, and which one depends on the drawing.
#[test]
fn an_angle_between_lines_is_half_a_turn_at_most() {
    let with = |value: &str| {
        let text = format!(
            r#"format = 1
name = "Wedge"
next_id = 9
[[features]]
id = "f1"
name = "Sketch"
kind = "sketch"
on = {{ plane = "xy" }}
entities = [
  {{ id = "p1", type = "point", at = [0, 0] }},
  {{ id = "p2", type = "point", at = [20, 0] }},
  {{ id = "p3", type = "point", at = [15, 10] }},
  {{ id = "l4", type = "line", start = "p1", end = "p2" }},
  {{ id = "l5", type = "line", start = "p1", end = "p3" }},
]
dimensions = [{{ id = "d6", name = "Corner", type = "angle", of = ["l4", "l5"], value = "{value}" }}]
"#
        );
        parse("parts/wedge.part.toml", &text).unwrap()
    };
    assert_eq!(with("180 deg").check(), []);
    assert_eq!(with("3.141592653589793 rad").check(), []);
    let at = "/features/0/dimensions/0/value";
    let expr = BTreeMap::from([(at.to_owned(), 200.0)]);
    for found in [
        with("200 deg").check(),
        with("= rocket.params.turn").check_with(&expr),
    ] {
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].code, rw_part::diag::E_RANGE);
        assert_eq!(found[0].path.as_deref(), Some(at));
        assert!(found[0].message.contains("at most 180 deg"), "{found:?}");
    }
}
