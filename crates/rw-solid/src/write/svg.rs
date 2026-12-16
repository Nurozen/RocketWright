//! SVG outlines (R5.4): the same region as the DXF, y down, `width` and
//! `height` in `mm` with a `viewBox` in millimetres, so it opens at 1:1. A
//! part is one `<path>` whose subpaths are the outer contour and the holes,
//! with `fill="none"`, `fill-rule="evenodd"` and a hairline stroke. Circles
//! and arcs are arc commands, never polygons.
//!
//! Written from the W3C SVG 1.1 specification (second edition, 2011),
//! chapter 8 "Paths" (the `M`, `L`, `A` and `Z` commands and the elliptical
//! arc flags, section 8.3.8) and chapter 7 "Coordinate Systems" (`viewBox`
//! and lengths in `mm`, sections 7.7 and 7.10).
//!
//! The y axis of SVG points down, so a point `(x, y)` of the region is
//! drawn at `(x - min_x, max_y - y)`: the picture is the region seen from the
//! same side as the DXF, with the box's top-left corner at the origin. A turn
//! that is counter-clockwise in the region is clockwise on the page, which is
//! the arc command's sweep flag 0.

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::sample::{ARC_END_TOL_MM, segment_points};
use crate::outline::Outline;
use crate::tree::{Contour2, Point2, Seg2};
use crate::write::dxf::{LAYER_HOLES, LAYER_OUTLINE};
use crate::write::{EntityCount, TextFile};

/// Stroke width, millimetres: a hairline that most laser software reads as
/// "cut" rather than "engrave".
pub const STROKE_WIDTH_MM: f64 = 0.1;

/// Census kind of a subpath drawn as two half-circle arcs.
pub const KIND_CIRCLE: &str = "CIRCLE";
/// Census kind of any other closed subpath.
pub const KIND_PATH: &str = "PATH";

/// A length in millimetres as SVG and DXF number text: at most six decimals
/// (the 1e-6 mm grid of the tree), no trailing zeros, no exponent, and no
/// negative zero. The same value gives the same text on every target.
pub(crate) fn num(v: f64) -> String {
    let mut s = format!("{:.6}", v + 0.0);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" { "0".to_string() } else { s }
}

/// Checks the drawing before a writer uses it: finite tolerance, at least
/// one piece, valid closed contours.
pub(crate) fn check_outline(outline: &Outline, tol_mm: f64) -> Result<(), SolidError> {
    if !(tol_mm.is_finite() && tol_mm > 0.0) {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            format!("the chord tolerance must be a positive length, not {tol_mm} mm"),
        ));
    }
    if outline.pieces.is_empty() {
        return Err(SolidError::new(
            SolidErrorKind::InvalidTree,
            "the outline has no piece to draw",
        ));
    }
    let several = outline.pieces.len() > 1;
    for (n, region) in outline.pieces.iter().enumerate() {
        for (k, c) in std::iter::once(&region.outer)
            .chain(&region.holes)
            .enumerate()
        {
            c.validate(ARC_END_TOL_MM).map_err(|e| {
                let which = if k == 0 {
                    "the outer contour".to_string()
                } else {
                    format!("hole {k}")
                };
                let of = if several {
                    format!(" of piece {}", n + 1)
                } else {
                    String::new()
                };
                SolidError::new(
                    SolidErrorKind::InvalidTree,
                    format!("{which}{of} of the outline is not a closed outline: {e}"),
                )
            })?;
        }
    }
    Ok(())
}

/// Adds one to the census row of `layer` and `kind`, keeping rows sorted by
/// layer, then kind.
pub(crate) fn tally(census: &mut Vec<EntityCount>, layer: &str, kind: &str) {
    if let Some(row) = census
        .iter_mut()
        .find(|r| r.layer == layer && r.kind == kind)
    {
        row.count += 1;
        return;
    }
    census.push(EntityCount {
        layer: layer.to_string(),
        kind: kind.to_string(),
        count: 1,
    });
    census.sort_by(|a, b| (&a.layer, &a.kind).cmp(&(&b.layer, &b.kind)));
}

