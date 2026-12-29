//! What Barcodes says and shows of its codes: the rows of its section, their details, the frames of
//! the codes and the pop-ups of the frame held.

use std::sync::Arc;

use ifpdf_view_barcodes::{Code, Type, Verdict, parts};
use ifpdf_view_extension::{self as wire, Content, Icon, Text};
use serde_json::json;

use super::guest::{
    BARCODE, BARCODE_ICON, BARCODES, BARCODES_COPY, BARCODES_POPUP, BARCODES_ROWS, BARCODES_SHOW,
};
use super::list::has_parts;
use super::read::{Corners, Found, FoundCode, RowKey, other_reading};
use crate::CodeGo;
use crate::common::{
    WRONG_ICON, button, frame_words, key, message, moved_by_copy, popup_line, run, said,
};

/// The rows shown before "All n".
const ROWS: usize = 8;
/// The frame of a code, of a faulty one, of a place not read.
const BLUE: [u8; 3] = [0, 90, 255];
const RED: [u8; 3] = [220, 0, 0];
const GRAY: [u8; 3] = [128, 128, 128];

/// The most characters of a content shown, the rest counted.
const SHOWN: usize = 400;

/// The number of codes of the pages told, and of those with a fault where there are some: "3
/// codes, 1 wrong".
pub fn counted(told: &[(usize, Arc<Found>)]) -> Text {
    let codes = told.iter().flat_map(|(_, found)| &found.codes);
    let wrong = codes.clone().filter(|code| code.wrong).count();
    let mut out = vec![message(
        "codes-count",
        &[("number", codes.count().to_string())],
    )];
    if wrong > 0 {
        out.push(message("codes-wrong", &[("n", wrong.to_string())]));
    }
    Text::Join(out)
}

/// The buttons under the details of an open row, which is at its code `at`, from 0, of `count`.
fn buttons(page: usize, row: usize, (at, count): (usize, usize), code: &FoundCode) -> Content {
    let number = |of: usize| u32::try_from(of).unwrap_or(u32::MAX);
    let go = |to: CodeGo| run(BARCODES_SHOW, json!({ "row": row, "page": page, "go": to }));
    let turn = (count > 1).then(|| wire::Turn {
        at: number(at + 1),
        count: number(count),
        previous: go(CodeGo::Previous),
        next: go(CodeGo::Next),
    });
    let copy = run(BARCODES_COPY, json!({ "row": row, "page": page }));
    Content::Places {
        depth: 1,
        turn,
        page,
        rect: code.bounds(),
        right: Vec::new(),
        copy: Some(copy),
    }
}

/// The line of a row: a triangle, the type, the content, a mark where it is wrong, the count.
fn code_row(
    page: usize,
    row: usize,
    code: &FoundCode,
    count: usize,
    open: bool,
    selected: bool,
) -> Content {
    let show = run(BARCODES_SHOW, json!({ "row": row, "page": page }));
    // The triangle of an open row closes it, a click beside it shows its current code again.
    let fold = if open {
        run(BARCODES_SHOW, json!({}))
    } else {
        show.clone()
    };
    let mut items = vec![
        Content::Fold {
            depth: 0,
            folded: Some(!open),
            run: Some(fold),
            label: key("command-barcodes-show"),
        },
        Content::Name(Text::Plain(type_title(code.code.kind).to_string())),
        Content::Middle(Text::Plain(printed(&code.code).0)),
    ];
    if code.wrong {
        items.push(Content::Mark {
            icon: Icon(WRONG_ICON.to_string()),
            label: key("code-fault"),
        });
    }
    if count > 1 {
        items.push(Content::Note(Text::Plain(format!("×\u{a0}{count}"))));
    }
    Content::Row {
        items,
        selected,
        dimmed: false,
        tooltip: None,
        run: Some(show),
        context: None,
        tree: None,
        hover: None,
    }
}

/// The name of a type on the screen, not translated.
pub fn type_title(kind: Type) -> &'static str {
    match kind {
        Type::Ean13 => "EAN-13",
        Type::Ean8 => "EAN-8",
        Type::UpcA => "UPC-A",
        Type::UpcE => "UPC-E",
        Type::Itf14 => "ITF-14",
        Type::Itf => "ITF",
        Type::Code128 => "Code 128",
        Type::Gs1_128 => "GS1-128",
        Type::Code39 => "Code 39",
        Type::Pharmacode => "Pharmacode",
        Type::DataMatrix => "Data Matrix",
        Type::Gs1DataMatrix => "GS1 DM",
        Type::Qr => "QR",
        Type::Gs1Qr => "GS1 QR",
    }
}

