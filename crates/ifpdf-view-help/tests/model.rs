//! The page model, the references, the contents, the search, the generated pages and What's New,
//! on the fixtures of `tests/fixtures/`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{
    AbsentRow, Availability, Chord, HELP_COPY, HELP_SELECT_ALL, HelpTextStep, INKS, Key, Language,
    MAGNIFIER, Mods, Offer, Platform, Registrar, RunContext, Session, Shortcuts, TAPE, Text,
    TextKey, Unavailable, ViewExtension, ZOOM_IN, standard_shortcuts,
};
use ifpdf_view_extension as wire;
use ifpdf_view_help::site::{self, Drawn, Pictures, Stamp};
use ifpdf_view_help::{
    ALL_COMMANDS, Added, Anchor, Block, Context, Crop, EntryFile, Head, Help, Index, Inline,
    KEYBOARD_SHORTCUTS, Reference, Source, Span, WHATS_NEW, count_since, functions, menu_path,
    opened, parse_page, parse_scene, spans_text,
};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

const APP: &str = "ifPDF View";

fn registrar() -> Registrar {
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).unwrap();
    registrar
}

/// Standard's keys of what `offer` lists, for a context of a test.
fn standard(registrar: &Registrar, offer: &Offer, platform: Platform) -> &'static Shortcuts {
    Box::leak(Box::new(standard_shortcuts(registrar, offer, platform)))
}

fn cx(registrar: &Registrar, language: Language, platform: Platform) -> Context<'_> {
    static EVERYTHING: LazyLock<Offer> = LazyLock::new(Offer::default);
    Context {
        registrar,
        offer: &EVERYTHING,
        keys: standard(registrar, &EVERYTHING, platform),
        language,
        platform,
        app: APP,
        since: None,
    }
}

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

/// The files of a fixture tree's `help/`, by their path under it.
fn files(tree: &str) -> Vec<(String, Vec<u8>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(tree)
        .join("help");
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for item in std::fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let name = path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((name, std::fs::read(&path).unwrap()));
            }
        }
    }
    out
}

fn tree() -> Help {
    without_entries("tree")
}

/// The help of a tree's files (as [`files`]), with no What's New entries.
fn without_entries(tree: &str) -> Help {
    let files = files(tree);
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    Help::new(&refs, &[])
}

fn text(t: &str, bold: bool) -> Inline {
    Inline::Text {
        text: t.to_string(),
        bold,
    }
}

fn r(reference: Reference, bold: bool) -> Inline {
    Inline::Ref { reference, bold }
}

/// every block and inline kind against its model; the misreadings are refused at their
/// line.
#[test]
fn page() {
    let parsed = parse_page(&fixture("page.md"), true).unwrap();
    let tool = || Reference::Tool(MAGNIFIER.to_string());
    let zoom = || ZOOM_IN.as_str().to_string();
    let expected = Source {
        head: Head {
            covers: vec!["tool:view.magnifier".into(), "cmd:view.zoom.in".into()],
            extension: None,
            related: vec!["start".into()],
            was: Vec::new(),
            words: vec!["magnify".into(), "enlarge".into()],
        },
        title: vec![text("Zoom with ", false), r(tool(), false)],
        blocks: vec![
            Block::Heading(vec![text("How to use", false)]),
            Block::Paragraph(vec![
                text("Pick ", false),
                r(tool(), true),
                text(" and click, or choose ", false),
                r(Reference::Menu(zoom()), false),
                text(".", false),
            ]),
            Block::List {
                ordered: false,
                items: vec![
                    vec![
                        text("Press ", false),
                        r(Reference::Cmd(zoom()), false),
                        text(" to zoom in.", false),
                    ],
                    vec![
                        text("Read ", false),
                        r(Reference::Panel(INKS.to_string()), false),
                        text(" and ", false),
                        r(Reference::Check("view.coverage".into()), false),
                        text(".", false),
                    ],
                ],
            },
            Block::List {
                ordered: true,
                items: vec![
                    vec![
                        text("Press ", false),
                        r(Reference::Key(Key::Enter), false),
                        text(".", false),
                    ],
                    vec![
                        text("See ", false),
                        r(Reference::Page("start".into()), false),
                        text(".", false),
                    ],
                ],
            },
            Block::Table {
                heads: vec![
                    vec![text("Setting", false)],
                    vec![text("What it does", false)],
                ],
                rows: vec![vec![
                    vec![text("Step", false)],
                    vec![text("Twice", true), text(" the zoom", false)],
                ]],
            },
            Block::Note(vec![text("A note on two lines.", false)]),
            Block::Picture("zoom-in".into()),
            Block::Diagram("trap".into()),
        ],
    };
    assert_eq!(parsed, expected);

    let refused = |text: &str, line: usize| {
        let e = parse_page(text, true).unwrap_err();
        assert_eq!(e.line, line, "{text:?}: {}", e.text);
    };
    refused("# T\n\nA paragraph\n- an item\n", 4);
    refused("# T\n\nSee {scene:zoom-in} here.\n", 3);
    refused("# T\n\n{diagram:trap}\nmore\n", 4);
    refused("# T\n\nA **bold\n", 3);
    refused("# T\n\nA { brace\n", 3);
    refused("# T\n\n| a |\n| b |\n", 4);
    let russian = "---\ncovers: tool:view.hand\n---\n# T\n";
    assert_eq!(parse_page(russian, false).unwrap_err().line, 2);
    assert!(parse_page(russian, true).is_ok());
}

/// a reference renders the current name and the key text of the system it is shown on;
/// an unknown id is an error naming it.
#[test]
fn refs() {
    let registrar = registrar();
    let spec = registrar
        .registry()
        .specs()
        .find(|s| s.id == ZOOM_IN)
        .unwrap();
    let chord = spec.chord.unwrap();
    let texts = registrar.text_tables();
    let title = texts
        .get(&Language::ENGLISH, &TextKey::command_title(ZOOM_IN), &[])
        .unwrap();
    let page = "# T\n\n{cmd:view.zoom.in}|{menu:view.zoom.in}|{tool:view.magnifier}|{panel:view.inks}|{check:view.coverage}|{key:Enter}\n";
    let help = Help::new(&[("en/t.md", page.as_bytes())], &[]);
    let mut shown = Vec::new();
    for platform in [Platform::MacOs, Platform::Windows] {
        let cx = cx(&registrar, Language::ENGLISH, platform);
        let problems = help.reference_problems("t", "en", &cx);
        assert!(problems.is_empty(), "{problems:?}");
        let Block::Paragraph(spans) = &help.page("t", &cx).blocks[0] else {
            panic!("a paragraph");
        };
        let menu = menu_path(&cx, ZOOM_IN.as_str()).unwrap();
        let name = |key: TextKey| texts.get(&Language::ENGLISH, &key, &[]).unwrap();
        let expected = [
            format!("{title} ({})", cx.keys.chord_text(chord, platform)),
            menu.join(" › "),
            name(TextKey::tool_title(MAGNIFIER)),
            name(TextKey::panel_title(INKS)),
            name(TextKey::check_title("view.coverage")),
            cx.keys.key_text(Key::Enter, platform),
        ]
        .join("|");
        assert_eq!(spans_text(spans), expected);
        let keys: Vec<&str> = (spans.iter().filter(|span| span.key))
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(
            keys,
            [
                cx.keys.chord_text(chord, platform),
                cx.keys.key_text(Key::Enter, platform)
            ],
            "the hot keys are marked, and nothing else"
        );
        assert_eq!(menu.last().unwrap(), &title);
        shown.push(spans_text(spans));
    }
    assert_ne!(shown[0], shown[1], "the key text of each system");

    let bad = "# T\n\n{cmd:view.zoom.nowhere} {check:group.nowhere}\n";
    let help = Help::new(&[("en/t.md", bad.as_bytes())], &[]);
    let cx = cx(&registrar, Language::ENGLISH, Platform::Linux);
    let problems = help.reference_problems("t", "en", &cx);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].contains("view.zoom.nowhere"));
    assert!(problems[1].contains("group.nowhere"));

    // A tab of View's that not every program shows.
    let tab = "---\ncovers: tab:updates\n---\n# T\n\nText.\n";
    let help = Help::new(&[("en/t.md", tab.as_bytes())], &[]);
    assert_eq!(help.problems(), []);
    let mut told = help.check(&registrar, &[]);
    told.retain(|problem| problem.contains("tab:updates"));
    assert_eq!(told, Vec::<String>::new());
}

