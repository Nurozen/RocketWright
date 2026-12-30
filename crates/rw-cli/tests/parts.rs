//! `cargo test -p rw-cli --test parts`. Custom parts through the whole
//! program: `rw part …` and the MCP tools give the same answers, a refused
//! edit is an answer, and a part's STEP needs no `step` feature. The CAD
//! worker is the stand-in (`rw-cad-worker-stand-in`), so the shapes are made
//! up and small.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod common;

use std::path::Path;
use std::process::Output;
use std::time::{Duration, Instant};

use common::*;
use serde_json::{Value, json};

fn worker() -> String {
    let bin = assert_cmd::cargo::cargo_bin("rw-cad-worker-stand-in");
    bin.display().to_string()
}

const NO_WORKER: &str = "/no/such/rw-cad-worker";

fn part_with(worker: &str, project: &Path, args: &[&str], code: i32) -> Output {
    let o = assert_cmd::Command::cargo_bin("rocketwright")
        .unwrap()
        .env("RW_CLOCK", "2026-10-16T12:00:00Z")
        .env("RW_CAD_WORKER", worker)
        .env_remove("RW_TEST_HOOKS")
        .arg("--project")
        .arg(project)
        .current_dir(project)
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stdout);
    assert_eq!(
        o.status.code(),
        Some(code),
        "rw {args:?}: {said} {}",
        stderr(&o)
    );
    o
}

fn rw_ok(project: &Path, args: &[&str]) -> Output {
    part_with(&worker(), project, args, 0)
}

fn sidecar(project: &Path, worker: &str) -> Sidecar {
    Sidecar::started_env(project, &[("RW_CAD_WORKER", worker)])
}

/// A tube with a rounded end.
fn tube() -> Value {
    json!([
        { "op": "create_part", "name": "Tube" },
        { "op": "set_param", "name": "height", "value": "20 mm" },
        { "op": "add_feature", "name": "Outline", "feature": {
            "kind": "sketch",
            "on": { "plane": "xy" },
            "entities": [
                { "id": "middle", "type": "point", "at": [0, 0] },
                { "id": "rim", "type": "circle", "center": "middle", "radius": 10 }
            ],
            "constraints": [{ "type": "coincident", "of": ["middle", "origin"] }],
            "dimensions": [{ "name": "Bore", "type": "diameter", "of": ["rim"], "value": "20 mm" }]
        }},
        { "op": "add_feature", "name": "Wall", "feature": {
            "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "= params.height"
        }}
    ])
}

fn project_with_tube() -> TempProject {
    let p = TempProject::fixture("fixtures/simple");
    let ops = tube().to_string();
    rw_ok(&p.0, &["part", "edit", "tube", &ops, "--json"]);
    p
}

/// Every file of the project outside `.rw/`, with its bytes.
fn sources(p: &TempProject) -> Vec<(String, Vec<u8>)> {
    (files(&p.0).into_iter())
        .filter(|f| !f.contains(".rw/"))
        .map(|f| (f.clone(), std::fs::read(p.0.join(&f)).unwrap()))
        .collect()
}

/// What `--json` printed, without the map of units it adds to every reply.
fn told(o: &Output) -> Value {
    let mut v: Value = serde_json::from_slice(&o.stdout).unwrap();
    v.as_object_mut().unwrap().remove("units");
    v
}

/// The command line and MCP answer alike, and each answer fits its schema.
#[test]
fn both_doors_give_the_same_answers() {
    let p = project_with_tube();
    let reads: [(&str, Value, &[&str]); 5] = [
        ("part_list", json!({}), &["part", "list"]),
        (
            "part_get",
            json!({ "part": "tube" }),
            &["part", "get", "tube"],
        ),
        (
            "part_names",
            json!({ "part": "tube", "kind": "face", "limit": 2 }),
            &["part", "names", "tube", "--kind", "face", "--limit", "2"],
        ),
        (
            "part_measure",
            json!({ "part": "tube", "density_kg_m3": 1240.0 }),
            &["part", "measure", "tube", "--density", "1240"],
        ),
        (
            "part_help",
            json!({ "topic": "fillet" }),
            &["part", "help", "fillet"],
        ),
    ];
    let mut said = Vec::new();
    for (name, _, args) in &reads {
        let v = told(&rw_ok(&p.0, &[args as &[&str], &["--json"]].concat()));
        assert_eq!(
            validate(&format!("tools/{name}.output"), &v),
            [] as [String; 0]
        );
        // Without --json it says something too.
        assert!(!rw_ok(&p.0, args).stdout.is_empty(), "{name}");
        said.push(v);
    }
    let mut s = sidecar(&p.0, &worker());
    for ((name, args, _), cli) in reads.iter().zip(&said) {
        assert_eq!(&s.rpc.ok(name, args.clone()), cli, "{name}");
    }
    // The same edit, as a dry run by both.
    let ops = json!([{ "op": "set_param", "name": "height", "value": "25 mm" }]);
    let by_mcp = s.rpc.ok(
        "part_edit",
        json!({ "part": "tube", "ops": ops, "dry_run": true }),
    );
    assert!(s.stop().success());
    let ops = ops.to_string();
    let o = rw_ok(&p.0, &["part", "edit", "tube", &ops, "--dry-run", "--json"]);
    assert_eq!(told(&o), by_mcp);
    assert_eq!(by_mcp["dry_run"], true);
}

