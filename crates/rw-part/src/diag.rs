//! Diagnostics about part documents and the STEP files parts are made with,
//! `RW-E070` to `RW-E079` and `RW-W079`.
//! Mistakes a rocket document can also hold (syntax, units, expressions) keep
//! the codes they have there.
//!
//! The rows live here and not in `rw-model`'s table so they stay out of the
//! WASM build.

use rw_model::diag::{CodeInfo, Diagnostic, Severity};

macro_rules! codes {
    ($( $konst:ident = $code:literal, $slug:literal, $severity:ident, $summary:literal; )*) => {
        $( #[doc = $summary] pub const $konst: &str = $code; )*
        /// Every code this crate owns, sorted.
        pub const CODES: &[CodeInfo] = &[
            $( CodeInfo { code: $code, slug: $slug, severity: Severity::$severity, summary: $summary }, )*
        ];
    };
}

codes! {
    E_KIND = "RW-E070", "part-unknown-kind", Error, "A part document names a kind of feature, sketch entity, constraint, dimension or quantity that does not exist, or an option its field does not have.";
    E_DUPLICATE = "RW-E071", "part-duplicate", Error, "Two features of a part share an id or a name, or two items of one sketch share an id.";
    E_REF_KIND = "RW-E072", "part-reference-kind", Error, "A reference in a part document points at the wrong kind of thing, such as an edge where a face is needed.";
    E_REF_MISSING = "RW-E073", "part-reference-missing", Error, "A part document refers to a feature or sketch item that does not exist, or to a feature that comes later in the list.";
    E_FIELD = "RW-E074", "part-unknown-field", Error, "A part document holds a field its place does not have, or one that its other options rule out.";
    E_FORMAT = "RW-E075", "part-format", Error, "A part document has no `format`, or one this version does not read.";
    E_ID = "RW-E076", "part-bad-id", Error, "An id in a part document, or the name of its file, is not spelt as ids are.";
    E_RANGE = "RW-E077", "part-value-range", Error, "A number in a part document lies outside the range its field allows.";
    E_CYCLE = "RW-E078", "part-cycle", Error, "Parts use one another in a circle, so none of them can be built first.";
    E_BODY = "RW-E079", "part-body-unusable", Error, "A STEP file cannot be a body that parts are made with: it cannot be read, or a solid in it is missing, open or not sound.";
    W_LOOK_LOST = "RW-W079", "part-look-lost", Warning, "A look of a part document is for a face or body the finished part does not have.";
}

/// Looks a code up in [`CODES`].
#[must_use]
pub fn code_info(code: &str) -> Option<&'static CodeInfo> {
    CODES.iter().find(|c| c.code == code)
}

/// An error at `path`, a JSON pointer into the document.
pub(crate) fn error(
    code: &str,
    path: &str,
    message: impl Into<String>,
    hint: impl Into<String>,
) -> Diagnostic {
    Diagnostic {
        code: code.to_owned(),
        severity: Severity::Error,
        path: Some(path.to_owned()),
        file: None,
        line: None,
        col: None,
        message: message.into(),
        hint: Some(hint.into()),
    }
}

/// `d` with its file, and the line and column `span` starts at.
#[must_use]
pub fn placed(
    mut d: Diagnostic,
    file: &str,
    text: &str,
    span: Option<std::ops::Range<usize>>,
) -> Diagnostic {
    d.file = Some(file.to_owned());
    if let Some(before) = span.and_then(|s| text.get(..s.start.min(text.len()))) {
        let line = before.matches('\n').count() + 1;
        let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        d.line = u32::try_from(line).ok();
        d.col = u32::try_from(col).ok();
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_sorted_and_no_other_crate_has_them() {
        assert!(CODES.windows(2).all(|w| w[0].code < w[1].code));
        for c in CODES {
            assert!(rw_model::diag::code_info(c.code).is_none(), "{}", c.code);
            let n: u32 = c.code[4..].parse().unwrap();
            let letter = match c.severity {
                Severity::Error => "RW-E",
                _ => "RW-W",
            };
            assert!((70..80).contains(&n), "{}", c.code);
            assert!(c.code.starts_with(letter), "{}", c.code);
        }
    }
}
