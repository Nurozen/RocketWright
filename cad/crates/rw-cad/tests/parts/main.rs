//! Whole documents through the kernel. One program, because each one that
//! links the kernel takes minutes to link.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod examples;
mod kinds;
mod look;
mod names;
mod refusals;
mod rules;

use rw_cad::result::Listed;
use rw_cad::{Built, Status, build, values};
use rw_part::document::{PartDoc, RefKind, Reference};

/// Runs `f` on a thread as deep as the kernel needs. The worker gives the
/// optimised kernel 64 MiB. This program is linked unoptimised
/// (`scripts/cad/test.sh`), which makes every frame of the kernel several
/// times larger: on Linux x86_64 a fillet ran off the end of 64 MiB. Only the
/// pages a test touches are ever backed by memory.
fn deep(f: impl FnOnce() + Send) {
    std::thread::scope(|s| {
        let run = std::thread::Builder::new().stack_size(512 << 20);
        if let Err(e) = run.spawn_scoped(s, f).unwrap().join() {
            std::panic::resume_unwind(e);
        }
    });
}

fn parse(text: &str) -> PartDoc {
    rw_part::document::parse("parts/test.part.toml", text)
        .unwrap_or_else(|e| panic!("{e:#?}\n{text}"))
}

/// A document with these features and no parameters.
fn doc(features: &[String]) -> PartDoc {
    parse(&format!(
        "format = 1\nname = \"Test\"\n{}",
        features.concat()
    ))
}

fn make(doc: &PartDoc) -> Built {
    make_with(doc, &[])
}

fn make_with(doc: &PartDoc, set: &[(&str, &str)]) -> Built {
    let set: Vec<_> = set
        .iter()
        .map(|(n, v)| ((*n).into(), (*v).into()))
        .collect();
    build(doc, &values::resolve(doc, &set).unwrap(), &|| 0.0)
}

/// Builds a document every feature of which must come out.
fn sound(doc: &PartDoc) -> Built {
    let built = make(doc);
    all_ok(&built);
    built
}

fn all_ok(built: &Built) {
    for o in &built.outcomes {
        assert_eq!(o.status, Status::Ok, "{}", o.id);
    }
}

fn volume(built: &Built) -> f64 {
    built.body_reports().unwrap().iter().map(|b| b.volume).sum()
}

#[track_caller]
fn close(got: f64, want: f64) {
    let off = (got - want).abs() / want.abs().max(1.0);
    assert!(off < 1e-7, "{got} is not {want}");
}

fn failure<'a>(built: &'a Built, id: &str) -> &'a rw_cad::Fault {
    match built.status(id) {
        Some(Status::Failed(e)) => e,
        other => panic!("{id} is {other:?}"),
    }
}

/// The exact edge between two faces, by the start of their names.
fn edge(built: &Built, a: &str, b: &str) -> String {
    let edges = built.names().edges;
    let fits = |n: &&Listed| {
        let base = n.name.split('<').next().unwrap();
        let mut two = base.split('|');
        let (Some(x), Some(y)) = (two.next(), two.next()) else {
            return false;
        };
        n.exact && ((x == a && y == b) || (x == b && y == a))
    };
    let hits: Vec<_> = edges.iter().filter(fits).collect();
    assert_eq!(
        hits.len(),
        1,
        "{a}|{b} in {:#?}",
        edges.iter().map(|e| &e.name).collect::<Vec<_>>()
    );
    hits[0].name.clone()
}

fn face_ref(name: &str) -> Reference {
    Reference::new(RefKind::Face, name)
}

// ---- features, written short ---------------------------------------------------

/// A rectangle with its lines `l1` (bottom), `l2` (right), `l3` (top) and `l4`
/// (left), in a sketch on `on`.
fn rect(id: &str, on: &str, [x0, y0, x1, y1]: [f64; 4]) -> String {
    format!(
        r#"
[[features]]
id = "{id}"
name = "Sketch {id}"
kind = "sketch"
on = {on}
entities = [
  {{ id = "p1", type = "point", at = [{x0:?}, {y0:?}] }},
  {{ id = "p2", type = "point", at = [{x1:?}, {y0:?}] }},
  {{ id = "p3", type = "point", at = [{x1:?}, {y1:?}] }},
  {{ id = "p4", type = "point", at = [{x0:?}, {y1:?}] }},
  {{ id = "l1", type = "line", start = "p1", end = "p2" }},
  {{ id = "l2", type = "line", start = "p2", end = "p3" }},
  {{ id = "l3", type = "line", start = "p3", end = "p4" }},
  {{ id = "l4", type = "line", start = "p4", end = "p1" }},
]
"#
    )
}

/// Circles `c1`, `c2`, ... about `p1`, `p2`, ...; with radius 0, only the point.
fn circles(id: &str, on: &str, list: &[[f64; 3]]) -> String {
    let mut out = format!(
        "\n[[features]]\nid = \"{id}\"\nname = \"Sketch {id}\"\nkind = \"sketch\"\non = {on}\nentities = [\n"
    );
    for (i, [x, y, r]) in list.iter().enumerate() {
        let n = i + 1;
        out += &format!("  {{ id = \"p{n}\", type = \"point\", at = [{x:?}, {y:?}] }},\n");
        if *r > 0.0 {
            out += &format!(
                "  {{ id = \"c{n}\", type = \"circle\", center = \"p{n}\", radius = {r:?} }},\n"
            );
        }
    }
    out + "]\n"
}

/// Any other feature: its kind and its fields as lines of TOML.
fn feature(id: &str, kind: &str, fields: &str) -> String {
    format!("\n[[features]]\nid = \"{id}\"\nname = \"Feature {id}\"\nkind = \"{kind}\"\n{fields}\n")
}

/// Everything drawn in `sketch`, `depth` mm forward.
fn extrude(id: &str, sketch: &str, operation: &str, depth: f64) -> String {
    feature(
        id,
        "extrude",
        &format!(
            "profiles = {{ sketch = \"{sketch}\", pick = \"material\" }}\noperation = \"{operation}\"\ndistance = \"{depth} mm\""
        ),
    )
}

const XY: &str = "{ plane = \"xy\" }";

/// A 60 x 40 x 10 block with a corner at the origin: `f1` its sketch, `f2`
/// the block.
fn block() -> Vec<String> {
    vec![
        rect("f1", XY, [0.0, 0.0, 60.0, 40.0]),
        extrude("f2", "f1", "new_body", 10.0),
    ]
}

const BLOCK: f64 = 24_000.0;

fn with(mut first: Vec<String>, more: impl IntoIterator<Item = String>) -> PartDoc {
    first.extend(more);
    doc(&first)
}
