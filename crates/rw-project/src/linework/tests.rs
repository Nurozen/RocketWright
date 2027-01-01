use std::f64::consts::TAU;

use super::pen::{MOST, NEAR, dist, len};
use super::*;

const AS_IT_IS: Sizing = Sizing {
    unit: None,
    scale: 1.0,
};

/// A DXF with these group codes and values in its ENTITIES, after `more`.
fn dxf(entities: &str, more: &str) -> String {
    let pairs: Vec<&str> = entities.split_whitespace().collect();
    format!(
        "{more}0\nSECTION\n2\nENTITIES\n{}\n0\nENDSEC\n0\nEOF\n",
        pairs.join("\n")
    )
}

fn drawn(entities: &str) -> Linework {
    read("a.DXF", dxf(entities, "").as_bytes(), AS_IT_IS).unwrap()
}

fn svg(inside: &str, head: &str) -> Linework {
    let text = format!(
        r#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" {head}>{inside}</svg>"#
    );
    read("a.svg", text.as_bytes(), AS_IT_IS).unwrap()
}

/// In a picture of 100 by 50 mm.
fn picture(inside: &str) -> Linework {
    svg(
        inside,
        r#"width="100mm" height="50mm" viewBox="0 0 100 50""#,
    )
}

fn kinds(d: &Linework) -> Vec<&'static str> {
    (d.curves.iter())
        .map(|c| match c {
            Curve::Line(..) => "line",
            Curve::Circle { .. } => "circle",
            Curve::Arc { .. } => "arc",
            Curve::Ellipse { .. } => "ellipse",
            Curve::Spline { .. } => "spline",
        })
        .collect()
}

#[track_caller]
fn near(a: P2, b: P2) {
    assert!(dist(a, b) < 1e-6, "{a:?} is not {b:?}");
}

#[track_caller]
fn arc(c: &Curve) -> [P2; 3] {
    let Curve::Arc { center, start, end } = c else {
        panic!("{c:?}");
    };
    [*center, *start, *end]
}

#[track_caller]
fn spline(c: &Curve) -> (&[P2], bool) {
    let Curve::Spline { through, closed } = c else {
        panic!("{c:?}");
    };
    (through, *closed)
}

#[track_caller]
fn refused(name: &str, text: &str, says: &str) {
    let why = read(name, text.as_bytes(), AS_IT_IS).unwrap_err();
    assert!(why.contains(says), "{why}");
}

#[test]
fn lines_circles_and_arcs_of_a_dxf_stay_what_they_are() {
    let inches = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1027\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n";
    let all = "0 LINE 8 0 10 1 20 2 11 4 21 6 0 CIRCLE 10 5 20 5 40 2.5 0 ARC 10 0 20 0 40 10 50 270 51 0";
    let text = dxf(all, inches).replace('\n', "\r\n");
    let got = read("a.dxf", text.as_bytes(), AS_IT_IS).unwrap();
    assert!(!got.unit_guessed && got.off == 0.0 && got.left.is_empty());
    assert_eq!(kinds(&got), ["line", "circle", "arc"]);
    let Curve::Line(a, b) = got.curves[0] else {
        panic!();
    };
    near(a, [25.4, 50.8]);
    near(b, [101.6, 152.4]);
    let [center, start, end] = arc(&got.curves[2]);
    near(center, [0.0; 2]);
    near(start, [0.0, -254.0]);
    near(end, [254.0, 0.0]);

    // A unit that is given is believed before the file, and without either 1 is
    // a mm.
    let half = Sizing {
        unit: Some(10.0),
        scale: 0.5,
    };
    let got = read("a.dxf", text.as_bytes(), half).unwrap();
    let Curve::Circle { radius, .. } = got.curves[1] else {
        panic!();
    };
    assert!((radius - 12.5).abs() < 1e-9);
    assert!(drawn("0 LINE 10 0 20 0 11 1 21 0").unit_guessed);
}