/// A refused batch is a normal reply that wrote nothing; the command line
/// says it by its exit code.
#[test]
fn a_refused_edit_is_an_answer() {
    let p = project_with_tube();
    let before = sources(&p);
    let ops = json!([
        { "op": "set_param", "name": "height", "value": "30 mm" },
        { "op": "add_feature", "name": "Round", "feature": {
            "kind": "fillet", "edges": [{ "edge": "Wall · nowhere" }], "radius": "2 mm"
        }}
    ]);
    let mut s = sidecar(&p.0, &worker());
    let out = s.rpc.ok("part_edit", json!({ "part": "tube", "ops": ops }));
    assert_eq!(out["applied"], false);
    assert!(out["refused"]["hint"].is_string(), "{out}");
    assert_eq!(validate("tools/part_edit.output", &out), [] as [String; 0]);
    let stale = s.rpc.tool(
        "part_edit",
        json!({
            "part": "tube", "if_revision": "0000",
            "ops": [{ "op": "set_param", "name": "height", "value": "30 mm" }]
        }),
    );
    assert_eq!(stale["_meta"]["rw/error"]["code"], "conflict", "{stale}");
    assert!(stale["_meta"]["rw/error"]["hint"].is_string(), "{stale}");
    assert!(s.stop().success());
    let ops = ops.to_string();
    let o = part_with(
        &worker(),
        &p.0,
        &["part", "edit", "tube", &ops, "--json"],
        1,
    );
    assert_eq!(told(&o)["refused"], out["refused"]);
    assert_eq!(sources(&p), before);
}

/// Without a worker the numbers of the last build are still there; an edit
/// says what is missing and writes nothing.
#[test]
fn without_a_worker_parts_are_read_and_not_edited() {
    let p = project_with_tube();
    let before = sources(&p);
    let o = part_with(NO_WORKER, &p.0, &["part", "get", "tube", "--json"], 0);
    assert!(stdout_json(&o)["numbers"]["volume_mm3"].as_f64().unwrap() > 0.0);
    let ops = r#"[{"op":"set_param","name":"height","value":"30 mm"}]"#;
    let o = part_with(NO_WORKER, &p.0, &["part", "edit", "tube", ops, "--json"], 1);
    let e = json_error(&o);
    assert_eq!(e["code"], "cad_unavailable");
    assert!(e["hint"].is_string(), "{e}");
    let mut s = sidecar(&p.0, NO_WORKER);
    let r = s.rpc.tool(
        "part_edit",
        json!({ "part": "tube", "ops": [
            { "op": "set_param", "name": "height", "value": "30 mm" }
        ]}),
    );
    assert_eq!(r["_meta"]["rw/error"]["code"], "cad_unavailable");
    assert!(s.stop().success());
    assert_eq!(sources(&p), before);
}

/// The worker writes a custom part's STEP, so a program without the `step`
/// feature (this one) can too; two programs write the same bytes (R12.5).
#[test]
fn a_part_is_exported_by_any_build() {
    let p = project_with_tube();
    let version = String::from_utf8(rw(&p.0, &["--version"]).stdout).unwrap();
    let mut s = sidecar(&p.0, &worker());
    for (format, dir) in [("step", false), ("stl", true), ("3mf", false)] {
        let ask = |by: &str| match dir {
            true => format!("exports/{by}/"),
            false => format!("exports/{by}.{format}"),
        };
        let out = s.rpc.ok(
            "export_file",
            json!({ "format": format, "part": "tube", "path": ask("mcp") }),
        );
        let args = ["export", format, &ask("cli"), "--part", "tube", "--json"];
        let cli = stdout_json(&part_with(&worker(), &p.0, &args, 0));
        let bytes = |v: &Value| -> Vec<Vec<u8>> {
            let files = v["files"].as_array().unwrap();
            assert!(!files.is_empty(), "{v}");
            (files.iter())
                .map(|f| std::fs::read(p.0.join(f["path"].as_str().unwrap())).unwrap())
                .collect()
        };
        assert_eq!(bytes(&out), bytes(&cli), "{format} ({version})");
    }
    // The rocket's own parts still need the feature.
    if !version.contains("step") {
        let r = s.rpc.tool(
            "export_file",
            json!({ "format": "step", "components": ["nose"], "path": "exports/n.step" }),
        );
        assert_eq!(r["isError"], true, "{r}");
    }
    assert!(s.stop().success());
}

