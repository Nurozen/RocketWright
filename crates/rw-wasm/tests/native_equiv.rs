//! The WASM bodies equal the sidecar's `Session` on `fixtures/research-vehicle`
//! (I4): same evaluated model, same static check, and a draft patch previews
//! the model the Session commits. The node-target twin of this test is
//! `app/packages/rw-wasm/src/index.test.ts` (it runs the wasm32 build).
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rw_api::{CallCtx, Command, ModelPatchIn, Origin};
use rw_model::source::PART_LOCK;
use rw_model::{PartNames, PartRow, PartStatus, PatchOp};
use rw_project::session::{Session, SessionOptions};
use rw_project::testutil::TempDir;
use serde_json::Value;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/research-vehicle")
}

fn files_json(s: &Session) -> String {
    serde_json::to_string(&s.files().files).unwrap()
}

#[test]
fn eval_and_check_equal_the_session() {
    let s = Session::open(&fixture(), SessionOptions::read_only()).expect("open fixture");
    let files = files_json(&s);

    let m = rw_wasm::api::eval_model(&files).expect("eval");
    assert_eq!(&m, s.model(), "eval_model == Session model");
    // The 12 concept-tree parts plus the stowed streamer and flight computer.
    assert_eq!(m.components.len(), 14);

    let d = rw_wasm::api::apply_and_eval(&files, "[]").expect("apply_and_eval");
    assert_eq!(&d.evaluated, s.model());
    assert_eq!(
        &d.check,
        s.report(),
        "apply_and_eval check == Session report"
    );

    // Without the texts, check_static's inputs list only the motors.
    let mut c = rw_wasm::api::check_static(&serde_json::to_string(s.model()).unwrap()).unwrap();
    let mut want = s.report().clone();
    c.inputs.clear();
    want.inputs.clear();
    assert_eq!(c, want);
}

/// A part that reads a parameter of the fixture rocket.
fn sled(length: &str) -> String {
    format!(
        r#"format = 1
name = "Sled"

[params.length]
value = "{length}"
kind = "length"

[[features]]
id = "f1"
name = "Up"
kind = "plane"
base = {{ plane = "xy" }}
offset = "= params.length + rocket.params.sled_gap"
"#
    )
}

/// The same with a custom part in the project. Neither evaluator reads its
/// document: both go by the part lock, find the row while it is true, and call
/// the part pending as soon as it is not, with no CAD worker anywhere.
#[test]
fn custom_parts_read_alike() {
    let d = TempDir::new("wasm-parts");
    rw_project::testutil::copy_dir(&fixture(), d.path());
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.path().join("parts")).unwrap();
        std::fs::write(d.path().join(rel), text).unwrap();
    };
    let rocket = std::fs::read_to_string(d.path().join("rocket.rw.toml")).unwrap();
    let gap = "\n[params.sled_gap]\nvalue = \"3 mm\"\n";
    write("rocket.rw.toml", &format!("{rocket}{gap}"));
    write("parts/sled.part.toml", &sled("150 mm"));

    let alike = |s: &Session, status: PartStatus| {
        let files = files_json(s);
        let got = rw_wasm::api::apply_and_eval(&files, "[]").unwrap();
        assert_eq!(&got.evaluated, s.model());
        assert_eq!(&got.check, s.report());
        assert!(got.check.inputs.contains_key(PART_LOCK));
        assert!(!got.check.inputs.contains_key("parts/sled.part.toml"));
        assert_eq!(&rw_wasm::api::eval_model(&files).unwrap(), s.model());
        assert_eq!(got.evaluated.parts["sled"].status, status);
        got.evaluated.parts["sled"].clone()
    };

    // Opened for the first time: nothing is built.
    let s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let key = alike(&s, PartStatus::Pending).key.unwrap();
    // What a session with a worker writes.
    let mut lock = s.store().lock().clone();
    drop(s);
    let row = PartRow {
        key: key.clone(),
        pin: "test".into(),
        inputs: BTreeMap::new(),
        bodies: 1,
        volume: 3.1337e-5,
        area: 0.012,
        center: [0.075, 0.0, 0.0],
        inertia: [1e-9, 2e-9, 2e-9, 0.0, 0.0, 0.0],
        min: [0.0; 3],
        max: [0.15, 0.058, 0.02],
        frames: BTreeMap::new(),
        names: PartNames {
            count: 26,
            hash: "n".into(),
        },
    };
    lock.parts.get_mut("sled").unwrap().put_row(row.clone());
    write(PART_LOCK, &lock.to_text());
    let s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    assert_eq!(alike(&s, PartStatus::Current).row, Some(row));

    // A draft that changes what the part reads: no stale number in the preview.
    let op = r#"[{"op":"replace","path":"/params/sled_gap/value","value":"4 mm"}]"#;
    let draft = rw_wasm::api::apply_and_eval(&files_json(&s), op).unwrap();
    assert_eq!(draft.evaluated.parts["sled"].status, PartStatus::Pending);
    assert_eq!(draft.evaluated.parts["sled"].row, None);
    // One that does not.
    let op = r#"[{"op":"replace","path":"/name","value":"Other"}]"#;
    let draft = rw_wasm::api::apply_and_eval(&files_json(&s), op).unwrap();
    assert_eq!(draft.evaluated.parts, s.model().parts);
    drop(s);

    // The document edited by hand: pending in both, for a session that may
    // write the lock and for one that may not.
    write("parts/sled.part.toml", &sled("160 mm"));
    let s = Session::open(d.path(), SessionOptions::read_only()).unwrap();
    let part = alike(&s, PartStatus::Pending);
    assert_ne!(part.key, Some(key));
    let s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    assert_eq!(alike(&s, PartStatus::Pending), part);
}

