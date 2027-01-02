//! Source parsing (M1.21): one file → a typed [`SourceDoc`], by path.
//!
//! | Path | Document |
//! |---|---|
//! | `rocketwright.toml` | [`ProjectManifest`] |
//! | `configs/<id>.rw.toml` | [`ConfigDoc`] |
//! | `sims/<id>.rw.toml` | [`SimDoc`] |
//! | `engines/<id>.rw.toml` | [`EngineDoc`] |
//! | any other `*.rw.toml` (`rocket.rw.toml`, `parts/*.rw.toml`) | [`RocketDoc`] |
//!
//! [`source_kind`] tells these from the other files a project keeps as
//! source: part documents and the part lock. This module does not read those.
//!
//! The JSON twin (`.rw.json`, `rocketwright.json`) parses to the same types.
//! Keys the schema does not know are kept out of the model and reported as
//! `RW-W001 unknown-field` warnings, so a misspelt field never passes silently.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::diag::{self, Diagnostic};
use crate::parts::PartLock;
use crate::types::{ConfigDoc, EngineDoc, ProjectManifest, RocketDoc, SimDoc, SourceDoc};

/// The kind of document a path holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Project,
    Rocket,
    Config,
    Sim,
    Engine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Toml,
    Json,
}

/// What a source file of a project is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// A document of the rocket: everything [`parse_source`] reads.
    Rocket(DocKind, Format),
    /// `parts/<id>.part.toml`: a custom part (`rw-part`). A name that is no id
    /// is still one, so that it is reported and not passed over.
    Part,
    /// [`PART_LOCK`].
    PartLock,
    /// A STEP file in [`BODIES`]: a solid from another program that custom parts
    /// are made with. As with a part, one with a name that is no id is still one.
    Body,
}

/// The folder of the solids from other programs, each `<id>.step`.
pub const BODIES: &str = "lib/bodies/";

/// What was built from each part, kept beside them.
pub const PART_LOCK: &str = "parts/parts.lock.toml";

/// The one rule for what a project-relative path holds: `None` when it is not
/// a source file by its name. Where files are looked for at all is
/// `rw-project`'s `layout`.
pub fn source_kind(path: &str) -> Option<SourceKind> {
    let p = path.replace('\\', "/");
    if p == PART_LOCK {
        return Some(SourceKind::PartLock);
    }
    if let Some(name) = p.strip_prefix("parts/")
        && name.ends_with(".part.toml")
        && !name.contains('/')
    {
        return Some(SourceKind::Part);
    }
    if let Some(name) = p.strip_prefix(BODIES)
        && let Some((_, end)) = name.rsplit_once('.')
        && ["step", "stp"].iter().any(|e| end.eq_ignore_ascii_case(e))
        && !name.contains('/')
    {
        return Some(SourceKind::Body);
    }
    classify(&p).map(|(kind, format)| SourceKind::Rocket(kind, format))
}

fn classify(p: &str) -> Option<(DocKind, Format)> {
    let name = p.rsplit('/').next().unwrap_or(p);
    match name {
        "rocketwright.toml" => return Some((DocKind::Project, Format::Toml)),
        "rocketwright.json" => return Some((DocKind::Project, Format::Json)),
        _ => {}
    }
    let fmt = if name.ends_with(".rw.toml") {
        Format::Toml
    } else if name.ends_with(".rw.json") {
        Format::Json
    } else {
        return None;
    };
    let dir = p.rsplit('/').nth(1).unwrap_or("");
    let kind = match dir {
        "configs" => DocKind::Config,
        "sims" => DocKind::Sim,
        "engines" => DocKind::Engine,
        _ => DocKind::Rocket,
    };
    Some((kind, fmt))
}

/// The kind of rocket document at a project-relative path, or `None` when it
/// holds none.
pub fn doc_kind(path: &str) -> Option<DocKind> {
    match source_kind(path)? {
        SourceKind::Rocket(kind, _) => Some(kind),
        SourceKind::Part | SourceKind::PartLock | SourceKind::Body => None,
    }
}

/// 1-based line and column of a byte offset.
fn line_col(text: &str, offset: usize) -> (u32, u32) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line as u32, col as u32)
}

