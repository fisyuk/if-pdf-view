//! The map of the keys.

use std::sync::Arc;

use serde_json::{Value, json};

use super::{Change, Declared, OwnKeys, Refusal, RowId, Shortcuts};
use crate::keys::{Chord, Key, Mods, Platform};
use crate::layout::Layout;
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, NoSettings, Spec};
use crate::session::RunContext;
use crate::{Error, Extension, Registrar, ViewExtension};

const SYSTEMS: [Platform; 3] = [Platform::MacOs, Platform::Windows, Platform::Linux];

/// The sixteen sets of modifiers.
fn every_mods() -> impl Iterator<Item = Mods> {
    (0..16).map(|bits| Mods {
        primary: bits & 1 != 0,
        shift: bits & 2 != 0,
        alt: bits & 4 != 0,
        control: bits & 8 != 0,
    })
}

fn chord(text: &str) -> Chord {
    Chord::read(text).expect("the text of a chord")
}

/// A command that does nothing, with the spec it is given.
struct Plain(Spec);

impl Command for Plain {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.0.clone()
    }

    fn run(&self, _cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        Ok(NoOutput {})
    }
}



struct Three {
    third: Option<Chord>,
}

impl Extension for Three {
    fn name(&self) -> &'static str {
        "test"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let spec =
            |id, order| Spec::new(CommandId::new(id)).menu(MenuPlace::new(MenuId::View, 0, order));
        let one = spec("test.one", 0).chord(chord("Primary+Shift+Digit1"));
        r.command(Plain(one.also(chord("F2"), json!({}))))?;
        r.command(Plain(
            spec("test.two", 1).chord(chord("Primary+Shift+Digit2")),
        ))?;
        let mut three = spec("test.three", 2);
        three.chord = self.third;
        r.command(Plain(three))
    }
}

fn declared(extension: &dyn Extension) -> Arc<Declared> {
    let mut r = Registrar::new();
    r.add(extension).expect("the extension registers");
    Arc::new(Declared::of(&r))
}

fn row(id: &str) -> RowId {
    serde_json::from_value(match id.strip_suffix('+') {
        Some(id) => json!({ "command": id, "slot": 2 }),
        None => json!({ "command": id }),
    })
    .expect("a row")
}

/// The set after `changes`, as the stored one is changed.
fn changed(own: &mut Vec<OwnKeys>, changes: Vec<Change>) {
    for (id, keys) in changes {
        own.retain(|entry| entry.row != id);
        own.extend(keys.map(|keys| OwnKeys { row: id, keys }));
    }
}

/// Test 1: a chord's text is read back as the chord, with every set of modifiers; a text that is
/// none is none.
#[test]
fn a_chords_text_there_and_back() {
    for mods in every_mods() {
        let chord = Chord::new(mods, Key::BracketLeft);
        assert_eq!(Chord::read(&chord.to_string()), Some(chord));
    }
    for text in [
        "",
        "Primary+",
        "+K",
        "Primary++K",
        "Primary",
        "Primary+Nothing",
        "Shift+Shift+K",
        "primary+K",
        "Primary+k",
        "K+Primary",
    ] {
        assert_eq!(Chord::read(text), None, "{text}");
    }
}

