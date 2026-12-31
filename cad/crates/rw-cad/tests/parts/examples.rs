//! The lit rocket's four parts, against the volumes of their gold files.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::process::Command;
use std::time::Duration;

use super::*;

pub const SLED: &str =
    include_str!("../../../../../crates/rw-part/tests/data/electronics_sled.part.toml");
pub const LED: &str = include_str!("../../../../../crates/rw-part/tests/data/led.part.toml");
pub const STRIP: &str =
    include_str!("../../../../../crates/rw-part/tests/data/light_strip.part.toml");
pub const CARRIER: &str =
    include_str!("../../../../../crates/rw-part/tests/data/carrier_tube.part.toml");

const THIRD: &str =
    include_str!("../../../../../crates/rw-part/tests/data/electronics_sled_third_slot.part.toml");

const NIGHT_SLED: &str = include_str!("../../../../../fixtures/night-launch-parts/sled.part.toml");
const NIGHT_CARRIER: &str =
    include_str!("../../../../../fixtures/night-launch-parts/carrier.part.toml");

const ALL: [&str; 5] = [SLED, LED, STRIP, CARRIER, THIRD];

#[test]
fn the_documents_are_written_as_the_product_writes_them() {
    for text in ALL {
        assert_eq!(rw_part::document::format(&parse(text)), text);
    }
}

#[test]
fn the_example_parts_have_the_right_volumes() {
    deep(|| {
        // The brief worked out by hand, to a thousandth of a cubic mm.
        for (text, set, want) in [
            (SLED, None, 48_731.119_080),
            (SLED, Some(("sled_length", "170 mm")), 54_471.987_177),
            (THIRD, None, 48_731.119_080 - 108.0),
            (LED, None, 82.260_178),
            (STRIP, None, 1_316.162_842),
            (STRIP, Some(("led_count", "12")), 987.122_132),
            (CARRIER, None, 42_410.662_922),
        ] {
            let d = parse(text);
            let b = make_with(&d, set.as_slice());
            all_ok(&b);
            let got = volume(&b);
            assert!((got - want).abs() < 1e-3, "{}: {got} is not {want}", d.name);
            assert_eq!(b.bodies().len(), 1, "{}", d.name);
        }
    });
}

/// The sled that edits start from is drawn with other features, and is the same
/// solid. Nothing in it is without a lasting name either.
#[test]
fn the_fixture_s_parts_are_the_example_parts() {
    deep(|| {
        let of = |text: &str| {
            let b = sound(&parse(text));
            assert!(b.warnings.is_empty(), "{:?}", b.warnings);
            let named = b.named().unwrap();
            let not: Vec<_> = named.iter().filter(|n| !n.exact).collect();
            assert!(not.is_empty(), "{not:#?}");
            let mut one = b.body_reports().unwrap();
            assert_eq!(one.len(), 1);
            one.remove(0)
        };
        for (text, like) in [(NIGHT_SLED, SLED), (NIGHT_CARRIER, CARRIER)] {
            let (got, want) = (of(text), of(like));
            close(got.volume, want.volume);
            close(got.area, want.area);
            for i in 0..3 {
                close(got.center[i], want.center[i]);
                close(got.min[i], want.min[i]);
                close(got.max[i], want.max[i]);
            }
            for (a, b) in got.inertia.iter().zip(want.inertia) {
                assert!((a - b).abs() < 1e-7 * want.inertia[0], "{a} is not {b}");
            }
        }
    });
}

/// A name that is not exact cannot be referred to: an example has none.
#[test]
fn every_name_in_the_example_parts_is_exact() {
    deep(|| {
        for text in ALL {
            let b = sound(&parse(text));
            let named = b.named().unwrap();
            let not: Vec<_> = named.iter().filter(|n| !n.exact).collect();
            assert!(not.is_empty(), "{not:#?}");
            assert!(b.warnings.is_empty(), "{:?}", b.warnings);
        }
    });
}

#[test]
fn the_sled_s_mesh_is_small_and_whole() {
    deep(|| {
        let b = sound(&parse(SLED));
        let meshes = b.meshes(0.02).unwrap();
        let n: usize = meshes.iter().map(|(_, m)| m.triangles.len()).sum();
        println!("the sled has {n} triangles");
        assert!(n <= 3_000, "{n}");
        let (_, m) = &meshes[0];
        let read = rw_part::mesh::MeshFile::decode(&m.encode().unwrap()).unwrap();
        assert_eq!(&read, m);
        // The signed volume under the triangles: right only when every face is
        // there and faces out.
        let at = |i: u32| m.positions[i as usize].map(f64::from);
        let mut six = 0.0;
        for t in &m.triangles {
            let [a, b, c] = t.map(at);
            six += a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0]);
        }
        let off = six / 6.0 / volume(&b) - 1.0;
        assert!(off.abs() < 1e-3, "{off}");
    });
}

/// The files of every example part, as one hash.
fn bytes() -> String {
    let mut all = String::new();
    for text in ALL {
        let d = parse(text);
        let b = sound(&d);
        all += &b.step(&d.name).unwrap();
        for (_, m) in b.meshes(0.05).unwrap() {
            all += &format!("{:?}", m.encode().unwrap());
        }
        all += &format!("{:?}{:?}", b.names(), b.records);
    }
    let mut h = DefaultHasher::new();
    all.hash(&mut h);
    format!("{:x} of {}", h.finish(), all.len())
}

/// Not a test of its own: `a_second_process_makes_the_same_bytes` runs it.
#[test]
#[ignore = "run by another test"]
fn print_the_bytes() {
    deep(|| println!("bytes={}", bytes()));
}

#[test]
fn a_second_process_makes_the_same_bytes() {
    deep(|| {
        let run = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "--nocapture",
                "examples::print_the_bytes",
            ])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stdout).into_owned();
        let other = said
            .lines()
            .find_map(|l| l.split_once("bytes=").map(|(_, h)| h.trim().to_owned()));
        assert_eq!(other, Some(bytes()), "{said}");
    });
}

#[test]
fn step_files_name_no_other_program() {
    deep(|| {
        let d = parse(LED);
        let step = sound(&d).step(&d.name).unwrap();
        assert!(step.contains("LED light") && step.contains("RocketWright"));
        assert!(
            !step.to_lowercase().contains("solidcraft"),
            "{}",
            &step[..1500]
        );
    });
}

/// The processor time of this process so far, from `ps`.
fn cpu() -> Duration {
    let run = Command::new("ps")
        .args(["-o", "time=", "-p", &std::process::id().to_string()])
        .output();
    let said = String::from_utf8(run.unwrap().stdout).unwrap();
    let parts: Vec<f64> = said.trim().split(':').map(|p| p.parse().unwrap()).collect();
    Duration::from_secs_f64(parts.iter().fold(0.0, |all, p| all * 60.0 + p))
}

/// Meaningful only alone and optimised: `cargo test --release -p rw-cad --test
/// parts -- --ignored --exact examples::the_sled_rebuilds_in_time`.
#[test]
#[ignore = "measures processor time; run it alone"]
fn the_sled_rebuilds_in_time() {
    deep(|| {
        let d = parse(SLED);
        all_ok(&make(&d));
        let start = cpu();
        for _ in 0..5 {
            all_ok(&make_with(&d, &[("sled_length", "170 mm")]));
        }
        let each = (cpu() - start) / 5;
        println!(
            "the sled rebuilt at 170 mm in {} ms of processor time",
            each.as_millis()
        );
        assert!(each < Duration::from_millis(1100), "{each:?}");
    });
}
