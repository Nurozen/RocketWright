//! Parts mounted on others: the night-launch carrier in its clear tube, with
//! four light strips on it. One edit of the tube moves and rebuilds all of it.

use rw_model::parts::LockedFace;
use rw_model::{EvalComponent, EvalMount, MountStatus, PartFrame, PatchOp};
use serde_json::{Value, json};

use super::*;
use crate::testutil::copy_dir;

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

fn component<'s>(s: &'s Session, id: &str) -> &'s EvalComponent {
    s.model.components.iter().find(|c| c.id == id).unwrap()
}

fn mount(s: &Session, id: &str) -> EvalMount {
    s.placed_states()[id].0.mount.clone().unwrap()
}

/// Where the first copy of `id` has the point `p` of its part, before its roll.
fn point(s: &Session, id: &str, p: [f64; 3]) -> [f64; 3] {
    let c = component(s, id);
    s.placed_states()[id].0.pose(c.x_fore).apply(p)
}

fn undo(version: String) -> Command {
    Command::HistoryRestore(HistoryRestoreIn {
        version,
        dry_run: false,
        confirm_delete: false,
    })
}

/// Where the row of the placed part `id` has its mate frame.
fn frame_of(s: &Session, id: &str, frame: &str) -> [f64; 3] {
    let p = &s.placed_states()[id].0;
    let part = &s.store.lock().parts[&p.document];
    part.row(p.key.as_deref().unwrap()).unwrap().frames[frame].origin
}

#[track_caller]
fn near(got: [f64; 3], want: [f64; 3]) {
    let far = (0..3).any(|i| (got[i] - want[i]).abs() > 1e-9);
    assert!(!far, "{got:?}, not {want:?}");
}

/// The night-launch rocket with its carrier, and a strip as long as the carrier
/// but for 5 mm, whose seat is its own mate frame.
pub(super) fn night(tag: &str) -> (TempDir, Arc<Fake>, Session) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let d = TempDir::new(tag);
    copy_dir(&fixtures.join("night-launch"), d.path());
    // What the strips stand on, at the first flat.
    let seat = "\n[[features]]\nid = \"f45\"\nname = \"Strip seat\"\nkind = \"mate_frame\"\norigin = { point = \"origin\" }\n";
    let carrier = std::fs::read_to_string(fixtures.join("night-launch-parts/carrier.part.toml"))
        .unwrap()
        .replace("next_id = 45", "next_id = 46");
    let format = |text: String| rw_part::document::format_text("parts/x.part.toml", &text).unwrap();
    write(&d, &file("carrier"), &format(carrier + seat));
    let strip = part(
        "275 mm",
        "= params.length",
        &seat.replace("f45", "f2").replace("Strip seat", "Underside"),
    );
    write(&d, &file("strip"), &strip);
    let cad = Fake::new();
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    let ops = json!([
        { "op": "add", "path": "/c/carrier", "value": {
            "type": "part", "document": "carrier", "material": "petg",
            "params": { "carrier_length": "= parent.length - 20 mm" },
            "attach": { "to": "payload_tube.mid", "at": "mid" }
        }},
        { "op": "add", "path": "/c/strip", "value": {
            "type": "part", "document": "strip", "mass": "7.97 g",
            "params": { "length": "= c.carrier.params.carrier_length - 5 mm" },
            "attach": { "to": "payload_tube.mid" },
            "mount": { "on": "carrier.f45", "frame": "f2", "offset": { "z": "19 mm" } },
            "instances": { "count": 4, "pattern": "radial" }
        }}
    ]);
    let out = patch(&mut s, ops).unwrap();
    assert_eq!(out.warnings, [""; 0]);
    assert!(s.model.diagnostics.is_empty(), "{:?}", s.model.diagnostics);
    cad.asked();
    (d, cad, s)
}

/// The middle of the carrier is that of the tube it is in, and its seat and
/// that of the strip are at one place but for the 19 mm.
#[track_caller]
fn assert_seated(s: &Session) {
    let (tube, carrier) = (component(s, "payload_tube"), component(s, "carrier"));
    let middle = |c: &EvalComponent| (c.x_fore + c.x_aft) / 2.0;
    assert!((middle(tube) - middle(carrier)).abs() < 1e-12);
    let m = mount(s, "strip");
    assert_eq!(m.status, MountStatus::Current);
    let seat = |id: &str, frame: &str| point(s, id, frame_of(s, id, frame));
    let [x, y, z] = seat("carrier", "f45");
    near(seat("strip", "f2"), [x, y, z + 0.019]);
}

