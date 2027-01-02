//! The toolbar by a list, a program's or a person's: of the entries the window has, those the list
//! names, in its order.

use ifpdf_view_commands::{
    CHECK_PICK, Invocation, TOOL_PICK, ToolbarIcon, ToolbarList, ToolbarPlace, WindowId,
};
use serde_json::json;

use crate::shell::{Shell, ToolbarEntry, ToolbarItem};

type Placed = (ToolbarPlace, ToolbarEntry);

/// The entries of `given` that `list` names, and of each space how many of them stand before it. Each
/// stands once, by the first name it has; a name that is not there is passed by. A new group begins
/// where a divider stands between two that are there with no space between them. After the last space
/// nothing yields to what stands before it.
pub(crate) fn laid(list: &[String], mut given: Vec<Placed>) -> (Vec<Placed>, Vec<usize>) {
    let last = list.iter().rposition(|id| id == ToolbarList::SPACE);
    let (mut laid, mut spaces) = (Vec::<Placed>::new(), Vec::new());
    let (mut group, mut divided) = (0u16, false);
    for (at, id) in list.iter().enumerate() {
        match id.as_str() {
            ToolbarList::DIVIDER => divided = true,
            ToolbarList::SPACE => {
                spaces.push(laid.len());
                (group, divided) = (0, false);
            }
            id => {
                let named = take(id, &mut given);
                if named.is_empty() {
                    continue;
                }
                let first = spaces.last().copied().unwrap_or(0) == laid.len();
                group = group.saturating_add(u16::from(divided && !first));
                divided = false;
                laid.extend(named.into_iter().map(|(place, entry)| {
                    let right = last.is_some_and(|last| at > last);
                    let yields = if right { 0 } else { place.yields };
                    (ToolbarPlace::new(group, 0).yields(yields), entry)
                }));
            }
        }
    }
    (laid, spaces)
}

/// The buttons of what `list` names and no place on the usual toolbar declares: of commands with an icon
/// for a person's toolbar, of tools and of quality control tools. `tooltip` is the tooltip of a title
/// with the hot key.
pub(crate) fn undeclared(
    shell: &Shell,
    window: WindowId,
    list: &[String],
    tooltip: &dyn Fn(&str, Option<ifpdf_view_commands::Chord>) -> String,
) -> Vec<Placed> {
    use ifpdf_view_commands::TextKey;
    let (session, registrar) = (shell.session(), shell.registrar());
    let keys = session.shortcuts();
    let item = |icon| {
        let run = |id: &str, settings| Invocation {
            id: id.to_string(),
            settings,
        };
        let (icon, title, chord, run, twice, current, enabled) = match icon {
            ToolbarIcon::Command(command, icon) => {
                let id = command.as_str();
                let registry = registrar.registry();
                (
                    icon,
                    TextKey::command_title(command),
                    keys.of_command(id),
                    run(id, json!({})),
                    None,
                    registry.checked(id, session, window) == Some(true),
                    session.command_available(window, id),
                )
            }
            ToolbarIcon::Tool(id, icon) => (
                icon,
                TextKey::tool_title(id),
                keys.of_tool(id),
                run(TOOL_PICK.as_str(), json!({ "id": id })),
                registrar.tool_twice(id).cloned(),
                session.tool(window) == Some(id),
                session.tool_available(window, id),
            ),
            // As the palette's icon runs it.
            ToolbarIcon::Check(id, icon) => {
                let on = session
                    .check(window)
                    .is_some_and(|check| check.spec().id == id);
                (
                    icon,
                    TextKey::check_menu(id),
                    keys.of_check(id),
                    run(CHECK_PICK.as_str(), json!({ "id": id, "on": !on })),
                    None,
                    on,
                    !session.gray(id),
                )
            }
        };
        let title = shell.said(&title);
        ToolbarItem {
            icon,
            tooltip: tooltip(&title, chord),
            title,
            run,
            twice,
            current,
            enabled,
            word: None,
            switch: None,
            rank: 0,
        }
    };
    let icons = list.iter().filter_map(|id| session.toolbar_icon(id));
    icons
        .map(|icon| (ToolbarPlace::new(0, 0), ToolbarEntry::Button(item(icon))))
        .collect()
}

/// The name a list has for the button that runs `run`, and whether it is a tool's or a quality control
/// tool's: their command says only that it picks one.
pub(crate) fn named_by(run: &Invocation) -> Option<(&str, bool)> {
    match [TOOL_PICK, CHECK_PICK].map(|id| id.as_str() == run.id) {
        [false, false] => Some((run.id.as_str(), false)),
        _ => Some((run.settings.get("id")?.as_str()?, true)),
    }
}

/// What `id` names, taken out of `given`: a button, a command's before a tool's, with all of its switch,
/// or a field, with the page's its count.
fn take(id: &str, given: &mut Vec<Placed>) -> Vec<Placed> {
    let button = |tool: bool| {
        move |(_, entry): &Placed| match entry {
            ToolbarEntry::Button(item) => named_by(&item.run) == Some((id, tool)),
            _ => false,
        }
    };
    let switch = |entry: &ToolbarEntry| match entry {
        ToolbarEntry::Button(item) => item.switch.as_ref().map(|switch| switch.of),
        _ => None,
    };
    let mut entries = given.iter();
    let at = (entries.position(button(false))).or_else(|| given.iter().position(button(true)));
    let of = (at.and_then(|at| given.get(at))).and_then(|(_, entry)| switch(entry));
    match (at, of) {
        (_, Some(of)) => {
            let fellows = given.extract_if(.., |(_, entry)| switch(entry) == Some(of));
            fellows.collect()
        }
        (Some(at), None) => vec![given.remove(at)],
        (None, None) => {
            let field = |entry: &ToolbarEntry| match entry {
                ToolbarEntry::Zoom => id == ToolbarList::ZOOM,
                ToolbarEntry::Page | ToolbarEntry::Count(_) => id == ToolbarList::PAGE,
                ToolbarEntry::Units(_) => id == ToolbarList::UNITS,
                ToolbarEntry::Name(_) | ToolbarEntry::Button(_) => false,
            };
            given.extract_if(.., |(_, entry)| field(entry)).collect()
        }
    }
}

#[cfg(test)]
#[path = "toolbar_list_tests.rs"]
pub(crate) mod tests;
