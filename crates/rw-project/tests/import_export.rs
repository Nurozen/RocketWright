//! `import_file` / `export_file` through the session (M2.5, M2.6), on
//! RocketWright-authored `.ork` snippets.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::collections::BTreeMap;

use rw_api::{
    CallCtx, Command, ExportFileIn, ExportFormat, ImportFileIn, ImportKind, Origin, Response,
};
use rw_model::MotorResolution;
use rw_project::container::{read_container, write_container};
use rw_project::create::import_project;
use rw_project::testutil::{TempDir, fixture_project};
use rw_project::{Session, SessionOptions};

const SIMPLE: &[u8] = include_bytes!("../../rw-ork/tests/data/simple.ork.xml");

fn no_units() -> BTreeMap<String, String> {
    BTreeMap::new()
}

fn ctx() -> CallCtx {
    CallCtx {
        origin: Origin::Cli,
        thread: None,
        tool_call: None,
        label: None,
    }
}

fn import(s: &mut Session, path: &str, dry_run: bool) -> rw_api::ImportOut {
    let cmd = Command::ImportFile(ImportFileIn {
        path: path.into(),
        kind: ImportKind::Ork,
        dry_run,
    });
    match s.execute(&cmd, &ctx()).unwrap() {
        Response::ImportFile(o) => o,
        other => panic!("{other:?}"),
    }
}

#[test]
fn import_into_a_new_directory_creates_a_clean_project() {
    let d = TempDir::new("ork-new");
    let src = d.path().join("bird.ork");
    // The zip form, as OpenRocket writes it.
    std::fs::write(&src, write_container(SIMPLE, &BTreeMap::new())).unwrap();
    let dir = d.path().join("proj");
    let dry = import_project(&dir, src.to_str().unwrap(), &no_units(), true, &ctx()).unwrap();
    assert!(dry.mutation.dry_run && !dir.exists());
    let out = import_project(&dir, src.to_str().unwrap(), &no_units(), false, &ctx()).unwrap();
    assert_eq!(out.mutation.model_hash, dry.mutation.model_hash);
    assert!(out.imported.contains(&"fins".to_string()));
    assert!(out.diagnostics.iter().any(|d| d.code == "RW-W103"));
    let s = Session::open(&dir, SessionOptions::read_only()).unwrap();
    let steps = s.steps().unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].title, "Import bird.ork");
    let errors: Vec<_> = s
        .report()
        .diagnostics
        .iter()
        .filter(|d| d.severity == rw_model::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(
        s.report().diagnostics.iter().any(|d| d.code == "RW-W103"),
        "substituted motors are reported by the check"
    );
    assert!(dir.join("configs/cfg-a.rw.toml").is_file());
    assert!(dir.join("sims/calm_day.rw.toml").is_file());
    assert!(import_project(&dir, src.to_str().unwrap(), &no_units(), false, &ctx()).is_err());
}

#[test]
fn import_into_a_project_replaces_the_model_in_one_step() {
    let d = TempDir::new("ork-into");
    fixture_project(d.path());
    let src = d.path().join("bird.ork.xml");
    std::fs::write(&src, SIMPLE).unwrap();
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let before = s.steps().unwrap().len();
    let ids_before: Vec<String> = s.model().components.iter().map(|c| c.id.clone()).collect();
    let dry = import(&mut s, "bird.ork.xml", true);
    assert!(dry.mutation.dry_run);
    assert_eq!(s.steps().unwrap().len(), before, "dry run records nothing");
    let out = import(&mut s, "bird.ork.xml", false);
    assert_eq!(out.mutation.model_hash, dry.mutation.model_hash);
    assert_eq!(s.steps().unwrap().len(), before + 1);
    assert!(s.model().components.iter().any(|c| c.id == "fins"));
    for gone in ["nose", "body", "mount", "ring"] {
        assert!(ids_before.iter().any(|i| i == gone));
        assert!(!s.model().components.iter().any(|c| c.id == gone), "{gone}");
    }
    assert!(!d.path().join("parts/fin_can.rw.toml").exists());
    assert_eq!(s.model().config.as_deref(), Some("cfg-a"));
}

