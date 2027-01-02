//! The tab Toolbar in Settings: what stands on the toolbar and what does not, two lists side
//! by side, a row dragged from one to the other or moved by the keys and its menu; under them a new
//! divider, a new space and the toolbar as it was. The rows come from [`Session::toolbar_rows`] and every
//! change is a command.

use ifpdf_ui::look::size::{GAP, LINE, ROW};
use ifpdf_ui::sortable_pair::{Goes, PairFace, PairRow, PairWords, Paired, SortablePair};
use ifpdf_view_commands::{
    Hold, Invocation, Language, MenuEntry, Session, TOOLBAR_PLACE, TOOLBAR_REMOVE, TOOLBAR_RESTORE,
    Text, TextKey, Texts, ToolbarFace, ToolbarRow, ToolbarRows,
};
use masonry::core::{CollectionWidget, ErasedAction, NewWidget, WidgetId};
use masonry::layout::AsUnit;
use masonry::properties::Gap;
use masonry::properties::types::CrossAxisAlignment;
use masonry::widgets::Flex;
use serde_json::{Value, json};

use crate::content;
use crate::frame::Focus;
use crate::inner::key_events::{across_keys, item_keys, platform};
use crate::menu::RowMenu;
use crate::settings_window::BODY;
use crate::update_window::Spoken;
use crate::view::Tree;
use crate::widgets::list_row::{ListRow, RowAct, Step};

/// The rows each box shows: as many as the window has room for with no scroll of its own.
const SEEN: f64 = 21.0;

/// The page as it is shown.
pub(crate) struct Page {
    shown: ToolbarRows,
    language: Language,
    pair: WidgetId,
    /// The line under the lists, and its buttons: Add Divider, Add Space and Restore Toolbar.
    foot: WidgetId,
    buttons: [WidgetId; 3],
    spoken: WidgetId,
    /// What a row or a button ran: the next round shows where the row stands now.
    asked: Option<Invocation>,
}

