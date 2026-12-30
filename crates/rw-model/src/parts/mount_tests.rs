//! Mounts, and the two values of its parent a part can read: where a part
//! comes to be, that it follows what it sits on, and when its place is not
//! known.

use super::placed_tests::{at, codes, filled, made_with, placed};
use super::tests::{ROCKET, lock, model, sled};
use super::*;
use crate::EvaluatedModel;
use crate::types::{EvalComponent, MountStatus, PartFrame, PartPose, PartStatus};

/// The body of [`ROCKET`]: from 100 mm to 400 mm, with a bore of 29 mm.
const FORE: f64 = 0.1;
const AFT: f64 = 0.4;
const BORE_R: f64 = 0.0145;

/// A part 150 mm long, 58 mm wide, from 13 mm below its axis to 20 mm above.
fn part(id: &str, attach: &str, mount: &str) -> String {
    format!(
        "\n[c.{id}]\ntype = \"part\"\ndocument = \"{id}\"\nmass = \"5 g\"\nattach = {{ {attach} }}\nmount = {{ {mount} }}\n"
    )
}

fn block() -> LockedPart {
    LockedPart {
        uses: Vec::new(),
        ..sled()
    }
}

/// The rocket with one mounted part, built.
fn one(attach: &str, mount: &str) -> EvaluatedModel {
    let text = format!("{ROCKET}{}", part("strip", attach, mount));
    model(&text, &filled(&text, lock([("strip", block())]), 0.15))
}

/// Where the first copy has the point `p` of the part.
fn point(m: &EvaluatedModel, id: &str, p: [f64; 3]) -> [f64; 3] {
    copy(at(m, id), placed(m, id).pose(at(m, id).x_fore), 0, p)
}

/// `p` moved by `pose`, then to the copy `n`, as `rw-geom` does it.
fn copy(c: &EvalComponent, pose: PartPose, n: usize, p: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = pose.apply(p);
    let i = &c.instances[n];
    let (s, k) = (c.roll + i.roll).sin_cos();
    let y = y + c.radial;
    let q = [x, k * y - s * z, s * y + k * z];
    [0, 1, 2].map(|a| q[a] + i.offset[a])
}

#[track_caller]
fn near(got: [f64; 3], want: [f64; 3]) {
    let far = (0..3).any(|i| (got[i] - want[i]).abs() > 1e-9);
    assert!(!far, "{got:?}, not {want:?}");
}

const O: [f64; 3] = [0.0; 3];
const Z: [f64; 3] = [0.0, 0.0, 0.01];
const MID: &str = "to = \"body.mid\", at = \"mid\"";

#[test]
fn an_empty_mount_leaves_a_part_where_attach_puts_it() {
    for attach in [
        MID,
        "to = \"body.aft\", at = \"aft\", offset = \"-5 mm\"",
        "to = \"body.inner\", offset = \"20 mm\", spin = \"30 deg\"",
    ] {
        let with = one(attach, "");
        assert_eq!(codes(&with), [], "{attach}");
        let text = format!("{ROCKET}{}", part("strip", attach, "")).replace("mount = {  }\n", "");
        let l = filled(&text, lock([("strip", block())]), 0.15);
        let without = model(&text, &l);
        assert_eq!(placed(&without, "strip").mount, None);
        let (a, b) = (at(&with, "strip"), at(&without, "strip"));
        assert!((a.x_fore - b.x_fore).abs() < 1e-12, "{attach}");
        assert!((a.x_aft - b.x_aft).abs() < 1e-12, "{attach}");
        if attach.contains("inner") {
            // On the bore it lies on the wall, and `attach` has it on the axis.
            continue;
        }
        near(point(&with, "strip", Z), point(&without, "strip", Z));
        assert_eq!(a.anchors.len(), b.anchors.len());
        for (a, b) in a.anchors.iter().zip(&b.anchors) {
            assert!((a.x - b.x).abs() < 1e-12, "{a:?} {b:?}");
        }
    }
}

