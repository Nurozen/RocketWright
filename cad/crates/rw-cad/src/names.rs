//! The names a part stores for faces, edges, corners and bodies.
//!
//! The kernel names a face by the history that made it. Three things in those
//! names depend on how a model happened to be built: the number of a pattern's
//! copy counts through the whole grid, two edges between the same faces are
//! told apart by a running number, and pieces that nothing distinguishes are
//! numbered too. A stored name must not, so here
//!
//! - a copy is named by its steps along the pattern, `f20(2,1)`;
//! - an edge between faces that meet more than once also says where it ends,
//!   `f18:end|f18:side:l6<f18:side:l7;f18:side:l9>`;
//! - a loft's side is named after the curve and the sketch it is in,
//!   `f4:side:f3/l2`, because every section has curves of its own;
//! - a face that was made the same way in several bodies says which body it is
//!   on, `f2:top&f4`: a split leaves one on either side, two outlines of a
//!   sketch give two bodies one top each, and a plug that is kept leaves its
//!   walls in the hole as well. Bodies keep their names, so that is as lasting
//!   as the rest;
//! - whatever still needs a number gets no name anyone can store.
//!
//! Names only ever go from the kernel's form to this one, and a reference is
//! found by naming the whole model and comparing. So nothing has to read a
//! stored name, and a wrong answer needs two different things with one
//! history rather than a slip in a parser.

use std::collections::{BTreeMap, BTreeSet};

use rw_part::document::RefKind;
use solidcraft_doc::persistent_name::{Base, EdgeName, FaceName, Role, Rounds, Suffix};
use solidcraft_doc::{ModelBody, ModelState, naming};
use solidcraft_kernel::query::Query;

use crate::blend::SAG;
use crate::vector::{V3, dist, from_vec3};

/// How a pattern feature's copies are numbered by the kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copies {
    /// One after another; a mirror's only copy is 1.
    Row,
    /// The kernel's number is `steps * across + steps across`.
    Grid { across: u32 },
}

/// What is needed to read the kernel's names of one model.
#[derive(Clone, Debug, Default)]
pub struct History {
    /// The feature's id in the document by the kernel's number.
    pub ids: BTreeMap<u64, String>,
    pub copies: BTreeMap<u64, Copies>,
    /// For each fillet and chamfer: the stored name of every edge of the
    /// model just before it, by the kernel's name; `None` where the edge has
    /// none. A round keeps the name of an edge that is gone, so this cannot
    /// be worked out later.
    pub rounded: BTreeMap<u64, BTreeMap<String, Option<String>>>,
    /// For each fillet and chamfer that left the kernel with the face of one edge
    /// named after another: the edges it was for. See [`Index::mixed_up`].
    pub blended: BTreeMap<u64, Vec<Rim>>,
    /// The faces round a wall that was made from curves, which the kernel numbers:
    /// what each is called here, by the kernel's name of it.
    pub rims: BTreeMap<String, String>,
    /// The patterns that repeat one of these, whose copies are mixed up too.
    pub blended_copies: BTreeSet<u64>,
    /// For each loft: the document's sketches it goes through, in order.
    pub sections: BTreeMap<u64, Vec<String>>,
    /// The parts of a turn whose start the kernel calls their end.
    pub backwards: BTreeSet<u64>,
    /// For the name of a face that several bodies have: the body that had it
    /// when no other did. A reference stored then is to the face there. None
    /// for a face that was cut in two: neither side is the whole of it.
    pub homes: BTreeMap<String, String>,
    /// As `rounded`, with the faces that have a home called as they were then.
    pub rounded_before: BTreeMap<u64, BTreeMap<String, Option<String>>>,
    /// For each feature made from a sketch with a projected outline: the curves
    /// that are pieces of it. They are numbered, and so nothing may refer to what
    /// is made from one.
    pub traced: BTreeMap<u64, BTreeSet<String>>,
    /// The faces of solids from outside the part, by the kernel's number of the
    /// import they came in with and what it calls them there.
    pub linked: BTreeMap<(u64, String), Name>,
}

/// An edge that was rounded.
#[derive(Clone, Debug)]
pub struct Rim {
    /// The kernel's name.
    kernel: String,
    /// The stored names of the two faces it was between.
    faces: [String; 2],
}

/// The name of one thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub text: String,
    /// False: it cannot be told from something else by its history, and must
    /// not be stored.
    pub exact: bool,
}

/// One edge as the names see it.
#[derive(Clone, Debug)]
pub struct EdgeEntry {
    pub name: Name,
    /// The two faces it lies between.
    pub faces: [usize; 2],
    /// `name` without the ends.
    between: String,
    ends: Option<String>,
}

