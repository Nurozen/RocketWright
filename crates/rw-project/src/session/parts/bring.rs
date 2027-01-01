//! The tool `import` of a sketch: the curves of a DXF or an SVG file, drawn in
//! it with nothing said of them (R4.7).
//!
//! It is the session's own and the worker never hears of the file: the sketch
//! with the curves in it is solved like any other, which says how it stands.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use rw_api::{ApiError, ApiErrorCode, Origin, PartEditIn, PartOp};
use rw_part::document::sketch::{Entity, Geometry, id_prefix};
use rw_part::document::{Feature, PartDoc};
use rw_part::worker::{Call, Output, SketchChanged, SketchSolved, SolveSketch};
use serde::Deserialize;
use serde_json::{Map, Value};

use super::find::{Stop, Wrong};
use super::ops::fields_of;
use super::settle::asked;
use super::sketch::HELP;
use super::{Session, Task, bad_answer, err, with_hint};
use crate::linework::{self, Curve, P2, Sizing, bounds};

/// What `do` says.
pub(super) const IMPORT: &str = "import";

/// The largest file that is read.
const LARGEST: u64 = 16 << 20;
/// Ends this near (mm) are one point.
const SAME: f64 = 1e-3;
/// Nobody makes a part of a rocket larger than this, mm: a unit was mistaken.
const FAR: f64 = 100_000.0;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    #[serde(rename = "do")]
    _do: String,
    file: String,
    unit: Option<String>,
    at: Option<P2>,
    scale: Option<f64>,
    #[serde(default)]
    construction: bool,
}

/// What an import put into a sketch.
#[derive(Debug, Clone)]
pub(super) struct Brought {
    /// The sketch with it.
    pub feature: Feature,
    added: Vec<String>,
    notes: Vec<String>,
    next_id: u64,
}

pub(super) fn is_import(tool: &Map<String, Value>) -> bool {
    tool.get("do").and_then(Value::as_str) == Some(IMPORT)
}

fn unit(name: &str) -> Option<f64> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "mm" => 1.0,
        "cm" => 10.0,
        "m" => 1000.0,
        "in" | "inch" | "\"" => 25.4,
        "ft" => 304.8,
        _ => return None,
    })
}

impl Session {
    /// Draws what `tool` names into the sketch at `at` of `doc`.
    pub(super) fn bring_in(
        &self,
        doc: &PartDoc,
        at: usize,
        tool: &Map<String, Value>,
    ) -> Result<Brought, Stop> {
        let read = serde_json::from_value::<Import>(Value::Object(tool.clone()));
        let i = read.map_err(|e| Wrong::new(format!("tool: {e}"), HELP))?;
        let scale = i.scale.unwrap_or(1.0);
        if !(scale.is_finite() && scale > 0.0) {
            return Err(Wrong::new("scale: it has to be above 0", HELP).into());
        }
        let size = Sizing {
            unit: match &i.unit {
                None => None,
                Some(u) => Some(unit(u).ok_or_else(|| {
                    Wrong::new(
                        format!("unit: `{u}` is not one it knows"),
                        "give mm, cm, m, in or ft: what a length of 1 in the file is",
                    )
                })?),
            },
            scale,
        };
        let bytes = self.given_file(&i.file, LARGEST)?;
        let name = Path::new(&i.file).file_name().unwrap_or_default();
        let name = name.to_string_lossy();
        let mut got = linework::read(&name, &bytes, size).map_err(|why| {
            Wrong::new(
                format!("`{name}` cannot be drawn: {why}"),
                "part_help with the topic sketch_tool says what import reads",
            )
        })?;
        let [low, high] = bounds(&got.curves);
        let wide = [high[0] - low[0], high[1] - low[1]];
        if let Some(to) = i.at {
            let by = [0, 1].map(|k| to[k] - f64::midpoint(low[k], high[k]));
            got.curves.iter_mut().for_each(|c| c.shift(by));
        }
        let [low, high] = bounds(&got.curves);
        if !low.iter().chain(&high).all(|v| v.abs() <= FAR) {
            return Err(Wrong::new(
                format!(
                    "`{name}` would be {} x {} mm, out to {} mm from the origin",
                    short(wide[0]),
                    short(wide[1]),
                    short(
                        low.iter()
                            .chain(&high)
                            .fold(0.0, |m: f64, v| m.max(v.abs()))
                    ),
                ),
                "give its `unit`, a `scale`, or `at` for the place of its middle",
            )
            .into());
        }

        let mut next = doc.clone();
        next.count_ids();
        let mut put = Put {
            construction: i.construction,
            ids: BTreeSet::new(),
            near: HashMap::new(),
            new: Vec::new(),
            next,
            twice: 0,
            small: 0,
        };
        for c in &got.curves {
            put.curve(c);
        }
        put.drop_loose();
        let mut feature = doc.features[at].clone();
        let Some(sketch) = &mut feature.sketch else {
            return Err(super::sketch::no_sketch(&feature).into());
        };
        let added = put.new.iter().map(|e| e.id.clone()).collect();
        sketch.entities.extend(put.new);

        let n = got.curves.len() - put.twice - put.small;
        let mut notes = vec![format!(
            "{n} {} of {name}, {} x {} mm, from [{}, {}] to [{}, {}]",
            if n == 1 { "curve" } else { "curves" },
            short(wide[0]),
            short(wide[1]),
            short(low[0]),
            short(low[1]),
            short(high[0]),
            short(high[1]),
        )];
        if got.unit_guessed {
            notes.push(
                "the file does not say what it is drawn in, and a length of 1 was taken for 1 mm: give `unit` if it is another"
                    .to_owned(),
            );
        }
        if got.off > 5e-5 {
            notes.push(format!(
                "its freeform curves are followed to within {} mm",
                short(got.off.max(1e-3))
            ));
        }
        if put.twice > 0 {
            notes.push(format!("{} that lay on another left out", put.twice));
        }
        if put.small > 0 {
            notes.push(format!("{} too small to draw left out", put.small));
        }
        if !got.left.is_empty() {
            notes.push(format!("left out: {}", got.left.join(", ")));
        }
        Ok(Brought {
            feature,
            added,
            notes,
            next_id: put.next.next_id,
        })
    }

