//! One sketch at a time: how it solves, also while something of it is dragged
//! (`part_sketch`, which writes nothing), and what a tool makes of it (the op
//! `sketch_tool` of `part_edit`).
//!
//! Both ask the worker about the sketch as a document would have it at that
//! place in the feature list, so the numbers are those a build would use. A
//! tool's answer is the whole sketch again and takes the place of the old one,
//! in a draft like any other op's; what it cost is remembered as a build is, so
//! that the command finds it when it runs again ([`super::drive`]).

use std::collections::BTreeSet;

use rw_api::{
    ApiError, ApiErrorCode, PartSketchChange, PartSketchIn, PartSketchOut, PartSketchSolved,
};
use rw_model::parts::PartUse;
use rw_part::document::sketch::{Geometry, ORIGIN, X_AXIS, Y_AXIS};
use rw_part::document::{
    Feature, Param, PartDoc, QuantityKind, Value as Number, feature_from_json,
};
use rw_part::worker::{
    ApplySketchTool, BuildPart, Call, Output, RuleState, SketchChanged, SketchDrag, SketchSolved,
    SketchTool, SolveSketch,
};
use serde_json::{Map, Value, json};

use super::find::{Stop, Wrong, feature};
use super::ops::{Draft, base, drawn_id, each_text, fields_of, no_item};
use super::settle::{asked, font_files};
use super::{Session, SharedSession, Task, bad_answer, err, lock, with_hint};
use crate::cad::cache::PartCache;
use crate::cad::{CadErrorCode, CadRole, CadService, api_error};

/// What of a tool names nothing in the sketch.
const NO_IDS: [&str; 3] = ["do", "shape", "name"];
/// What of a tool is a size that becomes a dimension.
const LENGTHS: [&str; 9] = [
    "width", "height", "length", "radius", "diameter", "size", "distance", "second", "spacing",
];
const ANGLES: [&str; 1] = ["step"];

/// The last question of `part_sketch`, for the frames of a drag: they differ in
/// where the pointer is and in nothing else.
#[derive(Debug)]
pub(super) struct AskedSketch {
    revision: String,
    /// Without its `drag`.
    of: PartSketchIn,
    ask: SolveSketch,
}

/// `part_sketch` on a shared session. The lock is free while the worker solves.
pub fn part_sketch_shared(
    session: &SharedSession,
    i: &PartSketchIn,
) -> Result<PartSketchOut, ApiError> {
    let (ask, cad, cache) = {
        let mut s = lock(session);
        s.catch_up();
        (s.sketch_asked(i)?, s.cad.clone(), s.parts.cache.clone())
    };
    solve(cad.as_ref(), &cache, ask, i)
}

fn solve(
    cad: &dyn CadService,
    cache: &PartCache,
    mut ask: SolveSketch,
    i: &PartSketchIn,
) -> Result<PartSketchOut, ApiError> {
    let feature = ask.feature.clone();
    ask.drag = i.drag.as_ref().map(|d| SketchDrag {
        of: d.of.clone(),
        from: d.from,
        to: d.to,
    });
    let frame = ask.drag.is_some();
    let mut request = cache
        .request(CadRole::Sketch, Call::SolveSketch(Box::new(ask)))
        .map_err(api_error)?;
    // A frame nobody has begun on is of no use once there is a newer one.
    request.preview = frame;
    let answer = cad.call(request).map_err(|e| match e.code {
        CadErrorCode::BadRequest => with_hint(
            err(ApiErrorCode::InvalidInput, e.message),
            "part_get gives the sketch and the ids in it",
        ),
        _ => api_error(e),
    })?;
    let Output::SketchSolved(solved) = answer.output else {
        return Err(bad_answer(
            "the worker answered a sketch with something else",
        ));
    };
    Ok(PartSketchOut {
        part: i.part.clone(),
        feature,
        solved: told(&solved)?,
    })
}

/// The answer as the API has it: the same fields under the same names.
fn told(solved: &SketchSolved) -> Result<PartSketchSolved, ApiError> {
    (serde_json::to_value(solved).and_then(serde_json::from_value))
        .map_err(|e| err(ApiErrorCode::Internal, format!("a solved sketch: {e}")))
}

