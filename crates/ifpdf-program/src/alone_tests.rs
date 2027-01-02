//! The base with nothing above it: it tells what it raises and
//! shows by its own texts, and the keys work for a program with a few commands, no tool and no
//! ready set.

use std::sync::Arc;

use crate::content::Text;
use crate::jobs::Jobs;
use crate::kept::Kept;
use crate::key_file::FILE_BYTES;
use crate::key_sets::{KeySets, KeysNote, Stored};
use crate::keys::{Chord, Key, Mods, Platform};
use crate::layout::Layout;
use crate::settings::{SetBy, language_setting, log_setting};
use crate::shortcuts::{
    Change, Declared, Keyed, OwnKeys, Refusal, RowId, Shortcuts, item_title, menu_title,
};
use crate::texts::{ENGLISH_TEXTS, Language, RUSSIAN_TEXTS, TextKey, Texts};
use crate::{ABOUT, Catalog, CommandId, Error, LANGUAGES, MenuId, MenuPlace, QUIT, Spec};
use serde_json::{Value, json};

const PLANT: CommandId = CommandId::new("garden.plant");
const WATER: CommandId = CommandId::new("garden.water");
const BEDS: CommandId = CommandId::new("garden.beds");
const SIDE: CommandId = CommandId::new("garden.beds.side");
const STACKED: CommandId = CommandId::new("garden.beds.stacked");
const OPEN: Chord = Chord::new(Mods::PRIMARY, Key::O);

fn texts() -> Texts {
    let mut texts = Texts::new();
    for (language, table) in [
        (Language::ENGLISH, ENGLISH_TEXTS),
        (Language::RUSSIAN, RUSSIAN_TEXTS),
    ] {
        texts.add("program", &language, table).expect("the texts");
    }
    texts
}



fn declared(texts: &Texts) -> Arc<Declared> {
    let mut catalog = Catalog::default();
    let spec = |id, order| Spec::new(id).menu(MenuPlace::new(MenuId::Tools, 0, order));
    let object = || json!({ "type": "object" });
    for spec in [
        (spec(PLANT, 0).chord(OPEN)).also(Chord::new(Mods::NONE, Key::F2), json!({})),
        spec(WATER, 1),
        Spec::new(BEDS).menu(MenuPlace::new(MenuId::Window, 0, 0)),
        Spec::new(SIDE).listed_after(BEDS),
        Spec::new(STACKED).listed_after(BEDS),
    ] {
        (catalog.declare("garden", spec, object(), object())).expect("a command");
    }
    Arc::new(Declared::of(&Keyed {
        catalog: &catalog,
        tools: Vec::new(),
        checks: Vec::new(),
        undoes: Vec::new(),
        ready: &[],
        texts,
        languages: &LANGUAGES,
    }))
}

fn map(declared: &Arc<Declared>, own: &[OwnKeys]) -> Shortcuts {
    let layout = Layout::default();
    Shortcuts::made(declared, |_| true, Platform::Windows, &layout, own)
}

/// What `tell` tells is there in both languages: a text missing in Russian is told in English.
fn told(what: &str, tell: impl Fn(&Language) -> String) {
    let (english, russian) = (tell(&Language::ENGLISH), tell(&Language::RUSSIAN));
    assert!(
        !english.is_empty() && english != russian,
        "{what}: {english}"
    );
}

#[test]
fn its_own_texts_tell_all_it_says() {
    let texts = texts();
    let message = |key: TextKey| {
        let what = format!("{key:?}");
        told(&what, |l| texts.get(l, &key, &[]).unwrap_or_default());
    };
    for refusal in [
        Refusal::Stop,
        Refusal::Minimize,
        Refusal::Windows,
        Refusal::Alt,
        Refusal::Editing,
        Refusal::System,
        Refusal::Typing,
        Refusal::Unknown,
    ] {
        message(refusal.text());
    }
    for menu in [
        MenuId::File,
        MenuId::Edit,
        MenuId::View,
        MenuId::Document,
        MenuId::Tools,
        MenuId::Window,
        MenuId::Help,
    ] {
        told(&format!("{menu:?}"), |l| {
            menu_title(&texts, l, menu, "Garden")
        });
    }
    for (id, platform) in [
        (ABOUT, Platform::MacOs),
        (QUIT, Platform::MacOs),
        (QUIT, Platform::Windows),
    ] {
        told(id.as_str(), |l| {
            item_title(&texts, l, platform, "Garden", id.as_str())
        });
    }
    let second = RowId::Command {
        command: PLANT.as_str().to_string(),
        slot: 2,
        settings: serde_json::Map::new(),
    };
    told("the second row", |l| {
        second.name(&texts, l, Platform::Windows, "Garden")
    });

    let declared = declared(&texts);
    let [english, russian] = (declared.ready_names().collect::<Vec<_>>())
        .try_into()
        .expect("Standard alone, in two languages");
    assert_ne!(english, russian);
}