/// A model is read while a part takes its time.
#[test]
fn a_read_does_not_wait_for_a_long_build() {
    let p = project_with_tube();
    let mut s = sidecar(&p.0, &worker());
    let slow = json!({ "name": "part_edit", "arguments": { "part": "tube", "ops": [
        { "op": "describe_part", "description": "double: slow 10000" }
    ]}});
    s.rpc
        .send(&json!({ "jsonrpc": "2.0", "id": "slow", "method": "tools/call", "params": slow }));
    std::thread::sleep(Duration::from_millis(500));
    let asked = Instant::now();
    s.rpc.ok("model_get", json!({ "path": "/name" }));
    // Far under the build, far over what a read takes on a busy machine.
    assert!(
        asked.elapsed() < Duration::from_secs(8),
        "{:?}",
        asked.elapsed()
    );
    let done = s
        .rpc
        .recv(Instant::now() + Duration::from_secs(60))
        .unwrap();
    assert_eq!(done["id"], "slow");
    assert_eq!(
        done["result"]["structuredContent"]["applied"], true,
        "{done}"
    );
    assert!(s.stop().success());
}

/// Through Lecturn's approval (M6): the call asks, runs when it comes back
/// approved, and is a conflict when the project moved in between.
#[test]
fn deleting_a_part_asks_the_person() {
    let p = project_with_tube();
    let mut s = sidecar(&p.0, &worker());
    let mut call = |name: &str, args: Value, approval: Value| {
        let mut params = json!({ "name": name, "arguments": args });
        if !approval.is_null() {
            params["_meta"] = json!({ "lecturn/approval": approval });
        }
        s.rpc.result("tools/call", params)
    };
    let code = |r: &Value| r["_meta"]["rw/error"]["code"].clone();
    let reason = |r: &Value| r["_meta"]["lecturn/approval-required"]["reason"].clone();
    let delete = json!({ "part": "tube", "ops": [{ "op": "delete_part" }] });
    let taller = |h: &str| {
        json!({ "part": "tube", "ops": [
            { "op": "set_param", "name": "height", "value": h }
        ]})
    };
    let ask = |id: &str| json!({ "approved": false, "requestId": id });
    let yes = |id: &str| json!({ "approved": true, "requestId": id });

    let r = call("part_edit", delete.clone(), ask("r1"));
    assert_eq!(code(&r), "approval_required", "{r}");
    assert_eq!(reason(&r), "Deletes the part Tube and its file");
    // An edit that deletes nothing does not ask, and moves the project.
    let r = call("part_edit", taller("21 mm"), ask("r2"));
    assert_eq!(r["structuredContent"]["applied"], true, "{r}");
    let r = call("part_edit", delete.clone(), yes("r1"));
    assert_eq!(code(&r), "conflict", "{r}");
    assert!(p.0.join("parts/tube.part.toml").is_file());
    // An approval of one call is not one of another.
    let r = call("part_edit", delete.clone(), ask("r3"));
    assert_eq!(code(&r), "approval_required", "{r}");
    let r = call(
        "part_edit",
        json!({ "part": "tube", "ops": [
            { "op": "delete_feature", "feature": "Wall" },
            { "op": "delete_feature", "feature": "Outline" }
        ]}),
        yes("r3"),
    );
    assert_eq!(code(&r), "conflict", "{r}");
    // A restore that would lose the part asks as well.
    let back = json!({ "version": "step:1" });
    let r = call("history_restore", back.clone(), ask("r4"));
    assert_eq!(reason(&r), "Restoring step:1 deletes the part Tube", "{r}");
    // Plain MCP has no prompt: the call has to say that a person agreed.
    let r = call("history_restore", back, Value::Null);
    assert_eq!(code(&r), "approval_required", "{r}");
    assert_eq!(r["_meta"].get("lecturn/approval-required"), None);
    // Approved as it is now.
    let r = call("part_edit", delete.clone(), ask("r5"));
    assert_eq!(code(&r), "approval_required", "{r}");
    let r = call("part_edit", delete, yes("r5"));
    assert_eq!(r["structuredContent"]["applied"], true, "{r}");
    assert!(!p.0.join("parts/tube.part.toml").exists());
    assert!(s.stop().success());
}
