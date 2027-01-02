//! Solids where they sit: how they meet, fit and are covered, and how thin they
//! are. The rocket's lit section stands for all of it: a clear tube, the carrier
//! in it and four strips on the carrier.

use rw_cad::placed::{Placed, Scene, Source, counted_twice};
use rw_cad::typed;
use rw_part::worker::{
    Bore, BoreFit, Meets, Motion, Opening, STAY, SolidAnswer, SolidAsk, ThinWall,
};

use super::examples::{CARRIER, LED, SLED, STRIP};
use super::typed::{component, tube};
use super::*;

fn part(id: &str, text: &str) -> Source {
    Source::part(id, &sound(&parse(text)), None).unwrap()
}

/// A tube about x from 0 to `length`; one with no bore is a rod.
fn round(id: &str, length: f64, inner: f64, outer: f64) -> Source {
    let made = tube(id, 0.0, length, inner, outer);
    Source::component(typed::lower(&component(id, made, &[STAY])))
}

fn at(x: f64, y: f64, z: f64) -> Motion {
    let mut m = STAY;
    (m[0][3], m[1][3], m[2][3]) = (x, y, z);
    m
}

/// Turned about x by quarters, after `m`.
fn quarters(n: usize, m: &Motion) -> Motion {
    let (c, s) = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)][n % 4];
    let turn = [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, 0.0]];
    typed::after(&turn, m)
}

fn seat() -> f64 {
    (19.0f64 * 19.0 - 5.2 * 5.2).sqrt()
}

struct Lit {
    tube: Source,
    carrier: Source,
    strip: Source,
}

impl Lit {
    fn new() -> Lit {
        Lit {
            tube: round("clear", 300.0, 31.5, 33.0),
            carrier: part("carrier", CARRIER),
            strip: part("strip", STRIP),
        }
    }

    /// With the first strip moved along the tube and off its flat, and the whole
    /// of it somewhere else.
    fn scene(&self, slid: f64, lifted: f64, all: &Motion) -> Scene {
        let put =
            |id: &str, s: &Source, m: &Motion| Placed::new(id, s, &typed::after(all, m)).unwrap();
        let mut out = vec![
            put("clear", &self.tube, &STAY),
            put("carrier", &self.carrier, &at(10.0, 0.0, 0.0)),
        ];
        for k in 0..4 {
            let (x, z) = if k == 0 { (slid, lifted) } else { (0.0, 0.0) };
            let on = quarters(k, &at(17.2 + x, 0.0, seat() + z));
            out.push(put(&format!("strip.{}", k + 1), &self.strip, &on));
        }
        Scene::new(out).unwrap()
    }
}

fn meetings(s: &Scene) -> Vec<(String, Meets)> {
    let SolidAnswer::Meetings(m) = s.answer(&SolidAsk::Meetings { pairs: None }).unwrap() else {
        panic!("no meetings")
    };
    m.into_iter().map(|m| (m.solids.join(" "), m.how)).collect()
}

fn openings(s: &Scene, solid: &str, face: Option<&str>) -> Vec<Opening> {
    let ask = SolidAsk::Openings {
        solid: solid.into(),
        face: face.map(str::to_owned),
        reach: 5.0,
    };
    match s.answer(&ask).unwrap() {
        SolidAnswer::Openings(o) => o,
        other => panic!("{other:?}"),
    }
}

fn volume_of(m: &Meets) -> f64 {
    match m {
        Meets::Overlap { volume, .. } => *volume,
        other => panic!("{other:?}"),
    }
}

/// Turned about an axis that is none of the axes, and moved.
fn askew() -> Motion {
    // Rows of 1/9 [1 8 4; 8 1 -4; -4 4 -7] with the last turned about.
    let m = [[1.0, 8.0, -4.0], [8.0, 1.0, 4.0], [4.0, -4.0, -7.0]];
    let t = [120.0, -45.0, 7.5];
    [0, 1, 2].map(|i| [m[i][0] / 9.0, m[i][1] / 9.0, m[i][2] / 9.0, t[i]])
}

#[test]
fn the_lit_section_touches_and_shares_nothing() {
    deep(|| {
        let lit = Lit::new();
        let start = std::time::Instant::now();
        for all in [STAY, askew()] {
            let told = meetings(&lit.scene(0.0, 0.0, &all));
            assert_eq!(told.len(), 15);
            for (pair, how) in told {
                let on = pair.starts_with("carrier strip");
                let want = if on { Meets::Contact } else { Meets::Apart };
                assert_eq!(how, want, "{pair}");
            }
        }
        println!("30 pairs in {:.1} s", start.elapsed().as_secs_f64());

        // The first strip 0.2 mm into its flat, along the whole of it.
        for all in [STAY, askew()] {
            let told = meetings(&lit.scene(0.0, -0.2, &all));
            let sunk: Vec<_> = told
                .iter()
                .filter(|(_, how)| matches!(how, Meets::Overlap { .. }))
                .collect();
            assert_eq!(sunk.len(), 1, "{told:?}");
            assert_eq!(sunk[0].0, "carrier strip.1");
            let v = volume_of(&sunk[0].1);
            println!("sunk by 0.2 mm: {v:.6} mm3");
            // Less where a wire hole is under it.
            let hole = std::f64::consts::PI * 9.0 * 0.2;
            assert!((v - (10.0 * 265.6 * 0.2 - hole)).abs() < 1e-3, "{v}");
        }
        assert!(!told_overlap(&meetings(&lit.scene(0.0, 0.05, &STAY))));
    });
}

