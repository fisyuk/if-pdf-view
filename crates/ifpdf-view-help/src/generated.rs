//! The pages made whole from the registry: Keyboard Shortcuts and All
//! Commands, with the keys in effect.

use ifpdf_view_commands::{
    ByMenu, HELP_COPY, HELP_SELECT_ALL, HelpTextStep, Key, MenuId, Platform, RowId, Spec, TextKey,
    by_menu,
};

use crate::page::Block;
use crate::render::{command_title, menu_path, menu_title};
use crate::{Context, Help, Span};

/// The commands offered ([`Offer::lists`](ifpdf_view_commands::Offer::lists)) by the menus of a
/// system, as the program shows them, or with none by those the commands declare: the site shows
/// one page for all systems.
fn commands<'a>(cx: &Context<'a>, menus: Option<Platform>) -> ByMenu<'a> {
    by_menu(cx.registrar.registry(), |id| cx.offer.lists(id), menus)
}

/// The rows of the page Keyboard Shortcuts for what `of` picks: the name and the keys in effect.
fn keyed(cx: &Context<'_>, of: impl Fn(&RowId) -> bool) -> Vec<Vec<Vec<Span>>> {
    let texts = cx.registrar.text_tables();
    (cx.keys.rows().iter())
        .filter(|row| of(&row.id))
        .filter_map(|row| {
            let name = row.id.name(texts, &cx.language, cx.platform, cx.app);
            let keys = cx.keys.chord_text(row.keys?, cx.platform);
            Some(vec![cell(name), key_cell(keys)])
        })
        .collect()
}

/// Whether a row is one of the command of `spec`.
fn is_of(row: &RowId, spec: &Spec) -> bool {
    matches!(row, RowId::Command { command, .. } if command == spec.id.as_str())
}

fn cell(text: String) -> Vec<Span> {
    vec![Span::plain(text)]
}

fn key_cell(text: String) -> Vec<Span> {
    vec![Span::key(text)]
}

/// The arrows while the deeper zoom shows the point: no command's chords, so the
/// registry knows nothing of them.
fn point_keys(cx: &Context<'_>) -> Block<Span> {
    let mut arrows = Vec::new();
    for key in [Key::Left, Key::Right, Key::Up, Key::Down] {
        if !arrows.is_empty() {
            arrows.push(Span::plain(" "));
        }
        arrows.push(Span::key(cx.keys.key_text(key, cx.platform)));
    }
    Block::Table {
        heads: vec![
            cell(cx.message("help-column-description")),
            cell(cx.message("help-column-key")),
        ],
        rows: vec![vec![cell(cx.message("help-keys-point")), arrows]],
    }
}

/// Keyboard Shortcuts: every row that has keys, by menu, in the menu's order, a command's further
/// keys after its first; the tools, quality control tools among them, apart, as a table of their
/// own at the head of the Tools menu, where the menus place them, and the deeper zoom's arrows
/// after it, whatever keys the tools have; last the keys of the Help window.
pub(crate) fn keyboard_shortcuts(cx: &Context<'_>, by: Option<Platform>) -> Vec<Block<Span>> {
    let table = |first: &str, rows: Vec<Vec<Vec<Span>>>| {
        let heads = vec![cell(cx.message(first)), cell(cx.message("help-column-key"))];
        (!rows.is_empty()).then_some(Block::Table { heads, rows })
    };
    let (mut menus, other) = commands(cx, by);
    if !menus.iter().any(|(menu, _)| *menu == MenuId::Tools) {
        menus.push((MenuId::Tools, Vec::new()));
    }
    let mut out = Vec::new();
    let section = |title: String, tables: Vec<Block<Span>>, out: &mut Vec<Block<Span>>| {
        if !tables.is_empty() {
            out.push(Block::Heading(cell(title)));
            out.extend(tables);
        }
    };
    for (menu, specs) in menus {
        let rows: Vec<_> = (specs.iter())
            .flat_map(|spec| keyed(cx, |row| is_of(row, spec)))
            .collect();
        let mut tables = Vec::new();
        if menu == MenuId::Tools {
            let tools = keyed(cx, |row| !matches!(row, RowId::Command { .. }));
            tables.extend(table("help-column-tool", tools));
            tables.push(point_keys(cx));
        }
        tables.extend(table("help-column-command", rows));
        section(menu_title(cx, menu), tables, &mut out);
    }
    let rows: Vec<_> = (other.iter())
        .flat_map(|spec| keyed(cx, |row| is_of(row, spec)))
        .collect();
    let tables = Vec::from_iter(table("help-column-command", rows));
    section(cx.message("help-other"), tables, &mut out);
    out.push(Block::Heading(cell(cx.message("help-keys-help"))));
    out.push(help_keys(cx));
    out
}

/// The keys of the help's text, its size and its selection, which work in the Help window alone.
fn help_keys(cx: &Context<'_>) -> Block<Span> {
    let row = |name: &str, chord| {
        let key = cx.keys.chord_text(chord, cx.platform);
        vec![cell(cx.message(name)), key_cell(key)]
    };
    let steps = HelpTextStep::ALL.into_iter().filter_map(|step| {
        let name = match step {
            HelpTextStep::Larger => "help-text-larger",
            HelpTextStep::Smaller => "help-text-smaller",
            HelpTextStep::Usual => "help-text-usual",
        };
        Some(row(name, *step.chords().first()?))
    });
    let selection = [
        row("help-select-all", HELP_SELECT_ALL),
        row("help-copy", HELP_COPY),
    ];
    Block::Table {
        heads: vec![
            cell(cx.message("help-column-description")),
            cell(cx.message("help-column-key")),
        ],
        rows: steps.chain(selection).collect(),
    }
}

/// All Commands: every command offered once, with title, description, menu path and hot key, by menu;
/// those without a menu last, under "Other". A covered command links its page.
pub(crate) fn all_commands(
    help: &Help,
    cx: &Context<'_>,
    by: Option<Platform>,
) -> Vec<Block<Span>> {
    let heads = [
        "help-column-command",
        "help-column-description",
        "help-column-menu",
        "help-column-key",
    ]
    .map(|id| cell(cx.message(id)))
    .to_vec();
    let row = |spec: &Spec| {
        let id = spec.id.as_str();
        let title = command_title(cx, id);
        let title = match help.covering(&format!("cmd:{id}"), cx.offer) {
            Some(page) => Span::link(title, page),
            None => Span::plain(title),
        };
        let description = cx
            .registrar
            .text_tables()
            .get(&cx.language, &TextKey::command_description(spec.id), &[])
            .unwrap_or_default();
        let path = menu_path(cx, id).map(|p| p.join(" › ")).unwrap_or_default();
        let mut keys = Vec::new();
        for row in cx.keys.rows().iter().filter(|row| is_of(&row.id, spec)) {
            if let Some(chord) = row.keys {
                if !keys.is_empty() {
                    keys.push(Span::plain(" "));
                }
                keys.push(Span::key(cx.keys.chord_text(chord, cx.platform)));
            }
        }
        if keys.is_empty() {
            keys = key_cell(String::new());
        }
        vec![vec![title], cell(description), cell(path), keys]
    };
    let (menus, other) = commands(cx, by);
    let mut out = Vec::new();
    let sections = menus
        .into_iter()
        .map(|(menu, specs)| (menu_title(cx, menu), specs))
        .chain((!other.is_empty()).then(|| (cx.message("help-other"), other)));
    for (title, specs) in sections {
        out.push(Block::Heading(cell(title)));
        out.push(Block::Table {
            heads: heads.clone(),
            rows: specs.into_iter().map(row).collect(),
        });
    }
    out
}
