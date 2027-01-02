//! A setting of a program as data, apart from the command that sets it and from how it is drawn; and the
//! two settings every program has.

use serde_json::{Value, json};

use crate::content::{Content, PickOption, SettingNote, Text};
use crate::kept::Kept;
use crate::texts::TextKey;
use crate::{APP_LANGUAGE, CommandId, Invocation, LOG_KEEP, LanguageChoice};

/// A setting as data, apart from how it is drawn ([`Setting::row`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    /// The command it belongs to: it stands where this one is registered.
    pub command: CommandId,
    pub label: Text,
    pub note: Option<SettingNote>,
    pub by: SetBy,
}

/// What a [`Setting`] is set by.
#[derive(Clone, Debug, PartialEq)]
pub enum SetBy {
    /// One of several.
    OneOf {
        /// Each its text and what it runs.
        options: Vec<(Text, Invocation)>,
        /// The place of the one in effect.
        chosen: Option<usize>,
        /// Drawn as a list, which has the first in effect where none is; else as buttons.
        list: bool,
    },
    Checkbox {
        text: Text,
        on: bool,
        /// What a click runs.
        run: Invocation,
    },
    /// A number typed in.
    Number {
        value: Value,
        /// What it runs, with the number typed under `key` of its settings.
        run: Invocation,
        key: String,
    },
    /// A button.
    Act { text: Text, run: Invocation },
    /// Words alone: nothing is set here.
    Words(Text),
}

impl Setting {
    /// The setting of `command` named by the message `label`; an empty one: no name.
    fn new(command: CommandId, label: &str, by: SetBy) -> Setting {
        let label = match label {
            "" => Text::Plain(String::new()),
            id => message(id),
        };
        Setting {
            command,
            label,
            note: None,
            by,
        }
    }

    /// One of `options`, each its text and its invocation, `chosen` by its place; buttons.
    pub fn one_of(
        command: CommandId,
        label: &str,
        options: Vec<(Text, Invocation)>,
        chosen: Option<usize>,
    ) -> Setting {
        let by = SetBy::OneOf {
            options,
            chosen,
            list: false,
        };
        Setting::new(command, label, by)
    }

    /// [`Setting::one_of`], from a list.
    pub fn from_list(
        command: CommandId,
        label: &str,
        options: Vec<(Text, Invocation)>,
        chosen: Option<usize>,
    ) -> Setting {
        let by = SetBy::OneOf {
            options,
            chosen,
            list: true,
        };
        Setting::new(command, label, by)
    }

    /// The two buttons of `label`, whose texts are `label-on` and `label-off`: what `command` sets by
    /// `on`.
    pub fn on_or_off(command: CommandId, label: &str, on: bool) -> Setting {
        let options = [true, false].map(|on| {
            let name = if on { "on" } else { "off" };
            let text = message(&format!("{label}-{name}"));
            (text, run(command, json!({ "on": on })))
        });
        Setting::one_of(command, label, options.to_vec(), Some(usize::from(!on)))
    }

    /// A checkbox named by the title of `command`, which sets it by `on`.
    pub fn checkbox(command: CommandId, label: &str, on: bool) -> Setting {
        let by = SetBy::Checkbox {
            text: Text::Key(TextKey::command_title(command)),
            on,
            run: run(command, json!({ "on": !on })),
        };
        Setting::new(command, label, by)
    }

    /// A number typed in, put under `key` of the settings of `run`.
    pub fn number(
        command: CommandId,
        label: &str,
        value: Value,
        run: Invocation,
        key: &str,
    ) -> Setting {
        let key = key.to_string();
        Setting::new(command, label, SetBy::Number { value, run, key })
    }

    /// A button with the message `text`, and no name beside it.
    pub fn act(command: CommandId, text: &str, run: Invocation) -> Setting {
        let text = message(text);
        Setting::new(command, "", SetBy::Act { text, run })
    }

    /// `words` in the place of a control.
    pub fn words(command: CommandId, label: &str, words: Text) -> Setting {
        Setting::new(command, label, SetBy::Words(words))
    }

    /// The message `id` explains it, under its icon.
    pub fn about(mut self, id: &str) -> Setting {
        self.note = Some(SettingNote::About(message(id)));
        self
    }

    /// Its row in the form.
    pub fn row(self) -> Content {
        let label = self.label.clone();
        let control = match self.by {
            SetBy::OneOf {
                options,
                chosen,
                list: false,
            } => Content::Choice {
                label,
                options,
                chosen,
            },
            SetBy::OneOf {
                options,
                chosen,
                list: true,
            } => {
                let option = |(name, run)| PickOption {
                    name,
                    note: Text::Plain(String::new()),
                    enabled: true,
                    run,
                };
                Content::Pick {
                    label,
                    options: options.into_iter().map(option).collect(),
                    chosen: chosen.unwrap_or(0),
                }
            }
            SetBy::Checkbox { text, on, run } => Content::Toggle {
                label: text,
                on,
                run,
                enabled: true,
                hint: None,
            },
            SetBy::Number { value, run, key } => Content::Field {
                label: Text::Plain(String::new()),
                value,
                run,
                key,
            },
            SetBy::Act { text, run } => Content::Button {
                label: text,
                run,
                enabled: true,
                tip: None,
            },
            SetBy::Words(words) => Content::Label(words),
        };
        Content::Setting {
            label: self.label,
            control: Box::new(control),
            note: self.note,
        }
    }
}

fn message(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

fn run(id: CommandId, settings: Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

/// The interface's language.
pub fn language_setting(kept: &Kept) -> Setting {
    let languages = LanguageChoice::ALL.map(|choice| {
        let run = run(APP_LANGUAGE, json!({ "language": choice.tag() }));
        (Text::Plain(choice.own_name().to_string()), run)
    });
    let chosen = (LanguageChoice::ALL.iter()).position(|choice| choice.tag() == kept.language);
    Setting::one_of(
        APP_LANGUAGE,
        "settings-language",
        languages.to_vec(),
        chosen,
    )
}

/// Keep Timing Logs of Files.
pub fn log_setting(kept: &Kept) -> Setting {
    Setting::checkbox(LOG_KEEP, "settings-log", kept.keep_logs)
}
