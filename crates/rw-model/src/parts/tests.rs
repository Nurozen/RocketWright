use std::collections::{BTreeMap, BTreeSet};

use rw_units::DimKind;

use super::*;
use crate::expr::{Scope, Val};
use crate::source::{PART_LOCK, parse_lock, parse_source};
use crate::types::{Appearance, EvalPart, PartFrame, PartLook, PartNames, PartStatus, SourceSet};
use crate::{EvalOptions, EvaluatedModel, eval, eval_with_parts};

pub(super) const ROCKET: &str = r#"
name = "Mini"

[params.gap]
value = "2 mm"

[params.other]
value = "7 mm"

[c.nose]
type = "nose_cone"
shape = "ogive"
length = "100 mm"
od = "30 mm"

[c.body]
type = "body_tube"
attach = { to = "nose.base" }
length = "300 mm"
od = "30 mm"
id = "29 mm"
"#;

pub(super) fn rocket(text: &str) -> SourceSet {
    let mut s = SourceSet::default();
    let doc = parse_source("rocket.rw.toml", text).unwrap();
    s.docs.insert("rocket.rw.toml".into(), doc);
    s
}

pub(super) fn length(value: &str) -> LockedParam {
    LockedParam {
        value: value.into(),
        dim: DimKind::Length,
    }
}

/// A part with one parameter that reads the rocket, and one feature that does.
pub(super) fn sled() -> LockedPart {
    LockedPart {
        name: "Electronics \"sled\"".into(),
        document: "d".repeat(64),
        record: "e".repeat(64),
        uses: vec!["c.body.id".into()],
        params: [
            ("length".to_string(), length("= rocket.params.gap * 10")),
            ("half".to_string(), length("= params.length / 2")),
        ]
        .into(),
        rows: Vec::new(),
    }
}

pub(super) fn row(key: &str) -> PartRow {
    PartRow {
        key: key.into(),
        pin: "v1@abc".into(),
        inputs: [("params.length".to_string(), "0.02 m".to_string())].into(),
        bodies: 1,
        volume: 1.25e-5,
        area: 0.004,
        center: [0.01, 0.0, -0.002],
        inertia: [1e-9, 2e-9, 3e-9, 0.0, -1e-10, 0.0],
        min: [0.0, -0.029, -0.013],
        max: [0.15, 0.029, 0.02],
        frames: [(
            "f9".to_string(),
            PartFrame {
                origin: [0.0; 3],
                x: [1.0, 0.0, 0.0],
                z: [0.0, 0.0, 1.0],
            },
        )]
        .into(),
        looks: Vec::new(),
        names: PartNames {
            count: 63,
            hash: "ab".into(),
        },
    }
}

