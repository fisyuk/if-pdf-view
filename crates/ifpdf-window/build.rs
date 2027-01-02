//! The build script of the crate of the windows: in a release build with no commit given, the commit git
//! tells (`src/source.rs`), for the About window, the timing log and a report.

use std::path::Path;

#[path = "src/source.rs"]
mod source;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/source.rs");
    name_commit()
}

/// Gives the crate `IFPDF_VIEW_SOURCE`, the commit of the workspace. Only for a release build: a
/// debug build would run this script and compile the crate anew at every changed file.
///
///
fn name_commit() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-env-changed=IFPDF_VIEW_COMMIT");
    let given = std::env::var_os("IFPDF_VIEW_COMMIT").is_some_and(|commit| !commit.is_empty());
    if given || std::env::var("PROFILE").as_deref() != Ok("release") {
        return Ok(());
    }
    let crate_folder = std::env::var("CARGO_MANIFEST_DIR")?;
    let root = (Path::new(&crate_folder).ancestors().nth(2))
        .ok_or("the crate stands in <workspace>/crates/")?;
    for path in source::watched(root) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    if let Some(commit) = source::commit(root) {
        println!("cargo:rustc-env=IFPDF_VIEW_SOURCE={commit}");
    }
    Ok(())
}