    /// The contents of the file at `given`, a path as `part_import_body` takes
    /// one.
    pub(super) fn given_file(&self, given: &str, most: u64) -> Result<Vec<u8>, ApiError> {
        let abs = self.root.join(given);
        let io = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => err(
                ApiErrorCode::NotFound,
                format!("there is no file `{given}`"),
            ),
            _ => err(ApiErrorCode::Io, format!("{given}: {e}")),
        };
        let about = std::fs::metadata(&abs).map_err(io)?;
        if !about.is_file() {
            return Err(err(
                ApiErrorCode::InvalidInput,
                format!("`{given}` is not a file"),
            ));
        }
        if about.len() > most {
            let (size, most) = (about.len() >> 20, most >> 20);
            return Err(err(
                ApiErrorCode::InvalidInput,
                format!("`{given}` has {size} MB, and {most} MB is the most"),
            ));
        }
        std::fs::read(&abs).map_err(io)
    }

    /// An agent's `part_edit` asks nobody, so a file it draws from has to be one
    /// of the project's. The tools that read any file ask each time.
    pub(super) fn refuse_outside(&self, i: &PartEditIn, origin: Origin) -> Result<(), ApiError> {
        if origin != Origin::Mcp {
            return Ok(());
        }
        let root = self.root.canonicalize();
        for op in &i.ops {
            let PartOp::SketchTool { tool, .. } = op else {
                continue;
            };
            let file = tool.get("file").and_then(Value::as_str);
            let Some(file) = file.filter(|_| is_import(tool)) else {
                continue;
            };
            // One that is not there is refused when it is read.
            let Ok(real) = self.root.join(file).canonicalize() else {
                continue;
            };
            if !root.as_ref().is_ok_and(|r| real.starts_with(r)) {
                return Err(with_hint(
                    err(
                        ApiErrorCode::InvalidInput,
                        format!("`{file}` is outside the project; nothing is read"),
                    ),
                    "put a copy of it in the project's folder, or have the person bring it in with Import in the sketcher",
                ));
            }
        }
        Ok(())
    }

    /// [`Brought`], solved: as the worker answers any other tool.
    pub(super) fn brought(
        &mut self,
        part: &str,
        doc: &mut PartDoc,
        at: usize,
        b: Brought,
    ) -> Result<SketchChanged, Stop> {
        doc.features[at] = b.feature.clone();
        let (ask, _, _) = self.sketch_question(part, doc, at, &[])?;
        let key = asked(&ask, self.cad.kernel_pin());
        let held = (self.at_hand()).tell(&key, || Call::SolveSketch(Box::new(ask.clone())));
        match held {
            Ok(Some(o)) => match &*o {
                Output::SketchSolved(s) => Ok(b.changed(&ask, (**s).clone())),
                _ => Err(bad_answer("the worker answered a sketch with something else").into()),
            },
            Err(e) => Err(Wrong::new(e.message, HELP).into()),
            Ok(None) => {
                let call = Box::new(Call::SolveSketch(Box::new(ask)));
                Err((self.leave(format!("solve {key}"), Task::Tell { key, call })).into())
            }
        }
    }
}

impl Brought {
    pub(super) fn changed(self, ask: &SolveSketch, solved: SketchSolved) -> SketchChanged {
        SketchChanged {
            sketch: fields_of(&self.feature),
            values: ask.values.clone(),
            next_id: self.next_id,
            added: self.added,
            changed: Vec::new(),
            removed: Vec::new(),
            notes: self.notes,
            solved,
        }
    }
}

