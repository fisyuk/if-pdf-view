//! The parser of a page file into its model:
//! the head, the title and the blocks with their inline runs. Line based, our own: the subset is
//! small, and a Markdown parser would accept a wider syntax we would then have to refuse.

use ifpdf_view_commands::{Key, SettingsTab};

/// A problem of a file at its line (from 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub text: String,
}

fn fail<T>(line: usize, text: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError {
        line,
        text: text.into(),
    })
}

/// A reference of a page's text: it renders the current name of what it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reference {
    Cmd(String),
    Menu(String),
    Tool(String),
    Panel(String),
    Check(String),
    Key(Key),
    Page(String),
    /// The program's name.
    App,
}

/// An inline run: text or a reference, bold or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inline {
    Text { text: String, bold: bool },
    Ref { reference: Reference, bold: bool },
}

/// A block of a page, its runs of type `T`: [`Inline`] as written, [`crate::Span`] as shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block<T> {
    Heading(Vec<T>),
    Paragraph(Vec<T>),
    List {
        ordered: bool,
        items: Vec<Vec<T>>,
    },
    Table {
        heads: Vec<Vec<T>>,
        rows: Vec<Vec<Vec<T>>>,
    },
    Note(Vec<T>),
    /// A scene's picture, by the scene id.
    Picture(String),
    /// A diagram, by its id.
    Diagram(String),
}

/// The head of a page. `covers` holds references `<kind>:<id>` (`tool:view.hand`); `extension` the
/// id of the module's extension the page is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub covers: Vec<String>,
    pub extension: Option<String>,
    pub related: Vec<String>,
    /// The ids the page had before.
    pub was: Vec<String>,
    pub words: Vec<String>,
}

/// A page file as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub head: Head,
    pub title: Vec<Inline>,
    pub blocks: Vec<Block<Inline>>,
}

/// The kinds a page's head may cover.
pub const COVER_KINDS: [&str; 5] = ["tool", "panel", "check", "cmd", "tab"];

/// Whether `id` is a tab of the Settings window of View's own, the one of updates too, which shows
/// only in a program with a source of them.
pub(crate) fn is_own_tab(id: &str) -> bool {
    let mut own = SettingsTab::ALL.into_iter().chain([SettingsTab::Updates]);
    own.any(|tab| tab.id() == id)
}

/// Whether `reference` has the form of one a page's head may cover: a kind and an id of the code,
/// for a tab of the Settings window also one of View's own, whose ids are one word.
fn is_covered(reference: &str) -> bool {
    reference.split_once(':').is_some_and(|(kind, id)| {
        COVER_KINDS.contains(&kind) && (is_code_id(id) || (kind == "tab" && is_own_tab(id)))
    })
}

