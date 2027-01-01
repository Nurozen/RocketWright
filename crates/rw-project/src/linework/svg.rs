//! Reads the outlines of an SVG picture: paths and the basic shapes, moved and
//! sized as the groups they are in say. *SVG 2*, W3C: chapters 8 (coordinate
//! systems and units), 9 (paths) and 10 (basic shapes), appendix B.2.4 (the arc
//! from its ends). Its y goes down, and a sketch's goes up.

use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, TAU};

use quick_xml::Reader;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};

use super::pen::{Affine, Called, Cubic, P2, Pen, STAY, add, after, mul, on, sub};
use super::{Linework, Sizing};

/// A CSS pixel, which is the unit of a picture that does not say how large it
/// is, in mm.
const PX: f64 = 25.4 / 96.0;

/// What holds drawings that are only used elsewhere, or none.
const ASIDE: [&str; 17] = [
    "defs",
    "symbol",
    "clipPath",
    "mask",
    "marker",
    "pattern",
    "linearGradient",
    "radialGradient",
    "filter",
    "style",
    "title",
    "desc",
    "metadata",
    "script",
    "namedview",
    "animate",
    "animateTransform",
];

fn called(name: &str) -> Option<Called> {
    Some(match name {
        "text" => ("text", "texts"),
        "image" => ("picture", "pictures"),
        "use" => ("copy of a symbol", "copies of symbols"),
        "foreignObject" => ("piece of another document", "pieces of other documents"),
        _ => return None,
    })
}

type Attrs = BTreeMap<String, String>;

/// What a file declares, `<!ENTITY name "text">`: some programs write their
/// addresses and styles so.
type Entities = BTreeMap<String, String>;

/// The longest text an entity has that is kept, and the most of them.
const ENTITY: usize = 4096;
const ENTITIES: usize = 1000;
/// The longest attribute with its entities put in, when it has any.
const FILLED: usize = 1 << 20;

/// What the reader reads and cannot do without. An attribute that holds an
/// unknown entity is passed over when it is none of these.
const READ: [&str; 18] = [
    "d",
    "points",
    "transform",
    "viewBox",
    "display",
    "x",
    "y",
    "width",
    "height",
    "r",
    "rx",
    "ry",
    "cx",
    "cy",
    "x1",
    "y1",
    "x2",
    "y2",
];

pub fn read(text: &str, size: Sizing) -> Result<Linework, String> {
    let damaged = || "it is not an SVG picture, or it is damaged".to_owned();
    let mut reader = Reader::from_str(text);
    let mut pen = Pen::default();
    // The transform in force in each element that is open.
    let mut open: Vec<Affine> = Vec::new();
    let mut seen = false;
    let mut entities = Entities::new();
    loop {
        let (e, empty) = match reader.read_event().map_err(|_| damaged())? {
            Event::Start(e) => (e, false),
            Event::Empty(e) => (e, true),
            Event::End(_) => {
                open.pop();
                continue;
            }
            Event::Eof => break,
            Event::DocType(d) => {
                entities = declared(d.as_ref());
                continue;
            }
            _ => continue,
        };
        pen.look()?;
        let name = e.local_name().as_ref().to_owned();
        let attrs = attributes(&e, &entities, damaged)?;
        let by = match open.last() {
            None if seen || name != "svg" => return Err(damaged()),
            None => {
                seen = true;
                page(&attrs, size)
            }
            Some(_) if ASIDE.contains(&name.as_str()) || hidden(&attrs) => {
                if !empty {
                    reader.read_to_end(e.name()).map_err(|_| damaged())?;
                }
                continue;
            }
            Some(by) => {
                let m = after(by, &transform(attrs.get("transform")));
                match name.as_str() {
                    "svg" => inner(&m, &attrs),
                    _ => {
                        shape(&mut pen, &m, &name, &attrs);
                        m
                    }
                }
            }
        };
        if !empty {
            open.push(by);
        }
    }
    if !seen || !open.is_empty() {
        return Err(damaged());
    }
    pen.look()?;
    Ok(Linework {
        left: pen.left(),
        curves: pen.curves,
        unit_guessed: false,
        off: pen.off,
    })
}

