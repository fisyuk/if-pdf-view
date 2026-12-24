//! References rendered against the registry, the texts and the system's keys:
//! a reference shows the current name, so a renamed command or a
//! changed key never leaves the help behind.

use ifpdf_view_commands::{
    ABOUT, APP_SETTINGS, MenuId, Platform, QUIT, Spec, TextKey, WINDOW_SIDE, WINDOW_TOOLBAR,
    chord_text, key_text,
};

use crate::page::{Block, Inline, Reference};
use crate::{Context, Help, Span};

/// The menus in the order of the menu bar.
pub(crate) const MENUS: [MenuId; 8] = [
    MenuId::Application,
    MenuId::File,
    MenuId::Edit,
    MenuId::View,
    MenuId::Document,
    MenuId::Tools,
    MenuId::Window,
    MenuId::Help,
];

/// Where a command stands in the menus of `platform`: the menu, the group and the order, as the
/// menu model of the Window crate places it (`crates/ifpdf-view/src/menu.rs`, `model`). Off
/// macOS the Application menu's first group ends the Help menu and its other groups end the File
/// menu; Settings stands in Edit there.
pub(crate) fn place(cx: &Context<'_>, spec: &Spec) -> Option<(MenuId, u16, u16)> {
    let at = spec.menu?;
    let mac = cx.platform == Platform::MacOs;
    if spec.id == APP_SETTINGS {
        return Some(if mac {
            (MenuId::Application, 0, u16::MAX)
        } else {
            (MenuId::Edit, 0, 0)
        });
    }
    if mac && (spec.id == WINDOW_TOOLBAR || spec.id == WINDOW_SIDE) {
        return Some((MenuId::View, u16::MAX, at.order));
    }
    if !mac && at.menu == MenuId::Application {
        let first = cx
            .registrar
            .registry()
            .specs()
            .filter(|s| s.id != APP_SETTINGS)
            .filter_map(|s| s.menu)
            .filter(|p| p.menu == MenuId::Application)
            .map(|p| p.group)
            .min();
        return Some(if Some(at.group) == first {
            (MenuId::Help, u16::MAX, at.order)
        } else {
            (MenuId::File, u16::MAX - 1, at.order)
        });
    }
    Some((at.menu, at.group, at.order))
}

/// The title of a menu.
pub(crate) fn menu_title(cx: &Context<'_>, menu: MenuId) -> String {
    match menu {
        MenuId::Application => cx.app.to_string(),
        _ => cx
            .message(&format!("menu-{}", format!("{menu:?}").to_lowercase()))
            .replace('&', ""),
    }
}

/// The title of a command as its menu item shows it.
pub(crate) fn item_title(cx: &Context<'_>, spec: &Spec) -> String {
    let app = [("app", cx.app.to_string())];
    let title = match spec.id {
        id if id == ABOUT => cx.message_with("menu-about", &app),
        id if id == QUIT && cx.platform == Platform::MacOs => cx.message_with("menu-quit", &app),
        id if id == QUIT && cx.platform == Platform::Windows => cx.message_with("menu-exit", &app),
        id => command_title(cx, id.as_str()),
    };
    title.replace('&', "")
}

/// The title of a command.
pub(crate) fn command_title(cx: &Context<'_>, id: &str) -> String {
    cx.registrar
        .registry()
        .specs()
        .find(|s| s.id.as_str() == id)
        .and_then(|s| {
            cx.registrar
                .text_tables()
                .get(&cx.language, &TextKey::command_title(s.id), &[])
        })
        .unwrap_or_else(|| id.to_string())
}

/// The menu path of a command on the context's system, the menu first; `None`: no menu place.
pub fn menu_path(cx: &Context<'_>, id: &str) -> Option<Vec<String>> {
    let spec = cx
        .registrar
        .registry()
        .specs()
        .find(|s| s.id.as_str() == id)?;
    let (menu, _, _) = place(cx, spec)?;
    Some(vec![menu_title(cx, menu), item_title(cx, spec)])
}

/// A message's text, or a problem.
fn named(cx: &Context<'_>, key: TextKey, what: &str, problems: &mut Vec<String>) -> String {
    match cx.registrar.text_tables().get(&cx.language, &key, &[]) {
        Some(text) => text,
        None => {
            problems.push(format!("{what}: no message `{}`", key.id));
            key.id
        }
    }
}

