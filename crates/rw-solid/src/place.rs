//! Placement: where an exported solid sits in its file (R2.5).
//!
//! - `design`: the body frame, untouched (+X aft from the nose tip, +Z up),
//!   so separately exported parts reassemble in CAD.
//! - `print`: each solid rests on `z = 0` with its bounding box centred on
//!   the X and Y origin. Which side is down is a rule per kind ([`Rest`]).
//!   Standing a part up is a quarter turn about the body frame's Y axis, in
//!   whichever sense puts the stated end down, and nothing else: no roll
//!   about the part's own axis is added.

use serde::{Deserialize, Serialize};

use rw_model::EvalShape;

use crate::error::{SolidError, SolidErrorKind};
use crate::plan::BED_GAP_MM;
use crate::tree::{Bbox, IDENTITY, Mat34, Node, bounds, compose, quarter_turns_y, translation};

/// The frame a file's solids are written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// Ready for the printer bed.
    #[default]
    Print,
    /// The body frame.
    Design,
}

/// Which side of a part rests on the bed in `print` placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rest {
    /// Standing on its axis with the aft end down: tubes, rings, bulkheads,
    /// a nose cone (its shoulder end is its aft end), a merged solid.
    AftDown,
    /// Standing on its axis with the fore end down: a transition whose fore
    /// end is the larger one.
    ForeDown,
    /// As the producer built it, with no turn: a single fin lying flat (chord
    /// along X, span along Y), a rail button standing on its base.
    AsBuilt,
}

/// The side a component of this shape rests on in `print` placement: R2.5's
/// table, complete for every exportable kind. A kind that cannot be exported
/// is an error.
/// cite: n/a print orientation table, no physics
pub fn rest_for(shape: &EvalShape) -> Result<Rest, SolidError> {
    match shape {
        // Revolved parts stand on their axis with the aft end down. A nose
        // cone's base, its shoulder end, is its aft end.
        EvalShape::NoseCone { .. }
        | EvalShape::BodyTube { .. }
        | EvalShape::InnerTube { .. }
        | EvalShape::Coupler { .. }
        | EvalShape::CenteringRing { .. }
        | EvalShape::Bulkhead { .. }
        | EvalShape::EngineBlock { .. }
        | EvalShape::LaunchLug { .. }
        | EvalShape::TubeFinSet { .. }
        | EvalShape::Tank { .. } => Ok(Rest::AftDown),
        // A transition stands on its larger end; equal ends leave the aft
        // end down like a tube.
        EvalShape::Transition {
            fore_od, aft_od, ..
        } => Ok(if fore_od > aft_od {
            Rest::ForeDown
        } else {
            Rest::AftDown
        }),
        // A single fin lies flat; a rail button stands on its base. Their
        // producers build them that way.
        EvalShape::TrapezoidalFinSet { .. }
        | EvalShape::EllipticalFinSet { .. }
        | EvalShape::FreeformFinSet { .. }
        | EvalShape::RailButton { .. } => Ok(Rest::AsBuilt),
        EvalShape::Parachute { .. }
        | EvalShape::Streamer { .. }
        | EvalShape::ShockCord { .. }
        | EvalShape::MassComponent { .. } => Err(SolidError::new(
            SolidErrorKind::NotExportable,
            format!("a {} has no solid to export", shape.component_type().name()),
        )),
    }
}

/// The turn that puts `rest` down: a quarter turn about +Y one way or the
/// other, or the identity for [`Rest::AsBuilt`]. The turns are exact (entries
/// of 0 and 1), so a stood part keeps its dimensions to the last bit.
/// cite: n/a print orientation, no physics
pub fn stand(rest: Rest) -> Result<Mat34, SolidError> {
    Ok(match rest {
        // +X (aft) goes to -Z.
        Rest::AftDown => quarter_turns_y(1),
        // +X (aft) goes to +Z, so the fore end is down.
        Rest::ForeDown => quarter_turns_y(-1),
        Rest::AsBuilt => IDENTITY,
    })
}

