//! The 3MF model part (R5.2): core specification, `unit="millimeter"`, one
//! object per solid and one build item per object. Metadata is the title and
//! the application only; nothing varies between runs. Numbers are written as
//! the shortest decimals that read back to the same f64, so the values that
//! were checked are the values in the file.
//!
//! This is the XML of `3D/3dmodel.model` only. The zip container, with its
//! fixed entry times, is assembled in `rw-project`; [`package_parts`] gives
//! it the three parts of the package, in order.
//!
//! Every solid is checked again here, as it will be written (R4.8), and a
//! second time as a reader that takes vertices at one position for one
//! vertex sees it: a slicer does that, and so judges the file by the welded
//! mesh. A solid that fails either is an error, not a file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::MeshSolid;
use crate::mesh::check::check_closed;
use crate::write::{EntityCount, TextFile};

/// Where the content types part sits in the 3MF package.
pub const CONTENT_TYPES_PATH: &str = "[Content_Types].xml";

/// Where the package relationships part sits in the 3MF package.
pub const RELS_PATH: &str = "_rels/.rels";

/// Where the model part sits in the 3MF package.
pub const MODEL_PATH: &str = "3D/3dmodel.model";

/// The content types part: the two extensions the package uses.
pub const CONTENT_TYPES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
    "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n",
    "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n",
    "<Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n",
    "</Types>\n",
);

/// The package relationships part: it names [`MODEL_PATH`] as the 3D model.
pub const RELS_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n",
    "<Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n",
    "</Relationships>\n",
);

/// The layer every row of a 3MF census is on.
pub const OBJECT_LAYER: &str = "OBJECT";

/// The namespace of the 3MF core specification.
const CORE_NS: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";

/// One object of a 3MF file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreeMfObject<'a> {
    /// The object's name: the component's name and id.
    pub name: &'a str,
    /// The solid as placed, before the build-item offset.
    pub solid: &'a MeshSolid,
    /// Where the build item puts the object on the bed, millimetres.
    pub offset_mm: [f64; 3],
    /// The colour of each triangle, sRGB, in the order of the triangles; empty
    /// for an object without colours.
    pub colors: &'a [[u8; 3]],
}

/// The metadata of a 3MF file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreeMfMeta<'a> {
    /// Project name and part.
    pub title: &'a str,
    /// `RocketWright <version>`.
    pub application: &'a str,
}

