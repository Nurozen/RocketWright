//! Shaped fins on the printable kit: `fins_airfoil` given another shape,
//! produced, and the model's own volume of one fin.
//!
//! Mount it beside `support/fixtures.rs`, as `mod fixtures` and `mod fin`.
#![allow(dead_code)]

use rw_geom::ComponentGeometry;
use rw_geom::fins::polygon_area_signed;
use rw_geom::section::section_plate_volume;
use rw_model::{EvalFinCommon, EvalFinTab, EvalShape, EvaluatedModel, FinCrossSection};
use rw_solid::Topology;
use rw_solid::place::Rest;
use rw_solid::produce::{Part, produce};

use crate::fixtures::{component, ctx, geometry, kit};

/// The kit's fin set whose shape the tests replace.
pub const FIN: &str = "fins_airfoil";

pub const SECTIONS: [FinCrossSection; 4] = [
    FinCrossSection::Square,
    FinCrossSection::Rounded,
    FinCrossSection::Airfoil,
    FinCrossSection::Wedge,
];

/// The kit's tab: 4 mm high, 60 mm long, 20 mm aft of the root leading edge.
pub const KIT_TAB: [f64; 3] = [0.004, 0.06, 0.02];

/// Fin data, SI: three fins, no cant, no fillet; `tab` is `[height, length,
/// offset]` in metres.
pub fn common(section: FinCrossSection, thickness: f64, tab: Option<[f64; 3]>) -> EvalFinCommon {
    EvalFinCommon {
        count: 3,
        thickness,
        cross_section: section,
        cant: 0.0,
        fillet_radius: 0.0,
        tab: tab.map(|[height, length, offset]| EvalFinTab {
            height,
            length,
            offset,
        }),
    }
}

/// A planform given the fields every fin set has.
pub type Planform = fn(EvalFinCommon) -> EvalShape;

/// The kit's trapezoid: 100 mm root, 40 mm tip, 80 mm span, 50 mm sweep.
pub fn trapezoid(fins: EvalFinCommon) -> EvalShape {
    EvalShape::TrapezoidalFinSet {
        fins,
        root_chord: 0.1,
        tip_chord: 0.04,
        span: 0.08,
        sweep: 0.05,
    }
}

pub fn elliptical(fins: EvalFinCommon) -> EvalShape {
    EvalShape::EllipticalFinSet {
        fins,
        root_chord: 0.1,
        span: 0.08,
    }
}

/// A swept freeform outline with its two tip corners at different heights
/// and a kink in the trailing edge.
pub fn freeform(fins: EvalFinCommon) -> EvalShape {
    EvalShape::FreeformFinSet {
        fins,
        points: vec![
            [0.0, 0.0],
            [0.03, 0.06],
            [0.07, 0.08],
            [0.09, 0.03],
            [0.1, 0.0],
        ],
    }
}

/// 200 x 100 mm with a 100 x 50 mm notch cut into the tip.
pub fn notched(fins: EvalFinCommon) -> EvalShape {
    EvalShape::FreeformFinSet {
        fins,
        points: vec![
            [0.0, 0.0],
            [0.0, 0.1],
            [0.05, 0.1],
            [0.05, 0.05],
            [0.15, 0.05],
            [0.15, 0.1],
            [0.2, 0.1],
            [0.2, 0.0],
        ],
    }
}

/// 100 mm of chord up to 40 mm of span, then 70 mm of chord set 80 mm aft.
pub fn stepped(fins: EvalFinCommon) -> EvalShape {
    EvalShape::FreeformFinSet {
        fins,
        points: vec![
            [0.0, 0.0],
            [0.0, 0.04],
            [0.08, 0.04],
            [0.08, 0.08],
            [0.15, 0.08],
            [0.15, 0.04],
            [0.1, 0.04],
            [0.1, 0.0],
        ],
    }
}

/// The kit with `fins_airfoil` given this shape.
pub fn kit_with_fin_shape(shape: EvalShape) -> EvaluatedModel {
    let mut model = kit();
    model
        .components
        .iter_mut()
        .find(|c| c.id == FIN)
        .expect(FIN)
        .shape = shape;
    model
}

/// `fins_airfoil` as its producer builds it: one flat body, three
/// instances, as built.
pub fn produced(model: &EvaluatedModel) -> Part {
    let part = produce(&ctx(model), component(model, FIN)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(part.id, FIN);
    assert_eq!(part.bodies.len(), 1);
    assert_eq!(part.bodies[0].id, FIN);
    assert_eq!(part.bodies[0].source.as_deref(), Some(FIN));
    assert_eq!(part.expect, [Topology::SIMPLE]);
    assert_eq!(part.rest, Rest::AsBuilt);
    assert_eq!(part.instances.len(), 3);
    part
}

/// One fin's volume as the model has it, mm^3: the section's plate volume
/// over the model's planform, plus the tab's slab, which
/// `section_plate_volume` leaves out.
pub fn fin_volume(model: &EvaluatedModel) -> f64 {
    one_fin_m3(&geometry(model, FIN)) * 1.0e9
}

/// [`fin_volume`], checked against `ComponentGeometry.volume`, so it is the
/// number mass uses.
pub fn model_volume(model: &EvaluatedModel) -> f64 {
    let g = geometry(model, FIN);
    let one = one_fin_m3(&g);
    let per_fin = g.volume / f64::from(g.fins.as_ref().expect("a fin set").count);
    assert!(
        (one - per_fin).abs() <= 1e-9 * per_fin,
        "the reference {one} is not the model's {per_fin}"
    );
    one * 1.0e9
}

fn one_fin_m3(g: &ComponentGeometry) -> f64 {
    let f = g.fins.as_ref().expect("a fin set");
    let area = polygon_area_signed(&f.planform).abs();
    let plate = section_plate_volume(f.cross_section, &f.planform, area, f.span, f.thickness);
    let tab = f.tab.as_deref().map_or(0.0, polygon_area_signed).abs() * f.thickness;
    plate + tab
}