/// the contents' order and depth; a page without its Russian file shows the English one.
#[test]
fn contents() {
    let help = tree();
    assert!(help.problems().is_empty(), "{:?}", help.problems());
    let lines: Vec<(usize, &str)> = help
        .contents()
        .iter()
        .map(|(d, id)| (*d, id.as_str()))
        .collect();
    let file = fixture("tree/help/contents.txt");
    let expected: Vec<(usize, &str)> = file
        .lines()
        .map(|l| ((l.len() - l.trim_start().len()) / 2, l.trim_start()))
        .collect();
    assert_eq!(lines, expected);
    assert_eq!(help.children("start"), ["zoom", "inks"]);
    assert_eq!(help.children("zoom"), ["deep"]);

    let registrar = registrar();
    let en = cx(&registrar, Language::ENGLISH, Platform::Linux);
    let ru = cx(&registrar, Language::RUSSIAN, Platform::Linux);
    let deep = help.page("deep", &ru);
    assert!(deep.fallback);
    assert_eq!(deep.blocks, help.page("deep", &en).blocks);
    assert!(!deep.blocks.is_empty());
    let zoom = help.page("zoom", &ru);
    assert!(!zoom.fallback);
    assert_ne!(zoom.title, help.page("zoom", &en).title);
    assert_eq!(
        zoom.related,
        [("inks".to_string(), help.title("inks", &ru))]
    );
    assert_eq!(
        help.page("start", &ru).children[0],
        ("zoom".to_string(), zoom.title)
    );
    let everything = Offer::default();
    assert_eq!(help.target("tool:view.magnifier", &everything), "zoom");
    assert_eq!(help.target("tool:view.hand", &everything), "start");
}

/// ranking and the two languages of the search.
#[test]
fn search() {
    let help = tree();
    let registrar = registrar();
    let en = cx(&registrar, Language::ENGLISH, Platform::Linux);
    let ru = cx(&registrar, Language::RUSSIAN, Platform::Linux);
    let english = Index::new(&help, &en);
    let russian = Index::new(&help, &ru);

    // A synonym finds its page, in both indexes.
    assert_eq!(english.find("magnif")[0].page, "zoom");
    assert_eq!(russian.find("enlarge")[0].page, "zoom");
    // An English word in the Russian index finds the Russian page.
    let hit = &russian.find("zoom and")[0];
    assert_eq!(
        (hit.page.as_str(), hit.title.as_str()),
        ("zoom", help.title("zoom", &ru).as_str())
    );
    // A command's title finds its row of All Commands.
    let title = help
        .page("zoom", &en)
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::Paragraph(spans) => Some(spans[1].text.clone()),
            _ => None,
        })
        .unwrap();
    let title = title.split(" (").next().unwrap().to_string();
    assert!(
        english
            .find(&title)
            .iter()
            .any(|h| h.page == ALL_COMMANDS && h.text.starts_with(&title))
    );
    // A title outranks a text hit.
    let hits = english.find("inks");
    assert_eq!(
        (hits[0].page.as_str(), hits[0].text.as_str()),
        ("inks", "Inks")
    );
    assert!(hits.iter().any(|h| h.page == "start"));
    // ё and е are one letter.
    assert!(
        russian
            .find("еще")
            .iter()
            .any(|h| h.page == "zoom" && h.text.contains("ещё"))
    );
    assert!(
        russian
            .find("ёлка")
            .iter()
            .any(|h| h.page == "inks" && h.text.contains("Елка"))
    );
}

fn tables(blocks: &[Block<Span>]) -> Vec<Vec<String>> {
    blocks
        .iter()
        .filter_map(|b| match b {
            Block::Table { rows, .. } => Some(rows),
            _ => None,
        })
        .flatten()
        .map(|row| row.iter().map(|c| spans_text(c)).collect())
        .collect()
}

/// each command once in All Commands; Keyboard Shortcuts exactly the shown chords, and
/// once the deeper zoom's arrows, which are no command's; last the Help window's keys.
#[test]
fn generated() {
    let registrar = registrar();
    let help = Help::new(&[], &[]);
    for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
        let cx = cx(&registrar, Language::ENGLISH, platform);
        let title = |id| {
            registrar
                .text_tables()
                .get(&Language::ENGLISH, &TextKey::command_title(id), &[])
                .unwrap_or_else(|| format!("{id:?}"))
        };
        let mut expected: BTreeMap<String, usize> = BTreeMap::new();
        for spec in registrar.registry().specs() {
            *expected.entry(title(spec.id)).or_default() += 1;
        }
        let mut rows: BTreeMap<String, usize> = BTreeMap::new();
        let all = help.page(ALL_COMMANDS, &cx);
        for row in tables(&all.blocks) {
            *rows.entry(row[0].clone()).or_default() += 1;
        }
        assert_eq!(rows, expected, "{platform:?}");
        let last = all.blocks.iter().rev().find_map(|b| match b {
            Block::Heading(s) => Some(spans_text(s)),
            _ => None,
        });
        assert_eq!(last, Some(cx.message("help-other")));

        let help_menu = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Slash);
        let mut shown: Vec<String> = registrar
            .registry()
            .specs()
            .flat_map(|s| {
                s.chord
                    .into_iter()
                    .chain(s.also.iter().map(|(chord, _)| *chord))
            })
            .chain(registrar.tools().filter_map(|(_, t)| t.chord))
            // The system's Help menu has it on macOS.
            .filter(|c| platform != Platform::MacOs || *c != help_menu)
            // Ctrl+Tab is declared as each system tells it, and listed once.
            .filter(|c| c.key != Key::Tab || c.mods.control == (platform == Platform::MacOs))
            .map(|c| cx.keys.chord_text(c, platform))
            .collect();
        let blocks = help.page(KEYBOARD_SHORTCUTS, &cx).blocks;
        let marked: usize = (blocks.iter())
            .filter_map(|block| match block {
                Block::Table { rows, .. } => Some(rows),
                _ => None,
            })
            .flatten()
            .map(|row| row[1].iter().filter(|span| span.key).count())
            .sum();
        assert_eq!(marked, shown.len() + 4 + 5, "{platform:?}: a mark per key");
        let mut rows = tables(&blocks);
        let own: Vec<String> = (rows.split_off(rows.len() - 5).into_iter())
            .map(|row| row[1].clone())
            .collect();
        let steps = HelpTextStep::ALL.map(|step| step.chords()[0]);
        let chords = steps.into_iter().chain([HELP_SELECT_ALL, HELP_COPY]);
        let chords: Vec<String> = chords
            .map(|chord| cx.keys.chord_text(chord, platform))
            .collect();
        assert_eq!(own, chords, "{platform:?}: the Help window's keys");
        let (arrows, chords): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .partition(|row| row[0] == cx.message("help-keys-point"));
        let named =
            [Key::Left, Key::Right, Key::Up, Key::Down].map(|key| cx.keys.key_text(key, platform));
        assert_eq!(arrows.len(), 1, "{platform:?}");
        assert_eq!(arrows[0][1], named.join(" "), "{platform:?}");
        let mut keys: Vec<String> = chords
            .into_iter()
            .map(|row| row.last().unwrap().clone())
            .collect();
        shown.sort();
        keys.sort();
        assert_eq!(keys, shown, "{platform:?}");
    }
}

fn entry(kind: &str, title: &str) -> String {
    format!(
        "---\nkind: {kind}\npages: tool:view.magnifier\n---\n\n## en: {title}\n\nText {title}.\n\n## ru: {title} ru\n\nТекст.\n"
    )
}