fn located(
    code: &str,
    path: &str,
    text: &str,
    span: Option<std::ops::Range<usize>>,
    msg: String,
) -> Diagnostic {
    let mut d = Diagnostic::new(code, None, msg);
    d.file = Some(path.to_string());
    if let Some(s) = span {
        let (l, c) = line_col(text, s.start);
        d.line = Some(l);
        d.col = Some(c);
    }
    d
}

fn parse_as<T: DeserializeOwned + Serialize>(
    path: &str,
    text: &str,
    fmt: Format,
) -> Result<(T, Vec<Diagnostic>), Vec<Diagnostic>> {
    let (raw, typed): (Value, Result<T, Diagnostic>) = match fmt {
        Format::Toml => {
            let raw: Value = toml::from_str(text).map_err(|e| {
                vec![
                    located(diag::E_PARSE, path, text, e.span(), e.message().to_string())
                        .with_hint(
                            "fix the TOML syntax; `rw fmt` rewrites a valid file canonically",
                        ),
                ]
            })?;
            let typed = typed_toml::<T>(path, text, &raw);
            (raw, typed)
        }
        Format::Json => {
            let raw: Value = serde_json::from_str(text).map_err(|e| {
                let mut d = Diagnostic::new(diag::E_PARSE, None, e.to_string());
                d.file = Some(path.to_string());
                d.line = Some(e.line() as u32);
                d.col = Some(e.column() as u32);
                vec![d]
            })?;
            let typed = serde_json::from_value::<T>(raw.clone()).map_err(|e| {
                let mut d = Diagnostic::new(diag::E_SCHEMA, None, e.to_string())
                    .with_hint("see `rw schema` for the fields of this document");
                d.file = Some(path.to_string());
                d
            });
            (raw, typed)
        }
    };
    let doc = typed.map_err(|d| vec![d])?;
    let known = serde_json::to_value(&doc).unwrap_or(Value::Null);
    let mut warnings = Vec::new();
    unknown_keys(&raw, &known, String::new(), &mut |ptr| {
        let mut d = Diagnostic::new(
            diag::W_UNKNOWN_FIELD,
            ptr.clone(),
            format!("`{ptr}` is not a known field and is ignored"),
        )
        .with_hint("check the spelling against `rw schema`");
        d.file = Some(path.to_string());
        warnings.push(d);
    });
    Ok((doc, warnings))
}

/// The typed TOML document. Native: the typed `toml` deserializer, whose
/// errors carry a span (line/col).
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::result_large_err)] // the callers' existing error type
fn typed_toml<T: serde::de::DeserializeOwned>(
    path: &str,
    text: &str,
    _raw: &Value,
) -> Result<T, Diagnostic> {
    toml::from_str::<T>(text).map_err(|e| {
        located(
            diag::E_SCHEMA,
            path,
            text,
            e.span(),
            e.message().to_string(),
        )
        .with_hint("see `rw schema` for the fields of this document")
    })
}

/// The typed TOML document. wasm32 (M1.32 size budget): from the already
/// parsed value, as the JSON twin does, so the typed `toml` deserializers are
/// not monomorphized into the module. Successful parses are identical (the
/// node test compares against native); schema errors carry no line/col (the
/// sidecar serves only files that parsed).
#[cfg(target_arch = "wasm32")]
#[allow(clippy::result_large_err)] // the callers' existing error type
fn typed_toml<T: serde::de::DeserializeOwned>(
    path: &str,
    _text: &str,
    raw: &Value,
) -> Result<T, Diagnostic> {
    serde_json::from_value::<T>(raw.clone()).map_err(|e| {
        let mut d = Diagnostic::new(diag::E_SCHEMA, None, e.to_string())
            .with_hint("see `rw schema` for the fields of this document");
        d.file = Some(path.to_string());
        d
    })
}

/// Reads the part lock ([`PART_LOCK`]).
pub fn parse_lock(path: &str, text: &str) -> Result<PartLock, Vec<Diagnostic>> {
    let (lock, _) = parse_as::<PartLock>(path, text, Format::Toml).map_err(|mut ds| {
        for d in &mut ds {
            d.hint = Some(LOCK_HINT.into());
        }
        ds
    })?;
    if lock.format > crate::parts::LOCK_FORMAT {
        let mut d = Diagnostic::new(
            diag::E_SCHEMA,
            "/format".to_string(),
            format!(
                "the part lock has format {}, and this version reads up to {}",
                lock.format,
                crate::parts::LOCK_FORMAT
            ),
        )
        .with_hint("update RocketWright");
        d.file = Some(path.to_string());
        return Err(vec![d]);
    }
    Ok(lock)
}

