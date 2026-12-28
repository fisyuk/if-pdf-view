//! The help of ifPDF View: the pages and scenes of
//! `help/` and the What's New entries of `news/` compiled in, their parser into a page
//! model, the references rendered against the registry, the texts and the system's keys, the
//! generated reference pages, the table of contents, the search and What's New.
//!
//!
//! A crate without UI (G1). Every file comes from the build script, which writes the include of
//! each into `$OUT_DIR/files.rs`.
//!
//!
//!

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod added;
mod check;
mod diagram;
mod entry_name;
mod generated;
pub mod news;
pub mod page;
mod render;
pub mod scene;
mod search;
pub mod site;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

use diagram::Parts;
use ifpdf_view_commands::{Language, Offer, Platform, Registrar, Shortcuts, TextKey};

pub use added::Added;
pub use check::functions;
pub use diagram::{Diagram, Drawing};
pub use news::{Entry, Kind, count_since, opened, parse_entry};
pub use page::{Block, Head, Inline, ParseError, Reference, Source, parse_page};
pub use render::menu_path;
pub use scene::{Anchor, Callout, Crop, Scene, Side, parse_scene};
pub use search::{Hit, Index};

mod files {
    include!(concat!(env!("OUT_DIR"), "/files.rs"));
}

/// The sample documents of the scenes, by name, compiled in.
pub const SAMPLES: [(&str, &[u8]); 5] = [
    (
        "label",
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/samples/label.pdf")),
    ),
    (
        "carton",
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/samples/carton.pdf")),
    ),
    (
        "barcodes",
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/samples/barcodes.pdf")),
    ),
    (
        "seamless",
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/samples/seamless.pdf")),
    ),
    (
        "flexo",
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/samples/flexo.pdf")),
    ),
];

/// The bytes of the sample `name`.
pub fn sample(name: &str) -> Option<&'static [u8]> {
    SAMPLES
        .iter()
        .find(|(each, _)| *each == name)
        .map(|(_, bytes)| *bytes)
}

/// The reserved page ids, made by the program, in the order they stand without a contents file.
pub const RESERVED: [&str; 3] = [KEYBOARD_SHORTCUTS, ALL_COMMANDS, WHATS_NEW];
pub const KEYBOARD_SHORTCUTS: &str = "keyboard-shortcuts";
pub const ALL_COMMANDS: &str = "all-commands";
pub const WHATS_NEW: &str = "whats-new";
/// No page id: its address on the site is the folder of the pictures.
pub const PICTURES: &str = "pictures";
/// The page that the help opens at when nothing more specific is asked.
pub const START: &str = "start";
/// The page of the Settings window, where a tab of it has none of its own.
pub const SETTINGS: &str = "settings";

/// An entry file as compiled in: its path under `news/`, its bytes, and the build and
/// the date git gave it.
pub(crate) type BuiltEntry = (&'static str, &'static [u8], Option<(u32, &'static str)>);

/// An entry file given to [`Help::new`]: its path under `news/`, its bytes, and the
/// build and the date (`None`: undated).
pub type EntryFile<'a> = (&'a str, &'a [u8], Option<(u32, String)>);

/// A problem of a file of the help, placed at its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The path from the repository's root; of a file a module adds, the module and the name
    /// among its files.
    pub file: String,
    pub line: usize,
    pub text: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.text)
    }
}

/// A run of shown text: bold or not, a link to a page or not, a hot key or not. The Help window
/// shows a key as its text; the site marks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub link: Option<String>,
    pub key: bool,
}

impl Span {
    pub fn plain(text: impl Into<String>) -> Span {
        Span {
            text: text.into(),
            bold: false,
            link: None,
            key: false,
        }
    }

    pub fn bold(text: impl Into<String>) -> Span {
        Span {
            bold: true,
            ..Span::plain(text)
        }
    }

    pub fn link(text: impl Into<String>, page: impl Into<String>) -> Span {
        Span {
            link: Some(page.into()),
            ..Span::plain(text)
        }
    }

    pub fn key(text: impl Into<String>) -> Span {
        Span {
            key: true,
            ..Span::plain(text)
        }
    }
}

