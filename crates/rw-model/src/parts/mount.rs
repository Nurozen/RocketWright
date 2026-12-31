//! Where a mount puts a custom part (M3): the frame of the part it names comes
//! to lie on a frame of something else.
//!
//! Both evaluators have to come to the same bits, so nothing here calls the
//! platform's trigonometry ([`sin_cos`]); the rest is sums and products.

use std::f64::consts::FRAC_PI_2;

use super::placed::{Known, Look, solid_digest};
use crate::anchors::{extent, inner_radius, outer_radius_at};
use crate::diag::{self, Diagnostic};
use crate::shape::Fields;
use crate::types::{
    Component, ComponentKind, EvalInstance, EvalMount, EvalShape, Mount, MountFace, MountStatus,
    MountTarget, PartFrame, PartPose, PlacedPart,
};

/// The frames every component has.
const AXIAL: [&str; 4] = ["fore", "mid", "aft", "axis"];

/// The mount of a component, if it has one.
pub(super) fn mount_of(c: &Component) -> Option<&Mount> {
    match &c.kind {
        ComponentKind::Part(p) => p.mount.as_ref(),
        _ => None,
    }
}

/// The component a mount names, if it names one of its own.
pub(super) fn mounted_on(m: &Mount) -> Option<&str> {
    Some(match m.on.as_ref()? {
        MountTarget::Frame(f) => f.split_once('.').map_or(f.as_str(), |(id, _)| id),
        MountTarget::Face(f) => &f.component,
    })
}

/// Where `attach` puts the part, which a mount starts from.
pub(crate) struct Attached<'a> {
    /// The component and the anchor `attach.to` names.
    pub to: Option<(&'a str, &'a str)>,
    /// Station of that anchor, `attach.offset` included.
    pub x: f64,
    /// Distance of the anchor from the target's own axis, for one on its
    /// surface or its bore.
    pub r: f64,
    /// From the part's fore end to the point `attach.at`.
    pub at_dx: f64,
    /// `at` and `radial` are written out.
    pub at_given: bool,
    pub radial_given: bool,
    /// The component whose every copy holds a copy of the part.
    pub copied_in: Option<&'a str>,
    /// The part and what it is mounted on wait for one another.
    pub cyclic: bool,
}

/// Works out the mount of the component `id` into `part.mount`.
pub(crate) fn mount(
    id: &str,
    m: &Mount,
    part: &mut PlacedPart,
    from: &Attached<'_>,
    known: &Known<'_>,
    f: &mut Fields<'_>,
) {
    let b = format!("c.{id}.mount");
    let mut move_by = [0.0; 3];
    if let Some(o) = &m.offset {
        for (to, (q, k)) in move_by
            .iter_mut()
            .zip([(&o.x, "x"), (&o.y, "y"), (&o.z, "z")])
        {
            *to = f.opt(q.as_ref(), &format!("{b}.offset.{k}"), 0.0);
        }
    }
    let turn = f.opt(m.turn.as_ref(), &format!("{b}.turn"), 0.0);

    let (on, at, face) = match &m.on {
        None => {
            let (on, at) = from.to.unwrap_or_default();
            (on, at, false)
        }
        Some(MountTarget::Frame(t)) => {
            let (on, at) = t.split_once('.').unwrap_or((t, ""));
            (on, at, false)
        }
        Some(MountTarget::Face(t)) => (t.component.as_str(), t.face.as_str(), true),
    };
    let found = both_given(m, from).and_then(|()| {
        if from.cyclic {
            return Err(Refusal::new(
                "/on",
                format!("`{id}` is mounted on `{on}`, whose place depends on `{id}` itself"),
                "attach or mount one of them on something else".into(),
            ));
        }
        // Both sides, so that each says what is wrong with it.
        let own = own_side(part, m, from)?;
        let other = other_side(on, m, from, known)?;
        Ok(own.zip(other))
    });
    let (status, pose) = match found {
        Err(r) => {
            f.diags.push(
                Diagnostic::new(diag::E_MOUNT, format!("/c/{id}/mount{}", r.at), r.message)
                    .with_hint(r.hint),
            );
            (MountStatus::Invalid, None)
        }
        Ok(None) => (MountStatus::Pending, None),
        Ok(Some((own, other))) => {
            let mut joined = then(&other, &PartPose::moved(move_by));
            joined = then(&joined, &about_z(turn));
            if m.flip {
                joined = then(&joined, &HALF_ROUND);
            }
            let mut pose = then(&joined, &back(&own));
            // The part is copied into every copy of what it is in, so its
            // place is told from there.
            if let Some(p) = from.copied_in.and_then(known.look) {
                pose = then(&back(&held(&p)), &pose);
            }
            (MountStatus::Current, Some(pose))
        }
    };
    part.mount = Some(EvalMount {
        on: on.to_owned(),
        at: at.to_owned(),
        face,
        status,
        pose,
    });
}

