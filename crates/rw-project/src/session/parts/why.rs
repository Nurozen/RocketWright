//! Why a feature fails, in words that say what to change.
//!
//! The worker's own words come first and are kept where they say it. They name
//! no size of a variable fillet that does not fit, and not which end or edge is
//! at fault; that is found here by asking for the same part with other sizes.

use std::time::{Duration, Instant};

use rw_part::document::{
    Feature, FeatureKind, FieldValue, PartDoc, RefKind, Reference, format, parse, path_of,
};
use rw_part::worker::{BuildPart, FeatureReport, FeatureStatus, Named, PartBuilt};

use super::settle::asked;

/// Nobody waits longer than this for a better message. What is known by then
/// is said.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 120 } else { 6 });
/// How often the gap between a size that builds and one that does not is
/// halved: enough for two figures.
const HALVINGS: usize = 4;
/// More edges than this are not tried one by one.
const MOST_EDGES: usize = 6;

/// Puts what the worker says of the features that fail in `built` into words
/// somebody can act on. `build` makes the part of a request; `None` when it
/// could not.
pub(super) fn explain(
    request: &BuildPart,
    pin: &str,
    built: &mut PartBuilt,
    build: impl FnMut(BuildPart) -> Option<PartBuilt>,
) {
    if built.features.iter().all(|r| r.message.is_none()) {
        return;
    }
    let Ok(doc) = parse(&path_of(&request.part.id), &request.part.document) else {
        return;
    };
    let mut tries = Tries {
        request,
        pin,
        doc: &doc,
        build,
        until: Instant::now() + PATIENCE,
    };
    for i in 0..built.features.len() {
        let r = &built.features[i];
        let at = doc.features.iter().position(|f| f.id == r.id);
        let (Some(at), Some(FeatureStatus::Failed)) = (at, Some(r.status)) else {
            continue;
        };
        let f = &doc.features[at];
        let said = match (f.kind, r.code.as_deref()) {
            (FeatureKind::VariableFillet, Some("kernel" | "not_trusted")) => {
                tries.variable_fillet(at, r, &built.named)
            }
            (FeatureKind::VariableFillet, Some("input")) => halfway(f, r, &built.named),
            _ => None,
        };
        let r = &mut built.features[i];
        if let Some(Said { message, hint }) = said {
            r.message = Some(message);
            r.hint = hint.or(r.hint.take());
        }
        let thread = f.kind == FeatureKind::Thread;
        for text in r.message.iter_mut().chain(&mut r.hint) {
            *text = tidied(text, thread);
        }
    }
}

struct Said {
    message: String,
    hint: Option<String>,
}

/// The two sizes of a variable fillet: at its start and at the other end.
type Radii = [f64; 2];
const RADII: [&str; 2] = ["radius", "end_radius"];
const WORDS: [&str; 2] = ["radius", "end radius"];

struct Tries<'a, B> {
    request: &'a BuildPart,
    pin: &'a str,
    doc: &'a PartDoc,
    build: B,
    until: Instant,
}

