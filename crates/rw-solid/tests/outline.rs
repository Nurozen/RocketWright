//! Flat outlines (R5.3, R5.4, R5.5) on the printable kit
//! (`fixtures/printable-kit`): the fins and the forward ring with its three
//! vents as regions, then as DXF and SVG text, and the cuts a region cannot
//! hold.
//!
//! Every test name starts with `outline`, `dxf` or `svg`, so that
//! `cargo test -p rw-solid -- outline dxf svg` runs them all.
//!
//! Set `RW_OUTLINE_OUT=<dir>` to also write `fins.dxf`, `fins.svg`,
//! `ring_fwd.dxf` and `ring_fwd.svg` there, for the bar's judge
//! (`outline_writes_kit_files_for_the_judge`).
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use rw_model::{
    EvalComponent, EvalOptions, EvaluatedModel, SourceSet, eval, parse_source_with_warnings,
};
use rw_solid::outline::outline;
use rw_solid::produce::{ProduceCtx, apply_cuts, produce};
use rw_solid::tree::{Contour2, Region2, Seg2};
use rw_solid::write::dxf::dxf;
use rw_solid::write::svg::svg;
use rw_solid::write::{EntityCount, TextFile};
use rw_solid::{SolidError, SolidErrorKind};

const TOL: f64 = 0.01;

const KIT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/printable-kit/rocket.rw.toml"
));

/// The line of the kit that places the vents.
const VENTS_AT: &str = r#"attach = { to = "ring_fwd.fore", at = "fore", radial = "33 mm" }"#;

fn model_of(text: &str) -> EvaluatedModel {
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("kit source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    eval(&set, &EvalOptions::default())
}

fn kit() -> EvaluatedModel {
    model_of(KIT)
}

fn kit_with(from: &str, to: &str) -> EvaluatedModel {
    assert!(KIT.contains(from), "the kit no longer holds {from:?}");
    model_of(&KIT.replacen(from, to, 1))
}

/// The kit with the `[c.vents]` table replaced by `table`.
fn kit_vents(table: &str) -> EvaluatedModel {
    let vents = &KIT[KIT.find("[c.vents]").unwrap()..KIT.find("[c.boattail]").unwrap()];
    model_of(&KIT.replacen(vents, table, 1))
}

fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    model.components.iter().find(|c| c.id == id).expect(id)
}

/// The outline of the first instance of `id`, read from its solid with its
/// cuts made, as the planner reads it.
fn outline_of(model: &EvaluatedModel, id: &str) -> Result<Region2, SolidError> {
    let ctx = ProduceCtx {
        model,
        tolerance_mm: TOL,
    };
    let c = component(model, id);
    let part = produce(&ctx, c)?;
    let tree = part.body_at(0, 0).expect("a body at the first instance");
    let (tree, _) = apply_cuts(&ctx, c, tree)?;
    outline(&ctx, c, &tree)
}

fn region(model: &EvaluatedModel, id: &str) -> Region2 {
    outline_of(model, id).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn circle(c: &Contour2) -> ([f64; 2], f64) {
    match c {
        Contour2::Circle { center, r } => (*center, *r),
        Contour2::Path { .. } => panic!("not a circle: {c:?}"),
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1.0e-6
}

fn row(layer: &str, kind: &str, count: u32) -> EntityCount {
    EntityCount {
        layer: layer.to_string(),
        kind: kind.to_string(),
        count,
    }
}

/// The value of header variable `name` in a DXF text (the line after its
/// group code).
fn header_value<'a>(text: &'a str, name: &str) -> &'a str {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|l| *l == name)
        .unwrap_or_else(|| panic!("{name} missing"));
    lines[at + 2]
}

// ---------------------------------------------------------------- regions