/// The text of runs, joined.
pub fn spans_text(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

/// What a page is shown for: the registry and texts, what the program offers now
/// ([`ifpdf_view_commands::Session::offer`]), the language, the system, the name of the
/// application, and the build the previous opening kept (`None`: no count line in What's New).
pub struct Context<'a> {
    pub registrar: &'a Registrar,
    pub offer: &'a Offer,
    /// The keys in effect ([`ifpdf_view_commands::Session::shortcuts`]), or Standard's on `platform`.
    pub keys: &'a Shortcuts,
    pub language: Language,
    pub platform: Platform,
    pub app: &'a str,
    pub since: Option<u32>,
}

impl Context<'_> {
    /// The text of a message in the language, else its id.
    pub fn message(&self, id: &str) -> String {
        self.message_with(id, &[])
    }

    /// The text of a message with its arguments, else its id.
    pub fn message_with(&self, id: &str, args: &[(&'static str, String)]) -> String {
        let key = TextKey::message(id);
        self.registrar
            .text_tables()
            .get(&self.language, &key, args)
            .unwrap_or(key.id)
    }

    fn russian(&self) -> bool {
        self.language.tag() == "ru"
    }
}

/// A page as shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub id: String,
    pub title: String,
    /// The English page stands in for a missing Russian one ("Not translated yet").
    pub fallback: bool,
    pub blocks: Vec<Block<Span>>,
    /// The pages under it in the contents: id and title.
    pub children: Vec<(String, String)>,
    /// The related pages: id and title.
    pub related: Vec<(String, String)>,
}

/// The two files of a page, and the module that adds them; none: View's.
#[derive(Default)]
struct Files {
    by: Option<&'static str>,
    en: Option<Result<Source, ParseError>>,
    ru: Option<Result<Source, ParseError>>,
}

/// The help: pages, contents, scenes and entries.
pub struct Help {
    pages: BTreeMap<String, Files>,
    /// The contents: depth and page id, in order.
    contents: Vec<(usize, String)>,
    scenes: BTreeMap<String, String>,
    diagrams: BTreeMap<String, Diagram>,
    /// Who brings the files of a diagram, whole or not, by its id; none: View.
    diagram_owners: BTreeMap<String, Option<&'static str>>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) entry_problems: Vec<Problem>,
    /// Who adds an entry, by its name; none: View.
    pub(crate) entry_owners: BTreeMap<String, &'static str>,
    /// The problems of the tree's files as a whole: names, encodings, the contents.
    problems: Vec<Problem>,
}

