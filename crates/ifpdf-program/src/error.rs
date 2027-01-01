//! Errors as codes with arguments: a person reads the message `error-<code>` of the
//! texts in his language; a log or an MCP client reads the code.

use std::fmt;

/// An error of a command, a registration or a text table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// One of the codes of the crate that raises it, or an extension's own.
    pub code: &'static str,
    /// The arguments of the message, by name.
    pub args: Vec<(&'static str, String)>,
}

impl Error {
    pub fn new(code: &'static str) -> Error {
        Error {
            code,
            args: Vec::new(),
        }
    }

    /// The error with one more argument.
    pub fn arg(mut self, name: &'static str, value: impl fmt::Display) -> Error {
        self.args.push((name, value.to_string()));
        self
    }

    /// The value of the argument `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code)?;
        for (index, (name, value)) in self.args.iter().enumerate() {
            let lead = if index == 0 { ": " } else { ", " };
            write!(f, "{lead}{name} = {value}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
