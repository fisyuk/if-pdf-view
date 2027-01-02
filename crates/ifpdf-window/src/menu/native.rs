//! The native menus' core, free of the menu library: the
//! native tree of a window's menus on macOS or Windows, the plan from the installed tree to the
//! next, and the map from an item's id to its window and invocation. The menu library's layer
//! (`menu::layer`) implements `Backend`; the tests fake it.
//!
//! Built once: after a command only checks and titles are set, and on Windows what is lit; a menu is made again only when
//! its shape changes (an item added, removed or moved, an invocation but one of Link With or a chord
//! changed): on
//! Windows each changed top-level menu, on macOS the whole tree. After every menu event every
//! check of its window is set from the model (the system flipped the clicked one), and on macOS
//! a change of the focused window sets every check and title from that window's model.

use std::collections::HashSet;

use ifpdf_view_commands::{Chord, Invocation, Key, LINK, Layout, Shortcuts, TAB_MOVE, WindowId};

use super::{Item, Menu, Platform, System, SystemItem};

/// What an item shows of its chord.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Shortcut {
    None,
    /// macOS: the menu's key equivalent, only for a chord with Primary, and the
    /// character its key types; none for a key that types nothing. Another layout is another shape.
    Equivalent(Chord, Option<char>),
    /// Windows: the chord's text after a tab; the menu takes no key.
    Text(String),
}

/// An item of a native menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Node {
    Item {
        id: String,
        /// The title with `&` doubled.
        title: String,
        shortcut: Shortcut,
        checked: Option<bool>,
        /// Not enabled, the system shows it dimmed and takes no click.
        enabled: bool,
        run: Invocation,
    },
    Submenu {
        id: String,
        title: String,
        items: Vec<Node>,
    },
    Separator,
    System(System),
}

impl Node {
    /// The text the native item shows: its title, on Windows with a tab and the chord's text.
    pub(crate) fn text(&self) -> String {
        match self {
            Node::Item {
                title,
                shortcut: Shortcut::Text(text),
                ..
            } => format!("{title}\t{text}"),
            Node::Item { title, .. } | Node::Submenu { title, .. } => title.clone(),
            Node::System(System { title, .. }) => title.clone(),
            Node::Separator => String::new(),
        }
    }
}

/// A menu of the native bar.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NativeMenu {
    pub id: String,
    /// The bar's title, with `&` before its access key.
    pub title: String,
    pub items: Vec<Node>,
    /// The Window menu on macOS: the system lists the open windows in it.
    pub windows: bool,
    /// The Help menu on macOS: the system puts its own search items into it.
    ///
    pub help: bool,
    /// The Edit menu on macOS: the system lights and dims its items.
    pub edit: bool,
}

/// The native tree of a window's menus: ids unique across the tree, made from the item's path
/// (its menu, the places of its submenus, its invocation) and on Windows the number `of`. A row
/// of Link With has for its settings the windows of the list, `window` with them, and its place:
/// its settings hold the other window's number alone, and on macOS each change of the focus between
/// two documents would make the whole bar again. Once a window joins or leaves the list, an id from
/// before is no row's.
/// The keys are named by the map `keys`.
fn tree_of(
    of: WindowId,
    window: WindowId,
    menus: &[Menu],
    keys: &Shortcuts,
    platform: Platform,
) -> Vec<NativeMenu> {
    let prefix = match platform {
        Platform::Windows => format!("{}:", of.0),
        _ => String::new(),
    };
    let mut ids = HashSet::new();
    menus
        .iter()
        .map(|menu| {
            let id = unique(&mut ids, format!("{prefix}{:?}", menu.id));
            NativeMenu {
                items: nodes(&menu.items, &id, (window, keys, platform), &mut ids),
                id,
                title: menu.title.clone(),
                windows: platform == Platform::MacOs
                    && menu.id == ifpdf_view_commands::MenuId::Window,
                help: platform == Platform::MacOs && menu.id == ifpdf_view_commands::MenuId::Help,
                edit: platform == Platform::MacOs && menu.id == ifpdf_view_commands::MenuId::Edit,
            }
        })
        .collect()
}

/// An id not yet taken: the path, with a number after it if an item of the same path came first.
fn unique(ids: &mut HashSet<String>, path: String) -> String {
    let mut id = path.clone();
    let mut n = 1;
    while !ids.insert(id.clone()) {
        n += 1;
        id = format!("{path}#{n}");
    }
    id
}

/// An item's id as a log line prints it: up to its invocation's settings, so the command alone
/// shows and never a recent file's path.
pub(crate) fn printed_id(id: &str) -> &str {
    id.split('{').next().unwrap_or_default()
}

/// `&` doubled, so the system shows it and takes no access key from it.
fn escaped(title: &str) -> String {
    title.replace('&', "&&")
}

/// The window that a row of Link With or of Move Tab to Window names.
fn named(run: &Invocation) -> Option<u64> {
    let of = match run.id.as_str() {
        id if id == LINK.as_str() => "window",
        id if id == TAB_MOVE.as_str() => "to",
        _ => return None,
    };
    run.settings.get(of)?.as_u64()
}

/// The numbers of the windows that those rows among `items` name, and of `window`, whose menu it is,
/// in their order: the same list whichever of them is in front.
fn listed(items: &[Item], window: WindowId) -> String {
    let named = items.iter().filter_map(|item| match item {
        Item::Run { run, .. } => named(run),
        _ => None,
    });
    let mut numbers: Vec<u64> = named.chain([window.0]).collect();
    numbers.sort_unstable();
    let numbers: Vec<String> = numbers.iter().map(u64::to_string).collect();
    numbers.join(",")
}

