//! A two-solid 3MF from the real backend (R5.2), and the same parts left on
//! disk for a reader that shares no code with RocketWright.
//!
//! `rw-solid` writes no file and builds no zip. With `RW_THREEMF_PARTS_DIR`
//! set to a directory, [`threemf_two_evaluated_solids_make_one_model`] also
//! writes the three package parts there under their package paths. The
//! container test of `rw-project` (`write_entries_packs_parts_from_a_directory`)
//! zips such a directory, and an outside 3MF reader or a slicer can then
//! judge the file. Without the variable nothing is written.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::PathBuf;

use rw_solid::mesh::{MeshOptions, MeshSolid, evaluate};
use rw_solid::tree::{Contour2, Node, Op, Seg2};
use rw_solid::write::threemf::{ThreeMfMeta, ThreeMfObject, package_parts, threemf_model};

/// A tube or ring about +X: inner and outer radius and length, millimetres.
fn tube(id: &str, inner: f64, outer: f64, length: f64) -> MeshSolid {
    let node = Node::new(
        id,
        Some(id),
        Op::Revolve {
            profile: Contour2::Path {
                start: [0.0, inner],
                segs: vec![
                    Seg2::Line {
                        to: [length, inner],
                    },
                    Seg2::Line {
                        to: [length, outer],
                    },
                    Seg2::Line { to: [0.0, outer] },
                    Seg2::Line { to: [0.0, inner] },
                ],
            },
        },
    );
    let opts = MeshOptions {
        tolerance_mm: 0.01,
        segments: 156,
    };
    evaluate(&node, &opts).unwrap()
}

#[test]
fn threemf_two_evaluated_solids_make_one_model() {
    // The 98 x 94 mm tube, 40 mm long, and a 94 x 38 mm ring 5 mm thick, set
    // 10 mm past the tube's end along +X.
    let body = tube("body", 47.0, 49.0, 40.0);
    let ring = tube("ring_fwd", 19.0, 47.0, 5.0);
    let objects = [
        ThreeMfObject {
            name: "Body tube (body)",
            solid: &body,
            offset_mm: [0.0; 3],
        },
        ThreeMfObject {
            name: "Forward ring (ring_fwd)",
            solid: &ring,
            offset_mm: [50.0, 0.0, 0.0],
        },
    ];
    let meta = ThreeMfMeta {
        title: "two-solid test: body and ring_fwd",
        application: "RocketWright test",
    };
    let file = threemf_model(&objects, &meta).unwrap();
    assert_eq!(threemf_model(&objects, &meta).unwrap(), file);

    let count = |needle: &str| file.text.matches(needle).count();
    assert_eq!(count("<model unit=\"millimeter\" "), 1);
    assert_eq!(count("<object "), 2);
    assert_eq!(count("<item "), 2);
    assert_eq!(count("<metadata "), 2);
    assert_eq!(
        count("<vertex "),
        body.positions.len() + ring.positions.len()
    );
    assert_eq!(
        count("<triangle "),
        body.triangles.len() + ring.triangles.len()
    );
    assert!(
        file.text
            .contains("<item objectid=\"2\" transform=\"1 0 0 0 1 0 0 0 1 50 0 0\"/>\n")
    );
    let census: Vec<(&str, usize)> = file
        .entities
        .iter()
        .map(|e| (e.kind.as_str(), e.count as usize))
        .collect();
    assert_eq!(
        census,
        [
            ("Body tube (body)", body.triangles.len()),
            ("Forward ring (ring_fwd)", ring.triangles.len()),
        ]
    );

    let Some(dir) = std::env::var_os("RW_THREEMF_PARTS_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    for (name, bytes) in package_parts(&file.text) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
    println!(
        "wrote the parts of a 3MF package under {} (volumes {} and {} mm^3)",
        dir.display(),
        body.volume,
        ring.volume
    );
}
