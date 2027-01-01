//! Reads the curves of a DXF drawing, as text, of R12 or later: lines, circles,
//! arcs, ellipses, polylines with their bulges, B-splines, and what is placed
//! as a block. The file is pairs of lines, a group code and a value, as
//! Autodesk's *DXF Reference* has them. Flat: a third coordinate is not looked
//! at. Of the layers it does not matter which are switched off.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use super::pen::{Affine, Called, P2, Pen, add, after, len, mul, on, sub};
use super::{Linework, Sizing};

type Pair<'a> = (i32, &'a str);

/// A thing in the drawing: what follows a pair of code 0.
struct Thing<'a> {
    kind: &'a str,
    pairs: &'a [Pair<'a>],
}

struct Block<'a> {
    base: P2,
    things: Vec<Thing<'a>>,
}

type Blocks<'a> = BTreeMap<&'a str, Block<'a>>;

/// Blocks in blocks go no deeper.
const DEEP: u32 = 12;

/// `$INSUNITS`, in mm.
fn unit(code: &str) -> Option<f64> {
    Some(match code.parse::<i32>().ok()? {
        1 => 25.4,
        2 => 304.8,
        4 => 1.0,
        5 => 10.0,
        6 => 1000.0,
        8 => 25.4e-6,
        9 => 0.0254,
        10 => 914.4,
        13 => 1e-3,
        14 => 100.0,
        _ => return None,
    })
}

/// What a person calls what is left out.
fn called(kind: &str) -> Called {
    match kind {
        "TEXT" | "MTEXT" | "ATTRIB" | "ATTDEF" => ("text", "texts"),
        "DIMENSION" | "ARC_DIMENSION" => ("dimension", "dimensions"),
        "HATCH" | "MPOLYGON" => ("hatch", "hatches"),
        "LEADER" | "MULTILEADER" => ("leader", "leaders"),
        "IMAGE" | "WIPEOUT" => ("picture", "pictures"),
        "3DFACE" => ("3D face", "3D faces"),
        "3DSOLID" | "BODY" | "SURFACE" => ("3D solid", "3D solids"),
        "MESH" => ("3D mesh", "3D meshes"),
        "REGION" => ("region", "regions"),
        "SOLID" | "TRACE" => ("filled shape", "filled shapes"),
        "POINT" => ("point", "points"),
        "XLINE" | "RAY" => ("endless line", "endless lines"),
        "MLINE" => ("multiple line", "multiple lines"),
        "TOLERANCE" => ("tolerance frame", "tolerance frames"),
        _ => ("thing of another kind", "things of other kinds"),
    }
}

pub fn read(text: &str, size: Sizing) -> Result<Linework, String> {
    if text.starts_with("AutoCAD Binary DXF") {
        return Err("it is a binary DXF: save it as an ASCII DXF".to_owned());
    }
    let pairs = pairs(text)?;
    let sections = sections(&pairs);
    let drawn = sections.get("ENTITIES");
    let drawn = drawn.ok_or("it has no ENTITIES section, so there is no curve in it")?;
    let header = sections.get("HEADER").copied().unwrap_or_default();
    let says = (header.windows(2))
        .find(|w| w[0] == (9, "$INSUNITS"))
        .and_then(|w| unit(w[1].1));
    let k = size.unit.or(says).unwrap_or(1.0) * size.scale;

    let mut blocks = Blocks::new();
    let mut open: Option<&str> = None;
    for t in things(sections.get("BLOCKS").copied().unwrap_or_default()) {
        match (t.kind, open) {
            ("BLOCK", _) => {
                let (base, name) = (t.place(10), t.word(2));
                let things = Vec::new();
                blocks.insert(name, Block { base, things });
                open = Some(name);
            }
            ("ENDBLK", _) => open = None,
            (_, Some(name)) => {
                if let Some(b) = blocks.get_mut(name) {
                    b.things.push(t);
                }
            }
            _ => {}
        }
    }
    let mut pen = Pen::default();
    let by = [k, 0.0, 0.0, k, 0.0, 0.0];
    draw(&mut pen, &things(drawn), &by, &blocks, 0)?;
    pen.look()?;
    Ok(Linework {
        left: pen.left(),
        curves: pen.curves,
        unit_guessed: size.unit.is_none() && says.is_none(),
        off: pen.off,
    })
}