#[test]
fn outline_ring_fwd_is_outer_circle_bore_and_three_vents() {
    let r = region(&kit(), "ring_fwd");
    let (c, outer) = circle(&r.outer);
    assert_eq!((c, outer), ([47.0, 47.0], 47.0));
    assert_eq!(r.holes.len(), 4, "{r:?}");
    assert_eq!(circle(&r.holes[0]), ([47.0, 47.0], 19.0), "the bore first");
    // Vents at 90, 210 and 330 degrees, 33 mm out: body +Y right, +Z up.
    let s = 33.0 * (3.0_f64).sqrt() / 2.0;
    let want = [[47.0, 80.0], [47.0 - s, 30.5], [47.0 + s, 30.5]];
    for (hole, w) in r.holes[1..].iter().zip(want) {
        let (c, rr) = circle(hole);
        assert_eq!(rr, 9.0);
        assert!(close(c[0], w[0]) && close(c[1], w[1]), "{c:?} != {w:?}");
    }
}

#[test]
fn outline_fins_is_planform_plus_tab_from_the_lower_left() {
    let r = region(&kit(), "fins");
    assert!(r.holes.is_empty());
    let Contour2::Path { start, segs } = &r.outer else {
        panic!("a fin is a path: {r:?}");
    };
    assert_eq!(segs.len(), 8, "{segs:?}");
    assert!(segs.iter().all(|s| matches!(s, Seg2::Line { .. })));
    let mut xs = vec![start[0]];
    let mut ys = vec![start[1]];
    for s in segs {
        let p = s.end().unwrap();
        xs.push(p[0]);
        ys.push(p[1]);
    }
    let min = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let max = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert_eq!((min(&xs), min(&ys)), (0.0, 0.0));
    assert_eq!((max(&xs), max(&ys)), (100.0, 84.0));
    // The tab is at the bottom: 60 mm of the 4 mm strip from x = 20 to 80.
    let low: Vec<f64> = xs
        .iter()
        .zip(&ys)
        .filter(|(_, y)| **y == 0.0)
        .map(|(x, _)| *x)
        .collect();
    assert_eq!((min(&low), max(&low)), (20.0, 80.0));
}

#[test]
fn outline_of_a_part_that_is_not_flat_names_the_supported_kinds() {
    let e = outline_of(&kit(), "body").unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::WrongFormat);
    assert_eq!(e.component.as_deref(), Some("body"));
    for kind in [
        "trapezoidal_fin_set",
        "elliptical_fin_set",
        "freeform_fin_set",
        "centering_ring",
        "bulkhead",
        "engine_block",
    ] {
        assert!(e.message.contains(kind), "{}", e.message);
    }
    assert!(e.message.contains("body_tube"), "{}", e.message);
}

#[test]
fn outline_bulkhead_without_cuts_is_one_circle() {
    let r = region(&kit(), "bulkhead");
    assert_eq!(circle(&r.outer), ([47.0, 47.0], 47.0));
    assert!(r.holes.is_empty());
}

#[test]
fn outline_hole_that_breaks_the_outer_edge_is_unsupported() {
    let m = kit_with(VENTS_AT, &VENTS_AT.replace("33 mm", "40 mm"));
    let e = outline_of(&m, "ring_fwd").unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::Unsupported, "{e}");
    assert!(e.message.contains("outer edge"), "{e}");
    assert_eq!(e.component.as_deref(), Some("ring_fwd"));
}

#[test]
fn outline_hole_that_overlaps_the_bore_is_unsupported() {
    let m = kit_with(VENTS_AT, &VENTS_AT.replace("33 mm", "25 mm"));
    let e = outline_of(&m, "ring_fwd").unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::Unsupported, "{e}");
    assert!(e.message.contains("bore"), "{e}");
}

#[test]
fn outline_holes_that_overlap_each_other_are_unsupported() {
    let m = kit_with("instances = { count = 3,", "instances = { count = 12,");
    let e = outline_of(&m, "ring_fwd").unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::Unsupported, "{e}");
    assert!(e.message.contains("overlap"), "{e}");
}

