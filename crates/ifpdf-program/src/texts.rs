//! Texts of the interface: Fluent messages, English and Russian first. A command's
//! texts are the message `command-<id, '.' replaced by '-'>`, its value the title and its
//! attribute `description` the description; an error's text is `error-<code, '.' replaced by
//! '-'>`. A message missing in a language falls back to English.

use std::borrow::Cow;
use std::collections::BTreeMap;

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use ifpdf_view_extension as wire;

use crate::{CommandId, Error};

/// The messages of the errors this crate raises, those of the menus and the keys, and those the builder
/// of declared content says by itself. Who adds the table of `ifpdf-view-commands` has them in it, and does not add these too.
pub const ENGLISH_TEXTS: &str = include_str!("../texts/en.ftl");
pub const RUSSIAN_TEXTS: &str = include_str!("../texts/ru.ftl");

/// A language tag (`en`, `ru`, `ja`); the languages after English and Russian are open.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Language(Cow<'static, str>);

impl Language {
    pub const ENGLISH: Language = Language(Cow::Borrowed("en"));
    pub const RUSSIAN: Language = Language(Cow::Borrowed("ru"));

    pub fn new(tag: impl Into<String>) -> Language {
        Language(Cow::Owned(tag.into()))
    }

    pub fn tag(&self) -> &str {
        &self.0
    }

    /// `text` with the numbers in it as the language writes them: every point between two digits
    /// a comma in Russian, nothing changed in English. Given its own answer it changes nothing.
    /// The texts' function `NUMBER` ([`Texts::add`]), and that of the numbers the widgets write.
    pub fn numbers(&self, text: &str) -> String {
        if *self != Language::RUSSIAN {
            return text.to_string();
        }
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let mut before = None;
        let mut chars = text.chars().peekable();
        let mut written = String::with_capacity(text.len());
        while let Some(c) = chars.next() {
            let sign = c == '.' && digit(before) && digit(chars.peek().copied());
            written.push(if sign { ',' } else { c });
            before = Some(c);
        }
        written
    }
}

/// A message of the texts and, if set, one of its attributes. A Fluent id holds no dot.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextKey {
    pub id: String,
    pub attribute: Option<&'static str>,
}

impl TextKey {
    pub fn message(id: impl Into<String>) -> TextKey {
        TextKey {
            id: id.into(),
            attribute: None,
        }
    }

    /// The title of a command.
    pub fn command_title(id: CommandId) -> TextKey {
        TextKey::message(format!("command-{}", id.as_str().replace('.', "-")))
    }

    /// The description of a command.
    pub fn command_description(id: CommandId) -> TextKey {
        TextKey {
            attribute: Some("description"),
            ..TextKey::command_title(id)
        }
    }

    /// The title of a panel.
    pub fn panel_title(id: &str) -> TextKey {
        TextKey::message(format!("panel-{}", id.replace('.', "-")))
    }

    /// The title of a tool.
    pub fn tool_title(id: &str) -> TextKey {
        TextKey::message(format!("tool-{}", id.replace('.', "-")))
    }

    /// The description of a tool.
    pub fn tool_description(id: &str) -> TextKey {
        TextKey {
            attribute: Some("description"),
            ..TextKey::tool_title(id)
        }
    }

    /// The name of a quality control tool.
    pub fn check_title(id: &str) -> TextKey {
        TextKey::message(format!("check-{}", id.replace('.', "-")))
    }

    /// The name of a quality control tool in the menu.
    pub fn check_menu(id: &str) -> TextKey {
        TextKey {
            attribute: Some("menu"),
            ..TextKey::check_title(id)
        }
    }

    /// The text of an error code.
    pub fn error(code: &str) -> TextKey {
        TextKey::message(format!("error-{}", code.replace('.', "-")))
    }
}

struct Table {
    bundle: FluentBundle<FluentResource>,
    /// Who brought each message id.
    sources: BTreeMap<String, String>,
}

/// The text tables of every language; safe to share between threads (asserted below).
#[derive(Default)]
pub struct Texts {
    tables: BTreeMap<String, Table>,
    /// The titles of the extensions, by their ids.
    titles: BTreeMap<String, TextKey>,
    /// The messages of the commands whose extension names one of their own
    /// ([`wire::CommandDecl::title`]), by the messages of their ids.
    commands: BTreeMap<String, String>,
    /// The program's name ([`Texts::name_program`]); `None`: no program gave one.
    app: Option<String>,
}