/// Test 2: what is in effect after each change of a set, from the same Standard.
#[test]
fn own_keys_over_standards() {
    enum Do {
        Give(&'static str, &'static str),
        Back(&'static str),
    }
    use Do::{Back, Give};
    let declared = declared(&Three { third: None });
    let map = |own: &[OwnKeys]| {
        Shortcuts::made(
            &declared,
            |_| true,
            Platform::MacOs,
            &Layout::default(),
            own,
        )
    };
    let keys = |map: &Shortcuts| -> String {
        let row = |id| map.row(&row(id)).expect("the row").keys;
        let text = |id| row(id).map_or("-".to_string(), |chord: Chord| chord.to_string());
        ["test.one", "test.one+", "test.two", "test.three"]
            .map(text)
            .join(" ")
    };
    let first = "Primary+Shift+Digit1 F2 Primary+Shift+Digit2 -";
    assert_eq!(keys(&map(&[])), first);
    // The changes, whether the last one finds its keys taken, the keys then, the entries.
    let cases: [(&[Do], bool, &str, usize); 9] = [
        (
            &[Give("test.three", "F5")],
            false,
            "Primary+Shift+Digit1 F2 Primary+Shift+Digit2 F5",
            1,
        ),
        // Taken from Standard's: nothing is written for the other row.
        (
            &[Give("test.three", "F2")],
            true,
            "Primary+Shift+Digit1 - Primary+Shift+Digit2 F2",
            1,
        ),
        // Which comes back as the own keys go elsewhere.
        (
            &[Give("test.three", "F2"), Give("test.three", "F5")],
            false,
            "Primary+Shift+Digit1 F2 Primary+Shift+Digit2 F5",
            1,
        ),
        // Taken from own keys: that row has none.
        (
            &[Give("test.two", "F5"), Give("test.three", "F5")],
            true,
            "Primary+Shift+Digit1 F2 - F5",
            2,
        ),
        (
            &[Give("test.one+", "")],
            false,
            "Primary+Shift+Digit1 - Primary+Shift+Digit2 -",
            1,
        ),
        (&[Give("test.two", "F5"), Back("test.two")], false, first, 0),
        // Back where another row's own keys hold Standard's.
        (
            &[Give("test.three", "F2"), Back("test.one+")],
            true,
            first,
            1,
        ),
        (
            &[
                Give("test.two", "F5"),
                Give("test.two", "Primary+Shift+Digit2"),
            ],
            false,
            first,
            0,
        ),
        (&[Give("test.one", "Primary+Shift+Digit1")], false, first, 0),
    ];
    for (steps, taken, effect, entries) in cases {
        let mut own = Vec::new();
        for (at, step) in steps.iter().enumerate() {
            let now = map(&own);
            let ask = |take| match step {
                Give(id, keys) => now.give(&row(id), Chord::read(keys), take),
                Back(id) => now.back(&row(id), take),
            };
            if at + 1 == steps.len() {
                let asked = ask(false).map_err(|error| error.code);
                assert_eq!(asked.as_ref().err().copied(), taken.then_some("keys.taken"));
            }
            changed(&mut own, ask(true).expect("the keys are taken"));
        }
        assert_eq!(keys(&map(&own)), effect);
        assert_eq!(own.len(), entries, "{effect}");
    }

    // Two own alike: the later entry wins, and both rows can go back.
    let alike = ["test.two", "test.three"].map(|id| OwnKeys {
        row: row(id),
        keys: Some(chord("F5")),
    });
    let map = map(&alike);
    assert_eq!(keys(&map), "Primary+Shift+Digit1 F2 - F5");
    assert!(
        ["test.two", "test.three"]
            .iter()
            .all(|id| map.row(&row(id)).expect("a row").changed())
    );
    assert_eq!(map.run_of(chord("F5")).expect("bound").id, "test.three");

    // Show Ink Alone has a row for each of its digits, and none that runs it bare.
    let map = Shortcuts::made(
        &super::tests::declared(&ViewExtension),
        |_| true,
        Platform::Linux,
        &Layout::default(),
        &[],
    );
    let alone: Vec<Value> = (map.rows().iter())
        .filter(|row| row.id.id() == "ink.alone")
        .map(|row| row.id.run().settings)
        .collect();
    assert_eq!(
        alone,
        (1..=9)
            .map(|place| json!({ "place": place }))
            .collect::<Vec<_>>()
    );
}

/// Test 5: a later version declares keys the stored set already gave: the own ones win, and the
/// new command's row stands without keys, with a way back.
#[test]
fn a_later_versions_keys_meet_own_ones() {
    let own = [OwnKeys {
        row: row("test.two"),
        keys: Some(chord("F3")),
    }];
    let later = declared(&Three {
        third: Some(chord("F3")),
    });
    let map = Shortcuts::made(
        &later,
        |_| true,
        Platform::Windows,
        &Layout::default(),
        &own,
    );
    assert_eq!(map.run_of(chord("F3")).expect("bound").id, "test.two");
    let new = map.row(&row("test.three")).expect("its row");
    assert_eq!((new.keys, new.changed()), (None, true));
}

/// Test 6: what cannot be given on each system, a fixed row's keys to another row among it; and
/// Standard's keys of every row that can be changed may be given back to it.
#[test]
fn what_cannot_be_given() {
    let declared = declared(&ViewExtension);
    let hand = RowId::tool(crate::HAND);
    let map = |platform| Shortcuts::made(&declared, |_| true, platform, &Layout::default(), &[]);
    use Refusal::{Alt, Editing, Minimize, Stop, System, Typing, Windows};
    // The reason on macOS, then on Windows and Linux.
    let cases = [
        ("Escape", Some(Stop), Some(Stop)),
        ("Primary+M", Some(Minimize), None),
        ("Control+Tab", Some(Windows), Some(Windows)),
        ("Primary+Alt+Up", Some(Windows), Some(Windows)),
        ("Shift+F10", Some(Windows), Some(Windows)),
        ("Alt+Shift+F5", Some(Alt), Some(Alt)),
        ("Primary+C", Some(Editing), Some(Editing)),
        ("Primary+Shift+C", None, None),
        ("Primary+Shift+Home", Some(Editing), Some(Editing)),
        ("Primary+H", Some(System), None),
        ("Primary+Alt+H", Some(System), Some(Typing)),
        ("Primary+Alt+Shift+E", None, Some(Typing)),
        ("Primary+Alt+F5", None, None),
        ("Control+K", None, Some(System)),
        ("H", None, None),
        // Standard's of Previous View, whatever the table says of Alt.
        ("Alt+Left", None, None),
    ];
    for platform in SYSTEMS {
        let map = map(platform);
        for (keys, mac, others) in cases {
            let reason = if platform == Platform::MacOs {
                mac
            } else {
                others
            };
            assert_eq!(
                map.refusal(&hand, chord(keys)),
                reason,
                "{platform:?} {keys}"
            );
        }
        let slash = map.refusal(&hand, chord("Primary+Shift+Slash"));
        let mac = platform == Platform::MacOs;
        assert_eq!(slash, mac.then_some(System), "{platform:?}");
        let mut fixed = Vec::new();
        for row in map.rows() {
            match (row.fixed, row.standard) {
                (Some(reason), _) => fixed.push(reason),
                (None, Some(keys)) => {
                    assert_eq!(
                        map.refusal(&row.id, keys),
                        None,
                        "{platform:?} {:?}",
                        row.id
                    );
                }
                (None, None) => {}
            }
        }
        fixed.sort_by_key(|reason| *reason as u8);
        assert_eq!(
            fixed,
            if mac {
                vec![Stop, Minimize]
            } else {
                vec![Stop]
            }
        );
    }
}
