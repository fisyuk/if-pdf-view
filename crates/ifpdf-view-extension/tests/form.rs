//! the form of the interface, by which two builds read each other's JSON, has one
//! number.
//!
//!
//!
//! The form is read from the sources: every item that derives `Serialize` or `Deserialize` or
//! implements one by hand, a hand-written `Default` of such a type, the public constants that are a
//! `&str`, and `extension.wit` but for its `package` line; all without comments, blank lines and
//! derives.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ifpdf_view_extension::{WIT, interface_text};
use sha2::{Digest, Sha256};

/// A character of a source, and whether it is code: not of a literal.
type Step = (char, bool);

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A source without its comments, its line ends `\n`.
fn code(source: &str) -> Vec<Step> {
    let source: Vec<char> = source.replace("\r\n", "\n").chars().collect();
    let at = |i: usize| source.get(i).copied().unwrap_or('\0');
    let mut out: Vec<Step> = Vec::new();
    let mut i = 0;
    while i < source.len() {
        if at(i) == '/' && at(i + 1) == '/' {
            while i < source.len() && at(i) != '\n' {
                i += 1;
            }
            continue;
        }
        if at(i) == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            loop {
                assert!(i < source.len(), "a comment ends");
                match (at(i), at(i + 1)) {
                    ('/', '*') => (depth, i) = (depth + 1, i + 2),
                    ('*', '/') => (depth, i) = (depth - 1, i + 2),
                    _ => i += 1,
                }
                if depth == 0 {
                    break;
                }
            }
            continue;
        }
        // A literal's end: of a raw string, of a string, of a character (`'a` alone is a lifetime).
        let hashes = (i + 1..).take_while(|&j| at(j) == '#').count();
        let raw = at(i) == 'r' && at(i + 1 + hashes) == '"';
        let quoted = at(i) == '"' || at(i) == '\'' && (at(i + 1) == '\\' || at(i + 2) == '\'');
        let mut end = i + 1;
        if raw {
            let last: String = format!("\"{}", "#".repeat(hashes));
            end += hashes + 1;
            while !(0..=hashes).all(|j| last.chars().nth(j) == Some(at(end + j))) {
                assert!(end < source.len(), "a raw string ends");
                end += 1;
            }
            end += hashes + 1;
        } else if quoted {
            while at(end) != at(i) {
                assert!(end < source.len(), "a literal ends");
                end += if at(end) == '\\' { 2 } else { 1 };
            }
            end += 1;
        }
        out.extend(source[i..end].iter().map(|&c| (c, !raw && !quoted)));
        i = end;
    }
    out
}

fn text(code: &[Step]) -> String {
    code.iter().map(|(c, _)| c).collect()
}

/// The text without its blank lines and the spaces at its lines' ends.
fn lines(text: &str) -> String {
    (text.lines().map(str::trim_end))
        .filter(|line| !line.is_empty())
        .map(|line| format!("{line}\n"))
        .collect()
}

/// The words of the code, its literals left out.
fn words(code: &[Step]) -> Vec<String> {
    (code.split(|(c, code)| !code || !word_char(*c)))
        .filter(|word| !word.is_empty())
        .map(text)
        .collect()
}

/// The word after the first of `before`.
fn after(words: &[String], before: &[&str]) -> Option<String> {
    let at = (words.iter()).position(|word| before.contains(&word.as_str()))?;
    words.get(at + 1).cloned()
}

fn of_serde(words: &[String]) -> bool {
    (words.iter()).any(|word| word == "Serialize" || word == "Deserialize")
}

/// Where the bracket at `from` closes.
fn close(code: &[Step], from: usize) -> usize {
    let mut depth = 0;
    for (i, step) in code.iter().enumerate().skip(from) {
        match step {
            ('(' | '[' | '{', true) => depth += 1,
            (')' | ']' | '}', true) => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return i;
        }
    }
    panic!("a bracket closes");
}

/// What stands in the brackets of each `<name>(…)` of the code.
fn calls<'a>(code: &'a [Step], name: &str) -> Vec<&'a [Step]> {
    let open: Vec<Step> = format!("{name}(").chars().map(|c| (c, true)).collect();
    (0..code.len())
        .filter(|&i| code[i..].starts_with(&open) && (i == 0 || !word_char(code[i - 1].0)))
        .map(|i| i + name.len())
        .map(|from| &code[from + 1..close(code, from)])
        .collect()
}

/// How many derives of one of serde's two the code holds.
fn derives(code: &[Step]) -> usize {
    let derives = calls(code, "derive");
    (derives.iter()).filter(|of| of_serde(&words(of))).count()
}

/// An item of a file's top level: its attributes and what stands after them.
#[derive(Default)]
struct Item<'a> {
    attributes: Vec<&'a [Step]>,
    body: &'a [Step],
}

impl Item<'_> {
    fn derives(&self) -> usize {
        self.attributes.iter().map(|of| derives(of)).sum()
    }

    /// The words before an item's braces.
    fn head(&self) -> Vec<String> {
        let head = self.body.split(|step| *step == ('{', true)).next();
        head.map(words).unwrap_or_default()
    }

    /// Of an `impl <trait> for <type>`: the words up to `for`, and the type.
    fn implements(&self) -> Option<(Vec<String>, String)> {
        let head = self.head();
        let at = head.iter().position(|word| word == "for")?;
        (head.first()? == "impl").then(|| (head[..at].to_vec(), head[at + 1].clone()))
    }

    /// The type an item gives a form of serde's: by a derive, or by hand.
    fn forms(&self) -> Option<String> {
        match self.implements() {
            Some((of, name)) => of_serde(&of).then_some(name),
            None if self.derives() > 0 => after(&self.head(), &["struct", "enum"]),
            None => None,
        }
    }

    /// A public constant that is a `&str`.
    fn words_that_cross(&self) -> bool {
        let text = text(self.body);
        let head = text.split('=').next().unwrap_or_default().trim_end();
        head.starts_with("pub const ") && head.contains(": &") && head.ends_with("str")
    }
}

