//! Every reader of the keys asks the map in effect:
//! what the bench presses, the menus, the hints and the help follow the chosen set.

use std::sync::Arc;

use ifpdf_view_commands::{
    CLOSE_WINDOW, Chord, DRAW_STOP, HAND, INK_ALL, INK_ALONE, INK_ALONE_NEXT, INK_ALONE_PREVIOUS,
    Invocation, KEYS_DELETE, KEYS_DUPLICATE, KEYS_EXPORT, KEYS_GIVE, KEYS_IMPORT, KEYS_RENAME,
    KEYS_SET, KeysNote, Language, MAGNIFIER, MIRROR, PLACE_NEXT, Platform, QUIT, RowId, STANDARD,
    Shortcuts, TAPE, TOOL_PICK, TURN_CLOCKWISE, UNITS, WindowRequest, ZOOM_NATURAL,
};
use ifpdf_view_help::{Block, Context, Help};
use masonry::accesskit::{Live, NodeId, Role, Toggled, TreeId};
use masonry::core::keyboard::{Code, Key as Logical, KeyState, NamedKey};
use masonry::core::{
    KeyboardEvent, Modifiers, TextEvent, Widget, WidgetId, WidgetRef, WindowEvent,
};
use masonry::dpi::PhysicalSize;
use masonry::kurbo::Vec2;
use masonry::widgets::Label;
use masonry_testing::{TestHarness, assert_render_snapshot};
use serde_json::json;

use crate::content::Bound;
use crate::frame::tests::{inks_bench, label_id, rest_on, tooltip};
use crate::frame::{SIDE, bound_chord};
use crate::menu::{Item, model};
use crate::settings_window::{self, SettingsRoot};
use crate::shell::ToolbarEntry;
use crate::shortcuts_page::{self, ListedKeys};
use crate::testing::{
    self, Bench, FRENCH, GERMAN, Own, acme, chord_strokes, chord_text, data, layout_of, texts_named,
};
use crate::view::tests::File;
use crate::widgets::combo_box::ComboBox;
use crate::widgets::scroll::Scroll;
use crate::widgets::text_edit::{TextBox, TextEdit};

const LANGUAGES: [(&str, &str); 2] = [("en", ""), ("ru", "_russian")];

const SYSTEMS: [Platform; 3] = [Platform::MacOs, Platform::Windows, Platform::Linux];

fn read(text: &str) -> Chord {
    Chord::read(text).expect("a chord")
}

/// Gives `row` the keys `keys`, whoever holds them.
pub(crate) fn give(bench: &mut Bench, row: &RowId, keys: &str) {
    let settings = json!({ "row": row, "keys": keys, "take": true });
    bench.run(KEYS_GIVE.as_str(), settings);
    assert_eq!(bench.message(), None, "{row:?} by {keys}");
    bench.ran();
}

fn alone(place: u32) -> RowId {
    let row = json!({ "command": INK_ALONE.as_str(), "settings": { "place": place } });
    serde_json::from_value(row).expect("a row")
}

/// What a press of `keys` in the document window runs.
fn press(bench: &mut Bench, keys: &str) -> Vec<Invocation> {
    for event in chord_strokes(read(keys)) {
        bench.key_event(event);
    }
    bench.ran()
}

/// Test 8: a set chosen acts in every window: the new keys run in both, the old ones in neither; a
/// held key given to a row of Show Ink Alone runs once. Defects: a window left with the old keys; a
/// repeat still told by the digit.
#[test]
fn a_chosen_set_acts_in_every_window() {
    let (mut bench, _file) = inks_bench(1200, 750);
    let turn = RowId::command(TURN_CLOCKWISE.as_str());
    let old = bench.session().shortcuts().row(&turn).expect("a row").keys;
    let old = old.expect("Standard's").to_string();
    give(&mut bench, &turn, "Primary+Shift+K");
    give(&mut bench, &alone(3), "F6");
    let own = bench.session().key_set().expect("an own set").id;
    bench.run(KEYS_SET.as_str(), json!({ "id": "standard" }));
    let first = bench.window();
    let second = bench.new_window();
    bench.ran();
    assert_eq!(press(&mut bench, "Primary+Shift+K"), []);
    assert_eq!(press(&mut bench, &old), [turn.run()], "Standard's");

    bench.run(KEYS_SET.as_str(), json!({ "id": own }));
    for window in [second, first] {
        bench.go_to(window);
        bench.ran();
        assert_eq!(press(&mut bench, "Primary+Shift+K"), [turn.run()]);
        assert_eq!(press(&mut bench, &old), [], "the old keys");
    }
    let [down, up] = chord_strokes(read("F6"));
    let mut held = down.clone();
    held.repeat = true;
    for event in [down, held.clone(), held, up] {
        bench.key_event(event);
    }
    assert_eq!(bench.ran(), [alone(3).run()], "held");

    // Of the commands only the steps run at a repeat; a key no command has is the tool's, whose pan
    // goes on.
    let hold = |bench: &mut Bench, chord: &str| -> Vec<String> {
        let [down, up] = chord_strokes(read(chord));
        let held = KeyboardEvent {
            repeat: true,
            ..down.clone()
        };
        for event in [down, held.clone(), held, up] {
            bench.key_event(event);
        }
        bench.ran().into_iter().map(|run| run.id).collect()
    };
    assert_eq!(hold(&mut bench, "Primary+Shift+M"), ["view.mirror"]);
    assert_eq!(hold(&mut bench, "PageDown"), ["view.page.next"; 3]);
    hold(&mut bench, "H");
    assert_eq!(hold(&mut bench, "Right"), ["view.pan"; 3]);
    let field = bench.harness.get_widget(crate::frame::ZOOM).inner().area();
    assert!(bench.harness.render_root().focus_on(Some(field)));
    assert_eq!(
        hold(&mut bench, "Primary+Shift+M"),
        ["view.mirror"],
        "a field"
    );
}

/// a press runs what the sign on the key says, on the page and in a field. Defects: a
/// table that names the keys and does not act (on a French keyboard Primary with the key marked A
/// quits); a command a dead key takes away from the fields.
#[test]
fn a_press_is_the_key_of_its_sign() {
    let mac = cfg!(target_os = "macos");
    let primary = if mac {
        Modifiers::META
    } else {
        Modifiers::CONTROL
    };
    let press = |bench: &mut Bench, modifiers, code, key: Logical| -> Vec<String> {
        for state in [KeyState::Down, KeyState::Up] {
            bench.key_event(KeyboardEvent {
                state,
                code,
                key: key.clone(),
                modifiers,
                ..KeyboardEvent::default()
            });
        }
        bench.ran().into_iter().map(|run| run.id).collect()
    };
    let typed = |sign: &str| Logical::Character(sign.into());
    let (none, no_id) = (Modifiers::empty(), Vec::<String>::new());
    let to_field = |bench: &mut Bench| {
        let field = bench.harness.get_widget(crate::frame::ZOOM).inner().area();
        assert!(bench.harness.render_root().focus_on(Some(field)));
    };

    let (mut bench, _file) = inks_bench(1200, 750);
    bench.shell.set_layout(layout_of(FRENCH, FRENCH));
    bench.ran();
    assert_eq!(press(&mut bench, primary, Code::KeyQ, typed("a")), no_id);
    assert_eq!(
        press(&mut bench, primary, Code::KeyA, typed("q")),
        [QUIT.as_str()]
    );
    press(&mut bench, none, Code::KeyW, typed("z"));
    assert_eq!(bench.session().tool(bench.window), Some(MAGNIFIER));
    let natural = press(&mut bench, primary, Code::Digit1, typed("&"));
    assert_eq!(natural, [ZOOM_NATURAL.as_str()]);

    to_field(&mut bench);
    press(&mut bench, none, Code::End, Logical::Named(NamedKey::End));
    assert_eq!(press(&mut bench, primary, Code::KeyQ, typed("a")), no_id);
    press(&mut bench, none, Code::Digit7, typed("7"));
    let field = bench.harness.get_widget(crate::frame::ZOOM).inner().area();
    let text = bench.harness.get_widget_with_id(field);
    let text = text.downcast::<TextEdit>().expect("the field's text");
    assert_eq!(text.inner().text().to_string(), "7", "typed over all of it");
    let closed = press(&mut bench, primary, Code::KeyZ, typed("w"));
    // After what was typed, which leaving the field runs.
    assert_eq!(
        closed.last().map(String::as_str),
        Some(CLOSE_WINDOW.as_str())
    );

    let (mut bench, _file) = inks_bench(1200, 750);
    bench.shell.set_layout(layout_of(GERMAN, GERMAN));
    to_field(&mut bench);
    bench.ran();
    let next = press(
        &mut bench,
        primary,
        Code::Equal,
        Logical::Named(NamedKey::Dead),
    );
    assert_eq!(next, [PLACE_NEXT.as_str()]);
    let dead = |modifiers| {
        let event = KeyboardEvent {
            code: Code::Equal,
            key: Logical::Named(NamedKey::Dead),
            modifiers,
            ..KeyboardEvent::default()
        };
        crate::testing::seen(event, bench.shell.session().shortcuts().layout()).key
    };
    assert_eq!(dead(primary), typed("´"), "a character, as the fields ask");
    assert_eq!(dead(none), Logical::Named(NamedKey::Dead), "composes");
}