#[test]
fn embedded_curves_land_in_lib_with_recorded_hashes() {
    let d = TempDir::new("ork-embed");
    let rse = br#"<engine-database><engine-list>
<engine mfg="Testco" code="C6" Type="single" dia="18." len="70." initWt="24.0" propWt="12.3" delays="0,3,5,7" auto-calc-mass="0" auto-calc-cg="0" avgThrust="5.3" peakThrust="14.1" throatDia="0." exitDia="0." Itot="10.0" burn-time="1.86" massFrac="0" Isp="0" tDiv="10" tStep="-1." tFix="1" FDiv="10" FStep="-1." FFix="1" nameDivs="1">
<data><eng-data t="0." f="0." m="12.3" cg="35."/><eng-data t="0.2" f="14.1" m="11.5" cg="35."/><eng-data t="0.5" f="5.0" m="9.0" cg="35."/><eng-data t="1.86" f="0." m="0." cg="35."/></data>
</engine></engine-list></engine-database>"#;
    let mut files = BTreeMap::new();
    files.insert("thrustcurves/abc123.rse".to_string(), rse.to_vec());
    let src = d.path().join("bird.ork");
    std::fs::write(&src, write_container(SIMPLE, &files)).unwrap();
    let dir = d.path().join("p");
    import_project(&dir, src.to_str().unwrap(), &no_units(), false, &ctx()).unwrap();
    let s = Session::open(&dir, SessionOptions::read_only()).unwrap();
    assert!(
        !s.report()
            .diagnostics
            .iter()
            .any(|d| d.code == "RW-W003" || d.code == "RW-E006"),
        "{:#?}",
        s.report().diagnostics
    );
    let (m, _) = s.evaluated(Some("cfg-a")).unwrap();
    let mm = &m.configs["cfg-a"].motors[0];
    assert_eq!(
        mm.import.as_ref().map(|i| i.resolution),
        Some(MotorResolution::Embedded)
    );
    assert!(s.library().motor(mm.motor.as_deref().unwrap()).is_some());
}

#[test]
fn exports_write_every_format() {
    let d = TempDir::new("export");
    fixture_project(d.path());
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    for (format, path) in [
        (ExportFormat::Ork, "out/rocket.ork"),
        (ExportFormat::Rasp, "out/motors.eng"),
        (ExportFormat::Glb, "out/rocket.glb"),
        (ExportFormat::Stl, "out/rocket.stl"),
    ] {
        let cmd = Command::ExportFile(ExportFileIn {
            format,
            path: Some(path.into()),
            config: None,
            run: None,
            allow_outside: false,
            ..Default::default()
        });
        let Response::ExportFile(o) = s.execute(&cmd, &ctx()).unwrap() else {
            panic!()
        };
        assert_eq!(o.path, path);
        let bytes = std::fs::read(d.path().join(path)).unwrap();
        assert_eq!(o.bytes, bytes.len() as u64);
        assert!(o.bytes > 0, "{path}");
    }
    let ork = std::fs::read(d.path().join("out/rocket.ork")).unwrap();
    let files = read_container(&ork).unwrap();
    assert!(!files.files.is_empty(), "motor curves are embedded");
    let csv = Command::ExportFile(ExportFileIn {
        format: ExportFormat::Csv,
        path: Some("out/x.csv".into()),
        config: None,
        run: None,
        allow_outside: false,
        ..Default::default()
    });
    assert!(s.execute(&csv, &ctx()).is_err(), "csv needs a run");
}

#[test]
fn an_ork_export_names_the_parts_it_left_out() {
    let d = TempDir::new("export-skipped");
    fixture_project(d.path());
    let rocket = d.path().join("rocket.rw.toml");
    let mut text = std::fs::read_to_string(&rocket).unwrap();
    text.push_str(
        "\n[c.ox_tank]\ntype = \"tank\"\nattach = { to = \"body.inner\", at = \"fore\", offset = \"100 mm\" }\nlength = \"100 mm\"\nod = \"20 mm\"\nwall = \"1 mm\"\nend_cap = \"hemispherical\"\n",
    );
    std::fs::write(&rocket, text).unwrap();
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    let export = |format, path: &str, s: &mut Session| {
        let cmd = Command::ExportFile(ExportFileIn {
            format,
            path: Some(path.into()),
            config: None,
            run: None,
            allow_outside: false,
            ..Default::default()
        });
        match s.execute(&cmd, &ctx()).unwrap() {
            Response::ExportFile(o) => o,
            other => panic!("{other:?}"),
        }
    };
    let ork = export(ExportFormat::Ork, "out/rocket.ork", &mut s);
    assert_eq!(ork.skipped, ["ox_tank"]);
    let as_json = serde_json::to_value(&ork).unwrap();
    assert_eq!(as_json["skipped"], serde_json::json!(["ox_tank"]));
    // The whole rocket as STL holds the tank as a solid (R7.5) and leaves
    // out only what has no solid; GLB drops nothing, and an empty list stays
    // off the wire.
    let stl = export(ExportFormat::Stl, "out/rocket.stl", &mut s);
    assert_eq!(stl.skipped, ["chute"]);
    assert!(stl.solids.iter().any(|x| x.name.starts_with("ox_tank")));
    let glb = export(ExportFormat::Glb, "out/rocket.glb", &mut s);
    assert!(glb.skipped.is_empty());
    assert!(serde_json::to_value(&glb).unwrap().get("skipped").is_none());
}

