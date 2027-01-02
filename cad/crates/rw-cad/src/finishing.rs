//! The features that lean, thicken and move faces, cut threads, put outlines on
//! a face and wind a shape around an axis. What [`crate::solids`] says of the
//! others holds here too: every option of the kernel's is written out.

use rw_part::document::{MAX_THREAD_TURNS, RefKind, Reference};
use rw_part::worker::ThreadReport;
use solidcraft_doc::{
    AxisRef, BodyName, CoilEndCut, CoilSection, EmbossFace, FacePick, FeatureKind, FilletCorner,
    FilletFit, FilletStyle, FilletTurn, ModelState, Position, ProfileSel, SketchId, SolvedSketch,
    dir_expr, naming, point_expr, select_profiles, thread_forms,
};
use solidcraft_kernel::api::Loop2;
use solidcraft_kernel::{self as kernel, FaceSurface, OffsetCorners};
use solidcraft_sketch::{CurveKind, Sketch};

use crate::fault::{Code, Fault, each};
use crate::flat;
use crate::label::tidy;
use crate::place::{Frame, Scene};
use crate::shaping::sketch_at;
use crate::sketch::{Drawing, P2};
use crate::solids::{
    self, Fields, Plan, body_names, deg, direction, mm, operation, plain, plane_ref, profiles,
};
use crate::vector::{V3, add, cross, dist, dot, from_vec3, len, neg, scale, sub, unit, vec3};

/// The kernel gives an area to this, in mm.
const MEASURE: f64 = 1e-3;

/// Closer than this is the same place, in mm.
const ON: f64 = 1e-5;

/// What the result is held against once it is there, where the volume alone
/// would not tell a wrong answer.
pub enum Proof {
    /// The flat ones of these faces lean by `sine` against `pull`.
    Leans {
        faces: Vec<String>,
        pull: V3,
        sine: f64,
    },
    /// The outlines of the helper sketch cover this much of a surface, by the
    /// area of the outlines themselves.
    Covers {
        surface: FaceSurface,
        sketch: SketchId,
        profiles: ProfileSel,
    },
}

/// The faces of a list, which must all be of one body: its place, and theirs.
fn faces_of_one(list: &[Reference], scene: &Scene<'_>) -> Result<(usize, Vec<usize>), Fault> {
    let spots = each(list, |r| scene.face(r))?;
    let Some((body, _)) = spots.first().copied() else {
        return Err(Fault::input("no face is given"));
    };
    if spots.iter().any(|(b, _)| *b != body) {
        return Err(Fault::input("the faces are not all of one body"));
    }
    let mut faces: Vec<usize> = Vec::new();
    for (_, f) in spots {
        if !faces.contains(&f) {
            faces.push(f);
        }
    }
    Ok((body, faces))
}

/// Faces of one body as the kernel wants them: a point on each, and its name.
fn picks(
    body: usize,
    faces: &[usize],
    scene: &Scene<'_>,
) -> Result<(Vec<FacePick>, Vec<String>), Fault> {
    let at = scene.at(body);
    let points = each(faces, |f| {
        at.body.point_inside_face(*f).map_err(Fault::kernel)
    })?;
    let names = naming::face_names(at);
    Ok((
        points.into_iter().map(FacePick).collect(),
        faces.iter().map(|f| names[*f].clone()).collect(),
    ))
}

fn named(body: usize, scene: &Scene<'_>) -> BodyName {
    BodyName::from(scene.at(body).name.clone())
}

pub fn draft(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let (body, faces) = faces_of_one(f.feature.references("faces"), scene)?;
    let neutral = scene.plane(f.reference("neutral")?)?;
    let pull = if f.flag("flip") {
        neg(neutral.z)
    } else {
        neutral.z
    };
    let (picks, names) = picks(body, &faces, scene)?;
    let mut plan = Plan::new(FeatureKind::Draft {
        faces: picks,
        angle: deg(f.number("angle")),
        neutral: plane_ref(&neutral),
        pull: direction(pull),
        tangent: false,
        body: Some(named(body, scene)),
    });
    plan.faces = names;
    let known = &scene.index.bodies[body].faces;
    plan.proof = Some(Proof::Leans {
        faces: faces.iter().map(|i| known[*i].text.clone()).collect(),
        pull,
        sine: f.number("angle").to_radians().sin(),
    });
    Ok(plan)
}