/// Why a mount cannot be followed: the field, relative to `mount`.
struct Refusal {
    at: &'static str,
    message: String,
    hint: String,
}

impl Refusal {
    fn new(at: &'static str, message: String, hint: String) -> Self {
        Refusal { at, message, hint }
    }
}

/// `Ok(None)` waits for something to be built.
type Side = Result<Option<PartPose>, Refusal>;

/// A mount takes the place of two fields of `attach`; which of them counts must
/// not be a guess.
fn both_given(m: &Mount, from: &Attached<'_>) -> Result<(), Refusal> {
    let field = if from.radial_given {
        "radial"
    } else if from.at_given && m.frame.is_some() {
        "at"
    } else {
        return Ok(());
    };
    let instead = match field {
        "radial" => "mount.offset",
        _ => "mount.frame",
    };
    Err(Refusal::new(
        "",
        format!("`attach.{field}` and `mount` both say where the part sits"),
        format!("take `attach.{field}` out; with a mount, `{instead}` says it"),
    ))
}

fn own_side(part: &PlacedPart, m: &Mount, from: &Attached<'_>) -> Side {
    let Some(solid) = &part.solid else {
        return Ok(None);
    };
    match m.frame.as_deref() {
        // Which end `attach` takes by itself hangs on the anchor it names,
        // which has no say in a mount on something else.
        None if m.on.is_some() && !from.at_given => part_frame(part, "fore", "/frame").map(Some),
        None => Ok(Some(PartPose::moved([solid.min[0] + from.at_dx, 0.0, 0.0]))),
        Some(name) => part_frame(part, name, "/frame").map(Some),
    }
}

/// The frame `name` of a built part, in its own axes.
fn part_frame(part: &PlacedPart, name: &str, at: &'static str) -> Result<PartPose, Refusal> {
    let solid = part.solid.as_ref();
    let ends = solid.map_or([0.0; 2], |s| [s.min[0], s.max[0]]);
    if let Some(x) = along(name, ends) {
        return Ok(PartPose::moved([x, 0.0, 0.0]));
    }
    let frames = solid.map(|s| &s.frames);
    let Some(frame) = frames.and_then(|f| f.get(name)) else {
        let ids: Vec<&str> = (AXIAL.into_iter())
            .chain(
                frames
                    .into_iter()
                    .flat_map(|f| f.keys().map(String::as_str)),
            )
            .collect();
        return Err(Refusal::new(
            at,
            format!("the part `{}` has no frame `{name}`", part.document),
            format!(
                "its frames are {}; a mate frame of the part is named by its feature's id",
                list(&ids)
            ),
        ));
    };
    of_axes(frame).ok_or_else(|| {
        Refusal::new(
            at,
            format!("the frame `{name}` of `{}` has no two axes", part.document),
            "give its x axis another direction than its z axis".into(),
        )
    })
}

/// The frame a part is joined to, before the roll of the part itself: where it
/// is on the first copy of what it belongs to.
fn other_side(on: &str, m: &Mount, from: &Attached<'_>, known: &Known<'_>) -> Side {
    let Some(target) = (known.look)(on) else {
        if m.on.is_none() {
            // Nothing is attached to; the part starts at the nose.
            return Ok(Some(PartPose::moved([from.x, 0.0, 0.0])));
        }
        return Err(Refusal::new(
            "/on",
            format!("there is no component `{on}` to mount on"),
            "use the id of a component, as in `on = \"tube.mid\"`".into(),
        ));
    };
    let local = match (&m.on, target.shape) {
        (None, _) => Some(anchor_frame(from)),
        (Some(MountTarget::Frame(t)), EvalShape::Part(p)) => {
            if p.solid.is_none() || p.mount.as_ref().is_some_and(|m| m.pose.is_none()) {
                return Ok(None);
            }
            let name = t.split_once('.').map_or("", |(_, n)| n);
            let frame = part_frame(p, name, "/on")?;
            Some(then(&p.pose(target.x_fore), &frame))
        }
        (Some(MountTarget::Frame(t)), shape) => {
            let name = t.split_once('.').map_or("", |(_, n)| n);
            Some(typed_frame(shape, name, target.x_fore).ok_or_else(|| {
                let has: Vec<&str> = (AXIAL.into_iter())
                    .chain(
                        ["bore", "outer"]
                            .into_iter()
                            .filter(|n| radius(shape, n).is_some()),
                    )
                    .collect();
                Refusal::new(
                    "/on",
                    format!("`{on}` has no frame `{name}`"),
                    format!("its frames are {}", list(&has)),
                )
            })?)
        }
        (Some(MountTarget::Face(_)), EvalShape::Part(_)) => {
            return Err(Refusal::new(
                "/on",
                format!("`{on}` is a custom part, which is mounted on by a mate frame"),
                format!("add a mate frame to its document and write `on = \"{on}.<feature id>\"`"),
            ));
        }
        (Some(MountTarget::Face(MountFace { face, .. })), _) => {
            let key = solid_digest(known.look, on).unwrap_or_default();
            // The row is told from the component's fore end.
            (known.lock.face(on, face, &key))
                .and_then(|r| of_axes(&r.frame))
                .map(|f| then(&PartPose::moved([target.x_fore, 0.0, 0.0]), &f))
        }
    };
    Ok(local.map(|l| then(&first_copy(&target), &l)))
}

