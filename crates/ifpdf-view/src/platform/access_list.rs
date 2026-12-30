//! The access lists of the tiles next to a PDF: a new file is
//! made under the PDF's own list, so nothing that its folder hands down reaches it. The first entry
//! gives the writer everything: under a list that denies deleting, a file half written could be neither
//! renamed nor removed.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub(crate) use macos::Lists;
#[cfg(target_os = "windows")]
pub(crate) use windows::Lists;

/// The list of `file` as its system tells it.
#[cfg(all(test, any(target_os = "macos", target_os = "windows")))]
pub(crate) fn text(file: &std::path::Path) -> std::io::Result<Option<String>> {
    #[cfg(target_os = "macos")]
    return macos::list_of(file);
    #[cfg(target_os = "windows")]
    windows::list(&windows::open(file)?).map(Some)
}

/// The list of a new file next to a PDF whose own is `pdf`, as `acl_to_text` writes it, or which has
/// none: then the file's is empty. `writer` is the user's UUID. `no_inherit` keeps the folder's entries
/// away.
#[cfg(any(target_os = "macos", test))]
fn on_macos(pdf: Option<&str>, writer: &str) -> String {
    const HEAD: &str = "!#acl 1 no_inherit\n";
    let Some(pdf) = pdf else {
        return HEAD.to_string();
    };
    // The first line is the version and the flags of the PDF's own list.
    let entries = pdf.split_once('\n').map_or("", |(_, entries)| entries);
    format!(
        "{HEAD}user:{writer}:::allow:read,write,execute,delete,append,readattr,writeattr,\
         readextattr,writeextattr,readsecurity,writesecurity,chown\n{entries}"
    )
}

/// The list of a new file next to a PDF whose descriptor's text is `pdf`
/// (<https://learn.microsoft.com/en-us/windows/win32/secauthz/security-descriptor-string-format>);
/// `None` where that lets everyone do everything. It is protected (`P`), and no entry of it counts as
/// inherited (`ID`). The writer is the file's owner (`OW`), for a share entered with another account does
/// not know the user's own `sid`; and that, for a file made as administrator may belong to a group.
#[cfg(any(target_os = "windows", test))]
fn on_windows(pdf: &str, sid: &str) -> Option<String> {
    let list = &pdf[pdf.find("D:")? + 2..];
    let (flags, mut left) = list.split_at(list.find('(').unwrap_or(list.len()));
    if flags.contains("NO_ACCESS_CONTROL") {
        return None;
    }
    let mut made = format!("D:P(A;;FA;;;OW)(A;;FA;;;{sid})");
    while let Some(length) = entry(left) {
        let (entry, rest) = left.split_at(length);
        left = rest;
        let mut fields = entry.splitn(3, ';');
        let (kind, marks) = (fields.next()?, fields.next()?);
        // Each mark has two letters.
        let own = (marks.as_bytes().chunks(2))
            .filter(|mark| *mark != b"ID")
            .flatten();
        made.push_str(kind);
        made.push(';');
        made.extend(own.map(|byte| char::from(*byte)));
        made.push(';');
        made.push_str(fields.next()?);
    }
    Some(made)
}

/// The length of the entry at the start of `text`, up to its own closing bracket: a condition in it has
/// brackets and quoted texts of its own.
#[cfg(any(target_os = "windows", test))]
fn entry(text: &str) -> Option<usize> {
    if !text.starts_with('(') {
        return None;
    }
    let (mut depth, mut quoted) = (0_u32, false);
    for (at, letter) in text.char_indices() {
        match letter {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{on_macos, on_windows};

    /// the writer stands first, the PDF's entries follow in their order, and nothing is
    /// taken from the folder.
    #[test]
    fn the_list_of_a_new_file() {
        let uuid = "FFFFEEEE-DDDD-CCCC-BBBB-AAAA000001F5";
        let deny = "group:ABCDEFAB-CDEF-ABCD-EFAB-CDEF0000000C:everyone:12:deny,inherited:delete\n";
        let list = on_macos(Some(&format!("!#acl 1 defer_inherit\n{deny}")), uuid);
        let lines: Vec<&str> = list.lines().collect();
        assert_eq!(lines[0], "!#acl 1 no_inherit");
        assert!(lines[1].starts_with(&format!("user:{uuid}:::allow:")));
        assert!(lines[1].contains("delete") && lines[1].contains("write"));
        assert_eq!(lines[2..], [deny.trim_end()]);
        assert_eq!(on_macos(None, uuid), "!#acl 1 no_inherit\n");

        let sid = "S-1-5-21-1-2-3-1001";
        let writer = format!("D:P(A;;FA;;;OW)(A;;FA;;;{sid})");
        for (pdf, entries) in [
            (
                "D:AI(A;ID;FA;;;SY)(A;OICIID;0x1200a9;;;BU)",
                "(A;;FA;;;SY)(A;OICI;0x1200a9;;;BU)",
            ),
            (
                "O:BAD:PAI(D;;SD;;;WD)(A;;FR;;;AU)",
                "(D;;SD;;;WD)(A;;FR;;;AU)",
            ),
            (
                r#"D:(XA;ID;FX;;;WD;(@User.Title=="a) (b" && (Member_of {SID(BA)})))(A;ID;FR;;;BA)"#,
                r#"(XA;;FX;;;WD;(@User.Title=="a) (b" && (Member_of {SID(BA)})))(A;;FR;;;BA)"#,
            ),
            // An empty list lets nobody in.
            ("D:P", ""),
        ] {
            assert_eq!(
                on_windows(pdf, sid),
                Some(format!("{writer}{entries}")),
                "{pdf}"
            );
        }
        for open in ["", "D:NO_ACCESS_CONTROL"] {
            assert_eq!(on_windows(open, sid), None, "{open}");
        }
    }
}
