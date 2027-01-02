//! The help and What's New as static files for a web site: the
//! same pages the program shows, once for every system, with no layout, style or script.
//!
//!
//!
//!
//!
//! **Addresses**, for good, without the host: `/view/help/<page>`, `/view/whats-new`,
//! `/view/help/pictures/<file>`. The Russian pages have `/ru` in front; a picture has one address,
//! its name tells the language. JSON holds the English addresses.
//!
//! **`en/<page>.html`, `ru/<page>.html`**, for every page of the contents but `whats-new`: one block
//! per line. The title is not in the fragment but in the index, as are the pages under the page and
//! the related ones.
//! - `<h2 id>`, the id made of the English heading in both languages: lower case, the runs of
//!   `[a-z0-9]` joined by `-`, a repeat on the page with the first free one of `-2`, `-3`…; `<p>`;
//!   `<ul>` and `<ol>` with `<li>`; `<table>` with `<thead>` and `<tbody>`; a note as
//!   `<aside><p>`; a picture as `<figure><img src alt width height></figure>`, the size in logical
//!   pixels, the file at twice that.
//! - `<strong>`, `<a href>`, and `<kbd>` for a hot key.
//! - What differs by system: `<span class="mac">…</span><span class="pc">…</span>`, `pc` the text of
//!   Windows, and where Linux has another one, both joined by ` / `. The generated pages group the
//!   commands by the menu each declares, the same for every system.
//!
//! **`pictures/<scene>-<en|ru>-<12 hex digits of the SHA-256>.webp`**: the scenes the
//! pages show, and in the same form of name the diagrams, `<diagram>` for `<scene>`, each the file
//! as it is in the help.
//!
//! **`index.json`**: `version`, `view`, `commit` ([`Stamp`]); `contents`: `{page, depth}` in order;
//! `pages`: `{id, address, title: {en, ru}, related: [id], was: [id]}` for every page of the
//! contents, `whats-new` included, with `extension` where the page names one and `module` where a
//! module brings it; `files`: `{path, bytes, sha256}` of every other file, by path.
//!
//! **`whats-new.json`**: `entries`, the newest build first, then by name, and `first_preview` in its
//! order.
//!
//!
//!
//!
//! **`search-en.json`, `search-ru.json`**: `{id, title, words: [], text}` for every page of the
//! contents. `text` is the page's text without marks, a blank between blocks and cells, the texts of
//! the systems joined by ` / `; that of `whats-new` is the titles and texts of the entries exported.
//! `words` are the page's own, a Russian page's followed by the English title, words and headings; the
//! pages the program makes have none.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use ifpdf_view_commands::{Language, Offer, Platform, Registrar, standard_shortcuts};
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};

use crate::entry_name::without_task;
use crate::generated;
use crate::{
    ALL_COMMANDS, Block, Context, Entry, Help, Inline, KEYBOARD_SHORTCUTS, Kind, RESERVED, START,
    Span, WHATS_NEW, parse_scene, render,
};

/// The languages of the site, English first.
pub const LANGUAGES: [&str; 2] = ["en", "ru"];
/// The systems a page is rendered for, in the order of [`Run::texts`].
const PLATFORMS: [Platform; 3] = [Platform::MacOs, Platform::Windows, Platform::Linux];

/// From what the export is made; the caller names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// The program's version.
    pub version: String,
    /// The commit of View.
    pub view: String,
    /// The commit of the program that makes the export: View's own again, or that of a program
    /// built on View.
    pub commit: String,
}

/// A scene's picture in one language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// The size in logical pixels; the file has twice as many.
    pub width: u32,
    pub height: u32,
    pub webp: Vec<u8>,
}

/// The pictures by scene and language ([`LANGUAGES`]).
pub type Pictures = BTreeMap<(String, &'static str), Drawn>;

/// A file of the export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Its path in the folder, the parts joined by `/`.
    pub path: String,
    pub bytes: Vec<u8>,
}

/// The scenes the pages of the contents show, by id, each once: those to draw in both languages.
pub fn scenes(help: &Help) -> Vec<String> {
    shown(help, |block| match block {
        Block::Picture(scene) => Some(scene.clone()),
        _ => None,
    })
}

/// The diagrams the pages of the contents show, by id, each once.
pub fn diagrams(help: &Help) -> Vec<String> {
    shown(help, |block| match block {
        Block::Diagram(diagram) => Some(diagram.clone()),
        _ => None,
    })
}

