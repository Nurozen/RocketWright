//! `rw import ork`, `rw motor import`, and `rw export` (M2.5, M2.6).
//!
//! Inside a project, imports run `import_file` (forwarded to the live owner
//! when one runs; one history step that replaces the model). `rw import ork`
//! on a directory with no project creates one from the file instead.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::project::parse_display_units;
use rw_api::{ApiError, ExportFormat};

use super::{CmdResult, Opts, Outcome, cli_path, diag_lines, fmt_f, mutation_outcome, usage};

/// The lines `rw import` prints before the mutation summary.
fn import_head(v: &Value, created: Option<&Path>) -> String {
    let mut h = String::new();
    if let Some(d) = created {
        h.push_str(&format!("created a project in {}\n", d.display()));
    }
    let n = v["imported"].as_array().map_or(0, Vec::len);
    h.push_str(&format!("imported {n} item(s)\n"));
    for l in diag_lines(&v["diagnostics"]) {
        h.push_str(&format!("  {l}\n"));
    }
    h
}

/// `rw import ork <file> [dir] [--display-units <key=unit,...>] [--dry-run]`.
/// `--display-units` applies when the import creates the project; inside an
/// existing project it is refused, because the project's manifest keeps its
/// own units.
pub fn import_ork(
    opts: &Opts,
    file: &str,
    dir: Option<PathBuf>,
    display_units: Vec<String>,
    dry_run: bool,
) -> CmdResult {
    let display_units = parse_display_units(&display_units)?;
    let path = cli_path(file);
    let target = dir.or_else(|| opts.project.clone());
    // An explicit directory that is not a project, or a working directory
    // outside any project: create the project from the file.
    let create_in = match &target {
        Some(d) if !rw_project::layout::is_project(d) => Some(d.clone()),
        Some(_) => None,
        None => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            rw_project::layout::find_root(&cwd).is_none().then_some(cwd)
        }
    };
    if let Some(d) = create_in {
        let ctx = crate::forward::cli_ctx(Some("rw import ork".into()));
        let out = rw_project::create::import_project(&d, &path, &display_units, dry_run, &ctx)?;
        let v = serde_json::to_value(&out).map_err(|e| usage(e.to_string()))?;
        let head = import_head(&v, (!dry_run).then_some(d.as_path()));
        let created = Opts {
            project: Some(d.clone()),
            ..opts.clone()
        };
        return Ok(mutation_outcome(&created, v, &head, ""));
    }
    if !display_units.is_empty() {
        return Err(usage(
            "--display-units applies only when the import creates a project",
        ));
    }
    let opts = Opts {
        project: target.or_else(|| opts.project.clone()),
        ..opts.clone()
    };
    let v = opts.call(
        "import_file",
        json!({"path": path, "kind": "ork", "dry_run": dry_run}),
        None,
    )?;
    let head = import_head(&v, None);
    Ok(mutation_outcome(&opts, v, &head, ""))
}

/// What `rw export` was given: the format and path, then one field per flag.
#[derive(Debug, Clone, Default)]
pub struct ExportArgs {
    pub format: String,
    pub path: Option<String>,
    pub config: Option<String>,
    pub run: Option<String>,
    pub allow_outside: bool,
    /// `--component <id>`, repeatable.
    pub components: Vec<String>,
    /// `--part <id>`: a custom part by itself.
    pub part: Option<String>,
    /// `--assembly`: one STEP file, everything where the rocket has it.
    pub assembly: bool,
    pub children: bool,
    pub merge: bool,
    /// `--instances one|all`.
    pub instances: Option<String>,
    /// `--placement print|design`.
    pub placement: Option<String>,
    pub tolerance: Option<String>,
    pub no_tab_slots: bool,
    pub slot_clearance: Option<String>,
    pub min_wall: Option<String>,
    /// `--bed <x>,<y>,<z>`.
    pub bed: Option<String>,
    pub dry_run: bool,
}

