//! The toolbar as a list: the one a program gives and the one a person makes of it,
//! and what of the two is shown. Here are the rules alone: what there is to put on a
//! toolbar, and whether it is offered now, is given ([`Known`]).
//!
//! A person's list is one from left to right, its two sides parted by a space, which takes the free
//! room. What the program holds, up to the entry it fixed farthest from an edge, stands at the program's
//! place and is never written into it.

use serde::{Deserialize, Serialize};

/// The toolbar of a program's window. Each side is in the order it is read, left to right: the last of
/// `right` stands at the edge.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolbarList {
    pub left: Vec<ToolbarSlot>,
    pub right: Vec<ToolbarSlot>,
    /// What is known and left off the toolbar: what is in none of the three is new to this list.
    pub off: Vec<String>,
}

/// A place of a [`ToolbarList`] or of an [`OwnToolbar`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolbarSlot {
    /// The id of a command, of a tool or of a quality control tool, or [`ToolbarList::ZOOM`],
    /// [`ToolbarList::PAGE`], [`ToolbarList::UNITS`], [`ToolbarList::DIVIDER`]. A switch is named by the
    /// id of any of its commands and stands whole.
    pub id: String,
    /// The program's own word, read from its list alone: the person neither moves the entry nor takes it
    /// off. With it all between it and its edge is held at the program's place: of that the person can
    /// take off what is not fixed, and it comes back to the same place; the dividers stay.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
}

impl ToolbarList {
    /// The zoom field.
    pub const ZOOM: &str = "zoom";
    /// The page field with the page count after it.
    pub const PAGE: &str = "page";
    /// The units: on the toolbar only where a list names them.
    pub const UNITS: &str = "units";
    /// A hairline between what stands before it and after it, named as often as one likes: none stands
    /// at an end, and never two in a row.
    pub const DIVIDER: &str = "divider";
    /// What takes the free room, in a person's list alone and as often as one likes: several share the
    /// room equally, and what stands after the last ends at the edge. A program has its two sides
    /// instead, and the name means nothing in its list.
    pub const SPACE: &str = "space";
}

impl ToolbarSlot {
    /// The entry `id`, which the person neither moves nor takes off.
    pub fn fixed(id: impl Into<String>) -> ToolbarSlot {
        ToolbarSlot {
            id: id.into(),
            fixed: true,
        }
    }
}

impl From<&str> for ToolbarSlot {
    fn from(id: &str) -> ToolbarSlot {
        ToolbarSlot {
            id: id.to_string(),
            fixed: false,
        }
    }
}

/// The toolbar a person put together: of what was known on the day of the last change, but for what the
/// program holds, all is in one of the two. An id nobody has now keeps its place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnToolbar {
    /// From left to right; of a slot only its id counts.
    pub shown: Vec<ToolbarSlot>,
    pub off: Vec<String>,
}

/// An entry there is for a toolbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    /// Every name a list may have for it: a switch has one for each of its commands.
    pub names: Vec<String>,
    /// The name it is shown by; none while it is not offered, as with its extension switched off.
    pub shown: Option<String>,
}

/// Whose word the place of a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The person's.
    Free,
    /// The program's: the row can be taken off and comes back to its place.
    Held,
    /// The program's: the row stays.
    Fixed,
}

/// A row of the toolbar's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What it is asked for by: its id, `divider:<n>` or `space:<n>`, the n-th of its kind from 0.
    pub key: String,
    /// What stands there: [`Known::shown`], [`ToolbarList::DIVIDER`] or [`ToolbarList::SPACE`].
    pub id: String,
    pub hold: Hold,
}

/// What is shown: the toolbar from left to right, and what is not on it in the order of what is known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub rows: Vec<Row>,
    pub off: Vec<String>,
}

/// Why a change is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// There is no such row.
    Absent,
    /// The program fixed it.
    Fixed,
    /// It is the one space before what the program holds at the right edge.
    LastSpace,
}

/// A change made: the list to keep; none where nothing changed.
pub type Changed = Option<OwnToolbar>;

/// A toolbar as it is read: of the person's list, the program's and what there is.
#[derive(Clone, Copy, Debug)]
pub struct Reading<'a> {
    pub own: Option<&'a OwnToolbar>,
    pub program: Option<&'a ToolbarList>,
    /// The list of the declarations, where the program gives none.
    pub usual: &'a [ToolbarSlot],
    pub known: &'a [Known],
}

