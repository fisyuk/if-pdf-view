//! The menu model, free of the toolkit: the menus of a window
//! made from the registry of commands, the tools, the quality control tools and the panels, per
//! platform. The in-window
//! bar (`widgets::menu_bar`) draws it on Linux; on macOS and Windows `native` makes the native
//! tree of it and `layer` draws that with the menu library.
//!
//! Menus in the order Application (macOS only), File, Edit, View, Document, Tools, Window, Help;
//! a menu with no item is left out. Every command with a menu place is one item of its menu, by
//! (group, order), a separator between groups. Off macOS the Application menu's group 0 ends the
//! Help menu and its other groups end the File menu, each as a group of its own.
//!
//! Each system's published names: on macOS About, Hide and Quit carry the application's
//! name; on Windows File ends with Exit; About carries the name everywhere. On macOS Toolbar and
//! Side Panel stand in a group at the end of View, titled by their state with no check.
//!
//! On macOS Edit holds the system's own items: in the system's file windows ⌘V and the
//! other editing keys come from them alone. In a window of ours the keys go to its text field, or
//! whatever has them, before the menu sees them, and a click in the menu reaches the field by the
//! event loop (`platform::macos`).

use std::cell::Cell;
use std::collections::BTreeMap;

#[cfg(any(target_os = "macos", target_os = "windows", test))]
use ifpdf_view_commands::HelpTextStep;
pub(crate) use ifpdf_view_commands::Platform;
use ifpdf_view_commands::updates::UPDATE_CHECK;
use ifpdf_view_commands::{
    ABOUT, APP_EXTENSIONS, APP_SETTINGS, CHECK_PICK, CLOSE_ALL_TABS, CLOSE_WINDOW, Chord,
    CommandId, DRAWER_SHOWN, Invocation, Key, LINK, LINK_ALONE, MenuEntry, MenuId, Mods,
    PANE_CLOSE, PANES, PanelSpec, QUIT, RECENT_CLEAR, SECTION_FOLD, SECTION_FULL, SECTION_MOVE,
    SMOOTHING_GROUP, SMOOTHING_SET, Shortcuts, SmoothingMode, TAB_BLINK, TAB_CLOSE_OTHERS,
    TAB_MOVE, TOOL_PICK, TOOLBAR_CUSTOMIZE, Text, TextKey, Texts, UNLINK, WINDOW_COMPARISON_BAR,
    WINDOW_DRAWER, WINDOW_FRONT, WINDOW_SECTION, WINDOW_SIDE, WINDOW_TOOLBAR, WindowId, shortened,
};
use masonry::core::{FromDynWidget, NewWidget, SubwindowType, Widget, WidgetId, WidgetTag};
use masonry::kurbo::{Point, Rect};
use serde_json::json;

use crate::content::given;
use crate::help_window::Sheet;
use crate::keys::Edit;
use crate::shell::Shell;
use crate::shell::groups::of_files;
use crate::view::Tree;
use crate::widgets::menu_bar::{BarMenu, Row};
use crate::widgets::text_edit::TextEdit;
use crate::widgets::tool_menu::ToolMenu;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
use crate::windows::Fields;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod layer;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
pub(crate) mod native;

/// An item the system makes on macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SystemItem {
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Minimize,
    Zoom,
    BringAllToFront,
}

impl SystemItem {
    /// The message of its title.
    fn message(self) -> &'static str {
        match self {
            SystemItem::Services => "menu-services",
            SystemItem::Hide => "menu-hide",
            SystemItem::HideOthers => "menu-hide-others",
            SystemItem::ShowAll => "menu-show-all",
            SystemItem::Undo => "menu-undo",
            SystemItem::Redo => "menu-redo",
            SystemItem::Cut => "menu-cut",
            SystemItem::Copy => "menu-copy",
            SystemItem::Paste => "menu-paste",
            SystemItem::SelectAll => "menu-select-all",
            SystemItem::Minimize => "menu-minimize",
            SystemItem::Zoom => "menu-zoom",
            SystemItem::BringAllToFront => "menu-bring-all-to-front",
        }
    }
}

/// A system item with its title from the tables.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub(crate) struct System {
    pub item: SystemItem,
    pub title: String,
}

/// A menu of the bar.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Menu {
    pub id: MenuId,
    /// With `&` before the access key, for Windows' native bar.
    pub title: String,
    pub items: Vec<Item>,
}

/// An item of a menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Run {
        title: String,
        run: Invocation,
        chord: Option<Chord>,
        checked: Option<bool>,
        /// Not enabled, it shows dimmed and runs nothing.
        enabled: bool,
    },
    Submenu {
        title: String,
        items: Vec<Item>,
    },
    Separator,
    System(System),
}

/// What the menus do to a text field, in their order: one group for the clipboard, one for Select
/// All. The field's own menu has them alone, the Edit menu of Windows and Linux first. `on`: which can do
/// something now.
fn of_text(text: &impl Fn(&TextKey) -> String, on: [bool; 4]) -> [Vec<Item>; 2] {
    let item = |edit: Edit, message: &str, key: Key, enabled: bool| Item::Run {
        title: text(&TextKey::message(message)),
        run: edit.run(),
        chord: Some(Chord::new(Mods::PRIMARY, key)),
        checked: None,
        enabled,
    };
    let [cut, copy, paste, all] = on;
    [
        vec![
            item(Edit::Cut, "edit-cut", Key::X, cut),
            item(Edit::Copy, "edit-copy", Key::C, copy),
            item(Edit::Paste, "edit-paste", Key::V, paste),
        ],
        vec![item(Edit::SelectAll, "edit-select-all", Key::A, all)],
    ]
}

/// Opens the menu of the text field or the help page `field` at the point `at` of its window, its lines by
/// what the text is now; `pastes`: the clipboard holds a text. The page is only read: it has no Cut and no
/// Paste.
pub(crate) fn open_on_text(
    tree: &mut impl Tree,
    (field, at): (WidgetId, Point),
    pastes: bool,
    shell: &Shell,
    platform: Platform,
) {
    let has = tree.look(field, |widget| {
        let text = widget.downcast::<TextEdit>();
        let text = text.map(|text| (text.inner().has(), false));
        let page = || Some((widget.downcast::<Sheet>()?.inner().has(), true));
        text.or_else(page)
    });
    let Some(([any, selected], page)) = has.flatten() else {
        return;
    };
    let (texts, session) = (shell.registrar().text_tables(), shell.session());
    let language = session.language();
    let text = |key: &TextKey| {
        texts
            .get(&language, key, &[])
            .unwrap_or_else(|| key.id.clone())
    };
    let mut groups = of_text(&text, [selected, selected, pastes, any]);
    if page {
        let read = [Edit::Copy, Edit::SelectAll];
        for group in &mut groups {
            group.retain(|item| {
                matches!(item, Item::Run { run, .. }
                    if Edit::of(run).is_some_and(|edit| read.contains(&edit)))
            });
        }
    }
    let rows = bar_rows(&joined(groups.into()), session.shortcuts(), platform);
    let back = tree.focused();
    tree.edit_id(field, |mut text| match page {
        true => Sheet::open_menu(&mut text.downcast(), rows, at, back),
        false => TextEdit::open_menu(&mut text.downcast(), rows, at),
    });
}

/// The menu of `letters` that Alt and a key open: by the character `typed`;
/// only where that is outside ASCII and no menu has it, by the Latin letter at the key's `place`,
/// as [`crate::keys::letter`] tells one. A Latin letter counts as itself wherever its key is.
pub(crate) fn menu_of(letters: &[Option<char>], typed: &str, place: Key) -> Option<usize> {
    let of = |letter: &str| {
        let letter = letter.to_lowercase();
        let is = |own: &Option<char>| own.is_some_and(|own| own.to_string() == letter);
        letters.iter().position(is)
    };
    of(typed).or_else(|| (!typed.is_ascii()).then(|| of(&format!("{place:?}")))?)
}

/// The model's menus as the bar draws them: the menus' titles without the access key's mark,
/// the items' as they are, chords as `platform` writes them by the map `keys`; the system's items
/// are not the bar's.
pub(crate) fn bar_menus(menus: &[Menu], keys: &Shortcuts, platform: Platform) -> Vec<BarMenu> {
    menus
        .iter()
        .map(|menu| BarMenu {
            title: plain_title(&menu.title),
            letter: (menu.title.split_once('&'))
                .and_then(|(_, after)| after.chars().flat_map(char::to_lowercase).next()),
            rows: bar_rows(&menu.items, keys, platform),
        })
        .collect()
}

/// The model's items as a dropdown draws them (the bar's menus and the zoom field's list).
pub(crate) fn bar_rows(items: &[Item], keys: &Shortcuts, platform: Platform) -> Vec<Row> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Run {
                title,
                chord,
                enabled: false,
                ..
            } => Some(Row::Gray {
                title: title.clone(),
                note: chord
                    .map(|c| keys.chord_text(c, platform))
                    .unwrap_or_default(),
            }),
            Item::Run {
                title,
                run,
                chord,
                checked,
                ..
            } => Some(Row::Run {
                // As it is: no item title of the tables holds "&", and a file's may.
                title: title.clone(),
                chord: chord
                    .map(|c| keys.chord_text(c, platform))
                    .unwrap_or_default(),
                checked: *checked,
                run: given(run.clone()),
                swatch: None,
            }),
            Item::Submenu { title, items } => Some(Row::Submenu {
                title: title.clone(),
                rows: bar_rows(items, keys, platform),
            }),
            Item::Separator => Some(Row::Separator),
            Item::System(_) => None,
        })
        .collect()
}

/// Lights what the Edit menu does to a text field where one has the focus, `on` with what there is to
/// undo and to redo in it: off macOS, where the system itself lights its own items. Where none has,
/// Undo and Redo are the program's, as they were made.
pub(crate) fn light(menus: &mut [Menu], on: Option<[bool; 2]>) {
    let edit = menus.iter_mut().filter(|menu| menu.id == MenuId::Edit);
    for item in edit.flat_map(|menu| &mut menu.items) {
        if let Item::Run { run, enabled, .. } = item
            && let Some(edit) = Edit::of(run)
        {
            *enabled = match (edit, on) {
                (Edit::Undo | Edit::Redo, None) => continue,
                (Edit::Undo, Some([undo, _])) => undo,
                (Edit::Redo, Some([_, redo])) => redo,
                (_, on) => on.is_some(),
            };
        }
    }
}

/// A title without the access key's mark.
pub(crate) fn plain_title(title: &str) -> String {
    title.replace('&', "")
}

/// Items by (group, order), then by the order they were made in.
#[derive(Default)]
struct Groups(BTreeMap<u16, Vec<(u16, usize, Item)>>);

impl Groups {
    fn add(&mut self, group: u16, order: u16, item: Item) {
        let list = self.0.entry(group).or_default();
        let seq = list.len();
        list.push((order, seq, item));
    }

    /// The groups in order, each sorted.
    fn into_groups(self) -> Vec<Vec<Item>> {
        self.0
            .into_values()
            .map(|mut list| {
                list.sort_by_key(|(order, seq, _)| (*order, *seq));
                list.into_iter().map(|(_, _, item)| item).collect()
            })
            .collect()
    }
}

/// Groups joined by separators.
fn joined(groups: Vec<Vec<Item>>) -> Vec<Item> {
    let mut items = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !items.is_empty() {
            items.push(Item::Separator);
        }
        items.extend(group);
    }
    items
}

/// `items` without those whose command is not `registered`, then without a submenu that has none and a
/// separator that parts nothing. What the system carries out by itself stays.
fn offered(items: Vec<Item>, registered: &impl Fn(&str) -> bool) -> Vec<Item> {
    let kept = items.into_iter().filter_map(|item| match item {
        // A field's text is edited by no command.
        Item::Run { ref run, .. } => {
            (registered(&run.id) || crate::keys::Edit::of(run).is_some()).then_some(item)
        }
        Item::Submenu { title, items } => {
            let items = offered(items, registered);
            (!items.is_empty()).then_some(Item::Submenu { title, items })
        }
        Item::Separator | Item::System(_) => Some(item),
    });
    let mut out: Vec<Item> = Vec::new();
    for item in kept {
        let parts = !matches!(out.last(), None | Some(Item::Separator));
        if parts || !matches!(item, Item::Separator) {
            out.push(item);
        }
    }
    out.pop_if(|last| matches!(last, Item::Separator));
    out
}