fn items(code: &[Step]) -> Vec<Item<'_>> {
    let (mut items, mut item, mut i) = (Vec::new(), Item::default(), 0);
    while i < code.len() {
        let from = i;
        if code[i].0.is_whitespace() {
            i += 1;
        } else if code[i].0 == '#' {
            // `#![…]` is the file's own.
            let own = code[i + 1].0 != '!';
            i = close(code, if own { i + 1 } else { i + 2 }) + 1;
            if own {
                item.attributes.push(&code[from..i]);
            }
        } else {
            // These end at a `;`, whatever braces they hold.
            let end = code[i..]
                .iter()
                .position(|step| matches!(step, (';' | '{', true)));
            let first = words(&code[i..i + end.expect("an item ends")]);
            let first = first.iter().find(|word| *word != "pub").map(String::as_str);
            let plain = matches!(first, Some("use" | "const" | "static" | "type"));
            while code[i] != (';', true) {
                let braces = code[i] == ('{', true);
                if matches!(code[i], ('(' | '[' | '{', true)) {
                    i = close(code, i);
                }
                if braces && !plain {
                    break;
                }
                i += 1;
            }
            i += 1;
            item.body = &code[from..i];
            items.push(std::mem::take(&mut item));
        }
    }
    items
}

/// The text of the form, and what of the sources it cannot answer for.
fn form(sources: &[String], wit: &str) -> (String, Vec<String>) {
    let sources: Vec<_> = sources.iter().map(|source| code(source)).collect();
    let items: Vec<Item> = sources.iter().flat_map(|source| items(source)).collect();
    let types: BTreeSet<String> = items.iter().filter_map(Item::forms).collect();
    let default = |item: &Item| {
        (item.implements()).is_some_and(|(of, name)| {
            of.last().is_some_and(|last| last == "Default") && types.contains(&name)
        })
    };
    let (mut out, mut taken) = (String::new(), 0);
    for item in &items {
        if item.forms().is_none() && !default(item) && !item.words_that_cross() {
            continue;
        }
        taken += item.derives();
        let kept =
            (item.attributes.iter().copied()).filter(|of| !text(of).starts_with("#[derive("));
        for part in kept.chain([item.body]) {
            out += &lines(&text(part));
        }
    }
    let wit = lines(&text(&code(wit)));
    let wit = (wit.lines()).filter(|line| !line.starts_with("package "));
    out.extend(wit.map(|line| format!("{line}\n")));

    let mut unread = Vec::new();
    let all: usize = sources.iter().map(|source| derives(source)).sum();
    if all != taken {
        unread.push(format!(
            "derives of Serialize or Deserialize that this test does not read, as inside a `mod` (it \
             reads the top level of each file): {}",
            all - taken
        ));
    }
    let said = sources.iter().flat_map(|source| calls(source, "serde"));
    for said in said.map(text) {
        for said in said.split(',').map(str::trim) {
            let known = matches!(said, "default" | "deny_unknown_fields" | "skip")
                || said.starts_with("rename_all = \"");
            if !known {
                unread.push(format!(
                    "`#[serde({said})]`: this test knows it not. Add it where its words say all it \
                     does; a function it names would hide the form"
                ));
            }
        }
    }
    (out, unread)
}

/// The Rust sources under `dir`, in the order of their paths.
fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = (std::fs::read_dir(dir).expect("the sources"))
        .map(|entry| entry.expect("an entry").path())
        .flat_map(|path| match path.is_dir() {
            true => sources(&path),
            false => vec![path],
        })
        .filter(|path| path.extension().is_some_and(|of| of == "rs"))
        .collect();
    paths.sort();
    paths
}



#[test]
fn the_form_has_a_number_of_its_own() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let read = |path: &PathBuf| std::fs::read_to_string(path).expect("a source");
    let sources: Vec<String> = sources(&folder).iter().map(read).collect();
    let (form, unread) = form(&sources, WIT);
    assert!(unread.is_empty(), "{}", unread.join("\n"));
    let digest: String = (Sha256::digest(form).iter())
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let kept = include_str!("form.txt").trim();
    let same = kept.split_once(' ') == Some((interface_text().as_str(), digest.as_str()));
    assert!(
        same,
        "the interface has another form or another number than tests/form.txt. Each form has a \
         number of its own: a branch raises it once, in each of these places, in this order:\n\
         1. `INTERFACE` in crates/ifpdf-view-extension/src/lib.rs;\n\
         2. the package in crates/ifpdf-view-extension/src/extension.wit;\n\
         3. the line of crates/ifpdf-view-extension/tests/form.txt: the number this branch has \
         raised, a space, and\n{digest}"
    );
}

/// A raise of the number says what changed: the first section of `CHANGES.md` is of this number.
#[test]
fn the_changes_begin_with_this_number() {
    let changes = include_str!("../CHANGES.md");
    let first = changes.lines().find_map(|line| line.strip_prefix("## "));
    assert_eq!(
        first,
        Some(interface_text().as_str()),
        "CHANGES.md tells the makers of extensions what changed: a section for each number, the \
         newest first, with what was, what is and what to write instead, or that there is nothing to do"
    );
}
