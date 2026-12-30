//! RocketWright's custom parts on the SolidCraft kernel. This crate is the one
//! door to upstream's crates: everything else in RocketWright reaches them
//! through the worker process built from this workspace.
#![forbid(unsafe_code)]
#![deny(clippy::disallowed_methods, clippy::disallowed_types)]

pub mod build;
pub mod fault;
mod label;
mod names;
pub mod place;
pub mod record;
pub mod result;
pub mod sketch;
mod solids;
mod trust;
pub mod values;
pub mod vector;

use solidcraft_kernel::{self as kernel, api::Vec3};

pub use build::{Built, Outcome, Status, Warning, build, operands};
pub use fault::{Code, Fault, LostReference};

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
}

impl KernelVersions {
    /// `<tag>@<commit>`, the form both sides of the worker's pipe compare.
    #[must_use]
    pub fn pin(&self) -> String {
        format!("{}@{}", self.pin_tag, self.pin_commit)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_names_the_version_that_was_built() {
        let v = kernel_versions();
        assert_eq!(v.pin_tag.strip_prefix('v'), Some(v.solidcraft));
        assert_eq!(v.pin_commit.len(), 40);
        assert!(!v.solidcore.is_empty());
        assert_eq!(v.pin(), format!("{}@{}", v.pin_tag, v.pin_commit));
    }
}
