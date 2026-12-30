//! RocketWright's custom parts on the SolidCraft kernel. This crate is the one
//! door to upstream's crates: everything else in RocketWright reaches them
//! through the worker process built from this workspace.
#![forbid(unsafe_code)]
#![deny(clippy::disallowed_methods, clippy::disallowed_types)]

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_names_the_version_that_was_built() {
        let v = kernel_versions();
        assert_eq!(v.pin_tag.strip_prefix('v'), Some(v.solidcraft));
        assert_eq!(v.pin_commit.len(), 40);
        assert!(!v.solidcore.is_empty());
    }
}
