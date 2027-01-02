//! Each solid feature of the document as one feature of the kernel's.
//!
//! Everything is worked out to numbers and positions here, on the model as it
//! is just before the feature: planes, directions and depths never lean on
//! what the kernel would take when a field is left out or read from an older
//! file. Every option of the kernel's features is therefore written out, so
//! that a new one upstream stops the build until somebody decides on it.

use std::collections::BTreeMap;

use rw_part::document::{Feature, FeatureKind as Kind, Pick, RefKind, Reference};
use solidcraft_doc as kdoc;
use solidcraft_doc::construct::GeoRef;
use solidcraft_doc::{
    AxisRef, BodyName, ChamferCorner, ChamferMeasure, CurveSide, Dir, Direction, EdgeRef, Expr,
    Extent, ExtrudeConvention, FacePick, FeatureId, FeatureKind, FilletCorner, FilletFit,
    FilletOverflow, FilletStyle, FilletTurn, HoleKind, HoleMeasure, ObjectRef, OffsetEdges,
    Operation, PatternDistance, PatternKind, PlaneRef, Position, ProfileSel, RevolveConvention,
    SidedCurve, SketchId, SketchPoints, dir_expr, point_expr,
};
use solidcraft_kernel::{self as kernel, Members, api::Plane};
use solidcraft_sketch::{PatternAlignment, Sketch};

use crate::blend::Blend;
use crate::fault::{Code, Fault, each};
use crate::finishing::{self, Proof, Sheet, Wall};
use crate::names::Copies;
use crate::place::{Frame, Line, Scene};
use crate::shaping;
use crate::sketch::P2;
use crate::typed::{self, Linked};
use crate::vector::{V3, add, cross, dot, from_vec3, len, neg, scale, sub, turned, vec3};

/// Helper features, such as the sketch under an extrusion, get numbers from
/// here up; a document's own ids stay below.
pub const HELPERS: u64 = 1 << 40;

/// How far something that goes through everything passes the model, in mm: its
/// end must not lie on a face.
pub const PAST: f64 = 1.0;

/// Reads the feature's fields, with each number already worked out and checked.
pub struct Fields<'a> {
    pub feature: &'a Feature,
    /// The kernel's number of the feature.
    pub number: u64,
    pub numbers: BTreeMap<&'static str, f64>,
}

/// What the kernel is to do for a feature.
pub struct Plan {
    /// Helpers first, each with its number.
    pub helpers: Vec<(u64, FeatureKind)>,
    pub kind: FeatureKind,
    /// The kernel's names of the only bodies it may change; empty for all.
    pub participants: Vec<String>,
    /// The edges a fillet or chamfer rounds.
    pub edges: Vec<PickedEdge>,
    /// For a pattern: how its copies count.
    pub copies: Option<Copies>,
    /// For a chamfer whose two sides differ: how far back it goes along the
    /// first face of its first edge.
    pub first_side: Option<FirstSide>,
    /// For a hole: the way it goes.
    pub drill: Option<V3>,
    /// The kernel's names of the faces it is on.
    pub faces: Vec<String>,
    /// For a loft: the document's sketches it goes through.
    pub sections: Option<Vec<String>>,
    /// For a split: the stored name of its body, and the plane.
    pub divide: Option<(String, Frame)>,
    /// Solids from outside the part that come in just before, as tools or to be
    /// placed, each with its number.
    pub imports: Vec<(u64, Linked)>,
    /// A surface it is made from.
    pub sheet: Option<Sheet>,
    /// For a wall from curves: what tells its narrow faces apart.
    pub wall: Option<Wall>,
    /// What the result has to show.
    pub proof: Option<Proof>,
    /// For a round or chamfer: what it must leave as it is.
    pub blend: Option<Blend>,
    /// For a cut through everything.
    pub through: Option<Through>,
    /// For a pattern or mirror, and for a transform: where it can put what it
    /// repeats or moves, one after the other.
    pub spread: Vec<Spread>,
    /// For a part of a turn: the kernel starts it at its end.
    pub backwards: bool,
}

/// A cut through everything as the kernel has it, a cut of a length. That is as far
/// as everything went where it was made; a copy may have farther to go.
#[derive(Clone, Copy, Debug)]
pub struct Through {
    /// Where it starts, and the way it goes.
    pub start: V3,
    pub way: V3,
    /// How far it goes behind its start, when it goes both ways.
    pub back: Option<f64>,
    pub ahead: f64,
    /// The plane of its sketch, but for where that plane is.
    pub frame: Frame,
}

/// How far from where it is something is put.
#[derive(Clone, Copy, Debug)]
pub enum Spread {
    /// At most this far.
    Along(f64),
    /// As far from this point as the original is.
    About(V3),
}

impl Through {
    /// The plane of its sketch.
    pub fn on(&self) -> Frame {
        let back = self.back.unwrap_or(0.0);
        Frame {
            origin: add(self.start, scale(self.way, -back)),
            ..self.frame
        }
    }

    pub fn length(&self) -> f64 {
        self.back.unwrap_or(0.0) + self.ahead
    }
}

/// An edge as the kernel stores one.
pub struct PickedEdge {
    pub at: V3,
    pub reference: EdgeRef,
    pub name: String,
}

/// Which way round a chamfer with two sizes must lie.
#[derive(Clone, Debug)]
pub struct FirstSide {
    /// A point on each edge, the stored name of its first face, and of its
    /// other one.
    pub edges: Vec<(V3, String, String)>,
    pub distance: f64,
}