pub(super) fn lock(parts: impl IntoIterator<Item = (&'static str, LockedPart)>) -> PartLock {
    PartLock {
        parts: parts.into_iter().map(|(k, v)| (k.into(), v)).collect(),
        ..PartLock::default()
    }
}

pub(super) fn model(rocket_text: &str, lock: &PartLock) -> EvaluatedModel {
    eval_with_parts(&rocket(rocket_text), lock, &EvalOptions::default())
}

pub(super) fn key(rocket_text: &str, lock: &PartLock, id: &str) -> String {
    model(rocket_text, lock).parts[id].key.clone().unwrap()
}

#[test]
fn the_file_reads_back_and_is_one_text() {
    let mut part = sled();
    let mut painted = row(&"2".repeat(64));
    let all = Appearance {
        preset: None,
        color: Some("#f4f4f0".into()),
        roughness: Some(0.5),
        metalness: Some(0.0),
        transmission: Some(0.9),
        refractive_index: Some(1.49),
        tint: Some("#e8f0ff".into()),
        emission: Some("#fff2d8".into()),
        emission_strength: Some(3.0),
    };
    painted.looks = vec![
        PartLook {
            bodies: vec!["f18".into()],
            faces: Vec::new(),
            look: all,
        },
        PartLook {
            bodies: Vec::new(),
            faces: vec!["f2:end".into(), "f2:end@f3(1,2)#[f1:side:l1]".into()],
            look: Appearance {
                metalness: Some(1.0),
                ..Appearance::default()
            },
        },
    ];
    part.put_row(painted);
    part.put_row(row(&"1".repeat(64)));
    let l = lock([("sled", part), ("tube", LockedPart::default())]);
    let text = l.to_text();
    let back = parse_lock(PART_LOCK, &text).unwrap();
    assert_eq!(back, l);
    assert_eq!(back.to_text(), text);
    assert!(text.starts_with(HEADER), "{text}");
    assert!(text.contains("\n[parts.sled]\n"), "{text}");
    assert!(text.contains("\nvolume = 1.25e-5\n"), "{text}");
    // A part without a name has no line for it: an older lock is still one text.
    assert!(text.contains("\n[parts.tube]\ndocument"), "{text}");
    assert!(
        text.contains("\n\"params.length\" = \"0.02 m\"\n"),
        "{text}"
    );
    // Rows are sorted, whichever came first.
    assert!(text.find("11111").unwrap() < text.find("22222").unwrap());
    // A row put again takes the place of the old one.
    let mut part = back.parts["sled"].clone();
    part.put_row(row(&"1".repeat(64)));
    assert_eq!(part, back.parts["sled"]);
}

#[test]
fn a_lock_that_cannot_be_read_says_so() {
    let e = parse_lock(PART_LOCK, "format = \n").unwrap_err();
    assert_eq!((e[0].code.as_str(), e[0].line), ("RW-E001", Some(1)));
    assert!(e[0].hint.as_deref().unwrap().contains("history"));
    let newer = parse_lock(PART_LOCK, "format = 99\n").unwrap_err();
    assert!(newer[0].message.contains("99"), "{newer:?}");
    assert!(
        parse_lock(PART_LOCK, "format = 1\n")
            .unwrap()
            .parts
            .is_empty()
    );
}

#[test]
fn a_row_is_current_only_for_exactly_its_inputs() {
    let mut l = lock([("sled", sled())]);
    let now = model(ROCKET, &l).parts["sled"].clone();
    assert_eq!((now.status, &now.row), (PartStatus::Pending, &None));
    let built = now.key.unwrap();
    l.parts.get_mut("sled").unwrap().put_row(row(&built));
    let now = model(ROCKET, &l).parts["sled"].clone();
    assert_eq!(
        now,
        EvalPart {
            status: PartStatus::Current,
            key: Some(built.clone()),
            row: Some(row(&built)),
        }
    );

    // What the part does not read does not matter.
    let other = ROCKET.replace("7 mm", "8 mm");
    assert_eq!(key(&other, &l, "sled"), built);
    // What it reads does: through a parameter, and straight from a feature.
    for changed in [
        ROCKET.replace("2 mm", "3 mm"),
        ROCKET.replace("29 mm", "28 mm"),
        ROCKET.replace("[params.gap]", "[params.gone]"),
    ] {
        let now = model(&changed, &l).parts["sled"].clone();
        assert_eq!((now.status, now.row), (PartStatus::Pending, None));
        assert_ne!(now.key.unwrap(), built);
    }
    // So do the document, its record, and a default.
    for change in [
        |p: &mut LockedPart| p.document = "0".repeat(64),
        |p: &mut LockedPart| p.record = "0".repeat(64),
        |p: &mut LockedPart| drop(p.params.insert("half".into(), length("1 mm"))),
    ] {
        let mut l = l.clone();
        change(l.parts.get_mut("sled").unwrap());
        assert_eq!(model(ROCKET, &l).parts["sled"].status, PartStatus::Pending);
    }
    // The kernel that built it does not: its numbers stay until a person
    // takes others.
    let mut l2 = l.clone();
    let mut other_pin = row(&built);
    other_pin.pin = "v2@def".into();
    l2.parts.get_mut("sled").unwrap().put_row(other_pin);
    assert_eq!(model(ROCKET, &l2).parts["sled"].status, PartStatus::Current);
}

/// What a placed part will do: look its row up at the values it is given.
#[test]
fn an_override_is_its_own_row() {
    let mut l = lock([("sled", sled())]);
    let sources = rocket(ROCKET);
    let look_up = |l: &PartLock, text: &str, length: Option<f64>| {
        let doc = serde_json::to_value(&sources.docs["rocket.rw.toml"]).unwrap();
        let mut doc = doc;
        if text.is_empty() {
            doc["params"]["gap"]["value"] = "3 mm".into();
        }
        let mut scope = Scope::new(&doc);
        let shape = |_: &str| None;
        let overrides: Overrides = length
            .map(|x| {
                (
                    "length".to_string(),
                    Val::new(x, DimKind::Length.dimension()),
                )
            })
            .into_iter()
            .collect();
        Resolver::new(l, &mut scope, &shape).look_up("sled", &overrides)
    };
    let default = look_up(&l, "as it is", None).key.unwrap();
    let longer = look_up(&l, "as it is", Some(0.05)).key.unwrap();
    assert_ne!(default, longer);
    // The default given in so many words is the default.
    assert_eq!(look_up(&l, "as it is", Some(0.02)).key.unwrap(), default);
    // The rocket's `gap` only made the default, which is not used here.
    assert_eq!(look_up(&l, "", Some(0.05)).key.unwrap(), longer);
    l.parts.get_mut("sled").unwrap().put_row(row(&longer));
    assert_eq!(
        look_up(&l, "as it is", Some(0.05)).status,
        PartStatus::Current
    );
    assert_eq!(look_up(&l, "as it is", None).status, PartStatus::Pending);
}

#[test]
fn a_part_follows_the_parts_it_uses() {
    let tool = LockedPart {
        params: [("d".to_string(), length("3 mm"))].into(),
        ..LockedPart::default()
    };
    let plate = LockedPart {
        uses: vec!["part:z_tool".into()],
        ..LockedPart::default()
    };
    let l = lock([("plate", plate), ("z_tool", tool), ("alone", sled())]);
    let before = key(ROCKET, &l, "plate");
    assert_eq!(order(&l).ids, ["alone", "z_tool", "plate"]);
    assert_eq!(order(&l).cycle, None);

    let mut changed = l.clone();
    let tool = changed.parts.get_mut("z_tool").unwrap();
    tool.params.insert("d".into(), length("4 mm"));
    assert_ne!(key(ROCKET, &changed, "plate"), before);
    assert_eq!(key(ROCKET, &changed, "alone"), key(ROCKET, &l, "alone"));

    // A tool that is gone is a state of its own, not an endless wait.
    let mut gone = l.clone();
    gone.parts.remove("z_tool");
    assert_ne!(key(ROCKET, &gone, "plate"), before);
}

/// The lock says which file it is, so a key needs no file: the browser has none.
#[test]
fn a_part_follows_the_contents_of_a_body() {
    let with = |uses: String| {
        let plate = LockedPart {
            uses: vec![uses],
            ..LockedPart::default()
        };
        lock([("plate", plate)])
    };
    let of = |uses: String| key(ROCKET, &with(uses), "plate");
    let before = of(uses_body("battery", "aa"));
    assert_eq!(of(uses_body("battery", "aa")), before);
    assert_ne!(of(uses_body("battery", "bb")), before);
    assert_ne!(of(uses_body("pack", "aa")), before);
    assert_ne!(of("part:battery".into()), before);
    let entry = uses_body("battery", "aa");
    assert_eq!(body_used(&entry), Some(("battery", "aa")));
    assert_eq!(body_used("part:battery"), None);
}

#[test]
fn parts_that_use_each_other_have_no_key() {
    let using = |id: &str| LockedPart {
        uses: vec![format!("part:{id}")],
        ..LockedPart::default()
    };
    let l = lock([
        ("a", using("b")),
        ("b", using("a")),
        ("on_top", using("a")),
        ("alone", sled()),
    ]);
    let parts = model(ROCKET, &l).parts;
    for id in ["a", "b", "on_top"] {
        assert_eq!(parts[id].status, PartStatus::Cyclic, "{id}");
        assert_eq!(parts[id].key, None);
    }
    assert_eq!(parts["alone"].status, PartStatus::Pending);
    assert_eq!(order(&l).cycle.unwrap(), ["a", "b", "a"]);
}

#[test]
fn a_part_cut_with_a_component_follows_its_shape() {
    let l = lock([(
        "clamp",
        LockedPart {
            uses: vec!["component:body".into()],
            ..LockedPart::default()
        },
    )]);
    let before = key(ROCKET, &l, "clamp");
    // A hole through its wall is part of its shape; a ring inside it is not.
    let inside = |cut: bool| {
        format!(
            "{ROCKET}\n[c.ring]\ntype = \"centering_ring\"\ncut = {cut}\nattach = {{ to = \"body.fore\" }}\nlength = \"3 mm\"\nod = \"29 mm\"\nid = \"10 mm\"\n"
        )
    };
    assert_eq!(key(&inside(false), &l, "clamp"), before);
    assert_ne!(key(&inside(true), &l, "clamp"), before);
    let named = ROCKET.replace("[c.body]", "[c.body]\nname = \"Airframe\"");
    assert_eq!(key(&named, &l, "clamp"), before);
    for changed in [
        ROCKET.replace("300 mm", "310 mm"),
        // It moves with what it hangs on.
        ROCKET.replace("100 mm", "110 mm"),
        ROCKET.replace("[c.body]", "[c.hull]"),
    ] {
        assert_ne!(key(&changed, &l, "clamp"), before);
    }
}

#[test]
fn unplaced_parts_leave_the_model_hash_alone() {
    let l = lock([("sled", sled())]);
    let with = model(ROCKET, &l);
    let without = eval(&rocket(ROCKET), &EvalOptions::default());
    assert_eq!(with.model_hash, without.model_hash);
    assert_eq!(with.diagnostics, without.diagnostics);
    assert!(
        !serde_json::to_string(&without)
            .unwrap()
            .contains("\"parts\"")
    );
}

#[test]
fn the_build_key_adds_the_pin() {
    let k = build_key("row", "v1@abc");
    assert_eq!(k.len(), 64);
    assert_ne!(k, build_key("row", "v2@abc"));
    assert_ne!(k, build_key("ro", "wv1@abc"));
    // The same kernel with other patches, or with other code of ours around it.
    let ours = ["v1@abc", "v1@abc+0a.1", "v1@abc+0b.1", "v1@abc+0a.2"];
    let keys = ours.map(|pin| build_key("row", pin));
    assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), ours.len());
}

