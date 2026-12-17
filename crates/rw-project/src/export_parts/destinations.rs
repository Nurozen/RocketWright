//! What a destination on disk must be, on copies of
//! `fixtures/printable-kit`: a dry run and the write judge a file in a
//! folder's place, a folder at a file's name and a folder that cannot be
//! written alike; files RocketWright owns besides the sources are never
//! replaced; temporary names are one rule in any letter case; a folder the
//! write creates is bound to the nearest folder that existed; and a probe
//! name someone else holds does not hide two names that are one file.

use std::collections::BTreeMap;
use std::path::Path;

use rw_api::{CallCtx, Command, Origin, Response};

use super::*;
use crate::testutil::TempDir;
use crate::{Session, SessionOptions};

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dst = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dst);
        } else {
            std::fs::copy(e.path(), &dst).unwrap();
        }
    }
}

fn kit(tag: &str) -> TempDir {
    let d = TempDir::new(tag);
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/printable-kit");
    copy_dir(&from, d.path());
    d
}

fn ctx() -> CallCtx {
    CallCtx {
        origin: Origin::Cli,
        thread: None,
        tool_call: None,
        label: None,
    }
}

fn of(ids: &[&str], path: &str) -> ExportFileIn {
    ExportFileIn {
        format: ExportFormat::Stl,
        path: Some(path.into()),
        components: ids.iter().map(|s| (*s).to_string()).collect(),
        ..ExportFileIn::default()
    }
}

fn export(s: &mut Session, i: ExportFileIn) -> Result<ExportOut, ApiError> {
    match s.execute(&Command::ExportFile(i), &ctx())? {
        Response::ExportFile(o) => Ok(o),
        other => panic!("{other:?}"),
    }
}

/// Every file under `root` (the lock aside), with its bytes.
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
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

/// A dry run with the path and the write answer `i` with the same error,
/// whose message holds `says`; nothing is written.
fn refused_alike(s: &mut Session, root: &Path, i: &ExportFileIn, says: &str) -> ApiError {
    let before = tree(root);
    let dry = export(
        s,
        ExportFileIn {
            dry_run: true,
            ..i.clone()
        },
    )
    .unwrap_err();
    let write = export(s, i.clone()).unwrap_err();
    assert_eq!(dry, write, "the dry run and the write answer alike");
    assert_eq!(write.code, ApiErrorCode::InvalidInput, "{write:?}");
    assert!(write.message.contains(says), "{says:?} in {write:?}");
    assert!(write.message.contains("nothing written"), "{write:?}");
    assert!(write.hint.is_some(), "{write:?}");
    assert_eq!(tree(root), before, "nothing written");
    write
}

// ---- a destination the write cannot use ----------------------------------

/// A file where the path needs a folder, at any depth, for a folder path
/// and a file path.
#[test]
fn a_file_in_a_folders_place_is_refused_by_the_dry_run_too() {
    let d = kit("ed-afile");
    let root = d.path();
    std::fs::write(root.join("afile"), b"notes").unwrap();
    let mut s = Session::open(root, SessionOptions::writer()).unwrap();
    for path in [
        "afile/",
        "afile/fins.stl",
        "afile/deeper/",
        "afile/deeper/fins.stl",
    ] {
        let e = refused_alike(&mut s, root, &of(&["fins"], path), "`afile` is a file");
        assert!(e.hint.unwrap().contains("afile"), "{path}");
    }
}

/// A folder standing at a file's name, among several files: refused before
/// any of them is written.
#[test]
fn a_folder_at_a_files_name_is_refused_before_any_write() {
    let d = kit("ed-adir");
    let root = d.path();
    std::fs::create_dir_all(root.join("dd/fins-2.stl")).unwrap();
    let mut s = Session::open(root, SessionOptions::writer()).unwrap();
    let i = ExportFileIn {
        instances: Some(rw_api::ExportInstances::All),
        ..of(&["fins"], "dd/")
    };
    refused_alike(&mut s, root, &i, "`dd/fins-2.stl` is a folder");
    std::fs::create_dir_all(root.join("one.stl")).unwrap();
    // One file named as a path ending without `/` is that folder: it takes
    // the file inside it, which is fine.
    export(&mut s, of(&["fins"], "one.stl")).unwrap();
    assert!(root.join("one.stl/fins.stl").is_file());
}

