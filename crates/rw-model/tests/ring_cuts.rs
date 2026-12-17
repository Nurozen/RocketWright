//! Cuts in centering rings, bulkheads and engine blocks (D10), through the
//! whole evaluation: the cut's parent is the solid it names, and the things
//! that follow from that parent (`attach.rs`, module doc) are pinned here.

use rw_model::{
    AnchorKind, EvalComponent, EvalOptions, EvalShape, EvaluatedModel, SourceSet, eval,
    parse_source_with_warnings,
};

const KIT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/printable-kit/rocket.rw.toml"
));

/// A tube with a motor mount, a ring on the mount, a bulkhead and an engine
/// block; `extra` adds the parts under test.
fn rocket(extra: &str) -> String {
    format!(
        r#"
[c.body]
type = "body_tube"
length = "300 mm"
od = "54 mm"
id = "50 mm"

[c.mount]
type = "inner_tube"
attach = {{ to = "body.aft", at = "aft" }}
length = "100 mm"
od = "26 mm"
id = "24 mm"

[c.ring]
type = "centering_ring"
attach = {{ to = "mount.fore", at = "fore" }}
length = "6 mm"
id = "26 mm"

[c.plate]
type = "bulkhead"
attach = {{ to = "body.fore", at = "fore", offset = "50 mm" }}
length = "6 mm"

[c.block]
type = "engine_block"
attach = {{ to = "mount.fore", at = "fore" }}
length = "5 mm"
id = "18 mm"
{extra}
"#
    )
}

fn evaluate(text: &str) -> EvaluatedModel {
    let (doc, warnings) = parse_source_with_warnings("rocket.rw.toml", text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    eval(&set, &EvalOptions::default())
}

fn comp<'a>(m: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    m.components
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no component `{id}`"))
}

fn codes(m: &EvaluatedModel) -> Vec<(String, String)> {
    m.diagnostics
        .iter()
        .map(|d| (d.code.clone(), d.path.clone().unwrap_or_default()))
        .collect()
}

fn od(c: &EvalComponent) -> f64 {
    match c.shape {
        EvalShape::Bulkhead { od, .. }
        | EvalShape::CenteringRing { od, .. }
        | EvalShape::EngineBlock { od, .. } => od,
        _ => panic!("`{}` has no od", c.id),
    }
}

/// The kit's three vent holes belong to the forward ring.
#[test]
fn the_kits_vents_are_cut_from_the_forward_ring() {
    let m = evaluate(KIT);
    assert!(m.diagnostics.is_empty(), "{:#?}", m.diagnostics);
    let vents = comp(&m, "vents");
    assert!(vents.cut);
    assert_eq!(vents.parent.as_deref(), Some("ring_fwd"));
    assert_eq!(vents.containment, AnchorKind::Inner);
    assert_eq!(vents.instances.len(), 3);
    assert!((vents.radial - 0.033).abs() < 1e-12);
    let ring = comp(&m, "ring_fwd");
    assert_eq!(ring.children, vec!["vents".to_string()]);
    assert_eq!(ring.parent.as_deref(), Some("body"));
    assert!((vents.x_fore - ring.x_fore).abs() < 1e-12);
    assert!((vents.x_aft - ring.x_aft).abs() < 1e-12);
    // The other ring has no cut and no children.
    assert!(comp(&m, "ring_aft").children.is_empty());
    assert!(
        !comp(&m, "body").children.contains(&"vents".to_string()),
        "the tube no longer owns the vents"
    );
}

/// Each of the three solids parents a cut that names it; the same part
/// without `cut` is a sibling in the tube, as before.
#[test]
fn cuts_follow_the_solid_and_plain_parts_do_not() {
    let m = evaluate(&rocket(
        r#"
[c.in_ring]
type = "bulkhead"
attach = { to = "ring.fore", at = "fore", radial = "19 mm" }
cut = true
length = "6 mm"
od = "6 mm"

[c.in_plate]
type = "bulkhead"
attach = { to = "plate.fore", at = "fore" }
cut = true
length = "6 mm"
od = "8 mm"

[c.in_block]
type = "bulkhead"
attach = { to = "block.fore", at = "fore", radial = "10.5 mm" }
cut = true
length = "5 mm"
od = "2 mm"

[c.by_ring]
type = "bulkhead"
attach = { to = "ring.aft", at = "fore" }
length = "2 mm"
od = "10 mm"
"#,
    ));
    assert!(m.diagnostics.is_empty(), "{:#?}", m.diagnostics);
    for (id, parent) in [
        ("in_ring", "ring"),
        ("in_plate", "plate"),
        ("in_block", "block"),
        ("by_ring", "body"),
    ] {
        assert_eq!(comp(&m, id).parent.as_deref(), Some(parent), "{id}");
        assert!(
            comp(&m, parent).children.contains(&id.to_string()),
            "{parent} lists {id}"
        );
    }
    assert!(!comp(&m, "in_ring").aero);
}

