//! Appearance (R2.5): renderer presets and their PBR parameters.
//!
//! `appearance = { preset, color, roughness, metalness, transmission,
//! refractive_index, tint, emission, emission_strength }`.
//! The evaluated model keeps the appearance as written; [`resolve`] gives
//! the PBR parameters (preset values, then explicit fields on top) for flat
//! check renders and as the base the viewport refines (M3.1). Display data,
//! not physics. Faces and bodies of a custom part can look unlike the rest
//! of it: [`face`].

use serde::{Deserialize, Serialize};

use super::Check;
use crate::diag;
use crate::types::{Appearance, AppearancePreset, PartLook};

/// Metallic-roughness PBR parameters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pbr {
    /// Base color, sRGB.
    pub color: [u8; 3],
    pub roughness: f64,
    pub metalness: f64,
    pub transmission: f64,
    /// Index of refraction, for what is clear.
    pub refractive_index: f64,
    /// The colour of light that went through, sRGB; white changes nothing.
    pub tint: [u8; 3],
    /// The colour given off, sRGB; black gives off none.
    pub emission: [u8; 3],
    /// 1 is as bright as white paper in daylight; 0 without an emission.
    pub emission_strength: f64,
}

/// The preset used when a component has no appearance.
pub const DEFAULT_PRESET: AppearancePreset = AppearancePreset::CompositeWhite;

/// PBR parameters of a preset.
pub const fn preset_pbr(p: AppearancePreset) -> Pbr {
    use AppearancePreset as P;
    let (color, roughness, metalness, transmission) = match p {
        P::CompositeWhite => ([0xf2, 0xf1, 0xed], 0.45, 0.0, 0.0),
        P::CompositeGray => ([0x8a, 0x8d, 0x91], 0.5, 0.0, 0.0),
        P::CarbonFiber => ([0x1c, 0x1d, 0x20], 0.35, 0.1, 0.0),
        P::AluminiumBrushed => ([0xc9, 0xcc, 0xd1], 0.3, 1.0, 0.0),
        P::SteelMachined => ([0xa7, 0xab, 0xb0], 0.35, 1.0, 0.0),
        P::ClearPolycarbonate => ([0xf5, 0xf8, 0xfa], 0.05, 0.0, 0.9),
        P::NylonOrange => ([0xff, 0x6a, 0x1a], 0.7, 0.0, 0.0),
        P::PcbGreen => ([0x1f, 0x6f, 0x3a], 0.45, 0.0, 0.0),
        P::BlackGloss => ([0x0d, 0x0d, 0x0f], 0.1, 0.0, 0.0),
        P::KraftPaper => ([0xb9, 0x8b, 0x5a], 0.85, 0.0, 0.0),
        P::Wood => ([0xc3, 0x9a, 0x63], 0.75, 0.0, 0.0),
    };
    Pbr {
        color,
        roughness,
        metalness,
        transmission,
        refractive_index: match p {
            P::ClearPolycarbonate => 1.585,
            _ => 1.5,
        },
        tint: [0xff; 3],
        emission: [0; 3],
        emission_strength: 0.0,
    }
}

/// `#rrggbb` → bytes.
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// The PBR parameters of an appearance: the preset (default
/// [`DEFAULT_PRESET`]) with any explicit, valid fields applied on top.
pub fn resolve(a: Option<&Appearance>) -> Pbr {
    let p = preset_pbr(a.and_then(|a| a.preset).unwrap_or(DEFAULT_PRESET));
    a.map_or(p, |a| over(p, a))
}

/// The PBR parameters of the face `face` of the body `body` of a custom part,
/// whose component looks like `component`.
pub fn face(component: Option<&Appearance>, looks: &[PartLook], body: &str, face: &str) -> Pbr {
    let named = |l: &&PartLook| !face.is_empty() && l.faces.iter().any(|n| n == face);
    let entry = (looks.iter().find(named))
        .or_else(|| looks.iter().find(|l| l.bodies.iter().any(|n| n == body)));
    let p = resolve(component);
    entry.map_or(p, |l| over(p, &l.look))
}

