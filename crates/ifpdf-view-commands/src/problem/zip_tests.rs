//! A zip read by the system's own reader, for the tests of this crate and of its `tests/`.

/// An entry of a zip file as the system's own reader gives it: `tar -xOf` (bsdtar) on macOS
/// and Windows (on Windows by its full path, never a GNU tar of Git's, which reads no zip),
/// Python's `zipfile` on Linux.
pub(crate) fn system_unzip(zip: &std::path::Path, name: &str) -> Vec<u8> {
    let output = if cfg!(target_os = "linux") {
        std::process::Command::new("python3")
            .args(["-I", "-c"])
            .arg("import sys, zipfile; sys.stdout.buffer.write(zipfile.ZipFile(sys.argv[1]).read(sys.argv[2]))")
            .arg(zip)
            .arg(name)
            .output()
    } else {
        let tar = if cfg!(windows) {
            let root = std::env::var("SystemRoot").unwrap_or_else(|_| String::from(r"C:\Windows"));
            format!(r"{root}\System32\tar.exe")
        } else {
            String::from("/usr/bin/tar")
        };
        std::process::Command::new(tar)
            .arg("-xOf")
            .arg(zip)
            .arg(name)
            .output()
    };
    let output = output.expect("the system's zip reader runs");
    assert!(
        output.status.success(),
        "the system's reader refuses {name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// The entries' names of a zip in their order, as the system's own reader lists them.
pub(crate) fn system_list(zip: &std::path::Path) -> Vec<String> {
    let output = if cfg!(target_os = "linux") {
        std::process::Command::new("python3")
            .args(["-I", "-c"])
            .arg("import sys, zipfile; print('\\n'.join(zipfile.ZipFile(sys.argv[1]).namelist()))")
            .arg(zip)
            .output()
    } else {
        let tar = if cfg!(windows) {
            let root = std::env::var("SystemRoot").unwrap_or_else(|_| String::from(r"C:\Windows"));
            format!(r"{root}\System32\tar.exe")
        } else {
            String::from("/usr/bin/tar")
        };
        std::process::Command::new(tar).arg("-tf").arg(zip).output()
    };
    let output = output.expect("the system's zip reader runs");
    assert!(output.status.success(), "the system's reader lists the zip");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}
