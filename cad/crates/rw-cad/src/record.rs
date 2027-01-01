//! What a feature's `[record]` keeps between builds.
//!
//! Most names follow from the document alone. The names of bodies do not:
//! when a feature leaves several, which of them is `f6` and which `f6.2`
//! would otherwise be settled by their size, and a changed dimension could
//! swap them. So a feature that leaves more than one body it touched writes
//! down, for each, a face only that body has.
//!
//! An edge and a round face have a line and no direction. One is chosen when a
//! feature first takes its direction from one, and written down: worked out
//! again from the shape it could turn round when the shape changes a little.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::vector::V3;

/// Written into every record; a record of another version is not used.
pub const VERSION: u64 = 1;

/// The bodies after a feature: each stored body name with the stored name of
/// a face on it and on no other body.
pub type Bodies = BTreeMap<String, String>;

/// Which way each edge and round face points that gives a feature a direction,
/// by its stored name. It only has to tell one way from the other.
pub type Ways = BTreeMap<String, V3>;

/// The record of a feature, or `None` when it has nothing to keep.
#[must_use]
pub fn write(bodies: &Bodies, ways: &Ways) -> Option<Map<String, Value>> {
    if bodies.is_empty() && ways.is_empty() {
        return None;
    }
    let mut out = Map::new();
    out.insert("v".to_owned(), json!(VERSION));
    if !bodies.is_empty() {
        out.insert("bodies".to_owned(), json!(bodies));
    }
    if !ways.is_empty() {
        // Short, and the same where the last bits of a build are not.
        let short = |d: &V3| d.map(|c| (c * 1000.0).round() / 1000.0 + 0.0);
        let ways: BTreeMap<&String, V3> = ways.iter().map(|(name, d)| (name, short(d))).collect();
        out.insert("ways".to_owned(), json!(ways));
    }
    Some(out)
}

/// Reads a record. A missing or unknown one reads as empty: the names are
/// then given afresh.
#[must_use]
pub fn read(record: Option<&Map<String, Value>>) -> (Bodies, Ways) {
    let record = record.filter(|r| r.get("v") == Some(&json!(VERSION)));
    let part = |name: &str| {
        let all = record.and_then(|r| r.get(name)?.as_object());
        all.into_iter().flatten()
    };
    let bodies = part("bodies");
    let ways = part("ways");
    (
        bodies
            .filter_map(|(name, face)| Some((name.clone(), face.as_str()?.to_owned())))
            .collect(),
        ways.filter_map(|(name, d)| Some((name.clone(), serde_json::from_value(d.clone()).ok()?)))
            .collect(),
    )
}
