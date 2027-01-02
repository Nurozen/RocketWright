//! Custom parts for an evaluator that cannot build one (M1, M8).
//!
//! The session has each part built elsewhere and writes what came out to the
//! part lock ([`crate::source::PART_LOCK`]). An evaluator never reads a part
//! document. From the lock's header of a document it works out the **key** of
//! the part as the project stands now, and the row filed under that key, if
//! there is one, is what the part is. A part with no such row is pending: an
//! older row is never shown in its place.
//!
//! Three identities, one job each:
//!
//! - the **row key** ([`Resolver::key`]) names a row; with the kernel's pin it
//!   is the **build key** ([`build_key`]), which names a cached result;
//! - the **project revision** ([`project_revision`]) says whether anything a
//!   planned change was worked out from has moved;
//! - the **part revision** ([`part_revision`]) says the same of one part.
//!
//! Numbers go into a key with [`KEY_DIGITS`] digits, so that the last bit of a
//! power or a square root, which platforms compute differently, does not make
//! a row stale on another machine.

mod lock;
mod mount;
mod placed;
mod resolve;

use std::collections::BTreeMap;

pub use lock::{HEADER, LOCK_FORMAT, LockedFace, LockedParam, LockedPart, PartLock};
pub(crate) use mount::{Attached, mount};
pub(crate) use placed::{Known, Look, ground, place, place_order};
pub use resolve::{
    FaceUse, Order, Overrides, PartUse, PartValues, Resolver, Rocket, evaluate, order, used_by,
};

use crate::types::PartRow;

/// How the lock's list of dependencies spells another part.
pub const USES_PART: &str = "part:";
/// How it spells a component of the rocket whose shape is used.
pub const USES_COMPONENT: &str = "component:";
/// How it spells the body of a STEP file, `body:<id>@<hash of the file>`: the
/// file itself is nothing an evaluator reads.
pub const USES_BODY: &str = "body:";
/// How it spells a font file of the project, which is no source: the path, `#`
/// and the digest of the file, or the path alone when there is no such file.
pub const USES_FONT: &str = "font:";

/// The entry of [`LockedPart::uses`] for the file of `id`.
#[must_use]
pub fn uses_body(id: &str, digest: &str) -> String {
    format!("{USES_BODY}{id}@{digest}")
}

/// The id and the hash in an entry that [`uses_body`] made.
#[must_use]
pub fn body_used(entry: &str) -> Option<(&str, &str)> {
    entry.strip_prefix(USES_BODY)?.split_once('@')
}

/// The entry of [`LockedPart::uses`] for the font file at `path`; no digest when
/// there is no such file.
#[must_use]
pub fn uses_font(path: &str, digest: Option<&str>) -> String {
    let digest = digest.map(|d| format!("#{d}")).unwrap_or_default();
    format!("{USES_FONT}{path}{digest}")
}

/// The path and the digest in an entry that [`uses_font`] made. A path can have
/// a `#` in it too.
#[must_use]
pub fn font_used(entry: &str) -> Option<(&str, Option<&str>)> {
    let font = entry.strip_prefix(USES_FONT)?;
    let is_digest = |d: &str| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit());
    Some(match font.rsplit_once('#') {
        Some((path, digest)) if is_digest(digest) => (path, Some(digest)),
        _ => (font, None),
    })
}

/// Significant digits of a number in a key.
pub const KEY_DIGITS: usize = 12;

/// Names what one kernel makes of one set of inputs: the row key and the pin. The
/// pin has in it all that the inputs do not say, our patches to the kernel and our
/// own code around it included (`cad/identity.rs`).
#[must_use]
pub fn build_key(row_key: &str, pin: &str) -> String {
    digest("rw-part-build", [row_key, pin])
}

/// Identifies everything a change to the project may have been worked out
/// from: the text of every source file, and the hash of every library file a
/// part uses. A change is written only while this is what it was when the
/// change was planned.
#[must_use]
pub fn project_revision<'a>(
    sources: &'a BTreeMap<String, String>,
    library: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> String {
    let sources = sources.iter().map(|(p, t)| ("source", p.as_str(), &**t));
    let library = library.into_iter().map(|(p, h)| ("library", p, h));
    digest(
        "rw-project",
        sources.chain(library).flat_map(|(k, p, t)| [k, p, t]),
    )
}

/// Identifies one part: its document, records included, and the rows that are
/// current for it.
#[must_use]
pub fn part_revision<'a>(
    part: &LockedPart,
    current: impl IntoIterator<Item = &'a PartRow>,
) -> String {
    let mut rows = String::new();
    for r in current {
        lock::write_row(&mut rows, "row", r);
    }
    digest(
        "rw-part",
        [part.document.as_str(), part.record.as_str(), &rows],
    )
}

/// A hash of `parts` for one purpose. Lengths go in, so that no two lists
/// read the same.
fn digest<'a>(purpose: &'a str, parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut h = blake3::Hasher::new();
    for p in std::iter::once(purpose).chain(parts) {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize().to_hex().to_string()
}

/// `x` with `digits` significant digits, and one zero.
#[must_use]
pub fn rounded(x: f64, digits: usize) -> f64 {
    let text = format!("{x:.*e}", digits.saturating_sub(1));
    text.parse::<f64>().unwrap_or(x) + 0.0
}

#[cfg(test)]
mod mount_tests;
#[cfg(test)]
mod placed_tests;
#[cfg(test)]
mod tests;