fn told_overlap(all: &[(String, Meets)]) -> bool {
    all.iter().any(|(_, h)| matches!(h, Meets::Overlap { .. }))
}

#[test]
fn a_ring_too_wide_for_its_tube_shares_its_rim() {
    deep(|| {
        let bore = round("bt", 200.0, 31.5, 33.0);
        let meets = |outer: f64, x: f64| {
            let ring = round("ring", 5.0, 10.0, outer);
            let s = Scene::new(vec![
                Placed::new("bt", &bore, &STAY).unwrap(),
                Placed::new("ring", &ring, &at(x, 0.0, 0.0)).unwrap(),
            ]);
            meetings(&s.unwrap()).remove(0).1
        };
        assert_eq!(meets(31.4, 50.0), Meets::Apart);
        assert_eq!(meets(31.5, 50.0), Meets::Contact);
        // Against the tube's end.
        assert_eq!(meets(32.0, -5.0), Meets::Contact);
        let v = volume_of(&meets(31.7, 50.0));
        let want = std::f64::consts::PI * 5.0 * (31.7f64.powi(2) - 31.5f64.powi(2));
        println!("0.2 mm too wide: {v:.6} mm3, closed form {want:.6}");
        assert!((v - want).abs() < 1e-6 * want);

        // Wholly inside the wall no face is near another.
        let pin = round("pin", 1.0, 0.0, 0.4);
        let s = Scene::new(vec![
            Placed::new("bt", &bore, &STAY).unwrap(),
            Placed::new("pin", &pin, &at(80.0, 32.25, 0.0)).unwrap(),
        ]);
        let v = volume_of(&meetings(&s.unwrap())[0].1);
        assert!((v - std::f64::consts::PI * 0.16).abs() < 1e-9, "{v}");
    });
}

fn fit(s: &Scene, solid: &str, bore: Bore) -> BoreFit {
    let ask = SolidAsk::BoreFit {
        solid: solid.into(),
        bore,
    };
    match s.answer(&ask).unwrap() {
        SolidAnswer::Fit(f) => f,
        other => panic!("{other:?}"),
    }
}

fn bore(from: f64, to: f64, radius: f64, all: &Motion) -> Bore {
    Bore {
        from: typed::moved(all, [from, 0.0, 0.0]),
        to: typed::moved(all, [to, 0.0, 0.0]),
        radius,
    }
}

#[test]
fn how_a_part_fits_in_a_bore() {
    deep(|| {
        let sled = part("sled", SLED);
        // The lower corners of the plate are farthest out.
        let far = (29.0f64 * 29.0 + 9.0).sqrt();
        for all in [STAY, askew()] {
            let s = Scene::new(vec![Placed::new("sled", &sled, &all).unwrap()]).unwrap();
            for (from, to, radius) in [
                (-10.0, 160.0, 31.5),
                (0.0, 150.0, 31.5),
                (-10.0, 160.0, 28.0),
                (10.0, 120.0, 31.5),
            ] {
                let f = fit(&s, "sled", bore(from, to, radius, &all));
                println!("bore {from} to {to}, {radius}: {f:?}");
                assert!((f.clearance - (radius - far)).abs() < 1e-7, "{f:?}");
                let want = [f64::max(from, 0.0), f64::max(150.0 - to, 0.0)];
                for (got, want) in f.beyond.iter().zip(want) {
                    assert!((got - want).abs() < 1e-7, "{f:?}");
                }
            }
            let none = SolidAsk::BoreFit {
                solid: "sled".into(),
                bore: bore(200.0, 300.0, 31.5, &all),
            };
            let told = s.answer(&none).unwrap();
            let SolidAnswer::NotChecked(why) = told else {
                panic!("{told:?}")
            };
            assert!(why.contains("`sled`"), "{why}");
        }
        // Round in round, as wide as the bore and wider.
        for (outer, want) in [(31.5, 0.0), (31.7, -0.2), (31.0, 0.5)] {
            let ring = round("ring", 5.0, 10.0, outer);
            let s = Scene::new(vec![Placed::new("ring", &ring, &askew()).unwrap()]).unwrap();
            let f = fit(&s, "ring", bore(-20.0, 60.0, 31.5, &askew()));
            assert!((f.clearance - want).abs() < 1e-7, "{f:?}");
            assert_eq!(f.beyond, [0.0; 2]);
        }
    });
}

