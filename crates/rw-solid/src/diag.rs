//! Export warnings, `RW-W300` to `RW-W349`.
//!
//! The rows live here and not in `rw-model`'s table so they stay out of the
//! WASM build. `rw-model`'s `Diagnostic::new` looks a code up in its own
//! table and treats one it does not know as an error, so export diagnostics
//! are built with [`warning`], which takes the severity from [`CODES`].
//!
//! A warning never blocks an export (R6.4).

use rw_model::diag::{CodeInfo, Diagnostic, Severity};

macro_rules! codes {
    ($( $konst:ident = $code:literal, $slug:literal, $summary:literal; )*) => {
        $( #[doc = $summary] pub const $konst: &str = $code; )*
        /// Every code this crate owns, sorted.
        pub const CODES: &[CodeInfo] = &[
            $( CodeInfo { code: $code, slug: $slug, severity: Severity::Warning, summary: $summary }, )*
        ];
    };
}

codes! {
    W_THIN_WALL = "RW-W300", "export-thin-wall", "An exported part has a wall, plate or fin thinner than the minimum wall (`min_wall`, 0.8 mm unless set), so it may not print.";
    W_TOO_BIG = "RW-W301", "export-too-big", "An exported solid in print placement is larger than the printer bed (`bed`, 256 x 256 x 256 mm unless set).";
    W_LOOSE_PARTS = "RW-W302", "export-loose-parts", "An exported solid is more than one connected piece: the parts of a merge do not touch, or a component's own parts meet with no material between them.";
    W_FLAT_OUTLINE = "RW-W303", "export-flat-outline", "A fin with a shaped cross-section was written as a flat outline (DXF or SVG), which carries the planform only.";
    W_SEALED_CAVITY = "RW-W304", "export-sealed-cavity", "An exported part encloses a sealed cavity, which a printer fills with support or trapped material.";
    W_STEP_VOLUME = "RW-W305", "export-step-volume-mismatch", "A STEP solid's volume differs from the mesh of the same part by more than the tolerance allows.";
}

/// Looks a code up in [`CODES`].
/// cite: n/a table lookup, no physics
#[must_use]
pub fn code_info(code: &str) -> Option<&'static CodeInfo> {
    CODES.iter().find(|c| c.code == code)
}

/// A diagnostic for one of this crate's codes, with the severity of its row
/// (a code that is not in [`CODES`] is reported as a warning too, never as an
/// error: nothing here may block an export). `component` is the id of the
/// component the finding is about; it becomes the JSON pointer `/c/<id>`.
/// cite: n/a constructor, no physics
#[must_use]
pub fn warning(code: &str, component: Option<&str>, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        severity: code_info(code).map_or(Severity::Warning, |c| c.severity),
        path: component.map(|id| format!("/c/{id}")),
        file: None,
        line: None,
        col: None,
        message: message.into(),
        hint: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diag_codes_are_sorted_warnings_in_the_export_block() {
        assert!(CODES.windows(2).all(|w| w[0].code < w[1].code));
        for c in CODES {
            let n: u32 = c.code.strip_prefix("RW-W").unwrap().parse().unwrap();
            assert!((300..350).contains(&n), "{} is outside W300-W349", c.code);
            assert_eq!(c.severity, Severity::Warning);
            assert!(c.slug.starts_with("export-"));
            assert!(rw_model::diag::code_info(c.code).is_none());
        }
    }

    #[test]
    fn diag_warning_is_never_an_error() {
        let d = warning(W_LOOSE_PARTS, Some("body"), "2 connected parts");
        assert_eq!(d.code, "RW-W302");
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.path.as_deref(), Some("/c/body"));
        // rw-model's constructor would have called this an error.
        assert_eq!(
            Diagnostic::new(W_LOOSE_PARTS, None, "x").severity,
            Severity::Error
        );
        assert_eq!(warning("RW-W349", None, "x").severity, Severity::Warning);
        assert_eq!(code_info(W_THIN_WALL).unwrap().slug, "export-thin-wall");
    }
}
