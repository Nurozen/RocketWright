//! What size of a round or chamfer builds, when the one asked for does not.
//!
//! The kernel names one for some refusals and not for others, and what it names
//! was not held against the part ([`crate::blend`]). So sizes are tried here, on
//! the model as it is before the feature.

use rw_part::document::{FeatureKind as Kind, FieldValue};
use solidcraft_kernel::{BlendFit, named_blend_fit, without_fit_note};

use super::Builder;
use crate::fault::{Code, Fault};
use crate::label::tidy;
use crate::solids::{self, Fields};

/// Each size that is tried costs the feature once more.
const TRIES: usize = 12;
/// How often the gap between a size that builds and one that does not is halved:
/// enough for two figures.
const HALVINGS: usize = 4;
/// Nobody waits longer than this for a better message, in milliseconds. What is
/// known by then is said.
const PATIENCE: f64 = 6000.0;

/// Whether the feature `f` failed because of its size, as far as the kind of
/// fault tells.
pub(super) fn may_be_too_large(f: &Fields<'_>, e: &Fault) -> bool {
    let sized = matches!(
        f.feature.kind,
        Kind::Fillet | Kind::VariableFillet | Kind::Chamfer
    );
    sized && matches!(e.code, Code::Kernel | Code::NotTrusted | Code::Warning)
}

impl Builder<'_> {
    /// `e`, for which `f` was not built, with a size that builds if one is found.
    pub(super) fn with_size(&mut self, f: &Fields<'_>, e: Fault) -> Fault {
        if !may_be_too_large(f, &e) {
            return e;
        }
        self.patient_until = (self.clock)() + PATIENCE;
        let mut e = self.sized(f, e);
        if self.would_roll_past(f) {
            let past = "with `overflow` set to `roll_past`";
            e.hint = Some(match e.hint.filter(|h| h.starts_with("it builds ")) {
                Some(size) => format!("{size}, or {past}"),
                None => format!("it builds {past}"),
            });
        }
        e
    }

    /// Whether the far edge is all that is in the way of `f`.
    fn would_roll_past(&mut self, f: &Fields<'_>) -> bool {
        let keeps = f.choice("overflow") == "keep_edges";
        keeps
            && self
                .tried_with(f, "overflow", FieldValue::Choice("roll_past"), &[])
                .is_ok()
    }

    fn sized(&mut self, f: &Fields<'_>, mut e: Fault) -> Fault {
        let field = match f.feature.kind {
            Kind::Fillet => "radius",
            Kind::Chamfer => "distance",
            // The kernel says nothing of which of its two sizes it is.
            _ => return e,
        };
        let two = f.choice("size") == "two_distances";
        let asked = f.number(field);
        let second = f.number("second_distance") / asked;
        let with = |x: f64| match two {
            true => vec![(field, x), ("second_distance", typed(x * second, x))],
            false => vec![(field, x)],
        };
        let named = named(&e.message, asked);
        let found = self.largest(f, asked, named, with);
        e.hint = found.map(|x| match two {
            true => format!(
                "it builds when they are {} mm and {} mm",
                tidy(x),
                tidy(typed(x * second, x))
            ),
            false => format!("it builds with a {field} of {} mm", tidy(x)),
        });
        // The kernel's own size is not said when it is not one that holds.
        e.message = without_fit_note(&e.message);
        e
    }

    /// Whether `f` builds with these numbers. Nothing of it stays.
    pub(super) fn tried(
        &mut self,
        f: &Fields<'_>,
        with: &[(&'static str, f64)],
    ) -> Result<(), Fault> {
        if (self.clock)() > self.patient_until {
            return Err(Fault::input("there is no time to try it"));
        }
        let mut numbers = f.numbers.clone();
        numbers.extend(with.iter().copied());
        let fields = Fields {
            feature: f.feature,
            number: f.number,
            numbers,
        };
        let plan = solids::plan(&fields, &self.scene())?;
        let plan = plan.ok_or_else(|| Fault::input("there is nothing to build"))?;
        self.tentative(&fields, plan)
    }

    /// The same with another value of a field that is no number.
    pub(super) fn tried_with(
        &mut self,
        f: &Fields<'_>,
        field: &'static str,
        value: FieldValue,
        with: &[(&'static str, f64)],
    ) -> Result<(), Fault> {
        let mut feature = f.feature.clone();
        feature.fields.insert(field, value);
        let other = Fields {
            feature: &feature,
            number: f.number,
            numbers: f.numbers.clone(),
        };
        self.tried(&other, with)
    }

    /// The largest size under `bad` that builds, as near as the tries come.
    fn largest(
        &mut self,
        f: &Fields<'_>,
        mut bad: f64,
        mut named: Option<f64>,
        with: impl Fn(f64) -> Vec<(&'static str, f64)>,
    ) -> Option<f64> {
        let mut good: Option<f64> = None;
        let mut halved = 0;
        for _ in 0..TRIES {
            let between = |x: &f64| *x < bad && good.is_none_or(|g| *x > g);
            // The kernel looks for the largest one and stops a little under it.
            let told = named.take();
            let round = told.map(|n| nearest(n, n)).filter(between);
            let x = match (round, told.filter(between), good) {
                (Some(r), Some(n), _) if r != n => {
                    if self.tried(f, &with(r)).is_ok() {
                        return Some(r);
                    }
                    n
                }
                (_, Some(n), _) => n,
                (_, None, None) => typed(bad / 2.0, bad / 2.0),
                (_, None, Some(g)) => {
                    halved += 1;
                    let x = typed((g + bad) / 2.0, bad);
                    if halved > HALVINGS || x <= g || x >= bad {
                        break;
                    }
                    x
                }
            };
            if x <= 0.0 {
                break;
            }
            match self.tried(f, &with(x)) {
                Ok(()) if told.is_some() => return Some(x),
                Ok(()) => good = Some(x),
                Err(e) if may_be_too_large(f, &e) => {
                    named = self::named(&e.message, x);
                    bad = x;
                }
                Err(_) => break,
            }
        }
        good
    }
}

/// The size the kernel names in a refusal of `asked`.
fn named(why: &str, asked: f64) -> Option<f64> {
    Some(match named_blend_fit(why)? {
        BlendFit::Scale(by) => by * asked,
        fit => fit.length_mm()?,
    })
}

/// The unit in the second figure of `size`.
fn step(size: f64) -> f64 {
    10f64.powf(size.log10().floor() - 1.0)
}

/// Just under `x`, with as many decimals as gives something of the size of
/// `size` two figures: what somebody would type. What is said is what was tried.
pub(super) fn typed(x: f64, size: f64) -> f64 {
    let step = step(size);
    ((x / step + 1e-9).floor() * step * 1e6).round() / 1e6
}

/// `x` to two figures of `size`, up or down.
fn nearest(x: f64, size: f64) -> f64 {
    let step = step(size);
    ((x / step).round() * step * 1e6).round() / 1e6
}
