//! The rocket a design check is of when it is not the one in the files: another
//! variant or configuration, or values of the caller's own. A part whose values
//! that changes has a row of its own, as it would after the edit, so it is built
//! as a dry run of the edit has it built. Nothing is written.

use std::collections::BTreeSet;

use rw_api::ApiError;
use rw_check::CheckReport;
use rw_check::diag::W_PART_PENDING;
use rw_model::parts::{self, Rocket};
use rw_model::{EvalOptions, EvaluatedModel};

use super::settle::{Wanted, settle};
use super::{Missing, PartRules, Session, Task};
use crate::store::TomlStore;

/// The project's files evaluated with `options`. `store` has the rows that are
/// at hand for that, which the project's own lock has not.
#[derive(Debug, Clone)]
pub(in crate::session) struct WhatIf {
    pub options: EvalOptions,
    pub store: TomlStore,
    pub model: EvaluatedModel,
}

impl Session {
    /// The rocket at `options`, `None` when that is the project as it is. Fails and leaves a ticket when a command that may
    /// wait finds a part there that is not built; one the kernel gives up on
    /// stays pending, and the check says so.
    pub(in crate::session) fn what_if(
        &mut self,
        options: &EvalOptions,
    ) -> Result<Option<WhatIf>, ApiError> {
        if *options == EvalOptions::default() {
            return Ok(None);
        }
        let mut store = self.store.clone();
        let mut model = self.evaluate(&store, options);
        if super::placed(&model).next().is_some() {
            let sources = self.library.eval_sources(store.sources());
            let mut rocket = Rocket::with_options(sources, options.clone(), &model);
            self.keep_held(&mut store, &mut rocket, &PartRules::Edit);
            let wanted = self.wanted(&store, &rocket, &PartRules::Edit);
            let left = settle(&mut store, &mut rocket, &wanted, &self.at_hand())?;
            self.build_what_if(&store, rocket, wanted, left)?;
            model = self.evaluate(&store, options);
        }
        Ok(Some(WhatIf {
            options: options.clone(),
            store,
            model,
        }))
    }

    /// Nothing in the project waits for a part at values that are not in it, so
    /// the hint of `RW-W151` does not help here: says why it was not built.
    pub(in crate::session) fn say_what_was_not_built(
        &self,
        what: &WhatIf,
        report: &mut CheckReport,
    ) {
        for d in &mut report.diagnostics {
            let id = (d.path.as_deref())
                .filter(|_| d.code == W_PART_PENDING)
                .and_then(|p| p.strip_prefix("/c/")?.strip_suffix("/document"));
            let Some((_, p)) = id.and_then(|id| super::placed(&what.model).find(|c| c.0 == id))
            else {
                continue;
            };
            // It waits in the project too.
            if super::placed(&self.model).any(|(_, now)| now.key == p.key) {
                continue;
            }
            let key = p.key.as_deref().unwrap_or_default();
            let build = parts::build_key(key, self.cad.kernel_pin());
            d.hint = Some(match self.parts.cache.fault(&build) {
                Some(why) => format!("The CAD worker could not build it at these values: {why}"),
                None => "The CAD worker was not there to build it at these values: `rw cad \
                         doctor` says why. Then check again."
                    .to_owned(),
            });
        }
    }

    /// Leaves a ticket for what `left` names, but for what the kernel has given
    /// up on and what needs that.
    fn build_what_if(
        &mut self,
        store: &TomlStore,
        rocket: Rocket,
        wanted: Wanted,
        left: Vec<String>,
    ) -> Result<(), ApiError> {
        let (Missing::Ask { .. }, Wanted::AllBut(mut but)) = (self.parts.missing, wanted) else {
            return Ok(());
        };
        if self.unfinished {
            return Ok(());
        }
        let (lock, uses) = (store.lock(), rocket.uses(store.lock()));
        let pin = self.cad.kernel_pin();
        let mut rows: Vec<String> = Vec::new();
        let mut hopeless: BTreeSet<String> = BTreeSet::new();
        for (id, used) in uses.iter().filter(|(id, _)| left.contains(id)) {
            let key = rocket.part(lock, used).0.key;
            match key.filter(|k| {
                let build = parts::build_key(k, pin);
                self.parts.cache.fault(&build).is_none()
            }) {
                Some(key) => rows.push(key),
                None => {
                    hopeless.insert(id.clone());
                }
            }
        }
        while let Some((id, _)) = uses.iter().find(|(id, used)| {
            left.contains(id)
                && !hopeless.contains(*id)
                && !rocket.needs(lock, used).is_disjoint(&hopeless)
        }) {
            hopeless.insert(id.clone());
        }
        if left.iter().all(|id| hopeless.contains(id)) {
            return Ok(());
        }
        let faces = rocket.faces().into_iter();
        rows.extend(faces.filter(|u| left.contains(&u.id())).map(|u| u.key));
        but.extend(hopeless);
        let task = Task::Parts {
            next: Box::new(store.clone()),
            rocket: Box::new(rocket),
            wanted: Wanted::AllBut(but),
            forgiving: true,
        };
        Err(self.leave(format!("rows {}", rows.join(" ")), task))
    }
}