/// the order and the count of What's New; the kept build is read before it is recorded.
#[test]
fn news() {
    let registrar = registrar();
    let files = files("tree");
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let texts: Vec<(String, String)> = [
        ("1.md", "new", "A"),
        ("2.md", "improved", "B"),
        ("3.md", "fixed", "C"),
        ("4.md", "new", "D"),
        ("first-preview/01.md", "new", "E"),
        ("first-preview/02.md", "new", "F"),
    ]
    .into_iter()
    .map(|(name, kind, title)| (name.to_string(), entry(kind, title)))
    .collect();
    let dated = [
        Some((10, "2026-12-01")),
        Some((12, "2026-12-02")),
        Some((12, "2026-12-02")),
        None,
        None,
        // A First preview entry dated after every build: shown under First preview, counted
        // by no `since`.
        Some((13, "2026-12-03")),
    ];
    let entries: Vec<EntryFile<'_>> = texts
        .iter()
        .zip(dated)
        .map(|((n, t), d)| (n.as_str(), t.as_bytes(), d.map(|(b, d)| (b, d.to_string()))))
        .collect();
    let help = Help::new(&refs, &entries);
    assert!(help.problems().is_empty(), "{:?}", help.problems());
    let mut cx = cx(&registrar, Language::ENGLISH, Platform::Linux);
    let headings = |page: &ifpdf_view_help::Page| -> Vec<String> {
        page.blocks
            .iter()
            .filter_map(|b| match b {
                Block::Heading(s) => Some(spans_text(s)),
                _ => None,
            })
            .collect()
    };
    let build = |b: u32, d: &str| {
        cx.message_with(
            "help-news-build",
            &[("build", b.to_string()), ("date", d.to_string())],
        )
    };
    let expected = vec![
        cx.message("help-news-undated"),
        build(12, "2026-12-02"),
        build(10, "2026-12-01"),
        cx.message("help-news-first-preview"),
    ];
    let page = help.page(WHATS_NEW, &cx);
    assert_eq!(headings(&page), expected);
    let titles: Vec<String> = page
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(s) if s.len() == 3 && s[0].bold => Some(s[2].text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(titles, ["D", "B", "C", "A", "E", "F"]);
    let learn = page.blocks.iter().find_map(|b| match b {
        Block::Paragraph(s) => s.iter().find(|s| s.link.is_some()).cloned(),
        _ => None,
    });
    assert_eq!(learn.and_then(|s| s.link), Some("zoom".to_string()));

    // The count line, for a kept build.
    cx.since = Some(10);
    let line = spans_text(match &help.page(WHATS_NEW, &cx).blocks[0] {
        Block::Paragraph(s) => s,
        other => panic!("{other:?}"),
    });
    assert_eq!(
        line,
        cx.message_with(
            "help-news-since",
            &[("app", APP.to_string()), ("number", "2".to_string())]
        )
    );

    // Opening build 12 after 11 counts 12's entries; opening 12 again counts none; a
    // development build counts nothing and keeps the kept one.
    let mut kept = Some(11);
    let since = opened(&mut kept, Some(12)).unwrap();
    assert_eq!(count_since(help.entries(), since), 2);
    let since = opened(&mut kept, Some(12)).unwrap();
    assert_eq!(count_since(help.entries(), since), 0);
    assert_eq!(opened(&mut kept, None), None);
    assert_eq!(kept, Some(12));
}

/// A file with the header of a diagram's, `width` × `height` pixels, and no picture after it. At the
/// sizes of 640 or 600 by 402 its bytes are UTF-8 too, so that a file of a test tree can hold them.
const fn webp(width: u32, height: u32) -> [u8; 26] {
    let [a, b, c, d] = ((width - 1) | (height - 1) << 14).to_le_bytes();
    let mut file = *b"RIFF\x12\0\0\0WEBPVP8L\x05\0\0\0\x2f....\0";
    file[21] = a;
    file[22] = b;
    file[23] = c;
    file[24] = d;
    file
}

const DIAGRAM_ALT: &str = "alt en A gap between \"A\" and B.\nalt ru Зазор между \"A\" и B.\n";

/// The files of a diagram, and what is wrong with them: the header of the pictures, which gives the
/// size a page keeps for one, and the three files of an id.
#[test]
fn diagram_files() {
    type Files = BTreeMap<&'static str, Vec<u8>>;
    let (en, ru, alt) = ("gap.en.webp", "gap.ru.webp", "gap.txt");
    let good = || -> Files {
        BTreeMap::from([
            (en, webp(640, 402).to_vec()),
            (ru, webp(3200, 2000).to_vec()),
            (alt, DIAGRAM_ALT.as_bytes().to_vec()),
        ])
    };
    let help = |files: &Files| {
        let named: Vec<(String, &[u8])> = (files.iter())
            .map(|(name, bytes)| {
                let folder = if name.starts_with("gap.") {
                    "diagrams/"
                } else {
                    ""
                };
                (format!("{folder}{name}"), bytes.as_slice())
            })
            .collect();
        let named: Vec<(&str, &[u8])> = (named.iter())
            .map(|(name, bytes)| (name.as_str(), *bytes))
            .collect();
        Help::new(&named, &[])
    };
    let whole = help(&good());
    assert_eq!(whole.problems(), []);
    let diagram = whole.diagram("gap").expect("the diagram");
    let sizes = ["en", "ru"].map(|language| {
        let drawing = diagram.drawing(language);
        (drawing.width, drawing.height)
    });
    assert_eq!(sizes, [(320, 201), (1600, 1000)], "half the pixels");
    assert_eq!(diagram.drawing("ru").alt, "Зазор между \"A\" и B.");

    type Row = (&'static str, fn(&mut Files), &'static str, &'static str);
    let rows: [Row; 10] = [
        (
            "the extended form",
            |files| files.get_mut("gap.en.webp").expect("it")[15] = b'X',
            "gap.en.webp",
            "extended form",
        ),
        (
            "marked as having transparency",
            |files| files.get_mut("gap.en.webp").expect("it")[24] |= 0x10,
            "gap.en.webp",
            "transparency",
        ),
        (
            "an odd side",
            |files| drop(files.insert("gap.ru.webp", webp(640, 401).to_vec())),
            "gap.ru.webp",
            "640 × 401",
        ),
        (
            "too wide",
            |files| drop(files.insert("gap.ru.webp", webp(3202, 400).to_vec())),
            "gap.ru.webp",
            "at most 3200 × 2000",
        ),
        (
            "too high",
            |files| drop(files.insert("gap.ru.webp", webp(640, 2002).to_vec())),
            "gap.ru.webp",
            "at most 3200 × 2000",
        ),
        (
            "cut within its header",
            |files| files.get_mut("gap.en.webp").expect("it").truncate(23),
            "gap.en.webp",
            "cut short",
        ),
        (
            "no Russian picture",
            |files| drop(files.remove("gap.ru.webp")),
            "gap.ru.webp",
            "no such file",
        ),
        (
            "no words",
            |files| drop(files.remove("gap.txt")),
            "gap.txt",
            "no such file",
        ),
        (
            "no Russian words",
            |files| {
                files
                    .get_mut("gap.txt")
                    .expect("it")
                    .truncate(DIAGRAM_ALT.find("alt ru").expect("it"))
            },
            "gap.txt",
            "no `alt ru",
        ),
        (
            "the id of a scene",
            |files| drop(files.insert("scenes/gap.txt", b"sample label\n".to_vec())),
            "gap.txt",
            "a scene too",
        ),
    ];
    for (row, change, file, needle) in rows {
        let mut files = good();
        change(&mut files);
        let help = help(&files);
        let problems = help.problems();
        assert_eq!(problems.len(), 1, "{row}: {problems:?}");
        assert!(
            problems[0].file.ends_with(&format!("/diagrams/{file}")),
            "{row}: {problems:?}"
        );
        assert!(problems[0].text.contains(needle), "{row}: {problems:?}");
        assert!(help.diagram("gap").is_none(), "{row}");
    }
}

const PLANS: &[u8] = b"---\ncovers: cmd:works.load\nrelated: inks\nwords: blueprint\n---\n\
    # Plans\n\nA plan is loaded.\n\n{diagram:plan-gap}\n";
const PLANS_RU: &[u8] = "# Планы\n\nПлан загружается.\n\n{diagram:plan-gap}\n".as_bytes();
const PLAN_GAP: Pages = &[
    ("diagrams/plan-gap.en.webp", &webp(640, 402)),
    ("diagrams/plan-gap.ru.webp", &webp(600, 402)),
    ("diagrams/plan-gap.txt", DIAGRAM_ALT.as_bytes()),
];
const BOARDS: &[u8] = b"# Boards\n\nA board is chosen.\n";
const BOARDS_RU: &[u8] = "# Картон\n\nКартон выбирается.\n".as_bytes();
const NEWS: &[u8] = "---\nkind: new\npages: cmd:works.load\n---\n\n## en: Plans\n\nLoads.\n\n\
    ## ru: Планы\n\nЗагружает.\n"
    .as_bytes();
/// The number of the module's entry, over every one of View's.
const NUMBER: u32 = 4_000_000_000;

type Blocks = &'static [(Option<&'static str>, &'static str)];

/// The first module, its page `plans` in the blocks given.
fn plans(contents: Blocks) -> Added {
    Added {
        by: "works.plans",
        pages: &[("en/plans.md", PLANS), ("ru/plans.md", PLANS_RU)],
        entries: &[("WORKS-1.md", NEWS, NUMBER, "2026-12-22")],
        contents,
        diagrams: PLAN_GAP,
    }
}

/// The second, with `boards`.
fn boards(contents: Blocks) -> Added {
    Added {
        by: "works.boards",
        pages: &[("en/boards.md", BOARDS), ("ru/boards.md", BOARDS_RU)],
        entries: &[],
        contents,
        diagrams: &[],
    }
}

/// two modules' help joined with View's. A row: the blocks of
/// the two, the line of View's contents they come after, and the lines that stand there then. The
/// page `file-information` has pages under it, the last of them `objects`; `reference` is the last
/// page with none after its own.
#[test]
fn joined() {
    let view = Help::builtin().contents().to_vec();
    let last = view.last().expect("a line").1.clone();
    let at_end = [("boards", 0), ("plans", 0)];
    type Row<'a> = (Blocks, Blocks, &'a str, [(&'a str, usize); 2]);
    let rows: [Row<'_>; 5] = [
        // A neighbor and a last child, of the same page.
        (
            &[(Some("file-information"), "plans\n")],
            &[(Some("file-information"), "  boards\n")],
            "objects",
            [("boards", 1), ("plans", 0)],
        ),
        // Two neighbors of it: in the order of the modules.
        (
            &[(Some("file-information"), "plans\n")],
            &[(Some("file-information"), "boards\n")],
            "objects",
            [("plans", 0), ("boards", 0)],
        ),
        // One line, by two pages.
        (
            &[(Some("file-information"), "plans\n")],
            &[(Some("objects"), "  boards\n")],
            "objects",
            [("boards", 1), ("plans", 0)],
        ),
        // At the end, after the block that ends there by its page.
        (
            &[(None, "plans\n")],
            &[(Some("reference"), "boards\n")],
            &last,
            at_end,
        ),
        // A block of a line and one under it.
        (&[], &[(None, "boards\n")], &last, [("boards", 0), ("", 0)]),
    ];
    for (first, second, after, lines) in rows {
        let help = Help::joined(&[plans(first), boards(second)]).expect("they join");
        let at = 1 + view.iter().position(|(_, id)| id == after).expect(after);
        let mut expected = view.clone();
        let lines = lines.iter().filter(|(id, _)| !id.is_empty());
        expected.splice(at..at, lines.map(|(id, depth)| (*depth, (*id).to_string())));
        assert_eq!(help.contents(), expected);
        for (_, id) in help.contents() {
            let own = |id: &String| matches!(id.as_str(), "plans" | "boards");
            let under = help.children(id).into_iter().filter(|each| !own(each));
            let before: Vec<_> = under.collect();
            assert_eq!(
                before,
                Help::builtin().children(id),
                "{id}: a page of View's moved"
            );
        }
    }

    let help = Help::joined(&[plans(&[(Some("inks"), "  plans\n")]), boards(&[])]);
    let help = help.expect("they join");
    let registrar = registrar();
    let cx = cx(&registrar, Language::ENGLISH, Platform::Linux);
    assert_eq!(
        help.children("inks-and-layers").last().map(String::as_str),
        Some("layers")
    );
    let hits = Index::new(&help, &cx).find("blueprint");
    assert_eq!(
        hits.iter().map(|hit| hit.page.as_str()).collect::<Vec<_>>(),
        ["plans"]
    );
    let everything = Offer::default();
    let page = help.covering("cmd:works.load", &everything);
    assert_eq!(page, Some("plans"));
    assert_eq!(help.target("cmd:works.load", &everything), "plans");
    let related = help.page("plans", &cx).related;
    assert_eq!(related, [("inks".to_string(), help.title("inks", &cx))]);
    let shown = help.page("plans", &cx).blocks;
    assert_eq!(shown.last(), Some(&Block::Diagram("plan-gap".to_string())));
    // Its own diagram is there for a module's page, another module's is not.
    let borrows: Pages = &[
        ("en/boards.md", b"# Boards\n\n{diagram:plan-gap}\n"),
        ("ru/boards.md", BOARDS_RU),
    ];
    let both = Help::joined(&[plans(&[]), with("works.boards", borrows, &[])]);
    let both = both.expect("they join");
    assert!(both.diagram("plan-gap").is_some());
    let mut told = both.check(&registrar, &[]);
    told.retain(|problem| problem.contains("diagram"));
    assert_eq!(told, ["works.boards: en/boards.md: no diagram `plan-gap`"]);
    assert_eq!(count_since(help.entries(), NUMBER - 1), 1);
    assert_eq!(count_since(help.entries(), NUMBER), 0);
}

/// a program built on View shows its own name: no page writes View's, and a title, a
/// link, the text and the search have the context's. Its own `installing` stands in View's place, at
/// View's line of the contents; of the other pages none does.
#[test]
fn the_programs_name() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("help");
    for language in ["en", "ru"] {
        for file in std::fs::read_dir(folder.join(language)).unwrap() {
            let file = file.unwrap().path();
            let page = std::fs::read_to_string(&file).unwrap();
            assert!(!page.contains("ifPDF View"), "{}", file.display());
        }
    }

    let registrar = registrar();
    for (language, title) in [
        (Language::ENGLISH, "Installing Acme Proof"),
        (Language::RUSSIAN, "Установка Acme Proof"),
    ] {
        let acme = Context {
            app: "Acme Proof",
            ..cx(&registrar, language, Platform::Linux)
        };
        let help = Help::builtin();
        assert_eq!(help.page("installing", &acme).title, title);
        let related = help.page("report-a-problem", &acme).related;
        assert!(related.contains(&("installing".to_string(), title.to_string())));
        let found = Index::new(help, &acme).find("Acme");
        for page in ["installing", "settings", "start"] {
            assert!(found.iter().any(|hit| hit.page == page), "{page}");
        }
        assert_eq!(found[0].title, title);
    }

    let own: Pages = &[
        ("en/installing.md", b"# Getting {app:name}\n\nFrom Acme.\n"),
        ("ru/installing.md", b"# Acme\n\nAcme.\n"),
    ];
    let help = Help::joined(&[with("works.plans", own, &[])]).expect("they join");
    let cx = cx(&registrar, Language::ENGLISH, Platform::Linux);
    assert_eq!(help.page("installing", &cx).title, "Getting ifPDF View");
    assert_eq!(help.contents(), Help::builtin().contents());
    assert_eq!(help.check(&registrar, &[]), [""; 0]);
    let twice = [
        with("works.plans", own, &[]),
        with("works.boards", own, &[]),
    ];
    let start = with("works.boards", &[("en/start.md", BOARDS)], &[]);
    for (added, page, first) in [
        (&twice[..], "installing", "works.plans"),
        (&[start], "start", "view"),
    ] {
        let error = Help::joined(added).err().expect(page);
        assert_eq!(error.code, "point.taken");
        let told = ["name", "first"].map(|arg| error.get(arg));
        assert_eq!(told, [Some(page), Some(first)]);
    }
}

/// what a module's help may not have stops the start: a name another brings is told with both,
/// anything else with the module and the reason.
#[test]
fn joined_refused() {
    const OF_A_SCENE: Pages = &[("diagrams/the-window.txt", DIAGRAM_ALT.as_bytes())];
    const NO_RUSSIAN: Pages = &[
        ("diagrams/board.en.webp", &webp(640, 402)),
        ("diagrams/board.txt", DIAGRAM_ALT.as_bytes()),
    ];
    let both = |pages, entries| Added {
        by: "works.boards",
        pages,
        entries,
        contents: &[],
        diagrams: &[],
    };
    let drawn = |diagrams| Added {
        diagrams,
        ..both(&[], &[])
    };
    let taken: [(Added, &str, &str); 6] = [
        (drawn(PLAN_GAP), "plan-gap", "works.plans"),
        (drawn(OF_A_SCENE), "the-window", "view"),
        (both(&[("en/inks.md", BOARDS)], &[]), "inks", "view"),
        (
            both(&[("ru/plans.md", BOARDS_RU)], &[]),
            "plans",
            "works.plans",
        ),
        (
            both(&[("en/all-commands.md", BOARDS)], &[]),
            "all-commands",
            "view",
        ),
        (
            both(&[], &[("WORKS-1.md", NEWS, 1, "2026-12-22")]),
            "WORKS-1.md",
            "works.plans",
        ),
    ];
    for (added, name, first) in taken {
        let error = Help::joined(&[plans(&[]), added]).err().expect(name);
        assert_eq!(error.code, "point.taken", "{name}");
        let told = ["name", "first", "second"].map(|arg| error.get(arg));
        assert_eq!(told, [Some(name), Some(first), Some("works.boards")]);
    }
    let wrong_name = both(&[("boards.md", BOARDS)], &[]);
    let failed: [(Added, &str); 8] = [
        (drawn(NO_RUSSIAN), "no file `diagrams/board.ru.webp`"),
        (
            boards(&[(Some("no-page"), "boards\n")]),
            "`no-page`, which View has not",
        ),
        (
            boards(&[(Some("plans"), "boards\n")]),
            "`plans`, which View has not",
        ),
        (
            boards(&[(Some("start"), "    boards\n")]),
            "at the depth 2, not 0 or 1",
        ),
        (
            boards(&[(Some("objects"), "boards\n")]),
            "at the depth 0, not 1 or 2",
        ),
        (
            boards(&[(None, "boards\nplans\n")]),
            "`plans`, which it brings not",
        ),
        (wrong_name, "`boards.md` is neither"),
        (
            both(&[("en/boards.md", BOARDS), ("en/boards.md", BOARDS)], &[]),
            "`en/boards.md` twice",
        ),
    ];
    for (added, reason) in failed {
        let joined = Help::joined(&[plans(&[(None, "plans\n")]), added]);
        let error = joined.err().expect(reason);
        assert_eq!(
            (error.code, error.get("id")),
            ("extension.failed", Some("works.boards"))
        );
        let told = error.get("reason").unwrap_or_default();
        assert!(told.contains(reason), "{told}");
    }
}

const ACME: &str = "acme.numbers";

/// A module's guest: a tool and two commands with keys, and a tab of the Settings window.
struct Numbers;

impl wire::Guest for Numbers {
    fn declare(&self) -> wire::Declaration {
        let ftl = "acme-name = Numbers\nacme-about = Counts\nacme-tab = Numbers\n\
            tool-acme-count = Count\ncommand-acme-sum = Sum\n    .description = Sums.\n\
            command-acme-list = List\n    .description = Lists.\n";
        let table = |language: &str| wire::TextTable {
            language: language.to_string(),
            ftl: ftl.to_string(),
        };
        let chord = |key: &str| {
            Some(wire::Chord {
                mods: wire::Mods {
                    primary: true,
                    shift: true,
                    alt: true,
                    ..Default::default()
                },
                key: key.to_string(),
            })
        };
        let command = |id: &str, key: &str| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({ "type": "object" }),
            output: json!({ "type": "object" }),
            chord: chord(key),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                id: ACME.to_string(),
                version: "1.0".to_string(),
                author: "Acme".to_string(),
                name: "acme-name".to_string(),
                about: "acme-about".to_string(),
            },
            texts: vec![table("en"), table("ru")],
            commands: vec![command("acme.sum", "F7"), command("acme.list", "F8")],
            tools: vec![wire::ToolDecl {
                id: "acme.count".to_string(),
                chord: chord("F9"),
                ..Default::default()
            }],
            settings_tabs: vec![wire::SettingsTabDecl {
                id: ACME.to_string(),
                title: "acme-tab".to_string(),
                place: wire::SettingsPlace::Page,
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        _request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(wire::Response::Done)
    }
}

/// What the program says of the module at its start.
#[derive(Clone, Default)]
struct Says {
    unavailable: bool,
    withheld: Vec<&'static str>,
    pages_of_view: Vec<&'static str>,
}

impl Availability for Says {
    fn unavailable(&self, _id: &str) -> Option<Unavailable> {
        self.unavailable.then(|| Unavailable {
            reason: Text::Plain("not here".to_string()),
            more: None,
            action: None,
        })
    }

    fn absent(&self) -> Vec<AbsentRow> {
        Vec::new()
    }

    fn withheld(&self) -> Vec<&'static str> {
        self.withheld.clone()
    }

    fn pages_of_view(&self) -> Vec<&'static str> {
        self.pages_of_view.clone()
    }

    fn revision(&self) -> u64 {
        0
    }
}

/// View and the module, and what a session offers by `says`, the module's switch at `on`.
fn offered(says: Says, on: bool) -> (Registrar, Offer) {
    let mut registrar = registrar();
    let make = Arc::new(|| Box::new(Numbers) as Box<dyn wire::Guest>);
    registrar.guest_module(make).expect("the module registers");
    registrar.availability(Arc::new(says)).expect("the first");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    registrar.give_points(&mut session).expect("the points");
    let jobs = Jobs::new(1, None);
    let mut run = RunContext::new(&mut session, None, &jobs);
    (registrar.registry())
        .run_json(&mut run, "app.extension", json!({ "id": ACME, "on": on }))
        .or_else(|error| match error.code {
            "extension.unavailable" => Ok(json!({})),
            _ => Err(error),
        })
        .expect("the switch");
    let offer = session.offer();
    (registrar, offer)
}

const NUMBERS: &[u8] = b"---\ncovers: tool:view.tape, tool:acme.count, tab:acme.numbers\n\
    extension: acme.numbers\n---\n# Numbers\n\nUse {cmd:acme.sum}.\n";
const NUMBERS_BARE: &[u8] = b"---\ncovers: tool:view.tape, tool:acme.count, tab:acme.numbers\n\
    ---\n# Numbers\n\nUse {cmd:acme.sum}.\n";
const NUMBERS_RU: &[u8] = "# Числа\n\nКоманда {cmd:acme.sum}.\n".as_bytes();

type Pages = &'static [(&'static str, &'static [u8])];

/// View's help with one module's pages.
fn with(by: &'static str, pages: Pages, contents: Blocks) -> Added {
    Added {
        by,
        pages,
        entries: &[],
        contents,
        diagrams: &[],
    }
}

/// of two pages for one reference a module's stands first while its extension is there
/// and the program does not give the place to View's, and only by its own line; a function a module
/// alone has opens its page all the same. A tab nobody covers opens Settings.
#[test]
fn whose_page_answers() {
    let named = Help::joined(&[with(
        "acme",
        &[("en/numbers.md", NUMBERS), ("ru/numbers.md", NUMBERS_RU)],
        &[(None, "numbers\n")],
    )]);
    let bare = Help::joined(&[with(
        "acme",
        &[
            ("en/numbers.md", NUMBERS_BARE),
            ("ru/numbers.md", NUMBERS_RU),
        ],
        &[(None, "numbers\n")],
    )]);
    let (named, bare) = (named.expect("it joins"), bare.expect("it joins"));
    let away = |says| offered(says, true).1;
    let rows = [
        ("everything", away(Says::default()), "numbers"),
        (
            "switched off",
            offered(Says::default(), false).1,
            "tape-measure",
        ),
        (
            "unavailable",
            away(Says {
                unavailable: true,
                ..Says::default()
            }),
            "tape-measure",
        ),
        (
            "given to View's",
            away(Says {
                pages_of_view: vec![ACME, "acme.nobody"],
                ..Says::default()
            }),
            "tape-measure",
        ),
    ];
    let tape = format!("tool:{TAPE}");
    for (row, offer, page) in &rows {
        assert_eq!(named.target(&tape, offer), *page, "{row}");
        assert_eq!(bare.target(&tape, offer), "tape-measure", "{row}: no line");
        for help in [&named, &bare] {
            for own in ["tool:acme.count", "tab:acme.numbers"] {
                assert_eq!(help.target(own, offer), "numbers", "{row}: {own}");
            }
            for tab in ["tab:memory", "tab:acme.other"] {
                assert_eq!(help.target(tab, offer), "settings", "{row}: {tab}");
            }
        }
    }
}

/// what `Help::check` lets two pages cover, and what it tells: the pair without the line, two of
/// one side for a function or a tab, an extension or a tab nobody registered.
#[test]
fn check_of_two_pages() {
    let (registrar, _) = offered(Says::default(), true);
    let covered = functions(&registrar);
    let check =
        |added: &[Added]| (Help::joined(added).expect("they join")).check(&registrar, &covered);
    let pages: Pages = &[("en/numbers.md", NUMBERS), ("ru/numbers.md", NUMBERS_RU)];
    let own = || with("acme", pages, &[(None, "numbers\n")]);
    assert_eq!(check(&[own()]), Vec::<String>::new(), "the pair");

    let bare: Pages = &[
        ("en/numbers.md", NUMBERS_BARE),
        ("ru/numbers.md", NUMBERS_RU),
    ];
    let told = check(&[with("acme", bare, &[(None, "numbers\n")])]);
    assert_eq!(
        told,
        ["`tool:view.tape` is covered by a page of View and by one that names no `extension`"]
    );

    const SECOND: &[u8] = b"---\ncovers: tool:acme.count, tab:acme.numbers, tab:shelf.none\n\
        extension: acme.nobody\n---\n# Second\n\nText.\n";
    const SECOND_RU: &[u8] = "# Вторая\n\nТекст.\n".as_bytes();
    let second: Pages = &[("en/second.md", SECOND), ("ru/second.md", SECOND_RU)];
    let told = check(&[own(), with("other", second, &[(None, "second\n")])]);
    assert_eq!(
        told,
        [
            "other: en/second.md: `extension: acme.nobody`, which nobody registered",
            "other: en/second.md: covers `tab:shelf.none`, which the registry has not",
            "`tool:acme.count` is covered by 2 pages, not one",
            "`tab:acme.numbers` is covered by 2 pages, not one",
        ]
    );

    // Two of View's own, a tool and a tab.
    let page = |id: &str| format!("---\ncovers: tool:view.hand, tab:view\n---\n# {id}\n\nText.\n");
    let (a, b) = (page("A"), page("B"));
    let files: [(&str, &[u8]); 2] = [("en/a.md", a.as_bytes()), ("en/b.md", b.as_bytes())];
    let told = Help::new(&files, &[]).check(&registrar, &["tool:view.hand".to_string()]);
    let both =
        ["tool:view.hand", "tab:view"].map(|of| format!("`{of}` is covered by 2 pages, not one"));
    assert_eq!(told, both);
}

/// The commands and tools a list's rows name, of the module's.
fn named_in(page: &ifpdf_view_help::Page) -> Vec<String> {
    let mut out: Vec<String> = (page.blocks.iter())
        .filter_map(|block| match block {
            Block::Table { rows, .. } => Some(rows),
            _ => None,
        })
        .flatten()
        .filter_map(|row| row.first().map(|cell| spans_text(cell)))
        .filter(|title| ["Count", "Sum", "List"].contains(&title.as_str()))
        .collect();
    out.sort();
    out
}

/// the two lists leave out a withheld command and what an unavailable extension has, not what the
/// user switched off; a page that names a withheld command shows it as before, but for its keys, which
/// run nothing then.
#[test]
fn the_lists_follow_the_offer() {
    let pages: Pages = &[("en/numbers.md", NUMBERS), ("ru/numbers.md", NUMBERS_RU)];
    let help = Help::joined(&[with("acme", pages, &[(None, "numbers\n")])]).expect("it joins");
    let withheld = Says {
        withheld: vec!["acme.sum"],
        ..Says::default()
    };
    let unavailable = Says {
        unavailable: true,
        ..Says::default()
    };
    let rows: [(&str, Says, bool, &[&str]); 4] = [
        (
            "everything",
            Says::default(),
            true,
            &["Count", "List", "Sum"],
        ),
        (
            "switched off",
            Says::default(),
            false,
            &["Count", "List", "Sum"],
        ),
        ("withheld", withheld, true, &["Count", "List"]),
        ("unavailable", unavailable, true, &[]),
    ];
    let mut pages = [None, None];
    for (row, says, on, listed) in rows {
        let (registrar, offer) = offered(says, on);
        let cx = Context {
            offer: &offer,
            keys: standard(&registrar, &offer, Platform::Linux),
            ..cx(&registrar, Language::ENGLISH, Platform::Linux)
        };
        assert_eq!(
            named_in(&help.page(KEYBOARD_SHORTCUTS, &cx)),
            listed,
            "{row}"
        );
        // A tool is no command.
        let commands: Vec<_> = listed.iter().filter(|each| **each != "Count").collect();
        assert_eq!(
            named_in(&help.page(ALL_COMMANDS, &cx))
                .iter()
                .collect::<Vec<_>>(),
            commands,
            "{row}"
        );
        let numbers = help.page("numbers", &cx);
        let text = spans_text(match &numbers.blocks[0] {
            Block::Paragraph(spans) => spans,
            other => panic!("{other:?}"),
        });
        // Its keys, where they run it.
        let keyed = listed.contains(&"Sum");
        let expected = ["Use Sum", "Use Sum ("][usize::from(keyed)];
        assert!(text.starts_with(expected), "{row}: {text}");
        assert_eq!(text.contains('('), keyed, "{row}: {text}");
        let page = &mut pages[usize::from(keyed)];
        assert_eq!(*page.get_or_insert(numbers.clone()), numbers, "{row}");
    }
}

/// A small help for the site: a page with every block and every reference, and a plain one.
fn site_files() -> BTreeMap<&'static str, String> {
    let page = |head: &str, words: [&str; 7]| {
        let [title, press, to, and, see, note, cells] = words;
        format!(
            "{head}# {title}\n\n## {title}: {press}\n\n{press} **{{cmd:view.zoom.in}} {and} \
             {{key:Enter}}** {to} <1:1> & {{menu:app.quit}}.\n\n- {{tool:view.magnifier}}\n- \
             {{panel:view.inks}} {and} {{check:view.coverage}}\n\n1. {see} {{page:start}}.\n2. {see} \
             {{page:whats-new}}.\n\n## {title}: {press}\n\n| {cells} | B |\n|---|---|\n| \"a\" | \
             **b** |\n\n> {note}\n\n{{scene:zoom-in}}\n\n{{diagram:gap}}\n"
        )
    };
    let drawing = |width| String::from_utf8(webp(width, 402).to_vec()).expect("UTF-8");
    BTreeMap::from([
        ("diagrams/gap.en.webp", drawing(640)),
        ("diagrams/gap.ru.webp", drawing(600)),
        ("diagrams/gap.txt", DIAGRAM_ALT.to_string()),
        (
            "contents.txt",
            "start\n  zoom\nwhats-new\nkeyboard-shortcuts\nall-commands\n".to_string(),
        ),
        ("en/start.md", "# Start\n\nBegin here.\n".to_string()),
        ("ru/start.md", "# Начало\n\nНачните здесь.\n".to_string()),
        (
            "en/zoom.md",
            page(
                "---\ncovers: tool:view.magnifier\nrelated: start\nwas: lens, loupe\nwords: magnify, \
                 enlarge\n---\n",
                ["Zoom", "Press", "for", "and", "See", "A note.", "A"],
            ),
        ),
        (
            "ru/zoom.md",
            page(
                "---\nwords: увеличить\n---\n",
                ["Масштаб", "Нажмите", "для", "и", "См.", "Заметка.", "А"],
            ),
        ),
        (
            "scenes/zoom-in.txt",
            "sample label\nwindow 800 500\ncrop window\nalt en The \"Zoom In\" button.\n\
             alt ru Кнопка \"Увеличить\".\n"
                .to_string(),
        ),
    ])
}

fn site_help(files: &BTreeMap<&str, String>, entries: &[EntryFile<'_>]) -> Help {
    let files: Vec<(&str, &[u8])> = (files.iter())
        .map(|(name, text)| (*name, text.as_bytes()))
        .collect();
    let help = Help::new(&files, entries);
    assert!(help.problems().is_empty(), "{:?}", help.problems());
    help
}

/// The scene's pictures: what the bytes are is the crate's that draws them.
fn site_pictures() -> Pictures {
    let drawn = |language: &'static str| {
        let webp = format!("picture {language}").into_bytes();
        let (width, height) = (800, 500);
        let picture = Drawn {
            width,
            height,
            webp,
        };
        (("zoom-in".to_string(), language), picture)
    };
    site::LANGUAGES.map(drawn).into()
}

/// The files of the export by their paths. A picture is bytes, not a text: it is read with losses.
fn exported(help: &Help, pictures: &Pictures) -> Result<BTreeMap<String, String>, Vec<String>> {
    let stamp = Stamp {
        version: "1.2".to_string(),
        view: "aaa".to_string(),
        commit: "bbb".to_string(),
    };
    let files = site::files(help, &registrar(), APP, &stamp, pictures)?;
    let text = |file: site::File| {
        let text = if file.path.ends_with(".webp") {
            String::from_utf8_lossy(&file.bytes).into_owned()
        } else {
            String::from_utf8(file.bytes).expect("UTF-8")
        };
        (file.path, text)
    };
    Ok(files.into_iter().map(text).collect())
}

/// The fragments of a page with every block and reference, whole, in both languages: the marks of the
/// systems, the escapes, the ids of the English headings, the addresses. And Quit's row in Keyboard
/// Shortcuts, whose name every system has its own, under the menu the command declares.
#[test]
fn site_pages() {
    let files = exported(&site_help(&site_files(), &[]), &site_pictures()).expect("it exports");
    let hash_of = |bytes: &[u8]| -> String {
        let digest = Sha256::digest(bytes);
        let digits: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        digits[..12].to_string()
    };
    let hash = |language: &str| hash_of(format!("picture {language}").as_bytes());
    let english = format!(
        r#"<h2 id="zoom-press">Zoom: Press</h2>
<p>Press <strong>Zoom In (<span class="mac"><kbd>⌘=</kbd></span><span class="pc"><kbd>Ctrl+=</kbd></span>) and <span class="mac"><kbd>Return</kbd></span><span class="pc"><kbd>Enter</kbd></span></strong> for &lt;1:1&gt; &amp; <span class="mac">ifPDF View › Quit ifPDF View</span><span class="pc">File › Exit / File › Quit</span>.</p>
<ul><li>Magnifier</li><li>Inks and Total ink coverage</li></ul>
<ol><li>See <a href="/view/help/start">Start</a>.</li><li>See <a href="/view/whats-new">What's New</a>.</li></ol>
<h2 id="zoom-press-2">Zoom: Press</h2>
<table><thead><tr><th>A</th><th>B</th></tr></thead><tbody><tr><td>&quot;a&quot;</td><td><strong>b</strong></td></tr></tbody></table>
<aside><p>A note.</p></aside>
<figure><img src="/view/help/pictures/zoom-in-en-{}.webp" alt="The &quot;Zoom In&quot; button." width="800" height="500"></figure>
<figure><img src="/view/help/pictures/gap-en-{}.webp" alt="A gap between &quot;A&quot; and B." width="320" height="201"></figure>
"#,
        hash("en"),
        hash_of(&webp(640, 402))
    );
    assert_eq!(files["en/zoom.html"], english);
    let russian = format!(
        r#"<h2 id="zoom-press">Масштаб: Нажмите</h2>
<p>Нажмите <strong>Увеличить (<span class="mac"><kbd>⌘=</kbd></span><span class="pc"><kbd>Ctrl+=</kbd></span>) и <span class="mac"><kbd>Return</kbd></span><span class="pc"><kbd>Enter</kbd></span></strong> для &lt;1:1&gt; &amp; <span class="mac">ifPDF View › Завершить ifPDF View</span><span class="pc">Файл › Выход / Файл › Выйти</span>.</p>
<ul><li>Масштаб</li><li>Краски и Сумма красок</li></ul>
<ol><li>См. <a href="/ru/view/help/start">Начало</a>.</li><li>См. <a href="/ru/view/whats-new">Что нового</a>.</li></ol>
<h2 id="zoom-press-2">Масштаб: Нажмите</h2>
<table><thead><tr><th>А</th><th>B</th></tr></thead><tbody><tr><td>&quot;a&quot;</td><td><strong>b</strong></td></tr></tbody></table>
<aside><p>Заметка.</p></aside>
<figure><img src="/view/help/pictures/zoom-in-ru-{}.webp" alt="Кнопка &quot;Увеличить&quot;." width="800" height="500"></figure>
<figure><img src="/view/help/pictures/gap-ru-{}.webp" alt="Зазор между &quot;A&quot; и B." width="300" height="201"></figure>
"#,
        hash("ru"),
        hash_of(&webp(600, 402))
    );
    assert_eq!(files["ru/zoom.html"], russian);
    let file = format!("pictures/gap-en-{}.webp", hash_of(&webp(640, 402)));
    assert_eq!(files[&file].as_bytes(), webp(640, 402), "the file as it is");

    let keys = &files["en/keyboard-shortcuts.html"];
    let quit = "<tr><td><span class=\"mac\">Quit ifPDF View</span><span class=\"pc\">Exit / Quit</span>\
        </td><td><span class=\"mac\"><kbd>⌘Q</kbd></span><span class=\"pc\"><kbd>Ctrl+Q</kbd></span></td></tr>";
    let mut menu = keys
        .lines()
        .skip_while(|line| *line != "<h2 id=\"ifpdf-view\">ifPDF View</h2>");
    let table = menu.nth(1).expect("the menu of the application");
    assert!(table.contains(quit), "{table}");
}

/// A name of an entry as the development tree has it, put together here: no such name stands whole
/// in a text of the crate.
fn of_task(line: u8, rest: &str) -> String {
    format!("V{line}-{rest}")
}

/// The index, What's New and the search of a help with a module, as values: what is left out, what
/// is marked as the module's, and what a Russian page is found by.
#[test]
fn site_data() {
    let entry = |kind, title| entry(kind, title).into_bytes();
    let names = [of_task(1, "47-P2.md"), of_task(1, "103-files.md")];
    let (a, b, c, d) = (
        entry("new", "A"),
        entry("fixed", "B"),
        entry("new", "C"),
        entry("improved", "D <1>"),
    );
    let day = "2026-12-02".to_string();
    let entries: [EntryFile<'_>; 4] = [
        (&names[0], &a, Some((12, day.clone()))),
        (&names[1], &b, Some((12, day.clone()))),
        ("later.md", &c, None),
        ("first-preview/01.md", &d, Some((13, day.clone()))),
    ];
    let help = site_help(&site_files(), &entries);
    let help = (help.join(&[plans(&[(Some("start"), "  plans\n")])])).expect("it joins");
    let files = exported(&help, &site_pictures()).expect("it exports");
    let read = |name: &str| -> Value { serde_json::from_str(&files[name]).expect(name) };

    let mut index = read("index.json");
    let list = index["files"].take();
    let listed: Vec<&str> = (list.as_array().expect("a list").iter())
        .map(|file| file["path"].as_str().expect("a path"))
        .collect();
    let others: Vec<&String> = files.keys().filter(|path| *path != "index.json").collect();
    assert_eq!(listed, others);
    let page = |id: &str, address: &str, en: &str, ru: &str| {
        json!({
            "id": id, "address": address, "title": { "en": en, "ru": ru }, "related": [], "was": [],
        })
    };
    let mut zoom = page("zoom", "/view/help/zoom", "Zoom", "Масштаб");
    zoom["related"] = json!(["start"]);
    zoom["was"] = json!(["lens", "loupe"]);
    let mut plans = page("plans", "/view/help/plans", "Plans", "Планы");
    plans["related"] = json!(["inks"]);
    plans["module"] = json!("works.plans");
    let expected = json!({
        "version": "1.2",
        "view": "aaa",
        "commit": "bbb",
        "contents": [
            { "page": "start", "depth": 0 },
            { "page": "zoom", "depth": 1 },
            { "page": "plans", "depth": 1 },
            { "page": "whats-new", "depth": 0 },
            { "page": "keyboard-shortcuts", "depth": 0 },
            { "page": "all-commands", "depth": 0 },
        ],
        "pages": [
            page("start", "/view/help/start", "Start", "Начало"),
            zoom,
            plans,
            page("whats-new", "/view/whats-new", "What's New", "Что нового"),
            page(
                "keyboard-shortcuts",
                "/view/help/keyboard-shortcuts",
                "Keyboard Shortcuts",
                "Горячие клавиши",
            ),
            page("all-commands", "/view/help/all-commands", "All Commands", "Все команды"),
        ],
        "files": null,
    });
    assert_eq!(index, expected);

    let shown = |name: &str, kind: &str, title: &str, text: [&str; 2], page: &str| {
        json!({
            "name": name, "kind": kind, "title": { "en": title, "ru": format!("{title} ru") },
            "html": { "en": text[0], "ru": text[1] }, "pages": [format!("/view/help/{page}")],
        })
    };
    let dated = |mut shown: Value, build: u32, day: &str| {
        shown["build"] = json!(build);
        shown["day"] = json!(day);
        shown
    };
    let russian = "<p>Текст.</p>";
    let mut module = shown(
        "WORKS-1",
        "new",
        "Plans",
        ["<p>Loads.</p>", "<p>Загружает.</p>"],
        "plans",
    );
    module["title"]["ru"] = json!("Планы");
    module["module"] = json!("works.plans");
    let news = json!({
        "entries": [
            dated(module, NUMBER, "2026-12-22"),
            dated(shown("103-files", "fixed", "B", ["<p>Text B.</p>", russian], "zoom"), 12, &day),
            dated(shown("47-2", "new", "A", ["<p>Text A.</p>", russian], "zoom"), 12, &day),
        ],
        "first_preview": [
            shown("01", "improved", "D <1>", ["<p>Text D &lt;1&gt;.</p>", russian], "zoom"),
        ],
    });
    assert_eq!(read("whats-new.json"), news);

    let quit = |quit: [&str; 3]| quit.join(" / ");
    let english = [
        json!({ "id": "start", "title": "Start", "words": [], "text": "Begin here." }),
        json!({
            "id": "zoom", "title": "Zoom", "words": ["magnify", "enlarge"],
            "text": format!(
                "Zoom: Press Press Zoom In (⌘= / Ctrl+=) and Return / Enter for <1:1> & {}. Magnifier \
                 Inks and Total ink coverage See Start. See What's New. Zoom: Press A B \"a\" b A note.",
                quit(["ifPDF View › Quit ifPDF View", "File › Exit", "File › Quit"])
            ),
        }),
        json!({ "id": "plans", "title": "Plans", "words": ["blueprint"], "text": "A plan is loaded." }),
        json!({
            "id": "whats-new", "title": "What's New", "words": [],
            "text": "Plans Loads. B Text B. A Text A. D <1> Text D <1>.",
        }),
    ];
    let russian = [
        json!({
            "id": "start", "title": "Начало", "words": ["Start"], "text": "Начните здесь.",
        }),
        json!({
            "id": "zoom", "title": "Масштаб",
            "words": ["увеличить", "Zoom", "magnify", "enlarge", "Zoom: Press", "Zoom: Press"],
            "text": format!(
                "Масштаб: Нажмите Нажмите Увеличить (⌘= / Ctrl+=) и Return / Enter для <1:1> & {}. Масштаб \
                 Краски и Сумма красок См. Начало. См. Что нового. Масштаб: Нажмите А B \"a\" b \
                 Заметка.",
                quit(["ifPDF View › Завершить ifPDF View", "Файл › Выход", "Файл › Выйти"])
            ),
        }),
        json!({
            "id": "plans", "title": "Планы", "words": ["Plans", "blueprint"],
            "text": "План загружается.",
        }),
        json!({
            "id": "whats-new", "title": "Что нового", "words": [],
            "text": "Планы Загружает. B ru Текст. A ru Текст. D <1> ru Текст.",
        }),
    ];
    for (name, expected) in [("search-en.json", english), ("search-ru.json", russian)] {
        let found = read(name);
        let (written, made) = found.as_array().expect("a list").split_at(4);
        assert_eq!(written, expected, "{name}");
        for page in made {
            assert_eq!(page["words"], json!([]), "{name}: {}", page["id"]);
        }
        assert_eq!(made.len(), 2, "{name}");
    }
}

/// What the program shows with a stand-in or nobody reads stops the export: one problem each, that
/// names its file.
#[test]
fn site_refusals() {
    let task = [1, 2].map(|line| of_task(line, "47-P2.md"));
    let second = format!(
        "crates/ifpdf-view-help/news/{}: its name on the site is `47-2`",
        task[1]
    );
    let text = entry("new", "A").into_bytes();
    let day = || Some((12, "2026-12-02".to_string()));
    let module = || plans(&[(Some("start"), "  plans\n")]);
    type Row<'a> = (
        &'a str,
        Option<(&'a str, &'a str, &'a str)>,
        Vec<EntryFile<'a>>,
        &'a str,
    );
    let rows: [Row<'_>; 7] = [
        (
            "no Russian file",
            Some(("ru/start.md", "", "")),
            vec![],
            "ru/start.md: no such file",
        ),
        (
            "no description",
            Some(("scenes/zoom-in.txt", "alt ru Кнопка \"Увеличить\".\n", "")),
            vec![],
            "scenes/zoom-in.txt: no `alt ru`",
        ),
        (
            "a title by system",
            Some(("en/start.md", "# Start", "# Start by {key:Enter}")),
            vec![],
            "en/start.md: the title differs by system",
        ),
        (
            "a heading without a Latin letter or digit",
            Some(("en/start.md", "Begin here.", "## Ё\n\nBegin here.")),
            vec![],
            "en/start.md: the heading `Ё`",
        ),
        (
            "two entries of one name",
            None,
            vec![(&task[0], &text, day()), (&task[1], &text, day())],
            &second,
        ),
        (
            "no entry of View's dated",
            None,
            vec![(&task[0], &text, None)],
            "crates/ifpdf-view-help/news/: git dated no entry",
        ),
        (
            "no picture",
            None,
            vec![],
            "scenes/zoom-in.txt: no picture in `ru`",
        ),
    ];
    for (row, edit, entries, problem) in rows {
        let mut files = site_files();
        match edit {
            Some((file, "", _)) => {
                files.remove(file).expect(row);
            }
            Some((file, from, to)) => {
                let text = files.get_mut(file).expect(row);
                assert_eq!(text.matches(from).count(), 1, "{row}");
                *text = text.replace(from, to);
            }
            None => {}
        }
        if row.starts_with("a heading") {
            let russian = files.get_mut("ru/start.md").expect(row);
            *russian = russian.replace("Начните", "## Ё\n\nНачните");
        }
        let help = (site_help(&files, &entries).join(&[module()])).expect("it joins");
        let mut pictures = site_pictures();
        if row == "no picture" {
            pictures.remove(&("zoom-in".to_string(), "ru")).expect(row);
        }
        let problems = exported(&help, &pictures).expect_err(row);
        assert_eq!(problems.len(), 1, "{row}: {problems:#?}");
        assert!(problems[0].starts_with(problem), "{row}: {problems:#?}");
    }
}

/// the addresses Help on the Web opens are those the export gives the pages, by the
/// export's own names; the start page's is the folder of the help.
#[test]
fn site_addresses_are_the_exports() {
    const SITE: &str = "https://ifpdf.app";
    // View's own pages. Its entries are left out: git dates them, and the export refuses the
    // entries of a copy of the sources that has no history.
    let help = &without_entries("../..");
    let pictures: Pictures = (site::scenes(help).into_iter())
        .flat_map(|scene| {
            site::LANGUAGES.map(|language| {
                let picture = Drawn {
                    width: 1,
                    height: 1,
                    webp: Vec::new(),
                };
                ((scene.clone(), language), picture)
            })
        })
        .collect();
    let files = exported(help, &pictures).expect("it exports");
    let index: serde_json::Value = serde_json::from_str(&files["index.json"]).expect("JSON");
    let exported_address = |id: &str| {
        let pages = index["pages"].as_array().expect("pages");
        let page = pages.iter().find(|page| page["id"] == id);
        let page = page.unwrap_or_else(|| panic!("the export has no page {id}"));
        page["address"].as_str().expect("an address").to_string()
    };
    for id in [
        "total-ink-coverage",
        "keyboard-shortcuts",
        "all-commands",
        "whats-new",
    ] {
        let address = exported_address(id);
        assert_eq!(
            site::web_address(SITE, id, "en"),
            format!("{SITE}{address}")
        );
        assert_eq!(
            site::web_address(SITE, id, "ru"),
            format!("{SITE}/ru{address}")
        );
    }
    assert_eq!(
        site::web_address(SITE, "whats-new", "ru"),
        "https://ifpdf.app/ru/view/whats-new"
    );
    exported_address(ifpdf_view_help::START);
    for (language, address) in [
        ("en", "https://ifpdf.app/view/help"),
        ("ru", "https://ifpdf.app/ru/view/help"),
    ] {
        for site in [SITE, "https://ifpdf.app/"] {
            assert_eq!(
                site::web_address(site, ifpdf_view_help::START, language),
                address
            );
        }
    }
}

/// The rules of a scene file that say what goes with what: each row is refused at
/// its line.
#[test]
fn scene_rules() {
    let scene = |body: &str| format!("sample label\nwindow 800 500\n{body}");
    let taken = parse_scene(
        "sample label.pdf\nwindow 800 500\nstate\nrun flexo.curve {\"path\":\"sample:label.pdf\"}\n\
         state\ncrop document\n",
    )
    .expect("a file's name, a second file, two states");
    assert_eq!(
        (taken.sample.as_str(), &taken.states[..]),
        ("label.pdf", &[0, 1][..])
    );
    let taken = scene("crop window\ncallout 1 control view.mirror left\n");
    let taken = parse_scene(&taken).expect("a control");
    assert_eq!(taken.sample, "label.pdf", "a name without a dot");
    assert_eq!(
        taken.callouts[0].anchor,
        Anchor::Control("view.mirror".to_string())
    );
    let taken = scene("run app.settings {\"tab\":\"view\"}\ncrop settings\n");
    assert_eq!(
        parse_scene(&taken).expect("a tab").crop,
        Crop::Settings,
        "the Settings window"
    );
    let taken = scene("run view.mirror\npointer 150 -14.5\ncrop document\n");
    let taken = parse_scene(&taken).expect("a pointer");
    assert_eq!(taken.pointer, Some((150.0, -14.5)));
    let rows = [
        (
            &*scene("pointer 1 2\npointer 1 2\ncrop window\n"),
            4,
            "`pointer` twice",
        ),
        (
            &scene("pointer 1 2\nrun view.mirror\ncrop window\n"),
            4,
            "after the `pointer`",
        ),
        (
            &scene("state\nstate\npointer 1 2\ncrop window\n"),
            5,
            "no `pointer` with",
        ),
        (
            &scene("pointer 1 2\ncrop question\n"),
            3,
            "no `pointer` with",
        ),
        (&scene("pointer 1\ncrop window\n"), 3, "`pointer <x> <y>`"),
        ("sample poster.dxf\n", 1, "no sample `poster.dxf`"),
        (
            &scene("run flexo.curve {\"path\":\"sample:poster.acv\"}\ncrop window\n"),
            3,
            "no sample `poster.acv`",
        ),
        (&scene("crop settings\n"), 3, "needs `run app.settings"),
        (
            &scene("run app.settings\ncrop settings\n"),
            4,
            "needs `run app.settings",
        ),
        (
            &scene("run app.settings {\"tab\":\"memory\"}\ncrop settings\n"),
            4,
            "not the tab `memory`",
        ),
        (&scene("state\ncrop window\n"), 3, "2 to 4 `state`"),
        (
            &scene("state\nstate\nstate\nstate\nstate\ncrop window\n"),
            7,
            "2 to 4 `state`",
        ),
        (
            &scene("state\nstate\nrun view.mirror\ncrop window\n"),
            5,
            "after the last `state`",
        ),
        (
            &scene("run app.settings {\"tab\":\"view\"}\nstate\nstate\ncrop settings\n"),
            5,
            "no `state` with",
        ),
        (
            &scene("state\nstate\ncrop window\ncallout 1 status\n"),
            6,
            "no callout with",
        ),
        (
            &scene("crop question\ncallout 1 status\n"),
            4,
            "no callout with",
        ),
    ];
    for (text, line, needle) in rows {
        let error = parse_scene(text).expect_err(text);
        assert_eq!(error.line, line, "{text}: {}", error.text);
        assert!(error.text.contains(needle), "{text}: {}", error.text);
    }
}
