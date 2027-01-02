//! `rw check [--strict] [--sim quick]` and `rw render --view ... [--imgsize WxH]`.

use serde_json::{Value, json};

use rw_units::DimKind;

use super::{CmdResult, Opts, Outcome, diag_lines, kv, num, usage};
use crate::display::{Class, Units};

/// `rw check`: exit 1 on errors, or on warnings with `--strict` (D18).
pub fn check(
    opts: &Opts,
    strict: bool,
    sim: Option<String>,
    config: Option<String>,
    variant: Option<String>,
    set: &[String],
    // A custom part, and the holes of it to look at.
    part: Option<(&str, &[String])>,
) -> CmdResult {
    let mut args = json!({"strict": strict});
    if let Some((p, openings)) = part {
        args["part"] = json!(p);
        if !openings.is_empty() {
            args["openings"] = json!(openings);
        }
    }
    if let Some(s) = sim {
        if s != "quick" {
            return Err(usage(format!("--sim takes `quick`, got `{s}`")));
        }
        args["sim"] = json!("quick");
    }
    if let Some(c) = config {
        args["config"] = json!(c);
    }
    if let Some(v) = variant {
        args["variant"] = json!(v);
    }
    if !set.is_empty() {
        let mut m = serde_json::Map::new();
        for a in set {
            let (k, v) = kv(a)?;
            m.insert(k, json!(v));
        }
        args["set"] = Value::Object(m);
    }
    let v = opts.call("design_check", args, None)?;
    let status = v["status"].as_str().unwrap_or("?").to_string();
    let ok = match status.as_str() {
        "clean" => true,
        "warnings" => !strict,
        _ => false,
    };
    Ok(Outcome {
        human: match part {
            Some(_) => of_part(&v),
            None => report_titled(&v, &opts.units(), "check"),
        },
        value: v,
        ok,
    })
}

/// What `rw check --part` says: the numbers of the rocket are not of the part.
fn of_part(v: &Value) -> String {
    let p = &v["part"];
    let list = |v: &Value| -> Vec<String> {
        let all = v.as_array().into_iter().flatten().filter_map(Value::as_str);
        all.map(str::to_owned).collect()
    };
    let mut lines = vec![format!(
        "check of the part {}: {} ({})",
        p["id"].as_str().unwrap_or("?"),
        v["status"].as_str().unwrap_or("?"),
        p["state"].as_str().unwrap_or("?")
    )];
    lines.push(match list(&p["placed_by"]) {
        by if by.is_empty() => "  not in the rocket".to_owned(),
        by => format!("  placed by {}", by.join(", ")),
    });
    lines.extend(
        list(&p["failed"])
            .iter()
            .map(|f| format!("  in error: {f}")),
    );
    for c in v["clearance"].as_array().into_iter().flatten() {
        lines.push(format!(
            "  {}: {} with {}: {}",
            c["rule"].as_str().unwrap_or("?"),
            c["a"].as_str().unwrap_or("?"),
            c["b"].as_str().unwrap_or("-"),
            if c["pass"] == true { "ok" } else { "fails" }
        ));
    }
    lines.extend(of_solids(&v["solids"]));
    lines.extend(diag_lines(&v["diagnostics"]));
    let (errors, warnings) = (&p["errors_elsewhere"], &p["warnings_elsewhere"]);
    if errors != 0 || warnings != 0 {
        lines.push(format!(
            "  elsewhere in the rocket: {errors} errors, {warnings} warnings"
        ));
    }
    lines.join("\n")
}

/// What the solids of a placed part came to: its fit, its thinnest wall and
/// what lies in front of its holes, in the mm its document is written in.
fn of_solids(s: &Value) -> Vec<String> {
    let mm = |v: &Value| num(&json!(v.as_f64().map(|m| (m * 1e6).round() / 1e3)));
    let named = |v: &Value| {
        let id = v["component"].as_str().unwrap_or("?");
        match v["copy"].as_u64() {
            Some(n) => format!("{id} (copy {n})"),
            None => id.to_owned(),
        }
    };
    let each = |k: &str| s[k].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    for f in each("fits").iter().filter(|f| !f["clearance"].is_null()) {
        let (part, tube) = (named(&f["a"]), f["tube"].as_str().unwrap_or("?"));
        let wall = match &f["wall"] {
            Value::Null => tube.to_owned(),
            w => named(w),
        };
        lines.push(match f["clearance"].as_f64() {
            // By how much is in the finding about it.
            Some(c) if c < -1e-6 => format!("  fit: {part} in {tube}: runs into {wall}"),
            _ => format!(
                "  fit: {part} in {tube}: {} mm to {wall}, the nearest wall",
                mm(&f["clearance"])
            ),
        });
    }
    for w in each("walls").iter().filter(|w| !w["thickness"].is_null()) {
        let id = w["component"].as_str().unwrap_or("?");
        lines.push(format!("  wall: {id}: {} mm at least", mm(&w["thickness"])));
    }
    for o in each("openings") {
        let ends = o["ends"].as_array().into_iter().flatten();
        let ends: Vec<String> = ends
            .map(|e| {
                let by = e["by"].as_array().into_iter().flatten();
                let by: Vec<String> = by
                    .map(|b| format!("{} {} mm away", named(&b["b"]), mm(&b["gap"])))
                    .collect();
                match (e["covered"].as_bool(), by.is_empty()) {
                    (Some(false), true) => "clear".to_owned(),
                    (None, true) => "not checked".to_owned(),
                    (_, _) => by.join(", "),
                }
            })
            .collect();
        let face = o["face"].as_str().unwrap_or("?");
        let of = named(&o["a"]);
        lines.push(format!("  opening: {face} of {of}: {}", ends.join(" | ")));
    }
    lines
}

