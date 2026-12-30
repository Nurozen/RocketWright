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
//! - whatever still needs a number gets no name anyone can store.
//!
//! Names only ever go from the kernel's form to this one, and a reference is
//! found by naming the whole model and comparing. So nothing has to read a
//! stored name, and a wrong answer needs two different things with one
//! history rather than a slip in a parser.

use std::collections::{BTreeMap, BTreeSet};

use solidcraft_doc::persistent_name::{Base, EdgeName, FaceName, Role, Rounds, Suffix};
use solidcraft_doc::{ModelBody, ModelState, naming};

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
}

/// Where a named thing is: the body's place in the state, and its own there.
pub type Spot = (usize, usize);

impl History {
    fn feature(&self, n: u64) -> Option<&str> {
        self.ids.get(&n).map(String::as_str)
    }

    fn face(&self, f: &FaceName) -> Option<String> {
        let mut out = match &f.base {
            Base::Made { feature, role } => {
                let id = self.feature(feature.0)?;
                match role {
                    // The region's number is its place in a list; the curve's
                    // id already says which wall it is.
                    Role::Side { curve, .. } => format!("{id}:side:{curve}"),
                    Role::Other(text) if text.contains('(') || text.starts_with("edge:") => {
                        return None;
                    }
                    _ => {
                        let plain = FaceName {
                            base: f.base.clone(),
                            suffixes: Vec::new(),
                        };
                        let text = plain.to_string();
                        format!("{id}:{}", text.split_once(':')?.1)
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
            Base::Blend { .. } | Base::Inner { .. } | Base::BodyFace { .. } | Base::Other(_) => {
                return None;
            }
        };
        for s in &f.suffixes {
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
        let mut out = Index {
            bodies: (state.bodies.iter())
                .map(|b| {
                    let name = bodies.get(&b.name).cloned().unwrap_or_default();
                    faces_of(b, name, history)
                })
                .collect(),
        };
        out.settle_faces();
        for (b, named) in state.bodies.iter().zip(&mut out.bodies) {
            named.add_edges(b);
            named.add_vertices(b);
        }
        out.settle_edges();
        out.settle_vertices();
        out
    }

    /// Two faces with one name have none.
    fn settle_faces(&mut self) {
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        for f in self.bodies.iter().flat_map(|b| &b.faces) {
            *seen.entry(f.text.clone()).or_default() += 1;
        }
        for f in self.bodies.iter_mut().flat_map(|b| &mut b.faces) {
            f.exact &= seen.get(&f.text) == Some(&1);
        }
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
        find(name, self.spots(|b| b.faces.iter().map(Some).collect()))
    }

    /// # Errors
    /// Why the name finds nothing.
    pub fn edge(&self, name: &str) -> Result<Spot, String> {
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
        find(
            name,
            self.spots(|b| b.vertices.iter().map(Option::as_ref).collect()),
        )
    }

    /// # Errors
    /// Why the name finds nothing.
    pub fn body(&self, name: &str) -> Result<usize, String> {
        (self.bodies.iter().position(|b| b.name == name)).ok_or_else(|| GONE.to_owned())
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

fn faces_of(b: &ModelBody, name: String, history: &History) -> BodyNames {
    let kernel = naming::face_names(b);
    let parsed: Vec<Option<FaceName>> = kernel.iter().map(|n| FaceName::parse(n).ok()).collect();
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
            let known = f.as_ref().and_then(|f| {
                let alone = !numbered.contains(&f.stem().to_string());
                let exact = alone && naming::face_name_exact(b, i);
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
fn add_neighbour(now: &str, own: &str, next: &str) -> String {
    let inside = now[own.len()..].trim_start_matches('<');
    let inside = inside.strip_suffix('>').unwrap_or(inside);
    let mut all: Vec<&str> = inside.split(';').filter(|s| !s.is_empty()).collect();
    all.push(next);
    all.sort_unstable();
    format!("{own}<{}>", all.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(h: &History, kernel: &str) -> Option<String> {
        h.face(&FaceName::parse(kernel).unwrap())
    }

    #[test]
    fn a_copy_is_named_by_its_steps() {
        let mut h = History {
            ids: [(2, "f2"), (4, "f4")]
                .map(|(n, id)| (n, id.to_owned()))
                .into(),
            ..History::default()
        };
        h.copies.insert(4, Copies::Grid { across: 3 });
        assert_eq!(face(&h, "F2:side:l1@F4.5").unwrap(), "f2:side:l1@f4(1,2)");
        h.copies.insert(4, Copies::Row);
        assert_eq!(face(&h, "F2:side:l1@F4.5").unwrap(), "f2:side:l1@f4(5)");
    }

    #[test]
    fn a_neighbour_goes_in_its_place() {
        let one = add_neighbour("a|b|c", "a|b|c", "x");
        assert_eq!(one, "a|b|c<x>");
        assert_eq!(add_neighbour(&one, "a|b|c", "d"), "a|b|c<d;x>");
    }
}
