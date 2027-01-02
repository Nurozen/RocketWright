//! Parts placed in the rocket: which row a component finds, where it puts the
//! part, and in what order that is worked out.

use rw_units::DimKind;

use super::placed::{look_in, shape_digest, solid_digest};
use super::tests::{ROCKET, key, lock, model, rocket, row, sled};
use super::*;
use crate::types::{AnchorKind, EvalComponent, EvalShape, PartStatus, PlacedPart};
use crate::{EvalOptions, EvaluatedModel, eval};

/// The rocket with two sleds in its tube, the second one at another length.
const TWO: &str = r#"
[c.short]
type = "part"
document = "sled"
material = "pla"
attach = { to = "body.fore", at = "fore", offset = "10 mm" }

[c.long]
type = "part"
document = "sled"
params = { length = "50 mm" }
material = "pla"
attach = { to = "short.aft", at = "fore" }

[materials.pla]
density = "1000 kg/m^3"
"#;

fn two() -> String {
    format!("{ROCKET}{TWO}")
}

pub(super) fn at<'m>(m: &'m EvaluatedModel, id: &str) -> &'m EvalComponent {
    m.components.iter().find(|c| c.id == id).unwrap()
}

pub(super) fn placed<'m>(m: &'m EvaluatedModel, id: &str) -> &'m PlacedPart {
    match &at(m, id).shape {
        EvalShape::Part(p) => p,
        other => panic!("{other:?}"),
    }
}

/// `lock` with the row each placed part of `text` waits for, `long` metres
/// long.
pub(super) fn filled(text: &str, mut lock: PartLock, long: f64) -> PartLock {
    // One at a time: a row may move what the next one is made with.
    for _ in 0..8 {
        let m = model(text, &lock);
        let next = m.components.iter().find_map(|c| match &c.shape {
            EvalShape::Part(p) if p.status == PartStatus::Pending => {
                Some((p.document.clone(), p.key.clone()?))
            }
            _ => None,
        });
        let Some((document, key)) = next else { break };
        let mut r = row(&key);
        r.max[0] = long;
        lock.parts.get_mut(&document).unwrap().put_row(r);
    }
    lock
}

pub(super) fn codes(m: &EvaluatedModel) -> Vec<(&str, &str)> {
    (m.diagnostics.iter())
        .map(|d| (d.code.as_str(), d.path.as_deref().unwrap_or_default()))
        .collect()
}

#[test]
fn two_copies_with_different_values_find_their_own_rows() {
    let mut l = lock([("sled", sled())]);
    let before = model(&two(), &l);
    assert_eq!(codes(&before), []);
    let keys = ["short", "long"].map(|id| placed(&before, id).key.clone().unwrap());
    assert_ne!(keys[0], keys[1]);
    // The document at its own values is the first one's.
    assert_eq!(before.parts["sled"].key.as_ref(), Some(&keys[0]));
    for id in ["short", "long"] {
        assert_eq!(placed(&before, id).status, PartStatus::Pending);
        assert_eq!(placed(&before, id).solid, None);
    }
    let mut hashes = vec![before.model_hash];
    for (k, volume) in keys.iter().zip([2e-6, 5e-6]) {
        let mut r = row(k);
        r.volume = volume;
        l.parts.get_mut("sled").unwrap().put_row(r);
        hashes.push(model(&two(), &l).model_hash);
    }
    let m = model(&two(), &l);
    for (id, volume) in [("short", 2e-6), ("long", 5e-6)] {
        assert_eq!(placed(&m, id).status, PartStatus::Current);
        assert_eq!(placed(&m, id).solid.as_ref().unwrap().volume, volume);
        assert_eq!(placed(&m, id).copy_mass(Some(1000.0)), Some(volume * 1e3));
    }
    assert_eq!(placed(&m, "long").params["length"].value, 0.05);
    // Each row is its own change of the model.
    assert_ne!(hashes[0], hashes[1]);
    assert_ne!(hashes[1], hashes[2]);
}

#[test]
fn the_hash_takes_the_rows_that_are_used_and_not_who_built_them() {
    let l = filled(&two(), lock([("sled", sled())]), 0.15);
    let before = model(&two(), &l).model_hash;
    let mut other = l.clone();
    for r in &mut other.parts.get_mut("sled").unwrap().rows {
        r.pin = "v2@def".into();
    }
    // Nor a row nobody uses, nor a part nobody places.
    other.parts.insert("spare".into(), sled());
    let sled = other.parts.get_mut("sled").unwrap();
    sled.put_row(row(&"9".repeat(64)));
    assert_eq!(model(&two(), &other).model_hash, before);
    let sled = other.parts.get_mut("sled").unwrap();
    sled.rows.iter_mut().for_each(|r| r.volume *= 1.001);
    assert_ne!(model(&two(), &other).model_hash, before);
}

