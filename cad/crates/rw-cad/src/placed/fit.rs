//! How a solid fits in a bore.

use rw_part::worker::{Bore, BoreFit};
use solidcraft_kernel::{self as kernel, BoolOp, FaceSurface};

use super::Piece;
use crate::place::Frame;
use crate::typed::{inverse, matrix, moved};
use crate::vector::{ORIGIN, V3, X, Y, Z, cross, dist, from_vec3, len, squared, sub, unit, vec3};

/// A solid that sticks out by less than this, in mm, does not.
const FLUSH: f64 = 1e-6;

/// The bore's own axes: x from its start to its end.
fn axes(bore: &Bore) -> Option<([[f64; 4]; 3], f64)> {
    let along = unit(sub(bore.to, bore.from))?;
    let up = squared(Y, along).or_else(|| squared(Z, along))?;
    let f = Frame {
        origin: bore.from,
        x: along,
        y: up,
        z: cross(along, up),
    };
    let row = |i: usize| [f.x[i], f.y[i], f.z[i], f.origin[i]];
    Some(([row(0), row(1), row(2)], dist(bore.from, bore.to)))
}

/// The point of `p` farthest from the x axis between 0 and `length`, and how
/// far that is; `None` where nothing of it is there.
fn farthest(p: &Piece, length: f64, beyond: bool) -> Result<Option<(f64, V3)>, String> {
    let said = |e: kernel::KernelError| e.to_string();
    let (min, max) = p.reach.ok_or("the kernel gives no box for it")?;
    let around = (1..3)
        .map(|i| min[i].abs().max(max[i].abs()))
        .fold(0.0, f64::hypot);
    // A wider tube round it all: what of the solid is nearest to its wall is
    // farthest from the axis.
    let wide = 1.2 * around + 1.0;
    let mut body = p.body.clone();
    if beyond {
        let room = kernel::cylinder(vec3(ORIGIN), vec3(X), wide, length).map_err(said)?;
        match kernel::boolean(&body, &room, BoolOp::Intersect).map_err(said)? {
            Some(b) => body = b,
            None => return Ok(None),
        }
    }
    let before = vec3([-wide, 0.0, 0.0]);
    let tube = kernel::cylinder(before, vec3(X), wide, length + 2.0 * wide).map_err(said)?;
    let round = |f: &usize| {
        matches!(
            kernel::face_surface(&tube, *f),
            Some(FaceSurface::Cylinder { .. })
        )
    };
    let wall: Vec<usize> = (0..tube.face_count()).filter(round).collect();
    let all: Vec<usize> = (0..body.face_count()).collect();
    let near = kernel::faces_closest(&body, &all, &tube, &wall).map_err(said)?;
    let near = near.ok_or("the kernel gives no distance to the wall")?;
    // The nearest point says it again.
    let (at, out) = (from_vec3(near.from), wide - near.distance);
    if (len([0.0, at[1], at[2]]) - out).abs() > 1e-6 * wide {
        return Err("the kernel's distance to the wall is not that of its point".to_owned());
    }
    Ok(Some((out, at)))
}

/// # Errors
/// Why it cannot be told.
pub fn fit(id: &str, pieces: &[Piece], bore: &Bore) -> Result<BoreFit, String> {
    let (home, length) = axes(bore)
        .filter(|_| bore.radius > 0.0)
        .ok_or("the bore has no length or no radius")?;
    let local = matrix(&inverse(&home));
    let mut beyond = [0.0f64; 2];
    let mut out: Option<(f64, V3)> = None;
    for p in pieces {
        let body = kernel::transform_matrix(&p.body, local).map_err(|e| e.to_string())?;
        let p = Piece::new(body, Vec::new());
        let (min, max) = p.reach.ok_or("the kernel gives no box for it")?;
        let own = [-min[0], max[0] - length].map(|d| if d > FLUSH { d } else { 0.0 });
        beyond = [beyond[0].max(own[0]), beyond[1].max(own[1])];
        if let Some(far) = farthest(&p, length, own != [0.0; 2])?
            && out.is_none_or(|(r, _)| far.0 > r)
        {
            out = Some(far);
        }
    }
    let (r, at) = out.ok_or_else(|| format!("nothing of `{id}` is between the bore's ends"))?;
    Ok(BoreFit {
        clearance: bore.radius - r,
        at: moved(&home, at),
        beyond,
    })
}
