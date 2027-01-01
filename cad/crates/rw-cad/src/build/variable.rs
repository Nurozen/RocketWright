//! Why a round whose radius changes along its edges was not made: which of its
//! two sizes is too large, where, and one that builds. The kernel says none of
//! it.

use rw_part::document::{FieldValue, RefKind, Reference};

use super::Builder;
use super::size::{may_be_too_large, typed};
use crate::fault::Fault;
use crate::label::{self, Says, place, tidy};
use crate::solids::Fields;
use crate::vector::{V3, dist, from_vec3};

/// How often the gap between a size that builds and one that does not is halved:
/// enough for two figures.
const HALVINGS: usize = 4;
/// More edges than this are not tried one by one.
const MOST_EDGES: usize = 6;

/// At its start and at the other end.
type Radii = [f64; 2];
const RADII: [&str; 2] = ["radius", "end_radius"];
const WORDS: [&str; 2] = ["radius", "end radius"];

impl Builder<'_> {
    /// `e`, for which the variable fillet `f` was not built, in words that say
    /// what to change.
    pub(super) fn variable_fillet(&mut self, f: &Fields<'_>, mut e: Fault) -> Fault {
        let radii: Radii = RADII.map(|n| f.number(n));
        let large = usize::from(radii[1] >= radii[0]);
        let small = radii[1 - large];
        let edges = f.feature.references("edges");
        let works = |b: &mut Self, r: Radii| b.takes(f, r, None).unwrap_or(false);
        let one = radii[0] != radii[1] && works(self, [small; 2]);

        let fits = if one {
            let with = |x: f64| if large == 0 { [x, small] } else { [small, x] };
            let (mut good, mut bad) = (small, radii[large]);
            for _ in 0..HALVINGS {
                let x = typed((good + bad) / 2.0, radii[large]);
                if x <= good || x >= bad {
                    break;
                }
                match works(self, with(x)) {
                    true => good = x,
                    false => bad = x,
                }
            }
            Some(with(good))
        } else {
            let less = [2.0, 4.0, 16.0].map(|by| radii.map(|r| typed(r / by, r / by)));
            less.into_iter().find(|r| works(self, *r))
        };

        // Those that do not take the sizes by themselves, if that can be told.
        let alone: Option<Vec<&Reference>> = (2..=MOST_EDGES).contains(&edges.len()).then(|| {
            let not = edges
                .iter()
                .filter(|e| self.takes(f, radii, Some(e)) == Some(false));
            not.collect()
        });
        let at_fault = match &alone {
            Some(a) if !a.is_empty() => a.clone(),
            _ => edges.iter().collect(),
        };
        let places: Vec<String> = (at_fault.iter())
            .filter_map(|e| Some(place(self.ends(f, e)?[large])))
            .collect();
        let whole = at_fault.len() == places.len() && places.len() <= 3;
        let whose = match &alone {
            // All of them is no news.
            Some(a) if !a.is_empty() && a.len() < edges.len() => {
                let names: Vec<String> = a.iter().map(|e| self.called(e)).collect();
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
                let (word, size) = (WORDS[large], tidy(radii[large]));
                format!("the {word} of {size} mm, {end}{whose}, is too large")
            }
            false if fits.is_some() => format!(
                "the radius of {} mm at the start and {} mm at the other end{whose} are both too large",
                tidy(radii[0]),
                tidy(radii[1])
            ),
            false => format!(
                "these edges{whose} take no radius that was tried, down to {} mm",
                tidy(radii[0].min(radii[1]) / 16.0)
            ),
        };
        if alone.is_some_and(|a| a.is_empty()) {
            message.push_str(": each edge alone takes it, but the rounds run into each other");
        }
        if !e
            .message
            .contains("larger than the faces beside its edges allow")
            || fits.is_none()
        {
            message.push_str(&format!(" ({})", e.message));
        }
        // The page reads the field and the size out of this, and offers it
        // (`featureText.ts`).
        let hint = match (fits, one) {
            (Some(fits), true) => format!(
                "it builds with {} {} of {} mm",
                ["a", "an"][large],
                RADII[large],
                tidy(fits[large])
            ),
            (Some([a, b]), false) => {
                format!("it builds when they are {} mm and {} mm", tidy(a), tidy(b))
            }
            (None, _) => "round fewer edges, or each in a feature of its own".to_owned(),
        };
        e.message = message;
        e.hint = Some(hint);
        e
    }

    /// Whether `f` builds with these sizes, on `edge` alone if one is given.
    /// `None` when it fails of something else.
    fn takes(&mut self, f: &Fields<'_>, radii: Radii, edge: Option<&Reference>) -> Option<bool> {
        let with = [(RADII[0], radii[0]), (RADII[1], radii[1])];
        let tried = match edge {
            None => self.tried(f, &with),
            Some(edge) => {
                let alone = FieldValue::References(vec![edge.clone()]);
                self.tried_with(f, "edges", alone, &with)
            }
        };
        match tried {
            Ok(()) => Some(true),
            Err(e) => may_be_too_large(f, &e).then_some(false),
        }
    }

    /// The two ends of an edge, the one nearer to the start first.
    fn ends(&self, f: &Fields<'_>, edge: &Reference) -> Option<[V3; 2]> {
        let scene = self.scene();
        let start = scene.point(f.reference("start").ok()?).ok()?;
        let (b, e) = scene.edge(edge).ok()?;
        let body = &scene.at(b).body;
        let [a, b] = body.topology().edge_vertices(e)?;
        let at = |v: u32| body.vertex_point(v as usize).map(from_vec3);
        let (a, b) = (at(a)?, at(b)?);
        Some(if dist(a, start) <= dist(b, start) {
            [a, b]
        } else {
            [b, a]
        })
    }

    /// `the edge between ...`, as it is now.
    pub(super) fn called(&self, edge: &Reference) -> String {
        let titles = self.titles();
        let says = Says {
            titles: &titles,
            history: &self.history,
        };
        let spot = self.scene().edge(edge);
        let now = spot.map(|s| label::spot(&self.state, &self.index, RefKind::Edge, s, says));
        match now.unwrap_or_default().as_str() {
            "" => format!("the edge `{}`", edge.name),
            label => format!("the {label}"),
        }
    }

    /// The fault of a start that says of no end of an edge that it is the near
    /// one.
    pub(super) fn halfway(&self, f: &Fields<'_>) -> Option<Fault> {
        let start = self.scene().point(f.reference("start").ok()?).ok()?;
        let between = |e: &&Reference| {
            let ends = self.ends(f, e);
            ends.is_some_and(|[a, b]| (dist(a, start) - dist(b, start)).abs() < 1e-6)
        };
        let edge = f.feature.references("edges").iter().find(between)?;
        let (at, edge) = (place(start), self.called(edge));
        Some(Fault {
            hint: Some("start at a corner that is an end of that edge, or round that edge in a feature of its own".to_owned()),
            ..Fault::input(format!(
                "the start, the corner at {at}, is as near to one end of {edge} as to the other, so neither is the end with the first radius"
            ))
        })
    }
}
