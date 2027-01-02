//! The ready sets of keys beside Standard: each a permanent id,
//! the message of its name and its entries over Standard. An id, once released, is never renamed or
//! used for another set: the settings store it. And what the table of the chords is given of what
//! the registrar holds.

use std::sync::Arc;

use ifpdf_program::ready_set::{At, ReadySet, all, command, not_mac, tool};

use crate::extension::Registrar;
use crate::keys::{Key, Mods, Platform};
use crate::layout::Layout;
use crate::shortcuts::{Declared, Keyed, Shortcuts};
use crate::{LANGUAGES, Offer};

const PRIMARY: Mods = Mods::PRIMARY;
const PRIMARY_SHIFT: Mods = Mods::PRIMARY.with(Mods::SHIFT);

/// Show Ink Alone for the ink at `place`.
const fn ink(place: u32) -> At {
    At::Place("ink.alone", place)
}

/// The ready sets after Standard, in the order they are listed.
pub(crate) static READY_SETS: [ReadySet; 3] = [
    ReadySet {
        id: "prepress-viewer",
        name: "keys-prepress-viewer",
        entries: &[
            all(At::Command("view.zoom.in", 2), Mods::NONE, Key::F5),
            all(At::Command("view.zoom.out", 2), Mods::NONE, Key::F6),
            all(At::Command("view.zoom.fit", 2), Mods::NONE, Key::F9),
            all(tool("view.hand"), Mods::NONE, Key::F7),
            all(At::Tool("view.magnifier", 2), Mods::NONE, Key::F8),
            not_mac(command("view.mirror"), PRIMARY, Key::M),
            not_mac(command("window.minimize"), PRIMARY_SHIFT, Key::M),
            all(At::Command("view.place.previous", 3), Mods::NONE, Key::F2),
            all(At::Command("view.place.next", 3), Mods::SHIFT, Key::F2),
            all(ink(1), PRIMARY, Key::Digit1),
            all(ink(2), PRIMARY, Key::Digit2),
            all(ink(3), PRIMARY, Key::Digit3),
            all(ink(4), PRIMARY, Key::Digit4),
            all(ink(5), PRIMARY, Key::Digit5),
            all(ink(6), PRIMARY, Key::Digit6),
            all(ink(7), PRIMARY, Key::Digit7),
            all(ink(8), PRIMARY, Key::Digit8),
            all(ink(9), PRIMARY, Key::Digit9),
            all(At::Command("ink.alone.next", 2), PRIMARY, Key::N),
            all(At::Command("repeat.lines", 2), PRIMARY, Key::R),
            all(command("view.turn.clockwise"), PRIMARY_SHIFT, Key::Equal),
            all(
                At::Command("view.turn.counterclockwise", 2),
                PRIMARY_SHIFT,
                Key::Minus,
            ),
            all(command("view.zoom.natural"), PRIMARY_SHIFT, Key::Digit1),
            all(command("view.zoom.pixels"), PRIMARY_SHIFT, Key::Digit2),
            not_mac(At::Check("view.overlap"), PRIMARY, Key::H),
        ],
    },
    ReadySet {
        id: "prepress-editor",
        name: "keys-prepress-editor",
        entries: &[
            all(tool("view.hand"), Mods::NONE, Key::H),
            all(tool("view.meter"), Mods::NONE, Key::D),
            all(At::Command("view.wireframe", 2), PRIMARY, Key::Y),
            all(
                At::Command("view.turn.clockwise", 2),
                PRIMARY_SHIFT,
                Key::Equal,
            ),
            all(
                At::Command("view.turn.counterclockwise", 2),
                PRIMARY_SHIFT,
                Key::Minus,
            ),
            all(At::Command("view.page.first", 2), PRIMARY, Key::PageUp),
            all(At::Command("view.page.last", 2), PRIMARY, Key::PageDown),
            not_mac(At::Command("app.settings", 2), PRIMARY, Key::K),
        ],
    },
    ReadySet {
        id: "tool-letters",
        name: "keys-tool-letters",
        entries: &[
            all(tool("view.hand"), Mods::NONE, Key::H),
            all(tool("view.meter"), Mods::NONE, Key::I),
            all(tool("view.tape"), Mods::NONE, Key::M),
            all(tool("view.gauge"), Mods::NONE, Key::G),
            all(At::Check("view.coverage"), Mods::NONE, Key::T),
            all(At::Check("view.break"), Mods::NONE, Key::K),
            all(At::Check("view.barcodes"), Mods::NONE, Key::B),
            all(At::Check("view.overlap"), Mods::NONE, Key::O),
            all(At::Check("view.flexo"), Mods::NONE, Key::F),
            all(At::Check("view.misregistration"), Mods::NONE, Key::R),
            all(command("repeat.on"), Mods::NONE, Key::S),
        ],
    },
];

/// What the rows of the keys are made of: everything registered.
pub(crate) fn keyed(registrar: &Registrar) -> Keyed<'_> {
    // A tool without a chord that a quality control tool holds has no row, nor has one that a command
    // of its own id stands for.
    let held = |id: &str| {
        registrar.registry().at(id).is_some()
            || (registrar.checks()).any(|(_, check)| check.tool() == Some(id))
    };
    Keyed {
        catalog: registrar.registry(),
        tools: (registrar.tools())
            .filter(|(_, tool)| tool.chord.is_some() || !held(tool.id))
            .map(|(_, tool)| (tool.id, tool.chord))
            .collect(),
        checks: (registrar.checks())
            .map(|(_, check)| check.spec().id)
            .collect(),
        undoes: (registrar.undoes().into_iter().flatten())
            .map(String::as_str)
            .collect(),
        ready: &READY_SETS,
        texts: registrar.text_tables(),
        languages: &LANGUAGES,
    }
}

/// Standard's keys of what `offer` lists on the US layout, with no session: the help's pages for a
/// site.
pub fn standard_shortcuts(registrar: &Registrar, offer: &Offer, platform: Platform) -> Shortcuts {
    let declared = Arc::new(Declared::of(&keyed(registrar)));
    let layout = Layout::default();
    Shortcuts::made(&declared, |id| offer.lists(id), platform, &layout, &[])
}

#[cfg(test)]
#[path = "shortcuts_tests.rs"]
mod tests;