impl Help {
    /// The help compiled into this build.
    pub fn builtin() -> &'static Help {
        static HELP: OnceLock<Help> = OnceLock::new();
        HELP.get_or_init(Help::compiled)
    }

    /// [`Help::builtin`], made anew.
    fn compiled() -> Help {
        let entries: Vec<EntryFile<'_>> = files::ENTRY_FILES
            .iter()
            .map(|(name, bytes, dated)| (*name, *bytes, dated.map(|(b, d)| (b, d.to_string()))))
            .collect();
        Help::new(files::HELP_FILES, &entries)
    }

    /// The help of `files` (paths under `help/` and their bytes) and `entries` (paths under
    /// `news/`, bytes, build and date).
    pub fn new(files: &[(&str, &[u8])], entries: &[EntryFile<'_>]) -> Help {
        let mut help = Help {
            pages: BTreeMap::new(),
            contents: Vec::new(),
            scenes: BTreeMap::new(),
            diagrams: BTreeMap::new(),
            diagram_owners: BTreeMap::new(),
            entries: Vec::new(),
            entry_problems: Vec::new(),
            entry_owners: BTreeMap::new(),
            problems: Vec::new(),
        };
        let of_view = |name: &str| format!("crates/ifpdf-view-help/help/{name}");
        let mut contents = None;
        let mut parts = Parts::default();
        for (name, bytes) in files {
            let file = of_view(name);
            // Before the test for UTF-8: a diagram's files are not all text.
            if parts.take(name, bytes).is_some() {
                continue;
            }
            let text = match text_of(bytes) {
                Ok(text) => text,
                Err(ParseError { line, text }) => {
                    help.problems.push(Problem { file, line, text });
                    continue;
                }
            };
            let page = |dir: &str| {
                name.strip_prefix(dir)
                    .and_then(|rest| rest.strip_suffix(".md"))
                    .filter(|id| page::is_page_id(id))
            };
            if *name == "contents.txt" {
                contents = Some((file, text));
            } else if let Some(id) = page("en/") {
                help.pages.entry(id.to_string()).or_default().en = Some(parse_page(text, true));
            } else if let Some(id) = page("ru/") {
                help.pages.entry(id.to_string()).or_default().ru = Some(parse_page(text, false));
            } else if let Some(id) = name
                .strip_prefix("scenes/")
                .and_then(|rest| rest.strip_suffix(".txt"))
                .filter(|id| page::is_page_id(id))
            {
                help.scenes.insert(id.to_string(), text.to_string());
            } else {
                help.problems.push(Problem {
                    file,
                    line: 1,
                    text: "not a file of the help tree".to_string(),
                });
            }
        }
        for (name, ParseError { line, text }) in help.add_parts(parts, None) {
            let file = of_view(&name);
            help.problems.push(Problem { file, line, text });
        }
        help.contents = match contents {
            None => RESERVED.iter().map(|id| (0, id.to_string())).collect(),
            Some((file, text)) => match parse_contents(text) {
                Ok(lines) => lines,
                Err(e) => {
                    help.problems.push(Problem {
                        file,
                        line: e.line,
                        text: e.text,
                    });
                    RESERVED.iter().map(|id| (0, id.to_string())).collect()
                }
            },
        };
        for (name, bytes, dated) in entries {
            let parsed = std::str::from_utf8(bytes)
                .map_err(|_| ParseError {
                    line: 1,
                    text: "not UTF-8".to_string(),
                })
                .and_then(|text| parse_entry(name, text, dated.clone()));
            match parsed {
                Ok(entry) => help.entries.push(entry),
                Err(e) => (help.entry_problems).push(news::problem(help.entry_file(name), e)),
            }
        }
        help.entries.sort_by(|a, b| a.name.cmp(&b.name));
        help
    }

    /// Adds the diagrams of `parts`, which `by` brings: their problems, each with its file. One with
    /// a problem is not there.
    pub(crate) fn add_parts(
        &mut self,
        parts: Parts<'_>,
        by: Option<&'static str>,
    ) -> Vec<(String, ParseError)> {
        (self.diagram_owners).extend(parts.ids().map(|id| (id.to_string(), by)));
        let (mut whole, mut problems) = parts.whole(by);
        whole.retain(|id, _| {
            let scene = self.scenes.contains_key(id);
            if scene {
                let text = format!("`{id}` is a scene too: the two share one set of ids");
                problems.push((format!("diagrams/{id}.txt"), ParseError { line: 1, text }));
            }
            !scene
        });
        self.diagrams.extend(whole);
        problems
    }

    /// The problems of the files as a whole and of every page that does not parse.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = self.problems.clone();
        for (id, files) in &self.pages {
            for (lang, file) in [("en", &files.en), ("ru", &files.ru)] {
                if let Some(Err(e)) = file {
                    out.push(Problem {
                        file: self.file(id, lang),
                        line: e.line,
                        text: e.text.clone(),
                    });
                }
            }
        }
        out.extend(self.entry_problems.iter().cloned());
        out
    }

    /// The file of a page in a language, as a problem names it ([`Problem::file`]).
    fn file(&self, id: &str, language: &str) -> String {
        match self.pages.get(id).and_then(|files| files.by) {
            Some(_) => self.short(id, language),
            None => format!("crates/ifpdf-view-help/help/{language}/{id}.md"),
        }
    }

    /// [`Help::file`] with View's under its folder `help/`.
    fn short(&self, id: &str, language: &str) -> String {
        match self.pages.get(id).and_then(|files| files.by) {
            Some(by) => format!("{by}: {language}/{id}.md"),
            None => format!("{language}/{id}.md"),
        }
    }

    /// The file of an entry, as a problem names it.
    fn entry_file(&self, name: &str) -> String {
        match self.entry_owners.get(name) {
            Some(by) => format!("{by}: {name}"),
            None => format!("crates/ifpdf-view-help/news/{name}"),
        }
    }

    /// The contents: depth and page id, in order.
    pub fn contents(&self) -> &[(usize, String)] {
        &self.contents
    }

    /// The ids of the pages written, English or Russian, in order.
    pub fn page_ids(&self) -> impl Iterator<Item = &str> {
        self.pages.keys().map(String::as_str)
    }

    /// Whether `id` is a page, written or reserved.
    pub fn has_page(&self, id: &str) -> bool {
        RESERVED.contains(&id)
            || self
                .pages
                .get(id)
                .is_some_and(|f| f.en.is_some() || f.ru.is_some())
    }

    /// The parsed file of a page in a language (`en` or `ru`), if it exists.
    pub fn source(&self, id: &str, language: &str) -> Option<&Result<Source, ParseError>> {
        let files = self.pages.get(id)?;
        match language {
            "ru" => files.ru.as_ref(),
            _ => files.en.as_ref(),
        }
    }

    /// The text of a scene file.
    pub fn scene(&self, id: &str) -> Option<&str> {
        self.scenes.get(id).map(String::as_str)
    }

    /// A diagram whose files are whole.
    pub fn diagram(&self, id: &str) -> Option<&Diagram> {
        self.diagrams.get(id)
    }

    /// The ids of the scenes, in order.
    pub fn scene_ids(&self) -> impl Iterator<Item = &str> {
        self.scenes.keys().map(String::as_str)
    }

    /// The entries, by name.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The page whose English head covers `reference` (`tool:view.hand`); of several
    /// first a module's whose extension stands before View now,
    /// then View's, then a module's.
    pub fn covering(&self, reference: &str, offer: &Offer) -> Option<&str> {
        let pages = || {
            (self.pages.iter()).filter_map(|(id, files)| match &files.en {
                Some(Ok(source)) if source.head.covers.iter().any(|c| c == reference) => {
                    Some((id.as_str(), files.by, source.head.extension.as_deref()))
                }
                _ => None,
            })
        };
        pages()
            .find(|(_, by, of)| by.is_some() && of.is_some_and(|id| offer.pages(id)))
            .or_else(|| pages().find(|(_, by, _)| by.is_none()))
            .or_else(|| pages().next())
            .map(|(id, ..)| id)
    }

    /// The page of a reference of what the code names: the one covering it, for a tab of the
    /// Settings window without one the page Settings.
    fn page_of(&self, reference: &str, offer: &Offer) -> Option<&str> {
        self.covering(reference, offer).or_else(|| {
            (reference.starts_with("tab:") && self.has_page(SETTINGS)).then_some(SETTINGS)
        })
    }

    /// The page "Learn more" of an entry opens for one of its references: a page itself, else the
    /// one of what the code names.
    pub(crate) fn learn_more(&self, reference: &str, offer: &Offer) -> Option<String> {
        match reference.strip_prefix("page:") {
            Some(page) => Some(page.to_string()),
            None => self.page_of(reference, offer).map(str::to_string),
        }
    }

    /// The page to open for `reference`: a page id itself, the page covering it, for a tab of the
    /// Settings window without one the page Settings, else Start, else the first page of the
    /// contents.
    pub fn target(&self, reference: &str, offer: &Offer) -> String {
        let page = reference.strip_prefix("page:").unwrap_or(reference);
        if self.has_page(page) {
            return page.to_string();
        }
        if let Some(id) = self.page_of(reference, offer) {
            return id.to_string();
        }
        if self.has_page(START) {
            return START.to_string();
        }
        self.contents
            .first()
            .map_or(KEYBOARD_SHORTCUTS.to_string(), |(_, id)| id.clone())
    }

    /// The source shown for `id` in the context's language and whether English stands in.
    fn shown(&self, id: &str, cx: &Context<'_>) -> Option<(&Result<Source, ParseError>, bool)> {
        let files = self.pages.get(id)?;
        match (&files.en, &files.ru, cx.russian()) {
            (_, Some(ru), true) => Some((ru, false)),
            (Some(en), _, true) => Some((en, true)),
            (Some(en), _, false) => Some((en, false)),
            (None, Some(ru), false) => Some((ru, false)),
            (None, None, _) => None,
        }
    }

    /// The title of a page as shown.
    pub fn title(&self, id: &str, cx: &Context<'_>) -> String {
        match id {
            KEYBOARD_SHORTCUTS => cx.message("help-keyboard-shortcuts"),
            ALL_COMMANDS => cx.message("help-all-commands"),
            WHATS_NEW => cx.message("help-whats-new"),
            _ => match self.shown(id, cx) {
                Some((Ok(source), _)) => {
                    let mut ignored = Vec::new();
                    spans_text(&render::runs(self, cx, &source.title, &mut ignored))
                }
                _ => id.to_string(),
            },
        }
    }

    /// The page `id` as shown in the context. Problems of rendering stand as notes on top.
    pub fn page(&self, id: &str, cx: &Context<'_>) -> Page {
        let mut problems = Vec::new();
        let (mut blocks, fallback, related) = match id {
            KEYBOARD_SHORTCUTS => (
                generated::keyboard_shortcuts(cx, Some(cx.platform)),
                false,
                Vec::new(),
            ),
            ALL_COMMANDS => (
                generated::all_commands(self, cx, Some(cx.platform)),
                false,
                Vec::new(),
            ),
            WHATS_NEW => (news::page(self, cx), false, Vec::new()),
            _ => match self.shown(id, cx) {
                None => (
                    vec![Block::Note(vec![Span::plain(
                        cx.message_with("help-no-page", &[("id", id.to_string())]),
                    )])],
                    false,
                    Vec::new(),
                ),
                Some((Err(e), fallback)) => {
                    let lang = if cx.russian() && !fallback {
                        "ru"
                    } else {
                        "en"
                    };
                    (
                        vec![Block::Note(vec![Span::plain(format!(
                            "{}:{}: {}",
                            self.file(id, lang),
                            e.line,
                            e.text
                        ))])],
                        fallback,
                        Vec::new(),
                    )
                }
                Some((Ok(source), fallback)) => {
                    let blocks = source
                        .blocks
                        .iter()
                        .map(|b| render::block(self, cx, b, &mut problems))
                        .collect();
                    let related = match self.source(id, "en") {
                        Some(Ok(en)) => en.head.related.clone(),
                        _ => Vec::new(),
                    };
                    (blocks, fallback, related)
                }
            },
        };
        let notes: Vec<Block<Span>> = problems
            .into_iter()
            .map(|p| Block::Note(vec![Span::plain(p)]))
            .collect();
        blocks.splice(0..0, notes);
        let titled = |id: &String| (id.clone(), self.title(id, cx));
        Page {
            id: id.to_string(),
            title: self.title(id, cx),
            fallback,
            blocks,
            children: self.children(id).iter().map(titled).collect(),
            related: related.iter().map(titled).collect(),
        }
    }

    /// The pages right under `id` in the contents.
    pub fn children(&self, id: &str) -> Vec<String> {
        let Some(at) = self.contents.iter().position(|(_, each)| each == id) else {
            return Vec::new();
        };
        let depth = self.contents.get(at).map_or(0, |(d, _)| *d);
        self.contents
            .iter()
            .skip(at + 1)
            .take_while(|(d, _)| *d > depth)
            .filter(|(d, _)| *d == depth + 1)
            .map(|(_, id)| id.clone())
            .collect()
    }

    /// The problems of rendering every reference of a page's file in the context: a name that
    /// does not resolve. [`Help::check`] uses it.
    pub fn reference_problems(&self, id: &str, language: &str, cx: &Context<'_>) -> Vec<String> {
        let mut problems = Vec::new();
        if let Some(Ok(source)) = self.source(id, language) {
            render::runs(self, cx, &source.title, &mut problems);
            for block in &source.blocks {
                render::block(self, cx, block, &mut problems);
            }
        }
        problems
    }
}

