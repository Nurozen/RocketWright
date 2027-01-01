//! Which bodies and faces of a finished part look unlike the rest (R2.6).
//!
//! A document gives looks to the faces and bodies that were there when they
//! were picked. A pattern makes more of them, and as many as its count says, so
//! a look is carried to the copies here, each time the part is built: the
//! document names one recess of a light strip and never sixteen.
//!
//! This is the one place that takes the name of a face apart. It relies on
//! four rules of the CAD worker's names, and on no other:
//!
//! - the name of a pattern's copy is the name of what was copied, then
//!   `@<pattern>(<steps>)`, once for each pattern it went through; a rounded
//!   edge (`<fillet>:round(...)`) is rounded anew by the pattern, so it has the
//!   pattern's id for the fillet's, and the steps in the names of the faces it
//!   is between;
//! - the name of a piece of a face that something cut in two is the name of that
//!   face, then `#[...]`;
//! - where several bodies have a face that was made the same way, such as the two
//!   sides of a split, each has `&<body>` behind its name;
//! - the name of a body begins with the id of the feature that made it, up to
//!   the first `.`.

use std::collections::{BTreeMap, BTreeSet};

use rw_model::PartLook;
use rw_model::diag::{Diagnostic, Severity};
use rw_model::types::Appearance as Look;

use crate::diag;
use crate::document::{Appearance, PartDoc, RefKind};
use crate::worker::{BodyReport, Named};

/// The looks of a finished part.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Landed {
    /// In the order of the document's entries. No face and no body is in two of
    /// them, and a face's look has what it leaves out from its body's.
    pub looks: Vec<PartLook>,
    /// References that nothing in the part answers to: the entry's place in the
    /// document, and the reference's in the entry.
    pub lost: Vec<(usize, usize)>,
}

/// Puts the looks of `doc` on the part built from it.
#[must_use]
pub fn land(doc: &PartDoc, bodies: &[BodyReport], named: &[Named]) -> Landed {
    let mut out = Landed::default();
    if doc.appearances.is_empty() {
        return out;
    }
    let faces: Vec<&Named> = (named.iter())
        .filter(|n| n.kind == RefKind::Face && n.exact)
        .collect();
    let mut of_body: BTreeMap<&str, usize> = BTreeMap::new();
    let mut of_face: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, a) in doc.appearances.iter().enumerate() {
        for (k, r) in a.on.iter().enumerate() {
            let mut hit = false;
            if r.kind == RefKind::Body {
                for b in bodies.iter().filter(|b| b.name == r.name) {
                    of_body.insert(&b.name, i);
                    hit = true;
                }
            } else {
                for f in faces.iter().filter(|f| is_or_copies(f, &r.name)) {
                    of_face.insert(&f.name, i);
                    hit = true;
                }
            }
            if !hit {
                out.lost.push((i, k));
            }
        }
    }
    // A copy may be copied again.
    for _ in bodies {
        for b in bodies {
            if let Some(from) = copied_body(&b.name, &faces)
                && let Some(i) = of_body.get(from).copied()
            {
                of_body.entry(&b.name).or_insert(i);
            }
        }
    }

    let look = |i: usize| said(&doc.appearances[i]);
    for i in 0..doc.appearances.len() {
        let on: Vec<String> = (bodies.iter())
            .filter(|b| of_body.get(b.name.as_str()) == Some(&i))
            .map(|b| b.name.clone())
            .collect();
        // The same entry on faces of bodies that look different is two looks.
        let mut groups: Vec<(Look, Vec<String>)> = Vec::new();
        for f in faces
            .iter()
            .filter(|f| of_face.get(f.name.as_str()) == Some(&i))
        {
            let whole = match of_body.get(f.body.as_str()) {
                Some(b) => over(look(*b), look(i)),
                None => look(i),
            };
            match groups.iter_mut().find(|(l, _)| *l == whole) {
                Some((_, names)) => names.push(f.name.clone()),
                None => groups.push((whole, vec![f.name.clone()])),
            }
        }
        if !on.is_empty() {
            out.looks.push(PartLook {
                bodies: on,
                faces: Vec::new(),
                look: look(i),
            });
        }
        out.looks
            .extend(groups.into_iter().map(|(look, faces)| PartLook {
                bodies: Vec::new(),
                faces,
                look,
            }));
    }
    out
}