/// `attach.to` as a frame, in the axes of the component it is on.
fn anchor_frame(from: &Attached<'_>) -> PartPose {
    let at = [from.x, from.r, 0.0];
    match from.to {
        Some((_, "inner")) if from.r > 0.0 => PartPose { turn: INWARD, at },
        _ if from.r > 0.0 => PartPose { turn: OUTWARD, at },
        _ => PartPose::moved(at),
    }
}

/// A frame the shape of a typed component gives by itself.
fn typed_frame(shape: &EvalShape, name: &str, x_fore: f64) -> Option<PartPose> {
    if let Some(x) = along(name, [x_fore, x_fore + extent(shape)]) {
        return Some(PartPose::moved([x, 0.0, 0.0]));
    }
    Some(PartPose {
        turn: if name == "bore" { INWARD } else { OUTWARD },
        at: [x_fore, radius(shape, name)?, 0.0],
    })
}

/// The station of a frame on the axis of something from `ends[0]` to
/// `ends[1]`.
fn along(name: &str, ends: [f64; 2]) -> Option<f64> {
    Some(match name {
        "fore" | "axis" => ends[0],
        "mid" => 0.5 * (ends[0] + ends[1]),
        "aft" => ends[1],
        _ => return None,
    })
}

/// The radius of the round surface `name`, for a shape that has one of one
/// size all along.
fn radius(shape: &EvalShape, name: &str) -> Option<f64> {
    if matches!(
        shape,
        EvalShape::NoseCone { .. } | EvalShape::Transition { .. } | EvalShape::Part(_)
    ) {
        return None;
    }
    let r = match (name, shape) {
        (
            "bore",
            EvalShape::CenteringRing { id, .. }
            | EvalShape::EngineBlock { id, .. }
            | EvalShape::LaunchLug { id, .. },
        ) => id / 2.0,
        ("bore", _) => inner_radius(shape),
        ("outer", EvalShape::TubeFinSet { .. } | EvalShape::RailButton { .. }) => 0.0,
        ("outer", _) => outer_radius_at(shape, 0.0),
        _ => 0.0,
    };
    (r > 0.0).then_some(r)
}

fn list(names: &[&str]) -> String {
    let names: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
    names.join(", ")
}

// ---- rigid moves ----------------------------------------------------------------

