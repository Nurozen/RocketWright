//! `component_faces`: the faces of the rocket's own components, by name, and
//! the triangles each one is.

use rw_api::{ComponentFace, ComponentFacesIn, ComponentFacesOut};
use rw_model::parts::PartLock;
use rw_model::{EvalShape, EvaluatedModel, MountStatus, PatchOp};
use rw_part::mesh::MeshFile;

use super::mounts::night;
use super::*;

pub(super) fn faces_of(s: &mut Session, id: &str) -> Result<ComponentFacesOut, ApiError> {
    let ask = Command::ComponentFaces(ComponentFacesIn {
        component: id.to_owned(),
    });
    match s.execute(&ask, &ctx())? {
        Response::ComponentFaces(f) => Ok(f),
        r => panic!("{r:?}"),
    }
}

/// The mesh the reply names, from the store the window reads it from.
pub(super) fn drawn(s: &Session, out: &ComponentFacesOut) -> MeshFile {
    let m = out.mesh.as_ref().unwrap();
    assert_eq!(m.body, out.component);
    let bytes = s.parts.cache.meshes.read(&m.key).unwrap();
    assert_eq!(bytes.len() as u64, m.bytes);
    MeshFile::decode(&bytes).unwrap()
}

pub(super) fn named<'a>(out: &'a ComponentFacesOut, name: &str) -> &'a ComponentFace {
    out.faces.iter().find(|f| f.name == name).unwrap()
}

/// How many triangles of the mesh are called `name`.
fn triangles(mesh: &MeshFile, name: &str) -> usize {
    let all = mesh.faces.iter().filter(|f| f.name == name);
    all.map(|f| f.triangles.len()).sum()
}

fn asked(cad: &Fake) -> usize {
    let all = cad.questions();
    all.iter()
        .filter(|c| matches!(c, Call::BuildShape(_)))
        .count()
}

/// Has the stand-in answer with the numbers of a tube, which it makes up.
fn answer_with(cad: &Fake, [bore, outer, long]: [f64; 3], joined: bool) {
    *cad.changing.lock().unwrap() = Some(Box::new(move |_, output| {
        let Output::ShapeBuilt(built) = output else {
            return;
        };
        let turn = std::f64::consts::TAU;
        let end = turn / 2.0 * (outer * outer - bore * bore);
        let mid = (bore + outer) / 2.0;
        for n in &mut built.named {
            let (at, size) = match n.name.as_str() {
                "fore" => ([0.0, mid, 0.0], end),
                "aft" => ([long, mid, 0.0], end),
                "outer" => ([long / 2.0, 0.0, outer], turn * outer * long),
                "bore" => ([long / 2.0, 0.0, -bore], turn * bore * long),
                other => panic!("{other}"),
            };
            (n.at, n.size) = (Some(at), Some(size));
        }
        if joined {
            // Two faces with no edge between them, and one that may come to be
            // called something else.
            let outer = built.named.iter_mut().find(|n| n.name == "outer").unwrap();
            outer.size = outer.size.map(|a| a / 2.0);
            let mut more = outer.clone();
            more.name = "outer.b".into();
            more.at = Some([long / 4.0, 0.0, -outer.at.unwrap()[2]]);
            built.named.push(more);
            let aft = built.named.iter_mut().find(|n| n.name == "aft").unwrap();
            aft.exact = false;
        }
    }));
}

#[test]
fn the_faces_of_a_tube_are_told_with_the_triangles_of_each() {
    let (_d, cad, mut s) = project("fc-tube", &[]);
    // 150 mm of nose cone before it.
    answer_with(&cad, [19.9, 20.8, 400.0], false);
    let out = faces_of(&mut s, "body").unwrap();
    assert_eq!(asked(&cad), 1);
    assert_eq!(out.note, None);
    let aft = named(&out, "aft");
    assert_eq!(aft.at_mm, Some([550.0, 20.35, 0.0]));
    assert_eq!(aft.frame.as_ref().unwrap().z, [1.0, 0.0, 0.0]);
    let mesh = drawn(&s, &out);
    assert!(out.faces.iter().all(|f| f.exact && f.drawn), "{out:?}");
    assert_eq!(mesh.faces.len(), 4);
    for f in &out.faces {
        assert!(triangles(&mesh, &f.name) >= 144, "{f:?}");
    }
    let on = |name: &str, off: &dyn Fn([f32; 3]) -> f32| {
        let face = mesh.faces.iter().find(|f| f.name == name).unwrap();
        for t in &mesh.triangles[face.triangles.start as usize..face.triangles.end as usize] {
            for v in t {
                assert!(off(mesh.positions[*v as usize]).abs() < 1e-3, "{name}");
            }
        }
    };
    on("fore", &|p| p[0] - 150.0);
    on("aft", &|p| p[0] - 550.0);
    on("outer", &|p| p[1].hypot(p[2]) - 20.8);
    on("bore", &|p| p[1].hypot(p[2]) - 19.9);

    // The same again is not built again; a longer tube is.
    assert_eq!(faces_of(&mut s, "body").unwrap(), out);
    assert_eq!(asked(&cad), 0);
    patched(s.execute(&set("/c/body/length", "450 mm"), &ctx())).unwrap();
    answer_with(&cad, [19.9, 20.8, 450.0], false);
    let longer = faces_of(&mut s, "body").unwrap();
    assert_eq!(asked(&cad), 1);
    assert_eq!(named(&longer, "aft").at_mm, Some([600.0, 20.35, 0.0]));
    assert_ne!(longer.mesh, out.mesh);
}