const LOCK_HINT: &str = "RocketWright writes this file; delete it to have it written again, or take it back from history";

fn escape(k: &str) -> String {
    k.replace('~', "~0").replace('/', "~1")
}

/// Reports keys of `raw` that do not survive a typed round trip. Keys whose
/// value is `false`, `[]`, or `{}` are skipped: those are defaults the
/// serializer omits.
fn unknown_keys(raw: &Value, known: &Value, at: String, report: &mut dyn FnMut(String)) {
    match (raw, known) {
        (Value::Object(r), Value::Object(k)) => {
            for (key, rv) in r {
                let ptr = format!("{at}/{}", escape(key));
                match k.get(key) {
                    Some(kv) => unknown_keys(rv, kv, ptr, report),
                    None => {
                        let default_like = matches!(rv, Value::Bool(false))
                            || rv.as_array().is_some_and(Vec::is_empty)
                            || rv.as_object().is_some_and(|o| o.is_empty());
                        if !default_like {
                            report(ptr);
                        }
                    }
                }
            }
        }
        (Value::Array(r), Value::Array(k)) if r.len() == k.len() => {
            for (i, (rv, kv)) in r.iter().zip(k).enumerate() {
                unknown_keys(rv, kv, format!("{at}/{i}"), report);
            }
        }
        _ => {}
    }
}

/// Parses one source file and also returns warnings (`RW-W001`).
pub fn parse_source_with_warnings(
    path: &str,
    text: &str,
) -> Result<(SourceDoc, Vec<Diagnostic>), Vec<Diagnostic>> {
    let Some(SourceKind::Rocket(kind, fmt)) = source_kind(path) else {
        let mut d = Diagnostic::new(
            diag::E_DOC_KIND,
            None,
            format!("`{path}` is not a RocketWright source file"),
        )
        .with_hint("source files are rocketwright.toml and *.rw.toml (or their .json twins)");
        d.file = Some(path.to_string());
        return Err(vec![d]);
    };
    Ok(match kind {
        DocKind::Project => {
            let (d, w) = parse_as::<ProjectManifest>(path, text, fmt)?;
            (SourceDoc::Project(d), w)
        }
        DocKind::Rocket => {
            let (d, w) = parse_as::<RocketDoc>(path, text, fmt)?;
            (SourceDoc::Rocket(d), w)
        }
        DocKind::Config => {
            let (d, w) = parse_as::<ConfigDoc>(path, text, fmt)?;
            (SourceDoc::Config(d), w)
        }
        DocKind::Sim => {
            let (d, w) = parse_as::<SimDoc>(path, text, fmt)?;
            (SourceDoc::Sim(d), w)
        }
        DocKind::Engine => {
            let (d, w) = parse_as::<EngineDoc>(path, text, fmt)?;
            (SourceDoc::Engine(d), w)
        }
    })
}

