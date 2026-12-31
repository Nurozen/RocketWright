//! The ten reference solids of the STEP bar (feature `step`): six kit parts,
//! three stress cases and the boattail, each a solid tree lowered by
//! `rw_solid::brep` and run by the shim. Each must be one valid, closed
//! solid with the reference volume, size and faces per surface type, write
//! the same STEP bytes twice, and read back as the same solid.
//!
//! `RW_STEP_CASES_OUT=<dir>` also writes `<dir>/<case>.step`, for an outside
//! STEP reader to judge. The solids and what each must measure are in
//! `support/solids.rs`.
#![cfg(feature = "step")]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[path = "support/solids.rs"]
mod solids;
mod support;

use std::f64::consts::PI;
use std::path::PathBuf;
use std::time::Instant;

use rw_occt_sys::{Check, Solid, StepHeader, VOLUME_EPS};
use rw_solid::brep::lower;
use rw_solid::tree::{Node, snap_mm};
use solids::*;
use support::rel;

/// The time stamp every case writes, so two runs give the same bytes.
const TIMESTAMP: &str = "2026-01-01T00:00:00";

/// Volume after a write and a read, against the volume before.
const ROUND_TRIP: f64 = 1e-9;

// ---------------------------------------------------------------- running

fn build(tree: &Node) -> Solid {
    let program = lower(tree, TOL).unwrap_or_else(|e| panic!("lowering: {e}"));
    let bytes = program.to_bytes().unwrap_or_else(|e| panic!("bytes: {e}"));
    Solid::build(&bytes).unwrap_or_else(|e| panic!("build: {e}"))
}

/// Print placement: resting on z = 0, bounding box centred on the XY
/// origin. The offset is snapped to the tree's 1e-6 mm grid.
fn placed(tree: Node) -> (Node, Solid) {
    let first = build(&tree);
    let b = first.measure(VOLUME_EPS).expect("bounding box");
    let off = [
        snap_mm(-(b.min[0] + b.max[0]) / 2.0),
        snap_mm(-(b.min[1] + b.max[1]) / 2.0),
        snap_mm(-b.min[2]),
    ];
    if off.iter().all(|v| *v == 0.0) {
        return (tree, first);
    }
    let tree = translate(tree, off);
    let solid = build(&tree);
    (tree, solid)
}

fn assert_one_closed_solid(what: &str, c: &Check, nonmanifold_edges: u32) {
    assert!(c.valid, "{what}: the kernel calls the shape invalid");
    assert_eq!(c.solids, 1, "{what}: solids");
    assert_eq!(c.shells, 1, "{what}: shells");
    assert_eq!(c.shells_per_solid, [1], "{what}: shells per solid");
    assert!(c.closed, "{what}: the shell has a free boundary");
    assert_eq!(c.free_edges, 0, "{what}: free edges");
    assert_eq!(
        c.nonmanifold_edges, nonmanifold_edges,
        "{what}: edges shared by more than two faces"
    );
    // R9.6's guard passes exactly when no edge is on more than two faces
    // (F14): the tangent-hole ring is refused.
    let sound = c.require_sound(1, &[1]);
    if nonmanifold_edges == 0 {
        sound.unwrap_or_else(|e| panic!("{what}: {e}"));
    } else {
        let e = sound.expect_err("a non-manifold solid is refused");
        assert!(
            e.message.contains("shared by more than two faces"),
            "{what}: {e}"
        );
    }
}