/// A number for a note.
fn short(v: f64) -> String {
    let (k, digits) = match v.abs() {
        a if a >= 1.0 => (1e2, 2),
        a if a >= 0.01 => (1e3, 3),
        _ => (1e4, 4),
    };
    let text = format!("{:.digits$}", (v * k).round() / k + 0.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    text.to_owned()
}

/// Puts curves into a sketch. Ends that meet are one point, so that an outline
/// is closed, and what lies twice in one place is drawn once.
struct Put {
    construction: bool,
    /// What is drawn, by its points.
    ids: BTreeSet<String>,
    near: HashMap<[i64; 2], Vec<(String, P2)>>,
    new: Vec<Entity>,
    /// Counts the ids.
    next: PartDoc,
    twice: usize,
    small: usize,
}

impl Put {
    fn entity(&mut self, geometry: Geometry) -> String {
        let id = self.next.take_id(id_prefix("entities", geometry.kind()));
        self.new.push(Entity {
            id: id.clone(),
            construction: self.construction && geometry.kind() != "point",
            geometry,
        });
        id
    }

    fn point(&mut self, p: P2) -> String {
        let p = p.map(|v| (v * 1e6).round() / 1e6 + 0.0);
        let [x, y] = p.map(|v| (v / SAME).floor() as i64);
        for cell in (-1..=1).flat_map(|i| (-1..=1).map(move |j| [x + i, y + j])) {
            let there = self.near.get(&cell).into_iter().flatten();
            for (id, at) in there {
                if (at[0] - p[0]).hypot(at[1] - p[1]) < SAME {
                    return id.clone();
                }
            }
        }
        let id = self.entity(Geometry::Point { at: p });
        let cell = self.near.entry([x, y]).or_default();
        cell.push((id.clone(), p));
        id
    }

    /// Whether nothing of this kind is there on the same points and as large.
    fn once(&mut self, kind: &str, mut points: Vec<&str>, size: f64) -> bool {
        // A line is the same from either end.
        if kind == "line" {
            points.sort_unstable();
        }
        let size = (size / SAME).round() as i64;
        let new = (self.ids).insert(format!("{kind} {size} {}", points.join(" ")));
        self.twice += usize::from(!new);
        new
    }

    /// Takes the points out again that no curve came to use.
    fn drop_loose(&mut self) {
        let used: BTreeSet<&str> = (self.new.iter())
            .flat_map(|e| -> Vec<&String> {
                match &e.geometry {
                    Geometry::Line { start, end } => vec![start, end],
                    Geometry::Circle { center, .. } => vec![center],
                    Geometry::Arc { center, start, end } => vec![center, start, end],
                    Geometry::Ellipse { center, major, .. } => vec![center, major],
                    Geometry::Spline { through, .. } => through.iter().collect(),
                    _ => Vec::new(),
                }
            })
            .map(String::as_str)
            .collect();
        let loose: Vec<bool> = (self.new.iter())
            .map(|e| matches!(e.geometry, Geometry::Point { .. }) && !used.contains(&*e.id))
            .collect();
        let mut loose = loose.into_iter();
        self.new.retain(|_| !loose.next().unwrap_or(false));
    }

    fn circle(&mut self, center: P2, radius: f64) {
        if radius < SAME {
            self.small += 1;
            return;
        }
        let (center, radius) = (self.point(center), round(radius));
        if self.once("circle", vec![&center], radius) {
            self.entity(Geometry::Circle { center, radius });
        }
    }

    fn curve(&mut self, c: &Curve) {
        match c {
            Curve::Line(a, b) => {
                let (start, end) = (self.point(*a), self.point(*b));
                if start == end {
                    self.small += 1;
                } else if self.once("line", vec![&start, &end], 0.0) {
                    self.entity(Geometry::Line { start, end });
                }
            }
            Curve::Circle { center, radius } => self.circle(*center, *radius),
            Curve::Arc {
                center: c,
                start: s,
                end: e,
            } => {
                let [center, start, end] = [c, s, e].map(|p| self.point(*p));
                if center == start || center == end {
                    self.small += 1;
                } else if start == end {
                    // All the way round, or hardly begun.
                    let [[ux, uy], [vx, vy]] = [s, e].map(|p| [p[0] - c[0], p[1] - c[1]]);
                    match (ux * vy - uy * vx).atan2(ux * vx + uy * vy) < 0.0 {
                        true => self.circle(*c, ux.hypot(uy)),
                        false => self.small += 1,
                    }
                } else if self.once("arc", vec![&center, &start, &end], 0.0) {
                    self.entity(Geometry::Arc { center, start, end });
                }
            }
            Curve::Ellipse {
                center,
                major,
                minor,
            } => {
                let (center, major) = (self.point(*center), self.point(*major));
                let minor_radius = round(*minor);
                if center == major || *minor < SAME {
                    self.small += 1;
                } else if self.once("ellipse", vec![&center, &major], minor_radius) {
                    self.entity(Geometry::Ellipse {
                        center,
                        major,
                        minor_radius,
                    });
                }
            }
            Curve::Spline { through, closed } => {
                let mut all: Vec<String> = through.iter().map(|p| self.point(*p)).collect();
                all.dedup();
                if all.len() < 2 {
                    self.small += 1;
                } else if self.once("spline", all.iter().map(String::as_str).collect(), 0.0) {
                    self.entity(Geometry::Spline {
                        through: all,
                        closed: *closed,
                    });
                }
            }
        }
    }
}

fn round(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}
