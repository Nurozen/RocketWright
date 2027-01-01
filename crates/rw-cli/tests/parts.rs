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
        .env("RW_USER_DATA_DIR", user_data(project))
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

fn printed(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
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
    let reads: [(&str, Value, &[&str]); 6] = [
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
        (
            "part_help",
            json!({ "topics": ["sketch", "extrude"] }),
            &["part", "help", "sketch", "extrude"],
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

/// A STEP file comes in by either door, with a path relative to where the
/// command runs, and is told of alike.
#[test]
fn a_step_file_comes_in_as_a_body() {
    let p = project_with_tube();
    let from = p.0.join("Battery Pack.STEP");
    std::fs::write(&from, "the stand-in reads anything").unwrap();
    let from = from.to_str().unwrap();
    let args = ["part", "import-body", from, "--json"];
    let dry = told(&rw_ok(&p.0, &[&args as &[&str], &["--dry-run"]].concat()));
    assert_eq!(dry["body_count"], 1, "{dry}");
    assert!(!p.0.join("lib/bodies").exists());

    let mut s = sidecar(&p.0, &worker());
    let by_mcp = s
        .rpc
        .ok("part_import_body", json!({ "path": from, "dry_run": true }));
    assert!(s.stop().success());
    assert_eq!(dry, by_mcp);
    assert_eq!(
        validate("tools/part_import_body.output", &by_mcp),
        [] as [String; 0]
    );

    let done = told(&rw_ok(&p.0, &args));
    assert_eq!(done["path"], "lib/bodies/battery_pack.step");
    assert!(p.0.join("lib/bodies/battery_pack.step").is_file());
    let list = said(&rw_ok(&p.0, &["part", "list"]));
    assert!(list.contains("battery_pack"), "{list}");
    // Another file does not take its place unasked.
    std::fs::write(from, "a longer file than the one before it").unwrap();
    let o = part_with(&worker(), &p.0, &args, 1);
    assert!(stderr(&o).contains("replace"), "{}", stderr(&o));
    let o = said(&rw_ok(&p.0, &["part", "import-body", from, "--replace"]));
    assert!(
        o.contains("battery_pack (lib/bodies/battery_pack.step): 1 body"),
        "{o}"
    );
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

/// An edit answers with a small picture of what it did, which can be asked for
/// again, larger, with part_render. What wrote nothing has none.
#[test]
fn an_edit_shows_what_it_did() {
    let p = project_with_tube();
    let mut s = sidecar(&p.0, &worker());
    let taller = |height: &str| json!([{ "op": "set_param", "name": "height", "value": height }]);
    let r = (s.rpc).tool(
        "part_edit",
        json!({ "part": "tube", "ops": taller("30 mm") }),
    );
    let out = &r["structuredContent"];
    assert_eq!(validate("tools/part_edit.output", out), [] as [String; 0]);
    let visual = &out["visual"];
    let path = visual["path"].as_str().unwrap_or_else(|| panic!("{out}"));
    assert!(path.starts_with("renders/steps/tube."), "{path}");
    let png = std::fs::read(p.0.join(path)).unwrap();
    let size = (640, visual["height"].as_u64().unwrap() as u32);
    assert_eq!(rw_cli::render3d::png_size(&png), Some(size));
    assert!((112..=224).contains(&size.1), "{size:?}");
    // The stand-in does not say what made a face.
    assert_eq!(visual["marked"], false);
    use base64::Engine as _;
    let sent = r["content"][1]["data"].as_str().unwrap();
    let sent = base64::engine::general_purpose::STANDARD.decode(sent);
    assert_eq!(sent.unwrap(), png);
    let larger = (s.rpc).ok(
        "part_render",
        json!({ "part": "tube", "section": visual["section"], "camera": visual["camera"] }),
    );
    assert_eq!(larger["camera"], visual["camera"]);
    let nothing = [
        json!({ "part": "tube", "ops": taller("31 mm"), "dry_run": true }),
        json!({ "part": "tube", "ops": taller("31 mm"), "expect": { "bodies": 7 } }),
    ];
    for args in nothing {
        let r = s.rpc.tool("part_edit", args);
        assert_eq!(r["structuredContent"].get("visual"), None, "{r}");
        assert_eq!(r["content"].as_array().unwrap().len(), 1);
    }
    // The page has the part before it.
    let mine = json!({ "name": "part_edit",
        "arguments": { "part": "tube", "ops": taller("32 mm") }, "_meta": { "rw/origin": "ui" } });
    let r = s.rpc.result("tools/call", mine);
    assert_eq!(r["structuredContent"]["applied"], true, "{r}");
    assert_eq!(r["structuredContent"].get("visual"), None);
    assert!(s.stop().success());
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

/// Changes the document as an editor would.
fn by_hand(p: &TempProject, from: &str, to: &str) {
    let path = p.0.join("parts/tube.part.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{text}");
    std::fs::write(&path, text.replace(from, to)).unwrap();
}

fn said(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

/// A part that a read had built is current from then on, in every command.
#[test]
fn a_read_keeps_what_it_had_built() {
    let p = project_with_tube();
    let state = || {
        let list = stdout_json(&rw_ok(&p.0, &["part", "list", "--json"]));
        let get = stdout_json(&rw_ok(&p.0, &["part", "get", "tube", "--json"]));
        assert_eq!(list["parts"][0]["state"], get["state"]);
        let state = get["state"].as_str().unwrap().to_owned();
        (state, get["revision"].clone())
    };
    let commands: [&[&str]; 4] = [
        &["part", "measure", "tube", "--json"],
        &["part", "names", "tube", "--json"],
        &["export", "stl", "exports/t.stl", "--part", "tube", "--json"],
        &["part", "build", "--json"],
    ];
    for (n, args) in commands.into_iter().enumerate() {
        // 30 mm, 31 mm: the bore is 20 mm too.
        let was = [20, 30, 31, 32][n];
        let height = |h: usize| format!("[params.height]\nvalue = \"{h} mm\"");
        by_hand(&p, &height(was), &height(30 + n));
        assert_eq!(state().0, "pending", "{args:?}");
        let o = rw_ok(&p.0, args);
        let (now, revision) = state();
        assert_eq!(now, "current", "{args:?}: {}", stderr(&o));
        // The revision a read answers with can be edited from.
        let read_at = &stdout_json(&o)["revision"];
        assert!(read_at.is_null() || *read_at == revision, "{args:?}");
    }
    // Trying an export writes nothing, so it keeps nothing.
    by_hand(&p, "33 mm", "34 mm");
    let before = sources(&p);
    rw_ok(&p.0, &["export", "stl", "--part", "tube", "--dry-run"]);
    assert_eq!(sources(&p), before);
    assert!(said(&rw_ok(&p.0, &["part", "list"])).contains("rw part build"));
    // Nor is there anything to keep without a worker, and `build` says so.
    by_hand(&p, "34 mm", "35 mm");
    let o = part_with(NO_WORKER, &p.0, &["part", "build"], 1);
    assert!(said(&o).contains("rw cad doctor"), "{}", said(&o));
}

/// The text says what the JSON says, and the JSON's units are those its field
/// names have.
#[test]
fn numbers_of_a_part_are_in_mm_everywhere() {
    let p = project_with_tube();
    let measure = |more: &[&str]| rw_ok(&p.0, &[&["part", "measure", "tube"], more].concat());
    let json = stdout_json(&measure(&["--json"]));
    let volume = json["numbers"]["volume_mm3"].as_f64().unwrap();
    let text = said(&measure(&[]));
    let shown = text.split(", ").nth(1).unwrap().trim_end_matches(" mm^3");
    let off = shown.parse::<f64>().unwrap() - volume;
    assert!(off.abs() < 0.0051, "{text}: {volume}");
    let commands: [&[&str]; 4] = [
        &["part", "measure", "tube"],
        &["part", "get", "tube"],
        &["part", "list"],
        &["export", "stl", "exports/t.stl", "--part", "tube"],
    ];
    for args in commands {
        let v = stdout_json(&rw_ok(&p.0, &[args, &["--json"]].concat()));
        assert_eq!(v["units"]["volume"], "mm^3", "{args:?}");
        assert_eq!(v["units"]["length"], "mm", "{args:?}");
    }
    // An edit has the check of the rocket beside them, which is SI.
    let ops = r#"[{"op":"describe_part","description":"x"}]"#;
    let v = stdout_json(&rw_ok(&p.0, &["part", "edit", "tube", ops, "--json"]));
    assert!(v["units"]["delta"].as_str().unwrap().contains("SI"), "{v}");
    // The short form names the sizes.
    let o = said(&rw_ok(&p.0, &["part", "get", "tube", "--outline"]));
    assert!(o.contains("Bore = 20 mm"), "{o}");
    assert!(o.contains("distance = params.height (20)"), "{o}");
}

/// A cosmetic thread is in no file, so both commands that give the part away
/// say what is still to be cut.
#[test]
fn a_thread_that_is_not_in_the_shape_is_told() {
    let p = project_with_tube();
    let ops = r#"[{"op":"add_feature","name":"Screwed","feature":{"kind":"thread",
        "face":{"face":"wall · side"},"size":"M20","style":"cosmetic"}}]"#;
    let made = stdout_json(&rw_ok(&p.0, &["part", "edit", "tube", ops, "--json"]));
    let made = (made["features"].as_array().unwrap().iter())
        .find(|f| f["name"] == "Screwed")
        .unwrap();
    assert_eq!(made["thread"]["size"], "M20", "{made}");
    assert_eq!(made["thread"]["modelled"], false, "{made}");
    let words = "M20 thread on a rod, pitch 1 mm, 10 mm long; not in the shape, to be cut";
    let o = said(&rw_ok(&p.0, &["part", "get", "tube", "--outline"]));
    assert!(o.contains(words), "{o}");
    let args = ["export", "stl", "exports/t.stl", "--part", "tube"];
    let o = said(&rw_ok(&p.0, &args));
    assert!(o.contains(&format!("Screwed: {words}")), "{o}");
}

/// A project another CAD version built: `part build` compares, says what is not
/// the same, and leaves every file as it was.
#[test]
fn parts_of_another_cad_version_are_compared_by_a_build() {
    let p = project_with_tube();
    // The stand-in is both kernels here; what it makes up is compared with nothing.
    let plays = r#"[{"op":"describe_part","description":"double: kernel"}]"#;
    rw_ok(&p.0, &["part", "edit", "tube", plays]);
    let path = p.0.join("parts/parts.lock.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let pin = text.lines().find(|l| l.starts_with("pin = ")).unwrap();
    std::fs::write(&path, text.replace(pin, "pin = \"v0.1.0@old\"")).unwrap();
    // Nor is the build of this one at hand.
    std::fs::remove_dir_all(p.0.join(".rw/parts")).unwrap();
    let before = sources(&p);
    let o = said(&rw_ok(&p.0, &["part", "list"]));
    assert!(
        o.contains("tube: built with v0.1.0@old, now ") && o.contains("not compared"),
        "{o}"
    );
    let o = said(&rw_ok(&p.0, &["part", "build"]));
    assert!(o.contains("makes the same of it"), "{o}");
    let o = said(&rw_ok(&p.0, &["part", "list"]));
    assert!(o.contains("makes the same of it"), "{o}");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        text.replace("names = { count = ", "names = { count = 9"),
    )
    .unwrap();
    let before_too = sources(&p);
    let o = said(&rw_ok(&p.0, &["part", "build"]));
    assert!(
        o.contains("something else of it") && o.contains("\n  "),
        "{o}"
    );
    assert!(
        o.contains("names of faces, edges and corners, were 9"),
        "{o}"
    );
    let o = said(&rw_ok(&p.0, &["part", "list"]));
    assert!(o.contains("something else of it"), "{o}");
    assert_eq!(sources(&p), before_too);
    assert_ne!(before, before_too);
}

/// `rw export --help` is true of a custom part too.
#[test]
fn the_help_of_export_has_the_defaults_of_a_part() {
    let p = project_with_tube();
    let help = said(&rw_ok(&p.0, &["export", "--help"]));
    let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
    let args = ["export", "stl", "--part", "tube", "--dry-run", "--json"];
    let used = stdout_json(&rw_ok(&p.0, &args))["options"].clone();
    assert_eq!(used["placement"], "design");
    assert!(
        help.contains("is where it was drawn (`design`) unless `print` is given"),
        "{help}"
    );
    let tolerance = format!("{}mm for a custom part", used["tolerance_mm"]);
    assert!(help.contains(&tolerance), "{help}");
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

/// Through Lecturn's approval: most of a part asks as the whole of it does,
/// and what a person agreed to is not done to a part somebody else changed
/// while the delete was built.
#[test]
fn deleting_most_of_a_part_holds_for_what_was_asked() {
    let p = project_with_tube();
    let mut s = sidecar(&p.0, &worker());
    let edit = |ops: Value| json!({ "part": "tube", "ops": ops, "allow_errors": true });
    let params = |args: &Value, meta: Value| json!({ "name": "part_edit", "arguments": args, "_meta": meta });
    let ask = json!({ "lecturn/approval": { "approved": false } });
    let yes = json!({ "lecturn/approval": { "approved": true, "requestId": "r1" } });
    let code = |r: &Value| r["_meta"]["rw/error"]["code"].clone();
    let ledge = json!([
        { "op": "add_feature", "name": "Ledge", "feature": {
            "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "2 mm"
        }},
        { "op": "describe_part", "description": "double: slow 3000" }
    ]);
    s.rpc.ok("part_edit", edit(ledge));

    let most = edit(json!([
        { "op": "delete_feature", "feature": "Wall" },
        { "op": "delete_feature", "feature": "Ledge" }
    ]));
    let r = s.rpc.result("tools/call", params(&most, ask.clone()));
    assert_eq!(code(&r), "approval_required", "{r}");
    let reason = &r["_meta"]["lecturn/approval-required"]["reason"];
    assert_eq!(reason, "Deletes 2 of 3 features of Tube");
    // Approved, and on its way. The person takes one of the two away in the
    // window, whose builds do not wait for an agent's.
    let approved = params(&most, yes.clone());
    s.rpc.send(
        &json!({ "jsonrpc": "2.0", "id": "slow", "method": "tools/call", "params": approved }),
    );
    std::thread::sleep(Duration::from_millis(500));
    let person = edit(json!([
        { "op": "describe_part", "description": "" },
        { "op": "delete_feature", "feature": "Ledge" }
    ]));
    let person = params(&person, json!({ "rw/origin": "ui" }));
    s.rpc.send(
        &json!({ "jsonrpc": "2.0", "id": "person", "method": "tools/call", "params": person }),
    );
    let mut answers = std::collections::BTreeMap::new();
    while answers.len() < 2 {
        let r = (s.rpc.recv(Instant::now() + Duration::from_secs(60))).unwrap();
        if let Some(id) = r["id"].as_str() {
            answers.insert(id.to_owned(), r["result"].clone());
        }
    }
    let done = &answers["person"];
    assert_eq!(done["structuredContent"]["applied"], true, "{done}");
    assert_eq!(code(&answers["slow"]), "conflict", "{}", answers["slow"]);
    let doc = std::fs::read_to_string(p.0.join("parts/tube.part.toml")).unwrap();
    assert!(
        doc.contains("\"Wall\"") && !doc.contains("\"Ledge\""),
        "{doc}"
    );
    assert!(s.stop().success());
}

/// A question is kept by the process that asked it. Where it is not known any
/// more, a person's yes says nothing about the project as it is, while a call
/// nobody was asked about is held to what it finds.
#[test]
fn an_approval_of_an_unknown_question_is_a_conflict() {
    let p = project_with_tube();
    let delete = json!({ "part": "tube", "ops": [{ "op": "delete_part" }] });
    let code = |r: &Value| r["_meta"]["rw/error"]["code"].clone();
    let call = |s: &mut Sidecar, approval: Value| {
        let meta = json!({ "lecturn/approval": approval });
        let params = json!({ "name": "part_edit", "arguments": delete, "_meta": meta });
        s.rpc.result("tools/call", params)
    };
    let mut s = sidecar(&p.0, &worker());
    let r = call(&mut s, json!({ "approved": false }));
    assert_eq!(code(&r), "approval_required", "{r}");
    assert!(s.stop().success());
    let mut s = sidecar(&p.0, &worker());
    let r = call(&mut s, json!({ "approved": true, "requestId": "r1" }));
    assert_eq!(code(&r), "conflict", "{r}");
    assert!(p.0.join("parts/tube.part.toml").is_file());
    // Full access: nobody was asked, so there is no request.
    let r = call(&mut s, json!({ "approved": true }));
    assert_eq!(r["structuredContent"]["applied"], true, "{r}");
    assert!(s.stop().success());
}

/// Plain MCP has no prompt: each kind of call has to say that a person agreed.
#[test]
fn without_an_approval_a_delete_needs_the_flag() {
    let p = project_with_tube();
    let mut s = sidecar(&p.0, &worker());
    let both = json!([
        { "op": "delete_feature", "feature": "Wall" },
        { "op": "delete_feature", "feature": "Outline" }
    ]);
    let before = sources(&p);
    for (name, args) in [
        ("part_edit", json!({ "part": "tube", "ops": both })),
        (
            "part_edit",
            json!({ "part": "tube", "ops": [{ "op": "delete_part" }] }),
        ),
        ("history_restore", json!({ "version": "step:1" })),
    ] {
        let r = (s.rpc).result("tools/call", json!({ "name": name, "arguments": args }));
        let e = &r["_meta"]["rw/error"];
        assert_eq!(e["code"], "approval_required", "{r}");
        assert!(
            e["hint"].as_str().unwrap().contains("confirm_delete"),
            "{e}"
        );
        assert_eq!(r["_meta"].get("lecturn/approval-required"), None);
    }
    assert_eq!(sources(&p), before);
    let flagged = json!({ "version": "step:1", "confirm_delete": true });
    s.rpc.ok("history_restore", flagged);
    assert!(!p.0.join("parts/tube.part.toml").exists());
    assert!(s.stop().success());
}

/// Pictures of parts are drawn by the program itself: with no app to be found
/// and no window. Each is a file of its own, and the same one again is the
/// same file.
#[test]
fn pictures_of_two_parts_are_two_files() {
    let p = project_with_tube();
    let ops = r#"[{"op":"create_part","name":"Lid"},
        {"op":"add_feature","name":"Outline","feature":{"kind":"sketch","on":{"plane":"xy"},
          "entities":[{"id":"m","type":"point","at":[0,0]},{"id":"r","type":"circle","center":"m","radius":15}],
          "constraints":[{"type":"coincident","of":["m","origin"]}],
          "dimensions":[{"name":"Outer","type":"diameter","of":["r"],"value":"30 mm"}]}},
        {"op":"add_feature","name":"Lid","feature":{"kind":"extrude","profiles":{"sketch":"Outline"},"distance":"4 mm"}}]"#;
    rw_ok(&p.0, &["part", "edit", "lid", ops, "--json"]);
    let before = sources(&p);
    let mut s = Sidecar::started_env(
        &p.0,
        &[("RW_CAD_WORKER", &worker()), ("RW_RENDER", "/no/renderer")],
    );
    let mut draw = |args: Value| {
        let r = s.rpc.tool("part_render", args.clone());
        let out = r["structuredContent"].clone();
        assert_eq!(
            validate("tools/part_render.output", &out),
            [] as [String; 0],
            "{r}"
        );
        let png = std::fs::read(p.0.join(out["path"].as_str().unwrap())).unwrap();
        // The agent has the same picture in the reply.
        let image = &r["content"][1];
        assert_eq!(image["mimeType"], "image/png", "{args}");
        use base64::Engine as _;
        let sent = base64::engine::general_purpose::STANDARD
            .decode(image["data"].as_str().unwrap())
            .unwrap();
        assert_eq!(sent, png);
        assert_eq!(rw_cli::render3d::png_size(&png), Some((240, 160)));
        (out, png)
    };
    let small = |part: &str| json!({ "part": part, "width": 240 });
    let (tube, tube_png) = draw(small("tube"));
    let (lid, lid_png) = draw(small("lid"));
    assert_ne!(tube["path"], lid["path"]);
    assert_eq!(
        std::fs::read(p.0.join(lid["path"].as_str().unwrap())).unwrap(),
        lid_png
    );
    assert_eq!(
        std::fs::read(p.0.join(tube["path"].as_str().unwrap())).unwrap(),
        tube_png
    );
    // Again, and from what came back.
    let (again, png) = draw(small("tube"));
    assert_eq!((&again, &png), (&tube, &tube_png));
    let mut same = small("tube");
    same["camera"] = tube["camera"].clone();
    assert_eq!(draw(same).0["path"], tube["path"]);
    // The part cut open is another picture.
    let mut cut = small("tube");
    cut["section"] = json!({ "normal": [0, -1, 0] });
    assert!(draw(cut).1 != tube_png);
    assert!(s.stop().success());
    let args = ["part", "render", "tube", "--imgsize", "240x160", "--json"];
    assert_eq!(stdout_json(&rw_ok(&p.0, &args))["path"], tube["path"]);
    // A picture is not a change of the project.
    let changed = |f: &(String, Vec<u8>)| !f.0.contains("renders/") && !before.contains(f);
    let changed: Vec<_> = sources(&p)
        .into_iter()
        .filter(changed)
        .map(|f| f.0)
        .collect();
    assert_eq!(changed, [] as [String; 0]);
}

/// With no worker and no mesh at hand a marked box stands in, and is said to.
#[test]
fn a_box_stands_in_for_a_part_that_cannot_be_built() {
    let p = project_with_tube();
    let draw = |w: &str| {
        let args = ["part", "render", "tube", "--imgsize", "240x160", "--json"];
        stdout_json(&part_with(w, &p.0, &args, 0))
    };
    let real = draw(&worker());
    assert!(real.get("notes").is_none(), "{real}");
    // The meshes of the last build do without a worker.
    assert_eq!(draw(NO_WORKER)["path"], real["path"]);
    std::fs::remove_dir_all(p.0.join(".rw/cache/parts")).unwrap();
    let stands_in = draw(NO_WORKER);
    let note = stands_in["notes"][0].as_str().unwrap();
    assert!(note.contains("a marked box is drawn for `tube`"), "{note}");
    assert_ne!(stands_in["path"], real["path"]);
    // And with one they are made again.
    assert_eq!(draw(&worker())["path"], real["path"]);
}

/// A part put into the rocket is in its mass, its checks and its pictures, and
/// the pictures need no app.
#[test]
fn a_placed_part_is_in_the_pictures_of_the_rocket() {
    let p = project_with_tube();
    let bare = [("RW_CAD_WORKER", &*worker()), ("RW_RENDER", "/no/renderer")];
    let mut s = Sidecar::started_env(&p.0, &bare);
    // Both name the tool they are of in what does not fit.
    let mut call = |tool: &str, args: Value| {
        let r = s.rpc.tool(tool, args);
        let out = r["structuredContent"].clone();
        let schema = format!("tools/{tool}.output");
        assert_eq!(validate(&schema, &out), [] as [String; 0], "{r}");
        (out, r["content"].clone())
    };
    let place = json!({
        "part": "tube", "mass": "9 g", "params": { "height": "35 mm" },
        "attach": { "to": "body.mid", "at": "mid" }
    });
    let (put, _) = call("part_place", place);
    assert_eq!(
        (&put["id"], &put["added"]),
        (&json!("tube"), &json!(true)),
        "{put}"
    );
    assert_eq!(put["sits"]["parent"], "body");
    assert_eq!(put["sits"]["built"], true, "{put}");
    assert!(put["step"].is_string());

    let mut draw = |mut args: Value| {
        args["width"] = json!(240);
        let (out, content) = call("render", args);
        assert_eq!(out["backend"], "cpu", "{out}");
        assert_eq!(content[1]["mimeType"], "image/png");
        let png = std::fs::read(p.0.join(out["path"].as_str().unwrap())).unwrap();
        assert_eq!(rw_cli::render3d::png_size(&png), Some((240, 160)));
        (out, png)
    };
    let (whole, png) = draw(json!({ "view": "side" }));
    let named = |o: &Value| -> Vec<String> {
        let c = o["legend"]["components"].as_array().unwrap().iter();
        c.map(|c| c["id"].as_str().unwrap().to_owned()).collect()
    };
    assert!(named(&whole).contains(&"tube".into()), "{whole}");
    let (alone, alone_png) =
        draw(json!({ "view": "side", "isolate": ["body", "tube"], "clear": ["body"] }));
    assert_eq!(named(&alone), ["body", "tube"]);
    let (_, hidden_png) = draw(
        json!({ "view": "side", "isolate": ["body", "tube"], "clear": ["body"], "hide": ["tube"] }),
    );
    assert!(alone_png != hidden_png, "the part shows through its tube");
    let (_, cut_png) = draw(json!({ "view": "side", "section": { "normal": [0, -1, 0] } }));
    assert!(cut_png != png);
    // The camera that came back takes the same picture.
    let (again, _) = draw(json!({ "view": "side", "camera": whole["taken_from"] }));
    assert_eq!(again["path"], whole["path"]);
    assert!(s.stop().success());

    // From the command line, which moves the part a little first.
    let part = [
        "part", "place", "tube", "--to", "body.mid", "--at", "mid", "--offset", "5 mm", "--json",
    ];
    let moved = stdout_json(&rw_ok(&p.0, &part));
    assert_eq!(moved["added"], false);
    let at = |o: &Value| o["sits"]["x_fore_mm"].as_f64().unwrap();
    assert!((at(&moved) - at(&put) - 5.0).abs() < 1e-6, "{moved}");
    let look = [
        "render",
        "--view",
        "iso",
        "--hide",
        "nose",
        "--section",
        "0,-1,0",
        "--imgsize",
        "240x160",
        "--json",
    ];
    let seen = stdout_json(&rw_ok(&p.0, &look));
    assert!(
        !named(&seen).contains(&"nose".into()) && seen["backend"] == "cpu",
        "{seen}"
    );
}

/// The window follows the project by what the sidecar tells it. A picture tells
/// it nothing, so the person's view stays as it is.
#[test]
fn a_picture_says_nothing_to_the_window() {
    let p = project_with_tube();
    let bare = [("RW_CAD_WORKER", &*worker()), ("RW_RENDER", "/no/renderer")];
    let mut s = Sidecar::started_env(&p.0, &bare);
    for what in ["model", "check", "files", "history"] {
        let uri = format!("rw://project/{what}");
        s.rpc.result("resources/subscribe", json!({ "uri": uri }));
    }
    let said = |s: &mut Sidecar, tool: &str, args: Value| {
        let r = s.rpc.tool(tool, args);
        assert!(r["structuredContent"].is_object(), "{r}");
        let wait = Duration::from_millis(300);
        s.rpc.notifications("notifications/resources/updated", wait)
    };
    let place = json!({ "part": "tube", "mass": "9 g", "attach": { "to": "body.mid" } });
    assert!(
        !said(&mut s, "part_place", place).is_empty(),
        "an edit does"
    );
    for (tool, args) in [
        ("part_render", json!({ "part": "tube", "width": 60 })),
        ("render", json!({ "view": "iso", "width": 60 })),
        (
            "render",
            json!({ "view": "section", "hide": ["nose"], "width": 60 }),
        ),
    ] {
        assert_eq!(said(&mut s, tool, args), [] as [Value; 0], "{tool}");
    }
    assert!(s.stop().success());
}

/// A person and an agent on one part: the app hears of an agent's edit as it
/// begins and ends, tells of a person's draft, and puts the project back as it
/// was before the agent's turn; none of it is an agent's to call.
#[test]
fn the_app_follows_an_agents_turn_and_can_go_back_before_it() {
    let p = project_with_tube();
    let mut s = sidecar(&p.0, &worker());
    let agent = json!({"lecturn/context": {"projectId": "p1", "threadId": "t-7", "workspaceRoot": "/w", "turnId": "u1"},
        "lecturn/approval": {"approved": true}});
    let height = |s: &mut Sidecar, mm: u32| {
        let args = json!({"part": "tube",
            "ops": [{"op": "set_param", "name": "height", "value": format!("{mm} mm")}]});
        let call = json!({"name": "part_edit", "arguments": args, "_meta": agent});
        s.rpc.result("tools/call", call)["structuredContent"].clone()
    };
    let writing = |s: &mut Sidecar| {
        let r = s
            .rpc
            .result("resources/read", json!({"uri": "rw://project/writing"}));
        serde_json::from_str::<Value>(r["contents"][0]["text"].as_str().unwrap()).unwrap()
    };
    s.rpc.result(
        "resources/subscribe",
        json!({"uri": "rw://project/writing"}),
    );
    assert_eq!(writing(&mut s), json!([]));
    assert_eq!(
        s.rpc.ok("snapshot_list", json!({})),
        json!({"snapshots": []})
    );

    let listed = s.rpc.result("tools/list", json!({})).to_string();
    for name in [
        "component_faces",
        "component_outlines",
        "part_draft",
        "part_sketch",
        "snapshot_list",
        "snapshot_restore",
    ] {
        assert!(!listed.contains(name), "{name} is listed");
        let call = json!({"name": name, "arguments": {}, "_meta": agent});
        let e = s.rpc.call("tools/call", call);
        assert_eq!(e["error"]["message"], format!("unknown tool `{name}`"));
    }

    // Nobody has the part open; the edit is announced as it begins and ends.
    let out = height(&mut s, 30);
    assert_eq!(out["draft_open"], false, "{out}");
    let told = s
        .rpc
        .notifications("notifications/resources/updated", Duration::from_secs(1));
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(writing(&mut s), json!([]));

    assert_eq!(
        s.rpc.ok("part_draft", json!({"parts": ["tube"]})),
        json!({"parts": ["tube"]})
    );
    let out = height(&mut s, 40);
    assert_eq!(out["draft_open"], true, "{out}");
    assert!(out["summary"].as_str().unwrap().contains("not saved"));

    // The drafts go with the window that told of them.
    let line = std::os::unix::net::UnixStream::connect(p.socket()).unwrap();
    let copy = || line.try_clone().unwrap();
    let mut window = Rpc::new(Box::new(copy()), Box::new(copy()));
    window.initialize("2025-11-25");
    window.ok("part_draft", json!({"parts": ["tube"]}));
    line.shutdown(std::net::Shutdown::Both).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    let mut mm = 41;
    while height(&mut s, mm)["draft_open"] == true {
        assert!(Instant::now() < until, "the draft is still open");
        mm += 1;
    }
    height(&mut s, 40);

    // One copy for the turn, from before its first write.
    let copies = s.rpc.ok("snapshot_list", json!({}));
    let copies = copies["snapshots"].as_array().unwrap();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(copies[0]["thread"], "t-7");
    let id = copies[0]["id"].as_str().unwrap();
    let said = rw_ok(&p.0, &["snapshot", "list"]);
    assert!(String::from_utf8_lossy(&said.stdout).starts_with(id));
    let doc = |p: &TempProject| std::fs::read_to_string(p.0.join("parts/tube.part.toml")).unwrap();
    assert!(doc(&p).contains("40 mm"));
    let back = s.rpc.ok("snapshot_restore", json!({"id": id}));
    assert!(back["step"].is_string(), "{back}");
    assert!(doc(&p).contains("20 mm") && !doc(&p).contains("40 mm"));
    s.stop();

    // With no sidecar the command line does it, and the copy stays.
    rw_ok(&p.0, &["snapshot", "restore", id, "--dry-run"]);
    let none = &["snapshot", "restore", "nope", "--json"];
    let none = json_error(&part_with(&worker(), &p.0, none, 1));
    assert_eq!(none["code"], "not_found", "{none}");
}

/// A rocket without a diameter is an error the part has nothing to do with: the
/// edit is fine, and what makes the exit code 1 is said.
#[test]
fn an_edit_beside_older_errors_says_why_it_exits_1() {
    let p = TempProject::fixture("fixtures/simple");
    std::fs::write(p.0.join("rocket.rw.toml"), "name = \"Empty\"\n").unwrap();
    let ops = tube().to_string();
    let dry = part_with(
        &worker(),
        &p.0,
        &["part", "edit", "tube", &ops, "--dry-run"],
        1,
    );
    let text = printed(&dry);
    assert!(
        text.contains("exit 1: the model has errors, all of them from before"),
        "{text}"
    );
    let o = part_with(&worker(), &p.0, &["part", "edit", "tube", &ops], 1);
    let text = printed(&o);
    assert!(
        text.contains("RW-E100") && text.contains("as it did before this edit"),
        "{text}"
    );
    // A length has its unit, as everywhere, and a hint is in the form of an op.
    let bare = r#"[{"op":"set_param","name":"height","value":20}]"#;
    let o = part_with(&worker(), &p.0, &["part", "edit", "tube", bare], 1);
    let text = printed(&o);
    assert!(text.contains("unit") && text.contains("54 mm"), "{text}");
    let form =
        r#"[{"op":"add_feature","feature":{"kind":"fillet","edges":["x"],"radius":"1 mm"}}]"#;
    let o = part_with(&worker(), &p.0, &["part", "edit", "tube", form], 1);
    let text = printed(&o);
    assert!(
        text.contains(r#"{ "edge": "...", "label": "..." }"#),
        "{text}"
    );
}

/// The app's preview of a part: the sidecar has it built without holding up
/// the project, and nothing is written.
#[test]
fn a_part_is_previewed_for_the_app() {
    let p = project_with_tube();
    let before = files(&p.0);
    let mut s = sidecar(&p.0, &worker());
    let ask = json!({ "format": "stl", "part": "tube", "placement": "print" });
    let shown = s.rpc.ok("export_preview", ask.clone());
    let mut dry = ask;
    dry["dry_run"] = json!(true);
    let dry = s.rpc.ok("export_file", dry);
    let solid = &shown["solids"][0];
    for key in ["name", "min_mm", "max_mm"] {
        assert_eq!(solid[key], dry["solids"][0][key], "{key}");
    }
    assert_eq!(solid["min_mm"][2], 0.0);
    assert_eq!(dry["options"]["placement"], "print");
    assert!(s.stop().success());
    assert_eq!(files(&p.0), before);
}
