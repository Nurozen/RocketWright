//! The app's preview of an export of a custom part: what [`super::export`]
//! would write, as [`crate::export_preview`] answers for components. Nothing is
//! written, not even the row of a part that had to be built to be drawn.

use rw_api::{ApiError, ExportFileIn, ExportFormat};

use super::ask::GaveUp;
use super::export::{Laid, gate, is_drawing, not_flat, solid_name};
use super::{Attempt, OnFault, Session, SharedSession, bad_answer, drive, lock, refuse_failed};
use crate::cad::CadRole;
use crate::export_parts;
use crate::export_preview::{
    ENVELOPE_BYTES, EXPORT_PREVIEW_MAX_BYTES, ExportPreview, coarser, preview_drawing,
    preview_solid, refuse_assembly,
};

/// The preview of the custom part `i.part`. The session's lock is free while
/// the CAD worker works.
pub fn part_preview_shared(
    session: &SharedSession,
    i: &ExportFileIn,
) -> Result<ExportPreview, ApiError> {
    drive(OnFault::Refuse, CadRole::Build, |m| {
        lock(session).attempt(m, |s| s.part_preview_once(i, EXPORT_PREVIEW_MAX_BYTES))
    })
}

impl Session {
    /// [`part_preview_shared`] under a cap of its own ([`EXPORT_PREVIEW_MAX_BYTES`]
    /// says why there is one).
    pub fn part_preview_within(
        &mut self,
        i: &ExportFileIn,
        max_bytes: usize,
    ) -> Result<ExportPreview, ApiError> {
        drive(OnFault::Refuse, CadRole::Build, |m| -> Attempt<_> {
            self.attempt(m, |s| s.part_preview_once(i, max_bytes))
        })
    }

    fn part_preview_once(
        &mut self,
        i: &ExportFileIn,
        max_bytes: usize,
    ) -> Result<ExportPreview, ApiError> {
        refuse_assembly(i)?;
        self.catch_up();
        let id = i.part.as_deref().unwrap_or_default();
        let mut chord = gate(i)?;
        let doc = self.document(id)?.clone();
        let (used, name) = self.exported_use(i)?;
        let looked = self.look_at(&used, &doc, GaveUp::IsAnError, false)?;
        let built =
            (looked.built).ok_or_else(|| bad_answer("a part was looked at and is not there"))?;
        refuse_failed(id, &doc, &built)?;
        let budget = max_bytes.saturating_sub(ENVELOPE_BYTES);

        if is_drawing(i.format) {
            let plates = self.plates(id, &looked.request, &built)?;
            let plates = plates.map_err(|why| not_flat(&why))?;
            let mut outlines = Vec::with_capacity(plates.len());
            for p in &plates {
                outlines.push(self.drawing(&looked.request, p, chord)?);
            }
            let mut drawings = Vec::with_capacity(outlines.len());
            for o in &outlines {
                let svg = rw_solid::write::svg(o, chord);
                let svg = svg.map_err(|e| export_parts::api_error(&e))?;
                drawings.push((o, svg.text));
            }
            let preview = preview_drawing(&drawings)?;
            coarser(&preview, chord, budget)?;
            return Ok(preview);
        }

        let laid = Laid::of(i, &built.bodies)?;
        let mut coarsened = false;
        loop {
            let meshes = self.meshed(id, looked.request.clone(), &built, chord)?;
            let placed: Vec<_> = (meshes.iter().enumerate())
                .map(|(n, (m, _))| (m, laid.by(n)))
                .collect();
            // A STEP file has the part as one solid, however many bodies it is.
            let solids = if i.format == ExportFormat::Step {
                let s = &built.summary;
                vec![preview_solid(&name, &placed, [s.min, s.max])]
            } else {
                (built.bodies.iter().zip(&placed).enumerate())
                    .map(|(n, (b, mesh))| {
                        let name = solid_name(&name, built.bodies.len(), n);
                        preview_solid(&name, std::slice::from_ref(mesh), laid.span(n, b))
                    })
                    .collect()
            };
            let preview = ExportPreview {
                solids,
                svg: None,
                coarsened,
            };
            let Some(next) = coarser(&preview, chord, budget)? else {
                return Ok(preview);
            };
            (chord, coarsened) = (next, true);
        }
    }
}
