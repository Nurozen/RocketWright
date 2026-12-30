//! The mesh file: one body's triangles, with the faces, edges and vertices a
//! person or an agent can pick on it.
//!
//! # Layout, version 1
//!
//! Everything is little-endian. `u32` and `f32` are 4 bytes, sections follow
//! each other with no gaps, and each starts on a multiple of 4, so a reader can
//! view the numbers in place. Lengths are millimetres in
//! the part's own frame.
//!
//! Header, 40 bytes:
//!
//! | Offset | Type | Field |
//! |---|---|---|
//! | 0 | 4 bytes | magic, ASCII `RWPM` |
//! | 4 | u32 | version, 1 |
//! | 8 | u32 | `V`, mesh vertices |
//! | 12 | u32 | `T`, triangles |
//! | 16 | u32 | `F`, faces |
//! | 20 | u32 | `E`, edges |
//! | 24 | u32 | `L`, points on all edge lines together |
//! | 28 | u32 | `N`, named vertices |
//! | 32 | u32 | `S`, bytes of text |
//! | 36 | u32 | size of the whole file in bytes |
//!
//! Sections, in this order:
//!
//! | Section | Size | One record |
//! |---|---|---|
//! | positions | 12 `V` | x, y, z: f32 |
//! | normals | 12 `V` | x, y, z: f32, unit length, pointing out of the solid |
//! | triangles | 12 `T` | three u32 mesh-vertex indices, each below `V`; counter-clockwise seen from outside |
//! | faces | 24 `F` | first triangle, triangle count, name offset, name length, label offset, label length: u32 |
//! | edges | 16 `E` | first point, point count, name offset, name length: u32 |
//! | edge points | 12 `L` | x, y, z: f32 |
//! | vertices | 20 `N` | x, y, z: f32, then name offset, name length: u32 |
//! | text | `S` | UTF-8 |
//!
//! So the file is `40 + 24 V + 12 T + 24 F + 16 E + 12 L + 20 N + S` bytes.
//!
//! A reader must refuse a file that breaks any of these:
//! - the magic and version match, and the size above equals both the header's
//!   last field and the number of bytes at hand;
//! - every coordinate is finite and every triangle index is below `V`;
//! - the faces split the triangles in order: the first starts at 0, each next
//!   one starts where the last ended, and the last ends at `T` (a face may have
//!   none). Triangle `t` belongs to the one face whose range holds it;
//! - the edges split the edge points the same way, each with at least 2 points;
//!   a closed edge repeats its first point at its end;
//! - every name and label lies inside the text section and is valid UTF-8 on
//!   its own. Offsets count bytes from the start of that section. Strings have
//!   no terminator and two of them may share bytes.
//!
//! A *name* is the lasting identity other features refer to; it is empty when
//! the kernel can give none, and such an entity can be seen but not referred
//! to. A *label* is the same face in words for a person ("top of Extrude 1").
//! Mesh vertices are not shared between faces, so each face keeps its own
//! normals; the named vertices are the corners of the solid, not mesh vertices.

use std::ops::Range;

pub const MAGIC: [u8; 4] = *b"RWPM";
pub const VERSION: u32 = 1;
const HEADER_BYTES: usize = 40;

