//! Flat outlines for cutting (R5.3, R5.4): the 2D region a laser or router
//! follows, for the parts that are cut from sheet.
//!
//! - A ring, bulkhead or engine block is its outer circle, its bore, and one
//!   contour per cut-child instance that passes through it. Circles the model
//!   defines as circles stay [`Contour2::Circle`], so a writer emits a
//!   `CIRCLE` entity or an arc command and never a polygon.
//! - A fin is one closed outline of planform plus tab. Its cross-section is
//!   not represented; a shaped section is reported as approximated.
//!
//! Millimetres, origin at the lower-left corner of the part's bounding box,
//! y up; a fin has its chord along +X and its span along +Y, tab at the
//! bottom.
//!
//! [`Contour2::Circle`]: crate::tree::Contour2::Circle

use rw_model::{ComponentType, EvalComponent};

use crate::error::SolidError;
use crate::produce::ProduceCtx;
use crate::tree::Region2;

/// The kinds that are flat parts (R5.3). DXF or SVG of any other kind is an
/// error that names these.
pub const FLAT_KINDS: &[ComponentType] = &[
    ComponentType::TrapezoidalFinSet,
    ComponentType::EllipticalFinSet,
    ComponentType::FreeformFinSet,
    ComponentType::CenteringRing,
    ComponentType::Bulkhead,
    ComponentType::EngineBlock,
];

/// True when components of this kind have a flat outline.
/// cite: n/a flat kind table, no physics
#[must_use]
pub fn is_flat(kind: ComponentType) -> bool {
    FLAT_KINDS.contains(&kind)
}

/// The flat outline of one instance of `component`. A kind that is not flat
/// is a [`WrongFormat`] error naming the supported kinds.
///
/// [`WrongFormat`]: crate::error::SolidErrorKind::WrongFormat
/// cite: n/a outline of rw-geom's typed contours (they cite their definitions there)
pub fn outline(ctx: &ProduceCtx<'_>, component: &EvalComponent) -> Result<Region2, SolidError> {
    let _ = (ctx, component);
    Err(SolidError::not_implemented("outline::outline"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_flat_kinds_match_the_spec() {
        let names: Vec<&str> = FLAT_KINDS.iter().map(|k| k.name()).collect();
        assert_eq!(
            names,
            [
                "trapezoidal_fin_set",
                "elliptical_fin_set",
                "freeform_fin_set",
                "centering_ring",
                "bulkhead",
                "engine_block",
            ]
        );
        assert!(is_flat(ComponentType::Bulkhead));
        assert!(!is_flat(ComponentType::BodyTube));
        assert!(!is_flat(ComponentType::TubeFinSet));
        // Every flat kind is exportable.
        assert!(FLAT_KINDS.iter().all(|k| crate::produce::exportable(*k)));
    }
}
