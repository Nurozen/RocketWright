//! What a check cannot say about the custom parts placed in the rocket: one
//! that is not built has no size and no mass from its material (`RW-W151`),
//! and one on the outside has no drag (`RW-W152`).

use rw_mass::inactive_members;
use rw_model::{AnchorKind, Diagnostic, EvalShape, EvaluatedModel, PartStatus};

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