impl<B: FnMut(BuildPart) -> Option<PartBuilt>> Tries<'_, B> {
    /// Whether feature `at` builds with these sizes, on `edge` alone if one is
    /// given. `None` when that cannot be told in time.
    fn builds(&mut self, at: usize, radii: Radii, edge: Option<&Reference>) -> Option<bool> {
        if Instant::now() > self.until {
            return None;
        }
        let mut request = self.request.clone();
        for (name, r) in RADII.iter().zip(radii) {
            let values = &mut request.part.values;
            values.insert(format!("/features/{at}/{name}"), r);
        }
        // What comes after it says nothing of it.
        let mut doc = self.doc.clone();
        doc.features.truncate(at + 1);
        if let Some(edge) = edge {
            let edges = FieldValue::References(vec![edge.clone()]);
            doc.features[at].fields.insert("edges", edges);
        }
        request.part.document = format(&doc);
        request.key = String::new();
        request.key = asked(&request, self.pin);
        let built = (self.build)(request)?;
        let id = &self.doc.features[at].id;
        let r = built.features.iter().find(|r| r.id == *id)?;
        Some(r.status == FeatureStatus::Ok)
    }

    /// Which of the sizes is too large, where, and one that builds.
    fn variable_fillet(&mut self, at: usize, r: &FeatureReport, named: &[Named]) -> Option<Said> {
        let doc = self.doc;
        let f = &doc.features[at];
        let value = |name: &str| {
            let values = &self.request.part.values;
            values.get(&format!("/features/{at}/{name}")).copied()
        };
        let radii: Radii = [value(RADII[0])?, value(RADII[1])?];
        let large = usize::from(radii[1] >= radii[0]);
        let small = radii[1 - large];
        let one = radii[0] != radii[1] && self.builds(at, [small; 2], None)?;

        let fits = match one {
            true => {
                let with = |x: f64| match large {
                    0 => [x, small],
                    _ => [small, x],
                };
                Some(with(self.most(at, small, radii[large], with)?))
            }
            false => self.smaller(at, radii),
        };
        let edges = f.references("edges");
        let alone = self.alone(at, edges, radii);

        // Where it is: the corner at that end of the edges that do not take it.
        let at_fault: &[Reference] = match &alone {
            Some(a) if !a.is_empty() => a,
            _ => edges,
        };
        let start = f.reference("start").and_then(|s| place(named, s));
        let places: Vec<String> = (at_fault.iter())
            .filter_map(|e| {
                let [near, far] = ends(named, e, start?)?;
                Some(point([near, far][large]))
            })
            .collect();
        let whole = at_fault.len() == places.len() && places.len() <= 3;
        let whose = match &alone {
            Some(a) if !a.is_empty() && edges.len() > 1 => {
                let names: Vec<String> = a.iter().map(|e| called(named, e)).collect();
                format!(" on {}", names.join(" and "))
            }
            _ => String::new(),
        };
        let mut message = match one {
            true => {
                let end = match (whole, large) {
                    (true, _) => format!("at {}", places.join(" and ")),
                    (false, 0) => "at the start".to_owned(),
                    (false, _) => "at the end away from the start".to_owned(),
                };
                format!(
                    "the {} of {} mm, {end}{whose}, is too large",
                    WORDS[large],
                    number(radii[large])
                )
            }
            false if fits.is_some() => format!(
                "the radius of {} mm at the start and {} mm at the other end{whose} are both too large",
                number(radii[0]),
                number(radii[1])
            ),
            false => format!(
                "these edges{whose} take no radius that was tried, down to {} mm",
                number(radii[0].min(radii[1]) / 16.0)
            ),
        };
        if alone.is_some_and(|a| a.is_empty()) && edges.len() > 1 {
            message.push_str(": each edge alone takes it, but the rounds run into each other");
        }
        let kernel = r.message.as_deref().unwrap_or_default();
        if !kernel.contains("larger than the faces beside its edges allow") || fits.is_none() {
            message.push_str(&format!(" ({kernel})"));
        }
        // The page reads the field and the size out of the first of these, and
        // offers it (`featureText.ts`).
        let hint = match (fits, one) {
            (Some(fits), true) => format!(
                "it builds with {} {} of {} mm",
                ["a", "an"][large],
                RADII[large],
                number(fits[large])
            ),
            (Some([a, b]), false) => format!(
                "it builds when they are {} mm and {} mm",
                number(a),
                number(b)
            ),
            (None, _) => "round fewer edges, or each in a feature of its own".to_owned(),
        };
        let hint = Some(hint);
        Some(Said { message, hint })
    }

    /// The largest size between `good` and `bad` that builds, as near as
    /// [`HALVINGS`] come.
    fn most(
        &mut self,
        at: usize,
        mut good: f64,
        mut bad: f64,
        with: impl Fn(f64) -> Radii,
    ) -> Option<f64> {
        let size = bad;
        for _ in 0..HALVINGS {
            let x = typed((good + bad) / 2.0, size);
            if x <= good || x >= bad {
                break;
            }
            match self.builds(at, with(x), None) {
                Some(true) => good = x,
                Some(false) => bad = x,
                None => break,
            }
        }
        Some(good)
    }

    /// Both sizes, smaller by the same factor, as they build.
    fn smaller(&mut self, at: usize, radii: Radii) -> Option<Radii> {
        for by in [2.0, 4.0, 16.0] {
            let less = radii.map(|r| typed(r / by, r / by));
            if self.builds(at, less, None)? {
                return Some(less);
            }
        }
        None
    }

    /// Those of `edges` that do not take the sizes by themselves. `None` when
    /// it was not tried.
    fn alone(&mut self, at: usize, edges: &[Reference], radii: Radii) -> Option<Vec<Reference>> {
        if edges.len() < 2 || edges.len() > MOST_EDGES {
            return None;
        }
        let mut not = Vec::new();
        for e in edges {
            if !self.builds(at, radii, Some(e))? {
                not.push(e.clone());
            }
        }
        Some(not)
    }
}

