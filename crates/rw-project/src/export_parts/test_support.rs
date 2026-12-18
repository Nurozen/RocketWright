//! Helpers shared by the part export's test modules.

use std::collections::BTreeMap;
use std::path::Path;

use super::*;

/// One file name in its composed and its decomposed Unicode form.
pub(super) const NFC: &str = "caf\u{e9}";
pub(super) const NFD: &str = "cafe\u{301}";

/// `text` with `from` replaced once; `from` must be there.
pub(super) fn replaced(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "the kit no longer holds {from:?}");
    text.replacen(from, to, 1)
}

/// An export of `ids` as `format` to `path`, every other option default.
pub(super) fn of(format: ExportFormat, ids: &[&str], path: Option<&str>) -> ExportFileIn {
    ExportFileIn {
        format,
        path: path.map(String::from),
        components: ids.iter().map(|s| (*s).to_string()).collect(),
        ..ExportFileIn::default()
    }
}

/// Every file under `root`, `.rw/` included (its lock aside), with its
/// bytes. A link to a folder is listed, not followed, so a link back to
/// `root` does not loop; every real file is still reached by its own path.
pub(super) fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() && !p.is_symlink() {
                walk(root, &p, out);
            } else if !p.ends_with(".rw/lock") {
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                out.insert(rel, std::fs::read(&p).unwrap_or_default());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// The codes of an error's diagnostics.
pub(super) fn codes(e: &ApiError) -> Vec<&str> {
    e.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

/// True when the disk under `dir` takes `a` and `b` for one name.
pub(super) fn one_name_on_disk(dir: &Path, a: &str, b: &str) -> bool {
    let probe = dir.join("probe");
    std::fs::create_dir_all(&probe).unwrap();
    std::fs::write(probe.join(a), b"a").unwrap();
    let same = probe.join(b).exists();
    std::fs::remove_dir_all(&probe).unwrap();
    same
}
