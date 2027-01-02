//! The rocket as one STEP file. The stand-in's file says what is in it and
//! where; what a real one holds is in `real.rs`.

use rw_api::{ExportFileIn, ExportOut};
use serde_json::{Value, json};

use super::*;

fn export(s: &mut Session, i: Value) -> Result<ExportOut, ApiError> {
    let i: ExportFileIn = serde_json::from_value(i).unwrap();
    s.execute(&Command::ExportFile(i), &ctx()).map(|r| match r {
        Response::ExportFile(o) => o,
        other => panic!("{other:?}"),
    })
}

fn names(o: &ExportOut) -> Vec<&str> {
    o.solids.iter().map(|s| s.name.as_str()).collect()
}

/// Two copies of the part `a` in the body, 5 mm off its axis.
fn with_two(tag: &str) -> (TempDir, Arc<Fake>, Session) {
    let (d, cad, mut s) = project(tag, &[("a", part("10 mm", "= params.length", ""))]);
    let ops = json!([
        { "op": "add", "path": "/materials/test_pla", "value": { "density": "1000 kg/m^3" } },
        { "op": "add", "path": "/c/rail", "value": {
            "type": "part", "document": "a", "material": "test_pla",
            "instances": { "count": 2, "pattern": "radial" },
            "attach": { "to": "body.fore", "at": "fore", "offset": "60 mm" }
        }}
    ]);
    let cmd = Command::ModelPatch(ModelPatchIn {
        ops: serde_json::from_value(ops).unwrap(),
        dry_run: false,
        solids: false,
        label: None,
    });
    patched(s.execute(&cmd, &ctx())).unwrap();
    (d, cad, s)
}

#[test]
fn a_rocket_is_one_file_with_every_solid_in_its_place() {
    let (d, cad, mut s) = with_two("as-whole");
    cad.questions();
    let asked = json!({ "format": "step", "assembly": true, "path": "out/" });
    let o = export(&mut s, asked.clone()).unwrap();
    assert_eq!(o.path, "out/rocket.step");
    let inside = ["fins-1", "fins-2", "fins-3", "mount", "ring"];
    assert_eq!(names(&o)[..4], ["nose", "body", "rail-1", "rail-2"]);
    assert_eq!(names(&o)[4..], inside);
    assert_eq!(o.files[0].solids, names(&o));
    assert_eq!(
        o.files[0].component_ids,
        ["nose", "body", "rail", "fins", "mount", "ring"]
    );
    // What has no solid is said to be left out.
    assert_eq!(o.skipped, ["chute"]);
    let text = std::fs::read_to_string(d.path().join("out/rocket.step")).unwrap();
    for n in names(&o) {
        assert!(text.contains(&format!("'{n}'")), "{n}: {text}");
    }
    let c = s.model.components.iter().find(|c| c.id == "rail").unwrap();
    for (n, r) in o.solids[2..4].iter().enumerate() {
        assert_eq!(
            (r.instance, r.instance_count),
            (Some(n as u32 + 1), Some(2))
        );
        assert!((r.min_mm[0] - c.x_fore * 1000.0).abs() < 1e-3, "{r:?}");
    }
    // The other way up half a turn on.
    let (a, b) = (&o.solids[2], &o.solids[3]);
    assert!((a.min_mm[2] + b.max_mm[2]).abs() < 1e-3, "{a:?} {b:?}");

    // The same again is asked of nobody, and what was approved is what is written.
    cad.questions();
    let approval = o.approval.unwrap();
    let mut again = asked;
    again["approved"] = serde_json::to_value(&approval).unwrap();
    export(&mut s, again.clone()).unwrap();
    assert_eq!(cad.questions(), []);
    again["tab_slots"] = json!(false);
    let e = export(&mut s, again).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::Conflict);
}

#[test]
fn a_section_is_what_is_named_and_what_is_in_it() {
    let (_d, _cad, mut s) = with_two("as-some");
    let mut of = |more: Value| {
        let mut i = json!({ "format": "step", "assembly": true, "dry_run": true });
        i.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        export(&mut s, i)
    };
    let o = of(json!({ "components": ["rail", "nose", "rail"] })).unwrap();
    assert_eq!(names(&o), ["rail-1", "rail-2", "nose"]);
    let o = of(json!({ "components": ["body"], "include_children": true })).unwrap();
    assert_eq!(names(&o)[..3], ["body", "rail-1", "rail-2"]);
    assert!(names(&o).contains(&"mount") && !names(&o).contains(&"nose"));
    assert_eq!(o.skipped, ["chute"]);
    let refused = [
        json!({ "components": ["chute"] }),
        json!({ "components": ["ghost"] }),
        json!({ "include_children": true }),
        json!({ "part": "a" }),
        json!({ "merge": true }),
        json!({ "placement": "print" }),
        json!({ "instances": "one" }),
        json!({ "tolerance": "0.1 mm" }),
        json!({ "slot_clearance": "3 mm" }),
        json!({ "format": "stl" }),
    ];
    for more in refused {
        let e = of(more.clone()).unwrap_err();
        assert!(e.hint.is_some(), "{more}: {e:?}");
    }
}

