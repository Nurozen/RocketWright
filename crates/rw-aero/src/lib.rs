//! Aerodynamics (IF5): Barrowman normal force and CP extended over Mach
//! (Niskanen 2009), drag buildup, damping (R4.3). M1.5 freezes the
//! `AeroModel::eval` signature and its I/O types.
//!
//! Modules: [`barrowman`] (bodies, combination), [`fins`] (fin sets,
//! interference), [`body_load`] (CP of the fin lift carried onto the body,
//! NACA TR 1307 chart 16), [`carryover`] (supersonic K_B(T) and its CP, NACA
//! TR 1307 eqs 22-31), [`mach`] (compressibility, transonic blends), [`drag`]
//! (friction, pressure, base, parasitic, axial), [`damping`] (pitch, roll),
//! [`tube_fins`] (tube fins as annular wings, NACA TN 4117; drag by flow path),
//! [`supersonic`] (pointed nose and cylinder above the transonic range:
//! second-order shock-expansion, NACA TR 1328).
//! Every equation cites its row in `docs/dev/literature-map.md`; model
//! choices and deltas against the oracle are in `docs/dev/parity-log.md`.
//!
//! Pure crate (invariant I5): builds for native and wasm32, with no filesystem,
//! clock, randomness, or threads. Enforced by the root `clippy.toml`.
#![deny(clippy::disallowed_methods, clippy::disallowed_types)]

pub mod barrowman;
pub mod body_load;
pub mod carryover;
pub mod damping;
pub mod drag;
pub mod fins;
pub mod mach;
pub mod supersonic;
pub mod tube_fins;
pub mod types;

#[cfg(test)]
mod testutil;

pub use types::*;

/// Revision of the aerodynamic model, hashed into every flight run id.
/// Bump it whenever a change alters any coefficient this crate returns for
/// an unchanged model and flight state, so cached runs made under the old
/// physics stop being served. The mass model has no revision of its own, so
/// this one covers any physics that changes a flight for an unchanged model:
/// aerodynamics and mass properties. Revision 3 is the fin cross-section
/// model: wedge drag and thickness lift, and fin mass by section (rounded,
/// airfoil and wedge fins weigh less than the slab they were before).
/// Revision 4 is the supersonic fin-to-body carry-over K_B(T) and its CP.
/// Revision 5 is the supersonic nose and tube lift by shock-expansion.
/// Revision 6 is the linear pitch damping (C_mq + C_mα̇ from the zero-α
/// C_Nα rows and the slender-body volume term).
pub const AERO_MODEL_REVISION: u32 = 6;

use std::f64::consts::PI;

use rw_geom::Geometry;
use rw_model::{AnchorKind, ComponentType, EvalShape, EvaluatedModel, NoseShape};

use barrowman::{BodyKind, BodySegment, combine, profile_integrals};
use carryover::Carryover;
use drag::axial::axial_factor;
use drag::base::{base_cd, effective_base_area};
use drag::friction::{
    BoundaryLayer, DEFAULT_ROUGHNESS, body_wetted_factor, compressible_cf, fin_wetted_factor,
    reynolds, skin_friction,
};
use drag::parasitic::{
    LayerProfile, lug_area, lug_cd, profile_bl_factor, rail_button, rail_button_sections,
};
use drag::pressure::{NoseDragModel, boattail_cd, fin_pressure_cd, nose_pressure_cd};
use fins::{FinPlanform, cp_fraction, fin_count_factor, kb_t, kt_b, single_fin_cna};
use mach::{SUBSONIC_LIMIT, beta, hermite, stagnation_cd};
use supersonic::body::BodyLift;

/// Sea-level speed of sound and kinematic viscosity (USSA 1976, AT-28), used
/// for the static report at `AeroOptions::static_mach`.
const A0: f64 = 340.294;
const NU0: f64 = 1.4607e-5;
/// α below which the slope and CP use the α → 0 limits.
const ALPHA_EPS: f64 = 1e-9;

const MODEL_NOSE: &str = "niskanen-2009:nose eq 3.19 3.26 3.28";
const MODEL_TUBE: &str = "niskanen-2009:body-tube eq 3.19 3.26 3.28";
const MODEL_TRANSITION: &str = "niskanen-2009:transition eq 3.19 3.26 3.28";
const MODEL_NOSE_SUPERSONIC: &str = "naca-tr-1328:nose eq 14 19 21 (second-order shock-expansion), \
     nasa-sp-3004 eq 1, nasa-sp-3007 tab 2; niskanen-2009 eq 3.26";
const MODEL_TUBE_SUPERSONIC: &str = "naca-tr-1328:body-tube eq 14 19 21 (second-order shock-expansion); \
     niskanen-2009 eq 3.26";
const MODEL_FINS: &str = "niskanen-2009:fins eq 3.40 3.56 3.36; niskanen-2013 eq 3.54; \
     barrowman-1967 eq 3-98 (K_B(T)), App. A eq 8 33 (supersonic two-face strip load, K_1 K_3) \
     38-44 (tip Mach cone); naca-tr-1307 chart 8 (low aspect ratio)";
/// Appended to a fin set's lift model when its section is a wedge.
const MODEL_WEDGE_LIFT: &str = "; barrowman-1967 App. A eq 33 with the wedge half-angle \
     (supersonic thickness lift, second-order coefficient of eq 3-7 with 2 beta^4)";
const MODEL_FINS_BODY_LOAD: &str = "niskanen-2009:fins eq 3.40 3.56 3.36; niskanen-2013 eq 3.54; \
     barrowman-1967 eq 3-98 (K_B(T)), App. A eq 8 33 (supersonic two-face strip load, K_1 K_3) \
     38-44 (tip Mach cone); naca-tr-1307 chart 8 (low aspect ratio), eq 14 D5 chart 16 (body-load CP)";
const MODEL_TUBE_FINS: &str = "naca-tn-4117:tube-fins annular wing 2x rectangular wing of A = d/L \
     (mil-hdbk-762 5-3.2 supersonic); niskanen-2009 eq 3.40 3.36; niskanen-2013 eq 3.54; \
     barrowman-1967 eq 3-98 (K_B(T)), App. A eq 8 33 (supersonic two-face strip load); \
     naca-tr-1307 chart 8 (rectangular wing at beta A, slender limit)";

/// Pressure-drag model of a body component.
#[derive(Debug, Clone, PartialEq)]
enum BodyDrag {
    /// Nose or shoulder (growing transition): eq 3.86/3.87 and Appendix B on
    /// the frontal area A_1 − A_0.
    Forebody {
        shape: NoseShape,
        param: f64,
        fineness: f64,
        joint: f64,
        area: f64,
    },
    /// Shrinking transition: eq 3.88 on A_0 − A_1.
    Boattail {
        area: f64,
    },
    None,
}

#[derive(Debug, Clone, PartialEq)]
struct BodyTerm {
    body: BodySegment,
    roughness: f64,
    wetted: f64,
    drag: BodyDrag,
}

#[derive(Debug, Clone, PartialEq)]
struct FinTerm {
    id: String,
    fins: FinPlanform,
    roughness: f64,
    wetted: f64,
    drag: FinDrag,
    /// Trapezoidal planform on a constant-radius tube that NACA TR 1307
    /// chart 16 covers: the body-carried load gets its own CP
    /// ([`body_load`]). `None` keeps it at the fin CP.
    body_load: Option<body_load::TrapezoidFin>,
    /// Planar fins: K_B(T) and the carried-load CP over Mach, slender-body
    /// below the NACA TR 1307 eq 22 Mach number and the supersonic lift
    /// integral above it ([`carryover`]). `None` (tube fins) keeps
    /// `fins::kb_t`.
    carry: Option<Carryover>,
}

/// Pressure-drag model of a fin set.
#[derive(Debug, Clone, Copy, PartialEq)]
enum FinDrag {
    /// Planar fins: leading edge and trailing edge, eq 3.89-3.93.
    Planar,
    /// Tube fins: stagnation drag (B.2) and base drag (3.94) on each tube's
    /// annulus (`tube_fins`).
    Tube { od: f64, id: f64 },
}

#[derive(Debug, Clone, PartialEq)]
enum Parasite {
    Lug {
        length: f64,
        diameter: f64,
        area: f64,
    },
    Button {
        area: f64,
        cd_length: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct ParasiteTerm {
    id: String,
    /// Per-instance reference area and drag model.
    kind: Parasite,
    /// Frontal sections (y₀, y₁, width) above the body surface, for the
    /// boundary-layer immersion.
    profile: Vec<(f64, f64, f64)>,
    /// Velocity profile of the body boundary layer over the guide.
    layer: LayerProfile,
    /// Fore-edge station of each instance from the nose tip (running length
    /// of the body boundary layer).
    stations: Vec<f64>,
}

/// Abrupt change of body radius between two axial components.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// Forward-facing face (blunt-cylinder drag, eq B.2) of the given area.
    Up { id: String, area: f64 },
    /// Aft-facing face (base drag, eq 3.94) of the given area.
    Down { id: String, area: f64 },
}

/// One drag contribution on the reference area, with its cited model.
#[derive(Debug, Clone, PartialEq)]
pub struct DragTerm {
    pub id: String,
    pub kind: DragKind,
    pub cd: f64,
    pub model: &'static str,
}

/// Drag breakdown bucket of a [`DragTerm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragKind {
    Friction,
    Pressure,
    Base,
    Parasitic,
}