/// The names in one body.
#[derive(Clone, Debug)]
pub struct BodyNames {
    /// The stored name.
    pub name: String,
    pub faces: Vec<Name>,
    /// The id of the feature each face is from; a copy is from its pattern.
    pub makers: Vec<Option<String>>,
    /// By the kernel's edge index; `None` for the seam of a round face, which
    /// is no edge of the part.
    pub edges: Vec<Option<EdgeEntry>>,
    /// By the kernel's vertex index; `None` where a seam ends.
    pub vertices: Vec<Option<Name>>,
    /// The faces that meet at each vertex.
    corners: Vec<BTreeSet<usize>>,
}

/// The names in a model, body by body in the kernel's order.
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub bodies: Vec<BodyNames>,
    /// The names that several bodies have a face of, without the body, with the
    /// places of these bodies.
    shared: BTreeMap<String, Vec<usize>>,
    /// The same model with the names from before some were shared
    /// ([`History::homes`]).
    before: Option<Box<Index>>,
}

/// Where a named thing is: the body's place in the state, and its own there.
pub type Spot = (usize, usize);

impl History {
    fn feature(&self, n: u64) -> Option<&str> {
        self.ids.get(&n).map(String::as_str)
    }

    fn maker(&self, f: &FaceName) -> Option<String> {
        let copied = f.suffixes.iter().rev().find_map(|s| match s {
            Suffix::Copy { feature, .. } => Some(*feature),
            _ => None,
        });
        let by = copied.or_else(|| f.made_by())?;
        (self.feature(by.0).filter(|id| !id.is_empty())).map(str::to_owned)
    }

    pub fn face(&self, f: &FaceName) -> Option<String> {
        let out = match &f.base {
            _ if let Some(rim) = self.rim(f) => rim.clone(),
            Base::Made { feature, role } => {
                let id = self.feature(feature.0)?;
                match role {
                    // A curve's id is its own only in its sketch, and a loft's
                    // sides are named after the section with the most curves,
                    // whichever that is.
                    Role::Side { profile, curve } if self.sections.contains_key(&feature.0) => {
                        let of = self.sections.get(&feature.0)?;
                        let sketch = of.get(profile.unwrap_or(0) as usize)?;
                        format!("{id}:side:{sketch}/{curve}")
                    }
                    // The region's number is its place in a list; the curve's
                    // id already says which wall it is.
                    Role::Side { curve, .. } => format!("{id}:side:{curve}"),
                    Role::Other(text) if self.link(feature.0, text).is_some() => {
                        let own = &self.link(feature.0, text)?.text;
                        // A component by itself is no feature of a part.
                        match id {
                            "" => own.clone(),
                            _ => format!("{id}:{own}"),
                        }
                    }
                    Role::Other(text) if text.contains('(') || text.starts_with("edge:") => {
                        return None;
                    }
                    Role::Start if self.backwards.contains(&feature.0) => format!("{id}:end"),
                    Role::End if self.backwards.contains(&feature.0) => format!("{id}:start"),
                    _ => {
                        format!("{id}:{}", base(f).split_once(':')?.1)
                    }
                }
            }
            Base::Blend {
                feature,
                rounds: Rounds::Edge(e),
            } => {
                let id = self.feature(feature.0)?;
                let edge = match self.rounded.get(&feature.0) {
                    Some(known) => known.get(&e.to_string())?.clone()?,
                    // A pattern's copy of a round names the copied faces.
                    None => self.edge(e)?,
                };
                format!("{id}:round({edge})")
            }
            Base::Inner { feature, offsets } => {
                let id = self.feature(feature.0)?;
                format!("{id}:inner({})", self.face(offsets)?)
            }
            Base::Blend { .. } | Base::BodyFace { .. } | Base::Other(_) => {
                return None;
            }
        };
        self.with_suffixes(out, &f.suffixes)
    }

    /// `out` with what a name says behind its base.
    fn with_suffixes(&self, mut out: String, suffixes: &[Suffix]) -> Option<String> {
        for s in suffixes {
            match s {
                Suffix::Copy { feature, instance } => {
                    let id = self.feature(feature.0)?;
                    let steps = match self.copies.get(&feature.0)? {
                        Copies::Row => instance.to_string(),
                        Copies::Grid { across } => {
                            format!("{},{}", instance / across, instance % across)
                        }
                    };
                    out.push_str(&format!("@{id}({steps})"));
                }
                Suffix::Piece(q) if q.tie.is_none() => {
                    let around = q.around().iter().map(|a| self.face(a));
                    let mut around = around.collect::<Option<Vec<String>>>()?;
                    around.sort();
                    out.push_str(&format!("#[{}]", around.join(",")));
                }
                Suffix::Piece(_) | Suffix::Numbered(_) => return None,
            }
        }
        Some(out)
    }

    /// The name of `f` without what is behind its base, where it is a face round a
    /// wall.
    pub fn rim(&self, f: &FaceName) -> Option<&String> {
        if self.rims.is_empty() {
            return None;
        }
        self.rims.get(&base(f))
    }

