//! DXF outlines (R5.3): a complete AC1015 (R2000) file with header, tables,
//! the model-space and paper-space block records, entities with handles and
//! subclass markers, and objects. One drawing unit is one millimetre
//! (`$INSUNITS = 4`, `$MEASUREMENT = 1`).
//!
//! The outer contour goes on layer `OUTLINE`, holes on `HOLES`. A circle the
//! model defines as a circle is a `CIRCLE` entity; every other contour is a
//! closed `LWPOLYLINE` at the chord tolerance.
//!
//! Written from Autodesk's published "DXF Reference" for AutoCAD 2000
//! (group codes by value type; the HEADER, CLASSES, TABLES, BLOCKS, ENTITIES
//! and OBJECTS sections; the VPORT, LTYPE, LAYER, STYLE, VIEW, UCS, APPID,
//! DIMSTYLE and BLOCK_RECORD tables; the CIRCLE and LWPOLYLINE entities; the
//! DICTIONARY, ACDBDICTIONARYWDFLT, ACDBPLACEHOLDER, MLINESTYLE and LAYOUT
//! objects). Why all of it for a few entities: a strict reader rejects an
//! `LWPOLYLINE`, an R2000 entity, in a file that lacks the R2000 structure
//! (spec F8).
//!
//! The file is the same bytes for the same region on every target: handles
//! are numbered in a fixed order, there are no time stamps or GUIDs, and
//! numbers are written by one formatter ([`super::svg`]'s).

use crate::error::SolidError;
use crate::mesh::sample::contour_polygon;
use crate::outline::Outline;
use crate::tree::Contour2;
use crate::write::TextFile;
use crate::write::svg::{check_outline, num, tally};

/// Layer of the outer contour.
pub const LAYER_OUTLINE: &str = "OUTLINE";
/// Layer of the inner contours.
pub const LAYER_HOLES: &str = "HOLES";

/// Census kind of a circle.
pub const KIND_CIRCLE: &str = "CIRCLE";
/// Census kind of a closed polyline.
pub const KIND_LWPOLYLINE: &str = "LWPOLYLINE";

// Handles of the fixed objects, in the order the file lists them. Entities
// take handles from `FIRST_ENTITY` on; `$HANDSEED` is the next free one.
const H_VPORT_TABLE: u32 = 0x1;
const H_VPORT_ACTIVE: u32 = 0x2;
const H_LTYPE_TABLE: u32 = 0x3;
const H_LTYPE_BYBLOCK: u32 = 0x4;
const H_LTYPE_BYLAYER: u32 = 0x5;
const H_LTYPE_CONTINUOUS: u32 = 0x6;
const H_LAYER_TABLE: u32 = 0x7;
const H_LAYER_0: u32 = 0x8;
const H_LAYER_OUTLINE: u32 = 0x9;
const H_LAYER_HOLES: u32 = 0xA;
const H_STYLE_TABLE: u32 = 0xB;
const H_STYLE_STANDARD: u32 = 0xC;
const H_VIEW_TABLE: u32 = 0xD;
const H_UCS_TABLE: u32 = 0xE;
const H_APPID_TABLE: u32 = 0xF;
const H_APPID_ACAD: u32 = 0x10;
const H_DIMSTYLE_TABLE: u32 = 0x11;
const H_DIMSTYLE_STANDARD: u32 = 0x12;
const H_BLOCK_RECORD_TABLE: u32 = 0x13;
const H_MODEL_SPACE: u32 = 0x14;
const H_PAPER_SPACE: u32 = 0x15;
const H_MODEL_BLOCK: u32 = 0x16;
const H_MODEL_ENDBLK: u32 = 0x17;
const H_PAPER_BLOCK: u32 = 0x18;
const H_PAPER_ENDBLK: u32 = 0x19;
const H_ROOT_DICT: u32 = 0x1A;
const H_GROUP_DICT: u32 = 0x1B;
const H_LAYOUT_DICT: u32 = 0x1C;
const H_MLINESTYLE_DICT: u32 = 0x1D;
const H_PLOTSTYLE_DICT: u32 = 0x1E;
const H_PLOTSTYLE_NORMAL: u32 = 0x1F;
const H_MLINESTYLE_STANDARD: u32 = 0x20;
const H_LAYOUT_MODEL: u32 = 0x21;
const H_LAYOUT_1: u32 = 0x22;
const FIRST_ENTITY: u32 = 0x30;