#[test]
fn a_part_lies_on_the_surface_it_is_mounted_on() {
    // Its own z points to the middle of the tube, from the wall.
    let m = one(MID, "on = \"body.bore\"");
    assert_eq!(codes(&m), []);
    // `attach.at` still says which point of the part: its middle.
    near(point(&m, "strip", [0.075, 0.0, 0.0]), [FORE, BORE_R, 0.0]);
    near(
        point(&m, "strip", [0.075, 0.0, 0.01]),
        [FORE, BORE_R - 0.01, 0.0],
    );
    let m = one(
        MID,
        "on = \"body.outer\", offset = { x = \"= parent.length / 2\", z = \"1 mm\" }",
    );
    assert_eq!(codes(&m), []);
    near(
        point(&m, "strip", [0.075, 0.0, 0.01]),
        [0.25, 0.015 + 0.011, 0.0],
    );
    // Where it is on the axis is told from its box as it lies.
    let c = at(&m, "strip");
    assert!((c.x_fore - 0.175).abs() < 1e-12 && (c.x_aft - 0.325).abs() < 1e-12);
    assert_eq!((c.radial, c.roll), (0.0, 0.0));
    // With no `on`, the anchor `attach` names is what it lies on.
    let same = one(
        "to = \"body.outer\", at = \"mid\", offset = \"150 mm\"",
        "offset = { z = \"1 mm\" }",
    );
    near(
        point(&same, "strip", [0.075, 0.0, 0.01]),
        point(&m, "strip", [0.075, 0.0, 0.01]),
    );
}

#[test]
fn turn_and_flip_are_about_the_frame() {
    let on = "on = \"body.outer\"";
    let at_fore = "to = \"body.fore\", at = \"fore\"";
    let m = one(at_fore, &format!("{on}, turn = \"90 deg\""));
    // x of the part goes across the tube, round the outward normal, and the
    // part is as long as it is wide.
    near(point(&m, "strip", O), [FORE, 0.015, 0.0]);
    near(point(&m, "strip", [0.01, 0.0, 0.0]), [FORE, 0.015, -0.01]);
    near(point(&m, "strip", Z), [FORE, 0.025, 0.0]);
    let c = at(&m, "strip");
    assert!((c.x_aft - c.x_fore - 0.058).abs() < 1e-12, "{c:?}");
    assert!((c.x_fore - (FORE - 0.029)).abs() < 1e-12);
    let cg = c.anchors.iter().find(|a| a.name == "cg").unwrap();
    assert!((cg.x - FORE).abs() < 1e-12, "{cg:?}");

    let m = one(
        at_fore,
        &format!("{on}, flip = true, offset = {{ z = \"2 mm\" }}"),
    );
    near(point(&m, "strip", [0.01, 0.0, 0.01]), [0.11, 0.007, 0.0]);
    // A roll and the copies turn all of it about the rocket.
    let text = format!(
        "{ROCKET}{}instances = {{ count = 4, pattern = \"radial\" }}\n",
        part("strip", &format!("{at_fore}, spin = \"90 deg\""), on)
    );
    let m = model(&text, &filled(&text, lock([("strip", block())]), 0.15));
    let c = at(&m, "strip");
    let pose = placed(&m, "strip").pose(c.x_fore);
    for (n, want) in [[0.0, 0.025], [-0.025, 0.0], [0.0, -0.025], [0.025, 0.0]]
        .into_iter()
        .enumerate()
    {
        near(copy(c, pose, n, Z), [FORE, want[0], want[1]]);
    }
}

/// A carrier on the axis with a mate frame 8 mm above it, looking up.
fn carried(mount: &str) -> String {
    format!(
        "{ROCKET}{}{}",
        part("carrier", MID, "").replace("mount = {  }\n", ""),
        part("strip", "to = \"body.fore\"", mount)
    )
}

fn with_frame(text: &str, x: f64) -> PartLock {
    let mut l = filled(text, lock([("carrier", block()), ("strip", block())]), 0.15);
    for r in &mut l.parts.get_mut("carrier").unwrap().rows {
        let frame = PartFrame {
            origin: [x, 0.0, 0.008],
            x: [1.0, 0.0, 0.0],
            z: [0.0, 0.0, 1.0],
        };
        r.frames = [("f7".to_owned(), frame)].into();
    }
    l
}