    pub fn link(&self, feature: u64, role: &str) -> Option<&Name> {
        // What is left of a face is still that face.
        let role = role.split_once('#').map_or(role, |(stem, _)| stem);
        self.linked.get(&(feature, role.to_owned()))
    }

    /// Whether a name is made of something from outside that nothing may refer
    /// to.
    fn vague(&self, f: &FaceName) -> bool {
        let base = match &f.base {
            Base::Made {
                feature,
                role: Role::Other(text),
            } => self.link(feature.0, text).is_some_and(|n| !n.exact),
            Base::Made {
                feature,
                role: Role::Side { curve, .. },
            } => (self.traced.get(&feature.0)).is_some_and(|t| t.contains(&curve.to_string())),
            Base::Blend {
                rounds: Rounds::Edge(e),
                ..
            } => e.faces.iter().any(|f| self.vague(f)),
            Base::Inner { offsets, .. } => self.vague(offsets),
            _ => false,
        };
        let mixed = |f: &FaceName| match &f.base {
            Base::Blend { feature, .. } => {
                self.blended.contains_key(&feature.0) || self.blended_copies.contains(&feature.0)
            }
            _ => false,
        };
        let beside = |s: &Suffix| match s {
            Suffix::Piece(q) => q.around().iter().any(|a| self.vague(a) || mixed(a)),
            _ => false,
        };
        base || f.suffixes.iter().any(beside)
    }

    fn edge(&self, e: &EdgeName) -> Option<String> {
        if e.tie.is_some() {
            return None;
        }
        let faces = e.faces.iter().map(|f| self.face(f));
        let mut faces = faces.collect::<Option<Vec<String>>>()?;
        faces.sort();
        Some(faces.join("|"))
    }
}

/// The kernel's name of an edge in the one spelling its parser writes.
fn spelled(edge: &str) -> String {
    EdgeName::parse(edge).map_or_else(|_| edge.to_owned(), |e| e.to_string())
}

impl Index {
    /// Names everything in `state`. `bodies` has the stored name of each body
    /// by the kernel's.
    pub fn new(state: &ModelState, history: &History, bodies: &BTreeMap<String, String>) -> Index {
        let mut out = Index::named(state, history, bodies, &BTreeMap::new());
        if !history.homes.is_empty() {
            let mut then = history.clone();
            then.rounded.append(&mut then.rounded_before);
            let before = Index::named(state, &then, bodies, &history.homes);
            out.before = Some(Box::new(before));
        }
        out
    }

    fn named(
        state: &ModelState,
        history: &History,
        bodies: &BTreeMap<String, String>,
        homes: &BTreeMap<String, String>,
    ) -> Index {
        let mut out = Index {
            bodies: (state.bodies.iter())
                .map(|b| {
                    let name = bodies.get(&b.name).cloned().unwrap_or_default();
                    faces_of(b, name, history)
                })
                .collect(),
            ..Index::default()
        };
        out.settle_faces(homes);
        for (b, named) in state.bodies.iter().zip(&mut out.bodies) {
            named.add_edges(b);
            named.add_vertices(b);
        }
        out.settle_edges();
        out.settle_vertices();
        out
    }

    /// Two faces with one name have none, unless they are in two bodies: then
    /// each says which, but for the one in its home.
    fn settle_faces(&mut self, homes: &BTreeMap<String, String>) {
        let mut holders: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (b, body) in self.bodies.iter().enumerate() {
            for f in &body.faces {
                holders.entry(f.text.clone()).or_default().push(b);
            }
        }
        holders.retain(|_, of| {
            let apart = of.windows(2).all(|two| two[0] != two[1]);
            // A body has no name yet while the feature that makes it is checked.
            let named = |b: &usize| !self.bodies[*b].name.is_empty();
            of.len() > 1 && apart && of.iter().all(named)
        });
        for b in &mut self.bodies {
            for f in &mut b.faces {
                if holders.contains_key(&f.text) && homes.get(&f.text) != Some(&b.name) {
                    f.text = in_body(&f.text, &b.name);
                }
            }
        }
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        for f in self.bodies.iter().flat_map(|b| &b.faces) {
            *seen.entry(f.text.clone()).or_default() += 1;
        }
        for f in self.bodies.iter_mut().flat_map(|b| &mut b.faces) {
            f.exact &= seen.get(&f.text) == Some(&1);
        }
        self.shared = holders;
    }