fn nodes(
    items: &[Item],
    parent: &str,
    made: (WindowId, &Shortcuts, Platform),
    ids: &mut HashSet<String>,
) -> Vec<Node> {
    let (window, keys, platform) = made;
    let listed = listed(items, window);
    items
        .iter()
        .enumerate()
        .map(|(index, item)| match item {
            Item::Run {
                title,
                run,
                chord,
                checked,
                enabled,
            } => {
                let shortcut = match (platform, chord) {
                    (Platform::Windows, Some(chord)) => {
                        Shortcut::Text(keys.chord_text(*chord, Platform::Windows))
                    }
                    (Platform::MacOs, Some(chord)) if chord.mods.primary => {
                        Shortcut::Equivalent(*chord, typed(*chord, keys.layout()))
                    }
                    _ => Shortcut::None,
                };
                let id = if named(run).is_some() {
                    format!("{parent}/{}/{listed}/{index}", run.id)
                } else {
                    format!("{parent}/{}{}", run.id, run.settings)
                };
                Node::Item {
                    id: unique(ids, id),
                    title: escaped(title),
                    shortcut,
                    checked: *checked,
                    enabled: *enabled,
                    run: run.clone(),
                }
            }
            Item::Submenu { title, items } => {
                let id = unique(ids, format!("{parent}/{index}"));
                Node::Submenu {
                    items: nodes(items, &id, made, ids),
                    id,
                    title: escaped(title),
                }
            }
            Item::Separator => Node::Separator,
            Item::System(system) => Node::System(system.clone()),
        })
        .collect()
}

/// The character of a chord's key equivalent, in lower case: the sign its key types under `layout`,
/// that of the US layout where it types none, or the key's digit.
fn typed(chord: Chord, layout: &Layout) -> Option<char> {
    let digit = || {
        let at = DIGITS.iter().position(|key| *key == chord.key)?;
        char::from_digit(u32::try_from(at).ok()?, 10)
    };
    let sign = (layout.sign(chord))
        .or_else(|| Layout::default().sign(chord))
        .or_else(digit)?;
    let mut lower = sign.to_lowercase();
    Some(lower.next().filter(|_| lower.len() == 0).unwrap_or(sign))
}

const DIGITS: [Key; 10] = [
    Key::Digit0,
    Key::Digit1,
    Key::Digit2,
    Key::Digit3,
    Key::Digit4,
    Key::Digit5,
    Key::Digit6,
    Key::Digit7,
    Key::Digit8,
    Key::Digit9,
];

/// What the native menus are told: the muda layer does it, the tests record it.
pub(crate) trait Backend {
    /// The window's whole bar (macOS: the application's menu) made and set.
    fn install(&mut self, window: WindowId, menus: &[NativeMenu]);
    /// The top-level menu at `index` of the window's bar made again (Windows).
    fn replace(&mut self, window: WindowId, index: usize, menu: &NativeMenu);
    fn set_checked(&mut self, window: WindowId, id: &str, checked: bool);
    fn set_text(&mut self, window: WindowId, id: &str, text: &str);
    /// The item at `place` of the window's bar lit or dimmed (Windows): the place of its menu in the
    /// bar, then of a submenu's or its own in each.
    fn set_enabled(&mut self, window: WindowId, place: &[usize], enabled: bool);
    /// The window's bar taken off before the window closes (Windows).
    fn remove(&mut self, window: WindowId);
}

/// A window's installed tree.
struct Installed {
    window: WindowId,
    /// The number its ids are made with on Windows.
    of: WindowId,
    menus: Vec<NativeMenu>,
    /// Checks to set from the model at the next update: a menu event flipped one.
    stale_checks: bool,
    /// Titles to set from the model at the next update: the tree shows another window's.
    stale_titles: bool,
    /// macOS: its window closed; the tree stays installed until the focused window's comes.
    orphan: bool,
}

/// [`tree_of`] a window whose bar was made for it.
#[cfg(test)]
pub(crate) fn tree(
    window: WindowId,
    menus: &[Menu],
    keys: &Shortcuts,
    platform: Platform,
) -> Vec<NativeMenu> {
    tree_of(window, window, menus, keys, platform)
}

/// The installed menus: one tree per window on Windows, one on macOS (the focused window's).
pub(crate) struct Native {
    platform: Platform,
    trees: Vec<Installed>,
}

impl Native {
    pub(crate) fn new(platform: Platform) -> Native {
        Native {
            platform,
            trees: Vec::new(),
        }
    }

    /// Whether the window's menus are installed (macOS: any window's).
    pub(crate) fn is_installed(&self, window: WindowId) -> bool {
        match self.platform {
            Platform::MacOs => !self.trees.is_empty(),
            _ => self.trees.iter().any(|tree| tree.window == window),
        }
    }

    /// Brings the window's native menus to its model (macOS: `window` is the focused one).
    pub(crate) fn update(
        &mut self,
        window: WindowId,
        model: &[Menu],
        keys: &Shortcuts,
        backend: &mut dyn Backend,
    ) {
        let mac = self.platform == Platform::MacOs;
        // The ids stand in the system's menu and outlive a turn, so a bar made for a document that
        // stood in another window's before takes a number no window has.
        let of = (self.trees.iter().find(|tree| tree.window == window)).map(|tree| tree.of);
        let free = |of: &WindowId| !self.trees.iter().any(|tree| tree.of == *of);
        let spare = (0..).map(|n| WindowId(u64::MAX - n));
        let of = of.or_else(|| std::iter::once(window).chain(spare).find(free));
        let of = of.unwrap_or(window);
        let next = tree_of(of, window, model, keys, self.platform);
        let found = self
            .trees
            .iter_mut()
            .find(|tree| mac || tree.window == window);
        let Some(installed) = found else {
            backend.install(window, &next);
            self.trees.push(Installed {
                window,
                of,
                menus: next,
                stale_checks: false,
                stale_titles: false,
                orphan: false,
            });
            return;
        };
        if installed.window != window || installed.orphan {
            installed.window = window;
            installed.orphan = false;
            installed.stale_checks = true;
            installed.stale_titles = true;
        }
        for step in plan(installed, &next, self.platform) {
            match step {
                Step::Install => backend.install(window, &next),
                Step::Replace(index) => {
                    if let Some(menu) = next.get(index) {
                        backend.replace(window, index, menu);
                    }
                }
                Step::Checked(id, checked) => backend.set_checked(window, &id, checked),
                Step::Text(id, text) => backend.set_text(window, &id, &text),
                Step::Enabled(place, on) => backend.set_enabled(window, &place, on),
            }
        }
        installed.menus = next;
        installed.stale_checks = false;
        installed.stale_titles = false;
    }

