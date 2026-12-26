//! The Document and Fonts drawers,
//! the built-in extension `view.document`: the file's name, its page, the
//! file information's states, its size, version and PDF/X claim, its output intents and the profile
//! its pictures are shown through, color spaces and profiles of objects as trees; its
//! fonts as blocks. The file information is read by View ([`Query::Info`]); a long list is capped at
//! [`TREE_CAP`] until View's command `view.info.whole` shows it whole in the window
//! ([`Query::Whole`]). The page boxes and their command `view.boxes` stay View's.
//!

use std::sync::Arc;

use ifpdf_view_extension::{
    Answer, Content, Declaration, Fact, Failure, FileFacts, Font, Guest, Icon, Info, Intent,
    IntentUnused, Invocation, Lead, PanelDecl, PanelPlace, Part, Profile, ProfileUse, Query, Reach,
    Request, Response, Simulation, Text, TreeNode, UseContext, Whole,
};
use ifpdf_view_guests::units;
use serde_json::json;

use crate::{about, out_of_place, shows};

/// The Document drawer's id, its extension's too.
pub const DOCUMENT: &str = "view.document";
/// The Fonts drawer's id.
pub const FONTS: &str = "view.fonts";
/// View's command that shows a long list whole in the window.
const INFO_WHOLE: &str = "view.info.whole";

/// The most top-level nodes a tree of the file information holds; then "… and n more". At 100
/// an open Document cost a move of the pointer more than 1 ms at p95; at 50 under it, Fonts too.
///
pub const TREE_CAP: usize = 50;

/// Document: a sheet with its corner folded, an "i" on it.
const DOCUMENT_ICON: &str = "M5 3H14L19 8V21H5ZM14 3V8H19M12 12V17.5M12 9V10.2";
/// Fonts: "Aa".
const FONTS_ICON: &str = "M2 19L7.5 5L13 19M4 14H11M21 13V19M21 16A3 3 0 1 1 15 16A3 3 0 1 1 21 16";

/// A long list of the file information, by the name `view.info.whole` takes.
#[derive(Clone, Copy)]
enum List {
    Intents,
    Spaces,
    Profiles,
    Fonts,
}

impl List {
    fn name(self) -> &'static str {
        match self {
            List::Intents => "intents",
            List::Spaces => "spaces",
            List::Profiles => "profiles",
            List::Fonts => "fonts",
        }
    }

    /// Whether the window shows it whole.
    fn of(self, whole: &Whole) -> bool {
        match self {
            List::Intents => whole.intents,
            List::Spaces => whole.spaces,
            List::Profiles => whole.profiles,
            List::Fonts => whole.fonts,
        }
    }
}

/// The guest: it holds nothing.
#[derive(Default)]
pub struct Document;

impl Document {
    pub fn new() -> Document {
        Document
    }
}

fn key(id: &str) -> Text {
    Text::Key(id.to_string())
}

fn plain(text: impl Into<String>) -> Text {
    Text::Plain(text.into())
}

fn label(text: Text) -> Content {
    Content::Label(text)
}

fn value(label: &str, value: Text) -> Content {
    Content::Value {
        label: key(label),
        value,
    }
}

fn leaf(content: Content) -> TreeNode {
    TreeNode {
        content,
        children: Vec::new(),
    }
}

fn line(name: Text, value: Text, warn: bool) -> Fact {
    Fact::Line { name, value, warn }
}

/// "could not be read: <the engine's text>".
fn refused(reason: &str) -> Text {
    Text::message("info-refused", vec![("reason", reason.to_string())])
}

/// The window's file information, `None` with no document.
fn info(reach: &mut dyn Reach, window: u64) -> Result<Option<Info>, Failure> {
    match reach.ask(Query::Info { window })? {
        Answer::Info(info) => Ok(info),
        _ => Err(out_of_place(DOCUMENT, "info")),
    }
}

/// The lists the window shows whole.
fn whole(reach: &mut dyn Reach, window: u64) -> Result<Whole, Failure> {
    match reach.ask(Query::Whole { window })? {
        Answer::Whole(whole) => Ok(whole),
        _ => Err(out_of_place(DOCUMENT, "whole")),
    }
}

