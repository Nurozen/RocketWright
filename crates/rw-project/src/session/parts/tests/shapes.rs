//! The rocket's own components in a part: what the worker is sent of them, and
//! where their named faces are for what is mounted there.

use rw_model::{MountStatus, PatchOp};
use rw_part::worker::{BuildShape, ComponentShape, ProgramSeg, STAY, SolidOp};
use serde_json::{Value, json};

use super::mounts::night;
use super::*;

fn patch(s: &mut Session, ops: Value) -> Result<MutationOut, ApiError> {
    let ops: Vec<PatchOp> = serde_json::from_value(ops).unwrap();
    let cmd = Command::ModelPatch(ModelPatchIn {
        ops,
        dry_run: false,
        solids: false,
        label: None,
    });
    patched(s.execute(&cmd, &ctx()))
}

/// The smallest and largest number in the wires of a shape along its axis and
/// off it, in mm.
fn extent(shape: &ComponentShape) -> [[f64; 2]; 2] {
    let ops = shape.solids.iter().flat_map(|s| &s.program.ops);
    let mut out = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for op in ops {
        let SolidOp::Wire { start, segs, .. } = op else {
            continue;
        };
        let ends = segs.iter().map(|s| match s {
            ProgramSeg::Line { to } | ProgramSeg::Arc { to, .. } => *to,
            ProgramSeg::Spline { .. } => panic!("a tube has none"),
        });
        for p in std::iter::once(*start).chain(ends) {
            for (o, x) in out.iter_mut().zip(p) {
                *o = [o[0].min(x), o[1].max(x)];
            }
        }
    }
    out
}

/// What a build was sent of the tube, which is where it is in the rocket.
fn sent(b: &BuildPart) -> &ComponentShape {
    let [tube] = &b.uses.components[..] else {
        panic!("{:?}", b.uses.components);
    };
    let [solid] = &tube.solids[..] else {
        panic!("{:?}", tube.solids);
    };
    assert_eq!(solid.copies, [STAY]);
    assert_eq!(tube.id, "body");
    tube
}

#[test]
fn a_part_is_built_with_the_tube_it_is_cut_with() {
    let cut = r#"[[features]]
id = "f2"
name = "Cut"
kind = "boolean"
operation = "subtract"
target = { body = "a" }
tools = [{ component = "body" }]
"#;
    let parts = [
        ("a", part("10 mm", "= params.length", cut)),
        ("b", cut_with("10 mm", "a")),
    ];
    let (_d, cad, mut s) = project("ps-tool", &parts);
    let mut tube = |value: &str, path: &str| {
        patched(s.execute(&set(path, value), &ctx())).unwrap();
        let mut asked = std::mem::take(&mut *cad.asked.lock().unwrap());
        // The other part is made with this one, so with the tube too.
        assert_eq!(asked.len(), 2, "{asked:?}");
        asked.sort_by(|a, b| a.part.id.cmp(&b.part.id));
        assert_eq!(asked[0].uses.components, asked[1].uses.components);
        asked.remove(0)
    };
    // 150 mm of nose cone before it.
    let first = tube("28 mm", "/c/body/id");
    assert_eq!(extent(sent(&first)), [[150.0, 550.0], [14.0, 20.8]]);
    let wider = tube("27 mm", "/c/body/id");
    assert_eq!(extent(sent(&wider)), [[150.0, 550.0], [13.5, 20.8]]);
    assert_ne!(first.key, wider.key);
    let longer = tube("450 mm", "/c/body/length");
    assert_eq!(extent(sent(&longer)), [[150.0, 600.0], [13.5, 20.8]]);
    // It is where it is in the rocket: another nose moves it.
    let moved = tube("160 mm", "/c/nose/length");
    assert_eq!(extent(sent(&moved)), [[160.0, 610.0], [13.5, 20.8]]);
    assert_ne!(longer.key, moved.key);
}

fn on(component: &str, face: &str) -> Value {
    let on = json!({ "component": component, "face": face, "label": "Seat" });
    json!([{ "op": "replace", "path": "/c/strip/mount", "value": { "on": on } }])
}

fn mounted(s: &Session) -> MountStatus {
    s.placed_states()["strip"].0.mount.as_ref().unwrap().status
}

