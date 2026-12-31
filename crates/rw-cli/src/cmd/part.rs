//! `rw part`: custom parts, through the same tools an agent calls.

use rw_api::{ApiError, PartHelpIn, PartHelpTopic};
use serde_json::{Map, Value, json};

use super::{CmdResult, Opts, Outcome, cli_path, diag_lines, mutation_outcome, usage};

/// `args` without the options that were not given.
fn given(args: Value) -> Value {
    match args {
        Value::Object(m) => m.into_iter().filter(|(_, v)| !v.is_null()).collect(),
        v => v,
    }
}

/// `v` with the units its numbers are in, for `--json`.
fn in_mm(mut v: Value) -> Value {
    let units = crate::display::part_units_map(&v);
    if let Value::Object(m) = &mut v {
        m.insert("units".to_owned(), units);
    }
    v
}

fn text<'v>(v: &'v Value, key: &str) -> &'v str {
    v[key].as_str().unwrap_or_default()
}

fn items<'v>(v: &'v Value, key: &str) -> &'v [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

/// Rows of cells, each column as wide as its widest cell.
fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let wide: Vec<usize> = (0..columns)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(|t| t.chars().count())
                .max()
        })
        .map(Option::unwrap_or_default)
        .collect();
    let line = |r: &Vec<String>| {
        let cells: Vec<String> = (r.iter().zip(&wide))
            .map(|(t, w)| format!("{t:<w$}"))
            .collect();
        cells.join("  ").trim_end().to_owned()
    };
    rows.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// A number with `places` decimals, or six digits where those are more.
fn fine(x: f64, places: i32) -> String {
    let step = 10f64.powi(places);
    let r = match x.abs() * step >= 1e5 {
        true => (x * step).round() / step,
        false => rw_check::canon::round_sig(x, 6),
    };
    format!("{}", r + 0.0)
}

fn told(v: &Value, places: i32) -> String {
    v.as_f64()
        .map_or_else(|| "-".to_owned(), |x| fine(x, places))
}

/// `2 bodies, 3141.59 mm^3, 20 x 20 x 10 mm`; empty when there are none.
fn numbers(n: &Value) -> String {
    if n.is_null() {
        return String::new();
    }
    let side = |k: usize| {
        let x = n["max_mm"][k].as_f64().unwrap_or(0.0) - n["min_mm"][k].as_f64().unwrap_or(0.0);
        fine(x, 4)
    };
    let bodies = n["bodies"].as_u64().unwrap_or(0);
    format!(
        "{bodies} {}, {} mm^3, {} x {} x {} mm",
        if bodies == 1 { "body" } else { "bodies" },
        told(&n["volume_mm3"], 2),
        side(0),
        side(1),
        side(2)
    )
}

/// `rw part list`.
pub fn list(opts: &Opts) -> CmdResult {
    let v = opts.call("part_list", json!({}), None)?;
    let human = listed(&v);
    Ok(Outcome::ok(in_mm(v), human))
}

/// `rw part import-body <file> [--id <id>] [--replace] [--dry-run]`.
pub fn import_body(
    opts: &Opts,
    file: &str,
    id: Option<String>,
    replace: bool,
    dry_run: bool,
) -> CmdResult {
    let args = json!({
        "path": cli_path(file), "id": id, "replace": replace, "dry_run": dry_run,
    });
    let v = opts.call("part_import_body", given(args), None)?;
    let sizes = json!({
        "bodies": v["body_count"], "volume_mm3": v["volume_mm3"],
        "min_mm": v["min_mm"], "max_mm": v["max_mm"],
    });
    let mut head = format!(
        "{} ({}): {}\n",
        text(&v, "id"),
        text(&v, "path"),
        numbers(&sizes)
    );
    for note in items(&v, "notes").iter().filter_map(Value::as_str) {
        head.push_str(&format!("note: {note}\n"));
    }
    let used: Vec<&str> = (items(&v, "used_by").iter())
        .filter_map(Value::as_str)
        .collect();
    let wait = v["replaced"] == true && !used.is_empty() && !dry_run;
    let tail = match wait {
        true => format!(
            "\n{} made with it: `rw part build` builds what is pending",
            used.join(", ")
        ),
        false => String::new(),
    };
    Ok(mutation_outcome(opts, in_mm(v), &head, &tail))
}