/// The file information's states: "Reading the file information…" while
/// it is read, the job's error where it failed, "Pages not read: …" where the engine skipped
/// pages; the information where it is there.
fn states(info: Info, rows: &mut Vec<Content>) -> Option<Arc<FileFacts>> {
    let facts = match info {
        Info::Reading => {
            rows.push(label(key("info-reading")));
            return None;
        }
        Info::Failed(error) => {
            rows.push(label(Text::Message {
                key: format!("error-{}", error.key.replace('.', "-")),
                args: error.args,
            }));
            return None;
        }
        Info::Ready(facts) => facts,
    };
    if !facts.unread.is_empty() {
        let list = (facts.unread.iter())
            .map(|[first, last]| {
                if first == last {
                    first.to_string()
                } else {
                    format!("{first}–{last}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        rows.push(label(Text::message("info-unread", vec![("list", list)])));
    }
    Some(facts)
}

/// The first [`TREE_CAP`] of `total` items, then "… and n more", a button that shows `list` whole
/// in the window; all of them where it is shown whole.
fn capped<T>(
    whole: &Whole,
    list: List,
    total: usize,
    items: impl Iterator<Item = T>,
) -> (Vec<T>, Option<Content>) {
    if list.of(whole) || total <= TREE_CAP {
        return (items.collect(), None);
    }
    let more = Content::Button {
        label: Text::message("info-more", vec![("n", (total - TREE_CAP).to_string())]),
        run: Invocation {
            id: INFO_WHOLE.to_string(),
            settings: json!({ "list": list.name(), "whole": true }),
        },
        enabled: true,
    };
    (items.take(TREE_CAP).collect(), Some(more))
}

/// A list of Document under its heading: the heading in the text color,
/// its tree under it, capped.
fn tree(
    whole: &Whole,
    list: List,
    title: Text,
    total: usize,
    nodes: impl Iterator<Item = TreeNode>,
    rows: &mut Vec<Content>,
) {
    rows.push(label(title));
    let (mut nodes, more) = capped(whole, list, total, nodes);
    nodes.extend(more.map(leaf));
    rows.push(Content::Tree(nodes));
}

fn version_text(facts: &FileFacts) -> Text {
    if facts.header == facts.version {
        plain(facts.version.clone())
    } else {
        Text::message(
            "info-version-header",
            vec![
                ("version", facts.version.clone()),
                ("header", facts.header.clone()),
            ],
        )
    }
}

/// The PDF/X claim by the engine's recognition, never a verdict.
fn claim_text(facts: &FileFacts) -> Text {
    let claims = match &facts.claims {
        Part::Read(claims) => claims,
        Part::Refused(reason) => return refused(reason),
    };
    match claims.as_slice() {
        [] => match &facts.given {
            Some(value) => Text::message("info-claim-unrecognized", vec![("value", value.clone())]),
            None => key("info-none"),
        },
        [one] => plain(one.clone()),
        several => Text::message("info-claims-several", vec![("names", several.join(", "))]),
    }
}

/// An output intent's name: its identifier, else its condition, else "unnamed".
fn intent_name(intent: &Intent) -> Text {
    (intent.condition_identifier.as_ref())
        .or(intent.condition.as_ref())
        .map_or_else(|| key("info-unnamed"), |name| plain(name.clone()))
}

fn intent_node(intent: &Intent) -> TreeNode {
    let name = intent_name(intent);
    let title = match intent.subtype.as_deref() {
        Some(subtype) => {
            let short = match subtype {
                "GTS_PDFX" => "PDF/X",
                "GTS_PDFA1" => "PDF/A",
                "ISO_PDFE1" => "PDF/E",
                other => other,
            };
            Text::Join(vec![name.clone(), plain(" · "), plain(short)])
        }
        None => name.clone(),
    };
    let mut children = Vec::new();
    if let Some(condition) = &intent.condition
        && name != plain(condition.clone())
    {
        children.push(leaf(value("info-condition", plain(condition.clone()))));
    }
    let profile = match (&intent.profile, intent.profile_ref) {
        (Some(profile), _) => (profile.description.as_ref())
            .map_or_else(|| key("info-profile-nodesc"), |d| plain(d.clone())),
        (None, true) => key("info-profile-external"),
        (None, false) => key("info-profile-none"),
    };
    children.push(leaf(value("info-profile", profile)));
    if let Some(profile) = &intent.profile {
        profile_rows(profile, &mut children);
    }
    if let Some(registry) = &intent.registry_name {
        children.push(leaf(value("info-registry", plain(registry.clone()))));
    }
    TreeNode {
        content: label(title),
        children,
    }
}

/// The profile the pictures are shown through, and why the file's is not used where the row of the
/// output intents does not say it. The name has a line of
/// its own under the label, and the mark of the file's own profile one under the name: beside them the
/// drawer cuts the name short, and the mark with it.
fn simulation_rows(simulation: &Simulation, rows: &mut Vec<Content>) {
    let profile = match simulation {
        Simulation::Own { description } => {
            let name = (description.as_ref())
                .map_or_else(|| key("info-profile-nodesc"), |name| plain(name.clone()));
            vec![name, key("info-simulation-own")]
        }
        Simulation::BuiltIn { .. } => vec![key("info-simulation-built-in")],
    };
    rows.push(Content::Tree(vec![TreeNode {
        content: label(key("info-simulation")),
        children: profile.into_iter().map(|text| leaf(label(text))).collect(),
    }]));
    let Simulation::BuiltIn {
        reason: Some(reason),
    } = simulation
    else {
        return;
    };
    let reason = match reason {
        IntentUnused::NoIntent => return,
        IntentUnused::NoProfile => key("info-unused-no-profile"),
        IntentUnused::External => key("info-unused-external"),
        IntentUnused::Space(space) => {
            Text::message("info-unused-space", vec![("space", space.clone())])
        }
        IntentUnused::TooLarge => key("info-unused-large"),
        IntentUnused::Damaged => key("info-unused-damaged"),
    };
    // One text, not a label and its value: a drawer at its least width has no room for the label.
    rows.push(label(Text::Join(vec![
        key("info-unused"),
        plain(" "),
        reason,
    ])));
}

/// A profile's rows, one fact each: "Profile type" (space and class; left out when the
/// header gives neither), then "ICC version" (left out without a version).
fn profile_rows(profile: &Profile, children: &mut Vec<TreeNode>) {
    let mut parts = Vec::new();
    if let Some(space) = &profile.space {
        parts.push(plain(space.clone()));
    }
    if let Some(class) = &profile.class {
        if !parts.is_empty() {
            parts.push(plain(" "));
        }
        parts.push(units::icc_class(class));
    }
    if !parts.is_empty() {
        children.push(leaf(value("info-profile-type", Text::Join(parts))));
    }
    if let Some(version) = &profile.version {
        children.push(leaf(value("info-profile-version", plain(version.clone()))));
    }
}

/// A profile of objects: its description; its rows as an output intent's profile, its
/// pages, then where it is used, one context per row.
fn profile_node(used: &ProfileUse, pages: usize) -> TreeNode {
    let title = (used.profile.description.as_ref())
        .map_or_else(|| key("info-profile-nodesc"), |d| plain(d.clone()));
    let mut children = Vec::new();
    profile_rows(&used.profile, &mut children);
    children.push(leaf(label(units::pages(&used.pages, pages))));
    for (index, context) in used.contexts.iter().enumerate() {
        let context = key(match context {
            UseContext::Page => "info-context-page",
            UseContext::Annotation => "info-context-annotation",
            UseContext::Smask => "info-context-smask",
        });
        children.push(leaf(if index == 0 {
            value("info-profile-used", context)
        } else {
            label(context)
        }));
    }
    TreeNode {
        content: label(title),
        children,
    }
}

fn space_node(space: &ifpdf_view_extension::ColorSpace, pages: usize) -> TreeNode {
    let title = if space.family == "ICCBased" {
        match space.components {
            1 => "ICCBased Gray".to_string(),
            3 => "ICCBased RGB".to_string(),
            4 => "ICCBased CMYK".to_string(),
            n => format!("ICCBased ({n})"),
        }
    } else {
        space.family.clone()
    };
    TreeNode {
        content: label(plain(title)),
        children: vec![leaf(label(units::pages(&space.pages, pages)))],
    }
}

/// The rows of a read information after its states: `pages`, the document's pages. Of a file
/// that is not a PDF, its format and its page's name; what a PDF alone has is not in that format.
/// Of a file a PDF was made of, its format, and in place
/// of the version and the claim of a PDF that is no file the same words; the lists are the made PDF's,
/// which is what the window shows.
fn document_rows(facts: &FileFacts, pages: usize, whole: &Whole, rows: &mut Vec<Content>) {
    rows.push(value("info-size", units::file_size(facts.bytes)));
    if let Some(format) = &facts.format {
        rows.push(value("info-format", plain(format.name.clone())));
        if let Some(name) = &format.page {
            rows.push(value("info-page-name", plain(name.clone())));
        }
        rows.push(Content::Rule);
        for of_a_pdf in [
            "info-version",
            "info-claim",
            "info-intent",
            "info-spaces-title",
            "info-profiles-title",
        ] {
            rows.push(value(of_a_pdf, key("info-not-in-format")));
        }
        return;
    }
    if let Some(made) = &facts.made {
        rows.push(value("info-format", plain(made.clone())));
        rows.push(Content::Rule);
        for of_a_pdf in ["info-version", "info-claim"] {
            rows.push(value(of_a_pdf, key("info-not-in-format")));
        }
    } else {
        rows.push(value("info-version", version_text(facts)));
        rows.push(value("info-claim", claim_text(facts)));
    }
    rows.push(Content::Rule);
    match &facts.intents {
        Part::Refused(reason) => rows.push(value("info-intent", refused(reason))),
        Part::Read(list) if list.is_empty() => rows.push(value("info-intent", key("info-none"))),
        Part::Read(list) => {
            let title = match list.as_slice() {
                [one] => Text::Join(vec![key("info-intent-one"), plain(" "), intent_name(one)]),
                _ => Text::message("info-intents", vec![("n", list.len().to_string())]),
            };
            let nodes = list.iter().map(intent_node);
            tree(whole, List::Intents, title, list.len(), nodes, rows);
        }
    }
    simulation_rows(&facts.simulation, rows);
    rows.push(Content::Rule);
    match &facts.spaces {
        Part::Refused(reason) => rows.push(value("info-spaces-title", refused(reason))),
        Part::Read(list) if list.is_empty() => {
            rows.push(value("info-spaces-title", key("info-none")));
        }
        Part::Read(list) => {
            let title = Text::message("info-spaces", vec![("n", list.len().to_string())]);
            let nodes = list.iter().map(|space| space_node(space, pages));
            tree(whole, List::Spaces, title, list.len(), nodes, rows);
        }
    }
    rows.push(Content::Rule);
    match &facts.profiles {
        Part::Refused(reason) => rows.push(value("info-profiles-title", refused(reason))),
        Part::Read(list) if list.is_empty() => {
            rows.push(value("info-profiles-title", key("info-none")));
        }
        Part::Read(list) => {
            let title = Text::message("info-profiles", vec![("n", list.len().to_string())]);
            let nodes = list.iter().map(|used| profile_node(used, pages));
            tree(whole, List::Profiles, title, list.len(), nodes, rows);
        }
    }
}

/// Document, always whole: the file's name and the page "n / m"
/// (left out while the page's size is not known, so `Shows` is none), the file information's
/// states, its size, PDF version and PDF/X claim; then, each after a hairline, the output intents
/// with the profile the pictures are shown through, the color spaces and the profiles of objects;
/// with no document, the empty view's line.
fn document(reach: &mut dyn Reach, window: u64) -> Result<Content, Failure> {
    let Some(info) = info(reach, window)? else {
        return Ok(label(key("view-empty")));
    };
    let name = match reach.ask(Query::Name { window })? {
        Answer::Name(name) => name.unwrap_or_default(),
        _ => return Err(out_of_place(DOCUMENT, "name")),
    };
    let shown = shows(reach, DOCUMENT, window)?;
    let mut rows = vec![value("panel-document-file", plain(name))];
    if let Some(shown) = &shown {
        let page = format!("{} / {}", shown.page, shown.pages);
        rows.push(value("panel-document-page", plain(page)));
    }
    if let Some(facts) = states(info, &mut rows) {
        let pages = shown.map_or(0, |shown| shown.pages);
        document_rows(&facts, pages, &whole(reach, window)?, &mut rows);
    }
    Ok(Content::List(rows))
}

/// A font's name without its subset tag (six capitals and `+`, when `subset`).
fn font_name(font: &Font) -> Text {
    let Some(name) = &font.name else {
        return key("info-unnamed");
    };
    let tagged = font.subset
        && name.len() > 7
        && name.as_bytes().get(6) == Some(&b'+')
        && name.bytes().take(6).all(|b| b.is_ascii_uppercase());
    plain(if tagged {
        name.get(7..).unwrap_or(name)
    } else {
        name
    })
}

/// A font's block: its name in the warning color where it is not
/// embedded; its type, its embedding, the font shown in its place where it is not embedded, its
/// pages.
fn font_facts(font: &Font) -> Content {
    let kind = match (&font.subtype, &font.descendant) {
        (Some(subtype), Some(descendant)) if subtype == "Type0" => {
            Some(format!("{subtype}/{descendant}"))
        }
        (Some(subtype), _) => Some(subtype.clone()),
        (None, _) => None,
    };
    let mut lines: Vec<Fact> = (kind.map(|kind| line(key("font-type"), plain(kind), false)))
        .into_iter()
        .collect();
    let embedded = key("font-embedded-name");
    lines.push(match (font.embedded, font.subset) {
        (false, _) => line(embedded, key("font-embedded-no"), true),
        (true, true) => line(embedded, key("font-embedded-part"), false),
        (true, false) => line(embedded, key("font-embedded-whole"), false),
    });
    if !font.embedded
        && let Some(substitute) = &font.substitute
    {
        let shown = plain(units::substitute(substitute));
        lines.push(line(key("font-shown"), shown, false));
    }
    if !font.pages.is_empty() {
        let pages = units::page_numbers(&font.pages);
        lines.push(line(key("font-pages"), pages, false));
    }
    Content::Facts {
        lead: Lead::Bare,
        name: font_name(font),
        warn: !font.embedded,
        right: None,
        lines,
    }
}

/// Fonts: the file information's states, the sum, then a block a
/// font, those not embedded first, each in the information's order, a hairline between two, at
/// most [`TREE_CAP`] until shown whole; with no document, the empty view's line.
fn fonts(reach: &mut dyn Reach, window: u64) -> Result<Content, Failure> {
    let Some(info) = info(reach, window)? else {
        return Ok(label(key("view-empty")));
    };
    let mut rows = Vec::new();
    let Some(facts) = states(info, &mut rows) else {
        return Ok(Content::List(rows));
    };
    let list = match &facts.fonts {
        Part::Refused(reason) => {
            let reason = vec![("reason", reason.clone())];
            rows.push(label(Text::message("fonts-refused", reason)));
            return Ok(Content::List(rows));
        }
        Part::Read(list) if list.is_empty() => {
            rows.push(label(key("fonts-none")));
            return Ok(Content::List(rows));
        }
        Part::Read(list) => list,
    };
    let missing = list.iter().filter(|font| !font.embedded).count();
    let id = if list.len() == 1 {
        "fonts-count-one"
    } else {
        "fonts-count"
    };
    rows.push(label(Text::message(
        id,
        vec![("n", list.len().to_string()), ("m", missing.to_string())],
    )));
    let ordered =
        (list.iter().filter(|font| !font.embedded)).chain(list.iter().filter(|font| font.embedded));
    let whole = whole(reach, window)?;
    let (blocks, more) = capped(&whole, List::Fonts, list.len(), ordered.map(font_facts));
    for (index, block) in blocks.into_iter().enumerate() {
        if index > 0 {
            rows.push(Content::Rule);
        }
        rows.push(block);
    }
    rows.extend(more);
    Ok(Content::List(rows))
}

/// A drawer of this extension.
fn drawer(id: &str, icon: &str) -> PanelDecl {
    PanelDecl {
        id: id.to_string(),
        place: PanelPlace::Drawer(Icon(icon.to_string())),
        contexts: Vec::new(),
        full_mode: false,
        title: format!("panel-{}", id.replace('.', "-")),
        window: None,
    }
}

impl Guest for Document {
    fn declare(&self) -> Declaration {
        Declaration {
            about: about(DOCUMENT, "panel-view-document"),
            panels: vec![drawer(DOCUMENT, DOCUMENT_ICON), drawer(FONTS, FONTS_ICON)],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        Ok(match request {
            Request::Panel { window, panel } if panel == DOCUMENT => {
                Response::Content(Some(document(reach, window)?))
            }
            Request::Panel { window, panel } if panel == FONTS => {
                Response::Content(Some(fonts(reach, window)?))
            }
            Request::Panel { .. } => Response::Content(None),
            // The news: the sections hold nothing.
            _ => Response::Done,
        })
    }
}