/// A start that says of no end of an edge that it is the near one: which edge.
fn halfway(f: &Feature, r: &FeatureReport, named: &[Named]) -> Option<Said> {
    if !r
        .message
        .as_deref()?
        .contains("as near to one end of an edge")
    {
        return None;
    }
    let start = place(named, f.reference("start")?)?;
    let edge = f.references("edges").iter().find(|e| {
        ends(named, e, start).is_some_and(|[a, b]| (far(a, start) - far(b, start)).abs() < 1e-6)
    })?;
    Some(Said {
        message: format!(
            "the start, the corner at {}, is as near to one end of {} as to the other, so neither is the end with the first radius",
            point(start),
            called(named, edge)
        ),
        hint: Some("start at a corner that is an end of that edge, or round that edge in a feature of its own".to_owned()),
    })
}

/// `the edge "..."`, in the words it is shown with.
fn called(named: &[Named], e: &Reference) -> String {
    let now = named.iter().find(|n| n.kind == e.kind && n.name == e.name);
    match now.map_or(e.label.as_str(), |n| n.label.as_str()) {
        "" => format!("the edge `{}`", e.name),
        label => format!("the {label}"),
    }
}

fn place(named: &[Named], r: &Reference) -> Option<[f64; 3]> {
    let n = named.iter().find(|n| n.kind == r.kind && n.name == r.name);
    n?.at
}

