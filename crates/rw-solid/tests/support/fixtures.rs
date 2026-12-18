//! The models and checks the test binaries share: the fixtures' sources,
//! embedded at compile time, evaluated as the session evaluates them; the
//! lookups and contexts the producers take; and R3.4's volume bound.
//!
//! Mount it with `#[path = "support/fixtures.rs"] mod fixtures;`. Each
//! binary uses only some of it.
#![allow(dead_code, clippy::disallowed_methods, clippy::disallowed_types)]

use std::f64::consts::PI;
use std::path::PathBuf;

use rw_model::{
    EvalComponent, EvalOptions, EvaluatedModel, SourceSet, eval, parse_source_with_warnings,
};
use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::produce::{ProduceCtx, produce};
use rw_solid::tree::{Contour2, Node, Op, Point2, Seg2};
use rw_solid::{BuildCaps, ExportPlan, PartRequest, PlannedSolid, plan};

/// The default chord tolerance, millimetres.
pub const TOL: f64 = 0.01;

/// `fixtures/printable-kit`: 14 components.
pub const KIT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/printable-kit/rocket.rw.toml"
));

pub const CASE1: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/case1/rocket.rw.toml"
));

pub const CASE3: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/case3/rocket.rw.toml"
));

pub const CASE4: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/case4/rocket.rw.toml"
));

/// The research vehicle's main file alone, without the files it includes.
pub const RESEARCH_VEHICLE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/research-vehicle/rocket.rw.toml"
));

/// The line of the kit that places the vents.
pub const VENTS_AT: &str = r#"attach = { to = "ring_fwd.fore", at = "fore", radial = "33 mm" }"#;

/// The coaxial groove of finding C9: the forward ring falls into two rings.
pub const GROOVE: &str = "[c.groove]\ntype = \"centering_ring\"\n\
    attach = { to = \"ring_fwd.fore\", at = \"fore\" }\ncut = true\n\
    length = \"6 mm\"\nod = \"70 mm\"\nid = \"60 mm\"\n";

/// A 2 mm disc right through the body tube, 10 mm into the coupler.
pub const SPLIT_BODY: &str = "[c.split]\ntype = \"bulkhead\"\ncut = true\nod = \"200 mm\"\n\
    length = \"2 mm\"\nattach = { to = \"coupler.fore\", at = \"fore\", offset = \"10 mm\" }\n";

// ---------------------------------------------------------------- models

/// The model of one `rocket.rw.toml` source.
pub fn model_of(text: &str) -> EvaluatedModel {
    let (doc, _warnings) = parse_source_with_warnings("rocket.rw.toml", text).expect("source");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    eval(&set, &EvalOptions::default())
}

/// [`model_of`], with no `RW-E` diagnostic.
pub fn model_ok(text: &str) -> EvaluatedModel {
    let model = model_of(text);
    assert_no_errors(&model);
    model
}

/// [`model_of`], with `components` components.
pub fn model_n(text: &str, components: usize) -> EvaluatedModel {
    let model = model_of(text);
    assert_eq!(
        model.components.len(),
        components,
        "{:#?}",
        model.diagnostics
    );
    model
}

pub fn assert_no_errors(model: &EvaluatedModel) {
    let errors: Vec<_> = model
        .diagnostics
        .iter()
        .filter(|d| d.code.starts_with("RW-E"))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

/// The printable kit.
pub fn kit() -> EvaluatedModel {
    model_n(KIT, 14)
}

/// The kit with one piece of its text replaced.
pub fn kit_replacing(from: &str, to: &str) -> EvaluatedModel {
    assert!(KIT.contains(from), "the kit no longer holds {from:?}");
    model_of(&KIT.replacen(from, to, 1))
}

/// The kit's text with its `[c.vents]` table replaced by `table`.
pub fn kit_vents_text(table: &str) -> String {
    let vents = &KIT[KIT.find("[c.vents]").unwrap()..KIT.find("[c.boattail]").unwrap()];
    KIT.replacen(vents, table, 1)
}

/// The kit with its vents replaced by `cuts` (TOML of one or more cut
/// components), and no `RW-E` diagnostic.
pub fn kit_vents(cuts: &str) -> EvaluatedModel {
    model_ok(&kit_vents_text(&format!("{cuts}\n")))
}

/// The kit with `extra` appended, and no `RW-E` diagnostic.
pub fn kit_plus(extra: &str) -> EvaluatedModel {
    model_ok(&format!("{KIT}\n{extra}"))
}

pub fn component<'a>(model: &'a EvaluatedModel, id: &str) -> &'a EvalComponent {
    model
        .components
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no component {id}: {:#?}", model.diagnostics))
}

pub fn component_mut<'a>(model: &'a mut EvaluatedModel, id: &str) -> &'a mut EvalComponent {
    model.components.iter_mut().find(|c| c.id == id).expect(id)
}

/// The model's own geometry of a component.
pub fn geometry(model: &EvaluatedModel, id: &str) -> rw_geom::ComponentGeometry {
    rw_geom::build(model)
        .components
        .into_iter()
        .find(|g| g.id == id)
        .expect("geometry")
}

// ---------------------------------------------------------------- producing

pub fn ctx(model: &EvaluatedModel) -> ProduceCtx<'_> {
    ctx_at(model, TOL)
}