/// Precomputed aerodynamic model of one configuration. Internals are private
/// to the aero lane; only `new` and `eval` are frozen.
#[derive(Debug, Clone)]
pub struct AeroModel {
    ref_area: f64,
    ref_length: f64,
    opts: AeroOptions,
    boundary_layer: BoundaryLayer,
    /// Rocket length L (Reynolds length and fineness).
    length: f64,
    fineness: f64,
    bodies: Vec<BodyTerm>,
    fins: Vec<FinTerm>,
    parasites: Vec<ParasiteTerm>,
    /// Supersonic C_Nα and CP of a pointed nose and the flush tubes behind
    /// it (the first `BodyLift::parts` entries of `bodies`), tabulated over
    /// Mach. `None` keeps the slender-body terms at every Mach number.
    body_lift: Option<BodyLift>,
    steps: Vec<Step>,
    base_area: f64,
    motor_area: f64,
    /// Reference CG for `eval`: volume centroid of the outer body.
    x_cg_ref: f64,
    /// Outer-body volume V_b (linear pitch damping's volume term).
    body_volume: f64,
    /// Component CD overrides in effect (outermost subtree wins).
    cd_overrides: Vec<CdOverride>,
}

/// A user CD override (`override = { cd, subtree }`): a constant zero-α drag
/// coefficient on the rocket reference area that replaces every computed term
/// of `members` (the component, plus its descendants when `subtree = true`).
#[derive(Debug, Clone, PartialEq)]
struct CdOverride {
    id: String,
    cd: f64,
    members: Vec<String>,
}

const MODEL_CD_OVERRIDE: &str = "rw:cd-override (user CD on the reference area, replaces the \
     component's computed terms; subtree = true also its children's)";

/// The CD overrides of the components present in `geometry`. A subtree
/// override absorbs any override inside its subtree, so the outermost one
/// applies (the same nesting rule as the mass overrides).
fn cd_overrides(model: &EvaluatedModel, geometry: &Geometry) -> Vec<CdOverride> {
    let comp = |id: &str| model.components.iter().find(|c| c.id == id);
    // Is `id` `root` or one of its descendants (cycle-guarded walk)?
    let within = |id: &str, root: &str| {
        let mut k = Some(id);
        for _ in 0..=model.components.len() {
            match k {
                Some(x) if x == root => return true,
                Some(x) => k = comp(x).and_then(|c| c.parent.as_deref()),
                None => return false,
            }
        }
        false
    };
    let mut all = Vec::new();
    for g in &geometry.components {
        let Some(c) = comp(&g.id) else { continue };
        let Some((cd, subtree)) = c.overrides.as_ref().and_then(|o| Some((o.cd?, o.subtree)))
        else {
            continue;
        };
        let members = geometry
            .components
            .iter()
            .filter(|m| {
                if subtree {
                    within(&m.id, &c.id)
                } else {
                    m.id == c.id
                }
            })
            .map(|m| m.id.clone())
            .collect();
        all.push(CdOverride {
            id: c.id.clone(),
            cd,
            members,
        });
    }
    let absorbed: Vec<bool> = all
        .iter()
        .map(|o| {
            all.iter()
                .any(|p| p.id != o.id && p.members.contains(&o.id))
        })
        .collect();
    all.into_iter()
        .zip(absorbed)
        .filter_map(|(o, gone)| (!gone).then_some(o))
        .collect()
}

impl AeroModel {
    /// Prepares per-component terms from the model and its geometry.
    /// cite: n/a assembly of the cited per-component terms
    pub fn new(model: &EvaluatedModel, geometry: &Geometry, opts: &AeroOptions) -> Self {
        let ref_area = if model.reference.area > 0.0 {
            model.reference.area
        } else {
            geometry.ref_area
        };
        let ref_length = if model.reference.diameter > 0.0 {
            model.reference.diameter
        } else {
            geometry.ref_diameter
        };
        let by_id = |id: &str| model.components.iter().find(|c| c.id == id);
        let mut bodies = Vec::new();
        let mut fins = Vec::new();
        let mut parasites = Vec::new();
        let mut motor_area = 0.0;
        for g in &geometry.components {
            let Some(c) = by_id(&g.id) else { continue };
            let roughness = c.roughness.unwrap_or(DEFAULT_ROUGHNESS);
            if let EvalShape::InnerTube {
                id,
                motor_mount: true,
                ..
            } = c.shape
            {
                // Every instance of a clustered mount exhausts through the base.
                motor_area += PI * 0.25 * id * id * g.instances.len().max(1) as f64;
            }
            if !c.aero {
                continue;
            }
            match g.kind {
                ComponentType::NoseCone | ComponentType::BodyTube | ComponentType::Transition
                    if c.containment == AnchorKind::Axial =>
                {
                    if let Some(body) = BodySegment::from_shape(&c.id, c.x_fore, &c.shape) {
                        let drag = body_drag(&body);
                        bodies.push(BodyTerm {
                            body,
                            roughness,
                            wetted: g.wetted_area,
                            drag,
                        });
                    }
                }
                ComponentType::TrapezoidalFinSet
                | ComponentType::EllipticalFinSet
                | ComponentType::FreeformFinSet => {
                    if let Some(fg) = &g.fins {
                        let planform = FinPlanform::from_geometry(fg);
                        let body_load = match c.shape {
                            EvalShape::TrapezoidalFinSet {
                                root_chord,
                                tip_chord,
                                span,
                                sweep,
                                ..
                            } => Some(body_load::TrapezoidFin {
                                root_chord,
                                tip_chord,
                                sweep,
                                span,
                                r_t: planform.r_t,
                            })
                            .filter(body_load::chart16_applies),
                            _ => None,
                        };
                        fins.push(FinTerm {
                            id: c.id.clone(),
                            fins: planform,
                            roughness,
                            wetted: g.wetted_area,
                            drag: FinDrag::Planar,
                            body_load,
                            carry: None,
                        });
                    }
                }
                ComponentType::TubeFinSet => {
                    if let EvalShape::TubeFinSet {
                        count,
                        length,
                        od,
                        id,
                    } = c.shape
                    {
                        let n = if g.instances.is_empty() {
                            count
                        } else {
                            g.instances.len() as u32
                        };
                        let r_t = tube_fins::root_radius(c, g, od);
                        fins.push(FinTerm {
                            id: c.id.clone(),
                            fins: tube_fins::equivalent_planform(n, length, od, id, c.x_fore, r_t),
                            roughness,
                            wetted: g.wetted_area,
                            drag: FinDrag::Tube { od, id },
                            body_load: None,
                            carry: None,
                        });
                    }
                }
                _ => {}
            }
            let stations: Vec<f64> = if g.instances.is_empty() {
                vec![g.x_fore]
            } else {
                g.instances.iter().map(|i| g.x_fore + i.offset[0]).collect()
            };
            match c.shape {
                EvalShape::LaunchLug { length, od, id } => parasites.push(ParasiteTerm {
                    id: c.id.clone(),
                    kind: Parasite::Lug {
                        length,
                        diameter: od,
                        area: lug_area(0.5 * od, 0.5 * id, length, od),
                    },
                    profile: vec![(0.0, od, od)],
                    layer: LayerProfile::SeventhPower,
                    stations,
                }),
                EvalShape::RailButton {
                    od,
                    id,
                    height,
                    base_height,
                    flange_height,
                } => {
                    let profile = rail_button_sections(od, id, height, base_height, flange_height);
                    parasites.push(ParasiteTerm {
                        id: c.id.clone(),
                        kind: Parasite::Button {
                            area: rail_button(&profile, od, 0.0).0,
                            cd_length: od,
                        },
                        profile: profile.to_vec(),
                        layer: LayerProfile::Linear,
                        stations,
                    });
                }
                _ => {}
            }
        }
        bodies.sort_by(|a, b| a.body.x_fore.total_cmp(&b.body.x_fore));
        // Chart 16 is for fins on a constant-radius body: the root chord must
        // lie on tubes (flush tubes in a row count) of the root radius.
        for f in &mut fins {
            let p = &f.fins;
            if f.body_load.is_some()
                && !on_constant_tube(&bodies, p.x_root_le, p.x_root_le + p.root_chord, p.r_t)
            {
                f.body_load = None;
            }
            // The supersonic carry-over reaches as far behind the root
            // trailing edge as the body stays a tube of the root radius.
            if f.drag == FinDrag::Planar {
                let l_aft = tube_run_aft(&bodies, p.x_root_le + p.root_chord, p.r_t);
                f.carry = Some(Carryover::new(p, l_aft));
            }
        }
        let body_lift = supersonic_body_lift(&bodies);
        let steps = steps(&bodies);
        let base_area = bodies.last().map_or(0.0, |b| b.body.areas().1);
        let body_end = bodies.last().map_or(0.0, |b| b.body.x_fore + b.body.length);
        let length = if geometry.length > 0.0 {
            geometry.length
        } else {
            body_end
        };
        let max_d = bodies
            .iter()
            .map(|b| 2.0 * b.body.r0.max(b.body.r1))
            .fold(0.0, f64::max)
            .max(geometry.max_diameter);
        let fineness = if max_d > 0.0 { length / max_d } else { 0.0 };
        let (body_volume, centroid) = body_volume_and_centroid(&bodies);
        let x_cg_ref = centroid.unwrap_or(0.5 * length);
        let cd_overrides = cd_overrides(model, geometry);
        Self {
            ref_area,
            ref_length,
            opts: opts.clone(),
            boundary_layer: BoundaryLayer::default(),
            length,
            fineness,
            bodies,
            fins,
            parasites,
            body_lift,
            steps,
            base_area,
            motor_area: motor_area.min(base_area),
            x_cg_ref,
            body_volume,
            cd_overrides,
        }
    }