/// REV-core item 2: `export_file` stays inside the project unless the call
/// sets `allow_outside` (a gated MCP call).
#[test]
fn export_outside_the_project_needs_allow_outside() {
    let d = TempDir::new("export-contain");
    let root = d.path().join("p");
    std::fs::create_dir_all(&root).unwrap();
    fixture_project(&root);
    let mut s = Session::open(&root, SessionOptions::writer()).unwrap();
    let abs = d.path().join("abs.glb");
    let export = |s: &mut Session, v: serde_json::Value| {
        let i: ExportFileIn = serde_json::from_value(v).unwrap();
        s.execute(&Command::ExportFile(i), &ctx())
    };
    for path in [
        "../escape.glb".to_string(),
        "out/../../escape2.glb".to_string(),
        abs.display().to_string(),
    ] {
        let r = export(&mut s, serde_json::json!({"format": "glb", "path": path}));
        let e = r.expect_err(&path);
        assert_eq!(e.code, rw_api::ApiErrorCode::InvalidInput, "{path}: {e:?}");
        assert!(e.hint.unwrap_or_default().contains("File > Export"));
    }
    assert!(!d.path().join("escape.glb").exists());
    assert!(!d.path().join("escape2.glb").exists());
    assert!(!abs.exists());
    // Absolute paths inside the project are fine.
    let inside = root.canonicalize().unwrap().join("out/in.glb");
    export(
        &mut s,
        serde_json::json!({"format": "glb", "path": inside.display().to_string()}),
    )
    .unwrap();
    assert!(inside.is_file());
    // Explicitly allowed.
    export(
        &mut s,
        serde_json::json!({"format": "glb", "path": abs.display().to_string(), "allow_outside": true}),
    )
    .unwrap();
    assert!(abs.is_file());
}

fn export_json(
    s: &mut Session,
    v: serde_json::Value,
) -> Result<rw_api::ExportOut, rw_api::ApiError> {
    let i: ExportFileIn = serde_json::from_value(v).unwrap();
    match s.execute(&Command::ExportFile(i), &ctx())? {
        Response::ExportFile(o) => Ok(o),
        other => panic!("{other:?}"),
    }
}

/// R5.6: a build without the STEP backend gives one stable error, whatever
/// else the call asks for, and writes nothing. (A build with the backend
/// exports STEP instead.)
#[cfg(not(feature = "step"))]
#[test]
fn step_export_without_the_backend_is_the_stable_error() {
    use serde_json::json;
    let d = TempDir::new("export-step");
    fixture_project(d.path());
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    for args in [
        json!({"format": "step", "path": "out/fins.step", "components": ["fins"]}),
        json!({"format": "step", "path": "out/rocket.step"}),
        json!({"format": "step", "components": ["fins"], "merge": true, "dry_run": true}),
        json!({"format": "step", "dry_run": true}),
    ] {
        let e = export_json(&mut s, args.clone()).expect_err(&args.to_string());
        assert_eq!(e.message, "this build cannot write STEP", "{args}");
        assert_eq!(e.code, rw_api::ApiErrorCode::InvalidInput, "{args}");
    }
    assert!(!d.path().join("out").exists());
}

