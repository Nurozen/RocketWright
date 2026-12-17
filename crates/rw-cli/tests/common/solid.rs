//! Reading exported part files back for the rw-cli tests: binary STL and
//! the 3MF model part, welded the way a slicer welds them, then held to
//! R4.8. Included by the tests that sweep part exports
//! (`#[path = "common/solid.rs"] mod solid;`), not by every test binary.
//!
//! `crates/rw-project/src/interop.rs`'s `validate_stl` accepts open seams,
//! so it is not reused here (plan step 4.1).
#![allow(dead_code, clippy::disallowed_methods, clippy::disallowed_types)]

use std::collections::{BTreeMap, HashMap};

/// A welded triangle mesh: positions in millimetres, triangles as indices.
#[derive(Debug, Clone, Default)]
pub struct Welded {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

/// What a closed mesh measures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measured {
    /// Signed volume, mm^3.
    pub volume: f64,
    /// Surface area, mm^2.
    pub area: f64,
    /// Connected parts: shells (by shared vertices) that enclose positive
    /// volume. A sealed cavity is a shell of negative volume inside one and
    /// does not count (deviation 4: parts count solids, not shells).
    pub parts: usize,
    /// Every shell, cavities included.
    pub shells: usize,
    pub triangles: usize,
}

/// The triangles of a binary STL, each as three f32 corners, after checking
/// the length the count in bytes 80..84 implies.
pub fn stl_triangles(bytes: &[u8]) -> Result<Vec<[[f32; 3]; 3]>, String> {
    if bytes.len() < 84 {
        return Err(format!(
            "{} bytes is shorter than an STL header",
            bytes.len()
        ));
    }
    let n = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    if bytes.len() != 84 + 50 * n {
        return Err(format!(
            "{} triangles need {} bytes, the file has {}",
            n,
            84 + 50 * n,
            bytes.len()
        ));
    }
    let f = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    Ok((0..n)
        .map(|t| {
            let base = 84 + 50 * t + 12;
            [0, 1, 2].map(|k| [0, 1, 2].map(|a| f(base + 12 * k + 4 * a)))
        })
        .collect())
}

/// Welds an STL's corners: corners with the same f32 bits are one vertex.
/// Nothing is dropped, so a triangle the weld makes degenerate is still
/// there for [`check_closed`] to reject.
pub fn weld_stl(triangles: &[[[f32; 3]; 3]]) -> Welded {
    let mut index: HashMap<[u32; 3], u32> = HashMap::new();
    let mut out = Welded::default();
    for t in triangles {
        let tri = t.map(|p| {
            let key = p.map(|c| {
                // -0 and +0 are one position.
                if c == 0.0 { 0 } else { c.to_bits() }
            });
            *index.entry(key).or_insert_with(|| {
                out.positions.push(p.map(f64::from));
                (out.positions.len() - 1) as u32
            })
        });
        out.triangles.push(tri);
    }
    out
}

/// One object of a 3MF model part, as written (indices into its own list).
#[derive(Debug, Clone)]
pub struct ThreeMfObject {
    pub name: String,
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let at = tag.find(&key)? + key.len();
    let end = tag[at..].find('"')?;
    Some(&tag[at..at + end])
}

/// The objects of a 3MF model part (`3D/3dmodel.model`), in file order,
/// after checking the model is in millimetres. A small reader for the
/// product's own writer: one `<mesh>` per object, one tag per line or not.
pub fn threemf_objects(model_xml: &str) -> Result<Vec<ThreeMfObject>, String> {
    let head = model_xml
        .find("<model ")
        .map(|at| &model_xml[at..at + model_xml[at..].find('>').unwrap_or(0)])
        .ok_or("no <model> element")?;
    if attr(head, "unit") != Some("millimeter") {
        return Err(format!("the model is not in millimetres: {head}"));
    }
    let mut out = Vec::new();
    let mut rest = model_xml;
    while let Some(at) = rest.find("<object ") {
        let body_end = rest[at..]
            .find("</object>")
            .ok_or("an <object> is not closed")?;
        let body = &rest[at..at + body_end];
        let open = &body[..body.find('>').ok_or("bad <object> tag")?];
        let name = attr(open, "name").unwrap_or_default().to_string();
        let mut vertices = Vec::new();
        let mut triangles = Vec::new();
        for tag in body.split('<').skip(1) {
            if let Some(t) = tag.strip_prefix("vertex ") {
                let c = |k: &str| -> Result<f64, String> {
                    attr(&format!(" {t}"), k)
                        .ok_or(format!("vertex without {k}"))?
                        .parse::<f64>()
                        .map_err(|e| format!("vertex {k}: {e}"))
                };
                vertices.push([c("x")?, c("y")?, c("z")?]);
            } else if let Some(t) = tag.strip_prefix("triangle ") {
                let c = |k: &str| -> Result<u32, String> {
                    attr(&format!(" {t}"), k)
                        .ok_or(format!("triangle without {k}"))?
                        .parse::<u32>()
                        .map_err(|e| format!("triangle {k}: {e}"))
                };
                triangles.push([c("v1")?, c("v2")?, c("v3")?]);
            }
        }
        out.push(ThreeMfObject {
            name,
            vertices,
            triangles,
        });
        rest = &rest[at + body_end..];
    }
    Ok(out)
}