/// Parses one source file (`*.rw.toml`, or its JSON twin) by path suffix.
/// Warnings are dropped; use [`parse_source_with_warnings`] to keep them.
pub fn parse_source(path: &str, text: &str) -> Result<SourceDoc, Vec<Diagnostic>> {
    parse_source_with_warnings(path, text).map(|(d, _)| d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ComponentKind;

    #[test]
    fn classifies_paths() {
        assert_eq!(doc_kind("rocketwright.toml"), Some(DocKind::Project));
        assert_eq!(doc_kind("rocket.rw.toml"), Some(DocKind::Rocket));
        assert_eq!(doc_kind("parts/fin_can.rw.toml"), Some(DocKind::Rocket));
        assert_eq!(doc_kind("configs/baseline.rw.toml"), Some(DocKind::Config));
        assert_eq!(doc_kind("sims/baseline.rw.json"), Some(DocKind::Sim));
        assert_eq!(doc_kind("engines/main.rw.toml"), Some(DocKind::Engine));
        assert_eq!(doc_kind("notes.md"), None);
    }

    /// The table every place that asks what a file is goes by.
    #[test]
    fn every_source_file_has_one_kind() {
        use SourceKind::{Body, Part, PartLock, Rocket};
        let toml = |k| Some(Rocket(k, Format::Toml));
        for (path, kind) in [
            ("rocketwright.toml", toml(DocKind::Project)),
            (
                "rocketwright.json",
                Some(Rocket(DocKind::Project, Format::Json)),
            ),
            ("rocket.rw.toml", toml(DocKind::Rocket)),
            (
                "rocket.rw.json",
                Some(Rocket(DocKind::Rocket, Format::Json)),
            ),
            ("parts/fin_can.rw.toml", toml(DocKind::Rocket)),
            ("parts/sub/fin_can.rw.toml", toml(DocKind::Rocket)),
            ("configs/baseline.rw.toml", toml(DocKind::Config)),
            ("sims/baseline.rw.toml", toml(DocKind::Sim)),
            ("engines/main.rw.toml", toml(DocKind::Engine)),
            ("parts/sled.part.toml", Some(Part)),
            ("parts\\sled.part.toml", Some(Part)),
            // Not an id: reported by the part's own parser.
            ("parts/My Sled.part.toml", Some(Part)),
            ("parts/parts.lock.toml", Some(PartLock)),
            // Beside the folder, or of no kind.
            ("sled.part.toml", None),
            ("Parts/sled.part.toml", None),
            ("parts/sub/sled.part.toml", None),
            ("other/parts/sled.part.toml", None),
            ("parts/sled.part.json", None),
            ("parts/sled.PART.toml", None),
            ("parts.lock.toml", None),
            ("parts/sub/parts.lock.toml", None),
            ("parts/other.lock.toml", None),
            ("parts/sled.toml", None),
            ("lib/bodies/battery.step", Some(Body)),
            ("lib/bodies/Battery.STP", Some(Body)),
            ("lib/bodies/x/battery.step", None),
            ("lib/bodies/battery.stl", None),
            ("notes.md", None),
        ] {
            assert_eq!(source_kind(path), kind, "{path}");
            let rocket = matches!(kind, Some(Rocket(..)));
            assert_eq!(doc_kind(path).is_some(), rocket, "{path}");
            let other = parse_source(path, "").is_err_and(|e| e[0].code == "RW-E005");
            assert_eq!(other, !rocket, "{path}");
        }
    }

    #[test]
    fn parses_toml_and_json_twins_alike() {
        let toml = r#"
name = "t"
[params.span]
value = "90 mm"
min = "60 mm"
group = "Fins"

[variants.long]
span = "110 mm"

[c.body]
type = "body_tube"
length = "300 mm"
od = "54 mm"
"#;
        let json = r#"{"name":"t","params":{"span":{"value":"90 mm","min":"60 mm","group":"Fins"}},
            "variants":{"long":{"span":"110 mm"}},
            "c":{"body":{"type":"body_tube","length":"300 mm","od":"54 mm"}}}"#;
        let a = parse_source("rocket.rw.toml", toml).unwrap();
        let b = parse_source("rocket.rw.json", json).unwrap();
        assert_eq!(a, b);
        let SourceDoc::Rocket(r) = a else { panic!() };
        assert!(matches!(r.c["body"].kind, ComponentKind::BodyTube(_)));
        assert_eq!(r.params["span"].group.as_deref(), Some("Fins"));
    }

    #[test]
    fn syntax_errors_carry_line_and_column() {
        let e = parse_source("rocket.rw.toml", "name = \"x\"\n[c.body\n").unwrap_err();
        assert_eq!(e[0].code, "RW-E001");
        assert_eq!(e[0].line, Some(2));
        assert_eq!(e[0].file.as_deref(), Some("rocket.rw.toml"));
    }

    #[test]
    fn schema_errors_are_e002() {
        let e = parse_source(
            "rocket.rw.toml",
            "[c.body]\ntype = \"body_tube\"\nod = \"54 mm\"\n",
        )
        .unwrap_err();
        assert_eq!(e[0].code, "RW-E002");
        assert!(e[0].message.contains("length"), "{}", e[0].message);
    }

    #[test]
    fn unknown_fields_warn() {
        let t = "[c.body]\ntype = \"body_tube\"\nlength = \"1 m\"\nod = \"54 mm\"\nspam = \"2 mm\"\ncut = false\n";
        let (_, w) = parse_source_with_warnings("rocket.rw.toml", t).unwrap();
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].code, "RW-W001");
        assert_eq!(w[0].path.as_deref(), Some("/c/body/spam"));
    }

    #[test]
    fn non_source_paths_fail() {
        assert_eq!(parse_source("x.txt", "").unwrap_err()[0].code, "RW-E005");
    }
}
