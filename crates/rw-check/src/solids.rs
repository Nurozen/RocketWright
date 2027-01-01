//! What the CAD worker measured on the solids of the custom parts and what
//! they sit in, as a check has it: which of it is an error or a warning.
//!
//! The numbers come from outside (`rw-project` asks the worker for them); this
//! has the limits and the words. Two solids that touch are in no diagnostic,
//! and one that could not be checked is always in one.

use rw_model::Diagnostic;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::diag::{self, diag};

/// Where the numbers of [`SolidsReport`] stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SolidsState {
    /// Everything is answered.
    #[default]
    Done,
    /// The CAD worker is not through: what is missing is in no diagnostic yet.
    Pending,
    /// There is no CAD worker to ask, so nothing that is missing is checked.
    Unavailable,
}

/// The solids of the placed custom parts: how they meet each other and the
/// components near them, how they fit their tubes, and their walls. Made by the
/// CAD worker after the rest of the check.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SolidsReport {
    pub state: SolidsState,
    /// Every two solids that are near enough to touch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meetings: Vec<SolidMeeting>,
    /// Each copy of a part in the bore of the tube it is in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fits: Vec<SolidFit>,
    /// The holes marked `keep_clear`, and those a call asked about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<SolidOpening>,
    /// The thinnest wall and the size of each part that is printed: one with a
    /// material and no stated mass.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub walls: Vec<SolidWall>,
}

impl SolidsReport {
    /// Leaves what is said of the component `id`.
    pub fn keep_only(&mut self, id: &str) {
        let is = |r: &SolidRef| r.component == id;
        self.meetings.retain(|m| is(&m.a) || is(&m.b));
        self.fits.retain(|f| is(&f.a));
        self.openings
            .retain(|o| is(&o.a) || o.ends.iter().any(|e| e.by.iter().any(|c| is(&c.b))));
        self.walls.retain(|w| w.component == id);
    }
}

/// A component, or one of its copies.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct SolidRef {
    pub component: String,
    /// Counted from 1, for a component with several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<u32>,
}