    /// Selects the boundary-layer model (default: fully turbulent).
    /// cite: n/a option setter
    pub fn with_boundary_layer(mut self, bl: BoundaryLayer) -> Self {
        self.boundary_layer = bl;
        self
    }

    /// The options this model was built with (`check` reports `static_mach`).
    /// cite: n/a accessor
    pub fn options(&self) -> &AeroOptions {
        &self.opts
    }

    /// Station used as the CG by [`AeroModel::eval`] for the damping terms
    /// (the outer body's volume centroid). [`AeroModel::eval_with_cg`] takes
    /// the actual CG.
    /// cite: n/a accessor
    pub fn reference_cg(&self) -> f64 {
        self.x_cg_ref
    }

    /// Coefficients at one flight state.
    /// cite: n/a assembly of the cited per-component terms
    pub fn eval(&self, state: &AeroState) -> AeroCoeffs {
        self.eval_with_cg(state, self.x_cg_ref)
    }

    /// Static coefficients at `AeroOptions::static_mach`, α = 0, sea level
    /// (USSA 1976 a_0 and ν_0).
    /// cite: ussa-1976 tab 10 p 36
    pub fn static_coeffs(&self) -> AeroCoeffs {
        let m = self.opts.static_mach;
        self.eval(&AeroState {
            mach: m,
            speed: m * A0,
            alpha: 0.0,
            roll_rate: 0.0,
            pitch_rate: 0.0,
            kinematic_viscosity: NU0,
            thrusting: false,
        })
    }

    /// Coefficients at one flight state with the pitch-damping arms taken
    /// about `x_cg` (station from the nose tip). Total C_Nα and CP combine the
    /// component terms by eq 3.29; drag sums eq 3.97 and scales by f_A(α).
    /// cite: niskanen-2009 eq 3.97 p 62
    pub fn eval_with_cg(&self, state: &AeroState, x_cg: f64) -> AeroCoeffs {
        let mach = state.mach.max(0.0);
        let alpha = state.alpha.abs();
        let a_ref = self.ref_area;
        let mut components = Vec::with_capacity(self.bodies.len() + self.fins.len());
        let (mut slope0, mut force) = (Vec::new(), Vec::new());
        // Above the subsonic range a pointed nose and the tubes flush behind
        // it take their potential term from the shock-expansion table
        // (`supersonic::body`), blended in from the slender-body value; the
        // body-lift term is unchanged. Everything else, and every Mach number
        // up to `SUBSONIC_LIMIT`, keeps the slender-body path as it was.
        let shock_expansion = self.body_lift.as_ref().filter(|l| mach > l.window().0);
        for (i, b) in self.bodies.iter().enumerate() {
            let supersonic = shock_expansion.filter(|l| i < l.parts());
            let (cna0, x0, (cn, x)) = match supersonic {
                None => (b.body.cna0(a_ref), b.body.cp(), b.body.cn_at(a_ref, alpha)),
                Some(l) => {
                    let x_tip = self.bodies[0].body.x_fore;
                    let (c0, xs) = (b.body.cna0(a_ref), b.body.cp());
                    let (cna0, moment) = l.blended(i, mach, a_ref, (c0, c0 * (xs - x_tip)));
                    let x0 = if cna0.abs() > 1e-12 {
                        x_tip + moment / cna0
                    } else {
                        xs
                    };
                    let pot = cna0 * alpha.sin();
                    let lift = barrowman::body_lift_cn(b.body.planform, a_ref, alpha);
                    let x_lift = b.body.x_fore + b.body.planform_x;
                    let at = combine(&[(pot, x0), (lift, x_lift)])
                        .map_or((0.0, x0), |x| (pot + lift, x));
                    (cna0, x0, at)
                }
            };
            slope0.push((cna0, x0));
            force.push((cn, x));
            let lifting = alpha > ALPHA_EPS;
            components.push(ComponentAero {
                id: b.body.id.clone(),
                cn_alpha: if lifting { cn / alpha } else { cna0 },
                cp: if lifting && cn.abs() > 1e-15 { x } else { x0 },
                model: match (b.body.kind, supersonic.is_some()) {
                    (BodyKind::Nose, true) => MODEL_NOSE_SUPERSONIC,
                    (BodyKind::Nose, false) => MODEL_NOSE,
                    (BodyKind::Tube, true) => MODEL_TUBE_SUPERSONIC,
                    (BodyKind::Tube, false) => MODEL_TUBE,
                    (BodyKind::Transition, _) => MODEL_TRANSITION,
                }
                .to_string(),
            });
        }
        for f in &self.fins {
            let p = &f.fins;
            // Fin lift with fin–body interference K_T(B) plus the lift carried
            // over onto the body, K_B(T), both reported on the fin-set row
            // (barrowman-1967 3-93, 3-94, 3-106). K_B(T) is the slender-body
            // value up to the NACA TR 1307 eq 22 Mach number and the
            // supersonic lift integral above it (`carryover`). The
            // body-carried load acts at its own CP (`fin_set_cp`): chart 16
            // subsonically where the chart covers the planform, the
            // integral's first moment supersonically.
            // Tube fins: annular wings, each tube 2x the rectangular wing of
            // A = d/L, summed over N tubes (`tube_fins`).
            let interference = kt_b(p.r_t, p.span)
                + match &f.carry {
                    Some(c) => c.kb_t(mach),
                    None => kb_t(mach, p.r_t, p.span),
                };
            // Supersonic finite-span factor of the panel (tip Mach cone).
            let tip = p.tip_cone();
            let relief = |m: f64| tip.panel_factor(m, &p.strips);
            // Supersonic thickness lift of the section (zero unless a wedge).
            let wedge_t = p.wedge_thickness();
            let thick = |m: f64| tip.thickness_lift(m, &p.strips, wedge_t);
            let set = |a: f64| match f.drag {
                FinDrag::Planar => {
                    single_fin_cna(mach, a, p.span, p.area, a_ref, p.gamma_c, relief, thick)
                        * fin_count_factor(p.count)
                        * interference
                }
                FinDrag::Tube { od, id } => {
                    tube_fins::tube_set_cna(mach, a, p.count, od, id, p.root_chord, p.r_t, a_ref)
                }
            };
            let (x0, x) = fin_set_cp(f, mach, alpha);
            let cna0 = set(0.0);
            let cna = set(alpha);
            slope0.push((cna0, x0));
            force.push((cna * alpha, x));
            components.push(ComponentAero {
                id: f.id.clone(),
                cn_alpha: cna,
                cp: x,
                model: {
                    let base = match f.drag {
                        FinDrag::Planar if f.body_load.is_some() => MODEL_FINS_BODY_LOAD,
                        FinDrag::Planar => MODEL_FINS,
                        FinDrag::Tube { .. } => MODEL_TUBE_FINS,
                    };
                    // A wedge section adds the thickness lift: name its source.
                    if wedge_t > 0.0 {
                        format!("{base}{MODEL_WEDGE_LIFT}")
                    } else {
                        base.to_string()
                    }
                },
            });
        }
        let cna0: f64 = slope0.iter().map(|t| t.0).sum();
        let cn: f64 = force.iter().map(|t| t.0).sum();
        let (cn_alpha, cp) = if alpha > ALPHA_EPS && cn.abs() > 1e-15 {
            (cn / alpha, combine(&force).unwrap_or(0.0))
        } else {
            (cna0, combine(&slope0).unwrap_or(0.0))
        };

        let terms = self.drag_terms(state);
        let fa = axial_factor(alpha);
        let sum = |k: DragKind| {
            fa * terms
                .iter()
                .filter(|t| t.kind == k)
                .map(|t| t.cd)
                .sum::<f64>()
        };
        let mut drag = DragBreakdown {
            friction: sum(DragKind::Friction),
            pressure: sum(DragKind::Pressure),
            base: sum(DragKind::Base),
            parasitic: sum(DragKind::Parasitic),
            total: 0.0,
        };
        drag.total = drag.friction + drag.pressure + drag.base + drag.parasitic;

        let (cm_damping, cl_forcing, cl_damping) = self.damping(state, x_cg, mach, &slope0);
        AeroCoeffs {
            cn_alpha,
            cn,
            cp,
            cd: drag.total,
            drag,
            cm_damping,
            cl_forcing,
            cl_damping,
            ref_area: self.ref_area,
            ref_length: self.ref_length,
            components,
        }
    }