    /// The window and invocation of an item's id; the window's checks are set again at its next
    /// update, since the system flipped the clicked one.
    pub(crate) fn resolve(&mut self, id: &str) -> Option<(WindowId, Invocation)> {
        self.trees
            .iter_mut()
            .filter(|tree| !tree.orphan)
            .find_map(|tree| {
                let run = find(&tree.menus, id)?;
                tree.stale_checks = true;
                Some((tree.window, run))
            })
    }

    /// The windows of the system show other documents of theirs each:
    /// their menus stay and are brought to the new model at the next update, as macOS has it
    /// when another window comes to the front.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub(crate) fn turned(&mut self, turned: &[(WindowId, WindowId)]) {
        for tree in &mut self.trees {
            let now = crate::windows::now_of(turned, tree.window);
            if now != tree.window {
                tree.window = now;
                tree.stale_checks = true;
                tree.stale_titles = true;
            }
        }
    }

    /// Forgets a closing window's tree; on Windows its bar is taken off first.
    pub(crate) fn close(&mut self, window: WindowId, backend: &mut dyn Backend) {
        if self.platform == Platform::MacOs {
            for tree in self.trees.iter_mut().filter(|tree| tree.window == window) {
                tree.orphan = true;
            }
            return;
        }
        if let Some(index) = self.trees.iter().position(|tree| tree.window == window) {
            backend.remove(window);
            self.trees.remove(index);
        }
    }
}

fn find(menus: &[NativeMenu], id: &str) -> Option<Invocation> {
    fn search(items: &[Node], id: &str) -> Option<Invocation> {
        items.iter().find_map(|node| match node {
            Node::Item { id: own, run, .. } if own == id => Some(run.clone()),
            Node::Submenu { items, .. } => search(items, id),
            _ => None,
        })
    }
    menus.iter().find_map(|menu| search(&menu.items, id))
}

/// A step of the plan.
#[derive(Debug, PartialEq)]
enum Step {
    Install,
    Replace(usize),
    Checked(String, bool),
    Text(String, String),
    Enabled(Vec<usize>, bool),
}

/// A node as its shape: what a change of makes the menu again.
///
///
#[derive(PartialEq)]
enum Shape<'a> {
    Item(&'a str, &'a Shortcut, bool, bool),
    Submenu(&'a str, &'a str, Vec<Shape<'a>>),
    Separator,
    System(SystemItem),
}

fn shape(items: &[Node], platform: Platform) -> Vec<Shape<'_>> {
    items
        .iter()
        .map(|node| match node {
            Node::Item {
                id,
                shortcut,
                checked,
                enabled,
                ..
            } => {
                let enabled = *enabled || platform == Platform::Windows;
                Shape::Item(id, shortcut, checked.is_some(), enabled)
            }
            Node::Submenu { id, title, items } => Shape::Submenu(id, title, shape(items, platform)),
            Node::Separator => Shape::Separator,
            Node::System(System { item, .. }) => Shape::System(*item),
        })
        .collect()
}

fn same_shape(old: &NativeMenu, new: &NativeMenu, platform: Platform) -> bool {
    old.id == new.id
        && old.title == new.title
        && old.windows == new.windows
        && shape(&old.items, platform) == shape(&new.items, platform)
}

/// The steps from the installed tree to the next.
fn plan(installed: &Installed, next: &[NativeMenu], platform: Platform) -> Vec<Step> {
    let old = &installed.menus;
    if old.len() != next.len() {
        return vec![Step::Install];
    }
    let changed: Vec<usize> = old
        .iter()
        .zip(next)
        .enumerate()
        .filter(|(_, (old, new))| !same_shape(old, new, platform))
        .map(|(index, _)| index)
        .collect();
    if !changed.is_empty() && platform == Platform::MacOs {
        return vec![Step::Install];
    }
    let mut steps: Vec<Step> = changed.iter().map(|&index| Step::Replace(index)).collect();
    for (index, (old, new)) in old.iter().zip(next).enumerate() {
        if !changed.contains(&index) {
            settings((&old.items, &new.items), &[index], installed, &mut steps);
        }
    }
    steps
}

