//! Numbers with units, and expressions.
//!
//! A part document uses the expression language of rocket documents
//! ([`rw_model::expr`]). Inside a part `params.x` is the part's own parameter;
//! `rocket.params.x` and `c.<id>.<field>` reach the rocket. The text is parsed
//! here so that a mistake is found where it was written, and kept as text:
//! finding what a name stands for needs the rocket and happens elsewhere.

use rw_model::diag;
use rw_model::expr::{self, Expr};
use rw_units::{DimKind, UnitError, format_number, normalize_quantity, number_for, parse_parts};
use serde::Serialize;

/// What a number measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantityKind {
    Length,
    Angle,
    /// A whole number of things.
    Count,
    /// A plain number.
    Ratio,
}

impl QuantityKind {
    pub const ALL: [QuantityKind; 4] = [
        QuantityKind::Length,
        QuantityKind::Angle,
        QuantityKind::Count,
        QuantityKind::Ratio,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            QuantityKind::Length => "length",
            QuantityKind::Angle => "angle",
            QuantityKind::Count => "count",
            QuantityKind::Ratio => "ratio",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<QuantityKind> {
        QuantityKind::ALL.into_iter().find(|k| k.name() == name)
    }

    #[must_use]
    pub const fn dimension(self) -> DimKind {
        match self {
            QuantityKind::Length => DimKind::Length,
            QuantityKind::Angle => DimKind::Angle,
            QuantityKind::Count | QuantityKind::Ratio => DimKind::Dimensionless,
        }
    }

    /// The unit a bare zero is written with, and limits are given in.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            QuantityKind::Length => "mm",
            QuantityKind::Angle => "deg",
            QuantityKind::Count | QuantityKind::Ratio => "",
        }
    }
}

/// A value as a document holds it, spelt one way only: `"54mm"` is kept as
/// `"54 mm"`, a length of `0` as `"0 mm"`, and a count of `"4"` as `4`.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A plain number: a count or a ratio.
    Number(f64),
    /// A number with its unit.
    Quantity(String),
    /// An expression, starting with `= `.
    Expr(String),
}

/// Why a value was refused: a diagnostic code, a message, and what to do.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueError {
    pub code: &'static str,
    pub message: String,
    pub hint: String,
}

impl Value {
    /// Reads the text of a value for a field that measures `kind`.
    pub fn parse(text: &str, kind: QuantityKind) -> Result<Value, ValueError> {
        if expr::is_expr(text) {
            return Value::expression(text);
        }
        let parsed = parse_parts(text).map_err(|e| unit_error(&e, kind))?;
        match parsed.unit {
            None => Value::number(parsed.value, kind),
            Some(u) if u.dim != kind.dimension().dimension() => Err(unit_error(
                &UnitError::DimensionMismatch {
                    expected: kind.dimension().dimension(),
                    found: u.dim,
                },
                kind,
            )),
            Some(_) if kind == QuantityKind::Count => {
                // Dimensionless units such as `%` make no count.
                Err(not_whole(text))
            }
            Some(_) => Ok(Value::Quantity(
                normalize_quantity(text).unwrap_or_else(|| text.to_owned()),
            )),
        }
    }

    /// Reads a bare number for a field that measures `kind`.
    pub fn number(value: f64, kind: QuantityKind) -> Result<Value, ValueError> {
        number_for(value, kind.dimension()).map_err(|e| unit_error(&e, kind))?;
        // One zero: `-0` is written `0`.
        let value = value + 0.0;
        match kind {
            QuantityKind::Length | QuantityKind::Angle => {
                Ok(Value::Quantity(format!("0 {}", kind.unit())))
            }
            QuantityKind::Count if value.fract() != 0.0 || value < 0.0 => {
                Err(not_whole(&format_number(value)))
            }
            QuantityKind::Count | QuantityKind::Ratio => Ok(Value::Number(value)),
        }
    }

    fn expression(text: &str) -> Result<Value, ValueError> {
        let body = text.trim().strip_prefix('=').unwrap_or(text).trim();
        expr::parse_in(body, expr::Roots::Part).map_err(|e| ValueError {
            code: e.kind.code(),
            message: e.message,
            hint: e.hint.unwrap_or_else(|| {
                "an expression uses + - * / ^, numbers with units, params.<name>, rocket.params.<name>, c.<id>.<field>, min, max, clamp, abs and sqrt".into()
            }),
        })?;
        Ok(Value::Expr(format!("= {body}")))
    }

    /// The parsed expression, when it is one.
    #[must_use]
    pub fn expr(&self) -> Option<Expr> {
        match self {
            Value::Expr(t) => expr::parse_in(t, expr::Roots::Part).ok(),
            _ => None,
        }
    }

    /// The names an expression reads (`params.x`, `rocket.params.x`,
    /// `c.<id>.<field>`), without repeats.
    #[must_use]
    pub fn refs(&self) -> Vec<String> {
        self.expr().map(|e| e.refs()).unwrap_or_default()
    }

    /// The value of a literal in SI units (metres, radians); `None` for an
    /// expression.
    #[must_use]
    pub fn literal(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            Value::Quantity(t) => parse_parts(t).ok().map(|p| p.to_quantity().value),
            Value::Expr(_) => None,
        }
    }

    /// The value of a literal in mm, degrees, or as a plain number.
    pub(crate) fn literal_in(&self, kind: QuantityKind) -> Option<f64> {
        let si = self.literal()?;
        Some(match rw_units::parse_unit(kind.unit()) {
            Ok(u) if !kind.unit().is_empty() => u.from_si(si),
            _ => si,
        })
    }
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Number(n) => f.write_str(&format_number(*n)),
            Value::Quantity(t) | Value::Expr(t) => f.write_str(t),
        }
    }
}

fn not_whole(text: &str) -> ValueError {
    ValueError {
        code: diag::E_SCHEMA,
        message: format!("`{text}` is not a whole number"),
        hint: "a count is a whole number, such as 4, or an expression".into(),
    }
}

fn unit_error(e: &UnitError, kind: QuantityKind) -> ValueError {
    ValueError {
        code: e.code(),
        message: e.to_string(),
        hint: match kind {
            QuantityKind::Length => {
                "a length is written with its unit, such as \"54 mm\", or as an expression, such as \"= params.width / 2\"".into()
            }
            QuantityKind::Angle => {
                "an angle is written with its unit, such as \"45 deg\", or as an expression".into()
            }
            QuantityKind::Count => "a count is a whole number, such as 4, or an expression".into(),
            QuantityKind::Ratio => "a ratio is a plain number, such as 0.5, or an expression".into(),
        },
    }
}