/// A file's text, else its problem.
fn text_of(bytes: &[u8]) -> Result<&str, ParseError> {
    std::str::from_utf8(bytes).map_err(|error| ParseError {
        line: line_at(bytes, error.valid_up_to()),
        text: "not UTF-8".to_string(),
    })
}

/// The line of the byte `at`, from 1.
fn line_at(bytes: &[u8], at: usize) -> usize {
    let before = bytes.get(..at).unwrap_or_default();
    before.iter().filter(|c| **c == b'\n').count() + 1
}

/// The lines of `contents.txt`: depth and page id.
pub fn parse_contents(text: &str) -> Result<Vec<(usize, String)>, ParseError> {
    parse_lines(text, 0)
}

/// Lines in the form of `contents.txt`, the first at the depth `most` at most.
fn parse_lines(text: &str, most: usize) -> Result<Vec<(usize, String)>, ParseError> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for (i, line) in page::lines(text)?.into_iter().enumerate() {
        let id = line.trim_start_matches(' ');
        let spaces = line.len() - id.len();
        let depth = spaces / 2;
        let fail = |text: &str| ParseError {
            line: i + 1,
            text: text.to_string(),
        };
        if spaces % 2 != 0 {
            return Err(fail("two spaces per level of depth"));
        }
        if depth > out.last().map_or(most, |(d, _)| d + 1) {
            return Err(fail("one level deeper than the line before at most"));
        }
        if !page::is_page_id(id) {
            return Err(fail("a line is a page id: runs of `a-z0-9` joined by `-`"));
        }
        out.push((depth, id.to_string()));
    }
    Ok(out)
}
