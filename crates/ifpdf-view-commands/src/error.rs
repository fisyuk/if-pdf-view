//! Errors as codes with arguments: a person reads the message `error-<code>` of the
//! texts in his language; a log or an MCP client reads the code.

use std::fmt;

use ifpdf_view_document::Refused;

/// An error of a command, a registration or a text table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// One of [`ERROR_CODES`], or an extension's own code.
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

    /// The refusal of an extension that is off, by the user's switch or because it cannot be used
    /// now: nothing is wrong, and it is asked again once the extension is on.
    pub(crate) fn of_one_off(&self) -> bool {
        matches!(self.code, "extension.off" | "extension.unavailable")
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

/// Why the engine refused, by its code: the word by which the texts choose the sentence (`read-why`,
/// `error-draw-page`), as the engine's own text is English and for its developer.
pub(crate) fn why(code: &str) -> &'static str {
    match code {
        "render.not_ready" | "pdf.unsupported" | "pdf.encrypted" => "feature",
        "pdf.malformed" => "damaged",
        "render.limit" | "pdf.limit" | "geometry.limit" => "complex",
        ifpdf_view_document::MANY_PROFILES => "profiles",
        _ => "other",
    }
}

/// The arguments of a text with `read-why`, of a refused part of the file's information.
pub(crate) fn refused_args(refused: &Refused) -> Vec<(&'static str, String)> {
    vec![
        ("reason", refused.message.clone()),
        ("why", why(&refused.code).to_string()),
    ]
}

/// The error of an information whose reading the engine refused.
pub(crate) fn info_refused(refused: &Refused) -> Error {
    Error {
        code: "info.read",
        args: refused_args(refused),
    }
}

/// Every error code of this crate and those of `ifpdf_view_updates` it tells; each has the message
/// `error-<code, '.' replaced by '-'>` in English and Russian.
pub const ERROR_CODES: &[&str] = &[
    "command.id",
    "command.taken",
    "command.chord",
    "command.schema",
    "command.unknown",
    "command.settings",
    "command.output",
    "command.panicked",
    "command.window",
    "command.reserved",
    "keys.unknown",
    "keys.refused",
    "keys.taken",
    "keys.ready",
    "keys.read",
    "keys.large",
    "keys.form",
    "keys.newer",
    "keys.write",
    "panel.context",
    "panel.unknown",
    "tool.unknown",
    "tool.unavailable",
    "command.unavailable",
    "tool.gate",
    "check.unknown",
    "arrangement.read",
    "profiles.none",
    "profiles.reading",
    "point.name",
    "point.taken",
    "extension.taken",
    "extension.off",
    "extension.unavailable",
    "extension.stopped",
    "attendant.stopped",
    "extension.outside",
    "extension.failed",
    "format.failed",
    "format.pdf",
    "text.syntax",
    "text.language",
    "text.taken",
    "job.panicked",
    "job.stopped",
    "frame.stopped",
    "open.host",
    "open.pdf",
    "structure.read",
    "file.reveal",
    "licenses.open",
    "window.closed",
    "window.closed.several",
    "page.picture",
    "save.open",
    "open.empty",
    "open.path",
    "open.command",
    "draw.page",
    "draw.empty",
    "info.read",
    "comments.read",
    "comments.reading",
    "comments.none",
    "comments.number",
    "view.empty",
    "ink.unknown",
    "ink.lab.refused",
    "ink.semi.refused",
    "method.refused",
    "method.unknown",
    "layer.unknown",
    "layer.locked",
    "layer.inert",
    "layer.configuration",
    "substrate.lab.refused",
    "areas.points",
    "overlap.inks",
    "overlap.twice",
    "overlap.none",
    "flexo.prints",
    "flexo.range",
    "flexo.none",
    "flexo.read",
    "flexo.form",
    "flexo.xml",
    "flexo.short",
    "flexo.line",
    "flexo.columns",
    "flexo.fractions",
    "flexo.damaged",
    "flexo.points",
    "flexo.many",
    "flexo.nothing",
    "flexo.first",
    "flexo.at",
    "flexo.own",
    "misregistration.apart",
    "barcodes.page",
    "barcodes.frame-large",
    "barcodes.outside",
    "barcodes.row",
    "omitted.object",
    "repaired.defect",
    "remarks.place",
    "notes.place",
    "messages.place",
    "repeat.off",
    "repeat.frame",
    "repeat.own",
    "repeat.amount",
    "repeat.die",
    "repeat.die-none",
    "repeat.ink",
    "repeat.step",
    "repeat.no-shape",
    "meter.outside",
    "meter.full",
    "tape.outside",
    "gauge.outside",
    "dxf.not",
    "dxf.broken",
    "dxf.broken-at",
    "dxf.large",
    "dxf.far",
    "dxf.far-unit",
    "dxf.unit",
    "dxf.unit-large",
    "dxf.empty",
    "log.write",
    "report.write",
    "report.attach",
    "report.picture",
    "report.large",
    "report.service",
    "report.field",
    "report.refused",
    "report.room",
    "report.upload",
    "report.network",
    "report.unanswered",
    "report.pdf",
    "update.state",
    "update.network",
    "update.answer",
    "update.proxy-password",
    "update.proxy",
    "update.proxy-later",
    "update.certificate",
    "update.signature",
    "update.older",
    "update.checksum",
    "update.space",
    "update.folder",
    "update.format",
    "update.changed",
    "update.open",
    "update.package",
    "update.exchange",
    "update.installed",
    "update.start",
    "update.refused",
    "update.still-open",
    "update.interrupted",
    "update.denied",
    "reopen.gone",
    "view.preparing",
];