impl std::fmt::Display for SolidRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}`", self.component)?;
        self.copy.map_or(Ok(()), |n| write!(f, " (copy {n})"))
    }
}

/// How two solids are to one another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SolidMeets {
    Apart,
    /// They touch and share nothing, or less than the project's threshold.
    Contact,
    Overlap,
    NotChecked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SolidMeeting {
    pub a: SolidRef,
    pub b: SolidRef,
    pub how: SolidMeets,
    /// What they share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "volume"))]
    pub volume: Option<f64>,
    /// The middle of what they share: from the nose tip, and off the axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub at: Option<[f64; 3]>,
    /// Why it was not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SolidFit {
    pub a: SolidRef,
    /// The component whose bore it is in.
    pub tube: String,
    /// The least that is left between the part and any wall around it, over its
    /// whole length: the bore of `tube`, and every coupler, shoulder, ring and
    /// other custom part around the part there. `wall` says which. Below zero
    /// the part does not fit: by how much too far out it reaches, by how much it
    /// or the other part is too wide for a hole of the two, or how deep it is in
    /// something that has no bore around it. A wall that tapers, as
    /// inside a nose cone, is not counted. Absent when it was not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub clearance: Option<f64>,
    /// What `clearance` is to: `tube`, or what is nearer to the part than that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<SolidRef>,
    /// What is left between the part and the bore of `tube` alone, as if it were
    /// bare.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub tube_clearance: Option<f64>,
    /// How far it reaches out of the front and the rear end of the tube.
    #[serde(default)]
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub beyond: [f64; 2],
    /// Which of these ends has nothing after it: a part that reaches out there
    /// is outside the rocket.
    #[serde(default)]
    pub open: [bool; 2],
    /// Where it is closest to `wall`, or farthest out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub at: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SolidOpening {
    pub a: SolidRef,
    /// The part's name for the hole's wall.
    pub face: String,
    /// The hole is marked `keep_clear` in the part.
    pub keep_clear: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub diameter: Option<f64>,
    /// Both ends of the hole. Empty when it was not checked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends: Vec<SolidOpeningEnd>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SolidOpeningEnd {
    /// The middle of the hole's mouth.
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub at: [f64; 3],
    /// Whether something is in the way within 5 mm of it. Absent when that could
    /// not be told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covered: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by: Vec<SolidCover>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_checked: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SolidCover {
    /// The part itself, when the hole does not go through it.
    pub b: SolidRef,
    /// From the mouth to where it begins.
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub gap: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SolidWall {
    /// The first component that places the part at these sizes.
    pub component: String,
    /// Absent when it was not measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub thickness: Option<f64>,
    /// The faces it is between, by the part's names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<[String; 2]>,
    /// The part's box, in its own axes.
    #[schemars(extend("x-unit-dimension" = "length"))]
    pub size: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// What a project holds its parts to, in SI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolidLimits {
    /// Less shared volume than this is contact.
    pub interference: f64,
    /// The least room between a part and any wall around it; 0: any.
    pub clearance: f64,
    pub min_wall: f64,
    pub bed: [f64; 3],
}

impl Default for SolidLimits {
    fn default() -> Self {
        Self {
            interference: 0.01e-9,
            clearance: 0.0,
            // As an export of a typed component for printing has them.
            min_wall: 0.8e-3,
            bed: [0.256; 3],
        }
    }
}

/// A micrometre: what is closer than that to a limit is at it.
const TOUCH: f64 = 1e-6;

/// The diagnostics of `r`.
///
/// cite: n/a limits on measured solids, no physics
#[must_use]
pub fn solid_diags(r: &SolidsReport, limits: &SolidLimits) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut unchecked = |component: &str, what: String, why: &str| {
        out.push(diag(
            diag::W_SOLIDS_UNCHECKED,
            Some(format!("/c/{component}")),
            format!("not checked: {what}: {why}"),
            "This is not a pass. Repair the part or component it names, or look at the two \
             yourself."
                .into(),
        ));
    };
    for m in &r.meetings {
        if m.how == SolidMeets::NotChecked {
            let what = format!("whether {} and {} share space", m.a, m.b);
            unchecked(&m.a.component, what, because(&m.why));
        }
    }
    for f in &r.fits {
        if f.clearance.is_none() {
            let what = format!("whether {} fits the bore of `{}`", f.a, f.tube);
            unchecked(&f.a.component, what, because(&f.why));
        }
    }
    for o in r.openings.iter().filter(|o| o.keep_clear) {
        let what = format!("whether the opening `{}` of {} is clear", o.face, o.a);
        if o.ends.is_empty() {
            unchecked(&o.a.component, what, because(&o.why));
        } else if let Some(why) = (o.ends.iter())
            .filter(|e| e.covered.is_none())
            .find_map(|e| e.not_checked.first())
        {
            unchecked(&o.a.component, what, why);
        }
    }
    for w in &r.walls {
        if w.thickness.is_none() {
            let what = format!("how thin the walls of `{}` are", w.component);
            unchecked(&w.component, what, because(&w.why));
        }
    }
    if r.state == SolidsState::Unavailable {
        let what = "the solids of the custom parts".to_owned();
        out.push(Diagnostic {
            path: None,
            ..diag(
                diag::W_SOLIDS_UNCHECKED,
                None,
                format!("not checked: {what}: there is no CAD worker to measure them"),
                "This is not a pass: interference, fit, walls and features that do not build are \
                 missing from this check. \
                 `rw cad doctor` says why."
                    .into(),
            )
        });
    }
    for m in &r.meetings {
        if m.how != SolidMeets::Overlap {
            continue;
        }
        let at = m.at.map_or_else(String::new, place);
        out.push(diag(
            diag::E_SOLIDS_OVERLAP,
            Some(format!("/c/{}", m.a.component)),
            format!(
                "{} and {} share {} mm^3{at}",
                m.a,
                m.b,
                number(m.volume.unwrap_or(0.0) * 1e9)
            ),
            "Move one of them, or change its shape, so that they touch at most. If one is \
             pressed or glued into the other, model the hole at its real size."
                .into(),
        ));
    }
    for f in &r.fits {
        let own = f.tube_clearance.or(f.clearance);
        let Some(own) = own else {
            continue;
        };
        let nearest = f.wall.as_ref().is_none_or(|w| w.component == f.tube);
        let wall = match &f.wall {
            Some(w) if !nearest => w.to_string(),
            _ => format!("`{}`", f.tube),
        };
        let at = f.at.map_or_else(String::new, place);
        // What it runs into inside the tube is interference, and told as that.
        if own < -TOUCH {
            let at = if nearest { at.as_str() } else { "" };
            out.push(diag(
                diag::E_PART_BORE_FIT,
                Some(format!("/c/{}", f.a.component)),
                format!(
                    "{} does not fit the bore of `{}`: it reaches {} mm beyond the wall{at}",
                    f.a,
                    f.tube,
                    number(-own * 1e3)
                ),
                "Make the part narrower, or move it toward the axis of the tube.".into(),
            ));
        } else if let Some(clearance) = f.clearance
            && (-TOUCH..limits.clearance - TOUCH).contains(&clearance)
        {
            out.push(diag(
                diag::W_PART_CLEARANCE,
                Some(format!("/c/{}", f.a.component)),
                format!(
                    "{} has {} mm to the wall of {wall}, less than the {} mm this project asks \
                     for{at}",
                    f.a,
                    number(clearance * 1e3),
                    number(limits.clearance * 1e3)
                ),
                "Make the part narrower, or change `clearance` in the `[cad]` table of \
                 rocketwright.toml."
                    .into(),
            ));
        }
        for (i, end) in ["front", "rear"].into_iter().enumerate() {
            if f.open[i] && f.beyond[i] > TOUCH {
                out.push(diag(
                    diag::E_PART_BORE_FIT,
                    Some(format!("/c/{}", f.a.component)),
                    format!(
                        "{} does not fit in `{}`: it reaches {} mm out of the {end} end, where \
                         the rocket ends",
                        f.a,
                        f.tube,
                        number(f.beyond[i] * 1e3)
                    ),
                    "Make the part shorter, or move it into the tube.".into(),
                ));
            }
        }
    }
    for o in r.openings.iter().filter(|o| o.keep_clear) {
        for e in &o.ends {
            // A hole that ends in its own part has no mouth there.
            if e.by.iter().any(|by| by.b == o.a) {
                continue;
            }
            for by in &e.by {
                let gap = match by.gap {
                    g if g < TOUCH => "right at its mouth".to_owned(),
                    g => format!("{} mm from its mouth", number(g * 1e3)),
                };
                out.push(diag(
                    diag::W_OPENING_COVERED,
                    Some(format!("/c/{}", o.a.component)),
                    format!(
                        "the opening `{}` of {}, which is to be kept clear, is covered by {}, \
                         {gap}{}",
                        o.face,
                        o.a,
                        by.b,
                        place(e.at)
                    ),
                    "Move or turn one of them, or move the hole.".into(),
                ));
            }
        }
    }
    for w in &r.walls {
        if let Some(t) = w.thickness
            && t < limits.min_wall - TOUCH
        {
            let between = (w.faces.as_ref()).map_or_else(String::new, |[a, b]| {
                if a == b {
                    format!(", at `{a}`")
                } else {
                    format!(", between `{a}` and `{b}`")
                }
            });
            out.push(diag(
                diag::W_PART_THIN_WALL,
                Some(format!("/c/{}", w.component)),
                format!(
                    "the thinnest wall of `{}` is {} mm{between}, thinner than {} mm, the least \
                     this project prints",
                    w.component,
                    number(t * 1e3),
                    number(limits.min_wall * 1e3)
                ),
                "Make the wall thicker, or change `min_wall` in the `[cad]` table of \
                 rocketwright.toml to what your printer can do."
                    .into(),
            ));
        }
        if !fits_bed(w.size, limits.bed) {
            let text = |v: [f64; 3]| v.map(|x| number(x * 1e3)).join(" x ");
            out.push(diag(
                diag::W_PART_TOO_BIG,
                Some(format!("/c/{}", w.component)),
                format!(
                    "`{}` is {} mm, larger than the {} mm printer bed whichever side it stands on",
                    w.component,
                    text(w.size),
                    text(limits.bed)
                ),
                "Split the part, or give your printer's size as `bed` in the `[cad]` table of \
                 rocketwright.toml."
                    .into(),
            ));
        }
    }
    out
}

/// That the part `document` comes out without `failed`, its features that do not
/// build, each with its name and why. `component`: the first that places it so.
///
/// cite: n/a words for what the CAD worker said, no physics
#[must_use]
pub fn failed_features(
    component: Option<&str>,
    document: &str,
    failed: &[(String, String)],
) -> Diagnostic {
    let each: Vec<String> = (failed.iter())
        .map(|(name, why)| format!("`{name}`: {}", why.trim_end_matches('.')))
        .collect();
    let what = match component {
        Some(c) => format!("`{c}` places the part `{document}`, which"),
        None => format!("the part `{document}`"),
    };
    let them = if each.len() == 1 { "it" } else { "them" };
    diag(
        diag::E_PART_FEATURE,
        component.map(|c| format!("/c/{c}/document")),
        format!("{what} comes out without {}", each.join("; ")),
        format!("Mend or delete {them} with part_edit; `part_get` says more of each."),
    )
}

/// Whether a box fits on the bed on one of its sides, turned as it needs to be.
fn fits_bed(size: [f64; 3], bed: [f64; 3]) -> bool {
    let wide = |a: f64, b: f64| (a.max(b), a.min(b));
    let (a, b) = wide(bed[0], bed[1]);
    (0..3).any(|up| {
        let (p, q) = wide(size[(up + 1) % 3], size[(up + 2) % 3]);
        let flat = p <= a + TOUCH && q <= b + TOUCH;
        // A long narrow one from corner to corner: the least width of a bed `a`
        // long that takes it.
        let square = p * p + q * q;
        let turned = p > a
            && q <= b
            && (2.0 * p * q * a + (p * p - q * q) * (square - a * a).max(0.0).sqrt()) / square
                <= b + TOUCH;
        size[up] <= bed[2] + TOUCH && (flat || turned)
    })
}

fn because(why: &Option<String>) -> &str {
    why.as_deref().unwrap_or("the CAD worker gave no reason")
}

/// `, 812.3 mm from the nose tip and 24 mm off the axis`.
fn place([x, y, z]: [f64; 3]) -> String {
    format!(
        ", {} mm from the nose tip and {} mm off the axis",
        number(x * 1e3),
        number(y.hypot(z) * 1e3)
    )
}

/// Three decimals at most, and never `-0`.
fn number(v: f64) -> String {
    let text = format!("{v:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    match text {
        "-0" => "0".to_owned(),
        t => t.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(component: &str) -> SolidRef {
        SolidRef {
            component: component.into(),
            copy: None,
        }
    }

    fn meeting(how: SolidMeets) -> SolidMeeting {
        SolidMeeting {
            a: one("sled"),
            b: SolidRef {
                component: "rail".into(),
                copy: Some(2),
            },
            how,
            volume: (how == SolidMeets::Overlap).then_some(12.345e-9),
            at: (how == SolidMeets::Overlap).then_some([0.5, 0.003, 0.004]),
            why: (how == SolidMeets::NotChecked).then(|| "two answers that differ".into()),
        }
    }

    fn fit() -> SolidFit {
        SolidFit {
            a: one("sled"),
            tube: "bay".into(),
            clearance: Some(0.0002),
            wall: Some(one("bay")),
            tube_clearance: Some(0.0002),
            beyond: [0.0; 2],
            open: [false; 2],
            at: None,
            why: None,
        }
    }

    fn wall() -> SolidWall {
        SolidWall {
            component: "sled".into(),
            thickness: Some(0.0008),
            faces: Some(["f1:start".into(), "f1:end".into()]),
            size: [0.2, 0.05, 0.03],
            why: None,
        }
    }

    fn opening(
        covered: Option<bool>,
        by: Vec<SolidCover>,
        not_checked: Vec<String>,
    ) -> SolidOpening {
        SolidOpening {
            a: one("sled"),
            face: "f7:side".into(),
            keep_clear: true,
            diameter: Some(0.004),
            ends: vec![SolidOpeningEnd {
                at: [0.4, 0.0, 0.02],
                covered,
                by,
                not_checked,
            }],
            why: None,
        }
    }

    #[track_caller]
    fn said(edit: impl FnOnce(&mut SolidsReport), limits: &SolidLimits) -> Vec<(String, String)> {
        let mut r = SolidsReport::default();
        edit(&mut r);
        let all = solid_diags(&r, limits);
        all.into_iter().map(|d| (d.code, d.message)).collect()
    }

    fn usual(edit: impl FnOnce(&mut SolidsReport)) -> Vec<(String, String)> {
        said(edit, &SolidLimits::default())
    }

    #[track_caller]
    fn is(got: &[(String, String)], code: &str, message: &str) {
        assert_eq!(got, [(code.to_owned(), message.to_owned())]);
    }

    #[test]
    fn interference_has_its_volume_and_contact_is_silent() {
        for how in [SolidMeets::Apart, SolidMeets::Contact] {
            assert_eq!(usual(|r| r.meetings = vec![meeting(how)]), []);
        }
        is(
            &usual(|r| r.meetings = vec![meeting(SolidMeets::Overlap)]),
            "RW-E158",
            "`sled` and `rail` (copy 2) share 12.345 mm^3, 500 mm from the nose tip and 5 mm off \
             the axis",
        );
    }

    #[test]
    fn a_part_that_does_not_fit_says_by_how_much() {
        assert_eq!(usual(|r| r.fits = vec![fit()]), []);
        let wide = SolidFit {
            clearance: Some(-0.0003),
            tube_clearance: Some(-0.0003),
            ..fit()
        };
        is(
            &usual(|r| r.fits = vec![wide]),
            "RW-E159",
            "`sled` does not fit the bore of `bay`: it reaches 0.3 mm beyond the wall",
        );
        // What it runs into in there is told as interference, and not again.
        let blocked = SolidFit {
            clearance: Some(-0.0003),
            wall: Some(one("coupler")),
            ..fit()
        };
        assert_eq!(usual(|r| r.fits = vec![blocked]), []);
        // Out of an end that another tube goes on from is no fault.
        let long = |open| SolidFit {
            beyond: [0.0, 0.004],
            open: [true, open],
            ..fit()
        };
        assert_eq!(usual(|r| r.fits = vec![long(false)]), []);
        is(
            &usual(|r| r.fits = vec![long(true)]),
            "RW-E159",
            "`sled` does not fit in `bay`: it reaches 4 mm out of the rear end, where the rocket \
             ends",
        );
    }

    #[test]
    fn a_clearance_is_asked_for_only_where_the_project_has_one() {
        let limits = SolidLimits {
            clearance: 0.0005,
            ..SolidLimits::default()
        };
        is(
            &said(|r| r.fits = vec![fit()], &limits),
            "RW-W154",
            "`sled` has 0.2 mm to the wall of `bay`, less than the 0.5 mm this project asks for",
        );
        // The wall it names is the nearest one.
        let near = SolidFit {
            wall: Some(one("coupler")),
            tube_clearance: Some(0.003),
            ..fit()
        };
        is(
            &said(|r| r.fits = vec![near], &limits),
            "RW-W154",
            "`sled` has 0.2 mm to the wall of `coupler`, less than the 0.5 mm this project asks \
             for",
        );
    }

    #[test]
    fn a_covered_opening_names_what_covers_it() {
        let by = |id: &str| SolidCover {
            b: one(id),
            gap: 0.0025,
        };
        assert_eq!(
            usual(|r| r.openings = vec![opening(Some(false), vec![], vec![])]),
            []
        );
        // A blind hole ends in its own part.
        assert_eq!(
            usual(|r| r.openings = vec![opening(Some(true), vec![by("sled"), by("bay")], vec![])]),
            []
        );
        is(
            &usual(|r| r.openings = vec![opening(Some(true), vec![by("bay")], vec![])]),
            "RW-W155",
            "the opening `f7:side` of `sled`, which is to be kept clear, is covered by `bay`, 2.5 \
             mm from its mouth, 400 mm from the nose tip and 20 mm off the axis",
        );
        let asked = SolidOpening {
            keep_clear: false,
            ..opening(Some(true), vec![by("bay")], vec![])
        };
        assert_eq!(usual(|r| r.openings = vec![asked]), []);
    }

    #[test]
    fn a_wall_and_a_size_are_held_to_the_printer() {
        assert_eq!(usual(|r| r.walls = vec![wall()]), []);
        let thin = SolidWall {
            thickness: Some(0.0004),
            ..wall()
        };
        is(
            &usual(|r| r.walls = vec![thin]),
            "RW-W156",
            "the thinnest wall of `sled` is 0.4 mm, between `f1:start` and `f1:end`, thinner than \
             0.8 mm, the least this project prints",
        );
        // On its side it fits.
        let limits = SolidLimits {
            bed: [0.06, 0.04, 0.25],
            ..SolidLimits::default()
        };
        assert_eq!(said(|r| r.walls = vec![wall()], &limits), []);
        let long = SolidWall {
            size: [0.36, 0.05, 0.03],
            ..wall()
        };
        // From corner to corner a longer one fits than along a side.
        let across = SolidWall {
            size: [0.28, 0.0366, 0.0366],
            ..wall()
        };
        assert_eq!(usual(|r| r.walls = vec![across]), []);
        is(
            &usual(|r| r.walls = vec![long]),
            "RW-W157",
            "`sled` is 360 x 50 x 30 mm, larger than the 256 x 256 x 256 mm printer bed whichever \
             side it stands on",
        );
    }

    #[test]
    fn what_was_not_checked_is_never_a_pass() {
        let none = SolidFit {
            clearance: None,
            wall: None,
            tube_clearance: None,
            why: Some("the kernel gave no answer".into()),
            ..fit()
        };
        let unmeasured = SolidWall {
            thickness: None,
            why: Some("no answer".into()),
            ..wall()
        };
        let got = usual(|r| {
            r.meetings = vec![meeting(SolidMeets::NotChecked)];
            r.fits = vec![none];
            r.openings = vec![opening(None, vec![], vec!["`bay` does not build".into()])];
            r.walls = vec![unmeasured];
        });
        let messages: Vec<&str> = got.iter().map(|(_, m)| m.as_str()).collect();
        assert_eq!(
            messages,
            [
                "not checked: whether `sled` and `rail` (copy 2) share space: two answers that differ",
                "not checked: whether `sled` fits the bore of `bay`: the kernel gave no answer",
                "not checked: whether the opening `f7:side` of `sled` is clear: `bay` does not build",
                "not checked: how thin the walls of `sled` are: no answer",
            ]
        );
        assert!(got.iter().all(|(c, _)| c == "RW-W158"));
        is(
            &usual(|r| r.state = SolidsState::Unavailable),
            "RW-W158",
            "not checked: the solids of the custom parts: there is no CAD worker to measure them",
        );
        assert_eq!(usual(|r| r.state = SolidsState::Pending), []);
    }
}