/// The control characters' abbreviations in the order of their codes, and DEL's
/// ([RFC 20, 4.1](https://www.rfc-editor.org/rfc/rfc20.txt)).
const CONTROLS: [&str; 32] = [
    "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL", "BS", "HT", "LF", "VT", "FF", "CR",
    "SO", "SI", "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM", "SUB", "ESC",
    "FS", "GS", "RS", "US",
];
const DEL: &str = "DEL";

/// A control character as its abbreviation between single angle quotes, `‹GS›`: every font has
/// these, and the same letters in plain brackets, as GS1 writes them, may be a wrong code's own.
///
fn pictured(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let name = match c {
            '\u{7f}' => Some(&DEL),
            _ => CONTROLS.get(c as usize),
        };
        match name {
            Some(name) => out.extend(["‹", name, "›"]),
            None => out.push(c),
        }
    }
    out
}

/// The content as printed under the bars, its digits in groups, and how many characters of it are
/// left out; a Pharmacode's content line.
pub fn printed(code: &Code) -> (String, usize) {
    if let Some(line) = readings(code) {
        return (line, 0);
    }
    let groups: &[usize] = match code.kind {
        Type::Ean13 => &[1, 6, 6],
        Type::Ean8 => &[4, 4],
        Type::UpcA => &[1, 5, 5, 1],
        Type::UpcE => &[1, 6, 1],
        Type::Itf14 => &[1, 2, 5, 5, 1],
        _ => &[],
    };
    let mut rest = code.text.chars();
    let mut out: Vec<String> = groups
        .iter()
        .map(|many| rest.by_ref().take(*many).collect())
        .collect();
    let left: String = rest.by_ref().take(SHOWN).collect();
    if !left.is_empty() {
        out.push(pictured(&left));
    }
    let mut out = out.join(" ");
    if let Some(add_on) = &code.add_on {
        out.push_str("  ");
        out.push_str(add_on);
    }
    (out, rest.count())
}

/// A Pharmacode's content line: its first reading and its
/// other, each after the arrow of its direction, two spaces between, `→ 25  ← 20`; none for
/// another type.
pub fn readings(code: &Code) -> Option<String> {
    let other = other_reading(code)?;
    let [first, second] = arrows(code.turn());
    Some(format!("{first} {}  {second} {other}", code.text))
}

/// The arrows of a Pharmacode's two readings at `turn`, degrees clockwise of its upward side as
/// seen on the page as shown: the nearest of →, ↓, ←, ↑ to the direction its first reading goes,
/// the level one where two are as near, then its opposite.
fn arrows(turn: u16) -> [char; 2] {
    let (quarter, rest) = (turn % 360 / 90, turn % 90);
    let way = match rest {
        0..=44 => quarter,
        45 if quarter.is_multiple_of(2) => quarter,
        _ => quarter + 1,
    };
    let arrow = |way: u16| match way % 4 {
        0 => '→',
        1 => '↓',
        2 => '←',
        _ => '↑',
    };
    [arrow(way), arrow(way + 2)]
}

/// The lines a guest adds to a code's.
#[derive(Default)]
pub struct Further {
    /// Before its turn.
    pub before_turn: Vec<Content>,
    /// After every other.
    pub after: Vec<Content>,
}

/// The line of a code beside which something stands in its quiet zone ([`Code::tight`]): no fault,
/// for the code is read. None says nothing of the zone. A guest with a line of its own of the
/// quiet zones does not add it.
pub fn quiet_line(code: &Code) -> Option<Content> {
    code.tight.then(|| Content::Detail {
        name: key("code-quiet"),
        value: key("code-quiet-taken"),
        wrong: false,
    })
}

