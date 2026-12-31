//! How two bodies meet: apart, touching, or with a volume in common.
//!
//! The kernel's boolean is asked in both orders and has to say the same twice,
//! because an answer of it can be wrong without an error. It is asked only where
//! faces touch: that costs a hundredth of it, and no volume is shared where no
//! face of one is near the other's but where one is wholly inside the other.

use rw_part::worker::Meets;
use solidcraft_kernel::{self as kernel, Body, BoolOp, MeshTolerance, PointClass};

use super::Piece;
use crate::vector::{V3, add, from_vec3, scale, vec3};

/// Faces this near, in mm, touch.
const TOUCH: f64 = 1e-3;

/// Two volumes in mm³ this near, or a thousandth of them, are the same.
const SAME_VOLUME: f64 = 1e-3;

/// The common volume of two solids that only touch, for the kernel's rounding.
const NO_VOLUME: f64 = 1e-6;

pub enum Met {
    Apart,
    Contact,
    /// The common volume, its centre, and the body itself.
    Overlap(f64, V3, Box<Body>),
    /// Why it cannot be told.
    Unsure(String),
}

pub fn apart(a: &Piece, b: &Piece) -> bool {
    let (Some(p), Some(q)) = (a.reach, b.reach) else {
        return false;
    };
    (0..3).any(|i| p.0[i] - q.1[i] > TOUCH || q.0[i] - p.1[i] > TOUCH)
}

/// At least one point of every closed surface `a` has.
fn some_points(a: &Body) -> Result<Vec<V3>, String> {
    let mut out: Vec<V3> = (0..)
        .map_while(|i| a.vertex_point(i))
        .map(from_vec3)
        .collect();
    let (topology, faces) = (a.topology(), a.face_count());
    let mut bare = vec![true; faces];
    for e in 0..topology.edge_count() {
        for f in topology.edge_faces(e) {
            if let Some(b) = bare.get_mut(f) {
                *b = false;
            }
        }
    }
    // A ball or a ring may have no edge at all.
    if out.is_empty() || bare.contains(&true) {
        let mesh = a.mesh(&MeshTolerance::chord(0.1));
        let mesh = mesh.map_err(|e| e.to_string())?;
        for (t, f) in mesh.triangles.iter().zip(&mesh.tri_face) {
            if let Some(b) = bare.get_mut(*f as usize)
                && (*b || out.is_empty())
            {
                *b = false;
                out.push(V3::from(mesh.positions[t[0] as usize]));
            }
        }
    }
    if out.is_empty() {
        return Err("no point of the solid is known".to_owned());
    }
    Ok(out)
}

fn reaches_into(a: &Body, b: &Body) -> Result<bool, String> {
    let points: Vec<_> = some_points(a)?.into_iter().map(vec3).collect();
    let said = b.classify_points(&points).map_err(|e| e.to_string())?;
    Ok(said.contains(&PointClass::Inside))
}

type Common = Option<(f64, V3, Box<Body>)>;

fn common(a: &Body, b: &Body) -> Result<Common, String> {
    let said = |e: kernel::KernelError| e.to_string();
    let Some(body) = kernel::boolean(a, b, BoolOp::Intersect).map_err(said)? else {
        return Ok(None);
    };
    let mass = kernel::measure_mass(&body).map_err(said)?;
    if !(mass.volume.is_finite() && mass.volume >= 0.0) {
        return Err(format!("what they share measures {} mm³", mass.volume));
    }
    Ok(Some((
        mass.volume,
        from_vec3(mass.centroid),
        Box::new(body),
    )))
}

/// The kernel's proof that two solids share nothing costs seconds of a pin in
/// its own hole, so only `solids` asks for it.
pub fn bodies(a: &Piece, b: &Piece) -> Met {
    if apart(a, b) {
        return Met::Apart;
    }
    let (a, b) = (&a.body, &b.body);
    match a.touches_within(b, TOUCH) {
        Err(e) => return Met::Unsure(e.to_string()),
        Ok(None) => return Met::Unsure("the kernel cannot say whether they touch".to_owned()),
        Ok(Some(false)) => match (reaches_into(a, b), reaches_into(b, a)) {
            (Ok(false), Ok(false)) => return Met::Apart,
            (Err(e), _) | (_, Err(e)) => return Met::Unsure(e),
            _ => {}
        },
        Ok(Some(true)) => {}
    }
    match (common(a, b), common(b, a)) {
        (Err(e), _) | (_, Err(e)) => Met::Unsure(e),
        (Ok(one), Ok(other)) => {
            let volume = |c: &Common| c.as_ref().map_or(0.0, |c| c.0);
            let (v, w) = (volume(&one), volume(&other));
            if (v - w).abs() > SAME_VOLUME.max(1e-3 * v.max(w)) {
                return Met::Unsure(format!(
                    "they share {v:.4} mm³ asked one way and {w:.4} mm³ asked the other"
                ));
            }
            let more = if v >= w { one } else { other };
            match more {
                Some((v, at, body)) if v > NO_VOLUME => Met::Overlap(v, at, body),
                _ => Met::Contact,
            }
        }
    }
}

/// How any body of `a` meets any of `b`.
pub fn solids(a: &[Piece], b: &[Piece]) -> Meets {
    let (mut touch, mut why) = (false, None);
    let (mut volume, mut moment) = (0.0, [0.0; 3]);
    for p in a {
        for q in b {
            match bodies(p, q) {
                Met::Apart => {}
                Met::Contact => match kernel::interiors_disjoint(&p.body, &q.body) {
                    Some(false) => {
                        why = Some("they share a volume the kernel cannot give".to_owned());
                    }
                    _ => touch = true,
                },
                Met::Overlap(v, at, _) => {
                    volume += v;
                    moment = add(moment, scale(at, v));
                }
                Met::Unsure(e) => why = Some(e),
            }
        }
    }
    match (volume > 0.0, why, touch) {
        // Something more may be shared, but this is.
        (true, _, _) => Meets::Overlap {
            volume,
            at: scale(moment, 1.0 / volume),
        },
        (false, Some(why), _) => Meets::NotChecked { why },
        (false, None, true) => Meets::Contact,
        (false, None, false) => Meets::Apart,
    }
}
