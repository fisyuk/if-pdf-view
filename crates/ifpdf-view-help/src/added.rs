//! What modules add to the help: their pages, diagrams, entries
//! and lines of the contents, joined with View's into one help.

use std::cmp::Reverse;

use ifpdf_view_commands::Error;

use crate::diagram::Parts;
use crate::page::{is_page_id, parse_page};
use crate::{Files, Help, Problem, RESERVED, news, parse_entry, parse_lines, text_of};

/// What a module adds to the help, compiled into its own crate.
#[derive(Clone, Copy, Debug)]
pub struct Added {
    /// Who adds it: named in a refusal and in the place of a problem.
    pub by: &'static str,


    pub pages: &'static [(&'static str, &'static [u8])],
    /// What's New: an entry's name, bytes, number and date (`2026-12-22`).
    pub entries: &'static [(&'static str, &'static [u8], u32, &'static str)],
    /// Lines in the form of `contents.txt`, each block with the page of View it stands after;
    /// `None`: at the end.
    pub contents: &'static [(Option<&'static str>, &'static str)],
    /// `diagrams/<id>.en.webp`, `diagrams/<id>.ru.webp` and `diagrams/<id>.txt` with their bytes,
    /// for its own pages.
    pub diagrams: &'static [(&'static str, &'static [u8])],
}

/// Who brings View's own files, as the registrar names View's extension.
const VIEW: &str = "view";

/// The one page of View's that a module may bring in its place: how the program is installed, which
/// a program built on View has its own way of. Its line of the contents and the links to it stay.
const OWN: &str = "installing";

/// A block of a module's lines with its place in View's contents.
struct Placed {
    /// The line of View's contents it stands before; their count: after the last.
    line: usize,
    /// It names no page: after every other block.
    end: bool,
    lines: Vec<(usize, String)>,
}

impl Help {
    /// View's help with what modules add, in their order.
    pub fn joined(added: &[Added]) -> Result<Help, Error> {
        Help::compiled().join(added)
    }

    /// [`Help::joined`] over any tree, so that a test joins a module to a fixture.
    #[doc(hidden)]
    pub fn join(mut self, added: &[Added]) -> Result<Help, Error> {
        let help = &mut self;
        let mut blocks = Vec::new();
        for module in added {
            let pages = help.add_pages(module)?;
            help.add_diagrams(module)?;
            help.add_entries(module)?;
            for (after, text) in module.contents {
                let block = help.placed(*after, text);
                let block = block.map_err(|reason| failed(module.by, reason))?;
                if let Some((_, id)) = block.lines.iter().find(|(_, id)| !pages.contains(id)) {
                    let reason = format!("its contents name the page `{id}`, which it brings not");
                    return Err(failed(module.by, reason));
                }
                blocks.push(block);
            }
        }
        // Where several stand on one line, the deeper first: a page never comes under another
        // module's. The sort keeps the order of the modules.
        blocks.sort_by_key(|block| {
            let depth = block.lines.first().map_or(0, |(depth, _)| *depth);
            (block.line, block.end, Reverse(depth))
        });
        for block in blocks.into_iter().rev() {
            help.contents.splice(block.line..block.line, block.lines);
        }
        Ok(self)
    }

    /// Adds a module's pages: their ids.
    fn add_pages(&mut self, module: &Added) -> Result<Vec<String>, Error> {
        let mut pages: Vec<(String, Files)> = Vec::new();
        for (name, bytes) in module.pages {
            let page = |folder: &str| {
                (name.strip_prefix(folder))
                    .and_then(|rest| rest.strip_suffix(".md"))
                    .filter(|id| is_page_id(id))
            };
            let (id, english) = match (page("en/"), page("ru/")) {
                (Some(id), _) => (id, true),
                (_, Some(id)) => (id, false),
                _ => {
                    let reason = format!("`{name}` is neither `en/<page>.md` nor `ru/<page>.md`");
                    return Err(failed(module.by, reason));
                }
            };
            let first = match self.pages.get(id) {
                Some(files) if id == OWN && files.by.is_none() => None,
                Some(files) => Some(files.by.unwrap_or(VIEW)),
                None => RESERVED.contains(&id).then_some(VIEW),
            };
            if let Some(first) = first {
                return Err(taken("page", id, first, module.by));
            }
            let at = match pages.iter().position(|(own, _)| own == id) {
                Some(at) => at,
                None => {
                    let by = Some(module.by);
                    let files = Files {
                        by,
                        ..Files::default()
                    };
                    pages.push((id.to_string(), files));
                    pages.len() - 1
                }
            };
            let parsed = text_of(bytes).and_then(|text| parse_page(text, english));
            let Some((_, files)) = pages.get_mut(at) else {
                continue;
            };
            let file = match english {
                true => &mut files.en,
                false => &mut files.ru,
            };
            if file.replace(parsed).is_some() {
                return Err(failed(module.by, format!("the file `{name}` twice")));
            }
        }
        let ids = pages.iter().map(|(id, _)| id.clone()).collect();
        self.pages.extend(pages);
        Ok(ids)
    }

