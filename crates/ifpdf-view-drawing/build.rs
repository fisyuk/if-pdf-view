//! The engine's rev for the disk store's folder: the 40 hex
//! digits after `#` of the source of `ifpdf-preview` in the workspace's `Cargo.lock`, as
//! `IFPDF_ENGINE_REV`. None found: the build fails, so tiles of another engine are never served.

use std::path::Path;

fn main() {
    // Read as the script runs: a build folder shared by several copies of the source keeps one
    // script for all, and `env!` would name the copy that compiled it.
    let folder = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default();
    let lock = Path::new(&folder).join("../../Cargo.lock");
    println!("cargo:rerun-if-changed={}", lock.display());
    let text = std::fs::read_to_string(&lock).unwrap_or_default();
    let rev = text
        .split("[[package]]")
        .find(|package| package.contains("\nname = \"ifpdf-preview\"\n"))
        .and_then(|package| package.lines().find(|line| line.starts_with("source = ")))
        .and_then(|source| source.trim_end_matches('"').rsplit_once('#'))
        .map(|(_, rev)| rev.to_string())
        .filter(|rev| rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit()));
    match rev {
        Some(rev) => println!("cargo:rustc-env=IFPDF_ENGINE_REV={rev}"),
        None => {
            eprintln!("no git rev of ifpdf-preview in {}", lock.display());
            std::process::exit(1);
        }
    }
}
