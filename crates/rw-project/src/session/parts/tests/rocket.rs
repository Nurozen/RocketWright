//! What a picture of the whole rocket is made from.

use rw_api::{RenderIn, RenderScheme, SceneItem, SceneStyle};
use serde_json::{Value, json};

use super::mounts::night;
use super::*;
use crate::session::{RocketPicture, rocket_look_shared};

const SIZE: (u32, u32) = (600, 400);

fn ask(v: Value) -> RenderIn {
    serde_json::from_value(v).unwrap()
}

fn picture(s: &mut Session, v: Value) -> Result<RocketPicture, ApiError> {
    s.rocket_look(&ask(v), SIZE, &ctx())?.picture()
}

fn of<'p>(p: &'p RocketPicture, name: &str) -> Vec<&'p SceneItem> {
    let items = p.scene.request.items.iter();
    items.filter(|i| i.name == name).collect()
}

/// The box round one item, in the rocket's axes and mm.
fn bounds(p: &RocketPicture, item: &SceneItem) -> [[f64; 3]; 2] {
    let mesh = &p.scene.meshes[&item.mesh];
    let mut out = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for v in &mesh.positions {
        let q = item.pose.apply(v.map(f64::from));
        for k in 0..3 {
            out[0][k] = out[0][k].min(q[k]);
            out[1][k] = out[1][k].max(q[k]);
        }
    }
    out
}

#[test]
fn every_component_is_where_the_model_has_it() {
    let (_d, cad, mut s) = night("pr-whole");
    let p = picture(&mut s, json!({ "view": "iso" })).unwrap();
    assert_eq!(p.scene.notes, [""; 0]);
    let ids: Vec<&str> = s.model.components.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(p.drawn, ids);
    assert_eq!(of(&p, "strip").len(), 4, "every copy");
    for id in ["carrier", "strip", "payload_tube", "electronics_bay"] {
        let c = s.model.components.iter().find(|c| c.id == id).unwrap();
        let [low, high] = bounds(&p, of(&p, id)[0]);
        // The part is a box on its own origin: a mount or an offset of the
        // origin that was left out would show here.
        for (got, want) in [(low[0], c.x_fore), (high[0], c.x_aft)] {
            assert!((got - 1000.0 * want).abs() < 1e-3, "{id}: {got} {want}");
        }
    }
    // The strip stands on the carrier's flat: off the axis, as its box says.
    let [near, far] = p.reach["strip"];
    let corners = of(&p, "strip").into_iter().flat_map(|i| {
        let [a, b] = bounds(&p, i);
        [(a[1], a[2]), (a[1], b[2]), (b[1], a[2]), (b[1], b[2])]
    });
    let most = corners.fold(0.0, |r: f64, (y, z)| r.max(y.hypot(z)));
    assert!((1000.0 * far - most).abs() < 1e-3, "{far} {most}");
    assert!(0.0 < near && near < far, "{near} {far}");
    assert_eq!(p.reach["carrier"][0], 0.0, "it is round the axis");
    assert_eq!(
        cad.asked(),
        [""; 0],
        "the meshes of the edit are what is drawn"
    );
}

#[test]
fn what_is_left_out_or_clear_is_said_by_id_or_name() {
    let (_d, _cad, mut s) = night("pr-pick");
    let i = json!({ "view": "side", "isolate": ["carrier", "payload_tube"], "clear": ["payload_tube"] });
    let p = picture(&mut s, i).unwrap();
    assert_eq!(p.drawn, ["payload_tube", "carrier"]);
    assert_eq!(of(&p, "payload_tube")[0].style, SceneStyle::Clear);
    assert_eq!(of(&p, "carrier")[0].style, SceneStyle::Solid);
    let p = picture(
        &mut s,
        json!({ "view": "side", "hide": ["strip", "chute"] }),
    )
    .unwrap();
    assert!(!p.drawn.iter().any(|id| id == "strip" || id == "chute"));

    let e = picture(&mut s, json!({ "view": "side", "hide": ["lid"] })).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::NotFound);
    assert!(e.hint.unwrap().contains("carrier"));
    let e = picture(
        &mut s,
        json!({ "view": "side", "isolate": ["fins"], "hide": ["fins"] }),
    );
    assert!(e.unwrap_err().message.contains("nothing is left"));
    // A drawing with dimensions has none of this.
    let e = picture(&mut s, json!({ "view": "fin", "hide": ["strip"] })).unwrap_err();
    assert!(e.message.contains("3D views"), "{e:?}");
}

