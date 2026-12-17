//! Names in a written STEP file (feature `step`): a product or file name
//! outside printable ASCII is written with ISO 10303-21's `\X2\` and `\X4\`
//! directives, so the file is the basic alphabet the edition-2 header
//! declares, and it still reads back.
#![cfg(feature = "step")]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use rw_occt_sys::{Solid, StepHeader};
use rw_solid::brep::{BREP_VERSION, BrepOp, BrepProgram, BrepSeg};
use rw_solid::tree::IDENTITY;

fn cube() -> Solid {
    let ops = vec![
        BrepOp::Mark {
            node: "cube".into(),
            component: Some("cube".into()),
        },
        BrepOp::Wire {
            frame: IDENTITY,
            start: [0.0, 0.0],
            segs: vec![
                BrepSeg::Line { to: [1.0, 0.0] },
                BrepSeg::Line { to: [1.0, 1.0] },
                BrepSeg::Line { to: [0.0, 1.0] },
                BrepSeg::Line { to: [0.0, 0.0] },
            ],
        },
        BrepOp::Face { holes: 0 },
        BrepOp::Prism {
            dir: [0.0, 0.0, 1.0],
        },
    ];
    let bytes = BrepProgram {
        version: BREP_VERSION,
        ops,
    }
    .to_bytes()
    .expect("bytes");
    Solid::build(&bytes).expect("a cube")
}

/// The one line of the file that holds `what`.
fn line_with<'a>(text: &'a str, what: &str) -> &'a str {
    text.lines()
        .find(|l| l.contains(what))
        .unwrap_or_else(|| panic!("no {what} in:\n{text}"))
}

#[test]
fn names_outside_printable_ascii_are_written_as_directives() {
    let solid = cube();
    let product = "Bob's Flosse \u{fc} \u{9ccd} \u{1F680} a\\b\ttab\nline (fins)";
    let header = StepHeader {
        name: "flosse-\u{fc}.step",
        product,
        originating_system: "RocketWright test",
        ..StepHeader::default()
    };
    let step = solid.write_step(&header).expect("write");
    // Nothing but the basic alphabet and line breaks.
    let bad: Vec<u8> = step
        .iter()
        .copied()
        .filter(|b| !((0x20..=0x7E).contains(b) || *b == b'\n' || *b == b'\r'))
        .collect();
    assert!(bad.is_empty(), "bytes outside the basic alphabet: {bad:x?}");
    let text = String::from_utf8(step.clone()).expect("ASCII");
    assert!(text.contains("FILE_DESCRIPTION"), "{text}");
    let file_name = line_with(&text, "FILE_NAME");
    assert!(
        file_name.contains("'flosse-\\X2\\00FC\\X0\\.step'"),
        "{file_name}"
    );
    // The product line may be wrapped by the writer: look at the whole
    // entity, line breaks taken out.
    let flat = text.replace(['\n', '\r'], "");
    let want = "'Bob''s Flosse \\X2\\00FC\\X0\\ \\X2\\9CCD\\X0\\ \\X4\\0001F680\\X0\\ a\\X2\\005C\\X0\\b\\X2\\0009\\X0\\tab\\X2\\000A\\X0\\line (fins)'";
    let at = flat.find("PRODUCT('").expect("a product");
    let entity = &flat[at..at + flat[at..].find(';').expect("its end")];
    assert!(entity.starts_with(&format!("PRODUCT({want},")), "{entity}");
    assert_eq!(entity.matches(want).count(), 2, "id and name: {entity}");
    // Plain names are unchanged, and either file reads back as the cube.
    let plain = solid
        .write_step(&StepHeader {
            name: "fins.step",
            product: "Fins (fins)",
            ..StepHeader::default()
        })
        .expect("write");
    assert!(String::from_utf8_lossy(&plain).contains("PRODUCT('Fins (fins)'"));
    for bytes in [&step, &plain] {
        let back = Solid::read_step(bytes).expect("read back");
        let v = back
            .measure(rw_occt_sys::VOLUME_EPS)
            .expect("volume")
            .volume;
        assert!((v - 1.0).abs() < 1e-9, "{v}");
    }
}