#[test]
fn a_longer_tube_moves_and_rebuilds_what_is_in_it() {
    let (d, cad, mut s) = night("pm-night");
    assert_seated(&s);
    let four = s.report.mass.dry;
    let (n, was, x) = (steps(&s).len(), last(&s), component(&s, "strip").x_fore);
    let out = patched(s.execute(&set("/c/payload_tube/length", "320 mm"), &ctx())).unwrap();
    // One step, one row for each: the four strips are one part.
    let mut asked = cad.asked();
    asked.sort();
    assert_eq!(asked, ["carrier", "strip"]);
    assert_eq!(steps(&s).len(), n + 1);
    let files: Vec<&str> = out.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, ["rocket.rw.toml", PART_LOCK]);
    assert_eq!(s.model.model_hash, out.model_hash);
    let value = |id: &str, p: &str| s.placed_states()[id].0.params[p].value;
    assert!((value("carrier", "carrier_length") - 0.3).abs() < 1e-12);
    assert!((value("strip", "length") - 0.295).abs() < 1e-12);
    assert_seated(&s);
    assert_ne!(component(&s, "strip").x_fore, x);
    assert_eq!(component(&s, "strip").instances.len(), 4);
    assert_true(&d, &s);

    // Undone it is all back, with nothing built.
    s.execute(&undo(was), &ctx()).unwrap();
    assert_seated(&s);
    assert_eq!(component(&s, "strip").x_fore, x);

    // Four strips of 7.97 g.
    patch(&mut s, json!([{ "op": "remove", "path": "/c/strip" }])).unwrap();
    let strips = four - s.report.mass.dry;
    assert!((strips - 0.03188).abs() < 1e-12, "{strips}");
}

#[test]
fn a_mount_follows_its_frame_through_a_rebuild() {
    let (_d, cad, mut s) = night("pm-frame");
    let of = |s: &Session| {
        (
            component(s, "carrier").x_fore,
            frame_of(s, "carrier", "f45"),
        )
    };
    let was = of(&s);
    // The stand-in puts the frame at the far end of a cube as large as the
    // values are: another wall, another place of the frame.
    let bore = |s: &Session| {
        let mut doc: PartDoc = s.store().part("carrier").unwrap().clone();
        doc.description.push_str("\nWider.");
        doc.params.get_mut("carrier_length").unwrap().description = "Again.".into();
        let hole = (doc.features.iter_mut()).find(|f| f.id == "f43").unwrap();
        let depth = PartValue::parse("9 mm", QuantityKind::Length).unwrap();
        let depth = rw_part::document::FieldValue::Quantity(depth);
        hole.fields.insert("depth", depth);
        Ok(s.store().preview_part("carrier", Some(&doc)).unwrap())
    };
    let n = steps(&s).len();
    s.edit_part(&bore, EDIT, &ctx()).unwrap();
    assert_eq!(steps(&s).len(), n + 1);
    assert_ne!(of(&s), was);
    assert_seated(&s);
    // The strip itself is as it was.
    assert!(!cad.asked().contains(&"strip".to_owned()));

    // While the carrier is not built, nobody knows where that frame is.
    cad.gone.store(true, Ordering::SeqCst);
    patched(s.execute(&set("/c/payload_tube/length", "330 mm"), &ctx())).unwrap();
    assert_eq!(mount(&s, "strip").status, MountStatus::Pending);
    cad.gone.store(false, Ordering::SeqCst);
    s.fill_parts().unwrap();
    assert_seated(&s);
}

