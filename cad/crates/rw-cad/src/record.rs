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
//!
//! A sketch keeps where the edges it projects were when it was drawn: that says on
//! which side of them its points are ([`crate::sketch`]).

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

/// Where a sketch has the points of each thing it projects that a side is read
/// from, by its id, and its own points beside them: as the document has them, and
/// then where they are read, if that is somewhere else.
pub type Seen = BTreeMap<String, Vec<[f64; 2]>>;

/// What the record of a feature keeps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub bodies: Bodies,
    pub ways: Ways,
    pub seen: Seen,
}

fn rounded(x: f64, by: f64) -> f64 {
    (x * by).round() / by + 0.0
}

impl Record {
    /// As it is stored, or `None` when there is nothing to keep.
    #[must_use]
    pub fn write(&self) -> Option<Map<String, Value>> {
        let mut out = Map::new();
        out.insert("v".to_owned(), json!(VERSION));
        if !self.bodies.is_empty() {
            out.insert("bodies".to_owned(), json!(self.bodies));
        }
        if !self.ways.is_empty() {
            // Short, and the same where the last bits of a build are not.
            let short = |d: &V3| d.map(|c| rounded(c, 1e3));
            let ways = self.ways.iter().map(|(name, d)| (name, short(d)));
            out.insert("ways".to_owned(), json!(ways.collect::<BTreeMap<_, _>>()));
        }
        if !self.seen.is_empty() {
            let short = |all: &Vec<[f64; 2]>| -> Vec<[f64; 2]> {
                all.iter().map(|p| p.map(|c| rounded(c, 1e6))).collect()
            };
            let seen = self.seen.iter().map(|(id, all)| (id, short(all)));
            out.insert("seen".to_owned(), json!(seen.collect::<BTreeMap<_, _>>()));
        }
        (out.len() > 1).then_some(out)
    }

    /// Reads one. A missing or unknown one reads as empty: everything in it is then
    /// worked out afresh.
    #[must_use]
    pub fn read(record: Option<&Map<String, Value>>) -> Record {
        let record = record.filter(|r| r.get("v") == Some(&json!(VERSION)));
        let part = |name: &str| {
            let all = record.and_then(|r| r.get(name)?.as_object());
            (all.into_iter().flatten()).map(|(k, v)| (k.clone(), v.clone()))
        };
        Record {
            bodies: part("bodies")
                .filter_map(|(k, v)| Some((k, v.as_str()?.to_owned())))
                .collect(),
            ways: part("ways")
                .filter_map(|(k, v)| Some((k, serde_json::from_value(v).ok()?)))
                .collect(),
            seen: part("seen")
                .filter_map(|(k, v)| Some((k, serde_json::from_value(v).ok()?)))
                .collect(),
        }
    }
}