#[test]
fn a_strip_over_a_wire_hole_covers_it() {
    deep(|| {
        let lit = Lit::new();
        let bar = std::f64::consts::PI * 2.95f64.powi(2) * 0.3;
        for all in [STAY, askew()] {
            // Where it belongs, the first strip has a light over the hole. Slid
            // back by half a step there is only the strip itself, and slid the
            // other way its end is past the hole.
            for (slid, covered) in [(0.0, true), (-8.3, true), (12.0, false)] {
                let s = lit.scene(slid, 0.0, &all);
                let start = std::time::Instant::now();
                let holes = openings(&s, "carrier", None);
                println!("asked in {:.1} s", start.elapsed().as_secs_f64());
                let wires: Vec<_> = holes.iter().filter(|h| h.diameter < 10.0).collect();
                assert_eq!((holes.len(), wires.len()), (5, 4), "{holes:#?}");
                for h in &wires {
                    assert!((h.diameter - 6.0).abs() < 1e-9);
                    let [shut, open]: [Vec<_>; 2] = [true, false]
                        .map(|c| h.ends.iter().filter(|e| e.covered() == Some(c)).collect());
                    // Which strip is over it is told by where it is.
                    let away = |e: &rw_part::worker::OpeningEnd| {
                        let p = typed::moved(&typed::inverse(&all), e.at);
                        ((p[2] - seat()).abs() < 1e-6, p)
                    };
                    let first = h.ends.iter().any(|e| away(e).0);
                    if first && !covered {
                        assert_eq!((shut.len(), open.len()), (0, 2), "{h:#?}");
                        continue;
                    }
                    assert_eq!((shut.len(), open.len()), (1, 1), "{h:#?}");
                    let [c] = shut[0].covers.as_slice() else {
                        panic!("{h:#?}")
                    };
                    assert!(c.solid.starts_with("strip.") && c.gap < 1e-6, "{c:?}");
                    assert_eq!(first, c.solid == "strip.1");
                    if first && slid < 0.0 {
                        assert!((c.volume - bar).abs() < 1e-6, "{} not {bar}", c.volume);
                    } else {
                        assert!(c.volume > 2.0 * bar, "{c:?}");
                    }
                }
            }
        }
    });
}

const GOLD: &str = include_str!("../../../../../tests/bar/cad/gold/lit-rocket/light-assembly.step");

/// The bodies of a file: name, volume and centre of mass.
fn read(step: &str) -> Vec<(String, f64, [f64; 3])> {
    let read = solidcraft_kernel::step_import(step).unwrap();
    let one = |b: &solidcraft_kernel::ImportedBody| {
        assert!(b.closed && b.refused.is_none(), "{}", b.name);
        let mass = solidcraft_kernel::measure_mass(&b.body).unwrap();
        let c = mass.centroid;
        (b.name.clone(), mass.volume, [c.x, c.y, c.z])
    };
    read.bodies.iter().map(one).collect()
}

#[test]
fn the_lit_section_is_one_file() {
    deep(|| {
        let lit = Lit::new();
        let (text, told) = lit.scene(0.0, 0.0, &STAY).step("Lit section").unwrap();
        assert!(!text.to_lowercase().contains("solidcraft"));
        let names = [
            "clear", "carrier", "strip.1", "strip.2", "strip.3", "strip.4",
        ];
        let ours = read(&text);
        assert_eq!(ours.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), names);
        let near = |a: &(f64, [f64; 3]), b: &(f64, [f64; 3])| {
            (a.0 - b.0).abs() < 1e-3 && (0..3).all(|i| (a.1[i] - b.1[i]).abs() < 1e-5)
        };
        // Name, size and place are what was said of each.
        for ((name, v, c), b) in ours.iter().zip(&told) {
            assert_eq!(
                (name, near(&(*v, *c), &(b.volume, b.center))),
                (&b.name, true)
            );
        }
        // Body by body the gold assembly, which is where the brief puts it.
        let mut gold = read(GOLD);
        for (name, v, c) in &ours {
            let hit = gold.iter().position(|(_, w, d)| near(&(*v, *c), &(*w, *d)));
            let hit = hit.unwrap_or_else(|| panic!("no gold body is `{name}`: {v} {c:?}"));
            gold.remove(hit);
        }
        assert!(gold.is_empty());
        let up = |i: usize| (told[i].min, told[i].max);
        assert!((up(2).1[2] - seat() - 1.9).abs() < 1e-9, "{:?}", up(2));
        assert!((up(3).0[1] + seat() + 1.9).abs() < 1e-9, "{:?}", up(3));

        // A pose is in the shape itself, so nothing has to be followed to read it.
        let (_, moved) = lit.scene(0.0, 0.0, &askew()).step("Lit section").unwrap();
        for (a, b) in told.iter().zip(&moved) {
            let to = typed::moved(&askew(), a.center);
            assert!((0..3).all(|i| (to[i] - b.center[i]).abs() < 1e-9), "{b:?}");
        }
        assert_eq!(
            lit.scene(0.0, 0.0, &STAY).step("Lit section").unwrap().0,
            text
        );
    });
}