impl From<Stop> for ApiError {
    fn from(s: Stop) -> ApiError {
        match s {
            Stop::Error(e) => e,
            Stop::Wrong(w) => {
                let mut e = err(ApiErrorCode::InvalidInput, w.messages.join("; "));
                e.hint = w.hint;
                e
            }
        }
    }
}

impl Session {
    pub(crate) fn part_sketch(&mut self, i: &PartSketchIn) -> Result<PartSketchOut, ApiError> {
        let ask = self.sketch_asked(i)?;
        let cad = self.cad.clone();
        solve(cad.as_ref(), &self.parts.cache, ask, i)
    }

    /// What the worker is asked for `i`, but for its `drag`.
    fn sketch_asked(&mut self, i: &PartSketchIn) -> Result<SolveSketch, ApiError> {
        let of = PartSketchIn {
            drag: None,
            ..i.clone()
        };
        let revision = self.project_revision();
        if let Some(a) = &self.parts.sketch
            && (&a.revision, &a.of) == (&revision, &of)
        {
            return Ok(a.ask.clone());
        }
        let mut doc = self.document(&i.part)?.clone();
        let at = feature(&doc, &i.feature).map_err(Stop::from)?;
        if let Some(given) = &i.sketch {
            let old = &doc.features[at];
            let mut whole = given.clone();
            whole.insert("kind".to_owned(), old.kind.name().into());
            let new = feature_from_json(&old.id, &old.name, &whole.into())
                .map_err(|ds| Stop::from(Wrong::of(&ds)))?;
            doc.features[at] = new;
            // What the window has drawn and not saved is numbered by itself.
            doc.count_ids();
        }
        let (ask, _) = self.sketch_question(&i.part, &doc, at, &[])?;
        self.parts.sketch = Some(AskedSketch {
            revision,
            of,
            ask: ask.clone(),
        });
        Ok(ask)
    }

    /// The sketch at `at` in `doc`, which need not be in the project, as the
    /// worker is asked about it; and what `sizes` come to there.
    fn sketch_question(
        &self,
        part: &str,
        doc: &PartDoc,
        at: usize,
        sizes: &[(Number, QuantityKind)],
    ) -> Result<(SolveSketch, Vec<f64>), Stop> {
        let f = &doc.features[at];
        let Some(sketch) = &f.sketch else {
            return Err(no_sketch(f).into());
        };
        // Whatever comes after the sketch has no say in it.
        let upto = |n: usize| {
            let mut d = doc.clone();
            d.features.truncate(n);
            d.appearances.clear();
            d
        };
        // A size is worked out as a parameter is.
        let mut with = upto(at + 1);
        let mut names = Vec::new();
        for (value, kind) in sizes {
            let taken = |n: &String| with.params.contains_key(n);
            let name = (1..).map(|n| format!("typed_{n}")).find(|n| !taken(n));
            let name = name.unwrap_or_default();
            let param = Param {
                value: value.clone(),
                kind: *kind,
                description: String::new(),
            };
            with.params.insert(name.clone(), param);
            names.push(format!("/params/{name}/value"));
        }
        let used = PartUse::plain(part);
        let whole = self.planned(&used, &with)?;
        let here = format!("/features/{at}/");
        for (place, e) in &whole.unresolved {
            let what = match place.strip_prefix(&here) {
                Some(p) => format!("{p}: {}", e.message),
                None if names.contains(place) => e.message.clone(),
                None => continue,
            };
            return Err(Wrong {
                messages: vec![what],
                hint: e.hint.clone(),
                candidates: Vec::new(),
            }
            .into());
        }
        let all = &whole.request.part.values;
        let values = (all.iter())
            .filter_map(|(k, v)| Some((k.strip_prefix(&here)?.to_owned(), *v)))
            .collect();
        let came = names.iter().filter_map(|n| all.get(n)).copied().collect();

        let looks_out = (sketch.entities.iter())
            .any(|e| matches!(e.geometry, Geometry::Projected { .. }))
            || sketch.constraints.iter().any(|c| c.curve.is_some());
        let part = match looks_out {
            false => None,
            true => {
                let before = self.planned(&used, &upto(at))?.request;
                Some(Box::new(BuildPart {
                    // The components it looks at are its own, and the part
                    // before it need not have them.
                    uses: whole.request.uses,
                    ..before
                }))
            }
        };
        let mut itself = doc.clone();
        itself.features = vec![f.clone()];
        let ask = SolveSketch {
            feature: f.id.clone(),
            sketch: fields_of(f),
            values,
            part,
            fonts: font_files(&self.store, [&itself].into_iter()),
            drag: None,
        };
        Ok((ask, came))
    }

