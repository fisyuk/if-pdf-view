//! What a platform needs beyond the windowing layer.

#[cfg(any(target_os = "macos", target_os = "windows", test))]
pub(crate) mod access_list;
pub(crate) mod alt_hold;
pub(crate) mod browse;
pub(crate) mod display;
#[cfg(target_os = "linux")]
pub(crate) mod flatpak;
pub(crate) mod layout;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
pub(crate) mod memory;
pub(crate) mod motion;
#[cfg(target_os = "linux")]
pub(crate) mod notification;
pub(crate) mod over;
pub(crate) mod package;
#[cfg(target_os = "windows")]
pub(crate) mod pipe;
pub(crate) mod pointer;
pub(crate) mod pressure;
#[cfg(target_os = "windows")]
pub(crate) mod priority;
pub(crate) mod replace;
pub(crate) mod reveal;
pub(crate) mod screen_color;
#[cfg(target_os = "linux")]
pub(crate) mod session_bus;
#[cfg(target_os = "macos")]
pub(crate) mod socket;
pub(crate) mod system;
#[cfg(target_os = "linux")]
pub(crate) mod wayland;
#[cfg(target_os = "windows")]
pub(crate) mod window_dc;
#[cfg(target_os = "windows")]
pub(crate) mod windows;

/// The Flatpak sandbox the program runs in, by the file Flatpak writes there; none outside one.
pub(crate) fn sandbox() -> Option<ifpdf_view_commands::Sandbox> {
    #[cfg(target_os = "linux")]
    {
        let info = std::fs::read_to_string(flatpak::INFO).ok()?;
        Some(ifpdf_view_commands::Sandbox::new(
            info,
            std::env::home_dir(),
        ))
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// The local paths of a `text/uri-list`: the path
/// bytes of each `file:` URI whose host is empty or `localhost` (RFC 8089, section 2), and every
/// other line with the number of paths before it. Lines end in CRLF, LF accepted too; a line starting with `#` is a
/// comment (RFC 2483, section 5); `%XX` is the byte XX, with no UTF-8 decoding and no `+` for a
/// space (RFC 3986, 2.1).
#[cfg(any(target_os = "linux", test))]
pub(crate) fn uri_list_paths(bytes: &[u8]) -> (Vec<Vec<u8>>, Vec<(usize, String)>) {
    let mut paths = Vec::new();
    let mut ignored = Vec::new();
    for line in bytes.split(|&byte| byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        match local_path(line) {
            Some(path) => paths.push(path),
            None => ignored.push((paths.len(), String::from_utf8_lossy(line).into_owned())),
        }
    }
    (paths, ignored)
}

/// The path of a local `file:` URI, decoded; `None` for any other line.
#[cfg(any(target_os = "linux", test))]
fn local_path(uri: &[u8]) -> Option<Vec<u8>> {
    let (scheme, rest) = uri.split_at_checked(b"file://".len())?;
    if !scheme.eq_ignore_ascii_case(b"file://") {
        return None;
    }
    let slash = rest.iter().position(|&byte| byte == b'/')?;
    let (host, path) = rest.split_at(slash);
    if !(host.is_empty() || host.eq_ignore_ascii_case(b"localhost")) {
        return None;
    }
    decoded(path)
}

/// The bytes of a part of a URI; `None` for a `%` with no two digits after it.
#[cfg(any(target_os = "linux", test))]
fn decoded(part: &[u8]) -> Option<Vec<u8>> {
    let mut decoded = Vec::with_capacity(part.len());
    let mut bytes = part.iter();
    while let Some(&byte) = bytes.next() {
        if byte == b'%' {
            let high = hex(*bytes.next()?)?;
            let low = hex(*bytes.next()?)?;
            decoded.push(high << 4 | low);
        } else {
            decoded.push(byte);
        }
    }
    Some(decoded)
}

/// The name a message gives a URI that is no local file: its last part, decoded.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn uri_name(uri: &str) -> String {
    let uri = uri.trim_end_matches('/');
    let last = uri.rsplit('/').next().unwrap_or(uri);
    decoded(last.as_bytes()).map_or_else(
        || last.to_string(),
        |name| String::from_utf8_lossy(&name).into_owned(),
    )
}

#[cfg(any(target_os = "linux", test))]
fn hex(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}

#[cfg(test)]
mod tests {
    use super::{uri_list_paths, uri_name};

    /// a dropped name decoded byte for byte, a CR not kept, `+` not a space, and a remote
    /// file not taken as a local path.
    #[test]
    fn uri_list_paths_takes_local_files_byte_for_byte() {
        // The Cyrillic copy's name, from its code points.
        let cyrillic = "\u{43e}\u{431}\u{440}\u{430}\u{437}\u{435}\u{446}.pdf";
        let encoded: String = cyrillic
            .bytes()
            .map(|byte| match byte {
                b'.' | b'a'..=b'z' => char::from(byte).to_string(),
                other => format!("%{other:02X}"),
            })
            .collect();
        let input = format!(
            "# dropped from Files\r\n\
             file:///home/u/a%20b.pdf\r\n\
             file://localhost/x.pdf\n\
             file:///home/view/v12/drop1/{encoded}\r\n\
             file:///tmp/%FF.pdf\r\n\
             file:///tmp/a+b.pdf\r\n\
             http://example.com/x.pdf\r\n\
             file://otherhost/y.pdf\r\n\
             \r\n"
        );
        let (paths, ignored) = uri_list_paths(input.as_bytes());
        let expected: Vec<Vec<u8>> = vec![
            b"/home/u/a b.pdf".to_vec(),
            b"/x.pdf".to_vec(),
            format!("/home/view/v12/drop1/{cyrillic}").into_bytes(),
            b"/tmp/\xFF.pdf".to_vec(),
            b"/tmp/a+b.pdf".to_vec(),
        ];
        assert_eq!(paths, expected);
        assert_eq!(
            ignored,
            vec![
                (5, "http://example.com/x.pdf".to_string()),
                (5, "file://otherhost/y.pdf".to_string())
            ]
        );
    }

    /// the name a message gives a file that is not on this computer. Defect: the
    /// message shows a raw address.
    #[test]
    fn a_file_on_a_server_is_named_by_its_last_part() {
        for (uri, name) in [
            ("sftp://host/a%20b.pdf", "a b.pdf"),
            ("smb://host/share/My%20Jobs/", "My Jobs"),
        ] {
            assert_eq!(uri_name(uri), name, "{uri}");
        }
    }
}