#[test]
fn a_part_follows_the_mate_frame_it_is_mounted_on() {
    let text = carried("on = \"carrier.f7\", frame = \"f9\", flip = true");
    let mut l = with_frame(&text, 0.02);
    // The strip's own frame is on its underside, looking down.
    let r = &mut l.parts.get_mut("strip").unwrap().rows[0];
    r.frames.get_mut("f9").unwrap().origin = [0.03, 0.0, -0.004];
    r.frames.get_mut("f9").unwrap().z = [0.0, 0.0, -1.0];
    let m = model(&text, &l);
    assert_eq!(codes(&m), []);
    // The carrier starts at 175 mm.
    near(point(&m, "strip", [0.03, 0.0, -0.004]), [0.195, 0.0, 0.008]);
    near(point(&m, "strip", [0.03, 0.0, 0.006]), [0.195, 0.0, 0.018]);
    near(
        point(&m, "strip", [0.04, 0.001, -0.004]),
        [0.205, 0.001, 0.008],
    );

    // The same part with its frame somewhere else.
    let r = &mut l.parts.get_mut("carrier").unwrap().rows[0];
    r.frames.get_mut("f7").unwrap().origin[0] = 0.05;
    let moved = model(&text, &l);
    near(
        point(&moved, "strip", [0.03, 0.0, -0.004]),
        [0.225, 0.0, 0.008],
    );
    assert_ne!(moved.model_hash, m.model_hash);
    // A carrier that is turned takes the strip along.
    let turned = text.replacen(MID, &format!("{MID}, spin = \"90 deg\""), 1);
    let m = model(&turned, &l);
    near(
        point(&m, "strip", [0.03, 0.0, -0.004]),
        [0.225, -0.008, 0.0],
    );
}

#[test]
fn a_part_on_one_that_is_not_built_waits_for_it() {
    let text = carried("on = \"carrier.f7\"");
    let mut l = with_frame(&text, 0.02);
    assert_eq!(
        placed(&model(&text, &l), "strip")
            .mount
            .as_ref()
            .unwrap()
            .status,
        MountStatus::Current
    );
    l.parts.get_mut("carrier").unwrap().rows.clear();
    let m = model(&text, &l);
    assert_eq!(codes(&m), []);
    let mount = placed(&m, "strip").mount.as_ref().unwrap();
    assert_eq!((mount.status, mount.pose), (MountStatus::Pending, None));
    assert_eq!((mount.on.as_str(), mount.at.as_str()), ("carrier", "f7"));
    assert_eq!(placed(&m, "strip").status, PartStatus::Current);
    // It is where `attach` has it meanwhile.
    assert!((at(&m, "strip").x_aft - FORE).abs() < 1e-12);
}

fn face(name: &str) -> String {
    format!("on = {{ component = \"body\", face = \"{name}\", label = \"end\" }}")
}

/// The lock with the face each mount of `text` waits for, 5 mm off the axis of
/// the aft end.
fn measured(text: &str, mut l: PartLock) -> PartLock {
    for u in Rocket::new(super::tests::rocket(text), &model(text, &l)).faces() {
        l.put_face(LockedFace {
            component: u.component,
            face: u.face,
            key: u.key,
            pin: "v1@abc".into(),
            frame: PartFrame {
                origin: [0.3, 0.005, 0.0],
                x: [0.0, 1.0, 0.0],
                z: [1.0, 0.0, 0.0],
            },
        });
    }
    l
}

