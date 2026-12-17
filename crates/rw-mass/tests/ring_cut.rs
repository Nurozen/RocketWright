//! Cuts in a centering ring, bulkhead or engine block (D10) remove the ring's
//! material, not the tube's (MI-25). The models are evaluated from source, so
//! the cut's parent is the one the model derives.

mod common;

use std::f64::consts::PI;

use common::assert_close;
use rw_mass::{ComponentMass, MassModel};
use rw_model::{EvalOptions, EvaluatedModel, SourceSet, eval, parse_source_with_warnings};

const RHO_TUBE: f64 = 1200.0;
const RHO_RING: f64 = 700.0;
const RHO_PLATE: f64 = 2700.0;
const RHO_BLOCK: f64 = 450.0;

/// A tube with a mount, a ring, a bulkhead and an engine block, each of a
/// different density; `extra` adds the cuts.
fn rocket(ring_extra: &str, extra: &str) -> String {
    format!(
        r#"
[c.body]
type = "body_tube"
material = "tube"
length = "300 mm"
od = "54 mm"
id = "50 mm"

[c.mount]
type = "inner_tube"
material = "tube"
attach = {{ to = "body.aft", at = "aft" }}
length = "100 mm"
od = "26 mm"
id = "24 mm"

[c.ring]
type = "centering_ring"
material = "ring"
attach = {{ to = "mount.fore", at = "fore" }}
length = "6 mm"
od = "50 mm"
id = "26 mm"
{ring_extra}

[c.plate]
type = "bulkhead"
material = "plate"
attach = {{ to = "body.fore", at = "fore", offset = "50 mm" }}
length = "4 mm"
od = "50 mm"

[c.block]
type = "engine_block"
material = "block"
attach = {{ to = "mount.inner", at = "fore" }}
length = "5 mm"
od = "24 mm"
id = "12 mm"
{extra}

[materials.tube]
density = "{RHO_TUBE} kg/m^3"

[materials.ring]
density = "{RHO_RING} kg/m^3"

[materials.plate]
density = "{RHO_PLATE} kg/m^3"

[materials.block]
density = "{RHO_BLOCK} kg/m^3"
"#
    )
}

const CUTS: &str = r#"
[c.vents]
type = "bulkhead"
attach = { to = "ring.fore", at = "fore", radial = "19 mm" }
instances = { count = 3, pattern = "radial" }
cut = true
length = "6 mm"
od = "6 mm"

[c.port]
type = "bulkhead"
attach = { to = "plate.fore", at = "fore" }
cut = true
length = "4 mm"
od = "8 mm"

[c.wire]
type = "bulkhead"
attach = { to = "block.fore", at = "fore", radial = "9 mm" }
cut = true
length = "5 mm"
od = "2 mm"
"#;

fn evaluate(text: &str) -> EvaluatedModel {
    let (doc, warnings) = parse_source_with_warnings("rocket.rw.toml", text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    let m = eval(&set, &EvalOptions::default());
    assert!(m.diagnostics.is_empty(), "{:#?}", m.diagnostics);
    m
}

fn mass(text: &str) -> MassModel {
    let m = evaluate(text);
    let g = rw_geom::build(&m);
    MassModel::new(&m, &g, &[])
}

fn part(mm: &MassModel, id: &str) -> ComponentMass {
    mm.breakdown()
        .into_iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no part `{id}`"))
}

fn disc(d: f64, l: f64) -> f64 {
    PI * (0.5 * d).powi(2) * l
}

/// Each cut weighs minus its volume at the density of the solid it names,
/// once per instance, and the rocket is lighter by exactly that.
#[test]
fn a_cut_removes_its_volume_at_the_named_solids_density() {
    let whole = mass(&rocket("", ""));
    let holed = mass(&rocket("", CUTS));

    let vents = RHO_RING * 3.0 * disc(0.006, 0.006);
    let port = RHO_PLATE * disc(0.008, 0.004);
    let wire = RHO_BLOCK * disc(0.002, 0.005);
    assert_close("vents", part(&holed, "vents").mass, -vents, 1e-12);
    assert_close("port", part(&holed, "port").mass, -port, 1e-12);
    assert_close("wire", part(&holed, "wire").mass, -wire, 1e-12);

    // The solids themselves and the tube are as before.
    for id in ["body", "mount", "ring", "plate", "block"] {
        assert_eq!(part(&holed, id).mass, part(&whole, id).mass, "{id}");
    }
    assert_close(
        "dry mass",
        holed.dry().mass,
        whole.dry().mass - vents - port - wire,
        1e-12,
    );
    // The ring with its three vents, by hand.
    let ring = RHO_RING * (disc(0.050, 0.006) - disc(0.026, 0.006));
    assert_close("ring", part(&holed, "ring").mass, ring, 1e-12);
    assert_close(
        "ring with vents",
        part(&holed, "ring").mass + part(&holed, "vents").mass,
        RHO_RING * (disc(0.050, 0.006) - disc(0.026, 0.006) - 3.0 * disc(0.006, 0.006)),
        1e-12,
    );
}

/// Three vents evenly spaced leave the ring's mass on the axis; one vent
/// moves it away from the hole.
#[test]
fn a_single_off_axis_cut_shifts_the_cg_away_from_the_hole() {
    let even = mass(&rocket(
        "",
        r#"
[c.vents]
type = "bulkhead"
attach = { to = "ring.fore", at = "fore", radial = "19 mm" }
instances = { count = 3, pattern = "radial" }
cut = true
length = "6 mm"
od = "6 mm"
"#,
    ));
    let b = even.dry_body();
    assert!(b.cg[1].abs() < 1e-12 && b.cg[2].abs() < 1e-12, "{:?}", b.cg);

    let one = mass(&rocket(
        "",
        r#"
[c.vent]
type = "bulkhead"
attach = { to = "ring.fore", at = "fore", radial = "19 mm" }
cut = true
length = "6 mm"
od = "6 mm"
"#,
    ));
    let whole = mass(&rocket("", ""));
    let b = one.dry_body();
    let m_hole = RHO_RING * disc(0.006, 0.006);
    let lateral = (b.cg[1].powi(2) + b.cg[2].powi(2)).sqrt();
    // Removing m at radius r from a body of mass M on the axis.
    let want = m_hole * 0.019 / (whole.dry().mass - m_hole);
    assert_close("lateral cg", lateral, want, 1e-9);
}

/// Side effect: the cut is in the ring's subtree, so a subtree override on
/// the ring gives the mass of the ring as built, holes included.
#[test]
fn a_subtree_override_on_the_ring_covers_its_cuts() {
    let over = r#"override = { mass = "5 g", subtree = true }"#;
    let whole = mass(&rocket("", ""));
    let holed = mass(&rocket(over, CUTS));

    let ring = part(&holed, "ring");
    let vents = part(&holed, "vents");
    assert!(ring.overridden && vents.overridden);
    assert_close("ring subtree", ring.mass + vents.mass, 0.005, 1e-12);

    // The cuts in the plate and the block are outside that subtree.
    let port = RHO_PLATE * disc(0.008, 0.004);
    let wire = RHO_BLOCK * disc(0.002, 0.005);
    assert!(!part(&holed, "port").overridden);
    assert_close(
        "dry mass",
        holed.dry().mass,
        whole.dry().mass - part(&whole, "ring").mass + 0.005 - port - wire,
        1e-12,
    );
}