fn pairs(text: &str) -> Result<Vec<Pair<'_>>, String> {
    // A line ends as Windows, Unix or an old Mac ends one.
    let old = !text.contains('\n');
    // Some programs leave blank lines at the end, and some put a control
    // character there.
    let text = text.trim_end_matches(|c: char| c.is_whitespace() || c == '\u{1a}');
    let mut lines = text.split(if old { '\r' } else { '\n' });
    let mut pairs = Vec::new();
    let mut n = 1;
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        let Ok(code) = code.trim().parse::<i32>() else {
            return Err(match pairs.len() < 2 {
                true => "it is not a DXF drawing".to_owned(),
                false => format!("it is damaged: line {n} is not a group code"),
            });
        };
        pairs.push((code, value.trim()));
        if pairs.last() == Some(&(0, "EOF")) {
            break;
        }
        n += 2;
    }
    Ok(pairs)
}

fn sections<'a>(pairs: &'a [Pair<'a>]) -> BTreeMap<&'a str, &'a [Pair<'a>]> {
    let mut all = BTreeMap::new();
    let mut open: Option<(&str, usize)> = None;
    for (i, p) in pairs.iter().enumerate() {
        match *p {
            (0, "SECTION") => {
                let name = pairs.get(i + 1).map_or("", |p| p.1);
                open = Some((name, (i + 2).min(pairs.len())));
            }
            (0, "ENDSEC") => {
                if let Some((name, from)) = open.take() {
                    all.insert(name, &pairs[from.min(i)..i]);
                }
            }
            _ => {}
        }
    }
    // A file that was cut off has what it has.
    if let Some((name, from)) = open {
        all.insert(name, &pairs[from..]);
    }
    all
}

fn things<'a>(pairs: &'a [Pair<'a>]) -> Vec<Thing<'a>> {
    let starts: Vec<usize> = (pairs.iter().enumerate())
        .filter(|(_, p)| p.0 == 0)
        .map(|(i, _)| i)
        .collect();
    (starts.iter().enumerate())
        .map(|(n, i)| Thing {
            kind: pairs[*i].1,
            pairs: &pairs[i + 1..starts.get(n + 1).copied().unwrap_or(pairs.len())],
        })
        .collect()
}

impl<'a> Thing<'a> {
    fn word(&self, code: i32) -> &'a str {
        (self.pairs.iter())
            .find(|p| p.0 == code)
            .map_or("", |p| p.1)
    }

    fn given(&self, code: i32) -> Option<f64> {
        self.word(code).parse().ok().filter(|v: &f64| v.is_finite())
    }

    fn num(&self, code: i32) -> f64 {
        self.given(code).unwrap_or(0.0)
    }

    fn flag(&self, bits: i32) -> bool {
        (self.num(70) as i32) & bits != 0
    }

    fn all(&self, code: i32) -> Vec<f64> {
        (self.pairs.iter())
            .filter(|p| p.0 == code)
            .map(|p| p.1.parse().unwrap_or(0.0))
            .collect()
    }

    /// A place: the code of its y is ten higher than that of its x.
    fn place(&self, code: i32) -> P2 {
        [self.num(code), self.num(code + 10)]
    }

    fn places(&self, code: i32) -> Vec<P2> {
        let y = self.all(code + 10);
        (self.all(code).into_iter().enumerate())
            .map(|(i, x)| [x, y.get(i).copied().unwrap_or(0.0)])
            .collect()
    }
}