#[test]
fn a_waiting_part_says_how_big_it_was_and_nothing_follows_from_it() {
    let mut l = lock([("sled", sled())]);
    let never = model(&two(), &l);
    assert_eq!(placed(&never, "long").last_box, None);
    // Built from other values than either has now, one of each length.
    for (key, long, gap) in [("1", "0.05 m", 0.5), ("2", "0.02 m", 0.2)] {
        let mut r = row(&key.repeat(64));
        r.inputs = [
            ("params.length".into(), long.into()),
            ("rocket.params.gap".into(), "9".into()),
        ]
        .into();
        r.max[0] = gap;
        l.parts.get_mut("sled").unwrap().put_row(r);
    }
    let m = model(&two(), &l);
    assert_eq!(placed(&m, "long").solid, None);
    assert_eq!(placed(&m, "long").last_box.unwrap().max[0], 0.5);
    assert_eq!(placed(&m, "short").last_box.unwrap().min[1], -0.029);
    assert_eq!(at(&m, "long").x_aft, at(&never, "long").x_aft);
    assert_eq!(m.model_hash, never.model_hash);
    let m = model(&two(), &filled(&two(), l, 0.15));
    assert_eq!(placed(&m, "long").last_box, None);
}

#[test]
fn what_hangs_on_a_part_follows_its_length() {
    let l = lock([("sled", sled())]);
    let m = model(&two(), &l);
    // The fore end is where the attachment says, 10 mm into the tube; with no
    // row there is no length.
    assert!((at(&m, "short").x_fore - 0.11).abs() < 1e-12);
    assert!((at(&m, "long").x_fore - 0.11).abs() < 1e-12);
    let m = model(&two(), &filled(&two(), l, 0.15));
    assert!((at(&m, "short").x_aft - 0.26).abs() < 1e-12);
    assert!((at(&m, "long").x_fore - 0.26).abs() < 1e-12);
    let cg = |id| {
        let c = at(&m, id);
        let a = c.anchors.iter().find(|a| a.name == "cg").unwrap();
        a.x - c.x_fore
    };
    assert!((cg("short") - 0.01).abs() < 1e-12);
    assert_eq!(at(&m, "long").parent.as_deref(), Some("body"));
    assert_eq!(at(&m, "long").containment, AnchorKind::Inner);
}

#[test]
fn a_value_may_read_the_rocket() {
    let l = lock([("sled", sled())]);
    let text = two().replace("\"50 mm\"", "\"= params.other * 2\"");
    let m = model(&text, &l);
    assert!((placed(&m, "long").params["length"].value - 0.014).abs() < 1e-15);
    let moved = model(&text.replace("7 mm", "8 mm"), &l);
    assert_ne!(placed(&m, "long").key, placed(&moved, "long").key);
    assert_eq!(placed(&m, "short").key, placed(&moved, "short").key);
}

#[test]
fn a_value_that_cannot_be_used_is_never_the_default() {
    let l = filled(&two(), lock([("sled", sled())]), 0.15);
    for (from, to, code, path) in [
        (
            "length = \"50",
            "lenght = \"50",
            "RW-E081",
            "/c/long/params/lenght",
        ),
        ("\"50 mm\"", "50", "RW-E021", "/c/long/params/length"),
        ("\"50 mm\"", "\"50 kg\"", "RW-E023", "/c/long/params/length"),
        (
            "\"50 mm\"",
            "\"= params.nope\"",
            "RW-E041",
            "/c/long/params/length",
        ),
        ("\"50 mm\"", "true", "RW-E020", "/c/long/params/length"),
    ] {
        let m = model(&two().replacen(from, to, 1), &l);
        let found = codes(&m);
        assert_eq!(found.len(), 1, "{to}: {:?}", m.diagnostics);
        assert_eq!(found[0], (code, path), "{to}");
        assert!(m.diagnostics[0].hint.is_some(), "{to}");
        let p = placed(&m, "long");
        assert_eq!(
            (p.status, &p.key, &p.solid),
            (PartStatus::Pending, &None, &None)
        );
    }
    let gone = two().replace("\"sled\"", "\"slde\"");
    let m = model(&gone, &l);
    assert_eq!(
        codes(&m),
        [
            ("RW-E080", "/c/short/document"),
            ("RW-E080", "/c/long/document")
        ]
    );
    assert!(m.diagnostics[0].hint.as_ref().unwrap().contains("`sled`"));
    // A project whose lock says nothing is the same mistake.
    assert!(
        (eval(&rocket(&two()), &EvalOptions::default())
            .diagnostics
            .iter())
        .all(|d| d.code == "RW-E080")
    );
}

