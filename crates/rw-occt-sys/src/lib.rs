//! The STEP kernel for RocketWright's part export: a hand-written C++ shim
//! over OpenCascade (`cpp/rwocc.cpp`, a C ABI) and a safe layer over it,
//! compiled only with the `step` feature. OpenCascade (LGPL-2.1 with the Open
//! CASCADE exception) is linked as a library, built from its pinned upstream
//! source by `make occt`; none of its source is in this repository.
//!
//! Native only, never a dependency of a pure crate or of the wasm build
//! (R9.8). Without the feature this crate exports [`LINKED`] and nothing
//! else, and needs no C++ toolchain.
//!
//! The kernel runs a B-rep program, the bytes `rw_solid::brep` lowers a
//! solid tree to, and decides nothing about the geometry itself: the C ABI
//! (`include/rwocc.h`) is six calls (build, check, measure, write STEP, read
//! STEP, free) that name nothing kernel-specific (R9.8). `Solid` wraps
//! them behind one process-wide lock.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[cfg(feature = "step")]
mod ffi;
#[cfg(feature = "step")]
mod shim;

#[cfg(feature = "step")]
pub use shim::{
    Check, Error, ErrorKind, Measure, Result, SURFACE_TYPES, Solid, StepHeader, VOLUME_EPS,
    kernel_version, test_throw,
};

/// Whether this build links the STEP kernel.
pub const LINKED: bool = cfg!(feature = "step");

#[cfg(test)]
mod tests {
    #[test]
    fn step_feature_flag_reported() {
        assert_eq!(super::LINKED, cfg!(feature = "step"));
    }
}
