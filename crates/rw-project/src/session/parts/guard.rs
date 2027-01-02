//! Calls that take away more of a part than a slip should be able to (R12.1,
//! M6): most of its features in one call, the whole part, or a restore to a
//! step without them. Somebody has to agree first.
//!
//! The prompt cannot be raised from inside a command, so whoever has one (the
//! MCP server) asks [`Session::preflight`] before it runs the command, and
//! runs it with what was answered. The answer holds for the call and the
//! project it was given for: each attempt works out again what would be lost,
//! and a call that would now lose something nobody was asked about writes
//! nothing.

use rw_api::{
    ApiError, ApiErrorCode, CallCtx, Command, HistoryRestoreIn, Origin, PartEditIn, PartOp,
};
use rw_part::document::{Feature, PartDoc};

use super::find::feature;
use super::{Session, err, used_parts, with_hint};
use crate::layout::sha256_hex;
use crate::store::TomlStore;

/// What a call would take away, from the project as it was then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preflight {
    /// The project revision this was worked out on.
    revision: String,
    /// The call.
    digest: String,
    /// What a person has to agree to, in words for them. `None`: nothing.
    pub asks: Option<String>,
}

impl Preflight {
    /// Whether this was worked out for the same call as `other`.
    pub fn same_call(&self, other: &Preflight) -> bool {
        self.digest == other.digest
    }
}

/// The answer to an approval that no longer fits.
pub fn asked_for_something_else() -> ApiError {
    with_hint(
        err(
            ApiErrorCode::Conflict,
            "the project or the call is not the one this approval was given for; nothing is written",
        ),
        "read the part again and send the call once more; the person is asked about it as it is now",
    )
}

/// `name`, short enough for the line it stands in.
fn short(name: &str) -> String {
    match name.chars().count() > 20 {
        true => name.chars().take(19).chain(['\u{2026}']).collect(),
        false => name.to_owned(),
    }
}

/// `6 of 10 features of Shroud` when more than half of `before` are not among
/// `after`.
fn most_features(before: &PartDoc, after: &[Feature]) -> Option<String> {
    let all = before.features.len();
    let lost = (before.features.iter())
        .filter(|f| !after.iter().any(|a| a.id == f.id))
        .count();
    (2 * lost > all).then(|| format!("{lost} of {all} features of {}", short(&before.name)))
}

impl Session {
    /// What `cmd` would take away that somebody has to agree to, on the
    /// project as it is on disk. `None` for a command that takes no parts or
    /// features away, whatever its arguments are.
    pub fn preflight(&mut self, cmd: &Command) -> Option<Preflight> {
        self.catch_up();
        self.preflight_now(cmd)
    }

    fn preflight_now(&self, cmd: &Command) -> Option<Preflight> {
        let asks = match cmd {
            Command::PartEdit(i) if !i.dry_run => self.batch_deletes(i),
            Command::HistoryRestore(i) if !i.dry_run => self.restore_deletes(i),
            Command::SnapshotRestore(i) if !i.dry_run => (self.snapshot_files(&i.id).ok())
                .and_then(|files| {
                    let then = Self::snapshot_sources(&files).0;
                    self.restored_deletes(&then, "a copy")
                }),
            _ => return None,
        };
        let digest = serde_json::to_vec(cmd).unwrap_or_default();
        Some(Preflight {
            revision: self.project_revision(),
            digest: sha256_hex(&digest),
            asks,
        })
    }

    /// A batch that will be refused anyway asks for nothing.
    fn batch_deletes(&self, i: &PartEditIn) -> Option<String> {
        let doc = self.document(&i.part).ok()?;
        if matches!(i.ops[..], [PartOp::DeletePart {}]) {
            let used = (self.store.parts())
                .any(|(other, _)| used_parts(self.store.lock(), other).any(|u| u == i.part));
            let used = used || !self.placed_by(&i.part).is_empty();
            return (!used).then(|| format!("Deletes the part {} and its file", short(&doc.name)));
        }
        // Names can move from one feature to another within the batch. An op
        // that names something else is left to the command.
        let mut after = doc.clone();
        for op in &i.ops {
            match op {
                PartOp::DeleteFeature { feature: f } => {
                    if let Ok(at) = feature(&after, f) {
                        after.features.remove(at);
                    }
                }
                PartOp::RenameFeature { feature: f, name } => {
                    if let Ok(at) = feature(&after, f) {
                        after.features[at].name.clone_from(name);
                    }
                }
                PartOp::AddFeature { name, .. } => {
                    let mut new = doc.features.first()?.clone();
                    new.id = String::new();
                    new.name = name.clone().unwrap_or_default();
                    after.features.push(new);
                }
                _ => {}
            }
        }
        most_features(doc, &after.features).map(|what| format!("Deletes {what}"))
    }

    fn restore_deletes(&self, i: &HistoryRestoreIn) -> Option<String> {
        let (then, _) = self.store_at(&i.version).ok()?;
        self.restored_deletes(&then, &short(&i.version))
    }

    /// What going back to `then`, which is called `version`, takes away.
    fn restored_deletes(&self, then: &TomlStore, version: &str) -> Option<String> {
        let then_has = |id: &str| then.parts().find(|(t, _)| *t == id).map(|(_, d)| d);
        let mut gone = Vec::new();
        let mut thinned = Vec::new();
        for (id, doc) in self.store.parts() {
            match then_has(id) {
                None => gone.push(short(&doc.name)),
                Some(t) => thinned.extend(most_features(doc, &t.features)),
            }
        }
        let what = match (&gone[..], &thinned[..]) {
            ([], []) => return None,
            ([one], []) => format!("the part {one}"),
            ([], [one]) => one.clone(),
            ([], many) => format!("most features of {} parts", many.len()),
            (many, []) => format!("{} parts", many.len()),
            (gone, thinned) => format!("much of {} parts", gone.len() + thinned.len()),
        };
        Some(format!("Restoring {version} deletes {what}"))
    }

    /// Lets a call go on that takes nothing away, or that somebody agreed to:
    /// through the prompt (`self.parts.answer`), or by saying so in the call
    /// where nobody could be asked. A person in the window has asked for it
    /// themselves.
    pub(crate) fn permit(&self, cmd: &Command, ctx: &CallCtx) -> Result<(), ApiError> {
        if ctx.origin == Origin::Ui {
            return Ok(());
        }
        let Some(now) = self.preflight_now(cmd) else {
            return Ok(());
        };
        let confirmed = match cmd {
            Command::PartEdit(i) => i.confirm_delete,
            Command::HistoryRestore(i) => i.confirm_delete,
            Command::SnapshotRestore(i) => i.confirm_delete,
            _ => false,
        };
        match (&self.parts.answer, now.asks.as_deref()) {
            (None, Some(what)) if !confirmed => Err(with_hint(
                err(
                    ApiErrorCode::ApprovalRequired,
                    format!("{what}: a person has to agree; nothing is written"),
                ),
                "ask them, and send the call with confirm_delete: true when they do; or delete less",
            )),
            (None, _) => Ok(()),
            (Some(then), _) if !then.same_call(&now) => Err(asked_for_something_else()),
            (Some(then), asks) => match (&then.asks, asks) {
                (None, None) => Ok(()),
                (Some(_), _) if then.revision == now.revision => Ok(()),
                _ => Err(asked_for_something_else()),
            },
        }
    }
}