#[test]
fn the_project_revision_moves_with_every_file() {
    let texts = |v: &[(&str, &str)]| -> BTreeMap<String, String> {
        v.iter().map(|(p, t)| ((*p).into(), (*t).into())).collect()
    };
    let a = texts(&[("rocket.rw.toml", "x"), (PART_LOCK, "y")]);
    let before = project_revision(&a, []);
    assert_eq!(before, project_revision(&a.clone(), []));
    let mut seen = vec![before];
    for (sources, library) in [
        (texts(&[("rocket.rw.toml", "x "), (PART_LOCK, "y")]), vec![]),
        (texts(&[("rocket.rw.toml", "x"), (PART_LOCK, "z")]), vec![]),
        (texts(&[("rocket.rw.toml", "x")]), vec![]),
        (texts(&[("rocket.rw.toml", "x"), ("a", "")]), vec![]),
        (a.clone(), vec![("lib/parts/m3.step", "1")]),
        (a.clone(), vec![("lib/parts/m3.step", "2")]),
    ] {
        let r = project_revision(&sources, library);
        assert!(!seen.contains(&r));
        seen.push(r);
    }
}

#[test]
fn the_part_revision_moves_with_the_part_alone() {
    let mut part = sled();
    part.put_row(row(&"1".repeat(64)));
    let rev = |p: &LockedPart| part_revision(p, &p.rows);
    let before = rev(&part);
    let mut other = part.clone();
    other.document = "0".repeat(64);
    assert_ne!(rev(&other), before);
    let mut other = part.clone();
    other.record = "0".repeat(64);
    assert_ne!(rev(&other), before);
    let mut other = part.clone();
    other.rows[0].volume = 2.0;
    assert_ne!(rev(&other), before);
    assert_ne!(part_revision(&part, []), before);
}

#[test]
fn numbers_are_rounded_to_digits() {
    assert_eq!(rounded(0.1 + 0.2, 12), 0.3);
    assert_eq!(rounded(1.0 / 3.0, 3), 0.333);
    assert_eq!(rounded(-1e-30 * 0.0, 12).to_bits(), 0.0f64.to_bits());
    assert_eq!(rounded(-0.0, 12).to_bits(), 0.0f64.to_bits());
}