/// A DXF text stream: group code and value pairs, one per line each.
struct Dxf {
    out: String,
}

impl Dxf {
    /// One group: the code right-aligned in three columns, as AutoCAD writes
    /// it, then the value.
    fn g(&mut self, code: u16, value: &str) -> &mut Self {
        self.out.push_str(&format!("{code:>3}\n{value}\n"));
        self
    }
    fn int(&mut self, code: u16, value: i64) -> &mut Self {
        self.g(code, &value.to_string())
    }
    /// A real: [`num`]'s text with a decimal point always present.
    fn real(&mut self, code: u16, value: f64) -> &mut Self {
        let mut s = num(value);
        if !s.contains('.') {
            s.push_str(".0");
        }
        self.g(code, &s)
    }
    fn handle(&mut self, code: u16, h: u32) -> &mut Self {
        self.g(code, &format!("{h:X}"))
    }
    /// A point from code `x` (`x + 10`, `x + 20` for y and z).
    fn point(&mut self, x: u16, p: [f64; 3]) -> &mut Self {
        self.real(x, p[0]).real(x + 10, p[1]).real(x + 20, p[2])
    }
    fn point2(&mut self, x: u16, p: [f64; 2]) -> &mut Self {
        self.real(x, p[0]).real(x + 10, p[1])
    }
    fn section(&mut self, name: &str) -> &mut Self {
        self.g(0, "SECTION").g(2, name)
    }
    fn endsec(&mut self) -> &mut Self {
        self.g(0, "ENDSEC")
    }
    fn table(&mut self, name: &str, h: u32, count: i64) -> &mut Self {
        self.g(0, "TABLE")
            .g(2, name)
            .handle(5, h)
            .handle(330, 0)
            .g(100, "AcDbSymbolTable")
            .int(70, count)
    }
    /// The common head of a table record.
    fn record(&mut self, kind: &str, h: u32, owner: u32, subclass: &str) -> &mut Self {
        self.g(0, kind)
            .handle(5, h)
            .handle(330, owner)
            .g(100, "AcDbSymbolTableRecord")
            .g(100, subclass)
    }
    /// The common head of an object owned by a dictionary that also lists it
    /// as its reactor.
    fn object(&mut self, kind: &str, h: u32, owner: u32) -> &mut Self {
        self.g(0, kind)
            .handle(5, h)
            .g(102, "{ACAD_REACTORS")
            .handle(330, owner)
            .g(102, "}")
            .handle(330, owner)
    }
    fn dictionary(&mut self, h: u32, owner: u32, entries: &[(&str, u32)]) -> &mut Self {
        if owner == 0 {
            self.g(0, "DICTIONARY").handle(5, h).handle(330, 0);
        } else {
            self.object("DICTIONARY", h, owner);
        }
        self.g(100, "AcDbDictionary").int(281, 1);
        for (name, entry) in entries {
            self.g(3, name).handle(350, *entry);
        }
        self
    }
}