pub fn ctx_at(model: &EvaluatedModel, tolerance_mm: f64) -> ProduceCtx<'_> {
    ProduceCtx {
        model,
        tolerance_mm,
    }
}

/// The one body of a component in the body frame as its producer builds
/// it, before cuts, slots and placement: what `plan` hands on.
pub fn tree_of(model: &EvaluatedModel, id: &str) -> Node {
    let part = produce(&ctx(model), component(model, id)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(part.bodies.len(), 1, "{id}");
    part.body_at(0, 0).expect(id)
}

// ---------------------------------------------------------------- trees

/// A closed contour of straight lines through `points`, back to the first.
pub fn polygon(points: &[Point2]) -> Contour2 {
    Contour2::Path {
        start: points[0],
        segs: points[1..]
            .iter()
            .chain([&points[0]])
            .map(|p| Seg2::Line { to: *p })
            .collect(),
    }
}

/// `profile` revolved about +X, as component `id`.
pub fn revolve(id: &str, profile: Contour2) -> Node {
    Node::new(id, Some(id), Op::Revolve { profile })
}

/// A tube about +X from `x0` to `x1`, outer radius `ro` and inner radius
/// `ri`, millimetres.
pub fn tube(id: &str, x0: f64, x1: f64, ro: f64, ri: f64) -> Node {
    revolve(id, polygon(&[[x0, ri], [x1, ri], [x1, ro], [x0, ro]]))
}

// ---------------------------------------------------------------- planning

pub fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

pub fn request(id: &str) -> PartRequest {
    PartRequest {
        components: vec![id.to_string()],
        ..PartRequest::default()
    }
}

pub fn planned(model: &EvaluatedModel, request: &PartRequest) -> ExportPlan {
    plan(model, request, BuildCaps::default()).unwrap_or_else(|e| panic!("{e}"))
}

/// A planned solid in its placement, evaluated at the default tolerance and
/// its own segment count.
pub fn mesh_planned(s: &PlannedSolid) -> MeshSolid {
    mesh_planned_at(s, TOL)
}

pub fn mesh_planned_at(s: &PlannedSolid, tolerance_mm: f64) -> MeshSolid {
    let opts = MeshOptions {
        tolerance_mm,
        segments: s.segments,
    };
    evaluate(&s.placed(), &opts).unwrap_or_else(|e| panic!("{}: {e}", s.name))
}

/// `plan`, every solid evaluated at the plan's tolerance, then `settle`:
/// what every export path writes from.
pub fn settled(model: &EvaluatedModel, request: &PartRequest) -> (ExportPlan, Vec<MeshSolid>) {
    let mut p = planned(model, request);
    let tolerance = p.options.tolerance_mm;
    let mut meshes: Vec<MeshSolid> = p
        .solids
        .iter()
        .map(|s| mesh_planned_at(s, tolerance))
        .collect();
    p.settle(&mut meshes).unwrap_or_else(|e| panic!("{e}"));
    (p, meshes)
}

// ---------------------------------------------------------------- volumes

/// R3.4: the mesh volume is within `2 x tolerance x area` of the analytic one.
pub fn within_bound(solid: &MeshSolid, analytic: f64) {
    let bound = 2.0 * TOL * solid.area;
    let off = (solid.volume - analytic).abs();
    assert!(
        off <= bound,
        "volume {} is {off} from {analytic}, bound {bound}",
        solid.volume
    );
}

/// [`within_bound`] for `what`. Returns the difference, mesh minus
/// reference.
pub fn within_bound_by(solid: &MeshSolid, reference: f64, what: &str) -> f64 {
    let bound = 2.0 * TOL * solid.area;
    let off = solid.volume - reference;
    assert!(
        off.abs() <= bound,
        "{what}: volume {} is {off} from {reference}, bound {bound}",
        solid.volume
    );
    off
}

/// R3.4 over a set of solids: the summed volume is within `2 x tolerance x
/// summed area` of `reference`. Prints and returns the measured difference,
/// mesh minus reference, mm^3.
pub fn within_r3_4(what: &str, solids: &[MeshSolid], reference: f64) -> f64 {
    let volume: f64 = solids.iter().map(|s| s.volume).sum();
    let area: f64 = solids.iter().map(|s| s.area).sum();
    let bound = 2.0 * TOL * area;
    let difference = volume - reference;
    println!(
        "{what}: mesh {volume:.3} mm^3, reference {reference:.3} mm^3, difference {difference:+.3} mm^3, bound {bound:.1} mm^3 ({} solid(s))",
        solids.len()
    );
    assert!(
        difference.abs() <= bound,
        "{what}: {volume} is {difference} from {reference}, bound {bound}"
    );
    difference
}

/// A tube's volume from its outer and bore diameters and its length.
pub fn tube_volume(od: f64, bore: f64, length: f64) -> f64 {
    PI * 0.25 * (od * od - bore * bore) * length
}

/// The area of the strip `|z| <= half` of a disc of radius `r`.
pub fn disc_strip(r: f64, half: f64) -> f64 {
    half * (r * r - half * half).sqrt() + r * r * (half / r).asin()
}

// ---------------------------------------------------------------- files

pub fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// `RW_BLESS=1`: rewrite the committed snapshots instead of comparing.
pub fn blessing() -> bool {
    std::env::var("RW_BLESS").ok().as_deref() == Some("1")
}