/// The entities of a document type that are plain text. One made of others is
/// not kept: a few of those can stand for more text than there is room for.
fn declared(doctype: &str) -> Entities {
    let one = |s: &str| {
        let (name, rest) = s.trim_start().split_once(char::is_whitespace)?;
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|q| matches!(q, '"' | '\''))?;
        let (text, _) = rest[1..].split_once(quote)?;
        let plain = text.len() <= ENTITY && !text.contains(['&', '<']);
        plain.then(|| (name.to_owned(), text.to_owned()))
    };
    let all = doctype.split("<!ENTITY").skip(1);
    all.filter_map(one).take(ENTITIES).collect()
}

fn attributes(
    e: &BytesStart<'_>,
    entities: &Entities,
    damaged: impl Fn() -> String,
) -> Result<Attrs, String> {
    let mut all = Attrs::new();
    let text_of = |name: &str| {
        resolve_predefined_entity(name).or_else(|| entities.get(name).map(String::as_str))
    };
    // That none is there twice is not worth looking at each for each.
    for a in e.attributes().with_checks(false) {
        let a = a.map_err(|_| damaged())?;
        let key = a.key.as_ref();
        let names = || {
            let after = a.value.split('&').skip(1);
            after.map(|s| s.split(';').next().unwrap_or(s))
        };
        let long: usize = names().filter_map(text_of).map(str::len).sum();
        if long > FILLED {
            return Err(format!("its `{key}` is too long with its entities put in"));
        }
        let version = quick_xml::XmlVersion::Implicit1_0;
        match a.normalized_value_with(version, 1, text_of) {
            Ok(v) => {
                all.insert(key.to_owned(), v.into_owned());
            }
            Err(_) if !READ.contains(&key) => {}
            Err(_) => {
                let lost = names().find(|n| !n.starts_with('#') && text_of(n).is_none());
                return Err(lost.map_or_else(&damaged, |n| {
                    let n: String = n.chars().take(40).collect();
                    format!("`&{n};` in its `{key}` is not text that it declares")
                }));
            }
        }
    }
    Ok(all)
}

fn hidden(a: &Attrs) -> bool {
    a.get("display").is_some_and(|d| d.trim() == "none")
        || a.get("style").is_some_and(|s| {
            s.split(';')
                .filter_map(|d| d.split_once(':'))
                .any(|(k, v)| k.trim() == "display" && v.trim().starts_with("none"))
        })
}

/// A length in mm; none for a share of the page.
fn length(a: &Attrs, key: &str) -> Option<f64> {
    let s = a.get(key)?.trim();
    let end = s
        .char_indices()
        .find(|(i, c)| {
            let exponent = matches!(c, 'e' | 'E')
                && s[i + 1..].starts_with(|n: char| n.is_ascii_digit() || n == '-' || n == '+');
            !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+') || exponent)
        })
        .map_or(s.len(), |(i, _)| i);
    let k = match s[end..].trim().to_ascii_lowercase().as_str() {
        "" | "px" => PX,
        "mm" => 1.0,
        "cm" => 10.0,
        "q" => 0.25,
        "in" => 25.4,
        "pt" => 25.4 / 72.0,
        "pc" => 25.4 / 6.0,
        _ => return None,
    };
    let v: f64 = s[..end].parse().ok()?;
    v.is_finite().then_some(v * k)
}

/// `viewBox`, and how wide and high it is drawn for each unit of it, mm by the
/// `width` and `height` beside it.
fn view(a: &Attrs) -> Option<([f64; 4], Option<[f64; 2]>)> {
    let v = numbers(a.get("viewBox").map_or("", String::as_str));
    let [x, y, w, h] = v[..] else { return None };
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let by = |key: &str, of: f64| length(a, key).filter(|l| *l > 0.0).map(|l| l / of);
    let k = match (by("width", w), by("height", h)) {
        (None, None) => None,
        (Some(k), None) | (None, Some(k)) => Some([k, k]),
        (Some(x), Some(y)) => {
            // Without this it is as large as fits, and stays in proportion.
            let stretched =
                (a.get("preserveAspectRatio")).is_some_and(|p| p.trim().starts_with("none"));
            Some(if stretched { [x, y] } else { [x.min(y); 2] })
        }
    };
    Some(([x, y, w, h], k))
}