/// A part format or option with nothing to apply it to, or an outline of a
/// part that is not flat, answers a stable error, and none writes anything.
#[test]
fn part_exports_answer_stable_errors() {
    use rw_api::ApiErrorCode::InvalidInput;
    use serde_json::json;
    let d = TempDir::new("export-parts-contract");
    fixture_project(d.path());
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    for (args, code, text) in [
        // R5.5: DXF and SVG take flat parts only, and hold parts, not the rocket.
        (
            json!({"format": "dxf", "path": "out/nose.dxf", "components": ["nose"]}),
            InvalidInput,
            "`nose`: DXF and SVG require flat parts",
        ),
        (
            json!({"format": "svg", "path": "out/", "components": ["fins", "body"]}),
            InvalidInput,
            "`body`: DXF and SVG require flat parts",
        ),
        (
            json!({"format": "svg", "path": "out/fins.svg"}),
            InvalidInput,
            "svg export needs `components`",
        ),
        // R7.5: an option that chooses or places parts, asked of the whole
        // rocket.
        (
            json!({"format": "stl", "path": "out/rocket.stl", "merge": true}),
            InvalidInput,
            "`merge` needs `components`",
        ),
        (
            json!({"format": "3mf", "path": "out/rocket.3mf", "placement": "print"}),
            InvalidInput,
            "`placement` needs `components`",
        ),
        (
            json!({"format": "stl", "path": "out/rocket.stl", "bed": ["200 mm", "200 mm", "180 mm"]}),
            InvalidInput,
            "`bed` needs `components`",
        ),
        (
            json!({"format": "glb", "path": "out/rocket.glb", "components": ["fins"]}),
            InvalidInput,
            "`components` does not apply to glb",
        ),
        (
            json!({"format": "ork", "path": "out/rocket.ork", "bed": ["200 mm", "200 mm", "180 mm"]}),
            InvalidInput,
            "`bed` does not apply to ork",
        ),
    ] {
        let e = export_json(&mut s, args.clone()).expect_err(&args.to_string());
        assert_eq!(e.code, code, "{args}: {e:?}");
        assert!(e.message.contains(text), "{args}: {}", e.message);
        assert!(e.hint.is_some(), "{args}");
    }
    assert!(!d.path().join("out").exists(), "an error writes nothing");
}

/// R7.1: a dry run computes the export and writes nothing; its path may be
/// left out, and a real write may not leave it out.
#[test]
fn an_export_dry_run_writes_nothing_and_needs_no_path() {
    use serde_json::json;
    let d = TempDir::new("export-dry");
    fixture_project(d.path());
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();

    let dry = export_json(&mut s, json!({"format": "stl", "dry_run": true})).unwrap();
    assert_eq!(dry.path, "rocket.stl", "a bare file name");
    assert!(dry.dry_run);
    assert!(dry.bytes > 84);
    assert!(!d.path().join("rocket.stl").exists());

    let named = export_json(
        &mut s,
        json!({"format": "stl", "path": "out/rocket.stl", "dry_run": true}),
    )
    .unwrap();
    assert_eq!(named.path, "out/rocket.stl");
    assert_eq!((named.bytes, &named.sha256), (dry.bytes, &dry.sha256));
    assert!(
        !d.path().join("out").exists(),
        "a dry run creates no folder"
    );
    // The build says what it can write (R6.1); STEP is not in this one.
    let names: Vec<&str> = dry.writable_formats.iter().map(|f| f.name()).collect();
    assert_eq!(
        names,
        ["ork", "rasp", "glb", "stl", "csv", "3mf", "dxf", "svg"]
    );

    // The real export writes the bytes the dry run described, and reports
    // them as a part export does (R7.5): one file holding every solid.
    let real = export_json(&mut s, json!({"format": "stl", "path": "out/rocket.stl"})).unwrap();
    assert_eq!((real.bytes, &real.sha256), (dry.bytes, &dry.sha256));
    assert!(!real.dry_run);
    assert_eq!(real.files.len(), 1);
    assert_eq!(
        (
            real.files[0].path.as_str(),
            real.files[0].bytes,
            &real.files[0].sha256
        ),
        ("out/rocket.stl", real.bytes, &real.sha256)
    );
    assert_eq!(real.files[0].solids.len(), real.solids.len());
    assert_eq!(
        std::fs::read(d.path().join("out/rocket.stl"))
            .unwrap()
            .len() as u64,
        real.bytes
    );

    // A dry run still may not point outside the project.
    let e = export_json(
        &mut s,
        json!({"format": "glb", "path": "../escape.glb", "dry_run": true}),
    )
    .unwrap_err();
    assert!(e.message.contains("outside the project"), "{}", e.message);

    for args in [
        json!({"format": "glb"}),
        json!({"format": "glb", "path": ""}),
    ] {
        let e = export_json(&mut s, args.clone()).expect_err(&args.to_string());
        assert_eq!(e.code, rw_api::ApiErrorCode::InvalidInput);
        assert_eq!(e.message, "export needs a path");
        assert!(e.hint.unwrap().contains("dry_run"));
    }
}

