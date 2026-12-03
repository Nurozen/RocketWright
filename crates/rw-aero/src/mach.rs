//! Compressibility helpers and the Niskanen (2009) Mach extension: β, the
//! Prandtl factor, stagnation pressure, the Busemann coefficients, and the
//! transonic blends. Notation follows `docs/dev/literature-map.md`.

/// Ratio of specific heats of air (AT-08).
pub const GAMMA: f64 = 1.4;

/// Upper Mach bound of the subsonic fin formulas used by the transonic blend.
pub const SUBSONIC_LIMIT: f64 = 0.9;
/// Lower Mach bound of the supersonic (Busemann strip) fin formulas.
pub const SUPERSONIC_LIMIT: f64 = 1.5;

/// Compressibility parameter β = sqrt(|M² − 1|).
/// cite: niskanen-2009 eq 3.13 p 40
pub fn beta(mach: f64) -> f64 {
    (mach * mach - 1.0).abs().sqrt()
}

/// Prandtl factor P_G = 1/sqrt(1 − M²) (M < 1).
/// cite: niskanen-2009 eq 3.14 p 40
pub fn prandtl(mach: f64) -> f64 {
    1.0 / beta(mach.min(0.999_999))
}

/// Stagnation-to-dynamic pressure ratio q_stag/q.
/// cite: niskanen-2009 eq B.1 p 116
pub fn stagnation_pressure_ratio(mach: f64) -> f64 {
    let m = mach.abs();
    if m < 1.0 {
        1.0 + m * m / 4.0 + m.powi(4) / 40.0
    } else {
        1.84 - 0.76 / m.powi(2) + 0.166 / m.powi(4) + 0.035 / m.powi(6)
    }
}

/// Blunt-cylinder (stagnation) pressure drag C_D•,stag = 0.85 q_stag/q, on
/// the cylinder's frontal area.
/// cite: niskanen-2009 eq B.2 p 117
pub fn stagnation_cd(mach: f64) -> f64 {
    0.85 * stagnation_pressure_ratio(mach)
}

/// Busemann third-order coefficients `[K_1, K_2, K_3]` for M > 1. K_3 keeps
/// the −12 M² term that niskanen-2009 eq 3.44 drops (literature-map Errata).
/// cite: barrowman-1967 eq 3-7 p 13-14
pub fn busemann(mach: f64) -> [f64; 3] {
    let m = mach.max(1.0 + 1e-9);
    let b = beta(m);
    let g = GAMMA;
    let (m2, m4) = (m * m, m.powi(4));
    let k1 = 2.0 / b;
    let k2 = ((g + 1.0) * m4 - 4.0 * b * b) / (4.0 * b.powi(4));
    let k3 =
        ((g + 1.0) * m.powi(8) + (2.0 * g * g - 7.0 * g - 5.0) * m.powi(6) + 10.0 * (g + 1.0) * m4
            - 12.0 * m2
            + 8.0)
            / (6.0 * b.powi(7));
    [k1, k2, k3]
}

/// Exact second-order Busemann coefficient C_2 of the single-face series
/// C_P = K_1 η + C_2 η² + K_3 η³:
/// C_2 = ((γ + 1) M⁴ − 4 β²)/(2 β⁴). barrowman-1967 (3-7) prints K_2 with
/// 4 β⁴ in the denominator, half of this (literature-map Errata); the
/// two-face flat-plate load does not see it because the η² terms cancel, so
/// [`busemann`] keeps the printed K_2. A section whose two faces are inclined
/// to each other (a wedge) does see it, and takes this value.
/// cite: barrowman-1967 eq 3-7 p 13-14
pub fn busemann_c2(mach: f64) -> f64 {
    let m = mach.max(1.0 + 1e-9);
    let b = beta(m);
    ((GAMMA + 1.0) * m.powi(4) - 4.0 * b * b) / (2.0 * b.powi(4))
}