#[test]
fn a_part_on_a_named_face_waits_whenever_the_solid_changes() {
    let text = format!("{ROCKET}{}", part("strip", MID, &face("s1/2")));
    let l = filled(&text, lock([("strip", block())]), 0.15);
    let status = |m: &EvaluatedModel| placed(m, "strip").mount.as_ref().unwrap().status;
    let m = model(&text, &l);
    assert_eq!((codes(&m), status(&m)), (vec![], MountStatus::Pending));
    let l = measured(&text, l);
    assert_eq!(l.faces.len(), 1);
    let m = model(&text, &l);
    assert_eq!(status(&m), MountStatus::Current);
    // z of the part along the rocket, x of the part away from the axis.
    let middle = [0.075, 0.0, 0.0];
    near(point(&m, "strip", middle), [AFT, 0.005, 0.0]);
    near(point(&m, "strip", [0.075, 0.0, 0.01]), [0.41, 0.005, 0.0]);
    near(point(&m, "strip", [0.085, 0.0, 0.0]), [AFT, 0.015, 0.0]);

    // The lock says it as a file too.
    let text_of = l.to_text();
    let back = crate::source::parse_lock(crate::source::PART_LOCK, &text_of).unwrap();
    assert_eq!((back.to_text(), &back), (text_of.clone(), &l));
    assert!(text_of.contains("\n[[faces]]\ncomponent = \"body\"\nface = \"s1/2\"\n"));

    // Another solid under the same name: not there any more.
    let hole = "\n[c.hole]\ntype = \"launch_lug\"\ncut = true\nlength = \"5 mm\"\nod = \"4 mm\"\nid = \"3 mm\"\nattach = { to = \"body.fore\", at = \"fore\" }\n";
    for other in [
        text.replace("29 mm", "28 mm"),
        text.replace("300 mm", "310 mm"),
        format!("{text}{hole}"),
    ] {
        let m = model(&other, &l);
        assert_eq!(status(&m), MountStatus::Pending, "{other}");
        assert_eq!(placed(&m, "strip").mounted(), None);
        // Measured again it is back.
        let m = model(&other, &measured(&other, l.clone()));
        assert_eq!(status(&m), MountStatus::Current);
    }
    // The same solid further aft: the face goes along.
    let m = model(&text.replace("100 mm", "120 mm"), &l);
    assert_eq!(status(&m), MountStatus::Current);
    near(point(&m, "strip", middle), [AFT + 0.02, 0.005, 0.0]);
}

#[test]
fn a_mount_that_cannot_be_followed_says_what_it_can_use() {
    let refused = |attach: &str, mount: &str, field: &str, word: &str| {
        let m = one(attach, mount);
        let want = format!("/c/strip/mount{field}");
        assert_eq!(codes(&m), [("RW-E083", want.as_str())], "{mount}");
        let d = &m.diagnostics[0];
        let said = format!("{} {}", d.message, d.hint.as_ref().unwrap());
        assert!(said.contains(word), "{mount}: {said}");
        let p = placed(&m, "strip").mount.as_ref().unwrap();
        assert_eq!((p.status, p.pose), (MountStatus::Invalid, None));
    };
    let bare = "to = \"body.fore\"";
    refused(bare, "frame = \"f8\"", "/frame", "`f9`");
    refused(bare, "on = \"nobody.mid\"", "/on", "`nobody`");
    refused(bare, "on = \"body.inside\"", "/on", "`bore`, `outer`");
    refused(bare, "on = \"nose.bore\"", "/on", "`axis`");
    refused(bare, "on = \"strip.f9\"", "/on", "itself");
    refused(MID, "frame = \"f9\"", "", "attach.at");
    refused(
        "to = \"body.fore\", radial = \"5 mm\"",
        "",
        "",
        "mount.offset",
    );
    let text = carried("on = { component = \"carrier\", face = \"top\" }");
    let m = model(&text, &with_frame(&text, 0.0));
    assert_eq!(codes(&m), [("RW-E083", "/c/strip/mount/on")]);
}

#[test]
fn two_parts_mounted_on_one_another_have_no_place() {
    let text = format!(
        "{ROCKET}{}{}",
        part("carrier", MID, "on = \"strip.mid\""),
        part("strip", MID, "on = \"carrier.mid\"")
    );
    let m = model(&text, &with_frame(&text, 0.0));
    assert_eq!(
        codes(&m),
        [
            ("RW-E083", "/c/carrier/mount/on"),
            ("RW-E083", "/c/strip/mount/on")
        ]
    );
    assert_eq!(m.components.len(), 4, "both are still there");
}