/// The drawing as an SVG document, with sampled curves at `tol_mm`, and the
/// count of subpaths per layer (`OUTLINE`, `HOLES`) and kind
/// ([`KIND_CIRCLE`], [`KIND_PATH`]).
///
/// One `<path>` holds every contour of every piece as a closed subpath,
/// each piece's outer contour before its holes, so `fill-rule="evenodd"`
/// makes the holes holes and a piece inside another's hole a piece. The
/// page is the box of the whole drawing. A [`Contour2::Circle`] is two
/// half-circle arc commands; a line is `L`; an arc is `A` with its own
/// radius; a sampled curve is lines through the points that keep it within
/// `tol_mm`. An invalid region or tolerance is an error; nothing is
/// written half way.
/// cite: n/a file format encoding (W3C SVG 1.1 paths, sec 8.3), no physics
pub fn svg(outline: &Outline, tol_mm: f64) -> Result<TextFile, SolidError> {
    check_outline(outline, tol_mm)?;
    let (lo, hi) = outline.bbox();
    let page = |p: Point2| format!("{},{}", num(p[0] - lo[0]), num(hi[1] - p[1]));
    let mut census = Vec::new();
    let mut subpaths = Vec::new();
    for (is_outer, c) in outline.contours() {
        let layer = if is_outer { LAYER_OUTLINE } else { LAYER_HOLES };
        let mut d = String::new();
        match c {
            Contour2::Circle { center, r } => {
                let left = page([center[0] - r, center[1]]);
                let right = page([center[0] + r, center[1]]);
                let rr = num(*r);
                d.push_str(&format!(
                    "M {left} A {rr},{rr} 0 1 0 {right} A {rr},{rr} 0 1 0 {left} Z"
                ));
                tally(&mut census, layer, KIND_CIRCLE);
            }
            Contour2::Path { start, segs } => {
                d.push_str(&format!("M {}", page(*start)));
                let mut at = *start;
                let last = segs.len() - 1;
                for (n, s) in segs.iter().enumerate() {
                    match s {
                        Seg2::Line { to } => {
                            // The closing line is the `Z`.
                            if n != last {
                                d.push_str(&format!(" L {}", page(*to)));
                            }
                        }
                        Seg2::Arc {
                            to,
                            center,
                            radius,
                            ccw,
                        } => {
                            let a = [at[0] - center[0], at[1] - center[1]];
                            let b = [to[0] - center[0], to[1] - center[1]];
                            let cross = a[0] * b[1] - a[1] * b[0];
                            let large = if *ccw { cross < 0.0 } else { cross > 0.0 };
                            let rr = num(*radius);
                            d.push_str(&format!(
                                " A {rr},{rr} 0 {} {} {}",
                                u8::from(large),
                                u8::from(!*ccw),
                                page(*to)
                            ));
                        }
                        Seg2::Sampled { .. } => {
                            let points = segment_points(at, s, tol_mm)?;
                            let keep = if n == last {
                                &points[..points.len() - 1]
                            } else {
                                &points[..]
                            };
                            for p in keep {
                                d.push_str(&format!(" L {}", page(*p)));
                            }
                        }
                    }
                    at = s.end().unwrap_or(at);
                }
                d.push_str(" Z");
                tally(&mut census, layer, KIND_PATH);
            }
        }
        subpaths.push(d);
    }
    let (w, h) = (num(hi[0] - lo[0]), num(hi[1] - lo[1]));
    let text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\n \
         <path d=\"{}\" fill=\"none\" fill-rule=\"evenodd\" stroke=\"#000\" stroke-width=\"{}\"/>\n\
         </svg>\n",
        subpaths.join(" "),
        num(STROKE_WIDTH_MM)
    );
    Ok(TextFile {
        text,
        entities: census,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Region2;

    #[test]
    fn svg_numbers_are_short_and_stable() {
        assert_eq!(num(94.0), "94");
        assert_eq!(num(9.421_156_4), "9.421156");
        assert_eq!(num(-0.0), "0");
        assert_eq!(num(-1.0e-9), "0");
        assert_eq!(num(0.5), "0.5");
        assert_eq!(num(-2.25), "-2.25");
    }

    #[test]
    fn svg_arc_flags_follow_the_flipped_y_axis() {
        // A half-disc: the base line, then a counter-clockwise half turn of
        // radius 1 back to the start, and a quarter arc to test `large`.
        let region = Region2 {
            outer: Contour2::Path {
                start: [0.0, 0.0],
                segs: vec![
                    Seg2::Line { to: [2.0, 0.0] },
                    Seg2::Arc {
                        to: [1.0, 1.0],
                        center: [1.0, 0.0],
                        radius: 1.0,
                        ccw: true,
                    },
                    Seg2::Arc {
                        to: [0.0, 0.0],
                        center: [1.0, 0.0],
                        radius: 1.0,
                        ccw: true,
                    },
                ],
            },
            holes: vec![],
        };
        let f = svg(&Outline::one(region), 0.01).unwrap();
        assert!(
            f.text
                .contains("d=\"M 0,1 L 2,1 A 1,1 0 0 0 1,0 A 1,1 0 0 0 0,1 Z\""),
            "{}",
            f.text
        );
        assert!(
            f.text
                .contains("width=\"2mm\" height=\"1mm\" viewBox=\"0 0 2 1\"")
        );
    }

    #[test]
    fn svg_refuses_a_bad_tolerance() {
        let region = Region2 {
            outer: Contour2::Circle {
                center: [1.0, 1.0],
                r: 1.0,
            },
            holes: vec![],
        };
        let e = svg(&Outline::one(region), 0.0).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidRequest);
    }
}
