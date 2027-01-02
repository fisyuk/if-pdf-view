//! The commit a build is made of, asked of git by the crate's build script, which takes this file by
//! its path; the crate itself has it for the test alone.

use std::path::{Path, PathBuf};
use std::process::Command;

/// What goes into the program: a change of another file makes no other program.
const PARTS: [&str; 3] = ["crates", "Cargo.toml", "Cargo.lock"];

/// A file only View's own repository holds at this place.
const OURS: &str = "crates/ifpdf-view/build.rs";

/// What `git <args>` prints in `root`; none when it fails. It takes no optional lock, so a commit
/// made meanwhile is not refused, and asks the repository of `root`, not one a hook names.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
        command.env_remove(name);
    }
    let out = (command.arg("-C").arg(root).arg("--no-optional-locks"))
        .args(args)
        .output()
        .ok()?;
    let text = out.status.success().then_some(out.stdout)?;
    Some(String::from_utf8(text).ok()?.trim_end().to_string())
}

/// The commit of the workspace at `root`: 12 digits, `-dirty` after them, git's own mark
/// (<https://git-scm.com/docs/git-describe>, `--dirty`), when a tracked file of [`PARTS`] differs
/// from it. None without git, and where the sources stand in another project's repository, whose
/// commit is not theirs.
pub fn commit(root: &Path) -> Option<String> {
    // Empty at the top folder of a repository, the way down to `root` elsewhere.
    if !git(root, &["rev-parse", "--show-prefix"])?.is_empty() {
        return None;
    }
    git(root, &["cat-file", "-e", &format!("HEAD:{OURS}")])?;
    let head = git(root, &["rev-parse", "HEAD"])?;
    let short = head.get(..12)?;
    let status = ["status", "--porcelain", "--untracked-files=no", "--"];
    let changed = !git(root, &[&status[..], &PARTS[..]].concat())?.is_empty();
    Some(format!("{short}{}", if changed { "-dirty" } else { "" }))
}

/// The files and folders whose change may change [`commit`], those that exist: Cargo runs a script
/// at every build for a missing one. Not git's `index`, which a plain `git status` writes anew.
pub fn watched(root: &Path) -> Vec<PathBuf> {
    // `logs/HEAD` changes at each commit and checkout, also where the branch's ref is packed.
    let mut names = vec!["HEAD".to_string(), "logs/HEAD".to_string()];
    names.extend(git(root, &["symbolic-ref", "--quiet", "HEAD"]));
    let of_git = (names.iter()).filter_map(|name| git(root, &["rev-parse", "--git-path", name]));
    (PARTS.map(str::to_string).into_iter())
        .chain(of_git)
        .map(|path| root.join(path))
        .filter(|path| path.exists())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use super::{OURS, commit, watched};

    /// The commit is told, with the mark of a changed file only where that file goes into the
    /// program; none in a folder inside the repository, in a repository without our build script
    /// and in none.
    #[test]
    fn the_commit_of_our_own_sources() {
        let folder = format!("ifpdf-view-source-commit-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        let write = |path: &Path, text: &str| {
            std::fs::create_dir_all(path.parent().expect("its folder")).expect("the folder");
            std::fs::write(path, text).expect("the file");
        };
        let make = |root: &Path, args: &[&str]| {
            let mut git = Command::new("git");
            for who in ["AUTHOR", "COMMITTER"] {
                git.env(format!("GIT_{who}_NAME"), "Some One");
                git.env(format!("GIT_{who}_EMAIL"), "some@one.invalid");
            }
            let out = git.arg("-C").arg(root).args(args).output().expect("git");
            assert!(out.status.success(), "{args:?}: {out:?}");
            String::from_utf8(out.stdout).expect("text")
        };
        let made = |root: &Path, files: &[&str]| {
            for file in files {
                write(&root.join(file), "one");
            }
            make(root, &["init", "--quiet"]);
            make(root, &["add", "."]);
            let commit = [
                "commit",
                "--quiet",
                "--no-verify",
                "--no-gpg-sign",
                "-m",
                "one",
            ];
            make(root, &commit);
        };

        let root = folder.join("ours");
        made(&root, &[OURS, "Cargo.toml", "notes/a.md"]);
        let clean = make(&root, &["rev-parse", "HEAD"])[..12].to_string();
        assert_eq!(commit(&root), Some(clean.clone()));
        assert!(watched(&root).iter().any(|path| path.ends_with("HEAD")));
        assert!(watched(&root).iter().all(|path| path.exists()));
        write(&root.join("notes/a.md"), "two");
        write(&root.join("crates/new.rs"), "untracked");
        assert_eq!(commit(&root), Some(clean.clone()), "no part of the program");
        write(&root.join(OURS), "two");
        assert_eq!(commit(&root), Some(format!("{clean}-dirty")));

        // Our sources unpacked inside another project's repository, then as its own folder.
        write(&root.join("unpacked").join(OURS), "one");
        make(&root, &["add", "."]);
        make(
            &root,
            &[
                "commit",
                "--quiet",
                "--no-verify",
                "--no-gpg-sign",
                "-m",
                "two",
            ],
        );
        assert_eq!(commit(&root.join("unpacked")), None, "not the top folder");
        let other = folder.join("other");
        made(&other, &["Cargo.toml"]);
        write(&other.join(OURS), "one");
        assert_eq!(commit(&other), None, "another project's");
        let none = folder.join("none");
        write(&none.join(OURS), "one");
        assert_eq!(commit(&none), None, "no repository");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
