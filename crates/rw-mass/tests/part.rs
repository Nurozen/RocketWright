//! Custom parts against closed forms: a block and an L-bracket whose numbers
//! are worked out here by hand, once with a material, once with a stated mass,
//! turned, moved and copied.

mod common;

use std::f64::consts::{FRAC_PI_2, FRAC_PI_6};

use common::{assert_close, build, comp, model};
use rw_mass::RigidBody;
use rw_mass::component::component_body;
use rw_model::EvaluatedModel;
use serde_json::{Value, json};

const RHO: f64 = 1240.0;

/// A box of corners `min` and `max`: volume, centre and the tensor about the
/// centre for 1 kg/m^3.
struct Block {
    min: [f64; 3],
    max: [f64; 3],
}

impl Block {
    fn size(&self) -> [f64; 3] {
        [0, 1, 2].map(|k| self.max[k] - self.min[k])
    }
    fn volume(&self) -> f64 {
        self.size().iter().product()
    }
    fn center(&self) -> [f64; 3] {
        [0, 1, 2].map(|k| 0.5 * (self.max[k] + self.min[k]))
    }
    /// xx, yy, zz about the block's own centre.
    fn inertia(&self) -> [f64; 3] {
        let [a, b, c] = self.size().map(|s| s * s * self.volume() / 12.0);
        [b + c, a + c, a + b]
    }
}

fn part(solid: Value, more: Value) -> Value {
    let mut shape = json!({
        "type": "part", "document": "strip", "status": "current", "key": "k", "solid": solid
    });
    for (k, v) in more.as_object().unwrap() {
        shape[k] = v.clone();
    }
    shape
}

fn solid(volume: f64, center: [f64; 3], inertia: [f64; 6], b: &Block) -> Value {
    json!({
        "bodies": 1, "volume": volume, "area": 0.01, "center": center,
        "inertia": inertia, "min": b.min, "max": b.max
    })
}

fn strip() -> Block {
    Block {
        // Not at the origin, and not on the axis: a rail along a wall.
        min: [0.01, 0.02, -0.004],
        max: [0.13, 0.026, 0.004],
    }
}

fn strip_solid() -> Value {
    let b = strip();
    let [xx, yy, zz] = b.inertia();
    solid(b.volume(), b.center(), [xx, yy, zz, 0.0, 0.0, 0.0], &b)
}

fn placed(shape: Value, edit: impl FnOnce(&mut Value)) -> EvaluatedModel {
    let mut p = comp("rail", Some("body"), 0.5, 0.62, shape);
    p["containment"] = json!("inner");
    p["aero"] = json!(false);
    edit(&mut p);
    model(
        vec![
            comp(
                "body",
                None,
                0.0,
                1.0,
                json!({"type": "body_tube", "length": 1.0, "od": 0.1, "id": 0.098}),
            ),
            p,
        ],
        RHO,
    )
}

fn body_of(m: &EvaluatedModel) -> RigidBody {
    let (g, _) = build(m);
    let c = &m.components[1];
    component_body(c, &g.components[1], m, Default::default())
}

/// Mass, centre and the tensor's six terms, against what they should be.
#[track_caller]
fn assert_body(m: &EvaluatedModel, mass: f64, cg: [f64; 3], inertia: [[f64; 3]; 3]) {
    let b = body_of(m);
    assert_close("mass", b.mass, mass, 1e-12);
    let scale = inertia[0][0].abs().max(inertia[1][1].abs());
    for i in 0..3 {
        assert!((b.cg[i] - cg[i]).abs() < 1e-12, "cg {:?} {cg:?}", b.cg);
        for k in 0..3 {
            assert!(
                (b.inertia[i][k] - inertia[i][k]).abs() <= 1e-9 * scale,
                "inertia {:?}\nwant {inertia:?}",
                b.inertia
            );
        }
    }
}

#[test]
fn a_block_weighs_what_its_volume_does() {
    let b = strip();
    let mass = RHO * 0.12 * 0.006 * 0.008;
    // Its fore end is at 0.5 m, so its middle is 60 mm further aft.
    let cg = [0.56, 0.023, 0.0];
    let [xx, yy, zz] = b.inertia().map(|i| i * RHO);
    let want = [[xx, 0.0, 0.0], [0.0, yy, 0.0], [0.0, 0.0, zz]];
    let m = placed(part(strip_solid(), json!({})), |_| {});
    assert_body(&m, mass, cg, want);

    // The rocket has it once more than the tube alone.
    let (_, with) = build(&m);
    let mut alone = m.clone();
    alone.components.pop();
    let (_, without) = build(&alone);
    let dry = |mm: &rw_mass::MassModel| mm.at(0.0).mass;
    assert_close("rocket", dry(&with) - dry(&without), mass, 1e-10);
}

