





use std::path::Path;

use ifpdf_view_commands::{Registrar, ViewExtension};
use ifpdf_view_help::{Added, Help, functions};

fn registrar() -> Registrar {
    let mut registrar = Registrar::new();
    registrar
        .add(&ViewExtension)
        .expect("View's extension registers");
    registrar
}

/// The files of a tree under `tests/fixtures/<name>`, by their paths in it.
fn fixture(name: &str) -> Vec<(String, Vec<u8>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let mut files = Vec::new();
    let mut folders = vec![root.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("the fixture folder") {
            let path = entry.expect("a fixture file").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(&root).expect("under the root");
                let name = name.to_string_lossy().replace('\\', "/");
                files.push((name, std::fs::read(&path).expect("a fixture file")));
            }
        }
    }
    files
}

/// The rules on the fixture tree `rules`: a group message covered, a `{menu:}` of a command with
/// no menu place, a tool of the coverage set without a page, and what the addresses of the site
/// refuse (unequal headings, an old id that is a page or stands in two, the page `pictures`) are
/// each told; the rest passes.
#[test]
fn rules() {
    let registrar = registrar();
    let files = fixture("rules");
    let files: Vec<(&str, &[u8])> = (files.iter())
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let help = Help::new(&files, &[]);
    let covered = [
        "tool:view.hand".to_string(),
        "tool:view.magnifier".to_string(),
    ];
    let found = help.check(&registrar, &covered);
    let expected = [
        "en/find.md: covers `check:group.find`",
        "en/find.md: `{menu:app.language}`: the command has no menu place",
        "ru/find.md: `{menu:app.language}`: the command has no menu place",
        "`tool:view.magnifier` is covered by 0 pages",
        "ru/hand.md: 0 headings, not 1",
        "en/find.md: `was` names `hand`, which is a page",
        "en/hand.md: `was` names `seek`, as en/find.md does",
        "en/pictures.md: `pictures` is no page id",
    ];
    for needle in expected {
        assert_eq!(
            found.iter().filter(|p| p.contains(needle)).count(),
            1,
            "{needle}: {found:#?}"
        );
    }
    assert_eq!(found.len(), expected.len(), "{found:#?}");
}

/// The rules on the shipped tree and entries, with the coverage of every tool, panel and check of
/// View. Red until the help writer's step writes the tree.
#[test]
fn shipped() {
    let registrar = registrar();
    let help = Help::builtin();
    let found = help.check(&registrar, &functions(&registrar));
    assert!(found.is_empty(), "{} problems: {found:#?}", found.len());
}



#[test]
fn added() {
    let registrar = registrar();
    let covered = functions(&registrar);
    let whole: Added = Added {
        by: "works.plans",
        pages: &[
            (
                "en/plans.md",
                b"---\nrelated: inks\n---\n# Plans\n\nBy {cmd:view.zoom.in}.\n\n{scene:inkspector}\n",
            ),
            (
                "ru/plans.md",
                b"# Plans\n\nBy {cmd:view.zoom.in}.\n\n{scene:inkspector}\n",
            ),
        ],
        entries: &[],
        contents: &[(Some("inks"), "  plans\n")],
        diagrams: &[],
    };
    let of = |added: &[Added]| {
        let help = Help::joined(added).expect("they join");
        help.check(&registrar, &covered)
    };
    assert_eq!(of(&[whole]), Vec::<String>::new());

    let broken = Added {
        by: "works.boards",
        pages: &[
            (
                "en/boards.md",
                b"---\nrelated: gone\n---\n# Boards\n\nBy {cmd:works.gone}.\n\n{scene:lost}\n",
            ),
            ("ru/boards.md", b"# Boards\n\nA board.\n"),
            ("en/sizes.md", b"# Sizes\n\nA size.\n"),
            ("en/rules.md", b"# Rules\n\nA rule.\n"),
            ("ru/rules.md", b"# Rules\n\nA rule.\n"),
        ],
        entries: &[],
        contents: &[(None, "boards\nsizes\n"), (Some("start"), "boards\n")],
        diagrams: &[],
    };
    let mut found = of(&[whole, broken]);
    for needle in [
        "works.boards: en/boards.md: `related` names no page `gone`",
        "works.boards: en/boards.md: `{cmd:works.gone}`",
        "works.boards: en/boards.md: no scene `lost`",
        "works.boards: ru/sizes.md: no such file",
        "works.boards: the page `boards` stands 2 times",
        "works.boards: the page `rules` stands 0 times",
    ] {
        let at = found.iter().position(|problem| problem.starts_with(needle));
        found.remove(at.unwrap_or_else(|| panic!("{needle}: {found:#?}")));
    }
    assert_eq!(found, Vec::<String>::new());
}