#[test]
fn a_file_has_every_solid_under_its_own_name() {
    deep(|| {
        // Two fins of one component are two bodies of one solid.
        let pin = tube("fins", 0.0, 10.0, 0.0, 1.0);
        let fins = component("fins", pin, &[at(0.0, 9.0, 0.0), at(0.0, -9.0, 0.0)]);
        let fins = Source::component(typed::lower(&fins));
        let put = |id: &str| Placed::new(id, &fins, &STAY).unwrap();
        let (text, _) = Scene::new(vec![put("fins")]).unwrap().step("Fins").unwrap();
        let names: Vec<String> = read(&text).into_iter().map(|b| b.0).collect();
        assert_eq!(names, ["fins", "fins.2"]);
        let two = Scene::new(vec![put("fins"), put("fins.2")]).unwrap();
        assert!(two.step("Fins").is_err());

        let gone = Source::component(Err(rw_cad::Fault::input("not available for `x`")));
        let s = Scene::new(vec![put("fins"), Placed::new("x", &gone, &STAY).unwrap()]);
        let e = s.unwrap().step("Fins").unwrap_err();
        assert!(e.message.contains("not available for `x`"), "{e}");
        assert!(Scene::new(Vec::new()).unwrap().step("Nothing").is_err());
    });
}

const BLOCK: &str = r#"format = 1
name = "Block"

[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
on = { plane = "xy" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "p2", type = "point", at = [40, 0] },
  { id = "p3", type = "point", at = [40, 30] },
  { id = "p4", type = "point", at = [0, 30] },
  { id = "l1", type = "line", start = "p1", end = "p2" },
  { id = "l2", type = "line", start = "p2", end = "p3" },
  { id = "l3", type = "line", start = "p3", end = "p4" },
  { id = "l4", type = "line", start = "p4", end = "p1" },
]

[[features]]
id = "f2"
name = "Block"
kind = "extrude"
profiles = { sketch = "f1" }
distance = "20 mm"
"#;

/// How the second solid, put at `on`, meets the first.
fn pair(a: &Source, b: &Source, on: &Motion, all: &Motion) -> Meets {
    let s = Scene::new(vec![
        Placed::new("a", a, all).unwrap(),
        Placed::new("b", b, &typed::after(all, on)).unwrap(),
    ]);
    meetings(&s.unwrap()).remove(0).1
}

/// The smallest pair that shows it: two blocks, one on the other. The boolean
/// takes faces 1e-5 mm apart for one and gives no volume; the kernel's proof
/// tells them apart from 1e-9 of their size on, and says that they share one.
#[test]
fn a_rounding_into_a_flat_is_contact_and_a_real_overlap_is_not() {
    deep(|| {
        let block = part("block", BLOCK);
        let slot = rect("f3", "{ plane = \"xy\" }", [-1.0, 5.1, 41.0, 25.1])
            + "\n[[features]]\nid = \"f4\"\nname = \"Slot\"\nkind = \"extrude\"\nprofiles = { sketch = \"f3\" }\noperation = \"remove\"\nstart_offset = \"15 mm\"\ndistance = \"6 mm\"\n";
        let slotted = part("slotted", &format!("{BLOCK}{slot}"));
        let bar = part("bar", &(BLOCK.replace("30]", "20]")));
        for all in [STAY, askew()] {
            let on = |deep: f64| pair(&block, &block, &at(7.0, 6.0, 20.0 - deep), &all);
            assert_eq!(on(-2e-3), Meets::Apart);
            for deep in [0.0, 1e-7, 5e-7, 1e-6, 1e-5] {
                assert_eq!(on(deep), Meets::Contact, "{deep}");
            }
            for deep in [2.5e-5, 1e-3, 0.05, 0.2] {
                let v = volume_of(&on(deep));
                let want = 33.0 * 24.0 * deep;
                assert!((v - want).abs() < 1e-6 * want + 1e-6, "{deep}: {v}");
            }
            // In a slot as wide as it is, a rounding into one side or the floor.
            let held = |y: f64, z: f64| pair(&slotted, &bar, &at(3.0, y, z), &all);
            for (y, z) in [(5.1, 15.0), (5.1, 15.0 - 5e-7), (5.1 + 5e-7, 15.0)] {
                assert_eq!(held(y, z), Meets::Contact, "{y} {z}");
            }
            let v = volume_of(&held(5.1 + 0.05, 15.0));
            assert!((v - 37.0 * 5.0 * 0.05).abs() < 1e-5, "{v}");
        }
    });
}

/// The strip where its mate frame puts it: a frame is known to a nanometre, and
/// the flat is 0.5 nm higher than that. The twelve lights are clear of the wire
/// hole, which is what the kernel's proof needs to see so little.
#[test]
fn a_strip_on_its_flat_is_told_from_one_sunk_into_it() {
    deep(|| {
        let carrier = part("carrier", CARRIER);
        let strip = |lights: &str| {
            let built = make_with(&parse(STRIP), &[("led_count", lights)]);
            all_ok(&built);
            Source::part("strip", &built, None).unwrap()
        };
        let (long, short) = (strip("16"), strip("12"));
        let flat = seat();
        let frame = (flat * 1e6).round() / 1e6;
        assert!((1e-7..1e-6).contains(&(flat - frame)));
        let hole = std::f64::consts::PI * 9.0;
        for all in [STAY, askew()] {
            // Over the hole, over half of it, and clear of it.
            for (strip, length, x, open) in [
                (&long, 265.6, 7.2, hole),
                (&short, 199.2, 15.0, hole / 2.0),
                (&short, 199.2, 40.4, 0.0),
            ] {
                let on = |z: f64| pair(&carrier, strip, &at(x, 0.0, z), &all);
                assert_eq!(on(flat), Meets::Contact, "{x}");
                assert_eq!(on(frame), Meets::Contact, "{x}");
                for deep in [0.05, 0.2] {
                    let v = volume_of(&on(frame - deep));
                    let want = (10.0 * length - open) * (deep + flat - frame);
                    assert!((v - want).abs() < 1e-3, "{x} {deep}: {v} not {want}");
                }
            }
        }
    });
}

