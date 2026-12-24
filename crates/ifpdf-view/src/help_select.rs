//! The selection of the Help window's page: a stretch of the page's words, not of its
//! layout, so it stays at another size of the text or width of the window. What is taken of each
//! text is told once, by [`taken`]: the window paints that list and [`copied`] writes it.

use std::ops::Range;

/// A text of the page: a title, a paragraph, a list's item, a table's cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Words {
    pub item: usize,
    /// The cell of a table's row; 0 for any other text.
    pub cell: usize,
    pub words: String,
    /// A list's bullet or number.
    pub mark: Option<String>,
}

impl Words {
    /// The place `byte` into it.
    pub(crate) fn spot(&self, byte: usize) -> Spot {
        Spot {
            item: self.item,
            cell: self.cell,
            byte: byte.min(self.words.len()),
        }
    }
}

/// A place in the page's words. The order is the one of reading: a table goes cell by cell, row by
/// row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Spot {
    pub item: usize,
    pub cell: usize,
    pub byte: usize,
}

/// What a press takes, and a drag after it goes on by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Measure {
    Character,
    Word,
    /// The whole paragraph, heading, list item or cell.
    Whole,
}

/// What is selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    measure: Measure,
    /// What the press took: a mere place for a character's.
    took: Range<Spot>,
    now: Range<Spot>,
}

impl Selection {
    pub(crate) fn new(measure: Measure, took: Range<Spot>) -> Selection {
        Selection {
            measure,
            now: took.clone(),
            took,
        }
    }

    pub(crate) fn measure(&self) -> Measure {
        self.measure
    }

    /// Taken from the earlier start to the later end of what the press took and what is `under`
    /// the pointer now; whether that is another stretch.
    pub(crate) fn reach(&mut self, under: Range<Spot>) -> bool {
        let now = self.took.start.min(under.start)..self.took.end.max(under.end);
        let other = self.now != now;
        self.now = now;
        other
    }
}

/// All of the page, as begun at its start; `None` for a page without texts.
pub(crate) fn all(texts: &[Words]) -> Option<Selection> {
    let (first, last) = (texts.first()?, texts.last()?);
    let start = first.spot(0);
    let mut all = Selection::new(Measure::Character, start..start);
    all.reach(start..last.spot(usize::MAX));
    Some(all)
}

/// What a selection takes of one text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Taken {
    pub item: usize,
    pub cell: usize,
    /// Empty for an empty cell, which goes with its tab.
    pub bytes: Range<usize>,
    /// Whether the item's mark goes too.
    pub mark: bool,
}

/// What `selection` takes of the page, in the order of reading. A text it takes no character of is
/// not there, but for an empty cell of a row it takes a character of. A list's mark goes with its
/// item's first character when another item is taken too: a sentence taken alone goes without.
pub(crate) fn taken(texts: &[Words], selection: &Selection) -> Vec<Taken> {
    let Range { start, end } = selection.now;
    let mut taken: Vec<Taken> = (texts.iter())
        .filter_map(|text| {
            let (from, to) = (start.max(text.spot(0)), end.min(text.spot(usize::MAX)));
            (from <= to && (from < to || text.words.is_empty())).then(|| Taken {
                item: text.item,
                cell: text.cell,
                bytes: from.byte..to.byte,
                mark: text.mark.is_some() && from.byte == 0,
            })
        })
        .collect();
    let items: Vec<usize> = (taken.iter())
        .filter(|text| !text.bytes.is_empty())
        .map(|text| text.item)
        .collect();
    taken.retain(|text| items.binary_search(&text.item).is_ok());
    let several = items.first() != items.last();
    for text in &mut taken {
        text.mark &= several;
    }
    taken
}

/// The text of what is `taken` of the page: the items a line feed apart, the cells of a row a tab.
pub(crate) fn copied(texts: &[Words], taken: &[Taken]) -> String {
    let mut copied = String::new();
    let mut before = None;
    for part in taken {
        let place = |text: &Words| (text.item, text.cell);
        let found = texts.binary_search_by_key(&(part.item, part.cell), place);
        let Some(text) = found.ok().and_then(|n| texts.get(n)) else {
            continue;
        };
        if let Some(before) = before.replace(part.item) {
            copied.push(if before == part.item { '\t' } else { '\n' });
        }
        if let Some(mark) = text.mark.as_ref().filter(|_| part.mark) {
            copied.push_str(mark);
            copied.push(' ');
        }
        copied.push_str(text.words.get(part.bytes.clone()).unwrap_or_default());
    }
    copied
}

#[cfg(test)]
mod tests {
    use super::{Measure, Selection, Spot, Words, all, copied, taken};