/// The model XML for `objects`, in order.
///
/// Object ids count from 1 in the order given, and the build holds one item
/// per object, in the same order, whose transform is the identity moved by
/// the object's offset. Vertices and triangles keep the order and the
/// winding the solid has. The census has one row per object: its name and
/// its triangle count on [`OBJECT_LAYER`], sorted by name.
///
/// Each solid is checked as a closed solid ([`check_closed`]) before any
/// text is produced, as given and with vertices at one position read as one.
/// A failure is a [`SolidErrorKind::CheckFailed`] whose message names the
/// object; no component is set, for the caller to name. No objects, or an
/// offset that is not finite, is a [`SolidErrorKind::InvalidRequest`].
///
/// Colours are written as the base materials of the core specification, one
/// table for the file, which every reader knows and none has to use. An object
/// has its most frequent colour as its own, and the triangles of another name
/// theirs. A file without colours has no table, and is as it was before there
/// were any.
/// cite: n/a file format encoding (3MF core specification), no physics
pub fn threemf_model(
    objects: &[ThreeMfObject<'_>],
    meta: &ThreeMfMeta<'_>,
) -> Result<TextFile, SolidError> {
    if objects.is_empty() {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            "a 3MF file needs at least one solid",
        ));
    }
    for (n, object) in objects.iter().enumerate() {
        check_object(object).map_err(|e| {
            SolidError::new(
                e.kind,
                format!("object {} ({}): {}", n + 1, object.name, e.message),
            )
        })?;
    }

    let (vertices, triangles) = objects.iter().fold((0, 0), |(v, t), o| {
        (v + o.solid.positions.len(), t + o.solid.triangles.len())
    });
    let mut out = String::with_capacity(1024 + vertices * 56 + triangles * 44);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"");
    out.push_str(CORE_NS);
    out.push_str("\">\n");
    for (name, value) in [("Title", meta.title), ("Application", meta.application)] {
        out.push_str("<metadata name=\"");
        out.push_str(name);
        out.push_str("\">");
        escape_into(&mut out, value);
        out.push_str("</metadata>\n");
    }

    out.push_str("<resources>\n");
    let palette: BTreeSet<[u8; 3]> = (objects.iter().flat_map(|o| o.colors).copied()).collect();
    let base = |c: &[u8; 3]| palette.range(..*c).count();
    // The objects have the numbers from 1.
    let table = objects.len() + 1;
    if !palette.is_empty() {
        let _ = writeln!(out, "<basematerials id=\"{table}\">");
        for [r, g, b] in &palette {
            let hex = format!("#{r:02X}{g:02X}{b:02X}");
            let _ = writeln!(out, "<base name=\"{hex}\" displaycolor=\"{hex}\"/>");
        }
        out.push_str("</basematerials>\n");
    }
    for (n, object) in objects.iter().enumerate() {
        let _ = write!(out, "<object id=\"{}\" type=\"model\" name=\"", n + 1);
        escape_into(&mut out, object.name);
        out.push('"');
        let most = most_frequent(object.colors);
        if let Some(c) = &most {
            let _ = write!(out, " pid=\"{table}\" pindex=\"{}\"", base(c));
        }
        out.push_str(">\n<mesh>\n<vertices>\n");
        for [x, y, z] in &object.solid.positions {
            out.push_str("<vertex x=\"");
            number_into(&mut out, *x);
            out.push_str("\" y=\"");
            number_into(&mut out, *y);
            out.push_str("\" z=\"");
            number_into(&mut out, *z);
            out.push_str("\"/>\n");
        }
        out.push_str("</vertices>\n<triangles>\n");
        for (t, [a, b, c]) in object.solid.triangles.iter().enumerate() {
            let _ = write!(out, "<triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"");
            let color = object.colors.get(t);
            if let Some(c) = color.filter(|c| most.as_ref() != Some(*c)) {
                let _ = write!(out, " pid=\"{table}\" p1=\"{}\"", base(c));
            }
            out.push_str("/>\n");
        }
        out.push_str("</triangles>\n</mesh>\n</object>\n");
    }
    out.push_str("</resources>\n<build>\n");
    for (n, object) in objects.iter().enumerate() {
        let _ = write!(
            out,
            "<item objectid=\"{}\" transform=\"1 0 0 0 1 0 0 0 1",
            n + 1
        );
        for v in object.offset_mm {
            out.push(' ');
            number_into(&mut out, v);
        }
        out.push_str("\"/>\n");
    }
    out.push_str("</build>\n</model>\n");

    let mut entities: Vec<EntityCount> = objects
        .iter()
        .map(|o| EntityCount {
            layer: OBJECT_LAYER.to_string(),
            kind: o.name.to_string(),
            // In range: the check refused a mesh with more triangles.
            count: u32::try_from(o.solid.triangles.len()).unwrap_or(u32::MAX),
        })
        .collect();
    entities.sort_by(|a, b| a.kind.cmp(&b.kind));
    Ok(TextFile {
        text: out,
        entities,
    })
}

/// The colour most triangles have, and of several the first in order.
fn most_frequent(colors: &[[u8; 3]]) -> Option<[u8; 3]> {
    let mut count: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    for c in colors {
        *count.entry(*c).or_default() += 1;
    }
    let most = count.values().max().copied()?;
    count.into_iter().find(|(_, n)| *n == most).map(|(c, _)| c)
}

/// The three parts of a 3MF package around `model_xml`, in the order they
/// are written: the content types, the package relationships, the model.
/// cite: n/a file format encoding (Open Packaging Conventions), no physics
#[must_use]
pub fn package_parts(model_xml: &str) -> [(&'static str, &[u8]); 3] {
    [
        (CONTENT_TYPES_PATH, CONTENT_TYPES_XML.as_bytes()),
        (RELS_PATH, RELS_XML.as_bytes()),
        (MODEL_PATH, model_xml.as_bytes()),
    ]
}

/// The most vertices or triangles one object holds: a 3MF index is below
/// 2^31.
const MAX_INDEX: usize = i32::MAX as usize;

/// R4.8 on one object, as it will be written and as a welding reader sees
/// it, and the limits of the format.
fn check_object(object: &ThreeMfObject<'_>) -> Result<(), SolidError> {
    let solid = object.solid;
    if object.offset_mm.iter().any(|v| !v.is_finite()) {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            "the offset on the bed is not finite",
        ));
    }
    if !object.colors.is_empty() && object.colors.len() != solid.triangles.len() {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            "there is not one colour for each triangle",
        ));
    }
    check_closed(&solid.positions, &solid.triangles)?;
    if solid.positions.len() > MAX_INDEX || solid.triangles.len() > MAX_INDEX {
        return Err(failed(
            "the mesh has more vertices or triangles than a 3MF object holds",
        ));
    }
    let merged = merged_indexes(&solid.positions);
    if merged.iter().zip(0u32..).all(|(to, i)| *to == i) {
        return Ok(());
    }
    // In range: `check_closed` has passed, so every index names a vertex.
    let welded: Vec<[u32; 3]> = solid
        .triangles
        .iter()
        .map(|t| t.map(|i| merged[i as usize]))
        .collect();
    check_closed(&solid.positions, &welded).map_err(|e| {
        failed(format!(
            "once vertices at the same position are read as one, {}",
            e.message
        ))
    })
}