/// One reference as shown, a hot key as a run of its own; a name that does not resolve is a
/// problem naming it, and shows as written.
fn reference(
    help: &Help,
    cx: &Context<'_>,
    reference: &Reference,
    problems: &mut Vec<String>,
) -> Vec<Span> {
    let registrar = cx.registrar;
    let unknown = |what: &str, problems: &mut Vec<String>, kind: &str, id: &str| {
        problems.push(format!("`{{{kind}:{id}}}`: no {what} `{id}`"));
        vec![Span::plain(format!("{{{kind}:{id}}}"))]
    };
    let one = match reference {
        Reference::Cmd(id) => {
            let Some(spec) = registrar.registry().specs().find(|s| s.id.as_str() == id) else {
                return unknown("command", problems, "cmd", id);
            };
            let title = named(
                cx,
                TextKey::command_title(spec.id),
                &format!("`{{cmd:{id}}}`"),
                problems,
            );
            if let Some(chord) = spec.chord {
                return vec![
                    Span::plain(format!("{title} (")),
                    Span::key(chord_text(chord, cx.platform)),
                    Span::plain(")"),
                ];
            }
            Span::plain(title)
        }
        Reference::Menu(id) => {
            if !registrar.registry().specs().any(|s| s.id.as_str() == id) {
                return unknown("command", problems, "menu", id);
            }
            match menu_path(cx, id) {
                Some(path) => Span::plain(path.join(" › ")),
                None => {
                    problems.push(format!("`{{menu:{id}}}`: the command has no menu place"));
                    Span::plain(format!("{{menu:{id}}}"))
                }
            }
        }
        Reference::Tool(id) => {
            if !registrar.tools().any(|(_, tool)| tool.id == id) {
                return unknown("tool", problems, "tool", id);
            }
            Span::plain(named(cx, TextKey::tool_title(id), "a tool", problems))
        }
        Reference::Panel(id) => {
            if !registrar.panels().any(|(_, panel)| panel.spec().id == id) {
                return unknown("panel", problems, "panel", id);
            }
            Span::plain(named(cx, TextKey::panel_title(id), "a panel", problems))
        }
        Reference::Check(id) => {
            if !registrar.checks().any(|(_, check)| check.spec().id == id) {
                return unknown("Quality Control check", problems, "check", id);
            }
            Span::plain(named(cx, TextKey::check_title(id), "a check", problems))
        }
        Reference::Key(key) => Span::key(key_text(*key, cx.platform)),
        Reference::Page(id) => {
            if !help.has_page(id) {
                return unknown("page", problems, "page", id);
            }
            Span::link(help.title(id, cx), id.clone())
        }
    };
    vec![one]
}

/// Inline runs as shown.
pub(crate) fn runs(
    help: &Help,
    cx: &Context<'_>,
    runs: &[Inline],
    problems: &mut Vec<String>,
) -> Vec<Span> {
    runs.iter()
        .flat_map(|run| {
            let (spans, bold) = match run {
                Inline::Text { text, bold } => (vec![Span::plain(text.clone())], *bold),
                Inline::Ref { reference: r, bold } => (reference(help, cx, r, problems), *bold),
            };
            (spans.into_iter()).map(move |span| Span { bold, ..span })
        })
        .collect()
}

/// A block as shown.
pub(crate) fn block(
    help: &Help,
    cx: &Context<'_>,
    block: &Block<Inline>,
    problems: &mut Vec<String>,
) -> Block<Span> {
    let mut r = |list: &Vec<Inline>| runs(help, cx, list, problems);
    match block {
        Block::Heading(list) => Block::Heading(r(list)),
        Block::Paragraph(list) => Block::Paragraph(r(list)),
        Block::Note(list) => Block::Note(r(list)),
        Block::List { ordered, items } => Block::List {
            ordered: *ordered,
            items: items.iter().map(&mut r).collect(),
        },
        Block::Table { heads, rows } => Block::Table {
            heads: heads.iter().map(&mut r).collect(),
            rows: rows
                .iter()
                .map(|row| row.iter().map(&mut r).collect())
                .collect(),
        },
        Block::Picture(id) => Block::Picture(id.clone()),
    }
}
