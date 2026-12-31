//! With the kernel itself. These run when `RW_CAD_WORKER` names a CAD worker
//! that has one, and are skipped (with a line that says so) without: everything
//! else here uses the stand-in, whose numbers are made up.

use rw_model::MountStatus;
use rw_part::worker::{FeatureStatus, PartBuilt};
use serde_json::json;

use super::*;
use crate::cad::{CadConfig, CadSupervisor, WORKER_ENV, doctor};
use crate::testutil::copy_dir;

/// A session with the kernel on `fixture`, all of its parts built. `None`
/// without one.
fn with_kernel(tag: &str, fixture: &str, more: &[(&str, &str)]) -> Option<(TempDir, Session)> {
    let named = std::env::var_os(WORKER_ENV);
    let found = named.map(|_| doctor(&CadSupervisor::new(CadConfig::default())));
    let kernel = found.and_then(|d| d.kernel);
    if kernel.is_none_or(|k| k.solidcraft.ends_with("double")) {
        println!("skipped: {WORKER_ENV} names no CAD worker with a kernel");
        return None;
    }
    let d = TempDir::new(tag);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    copy_dir(&fixtures.join(fixture), d.path());
    for (path, text) in more {
        write(&d, path, text);
    }
    let mut s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    s.fill_parts().unwrap();
    Some((d, s))
}

fn built(s: &Session, id: &str) -> Arc<PartBuilt> {
    let b = s.part_built(id).unwrap();
    for f in &b.features {
        assert_eq!(f.status, FeatureStatus::Ok, "{f:?}");
    }
    b
}

/// A slug across the wall of the simple rocket's tube, 80 mm behind its front
/// end, that the tube turns down to its bore; and the edge that leaves, broken.
const SLUG: &str = r#"format = 1
name = "Slug"
next_id = 6

[[features]]
id = "f1"
name = "Station"
kind = "plane"
base = { plane = "yz" }
offset = "200 mm"

[[features]]
id = "f2"
name = "Outline"
kind = "sketch"
on = { plane = "f1" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "c1", type = "circle", center = "p1", radius = 14.3 },
]

[[features]]
id = "f3"
name = "Slug"
kind = "extrude"
profiles = { sketch = "f2" }
distance = "40 mm"
operation = "new_body"

[[features]]
id = "f4"
name = "Fit the tube"
kind = "boolean"
operation = "subtract"
target = { body = "f3" }
tools = [{ component = "body" }]

[[features]]
id = "f5"
name = "Break the edge"
kind = "chamfer"
edges = [{ edge = "f3:start|f4:body/bore" }]
distance = "1 mm"
"#;

#[test]
fn a_part_cut_with_the_bore_of_a_tube_follows_its_diameter() {
    let slug = rw_part::document::format_text("parts/x.part.toml", SLUG).unwrap();
    let Some((d, mut s)) = with_kernel("rk-cut", "simple", &[("parts/slug.part.toml", &slug)])
    else {
        return;
    };
    // A plug of the bore, 40 mm long, less a chamfer of 1 mm around its front.
    let plug = |r: f64| std::f64::consts::PI * (r * r * 40.0 - (r - 1.0 / 3.0)) * 1e-9;
    #[track_caller]
    fn near(got: f64, want: f64) {
        assert!((got - want).abs() < 1e-7 * want, "{got}, not {want}");
    }
    near(volume(&s, "slug"), plug(14.1));
    let bore = |s: &Session| {
        let b = built(s, "slug");
        b.named.iter().any(|n| n.name == "f4:body/bore" && n.exact)
    };
    assert!(bore(&s));
    let key = |s: &Session| s.model.parts["slug"].key.clone();
    let was = key(&s);
    patched(s.execute(&set("/c/body/id", "28 mm"), &ctx())).unwrap();
    assert_eq!(status(&s, "slug"), PartStatus::Current);
    near(volume(&s, "slug"), plug(14.0));
    assert_ne!(key(&s), was);
    // A longer tube: built again, the same part, and no reference lost.
    let was = key(&s);
    let out = patched(s.execute(&set("/params/body_length/value", "450 mm"), &ctx())).unwrap();
    assert_eq!(out.warnings, [""; 0]);
    assert_eq!(status(&s, "slug"), PartStatus::Current);
    assert_ne!(key(&s), was);
    assert!(bore(&s));
    near(volume(&s, "slug"), plug(14.0));
    assert_true(&d, &s);
}

#[test]
fn a_part_on_the_bore_of_a_tube_follows_its_diameter() {
    let Some((d, mut s)) = with_kernel("rk-rail", "night-launch-lit", &[]) else {
        return;
    };
    let waits = |s: &Session| -> Vec<String> {
        let all = s.report.diagnostics.iter();
        all.filter(|d| d.code == "RW-W153" || d.code == "RW-W151")
            .map(|d| d.message.clone())
            .collect()
    };
    assert_eq!(waits(&s), [""; 0]);
    let states = s.placed_states();
    let mounts = states.values().filter_map(|(p, _)| p.mount.as_ref());
    let mounts: Vec<MountStatus> = mounts.map(|m| m.status).collect();
    assert_eq!(mounts, [MountStatus::Current]);

    // A strip on the bore of the payload tube, 30 mm behind its front.
    let on = json!({ "component": "payload_tube", "face": "bore", "label": "Bore" });
    let ops = json!([{ "op": "add", "path": "/c/rail", "value": {
        "type": "part", "document": "light_strip", "mass": "8 g",
        "attach": { "to": "payload_tube.mid" },
        "mount": { "on": on, "offset": { "x": "30 mm" } }
    }}]);
    let cmd = Command::ModelPatch(ModelPatchIn {
        ops: serde_json::from_value(ops).unwrap(),
        dry_run: false,
        label: None,
    });
    let out = patched(s.execute(&cmd, &ctx())).unwrap();
    assert_eq!(out.warnings, [""; 0]);
    let radius = |s: &Session| {
        assert_eq!(waits(s), [""; 0]);
        let find = |id: &str| s.model.components.iter().find(|c| c.id == id).unwrap();
        let (tube, c) = (find("payload_tube"), find("rail"));
        let at = s.placed_states()["rail"].0.pose(c.x_fore).apply([0.0; 3]);
        assert!((at[0] - tube.x_fore - 0.03).abs() < 1e-9, "{at:?}");
        at[1].hypot(at[2])
    };
    let before = radius(&s);
    assert!((before - 0.0315).abs() < 1e-9, "{before}");
    let was = last(&s);
    patched(s.execute(&set("/c/payload_tube/id", "62 mm"), &ctx())).unwrap();
    assert!((radius(&s) - 0.031).abs() < 1e-9, "{}", radius(&s));
    assert_eq!(s.store.lock().faces.len(), 1);
    assert_true(&d, &s);
    restore(&mut s, &was);
    assert_eq!(radius(&s), before);
}
