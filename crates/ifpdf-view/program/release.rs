//! The tests of the packages of ifPDF View: the release files of the three systems name the program, its
//! version and the types it opens as the program itself does.

use std::path::Path;

use crate::APP_ID;

/// the version in the bundle's `Info.plist`, kept by hand, is the program's.
#[test]
fn the_bundle_has_the_programs_version() {
    let plist = include_str!("../macos/Info.plist");
    let (_, after) =
        (plist.split_once("<key>CFBundleShortVersionString</key>")).expect("the bundle's version");
    let (_, value) = after.split_once("<string>").expect("its value");
    let (version, _) = value.split_once("</string>").expect("its end");
    assert_eq!(version, env!("CARGO_PKG_VERSION"));
}

/// each of the two bundles names the program's languages, in the program's order. The system
/// gives its own dialogs in the languages a bundle names alone.
#[test]
fn the_bundles_name_the_programs_languages() {
    for (file, plist) in [
        ("macos/Info.plist", include_str!("../macos/Info.plist")),
        (
            "macos/release/Info.plist",
            include_str!("../macos/release/Info.plist"),
        ),
    ] {
        let (_, after) = (plist.split_once("<key>CFBundleLocalizations</key>"))
            .unwrap_or_else(|| panic!("{file}: no CFBundleLocalizations"));
        let (array, _) = (after.split_once("</array>")).expect("a list of languages");
        let named: Vec<&str> = (array.split("<string>").skip(1))
            .filter_map(|rest| Some(rest.split_once("</string>")?.0))
            .collect();
        assert_eq!(named, ifpdf_view_commands::LANGUAGES, "{file}");
    }
}

/// the application ID is one in every release file that names it: the bundle identifier
/// of the release `Info.plist`, the name of the release desktop entry, the AppStream ID and the
/// Flatpak manifest's `app-id`. One changed alone, the
/// window no longer matches its entry, or the system keeps two records of the application.
/// The AppStream file's first release also carries the program's version.
#[test]
fn the_release_files_carry_the_app_id() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| {
        std::fs::read_to_string(crate_dir.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    };
    let between = |text: &str, after: &str, open: &str, close: &str| -> String {
        let (_, rest) = text
            .split_once(after)
            .unwrap_or_else(|| panic!("no {after}"));
        let (_, rest) = rest.split_once(open).unwrap_or_else(|| panic!("no {open}"));
        let (value, _) = rest
            .split_once(close)
            .unwrap_or_else(|| panic!("no {close}"));
        value.trim().to_string()
    };
    let plist = read("macos/release/Info.plist");
    let bundle = between(
        &plist,
        "<key>CFBundleIdentifier</key>",
        "<string>",
        "</string>",
    );
    assert_eq!(bundle, APP_ID, "the release Info.plist");
    // The release desktop entry: the one entry of `linux/` that is not the development one.
    let mut entries: Vec<String> = std::fs::read_dir(crate_dir.join("linux"))
        .expect("linux/")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".desktop") && !name.ends_with(".development.desktop"))
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        [format!("{APP_ID}.desktop")],
        "the release desktop entry"
    );
    let metainfo = read(&format!("linux/{APP_ID}.metainfo.xml"));
    assert_eq!(
        between(&metainfo, "<component", "<id>", "</id>"),
        APP_ID,
        "AppStream"
    );
    // The first AppStream release, written by hand, carries the program's one version.
    assert_eq!(
        between(&metainfo, "<release ", "version=\"", "\""),
        env!("CARGO_PKG_VERSION"),
        "the first AppStream release"
    );
    // The Flatpak manifest: the one file of `linux/flatpak/`, named after the ID it declares.
    let mut manifests: Vec<String> = std::fs::read_dir(crate_dir.join("linux/flatpak"))
        .expect("linux/flatpak/")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    manifests.sort();
    assert_eq!(manifests, [format!("{APP_ID}.yml")], "the Flatpak manifest");
    let manifest = read(&format!("linux/flatpak/{APP_ID}.yml"));
    assert_eq!(
        manifest
            .lines()
            .find_map(|line| line.strip_prefix("app-id:"))
            .map(str::trim),
        Some(APP_ID),
        "the Flatpak manifest's app-id"
    );
}

