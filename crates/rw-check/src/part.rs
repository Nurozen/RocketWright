//! What a check cannot say about the custom parts placed in the rocket: one
//! that is not built has no size and no mass from its material (`RW-W151`),
//! one on the outside has no drag (`RW-W152`), and one mounted on something
//! that is not worked out is not where its mount puts it (`RW-W153`).

use rw_mass::inactive_members;
use rw_model::{AnchorKind, Diagnostic, EvalShape, EvaluatedModel, MountStatus, PartStatus};

use crate::diag::{self, diag};

pub(crate) fn placed_part_diags(model: &EvaluatedModel) -> Vec<Diagnostic> {
    let skip = inactive_members(model);
    let mut out = Vec::new();
    for c in &model.components {
        let EvalShape::Part(p) = &c.shape else {
            continue;
        };
        if skip.contains(c.id.as_str()) {
            continue;
        }
        // A part with no key, or in a circle, has an error of its own.
        if p.status == PartStatus::Pending && p.key.is_some() {
            let missing = match p.mass {
                Some(_) => "its size and its centre of mass are",
                None => "its size and its mass are",
            };
            out.push(diag(
                diag::W_PART_PENDING,
                Some(format!("/c/{}/document", c.id)),
                format!(
                    "`{}` places the part `{}`, which is not built for these values, so \
                     {missing} not in this check",
                    c.id, p.document
                ),
                "Open the project in the app, or run a part command, to build it; then check \
                 again."
                    .into(),
            ));
        }
        if let Some(m) = &p.mount
            && m.status == MountStatus::Pending
            && p.solid.is_some()
        {
            let what = if m.face {
                format!("a face of `{}`", m.on)
            } else {
                format!("the part `{}`", m.on)
            };
            out.push(diag(
                diag::W_MOUNT_PENDING,
                Some(format!("/c/{}/mount", c.id)),
                format!(
                    "`{}` is mounted on {what}, whose place is not worked out for what the \
                     project says now, so this check has `{}` where `attach` alone puts it",
                    c.id, c.id
                ),
                "Open the project in the app, or run a part command, to work it out; then check \
                 again."
                    .into(),
            ));
        }
        if c.containment == AnchorKind::Surface {
            out.push(diag(
                diag::W_PART_DRAG,
                Some(format!("/c/{}/attach", c.id)),
                format!(
                    "`{}` is a custom part on the outside of the rocket, and its drag is not \
                     modelled",
                    c.id
                ),
                format!(
                    "The rocket will fly lower than computed. Set c.{}.override.cd if you know \
                     its drag, or place it inside.",
                    c.id
                ),
            ));
        }
    }
    out
}
