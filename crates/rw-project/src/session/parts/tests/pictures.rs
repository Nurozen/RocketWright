//! What a picture of a part is made from.

use rw_api::{PartRenderIn, PictureFrom, PictureLook, SceneStyle, SectionCut};

use super::*;
use crate::session::PartPicture;

fn of(part: &str) -> PartRenderIn {
    serde_json::from_value(json!({ "part": part })).unwrap()
}

fn picture(s: &mut Session, i: &PartRenderIn) -> Result<PartPicture, ApiError> {
    s.part_picture(i, &ctx())
}

/// How high the one thing in the picture is, in mm.
fn high(p: &PartPicture) -> f64 {
    let mesh = &p.scene.meshes[&p.scene.request.items[0].mesh];
    (mesh.positions.iter()).fold(0.0, |high, v| f64::from(v[2]).max(high))
}

/// A part with one body, on the xy plane.
fn with_block(tag: &str) -> (TempDir, Arc<Fake>, Session) {
    let (d, cad, mut s) = project(tag, &[]);
    let ops = json!([
        { "op": "create_part", "name": "Block" },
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
        { "op": "add_feature", "name": "Shell", "feature": {
            "kind": "extrude", "profiles": { "sketch": "Outline" }, "distance": "20 mm" }},
        { "op": "set_appearance", "on": [{ "body": "Body 1" }], "look": { "color": "#102030" } }
    ]);
    super::commands::done(&mut s, "block", ops);
    cad.asked();
    (d, cad, s)
}

/// A mesh file somebody damaged is made again, and the picture is of the part
/// and no box: also when neither its length nor its time says so.
#[test]
fn a_damaged_mesh_is_made_again_for_a_picture() {
    let (d, cad, mut s) = with_block("pp-damaged");
    let good = picture(&mut s, &of("block")).unwrap().scene.request;
    let all = || std::fs::read_dir(d.path().join(crate::cad::MESH_CACHE)).unwrap();
    let file = all().next().unwrap().unwrap().path();
    let bytes = std::fs::read(&file).unwrap();
    let mut flipped = bytes.clone();
    *flipped.last_mut().unwrap() ^= 1;
    for (harm, hidden) in [(&b""[..], false), (&flipped, false), (&flipped, true)] {
        let written = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::fs::write(&file, harm).unwrap();
        let time = match hidden {
            true => written,
            false => written - std::time::Duration::from_secs(60),
        };
        let f = std::fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(time).unwrap();
        cad.asked();
        let p = picture(&mut s, &of("block")).unwrap();
        assert_eq!(p.scene.notes, [""; 0]);
        assert_eq!(p.scene.request, good);
        assert_eq!(cad.asked(), ["block"]);
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
    }
}

#[test]
fn a_part_that_is_not_placed_is_drawn_as_the_document_has_it() {
    let (_d, cad, mut s) = with_block("pp-plain");
    let steps = s.model.model_hash.clone();
    let p = picture(&mut s, &of("block")).unwrap();
    assert_eq!(p.bodies, ["Body 1"]);
    assert!(p.scene.notes.is_empty() && !p.revision.is_empty());
    let r = &p.scene.request;
    assert_eq!((r.width, r.height, r.items.len()), (1200, 800, 1));
    assert_eq!(r.items[0].look.color, [0x10, 0x20, 0x30]);
    assert!(p.scene.meshes.contains_key(&r.items[0].mesh));
    // What was built for the edit is what is drawn, and nothing changed.
    assert_eq!(cad.asked(), [] as [String; 0]);
    assert_eq!(s.model.model_hash, steps);
    assert_eq!(picture(&mut s, &of("block")).unwrap().scene.request, *r);
}

#[test]
fn the_camera_of_a_reply_sent_back_is_the_same_request() {
    let (_d, _cad, mut s) = with_block("pp-camera");
    for from in [[1.0, -1.1, 0.85], [0.3, 0.2, -7.0], [0.0, 0.0, 1.0]] {
        let mut i = of("block");
        i.camera = Some(PictureFrom {
            from: Some(from),
            ..PictureFrom::default()
        });
        let first = picture(&mut s, &i).unwrap().scene.request;
        let c = &first.camera;
        i.camera = Some(PictureFrom {
            from: Some(c.from),
            up: Some(c.up),
            center_mm: Some(c.center),
            height_mm: Some(c.height),
        });
        let again = picture(&mut s, &i).unwrap().scene.request;
        assert_eq!(again.name(), first.name(), "{from:?}");
    }
}