#[test]
fn the_bulges_of_a_polyline_go_to_either_side() {
    let light =
        drawn("0 LWPOLYLINE 90 4 70 1 10 0 20 0 10 20 20 0 42 1 10 20 20 10 10 0 20 10 42 -0.5");
    assert_eq!(kinds(&light), ["line", "arc", "line", "arc"]);
    near(arc(&light.curves[1])[0], [20.0, 5.0]);
    let furthest = |c: &Curve| c.run().iter().fold(f64::MIN, |m, p| m.max(p[0]));
    assert!((furthest(&light.curves[1]) - 25.0).abs() < 1e-6);
    assert!((furthest(&light.curves[3]) - 2.5).abs() < 1e-6);
    // The kind R12 has says the same.
    let old = drawn(
        "0 POLYLINE 66 1 70 1 0 VERTEX 10 0 20 0 0 VERTEX 10 20 20 0 42 1 0 VERTEX 10 20 20 10 0 VERTEX 10 0 20 10 42 -0.5 0 SEQEND",
    );
    assert_eq!(old.curves, light.curves);
    // Around the whole of two corners it is a circle in two halves.
    let round = drawn("0 LWPOLYLINE 90 2 70 1 10 0 20 0 42 1 10 10 20 0 42 1");
    assert_eq!(kinds(&round), ["arc", "arc"]);
    assert_eq!(
        bounds(&round.curves).map(|p| p.map(f64::round)),
        [[0.0, -5.0], [10.0, 5.0]]
    );
}

#[test]
fn a_block_is_drawn_where_it_is_placed() {
    let block = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nSLOT\n10\n1\n20\n0\n0\nARC\n10\n1\n20\n0\n40\n2\n50\n0\n51\n90\n0\nENDBLK\n0\nENDSEC\n";
    let placed = "0 INSERT 2 SLOT 10 10 20 0 50 90 0 INSERT 2 SLOT 10 0 20 0 41 -1 0 INSERT 2 SLOT 10 0 20 0 70 3 44 5 0 INSERT 2 LOST 10 0 20 0";
    let got = read("a.dxf", dxf(placed, block).as_bytes(), AS_IT_IS).unwrap();
    assert_eq!(got.curves.len(), 5);
    let [center, start, end] = arc(&got.curves[0]);
    near(center, [10.0, 0.0]);
    near(start, [10.0, 2.0]);
    near(end, [8.0, 0.0]);
    // Mirrored it still goes against the clock.
    let [_, start, end] = arc(&got.curves[1]);
    near(start, [0.0, 2.0]);
    near(end, [-2.0, 0.0]);
    let along: Vec<f64> = got.curves[2..].iter().map(|c| arc(c)[0][0]).collect();
    assert_eq!(along, [0.0, 5.0, 10.0]);
    assert_eq!(got.left, ["1 block"]);

    // One in itself, and one a thousand million times, come to an end.
    let own = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nA\n0\nINSERT\n2\nA\n0\nLINE\n11\n1\n0\nENDBLK\n0\nENDSEC\n";
    let got = read("a.dxf", dxf("0 INSERT 2 A", own).as_bytes(), AS_IT_IS).unwrap();
    assert_eq!(got.curves.len(), 12);
    let many = dxf("0 INSERT 2 SLOT 70 30000 71 30000 44 5 45 5", block);
    refused("a.dxf", &many, "more than 1500 curves");
}

#[test]
fn what_a_sketch_cannot_hold_is_followed_closely() {
    let whole = drawn("0 ELLIPSE 10 5 20 5 11 0 21 10 40 0.4 41 0 42 6.283185307179586");
    let Curve::Ellipse { major, minor, .. } = whole.curves[0] else {
        panic!("{whole:?}");
    };
    near(major, [5.0, 15.0]);
    assert!((minor - 4.0).abs() < 1e-9);

    let piece = drawn("0 ELLIPSE 10 0 20 0 11 10 21 0 40 0.5 41 0 42 1.5707963267948966");
    let (through, closed) = spline(&piece.curves[0]);
    assert!(!closed && through.len() < 20, "{}", through.len());
    near(through[0], [10.0, 0.0]);
    near(through[through.len() - 1], [0.0, 5.0]);
    assert!(piece.off > 0.0 && piece.off <= NEAR, "{}", piece.off);
    for [x, y] in piece.curves[0].run() {
        assert!(((x / 10.0).hypot(y / 5.0) - 1.0).abs() < 2.0 * NEAR / 5.0);
    }
    // A quarter of a circle as a rational spline of the second degree.
    let nurbs = drawn(
        "0 SPLINE 70 4 71 2 72 6 73 3 40 0 40 0 40 0 40 1 40 1 40 1 41 1 41 0.7071067811865476 41 1 10 10 20 0 10 10 20 10 10 0 20 10",
    );
    for p in nurbs.curves[0].run() {
        assert!((len(p) - 10.0).abs() < 2.0 * NEAR);
    }
    // A corner in it stays one.
    let cornered = drawn(
        "0 SPLINE 70 0 71 2 40 0 40 0 40 0 40 1 40 1 40 2 40 2 40 2 10 0 20 0 10 5 20 5 10 10 20 0 10 15 20 -5 10 10 20 -10",
    );
    assert_eq!(kinds(&cornered), ["spline", "spline"]);
    // One that only says where it goes through.
    let fit = drawn("0 SPLINE 71 3 74 3 11 0 21 0 11 5 21 5 11 9 21 0");
    assert_eq!(
        spline(&fit.curves[0]).0,
        [[0.0, 0.0], [5.0, 5.0], [9.0, 0.0]]
    );
}