/// A folder that cannot be written in: refused in plain words by both.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_written_is_refused_by_the_dry_run_too() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: geteuid only reads the process's user id.
    if unsafe { libc::geteuid() } == 0 {
        return; // root writes anywhere
    }
    let d = kit("ed-ro");
    let root = d.path();
    std::fs::create_dir_all(root.join("ro/sub")).unwrap();
    std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut s = Session::open(root, SessionOptions::writer()).unwrap();
    for path in ["ro/", "ro/fins.stl", "ro/new/fins.stl"] {
        refused_alike(&mut s, root, &of(&["fins"], path), "`ro` cannot be written");
    }
    // A folder inside it that can be written is fine.
    export(&mut s, of(&["fins"], "ro/sub/")).unwrap();
    std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

// ---- files RocketWright owns ----------------------------------------------

/// `.gitignore` (`rw init`) and everything under `runs/` (`rw sim`), in
/// any letter case, are never a destination.
#[test]
fn files_rocketwright_writes_are_never_replaced() {
    let d = kit("ed-owned");
    let root = d.path();
    std::fs::write(root.join(".gitignore"), ".rw/\nartifacts/\n").unwrap();
    std::fs::create_dir_all(root.join("runs/baseline/26ceb3ae3182")).unwrap();
    std::fs::write(root.join("runs/baseline/26ceb3ae3182/summary.json"), b"{}").unwrap();
    let mut s = Session::open(root, SessionOptions::writer()).unwrap();
    let before = tree(root);
    for path in [
        ".gitignore",
        ".GITIGNORE",
        "runs/baseline/26ceb3ae3182/summary.json",
        "runs/baseline/",
        "Runs/x.stl",
        "runs",
        "out/../runs/new.stl",
    ] {
        let e = export(&mut s, of(&["fins"], path)).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{path}: {e:?}");
        assert!(e.message.contains("nothing written"), "{path}: {e:?}");
    }
    assert_eq!(tree(root), before, "nothing written");
    // A `.gitignore` or `runs/` deeper down is the person's own.
    export(&mut s, of(&["fins"], "exports/runs/fins.stl")).unwrap();
    export(&mut s, of(&["fins"], "exports/.gitignore")).unwrap();
}

// ---- temporary names -------------------------------------------------------

/// A temporary name is one in any letter case: discovery leaves it out and
/// protection keeps it, so a model given such a name is never replaced.
#[test]
fn a_temporary_name_in_any_case_is_never_a_destination() {
    for name in [
        ".a.rw-tmp-1-0.rw.toml",
        "kit.RW-TMP-main.rw.toml",
        "x.Rw-Tmp-.rw.toml",
    ] {
        assert!(fsutil::is_temp_name(name), "{name}");
        assert!(!layout::is_source(name), "{name}");
        assert!(layout::may_be_source(name, false), "{name}: protected");
    }
    let d = kit("ed-tmpname");
    let root = d.path();
    std::fs::rename(
        root.join("rocket.rw.toml"),
        root.join("kit.RW-TMP-main.rw.toml"),
    )
    .unwrap();
    let manifest = root.join("rocketwright.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replacen(
            "format = 1\n",
            "format = 1\nmodel = \"kit.RW-TMP-main.rw.toml\"\n",
            1,
        ),
    )
    .unwrap();
    let real = root.canonicalize().unwrap();
    for spelling in ["kit.rw-tmp-main.rw.toml", "kit.RW-TMP-main.rw.toml"] {
        let e = targets(root, Some(spelling), &["fins.stl".into()], false).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{spelling}: {e:?}");
        assert!(
            protected(&real, &real.join(spelling)).is_some(),
            "{spelling}"
        );
    }
}

// ---- a folder the write creates ---------------------------------------------