    /// The op `sketch_tool`.
    pub(super) fn use_tool(
        &mut self,
        part: &str,
        d: &mut Draft,
        called: &str,
        given: &Map<String, Value>,
    ) -> Result<(), Stop> {
        let at = feature(&d.doc, called)?;
        let old = d.doc.features[at].clone();
        let mut tool = Value::Object(given.clone());
        let mut sizes = Vec::new();
        settle_names(d, &old, &mut tool)?;
        take_sizes(&mut tool, &mut sizes)?;
        let kinds: Vec<_> = sizes.iter().map(|s| (s.value.clone(), s.kind)).collect();
        let (sketch, came) = self.sketch_question(part, &d.doc, at, &kinds)?;
        for (s, is) in sizes.iter().zip(came) {
            if let Some(v) = tool.pointer_mut(&s.at) {
                *v = json!({ "value": s.value.to_string(), "is": is });
            }
        }
        let ask = ApplySketchTool {
            sketch,
            tool: read_tool(tool, &old)?,
            next_id: d.doc.next_id,
        };
        let changed = self.changed_by(ask)?;
        let new = feature_from_json(&old.id, &old.name, &changed.sketch.clone().into());
        let new = new.map_err(|ds| bad_answer(&Wrong::of(&ds).messages.join("; ")))?;
        d.sketches.push(change(&old.id, &changed, &new)?);
        d.doc.features[at] = Feature {
            suppressed: old.suppressed,
            record: old.record,
            ..new
        };
        d.doc.next_id = d.doc.next_id.max(changed.next_id);
        Ok(())
    }

    /// What the worker makes of `ask`, from the last time or by a ticket.
    fn changed_by(&mut self, ask: ApplySketchTool) -> Result<SketchChanged, Stop> {
        let key = asked(&ask, self.cad.kernel_pin());
        let held = (self.at_hand()).tell(&key, || Call::ApplySketchTool(Box::new(ask.clone())));
        match held {
            Ok(Some(o)) => match &*o {
                Output::SketchChanged(c) => Ok((**c).clone()),
                _ => Err(bad_answer("the worker answered a tool with something else").into()),
            },
            // It said why the tool cannot do this.
            Err(e) => Err(Wrong::new(e.message, HELP).into()),
            Ok(None) => {
                let what = format!("tool {key}");
                let call = Box::new(Call::ApplySketchTool(Box::new(ask)));
                Err(self.leave(what, Task::Tell { key, call }).into())
            }
        }
    }
}

const HELP: &str = "part_help with the topic sketch_tool has every tool and what it takes";

fn no_sketch(f: &Feature) -> Wrong {
    Wrong::new(
        format!("`{}` is {}, not a sketch", f.name, f.kind.name()),
        "name a sketch; part_get lists the features",
    )
}

/// Puts the lasting ids where the caller used names of this call, and says which
/// one is not in the sketch.
fn settle_names(d: &Draft, f: &Feature, tool: &mut Value) -> Result<(), Wrong> {
    let Some(sketch) = &f.sketch else {
        return Err(no_sketch(f));
    };
    let Value::Object(fields) = tool else {
        return Ok(());
    };
    let mut gone: Option<Wrong> = None;
    for (key, v) in fields {
        let key = key.as_str();
        if NO_IDS.contains(&key) || LENGTHS.contains(&key) || ANGLES.contains(&key) {
            continue;
        }
        // A direction of a pattern is a table of its own.
        if let Value::Object(row) = v {
            if let Some(line) = row.get_mut("line") {
                each_text(line, &mut |t| *t = drawn_id(d, &f.id, t));
            }
            continue;
        }
        each_text(v, &mut |t| {
            *t = drawn_id(d, &f.id, t);
            let own = base(t);
            if !matches!(own, ORIGIN | X_AXIS | Y_AXIS) && sketch.entity(own).is_none() {
                gone.get_or_insert_with(|| no_item(f, t));
            }
        });
    }
    gone.map_or(Ok(()), Err)
}