#[test]
fn what_is_left_out_of_a_dxf_is_counted() {
    let got = drawn(
        "0 LINE 10 0 20 0 11 1 21 0 0 TEXT 1 A 0 MTEXT 1 B 0 DIMENSION 2 D 0 LINE 67 1 10 0 20 0 11 9 21 9 0 CIRCLE 40 1 210 1 220 0 230 0",
    );
    assert_eq!(kinds(&got), ["line"]);
    assert_eq!(
        got.left,
        ["2 texts", "1 dimension", "1 curve that is not flat"]
    );
    refused("a.dxf", "hello\nthere\n", "not a DXF");
    refused("a.dxf", "AutoCAD Binary DXF\r\n\x1a\0", "binary DXF");
    refused("a.dxf", &dxf("0 TEXT 1 A", ""), "only 1 text");
    refused(
        "a.dxf",
        "0\nSECTION\n2\nHEADER\n0\nENDSEC\n0\nEOF\n",
        "no ENTITIES",
    );
    refused(
        "a.dxf",
        &dxf("0 LINE 10 0 oops 0 11 1", ""),
        "line 9 is not a group code",
    );
    refused("a.png", "", "neither a .dxf nor an .svg");
    let many: Vec<String> = (0..=MOST)
        .map(|i| format!("0 LINE 10 {i} 11 {i} 21 1"))
        .collect();
    refused("a.dxf", &dxf(&many.join(" "), ""), "more than 1500 curves");
}