impl Plan {
    pub fn new(kind: FeatureKind) -> Plan {
        Plan {
            helpers: Vec::new(),
            kind,
            participants: Vec::new(),
            edges: Vec::new(),
            copies: None,
            first_side: None,
            drill: None,
            faces: Vec::new(),
            sections: None,
            divide: None,
            imports: Vec::new(),
            sheet: None,
            proof: None,
            blend: None,
            through: None,
            spread: Vec::new(),
            backwards: false,
            wall: None,
        }
    }
}

impl<'a> Fields<'a> {
    pub fn number(&self, field: &str) -> f64 {
        self.numbers.get(field).copied().unwrap_or_default()
    }

    pub fn choice(&self, field: &str) -> &'static str {
        self.feature.choice(field).unwrap_or_default()
    }

    pub fn flag(&self, field: &str) -> bool {
        self.feature.flag(field)
    }

    pub fn reference(&self, field: &str) -> Result<&'a Reference, Fault> {
        let given = self.feature.reference(field);
        given.ok_or_else(|| Fault::input(format!("`{field}` is not given")))
    }

    pub fn helper(&self, n: u64) -> u64 {
        HELPERS + self.number * 256 + n
    }
}

pub fn mm(v: f64) -> Expr {
    Expr::from(format!("{v} mm"))
}

pub fn deg(v: f64) -> Expr {
    Expr::from(format!("{v} deg"))
}

pub fn plain(v: f64) -> Expr {
    Expr::from(format!("{v}"))
}

pub fn plane_ref(f: &Frame) -> PlaneRef {
    PlaneRef::Custom {
        plane: Plane {
            origin: vec3(f.origin),
            x: vec3(f.x),
            y: vec3(f.y),
        },
    }
}

pub fn direction(d: V3) -> Dir {
    Dir(vec3(d))
}

