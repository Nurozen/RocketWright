//! The user-data folder, the one the desktop app keeps its own files in
//! (Electron's `userData`): what belongs to the person and not to a project.

use std::path::PathBuf;

/// Names another folder: a harness and every test set it, as for the app.
pub const OVERRIDE: &str = "RW_USER_DATA_DIR";

fn folder(var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let var = |k: &str| var(k).filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = var(OVERRIDE) {
        return Some(dir);
    }
    let base = if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else if cfg!(windows) {
        var("APPDATA")?
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
    };
    Some(base.join("RocketWright"))
}

/// Where the copies of projects from before an agent's turns are kept;
/// `None` when no folder can be named, and then none are made.
pub fn copies() -> Option<PathBuf> {
    Some(folder(|k| std::env::var_os(k).map(PathBuf::from))?.join("copies"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_names_the_folder_and_home_the_usual_one() {
        let of = |set: &'static [(&str, &str)]| {
            folder(move |k| {
                set.iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| PathBuf::from(v))
            })
        };
        assert_eq!(
            of(&[("RW_USER_DATA_DIR", "/tmp/x"), ("HOME", "/h")]),
            Some(PathBuf::from("/tmp/x"))
        );
        let usual = of(&[("RW_USER_DATA_DIR", ""), ("HOME", "/h"), ("APPDATA", "/h")]).unwrap();
        assert!(usual.starts_with("/h") && usual.ends_with("RocketWright"));
        assert_eq!(of(&[]), None);
    }
}