    /// Adds a module's diagrams. A file that is no diagram's is a problem, as View's own.
    fn add_diagrams(&mut self, module: &Added) -> Result<(), Error> {
        let mut parts = Parts::default();
        for (name, bytes) in module.diagrams {
            let reason = match parts.take(name, bytes) {
                Some(true) => continue,
                Some(false) => format!("the file `{name}` twice"),
                None => format!(
                    "`{name}` is neither `diagrams/<id>.en.webp`, `diagrams/<id>.ru.webp` nor \
                     `diagrams/<id>.txt`"
                ),
            };
            return Err(failed(module.by, reason));
        }
        for id in parts.ids() {
            let first = match self.diagram_owners.get(id) {
                Some(by) => Some(by.unwrap_or(VIEW)),
                None => self.scenes.contains_key(id).then_some(VIEW),
            };
            if let Some(first) = first {
                return Err(taken("diagram", id, first, module.by));
            }
        }
        if let Some(file) = parts.missing() {
            return Err(failed(module.by, format!("no file `{file}`")));
        }
        for (file, error) in self.add_parts(parts, Some(module.by)) {
            self.problems.push(Problem {
                file: format!("{}: {file}", module.by),
                line: error.line,
                text: error.text,
            });
        }
        Ok(())
    }

    /// Adds a module's entries of What's New.
    fn add_entries(&mut self, module: &Added) -> Result<(), Error> {
        for (name, bytes, number, date) in module.entries {
            // An entry that does not parse has its name taken too.
            let own = || {
                let file = self.entry_file(name);
                self.entries.iter().any(|entry| entry.name == *name)
                    || self
                        .entry_problems
                        .iter()
                        .any(|problem| problem.file == file)
            };
            let first = self.entry_owners.get(*name).copied();
            let first = first.or_else(|| own().then_some(VIEW));
            if let Some(first) = first {
                return Err(taken("entry", name, first, module.by));
            }
            self.entry_owners.insert((*name).to_string(), module.by);
            let dated = Some((*number, (*date).to_string()));
            match text_of(bytes).and_then(|text| parse_entry(name, text, dated)) {
                Ok(entry) => self.entries.push(entry),
                Err(error) => {
                    let file = self.entry_file(name);
                    self.entry_problems.push(news::problem(file, error));
                }
            }
        }
        self.entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(())
    }

    /// A block's lines and its place in the contents, which are View's still: after the last line
    /// under its page, as a neighbor of the page or its last child; else why it has none.
    fn placed(&self, after: Option<&str>, text: &str) -> Result<Placed, String> {
        let lines = parse_lines(text, usize::MAX)
            .map_err(|error| format!("its contents, line {}: {}", error.line, error.text))?;
        let first = lines.first().map_or(0, |(depth, _)| *depth);
        if let Some((_, id)) = lines.iter().find(|(depth, _)| *depth < first) {
            return Err(format!(
                "`{id}` is less deep than the first line of its block"
            ));
        }
        let end = self.contents.len();
        let Some(page) = after else {
            return match first {
                0 => Ok(Placed {
                    line: end,
                    end: true,
                    lines,
                }),
                _ => Err("the first line of a block at the end has a depth".to_string()),
            };
        };
        let Some(at) = self.contents.iter().position(|(_, id)| id == page) else {
            return Err(format!(
                "a block after the page `{page}`, which View has not"
            ));
        };
        let depth = self.contents.get(at).map_or(0, |(depth, _)| *depth);
        if first != depth && first != depth + 1 {
            return Err(format!(
                "a block after `{page}` begins at the depth {first}, not {depth} or {}",
                depth + 1
            ));
        }
        let under = (self.contents.iter().skip(at + 1))
            .take_while(|(each, _)| *each > depth)
            .count();
        Ok(Placed {
            line: at + 1 + under,
            end: false,
            lines,
        })
    }
}

/// The refusal of a name two bring.
fn taken(point: &str, name: &str, first: &str, second: &str) -> Error {
    Error::new("point.taken")
        .arg("point", point)
        .arg("name", name)
        .arg("first", first)
        .arg("second", second)
}

/// The refusal of what a module's help may not have.
fn failed(by: &str, reason: String) -> Error {
    Error::new("extension.failed")
        .arg("id", by)
        .arg("reason", format!("its help: {reason}"))
}