/// `plug` is made with a ring that hangs on the strip, and the strip is
/// mounted on the carrier: its key has to see where all of that puts the ring,
/// and what has to be built first.
#[test]
fn what_a_part_is_made_with_may_hang_on_a_mounted_one() {
    let ring = "\n[c.ring]\ntype = \"centering_ring\"\nlength = \"3 mm\"\nod = \"29 mm\"\nid = \"9 mm\"\nattach = { to = \"strip.aft\", at = \"fore\" }\n";
    let text = format!(
        "{}{ring}{}",
        carried("on = \"carrier.f7\""),
        part("a_plug", "to = \"body.fore\"", "")
    );
    let mut l = with_frame(&text, 0.02);
    l.parts.insert("a_plug".into(), made_with("component:ring"));
    let m = model(&text, &l);
    assert_eq!(codes(&m), []);
    assert!((at(&m, "ring").x_fore - (0.195 + 0.15)).abs() < 1e-12);
    let key = placed(&m, "a_plug").key.clone();
    assert_eq!(key, m.parts["a_plug"].key);
    let r = Rocket::new(super::tests::rocket(&text), &m);
    let needs = r.needs(&l, &PartUse::plain("a_plug"));
    assert_eq!(needs, ["carrier".to_owned(), "strip".to_owned()].into());
    let row = &mut l.parts.get_mut("carrier").unwrap().rows[0];
    row.frames.get_mut("f7").unwrap().origin[0] = 0.03;
    assert_ne!(placed(&model(&text, &l), "a_plug").key, key);
    // And one that is cut with the mounted part itself.
    let direct = text.clone();
    l.parts
        .insert("a_plug".into(), made_with("component:strip"));
    let one = placed(&model(&direct, &l), "a_plug").key.clone();
    let turned = direct.replace(
        "on = \"carrier.f7\"",
        "on = \"carrier.f7\", turn = \"5 deg\"",
    );
    let two = model(&turned, &l);
    assert_ne!(placed(&two, "a_plug").key, one);
    assert_eq!(placed(&two, "a_plug").key, two.parts["a_plug"].key);
}

/// In a cluster, the part is in every tube, on what is in that tube.
#[test]
fn a_mounted_part_is_copied_with_the_tube_it_is_in() {
    let tubes = "\n[c.mmt]\ntype = \"inner_tube\"\nlength = \"80 mm\"\nod = \"10 mm\"\nid = \"8 mm\"\nattach = { to = \"body.fore\", at = \"fore\" }\ninstances = { count = 2, pattern = \"cluster\", scale = \"12 mm\", start = \"90 deg\" }\n";
    let text = format!(
        "{ROCKET}{tubes}{}",
        part("strip", "to = \"mmt.inner\", at = \"fore\"", "")
    );
    let m = model(&text, &filled(&text, lock([("strip", block())]), 0.15));
    assert_eq!(codes(&m), []);
    let (tube, c) = (at(&m, "mmt"), at(&m, "strip"));
    assert_eq!(c.instances.len(), 2);
    let pose = placed(&m, "strip").pose(c.x_fore);
    for n in 0..2 {
        let on_wall = copy(tube, PartPose::moved(O), n, [FORE, 0.004, 0.0]);
        near(copy(c, pose, n, O), on_wall);
        let in_middle = copy(tube, PartPose::moved(O), n, [FORE, 0.0, 0.0]);
        near(copy(c, pose, n, [0.0, 0.0, 0.004]), in_middle);
    }
}