    /// Where the faces are at home whose names several bodies have after a
    /// feature. `was` is the model before it, `homes` what was known then,
    /// `changed` the bodies it made or changed, and `own` the first body it
    /// made, if that is what it is for.
    pub fn homes(
        &self,
        was: &Index,
        homes: &BTreeMap<String, String>,
        changed: &BTreeSet<String>,
        own: Option<&str>,
    ) -> BTreeMap<String, String> {
        let home = |(text, of): (&String, &Vec<usize>)| {
            let at_home = |name: &str| of.iter().any(|b| self.bodies[*b].name == name);
            let had = |b: &&BodyNames| b.faces.iter().any(|f| f.exact && f.text == *text);
            let (home, grew) = if let Some(before) = was.shared.get(text) {
                (homes.get(text)?.clone(), of.len() > before.len())
            } else if let Some(b) = was.bodies.iter().find(had) {
                (b.name.clone(), true)
            } else {
                // Nobody had it: with one outline less it was the first body's.
                return (own.filter(|own| at_home(own))).map(|o| (text.clone(), o.to_owned()));
            };
            // One more body has it, and this one is not what it was: the face
            // may have been cut in two.
            let cut = grew && changed.contains(&home);
            (at_home(&home) && !cut).then(|| (text.clone(), home))
        };
        self.shared.iter().filter_map(home).collect()
    }

    /// Finds a name that was stored when more or fewer bodies had a face that
    /// was made the same way. `find` looks for it among the names of one index.
    fn in_time(
        &self,
        name: &str,
        find: impl Fn(&Index, &str) -> Result<Spot, String>,
    ) -> Result<Spot, String> {
        let any = |name: &str| {
            let now = find(self, name);
            now.or_else(|why| (self.before.as_ref()).map_or(Err(why), |b| find(b, name)))
        };
        any(name).or_else(|why| {
            for (i, body) in self.bodies.iter().enumerate() {
                if let Some(alone) = without_body(name, &body.name)
                    && let Ok(spot) = any(&alone)
                    && spot.0 == i
                {
                    return Ok(spot);
                }
            }
            Err(why)
        })
    }

    fn settle_edges(&mut self) {
        let mut between: BTreeMap<String, u32> = BTreeMap::new();
        for e in self.bodies.iter().flat_map(|b| b.edges.iter().flatten()) {
            *between.entry(e.between.clone()).or_default() += 1;
        }
        let mut full: BTreeMap<String, u32> = BTreeMap::new();
        for e in self
            .bodies
            .iter_mut()
            .flat_map(|b| b.edges.iter_mut().flatten())
        {
            if between.get(&e.between) != Some(&1) {
                match &e.ends {
                    Some(ends) => e.name.text = format!("{}<{ends}>", e.between),
                    None => e.name.exact = false,
                }
            }
            *full.entry(e.name.text.clone()).or_default() += 1;
        }
        for e in self
            .bodies
            .iter_mut()
            .flat_map(|b| b.edges.iter_mut().flatten())
        {
            e.name.exact &= full.get(&e.name.text) == Some(&1);
        }
    }

    fn settle_vertices(&mut self) {
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        for v in self.bodies.iter().flat_map(|b| b.vertices.iter().flatten()) {
            *seen.entry(v.text.clone()).or_default() += 1;
        }
        for v in self
            .bodies
            .iter_mut()
            .flat_map(|b| b.vertices.iter_mut().flatten())
        {
            v.exact &= seen.get(&v.text) == Some(&1);
        }
    }

    /// # Errors
    /// Why the name finds nothing.
    pub fn face(&self, name: &str) -> Result<Spot, String> {
        self.in_time(name, |names, name| {
            find(name, names.spots(|b| b.faces.iter().map(Some).collect()))
        })
    }

    /// # Errors
    /// Why the name finds nothing.
    pub fn edge(&self, name: &str) -> Result<Spot, String> {
        self.in_time(name, Index::edge_now)
    }

    fn edge_now(&self, name: &str) -> Result<Spot, String> {
        let hit = self.spots(|b| {
            b.edges
                .iter()
                .map(|e| e.as_ref().map(|e| &e.name))
                .collect()
        });
        find(name, hit).or_else(|why| {
            // An edge stored with its ends keeps its name when the other edges
            // between the same faces go.
            let mut alike = Vec::new();
            for (b, body) in self.bodies.iter().enumerate() {
                for (i, e) in body.edges.iter().enumerate() {
                    let Some(e) = e else { continue };
                    let full = e.ends.as_ref().map(|ends| format!("{}<{ends}>", e.between));
                    if e.name.exact && full.as_deref() == Some(name) {
                        alike.push((b, i));
                    }
                }
            }
            match alike.as_slice() {
                [one] => Ok(*one),
                _ => Err(self.edge_count(name).unwrap_or(why)),
            }
        })
    }

    /// A clearer reason when the faces still meet, but not in one edge.
    fn edge_count(&self, name: &str) -> Option<String> {
        let all = self.bodies.iter().flat_map(|b| b.edges.iter().flatten());
        let n = all.filter(|e| e.between == name).count();
        (n > 1).then(|| format!("its faces now meet in {n} edges, and nothing says which"))
    }

    /// # Errors
    /// Why the name finds nothing.
    pub fn vertex(&self, name: &str) -> Result<Spot, String> {
        self.in_time(name, |names, name| {
            let all = names.spots(|b| b.vertices.iter().map(Option::as_ref).collect());
            find(name, all)
        })
    }