/// A file with a solid somewhere else, or under the name of another, is not
/// delivered.
#[test]
fn a_file_that_is_not_the_project_is_not_written() {
    use rw_part::worker::{Call, Output};
    let (d, cad, mut s) = with_two("as-wrong");
    let asked = json!({ "format": "step", "assembly": true, "path": "out/" });
    for moved in [true, false] {
        *cad.changing.lock().unwrap() = Some(Box::new(move |call, output| {
            if let (Call::ExportSolids(_), Output::SolidsExported(said)) = (call, output) {
                let i = said.bodies.iter().position(|b| b.name == "rail-2").unwrap();
                if moved {
                    said.bodies[i].min[0] -= 10.0;
                } else {
                    said.bodies.remove(i);
                }
            }
        }));
        let e = export(&mut s, asked.clone()).unwrap_err();
        assert!(e.message.contains("`rail-2`"), "{e:?}");
        assert!(!d.path().join("out").exists());
        // An answer is kept, and this one is to be had again.
        drop(s);
        s = open_with(&d, &cad);
    }
    *cad.changing.lock().unwrap() = None;
    export(&mut s, asked).unwrap();
}

/// The scene is the one the page draws its parts into, so its file has to say
/// that they are not in it.
#[test]
fn a_glb_says_that_the_custom_parts_are_not_in_it() {
    let (_d, _, mut s) = with_two("as-glb");
    let o = export(&mut s, json!({ "format": "glb", "path": "a.glb" })).unwrap();
    assert_eq!(o.skipped, ["rail"]);
    let [why] = &o.skipped_reasons[..] else {
        panic!("{:?}", o.skipped_reasons)
    };
    assert_eq!(why.id, "rail");
    assert!(why.reason.contains("--assembly"), "{}", why.reason);
}

/// Two solids of one name cannot be in one file, and the worker is not to blame
/// for it: a component that has the name of another's copy is what to rename.
#[test]
fn a_component_named_like_a_copy_is_told_of_before_the_worker_is_asked() {
    let (d, cad, s) = with_two("as-name");
    drop(s);
    let rocket = d.path().join("rocket.rw.toml");
    let text = std::fs::read_to_string(&rocket).unwrap();
    let more = "\n[c.rail-2]\ntype = \"part\"\ndocument = \"a\"\nmaterial = \"test_pla\"\n\
                attach = { to = \"body.fore\", at = \"fore\", offset = \"60 mm\" }\n";
    std::fs::write(&rocket, format!("{text}{more}")).unwrap();
    let mut s = open_with(&d, &cad);
    let asked = json!({ "format": "step", "assembly": true, "path": "out/" });
    let e = export(&mut s, asked).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    assert!(e.message.contains("RW-E009"), "{e:?}");
    assert!(e.message.contains("`rail-2`"), "{e:?}");
    // A file for each solid needs no such name.
    let asked = json!({ "format": "stl", "path": "out/rocket.stl" });
    export(&mut s, asked).unwrap();
}

/// A part has one way out, and the refusal of the others names it, in the format
/// that was asked for.
#[test]
fn a_custom_part_asked_for_as_a_component_is_told_how() {
    let (_d, _, mut s) = with_two("as-component");
    let asked = json!({ "format": "stl", "components": ["nose", "rail"], "dry_run": true });
    let e = export(&mut s, asked).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput);
    assert!(
        e.message.contains("`rail`") && !e.message.contains("step"),
        "{e:?}"
    );
    let hint = e.hint.unwrap();
    for said in [
        "`part`: \"a\"",
        "`components`",
        "rw export stl <path> --part a",
    ] {
        assert!(hint.contains(said), "{hint}");
    }
    let asked = json!({ "format": "stl", "part": "a", "components": ["rail"], "dry_run": true });
    assert_eq!(export(&mut s, asked).unwrap().files.len(), 1);
}