/// the release files of the three systems name the types View opens, PDF and DXF, both in
/// each, and offer View without making it the default of either.
#[test]
fn the_file_managers_offer_view_for_pdf_and_dxf() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| {
        std::fs::read_to_string(crate_dir.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    };
    let strings = |text: &str| -> Vec<String> {
        let rest = text.split("<string>").skip(1);
        rest.filter_map(|rest| Some(rest.split_once("</string>")?.0.to_string()))
            .collect()
    };

    let plist = read("macos/release/Info.plist");
    let after = |text: &str, key: &str| -> Vec<String> {
        let mark = format!("<key>{key}</key>");
        let rest = text.split(&mark).skip(1);
        rest.map(|rest| rest.trim_start().to_string()).collect()
    };
    let types = |key: &str| -> Vec<Vec<String>> {
        (after(&plist, key).iter())
            .map(|rest| strings(rest.split_once("</array>").expect("a list of types").0))
            .collect()
    };
    assert_eq!(types("LSItemContentTypes"), [["com.adobe.pdf"]]);
    assert_eq!(types("CFBundleTypeExtensions"), [["dxf"]]);
    let ranks = after(&plist, "LSHandlerRank");
    assert_eq!(ranks.len(), 2, "a type without a rank");
    for rank in &ranks {
        assert!(rank.starts_with("<string>Alternate</string>"), "a rank");
    }
    // A type declared for the extension would take it from the programs that declare another.
    assert!(!plist.contains("TypeDeclarations"));

    // What the installer writes for an extension its uninstaller takes away; neither touches the
    // extension's (Default) or the person's choice.
    let installer = read("windows/installer.nsi");
    let code: Vec<&str> = (installer.lines().map(str::trim))
        .filter(|line| !line.starts_with(';'))
        .collect();
    let inserted = |of: &str| -> Vec<Vec<&str>> {
        let calls =
            (code.iter()).filter_map(|line| line.strip_prefix("!insertmacro ")?.strip_prefix(of));
        calls
            .map(|call| call.split('"').skip(1).step_by(2).take(2).collect())
            .collect()
    };
    let written = inserted("OFFER_FOR ");
    let extensions: Vec<&str> = written.iter().map(|call| call[0]).collect();
    assert_eq!(extensions, [".pdf", ".dxf"], "the installer");
    assert_ne!(written[0][1], written[1][1], "one class for two types");
    assert_eq!(inserted("OFFER_NO_MORE_FOR "), written, "the uninstaller");
    for offer in [
        r#"WriteRegNone HKCU "${CLASSES}\${EXTENSION}\OpenWithProgids" "${PROGID}""#,
        r#"WriteRegStr HKCU "${CLASSES}\Applications\ifpdf-view.exe\SupportedTypes" "${EXTENSION}" """#,
        r#"WriteRegStr HKCU "${CAPABILITIES}\FileAssociations" "${EXTENSION}" "${PROGID}""#,
    ] {
        assert!(code.contains(&offer), "not written: {offer}");
    }
    // The key of an extension, by the macro's spelling or by its own, and what stands under it.
    let under_extension = |line: &str| -> Option<String> {
        let key = line.split('"').nth(1)?;
        let class = (key.strip_prefix(r"${CLASSES}\"))
            .or_else(|| key.strip_prefix(r"Software\Classes\"))?;
        let names = ["${EXTENSION}", ".pdf", ".dxf"];
        Some(
            names
                .iter()
                .find_map(|name| class.strip_prefix(name))?
                .to_string(),
        )
    };
    for line in &code {
        let under = under_extension(line);
        if line.starts_with("WriteReg") {
            let default = under.as_deref() == Some("") && line.split('"').nth(3) == Some("");
            assert!(!default && !line.contains("UserChoice"), "{line}");
        }
        if line.starts_with("DeleteRegKey") && under.is_some() {
            assert!(line.contains(" /ifempty "), "others' keys go too: {line}");
        }
    }

    for entry in [APP_ID, "dev.ifpdf.view.development"] {
        let entry = read(&format!("linux/{entry}.desktop"));
        let types = entry
            .lines()
            .find_map(|line| line.strip_prefix("MimeType="));
        assert_eq!(types, Some("application/pdf;image/vnd.dxf;"));
    }
    let metainfo = read(&format!("linux/{APP_ID}.metainfo.xml"));
    let types: Vec<&str> = (metainfo.split("<mediatype>").skip(1))
        .filter_map(|rest| Some(rest.split_once("</mediatype>")?.0))
        .collect();
    assert_eq!(types, ["application/pdf", "image/vnd.dxf"], "AppStream");
}
