//! The mesh file (`rw_part::mesh`): the byte fixture other decoders are
//! written against, and what a reader must refuse.
//!
//! `tests/mesh/wedge.rwmesh` is [`wedge`] encoded. Accept a format change with
//! `RW_BLESS=1 cargo test -p rw-part --test mesh`.
#![allow(clippy::disallowed_methods)]

use rw_part::mesh::{Edge, Face, MeshError, MeshFile, Vertex};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mesh/wedge.rwmesh");

/// Two faces of a wedge meeting at an edge: a square of two triangles and a
/// triangle, with a named, an unnamed and a non-ASCII entity.
fn wedge() -> MeshFile {
    let up = [0.0, 0.0, 1.0];
    let front = [0.0, -1.0, 0.0];
    MeshFile {
        positions: vec![
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 0.0, -2.5],
        ],
        normals: vec![up, up, up, up, front, front, front],
        triangles: vec![[0, 1, 2], [0, 2, 3], [5, 4, 6]],
        faces: vec![
            Face {
                triangles: 0..2,
                name: "f1/end".into(),
                label: "top of Extrude 1".into(),
            },
            Face {
                triangles: 2..3,
                name: "f1/side/c1".into(),
                label: "side of Extrude 1, \u{d8}10".into(),
            },
        ],
        edges: vec![
            Edge {
                points: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
                name: "f1/end|f1/side/c1".into(),
            },
            Edge {
                points: vec![[10.0, 0.0, 0.0], [10.0, 5.0, 0.125], [10.0, 10.0, 0.0]],
                name: String::new(),
            },
        ],
        vertices: vec![Vertex {
            position: [10.0, 0.0, 0.0],
            name: "f1/v1".into(),
        }],
    }
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn with_u32(at: usize, value: u32) -> Vec<u8> {
    let mut b = wedge().encode().unwrap();
    b[at..at + 4].copy_from_slice(&value.to_le_bytes());
    b
}

// Section starts in the wedge file, from the documented sizes.
const POSITIONS: usize = 40;
const TRIANGLES: usize = POSITIONS + 24 * 7;
const FACES: usize = TRIANGLES + 12 * 3;
const EDGES: usize = FACES + 24 * 2;
const EDGE_POINTS: usize = EDGES + 16 * 2;
const VERTICES: usize = EDGE_POINTS + 12 * 5;
const TEXT: usize = VERTICES + 20;

#[test]
fn the_fixture_decodes_and_encodes_to_the_same_bytes() {
    let encoded = wedge().encode().unwrap();
    if std::env::var("RW_BLESS").as_deref() == Ok("1") {
        std::fs::write(FIXTURE, &encoded).unwrap();
    }
    let bytes = std::fs::read(FIXTURE).unwrap();
    assert_eq!(MeshFile::decode(&bytes).unwrap(), wedge());
    assert_eq!(encoded, bytes);
}

#[test]
fn the_fixture_has_the_documented_layout() {
    let b = std::fs::read(FIXTURE).unwrap();
    assert_eq!(&b[..4], b"RWPM");
    let text_len = b.len() - TEXT;
    let header: Vec<u32> = (1..10).map(|i| u32_at(&b, 4 * i)).collect();
    let (text32, size32) = (text_len as u32, b.len() as u32);
    assert_eq!(header, [1, 7, 3, 2, 2, 5, 1, text32, size32]);
    assert_eq!(f32::from_bits(u32_at(&b, POSITIONS + 12)), 10.0);
    assert_eq!(u32_at(&b, TRIANGLES + 24), 5);
    assert_eq!([u32_at(&b, FACES + 24), u32_at(&b, FACES + 28)], [2, 1]);
    assert_eq!([u32_at(&b, EDGES + 16), u32_at(&b, EDGES + 20)], [2, 3]);
    assert_eq!(f32::from_bits(u32_at(&b, EDGE_POINTS + 36 + 8)), 0.125);
    let (at, len) = (u32_at(&b, VERTICES + 12), u32_at(&b, VERTICES + 16));
    let name = &b[TEXT + at as usize..][..len as usize];
    assert_eq!(name, b"f1/v1");
}

#[test]
fn an_empty_mesh_round_trips() {
    let empty = MeshFile::default();
    let bytes = empty.encode().unwrap();
    assert_eq!(bytes.len(), 40);
    assert_eq!(MeshFile::decode(&bytes).unwrap(), empty);
}

#[test]
fn every_cut_and_any_extra_byte_is_refused() {
    let bytes = wedge().encode().unwrap();
    for n in 0..bytes.len() {
        assert!(MeshFile::decode(&bytes[..n]).is_err(), "cut at {n}");
    }
    let mut longer = bytes;
    longer.push(0);
    assert!(matches!(
        MeshFile::decode(&longer),
        Err(MeshError::Size { .. })
    ));
}

#[test]
fn every_bad_number_is_refused() {
    let nan = f32::NAN.to_bits();
    let decode = |at, value| MeshFile::decode(&with_u32(at, value));
    assert_eq!(decode(0, 0), Err(MeshError::Magic));
    assert_eq!(decode(4, 2), Err(MeshError::Version(2)));
    // Counts that would overflow 32 bits when multiplied.
    for field in 2..10 {
        let r = decode(4 * field, u32::MAX);
        assert!(matches!(r, Err(MeshError::Size { .. })), "field {field}");
    }
    let bad: &[(&str, usize, u32)] = &[
        ("position", POSITIONS + 4, nan),
        ("normal", POSITIONS + 12 * 7, nan),
        ("triangle", TRIANGLES + 32, 7),
        ("face", FACES, 1),             // starts late
        ("face", FACES + 4, 3),         // overlaps the next
        ("face", FACES + 28, 0),        // leaves a triangle out
        ("face", FACES + 28, u32::MAX), // overflows
        ("face", FACES + 8, u32::MAX),  // name outside the text
        ("face", FACES + 20, 100_000),  // label outside the text
        ("edge", EDGES + 4, 1),         // too short, and leaves a gap
        ("edge", EDGES + 20, 4),        // runs past the points
        ("edge", EDGES + 20, 2),        // leaves a point out
        ("edge", EDGES + 12, u32::MAX), // name outside the text
        ("edge", EDGE_POINTS, nan),
        ("vertex", VERTICES, nan),
        ("vertex", VERTICES + 16, 1_000), // name outside the text
    ];
    for &(table, at, value) in bad {
        match decode(at, value) {
            Err(MeshError::Invalid { table: t, .. }) => assert_eq!(t, table, "at {at}"),
            other => panic!("{table} at {at} = {value}: {other:?}"),
        }
    }
}

#[test]
fn text_cut_inside_a_character_is_refused() {
    let mut b = wedge().encode().unwrap();
    let at = b
        .iter()
        .position(|&c| c == 0xc3)
        .expect("a two-byte character");
    b[at] = b'x';
    assert!(matches!(
        MeshFile::decode(&b),
        Err(MeshError::Invalid {
            table: "face",
            index: 1,
            ..
        })
    ));
}

#[test]
fn a_mesh_that_breaks_the_rules_is_not_written() {
    let mut gap = wedge();
    gap.faces[1].triangles = 1..3;
    let mut normals = wedge();
    normals.normals.pop();
    let mut index = wedge();
    index.triangles[0][0] = 99;
    let mut line = wedge();
    line.edges[0].points.truncate(1);
    for bad in [gap, normals, index, line] {
        assert!(matches!(bad.encode(), Err(MeshError::Invalid { .. })));
    }
}