/// The `export_file` arguments for `a`. A relative path is relative to the
/// working directory, and a trailing `/` (a folder for several files) is kept.
fn export_tool_args(a: &ExportArgs) -> Result<Value, ApiError> {
    let format = a.format.to_ascii_lowercase();
    if ExportFormat::from_name(&format).is_none() {
        let known: Vec<&str> = ExportFormat::ALL.iter().map(|f| f.name()).collect();
        return Err(usage(format!(
            "unknown export format `{format}` ({})",
            known.join(", ")
        )));
    }
    let mut args = json!({"format": format});
    match a.path.as_deref() {
        Some(path) => {
            let p = Path::new(path);
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .join(p)
            };
            args["path"] = json!(abs.display().to_string());
        }
        None if a.dry_run => {}
        None => {
            return Err(usage(format!(
                "rw export {format} needs a path (or --dry-run to compute it without writing)"
            )));
        }
    }
    if let Some(c) = &a.config {
        args["config"] = json!(c);
    }
    if let Some(r) = &a.run {
        args["run"] = json!(r);
    }
    if a.allow_outside {
        args["allow_outside"] = json!(true);
    }
    if !a.components.is_empty() {
        args["components"] = json!(a.components);
    }
    if let Some(p) = &a.part {
        args["part"] = json!(p);
    }
    if a.assembly {
        args["assembly"] = json!(true);
    }
    if a.children {
        args["include_children"] = json!(true);
    }
    if a.merge {
        args["merge"] = json!(true);
    }
    if a.no_tab_slots {
        args["tab_slots"] = json!(false);
    }
    for (key, value) in [("instances", &a.instances), ("placement", &a.placement)] {
        if let Some(v) = value {
            args[key] = json!(v);
        }
    }
    for (key, flag, value, zero) in [
        ("tolerance", "--tolerance", &a.tolerance, false),
        (
            "slot_clearance",
            "--slot-clearance",
            &a.slot_clearance,
            true,
        ),
        ("min_wall", "--min-wall", &a.min_wall, true),
    ] {
        if let Some(v) = value {
            args[key] = json!(length_flag(flag, v, zero)?);
        }
    }
    if let Some(bed) = &a.bed {
        let sides: Vec<&str> = bed.split(',').map(str::trim).collect();
        if sides.len() != 3 || sides.iter().any(|s| s.is_empty()) {
            return Err(usage(format!(
                "--bed takes three lengths, <x>,<y>,<z> (e.g. 256mm,256mm,256mm), not `{bed}`"
            )));
        }
        let sides = sides
            .iter()
            .map(|side| length_flag("--bed", side, false))
            .collect::<Result<Vec<String>, ApiError>>()?;
        args["bed"] = json!(sides);
    }
    if a.dry_run {
        args["dry_run"] = json!(true);
    }
    Ok(args)
}

/// The text a length flag sends to the session, or its refusal in the
/// words `rw set` uses for the same mistake (`RW-E021 unit-missing` for a
/// bare number). A bare `0` needs no unit where 0 is a value the option
/// takes (`zero`: `--min-wall 0` turns the check off, `--slot-clearance 0`
/// is a tight fit) and is sent as `0 mm`; elsewhere it is refused like any
/// other bare number. Only the text is checked here; the range is the
/// session's.
fn length_flag(flag: &str, text: &str, zero: bool) -> Result<String, ApiError> {
    let bare = text.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    if bare == Some(0.0) && zero {
        return Ok("0 mm".to_string());
    }
    let parsed = if bare.is_some() {
        // A bare number, 0 included: the unit is missing, as `rw set`
        // says of a length.
        Err(rw_units::UnitError::UnitMissing {
            expected: rw_units::DimKind::Length,
        })
    } else {
        rw_units::parse_for(text, rw_units::DimKind::Length).map(|_| ())
    };
    match parsed {
        // A unit of another kind passes the schema; the session names it
        // by its field (`` `min_wall`: expected a unit of m, found kg ``).
        Ok(()) | Err(rw_units::UnitError::DimensionMismatch { .. }) => Ok(text.to_string()),
        Err(e) => {
            let example = match (&e, bare) {
                (rw_units::UnitError::UnitMissing { .. }, Some(v)) if v != 0.0 => {
                    format!("{} mm", text.trim())
                }
                _ if flag == "--bed" => "256 mm".to_string(),
                _ => "0.2 mm".to_string(),
            };
            let mut err = usage(format!("{flag} `{text}`: {e}"));
            err.hint = Some(format!("write a value with a unit, e.g. \"{example}\""));
            Err(err)
        }
    }
}