    /// # Errors
    /// Why the name finds nothing.
    pub fn body(&self, name: &str) -> Result<usize, String> {
        (self.bodies.iter().position(|b| b.name == name)).ok_or_else(|| GONE.to_owned())
    }

    /// The same names for somebody who only looks: things that share one are
    /// numbered, and every name finds its thing. None of these may be stored
    /// unless it is exact in the index itself.
    #[must_use]
    pub fn looking(&self) -> Index {
        let mut out = self.clone();
        let (mut faces, mut edges, mut vertices) = (Vec::new(), Vec::new(), Vec::new());
        for b in &mut out.bodies {
            faces.extend(b.faces.iter_mut());
            edges.extend(b.edges.iter_mut().flatten().map(|e| &mut e.name));
            vertices.extend(b.vertices.iter_mut().flatten());
        }
        for all in [faces, edges, vertices] {
            let mut seen: BTreeMap<String, u32> = BTreeMap::new();
            for n in all.iter().filter(|n| !n.exact) {
                *seen.entry(n.text.clone()).or_default() += 1;
            }
            seen.retain(|_, n| *n > 1);
            let mut next: BTreeMap<String, u32> = BTreeMap::new();
            for n in all {
                if !n.exact && seen.contains_key(&n.text) {
                    let k = next.entry(n.text.clone()).or_default();
                    *k += 1;
                    n.text = format!("{} ({k})", n.text);
                }
                n.exact = true;
            }
        }
        out
    }

    /// The exact names of `kind` most like the lost `name`: those that share
    /// the most with its history, with where they are.
    pub fn alike(&self, kind: RefKind, name: &str) -> Vec<(Spot, &str)> {
        let all = match kind {
            RefKind::Face => self.spots(|b| b.faces.iter().map(Some).collect()),
            RefKind::Edge => self.spots(|b| {
                (b.edges.iter())
                    .map(|e| e.as_ref().map(|e| &e.name))
                    .collect()
            }),
            RefKind::Vertex => self.spots(|b| b.vertices.iter().map(Option::as_ref).collect()),
            _ => return Vec::new(),
        };
        let lost = faces_in(name);
        let mut ranked: Vec<(u32, Spot, &str)> = (all.into_iter())
            .filter(|(_, n)| n.exact)
            .map(|(spot, n)| (likeness(&lost, &faces_in(&n.text)), spot, n.text.as_str()))
            .filter(|(score, ..)| *score > 0)
            .collect();
        ranked.sort_by_key(|(score, spot, _)| (std::cmp::Reverse(*score), *spot));
        ranked.into_iter().map(|(_, spot, n)| (spot, n)).collect()
    }

    fn spots<'a>(
        &'a self,
        of: impl Fn(&'a BodyNames) -> Vec<Option<&'a Name>>,
    ) -> Vec<(Spot, &'a Name)> {
        let mut out = Vec::new();
        for (b, body) in self.bodies.iter().enumerate() {
            for (i, n) in of(body).into_iter().enumerate() {
                if let Some(n) = n {
                    out.push(((b, i), n));
                }
            }
        }
        out
    }

    /// The edges a round or chamfer takes of this model.
    pub fn rims(&self, state: &ModelState, of: &[(usize, usize)]) -> Vec<Rim> {
        let mut out = Vec::new();
        for (b, named) in self.bodies.iter().enumerate() {
            let mut own = of.iter().filter(|(body, _)| *body == b).peekable();
            if own.peek().is_none() {
                continue;
            }
            let kernel = naming::edge_names(&state.bodies[b]);
            for (_, e) in own {
                let (Some(Some(edge)), Some(kernel)) = (named.edges.get(*e), kernel.get(*e)) else {
                    continue;
                };
                out.push(Rim {
                    kernel: spelled(kernel),
                    faces: edge.faces.map(|f| whole(&named.faces[f].text).to_owned()),
                });
            }
        }
        out
    }

    /// Whether the kernel has named the face of one of the edges `rims`, which the
    /// feature with the number `of` rounded, after another. Which one depends on
    /// the size, so a name would be lost with a change of it.
    pub fn mixed_up(state: &ModelState, history: &History, of: u64, rims: &[Rim]) -> bool {
        let so = History {
            blended: [(of, rims.to_vec())].into(),
            ..history.clone()
        };
        state.bodies.iter().any(|b| {
            let parsed = parsed(b);
            let found = rims_of(b, &parsed, &so);
            let its = parsed.iter().zip(&found).filter_map(|(f, r)| {
                let (_, own, _) = rounded_edge(f.as_ref()?)?;
                (r.as_ref()?.1 == Whose::Its).then_some(own)
            });
            let its: BTreeSet<String> = its.collect();
            // Two pieces of one face can lie at the ends of their edge.
            (found.iter().flatten())
                .any(|(_, whose)| matches!(whose, Whose::Another(e) if !its.contains(e)))
        })
    }