/// The whole `print` placement of a solid whose bounds, after [`stand`], are
/// `stood`: the turn, then the shift that rests the box on `z = 0` and
/// centres it on the X and Y origin.
/// cite: n/a print placement, no physics
pub fn print_place(rest: Rest, stood: &Bbox) -> Result<Mat34, SolidError> {
    let finite = stood.min.iter().chain(&stood.max).all(|v| v.is_finite());
    if !finite || (0..3).any(|k| stood.min[k] > stood.max[k]) {
        return Err(SolidError::new(
            SolidErrorKind::InvalidTree,
            "the solid has no bounds to place on the bed",
        ));
    }
    let shift = [
        -0.5 * (stood.min[0] + stood.max[0]),
        -0.5 * (stood.min[1] + stood.max[1]),
        -stood.min[2],
    ];
    let mut m = compose(&translation(shift), &stand(rest)?);
    // Adding zero turns a negative zero positive, so the matrix reads the
    // same wherever it is printed.
    for v in m.iter_mut().flatten() {
        *v += 0.0;
    }
    Ok(m)
}

/// The `print` placement of the solid `tree` builds, resting on `rest`:
/// [`print_place`] of the tree's own bounds ([`crate::tree::bounds`]) once
/// stood. Nothing is evaluated.
/// cite: n/a print placement, no physics
pub fn print_place_tree(rest: Rest, tree: &Node) -> Result<Mat34, SolidError> {
    let stood = bounds(tree, &stand(rest)?).ok_or_else(|| {
        SolidError::new(
            SolidErrorKind::InvalidTree,
            "the solid has no bounds to place on the bed",
        )
        .in_node(tree)
    })?;
    print_place(rest, &stood)
}

/// The box a solid really fills, for placing it (findings C6): per face,
/// the planned box's (`planned`, [`crate::tree::bounds`] of the placed
/// tree, which takes a difference's box from its base and so cannot see a
/// cut), unless the evaluated mesh's face (`evaluated`) lies inside it by
/// more than `tolerance_mm`. The mesh samples every curve inscribed and
/// within the tolerance (R3.2), so a face it pulls in by more than that was
/// cut away, and only such a face is taken from the mesh: a part a cut
/// leaves whole keeps its planned box to the last bit, and with it its
/// placement and bytes.
///
/// The face the part stands on is the exception: when the mesh's
/// lowest face is planar (`flat_floor`, [`flat_floor`]) it is exact, not
/// sampled, so a cut that took the planned bottom face away by any depth
/// over the tree's rounding (1e-6 mm), however much less than the
/// tolerance, gives the bottom of the real box. A curved bottom keeps the
/// rule above, so the exact solid (STEP) never dips below the bed.
/// cite: n/a bounding box selection, no physics
#[must_use]
pub fn real_bounds(planned: &Bbox, evaluated: &Bbox, tolerance_mm: f64, flat_floor: bool) -> Bbox {
    let mut real = *planned;
    for a in 0..3 {
        if evaluated.min[a] > planned.min[a] + reach(a == 2 && flat_floor, tolerance_mm) {
            real.min[a] = evaluated.min[a];
        }
        if evaluated.max[a] < planned.max[a] - reach(false, tolerance_mm) {
            real.max[a] = evaluated.max[a];
        }
    }
    real
}

/// How far a mesh face may lie inside the planned box and still be taken
/// as the planned face: the tolerance, or for an exact (planar) face only
/// the rounding of the tree. The planned box is exact to that rounding
/// (1e-6 mm).
fn reach(exact: bool, tolerance_mm: f64) -> f64 {
    if exact {
        ROUNDING_MM
    } else {
        tolerance_mm + ROUNDING_MM
    }
}

/// The rounding of every length in a solid tree, millimetres.
const ROUNDING_MM: f64 = 1.0e-6;