/// Largest wedge half-angle the series terms are evaluated at (10°). Against
/// the exact oblique shock the third-order C_P is within 0.5 % at 10° for
/// M 2-3, +1.1 % at M 4.3 and −5.9 % at M 1.5; a thicker strip (short chord
/// near a pointed tip) is held at this angle (parity-log model choices).
pub const WEDGE_HALF_ANGLE_LIMIT: f64 = 10.0 * std::f64::consts::PI / 180.0;

/// Half-angle δ of a single-wedge strip of trailing-edge thickness t and
/// chord c: atan(t/(2c)), at most [`WEDGE_HALF_ANGLE_LIMIT`]. Zero when the
/// thickness is zero, whatever the chord.
/// cite: n/a pure geometry (wedge half-angle from thickness and chord)
pub fn wedge_half_angle(thickness: f64, chord: f64) -> f64 {
    if thickness <= 0.0 {
        return 0.0;
    }
    if chord <= 0.0 {
        return WEDGE_HALF_ANGLE_LIMIT;
    }
    let delta = (thickness / (2.0 * chord)).atan();
    if delta > WEDGE_HALF_ANGLE_LIMIT {
        WEDGE_HALF_ANGLE_LIMIT
    } else {
        delta
    }
}

/// Surface pressure coefficient of a face turned into the flow by δ:
/// C_P = K_1 δ + C_2 δ² + K_3 δ³ (third-order Busemann series, attached
/// shock), with the exact C_2 of [`busemann_c2`].
/// cite: barrowman-1967 eq 3-7 p 13-14
pub fn compression_cp(mach: f64, delta: f64) -> f64 {
    let [k1, _, k3] = busemann(mach);
    delta * (k1 + delta * (busemann_c2(mach) + delta * k3))
}

/// Extra secant slope ΔC_P/η of a strip whose two faces are each inclined δ
/// to the chord plane (a single wedge), over the flat plate's
/// [`flat_plate_strip_secant`]: 4 C_2 δ + 6 K_3 δ². The windward face sits
/// at δ + η and the leeward at δ − η, so
/// ΔC_P = C_P(δ + η) − C_P(δ − η) = η [2(K_1 + K_3 η²) + 4 C_2 δ + 6 K_3 δ²]
/// ((33a)-(33d) with ζ_L = δ on both faces). Exactly zero at δ = 0.
/// cite: barrowman-1967 eq 33a-33d p 98
/// cite: barrowman-1967 eq 3-7 p 13-14
pub fn wedge_strip_secant(mach: f64, delta: f64) -> f64 {
    let [_, _, k3] = busemann(mach);
    4.0 * busemann_c2(mach) * delta + 6.0 * k3 * delta * delta
}

/// Incidence above which the K_3 term of the strip load is held (17.5°).
/// Against the exact shock-expansion flat plate for M 1.5-4.3 with the shock
/// attached, the third-order series 2(K_1 η + K_3 η³) is at most +5.9 % high
/// up to here (M 4.3, 17.5°). On the low side it is −3.0 % at M 1.5, 10°, and
/// under-predicts by up to about 14 % in the last degree or two before shock
/// detachment for M 1.5-1.8 (−13.7 % at M 1.5, 12.1°; −14.0 % at M 1.7,
/// 17.0°; −5.2 % at M 1.8, 17.5°). Beyond this incidence the η³ term grows
/// without limit (+22 % at 30°, M 4.3), so the secant slope
/// 2(K_1 + K_3 η²) is frozen here (parity-log model choices).
pub const SERIES_INCIDENCE_LIMIT: f64 = 17.5 * std::f64::consts::PI / 180.0;