/// The human form of a check report in display units, headed
/// `<title>: <status> (<tier>)` (`check: clean (static) config c6`).
pub fn report_titled(v: &Value, u: &Units, title: &str) -> String {
    let len = Class::Dim(DimKind::Length);
    let cal = Class::Fixed("cal");
    let mut s = format!(
        "{title}: {} ({})",
        v["status"].as_str().unwrap_or("?"),
        v["tier"].as_str().unwrap_or("?")
    );
    if let Some(c) = v["config"].as_str() {
        s.push_str(&format!(" config {c}"));
    }
    // Length in calibers and the fineness ratio come from the report, so
    // nobody divides length by diameter by hand.
    let length_cal = if v["dims"]["length_cal"].is_null() {
        String::new()
    } else {
        format!(" ({})", u.num(&v["dims"]["length_cal"], cal))
    };
    s.push_str(&format!(
        "\n  length {}{length_cal}, diameter {}",
        u.num(&v["dims"]["length"], len),
        u.num(&v["dims"]["max_diameter"], len)
    ));
    if !v["dims"]["fineness"].is_null() {
        s.push_str(&format!(", fineness {}", num(&v["dims"]["fineness"])));
    }
    s.push_str(&format!(
        "\n  mass liftoff {}, CG {}, CP {}, CNa {}",
        u.num(&v["mass"]["liftoff"], Class::Dim(DimKind::Mass)),
        u.num(&v["mass"]["cg"], len),
        u.num(&v["aero"]["cp"], len),
        num(&v["aero"]["cna"])
    ));
    s.push_str(&format!(
        "\n  stability liftoff {}, burnout {}, min {}",
        u.num(&v["stability"]["liftoff"], cal),
        u.num(&v["stability"]["burnout"], cal),
        u.num(&v["stability"]["min"], cal)
    ));
    for m in v["motor"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "\n  motor {} in {}: fits {}, T/W {}",
            m["motor"].as_str().unwrap_or("?"),
            m["mount"].as_str().unwrap_or("?"),
            m["fits_mount"],
            num(&m["thrust_to_weight"])
        ));
    }
    if let Some(sim) = v.get("sim").filter(|x| !x.is_null()) {
        let vel = Class::Dim(DimKind::Velocity);
        s.push_str(&format!(
            "\n  quick sim: apogee {}, max velocity {}, rail exit {}",
            u.num(&sim["apogee_m"], Class::Altitude),
            u.num(&sim["max_velocity_ms"], vel),
            u.num(&sim["rail_exit_velocity_ms"], vel)
        ));
    }
    for a in v["assertions"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "\n  assert {} {}: {}{}",
            a["id"].as_str().unwrap_or("?"),
            a["expr"].as_str().unwrap_or("?"),
            if a["pass"] == true { "pass" } else { "FAIL" },
            a["message"]
                .as_str()
                .map(|m| format!(" ({m})"))
                .unwrap_or_default()
        ));
    }
    for l in diag_lines(&v["diagnostics"]) {
        s.push_str(&format!("\n  {l}"));
    }
    s
}

/// Parses `WxH`.
pub fn imgsize(s: &str) -> Result<(u32, u32), rw_api::ApiError> {
    let (w, h) = s
        .split_once(['x', 'X'])
        .ok_or_else(|| usage(format!("--imgsize takes WxH, got `{s}`")))?;
    let p = |x: &str| {
        x.trim()
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| usage(format!("--imgsize takes WxH, got `{s}`")))
    };
    Ok((p(w)?, p(h)?))
}

/// The 3D-only `rw render` flags.
#[derive(Debug, Default)]
pub struct Render3d {
    pub explode: Option<f64>,
    pub scheme: Option<String>,
    /// `--compare <version>`: red/amber/green against that version.
    pub compare: Option<String>,
    /// Another camera, a cut, and what is left out or clear.
    pub look: super::picture::Look,
}

/// `rw render --view <view> [--config] [--imgsize WxH] [--explode s] [--scheme check|pbr]
/// [--compare <version>]`, and the options of [`super::picture`].
pub fn render(
    opts: &Opts,
    view: &str,
    config: Option<String>,
    size: Option<String>,
    d3: Render3d,
) -> CmdResult {
    let mut args = json!({"view": view});
    if let Some(c) = config {
        args["config"] = json!(c);
    }
    if let Some(e) = d3.explode {
        args["explode"] = json!(e);
    }
    if let Some(s) = d3.scheme {
        args["scheme"] = json!(s);
    }
    if let Some(v) = d3.compare {
        args["compare"] = json!(v);
    }
    if let Some(s) = size {
        let (w, h) = imgsize(&s)?;
        args["width"] = json!(w);
        args["height"] = json!(h);
    }
    for (k, v) in d3.look.fields()? {
        args[k] = v;
    }
    let v = opts.call("render", args, None)?;
    let notes = v["notes"].as_array().into_iter().flatten();
    let notes = notes.filter_map(Value::as_str).map(|n| format!("\n{n}"));
    let notes: String = notes.collect();
    let human = format!(
        "{} ({}x{}){notes}{}",
        v["path"].as_str().unwrap_or("?"),
        v["width"],
        v["height"],
        crate::legend::human(&v["legend"], &opts.units())
    );
    Ok(Outcome::ok(v, human))
}

#[cfg(test)]
mod tests {
    #[test]
    fn imgsize_parses() {
        assert_eq!(super::imgsize("800x600").unwrap(), (800, 600));
        assert!(super::imgsize("800").is_err());
        assert!(super::imgsize("0x5").is_err());
    }
}