// `Texts` is shared by the windows and the jobs: the plain bundle's memoizer is neither `Send`
// nor `Sync`, the concurrent one is.
const _: fn() = || {
    fn shared<T: Send + Sync>() {}
    shared::<Texts>();
};

impl Texts {
    pub fn new() -> Texts {
        Texts::default()
    }

    /// Adds the Fluent table `ftl` of `language` brought by `source`; refuses a table that does
    /// not parse and a message id already present, naming both sources. A message writes an
    /// argument that is a number as `NUMBER($x)`: the argument has a point in every language, its
    /// text the language's sign ([`Language::numbers`]), its digits and zeros as they are.
    pub fn add(&mut self, source: &str, language: &Language, ftl: &str) -> Result<(), Error> {
        let tag = language.tag();
        let syntax = |reason: String| {
            Error::new("text.syntax")
                .arg("source", source)
                .arg("language", tag)
                .arg("reason", reason)
        };
        let resource = FluentResource::try_new(ftl.to_string())
            .map_err(|(_, errors)| syntax(format!("{errors:?}")))?;
        if !self.tables.contains_key(tag) {
            let locale = tag
                .parse()
                .map_err(|_| Error::new("text.language").arg("language", tag))?;
            let mut bundle = FluentBundle::new_concurrent(vec![locale]);
            bundle.set_use_isolating(false);
            let own = language.clone();
            bundle
                .add_function("NUMBER", move |values, _| match values.first() {
                    Some(FluentValue::String(text)) => own.numbers(text).into(),
                    Some(FluentValue::Number(number)) => own.numbers(&number.as_string()).into(),
                    Some(other) => other.clone(),
                    None => FluentValue::Error,
                })
                .map_err(|error| syntax(error.to_string()))?;
            let table = Table {
                bundle,
                sources: BTreeMap::new(),
            };
            self.tables.insert(tag.to_string(), table);
        }
        let Some(table) = self.tables.get_mut(tag) else {
            return Err(Error::new("text.language").arg("language", tag));
        };
        let ids = message_ids(ftl);
        for id in &ids {
            if let Some(first) = table.sources.get(id) {
                return Err(Error::new("text.taken")
                    .arg("id", id)
                    .arg("language", tag)
                    .arg("first", first)
                    .arg("second", source));
            }
        }
        table
            .bundle
            .add_resource(resource)
            .map_err(|errors| syntax(format!("{errors:?}")))?;
        for id in ids {
            table.sources.insert(id, source.to_string());
        }
        Ok(())
    }

    /// The message is present in `language` itself, with no fallback.
    pub fn has(&self, language: &Language, key: &TextKey) -> bool {
        self.format(language.tag(), key, &[]).is_some()
    }