#[test]
fn a_section_an_exploded_view_and_plain_colors() {
    let (_d, _cad, mut s) = night("pr-ways");
    let cut = |s: &mut Session, v| picture(s, v).unwrap().scene.request.section;
    assert_eq!(cut(&mut s, json!({ "view": "iso" })), None);
    let own = cut(&mut s, json!({ "view": "section" })).unwrap();
    assert_eq!((own.normal, own.at), ([0.0, -1.0, 0.0], 0.0));
    let across =
        json!({ "view": "iso", "section": { "normal": [1, 0, 0], "through_mm": [200, 0, 0] } });
    assert_eq!(cut(&mut s, across).unwrap().at, 200.0);
    // The middle is that of what is drawn. The rocket's is behind the clear
    // tube, and with all of the tube gone the picture had nothing in it.
    let tube =
        json!({ "view": "iso", "isolate": ["payload_tube"], "section": { "normal": [-1, 0, 0] } });
    let drawn = picture(
        &mut s,
        json!({ "view": "iso", "isolate": ["payload_tube"] }),
    )
    .unwrap();
    let [lo, hi] = bounds(&drawn, of(&drawn, "payload_tube")[0]);
    let at = cut(&mut s, tube).unwrap().at;
    assert!(
        (at + 0.5 * (lo[0] + hi[0])).abs() < 1e-3,
        "{at} {lo:?} {hi:?}"
    );

    let whole = picture(&mut s, json!({ "view": "iso" })).unwrap();
    let apart = picture(&mut s, json!({ "view": "exploded" })).unwrap();
    let fore = |p: &RocketPicture, id| bounds(p, of(p, id)[0])[0][0];
    for id in ["carrier", "airframe"] {
        assert!((fore(&whole, id) - fore(&apart, id)).abs() > 1.0, "{id}");
    }
    let half = picture(&mut s, json!({ "view": "exploded", "explode": 0.0 })).unwrap();
    assert_eq!(fore(&half, "carrier"), fore(&whole, "carrier"));
    let e = picture(&mut s, json!({ "view": "iso", "explode": 2.0 })).unwrap_err();
    assert!(e.message.contains("0..1"));

    let mut i = ask(json!({ "view": "iso" }));
    i.scheme = Some(RenderScheme::Check);
    let plain = s.rocket_look(&i, SIZE, &ctx()).unwrap().picture().unwrap();
    let items = &plain.scene.request.items;
    assert!(
        items
            .iter()
            .all(|i| i.look == items[0].look && i.faces.is_empty())
    );
}

/// Several parts with nothing built are built by the one picture, and their
/// rows are written down together.
#[test]
fn a_picture_builds_what_waits_and_keeps_it() {
    let (d, cad, mut s) = night("pr-build");
    let length = |s: &mut Session, v: &str| {
        patched(s.execute(&set("/c/payload_tube/length", v), &ctx())).unwrap()
    };
    cad.gone.store(true, Ordering::SeqCst);
    length(&mut s, "290 mm");
    let p = picture(&mut s, json!({ "view": "iso" })).unwrap();
    assert!(
        p.scene.notes.iter().any(|n| n.contains("carrier")),
        "{:?}",
        p.scene.notes
    );

    cad.gone.store(false, Ordering::SeqCst);
    let s = shared(s);
    let look = rocket_look_shared(&s, &ask(json!({ "view": "iso" })), SIZE, &ctx()).unwrap();
    let p = look.picture().unwrap();
    assert_eq!(p.scene.notes, [""; 0]);
    let mut built = cad.asked();
    built.sort();
    assert_eq!(built, ["carrier", "strip"], "once each");
    let mut s = lock(&s);
    for id in ["carrier", "strip"] {
        assert_eq!(s.placed_states()[id].0.status, PartStatus::Current, "{id}");
    }
    picture(&mut s, json!({ "view": "top" })).unwrap();
    assert_eq!(cad.asked(), [""; 0]);
    assert_true(&d, &s);
}

#[test]
fn a_part_that_is_not_there_is_named_and_the_rest_is_drawn() {
    let (d, _cad, mut s) = night("pr-gone");
    std::fs::remove_file(d.path().join(file("strip"))).unwrap();
    s.sync_from_disk(Origin::Watcher).unwrap();
    let p = picture(&mut s, json!({ "view": "iso" })).unwrap();
    assert!(!p.drawn.contains(&"strip".to_owned()));
    assert!(p.drawn.contains(&"carrier".to_owned()));
    assert!(
        p.scene
            .notes
            .iter()
            .any(|n| n.contains("`strip` is not drawn")),
        "{:?}",
        p.scene.notes
    );
}
