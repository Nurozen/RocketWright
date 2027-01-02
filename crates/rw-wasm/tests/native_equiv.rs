//! The WASM bodies equal the sidecar's `Session` on `fixtures/research-vehicle`
//! (I4): same evaluated model, same static check, and a draft patch previews
//! the model the Session commits. The node-target twin of this test is
//! `app/packages/rw-wasm/src/index.test.ts` (it runs the wasm32 build).
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rw_api::{CallCtx, Command, ModelPatchIn, Origin};
use rw_model::parts::{LockedFace, Rocket};
use rw_model::source::PART_LOCK;
use rw_model::{MountStatus, PartFrame, PartNames, PartRow, PartStatus, PatchOp};
use rw_project::session::{Session, SessionOptions};
use rw_project::testutil::TempDir;
use serde_json::Value;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/research-vehicle")
}

/// What the page can work out of a session's report. The solid checks are the
/// kernel's, which the page does not have: it takes them from the sidecar's
/// report when that arrives, and its own evaluation carries none.
fn page_report(s: &Session) -> rw_check::CheckReport {
    let mut report = s.report().clone();
    report.solids = None;
    report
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

    let d = rw_wasm::api::apply_and_eval(&files, "[]", "").expect("apply_and_eval");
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
        let got = rw_wasm::api::apply_and_eval(&files, "[]", "").unwrap();
        assert_eq!(&got.evaluated, s.model());
        assert_eq!(got.check, page_report(s));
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
        looks: Vec::new(),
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
    let draft = rw_wasm::api::apply_and_eval(&files_json(&s), op, "").unwrap();
    assert_eq!(draft.evaluated.parts["sled"].status, PartStatus::Pending);
    assert_eq!(draft.evaluated.parts["sled"].row, None);
    // One that does not.
    let op = r#"[{"op":"replace","path":"/name","value":"Other"}]"#;
    let draft = rw_wasm::api::apply_and_eval(&files_json(&s), op, "").unwrap();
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

/// Two copies of a part in the rocket, one with a value of its own: the page
/// finds the same rows, and the same mass, as the session; and a draft that
/// moves one of them away from its row says so in both.
#[test]
fn placed_parts_weigh_the_same() {
    let d = TempDir::new("wasm-placed");
    rw_project::testutil::copy_dir(&fixture(), d.path());
    std::fs::create_dir_all(d.path().join("parts")).unwrap();
    let write = |rel: &str, text: &str| std::fs::write(d.path().join(rel), text).unwrap();
    let rocket = std::fs::read_to_string(d.path().join("rocket.rw.toml")).unwrap();
    let placed = r#"
[params.sled_gap]
value = "3 mm"

[materials.test_pla]
density = "1240 kg/m^3"

[c.sled_a]
type = "part"
document = "sled"
material = "test_pla"
attach = { to = "airframe.fore", at = "fore", offset = "60 mm" }

[c.sled_b]
type = "part"
document = "sled"
params = { length = "100 mm" }
material = "test_pla"
attach = { to = "sled_a.aft", at = "fore" }
"#;
    write("rocket.rw.toml", &format!("{rocket}{placed}"));
    write("parts/sled.part.toml", &sled("150 mm"));

    let shape = |m: &rw_model::EvaluatedModel, id: &str| {
        let c = m.components.iter().find(|c| c.id == id).unwrap();
        match &c.shape {
            rw_model::EvalShape::Part(p) => (**p).clone(),
            other => panic!("{other:?}"),
        }
    };
    let alike = |s: &Session| {
        let files = files_json(s);
        let got = rw_wasm::api::apply_and_eval(&files, "[]", "").unwrap();
        assert_eq!(&got.evaluated, s.model());
        assert_eq!(got.check, page_report(s));
        assert_eq!(got.evaluated.model_hash, s.model().model_hash);
        got
    };
    let s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let pending = alike(&s);
    let mut lock = s.store().lock().clone();
    drop(s);
    for (id, volume, length) in [("sled_a", 3.0e-5, 0.15), ("sled_b", 2.0e-5, 0.1)] {
        let p = shape(&pending.evaluated, id);
        assert_eq!(p.status, PartStatus::Pending);
        lock.parts.get_mut("sled").unwrap().put_row(PartRow {
            key: p.key.unwrap(),
            pin: "test".into(),
            inputs: BTreeMap::new(),
            bodies: 1,
            volume,
            area: 0.012,
            center: [length / 2.0, 0.001, 0.0],
            inertia: [1e-9, 2e-9, 2e-9, 0.0, 0.0, 0.0],
            min: [0.0, -0.01, -0.01],
            max: [length, 0.01, 0.01],
            frames: BTreeMap::new(),
            looks: Vec::new(),
            names: PartNames {
                count: 26,
                hash: "n".into(),
            },
        });
    }
    write(PART_LOCK, &lock.to_text());
    let s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let built = alike(&s);
    let added = built.check.mass.dry - pending.check.mass.dry;
    assert!((added - 1240.0 * 5.0e-5).abs() < 1e-12, "{added}");
    assert_ne!(built.evaluated.model_hash, pending.evaluated.model_hash);

    // A draft of one copy's value: its row is gone at once, the other's is not.
    let op = r#"[{"op":"replace","path":"/c/sled_b/params/length","value":"90 mm"}]"#;
    let draft = rw_wasm::api::apply_and_eval(&files_json(&s), op, "").unwrap();
    assert_eq!(
        shape(&draft.evaluated, "sled_a").status,
        PartStatus::Current
    );
    assert_eq!(
        shape(&draft.evaluated, "sled_b").status,
        PartStatus::Pending
    );
    assert!(draft.check.mass.dry < built.check.mass.dry);
    let glb = rw_wasm::api::mesh_glb(&serde_json::to_string(s.model()).unwrap(), "{}").unwrap();
    assert_eq!(&glb[0..4], b"glTF");
}

/// A part on the mate frame of another, and one on a named face of a tube: both
/// evaluators put them at the same place, and both say it is not known as soon
/// as a draft changes what they sit on.
#[test]
fn mounted_parts_sit_alike() {
    let d = TempDir::new("wasm-mount");
    rw_project::testutil::copy_dir(&fixture(), d.path());
    std::fs::create_dir_all(d.path().join("parts")).unwrap();
    let write = |rel: &str, text: &str| std::fs::write(d.path().join(rel), text).unwrap();
    let rocket = std::fs::read_to_string(d.path().join("rocket.rw.toml")).unwrap();
    let placed = r#"
[params.sled_gap]
value = "3 mm"

[c.sled_a]
type = "part"
document = "sled"
mass = "20 g"
params = { length = "= parent.length / 2" }
attach = { to = "airframe.mid", at = "mid" }

[c.on_part]
type = "part"
document = "sled"
mass = "5 g"
attach = { to = "airframe.fore", spin = "20 deg" }
mount = { on = "sled_a.f2", frame = "f2", turn = "33 deg", flip = true, offset = { x = "5 mm", z = "1 mm" } }
instances = { count = 3, pattern = "radial" }

[c.on_face]
type = "part"
document = "sled"
mass = "5 g"
attach = { to = "airframe.aft", at = "aft" }
mount = { on = { component = "airframe", face = "s1/aft", label = "Aft end" }, turn = "12 deg" }
"#;
    write("rocket.rw.toml", &format!("{rocket}{placed}"));
    let frame = "\n[[features]]\nid = \"f2\"\nname = \"Seat\"\nkind = \"mate_frame\"\norigin = { point = \"origin\" }\n";
    write("parts/sled.part.toml", &format!("{}{frame}", sled("90 mm")));

    let shape = |m: &rw_model::EvaluatedModel, id: &str| {
        let c = m.components.iter().find(|c| c.id == id).unwrap();
        match &c.shape {
            rw_model::EvalShape::Part(p) => (**p).clone(),
            other => panic!("{other:?}"),
        }
    };
    let status = |m: &rw_model::EvaluatedModel, id: &str| shape(m, id).mount.unwrap().status;
    let alike = |s: &Session| {
        let got = rw_wasm::api::apply_and_eval(&files_json(s), "[]", "").unwrap();
        assert_eq!(&got.evaluated, s.model());
        assert_eq!(got.check, page_report(s));
        got.evaluated
    };
    let s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = alike(&s);
    let errors = |d: &&rw_model::Diagnostic| d.code.starts_with("RW-E");
    assert_eq!(before.diagnostics.iter().find(errors), None);
    for id in ["on_part", "on_face"] {
        assert_eq!(status(&before, id), MountStatus::Pending);
    }
    let mut lock = s.store().lock().clone();
    let faces = Rocket::new(s.store().sources().clone(), s.model()).faces();
    drop(s);
    let up = |origin: [f64; 3]| PartFrame {
        origin,
        x: [0.6, 0.8, 0.0],
        z: [0.0, 0.0, 1.0],
    };
    for (id, length) in [("sled_a", 0.15), ("on_part", 0.09)] {
        lock.parts.get_mut("sled").unwrap().put_row(PartRow {
            key: shape(&before, id).key.unwrap(),
            pin: "test".into(),
            inputs: BTreeMap::new(),
            bodies: 1,
            volume: length * 2.0e-4,
            area: 0.012,
            center: [length / 2.0, 0.001, 0.0],
            inertia: [1e-9, 2e-9, 2e-9, 1e-10, 0.0, 0.0],
            min: [0.0, -0.01, -0.01],
            max: [length, 0.01, 0.01],
            frames: [("f2".to_owned(), up([length / 3.0, 0.002, 0.01]))].into(),
            looks: Vec::new(),
            names: PartNames {
                count: 26,
                hash: "n".into(),
            },
        });
    }
    assert_eq!(faces.len(), 1);
    for f in faces {
        lock.put_face(LockedFace {
            component: f.component,
            face: f.face,
            key: f.key,
            pin: "test".into(),
            frame: up([0.3, 0.02, 0.0]),
        });
    }
    write(PART_LOCK, &lock.to_text());
    let s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let built = alike(&s);
    for id in ["on_part", "on_face"] {
        assert_eq!(status(&built, id), MountStatus::Current);
        assert!(shape(&built, id).mount.unwrap().pose.is_some());
    }
    assert_ne!(built.model_hash, before.model_hash);

    // Drafts of the tube: another length changes the first part, and with it
    // both of what they sit on; one of its bore only the face.
    let draft = |field: &str, value: &str| {
        let op = format!(r#"[{{"op":"replace","path":"/c/airframe/{field}","value":"{value}"}}]"#);
        let got = rw_wasm::api::apply_and_eval(&files_json(&s), &op, "").unwrap();
        (
            status(&got.evaluated, "on_part"),
            status(&got.evaluated, "on_face"),
        )
    };
    assert_eq!(
        draft("length", "333 mm"),
        (MountStatus::Pending, MountStatus::Pending)
    );
    assert_eq!(
        draft("id", "52 mm"),
        (MountStatus::Current, MountStatus::Pending)
    );
    assert_eq!(
        draft("name", "Tube"),
        (MountStatus::Current, MountStatus::Current)
    );

    // A face that nothing was mounted on before has no row; the page that had
    // it measured gives it along.
    let rows = std::mem::take(&mut lock.faces);
    let mut files: BTreeMap<String, String> = serde_json::from_str(&files_json(&s)).unwrap();
    files.insert(PART_LOCK.to_owned(), lock.to_text());
    let files = serde_json::to_string(&files).unwrap();
    let with = |faces: &str| {
        let got = rw_wasm::api::apply_and_eval(&files, "[]", faces).unwrap();
        got.evaluated
    };
    assert_eq!(status(&with(""), "on_face"), MountStatus::Pending);
    assert_eq!(with(&serde_json::to_string(&rows).unwrap()), built);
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
        rw_wasm::api::apply_and_eval(&files, &serde_json::to_string(&ops).unwrap(), "").unwrap();
    let ctx = CallCtx {
        origin: Origin::Ui,
        thread: None,
        turn: None,
        tool_call: None,
        label: None,
    };
    s.execute(
        &Command::ModelPatch(ModelPatchIn {
            ops,
            dry_run: false,
            solids: false,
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