/// A crash or a late answer says nothing of the component: who asks again is
/// answered. What the worker refuses it refuses again, and is not asked.
#[test]
fn faces_that_were_not_told_once_are_asked_for_again() {
    for how in [
        CadErrorCode::WorkerDied,
        CadErrorCode::Deadline,
        CadErrorCode::Memory,
        CadErrorCode::BadReply,
    ] {
        let (_d, cad, mut s) = project("fc-once", &[]);
        for _ in 0..2 {
            *cad.failing.lock().unwrap() = Some(how);
            let e = faces_of(&mut s, "body").unwrap_err();
            assert_ne!(e.code, ApiErrorCode::InvalidInput, "{how}: {e:?}");
            assert_eq!(asked(&cad), 1, "{how}");
        }
        *cad.failing.lock().unwrap() = None;
        faces_of(&mut s, "body").unwrap();
        assert_eq!(asked(&cad), 1, "{how}");
    }
    let (_d, cad, mut s) = project("fc-refused", &[]);
    *cad.failing.lock().unwrap() = Some(CadErrorCode::BadRequest);
    for asks in [1, 0] {
        let e = faces_of(&mut s, "body").unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput);
        assert_eq!(asked(&cad), asks);
    }
}

/// What a preview is given of a face is what the lock has once a part is
/// mounted there, and puts the part where the written one goes.
#[test]
fn a_measured_face_takes_a_part_before_it_is_written() {
    let (_d, _cad, mut s) = night("fc-lent");
    let out = faces_of(&mut s, "payload_tube").unwrap();
    let framed = out.faces.iter().filter(|f| f.frame.is_some()).count();
    assert!(framed > 0 && out.measured.len() == framed, "{out:?}");
    assert!(s.store.lock().faces.is_empty());

    let ops = json!([{ "op": "replace", "path": "/c/strip/mount",
        "value": { "on": { "component": "payload_tube", "face": "bore" }, "turn": "10 deg" } }]);
    let ops: Vec<PatchOp> = serde_json::from_value(ops).unwrap();
    let (next, _) = s.store.preview(&ops).unwrap();
    let sources = s.library.eval_sources(next.sources());
    let eval = |lock: &PartLock| {
        rw_model::eval::eval_with_parts(&sources, lock, &rw_model::EvalOptions::default())
    };
    let strip = |m: &EvaluatedModel| {
        let c = m.components.iter().find(|c| c.id == "strip").unwrap();
        let EvalShape::Part(p) = &c.shape else {
            panic!("{c:?}");
        };
        (p.mount.clone().unwrap(), c.x_fore)
    };
    let mut lock = s.store.lock().clone();
    assert_eq!(strip(&eval(&lock)).0.status, MountStatus::Pending);
    lock.lend_faces(out.measured.clone());
    let lent = strip(&eval(&lock));
    assert_eq!(lent.0.status, MountStatus::Current);

    let cmd = Command::ModelPatch(ModelPatchIn {
        ops,
        dry_run: false,
        solids: false,
        label: None,
    });
    patched(s.execute(&cmd, &ctx())).unwrap();
    s.fill_parts().unwrap();
    assert_eq!(strip(&s.model), lent);
    let bore = out.measured.iter().find(|r| r.face == "bore").unwrap();
    assert_eq!(s.store.lock().faces, std::slice::from_ref(bore));
}

#[test]
fn triangles_that_are_not_one_face_have_no_name() {
    let (_d, cad, mut s) = project("fc-joined", &[]);
    answer_with(&cad, [19.9, 20.8, 400.0], true);
    let out = faces_of(&mut s, "body").unwrap();
    let is = |name: &str| (named(&out, name).exact, named(&out, name).drawn);
    assert_eq!(is("outer"), (true, false));
    assert_eq!(is("outer.b"), (true, false));
    assert_eq!(is("bore"), (true, true));
    assert_eq!(is("aft"), (false, true));
    let mesh = drawn(&s, &out);
    assert_eq!(triangles(&mesh, "outer"), 0);
    assert_eq!(triangles(&mesh, "aft"), 0, "nothing may refer to it");
    // Its triangles are there all the same.
    let named = |n: &str| mesh.faces.iter().filter(|f| f.name == n).count();
    assert_eq!((mesh.faces.len(), named("")), (4, 2));
    assert!(mesh.faces.iter().any(|f| f.label == "aft"));

    // The stand-in's own numbers are of no tube there is.
    *cad.changing.lock().unwrap() = None;
    patched(s.execute(&set("/c/body/length", "450 mm"), &ctx())).unwrap();
    let out = faces_of(&mut s, "body").unwrap();
    assert!(out.mesh.is_some());
    assert!(out.faces.iter().all(|f| !f.drawn));
}

#[test]
fn what_has_no_faces_of_its_own_says_so() {
    let (_d, cad, mut s) = night("fc-none");
    let mut said = |id: &str| {
        let e = faces_of(&mut s, id).unwrap_err();
        (e.code, e.message)
    };
    let refused = |m: &str| (ApiErrorCode::InvalidInput, m.to_owned());
    assert_eq!(
        said("chute"),
        refused("`chute` has no solid, so it has no faces")
    );
    assert_eq!(
        said("carrier"),
        refused("`carrier` is the custom part `carrier`")
    );
    let none = said("nobody");
    assert_eq!(none.0, ApiErrorCode::NotFound);
    assert_eq!(asked(&cad), 0);
    // With nobody to ask it says that, and not that there are none.
    cad.gone.store(true, Ordering::SeqCst);
    assert_ne!(said("bay_bulkhead").0, ApiErrorCode::InvalidInput);
}