/// What an open row says of its code, each line only where it has something to say.
pub fn details(found: &FoundCode, further: Further) -> Vec<Content> {
    let code = &found.code;
    let line = |name: Text, value: Text, wrong: bool| Content::Detail { name, value, wrong };
    let plain = |text: &str| Text::Plain(text.to_string());
    let must = |found: &str, expected: &str| {
        let args = [
            ("found", found.to_string()),
            ("expected", expected.to_string()),
        ];
        message("code-wrong", &args)
    };
    let (text, more) = printed(code);
    let mut content = vec![Text::Plain(text)];
    if more > 0 {
        content.push(message("code-more", &[("n", more.to_string())]));
    }
    let mut out = vec![line(key("code-content"), Text::Join(content), false)];
    let character = matches!(code.kind, Type::Code128 | Type::Gs1_128);
    match &code.verdict {
        Verdict::Wrong { .. } if character => {
            out.push(line(key("code-character"), key("code-no-scan"), true));
        }
        Verdict::Wrong { found, expected } => {
            out.push(line(key("code-digit"), must(found, expected), true));
        }
        Verdict::Right if !character => {
            out.push(line(key("code-digit"), key("code-right"), false));
        }
        _ => {}
    }
    if has_parts(code.kind) {
        let (split, rest) = parts(&code.text);
        for part in split {
            let id = Text::Plain(format!("({})", part.id));
            let name = match part.name {
                Some(name) => Text::Join(vec![id, plain(" "), key(name)]),
                None => id,
            };
            let value = Text::Plain(pictured(&part.value));
            out.push(match &part.verdict {
                Verdict::Wrong { found, expected } => {
                    let value = vec![value, plain(": "), must(found, expected)];
                    line(name, Text::Join(value), true)
                }
                _ => line(name, value, false),
            });
        }
        if let Some(rest) = rest {
            let cut = message("code-cut", &[("text", pictured(&rest))]);
            out.push(line(key("code-parts"), cut, false));
        }
    }
    out.extend(further.before_turn);
    if found.turn != 0 {
        out.push(line(
            key("code-turned"),
            Text::Plain(format!("{}°", found.turn)),
            false,
        ));
    }
    out.extend(further.after);
    out
}

/// The section's heading, what it says at its right and its button.
pub fn heading(right: Option<Text>, button: Option<(Text, wire::Invocation)>) -> Content {
    Content::Heading {
        text: key(&format!("check-{}", BARCODES.replace('.', "-"))),
        tip: None,
        right,
        button,
    }
}

/// The section's line of its tool, the frame.
pub fn tool_line(tool: &wire::Answer) -> Content {
    let name = BARCODE.replace('.', "-");
    Content::Tool {
        icon: Icon(BARCODE_ICON.to_string()),
        label: key("codes-frame"),
        // The tool's title and its description, as every tool line of a section's.
        tip: Text::Join(vec![
            key(&format!("tool-{name}")),
            Text::Plain(": ".to_string()),
            key(&format!("tool-{name}.description")),
        ]),
        on: matches!(tool, wire::Answer::Tool(Some(tool)) if tool == BARCODE),
        run: run("tool.pick", json!({ "id": BARCODE })),
    }
}

/// The section's switch `label`, set by the command `id`.
pub fn toggle(label: &str, on: bool, id: &str) -> Content {
    Content::Toggle {
        label: key(label),
        on,
        run: run(id, json!({ "on": !on })),
        enabled: true,
    }
}

/// The open row of a list by its number, and which of its codes was gone to.
pub type Open = Option<(usize, usize)>;

/// The rows of a list by page.
pub struct Rows<'a> {
    /// The page shown.
    pub page: usize,
    pub pages: &'a [(usize, Arc<Found>)],
    /// The row the frame held has just read ([`just_read`]): in the list past its first rows too, and
    /// selected while no row is open.
    pub just: Option<RowKey>,
    pub all: bool,
    /// The open row of a page's list: in the list past its first rows too, and selected.
    pub open: &'a dyn Fn(usize, &Found) -> Open,
    /// The guest's lines of a page's code by its index.
    pub further: &'a dyn Fn(usize, usize) -> Further,
    /// The guest's notes under the rows of a page.
    pub notes: &'a dyn Fn(usize) -> Vec<Content>,
}

/// The row a frame read has just given: that of its first code in the list's order.
pub fn just_read(found: &Found) -> Option<RowKey> {
    let first = found.rows.first()?.codes.first()?;
    found.codes.get(*first).map(FoundCode::key)
}