/// The faces `feature` made, and those that a pattern made of them later on.
#[must_use]
pub fn faces_of<'n>(named: &'n [Named], feature: &str) -> Vec<&'n Named> {
    let faces = || named.iter().filter(|n| n.kind == RefKind::Face && n.exact);
    let own: Vec<&Named> = faces()
        .filter(|n| n.feature.as_deref() == Some(feature))
        .collect();
    faces()
        .filter(|n| own.iter().any(|o| is_or_copies(n, &o.name)))
        .collect()
}

/// The look of each reference in `landed.lost`, as something that is wrong with
/// `doc`. It is no reason to refuse the part, whose shape is what it was.
#[must_use]
pub fn problems(doc: &PartDoc, landed: &Landed) -> Vec<Diagnostic> {
    (landed.lost.iter())
        .map(|&(i, k)| {
            let r = &doc.appearances[i].on[k];
            let what = match r.label.as_str() {
                "" => &r.name,
                label => label,
            };
            let message = format!("the part has no {} `{what}` to give a look to", r.kind.key());
            Diagnostic {
                severity: Severity::Warning,
                ..diag::error(
                    diag::W_LOOK_LOST,
                    &format!("/appearances/{i}/on/{k}"),
                    message,
                    "give the look to a face or body the part has (part_names lists them), or take it away",
                )
            }
        })
        .collect()
}

/// Whether the face `name` is `of`, a piece of it, or a pattern's copy of it:
/// that is, whether `of` is what is left when some copies are taken out of
/// `name`. The copies can stand inside it, because a rounded edge and a piece
/// are named by the faces around them. So can the body a face is on, which is
/// said only while another body has one like it: a look that was given before a
/// split is on both sides of it, and one given to a side stays there when the
/// split goes.
fn is_or_copies(face: &Named, of: &str) -> bool {
    if of.is_empty() {
        return false;
    }
    let (name, whole) = (face.name.as_str(), face.name.as_str());
    let (mut name, mut of) = (name, of);
    // Whether a name begins here, the whole one or one inside it.
    let mut begins = true;
    while !of.is_empty() {
        if begins
            && let (Some(by), Some(was)) = (rounder(name), rounder(of))
            && by != was
            && whole.contains(&format!("@{by}("))
        {
            (name, of) = (&name[by.len()..], &of[was.len()..]);
        }
        if let Some(step) = copy_at(name)
            && !of.starts_with(step)
        {
            name = &name[step.len()..];
            continue;
        }
        match (body_at(name), body_at(of)) {
            (Some(on), None) => {
                name = &name[1 + on.len()..];
                continue;
            }
            (None, Some(on)) if on == face.body => {
                of = &of[1 + on.len()..];
                continue;
            }
            (Some(a), Some(b)) if a != b => return false,
            _ => {}
        }
        let (Some(a), Some(b)) = (name.chars().next(), of.chars().next()) else {
            return false;
        };
        if a != b {
            return false;
        }
        begins = matches!(a, '(' | '|' | '[' | ',');
        name = &name[a.len_utf8()..];
        of = &of[b.len_utf8()..];
    }
    name.is_empty() || name.starts_with(['@', '#', '&'])
}

/// The feature that rounded the edge, when `name` begins with a rounded edge.
fn rounder(name: &str) -> Option<&str> {
    let (id, rest) = name.split_once(':')?;
    rest.starts_with("round(").then_some(id)
}

/// The body in `&<body>`, when `name` begins with that.
fn body_at(name: &str) -> Option<&str> {
    let rest = name.strip_prefix('&')?;
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '.');
    Some(&rest[..end.unwrap_or(rest.len())])
}