/// True when the mesh's lowest face is planar: some triangle has all three
/// corners within the tree's rounding of `z_min`, the lowest `z` of the
/// mesh. A curved bottom (a dome, a cone's tip, the side of a revolve) is
/// met by a vertex or an edge at most, never by a whole triangle, except
/// where it has a flat facet; parts stand on their axis or lie flat
/// (R2.5), so a facet of a revolve never faces the bed.
/// cite: n/a mesh face test, no physics
#[must_use]
pub fn flat_floor(positions: &[[f64; 3]], triangles: &[[u32; 3]], z_min: f64) -> bool {
    let on = |i: u32| {
        positions
            .get(i as usize)
            .is_some_and(|p| (p[2] - z_min).abs() <= ROUNDING_MM)
    };
    triangles.iter().any(|t| t.iter().all(|&i| on(i)))
}

/// The shift that puts `real` ([`real_bounds`]) where `print` placement
/// puts a box: resting on `z = 0`, centred on the X and Y origin, for a
/// solid that [`print_place`] already placed by its `planned` box. Zero on
/// every axis whose faces are the planned ones, so an uncut part does not
/// move at all.
/// cite: n/a print placement, no physics
#[must_use]
pub fn rest_shift(planned: &Bbox, real: &Bbox) -> [f64; 3] {
    let moved = |a: usize| real.min[a] != planned.min[a] || real.max[a] != planned.max[a];
    let mut shift = [0.0; 3];
    for (a, s) in shift.iter_mut().enumerate().take(2) {
        if moved(a) {
            *s = -0.5 * (real.min[a] + real.max[a]) + 0.0;
        }
    }
    if real.min[2] != planned.min[2] {
        shift[2] = -real.min[2] + 0.0;
    }
    shift
}

