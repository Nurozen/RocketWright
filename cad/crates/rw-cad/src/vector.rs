//! The few vector operations the adapter needs on plain `[x, y, z]` numbers.

use solidcraft_kernel::api::{Vec2, Vec3};

pub type V3 = [f64; 3];

pub const X: V3 = [1.0, 0.0, 0.0];
pub const Y: V3 = [0.0, 1.0, 0.0];
pub const Z: V3 = [0.0, 0.0, 1.0];
pub const ORIGIN: V3 = [0.0; 3];

/// Two directions closer than this (as a sine) count as one, in radians: far
/// above rounding and far below anything a person draws.
pub const SAME_DIRECTION: f64 = 1e-9;

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: V3, k: f64) -> V3 {
    // `+ 0.0` keeps a negative zero out of files and hashes.
    a.map(|x| x * k + 0.0)
}

pub fn neg(a: V3) -> V3 {
    scale(a, -1.0)
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}

pub fn dist(a: V3, b: V3) -> f64 {
    len(sub(a, b))
}

/// `a` with length one; `None` when it has no direction. A direction along an
/// axis comes out exact.
pub fn unit(a: V3) -> Option<V3> {
    let l = len(a);
    (l.is_finite() && l > 1e-12).then(|| a.map(|x| x / l + 0.0))
}

/// The part of `a` square to the unit vector `n`, with length one.
pub fn squared(a: V3, n: V3) -> Option<V3> {
    let rest = sub(a, scale(n, dot(a, n)));
    (len(rest) > SAME_DIRECTION * len(a).max(1.0)).then(|| unit(rest))?
}

/// `a` turned about the unit vector `axis` by `degrees`, counter-clockwise.
/// Quarter turns are exact.
pub fn turned(a: V3, axis: V3, degrees: f64) -> V3 {
    let (sin, cos) = sin_cos(degrees);
    let along = scale(axis, dot(a, axis) * (1.0 - cos));
    add(add(scale(a, cos), scale(cross(axis, a), sin)), along).map(|x| x + 0.0)
}

fn sin_cos(degrees: f64) -> (f64, f64) {
    let turn = degrees.rem_euclid(360.0);
    if turn == 0.0 {
        (0.0, 1.0)
    } else if turn == 90.0 {
        (1.0, 0.0)
    } else if turn == 180.0 {
        (0.0, -1.0)
    } else if turn == 270.0 {
        (-1.0, 0.0)
    } else {
        turn.to_radians().sin_cos()
    }
}

/// The point of the line through `p` along the unit vector `d` nearest to `q`.
pub fn foot(q: V3, p: V3, d: V3) -> V3 {
    add(p, scale(d, dot(sub(q, p), d)))
}

pub fn vec3(a: V3) -> Vec3 {
    Vec3::from(a)
}

pub fn vec2(a: [f64; 2]) -> Vec2 {
    Vec2::new(a[0], a[1])
}

pub fn from_vec3(a: Vec3) -> V3 {
    <[f64; 3]>::from(a)
}

/// What upstream does with its own flat vectors, in a crate this one does not
/// name.
pub(crate) trait Flat: Sized {
    fn dot(self, o: Self) -> f64;
    /// More than nothing when `o` is to the left.
    fn cross(self, o: Self) -> f64;
    fn len(self) -> f64;
    fn dist(self, o: Self) -> f64;
    fn normalized(self) -> Option<Self>;
    /// A quarter turn to the left.
    fn perp(self) -> Self;
    fn angle(self) -> f64;
}

impl Flat for Vec2 {
    fn dot(self, o: Vec2) -> f64 {
        self.x * o.x + self.y * o.y
    }
    fn cross(self, o: Vec2) -> f64 {
        self.x * o.y - self.y * o.x
    }
    fn len(self) -> f64 {
        self.x.hypot(self.y)
    }
    fn dist(self, o: Vec2) -> f64 {
        (self - o).len()
    }
    fn normalized(self) -> Option<Vec2> {
        let l = self.len();
        (l.is_finite() && l > 1e-12).then(|| self / l)
    }
    fn perp(self) -> Vec2 {
        Vec2::new(-self.y, self.x)
    }
    fn angle(self) -> f64 {
        self.y.atan2(self.x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turns_are_exact() {
        assert_eq!(turned(X, Z, 90.0), Y);
        assert_eq!(turned(X, Z, -90.0), [0.0, -1.0, 0.0]);
        assert_eq!(turned(Y, X, 450.0), Z);
        let t = turned(X, Z, 30.0);
        assert!((t[0] - 0.75f64.sqrt()).abs() < 1e-15 && (t[1] - 0.5).abs() < 1e-15);
    }

    #[test]
    fn a_direction_along_the_normal_cannot_be_squared() {
        assert_eq!(squared(X, X), None);
        assert_eq!(squared([1.0, 1.0, 0.0], X), Some(Y));
    }
}