    /// Zero-α drag contributions on the reference area, one per component and
    /// mechanism, each with its cited model (`eval` scales them by f_A(α)).
    /// A component CD override replaces its members' terms with one term.
    /// cite: niskanen-2009 eq 3.97 p 62
    pub fn drag_terms(&self, state: &AeroState) -> Vec<DragTerm> {
        let mach = state.mach.max(0.0);
        let a_ref = self.ref_area;
        if a_ref <= 0.0 {
            return Vec::new();
        }
        let re = reynolds(state.speed, self.length, state.kinematic_viscosity);
        let cfc = |eps: f64| {
            let (cf, regime) = skin_friction(re, eps, self.length, self.boundary_layer);
            compressible_cf(cf, regime, re, mach)
        };
        let mut out = Vec::new();
        let mut push = |id: &str, kind, cd: f64, model| {
            if cd != 0.0 {
                out.push(DragTerm {
                    id: id.to_string(),
                    kind,
                    cd,
                    model,
                });
            }
        };
        let body_factor = body_wetted_factor(self.fineness);
        for b in &self.bodies {
            let id = b.body.id.as_str();
            push(
                id,
                DragKind::Friction,
                cfc(b.roughness) * body_factor * b.wetted / a_ref,
                "niskanen-2009:friction eq 3.81 3.82 3.85",
            );
            match b.drag {
                BodyDrag::Forebody {
                    shape,
                    param,
                    fineness,
                    joint,
                    area,
                } => push(
                    id,
                    DragKind::Pressure,
                    area / a_ref * nose_pressure_cd(shape, param, fineness, joint, mach),
                    match NoseDragModel::for_shape(shape) {
                        NoseDragModel::Cone => {
                            "niskanen-2009:nose-pressure eq 3.86 3.87 B.4 B.5 B.6"
                        }
                        NoseDragModel::Ogive => "niskanen-2009:nose-pressure eq 3.86 3.87 B.8",
                        NoseDragModel::ConeFallback => {
                            "niskanen-2009:nose-pressure eq 3.86 3.87 B.4 (cone fallback, gap PD-19)"
                        }
                    },
                ),
                BodyDrag::Boattail { area } => push(
                    id,
                    DragKind::Pressure,
                    area / a_ref
                        * boattail_cd(b.body.length, 2.0 * b.body.r0, 2.0 * b.body.r1, mach),
                    "niskanen-2009:boattail eq 3.88",
                ),
                BodyDrag::None => {}
            }
        }
        for s in &self.steps {
            match s {
                Step::Up { id, area } => push(
                    id,
                    DragKind::Pressure,
                    area / a_ref * stagnation_cd(mach),
                    "niskanen-2009:blunt-step eq B.2",
                ),
                Step::Down { id, area } => push(
                    id,
                    DragKind::Base,
                    area / a_ref * base_cd(mach),
                    "niskanen-2009:step-base eq 3.94",
                ),
            }
        }
        for f in &self.fins {
            let p = &f.fins;
            match f.drag {
                FinDrag::Planar => {
                    push(
                        &f.id,
                        DragKind::Friction,
                        cfc(f.roughness) * fin_wetted_factor(p.thickness, p.mac) * f.wetted / a_ref,
                        "niskanen-2009:friction eq 3.81 3.82 3.85",
                    );
                    push(
                        &f.id,
                        DragKind::Pressure,
                        fin_pressure_cd(
                            p.cross_section,
                            p.gamma_le,
                            p.count,
                            p.thickness,
                            p.span,
                            &p.strips,
                            a_ref,
                            mach,
                        ),
                        match p.cross_section {
                            rw_model::FinCrossSection::Wedge => {
                                "barrowman-1967:fin-wedge eq 3-7; niskanen-2009 eq 3.92 3.93"
                            }
                            _ => "niskanen-2009:fin-pressure eq 3.89 3.90 3.91 3.92 3.93",
                        },
                    );
                }
                // Tube fins: outside friction off the corner channels, pipe
                // flow in the bores, blunt wall edges and corner channels
                // (`tube_fins`, PARITY-tubes).
                FinDrag::Tube { od, id } => {
                    let (n, l) = (p.count, p.root_chord);
                    push(
                        &f.id,
                        DragKind::Friction,
                        tube_fins::outside_friction_cd(cfc(f.roughness), n, l, p.r_t, od, a_ref),
                        "niskanen-2009:friction eq 3.81 3.82; mil-hdbk-762 eq 5-40 (tube outsides)",
                    );
                    push(
                        &f.id,
                        DragKind::Friction,
                        tube_fins::bore_cd(
                            n,
                            id,
                            l,
                            f.roughness,
                            state.speed.abs(),
                            state.kinematic_viscosity,
                            a_ref,
                        ),
                        "sp-125:tube-fin bores eq 7-7 7-8 fig 7-20 (Darcy-Weisbach, Moody)",
                    );
                    push(
                        &f.id,
                        DragKind::Pressure,
                        tube_fins::pressure_cd(n, od, id, p.r_t, a_ref, mach),
                        "rw:tube-fins wall edges and corner channels, niskanen-2009 eq B.2",
                    );
                    push(
                        &f.id,
                        DragKind::Base,
                        tube_fins::base_drag_cd(n, od, id, p.r_t, a_ref, mach),
                        "rw:tube-fins wall edges and corner channels, niskanen-2009 eq 3.94",
                    );
                }
            }
        }
        for p in &self.parasites {
            let (area, cd, model) = match p.kind {
                Parasite::Lug {
                    length,
                    diameter,
                    area,
                } => (
                    area,
                    lug_cd(length, diameter, mach),
                    "niskanen-2009:lug eq 3.95 3.96; naca-tm-1299 boundary-layer q",
                ),
                Parasite::Button { area, cd_length } => (
                    area,
                    lug_cd(cd_length, cd_length, mach),
                    "niskanen-2009:rail-button eq 3.95 sec 3.4.6; naca-tm-1299 q (linear layer profile)",
                ),
            };
            // Each instance sees the mean dynamic pressure of the body
            // boundary layer over its frontal profile at its own station.
            let bl: f64 = p
                .stations
                .iter()
                .map(|&x| {
                    let re_x = reynolds(state.speed, x, state.kinematic_viscosity);
                    profile_bl_factor(&p.profile, x, re_x, p.layer)
                })
                .sum();
            push(&p.id, DragKind::Parasitic, area / a_ref * cd * bl, model);
        }
        let base = if state.thrusting && self.opts.base_drag_power_off_only {
            0.0
        } else {
            effective_base_area(self.base_area, self.motor_area, state.thrusting)
        };
        let base_id = self.bodies.last().map_or("", |b| b.body.id.as_str());
        push(
            base_id,
            DragKind::Base,
            base / a_ref * base_cd(mach),
            "niskanen-2009:base eq 3.94",
        );
        // CD overrides replace the computed terms of their members with one
        // constant term (booked as pressure drag in the breakdown).
        if !self.cd_overrides.is_empty() {
            out.retain(|t| !self.cd_overrides.iter().any(|o| o.members.contains(&t.id)));
            out.extend(self.cd_overrides.iter().map(|o| DragTerm {
                id: o.id.clone(),
                kind: DragKind::Pressure,
                cd: o.cd,
                model: MODEL_CD_OVERRIDE,
            }));
        }
        out
    }