/// The chords of the menus of `platform`, with the title each stands by, but for the four of a text field:
/// its own keys, which no map has.
fn in_menus(bench: &mut Bench, platform: Platform) -> Vec<(String, Chord)> {
    fn walk(items: &[Item], found: &mut Vec<(String, Chord)>) {
        for item in items {
            match item {
                Item::Run { run, .. } if crate::keys::Edit::of(run).is_some() => {}
                Item::Run { title, chord, .. } => {
                    found.extend(chord.map(|chord| (title.clone(), chord)));
                }
                Item::Submenu { items, .. } => walk(items, found),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    for menu in model(&bench.shell, bench.window, platform) {
        walk(&menu.items, &mut found);
    }
    found
}

/// The hints of the toolbar and its units, and of the rows of the inks.
fn hints(bench: &mut Bench) -> [Vec<String>; 2] {
    let toolbar = (data(bench).toolbar.into_iter())
        .filter_map(|(_, entry)| match entry {
            ToolbarEntry::Button(item) => Some(item.tooltip),
            ToolbarEntry::Units(units) => Some(units.tooltip),
            _ => None,
        })
        .collect();
    let inks = ["All inks", "Yellow"].map(|name| {
        let row = label_id(bench, SIDE, name);
        rest_on(bench, row);
        let tip = tooltip(bench, row).map(|(text, _)| text);
        bench.harness.mouse_move((600.0, 300.0));
        tip.unwrap_or_default()
            .replace(['\u{2068}', '\u{2069}'], "")
    });
    [toolbar, inks.to_vec()]
}

/// The keys the help shows by `keys` in its two generated pages, and by `{cmd:}` in a written one.
fn in_help(bench: &Bench, keys: &Shortcuts) -> [Vec<String>; 3] {
    let written = format!(
        "# A\n\n{{cmd:{}}}, {{cmd:{}}}.\n",
        TURN_CLOCKWISE.as_str(),
        INK_ALL.as_str()
    );
    let written = Help::new(&[("en/a.md", written.as_bytes())], &[]);
    let offer = bench.session().offer();
    let context = Context {
        registrar: bench.shell.registrar(),
        offer: &offer,
        keys,
        language: Language::new("en"),
        platform: keys.platform(),
        app: "ifPDF View",
        since: None,
    };
    let builtin = Help::builtin();
    [
        (builtin, ifpdf_view_help::KEYBOARD_SHORTCUTS),
        (builtin, ifpdf_view_help::ALL_COMMANDS),
        (&written, "a"),
    ]
    .map(|(help, page)| {
        let mut spans = Vec::new();
        for block in help.page(page, &context).blocks {
            match block {
                Block::Table { rows, .. } => spans.extend(rows.into_iter().flatten().flatten()),
                Block::Paragraph(runs) => spans.extend(runs),
                _ => {}
            }
        }
        let keys = spans.into_iter().filter(|span| span.key);
        keys.map(|span| span.text).collect()
    })
}

/// `all` without one of each of `known`: what `known` does not account for.
fn beyond(mut all: Vec<String>, known: &[String]) -> Vec<String> {
    for one in known {
        if let Some(at) = all.iter().position(|text| text == one) {
            all.remove(at);
        }
    }
    all
}

/// Test 9: with a set that clears every row that can be, no Standard's keys act or are shown
/// anywhere but a fixed row's; keys given then to a row of each kind stand in every place that
/// shows its keys. Defect: a place left on the declaration.
#[test]
fn every_place_asks_the_map() {
    let (mut bench, _file) = inks_bench(1200, 750);
    let window = bench.window;
    // Every row that macOS has, but Arrange's two, which have no key, stands there too, Minimize
    // among those that can be changed.
    bench.shell.session_mut().set_platform(Platform::Linux);
    let rows = bench.session().shortcuts().rows().to_vec();
    for row in rows.iter().filter(|row| row.fixed.is_none()) {
        let id = KEYS_GIVE.as_str().to_string();
        let settings = json!({ "row": row.id, "keys": "" });
        bench.shell.run(window, Invocation { id, settings });
    }
    bench.settle();
    assert_eq!(bench.message(), None);
    let on = |bench: &mut Bench, platform| {
        bench.shell.session_mut().set_platform(platform);
        bench.settle();
        Arc::clone(bench.session().shortcuts())
    };
    let given = [
        (RowId::command(TURN_CLOCKWISE.as_str()), "Primary+Shift+K"),
        (RowId::command(UNITS.as_str()), "Primary+Shift+Y"),
        (RowId::command(INK_ALL.as_str()), "Primary+Shift+J"),
        (RowId::command(INK_ALONE_NEXT.as_str()), "F6"),
        (RowId::command(INK_ALONE_PREVIOUS.as_str()), "F7"),
        (alone(3), "F8"),
        (RowId::tool(HAND), "F9"),
        (RowId::check("view.coverage"), "F11"),
    ];

    // Cleared.
    let mut before = Vec::new();
    for platform in SYSTEMS {
        let keys = on(&mut bench, platform);
        let fixed: Vec<Chord> = (keys.rows().iter())
            .filter(|row| row.fixed.is_some())
            .filter_map(|row| row.standard)
            .collect();
        for chord in rows.iter().filter_map(|row| row.standard) {
            let bound = bound_chord(&bench.shell, chord);
            assert_eq!(bound, fixed.contains(&chord), "{chord} on {platform:?}");
        }
        for (title, chord) in in_menus(&mut bench, platform) {
            assert!(fixed.contains(&chord), "{title}: {chord} on {platform:?}");
        }
        let shown = in_help(&bench, &keys);
        let standard = |row: &RowId| rows.iter().find(|one| one.id == *row)?.standard;
        for chord in given.iter().filter_map(|(row, _)| standard(row)) {
            let text = chord_text(chord, platform);
            let at = shown.iter().position(|keys| keys.contains(&text));
            assert_eq!(at, None, "{text} in the help on {platform:?}");
        }
        assert_eq!(shown[2], Vec::<String>::new(), "by a command's reference");
        before.push(shown);
    }
    let [toolbar, inks] = hints(&mut bench);
    for chord in rows.iter().filter_map(|row| row.standard) {
        let text = format!("({})", chord_text(chord, Platform::Linux));
        let told = toolbar.iter().find(|hint| hint.contains(&text));
        assert_eq!(told, None, "{text}");
    }
    assert!(inks.iter().all(|hint| !hint.contains("key")), "{inks:?}");

    // Given.
    for (row, keys) in &given {
        give(&mut bench, row, keys);
    }
    for (platform, before) in SYSTEMS.into_iter().zip(before) {
        let keys = on(&mut bench, platform);
        let name = |row: &RowId| {
            let texts = bench.shell.texts();
            row.name(texts, &Language::new("en"), platform, "ifPDF View")
        };
        let text = |keys: &str| chord_text(read(keys), platform);
        let named: Vec<_> = (given.iter())
            .map(|(row, keys)| (name(row), read(keys)))
            .collect();
        let menus = in_menus(&mut bench, platform);
        for (at, (row, _)) in given.iter().enumerate() {
            assert!(bound_chord(&bench.shell, named[at].1));
            // Show Ink Alone has no item of its own.
            if *row != alone(3) {
                assert!(menus.contains(&named[at]), "{:?}: {menus:?}", named[at]);
            }
        }
        let [listed, commands, written] = in_help(&bench, &keys);
        let [was_listed, was_commands, _] = before;
        let mut all: Vec<_> = given.iter().map(|(_, keys)| text(keys)).collect();
        let mut new = beyond(listed, &was_listed);
        new.sort();
        all.sort();
        assert_eq!(new, all, "Keyboard Shortcuts on {platform:?}");
        // The page of the commands alone has no tools.
        let mut new = beyond(commands, &was_commands);
        new.sort();
        let tools = ["F9", "F11"].map(text);
        assert_eq!(new, beyond(all, &tools), "All Commands on {platform:?}");
        assert_eq!(written, ["Primary+Shift+K", "Primary+Shift+J"].map(text));
    }
    let [toolbar, inks] = hints(&mut bench);
    for keys in ["Primary+Shift+K", "Primary+Shift+Y", "F9"] {
        let text = format!("({})", chord_text(read(keys), Platform::Linux));
        let told = toolbar.iter().any(|hint| hint.ends_with(&text));
        assert!(told, "{text}: {toolbar:?}");
    }
    let all = "All inks · key Ctrl+Shift+J; one by one · keys F6 and F7";
    assert_eq!(inks, [all, "Yellow · key F8: alone"]);
}

/// Test 10: neither a press of a key nor a refresh makes the map anew, a change of the keys does.
/// Defect: a map built a frame.
#[test]
fn the_map_stays_over_a_press_and_a_refresh() {
    let (mut bench, _file) = inks_bench(1200, 750);
    let keys = Arc::clone(bench.session().shortcuts());
    press(&mut bench, "Primary+R");
    press(&mut bench, "Digit3");
    bench.shell.poll();
    bench.settle();
    assert!(Arc::ptr_eq(&keys, bench.session().shortcuts()));
    give(&mut bench, &RowId::tool(HAND), "H");
    assert!(!Arc::ptr_eq(&keys, bench.session().shortcuts()));
}

/// Test 12: from Settings and from a panel's own window a function key runs its command, a chord
/// with Primary takes a tool in the front document window; Close Window's own keys close Settings
/// and its old ones do nothing; a tool's plain letter types in a text field. Defect: routing by
/// Primary and F1 alone.
#[test]
fn own_keys_from_the_other_windows() {
    let beside = acme::Beside::default();
    *beside.lock().expect("whole") = Some(vec![acme::number()]);
    let (registrar, _) = acme::registrar_with(acme::Says::default(), beside);
    let render = Arc::new(ifpdf_view_drawing::EngineRender);
    let folder: Option<Own> = None;
    let mut bench = testing::bench_at("ifPDF View", registrar, render, (1200, 750), 1.0, folder);
    let units = RowId::command(UNITS.as_str());
    let hand = RowId::tool(HAND);
    give(&mut bench, &units, "F6");
    give(&mut bench, &RowId::tool(MAGNIFIER), "Primary+Shift+K");
    give(&mut bench, &hand, "H");
    give(&mut bench, &RowId::command(CLOSE_WINDOW.as_str()), "F8");
    let picks = |tool: &str| Invocation {
        id: TOOL_PICK.as_str().to_string(),
        settings: json!({ "id": tool }),
    };

    bench.run(acme::WINDOW, json!({}));
    bench.ran();
    for (keys, run) in [
        ("F6", vec![units.run()]),
        ("Primary+Shift+K", vec![picks(MAGNIFIER)]),
        ("H", vec![]),
    ] {
        for event in chord_strokes(read(keys)) {
            let mut panel = bench.panel_window(acme::PANEL).expect("it is open");
            panel.key_event(event);
        }
        assert_eq!(bench.ran(), run, "{keys} in a panel's window");
    }

    bench.run("app.settings", json!({ "tab": "view" }));
    bench.ran();
    let in_settings = |bench: &mut Bench, keys: &str| {
        for event in chord_strokes(read(keys)) {
            if let Some(mut settings) = bench.settings() {
                settings.key_event(event);
            }
        }
        bench.ran()
    };
    assert_eq!(in_settings(&mut bench, "F6"), [units.run()]);
    let taken = in_settings(&mut bench, "Primary+Shift+K");
    assert_eq!(taken, [picks(MAGNIFIER)]);
    let tool = bench.session().tool(bench.window()).unwrap_or_default();
    assert_eq!(tool, MAGNIFIER, "in the front document window");

    let mut settings = bench.settings().expect("Settings is open");
    let over = settings.find("app.changed", &json!({ "do": "reload" }))[0];
    settings.wheel(over, [0.0, -820.0]);
    let field = settings.find("meter.ppi", &json!({}))[0];
    settings.click(field);
    let text = |bench: &mut Bench| {
        let mut settings = bench.settings().expect("Settings is open");
        let (harness, _) = settings.parts();
        let area = harness.focused_widget_id().expect("the field has the keys");
        let area = harness.get_widget_with_id(area);
        let area = area.downcast::<crate::widgets::text_edit::TextEdit>();
        area.expect("a text area").inner().text().to_string()
    };
    let before = text(&mut bench);
    assert_eq!(in_settings(&mut bench, "H"), []);
    assert_ne!(text(&mut bench), before, "the letter is typed");
    assert_eq!(in_settings(&mut bench, "Primary+W"), []);
    assert!(bench.settings().is_some(), "its old keys");
    in_settings(&mut bench, "F8");
    assert!(bench.settings().is_none(), "its own keys");
}

/// Settings opened on its tab Controls.
pub(crate) fn open_tab(bench: &mut Bench) {
    bench.run("app.settings", json!({ "tab": "controls" }));
    bench.ran();
}

/// The switch's segments, Keyboard's first.
fn halves(bench: &mut Bench) -> [WidgetId; 2] {
    let mut settings = bench.settings().expect("Settings is open");
    let (harness, state) = settings.parts();
    let switch = harness.get_widget_with_id(state.switch().expect("the tab shows"));
    let ids: Vec<_> = switch.children().iter().map(|half| half.id()).collect();
    ids.try_into().expect("two halves")
}

/// The find field's text area and its text.
pub(crate) fn find_area(
    harness: &mut TestHarness<SettingsRoot>,
    state: &settings_window::State,
) -> (WidgetId, String) {
    let page = state.page.as_ref().expect("the tab shows");
    harness.edit_widget_with_id(page.find(), |mut field| {
        let mut field = field.downcast::<TextBox>();
        let area = TextBox::text_mut(&mut field);
        (area.ctx.widget_id(), area.widget.text())
    })
}

/// The list as it shows: the captions and the rows with their keys.
fn listed(bench: &mut Bench) -> Vec<(String, ListedKeys)> {
    let mut settings = bench.settings().expect("Settings is open");
    let (_, state) = settings.parts();
    state.page.as_ref().expect("the tab shows").listed()
}

fn names(bench: &mut Bench) -> Vec<String> {
    let rows = listed(bench).into_iter();
    rows.filter_map(|(name, row)| row.map(|_| name)).collect()
}

/// The text of the find field, and whether it has the focus.
fn field(bench: &mut Bench) -> (String, bool) {
    let mut settings = bench.settings().expect("Settings is open");
    let (harness, state) = settings.parts();
    let focused = harness.focused_widget_id();
    let (area, text) = find_area(harness, state);
    (text, focused == Some(area))
}

fn in_settings(bench: &mut Bench, keys: &str) -> Vec<Invocation> {
    for event in chord_strokes(read(keys)) {
        bench.settings().expect("open").key_event(event);
    }
    bench.ran()
}

/// Test 13: the tab lists the map's rows by its groups, and finds one by a part of its name in
/// Russian, by a typed key and by a pressed chord, which runs nothing; the field keeps its text and
/// the focus as the list is built anew. Defects: a row the map has and the list has not; a chord
/// that runs its command from the field; an undo taken for a chord to find.
#[test]
fn the_tab_lists_and_finds() {
    let (mut bench, _file) = inks_bench(1200, 750);
    open_tab(&mut bench);
    let map = Arc::clone(bench.session().shortcuts());
    let all = listed(&mut bench);
    let shown = |keys: Option<Chord>| keys.map(|chord| chord_text(chord, map.platform()));
    let rows: Vec<_> = (map.rows().iter())
        .map(|row| {
            let texts = bench.shell.texts();
            let name = (row.id).name(texts, &Language::new("en"), map.platform(), "ifPDF View");
            (name, Some((shown(row.keys), false)))
        })
        .collect();
    let own: Vec<_> = (all.iter())
        .filter(|(_, row)| row.is_some())
        .cloned()
        .collect();
    assert_eq!(own, rows);
    let captions = all.iter().filter(|(_, row)| row.is_none()).count();
    let mut groups: Vec<_> = map.rows().iter().map(|row| row.group).collect();
    groups.dedup();
    assert_eq!(captions, groups.len());
    assert_eq!(all[0], ("Tools".to_string(), None));

    bench.run("app.language", json!({ "language": "ru" }));
    bench.ran();
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let area = find_area(harness, state).0;
    assert_ne!(harness.focused_widget_id(), Some(area), "not by itself");
    harness.render_root().focus_on(Some(area));
    settings.type_text("По Часовой");
    assert_eq!(names(&mut bench), ["Повернуть по часовой стрелке"]);
    assert_eq!(field(&mut bench), ("По Часовой".to_string(), true));

    assert_eq!(in_settings(&mut bench, "Escape"), []);
    assert_eq!(field(&mut bench), (String::new(), true));
    assert_eq!(names(&mut bench).len(), rows.len());
    // By a typed letter of its keys, in any case.
    bench.settings().expect("open").type_text("z");
    let magnifier = RowId::tool(MAGNIFIER);
    let magnifier = magnifier.name(
        bench.shell.texts(),
        &Language::new("ru"),
        map.platform(),
        "ifPDF View",
    );
    assert!(!magnifier.to_lowercase().contains('z'));
    assert!(names(&mut bench).contains(&magnifier));

    let keys = Chord::read("Primary+R").expect("a chord");
    assert_eq!(in_settings(&mut bench, "Primary+R"), [], "it runs nothing");
    let text = chord_text(keys, map.platform());
    assert_eq!(field(&mut bench), (text, true));
    assert_eq!(names(&mut bench), ["Повернуть по часовой стрелке"]);

    in_settings(&mut bench, "Escape");
    bench.settings().expect("open").type_text("qqq");
    assert_eq!(listed(&mut bench), []);
    assert_eq!(field(&mut bench), ("qqq".to_string(), true));

    // Undo and redo are the field's own, not a chord to find; the bench types each letter as a step.
    assert_eq!(in_settings(&mut bench, "Primary+Z"), []);
    assert_eq!(field(&mut bench), ("qq".to_string(), true));
    assert_eq!(in_settings(&mut bench, "Primary+Shift+Z"), []);
    assert_eq!(field(&mut bench), ("qqq".to_string(), true));
}

/// on Windows Ctrl+Y in the find field brings again what Ctrl+Z took, and is no chord to find;
/// on Linux it is one.
#[test]
fn the_find_field_takes_the_redo_of_windows() {
    let (mut bench, _file) = inks_bench(1200, 750);
    for (platform, redone) in [(Platform::Windows, true), (Platform::Linux, false)] {
        bench.shell.session_mut().set_platform(platform);
        open_tab(&mut bench);
        focus_find(&mut bench);
        in_settings(&mut bench, "Escape");
        bench.settings().expect("open").type_text("qqq");
        in_settings(&mut bench, "Primary+Z");
        assert_eq!(field(&mut bench), ("qq".to_string(), true));
        assert_eq!(in_settings(&mut bench, "Primary+Y"), [], "it runs nothing");
        let found = chord_text(Chord::read("Primary+Y").expect("a chord"), platform);
        let text = if redone { "qqq".to_string() } else { found };
        assert_eq!(field(&mut bench), (text, true), "{platform:?}");
    }
}

/// the chords that move and delete in a text are the find field's own, with Command
/// on a Mac and Ctrl on Windows and Linux, and no chords to find; Ctrl+Up stays one there.
#[test]
fn the_find_field_takes_the_caret_keys() {
    let (mut bench, _file) = inks_bench(1200, 750);
    // The keys and what a field with "q" holds after them and a letter. One letter: whichever
    // system's text the field has, the keys lead to the same place in it.
    // A row a key and one with Shift: the chords share one way to the field.
    let both: [(&[&str], &str); 5] = [
        (&["Primary+Left"], "aq"),
        (&["Primary+Left", "Primary+Right"], "qa"),
        (&["Primary+Shift+Left"], "a"),
        (&["Primary+Backspace"], "a"),
        (&["Primary+Left", "Primary+Delete"], "a"),
    ];
    let others: [(&[&str], &str); 2] = [
        (&["Primary+Home"], "aq"),
        (&["Primary+Home", "Primary+End"], "qa"),
    ];
    for platform in SYSTEMS {
        bench.shell.session_mut().set_platform(platform);
        open_tab(&mut bench);
        focus_find(&mut bench);
        let mac = platform == Platform::MacOs;
        let own = others.iter().filter(|_| !mac);
        // Linux has no way of its own there: one row of it.
        let rows = if platform == Platform::Linux {
            1
        } else {
            usize::MAX
        };
        for (keys, held) in both.iter().chain(own).take(rows) {
            in_settings(&mut bench, "Escape");
            bench.settings().expect("open").type_text("q");
            for chord in *keys {
                assert_eq!(in_settings(&mut bench, chord), [], "it runs nothing");
            }
            bench.settings().expect("open").type_text("a");
            assert_eq!(field(&mut bench).0, *held, "{platform:?} {keys:?}");
        }
        if !mac {
            in_settings(&mut bench, "Escape");
            in_settings(&mut bench, "Primary+Up");
            let found = chord_text(Chord::read("Primary+Up").expect("a chord"), platform);
            assert_eq!(field(&mut bench).0, found, "{platform:?}");
        }
    }
}

/// Test 14: the list scrolled, keys given to a row are set in place: neither the scroll nor the
/// focus moves, and ↺ brings the first ones back; a row found by its keys stays when it gets others.
/// Defects: a list built anew at a change; one filtered again by the keys the row no longer has.
#[test]
fn keys_change_in_place() {
    let (mut bench, _file) = inks_bench(1200, 750);
    open_tab(&mut bench);
    let row = RowId::command(TURN_CLOCKWISE.as_str());
    let mut settings = bench.settings().expect("open");
    let cell = {
        let (harness, state) = settings.parts();
        let page = state.page.as_ref().expect("the tab shows");
        let cell = shortcuts_page::cell(harness, page, &row).expect("its row");
        harness.render_root().focus_on(Some(cell));
        // The toolkit tells its widgets of the focus with the next event or edit.
        harness.edit_widget(settings_window::SCROLL, |_| {});
        cell
    };
    settings.settle_all();
    let place = |bench: &mut Bench| {
        let mut settings = bench.settings().expect("open");
        let (harness, _) = settings.parts();
        let offset = harness.edit_widget(settings_window::SCROLL, |s| s.widget.offset());
        (offset, harness.focused_widget_id())
    };
    let before = place(&mut bench);
    assert!(before.0 > 0.0, "the cell with the focus scrolled into view");
    assert_eq!(before.1, Some(cell));
    let of_row = |bench: &mut Bench| {
        let (_, row) = (listed(bench).into_iter())
            .find(|(name, _)| name == "Rotate Clockwise")
            .expect("its row");
        row.expect("a row")
    };
    let standard = of_row(&mut bench);
    give(&mut bench, &row, "F6");
    assert_eq!(of_row(&mut bench), (Some("F6".to_string()), true));
    assert_eq!(place(&mut bench), before);

    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let back = state.page.as_ref().expect("it shows").back(harness, &row);
    testing::acme::ask(harness, back, masonry::accesskit::Action::Click);
    settings.settle_all();
    let ran = bench.ran();
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(of_row(&mut bench), standard);
    assert_eq!(place(&mut bench).0, before.0);

    // Found by the keys it is about to lose.
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let area = find_area(harness, state).0;
    harness.render_root().focus_on(Some(area));
    harness.edit_widget(settings_window::SCROLL, |_| {});
    settings.settle_all();
    in_settings(&mut bench, "Primary+R");
    assert_eq!(names(&mut bench), ["Rotate Clockwise"]);
    wait(&mut bench, &row);
    assert_eq!(in_settings(&mut bench, "F6"), given(&row, "F6", false));
    assert_eq!(names(&mut bench), ["Rotate Clockwise"]);
    assert_eq!(of_row(&mut bench), (Some("F6".to_string()), true));
    assert_eq!(row_shown(&mut bench, &row), idle());
}

/// The row's cell, as a screen reader names it, with its strip's text and its buttons.
fn row_shown(bench: &mut Bench, row: &RowId) -> RowShown {
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let page = state.page.as_ref().expect("the tab shows");
    let shown = page.shown(harness, row);
    let focused = harness.focused_widget_id();
    RowShown {
        waits: shown.waits,
        strip: shown.strip,
        focus: match focused {
            Some(id) if id == shown.cell => "cell",
            Some(id) if shown.asked == Some(id) => "yes",
            _ => "elsewhere",
        },
    }
}

#[derive(Debug, PartialEq)]
struct RowShown {
    /// The text of a cell that waits or asks.
    waits: Option<String>,
    strip: Option<String>,
    focus: &'static str,
}

/// `widget` pressed as a screen reader does, the focus with it.
fn click(bench: &mut Bench, widget: WidgetId) {
    let mut settings = bench.settings().expect("open");
    let (harness, _) = settings.parts();
    acme::ask(harness, widget, masonry::accesskit::Action::Click);
    settings.settle_all();
}

/// The cell of `row` clicked: it waits.
pub(crate) fn wait(bench: &mut Bench, row: &RowId) {
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let page = state.page.as_ref().expect("the tab shows");
    let cell = page.shown(harness, row).cell;
    click(bench, cell);
}

const WAITS: &str = "Press keys…";

fn waiting(strip: Option<&str>) -> RowShown {
    RowShown {
        waits: Some(WAITS.to_string()),
        strip: strip.map(str::to_string),
        focus: "cell",
    }
}

fn idle() -> RowShown {
    RowShown {
        waits: None,
        strip: None,
        focus: "cell",
    }
}

fn given(row: &RowId, keys: &str, take: bool) -> Vec<Invocation> {
    let id = KEYS_GIVE.as_str().to_string();
    let settings = json!({ "row": row, "keys": keys, "take": take });
    vec![Invocation { id, settings }]
}

/// Test 15: what a waiting row does with each key, though the chords pressed run commands. Defects:
/// a key that goes past the wait to its command, or runs what it was just given to while it is held;
/// the release of a taken Enter that starts the wait
/// anew; a wait that outlives the focus.
#[test]
fn a_row_waits_for_keys() {
    let (mut bench, _file) = inks_bench(1200, 750);
    bench.shell.session_mut().set_platform(Platform::Linux);
    open_tab(&mut bench);
    let row = RowId::tool(HAND);
    wait(&mut bench, &row);
    assert_eq!(row_shown(&mut bench, &row), waiting(None));

    // A chord nobody has; Shift with it, first by itself, and the key held.
    let [press, release] = chord_strokes(read("Primary+Shift+K"));
    let shift = KeyboardEvent {
        code: Code::ShiftLeft,
        key: Logical::Named(NamedKey::Shift),
        ..press.clone()
    };
    let held = KeyboardEvent {
        repeat: true,
        ..press.clone()
    };
    for event in [shift, held] {
        bench.settings().expect("open").key_event(event);
        assert_eq!(bench.ran(), []);
        assert_eq!(row_shown(&mut bench, &row), waiting(None));
    }
    let held = KeyboardEvent {
        repeat: true,
        ..press.clone()
    };
    bench.settings().expect("open").key_event(press.clone());
    assert_eq!(bench.ran(), given(&row, "Primary+Shift+K", false));
    // Held on, the keys just given run nothing; let go and pressed again, they do.
    bench.settings().expect("open").key_event(held);
    assert_eq!(bench.ran(), []);
    bench.settings().expect("open").key_event(release.clone());
    assert_eq!(bench.ran(), []);
    assert_eq!(row_shown(&mut bench, &row), idle());
    assert_eq!(
        bench.session().shortcuts().row(&row).expect("its row").keys,
        Some(read("Primary+Shift+K"))
    );

    // By its place under a Russian layout.
    wait(&mut bench, &row);
    for event in chord_strokes(read("H")) {
        let key = Logical::Character("р".into());
        bench
            .settings()
            .expect("open")
            .key_event(KeyboardEvent { key, ..event });
    }
    assert_eq!(bench.ran(), given(&row, "H", false));

    wait(&mut bench, &row);
    assert_eq!(in_settings(&mut bench, "Escape"), []);
    assert_eq!(row_shown(&mut bench, &row), idle());

    // Refused, it waits on; the release of Enter presses nothing.
    wait(&mut bench, &row);
    let refusal = |bench: &Bench, keys: &str| {
        let why = bench.session().shortcuts().refusal(&row, read(keys));
        let texts = bench.shell.texts();
        let why = why.expect("refused").text();
        texts.get(&Language::new("en"), &why, &[]).expect("a text")
    };
    for keys in ["Enter", "Space", "Tab", "Alt+K"] {
        let why = refusal(&bench, keys);
        assert_eq!(in_settings(&mut bench, keys), [], "{keys}");
        assert_eq!(row_shown(&mut bench, &row), waiting(Some(&why)), "{keys}");
    }
    let [press, release] = chord_strokes(read("Enter"));
    bench.settings().expect("open").key_event(press);
    in_settings(&mut bench, "Escape");
    bench.settings().expect("open").key_event(release);
    assert_eq!(
        row_shown(&mut bench, &row),
        idle(),
        "Enter let go after the wait"
    );

    wait(&mut bench, &row);
    assert_eq!(in_settings(&mut bench, "Backspace"), given(&row, "", false));
    assert_eq!(row_shown(&mut bench, &row), idle());

    // The focus lost: to a field, to another row, and with the window's keys.
    wait(&mut bench, &row);
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let area = find_area(harness, state).0;
    harness.render_root().focus_on(Some(area));
    harness.edit_widget(settings_window::SCROLL, |_| {});
    settings.settle_all();
    assert_eq!(row_shown(&mut bench, &row).waits, None);
    wait(&mut bench, &row);
    let other = RowId::command(TURN_CLOCKWISE.as_str());
    wait(&mut bench, &other);
    assert_eq!(row_shown(&mut bench, &row).waits, None);
    assert_eq!(row_shown(&mut bench, &other), waiting(None));
    let mut settings = bench.settings().expect("open");
    let away = TextEvent::WindowFocusChange(false);
    settings.parts().0.process_text_event(away);
    settings.settle_all();
    assert_eq!(row_shown(&mut bench, &other), idle());
    assert_eq!(bench.ran(), []);
}

/// Test 16: keys of another row ask; Use Here by Enter takes them, Escape cancels, another chord is
/// a new try, and so does ↺ whose first keys another row took. Defects: the focus left nowhere; a
/// chord that answers the question of the one before it.
#[test]
fn taken_keys_ask() {
    let (mut bench, _file) = inks_bench(1200, 750);
    bench.shell.session_mut().set_platform(Platform::Linux);
    open_tab(&mut bench);
    let row = RowId::tool(HAND);
    let clockwise = RowId::command(TURN_CLOCKWISE.as_str());
    let standard = |bench: &Bench, row: &RowId| {
        let row = bench.session().shortcuts().row(row).expect("a row").clone();
        row.standard.expect("its keys").to_string()
    };
    let turn = standard(&bench, &clockwise);
    let asks = |keys: &str, of: &str| {
        let keys = chord_text(read(keys), Platform::Linux);
        RowShown {
            strip: Some(format!("{keys} belongs to {of}.")),
            waits: Some(keys),
            focus: "yes",
        }
    };
    wait(&mut bench, &row);
    assert_eq!(in_settings(&mut bench, &turn), []);
    assert_eq!(row_shown(&mut bench, &row), asks(&turn, "Rotate Clockwise"));

    let zoom = standard(&bench, &RowId::tool(MAGNIFIER));
    assert_eq!(in_settings(&mut bench, &zoom), []);
    assert_eq!(row_shown(&mut bench, &row), asks(&zoom, "Magnifier"));
    assert_eq!(in_settings(&mut bench, "Escape"), []);
    assert_eq!(row_shown(&mut bench, &row), idle());

    wait(&mut bench, &row);
    in_settings(&mut bench, &turn);
    assert_eq!(in_settings(&mut bench, "Enter"), given(&row, &turn, true));
    assert_eq!(row_shown(&mut bench, &row), idle());
    let keys = |bench: &Bench, row: &RowId| {
        let row = bench.session().shortcuts().row(row).expect("a row").clone();
        row.keys.map(|keys| keys.to_string())
    };
    assert_eq!(keys(&bench, &row), Some(turn.clone()));
    assert_eq!(keys(&bench, &clockwise), None);

    // ↺ of the row that lost them.
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let back = state
        .page
        .as_ref()
        .expect("it shows")
        .back(harness, &clockwise);
    click(&mut bench, back);
    assert_eq!(bench.ran(), []);
    assert_eq!(row_shown(&mut bench, &clockwise), asks(&turn, "Hand"));
    let ran = in_settings(&mut bench, "Enter");
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(keys(&bench, &clockwise), Some(turn));
    assert_eq!(keys(&bench, &row), None);
    assert_eq!(row_shown(&mut bench, &clockwise), idle());
}

/// The bar's drop-down or field, Duplicate, Rename…, Delete, Import…, Export….
fn bar(bench: &mut Bench) -> [WidgetId; 6] {
    let mut settings = bench.settings().expect("open");
    let (_, state) = settings.parts();
    state.page.as_ref().expect("the tab shows").bar()
}

fn click_bar(bench: &mut Bench, part: usize) -> Vec<Invocation> {
    let widget = bar(bench)[part];
    click(bench, widget);
    bench.ran()
}

fn asked(bench: &mut Bench) -> Option<[WidgetId; 2]> {
    let mut settings = bench.settings().expect("open");
    let (_, state) = settings.parts();
    state.page.as_ref().expect("the tab shows").asked()
}

/// The focus, by its place in the bar.
fn in_bar(bench: &mut Bench) -> Option<usize> {
    let parts = bar(bench);
    let mut settings = bench.settings().expect("open");
    let focused = settings.parts().0.focused_widget_id();
    parts.iter().position(|part| Some(*part) == focused)
}

/// Test 19: the bar of the sets: a set chosen in the drop-down, renamed by Enter and by leaving the
/// field and not by Escape; Delete asks for a set with entries and for an empty one does not.
/// Defects: a name lost by a click elsewhere, or taken by Escape; work deleted with no question.
#[test]
fn the_bar_of_the_sets() {
    let (mut bench, _file) = inks_bench(1200, 750);
    open_tab(&mut bench);
    let chosen = |bench: &Bench| bench.session().key_set().map(|set| set.name);
    let bare = |id: &str| vec![Invocation::bare(id)];
    let rename = |name: &str| {
        let id = KEYS_RENAME.as_str().to_string();
        let settings = json!({ "name": name });
        vec![Invocation { id, settings }]
    };
    give(&mut bench, &RowId::tool(HAND), "H");
    assert_eq!(chosen(&bench).as_deref(), Some("My Set"));

    assert_eq!(click_bar(&mut bench, 1), bare(KEYS_DUPLICATE.as_str()));
    assert_eq!(in_bar(&mut bench), Some(1));
    let copy = chosen(&bench).expect("the copy");
    assert_ne!(copy, "My Set");

    assert_eq!(click_bar(&mut bench, 2), []);
    bench.settings().expect("open").type_text("Left");
    assert_eq!(in_settings(&mut bench, "Escape"), []);
    assert_eq!(chosen(&bench), Some(copy));
    assert_eq!(in_bar(&mut bench), Some(0), "the drop-down again");
    click_bar(&mut bench, 2);
    bench.settings().expect("open").type_text("Left");
    assert_eq!(in_settings(&mut bench, "Enter"), rename("Left"));
    assert_eq!(chosen(&bench).as_deref(), Some("Left"));
    assert_eq!(in_bar(&mut bench), Some(0));
    click_bar(&mut bench, 2);
    bench.settings().expect("open").type_text("Right");
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let area = find_area(harness, state).0;
    harness.render_root().focus_on(Some(area));
    harness.edit_widget(settings_window::SCROLL, |_| {});
    settings.settle_all();
    assert_eq!(bench.ran(), rename("Right"));
    assert_eq!(chosen(&bench).as_deref(), Some("Right"));
    assert_eq!(
        field(&mut bench),
        (String::new(), true),
        "the focus where it went"
    );

    // The list by its keys: the set above the chosen one, then Standard past a caption.
    let set = |id: &str| {
        let settings = json!({ "id": id });
        let id = KEYS_SET.as_str().to_string();
        vec![Invocation { id, settings }]
    };
    let mine = bench.session().key_sets()[0].id.clone();
    let choose = |bench: &mut Bench, keys: &[&str]| {
        let choice = bar(bench)[0];
        let mut settings = bench.settings().expect("open");
        settings.parts().0.render_root().focus_on(Some(choice));
        in_settings(bench, "Space");
        let ran = keys.iter().map(|keys| in_settings(bench, keys));
        ran.last().expect("a key")
    };
    assert_eq!(choose(&mut bench, &["Up", "Enter"]), set(&mine));
    assert_eq!(chosen(&bench).as_deref(), Some("My Set"));
    assert_eq!(in_bar(&mut bench), Some(0));

    assert_eq!(click_bar(&mut bench, 3), []);
    assert!(asked(&mut bench).is_some());
    assert_eq!(in_settings(&mut bench, "Escape"), []);
    assert_eq!(asked(&mut bench), None);
    assert_eq!(in_bar(&mut bench), Some(3));
    click_bar(&mut bench, 3);
    let [yes, _] = asked(&mut bench).expect("the question");
    click(&mut bench, yes);
    assert_eq!(bench.ran(), bare(KEYS_DELETE.as_str()));
    assert_eq!(chosen(&bench), None);
    assert_eq!(asked(&mut bench), None);
    assert_eq!(in_bar(&mut bench), Some(0));
    // Nothing of a ready set is renamed, deleted or exported.
    for part in 0..6 {
        let widget = bar(&mut bench)[part];
        let mut settings = bench.settings().expect("open");
        let (harness, _) = settings.parts();
        let widget = harness.get_widget_with_id(widget);
        let own = [2, 3, 5].contains(&part);
        assert_eq!(widget.ctx().is_disabled(), own, "{part}");
    }

    let right = bench.session().key_sets()[0].id.clone();
    // Past the three other ready sets.
    let down = ["Down", "Down", "Down", "Down", "Enter"];
    assert_eq!(choose(&mut bench, &down), set(&right));
    let up = ["Up", "Up", "Up", "Up", "Enter"];
    assert_eq!(choose(&mut bench, &up), set(STANDARD));
    click_bar(&mut bench, 1);
    assert!(!bench.session().key_set().expect("a copy").filled);
    assert_eq!(click_bar(&mut bench, 3), bare(KEYS_DELETE.as_str()));
    assert_eq!(asked(&mut bench), None);

    // A set's file: both buttons ask by the system's dialogs.
    click_bar(&mut bench, 1);
    bench.asked();
    assert_eq!(click_bar(&mut bench, 5), bare(KEYS_EXPORT.as_str()));
    let id = bench.session().key_set().expect("the copy").id;
    let window = bench.window();
    let export = WindowRequest::SaveFile {
        window,
        invocation: Invocation {
            id: KEYS_EXPORT.as_str().to_string(),
            settings: json!({ "id": id }),
        },
        key: "path",
        name: "ifpdf-view-keys-My Set.json".to_string(),
    };
    assert_eq!(bench.asked(), [export]);
    assert_eq!(click_bar(&mut bench, 4), bare(KEYS_IMPORT.as_str()));
    let import = WindowRequest::OpenFile {
        window,
        invocation: Invocation::bare(KEYS_IMPORT.as_str()),
        key: "path",
        extensions: &["json"],
        several: false,
    };
    assert_eq!(bench.asked(), [import]);

    // The ready sets: in their order before the own ones, and not the person's own.
    let mut ids = [
        STANDARD,
        "prepress-viewer",
        "prepress-editor",
        "tool-letters",
    ]
    .map(String::from)
    .to_vec();
    ids.extend(bench.session().key_sets().into_iter().map(|set| set.id));
    let viewer = json!({ "id": "prepress-viewer" });
    bench.run(KEYS_SET.as_str(), json!({ "id": STANDARD }));
    bench.ran();
    bench.run(KEYS_SET.as_str(), viewer.clone());
    bench.ran();
    let (shown, listed_ids, off) = the_choice(&mut bench);
    assert_eq!(shown, "Prepress Viewer");
    assert_eq!(listed_ids, ids);
    assert_eq!(off, [2, 3, 5]);
    assert_eq!(with_back(&mut bench), Vec::<String>::new());
    let second = (
        "Zoom In, second keys".to_string(),
        Some((Some("F5".to_string()), false)),
    );
    assert!(listed(&mut bench).contains(&second));

    // A copy has the same map: the list tells it from the ready set at once.
    let map = Arc::clone(bench.session().shortcuts());
    let entries: Vec<String> = (map.rows().iter())
        .filter(|row| row.changed())
        .map(|row| {
            let texts = bench.shell.texts();
            (row.id).name(texts, &Language::new("en"), map.platform(), "ifPDF View")
        })
        .collect();
    assert!(entries.len() > 20, "{entries:?}");
    click_bar(&mut bench, 1);
    assert!(chosen(&bench).is_some());
    assert!(Arc::ptr_eq(&map, bench.session().shortcuts()));
    assert_eq!(with_back(&mut bench), entries);
    bench.run(KEYS_SET.as_str(), viewer);
    bench.ran();
    assert_eq!(with_back(&mut bench), Vec::<String>::new());

    // The first change makes another own set in the list's place.
    let place = |bench: &mut Bench| {
        let mut settings = bench.settings().expect("open");
        let (harness, state) = settings.parts();
        let page = state.page.as_ref().expect("the tab shows");
        let widgets: Vec<_> = page.widgets().collect();
        let offset = harness.edit_widget(settings_window::SCROLL, |s| s.widget.offset());
        (offset, widgets)
    };
    let last = RowId::command(TURN_CLOCKWISE.as_str());
    {
        let mut settings = bench.settings().expect("open");
        let (harness, state) = settings.parts();
        let page = state.page.as_ref().expect("the tab shows");
        let cell = shortcuts_page::cell(harness, page, &last).expect("its row");
        harness.render_root().focus_on(Some(cell));
        harness.edit_widget(settings_window::SCROLL, |_| {});
        settings.settle_all();
    }
    let before = place(&mut bench);
    assert!(before.0 > 0.0, "scrolled");
    let own = bench.session().key_sets().len();
    give(&mut bench, &RowId::tool(TAPE), "Primary+Shift+K");
    assert_eq!(bench.session().key_sets().len(), own + 1);
    assert_eq!(place(&mut bench), before);
    assert_eq!(with_back(&mut bench).len(), entries.len() + 1);
}

/// What the drop-down shows, the ids of its rows, and the places in the bar of what is off.
fn the_choice(bench: &mut Bench) -> (String, Vec<String>, Vec<usize>) {
    let parts = bar(bench);
    let mut settings = bench.settings().expect("open");
    let (harness, _) = settings.parts();
    harness.redraw();
    let node = NodeId::from(parts[0]);
    let node = (harness.access_tree().state()).node_by_tree_local_id(node, TreeId::ROOT);
    let shown = node.and_then(|node| node.data().value().map(str::to_string));
    let choice = harness.get_widget_with_id(parts[0]);
    let choice = choice.downcast::<ComboBox>().expect("the drop-down");
    let ids = (crate::testing::listed(choice.inner()).into_iter())
        .filter_map(|(_, run)| run.settings["id"].as_str().map(str::to_string))
        .collect();
    let off = (parts.iter().enumerate())
        .filter(|(_, part)| harness.get_widget_with_id(**part).ctx().is_disabled())
        .map(|(at, _)| at)
        .collect();
    (shown.expect("its words"), ids, off)
}

/// The names of the listed rows whose keys are shown as the person's own, with ↺.
fn with_back(bench: &mut Bench) -> Vec<String> {
    let rows = listed(bench).into_iter();
    rows.filter(|(_, row)| matches!(row, Some((_, true))))
        .map(|(name, _)| name)
        .collect()
}

/// The words of the note on a set's file and its OK.
fn told(bench: &mut Bench) -> Option<(String, WidgetId)> {
    let mut settings = bench.settings().expect("open");
    let (_, state) = settings.parts();
    state.page.as_ref().expect("the tab shows").told()
}

/// Runs the export or the import `id` with `path`, as the dialog's answer does, and waits for it.
fn carry(bench: &mut Bench, id: &str, path: &std::path::Path) {
    bench.run(id, json!({ "path": path.to_str().expect("a path") }));
    bench.ran();
}

/// A set's file named `name` with the `keys`.
fn key_file(name: &str, keys: &serde_json::Value) -> File {
    let file = json!({ "format": "ifpdf-view-keys", "version": 1, "name": "Mine", "keys": keys });
    File::named("key-set-strip", name, file.to_string().as_bytes())
}

/// A set of which five of six have no effect on Linux: Ctrl+Alt with a letter types on many
/// keyboards, and is refused but on macOS.
fn lossy() -> File {
    let keys = json!([
        { "command": MIRROR.as_str(), "keys": "Primary+Alt+K" },
        { "tool": TAPE, "keys": "Primary+Alt+J" },
        { "tool": HAND, "keys": "H" },
        { "command": TURN_CLOCKWISE.as_str(), "keys": "Primary+Alt+L" },
        { "command": PLACE_NEXT.as_str(), "keys": "Primary+Alt+G" },
        { "command": "view.of.tomorrow", "keys": "F6" },
    ]);
    key_file("lossy.json", &keys)
}





#[test]
fn the_strip_tells_of_a_file() {
    let (mut bench, _file) = inks_bench(1200, 750);
    bench.shell.session_mut().set_platform(Platform::Linux);
    open_tab(&mut bench);
    let lossy = lossy();
    let import = KEYS_IMPORT.as_str();
    let says =
        "5 of 6 shortcuts do not work here: Mirror, Tape Measure, Rotate Clockwise and 2 more";

    carry(&mut bench, import, lossy.path());
    let (text, ok) = told(&mut bench).expect("a note");
    assert_eq!(text, says);
    assert_eq!(in_bar(&mut bench), None, "it takes no focus");
    click(&mut bench, ok);
    assert_eq!(told(&mut bench), None);
    assert_eq!(in_bar(&mut bench), Some(0));
    carry(&mut bench, import, lossy.path());
    assert!(told(&mut bench).is_some());
    bench.run(KEYS_SET.as_str(), json!({ "id": "standard" }));
    assert_eq!(told(&mut bench), None, "another set");
    carry(&mut bench, import, lossy.path());
    assert!(told(&mut bench).is_some());
    click_bar(&mut bench, 1);
    assert_eq!(told(&mut bench), None, "a press on Duplicate");

    // It waits for the answer to the question.
    click_bar(&mut bench, 3);
    let question = asked(&mut bench).expect("the question");
    let bad = File::named("key-set-strip", "bad.json", b"{}");
    carry(&mut bench, import, bad.path());
    assert_eq!(asked(&mut bench), Some(question));
    assert_eq!(told(&mut bench), None);
    click(&mut bench, question[0]);
    let form = "bad.json is not a set of keys saved by ifPDF View.";
    let text = told(&mut bench).map(|(text, _)| text);
    assert_eq!(text.as_deref(), Some(form));

    // A failure while Settings is closed is told as it opens, once.
    let good = key_file("good.json", &json!([{ "tool": HAND, "keys": "H" }]));
    carry(&mut bench, import, good.path());
    bench.settings().expect("open").close();
    carry(
        &mut bench,
        KEYS_EXPORT.as_str(),
        &bad.path().join("keys.json"),
    );
    assert_eq!(bench.message(), None, "the strip's alone");
    open_tab(&mut bench);
    let (text, ok) = told(&mut bench).expect("the failure");
    assert!(text.starts_with("The set of keys is not saved: "), "{text}");
    click(&mut bench, ok);
    for _ in 0..2 {
        bench.settings().expect("open").close();
        open_tab(&mut bench);
        assert_eq!(told(&mut bench), None);
        // Seen and not put away, it goes with the window too.
        carry(&mut bench, import, bad.path());
        assert!(told(&mut bench).is_some());
    }

    // The counts agree with their words.
    let mirror = [RowId::command(MIRROR.as_str())];
    let say = |language: &str, idle: usize, of: usize, rows: &[RowId]| {
        let rows = rows.to_vec();
        let note = KeysNote::Idle { idle, of, rows };
        let language = Language::new(language.to_string());
        shortcuts_page::note_text(bench.shell.texts(), &language, &note, Platform::Linux, "")
    };
    for (told, text) in [
        (
            say("en", 1, 1, &mirror),
            "1 of 1 shortcut does not work here: Mirror",
        ),
        (
            say("en", 1, 9, &[]),
            "1 of 9 shortcuts is for a command this program does not have",
        ),
        (
            say("ru", 21, 21, &mirror),
            "Здесь не работает 21 из 21 сочетания: Зеркально и ещё 20",
        ),
        (
            say("ru", 2, 14, &[]),
            "2 из 14 сочетаний относятся к командам, которых в этой программе нет",
        ),
    ] {
        assert_eq!(told, text);
    }
}

/// The focus in the find field, as Tab brings it.
fn focus_find(bench: &mut Bench) {
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let area = find_area(harness, state).0;
    harness.render_root().focus_on(Some(area));
    harness.edit_widget(settings_window::SCROLL, |_| {});
    settings.settle_all();
}

/// the wheel set from elsewhere keeps the search, the place in the list, a waiting cell
/// and the focus in the page of the keys, and the mouse's part shows what was chosen. Defects:
/// the page made anew with the rows; the list scrolled to the cell again.
#[test]
fn a_choice_of_the_wheel_leaves_the_keys() {
    let (mut bench, _file) = inks_bench(1200, 750);
    open_tab(&mut bench);
    let wheel = |held: &str, does: &str| Invocation {
        id: "app.wheel".to_string(),
        settings: json!({ "held": held, "does": does }),
    };
    let place = |bench: &mut Bench| {
        let mut settings = bench.settings().expect("open");
        let (harness, _) = settings.parts();
        harness.edit_widget(settings_window::SCROLL, |scroll| scroll.widget.offset())
    };

    focus_find(&mut bench);
    bench.settings().expect("open").type_text("o");
    let found = names(&mut bench);
    // The waiting cell scrolled out of sight.
    let row = RowId::command(TURN_CLOCKWISE.as_str());
    wait(&mut bench, &row);
    let mut settings = bench.settings().expect("open");
    let (harness, _) = settings.parts();
    harness.edit_widget(settings_window::SCROLL, |mut scroll| {
        Scroll::to_top(&mut scroll);
    });
    settings.settle_all();
    assert_eq!(place(&mut bench), 0.0);
    for (held, does) in [("none", "pages"), ("shift", "zoom"), ("primary", "pages")] {
        bench.run("app.wheel", json!({ "held": held, "does": does }));
        bench.ran();
    }
    assert_eq!(row_shown(&mut bench, &row), waiting(None));
    assert_eq!(place(&mut bench), 0.0, "the list stays");
    assert_eq!(names(&mut bench), found);
    assert_eq!(field(&mut bench).0, "o");
    // The wait goes on.
    let taken = in_settings(&mut bench, "Primary+Shift+K");
    assert_eq!(taken, given(&row, "Primary+Shift+K", false));
    // The rows show what was chosen.
    let [_, mouse] = halves(&mut bench);
    click(&mut bench, mouse);
    let mut settings = bench.settings().expect("open");
    for (held, does) in [("none", "pages"), ("shift", "zoom"), ("primary", "pages")] {
        for one in ["zoom", "pages"] {
            let run = wheel(held, one);
            let (harness, state) = settings.parts();
            let (segment, _) = (state.bound())
                .find(|(_, bound)| **bound == Bound::Run(run.clone()))
                .expect("a choice of the wheel");
            harness.redraw();
            let tree = harness.access_tree();
            let node = (tree.state()).node_by_tree_local_id(NodeId::from(segment), TreeId::ROOT);
            let on = node.expect("a node").data().toggled() == Some(Toggled::True);
            assert_eq!(on, one == does, "{held}: {one}");
        }
    }
}

/// the part chosen is the program's: the window closed and opened again shows it.
#[test]
fn the_part_outlives_the_window() {
    let (mut bench, _file) = inks_bench(1200, 750);
    open_tab(&mut bench);
    let [_, mouse] = halves(&mut bench);
    click(&mut bench, mouse);
    bench.settings().expect("open").close();
    open_tab(&mut bench);
    let mut settings = bench.settings().expect("open");
    assert!(
        settings.parts().1.page.is_none(),
        "Mouse, with no list of keys"
    );
}

/// a part chosen in the switch ends what the other one had in hand: a waiting for a key,
/// and the find field's text, as another tab does.
#[test]
fn a_part_ends_a_waiting() {
    let (mut bench, _file) = inks_bench(1200, 750);
    bench.shell.session_mut().set_platform(Platform::Linux);
    open_tab(&mut bench);
    let row = RowId::tool(HAND);
    let after_a_tab = {
        focus_find(&mut bench);
        bench.settings().expect("open").type_text("a");
        bench.run("app.settings", json!({ "tab": "view" }));
        bench.run("app.settings", json!({ "tab": "controls" }));
        bench.ran();
        field(&mut bench).0
    };
    focus_find(&mut bench);
    bench.settings().expect("open").type_text("a");
    wait(&mut bench, &row);
    let [_, mouse] = halves(&mut bench);
    click(&mut bench, mouse);
    // The keys of a waiting cell would be taken; Mouse has none.
    assert_eq!(in_settings(&mut bench, "Primary+Shift+K"), []);
    let [keyboard, _] = halves(&mut bench);
    click(&mut bench, keyboard);
    assert_eq!(field(&mut bench).0, after_a_tab);
    assert_eq!(in_settings(&mut bench, "Primary+Shift+K"), []);
    assert_eq!(row_shown(&mut bench, &row).waits, None);
}

/// a change of the keys leaves the open list of the sets open and shows once it closes.
/// Defect: the bar made anew under the list.
#[test]
fn a_change_of_the_keys_leaves_the_open_list() {
    let (mut bench, _file) = inks_bench(1200, 750);
    open_tab(&mut bench);
    let list = |bench: &mut Bench| {
        let choice = bar(bench)[0];
        let mut settings = bench.settings().expect("open");
        let (harness, _) = settings.parts();
        harness.edit_widget_with_id(choice, |mut choice| {
            choice.downcast::<ComboBox>().widget.list()
        })
    };
    let own = |bench: &mut Bench| {
        let rename = bar(bench)[2];
        let mut settings = bench.settings().expect("open");
        let (harness, _) = settings.parts();
        !harness.get_widget_with_id(rename).ctx().is_disabled()
    };
    let choice = bar(&mut bench)[0];
    let mut settings = bench.settings().expect("open");
    settings.parts().0.render_root().focus_on(Some(choice));
    in_settings(&mut bench, "Space");
    let opened = list(&mut bench);
    assert!(opened.is_some());
    give(&mut bench, &RowId::tool(HAND), "H");
    assert_eq!(list(&mut bench), opened);
    assert!(!own(&mut bench), "the bar waits");
    in_settings(&mut bench, "Escape");
    bench.settle();
    assert_eq!(list(&mut bench), None);
    assert!(own(&mut bench), "the new set");
}

/// Tab goes through the switch, then the part shown: the page of the keys from its bar
/// down, or the mouse's rows with the note's icon after the first one's name.
#[test]
fn tab_goes_from_the_switch_to_the_part() {
    let (mut bench, _file) = inks_bench(1200, 750);
    open_tab(&mut bench);
    let [_, mouse] = halves(&mut bench);
    let switch = bench.settings().expect("open").parts().1.switch();
    let switch = switch.expect("the tab shows");
    let went = |bench: &mut Bench, many: usize| {
        let mut settings = bench.settings().expect("open");
        settings.parts().0.render_root().focus_on(Some(switch));
        let mut went = Vec::new();
        for _ in 0..many {
            let mut settings = bench.settings().expect("open");
            went.extend(settings.parts().0.focused_widget_id());
            in_settings(bench, "Tab");
        }
        went
    };
    let [choice, duplicate, _, _, import, _] = bar(&mut bench);
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let page = state.page.as_ref().expect("the tab shows");
    let cell = page.shown(harness, &RowId::tool(HAND)).cell;
    let find = find_area(harness, state).0;
    let list = harness.edit_widget(settings_window::SCROLL, |scroll| scroll.ctx.widget_id());
    let expected = [switch, choice, duplicate, import, find, list, cell];
    assert_eq!(went(&mut bench, expected.len()), expected);

    click(&mut bench, mouse);
    let mut settings = bench.settings().expect("open");
    let (_, state) = settings.parts();
    let icon = (state.bound()).find(|(_, bound)| **bound == Bound::Explain);
    let icon = icon.expect("the note's icon").0;
    let choices: Vec<_> = (state.bound())
        .filter(|(_, bound)| **bound == Bound::Choice)
        .map(|(id, _)| id)
        .collect();
    assert!(!choices.is_empty());
    // The box the rows scroll in, then the first row's icon before its choices, though the
    // bindings have it after them.
    let expected = [&[switch, list, icon][..], &choices[..]].concat();
    assert_eq!(went(&mut bench, expected.len()), expected);
}

/// The tab in `language` with the keys of Linux, whatever system the test runs on: the pictures'
/// font has no signs of macOS.
fn pictured(language: &str) -> Bench {
    let (mut bench, _file) = inks_bench(1200, 750);
    bench.shell.session_mut().set_platform(Platform::Linux);
    bench.run("app.language", json!({ "language": language }));
    open_tab(&mut bench);
    bench
}

/// The tab's two parts in English and in Russian, for a person to look at.
#[test]
fn the_tab_pictured() {
    for (language, tail) in LANGUAGES {
        let mut bench = pictured(language);
        let mut settings = bench.settings().expect("open");
        let (harness, _) = settings.parts();
        let name = format!("settings_16_controls{tail}");
        assert_render_snapshot!(harness, &name);
        bench.run(KEYS_SET.as_str(), json!({ "id": "prepress-viewer" }));
        bench.ran();
        let mut settings = bench.settings().expect("open");
        let (harness, _) = settings.parts();
        let name = format!("settings_23_shortcuts_ready{tail}");
        assert_render_snapshot!(harness, &name);
        let [_, mouse] = halves(&mut bench);
        click(&mut bench, mouse);
        let mut settings = bench.settings().expect("open");
        let (harness, _) = settings.parts();
        // The focus ring of the press is not the tab's look.
        harness.render_root().focus_on(None);
        harness.edit_widget(settings_window::SCROLL, |_| {});
        let name = format!("settings_21_controls_mouse{tail}");
        assert_render_snapshot!(harness, &name);
    }
}

/// both parts end where the switch and the find field do, the set's list over its line and
/// Export… under it, and Duplicate begins where they do; the wheel's choices stand in the same columns, the last one taking the rest;
/// every name is in one line, in either language, on every system, narrow and wide.
#[test]
fn the_parts_end_at_one_edge() {
    let boxed = |harness: &TestHarness<SettingsRoot>, id: WidgetId| {
        let widget = harness.get_widget_with_id(id);
        (widget.ctx().window_transform()).transform_rect_bbox(widget.ctx().border_box())
    };
    for (language, _) in LANGUAGES {
        for system in SYSTEMS {
            for wide in [settings_window::SIZE.0, settings_window::WIDER] {
                let mut bench = pictured(language);
                bench.shell.session_mut().set_platform(system);
                let _ = bench.ran();
                {
                    let mut settings = bench.settings().expect("open");
                    let (harness, _) = settings.parts();
                    let size = PhysicalSize::new(wide as u32, settings_window::SIZE.1 as u32);
                    harness.process_window_event(WindowEvent::Resize(size));
                    settings.settle_all();
                }
                let [choice, duplicate, .., export] = bar(&mut bench);
                let case = format!("{language} {system:?} {wide}");
                let halves = halves(&mut bench);
                let mut settings = bench.settings().expect("open");
                let (harness, state) = settings.parts();
                let switch = state.switch().expect("the tab shows");
                let edge = boxed(harness, switch).x1;
                assert!((edge - (wide - 18.0)).abs() < 1.0, "{case}: {edge}");
                let [left, right] = halves.map(|half| boxed(harness, half));
                // Halves to a pixel, which the borders they share take.
                assert!((left.width() - right.width()).abs() <= 1.0, "{case}");
                let page = state.page.as_ref().expect("the tab shows");
                let find = page.find();
                let hand = page.widget(&RowId::tool(HAND));
                for one in [find, choice, export, hand] {
                    let x1 = boxed(harness, one).x1;
                    assert!((x1 - edge).abs() < 1.0, "{case}: {x1} against {edge}");
                }
                let x0 = boxed(harness, duplicate).x0;
                assert!((x0 - left.x0).abs() < 1.0, "{case}: {x0} against {left}");
                // The list draws across its place: its chevron ends where its box does.
                let parts: Vec<_> = (harness.get_widget_with_id(choice).children().iter())
                    .map(|part| part.id())
                    .collect();
                let chevron = parts.iter().map(|part| boxed(harness, *part).x1);
                let chevron = chevron.fold(0.0, f64::max);
                let listed = boxed(harness, choice).x1;
                assert!(
                    (chevron - listed).abs() <= 1.0,
                    "{case}: {chevron} {listed}"
                );

                click(&mut bench, halves[1]);
                let mut settings = bench.settings().expect("open");
                let (harness, state) = settings.parts();
                let rows: Vec<Vec<_>> = (state.bound())
                    .filter(|(_, bound)| **bound == Bound::Choice)
                    .map(|(id, _)| {
                        let row = harness.get_widget_with_id(id);
                        row.children().iter().map(|one| one.id()).collect()
                    })
                    .collect();
                assert_eq!(rows.len(), 3, "{case}");
                let columns: Vec<Vec<_>> = (rows.iter())
                    .map(|row| row.iter().map(|one| boxed(harness, *one)).collect())
                    .collect();
                for row in &columns {
                    let x1 = row.last().expect("a choice").x1;
                    assert!((x1 - edge).abs() < 1.0, "{case}: {x1} against {edge}");
                }
                for at in 0..4 {
                    let x0 = columns[0][at].x0;
                    for row in &columns {
                        assert!((row[at].x0 - x0).abs() < 1.0, "{case}: column {at}");
                        // The last one of the first row takes the rest, narrower ones elsewhere.
                        if at < 3 {
                            assert!((row[at].x1 - columns[0][at].x1).abs() < 1.0, "{case}");
                        }
                    }
                }
                let mut texts = Vec::new();
                one_line(harness.root_widget().as_dyn(), &mut texts);
                assert!(texts.is_empty(), "{case}: {texts:?}");
            }
        }
    }
}

/// the bar of the list, over the switch's padding, is still taken and dragged.
#[test]
fn the_overlaid_bar_is_dragged() {
    let (mut bench, _file) = inks_bench(1200, 750);
    open_tab(&mut bench);
    let mut settings = bench.settings().expect("open");
    let (harness, _) = settings.parts();
    let (at, offset) = harness.edit_widget(settings_window::SCROLL, |scroll| {
        let thumb = scroll.widget.thumb().expect("the bar is shown");
        let at = scroll.ctx.window_transform() * thumb.center();
        (at, scroll.widget.offset())
    });
    assert_eq!(offset, 0.0);
    harness.mouse_move(at);
    let lit = harness.edit_widget(settings_window::SCROLL, |scroll| scroll.widget.near());
    assert!(lit, "the thumb is not lit under the pointer");
    testing::drag_from(harness, at, Vec2::new(0.0, 100.0));
    let offset = harness.edit_widget(settings_window::SCROLL, |scroll| scroll.widget.offset());
    assert!(offset > 0.0, "the list stays");
}

/// The labels of the tree more than one line high.
fn one_line(widget: WidgetRef<'_, dyn Widget>, out: &mut Vec<String>) {
    if let Some(label) = widget.downcast::<Label>()
        && label.ctx().border_box().height() > 24.0
    {
        out.push(label.inner().text().to_string());
    }
    for child in widget.children() {
        one_line(child, out);
    }
}

/// The tab as a row waits, as it asks about taken keys, with the list of the sets open, and after an
/// import that lost keys.
#[test]
fn the_states_of_the_tab_pictured() {
    let picture = |bench: &mut Bench, name: &str| {
        let mut settings = bench.settings().expect("open");
        let (harness, _) = settings.parts();
        assert_render_snapshot!(harness, name);
    };
    for (language, tail) in LANGUAGES {
        let mut bench = pictured(language);
        give(&mut bench, &RowId::tool(HAND), "H");
        wait(&mut bench, &RowId::tool(TAPE));
        let name = |state: &str| format!("settings_{state}{tail}");
        picture(&mut bench, &name("17_shortcuts_waiting"));
        in_settings(&mut bench, "Primary+R");
        picture(&mut bench, &name("18_shortcuts_taken"));
        in_settings(&mut bench, "Escape");
        let choice = bar(&mut bench)[0];
        let mut settings = bench.settings().expect("open");
        settings.parts().0.render_root().focus_on(Some(choice));
        in_settings(&mut bench, "Space");
        picture(&mut bench, &name("19_shortcuts_sets"));
        in_settings(&mut bench, "Escape");
        carry(&mut bench, KEYS_IMPORT.as_str(), lossy().path());
        picture(&mut bench, &name("22_shortcuts_import"));
    }
}

/// Test 20: what a screen reader hears of the tab: a cell, ↺, a caption, a fixed row with its
/// reason, and the strip, which is told as it comes.
#[test]
fn the_names_of_the_tab() {
    let (mut bench, _file) = inks_bench(1200, 750);
    bench.shell.session_mut().set_platform(Platform::Linux);
    open_tab(&mut bench);
    let clockwise = RowId::command(TURN_CLOCKWISE.as_str());
    let first = bench
        .session()
        .shortcuts()
        .of_command(TURN_CLOCKWISE.as_str());
    let first = chord_text(first.expect("its keys"), Platform::Linux);
    give(&mut bench, &clockwise, "F6");
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    assert_eq!(texts_named(harness).len(), 1, "the field that finds");
    let page = state.page.as_ref().expect("the tab shows");
    let [cell, back] = [
        page.shown(harness, &clockwise).cell,
        page.back(harness, &clockwise),
    ];
    let hand = page.shown(harness, &RowId::tool(HAND)).cell;
    let [.., import, export] = page.bar();
    for (button, said) in [(import, "Import…"), (export, "Export…")] {
        assert_eq!(heard(harness, button), (Role::Button, said.to_string()));
    }
    assert_eq!(
        heard(harness, cell),
        (Role::Button, "Rotate Clockwise, F6".to_string())
    );
    let said = format!("Rotate Clockwise, back to {first}");
    assert_eq!(heard(harness, back), (Role::Button, said));
    assert_eq!(
        heard(harness, hand),
        (Role::Button, "Hand, no keys".to_string())
    );
    let caption = page.widgets().next().expect("a caption");
    assert_eq!(
        heard(harness, caption),
        (Role::Heading, "Tools".to_string())
    );

    let stop = RowId::command(DRAW_STOP.as_str());
    let fixed = page.widget(&stop);
    let (role, said) = heard(harness, fixed);
    assert_eq!((role, said.as_str()), (Role::Group, "Stop Drawing, Esc"));
    let tree = harness.access_tree();
    let node = tree
        .state()
        .node_by_tree_local_id(NodeId::from(fixed), TreeId::ROOT);
    let why = node
        .expect("a node")
        .data()
        .description()
        .map(str::to_string);
    assert!(why.is_some_and(|why| why.starts_with("Esc stops drawing")));

    let waits = wait_named(&mut bench, &clockwise);
    let said = "Rotate Clockwise, press keys".to_string();
    assert_eq!(waits, (Role::Button, said));
    in_settings(&mut bench, "Z");
    let mut settings = bench.settings().expect("open");
    let (harness, _) = settings.parts();
    harness.redraw();
    let mut lives = Vec::new();
    let mut nodes = vec![harness.access_tree().state().root()];
    while let Some(node) = nodes.pop() {
        nodes.extend(node.children());
        if node.data().live() == Some(Live::Polite) {
            lives.extend(
                node.data()
                    .value()
                    .or(node.data().label())
                    .map(str::to_string),
            );
        }
    }
    assert!(lives.contains(&"Z belongs to Magnifier.".to_string()));
}

/// The cell of the row `id` as a screen reader hears it while the row waits.
fn wait_named(bench: &mut Bench, id: &RowId) -> (Role, String) {
    wait(bench, id);
    let mut settings = bench.settings().expect("open");
    let (harness, state) = settings.parts();
    let page = state.page.as_ref().expect("the tab shows");
    let cell = page.shown(harness, id).cell;
    heard(harness, cell)
}

/// The role and the name of a widget.
#[track_caller]
fn heard(harness: &mut TestHarness<SettingsRoot>, id: WidgetId) -> (Role, String) {
    harness.redraw();
    let tree = harness.access_tree();
    let node = (tree.state()).node_by_tree_local_id(NodeId::from(id), TreeId::ROOT);
    let node = node.expect("an accessibility node");
    let label = node.data().label().unwrap_or_default().to_string();
    (node.data().role(), label)
}
