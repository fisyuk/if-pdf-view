//! the menu of the toolbar.

use ifpdf_view_commands::{Button, Mods, TOOL_PICK, ToolbarList, ToolbarSlot};
use masonry::core::WidgetId;
use masonry::core::keyboard::{Code, Key as Logical, NamedKey};
use masonry::kurbo::Point;

use super::*;

use crate::shell::{MenuAt, ToolbarEntry};
use crate::testing::{Bench, data, key, press_at, rect};
use crate::toolbar_list::named_by;
use crate::toolbar_list::tests::row;
use crate::view::tests::{File, three_pages};
use crate::widgets::tool_menu::ToolMenu;
use crate::{App, Identity};

/// The rows of the open menu: the words and what each runs; none where no menu is open.
fn menu(bench: &Bench) -> Option<Vec<(String, Invocation)>> {
    let rows = data(bench).tool_menu?.entries.into_iter();
    let texts = bench.shell.registrar().text_tables();
    let rows = rows.map(|row| match row {
        MenuEntry::Run { label, run, .. } => (crate::content::text(texts, &label), run),
        other => panic!("{other:?}"),
    });
    Some(rows.collect())
}

fn named(bench: &mut Bench, code: Code, key_of: NamedKey) {
    key(bench, code, &Logical::Named(key_of));
}

/// The button of the toolbar that picks the tool `id`.
fn tool(bench: &Bench, id: &str) -> WidgetId {
    let found = bench.find(TOOL_PICK.as_str(), &json!({ "id": id }));
    let mut found = found.into_iter().map(|found| found.widget());
    let button = found.find(|widget| rect(bench, *widget).y0 < 50.0);
    button.expect("its button on the toolbar")
}

/// The menu by the key at the button with the focus, and its first row chosen by the keys.
fn take_off_by_keys(bench: &mut Bench, button: WidgetId) {
    assert!(bench.harness.render_root().focus_on(Some(button)));
    named(bench, Code::ContextMenu, NamedKey::ContextMenu);
    let of = rect(bench, button);
    let at = data(bench).tool_menu.expect("the menu").at;
    assert_eq!(at, MenuAt::Window([of.x0, of.y0, of.x1, of.y1]));
    named(bench, Code::ArrowDown, NamedKey::ArrowDown);
    named(bench, Code::Enter, NamedKey::Enter);
    assert!(menu(bench).is_none());
}

/// What the menu offers over each thing of the toolbar, by the right button, by a click with Control on
/// macOS and by the key, and that the button under it is not pressed. A button taken off by the keys
/// leaves the focus to the one in its place, the last one to the one before.
#[test]
fn the_toolbar_has_a_menu() {
    let list = ToolbarList {
        left: vec![
            ToolbarSlot::fixed("file.open"),
            ToolbarList::DIVIDER.into(),
            "repeat.on".into(),
            "view.preview".into(),
            "view.hand".into(),
            "view.magnifier".into(),
        ],
        right: vec![ToolbarList::UNITS.into()],
        off: Vec::new(),
    };
    let app = App::new(Identity::new("acme-proof", "Acme Proof", "1.0.0")).toolbar(list);
    let mut bench = Bench::new(app, (1200, 464), 1.0);
    let file = File::new("toolbar-menu", &three_pages());
    bench.open(file.path());
    bench.run("view.turn.to", json!({ "degrees": 10.0 }));
    bench.ran();

    let stands = row(&bench);
    let of = |id: &str| {
        let (_, _, at) = stands.iter().find(|(name, ..)| name == id).expect(id);
        *at
    };
    let units = of("units");
    let chevron = Point::new(units.x1 - 6.0, units.center().y);
    let word = Point::new(units.x0 + 10.0, units.center().y);
    let room = Point::new((of("view.magnifier").x1 + units.x0) / 2.0, units.center().y);
    let modes: Vec<_> = (bench.session().toolbar_rows().shown.into_iter())
        .filter(|row| row.key == "view.preview")
        .map(|row| crate::content::text(bench.shell.registrar().text_tables(), &row.title))
        .collect();
    assert!(modes[0].contains(" / "), "{modes:?}");
    let second = stands.iter().position(|(name, ..)| name == "view.preview");
    let second = &stands[second.expect("the modes") + 1];
    assert!(second.0 != "view.hand", "a second button of the modes");
    let gray = data(&bench).toolbar.into_iter().any(|(_, entry)| {
        matches!(entry, ToolbarEntry::Button(item)
            if named_by(&item.run) == Some(("repeat.on", false)) && !item.enabled)
    });
    assert!(gray, "gray over a page at an angle");

    let cases = [
        (of("file.open").center(), None),
        (
            of("repeat.on").center(),
            Some(("repeat.on", "Simulate Seamless Print")),
        ),
        (second.2.center(), Some(("view.preview", modes[0].as_str()))),
        (of("view.hand").center(), Some(("view.hand", "Hand"))),
        (word, Some(("units", "Units"))),
        (chevron, Some(("units", "Units"))),
        (room, None),
    ];
    let others = [
        (
            "Customize Toolbar…".to_string(),
            TOOLBAR_CUSTOMIZE,
            json!({}),
        ),
        (
            "Hide Toolbar".to_string(),
            WINDOW_TOOLBAR,
            json!({ "shown": false }),
        ),
    ];
    let mut presses = vec![(Button::Secondary, Mods::NONE)];
    presses.extend(cfg!(target_os = "macos").then_some((Button::Primary, Mods::CONTROL)));
    for (button, mods) in presses {
        for (at, off) in &cases {
            bench.harness.mouse_move(*at);
            press_at(&mut bench.harness, *at, button, mods, 1);
            bench.settle();
            let remove = off.map(|(key, name)| {
                let words = format!("Remove {name} from Toolbar");
                (words, TOOLBAR_REMOVE, json!({ "row": key }))
            });
            let meant = (remove.into_iter().chain(others.clone())).map(|(words, id, settings)| {
                let id = id.as_str().to_string();
                (words, Invocation { id, settings })
            });
            assert_eq!(menu(&bench), Some(meant.collect()), "{at} {button:?}");
            named(&mut bench, Code::Escape, NamedKey::Escape);
            assert!(menu(&bench).is_none());
            assert_eq!(bench.ran(), [], "{at} {button:?}");
        }
    }

    // The units by the pointer: the last button is the magnifier then.
    bench.harness.mouse_move(word);
    press_at(&mut bench.harness, word, Button::Secondary, false, 1);
    bench.settle();
    let line = bench
        .harness
        .focused_widget_id()
        .expect("the menu has the keys");
    let line = bench.harness.get_widget_with_id(line);
    let line = line.downcast::<ToolMenu>().expect("the menu");
    let line = line.inner().row_middle("Remove Units from Toolbar");
    let line = line.expect("its row");
    bench.harness.mouse_move(line);
    press_at(&mut bench.harness, line, Button::Primary, false, 1);
    bench.settle();
    assert!(row(&bench).iter().all(|(name, ..)| name != "units"));

    let hand = tool(&bench, "view.hand");
    take_off_by_keys(&mut bench, hand);
    let magnifier = tool(&bench, "view.magnifier");
    assert_eq!(bench.harness.focused_widget_id(), Some(magnifier));
    take_off_by_keys(&mut bench, magnifier);
    let focused = bench.harness.focused_widget_id().expect("the one before");
    let last = row(&bench).last().expect("the modes").2;
    assert_eq!(rect(&bench, focused), last);
}