    /// The text of `key` in `language`, else in English; `None` if English lacks it too.
    pub fn get(
        &self,
        language: &Language,
        key: &TextKey,
        args: &[(&'static str, String)],
    ) -> Option<String> {
        let named = ["extension.off", "extension.stopped"].map(TextKey::error);
        let told = if named.contains(key) {
            Some(self.titled(language, args))
        } else if *key == TextKey::error("extension.unavailable") {
            Some(self.reasoned(language, args))
        } else {
            None
        };
        let args = told.as_deref().unwrap_or(args);
        self.format(language.tag(), key, args)
            .or_else(|| self.format(Language::ENGLISH.tag(), key, args))
    }

    /// Keeps the program's name: `app` of every message asked for without that argument.
    pub fn name_program(&mut self, name: &str) {
        self.app = Some(name.to_string());
    }

    /// Keeps the title of the extension `id`; one given later wins.
    pub fn name_extension(&mut self, id: &str, title: TextKey) {
        self.titles.insert(id.to_string(), title);
    }

    /// Keeps the message `title` as that of the command `id`: wherever the message of its id is
    /// asked for, this one is told; one that English lacks counts for nothing.
    pub fn title_command(&mut self, id: CommandId, title: &str) {
        let of = TextKey::command_title(id).id;
        self.commands.insert(of, title.to_string());
    }

    /// The arguments of `extension.off` and `extension.stopped` with the extension named by its
    /// title in `language`, as the tab Extensions names it: the user knows no id. Its id where it
    /// has no title.
    fn titled(
        &self,
        language: &Language,
        args: &[(&'static str, String)],
    ) -> Vec<(&'static str, String)> {
        let title = |id: &str| self.get(language, self.titles.get(id)?, &[]);
        (args.iter())
            .map(|(name, value)| match *name {
                "id" => ("id", title(value).unwrap_or_else(|| value.clone())),
                name => (name, value.clone()),
            })
            .collect()
    }

    /// The arguments of `extension.unavailable` with the reason, a declared text kept whole as its
    /// JSON, in `language`.
    fn reasoned(
        &self,
        language: &Language,
        args: &[(&'static str, String)],
    ) -> Vec<(&'static str, String)> {
        let said = |value: &str| Some(self.said(language, &serde_json::from_str(value).ok()?));
        (args.iter())
            .map(|(name, value)| match *name {
                "reason" => ("reason", said(value).unwrap_or_else(|| value.clone())),
                name => (name, value.clone()),
            })
            .collect()
    }

    /// A text of the interface in `language`; the key of a message no table has.
    fn said(&self, language: &Language, text: &wire::Text) -> String {
        let get = |key: &str, args: &[(String, String)]| {
            let (id, attribute) =
                (key.split_once('.')).map_or((key, None), |(id, attribute)| (id, Some(attribute)));
            (self.message(language.tag(), id, attribute, args))
                .or_else(|| self.message(Language::ENGLISH.tag(), id, attribute, args))
                .unwrap_or_else(|| key.to_string())
        };
        match text {
            wire::Text::Key(key) => get(key, &[]),
            wire::Text::Message { key, args } => get(key, args),
            wire::Text::Plain(text) => text.clone(),
            wire::Text::Join(texts) => (texts.iter())
                .map(|text| self.said(language, text))
                .collect(),
        }
    }

    /// The text of an error in `language`; the code and arguments when no table has it.
    pub fn error(&self, language: &Language, error: &Error) -> String {
        self.get(language, &TextKey::error(error.code), &error.args)
            .unwrap_or_else(|| error.to_string())
    }

    fn format(&self, tag: &str, key: &TextKey, args: &[(&'static str, String)]) -> Option<String> {
        self.message(tag, &key.id, key.attribute, args)
    }

    /// The message told for the message `id`: a command's own ([`Texts::title_command`]), or `id`.
    fn own_message<'m>(&'m self, id: &'m str) -> &'m str {
        let english = self.tables.get(Language::ENGLISH.tag());
        let has = |own: &&String| english.is_some_and(|table| table.bundle.has_message(own));
        self.commands.get(id).filter(has).map_or(id, String::as_str)
    }

    /// The message `id`, or its `attribute`, in the language of `tag` alone.
    fn message<N: AsRef<str>>(
        &self,
        tag: &str,
        id: &str,
        attribute: Option<&str>,
        args: &[(N, String)],
    ) -> Option<String> {
        let bundle = &self.tables.get(tag)?.bundle;
        let message = bundle.get_message(self.own_message(id))?;
        let pattern = match attribute {
            Some(name) => message.get_attribute(name)?.value(),
            None => message.value()?,
        };
        let mut fluent = FluentArgs::new();
        if let Some(app) = self.app.as_deref() {
            fluent.set("app", app);
        }
        for (name, value) in args {
            let name = name.as_ref();
            // An argument named `number` picks a plural where it reads as a number; "4+"
            // stays words and takes the default form.
            let value = if name == "number" {
                FluentValue::try_number(value)
            } else {
                FluentValue::from(value.clone())
            };
            fluent.set(name, value.into_owned());
        }
        let mut errors = Vec::new();
        let text = bundle.format_pattern(pattern, Some(&fluent), &mut errors);
        Some(text.into_owned())
    }
}

/// The ids of the messages and terms of a Fluent table: an identifier at the start of a line
/// followed by `=`, a term's behind a `-` (a comment starts with `#`, a continuation or an
/// attribute with a blank).
fn message_ids(ftl: &str) -> Vec<String> {
    ftl.lines()
        .filter_map(|line| {
            let (name, _) = line.split_once('=')?;
            let name = name.trim_end();
            let mut bytes = name.strip_prefix('-').unwrap_or(name).bytes();
            let first = bytes.next()?;
            let ok = first.is_ascii_alphabetic()
                && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            ok.then(|| name.to_string())
        })
        .collect()
}