pub(crate) fn run(id: &str, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// The most rows of open windows in the Window menu.
const WINDOWS_MOST: usize = 9;

/// The open documents in the order they were opened, each by the name its rows have, two of one
/// name numbered.
pub(crate) fn window_names(shell: &Shell) -> Vec<(WindowId, String)> {
    names_by(shell, shortened)
}

/// [`window_names`], each name brought to its length by `short`: the row of tabs has its own.
pub(crate) fn names_by(shell: &Shell, short: impl Fn(&str) -> String) -> Vec<(WindowId, String)> {
    let session = shell.session();
    // The tab Differences is no file: it has its own name and numbers none.
    let (tabs, open): (Vec<WindowId>, Vec<WindowId>) =
        (session.windows().iter()).partition(|id| session.is_differences(**id));
    let differences = shell.said(&TextKey::command_title(
        ifpdf_view_commands::TAB_DIFFERENCES,
    ));
    let names: Vec<String> = (open.iter())
        .map(|id| match shell.document_name(*id) {
            Some(name) => short(name),
            None => shell.nameless(*id),
        })
        .collect();
    (open.iter().zip(&names).enumerate())
        .map(|(at, (id, name))| {
            let same = |names: &[String]| names.iter().filter(|other| *other == name).count();
            let title = match same(&names) {
                1 => name.clone(),
                _ if shell.is_new_tab(*id) => name.clone(),
                _ => format!("{name}:{}", same(names.get(..=at).unwrap_or_default())),
            };
            (*id, title)
        })
        .chain(tabs.into_iter().map(|id| (id, differences.clone())))
        .collect()
}

/// The rows of the open documents, one group for each window in the order they were opened, the one of
/// `window` checked and always among them. macOS lists the windows by itself: there the rows are the
/// tabs of the window in front alone, where it has several.
fn open_windows(shell: &Shell, window: WindowId, platform: Platform) -> Vec<Vec<Item>> {
    let session = shell.session();
    let mut open: Vec<WindowId> = match platform {
        Platform::MacOs => session.tabs(window).to_vec(),
        _ => (session.rows().into_iter())
            .flat_map(|row| session.row_tabs(row))
            .copied()
            .collect(),
    };
    if platform == Platform::MacOs && open.len() < 2 {
        return Vec::new();
    }
    let own = open.iter().position(|id| *id == window);
    if let Some(own) = own.filter(|own| *own >= WINDOWS_MOST) {
        open.swap(WINDOWS_MOST - 1, own);
    }
    open.truncate(WINDOWS_MOST);
    let names = window_names(shell);
    let item = |id: &WindowId| Item::Run {
        title: name_of(&names, *id),
        run: front(*id),
        chord: None,
        checked: Some(*id == window),
        enabled: true,
    };
    open.chunk_by(|a, b| session.row(*a) == session.row(*b))
        .map(|row| row.iter().map(item).collect())
        .collect()
}

fn name_of(names: &[(WindowId, String)], window: WindowId) -> String {
    let name = names.iter().find(|(id, _)| *id == window);
    name.map(|(_, name)| name.clone()).unwrap_or_default()
}

/// Move Tab to Window: the other windows, each by the name of the document it shows.
fn other_windows(shell: &Shell, window: WindowId) -> Vec<Item> {
    let session = shell.session();
    let names = window_names(shell);
    let enabled = session.command_available(window, TAB_MOVE.as_str());
    (session.rows().into_iter())
        .filter(|row| Some(*row) != session.row(window))
        .filter_map(|row| session.row_shown(row))
        .map(|to| Item::Run {
            title: name_of(&names, to),
            run: run(TAB_MOVE.as_str(), json!({ "to": to.0 })),
            chord: None,
            checked: None,
            enabled,
        })
        .collect()
}

/// The menu of a tab, whose rows run in its document.
pub(crate) fn tab_entries() -> Vec<MenuEntry> {
    let entry = |label, id: CommandId| MenuEntry::Run {
        label: Text::Key(label),
        run: Invocation::bare(id.as_str()),
        checked: None,
        swatch: None,
    };
    vec![
        entry(TextKey::message("menu-close-tab"), CLOSE_WINDOW),
        entry(TextKey::command_title(TAB_CLOSE_OTHERS), TAB_CLOSE_OTHERS),
        MenuEntry::Separator,
        entry(TextKey::message("menu-tab-new-window"), TAB_MOVE),
    ]
}

/// The list of the documents in the window of `window`, the one shown checked.
pub(crate) fn all_tabs(shell: &Shell, window: WindowId) -> Vec<MenuEntry> {
    let names = window_names(shell);
    let tabs = shell.session().tabs(window).iter();
    tabs.map(|tab| MenuEntry::Run {
        label: Text::Plain(name_of(&names, *tab)),
        run: front(*tab),
        checked: Some(*tab == window),
        swatch: None,
    })
    .collect()
}

/// The speeds of the blinking of two files, in milliseconds.
const SPEEDS: [u32; 6] = [300, 500, 800, 1000, 1500, 2000];

/// The rows of one, two and three panes, which the buttons of the comparison bar say too.
pub(crate) const PANES_TEXTS: [&str; ifpdf_view_commands::PANES_MOST] =
    ["panes-one", "panes-two", "panes-three"];

/// A row for each of [`SPEEDS`]: its words, what it runs, whether it is the one kept.
fn speed_rows(shell: &Shell) -> impl Iterator<Item = (Text, Invocation, bool)> {
    let kept = shell.session().blink_every();
    SPEEDS.into_iter().map(move |every| {
        let seconds = (f64::from(every) / 1000.0).to_string();
        let words = Text::Message {
            key: TextKey::message("menu-blink-every"),
            args: vec![("seconds", seconds)],
        };
        let run = run(TAB_BLINK.as_str(), json!({ "every": every }));
        (words, run, every == kept)
    })
}

/// The command that brings the document of `window` to the front.
pub(crate) fn front(window: WindowId) -> Invocation {
    run(WINDOW_FRONT.as_str(), json!({ "window": window.0 }))
}

/// Window › Link With: a row for each window that `window` can be linked with, by its
/// name in the Window menu, checked where the two are linked: its press takes that one out. Every
/// one of them, for one left out could not be linked at all.
fn link_rows(shell: &Shell, window: WindowId) -> Vec<(String, Invocation, bool)> {
    let linked = shell.session().linked_with(window);
    let partners = shell.session().link_partners(window);
    (window_names(shell).into_iter())
        .filter(|(id, _)| partners.contains(id))
        .map(|(id, name)| {
            let together = linked.contains(&id);
            let settings = json!({ "window": id.0, "on": !together });
            (name, run(LINK.as_str(), settings), together)
        })
        .collect()
}

/// The menu of a linked window's sign: the rows of Link With, a line, Unlink, whether it moves alone.
pub(crate) fn link_entries(shell: &Shell, window: WindowId) -> Vec<MenuEntry> {
    let rows = link_rows(shell, window).into_iter();
    let mut entries: Vec<MenuEntry> = rows
        .map(|(name, run, together)| MenuEntry::Run {
            label: Text::Plain(name),
            run,
            checked: Some(together),
            swatch: None,
        })
        .collect();
    if !entries.is_empty() {
        entries.push(MenuEntry::Separator);
    }
    entries.push(MenuEntry::Run {
        label: Text::Key(TextKey::message("menu-unlink")),
        run: Invocation::bare(UNLINK.as_str()),
        checked: None,
        swatch: None,
    });
    entries.push(MenuEntry::Run {
        label: Text::Key(TextKey::command_title(LINK_ALONE)),
        run: Invocation::bare(LINK_ALONE.as_str()),
        checked: Some(shell.session().linked_alone(window)),
        swatch: None,
    });
    entries
}

/// The menu of a row that the menu key opens: what its right click runs,
/// checked where the row is `selected`; then of a row in an order of the person's the moves up and
/// down.
pub(crate) fn row_entries(
    context: &Invocation,
    selected: bool,
    moves: [Option<Invocation>; 2],
) -> Vec<MenuEntry> {
    let entry = |label, run, checked| MenuEntry::Run {
        label: Text::Key(label),
        run,
        checked,
        swatch: None,
    };
    let title = TextKey::message(format!("command-{}", context.id.replace('.', "-")));
    let mut entries = vec![entry(title, context.clone(), Some(selected))];
    let moves = (["row-move-up", "row-move-down"].into_iter()).zip(moves);
    let moves: Vec<_> = moves
        .filter_map(|(label, run)| Some(entry(TextKey::message(label), run?, None)))
        .collect();
    if !moves.is_empty() {
        entries.push(MenuEntry::Separator);
        entries.extend(moves);
    }
    entries
}

/// What the menu key at a row asked for: the row, its box in the window, what its right click runs and
/// whether it is selected.
pub(crate) struct RowAsked {
    pub row: WidgetId,
    pub of: Rect,
    pub context: Invocation,
    pub selected: bool,
}

/// A row's menu to open: the row, its box in the window, its name where its widgets do not give it, and
/// what the menu has.
struct Entries {
    row: WidgetId,
    of: Rect,
    name: Option<Text>,
    entries: Vec<MenuEntry>,
}

/// The menu of a row in a window that keeps it itself, a panel's own and Settings: asked for by
/// the row, opened and taken away by the window's next round.
#[derive(Default)]
pub(crate) struct RowMenu {
    asked: Cell<Option<Entries>>,
    /// The row it is open of, while it is.
    row: Cell<Option<WidgetId>>,
}

impl RowMenu {
    pub(crate) fn ask(&self, asked: RowAsked) {
        self.asked.set(Some(Entries {
            row: asked.row,
            of: asked.of,
            name: None,
            entries: row_entries(&asked.context, asked.selected, [None, None]),
        }));
    }

    /// The menu of the row `row` with entries of its own, told by `name`.
    pub(crate) fn ask_with(&self, row: WidgetId, of: Rect, name: Text, entries: Vec<MenuEntry>) {
        let name = Some(name);
        self.asked.set(Some(Entries {
            row,
            of,
            name,
            entries,
        }));
    }

    /// The row whose menu is open.
    pub(crate) fn row(&self) -> Option<WidgetId> {
        self.row.get()
    }

    /// The row is another widget now, made anew, or gone, and the menu goes with it.
    pub(crate) fn follows(&self, row: Option<WidgetId>) {
        self.row.set(row);
    }

    /// The menu closed: the row, which is to have the focus again.
    pub(crate) fn closed(&self) -> Option<WidgetId> {
        self.row.take()
    }

    /// Takes away the menu that is over, and opens the one asked for, attached to the `root`.
    pub(crate) fn refresh<W: Widget + FromDynWidget + ?Sized>(
        &self,
        tree: &mut impl Tree,
        root: WidgetTag<W>,
        texts: &Texts,
    ) {
        let asked = self.asked.take();
        if self.row.get().is_none() || asked.is_some() {
            tree.edit(root, |mut root| {
                if let Some(id) = root.ctx.get_attached_subwindow::<ToolMenu>() {
                    root.ctx.remove_subwindow(id);
                }
            });
        }
        if let Some(asked) = asked {
            let rows = crate::frame::menu_rows(texts, &asked.entries);
            let name = match &asked.name {
                Some(name) => crate::content::text(texts, name),
                None => row_name(tree, asked.row),
            };
            let menu = ToolMenu::of_row(rows, asked.of).named(name);
            self.row.set(Some(asked.row));
            tree.edit(root, |mut root| {
                let menu = NewWidget::new(menu);
                (root.ctx).create_attached_subwindow(SubwindowType::Other, menu, Point::ZERO);
            });
        }
    }
}

/// The name of a row, by which its menu is told: the words that name the row itself.
pub(crate) fn row_name(tree: &impl Tree, row: WidgetId) -> String {
    use crate::widgets::elided::Elided;
    use crate::widgets::list_row::ListRow;
    let named = tree.look(row, |row| {
        let row = row.downcast::<ListRow>();
        row.map_or_else(Vec::new, |row| row.inner().words().to_vec())
    });
    let word = |id: &WidgetId| {
        let text = tree.look(*id, |word| {
            let label = word.downcast::<masonry::widgets::Label>();
            let label = label.map(|label| label.inner().text().to_string());
            let elided = || Some(word.downcast::<Elided>()?.inner().text().to_string());
            label.or_else(elided)
        });
        text.flatten()
    };
    let words: Vec<String> = named.iter().flatten().filter_map(word).collect();
    words.join(" ")
}

/// `menus` as macOS has them with a window of `front` in front, which would lose to the menu bar the
/// keys it takes itself: the Help window its own, the Settings window every key
/// while its page of the keys `takes` them. The items run as before; the system's keep theirs,
/// and Edit's never take one from a window of ours (`platform::macos`).
#[cfg(any(target_os = "macos", target_os = "windows", test))]
pub(crate) fn of_front(mut menus: Vec<Menu>, front: Fields, takes: bool) -> Vec<Menu> {
    fn strip(items: &mut [Item], keeps: &dyn Fn(Chord) -> bool) {
        for item in items {
            match item {
                Item::Run { chord, .. } => *chord = chord.filter(|chord| keeps(*chord)),
                Item::Submenu { items, .. } => strip(items, keeps),
                Item::Separator | Item::System(_) => {}
            }
        }
    }
    let keeps: &dyn Fn(Chord) -> bool = match front {
        Fields::Help => &|chord| HelpTextStep::of(chord).is_none(),
        Fields::Settings if takes => &|_| false,
        _ => return menus,
    };
    menus
        .iter_mut()
        .for_each(|menu| strip(&mut menu.items, keeps));
    menus
}

/// The menus of `window` for `platform`: no item whose command the program does not have, and no menu
/// left without one.
pub(crate) fn model(shell: &Shell, window: WindowId, platform: Platform) -> Vec<Menu> {
    let mut menus = whole(shell, window, platform);
    for menu in &mut menus {
        let items = std::mem::take(&mut menu.items);
        menu.items = offered(items, &|id| shell.session().registered(id));
    }
    menus.retain(|menu| !menu.items.is_empty());
    menus
}

/// [`model`] with all that View has, registered or not.
fn whole(shell: &Shell, window: WindowId, platform: Platform) -> Vec<Menu> {
    let registrar = shell.registrar();
    let session = shell.session();
    let texts = registrar.text_tables();
    let language = session.language();
    let text = |key: &TextKey| {
        texts
            .get(&language, key, &[])
            .unwrap_or_else(|| key.id.clone())
    };
    // A message that takes the application's name.
    let named = |message: &str| {
        let key = TextKey::message(message);
        texts
            .get(&language, &key, &[("app", shell.name().to_string())])
            .unwrap_or(key.id)
    };
    let system = |item: SystemItem| {
        Item::System(System {
            item,
            title: named(item.message()),
        })
    };
    let keys = session.shortcuts();
    let toolbar = session.arrangement(window).map(|a| a.toolbar);
    let layout = session.layout(window);
    let current = session.tool(window).unwrap_or_default();
    let mac = platform == Platform::MacOs;
    let mut menus: Vec<(MenuId, Groups)> = [
        MenuId::Application,
        MenuId::File,
        MenuId::Edit,
        MenuId::View,
        MenuId::Document,
        MenuId::Tools,
        MenuId::Window,
        MenuId::Help,
    ]
    .into_iter()
    .map(|id| (id, Groups::default()))
    .collect();
    let mut add = |menu: MenuId, group: u16, order: u16, item: Item| {
        if let Some((_, groups)) = menus.iter_mut().find(|(id, _)| *id == menu) {
            groups.add(group, order, item);
        }
    };



    let mut settings = Vec::new();
    // macOS gives a press of ⇧⌘- to the item of ⌘-, unless an item has it.
    // A window of ours keeps this press itself, but
    // over a file window of the system the menu gets it. So the command with ⇧⌘- shows it, whichever of
    // its rows has it, and the window runs the command's first keys.
    let caught = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Minus);
    let caught = keys.run_of(caught).filter(|_| mac).map(|run| (run, caught));
    let several = session.tabs(window).len() > 1;
    for spec in registrar.registry().specs() {
        let Some(place) = spec.menu else { continue };
        if mac && spec.id == ifpdf_view_commands::MINIMIZE {
            continue;
        }
        if !session.offers(spec.id.as_str()) || spec.id == CLOSE_ALL_TABS && !several {
            continue;
        }
        // A program without anything for a toolbar has none to show, hide or customize.
        if [WINDOW_TOOLBAR, TOOLBAR_CUSTOMIZE].contains(&spec.id) && !shell.has_toolbar() {
            continue;
        }
        let shown = match spec.id {
            id if id == WINDOW_TOOLBAR => Some((toolbar, "toolbar")),
            id if id == WINDOW_SIDE => Some((layout.map(|a| a.side), "side-panel")),
            id if id == WINDOW_COMPARISON_BAR => {
                Some((Some(session.comparison_bar()), "comparison-bar"))
            }
            _ => None,
        };
        let checked = match shown {
            Some((shown, _)) => shown,
            None => crate::shell::orientation_check(session, window, spec.id).or_else(|| {
                registrar
                    .registry()
                    .checked(spec.id.as_str(), session, window)
            }),
        };
        let ready = (spec.id == UPDATE_CHECK).then(|| session.update_ready());
        let title = match spec.id {
            _ if let Some((_, args)) = ready.flatten() => {
                let key = TextKey::message("menu-update");
                texts.get(&language, &key, &args).unwrap_or(key.id)
            }
            id if id == ABOUT => named("menu-about"),
            id if id == QUIT && platform == Platform::MacOs => named("menu-quit"),
            id if id == QUIT && platform == Platform::Windows => named("menu-exit"),
            id if id == CLOSE_WINDOW && several => text(&TextKey::message("menu-close-tab")),
            id if id == CLOSE_WINDOW || id == CLOSE_ALL_TABS => {
                text(&TextKey::message("menu-close-window"))
            }
            _ => text(&TextKey::command_title(spec.id)),
        };
        let run = Invocation::bare(spec.id.as_str());
        let caught = caught.filter(|(of, _)| **of == run);
        let mut item = Item::Run {
            title,
            chord: caught.map_or_else(|| keys.of_command(&run.id), |(_, chord)| Some(chord)),
            run,
            checked,
            enabled: session.command_available(window, spec.id.as_str()),
        };
        let mut place = (place.menu, place.group, place.order);
        if spec.id == APP_SETTINGS || spec.id == APP_EXTENSIONS {
            if mac {
                settings.push(item);
                continue;
            }
            place = (MenuId::Edit, 2, place.2);
        }
        // Off macOS About ends the Help menu, and the updates stand over it.
        if !mac && spec.id == UPDATE_CHECK {
            place.2 = 0;
        }
        if mac && let Some((shown, name)) = shown {
            // at the end of View, titled by the state, no check.
            let verb = if shown.unwrap_or(true) {
                "hide"
            } else {
                "show"
            };
            if let Item::Run { title, checked, .. } = &mut item {
                *title = text(&TextKey::message(format!("menu-{verb}-{name}")));
                *checked = None;
            }
            place = (MenuId::View, u16::MAX, place.2);
        }
        add(place.0, place.1, place.2, item);
    }
    // the submenu Edge Smoothing, after Smooth Edges, from `view.smoothing.set`
    // alone, the window's mode checked.
    let mode = session.view(window).map(|view| view.smoothing().mode());
    let smoothing = Item::Submenu {
        title: text(&TextKey::message("menu-edge-smoothing")),
        items: SmoothingMode::ALL
            .into_iter()
            .map(|each| Item::Run {
                title: text(&TextKey::message(format!("menu-smoothing-{}", each.name()))),
                run: run(SMOOTHING_SET.as_str(), json!({ "mode": each.name() })),
                chord: None,
                checked: Some(mode == Some(each)),
                enabled: session.command_available(window, SMOOTHING_SET.as_str()),
            })
            .collect(),
    };
    add(MenuId::View, SMOOTHING_GROUP, 2, smoothing);
    // the submenu Arrange, after New Window. By `platform`, for one session makes the menus
    // of three systems: on Linux there is none.
    if platform != Platform::Linux {
        let row = |title: &str, id: &str| Item::Run {
            title: text(&TextKey::message(title)),
            run: Invocation::bare(id),
            chord: keys.of_command(id),
            checked: None,
            enabled: session.command_available(window, id),
        };
        let arrange = Item::Submenu {
            title: text(&TextKey::message("menu-arrange")),
            items: vec![
                row("menu-arrange-side", "window.arrange.side"),
                row("menu-arrange-stacked", "window.arrange.stacked"),
            ],
        };
        add(MenuId::Window, 0, 2, arrange);
    }
    // Link With and Unlink after Arrange, on every system; no window to link with, no
    // submenu.
    let rows: Vec<Item> = (link_rows(shell, window).into_iter())
        .map(|(title, run, together)| Item::Run {
            title,
            run,
            chord: None,
            checked: Some(together),
            enabled: true,
        })
        .collect();
    if !rows.is_empty() {
        let link = Item::Submenu {
            title: text(&TextKey::message("menu-link-with")),
            items: rows,
        };
        add(MenuId::Window, 0, 3, link);
    }
    let unlink = Item::Run {
        title: text(&TextKey::message("menu-unlink")),
        run: Invocation::bare(UNLINK.as_str()),
        chord: keys.of_command(UNLINK.as_str()),
        checked: None,
        enabled: session.command_available(window, UNLINK.as_str()),
    };
    add(MenuId::Window, 0, 3, unlink);
    let alone = Item::Run {
        title: text(&TextKey::command_title(LINK_ALONE)),
        run: Invocation::bare(LINK_ALONE.as_str()),
        chord: keys.of_command(LINK_ALONE.as_str()),
        checked: Some(session.linked_alone(window)),
        enabled: session.command_available(window, LINK_ALONE.as_str()),
    };
    add(MenuId::Window, 0, 3, alone);
    // the speeds right after Blink Files.
    let blinks = session.command_available(window, TAB_BLINK.as_str());
    let speeds = Item::Submenu {
        title: text(&TextKey::message("menu-blink-speed")),
        items: speed_rows(shell)
            .map(|(words, run, kept)| Item::Run {
                title: words.words(Some(texts), &language),
                run,
                chord: None,
                checked: Some(kept),
                enabled: blinks,
            })
            .collect(),
    };
    add(MenuId::Window, 1, 4, speeds);
    // how many tabs stand side by side, and the last row takes the active one's pane away.
    let (tabs, panes) = (session.tabs(window).len(), session.panes(window).len());
    let count = |(at, id): (usize, &&'static str)| Item::Run {
        title: text(&TextKey::message(*id)),
        run: run(PANES.as_str(), json!({ "count": at + 1 })),
        chord: None,
        checked: Some(at + 1 == panes),
        enabled: at < tabs,
    };
    let close = Item::Run {
        title: text(&TextKey::command_title(PANE_CLOSE)),
        run: Invocation::bare(PANE_CLOSE.as_str()),
        chord: keys.of_command(PANE_CLOSE.as_str()),
        checked: None,
        enabled: session.command_available(window, PANE_CLOSE.as_str()),
    };
    let beside = Item::Submenu {
        title: text(&TextKey::command_title(PANES)),
        items: (PANES_TEXTS.iter().enumerate().map(count))
            .chain([Item::Separator, close])
            .collect(),
    };
    add(MenuId::Window, 1, 7, beside);
    // the two of Move Tab, before Merge All Windows; no other window, no submenu.
    let out = Item::Run {
        title: text(&TextKey::message("menu-tab-new-window")),
        run: Invocation::bare(TAB_MOVE.as_str()),
        chord: None,
        checked: None,
        enabled: several && session.command_available(window, TAB_MOVE.as_str()),
    };
    add(MenuId::Window, 1, 8, out);
    let others = other_windows(shell, window);
    if !others.is_empty() {
        let to = Item::Submenu {
            title: text(&TextKey::message("menu-tab-to-window")),
            items: others,
        };
        add(MenuId::Window, 1, 9, to);
    }
    // Open Recent after Open…, the newest first, then Clear Menu; none listed, no
    // submenu. A row runs what a drop of its file does where the program names a command for files.
    let recent = session.recent();
    if !recent.is_empty() {
        let files = session.edges().files.as_ref();
        let enabled = files.is_none_or(|files| session.command_available(window, &files.command));
        let mut items: Vec<Item> = recent
            .titles()
            .into_iter()
            .map(|(title, path)| Item::Run {
                title,
                run: match files {
                    Some(files) => of_files(files, &[path]),
                    None => Invocation::open_path(&path),
                },
                chord: None,
                checked: None,
                enabled,
            })
            .collect();
        items.push(Item::Separator);
        items.push(Item::Run {
            title: text(&TextKey::command_title(RECENT_CLEAR)),
            run: Invocation::bare(RECENT_CLEAR.as_str()),
            chord: None,
            checked: None,
            enabled: true,
        });
        let title = text(&TextKey::message("menu-open-recent"));
        add(MenuId::File, 0, 1, Item::Submenu { title, items });
    }
    // a tool that a check's section holds is not listed; its check's item opens it.
    // Nor one that a command of its own id stands for.
    let held = |id: &str| {
        registrar
            .registry()
            .specs()
            .any(|spec| spec.id.as_str() == id)
            || session
                .checks_offered()
                .any(|check| check.tool() == Some(id))
    };
    let tools = (registrar.tools()).filter(|(_, tool)| !held(tool.id) && session.offers(tool.id));
    for (order, (_, tool)) in tools.enumerate() {
        let item = Item::Run {
            title: text(&TextKey::tool_title(tool.id)),
            run: run(TOOL_PICK.as_str(), json!({ "id": tool.id })),
            chord: keys.of_tool(tool.id),
            checked: Some(tool.id == current),
            enabled: session.tool_available(window, tool.id),
        };
        add(MenuId::Tools, 0, order as u16, item);
    }
    // the quality control tools, in the palette's order.
    let on = session.check(window).map(|check| check.spec().id);
    for (order, check) in session.checks_offered().enumerate() {
        let id = check.spec().id;
        let item = Item::Run {
            title: text(&TextKey::check_menu(id)),
            run: run(CHECK_PICK.as_str(), json!({ "id": id })),
            chord: keys.of_check(id),
            checked: Some(on == Some(id)),
            enabled: !session.gray(id),
        };
        add(MenuId::Tools, 1, order as u16, item);
    }
    let panels = session.offered_panels();
    let drawers = session.drawers_offered(window);
    let stands = session.stands_among(window, &drawers);
    for (order, drawer) in drawers.iter().enumerate() {
        let open = stands == Some(drawer.id);
        let item = Item::Run {
            title: text(&TextKey::panel_title(drawer.id)),
            run: run(WINDOW_DRAWER.as_str(), json!({ "id": drawer.id })),
            chord: None,
            checked: Some(open),
            enabled: true,
        };
        add(MenuId::Window, 3, order as u16, item);
    }
    // Help's two report items run `log.report` with `attach` false and true,
    // after "Save Timing Log…" (order 1) and before the setting (order 2).
    for (title, attach) in [("menu-report-without", false), ("menu-report-with", true)] {
        let item = Item::Run {
            title: text(&TextKey::message(title)),
            run: run(
                ifpdf_view_commands::timing::LOG_REPORT.as_str(),
                json!({ "attach": attach }),
            ),
            chord: None,
            checked: None,
            enabled: true,
        };
        add(MenuId::Help, 1, 1, item);
    }
    let sections: Vec<_> = (panels.iter().copied())
        .filter(|spec| spec.is_side() && session.has_section(spec, window))
        .collect();
    let state = |id: &str| layout.and_then(|a| a.section(id));
    for (order, section) in sections.iter().enumerate() {
        let item = Item::Run {
            title: text(&TextKey::panel_title(section.id)),
            run: run(WINDOW_SECTION.as_str(), json!({ "id": section.id })),
            chord: None,
            // What is on the screen: none while the side panel is hidden.
            checked: Some(
                layout.is_some_and(|a| a.side) && state(section.id).is_some_and(|s| s.open),
            ),
            enabled: true,
        };
        add(MenuId::Window, 4, order as u16, item);
    }
    if !sections.is_empty() {
        let submenu =
            |title: &str, item: &dyn Fn(&str) -> (Invocation, Option<bool>)| Item::Submenu {
                title: text(&TextKey::message(title)),
                items: sections
                    .iter()
                    .map(|section| {
                        let (run, checked) = item(section.id);
                        Item::Run {
                            title: text(&TextKey::panel_title(section.id)),
                            run,
                            chord: None,
                            checked,
                            enabled: true,
                        }
                    })
                    .collect(),
            };
        let fold = submenu("menu-fold-section", &|id| {
            let folded = state(id).is_some_and(|s| s.folded);
            (
                run(SECTION_FOLD.as_str(), json!({ "id": id })),
                Some(folded),
            )
        });
        let up = submenu("menu-move-section-up", &|id| {
            (
                run(SECTION_MOVE.as_str(), json!({ "id": id, "by": -1 })),
                None,
            )
        });
        let down = submenu("menu-move-section-down", &|id| {
            (
                run(SECTION_MOVE.as_str(), json!({ "id": id, "by": 1 })),
                None,
            )
        });
        add(MenuId::Window, 5, 0, fold);
        add(MenuId::Window, 5, 1, up);
        add(MenuId::Window, 5, 2, down);
    }
    // In the usual arrangement every drawer has its icon.
    if session.command_available(window, DRAWER_SHOWN.as_str()) {
        let item = |drawer: &PanelSpec| Item::Run {
            title: text(&TextKey::panel_title(drawer.id)),
            run: run(DRAWER_SHOWN.as_str(), json!({ "id": drawer.id })),
            chord: None,
            checked: Some(session.drawer_shown(window, drawer.id)),
            enabled: true,
        };
        let shown = Item::Submenu {
            title: text(&TextKey::message("menu-visible-drawers")),
            items: drawers.into_iter().map(item).collect(),
        };
        add(MenuId::Window, 5, 3, shown);
    }
    // Every panel with a full mode, a drawer too.
    let with_full: Vec<_> = panels.iter().filter(|spec| spec.full_mode).collect();
    if !with_full.is_empty() {
        let full = Item::Submenu {
            title: text(&TextKey::command_title(SECTION_FULL)),
            items: with_full
                .iter()
                .map(|panel| Item::Run {
                    title: text(&TextKey::panel_title(panel.id)),
                    run: run(SECTION_FULL.as_str(), json!({ "id": panel.id })),
                    chord: None,
                    checked: Some(state(panel.id).is_some_and(|s| s.full)),
                    enabled: true,
                })
                .collect(),
        };
        add(MenuId::Window, 5, 4, full);
    }

    let mut groups: BTreeMap<String, Vec<Vec<Item>>> = BTreeMap::new();
    let mut order = Vec::new();
    for (id, list) in menus {
        let key = format!("{id:?}");
        order.push((id, key.clone()));
        groups.insert(key, list.into_groups());
    }
    // The program's own Undo and Redo, under the titles of their commands.
    let undoes = [Edit::Undo, Edit::Redo].map(|edit| {
        let spec = shell.undo_command(edit)?;
        Some((edit, text(&TextKey::command_title(spec.id)), spec.id))
    });
    if mac {
        let mut edit = [
            vec![SystemItem::Undo, SystemItem::Redo],
            vec![
                SystemItem::Cut,
                SystemItem::Copy,
                SystemItem::Paste,
                SystemItem::SelectAll,
            ],
        ]
        .map(|group| group.into_iter().map(system).collect::<Vec<_>>());
        for (item, own) in edit.iter_mut().flatten().zip(undoes) {
            if let (Item::System(System { title, .. }), Some((_, own, _))) = (item, own) {
                *title = own;
            }
        }
        // What a program above puts into this menu stands behind the system's own.
        groups
            .entry(format!("{:?}", MenuId::Edit))
            .or_default()
            .splice(0..0, edit);
    } else if let Some(edit) = groups.get_mut(&format!("{:?}", MenuId::Edit)) {
        // Lit by the round where a text field has the focus ([`light`]).
        edit.splice(0..0, of_text(&text, [false; 4]));
        let own = (undoes.into_iter().flatten()).map(|(edit, title, id)| Item::Run {
            title,
            run: edit.run(),
            chord: keys.of_command(id.as_str()),
            checked: None,
            enabled: session.command_available(window, id.as_str()),
        });
        edit.insert(0, own.collect());
    }
    let mut take = |key: &str| groups.remove(key).unwrap_or_default();
    let mut application = take("Application");
    let mut file = take("File");
    let mut help = take("Help");
    let mut window_menu = take("Window");
    if mac {
        let about = if application.is_empty() {
            Vec::new()
        } else {
            application.remove(0)
        };
        let rest: Vec<Item> = application.into_iter().flatten().collect();
        application = vec![
            about,
            settings,
            vec![system(SystemItem::Services)],
            vec![
                system(SystemItem::Hide),
                system(SystemItem::HideOthers),
                system(SystemItem::ShowAll),
            ],
            rest,
        ];
        let mut with_system = vec![vec![system(SystemItem::Minimize), system(SystemItem::Zoom)]];
        with_system.append(&mut window_menu);
        with_system.append(&mut open_windows(shell, window, platform));
        with_system.push(vec![system(SystemItem::BringAllToFront)]);
        window_menu = with_system;
    } else {
        let mut groups = application.into_iter();
        if let Some(first) = groups.next() {
            help.push(first);
        }
        file.extend(groups);
        window_menu.append(&mut open_windows(shell, window, platform));
        application = Vec::new();
    }
    let mut out = Vec::new();
    for (id, key) in order {
        let list = match key.as_str() {
            "Application" => std::mem::take(&mut application),
            "File" => std::mem::take(&mut file),
            "Help" => std::mem::take(&mut help),
            "Window" => std::mem::take(&mut window_menu),
            other => take(other),
        };
        let items = joined(list);
        if items.is_empty() {
            continue;
        }
        let title = match id {
            MenuId::Application => shell.name().to_string(),
            _ => text(&TextKey::message(format!("menu-{}", key.to_lowercase()))),
        };
        out.push(Menu { id, title, items });
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use ifpdf_view_commands::{
        APP_EXTENSION, Chord, Invocation, KEYS_SET, Key, Language, MINIMIZE, MenuId, Mods, Origin,
        Registrar, TOOL_PICK, TextKey, ViewExtension, WINDOW_COMPARISON_BAR, WINDOW_SIDE,
        WINDOW_TOOLBAR, WindowId, WindowRequest, menu_place,
    };
    use ifpdf_view_drawing::EngineRender;
    use ifpdf_view_extension as wire;
    use serde_json::json;

    use super::{Item, Menu, Platform, System, SystemItem, model, of_front};
    use crate::frame::bound_chord;
    use crate::shell::{Shell, ToolbarEntry};
    use crate::testing::chord_text;
    use crate::view::tests::{File as PdfFile, three_pages};
    use crate::windows::Fields;

    pub(crate) fn shell() -> (Shell, WindowId) {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(EngineRender), None, None)
            .expect("the shell starts");
        shell.set_map(false);
        let window = shell.open_window();
        (shell, window)
    }

    /// every item View's menus have is of a command it registers, with a document open and
    /// without.
    #[test]
    fn view_loses_no_item() {
        let (mut shell, w) = shell();
        let file = PdfFile::new("no item lost", &three_pages());
        for open in [false, true] {
            if open {
                let path = file.path().to_str().expect("a Unicode path");
                shell.run(w, Invocation::open_path(path));
                shell.settle();
            }
            for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
                let whole = super::whole(&shell, w, platform);
                assert_eq!(model(&shell, w, platform), whole, "{platform:?}, {open}");
            }
        }
    }

    /// An item as a line: its title with its check, "-" for a separator.
    fn line(item: &Item) -> String {
        match item {
            Item::Run { title, checked, .. } => match checked {
                Some(true) => format!("{title} ✓"),
                Some(false) => format!("{title} ·"),
                None => title.clone(),
            },
            Item::Submenu { title, .. } => format!("{title} ›"),
            Item::Separator => "-".to_string(),
            Item::System(System { title, .. }) => title.clone(),
        }
    }

    fn lines(items: &[Item]) -> Vec<String> {
        items.iter().map(line).collect()
    }

    /// the two items of Help that open what a program may not have, the help on its
    /// site and the list of licenses: without it the item is not there, and the rest of Help stays.
    #[test]
    fn no_site_no_help_on_the_web() {
        type Tell = fn(&mut Shell, bool);
        let items: [(&str, &str, &str, Tell); 2] = [
            (
                "help.site",
                "Help on the Web",
                "Keyboard Shortcuts",
                Shell::set_site,
            ),
            (
                "help.licenses",
                "Third-Party Licenses",
                "-",
                Shell::set_licenses,
            ),
        ];
        for (id, title, before, tell) in items {
            let (mut shell, window) = shell();
            let help = |shell: &Shell| {
                let menus = model(shell, window, Platform::Linux);
                lines(&menu(&menus, MenuId::Help).items)
            };
            let with = help(&shell);
            tell(&mut shell, false);
            let without = help(&shell);
            let at = with.iter().position(|item| item == title);
            let at = at.unwrap_or_else(|| panic!("{title}"));
            assert_eq!(with[at - 1], before);
            let mut rest = with;
            rest.remove(at);
            // The separator goes with the only item of its group.
            if before == "-" {
                rest.remove(at - 1);
            }
            assert_eq!(without, rest);
            // Run by its id, it is a command nobody registered, not a switched-off extension's.
            let refused = shell.try_run(window, Invocation::bare(id));
            assert_eq!(refused.expect_err(title).code, "command.unknown");
        }
    }

    fn menu(menus: &[Menu], id: MenuId) -> &Menu {
        menus
            .iter()
            .find(|menu| menu.id == id)
            .unwrap_or_else(|| panic!("a menu {id:?}"))
    }

    /// of View's menus on macOS the three items of the page's zoom alone lose
    /// their key for the Help window; every other item is as it was.
    #[test]
    fn the_help_window_takes_three_keys_of_the_menus() {
        fn runs(items: &[Item], out: &mut Vec<(String, Option<Chord>)>) {
            for item in items {
                match item {
                    Item::Run { run, chord, .. } => out.push((run.id.clone(), *chord)),
                    Item::Submenu { items, .. } => runs(items, out),
                    Item::Separator | Item::System(_) => {}
                }
            }
        }
        fn put_back(items: &mut [Item], of: &str, back: Chord) {
            for item in items {
                match item {
                    Item::Run { run, chord, .. } if run.id == of => *chord = Some(back),
                    Item::Submenu { items, .. } => put_back(items, of, back),
                    _ => {}
                }
            }
        }
        let (shell, window) = shell();
        let whole = model(&shell, window, Platform::MacOs);
        let mut help = of_front(whole.clone(), Fields::Help, false);
        let [mut before, mut after] = [Vec::new(), Vec::new()];
        whole.iter().for_each(|menu| runs(&menu.items, &mut before));
        help.iter().for_each(|menu| runs(&menu.items, &mut after));
        let lost: Vec<(String, Chord)> = (before.iter().zip(&after))
            .filter(|(before, after)| before != after)
            .filter_map(|((id, chord), _)| Some((id.clone(), (*chord)?)))
            .collect();
        let ids: Vec<&str> = lost.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["view.zoom.fit", "view.zoom.in", "view.zoom.out"]);
        for (id, chord) in &lost {
            help.iter_mut()
                .for_each(|menu| put_back(&mut menu.items, id, *chord));
        }
        assert_eq!(help, whole, "all else as it was");
    }

    /// on macOS alone the item of a command with ⇧⌘- among its keys shows them, and
    /// the item of ⌘- keeps its own. Defect: with no item of ⇧⌘- macOS gives the press to ⌘-, and a
    /// prepress set zooms out in place of rotating.
    #[test]
    fn the_item_of_shift_command_minus() {
        let (mut shell, window) = shell();
        let id = json!({ "id": "prepress-editor" });
        shell.run(window, super::run(KEYS_SET.as_str(), id));
        let shown = |platform, of: &str| {
            let menus = model(&shell, window, platform);
            let mut items = menu(&menus, MenuId::View).items.iter();
            items.find_map(|item| match item {
                Item::Run { run, chord, .. } if run.id == of => *chord,
                _ => None,
            })
        };
        let [shift, minus, r] = [
            (Mods::PRIMARY.with(Mods::SHIFT), Key::Minus),
            (Mods::PRIMARY, Key::Minus),
            (Mods::PRIMARY.with(Mods::SHIFT), Key::R),
        ]
        .map(|(mods, key)| Some(Chord::new(mods, key)));
        let turn = "view.turn.counterclockwise";
        assert_eq!(shown(Platform::MacOs, turn), shift);
        assert_eq!(shown(Platform::MacOs, "view.zoom.out"), minus);
        assert_eq!(shown(Platform::Windows, turn), r);
    }

    /// after `app.language` "ru" every menu's title, off macOS the Edit
    /// menu's Settings…, every toolbar button's and the zoom list's modes are the Russian
    /// table's; after "en" the menus, the toolbar and the zoom list are the ones before.
    #[test]
    fn the_language_switch() {
        let (mut shell, w) = shell();
        let platforms = [Platform::MacOs, Platform::Windows, Platform::Linux];
        let before = platforms.map(|platform| model(&shell, w, platform));
        let frame = shell.frame(w, Platform::Linux);
        let language = |shell: &mut Shell, tag: &str| {
            let run = Invocation {
                id: "app.language".to_string(),
                settings: json!({ "language": tag }),
            };
            shell.run(w, run);
            shell.settle();
        };
        language(&mut shell, "ru");
        let texts = shell.registrar().text_tables();
        let russian = |key: &TextKey| texts.get(&Language::RUSSIAN, key, &[]).expect("a text");
        let title = |id: &str| {
            let spec = (shell.registrar().registry().specs())
                .find(|spec| spec.id.as_str() == id)
                .expect("a command");
            russian(&TextKey::command_title(spec.id))
        };
        for platform in platforms {
            let menus = model(&shell, w, platform);
            for menu in &menus {
                if menu.id != MenuId::Application {
                    let key = TextKey::message(format!("menu-{:?}", menu.id).to_lowercase());
                    assert_eq!(menu.title, russian(&key), "{platform:?}");
                }
            }
            // Off macOS the Edit menu's items, Settings… and Extensions….
            if platform != Platform::MacOs {
                let titles: Vec<&str> = (menu(&menus, MenuId::Edit).items.iter())
                    .filter_map(|item| match item {
                        Item::Run { title, .. } => Some(title.as_str()),
                        _ => None,
                    })
                    .collect();
                let own = ["edit-cut", "edit-copy", "edit-paste", "edit-select-all"]
                    .map(|message| russian(&TextKey::message(message)));
                let [cut, copy, paste, all] = own;
                let set = [title("app.settings"), title("app.extensions")];
                let [settings, extensions] = set;
                let expected = [cut, copy, paste, all, settings, extensions];
                assert_eq!(titles, expected, "{platform:?}");
            }
        }
        let now = shell.frame(w, Platform::Linux);
        let mut buttons = 0;
        for (_, entry) in &now.toolbar {
            if let crate::shell::ToolbarEntry::Button(item) = entry {
                let expected = match item.run.settings.get("id") {
                    Some(tool) if item.run.id == "tool.pick" => {
                        russian(&TextKey::tool_title(tool.as_str().unwrap()))
                    }
                    _ => title(&item.run.id),
                };
                assert_eq!(item.title, expected);
                buttons += 1;
            }
        }
        assert!(buttons > 0);
        let modes: Vec<String> = (now.zoom.list.iter().take(3))
            .map(|item| match item {
                Item::Run { title, .. } => title.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        let expected = ["view.zoom.fit", "view.zoom.natural", "view.zoom.pixels"].map(title);
        assert_eq!(modes, expected);
        language(&mut shell, "en");
        assert_eq!(platforms.map(|platform| model(&shell, w, platform)), before);
        let again = shell.frame(w, Platform::Linux);
        assert_eq!((again.toolbar, again.zoom), (frame.toolbar, frame.zoom));
    }

    /// the model per platform: every command with a menu place one item, once; the
    /// application menu on macOS, its items spread elsewhere; checks follow the window; each
    /// platform's titles; on macOS Toolbar and Side Panel end View, titled by the state;
    /// every system item titled from the tables.
    #[test]
    fn menus_per_platform() {
        let (mut shell, w) = shell();
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let menus = model(&shell, w, platform);
            let runs: Vec<&str> = menus
                .iter()
                .flat_map(|menu| &menu.items)
                .filter_map(|item| match item {
                    Item::Run { run, .. } if run.settings == json!({}) => Some(run.id.as_str()),
                    _ => None,
                })
                .collect();
            for spec in shell.registrar().registry().specs() {
                // Close Window goes with several documents in the window.
                let skipped = platform == Platform::MacOs && spec.id == MINIMIZE
                    || spec.id == super::CLOSE_ALL_TABS;
                // Unlink and the window alone stand by hand after Link With, and
                // Move Tab to New Window before its submenu, with no place of their own.
                let by_hand = [super::UNLINK, super::LINK_ALONE, super::TAB_MOVE];
                let by_hand = by_hand.contains(&spec.id);
                let placed = spec.menu.is_some() || by_hand;
                let expected = usize::from(placed && !skipped);
                let count = runs.iter().filter(|id| **id == spec.id.as_str()).count();
                assert_eq!(count, expected, "{platform:?}: {}", spec.id.as_str());
            }
            // each bar's command stands in the menu `menu_place` names, where the help and
            // the list of Settings send the user.
            for bar in [WINDOW_TOOLBAR, WINDOW_COMPARISON_BAR, WINDOW_SIDE] {
                let registry = shell.registrar().registry();
                let spec = registry.specs().find(|spec| spec.id == bar);
                let spec = spec.expect("registered");
                let placed = menu_place(registry, spec, platform).map(|place| place.0);
                let holds =
                    |item: &Item| matches!(item, Item::Run { run, .. } if run.id == bar.as_str());
                let holder = menus.iter().find(|menu| menu.items.iter().any(holds));
                let holder = holder.map(|menu| menu.id);
                assert_eq!(holder, placed, "{platform:?}: {}", bar.as_str());
            }
            // Off macOS what the menu does to a text field comes first, dimmed by the model.
            // Settings… after About on macOS; elsewhere in Edit, between File
            // and View, with Primary+Comma; Extensions… right after it. On macOS Edit is
            // the system's own items alone.
            let edit = menu(&menus, MenuId::Edit);
            let items = lines(&edit.items);
            if platform == Platform::MacOs {
                let expected = ["Undo", "Redo", "-", "Cut", "Copy", "Paste", "Select All"];
                assert_eq!(items, expected);
            } else {
                let own = ["Cut", "Copy", "Paste", "-", "Select All", "-"];
                let expected = [&own[..], &["Settings…", "Extensions…"]].concat();
                assert_eq!(items, expected, "{platform:?}");
                let chords: Vec<(String, bool)> = (edit.items.iter())
                    .filter_map(|item| match item {
                        Item::Run { chord, enabled, .. } => {
                            Some((chord_text((*chord)?, platform), *enabled))
                        }
                        _ => None,
                    })
                    .collect();
                let own = ["Ctrl+X", "Ctrl+C", "Ctrl+V", "Ctrl+A"].map(|text| (text, false));
                let expected = own.into_iter().chain([("Ctrl+,", true)]);
                let expected: Vec<(String, bool)> =
                    expected.map(|(text, on)| (text.to_string(), on)).collect();
                assert_eq!(chords, expected, "{platform:?}");
            }
            for menu in &menus {
                let items = lines(&menu.items);
                assert_ne!(items.first().map(String::as_str), Some("-"));
                assert_ne!(items.last().map(String::as_str), Some("-"));
                assert!(
                    !items
                        .windows(2)
                        .any(|pair| pair[0] == "-" && pair[1] == "-")
                );
            }
        }

        let mac = model(&shell, w, Platform::MacOs);
        let ids: Vec<MenuId> = mac.iter().map(|menu| menu.id).collect();
        use MenuId::*;
        // the timing log's save gives macOS a Help menu; its setting has a check.
        // the help's items come first.
        assert_eq!(
            ids,
            [Application, File, Edit, View, Document, Tools, Window, Help]
        );
        assert_eq!(
            lines(&menu(&mac, Help).items),
            [
                "ifPDF View Help",
                "What's New",
                "Keyboard Shortcuts",
                "Help on the Web",
                "-",
                "Save Timing Log…",
                "Save Report without the File…",
                "Save Report with the File…",
                "Keep Timing Logs of Files ✓",
                "-",
                "Report a Problem…",
                "-",
                "Third-Party Licenses"
            ]
        );
        assert_eq!(
            lines(&menu(&mac, Application).items),
            [
                "About ifPDF View",
                "-",
                "Settings…",
                "Extensions…",
                "-",
                "Services",
                "-",
                "Hide ifPDF View",
                "Hide Others",
                "Show All",
                "-",
                "Quit ifPDF View"
            ]
        );
        let settings = menu(&mac, Application)
            .items
            .iter()
            .find_map(|item| match item {
                Item::Run { title, chord, .. } if title == "Settings…" => *chord,
                _ => None,
            });
        let settings = settings.map(|chord| chord_text(chord, Platform::MacOs));
        assert_eq!(settings.as_deref(), Some("⌘,"));
        let window = lines(&menu(&mac, Window).items);
        assert_eq!(window[..3], ["Minimize", "Zoom", "-"]);
        assert_eq!(
            window.last().map(String::as_str),
            Some("Bring All to Front")
        );
        assert!(!window.iter().any(|line| line.starts_with("Toolbar")));
        // no View panel has a full mode, so no Full Section.
        assert!(!window.contains(&"Full Section ›".to_string()));
        let view = lines(&menu(&mac, View).items);
        assert_eq!(
            view[view.len() - 10..],
            [
                "-",
                "Page Boxes ·",
                "Show Whole Media Box ·",
                "Switch Units",
                "Annotations on the Page ✓",
                "Next Annotation",
                "-",
                "Hide Toolbar",
                "Hide Comparison Bar",
                "Hide Side Panel"
            ]
        );
        // Every system item, once, with its table's title.
        let texts = shell.registrar().text_tables();
        let mut kinds = Vec::new();
        for item in mac.iter().flat_map(|menu| &menu.items) {
            if let Item::System(System { item, title }) = item {
                let key = TextKey::message(item.message());
                let app = [("app", "ifPDF View".to_string())];
                assert_eq!(
                    Some(title),
                    texts.get(&Language::ENGLISH, &key, &app).as_ref()
                );
                kinds.push(*item);
            }
        }
        use SystemItem as S;
        let all = [
            S::Services,
            S::Hide,
            S::HideOthers,
            S::ShowAll,
            S::Undo,
            S::Redo,
            S::Cut,
            S::Copy,
            S::Paste,
            S::SelectAll,
            S::Minimize,
            S::Zoom,
            S::BringAllToFront,
        ];
        assert_eq!(kinds, all);

        for (platform, quit) in [(Platform::Windows, "Exit"), (Platform::Linux, "Quit")] {
            let menus = model(&shell, w, platform);
            let ids: Vec<MenuId> = menus.iter().map(|menu| menu.id).collect();
            assert_eq!(ids, [File, Edit, View, Document, Tools, Window, Help]);
            let last = |id| lines(&menu(&menus, id).items).last().cloned();
            assert_eq!(last(Help).as_deref(), Some("About ifPDF View"));
            assert_eq!(last(File).as_deref(), Some(quit), "{platform:?}");
            let view = lines(&menu(&menus, View).items);
            assert!(
                !view.iter().any(|line| line.contains("Toolbar")),
                "{platform:?}"
            );
            let first = lines(&menu(&menus, Window).items).first().cloned();
            assert_eq!(first.as_deref(), Some("Minimize"));
        }


        let windows = model(&shell, w, Platform::Windows);
        let linux = model(&shell, w, Platform::Linux);
        let mut window = menu(&windows, Window).items.clone();
        let of = window.iter().position(|item| line(item) == "Arrange ›");
        let of = of.expect("Arrange is in Windows' Window menu");
        assert_eq!(line(&window[of - 1]), "New Tab");
        assert_eq!(line(&window[of - 2]), "New Window");
        window.remove(of);
        assert_eq!(window, menu(&linux, Window).items);
        assert_eq!(menu(&windows, View), menu(&linux, View));

        let linux = model(&shell, w, Platform::Linux);
        assert_eq!(
            lines(&menu(&linux, Tools).items),
            [
                "Hand ✓",
                "Magnifier ·",
                "Inkspector ·",
                "Tape Measure ·",
                "Size Gauge ·",
                "-",
                "Total Ink Coverage ·",
                "Highlight Break ·",
                "Barcodes ·",
                "Highlight Overprints ·",
                "Simulate Flexo ·",
                "Simulate Misregistration ·",
                "-",
                "Simulate Seamless Print ·",
                "Seam Lines ·"
            ]
        );
        // a quality control tool's item, checked after its own invocation.
        let coverage = |shell: &Shell| {
            let tools = model(shell, w, Platform::Linux);
            match menu(&tools, Tools).items.iter().rev().nth(6) {
                Some(Item::Run { run, checked, .. }) => (run.clone(), *checked),
                item => panic!("the Tools menu's last item but six: {item:?}"),
            }
        };
        let (pick, _) = coverage(&shell);
        for on in [true, false] {
            shell.run(w, pick.clone());
            assert_eq!(coverage(&shell), (pick.clone(), Some(on)));
        }
        // the Magnifier's item shows its key Z (its button: the toolbar's list below).
        let magnifier = menu(&linux, Tools)
            .items
            .iter()
            .find_map(|item| match item {
                Item::Run { title, chord, .. } if title == "Magnifier" => Some(*chord),
                _ => None,
            });
        let z = magnifier
            .flatten()
            .map(|chord| chord_text(chord, Platform::Linux));
        assert_eq!(z.as_deref(), Some("Z"));
        // the Timing Log window's item with Primary+Shift+T.
        let log = menu(&linux, Window)
            .items
            .iter()
            .find_map(|item| match item {
                Item::Run { title, chord, .. } if title == "Timing Log" => Some(*chord),
                _ => None,
            });
        let log = log.flatten();
        assert_eq!(
            log,
            Some(ifpdf_view_commands::Chord::new(
                ifpdf_view_commands::Mods::PRIMARY.with(ifpdf_view_commands::Mods::SHIFT),
                ifpdf_view_commands::Key::T
            ))
        );
        assert_eq!(
            lines(&menu(&linux, Window).items),
            [
                "Minimize",
                "New Window",
                "New Tab",
                "Unlink",
                "Move Linked Window Alone ·",
                "Timing Log",
                "-",
                "Next Tab",
                "Previous Tab",
                "Swap Files",
                "Blink Files ·",
                "Blink Speed ›",
                "Differences ·",
                "Align by Points ·",
                "Files Side by Side ›",
                "Move Tab to New Window",
                "Merge All Windows",
                "-",
                "Toolbar ✓",
                "Comparison Bar ✓",
                "Side Panel ✓",
                "Customize Toolbar…",
                "-",
                "Objects ·",
                "Pages ·",
                "Document ·",
                "Ink Details ·",
                "Fonts ·",
                "Annotations ·",
                "Messages ·",
                "-",
                "Navigator ✓",
                "Quality Control ✓",
                "Inks ✓",
                "-",
                "Fold Section ›",
                "Move Section Up ›",
                "Move Section Down ›",
                "-",
                "Reset Arrangement",
                "-",
                "ifPDF View ✓"
            ]
        );
        for item in &menu(&linux, Window).items {
            if let Item::Submenu { title, items } = item {
                if title == "Blink Speed" {
                    // The kept speed is checked; one file has no other, so none of them runs.
                    let speeds = ["0.3", "0.5", "0.8", "1", "1.5", "2"];
                    let every = speeds.map(|one| {
                        let mark = if one == "0.8" { "✓" } else { "·" };
                        format!("Every {one} s {mark}")
                    });
                    assert_eq!(lines(items), every);
                    continue;
                }
                if title == "Files Side by Side" {
                    // With one file there is no other to bring and no pane to close.
                    let rows = [
                        "One File ✓",
                        "Two Files Side by Side ·",
                        "Three Files Side by Side ·",
                        "-",
                        "Close Pane",
                    ];
                    assert_eq!(lines(items), rows);
                    continue;
                }
                let titles: Vec<String> = lines(items)
                    .iter()
                    .map(|line| line.trim_end_matches([' ', '✓', '·']).to_string())
                    .collect();
                // No Full Section: none of View's panels has a full mode.
                assert_ne!(title, "Full Section");
                assert_eq!(titles, ["Navigator", "Quality Control", "Inks"]);
            }
        }
        shell.run(
            w,
            Invocation {
                id: "window.section".to_string(),
                settings: json!({ "id": "view.inks", "open": false }),
            },
        );
        let linux = model(&shell, w, Platform::Linux);
        assert!(lines(&menu(&linux, Window).items).contains(&"Inks ·".to_string()));

        // the View menu in the layout's order; Mirror and Back Side checked by the
        // orientation, and highlighted on the toolbar by the same function. All Inks, a
        // group of its own after Stop Drawing.
        let view = |shell: &Shell| lines(&menu(&model(shell, w, Platform::Linux), View).items);
        assert_eq!(
            view(&shell),
            [
                "Fit to Window",
                "Natural Size",
                "Pixel for Pixel",
                "-",
                "Zoom In",
                "Zoom Out",
                "Previous View",
                "Next View",
                "-",
                "Rotate Clockwise",
                "Rotate Counterclockwise",
                "Rotate to Angle…",
                "Mirror ·",
                "Back Side ·",
                "Reset Orientation",
                "-",
                "Stop Drawing",
                "Smooth Edges ✓",
                "Edge Smoothing ›",
                "-",
                "Print View ✓",
                "Wireframe ·",
                "-",
                "All Inks",
                "Next Ink",
                "Previous Ink",
                "Layers as Printed",
                "Show All Layers ·",
                "Use Embedded Profiles of CMYK Objects ✓",
                "-",
                "Page Boxes ·",
                "Show Whole Media Box ·",
                "Switch Units",
                "Annotations on the Page ✓",
                "Next Annotation",
            ]
        );
        // Page Boxes (Primary+B) checked after `view.boxes`; Switch Units is Primary+U.
        let chord_of = |title: &str| {
            menu(&model(&shell, w, Platform::Linux), View)
                .items
                .iter()
                .find_map(|item| match item {
                    Item::Run {
                        title: t, chord, ..
                    } if t == title => *chord,
                    _ => None,
                })
        };
        assert_eq!(
            chord_of("Page Boxes"),
            Some(Chord::new(Mods::PRIMARY, Key::B))
        );
        assert_eq!(
            chord_of("Switch Units"),
            Some(Chord::new(Mods::PRIMARY, Key::U))
        );
        shell.run(
            w,
            Invocation {
                id: "view.boxes".to_string(),
                settings: json!({}),
            },
        );
        assert!(view(&shell).contains(&"Page Boxes ✓".to_string()));
        shell.run(
            w,
            Invocation {
                id: "view.boxes".to_string(),
                settings: json!({}),
            },
        );
        let toolbar = |shell: &Shell| -> Vec<(u16, String, bool)> {
            use crate::shell::ToolbarEntry;
            (shell.frame(w, Platform::Linux).toolbar.into_iter())
                .map(|(place, entry)| match entry {
                    ToolbarEntry::Button(item) => {
                        let id = match item.run.settings.get("id").and_then(|id| id.as_str()) {
                            Some(tool) => format!("{}:{tool}", item.run.id),
                            None => item.run.id,
                        };
                        (place.group, id, item.current)
                    }
                    ToolbarEntry::Name(name) => (place.group, name, false),
                    ToolbarEntry::Zoom => (place.group, "the zoom field".to_string(), false),
                    ToolbarEntry::Page => (place.group, "the page field".to_string(), false),
                    ToolbarEntry::Count(count) => (place.group, count, false),
                    ToolbarEntry::Units(_) => (place.group, "the units".to_string(), false),
                })
                .collect()
        };
        // With the document of three `pages`, the page field and the page count too; never the
        // units, which no list names.
        let bar = |pages: bool, mirror: bool, back: bool| -> Vec<(u16, String, bool)> {
            [
                (0, "file.open", false),
                (1, "Navigate", false),
                (1, "tool.pick:view.hand", true),
                (1, "tool.pick:view.magnifier", false),
                (1, "view.zoom.fit", false),
                (1, "view.zoom.natural", false),
                (1, "view.zoom.pixels", false),
                (1, "view.zoom.out", false),
                (1, "the zoom field", false),
                (1, "view.zoom.in", false),
                (1, "view.page.previous", false),
                (1, "the page field", false),
                (1, "of 3", false),
                (1, "view.page.next", false),
                (1, "view.smoothing", true),
                (1, "view.turn.clockwise", false),
                (1, "view.mirror", mirror),
                (1, "view.back", back),
                (1, "view.preview", true),
                (1, "view.wireframe", false),
                (2, "Measure", false),
                (2, "tool.pick:view.meter", false),
                (2, "tool.pick:view.tape", false),
                (2, "tool.pick:view.gauge", false),
            ]
            .into_iter()
            .filter(|(_, id, _)| pages || !["the page field", "of 3"].contains(id))
            .map(|(group, id, current)| (group, id.to_string(), current))
            .collect()
        };
        assert_eq!(toolbar(&shell), bar(false, false, false));
        let file = PdfFile::new("t-m1", &three_pages());
        shell.run(
            w,
            Invocation::open_path(file.path().to_str().expect("a Unicode path")),
        );
        shell.settle();
        shell.run(w, Invocation::bare("view.back"));
        let lines = view(&shell);
        assert!(lines.contains(&"Mirror ·".to_string()), "{lines:?}");
        assert!(lines.contains(&"Back Side ✓".to_string()), "{lines:?}");
        assert_eq!(toolbar(&shell), bar(true, false, true));
        shell.run(w, Invocation::bare("view.mirror"));
        let lines = view(&shell);
        assert!(lines.contains(&"Mirror ✓".to_string()), "{lines:?}");
        assert!(lines.contains(&"Back Side ✓".to_string()), "{lines:?}");
        assert_eq!(toolbar(&shell), bar(true, true, true));
        // The absolute settings change only what differs, by the state they name; the reset
        // goes back upright and front.
        let checks = |shell: &Shell| -> Vec<String> {
            view(shell)
                .into_iter()
                .filter(|line| line.starts_with("Mirror") || line.starts_with("Back Side"))
                .collect()
        };
        let steps = [
            (
                "view.back",
                json!({ "back": false }),
                ["Mirror ✓", "Back Side ·"],
            ),
            (
                "view.mirror",
                json!({ "mirrored": true }),
                ["Mirror ✓", "Back Side ·"],
            ),
            (
                "view.back",
                json!({ "back": false }),
                ["Mirror ✓", "Back Side ·"],
            ),
            (
                "view.orientation.reset",
                json!({}),
                ["Mirror ·", "Back Side ·"],
            ),
        ];
        for (id, settings, expected) in steps {
            let invocation = Invocation {
                id: id.to_string(),
                settings: settings.clone(),
            };
            shell.run(w, invocation);
            assert_eq!(checks(&shell), expected, "{id} {settings}");
        }
        assert_eq!(toolbar(&shell), bar(true, false, false));

        shell.run(w, Invocation::bare("window.toolbar"));
        let view = self::lines(&menu(&model(&shell, w, Platform::MacOs), View).items);
        assert_eq!(
            view[view.len() - 3..],
            ["Show Toolbar", "Hide Comparison Bar", "Hide Side Panel"]
        );
        let window = self::lines(&menu(&model(&shell, w, Platform::Windows), Window).items);
        assert!(window.contains(&"Toolbar ·".to_string()));

        let open = Chord::new(Mods::PRIMARY, Key::O);
        let new = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::N);
        assert_eq!(chord_text(open, Platform::MacOs), "⌘O");
        assert_eq!(chord_text(new, Platform::MacOs), "⇧⌘N");
        assert_eq!(chord_text(open, Platform::Linux), "Ctrl+O");
        assert_eq!(chord_text(new, Platform::Windows), "Ctrl+Shift+N");
    }

    /// Open Recent from `recent.json` shared by two shells: the order, a failed
    /// opening not listed, one copy's files kept by the other, "&" whole on the Linux bar, no
    /// path in a printed native id, an item opening its file, a gone file kept, the clearing, a
    /// shell started after reading the file, and a failed write's change stored at exit.
    #[test]
    fn recent_files_in_the_file_menu() {
        use std::path::Path;

        use ifpdf_view_commands::{RECENT_CLEAR, Recent};

        use super::native;
        use crate::shell::OpenFrom;
        use crate::widgets::menu_bar::Row;

        let folder = std::env::temp_dir().join(format!("ifpdf-view-t-r2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let x = folder.join("x").join("label.pdf");
        let y = folder.join("y").join("label.pdf");
        let tom = folder.join("Tom & Jerry.pdf");
        for path in [&x, &y, &tom] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, three_pages()).unwrap();
        }
        let file = folder.join("recent.json");
        let started = || {
            let (mut shell, w) = shell();
            shell.set_recent_file(Some(file.clone()));
            (shell, w)
        };
        let (mut a, wa) = started();
        let (mut b, wb) = started();
        let text = |path: &Path| path.to_str().unwrap().to_string();
        let open = |shell: &mut Shell, w, path: &Path| {
            shell.open_path(w, path, OpenFrom::Dialog);
            shell.settle();
            shell.save_arrangement();
        };
        let stored = || Recent::from_json(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let file_menu =
            |shell: &Shell, w, platform| menu(&model(shell, w, platform), MenuId::File).clone();
        let recent_items = |menu: &Menu| match &menu.items[1] {
            Item::Submenu { items, .. } => items.clone(),
            other => panic!("not a submenu: {other:?}"),
        };

        open(&mut a, wa, &x);
        open(&mut a, wa, &y);
        open(&mut a, wa, &folder.join("missing.pdf"));
        let linux = file_menu(&a, wa, Platform::Linux);
        assert_eq!(lines(&linux.items[..2]), ["Open…", "Open Recent ›"]);
        assert_eq!(
            lines(&recent_items(&linux)),
            ["label.pdf — y", "label.pdf — x", "-", "Clear Menu"],
            "the newest first, the missing file not listed"
        );
        assert_eq!(stored().files(), [text(&y), text(&x)]);

        let tree = native::tree(
            wa,
            &model(&a, wa, Platform::MacOs),
            a.session().shortcuts(),
            Platform::MacOs,
        );
        let x_run = Invocation::open_path(&text(&x));
        fn find<'a>(nodes: &'a [native::Node], run: &Invocation) -> Option<&'a str> {
            nodes.iter().find_map(|node| match node {
                native::Node::Item { id, run: own, .. } if own == run => Some(id.as_str()),
                native::Node::Submenu { items, .. } => find(items, run),
                _ => None,
            })
        }
        let id = tree
            .iter()
            .find_map(|menu| find(&menu.items, &x_run))
            .expect("the recent x item");
        assert!(id.contains("label.pdf"), "the id holds the settings: {id}");
        let printed = native::printed_id(id);
        assert!(
            printed.ends_with("file.open") && !printed.contains("label") && !printed.contains('{'),
            "{printed}"
        );

        open(&mut b, wb, &tom);
        assert_eq!(
            stored().files(),
            [text(&tom), text(&y), text(&x)],
            "B's file first, A's two kept"
        );
        let rows = super::bar_rows(
            &file_menu(&b, wb, Platform::Linux).items,
            b.session().shortcuts(),
            Platform::Linux,
        );
        let Row::Submenu { rows, .. } = &rows[1] else {
            panic!("not a submenu: {:?}", rows[1]);
        };
        assert!(
            matches!(&rows[0], Row::Run { title, .. } if title == "Tom & Jerry.pdf"),
            "{:?}",
            rows[0]
        );

        a.menu(wa, x_run.clone());
        a.settle();
        a.save_arrangement();
        let view = a.session().view(wa).unwrap();
        assert!(view.document().is_some() && view.message().is_none());
        assert_eq!(a.ran.last(), Some(&x_run), "the item opens its file");
        assert_eq!(stored().files()[0], text(&x), "x first");
        assert_eq!(a.session().recent().files()[0], text(&x));

        std::fs::remove_file(&x).unwrap();
        a.menu(wa, x_run.clone());
        a.settle();
        a.save_arrangement();
        let message = a.session().view(wa).unwrap().message().cloned();
        assert!(
            message
                .as_ref()
                .is_some_and(|error| error.args.iter().any(|(_, v)| v.contains("label.pdf"))),
            "file.open's message with the name: {message:?}"
        );
        assert_eq!(
            stored().files(),
            [text(&x), text(&tom), text(&y)],
            "x stays"
        );

        let (c, _) = started();
        assert_eq!(
            c.session().recent(),
            &stored(),
            "a shell started after reads the file"
        );

        a.run(wa, Invocation::bare(RECENT_CLEAR.as_str()));
        a.save_arrangement();
        let lines = lines(&file_menu(&a, wa, Platform::Linux).items);
        assert!(!lines.contains(&"Open Recent ›".to_string()), "{lines:?}");
        assert!(stored().is_empty());

        // A write that fails keeps its change, and the exit tries it once more:
        // a folder where the temporary file goes makes the write fail.
        let temporary = folder.join(format!("recent.json.{}.tmp", std::process::id()));
        std::fs::create_dir(&temporary).unwrap();
        open(&mut a, wa, &y);
        assert!(stored().is_empty(), "the write failed");
        std::fs::remove_dir(&temporary).unwrap();
        a.save_kept_recent();
        assert_eq!(stored().files(), [text(&y)], "the exit's retry stores it");
        let _ = std::fs::remove_dir_all(&folder);
    }



    struct Pin(Option<wire::ToolbarPlace>);

    impl wire::Guest for Pin {
        fn declare(&self) -> wire::Declaration {
            wire::Declaration {
                about: wire::About {
                    id: "test.pin".to_string(),
                    version: "1.0".to_string(),
                    author: "Test".to_string(),
                    name: "tool-view-tape".to_string(),
                    about: "extension-view-tape-about".to_string(),
                },
                commands: Vec::new(),
                tools: vec![wire::ToolDecl {
                    id: "test.pin".to_string(),
                    chord: Some(wire::Chord {
                        mods: wire::Mods::default(),
                        key: "F7".to_string(),
                    }),
                    icon: wire::Icon::default(),
                    toolbar: self.0,
                    shape: wire::PointerShape::Cross,
                    aim: true,
                    twice: None,
                    ..Default::default()
                }],
                texts: Vec::new(),
                ..Default::default()
            }
        }

        fn handle(
            &mut self,
            _: &mut dyn wire::Reach,
            _: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            Ok(wire::Response::Output(json!({})))
        }
    }

    /// a tool that cannot be taken is grayed where the window offers it: its Tools item
    /// and its toolbar button are enabled as the session says, those of a module's guest whose
    /// gate is closed not.
    #[test]
    fn a_tool_that_cannot_be_taken_is_grayed() {
        use crate::shell::ToolbarEntry;
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let place = wire::ToolbarPlace {
            group: 2,
            order: 9,
            apart: false,
            yields: 0,
        };
        (registrar.guest_module_with(
            Arc::new(move || Box::new(Pin(Some(place)))),
            Box::new(|r| r.gate("test.pin", Arc::new(|_, _| false))),
        ))
        .expect("the module registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(EngineRender), None, None)
            .expect("the shell starts");
        shell.set_map(false);
        let w = shell.open_window();
        let session = shell.session();
        let closed = "test.pin";
        assert!(!session.tool_available(w, closed));
        let menus = model(&shell, w, Platform::Linux);
        let mut seen = 0;
        for item in &menu(&menus, MenuId::Tools).items {
            if let Item::Run { run, enabled, .. } = item
                && run.id == TOOL_PICK.as_str()
                && let Some(id) = run.settings.get("id").and_then(|id| id.as_str())
            {
                assert_eq!(*enabled, session.tool_available(w, id), "{id} in the menu");
                seen += usize::from(id == closed);
            }
        }
        assert_eq!(seen, 1, "it is listed, not hidden");
        let mut buttons = 0;
        for (_, entry) in shell.frame(w, Platform::Linux).toolbar {
            if let ToolbarEntry::Button(item) = entry
                && item.run.id == TOOL_PICK.as_str()
                && let Some(id) = item.run.settings.get("id").and_then(|id| id.as_str())
            {
                assert_eq!(
                    item.enabled,
                    session.tool_available(w, id),
                    "{id} on the bar"
                );
                buttons += usize::from(id == closed);
            }
        }
        assert_eq!(buttons, 1, "its button stays, grayed");
    }

    /// A module's guest with a command, a tool and a quality control tool, which the provider of
    /// [`a_gray_one_stands_and_does_nothing`] holds back.
    struct Paid;

    impl wire::Guest for Paid {
        fn declare(&self) -> wire::Declaration {
            let key = |key: &str| {
                Some(wire::Chord {
                    mods: wire::Mods::default(),
                    key: key.to_string(),
                })
            };
            let toolbar = |order| {
                Some(wire::ToolbarPlace {
                    group: 2,
                    order,
                    apart: false,
                    yields: 0,
                })
            };
            wire::Declaration {
                about: wire::About {
                    id: "paid".to_string(),
                    version: "1.0".to_string(),
                    author: "Test".to_string(),
                    name: "paid-name".to_string(),
                    about: "paid-name".to_string(),
                },
                texts: vec![wire::TextTable {
                    language: "en".to_string(),
                    ftl: "paid-name = Paid\ncommand-paid-count = Count Plates\n    .description = Counts.\n\
                          tool-paid-tool = Plate Knife\n    .description = Cuts.\n\
                          check-paid-check = Plate Check\n    .menu = Plate Check\n    .description = Checks.\n"
                        .to_string(),
                }],
                commands: vec![wire::CommandDecl {
                    id: "paid.count".to_string(),
                    settings: json!({ "type": "object", "properties": {} }),
                    output: json!({ "type": "object" }),
                    menu: Some(wire::MenuPlace {
                        menu: wire::Menu::Tools,
                        group: 3,
                        order: 0,
                    }),
                    chord: key("F7"),
                    toolbar: toolbar(8).map(|place| wire::Button {
                        place,
                        icon: wire::Icon::default(),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                tools: vec![wire::ToolDecl {
                    id: "paid.tool".to_string(),
                    chord: key("F8"),
                    toolbar: toolbar(9),
                    ..Default::default()
                }],
                checks: vec![wire::CheckDecl {
                    id: "paid.check".to_string(),
                    group: wire::CheckGroup::Find,
                    icon: wire::Icon::default(),
                    tool: None,
                }],
                ..Default::default()
            }
        }

        fn handle(
            &mut self,
            _: &mut dyn wire::Reach,
            _: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            Ok(wire::Response::Output(json!({})))
        }
    }

    /// a command, a tool and a quality control tool the program leaves gray stand once
    /// each in the menu, on the toolbar and in the palette, not enabled, and no tooltip says why. The
    /// command's key does nothing and says nothing; what the keys of the other two run is refused as
    /// a tool closed by its gate, with the hand and what is on as they were.
    #[test]
    fn a_gray_one_stands_and_does_nothing() {
        use crate::testing::acme::{Provider, Says, WHY};
        use ifpdf_view_commands::{CHECK_PICK, WINDOW_SECTION};
        use masonry::accesskit::Role;
        use masonry::core::keyboard::{Code, Key as Logical, NamedKey};
        let run = |id: &str, settings| Invocation {
            id: id.to_string(),
            settings,
        };
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        (registrar.guest_module(Arc::new(|| Box::new(Paid)))).expect("the module registers");
        let provider = Provider::saying(Says {
            gray: vec![ifpdf_view_commands::Gray {
                extension: "paid",
                ids: Some(vec!["paid.count", "paid.tool", "paid.check"]),
                why: Some(ifpdf_view_commands::Unavailable {
                    reason: ifpdf_view_commands::Text::Plain(WHY.to_string()),
                    action: None,
                    more: None,
                }),
            }],
            ..Says::default()
        });
        (registrar.availability(provider)).expect("the first");
        let render = Arc::new(EngineRender);
        let mut bench =
            crate::testing::bench_at("ifPDF View", registrar, render, (1400, 900), 1.0, None);
        let w = bench.window;
        let [count, tool, check] = [
            Invocation::bare("paid.count"),
            run(TOOL_PICK.as_str(), json!({ "id": "paid.tool" })),
            run(CHECK_PICK.as_str(), json!({ "id": "paid.check" })),
        ];

        let menus = model(&bench.shell, w, Platform::Linux);
        for one in [&count, &tool, &check] {
            let items: Vec<_> = (menu(&menus, MenuId::Tools).items.iter())
                .filter_map(|item| match item {
                    Item::Run { run, enabled, .. } if run == one => Some(*enabled),
                    _ => None,
                })
                .collect();
            assert_eq!(items, [false], "{one:?} in the menu");
        }
        let frame = bench.shell.frame(w, Platform::Linux);
        for (one, title, key) in [(&count, "Count Plates", "F7"), (&tool, "Plate Knife", "F8")] {
            let tooltip = format!("{title} ({key})");
            let buttons: Vec<_> = (frame.toolbar.iter())
                .filter_map(|(_, entry)| match entry {
                    ToolbarEntry::Button(item) if item.run == *one => {
                        Some((item.enabled, item.tooltip.as_str()))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(buttons, [(false, tooltip.as_str())], "on the bar");
        }
        let named = |bench: &mut crate::testing::Bench, name: &str| -> Vec<bool> {
            crate::testing::nodes_of(
                &mut bench.harness,
                &[Role::Button, Role::Switch, Role::RadioButton],
            )
            .into_iter()
            .filter(|(_, node)| node.label() == Some(name))
            .map(|(_, node)| node.is_disabled())
            .collect()
        };
        let quality = json!({ "id": ifpdf_view_commands::QUALITY, "open": true });
        bench.run(WINDOW_SECTION.as_str(), quality);
        assert_eq!(named(&mut bench, "Plate Check"), [true], "in the palette");
        let coverage = named(&mut bench, "Total ink coverage");
        assert_eq!(coverage, [false], "beside those that can be put on");

        let state = |bench: &crate::testing::Bench| {
            let session = bench.shell.session();
            let on = session.check(w).map(|check| check.spec().id);
            (session.tool(w).map(str::to_string), on)
        };
        let before = state(&bench);
        let key = Chord::new(Mods::default(), Key::F7);
        assert_eq!(bench.shell.session().shortcuts().run_of(key), Some(&count));
        crate::testing::key(&mut bench, Code::F7, &Logical::Named(NamedKey::F7));
        assert_eq!(bench.message(), None, "a gray command says nothing");
        for run in [tool, check] {
            bench.run(&run.id, run.settings);
            let refused = bench.message().expect("a refusal");
            assert_eq!(refused.code, "tool.unavailable");
        }
        assert_eq!(state(&bench), before);
    }




    #[test]
    fn an_extension_off_leaves_the_window() {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        (registrar.guest(Origin::BuiltIn, Box::new(Pin(None)))).expect("the pin registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(EngineRender), None, None)
            .expect("the shell starts");
        shell.set_map(false);
        let w = shell.open_window();
        let tape = json!({ "id": "view.tape" });
        let offered = |shell: &Shell| {
            let menus = model(shell, w, Platform::Linux);
            let item = (menu(&menus, MenuId::Tools).items.iter()).any(|item| {
                matches!(item, Item::Run { run, .. } if run.id == TOOL_PICK.as_str() && run.settings == tape)
            });
            let frame = shell.frame(w, Platform::Linux);
            let button = (frame.toolbar.iter()).any(|(_, entry)| {
                matches!(entry, ToolbarEntry::Button(button) if button.run.settings == tape)
            });
            let chord = bound_chord(shell, Chord::new(Mods::default(), Key::F7));
            (item, button, chord)
        };
        assert_eq!(offered(&shell), (true, true, true), "on");
        for id in ["view.tape", "test.pin"] {
            let settings = json!({ "id": id, "on": false });
            shell.run(
                w,
                Invocation {
                    id: APP_EXTENSION.as_str().to_string(),
                    settings,
                },
            );
        }
        assert_eq!(offered(&shell), (false, false, false), "off");

        // The panels named by the Window menu, at any depth, by the strip and by the side panel.
        fn named(items: &[Item], out: &mut Vec<String>) {
            for item in items {
                match item {
                    Item::Run { run, .. } if run.id.starts_with("window.section") => {
                        out.push(run.settings["id"].as_str().unwrap().to_string());
                    }
                    Item::Run { run, .. } if run.id == "window.drawer" => {
                        out.push(run.settings["id"].as_str().unwrap().to_string());
                    }
                    Item::Submenu { items, .. } => named(items, out),
                    _ => {}
                }
            }
        }
        let shows = |shell: &Shell| {
            let mut out = Vec::new();
            named(
                &menu(&model(shell, w, Platform::Linux), MenuId::Window).items,
                &mut out,
            );
            let frame = shell.frame(w, Platform::Linux);
            out.extend(frame.strip.iter().map(|item| item.id.to_string()));
            let shown = frame.sections.iter().chain(&frame.drawer);
            out.extend(shown.map(|panel| panel.id.to_string()));
            out
        };
        let all = [
            ("view.navigator", &["view.navigator"][..]),
            ("view.document", &["view.document", "view.fonts"]),
        ];
        let run = |shell: &mut Shell, id: &str, settings| {
            let id = id.to_string();
            shell.run(w, Invocation { id, settings });
        };
        run(&mut shell, "window.drawer", json!({ "id": "view.fonts" }));
        for (extension, panels) in all {
            let before = shows(&shell);
            assert!(
                panels
                    .iter()
                    .all(|id| before.iter().filter(|shown| shown == id).count() > 1),
                "{extension}: {before:?}"
            );
            let app = APP_EXTENSION.as_str();
            run(&mut shell, app, json!({ "id": extension, "on": false }));
            let mut left = before.clone();
            left.retain(|id| !panels.contains(&id.as_str()));
            assert_eq!(shows(&shell), left, "{extension} off");
            run(&mut shell, app, json!({ "id": extension, "on": true }));
            assert_eq!(shows(&shell), before, "{extension} on again, as it was");
        }
    }

    /// a command the program leaves out for a time has no menu item, its key does
    /// nothing, and the header of a panel whose own window it opens has no button; all three are
    /// back once it is.
    #[test]
    fn a_command_left_out_leaves_the_window() {
        use crate::testing::acme;
        let (registrar, provider) = acme::registrar();
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(EngineRender), None, None)
            .expect("the shell starts");
        shell.set_map(false);
        let w = shell.open_window();
        let offered = |shell: &Shell| {
            let menus = model(shell, w, Platform::Linux);
            let named = |id: &str| {
                (menu(&menus, MenuId::Tools).items.iter())
                    .any(|item| matches!(item, Item::Run { run, .. } if run.id == id))
            };
            let frame = shell.frame(w, Platform::Linux);
            let panel = frame.sections.iter().find(|panel| panel.id == acme::PANEL);
            let button = panel.expect("the module's section").window;
            (
                [acme::LIST, acme::WINDOW].map(named),
                bound_chord(shell, acme::chord()),
                button,
            )
        };
        let all = ([true, true], true, Some(acme::WINDOW));
        assert_eq!(offered(&shell), all);
        provider.say(acme::Says {
            withheld: vec![acme::LIST, acme::WINDOW],
            ..Default::default()
        });
        shell.poll();
        assert_eq!(offered(&shell), ([false, false], false, None));
        provider.say(acme::Says::default());
        shell.poll();
        assert_eq!(offered(&shell), all);
    }

    /// the Window menu checks the sections that are on the screen. With the side panel hidden
    /// it checks none, and one chosen comes with the panel, the others as they were kept; with the
    /// panel shown a choice puts one away and brings it back.
    #[test]
    fn a_section_chosen_while_the_side_panel_is_hidden() {
        use ifpdf_view_commands::{INKS, NAVIGATOR, WINDOW_SECTION, WINDOW_SIDE};
        let (mut shell, w) = shell();
        // The sections the menu lists with their checks, and those the window shows.
        let listed = |shell: &Shell| -> Vec<(String, bool)> {
            let menus = model(shell, w, Platform::Linux);
            let items = menu(&menus, MenuId::Window).items.iter();
            let section = items.filter_map(|item| match item {
                Item::Run { run, checked, .. } if run.id == WINDOW_SECTION.as_str() => {
                    let id = run.settings["id"].as_str().expect("its panel");
                    Some((id.to_string(), checked.expect("a check")))
                }
                _ => None,
            });
            section.collect()
        };
        let shown = |shell: &Shell| -> Vec<String> {
            let sections = shell.frame(w, Platform::Linux).sections;
            sections.iter().map(|panel| panel.id.to_string()).collect()
        };
        let agree = |shell: &Shell, at: &str| {
            let all = listed(shell).into_iter();
            let checked: Vec<_> = all.filter(|(_, on)| *on).map(|(id, _)| id).collect();
            assert_eq!(checked, shown(shell), "{at}");
            checked
        };
        let choose = |shell: &mut Shell, id: &str| {
            let run = Invocation {
                id: WINDOW_SECTION.as_str().to_string(),
                settings: json!({ "id": id }),
            };
            shell.menu(w, run);
        };
        let side = |shell: &mut Shell| shell.menu(w, Invocation::bare(WINDOW_SIDE.as_str()));
        let all = agree(&shell, "the panel shown");
        for id in [NAVIGATOR, INKS] {
            assert!(all.contains(&id.to_string()), "{id} in {all:?}");
        }

        // One put away comes back among the others, whether it was kept open or not.
        for put_away in [false, true] {
            if put_away {
                choose(&mut shell, INKS);
                let left: Vec<_> = all.iter().filter(|id| *id != INKS).cloned().collect();
                assert_eq!(agree(&shell, "put away"), left);
            }
            side(&mut shell);
            assert_eq!(agree(&shell, "hidden"), Vec::<String>::new());
            choose(&mut shell, INKS);
            assert_eq!(agree(&shell, "chosen"), all, "put away {put_away}");
        }
        // Another chosen leaves the one put away as it was kept.
        choose(&mut shell, INKS);
        side(&mut shell);
        choose(&mut shell, NAVIGATOR);
        assert!(!agree(&shell, "another").contains(&INKS.to_string()));
    }

    /// Timing Summary shows with Debug alone, as the Debug drawer does: switched off, its
    /// drawer that is open goes with its icon and its item of the Window menu, and an arrangement
    /// saved with it open starts with no drawer.
    #[test]
    fn timing_summary_shows_with_debug() {
        let id = ifpdf_view_commands::TIMING;
        let shows = |shell: &Shell, w: WindowId| {
            let frame = shell.frame(w, Platform::Linux);
            let item = json!({ "id": id });
            let listed = menu(&frame.menus, MenuId::Window)
                .items
                .iter()
                .any(|entry| matches!(entry, Item::Run { run, .. } if run.settings == item));
            let icon = frame.strip.iter().any(|item| item.id == id);
            (icon, listed, frame.drawer.map(|drawer| drawer.id))
        };
        let run = |shell: &mut Shell, w: WindowId, id: &str, settings| {
            let id = id.to_string();
            shell.run(w, Invocation { id, settings });
        };
        let place = PdfFile::in_folder("timing summary", "page", &three_pages());
        let folder = place.path().with_file_name("settings");
        let start = || {
            let store = Some(crate::store::Store::at(&folder));
            let (mut shell, _) = named(&[], store);
            let w = shell.open_window();
            (shell, w)
        };
        let (mut shell, w) = start();
        let (none, open) = ((false, false, None), (true, true, Some(id)));
        assert_eq!(shows(&shell, w), none, "off at the defaults");
        run(&mut shell, w, "app.debug", json!({ "on": true }));
        assert_eq!(shows(&shell, w), (true, true, None));
        run(&mut shell, w, "window.drawer", json!({ "id": id }));
        assert_eq!(shows(&shell, w), open);
        shell.save_arrangement();
        let far = std::time::Instant::now() + std::time::Duration::from_secs(60);
        assert!(shell.finish_arrangement(far), "it is written");
        let (kept, of) = start();
        assert_eq!(shows(&kept, of), open, "kept with Debug on");
        run(&mut shell, w, "app.debug", json!({ "on": false }));
        assert_eq!(shows(&shell, w), none, "off again");
        shell.save_arrangement();
        let far = std::time::Instant::now() + std::time::Duration::from_secs(60);
        assert!(shell.finish_arrangement(far), "it is written");
        let (mut kept, of) = start();
        assert_eq!(shows(&kept, of), none, "kept open, Debug off");
        run(&mut kept, of, "app.debug", json!({ "on": true }));
        assert_eq!(shows(&kept, of), open);
    }

    /// A drawing of one line, in inches.
    pub(crate) fn drawing() -> Vec<u8> {
        let pairs = "0 SECTION,2 HEADER,9 $INSUNITS,70 1,0 ENDSEC,0 SECTION,2 ENTITIES,\
                     0 LINE,8 0,10 0,20 0,11 4,21 3,0 ENDSEC,0 EOF";
        let pairs = pairs
            .split(',')
            .map(|pair| pair.replacen(' ', "\n", 1) + "\n");
        pairs.collect::<String>().into_bytes()
    }

    /// the strip leaves out the drawers that have nothing for a drawing, by the file the
    /// panels go by: one that is open stays through the turn to it with its button, closed its button
    /// goes, and the Window menu lists it and opens it still. X changes nothing on the strip.
    #[test]
    fn a_drawing_leaves_out_the_drawers_it_has_nothing_for() {
        use ifpdf_view_commands::{OBJECTS, TAB_SWAP};
        let strip = |shell: &Shell, w: WindowId| -> Vec<&'static str> {
            let items = shell.frame(w, Platform::Linux).strip;
            items.iter().map(|item| item.id).collect()
        };
        let drawer = |shell: &Shell, w: WindowId| {
            let frame = shell.frame(w, Platform::Linux);
            frame.drawer.map(|drawer| drawer.id)
        };
        // The item of Objects in the Window menu pressed, as a person opens and closes it there.
        let press = |shell: &mut Shell, w: WindowId| {
            let menus = model(shell, w, Platform::Linux);
            let run = (menu(&menus, MenuId::Window).items.iter()).find_map(|item| match item {
                Item::Run { run, .. } if run.settings == json!({ "id": OBJECTS }) => Some(run),
                _ => None,
            });
            shell.menu(w, run.expect("the menu lists Objects").clone());
        };
        let pdf = PdfFile::in_folder("strip pdf", "page", &three_pages());
        let dxf = PdfFile::named("strip drawing", "line.dxf", &drawing());
        let (mut shell, of_pdf) = shell();
        let of_drawing = shell.session_mut().open_tab(of_pdf);
        for (tab, file) in [(of_pdf, &pdf), (of_drawing, &dxf)] {
            let path = file.path().to_str().expect("a Unicode path");
            shell.run(tab, Invocation::open_path(path));
            shell.settle();
        }
        let link = json!({ "window": of_drawing.0 });
        let id = "view.link".to_string();
        shell.run(of_pdf, Invocation { id, settings: link });
        let all = strip(&shell, of_pdf);
        assert_eq!(all.len(), 7, "{all:?}");
        let without = |gone: &[&str]| -> Vec<&str> {
            let stays = all.iter().copied().filter(|id| !gone.contains(id));
            stays.collect()
        };
        let comments = "view.comments";
        let (open, closed) = (without(&[comments]), without(&[OBJECTS, comments]));

        press(&mut shell, of_pdf);
        assert_eq!(drawer(&shell, of_pdf), Some(OBJECTS));
        assert!(shell.session_mut().turn(of_drawing));
        for what in ["at the turn", "from the menu"] {
            let now = (drawer(&shell, of_drawing), strip(&shell, of_drawing));
            assert_eq!(now, (Some(OBJECTS), open.clone()), "open {what}");
            press(&mut shell, of_drawing);
            let now = (drawer(&shell, of_drawing), strip(&shell, of_drawing));
            assert_eq!(now, (None, closed.clone()), "closed after {what}");
            if what == "at the turn" {
                press(&mut shell, of_drawing);
            }
        }
        for (from, to) in [(of_drawing, of_pdf), (of_pdf, of_drawing)] {
            shell.run(from, Invocation::bare(TAB_SWAP.as_str()));
            assert_eq!(shell.session().shown_tab(from), Some(to), "X");
            assert_eq!(strip(&shell, to), closed, "X to {to:?}");
        }
        assert!(shell.session_mut().turn(of_pdf));
        assert_eq!(strip(&shell, of_pdf), all, "a PDF again");
    }


    const NAMED: [&str; 4] = [
        "view.navigator",
        "view.document",
        "view.tape",
        "view.barcodes",
    ];

    /// The traces of the extension `of` in what `window` shows now: its menus and frame on every
    /// system, the chords, the tabs of Settings but Extensions and the pages behind that one, what
    /// the help lists; each of its ids that any names.
    fn traces(shell: &Shell, window: WindowId, of: &str) -> Vec<String> {
        use ifpdf_view_commands::SettingsTab;
        let (registrar, session) = (shell.registrar(), shell.session());
        let registry = registrar.registry();
        let mut ids = std::collections::BTreeSet::from([of.to_string()]);
        ids.extend(
            (registry.specs().map(|spec| spec.id.as_str()))
                .filter(|id| registry.source(id) == Some(of))
                .map(str::to_string),
        );
        let tools = registrar.tools().map(|(by, tool)| (by, tool.id));
        let checks = registrar.checks().map(|(by, check)| (by, check.spec().id));
        let panels = registrar.panels().map(|(by, panel)| (by, panel.spec().id));
        let points = tools.chain(checks).chain(panels);
        ids.extend(
            points
                .filter(|(by, _)| *by == of)
                .map(|(_, id)| id.to_string()),
        );

        let mut shown = Vec::new();
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            shown.push(format!("{:?}", model(shell, window, platform)));
            let mut frame = shell.frame(window, platform);
            // The arrangement as it is kept, for when the extension is back: nothing shows it.
            frame.arrangement = ifpdf_view_commands::PanelLayout::defaults(&[]);
            shown.push(format!("{frame:?}"));
        }
        let pages = (session.settings_pages().into_iter()).filter(|page| page.on);
        let tabs = session.settings_tabs().into_iter().map(|(tab, _)| tab);
        for tab in tabs.chain(pages.map(|page| page.tab)) {
            if tab != SettingsTab::Extensions {
                shown.push(format!("{:?}", session.settings_content(tab, None)));
            }
        }
        let offer = session.offer();
        let chords = (registry.specs().map(|spec| (spec.id.as_str(), spec.chord)))
            .chain(registrar.tools().map(|(_, tool)| (tool.id, tool.chord)));
        for (id, chord) in chords {
            if offer.lists(id) || chord.is_some_and(|chord| bound_chord(shell, chord)) {
                shown.push(format!("{id:?}"));
            }
        }
        (ids.into_iter())
            .filter(|id| {
                let quoted = format!("{id:?}");
                shown.iter().any(|shown| shown.contains(&quoted))
            })
            .collect()
    }

    /// The traces of `of` with each drawer open in turn and every section unfolded.
    fn all_traces(shell: &mut Shell, window: WindowId, of: &str) -> Vec<String> {
        let mut found = std::collections::BTreeSet::new();
        found.extend(traces(shell, window, of));
        let drawers: Vec<_> = (shell.frame(window, Platform::Linux).strip.iter())
            .map(|item| item.run.clone())
            .collect();
        for drawer in drawers {
            shell.run(window, drawer);
            shell.settle();
            found.extend(traces(shell, window, of));
        }
        found.into_iter().collect()
    }

    /// The rows of the open windows as `platform` shows them in the Window menu of `window`: each
    /// title with its check, and the window its row runs for.
    fn window_rows(shell: &Shell, window: WindowId, platform: Platform) -> Vec<(String, u64)> {
        let menus = model(shell, window, platform);
        let items = &menu(&menus, MenuId::Window).items;
        (items.iter())
            .filter_map(|item| match item {
                Item::Run { run, .. } if run.id == "window.front" => {
                    let of = run.settings.get("window")?.as_u64()?;
                    Some((line(item), of))
                }
                _ => None,
            })
            .collect()
    }

    /// The rows of [`window_rows`] as their lines divide them.
    fn window_groups(shell: &Shell, window: WindowId, platform: Platform) -> Vec<Vec<String>> {
        let menus = model(shell, window, platform);
        let items = &menu(&menus, MenuId::Window).items;
        let front = |item: &Item| matches!(item, Item::Run { run, .. } if run.id == "window.front");
        (items.split(|item| *item == Item::Separator))
            .filter(|group| group.iter().any(front))
            .map(lines)
            .collect()
    }

    /// The open windows end the Window menu on Windows and Linux, in the order they were opened, by
    /// their titles without the program's name; the menu's own window has the check. Two of one
    /// document are numbered; a long name keeps both its ends. A row runs the command that brings
    /// its window forward. A closed window's row is gone from the menus of the others.
    #[test]
    fn the_open_windows_end_the_window_menu() {
        let (mut shell, first) = shell();
        let long = format!("Ink & Paper {}, back.pdf", "folding carton ".repeat(8));
        let plain = PdfFile::new("open windows", &three_pages());
        let long = PdfFile::named("open windows", &long, &three_pages());
        let [second, third, fourth] = [(); 3].map(|()| shell.open_window());
        for (window, file) in [(second, &plain), (third, &long), (fourth, &plain)] {
            let settings = json!({ "path": file.path() });
            let id = "file.open".to_string();
            shell.run(window, Invocation { id, settings });
            shell.settle();
        }
        for platform in [Platform::Windows, Platform::Linux] {
            let rows = window_rows(&shell, second, platform);
            let [empty, one, cut, two] = rows.as_slice() else {
                panic!("{platform:?}: {rows:?}");
            };
            assert_eq!(*empty, ("ifPDF View ·".to_string(), first.0));
            assert_eq!(*one, ("open windows.pdf:1 ✓".to_string(), second.0));
            assert_eq!(*two, ("open windows.pdf:2 ·".to_string(), fourth.0));
            assert_eq!(cut.1, third.0);
            let (start, end) = cut.0.split_once('…').expect("a long name is cut");
            assert!(start.starts_with("Ink & Paper folding"), "{start}");
            assert!(end.ends_with("carton , back.pdf ·"), "{end}");
            assert!(cut.0.trim_end_matches(" ·").chars().count() <= ifpdf_view_commands::NAME_MOST);
        }
        assert_eq!(window_rows(&shell, second, Platform::MacOs), []);

        let settings = json!({ "window": third.0 });
        let row = Invocation {
            id: "window.front".to_string(),
            settings,
        };
        shell.take_requests();
        shell.menu(second, row.clone());
        assert_eq!(shell.take_requests(), [WindowRequest::Front(third)]);

        shell.close_window(third);
        shell.close_window(fourth);
        let of = |shell: &Shell, window| window_rows(shell, window, Platform::Linux);
        let left = [("ifPDF View ✓", first.0), ("open windows.pdf ·", second.0)];
        let left = left.map(|(title, of)| (title.to_string(), of));
        assert_eq!(of(&shell, first), left);
        shell.menu(second, row);
        assert_eq!(shell.take_requests(), [], "no such window any more");
    }

    /// two windows, one of three tabs with two of one name. The rows
    /// go by the windows, a line between them; macOS has the tabs of the window in front alone. File
    /// closes the tab and the window there, and the window alone where it has one document.
    #[test]
    fn the_menus_of_a_window_with_tabs() {
        let (mut shell, alone) = shell();
        let plain = PdfFile::new("tabs", &three_pages());
        let first = shell.open_window();
        let second = shell.session_mut().open_tab(first);
        // Right of the first, before the second.
        shell.session_mut().open_tab(first);
        for window in [first, second] {
            let settings = json!({ "path": plain.path() });
            let id = "file.open".to_string();
            shell.run(window, Invocation { id, settings });
            shell.settle();
        }
        let row = |name: &str, on: bool| format!("{name} {}", if on { "✓" } else { "·" });
        let tabs = [
            row("tabs.pdf:1", true),
            row("New Tab", false),
            row("tabs.pdf:2", false),
        ];
        for platform in [Platform::Windows, Platform::Linux] {
            let groups = window_groups(&shell, first, platform);
            let other = vec![row("ifPDF View", false)];
            assert_eq!(groups, [other, tabs.to_vec()], "{platform:?}");
        }
        assert_eq!(window_groups(&shell, first, Platform::MacOs), [tabs]);
        assert!(window_groups(&shell, alone, Platform::MacOs).is_empty());

        let closes = |window| {
            let menus = model(&shell, window, Platform::Linux);
            let items = menu(&menus, MenuId::File).items.iter();
            let closes = |item: &&Item| matches!(item, Item::Run { run, .. } if run.id.starts_with("window.close"));
            items.filter(closes).map(line).collect::<Vec<_>>()
        };
        assert_eq!(closes(first), ["Close Tab", "Close Window"]);
        assert_eq!(closes(alone), ["Close Window"]);

        // both rows of Move Tab act on a file's tab, and are gray on the tab Differences.
        let moves = |shell: &Shell, window| {
            let menus = model(shell, window, Platform::Linux);
            let mut moves = Vec::new();
            for item in &menu(&menus, MenuId::Window).items {
                let rows = match item {
                    Item::Submenu { items, .. } => &items[..],
                    item => std::slice::from_ref(item),
                };
                for row in rows {
                    if let Item::Run { run, enabled, .. } = row
                        && run.id == super::TAB_MOVE.as_str()
                    {
                        moves.push(*enabled);
                    }
                }
            }
            moves
        };
        assert_eq!(moves(&shell, first), [true, true]);
        let mut run = |window, id: &str, settings| {
            let id = id.to_string();
            shell.run(window, Invocation { id, settings });
            shell.settle();
        };
        run(first, "view.link", json!({ "window": second.0 }));
        run(first, "window.tab.differences", json!({}));
        let tab = shell.session().shown_tab(first).expect("a tab");
        assert!(shell.session().is_differences(tab));
        assert_eq!(moves(&shell, tab), [false, false]);
    }

    /// Link With and Unlink in the Window menu on every system. One window: no Link
    /// With, Unlink dimmed. With an empty window and three of one file: from the first of those a
    /// row for each other one, by the name it has below in the menu; a press links with that very
    /// window and checks its row, the next one takes it out. The status line says of the link the
    /// first that holds. Defect: a row that links another window than it names.
    #[test]
    fn link_with_names_the_window_it_links() {
        let link = |shell: &Shell, window, platform| {
            let menus = model(shell, window, platform);
            let items = menu(&menus, MenuId::Window).items.clone();
            let mut rows = None;
            let mut unlink = None;
            for item in items {
                match item {
                    Item::Submenu { title, items } if title == "Link With" => rows = Some(items),
                    Item::Run { title, enabled, .. } if title == "Unlink" => unlink = Some(enabled),
                    _ => {}
                }
            }
            (rows, unlink.expect("Unlink"))
        };
        let systems = [Platform::MacOs, Platform::Windows, Platform::Linux];
        let (mut shell, empty) = shell();
        for platform in systems {
            assert_eq!(link(&shell, empty, platform), (None, false), "{platform:?}");
        }
        let file = PdfFile::new("linked names", &three_pages());
        let [own, second, third] = [(); 3].map(|()| {
            let window = shell.open_window();
            // With no area a window neither leads nor follows.
            let area = crate::shell::Input::Area {
                width: 800.0,
                height: 600.0,
                scale: 1.0,
            };
            shell.input(window, area);
            shell.run(
                window,
                Invocation::open_path(file.path().to_str().expect("a Unicode path")),
            );
            shell.settle();
            window
        });
        assert_eq!(link(&shell, empty, Platform::Linux).0, None, "no document");
        for platform in systems {
            let (rows, unlink) = link(&shell, own, platform);
            let rows = rows.expect("Link With");
            let named = ["linked names.pdf:2 ·", "linked names.pdf:3 ·"];
            assert_eq!(
                (lines(&rows).as_slice(), unlink),
                (&named.map(String::from)[..], false)
            );
            // The names are those below in the menu; the row of the third links the third.
            if platform != Platform::MacOs {
                let below = window_rows(&shell, own, platform);
                assert!(below.contains(&(lines(&rows)[1].clone(), third.0)));
            }
            let Item::Run { run, .. } = rows[1].clone() else {
                panic!("{rows:?}");
            };
            shell.menu(own, run);
            assert_eq!(shell.session().linked_with(own), [third], "{platform:?}");
            let (rows, unlink) = link(&shell, own, platform);
            let rows = rows.expect("Link With");
            let named = ["linked names.pdf:2 ·", "linked names.pdf:3 ✓"];
            assert_eq!(
                (lines(&rows).as_slice(), unlink),
                (&named.map(String::from)[..], true)
            );
            let Item::Run { run, .. } = rows[1].clone() else {
                panic!("{rows:?}");
            };
            shell.menu(own, run);
            assert!(!shell.session().linked(own), "{platform:?}");
            assert!(!link(&shell, own, platform).1, "{platform:?}");
        }

        let run = |shell: &mut Shell, window, id: &str, settings| {
            let id = id.to_string();
            shell.run(window, Invocation { id, settings });
            shell.settle();
        };
        let says = |shell: &Shell, part: &str| {
            let status = shell.shown(own).status;
            status.split(crate::shell::BETWEEN).any(|own| own == part)
        };
        let page = ifpdf_view_commands::PAGE_GO.as_str();
        run(&mut shell, own, "view.link", json!({ "window": third.0 }));
        assert!(says(&shell, "Linked: linked names.pdf:3"));
        run(&mut shell, own, "view.link", json!({ "window": second.0 }));
        assert!(says(&shell, "Linked: 3 windows"));
        // The row of the Window menu and that of the sign's: checked while the window moves alone.
        let alone = |shell: &Shell| {
            let menus = model(shell, own, Platform::Linux);
            let items = menu(&menus, MenuId::Window).items.clone();
            let in_menu = items.into_iter().find_map(|item| match item {
                Item::Run {
                    run,
                    checked,
                    enabled,
                    ..
                } if run.id == "view.link.alone" => enabled.then_some(checked),
                _ => None,
            });
            let of_sign =
                super::link_entries(shell, own)
                    .into_iter()
                    .find_map(|entry| match entry {
                        ifpdf_view_commands::MenuEntry::Run { run, checked, .. }
                            if run.id == "view.link.alone" =>
                        {
                            Some(checked)
                        }
                        _ => None,
                    });
            [in_menu, of_sign].map(|checked| checked.expect("the row"))
        };
        assert_eq!(alone(&shell), [Some(false); 2]);
        run(&mut shell, own, "view.link.alone", json!({}));
        assert!(says(&shell, "Linked, moves alone"));
        assert_eq!(alone(&shell), [Some(true); 2]);
        // Page 1 beside the third's page 3: the third goes to page 1, then the other way round.
        run(&mut shell, third, page, json!({ "page": 3 }));
        run(&mut shell, own, "view.link.alone", json!({ "on": false }));
        run(&mut shell, third, page, json!({ "page": 1 }));
        assert!(says(&shell, "No page before the first"));
        run(&mut shell, own, "view.unlink", json!({}));
        run(&mut shell, own, page, json!({ "page": 3 }));
        run(&mut shell, own, "view.link", json!({ "window": third.0 }));
        run(&mut shell, third, page, json!({ "page": 3 }));
        assert!(says(&shell, "No page 5 here"));
    }

    /// Window › Arrange on macOS and Windows: dimmed with one document window, with two
    /// each row asks for its own arrangement from the window it was run in. On Linux there is no such
    /// submenu, whatever system the session is on; a session on Linux offers neither command, lists
    /// neither in the help and refuses the run.
    #[test]
    fn arrange_is_in_the_window_menu_but_on_linux() {
        let rows = |shell: &Shell, window, platform| {
            let menus = model(shell, window, platform);
            let items = menu(&menus, MenuId::Window).items.clone();
            items.into_iter().find_map(|item| match item {
                Item::Submenu { title, items } if title == "Arrange" => Some(items),
                _ => None,
            })
        };
        // The host's system must not matter to `model`; the refusals below set their own.
        let (mut shell, first) = shell();
        shell.session_mut().set_platform(Platform::MacOs);
        let of = |shell: &Shell, window, platform| {
            let rows = rows(shell, window, platform).expect("the submenu");
            let rows = rows.into_iter().map(|row| match row {
                Item::Run {
                    title,
                    run,
                    enabled,
                    ..
                } => (title, run, enabled),
                other => panic!("{other:?}"),
            });
            rows.collect::<Vec<_>>()
        };
        for platform in [Platform::MacOs, Platform::Windows] {
            let dimmed = of(&shell, first, platform);
            assert_eq!(dimmed.len(), 2);
            assert!(dimmed.iter().all(|(_, _, enabled)| !enabled));
        }
        let second = shell.open_window();
        for platform in [Platform::MacOs, Platform::Windows] {
            for (row, title, stacked) in [(0, "Side by Side", false), (1, "Stacked", true)] {
                let (shown, run, enabled) = of(&shell, second, platform).swap_remove(row);
                assert_eq!((shown.as_str(), enabled), (title, true), "{platform:?}");
                shell.take_requests();
                shell.menu(second, run);
                let window = second;
                let asked = [WindowRequest::Arrange { window, stacked }];
                assert_eq!(shell.take_requests(), asked, "{platform:?}, {title}");
            }
        }
        let runs = of(&shell, second, Platform::Windows);
        assert_eq!(rows(&shell, second, Platform::Linux), None);

        shell.session_mut().set_platform(Platform::Linux);
        for (_, run, _) in runs {
            assert!(!shell.session().offers(&run.id), "{}", run.id);
            assert!(!shell.session().offer().lists(&run.id), "{}", run.id);
            shell.menu(second, run);
            assert_eq!(shell.take_requests(), [], "refused");
        }
    }

    /// At most nine windows are listed, in the order they were opened, the menu's own always one.
    #[test]
    fn nine_windows_are_listed_the_own_among_them() {
        let (mut shell, first) = shell();
        let mut open = vec![first];
        open.extend((1..12).map(|_| shell.open_window()));
        for (at, window) in open.iter().enumerate() {
            let rows = window_rows(&shell, *window, Platform::Linux);
            let mut listed: Vec<u64> = open.iter().take(9).map(|open| open.0).collect();
            if at >= 9 {
                listed.pop();
                listed.push(window.0);
            }
            assert_eq!(rows.iter().map(|(_, of)| *of).collect::<Vec<_>>(), listed);
            let checked: Vec<u64> = (rows.iter())
                .filter(|(title, _)| title.ends_with('✓'))
                .map(|(_, of)| *of)
                .collect();
            assert_eq!(checked, [window.0]);
        }
    }

    /// A PDF opened, with the drawer Document.
    fn opened(shell: &mut Shell, w: WindowId, pdf: &PdfFile) {
        let run = |shell: &mut Shell, id: &str, settings| {
            let id = id.to_string();
            shell.run(w, Invocation { id, settings });
            shell.settle();
        };
        run(shell, "file.open", json!({ "path": pdf.path() }));
        let frame = shell.frame(w, Platform::Linux);
        if frame
            .drawer
            .is_none_or(|drawer| drawer.id != "view.document")
        {
            run(shell, "window.drawer", json!({ "id": "view.document" }));
        }
    }

    /// A shell of View with the module of [`crate::testing::acme`], its provider naming [`NAMED`].
    fn named(
        unavailable: &[&'static str],
        store: Option<crate::store::Store>,
    ) -> (Shell, Arc<crate::testing::acme::Provider>) {
        let (registrar, provider) = crate::testing::acme::registrar_saying(said(unavailable));
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(EngineRender), None, store)
            .expect("the shell starts");
        shell.set_map(false);
        (shell, provider)
    }

    fn said(unavailable: &[&'static str]) -> crate::testing::acme::Says {
        crate::testing::acme::Says {
            built_in: NAMED.to_vec(),
            unavailable: unavailable.to_vec(),
            ..Default::default()
        }
    }

    /// One the program names that cannot be used is gone from the window at the next poll, wherever
    /// it showed, a document and its drawer open. Back again, all is as it was.
    #[test]
    fn one_unavailable_leaves_no_trace() {
        let pdf = PdfFile::in_folder("no trace", "page", &three_pages());
        for of in NAMED {
            let (mut shell, provider) = named(&[], None);
            let w = shell.open_window();
            opened(&mut shell, w, &pdf);
            let before = all_traces(&mut shell, w, of);
            // The Navigator's panel alone has an id, Document's are its own and Fonts.
            let least = match of {
                "view.navigator" => 1,
                "view.document" => 2,
                _ => 3,
            };
            assert!(before.len() >= least, "{of}: {before:?}");

            provider.say(said(&[of]));
            assert!(shell.poll(), "shown anew");
            assert_eq!(traces(&shell, w, of), [""; 0], "{of}");
            shell.settle();
            assert_eq!(all_traces(&mut shell, w, of), [""; 0], "{of} settled");

            provider.say(said(&[]));
            shell.poll();
            shell.settle();
            assert_eq!(all_traces(&mut shell, w, of), before, "{of} is back");
        }
    }

    /// One unavailable at the start is not in the first frame either, nor in any after it, with a
    /// saved arrangement that has the drawer Document open and a file given at the start.
    #[test]
    fn one_unavailable_at_the_start_never_shows() {
        let pdf = PdfFile::in_folder("first frame", "page", &three_pages());
        let folder = pdf.path().with_file_name("settings");
        let (mut shell, _) = named(&[], Some(crate::store::Store::at(&folder)));
        let w = shell.open_window();
        opened(&mut shell, w, &pdf);
        shell.save_arrangement();
        let far = std::time::Instant::now() + std::time::Duration::from_secs(60);
        assert!(shell.finish_arrangement(far), "it is written");

        for unavailable in [&[][..], &NAMED] {
            let store = Some(crate::store::Store::at(&folder));
            let (mut shell, _) = named(unavailable, store);
            let w = shell.open_window();
            let seen = |shell: &Shell| -> Vec<String> {
                (NAMED.iter()).flat_map(|of| traces(shell, w, of)).collect()
            };
            let drawer = |shell: &Shell| {
                let frame = shell.frame(w, Platform::Linux);
                frame.drawer.map(|drawer| drawer.id)
            };
            let mut found = seen(&shell);
            let first = drawer(&shell);
            shell.run(w, Invocation::open_path(&pdf.path().to_string_lossy()));
            let start = std::time::Instant::now();
            loop {
                shell.poll();
                found.extend(seen(&shell));
                found.extend(drawer(&shell).map(str::to_string));
                if !shell.session().busy() {
                    break;
                }
                assert!(start.elapsed().as_secs() < 60, "the file is shown");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let section = (shell.frame(w, Platform::Linux).sections.iter())
                .any(|section| section.id == "view.navigator");
            if unavailable.is_empty() {
                assert_eq!((first, section), (Some("view.document"), true), "kept");
            } else {
                assert_eq!((first, found, section), (None, vec![], false));
            }
        }
    }




    #[test]
    fn a_viewing_mode_unavailable_leaves_no_trace() {
        use ifpdf_view_commands::{KeyEvent, Mode};
        let pdf = PdfFile::in_folder("no mode", "page", &three_pages());
        let (by, of) = ("view.modes", "view.wireframe");
        let says = |unavailable: &[&'static str]| crate::testing::acme::Says {
            built_in: vec![by],
            unavailable: unavailable.to_vec(),
            ..Default::default()
        };
        let (registrar, provider) = crate::testing::acme::registrar_saying(says(&[by]));
        let spec = (registrar.registry().specs()).find(|spec| spec.id.as_str() == of);
        let chord = spec.and_then(|spec| spec.chord).expect("its key");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(EngineRender), None, None)
            .expect("the shell starts");
        shell.set_map(false);
        let w = shell.open_window();
        assert_eq!(traces(&shell, w, by), [""; 0], "{of}: the first frame");
        shell.run(w, Invocation::open_path(&pdf.path().to_string_lossy()));
        shell.settle();
        let press = |shell: &mut Shell| {
            let event = KeyEvent {
                key: chord.key,
                mods: chord.mods,
                text: String::new(),
            };
            shell.key(w, chord, &event);
            shell.settle();
            shell.session().view(w).expect("the window").mode()
        };
        assert_eq!(press(&mut shell), Mode::Preview, "{of}: its key");
        assert_eq!(all_traces(&mut shell, w, by), [""; 0], "{of}");

        provider.say(says(&[]));
        shell.poll();
        assert_ne!(traces(&shell, w, by), [""; 0], "{of}: usable");
        assert_eq!(press(&mut shell), Mode::Of(of), "{of}: on by its key");

        provider.say(says(&[by]));
        shell.poll();
        shell.settle();
        let mode = shell.session().view(w).expect("the window").mode();
        assert_eq!(mode, Mode::Preview, "{of}: back in Print View");
        assert_eq!(all_traces(&mut shell, w, by), [""; 0], "{of}: gone");
    }
}
