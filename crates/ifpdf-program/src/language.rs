//! The languages a person chooses from.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The interface's languages.
pub const LANGUAGES: [&str; 2] = ["en", "ru"];

/// An interface language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum LanguageChoice {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ru")]
    Russian,
}

impl LanguageChoice {
    /// The choices in the Settings window's order.
    pub const ALL: [LanguageChoice; 2] = [LanguageChoice::English, LanguageChoice::Russian];

    /// The stored tag.
    pub fn tag(self) -> &'static str {
        match self {
            LanguageChoice::English => "en",
            LanguageChoice::Russian => "ru",
        }
    }

    /// The choice's name in its own language, never translated.
    pub fn own_name(self) -> &'static str {
        match self {
            LanguageChoice::English => "English",
            LanguageChoice::Russian => "Русский",
        }
    }
}