/// A place while the list is put together: its id as it is written and the hold on it.
#[derive(Clone, Debug)]
struct Slot {
    id: String,
    hold: Hold,
}

impl Slot {
    fn free(id: &str) -> Slot {
        Slot {
            id: id.to_string(),
            hold: Hold::Free,
        }
    }
}

/// The list put together: between what the program holds at either edge, what is the person's.
#[derive(Clone, Debug, Default)]
struct Laid {
    left: Vec<Slot>,
    middle: Vec<Slot>,
    right: Vec<Slot>,
}

/// Where a row asked for stands.
enum At {
    Middle(usize),
    Edge(Hold),
}

/// A divider or a space, which has no name of its own.
fn is_filler(id: &str) -> bool {
    id == ToolbarList::DIVIDER || id == ToolbarList::SPACE
}

/// Of a program's side what has a meaning there, and how much of it is held: from the edge to the fixed
/// one farthest from it.
fn side(slots: &[ToolbarSlot], right: bool) -> (Vec<Slot>, std::ops::Range<usize>) {
    let named = slots.iter().filter(|slot| slot.id != ToolbarList::SPACE);
    let mut side: Vec<_> = (named.map(|slot| (slot.fixed, Slot::free(&slot.id)))).collect();
    let held = if right {
        side.iter()
            .position(|(fixed, _)| *fixed)
            .unwrap_or(side.len())..side.len()
    } else {
        0..side
            .iter()
            .rposition(|(fixed, _)| *fixed)
            .map_or(0, |at| at + 1)
    };
    for (fixed, slot) in side.iter_mut().skip(held.start).take(held.len()) {
        let fixed = *fixed || slot.id == ToolbarList::DIVIDER;
        slot.hold = if fixed { Hold::Fixed } else { Hold::Held };
    }
    (side.into_iter().map(|(_, slot)| slot).collect(), held)
}

