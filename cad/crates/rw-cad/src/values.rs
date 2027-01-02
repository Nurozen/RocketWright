//! What a document's expressions come to, for the shell tool and the tests.
//!
//! In the product the session works every value out and sends the numbers
//! (`rw_part::worker::PartSource::values`); this does the same for a document
//! on its own, so it knows the part's parameters and nothing of a rocket.

use std::collections::BTreeMap;

use rw_model::expr::{self, ExprError, ExprErrorKind, Resolve, Val};
use rw_part::document::{PartDoc, QuantityKind, Value};

/// The number of every value of `doc` by its pointer, in millimetres, degrees
/// and plain numbers, with the values in `set` changed: a parameter by its
/// name, a sketch's dimension as `<sketch name>/<dimension name>`.
///
/// # Errors
/// The pointer or name of the value that has none, and why.
pub fn resolve(doc: &PartDoc, set: &[(String, String)]) -> Result<BTreeMap<String, f64>, String> {
    let mut params = BTreeMap::new();
    for (name, p) in &doc.params {
        params.insert(name.as_str(), (p.kind, p.value.clone()));
    }
    let mut changed = BTreeMap::new();
    for (name, text) in set {
        if let Some((sketch, dimension)) = name.split_once('/') {
            let (at, kind) = dimension_at(doc, sketch, dimension)
                .ok_or_else(|| format!("there is no dimension `{name}`"))?;
            let v = Value::parse(text, kind).map_err(|e| format!("{name}: {}", e.message))?;
            changed.insert(at, v);
            continue;
        }
        let Some((kind, value)) = params.get_mut(name.as_str()) else {
            return Err(format!("there is no parameter `{name}`"));
        };
        *value = Value::parse(text, *kind).map_err(|e| format!("{name}: {}", e.message))?;
    }
    let scope = Scope { params };
    let mut out = BTreeMap::new();
    for (at, kind, value) in doc.values() {
        let value = changed.get(&at).unwrap_or(value);
        // A changed parameter is read from the scope, not from the document.
        let value = (at.strip_prefix("/params/"))
            .and_then(|rest| rest.strip_suffix("/value"))
            .and_then(|name| scope.params.get(name))
            .map_or(value, |(_, v)| v);
        let mut open = Vec::new();
        let si = scope
            .value(value, kind, &mut open)
            .map_err(|e| format!("{at}: {e}"))?;
        out.insert(at, from_si(si, kind));
    }
    Ok(out)
}

/// The pointer to a sketch's dimension and what it measures.
fn dimension_at(doc: &PartDoc, sketch: &str, name: &str) -> Option<(String, QuantityKind)> {
    let i = doc.features.iter().position(|f| f.name == sketch)?;
    let all = &doc.features[i].sketch.as_ref()?.dimensions;
    let n = all.iter().position(|d| d.name == name)?;
    Some((
        format!("/features/{i}/dimensions/{n}/value"),
        all[n].quantity(),
    ))
}

fn from_si(si: f64, kind: QuantityKind) -> f64 {
    match kind {
        // By way of the decimal text, so 0.15 m is 150 mm and not a rounding
        // away from it.
        QuantityKind::Length => tidy(si * 1e3),
        QuantityKind::Angle => tidy(si.to_degrees()),
        QuantityKind::Count | QuantityKind::Ratio => si,
    }
}

/// `x` rounded at its 15th digit: what a decimal in the document meant.
fn tidy(x: f64) -> f64 {
    format!("{x:.14e}").parse().unwrap_or(x)
}

struct Scope<'a> {
    params: BTreeMap<&'a str, (QuantityKind, Value)>,
}

impl Scope<'_> {
    fn value(&self, v: &Value, kind: QuantityKind, open: &mut Vec<String>) -> Result<f64, String> {
        if let Some(si) = v.literal() {
            return Ok(si);
        }
        let e = v.expr().ok_or_else(|| format!("`{v}` does not read"))?;
        let mut names = Names { scope: self, open };
        let val = expr::evaluate(&e, &mut names).map_err(|e| e.message)?;
        expr::expect_dim(val, kind.dimension()).map_err(|e| e.message)
    }
}

struct Names<'s, 'o> {
    scope: &'s Scope<'s>,
    /// The parameters being worked out, to find a circle.
    open: &'o mut Vec<String>,
}

impl Resolve for Names<'_, '_> {
    fn resolve(&mut self, path: &str) -> Result<Val, ExprError> {
        let refuse = |kind, message: String| ExprError {
            kind,
            message,
            hint: None,
        };
        let known = (path.strip_prefix("params.")).and_then(|n| self.scope.params.get_key_value(n));
        let Some((name, (kind, value))) = known else {
            let what = format!("`{path}` is not known outside a rocket");
            return Err(refuse(ExprErrorKind::UnknownRef, what));
        };
        if self.open.iter().any(|o| o == name) {
            let what = format!("`{path}` depends on itself");
            return Err(refuse(ExprErrorKind::Cycle, what));
        }
        self.open.push((*name).to_owned());
        let si = self.scope.value(value, *kind, self.open);
        self.open.pop();
        si.map(|si| Val::new(si, kind.dimension().dimension()))
            .map_err(|e| refuse(ExprErrorKind::UnknownRef, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"format = 1
name = "Rod"
[params.length]
value = "150 mm"
kind = "length"
[params.half]
value = "= params.length / 2 - 2 mm"
kind = "length"
[params.loop]
value = "= params.loop"
kind = "length"
[[features]]
id = "f1"
name = "Up"
kind = "plane"
base = { plane = "xy" }
offset = "= params.half"
"#;

    fn doc(text: &str) -> PartDoc {
        rw_part::document::parse("parts/rod.part.toml", text).unwrap()
    }

    #[test]
    fn expressions_come_to_millimetres() {
        let d = doc(&DOC.replace("= params.loop", "1 in"));
        let v = resolve(&d, &[]).unwrap();
        assert_eq!(v["/params/length/value"], 150.0);
        assert_eq!(v["/features/0/offset"], 73.0);
        assert_eq!(v["/params/loop/value"], 25.4);
        let v = resolve(&d, &[("length".into(), "170 mm".into())]).unwrap();
        assert_eq!(v["/features/0/offset"], 83.0);
        assert!(resolve(&d, &[("width".into(), "1 mm".into())]).is_err());
    }

    #[test]
    fn a_circle_is_an_error() {
        assert!(
            resolve(&doc(DOC), &[])
                .unwrap_err()
                .contains("depends on itself")
        );
    }
}
