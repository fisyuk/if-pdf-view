//! Search: one index per language, built at first
//! use. The units, ranked in this order: page titles, `words`, `##` headings, a table's first
//! cells, the generated pages' rows (command titles and hot keys), the page text. The Russian
//! index also holds the English titles, words and headings of the same pages. Case is folded,
//! and `ё` into `е`. A unit matches when every word typed is the start of one of its words.

use crate::page::Block;
use crate::{ALL_COMMANDS, Context, Help, KEYBOARD_SHORTCUTS, RESERVED, Span, spans_text};

/// The most results of one search.
pub const MAX_HITS: usize = 50;

const TITLE: u8 = 0;
const WORDS: u8 = 1;
const HEADING: u8 = 2;
const FIRST_CELL: u8 = 3;
const GENERATED_ROW: u8 = 4;
const TEXT: u8 = 5;

/// A result: the page, its title, and the text found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub page: String,
    pub title: String,
    pub text: String,
}

struct Unit {
    rank: u8,
    page: usize,
    text: String,
    words: Vec<String>,
}

/// The index of one language.
pub struct Index {
    /// Page ids and titles, in the contents' order, then the pages outside it.
    pages: Vec<(String, String)>,
    units: Vec<Unit>,
}

/// Lower case, `ё` as `е`.
fn fold(text: &str) -> String {
    text.to_lowercase().replace('ё', "е")
}

/// The folded words of a text.
fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

impl Index {
    /// The index of the help in the context's language.
    pub fn new(help: &Help, cx: &Context<'_>) -> Index {
        let mut ids: Vec<String> = help.contents().iter().map(|(_, id)| id.clone()).collect();
        for id in help.page_ids().chain(RESERVED) {
            if !ids.iter().any(|each| each == id) {
                ids.push(id.to_string());
            }
        }
        let mut index = Index {
            pages: Vec::new(),
            units: Vec::new(),
        };
        let english = Context {
            registrar: cx.registrar,
            offer: cx.offer,
            keys: cx.keys,
            language: ifpdf_view_commands::Language::ENGLISH,
            platform: cx.platform,
            app: cx.app,
            since: None,
        };
        for id in ids {
            let page = help.page(&id, cx);
            let at = index.pages.len();
            index.pages.push((id.clone(), page.title.clone()));
            index.add(TITLE, at, &page.title);
            let generated = id == KEYBOARD_SHORTCUTS || id == ALL_COMMANDS;
            if let Some(Ok(source)) = help.source(&id, cx.language.tag()) {
                for word in &source.head.words {
                    index.add(WORDS, at, word);
                }
            }
            for block in &page.blocks {
                index.block(at, block, generated);
            }
            if cx.language.tag() == "ru" && !RESERVED.contains(&id.as_str()) {
                index.add(TITLE, at, &help.title(&id, &english));
                if let Some(Ok(source)) = help.source(&id, "en") {
                    for word in &source.head.words {
                        index.add(WORDS, at, word);
                    }
                    for block in &help.page(&id, &english).blocks {
                        if let Block::Heading(spans) = block {
                            index.add(HEADING, at, &spans_text(spans));
                        }
                    }
                }
            }
        }
        index.units.sort_by_key(|u| u.rank);
        index
    }

    fn add(&mut self, rank: u8, page: usize, text: &str) {
        let words = words(text);
        if !words.is_empty() {
            self.units.push(Unit {
                rank,
                page,
                text: text.to_string(),
                words,
            });
        }
    }

    fn block(&mut self, at: usize, block: &Block<Span>, generated: bool) {
        match block {
            Block::Heading(spans) => self.add(HEADING, at, &spans_text(spans)),
            Block::Paragraph(spans) | Block::Note(spans) => self.add(TEXT, at, &spans_text(spans)),
            Block::List { items, .. } => {
                for item in items {
                    self.add(TEXT, at, &spans_text(item));
                }
            }
            Block::Table { rows, .. } => {
                for row in rows {
                    let mut cells = row.iter().map(|c| spans_text(c));
                    let first = cells.next().unwrap_or_default();
                    if generated {
                        // A command's title and its hot key, the last cell.
                        let key = row.last().map(|c| spans_text(c)).unwrap_or_default();
                        self.add(GENERATED_ROW, at, format!("{first} {key}").trim_end());
                    } else {
                        self.add(FIRST_CELL, at, &first);
                        for cell in cells {
                            self.add(TEXT, at, &cell);
                        }
                    }
                }
            }
            Block::Picture(_) | Block::Diagram(_) => {}
        }
    }

    /// The units that match `query`, best first, at most [`MAX_HITS`], each text once a page.
    pub fn find(&self, query: &str) -> Vec<Hit> {
        let typed = words(query);
        if typed.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<Hit> = Vec::new();
        for unit in &self.units {
            let matches = typed
                .iter()
                .all(|t| unit.words.iter().any(|w| w.starts_with(t.as_str())));
            if !matches {
                continue;
            }
            let Some((page, title)) = self.pages.get(unit.page) else {
                continue;
            };
            if out.iter().any(|h| h.page == *page && h.text == unit.text) {
                continue;
            }
            out.push(Hit {
                page: page.clone(),
                title: title.clone(),
                text: unit.text.clone(),
            });
            if out.len() == MAX_HITS {
                break;
            }
        }
        out
    }
}
