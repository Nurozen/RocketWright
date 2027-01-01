//! `part_place`: a custom part put into the rocket. It is an edit of the model
//! like any other ([`Session::patch`]); what is its own is that it knows the
//! part, merges with a component that is there, and says where the part came to
//! sit.

use std::collections::BTreeMap;

use rw_api::{ApiError, ApiErrorCode, CallCtx, PartPlaceIn, PartPlaceOut, PartSits};
use rw_model::{ComponentType, EvalOptions, EvalShape, EvaluatedModel, PartStatus, PatchOp};
use rw_part::document::Param;
use serde_json::{Map, Value, json};

use super::{PartRules, Session, err, with_hint};
use crate::session::CommitOptions;

impl Session {
    pub(crate) fn part_place(
        &mut self,
        i: &PartPlaceIn,
        ctx: &CallCtx,
    ) -> Result<PartPlaceOut, ApiError> {
        self.document(&i.part)?;
        let id = i.id.as_deref().unwrap_or(&i.part);
        let held = self.model_value().pointer(&format!("/c/{id}")).cloned();
        let ops = match &held {
            None => vec![PatchOp::Add {
                path: format!("/c/{id}"),
                value: self.new_component(i)?,
            }],
            Some(c) => changes(i, id, c, &self.document(&i.part)?.params)?,
        };
        let title = ctx.label.clone().unwrap_or_else(|| {
            let what = if held.is_some() { "Change" } else { "Place" };
            format!("{what} {id}")
        });
        let options = CommitOptions {
            dry_run: i.dry_run,
            solids: i.solids,
            ..CommitOptions::default()
        };
        let mut mutation = self.patch_with(&ops, options, ctx, "part_place", title)?;
        if let Some(solids) = &mut mutation.solids {
            solids.keep_only(id);
        }
        let sits = match i.dry_run {
            false => sits(&self.model, id),
            true => sits(&self.previewed(&ops)?, id),
        };
        Ok(PartPlaceOut {
            id: id.to_owned(),
            added: held.is_none(),
            sits,
            mutation,
        })
    }

    fn new_component(&self, i: &PartPlaceIn) -> Result<Value, ApiError> {
        if i.attach.is_none() {
            let tubes: Vec<String> = (self.model.components.iter())
                .filter(|c| c.shape.component_type() == ComponentType::BodyTube)
                .map(|c| format!("`{}`", c.id))
                .collect();
            return Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    "`attach` says which tube the part is in, and it is missing",
                ),
                format!(
                    "such as {{\"to\": \"<id>.mid\", \"at\": \"mid\"}} for the middle of one of {}",
                    tubes.join(", ")
                ),
            ));
        }
        let mut c = fields(i)?;
        c.insert("type".into(), json!("part"));
        c.insert("document".into(), json!(i.part));
        if !i.params.is_empty() {
            c.insert("params".into(), written(&i.params)?);
        }
        Ok(c.into())
    }

    /// The model as `ops` would leave it, with the rows that are at hand: the
    /// dry run before this had them built.
    fn previewed(&mut self, ops: &[PatchOp]) -> Result<EvaluatedModel, ApiError> {
        let (mut next, _) = (self.store.preview(ops)).map_err(crate::session::patch_error)?;
        let mut model = self.evaluate(&next, &EvalOptions::default());
        let (rules, mut writes) = (PartRules::Edit, Vec::new());
        self.settle_parts(&mut next, &mut writes, &mut model, &rules, true)?;
        Ok(model)
    }
}

fn written<T: serde::Serialize>(v: &T) -> Result<Value, ApiError> {
    serde_json::to_value(v).map_err(|e| err(ApiErrorCode::Internal, e.to_string()))
}

/// What the call says of the component, the parameters apart.
fn fields(i: &PartPlaceIn) -> Result<Map<String, Value>, ApiError> {
    let all = [
        ("attach", written(&i.attach)?),
        ("mount", written(&i.mount)?),
        ("instances", written(&i.instances)?),
        ("material", written(&i.material)?),
        ("mass", written(&i.mass)?),
        ("appearance", written(&i.appearance)?),
    ];
    Ok((all.into_iter())
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| (k.to_owned(), v))
        .collect())
}

/// The edits that make the component `id` as the call says.
fn changes(
    i: &PartPlaceIn,
    id: &str,
    held: &Value,
    known: &BTreeMap<String, Param>,
) -> Result<Vec<PatchOp>, ApiError> {
    let taken = |what: String| {
        Err(with_hint(
            err(ApiErrorCode::Conflict, what),
            "give the part another id in the rocket with `id`",
        ))
    };
    match (held["type"].as_str(), held["document"].as_str()) {
        (Some("part"), Some(d)) if d == i.part => {}
        (Some("part"), Some(d)) => {
            return taken(format!("component `{id}` is the part `{d}`"));
        }
        _ => return taken(format!("there is already a component `{id}`")),
    }
    let mut set = fields(i)?;
    if !i.params.is_empty() {
        let mut params = held["params"].as_object().cloned().unwrap_or_default();
        // A name the part does not have keeps it from being built, and a caller
        // who gives the right one has no other way to say so.
        params.retain(|name, _| known.contains_key(name));
        for (name, v) in &i.params {
            params.insert(name.clone(), written(v)?);
        }
        set.insert("params".into(), params.into());
    }
    // `attach` and `mount` may not both say where the part is, so the one that
    // is given takes the other's say away.
    let mut ops = Vec::new();
    match (&i.attach, &i.mount) {
        (None, Some(m)) => {
            let mut attach = held["attach"].as_object().cloned().unwrap_or_default();
            let radial = attach.remove("radial").is_some();
            if (m.frame.is_some() && attach.remove("at").is_some()) || radial {
                set.insert("attach".into(), attach.into());
            }
        }
        (Some(a), None) if !held["mount"].is_null() && (a.at.is_some() || a.radial.is_some()) => {
            ops.push(PatchOp::Remove {
                path: format!("/c/{id}/mount"),
            });
        }
        _ => {}
    }
    if set.is_empty() {
        return Err(with_hint(
            err(
                ApiErrorCode::InvalidInput,
                format!("`{id}` is in the rocket and the call says nothing new of it"),
            ),
            "give what is to change: attach, mount, params, instances, material, mass or appearance",
        ));
    }
    let add = |(k, value): (String, Value)| PatchOp::Add {
        path: format!("/c/{id}/{k}"),
        value,
    };
    ops.extend(set.into_iter().map(add));
    Ok(ops)
}

fn sits(model: &EvaluatedModel, id: &str) -> Option<PartSits> {
    let c = model.components.iter().find(|c| c.id == id)?;
    let EvalShape::Part(p) = &c.shape else {
        return None;
    };
    let mm = |m: f64| (m * 1e9).round() / 1e6 + 0.0;
    Some(PartSits {
        parent: c.parent.clone(),
        x_fore_mm: mm(c.x_fore),
        x_aft_mm: mm(c.x_aft),
        copies: c.instances.len().max(1) as u32,
        built: p.status == PartStatus::Current,
        mount: p.mount.as_ref().map(|m| m.status),
    })
}