    /// (C_m,damp, C_l,forcing, C_l,damping) at the state's rates. `slope0`
    /// holds the zero-α (C_Nα, CP) rows of every component; the linear pitch
    /// damping applies the local incidence q(x_i − x_cg)/V to each.
    fn damping(
        &self,
        state: &AeroState,
        x_cg: f64,
        mach: f64,
        slope0: &[(f64, f64)],
    ) -> (f64, f64, f64) {
        let (a, d, v) = (self.ref_area, self.ref_length, state.speed.abs());
        let w = state.pitch_rate;
        let mut cm = 0.0;
        // Linear (C_mq + C_mα̇) per qd/2V, as a magnitude: floored at zero so
        // it can only damp (a negative-C_Nα boattail row could otherwise
        // flip it). The floor is written out because f64::max would turn a
        // NaN row into 0 and hide it; NaN propagates instead. Niskanen's
        // quadratic terms below stay as the crossflow part, which only
        // matters when tumbling.
        if w != 0.0 && v > 0.0 && d > 0.0 {
            let rows: f64 = slope0
                .iter()
                .map(|&(cna, x)| damping::pitch_damping_linear(cna, x - x_cg, d))
                .sum();
            let volume = damping::pitch_damping_volume(self.body_volume, self.x_cg_ref, x_cg, a, d);
            let bracket = rows + volume;
            let bracket = if bracket < 0.0 { 0.0 } else { bracket };
            cm += bracket * w.abs() * d / (2.0 * v);
        }
        // Body fore and aft of the CG, each with its mean radius (eq 3.59).
        let fore = x_cg.clamp(0.0, self.length);
        let aft = (self.length - fore).max(0.0);
        if w != 0.0 && v > 0.0 {
            cm += damping::pitch_damping_body(fore, self.mean_radius(0.0, fore), a, d, w, v);
            cm += damping::pitch_damping_body(aft, self.mean_radius(fore, self.length), a, d, w, v);
        }
        let (mut forcing, mut roll) = (0.0, 0.0);
        for f in &self.fins {
            let p = &f.fins;
            let x_f = fin_cp(f, mach);
            cm += damping::pitch_damping_fins(p.count, p.area, x_f - x_cg, a, d, w, v);
            let tip = p.tip_cone();
            let relief = |m: f64| tip.panel_factor(m, &p.strips);
            let wedge_t = p.wedge_thickness();
            let thick = |m: f64| tip.thickness_lift(m, &p.strips, wedge_t);
            let cna1 = single_fin_cna(mach, 0.0, p.span, p.area, a, p.gamma_c, relief, thick);
            forcing += damping::roll_forcing(p.count, p.y_mac, p.r_t, cna1, p.cant, d);
            roll += damping::roll_damping(
                p.count,
                mach,
                state.roll_rate,
                a,
                d,
                v,
                &p.strips,
                &tip,
                wedge_t,
            );
        }
        (cm, forcing, roll)
    }

    /// Mean body radius over stations `[x0, x1]` (0 when empty).
    fn mean_radius(&self, x0: f64, x1: f64) -> f64 {
        if x1 - x0 <= 1e-12 {
            return 0.0;
        }
        let r = |x: f64| {
            self.bodies
                .iter()
                .find(|b| x >= b.body.x_fore - 1e-12 && x <= b.body.x_fore + b.body.length + 1e-12)
                .map_or(0.0, |b| b.body.radius(x - b.body.x_fore))
        };
        let (_, plan, _) = profile_integrals(|s| r(x0 + s), x1 - x0);
        plan / (2.0 * (x1 - x0))
    }
}

/// CP station of a fin set: the MAC leading edge plus the (3.36) fraction of
/// the MAC at the planform aspect ratio; tube fins use the annular-wing aspect
/// ratio A = d/L (NACA TN 4117 conclusion 1, `tube_fins`).
fn fin_cp(f: &FinTerm, mach: f64) -> f64 {
    let p = &f.fins;
    let ar = match f.drag {
        FinDrag::Planar => p.aspect_ratio(),
        FinDrag::Tube { od, id } => {
            tube_fins::ring_aspect_ratio(tube_fins::ring_diameter(od, id), p.root_chord)
        }
    };
    p.x_mac_le + p.mac * cp_fraction(mach, ar)
}

/// Length of body behind station `x` that stays a tube of radius `r` (flush
/// tubes in a row count; a transition, step, or gap ends the run).
fn tube_run_aft(bodies: &[BodyTerm], x: f64, r: f64) -> f64 {
    let tol = 1e-6 * r.max(1e-3);
    let mut covered = x;
    for b in bodies {
        let (lo, hi) = (b.body.x_fore, b.body.x_fore + b.body.length);
        if hi <= covered + tol {
            continue;
        }
        let tube = b.body.kind == BodyKind::Tube
            && (b.body.r0 - r).abs() <= tol
            && (b.body.r1 - r).abs() <= tol;
        if !tube || lo > covered + tol {
            break;
        }
        covered = hi;
    }
    (covered - x).max(0.0)
}

/// The shock-expansion table for the front of the body: a nose that starts
/// at a point, with the tubes of its base radius that follow it without a
/// gap. `None` when the body does not start with such a nose or the method
/// does not cover its profile (`supersonic::body`); anything behind the
/// first transition, step, or gap keeps its slender-body term.
fn supersonic_body_lift(bodies: &[BodyTerm]) -> Option<BodyLift> {
    let nose = &bodies.first()?.body;
    if nose.kind != BodyKind::Nose || !(nose.length > 0.0 && nose.r1 > 0.0) {
        return None;
    }
    let tol = 1e-6 * nose.r1.max(1e-3);
    let mut end = nose.length;
    let mut tubes = Vec::new();
    for b in &bodies[1..] {
        let (lo, hi) = (
            b.body.x_fore - nose.x_fore,
            b.body.x_fore - nose.x_fore + b.body.length,
        );
        let flush = b.body.kind == BodyKind::Tube
            && (b.body.r0 - nose.r1).abs() <= tol
            && (lo - end).abs() <= tol
            && hi > end;
        if !flush {
            break;
        }
        tubes.push((end, hi));
        end = hi;
    }
    BodyLift::new(
        |x| nose.radius(x),
        nose.length,
        nose.r1,
        &tubes,
        SUBSONIC_LIMIT,
    )
}

/// Whether the body over stations [x0, x1] is tube of radius `r` (flush
/// tubes in a row count; a transition, step, or gap does not).
fn on_constant_tube(bodies: &[BodyTerm], x0: f64, x1: f64, r: f64) -> bool {
    let tol = 1e-6 * r.max(1e-3);
    let mut covered = x0;
    for b in bodies {
        let (lo, hi) = (b.body.x_fore, b.body.x_fore + b.body.length);
        if hi <= covered + tol || lo >= x1 - tol {
            continue;
        }
        let tube = b.body.kind == BodyKind::Tube
            && (b.body.r0 - r).abs() <= tol
            && (b.body.r1 - r).abs() <= tol;
        if !tube || lo > covered + tol {
            return false;
        }
        covered = hi;
        if covered >= x1 - tol {
            return true;
        }
    }
    covered >= x1 - tol
}

/// Zero-α and flight-α CP stations `(x0, x)` of a fin set with the
/// body-carried load at its own CP (NACA TR 1307 eqs 71-73):
/// `x0 = x_F + S(M)` and `x = x_F + w_α S(M)`, where
/// `S = (K_B/(K_F + K_B))(x_B − x_F)` is the shift from the fin CP `x_F`.
/// - Up to M 0.9: the subsonic shift of [`fin_body_cp`] (chart 16), where the
///   chart covers the planform, else none.
/// - Up to the eq 22 Mach number M_c: the same subsonic shift with β frozen
///   at M 0.9, as slender-body K_B(T) is kept there.
/// - From the upper end of the carry-over window: K_B(T) and x_B from the
///   supersonic lift integral and its first moment ([`carryover`]).
/// - Between: a cubic matching value and slope at both ends, the same window
///   as K_B(T).
///
/// `w_α` fades the shift from full at 10° to none at 20° for the flight-α
/// force CP, while `x0` keeps the zero-α shift for linear pitch damping.
fn fin_set_cp(f: &FinTerm, mach: f64, alpha: f64) -> (f64, f64) {
    let p = &f.fins;
    let x_fin = fin_cp(f, mach);
    let carry = match &f.carry {
        // The subsonic path is kept expression for expression, so output up
        // to M 0.9 is bit-identical to the chart 16 model.
        Some(c) if mach > SUBSONIC_LIMIT => c,
        _ => {
            return match &f.body_load {
                Some(t) => fin_body_cp(t, x_fin, p.x_root_le, mach, alpha),
                None => (x_fin, x_fin),
            };
        }
    };
    let kt = kt_b(p.r_t, p.span);
    let sub = |m: f64| match &f.body_load {
        Some(t) => {
            let tau = t.r_t / (t.r_t + t.span);
            let total = (1.0 + tau) * (1.0 + tau);
            let share = (total - body_load::k_fin_body(tau)) / total;
            let x_b = p.x_root_le + body_load::body_load_cp(t, beta(SUBSONIC_LIMIT));
            share * (x_b - fin_cp(f, m))
        }
        None => 0.0,
    };
    let sup = |m: f64| {
        let k = carry.kb_t_supersonic(m);
        k / (kt + k) * (p.x_root_le + carry.cp_supersonic(m) - fin_cp(f, m))
    };
    let (m_lo, m_hi) = carry.window();
    let shift = if mach <= m_lo {
        sub(mach)
    } else if mach >= m_hi {
        sup(mach)
    } else {
        let h = 1e-5;
        let d_lo = (sub(m_lo) - sub(m_lo - h)) / h;
        let d_hi = (sup(m_hi + h) - sup(m_hi)) / h;
        hermite(mach, m_lo, m_hi, sub(m_lo), d_lo, sup(m_hi), d_hi)
    };
    let (a0, a1) = (10f64.to_radians(), 20f64.to_radians());
    let w_alpha = ((a1 - alpha) / (a1 - a0)).clamp(0.0, 1.0);
    (x_fin + shift, x_fin + w_alpha * shift)
}