#[test]
fn a_value_reads_the_tube_the_part_is_in() {
    let with = |rocket: &str, length: &str| {
        let text = format!(
            "{rocket}{}params = {{ length = \"{length}\" }}\n",
            part("strip", MID, "")
        );
        let m = model(&text, &lock([("strip", block())]));
        let value = (placed(&m, "strip").params.get("length")).map(|p| p.value);
        let said = m.diagnostics.iter().map(|d| {
            let hint = d.hint.clone().unwrap_or_default();
            format!("{} {} {hint}", d.code, d.message)
        });
        (value, said.collect::<Vec<_>>().join("\n"), m)
    };
    let (v, said, m) = with(ROCKET, "= parent.length - 20 mm");
    assert_eq!(said, "");
    assert!((v.unwrap() - 0.28).abs() < 1e-15);
    let longer = with(
        &ROCKET.replace("300 mm", "320 mm"),
        "= parent.length - 20 mm",
    );
    assert!((longer.0.unwrap() - 0.3).abs() < 1e-15);
    assert_ne!(placed(&m, "strip").key, placed(&longer.2, "strip").key);

    let bore = |rocket: &str| with(rocket, "= parent.bore");
    let mm = |v: Option<f64>| (v.unwrap() * 1e6).round() / 1e3;
    assert_eq!(mm(bore(ROCKET).0), 29.0);
    // The wall is given, or nothing is and it is as wide as the tube.
    assert_eq!(
        mm(bore(&ROCKET.replace("id = \"29 mm\"", "thickness = \"2 mm\"")).0),
        26.0
    );
    assert_eq!(mm(bore(&ROCKET.replace("id = \"29 mm\"", "")).0), 30.0);
    // Both say what the evaluated tube does.
    let tail = "\n[c.tail]\ntype = \"transition\"\nshape = \"conical\"\nattach = { to = \"body.aft\" }\nlength = \"50 mm\"\nfore_od = \"30 mm\"\naft_od = \"20 mm\"\nthickness = \"1 mm\"\n";
    let text = format!(
        "{ROCKET}{tail}{}params = {{ length = \"= parent.bore\" }}\n",
        part("strip", "to = \"tail.inner\"", "")
    );
    let m = model(&text, &lock([("strip", block())]));
    assert_eq!(mm(Some(placed(&m, "strip").params["length"].value)), 18.0);

    for (value, word) in [
        ("= parent.od", "c.body.<field>"),
        ("= parent.length * 2 kg", "RW-E043"),
        ("= parent", "is not a ref"),
        ("= parent.length.x", "is not a ref"),
    ] {
        let (v, said, _) = with(ROCKET, value);
        assert_eq!(v, None, "{value}");
        assert!(said.contains(word), "{value}: {said}");
    }
    let text = format!(
        "{ROCKET}{}params = {{ length = \"= parent.bore\" }}\n",
        part("strip", "to = \"nose.base\", at = \"aft\"", "")
    );
    let m = model(&text, &lock([("strip", block())]));
    assert!(
        m.diagnostics[0].message.contains("solid"),
        "{:?}",
        m.diagnostics
    );
}

/// A value other things read is the same from there, and nothing but a part's
/// component has a parent to ask.
#[test]
fn only_a_part_reads_its_parent() {
    let text = format!(
        "{ROCKET}{}params = {{ length = \"= parent.length\" }}\n[params.p]\nvalue = \"= c.strip.params.length / 2\"\n",
        part("strip", MID, "")
    );
    let m = model(&text, &lock([("strip", block())]));
    assert_eq!(codes(&m), []);
    assert_eq!(m.params["p"].value, 0.15);
    for (from, to, path) in [
        (
            "value = \"7 mm\"",
            "value = \"= parent.length\"",
            "/params/other/value",
        ),
        (
            "od = \"30 mm\"\nid",
            "od = \"= parent.bore\"\nid",
            "/c/body/od",
        ),
    ] {
        let m = model(&ROCKET.replacen(from, to, 1), &PartLock::default());
        let d = &m.diagnostics[0];
        assert_eq!(
            (d.code.as_str(), d.path.as_deref()),
            ("RW-E041", Some(path))
        );
        assert!(d.hint.as_ref().unwrap().contains("custom part"), "{d:?}");
    }
    // A tube whose length is the part's, whose length is the tube's.
    let circle = text.replacen(
        "length = \"300 mm\"",
        "length = \"= c.strip.params.length\"",
        1,
    );
    let m = model(&circle, &lock([("strip", block())]));
    assert!(
        codes(&m).iter().any(|c| c.0 == "RW-E042"),
        "{:?}",
        codes(&m)
    );
}

#[test]
fn a_quarter_turn_is_one() {
    // What a model says does not hang on the platform's sine.
    let m = one("to = \"body.fore\", at = \"fore\"", "turn = \"90 deg\"");
    let pose = placed(&m, "strip").mounted().unwrap();
    assert_eq!(
        pose.turn,
        [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]
    );
}
