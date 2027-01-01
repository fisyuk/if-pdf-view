//! The id of a command, by which its texts and its chords are found.

/// The id of a command: words of `[a-z0-9]` joined by `.`, two or more (`view.zoom.fit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommandId(&'static str);

impl CommandId {
    /// An id; its form is checked when the command registers.
    pub const fn new(id: &'static str) -> CommandId {
        CommandId(id)
    }

    pub fn as_str(&self) -> &'static str {
        self.0
    }
}