/// `@<pattern>(<steps>)`, when `name` begins with one.
fn copy_at(name: &str) -> Option<&str> {
    let end = name.strip_prefix('@').and(name.find(')'))?;
    Some(&name[..=end])
}

/// The body that `name` is a pattern's copy of: its faces copied by the pattern
/// that made it are all copies of faces of that one.
fn copied_body<'a>(name: &str, faces: &[&'a Named]) -> Option<&'a str> {
    let maker = name.split('.').next()?;
    let mut from = BTreeSet::new();
    for f in faces.iter().filter(|f| f.body == name) {
        let Some((seed, copy)) = f.name.rsplit_once('@') else {
            continue;
        };
        if copy.split_once('(').is_some_and(|(by, _)| by == maker) {
            from.extend((faces.iter()).filter(|s| s.name == seed).map(|s| &*s.body));
        }
    }
    let one = from.pop_first()?;
    (from.is_empty() && one != name).then_some(one)
}

/// The look as the rocket's components have it.
fn said(a: &Appearance) -> Look {
    Look {
        preset: None,
        color: a.color.clone(),
        roughness: a.roughness,
        metalness: a.metalness,
        transmission: a.transmission,
        refractive_index: a.refractive_index,
        tint: a.tint.clone(),
        emission: a.emission.clone(),
        emission_strength: a.emission_strength,
    }
}