/// The two ends of the edge, the one nearer to `start` first. An end is a corner
/// of both faces the edge is between, by their names.
fn ends(named: &[Named], e: &Reference, start: [f64; 3]) -> Option<[[f64; 3]; 2]> {
    let of: Vec<&str> = e.name.split('|').collect();
    let mut at = (named.iter())
        .filter(|n| n.kind == RefKind::Vertex)
        .filter(|n| of.iter().all(|f| n.name.split('|').any(|x| x == *f)))
        .filter_map(|n| n.at);
    let (a, b) = (at.next()?, at.next()?);
    if at.next().is_some() {
        return None;
    }
    Some(match far(a, start) <= far(b, start) {
        true => [a, b],
        false => [b, a],
    })
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

fn point(p: [f64; 3]) -> String {
    format!("({})", p.map(number).join(", "))
}

/// Just under `x`, with as many decimals as gives something of the size of
/// `size` two figures: what somebody would type. What is said is what was tried.
fn typed(x: f64, size: f64) -> f64 {
    let step = 10f64.powf(size.log10().floor() - 1.0);
    let x = (x / step + 1e-9).floor() * step;
    (x * 1e6).round() / 1e6
}

/// To a hundredth, as the page shows a length, and no zeros that say nothing.
fn number(x: f64) -> String {
    // A small one is not 0.
    let text = match x.abs() {
        a if a >= 1.0 || a == 0.0 => format!("{x:.2}"),
        _ => format!("{x:.4}"),
    };
    let text = text.trim_end_matches('0').trim_end_matches('.');
    match text {
        "-0" => "0".to_owned(),
        t => t.to_owned(),
    }
}

/// `text` with its numbers as the page has them: no zeros at the end that say
/// nothing. Of a thread also no more than two decimals, and "an M6". What is in
/// backticks is somebody's name and stays.
fn tidied(text: &str, thread: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut quoted = false;
    for word in text.split(' ') {
        let was = quoted;
        quoted ^= word.matches('`').count() % 2 == 1;
        if was || word.contains('`') {
            out.push(word.to_owned());
            continue;
        }
        if thread && matches!(out.last().map(String::as_str), Some("a")) && vowel(word) {
            out.pop();
            out.push("an".to_owned());
        }
        let bare = word.trim_start_matches(['[', '(']);
        let digits = bare.trim_end_matches([',', ';', ':', ']', ')', '.']);
        let decimal = digits.contains('.')
            && digits
                .trim_start_matches('-')
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'.');
        let value = (digits.parse::<f64>().ok()).filter(|_| decimal);
        out.push(match value {
            Some(x) => {
                let short = match thread {
                    true => number(x),
                    false => digits
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_owned(),
                };
                let open = &word[..word.len() - bare.len()];
                format!("{open}{short}{}", &bare[digits.len()..])
            }
            None => word.to_owned(),
        });
    }
    out.join(" ")
}

/// Whether the name of a thread is said with a vowel first: M6, 8-32, 11/16.
fn vowel(size: &str) -> bool {
    let digits = size.bytes().take_while(u8::is_ascii_digit).count();
    match &size[..digits] {
        "" => {
            let coded = (size.as_bytes().get(1)).is_none_or(|b| !b.is_ascii_lowercase());
            coded && size.starts_with(['A', 'E', 'F', 'H', 'I', 'L', 'M', 'N', 'O', 'R', 'S', 'X'])
        }
        n => n.starts_with('8') || matches!(n, "11" | "18"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_a_thread_read_as_the_page_writes() {
        let of = |t: &str| tidied(t, true);
        assert_eq!(
            of("a M6 thread goes in a rod 6.000 mm across, and this one is 7.000 mm"),
            "an M6 thread goes in a rod 6 mm across, and this one is 7 mm"
        );
        assert_eq!(
            of("a 1/4-20 UNC thread goes in a hole 4.976 mm across, and this one is 7.500 mm"),
            "a 1/4-20 UNC thread goes in a hole 4.98 mm across, and this one is 7.5 mm"
        );
        assert_eq!(of("a 8-32 UNC thread"), "an 8-32 UNC thread");
        assert_eq!(of("a 11/16-12 UN thread"), "an 11/16-12 UN thread");
        assert_eq!(of("a Tr20x4 thread in a rod"), "a Tr20x4 thread in a rod");
        assert_eq!(
            of("the face is only 100.000 mm long"),
            "the face is only 100 mm long"
        );
        assert_eq!(
            of("it would have 600.0 turns, and more than 30 take too long to make"),
            "it would have 600 turns, and more than 30 take too long to make"
        );
    }

    #[test]
    fn names_and_whole_numbers_are_left_as_they_are() {
        let of = |t: &str| tidied(t, false);
        for same in [
            "`a M6 of 6.000 mm` is no thread",
            "there are 100 of 2.5, 3",
            "see fig. 2.",
            "version 1.2.0 of it",
        ] {
            assert_eq!(of(same), same);
        }
        assert_eq!(
            of("places [1.500, -2.000], (0.250)"),
            "places [1.5, -2], (0.25)"
        );
    }
}
