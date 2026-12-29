//! Helpers the STEP test files share: B-rep programs written as
//! `rw_solid::brep` operations, and the relative error. Each test file takes
//! what it needs (`mod support;`).
#![allow(dead_code)]

use rw_solid::brep::{BREP_VERSION, BrepOp, BrepProgram, BrepSeg};
use rw_solid::tree::{Mat34, Point2};

/// How far `got` is from `want`, relative to `want`.
pub fn rel(got: f64, want: f64) -> f64 {
    ((got - want) / want).abs()
}

/// The mark of `node`, whose component is `<node>-component`.
pub fn mark(node: &str) -> BrepOp {
    BrepOp::Mark {
        node: node.to_string(),
        component: Some(format!("{node}-component")),
    }
}

/// A closed outline of straight lines through `points`, in `frame`.
pub fn lines(frame: Mat34, points: &[Point2]) -> BrepOp {
    let mut segs: Vec<BrepSeg> = points[1..].iter().map(|&to| BrepSeg::Line { to }).collect();
    segs.push(BrepSeg::Line { to: points[0] });
    BrepOp::Wire {
        frame,
        start: points[0],
        segs,
    }
}

/// A box from `a` to `b`, as an extruded rectangle.
pub fn boxed(node: &str, a: [f64; 3], b: [f64; 3]) -> Vec<BrepOp> {
    let frame = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., a[2]]];
    vec![
        mark(node),
        lines(
            frame,
            &[[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]],
        ),
        BrepOp::Face { holes: 0 },
        BrepOp::Prism {
            dir: [0., 0., b[2] - a[2]],
        },
    ]
}

/// The program's bytes, as the kernel reads them.
pub fn bytes(ops: Vec<BrepOp>) -> Vec<u8> {
    BrepProgram {
        version: BREP_VERSION,
        ops,
    }
    .to_bytes()
    .expect("bytes")
}