pub fn variable_fillet(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let spots = solids::edges(f, scene)?;
    let edges = solids::picked(&spots, scene)?;
    let start = scene.point(f.reference("start")?)?;
    let mut plan = Plan::new(FeatureKind::Fillet {
        faces: Vec::new(),
        edges: edges.iter().map(|e| Position(vec3(e.at))).collect(),
        radius: mm(f.number("radius")),
        body: solids::only_body(&spots, scene),
        style: FilletStyle::Variable {
            radius2: mm(f.number("end_radius")),
            start: Position(vec3(start)),
            mid: Vec::new(),
            smooth: false,
        },
        fit: FilletFit::Exact,
        corner: FilletCorner::Rolling,
        setbacks: Vec::new(),
        turn: FilletTurn::Auto,
        tangent_chain: f.flag("tangent_chain"),
        edge_radii: Vec::new(),
        overflow: solids::overflow(f),
        saved_radii: Vec::new(),
    });
    plan.edges = edges;
    let size = f.number("radius").max(f.number("end_radius"));
    plan.blend = Some(solids::blend(f, spots, size, "fillet"));
    Ok(plan)
}

pub fn thicken(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let targets = body_names(f.feature.references("bodies"), scene)?;
    let mut helpers = Vec::new();
    let mut wall = None;
    let (sheet, names) = if f.choice("of") == "faces" {
        let (body, faces) = faces_of_one(f.feature.references("faces"), scene)?;
        let (picks, names) = picks(body, &faces, scene)?;
        let sheet = FeatureKind::SurfaceOffset {
            faces: picks,
            body: Some(named(body, scene)),
            distance: mm(0.0),
            chain: false,
            tolerance: None,
            stays_surface: true,
            corners: Some(OffsetCorners::Extended),
            shown_pick: true,
            picks_on_bodies: true,
        };
        (sheet, names)
    } else {
        let list = f.feature.references("curves");
        let found = each(list, |r| scene.curve(r))?;
        let Some((on, _)) = found.first().copied() else {
            return Err(Fault::input("`curves` is empty"));
        };
        if found.iter().any(|(s, _)| *s != on) {
            return Err(Fault::input("the curves are not all of one sketch"));
        }
        let Some((frame, drawing)) = scene.made.drawings.get(on) else {
            return Err(Fault::input(format!("there is no sketch `{on}`")));
        };
        helpers.push((f.helper(0), sketch_at(frame, drawing.sketch.clone())));
        let way = if f.flag("flip") {
            solidcraft_doc::Direction::Negative
        } else {
            solidcraft_doc::Direction::Positive
        };
        let mut curves: Vec<String> = Vec::new();
        for (_, id) in found {
            if !curves.iter().any(|c| c == id) {
                curves.push(id.to_owned());
            }
        }
        let far = f.number("height") * if f.flag("flip") { -1.0 } else { 1.0 };
        wall = Some(Wall {
            on: *frame,
            far,
            thick: f.number("thickness"),
            ends: (loose_ends(drawing, &curves).into_iter())
                .map(|(id, p)| (id, frame.at(p)))
                .collect(),
        });
        let sheet = FeatureKind::SurfaceExtrude {
            sketch: SketchId(f.helper(0)),
            profiles: None,
            curves,
            extent: solids::extent(f.number("height"), way),
            to_next: false,
            whole_curves: true,
            omit_construction: false,
        };
        (sheet, Vec::new())
    };
    let thickness = f.number("thickness");
    let thickness = if f.choice("side") == "left" {
        -thickness
    } else {
        thickness
    };
    let name = format!("sheet {}", f.number);
    let mut plan = Plan::new(FeatureKind::Thicken {
        bodies: vec![BodyName::from(name.clone())],
        body_features: Vec::new(),
        thickness: mm(thickness),
        varying: None,
        places_on: None,
        distances_saved_with: None,
        symmetric: f.choice("side") == "both",
        form_half_walls: None,
        form_planar_walls: None,
        operation: operation(f.choice("operation")),
        targets,
        target_features: Vec::new(),
    });
    plan.helpers = helpers;
    plan.sheet = Some(Sheet {
        number: f.helper(1),
        kind: sheet,
        faces: names,
        name,
        gone: f.helper(2),
    });
    plan.wall = wall;
    Ok(plan)
}