#[test]
fn a_section_goes_through_the_middle_or_where_it_is_told_to() {
    let (_d, _cad, mut s) = with_block("pp-section");
    let half = 0.5 * high(&picture(&mut s, &of("block")).unwrap());
    let mut i = of("block");
    let mut at = |through_mm, normal| {
        i.section = Some(SectionCut { normal, through_mm });
        picture(&mut s, &i).map(|p| p.scene.request.section.unwrap())
    };
    let middle = at(None, [0.0, 0.0, 3.0]).unwrap();
    assert_eq!(middle.normal, [0.0, 0.0, 1.0]);
    assert!((middle.at - half).abs() < 1e-5, "{middle:?} {half}");
    let low = at(Some([5.0, 5.0, 2.5]), [0.0, 0.0, 1.0]).unwrap();
    assert_eq!(low.at, 2.5);
    let none = at(None, [0.0; 3]).unwrap_err();
    assert!(none.message.contains("no direction"), "{none:?}");
}

#[test]
fn bodies_are_called_by_their_names_and_an_unknown_one_lists_them() {
    let (_d, _cad, mut s) = with_block("pp-names");
    let mut i = of("block");
    i.clear = vec!["body 1".into()];
    let p = picture(&mut s, &i).unwrap();
    assert_eq!(p.scene.request.items[0].style, SceneStyle::Clear);
    i.hide = vec!["Body 1".into()];
    let e = picture(&mut s, &i).err().unwrap();
    assert!(e.message.contains("nothing is left"), "{e:?}");
    i.hide = vec!["Lid".into()];
    let e = picture(&mut s, &i).err().unwrap();
    assert_eq!(e.code, ApiErrorCode::NotFound);
    assert!(e.hint.unwrap().contains("Body 1"));
    let e = picture(&mut s, &of("nose")).err().unwrap();
    assert_eq!(e.code, ApiErrorCode::NotFound);
}

#[test]
fn a_part_that_cannot_be_built_is_a_marked_box_of_its_last_size() {
    let (d, cad, mut s) = with_block("pp-gone");
    let was = high(&picture(&mut s, &of("block")).unwrap());
    std::fs::remove_dir_all(d.path().join(".rw/cache/parts")).unwrap();
    drop(s);
    cad.gone.store(true, Ordering::SeqCst);
    s = open_with(&d, &cad);
    let p = picture(&mut s, &of("block")).unwrap();
    let item = &p.scene.request.items[0];
    assert_eq!(item.style, SceneStyle::StandIn);
    assert!(p.scene.notes[0].contains("a marked box is drawn for `block`"));
    assert!((high(&p) - was).abs() < 1e-5, "{was}");
    // With the worker back it is built, once.
    cad.gone.store(false, Ordering::SeqCst);
    let p = picture(&mut s, &of("block")).unwrap();
    assert_eq!(p.scene.request.items[0].style, SceneStyle::Solid);
    assert_eq!(cad.asked(), ["block"]);
}

/// Night needs something that gives off light; without it the picture is the
/// one of the day, and says so.
#[test]
fn night_is_for_what_gives_off_light() {
    let (_d, _cad, mut s) = with_block("pp-night");
    let day = picture(&mut s, &of("block")).unwrap().scene;
    let ask = PartRenderIn {
        look: Some(PictureLook::Night),
        ..of("block")
    };
    let dark = picture(&mut s, &ask).unwrap().scene;
    assert_eq!(dark.request, day.request);
    assert!(
        dark.notes[0].contains("gives off light"),
        "{:?}",
        dark.notes
    );

    let ops = json!([{ "op": "set_appearance", "on": [{ "body": "Body 1" }],
        "look": { "emission": "#fff2d8", "emission_strength": 3 } }]);
    super::commands::done(&mut s, "block", ops);
    let lit = picture(&mut s, &ask).unwrap().scene;
    assert_eq!((lit.request.look, lit.notes.len()), (PictureLook::Night, 0));
    let day = picture(&mut s, &of("block")).unwrap().scene;
    assert_eq!(day.request.look, PictureLook::Studio);
    assert_ne!(day.request.name(), lit.request.name());
}

/// A person may have the project's `.rw` on another disk, by a link. Nothing is
/// kept out there, and the pictures are made all the same.
#[cfg(unix)]
#[test]
fn a_project_whose_cache_is_a_link_is_drawn() {
    for (n, link) in [".rw", ".rw/cache", crate::cad::MESH_CACHE]
        .iter()
        .enumerate()
    {
        let (d, cad, mut s) = with_block(&format!("pp-link-{n}"));
        let was = high(&picture(&mut s, &of("block")).unwrap());
        drop(s);
        let away = TempDir::new(&format!("pp-link-away-{n}"));
        let away = away.path().join("away");
        std::fs::rename(d.path().join(link), &away).unwrap();
        std::os::unix::fs::symlink(&away, d.path().join(link)).unwrap();
        let mut s = open_with(&d, &cad);
        let p = picture(&mut s, &of("block")).unwrap_or_else(|e| panic!("{link}: {e:?}"));
        assert_eq!(high(&p), was, "{link}");
        // Once is enough.
        cad.asked();
        picture(&mut s, &of("block")).unwrap();
        assert_eq!(cad.asked(), [""; 0], "{link}");
    }
}
