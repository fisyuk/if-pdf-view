//! The running copies of the program see one another.

use ifpdf_view_updates::running::Running;

/// Neither of two copies is alone, also after the other was refused; the last one is.
#[test]
fn two_copies() {
    let name = format!("ifpdf-view-running-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let first = Running::begin(&folder);
    let second = Running::begin(&folder);
    assert!(!first.alone());
    assert!(!second.alone());
    drop(first);
    assert!(second.alone());
    drop(second);
    std::fs::remove_dir_all(folder).unwrap();
}