/// The read-back leaves the costly repairs off (the internal performance
/// review: the reader's default healing resolved self-intersections on every
/// wire, about n^2 in a long outline: 5.8 s for a 1000-point plate and 103 s
/// for a 4000-point one). Without them the 4000-point plate reads back in
/// about 8 s, as the same solid, so a bound of 40 s fails only if those
/// repairs come back.
#[test]
fn a_long_outline_reads_back_without_the_costly_repairs() {
    let mut times = Vec::new();
    for n in [1000usize, 4000] {
        // A wavy disc: n points, every one a corner.
        let at = |k: usize| {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            let r = 50.0 + 2.0 * (12.0 * a).sin();
            [r * a.cos(), r * a.sin()]
        };
        let mut segs: Vec<BrepSeg> = (1..n).map(|k| BrepSeg::Line { to: at(k) }).collect();
        segs.push(BrepSeg::Line { to: at(0) });
        let ops = vec![
            BrepOp::Mark {
                node: "plate".into(),
                component: None,
            },
            BrepOp::Wire {
                frame: IDENTITY,
                start: at(0),
                segs,
            },
            BrepOp::Face { holes: 0 },
            BrepOp::Prism {
                dir: [0.0, 0.0, 3.0],
            },
        ];
        let program = BrepProgram {
            version: BREP_VERSION,
            ops,
        }
        .to_bytes()
        .expect("bytes");
        let solid = Solid::build(&program).expect("plate");
        let check = solid.check().expect("check");
        let volume = solid
            .measure(rw_occt_sys::VOLUME_EPS)
            .expect("volume")
            .volume;
        let step = solid.write_step(&StepHeader::default()).expect("write");
        let started = std::time::Instant::now();
        let back = Solid::read_step(&step).expect("read back");
        let seconds = started.elapsed().as_secs_f64();
        let again = back.check().expect("check");
        again.require_sound(1, &[1]).expect("sound");
        assert_eq!(again.faces, check.faces, "{n} points");
        let v = back
            .measure(rw_occt_sys::VOLUME_EPS)
            .expect("volume")
            .volume;
        assert!(((v - volume) / volume).abs() < 1e-9, "{v} against {volume}");
        eprintln!("{n} points: read back in {seconds:.3} s");
        times.push(seconds);
    }
    assert!(times[1] < 40.0, "{times:?}");
}

/// The text of an ISO 10303-21 string body (between its quotes) as a
/// reader decodes it: line breaks are layout and dropped, `''` is a quote,
/// `\\` a backslash, `\X2\`/`\X4\` runs closed by `\X0\` are code points,
/// `\X\hh` one octet of ISO 8859-1.
fn decode(body: &str) -> String {
    let b: Vec<char> = body.chars().filter(|c| *c != '\n' && *c != '\r').collect();
    let s: String = b.iter().collect();
    let mut out = String::new();
    let mut i = 0;
    let at = |i: usize, p: &str| s.get(i..).is_some_and(|r| r.starts_with(p));
    while i < s.len() {
        if at(i, "''") {
            out.push('\'');
            i += 2;
        } else if at(i, "\\\\") {
            out.push('\\');
            i += 2;
        } else if at(i, "\\X2\\") || at(i, "\\X4\\") {
            let w = if at(i, "\\X2\\") { 4 } else { 8 };
            i += 4;
            while !at(i, "\\X0\\") {
                let hex = &s[i..i + w];
                out.push(char::from_u32(u32::from_str_radix(hex, 16).expect("hex")).expect("char"));
                i += w;
            }
            i += 4;
        } else if at(i, "\\X\\") {
            let v = u8::from_str_radix(&s[i + 3..i + 5], 16).expect("hex");
            out.push(char::from(v));
            i += 5;
        } else {
            assert!(!at(i, "\\"), "a lone backslash at {i} in {s}");
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// The first string argument of the file's `PRODUCT` entity, its body
/// between the quotes, line breaks kept.
fn product_body(text: &str) -> &str {
    let at = text.find("PRODUCT(").expect("a product") + "PRODUCT(".len();
    let rest = text[at..].trim_start();
    let rest = rest.strip_prefix('\'').expect("a string");
    let mut k = 0;
    let bytes = rest.as_bytes();
    loop {
        if bytes[k] == b'\'' {
            if bytes.get(k + 1) == Some(&b'\'') {
                k += 2;
                continue;
            }
            return &rest[..k];
        }
        k += 1;
    }
}

#[test]
fn long_names_and_names_holding_backslashes_read_back_as_given() {
    let solid = cube();
    let names = [
        // Long runs with no space, where the writer wraps its line.
        "\u{5927}\u{578b}\u{30ed}\u{30b1}\u{30c3}\u{30c8}\u{7528}\u{306e}\u{5c3e}\u{7ffc}\u{30bb}\u{30c3}\u{30c8}\u{4e09}\u{679a}\u{7d44}\u{5408}\u{677f}\u{88fd}\u{7b2c}\u{4e8c}\u{7248}\u{6539}\u{826f}\u{578b}\u{9ad8}\u{901f}\u{98db}\u{884c}\u{7528} (fins)".to_string(),
        format!("{} (fins)", "\u{416}".repeat(60)),
        format!("{} (fins)", "\u{1F680}".repeat(40)),
        format!("{} (fins)", "a\u{e9}".repeat(70)),
        // The text of directives, which must stay text.
        "fins \\N\\ \\T\\ \\X2\\00FC\\X0\\ \\X\\E9 \\S\\a \\PA\\ end\\ (fins)".to_string(),
        format!("{}\\X2\\00FC\\X0\\ (fins)", "x".repeat(75)),
    ];
    for name in &names {
        let step = solid
            .write_step(&StepHeader {
                name: "fins.step",
                product: name,
                ..StepHeader::default()
            })
            .expect("write");
        let bad = step
            .iter()
            .filter(|b| !((0x20..=0x7E).contains(*b) || **b == b'\n' || **b == b'\r'))
            .count();
        let text = String::from_utf8_lossy(&step);
        assert_eq!(bad, 0, "{name}: bytes outside the basic alphabet");
        assert_eq!(
            &decode(product_body(&text)),
            name,
            "{}",
            product_body(&text)
        );
        Solid::read_step(&step).expect("read back");
    }
}