/// Pressure difference across a flat-plate strip at incidence η, both faces
/// summed: ΔC_P = C_P(+η) − C_P(−η) = 2 η (K_1 + K_3 η_c²), with
/// η_c = min(|η|, [`SERIES_INCIDENCE_LIMIT`]). Each face takes the
/// Busemann series K_1 η + K_2 η² + K_3 η³ (K* = 0, no upstream shock) at its
/// own signed inclination: the windward face at +η, the leeward at −η
/// ((33a)-(33d) with ζ = 0), and the strip load is the sum over the regions of
/// both faces (8). K_2 cancels. niskanen-2009 (3.48), (3.49), (3.72) apply one
/// face's C_P as the whole load, half of this at small η (literature-map Errata).
/// Below the limit this is 2(K_1 η + K_3 η³); above it the load stays
/// continuous and grows linearly in η.
/// cite: barrowman-1967 eq 8 p 96
/// cite: barrowman-1967 eq 33a-33d p 98
/// cite: barrowman-1967 eq 1 p 92
pub fn flat_plate_strip_dcp(mach: f64, eta: f64) -> f64 {
    eta * flat_plate_strip_secant(mach, eta)
}

/// Secant slope ΔC_P/η of [`flat_plate_strip_dcp`], 2(K_1 + K_3 η_c²) with
/// η_c = min(|η|, [`SERIES_INCIDENCE_LIMIT`]); finite at η = 0 (the Ackeret
/// 4/β).
/// cite: barrowman-1967 eq 8 p 96
/// cite: barrowman-1967 eq 33a-33d p 98
pub fn flat_plate_strip_secant(mach: f64, eta: f64) -> f64 {
    let [k1, _, k3] = busemann(mach);
    let held = eta.abs().min(SERIES_INCIDENCE_LIMIT);
    2.0 * (k1 + k3 * held * held)
}

/// Cubic Hermite interpolant on `[x0, x1]` through `(x0, y0)` with slope `d0`
/// and `(x1, y1)` with slope `d1`. Used for the transonic blends, whose end
/// conditions the sources state as value and slope constraints.
/// cite: n/a numerical interpolation (cubic Hermite basis)
pub fn hermite(x: f64, x0: f64, x1: f64, y0: f64, d0: f64, y1: f64, d1: f64) -> f64 {
    let h = x1 - x0;
    let t = ((x - x0) / h).clamp(0.0, 1.0);
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * y0
        + (t3 - 2.0 * t2 + t) * h * d0
        + (-2.0 * t3 + 3.0 * t2) * y1
        + (t3 - t2) * h * d1
}

/// C¹ interpolant of node values `v` on the uniform grid `m0 + i dm` at
/// `mach` (clamped to the grid): cubic Hermite segments with
/// central-difference node slopes, second-order one-sided at the two ends
/// (first-order when the grid has two nodes). Returns (value, slope in Mach).
/// Used for the terms tabulated over Mach when the model is built.
/// cite: n/a numerical interpolation (cubic Hermite on a uniform grid)
pub fn table_hermite(v: &[f64], m0: f64, dm: f64, mach: f64) -> (f64, f64) {
    if v.is_empty() {
        return (0.0, 0.0);
    }
    if v.len() == 1 || dm <= 0.0 || dm.is_nan() {
        return (v[0], 0.0);
    }
    let last = v.len() - 1;
    let slope = |i: usize| {
        if last < 2 {
            (v[last] - v[0]) / (last as f64 * dm)
        } else if i == 0 {
            (-3.0 * v[0] + 4.0 * v[1] - v[2]) / (2.0 * dm)
        } else if i == last {
            (3.0 * v[last] - 4.0 * v[last - 1] + v[last - 2]) / (2.0 * dm)
        } else {
            (v[i + 1] - v[i - 1]) / (2.0 * dm)
        }
    };
    let t = ((mach - m0) / dm).clamp(0.0, last as f64);
    let i = (t.floor() as usize).min(last - 1);
    let (x0, x1) = (m0 + dm * i as f64, m0 + dm * (i + 1) as f64);
    let m = mach.clamp(x0, x1);
    let (s0, s1) = (slope(i), slope(i + 1));
    let value = hermite(m, x0, x1, v[i], s0, v[i + 1], s1);
    let u = (m - x0) / dm;
    let u2 = u * u;
    let d = ((6.0 * u2 - 6.0 * u) * v[i]
        + (3.0 * u2 - 4.0 * u + 1.0) * dm * s0
        + (-6.0 * u2 + 6.0 * u) * v[i + 1]
        + (3.0 * u2 - 2.0 * u) * dm * s1)
        / dm;
    (value, d)
}

