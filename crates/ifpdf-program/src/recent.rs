//! The files of File › Open Recent: the last ten files
//! opened from a path, the newest first, and the changes a run made to them. No disk here: the
//! Window's store reads `recent.json`, applies a run's changes to what it holds by
//! [`merged`] and writes it, so two running copies lose nothing.

use std::collections::HashMap;
use std::path::{Component, MAIN_SEPARATOR, Path};

use serde_json::{Value, json};

/// The most files listed.
pub const RECENT_MOST: usize = 10;

/// The recent files, the newest first, at most [`RECENT_MOST`], each once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent {
    files: Vec<String>,
}

/// One change of the list, as a run makes it and the store applies it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecentChange {
    /// A file opened from this absolute path.
    Opened(String),
    /// File › Open Recent › Clear Menu.
    Cleared,
}

impl Recent {
    /// The paths, the newest first.
    pub fn files(&self) -> &[String] {
        &self.files
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Applies one change: a file opened goes first, once; the one past [`RECENT_MOST`] goes.
    pub fn apply(&mut self, change: &RecentChange) {
        match change {
            RecentChange::Opened(path) => {
                self.files.retain(|file| file != path);
                self.files.insert(0, path.clone());
                self.files.truncate(RECENT_MOST);
            }
            RecentChange::Cleared => self.files.clear(),
        }
    }

    /// The list of `{"version": 1, "files": [<path>, …]}`; `None` for a text not of that form.
    /// An entry that is not a string is dropped alone, and so is a repeated one.
    pub fn from_json(text: &str) -> Option<Recent> {
        let value: Value = serde_json::from_str(text).ok()?;
        let entries = value.as_object()?.get("files")?.as_array()?;
        let mut files: Vec<String> = Vec::new();
        for path in entries.iter().filter_map(Value::as_str) {
            if !path.is_empty() && !files.iter().any(|file| file == path) {
                files.push(path.to_string());
            }
        }
        files.truncate(RECENT_MOST);
        Some(Recent { files })
    }

    /// Leaves the files `keeps` says yes to.
    #[doc(hidden)]
    pub fn keep(&mut self, keeps: impl Fn(&str) -> bool) {
        self.files.retain(|file| keeps(file));
    }

    /// The text of `recent.json`.
    pub fn to_json(&self) -> String {
        let value = json!({ "version": 1, "files": self.files });
        serde_json::to_string_pretty(&value).unwrap_or_default() + "\n"
    }

    /// Each file's title in the menu with its path, in the list's order: the file's name; where
    /// two or more files share a name, " — " and the fewest last folders that tell them apart,
    /// joined by the system's separator. A file whose folders run out shows its whole parent
    /// path, so the count stops at the group's most folders and the search ends.
    pub fn titles(&self) -> Vec<(String, String)> {
        let names: Vec<String> = self.files.iter().map(|file| name(file)).collect();
        let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, name) in names.iter().enumerate() {
            groups.entry(name.as_str()).or_default().push(index);
        }
        let mut titles = names.clone();
        for members in groups.values().filter(|members| members.len() > 1) {
            let folders: Vec<(Vec<String>, String)> = members
                .iter()
                .filter_map(|&index| self.files.get(index))
                .map(|file| folders(file))
                .collect();
            let most = folders.iter().map(|(names, _)| names.len()).max();
            let mut told = Vec::new();
            for count in 1..=most.unwrap_or(0) + 1 {
                told = folders
                    .iter()
                    .map(|(names, whole)| match names.len().checked_sub(count) {
                        Some(from) => names.get(from..).unwrap_or_default().join(SEPARATOR),
                        None => whole.clone(),
                    })
                    .collect();
                let mut seen = told.clone();
                seen.sort();
                seen.dedup();
                if seen.len() == told.len() {
                    break;
                }
            }
            for (&index, folders) in members.iter().zip(told) {
                if let Some(title) = titles.get_mut(index) {
                    *title = format!("{title} — {folders}");
                }
            }
        }
        titles.into_iter().zip(self.files.iter().cloned()).collect()
    }
}

/// The system's separator of folders, as a text.
const SEPARATOR: &str = match MAIN_SEPARATOR {
    '\\' => "\\",
    _ => "/",
};

