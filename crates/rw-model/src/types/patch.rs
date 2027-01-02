//! `PatchOp`: RFC 6902 operations on id paths (`/c/fins/span`), the input of
//! `model_patch` and the WASM draft. Application: [`crate::patch`].

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

/// One RFC 6902 operation. `path` and `from` are JSON pointers into the source
/// model keyed by id (`/c/<id>/<field>`, `/params/<name>/value`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PatchOp {
    #[serde(deserialize_with = "path_value")]
    Add {
        path: String,
        value: serde_json::Value,
    },
    Remove {
        path: String,
    },
    #[serde(deserialize_with = "path_value")]
    Replace {
        path: String,
        value: serde_json::Value,
    },
    #[serde(deserialize_with = "from_path")]
    Move {
        from: String,
        path: String,
    },
    #[serde(deserialize_with = "from_path")]
    Copy {
        from: String,
        path: String,
    },
    #[serde(deserialize_with = "path_value")]
    Test {
        path: String,
        value: serde_json::Value,
    },
}

/// The fields of `add`, `replace`, and `test`. The variants with the same
/// fields share one deserializer: serde would otherwise generate a full visitor
/// per variant, about 3.5 kB each in the WASM module (docs/dev/wasm.md, Size).
fn path_value<'de, D: Deserializer<'de>>(d: D) -> Result<(String, serde_json::Value), D::Error> {
    #[derive(Deserialize)]
    struct PathValue {
        path: String,
        value: serde_json::Value,
    }
    PathValue::deserialize(d).map(|f| (f.path, f.value))
}

/// The fields of `move` and `copy`; shared as [`path_value`] is.
fn from_path<'de, D: Deserializer<'de>>(d: D) -> Result<(String, String), D::Error> {
    #[derive(Deserialize)]
    struct FromPath {
        from: String,
        path: String,
    }
    FromPath::deserialize(d).map(|f| (f.from, f.path))
}

/// A failed patch application.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PatchError {
    /// Index of the failing op.
    pub op: u32,
    pub path: String,
    pub message: String,
}

/// Applies `ops` to the source set (pure; M1.23). The Session applies the same
/// ops to the `toml_edit` documents (patch-equivalence, invariant I4).
/// Paths address the [`crate::patch::ModelValue`]; see [`crate::patch`].
pub fn apply(sources: &super::SourceSet, ops: &[PatchOp]) -> Result<super::SourceSet, PatchError> {
    crate::patch::apply_sources(sources, ops)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::PatchOp;

    /// The shared field deserializers keep each op's fields apart, keep a null
    /// `value`, ignore keys the op does not use, and report missing fields.
    #[test]
    fn ops_parse_and_round_trip() {
        for v in [
            json!({"op": "add", "path": "/a", "value": null}),
            json!({"op": "remove", "path": "/a"}),
            json!({"op": "replace", "path": "/a", "value": {"b": 1}}),
            json!({"op": "move", "from": "/a", "path": "/b"}),
            json!({"op": "copy", "from": "/a", "path": "/b"}),
            json!({"op": "test", "path": "/a", "value": 2.5}),
        ] {
            let op: PatchOp = serde_json::from_value(v.clone()).unwrap();
            assert_eq!(serde_json::to_string(&op).unwrap(), v.to_string());
        }
        let extra = json!({"op": "add", "path": "/a", "value": 1, "from": 3});
        assert!(serde_json::from_value::<PatchOp>(extra).is_ok());
        let err = |v: Value| {
            serde_json::from_value::<PatchOp>(v)
                .unwrap_err()
                .to_string()
        };
        assert_eq!(
            err(json!({"op": "test", "path": "/a"})),
            "missing field `value`"
        );
        assert_eq!(
            err(json!({"op": "copy", "path": "/a"})),
            "missing field `from`"
        );
    }
}