#[test]
fn keys_are_given_and_given_back() {
    let declared = declared(&texts());
    let water = RowId::command(WATER.as_str());
    let own = |changes: Vec<Change>| -> Vec<OwnKeys> {
        (changes.into_iter())
            .filter_map(|(row, keys)| Some(OwnKeys { row, keys: keys? }))
            .collect()
    };
    let f5 = Chord::new(Mods::NONE, Key::F5);
    let standard = map(&declared, &[]);
    assert_eq!(standard.of_command(WATER.as_str()), None);
    let window = (standard.rows().iter()).filter(|row| row.group == Some(MenuId::Window));
    let window: Vec<_> = window.map(|row| row.id.clone()).collect();
    let listed = [BEDS, SIDE, STACKED].map(|id| RowId::command(id.as_str()));
    assert_eq!(window, listed, "those after one keep their order");
    let set = own(standard.give(&water, Some(f5), false).expect("a free key"));
    let given = map(&declared, &set);
    let run = given.run_of(f5).map(|run| run.id.as_str());
    assert_eq!(run, Some(WATER.as_str()));

    let refused = |error: Result<Vec<Change>, Error>| {
        let error = error.expect_err("it is refused");
        let text = |l: &Language| texts().error(l, &error);
        told(error.code, text);
        error.code
    };
    let escape = Chord::new(Mods::NONE, Key::Escape);
    assert_eq!(refused(given.give(&water, Some(OPEN), false)), "keys.taken");
    assert_eq!(
        refused(given.give(&water, Some(escape), true)),
        "keys.refused"
    );
    let nobody = RowId::command("garden.dig");
    assert_eq!(refused(given.give(&nobody, None, false)), "keys.unknown");

    let back = given.back(&water, false).expect("back to no keys");
    assert_eq!(back, [(water, None)], "the set has no entry of it");
}

#[test]
fn the_two_settings_of_every_program_are_told() {
    let texts = texts();
    let kept = Kept::defaults(1, &[]);
    for setting in [language_setting(&kept), log_setting(&kept)] {
        let words = |text: &Text| {
            let Text::Key(key) = text else {
                panic!("{text:?} is no message");
            };
            told(&key.id, |l| texts.get(l, key, &[]).unwrap_or_default());
        };
        words(&setting.label);
        match &setting.by {
            SetBy::Checkbox { text, .. } => words(text),
            // A language is named in itself, in both.
            SetBy::OneOf { options, .. } => assert!(
                (options.iter())
                    .all(|(text, _)| matches!(text, Text::Plain(name) if !name.is_empty()))
            ),
            other => panic!("{other:?}"),
        }
    }
}

/// The sets of the program on Windows, under the US layout.
fn sets(declared: &Arc<Declared>) -> KeySets {
    let mut sets = KeySets::new(&[]);
    sets.set_platform(Platform::Windows);
    sets.set_layout(Layout::default());
    sets.declare(Declared::clone(declared));
    sets
}

/// Nothing stored yet.
const FRESH: Stored = Stored {
    chosen: Value::Null,
    sets: Value::Null,
};

#[test]
fn a_set_is_made_without_a_ready_one() {
    let mut sets = sets(&declared(&texts()));
    told("My Set", |l| {
        let made = sets.duplicate(FRESH, l.tag());
        sets.own(&made).expect("the copy is chosen").name
    });
    sets.put(sets.made(&FRESH, |_| true));
    let f5 = Chord::new(Mods::NONE, Key::F5);
    let water = RowId::command(WATER.as_str());
    let given = sets
        .map()
        .give(&water, Some(f5), false)
        .expect("a free key");
    let stored = sets.change(FRESH, given, Language::ENGLISH.tag());
    sets.put(sets.made(&stored, |_| true));
    assert_eq!(sets.map().of_command(WATER.as_str()), Some(f5));
}

#[test]
fn a_file_that_gives_no_set_is_told() {
    let texts = texts();
    let tell = |error: &Error| told(error.code, |l| texts.error(l, error));
    let mut sets = sets(&declared(&texts));
    let ready = sets.delete(FRESH).expect_err("Standard stays");
    assert_eq!(ready.code, "keys.ready");
    tell(&ready);

    let folder = std::env::temp_dir().join(format!("ifpdf-program-sets-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let path = folder.join("keys.json");
    let jobs = Jobs::new(1, None);
    for (bytes, code) in [
        (None, "keys.read"),
        (Some(vec![b' '; FILE_BYTES + 1]), "keys.large"),
        (Some(b"no set".to_vec()), "keys.form"),
        (
            Some(br#"{ "format": "ifpdf-view-keys", "version": 2, "keys": [] }"#.to_vec()),
            "keys.newer",
        ),
    ] {
        if let Some(bytes) = bytes {
            std::fs::write(&path, bytes).expect("the file");
        }
        sets.import(path.clone(), &jobs);
        while sets.busy() {
            let (_, file) = sets.poll();
            assert_eq!(file, None, "{code}");
            std::thread::yield_now();
        }
        let Some(KeysNote::Failed(error)) = sets.note() else {
            panic!("{code}: {:?}", sets.note());
        };
        assert_eq!(error.code, code);
        tell(error);
    }
    std::fs::remove_dir_all(&folder).expect("the folder goes");
}
