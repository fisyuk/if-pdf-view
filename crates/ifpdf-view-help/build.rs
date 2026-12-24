//! Compiles the help tree `help/` and the What's New entries `news/` into the crate:
//! every file by
//! `include_bytes!` of its absolute path, so the program reads no file at run time, and each
//! entry with the build and the date git gives it. A missing folder counts as empty.
//!
//! The build and the date of an entry: the commit that first added the file, followed through
//! its renames (the entries moved here from another folder), its commit time, and the number of
//! commits that lead to it.
//! No git, or a file git does not hold: undated. When
//! `IFPDF_VIEW_BUILD` is set, git must count exactly that many commits to `HEAD`, else the build
//! fails: a release never ships undated or misdated entries.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[path = "src/dating.rs"]
mod dating;

use dating::{Git, NEWS};

fn main() -> Result<(), String> {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("no CARGO_MANIFEST_DIR")?);
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("no OUT_DIR")?);
    let root = manifest
        .parent()
        .and_then(Path::parent)
        .ok_or("the crate stands in <workspace>/crates/")?
        .to_path_buf();
    let help = manifest.join("help");
    let news = manifest.join("news");
    println!("cargo::rerun-if-env-changed=IFPDF_VIEW_BUILD");
    watch(&help);
    watch(&news);

    let pages = files(&help);
    let entries = files(&news);
    let build = env::var("IFPDF_VIEW_BUILD").ok().filter(|b| !b.is_empty());
    let git = Git { root: &root };
    if let Some(build) = &build {
        match git.count("HEAD") {
            Some(count) if count.to_string() == *build => {}
            Some(count) => {
                return Err(format!(
                    "IFPDF_VIEW_BUILD is {build}, but git counts {count} commits to HEAD: the \
                     What's New entries would be misdated"
                ));
            }
            None => {
                return Err(format!(
                    "IFPDF_VIEW_BUILD is {build}, but git gives no count of commits to HEAD: \
                     the What's New entries would be undated (a clone without the history?)"
                ));
            }
        }
    }
    let added = git.added("HEAD");

    let mut code = String::from(
        "/// Every file of `help/`: its path under `help/` and its bytes.\n\
         pub(crate) static HELP_FILES: &[(&str, &[u8])] = &[\n",
    );
    for (name, path) in &pages {
        code.push_str(&format!(
            "    ({name:?}, include_bytes!({:?})),\n",
            path.display().to_string()
        ));
    }
    code.push_str(
        "];\n\n/// Every entry of `news/`: its path under it, its bytes, and the build and the date \
         git gives it.\npub(crate) static ENTRY_FILES: &[crate::BuiltEntry] = &[\n",
    );
    for (name, path) in &entries {
        let dated = added
            .get(&format!("{NEWS}{name}"))
            .map_or("None".to_string(), |(build, date)| {
                format!("Some(({build}, {date:?}))")
            });
        code.push_str(&format!(
            "    ({name:?}, include_bytes!({:?}), {dated}),\n",
            path.display().to_string()
        ));
    }
    code.push_str("];\n");
    fs::write(out.join("files.rs"), code).map_err(|e| format!("writing files.rs: {e}"))
}

/// Tells Cargo to watch `path`, else its nearest existing parent, so a created folder is seen.
fn watch(path: &Path) {
    let mut at = path;
    while !at.exists() {
        match at.parent() {
            Some(parent) => at = parent,
            None => return,
        }
    }
    println!("cargo::rerun-if-changed={}", at.display());
}

/// Every regular file under `dir`, by its path under `dir` with `/` between the parts, sorted.
/// A missing folder holds none.
fn files(dir: &Path) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((at, prefix)) = stack.pop() {
        let Ok(list) = fs::read_dir(&at) else {
            continue;
        };
        for item in list.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let path = item.path();
            let Ok(kind) = item.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push((path, format!("{prefix}{name}/")));
            } else if kind.is_file() {
                out.insert(format!("{prefix}{name}"), path);
            }
        }
    }
    out
}
