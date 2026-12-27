//! The build script of ifPDF View: on Windows, the program's icon and version resources,
//! compiled from `windows/ifpdf-view.rc` and linked into the
//! `ifpdf-view` binary only. In a release build with no commit given, the commit git tells
//! (`src/source.rs`), for the About window, the timing log and a report.

use std::path::Path;

#[path = "src/source.rs"]
mod source;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/source.rs");
    name_commit()?;
    // The build dependency follows the build host, the resources the target: both must be Windows.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources()?;
    }
    Ok(())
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

/// The resource script with the crate's version as macros: three numbers for the fixed part of
/// the version resource, and the version as text for its strings.
#[cfg(windows)]
fn windows_resources() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=windows/ifpdf-view.rc");
    println!("cargo:rerun-if-changed=icons/ifpdf-view.ico");
    let var = |name: &str| std::env::var(name);
    let macros = [
        format!("VERSION_MAJOR={}", var("CARGO_PKG_VERSION_MAJOR")?),
        format!("VERSION_MINOR={}", var("CARGO_PKG_VERSION_MINOR")?),
        format!("VERSION_PATCH={}", var("CARGO_PKG_VERSION_PATCH")?),
        format!("VERSION_TEXT=\"{}\"", var("CARGO_PKG_VERSION")?),
    ];
    embed_resource::compile_for("windows/ifpdf-view.rc", ["ifpdf-view"], &macros)
        .manifest_required()?;
    Ok(())
}
