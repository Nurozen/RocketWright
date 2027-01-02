//! The name of what builds a custom part: `<tag>@<commit>+<patches>.<revision>`,
//! as `v0.79.0@5aa5a232...+0f3a91c2d4e5.1`.
//!
//! - `<tag>@<commit>`: the kernel's source (`third_party/solidcraft/PIN`);
//! - `<patches>`: the first 12 hex digits of a hash of our changes to it
//!   (`third_party/solidcraft/patches/*.patch`), names and bytes;
//! - `<revision>`: what our own code makes of a part (`cad/RESULT_REVISION`).
//!
//! A built part is kept under this name and its row in the part lock says it, so
//! a release of ours that builds parts otherwise does not go on with the parts of
//! the one before. The CLI and its worker compare it when they meet.
//!
//! This one file is compiled into both workspaces, which share no crate for it:
//! the build scripts of `rw-cad` and `rw-project` include it, and so does `xtask`
//! (`cargo xtask cad-identity`), which has its tests.

use std::path::{Path, PathBuf};

/// Where the fetched source keeps the patches that were applied to it.
#[allow(dead_code)]
pub const PATCHED_WITH: &str = ".patches";

pub struct Identity {
    pub tag: String,
    pub commit: String,
    /// Of our patches, 12 hex digits.
    pub patches: String,
    pub revision: u32,
    /// Everything it was read from: a build script has to run again when one of
    /// these changes. Nobody else looks at it.
    #[allow(dead_code)]
    pub from: Vec<PathBuf>,
}

impl Identity {
    /// Of the checkout at `root`.
    pub fn read(root: &Path) -> Result<Self, String> {
        let upstream = root.join("third_party/solidcraft");
        let (pin, patches) = (upstream.join("PIN"), upstream.join("patches"));
        let revision = root.join("cad/RESULT_REVISION");
        let text = |path: &Path| {
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
        };
        let (pin_text, revision_text) = (text(&pin)?, text(&revision)?);
        let of = |key: &str| {
            value(&pin_text, key).ok_or_else(|| format!("{} has no {key}", pin.display()))
        };
        let number = value(&revision_text, "result_revision")
            .and_then(|v| v.parse().ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{} has no result_revision", revision.display()))?;
        Ok(Self {
            tag: of("tag")?.to_owned(),
            commit: of("commit")?.to_owned(),
            patches: digest(&patches)?,
            revision: number,
            from: vec![pin, patches, revision],
        })
    }

    /// Whether the kernel's source in `src`, as `scripts/cad/fetch.sh` left it, is
    /// the one this names. What was built from another must not have this name.
    #[allow(dead_code)] // for who builds the kernel
    pub fn check_source(&self, src: &Path) -> Result<(), String> {
        let stamp = src.join(".stamp");
        let text = std::fs::read_to_string(&stamp)
            .map_err(|e| format!("{}: {e} (run `make cad-fetch`)", stamp.display()))?;
        let commit = value(&text, "commit").unwrap_or("an unknown commit");
        if commit != self.commit {
            return Err(format!(
                "third_party/solidcraft/src holds {commit}, the PIN says {}; run `make cad-fetch`",
                self.commit
            ));
        }
        if digest(&src.join(PATCHED_WITH)).ok().as_ref() != Some(&self.patches) {
            return Err(
                "third_party/solidcraft/src was patched with other files than are in patches/; run `make cad-fetch`"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// The whole name.
    pub fn name(&self) -> String {
        format!(
            "{}@{}+{}.{}",
            self.tag, self.commit, self.patches, self.revision
        )
    }
}

/// The value of a `key=value` line.
pub fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let line = |line: &'a str| line.strip_prefix(key)?.strip_prefix('=').map(str::trim);
    text.lines().find_map(line).filter(|v| !v.is_empty())
}

/// Of the names and bytes of the patches in `folder`, in the order of the names.
/// Lengths go in, so that no two sets of files read the same.
fn digest(folder: &Path) -> Result<String, String> {
    let wrong = |e: std::io::Error| format!("{}: {e}", folder.display());
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(wrong)? {
        let path = entry.map_err(wrong)?.path();
        if path.extension().is_some_and(|e| e == "patch") {
            let name = path.file_name().unwrap_or_default();
            files.push((name.to_string_lossy().into_owned(), path));
        }
    }
    files.sort();
    let mut hash = blake3::Hasher::new();
    for (name, path) in &files {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        for part in [name.as_bytes(), &bytes] {
            hash.update(&(part.len() as u64).to_le_bytes());
            hash.update(part);
        }
    }
    Ok(hash.finalize().to_hex()[..12].to_owned())
}