/// `rw part build`. Exit 1 when a part has no numbers after it.
pub fn build(opts: &Opts) -> CmdResult {
    let v = opts.call("part_build", json!({}), None)?;
    let mut human = listed(&v);
    let of = |state: &str| (items(&v, "parts").iter()).any(|p| text(p, "state") == state);
    if of("pending") || of("building") {
        human.push_str(
            "\nnot everything could be built; `rw cad doctor` says whether there is a CAD worker",
        );
    }
    let ok = (items(&v, "parts").iter()).all(|p| matches!(text(p, "state"), "current" | "differs"));
    Ok(Outcome {
        value: in_mm(v),
        human,
        ok,
    })
}

fn listed(v: &Value) -> String {
    let rows: Vec<Vec<String>> = (items(v, "parts").iter())
        .map(|p| {
            vec![
                text(p, "id").to_owned(),
                text(p, "name").to_owned(),
                text(p, "state").to_owned(),
                format!("{} features", p["features"]),
                numbers(&p["numbers"]),
                // An upgrade is told below, a line for each difference.
                match p["upgrade"].is_object() {
                    true => String::new(),
                    false => text(p, "state_message").to_owned(),
                },
            ]
        })
        .collect();
    let bodies: Vec<Vec<String>> = (items(v, "bodies").iter())
        .map(|b| {
            let used: Vec<&str> = (items(b, "used_by").iter())
                .filter_map(Value::as_str)
                .collect();
            vec![
                text(b, "id").to_owned(),
                text(b, "path").to_owned(),
                match used.is_empty() {
                    true => "no part uses it".to_owned(),
                    false => format!("used by {}", used.join(", ")),
                },
            ]
        })
        .collect();
    let bodies = match bodies.is_empty() {
        true => String::new(),
        false => format!("\nimported bodies:\n{}", table(&bodies)),
    };
    if rows.is_empty() {
        return format!("no custom parts{bodies}");
    }
    let waits = (items(v, "parts").iter()).any(|p| text(p, "state") == "pending");
    let hint = match waits {
        true => "\n`rw part build` builds what is pending",
        false => "",
    };
    let upgrades: String = (items(v, "parts").iter())
        .filter_map(|p| Some((text(p, "id"), p.get("upgrade").filter(|u| u.is_object())?)))
        .map(|(id, u)| format!("\n{}", upgrade_lines(id, u)))
        .collect();
    format!("{}{hint}{upgrades}{bodies}", table(&rows))
}

/// A part whose numbers another CAD version made, and how this one compares.
fn upgrade_lines(id: &str, u: &Value) -> String {
    let what = match text(u, "result") {
        "agrees" => "this CAD version makes the same of it",
        "waiting" => "not compared with this CAD version yet; `rw part build` does",
        "cannot_build" => "this CAD version cannot build it; its numbers are kept",
        _ => {
            "this CAD version makes something else of it; the old numbers are kept until the op \
             `accept_rebuilt` of `rw part edit` takes the new ones"
        }
    };
    let changes: String = (items(u, "changes").iter())
        .filter_map(Value::as_str)
        .map(|c| format!("\n  {c}"))
        .collect();
    let (was, now) = (text(u, "built_with"), text(u, "now"));
    format!("{id}: built with {was}, now {now}: {what}{changes}")
}

/// `rw part get <part> [--feature <f>] [--outline]`.
pub fn get(
    opts: &Opts,
    part: &str,
    feature: Option<String>,
    outline: bool,
    meshes: bool,
) -> CmdResult {
    let args = json!({ "part": part, "feature": feature, "outline": outline,
        "meshes": meshes.then_some(true) });
    let args = given(args);
    let v = opts.call("part_get", args, None)?;
    let mut lines = vec![format!(
        "{} ({part}): {}",
        text(&v, "name"),
        text(&v, "state")
    )];
    lines.extend(v["state_message"].as_str().map(|m| format!("  {m}")));
    lines.push(format!("revision {}", text(&v, "revision")));
    let n = numbers(&v["numbers"]);
    if !n.is_empty() {
        lines.push(n);
    }
    let rows: Vec<Vec<String>> = (items(&v, "params").iter())
        .map(|p| {
            let value = match &p["value"] {
                Value::String(s) => s.clone(),
                x => x.to_string(),
            };
            let comes_to = match value.starts_with('=') {
                true => format!("-> {}", told(&p["resolved"], 4)),
                false => String::new(),
            };
            vec![
                format!("  params.{}", text(p, "name")),
                value,
                comes_to,
                text(p, "description").to_owned(),
            ]
        })
        .collect();
    if !rows.is_empty() {
        lines.push(table(&rows));
    }
    for f in items(&v, "features") {
        lines.extend(feature_lines(f));
        let sizes: Vec<String> = items(f, "values").iter().map(size).collect();
        if !sizes.is_empty() {
            lines.push(format!("      {}", sizes.join("; ")));
        }
        if !outline {
            for (k, x) in f["fields"].as_object().into_iter().flatten() {
                lines.push(format!("      {k} = {x}"));
            }
        }
    }
    lines.extend(diag_lines(&v["diagnostics"]));
    Ok(Outcome::ok(in_mm(v), lines.join("\n")))
}