/// A size as it was typed, and where in the tool it stands.
struct Typed {
    at: String,
    value: Number,
    kind: QuantityKind,
}

/// The sizes in `tool`, each `"30 mm"` or an expression. The app may send one
/// with what it takes it to be, `{"value", "is"}`: only the first counts.
fn take_sizes(tool: &mut Value, out: &mut Vec<Typed>) -> Result<(), Wrong> {
    let circle = tool["shape"] == "circle";
    let mut places: Vec<(String, String, Value)> = Vec::new();
    for (k, v) in tool.as_object().into_iter().flatten() {
        match v {
            Value::Object(row) if !row.contains_key("value") => {
                let inside = row.iter();
                places.extend(inside.map(|(i, v)| (format!("/{k}/{i}"), i.clone(), v.clone())));
            }
            v => places.push((format!("/{k}"), k.clone(), v.clone())),
        }
    }
    for (at, key, v) in places {
        let kind = match key.as_str() {
            k if ANGLES.contains(&k) => QuantityKind::Angle,
            k if LENGTHS.contains(&k) => QuantityKind::Length,
            _ => continue,
        };
        if v.is_null() {
            continue;
        }
        let drawn = circle && key == "radius";
        let text = v["value"].as_str().or(v.as_str());
        let text = match text {
            _ if drawn && v.is_number() => continue,
            _ if drawn => {
                return Err(Wrong::new(
                    "radius: the radius of a circle is how it is drawn, a plain number in mm",
                    "give `diameter` as well to set its size",
                ));
            }
            Some(t) => t,
            None => {
                let unit = kind.unit();
                return Err(Wrong::new(
                    format!("{key}: {v} is not a size"),
                    format!(
                        "write it with its unit, such as \"30 {unit}\", or as an expression such as \"= params.width / 2\""
                    ),
                ));
            }
        };
        let value = Number::parse(text, kind)
            .map_err(|e| Wrong::new(format!("{key}: {}", e.message), e.hint))?;
        out.push(Typed { at, value, kind });
    }
    Ok(())
}

/// `tool` as the worker takes it. A field no tool has is an error: one that is
/// misspelt would be left out without a word.
fn read_tool(mut tool: Value, f: &Feature) -> Result<SketchTool, Wrong> {
    if tool["do"] == "draw" && tool["name"].is_null() {
        let kind = tool["shape"].as_str().unwrap_or_default();
        tool["name"] = free_name(kind, f).into();
    }
    let read = serde_json::from_value::<SketchTool>(tool.clone())
        .map_err(|e| Wrong::new(format!("tool: {e}"), HELP))?;
    let back = serde_json::to_value(&read).unwrap_or_default();
    let is_no = |v: &Value| matches!(v, Value::Null | Value::Bool(false));
    let unknown = (tool.as_object().into_iter().flatten()).find_map(|(k, v)| match (v, &back[k]) {
        (v, Value::Null) if !is_no(v) => Some(k.clone()),
        (Value::Object(row), Value::Object(has)) => {
            let lost = |(i, v): &(&String, &Value)| !has.contains_key(*i) && !is_no(v);
            row.iter().find(lost).map(|(i, _)| format!("{k}.{i}"))
        }
        _ => None,
    });
    match unknown {
        Some(k) => Err(Wrong::new(format!("tool: it takes no `{k}`"), HELP)),
        None => Ok(read),
    }
}

/// `Slot 2` for the second one drawn.
fn free_name(shape: &str, f: &Feature) -> String {
    let words = shape.replace('_', " ");
    let mut letters = words.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    let title = format!("{}{}", first.unwrap_or_default(), letters.as_str());
    let taken: BTreeSet<&str> = (f.sketch.iter().flat_map(|s| &s.shapes))
        .map(|s| s.name.as_str())
        .collect();
    (1..)
        .map(|n| format!("{title} {n}"))
        .find(|n| !taken.contains(n.as_str()))
        .unwrap_or(title)
}

