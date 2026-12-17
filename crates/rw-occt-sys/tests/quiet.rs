//! The kernel writes nothing to stdout or stderr (R9.6, F12), on success or
//! failure: `rw` speaks JSON and MCP on stdout.
//!
//! This test has no harness (`harness = false`), so the process prints only
//! what it prints itself. It runs again as a child with
//! `RW_OCCT_QUIET_CHILD=1`; the child calls every entry point of the shim,
//! including the failing paths, and prints nothing of its own. The parent
//! requires the child's stdout and stderr to be empty and its exit to be 0.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

fn main() {
    #[cfg(feature = "step")]
    quiet::main();
}

#[cfg(feature = "step")]
mod quiet {
    use std::process::{Command, Stdio, exit};

    use rw_occt_sys::{ErrorKind, Solid, StepHeader, VOLUME_EPS};
    use rw_solid::brep::{BrepOp, BrepProgram, BrepSeg, lower};
    use rw_solid::tree::{Contour2, Node, Op, Seg2};

    const CHILD: &str = "RW_OCCT_QUIET_CHILD";

    pub fn main() {
        if std::env::var_os(CHILD).is_some() {
            exit(match child() {
                Ok(()) => 0,
                // The exit code says which step failed; nothing is printed.
                Err(step) => i32::from(step),
            });
        }
        let exe = std::env::current_exe().expect("the test's own path");
        let out = Command::new(exe)
            .env(CHILD, "1")
            .stdin(Stdio::null())
            .output()
            .expect("run the child");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let mut failed = false;
        if !out.status.success() {
            eprintln!("quiet: the child failed at step {:?}", out.status.code());
            failed = true;
        }
        if !stdout.is_empty() {
            eprintln!("quiet: the kernel wrote to stdout:\n{stdout}");
            failed = true;
        }
        if !stderr.is_empty() {
            eprintln!("quiet: the kernel wrote to stderr:\n{stderr}");
            failed = true;
        }
        if failed {
            exit(1);
        }
        println!("test kernel_prints_nothing ... ok");
    }

    /// A revolved profile with an arc that ends on the axis (built tip to
    /// base) and a sampled curve (a spline fit and its check).
    fn tree() -> Node {
        let n = 9;
        let points: Vec<[f64; 2]> = (0..=n)
            .map(|i| {
                let x = 10.0 + 20.0 * f64::from(i) / f64::from(n);
                [x, 8.0 + 2.0 * ((x - 10.0) / 20.0).powi(2)]
            })
            .collect();
        let params = (0..=n).map(|i| f64::from(i) / f64::from(n)).collect();
        let profile = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [30.0, 0.0] },
                Seg2::Line { to: [30.0, 10.0] },
                Seg2::Sampled {
                    points: points.iter().rev().copied().collect(),
                    params,
                    max_dev: 0.0,
                },
                Seg2::Arc {
                    to: [0.0, 0.0],
                    center: [8.2, 0.0],
                    radius: 8.2,
                    ccw: true,
                },
            ],
        };
        Node::new("quiet", Some("quiet"), Op::Revolve { profile })
    }

    fn bytes(program: &BrepProgram) -> Result<Vec<u8>, u8> {
        program.to_bytes().map_err(|_| 2)
    }

    fn child() -> Result<(), u8> {
        let program = lower(&tree(), 0.01).map_err(|_| 1)?;
        let good = bytes(&program)?;
        let solid = Solid::build(&good).map_err(|_| 3)?;
        let check = solid.check().map_err(|_| 4)?;
        check.require_sound(1, &[1]).map_err(|_| 5)?;
        solid.measure(VOLUME_EPS).map_err(|_| 6)?;
        let header = StepHeader {
            name: "quiet",
            product: "quiet",
            ..StepHeader::default()
        };
        let step = solid.write_step(&header).map_err(|_| 7)?;
        let back = Solid::read_step(&step).map_err(|_| 8)?;
        back.check().map_err(|_| 9)?;
        back.measure(VOLUME_EPS).map_err(|_| 10)?;

        // Failures, each of which must come back as a value.
        let fails = |r: Result<Solid, rw_occt_sys::Error>, kind: ErrorKind, step: u8| match r {
            Err(e) if e.kind == kind => Ok(()),
            _ => Err(step),
        };
        fails(
            Solid::build(&good[..good.len() - 1]),
            ErrorKind::Program,
            11,
        )?;
        fails(
            Solid::read_step(b"ISO-10303-21;\nHEADER;\nnonsense"),
            ErrorKind::Read,
            12,
        )?;
        fails(
            Solid::read_step(&step[..step.len() / 2]),
            ErrorKind::Read,
            13,
        )?;
        // A spline whose samples are further from their curve than the
        // tolerance: no fit can hold it.
        let mut off = program.clone();
        for op in &mut off.ops {
            if let BrepOp::Wire { segs, .. } = op {
                for seg in segs {
                    if let BrepSeg::Spline { dev, tol, .. } = seg {
                        *dev = 2.0 * *tol;
                    }
                }
            }
        }
        fails(Solid::build(&bytes(&off)?), ErrorKind::SplineFit, 14)?;
        if solid.measure(-1.0).is_ok() {
            return Err(15);
        }
        for kind in 0..3 {
            if rw_occt_sys::test_throw(kind).is_ok() {
                return Err(16);
            }
        }
        Ok(())
    }
}