#[test]
fn glb_nodes_are_component_ids() {
    let s = Session::open(&fixture(), SessionOptions::read_only()).expect("open fixture");
    let glb = rw_wasm::api::mesh_glb(&serde_json::to_string(s.model()).unwrap(), "{}").unwrap();
    assert_eq!(&glb[0..4], b"glTF");
    let len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let doc: Value = serde_json::from_slice(&glb[20..20 + len]).unwrap();
    let roots: Vec<String> = doc["scenes"][0]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            doc["nodes"][i.as_u64().unwrap() as usize]["name"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    let ids: Vec<String> = s.model().components.iter().map(|c| c.id.clone()).collect();
    assert_eq!(roots, ids);
    let fins = doc["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "fins")
        .unwrap();
    assert_eq!(
        fins["children"].as_array().map(Vec::len),
        Some(4),
        "4 fin instances"
    );
}

#[test]
fn draft_preview_equals_the_committed_patch() {
    let tmp = TempDir::new("wasm-equiv");
    copy_dir(&fixture(), tmp.path());
    let mut s = Session::open(tmp.path(), SessionOptions::writer()).expect("open copy");
    let files = files_json(&s);
    let ops: Vec<PatchOp> = serde_json::from_str(
        r#"[{"op":"replace","path":"/params/fin_span/value","value":"100 mm"},
            {"op":"replace","path":"/c/airframe/length","value":"320 mm"}]"#,
    )
    .unwrap();
    let preview =
        rw_wasm::api::apply_and_eval(&files, &serde_json::to_string(&ops).unwrap()).unwrap();
    let ctx = CallCtx {
        origin: Origin::Ui,
        thread: None,
        tool_call: None,
        label: None,
    };
    s.execute(
        &Command::ModelPatch(ModelPatchIn {
            ops,
            dry_run: false,
            label: None,
        }),
        &ctx,
    )
    .expect("patch");
    assert_eq!(
        &preview.evaluated,
        s.model(),
        "preview == committed model (I4)"
    );
    let (mut a, mut b) = (preview.check.clone(), s.report().clone());
    a.inputs.clear();
    b.inputs.clear();
    assert_eq!(a, b, "preview check == committed check (inputs aside)");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dst = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dst);
        } else {
            std::fs::copy(e.path(), &dst).unwrap();
        }
    }
}