/// Round holes in the block: one along `normal` of a plane through the origin.
fn drill(n: u32, plane: &str, [x, y, r]: [f64; 3], distance: &str) -> String {
    let (sketch, cut) = (2 * n + 1, 2 * n + 2);
    circles(
        &format!("f{sketch}"),
        &format!("{{ plane = \"{plane}\" }}"),
        &[[x, y, r]],
    ) + &format!(
        "\n[[features]]\nid = \"f{cut}\"\nname = \"Hole {n}\"\nkind = \"extrude\"\nprofiles = {{ sketch = \"f{sketch}\" }}\noperation = \"remove\"\n{distance}\n"
    )
}

#[test]
fn a_blind_hole_is_covered_by_its_own_solid() {
    deep(|| {
        let blind = drill(1, "xy", [10.0, 10.0, 3.0], "distance = \"12 mm\"");
        let through = drill(2, "xy", [30.0, 15.0, 2.0], "extent = \"through_all\"");
        let block = part("block", &format!("{BLOCK}{blind}{through}"));
        let s = Scene::new(vec![Placed::new("block", &block, &STAY).unwrap()]).unwrap();
        let all = openings(&s, "block", None);
        assert_eq!(all.len(), 2, "{all:#?}");
        let one = openings(&s, "block", Some("f4:side:c1"));
        assert_eq!(one, [all[0].clone()]);
        assert_eq!(
            one[0].ends[0].covered().map(u8::from).unwrap_or(9)
                + one[0].ends[1].covered().map(u8::from).unwrap_or(9),
            1
        );
        let floor = one[0].ends.iter().find(|e| !e.covers.is_empty()).unwrap();
        assert_eq!(floor.covers[0].solid, "block");
        let want = std::f64::consts::PI * 2.95f64.powi(2) * 5.0;
        assert!((floor.covers[0].volume - want).abs() < 1e-6, "{floor:?}");
        assert_eq!((floor.at[2], floor.out), (12.0, [0.0, 0.0, 1.0]));
        assert!(all[1].ends.iter().all(|e| e.covered() == Some(false)));

        let ask = |face: &str| {
            s.answer(&SolidAsk::Openings {
                solid: "block".into(),
                face: Some(face.into()),
                reach: 5.0,
            })
        };
        assert!(matches!(ask("f2:top"), Ok(SolidAnswer::NotChecked(_))));
        assert!(ask("f9:top").is_err());
    });
}

