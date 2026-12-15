//! `export_preview` through the sidecar (R7.4, I18): unlisted, answers the
//! app with the meshes in the structured content only, writes nothing, and
//! answers a call Lecturn proxied as an unknown tool.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use common::*;
use serde_json::json;

#[test]
fn export_preview_through_the_sidecar_is_internal_and_writes_nothing() {
    let p = TempProject::fixture("fixtures/printable-kit");
    let mut s = Sidecar::started(&p.0);
    let tools = s.rpc.result("tools/list", json!({}));
    assert!(
        !tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "export_preview")
    );
    let args = json!({"format": "stl", "components": ["fins"], "path": "exports/fins.stl"});
    let r = s.rpc.tool("export_preview", args.clone());
    assert!(r.get("isError").is_none_or(|v| v == false), "{r}");
    let out = &r["structuredContent"];
    assert_eq!(out["solids"][0]["name"], "fins", "{out}");
    assert!(out["svg"].is_null());
    assert_eq!(out["coarsened"], false);
    // The text block names the solids; the bytes go once, in the structured content.
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(!text.contains("b64"), "{text}");
    assert!(!p.0.join("exports").exists());
    let proxied = s.rpc.call(
        "tools/call",
        json!({"name": "export_preview", "arguments": args,
               "_meta": {"lecturn/context": {"workspaceRoot": "/x", "threadId": "t"}}}),
    );
    assert!(proxied.get("error").is_some(), "{proxied}");
}