fn run(name: &str) {
    let case = CASES
        .iter()
        .find(|c| c.name == name)
        .expect("a case of that name");
    let started = Instant::now();
    let (_tree, solid) = placed((case.build)());
    let built_s = started.elapsed().as_secs_f64();

    let check = solid.check().expect("check");
    assert_one_closed_solid(name, &check, case.nonmanifold_edges);

    let got = check.surface_text();
    assert_eq!(got, case.faces, "{name}: faces per surface type");

    let m = solid.measure(VOLUME_EPS).expect("volume");
    assert!(
        rel(m.volume, case.volume) <= case.volume_rel,
        "{name}: volume {} against {} ({:e} relative, limit {:e})",
        m.volume,
        case.volume,
        rel(m.volume, case.volume),
        case.volume_rel
    );
    let size = m.size();
    for axis in 0..3 {
        let limit = if name == "fin-airfoil" && axis == 2 {
            SIZE_AIRFOIL_Z
        } else {
            SIZE
        };
        assert!(
            (size[axis] - case.size[axis]).abs() <= limit,
            "{name}: size {size:?} against {:?}",
            case.size
        );
    }
    assert!(m.min[2].abs() <= 1e-6, "{name}: rests on z = {}", m.min[2]);

    let header = StepHeader {
        name,
        product: name,
        timestamp: TIMESTAMP,
        preprocessor: "RocketWright",
        originating_system: "RocketWright",
        ..StepHeader::default()
    };
    let bytes = solid.write_step(&header).expect("STEP bytes");
    let again = solid.write_step(&header).expect("STEP bytes again");
    assert!(bytes == again, "{name}: two writes differ");
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.starts_with("ISO-10303-21;"), "{name}: not a STEP file");
    assert!(
        text.contains("AUTOMOTIVE_DESIGN"),
        "{name}: not written as AP214"
    );
    assert!(
        text.contains(&format!("PRODUCT('{name}','{name}'")),
        "{name}: the product does not carry the case's name"
    );
    assert!(text.contains(TIMESTAMP), "{name}: time stamp not written");

    // The file must read back as the same solid (R9.6).
    let back = Solid::read_step(&bytes).expect("the file reads back");
    let back_check = back.check().expect("check after reading");
    assert_one_closed_solid(
        &format!("{name} read back"),
        &back_check,
        case.nonmanifold_edges,
    );
    assert_eq!(
        back_check.surface_text(),
        got,
        "{name}: faces per surface type after reading"
    );
    let back_volume = back
        .measure(VOLUME_EPS)
        .expect("volume after reading")
        .volume;
    assert!(
        rel(back_volume, m.volume) <= ROUND_TRIP,
        "{name}: volume {back_volume} after reading, {} before ({:e} relative)",
        m.volume,
        rel(back_volume, m.volume)
    );

    if let Some(dir) = std::env::var_os("RW_STEP_CASES_OUT").filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("create RW_STEP_CASES_OUT");
        std::fs::write(dir.join(format!("{name}.step")), &bytes).expect("write the STEP file");
    }
    eprintln!(
        "case {name}: built in {built_s:.3} s, all checks in {:.3} s, volume {:.4} ({:.1e} relative, {:.1e} after reading back), faces {got}, {} bytes",
        started.elapsed().as_secs_f64(),
        m.volume,
        rel(m.volume, case.volume),
        rel(back_volume, m.volume),
        bytes.len()
    );
}

/// One test per case, so each passes or fails (and is filtered) by name.
macro_rules! cases {
    ($($test:ident => $name:literal),* $(,)?) => {
        $(
            #[test]
            fn $test() {
                run($name);
            }
        )*
    };
}

cases! {
    body_with_tab_slots_case => "body-with-tab-slots",
    fin_with_tab_case => "fin-with-tab",
    ring_with_vent_holes_case => "ring-with-vent-holes",
    fin_can_merged_case => "fin-can-merged",
    nose_case => "nose",
    fin_airfoil_case => "fin-airfoil",
    boattail_case => "boattail",
    ring_tangent_hole_case => "ring-tangent-hole",
    tube_flush_cut_case => "tube-flush-cut",
    button_on_tube_case => "button-on-tube",
}

/// The closed forms behind four of the reference volumes, so the constants
/// above are not taken on trust alone. The references are rounded to four
/// decimals, hence the tolerance.
#[test]
fn reference_volumes_follow_from_the_dimensions() {
    const ROUNDED: f64 = 1e-8;
    let reference = |name: &str| CASES.iter().find(|c| c.name == name).expect("case").volume;
    let fin = ((FIN_ROOT + FIN_TIP) / 2.0 * FIN_SPAN + TAB_LEN * TAB_H) * FIN_T;
    assert!(rel(fin, reference("fin-with-tab")) < ROUNDED);
    let ring = PI * (RING_RO.powi(2) - RING_RI.powi(2) - VENTS as f64 * VENT_R.powi(2)) * RING_T;
    assert!(rel(ring, reference("ring-with-vent-holes")) < ROUNDED);
    let frustum = |r1: f64, r2: f64, h: f64| PI * h / 3.0 * (r1 * r1 + r1 * r2 + r2 * r2);
    let boat = frustum(BOAT_FORE_R, BOAT_AFT_R, BOAT_LEN)
        - frustum(BOAT_FORE_R - BOAT_WALL, BOAT_AFT_R - BOAT_WALL, BOAT_LEN);
    assert!(rel(boat, reference("boattail")) < ROUNDED);
    let [a0, a1, a2, a3, a4] = NACA;
    let k = a0 * 2.0 / 3.0 + a1 / 2.0 + a2 / 3.0 + a3 / 4.0 + a4 / 5.0;
    let airfoil = 10.0 * AIRFOIL_T * k * (FIN_ROOT + FIN_TIP) / 2.0 * FIN_SPAN;
    assert!(rel(airfoil, reference("fin-airfoil")) < ROUNDED);
}

#[test]
fn links_the_pinned_kernel() {
    const { assert!(rw_occt_sys::LINKED) };
    let version = rw_occt_sys::kernel_version();
    assert!(
        version.starts_with("OpenCascade ")
            && version["OpenCascade ".len()..].split('.').count() >= 3,
        "version `{version}`"
    );
    eprintln!("{version}");
}