/// The list's rows, the open one with its details, under a line of each page where the rows are
/// not all of the page shown.
pub fn rows(of: &Rows<'_>) -> Vec<Content> {
    let mut out = Vec::new();
    let parted = of.pages.iter().any(|(page, _)| *page != of.page);
    // The first rows are counted over the whole list; the open row and the one just read stand
    // after them.
    let (mut shown, mut count) = (0, 0);
    // The buttons are the open row's, so it alone looks selected.
    let opened = (of.pages.iter()).any(|(page, found)| (of.open)(*page, found).is_some());
    for (page, found) in of.pages {
        let open = (of.open)(*page, found);
        let mut items = Vec::new();
        for (index, row) in found.rows.iter().enumerate() {
            count += 1;
            let codes: Vec<(usize, &FoundCode)> = (row.codes.iter())
                .filter_map(|index| Some((*index, found.codes.get(*index)?)))
                .collect();
            let Some(first) = codes.first() else { continue };
            let just = *page == of.page && of.just.as_ref() == Some(&first.1.key());
            let at = open.filter(|(row, _)| *row == index).map(|(_, at)| at);
            if !(of.all || shown < ROWS || just || at.is_some()) {
                continue;
            }
            shown += 1;
            let row = index + 1;
            let (open, selected) = (at.is_some(), at.is_some() || just && !opened);
            items.push(code_row(*page, row, first.1, codes.len(), open, selected));
            if let Some(at) = at {
                // The details of the code shown: a Pharmacode's own arrows.
                let (index, code) = codes.get(at).unwrap_or(first);
                items.extend(details(code, (of.further)(*page, *index)));
                items.push(buttons(*page, row, (at, codes.len()), code));
            }
        }
        if !found.unread.is_empty() {
            let times = Text::Plain(format!("×\u{a0}{}", found.unread.len()));
            items.push(Content::Row {
                items: vec![Content::Label(key("codes-unread")), Content::Note(times)],
                selected: false,
                dimmed: false,
                tooltip: None,
                run: None,
                context: None,
                tree: None,
                hover: None,
            });
        }
        items.extend((of.notes)(*page));
        if parted && !items.is_empty() {
            let wrong = found.codes.iter().any(|code| code.wrong);
            out.push(Content::Part {
                text: message("codes-page", &[("page", page.to_string())]),
                mark: wrong.then(|| (Icon(WRONG_ICON.to_string()), key("code-fault"))),
            });
        }
        out.extend(items);
    }
    if count > ROWS {
        let label = match of.all {
            true => message("codes-first", &[("n", ROWS.to_string())]),
            false => message("codes-all", &[("n", count.to_string())]),
        };
        out.push(button(
            0,
            label,
            run(BARCODES_ROWS, json!({ "all": !of.all })),
        ));
    }
    out
}

/// What the pop-up of the frame held would say where it has none: not read yet, or `none` found.
pub fn frame_said(held: &wire::Held, found: &Found) -> Option<Text> {
    match held.state {
        wire::HeldState::Read => {
            let none = found.codes.is_empty() && found.unread.is_empty();
            none.then(|| key("codes-none-frame"))
        }
        _ => frame_words(held, "codes-wait", "codes-reading"),
    }
}

/// What stands under the words that a frame found nothing: the layers off in its window, `off` of
/// [`wire::Query::Layers`], for a code on one of them is not found. None with no layer off, and
/// where those words do not stand.
pub fn frame_layers_off(held: &wire::Held, found: &Found, off: usize) -> Option<Text> {
    let read = held.state == wire::HeldState::Read;
    let none = found.codes.is_empty() && found.unread.is_empty();
    (read && none && off > 0).then(|| message("codes-layers-off", &[("n", off.to_string())]))
}

/// The frame's state in the status line, where the pop-ups are off.
pub fn frame_status(held: &wire::Held, found: &Found) -> Option<Text> {
    match held.state {
        wire::HeldState::Read => match (found.codes.is_empty(), found.unread.is_empty()) {
            (false, _) => None,
            (true, true) => Some(key("status-frame-none")),
            (true, false) => Some(key("status-frame-unread")),
        },
        _ => frame_words(held, "status-frame-wait", "status-frame-reading"),
    }
}

/// The codes, the faulty ones and the places not read of a list whole, in the status line.
pub fn counted_status(told: &[(usize, Arc<Found>)], none: &str) -> Text {
    let codes = told.iter().flat_map(|(_, found)| &found.codes);
    let unread: usize = told.iter().map(|(_, found)| found.unread.len()).sum();
    let wrong = codes.clone().filter(|code| code.wrong).count();
    let mut out = match codes.count() {
        0 => vec![key(none)],
        count => vec![message("status-codes", &[("number", count.to_string())])],
    };
    if wrong > 0 {
        out.push(message("status-codes-wrong", &[("n", wrong.to_string())]));
    }
    if unread > 0 {
        let n = unread.to_string();
        out.push(message("status-codes-unread", &[("number", n)]));
    }
    Text::Join(out)
}