/// The file's name; the whole path when it has none.
fn name(file: &str) -> String {
    Path::new(file).file_name().map_or_else(
        || file.to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The names of the folders a file stands in, from the root's down, and its whole parent path,
/// root, drive or server included.
fn folders(file: &str) -> (Vec<String>, String) {
    let parent = Path::new(file).parent().unwrap_or(Path::new(""));
    let names = parent
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    (names, parent.to_string_lossy().into_owned())
}

/// What a read of `recent.json` gives with a run's `changes` applied in order: no file, or a
/// text not of the form, is an empty list; any other read error is `None`, so the caller skips
/// the write and keeps its changes: a passing error must not empty the list.
pub fn merged(read: std::io::Result<String>, changes: &[RecentChange]) -> Option<Recent> {
    let mut recent = match read {
        Ok(text) => Recent::from_json(&text).unwrap_or_default(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Recent::default(),
        Err(_) => return None,
    };
    for change in changes {
        recent.apply(change);
    }
    Some(recent)
}

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};

    use super::{Recent, RecentChange, merged};

    fn opened(path: &str) -> RecentChange {
        RecentChange::Opened(path.to_string())
    }

    fn list(paths: &[&str]) -> Recent {
        let mut recent = Recent::default();
        for path in paths.iter().rev() {
            recent.apply(&opened(path));
        }
        recent
    }

    fn titles(paths: &[&str]) -> Vec<String> {
        list(paths).titles().into_iter().map(|(t, _)| t).collect()
    }

    /// the order, the bound, a file opened again, the clearing; the merge of a run's
    /// changes with what a read gives; the stored form; the titles that tell files apart.
    #[test]
    fn the_recent_list() {
        let mut recent = Recent::default();
        for n in 1..=11 {
            recent.apply(&opened(&format!("/{n}")));
        }
        let expected: Vec<String> = (2..=11).rev().map(|n| format!("/{n}")).collect();
        assert_eq!(
            recent.files(),
            expected,
            "the newest first, the eleventh gone"
        );
        recent.apply(&opened("/3"));
        assert_eq!(recent.files()[0], "/3", "a file opened again goes first");
        assert_eq!(recent.files().len(), 10, "and is not listed twice");
        recent.apply(&RecentChange::Cleared);
        assert!(recent.is_empty());

        let changes = [opened("/4")];
        let stored = list(&["/3", "/1", "/2"]).to_json();
        assert_eq!(
            merged(Ok(stored), &changes).map(|r| r.files().to_vec()),
            Some(vec!["/4".into(), "/3".into(), "/1".into(), "/2".into()]),
            "another copy's files are kept"
        );
        for read in [
            Err(Error::from(ErrorKind::NotFound)),
            Ok("not json".to_string()),
        ] {
            assert_eq!(
                merged(read, &changes).map(|r| r.files().to_vec()),
                Some(vec!["/4".to_string()]),
                "no file, or a text not of the form, is an empty list"
            );
        }
        assert_eq!(
            merged(Err(Error::from(ErrorKind::PermissionDenied)), &changes),
            None,
            "a passing read error skips the write"
        );

        let recent = list(&["/a", "/b"]);
        assert_eq!(Recent::from_json(&recent.to_json()), Some(recent));
        assert_eq!(
            Recent::from_json(r#"{"version": 1, "files": ["/a", 7, "/b"]}"#),
            Some(list(&["/a", "/b"])),
            "an entry that is not a string is dropped alone"
        );
        assert_eq!(Recent::from_json("not json"), None);

        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(titles(&["/p/a.pdf"]), ["a.pdf"]);
        assert_eq!(
            titles(&["/p/x/l.pdf", "/p/y/l.pdf"]),
            ["l.pdf — x", "l.pdf — y"]
        );
        assert_eq!(
            titles(&["/p/a/x/l.pdf", "/p/b/x/l.pdf"]),
            [format!("l.pdf — a{sep}x"), format!("l.pdf — b{sep}x")]
        );
        assert_eq!(
            titles(&["/x/l.pdf", "/a/x/l.pdf"]),
            ["l.pdf — /x".to_string(), format!("l.pdf — a{sep}x")],
            "a file whose folders run out shows its whole parent path"
        );
        #[cfg(windows)]
        assert_eq!(
            titles(&[r"C:\x\l.pdf", r"D:\x\l.pdf"]),
            [r"l.pdf — C:\x", r"l.pdf — D:\x"],
            "the drive tells them apart"
        );
        assert_eq!(
            list(&["/p/a.pdf"]).titles(),
            [("a.pdf".to_string(), "/p/a.pdf".to_string())],
            "each title with its path"
        );
    }
}