/// The drawing as a DXF file, with curves other than circles sampled at
/// `tol_mm`, and the count of entities per layer and kind.
///
/// The file is a complete AC1015 drawing (see the module text) whose model
/// space holds exactly one entity per contour: a `CIRCLE` for a
/// [`Contour2::Circle`] and a closed `LWPOLYLINE` for a path, its arcs and
/// sampled curves turned into vertices within `tol_mm`. Every piece's outer
/// contour is on [`LAYER_OUTLINE`] and every hole on [`LAYER_HOLES`], piece
/// by piece, outer contour first. `$EXTMIN` and `$EXTMAX` are the box of
/// the whole drawing. An invalid region or tolerance is
/// an error; nothing is written half way.
/// cite: n/a file format encoding (DXF AC1015), no physics
pub fn dxf(outline: &Outline, tol_mm: f64) -> Result<TextFile, SolidError> {
    check_outline(outline, tol_mm)?;
    let (lo, hi) = outline.bbox();

    // Entities first, so `$HANDSEED` is known when the header is written.
    let mut census = Vec::new();
    let mut ents = Dxf { out: String::new() };
    let mut next = FIRST_ENTITY;
    for (is_outer, c) in outline.contours() {
        let layer = if is_outer { LAYER_OUTLINE } else { LAYER_HOLES };
        match c {
            Contour2::Circle { center, r } => {
                ents.g(0, "CIRCLE")
                    .handle(5, next)
                    .handle(330, H_MODEL_SPACE)
                    .g(100, "AcDbEntity")
                    .g(8, layer)
                    .g(100, "AcDbCircle")
                    .point(10, [center[0], center[1], 0.0])
                    .real(40, *r);
                tally(&mut census, layer, KIND_CIRCLE);
            }
            Contour2::Path { .. } => {
                let polygon = contour_polygon(c, tol_mm)?;
                ents.g(0, "LWPOLYLINE")
                    .handle(5, next)
                    .handle(330, H_MODEL_SPACE)
                    .g(100, "AcDbEntity")
                    .g(8, layer)
                    .g(100, "AcDbPolyline")
                    .int(90, i64::try_from(polygon.len()).unwrap_or(i64::MAX))
                    .int(70, 1)
                    .real(43, 0.0);
                for p in &polygon {
                    ents.point2(10, *p);
                }
                tally(&mut census, layer, KIND_LWPOLYLINE);
            }
        }
        next += 1;
    }

    let mut d = Dxf {
        out: String::with_capacity(16_384 + ents.out.len()),
    };
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    header(&mut d, lo, hi, next);
    d.section("CLASSES").endsec();
    tables(&mut d, mid, size);
    blocks(&mut d);
    d.section("ENTITIES");
    d.out.push_str(&ents.out);
    d.endsec();
    objects(&mut d, lo, hi);
    d.g(0, "EOF");
    Ok(TextFile {
        text: d.out,
        entities: census,
    })
}

fn header(d: &mut Dxf, lo: [f64; 2], hi: [f64; 2], handseed: u32) {
    d.section("HEADER")
        .g(9, "$ACADVER")
        .g(1, "AC1015")
        .g(9, "$DWGCODEPAGE")
        .g(3, "ANSI_1252")
        .g(9, "$INSBASE")
        .point(10, [0.0; 3])
        .g(9, "$EXTMIN")
        .point(10, [lo[0], lo[1], 0.0])
        .g(9, "$EXTMAX")
        .point(10, [hi[0], hi[1], 0.0])
        .g(9, "$LIMMIN")
        .point2(10, lo)
        .g(9, "$LIMMAX")
        .point2(10, hi)
        .g(9, "$LUNITS")
        .int(70, 2)
        .g(9, "$LUPREC")
        .int(70, 6)
        .g(9, "$AUNITS")
        .int(70, 0)
        .g(9, "$INSUNITS")
        .int(70, 4)
        .g(9, "$MEASUREMENT")
        .int(70, 1)
        .g(9, "$CLAYER")
        .g(8, "0")
        .g(9, "$HANDSEED")
        .handle(5, handseed)
        .endsec();
}