/// What `of` finds in the blocks of the contents' pages, in order, each once.
fn shown(help: &Help, of: fn(&Block<Inline>) -> Option<String>) -> Vec<String> {
    let mut out = Vec::new();
    for (_, id) in help.contents() {
        for language in LANGUAGES {
            if let Some(Ok(source)) = help.source(id, language) {
                out.extend(source.blocks.iter().filter_map(of));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The files of the export, or every problem found, each naming its file. `app` is the name of the
/// program. Everything is offered: the export describes the program, not one user's arrangement.
pub fn files(
    help: &Help,
    registrar: &Registrar,
    app: &str,
    stamp: &Stamp,
    pictures: &Pictures,
) -> Result<Vec<File>, Vec<String>> {
    let offer = Offer::default();
    let mut site = Site {
        help,
        registrar,
        offer: &offer,
        app,
        problems: Vec::new(),
        files: Vec::new(),
    };
    let figures = site.figures(pictures);
    let news = site.news();
    let (pages, search) = site.pages(&figures, &news);
    let entries = |of: &[Exported<'_>]| of.iter().map(|each| each.json.clone()).collect();
    let (first, dated): (Vec<_>, Vec<_>) =
        (news.into_iter()).partition(|each| each.entry.first_preview());
    let (dated, first): (Vec<Value>, Vec<Value>) = (entries(&dated), entries(&first));
    site.json(
        "whats-new.json",
        &json!({ "entries": dated, "first_preview": first }),
    );
    for (language, list) in LANGUAGES.into_iter().zip(search) {
        site.json(&format!("search-{language}.json"), &Value::Array(list));
    }
    if !site.problems.is_empty() {
        return Err(site.problems);
    }
    site.files.sort_by(|a, b| a.path.cmp(&b.path));
    let contents: Vec<Value> = (help.contents().iter())
        .map(|(depth, page)| json!({ "page": page, "depth": depth }))
        .collect();
    let list: Vec<Value> = (site.files.iter())
        .map(|file| {
            json!({ "path": file.path, "bytes": file.bytes.len(), "sha256": sha256(&file.bytes) })
        })
        .collect();
    let index = json!({
        "version": stamp.version,
        "view": stamp.view,
        "commit": stamp.commit,
        "contents": contents,
        "pages": pages,
        "files": list,
    });
    site.json("index.json", &index);
    Ok(site.files)
}

/// The SHA-256 of `bytes` in hex digits.
fn sha256(bytes: &[u8]) -> String {
    (Sha256::digest(bytes).iter())
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What stands before the addresses of a language.
fn before(language: &str) -> &'static str {
    if language == "ru" { "/ru" } else { "" }
}

/// The address on the site `site` of the page `page` in `language`: the one the export gives it,
/// but for the start page, whose address is the folder of the help. The Help window's sections
/// have no ids of their own, so no address has a `#section`.
pub fn web_address(site: &str, page: &str, language: &str) -> String {
    let site = site.trim_end_matches('/');
    match page {
        START => format!("{site}{}/view/help", before(language)),
        _ => format!("{site}{}", address(page, language)),
    }
}

/// The address of a page.
fn address(page: &str, language: &str) -> String {
    let before = before(language);
    match page {
        WHATS_NEW => format!("{before}/view/{WHATS_NEW}"),
        _ => format!("{before}/view/help/{page}"),
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The texts that are there, joined as the site shows those of two systems.
fn either(texts: &[&str]) -> String {
    let there: Vec<&str> = (texts.iter().copied())
        .filter(|text| !text.is_empty())
        .collect();
    there.join(" / ")
}

/// A run of text on every system.
struct Run {
    /// By [`PLATFORMS`].
    texts: [String; 3],
    bold: bool,
    link: Option<String>,
    key: bool,
}

impl Run {
    /// The run of the systems' spans, if they differ by their text alone.
    fn of([mac, windows, linux]: [&Span; 3]) -> Option<Run> {
        let marks = |span: &Span| (span.bold, span.link.clone(), span.key);
        let (bold, link, key) = marks(mac);
        (marks(windows) == marks(mac) && marks(linux) == marks(mac)).then(|| Run {
            texts: [mac, windows, linux].map(|span| span.text.clone()),
            bold,
            link,
            key,
        })
    }

    /// The text of macOS and that of the others; none for these where all have one.
    fn sides(&self) -> (&str, Option<String>) {
        let [mac, windows, linux] = &self.texts;
        if windows == linux {
            (mac, (mac != windows).then(|| windows.clone()))
        } else {
            (mac, Some(either(&[windows, linux])))
        }
    }

    fn text(&self) -> String {
        match self.sides() {
            (all, None) => all.to_string(),
            (mac, Some(pc)) => either(&[mac, &pc]),
        }
    }

    fn html(&self, language: &str) -> String {
        let marked = |text: &str| match self.key {
            true => format!("<kbd>{}</kbd>", escaped(text)),
            false => escaped(text),
        };
        let side = |class: &str, text: &str| match text {
            "" => String::new(),
            _ => format!("<span class=\"{class}\">{}</span>", marked(text)),
        };
        let inner = match self.sides() {
            (all, None) => marked(all),
            (mac, Some(pc)) => side("mac", mac) + &side("pc", &pc),
        };
        match &self.link {
            Some(page) => format!("<a href=\"{}\">{inner}</a>", address(page, language)),
            None => inner,
        }
    }
}

/// The items of the systems' lists taken together, if the lists are equally long and `with` takes
/// each three.
fn together<T, U>(
    [mac, windows, linux]: [&Vec<T>; 3],
    with: impl Fn([&T; 3]) -> Option<U>,
) -> Option<Vec<U>> {
    if mac.len() != windows.len() || mac.len() != linux.len() {
        return None;
    }
    let others = windows.iter().zip(linux);
    (mac.iter().zip(others))
        .map(|(mac, (windows, linux))| with([mac, windows, linux]))
        .collect()
}

fn runs(each: [&Vec<Span>; 3]) -> Option<Vec<Run>> {
    together(each, Run::of)
}

/// The same runs without their texts, for a system that has none of them.
fn silent(runs: &[Span]) -> Vec<Span> {
    let silent = |span: &Span| Span {
        text: String::new(),
        ..span.clone()
    };
    runs.iter().map(silent).collect()
}

/// The runs of a cell on every system; one that has fewer, as a command with one hot key less,
/// says nothing there.
fn cell(each: [&Vec<Span>; 3]) -> Option<Vec<Run>> {
    let longest = each.into_iter().max_by_key(|runs| runs.len())?;
    let [mac, windows, linux] = each.map(|runs| {
        let rest = longest.get(runs.len()..).unwrap_or_default();
        [runs.clone(), silent(rest)].concat()
    });
    runs([&mac, &windows, &linux])
}

/// The rows of a table on every system. A row that a system lacks, as that of hot keys the system
/// keeps for itself, stands there with its name and no keys.
fn rows(each: [&Vec<Vec<Vec<Span>>>; 3]) -> Option<Vec<Vec<Vec<Run>>>> {
    let longest = each.into_iter().max_by_key(|rows| rows.len())?;
    let whole = |own: &Vec<Vec<Vec<Span>>>| {
        let mut own = own.iter().peekable();
        let mut whole = Vec::new();
        for (at, row) in longest.iter().enumerate() {
            let all_left = own.len() == longest.len() - at;
            match own.next_if(|own| all_left || own.first() == row.first()) {
                Some(own) => whole.push(own.clone()),
                None => {
                    let mut row = row.clone();
                    for keys in row.iter_mut().skip(1) {
                        *keys = silent(keys);
                    }
                    whole.push(row);
                }
            }
        }
        own.next().is_none().then_some(whole)
    };
    let [mac, windows, linux] = each.map(whole);
    together([&mac?, &windows?, &linux?], |row| together(row, cell))
}

/// A block on every system, if its parts are the same in number.
fn block(each: [&Block<Span>; 3]) -> Option<Block<Run>> {
    Some(match each {
        [Block::Heading(a), Block::Heading(b), Block::Heading(c)] => {
            Block::Heading(runs([a, b, c])?)
        }
        [
            Block::Paragraph(a),
            Block::Paragraph(b),
            Block::Paragraph(c),
        ] => Block::Paragraph(runs([a, b, c])?),
        [Block::Note(a), Block::Note(b), Block::Note(c)] => Block::Note(runs([a, b, c])?),
        [
            Block::List { ordered, items: a },
            Block::List { items: b, .. },
            Block::List { items: c, .. },
        ] => Block::List {
            ordered: *ordered,
            items: together([a, b, c], runs)?,
        },
        [
            Block::Table { heads: a, rows: d },
            Block::Table { heads: b, rows: e },
            Block::Table { heads: c, rows: f },
        ] => Block::Table {
            heads: together([a, b, c], runs)?,
            rows: rows([d, e, f])?,
        },
        [Block::Picture(a), Block::Picture(b), Block::Picture(c)] if a == b && a == c => {
            Block::Picture(a.clone())
        }
        [Block::Diagram(a), Block::Diagram(b), Block::Diagram(c)] if a == b && a == c => {
            Block::Diagram(a.clone())
        }
        _ => return None,
    })
}

/// Runs as marked text, one `<strong>` around neighbors in bold; a run without a text writes nothing.
fn inline(runs: &[Run], language: &str) -> String {
    let there: Vec<&Run> = (runs.iter())
        .filter(|run| run.texts.iter().any(|text| !text.is_empty()))
        .collect();
    let mut out = String::new();
    for part in there.chunk_by(|a, b| a.bold == b.bold) {
        let html: String = part.iter().map(|run| run.html(language)).collect();
        match part.first() {
            Some(run) if run.bold => out.push_str(&format!("<strong>{html}</strong>")),
            _ => out.push_str(&html),
        }
    }
    out
}

fn text_of(runs: &[Run]) -> String {
    runs.iter().map(Run::text).collect()
}

/// The texts of a block, those of its items or cells apart.
fn texts(block: &Block<Run>) -> Vec<String> {
    match block {
        Block::Heading(runs) | Block::Paragraph(runs) | Block::Note(runs) => vec![text_of(runs)],
        Block::List { items, .. } => items.iter().map(|item| text_of(item)).collect(),
        Block::Table { heads, rows } => (heads.iter().chain(rows.iter().flatten()))
            .map(|cell| text_of(cell))
            .collect(),
        Block::Picture(_) | Block::Diagram(_) => Vec::new(),
    }
}

fn joined(texts: impl Iterator<Item = String>) -> String {
    let there: Vec<String> = texts.filter(|text| !text.is_empty()).collect();
    there.join(" ")
}

/// The id of a heading by its English text; empty: the text has none.
fn slug(heading: &str) -> String {
    let lower = heading.to_lowercase();
    let runs: Vec<&str> = (lower.split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit()))
        .filter(|run| !run.is_empty())
        .collect();
    runs.join("-")
}

/// A page in one language, the same for every system.
struct Shown {
    title: String,
    blocks: Vec<Block<Run>>,
}

/// An entry that goes to the site.
struct Exported<'a> {
    entry: &'a Entry,
    json: Value,
}

struct Site<'a> {
    help: &'a Help,
    registrar: &'a Registrar,
    offer: &'a Offer,
    app: &'a str,
    problems: Vec<String>,
    files: Vec<File>,
}

impl<'a> Site<'a> {
    fn json(&mut self, path: &str, value: &Value) {
        self.files.push(File {
            path: path.to_string(),
            bytes: format!("{value:#}\n").into_bytes(),
        });
    }

    /// The pictures' files, and the `<figure>` of each by its scene or diagram and language.
    fn figures(&mut self, pictures: &Pictures) -> BTreeMap<(String, &'static str), String> {
        let mut out = BTreeMap::new();
        for id in scenes(self.help) {
            let file = format!("scenes/{id}.txt");
            let scene = match self.help.scene(&id).map(parse_scene) {
                Some(Ok(scene)) => scene,
                Some(Err(error)) => {
                    let problem = format!("{file}:{}: {}", error.line, error.text);
                    self.problems.push(problem);
                    continue;
                }
                None => {
                    self.problems.push(format!("{file}: no such scene"));
                    continue;
                }
            };
            for (language, alt) in LANGUAGES.into_iter().zip([&scene.alt_en, &scene.alt_ru]) {
                let key = (id.clone(), language);
                let drawn = pictures.get(&key);
                if alt.is_none() {
                    self.problems.push(format!("{file}: no `alt {language}`"));
                }
                if drawn.is_none() {
                    let problem = format!("{file}: no picture in `{language}`");
                    self.problems.push(problem);
                }
                let (Some(alt), Some(drawn)) = (alt, drawn) else {
                    continue;
                };
                let size = (drawn.width, drawn.height);
                let figure = self.figure(&id, language, alt, size, &drawn.webp);
                out.insert(key, figure);
            }
        }
        for id in diagrams(self.help) {
            let Some(diagram) = self.help.diagram(&id) else {
                self.problems
                    .push(format!("diagrams/{id}: no such diagram"));
                continue;
            };
            for language in LANGUAGES {
                let one = diagram.drawing(language);
                let size = (one.width, one.height);
                let figure = self.figure(&id, language, &one.alt, size, &one.webp);
                out.insert((id.clone(), language), figure);
            }
        }
        out
    }

    /// Writes the file of a picture: its `<figure>`.
    fn figure(
        &mut self,
        id: &str,
        language: &str,
        alt: &str,
        (width, height): (u32, u32),
        webp: &[u8],
    ) -> String {
        let hash: String = sha256(webp).chars().take(12).collect();
        let path = format!("pictures/{id}-{language}-{hash}.webp");
        let figure = format!(
            "<figure><img src=\"/view/help/{path}\" alt=\"{}\" width=\"{width}\" \
             height=\"{height}\"></figure>",
            escaped(alt)
        );
        let bytes = webp.to_vec();
        self.files.push(File { path, bytes });
        figure
    }

    /// The pages of the contents: their files, their places in the index and in each language's
    /// search.
    fn pages(
        &mut self,
        figures: &BTreeMap<(String, &'static str), String>,
        news: &[Exported<'_>],
    ) -> (Vec<Value>, [Vec<Value>; 2]) {
        let help = self.help;
        let mut pages = Vec::new();
        let [mut english, mut russian] = [Vec::new(), Vec::new()];
        for (_, id) in help.contents() {
            let shown = LANGUAGES.map(|language| self.shown(id, language));
            let [Some(en), Some(ru)] = shown else {
                continue;
            };
            let ids = self.heading_ids(id, &en.blocks);
            for (language, page) in LANGUAGES.into_iter().zip([&en, &ru]) {
                if id != WHATS_NEW {
                    self.fragment(id, language, page, &ids, figures);
                }
            }

            let head = match help.source(id, "en") {
                Some(Ok(source)) => source.head.clone(),
                _ => Default::default(),
            };
            let mut place = Map::new();
            place.insert("id".into(), json!(id));
            place.insert("address".into(), json!(address(id, "en")));
            place.insert("title".into(), json!({ "en": &en.title, "ru": &ru.title }));
            place.insert("related".into(), json!(head.related));
            place.insert("was".into(), json!(head.was));
            if let Some(extension) = &head.extension {
                place.insert("extension".into(), json!(extension));
            }
            if let Some(by) = help.pages.get(id).and_then(|files| files.by) {
                place.insert("module".into(), json!(by));
            }
            pages.push(Value::Object(place));

            let own = match help.source(id, "ru") {
                Some(Ok(source)) => source.head.words.clone(),
                _ => Vec::new(),
            };
            let mut words = own;
            if !RESERVED.contains(&id.as_str()) {
                words.push(en.title.clone());
                words.extend(head.words.iter().cloned());
                words.extend(en.blocks.iter().filter_map(|block| match block {
                    Block::Heading(runs) => Some(text_of(runs)),
                    _ => None,
                }));
            }
            let found = |page: &Shown, language: &str, words: &[String]| {
                let text = match id.as_str() {
                    WHATS_NEW => joined(news.iter().flat_map(|each| {
                        let (title, text) = match language {
                            "ru" => &each.entry.ru,
                            _ => &each.entry.en,
                        };
                        [title.clone(), text.clone()]
                    })),
                    _ => joined(page.blocks.iter().flat_map(texts)),
                };
                json!({ "id": id, "title": &page.title, "words": words, "text": text })
            };
            english.push(found(&en, "en", &head.words));
            russian.push(found(&ru, "ru", &words));
        }
        (pages, [english, russian])
    }

    /// The file of a page in a language, as a problem names it.
    fn file(&self, id: &str, language: &str) -> String {
        match RESERVED.contains(&id) {
            true => format!("the page `{id}` in `{language}`"),
            false => self.help.short(id, language),
        }
    }

    /// The page in a language; none, with its problem told: it cannot be shown, or not once for every
    /// system.
    fn shown(&mut self, id: &str, language: &str) -> Option<Shown> {
        let help = self.help;
        let file = self.file(id, language);
        let source = match help.source(id, language) {
            Some(Ok(source)) => Some(source),
            Some(Err(error)) => {
                let problem = format!("{file}:{}: {}", error.line, error.text);
                self.problems.push(problem);
                return None;
            }
            None if RESERVED.contains(&id) => None,
            None => {
                self.problems.push(format!("{file}: no such file"));
                return None;
            }
        };
        let mut problems = Vec::new();
        let each = PLATFORMS.map(|platform| {
            let cx = Context {
                registrar: self.registrar,
                offer: self.offer,
                keys: &standard_shortcuts(self.registrar, self.offer, platform),
                language: Language::new(language),
                platform,
                app: self.app,
                since: None,
            };
            match (id, source) {
                (_, Some(source)) => {
                    let title = render::runs(help, &cx, &source.title, &mut problems);
                    let blocks = (source.blocks.iter())
                        .map(|block| render::block(help, &cx, block, &mut problems))
                        .collect();
                    (crate::spans_text(&title), blocks)
                }
                (KEYBOARD_SHORTCUTS, _) => (
                    help.title(id, &cx),
                    generated::keyboard_shortcuts(&cx, None),
                ),
                (ALL_COMMANDS, _) => (
                    help.title(id, &cx),
                    generated::all_commands(help, &cx, None),
                ),
                // What's New is no fragment.
                _ => (help.title(id, &cx), Vec::new()),
            }
        });
        // A reference that names nothing is found on every system.
        problems.sort();
        problems.dedup();
        for problem in &problems {
            self.problems.push(format!("{file}: {problem}"));
        }
        let [(title, mac), (second, windows), (third, linux)] = each;
        if title != second || title != third {
            self.problems.push(format!(
                "{file}: the title differs by system: {}",
                either(&[&title, &second, &third])
            ));
        }
        match together([&mac, &windows, &linux], block) {
            Some(blocks) => problems.is_empty().then_some(Shown { title, blocks }),
            None => {
                self.problems.push(format!(
                    "{file}: the blocks or the runs of a block are not the same in number on every \
                     system"
                ));
                None
            }
        }
    }

    /// The ids of a page's headings, by its English blocks.
    fn heading_ids(&mut self, page: &str, blocks: &[Block<Run>]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for block in blocks {
            let Block::Heading(runs) = block else {
                continue;
            };
            let heading = text_of(runs);
            let id = slug(&heading);
            if runs.iter().any(|run| run.sides().1.is_some()) {
                let file = self.file(page, "en");
                let problem = format!("{file}: the heading `{heading}` differs by system");
                self.problems.push(problem);
            } else if id.is_empty() {
                let file = self.file(page, "en");
                let problem =
                    format!("{file}: the heading `{heading}` has no letter or digit for its id");
                self.problems.push(problem);
            }
            let free = (2..)
                .map(|n| format!("{id}-{n}"))
                .find(|each| !out.contains(each));
            match free {
                Some(next) if out.contains(&id) => out.push(next),
                _ => out.push(id),
            }
        }
        out
    }

    /// The file of a page in a language.
    fn fragment(
        &mut self,
        id: &str,
        language: &'static str,
        page: &Shown,
        ids: &[String],
        figures: &BTreeMap<(String, &'static str), String>,
    ) {
        let text = |runs: &Vec<Run>| inline(runs, language);
        let mut ids = ids.iter();
        let mut equal = true;
        let mut out = String::new();
        for block in &page.blocks {
            let html = match block {
                Block::Heading(runs) => match ids.next() {
                    Some(id) => format!("<h2 id=\"{id}\">{}</h2>", text(runs)),
                    None => {
                        equal = false;
                        continue;
                    }
                },
                Block::Paragraph(runs) => format!("<p>{}</p>", text(runs)),
                Block::Note(runs) => format!("<aside><p>{}</p></aside>", text(runs)),
                Block::List { ordered, items } => {
                    let tag = if *ordered { "ol" } else { "ul" };
                    let items: String = (items.iter())
                        .map(|item| format!("<li>{}</li>", text(item)))
                        .collect();
                    format!("<{tag}>{items}</{tag}>")
                }
                Block::Table { heads, rows } => {
                    let row = |cells: &Vec<Vec<Run>>, tag: &str| {
                        let cells: String = (cells.iter())
                            .map(|cell| format!("<{tag}>{}</{tag}>", text(cell)))
                            .collect();
                        format!("<tr>{cells}</tr>")
                    };
                    let body: String = rows.iter().map(|cells| row(cells, "td")).collect();
                    format!(
                        "<table><thead>{}</thead><tbody>{body}</tbody></table>",
                        row(heads, "th")
                    )
                }
                // One without its figure is told among the pictures.
                Block::Picture(id) | Block::Diagram(id) => (figures.get(&(id.clone(), language)))
                    .cloned()
                    .unwrap_or_default(),
            };
            out.push_str(&html);
            out.push('\n');
        }
        if !equal || ids.next().is_some() {
            let file = self.file(id, language);
            let problem = format!("{file}: not as many headings as in the English page");
            self.problems.push(problem);
        }
        self.files.push(File {
            path: format!("{language}/{id}.html"),
            bytes: out.into_bytes(),
        });
    }

    /// The entries that go to the site: the dated ones, the newest build first, then by name, and
    /// those of the First preview in their order.
    fn news(&mut self) -> Vec<Exported<'a>> {
        let help = self.help;
        let mut out: Vec<(String, Exported<'a>)> = Vec::new();
        let mut names: BTreeMap<String, String> = BTreeMap::new();
        for problem in &help.entry_problems {
            self.problems.push(problem.to_string());
        }
        let of_view = || {
            (help.entries.iter())
                .filter(|entry| !help.entry_owners.contains_key(&entry.name))
                .filter(|entry| !entry.first_preview())
        };
        if of_view().next().is_some() && of_view().all(|entry| entry.dated.is_none()) {
            self.problems.push(
                "crates/ifpdf-view-help/news/: git dated no entry, so What's New would be empty: \
                 build from a clone with its history"
                    .to_string(),
            );
        }
        for entry in &help.entries {
            let file = help.entry_file(&entry.name);
            let name = entry.name.rsplit('/').next().unwrap_or_default();
            let name = without_task(name);
            let name = name.strip_suffix(".md").unwrap_or(&name).to_string();
            if let Some(first) = names.get(&name) {
                let problem =
                    format!("{file}: its name on the site is `{name}`, as that of {first}");
                self.problems.push(problem);
                continue;
            }
            names.insert(name.clone(), file);
            let dated = match (&entry.dated, entry.first_preview()) {
                (_, true) => None,
                (Some(dated), false) => Some(dated),
                (None, false) => continue,
            };
            let mut json = Map::new();
            json.insert("name".into(), json!(name));
            let kind = match entry.kind {
                Kind::New => "new",
                Kind::Improved => "improved",
                Kind::Fixed => "fixed",
            };
            json.insert("kind".into(), json!(kind));
            if let Some((build, day)) = dated {
                json.insert("build".into(), json!(build));
                json.insert("day".into(), json!(day));
            }
            let html = |text: &str| format!("<p>{}</p>", escaped(text));
            let ((en, en_text), (ru, ru_text)) = (&entry.en, &entry.ru);
            json.insert("title".into(), json!({ "en": en, "ru": ru }));
            json.insert(
                "html".into(),
                json!({ "en": html(en_text), "ru": html(ru_text) }),
            );
            let mut pages: Vec<String> = Vec::new();
            for reference in &entry.pages {
                if let Some(page) = help.learn_more(reference, self.offer) {
                    let page = address(&page, "en");
                    if !pages.contains(&page) {
                        pages.push(page);
                    }
                }
            }
            json.insert("pages".into(), json!(pages));
            if let Some(by) = help.entry_owners.get(&entry.name) {
                json.insert("module".into(), json!(by));
            }
            let json = Value::Object(json);
            out.push((name, Exported { entry, json }));
        }
        // The entries stand by the paths of their files, so those of the First preview keep theirs.
        out.sort_by_key(
            |(name, each)| match (&each.entry.dated, each.entry.first_preview()) {
                (Some((build, _)), false) => (false, Reverse(*build), name.clone()),
                _ => (true, Reverse(0), String::new()),
            },
        );
        out.into_iter().map(|(_, each)| each).collect()
    }
}