/// Words of `[a-z0-9]` joined by `.`: the id of an extension, one word or more.
fn is_words(id: &str) -> bool {
    id.split('.').all(|run| {
        !run.is_empty()
            && run
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

/// The id of a page, a scene or a diagram: runs of `[a-z0-9]` joined by `-`.
pub fn is_page_id(id: &str) -> bool {
    !id.is_empty()
        && id.split('-').all(|run| {
            !run.is_empty()
                && run
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// The id of a command, tool, panel or check: runs of `[a-z0-9]` joined by `.`, two or more.
pub fn is_code_id(id: &str) -> bool {
    id.contains('.') && is_words(id)
}

/// The lines of a file that is UTF-8 with LF line ends and one line break at its end.
pub(crate) fn lines(text: &str) -> Result<Vec<&str>, ParseError> {
    if let Some(at) = text.find('\r') {
        return fail(
            text[..at].matches('\n').count() + 1,
            "a carriage return: a line ends with `\\n` alone",
        );
    }
    let Some(body) = text.strip_suffix('\n') else {
        return fail(
            text.matches('\n').count() + 1,
            "no line break at the end: the file ends with one",
        );
    };
    let lines: Vec<&str> = body.split('\n').collect();
    if lines.last() == Some(&"") {
        return fail(
            lines.len(),
            "a blank line at the end: the file ends with one line break",
        );
    }
    Ok(lines)
}

/// Parses a page file; `english`: a file of `en/`, whose head may hold `covers`,
/// `extension`, `related` and `was`.
pub fn parse_page(text: &str, english: bool) -> Result<Source, ParseError> {
    let lines = lines(text)?;
    let mut at = 0;
    let mut head = Head::default();
    if lines.first() == Some(&"---") {
        at = 1;
        let keys: &[&str] = if english {
            &["covers", "extension", "related", "was", "words"]
        } else {
            &["words"]
        };
        let mut last: Option<usize> = None;
        loop {
            let Some(&line) = lines.get(at) else {
                return fail(lines.len(), "the head has no closing line `---`");
            };
            let number = at + 1;
            at += 1;
            if line == "---" {
                break;
            }
            let Some((key, value)) = line.split_once(": ") else {
                return fail(number, "a line of the head is `<key>: <value>`");
            };
            let Some(index) = keys.iter().position(|k| *k == key) else {
                return fail(
                    number,
                    if english {
                        format!(
                            "unknown key `{key}`: the head has `covers`, `extension`, `related`, \
                             `was`, `words`"
                        )
                    } else {
                        format!(
                            "`{key}` in a Russian page: its head has `words` only; the rest is the \
                             English file's"
                        )
                    },
                );
            };
            if last.is_some_and(|last| index <= last) {
                return fail(
                    number,
                    format!(
                        "`{key}` out of order or twice: `covers`, `extension`, `related`, `was`, \
                         `words`"
                    ),
                );
            }
            last = Some(index);
            let values: Vec<String> = value.split(", ").map(str::to_string).collect();
            if values.iter().any(|v| v.trim().is_empty() || v.trim() != v) {
                return fail(
                    number,
                    format!(
                        "`{key}`: an empty item, or blanks at an item's ends; items join by `, `"
                    ),
                );
            }
            match key {
                "covers" => {
                    if let Some(item) = values.iter().find(|item| !is_covered(item)) {
                        return fail(
                            number,
                            format!(
                                "`{item}`: a covered reference is `tool:`, `panel:`, `check:`, \
                                 `cmd:` or `tab:` and an id of the code"
                            ),
                        );
                    }
                    head.covers = values;
                }
                "extension" => {
                    let [id] = values.as_slice() else {
                        return fail(number, "`extension`: the id of one extension");
                    };
                    if !is_words(id) {
                        return fail(number, format!("`{id}` is no id of an extension"));
                    }
                    head.extension = Some(id.clone());
                }
                "related" | "was" => {
                    if let Some(bad) = values.iter().find(|v| !is_page_id(v)) {
                        return fail(number, format!("`{bad}` is no page id"));
                    }
                    match key {
                        "was" => head.was = values,
                        _ => head.related = values,
                    }
                }
                _ => head.words = values,
            }
        }
    }
    let Some(title) = lines.get(at).and_then(|line| line.strip_prefix("# ")) else {
        return fail(at + 1, "`# <title>` on the first line after the head");
    };
    let title = inline(title, at + 1)?;
    at += 1;
    let mut blocks = Vec::new();
    while at < lines.len() {
        if lines.get(at) != Some(&"") {
            return fail(
                at + 1,
                "the title and the blocks are apart by one blank line",
            );
        }
        at += 1;
        if lines.get(at).is_none_or(|line| line.is_empty()) {
            return fail(at + 1, "one blank line between blocks, never two");
        }
        let start = at;
        while lines.get(at).is_some_and(|line| !line.is_empty()) {
            at += 1;
        }
        blocks.push(block(lines.get(start..at).unwrap_or_default(), start + 1)?);
    }
    Ok(Source {
        head,
        title,
        blocks,
    })
}

/// The number of an ordered list's item and the rest of its line.
fn numbered(line: &str) -> Option<(usize, &str)> {
    let (number, rest) = line.split_once(". ")?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((number.parse().ok()?, rest))
}

/// The block of a picture's id.
type OfId = fn(String) -> Block<Inline>;

/// How the line of a picture begins, and its block.
const PICTURES: [(&str, OfId); 2] = [("{scene:", Block::Picture), ("{diagram:", Block::Diagram)];

/// Whether a line begins as a block other than a paragraph.
fn opens_block(line: &str) -> bool {
    line.starts_with('#')
        || line.starts_with("- ")
        || numbered(line).is_some()
        || line.starts_with('|')
        || line.starts_with('>')
        || PICTURES.iter().any(|(form, _)| line.starts_with(form))
}

/// One block: its non-blank `lines`, the first at line `first`.
fn block(lines: &[&str], first: usize) -> Result<Block<Inline>, ParseError> {
    let Some(&head) = lines.first() else {
        return fail(first, "an empty block");
    };
    if let Some(text) = head.strip_prefix("## ") {
        if lines.len() > 1 {
            return fail(first + 1, "a heading is one line, then a blank line");
        }
        return Ok(Block::Heading(inline(text, first)?));
    }
    if head.starts_with('#') {
        return fail(
            first,
            "a heading is `## <heading>`; `# ` is the title alone",
        );
    }
    if head.starts_with("- ") {
        let mut items = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let Some(text) = line.strip_prefix("- ") else {
                return fail(first + i, "every line of the list is an item `- `");
            };
            items.push(inline(text, first + i)?);
        }
        return Ok(Block::List {
            ordered: false,
            items,
        });
    }
    if numbered(head).is_some() {
        let mut items = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            match numbered(line) {
                Some((n, text)) if n == i + 1 => items.push(inline(text, first + i)?),
                _ => {
                    return fail(
                        first + i,
                        format!("item {} of the list is `{}. `, in order", i + 1, i + 1),
                    );
                }
            }
        }
        return Ok(Block::List {
            ordered: true,
            items,
        });
    }
    if head.starts_with('|') {
        return table(lines, first);
    }
    if head.starts_with('>') {
        let mut text = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let Some(part) = line.strip_prefix("> ") else {
                return fail(first + i, "every line of a note begins `> `");
            };
            text.push(part);
        }
        return Ok(Block::Note(inline(&text.join(" "), first)?));
    }
    let picture =
        (PICTURES.iter()).find_map(|(form, block)| Some((form, block, head.strip_prefix(form)?)));
    if let Some((form, block, rest)) = picture {
        let id = rest.strip_suffix('}').filter(|id| is_page_id(id));
        return match id {
            Some(_) if lines.len() > 1 => {
                fail(first + 1, "a picture is one line, then a blank line")
            }
            Some(id) => Ok(block(id.to_string())),
            None => fail(
                first,
                format!("a picture is a line that is exactly `{form}<id>}}`"),
            ),
        };
    }
    for (i, line) in lines.iter().enumerate().skip(1) {
        if opens_block(line) {
            return fail(
                first + i,
                "this line begins another block: a block begins after one blank line",
            );
        }
    }
    Ok(Block::Paragraph(inline(&lines.join(" "), first)?))
}

/// The cells of a table's row `| a | b |`, trimmed.
fn cells(line: &str) -> Option<Vec<&str>> {
    let inner = line.strip_prefix('|')?.strip_suffix('|')?;
    Some(inner.split('|').map(str::trim).collect())
}

fn table(lines: &[&str], first: usize) -> Result<Block<Inline>, ParseError> {
    let mut rows = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(row) = cells(line) else {
            return fail(first + i, "a table's row begins and ends with `|`");
        };
        rows.push(row);
    }
    let width = rows.first().map_or(0, Vec::len);
    if let Some(i) = rows.iter().position(|row| row.len() != width) {
        return fail(
            first + i,
            format!("every row of the table has {width} cells"),
        );
    }
    let separator = rows.get(1).is_some_and(|row| {
        row.iter().all(|cell| {
            let dashes = cell.trim_start_matches(':').trim_end_matches(':');
            !dashes.is_empty() && dashes.bytes().all(|b| b == b'-')
        })
    });
    if !separator {
        return fail(
            first + 1,
            "the second row of a table is `|---|…`, under the heads",
        );
    }
    let mut parsed = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if i == 1 {
            continue;
        }
        let mut out = Vec::new();
        for cell in row {
            out.push(inline(cell, first + i)?);
        }
        parsed.push(out);
    }
    let mut parsed = parsed.into_iter();
    let heads = parsed.next().unwrap_or_default();
    Ok(Block::Table {
        heads,
        rows: parsed.collect(),
    })
}

/// The inline runs of `text`, at line `line`: `**bold**` and references.
pub(crate) fn inline(text: &str, line: usize) -> Result<Vec<Inline>, ParseError> {
    let mut out = Vec::new();
    let mut bold = false;
    let mut buf = String::new();
    let flush = |buf: &mut String, bold: bool, out: &mut Vec<Inline>| {
        if !buf.is_empty() {
            out.push(Inline::Text {
                text: std::mem::take(buf),
                bold,
            });
        }
    };
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**") {
            flush(&mut buf, bold, &mut out);
            bold = !bold;
            rest = after;
            continue;
        }
        match c {
            '{' => {
                let Some(end) = rest.find('}') else {
                    return fail(line, "a `{` with no `}`: a `{` begins a reference only");
                };
                let inner = rest.get(1..end).unwrap_or_default();
                let reference = reference(inner, line)?;
                flush(&mut buf, bold, &mut out);
                out.push(Inline::Ref { reference, bold });
                rest = rest.get(end + 1..).unwrap_or_default();
            }
            '}' => return fail(line, "a `}` outside a reference"),
            _ => {
                buf.push(c);
                rest = rest.get(c.len_utf8()..).unwrap_or_default();
            }
        }
    }
    if bold {
        return fail(line, "`**` left open: bold closes in its block");
    }
    flush(&mut buf, bold, &mut out);
    Ok(out)
}