/// `Plate length = params.sled_length (150)`, `distance = 3 mm`.
fn size(v: &Value) -> String {
    let value = match &v["value"] {
        Value::String(s) => s.trim_start_matches(['=', ' ']).to_owned(),
        x => x.to_string(),
    };
    let comes_to = match v["resolved"].is_number() {
        true => format!(" ({})", told(&v["resolved"], 4)),
        false => String::new(),
    };
    format!("{} = {value}{comes_to}", text(v, "name"))
}

/// A feature and how it came out.
fn feature_lines(f: &Value) -> Vec<String> {
    let mut head = format!(
        "  {} {} ({}): {}",
        text(f, "id"),
        text(f, "name"),
        text(f, "kind"),
        f["status"].as_str().unwrap_or("deleted")
    );
    if let Some(c) = f["change"].as_str() {
        head.push_str(&format!(", {c}"));
    }
    if let Some(m) = f["message"].as_str() {
        head.push_str(&format!(": {m}"));
    }
    let thread = f.get("thread").filter(|t| t.is_object());
    let thread = thread.map(|t| format!("      {}", thread_words(t)));
    let hint = f["hint"].as_str().map(|h| format!("      hint: {h}"));
    std::iter::once(head).chain(thread).chain(hint).collect()
}

/// `M6 thread in a hole, pitch 1 mm, 12 mm long; not in the shape, to be cut`.
pub(super) fn thread_words(t: &Value) -> String {
    let yes = |k: &str| t[k].as_bool() == Some(true);
    format!(
        "{}{} thread {}, pitch {} mm, {} mm long{}",
        text(t, "size"),
        if yes("left_handed") {
            " left-handed"
        } else {
            ""
        },
        if yes("internal") {
            "in a hole"
        } else {
            "on a rod"
        },
        told(&t["pitch_mm"], 4),
        told(&t["length_mm"], 4),
        if yes("modelled") {
            ""
        } else {
            "; not in the shape, to be cut"
        }
    )
}

/// `rw part names <part> [filters]`.
pub fn names(opts: &Opts, args: Value) -> CmdResult {
    let v = opts.call("part_names", given(args), None)?;
    let rows: Vec<Vec<String>> = (items(&v, "names").iter())
        .map(|n| {
            vec![
                text(n, "kind").to_owned(),
                text(n, "label").to_owned(),
                text(n, "shape").to_owned(),
                match n["exact"].as_bool() {
                    Some(false) => "(cannot be referred to)".to_owned(),
                    _ => text(n, "name").to_owned(),
                },
            ]
        })
        .collect();
    let mut human = table(&rows);
    match v["next_offset"].as_u64() {
        Some(n) => human.push_str(&format!(
            "\n{} in all; the next page: --offset {n}",
            v["total"]
        )),
        None if rows.is_empty() => human.push_str("nothing on the part fits"),
        None => {}
    }
    Ok(Outcome::ok(in_mm(v), human))
}

/// What `rw part edit` was given.
#[derive(Debug, Clone, Default)]
pub struct EditArgs {
    pub part: String,
    /// JSON, `@<file>`, or `-` for the standard input.
    pub ops: String,
    pub dry_run: bool,
    pub if_revision: Option<String>,
    pub expect: Option<String>,
    pub allow_errors: bool,
    pub confirm_delete: bool,
    pub label: Option<String>,
}

fn read_ops(given: &str) -> Result<Value, ApiError> {
    let io = |e: std::io::Error, what: &str| {
        let mut x = usage(format!("{what}: {e}"));
        x.code = rw_api::ApiErrorCode::Io;
        x
    };
    let text = match (given, given.strip_prefix('@')) {
        ("-", _) => std::io::read_to_string(std::io::stdin()).map_err(|e| io(e, "stdin"))?,
        (_, Some(path)) => std::fs::read_to_string(path).map_err(|e| io(e, path))?,
        _ => given.to_owned(),
    };
    let ops: Value = serde_json::from_str(&text).map_err(|e| {
        let mut x = usage(format!("the ops are not JSON: {e}"));
        x.hint = Some(
            r#"e.g. rw part edit shroud '[{"op":"set_param","name":"height","value":"24 mm"}]'"#
                .into(),
        );
        x
    })?;
    // One op by itself is a list of one.
    Ok(match ops {
        Value::Object(_) => json!([ops]),
        ops => ops,
    })
}