    /// A title, a paragraph, a list of two, a table of three rows with an empty cell in the middle
    /// of the second and at the end of the last, a picture (item 7, no text), a note.
    fn page() -> Vec<Words> {
        let text = |item, words: &str, mark: Option<&str>| Words {
            item,
            cell: 0,
            words: words.to_string(),
            mark: mark.map(str::to_string),
        };
        let mut page = vec![
            text(0, "Inks", None),
            text(1, "Every ink of the page", None),
            text(2, "Open the file", Some("1.")),
            text(3, "Look", Some("2.")),
        ];
        for (n, row) in [
            ["Name", "Kind", "Use"],
            ["Cyan", "", "Print"],
            ["Cut", "Die", ""],
        ]
        .iter()
        .enumerate()
        {
            page.extend(row.iter().enumerate().map(|(cell, words)| Words {
                item: 4 + n,
                cell,
                words: (*words).to_string(),
                mark: None,
            }));
        }
        page.push(text(8, "A note", None));
        page
    }

    fn at(item: usize, cell: usize, byte: usize) -> Spot {
        Spot { item, cell, byte }
    }

    /// what is copied between two ends, whichever is the press. An end in a gap or on
    /// the picture is the start of the next text.
    #[test]
    fn what_is_copied() {
        let page = page();
        let copy = |selection: &Selection| copied(&page, &taken(&page, selection));
        let table = "Name\tKind\tUse\nCyan\t\tPrint\nCut\tDie\t";
        let list = "1. Open the file\n2. Look";
        let whole = format!("Inks\nEvery ink of the page\n{list}\n{table}\nA note");
        assert_eq!(all(&page).map(|all| copy(&all)), Some(whole));
        for (what, from, to, expected) in [
            (
                "a paragraph's inside to a cell's",
                at(1, 0, 6),
                at(5, 2, 2),
                format!("ink of the page\n{list}\nName\tKind\tUse\nCyan\t\tPr"),
            ),
            (
                "to the last cell, empty",
                at(5, 2, 0),
                at(6, 2, 0),
                "Print\nCut\tDie\t".to_string(),
            ),
            (
                "to an empty cell of a row not taken",
                at(5, 2, 0),
                at(5, 1, 0),
                String::new(),
            ),
            (
                "an item, its end in the gap below",
                at(2, 0, 0),
                at(3, 0, 0),
                "Open the file".to_string(),
            ),
            (
                "an item and the next",
                at(2, 0, 0),
                at(3, 0, 4),
                list.to_string(),
            ),
            (
                "an item from its inside and the next",
                at(2, 0, 5),
                at(3, 0, 4),
                "the file\n2. Look".to_string(),
            ),
            (
                "a paragraph's end to an item's start",
                at(1, 0, 21),
                at(2, 0, 0),
                String::new(),
            ),
            (
                "the title and the gap below",
                at(0, 0, 0),
                at(1, 0, 0),
                "Inks".to_string(),
            ),
            (
                "a cell to the picture",
                at(6, 1, 0),
                at(8, 0, 0),
                "Die\t".to_string(),
            ),
        ] {
            for (from, to) in [(from, to), (to, from)] {
                let mut selection = Selection::new(Measure::Character, from..from);
                selection.reach(to..to);
                assert_eq!(copy(&selection), expected, "{what}, from {from:?}");
            }
        }
    }

    /// a drag by words or by whole texts keeps what its press took, forward and back.
    #[test]
    fn a_drag_keeps_what_its_press_took() {
        let page = page();
        let copy = |selection: &Selection| copied(&page, &taken(&page, selection));
        // "ink" of the paragraph; its words before and after.
        let [every, ink, of] = [(0, 5), (6, 9), (10, 12)].map(|(a, b)| at(1, 0, a)..at(1, 0, b));
        let mut words = Selection::new(Measure::Word, ink.clone());
        for (under, expected) in [
            (of, "ink of"),
            (every, "Every ink"),
            (ink, "ink"),
            (at(0, 0, 0)..at(0, 0, 4), "Inks\nEvery ink"),
        ] {
            words.reach(under);
            assert_eq!(copy(&words), expected);
        }
        let mut wholes = Selection::new(Measure::Whole, at(3, 0, 0)..at(3, 0, 4));
        for (under, expected) in [
            (at(4, 0, 0)..at(4, 0, 4), "2. Look\nName"),
            (at(2, 0, 0)..at(2, 0, 13), "1. Open the file\n2. Look"),
        ] {
            wholes.reach(under);
            assert_eq!(copy(&wholes), expected);
        }
    }
}
