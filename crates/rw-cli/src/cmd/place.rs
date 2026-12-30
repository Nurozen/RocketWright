//! `rw part place`: a custom part put into the rocket (`part_place`).

use clap::Args;
use rw_api::ApiError;
use serde_json::{Map, Value, json};

use super::edit::value;
use super::{CmdResult, Opts, mutation_outcome, usage};

#[derive(Debug, Clone, Default, Args)]
pub struct Place {
    /// The part (`rw part list`).
    pub part: String,
    /// The component's id; the part's own without it. One that is there is
    /// changed.
    #[arg(long)]
    pub id: Option<String>,
    /// The tube it is in and where: `payload_tube.mid`.
    #[arg(long, value_name = "ID.ANCHOR")]
    pub to: Option<String>,
    /// The point of the part that goes there: fore, mid or aft.
    #[arg(long)]
    pub at: Option<String>,
    /// Further aft by this: `"5 mm"`.
    #[arg(long, allow_hyphen_values = true)]
    pub offset: Option<String>,
    /// Turned round the tube's axis: `"45 deg"`.
    #[arg(long, allow_hyphen_values = true)]
    pub spin: Option<String>,
    /// Mount it: the frame of the part that is joined (a mate frame's id, or
    /// fore, mid, aft, axis).
    #[arg(long)]
    pub frame: Option<String>,
    /// Mount it: what it is joined to, `carrier.f45` or `payload_tube.bore`.
    #[arg(long, value_name = "ID.FRAME")]
    pub on: Option<String>,
    /// Moved in the frame it is mounted on: `"0 mm,0 mm,19 mm"`.
    #[arg(long, value_name = "X,Y,Z", allow_hyphen_values = true)]
    pub shift: Option<String>,
    /// Turned about the z axis of the frame it is mounted on.
    #[arg(long, allow_hyphen_values = true)]
    pub turn: Option<String>,
    /// Turned over, so that the two frames face each other.
    #[arg(long)]
    pub flip: bool,
    /// A size of this one: `length="= parent.length - 20 mm"` (more than one:
    /// give it again).
    #[arg(long, value_name = "NAME=VALUE")]
    pub param: Vec<String>,
    /// Material, for the mass.
    #[arg(long)]
    pub material: Option<String>,
    /// Mass of one, in place of volume and density: `"8 g"`.
    #[arg(long)]
    pub mass: Option<String>,
    /// This many, evenly round the axis.
    #[arg(long, value_name = "N")]
    pub count: Option<u32>,
    /// Build and check without writing.
    #[arg(long)]
    pub dry_run: bool,
}

impl Place {
    fn args(&self) -> Result<Value, ApiError> {
        let text = |v: &Option<String>| v.as_ref().map(|t| json!(t));
        let some = |all: Vec<(&str, Option<Value>)>| -> Map<String, Value> {
            let all = all.into_iter();
            all.filter_map(|(k, v)| Some((k.to_owned(), v?))).collect()
        };
        let part = |m: Map<String, Value>| (!m.is_empty()).then(|| Value::from(m));
        let attach = some(vec![
            ("to", text(&self.to)),
            ("at", text(&self.at)),
            ("offset", text(&self.offset)),
            ("spin", text(&self.spin)),
        ]);
        if !attach.is_empty() && self.to.is_none() {
            return Err(usage("--at, --offset and --spin go with --to"));
        }
        let shift = match &self.shift {
            None => None,
            Some(s) => {
                let v: Vec<&str> = s.split(',').map(str::trim).collect();
                let [x, y, z] = v[..] else {
                    return Err(usage(format!("--shift takes X,Y,Z with units, got `{s}`")));
                };
                Some(json!({ "x": x, "y": y, "z": z }))
            }
        };
        let mount = some(vec![
            ("frame", text(&self.frame)),
            ("on", text(&self.on)),
            ("offset", shift),
            ("turn", text(&self.turn)),
            ("flip", self.flip.then(|| json!(true))),
        ]);
        let mut params = Map::new();
        for p in &self.param {
            let Some((name, v)) = p.split_once('=') else {
                return Err(usage(format!("--param takes NAME=VALUE, got `{p}`")));
            };
            params.insert(name.trim().to_owned(), value(v.trim()));
        }
        let round = (self.count).map(|n| json!({ "count": n, "pattern": "radial" }));
        Ok(some(vec![
            ("part", Some(json!(self.part))),
            ("id", text(&self.id)),
            ("attach", part(attach)),
            ("mount", part(mount)),
            ("params", part(params)),
            ("instances", round),
            ("material", text(&self.material)),
            ("mass", text(&self.mass)),
            ("dry_run", Some(json!(self.dry_run))),
        ])
        .into())
    }
}

/// `rw part place <part> --to <id.anchor> ...`.
pub fn place(opts: &Opts, p: &Place) -> CmdResult {
    let v = opts.call("part_place", p.args()?, None)?;
    let sits = &v["sits"];
    let id = v["id"].as_str().unwrap_or("?");
    let head = match (sits["x_fore_mm"].as_f64(), sits["x_aft_mm"].as_f64()) {
        (Some(a), Some(b)) if sits["built"] == true => {
            let short = |x: f64| rw_check::canon::round_sig(x, 6);
            format!("{id}: x {} to {} mm\n", short(a), short(b))
        }
        (Some(a), _) => format!("{id}: from x {a} mm; it is not built yet\n"),
        _ => format!("{id}\n"),
    };
    Ok(mutation_outcome(opts, v, &head, ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_make_the_tool_call() {
        let p = Place {
            part: "strip".into(),
            to: Some("payload_tube.mid".into()),
            frame: Some("f2".into()),
            on: Some("carrier.f45".into()),
            shift: Some("0 mm, 0 mm, 19 mm".into()),
            param: vec!["length== c.carrier.length - 5 mm".into(), "leds=16".into()],
            count: Some(4),
            ..Place::default()
        };
        assert_eq!(
            p.args().unwrap(),
            json!({
                "part": "strip",
                "attach": { "to": "payload_tube.mid" },
                "mount": { "frame": "f2", "on": "carrier.f45",
                           "offset": { "x": "0 mm", "y": "0 mm", "z": "19 mm" } },
                "params": { "length": "= c.carrier.length - 5 mm", "leds": 16 },
                "instances": { "count": 4, "pattern": "radial" },
                "dry_run": false,
            })
        );
        let bad = Place {
            at: Some("mid".into()),
            ..Place::default()
        };
        assert!(bad.args().is_err());
    }
}