/// x aft, z away from the axis, for a point above it on +Y.
const OUTWARD: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]];
/// x aft, z towards the axis.
const INWARD: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]];
/// Half a turn about x.
const HALF_ROUND: PartPose = PartPose {
    turn: [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
    at: [0.0; 3],
};

/// `inner` first, then `outer`.
fn then(outer: &PartPose, inner: &PartPose) -> PartPose {
    let columns = [0, 1, 2].map(|k| outer.direction(inner.turn.map(|r| r[k])));
    PartPose {
        turn: [0, 1, 2].map(|i| columns.map(|c| c[i])),
        at: outer.apply(inner.at),
    }
}

fn back(p: &PartPose) -> PartPose {
    let turned = PartPose {
        turn: [0, 1, 2].map(|k| p.turn.map(|r| r[k])),
        at: [0.0; 3],
    };
    PartPose {
        at: turned.direction(p.at.map(|x| -x)),
        ..turned
    }
}

/// A frame from its two axes, made square: they are rounded in the lock.
fn of_axes(f: &PartFrame) -> Option<PartPose> {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let unit = |a: [f64; 3]| {
        let n = dot(a, a).sqrt();
        (n > 1e-6).then(|| a.map(|x| x / n))
    };
    let z = unit(f.z)?;
    let along = dot(f.x, z);
    let x = unit([0, 1, 2].map(|i| f.x[i] - along * z[i]))?;
    let y = [
        z[1] * x[2] - z[2] * x[1],
        z[2] * x[0] - z[0] * x[2],
        z[0] * x[1] - z[1] * x[0],
    ];
    Some(PartPose {
        turn: [0, 1, 2].map(|i| [x[i], y[i], z[i]]),
        at: f.origin,
    })
}

fn about_z(angle: f64) -> PartPose {
    let (s, c) = sin_cos(angle);
    PartPose {
        turn: [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
        at: [0.0; 3],
    }
}

fn about_x(angle: f64) -> PartPose {
    let (s, c) = sin_cos(angle);
    PartPose {
        turn: [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
        at: [0.0; 3],
    }
}

const ONE: EvalInstance = EvalInstance {
    index: 0,
    pattern: None,
    offset: [0.0; 3],
    roll: 0.0,
};

/// From a component's own axes to where its first copy is.
fn first_copy(c: &Look<'_>) -> PartPose {
    let i = c.instances.first().unwrap_or(&ONE);
    let mut p = about_x(c.roll + i.roll);
    p.at = p.direction([0.0, c.radial, 0.0]);
    p.at = [0, 1, 2].map(|k| p.at[k] + i.offset[k]);
    p
}

/// The axes the rows of [`super::LockedFace`] are told in, as they lie in the
/// rocket: those of the first copy of `c`, from its fore end.
pub(super) fn own_axes(c: &Look<'_>) -> PartPose {
    then(&first_copy(c), &PartPose::moved([c.x_fore, 0.0, 0.0]))
}

/// What the first copy of `c` does to a copy of a component inside it
/// (`eval::replicate`): it is turned with the copy, and not with `c` itself.
fn held(c: &Look<'_>) -> PartPose {
    let i = c.instances.first().unwrap_or(&ONE);
    PartPose {
        at: first_copy(c).at,
        ..about_x(i.roll)
    }
}

/// Sine and cosine with the same bits on every platform, exact at quarter
/// turns. The series are summed until the next term is below the last bit.
fn sin_cos(angle: f64) -> (f64, f64) {
    let quarters = (angle / FRAC_PI_2).round();
    let x = angle - quarters * FRAC_PI_2;
    let mut terms = [1.0, x];
    let mut sums = terms;
    for n in 1..12 {
        for (odd, (t, sum)) in terms.iter_mut().zip(&mut sums).enumerate() {
            let k = f64::from(2 * n) + odd as f64;
            *t *= -x * x / (k * (k - 1.0));
            *sum += *t;
        }
    }
    let [c, s] = sums;
    match quarters.rem_euclid(4.0) as u8 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sines_are_right_and_quarter_turns_exact() {
        for i in -400..=400 {
            let a = f64::from(i) * 0.031;
            let (s, c) = sin_cos(a);
            assert!((s - a.sin()).abs() < 4e-16 * (1.0 + a.abs()), "sin {a}");
            assert!((c - a.cos()).abs() < 4e-16 * (1.0 + a.abs()), "cos {a}");
        }
        let at = |q: f64| sin_cos(q * FRAC_PI_2);
        assert_eq!(at(1.0), (1.0, 0.0));
        assert_eq!(at(2.0), (0.0, -1.0));
        assert_eq!(at(-1.0), (-1.0, 0.0));
        assert_eq!(at(4.0), (0.0, 1.0));
    }

    #[test]
    fn a_move_and_its_way_back_are_nothing() {
        let frame = PartFrame {
            origin: [0.1, -0.02, 0.03],
            x: [1.0, 0.1, 0.0],
            z: [0.0, 0.6, 0.8],
        };
        let f = of_axes(&frame).unwrap();
        let p = then(&f, &back(&f));
        for i in 0..3 {
            assert!(p.at[i].abs() < 1e-16);
            for k in 0..3 {
                let one = if i == k { 1.0 } else { 0.0 };
                assert!((p.turn[i][k] - one).abs() < 1e-15, "{p:?}");
            }
        }
        // Its z axis is kept, and its x axis squared to it.
        assert_eq!(f.direction([0.0, 0.0, 1.0]), [0.0, 0.6, 0.8]);
        let along = PartFrame {
            x: [0.0, 1.2, 1.6],
            ..frame
        };
        assert_eq!(of_axes(&along), None);
    }
}