#[test]
fn a_part_is_no_cut_and_has_no_drag_or_negative_mass() {
    let l = lock([("sled", sled())]);
    let text = two()
        .replace("[c.short]\n", "[c.short]\ncut = true\nmass = \"-1 g\"\n")
        .replace("\"body.fore\", at = \"fore\"", "\"body.outer\"");
    let m = model(&text, &l);
    let found = codes(&m);
    assert!(found.contains(&("RW-E057", "/c/short/cut")), "{found:?}");
    assert!(found.iter().any(|f| f.1 == "/c/short/mass"), "{found:?}");
    let c = at(&m, "short");
    assert_eq!(
        (c.cut, c.aero, c.containment),
        (false, false, AnchorKind::Surface)
    );
    // It stands on the outside of the tube.
    assert!((c.radial - 0.015).abs() < 1e-12);
}

#[test]
fn a_stated_mass_needs_no_material() {
    let l = lock([("sled", sled())]);
    let text = two().replacen("material = \"pla\"", "mass = \"12 g\"", 1);
    let m = model(&text, &l);
    assert_eq!(codes(&m), []);
    let p = placed(&m, "short");
    assert_eq!(p.copy_mass(None), Some(0.012));
    assert_eq!(p.copy_mass(Some(1000.0)), Some(0.012));
}

/// A clamp made with the tube `body`, and one made with a sled of the rocket.
pub(super) fn made_with(uses: &str) -> LockedPart {
    LockedPart {
        document: "c".repeat(64),
        uses: vec![uses.into()],
        ..LockedPart::default()
    }
}

#[test]
fn a_placed_part_without_a_name_goes_by_its_documents() {
    let place = |more: &str| {
        format!(
            "{ROCKET}\n[c.bay]\ntype = \"part\"\ndocument = \"sled\"\n{more}mass = \"5 g\"\nattach = {{ to = \"nose.base\", at = \"fore\" }}\n"
        )
    };
    let name = |text: &str, l: &PartLock| at(&model(text, l), "bay").name.clone();
    let mut l = lock([("sled", sled())]);
    // Built or not: the name is not something the kernel makes.
    assert_eq!(name(&place(""), &l), "Electronics \"sled\"");
    assert_eq!(name(&place("name = \"Bay\"\n"), &l), "Bay");
    l.parts.get_mut("sled").unwrap().name = String::new();
    assert_eq!(name(&place(""), &l), "bay");
}

#[test]
fn a_change_to_a_cutting_tool_leaves_the_placed_part_pending() {
    // Named to be placed first, were it not for what it is made with.
    let text = format!(
        "{ROCKET}\n[c.a_clamp]\ntype = \"part\"\ndocument = \"clamp\"\nmass = \"5 g\"\nattach = {{ to = \"nose.base\", at = \"fore\" }}\n"
    );
    let l = filled(&text, lock([("clamp", made_with("component:body"))]), 0.03);
    let now = model(&text, &l);
    assert_eq!(placed(&now, "a_clamp").status, PartStatus::Current);
    // The same key, inside the evaluation and after it.
    assert_eq!(placed(&now, "a_clamp").key, now.parts["clamp"].key);
    let wider = model(&text.replace("29 mm", "28 mm"), &l);
    let p = placed(&wider, "a_clamp");
    assert_eq!((p.status, &p.solid), (PartStatus::Pending, &None));
    assert_eq!(p.key, wider.parts["clamp"].key);
    assert_ne!(p.key, placed(&now, "a_clamp").key);
}

/// The key is worked out while components are placed, and again for the
/// document from the finished model: both see the same holes in the same order.
#[test]
fn the_tool_looks_the_same_early_and_late() {
    let hole = |id: &str, x: &str| {
        format!(
            "[c.{id}]\ntype = \"launch_lug\"\ncut = true\nlength = \"5 mm\"\nod = \"4 mm\"\nid = \"3 mm\"\nattach = {{ to = \"body.fore\", at = \"fore\", offset = \"{x}\" }}\n"
        )
    };
    let text = [
        ROCKET.to_owned(),
        hole("a_hole", "90 mm"),
        hole("b_hole", "20 mm"),
        hole("c_hole", "20 mm"),
        "[c.a_clamp]\ntype = \"part\"\ndocument = \"clamp\"\nmass = \"5 g\"\nattach = { to = \"nose.base\", at = \"fore\" }\n".to_owned(),
    ]
    .join("\n");
    let m = model(&text, &lock([("clamp", made_with("component:body"))]));
    assert_eq!(codes(&m), []);
    assert_eq!(placed(&m, "a_clamp").key, m.parts["clamp"].key);
    assert!(m.parts["clamp"].key.is_some());
}