/// The upper left corner of the picture is the origin, and y goes up.
fn page(a: &Attrs, size: Sizing) -> Affine {
    let (from, own) = match view(a) {
        Some(([x, y, ..], k)) => ([x, y], k.unwrap_or([PX; 2])),
        None => ([0.0; 2], [PX; 2]),
    };
    let [x, y] = size.unit.map_or(own, |u| [u; 2]).map(|k| k * size.scale);
    [x, 0.0, 0.0, -y, -x * from[0], y * from[1]]
}

/// A picture in the picture.
fn inner(m: &Affine, a: &Attrs) -> Affine {
    let at = |key: &str| length(a, key).unwrap_or(0.0) / PX;
    let (at, scale) = match view(a) {
        Some(([x, y, ..], k)) => {
            let [kx, ky] = k.map_or([1.0; 2], |k| k.map(|k| k / PX));
            ([at("x") - kx * x, at("y") - ky * y], [kx, ky])
        }
        None => ([at("x"), at("y")], [1.0; 2]),
    };
    after(m, &[scale[0], 0.0, 0.0, scale[1], at[0], at[1]])
}

fn shape(pen: &mut Pen, m: &Affine, name: &str, a: &Attrs) {
    const SIZES: [&str; 13] = [
        "x", "y", "width", "height", "r", "rx", "ry", "cx", "cy", "x1", "y1", "x2", "y2",
    ];
    let n = |key: &str| length(a, key).unwrap_or(0.0) / PX;
    let measured = matches!(name, "line" | "circle" | "ellipse" | "rect");
    if measured && (SIZES.iter().filter_map(|k| a.get(*k))).any(|v| v.contains('%')) {
        return pen.leave(("shape sized by the page", "shapes sized by the page"));
    }
    match name {
        "path" => path(pen, m, a.get("d").map_or("", String::as_str)),
        "line" => pen.line(on(m, [n("x1"), n("y1")]), on(m, [n("x2"), n("y2")])),
        "circle" | "ellipse" => {
            let (rx, ry) = match name {
                "circle" => (n("r"), n("r")),
                // One that is not given is as the other.
                _ => (
                    if a.contains_key("rx") {
                        n("rx")
                    } else {
                        n("ry")
                    },
                    if a.contains_key("ry") {
                        n("ry")
                    } else {
                        n("rx")
                    },
                ),
            };
            if rx > 0.0 && ry > 0.0 {
                pen.round(m, [n("cx"), n("cy")], [[rx, 0.0], [0.0, ry]], 0.0, TAU);
            }
        }
        "polyline" | "polygon" => {
            let v = numbers(a.get("points").map_or("", String::as_str));
            let points: Vec<P2> = v.as_chunks().0.iter().map(|p| on(m, *p)).collect();
            pen.run(&points, name == "polygon");
        }
        "rect" => {
            let [x, y, w, h] = ["x", "y", "width", "height"].map(n);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let rx = if a.contains_key("rx") {
                n("rx")
            } else {
                n("ry")
            };
            let ry = if a.contains_key("ry") {
                n("ry")
            } else {
                n("rx")
            };
            let (rx, ry) = (rx.clamp(0.0, w / 2.0), ry.clamp(0.0, h / 2.0));
            let (rx, ry) = if rx > 0.0 && ry > 0.0 {
                (rx, ry)
            } else {
                (0.0, 0.0)
            };
            // In turn: a side, and the corner after it.
            let (r, b) = (x + w, y + h);
            let sides = [
                ([x + rx, y], [r - rx, y], [r - rx, y + ry]),
                ([r, y + ry], [r, b - ry], [r - rx, b - ry]),
                ([r - rx, b], [x + rx, b], [x + rx, b - ry]),
                ([x, b - ry], [x, y + ry], [x + rx, y + ry]),
            ];
            for (k, (from, to, middle)) in (-1_i32..).zip(sides) {
                pen.line(on(m, from), on(m, to));
                if rx > 0.0 {
                    let half = [[rx, 0.0], [0.0, ry]];
                    pen.round(m, middle, half, f64::from(k) * FRAC_PI_2, FRAC_PI_2);
                }
            }
        }
        _ => {
            if let Some(what) = called(name) {
                pen.leave(what);
            }
        }
    }
}