/// Where each of several solids sits on the bed of one 3MF file: offsets
/// along +X, in order, that leave [`crate::plan::BED_GAP_MM`] between
/// neighbouring boxes. `boxes` holds each placed solid's bounds. The first
/// solid stays where it is.
/// cite: n/a bed layout, no physics
pub fn bed_offsets(boxes: &[Bbox]) -> Result<Vec<[f64; 3]>, SolidError> {
    let mut out = Vec::with_capacity(boxes.len());
    // The +X face of the solid placed last.
    let mut edge: Option<f64> = None;
    for b in boxes {
        if !(b.min[0].is_finite() && b.max[0].is_finite() && b.min[0] <= b.max[0]) {
            return Err(SolidError::new(
                SolidErrorKind::InvalidTree,
                "a solid has no bounds to lay out on the bed",
            ));
        }
        let dx = match edge {
            None => 0.0,
            Some(e) => e + BED_GAP_MM - b.min[0],
        };
        edge = Some(b.max[0] + dx);
        out.push([dx, 0.0, 0.0]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::produce::EXPORTABLE;
    use crate::tree::{Contour2, Op, Region2, Seg2, apply};
    use rw_model::ComponentType;
    use serde_json::{Value, json};

    /// A shape of every component kind, as evaluated JSON.
    fn shapes() -> Vec<EvalShape> {
        let fin = |kind: &str, extra: Value| {
            let mut v = json!({
                "type": kind, "count": 3, "thickness": 0.003, "cross_section": "square",
                "cant": 0.0, "fillet_radius": 0.0
            });
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            v
        };
        let tube = |kind: &str| json!({ "type": kind, "length": 0.1, "od": 0.05, "id": 0.04 });
        [
            json!({ "type": "nose_cone", "shape": "ogive", "shape_param": 1.0, "length": 0.18,
                    "od": 0.098, "thickness": 0.0025 }),
            tube("body_tube"),
            json!({ "type": "transition", "shape": "conical", "shape_param": 0.0, "length": 0.06,
                    "fore_od": 0.098, "aft_od": 0.06, "thickness": 0.0025 }),
            fin(
                "trapezoidal_fin_set",
                json!({ "root_chord": 0.1, "tip_chord": 0.04,
                    "span": 0.08, "sweep": 0.05 }),
            ),
            fin(
                "elliptical_fin_set",
                json!({ "root_chord": 0.1, "span": 0.08 }),
            ),
            fin(
                "freeform_fin_set",
                json!({ "points": [[0.0, 0.0], [0.05, 0.08], [0.1, 0.0]] }),
            ),
            json!({ "type": "tube_fin_set", "count": 3, "length": 0.1, "od": 0.05, "id": 0.04 }),
            json!({ "type": "inner_tube", "length": 0.1, "od": 0.038, "id": 0.036,
                    "motor_mount": true, "overhang": 0.0 }),
            tube("coupler"),
            tube("centering_ring"),
            json!({ "type": "bulkhead", "length": 0.006, "od": 0.094 }),
            tube("engine_block"),
            tube("launch_lug"),
            json!({ "type": "rail_button", "od": 0.011, "id": 0.006, "height": 0.01 }),
            json!({ "type": "parachute", "diameter": 0.3, "cd": 0.8, "spill_hole": 0.0,
                    "packed_length": 0.03, "packed_diameter": 0.04 }),
            json!({ "type": "streamer", "length": 1.0, "width": 0.05, "cd": 0.3,
                    "packed_length": 0.03, "packed_diameter": 0.04 }),
            json!({ "type": "shock_cord", "cord_length": 2.0, "packed_length": 0.03,
                    "packed_diameter": 0.04 }),
            json!({ "type": "mass_component", "mass": 0.1, "length": 0.03, "od": 0.04 }),
            json!({ "type": "tank", "length": 0.3, "od": 0.09, "wall": 0.002, "end_cap": "flat",
                    "volume": 0.001, "propellant_mass": 0.5 }),
        ]
        .into_iter()
        .map(|v| serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}")))
        .collect()
    }

    #[test]
    fn place_rest_table_covers_every_kind() {
        use ComponentType as T;
        let shapes = shapes();
        let kinds: Vec<T> = shapes.iter().map(EvalShape::component_type).collect();
        for kind in T::ALL {
            assert!(kinds.contains(kind), "no test shape for {}", kind.name());
        }
        for shape in &shapes {
            let kind = shape.component_type();
            let rest = rest_for(shape);
            if !EXPORTABLE.contains(&kind) {
                let e = rest.unwrap_err();
                assert_eq!(e.kind, SolidErrorKind::NotExportable, "{}", kind.name());
                assert!(e.message.contains(kind.name()), "{e}");
                continue;
            }
            let want = match kind {
                // The kit's boattail: 98 mm fore, 60 mm aft, so fore down.
                T::Transition => Rest::ForeDown,
                T::TrapezoidalFinSet | T::EllipticalFinSet | T::FreeformFinSet | T::RailButton => {
                    Rest::AsBuilt
                }
                _ => Rest::AftDown,
            };
            assert_eq!(rest, Ok(want), "{}", kind.name());
        }
    }

    #[test]
    fn place_transition_stands_on_its_larger_end() {
        let transition = |fore: f64, aft: f64| -> EvalShape {
            serde_json::from_value(json!({
                "type": "transition", "shape": "conical", "shape_param": 0.0, "length": 0.06,
                "fore_od": fore, "aft_od": aft, "thickness": 0.0
            }))
            .unwrap()
        };
        assert_eq!(rest_for(&transition(0.098, 0.06)), Ok(Rest::ForeDown));
        assert_eq!(rest_for(&transition(0.06, 0.098)), Ok(Rest::AftDown));
        assert_eq!(rest_for(&transition(0.06, 0.06)), Ok(Rest::AftDown));
    }

    #[test]
    fn place_stand_is_one_exact_quarter_turn_about_y() {
        let aft = [1.0, 0.0, 0.0];
        // Aft end down: +X goes to -Z.
        assert_eq!(apply(&stand(Rest::AftDown).unwrap(), aft), [0.0, 0.0, -1.0]);
        assert_eq!(apply(&stand(Rest::ForeDown).unwrap(), aft), [0.0, 0.0, 1.0]);
        assert_eq!(stand(Rest::AsBuilt).unwrap(), IDENTITY);
        for rest in [Rest::AftDown, Rest::ForeDown, Rest::AsBuilt] {
            let m = stand(rest).unwrap();
            // Y stays where it is: no roll about the part's own axis.
            assert_eq!(apply(&m, [0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]);
            assert!(m.iter().flatten().all(|v| [0.0, 1.0, -1.0].contains(v)));
        }
    }

    fn ring(x0: f64, x1: f64, ri: f64, ro: f64) -> Node {
        Node::new(
            "ring",
            Some("ring"),
            Op::Revolve {
                profile: Contour2::Path {
                    start: [x0, ri],
                    segs: vec![
                        Seg2::Line { to: [x1, ri] },
                        Seg2::Line { to: [x1, ro] },
                        Seg2::Line { to: [x0, ro] },
                        Seg2::Line { to: [x0, ri] },
                    ],
                },
            },
        )
    }

    #[test]
    fn place_print_rests_on_the_bed_and_centres() {
        // A ring at station 314 to 320 mm, as the kit's forward ring.
        let tree = ring(314.0, 320.0, 19.0, 47.0);
        let m = print_place_tree(Rest::AftDown, &tree).unwrap();
        // The aft face is on the bed and the fore face 6 mm up.
        assert_eq!(apply(&m, [320.0, 47.0, 0.0]), [0.0, 47.0, 0.0]);
        assert_eq!(apply(&m, [314.0, 0.0, -47.0]), [-47.0, 0.0, 6.0]);
        let placed = bounds(&tree, &m).unwrap();
        assert_eq!(placed.min, [-47.0, -47.0, 0.0]);
        assert_eq!(placed.max, [47.0, 47.0, 6.0]);
        // Fore end down turns it the other way.
        let m = print_place_tree(Rest::ForeDown, &tree).unwrap();
        assert_eq!(apply(&m, [314.0, 47.0, 0.0]), [0.0, 47.0, 0.0]);
        assert_eq!(apply(&m, [320.0, 0.0, 0.0])[2], 6.0);
        // No negative zero is left in the matrix.
        assert!(
            m.iter()
                .flatten()
                .all(|v| *v != 0.0 || v.is_sign_positive())
        );

        // A flat plate from z = -1.5 to 1.5 is lifted and centred, not turned.
        let stood = Bbox {
            min: [0.0, -4.0, -1.5],
            max: [100.0, 80.0, 1.5],
        };
        let m = print_place(Rest::AsBuilt, &stood).unwrap();
        assert_eq!(m, translation([-50.0, -38.0, 1.5]));
    }

    #[test]
    fn place_print_refuses_a_solid_without_bounds() {
        let nan = Bbox {
            min: [0.0, 0.0, f64::NAN],
            max: [1.0, 1.0, 1.0],
        };
        let e = print_place(Rest::AftDown, &nan).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree);
        let empty = Node::new("nothing", Some("ring"), Op::Union(vec![]));
        let e = print_place_tree(Rest::AftDown, &empty).unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::InvalidTree);
        assert_eq!(e.node.as_deref(), Some("nothing"));
        assert_eq!(e.component.as_deref(), Some("ring"));
        let plate = Node::new(
            "plate",
            None,
            Op::Extrude {
                region: Region2 {
                    outer: Contour2::Circle {
                        center: [0.0, 0.0],
                        r: f64::INFINITY,
                    },
                    holes: vec![],
                },
                height: 1.0,
            },
        );
        assert!(print_place_tree(Rest::AsBuilt, &plate).is_err());
    }

    #[test]
    fn place_bed_offsets_leave_ten_millimetres_between_boxes() {
        let b = |x0: f64, x1: f64| Bbox {
            min: [x0, -5.0, 0.0],
            max: [x1, 5.0, 10.0],
        };
        // Three centred solids 98, 100 and 38 mm wide.
        let boxes = [b(-49.0, 49.0), b(-50.0, 50.0), b(-19.0, 19.0)];
        let offsets = bed_offsets(&boxes).unwrap();
        assert_eq!(
            offsets,
            [[0.0, 0.0, 0.0], [109.0, 0.0, 0.0], [188.0, 0.0, 0.0]]
        );
        for w in 0..2 {
            let gap = boxes[w + 1].min[0] + offsets[w + 1][0] - (boxes[w].max[0] + offsets[w][0]);
            assert_eq!(gap, BED_GAP_MM);
        }
        assert_eq!(bed_offsets(&[]).unwrap(), Vec::<[f64; 3]>::new());
        assert_eq!(bed_offsets(&boxes[..1]).unwrap(), [[0.0; 3]]);
        assert!(bed_offsets(&[b(f64::NAN, 1.0)]).is_err());
    }

    #[test]
    fn place_real_bounds_take_only_faces_a_cut_moved() {
        // A Ø94 x 6 part stood on the bed, as planned.
        let planned = Bbox {
            min: [-47.0, -47.0, 0.0],
            max: [47.0, 47.0, 6.0],
        };
        // Its mesh at 0.01 mm: the polygon falls short of the circle by up
        // to the tolerance, which is no cut.
        let faceted = Bbox {
            min: [-46.995, -47.0, 0.0],
            max: [46.99, 46.995, 6.0],
        };
        let real = real_bounds(&planned, &faceted, 0.01, true);
        assert_eq!(real, planned);
        assert_eq!(rest_shift(&planned, &real), [0.0; 3]);
        // The aft 3 mm cut off (now off the bed) and one side notched.
        let cut = Bbox {
            min: [-46.995, -47.0, 3.0],
            max: [46.33, 46.995, 6.0],
        };
        let real = real_bounds(&planned, &cut, 0.01, true);
        assert_eq!(
            real,
            Bbox {
                min: [-47.0, -47.0, 3.0],
                max: [46.33, 47.0, 6.0],
            }
        );
        let shift = rest_shift(&planned, &real);
        assert_eq!(shift[1], 0.0, "Y kept its planned faces");
        assert_eq!(shift[2], -3.0);
        assert!((shift[0] - 0.335).abs() < 1.0e-12, "{shift:?}");
        // A mesh past the planned box is never taken.
        let wide = Bbox {
            min: [-48.0, -48.0, -1.0],
            max: [48.0, 48.0, 7.0],
        };
        assert_eq!(real_bounds(&planned, &wide, 0.01, true), planned);
        // A bottom face 0.5 mm up at a 1 mm tolerance is taken when it is
        // planar and only then; a top face is never taken inside the tolerance.
        let shallow = Bbox {
            min: [-47.0, -47.0, 0.5],
            max: [47.0, 47.0, 5.5],
        };
        assert_eq!(real_bounds(&planned, &shallow, 1.0, true).min[2], 0.5);
        assert_eq!(real_bounds(&planned, &shallow, 1.0, false), planned);
        assert_eq!(real_bounds(&planned, &shallow, 1.0, true).max[2], 6.0);
    }

    #[test]
    fn place_flat_floor_needs_a_whole_triangle_on_the_lowest_plane() {
        let positions = [
            [0.0, 0.0, 0.5],
            [1.0, 0.0, 0.5],
            [0.0, 1.0, 0.5],
            [0.0, 0.0, 2.0],
        ];
        assert!(flat_floor(&positions, &[[0, 1, 2], [0, 1, 3]], 0.5));
        // A tip: the lowest point is one vertex.
        assert!(!flat_floor(&positions, &[[0, 1, 3], [1, 2, 3]], 0.5));
        // Within the rounding of the tree, and not past it.
        let noisy = [
            [0.0, 0.0, 0.5],
            [1.0, 0.0, 0.5 + 5.0e-7],
            [0.0, 1.0, 0.5 + 2.0e-6],
        ];
        assert!(!flat_floor(&noisy, &[[0, 1, 2]], 0.5));
        assert!(flat_floor(
            &noisy[..2]
                .iter()
                .chain(&[[0.0, 1.0, 0.5]])
                .copied()
                .collect::<Vec<_>>(),
            &[[0, 1, 2]],
            0.5
        ));
    }

    #[test]
    fn place_names_match_the_contract() {
        assert_eq!(
            serde_json::to_string(&Placement::Print).unwrap(),
            "\"print\""
        );
        assert_eq!(
            serde_json::to_string(&Placement::Design).unwrap(),
            "\"design\""
        );
        assert_eq!(Placement::default(), Placement::Print);
        assert_eq!(
            serde_json::to_string(&Rest::AftDown).unwrap(),
            "\"aft_down\""
        );
    }
}