/// `a` with what it leaves out from `under`.
fn over(under: Look, a: Look) -> Look {
    Look {
        preset: None,
        color: a.color.or(under.color),
        roughness: a.roughness.or(under.roughness),
        metalness: a.metalness.or(under.metalness),
        transmission: a.transmission.or(under.transmission),
        refractive_index: a.refractive_index.or(under.refractive_index),
        tint: a.tint.or(under.tint),
        // A strength belongs to the colour it was given with.
        emission_strength: match a.emission {
            Some(_) => a.emission_strength,
            None => a.emission_strength.or(under.emission_strength),
        },
        emission: a.emission.or(under.emission),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Reference, parse, path_of};

    fn face(body: &str, name: &str) -> Named {
        Named {
            kind: RefKind::Face,
            body: body.into(),
            name: name.into(),
            label: String::new(),
            exact: true,
            shape: None,
            size: None,
            at: None,
            feature: None,
        }
    }

    #[test]
    fn a_copy_is_known_by_its_name() {
        let edge = "f9:round(f2:end|f4:side:l1)";
        for (name, of) in [
            ("f4:end", "f4:end"),
            ("f4:end@f5(1)", "f4:end"),
            ("f4:end@f5(1,2)@f6(3)", "f4:end"),
            ("f4:end@f5(1,2)@f6(3)", "f4:end@f5(1,2)"),
            ("f4:end#[f3:side:l1]", "f4:end"),
            ("f4:end@f5(1)#[f3:side:l1@f5(1)]", "f4:end#[f3:side:l1]"),
            // On either side of a split, and a copy of one.
            ("f4:end&f4", "f4:end"),
            ("f4:end&f12", "f4:end"),
            ("f4:end@f5(1)&f5.2", "f4:end"),
            ("f9:round(f2:end&f2|f4:side:l1)", edge),
            ("f9:round(f2:end@f7(1)&f7|f4:side:l1@f7(1))", edge),
            // The split is gone.
            ("f4:end", "f4:end&f4"),
            (edge, "f9:round(f2:end&f4|f4:side:l1)"),
            ("f9:round(f2:end|f4:side:l1@f5(1))", edge),
            ("f9:round(f2:end@f7(1)|f4:side:l1@f5(1)@f7(1))", edge),
            // As the CAD worker names a peg's rim, copied with the peg.
            (
                "f16:round(f14:side:c13@f16(2)|f14:top@f16(2))",
                "f15:round(f14:side:c13|f14:top)",
            ),
        ] {
            assert!(is_or_copies(&face("f4", name), of), "{name} of {of}");
        }
        for (name, of) in [
            ("f4:end", ""),
            ("f4:end", "f4:end@f5(1)"),
            ("f4:end@f5(2)", "f4:end@f5(1)"),
            ("f4:side:l12", "f4:side:l1"),
            ("f4:end#[f3:side:l1,f3:side:l2]", "f4:end#[f3:side:l1]"),
            ("f9:round(f2:end|f4:side:l2@f5(1))", edge),
            ("f8:round(f2:end|f4:side:l1@f5(1))", edge),
            ("f4:end@f5(1", "f4:end#"),
            ("f4:end&f12", "f4:end&f4"),
            ("f4:end&f12", "f4:end&f1"),
            ("f4:end&f4.2", "f4:end&f4"),
            // What had it was another body.
            ("f4:end", "f4:end&f12"),
            ("f4:end", "f4:end&f4.2"),
        ] {
            assert!(!is_or_copies(&face("f4", name), of), "{name} of {of}");
        }
    }

    fn body(name: &str) -> BodyReport {
        BodyReport {
            name: name.into(),
            label: String::new(),
            volume: 1.0,
            area: 6.0,
            center: [0.5; 3],
            min: [0.0; 3],
            max: [1.0; 3],
        }
    }

    fn look(on: &[(RefKind, &str)], color: Option<&str>, emission: Option<&str>) -> Appearance {
        Appearance {
            on: on.iter().map(|(k, n)| Reference::new(*k, *n)).collect(),
            color: color.map(str::to_owned),
            emission: emission.map(str::to_owned),
            ..Appearance::default()
        }
    }

    fn with(looks: Vec<Appearance>) -> PartDoc {
        let mut doc = PartDoc::new("Part");
        doc.appearances = looks;
        doc
    }

    /// The faces the CAD worker names in the light strip with `count` LEDs:
    /// taken from its answer, without the ones that are the same again.
    fn strip(count: usize) -> Vec<Named> {
        let mut out = vec![face("f18", "f18:start"), face("f18", "f18:end")];
        for n in 0..count {
            for name in [
                "f40:end",
                "f40:side:l25",
                "f45:point:p43:bore:base",
                "f45:point:p43:bore:side:0",
            ] {
                let copy = match n {
                    0 => String::new(),
                    n => format!("@f46({n})"),
                };
                out.push(face("f18", &format!("{name}{copy}")));
            }
        }
        out
    }

    #[test]
    fn every_recess_of_the_light_strip_glows_however_many_there_are() {
        let text = include_str!("../tests/data/light_strip.part.toml");
        let mut doc = parse(&path_of("light_strip"), text).unwrap();
        doc.appearances = vec![
            look(&[(RefKind::Body, "f18")], Some("#f4f4f0"), None),
            look(
                &[(RefKind::Face, "f45:point:p43:bore:base")],
                None,
                Some("#fff2d8"),
            ),
        ];
        for count in [16, 12, 1] {
            let l = land(&doc, &[body("f18")], &strip(count));
            assert_eq!(l.lost, []);
            let [white, lit] = &l.looks[..] else {
                panic!("{:?}", l.looks)
            };
            assert_eq!(
                (&white.bodies[..], &white.faces[..]),
                (&["f18".into()][..], &[][..])
            );
            assert_eq!(lit.faces.len(), count);
            assert!(
                lit.faces
                    .iter()
                    .all(|f| f.starts_with("f45:point:p43:bore:base"))
            );
            assert_eq!(lit.look.emission.as_deref(), Some("#fff2d8"));
            // What it leaves out is the strip's.
            assert_eq!(lit.look.color.as_deref(), Some("#f4f4f0"));
        }
    }

    #[test]
    fn a_look_is_on_what_it_names_and_on_no_name_that_only_begins_like_it() {
        let named = [
            face("f1", "f1:side:l1"),
            face("f1", "f1:side:l10"),
            face("f1", "f1:side:l1@f3(1)"),
            face("f1", "f1:side:l1@f3(1)#[f7:end]"),
            face("f1", "f1:side:l1@f3(1)@f4(2,1)"),
            Named {
                exact: false,
                ..face("f1", "f1:side:l1@f3(2)")
            },
            Named {
                kind: RefKind::Edge,
                ..face("f1", "f1:side:l1")
            },
        ];
        let on = |name: &str| {
            let doc = with(vec![look(&[(RefKind::Face, name)], Some("#ff0000"), None)]);
            let l = land(&doc, &[body("f1")], &named);
            (
                l.looks
                    .into_iter()
                    .flat_map(|l| l.faces)
                    .collect::<Vec<_>>(),
                l.lost,
            )
        };
        let (faces, lost) = on("f1:side:l1");
        assert_eq!(
            faces,
            [
                "f1:side:l1",
                "f1:side:l1@f3(1)",
                "f1:side:l1@f3(1)#[f7:end]",
                "f1:side:l1@f3(1)@f4(2,1)"
            ]
        );
        assert_eq!(lost, []);
        assert_eq!(on("f1:side:l1@f3(1)").0.len(), 3);
        assert_eq!(on("f1:side:l10").0, ["f1:side:l10"]);
        assert_eq!(on("f1:side"), (vec![], vec![(0, 0)]));
        let doc = with(vec![look(
            &[(RefKind::Face, "f1:side")],
            None,
            Some("#ff0000"),
        )]);
        let said = problems(&doc, &land(&doc, &[body("f1")], &named));
        assert_eq!(said[0].code, "RW-W079");
        assert_eq!(said[0].path.as_deref(), Some("/appearances/0/on/0"));
        assert!(said[0].message.contains("face `f1:side`"), "{said:?}");
    }

    #[test]
    fn a_later_look_wins_and_a_copied_body_looks_as_the_first() {
        // f5 copies the body of f2, and f6 copies that copy. f2 also has a face
        // that f1 left in it.
        let bodies = ["f1", "f2", "f5", "f5.2", "f6"].map(body);
        let named = [
            face("f1", "f1:end"),
            face("f2", "f2:end"),
            face("f2", "f2:start"),
            face("f5", "f2:end@f5(1)"),
            face("f5", "f2:start@f5(1)"),
            face("f5", "f8:side"),
            face("f5.2", "f2:end@f5(2)"),
            face("f6", "f2:end@f5(1)@f6(1)"),
        ];
        let doc = with(vec![
            look(
                &[(RefKind::Face, "f2:end"), (RefKind::Body, "f9")],
                Some("#111111"),
                None,
            ),
            look(&[(RefKind::Body, "f2")], Some("#222222"), Some("#0000ff")),
            look(&[(RefKind::Body, "f5.2")], Some("#333333"), None),
            look(&[(RefKind::Face, "f2:end@f5(1)")], Some("#444444"), None),
        ]);
        let l = land(&doc, &bodies, &named);
        assert_eq!(l.lost, [(0, 1)]);
        let told: Vec<_> = (l.looks.iter())
            .map(|l| {
                let on: Vec<&str> = l
                    .bodies
                    .iter()
                    .chain(&l.faces)
                    .map(String::as_str)
                    .collect();
                (
                    on.join(" "),
                    l.look.color.clone().unwrap(),
                    l.look.emission.is_some(),
                )
            })
            .collect();
        let want = [
            ("f2:end", "#111111", true),
            // On a body whose own look says nothing of light.
            ("f2:end@f5(2)", "#111111", false),
            ("f2 f5 f6", "#222222", true),
            ("f5.2", "#333333", false),
            ("f2:end@f5(1) f2:end@f5(1)@f6(1)", "#444444", true),
        ];
        assert_eq!(
            told,
            want.map(|(on, c, e)| (on.to_owned(), c.to_owned(), e))
        );
        assert_eq!(land(&with(Vec::new()), &bodies, &named), Landed::default());
    }
}