/// For each vertex, the lowest index of a vertex at the same position, as
/// the file will hold it (negative zero is zero). Sorting (not hashing)
/// keeps the order of work the same on every run and target.
fn merged_indexes(positions: &[[f64; 3]]) -> Vec<u32> {
    let key = |i: u32| positions[i as usize].map(|v| plain_zero(v).to_bits());
    let count = u32::try_from(positions.len()).unwrap_or(u32::MAX);
    let mut order: Vec<u32> = (0..count).collect();
    // By position, then by index: the first of each run is the lowest index.
    order.sort_unstable_by_key(|i| (key(*i), *i));
    let mut merged = vec![0u32; order.len()];
    let mut first = 0u32;
    for (at, i) in order.iter().enumerate() {
        if at == 0 || key(order[at - 1]) != key(*i) {
            first = *i;
        }
        merged[*i as usize] = first;
    }
    merged
}

/// Negative zero as zero, so that one position has one spelling.
fn plain_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

/// `v` as the shortest decimal that reads back to the same f64, without an
/// exponent: `47`, `0.1`, `-12.75`. The digits come from Rust's own
/// formatter, which is the same code on every target.
fn number_into(out: &mut String, v: f64) {
    let _ = write!(out, "{}", plain_zero(v));
}

/// `text` as XML character data that is also safe inside a double-quoted
/// attribute. Tab, line feed and carriage return are written as character
/// references, because a reader folds them to spaces in an attribute. A
/// character XML 1.0 cannot hold at all is written as `_`.
fn escape_into(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => out.push('_'),
            c => out.push(c),
        }
    }
}

