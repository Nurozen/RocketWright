//! `export_preview` (R7.4, I18): the desktop app's preview of a part export.
//!
//! Given the Fabricate panel's dry-run request, it answers the solids that
//! export would write as meshes (or, for DXF and SVG, the 1:1 outline as
//! SVG), from `rw_project::Session::export_preview`, or for a custom part
//! `rw_project::session::part_preview_shared`. Nothing is written and nothing
//! enters the history.
//!
//! Like `render_store`, the tool is internal: it is not in `tools/list` (no
//! host, model or card sees it), and a call Lecturn proxied
//! (`_meta["lecturn/context"]`) is refused as an unknown tool. The meshes
//! travel in the structured content only; the text content is a short
//! summary, so the bytes cross the stdio link once (deviation 14). The
//! whole response stays under `EXPORT_PREVIEW_MAX_BYTES`.

use rmcp::model::{CallToolResult, ContentBlock};
use rw_api::{ApiError, ApiErrorCode, ExportFileIn};
use rw_project::SharedSession;
use rw_project::export_preview::ExportPreview;
use serde_json::{Value, json};

/// The tool name.
pub const NAME: &str = "export_preview";

fn err(code: ApiErrorCode, message: impl Into<String>) -> ApiError {
    ApiError {
        outcome: None,
        code,
        message: message.into(),
        hint: None,
        diagnostics: Vec::new(),
    }
}

/// Runs the tool. `path`, `allow_outside` and `dry_run` are accepted and
/// ignored: a preview writes nothing. Without a session (an empty
/// directory, contract-fixture mode) there is nothing to preview.
pub fn call(session: Option<&SharedSession>, args: Value) -> Result<ExportPreview, ApiError> {
    let i: ExportFileIn = serde_json::from_value(args)
        .map_err(|e| err(ApiErrorCode::InvalidInput, format!("`{NAME}` input: {e}")))?;
    let Some(session) = session else {
        return Err(err(ApiErrorCode::NotFound, "no project here to preview"));
    };
    // It may have to be built, which is no time to hold the session.
    if i.part.is_some() {
        return rw_project::session::part_preview_shared(session, &i);
    }
    let mut s = session
        .lock()
        .map_err(|_| err(ApiErrorCode::Internal, "the session lock is poisoned"))?;
    // The project as it is on disk now, as every command reads it.
    s.catch_up();
    s.export_preview(&i)
}