/// `98 x 98 x 240 mm`: the box around the solids named in `names` (all of
/// `solids` when the file names none), from their `min_mm` and `max_mm`. A
/// DXF or SVG file is a flat drawing (`flat`): `100 x 84 mm`.
fn size_mm(solids: &[Value], names: &[&str], flat: bool) -> Option<String> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut any = false;
    for s in solids {
        if !names.is_empty() && !s["name"].as_str().is_some_and(|n| names.contains(&n)) {
            continue;
        }
        for k in 0..3 {
            lo[k] = lo[k].min(s["min_mm"][k].as_f64()?);
            hi[k] = hi[k].max(s["max_mm"][k].as_f64()?);
        }
        any = true;
    }
    any.then(|| {
        if flat {
            format!("{} x {} mm", fmt_f(hi[0] - lo[0]), fmt_f(hi[1] - lo[1]))
        } else {
            format!(
                "{} x {} x {} mm",
                fmt_f(hi[0] - lo[0]),
                fmt_f(hi[1] - lo[1]),
                fmt_f(hi[2] - lo[2])
            )
        }
    })
}

/// `, 3 cuts, 2 tab slots`: what was applied to the solids in `names` (all
/// of `solids` when the file names none), when anything was; for a STEP
/// file, then its exact faces (`, 16 faces`, R9.7).
fn applied(solids: &[Value], names: &[&str]) -> String {
    let held = || {
        solids
            .iter()
            .filter(|s| names.is_empty() || s["name"].as_str().is_some_and(|n| names.contains(&n)))
    };
    let sum = |key: &str| held().filter_map(|s| s[key].as_u64()).sum::<u64>();
    let mut out = String::new();
    for (n, one, many) in [
        (sum("cuts"), "cut", "cuts"),
        (sum("tab_slots"), "tab slot", "tab slots"),
        (sum("faces"), "face", "faces"),
    ] {
        if n > 0 {
            out.push_str(&format!(", {n} {}", if n == 1 { one } else { many }));
        }
    }
    out
}

/// `, 1 of 3`: a solid that is one instance of a set (`instances: one`),
/// so a person does not take one fin for the whole set. A file of several
/// such solids names each (`, fins 1 of 3, fins_airfoil 1 of 3`).
fn one_of_set(solids: &[Value], names: &[&str]) -> String {
    let held: Vec<&Value> = solids
        .iter()
        .filter(|s| names.is_empty() || s["name"].as_str().is_some_and(|n| names.contains(&n)))
        .collect();
    let several = held.len() > 1;
    let mut out = String::new();
    for s in held {
        let Some(n) = s["instance_count"].as_u64() else {
            continue;
        };
        if s.get("instance").is_some_and(|i| !i.is_null()) {
            continue;
        }
        if several {
            out.push_str(&format!(", {} 1 of {n}", s["name"].as_str().unwrap_or("?")));
        } else {
            out.push_str(&format!(", 1 of {n}"));
        }
    }
    out
}

