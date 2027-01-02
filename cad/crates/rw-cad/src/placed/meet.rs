//! How two bodies meet: apart, touching, or with a volume in common.
//!
//! The kernel's boolean is asked in both orders and has to say the same twice,
//! because an answer of it can be wrong without an error. It is asked only where
//! faces touch: that costs a hundredth of it, and no volume is shared where no
//! face of one is near the other's but where one is wholly inside the other.

use rw_part::worker::Meets;
use solidcraft_kernel::{self as kernel, Body, BoolOp, FaceSurface, MeshTolerance, PointClass};

use super::Piece;
use crate::typed::matrix;
use crate::vector::{V3, add, dot, from_vec3, len, scale, sub, vec3};

/// Faces this near, in mm, touch.
const TOUCH: f64 = 1e-3;

/// Two volumes in mm³ this near, or a thousandth of them, are the same.
const SAME_VOLUME: f64 = 1e-3;

/// The common volume of two solids that only touch, for the kernel's rounding.
const NO_VOLUME: f64 = 1e-6;

/// What two solids share is contact when the boolean gives nothing for it and no
/// part of it is thicker than this, in mm. It is the tolerance the kernel gives
/// every body: at 1e-5 the boolean takes two faces for one, whichever of them is
/// in front, and at this it no longer does. A frame of a part is known to 1e-6.
const FILM: f64 = 2e-5;

/// A gap the kernel sees at once, in mm. One it can hardly tell from contact
/// costs it half a minute.
const CLEAR: f64 = 2e-6;

/// Two flats look at each other when the cosine between them is this near -1.
const FACING: f64 = 1e-12;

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

/// Whether the boxes of the two have a volume in common and not only a side.
pub fn overlapping(a: &Piece, b: &Piece) -> bool {
    let (Some(p), Some(q)) = (a.reach, b.reach) else {
        return false;
    };
    (0..3).all(|i| p.0[i] - q.1[i] < -TOUCH && q.0[i] - p.1[i] < -TOUCH)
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

/// The flat faces of a body, by number: outward normal and a point.
fn flats(a: &Body) -> Vec<(usize, V3, V3)> {
    (0..a.face_count())
        .filter_map(|f| match kernel::face_surface(a, f)? {
            FaceSurface::Plane { normal, point } => {
                Some((f, from_vec3(normal.into()), from_vec3(point)))
            }
            _ => None,
        })
        .collect()
}

/// Where `b` is in the way of `a` by a film: for flats that look at each other
/// in one plane, the way `b` has to go and how far.
fn films(a: &Body, b: &Body) -> Vec<(V3, f64)> {
    let (Some(p), Some(q)) = (a.face_boxes(), b.face_boxes()) else {
        return Vec::new();
    };
    let other = flats(b);
    let mut out = Vec::new();
    for (f, n, at) in flats(a) {
        for (g, m, on) in &other {
            let deep = dot(sub(at, *on), n);
            if dot(n, *m) < FACING - 1.0
                && (-CLEAR..=FILM).contains(&deep)
                && p[f].distance_to_box(&q[*g]) <= FILM
            {
                out.push((n, deep));
            }
        }
    }
    out
}

/// The least way that is `more` than far enough for all of `films`.
fn way_out(films: &[(V3, f64)], more: f64) -> Option<V3> {
    let short = |t: V3, (n, deep): &(V3, f64)| deep + more - dot(*n, t);
    let mut t = [0.0; 3];
    for _ in 0..100 {
        for f in films {
            t = add(t, scale(f.0, short(t, f).max(0.0)));
        }
    }
    let through = films.iter().all(|f| short(t, f) < 1e-3 * CLEAR);
    (through && len(t) <= FILM).then_some(t)
}

/// Whether what `a` and `b` share, of which the kernel has proof but no volume,
/// is a film that only the last digit of where they are has made.
///
/// `b` is moved out of the way by `t`, shorter than [`FILM`], and the kernel
/// asked again. If they now share nothing, no line along `t` was in both for
/// longer than `t`: a point `p` of both, as long as `p - t` is in `b` too, would
/// be a point of `a` in the moved `b`. So whatever they shared was thinner than
/// [`FILM`] everywhere, and a real overlap, or one missed elsewhere by the
/// boolean, cannot pass. How `t` was found does not matter for that: one that is
/// no good leaves the pair undecided.
fn only_a_film(a: &Body, b: &Body) -> bool {
    let films = films(a, b);
    // In a slot there is no room for a gap on either side.
    [CLEAR, 0.0].into_iter().any(|more| {
        let Some([x, y, z]) = way_out(&films, more).filter(|_| !films.is_empty()) else {
            return false;
        };
        let to = [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]];
        kernel::transform_matrix(b, matrix(&to))
            .is_ok_and(|b| kernel::interiors_disjoint(a, &b) == Some(true))
    })
}

/// A volume that two bodies have in common.
pub struct Shared {
    volume: f64,
    /// Its centre times its volume.
    moment: V3,
    piece: Piece,
}

impl Shared {
    pub fn new(volume: f64, at: V3, body: Body) -> Shared {
        Shared {
            volume,
            moment: scale(at, volume),
            piece: Piece::new(body, Vec::new()),
        }
    }
}

/// The volume of all of them and its centre. Bodies of one solid may be in one
/// place, and then so is what each of them shares: that is counted once.
pub fn together(all: Vec<Shared>) -> (f64, V3) {
    let mut apart: Vec<Shared> = Vec::new();
    for mut new in all {
        let mut i = 0;
        while let Some(old) = apart.get(i) {
            let Met::Overlap(v, at, _) = bodies(&old.piece, &new.piece) else {
                i += 1;
                continue;
            };
            let old = apart.swap_remove(i);
            new.volume += old.volume - v;
            new.moment = sub(add(new.moment, old.moment), scale(at, v));
            match kernel::boolean(&old.piece.body, &new.piece.body, BoolOp::Union) {
                Ok(Some(body)) => new.piece = Piece::new(body, Vec::new()),
                // The sum is right all the same; a third one that is where only
                // `old` was is then counted twice, as all of them were.
                _ => {}
            }
            i = 0;
        }
        apart.push(new);
    }
    let volume: f64 = apart.iter().map(|s| s.volume).sum();
    let moment = apart.iter().fold([0.0; 3], |m, s| add(m, s.moment));
    (volume, scale(moment, 1.0 / volume.max(f64::MIN_POSITIVE)))
}

/// How any body of `a` meets any of `b`.
pub fn solids(a: &[Piece], b: &[Piece]) -> Meets {
    let (mut touch, mut why) = (false, None);
    let mut all = Vec::new();
    for p in a {
        for q in b {
            match bodies(p, q) {
                Met::Apart => {}
                Met::Contact => match kernel::interiors_disjoint(&p.body, &q.body) {
                    Some(false) if !only_a_film(&p.body, &q.body) => {
                        why = Some("they share a volume the kernel cannot give".to_owned());
                    }
                    _ => touch = true,
                },
                Met::Overlap(v, at, body) => all.push(Shared::new(v, at, *body)),
                Met::Unsure(e) => why = Some(e),
            }
        }
    }
    let (volume, at) = together(all);
    match (volume > 0.0, why, touch) {
        // Something more may be shared, but this is.
        (true, _, _) => Meets::Overlap { volume, at },
        (false, Some(why), _) => Meets::NotChecked { why },
        (false, None, true) => Meets::Contact,
        (false, None, false) => Meets::Apart,
    }
}
