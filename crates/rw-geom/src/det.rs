//! Deterministic transcendental math for part export.
//!
//! Exported files are compared by sha256 across macOS arm64, Linux x86_64 and
//! wasm32. Platform `f64::sin`, `cos`, `acos`, `powf` and friends call the host
//! C library, whose last bits differ between those targets, so everything that
//! samples a typed contour or evaluates a solid tree goes through this module
//! instead. It wraps the pure-Rust `libm` crate (built without its
//! architecture-specific paths), which runs the same instructions everywhere.
//!
//! `+ - * /`, `sqrt`, `abs`, `floor`, `ceil` and `round` are exact under
//! IEEE 754 and need no wrapper; [`sqrt`] is here only so callers have one
//! place to look.
//!
//! The older display and mass paths (`nose.rs`, `profile.rs`, `frames.rs`)
//! keep platform math: their outputs and goldens do not change.

/// Sine of `x` (radians).
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn sin(x: f64) -> f64 {
    libm::sin(x)
}

/// Cosine of `x` (radians).
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn cos(x: f64) -> f64 {
    libm::cos(x)
}

/// `(sin x, cos x)`.
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn sin_cos(x: f64) -> (f64, f64) {
    libm::sincos(x)
}

/// Tangent of `x` (radians).
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn tan(x: f64) -> f64 {
    libm::tan(x)
}

/// Arcsine, in `[-pi/2, pi/2]`; NaN outside `[-1, 1]`.
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn asin(x: f64) -> f64 {
    libm::asin(x)
}

/// Arccosine, in `[0, pi]`; NaN outside `[-1, 1]`.
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn acos(x: f64) -> f64 {
    libm::acos(x)
}

/// Arctangent, in `[-pi/2, pi/2]`.
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn atan(x: f64) -> f64 {
    libm::atan(x)
}

/// Angle of the point `(x, y)` from +x, in `[-pi, pi]`.
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

/// `x` raised to the power `y` (the deterministic `powf`).
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn pow(x: f64, y: f64) -> f64 {
    libm::pow(x, y)
}

/// `e` raised to the power `x`.
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn exp(x: f64) -> f64 {
    libm::exp(x)
}

/// Natural logarithm.
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn ln(x: f64) -> f64 {
    libm::log(x)
}

/// Square root. IEEE 754 requires it correctly rounded, so the platform
/// instruction is already identical on every target.
/// cite: n/a IEEE 754 square root, no physics
#[must_use]
pub fn sqrt(x: f64) -> f64 {
    x.sqrt()
}

/// `sqrt(x^2 + y^2)` without overflow.
/// cite: n/a wrapper over the pure-Rust libm, no physics
#[must_use]
pub fn hypot(x: f64, y: f64) -> f64 {
    libm::hypot(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bit patterns are the point: this test runs on every CI target, so a
    /// platform whose result differs in the last bit fails here first. Each
    /// value is also the correctly rounded one (checked once against 400-bit
    /// arithmetic), so a pattern here is not just what one machine printed.
    #[test]
    fn det_values_are_pinned() {
        let cases: [(&str, f64, u64); 12] = [
            ("sin(1)", sin(1.0), 0x3FEA_ED54_8F09_0CEE),
            ("cos(1)", cos(1.0), 0x3FE1_4A28_0FB5_068C),
            ("sin(1e6)", sin(1.0e6), 0xBFD6_664B_2568_D867),
            ("tan(0.7)", tan(0.7), 0x3FEA_F406_C2FC_78AE),
            ("asin(0.3)", asin(0.3), 0x3FD3_8015_9E14_F6FF),
            ("acos(0.3)", acos(0.3), 0x3FF4_41F5_ECBE_EF59),
            ("atan(2.5)", atan(2.5), 0x3FF3_0B6D_796A_4DA8),
            ("atan2(1,-2)", atan2(1.0, -2.0), 0x4005_6C6E_7397_F5AE),
            ("pow(0.37,0.75)", pow(0.37, 0.75), 0x3FDE_5CB0_1D61_50F3),
            ("exp(-1.25)", exp(-1.25), 0x3FD2_5618_372A_584F),
            ("ln(7.5)", ln(7.5), 0x4000_1E85_798E_B9A3),
            (
                "hypot(3e-9,4e-9)",
                hypot(3.0e-9, 4.0e-9),
                0x3E35_798E_E230_8C3A,
            ),
        ];
        for (name, got, want) in cases {
            assert_eq!(
                got.to_bits(),
                want,
                "{name} = {got:e} has bits {:#018X}",
                got.to_bits()
            );
        }
    }

    #[test]
    fn det_sin_cos_agree_with_the_pair() {
        for i in 0..200 {
            let x = -9.0 + 0.09 * f64::from(i);
            let (s, c) = sin_cos(x);
            assert_eq!(s.to_bits(), sin(x).to_bits(), "sin({x})");
            assert_eq!(c.to_bits(), cos(x).to_bits(), "cos({x})");
        }
    }

    #[test]
    fn det_stays_within_an_ulp_of_the_platform() {
        // A wrong wrapper (degrees, swapped arguments) would be far off; the
        // last bit is allowed to differ, which is why this module exists.
        let close = |a: f64, b: f64| (a - b).abs() <= 4.0 * f64::EPSILON * b.abs().max(1.0);
        for i in 1..100 {
            let x = 0.031 * f64::from(i);
            assert!(close(sin(x), x.sin()));
            assert!(close(cos(x), x.cos()));
            assert!(close(tan(x.min(1.5)), x.min(1.5).tan()));
            assert!(close(atan(x), x.atan()));
            assert!(close(atan2(x, -1.5), x.atan2(-1.5)));
            assert!(close(exp(x), x.exp()));
            assert!(close(ln(x), x.ln()));
            assert!(close(pow(x, 0.75), x.powf(0.75)));
            assert!(close(hypot(x, 2.0), x.hypot(2.0)));
            let u = x / 3.1;
            assert!(close(asin(u), u.asin()));
            assert!(close(acos(u), u.acos()));
            assert_eq!(sqrt(x).to_bits(), x.sqrt().to_bits());
        }
    }
}