fn transform(s: Option<&String>) -> Affine {
    let mut m = STAY;
    for one in s.map_or("", String::as_str).split(')') {
        let Some((name, args)) = one.split_once('(') else {
            continue;
        };
        let v = numbers(args);
        let n = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let (sin, cos) = n(0).to_radians().sin_cos();
        let step = match name.trim_matches(|c: char| c == ',' || c.is_whitespace()) {
            "matrix" if v.len() == 6 => [v[0], v[1], v[2], v[3], v[4], v[5]],
            "translate" => [1.0, 0.0, 0.0, 1.0, n(0), n(1)],
            "scale" => [n(0), 0.0, 0.0, v.get(1).copied().unwrap_or(n(0)), 0.0, 0.0],
            "rotate" => {
                let (x, y) = (n(1), n(2));
                after(&[cos, sin, -sin, cos, x, y], &[1.0, 0.0, 0.0, 1.0, -x, -y])
            }
            "skewX" => [1.0, 0.0, n(0).to_radians().tan(), 1.0, 0.0, 0.0],
            "skewY" => [1.0, n(0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => continue,
        };
        m = after(&m, &step);
    }
    m
}

/// Takes one number after another out of a text in which they need nothing
/// between them: `10-5.5.5` is three.
struct Numbers<'a>(&'a str);

impl Numbers<'_> {
    fn gap(&mut self) {
        self.0 = (self.0).trim_start_matches(|c: char| c == ',' || c.is_whitespace());
    }

    fn next(&mut self) -> Option<f64> {
        self.gap();
        let b = self.0.as_bytes();
        let digits =
            |from: usize| from + b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        let sign = |i: usize| i + usize::from(matches!(b.get(i), Some(b'+' | b'-')));
        let start = sign(0);
        let mut end = digits(start);
        let mut any = end > start;
        if b.get(end) == Some(&b'.') {
            let more = digits(end + 1);
            any |= more > end + 1;
            end = more;
        }
        if !any {
            return None;
        }
        if matches!(b.get(end), Some(b'e' | b'E')) {
            let from = sign(end + 1);
            let more = digits(from);
            if more > from {
                end = more;
            }
        }
        let v = self.0[..end].parse().ok()?;
        self.0 = &self.0[end..];
        Some(v)
    }

    /// A flag of an arc is one digit, and can run into what is after it.
    fn flag(&mut self) -> Option<bool> {
        self.gap();
        let set = self.0.starts_with('1');
        self.0 = self.0.strip_prefix(['0', '1'])?;
        Some(set)
    }

    fn pair(&mut self) -> Option<P2> {
        Some([self.next()?, self.next()?])
    }
}

fn numbers(s: &str) -> Vec<f64> {
    let mut left = Numbers(s);
    std::iter::from_fn(|| left.next()).collect()
}

/// Draws a path, up to where it cannot be read.
fn path(pen: &mut Pen, m: &Affine, d: &str) {
    let mut walk = Walk {
        pen,
        m,
        at: [0.0; 2],
        start: [0.0; 2],
        handle: None,
        curves: Vec::new(),
    };
    let mut left = Numbers(d);
    let mut key = None;
    loop {
        left.gap();
        let Some(c) = left.0.chars().next() else {
            break;
        };
        if c.is_ascii_alphabetic() {
            left.0 = &left.0[1..];
            key = Some(c);
            if c.eq_ignore_ascii_case(&'z') {
                walk.straight(walk.start);
                // A number cannot follow.
                key = None;
                continue;
            }
        }
        if key.is_none_or(|k| walk.step(k, &mut left).is_none()) {
            break;
        }
        // More places after that of a move are lines.
        key = key.map(|k| match k {
            'm' => 'l',
            'M' => 'L',
            k => k,
        });
    }
    walk.flush();
}

/// What the next smooth curve mirrors: the last handle, of a cubic or of a
/// quadratic one.
#[derive(Clone, Copy)]
enum Handle {
    Cubic(P2),
    Quadratic(P2),
}

struct Walk<'a> {
    pen: &'a mut Pen,
    m: &'a Affine,
    at: P2,
    start: P2,
    handle: Option<Handle>,
    curves: Vec<Cubic>,
}