/// A wall made from curves. The kernel numbers the faces all round it, so they are
/// told apart by where they are.
pub struct Wall {
    /// The plane the curves are drawn on.
    pub on: Frame,
    /// How far along its normal the wall goes.
    pub far: f64,
    pub thick: f64,
    /// Where it ends: the points that only one of the curves has.
    pub ends: Vec<(String, V3)>,
}

impl Wall {
    /// What the flat face `is` of the wall is called in its feature.
    pub fn role(&self, is: &Frame) -> Option<String> {
        let height = self.on.height(is.origin);
        if dot(is.z, self.on.z).abs() > 1.0 - 1e-9 {
            return match height {
                h if h.abs() < ON => Some("start".to_owned()),
                h if (h - self.far).abs() < ON => Some("end".to_owned()),
                _ => None,
            };
        }
        let at = |p: &V3| {
            let level = add(*p, scale(self.on.z, height));
            dist(level, is.origin) <= self.thick && dot(sub(level, is.origin), is.z).abs() < ON
        };
        let mut all = self.ends.iter().filter(|(_, p)| at(p));
        match (all.next(), all.next()) {
            (Some((id, _)), None) => Some(format!("side:{id}")),
            _ => None,
        }
    }
}

/// The points where some curves of a sketch end and no other of them goes on. Of
/// several points in one place it is the oldest, which a later one does not change.
fn loose_ends(drawing: &Drawing, curves: &[String]) -> Vec<(String, P2)> {
    let at = |i: usize| <P2>::from(drawing.sketch.points[i].pos);
    let mut ends: Vec<P2> = Vec::new();
    for c in drawing
        .sketch
        .curves
        .iter()
        .filter(|c| curves.contains(&c.id))
    {
        match &c.kind {
            CurveKind::Line { a, b }
            | CurveKind::Arc { a, b, .. }
            | CurveKind::Conic { a, b, .. } => {
                ends.extend([at(*a), at(*b)]);
            }
            CurveKind::Spline {
                pts,
                periodic: false,
                ..
            } => ends.extend(pts.first().into_iter().chain(pts.last()).map(|i| at(*i))),
            CurveKind::Spline { .. } | CurveKind::Circle { .. } | CurveKind::Ellipse { .. } => {}
        }
    }
    let same = |p: P2, q: P2| (p[0] - q[0]).hypot(p[1] - q[1]) < ON;
    let loose = ends
        .iter()
        .filter(|p| ends.iter().filter(|q| same(**p, **q)).count() == 1);
    loose
        .filter_map(|p| {
            let here = drawing.points.iter().filter(|(_, q)| same(*p, **q));
            let age = |id: &str| solids::feature_number(id);
            let (id, _) = here.min_by_key(|(id, _)| (age(id).is_none(), age(id), id.len()))?;
            Some((id.clone(), *p))
        })
        .collect()
}

/// A surface the feature is made from, which is not left in the part.
pub struct Sheet {
    pub number: u64,
    pub kind: FeatureKind,
    /// The kernel's names of the faces it is taken from.
    pub faces: Vec<String>,
    /// What the kernel is to call it.
    pub name: String,
    /// The number of the feature that takes it away afterwards.
    pub gone: u64,
}