/// A ring, bulkhead or engine block's `od` defaults to its parent's bore. A
/// tube has one; a ring has none, so a cut with no `od` placed against a
/// ring resolves as it did before D10: in the tube, with the tube's bore,
/// and a project written then stays valid. With an `od` it cuts the ring.
#[test]
fn a_ring_cut_with_no_od_resolves_as_before() {
    let text = |cut: bool, od: &str| {
        rocket(&format!(
            r#"
[c.disc]
type = "bulkhead"
attach = {{ to = "ring.fore", at = "fore" }}
cut = {cut}
length = "6 mm"
{od}
"#
        ))
    };
    for cut in [false, true] {
        let m = evaluate(&text(cut, ""));
        assert!(m.diagnostics.is_empty(), "{cut}: {:#?}", m.diagnostics);
        assert!((od(comp(&m, "disc")) - 0.050).abs() < 1e-12, "tube bore");
        assert_eq!(comp(&m, "disc").parent.as_deref(), Some("body"), "{cut}");
    }
    let sized = evaluate(&text(true, "od = \"8 mm\""));
    assert!(sized.diagnostics.is_empty(), "{:#?}", sized.diagnostics);
    assert_eq!(comp(&sized, "disc").parent.as_deref(), Some("ring"));
}

/// Side effect: `radial = "inner"` rests a part against its parent's bore
/// wall. A ring has no bore, so the keyword puts a ring cut on the axis.
#[test]
fn radial_inner_on_a_ring_cut_is_the_axis() {
    let text = |cut: bool| {
        rocket(&format!(
            r#"
[c.pin]
type = "bulkhead"
attach = {{ to = "ring.fore", at = "fore", radial = "inner" }}
cut = {cut}
length = "6 mm"
od = "4 mm"
"#
        ))
    };
    let plain = evaluate(&text(false));
    assert!((comp(&plain, "pin").radial - (0.025 - 0.002)).abs() < 1e-12);
    let cut = evaluate(&text(true));
    assert!(cut.diagnostics.is_empty(), "{:#?}", cut.diagnostics);
    assert_eq!(comp(&cut, "pin").radial, 0.0);
}

/// Side effect: the ring has a child, so the cut comes straight after its
/// ring in the evaluated component order, ahead of the ring's later siblings.
#[test]
fn a_ring_cut_follows_its_ring_in_tree_order() {
    let text = |cut: bool| {
        rocket(&format!(
            r#"
[c.a_hole]
type = "bulkhead"
attach = {{ to = "plate.fore", at = "fore" }}
cut = {cut}
length = "6 mm"
od = "8 mm"
"#
        ))
    };
    let order =
        |m: &EvaluatedModel| -> Vec<String> { m.components.iter().map(|c| c.id.clone()).collect() };
    // Not a cut: a sibling of the plate in the tube, ordered by id at the
    // same station.
    assert_eq!(
        order(&evaluate(&text(false))),
        ["body", "a_hole", "plate", "block", "mount", "ring"]
    );
    assert_eq!(
        order(&evaluate(&text(true))),
        ["body", "plate", "a_hole", "block", "mount", "ring"]
    );
}

/// A second cut placed against a ring cut's anchor lands in the ring with
/// it. A part that is not a cut, placed there, resolves as it did before
/// D10: the ring's sibling in the tube, with the tube's bore as its `od`,
/// and no diagnostic.
#[test]
fn a_part_placed_against_a_ring_cut_resolves_as_before() {
    let m = evaluate(&rocket(
        r#"
[c.vent]
type = "bulkhead"
attach = { to = "ring.fore", at = "fore", radial = "19 mm" }
cut = true
length = "6 mm"
od = "6 mm"

[c.vent2]
type = "bulkhead"
attach = { to = "vent.fore", at = "fore", radial = "19 mm", spin = "180 deg" }
cut = true
length = "6 mm"
od = "6 mm"

[c.shelf]
type = "bulkhead"
attach = { to = "vent.aft", at = "fore" }
length = "2 mm"
"#,
    ));
    assert!(m.diagnostics.is_empty(), "{:#?}", m.diagnostics);
    assert_eq!(comp(&m, "vent2").parent.as_deref(), Some("ring"));
    assert_eq!(comp(&m, "shelf").parent.as_deref(), Some("body"));
    assert!((od(comp(&m, "shelf")) - 0.050).abs() < 1e-12, "tube bore");
}

/// `RW-E057` keeps its meaning: a cut with nothing to cut from. A ring with
/// no parent of its own is still something to cut from.
#[test]
fn a_cut_with_no_parent_is_still_rw_e057() {
    let m = evaluate(
        r#"
[c.body]
type = "body_tube"
length = "300 mm"
od = "54 mm"
id = "50 mm"

[c.hole]
type = "bulkhead"
cut = true
length = "6 mm"
od = "8 mm"
"#,
    );
    let got = codes(&m);
    assert!(
        got.contains(&("RW-E057".to_string(), "/c/hole/cut".to_string())),
        "{got:?}"
    );
}