/// Where the strip's own origin is.
fn seat(s: &Session) -> [f64; 3] {
    let c = s.model.components.iter().find(|c| c.id == "strip").unwrap();
    s.placed_states()["strip"].0.pose(c.x_fore).apply([0.0; 3])
}

fn asked_of(cad: &Fake) -> Vec<BuildShape> {
    let all = cad.questions().into_iter();
    all.filter_map(|c| match c {
        Call::BuildShape(b) => Some(*b),
        _ => None,
    })
    .collect()
}

#[test]
fn a_mount_on_a_face_finds_it_and_waits_again_when_the_component_changes() {
    let (d, cad, mut s) = night("ps-face");
    let out = patch(&mut s, on("bay_bulkhead", "fore")).unwrap();
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(mounted(&s), MountStatus::Current);
    assert!(!s.report.diagnostics.iter().any(|d| d.code == "RW-W153"));
    // The worker was sent it in its own axes.
    let asked = asked_of(&cad);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].shape.id, "bay_bulkhead");
    assert_eq!(asked[0].shape.solids[0].copies, [STAY]);
    let fore = |s: &Session| {
        let c = s.model.components.iter().find(|c| c.id == "bay_bulkhead");
        [c.unwrap().x_fore, 0.0, 0.0]
    };
    assert_eq!(seat(&s), fore(&s));
    assert_eq!(s.store.lock().faces.len(), 1);
    assert_true(&d, &s);

    // A longer tube moves it, and nothing is asked.
    patched(s.execute(&set("/c/payload_tube/length", "320 mm"), &ctx())).unwrap();
    assert_eq!(seat(&s), fore(&s));
    assert_eq!(asked_of(&cad).len(), 0);
    // It changed: the edit has the face measured again.
    let thicker = |to: &str| set("/c/bay_bulkhead/length", to);
    patched(s.execute(&thicker("6 mm"), &ctx())).unwrap();
    assert_eq!(asked_of(&cad).len(), 1);
    assert_eq!(mounted(&s), MountStatus::Current);

    // With nobody to ask it waits, and says for what.
    cad.gone.store(true, Ordering::SeqCst);
    let out = patched(s.execute(&thicker("7 mm"), &ctx())).unwrap();
    assert_eq!(mounted(&s), MountStatus::Pending);
    let said = "not worked out yet: where `fore` of `bay_bulkhead` is";
    assert!(out.warnings[0].starts_with(said), "{:?}", out.warnings);
    assert!(s.report.diagnostics.iter().any(|d| d.code == "RW-W153"));
    cad.gone.store(false, Ordering::SeqCst);
    s.fill_parts().unwrap();
    assert_eq!(mounted(&s), MountStatus::Current);
    assert_eq!(seat(&s), fore(&s));
    assert_true(&d, &s);

    // One that was looked at before is known, in another session too.
    cad.questions();
    patched(s.execute(&thicker("6 mm"), &ctx())).unwrap();
    assert_eq!(asked_of(&cad).len(), 0);
    drop(s);
    std::fs::remove_dir_all(d.path().join(".rw/parts")).unwrap();
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    assert_eq!(asked_of(&cad).len(), 0, "the lock has it");
    assert_eq!(mounted(&s), MountStatus::Current);
}

#[test]
fn a_face_that_is_not_there_is_told_with_those_that_are() {
    let (_d, cad, mut s) = night("ps-noface");
    let out = patch(&mut s, on("bay_bulkhead", "top")).unwrap();
    assert_eq!(mounted(&s), MountStatus::Pending);
    let said = "`bay_bulkhead` has no face `top` that a part can be mounted on; it has `aft`, `bore`, `fore`, `outer`";
    assert_eq!(out.warnings, [said]);
    assert_eq!(asked_of(&cad).len(), 1);
    // The filler does not come back to it.
    s.fill_parts().unwrap();
    assert_eq!(asked_of(&cad).len(), 0);
    // A component with no solid has none at all.
    let out = patch(&mut s, on("chute", "top")).unwrap();
    let said = "`chute` has no solid, so it has no face to mount on";
    assert_eq!(out.warnings, [said]);
}
