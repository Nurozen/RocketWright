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

/// What is spent on a better message: on one feature, and on all of a build. A
/// part with a hundred small failures has to come back with every one of them.
#[derive(Clone, Copy)]
struct Spent {
    /// What the tries cost by the faces of the part ([`cost`]), so that the same
    /// part has the same hint on every machine.
    tries: f64,
    /// In milliseconds of work, for a part whose few faces are slow to build.
    time: f64,
}

const ON_ONE: Spent = Spent {
    tries: 3000.0,
    time: 10_000.0,
};
const ON_ALL: Spent = Spent {
    tries: 6000.0,
    time: 20_000.0,
};

/// What one try costs. To round an edge of a plate with 200 holes takes forty
/// times as long as of one with eight.
fn cost(faces: usize) -> f64 {
    let n = faces as f64;
    n * (1.0 + n / 150.0)
}

/// The search for a size that builds.
pub(super) struct Search {
    /// Left for the whole build, and for this feature.
    all: Spent,
    one: Spent,
    /// When the last try started and how long the longest took.
    at: f64,
    longest: f64,
    /// There was something left to try.
    cut_short: bool,
}

impl Search {
    pub(super) fn new() -> Search {
        Search {
            all: ON_ALL,
            one: ON_ONE,
            at: 0.0,
            longest: 0.0,
            cut_short: false,
        }
    }

    fn begin(&mut self, now: f64) {
        *self = Search {
            all: self.all,
            one: Spent {
                tries: ON_ONE.tries.min(self.all.tries),
                time: ON_ONE.time.min(self.all.time),
            },
            at: now,
            longest: 0.0,
            cut_short: false,
        };
    }

    /// Whether there is enough left for one more try, which starts then.
    fn may_try(&mut self, now: f64, cost: f64) -> bool {
        self.took(now);
        let fits = self.one.tries >= cost && self.one.time > self.longest;
        if fits {
            self.one.tries -= cost;
            self.all.tries -= cost;
        } else {
            self.cut_short = true;
        }
        fits
    }

    fn took(&mut self, now: f64) {
        let took = now - self.at;
        self.at = now;
        self.longest = self.longest.max(took);
        self.one.time -= took;
        self.all.time -= took;
    }
}

/// What came of a try.
pub(super) enum Tried {
    Builds,
    Fails(Fault),
    /// There was nothing left to try it with, which says nothing of it.
    Not,
}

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
        self.search.begin(self.watch.ms());
        // First, as it is one try and a whole answer.
        let rolls = self.would_roll_past(f);
        let mut e = self.sized(f, e);
        if rolls {
            let past = "with `overflow` set to `roll_past`";
            e.hint = Some(match e.hint.filter(|h| h.starts_with("it builds ")) {
                Some(size) => format!("{size}, or {past}"),
                None => format!("it builds {past}"),
            });
        }
        self.search.took(self.watch.ms());
        if self.search.cut_short {
            let cut =
                "the search for a size that builds was cut short, as it takes long on this part";
            e.hint = Some(match e.hint {
                Some(h) => format!("{h} ({cut})"),
                None => format!("{cut}: try a smaller one"),
            });
        }
        e
    }

    /// Whether the far edge is all that is in the way of `f`.
    fn would_roll_past(&mut self, f: &Fields<'_>) -> bool {
        f.choice("overflow") == "keep_edges" && {
            let past = FieldValue::Choice("roll_past");
            matches!(self.tried_with(f, "overflow", past, &[]), Tried::Builds)
        }
    }

    fn sized(&mut self, f: &Fields<'_>, mut e: Fault) -> Fault {
        let field = match f.feature.kind {
            Kind::Fillet => "radius",
            Kind::Chamfer => "distance",
            _ => return self.variable_fillet(f, e),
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
    pub(super) fn tried(&mut self, f: &Fields<'_>, with: &[(&'static str, f64)]) -> Tried {
        let faces: usize = self.state.bodies.iter().map(|b| b.body.face_count()).sum();
        if !self.search.may_try(self.watch.ms(), cost(faces)) {
            return Tried::Not;
        }
        // The limit on a feature is for work that does not come back.
        self.watch.starts(Some(&f.feature.id));
        let mut numbers = f.numbers.clone();
        numbers.extend(with.iter().copied());
        let fields = Fields {
            feature: f.feature,
            number: f.number,
            numbers,
        };
        let plan = solids::plan(&fields, &self.scene());
        let plan = plan.and_then(|p| p.ok_or_else(|| Fault::input("there is nothing to build")));
        match plan.and_then(|p| self.tentative(&fields, p)) {
            Ok(()) => Tried::Builds,
            Err(e) => Tried::Fails(e),
        }
    }

    /// The same with another value of a field that is no number.
    pub(super) fn tried_with(
        &mut self,
        f: &Fields<'_>,
        field: &'static str,
        value: FieldValue,
        with: &[(&'static str, f64)],
    ) -> Tried {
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
                (Some(r), Some(n), _) if r != n => match self.tried(f, &with(r)) {
                    Tried::Builds => return Some(r),
                    Tried::Fails(_) => n,
                    Tried::Not => break,
                },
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
                Tried::Builds if told.is_some() => return Some(x),
                Tried::Builds => good = Some(x),
                Tried::Fails(e) if may_be_too_large(f, &e) => {
                    named = self::named(&e.message, x);
                    bad = x;
                }
                Tried::Fails(_) | Tried::Not => break,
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