fn tables(d: &mut Dxf, mid: [f64; 2], size: [f64; 2]) {
    d.section("TABLES");

    // VPORT: the active viewport framing the part.
    let height = size[1].max(size[0]).max(1.0) * 1.1;
    d.table("VPORT", H_VPORT_TABLE, 1)
        .record(
            "VPORT",
            H_VPORT_ACTIVE,
            H_VPORT_TABLE,
            "AcDbViewportTableRecord",
        )
        .g(2, "*ACTIVE")
        .int(70, 0)
        .point2(10, [0.0, 0.0])
        .point2(11, [1.0, 1.0])
        .point2(12, mid)
        .point2(13, [0.0, 0.0])
        .point2(14, [10.0, 10.0])
        .point2(15, [10.0, 10.0])
        .point(16, [0.0, 0.0, 1.0])
        .point(17, [0.0; 3])
        .real(40, height)
        .real(41, 1.0)
        .real(42, 50.0)
        .real(43, 0.0)
        .real(44, 0.0)
        .real(50, 0.0)
        .real(51, 0.0)
        .int(71, 0)
        .int(72, 100)
        .int(73, 1)
        .int(74, 3)
        .int(75, 0)
        .int(76, 0)
        .int(77, 0)
        .int(78, 0)
        .int(281, 0)
        .int(65, 1)
        .point(110, [0.0; 3])
        .point(111, [1.0, 0.0, 0.0])
        .point(112, [0.0, 1.0, 0.0])
        .int(79, 0)
        .real(146, 0.0)
        .g(0, "ENDTAB");

    // LTYPE: the three line types every drawing has.
    d.table("LTYPE", H_LTYPE_TABLE, 3);
    for (h, name, text) in [
        (H_LTYPE_BYBLOCK, "ByBlock", ""),
        (H_LTYPE_BYLAYER, "ByLayer", ""),
        (H_LTYPE_CONTINUOUS, "Continuous", "Solid line"),
    ] {
        d.record("LTYPE", h, H_LTYPE_TABLE, "AcDbLinetypeTableRecord")
            .g(2, name)
            .int(70, 0)
            .g(3, text)
            .int(72, 65)
            .int(73, 0)
            .real(40, 0.0);
    }
    d.g(0, "ENDTAB");

    // LAYER: "0", which every drawing has, and the two of R5.3.
    d.table("LAYER", H_LAYER_TABLE, 3);
    for (h, name) in [
        (H_LAYER_0, "0"),
        (H_LAYER_OUTLINE, LAYER_OUTLINE),
        (H_LAYER_HOLES, LAYER_HOLES),
    ] {
        d.record("LAYER", h, H_LAYER_TABLE, "AcDbLayerTableRecord")
            .g(2, name)
            .int(70, 0)
            .int(62, 7)
            .g(6, "Continuous")
            .int(370, -3)
            .handle(390, H_PLOTSTYLE_NORMAL);
    }
    d.g(0, "ENDTAB");

    d.table("STYLE", H_STYLE_TABLE, 1)
        .record(
            "STYLE",
            H_STYLE_STANDARD,
            H_STYLE_TABLE,
            "AcDbTextStyleTableRecord",
        )
        .g(2, "Standard")
        .int(70, 0)
        .real(40, 0.0)
        .real(41, 1.0)
        .real(50, 0.0)
        .int(71, 0)
        .real(42, 2.5)
        .g(3, "txt")
        .g(4, "")
        .g(0, "ENDTAB");

    d.table("VIEW", H_VIEW_TABLE, 0).g(0, "ENDTAB");
    d.table("UCS", H_UCS_TABLE, 0).g(0, "ENDTAB");

    d.table("APPID", H_APPID_TABLE, 1)
        .record(
            "APPID",
            H_APPID_ACAD,
            H_APPID_TABLE,
            "AcDbRegAppTableRecord",
        )
        .g(2, "ACAD")
        .int(70, 0)
        .g(0, "ENDTAB");

    // DIMSTYLE: its table carries a second subclass, and its records take
    // their handle on code 105, not 5.
    d.table("DIMSTYLE", H_DIMSTYLE_TABLE, 1)
        .g(100, "AcDbDimStyleTable")
        .int(71, 0)
        .g(0, "DIMSTYLE")
        .handle(105, H_DIMSTYLE_STANDARD)
        .handle(330, H_DIMSTYLE_TABLE)
        .g(100, "AcDbSymbolTableRecord")
        .g(100, "AcDbDimStyleTableRecord")
        .g(2, "Standard")
        .int(70, 0)
        .handle(340, H_STYLE_STANDARD)
        .g(0, "ENDTAB");

    d.table("BLOCK_RECORD", H_BLOCK_RECORD_TABLE, 2);
    for (h, name, layout) in [
        (H_MODEL_SPACE, "*Model_Space", H_LAYOUT_MODEL),
        (H_PAPER_SPACE, "*Paper_Space", H_LAYOUT_1),
    ] {
        d.record(
            "BLOCK_RECORD",
            h,
            H_BLOCK_RECORD_TABLE,
            "AcDbBlockTableRecord",
        )
        .g(2, name)
        .handle(340, layout);
    }
    d.g(0, "ENDTAB");

    d.endsec();
}