    /// The same with the names from before some were shared, where any are.
    pub fn edges_before(&self, state: &ModelState) -> Option<BTreeMap<String, Option<String>>> {
        Some(self.before.as_ref()?.edges_by_kernel_name(state))
    }

    /// Every edge of `body` and its stored name by the kernel's name, for the
    /// rounds a feature is about to put on them.
    pub fn edges_by_kernel_name(&self, state: &ModelState) -> BTreeMap<String, Option<String>> {
        let mut out: BTreeMap<String, Option<String>> = BTreeMap::new();
        for (b, named) in state.bodies.iter().zip(&self.bodies) {
            for (kernel, e) in naming::edge_names(b).iter().zip(&named.edges) {
                let Some(e) = e else { continue };
                let stored = e.name.exact.then(|| e.name.text.clone());
                // Two edges the kernel calls the same cannot be told apart in
                // the name of a round either.
                (out.entry(spelled(kernel)))
                    .and_modify(|s| *s = None)
                    .or_insert(stored);
            }
        }
        out
    }
}

/// The name of a face of the body `body`, where another body has one that was
/// made the same way.
fn in_body(face: &str, body: &str) -> String {
    format!("{face}&{body}")
}

/// `name` as it is when no other body has any of the faces it says are on
/// `body`. `None` where it says so of none.
fn without_body(name: &str, body: &str) -> Option<String> {
    let of = in_body("", body);
    let mut out = String::new();
    let mut rest = name;
    while let Some((before, after)) = rest.split_once(&of) {
        out.push_str(before);
        // `&f4` also begins `&f41` and `&f4.2`.
        if after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '.') {
            out.push_str(&of);
        }
        rest = after;
    }
    out.push_str(rest);
    (out != name && !body.is_empty()).then_some(out)
}

/// The names of the faces a face's, edge's or corner's name is made of, without
/// what is said of its ends.
pub fn faces_in(name: &str) -> Vec<&str> {
    let (mut out, mut from, mut depth) = (Vec::new(), 0, 0_i32);
    let mut end = name.len();
    for (i, c) in name.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '|' if depth == 0 => {
                out.push(&name[from..i]);
                from = i + 1;
            }
            '<' if depth == 0 => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    out.push(&name[from..end]);
    out
}

/// How much two lists of faces share: a face is worth the most, then a piece or
/// a copy of the same one, then any other of the same feature.
pub fn likeness(lost: &[&str], other: &[&str]) -> u32 {
    let stem = |f: &str| f.find(['#', '@', '&']).unwrap_or(f.len());
    let maker = |f: &str| f.find(':').unwrap_or(f.len());
    let one = |a: &str, b: &str| {
        if a == b {
            16
        } else if a[..stem(a)] == b[..stem(b)] {
            12
        } else {
            u32::from(a[..maker(a)] == b[..maker(b)])
        }
    };
    (lost.iter())
        .map(|a| other.iter().map(|b| one(a, b)).max().unwrap_or(0))
        .sum()
}

const GONE: &str = "it is no longer there";

fn find(name: &str, all: Vec<(Spot, &Name)>) -> Result<Spot, String> {
    let hits: Vec<&(Spot, &Name)> = all.iter().filter(|(_, n)| n.text == name).collect();
    match hits.as_slice() {
        [] => Err(GONE.to_owned()),
        [(spot, n)] if n.exact => Ok(*spot),
        [_] => Err("it can no longer be told from others by how it was made".to_owned()),
        _ => Err(format!("{} things now carry its name", hits.len())),
    }
}

/// What a name says before which copy and which piece it is, as the kernel has it.
pub fn base(f: &FaceName) -> String {
    let alone = FaceName {
        base: f.base.clone(),
        suffixes: Vec::new(),
    };
    alone.to_string()
}

/// A face without which piece of it, and which body it is on.
fn whole(face: &str) -> &str {
    let mut depth = 0_i32;
    for (i, c) in face.char_indices() {
        match c {
            '#' | '&' if depth == 0 => return &face[..i],
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
    }
    face
}

fn parsed(b: &ModelBody) -> Vec<Option<FaceName>> {
    let all = naming::face_names(b);
    all.iter().map(|n| FaceName::parse(n).ok()).collect()
}

/// The edge that the face of a round or chamfer is at.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Whose {
    /// The one in the kernel's name.
    Its,
    /// This one, by the kernel's name.
    Another(String),
    /// None that can be told.
    Nobodys,
}

