//! Binary STL (R5.1): millimetres, one solid per file, an 80-byte header
//! naming RocketWright, the part and "mm".
//!
//! STL positions are f32, so the writer rounds to f32 first, merges vertices
//! that become identical, drops triangles that lose a corner that way,
//! repairs what else that rounding broke when it broke something (two
//! features closer than an f32 step; see `repair`), and runs RocketWright's
//! check again on exactly what it is about to write (R4.8). A
//! solid that fails then is an error, not a file. Normals are computed from
//! the f64 positions.
//!
//! The file is the header, a little-endian `u32` triangle count, then one
//! 50-byte record per triangle: the unit normal and the three corners as
//! little-endian f32, and a zero attribute count. Triangles keep the order
//! and the winding the solid has, so the same solid gives the same bytes on
//! every run and target.

use rw_geom::det;

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::MeshSolid;
use crate::mesh::check::{check_closed, flip_flat_triangles, twin_triangles};
use crate::write::MeshFile;

/// Length of the STL header, bytes.
pub const HEADER_LEN: usize = 80;

/// Length of one triangle record, bytes: a normal and three corners of three
/// f32 each, then a `u16` attribute count.
pub const TRIANGLE_LEN: usize = 50;

/// What every header starts with. It must not start with `solid`, which is
/// how a reader tells a text STL from a binary one.
const HEADER_PREFIX: &str = "RocketWright STL ";

/// What every header ends with, before the zero padding: the unit, which
/// the format has no field for.
const HEADER_SUFFIX: &str = " (mm)";