fn thinnest(s: &Source) -> ThinWall {
    let s = Scene::new(vec![Placed::new("it", s, &askew()).unwrap()]).unwrap();
    let ask = SolidAsk::ThinnestWall { solid: "it".into() };
    match s.answer(&ask).unwrap() {
        SolidAnswer::Wall(w) => w,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_thinnest_wall_is_found_and_measured() {
    deep(|| {
        let block = |holes: &str| part("block", &format!("{BLOCK}{holes}"));
        // A pocket that leaves a floor of 0.4.
        let pocket = drill(1, "xy", [20.0, 15.0, 6.0], "distance = \"19.6 mm\"");
        // Two bores that cross 0.3 apart, far from any corner.
        let crossing = drill(1, "yz", [15.0, 6.0, 2.0], "extent = \"through_all\"")
            + &drill(2, "xy", [20.0, 20.3, 3.0], "extent = \"through_all\"");
        for (name, source, want) in [
            ("sled", part("sled", SLED), 1.9),
            ("light", part("led", LED), 0.3),
            ("strip", part("strip", STRIP), 0.3),
            ("carrier", part("carrier", CARRIER), seat() - 17.5),
            ("block", block(""), 20.0),
            ("pocket", block(&pocket), 0.4),
            ("crossing", block(&crossing), 0.3),
            ("tube", round("bt", 300.0, 31.5, 33.0), 1.5),
            ("rod", round("rod", 80.0, 0.0, 2.5), 5.0),
        ] {
            let start = std::time::Instant::now();
            let w = thinnest(&source);
            println!(
                "{name}: {:.6} mm between {:?}, {:.1} s",
                w.thickness,
                w.faces,
                start.elapsed().as_secs_f64()
            );
            assert!((w.thickness - want).abs() < 1e-6, "{name}: {w:?}");
            if name == "pocket" {
                assert_eq!(w.faces, ["f2:top", "f4:top"]);
            }
            let [a, b] = w.between;
            let apart = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
            assert!((apart - w.thickness).abs() < 0.05, "{w:?}");
        }
    });
}

#[test]
fn what_cannot_be_told_is_said() {
    deep(|| {
        // The hole's sketch is gone, so the block is not the part.
        let broken = format!(
            "{BLOCK}{}",
            drill(1, "xy", [10.0, 10.0, 3.0], "distance = \"12 mm\"").replace(
                "sketch = \"f3\"",
                "sketch = \"f1\", pick = \"regions\", regions = [{ outer = [\"c9\"] }]"
            )
        );
        let built = make(&parse(&broken));
        let bad = Source::part("block", &built, None).unwrap();
        let tube = round("bt", 200.0, 31.5, 33.0);
        let s = Scene::new(vec![
            Placed::new("bt", &tube, &STAY).unwrap(),
            Placed::new("block", &bad, &STAY).unwrap(),
        ])
        .unwrap();
        let told = meetings(&s);
        let Meets::NotChecked { why } = &told[0].1 else {
            panic!("{told:?}")
        };
        assert!(why.contains("`f4` of `block`"), "{why}");
        for ask in [
            SolidAsk::ThinnestWall {
                solid: "block".into(),
            },
            SolidAsk::BoreFit {
                solid: "block".into(),
                bore: bore(0.0, 9.0, 40.0, &STAY),
            },
            SolidAsk::Openings {
                solid: "block".into(),
                face: None,
                reach: 5.0,
            },
        ] {
            assert!(matches!(s.answer(&ask), Ok(SolidAnswer::NotChecked(_))));
        }
        // An end that nothing known covers is not called open.
        let bt = openings(&s, "bt", None);
        assert_eq!(bt[0].ends[0].covered(), None, "{bt:?}");
        // A name that is not there is the caller's mistake.
        assert!(
            s.answer(&SolidAsk::ThinnestWall { solid: "x".into() })
                .is_err()
        );
        let whole = sound(&parse(BLOCK));
        assert!(Source::part("block", &whole, Some("f2")).is_ok());
        assert!(Source::part("block", &whole, Some("f7")).is_err());
        let twice = vec![
            Placed::new("bt", &tube, &STAY).unwrap(),
            Placed::new("bt", &tube, &STAY).unwrap(),
        ];
        assert!(Scene::new(twice).is_err());
        let mut mirrored = STAY;
        mirrored[2][2] = -1.0;
        assert!(Placed::new("bt", &tube, &mirrored).is_err());
    });
}

/// An outline through `at` in order, on a plane of the part.
fn outline(id: &str, plane: &str, at: &[[f64; 2]]) -> String {
    let n = at.len();
    let mut out = format!(
        "\n[[features]]\nid = \"{id}\"\nname = \"Sketch {id}\"\nkind = \"sketch\"\non = {{ plane = \"{plane}\" }}\nentities = [\n"
    );
    for (i, [x, y]) in (1..).zip(at) {
        out += &format!("  {{ id = \"p{i}\", type = \"point\", at = [{x:?}, {y:?}] }},\n");
        let next = i % n + 1;
        out += &format!(
            "  {{ id = \"l{i}\", type = \"line\", start = \"p{i}\", end = \"p{next}\" }},\n"
        );
    }
    out + "]\n"
}

fn cut_through(id: &str, sketch: &str) -> String {
    feature(
        id,
        "extrude",
        &format!(
            "profiles = {{ sketch = \"{sketch}\" }}\noperation = \"remove\"\nextent = \"through_all\"\nboth_sides = true"
        ),
    )
}

/// A solid of revolution about x.
fn turned(at: &[[f64; 2]]) -> Source {
    let all = doc(&[
        outline("f1", "xy", at),
        feature(
            "f2",
            "revolve",
            "profiles = { sketch = \"f1\" }\naxis = { axis = \"x\" }",
        ),
    ]);
    Source::part("turned", &sound(&all), None).unwrap()
}

/// A wall can be thinnest where its faces lean far from it: at the bottom of a
/// groove, the corner of a hole, the end of a drill's tip.
#[test]
fn a_wall_is_thin_where_a_groove_or_a_tip_ends() {
    deep(|| {
        let tell = |name: &str, s: Source, want: f64| {
            let w = thinnest(&s);
            println!("{name}: {:.7} between {:?}", w.thickness, w.faces);
            ((w.thickness - want).abs() > 1e-6).then(|| format!("{name}: {w:?} not {want}"))
        };
        let plate = |deep: f64| {
            rect("f1", "{ plane = \"xy\" }", [0.0, 0.0, 40.0, 40.0])
                + &feature(
                    "f2",
                    "extrude",
                    &format!("profiles = {{ sketch = \"f1\" }}\ndistance = \"{deep} mm\""),
                )
        };
        let of = |text: String| part("plate", &format!("format = 1\nname = \"Plate\"\n{text}"));
        let mut wrong = Vec::new();
        // A lightening hole of three sides, one corner 0.1 from the edge.
        let far = 0.1 + 12.0 * (3.0f64).sqrt() / 2.0;
        let hole = outline("f3", "xy", &[[0.1, 20.0], [far, 14.0], [far, 26.0]]);
        wrong.extend(tell(
            "triangle",
            of(plate(5.0) + &hole + &cut_through("f4", "f3")),
            0.1,
        ));
        // Grooves from below that leave 0.1 of 10, and two that leave it between
        // them.
        let groove = |degrees: f64, from: f64, to: f64, id: &str| {
            let wide = (to - from).abs() * libm::tan(degrees.to_radians() / 2.0);
            outline(
                id,
                "yz",
                &[[20.0 - wide, from], [20.0 + wide, from], [20.0, to]],
            )
        };
        for degrees in [60.0, 80.0, 89.0, 91.0] {
            let one = groove(degrees, 0.0, 9.9, "f3") + &cut_through("f4", "f3");
            wrong.extend(tell(
                &format!("groove {degrees}"),
                of(plate(10.0) + &one),
                0.1,
            ));
        }
        let two = groove(60.0, 0.0, 4.95, "f3")
            + &cut_through("f4", "f3")
            + &groove(60.0, 10.0, 5.05, "f5")
            + &cut_through("f6", "f5");
        wrong.extend(tell("two grooves", of(plate(10.0) + &two), 0.1));
        // A drill's tip.
        for (degrees, left) in [(60.0f64, 0.1), (90.0, 0.1), (118.0, 0.65)] {
            let tip = 3.0 / libm::tan(degrees.to_radians() / 2.0);
            let hole = feature(
                "f3",
                "plane",
                "base = { plane = \"xy\" }\noffset = \"10 mm\"",
            ) + &circles("f4", "{ plane = \"f3\" }", &[[20.0, 20.0, 0.0]])
                + &feature(
                    "f5",
                    "hole",
                    &format!(
                        "points = [{{ sketch_point = \"f4/p1\" }}]\ndiameter = \"6 mm\"\nextent = \"blind\"\ndepth = \"{} mm\"\ntip_angle = \"{degrees} deg\"",
                        10.0 - left - tip
                    ),
                );
            wrong.extend(tell(
                &format!("drill {degrees}"),
                of(plate(10.0) + &hole),
                left,
            ));
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    });
}

/// Across its own tip a cone is as thin as one likes, which says nothing of it.
#[test]
fn a_pointed_tip_is_no_wall() {
    deep(|| {
        let solid = turned(&[[0.0, 0.0], [60.0, 0.0], [60.0, 10.0]]);
        let w = thinnest(&solid);
        println!("solid: {w:?}");
        assert!(w.thickness > 5.0, "{w:?}");
        // Parallel walls, 2 mm along the radius.
        let slope = 1.0f64 / 6.0;
        let hollow = turned(&[[0.0, 0.0], [12.0, 0.0], [60.0, 8.0], [60.0, 10.0]]);
        let w = thinnest(&hollow);
        println!("hollow: {w:?}");
        let want = 2.0 / (1.0 + slope * slope).sqrt();
        assert!((w.thickness - want).abs() < 1e-6, "{w:?} not {want}");
        // What is as wide as it is all the same: a ball, and a cone with its tip
        // cut off where that is thinnest.
        let blunt = turned(&[[0.0, 0.0], [0.0, 1.0], [20.0, 4.0], [20.0, 0.0]]);
        let w = thinnest(&blunt);
        println!("blunt: {w:?}");
        assert!((1.9..2.2).contains(&w.thickness), "{w:?}");
    });
}

/// A wire is as thick as it is, also where it is wound.
#[test]
fn a_spring_is_as_thick_as_its_wire() {
    deep(|| {
        let w = thinnest(&Source::part("it", &mesh::spring([1.0, 10.0, 3.0, 2.0]), None).unwrap());
        assert!((1.9..2.001).contains(&w.thickness), "{w:?}");
    });
}

/// Two bores that touch leave a web of nothing, and two pockets one that is less
/// than the step a line is started at.
#[test]
fn a_web_of_no_thickness_is_a_wall_of_none() {
    deep(|| {
        let block = |holes: &str| part("block", &format!("{BLOCK}{holes}"));
        let bores = |apart: f64| {
            drill(1, "xy", [12.0, 15.0, 5.0], "extent = \"through_all\"")
                + &drill(
                    2,
                    "xy",
                    [12.0 + apart, 15.0, 5.0],
                    "extent = \"through_all\"",
                )
        };
        let pockets = |web: f64| {
            rect("f3", "{ plane = \"xy\" }", [5.0, 5.0, 15.0, 25.0])
                + &cut_through("f4", "f3")
                + &rect("f5", "{ plane = \"xy\" }", [15.0 + web, 5.0, 25.0, 25.0])
                + &cut_through("f6", "f5")
        };
        let mut wrong = Vec::new();
        for (name, holes, want) in [
            ("touching", bores(10.0), 0.0),
            ("nearly", bores(10.00001), 0.00001),
            ("a little apart", bores(10.0001), 0.0001),
            ("web", pockets(0.00005), 0.00005),
            ("thicker web", pockets(0.0002), 0.0002),
        ] {
            let w = thinnest(&block(&holes));
            println!("{name}: {:e} between {:?}", w.thickness, w.faces);
            // The kernel takes what is 1e-5 apart for one.
            let off = if name == "nearly" { 1.1e-5 } else { 2e-7 };
            if (w.thickness - want).abs() > off {
                wrong.push(format!("{name}: {w:?} not {want}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    });
}

/// The mouth of a sunk hole is where its cone ends, however deep that is.
#[test]
fn what_lies_on_a_deep_countersink_covers_the_hole() {
    deep(|| {
        let plate = |mouth: &str| {
            let text = format!(
                "format = 1\nname = \"Plate\"\n{}{}{}{}",
                rect("f1", "{ plane = \"xy\" }", [0.0, 0.0, 40.0, 40.0]),
                feature(
                    "f2",
                    "extrude",
                    "profiles = { sketch = \"f1\" }\ndistance = \"12 mm\"\nflip = true"
                ),
                circles("f3", "{ plane = \"xy\" }", &[[20.0, 20.0, 0.0]]),
                feature(
                    "f4",
                    "hole",
                    &format!(
                        "points = [{{ sketch_point = \"f3/p1\" }}]\ndiameter = \"5 mm\"\n{mouth}"
                    )
                ),
            );
            part("plate", &text)
        };
        let lid = part(
            "lid",
            &format!(
                "format = 1\nname = \"Lid\"\n{}{}",
                rect("f1", "{ plane = \"xy\" }", [0.0, 0.0, 40.0, 40.0]),
                feature(
                    "f2",
                    "extrude",
                    "profiles = { sketch = \"f1\" }\ndistance = \"2 mm\""
                ),
            ),
        );
        let sink = "mouth = \"countersink\"\nsink_diameter = \"18 mm\"\nsink_angle = \"90 deg\"";
        let recess = "mouth = \"counterbore\"\nrecess_diameter = \"9 mm\"\nrecess_depth = \"6 mm\"";
        for mouth in [sink, recess, ""] {
            let plate = plate(mouth);
            for (lift, gap) in [(0.0, Some(0.0)), (4.0, Some(4.0)), (5.5, None)] {
                let s = Scene::new(vec![
                    Placed::new("plate", &plate, &askew()).unwrap(),
                    Placed::new("lid", &lid, &typed::after(&askew(), &at(0.0, 0.0, lift))).unwrap(),
                ])
                .unwrap();
                let all = openings(&s, "plate", None);
                let hole = all
                    .iter()
                    .find(|h| (h.diameter - 5.0).abs() < 1e-9)
                    .unwrap();
                // The two ends of the hole, and the one on top is at the face.
                let back = |p| typed::moved(&typed::inverse(&askew()), p);
                let top = |e: &&rw_part::worker::OpeningEnd| back(e.at)[2] > -6.0;
                let [up, down] =
                    [true, false].map(|t| hole.ends.iter().find(|e| top(e) == t).unwrap());
                assert!(back(up.at)[2].abs() < 1e-9, "{mouth}: {up:?}");
                assert!((back(down.at)[2] + 12.0).abs() < 1e-9, "{down:?}");
                assert!(down.covers.is_empty(), "{down:?}");
                let found = up.covers.first().map(|c| (c.solid.as_str(), c.gap));
                match (found, gap) {
                    (Some(("lid", g)), Some(want)) => assert!((g - want).abs() < 1e-6, "{up:?}"),
                    (None, None) => {}
                    _ => panic!("{mouth} {lift}: {up:?}"),
                }
            }
        }
    });
}

/// A second feature that is not told to join the first makes a body of its own
/// in the same place.
#[test]
fn what_two_bodies_of_a_part_share_is_counted_once() {
    deep(|| {
        let second = rect("f3", "{ plane = \"xy\" }", [10.0, 5.0, 30.0, 25.0])
            + &feature(
                "f4",
                "extrude",
                "profiles = { sketch = \"f3\" }\ndistance = \"20 mm\"",
            );
        let third = rect("f5", "{ plane = \"xy\" }", [15.0, 10.0, 45.0, 20.0])
            + &feature(
                "f6",
                "extrude",
                "profiles = { sketch = \"f5\" }\ndistance = \"20 mm\"",
            );
        let rod = round("rod", 60.0, 0.0, 2.5);
        for (more, along) in [(second.clone(), 40.0), (format!("{second}{third}"), 45.0)] {
            let block = part("block", &format!("{BLOCK}{more}"));
            for all in [STAY, askew()] {
                let m = pair(&block, &rod, &at(-5.0, 15.0, 10.0), &all);
                let want = std::f64::consts::PI * 6.25 * along;
                let v = volume_of(&m);
                assert!((v - want).abs() < 1e-6 * want, "{v} not {want}");
                let Meets::Overlap { at, .. } = m else {
                    panic!()
                };
                let p = typed::moved(&typed::inverse(&all), at);
                let middle = [along / 2.0, 15.0, 10.0];
                assert!((0..3).all(|i| (p[i] - middle[i]).abs() < 1e-5), "{p:?}");
            }
        }
        // And it is said of the part, whose volume is that of its bodies.
        let told = |more: &str| counted_twice(&sound(&parse(&format!("{BLOCK}{more}"))));
        let said = told(&second);
        let [w] = said.as_slice() else {
            panic!("{said:?}")
        };
        assert_eq!(w.feature.as_deref(), Some("f4"));
        for word in ["`f2`", "`f4`", "8000 mm³", "`add`"] {
            assert!(w.message.contains(word), "{word}: {}", w.message);
        }
        assert_eq!(told(&format!("{second}{third}")).len(), 3);
        // Two that touch share nothing.
        let on_top = rect("f3", "{ plane = \"xy\" }", [40.0, 5.0, 60.0, 25.0])
            + &feature(
                "f4",
                "extrude",
                "profiles = { sketch = \"f3\" }\ndistance = \"20 mm\"",
            );
        assert!(told(&on_top).is_empty());
    });
}
