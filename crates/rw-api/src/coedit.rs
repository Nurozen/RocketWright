//! A person and an agent on one project: who writes to which part, which parts
//! a person has open with changes of their own, and the copies of the project
//! from before an agent's turns.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::Origin;

/// A `part_edit` that is on its way: from when its call begins until it is
/// written or refused. One that only tries is not in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartWriting {
    pub part: String,
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

/// `rw://project/writing`, in the order the calls began.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PartsWriting(pub Vec<PartWriting>);

/// The parts a person has open with changes of their own, all of them: the
/// list takes the place of the one before.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartDraftIn {
    pub parts: Vec<String>,
}

/// The same list, as the session has it now.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct PartDraftOut {
    pub parts: Vec<String>,
}

/// A copy of the project's source and library files from before an agent's
/// turn wrote its first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectCopy {
    pub id: String,
    /// RFC 3339.
    pub ts: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// The last step of the history when it was taken; absent before the
    /// first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SnapshotListIn {}

/// The newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotListOut {
    pub snapshots: Vec<ProjectCopy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SnapshotRestoreIn {
    /// As `snapshot_list` has it.
    pub id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    /// Somebody agreed that parts the copy does not have are deleted, where
    /// nobody can be asked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_delete: bool,
}