/// What `rw export` prints: one line per file (with its size in mm for a
/// part export, and the cuts and tab slots applied when there are any), then
/// what was skipped and why, or approximated, then warnings.
fn export_human(v: &Value) -> String {
    let verb = if v["dry_run"].as_bool() == Some(true) {
        "would write"
    } else {
        "wrote"
    };
    let line = |f: &Value, size: Option<String>| {
        format!(
            "{verb} {}{} ({} bytes, sha256 {})",
            f["path"].as_str().unwrap_or("?"),
            size.map(|s| format!(": {s}")).unwrap_or_default(),
            f["bytes"].as_u64().unwrap_or(0),
            f["sha256"].as_str().unwrap_or("?")
        )
    };
    let solids = v["solids"].as_array().map_or(&[][..], Vec::as_slice);
    let mut lines = Vec::new();
    match v["files"].as_array().filter(|f| !f.is_empty()) {
        Some(files) => {
            for f in files {
                let names: Vec<&str> = f["solids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                // A file that names no solids is described only when it is the one file.
                let size = if names.is_empty() && files.len() > 1 {
                    None
                } else {
                    let path = f["path"].as_str().unwrap_or("").to_ascii_lowercase();
                    let flat = path.ends_with(".dxf") || path.ends_with(".svg");
                    size_mm(solids, &names, flat)
                        .map(|s| s + &applied(solids, &names) + &one_of_set(solids, &names))
                };
                lines.push(line(f, size));
            }
        }
        None => lines.push(line(v, None)),
    }
    for t in v["threads"].as_array().into_iter().flatten() {
        let name = t["feature"].as_str().unwrap_or("?");
        lines.push(format!("{name}: {}", super::part::thread_words(t)));
    }
    let reasons = v["skipped_reasons"].as_array().filter(|r| !r.is_empty());
    if let Some(reasons) = reasons {
        for r in reasons {
            lines.push(format!(
                "skipped {}: {}",
                r["id"].as_str().unwrap_or("?"),
                r["reason"].as_str().unwrap_or("?")
            ));
        }
    } else if let Some(items) = v["skipped"].as_array() {
        let names: Vec<&str> = items.iter().filter_map(|x| x.as_str()).collect();
        if !names.is_empty() {
            lines.push(format!("skipped: {}", names.join(", ")));
        }
    }
    for item in v["approximated"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str())
    {
        lines.push(format!("approximated: {item}"));
    }
    lines.extend(diag_lines(&v["diagnostics"]));
    lines.join("\n")
}

/// `rw export <format> [path] [--config <id>] [--run <ref>] [--allow-outside]`
/// and, for parts, `[--component <id>]... [--children] [--merge]
/// [--instances one|all] [--placement print|design] [--assembly] [--tolerance <length>]
/// [--no-tab-slots] [--slot-clearance <length>] [--min-wall <length>]
/// [--bed <x>,<y>,<z>] [--dry-run]`. The formats are the contract's
/// (`ExportFormat`). A relative path is relative to the working directory; it
/// must land inside the project unless `--allow-outside` is given.
pub fn export(opts: &Opts, a: ExportArgs) -> CmdResult {
    let args = export_tool_args(&a)?;
    let allow_outside = a.allow_outside;
    // The session is sent an absolute path; its errors show the one typed.
    let sent = args["path"].as_str().map(str::to_string);
    let typed = a.path.clone();
    let v = opts.call("export_file", args, None).map_err(|mut e| {
        if let (Some(sent), Some(typed)) = (&sent, &typed)
            && sent != typed
        {
            e.message = e.message.replace(sent.as_str(), typed);
        }
        // The session's hint is for the agent's path; a person at a terminal has the flag.
        if !allow_outside && e.message.contains("outside the project") {
            e.hint = Some("pass --allow-outside to write there".into());
        }
        e
    })?;
    let human = export_human(&v);
    let mut v = v;
    if v["solids"].as_array().is_some_and(|s| !s.is_empty()) {
        v["units"] = crate::display::part_units_map(&v);
    }
    Ok(Outcome::ok(v, human))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &ExportArgs) -> Value {
        export_tool_args(a).unwrap()
    }

    #[test]
    fn export_flags_become_tool_arguments() {
        // No flag: exactly what the command sent before parts could be exported.
        let plain = args(&ExportArgs {
            format: "GLB".into(),
            path: Some("/p/out/rocket.glb".into()),
            ..ExportArgs::default()
        });
        assert_eq!(plain, json!({"format": "glb", "path": "/p/out/rocket.glb"}));

        let all = args(&ExportArgs {
            format: "3mf".into(),
            path: Some("/p/out/".into()),
            config: Some("default".into()),
            run: None,
            allow_outside: true,
            part: None,
            assembly: false,
            components: vec!["body".into(), "fins".into()],
            children: true,
            merge: true,
            instances: Some("all".into()),
            placement: Some("design".into()),
            tolerance: Some("0.05mm".into()),
            no_tab_slots: true,
            slot_clearance: Some("0.2mm".into()),
            min_wall: Some("1 mm".into()),
            bed: Some("200mm, 210mm,180mm".into()),
            dry_run: true,
        });
        assert_eq!(
            all,
            json!({
                "format": "3mf",
                "path": "/p/out/",
                "config": "default",
                "allow_outside": true,
                "components": ["body", "fins"],
                "include_children": true,
                "merge": true,
                "instances": "all",
                "placement": "design",
                "tolerance": "0.05mm",
                "tab_slots": false,
                "slot_clearance": "0.2mm",
                "min_wall": "1 mm",
                "bed": ["200mm", "210mm", "180mm"],
                "dry_run": true,
            })
        );
        // The arguments are the contract's: they deserialize into the tool input.
        let typed: rw_api::ExportFileIn = serde_json::from_value(all).unwrap();
        assert_eq!(typed.format, ExportFormat::ThreeMf);
        assert_eq!(typed.tab_slots, Some(false));
        assert_eq!(typed.part_options().len(), 10);

        // A dry run may leave the path out; a real export may not.
        let dry = args(&ExportArgs {
            format: "stl".into(),
            dry_run: true,
            ..ExportArgs::default()
        });
        assert_eq!(dry, json!({"format": "stl", "dry_run": true}));
        let e = export_tool_args(&ExportArgs {
            format: "stl".into(),
            ..ExportArgs::default()
        })
        .unwrap_err();
        assert!(e.message.contains("needs a path"), "{}", e.message);
    }

    #[test]
    fn export_formats_come_from_the_contract() {
        for f in ExportFormat::ALL {
            let v = args(&ExportArgs {
                format: f.name().to_ascii_uppercase(),
                dry_run: true,
                ..ExportArgs::default()
            });
            assert_eq!(v["format"], f.name());
        }
        let e = export_tool_args(&ExportArgs {
            format: "obj".into(),
            dry_run: true,
            ..ExportArgs::default()
        })
        .unwrap_err();
        assert_eq!(
            e.message,
            "unknown export format `obj` (ork, rasp, glb, stl, csv, 3mf, step, dxf, svg)"
        );
    }

    #[test]
    fn export_bed_takes_three_lengths() {
        for bad in ["200mm", "200mm,200mm", "1mm,2mm,3mm,4mm", "200mm,,180mm"] {
            let e = export_tool_args(&ExportArgs {
                format: "stl".into(),
                bed: Some(bad.into()),
                dry_run: true,
                ..ExportArgs::default()
            })
            .unwrap_err();
            assert!(e.message.contains("--bed takes three lengths"), "{bad}");
        }
    }

    #[test]
    fn export_prints_a_step_solid_with_its_faces() {
        let sha = "ef".repeat(32);
        let v = json!({
            "path": "out/body.step", "bytes": 70000, "sha256": sha,
            "files": [{"path": "out/body.step", "bytes": 70000, "sha256": sha, "solids": ["body"]}],
            "solids": [{"name": "body", "component_ids": ["body"], "min_mm": [-49.0, -49.0, 0.0],
                "max_mm": [49.0, 49.0, 240.0], "size_mm": [98.0, 98.0, 240.0],
                "volume_mm3": 143684.4, "parts": 1, "tab_slots": 3, "faces": 16,
                "faces_by_surface": {"cylinder": 2, "plane": 14}}],
        });
        assert_eq!(
            export_human(&v),
            format!(
                "wrote out/body.step: 98 x 98 x 240 mm, 3 tab slots, 16 faces (70000 bytes, sha256 {sha})"
            )
        );
    }

    #[test]
    fn export_prints_a_flat_outline_with_two_sizes() {
        let sha = "cd".repeat(32);
        let v = json!({
            "path": "out/fins.dxf", "bytes": 900, "sha256": sha,
            "files": [{"path": "out/fins.dxf", "bytes": 900, "sha256": sha, "solids": ["fins"],
                "entities": [{"layer": "OUTLINE", "kind": "LWPOLYLINE", "count": 1}]}],
            "solids": [{"name": "fins", "component_ids": ["fins"], "min_mm": [0.0, 0.0, 0.0],
                "max_mm": [100.0, 84.0, 0.0], "size_mm": [100.0, 84.0, 0.0],
                "volume_mm3": 17520.0, "parts": 1}],
        });
        assert_eq!(
            export_human(&v),
            format!("wrote out/fins.dxf: 100 x 84 mm (900 bytes, sha256 {sha})")
        );
    }

    #[test]
    fn export_prints_one_line_per_file_with_its_size_in_mm() {
        let sha = "ab".repeat(32);
        // A whole-rocket export has no file list: the line it always printed.
        let old = json!({"path": "out/rocket.ork", "bytes": 10, "sha256": sha, "skipped": ["ox_tank"],
            "approximated": ["fins: wedge written as airfoil"]});
        assert_eq!(
            export_human(&old),
            format!(
                "wrote out/rocket.ork (10 bytes, sha256 {sha})\nskipped: ox_tank\napproximated: fins: wedge written as airfoil"
            )
        );
        let solid = |name: &str, min: [f64; 3], max: [f64; 3]| {
            json!({"name": name, "component_ids": [name], "min_mm": min, "max_mm": max,
                "size_mm": [max[0] - min[0], max[1] - min[1], max[2] - min[2]],
                "volume_mm3": 1.0, "parts": 1})
        };
        let parts = json!({
            "path": "out/body.stl", "bytes": 100, "sha256": sha,
            "files": [
                {"path": "out/body.stl", "bytes": 100, "sha256": sha, "solids": ["body"]},
                {"path": "out/fins.stl", "bytes": 1484, "sha256": sha, "solids": ["fins"]},
            ],
            "solids": [
                solid("body", [-49.0, -49.0, 0.0], [49.0, 49.0, 240.0]),
                solid("fins", [-50.0, -42.0, 0.0], [50.0, 42.0, 3.0]),
            ],
            "skipped": ["chute"],
            "skipped_reasons": [{"id": "chute", "reason": "A parachute is not a printable part."}],
            "diagnostics": [{"code": "RW-W300", "severity": "warning", "path": "/c/fins",
                "message": "fins is 0.5 mm thick, under the 0.8 mm minimum wall"}],
        });
        let mut parts = parts;
        parts["solids"][0]["tab_slots"] = json!(3);
        parts["solids"][0]["cuts"] = json!(1);
        parts["solids"][1]["cuts"] = json!(0);
        let lines: Vec<String> = export_human(&parts).lines().map(str::to_string).collect();
        assert_eq!(
            lines[..3],
            [
                format!(
                    "wrote out/body.stl: 98 x 98 x 240 mm, 1 cut, 3 tab slots (100 bytes, sha256 {sha})"
                ),
                format!("wrote out/fins.stl: 100 x 84 x 3 mm (1484 bytes, sha256 {sha})"),
                "skipped chute: A parachute is not a printable part.".to_string(),
            ]
        );
        assert_eq!(lines.len(), 4);
        assert!(lines[3].starts_with("RW-W300 warning"), "{}", lines[3]);

        // One 3MF file holding both: the box around its solids, and a dry run says so.
        let mut one = parts.clone();
        one["dry_run"] = json!(true);
        one["files"] =
            json!([{"path": "body.3mf", "bytes": 5, "sha256": sha, "solids": ["body", "fins"]}]);
        assert!(
            export_human(&one).starts_with(
                "would write body.3mf: 100 x 98 x 240 mm, 1 cut, 3 tab slots (5 bytes"
            ),
            "{}",
            export_human(&one)
        );

        // G4: one fin of a set of three says so; `fins-2` of `instances:
        // all` names itself.
        let mut set = parts.clone();
        set["solids"][1]["instance_count"] = json!(3);
        let lines: Vec<String> = export_human(&set).lines().map(str::to_string).collect();
        assert_eq!(
            lines[1],
            format!("wrote out/fins.stl: 100 x 84 x 3 mm, 1 of 3 (1484 bytes, sha256 {sha})")
        );
        let mut all = set.clone();
        all["solids"][1]["instance"] = json!(2);
        assert!(!export_human(&all).contains("1 of 3"));
        let mut both = set.clone();
        both["solids"][0]["instance_count"] = json!(2);
        both["files"] =
            json!([{"path": "kit.3mf", "bytes": 5, "sha256": sha, "solids": ["body", "fins"]}]);
        assert!(
            export_human(&both).contains(", body 1 of 2, fins 1 of 3 ("),
            "{}",
            export_human(&both)
        );
    }

    /// A length flag without a unit is refused in the
    /// words `rw set` uses for the same mistake, before the call is sent.
    #[test]
    fn a_length_flag_without_a_unit_says_it_needs_one() {
        let dry = |a: ExportArgs| {
            export_tool_args(&ExportArgs {
                format: "stl".into(),
                components: vec!["body".into()],
                dry_run: true,
                ..a
            })
        };
        for (a, flag) in [
            (
                ExportArgs {
                    tolerance: Some("0.02".into()),
                    ..ExportArgs::default()
                },
                "--tolerance `0.02`",
            ),
            (
                ExportArgs {
                    min_wall: Some("1".into()),
                    ..ExportArgs::default()
                },
                "--min-wall `1`",
            ),
            (
                ExportArgs {
                    slot_clearance: Some("0.2".into()),
                    ..ExportArgs::default()
                },
                "--slot-clearance `0.2`",
            ),
            (
                ExportArgs {
                    bed: Some("200,200mm,200mm".into()),
                    ..ExportArgs::default()
                },
                "--bed `200`",
            ),
        ] {
            let e = dry(a).unwrap_err();
            assert!(e.message.starts_with(flag), "{}", e.message);
            assert!(
                e.message.contains("unit-missing: a length needs a unit"),
                "{}",
                e.message
            );
            let hint = e.hint.unwrap();
            assert!(
                hint.starts_with("write a value with a unit, e.g. \""),
                "{hint}"
            );
        }
        // A unit of another kind is the session's to name, by its field.
        assert!(
            dry(ExportArgs {
                tolerance: Some("0.02 kg".into()),
                ..ExportArgs::default()
            })
            .is_ok()
        );
        // With a unit the flags pass to the session as typed; a bare `0`
        // where 0 is a value the option takes is sent as `0 mm`.
        let v = dry(ExportArgs {
            tolerance: Some("0.02mm".into()),
            min_wall: Some("0".into()),
            slot_clearance: Some("0.0".into()),
            ..ExportArgs::default()
        })
        .unwrap();
        assert_eq!(v["tolerance"], "0.02mm");
        assert_eq!(v["min_wall"], "0 mm");
        assert_eq!(v["slot_clearance"], "0 mm");
        // Where 0 is not a value the option takes, a bare `0` gets the
        // words of any other bare number.
        for (a, flag) in [
            (
                ExportArgs {
                    tolerance: Some("0".into()),
                    ..ExportArgs::default()
                },
                "--tolerance `0`",
            ),
            (
                ExportArgs {
                    bed: Some("0,0,0".into()),
                    ..ExportArgs::default()
                },
                "--bed `0`",
            ),
        ] {
            let e = dry(a).unwrap_err();
            assert!(e.message.starts_with(flag), "{}", e.message);
            assert!(
                e.message.contains("unit-missing: a length needs a unit"),
                "{}",
                e.message
            );
            let hint = e.hint.unwrap();
            assert!(!hint.contains("\"0 mm\""), "{hint}");
        }
    }
}
