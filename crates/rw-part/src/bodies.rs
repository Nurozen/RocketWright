//! The solids other programs made, kept in a project as STEP files that its
//! parts are made with: how the files are called, and what they are called by.
//! What is in one is the CAD worker's to say ([`crate::worker::ReadBody`]).

use rw_model::diag::Diagnostic;
use rw_model::patch::valid_id;
use rw_model::source::BODIES;

use crate::diag;

const SUFFIX: &str = ".step";
/// What starts the id of a file whose own name starts with no letter.
const FALLBACK: &str = "body";

/// The file of the body `id`.
#[must_use]
pub fn path_of(id: &str) -> String {
    format!("{BODIES}{id}{SUFFIX}")
}

/// The body a path stands for: `None` when it is not `lib/bodies/<id>.step`.
#[must_use]
pub fn id_of(path: &str) -> Option<&str> {
    path.strip_prefix(BODIES)?
        .strip_suffix(SUFFIX)
        .filter(|id| valid_id(id))
}

/// [`id_of`], or what is wrong with the name.
///
/// # Errors
/// When no part could name the file.
pub fn named(path: &str) -> Result<&str, Vec<Diagnostic>> {
    id_of(path).ok_or_else(|| {
        let mut d = diag::error(
            diag::E_ID,
            "",
            format!("`{path}` is not a name a body can have"),
            format!(
                "rename it to {}, the id in lower-case letters, digits and `_`, starting with a letter",
                path_of("<id>")
            ),
        );
        d.path = None;
        d.file = Some(path.to_owned());
        vec![d]
    })
}

/// The id for a file of any name: `Battery Pack (v2).STEP` is `battery_pack_v2`.
#[must_use]
pub fn id_for(file_name: &str) -> String {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let mut id = String::new();
    for c in stem.chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c.to_ascii_lowercase());
        } else if !id.is_empty() && !id.ends_with('_') {
            id.push('_');
        }
    }
    let id = id.trim_end_matches('_');
    match id.chars().next() {
        Some(c) if c.is_ascii_lowercase() => id.to_owned(),
        Some(_) => format!("{FALLBACK}_{id}"),
        None => FALLBACK.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_called_by_its_id() {
        assert_eq!(path_of("battery"), "lib/bodies/battery.step");
        assert_eq!(id_of("lib/bodies/battery.step"), Some("battery"));
        for other in [
            "lib/bodies/Battery.step",
            "lib/bodies/battery.STEP",
            "lib/bodies/battery.stp",
            "lib/bodies/more/battery.step",
            "parts/battery.step",
        ] {
            assert_eq!(id_of(other), None, "{other}");
            let [d] = &named(other).unwrap_err()[..] else {
                panic!("{other}")
            };
            assert_eq!(d.code, diag::E_ID);
            assert_eq!(d.file.as_deref(), Some(other));
        }
    }

    #[test]
    fn every_file_name_gives_an_id() {
        for (name, id) in [
            ("Battery Pack (v2).STEP", "battery_pack_v2"),
            ("switch.step", "switch"),
            ("18650 cell.stp", "body_18650_cell"),
            ("Größe.step", "gr_e"),
            ("....step", "body"),
            ("noend", "noend"),
        ] {
            assert_eq!(id_for(name), id, "{name}");
            assert!(valid_id(id));
        }
    }
}
