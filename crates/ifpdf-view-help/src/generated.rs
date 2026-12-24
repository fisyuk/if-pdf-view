//! The pages made whole from the registry: Keyboard Shortcuts and All
//! Commands. The `also` chords of a command are shown nowhere, as `Spec` says.

use ifpdf_view_commands::{
    HELP_COPY, HELP_SELECT_ALL, HelpTextStep, Key, MenuId, Spec, TextKey, chord_text, key_text,
};

use crate::page::Block;
use crate::render::{MENUS, command_title, item_title, menu_path, menu_title, place};
use crate::{Context, Help, Span};

/// By which menus a page groups the commands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Menus {
    /// Those of the context's system, as the program shows them.
    OfSystem,
    /// Those the commands declare, the same for all systems: the site shows one page for all.
    Declared,
}

/// A command placed in a menu: the sort key (menu, group, order, registry order), the menu, the
/// spec.
type Placed<'a> = ((usize, u16, u16, usize), MenuId, &'a Spec);

/// The commands offered ([`Offer::lists`](ifpdf_view_commands::Offer::lists)) with a menu place, by
/// menu, each menu's in its order; then those without, in the registry's order.
fn by_menu<'a>(cx: &Context<'a>, menus: Menus) -> (Vec<(MenuId, Vec<&'a Spec>)>, Vec<&'a Spec>) {
    let mut placed: Vec<Placed<'_>> = Vec::new();
    let mut other = Vec::new();
    let specs = (cx.registrar.registry().specs()).filter(|spec| cx.offer.lists(spec.id.as_str()));
    for (seq, spec) in specs.enumerate() {
        let at = match menus {
            Menus::OfSystem => place(cx, spec),
            Menus::Declared => spec.menu.map(|at| (at.menu, at.group, at.order)),
        };
        match at {
            Some((menu, group, order)) => {
                let at = MENUS.iter().position(|m| *m == menu).unwrap_or(MENUS.len());
                placed.push(((at, group, order, seq), menu, spec));
            }
            None => other.push(spec),
        }
    }
    placed.sort_by_key(|(key, _, _)| *key);
    let mut menus: Vec<(MenuId, Vec<&Spec>)> = Vec::new();
    for (_, menu, spec) in placed {
        match menus.last_mut() {
            Some((last, list)) if *last == menu => list.push(spec),
            _ => menus.push((menu, vec![spec])),
        }
    }
    (menus, other)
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
        arrows.push(Span::key(key_text(key, cx.platform)));
    }
    Block::Table {
        heads: vec![
            cell(cx.message("help-column-description")),
            cell(cx.message("help-column-key")),
        ],
        rows: vec![vec![cell(cx.message("help-keys-point")), arrows]],
    }
}

/// Keyboard Shortcuts: every command and tool offered with a shown chord, by menu, in the menu's
/// order; the tools apart, as a table of their own at the head of the Tools menu, where the
/// menus place them, and the deeper zoom's arrows after it; last the keys of the Help window.
pub(crate) fn keyboard_shortcuts(cx: &Context<'_>, by: Menus) -> Vec<Block<Span>> {
    let heads = |first: &str| vec![cell(cx.message(first)), cell(cx.message("help-column-key"))];
    let chord = |spec: &Spec| spec.chord.map(|c| chord_text(c, cx.platform));
    let (menus, other) = by_menu(cx, by);
    let mut out = Vec::new();
    let tools: Vec<Vec<Vec<Span>>> = cx
        .registrar
        .tools()
        .filter(|(_, tool)| cx.offer.lists(tool.id))
        .filter_map(|(_, tool)| {
            let key = chord_text(tool.chord?, cx.platform);
            let title = cx
                .registrar
                .text_tables()
                .get(&cx.language, &TextKey::tool_title(tool.id), &[])
                .unwrap_or_else(|| tool.id.to_string());
            Some(vec![cell(title), key_cell(key)])
        })
        .collect();
    let mut tools_shown = false;
    let section = |title: String, rows: Vec<Vec<Vec<Span>>>, out: &mut Vec<Block<Span>>| {
        if !rows.is_empty() {
            out.push(Block::Heading(cell(title)));
            out.push(Block::Table {
                heads: heads("help-column-command"),
                rows,
            });
        }
    };
    for (menu, specs) in menus {
        let rows: Vec<_> = specs
            .iter()
            .filter_map(|s| Some(vec![cell(item_title(cx, s)), key_cell(chord(s)?)]))
            .collect();
        if menu == MenuId::Tools && !tools.is_empty() {
            out.push(Block::Heading(cell(menu_title(cx, menu))));
            out.push(Block::Table {
                heads: heads("help-column-tool"),
                rows: tools.clone(),
            });
            out.push(point_keys(cx));
            tools_shown = true;
            if !rows.is_empty() {
                out.push(Block::Table {
                    heads: heads("help-column-command"),
                    rows,
                });
            }
            continue;
        }
        section(menu_title(cx, menu), rows, &mut out);
    }
    if !tools_shown && !tools.is_empty() {
        out.push(Block::Heading(cell(menu_title(cx, MenuId::Tools))));
        out.push(Block::Table {
            heads: heads("help-column-tool"),
            rows: tools,
        });
        out.push(point_keys(cx));
    }
    let rows: Vec<_> = other
        .iter()
        .filter_map(|s| {
            Some(vec![
                cell(command_title(cx, s.id.as_str())),
                key_cell(chord(s)?),
            ])
        })
        .collect();
    section(cx.message("help-other"), rows, &mut out);
    out.push(Block::Heading(cell(cx.message("help-keys-help"))));
    out.push(help_keys(cx));
    out
}

/// The keys of the help's text, its size and its selection, which work in the Help window alone.
fn help_keys(cx: &Context<'_>) -> Block<Span> {
    let row = |name: &str, chord| {
        let key = chord_text(chord, cx.platform);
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
pub(crate) fn all_commands(help: &Help, cx: &Context<'_>, by: Menus) -> Vec<Block<Span>> {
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
        let key = spec
            .chord
            .map(|c| chord_text(c, cx.platform))
            .unwrap_or_default();
        vec![vec![title], cell(description), cell(path), key_cell(key)]
    };
    let (menus, other) = by_menu(cx, by);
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