/// The place of a named face is somebody else's to work out; the session keeps
/// what it has while something is mounted there.
#[test]
fn the_place_of_a_named_face_is_kept_while_it_is_used() {
    let (d, cad, mut s) = night("pm-face");
    let on = json!({ "component": "bay_bulkhead", "face": "s1/fore", "label": "Front" });
    let was = json!([
        { "op": "replace", "path": "/c/strip/mount", "value": { "on": on, "turn": "10 deg" } },
        { "op": "replace", "path": "/c/strip/params/length", "value": "60 mm" }
    ]);
    patch(&mut s, was).unwrap();
    assert_eq!(mount(&s, "strip").status, MountStatus::Pending);
    assert!(s.report.diagnostics.iter().any(|d| d.code == "RW-W153"));
    assert_true(&d, &s);

    let unknown = last(&s);
    let rocket = Rocket::new(s.library.eval_sources(s.store.sources()), &s.model);
    let mut lock = s.store.lock().clone();
    for f in rocket.faces() {
        lock.put_face(LockedFace {
            component: f.component,
            face: f.face,
            key: f.key,
            pin: "pin-1".into(),
            frame: PartFrame {
                origin: [0.0, 0.0, 0.01],
                x: [0.0, 1.0, 0.0],
                z: [-1.0, 0.0, 0.0],
            },
        });
    }
    drop(s);
    write(&d, PART_LOCK, &lock.to_text());
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    let current = |s: &Session| {
        assert_eq!(mount(s, "strip").status, MountStatus::Current);
        let x = component(s, "bay_bulkhead").x_fore;
        near(point(s, "strip", [0.0; 3]), [x, 0.0, 0.01]);
        assert_eq!(s.store.lock().faces.len(), 1);
    };
    current(&s);
    // Another part is built, the bulkhead moves along: the row holds.
    patched(s.execute(&set("/c/payload_tube/length", "320 mm"), &ctx())).unwrap();
    current(&s);
    // Another bulkhead: the row stays, and is not believed.
    let thicker = set("/c/bay_bulkhead/length", "6 mm");
    patched(s.execute(&thicker, &ctx())).unwrap();
    assert_eq!(mount(&s, "strip").status, MountStatus::Pending);
    assert_eq!(s.store.lock().faces.len(), 1);
    patched(s.execute(&set("/c/bay_bulkhead/length", "5 mm"), &ctx())).unwrap();
    current(&s);
    assert_true(&d, &s);
    // An older state that comes back finds the row the project has by now.
    s.execute(&undo(unknown), &ctx()).unwrap();
    current(&s);
    assert_true(&d, &s);
    // Nothing on it any more.
    let off = json!([{ "op": "remove", "path": "/c/strip/mount" }]);
    patch(&mut s, off).unwrap();
    // The lock is written when a part changes, and then without it.
    patched(s.execute(&set("/c/payload_tube/length", "310 mm"), &ctx())).unwrap();
    assert!(s.store.lock().faces.is_empty());
    assert_true(&d, &s);
}

/// The filler asks once for the face of a mount and says why it is not known,
/// also of two that take turns. Who changes the mount, or asks for a build, has
/// it asked again.
#[test]
fn a_face_the_worker_was_lost_over_is_measured_when_somebody_asks_again() {
    let on = |id: &str, component: &str| {
        json!({ "op": "add", "path": format!("/c/{id}/mount"),
            "value": { "on": { "component": component, "face": "fore" } } })
    };
    let strip = || json!([on("strip", "payload_tube")]);
    let faces = |cad: &Fake| {
        let all = cad.questions();
        let shapes = all.iter().filter(|c| matches!(c, Call::BuildShape(_)));
        shapes.count()
    };
    let fail = |cad: &Fake, how| *cad.failing.lock().unwrap() = how;
    for how in [CadErrorCode::WorkerDied, CadErrorCode::Deadline] {
        let (d, cad, mut s) = night("pm-lost");
        fail(&cad, Some(how));
        let was = disk(&d);
        for _ in 0..2 {
            patch(&mut s, strip()).unwrap_err();
            assert_eq!(faces(&cad), 1, "{how}");
        }
        assert_eq!(disk(&d), was);

        // The same by hand, and another part on a face of another component.
        let ops = json!([on("strip", "payload_tube"), on("carrier", "airframe")]);
        let ops: Vec<PatchOp> = serde_json::from_value(ops).unwrap();
        let (next, _) = s.store.preview(&ops).unwrap();
        drop(s);
        write(&d, "rocket.rw.toml", &next.text("rocket.rw.toml").unwrap());
        let mut s = open_with(&d, &cad);
        s.fill_parts().unwrap();
        s.fill_parts().unwrap();
        assert_eq!(faces(&cad), 2, "{how}");
        let said = s.faces_not_there(s.store.lock(), &s.rocket());
        assert_eq!(said.len(), 2);
        assert!(said.iter().all(|(_, why)| why.contains("not known")));

        fail(&cad, None);
        s.fill_parts().unwrap();
        assert_eq!(faces(&cad), 0, "{how}");
        s.execute(&Command::PartBuild(rw_api::PartBuildIn {}), &ctx())
            .unwrap();
        for id in ["strip", "carrier"] {
            assert_eq!(mount(&s, id).status, MountStatus::Current, "{id} {how}");
        }
    }
    // The edit that failed goes through the next time.
    let (_d, cad, mut s) = night("pm-lost-once");
    fail(&cad, Some(CadErrorCode::WorkerDied));
    patch(&mut s, strip()).unwrap_err();
    fail(&cad, None);
    let out = patch(&mut s, strip()).unwrap();
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(mount(&s, "strip").status, MountStatus::Current);
}