#[test]
fn a_stated_mass_is_spread_through_the_shape() {
    let b = strip();
    let k = 0.05 / b.volume();
    let [xx, yy, zz] = b.inertia().map(|i| i * k);
    let m = placed(part(strip_solid(), json!({ "mass": 0.05 })), |p| {
        p.as_object_mut().unwrap().remove("material");
    });
    assert_body(
        &m,
        0.05,
        [0.56, 0.023, 0.0],
        [[xx, 0.0, 0.0], [0.0, yy, 0.0], [0.0, 0.0, zz]],
    );
}

#[test]
fn the_stated_mass_is_that_of_one_copy() {
    // Two rails facing each other: the centre is on the axis, and each is
    // 23 mm from it (Steiner).
    let b = strip();
    let k = 0.05 / b.volume();
    let [xx, yy, zz] = b.inertia().map(|i| i * k);
    let d2 = 0.023 * 0.023;
    let m = placed(part(strip_solid(), json!({ "mass": 0.05 })), |p| {
        p["instances"] = json!([
            { "index": 0, "offset": [0.0, 0.0, 0.0], "roll": 0.0 },
            { "index": 1, "offset": [0.0, 0.0, 0.0], "roll": 2.0 * FRAC_PI_2 }
        ]);
    });
    let want = [
        [2.0 * (xx + 0.05 * d2), 0.0, 0.0],
        [0.0, 2.0 * yy, 0.0],
        [0.0, 0.0, 2.0 * (zz + 0.05 * d2)],
    ];
    assert_body(&m, 0.1, [0.56, 0.0, 0.0], want);

    // One behind the other, 0.2 m apart.
    let m = placed(part(strip_solid(), json!({ "mass": 0.05 })), |p| {
        p["instances"] = json!([
            { "index": 0, "offset": [0.0, 0.0, 0.0], "roll": 0.0 },
            { "index": 1, "offset": [0.2, 0.0, 0.0], "roll": 0.0 }
        ]);
    });
    let along = 2.0 * 0.05 * 0.1 * 0.1;
    let want = [
        [2.0 * xx, 0.0, 0.0],
        [0.0, 2.0 * yy + along, 0.0],
        [0.0, 0.0, 2.0 * zz + along],
    ];
    assert_body(&m, 0.1, [0.66, 0.023, 0.0], want);
}

/// An L of two blocks, whose tensor has a product term, turned a quarter and
/// moved out from the axis: the placement of a part on the outside of a tube.
#[test]
fn a_bracket_turns_with_its_product_of_inertia() {
    let foot = Block {
        min: [0.0, 0.0, 0.0],
        max: [0.04, 0.004, 0.01],
    };
    let wall = Block {
        min: [0.0, 0.004, 0.0],
        max: [0.004, 0.03, 0.01],
    };
    let volume = foot.volume() + wall.volume();
    let center = [0, 1, 2]
        .map(|k| (foot.volume() * foot.center()[k] + wall.volume() * wall.center()[k]) / volume);
    let mut t = [[0.0; 3]; 3];
    for b in [&foot, &wall] {
        let d = [0, 1, 2].map(|k| b.center()[k] - center[k]);
        let sq: f64 = d.iter().map(|x| x * x).sum();
        for i in 0..3 {
            t[i][i] += b.inertia()[i] + b.volume() * sq;
            for k in 0..3 {
                t[i][k] -= b.volume() * d[i] * d[k];
            }
        }
    }
    assert!(t[0][1].abs() > 0.1 * t[0][0], "{t:?}");
    let hull = Block {
        min: [0.0; 3],
        max: [0.04, 0.03, 0.01],
    };
    let six = [t[0][0], t[1][1], t[2][2], t[0][1], t[0][2], t[1][2]];
    let shape = || part(solid(volume, center, six, &hull), json!({}));
    let m = placed(shape(), |p| {
        p["radial"] = json!(0.05);
        p["roll"] = json!(FRAC_PI_2);
    });
    // A quarter turn about X takes y to z and z to -y.
    let turn = |v: [f64; 3]| [v[0], -v[2], v[1]];
    let mut want = [[0.0; 3]; 3];
    let at = [0, 1, 2].map(|k: usize| {
        let mut e = [0.0; 3];
        e[k] = 1.0;
        turn(e)
    });
    for i in 0..3 {
        for k in 0..3 {
            for a in 0..3 {
                for b in 0..3 {
                    want[i][k] += RHO * at[a][i] * t[a][b] * at[b][k];
                }
            }
        }
    }
    let c = turn([center[0], center[1] + 0.05, center[2]]);
    assert_body(&m, RHO * volume, [0.5 + c[0], c[1], c[2]], want);

    // A third of that turn keeps the axial moment and the distance.
    let m = placed(shape(), |p| p["roll"] = json!(FRAC_PI_6));
    let p = body_of(&m);
    assert_close("ixx", p.inertia[0][0], RHO * t[0][0], 1e-9);
    let r = center[1].hypot(center[2]);
    assert_close("r", p.cg[1].hypot(p.cg[2]), r, 1e-12);
}