fn say(texts: &Texts, id: &str, args: Vec<(&'static str, String)>) -> String {
    let key = TextKey::message(id);
    content::text(texts, &Text::Message { key, args })
}

fn run(id: ifpdf_view_commands::CommandId, settings: Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

/// The row `key` put at the place `to` of the toolbar, from 1; none: last.
fn place(key: &str, to: Option<usize>) -> Invocation {
    run(
        TOOLBAR_PLACE,
        match to {
            Some(to) => json!({ "row": key, "to": to }),
            None => json!({ "row": key }),
        },
    )
}

fn remove(key: &str) -> Invocation {
    run(TOOLBAR_REMOVE, json!({ "row": key }))
}

/// Where a row of the toolbar may go.
fn goes(row: &ToolbarRow) -> Goes {
    match row.hold {
        Hold::Fixed => Goes::Nowhere,
        Hold::Held => Goes::Across,
        Hold::Free if row.stays => Goes::Within,
        Hold::Free => Goes::Anywhere,
    }
}

fn pair_rows(texts: &Texts, rows: &ToolbarRows) -> [Vec<PairRow>; 2] {
    let row = |row: &ToolbarRow, goes| PairRow {
        key: row.key.clone(),
        mark: row.mark.0,
        face: match &row.face {
            ToolbarFace::Icon(icon) => PairFace::Icon(icon.0),
            ToolbarFace::Word(word) => PairFace::Word(content::text(texts, word)),
            ToolbarFace::Divider => PairFace::Line,
            ToolbarFace::Space => PairFace::Bare,
        },
        name: content::text(texts, &row.title),
        note: (row.hold == Hold::Fixed).then(|| say(texts, "toolbar-row-fixed", Vec::new())),
        goes,
        back: row.back,
    };
    [
        rows.shown.iter().map(|one| row(one, goes(one))).collect(),
        rows.off.iter().map(|one| row(one, Goes::Across)).collect(),
    ]
}

/// The first and the last place of the toolbar's list that is the person's, from 0.
fn free(rows: &[ToolbarRow]) -> [usize; 2] {
    let held = |row: &&ToolbarRow| row.hold != Hold::Free;
    let left = rows.iter().take_while(held).count();
    let right = rows.iter().rev().take_while(held).count();
    [left, rows.len().saturating_sub(right + 1).max(left)]
}

/// Where the row stands that `run` moved from `old` to `now`: its list and its place there, from 0. Of a
/// divider or a space that is gone, what stands in its place; whether the row itself is there.
fn stands(old: &ToolbarRows, now: &ToolbarRows, run: &Invocation) -> Option<([usize; 2], bool)> {
    let key = run.settings.get("row")?.as_str()?;
    let of = |rows: &[ToolbarRow]| rows.iter().position(|row| row.key == key);
    let filler = |row: &ToolbarRow| matches!(row.face, ToolbarFace::Divider | ToolbarFace::Space);
    if run.id == TOOLBAR_REMOVE.as_str() {
        if let Some(at) = of(&now.off) {
            return Some(([1, at], true));
        }
        let at = of(&old.shown)?.min(now.shown.len().checked_sub(1)?);
        return Some(([0, at], false));
    }
    // A divider or a space has another name at another place.
    let named = of(&now.shown).filter(|at| now.shown.get(*at).is_some_and(|row| !filler(row)));
    let to = run.settings.get("to").and_then(Value::as_u64);
    let to = to.and_then(|to| usize::try_from(to).ok());
    let [first, last] = free(&now.shown);
    let placed = to.map_or(last, |to| to.saturating_sub(1).clamp(first, last));
    Some(([0, named.unwrap_or(placed)], true))
}

/// The line of the buttons filled anew; Restore Toolbar is gray with nothing to restore.
fn fill_foot(
    tree: &mut impl Tree,
    foot: WidgetId,
    texts: &Texts,
    own: bool,
) -> Option<[WidgetId; 3]> {
    let button = |id: &str, enabled| {
        let words = say(texts, id, Vec::new());
        content::low_button(words.clone(), words, enabled)
    };
    let (divider, add_divider) = button("toolbar-add-divider", true);
    let (space, add_space) = button("toolbar-add-space", true);
    let (restore, back) = button("command-toolbar-restore", own);
    tree.edit_id(foot, |mut foot| {
        let mut foot = foot.downcast::<Flex>();
        Flex::clear(&mut foot);
        Flex::add_fixed(&mut foot, divider);
        Flex::add_fixed_spacer(&mut foot, GAP.px());
        Flex::add_fixed(&mut foot, space);
        Flex::add_spacer(&mut foot, 1.0);
        Flex::add_fixed(&mut foot, restore);
    })?;
    Some([add_divider, add_space, back])
}

/// The page built into the body.
fn made(
    tree: &mut impl Tree,
    texts: &Texts,
    language: Language,
    shown: ToolbarRows,
) -> Option<Page> {
    let own = ifpdf_view_commands::Platform::current();
    let [up, down, menu] = item_keys(own);
    let [off, on] = across_keys(own);
    let words = [
        PairWords {
            name: say(texts, "toolbar-shown", Vec::new()),
            keys: {
                let keys = vec![
                    ("up", up),
                    ("down", down),
                    ("across", off),
                    ("menu", menu.clone()),
                ];
                say(texts, "toolbar-shown-keys", keys)
            },
        },
        PairWords {
            name: say(texts, "toolbar-off", Vec::new()),
            keys: say(
                texts,
                "toolbar-off-keys",
                vec![("across", on), ("menu", menu)],
            ),
        },
    ];
    let high = SEEN * ROW + 2.0 * LINE.get();
    let pair = SortablePair::new(pair_rows(texts, &shown), words, platform(own), high);
    let (pair, foot) = (
        NewWidget::new(pair),
        NewWidget::new(Flex::row()).with_props(Gap::ZERO),
    );
    let spoken = NewWidget::new(Spoken(String::new()));
    let (pair_id, foot_id, spoken_id) = (pair.id(), foot.id(), spoken.id());
    let page = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_fixed(pair)
        .with_fixed_spacer(GAP.px())
        .with_fixed(foot)
        .with_fixed(spoken);
    tree.edit(BODY, |mut body| {
        Flex::clear(&mut body);
        Flex::add_fixed(&mut body, NewWidget::new(page).with_props(Gap::ZERO));
    });
    let buttons = fill_foot(tree, foot_id, texts, shown.own)?;
    Some(Page {
        shown,
        language,
        pair: pair_id,
        foot: foot_id,
        buttons,
        spoken: spoken_id,
        asked: None,
    })
}

/// The page shown from the session. While a row is pressed nothing of it changes; whether a change waits
/// for that.
pub(crate) fn refresh(
    tree: &mut (impl Tree + Focus),
    page: &mut Option<Page>,
    session: &Session,
    texts: &Texts,
) -> bool {
    let (now, language) = (session.toolbar_rows(), session.language());
    let Some(own) = page else {
        *page = made(tree, texts, language, now);
        return false;
    };
    if pressed(tree, own) {
        return own.shown != now || own.language != language;
    }
    let asked = own.asked.take();
    let focused = tree.focused();
    let held = focused.and_then(|focused| {
        let button = own.buttons.iter().position(|button| *button == focused);
        let [side, at] = at(tree, own, focused).unwrap_or_default();
        let list = [&own.shown.shown, &own.shown.off];
        let row = list.get(side).and_then(|rows| rows.get(at));
        let row = row.filter(|_| button.is_none()).map(|row| row.key.clone());
        (button.is_some() || row.is_some()).then_some((button, row))
    });
    if own.language != language {
        *page = made(tree, texts, language, now);
        let button = held.and_then(|(button, _)| button);
        let buttons = page.as_ref().map(|page| page.buttons);
        if let Some(button) = button.and_then(|at| buttons?.get(at).copied()) {
            tree.give(button);
        }
        return false;
    }
    if own.shown == now {
        return false;
    }
    let old = std::mem::replace(&mut own.shown, now);
    let rows = pair_rows(texts, &own.shown);
    tree.edit_id(own.pair, |mut pair| {
        SortablePair::set_rows(&mut pair.downcast(), rows);
    });
    if old.own != own.shown.own
        && let Some(buttons) = fill_foot(tree, own.foot, texts, own.shown.own)
    {
        own.buttons = buttons;
    }
    let moved = asked.as_ref().and_then(|run| stands(&old, &own.shown, run));
    let lists = [&own.shown.shown, &own.shown.off];
    let (place, told) = match (moved, held) {
        (Some((place, told)), _) => (Some(place), told),
        (None, Some((Some(button), _))) => {
            if let Some(button) = own.buttons.get(button) {
                tree.give(*button);
            }
            return false;
        }
        (None, Some((None, key))) => {
            let mut all = lists.iter().enumerate();
            let place = all.find_map(|(side, rows)| {
                let at = rows.iter().position(|row| Some(&row.key) == key.as_ref())?;
                Some([side, at])
            });
            (place, false)
        }
        (None, None) => (None, false),
    };
    let Some([side, at]) = place else {
        return false;
    };
    let widgets = SortablePair::widgets(tree, own.pair);
    if let Some(row) = widgets.get(side).and_then(|rows| rows.get(at)) {
        tree.focus(*row);
    }
    if told && let Some((rows, row)) = lists.get(side).and_then(|rows| Some((rows, rows.get(at)?)))
    {
        let list = match side {
            0 => "toolbar-shown",
            _ => "toolbar-off",
        };
        let words = vec![
            ("row", content::text(texts, &row.title)),
            ("place", (at + 1).to_string()),
            ("count", rows.len().to_string()),
            ("list", say(texts, list, Vec::new())),
        ];
        let words = say(texts, "toolbar-row-moved", words);
        tree.edit_id(own.spoken, |mut spoken| {
            Spoken::say(&mut spoken.downcast(), words);
        });
    }
    false
}

/// Whether a row is pressed or dragged.
fn pressed(tree: &impl Tree, page: &Page) -> bool {
    let pressed = tree.look(page.pair, |pair| {
        let pair = pair.downcast::<SortablePair>();
        pair.is_some_and(|pair| pair.inner().is_pressed())
    });
    pressed == Some(true)
}

/// The list and the place of the row `widget`, from 0.
fn at(tree: &impl Tree, page: &Page, widget: WidgetId) -> Option<[usize; 2]> {
    let lists = SortablePair::widgets(tree, page.pair);
    let mut lists = lists.iter().enumerate();
    lists.find_map(|(side, rows)| {
        let at = rows.iter().position(|row| *row == widget)?;
        Some([side, at])
    })
}

/// What the row `at` can do, each with its words.
fn entries(page: &Page, [side, at]: [usize; 2]) -> Vec<MenuEntry> {
    let entry = |label: &str, run| MenuEntry::Run {
        label: Text::Key(TextKey::message(label)),
        run,
        checked: None,
        swatch: None,
    };
    if side == 1 {
        let row = page.shown.off.get(at);
        let add = row.map(|row| entry("toolbar-row-add", place(&row.key, None)));
        return add.into_iter().collect();
    }
    let Some(row) = page.shown.shown.get(at) else {
        return Vec::new();
    };
    let (goes, [first, last]) = (goes(row), free(&page.shown.shown));
    let within = matches!(goes, Goes::Anywhere | Goes::Within);
    let across = matches!(goes, Goes::Anywhere | Goes::Across);
    // The places are counted from 1.
    let up = (within && at > first).then(|| entry("row-move-up", place(&row.key, Some(at))));
    let down = (within && at < last).then(|| entry("row-move-down", place(&row.key, Some(at + 2))));
    let off = across.then(|| entry("toolbar-row-remove", remove(&row.key)));
    [up, down, off].into_iter().flatten().collect()
}

/// What a row or its menu ran is shown by the next round.
pub(crate) fn ran(page: &mut Page, run: &Invocation) {
    page.asked = Some(run.clone());
}

/// What an action of a widget of the page asks: a command, or the menu of a row, of which `menu` is told.
/// A row that took the focus is put into `focused`, to be scrolled into view.
pub(crate) fn act(
    tree: &mut (impl Tree + Focus),
    page: &mut Page,
    menu: &RowMenu,
    focused: &mut Option<WidgetId>,
    widget: WidgetId,
    action: &ErasedAction,
) -> Option<Invocation> {
    let run = if let Some(paired) = action.downcast_ref::<Paired>() {
        match paired {
            Paired::Put { key, to } => place(key, *to),
            Paired::Off { key } => remove(key),
        }
    } else if let Some(button) = page.buttons.iter().position(|button| *button == widget) {
        match button {
            0 => place("divider", None),
            1 => place("space", None),
            _ => Invocation::bare(TOOLBAR_RESTORE.as_str()),
        }
    } else {
        let row = at(tree, page, widget)?;
        match action.downcast_ref::<RowAct>()? {
            RowAct::Focused => *focused = Some(widget),
            RowAct::Step(step) => {
                let [side, at] = row;
                let next = match step {
                    Step::Up => at.checked_sub(1),
                    Step::Down => Some(at + 1),
                    Step::Left | Step::Right => None,
                };
                let widgets = SortablePair::widgets(tree, page.pair);
                if let Some(next) = next.and_then(|next| widgets.get(side)?.get(next)) {
                    tree.focus(*next);
                }
            }
            RowAct::Click(click)
                if click.secondary || (click.control && cfg!(target_os = "macos")) =>
            {
                tree.edit_id(widget, |mut row| {
                    ListRow::ask_menu(&mut row.downcast());
                });
            }
            RowAct::Menu(of, _) => {
                let [side, at] = row;
                let lists = [&page.shown.shown, &page.shown.off];
                let title = lists
                    .get(side)
                    .and_then(|rows| rows.get(at))
                    .map(|row| &row.title);
                let entries = entries(page, row);
                if let Some(title) = title.filter(|_| !entries.is_empty()) {
                    menu.ask_with(widget, *of, title.clone(), entries);
                }
            }
            RowAct::Click(_) | RowAct::Hover(_) | RowAct::Left => {}
        }
        return None;
    };
    ran(page, &run);
    Some(run)
}

#[cfg(test)]
impl Page {
    /// The rows of the two lists, as widgets, and the buttons under them.
    pub(crate) fn widgets(&self, tree: &impl Tree) -> ([Vec<WidgetId>; 2], [WidgetId; 3]) {
        (SortablePair::widgets(tree, self.pair), self.buttons)
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_view_commands::{Button, TOOLBAR_CUSTOMIZE};
    use masonry::core::PointerButton;
    use masonry::kurbo::Point;
    use masonry_testing::{TestHarness, assert_render_snapshot};

    use super::*;
    use crate::settings_window::SettingsRoot;
    use crate::testing::{Bench, held_to, rect_in, up_at};
    use crate::widgets::tool_menu::ToolMenu;
    use crate::{App, Identity};
    use ifpdf_view_commands::{ToolbarList, ToolbarSlot};

    /// A program's toolbar, its first button fixed, with the tab open.
    fn shown() -> Bench {
        let list = ToolbarList {
            left: vec![
                ToolbarSlot::fixed("file.open"),
                "divider".into(),
                "view.hand".into(),
                "view.magnifier".into(),
                "view.mirror".into(),
            ],
            right: vec!["units".into()],
            off: Vec::new(),
        };
        let app = App::new(Identity::new("acme-proof", "Acme Proof", "1.0.0")).toolbar(list);
        let mut bench = Bench::new(app, (1200, 464), 1.0);
        bench.run(TOOLBAR_CUSTOMIZE.as_str(), json!({}));
        bench
    }

    /// The list and the place of the row `key`, and its widget.
    fn row(bench: &mut Bench, key: &str) -> ([usize; 2], WidgetId) {
        let rows = bench.session().toolbar_rows();
        let (all, _) = widgets(bench);
        let lists = [&rows.shown, &rows.off].into_iter().enumerate();
        let found = lists.flat_map(|(side, rows)| {
            (rows.iter().enumerate()).map(move |(at, row)| ([side, at], &row.key))
        });
        let (place, _) = (found.into_iter().find(|(_, its)| *its == key)).expect(key);
        (place, all[place[0]][place[1]])
    }

    fn widgets(bench: &mut Bench) -> ([Vec<WidgetId>; 2], [WidgetId; 3]) {
        let mut settings = bench.settings().expect("Settings is open");
        let (harness, state) = settings.parts();
        let page = state.toolbar.as_ref().expect("the tab is shown");
        page.widgets(&*harness)
    }

    fn with<T>(bench: &mut Bench, of: impl FnOnce(&mut TestHarness<SettingsRoot>) -> T) -> T {
        let mut settings = bench.settings().expect("Settings is open");
        let given = of(settings.parts().0);
        settings.settle_all();
        given
    }

    fn middle(bench: &mut Bench, widget: WidgetId) -> Point {
        with(bench, |harness| rect_in(harness, widget).center())
    }

    fn focused(bench: &mut Bench) -> Option<WidgetId> {
        with(bench, |harness| harness.focused_widget_id())
    }

    fn off(bench: &mut Bench, widget: WidgetId) -> bool {
        with(bench, |harness| {
            harness.get_widget_with_id(widget).ctx().is_disabled()
        })
    }

    /// `row` pressed and moved to `to`, still held.
    fn held(bench: &mut Bench, row: WidgetId, to: Point) {
        let from = middle(bench, row);
        with(bench, |harness| {
            harness.mouse_move(from);
            harness.mouse_button_press(Some(PointerButton::Primary));
            held_to(harness, to, Button::Primary, false);
        });
    }

    fn let_go(bench: &mut Bench, at: Point) {
        with(bench, |harness| {
            up_at(harness, at, Button::Primary, false, 1)
        });
    }

    /// The menu of the row, by the right button: its lines.
    fn menu(bench: &mut Bench, row: WidgetId) -> Option<Vec<String>> {
        let at = middle(bench, row);
        with(bench, |harness| {
            harness.mouse_move(at);
            harness.mouse_button_press(Some(PointerButton::Secondary));
            harness.mouse_button_release(Some(PointerButton::Secondary));
        });
        with(bench, |harness| {
            let menu = harness.get_widget_with_id(harness.focused_widget_id()?);
            let menu = menu.downcast::<ToolMenu>()?;
            let lines = menu.inner().lines().into_iter();
            Some(lines.map(|(line, _)| line.to_string()).collect())
        })
    }

    fn picked(bench: &mut Bench, line: &str) {
        let at = with(bench, |harness| {
            let menu = harness.focused_widget_id().expect("a menu");
            let menu = harness.get_widget_with_id(menu);
            let menu = menu.downcast::<ToolMenu>().expect("a menu");
            menu.inner().row_middle(line).expect("its line")
        });
        with(bench, |harness| {
            harness.mouse_move(at);
            harness.mouse_button_press(Some(PointerButton::Primary));
            harness.mouse_button_release(Some(PointerButton::Primary));
        });
    }

    /// a drop, a line of a row's menu and the buttons run their commands, and the next round shows the
    /// row where it stands now, with the focus; a row the program fixed has a lock and no menu; Restore
    /// is gray while the toolbar is the program's.
    #[test]
    fn a_change_is_shown_where_it_went() {
        let mut bench = shown();
        let [_, _, restore] = widgets(&mut bench).1;
        assert!(off(&mut bench, restore));
        let marks = |bench: &Bench, key: &str| {
            let rows = bench.session().toolbar_rows().shown;
            let row = rows.iter().find(|row| row.key == key).expect(key);
            row.mark
        };
        assert_ne!(marks(&bench, "file.open"), marks(&bench, "view.hand"));
        let (_, fixed) = row(&mut bench, "file.open");
        assert_eq!(menu(&mut bench, fixed), None);

        // Into the other list and back before the magnifier.
        let (place, hand) = row(&mut bench, "view.hand");
        assert_eq!(place, [0, 2]);
        let second = widgets(&mut bench).0[1][0];
        let to = middle(&mut bench, second);
        held(&mut bench, hand, to);
        let_go(&mut bench, to);
        let (place, hand) = row(&mut bench, "view.hand");
        assert_eq!(place[0], 1, "{place:?}");
        assert_eq!(focused(&mut bench), Some(hand));
        let [_, _, restore] = widgets(&mut bench).1;
        assert!(!off(&mut bench, restore));
        let (_, magnifier) = row(&mut bench, "view.magnifier");
        let to = middle(&mut bench, magnifier) - (0.0, 8.0);
        held(&mut bench, hand, to);
        let_go(&mut bench, to);
        let (place, hand) = row(&mut bench, "view.hand");
        assert_eq!((place, focused(&mut bench)), ([0, 2], Some(hand)));

        // What a row can do is in its menu, and no more.
        let words = |lines: &[&str]| Some(lines.iter().map(|line| line.to_string()).collect());
        let (_, divider) = row(&mut bench, "divider:0");
        let down = ["Move Down", "Remove from Toolbar"];
        assert_eq!(menu(&mut bench, divider), words(&down));
        picked(&mut bench, "Move Down");
        let (place, divider) = row(&mut bench, "divider:0");
        assert_eq!((place, focused(&mut bench)), ([0, 2], Some(divider)));
        let (_, other) = row(&mut bench, "view.preview");
        assert_eq!(menu(&mut bench, other), words(&["Add to Toolbar"]));
        picked(&mut bench, "Add to Toolbar");
        let (place, other) = row(&mut bench, "view.preview");
        assert_eq!((place[0], focused(&mut bench)), (0, Some(other)));

        let [_, space, restore] = widgets(&mut bench).1;
        let before = bench.session().toolbar_rows().shown.len();
        for button in [space, restore] {
            let at = middle(&mut bench, button);
            with(&mut bench, |harness| {
                harness.mouse_move(at);
                harness.mouse_button_press(Some(PointerButton::Primary));
                harness.mouse_button_release(Some(PointerButton::Primary));
            });
            if button == space {
                let last = widgets(&mut bench).0[0][before];
                assert_eq!(focused(&mut bench), Some(last), "the new space");
            }
        }
        let [_, _, restore] = widgets(&mut bench).1;
        assert!(off(&mut bench, restore) && !bench.session().toolbar_rows().own);
        assert_eq!(row(&mut bench, "view.hand").0, [0, 2]);
    }

    /// a change that comes while a row is held waits for the release, the rows the ones they were.
    #[test]
    fn a_round_keeps_the_rows_of_a_drag() {
        let mut bench = shown();
        let (_, hand) = row(&mut bench, "view.hand");
        let out = Point::new(4.0, 4.0);
        held(&mut bench, hand, out);
        let before = widgets(&mut bench).0;
        bench.run(TOOLBAR_REMOVE.as_str(), json!({ "row": "view.mirror" }));
        assert_eq!(widgets(&mut bench).0, before);
        let_go(&mut bench, out);
        // No action comes of a release beside the lists: the window asks the next round itself.
        bench.settle();
        let rows = bench.session().toolbar_rows();
        let now = widgets(&mut bench).0.map(|rows| rows.len());
        assert_eq!(now, [rows.shown.len(), rows.off.len()]);
        assert_eq!(row(&mut bench, "view.hand").0, [0, 2]);
    }

    /// The tab with a divider, a space and a row held over the other list, and the tab in Russian, with
    /// the row of tabs in one line.
    #[test]
    fn the_tab_as_it_looks() {
        let mut bench = shown();
        bench.run(TOOLBAR_PLACE.as_str(), json!({ "row": "space", "to": 4 }));
        let (_, hand) = row(&mut bench, "view.hand");
        let to = widgets(&mut bench).0[1][4];
        let to = middle(&mut bench, to);
        held(&mut bench, hand, to);
        with(&mut bench, |harness| {
            assert_render_snapshot!(harness, "settings_26_toolbar");
        });
        let_go(&mut bench, Point::new(4.0, 4.0));
        bench.run("app.language", json!({ "language": "ru" }));
        with(&mut bench, |harness| {
            harness.mouse_move(Point::new(4.0, 4.0));
            assert_render_snapshot!(harness, "settings_26_toolbar_russian");
        });
    }
}