#[test]
fn outline_hole_that_stops_inside_the_part_is_unsupported() {
    // A 3 mm deep pocket in the 6 mm ring.
    let m = kit_vents(
        "[c.vents]\ntype = \"bulkhead\"\nname = \"Pockets\"\n\
         attach = { to = \"ring_fwd.fore\", at = \"fore\", radial = \"33 mm\" }\n\
         instances = { count = 3, pattern = \"radial\", start = \"90 deg\" }\n\
         cut = true\nlength = \"3 mm\"\nod = \"18 mm\"\n\n",
    );
    let e = outline_of(&m, "ring_fwd").unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::Unsupported, "{e}");
    assert!(e.message.contains("does not pass through"), "{e}");
}

/// A cutter that is not round about an axis parallel to the body axis (a
/// rail button, a cone) cannot be written in the kit: the model attaches
/// surface and shell kinds to the body, never to a ring. The refusal is
/// covered by `outline`'s own unit tests of the rectangle test.
#[test]
fn outline_surface_kinds_never_become_a_ring_cut() {
    let m = kit_vents(
        "[c.vents]\ntype = \"rail_button\"\nname = \"Button\"\n\
         attach = { to = \"ring_fwd.fore\", at = \"fore\", radial = \"33 mm\" }\n\
         cut = true\nod = \"10 mm\"\nid = \"8 mm\"\nheight = \"10 mm\"\n\
         base_height = \"2 mm\"\nflange_height = \"2 mm\"\n\n",
    );
    assert_eq!(component(&m, "vents").parent.as_deref(), Some("body"));
    assert_eq!(region(&m, "ring_fwd").holes.len(), 1, "only the bore");
}

#[test]
fn outline_ring_cutter_that_would_leave_an_island_is_unsupported() {
    let m = kit_vents(
        "[c.vents]\ntype = \"centering_ring\"\nname = \"Groove\"\n\
         attach = { to = \"ring_fwd.fore\", at = \"fore\" }\ncut = true\n\
         length = \"6 mm\"\nod = \"70 mm\"\nid = \"60 mm\"\n\n",
    );
    let e = outline_of(&m, "ring_fwd").unwrap_err();
    assert_eq!(e.kind, SolidErrorKind::Unsupported, "{e}");
    assert!(e.message.contains("island"), "{e}");
}

#[test]
fn outline_cut_that_misses_the_part_is_left_out() {
    // Outside the rim: removes nothing, as `cut_children` leaves it out.
    let m = kit_with(VENTS_AT, &VENTS_AT.replace("33 mm", "60 mm"));
    let r = region(&m, "ring_fwd");
    assert_eq!(r.holes.len(), 1, "only the bore: {r:?}");
}

// ---------------------------------------------------------------- DXF

fn kit_file(id: &str, write: fn(&Region2, f64) -> Result<TextFile, SolidError>) -> TextFile {
    write(&region(&kit(), id), TOL).unwrap_or_else(|e| panic!("{id}: {e}"))
}

#[test]
fn dxf_ring_fwd_has_r2000_header_layers_and_five_circles() {
    let f = kit_file("ring_fwd", dxf);
    assert_eq!(
        f.entities,
        [row("HOLES", "CIRCLE", 4), row("OUTLINE", "CIRCLE", 1)]
    );
    let t = &f.text;
    assert_eq!(header_value(t, "$ACADVER"), "AC1015");
    assert_eq!(header_value(t, "$INSUNITS"), "4");
    assert_eq!(header_value(t, "$MEASUREMENT"), "1");
    for section in [
        "HEADER", "CLASSES", "TABLES", "BLOCKS", "ENTITIES", "OBJECTS",
    ] {
        assert!(
            t.contains(&format!("  0\nSECTION\n  2\n{section}\n")),
            "{section}"
        );
    }
    for name in ["*Model_Space", "*Paper_Space", "OUTLINE", "HOLES"] {
        assert!(t.contains(&format!("  2\n{name}\n")), "{name}");
    }
    assert_eq!(t.matches("\nCIRCLE\n").count(), 5);
    assert_eq!(t.matches("\nAcDbCircle\n").count(), 5);
    assert!(!t.contains("POLYLINE"));
    assert!(t.contains(" 40\n47.0\n") && t.contains(" 40\n19.0\n") && t.contains(" 40\n9.0\n"));
    assert!(t.ends_with("  0\nEOF\n"));
}