pub fn offset_face(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Option<Plan>, Fault> {
    let (body, faces) = faces_of_one(f.feature.references("faces"), scene)?;
    if f.number("distance") == 0.0 {
        return Ok(None);
    }
    let (picks, names) = picks(body, &faces, scene)?;
    let mut plan = Plan::new(FeatureKind::OffsetFace {
        faces: picks,
        distance: mm(f.number("distance")),
        body: Some(named(body, scene)),
    });
    plan.faces = names;
    Ok(Some(plan))
}

/// The thread, cut: `None` for one that is only to be told of. And what there
/// is to tell.
pub fn thread(f: &Fields<'_>, scene: &Scene<'_>) -> Result<(Option<Plan>, ThreadReport), Fault> {
    let r = f.reference("face")?;
    let (body, face) = scene.face(r)?;
    let Some(round) = kernel::cylinder_face(&scene.at(body).body, face) else {
        return Err(Fault::input(format!(
            "`{}` is not the side of a round rod or hole",
            r.name
        )));
    };
    let size = f.feature.text("size").unwrap_or_default().trim();
    let thread = thread_forms::read_thread(size).map_err(Fault::input)?;
    if thread.taper.is_some() || thread.starts != 1 {
        let what = "only a straight thread with one start can be cut";
        return Err(Fault::unsupported(what));
    }
    if !thread.takes_side(round.internal) {
        let what = if round.internal {
            format!("`{size}` is a thread for rods only")
        } else {
            format!("`{size}` is a thread for holes only")
        };
        return Err(Fault::input(what));
    }
    // The kernel moves the face to the thread's own size, from however far.
    let side = if round.internal {
        kernel::threads::ThreadSide::Internal
    } else {
        kernel::threads::ThreadSide::External
    };
    let own = kernel::threads::modelled_crest_diameter(&thread.designation, side, None)
        .map_err(|_| Fault::unsupported(format!("{} thread cannot be cut", one(size))))?;
    let drawn = 2.0 * round.radius;
    if (drawn - own).abs() > thread.pitch / 2.0 {
        let what = if round.internal { "hole" } else { "rod" };
        return Err(Fault::input(format!(
            "{} thread goes in a {what} {} mm across, and this one is {} mm",
            one(&thread.designation),
            tidy(own),
            tidy(drawn)
        )));
    }
    let along = from_vec3(round.axis.vec());
    let end = |h: f64| add(from_vec3(round.axis_point), scale(along, h));
    let whole = round.end - round.start;
    let part = f.choice("extent") == "length";
    let length = if part { f.number("length") } else { whole };
    if length > whole + 1e-6 {
        let what = format!("the face is only {} mm long", tidy(whole));
        return Err(Fault::new(Code::Value, what));
    }
    let turns = length / thread.pitch;
    let modelled = f.choice("style") != "cosmetic";
    let left_handed = f.flag("left_handed") || thread.left_hand;
    let report = ThreadReport {
        size: thread.designation.clone(),
        diameter: thread.major_diameter,
        pitch: thread.pitch,
        length,
        internal: round.internal,
        left_handed,
        modelled,
    };
    if modelled && turns > MAX_THREAD_TURNS {
        return Err(Fault {
            hint: Some(format!(
                "thread a shorter length, or set `style` to `cosmetic`: the shape stays as it is, and {} with its pitch of {} mm and its length of {} mm is told with the part",
                report.size,
                report.pitch,
                tidy(length)
            )),
            ..Fault::unsupported(format!(
                "it would have {} turns, and more than {MAX_THREAD_TURNS} take too long to make",
                tidy((turns * 10.0).round() / 10.0)
            ))
        });
    }
    // Which end it starts from decides how the groove lies, so it is always
    // said: the kernel's own choice goes with a point on the face.
    let from = if part {
        let near = scene.point(f.reference("from")?)?;
        let h = dot(sub(near, from_vec3(round.axis_point)), along);
        let (a, b) = ((h - round.start).abs(), (h - round.end).abs());
        if a.min(b) > 1e-3 {
            let what = "`from` is not at an end of the face";
            return Err(Fault::input(what));
        }
        end(if a < b { round.start } else { round.end })
    } else {
        end(round.start)
    };
    if !modelled {
        return Ok((None, report));
    }
    let (picks, names) = picks(body, &[face], scene)?;
    let clearance = f.number("clearance");
    let mut plan = Plan::new(FeatureKind::Thread {
        face: picks[0],
        designation: Some(thread.designation.clone()),
        length: (part && length < whole - 1e-6).then(|| mm(length)),
        offset: None,
        modeled: true,
        continuous_flanks: true,
        cone_tip: true,
        // On a bore the kernel takes this for a groove that starts elsewhere.
        start_on_face: !round.internal,
        from: Some(Position(vec3(from))),
        up_to: None,
        series: thread.series,
        class: None,
        hand: if left_handed {
            thread_forms::ThreadHand::Left
        } else {
            thread_forms::ThreadHand::Right
        },
        starts: 1,
        ease_out: None,
        // Printed, not tapped: no room is needed for a tap's lead.
        to_bottom: round.internal,
        tip: if f.flag("chamfer") {
            thread_forms::ThreadTip::Both
        } else {
            thread_forms::ThreadTip::None
        },
        chamfer_angle: None,
        chamfer_depth: None,
        clearance: (clearance > 0.0).then(|| mm(clearance)),
        steep_flank: thread_forms::SteepFlank::End,
        old_auto_size: false,
        face_as_drawn: false,
        series_from_designation: false,
        additional_faces: Vec::new(),
        target_bodies: vec![named(body, scene)],
        single_face_selection: false,
    });
    plan.faces = names;
    Ok((Some(plan), report))
}

/// The name of a thread with its article, as it is said: an M6, an 8-32.
fn one(size: &str) -> String {
    let digits = size.bytes().take_while(u8::is_ascii_digit).count();
    let vowel = match &size[..digits] {
        "" => {
            // Letters one by one, and not a word.
            let coded = (size.as_bytes().get(1)).is_none_or(|b| !b.is_ascii_lowercase());
            coded && size.starts_with(['A', 'E', 'F', 'H', 'I', 'L', 'M', 'N', 'O', 'R', 'S', 'X'])
        }
        n => n.starts_with('8') || matches!(n, "11" | "18"),
    };
    format!("{} {size}", if vowel { "an" } else { "a" })
}

#[cfg(test)]
#[test]
fn a_thread_has_its_article() {
    let all = [
        "M6",
        "1/4-20 UNC",
        "8-32 UNC",
        "11/16-12 UN",
        "G1/2",
        "Tr20x4",
    ];
    assert_eq!(
        all.map(one),
        [
            "an M6",
            "a 1/4-20 UNC",
            "an 8-32 UNC",
            "an 11/16-12 UN",
            "a G1/2",
            "a Tr20x4"
        ]
    );
}

pub fn emboss(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let (frame, sketch, pick) = profiles(f, scene)?;
    let on = f.reference("on")?;
    let (body, face) = scene.face(on)?;
    let surface = match kernel::face_surface(&scene.at(body).body, face) {
        Some(s @ (FaceSurface::Plane { .. } | FaceSurface::Cylinder { .. })) => s,
        _ => {
            let what = "outlines can only be put on a flat face or on the side of a cylinder";
            return Err(Fault::unsupported(what));
        }
    };
    let touches = match surface {
        FaceSurface::Plane { normal, point } => {
            len(cross(from_vec3(normal.vec()), frame.z)) < 1e-7
                && frame.height(from_vec3(point)).abs() < 1e-6
        }
        FaceSurface::Cylinder {
            origin,
            axis,
            radius,
        } => {
            dot(from_vec3(axis.vec()), frame.z).abs() < 1e-7
                && (frame.height(from_vec3(origin)).abs() - radius).abs() < 1e-6
        }
        _ => false,
    };
    if !touches {
        let what = "the sketch's plane does not lie on the face; draw it on a flat face, or on a plane that touches a round one";
        return Err(Fault::input(what));
    }
    let (picks, names) = picks(body, &[face], scene)?;
    let under = SketchId(f.helper(0));
    let mut plan = Plan::new(FeatureKind::Emboss {
        sketch: under,
        profiles: pick.clone(),
        depth: mm(f.number("depth")),
        deboss: f.choice("effect") == "engrave",
        face: Some(EmbossFace {
            body: named(body, scene),
            at: picks[0],
            path: Vec::new(),
            author_path: Vec::new(),
        }),
        targets: Vec::new(),
        target_features: Vec::new(),
        offset_x: None,
        offset_y: None,
        angle: None,
    });
    plan.helpers.push((f.helper(0), sketch_at(&frame, sketch)));
    plan.faces = names;
    plan.proof = Some(Proof::Covers {
        surface,
        sketch: under,
        profiles: pick,
    });
    Ok(plan)
}

pub fn helix(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let (frame, sketch, pick) = profiles(f, scene)?;
    let targets = body_names(f.feature.references("bodies"), scene)?;
    let line = scene.axis(f.reference("axis")?)?;
    if dot(line.along, frame.z).abs() > 1e-7 || frame.height(line.point).abs() > 1e-6 {
        let what = "the axis does not lie in the sketch's plane";
        return Err(Fault::input(what));
    }
    let section = section(&sketch, &pick, |p| {
        let from = sub(frame.at(p), line.point);
        [dot(from, cross(frame.z, line.along)), dot(from, line.along)]
    });
    // The kernel winds what the axis goes through, and what runs into its own
    // next turn, into a solid that covers itself; its volume is the one asked
    // for, so nothing later would tell.
    let ends = section.iter().flatten().map(|p| p[0]);
    let (least, most) = ends.fold((f64::MAX, f64::MIN), |(a, b), r| (a.min(r), b.max(r)));
    if least < -1e-6 && most > 1e-6 {
        return Err(Fault::input("the axis crosses what is drawn"));
    }
    if f.number("turns") > 1.0 && meets_itself(&section, f.number("pitch") - 1e-6) {
        return Err(Fault::input(
            "each turn runs into the next one; make the pitch larger",
        ));
    }
    let mut plan = Plan::new(FeatureKind::Coil {
        base: point_expr(vec3(line.point)),
        axis: dir_expr(vec3(line.along)),
        axis_ref: Some(AxisRef::Line {
            origin: point_expr(vec3(line.point)),
            dir: direction(line.along),
        }),
        reversed: f.flag("flip"),
        sketch: Some(SketchId(f.helper(0))),
        profiles: pick,
        diameter: None,
        pitch: mm(f.number("pitch")),
        turns: plain(f.number("turns")),
        section_size: None,
        section: CoilSection::Circular,
        position: 0,
        start_angle: None,
        clockwise: f.flag("left_handed"),
        end_cut: CoilEndCut::Axial,
        sizing: None,
        operation: operation(f.choice("operation")),
        targets,
        target_features: Vec::new(),
    });
    plan.helpers.push((f.helper(0), sketch_at(&frame, sketch)));
    Ok(plan)
}

/// The lines and short chords the picked region is drawn with, seen through `to`.
fn section(sketch: &Sketch, pick: &ProfileSel, to: impl Fn(P2) -> P2) -> Vec<Vec<P2>> {
    let picked = |id: &String| match pick {
        ProfileSel::Curves { loops, .. } => loops.iter().flatten().any(|c| c == id),
        _ => true,
    };
    (sketch.curves.iter().enumerate())
        .filter(|(_, c)| !c.construction && picked(&c.id))
        .map(|(i, _)| {
            sketch
                .polyline(i)
                .into_iter()
                .map(|p| to(p.into()))
                .collect()
        })
        .collect()
}

/// Whether an outline crosses itself moved by `up`.
fn meets_itself(outline: &[Vec<P2>], up: f64) -> bool {
    let turn = |a: P2, b: P2, c: P2| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let all: Vec<(P2, P2)> = (outline.iter())
        .flat_map(|c| c.windows(2).map(|w| (w[0], w[1])))
        .collect();
    let moved = |p: P2| [p[0], p[1] + up];
    all.iter().any(|(a, b)| {
        all.iter().any(|(c, d)| {
            let (c, d) = (moved(*c), moved(*d));
            turn(*a, *b, c) * turn(*a, *b, d) < 0.0 && turn(c, d, *a) * turn(c, d, *b) < 0.0
        })
    })
}

/// Holds the model after a feature against what the feature was to do.
///
/// # Errors
/// What is not as it was asked for.
pub fn prove(proof: &Proof, before: &ModelState, after: &Scene<'_>) -> Result<(), Fault> {
    match proof {
        Proof::Leans { faces, pull, sine } => {
            for name in faces {
                let r = Reference::new(RefKind::Face, name.clone());
                let Some(flat) = after.face(&r).ok().and_then(|spot| after.flat(spot)) else {
                    continue;
                };
                if (dot(flat.z, *pull) - sine).abs() > 1e-6 {
                    let what = format!("result not trusted: `{name}` does not lean as asked for");
                    return Err(Fault::new(Code::NotTrusted, what));
                }
            }
            Ok(())
        }
        Proof::Covers {
            surface,
            sketch,
            profiles,
        } => {
            let drawn = after.state.sketches.iter();
            let drawn = drawn.map(AsRef::as_ref).find(|s| s.feature == sketch.0);
            let drawn = drawn.ok_or_else(|| Fault::kernel("the sketch is not there"))?;
            let want = drawn_area(drawn, profiles)?;
            let got = area_on(before, surface)? - area_on(after.state, surface)?;
            if (got - want).abs() > 1e-4 * want.max(1.0) {
                return Err(Fault::input(format!(
                    "the outlines are not wholly on the face: {got:.3} mm² of {want:.3} are"
                )));
            }
            Ok(())
        }
    }
}

fn drawn_area(drawn: &SolvedSketch, profiles: &ProfileSel) -> Result<f64, Fault> {
    let loop_area = |l: &Loop2| {
        let curves: Vec<_> = l.segs.iter().map(|s| flat::segment(*s)).collect();
        flat::area(&curves).abs()
    };
    let regions = select_profiles(drawn, profiles).map_err(Fault::kernel)?;
    let one =
        |r: &kernel::api::Region2| loop_area(&r.outer) - r.holes.iter().map(loop_area).sum::<f64>();
    Ok(regions.iter().map(one).sum())
}

/// How much of the model's outside lies on `surface`.
fn area_on(state: &ModelState, surface: &FaceSurface) -> Result<f64, Fault> {
    let mut all = 0.0;
    for b in &state.bodies {
        let mut faces = None;
        for i in 0..b.body.face_count() {
            let Some(own) = kernel::face_surface(&b.body, i) else {
                continue;
            };
            if !same_surface(&own, surface) {
                continue;
            }
            if faces.is_none() {
                faces = Some(b.body.faces(MEASURE).map_err(Fault::kernel)?);
            }
            let known = faces.iter().flatten().find(|f| f.index == i);
            all += known.map_or(0.0, |f| f.area);
        }
    }
    Ok(all)
}

fn same_surface(a: &FaceSurface, b: &FaceSurface) -> bool {
    match (a, b) {
        (
            FaceSurface::Plane { normal, point },
            FaceSurface::Plane {
                normal: m,
                point: q,
            },
        ) => {
            let (n, m) = (from_vec3(normal.vec()), from_vec3(m.vec()));
            dot(n, m) > 1.0 - 1e-12 && dot(sub(from_vec3(*point), from_vec3(*q)), m).abs() < 1e-6
        }
        (
            FaceSurface::Cylinder {
                origin,
                axis,
                radius,
            },
            FaceSurface::Cylinder {
                origin: o,
                axis: d,
                radius: r,
            },
        ) => {
            let d = unit(from_vec3(d.vec())).unwrap_or_default();
            let off = cross(sub(from_vec3(*origin), from_vec3(*o)), d);
            (radius - r).abs() < 1e-6
                && len(cross(from_vec3(axis.vec()), d)) < 1e-7
                && len(off) < 1e-6
        }
        _ => false,
    }
}
