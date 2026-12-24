//! The build script of ifPDF View: on Windows, the program's icon and version resources,
//! compiled from `windows/ifpdf-view.rc` and linked into the
//! `ifpdf-view` binary only.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    // The build dependency follows the build host, the resources the target: both must be Windows.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources()?;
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