/// `p` with the explicit, valid fields of `a` in place of its own.
fn over(mut p: Pbr, a: &Appearance) -> Pbr {
    if let Some(c) = a.color.as_deref().and_then(parse_hex) {
        p.color = c;
    }
    let unit = |v: Option<f64>| v.filter(|v| (0.0..=1.0).contains(v));
    if let Some(v) = unit(a.roughness) {
        p.roughness = v;
    }
    if let Some(v) = unit(a.metalness) {
        p.metalness = v;
    }
    if let Some(v) = unit(a.transmission) {
        p.transmission = v;
    }
    if let Some(v) = a.refractive_index.filter(|v| INDEX.contains(v)) {
        p.refractive_index = v;
    }
    if let Some(c) = a.tint.as_deref().and_then(parse_hex) {
        p.tint = c;
    }
    if let Some(c) = a.emission.as_deref().and_then(parse_hex) {
        p.emission = c;
        p.emission_strength = if c == [0; 3] { 0.0 } else { 1.0 };
    }
    if let Some(v) = a.emission_strength.filter(|v| STRENGTH.contains(v))
        && p.emission != [0; 3]
    {
        p.emission_strength = v;
    }
    p
}

/// What an index of refraction can be: air to beyond diamond.
const INDEX: std::ops::RangeInclusive<f64> = 1.0..=3.0;
const STRENGTH: std::ops::RangeInclusive<f64> = 0.0..=f64::MAX;