/// For each face of a feature in `history.blended`: the steps of the patterns it
/// went through, and the edge it is at. That is the one whose two faces it runs
/// beside the farthest. At a corner it also touches those of the next edge, and
/// with some sizes the kernel takes that one.
fn rims_of(
    b: &ModelBody,
    parsed: &[Option<FaceName>],
    history: &History,
) -> Vec<Option<(String, Whose)>> {
    let mut out = vec![None; parsed.len()];
    let sorted = |f: &FaceName| match &f.base {
        Base::Blend { feature, .. } => history.blended.contains_key(&feature.0),
        _ => false,
    };
    let beside = if parsed.iter().flatten().any(sorted) {
        borders(b, parsed, history, sorted)
    } else {
        Vec::new()
    };
    for (i, f) in parsed.iter().enumerate() {
        let Some((by, own, suffixes)) = f.as_ref().and_then(rounded_edge) else {
            continue;
        };
        if history.blended_copies.contains(&by) {
            out[i] = Some((String::new(), Whose::Nobodys));
        }
        let Some(rims) = history.blended.get(&by) else {
            continue;
        };
        let is_copy = |s: &&Suffix| matches!(s, Suffix::Copy { .. });
        let copies: Vec<Suffix> = suffixes.iter().take_while(is_copy).cloned().collect();
        let Some(steps) = history.with_suffixes(String::new(), &copies) else {
            continue;
        };
        let along = |r: &Rim| {
            let along = |f: &String| beside[i].get(&format!("{f}{steps}")).copied();
            along(&r.faces[0])
                .unwrap_or(0.0)
                .min(along(&r.faces[1]).unwrap_or(0.0))
        };
        let best = rims.iter().max_by(|a, b| along(a).total_cmp(&along(b)));
        let whose = match best.filter(|r| along(r) > 0.0) {
            Some(r) if r.kernel == own => Whose::Its,
            Some(r) => Whose::Another(r.kernel.clone()),
            None => Whose::Nobodys,
        };
        out[i] = Some((steps, whose));
    }
    out
}

/// The feature, the edge and the rest of the name of a rounded edge.
fn rounded_edge(f: &FaceName) -> Option<(u64, String, &[Suffix])> {
    let Base::Blend {
        feature,
        rounds: Rounds::Edge(own),
    } = &f.base
    else {
        return None;
    };
    Some((feature.0, own.to_string(), &f.suffixes))
}

/// How far each face that `of` picks by its name runs beside each other face, by
/// the stored name of that one.
fn borders(
    b: &ModelBody,
    parsed: &[Option<FaceName>],
    history: &History,
    of: impl Fn(&FaceName) -> bool,
) -> Vec<BTreeMap<String, f64>> {
    let mut out = vec![BTreeMap::new(); parsed.len()];
    let name = |f: usize| parsed.get(f).and_then(Option::as_ref);
    let (topology, query) = (b.body.topology(), Query::of(&b.body));
    for e in 0..topology.edge_count() {
        let faces = topology.edge_faces(e);
        if !faces.iter().any(|f| name(*f).is_some_and(&of)) {
            continue;
        }
        let points = query.edge_points(e, SAG).unwrap_or_default();
        let points: Vec<V3> = points.into_iter().map(|(_, p)| from_vec3(p)).collect();
        let long: f64 = points.windows(2).map(|w| dist(w[0], w[1])).sum();
        for (f, g) in faces
            .iter()
            .flat_map(|f| faces.iter().map(move |g| (*f, *g)))
        {
            if f != g
                && let Some(beside) = name(g).and_then(|n| history.face(n))
            {
                *out[f].entry(whole(&beside).to_owned()).or_default() += long;
            }
        }
    }
    out
}

/// The names of the faces that [`rims_of`] looked for an edge for. The kernel
/// tells two faces that it named after one edge apart as pieces; where each has an
/// edge of its own, that says nothing and would change with the size.
fn rim_names(
    parsed: &[Option<FaceName>],
    history: &History,
    rims: &[Option<(String, Whose)>],
) -> Vec<Option<Name>> {
    let claim = |(f, r): (&Option<FaceName>, &Option<(String, Whose)>)| {
        let (steps, whose) = r.as_ref()?;
        let (by, own, _) = rounded_edge(f.as_ref()?)?;
        let edge = match whose {
            Whose::Its => own,
            Whose::Another(e) => e.clone(),
            Whose::Nobodys => return None,
        };
        let edge = history.rounded.get(&by)?.get(&edge)?.as_ref()?;
        Some(format!("{}:round({edge}){steps}", history.feature(by)?))
    };
    let claims: Vec<Option<String>> = parsed.iter().zip(rims).map(claim).collect();
    let name = |i: usize| {
        rims[i].as_ref()?;
        let alone = |text: &&String| claims.iter().flatten().filter(|c| c == text).count() == 1;
        if let Some(text) = claims[i].as_ref().filter(alone) {
            return Some(Name {
                text: text.clone(),
                exact: true,
            });
        }
        Some(Name {
            text: history.face(parsed[i].as_ref()?)?,
            exact: false,
        })
    };
    (0..parsed.len()).map(name).collect()
}