/// The color a code is marked in.
fn color_of(code: &FoundCode) -> [u8; 3] {
    if code.wrong { RED } else { BLUE }
}

fn mark(page: usize, (corners, color, strong): (Corners, [u8; 3], bool)) -> wire::Mark {
    wire::Mark {
        space: wire::Space::Page(page),
        shape: wire::Shape::Frame { corners, strong },
        style: wire::Style::Color(color),
    }
}

/// What the check draws of a page's list: the frame of every code, and of each place not read; the
/// one gone to of the `open` row strong.
pub fn list_marks(page: usize, found: &Found, open: Open) -> Vec<wire::Mark> {
    let open = open.and_then(|(row, at)| found.rows.get(row)?.codes.get(at).copied());
    let places = found.unread.iter().map(|place| (place.page, GRAY, false));
    let codes = found.codes.iter().enumerate();
    let codes = codes.map(|(index, code)| (code.framed(), color_of(code), open == Some(index)));
    places.chain(codes).map(|of| mark(page, of)).collect()
}

/// The tool's overlay: the frames of the codes and places not read of the frame held, moved by
/// the copy it was drawn in.
pub fn frame_marks(shows: &wire::Shows, held: &wire::Held, found: &Found) -> Vec<wire::Mark> {
    let places = found.unread.iter().map(|place| (place.page, GRAY));
    let codes = (found.codes.iter()).map(|code| (code.framed(), color_of(code)));
    let marks = places.chain(codes).filter_map(|(corners, color)| {
        let corners = moved_by_copy(shows, held, corners)?;
        Some(mark(held.page, (corners, color, false)))
    });
    marks.collect()
}

/// The pop-ups of the frame held once read: its codes, one full, several
/// short ones that a click opens (`open` by its index), and the places it could not read; a code's
/// Copy by its row in `listed`, the list of the page shown.
pub fn frame_tags(
    shows: &wire::Shows,
    held: &wire::Held,
    (found, listed): (&Found, &Found),
    open: Option<usize>,
    further: &dyn Fn(usize) -> Further,
) -> Vec<wire::Tag> {
    if found.codes.is_empty() && found.unread.is_empty() {
        return vec![said(held, vec![Content::Label(key("codes-none-frame"))])];
    }
    let several = found.codes.len() > 1;
    let tag = |corners, rows, color, wrong, first| wire::Tag {
        corners,
        page: shows.page,
        rows: Content::List(rows),
        color,
        wrong,
        first,
    };
    let mut tags = Vec::new();
    for (index, code) in found.codes.iter().enumerate() {
        let Some(corners) = moved_by_copy(shows, held, code.page) else {
            continue;
        };
        let number = index + 1;
        let lines = details(code, further(index)).into_iter().skip(1);
        let (text, _) = printed(&code.code);
        let title = Text::Plain(type_title(code.code.kind).to_string());
        let title = Text::Join(vec![title, Text::Plain(format!(" {text}"))]);
        let press = |open| run(BARCODES_POPUP, json!({ "code": number, "open": open }));
        let mut rows = Vec::new();
        if !several || open == Some(index) {
            rows.push(match several {
                true => popup_line(title, false, press(false)),
                false => Content::Label(title),
            });
            rows.extend(lines);
            let row = (listed.rows.iter().enumerate()).find(|(_, row)| {
                let first = row.codes.first().and_then(|at| listed.codes.get(*at));
                first.is_some_and(|first| first.key() == code.key())
            });
            if let Some((row, of)) = row {
                // The row's code of this one's own line: a Pharmacode's reading.
                let at = (of.codes.iter())
                    .filter_map(|at| listed.codes.get(*at))
                    .position(|listed| printed(&listed.code).0 == text);
                let of = json!({ "row": row + 1, "code": at.unwrap_or(0) + 1 });
                rows.push(button(0, key("codes-copy"), run(BARCODES_COPY, of)));
            }
        } else {
            rows.push(popup_line(title, true, press(true)));
            let wrong = |line: &Content| matches!(line, Content::Detail { wrong: true, .. });
            rows.extend(lines.filter(wrong));
        }
        let first = open == Some(index);
        tags.push(tag(corners, rows, color_of(code), code.wrong, first));
    }
    for place in &found.unread {
        if let Some(corners) = moved_by_copy(shows, held, place.page) {
            let rows = vec![Content::Label(key("codes-unread"))];
            tags.push(tag(corners, rows, GRAY, false, false));
        }
    }
    tags
}