#[test]
fn dxf_fins_is_one_closed_lwpolyline_of_eight_vertices() {
    let f = kit_file("fins", dxf);
    assert_eq!(f.entities, [row("OUTLINE", "LWPOLYLINE", 1)]);
    let t = &f.text;
    assert_eq!(t.matches("\nLWPOLYLINE\n").count(), 1);
    assert!(t.contains("100\nAcDbPolyline\n 90\n8\n 70\n1\n"), "{t}");
    assert!(!t.contains("\nCIRCLE\n") && !t.contains("\nHOLES\n 100"));
    assert_eq!(header_value(t, "$EXTMAX"), "100.0");
}

#[test]
fn dxf_is_the_same_bytes_every_run() {
    assert_eq!(kit_file("ring_fwd", dxf), kit_file("ring_fwd", dxf));
    assert_eq!(kit_file("fins", svg), kit_file("fins", svg));
}

// ---------------------------------------------------------------- SVG

#[test]
fn svg_ring_fwd_is_one_compound_path_of_five_arc_circles() {
    let f = kit_file("ring_fwd", svg);
    assert_eq!(
        f.entities,
        [row("HOLES", "CIRCLE", 4), row("OUTLINE", "CIRCLE", 1)]
    );
    let t = &f.text;
    assert!(
        t.contains(r#"width="94mm" height="94mm" viewBox="0 0 94 94""#),
        "{t}"
    );
    assert_eq!(t.matches("<path").count(), 1);
    assert!(!t.contains("<circle"));
    assert!(t.contains(r##"fill="none" fill-rule="evenodd" stroke="#000" stroke-width="0.1""##));
    assert_eq!(t.matches('M').count(), 5);
    assert_eq!(t.matches('Z').count(), 5);
    assert_eq!(t.matches(" A ").count(), 10);
    // The outer circle, then the bore; the top vent is drawn near the top
    // of the page (y down).
    assert!(t.contains("d=\"M 0,47 A 47,47 0 1 0 94,47 A 47,47 0 1 0 0,47 Z M 28,47 A 19,19"));
    assert!(t.contains("M 38,14 A 9,9 0 1 0 56,14"), "{t}");
}

#[test]
fn svg_fins_is_lines_only_with_the_tab_at_the_bottom() {
    let f = kit_file("fins", svg);
    assert_eq!(f.entities, [row("OUTLINE", "PATH", 1)]);
    let t = &f.text;
    assert!(
        t.contains(r#"width="100mm" height="84mm" viewBox="0 0 100 84""#),
        "{t}"
    );
    let d = &t[t.find(" d=\"").unwrap() + 4..];
    let d = &d[..d.find('"').unwrap()];
    assert!(
        d.chars()
            .filter(char::is_ascii_alphabetic)
            .all(|c| "MLZ".contains(c)),
        "{d}"
    );
    assert_eq!(d.matches(" L ").count(), 7, "{d}");
    // The tab's lower edge is the page's bottom line, y = 84.
    assert!(d.contains("20,84") && d.contains("80,84"), "{d}");
}

// ---------------------------------------------------------------- files

#[test]
fn outline_writes_kit_files_for_the_judge() {
    let Some(dir) = std::env::var_os("RW_OUTLINE_OUT") else {
        println!("RW_OUTLINE_OUT is not set: no files written");
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    for id in ["fins", "ring_fwd"] {
        std::fs::write(dir.join(format!("{id}.dxf")), kit_file(id, dxf).text).unwrap();
        std::fs::write(dir.join(format!("{id}.svg")), kit_file(id, svg).text).unwrap();
    }
    println!("wrote four files to {}", dir.display());
}

// ---------------------------------------------------------------- instances

/// The area a region encloses: its outer circle less its holes, every
/// contour a circle (a disc's outline).
fn disc_area(r: &Region2) -> f64 {
    let area = |c: &Contour2| std::f64::consts::PI * circle(c).1 * circle(c).1;
    area(&r.outer) - r.holes.iter().map(area).sum::<f64>()
}

/// Holes through a closed, connected triangle mesh: its genus, from
/// Euler's formula `V - E + F = 2 - 2 g`.
fn genus(mesh: &rw_solid::mesh::MeshSolid) -> i64 {
    let mut edges = std::collections::BTreeSet::new();
    for t in &mesh.triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            edges.insert((a.min(b), a.max(b)));
        }
    }
    let used: std::collections::BTreeSet<u32> = mesh.triangles.iter().flatten().copied().collect();
    let chi = used.len() as i64 - edges.len() as i64 + mesh.triangles.len() as i64;
    (2 - chi) / 2
}

/// C2, G2: the forward ring as two instances 30 mm apart, and the vents
/// moved 30 mm aft so that they pass through the second ring only. Every
/// instance's outline holds what its own solid holds: the same number of
/// holes, and the same area (the solid's volume over its 6 mm length, within
/// R3.4's bound).
#[test]
fn outline_of_every_instance_holds_that_instance_s_own_cuts() {
    use rw_solid::mesh::{MeshOptions, evaluate};
    use rw_solid::plan::{Instances, PartFormat, PartRequest};
    use rw_solid::{BuildCaps, plan};
    let text = KIT
        .replacen(
            "id = \"38 mm\"\n\n[c.ring_aft]",
            "id = \"38 mm\"\ninstances = { count = 2, pattern = \"linear\", spacing = \"30 mm\" }\n\n[c.ring_aft]",
            1,
        )
        .replacen(VENTS_AT, &VENTS_AT.replace("at = \"fore\",", "at = \"fore\", offset = \"30 mm\","), 1);
    let model = model_of(&text);
    assert!(
        model
            .diagnostics
            .iter()
            .all(|d| !d.code.starts_with("RW-E")),
        "{:#?}",
        model.diagnostics
    );
    let mut holes_seen = Vec::new();
    for format in [PartFormat::Dxf, PartFormat::Svg, PartFormat::Stl] {
        let p = plan(
            &model,
            &PartRequest {
                components: vec!["ring_fwd".to_string()],
                format,
                instances: Instances::All,
                ..PartRequest::default()
            },
            BuildCaps::default(),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(p.solids.len(), 2);
        for s in &p.solids {
            let r = s.outline.as_ref().expect("a ring has an outline");
            let mesh = evaluate(
                &s.placed(),
                &MeshOptions {
                    tolerance_mm: TOL,
                    segments: s.segments,
                },
            )
            .unwrap_or_else(|e| panic!("{}: {e}", s.name));
            assert_eq!(mesh.parts, 1);
            // The bore and every vent: one hole of the outline each.
            assert_eq!(
                genus(&mesh),
                r.holes.len() as i64,
                "{} ({format:?}): the solid and its outline disagree on holes",
                s.name
            );
            let bound = 2.0 * TOL * mesh.area;
            assert!(
                (disc_area(r) * 6.0 - mesh.volume).abs() < bound,
                "{}: outline area {} x 6 vs volume {}",
                s.name,
                disc_area(r),
                mesh.volume
            );
            holes_seen.push(r.holes.len());
        }
    }
    // The first ring has only its bore; the second its bore and three vents.
    assert_eq!(holes_seen, [1, 4, 1, 4, 1, 4]);
}
