//! Texts from outside made fit to show: a name a person or a file gives, a text with characters that
//! disturb it.

use ifpdf_view_extension::disturbs;

/// The most characters of a name a person gives: a method's, a key set's.
const NAME_LENGTH: usize = 64;

/// Whether a character turns the direction of the text around it.
fn turns(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// A name cleaned, a method's or a key set's: control characters and those that turn the direction
/// of text out, runs of space made one, trimmed, at most [`NAME_LENGTH`] characters; `None` where
/// nothing is left.
pub fn clean_name(given: &str) -> Option<String> {
    let kept = |c: &char| !c.is_control() && !turns(*c);
    let spoken: String = given.chars().filter(kept).collect();
    let words: Vec<&str> = spoken.split_whitespace().collect();
    let cut: String = words.join(" ").chars().take(NAME_LENGTH).collect();
    let name = cut.trim_end();
    (!name.is_empty()).then(|| name.to_string())
}

/// `text` with each run of characters that disturb it a space ([`disturbs`]); one with none of them
/// is given back as it came.
pub fn undisturbed(text: String) -> String {
    if !text.contains(disturbs) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut run = false;
    for c in text.chars() {
        let disturbing = disturbs(c);
        if !disturbing {
            out.push(c);
        } else if !run {
            out.push(' ');
        }
        run = disturbing;
    }
    out
}

/// [`undisturbed`] a line at a time: a line feed stays, a carriage return before it goes.
pub fn undisturbed_lines(text: String) -> String {
    if !text.contains(|c| c != '\n' && disturbs(c)) {
        return text;
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    let last = lines.pop();
    let lines = lines
        .into_iter()
        .map(|line| line.strip_suffix('\r').unwrap_or(line));
    let lines = lines.chain(last).map(|line| undisturbed(line.to_string()));
    lines.collect::<Vec<_>>().join("\n")
}
