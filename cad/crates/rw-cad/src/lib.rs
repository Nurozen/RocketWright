//! RocketWright's custom parts on the SolidCraft kernel. This crate is the one
//! door to upstream's crates: everything else in RocketWright reaches them
//! through the worker process built from this workspace.
#![forbid(unsafe_code)]
#![deny(clippy::disallowed_methods, clippy::disallowed_types)]

mod blend;
pub mod build;
mod drag;
mod facet;
pub mod fault;
mod finishing;
mod flat;
pub mod fonts;
mod label;
mod look;
mod mesh;
pub mod names;
pub mod outside;
pub mod place;
pub mod placed;
mod project;
pub mod record;
mod regions;
pub mod result;
mod shaping;
pub mod sketch;
pub mod sketch_tools;
mod solids;
mod trust;
pub mod typed;
pub mod values;
pub mod vector;

use solidcraft_kernel::{self as kernel, api::Vec3};

pub use build::{Built, Outcome, Status, Warning, Watch, build, build_with, operands};
pub use fault::{Code, Fault, LostReference};
pub use outside::Given;

/// What the kernel in this build was made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelVersions {
    /// The version upstream's `solidcraft-*` crates carry.
    pub solidcraft: &'static str,
    /// The version of SolidCore, the B-rep kernel under them.
    pub solidcore: &'static str,
    /// The release tag in `third_party/solidcraft/PIN`.
    pub pin_tag: &'static str,
    /// The commit in `third_party/solidcraft/PIN`.
    pub pin_commit: &'static str,
    /// What builds a part, all of it: the two before, our patches to them and the
    /// revision of this crate (`cad/identity.rs`).
    pub identity: &'static str,
}

impl KernelVersions {
    /// `<tag>@<commit>+<patches>.<revision>`, which both sides of the worker's
    /// pipe compare and a built part is kept under.
    #[must_use]
    pub fn pin(&self) -> String {
        self.identity.to_owned()
    }
}

/// The upstream versions and the pin this build was compiled against.
#[must_use]
pub fn kernel_versions() -> KernelVersions {
    KernelVersions {
        solidcraft: env!("RW_CAD_SOLIDCRAFT"),
        solidcore: env!("RW_CAD_SOLIDCORE"),
        pin_tag: env!("RW_CAD_PIN_TAG"),
        pin_commit: env!("RW_CAD_PIN_COMMIT"),
        identity: env!("RW_CAD_IDENTITY"),
    }
}

/// Builds a cube through the kernel, has the kernel check it, and returns the
/// volume the kernel measures: a quick proof that the kernel is there and works.
/// Like every kernel call, it needs a thread with at least 8 MiB of stack.
///
/// # Errors
/// The kernel's own words, when it refuses the cube or finds it unsound.
pub fn cube_volume(edge_mm: f64) -> Result<f64, String> {
    let far = Vec3::new(edge_mm, edge_mm, edge_mm);
    let cube = kernel::box_solid(Vec3::new(0.0, 0.0, 0.0), far).map_err(|e| e.to_string())?;
    // Outside upstream's document layer nothing checks a result unless asked.
    let validity = kernel::validity(&cube);
    if !validity.ok() {
        return Err(format!("the cube is not a sound solid: {validity:?}"));
    }
    let mass = kernel::measure_mass(&cube).map_err(|e| e.to_string())?;
    Ok(mass.volume)
}
