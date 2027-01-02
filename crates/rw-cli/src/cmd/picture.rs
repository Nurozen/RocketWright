//! The options that say what a picture shows, the same for a custom part
//! (`rw part render`) and for the rocket (`rw render`).

use clap::Args;
use rw_api::ApiError;
use serde_json::{Map, Value, json};

use super::usage;

#[derive(Debug, Clone, Default, Args)]
pub struct Look {
    /// Look from this direction instead: `1,-1,1`.
    #[arg(long, value_name = "X,Y,Z", allow_hyphen_values = true)]
    pub from: Option<String>,
    /// The direction that is up in the picture.
    #[arg(long, value_name = "X,Y,Z", allow_hyphen_values = true)]
    pub up: Option<String>,
    /// The point in the middle of the picture, in mm.
    #[arg(long, value_name = "X,Y,Z", allow_hyphen_values = true)]
    pub center: Option<String>,
    /// Show this many mm from the lower to the upper edge: a closer look.
    #[arg(long, value_name = "MM")]
    pub span: Option<f64>,
    /// Cut it open: what is on this side goes (`x`, `-y`, `1,0,1`), from the
    /// middle or from a point in mm (`-y@0,12.5,0`).
    #[arg(long, value_name = "SIDE[@X,Y,Z]", allow_hyphen_values = true)]
    pub section: Option<String>,
    /// Draw only this (more than one: give it again).
    #[arg(long, value_name = "ID")]
    pub isolate: Vec<String>,
    /// Leave this out.
    #[arg(long, value_name = "ID")]
    pub hide: Vec<String>,
    /// Draw this so that one sees through it.
    #[arg(long, value_name = "ID")]
    pub clear: Vec<String>,
    /// `night`: in the dark, lit by what of it gives off light. Left out:
    /// `studio`.
    #[arg(long, value_name = "LOOK")]
    pub look: Option<String>,
}

fn triple(what: &str, text: &str) -> Result<Value, ApiError> {
    let v: Option<Vec<f64>> = text.split(',').map(|x| x.trim().parse().ok()).collect();
    match v {
        Some(v) if v.len() == 3 => Ok(json!(v)),
        _ => Err(usage(format!("{what} takes X,Y,Z, got `{text}`"))),
    }
}

/// `x`, `-y` or a triple.
fn side(text: &str) -> Result<Value, ApiError> {
    let (sign, axis) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let Some(k) = ["x", "y", "z"].iter().position(|a| *a == axis) else {
        return triple("--section", text);
    };
    let mut v = [0.0; 3];
    v[k] = sign;
    Ok(json!(v))
}

impl Look {
    /// The fields of the tool's input these options are.
    pub fn fields(&self) -> Result<Map<String, Value>, ApiError> {
        let mut camera = Map::new();
        for (key, what, v) in [
            ("from", "--from", &self.from),
            ("up", "--up", &self.up),
            ("center_mm", "--center", &self.center),
        ] {
            if let Some(v) = v {
                camera.insert(key.to_owned(), triple(what, v)?);
            }
        }
        if let Some(h) = self.span {
            camera.insert("height_mm".to_owned(), json!(h));
        }
        let mut out = Map::new();
        if !camera.is_empty() {
            out.insert("camera".to_owned(), camera.into());
        }
        if let Some(s) = &self.section {
            let mut cut = Map::new();
            let (way, through) = match s.split_once('@') {
                Some((w, p)) => (w, Some(p)),
                None => (s.as_str(), None),
            };
            cut.insert("normal".to_owned(), side(way.trim())?);
            if let Some(p) = through {
                cut.insert("through_mm".to_owned(), triple("--section", p)?);
            }
            out.insert("section".to_owned(), cut.into());
        }
        for (key, v) in [
            ("isolate", &self.isolate),
            ("hide", &self.hide),
            ("clear", &self.clear),
        ] {
            if !v.is_empty() {
                out.insert(key.to_owned(), json!(v));
            }
        }
        if let Some(l) = &self.look {
            out.insert("look".to_owned(), json!(l));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_become_the_fields_of_the_tool() {
        let look = Look {
            from: Some("1, -1, 1".into()),
            span: Some(20.0),
            section: Some("-y@0,12.5,0".into()),
            hide: vec!["lid".into()],
            look: Some("night".into()),
            ..Look::default()
        };
        assert_eq!(
            Value::Object(look.fields().unwrap()),
            json!({
                "camera": { "from": [1.0, -1.0, 1.0], "height_mm": 20.0 },
                "section": { "normal": [0.0, -1.0, 0.0], "through_mm": [0.0, 12.5, 0.0] },
                "hide": ["lid"],
                "look": "night",
            })
        );
        assert_eq!(side("1,0,1").unwrap(), json!([1.0, 0.0, 1.0]));
        assert!(side("w").is_err());
        assert!(Look::default().fields().unwrap().is_empty());
    }
}
