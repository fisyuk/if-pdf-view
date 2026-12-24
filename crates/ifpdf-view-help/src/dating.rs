//! When a What's New entry came: the build and the date git gives it. One piece of code for the
//! crate's build script and for the signing tool of the updates,
//! which both take this file by its path, so the
//! window of an update and the page What's New date an entry alike. No module of the crate itself.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

/// The entries' folder, from the repository's root.
pub const NEWS: &str = "crates/ifpdf-view-help/news/";

/// The git of the repository at `root`.
pub struct Git<'a> {
    pub root: &'a Path,
}

impl Git<'_> {
    /// What `git <args>` prints; none when it fails.
    pub fn run(&self, args: &[&str]) -> Option<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(self.root)
            .args(["-c", "core.quotePath=false"])
            .args(args)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// The number of commits that lead to `commit`.
    pub fn count(&self, commit: &str) -> Option<u32> {
        self.run(&["rev-list", "--count", commit])?
            .trim()
            .parse()
            .ok()
    }

    /// Each file under [`NEWS`] that a commit up to `commit` added, with that commit's count and
    /// date: its first addition, followed through its renames. One walk of the whole history,
    /// oldest first, so a rename into the folder from anywhere is seen.
    pub fn added(&self, commit: &str) -> BTreeMap<String, (u32, String)> {
        let mut out = BTreeMap::new();
        let Some(log) = self.run(&[
            "log",
            "--reverse",
            "-M",
            "--diff-filter=AR",
            "--name-status",
            "--format=@%H %cI",
            commit,
        ]) else {
            return out;
        };
        // Every path git added or renamed to, with the commit and date of its first addition.
        let mut first: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
        let mut commit: Option<(&str, &str)> = None;
        for line in log.lines() {
            if let Some(head) = line.strip_prefix('@') {
                commit = head
                    .split_once(' ')
                    .map(|(sha, time)| (sha, time.get(..10).unwrap_or(time)));
                continue;
            }
            let Some(this) = commit else { continue };
            let mut fields = line.split('\t');
            match (fields.next(), fields.next(), fields.next()) {
                (Some("A"), Some(path), None) => {
                    first.entry(path).or_insert(this);
                }
                (Some(status), Some(from), Some(to)) if status.starts_with('R') => {
                    let origin = first.remove(from).unwrap_or(this);
                    first.entry(to).or_insert(origin);
                }
                _ => {}
            }
        }
        let mut counts: BTreeMap<&str, Option<u32>> = BTreeMap::new();
        for (path, (sha, date)) in first {
            if path.starts_with(NEWS)
                && let Some(count) = *counts.entry(sha).or_insert_with(|| self.count(sha))
            {
                out.insert(path.to_string(), (count, date.to_string()));
            }
        }
        out
    }
}
