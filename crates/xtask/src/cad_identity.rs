//! `cargo xtask cad-identity [--root <checkout>]`: prints what a custom part
//! built from the checkout is kept under, as it stands. A CLI or a worker that
//! says another name of itself (`rocketwright cad doctor`) was built before the
//! last change to the pin, the patches or `cad/RESULT_REVISION`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::identity::Identity;

pub fn main(args: &[String]) -> ExitCode {
    let root = match args {
        [] => Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        [flag, root] if flag == "--root" => PathBuf::from(root),
        _ => {
            eprintln!("usage: cargo xtask cad-identity [--root <checkout>]");
            return ExitCode::from(2);
        }
    };
    match Identity::read(&root) {
        Ok(by) => {
            println!("{}", by.name());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cad-identity: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;

    use super::*;

    /// A checkout with a pin, two patches and a revision.
    struct Checkout(PathBuf);

    impl Checkout {
        fn new(tag: &str) -> Self {
            let name = format!("rw-xtask-identity-{tag}-{}", std::process::id());
            let c = Self(std::env::temp_dir().join(name));
            let _ = fs::remove_dir_all(&c.0);
            fs::create_dir_all(c.0.join("third_party/solidcraft/patches")).unwrap();
            fs::create_dir_all(c.0.join("cad")).unwrap();
            c.write(
                "third_party/solidcraft/PIN",
                "# the kernel\ntag=v1.2.3\ncommit=abc\n",
            );
            c.patch("0001-a.patch", Some("one"));
            c.patch("0002-b.patch", Some("two"));
            c.write("cad/RESULT_REVISION", "# 1  the first\nresult_revision=1\n");
            c
        }
        fn write(&self, file: &str, text: &str) {
            fs::write(self.0.join(file), text).unwrap();
        }
        fn patch(&self, name: &str, text: Option<&str>) {
            let file = format!("third_party/solidcraft/patches/{name}");
            match text {
                Some(text) => self.write(&file, text),
                None => fs::remove_file(self.0.join(file)).unwrap(),
            }
        }
        fn name(&self) -> String {
            Identity::read(&self.0).unwrap().name()
        }
    }

    impl Drop for Checkout {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn whatever_changes_a_part_is_in_the_name() {
        let c = Checkout::new("moves");
        let first = c.name();
        let ours = first.strip_prefix("v1.2.3@abc+").unwrap();
        let (patches, revision) = ours.split_once('.').unwrap();
        assert_eq!((patches.len(), revision), (12, "1"));
        assert_eq!(c.name(), first);
        // What is no patch is not applied either.
        c.patch("README.md", Some("about"));
        assert_eq!(c.name(), first);

        let mut seen = BTreeSet::from([first]);
        let mut other = |what: &str| assert!(seen.insert(c.name()), "{what}");
        c.patch("0002-b.patch", Some("two and a half"));
        other("another text");
        c.patch("0002-b.patch", None);
        other("a patch less");
        c.patch("0003-b.patch", Some("two"));
        other("another place in the order");
        c.patch("0003-b.patch", None);
        c.patch("0001-a.patch", Some("on"));
        c.patch("0002-b.patch", Some("etwo"));
        other("the same bytes, cut elsewhere");
        c.write("cad/RESULT_REVISION", "result_revision=2\n");
        other("our own code");
        c.write("third_party/solidcraft/PIN", "tag=v1.2.3\ncommit=abd\n");
        other("the kernel");
    }

    #[test]
    fn a_checkout_that_does_not_say_it_all_is_refused() {
        let c = Checkout::new("gaps");
        for text in [
            "",
            "result_revision=\n",
            "result_revision=0\n",
            "result_revision=a\n",
        ] {
            c.write("cad/RESULT_REVISION", text);
            let e = Identity::read(&c.0).err().unwrap();
            assert!(e.ends_with("RESULT_REVISION has no result_revision"), "{e}");
        }
        c.write("cad/RESULT_REVISION", "result_revision=1\n");
        c.write("third_party/solidcraft/PIN", "tag=v1.2.3\n");
        assert!(Identity::read(&c.0).is_err());
        fs::remove_dir_all(c.0.join("third_party/solidcraft/patches")).unwrap();
        assert!(Identity::read(&c.0).is_err());
    }

    #[test]
    fn a_source_patched_otherwise_is_not_the_one_named() {
        let c = Checkout::new("source");
        let src = c.0.join("third_party/solidcraft/src");
        let check = || Identity::read(&c.0).unwrap().check_source(&src);
        assert!(check().unwrap_err().contains("make cad-fetch"));
        fs::create_dir_all(src.join(".patches")).unwrap();
        c.write("third_party/solidcraft/src/.stamp", "key=1\ncommit=abc\n");
        for (name, text) in [("0001-a.patch", "one"), ("0002-b.patch", "two")] {
            fs::write(src.join(".patches").join(name), text).unwrap();
        }
        check().unwrap();

        // The same commit, and a patch that came with a pull.
        c.patch("0002-b.patch", Some("two and a half"));
        let e = check().unwrap_err();
        assert!(e.contains("patched") && e.contains("make cad-fetch"), "{e}");
        c.patch("0002-b.patch", Some("two"));
        check().unwrap();
        // One that was fetched before they were kept cannot tell.
        fs::remove_dir_all(src.join(".patches")).unwrap();
        check().unwrap_err();

        c.write("third_party/solidcraft/src/.stamp", "key=1\ncommit=abd\n");
        assert!(check().unwrap_err().contains("holds abd"));
    }

    #[test]
    fn this_checkout_has_a_name() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let by = Identity::read(&root).unwrap();
        assert_eq!(by.commit.len(), 40);
        assert!(by.tag.starts_with('v') && by.revision > 0);
        // What a build script has to be run again for is there.
        assert!(by.from.len() == 3 && by.from.iter().all(|p| p.exists()));
    }
}
