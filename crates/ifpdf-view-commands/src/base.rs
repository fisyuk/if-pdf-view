//! What a program has of View's own commands when it shows no document: those of the application, its
//! windows, its panels' places, the report of a problem, the log and the recent files.
//!

use crate::arrangement::{
    ARRANGEMENT_RESET, DRAWER_SHOWN, PANEL_SHOW, SECTION_FOLD, SECTION_FULL, SECTION_MOVE,
    WINDOW_DRAWER, WINDOW_SECTION, WINDOW_SIDE, WINDOW_TOOLBAR, WINDOW_WIDTH,
};
use crate::builtin::{
    ABOUT, BUILT_IN_IDS, CLOSE_WINDOW, ENGLISH_TEXTS, HELP_LICENSES, MINIMIZE, QUIT, RUSSIAN_TEXTS,
    WINDOW_FRONT,
};
use crate::problem::{
    HELP_REPORT, REPORT_EDIT, REPORT_PASTE, REPORT_PICTURE, REPORT_RETAKE, REPORT_SAVE,
    REPORT_SEND, REPORT_STOP,
};
use crate::session::key_sets::{
    KEYS_BACK, KEYS_DELETE, KEYS_DUPLICATE, KEYS_EXPORT, KEYS_GIVE, KEYS_IMPORT, KEYS_RENAME,
    KEYS_SET,
};
use crate::session::settings::{APP_LANGUAGE, APP_SETTINGS};
use crate::session::toolbar::own::{
    TOOLBAR_CUSTOMIZE, TOOLBAR_PLACE, TOOLBAR_REMOVE, TOOLBAR_RESTORE,
};
use crate::timing::{LOG_KEEP, LOG_SAVE, LOG_WINDOW};
use crate::viewing::RECENT_CLEAR;
use crate::{CommandId, Error, Extension, Language, Registrar};

/// The commands of [`Base`], all a program has before its own extensions. Not among them, each for a
/// reason:
/// - `log.report`: its two items save a report with the window's PDF and without, and there is none;
///   `help.report` and `log.save` serve;
/// - the pages of View's help, `help.show` and the others: they tell of View;
/// - the switch of extensions, `app.extension`: with it a person would empty the window;
/// - `window.new`, while a program has one window;
/// - `view.draw.stop`, whose words are of a drawing: a program stops its work by a command of its own.
pub const BASE: &[CommandId] = &[
    QUIT,
    APP_SETTINGS,
    APP_LANGUAGE,
    KEYS_SET,
    KEYS_DUPLICATE,
    KEYS_RENAME,
    KEYS_DELETE,
    KEYS_GIVE,
    KEYS_BACK,
    KEYS_EXPORT,
    KEYS_IMPORT,
    MINIMIZE,
    CLOSE_WINDOW,
    WINDOW_FRONT,
    WINDOW_TOOLBAR,
    TOOLBAR_PLACE,
    TOOLBAR_REMOVE,
    TOOLBAR_RESTORE,
    TOOLBAR_CUSTOMIZE,
    WINDOW_SIDE,
    WINDOW_DRAWER,
    DRAWER_SHOWN,
    WINDOW_SECTION,
    SECTION_FOLD,
    SECTION_FULL,
    SECTION_MOVE,
    WINDOW_WIDTH,
    ARRANGEMENT_RESET,
    PANEL_SHOW,
    ABOUT,
    HELP_LICENSES,
    HELP_REPORT,
    REPORT_EDIT,
    REPORT_RETAKE,
    REPORT_PICTURE,
    REPORT_PASTE,
    REPORT_SAVE,
    REPORT_SEND,
    REPORT_STOP,
    LOG_WINDOW,
    LOG_SAVE,
    LOG_KEEP,
    RECENT_CLEAR,
];

/// View's own extension for a program that shows no document: of [`crate::ViewExtension`] the texts
/// and the commands of [`BASE`], by the same functions and in the same order, with no tool, no quality
/// control tool, no panel and none of the built-in extensions. A command left out does not exist, and
/// its chord is free.
pub struct Base;

impl Extension for Base {
    /// That of View's own: a program has one of the two.
    fn name(&self) -> &'static str {
        crate::ViewExtension.name()
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.leave_out(BUILT_IN_IDS.as_slice());
        r.texts(Language::ENGLISH, ENGLISH_TEXTS)?;
        r.texts(Language::RUSSIAN, RUSSIAN_TEXTS)?;
        r.only(BASE, |r| {
            crate::builtin::application(r)?;
            crate::session::settings::register(r)?;
            crate::arrangement::register(r)?;
            crate::problem::register(r)?;
            crate::panels::register_log(r)?;
            crate::viewing::register_recent(r)
        })
    }
}

#[cfg(test)]
#[path = "base_tests.rs"]
mod tests;
