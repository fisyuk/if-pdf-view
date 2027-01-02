//! The menu of the toolbar, by a right press on it and by the menu key at a button of it: that
//! button taken off, the tab Toolbar in Settings and the toolbar hidden.

use ifpdf_view_commands::{
    Hold, Invocation, MenuEntry, TOOLBAR_CUSTOMIZE, TOOLBAR_REMOVE, Text, TextKey, WINDOW_TOOLBAR,
    WindowId,
};
use serde_json::json;

use crate::shell::Shell;

/// The rows of the menu over the button `of` of the toolbar of `window`, or beside the buttons. What the
/// program fixed cannot be taken off.
pub(crate) fn entries(shell: &Shell, window: WindowId, of: Option<&str>) -> Vec<MenuEntry> {
    let entry = |label, id: ifpdf_view_commands::CommandId, settings| MenuEntry::Run {
        label,
        run: Invocation {
            id: id.as_str().to_string(),
            settings,
        },
        checked: None,
        swatch: None,
    };
    let row = of.and_then(|id| shell.session().toolbar_row(window, id));
    let remove = row.filter(|row| row.hold != Hold::Fixed).map(|row| {
        let title = crate::content::text(shell.registrar().text_tables(), &row.title);
        // The ellipsis says what a press of the button does.
        let button = title.trim_end_matches('…').to_string();
        let label = Text::Message {
            key: TextKey::message("toolbar-button-remove"),
            args: vec![("button", button)],
        };
        entry(label, TOOLBAR_REMOVE, json!({ "row": row.key }))
    });
    let customize = Text::Key(TextKey::command_title(TOOLBAR_CUSTOMIZE));
    let hide = Text::Key(TextKey::message("menu-hide-toolbar"));
    let others = [
        entry(customize, TOOLBAR_CUSTOMIZE, json!({})),
        entry(hide, WINDOW_TOOLBAR, json!({ "shown": false })),
    ];
    remove.into_iter().chain(others).collect()
}

#[cfg(test)]
#[path = "toolbar_menu_tests.rs"]
mod tests;
