//! What a feature's `[record]` keeps between builds.
//!
//! Most names follow from the document alone. The names of bodies do not:
//! when a feature leaves several, which of them is `f6` and which `f6.2`
//! would otherwise be settled by their size, and a changed dimension could
//! swap them. So a feature that leaves more than one body it touched writes
//! down, for each, a face only that body has.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// Written into every record; a record of another version is not used.
pub const VERSION: u64 = 1;

/// The bodies after a feature: each stored body name with the stored name of
/// a face on it and on no other body.
pub type Bodies = BTreeMap<String, String>;

/// The record of a feature, or `None` when it has nothing to keep.
#[must_use]
pub fn write(bodies: &Bodies) -> Option<Map<String, Value>> {
    if bodies.is_empty() {
        return None;
    }
    let mut out = Map::new();
    out.insert("v".to_owned(), json!(VERSION));
    out.insert("bodies".to_owned(), json!(bodies));
    Some(out)
}

/// Reads a record. A missing or unknown one reads as empty: the names are
/// then given afresh.
#[must_use]
pub fn read(record: Option<&Map<String, Value>>) -> Bodies {
    let Some(record) = record.filter(|r| r.get("v") == Some(&json!(VERSION))) else {
        return Bodies::new();
    };
    let bodies = record.get("bodies").and_then(Value::as_object);
    let each = bodies.into_iter().flatten();
    each.filter_map(|(name, face)| Some((name.clone(), face.as_str()?.to_owned())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_back() {
        let b = Bodies::from([("f6".to_owned(), "f1:side:l2".to_owned())]);
        assert_eq!(read(write(&b).as_ref()), b);
        assert_eq!(write(&Bodies::new()), None);
        let mut other = write(&b).unwrap();
        other.insert("v".to_owned(), json!(2));
        assert!(read(Some(&other)).is_empty());
    }
}