/// Subsonic zero-α and flight-α fin-set CPs `(x0, x)` with the body-carried
/// load at its own CP (NACA TR 1307): `x = x_F + (K_B(F)/(K_F(B) + K_B(F)))
/// (x_B − x_F)`, where K_F(B) is eq 14, K_F(B) + K_B(F) = (1 + τ)² (eq 21),
/// x_F the fin CP, and x_B the chart 16 body-load CP. Used up to M 0.9
/// (`fin_set_cp`), where the Mach weight below is 1. The shift fades with α
/// from full at 10° to none at 20° on `x`, where the small-angle theory gives
/// way to the previous scalar model (openrocket-techdoc-2026 pdf p 47).
/// cite: naca-tr-1307 eq 21 p 10
fn fin_body_cp(
    t: &body_load::TrapezoidFin,
    x_fin: f64,
    x_root_le: f64,
    mach: f64,
    alpha: f64,
) -> (f64, f64) {
    let kt = kt_b(t.r_t, t.span);
    let kb_sub = kt * kt - kt;
    let w_mach = if kb_sub > 0.0 {
        (kb_t(mach, t.r_t, t.span) / kb_sub).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (a0, a1) = (10f64.to_radians(), 20f64.to_radians());
    let w_alpha = ((a1 - alpha) / (a1 - a0)).clamp(0.0, 1.0);
    let tau = t.r_t / (t.r_t + t.span);
    let total = (1.0 + tau) * (1.0 + tau);
    let share = (total - body_load::k_fin_body(tau)) / total;
    let x_b = x_root_le + body_load::body_load_cp(t, beta(mach.min(SUBSONIC_LIMIT)));
    (
        x_fin + w_mach * share * (x_b - x_fin),
        x_fin + w_mach * w_alpha * share * (x_b - x_fin),
    )
}

/// Pressure-drag model of one body component.
fn body_drag(b: &BodySegment) -> BodyDrag {
    let (a0, a1) = b.areas();
    match (b.kind, b.shape) {
        (BodyKind::Tube, _) | (_, None) => BodyDrag::None,
        (_, Some((shape, param))) if b.r1 > b.r0 => {
            // Nose, or shoulder treated as a nose of base radius r_1 − r_0 (A.7, PD-03).
            let dr = b.r1 - b.r0;
            let h = (b.length * 1e-6).max(1e-12);
            let slope = (b.radius(b.length) - b.radius(b.length - h)) / h;
            BodyDrag::Forebody {
                shape,
                param,
                fineness: if dr > 0.0 { b.length / (2.0 * dr) } else { 0.0 },
                joint: slope.max(0.0).atan(),
                area: a1 - a0,
            }
        }
        (_, Some(_)) if b.r1 < b.r0 => BodyDrag::Boattail { area: a0 - a1 },
        _ => BodyDrag::None,
    }
}

/// Abrupt radius changes between consecutive body components, plus a blunt
/// front when the first component does not start at a point.
fn steps(bodies: &[BodyTerm]) -> Vec<Step> {
    let mut out = Vec::new();
    let mut prev_r = 0.0;
    for b in bodies {
        let (r0, id) = (b.body.r0, b.body.id.clone());
        let da = PI * (r0 * r0 - prev_r * prev_r);
        if da > 1e-15 {
            out.push(Step::Up { id, area: da });
        } else if da < -1e-15 {
            out.push(Step::Down { id, area: -da });
        }
        prev_r = b.body.r1;
    }
    out
}

/// Volume V_b and volume centroid of the outer body (`None` when the volume
/// is zero), for the linear pitch damping's volume term and the default
/// damping reference point.
fn body_volume_and_centroid(bodies: &[BodyTerm]) -> (f64, Option<f64>) {
    let (mut v, mut m) = (0.0, 0.0);
    for b in bodies {
        let r = |x: f64| b.body.radius(x);
        let (vol, _, _) = profile_integrals(r, b.body.length);
        let (mom, _, _) = profile_integrals(|x| r(x) * x.max(0.0).sqrt(), b.body.length);
        // ∫π r² x dx via the substitution r·sqrt(x) in the volume integral.
        v += vol;
        m += mom + vol * b.body.x_fore;
    }
    (v, (v > 0.0).then(|| m / v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{case_model, close};

    fn state(mach: f64) -> AeroState {
        AeroState {
            mach,
            speed: mach * A0,
            alpha: 0.0,
            roll_rate: 0.0,
            pitch_rate: 0.0,
            kinematic_viscosity: NU0,
            thrusting: false,
        }
    }

    fn case1() -> AeroModel {
        let m = case_model("case1");
        AeroModel::new(&m, &rw_geom::build(&m), &AeroOptions::default())
    }

    #[test]
    fn volume_centroid_of_a_cylinder() {
        let m = crate::testutil::model(
            vec![crate::testutil::comp(
                "t",
                None,
                "axial",
                [0.0, 1.0],
                None,
                serde_json::json!({ "type": "body_tube", "length": 1.0, "od": 0.1, "id": 0.0 }),
            )],
            0.1,
        );
        let am = AeroModel::new(&m, &rw_geom::build(&m), &AeroOptions::default());
        assert!(close(am.reference_cg(), 0.5, 1e-9));
    }

    /// Case 1 with its fin cross-section replaced.
    fn case1_with_section(section: &str) -> AeroModel {
        let mut v = serde_json::to_value(case_model("case1")).expect("model json");
        let fins = v["components"]
            .as_array_mut()
            .expect("components")
            .iter_mut()
            .find(|c| c["id"] == "fins")
            .expect("fins");
        fins["shape"]["cross_section"] = serde_json::json!(section);
        let m: EvaluatedModel = serde_json::from_value(v).expect("model");
        AeroModel::new(&m, &rw_geom::build(&m), &AeroOptions::default())
    }

    #[test]
    fn wedge_section_changes_supersonic_lift_roll_and_fin_pressure_only() {
        let (square, wedge) = (case1_with_section("square"), case1_with_section("wedge"));
        let x_cg = 0.25;
        let spin = |mach: f64| AeroState {
            roll_rate: 2.0,
            ..state(mach)
        };
        // Subsonic: the same lift, CP and roll damping to the last bit; the
        // wedge has no leading-edge pressure drag and the same base drag.
        let (a, b) = (
            square.eval_with_cg(&spin(0.5), x_cg),
            wedge.eval_with_cg(&spin(0.5), x_cg),
        );
        assert_eq!(a.cn_alpha.to_bits(), b.cn_alpha.to_bits());
        assert_eq!(a.cp.to_bits(), b.cp.to_bits());
        assert_eq!(a.cl_damping.to_bits(), b.cl_damping.to_bits());
        let fin_pressure = |am: &AeroModel, mach: f64| -> f64 {
            am.drag_terms(&state(mach))
                .iter()
                .filter(|t| t.id == "fins" && t.kind == DragKind::Pressure)
                .map(|t| t.cd)
                .sum()
        };
        // 3 fins, t = 2 mm, s = 30 mm on A_ref = π 0.025²/4.
        let ratio = 3.0 * 0.002 * 0.03 / (PI * 0.025 * 0.025 / 4.0);
        assert!(close(
            fin_pressure(&wedge, 0.5),
            ratio * base_cd(0.5),
            1e-12
        ));
        // The square edge's stagnation drag is swept by cos²Γ_L,
        // tan Γ_L = 25.4/30; the wedge has no such term below M 0.9.
        let cos2 = 1.0 / (1.0 + (0.0254_f64 / 0.03).powi(2));
        assert!(close(
            fin_pressure(&square, 0.5) - fin_pressure(&wedge, 0.5),
            ratio * stagnation_cd(0.5) * cos2,
            1e-9
        ));
        // M 2: wedge fins lift more by (flat + 4 C_2 δ + 6 K_3 δ²)/flat at
        // δ = atan(0.002/(2·0.0508)); the fin CP station is unchanged.
        let (a, b) = (
            square.eval_with_cg(&spin(2.0), x_cg),
            wedge.eval_with_cg(&spin(2.0), x_cg),
        );
        let fin = |c: &AeroCoeffs| {
            c.components
                .iter()
                .find(|k| k.id == "fins")
                .unwrap()
                .clone()
        };
        let delta = (0.002_f64 / (2.0 * 0.0508)).atan();
        let factor =
            1.0 + mach::wedge_strip_secant(2.0, delta) / mach::flat_plate_strip_secant(2.0, 0.0);
        assert!(close(fin(&b).cn_alpha / fin(&a).cn_alpha, factor, 1e-9));
        assert_eq!(fin(&a).cp.to_bits(), fin(&b).cp.to_bits());
        assert!(b.cl_damping > a.cl_damping);
        assert!(close(b.cl_damping / a.cl_damping, factor, 1e-3));
        // Fin pressure drag: forebody C_P(δ) plus the full base drag.
        assert!(close(
            fin_pressure(&wedge, 2.0),
            ratio * (mach::compression_cp(2.0, delta) + base_cd(2.0)),
            1e-9
        ));
    }

    #[test]
    fn breakdown_sums_and_alpha_scaling() {
        let am = case1();
        let c = am.eval(&state(0.3));
        let d = c.drag;
        assert!(close(
            d.total,
            d.friction + d.pressure + d.base + d.parasitic,
            1e-12
        ));
        assert_eq!(c.cd, d.total);
        let mut s = state(0.3);
        s.alpha = 17f64.to_radians();
        assert!(close(am.eval(&s).cd, 1.3 * c.cd, 1e-9));
        // Power-off-only base drag disappears while thrusting.
        s = state(0.3);
        s.thrusting = true;
        let am_off = AeroModel::new(
            &case_model("case1"),
            &rw_geom::build(&case_model("case1")),
            &AeroOptions {
                static_mach: 0.3,
                base_drag_power_off_only: true,
            },
        );
        assert_eq!(am_off.eval(&s).drag.base, 0.0);
        // Default (niskanen-2009 sec 3.4.5): the motor exhaust area is
        // removed from the base area while thrusting.
        let b = am.eval(&s).drag.base;
        let a_mount = PI * 0.009 * 0.009;
        let a_base = PI * 0.0125 * 0.0125;
        assert!(close(b, (a_base - a_mount) / a_base * base_cd(0.3), 1e-9));
    }

    #[test]
    fn normal_force_at_alpha() {
        let am = case1();
        let mut s = state(0.3);
        let c0 = am.eval(&s);
        s.alpha = 0.05;
        let c = am.eval(&s);
        assert!(close(c.cn, c.cn_alpha * 0.05, 1e-12));
        // Body lift adds normal force; it acts near mid-body, pulling the CP forward.
        assert!(c.cn_alpha > c0.cn_alpha * 0.99);
        assert!(c.cp < c0.cp);
        assert_eq!(c.components.len(), 3);
    }

    #[test]
    fn carried_load_is_c1_across_the_carryover_window() {
        // K_B(T) and the carried-load CP change form at the two ends of the
        // carry-over window; total C_Nα and CP stay C¹ there.
        let am = case1();
        let (m_lo, m_hi) = am.fins[0].carry.as_ref().expect("planar fins").window();
        assert!(m_lo >= 1.0 && m_hi >= mach::SUPERSONIC_LIMIT);
        let h = 1e-4;
        for m in [m_lo, m_hi] {
            let at = |m: f64| {
                let c = am.eval(&state(m));
                [c.cn_alpha, c.cp]
            };
            let (lo, mid, hi) = (at(m - h), at(m), at(m + h));
            for i in 0..2 {
                let value = (hi[i] - lo[i]).abs() / mid[i].abs();
                let slope = ((hi[i] - mid[i]) - (mid[i] - lo[i])).abs() / (h * mid[i].abs());
                assert!(
                    value < 1e-3 && slope < 1e-2,
                    "M={m} [{i}]: {value:e} {slope:e}"
                );
            }
        }
        // Up to M 0.9 the fin-set CP is the subsonic path, unchanged.
        let f = &am.fins[0];
        for m in [0.3, 0.9] {
            let old = match &f.body_load {
                Some(t) => fin_body_cp(t, fin_cp(f, m), f.fins.x_root_le, m, 0.02),
                None => {
                    let x = fin_cp(f, m);
                    (x, x)
                }
            };
            assert_eq!(fin_set_cp(f, m, 0.02), old);
        }
    }

    #[test]
    fn afterbody_length_follows_the_tube_run() {
        let am = case1();
        let end = am
            .bodies
            .last()
            .map(|b| b.body.x_fore + b.body.length)
            .unwrap();
        let r = am.fins[0].fins.r_t;
        assert!((tube_run_aft(&am.bodies, end - 0.01, r) - 0.01).abs() < 1e-9);
        assert_eq!(tube_run_aft(&am.bodies, end, r), 0.0);
        assert_eq!(tube_run_aft(&am.bodies, end - 0.01, 2.0 * r), 0.0);
    }

    #[test]
    fn damping_signs_and_scaling() {
        let am = case1();
        let mut s = state(0.3);
        s.pitch_rate = 2.0;
        s.roll_rate = 10.0;
        let c = am.eval_with_cg(&s, 0.25);
        assert!(c.cm_damping > 0.0 && c.cl_damping > 0.0);
        assert_eq!(c.cl_forcing, 0.0);
        // At small rates the linear term dominates: doubling the rate doubles
        // the damping. Niskanen's quadratic crossflow term is what is left
        // (2.8e-6 of the linear one at 1e-3 rad/s here, proportional to ω).
        s.pitch_rate = 1e-4;
        let c1 = am.eval_with_cg(&s, 0.25);
        s.pitch_rate = 2e-4;
        let c2 = am.eval_with_cg(&s, 0.25);
        assert!(close(c2.cm_damping, 2.0 * c1.cm_damping, 1e-6));
        // The sign of the rate does not change the magnitude.
        s.pitch_rate = -1e-4;
        assert_eq!(am.eval_with_cg(&s, 0.25).cm_damping, c1.cm_damping);
        // Above the linear part the remainder is quadratic: ×4 from 2 to 4 rad/s.
        let lin = |w: f64| c1.cm_damping * w / 1e-4;
        s.pitch_rate = 4.0;
        let c4 = am.eval_with_cg(&s, 0.25);
        let (r2, r4) = (c.cm_damping - lin(2.0), c4.cm_damping - lin(4.0));
        assert!(r2 > 0.0 && close(r4, 4.0 * r2, 1e-3), "{r2} {r4}");
        let st = am.static_coeffs();
        assert_eq!(st.cm_damping, 0.0);
        assert!(st.cn_alpha > 2.0);
    }

    #[test]
    fn linear_pitch_damping_is_independent_of_alpha() {
        // The linear damping uses zero-α fin CPs (no 10–20° fade kink), so
        // cm_damping is identical across α both subsonically and supersonically.
        let am = case1();
        for mach in [0.3, 2.0] {
            let mut s = state(mach);
            s.pitch_rate = 1e-3;
            let c0 = am.eval_with_cg(&s, 0.25).cm_damping;
            for deg in [5.0_f64, 15.0, 25.0] {
                s.alpha = deg.to_radians();
                assert_eq!(
                    am.eval_with_cg(&s, 0.25).cm_damping.to_bits(),
                    c0.to_bits(),
                    "M={mach} α={deg}°"
                );
            }
        }
    }

    #[test]
    fn linear_pitch_damping_boattail_slender_body_limit() {
        // Nose + long cylinder + boattail: the boattail's negative C_Nα row
        // and the slender-body volume term cancel to Sacks'
        // 4 (S_b / S) ((L − x_cg)/d)² per qd/2V.
        let d = 0.04;
        let d_base = 0.02;
        let (l_nose, l_tube, l_tail) = (0.08, 0.80, 0.06);
        let l_tot = l_nose + l_tube + l_tail;
        let m = crate::testutil::model(
            vec![
                crate::testutil::comp(
                    "nose",
                    None,
                    "axial",
                    [0.0, l_nose],
                    None,
                    serde_json::json!({
                        "type": "nose_cone", "shape": "conical", "shape_param": 0.0,
                        "length": l_nose, "od": d, "thickness": 0.002,
                        "shoulder": { "length": 0.0, "od": 0.0, "thickness": 0.0, "capped": false }
                    }),
                ),
                crate::testutil::comp(
                    "body",
                    None,
                    "axial",
                    [l_nose, l_nose + l_tube],
                    None,
                    serde_json::json!({
                        "type": "body_tube", "length": l_tube, "od": d, "id": d - 0.002
                    }),
                ),
                crate::testutil::comp(
                    "tail",
                    None,
                    "axial",
                    [l_nose + l_tube, l_tot],
                    None,
                    serde_json::json!({
                        "type": "transition", "shape": "conical", "shape_param": 0.0,
                        "length": l_tail, "fore_od": d, "aft_od": d_base, "thickness": 0.002,
                        "fore_shoulder": { "length": 0.0, "od": 0.0, "thickness": 0.0, "capped": false },
                        "aft_shoulder": { "length": 0.0, "od": 0.0, "thickness": 0.0, "capped": false }
                    }),
                ),
            ],
            d,
        );
        let am = AeroModel::new(&m, &rw_geom::build(&m), &AeroOptions::default());
        let mut s = state(0.3);
        let q = 1e-4;
        s.pitch_rate = q;
        let sb_over_s = (d_base / d).powi(2);
        for x_cg in [0.35, 0.50, 0.65] {
            let c = am.eval_with_cg(&s, x_cg);
            let got = c.cm_damping / (q * d / (2.0 * s.speed));
            let sacks = 4.0 * sb_over_s * ((l_tot - x_cg) / d).powi(2);
            // Point-CP variance on the short cone nose and boattail is < 1%.
            assert!(
                close(got, sacks, 0.015),
                "x_cg={x_cg}: got {got:.3} vs Sacks {sacks:.3}"
            );
        }
    }

    #[test]
    fn linear_pitch_damping_propagates_nan_and_floors_negative_bracket() {
        let am = case1();
        let mut s = state(0.3);
        s.pitch_rate = 1e-3;
        assert!(am.eval_with_cg(&s, f64::NAN).cm_damping.is_nan());

        // Long conical nose + short closing boattail (S_b = 0): the exact
        // slender-body bracket is 0, while the point-CP discretization makes
        // `rows + volume < 0`, exercising the zero floor on the linear term.
        let d = 0.05;
        let m = crate::testutil::model(
            vec![
                crate::testutil::comp(
                    "nose",
                    None,
                    "axial",
                    [0.0, 1.0],
                    None,
                    serde_json::json!({
                        "type": "nose_cone", "shape": "conical", "shape_param": 0.0,
                        "length": 1.0, "od": d, "thickness": 0.002,
                        "shoulder": { "length": 0.0, "od": 0.0, "thickness": 0.0, "capped": false }
                    }),
                ),
                crate::testutil::comp(
                    "tail",
                    None,
                    "axial",
                    [1.0, 1.05],
                    None,
                    serde_json::json!({
                        "type": "transition", "shape": "conical", "shape_param": 0.0,
                        "length": 0.05, "fore_od": d, "aft_od": 0.0, "thickness": 0.002,
                        "fore_shoulder": { "length": 0.0, "od": 0.0, "thickness": 0.0, "capped": false },
                        "aft_shoulder": { "length": 0.0, "od": 0.0, "thickness": 0.0, "capped": false }
                    }),
                ),
            ],
            d,
        );
        let closed = AeroModel::new(&m, &rw_geom::build(&m), &AeroOptions::default());
        let x_cg = 1.05;
        let mut s1 = state(0.3);
        s1.pitch_rate = 1e-2;
        let c1 = closed.eval_with_cg(&s1, x_cg).cm_damping;
        let mut s2 = state(0.3);
        s2.pitch_rate = 2e-2;
        let c2 = closed.eval_with_cg(&s2, x_cg).cm_damping;
        // With the linear bracket floored to 0, only the quadratic crossflow
        // term remains, so doubling pitch_rate quadruples cm_damping.
        assert!(c1 > 0.0 && close(c2, 4.0 * c1, 1e-9), "{c1:e} {c2:e}");
    }
}

#[cfg(test)]
mod cluster {
    use super::*;
    use crate::testutil::{close, comp, model};
    use serde_json::json;

    #[test]
    fn clustered_mounts_remove_every_exhaust_from_the_base() {
        let mut mount = comp(
            "mmt",
            Some("body"),
            "inner",
            [0.42, 0.5],
            None,
            json!({
                "type": "inner_tube", "length": 0.08, "od": 0.019, "id": 0.018,
                "motor_mount": true, "overhang": 0.0
            }),
        );
        mount["instances"] = json!([
            { "index": 0, "offset": [0.0, 0.0, 0.0], "roll": 0.0 },
            { "index": 1, "offset": [0.0, 0.0, 0.0], "roll": 2.0943951023931953 },
            { "index": 2, "offset": [0.0, 0.0, 0.0], "roll": 4.1887902047863905 }
        ]);
        mount["radial"] = json!(0.012);
        let m = model(
            vec![
                comp(
                    "body",
                    None,
                    "axial",
                    [0.0, 0.5],
                    None,
                    json!({ "type": "body_tube", "length": 0.5, "od": 0.05, "id": 0.048 }),
                ),
                mount,
            ],
            0.05,
        );
        let g = rw_geom::build(&m);
        assert_eq!(g.components[1].instances.len(), 3);
        let am = AeroModel::new(&m, &g, &AeroOptions::default());
        let s = AeroState {
            mach: 0.3,
            speed: 0.3 * A0,
            alpha: 0.0,
            roll_rate: 0.0,
            pitch_rate: 0.0,
            kinematic_viscosity: NU0,
            thrusting: true,
        };
        let (a_base, a_mount) = (PI * 0.025 * 0.025, PI * 0.009 * 0.009);
        let want = (a_base - 3.0 * a_mount) / a_base * base_cd(0.3);
        assert!(close(am.eval(&s).drag.base, want, 1e-9));
    }
}

#[cfg(test)]
mod cd_override {
    use super::*;
    use crate::testutil::{case_model, close};

    fn state(mach: f64) -> AeroState {
        AeroState {
            mach,
            speed: mach * A0,
            alpha: 0.0,
            roll_rate: 0.0,
            pitch_rate: 0.0,
            kinematic_viscosity: NU0,
            thrusting: false,
        }
    }

    fn with_override(id: &str, cd: f64, subtree: bool) -> AeroModel {
        let mut m = case_model("case1");
        let c = m.components.iter_mut().find(|c| c.id == id).unwrap();
        c.overrides = Some(rw_model::EvalOverride {
            mass: None,
            cg: None,
            cd: Some(cd),
            subtree,
        });
        AeroModel::new(&m, &rw_geom::build(&m), &AeroOptions::default())
    }

    fn cd_of(terms: &[DragTerm], id: &str) -> f64 {
        terms.iter().filter(|t| t.id == id).map(|t| t.cd).sum()
    }

    #[test]
    fn component_override_replaces_only_its_own_terms() {
        let base = AeroModel::new(
            &case_model("case1"),
            &rw_geom::build(&case_model("case1")),
            &AeroOptions::default(),
        );
        let am = with_override("fins", 0.2, false);
        for mach in [0.1, 0.3, 0.8] {
            let t0 = base.drag_terms(&state(mach));
            let t = am.drag_terms(&state(mach));
            assert!(close(cd_of(&t, "fins"), 0.2, 1e-12));
            for id in ["nose", "body", "lug"] {
                assert!(close(cd_of(&t, id), cd_of(&t0, id), 1e-12), "{id}");
            }
            let want = base.eval(&state(mach)).cd - cd_of(&t0, "fins") + 0.2;
            assert!(close(am.eval(&state(mach)).cd, want, 1e-12));
        }
    }

    #[test]
    fn subtree_override_replaces_the_component_and_its_children() {
        let am = with_override("body", 2.0, true);
        let t = am.drag_terms(&state(0.3));
        // body, lug and fins (children of body) collapse into the override.
        assert!(close(cd_of(&t, "body"), 2.0, 1e-12));
        assert_eq!(cd_of(&t, "lug"), 0.0);
        assert_eq!(cd_of(&t, "fins"), 0.0);
        assert!(cd_of(&t, "nose") > 0.0);
        let c = am.eval(&state(0.3));
        assert!(close(c.cd, 2.0 + cd_of(&t, "nose"), 1e-12));
        // The axial factor f_A(α) still scales the overridden total.
        let mut s = state(0.3);
        s.alpha = 17f64.to_radians();
        assert!(close(am.eval(&s).cd, 1.3 * c.cd, 1e-9));
    }

    #[test]
    fn outer_subtree_override_wins_over_a_nested_one() {
        let mut m = case_model("case1");
        for (id, cd, subtree) in [("fins", 5.0, false), ("body", 1.0, true)] {
            let c = m.components.iter_mut().find(|c| c.id == id).unwrap();
            c.overrides = Some(rw_model::EvalOverride {
                mass: None,
                cg: None,
                cd: Some(cd),
                subtree,
            });
        }
        let am = AeroModel::new(&m, &rw_geom::build(&m), &AeroOptions::default());
        let t = am.drag_terms(&state(0.3));
        assert!(close(cd_of(&t, "body"), 1.0, 1e-12));
        assert_eq!(cd_of(&t, "fins"), 0.0);
    }

    #[test]
    fn pointed_canted_wedge_fin_is_finite_and_lifts_above_flat_plate() {
        let mut wedge = case_model("case1");
        let mut flat = case_model("case1");
        for (m, sec) in [
            (&mut wedge, rw_model::FinCrossSection::Wedge),
            (&mut flat, rw_model::FinCrossSection::Square),
        ] {
            for c in &mut m.components {
                if let rw_model::EvalShape::TrapezoidalFinSet {
                    tip_chord, fins, ..
                } = &mut c.shape
                {
                    *tip_chord = 0.0;
                    fins.cant = 2f64.to_radians();
                    fins.cross_section = sec;
                }
            }
        }
        let aw = AeroModel::new(&wedge, &rw_geom::build(&wedge), &AeroOptions::default());
        let af = AeroModel::new(&flat, &rw_geom::build(&flat), &AeroOptions::default());
        for mach in [0.5, 1.2, 2.0] {
            let mut s = state(mach);
            s.roll_rate = 3.0;
            let cw = aw.eval(&s);
            let cf = af.eval(&s);
            assert!(cw.cn_alpha.is_finite() && cw.cd.is_finite());
            assert!(cw.cl_forcing.is_finite() && cw.cl_damping.is_finite());
            if mach > 1.0 {
                assert!(cw.cn_alpha > cf.cn_alpha, "M={mach}");
                assert!(cw.cl_forcing.abs() > cf.cl_forcing.abs(), "M={mach}");
                assert!(cw.cl_damping > cf.cl_damping, "M={mach}");
            } else {
                assert!(close(cw.cn_alpha, cf.cn_alpha, 1e-12));
            }
        }
    }
}