impl Reading<'_> {
    /// What of the toolbar is shown.
    pub fn shown(&self) -> Shown {
        self.shown_of(&self.laid())
    }

    /// The row `row` put at the place `to`, from 1, among all the rows shown without it; none, or beyond
    /// what is held: at the inner side of that. [`ToolbarList::DIVIDER`] and [`ToolbarList::SPACE`] alone
    /// are a new one.
    pub fn place(&self, row: &str, to: Option<usize>) -> Result<Changed, Refused> {
        let mut laid = self.laid();
        let mut off = self.off();
        let moved = if is_filler(row) {
            vec![Slot::free(row)]
        } else {
            match self.find(&laid, row) {
                Some(At::Edge(Hold::Fixed)) => return Err(Refused::Fixed),
                Some(At::Edge(_)) => return Ok(None),
                Some(At::Middle(at)) => {
                    // What is not shown keeps standing behind the row it stands behind.
                    let behind = laid.middle.iter().skip(at + 1);
                    let behind = behind.take_while(|slot| self.name(slot).is_none()).count();
                    laid.middle.drain(at..=at + behind).collect()
                }
                None => {
                    let name = self.offered(row).ok_or(Refused::Absent)?;
                    off.retain(|id| !self.same(id, row));
                    vec![Slot::free(name)]
                }
            }
        };
        // What the program holds comes back to the program's place.
        if moved.first().is_none_or(|slot| !self.is_held(&slot.id)) {
            let rows = |slots: &[Slot]| {
                slots
                    .iter()
                    .filter(|slot| self.name(slot).is_some())
                    .count()
            };
            let to = to.map_or(usize::MAX, |to| to.saturating_sub(1));
            let to = to.saturating_sub(rows(&laid.left));
            let mut shown = (laid.middle.iter().enumerate())
                .filter(|(_, slot)| self.name(slot).is_some())
                .map(|(at, _)| at);
            let at = shown.nth(to).unwrap_or(laid.middle.len());
            laid.middle.splice(at..at, moved);
            return Ok(self.changed(&laid.middle, off));
        }
        Ok(self.changed(&laid.middle, off))
    }

    /// The row `row` taken off the toolbar.
    pub fn remove(&self, row: &str) -> Result<Changed, Refused> {
        let mut laid = self.laid();
        let mut off = self.off();
        match self.find(&laid, row).ok_or(Refused::Absent)? {
            At::Edge(Hold::Fixed) => return Err(Refused::Fixed),
            At::Edge(_) => off.push(row.to_string()),
            At::Middle(at) => {
                if laid
                    .middle
                    .get(at)
                    .is_some_and(|slot| slot.id == ToolbarList::SPACE)
                    && self.at_right(&laid)
                    && laid
                        .middle
                        .iter()
                        .filter(|slot| slot.id == ToolbarList::SPACE)
                        .count()
                        == 1
                {
                    return Err(Refused::LastSpace);
                }
                laid.middle.remove(at);
            }
        }
        Ok(self.changed(&laid.middle, off))
    }

    /// The list with this middle part and these off it; none where the toolbar shows what it showed.
    fn changed(&self, middle: &[Slot], mut off: Vec<String>) -> Changed {
        off.retain(|id| !middle.iter().any(|slot| self.same(&slot.id, id)));
        for known in self.known {
            let Some(first) = known.names.first() else {
                continue;
            };
            let is = |id: &str| known.names.iter().any(|name| name == id);
            if !self.is_held(first)
                && !middle.iter().any(|slot| is(&slot.id))
                && !off.iter().any(|id| is(id))
            {
                off.push(known.shown.as_ref().unwrap_or(first).clone());
            }
        }
        let shown = middle.iter().map(|slot| slot.id.as_str().into()).collect();
        let own = OwnToolbar { shown, off };
        let after = Reading {
            own: Some(&own),
            ..*self
        };
        (after.shown() != self.shown()).then_some(own)
    }

    /// What the person has off the toolbar.
    fn off(&self) -> Vec<String> {
        self.own.map(|own| own.off.clone()).unwrap_or_default()
    }

    fn known(&self, id: &str) -> Option<&Known> {
        let mut known = self.known.iter();
        known.find(|known| known.names.iter().any(|name| name == id))
    }

    /// The name `id` is shown by now.
    fn offered(&self, id: &str) -> Option<&str> {
        self.known(id)?.shown.as_deref()
    }

    /// Whether both ids name one entry.
    fn same(&self, a: &str, b: &str) -> bool {
        let names = |known: &Known| known.names.iter().any(|name| name == b);
        a == b || self.known(a).is_some_and(names)
    }

    /// The name the slot is shown by; none for what is not shown now.
    fn name<'a>(&'a self, slot: &'a Slot) -> Option<&'a str> {
        match is_filler(&slot.id) {
            true => Some(&slot.id),
            false => self.offered(&slot.id),
        }
    }

    /// Whether the program holds the entry `id`, on the toolbar or taken off it.
    fn is_held(&self, id: &str) -> bool {
        let Some(program) = self.program else {
            return false;
        };
        let sides = [side(&program.left, false).0, side(&program.right, true).0];
        let mut slots = sides.iter().flatten();
        !is_filler(id) && slots.any(|slot| slot.hold != Hold::Free && self.same(&slot.id, id))
    }

    /// Whether something the program holds is shown at the right edge.
    fn at_right(&self, laid: &Laid) -> bool {
        let mut right = laid.right.iter();
        right.any(|slot| !is_filler(&slot.id) && self.name(slot).is_some())
    }

    /// Where the row `row` of what is shown stands.
    fn find(&self, laid: &Laid, row: &str) -> Option<At> {
        let (kind, number) = match row.split_once(':') {
            Some((kind, number)) if is_filler(kind) => (kind, number.parse().ok()?),
            _ => (row, 0),
        };
        let edge = |slot: &Slot| At::Edge(slot.hold);
        let left = laid.left.iter().map(|slot| (slot, edge(slot)));
        let middle = (laid.middle.iter().enumerate()).map(|(at, slot)| (slot, At::Middle(at)));
        let right = laid.right.iter().map(|slot| (slot, edge(slot)));
        let is = |slot: &Slot| match is_filler(kind) {
            true => slot.id == kind,
            false => self.name(slot).is_some() && self.same(&slot.id, kind),
        };
        let rows = left.chain(middle).chain(right);
        let mut rows = rows.filter(|(slot, _)| is(slot));
        rows.nth(number).map(|(_, at)| at)
    }

    /// The list of the person's, the program's and what is new to the person's.
    fn laid(&self) -> Laid {
        let nothing = ToolbarList::default();
        let program = self.program.unwrap_or(&nothing);
        let (p_left, held_left) = side(&program.left, false);
        let (p_right, held_right) = side(&program.right, true);
        let in_off = |id: &str| {
            let mut off = self.own.iter().flat_map(|own| &own.off);
            off.any(|its| self.same(its, id))
        };
        let held = |slots: &[Slot], range: std::ops::Range<usize>| -> Vec<Slot> {
            let slots = slots.iter().skip(range.start).take(range.len());
            let stands = |slot: &&Slot| slot.hold == Hold::Fixed || !in_off(&slot.id);
            slots.filter(stands).cloned().collect()
        };
        let mut laid = Laid {
            left: held(&p_left, held_left.clone()),
            right: held(&p_right, held_right.clone()),
            middle: Vec::new(),
        };
        let Some(own) = self.own else {
            let free = |side: &[Slot]| -> Vec<Slot> {
                let free = side.iter().filter(|slot| slot.hold == Hold::Free);
                free.cloned().collect()
            };
            laid.middle = match self.program {
                None => self.usual.iter().map(|slot| Slot::free(&slot.id)).collect(),
                Some(_) => {
                    let space = (!p_right.is_empty()).then(|| Slot::free(ToolbarList::SPACE));
                    (free(&p_left).into_iter())
                        .chain(space)
                        .chain(free(&p_right))
                        .collect()
                }
            };
            return laid;
        };
        for ToolbarSlot { id, .. } in &own.shown {
            let twice = laid.middle.iter().any(|slot| self.same(&slot.id, id));
            if is_filler(id) || !(twice || self.is_held(id)) {
                laid.middle.push(Slot::free(id));
            }
        }
        for (side, right) in [(&p_left, false), (&p_right, true)] {
            self.add_new(&mut laid, own, side, right);
        }
        let space = laid.middle.iter().any(|slot| slot.id == ToolbarList::SPACE);
        if !space && self.at_right(&laid) {
            laid.middle.push(Slot::free(ToolbarList::SPACE));
        }
        laid
    }

    /// What the program's side names and the person's list does not: after the nearest one before it on
    /// that side that is there, else before the nearest one after it, else at the side's end of the
    /// middle part.
    fn add_new(&self, laid: &mut Laid, own: &OwnToolbar, side: &[Slot], right: bool) {
        let named: Vec<&Slot> = side.iter().filter(|slot| !is_filler(&slot.id)).collect();
        for (at, slot) in named.iter().enumerate() {
            let is = |id: &str| self.same(id, &slot.id);
            if slot.hold != Hold::Free
                || own.shown.iter().any(|its| is(&its.id))
                || own.off.iter().any(|id| is(id))
                || laid.middle.iter().any(|its| is(&its.id))
            {
                continue;
            }
            let stands = |slots: &[Slot], id: &str| {
                let mut slots = slots.iter();
                slots.position(|slot| self.same(&slot.id, id))
            };
            let after = named.iter().take(at).rev().find_map(|before| {
                let edge = stands(&laid.left, &before.id).map(|_| 0);
                edge.or_else(|| {
                    let at = stands(&laid.middle, &before.id)? + 1;
                    // What is not shown stays behind the row it stands behind.
                    let rest = laid.middle.iter().skip(at);
                    Some(at + rest.take_while(|slot| self.name(slot).is_none()).count())
                })
            });
            let before = || {
                named.iter().skip(at + 1).find_map(|after| {
                    let edge = stands(&laid.right, &after.id).map(|_| laid.middle.len());
                    edge.or_else(|| stands(&laid.middle, &after.id))
                })
            };
            let place = after.or_else(before);
            let place = place.unwrap_or(if right { laid.middle.len() } else { 0 });
            laid.middle.insert(place, Slot::free(&slot.id));
        }
    }

    fn shown_of(&self, laid: &Laid) -> Shown {
        let mut shown = Shown::default();
        let [mut dividers, mut spaces] = [(); 2].map(|()| 0..);
        for slot in laid.left.iter().chain(&laid.middle).chain(&laid.right) {
            let Some(id) = self.name(slot) else {
                continue;
            };
            let number = match id {
                ToolbarList::DIVIDER => dividers.next(),
                ToolbarList::SPACE => spaces.next(),
                _ => None,
            };
            let key = number.map_or(id.to_string(), |number: usize| format!("{id}:{number}"));
            shown.rows.push(Row {
                key,
                id: id.to_string(),
                hold: slot.hold,
            });
        }
        let names = self.known.iter().filter_map(|known| known.shown.as_deref());
        let off = names.filter(|name| !shown.rows.iter().any(|row| row.id == *name));
        shown.off = off.map(str::to_string).collect();
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slots of a list in words: one fixed with a `!` before it.
    fn slots(words: &str) -> Vec<ToolbarSlot> {
        let slot = |word: &str| match word.strip_prefix('!') {
            Some(id) => ToolbarSlot::fixed(id),
            None => word.into(),
        };
        words.split_whitespace().map(slot).collect()
    }

    fn own(shown: &str, off: &str) -> OwnToolbar {
        OwnToolbar {
            shown: slots(shown),
            off: off.split_whitespace().map(str::to_string).collect(),
        }
    }

    /// What is known, one of it in parentheses not offered now.
    fn known(words: &str) -> Vec<Known> {
        let one = |word: &str| {
            let name = word.trim_matches(['(', ')']).to_string();
            Known {
                shown: (name == word).then(|| name.clone()),
                names: vec![name],
            }
        };
        words.split_whitespace().map(one).collect()
    }

    fn reading<'a>(
        own: Option<&'a OwnToolbar>,
        program: Option<&'a ToolbarList>,
        known: &'a [Known],
    ) -> Reading<'a> {
        Reading {
            own,
            program,
            usual: &[],
            known,
        }
    }

    /// The rows in words, one held with a `-` before it and one fixed with a `!`.
    fn rows(shown: &Shown) -> String {
        let words = shown.rows.iter().map(|row| match row.hold {
            Hold::Free => row.id.clone(),
            Hold::Held => format!("-{}", row.id),
            Hold::Fixed => format!("!{}", row.id),
        });
        words.collect::<Vec<_>>().join(" ")
    }

    /// what is shown of a person's list and the program's next version.
    #[test]
    fn a_person_s_list_meets_the_program_s_next_version() {
        let known = known("a b c d e f");
        // The program's left and right side, the person's list and what is off it, and what is shown.
        let table = [
            // No list of the program: what is new is off the toolbar.
            (None, "b a", "c", "b a", "c d e f"),
            // New at the right side, its neighbor moved to the front.
            (
                Some(("a b", "c d")),
                "c a space b",
                "",
                "c d a space b",
                "e f",
            ),
            // New and the first of its side.
            (Some(("a b", "c")), "c space b", "", "c space a b", "d e f"),
            // None of its side is there.
            (Some(("a", "c")), "b space d", "", "a b space d c", "e f"),
            // Fixed since, moved by the person before, and taken off.
            (Some(("!a b", "")), "b a", "", "!a b", "c d e f"),
            (Some(("!a b", "")), "b", "a", "!a b", "c d e f"),
            // Held since with a fixed one beyond it, and taken off.
            (
                Some(("a divider !b c", "")),
                "c a",
                "",
                "-a !divider !b c",
                "d e f",
            ),
            (
                Some(("a divider !b c", "")),
                "c",
                "a",
                "!divider !b c",
                "a d e f",
            ),
            // Held at the right and no space in the list.
            (Some(("a", "b !c d")), "b a", "", "b a space !c -d", "e f"),
            // No list of the person: the program's as one.
            (Some(("!a b", "c")), "-", "", "!a b space c", "d e f"),
        ];
        for (program, shown, off, wants, rest) in table {
            let program = program.map(|(left, right)| ToolbarList {
                left: slots(left),
                right: slots(right),
                off: Vec::new(),
            });
            let own = own(shown, off);
            let own = (shown != "-").then_some(&own);
            let is = reading(own, program.as_ref(), &known).shown();
            assert_eq!(
                (rows(&is).as_str(), is.off.join(" ").as_str()),
                (wants, rest)
            );
        }
    }

    /// what a change does beside what the program holds, and that none of that is written down.
    #[test]
    fn a_change_leaves_what_the_program_holds() {
        let known = known("a b c d e");
        let program = ToolbarList {
            left: slots("a divider !b c"),
            right: slots("d !e"),
            off: Vec::new(),
        };
        let change = |own: &mut Option<OwnToolbar>, row: &str, to: Option<Option<usize>>| {
            let now = reading(own.as_ref(), Some(&program), &known);
            let changed = match to {
                Some(to) => now.place(row, to),
                None => now.remove(row),
            };
            let changed = changed.map(|changed| {
                changed.is_some_and(|new| {
                    *own = Some(new);
                    true
                })
            });
            let after = reading(own.as_ref(), Some(&program), &known).shown();
            (changed, rows(&after))
        };
        let mut own = None;
        let said = |changed: Result<bool, Refused>, rows: &str| (changed, rows.to_string());
        assert_eq!(
            rows(&reading(None, Some(&program), &known).shown()),
            "-a !divider !b c space d !e"
        );
        // Let go beyond a held one: at the inner side of it, and at the other edge.
        let first = change(&mut own, "d", Some(Some(1)));
        assert_eq!(first, said(Ok(true), "-a !divider !b d c space !e"));
        let last = change(&mut own, "d", Some(Some(9)));
        assert_eq!(last, said(Ok(true), "-a !divider !b c space d !e"));
        // The held one goes and comes back to its place, whatever place is asked for.
        let gone = change(&mut own, "a", None);
        assert_eq!(gone, said(Ok(true), "!divider !b c space d !e"));
        let back = change(&mut own, "a", Some(Some(5)));
        assert_eq!(back, said(Ok(true), "-a !divider !b c space d !e"));
        // Nothing held stands in the list, a divider neither.
        assert_eq!(
            own.as_ref().map(|own| &own.shown),
            Some(&slots("c space d"))
        );
        let whole = "-a !divider !b c space d !e";
        for (row, to, wants) in [
            ("b", None, Refused::Fixed),
            ("e", Some(Some(1)), Refused::Fixed),
            ("divider:0", None, Refused::Fixed),
            ("space:0", None, Refused::LastSpace),
            ("space:1", None, Refused::Absent),
            ("z", Some(None), Refused::Absent),
        ] {
            assert_eq!(change(&mut own, row, to), said(Err(wants), whole), "{row}");
        }
        assert_eq!(change(&mut own, "c", Some(Some(4))), said(Ok(false), whole));
    }

    /// what is not shown now, an extension being off, stands behind the row it stood behind, and the
    /// place asked for counts the rows shown alone.
    #[test]
    fn what_is_not_shown_stays_behind_its_row() {
        let known = known("a (x) b c (y) d");
        let list = own("gone a x divider b y divider c space space", "lost");
        let changed = |list: &OwnToolbar, row: &str, to: Option<usize>| {
            let now = reading(Some(list), None, &known);
            let changed = match to {
                Some(to) => now.place(row, Some(to)),
                None => now.remove(row),
            };
            let own = changed.expect("the row is there").expect("a change");
            let shown = own.shown.iter().map(|slot| slot.id.as_str());
            (shown.collect::<Vec<_>>().join(" "), own.off.join(" "))
        };
        // The row, the place, and the list after it.
        let table = [
            (
                "a",
                Some(3),
                "gone divider b y a x divider c space space",
                "lost d",
            ),
            (
                "c",
                Some(2),
                "gone a x c divider b y divider space space",
                "lost d",
            ),
            (
                "b",
                None,
                "gone a x divider y divider c space space",
                "lost b d",
            ),
            (
                "d",
                Some(4),
                "gone a x divider b y d divider c space space",
                "lost",
            ),
            (
                "divider:1",
                Some(1),
                "gone divider a x divider b y c space space",
                "lost d",
            ),
            (
                "space:0",
                Some(1),
                "gone space a x divider b y divider c space",
                "lost d",
            ),
            (
                "divider",
                Some(9),
                "gone a x divider b y divider c space space divider",
                "lost d",
            ),
        ];
        for (row, to, shown, off) in table {
            let (is, is_off) = changed(&list, row, to);
            assert_eq!((is.as_str(), is_off.as_str()), (shown, off), "{row}");
        }
    }
}