/// The target's folder did not exist when planned; the nearest folder that
/// did is replaced, with the same path below it, before the write: a
/// conflict, and the file already there is untouched.
#[cfg(unix)]
#[test]
fn an_ancestor_replaced_before_the_write_is_a_conflict_when_the_folder_was_new() {
    let d = kit("ed-race-new");
    let root = d.path();
    std::fs::create_dir_all(root.join("out")).unwrap();
    let names = vec!["nose.stl".to_string()];
    for path in ["out/release/", "out/release/deeper/"] {
        let to = targets(root, Some(path), &names, false).unwrap();
        std::fs::rename(root.join("out"), root.join("old")).unwrap();
        std::fs::create_dir_all(root.join(path)).unwrap();
        let theirs = root.join(path).join("nose.stl");
        std::fs::write(&theirs, b"theirs").unwrap();
        let computed = Computed {
            out: ExportOut::default(),
            files: vec![FileBytes {
                name: names[0].clone(),
                bytes: b"solid".to_vec(),
            }],
        };
        let e = deliver(computed, &to, false).unwrap_err();
        assert_eq!(e.code, ApiErrorCode::Conflict, "{path}: {e:?}");
        assert_eq!(std::fs::read(&theirs).unwrap(), b"theirs", "{path}");
        std::fs::remove_dir_all(root.join("out")).unwrap();
        std::fs::rename(root.join("old"), root.join("out")).unwrap();
    }
    // Nothing replaced: the write makes the folders and lands.
    let to = targets(root, Some("out/release/"), &names, false).unwrap();
    let computed = Computed {
        out: ExportOut::default(),
        files: vec![FileBytes {
            name: names[0].clone(),
            bytes: b"solid".to_vec(),
        }],
    };
    deliver(computed, &to, false).unwrap();
    assert_eq!(
        std::fs::read(root.join("out/release/nose.stl")).unwrap(),
        b"solid"
    );
}

// ---- a probe name someone holds ---------------------------------------------

const NFC: &str = "caf\u{e9}";
const NFD: &str = "cafe\u{301}";

fn two_names() -> (Vec<String>, Computed) {
    let names = vec![format!("{NFC}.stl"), format!("{NFD}.stl")];
    let computed = Computed {
        out: ExportOut::default(),
        files: names
            .iter()
            .map(|n| FileBytes {
                name: n.clone(),
                bytes: n.as_bytes().to_vec(),
            })
            .collect(),
    };
    (names, computed)
}

/// True when the disk under `dir` takes `a` and `b` for one name.
fn one_name_on_disk(dir: &Path, a: &str, b: &str) -> bool {
    let probe = dir.join("probe");
    std::fs::create_dir_all(&probe).unwrap();
    std::fs::write(probe.join(a), b"a").unwrap();
    let same = probe.join(b).exists();
    std::fs::remove_dir_all(&probe).unwrap();
    same
}

/// A file left at the first name's probe (by anyone) is skipped for
/// another probe name, so the disk is still asked.
#[test]
fn a_probe_name_that_is_taken_is_skipped_for_another() {
    let d = kit("ed-probe-taken");
    let root = d.path();
    let one = one_name_on_disk(root, &format!("{NFC}.stl"), &format!("{NFD}.stl"));
    std::fs::create_dir_all(root.join("out")).unwrap();
    std::fs::write(
        root.join("out").join(probe_name(&format!("{NFC}.stl"), 0)),
        b"",
    )
    .unwrap();
    let (names, computed) = two_names();
    let to = targets(root, Some("out/"), &names, false).unwrap();
    let r = deliver(computed, &to, false);
    if one {
        let e = r.unwrap_err();
        assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
        assert!(e.message.contains("one file on this disk"), "{e:?}");
        assert!(!root.join("out").join(&names[0]).exists());
    } else {
        r.unwrap();
    }
}

/// When no probe name is free, the names are compared by Unicode form
/// and letter case instead: refused on any disk.
#[test]
fn a_name_that_cannot_be_probed_is_compared_by_form_and_case() {
    let d = kit("ed-probe-none");
    let root = d.path();
    std::fs::create_dir_all(root.join("out")).unwrap();
    for n in 0..PROBE_TRIES {
        for name in [format!("{NFC}.stl"), format!("{NFD}.stl")] {
            let _ = std::fs::write(root.join("out").join(probe_name(&name, n)), b"");
        }
    }
    let (names, computed) = two_names();
    let to = targets(root, Some("out/"), &names, false).unwrap();
    let e = deliver(computed, &to, false).unwrap_err();
    assert_eq!(e.code, ApiErrorCode::InvalidInput, "{e:?}");
    assert!(e.message.contains("one file on this disk"), "{e:?}");
    assert!(!root.join("out").join(&names[0]).exists());
    assert!(!root.join("out").join(&names[1]).exists());
    // Two names that differ in more than form or case still write.
    let names = vec![format!("{NFC}.stl"), "cafe.stl".to_string()];
    let to = targets(root, Some("out/"), &names, false).unwrap();
    let computed = Computed {
        out: ExportOut::default(),
        files: names
            .iter()
            .map(|n| FileBytes {
                name: n.clone(),
                bytes: b"x".to_vec(),
            })
            .collect(),
    };
    deliver(computed, &to, false).unwrap();
}