impl Walk<'_> {
    fn flush(&mut self) {
        let all: Vec<Cubic> = (self.curves.drain(..))
            .map(|c| c.map(|p| on(self.m, p)))
            .collect();
        self.pen.beziers(&all);
    }

    fn straight(&mut self, to: P2) {
        self.flush();
        self.pen.line(on(self.m, self.at), on(self.m, to));
        self.at = to;
        self.handle = None;
    }

    fn cubic(&mut self, a: P2, b: P2, to: P2) {
        self.curves.push([self.at, a, b, to]);
        self.handle = Some(Handle::Cubic(b));
        self.at = to;
    }

    fn quadratic(&mut self, q: P2, to: P2) {
        let third = |e: P2| add(e, mul(sub(q, e), 2.0 / 3.0));
        self.curves.push([self.at, third(self.at), third(to), to]);
        self.handle = Some(Handle::Quadratic(q));
        self.at = to;
    }

    /// One more of the command `key`; nothing when its numbers are not there.
    fn step(&mut self, key: char, left: &mut Numbers<'_>) -> Option<()> {
        let from = self.at;
        let near = key.is_ascii_lowercase();
        let base = if near { from } else { [0.0; 2] };
        let mirrored = |h: P2| sub(mul(from, 2.0), h);
        let place = |left: &mut Numbers<'_>| left.pair().map(|p| add(base, p));
        match key.to_ascii_lowercase() {
            'm' => {
                let to = place(left)?;
                self.flush();
                (self.at, self.start, self.handle) = (to, to, None);
            }
            'l' => {
                let to = place(left)?;
                self.straight(to);
            }
            'h' => {
                let x = left.next()?;
                self.straight([base[0] + x, from[1]]);
            }
            'v' => {
                let y = left.next()?;
                self.straight([from[0], base[1] + y]);
            }
            'c' => {
                let (a, b, to) = (place(left)?, place(left)?, place(left)?);
                self.cubic(a, b, to);
            }
            's' => {
                let (b, to) = (place(left)?, place(left)?);
                let a = match self.handle {
                    Some(Handle::Cubic(h)) => mirrored(h),
                    _ => from,
                };
                self.cubic(a, b, to);
            }
            'q' => {
                let (q, to) = (place(left)?, place(left)?);
                self.quadratic(q, to);
            }
            't' => {
                let to = place(left)?;
                let q = match self.handle {
                    Some(Handle::Quadratic(h)) => mirrored(h),
                    _ => from,
                };
                self.quadratic(q, to);
            }
            'a' => {
                let (r, deg) = (left.pair()?, left.next()?);
                let (large, sweep) = (left.flag()?, left.flag()?);
                let to = place(left)?;
                self.flush();
                arc(self.pen, self.m, [from, to], r, deg, large, sweep);
                (self.at, self.handle) = (to, None);
            }
            _ => return None,
        }
        Some(())
    }
}

/// From its two ends to its centre (SVG 2, B.2.4, with B.2.5 for a radius that
/// is none or too small).
fn arc(pen: &mut Pen, m: &Affine, [a, b]: [P2; 2], r: P2, deg: f64, large: bool, sweep: bool) {
    let [rx, ry] = r.map(f64::abs);
    if rx < 1e-12 || ry < 1e-12 {
        return pen.line(on(m, a), on(m, b));
    }
    let (sin, cos) = deg.to_radians().sin_cos();
    let half = mul(sub(a, b), 0.5);
    let (x, y) = (cos * half[0] + sin * half[1], cos * half[1] - sin * half[0]);
    if x.hypot(y) < 1e-12 {
        return;
    }
    let grow = (x / rx).hypot(y / ry).max(1.0);
    let (rx, ry) = (rx * grow, ry * grow);
    let over = (x * ry).powi(2) + (y * rx).powi(2);
    let side = if large == sweep { -1.0 } else { 1.0 };
    let k = side * (((rx * ry).powi(2) - over).max(0.0) / over).sqrt();
    let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
    let middle = mul(add(a, b), 0.5);
    let c = add(middle, [cos * cx - sin * cy, sin * cx + cos * cy]);
    let from = ((y - cy) / ry).atan2((x - cx) / rx);
    let to = ((-y - cy) / ry).atan2((-x - cx) / rx);
    let by = match sweep {
        true => (to - from).rem_euclid(TAU),
        false => -(from - to).rem_euclid(TAU),
    };
    let axes = [[rx * cos, rx * sin], [-ry * sin, ry * cos]];
    pen.round(m, c, axes, from, by);
}
