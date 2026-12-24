//! What's New: the entries of `news/` with
//! the build and the date git gave them, and the page that lists them.

use crate::page::{Block, ParseError, lines};
use crate::{Context, Help, Problem, Span};

/// The folder of the First preview's entries, under `news/`.
pub const FIRST_PREVIEW: &str = "first-preview/";

/// The kind of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    New,
    Improved,
    Fixed,
}

impl Kind {
    fn message(self) -> &'static str {
        match self {
            Kind::New => "help-news-new",
            Kind::Improved => "help-news-improved",
            Kind::Fixed => "help-news-fixed",
        }
    }
}

/// An entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its path under `news/`.
    pub name: String,
    pub kind: Kind,
    /// The references of "Learn more", `<kind>:<id>`, the first its target.
    pub pages: Vec<String>,
    pub scene: Option<String>,
    /// The English title and text.
    pub en: (String, String),
    /// The Russian title and text.
    pub ru: (String, String),
    /// The build (the count of commits) and the date git gave it; `None`: undated.
    pub dated: Option<(u32, String)>,
}

impl Entry {
    /// Whether it is one of the First preview's.
    pub fn first_preview(&self) -> bool {
        self.name.starts_with(FIRST_PREVIEW)
    }

    /// Whether it is of a build after `since`; a First preview entry is shown under no build.
    fn after(&self, since: u32) -> bool {
        !self.first_preview() && self.dated.as_ref().is_some_and(|(build, _)| *build > since)
    }
}

/// Parses an entry: a head (`kind:`, optional `pages:`, optional `scene:`), then
/// `## en: <title>`, its text, `## ru: <title>`, its text, apart by one blank line.
pub fn parse_entry(
    name: &str,
    text: &str,
    dated: Option<(u32, String)>,
) -> Result<Entry, ParseError> {
    let fail = |line: usize, text: &str| ParseError {
        line,
        text: text.to_string(),
    };
    let lines = lines(text)?;
    if lines.first() != Some(&"---") {
        return Err(fail(1, "an entry starts with the line `---` of its head"));
    }
    let mut kind = None;
    let mut pages = Vec::new();
    let mut scene = None;
    let mut at = 1;
    loop {
        let line = lines
            .get(at)
            .ok_or_else(|| fail(lines.len(), "the head has no closing line `---`"))?;
        at += 1;
        if *line == "---" {
            break;
        }
        match line.split_once(": ") {
            Some(("kind", "new")) => kind = Some(Kind::New),
            Some(("kind", "improved")) => kind = Some(Kind::Improved),
            Some(("kind", "fixed")) => kind = Some(Kind::Fixed),
            Some(("pages", value)) => pages = value.split(", ").map(str::to_string).collect(),
            Some(("scene", value)) => scene = Some(value.to_string()),
            _ => return Err(fail(at, "a line of the head is `kind`, `pages` or `scene`")),
        }
    }
    let kind = kind.ok_or_else(|| fail(at, "the head has no `kind`"))?;
    let mut half = |lang: &str| -> Result<(String, String), ParseError> {
        if lines.get(at) != Some(&"") {
            return Err(fail(at + 1, "one blank line before a language's title"));
        }
        let title = lines
            .get(at + 1)
            .and_then(|line| line.strip_prefix(&format!("## {lang}: ")))
            .ok_or_else(|| fail(at + 2, "`## <language>: <title>` here"))?;
        if lines.get(at + 2) != Some(&"") {
            return Err(fail(
                at + 3,
                "one blank line after the title, then the text",
            ));
        }
        at += 3;
        let start = at;
        while lines.get(at).is_some_and(|line| !line.is_empty()) {
            at += 1;
        }
        if at == start {
            return Err(fail(at + 1, "no text after the title"));
        }
        let text = lines.get(start..at).unwrap_or_default().join(" ");
        Ok((title.to_string(), text))
    };
    let en = half("en")?;
    let ru = half("ru")?;
    if at < lines.len() {
        return Err(fail(at + 1, "the entry ends after the Russian text"));
    }
    Ok(Entry {
        name: name.to_string(),
        kind,
        pages,
        scene,
        en,
        ru,
        dated,
    })
}

