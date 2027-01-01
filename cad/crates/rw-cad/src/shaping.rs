//! The features that hollow, sweep, loft, split, move and delete, each as one
//! feature of the kernel's. What [`crate::solids`] says of the others holds
//! here too: every option of the kernel's is written out.

use rw_part::document::{RefKind, Reference};
use solidcraft_doc::{
    BodyName, FacePick, FeatureKind, LoftSection, LoftTip, PathEntry, ProfileSel, RailFit,
    SketchId, SplitSheet, SweepOrientation, naming, point_expr,
};
use solidcraft_kernel::Continuity;
use solidcraft_sketch::{CurveKind, Sketch};

use crate::fault::{Fault, each};
use crate::names::Copies;
use crate::place::{Frame, Scene};
use crate::solids::{
    self, Fields, Plan, Spread, body_names, deg, direction, mm, operation, plane_ref, profiles,
};
use crate::vector::{V3, dist, len, vec3};

/// Ends of curves this near each other are one point, in mm; the sketch solver
/// is good to much less.
const MEET: f64 = 1e-6;

pub fn sketch_at(frame: &Frame, sketch: Sketch) -> FeatureKind {
    FeatureKind::Sketch {
        plane: plane_ref(frame),
        sketch,
    }
}

pub fn shell(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let b = scene.body(f.reference("body")?)?;
    let body = scene.at(b);
    let open = each(f.feature.references("open"), |r| {
        let (of, face) = scene.face(r)?;
        if of == b {
            Ok(face)
        } else {
            Err(Fault::input(format!(
                "`{}` is a face of another body",
                r.name
            )))
        }
    })?;
    let points = each(&open, |face| {
        body.body.point_inside_face(*face).map_err(Fault::kernel)
    })?;
    let names = naming::face_names(body);
    let mut plan = Plan::new(FeatureKind::Shell {
        faces: points.into_iter().map(FacePick).collect(),
        thickness: mm(f.number("thickness")),
        body: Some(BodyName::from(body.name.clone())),
        direction: f.choice("side").to_owned(),
        tangent_chain: false,
    });
    plan.faces = open.iter().map(|i| names[*i].clone()).collect();
    Ok(plan)
}

pub fn sweep(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let (frame, sketch, pick) = profiles(f, scene)?;
    let targets = body_names(f.feature.references("bodies"), scene)?;
    let mut helpers = vec![(f.helper(0), sketch_at(&frame, sketch))];
    let curves = f.feature.references("path");
    // Each sketch of the path becomes one helper, in the order it is first used.
    let mut sketches: Vec<&str> = Vec::new();
    let mut path = Vec::new();
    for r in curves {
        // Says so when the curve is not there.
        let (on, id) = scene.curve(r)?;
        let n = sketches.iter().position(|s| *s == on).unwrap_or_else(|| {
            sketches.push(on);
            sketches.len() - 1
        });
        path.push(PathEntry::OfSketch {
            sketch: SketchId(f.helper(1 + n as u64)),
            curve: id.to_owned(),
        });
    }
    for (n, on) in sketches.iter().enumerate() {
        if let Some((frame, d)) = scene.made.drawings.get(*on) {
            helpers.push((f.helper(1 + n as u64), sketch_at(frame, d.sketch.clone())));
        }
    }
    check_path(curves, &frame, scene)?;
    let mut plan = Plan::new(FeatureKind::Sweep {
        sketch: SketchId(f.helper(0)),
        profiles: pick,
        path_sketch: SketchId(f.helper(1)),
        path,
        path_body: None,
        path_edges: Vec::new(),
        orientation: match f.choice("orientation") {
            "keep" => SweepOrientation::Parallel,
            _ => SweepOrientation::Perpendicular,
        },
        twist: None,
        scale: None,
        rails: Vec::new(),
        rail_fit: RailFit::Scale,
        operation: operation(f.choice("operation")),
        targets,
        target_features: Vec::new(),
        whole_curves: true,
    });
    plan.helpers = helpers;
    Ok(plan)
}

/// Whether the curves of a path are one chain that begins in the plane of the
/// profile and leaves it. The kernel would sweep a profile beside its path, and
/// what comes out is not what was drawn.
fn check_path(curves: &[Reference], profile: &Frame, scene: &Scene<'_>) -> Result<(), Fault> {
    let mut ends: Vec<V3> = Vec::new();
    for r in curves {
        let (on, id) = scene.curve(r)?;
        let Some((frame, d)) = scene.made.drawings.get(on) else {
            continue;
        };
        let Some(c) = d.sketch.curves.iter().find(|c| c.id == id) else {
            continue;
        };
        let two = match &c.kind {
            CurveKind::Line { a, b }
            | CurveKind::Arc { a, b, .. }
            | CurveKind::Conic { a, b, .. } => Some([*a, *b]),
            CurveKind::Spline { pts, periodic, .. } if !periodic => {
                pts.first().zip(pts.last()).map(|(a, b)| [*a, *b])
            }
            _ => None,
        };
        // A curve that closes on itself has no ends, and is a path alone.
        let Some(two) = two else {
            let what = "a path that closes is not supported; turn the profile about an axis with a revolve instead";
            return Err(Fault::unsupported(what));
        };
        ends.extend(two.map(|p| frame.at(d.sketch.points[p].pos.into())));
    }
    let alone = |p: &&V3| ends.iter().filter(|q| dist(**p, **q) < MEET).count() == 1;
    let free: Vec<&V3> = ends.iter().filter(alone).collect();
    let [a, b] = free.as_slice() else {
        let what = if free.is_empty() {
            return Err(Fault::unsupported("a path that closes is not supported"));
        } else {
            "the curves of the path do not meet end to end"
        };
        return Err(Fault::input(what));
    };
    if [a, b].iter().all(|p| profile.height(***p).abs() > MEET) {
        let what = "neither end of the path lies in the plane of the profile's sketch";
        return Err(Fault::input(what));
    }
    if ends.iter().all(|p| profile.height(*p).abs() < MEET) {
        let what = "the path runs in the plane of the profile's sketch";
        return Err(Fault::input(what));
    }
    Ok(())
}