/// The solid as a binary STL named `name` in its header (the solid's name,
/// `fins-2` or `body-merged`).
///
/// The positions are rounded to f32, vertices that land on the same f32
/// position are merged, and a triangle that then has two corners at one
/// position is dropped. Should that leave the mesh failing the check, twin
/// triangles are dropped and flat ones flipped away (`repair`). What is
/// left is checked as a closed solid ([`check_closed`]) before any byte is
/// produced; a failure is a [`SolidErrorKind::CheckFailed`] with no
/// component set, for the caller to name.
/// cite: n/a file format encoding (binary STL), no physics
pub fn stl(solid: &MeshSolid, name: &str) -> Result<MeshFile, SolidError> {
    let rounded: Vec<[f32; 3]> = solid.positions.iter().map(|p| p.map(to_f32)).collect();
    let merged = merged_indexes(&rounded);

    // Each kept triangle twice: as it will be written (merged indexes into
    // `rounded`) and as the solid has it (for the f64 normal).
    let mut written: Vec<[u32; 3]> = Vec::with_capacity(solid.triangles.len());
    let mut given: Vec<[u32; 3]> = Vec::with_capacity(solid.triangles.len());
    for (t, tri) in solid.triangles.iter().enumerate() {
        let mut m = [0u32; 3];
        for (slot, index) in m.iter_mut().zip(tri) {
            let Some(to) = merged.get(*index as usize) else {
                return Err(failed(format!(
                    "triangle {t} names a vertex the mesh does not have"
                )));
            };
            *slot = *to;
        }
        if m[0] != m[1] && m[1] != m[2] && m[0] != m[2] {
            written.push(m);
            given.push(*tri);
        }
    }

    let wide: Vec<[f64; 3]> = rounded.iter().map(|p| p.map(f64::from)).collect();
    if check_closed(&wide, &written).is_err() {
        repair(&wide, &mut written, &mut given);
    }
    check_closed(&wide, &written).map_err(|e| {
        failed(format!(
            "once rounded to the 32-bit positions an STL file holds, {}",
            e.message
        ))
    })?;
    let Ok(count) = u32::try_from(written.len()) else {
        return Err(failed("the mesh has more triangles than an STL file holds"));
    };

    let mut bytes = Vec::with_capacity(HEADER_LEN + 4 + written.len() * TRIANGLE_LEN);
    bytes.extend_from_slice(&header(name));
    bytes.extend_from_slice(&count.to_le_bytes());
    for (as_written, as_given) in written.iter().zip(&given) {
        let exact = as_given.map(|i| solid.positions[i as usize]);
        for v in unit_normal(exact) {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        for i in as_written {
            for v in rounded[*i as usize] {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&0u16.to_le_bytes());
    }
    Ok(MeshFile {
        bytes,
        triangles: count,
    })
}

/// What rounding did to a mesh that the f64 check passed, undone where it
/// can be without moving the surface. Two corners a hair apart that became
/// one can leave a twin pair, the same three corners once each way round: a
/// skin of no thickness, dropped ([`twin_triangles`]). A corner that landed
/// on an edge it was just off leaves a triangle of no area, flipped away
/// with its neighbour ([`flip_flat_triangles`]); a rewritten triangle takes
/// its normal from the f64 positions of its (merged) corners. A mesh that
/// rounding left closed is never touched, so its bytes are what they were.
fn repair(wide: &[[f64; 3]], written: &mut Vec<[u32; 3]>, given: &mut Vec<[u32; 3]>) {
    let twins = twin_triangles(written);
    if !twins.is_empty() {
        let mut drop = twins.into_iter().peekable();
        let mut keep = Vec::with_capacity(written.len());
        for t in 0..written.len() {
            if drop.peek() == Some(&t) {
                drop.next();
            } else {
                keep.push(t);
            }
        }
        *written = keep.iter().map(|t| written[*t]).collect();
        *given = keep.iter().map(|t| given[*t]).collect();
    }
    for t in flip_flat_triangles(wide, written) {
        given[t] = written[t];
    }
}

/// The header for a part called `name`: `RocketWright STL <name> (mm)`,
/// padded with zero bytes. A name too long for the 80 bytes is cut so that
/// the unit still fits, and a character outside printable ASCII is written
/// as `_`.
fn header(name: &str) -> [u8; HEADER_LEN] {
    let room = HEADER_LEN - HEADER_PREFIX.len() - HEADER_SUFFIX.len();
    let name = name.chars().take(room).map(|c| match u8::try_from(c) {
        Ok(b) if b.is_ascii_graphic() || b == b' ' => b,
        _ => b'_',
    });
    let text = HEADER_PREFIX
        .bytes()
        .chain(name)
        .chain(HEADER_SUFFIX.bytes());
    let mut out = [0u8; HEADER_LEN];
    for (slot, b) in out.iter_mut().zip(text) {
        *slot = b;
    }
    out
}

/// `v` as the nearest f32 (ties to even, as IEEE 754 rounds), with negative
/// zero written as zero so that one position has one bit pattern.
fn to_f32(v: f64) -> f32 {
    let r = v as f32;
    if r == 0.0 { 0.0 } else { r }
}

/// For each vertex, the lowest index of a vertex at the same f32 position.
/// Sorting (not hashing) keeps the order of work the same on every run and
/// target.
fn merged_indexes(rounded: &[[f32; 3]]) -> Vec<u32> {
    let key = |i: u32| rounded[i as usize].map(f32::to_bits);
    let count = u32::try_from(rounded.len()).unwrap_or(u32::MAX);
    let mut order: Vec<u32> = (0..count).collect();
    // By position, then by index: the first of each run is the lowest index.
    order.sort_unstable_by_key(|i| (key(*i), *i));
    let mut merged = vec![0u32; order.len()];
    let mut first = 0u32;
    for (at, i) in order.iter().enumerate() {
        if at == 0 || key(order[at - 1]) != key(*i) {
            first = *i;
        }
        merged[*i as usize] = first;
    }
    merged
}

/// The unit normal of a triangle from its f64 corners, counter-clockwise
/// seen from outside. A triangle with no area in f64 gets a zero normal,
/// which readers take as "work it out from the corners".
fn unit_normal([a, b, c]: [[f64; 3]; 3]) -> [f32; 3] {
    let (u, v) = (sub(b, a), sub(c, a));
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = det::sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]);
    if len > 0.0 && len.is_finite() {
        n.map(|x| to_f32(x / len))
    } else {
        [0.0; 3]
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn failed(message: impl Into<String>) -> SolidError {
    SolidError::new(SolidErrorKind::CheckFailed, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::check::{bounds, part_count, signed_volume, surface_area};
    use crate::mesh::{MeshOptions, evaluate};
    use crate::tree::{Contour2, Node, Op, Seg2};

    /// A mesh as an evaluated solid, measured but not checked.
    fn solid(positions: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> MeshSolid {
        MeshSolid {
            volume: signed_volume(&positions, &triangles),
            area: surface_area(&positions, &triangles),
            bbox: bounds(&positions).unwrap(),
            parts: part_count(&positions, &triangles).unwrap_or(0),
            positions,
            triangles,
        }
    }

    /// A 2 x 3 x 4 box with a corner at `(1, 1, 1) + at`, outward winding.
    fn cuboid(at: [f64; 3]) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        let mut positions = Vec::new();
        for z in [1.0, 5.0] {
            for y in [1.0, 4.0] {
                for x in [1.0, 3.0] {
                    positions.push([x + at[0], y + at[1], z + at[2]]);
                }
            }
        }
        let triangles = vec![
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
        ];
        (positions, triangles)
    }

    /// A tetrahedron near x = 1000, where neighbouring f32 values are 6e-5
    /// apart and none of these coordinates is one of them.
    fn far_tetrahedron() -> MeshSolid {
        let positions = vec![
            [1000.00001, 0.3, 0.1],
            [1001.00002, 0.1, 0.2],
            [1000.30003, 1.1, 0.3],
            [1000.40004, 0.4, 1.2],
        ];
        let triangles = vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]];
        let s = solid(positions, triangles);
        assert!(s.volume > 0.0, "the test's tetrahedron is inside out");
        s
    }

    struct Record {
        normal: [f32; 3],
        corners: [[f32; 3]; 3],
        attribute: u16,
    }

    fn f32_at(bytes: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    fn vec3_at(bytes: &[u8], at: usize) -> [f32; 3] {
        [0, 4, 8].map(|o| f32_at(bytes, at + o))
    }

    fn count_field(bytes: &[u8]) -> u32 {
        u32::from_le_bytes(bytes[HEADER_LEN..HEADER_LEN + 4].try_into().unwrap())
    }

    /// The triangle records of a file, with the whole layout asserted.
    fn records(bytes: &[u8]) -> Vec<Record> {
        let body = &bytes[HEADER_LEN + 4..];
        assert_eq!(body.len() % TRIANGLE_LEN, 0);
        assert_eq!(body.len() / TRIANGLE_LEN, count_field(bytes) as usize);
        body.chunks_exact(TRIANGLE_LEN)
            .map(|r| Record {
                normal: vec3_at(r, 0),
                corners: [12, 24, 36].map(|o| vec3_at(r, o)),
                attribute: u16::from_le_bytes([r[48], r[49]]),
            })
            .collect()
    }

    /// The file as a reader sees it: corners at one f32 position are one
    /// vertex.
    fn welded(records: &[Record]) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
        let mut seen: Vec<[u32; 3]> = Vec::new();
        let mut positions = Vec::new();
        let mut triangles = Vec::new();
        for r in records {
            triangles.push(r.corners.map(|c| {
                let key = c.map(f32::to_bits);
                let at = seen.iter().position(|k| *k == key).unwrap_or_else(|| {
                    seen.push(key);
                    positions.push(c.map(f64::from));
                    seen.len() - 1
                });
                u32::try_from(at).unwrap()
            }));
        }
        (positions, triangles)
    }

    fn header_text(bytes: &[u8]) -> String {
        let header = &bytes[..HEADER_LEN];
        let end = header.iter().position(|b| *b == 0).unwrap_or(HEADER_LEN);
        assert!(header[end..].iter().all(|b| *b == 0), "padding is zeros");
        String::from_utf8(header[..end].to_vec()).unwrap()
    }

    #[test]
    fn stl_header_names_part_and_mm() {
        let (p, t) = cuboid([0.0; 3]);
        let s = solid(p, t);
        let file = stl(&s, "fins-2").unwrap();
        assert_eq!(header_text(&file.bytes), "RocketWright STL fins-2 (mm)");
        assert_eq!(file.bytes.len(), HEADER_LEN + 4 + 12 * TRIANGLE_LEN);

        // A reader takes a file that starts with `solid` for a text STL.
        let file = stl(&s, "solid").unwrap();
        assert!(!file.bytes.starts_with(b"solid"));
        assert_eq!(header_text(&file.bytes), "RocketWright STL solid (mm)");

        // A long name is cut; the product name and the unit stay, and the
        // header is still 80 bytes before the count.
        let long = "x".repeat(200);
        let file = stl(&s, &long).unwrap();
        let text = header_text(&file.bytes);
        assert_eq!(text.len(), HEADER_LEN);
        assert!(text.starts_with("RocketWright STL xxx"), "{text}");
        assert!(text.ends_with("xxx (mm)"), "{text}");
        assert_eq!(count_field(&file.bytes), 12);

        // The header is ASCII whatever the name holds.
        let file = stl(&s, "a\u{e9}\u{1f680}\tb\0c").unwrap();
        assert_eq!(header_text(&file.bytes), "RocketWright STL a___b_c (mm)");
        assert_eq!(
            header_text(&stl(&s, "").unwrap().bytes),
            "RocketWright STL  (mm)"
        );
    }

    #[test]
    fn stl_count_field_matches_triangles() {
        let (p, t) = cuboid([0.0; 3]);
        let file = stl(&solid(p.clone(), t.clone()), "box").unwrap();
        assert_eq!(file.triangles, 12);
        assert_eq!(count_field(&file.bytes), 12);
        assert_eq!(records(&file.bytes).len(), 12);

        // Split the edge from vertex 0 to vertex 1 a nanometre short of
        // vertex 1: fourteen triangles in f64. In f32 the new vertex is
        // vertex 1, two triangles lose their area and are dropped, and the
        // file holds the twelve of the plain box.
        let (mut p2, mut t2) = (p, t);
        p2.push([3.0 - 1.0e-9, 1.0, 1.0]);
        let mid = 8;
        t2.retain(|tri| *tri != [0, 3, 1] && *tri != [0, 1, 5]);
        t2.extend([[0, 3, mid], [mid, 3, 1], [0, mid, 5], [mid, 1, 5]]);
        let split = solid(p2, t2);
        check_closed(&split.positions, &split.triangles).unwrap();
        assert_eq!(split.triangles.len(), 14);
        let file = stl(&split, "box").unwrap();
        assert_eq!(file.triangles, 12);
        assert_eq!(count_field(&file.bytes), 12);
        assert_eq!(file.bytes.len(), HEADER_LEN + 4 + 12 * TRIANGLE_LEN);
        let (wp, wt) = welded(&records(&file.bytes));
        check_closed(&wp, &wt).unwrap();
        assert_eq!(wp.len(), 8);
        assert_eq!(signed_volume(&wp, &wt), 24.0);
    }

    #[test]
    fn stl_normals_come_from_f64() {
        let s = far_tetrahedron();
        let file = stl(&s, "tetra").unwrap();
        let records = records(&file.bytes);
        assert_eq!(records.len(), 4);
        let mut moved_by_rounding = 0;
        for (r, tri) in records.iter().zip(&s.triangles) {
            // The corners are the f32 nearest the f64 positions.
            let exact = tri.map(|i| s.positions[i as usize]);
            assert_eq!(r.corners, exact.map(|p| p.map(|v| v as f32)));
            // The normal is that of the f64 triangle, to the last f32 bit.
            assert_eq!(r.normal, unit_normal(exact));
            let len = r.normal.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
            assert!((len - 1.0).abs() < 1e-6, "{len}");
            // A normal worked out from the file's own corners is another
            // number: the writer did not take that shortcut.
            let from_file = unit_normal(r.corners.map(|c| c.map(f64::from)));
            if from_file != r.normal {
                moved_by_rounding += 1;
            }
            assert_eq!(r.attribute, 0);
        }
        assert!(
            moved_by_rounding > 0,
            "rounding moved no normal: the test cannot tell the two apart"
        );
    }

    #[test]
    fn stl_normals_point_out_of_a_box() {
        let (p, t) = cuboid([0.0; 3]);
        let file = stl(&solid(p, t), "box").unwrap();
        let normals: Vec<[f32; 3]> = records(&file.bytes).iter().map(|r| r.normal).collect();
        let want: [[f32; 3]; 6] = [
            [0.0, 0.0, -1.0],
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
        ];
        for (pair, face) in normals.chunks_exact(2).zip(want) {
            assert_eq!(pair, [face, face]);
        }
        // Zero is written as zero, never as negative zero.
        let zero = 0.0_f32.to_bits();
        for n in normals.iter().flatten().filter(|v| **v == 0.0) {
            assert_eq!(n.to_bits(), zero);
        }
    }

    #[test]
    fn stl_negative_zero_is_written_as_zero() {
        let (mut p, t) = cuboid([-1.0, -1.0, -1.0]);
        for v in p.iter_mut().flatten().filter(|v| **v == 0.0) {
            *v = -0.0;
        }
        // One corner keeps a positive zero, so the same position comes in
        // with two bit patterns across triangles.
        p[0] = [0.0, -0.0, 0.0];
        let file = stl(&solid(p, t), "box").unwrap();
        for r in records(&file.bytes) {
            for v in r.corners.iter().flatten().filter(|v| **v == 0.0) {
                assert_eq!(v.to_bits(), 0.0_f32.to_bits());
            }
        }
        let (wp, wt) = welded(&records(&file.bytes));
        assert_eq!(wp.len(), 8);
        check_closed(&wp, &wt).unwrap();
    }

    #[test]
    fn stl_rounding_that_breaks_the_solid_is_an_error() {
        // A plate a hundredth of a micrometre thick at z = 1000: closed in
        // f64, and flat once its two faces round to the same f32.
        let (mut p, t) = cuboid([0.0; 3]);
        for v in &mut p {
            v[2] = if v[2] == 1.0 { 1000.0 } else { 1000.00000001 };
        }
        let plate = solid(p, t);
        check_closed(&plate.positions, &plate.triangles).unwrap();
        let e = stl(&plate, "plate").unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
        assert!(e.message.contains("32-bit positions"), "{}", e.message);
        assert!(e.component.is_none() && e.node.is_none());

        // A position past the largest f32 is not a number an STL can hold.
        let (mut p, t) = cuboid([0.0; 3]);
        for v in &mut p {
            if v[0] == 3.0 {
                v[0] = 1.0e39;
            }
        }
        let e = stl(&solid(p, t), "huge").unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
        assert!(e.message.contains("not finite"), "{}", e.message);
    }

    #[test]
    fn stl_refuses_a_mesh_that_is_not_a_solid() {
        let (p, t) = cuboid([0.0; 3]);
        // Open: one triangle missing.
        let e = stl(&solid(p.clone(), t[..11].to_vec()), "open").unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
        assert!(e.message.contains("not closed"), "{}", e.message);
        // Inside out.
        let flipped = t.iter().map(|[a, b, c]| [*a, *c, *b]).collect();
        let e = stl(&solid(p.clone(), flipped), "flipped").unwrap_err();
        assert!(e.message.contains("inside out"), "{}", e.message);
        // An index past the positions.
        let mut bad = t.clone();
        bad[4] = [0, 1, 80];
        let e = stl(&solid(p.clone(), bad), "bad").unwrap_err();
        assert_eq!(e.kind, SolidErrorKind::CheckFailed);
        assert!(e.message.contains("triangle 4 names a vertex"));
        // Nothing at all.
        let mut empty = solid(p, t);
        empty.triangles.clear();
        let e = stl(&empty, "empty").unwrap_err();
        assert!(e.message.contains("no triangles"), "{}", e.message);
    }

    #[test]
    fn stl_of_an_evaluated_tube_reads_back_closed() {
        // The 98 x 94 mm tube, 40 mm long, through the real backend.
        let tube = Node::new(
            "body",
            Some("body"),
            Op::Revolve {
                profile: Contour2::Path {
                    start: [0.0, 47.0],
                    segs: vec![
                        Seg2::Line { to: [40.0, 47.0] },
                        Seg2::Line { to: [40.0, 49.0] },
                        Seg2::Line { to: [0.0, 49.0] },
                        Seg2::Line { to: [0.0, 47.0] },
                    ],
                },
            },
        );
        let opts = MeshOptions {
            tolerance_mm: 0.01,
            segments: 156,
        };
        let s = evaluate(&tube, &opts).unwrap();
        let file = stl(&s, "body").unwrap();
        // Nothing merges at this size: every triangle is written, in order.
        assert_eq!(file.triangles as usize, s.triangles.len());
        let records = records(&file.bytes);
        for (r, tri) in records.iter().zip(&s.triangles) {
            assert_eq!(
                r.corners,
                tri.map(|i| s.positions[i as usize].map(|v| v as f32))
            );
        }
        let (wp, wt) = welded(&records);
        check_closed(&wp, &wt).unwrap();
        assert_eq!(part_count(&wp, &wt).unwrap(), 1);
        assert_eq!(wp.len(), s.positions.len());
        // f32 moves the volume by parts in ten million, no more.
        let volume = signed_volume(&wp, &wt);
        assert!((volume - s.volume).abs() < 1e-6 * s.volume, "{volume}");
        // The same solid gives the same bytes.
        assert_eq!(stl(&s, "body").unwrap(), file);
    }
}