/// Blends a subsonic law (valid to [`SUBSONIC_LIMIT`]) and a supersonic law
/// (valid from [`SUPERSONIC_LIMIT`]) with a C¹ cubic in M, matching value and
/// slope at both ends. The thesis prints no transonic rule for fin C_Nα or
/// roll damping; this mirrors its fin-CP blend (eq 3.36), which is likewise a
/// polynomial fixed by value and slope constraints.
/// cite: niskanen-2009 eq 3.36 p 37
pub fn transonic_blend(mach: f64, sub: impl Fn(f64) -> f64, sup: impl Fn(f64) -> f64) -> f64 {
    let (a, b) = (SUBSONIC_LIMIT, SUPERSONIC_LIMIT);
    if mach <= a {
        return sub(mach);
    }
    if mach >= b {
        return sup(mach);
    }
    let h = 1e-5;
    let da = (sub(a) - sub(a - h)) / h;
    let db = (sup(b + h) - sup(b)) / h;
    hermite(mach, a, b, sub(a), da, sup(b), db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beta_and_prandtl() {
        assert!((beta(0.6) - 0.8).abs() < 1e-12);
        assert!((beta(1.25) - 0.75).abs() < 1e-12);
        assert!((prandtl(0.6) - 1.25).abs() < 1e-12);
    }

    #[test]
    fn stagnation_ratio_is_continuous_at_mach_one() {
        // B.1 both branches at M = 1: 1 + 1/4 + 1/40 = 1.275; 1.84 − 0.76 + 0.166 + 0.035 = 1.281.
        assert!((stagnation_pressure_ratio(1.0 - 1e-12) - 1.275).abs() < 1e-9);
        assert!((stagnation_pressure_ratio(1.0) - 1.281).abs() < 1e-12);
        assert!((stagnation_cd(0.0) - 0.85).abs() < 1e-12);
    }

    #[test]
    fn busemann_first_order_is_ackeret_half() {
        let [k1, k2, k3] = busemann(2.0);
        let b = 3.0_f64.sqrt();
        assert!((k1 - 2.0 / b).abs() < 1e-12);
        // K2 at M = 2: ((2.4)(16) − 4·3)/(4·9) = 26.4/36.
        assert!((k2 - 26.4 / 36.0).abs() < 1e-12);
        // K3 at M = 2 with the −12M² term: (2.4·256 + (3.92 − 9.8 − 5)·64 + 24·16 − 48 + 8)/(6 b⁷).
        let num = 2.4 * 256.0 + (2.0 * 1.96 - 9.8 - 5.0) * 64.0 + 24.0 * 16.0 - 48.0 + 8.0;
        assert!((k3 - num / (6.0 * b.powi(7))).abs() < 1e-12);
    }

    #[test]
    fn wedge_series_hand_values_at_mach_two() {
        // M 2, γ = 1.4, β² = 3: K_1 = 2/√3 = 1.1547005,
        // C_2 = (2.4·16 − 12)/(2·9) = 26.4/18 = 1.4666667 (twice the printed
        // K_2 = 26.4/36), K_3 = 0.9340244.
        let [k1, k2, k3] = busemann(2.0);
        let c2 = busemann_c2(2.0);
        assert!((c2 - 26.4 / 18.0).abs() < 1e-12);
        assert!((c2 - 2.0 * k2).abs() < 1e-12);
        assert!((k1 - 1.154_700_5).abs() < 1e-7 && (k3 - 0.934_024_4).abs() < 1e-7);
        // Half-angle of a wedge with t/c = 0.08: atan(0.04) = 0.0399787 rad.
        let d = wedge_half_angle(0.08, 1.0);
        assert!((d - 0.039_978_7).abs() < 1e-7);
        // C_P = 1.1547005·0.0399787 + 1.4666667·0.00159830 + 0.9340244·6.38977e-5
        //     = 0.0461634 + 0.0023442 + 0.0000597 = 0.0485673.
        assert!((compression_cp(2.0, d) - 0.048_567_3).abs() < 1e-6);
        // Secant slope: flat 2 K_1 = 2.3094011; wedge adds
        // 4·1.4666667·0.0399787 + 6·0.9340244·0.00159830 = 0.2345417 + 0.0089571,
        // total 2.5528999.
        let flat = flat_plate_strip_secant(2.0, 0.0);
        assert!((flat - 2.309_401_1).abs() < 1e-7);
        assert!((flat + wedge_strip_secant(2.0, d) - 2.552_899_9).abs() < 2e-6);
        // Face by face: ΔC_P = C_P(δ + η) − C_P(δ − η) of the full series.
        for m in [1.6_f64, 2.0, 4.3] {
            for eta in [1e-3_f64, 0.02, 0.1] {
                let faces = compression_cp(m, d + eta) - compression_cp(m, d - eta);
                let model = eta * (flat_plate_strip_secant(m, eta) + wedge_strip_secant(m, d));
                assert!(
                    (model - faces).abs() <= 1e-12 * faces.abs(),
                    "M={m} η={eta}"
                );
            }
            // No thickness, no extra lift, to the last bit.
            assert_eq!(wedge_strip_secant(m, 0.0), 0.0);
            assert_eq!(wedge_strip_secant(m, wedge_half_angle(0.0, 0.0)), 0.0);
        }
    }

    #[test]
    fn wedge_half_angle_is_capped() {
        assert_eq!(wedge_half_angle(0.0, 0.1), 0.0);
        assert_eq!(wedge_half_angle(0.0, 0.0), 0.0);
        // t/(2c) = tan 10° is the last uncapped strip.
        let lim = WEDGE_HALF_ANGLE_LIMIT;
        assert!((wedge_half_angle(2.0 * lim.tan(), 1.0) - lim).abs() < 1e-12);
        assert_eq!(wedge_half_angle(1.0, 1.0), lim);
        assert_eq!(wedge_half_angle(0.003, 0.0), lim);
        assert!((lim.to_degrees() - 10.0).abs() < 1e-12);
    }

    #[test]
    fn strip_dcp_is_odd_with_no_eta_squared_term() {
        for m in [1.6_f64, 2.0, 3.5] {
            let [k1, k2, k3] = busemann(m);
            for eta in [0.01_f64, 0.05, 0.2] {
                let (p, n) = (flat_plate_strip_dcp(m, eta), flat_plate_strip_dcp(m, -eta));
                assert_eq!(p, -n, "M={m} η={eta}: not odd");
                // Face by face: windward C_P(+η) minus leeward C_P(−η) of the
                // full series, K_2 included; the K_2 η² terms cancel.
                let face = |e: f64| k1 * e + k2 * e * e + k3 * e * e * e;
                let faces = face(eta) - face(-eta);
                assert!((p - faces).abs() <= 1e-14 * faces.abs(), "M={m} η={eta}");
            }
            // Even part is zero, so no η² term survives.
            let even = flat_plate_strip_dcp(m, 0.1) + flat_plate_strip_dcp(m, -0.1);
            assert_eq!(even, 0.0);
            assert_eq!(flat_plate_strip_dcp(m, 0.0), 0.0);
        }
    }

    #[test]
    fn strip_dcp_literal_and_incidence_limit() {
        // M 2, η = 0.1: K_1 = 2/√3 = 1.1547005, K_3 = 262.08/(6·3^3.5) = 0.9340244,
        // ΔC_P = 2(0.11547005 + 0.00093402) = 0.23280816.
        assert!((flat_plate_strip_dcp(2.0, 0.1) - 0.232_808_16).abs() < 1e-8);
        // Above the limit the secant slope ΔC_P/η is constant, and the load is
        // continuous through the limit.
        let lim = SERIES_INCIDENCE_LIMIT;
        for m in [1.5_f64, 2.0, 4.3] {
            let secant = |e: f64| flat_plate_strip_dcp(m, e) / e;
            let at = secant(lim);
            assert!((secant(lim * (1.0 - 1e-9)) - at).abs() < 1e-8 * at, "M={m}");
            for e in [0.4_f64, 0.8, 1.2, std::f64::consts::FRAC_PI_2] {
                assert!((secant(e) - at).abs() <= 1e-14 * at, "M={m} η={e}");
                assert_eq!(flat_plate_strip_dcp(m, -e), -flat_plate_strip_dcp(m, e));
            }
            // Below it the full series applies.
            let [k1, _, k3] = busemann(m);
            let e = 0.25;
            let series = 2.0 * (k1 * e + k3 * e * e * e);
            assert!((flat_plate_strip_dcp(m, e) - series).abs() <= 1e-14 * series);
        }
    }

    #[test]
    fn hermite_matches_end_conditions() {
        let f = |x: f64| hermite(x, 1.0, 2.0, 3.0, -1.0, 5.0, 2.0);
        assert!((f(1.0) - 3.0).abs() < 1e-12 && (f(2.0) - 5.0).abs() < 1e-12);
        let h = 1e-6;
        assert!(((f(1.0 + h) - f(1.0)) / h + 1.0).abs() < 1e-4);
        assert!(((f(2.0) - f(2.0 - h)) / h - 2.0).abs() < 1e-4);
    }

    #[test]
    fn busemann_flat_plate_is_ackeret_lift() {
        // Checks only that the two-face flat-plate slope flat_plate_strip_dcp(M, α)/α
        // tends to the Ackeret 4/β (= 2·K₁). It does not exercise the fin CNα code.
        // ΔC_P has no η² term, so the residual at α = 1e-10 is 2·K₃·α², far
        // below the 1e-7 tolerance.
        for m in [2.0_f64, 3.0] {
            let alpha = 1e-10_f64;
            let net = flat_plate_strip_dcp(m, alpha) / alpha;
            let ackeret = 4.0 / beta(m);
            assert!(
                (net - ackeret).abs() < 1e-7,
                "M={m}: net={net} ackeret={ackeret}"
            );
        }
    }

    #[test]
    fn blend_is_continuous() {
        let sub = |m: f64| 1.0 / beta(m);
        let sup = |m: f64| 2.0 / beta(m);
        for m in [SUBSONIC_LIMIT, SUPERSONIC_LIMIT] {
            let lo = transonic_blend(m - 1e-9, sub, sup);
            let hi = transonic_blend(m + 1e-9, sub, sup);
            assert!((lo - hi).abs() < 1e-6, "{m}: {lo} vs {hi}");
        }
    }

    #[test]
    fn table_hermite_exact_derivative_and_guards() {
        assert_eq!(table_hermite(&[], 1.0, 0.5, 1.2), (0.0, 0.0));
        assert_eq!(table_hermite(&[3.5], 1.0, 0.5, 1.2), (3.5, 0.0));
        assert_eq!(table_hermite(&[1.0, 2.0], 1.0, 0.0, 1.2), (1.0, 0.0));
        // 2-node linear grid.
        let (v, d) = table_hermite(&[2.0, 5.0], 1.0, 0.5, 1.25);
        assert!((v - 3.5).abs() < 1e-14 && (d - 6.0).abs() < 1e-14);
        // Quadratic f(x) = x^2 - 2x + 3: central & 3-point one-sided slopes are exact.
        let m0 = 1.5;
        let dm = 0.25;
        let vals: Vec<f64> = (0..6)
            .map(|i| {
                let x = m0 + dm * i as f64;
                x * x - 2.0 * x + 3.0
            })
            .collect();
        for x in [1.5, 1.63, 2.0, 2.41, 2.75] {
            let (v, d) = table_hermite(&vals, m0, dm, x);
            assert!((v - (x * x - 2.0 * x + 3.0)).abs() < 1e-13, "x={x}: v={v}");
            assert!((d - (2.0 * x - 2.0)).abs() < 1e-13, "x={x}: d={d}");
        }
    }
}