fn failed(message: impl Into<String>) -> SolidError {
    SolidError::new(SolidErrorKind::CheckFailed, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::check::{bounds, part_count, signed_volume};
    use crate::mesh::{MeshOptions, evaluate};
    use crate::test_support::{self, TETRAHEDRON, cuboid, joined, solid};

    const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

    const META: ThreeMfMeta<'static> = ThreeMfMeta {
        title: "printable-kit: fins",
        application: "RocketWright 0.0.0-test",
    };

    /// One element as a reader has it. Written for these tests alone: it
    /// reads elements, double-quoted attributes, text and the references the
    /// writer may use, and panics on anything else.
    #[derive(Debug, Clone, PartialEq)]
    struct El {
        name: String,
        attrs: Vec<(String, String)>,
        text: String,
        children: Vec<El>,
    }

    impl El {
        fn attr(&self, name: &str) -> &str {
            let found: Vec<&str> = self
                .attrs
                .iter()
                .filter(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
                .collect();
            assert_eq!(found.len(), 1, "<{}> has one `{name}`", self.name);
            found[0]
        }

        fn all(&self, name: &str) -> Vec<&El> {
            self.children.iter().filter(|c| c.name == name).collect()
        }

        fn one(&self, name: &str) -> &El {
            let found = self.all(name);
            assert_eq!(found.len(), 1, "<{}> has one <{name}>", self.name);
            found[0]
        }

        fn child_names(&self) -> Vec<&str> {
            self.children.iter().map(|c| c.name.as_str()).collect()
        }
    }

    fn parse(text: &str) -> El {
        let mut rest = text.strip_prefix(DECLARATION).expect("the declaration");
        let root = element(&mut rest);
        assert_eq!(rest, "\n", "one root element, then the end of the file");
        root
    }

    fn element(rest: &mut &str) -> El {
        let open = rest.strip_prefix('<').expect("an element");
        let (tag, after) = open.split_once('>').expect("the end of a tag");
        *rest = after;
        let (tag, empty) = match tag.strip_suffix('/') {
            Some(t) => (t, true),
            None => (tag, false),
        };
        let (name, mut attr_text) = tag.split_once(' ').unwrap_or((tag, ""));
        assert!(
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '_'),
            "element name {name:?}"
        );
        let mut el = El {
            name: name.to_string(),
            attrs: Vec::new(),
            text: String::new(),
            children: Vec::new(),
        };
        while !attr_text.is_empty() {
            let (key, after) = attr_text.split_once("=\"").expect("an attribute");
            let (value, after) = after.split_once('"').expect("a closing quote");
            assert!(!key.contains(' ') && !value.contains('<'), "{tag}");
            assert!(el.attrs.iter().all(|(k, _)| k != key), "{key} twice");
            el.attrs.push((key.to_string(), unescape(value)));
            attr_text = match after.strip_prefix(' ') {
                Some(more) => more,
                None => {
                    assert!(after.is_empty(), "{tag}");
                    after
                }
            };
        }
        if empty {
            return el;
        }
        loop {
            let (text, _) = rest.split_once('<').expect("a closing tag");
            el.text.push_str(&unescape(text));
            *rest = &rest[text.len()..];
            if let Some(close) = rest.strip_prefix("</") {
                let after = close.strip_prefix(name).expect("the matching close");
                *rest = after.strip_prefix('>').expect("the end of a tag");
                break;
            }
            el.children.push(element(rest));
        }
        if !el.children.is_empty() {
            // Line breaks between child elements are not content.
            assert_eq!(el.text.trim(), "", "<{name}> mixes text and elements");
            el.text.clear();
        }
        el
    }

    fn unescape(text: &str) -> String {
        assert!(!text.contains('>') && !text.contains('"'), "{text:?}");
        let mut out = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('&') {
            out.push_str(before);
            let (entity, after) = after.split_once(';').expect("the end of a reference");
            out.push(match entity {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                other => {
                    let code = other.strip_prefix('#').expect("a known reference");
                    char::from_u32(code.parse().unwrap()).unwrap()
                }
            });
            rest = after;
        }
        out.push_str(rest);
        out
    }

    /// An object as read back from the file.
    #[derive(Debug, PartialEq)]
    struct Read {
        id: String,
        name: String,
        kind: String,
        positions: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
    }

    fn read_objects(model: &El) -> Vec<Read> {
        model
            .one("resources")
            .children
            .iter()
            .filter(|c| c.name != "basematerials")
            .map(|object| {
                assert_eq!(object.name, "object");
                assert_eq!(object.child_names(), ["mesh"]);
                let mesh = object.one("mesh");
                assert_eq!(mesh.child_names(), ["vertices", "triangles"]);
                let positions = mesh
                    .one("vertices")
                    .children
                    .iter()
                    .map(|v| {
                        assert_eq!(v.name, "vertex");
                        ["x", "y", "z"].map(|k| v.attr(k).parse::<f64>().unwrap())
                    })
                    .collect();
                let triangles = mesh
                    .one("triangles")
                    .children
                    .iter()
                    .map(|t| {
                        assert_eq!(t.name, "triangle");
                        ["v1", "v2", "v3"].map(|k| t.attr(k).parse::<u32>().unwrap())
                    })
                    .collect();
                Read {
                    id: object.attr("id").to_string(),
                    name: object.attr("name").to_string(),
                    kind: object.attr("type").to_string(),
                    positions,
                    triangles,
                }
            })
            .collect()
    }

    /// The colour of every triangle of every object, as a reader works it out.
    fn read_colors(model: &El) -> Vec<Vec<String>> {
        let table = model.one("resources").one("basematerials");
        let bases = table.all("base");
        let color = |of: &El, index: &str| {
            assert_eq!(of.attr("pid"), table.attr("id"));
            let base = bases[of.attr(index).parse::<usize>().unwrap()];
            assert_eq!(base.attr("name"), base.attr("displaycolor"));
            base.attr("displaycolor").to_owned()
        };
        (model.one("resources").all("object").iter())
            .map(|o| {
                (o.one("mesh").one("triangles").children.iter())
                    .map(|t| match t.attrs.iter().any(|(k, _)| k == "pid") {
                        true => color(t, "p1"),
                        false => color(o, "pindex"),
                    })
                    .collect()
            })
            .collect()
    }

    /// The build items of a file: the object each names and its transform.
    fn read_items(model: &El) -> Vec<(String, Vec<f64>)> {
        model
            .one("build")
            .children
            .iter()
            .map(|item| {
                assert_eq!(item.name, "item");
                let transform = item
                    .attr("transform")
                    .split(' ')
                    .map(|v| v.parse::<f64>().unwrap())
                    .collect();
                (item.attr("objectid").to_string(), transform)
            })
            .collect()
    }

    fn box_solid(min: [f64; 3], size: [f64; 3]) -> MeshSolid {
        let (p, t) = cuboid(min, size);
        solid(p, t)
    }

    /// A tetrahedron on four points, wound to face out.
    fn tetrahedron(points: [[f64; 3]; 4]) -> MeshSolid {
        let s = solid(points.to_vec(), TETRAHEDRON.to_vec());
        if s.volume > 0.0 {
            return s;
        }
        let flipped = s.triangles.iter().map(|[a, b, c]| [*a, *c, *b]).collect();
        solid(s.positions, flipped)
    }

    /// The 98 x 94 mm tube, 40 mm long, through the real backend.
    fn tube() -> MeshSolid {
        let opts = MeshOptions {
            tolerance_mm: 0.01,
            segments: 156,
        };
        evaluate(&test_support::tube(), &opts).unwrap()
    }

    fn object<'a>(name: &'a str, solid: &'a MeshSolid, offset_mm: [f64; 3]) -> ThreeMfObject<'a> {
        ThreeMfObject {
            name,
            solid,
            offset_mm,
            colors: &[],
        }
    }

    #[test]
    fn threemf_unit_is_millimeter() {
        let s = box_solid([0.0; 3], [2.0, 3.0, 4.0]);
        let file = threemf_model(&[object("Fins (fins)", &s, [0.0; 3])], &META).unwrap();
        assert!(file.text.starts_with(DECLARATION));
        let model = parse(&file.text);
        assert_eq!(model.name, "model");
        // The unit, the language and the core namespace, and nothing else:
        // no extension namespace is declared or required.
        let attrs: Vec<(&str, &str)> = model
            .attrs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            attrs,
            [
                ("unit", "millimeter"),
                ("xml:lang", "en-US"),
                (
                    "xmlns",
                    "http://schemas.microsoft.com/3dmanufacturing/core/2015/02"
                ),
            ]
        );
        // The order the core specification gives a model's children.
        assert_eq!(
            model.child_names(),
            ["metadata", "metadata", "resources", "build"]
        );
        assert!(file.text.is_ascii());
        assert!(file.text.ends_with("</build>\n</model>\n"));
    }

    #[test]
    fn threemf_metadata_is_title_and_application() {
        let s = box_solid([0.0; 3], [2.0, 3.0, 4.0]);
        let file = threemf_model(&[object("Fins (fins)", &s, [0.0; 3])], &META).unwrap();
        let model = parse(&file.text);
        let read: Vec<(&str, &str)> = model
            .all("metadata")
            .iter()
            .map(|m| (m.attr("name"), m.text.as_str()))
            .collect();
        // These two and no other: no creation date, nothing that varies.
        assert_eq!(
            read,
            [
                ("Title", "printable-kit: fins"),
                ("Application", "RocketWright 0.0.0-test"),
            ]
        );
        for m in model.all("metadata") {
            assert_eq!(m.attrs.len(), 1);
        }

        // Text a project may hold is written so that it reads back the same.
        let meta = ThreeMfMeta {
            title: "Kit & <parts> \"A\"\r\n\tfin d\u{e9}rive \u{1f680}",
            application: "RocketWright 1.2.3 \u{0}\u{1b}",
        };
        let file = threemf_model(&[object("f", &s, [0.0; 3])], &meta).unwrap();
        assert!(
            file.text.contains(
                "<metadata name=\"Title\">Kit &amp; &lt;parts&gt; &quot;A&quot;&#13;&#10;&#9;fin d\u{e9}rive \u{1f680}</metadata>\n"
            ),
            "{:?}",
            file.text.lines().nth(2)
        );
        let model = parse(&file.text);
        let read = model.all("metadata");
        assert_eq!(read[0].text, meta.title);
        // A character XML 1.0 cannot hold is written as an underscore.
        assert_eq!(read[1].text, "RocketWright 1.2.3 __");
    }

    #[test]
    fn threemf_object_names_are_the_given_names() {
        let a = box_solid([0.0; 3], [2.0, 3.0, 4.0]);
        let b = tetrahedron([
            [0.0, 0.0, 0.0],
            [5.0, 0.0, 0.0],
            [0.0, 6.0, 0.0],
            [0.0, 0.0, 7.0],
        ]);
        let awkward = "Fin \"A\" <aft> & tab\there (fins-2)";
        let file = threemf_model(
            &[
                object("Body tube (body)", &a, [0.0; 3]),
                object(awkward, &b, [12.0, 0.0, 0.0]),
            ],
            &META,
        )
        .unwrap();
        assert!(
            file.text
                .contains("<object id=\"1\" type=\"model\" name=\"Body tube (body)\">\n")
        );
        assert!(file.text.contains(
            "<object id=\"2\" type=\"model\" name=\"Fin &quot;A&quot; &lt;aft&gt; &amp; tab&#9;here (fins-2)\">\n"
        ));
        let model = parse(&file.text);
        assert_eq!(model.one("resources").child_names(), ["object", "object"]);
        let read = read_objects(&model);
        // One object per solid, in the order given, ids from 1.
        assert_eq!(read.len(), 2);
        assert_eq!((read[0].id.as_str(), read[1].id.as_str()), ("1", "2"));
        assert_eq!(read[0].name, "Body tube (body)");
        assert_eq!(read[1].name, awkward);
        assert!(read.iter().all(|o| o.kind == "model"));
        assert_eq!(read[0].triangles.len(), 12);
        assert_eq!(read[1].triangles.len(), 4);
    }

    #[test]
    fn threemf_build_items_carry_the_offsets() {
        let a = box_solid([0.0; 3], [2.0, 3.0, 4.0]);
        let b = box_solid([-1.0, -1.0, 0.0], [2.0, 2.0, 5.0]);
        let c = box_solid([0.0; 3], [1.0, 1.0, 1.0]);
        let file = threemf_model(
            &[
                object("a", &a, [0.0; 3]),
                object("b", &b, [13.0, -0.0, 0.0]),
                object("c", &c, [24.5, -0.1, 1.0e-7]),
            ],
            &META,
        )
        .unwrap();
        // One item per object, in order, each the identity moved by the
        // offset. Negative zero is written as zero.
        let build = &file.text[file.text.find("<build>").unwrap()..];
        assert_eq!(
            build,
            concat!(
                "<build>\n",
                "<item objectid=\"1\" transform=\"1 0 0 0 1 0 0 0 1 0 0 0\"/>\n",
                "<item objectid=\"2\" transform=\"1 0 0 0 1 0 0 0 1 13 0 0\"/>\n",
                "<item objectid=\"3\" transform=\"1 0 0 0 1 0 0 0 1 24.5 -0.1 0.0000001\"/>\n",
                "</build>\n</model>\n",
            )
        );
        let model = parse(&file.text);
        let items = read_items(&model);
        let objects = read_objects(&model);
        assert_eq!(items.len(), objects.len());
        let offsets = [[0.0, 0.0, 0.0], [13.0, 0.0, 0.0], [24.5, -0.1, 1.0e-7]];
        for ((item, read), offset) in items.iter().zip(&objects).zip(offsets) {
            assert_eq!(item.0, read.id);
            assert_eq!(item.1[..9], [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
            assert_eq!(item.1[9..], offset);
        }
        // The object keeps its own coordinates; only the item moves it. On
        // the bed the second box starts 13 mm along, 11 mm past the first.
        assert_eq!(objects[1].positions, b.positions);
        let placed: Vec<[f64; 3]> = objects[1]
            .positions
            .iter()
            .map(|p| {
                [
                    p[0] + items[1].1[9],
                    p[1] + items[1].1[10],
                    p[2] + items[1].1[11],
                ]
            })
            .collect();
        let placed = bounds(&placed).unwrap();
        assert_eq!(placed.min, [12.0, -1.0, 0.0]);
        assert_eq!(placed.max, [14.0, 1.0, 5.0]);
    }

    #[test]
    fn threemf_numbers_read_back_to_the_same_f64() {
        // Coordinates with no short decimal, a very small one, a subnormal,
        // a negative zero and a whole number.
        let s = tetrahedron([
            [0.1 + 0.2, 1.0 / 3.0, 1.0e-7],
            [1_234.567_890_123_456_7, 0.1, -2.5e-9],
            [0.7, 98.765_432_109_876_54, f64::MIN_POSITIVE / 8.0],
            [-0.0, 2.0 / 3.0, 47.0],
        ]);
        check_closed(&s.positions, &s.triangles).unwrap();
        let offset = [1.0e21, -1.0 / 3.0, 5.0e-324];
        let file = threemf_model(&[object("t", &s, offset)], &META).unwrap();
        let model = parse(&file.text);
        let read = &read_objects(&model)[0];
        assert_eq!(read.positions.len(), 4);
        for (got, want) in read.positions.iter().zip(&s.positions) {
            for (g, w) in got.iter().zip(want) {
                // The same bits, but for negative zero, which is zero.
                assert_eq!(g.to_bits(), plain_zero(*w).to_bits(), "{g} from {w}");
            }
        }
        let item = &read_items(&model)[0].1;
        for (g, w) in item[9..].iter().zip(offset) {
            assert_eq!(g.to_bits(), w.to_bits());
        }
        // Shortest decimals, without an exponent, a sign on zero or a
        // trailing `.0`.
        assert!(file.text.contains(
            "<vertex x=\"0.30000000000000004\" y=\"0.3333333333333333\" z=\"0.0000001\"/>\n"
        ));
        assert!(
            file.text
                .contains("<vertex x=\"0\" y=\"0.6666666666666666\" z=\"47\"/>\n")
        );
        assert!(file.text.contains(" 1000000000000000000000 "));
        for el in model
            .one("resources")
            .one("object")
            .one("mesh")
            .one("vertices")
            .children
            .iter()
            .chain(&model.one("build").children)
        {
            for (_, value) in &el.attrs {
                assert!(
                    value
                        .chars()
                        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | ' ')),
                    "{value}"
                );
                assert!(!value.contains("-0 ") && !value.ends_with("-0"), "{value}");
            }
        }
    }

    #[test]
    fn threemf_mesh_reads_back_as_the_checked_solid() {
        let tube = tube();
        let plate = box_solid([0.0, -1.5, 0.0], [80.0, 3.0, 60.0]);
        let file = threemf_model(
            &[
                object("Body tube (body)", &tube, [0.0; 3]),
                object("Fins (fins)", &plate, [50.0, 0.0, 0.0]),
            ],
            &META,
        )
        .unwrap();
        let read = read_objects(&parse(&file.text));
        for (got, want) in read.iter().zip([&tube, &plate]) {
            // Every vertex and triangle, in order, to the last bit: what was
            // checked is what the file holds.
            assert_eq!(got.positions.len(), want.positions.len());
            for (g, w) in got.positions.iter().zip(&want.positions) {
                assert_eq!(g.map(f64::to_bits), w.map(|v| plain_zero(v).to_bits()));
            }
            assert_eq!(got.triangles, want.triangles);
            check_closed(&got.positions, &got.triangles).unwrap();
            assert_eq!(part_count(&got.positions, &got.triangles).unwrap(), 1);
            assert_eq!(signed_volume(&got.positions, &got.triangles), want.volume);
            assert_eq!(bounds(&got.positions).unwrap(), want.bbox);
        }
    }

    #[test]
    fn threemf_colors_read_back_for_every_triangle() {
        let boxed = box_solid([0.0; 3], [10.0, 20.0, 30.0]);
        let other = box_solid([50.0, 0.0, 0.0], [5.0; 3]);
        let (white, amber, black) = ([0xf4, 0xf4, 0xf0], [0xff, 0xb0, 0x00], [0, 0, 0]);
        let mut colors = vec![white; boxed.triangles.len()];
        colors[3] = amber;
        colors[7] = amber;
        colors[8] = black;
        let one = vec![amber; other.triangles.len()];
        let objects = [
            ThreeMfObject {
                colors: &colors,
                ..object("strip", &boxed, [0.0; 3])
            },
            ThreeMfObject {
                colors: &one,
                ..object("lamp", &other, [0.0; 3])
            },
        ];
        let file = threemf_model(&objects, &META).unwrap();
        let model = parse(&file.text);
        let hex = |[r, g, b]: [u8; 3]| format!("#{r:02X}{g:02X}{b:02X}");
        let want = [&colors, &one].map(|c| c.iter().map(|c| hex(*c)).collect::<Vec<_>>());
        assert_eq!(read_colors(&model), want);
        // The table has a number of its own and stands before what uses it.
        let resources = model.one("resources");
        assert_eq!(
            resources.child_names(),
            ["basematerials", "object", "object"]
        );
        let ids: Vec<&str> = resources.children.iter().map(|c| c.attr("id")).collect();
        assert_eq!(ids, ["3", "1", "2"]);
        // The solids are those of the same file without colours.
        let plain = objects.map(|o| ThreeMfObject { colors: &[], ..o });
        let plain = threemf_model(&plain, &META).unwrap();
        assert_eq!(read_objects(&model), read_objects(&parse(&plain.text)));
        assert!(!plain.text.contains("pid") && !plain.text.contains("basematerials"));

        let short = ThreeMfObject {
            colors: &colors[1..],
            ..objects[0]
        };
        let e = threemf_model(&[short], &META).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
        assert!(e.message.contains("one colour for each triangle"), "{e}");
    }

    #[test]
    fn threemf_same_input_gives_the_same_text_and_census() {
        let tube = tube();
        let plate = box_solid([0.0, -1.5, 0.0], [80.0, 3.0, 60.0]);
        let objects = [
            object("Fins (fins)", &plate, [0.0; 3]),
            object("Body tube (body)", &tube, [90.0, 0.0, 0.0]),
        ];
        let file = threemf_model(&objects, &META).unwrap();
        assert_eq!(threemf_model(&objects, &META).unwrap(), file);
        // One row per object, by name; the file keeps the order given.
        let rows: Vec<(&str, &str, usize)> = file
            .entities
            .iter()
            .map(|e| (e.layer.as_str(), e.kind.as_str(), e.count as usize))
            .collect();
        assert_eq!(
            rows,
            [
                ("OBJECT", "Body tube (body)", tube.triangles.len()),
                ("OBJECT", "Fins (fins)", 12),
            ]
        );
        let read = read_objects(&parse(&file.text));
        assert_eq!(read[0].name, "Fins (fins)");
        assert_eq!(read[1].name, "Body tube (body)");
    }

    #[test]
    fn threemf_refuses_a_mesh_that_is_not_a_solid() {
        let good = box_solid([0.0; 3], [2.0, 3.0, 4.0]);
        let (p, t) = cuboid([0.0; 3], [2.0, 3.0, 4.0]);
        let refused = |bad: MeshSolid| {
            let objects = [
                object("good", &good, [0.0; 3]),
                object("bad", &bad, [9.0; 3]),
            ];
            let e = threemf_model(&objects, &META).unwrap_err();
            assert!(e.component.is_none() && e.node.is_none());
            e
        };
        // Open: one triangle missing. The message names the object.
        let e = refused(solid(p.clone(), t[..11].to_vec()));
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
        assert!(e.message.starts_with("object 2 (bad): "), "{}", e.message);
        assert!(e.message.contains("not closed"), "{}", e.message);
        // Inside out.
        let flipped = t.iter().map(|[a, b, c]| [*a, *c, *b]).collect();
        let e = refused(solid(p.clone(), flipped));
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
        assert!(e.message.contains("inside out"), "{}", e.message);
        // An index past the positions.
        let mut bad = t.clone();
        bad[4] = [0, 1, 80];
        let e = refused(solid(p.clone(), bad));
        assert!(e.message.contains("triangle 4 names a vertex"));
        // A position that is not a number.
        let mut nan = p.clone();
        nan[3][1] = f64::NAN;
        let mut s = good.clone();
        s.positions = nan;
        let e = refused(s);
        assert!(e.message.contains("not finite"), "{}", e.message);
        // Nothing at all.
        let mut empty = good.clone();
        empty.triangles.clear();
        let e = refused(empty);
        assert!(e.message.contains("no triangles"), "{}", e.message);

        // No solids, and an offset that is not a number, are bad requests.
        let e = threemf_model(&[], &META).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
        let objects = [object("good", &good, [0.0, f64::INFINITY, 0.0])];
        let e = threemf_model(&objects, &META).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
        assert!(e.message.starts_with("object 1 (good): "), "{}", e.message);
    }

    #[test]
    fn threemf_checks_the_mesh_a_welding_reader_sees() {
        let unit = [1.0, 1.0, 1.0];
        // Two boxes that share one edge and no vertex index: closed as
        // written, but a reader that welds positions finds four triangles on
        // that edge.
        let (p, t) = joined(cuboid([0.0; 3], unit), cuboid([1.0, 1.0, 0.0], unit));
        let edge = solid(p, t);
        check_closed(&edge.positions, &edge.triangles).unwrap();
        let e = threemf_model(&[object("pair", &edge, [0.0; 3])], &META).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
        assert!(
            e.message
                .starts_with("object 1 (pair): once vertices at the same position are read as one, the mesh is not closed"),
            "{}",
            e.message
        );
        // The same when one of the two spells the shared zero as negative
        // zero: the file would hold `0` for both.
        let mut signed = edge.clone();
        for v in signed.positions[8..].iter_mut().flatten() {
            if *v == 0.0 {
                *v = -0.0;
            }
        }
        let e = threemf_model(&[object("pair", &signed, [0.0; 3])], &META).unwrap_err();
        assert!(e.message.contains("read as one"), "{}", e.message);

        // Two boxes that meet at one corner stay closed when welded, as they
        // are to a slicer, and are written as given.
        let (p, t) = joined(cuboid([0.0; 3], unit), cuboid(unit, unit));
        let corner = solid(p, t);
        let file = threemf_model(&[object("corner", &corner, [0.0; 3])], &META).unwrap();
        let read = &read_objects(&parse(&file.text))[0];
        assert_eq!(read.positions.len(), 16);
        assert_eq!(read.triangles, corner.triangles);
    }

    #[test]
    fn threemf_package_parts_are_the_three_of_a_package() {
        let s = box_solid([0.0; 3], [2.0, 3.0, 4.0]);
        let file = threemf_model(&[object("Fins (fins)", &s, [0.0; 3])], &META).unwrap();
        let parts = package_parts(&file.text);
        assert_eq!(
            parts.map(|(name, _)| name),
            ["[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"]
        );
        assert_eq!(parts[2].1, file.text.as_bytes());

        // The content types cover the extension of every other part.
        let types = parse(std::str::from_utf8(parts[0].1).unwrap());
        assert_eq!(types.name, "Types");
        assert_eq!(
            types.attr("xmlns"),
            "http://schemas.openxmlformats.org/package/2006/content-types"
        );
        let defaults: Vec<(&str, &str)> = types
            .all("Default")
            .iter()
            .map(|d| (d.attr("Extension"), d.attr("ContentType")))
            .collect();
        assert_eq!(
            defaults,
            [
                (
                    "rels",
                    "application/vnd.openxmlformats-package.relationships+xml"
                ),
                (
                    "model",
                    "application/vnd.ms-package.3dmanufacturing-3dmodel+xml"
                ),
            ]
        );

        // The one relationship names the model part as the 3D model.
        let rels = parse(std::str::from_utf8(parts[1].1).unwrap());
        assert_eq!(
            rels.attr("xmlns"),
            "http://schemas.openxmlformats.org/package/2006/relationships"
        );
        let rel = rels.one("Relationship");
        assert_eq!(rel.attr("Target"), format!("/{MODEL_PATH}"));
        assert_eq!(
            rel.attr("Type"),
            "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"
        );
    }
}