pub(crate) fn check(chk: &mut Check, a: Option<&Appearance>) {
    let Some(a) = a else { return };
    for (k, c) in [
        ("color", &a.color),
        ("tint", &a.tint),
        ("emission", &a.emission),
    ] {
        if let Some(c) = c
            && parse_hex(c).is_none()
        {
            chk.push(
                diag::E_APPEARANCE,
                &format!("appearance/{k}"),
                format!("`{}.appearance.{k}` is {c:?}, not `#rrggbb`", chk.id),
                "write a hex color, e.g. \"#ff6a1a\"",
            );
        }
    }
    for (k, v, range, words) in [
        ("roughness", a.roughness, 0.0..=1.0, "between 0 and 1"),
        ("metalness", a.metalness, 0.0..=1.0, "between 0 and 1"),
        ("transmission", a.transmission, 0.0..=1.0, "between 0 and 1"),
        (
            "refractive_index",
            a.refractive_index,
            INDEX,
            "between 1 and 3",
        ),
        (
            "emission_strength",
            a.emission_strength,
            STRENGTH,
            "0 or more",
        ),
    ] {
        if let Some(v) = v
            && !range.contains(&v)
        {
            chk.push(
                diag::E_APPEARANCE,
                &format!("appearance/{k}"),
                format!("`{}.appearance.{k}` is {v}; it must be {words}", chk.id),
                format!("set `{k}` to a number {words}"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;

    #[test]
    fn every_preset_is_in_range() {
        let all: [AppearancePreset; 11] = [
            AppearancePreset::CompositeWhite,
            AppearancePreset::CompositeGray,
            AppearancePreset::CarbonFiber,
            AppearancePreset::AluminiumBrushed,
            AppearancePreset::SteelMachined,
            AppearancePreset::ClearPolycarbonate,
            AppearancePreset::NylonOrange,
            AppearancePreset::PcbGreen,
            AppearancePreset::BlackGloss,
            AppearancePreset::KraftPaper,
            AppearancePreset::Wood,
        ];
        for p in all {
            let x = preset_pbr(p);
            for v in [x.roughness, x.metalness, x.transmission] {
                assert!((0.0..=1.0).contains(&v), "{p:?}");
            }
        }
        assert_eq!(
            preset_pbr(AppearancePreset::AluminiumBrushed).metalness,
            1.0
        );
        assert!(preset_pbr(AppearancePreset::ClearPolycarbonate).transmission > 0.5);
    }

    #[test]
    fn explicit_fields_override_the_preset() {
        let a = Appearance {
            preset: Some(AppearancePreset::NylonOrange),
            color: Some("#102030".into()),
            roughness: Some(0.2),
            transmission: Some(3.0),
            ..Appearance::default()
        };
        let p = resolve(Some(&a));
        assert_eq!(p.color, [0x10, 0x20, 0x30]);
        assert_eq!(p.roughness, 0.2);
        assert_eq!(p.transmission, 0.0, "out-of-range values are ignored");
        assert_eq!((p.emission, p.emission_strength), ([0; 3], 0.0));
        assert_eq!(resolve(None), preset_pbr(DEFAULT_PRESET));
        assert_eq!(parse_hex("#FFa000"), Some([255, 160, 0]));
        assert_eq!(parse_hex("ffa000"), None);
        assert_eq!(parse_hex("#ffa00"), None);
    }

    #[test]
    fn a_face_looks_as_its_entry_then_its_body_then_the_component_says() {
        let of = |color: &str| Appearance {
            color: Some(color.into()),
            ..Appearance::default()
        };
        let strip = PartLook {
            bodies: vec!["f1".into()],
            look: of("#ffffff"),
            ..PartLook::default()
        };
        let window = PartLook {
            faces: vec!["f5:base".into(), "f5:base@f6(1)".into()],
            look: Appearance {
                emission: Some("#3366ff".into()),
                ..of("#ffffff")
            },
            ..PartLook::default()
        };
        let looks = [strip, window];
        let part = Appearance {
            roughness: Some(0.3),
            emission_strength: Some(2.0),
            ..of("#101010")
        };
        let face = |body: &str, name: &str| face(Some(&part), &looks, body, name);
        let lit = face("f1", "f5:base@f6(1)");
        assert_eq!(
            (lit.emission, lit.emission_strength),
            ([0x33, 0x66, 0xff], 1.0)
        );
        assert_eq!((lit.color, lit.roughness), ([255; 3], 0.3));
        // Another face of the strip, one that has no lasting name, and one of
        // another body.
        for name in ["f5:side", ""] {
            assert_eq!(face("f1", name).color, [255; 3]);
            assert_eq!(face("f1", name).emission_strength, 0.0);
        }
        assert_eq!(face("f2", "f2:side").color, [0x10; 3]);
    }

    #[test]
    fn clear_and_glowing_are_kept_and_checked() {
        let clear = |more: &str| {
            model(&format!(
                "[c.body]\ntype = \"body_tube\"\nlength = \"300 mm\"\nod = \"25 mm\"\nthickness = \"1 mm\"\nappearance = {{ preset = \"clear_polycarbonate\", {more} }}\n"
            ))
        };
        let m = clear(
            "refractive_index = 1.49, tint = \"#ccffcc\", emission = \"#ff0000\", emission_strength = 0.5",
        );
        assert!(codes(&m).is_empty(), "{:?}", codes(&m));
        let p = resolve(comp(&m, "body").appearance.as_ref());
        assert_eq!((p.refractive_index, p.tint), (1.49, [0xcc, 0xff, 0xcc]));
        assert_eq!((p.emission, p.emission_strength), ([255, 0, 0], 0.5));
        for (more, field) in [
            ("refractive_index = 0.9", "refractive_index"),
            ("tint = \"green\"", "tint"),
            ("emission = \"#ff\"", "emission"),
            ("emission_strength = -1", "emission_strength"),
        ] {
            let at = format!("/c/body/appearance/{field}");
            assert_diag(&clear(more), "RW-E066", &at);
        }
    }

    #[test]
    fn appearance_is_kept_and_checked() {
        let m = model(
            r##"
[c.body]
type = "body_tube"
length = "300 mm"
od = "25 mm"
thickness = "1 mm"
appearance = { preset = "aluminium_brushed", color = "#c0c0c0" }

[c.fins]
type = "trapezoidal_fin_set"
attach = { to = "body.aft", at = "root_te" }
count = 3
root_chord = "50 mm"
tip_chord = "30 mm"
span = "30 mm"
sweep = "20 mm"
thickness = "2 mm"
appearance = { color = "orange", roughness = 1.5 }
"##,
        );
        let body = comp(&m, "body");
        assert_eq!(
            body.appearance.as_ref().unwrap().preset,
            Some(AppearancePreset::AluminiumBrushed)
        );
        assert_diag(&m, "RW-E066", "/c/fins/appearance/color");
        assert_diag(&m, "RW-E066", "/c/fins/appearance/roughness");
        assert!(!codes(&m).iter().any(|(_, p)| p.starts_with("/c/body")));
    }
}
