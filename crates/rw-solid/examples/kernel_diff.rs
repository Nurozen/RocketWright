//! RocketWright's side of the kernel differential check, `make kernel-diff`
//! (R7.8). Not part of any gate; `scripts/kernel-diff/run.sh` is the whole
//! check and says why it exists.
//!
//! ```text
//! cargo run -p rw-solid --example kernel_diff -- <tree.json>... > rw.json
//! ```
//!
//! Each argument is a case of `tests/trees/` (the tree set of R4.7). For each
//! one this prints the measures of the mesh backend and the program the other
//! kernel runs, so the two kernels are judged on the same input: every leaf
//! (revolve, extrude, loft) is built here, exactly as `mesh::evaluate` builds
//! it in place, and replaced by its triangles, rounded to f32 because the
//! other kernel's JavaScript build takes f32 positions. What is left is the
//! tree's transforms and booleans over meshes, which `mesh::evaluate` then
//! evaluates as well. Per tree:
//!
//! - `tree`: the measures of the committed tree as export evaluates it;
//! - `leaves`: the same tree with f64 leaf meshes, which must agree with
//!   `tree` (proof that the substitution below follows `mesh::eval`);
//! - `rw`: the measures of `program`, the f32 leaf meshes, which the other
//!   kernel's result is compared with;
//! - `error` instead of all of these when a tree does not evaluate.
//!
//! Measures are millimetres: volume, area, bounding box, connected parts
//! and boundary shells (`mesh::check`).
#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // a developer tool reads its arguments

#[path = "../tests/support/case.rs"]
#[allow(dead_code)] // only `Case` is used here
mod case;

use std::process::ExitCode;

use rw_geom::segments::circle_segments;
use rw_solid::error::SolidError;
use rw_solid::mesh::check::shell_count;
use rw_solid::mesh::{MeshOptions, MeshSolid, eval, evaluate, sample};
use rw_solid::tree::{IDENTITY, Mat34, Node, Op, compose};
use serde::Serialize;
use serde_json::{Value, json};

/// As `mesh::eval`: how far the X axis may tilt or shift and still be the
/// body axis that takes `MeshOptions::segments`.
const AXIS_TILT_TOL: f64 = 1.0e-9;
const AXIS_SHIFT_TOL_MM: f64 = 1.0e-7;

#[derive(Serialize)]
struct Measures {
    volume: f64,
    area: f64,
    min: [f64; 3],
    max: [f64; 3],
    parts: u32,
    shells: u32,
}

fn main() -> ExitCode {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: kernel_diff <tree.json>...");
        return ExitCode::from(2);
    }
    let mut trees = Vec::new();
    for path in &paths {
        let text = match std::fs::read(path) {
            Ok(text) => text,
            Err(e) => {
                eprintln!("kernel_diff: {path}: {e}");
                return ExitCode::from(2);
            }
        };
        let case: case::Case = match serde_json::from_slice(&text) {
            Ok(case) => case,
            Err(e) => {
                eprintln!("kernel_diff: {path}: not a case: {e}");
                return ExitCode::from(2);
            }
        };
        trees.push(match one(&case) {
            Ok(v) => v,
            Err(e) => json!({ "name": case.name, "error": e.to_string() }),
        });
    }
    let doc = json!({ "trees": trees });
    println!("{doc}");
    ExitCode::SUCCESS
}

fn one(case: &case::Case) -> Result<Value, SolidError> {
    let opts = &case.options;
    let tree = measured(&evaluate(&case.tree, opts)?)?;
    let leaves = measured(&evaluate(
        &with_mesh_leaves(&case.tree, opts, None, false)?,
        opts,
    )?)?;
    let program = with_mesh_leaves(&case.tree, opts, None, true)?;
    let rw = measured(&evaluate(&program, opts)?)?;
    Ok(json!({
        "name": case.name,
        "tree": tree,
        "leaves": leaves,
        "rw": rw,
        "program": program,
    }))
}

fn measured(solid: &MeshSolid) -> Result<Measures, SolidError> {
    Ok(Measures {
        volume: solid.volume,
        area: solid.area,
        min: solid.bbox.min,
        max: solid.bbox.max,
        parts: solid.parts,
        shells: shell_count(&solid.positions, &solid.triangles)?,
    })
}

/// `node` with each leaf replaced by the mesh `mesh::eval` builds for it in
/// place. Mirrors `build_in` there: `frame` maps the node into the body
/// frame, or is `None` while the walk is still in the transforms at the root;
/// a revolve about the body axis takes `opts.segments`, any other revolve
/// the count for its own largest radius. The `leaves` measures catch a
/// drift between the two.
fn with_mesh_leaves(
    node: &Node,
    opts: &MeshOptions,
    frame: Option<Mat34>,
    f32_positions: bool,
) -> Result<Node, SolidError> {
    let body = frame.unwrap_or(IDENTITY);
    let all = |nodes: &[Node]| -> Result<Vec<Node>, SolidError> {
        nodes
            .iter()
            .map(|n| with_mesh_leaves(n, opts, Some(body), f32_positions))
            .collect()
    };
    let op = match &node.op {
        Op::Transform { m, child } => Op::Transform {
            m: *m,
            child: Box::new(with_mesh_leaves(
                child,
                opts,
                frame.map(|f| compose(&f, m)),
                f32_positions,
            )?),
        },
        Op::Union(nodes) => Op::Union(all(nodes)?),
        Op::Intersection(nodes) => Op::Intersection(all(nodes)?),
        Op::Difference { base, cutters } => Op::Difference {
            base: Box::new(with_mesh_leaves(base, opts, Some(body), f32_positions)?),
            cutters: all(cutters)?,
        },
        leaf => {
            let segments = match leaf {
                Op::Revolve { profile } if !keeps_body_axis(&body) => {
                    let polygon = sample::contour_polygon(profile, opts.tolerance_mm)?;
                    let radius = polygon.iter().map(|p| p[1]).fold(0.0, f64::max);
                    circle_segments(radius, opts.tolerance_mm)
                }
                _ => opts.segments,
            };
            // Alone, the leaf is its own body frame, so it takes `segments`.
            let alone = MeshOptions { segments, ..*opts };
            let (mut positions, triangles) = eval::build(node, &alone)?.to_mesh()?;
            if f32_positions {
                for v in positions.iter_mut().flatten() {
                    *v = f64::from(*v as f32);
                }
            }
            Op::Mesh {
                positions,
                triangles,
            }
        }
    };
    Ok(Node {
        id: node.id.clone(),
        source: node.source.clone(),
        op,
    })
}

/// As `mesh::eval::keeps_body_axis`: `m` leaves the X axis where it is.
fn keeps_body_axis(m: &Mat34) -> bool {
    m[1][0].abs() <= AXIS_TILT_TOL
        && m[2][0].abs() <= AXIS_TILT_TOL
        && m[1][3].abs() <= AXIS_SHIFT_TOL_MM
        && m[2][3].abs() <= AXIS_SHIFT_TOL_MM
}