fn faces_of(b: &ModelBody, name: String, history: &History) -> BodyNames {
    let kernel = naming::face_names(b);
    let parsed = parsed(b);
    let rims = rim_names(&parsed, history, &rims_of(b, &parsed, history));
    // Where one of two pieces has a number, the piece without one is only the
    // first of them.
    let numbered: BTreeSet<String> = (parsed.iter().flatten())
        .filter(|f| f.is_numbered_piece())
        .map(|f| f.stem().to_string())
        .collect();
    let faces = kernel
        .iter()
        .zip(&parsed)
        .enumerate()
        .map(|(i, (kernel, f))| {
            if let Some(rim) = &rims[i] {
                return rim.clone();
            }
            let known = f.as_ref().and_then(|f| {
                let alone = !numbered.contains(&f.stem().to_string());
                let told = naming::face_name_exact(b, i) || history.rim(f).is_some();
                let exact = alone && told && !history.vague(f);
                history.face(f).map(|text| Name { text, exact })
            });
            known.unwrap_or_else(|| Name {
                text: format!("?{kernel}"),
                exact: false,
            })
        });
    BodyNames {
        name,
        faces: faces.collect(),
        makers: (parsed.iter())
            .map(|f| history.maker(f.as_ref()?))
            .collect(),
        edges: Vec::new(),
        vertices: Vec::new(),
        corners: Vec::new(),
    }
}

impl BodyNames {
    fn add_edges(&mut self, b: &ModelBody) {
        let topology = b.body.topology();
        let mut at_vertex: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); topology.vertex_count()];
        for e in 0..topology.edge_count() {
            for v in topology.edge_vertices(e).into_iter().flatten() {
                if let Some(at) = at_vertex.get_mut(v as usize) {
                    at.extend(topology.edge_faces(e));
                }
            }
        }
        for e in 0..topology.edge_count() {
            let faces: BTreeSet<usize> = topology.edge_faces(e).into_iter().collect();
            let faces: Vec<usize> = faces.into_iter().collect();
            let [f, g] = faces.as_slice() else {
                self.edges.push(None);
                continue;
            };
            let (between, exact) = self.joined([*f, *g].into_iter());
            let ends = topology.edge_vertices(e).and_then(|[v, w]| {
                let end = |v: u32| {
                    let others = at_vertex.get(v as usize)?.iter();
                    let others = others.copied().filter(|i| i != f && i != g);
                    let (text, exact) = self.joined(others);
                    (exact && !text.is_empty()).then_some(text)
                };
                let mut ends = [end(v)?, end(w)?];
                ends.sort();
                (v != w).then(|| ends.join(";"))
            });
            self.edges.push(Some(EdgeEntry {
                name: Name {
                    text: between.clone(),
                    exact,
                },
                faces: [*f, *g],
                between,
                ends,
            }));
        }
        self.vertices = at_vertex
            .iter()
            .map(|faces| {
                let (text, exact) = self.joined(faces.iter().copied());
                (faces.len() > 2).then_some(Name { text, exact })
            })
            .collect();
        self.corners = at_vertex;
    }

    /// The faces that meet at vertex `v`.
    pub fn corner_faces(&self, v: usize) -> impl Iterator<Item = usize> {
        self.corners.get(v).into_iter().flatten().copied()
    }

    /// The names of some faces, sorted, and whether all of them are exact.
    fn joined(&self, faces: impl Iterator<Item = usize>) -> (String, bool) {
        let mut exact = true;
        let mut names: Vec<&str> = Vec::new();
        for i in faces {
            if let Some(f) = self.faces.get(i) {
                exact &= f.exact;
                names.push(&f.text);
            }
        }
        names.sort_unstable();
        (names.join("|"), exact)
    }

    /// Corners where the same faces meet also say which corners are next to
    /// them.
    fn add_vertices(&mut self, b: &ModelBody) {
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        for v in self.vertices.iter().flatten() {
            *seen.entry(v.text.clone()).or_default() += 1;
        }
        let topology = b.body.topology();
        let before = self.vertices.clone();
        for e in 0..topology.edge_count() {
            let Some([v, w]) = topology.edge_vertices(e) else {
                continue;
            };
            for (v, w) in [(v as usize, w as usize), (w as usize, v as usize)] {
                let Some(Some(own)) = before.get(v) else {
                    continue;
                };
                if v == w || seen.get(&own.text) == Some(&1) {
                    continue;
                }
                let next = before.get(w).and_then(Option::as_ref);
                if let Some(Some(n)) = self.vertices.get_mut(v) {
                    match next {
                        Some(next) => {
                            n.text = add_neighbour(&n.text, &own.text, &next.text);
                            n.exact &= next.exact;
                        }
                        None => n.exact = false,
                    }
                }
            }
        }
    }
}

/// `own<a;b>` with `next` put in its place.
pub fn add_neighbour(now: &str, own: &str, next: &str) -> String {
    let inside = now[own.len()..].trim_start_matches('<');
    let inside = inside.strip_suffix('>').unwrap_or(inside);
    let mut all: Vec<&str> = inside.split(';').filter(|s| !s.is_empty()).collect();
    all.push(next);
    all.sort_unstable();
    format!("{own}<{}>", all.join(";"))
}
