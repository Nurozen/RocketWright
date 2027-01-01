//! Diagnostic codes owned by `rw-check` (invariant I9): E100-149
//! aero/stability, E150-199 clearance and interference (W150-199 for the
//! advisory clearance findings), W100-149 motor, W250-299 recovery
//! deployment (W200-249 stays with liquid). Same row shape as
//! `rw_model::diag::CODES`, so `cargo xtask diag-docs` can render both.

use rw_model::Diagnostic;
use rw_model::Severity;
use rw_model::diag::CodeInfo;

macro_rules! codes {
    ($( $konst:ident = $code:literal, $slug:literal, $sev:ident, $summary:literal; )*) => {
        $( #[doc = $summary] pub const $konst: &str = $code; )*
        /// Every code owned by `rw-check`, sorted.
        pub const CODES: &[CodeInfo] = &[
            $( CodeInfo { code: $code, slug: $slug, severity: Severity::$sev, summary: $summary }, )*
        ];
    };
}

codes! {
    E_NO_REFERENCE = "RW-E100", "no-reference-diameter", Error, "The model has no reference diameter, so stability margins cannot be computed.";
    E_UNSTABLE = "RW-E101", "unstable", Error, "The CP is forward of the CG at liftoff or during the burn (negative stability margin).";
    E_COUPLER_FIT = "RW-E150", "coupler-fit", Error, "A coupler or shoulder is wider than the inner diameter of the tube it slides into.";
    E_RING_FIT = "RW-E151", "centering-ring-fit", Error, "A centering ring is wider than its tube's inner diameter, or its bore is smaller than the mount tube.";
    E_MOTOR_FIT = "RW-E152", "motor-fit", Error, "The motor is wider than the mount's inner diameter or longer than the mount allows.";
    E_FIN_TAB = "RW-E153", "fin-tab-wall", Error, "A fin tab reaches deeper than the room between the body wall and the inner tube.";
    E_FIN_JOINT = "RW-E154", "fin-across-joint", Error, "A fin root runs past the end of the body tube it is mounted on.";
    E_RECOVERY_VOLUME = "RW-E155", "recovery-volume", Error, "The packed recovery items need more volume than their bay holds.";
    E_OVERLAP = "RW-E156", "overlap", Error, "Two internal components occupy the same space.";
    E_PROTRUSION = "RW-E157", "protrusion", Error, "An internal component sticks out of its parent tube.";
    E_SOLIDS_OVERLAP = "RW-E158", "solid-interference", Error, "A custom part shares space with another solid: more than the `interference` of the project's `[cad]` table (0.01 mm^3 unless set). Faces that touch are no interference.";
    E_PART_BORE_FIT = "RW-E159", "part-bore-fit", Error, "A custom part does not fit in the tube it is in: it reaches beyond the wall of the bore, or out of an end where the rocket ends.";
    E_PART_FEATURE = "RW-E160", "part-feature-failed", Error, "A feature of a custom part does not build, or refers to something that is no longer there, so the part is without it. Such a part is not exported.";
    W_MOTOR_UNRESOLVED = "RW-W101", "motor-unresolved", Warning, "A configured motor was not resolved to a thrust curve, so it is missing from mass and motor checks.";
    W_LOW_THRUST_TO_WEIGHT = "RW-W102", "low-thrust-to-weight", Warning, "The liftoff thrust-to-weight ratio is below 5.";
    W_MOTOR_SUBSTITUTED = "RW-W103", "motor-substituted", Warning, "An imported motor had no curve offline, so the nearest built-in generic curve by impulse class and diameter stands in for it. Accept it with `accept_substitution = true` on the configuration's motor.";
    W_FIN_TAB_SHORT = "RW-W150", "fin-tab-short", Warning, "A fin tab is shallower than the body wall, so it does not reach through it.";
    W_PART_PENDING = "RW-W151", "part-not-built", Warning, "A placed custom part is not built for what the project says now, so its size, its material mass and its centre of mass are missing.";
    W_PART_DRAG = "RW-W152", "part-drag", Warning, "A custom part is on the outside of the airframe, placed there or moved out through the wall, and its drag is not modelled.";
    W_MOUNT_PENDING = "RW-W153", "part-mount-pending", Warning, "What a custom part is mounted on is not worked out for what the project says now, so the part is where `attach` alone puts it.";
    W_PART_CLEARANCE = "RW-W154", "part-clearance", Warning, "A custom part is closer to a wall around it, that of its tube or of something in the tube, than the `clearance` of the project's `[cad]` table. Off until a project sets one.";
    W_OPENING_COVERED = "RW-W155", "opening-covered", Warning, "Something is within 5 mm of the mouth of a hole that its custom part marks `keep_clear`.";
    W_PART_THIN_WALL = "RW-W156", "part-thin-wall", Warning, "The thinnest wall of a custom part is thinner than the project prints (`min_wall` in the `[cad]` table, 0.8 mm unless set). A part with a stated mass is bought and not measured.";
    W_PART_TOO_BIG = "RW-W157", "part-too-big", Warning, "A custom part is larger than the printer bed, whichever side it stands on and however it is turned (`bed` in the `[cad]` table, 256 x 256 x 256 mm unless set).";
    W_SOLIDS_UNCHECKED = "RW-W158", "solids-not-checked", Warning, "The CAD worker could not check a pair of solids, a fit, an opening or a wall, and why. It is not a pass.";
    W_NO_DEPLOYMENT = "RW-W250", "recovery-never-deploys", Warning, "A parachute or streamer deploys in no configuration: its event is `never` everywhere, or `ejection` with only plugged motors (no `delay`).";
}

/// Looks a code up in [`CODES`].
/// cite: n/a table lookup, no physics
pub fn code_info(code: &str) -> Option<&'static CodeInfo> {
    CODES.iter().find(|c| c.code == code)
}

/// A diagnostic for a code in [`CODES`] (severity from the table).
pub(crate) fn diag(code: &str, path: Option<String>, message: String, hint: String) -> Diagnostic {
    let mut d = Diagnostic::new(code, path, message).with_hint(hint);
    if let Some(c) = code_info(code) {
        d.severity = c.severity;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_table_is_sorted_unique_and_in_range() {
        for w in CODES.windows(2) {
            assert!(w[0].code < w[1].code, "{} !< {}", w[0].code, w[1].code);
        }
        for c in CODES {
            let n: u32 = c.code[4..].parse().unwrap();
            let sev = match &c.code[3..4] {
                "E" => Severity::Error,
                "W" => Severity::Warning,
                _ => Severity::Info,
            };
            assert_eq!(sev, c.severity, "{}", c.code);
            match (&c.code[3..4], n) {
                ("E", 100..=199) | ("W", 100..=199) | ("W", 250..=299) => {}
                _ => panic!("{} outside rw-check's ranges", c.code),
            }
            assert!(rw_model::diag::code_info(c.code).is_none(), "{}", c.code);
        }
    }
}