#[test]
fn a_picture_is_as_large_as_it_says_with_y_going_up() {
    let got = picture(r#"<path d="M10 10h20v-5l-20 0z"/>"#);
    assert_eq!(kinds(&got), ["line"; 4]);
    let Curve::Line(a, b) = got.curves[0] else {
        panic!();
    };
    near(a, [10.0, -10.0]);
    near(b, [30.0, -10.0]);
    let end = |d: &Linework| {
        let Curve::Line(_, b) = d.curves[0] else {
            panic!();
        };
        b
    };
    let line = |x: u32| format!(r#"<line x2="{x}" y2="0"/>"#);
    near(
        end(&svg(&line(10), r#"width="20cm" viewBox="0 0 100 50""#)),
        [20.0, 0.0],
    );
    // In pixels where it has no size, and in the unit that is given.
    near(end(&svg(&line(96), "")), [25.4, 0.0]);
    let as_inches = Sizing {
        unit: Some(25.4),
        scale: 2.0,
    };
    let text = format!("<svg>{}</svg>", line(3));
    near(
        end(&read("a.svg", text.as_bytes(), as_inches).unwrap()),
        [152.4, 0.0],
    );
    // Its corner is the origin wherever the picture begins; and a picture in it.
    let moved = r#"<svg x="10" y="0" width="20" height="10" viewBox="0 0 40 20"><line x1="0" x2="40"/></svg>"#;
    let got = svg(moved, r#"width="100mm" viewBox="10 0 100 50""#);
    assert_eq!(bounds(&got.curves), [[0.0, 0.0], [20.0, 0.0]]);
}

#[test]
fn circles_drawn_as_beziers_are_known() {
    let k = 0.552_284_749_8;
    let circle = format!(
        r#"<path transform="translate(20 20) scale(10)" d="M1 0C1 {k} {k} 1 0 1C-{k} 1-1 {k}-1 0C-1-{k}-{k}-1 0-1C{k}-1 1-{k} 1 0z"/>"#
    );
    let got = picture(&circle);
    let Curve::Circle { center, radius } = got.curves[0] else {
        panic!("{got:?}");
    };
    near(center, [20.0, -20.0]);
    assert!((radius - 10.0).abs() < 0.01 && got.curves.len() == 1);
    let got = picture(r#"<path d="M10 0A10 10 0 0 1 0 10"/>"#);
    let [center, start, end] = arc(&got.curves[0]);
    near(center, [0.0; 2]);
    near(start, [0.0, -10.0]);
    near(end, [10.0, 0.0]);
    // The long way round, with its flags run together.
    let got = picture(r#"<path d="M10 0a10 10 0 10-10 10"/>"#);
    near(arc(&got.curves[0])[0], [0.0; 2]);
    let [low, high] = bounds(&got.curves);
    assert!(
        low.iter().all(|v| (v + 10.0).abs() < 0.1) && high.iter().all(|v| (v - 10.0).abs() < 0.1)
    );
}

#[test]
fn smooth_curves_are_one_spline_that_stops_at_a_corner() {
    let got = picture(r#"<path d="M0 0C5 10 15 10 20 0S35-10 40 0C40 10 50 10 50 0"/>"#);
    assert_eq!(kinds(&got), ["spline", "spline"]);
    let (through, closed) = spline(&got.curves[0]);
    assert!(!closed);
    near(through[0], [0.0; 2]);
    near(through[through.len() - 1], [40.0, 0.0]);
    assert!(got.off <= NEAR, "{}", got.off);
    let egg = picture(r#"<path d="M0 0C0 20 30 20 30 0C30-30 0-30 0 0z"/>"#);
    assert!(spline(&egg.curves[0]).1 && egg.curves.len() == 1);
    // A drop comes to a point where it closes.
    let drop = picture(r#"<path d="M20 0C40 20 30 30 20 30S0 20 20 0z"/>"#);
    assert!(!spline(&drop.curves[0]).1);
    // Quadratic ones, the second by the mirrored handle of the first.
    let wave = picture(r#"<path d="M0 0q5 10 10 0t10 0"/>"#);
    let [low, high] = bounds(&wave.curves);
    assert_eq!(kinds(&wave), ["spline"]);
    assert!(
        (low[1] + 5.0).abs() < 0.05 && (high[1] - 5.0).abs() < 0.05,
        "{low:?} {high:?}"
    );
}

#[test]
fn shapes_come_through_their_groups_and_the_rest_is_named() {
    let got = picture(
        r##"<defs><circle r="3"/></defs><g transform="translate(10 0)"><g transform="rotate(90)"><rect x="0" y="0" width="20" height="10" rx="2"/></g></g><polygon points="0,0 4,0 4,4"/><ellipse cx="50" cy="20" rx="10" ry="4"/><circle style="display:none" r="1"/><text>Hi<tspan>!</tspan></text><use href="#x"/><circle r="10%"/>"##,
    );
    assert_eq!(
        kinds(&got),
        [
            "line", "arc", "line", "arc", "line", "arc", "line", "arc", "line", "line", "line",
            "ellipse"
        ]
    );
    let [low, high] = bounds(&got.curves[..8]);
    near(low, [0.0, -20.0]);
    near(high, [10.0, 0.0]);
    // Each side goes on where the corner before it ends.
    for (side, corner) in [(0, 1), (2, 3), (4, 5), (6, 7)] {
        let Curve::Line(_, b) = got.curves[side] else {
            panic!();
        };
        let [_, start, end] = arc(&got.curves[corner]);
        assert!(dist(b, start).min(dist(b, end)) < 1e-9);
    }
    assert_eq!(
        got.left,
        ["1 text", "1 copy of a symbol", "1 shape sized by the page"]
    );
    // Leaning, a circle is an ellipse.
    let got = picture(r#"<circle r="10" transform="skewX(30)"/>"#);
    let Curve::Ellipse {
        center,
        major,
        minor,
    } = got.curves[0]
    else {
        panic!();
    };
    assert!((dist(center, major) * minor - 100.0).abs() < 1e-6);
    // Mirrored, an arc still goes against the clock.
    let got = picture(r#"<path transform="scale(-1 1)" d="M10 0A10 10 0 0 1 0 10"/>"#);
    let [_, start, end] = arc(&got.curves[0]);
    near(start, [-10.0, 0.0]);
    near(end, [0.0, -10.0]);
}

#[test]
fn what_is_no_picture_is_refused() {
    for text in ["<html/>", "", "<svg><g></svg>", "<svg>", "<svg/><svg/>"] {
        refused(
            "a.svg",
            text,
            if text == "<svg/><svg/>" {
                ""
            } else {
                "not an SVG"
            },
        );
    }
    refused("a.svg", "<svg><text>A</text></svg>", "only 1 text");
    // Up to where a path cannot be read it is drawn (SVG 2, 9.5.4).
    assert_eq!(kinds(&picture(r#"<path d="M0 0L1 1L2"/>"#)), ["line"]);
    // So deep that following it by calls would end the program.
    let deep = 200_000;
    let text = format!(
        "<svg>{}<line x2=\"1\"/>{}</svg>",
        "<g>".repeat(deep),
        "</g>".repeat(deep)
    );
    assert_eq!(
        read("a.svg", text.as_bytes(), AS_IT_IS)
            .unwrap()
            .curves
            .len(),
        1
    );
}

#[test]
fn a_spline_goes_evenly_through_a_ring() {
    // The closed one against the circle its points are on.
    let through: Vec<P2> = (0..16)
        .map(|i| {
            let (s, c) = (f64::from(i) / 16.0 * TAU).sin_cos();
            [10.0 * c, 10.0 * s]
        })
        .collect();
    let ring = Curve::Spline {
        through,
        closed: true,
    };
    for p in ring.run() {
        assert!((len(p) - 10.0).abs() < 1e-3, "{p:?}");
    }
}

/// A gently bent curve is no arc, though one of a large enough radius comes near.
#[test]
fn a_flat_bezier_is_followed_as_closely_as_any() {
    let wide = |d: &str| {
        svg(
            &format!(r#"<path d="{d}"/>"#),
            r#"width="400mm" height="200mm" viewBox="0 0 400 200""#,
        )
    };
    for (d, [a, b, c, e]) in [
        (
            "M0 100C80 92 200 75 300 75",
            [[0.0, 100.0], [80.0, 92.0], [200.0, 75.0], [300.0, 75.0]],
        ),
        (
            "M0 100C100 97 200 102 300 100",
            [[0.0, 100.0], [100.0, 97.0], [200.0, 102.0], [300.0, 100.0]],
        ),
    ] {
        let got = wide(d);
        assert_eq!(kinds(&got), ["spline"], "{d}");
        assert!(got.off <= NEAR, "{d}: {}", got.off);
        let drawn: Vec<P2> = got.curves[0].run();
        for t in [0.1, 0.25, 0.5, 0.75, 0.9] {
            let p = super::pen::at(&[a, b, c, e], t);
            let near = (drawn.windows(2))
                .map(|w| {
                    let (u, v) = (
                        super::pen::sub(w[1], w[0]),
                        super::pen::sub([p[0], -p[1]], w[0]),
                    );
                    let t = ((u[0] * v[0] + u[1] * v[1]) / len(u).powi(2)).clamp(0.0, 1.0);
                    len(super::pen::sub(v, super::pen::mul(u, t)))
                })
                .fold(f64::MAX, f64::min);
            assert!(near < 0.05, "{d} at {t}: {near}");
        }
    }
    // Arcs of any turn that a program drew as Beziers stay arcs, as exact as a
    // file writes them, and go on in one.
    for deg in [5.0_f64, 30.0, 60.0, 90.0] {
        let (r, by) = (150.0, deg.to_radians());
        let k = 4.0 / 3.0 * (by / 4.0).tan() * r;
        let on = |t: f64| [r * t.cos(), r * t.sin()];
        let mut d = format!("M{:.3} {:.3}", on(0.0)[0], on(0.0)[1]);
        for i in 0..3 {
            let (s, e) = (by * f64::from(i), by * f64::from(i + 1));
            let (p, q) = (on(s), on(e));
            let all = [
                p[0] - k * s.sin(),
                p[1] + k * s.cos(),
                q[0] + k * e.sin(),
                q[1] - k * e.cos(),
                q[0],
                q[1],
            ];
            d += &format!("C{}", all.map(|v| format!("{v:.3}")).join(" "));
        }
        let got = wide(&d);
        assert_eq!(kinds(&got), ["arc"], "{deg}: {:?}", got.curves);
        let [center, start, _] = arc(&got.curves[0]);
        assert!(len(center) < 0.5, "{deg}: {center:?}");
        assert!((dist(center, start) - r).abs() < 0.5, "{deg}");
    }
}

/// The limits hold inside one thing of the file too, before it is followed.
#[test]
fn one_endless_curve_is_refused_at_once() {
    let n = 200_000;
    let mut text = String::from("0 SPLINE 70 0 71 3 40 0 40 0 40 0");
    for i in 0..n - 2 {
        text += &format!(" 40 {i}");
    }
    text += &format!(" 40 {0} 40 {0} 40 {0}", n - 3);
    for i in 0..n {
        text += &format!(" 10 {i} 20 {}", i % 2);
    }
    let started = std::time::Instant::now();
    refused("a.dxf", &dxf(&text, ""), "more than 6000 points");
    let wave = "c1 1 2 -1 3 0".repeat(n);
    let text = format!(r#"<svg><path d="M0 0{wave}"/></svg>"#);
    refused("a.svg", &text, "more than 6000 points");
    // A damaged one, placed again and again.
    let block = format!(
        "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nA\n0\nLWPOLYLINE\n{}0\nENDBLK\n0\nENDSEC\n",
        "10\n0\n20\n0\n".repeat(n)
    );
    let many = dxf("0 INSERT 2 A 70 30000 71 30000", &block);
    refused("a.dxf", &many, "more than");
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

#[test]
fn entities_of_an_svg_are_read_or_passed_over() {
    let with = |of: &str, inside: &str| {
        format!(
            r#"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
<!ENTITY ns_extend "http://ns.adobe.com/Extensibility/1.0/">
{of}]><svg xmlns:x="&ns_extend;" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">{inside}</svg>"#
        )
    };
    let drawn = |text: &str| read("a.svg", text.as_bytes(), AS_IT_IS);
    let line = r#"<path id="A &amp; B" d="M0 0L5 0"/>"#;
    assert_eq!(kinds(&drawn(&with("", line)).unwrap()), ["line"]);
    // One that nobody declared, where nothing is read.
    let odd = r#"<path x:what="&lost;" d="M0 0L5 0"/>"#;
    assert_eq!(kinds(&drawn(&with("", odd)).unwrap()), ["line"]);
    // What is read has to be known.
    let hidden = r#"<path style="&off;" d="M0 0L5 0"/><path d="&way;"/>"#;
    let known = "<!ENTITY off 'display:none'>\n<!ENTITY way \"M0 0L5 0L5 5\">\n";
    assert_eq!(
        kinds(&drawn(&with(known, hidden)).unwrap()),
        ["line", "line"]
    );
    refused("a.svg", &with("", r#"<path d="&way;"/>"#), "`&way;`");
    // One made of others made of others is not followed.
    let bomb: String = (0..40)
        .map(|i| format!("<!ENTITY a{} \"{}\">", i + 1, format!("&a{i};").repeat(10)))
        .collect();
    let bomb = format!("<!ENTITY a0 \"M0 0L1 1\">{bomb}");
    refused("a.svg", &with(&bomb, r#"<path d="&a40;"/>"#), "`&a40;`");
    let long = format!("<!ENTITY a \"{}\">", "1".repeat(4000));
    let times = format!(r#"<path d="{}"/>"#, "&a;".repeat(1_000_000));
    refused("a.svg", &with(&long, &times), "is too long");
}

#[test]
fn a_dxf_ends_where_it_says() {
    let text = dxf("0 LINE 10 0 20 0 11 1 21 0", "");
    for end in [
        "\n",
        "\n\n",
        "\n\n\n",
        "  \n\nleft over\nby a program\nhere\n",
        "\u{1a}",
    ] {
        let got = read("a.dxf", format!("{text}{end}").as_bytes(), AS_IT_IS);
        assert_eq!(kinds(&got.unwrap()), ["line"], "{end:?}");
    }
    // Cut off, with blank lines after it.
    let cut = text.replace("0\nEOF\n", "");
    for end in ["", "\n", "\n\n", "\n\n\n"] {
        let got = read("a.dxf", format!("{cut}{end}").as_bytes(), AS_IT_IS);
        assert_eq!(kinds(&got.unwrap()), ["line"], "{end:?}");
    }
}
