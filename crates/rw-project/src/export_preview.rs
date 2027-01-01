//! The preview of a part export (R7.4, deviation 14): the solids a dry run
//! of the same request reports, as meshes the desktop app can draw, or the
//! 1:1 outline as SVG for a flat format. Nothing is written and nothing is
//! recorded: the preview reads the evaluated model and returns bytes.
//!
//! The request is the Fabricate panel's dry-run request; `path`,
//! `allow_outside` and `dry_run` do not apply. The plan is the export's own
//! ([`export_parts::plan_parts`]) and each solid is meshed exactly as the
//! export meshes it (its placed tree, the plan's tolerance and segment
//! count), settled by its evaluation as the export settles it
//! (`ExportPlan::settle`: a part a cut lifted off the bed rests on it), then
//! moved by its 3MF build-item offset, so `min_mm` and `max_mm` are the dry
//! run's `ExportOut.solids[].min_mm` and `max_mm`.
//!
//! The answer travels as JSON over the sidecar's stdio link, which reads at
//! most 10 MiB per line (findings 05 section 4). Positions go as
//! little-endian `f32` and indices as little-endian `u32`, both base64, and
//! a selection whose serialised preview would pass [`EXPORT_PREVIEW_MAX_BYTES`]
//! is meshed again at a coarser tolerance, saying so (`coarsened`). The
//! export itself is never coarsened, and every number the page shows comes
//! from the dry run at the export's tolerance.
//!
//! A custom part (`part`) is previewed from the CAD worker's meshes, in
//! `session/parts/preview.rs`, with the same answer.
//!
//! The wire shape is hand-mirrored in `app/packages/contracts/src/exportPreview.ts`
//! (not in `schema/`: no agent sees this call). Keep the two in step.

use rw_api::{ApiError, ApiErrorCode, ExportFileIn, ExportFormat};
use rw_model::EvaluatedModel;
use rw_solid::{MeshOptions, MeshSolid, outline::Outline};
use rw_units::QLength;
use serde::{Deserialize, Serialize};

use crate::export_parts::{self, guarded, six};
use crate::session::Session;

/// The largest serialised preview response, bytes: the stdio link reads at
/// most 10 MiB per line, and this leaves room for the frame around it.
pub const EXPORT_PREVIEW_MAX_BYTES: usize = 6 * 1024 * 1024;

/// What the sidecar wraps around the preview (the text content, `_meta`,
/// the JSON-RPC frame), kept free under the cap.
pub const ENVELOPE_BYTES: usize = 16 * 1024;

/// Gap between two outlines laid side by side in one preview SVG, mm.
pub const OUTLINE_GAP_MM: f64 = 5.0;

/// One solid the export would write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPreviewSolid {
    /// The solid's name, as `ExportOut.solids[].name` gives it.
    pub name: String,
    /// Little-endian `f32` `x, y, z` triples in millimetres, base64.
    pub positions_f32_b64: String,
    /// Little-endian `u32` vertex indices, three per triangle, wound
    /// counter-clockwise seen from outside, base64.
    pub indices_u32_b64: String,
    /// Bounding box corners in millimetres, in the request's placement and
    /// the file's frame (after any 3MF build-item offset).
    pub min_mm: [f64; 3],
    pub max_mm: [f64; 3],
}

/// The `export_preview` result. A solid format (`stl`, `3mf`, `step`) fills
/// `solids` and leaves `svg` null; a flat format (`dxf`, `svg`) gives the
/// outline as SVG text and no solids. `svg` is always present.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPreview {
    pub solids: Vec<ExportPreviewSolid>,
    pub svg: Option<String>,
    /// True when the meshes are coarser than the request's tolerance, to
    /// keep the response under the cap.
    pub coarsened: bool,
}

fn err(code: ApiErrorCode, message: impl Into<String>) -> ApiError {
    ApiError {
        outcome: None,
        code,
        message: message.into(),
        hint: None,
        diagnostics: Vec::new(),
    }
}

pub(crate) fn internal(message: &str) -> ApiError {
    err(ApiErrorCode::Internal, message.to_string())
}

/// A preview is of parts on the printer's bed. The assembly is where the rocket
/// has it, which the page draws already.
pub(crate) fn refuse_assembly(i: &ExportFileIn) -> Result<(), ApiError> {
    if !i.assembly {
        return Ok(());
    }
    Err(err(
        ApiErrorCode::InvalidInput,
        "`assembly` has no preview: it is the rocket as it is drawn; export it, or preview \
         its parts without `assembly`",
    ))
}