fn blocks(d: &mut Dxf) {
    d.section("BLOCKS");
    for (begin, end, owner, name, paper) in [
        (
            H_MODEL_BLOCK,
            H_MODEL_ENDBLK,
            H_MODEL_SPACE,
            "*Model_Space",
            false,
        ),
        (
            H_PAPER_BLOCK,
            H_PAPER_ENDBLK,
            H_PAPER_SPACE,
            "*Paper_Space",
            true,
        ),
    ] {
        d.g(0, "BLOCK")
            .handle(5, begin)
            .handle(330, owner)
            .g(100, "AcDbEntity");
        if paper {
            d.int(67, 1);
        }
        d.g(8, "0")
            .g(100, "AcDbBlockBegin")
            .g(2, name)
            .int(70, 0)
            .point(10, [0.0; 3])
            .g(3, name)
            .g(1, "");
        d.g(0, "ENDBLK")
            .handle(5, end)
            .handle(330, owner)
            .g(100, "AcDbEntity");
        if paper {
            d.int(67, 1);
        }
        d.g(8, "0").g(100, "AcDbBlockEnd");
    }
    d.endsec();
}

fn objects(d: &mut Dxf, lo: [f64; 2], hi: [f64; 2]) {
    d.section("OBJECTS");
    d.dictionary(
        H_ROOT_DICT,
        0,
        &[
            ("ACAD_GROUP", H_GROUP_DICT),
            ("ACAD_LAYOUT", H_LAYOUT_DICT),
            ("ACAD_MLINESTYLE", H_MLINESTYLE_DICT),
            ("ACAD_PLOTSTYLENAME", H_PLOTSTYLE_DICT),
        ],
    );
    d.dictionary(H_GROUP_DICT, H_ROOT_DICT, &[]);
    d.dictionary(
        H_LAYOUT_DICT,
        H_ROOT_DICT,
        &[("Layout1", H_LAYOUT_1), ("Model", H_LAYOUT_MODEL)],
    );
    d.dictionary(
        H_MLINESTYLE_DICT,
        H_ROOT_DICT,
        &[("Standard", H_MLINESTYLE_STANDARD)],
    );
    d.object("ACDBDICTIONARYWDFLT", H_PLOTSTYLE_DICT, H_ROOT_DICT)
        .g(100, "AcDbDictionary")
        .int(281, 1)
        .g(3, "Normal")
        .handle(350, H_PLOTSTYLE_NORMAL)
        .g(100, "AcDbDictionaryWithDefault")
        .handle(340, H_PLOTSTYLE_NORMAL);
    d.object("ACDBPLACEHOLDER", H_PLOTSTYLE_NORMAL, H_PLOTSTYLE_DICT);
    d.object("MLINESTYLE", H_MLINESTYLE_STANDARD, H_MLINESTYLE_DICT)
        .g(100, "AcDbMlineStyle")
        .g(2, "Standard")
        .int(70, 0)
        .g(3, "")
        .int(62, 256)
        .real(51, 90.0)
        .real(52, 90.0)
        .int(71, 2)
        .real(49, 0.5)
        .int(62, 256)
        .g(6, "BYLAYER")
        .real(49, -0.5)
        .int(62, 256)
        .g(6, "BYLAYER");
    for (h, name, flags, tab, owner) in [
        (H_LAYOUT_MODEL, "Model", 1, 0, H_MODEL_SPACE),
        (H_LAYOUT_1, "Layout1", 0, 1, H_PAPER_SPACE),
    ] {
        d.object("LAYOUT", h, H_LAYOUT_DICT)
            .g(100, "AcDbPlotSettings")
            .g(1, "")
            .g(2, "none_device")
            .g(4, "")
            .g(6, "")
            .real(40, 0.0)
            .real(41, 0.0)
            .real(42, 0.0)
            .real(43, 0.0)
            .real(44, 0.0)
            .real(45, 0.0)
            .real(46, 0.0)
            .real(47, 0.0)
            .real(48, 0.0)
            .real(49, 0.0)
            .real(140, 0.0)
            .real(141, 0.0)
            .real(142, 1.0)
            .real(143, 1.0)
            .int(70, 688)
            .int(72, 1)
            .int(73, 0)
            .int(74, 5)
            .g(7, "")
            .int(75, 16)
            .real(147, 1.0)
            .real(148, 0.0)
            .real(149, 0.0)
            .g(100, "AcDbLayout")
            .g(1, name)
            .int(70, flags)
            .int(71, tab)
            .point2(10, lo)
            .point2(11, hi)
            .point(12, [0.0; 3])
            .point(14, [lo[0], lo[1], 0.0])
            .point(15, [hi[0], hi[1], 0.0])
            .real(146, 0.0)
            .point(13, [0.0; 3])
            .point(16, [1.0, 0.0, 0.0])
            .point(17, [0.0, 1.0, 0.0])
            .int(76, 0)
            .handle(330, owner);
    }
    d.endsec();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Region2, Seg2};

    fn ring() -> Outline {
        Outline::one(Region2 {
            outer: Contour2::Circle {
                center: [47.0, 47.0],
                r: 47.0,
            },
            holes: vec![Contour2::Circle {
                center: [47.0, 47.0],
                r: 19.0,
            }],
        })
    }

    #[test]
    fn dxf_handles_are_unique_and_below_the_seed() {
        let f = dxf(&ring(), 0.01).unwrap();
        let lines: Vec<&str> = f.text.lines().collect();
        let mut handles = Vec::new();
        let mut seed = None;
        for pair in lines.chunks(2) {
            match pair[0].trim() {
                "5" | "105" => handles.push(u32::from_str_radix(pair[1], 16).unwrap()),
                _ => {}
            }
            if pair[1] == "$HANDSEED" {
                seed = Some(());
            }
        }
        assert!(seed.is_some());
        let mut sorted = handles.clone();
        sorted.sort_unstable();
        sorted.dedup();
        // `$HANDSEED`'s own value is on code 5 too: one more than the
        // largest object handle.
        let max = *sorted.last().unwrap();
        assert_eq!(sorted.len(), handles.len(), "a handle repeats");
        assert_eq!(max, FIRST_ENTITY + 2);
        assert!(f.text.ends_with("  0\nEOF\n"));
    }

    #[test]
    fn dxf_polyline_has_one_vertex_per_corner() {
        let square = Region2 {
            outer: Contour2::Path {
                start: [0.0, 0.0],
                segs: vec![
                    Seg2::Line { to: [10.0, 0.0] },
                    Seg2::Line { to: [10.0, 5.0] },
                    Seg2::Line { to: [0.0, 5.0] },
                    Seg2::Line { to: [0.0, 0.0] },
                ],
            },
            holes: vec![],
        };
        let f = dxf(&Outline::one(square), 0.01).unwrap();
        assert!(f.text.contains(" 90\n4\n 70\n1\n"), "{}", f.text);
        assert_eq!(f.entities.len(), 1);
        assert_eq!(f.entities[0].kind, KIND_LWPOLYLINE);
    }
}