/// What's New's `since` for this opening, read before this opening records its own build:
/// the build `kept` by the previous opening, then `kept` becomes `this`. A
/// development build (`this` is `None`) counts nothing and keeps nothing.
pub fn opened(kept: &mut Option<u32>, this: Option<u32>) -> Option<u32> {
    let this = this?;
    let since = *kept;
    *kept = Some(this);
    since
}

/// The number of entries of builds after `since`: those of the First preview are never counted.
pub fn count_since(entries: &[Entry], since: u32) -> usize {
    entries.iter().filter(|e| e.after(since)).count()
}

/// The blocks of the page What's New, but for the entries of a module the program leaves out
/// ([`Offer::news`](ifpdf_view_commands::Offer::news)): the count line of those it lists (when
/// `cx.since` is set), the entries not in a build yet, then each build newest first, then the First preview; the entries that do not
/// parse as notes of their errors.
pub(crate) fn page(help: &Help, cx: &Context<'_>) -> Vec<Block<Span>> {
    let mut out = Vec::new();
    for problem in &help.entry_problems {
        out.push(Block::Note(vec![Span::plain(problem.to_string())]));
    }
    let listed = |e: &&Entry| !help.entry_owners.contains_key(&e.name) || cx.offer.news(&e.name);
    let entries: Vec<&Entry> = help.entries.iter().filter(listed).collect();
    if let Some(since) = cx.since {
        let number = entries.iter().filter(|e| e.after(since)).count();
        out.push(Block::Paragraph(vec![Span::plain(cx.message_with(
            "help-news-since",
            &[("app", cx.app.to_string()), ("number", number.to_string())],
        ))]));
    }
    let mut builds: Vec<(u32, &str)> = entries
        .iter()
        .filter(|e| !e.first_preview())
        .filter_map(|e| e.dated.as_ref().map(|(b, d)| (*b, d.as_str())))
        .collect();
    builds.sort_by_key(|(build, _)| std::cmp::Reverse(*build));
    builds.dedup_by_key(|(b, _)| *b);
    let undated: Vec<&Entry> = entries
        .iter()
        .copied()
        .filter(|e| !e.first_preview() && e.dated.is_none())
        .collect();
    if !undated.is_empty() {
        out.push(Block::Heading(vec![Span::plain(
            cx.message("help-news-undated"),
        )]));
        for entry in undated {
            push_entry(help, cx, entry, &mut out);
        }
    }
    for (build, date) in builds {
        out.push(Block::Heading(vec![Span::plain(cx.message_with(
            "help-news-build",
            &[("build", build.to_string()), ("date", date.to_string())],
        ))]));
        for entry in entries
            .iter()
            .filter(|e| !e.first_preview() && e.dated.as_ref().is_some_and(|(b, _)| *b == build))
        {
            push_entry(help, cx, entry, &mut out);
        }
    }
    let first: Vec<&Entry> = (entries.iter().copied())
        .filter(|e| e.first_preview())
        .collect();
    if !first.is_empty() {
        out.push(Block::Heading(vec![Span::plain(
            cx.message("help-news-first-preview"),
        )]));
        for entry in first {
            push_entry(help, cx, entry, &mut out);
        }
    }
    out
}

fn push_entry(help: &Help, cx: &Context<'_>, entry: &Entry, out: &mut Vec<Block<Span>>) {
    let (title, text) = if cx.language.tag() == "ru" {
        &entry.ru
    } else {
        &entry.en
    };
    out.push(Block::Paragraph(vec![
        Span::bold(cx.message(entry.kind.message())),
        Span::plain(" "),
        Span::bold(title.clone()),
    ]));
    let mut spans = vec![Span::plain(text.clone())];
    let target = (entry.pages.first()).and_then(|first| help.learn_more(first, cx.offer));
    if let Some(target) = target {
        spans.push(Span::plain(" "));
        spans.push(Span::link(cx.message("help-learn-more"), target));
    }
    out.push(Block::Paragraph(spans));
}

/// The problem of an entry that does not parse.
pub(crate) fn problem(file: String, error: ParseError) -> Problem {
    Problem {
        file,
        line: error.line,
        text: error.text,
    }
}