/// What the reply says of a sketch a tool changed. The last two are for the
/// window ([`Draft::told`]).
fn change(id: &str, c: &SketchChanged, new: &Feature) -> Result<PartSketchChange, ApiError> {
    let state = &c.solved.state;
    let conflicts = (state.rules.iter())
        .filter(|(_, r)| **r == RuleState::Conflicting)
        .map(|(id, _)| id.clone());
    let faults = c.solved.regions.iter().flat_map(|r| &r.faults);
    let solved = told(&c.solved)?;
    let mut sketch = fields_of(new);
    sketch.remove("kind");
    Ok(PartSketchChange {
        feature: id.to_owned(),
        added: c.added.clone(),
        changed: c.changed.clone(),
        removed: c.removed.clone(),
        notes: c.notes.clone(),
        status: solved.status,
        freedom: state.freedom,
        conflicts: conflicts.collect(),
        problems: (state.message.iter().cloned())
            .chain(faults.map(|f| f.message.clone()))
            .collect(),
        sketch: Some(sketch),
        solved: Some(Box::new(solved)),
    })
}

/// What the history says of the tool: `trim a curve of Outline`.
pub(super) fn in_words(tool: &Map<String, Value>, feature: &str) -> String {
    let word = |k: &str| tool.get(k).and_then(Value::as_str).unwrap_or_default();
    match word("do") {
        "draw" => {
            let shape = word("shape").replace('_', " ");
            let an = match shape.starts_with(['a', 'e', 'i', 'o', 'u']) {
                true => "an",
                false => "a",
            };
            format!("draw {an} {shape} in {feature}")
        }
        "fillet" => format!("round a corner of {feature}"),
        "chamfer" => format!("cut off a corner of {feature}"),
        "offset" => format!("offset curves of {feature}"),
        "mirror" => format!("mirror curves of {feature}"),
        "linear_pattern" | "circular_pattern" => format!("repeat curves of {feature}"),
        what => format!("{what} a curve of {feature}"),
    }
}

/// What `part_help` says of the tools: a line for each, and what holds for all.
pub(super) fn tool_help() -> (Vec<String>, Vec<String>) {
    const SHAPES: &str = "draw {shape, name?, ...}: Draws a shape with the constraints that keep it one; what is not sized can still change. By shape: rectangle {from, to, width?, height?}; center_rectangle {center, corner, width?, height?}; slot {from, to, across, length?, width?}, from and to the middles of its ends and across its width as drawn; polygon {center, sides, size, across_flats?}; arc {start, end, through, radius?}; center_arc {center, start, end, clockwise?, radius?}; tangent_arc {from, start, end, radius?}, on from the end `start` of the line or arc `from`; circle {center, radius, diameter?}, radius a plain number as drawn; two_point_circle {from, to}; three_point_circle {through: [3 places]}. Every place is [x, y] in mm or the id of a point there is. Plain lines and points are added with edit_sketch.";
    let rows = [
        SHAPES,
        "trim {of, at}: Takes away the piece of the curve `of` around the place `at`, as far as what crosses it.",
        "split {of, at: [places]}: Cuts a curve in two at each place. A circle needs two.",
        "extend {of, at}: Lengthens the end of `of` nearer `at` to the next curve on its way.",
        "fillet {of: [2 curves], radius, near?}: Rounds the corner of two lines or arcs. near: a place at the corner that is meant, when they have two.",
        "chamfer {of: [2 lines], distance, second?, near?}: Cuts the corner off, by distance along the first and second along the other.",
        "offset {of: [curves], distance, toward, alone?}: Copies curves and what follows on from them, that far to the side the place `toward` is on.",
        "mirror {of: [ids], line}: Copies curves and points to the other side of a line, and keeps the two alike.",
        "linear_pattern {of: [ids], along: {line, count, spacing, reversed?}, across?}: Copies in a row, or with across, written the same way, in rows. count is with the first.",
        "circular_pattern {of: [ids], center, count, step, clockwise?}: Copies around a point, step from each to the next.",
    ];
    let notes = [
        "`tool` is {\"do\": one of these, ...}. Fields with ? may be left out.",
        "Curves and points go by their ids, a line also by x_axis or y_axis and a point by origin. A place is [x, y] in mm in the sketch's axes, near enough to say what is meant.",
        "Sizes are \"3 mm\", \"30 deg\" or an expression such as \"= params.width / 2\", and become dimensions.",
        "`sketches` of the reply has the ids of what is new, changed and gone, how many degrees of freedom are left, and what the tool could not keep.",
    ];
    let own = |l: &[&str]| l.iter().map(|&s| s.to_owned()).collect();
    (own(&rows), own(&notes))
}