#[test]
fn import_into_a_new_directory_applies_display_units_in_its_one_step() {
    let d = TempDir::new("ork-units");
    let src = d.path().join("bird.ork");
    std::fs::write(&src, write_container(SIMPLE, &BTreeMap::new())).unwrap();
    let dir = d.path().join("proj");
    let units = BTreeMap::from([("length".to_string(), "in".to_string())]);

    let out = import_project(&dir, src.to_str().unwrap(), &units, false, &ctx()).unwrap();

    assert_eq!(out.mutation.step.as_deref(), Some("step:1"));
    let manifest = std::fs::read_to_string(dir.join("rocketwright.toml")).unwrap();
    assert!(manifest.contains("length = \"in\""), "{manifest}");
    assert!(
        manifest.contains("mass = \"g\""),
        "the import's own unit stays: {manifest}"
    );
    let s = Session::open(&dir, SessionOptions::read_only()).unwrap();
    assert_eq!(s.steps().unwrap().len(), 1);
}

#[test]
fn import_refuses_a_bad_display_unit_before_writing() {
    let d = TempDir::new("ork-bad-unit");
    let src = d.path().join("bird.ork");
    std::fs::write(&src, write_container(SIMPLE, &BTreeMap::new())).unwrap();
    let dir = d.path().join("proj");
    let units = BTreeMap::from([("length".to_string(), "furlong".to_string())]);

    let e = import_project(&dir, src.to_str().unwrap(), &units, false, &ctx()).unwrap_err();

    assert!(e.message.contains("furlong"), "{}", e.message);
    assert!(!dir.join("rocketwright.toml").exists());
}

#[test]
fn import_with_no_units_keeps_the_imported_manifest_byte_for_byte() {
    let d = TempDir::new("ork-same");
    let src = d.path().join("bird.ork");
    std::fs::write(&src, write_container(SIMPLE, &BTreeMap::new())).unwrap();
    let a = d.path().join("a");
    let b = d.path().join("b");
    import_project(&a, src.to_str().unwrap(), &no_units(), false, &ctx()).unwrap();
    import_project(&b, src.to_str().unwrap(), &no_units(), false, &ctx()).unwrap();
    let manifest = std::fs::read_to_string(a.join("rocketwright.toml")).unwrap();
    assert_eq!(
        manifest,
        std::fs::read_to_string(b.join("rocketwright.toml")).unwrap()
    );
    assert!(
        manifest.contains("length = \"mm\"") && manifest.contains("mass = \"g\""),
        "{manifest}"
    );
}

/// R5.3, R5.4, R7.2: the fixture's flat parts as DXF and SVG through a
/// session, one file each, with their entities listed per file.
#[test]
fn flat_parts_export_as_dxf_and_svg() {
    use serde_json::json;
    let d = TempDir::new("export-outlines");
    fixture_project(d.path());
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    for ext in ["dxf", "svg"] {
        let o = export_json(
            &mut s,
            json!({"format": ext, "path": "out/", "components": ["fins", "ring"]}),
        )
        .unwrap();
        let paths: Vec<&str> = o.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [format!("out/fins.{ext}"), format!("out/ring.{ext}")]
        );
        for f in &o.files {
            let bytes = std::fs::read(d.path().join(&f.path)).unwrap();
            assert_eq!(f.bytes, bytes.len() as u64);
            let text = String::from_utf8(bytes).unwrap();
            if ext == "dxf" {
                assert!(text.contains("AC1015"), "{}", f.path);
            } else {
                assert!(text.contains("fill-rule=\"evenodd\""), "{}", f.path);
            }
            assert!(!f.entities.is_empty(), "{}", f.path);
            assert!(
                f.entities
                    .iter()
                    .any(|e| e.layer == "OUTLINE" && e.count == 1),
                "{}: {:?}",
                f.path,
                f.entities
            );
        }
        // The ring's outer edge and bore are true circles.
        assert!(
            o.files[1]
                .entities
                .iter()
                .any(|e| e.layer == "HOLES" && e.kind == "CIRCLE"),
            "{:?}",
            o.files[1].entities
        );
        for solid in &o.solids {
            assert_eq!(solid.min_mm, [0.0; 3]);
            assert_eq!(solid.size_mm[2], 0.0);
            assert!(solid.volume_mm3 > 0.0);
        }
    }
}