/// A body's mesh in memory. [`MeshFile::encode`] and [`MeshFile::decode`] hold
/// it to the rules in the module documentation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MeshFile {
    pub positions: Vec<[f32; 3]>,
    /// One per position.
    pub normals: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub faces: Vec<Face>,
    pub edges: Vec<Edge>,
    pub vertices: Vec<Vertex>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Face {
    /// Its triangles, as indices into [`MeshFile::triangles`].
    pub triangles: Range<u32>,
    pub name: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    /// The polyline it is drawn as.
    pub points: Vec<[f32; 3]>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MeshError {
    #[error("not a RocketWright mesh file")]
    Magic,
    #[error("mesh file version {0}; this build reads version {VERSION}")]
    Version(u32),
    #[error("the mesh file should be {want} bytes and is {got}")]
    Size { want: u64, got: u64 },
    #[error("{table} {index}: {problem}")]
    Invalid {
        table: &'static str,
        index: usize,
        problem: &'static str,
    },
    #[error("the mesh is too large for the format")]
    TooLarge,
}

fn invalid(table: &'static str, index: usize, problem: &'static str) -> MeshError {
    MeshError::Invalid {
        table,
        index,
        problem,
    }
}

impl MeshFile {
    /// The file's bytes. The same mesh always gives the same bytes.
    pub fn encode(&self) -> Result<Vec<u8>, MeshError> {
        self.check()?;
        let mut text = Text::default();
        let mut out = Vec::new();
        out.extend(MAGIC);
        let edge_points = self.edges.iter().map(|e| e.points.len()).sum();
        for n in [
            VERSION,
            count(self.positions.len())?,
            count(self.triangles.len())?,
            count(self.faces.len())?,
            count(self.edges.len())?,
            count(edge_points)?,
            count(self.vertices.len())?,
            0, // text bytes and file size: known at the end
            0,
        ] {
            put(&mut out, [n]);
        }
        for p in self.positions.iter().chain(&self.normals) {
            put_point(&mut out, p);
        }
        for t in &self.triangles {
            put(&mut out, *t);
        }
        for f in &self.faces {
            put(&mut out, [f.triangles.start, f.triangles.len() as u32]);
            put(&mut out, text.add(&f.name)?);
            put(&mut out, text.add(&f.label)?);
        }
        let mut first = 0;
        for e in &self.edges {
            let n = count(e.points.len())?;
            put(&mut out, [first, n]);
            put(&mut out, text.add(&e.name)?);
            first += n;
        }
        for p in self.edges.iter().flat_map(|e| &e.points) {
            put_point(&mut out, p);
        }
        for v in &self.vertices {
            put_point(&mut out, &v.position);
            put(&mut out, text.add(&v.name)?);
        }
        out.extend(text.0.as_bytes());
        let size = count(out.len())?;
        out[32..36].copy_from_slice(&count(text.0.len())?.to_le_bytes());
        out[36..40].copy_from_slice(&size.to_le_bytes());
        Ok(out)
    }

    /// Reads a file, refusing one that breaks any rule of the format.
    pub fn decode(bytes: &[u8]) -> Result<MeshFile, MeshError> {
        if !bytes.starts_with(&MAGIC) {
            return Err(MeshError::Magic);
        }
        let got = bytes.len() as u64;
        if bytes.len() < HEADER_BYTES {
            return Err(MeshError::Size {
                want: HEADER_BYTES as u64,
                got,
            });
        }
        let (header, mut rest) = bytes.split_at(HEADER_BYTES);
        let [version, v, t, f, e, l, n, s, size] = words(&header[4..]);
        if version != VERSION {
            return Err(MeshError::Version(version));
        }
        let want = [(v, 24), (t, 12), (f, 24), (e, 16), (l, 12), (n, 20), (s, 1)]
            .iter()
            .fold(HEADER_BYTES as u64, |sum, (n, each)| {
                sum + u64::from(*n) * each
            });
        for got in [got, u64::from(size)] {
            if got != want {
                return Err(MeshError::Size { want, got });
            }
        }
        // The size matches, so every section below is inside `bytes`.
        let mut section = |n: u32, each: usize| {
            let (section, after) = rest.split_at(n as usize * each);
            rest = after;
            section
        };
        let positions = points(section(v, 12));
        let normals = points(section(v, 12));
        let triangles = section(t, 12)
            .as_chunks::<12>()
            .0
            .iter()
            .map(|r| words(r))
            .collect();
        let face_table = section(f, 24);
        let edge_table = section(e, 16);
        let line_points = points(section(l, 12));
        let vertex_table = section(n, 20);
        let text = section(s, 1);

        let mut faces = Vec::with_capacity(f as usize);
        for (i, r) in face_table.as_chunks::<24>().0.iter().enumerate() {
            let [first, n, name, name_len, label, label_len] = words(r);
            faces.push(Face {
                triangles: range(first, n, "face", i)?,
                name: string(text, name, name_len, "face", i)?,
                label: string(text, label, label_len, "face", i)?,
            });
        }
        let mut edges = Vec::with_capacity(e as usize);
        let mut next = 0;
        for (i, r) in edge_table.as_chunks::<16>().0.iter().enumerate() {
            let [first, n, name, name_len] = words(r);
            let run = range(first, n, "edge", i)?;
            if run.start != next || run.end > l {
                return Err(invalid("edge", i, "its points are out of order"));
            }
            next = run.end;
            edges.push(Edge {
                points: line_points[run.start as usize..run.end as usize].to_vec(),
                name: string(text, name, name_len, "edge", i)?,
            });
        }
        if next != l {
            return Err(invalid("edge", edges.len(), "points without an edge"));
        }
        let mut vertices = Vec::with_capacity(n as usize);
        for (i, r) in vertex_table.as_chunks::<20>().0.iter().enumerate() {
            let [name, name_len] = words(&r[12..]);
            vertices.push(Vertex {
                position: point(&r[..12]),
                name: string(text, name, name_len, "vertex", i)?,
            });
        }
        let mesh = MeshFile {
            positions,
            normals,
            triangles,
            faces,
            edges,
            vertices,
        };
        mesh.check()?;
        Ok(mesh)
    }

    /// The rules that hold for a mesh in memory as well as in a file.
    fn check(&self) -> Result<(), MeshError> {
        if self.normals.len() != self.positions.len() {
            let at = self.normals.len().min(self.positions.len());
            return Err(invalid("normal", at, "not one per position"));
        }
        finite("position", &self.positions)?;
        finite("normal", &self.normals)?;
        let limit = self.positions.len();
        for (i, t) in self.triangles.iter().enumerate() {
            if t.iter().any(|&v| v as usize >= limit) {
                return Err(invalid("triangle", i, "names a vertex that does not exist"));
            }
        }
        let mut next = 0;
        for (i, f) in self.faces.iter().enumerate() {
            if f.triangles.start != next || f.triangles.end < next {
                return Err(invalid("face", i, "its triangles are out of order"));
            }
            next = f.triangles.end;
        }
        if next as usize != self.triangles.len() {
            let last = self.faces.len();
            return Err(invalid(
                "face",
                last,
                "the faces do not cover the triangles",
            ));
        }
        for (i, e) in self.edges.iter().enumerate() {
            if e.points.len() < 2 {
                return Err(invalid("edge", i, "has fewer than 2 points"));
            }
            finite("edge", &e.points)?;
        }
        for (i, v) in self.vertices.iter().enumerate() {
            if !v.position.iter().all(|c| c.is_finite()) {
                return Err(invalid("vertex", i, "a coordinate is not finite"));
            }
        }
        Ok(())
    }
}

fn finite(table: &'static str, points: &[[f32; 3]]) -> Result<(), MeshError> {
    match points.iter().position(|p| !p.iter().all(|c| c.is_finite())) {
        Some(i) => Err(invalid(table, i, "a coordinate is not finite")),
        None => Ok(()),
    }
}

// ---- writing ------------------------------------------------------------------

fn count(n: usize) -> Result<u32, MeshError> {
    u32::try_from(n).map_err(|_| MeshError::TooLarge)
}

fn put<const N: usize>(out: &mut Vec<u8>, words: [u32; N]) {
    out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
}

fn put_point(out: &mut Vec<u8>, p: &[f32; 3]) {
    out.extend(p.iter().flat_map(|c| c.to_le_bytes()));
}

#[derive(Default)]
struct Text(String);

impl Text {
    /// Appends `s`; its offset and length.
    fn add(&mut self, s: &str) -> Result<[u32; 2], MeshError> {
        let at = count(self.0.len())?;
        self.0.push_str(s);
        Ok([at, count(s.len())?])
    }
}

// ---- reading ------------------------------------------------------------------

/// The first `N` words of `bytes`, which must hold that many.
fn words<const N: usize>(bytes: &[u8]) -> [u32; N] {
    std::array::from_fn(|i| u32::from_le_bytes(std::array::from_fn(|b| bytes[4 * i + b])))
}

fn point(bytes: &[u8]) -> [f32; 3] {
    words(bytes).map(f32::from_bits)
}

fn points(bytes: &[u8]) -> Vec<[f32; 3]> {
    bytes.as_chunks::<12>().0.iter().map(|r| point(r)).collect()
}

fn range(first: u32, n: u32, table: &'static str, i: usize) -> Result<Range<u32>, MeshError> {
    match first.checked_add(n) {
        Some(end) => Ok(first..end),
        None => Err(invalid(table, i, "its range overflows")),
    }
}

fn string(
    text: &[u8],
    at: u32,
    len: u32,
    table: &'static str,
    i: usize,
) -> Result<String, MeshError> {
    let end = u64::from(at) + u64::from(len);
    if end > text.len() as u64 {
        return Err(invalid(table, i, "its text is outside the text section"));
    }
    match std::str::from_utf8(&text[at as usize..end as usize]) {
        Ok(s) => Ok(s.to_string()),
        Err(_) => Err(invalid(table, i, "its text is not UTF-8")),
    }
}