/// Welds a 3MF object: vertices at one position are one vertex, as a slicer
/// reads them.
pub fn weld_object(o: &ThreeMfObject) -> Result<Welded, String> {
    let mut index: HashMap<[u64; 3], u32> = HashMap::new();
    let mut remap = Vec::with_capacity(o.vertices.len());
    let mut out = Welded::default();
    for p in &o.vertices {
        let key = p.map(|c| if c == 0.0 { 0 } else { c.to_bits() });
        let k = *index.entry(key).or_insert_with(|| {
            out.positions.push(*p);
            (out.positions.len() - 1) as u32
        });
        remap.push(k);
    }
    for t in &o.triangles {
        let mut tri = [0; 3];
        for (slot, &v) in tri.iter_mut().zip(t) {
            *slot = *remap
                .get(v as usize)
                .ok_or(format!("triangle index {v} past {} vertices", remap.len()))?;
        }
        out.triangles.push(tri);
    }
    Ok(out)
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn find(parent: &mut [u32], mut v: u32) -> u32 {
    while parent[v as usize] != v {
        parent[v as usize] = parent[parent[v as usize] as usize];
        v = parent[v as usize];
    }
    v
}

/// R4.8 on a welded mesh: no triangle with a repeated index or zero area,
/// each directed edge once and its reverse once, positive signed volume.
/// Returns its volume, area and connected parts.
pub fn check_closed(m: &Welded) -> Result<Measured, String> {
    if m.triangles.is_empty() {
        return Err("no triangles".into());
    }
    let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    let (mut volume, mut area) = (0.0, 0.0);
    for (k, t) in m.triangles.iter().enumerate() {
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            return Err(format!("triangle {k} repeats a vertex: {t:?}"));
        }
        let [a, b, c] = t.map(|v| m.positions[v as usize]);
        let n = cross(sub(b, a), sub(c, a));
        let twice = dot(n, n).sqrt();
        if twice == 0.0 {
            return Err(format!("triangle {k} has zero area: {a:?} {b:?} {c:?}"));
        }
        area += 0.5 * twice;
        volume += dot(a, cross(b, c)) / 6.0;
        for (p, q) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *edges.entry((p, q)).or_insert(0) += 1;
        }
    }
    for (&(p, q), &n) in &edges {
        if n != 1 {
            return Err(format!("directed edge {p}->{q} appears {n} times"));
        }
        if edges.get(&(q, p)) != Some(&1) {
            return Err(format!(
                "edge {p}->{q} has no single reverse (an open seam)"
            ));
        }
    }
    if volume <= 0.0 {
        return Err(format!("signed volume {volume} is not positive"));
    }
    let mut parent: Vec<u32> = (0..m.positions.len() as u32).collect();
    for t in &m.triangles {
        for &v in &t[1..] {
            let (a, b) = (find(&mut parent, t[0]), find(&mut parent, v));
            if a != b {
                parent[a as usize] = b;
            }
        }
    }
    let mut shell_volume: BTreeMap<u32, f64> = BTreeMap::new();
    for t in &m.triangles {
        let [a, b, c] = t.map(|v| m.positions[v as usize]);
        *shell_volume.entry(find(&mut parent, t[0])).or_insert(0.0) += dot(a, cross(b, c)) / 6.0;
    }
    Ok(Measured {
        volume,
        area,
        parts: shell_volume.values().filter(|&&v| v > 0.0).count(),
        shells: shell_volume.len(),
        triangles: m.triangles.len(),
    })
}

/// Reads a binary STL back, welds it and checks it (R4.8).
pub fn read_stl(bytes: &[u8]) -> Result<Measured, String> {
    check_closed(&weld_stl(&stl_triangles(bytes)?))
}

/// Reads a 3MF file back: each object welded and checked (R4.8), in order,
/// with its name.
pub fn read_3mf(bytes: &[u8]) -> Result<Vec<(String, Measured)>, String> {
    let package = rw_project::container::read_container(bytes)?;
    let model = package
        .files
        .get("3D/3dmodel.model")
        .ok_or("no 3D/3dmodel.model part")?;
    let text = std::str::from_utf8(model).map_err(|e| format!("model part: {e}"))?;
    threemf_objects(text)?
        .iter()
        .map(|o| {
            let m = check_closed(&weld_object(o)?).map_err(|e| format!("{}: {e}", o.name))?;
            Ok((o.name.clone(), m))
        })
        .collect()
}

/// sha256 as lower-case hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube, welded, with `flip` reversing one triangle.
    fn cube(flip: bool) -> Welded {
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ];
        let mut triangles = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        if flip {
            triangles[0] = [0, 1, 2];
        }
        Welded {
            positions,
            triangles,
        }
    }

    #[test]
    fn the_reader_check_accepts_a_cube_and_rejects_a_flipped_face() {
        let m = check_closed(&cube(false)).unwrap();
        assert!((m.volume - 1.0).abs() < 1e-12);
        assert!((m.area - 6.0).abs() < 1e-12);
        assert_eq!(m.parts, 1);
        assert!(check_closed(&cube(true)).is_err());
        let mut open = cube(false);
        open.triangles.pop();
        assert!(check_closed(&open).unwrap_err().contains("reverse"));
    }
}
