//! Names in words: what a stored name points at, for people.
//!
//! The words come from the shape as it is, not from the kernel's name: which
//! feature made a face, whether it is flat or round, and where it looks.

use std::collections::BTreeMap;

use rw_part::document::RefKind;
use solidcraft_doc::persistent_name::{Base, FaceName, Role, Suffix};
use solidcraft_doc::{ModelBody, ModelState, naming};
use solidcraft_kernel::{self as kernel, FaceSurface};

use crate::names::{History, Index, Spot};
use crate::vector::{V3, from_vec3};

/// What the words of a face are made of besides its shape.
#[derive(Clone, Copy)]
pub struct Says<'a> {
    /// The name of a feature by the kernel's number.
    pub titles: &'a BTreeMap<u64, String>,
    pub history: &'a History,
}

/// The words of every face of `body`, in face order.
pub fn faces(body: &ModelBody, says: Says<'_>) -> Vec<String> {
    (naming::face_names(body).iter().enumerate())
        .map(|(i, name)| face(body, i, name, says))
        .collect()
}

/// The words for a face from outside the part, `tube/bore`: its own, and whose it
/// is. What it is called in another part is a name of features there.
fn linked(name: &str) -> String {
    match name.split_once('/') {
        Some((of, own)) if own.contains(':') => format!(", from the part `{of}`"),
        Some((of, own)) => format!(", the {own} of `{of}`"),
        None => format!(", the {name}"),
    }
}

fn face(body: &ModelBody, i: usize, name: &str, says: Says<'_>) -> String {
    let parsed = FaceName::parse(name).ok();
    let made = parsed.as_ref().and_then(FaceName::made_by);
    let of = made
        .and_then(|id| says.titles.get(&id.0))
        .map(|t| format!(" of \"{t}\""));
    let of = of.unwrap_or_default();
    let round = parsed
        .as_ref()
        .is_some_and(|f| matches!(f.base, Base::Blend { .. }) && says.history.rim(f).is_none());
    let from = match parsed.as_ref().map(|f| &f.base) {
        Some(Base::Made {
            role: Role::Side { curve, .. },
            ..
        }) => format!(" from `{curve}`"),
        Some(Base::Made {
            feature,
            role: Role::Other(text),
        }) => (says.history.link(feature.0, text))
            .map(|n| linked(&n.text))
            .unwrap_or_default(),
        _ => String::new(),
    };
    // A shell's inner wall looks like the outer one it follows.
    let inner = matches!(&parsed, Some(f) if matches!(f.base, Base::Inner { .. }));
    let inner = if inner { "inner " } else { "" };
    let copy = parsed
        .iter()
        .flat_map(|f| &f.suffixes)
        .any(|s| matches!(s, Suffix::Copy { .. }));
    let copy = if copy { ", a copy" } else { "" };
    match kernel::face_surface(&body.body, i) {
        Some(FaceSurface::Plane { normal, .. }) => {
            let facing = facing(from_vec3(normal.vec()));
            if round {
                format!("cut face{of}, facing {facing}{copy}")
            } else {
                format!("{inner}flat face{of}{from}, facing {facing}{copy}")
            }
        }
        Some(FaceSurface::Cylinder { radius, .. }) if round => {
            format!("round{of}, radius {} mm{copy}", tidy(radius))
        }
        Some(FaceSurface::Cylinder { radius, .. }) => {
            format!(
                "{inner}round face{of}{from}, diameter {} mm{copy}",
                tidy(2.0 * radius)
            )
        }
        Some(FaceSurface::Cone { .. }) => format!("{inner}cone{of}{from}{copy}"),
        Some(FaceSurface::Sphere { .. }) => format!("{inner}ball face{of}{from}{copy}"),
        Some(FaceSurface::Torus { .. }) => format!("{inner}curved round{of}{from}{copy}"),
        None => format!("{inner}curved face{of}{from}{copy}"),
    }
}

/// `+X` along an axis, else the direction's numbers.
fn facing(n: V3) -> String {
    for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
        if n[i].abs() > 1.0 - 1e-9 {
            return format!("{}{axis}", if n[i] > 0.0 { '+' } else { '-' });
        }
    }
    format!("({}, {}, {})", tidy(n[0]), tidy(n[1]), tidy(n[2]))
}

/// A position, in mm.
pub fn place(p: V3) -> String {
    format!("({}, {}, {})", tidy(p[0]), tidy(p[1]), tidy(p[2]))
}

/// At most three decimals, and none that say nothing.
pub fn tidy(x: f64) -> String {
    let text = format!("{x:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// The kernel's words with no zeros at the end of a number that say nothing. What
/// is in backticks is somebody's name and stays.
pub fn plain(text: &str) -> String {
    let mut quoted = false;
    let words = text.split(' ').map(|word| {
        let was = quoted;
        quoted ^= word.matches('`').count() % 2 == 1;
        let bare = word.trim_start_matches(['[', '(']);
        let digits = bare.trim_end_matches([',', ';', ':', ']', ')', '.']);
        let own = digits.trim_start_matches('-');
        let number = own.contains('.') && own.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        if was || word.contains('`') || !number || digits.parse::<f64>().is_err() {
            return word.to_owned();
        }
        let short = digits.trim_end_matches('0').trim_end_matches('.');
        let open = &word[..word.len() - bare.len()];
        format!("{open}{short}{}", &bare[digits.len()..])
    });
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
#[test]
fn numbers_have_no_zeros_that_say_nothing() {
    assert_eq!(
        plain("at the edge at (10.000, -0.500, 0.000): 2.50 mm, not `v1.0` or 1.0.0"),
        "at the edge at (10, -0.5, 0): 2.5 mm, not `v1.0` or 1.0.0"
    );
}

/// The words for the face, edge or corner at `spot`.
pub fn spot(
    state: &ModelState,
    index: &Index,
    kind: RefKind,
    (b, i): Spot,
    says: Says<'_>,
) -> String {
    let (words, named) = (faces(&state.bodies[b], says), &index.bodies[b]);
    let of = |f: usize| words[f].as_str();
    match kind {
        RefKind::Face => words[i].clone(),
        RefKind::Edge => match named.edges.get(i) {
            Some(Some(e)) => edge(e.faces.map(of)),
            _ => String::new(),
        },
        RefKind::Vertex => vertex(&named.corner_faces(i).map(of).collect::<Vec<_>>()),
        _ => String::new(),
    }
}

/// The words for the body `name`, `f6` or `f6.2`, from the name of its feature.
pub fn body(name: &str, title: Option<&str>) -> String {
    let Some(title) = title else {
        return name.to_owned();
    };
    match name.split_once('.') {
        Some((_, n)) => format!("{title}, body {n}"),
        None => title.to_owned(),
    }
}

/// The words for an edge between two faces.
pub fn edge(faces: [&str; 2]) -> String {
    format!("edge between the {} and the {}", faces[0], faces[1])
}

/// The words for a corner.
pub fn vertex(faces: &[&str]) -> String {
    let all: Vec<String> = faces.iter().map(|f| format!("the {f}")).collect();
    format!("corner of {}", all.join(" and "))
}