/// `rw part edit <part> <ops>`.
pub fn edit(opts: &Opts, a: EditArgs) -> CmdResult {
    let mut args = json!({
        "part": a.part,
        "ops": read_ops(&a.ops)?,
        "dry_run": a.dry_run,
        "allow_errors": a.allow_errors,
        "confirm_delete": a.confirm_delete,
        "if_revision": a.if_revision,
        "label": a.label,
    });
    if let Some(e) = &a.expect {
        args["expect"] =
            serde_json::from_str(e).map_err(|e| usage(format!("--expect is not JSON: {e}")))?;
    }
    let v = opts.call("part_edit", given(args), a.label)?;
    let mut head = format!("{}\n", text(&v, "summary"));
    for f in items(&v, "features") {
        for l in feature_lines(f) {
            head.push_str(&format!("{l}\n"));
        }
    }
    let refused = &v["refused"];
    if refused.is_object() {
        for c in items(refused, "candidates") {
            head.push_str(&format!(
                "  there is {} ({})\n",
                text(c, "name"),
                text(c, "label")
            ));
        }
        if let Some(h) = refused["hint"].as_str() {
            head.push_str(&format!("hint: {h}\n"));
        }
        // Nothing changed, so there is nothing to check.
        return Ok(Outcome {
            value: in_mm(v),
            human: head,
            ok: false,
        });
    }
    for l in diag_lines(&v["problems"]) {
        head.push_str(&format!("  {l}\n"));
    }
    Ok(mutation_outcome(opts, in_mm(v), &head, ""))
}

/// `face=Shell · top` or `edge=0,0,4` as a reference.
fn target(arg: &str) -> Result<Value, ApiError> {
    let Some((kind, name)) = arg.split_once('=') else {
        return Err(usage(format!(
            "`{arg}` does not say what to measure: write face=<name or label>, or edge=<x>,<y>,<z>"
        )));
    };
    let at: Option<Vec<f64>> = name.split(',').map(|x| x.trim().parse().ok()).collect();
    let name = match at {
        Some(at) if at.len() == 3 => json!(at),
        _ => json!(name),
    };
    Ok(Map::from_iter([(kind.trim().to_owned(), name)]).into())
}

/// `rw part measure <part> [<a> [<b>]] [--density <kg/m^3>]`.
pub fn measure(
    opts: &Opts,
    part: &str,
    a: Option<&str>,
    b: Option<&str>,
    density: Option<f64>,
) -> CmdResult {
    let args = json!({
        "part": part,
        "a": a.map(target).transpose()?,
        "b": b.map(target).transpose()?,
        "density_kg_m3": density,
    });
    let v = opts.call("part_measure", given(args), None)?;
    let mut lines: Vec<String> = Vec::new();
    for (key, what, unit) in [
        ("distance_mm", "distance", "mm"),
        ("angle_deg", "angle", "deg"),
        ("radius_mm", "radius", "mm"),
        ("length_mm", "length", "mm"),
        ("area_mm2", "area", "mm^2"),
    ] {
        if v[key].is_number() {
            lines.push(format!("{what}: {} {unit}", told(&v[key], 4)));
        }
    }
    let xyz = |p: &Value| {
        let of = p.as_array().into_iter().flatten();
        of.map(|x| told(x, 4)).collect::<Vec<_>>().join(", ")
    };
    for (key, what) in [("round", "axis"), ("other_round", "axis of the other")] {
        let r = &v[key];
        if r.is_object() {
            let wide = match r["diameter_mm"].is_number() {
                true => format!(", {} mm across", told(&r["diameter_mm"], 4)),
                false => String::new(),
            };
            let (at, along) = (xyz(&r["at_mm"]), xyz(&r["along"]));
            lines.push(format!("{what}: through {at} mm, along {along}{wide}"));
        }
    }
    if v["axes"].is_object() {
        let far = told(&v["axes"]["distance_mm"], 4);
        let how = match v["axes"]["parallel"].as_bool() {
            Some(true) => "parallel",
            _ => "not parallel",
        };
        lines.push(format!("from axis to axis: {far} mm, {how}"));
    }
    let n = numbers(&v["numbers"]);
    if !n.is_empty() {
        lines.push(n);
    }
    if v["mass_kg"].is_number() {
        lines.push(format!("mass: {} kg", told(&v["mass_kg"], 6)));
    }
    Ok(Outcome::ok(in_mm(v), lines.join("\n")))
}