impl Session {
    /// The preview of a part export: the solids a dry run of `i` reports,
    /// meshed, or the outline of a flat format as SVG. Writes nothing and
    /// records no history; `path`, `allow_outside` and `dry_run` are
    /// ignored. Coarsened (and marked so) only when the serialised result
    /// would pass [`EXPORT_PREVIEW_MAX_BYTES`].
    pub fn export_preview(&self, i: &ExportFileIn) -> Result<ExportPreview, ApiError> {
        self.export_preview_within(i, EXPORT_PREVIEW_MAX_BYTES)
    }

    /// [`Session::export_preview`] under a cap of `max_bytes` for the whole
    /// response ([`ENVELOPE_BYTES`] of it kept for the frame). A selection
    /// that does not fit even at the coarsest tolerance the plan accepts
    /// (`rw_solid::plan::MAX_TOLERANCE_MM`) is an error.
    pub fn export_preview_within(
        &self,
        i: &ExportFileIn,
        max_bytes: usize,
    ) -> Result<ExportPreview, ApiError> {
        refuse_assembly(i)?;
        if !i.format.holds_parts() {
            return Err(err(
                ApiErrorCode::InvalidInput,
                format!(
                    "a preview shows parts; {} holds the whole rocket",
                    i.format.name()
                ),
            ));
        }
        if i.part.is_some() {
            return Err(internal("a custom part is not previewed this way"));
        }
        if i.components.is_empty() {
            return Err(err(
                ApiErrorCode::InvalidInput,
                "a preview needs `components`: it shows the parts an export would write",
            ));
        }
        let model = self.export_model(i.config.as_deref())?;
        let budget = max_bytes.saturating_sub(ENVELOPE_BYTES);
        let mut request = ExportFileIn {
            path: None,
            allow_outside: false,
            dry_run: true,
            ..i.clone()
        };
        let mut coarsened = false;
        loop {
            let (mut preview, tolerance_mm) = preview_once(&model, &request)?;
            preview.coarsened = coarsened;
            let Some(next) = coarser(&preview, tolerance_mm, budget)? else {
                return Ok(preview);
            };
            request.tolerance = Some(QLength::text(format!("{next:.6} mm")));
            coarsened = true;
        }
    }
}

/// `None` when `preview`, meshed at `tolerance_mm`, fits in `budget` bytes; else
/// the tolerance to try next. An error when there is none.
pub(crate) fn coarser(
    preview: &ExportPreview,
    tolerance_mm: f64,
    budget: usize,
) -> Result<Option<f64>, ApiError> {
    let size = serde_json::to_vec(preview)
        .map_err(|e| internal(&format!("could not serialise the preview: {e}")))?
        .len();
    if size <= budget {
        return Ok(None);
    }
    if tolerance_mm >= rw_solid::plan::MAX_TOLERANCE_MM || preview.svg.is_some() {
        return Err(ApiError {
            hint: Some("preview fewer parts at a time".into()),
            ..err(
                ApiErrorCode::InvalidInput,
                format!(
                    "the preview of this selection is {size} bytes even at a {tolerance_mm} mm tolerance, over the {budget}-byte limit"
                ),
            )
        });
    }
    // Triangle count goes about as 1 / tolerance (segments round a
    // circle and samples along a profile both as 1 / sqrt(tol)).
    let factor = (size as f64 / budget as f64 * 1.1).max(2.0);
    Ok(Some(
        (tolerance_mm * factor).min(rw_solid::plan::MAX_TOLERANCE_MM),
    ))
}

/// The solid `name` of `meshes`, each moved by its offset. `min` and `max` are
/// its box after that.
pub(crate) fn preview_solid(
    name: &str,
    meshes: &[(&MeshSolid, [f64; 3])],
    [min, max]: [[f64; 3]; 2],
) -> ExportPreviewSolid {
    let (mut positions, mut indices) = (Vec::new(), Vec::new());
    let mut first = 0_u32;
    for (mesh, offset) in meshes {
        for p in &mesh.positions {
            for a in 0..3 {
                positions.extend_from_slice(&((p[a] + offset[a]) as f32).to_le_bytes());
            }
        }
        for v in mesh.triangles.iter().flatten() {
            indices.extend_from_slice(&(v + first).to_le_bytes());
        }
        first += mesh.positions.len() as u32;
    }
    ExportPreviewSolid {
        name: name.to_owned(),
        positions_f32_b64: base64(&positions),
        indices_u32_b64: base64(&indices),
        min_mm: min.map(six),
        max_mm: max.map(six),
    }
}