fn draw(
    pen: &mut Pen,
    list: &[Thing<'_>],
    by: &Affine,
    blocks: &Blocks<'_>,
    deep: u32,
) -> Result<(), String> {
    let mut list = list.iter().peekable();
    while let Some(t) = list.next() {
        pen.look()?;
        pen.weigh(t.pairs.len());
        // On a sheet of the layout, not in the drawing.
        if t.num(67) == 1.0 {
            continue;
        }
        // Its places are in axes of its own, by the way it is seen from
        // (DXF Reference, Object Coordinate Systems). These three have the
        // drawing's.
        let own = !matches!(t.kind, "LINE" | "ELLIPSE" | "SPLINE");
        let up = t.given(230).unwrap_or(1.0);
        if (own || t.kind == "ELLIPSE") && t.num(210).hypot(t.num(220)) > 1e-6 {
            pen.leave(("curve that is not flat", "curves that are not flat"));
            continue;
        }
        let m = match own && up < 0.0 {
            // Looked at from behind, x goes the other way.
            true => after(by, &[-1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
            false => *by,
        };
        match t.kind {
            "LINE" => pen.line(on(&m, t.place(10)), on(&m, t.place(11))),
            "CIRCLE" | "ARC" => {
                let r = t.num(40);
                let (from, by) = match t.kind {
                    "ARC" => {
                        let (a, b) = (t.num(50).to_radians(), t.num(51).to_radians());
                        (a, sweep(a, b))
                    }
                    _ => (0.0, TAU),
                };
                pen.round(&m, t.place(10), [[r, 0.0], [0.0, r]], from, by);
            }
            "ELLIPSE" => {
                let u = t.place(11);
                let k = t.given(40).unwrap_or(1.0) * if up < 0.0 { -1.0 } else { 1.0 };
                let (from, to) = (t.num(41), t.given(42).unwrap_or(TAU));
                let v = [-u[1] * k, u[0] * k];
                pen.round(&m, t.place(10), [u, v], from, sweep(from, to));
            }
            "LWPOLYLINE" => {
                // A bulge comes after the corner it leaves from.
                let mut corners: Vec<(P2, f64)> = Vec::new();
                for (code, v) in t.pairs {
                    let v = v.parse().unwrap_or(0.0);
                    match (code, corners.last_mut()) {
                        (10, _) => corners.push(([v, 0.0], 0.0)),
                        (20, Some(c)) => c.0[1] = v,
                        (42, Some(c)) => c.1 = v,
                        _ => {}
                    }
                }
                polyline(pen, &m, &corners, t.flag(1));
            }
            "POLYLINE" => {
                let mut corners = Vec::new();
                while let Some(v) = list.next_if(|t| t.kind == "VERTEX") {
                    pen.weigh(v.pairs.len() + 1);
                    // What holds a fitted curve is not on it.
                    if !v.flag(16) {
                        corners.push((v.place(10), v.num(42)));
                    }
                }
                match t.flag(16 | 64) {
                    true => pen.leave(called("MESH")),
                    false => polyline(pen, &m, &corners, t.flag(1)),
                }
            }
            "SPLINE" => spline(pen, &m, t),
            "INSERT" => {
                let Some(b) = blocks.get(t.word(2)).filter(|_| deep < DEEP) else {
                    pen.leave(("block", "blocks"));
                    continue;
                };
                let [x, y] = t.place(10);
                let (s, c) = t.num(50).to_radians().sin_cos();
                let turn = after(&m, &[c, s, -s, c, x, y]);
                let back = [1.0, 0.0, 0.0, 1.0, -b.base[0], -b.base[1]];
                let (sx, sy) = (t.given(41).unwrap_or(1.0), t.given(42).unwrap_or(1.0));
                let times = |code: i32| t.num(code).max(1.0) as u32;
                for row in 0..times(71) {
                    for col in 0..times(70) {
                        pen.look()?;
                        let (x, y) = (f64::from(col) * t.num(44), f64::from(row) * t.num(45));
                        let step = after(&[sx, 0.0, 0.0, sy, x, y], &back);
                        draw(pen, &b.things, &after(&turn, &step), blocks, deep + 1)?;
                    }
                }
            }
            "SEQEND" | "VIEWPORT" | "VERTEX" | "ACAD_PROXY_ENTITY" => {}
            kind => pen.leave(called(kind)),
        }
    }
    Ok(())
}

/// From one angle on to another, against the clock.
fn sweep(a: f64, b: f64) -> f64 {
    let d = (b - a).rem_euclid(TAU);
    if d <= 1e-9 { d + TAU } else { d }
}

fn polyline(pen: &mut Pen, m: &Affine, corners: &[(P2, f64)], closed: bool) {
    let n = corners.len();
    let sides = if closed && n > 1 {
        n
    } else {
        n.saturating_sub(1)
    };
    for i in 0..sides {
        let ((a, bulge), (b, _)) = (corners[i], corners[(i + 1) % n]);
        if bulge.abs() < 1e-9 || a == b {
            pen.line(on(m, a), on(m, b));
            continue;
        }
        // The bulge is the tangent of a quarter of the angle the arc goes
        // through, more than 0 where it turns left.
        let chord = sub(b, a);
        let k = (1.0 - bulge * bulge) / (4.0 * bulge);
        let c = add(mul(add(a, b), 0.5), [-k * chord[1], k * chord[0]]);
        let out = sub(a, c);
        let r = len(out);
        let from = out[1].atan2(out[0]);
        pen.round(m, c, [[r, 0.0], [0.0, r]], from, 4.0 * bulge.atan());
    }
}

/// A B-spline by its control points, or by the places it goes through where it
/// has only those.
fn spline(pen: &mut Pen, m: &Affine, t: &Thing<'_>) {
    let degree = t.given(71).unwrap_or(3.0).clamp(1.0, 25.0) as usize;
    let (knots, weights) = (t.all(40), t.all(41));
    let points: Vec<P2> = t.places(10).into_iter().map(|p| on(m, p)).collect();
    let n = points.len();
    let rising = knots.windows(2).all(|w| w[0] <= w[1]);
    if n <= degree || knots.len() != n + degree + 1 || !rising {
        let mut fit: Vec<P2> = t.places(11).into_iter().map(|p| on(m, p)).collect();
        fit.dedup();
        return match fit.len() {
            0 | 1 => pen.leave(("damaged spline", "damaged splines")),
            2 => pen.line(fit[0], fit[1]),
            _ => pen.spline(fit),
        };
    }
    if degree == 1 {
        return pen.run(&points, false);
    }
    let weighted: Vec<[f64; 3]> = (points.iter().enumerate())
        .map(|(i, p)| {
            let given = (weights.len() == n).then(|| weights[i]);
            let w = given.filter(|w| *w > 0.0).unwrap_or(1.0);
            [p[0] * w, p[1] * w, w]
        })
        .collect();
    // Stretches between knots; a knot that is there `degree` times is a corner.
    let mut stops = knots[degree..=n].to_vec();
    stops.dedup();
    let mut run: Vec<super::pen::Stretch<'_>> = Vec::new();
    for (i, w) in stops.windows(2).enumerate() {
        let (from, to) = (w[0], w[1]);
        let (knots, weighted) = (&knots, &weighted);
        // The stretch is the one from `from` on, also at its far end. The knots
        // rise.
        let above = knots.partition_point(|k| *k <= from);
        if i > 0 && above - knots.partition_point(|k| *k < from) >= degree {
            pen.smooth(&std::mem::take(&mut run));
        }
        let span = above - 1;
        run.push(Box::new(move |u| {
            on_spline(degree, knots, weighted, span, from + (to - from) * u)
        }));
    }
    pen.smooth(&run);
}

/// A place on a B-spline whose points are weighted, by de Boor's rule, between
/// the knots `span` and `span + 1`.
fn on_spline(degree: usize, knots: &[f64], points: &[[f64; 3]], span: usize, t: f64) -> P2 {
    let first = span - degree;
    let mut d = points[first..=span].to_vec();
    for r in 1..=degree {
        for j in (r..=degree).rev() {
            let (low, high) = (knots[first + j], knots[first + j + degree + 1 - r]);
            let a = if high > low {
                (t - low) / (high - low)
            } else {
                0.0
            };
            d[j] = [0, 1, 2].map(|c| (1.0 - a) * d[j - 1][c] + a * d[j][c]);
        }
    }
    let [x, y, w] = d[degree];
    [x / w, y / w]
}