/// `rw part help [<topic>...]`. It needs no project.
pub fn help(topics: Vec<String>, schema: bool) -> CmdResult {
    let asked = PartHelpIn {
        topics: Some(topics).filter(|t| !t.is_empty()),
        schema,
        ..PartHelpIn::default()
    };
    let out = rw_project::session::part_help(&asked)?;
    let v = serde_json::to_value(&out).map_err(|e| usage(e.to_string()))?;
    let mut lines = vec![out.summary];
    let list = |lines: &mut Vec<String>, title: &str, topics: &[PartHelpTopic]| {
        if !topics.is_empty() {
            lines.push(format!("{title}:"));
            let rows: Vec<Vec<String>> = (topics.iter())
                .map(|t| vec![format!("  {}", t.name), t.summary.clone()])
                .collect();
            lines.push(table(&rows));
        }
    };
    list(&mut lines, "kinds of feature", &out.kinds);
    list(&mut lines, "ops", &out.ops);
    list(&mut lines, "other topics", &out.topics);
    let written = |lines: &mut Vec<String>,
                   fields: &[String],
                   notes: &[String],
                   schema: &Option<Value>,
                   example: &Option<Value>| {
        lines.extend(fields.iter().map(|f| format!("  {f}")));
        lines.extend(notes.iter().cloned());
        for (title, x) in [("schema", schema), ("example op", example)] {
            if let Some(x) = x {
                let text = serde_json::to_string_pretty(x).unwrap_or_default();
                lines.push(format!("{title}:\n{text}"));
            }
        }
    };
    written(
        &mut lines,
        &out.fields,
        &out.notes,
        &out.schema,
        &out.example,
    );
    for a in &out.answers {
        lines.push(format!("\n{}: {}", a.topic, a.summary));
        list(&mut lines, "other topics", &a.topics);
        written(&mut lines, &a.fields, &a.notes, &a.schema, &a.example);
    }
    Ok(Outcome::ok(in_mm(v), lines.join("\n")))
}

/// `rw part render <part> [--view iso] [--section -y] ...`.
pub fn render(
    opts: &Opts,
    part: &str,
    view: Option<String>,
    look: &super::picture::Look,
    size: Option<&str>,
) -> CmdResult {
    let mut args = look.fields()?;
    args.insert("part".to_owned(), json!(part));
    if let Some(v) = view {
        args.insert("view".to_owned(), json!(v));
    }
    if let Some(s) = size {
        let (w, h) = super::check::imgsize(s)?;
        args.insert("width".to_owned(), json!(w));
        args.insert("height".to_owned(), json!(h));
    }
    let v = opts.call("part_render", args.into(), None)?;
    let bodies: Vec<&str> = (items(&v, "bodies").iter())
        .filter_map(Value::as_str)
        .collect();
    let mut human = format!("{} ({}x{})", text(&v, "path"), v["width"], v["height"]);
    if !bodies.is_empty() {
        human.push_str(&format!("\ndrawn: {}", bodies.join(", ")));
    }
    for n in items(&v, "notes").iter().filter_map(Value::as_str) {
        human.push_str(&format!("\nnote: {n}"));
    }
    Ok(Outcome::ok(in_mm(v), human))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_is_a_name_or_a_point() {
        assert_eq!(
            target("face=Shell · top").unwrap(),
            json!({"face": "Shell · top"})
        );
        assert_eq!(
            target("edge=0, 2.5,-4").unwrap(),
            json!({"edge": [0.0, 2.5, -4.0]})
        );
        assert!(target("face").unwrap_err().message.contains("face=<name"));
    }

    #[test]
    fn numbers_are_as_fine_as_the_reply() {
        assert_eq!(fine(48731.1191, 2), "48731.12");
        assert_eq!(fine(5400.0, 2), "5400");
        assert_eq!(fine(0.012_345_678, 2), "0.0123457");
        assert_eq!(fine(54.475_151, 2), "54.4752");
        assert_eq!(fine(29.000_000_000_1, 4), "29");
        assert_eq!(fine(168.123_456, 4), "168.1235");
        assert_eq!(fine(-0.0, 4), "0");
    }

    #[test]
    fn one_op_is_a_list_of_one() {
        let one = read_ops(r#"{"op":"delete_part"}"#).unwrap();
        assert_eq!(one, json!([{"op": "delete_part"}]));
        assert!(read_ops("set height").unwrap_err().hint.is_some());
        assert_eq!(read_ops("@/no/such/file").unwrap_err().code.exit_code(), 2);
    }
}