/// One preview of `request` at its own tolerance, and that tolerance.
fn preview_once(
    model: &EvaluatedModel,
    request: &ExportFileIn,
) -> Result<(ExportPreview, f64), ApiError> {
    // The preview is geometry: for STEP it shows the mesh backend's solids
    // for the same tree, which every build has. Whether this build can
    // write STEP is the dry run's to say (`formats`, R9.9).
    let mut plan = export_parts::plan_parts(model, request, true)?;
    let tolerance_mm = plan.options.tolerance_mm;
    if matches!(request.format, ExportFormat::Dxf | ExportFormat::Svg) {
        let mut drawings = Vec::with_capacity(plan.files.len());
        for file in &plan.files {
            for &index in &file.solids {
                let solid = plan
                    .solids
                    .get(index)
                    .ok_or_else(|| internal("the export plan names a solid it does not hold"))?;
                let Some(region) = &solid.outline else {
                    return Err(internal(&format!(
                        "`{}` has no flat outline in the export plan",
                        solid.name
                    )));
                };
                let text = guarded(solid, || rw_solid::write::svg(region, tolerance_mm))?.text;
                drawings.push((region, text));
            }
        }
        return Ok((preview_drawing(&drawings)?, tolerance_mm));
    }

    // The export's own evaluation; its merge check (parts that only touch)
    // is the dry run's to report. Settled as the export settles it, so a
    // part a cut lifted off the bed is drawn where the file puts it.
    let mut meshes = Vec::with_capacity(plan.solids.len());
    for solid in &plan.solids {
        let opts = MeshOptions {
            tolerance_mm,
            segments: solid.segments,
        };
        meshes.push(guarded(solid, || {
            rw_solid::mesh::evaluate(&solid.placed(), &opts)
        })?);
    }
    plan.settle(&mut meshes)
        .map_err(|e| export_parts::api_error(&e))?;
    let mut offsets = vec![[0.0_f64; 3]; plan.solids.len()];
    for file in &plan.files {
        for (&index, offset) in file.solids.iter().zip(&file.offsets_mm) {
            if let Some(slot) = offsets.get_mut(index) {
                *slot = *offset;
            }
        }
    }
    let mut solids = Vec::with_capacity(plan.solids.len());
    for ((solid, offset), mesh) in plan.solids.iter().zip(&offsets).zip(&meshes) {
        let at = |p: [f64; 3]| [0, 1, 2].map(|a| p[a] + offset[a]);
        let span = [at(mesh.bbox.min), at(mesh.bbox.max)];
        solids.push(preview_solid(&solid.name, &[(mesh, *offset)], span));
    }
    let preview = ExportPreview {
        solids,
        svg: None,
        coarsened: false,
    };
    Ok((preview, tolerance_mm))
}

/// The preview of the outlines of a flat format, each with its drawing.
pub(crate) fn preview_drawing(drawings: &[(&Outline, String)]) -> Result<ExportPreview, ApiError> {
    let svg = match drawings {
        [(_, one)] => one.clone(),
        several => side_by_side(several)?,
    };
    Ok(ExportPreview {
        solids: Vec::new(),
        svg: Some(svg),
        coarsened: false,
    })
}

/// Several outlines in one SVG, each file's drawing in a row from the left,
/// [`OUTLINE_GAP_MM`] apart and top-aligned, at 1:1. Each `<path>` is the
/// writer's own, moved by a `translate`; only the page around them is new.
fn side_by_side(drawings: &[(&Outline, String)]) -> Result<String, ApiError> {
    let mut x = 0.0_f64;
    let mut height = 0.0_f64;
    let mut body = String::new();
    for (region, text) in drawings {
        let (lo, hi) = region.bbox();
        let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
        let path = text
            .find("<path")
            .and_then(|start| {
                text[start..]
                    .find("/>")
                    .map(|end| &text[start..start + end + 2])
            })
            .ok_or_else(|| internal("an outline drawing has no path"))?;
        body.push_str(&format!(
            " <g transform=\"translate({},0)\">{path}</g>\n",
            mm(x)
        ));
        x += w + OUTLINE_GAP_MM;
        height = height.max(h);
    }
    let width = (x - OUTLINE_GAP_MM).max(0.0);
    let (w, h) = (mm(width), mm(height));
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\n\
         {body}</svg>\n"
    ))
}

/// A length as SVG number text: six decimals at most, no trailing zeros.
fn mm(v: f64) -> String {
    let s = format!("{:.6}", six(v));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// Standard base64 (RFC 4648 section 4) with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * k)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc_4648_vectors() {
        for (raw, enc) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(raw.as_bytes()), enc, "{raw}");
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }

    #[test]
    fn mm_numbers_are_short() {
        assert_eq!(mm(94.0), "94");
        assert_eq!(mm(5.25), "5.25");
        assert_eq!(mm(-0.0), "0");
        assert_eq!(mm(1.0e-9), "0");
    }
}