/// The tool result for a preview: the preview as structured content, and a
/// text block that names the solids without their bytes.
pub fn result(preview: &ExportPreview) -> Result<CallToolResult, ApiError> {
    let summary = json!({
        "solids": preview.solids.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        "svg": preview.svg.is_some(),
        "coarsened": preview.coarsened,
    });
    let out = serde_json::to_value(preview)
        .map_err(|e| err(ApiErrorCode::Internal, format!("preview: {e}")))?;
    let mut r = CallToolResult::success(vec![ContentBlock::text(summary.to_string())]);
    r.structured_content = Some(out);
    Ok(r)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    use base64::Engine as _;
    use rw_api::{CallCtx, Command, ExportFormat, ExportOut, Origin, Response};
    use rw_project::export_preview::{EXPORT_PREVIEW_MAX_BYTES, ExportPreviewSolid};
    use rw_project::testutil::TempDir;
    use rw_project::{Session, SessionOptions};
    use rw_units::QLength;

    use super::*;

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let dst = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy_dir(&e.path(), &dst);
            } else {
                std::fs::copy(e.path(), &dst).unwrap();
            }
        }
    }

    /// A writer session on a fresh copy of the printable kit.
    fn kit() -> (TempDir, Session) {
        let t = TempDir::new("preview");
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/printable-kit");
        copy_dir(&src, t.path());
        let s = Session::open(t.path(), SessionOptions::writer()).unwrap();
        (t, s)
    }

    fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                // The lock file holds the owner's pid; it is no export.
                if p.is_dir() {
                    walk(root, &p, out);
                } else if p.file_name().is_some_and(|n| n != "lock") {
                    out.insert(
                        p.strip_prefix(root).unwrap().to_path_buf(),
                        std::fs::read(&p).unwrap(),
                    );
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(dir, dir, &mut out);
        out
    }

    fn request(format: ExportFormat, ids: &[&str]) -> ExportFileIn {
        ExportFileIn {
            format,
            components: ids.iter().map(|s| (*s).to_string()).collect(),
            ..ExportFileIn::default()
        }
    }

    fn dry_run(s: &mut Session, i: &ExportFileIn) -> ExportOut {
        let ctx = CallCtx {
            origin: Origin::Cli,
            thread: None,
            turn: None,
            tool_call: None,
            label: None,
        };
        let i = ExportFileIn {
            dry_run: true,
            ..i.clone()
        };
        match s.execute(&Command::ExportFile(i), &ctx).unwrap() {
            Response::ExportFile(out) => out,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn decode(s: &ExportPreviewSolid) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
        let b64 = base64::engine::general_purpose::STANDARD;
        let p = b64.decode(&s.positions_f32_b64).unwrap();
        let t = b64.decode(&s.indices_u32_b64).unwrap();
        assert_eq!(p.len() % 12, 0, "{}: whole vertices", s.name);
        assert_eq!(t.len() % 12, 0, "{}: whole triangles", s.name);
        let f = |c: &[u8]| f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        let u = |c: &[u8]| u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        let positions = p
            .as_chunks::<12>()
            .0
            .iter()
            .map(|v| [f(&v[0..4]), f(&v[4..8]), f(&v[8..12])])
            .collect();
        let triangles = t
            .as_chunks::<12>()
            .0
            .iter()
            .map(|v| [u(&v[0..4]), u(&v[4..8]), u(&v[8..12])])
            .collect();
        (positions, triangles)
    }

    /// Bytes of the whole tool result as it goes on the wire.
    fn wire_bytes(preview: &ExportPreview) -> usize {
        serde_json::to_vec(&result(preview).unwrap()).unwrap().len()
    }

    #[test]
    fn preview_response_is_under_the_cap() {
        let (_t, s) = kit();
        let mut i = request(ExportFormat::ThreeMf, &["body"]);
        i.include_children = true;
        let start = Instant::now();
        let preview = s.export_preview(&i).unwrap();
        let took = start.elapsed();
        let bytes = wire_bytes(&preview);
        eprintln!(
            "export_preview kit body+children (3mf, {} solids): {bytes} bytes in {} ms, coarsened {}",
            preview.solids.len(),
            took.as_millis(),
            preview.coarsened
        );
        assert!(preview.solids.len() > 1, "{:?}", preview.solids.len());
        assert!(bytes < EXPORT_PREVIEW_MAX_BYTES, "{bytes}");
        assert!(!preview.coarsened);

        // A cap the request's tolerance cannot meet coarsens, says so, and fits.
        let cap = bytes / 3;
        let coarse = s.export_preview_within(&i, cap).unwrap();
        assert!(coarse.coarsened);
        assert!(
            wire_bytes(&coarse) < cap,
            "{} over {cap}",
            wire_bytes(&coarse)
        );
        let names = |p: &ExportPreview| p.solids.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&coarse), names(&preview));
        // One that nothing fits is an error, not a truncated answer.
        let e = s.export_preview_within(&i, 20_000).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    }

    #[test]
    fn preview_writes_no_file_or_history() {
        let (t, s) = kit();
        let before = tree(t.path());
        let steps = s.steps().unwrap().len();
        for format in [ExportFormat::Stl, ExportFormat::ThreeMf, ExportFormat::Step] {
            let mut i = request(format, &["fins", "ring_fwd"]);
            i.path = Some("exports/preview".into());
            i.dry_run = false;
            let p = s.export_preview(&i).unwrap();
            assert_eq!(p.solids.len(), 2, "{format:?}");
            assert!(p.svg.is_none());
        }
        let p = s
            .export_preview(&request(ExportFormat::Svg, &["ring_fwd", "bulkhead"]))
            .unwrap();
        assert!(p.solids.is_empty());
        let svg = p.svg.unwrap();
        assert_eq!(svg.matches("<path").count(), 2, "{svg}");
        assert!(svg.contains("viewBox=\"0 0 "), "{svg}");
        assert_eq!(tree(t.path()), before);
        assert_eq!(s.steps().unwrap().len(), steps);
    }

    #[test]
    fn export_preview_bytes_decode_to_the_dry_run_solids() {
        let (_t, mut s) = kit();
        for i in [request(ExportFormat::Stl, &["fins"]), {
            let mut i = request(ExportFormat::ThreeMf, &["body", "fins", "ring_fwd"]);
            i.tolerance = Some(QLength::text("0.05 mm"));
            i
        }] {
            let preview = s.export_preview(&i).unwrap();
            let dry = dry_run(&mut s, &i);
            assert_eq!(preview.solids.len(), dry.solids.len());
            for (p, d) in preview.solids.iter().zip(&dry.solids) {
                assert_eq!(p.name, d.name);
                assert_eq!(p.min_mm, d.min_mm, "{}", p.name);
                assert_eq!(p.max_mm, d.max_mm, "{}", p.name);
                let (positions, triangles) = decode(p);
                assert_eq!(Some(triangles.len() as u64), d.triangles, "{}", p.name);
                assert!(
                    triangles
                        .iter()
                        .flatten()
                        .all(|&v| (v as usize) < positions.len())
                );
                for a in 0..3 {
                    let lo = positions.iter().map(|v| v[a]).fold(f32::MAX, f32::min);
                    let hi = positions.iter().map(|v| v[a]).fold(f32::MIN, f32::max);
                    assert!((f64::from(lo) - p.min_mm[a]).abs() < 1e-3, "{} {a}", p.name);
                    assert!((f64::from(hi) - p.max_mm[a]).abs() < 1e-3, "{} {a}", p.name);
                }
            }
        }
    }

    /// A preview right after a direct edit of the model, before any
    /// watcher event, shows the part as the file has it now.
    #[test]
    fn a_preview_right_after_a_direct_edit_shows_the_edit() {
        let (t, s) = kit();
        let shared = std::sync::Arc::new(std::sync::Mutex::new(s));
        let args = json!({"format": "stl", "components": ["fins"]});
        let before = call(Some(&shared), args.clone()).unwrap();
        let model = t.path().join("rocket.rw.toml");
        let text = std::fs::read_to_string(&model).unwrap();
        let edited = text.replacen("root_chord = \"100 mm\"", "root_chord = \"90 mm\"", 1);
        assert_ne!(edited, text);
        std::fs::write(t.path().join("rocket.rw.toml.new"), edited).unwrap();
        std::fs::rename(t.path().join("rocket.rw.toml.new"), &model).unwrap();
        let after = call(Some(&shared), args).unwrap();
        let size = |p: &ExportPreview| (p.solids[0].max_mm[0] - p.solids[0].min_mm[0]).round();
        assert_eq!((size(&before), size(&after)), (100.0, 90.0));
    }

    #[test]
    fn export_preview_refuses_what_is_not_a_part() {
        let (_t, s) = kit();
        let cases = [
            (json!({"format": "stl"}), ApiErrorCode::InvalidInput),
            (
                json!({"format": "glb", "components": ["fins"]}),
                ApiErrorCode::InvalidInput,
            ),
            (
                json!({"format": "stl", "components": ["nope"]}),
                ApiErrorCode::NotFound,
            ),
            (
                json!({"format": "nope", "components": ["fins"]}),
                ApiErrorCode::InvalidInput,
            ),
        ];
        let shared = std::sync::Arc::new(std::sync::Mutex::new(s));
        for (args, code) in cases {
            let e = call(Some(&shared), args.clone()).unwrap_err();
            assert_eq!(e.code, code, "{args}: {e:?}");
        }
        let e = call(None, json!({"format": "stl", "components": ["fins"]})).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::NotFound);
        // The JSON keys are the TS twin's, `svg` present as null.
        let ok = call(
            Some(&shared),
            json!({"format": "stl", "components": ["fins"]}),
        )
        .unwrap();
        let v = serde_json::to_value(&ok).unwrap();
        let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["coarsened", "solids", "svg"]);
        assert!(v["svg"].is_null());
        let mut keys: Vec<&String> = v["solids"][0].as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "indices_u32_b64",
                "max_mm",
                "min_mm",
                "name",
                "positions_f32_b64"
            ]
        );
    }
}