/// What the kernel does for feature `f`, or `None` when there is nothing to
/// do, as for a pattern of one.
///
/// # Errors
/// What is wrong with the feature, or everything it can no longer find.
pub fn plan(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Option<Plan>, Fault> {
    match f.feature.kind {
        Kind::Extrude => extrude(f, scene).map(Some),
        Kind::Revolve => revolve(f, scene).map(Some),
        Kind::Hole => hole(f, scene).map(Some),
        Kind::Fillet => fillet(f, scene).map(Some),
        Kind::Chamfer => chamfer(f, scene).map(Some),
        Kind::LinearPattern => linear(f, scene),
        Kind::CircularPattern => circular(f, scene),
        Kind::Mirror => mirror(f, scene),
        Kind::Boolean => boolean(f, scene).map(Some),
        Kind::Shell => shaping::shell(f, scene).map(Some),
        Kind::Sweep => shaping::sweep(f, scene).map(Some),
        Kind::Loft => shaping::loft(f, scene).map(Some),
        Kind::Split => shaping::split(f, scene).map(Some),
        Kind::Transform => shaping::transform(f, scene),
        Kind::DeleteBody => shaping::delete_body(f, scene).map(Some),
        Kind::Helix => finishing::helix(f, scene).map(Some),
        Kind::Draft => finishing::draft(f, scene).map(Some),
        Kind::VariableFillet => finishing::variable_fillet(f, scene).map(Some),
        Kind::Thicken => finishing::thicken(f, scene).map(Some),
        Kind::OffsetFace => finishing::offset_face(f, scene),
        Kind::Emboss => finishing::emboss(f, scene).map(Some),
        // A thread has more to say than its plan ([`finishing::thread`]).
        Kind::Thread | Kind::Sketch | Kind::Plane | Kind::Axis | Kind::Point | Kind::MateFrame => {
            Ok(None)
        }
    }
}

pub fn operation(name: &str) -> Operation {
    match name {
        "add" | "union" => Operation::Join,
        "remove" | "subtract" => Operation::Cut,
        "intersect" => Operation::Intersect,
        _ => Operation::NewBody,
    }
}

/// The references of a list, each once. One body has one name.
pub fn once(list: &[Reference]) -> Vec<&Reference> {
    let mut out: Vec<&Reference> = Vec::new();
    for r in list {
        if !out.iter().any(|o| o.kind == r.kind && o.name == r.name) {
            out.push(r);
        }
    }
    out
}

/// The kernel's names of the bodies in a list of references, each once.
fn bodies(list: &[Reference], scene: &Scene<'_>) -> Result<Vec<String>, Fault> {
    each(once(list), |r| Ok(scene.at(scene.body(r)?).name.clone()))
}

pub fn body_names(list: &[Reference], scene: &Scene<'_>) -> Result<Vec<BodyName>, Fault> {
    Ok(bodies(list, scene)?
        .into_iter()
        .map(BodyName::from)
        .collect())
}

/// The sketch the feature's profiles are from: the plane it lies on, what is
/// drawn, and which regions.
pub fn profiles(f: &Fields<'_>, scene: &Scene<'_>) -> Result<(Frame, Sketch, ProfileSel), Fault> {
    let p = (f.feature.profiles()).ok_or_else(|| Fault::input("`profiles` is not given"))?;
    let Some((frame, drawing)) = scene.made.drawings.get(&p.sketch) else {
        return Err(Fault::input(format!("there is no sketch `{}`", p.sketch)));
    };
    if !drawing.closed {
        let why: Vec<&str> = drawing.faults.iter().map(|f| f.message.as_str()).collect();
        let why = match why.len() {
            0 => "nothing in it goes round".to_owned(),
            _ => why.join("; "),
        };
        let what = format!("the sketch has no closed region: {why}");
        return Err(Fault::input(what));
    }
    let pick = match &p.pick {
        Pick::Material => ProfileSel::DrawnMaterialFilled,
        Pick::EveryRegion => ProfileSel::All,
        Pick::Regions(regions) => {
            let mut lost = Vec::new();
            for r in regions {
                for id in r.outer.iter().chain(r.holes.iter().flatten()) {
                    if !drawing.curves.contains_key(id) {
                        lost.push(id.clone());
                    }
                }
            }
            if let Some(first) = lost.first() {
                let r = Reference::new(RefKind::SketchCurve, format!("{}/{first}", p.sketch));
                return Err(Fault::lost(&r, "a region it bounds is used here"));
            }
            let side = |s: &str| match s {
                "inside" => CurveSide::Inside,
                "outside" => CurveSide::Outside,
                "left" => CurveSide::Left,
                _ => CurveSide::Right,
            };
            ProfileSel::Curves {
                loops: regions.iter().map(|r| r.outer.clone()).collect(),
                sides: if regions.iter().all(|r| r.sides.is_empty()) {
                    Vec::new()
                } else {
                    let sided = regions.iter().map(|r| {
                        let both = r.outer.iter().zip(&r.sides);
                        both.map(|(curve, s)| SidedCurve {
                            curve: curve.clone(),
                            side: side(s),
                        })
                        .collect()
                    });
                    sided.collect()
                },
                holes: if regions.iter().all(|r| r.holes.is_empty()) {
                    Vec::new()
                } else {
                    regions.iter().map(|r| r.holes.clone()).collect()
                },
                beside: Vec::new(),
            }
        }
    };
    Ok((*frame, drawing.sketch.clone(), pick))
}

/// The least and greatest height of the bodies above `from` along `n`.
fn reach(scene: &Scene<'_>, from: V3, n: V3) -> Result<Option<(f64, f64)>, Fault> {
    let mut out: Option<(f64, f64)> = None;
    for b in &scene.state.bodies {
        let bounds = b.body.exact_bounds().map_err(Fault::kernel)?;
        let (lo, hi) = (from_vec3(bounds.min), from_vec3(bounds.max));
        for corner in 0..8 {
            let pick = |i: usize| if corner >> i & 1 == 0 { lo[i] } else { hi[i] };
            let h = dot(sub([pick(0), pick(1), pick(2)], from), n);
            let (a, z) = out.unwrap_or((h, h));
            out = Some((a.min(h), z.max(h)));
        }
    }
    Ok(out)
}

pub fn extent(distance: f64, direction: Direction) -> Extent {
    Extent {
        distance: mm(distance),
        convention: ExtrudeConvention::TotalDistance,
        direction,
        distance2: None,
        start_offset: None,
        symmetric_offset: false,
        profile_offset: None,
        through_all: false,
        through_all_to_corner: false,
        through_all_by_direction: false,
        second_follows_first: false,
        taper: None,
        taper2: None,
        corner: None,
        to: None,
        to_offset: None,
        from: None,
        through_all2: false,
        to2: None,
        to_offset2: None,
        from_level: false,
        pick_clamped: false,
        from_curved_level: false,
        to_body_apart: false,
        picked_placements: Vec::new(),
        one_sided_direction: None,
        to_ref: None,
        from_ref: None,
        to2_ref: None,
        extend_to_face: false,
        to_snapped_face: false,
        to_guessed_end: false,
        to_next: false,
    }
}

/// How far along `d` from `start` the plane or flat face `to` is.
fn distance_to(
    to: &Reference,
    past: f64,
    start: V3,
    d: V3,
    scene: &Scene<'_>,
) -> Result<f64, Fault> {
    let end = scene.plane(to)?;
    if len(cross(end.z, d)) > 1e-7 {
        let what = "it can only go up to a face that is square to its direction";
        return Err(Fault::unsupported(what));
    }
    let far = dot(sub(end.origin, start), d) + past;
    if far <= 1e-6 {
        return Err(Fault::input(
            "the face it goes up to is not ahead of it; try the other direction",
        ));
    }
    Ok(far)
}

fn extrude(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let (frame, sketch, pick) = profiles(f, scene)?;
    let targets = body_names(f.feature.references("bodies"), scene)?;
    let back = f.flag("flip");
    let d = if back { neg(frame.z) } else { frame.z };
    let start = add(frame.origin, scale(d, f.number("start_offset")));
    let mut through = None;
    let (from, depth) = match f.choice("extent") {
        "symmetric" => {
            let depth = f.number("distance");
            (add(frame.origin, scale(frame.z, -depth / 2.0)), depth)
        }
        "through_all" => {
            if !matches!(f.choice("operation"), "remove" | "intersect") {
                let what = "only a cut or an intersection can go through all";
                return Err(Fault::input(what));
            }
            let far = reach(scene, start, d)?;
            let (near, far) = far.ok_or_else(|| Fault::input("there is no body to go through"))?;
            let both = f.flag("both_sides");
            if !both && far <= 0.0 {
                let what = "there is nothing ahead of it; try the other direction";
                return Err(Fault::input(what));
            }
            let cut = Through {
                start,
                way: d,
                back: both.then(|| PAST - near.min(0.0)),
                ahead: far.max(0.0) + PAST,
                frame,
            };
            through = Some(cut);
            (cut.on().origin, cut.length())
        }
        "up_to_face" => {
            let to = f.reference("to")?;
            (
                start,
                distance_to(to, f.number("to_offset"), start, d, scene)?,
            )
        }
        _ => (start, f.number("distance")),
    };
    let under = f.helper(0);
    let on = Frame {
        origin: from,
        ..frame
    };
    let way = if back && f.choice("extent") != "symmetric" {
        Direction::Negative
    } else {
        Direction::Positive
    };
    let mut plan = Plan::new(FeatureKind::Extrude {
        sketch: SketchId(under),
        profiles: pick,
        extent: extent(depth, way),
        operation: operation(f.choice("operation")),
        targets,
        target_features: Vec::new(),
        thin: None,
    });
    plan.helpers.push((
        under,
        FeatureKind::Sketch {
            plane: plane_ref(&on),
            sketch,
        },
    ));
    plan.through = through;
    Ok(plan)
}

fn revolve(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let (frame, sketch, pick) = profiles(f, scene)?;
    let targets = body_names(f.feature.references("bodies"), scene)?;
    let line = scene.axis(f.reference("axis")?)?;
    if dot(line.along, frame.z).abs() > 1e-7 || frame.height(line.point).abs() > 1e-6 {
        let what = "the axis does not lie in the sketch's plane";
        return Err(Fault::input(what));
    }
    // Where the turn begins and ends about the axis, in degrees from the sketch.
    let whole = f.number("angle");
    let (from, to) = match (f.choice("extent"), f.flag("flip")) {
        ("full", _) => (0.0, 360.0),
        ("symmetric", _) => (-whole / 2.0, whole / 2.0),
        (_, false) => (0.0, whole),
        (_, true) => (-whole, 0.0),
    };
    // The kernel turns the way the sketch's normal points where the region is,
    // whatever the direction of the axis. So it starts at the end it can turn
    // away from, on a sketch turned there.
    let start = if f.choice("extent") == "full" {
        0.0
    } else if turns_forward(f, scene, line)? {
        from
    } else {
        to
    };
    // What is called its start is the end at the sketch, or the first of the two
    // about the axis: changing its side or its direction leaves the names where
    // they are.
    let first = match f.choice("extent") {
        "symmetric" => from,
        _ => 0.0,
    };
    let on = turn_about(&frame, line, start);
    let under = f.helper(0);
    let mut plan = Plan::new(FeatureKind::Revolve {
        sketch: SketchId(under),
        profiles: pick,
        axis: AxisRef::Line {
            origin: point_expr(vec3(line.point)),
            dir: direction(line.along),
        },
        angle: deg(to - from),
        operation: operation(f.choice("operation")),
        targets,
        target_features: Vec::new(),
        angle2: None,
        symmetric: false,
        convention: RevolveConvention::SketchNormal,
        join_profile_arcs: true,
        join_profile_curves: true,
        to: None,
        to_ref: None,
    });
    plan.backwards = start != first;
    plan.helpers.push((
        under,
        FeatureKind::Sketch {
            plane: plane_ref(&on),
            sketch,
        },
    ));
    Ok(plan)
}

/// Whether the sketch's normal, where the region is that a revolve turns, points
/// the way things move that turn forward about the axis.
fn turns_forward(f: &Fields<'_>, scene: &Scene<'_>, axis: Line) -> Result<bool, Fault> {
    let picked = (f.feature.profiles()).ok_or_else(|| Fault::input("`profiles` is not given"))?;
    let Some((frame, drawing)) = scene.made.drawings.get(&picked.sketch) else {
        return Err(Fault::input("there is no such sketch"));
    };
    let outer: Vec<&String> = match &picked.pick {
        Pick::Regions(regions) => regions.iter().flat_map(|r| &r.outer).collect(),
        _ => (drawing.sketch.curves.iter())
            .filter(|c| !c.construction)
            .map(|c| &c.id)
            .collect(),
    };
    // A region lies on one side of its axis, so whatever of its outline is
    // farthest from the axis tells the side. Only the outline does: the middle of
    // an arc can be far on the other side.
    let mut far = 0.0_f64;
    let mut see = |p: P2| {
        let side = dot(cross(axis.along, sub(frame.at(p), axis.point)), frame.z);
        if side.abs() > far.abs() {
            far = side;
        }
    };
    for (i, c) in drawing.sketch.curves.iter().enumerate() {
        if outer.contains(&&c.id) {
            (drawing.sketch.polyline(i).into_iter()).for_each(|p| see(p.into()));
        }
    }
    Ok(far >= 0.0)
}

fn turn_about(f: &Frame, l: Line, degrees: f64) -> Frame {
    let point = |p: V3| add(l.point, turned(sub(p, l.point), l.along, degrees));
    Frame {
        origin: point(f.origin),
        x: turned(f.x, l.along, degrees),
        y: turned(f.y, l.along, degrees),
        z: turned(f.z, l.along, degrees),
    }
}

fn hole(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let participants = bodies(f.feature.references("bodies"), scene)?;
    // Both ways of placing a hole become points of a sketch the hole is square
    // to, so that every hole is named after its point.
    let (mut frame, sketch, ids, d) = if f.choice("place") == "position" {
        let at = scene.point(f.reference("at")?)?;
        let along = scene.axis(f.reference("along")?)?.along;
        let d = if f.flag("flip") { neg(along) } else { along };
        let mut sketch = Sketch::new();
        let p = sketch.add_point(crate::vector::vec2([0.0; 2]), Some("at"));
        let p = p.map_err(Fault::kernel)?;
        sketch.points[p].fixed = true;
        (Frame::facing(at, neg(d)), sketch, vec!["at".to_owned()], d)
    } else {
        let points = f.feature.references("points");
        each(points, |r| scene.sketch_point(r))?;
        let of = |r: &Reference| {
            r.name
                .split_once('/')
                .map(|(s, p)| (s.to_owned(), p.to_owned()))
        };
        let named: Vec<(String, String)> = points.iter().filter_map(of).collect();
        let Some((on, _)) = named.first() else {
            return Err(Fault::input("`points` is empty"));
        };
        if named.iter().any(|(s, _)| s != on) {
            return Err(Fault::input("the points are not all of one sketch"));
        }
        let Some((frame, drawing)) = scene.made.drawings.get(on) else {
            return Err(Fault::input(format!("there is no sketch `{on}`")));
        };
        let d = if f.flag("flip") {
            frame.z
        } else {
            neg(frame.z)
        };
        let ids = named.into_iter().map(|(_, p)| p).collect();
        (*frame, drawing.sketch.clone(), ids, d)
    };
    let first = (sketch.points.iter()).find(|p| Some(&p.id) == ids.first());
    let at = |frame: &Frame| first.map_or(frame.origin, |p| frame.at(p.pos.into()));
    if f.choice("extent") == "through_all" && f.choice("mouth") == "simple" && f.flag("both_sides")
    {
        // One way through everything, from where nothing is behind it any more.
        let behind = reach(scene, frame.origin, d)?.map_or(0.0, |(least, _)| least.min(0.0));
        frame.origin = add(frame.origin, scale(d, behind - 1.0));
    }
    let mouth = at(&frame);
    let depth = (f.choice("extent") == "blind").then(|| f.number("depth"));
    // The kernel counts a depth from the surface each hole goes in at, which need not
    // be where its point is. So it is told the plane, and works out each depth.
    let to = if f.choice("extent") == "up_to_face" {
        let to = f.reference("to")?;
        distance_to(to, 0.0, mouth, d, scene)?;
        Some(scene.plane(to)?)
    } else {
        None
    };
    let tip = match f.choice("extent") {
        "blind" if f.number("tip_angle") < 180.0 => Some(deg(f.number("tip_angle"))),
        _ => None,
    };
    let wider = |field: &str| {
        if f.number(field) > f.number("diameter") {
            Ok(mm(f.number(field)))
        } else {
            let what = "the mouth must be wider than the hole";
            Err(Fault::new(Code::Value, what))
        }
    };
    let kind = match f.choice("mouth") {
        "counterbore" => HoleKind::Counterbore {
            cb_diameter: wider("recess_diameter")?,
            cb_depth: mm(f.number("recess_depth")),
            tip_angle: tip,
            bridge: None,
        },
        "countersink" => HoleKind::Countersink {
            cs_diameter: wider("sink_diameter")?,
            cs_angle: deg(f.number("sink_angle")),
            tip_angle: tip,
            head_clearance: None,
        },
        _ => tip.map_or(HoleKind::Simple, |tip_angle| HoleKind::Drilled {
            tip_angle,
        }),
    };
    let under = f.helper(0);
    let mut plan = Plan::new(FeatureKind::Hole {
        position: FacePick(vec3(mouth)),
        at: None,
        direction: dir_expr(vec3(d)),
        from_position: false,
        position_in_component: false,
        diameter: mm(f.number("diameter")),
        depth: depth.map(mm),
        hole: kind,
        points: Some(SketchPoints {
            sketch: SketchId(under),
            ids,
            // Set by the builder, which can ask the kernel which way it would
            // drill once the sketch is there.
            flip: false,
            single: false,
            onto_face: false,
            legacy_face_roles: false,
        }),
        thread: None,
        auto_thread_diameter: false,
        saved_drill_for: None,
        thread_depth: None,
        hand: kdoc::thread_forms::ThreadHand::default(),
        thread_class: None,
        modeled: false,
        ease_out: None,
        face_as_drawn: false,
        half_turn_flanks: false,
        drilled_then_sized: false,
        to: to.map(|to| FacePick(vec3(to.origin))),
        to_ref: to.map(|to| {
            ObjectRef(GeoRef::Plane {
                plane: plane_ref(&to),
            })
        }),
        references: Vec::new(),
        old_surface_start: false,
        mirror_outward: false,
        measure_from: HoleMeasure::EntryFace,
        hardware: None,
        far: None,
        clearance: None,
        allowance: None,
    });
    plan.helpers.push((
        under,
        FeatureKind::Sketch {
            plane: plane_ref(&frame),
            sketch,
        },
    ));
    plan.participants = participants;
    plan.drill = Some(d);
    Ok(plan)
}

/// The edges a fillet or chamfer is on, each once, in the order of the list.
pub fn edges(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Vec<(usize, usize)>, Fault> {
    let found = each(f.feature.references("edges"), |r| {
        if r.kind != RefKind::Face {
            return Ok(vec![scene.edge(r)?]);
        }
        let (b, face) = scene.face(r)?;
        let named = &scene.index.bodies[b].edges;
        let around = kernel::face_edge_indices(&scene.at(b).body, face);
        Ok(around
            .into_iter()
            .filter(|e| named.get(*e).is_some_and(Option::is_some))
            .map(|e| (b, e))
            .collect())
    })?;
    let mut out: Vec<(usize, usize)> = Vec::new();
    for spot in found.into_iter().flatten() {
        if !out.contains(&spot) {
            out.push(spot);
        }
    }
    Ok(out)
}

pub fn picked(spots: &[(usize, usize)], scene: &Scene<'_>) -> Result<Vec<PickedEdge>, Fault> {
    let mut out = Vec::new();
    for (b, e) in spots {
        let at = kernel::edge_middle(&scene.at(*b).body, *e).map_err(Fault::kernel)?;
        let at = at.ok_or_else(|| Fault::kernel("an edge has no middle"))?;
        let body = Some(BodyName::from(scene.at(*b).name.clone()));
        let refs = kdoc::edge_refs(scene.state, &body, &[at]);
        let names = kdoc::edge_names_for(scene.state, &body, &[at]);
        let (Some(reference), Some(name)) = (refs.into_iter().next(), names.into_iter().next())
        else {
            return Err(Fault::kernel("an edge cannot be picked"));
        };
        out.push(PickedEdge {
            at: from_vec3(at),
            reference,
            name,
        });
    }
    Ok(out)
}

/// The body all the edges are on. A split leaves edges in two bodies that the
/// kernel calls the same, and it needs to be told which body is meant.
pub fn only_body(spots: &[(usize, usize)], scene: &Scene<'_>) -> Option<BodyName> {
    let (first, _) = spots.first()?;
    let one = spots.iter().all(|(b, _)| b == first);
    one.then(|| BodyName::from(scene.at(*first).name.clone()))
}

pub fn overflow(f: &Fields<'_>) -> FilletOverflow {
    match f.choice("overflow") {
        "roll_past" => FilletOverflow::RollPast,
        _ => FilletOverflow::KeepEdges,
    }
}

fn fillet(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let spots = edges(f, scene)?;
    let edges = picked(&spots, scene)?;
    let mut plan = Plan::new(FeatureKind::Fillet {
        faces: Vec::new(),
        edges: edges.iter().map(|e| Position(vec3(e.at))).collect(),
        radius: mm(f.number("radius")),
        body: only_body(&spots, scene),
        style: FilletStyle::Constant,
        fit: FilletFit::Exact,
        corner: FilletCorner::Rolling,
        setbacks: Vec::new(),
        turn: FilletTurn::Auto,
        tangent_chain: f.flag("tangent_chain"),
        edge_radii: Vec::new(),
        overflow: overflow(f),
        saved_radii: Vec::new(),
    });
    plan.edges = edges;
    plan.blend = Some(blend(f, spots, f.number("radius"), "fillet"));
    Ok(plan)
}

pub fn blend(f: &Fields<'_>, spots: Vec<(usize, usize)>, size: f64, what: &'static str) -> Blend {
    Blend {
        spots,
        chain: f.flag("tangent_chain"),
        keep: f.choice("overflow") != "roll_past",
        size,
        what,
        cuts: None,
    }
}

fn chamfer(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let spots = edges(f, scene)?;
    let edges = picked(&spots, scene)?;
    let size = f.choice("size");
    let mut plan = Plan::new(FeatureKind::Chamfer {
        edges: edges.iter().map(|e| Position(vec3(e.at))).collect(),
        distance: mm(f.number("distance")),
        distance2: (size == "two_distances").then(|| mm(f.number("second_distance"))),
        angle: (size == "distance_angle").then(|| deg(f.number("angle"))),
        flip: false,
        body: only_body(&spots, scene),
        tangent_chain: f.flag("tangent_chain"),
        measure: ChamferMeasure::Exact,
        corner: ChamferCorner::Mitre,
        overflow: overflow(f),
    });
    if size != "distance" {
        // The first face is the first in the edge's name, which lists its two
        // faces in order: the only order an edge has that a change of size
        // cannot turn round.
        let mut sided = Vec::new();
        for ((b, e), picked) in spots.iter().zip(&edges) {
            let named = &scene.index.bodies[*b];
            let Some(Some(edge)) = named.edges.get(*e) else {
                continue;
            };
            let mut faces = edge.faces.map(|i| named.faces[i].text.clone());
            faces.sort();
            let [mut first, mut other] = faces;
            if f.flag("flip") {
                std::mem::swap(&mut first, &mut other);
            }
            sided.push((picked.at, first, other));
        }
        plan.first_side = Some(FirstSide {
            edges: sided,
            distance: f.number("distance"),
        });
    }
    plan.edges = edges;
    let sides = f.number("distance").max(f.number("second_distance"));
    let second = match size {
        "two_distances" => Some(f.number("second_distance")),
        "distance_angle" => None,
        _ => Some(f.number("distance")),
    };
    plan.blend = Some(Blend {
        cuts: Some([Some(f.number("distance")), second]),
        ..blend(f, spots, sides, "chamfer")
    });
    Ok(plan)
}

/// What a pattern or mirror repeats.
struct Repeated {
    features: Vec<FeatureId>,
    bodies: Vec<BodyName>,
    join: bool,
}

/// `None` when everything it would repeat left nothing in the model.
fn repeated(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Option<Repeated>, Fault> {
    if f.choice("of") == "bodies" {
        return Ok(Some(Repeated {
            features: Vec::new(),
            bodies: body_names(f.feature.references("bodies"), scene)?,
            join: f.flag("join"),
        }));
    }
    let mut features = Vec::new();
    for r in f.feature.references("features") {
        let n = feature_number(&r.name)
            .ok_or_else(|| Fault::input(format!("`{}` is not a feature", r.name)))?;
        if scene.made.no_solid(&r.name) {
            let what = format!("`{}` makes no solid that could be repeated", r.name);
            return Err(Fault::input(what));
        }
        // The kernel has never heard of it.
        if !scene.made.idle.contains(&r.name) {
            features.push(FeatureId(n));
        }
    }
    Ok((!features.is_empty()).then(|| Repeated {
        features,
        bodies: Vec::new(),
        join: false,
    }))
}

/// The number in a feature's id, which is the kernel's number for it.
pub fn feature_number(id: &str) -> Option<u64> {
    let digits = id.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let n: u64 = digits.parse().ok()?;
    (n > 0 && n < 1 << 30).then_some(n)
}

/// How many there are along one direction, and from each to the next.
fn steps(f: &Fields<'_>, count: &str, is: &str, spacing: &str) -> (f64, f64) {
    let n = f.number(count);
    let s = f.number(spacing);
    if f.choice(is) == "total" && n > 1.0 {
        (n, s / (n - 1.0))
    } else {
        (n, s)
    }
}

fn pattern(what: Repeated, pattern: PatternKind) -> Plan {
    Plan::new(FeatureKind::Pattern {
        body_name_template: None,
        body_name_start: None,
        features: what.features,
        pattern,
        faces: Vec::new(),
        faces_body: None,
        bodies: what.bodies,
        placements: Vec::new(),
        components: Vec::new(),
        occurrences: Vec::new(),
        seeds: Vec::new(),
        join: what.join,
        blend_copies_together: true,
    })
}

fn check_count(n: f64) -> Result<(), Fault> {
    if n > kdoc::MAX_PATTERN_INSTANCES as f64 {
        let what = format!("{n} copies are more than the kernel makes");
        return Err(Fault::new(Code::Value, what));
    }
    Ok(())
}

fn linear(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Option<Plan>, Fault> {
    let Some(what) = repeated(f, scene)? else {
        return Ok(None);
    };
    let way = |field: &str, flip: &str| -> Result<V3, Fault> {
        let d = scene.axis(f.reference(field)?)?.along;
        Ok(if f.flag(flip) { neg(d) } else { d })
    };
    let mut rows = vec![(
        way("direction", "flip")?,
        steps(f, "count", "spacing_is", "spacing"),
    )];
    if f.flag("second") {
        rows.push((
            way("second_direction", "second_flip")?,
            steps(f, "second_count", "second_spacing_is", "second_spacing"),
        ));
        if len(cross(rows[0].0, rows[1].0)) < 1e-6 {
            return Err(Fault::input("the two directions are the same line"));
        }
    }
    check_count(rows.iter().map(|(_, (n, _))| n).product())?;
    let two = rows.len() == 2;
    let across = rows.get(1).map_or(1.0, |(_, (n, _))| *n);
    if rows.iter().all(|(_, (n, _))| *n < 2.0) {
        return Ok(None);
    }
    // A direction with one place is no direction to the kernel. Leaving it out
    // keeps the copies' numbers what they would be with it.
    let lone = rows.iter().all(|(_, (n, _))| *n > 1.0) || !two;
    let first = if rows[0].1.0 > 1.0 { rows[0] } else { rows[1] };
    let second = (two && lone).then(|| rows[1]);
    let (d1, (n1, s1)) = first;
    let mut plan = pattern(
        what,
        PatternKind::Rectangular {
            dir1: direction(d1),
            count1: plain(n1),
            spacing1: mm(s1),
            dir2: second.map(|(d, _)| direction(d)),
            count2: second.map(|(_, (n, _))| plain(n)),
            spacing2: second.map(|(_, (_, s))| mm(s)),
            reference1: None,
            reference2: None,
            skip: Vec::new(),
            skip_members: Vec::new(),
            alignment: PatternAlignment::Right,
            alignment2: PatternAlignment::Right,
            reversed: false,
            reversed2: false,
            distance1: PatternDistance::CountSpacing,
            distance2: PatternDistance::CountSpacing,
            extent1: None,
            extent2: None,
            copy_at_end1: false,
            copy_at_end2: false,
            spacing_list1: Vec::new(),
            spacing_list2: Vec::new(),
        },
    );
    let far = rows.iter().map(|(_, (n, s))| (n - 1.0) * s).sum();
    plan.spread = vec![Spread::Along(far)];
    // Named by the document's own directions, so that a second count of one
    // names the copies as a second count of two does.
    plan.copies = Some(if two {
        Copies::Grid {
            across: across as u32,
        }
    } else {
        Copies::Row
    });
    Ok(Some(plan))
}

fn circular(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Option<Plan>, Fault> {
    let Some(what) = repeated(f, scene)? else {
        return Ok(None);
    };
    let line = scene.axis(f.reference("axis")?)?;
    let n = f.number("count");
    check_count(n)?;
    if n < 2.0 {
        return Ok(None);
    }
    if !f.flag("turn_copies") {
        let what = "copies that keep their direction are not supported yet; turn them on";
        return Err(Fault::unsupported(what));
    }
    let whole = match f.choice("spread") {
        "full" => 360.0,
        "step" => f.number("angle") * (n - 1.0),
        _ => f.number("angle"),
    };
    // Only `full` leaves out the copy that would fall on the original.
    if f.choice("spread") != "full" && whole > 360.0 - 1e-6 {
        let what = "the last copy would lie on or past the original";
        return Err(Fault::new(Code::Value, what));
    }
    let axis = if f.flag("flip") {
        neg(line.along)
    } else {
        line.along
    };
    let mut plan = pattern(
        what,
        PatternKind::Circular {
            origin: point_expr(vec3(line.point)),
            axis: direction(axis),
            count: plain(n),
            angle: deg(whole),
            alignment: PatternAlignment::Right,
            reversed: false,
            axis_ref: None,
            axis_feature: None,
            skip: Vec::new(),
            skip_members: Vec::new(),
        },
    );
    plan.copies = Some(Copies::Row);
    plan.spread = vec![Spread::About(line.point)];
    Ok(Some(plan))
}

fn mirror(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Option<Plan>, Fault> {
    let Some(what) = repeated(f, scene)? else {
        return Ok(None);
    };
    let plane = scene.plane(f.reference("plane")?)?;
    let mut plan = Plan::new(FeatureKind::Mirror {
        features: what.features,
        plane: plane_ref(&plane),
        bodies: what.bodies,
        combine: what.join,
        placements: Vec::new(),
    });
    plan.copies = Some(Copies::Row);
    plan.spread = vec![Spread::About(plane.origin)];
    Ok(Some(plan))
}

/// The solids of everything in `list` that is no body of this part, as what comes
/// in just before the feature.
pub fn brought_in(
    f: &Fields<'_>,
    list: &[Reference],
    scene: &Scene<'_>,
) -> Result<Vec<(u64, Linked)>, Fault> {
    let mut out = Vec::new();
    for r in once(list).into_iter().filter(|r| r.kind != RefKind::Body) {
        let sent = scene.components.map(|c| c.of(r));
        let solids = sent.unwrap_or_else(|| Err(Fault::lost(r, "its shape was not sent")))?;
        if out.len() + solids.len() > 255 {
            return Err(Fault::input("more than 255 solids from outside at once"));
        }
        for l in solids.iter() {
            let n = f.helper(out.len() as u64);
            out.push((n, typed::linked(l, &r.name, &format!("{}/", r.name))?));
        }
    }
    Ok(out)
}

fn boolean(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let given = f.feature.references("tools");
    let target = scene.body(f.reference("target")?)?;
    let tools: Vec<_> = given
        .iter()
        .filter(|r| r.kind == RefKind::Body)
        .cloned()
        .collect();
    if f.flag("keep_tools") && !tools.is_empty() && tools.len() != given.len() {
        let what = "a component or another part is never kept as a body; combine the bodies to keep by themselves";
        return Err(Fault::input(what));
    }
    let imports = brought_in(f, given, scene)?;
    let named = body_names(&tools, scene)?;
    let target = BodyName::from(scene.at(target).name.clone());
    if named.contains(&target) {
        return Err(Fault::input("the target cannot be a tool of its own"));
    }
    let mut plan = Plan::new(FeatureKind::Combine {
        target,
        tools: named,
        tool_features: Vec::new(),
        operation: operation(f.choice("operation")),
        keep_tools: f.flag("keep_tools") && imports.is_empty(),
        offset: None,
        offset_edges: OffsetEdges::Sharp,
        offset_faces: Vec::new(),
        offset_radius: None,
        placement: Vec::new(),
    });
    plan.imports = imports;
    Ok(plan)
}

/// For a chamfer with two sizes: whether it lies the wrong way round, by how
/// far its new edges are from the old ones.
///
/// # Errors
/// When it cannot be told, or when its edges differ.
pub fn lies_wrong(side: &FirstSide, scene: &Scene<'_>) -> Result<bool, Fault> {
    let mut answers = Vec::new();
    for (at, first, other) in &side.edges {
        let back = |face: &str| -> Option<f64> {
            let (b, f) = scene.index.bodies.iter().enumerate().find_map(|(b, n)| {
                let f = n.faces.iter().position(|f| f.text == face)?;
                Some((b, f))
            })?;
            let body = &scene.at(b).body;
            let around = kernel::face_edge_indices(body, f);
            let near = kernel::point_closest(vec3(*at), body, Members::Edges(&around));
            near.ok()?.map(|d| d.distance)
        };
        let (Some(a), Some(b)) = (back(first), back(other)) else {
            let what = "it cannot be told which side of the chamfer is the first";
            return Err(Fault::new(Code::NotTrusted, what));
        };
        let right = (a - side.distance).abs();
        let wrong = (b - side.distance).abs();
        answers.push(wrong < right - 1e-9);
    }
    match answers.as_slice() {
        [first, rest @ ..] if rest.iter().all(|a| a == first) => Ok(*first),
        [] => Ok(false),
        _ => {
            let what = "its edges do not all have their first face on the same side; use a chamfer for each";
            Err(Fault::input(what))
        }
    }
}