#[test]
fn a_part_that_is_not_built_has_only_what_is_stated() {
    let shape = |more: Value| {
        let mut s = part(Value::Null, more);
        s["status"] = json!("pending");
        s
    };
    let m = placed(shape(json!({})), |_| {});
    assert_eq!(body_of(&m).mass, 0.0);
    assert_eq!(build(&m).0.components[1].volume, 0.0);
    let m = placed(shape(json!({ "mass": 0.05 })), |_| {});
    assert_body(&m, 0.05, [0.5, 0.0, 0.0], [[0.0; 3]; 3]);
}

#[test]
fn the_box_is_that_of_every_copy() {
    let m = placed(part(strip_solid(), json!({})), |p| {
        p["instances"] = json!([
            { "index": 0, "offset": [0.0, 0.0, 0.0], "roll": 0.0 },
            { "index": 1, "offset": [0.2, 0.0, 0.0], "roll": FRAC_PI_2 }
        ]);
    });
    let (g, _) = build(&m);
    let c = &g.components[1];
    for (got, want) in [
        (c.bbox.min, [0.5, -0.004, -0.004]),
        (c.bbox.max, [0.82, 0.026, 0.026]),
    ] {
        for k in 0..3 {
            assert!((got[k] - want[k]).abs() < 1e-12, "{:?}", c.bbox);
        }
    }
    assert_close("volume", c.volume, 2.0 * strip().volume(), 1e-12);
    assert_eq!((c.wetted_area, c.planform_area), (0.0, 0.0));
}

fn mounted(turn: Value, at: [f64; 3]) -> Value {
    json!({ "mount": {
        "on": "carrier", "at": "f7", "status": "current", "pose": { "turn": turn, "at": at }
    } })
}

#[test]
fn a_mounted_part_is_turned_whole() {
    // Across the rocket: its length along y, so its moments about x and y
    // change places.
    let b = strip();
    let pose = mounted(json!([[0, -1, 0], [1, 0, 0], [0, 0, 1]]), [0.6, 0.03, 0.0]);
    let m = placed(part(strip_solid(), pose), |_| {});
    let [xx, yy, zz] = b.inertia().map(|i| i * RHO);
    let want = [[yy, 0.0, 0.0], [0.0, xx, 0.0], [0.0, 0.0, zz]];
    assert_body(&m, RHO * b.volume(), [0.577, 0.1, 0.0], want);
    let (g, _) = build(&m);
    let c = &g.components[1];
    for (got, want) in [
        (c.bbox.min, [0.574, 0.04, -0.004]),
        (c.bbox.max, [0.58, 0.16, 0.004]),
    ] {
        for k in 0..3 {
            assert!((got[k] - want[k]).abs() < 1e-12, "{:?}", c.bbox);
        }
    }

    // A mount that turns it about the rocket is the roll that does.
    let mut six = [xx / RHO, yy / RHO, zz / RHO, 0.0, 0.0, 0.0];
    six[3] = 0.2 * six[0];
    six[5] = 0.1 * six[0];
    let shape = |more: Value| part(solid(b.volume(), b.center(), six, &b), more);
    let rolled = placed(shape(json!({})), |p| {
        p["radial"] = json!(0.05);
        p["roll"] = json!(FRAC_PI_2);
    });
    let pose = mounted(json!([[1, 0, 0], [0, 0, -1], [0, 1, 0]]), [0.49, 0.0, 0.05]);
    let want = body_of(&rolled);
    let m = placed(shape(pose), |_| {});
    assert_body(&m, want.mass, want.cg, want.inertia);
}