/// The reference `{<inner>}`.
fn reference(inner: &str, line: usize) -> Result<Reference, ParseError> {
    let Some((kind, id)) = inner.split_once(':') else {
        return fail(
            line,
            format!("`{{{inner}}}` is no reference `{{<kind>:<id>}}`"),
        );
    };
    let code = |make: fn(String) -> Reference| {
        if is_code_id(id) {
            Ok(make(id.to_string()))
        } else {
            fail(
                line,
                format!(
                    "`{{{inner}}}`: the id is runs of `a-z0-9` joined by `.`, as the code names it"
                ),
            )
        }
    };
    match kind {
        "cmd" => code(Reference::Cmd),
        "menu" => code(Reference::Menu),
        "tool" => code(Reference::Tool),
        "panel" => code(Reference::Panel),
        "check" => code(Reference::Check),
        "key" => match Key::named(id) {
            Some(key) => Ok(Reference::Key(key)),
            None => fail(
                line,
                format!("`{{{inner}}}`: no key `{id}` (`Enter`, `Tab`, `F1`)"),
            ),
        },
        "app" if id == "name" => Ok(Reference::App),
        "app" => fail(line, format!("`{{{inner}}}`: of the program only `name`")),
        "page" if is_page_id(id) => Ok(Reference::Page(id.to_string())),
        "page" => fail(line, format!("`{{{inner}}}`: `{id}` is no page id")),
        "scene" | "diagram" => fail(
            line,
            format!("`{{{inner}}}` inline: a picture is a line of its own, a block"),
        ),
        _ => fail(
            line,
            format!(
                "`{{{inner}}}`: the kind of a reference is `cmd`, `menu`, `tool`, `panel`, \
                 `check`, `key`, `page` or `app`"
            ),
        ),
    }
}