#[test]
fn a_part_made_with_what_hangs_on_another_part_waits_for_its_row() {
    let text = format!(
        "{ROCKET}
[c.a_plug]
type = \"part\"
document = \"plug\"
mass = \"5 g\"
attach = {{ to = \"body.aft\", at = \"aft\" }}

[c.ring]
type = \"centering_ring\"
length = \"3 mm\"
od = \"29 mm\"
id = \"10 mm\"
attach = {{ to = \"tray.aft\", at = \"fore\" }}

[c.tray]
type = \"part\"
document = \"sled\"
mass = \"9 g\"
attach = {{ to = \"body.fore\", at = \"fore\" }}
"
    );
    let l = lock([("plug", made_with("component:ring")), ("sled", sled())]);
    let early = key(&text, &l, "plug");
    let r = Rocket::new(rocket(&text), &model(&text, &l));
    let plug = PartUse::plain("plug");
    assert_eq!(r.needs(&l, &plug), ["sled".to_string()].into());
    assert!(r.needs(&l, &PartUse::plain("sled")).is_empty());

    let l = filled(&text, l, 0.15);
    let m = model(&text, &l);
    assert_ne!(key(&text, &l, "plug"), early, "the ring has moved");
    for id in ["a_plug", "tray"] {
        assert_eq!(placed(&m, id).status, PartStatus::Current, "{id}");
    }
    assert_eq!(placed(&m, "a_plug").key, m.parts["plug"].key);
}

#[test]
fn a_part_made_with_what_hangs_on_itself_is_cyclic() {
    let text = format!(
        "{ROCKET}
[c.tray]
type = \"part\"
document = \"tray\"
mass = \"9 g\"
attach = {{ to = \"body.fore\", at = \"fore\" }}

[c.ring]
type = \"centering_ring\"
length = \"3 mm\"
od = \"29 mm\"
id = \"10 mm\"
attach = {{ to = \"tray.aft\", at = \"fore\" }}
"
    );
    let l = lock([("tray", made_with("component:ring"))]);
    let m = model(&text, &l);
    assert_eq!(codes(&m), [("RW-E082", "/c/tray/document")]);
    assert_eq!(placed(&m, "tray").status, PartStatus::Cyclic);
    assert_eq!(placed(&m, "tray").key, None);
    assert_eq!(m.components.len(), 4, "everything is still placed");
    // Cutting it with the tube it sits in is no circle.
    let l = lock([("tray", made_with("component:body"))]);
    assert_eq!(codes(&model(&text, &l)), []);
}

#[test]
fn two_parts_that_hold_what_the_other_is_made_with_are_both_cyclic() {
    let part = |id: &str| {
        format!(
            "[c.{id}]\ntype = \"part\"\ndocument = \"{id}\"\nmass = \"9 g\"\nattach = {{ to = \"body.fore\", at = \"fore\" }}\n"
        )
    };
    let ring = |id: &str, on: &str| {
        format!(
            "[c.{id}]\ntype = \"centering_ring\"\nlength = \"3 mm\"\nod = \"29 mm\"\nid = \"9 mm\"\nattach = {{ to = \"{on}.aft\", at = \"fore\" }}\n"
        )
    };
    let text = [
        ROCKET.to_owned(),
        part("tray"),
        part("lid"),
        part("watcher"),
        ring("on_tray", "tray"),
        ring("on_lid", "lid"),
    ]
    .join("\n");
    let l = lock([
        ("tray", made_with("component:on_lid")),
        ("lid", made_with("component:on_tray")),
        ("watcher", made_with("component:on_tray")),
    ]);
    let m = model(&text, &l);
    let status = |id| placed(&m, id).status;
    assert_eq!(status("tray"), PartStatus::Cyclic);
    assert_eq!(status("lid"), PartStatus::Cyclic);
    // It looks into the circle and is no part of it.
    assert_eq!(status("watcher"), PartStatus::Pending);
    assert_eq!(placed(&m, "watcher").key, m.parts["watcher"].key);
}

#[test]
fn copies_are_where_other_components_put_them() {
    let text = two().replace(
        "[c.short]\n",
        "[c.short]\ninstances = { pattern = \"linear\", count = 3, spacing = \"8 mm\" }\n",
    );
    let m = model(&text, &lock([("sled", sled())]));
    assert_eq!(codes(&m), []);
    assert_eq!(at(&m, "short").instances.len(), 3);
}

#[test]
fn a_use_has_a_name_people_can_read() {
    let l = lock([("sled", sled())]);
    let m = model(&two(), &l);
    let r = Rocket::new(rocket(&two()), &m);
    let ids: Vec<String> = r.uses(&l).into_keys().collect();
    assert_eq!(ids, ["sled", "sled (length = 0.05 m)"]);
    let long = &r.uses(&l)[&ids[1]];
    let (part, inputs) = r.part(&l, long);
    assert_eq!(part.key, placed(&m, "long").key);
    assert_eq!(inputs["params.half"], "0.025 m");
    let values = r.values(
        &l.parts["sled"],
        &long.values,
        [("= params.half", DimKind::Length)],
    );
    assert_eq!(values, [Ok(0.025)]);
}

/// Fins have no radius of their own: they stand where the body is, and so do the
/// solid that cuts a part and the face one is mounted on.
#[test]
fn what_stands_on_a_body_looks_different_on_a_thicker_one() {
    let fins = |kind: &str, on: &str| {
        let own = match kind {
            "tube_fin_set" => "length = \"40 mm\"\nod = \"20 mm\"\nid = \"19 mm\"\ncount = 6",
            _ => {
                "count = 3\nthickness = \"3 mm\"\nroot_chord = \"40 mm\"\ntip_chord = \"30 mm\"\n\
                 span = \"30 mm\"\nsweep = \"5 mm\""
            }
        };
        let at = if kind == "tube_fin_set" {
            "fore"
        } else {
            "root_le"
        };
        format!(
            "{ROCKET}\n[c.fins]\ntype = \"{kind}\"\n{own}\n\
             attach = {{ to = \"{on}.fore\", at = \"{at}\", offset = \"10 mm\" }}\n"
        )
    };
    let keys = |text: &str| {
        let m = model(text, &PartLock::default());
        assert_eq!(codes(&m), [], "{text}");
        assert_eq!(at(&m, "fins").radial, 0.0);
        let look = |id: &str| look_in(&m.components, id);
        (
            shape_digest(&look, "fins").unwrap(),
            solid_digest(&look, "fins").unwrap(),
        )
    };
    for kind in ["trapezoidal_fin_set", "tube_fin_set"] {
        let text = fins(kind, "body");
        let was = keys(&text);
        let now = keys(&text.replace("od = \"30 mm\"", "od = \"36 mm\""));
        assert_ne!(was.0, now.0, "{kind}");
        assert_ne!(was.1, now.1, "{kind}");
        // A longer tube is the same one where they are.
        let now = keys(&text.replace("300 mm", "310 mm"));
        assert_eq!(was, now, "{kind}");
    }
}

/// On a cone it is a matter of where they are and how the cone goes, and a part
/// that is placed finds the same key for it as its document does.
#[test]
fn a_part_cut_with_fins_waits_when_their_body_changes() {
    let text = format!(
        "{ROCKET}\n[c.tail]\ntype = \"transition\"\nattach = {{ to = \"body.aft\" }}\nshape = \"ogive\"\n\
         length = \"60 mm\"\nfore_od = \"30 mm\"\naft_od = \"20 mm\"\nthickness = \"1 mm\"\n\
         [c.fins]\ntype = \"trapezoidal_fin_set\"\ncount = 3\nthickness = \"3 mm\"\n\
         root_chord = \"40 mm\"\ntip_chord = \"30 mm\"\nspan = \"30 mm\"\nsweep = \"5 mm\"\n\
         attach = {{ to = \"tail.fore\", at = \"root_le\", offset = \"10 mm\" }}\n\
         [c.a_clamp]\ntype = \"part\"\ndocument = \"clamp\"\nmass = \"5 g\"\n\
         attach = {{ to = \"nose.base\", at = \"fore\" }}\n"
    );
    let l = filled(&text, lock([("clamp", made_with("component:fins"))]), 0.03);
    let now = model(&text, &l);
    assert_eq!(codes(&now), []);
    assert_eq!(placed(&now, "a_clamp").status, PartStatus::Current);
    for (from, to) in [
        ("shape = \"ogive\"\nlength", "shape = \"conical\"\nlength"),
        ("aft_od = \"20 mm\"", "aft_od = \"24 mm\""),
    ] {
        let other = text.replace(from, to);
        assert_ne!(other, text);
        let m = model(&other, &l);
        let p = placed(&m, "a_clamp");
        assert_eq!(p.status, PartStatus::Pending, "{to}");
        assert_eq!(p.key, m.parts["clamp"].key);
    }
}