pub fn loft(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let targets = body_names(f.feature.references("bodies"), scene)?;
    let given = f.feature.references("sections");
    let mut helpers = Vec::new();
    let mut sections = Vec::new();
    let mut from: Vec<String> = Vec::new();
    for (i, r) in given.iter().enumerate() {
        let (on, point) = if r.kind == RefKind::SketchPoint {
            scene.sketch_point(r)?;
            if i != 0 && i + 1 != given.len() {
                let what = "only the first or the last section can be a point";
                return Err(Fault::input(what));
            }
            let (on, point) = r.name.split_once('/').unwrap_or((&r.name, ""));
            (on, Some(point.to_owned()))
        } else {
            (r.name.as_str(), None)
        };
        if from.iter().any(|s| s == on) {
            return Err(Fault::input(format!("it goes through `{on}` twice")));
        }
        let Some((frame, d)) = scene.made.drawings.get(on) else {
            return Err(Fault::input(format!("there is no sketch `{on}`")));
        };
        let under = f.helper(i as u64);
        helpers.push((under, sketch_at(frame, d.sketch.clone())));
        from.push(on.to_owned());
        sections.push(LoftSection {
            sketch: SketchId(under),
            profiles: ProfileSel::DrawnMaterialFilled,
            point,
            tip: LoftTip::Pointed,
            loop_3d: Vec::new(),
        });
    }
    if sections.iter().all(|s| s.point.is_some()) {
        return Err(Fault::input("a loft needs a section with an outline"));
    }
    let mut plan = Plan::new(FeatureKind::Loft {
        sections,
        operation: operation(f.choice("operation")),
        targets,
        target_features: Vec::new(),
        rails: Vec::new(),
        rail_fit: RailFit::Scale,
        centerline: None,
        connectors: Vec::new(),
        leave: [None, None],
        continuity: [Continuity::G0; 2],
        keep_circle_starts: false,
        rails_leaning: false,
        measured_spacing: true,
        measured_ends: true,
    });
    plan.helpers = helpers;
    plan.sections = Some(from);
    Ok(plan)
}

pub fn split(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    let body = scene.body(f.reference("body")?)?;
    let plane = scene.plane(f.reference("plane")?)?;
    let mut plan = Plan::new(FeatureKind::Split {
        body: BodyName::from(scene.at(body).name.clone()),
        plane: plane_ref(&plane),
        keep_name_at: None,
        plane_trim: None,
        tool: None,
        tool_plane: false,
        tool_sheet: SplitSheet::Extended,
        tool_faces: Vec::new(),
        tool_bodies: Vec::new(),
        tool_body_features: Vec::new(),
        sketch: None,
        line: None,
        curves: Vec::new(),
        extend: true,
        whole_curves: false,
        passed_by_once: false,
    });
    plan.divide = Some((scene.index.bodies[body].name.clone(), plane));
    Ok(plan)
}

pub fn transform(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Option<Plan>, Fault> {
    let given = f.feature.references("bodies");
    let own: Vec<_> = given
        .iter()
        .filter(|r| r.kind == RefKind::Body)
        .cloned()
        .collect();
    let placed = own.len() != given.len();
    let copy = f.flag("copy");
    if placed && copy && !own.is_empty() {
        let what = "a body and another part are placed by a transform each when the body is copied";
        return Err(Fault::input(what));
    }
    let bodies = body_names(&own, scene)?;
    let by = ["x", "y", "z"].map(|n| f.number(n));
    let turn = if f.flag("rotate") {
        Some(scene.axis(f.reference("axis")?)?)
    } else {
        None
    };
    let angle = f.number("angle");
    if !placed && by == [0.0; 3] && (turn.is_none() || angle == 0.0) {
        // A copy in the same place is one body too many, never what is meant.
        if copy {
            return Err(Fault::input(
                "the copy would lie on the original; move or turn it",
            ));
        }
        return Ok(None);
    }
    let mut plan = Plan::new(FeatureKind::Move {
        bodies,
        body_features: Vec::new(),
        translate: by.map(mm),
        rotate_axis: turn.map(|l| direction(l.along)),
        rotate_about: None,
        origin: turn.map(|l| point_expr(vec3(l.point))),
        angle: turn.map(|_| deg(angle)),
        // Another part is not in this one until it is placed here.
        copy: copy && !placed,
        carry: Vec::new(),
        leave: Vec::new(),
        copy_frames: Vec::new(),
        follows_bodies: None,
    });
    plan.copies = (copy && !placed).then_some(Copies::Row);
    if !copy {
        plan.spread = (turn.iter().map(|l| Spread::About(l.point)))
            .chain([Spread::Along(len(by))])
            .collect();
    }
    plan.imports = solids::brought_in(f, given, scene)?;
    Ok(Some(plan))
}

pub fn delete_body(f: &Fields<'_>, scene: &Scene<'_>) -> Result<Plan, Fault> {
    Ok(Plan::new(FeatureKind::Remove {
        bodies: body_names(f.feature.references("bodies"), scene)?,
        body_features: Vec::new(),
    }))
}