/// Checks and texts that differ, or all of them when they are stale, and what is lit or dimmed where that
/// is no part of the shape; `parent`: the place of the menu in the bar ([`Backend::set_enabled`]).
fn settings(
    (old, new): (&[Node], &[Node]),
    parent: &[usize],
    installed: &Installed,
    steps: &mut Vec<Step>,
) {
    for (index, (old, new)) in old.iter().zip(new).enumerate() {
        let place = || [parent, &[index]].concat();
        match (old, new) {
            (
                Node::Item {
                    checked: was,
                    id,
                    enabled: lit,
                    ..
                },
                Node::Item {
                    checked, enabled, ..
                },
            ) => {
                if lit != enabled {
                    steps.push(Step::Enabled(place(), *enabled));
                }
                if let Some(checked) = *checked
                    && (installed.stale_checks || *was != Some(checked))
                {
                    steps.push(Step::Checked(id.clone(), checked));
                }
                if installed.stale_titles || old.text() != new.text() {
                    steps.push(Step::Text(id.clone(), new.text()));
                }
            }
            (Node::Submenu { items: was, .. }, Node::Submenu { items, .. }) => {
                settings((was, items), &place(), installed, steps);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_view_commands::{
        BOXES, Chord, Content, DRAW_STOP, Error, Extension, HAND, Icon, Invocation, Key, LINK,
        Language, MenuId, Mods, NEW_WINDOW, OPEN, PAGE_NEXT, Panel, PanelContext, PanelSpec,
        PanelView, PointerEvent, QUIT, Registrar, Reply, RowId, SECTION_FULL, Shortcuts, TOOL_PICK,
        TURN_CLOCKWISE, TextKey, Tool, ToolContext, ToolSpec, ViewExtension, WINDOW_TOOLBAR,
        WindowId, ZOOM_IN, ZOOM_NATURAL, ZOOM_OUT,
    };
    use serde_json::json;

    use super::{Backend, Native, NativeMenu, Node, Shortcut, tree};
    use crate::menu::{Item, Menu, Platform, model};
    use crate::shell::{OpenFrom, Shell};
    use crate::testing;
    use crate::view::tests::{File, Stub, three_pages};
    use crate::windows::Fields;

    /// A call the backend received.
    #[derive(Clone, Debug, PartialEq)]
    enum Call {
        Install(WindowId),
        Replace(WindowId, usize),
        Checked(WindowId, String, bool),
        Text(WindowId, String, String),
        Enabled(WindowId, Vec<usize>, bool),
        Remove(WindowId),
    }

    /// The calls, and the menus each install and replace received.
    #[derive(Default)]
    struct Fake(Vec<Call>, Vec<Vec<NativeMenu>>);

    impl Backend for Fake {
        fn install(&mut self, window: WindowId, menus: &[NativeMenu]) {
            self.0.push(Call::Install(window));
            self.1.push(menus.to_vec());
        }
        fn replace(&mut self, window: WindowId, index: usize, menu: &NativeMenu) {
            self.0.push(Call::Replace(window, index));
            self.1.push(vec![menu.clone()]);
        }
        fn set_checked(&mut self, window: WindowId, id: &str, checked: bool) {
            self.0.push(Call::Checked(window, id.to_string(), checked));
        }
        fn set_text(&mut self, window: WindowId, id: &str, text: &str) {
            self.0
                .push(Call::Text(window, id.to_string(), text.to_string()));
        }
        fn set_enabled(&mut self, window: WindowId, place: &[usize], enabled: bool) {
            self.0.push(Call::Enabled(window, place.to_vec(), enabled));
        }
        fn remove(&mut self, window: WindowId) {
            self.0.push(Call::Remove(window));
        }
    }

    impl Fake {
        fn take(&mut self) -> Vec<Call> {
            std::mem::take(&mut self.0)
        }

        fn take_menus(&mut self) -> Vec<Vec<NativeMenu>> {
            std::mem::take(&mut self.1)
        }
    }

    /// The text of every item and submenu of a tree, by id.
    fn texts_of(menus: &[NativeMenu]) -> std::collections::HashMap<String, String> {
        fn walk(items: &[Node], out: &mut std::collections::HashMap<String, String>) {
            for node in items {
                match node {
                    Node::Item { id, .. } => {
                        out.insert(id.clone(), node.text());
                    }
                    Node::Submenu { id, items, .. } => {
                        out.insert(id.clone(), node.text());
                        walk(items, out);
                    }
                    _ => {}
                }
            }
        }
        let mut out = std::collections::HashMap::new();
        for menu in menus {
            walk(&menu.items, &mut out);
        }
        out
    }





    #[test]
    fn a_language_switch_in_every_window() {
        let file = File::new("g1", &three_pages());
        let run = Invocation {
            id: "app.language".to_string(),
            settings: json!({ "language": "ru" }),
        };
        for platform in [Platform::Windows, Platform::MacOs] {
            let (mut shell, w1) = shell(&file);
            let w2 = shell.open_window();
            // A document in both: Reload is dimmed without one, which makes the bar again.
            shell.open_path(w2, file.path(), OpenFrom::CommandLine);
            shell.settle();
            let mut native = Native::new(platform);
            let mut fake = Fake::default();
            let installed: &[WindowId] = match platform {
                Platform::Windows => &[w1, w2],
                _ => &[w1],
            };
            for &w in installed {
                native.update(
                    w,
                    &model(&shell, w, platform),
                    shell.session().shortcuts(),
                    &mut fake,
                );
            }
            fake.take();
            fake.take_menus();
            shell.run(w1, run.clone());
            let russian = |shell: &Shell, w| {
                tree(
                    w,
                    &model(shell, w, platform),
                    shell.session().shortcuts(),
                    platform,
                )
            };
            if platform == Platform::Windows {
                for w in [w1, w2] {
                    let menus = russian(&shell, w);
                    native.update(
                        w,
                        &model(&shell, w, platform),
                        shell.session().shortcuts(),
                        &mut fake,
                    );
                    let replaced: Vec<Call> =
                        (0..menus.len()).map(|at| Call::Replace(w, at)).collect();
                    assert_eq!(fake.take(), replaced, "{w:?}");
                    let carried: Vec<Vec<NativeMenu>> =
                        menus.iter().map(|menu| vec![menu.clone()]).collect();
                    assert_eq!(fake.take_menus(), carried, "{w:?}");
                }
                continue;
            }
            native.update(
                w1,
                &model(&shell, w1, platform),
                shell.session().shortcuts(),
                &mut fake,
            );
            assert_eq!(fake.take(), [Call::Install(w1)]);
            assert_eq!(fake.take_menus(), [russian(&shell, w1)]);
            native.update(
                w2,
                &model(&shell, w2, platform),
                shell.session().shortcuts(),
                &mut fake,
            );
            let texts = texts_of(&russian(&shell, w2));
            let calls = fake.take();
            let hide = (shell.registrar().text_tables())
                .get(
                    &Language::RUSSIAN,
                    &TextKey::message("menu-hide-toolbar"),
                    &[],
                )
                .expect("the toolbar item's Russian");
            let mut toolbar = false;
            for call in &calls {
                match call {
                    Call::Checked(w, ..) => assert_eq!(*w, w2),
                    Call::Text(w, id, text) => {
                        assert_eq!((*w, texts.get(id)), (w2, Some(text)), "{id}");
                        toolbar |= *text == hide;
                    }
                    other => panic!("{other:?}"),
                }
            }
            assert!(toolbar, "the toolbar item's Russian: {calls:?}");
        }
    }

    /// a key equivalent is the character its key types, and another layout alone makes the
    /// menu again. Defect: a menu that keeps the old keys.
    #[test]
    fn the_menu_follows_the_layout() {
        use crate::testing::{FRENCH, GERMAN, layout_of};
        for platform in [Platform::MacOs, Platform::Windows] {
            let (mut shell, w) = bare_shell();
            let mut native = Native::new(platform);
            let mut fake = Fake::default();
            let mut update = |shell: &Shell| {
                let menus = model(shell, w, platform);
                native.update(w, &menus, shell.session().shortcuts(), &mut fake);
                fake.take()
            };
            update(&shell);
            let typed = |shell: &Shell, id: &str| {
                let menus = model(shell, w, platform);
                let native = tree(w, &menus, shell.session().shortcuts(), platform);
                match node(&all_pairs(&menus, &native), id) {
                    Node::Item {
                        shortcut: Shortcut::Equivalent(_, sign),
                        ..
                    } => *sign,
                    _ => None,
                }
            };
            let german = [(ZOOM_IN, '+'), (ZOOM_OUT, '-'), (QUIT, 'q')];
            for (table, signs) in [(GERMAN, &german[..]), (FRENCH, &[(ZOOM_NATURAL, '1')])] {
                shell.set_layout(layout_of(table, table));
                let calls = update(&shell);
                if platform == Platform::MacOs {
                    assert_eq!(calls, [Call::Install(w)]);
                    for (id, sign) in signs {
                        assert_eq!(typed(&shell, id.as_str()), Some(*sign), "{}", id.as_str());
                    }
                } else {
                    let replaced = |call: &Call| matches!(call, Call::Replace(..));
                    assert!(!calls.is_empty() && calls.iter().all(replaced), "{calls:?}");
                }
            }
        }
    }

    /// on macOS alone a menu is lit and dimmed by the system, Edit, and every item of it is
    /// the system's, so that its file windows find their keys there; elsewhere Edit is View's.
    #[test]
    fn the_edit_menu_is_the_systems_on_macos() {
        let file = File::new("edit-menu", &three_pages());
        let (shell, w) = shell(&file);
        for platform in [Platform::MacOs, Platform::Windows] {
            let menus = tree(
                w,
                &model(&shell, w, platform),
                shell.session().shortcuts(),
                platform,
            );
            let lit: Vec<&NativeMenu> = menus.iter().filter(|menu| menu.edit).collect();
            if platform == Platform::Windows {
                assert!(lit.is_empty(), "{platform:?}");
                continue;
            }
            let [edit] = lit[..] else {
                panic!("one Edit menu: {}", lit.len());
            };
            assert_eq!(edit.id, format!("{:?}", MenuId::Edit));
            let systems = |node: &Node| matches!(node, Node::System(_) | Node::Separator);
            assert!(edit.items.iter().all(systems), "{:?}", edit.items);
        }
    }

    /// `test.marker`: a tool with nothing to do.
    struct Marker;

    impl Tool for Marker {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.marker",
                chord: None,
                icon: Icon("M5 5H19V19H5Z"),
                toolbar: None,
                shape: ifpdf_view_commands::PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, _: &PointerEvent) -> Reply {
            Reply::Ignored
        }
    }

    /// `test.marker.drawer`: a drawer only while the marker is the tool.
    struct MarkerDrawer;

    impl Panel for MarkerDrawer {
        fn spec(&self) -> PanelSpec {
            PanelSpec::drawer("test.marker.drawer", Icon("M5 5H19V19H5Z"))
                .when(PanelContext::Tool("test.marker"))
        }

        fn content(&self, _: &PanelView<'_>) -> Content {
            Content::List(Vec::new())
        }
    }

    /// `test.full`: a drawer with a full mode, since none of View's has one.
    struct FullDrawer;

    impl Panel for FullDrawer {
        fn spec(&self) -> PanelSpec {
            PanelSpec::drawer("test.full", Icon("M4 4H20V20H4Z")).with_full_mode()
        }

        fn content(&self, _: &PanelView<'_>) -> Content {
            Content::List(Vec::new())
        }
    }

    struct Marking;

    impl Extension for Marking {
        fn name(&self) -> &'static str {
            "marking"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.tool(Box::new(|| Box::new(Marker)))?;
            r.panel(Box::new(MarkerDrawer))?;
            r.panel(Box::new(FullDrawer))?;
            r.texts(
                Language::ENGLISH,
                "tool-test-marker = Marker\npanel-test-marker-drawer = Marker's drawer\n\
                 panel-test-full = Full drawer\n",
            )
        }
    }

    /// The shell on the three-page stub with View's extension, the marker and the full drawer,
    /// and one window showing the three pages.
    fn shell(file: &File) -> (Shell, WindowId) {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        registrar.add(&Marking).expect("the marker registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        shell.open_path(window, file.path(), OpenFrom::CommandLine);
        shell.settle();
        (shell, window)
    }

    fn bare_shell() -> (Shell, WindowId) {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        (shell, window)
    }

    /// Every item of the tree with the model's item it was made from, in order.
    fn pairs<'a>(model: &'a [Item], nodes: &'a [Node], out: &mut Vec<(&'a Item, &'a Node)>) {
        assert_eq!(model.len(), nodes.len());
        for (item, node) in model.iter().zip(nodes) {
            if let (Item::Submenu { items, .. }, Node::Submenu { items: inner, .. }) = (item, node)
            {
                pairs(items, inner, out);
            }
            out.push((item, node));
        }
    }

    fn all_pairs<'a>(menus: &'a [Menu], tree: &'a [NativeMenu]) -> Vec<(&'a Item, &'a Node)> {
        let mut out = Vec::new();
        for (menu, native) in menus.iter().zip(tree) {
            pairs(&menu.items, &native.items, &mut out);
        }
        out
    }

    /// The node of the item running `id` with no settings.
    fn node<'a>(tree: &'a [(&'a Item, &'a Node)], id: &str) -> &'a Node {
        tree.iter()
            .find_map(|(_, node)| match node {
                Node::Item { run, .. } if run == &Invocation::bare(id) => Some(*node),
                _ => None,
            })
            .unwrap_or_else(|| panic!("an item running {id}"))
    }

    fn id_of(node: &Node) -> String {
        match node {
            Node::Item { id, .. } | Node::Submenu { id, .. } => id.clone(),
            _ => panic!("a node with an id"),
        }
    }

    /// the native tree from View's model per platform: key equivalents on macOS only for
    /// chords with Primary, texts and no accelerator on Windows, unique ids, the model's checks,
    /// `&` doubled in item titles.
    #[test]
    fn native_tree_per_platform() {
        let (shell, w) = bare_shell();
        let sections: Vec<(String, bool)> = shell
            .session()
            .panels()
            .iter()
            .filter(|spec| spec.is_side() && shell.session().has_section(spec, w))
            .map(|spec| {
                let title = shell
                    .texts()
                    .get(&Language::ENGLISH, &TextKey::panel_title(spec.id), &[])
                    .expect("a section's title");
                (title, spec.full_mode)
            })
            .collect();
        assert!(!sections.is_empty());
        for platform in [Platform::MacOs, Platform::Windows] {
            let menus = model(&shell, w, platform);
            let native = tree(w, &menus, shell.session().shortcuts(), platform);
            let pairs = all_pairs(&menus, &native);
            let mut ids: Vec<String> = native.iter().map(|menu| menu.id.clone()).collect();
            for (item, node) in &pairs {
                if let Node::Item { id, .. } | Node::Submenu { id, .. } = node {
                    ids.push(id.clone());
                }
                if let (Item::Run { checked, .. }, Node::Item { checked: own, .. }) = (item, node) {
                    assert_eq!(checked, own, "{platform:?}: a check from the model");
                }
            }
            let distinct: std::collections::HashSet<&String> = ids.iter().collect();
            assert_eq!(
                distinct.len(),
                ids.len(),
                "{platform:?}: ids unique: {ids:#?}"
            );
            // Window, Fold, Move Up, Move Down, and Full Section for a section with a full mode.
            for (section, full) in &sections {
                let count = pairs
                    .iter()
                    .filter(
                        |(_, node)| matches!(node, Node::Item { title, .. } if title == section),
                    )
                    .count();
                assert_eq!(
                    count,
                    4 + usize::from(*full),
                    "{platform:?}: {section} in Window and its submenus"
                );
            }
            match platform {
                Platform::MacOs => {
                    let open = node(&pairs, OPEN.as_str());
                    assert!(matches!(
                        open,
                        Node::Item { shortcut: Shortcut::Equivalent(chord, _), .. }
                            if *chord == Chord::new(Mods::PRIMARY, Key::O)
                    ));
                    let new = node(&pairs, NEW_WINDOW.as_str());
                    assert!(matches!(
                        new,
                        Node::Item { shortcut: Shortcut::Equivalent(chord, _), .. }
                            if *chord == Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::N)
                    ));
                    let mut without = 0;
                    for (item, node) in &pairs {
                        if let (Item::Run { chord, .. }, Node::Item { shortcut, .. }) = (item, node)
                        {
                            let primary = chord.is_some_and(|chord| chord.mods.primary);
                            if chord.is_some() && !primary {
                                without += 1;
                            }
                            assert_eq!(
                                matches!(shortcut, Shortcut::Equivalent(..)),
                                primary,
                                "{node:?}"
                            );
                            assert!(!matches!(shortcut, Shortcut::Text(_)));
                        }
                    }
                    // Stop Drawing and the four page keys at least.
                    assert!(without >= 5, "chords without Primary: {without}");
                    assert!(matches!(
                        node(&pairs, DRAW_STOP.as_str()),
                        Node::Item {
                            shortcut: Shortcut::None,
                            ..
                        }
                    ));
                }
                Platform::Windows => {
                    for (_, node) in &pairs {
                        if let Node::Item { shortcut, .. } = node {
                            assert!(!matches!(shortcut, Shortcut::Equivalent(..)), "{node:?}");
                        }
                    }
                    assert_eq!(node(&pairs, OPEN.as_str()).text(), "Open…\tCtrl+O");
                    assert_eq!(node(&pairs, PAGE_NEXT.as_str()).text(), "Next Page\tPgDn");
                    let titles: Vec<&str> = native.iter().map(|menu| menu.title.as_str()).collect();
                    assert!(titles.contains(&"&File") && titles.contains(&"&Window"));
                }
                Platform::Linux => unreachable!(),
            }
        }

        let made = [Menu {
            id: MenuId::Tools,
            title: "&Tools".to_string(),
            items: vec![Item::Run {
                title: "Bleed & Trim".to_string(),
                run: Invocation::bare("test.bleed"),
                chord: None,
                checked: None,
                enabled: true,
            }],
        }];
        let native = tree(w, &made, &Shortcuts::default(), Platform::Windows);
        assert_eq!(native[0].title, "&Tools");
        assert_eq!(native[0].items[0].text(), "Bleed && Trim");
    }

    /// The id of the model's item running `run` in the window's tree.
    fn id_in(shell: &Shell, w: WindowId, platform: Platform, run: &Invocation) -> String {
        let menus = model(shell, w, platform);
        let native = tree(w, &menus, shell.session().shortcuts(), platform);
        let pairs = all_pairs(&menus, &native);
        pairs
            .iter()
            .find_map(|(_, node)| match node {
                Node::Item { run: own, .. } if own == run => Some(id_of(node)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("an item running {run:?}"))
    }

    /// The index of the Window menu in the window's bar.
    fn window_index(shell: &Shell, w: WindowId, platform: Platform) -> usize {
        model(shell, w, platform)
            .iter()
            .position(|menu| menu.id == MenuId::Window)
            .expect("a Window menu")
    }





    #[test]
    fn the_menu_follows_the_keys() {
        use crate::shortcuts_tests::{give, open_tab, wait};
        fn chords(items: &[Item], all: &mut Vec<Chord>) {
            for item in items {
                match item {
                    Item::Run { chord, .. } => all.extend(*chord),
                    Item::Submenu { items, .. } => chords(items, all),
                    Item::Separator | Item::System(_) => {}
                }
            }
        }
        let bare = |menus: &[Menu]| {
            let mut all = Vec::new();
            menus.iter().for_each(|menu| chords(&menu.items, &mut all));
            all.is_empty()
        };
        let system = |menus: &[Menu]| -> Vec<String> {
            let items = menus.iter().flat_map(|menu| &menu.items);
            let system = items.filter(|item| matches!(item, Item::System(_)));
            system.map(|item| format!("{item:?}")).collect()
        };
        let clockwise = RowId::command(TURN_CLOCKWISE.as_str());
        for platform in [Platform::MacOs, Platform::Windows] {
            let (mut bench, _file) = crate::frame::tests::inks_bench(1200, 750);
            let window = bench.window;
            let mut native = Native::new(platform);
            let mut fake = Fake::default();
            native.update(
                window,
                &model(&bench.shell, window, platform),
                bench.shell.session().shortcuts(),
                &mut fake,
            );
            fake.take();
            give(&mut bench, &clockwise, "Primary+Shift+K");
            native.update(
                window,
                &model(&bench.shell, window, platform),
                bench.shell.session().shortcuts(),
                &mut fake,
            );
            let changes = fake.take();
            match platform {
                Platform::MacOs => assert_eq!(changes, [Call::Install(window)]),
                _ => assert!(matches!(changes[..], [Call::Replace(..)]), "{changes:?}"),
            }

            open_tab(&mut bench);
            let whole = model(&bench.shell, window, platform);
            let shown = |bench: &mut testing::Bench, front| {
                let menus = model(&bench.shell, window, platform);
                let mut settings = bench.settings().expect("Settings is open");
                let takes = crate::settings_window::takes_keys(settings.parts().1);
                crate::menu::of_front(menus, front, takes)
            };
            assert_eq!(shown(&mut bench, Fields::Settings), whole);
            wait(&mut bench, &clockwise);
            let without = shown(&mut bench, Fields::Settings);
            assert!(bare(&without) && !bare(&whole));
            assert_eq!(system(&without), system(&whole));
            // Until the key is let go: its repeats are no menu's.
            let [press, release] = testing::chord_strokes(Chord::new(Mods::NONE, Key::Escape));
            bench.settings().expect("open").key_event(press);
            assert!(bare(&shown(&mut bench, Fields::Settings)));
            bench.settings().expect("open").key_event(release);
            assert_eq!(shown(&mut bench, Fields::Settings), whole);

            let mut settings = bench.settings().expect("open");
            let (harness, state) = settings.parts();
            let (area, _) = crate::shortcuts_tests::find_area(harness, state);
            harness.render_root().focus_on(Some(area));
            settings.type_text("z");
            assert!(bare(&shown(&mut bench, Fields::Settings)));
            assert_eq!(shown(&mut bench, Fields::Document), whole);
        }
    }

    /// the plan and the events through the fake backend: checks and titles set in place
    /// after a command;
    /// only the changed menu
    /// made again (Windows) or the tree (macOS) when a tool brings a drawer; the clicked check
    /// set again after its event; an event runs in its window (Windows: the bar's; macOS: the
    /// focused one's, whose model the tree takes); on macOS a closed window's tree stays
    /// installed and runs nothing.
    #[test]
    fn plan_and_events() {
        let file = File::new("n2", &three_pages());
        let toolbar = Invocation::bare(WINDOW_TOOLBAR.as_str());
        let pick = |id: &str| Invocation {
            id: TOOL_PICK.as_str().to_string(),
            settings: json!({ "id": id }),
        };
        for platform in [Platform::Windows, Platform::MacOs] {
            // A command: only its check (Windows) or its title (macOS) set.
            let (mut shell, w) = shell(&file);
            let mut native = Native::new(platform);
            let mut fake = Fake::default();
            assert!(!native.is_installed(w));
            native.update(
                w,
                &model(&shell, w, platform),
                shell.session().shortcuts(),
                &mut fake,
            );
            assert_eq!(fake.take(), [Call::Install(w)]);
            assert!(native.is_installed(w));
            native.update(
                w,
                &model(&shell, w, platform),
                shell.session().shortcuts(),
                &mut fake,
            );
            assert_eq!(
                fake.take(),
                [],
                "{platform:?}: nothing changed, nothing done"
            );
            let id = id_in(&shell, w, platform, &toolbar);
            shell.run(w, toolbar.clone());
            native.update(
                w,
                &model(&shell, w, platform),
                shell.session().shortcuts(),
                &mut fake,
            );
            let expected = match platform {
                Platform::Windows => Call::Checked(w, id, false),
                _ => Call::Text(w, id, "Show Toolbar".to_string()),
            };
            assert_eq!(fake.take(), [expected], "{platform:?}");

            // Page Boxes and Full Section › the full drawer checked in place.
            let boxes = Invocation::bare(BOXES.as_str());
            let full = Invocation {
                id: SECTION_FULL.as_str().to_string(),
                settings: json!({ "id": "test.full" }),
            };
            let checks = [&boxes, &full].map(|run| id_in(&shell, w, platform, run));
            shell.run(w, boxes);
            shell.run(w, full);
            native.update(
                w,
                &model(&shell, w, platform),
                shell.session().shortcuts(),
                &mut fake,
            );
            let expected = checks.map(|id| Call::Checked(w, id, true));
            assert_eq!(fake.take(), expected, "{platform:?}");

            // A tool that brings a drawer: Window's menu made again (Windows), the tree (macOS).
            shell.run(w, pick("test.marker"));
            native.update(
                w,
                &model(&shell, w, platform),
                shell.session().shortcuts(),
                &mut fake,
            );
            let calls = fake.take();
            match platform {
                Platform::Windows => {
                    let made: Vec<&Call> = calls
                        .iter()
                        .filter(|call| matches!(call, Call::Replace(..) | Call::Install(_)))
                        .collect();
                    let index = window_index(&shell, w, platform);
                    assert_eq!(made, [&Call::Replace(w, index)]);
                    let marker = id_in(&shell, w, platform, &pick("test.marker"));
                    assert!(calls.contains(&Call::Checked(w, marker, true)), "{calls:?}");
                }
                _ => assert_eq!(calls, [Call::Install(w)]),
            }

            // Hand's event while Hand is current: the system flipped its check; it is set again.
            shell.run(w, pick(HAND));
            native.update(
                w,
                &model(&shell, w, platform),
                shell.session().shortcuts(),
                &mut fake,
            );
            fake.take();
            let hand = id_in(&shell, w, platform, &pick(HAND));
            let (window, run) = native.resolve(&hand).expect("Hand's item");
            assert_eq!((window, &run), (w, &pick(HAND)));
            shell.run(window, run);
            native.update(
                w,
                &model(&shell, w, platform),
                shell.session().shortcuts(),
                &mut fake,
            );
            assert!(
                fake.take().contains(&Call::Checked(w, hand, true)),
                "{platform:?}: Hand checked again"
            );
        }

        // Windows, two windows: an event from the second window's bar runs in the second.
        let (mut shell, w1) = shell(&file);
        let w2 = shell.open_window();
        shell.open_path(w2, file.path(), OpenFrom::CommandLine);
        shell.settle();
        let mut native = Native::new(Platform::Windows);
        let mut fake = Fake::default();
        for w in [w1, w2] {
            native.update(
                w,
                &model(&shell, w, Platform::Windows),
                shell.session().shortcuts(),
                &mut fake,
            );
        }
        assert_eq!(fake.take(), [Call::Install(w1), Call::Install(w2)]);
        // A text field gets the focus and loses it: the four lines of the Edit menu lit and dimmed in
        // place, for a menu made again moves the titles right of it.
        for on in [true, false] {
            let mut menus = model(&shell, w1, Platform::Windows);
            let edit = menus.iter().position(|menu| menu.id == MenuId::Edit);
            crate::menu::light(&mut menus, on.then_some([true; 2]));
            native.update(w1, &menus, shell.session().shortcuts(), &mut fake);
            let edit = edit.expect("the Edit menu");
            let lit = [0, 1, 2, 4].map(|line| Call::Enabled(w1, vec![edit, line], on));
            assert_eq!(fake.take(), lit);
        }
        let id = id_in(&shell, w2, Platform::Windows, &toolbar);
        assert_eq!(native.resolve(&id), Some((w2, toolbar.clone())));
        native.close(w2, &mut fake);
        assert_eq!(fake.take(), [Call::Remove(w2)]);
        assert_eq!(native.resolve(&id), None);

        // macOS: focus moved to the second window: every check and title set from its model,
        // and an event runs there.
        shell.run(w2, toolbar.clone());
        let mut native = Native::new(Platform::MacOs);
        native.update(
            w1,
            &model(&shell, w1, Platform::MacOs),
            shell.session().shortcuts(),
            &mut fake,
        );
        assert_eq!(fake.take(), [Call::Install(w1)]);
        native.update(
            w2,
            &model(&shell, w2, Platform::MacOs),
            shell.session().shortcuts(),
            &mut fake,
        );
        let calls = fake.take();
        let menus = model(&shell, w2, Platform::MacOs);
        let native_tree = tree(w2, &menus, shell.session().shortcuts(), Platform::MacOs);
        let mut expected_checks = 0;
        let mut expected_texts = 0;
        for (_, node) in all_pairs(&menus, &native_tree) {
            if let Node::Item { id, checked, .. } = node {
                expected_texts += 1;
                assert!(calls.contains(&Call::Text(w2, id.clone(), node.text())));
                if let Some(checked) = checked {
                    expected_checks += 1;
                    assert!(calls.contains(&Call::Checked(w2, id.clone(), *checked)));
                }
            }
        }
        assert_eq!(calls.len(), expected_checks + expected_texts, "{calls:?}");
        let toolbar_id = id_in(&shell, w2, Platform::MacOs, &toolbar);
        assert!(calls.contains(&Call::Text(w2, toolbar_id.clone(), "Show Toolbar".into())));
        assert_eq!(native.resolve(&toolbar_id), Some((w2, toolbar.clone())));
        let link = Invocation {
            id: LINK.as_str().to_string(),
            settings: json!({ "window": w1.0, "on": true }),
        };
        let row = id_in(&shell, w2, Platform::MacOs, &link);
        assert_eq!(native.resolve(&row), Some((w2, link)), "the row of w1");
        let w3 = shell.open_window();
        shell.open_path(w3, file.path(), OpenFrom::CommandLine);
        shell.settle();
        native.update(
            w2,
            &model(&shell, w2, Platform::MacOs),
            shell.session().shortcuts(),
            &mut fake,
        );
        assert_eq!(native.resolve(&row), None, "a row from before w3 joined");

        // macOS: the window whose model the tree shows closes: the application's menu stays,
        // runs nothing until the focused window's model comes, then sets its checks and titles.
        fake.take();
        native.close(w2, &mut fake);
        assert_eq!(fake.take(), [], "no menu removed");
        assert_eq!(native.resolve(&toolbar_id), None);
        assert!(native.is_installed(w1));
        native.update(
            w1,
            &model(&shell, w1, Platform::MacOs),
            shell.session().shortcuts(),
            &mut fake,
        );
        let calls = fake.take();
        assert!(
            calls
                .iter()
                .all(|call| matches!(call, Call::Checked(..) | Call::Text(..))),
            "{calls:?}"
        );
        assert!(calls.contains(&Call::Text(w1, toolbar_id.clone(), "Hide Toolbar".into())));
        assert_eq!(native.resolve(&toolbar_id), Some((w1, toolbar)));
    }
}
