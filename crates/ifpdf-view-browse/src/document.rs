//! The Document and Fonts drawers,
//! the built-in extension `view.document`: the file's name, its page, the
//! file information's states, its size, version and PDF/X claim, its output intents and the profile
//! its pictures are shown through, color spaces and profiles of objects as lists; its
//! fonts as blocks. The file information is read by View ([`Query::Info`]); a long list is capped at
//! [`TREE_CAP`] until View's command `view.info.whole` shows it whole in the window
//! ([`Query::Whole`]). The page boxes and their command `view.boxes` stay View's.
//!

use std::sync::Arc;

use ifpdf_view_extension::{
    Answer, Content, Declaration, Fact, Failure, FileFacts, Font, Guest, Icon, Info, Intent,
    IntentUnused, Invocation, Lead, Native, PanelDecl, PanelPlace, Part, Profile, ProfileUse,
    Query, Reach, Request, Response, Simulation, Text, UseContext, Whole,
};
use ifpdf_view_guests::units;
use serde_json::json;

use crate::ask::{Beyond, GapsAsk, ObjectProfiles, ProfileUnread, ProfilesAsk};
use crate::{about, out_of_place, shows};

/// The Document drawer's id, its extension's too.
pub const DOCUMENT: &str = "view.document";
/// The Fonts drawer's id.
pub const FONTS: &str = "view.fonts";
/// View's command that shows a long list whole in the window.
const INFO_WHOLE: &str = "view.info.whole";

/// View's command of the choice about the embedded profiles of CMYK objects.
const PROFILES_USED: &str = "profiles.used";

/// The most entries a list of the file information holds; then "… and n more". At 100
/// an open Document cost a move of the pointer more than 1 ms at p95; at 50 under it, Fonts too.
///
pub const TREE_CAP: usize = 50;

/// The most texts the tooltip of the line on what was not read holds.
const GAPS_MAX: usize = 10;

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

/// A gray line.
fn note(text: Text) -> Content {
    Content::Note(text)
}

/// Parts of one line: "CMYK output · ICC 2.4.0".
fn dotted(parts: Vec<Text>) -> Text {
    let mut line = Vec::new();
    for part in parts {
        if !line.is_empty() {
            line.push(plain(" · "));
        }
        line.push(part);
    }
    Text::Join(line)
}

/// A row of an entry; `whole` is its text where the drawer cuts it.
fn row(items: Vec<Content>, whole: Option<Text>) -> Content {
    Content::Row {
        items,
        selected: false,
        dimmed: false,
        tooltip: whole,
        run: None,
        context: None,
        tree: None,
        hover: None,
    }
}

/// An entry of a list: its name, then `rows` under it, all
/// from one left edge; a list of its own, so that its lines stand nearer to each other than to the
/// next entry.
fn entry(name: Text, rows: Vec<Content>) -> Content {
    let mut lines = vec![row(vec![label(name.clone())], Some(name))];
    lines.extend(rows);
    Content::List(lines)
}

/// The gray line of an entry, none with no part.
fn gray(parts: Vec<Text>) -> Option<Content> {
    (!parts.is_empty()).then(|| note(dotted(parts)))
}

fn line(name: Text, value: Text, warn: bool) -> Fact {
    Fact::Line { name, value, warn }
}

/// The arguments of a text on a refused part: why in words, and the engine's own text for where no
/// word fits.
pub(crate) fn refused_args(reason: &str, why: Option<&str>) -> Vec<(&'static str, String)> {
    let why = why.unwrap_or("other").to_string();
    vec![("reason", reason.to_string()), ("why", why)]
}

/// "could not be read: <why>".
fn refused(reason: &str, why: Option<&str>) -> Text {
    Text::message("info-refused", refused_args(reason, why))
}

/// The window's file information, `None` with no document.
fn info(reach: &mut dyn Reach, window: u64) -> Result<Option<Info>, Failure> {
    match reach.ask(Query::Info { window })? {
        Answer::Info(info) => Ok(info),
        _ => Err(out_of_place(DOCUMENT, "info")),
    }
}

/// The window's choice about the profiles of CMYK objects; none while it is about no profile.
fn objects(reach: &mut dyn Reach, window: u64) -> Result<Option<ObjectProfiles>, Failure> {
    match reach.ask(Query::Native(Native::new(ProfilesAsk(window))))? {
        Answer::Native(answer) => (answer.of::<Option<ObjectProfiles>>().cloned())
            .ok_or_else(|| out_of_place(DOCUMENT, "profiles")),
        _ => Err(out_of_place(DOCUMENT, "profiles")),
    }
}

/// What the file's information tells beyond its facts.
fn beyond(reach: &mut dyn Reach, window: u64) -> Result<Arc<Beyond>, Failure> {
    match reach.ask(Query::Native(Native::new(GapsAsk(window))))? {
        Answer::Native(answer) => {
            (answer.of::<Arc<Beyond>>().cloned()).ok_or_else(|| out_of_place(DOCUMENT, "gaps"))
        }
        _ => Err(out_of_place(DOCUMENT, "gaps")),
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

/// Document's line that something of the file was not read, its tooltip the engine's texts
/// of it, the first [`GAPS_MAX`], a line each: the line [`states`] put last where pages were not
/// read (`unread`), whose tooltip begins with the line itself, as a long one is cut in the drawer;
/// else a line of its own. Fonts has no such line.
fn gaps_row(unread: bool, gaps: &[String], rows: &mut Vec<Content>) {
    if gaps.is_empty() {
        return;
    }
    let mut lines = Vec::new();
    let said = match rows.pop() {
        Some(Content::Label(said)) if unread => {
            lines.push(said.clone());
            said
        }
        other => {
            rows.extend(other);
            key("info-partly")
        }
    };
    for gap in gaps.iter().take(GAPS_MAX) {
        if !lines.is_empty() {
            lines.push(plain("\n"));
        }
        lines.push(plain(gap.clone()));
    }
    if gaps.len() > GAPS_MAX {
        let more = (gaps.len() - GAPS_MAX).to_string();
        lines.extend([plain("\n"), Text::message("info-more", vec![("n", more)])]);
    }
    // Not a row's tooltip: the toolkit asks a row for none.
    rows.push(Content::Tipped {
        label: said,
        tip: Text::Join(lines),
        remove: None,
    });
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
        tip: None,
    };
    (items.take(TREE_CAP).collect(), Some(more))
}

/// A list of Document under its gray heading, capped.
fn listed(
    whole: &Whole,
    list: List,
    total: usize,
    entries: impl Iterator<Item = Content>,
    rows: &mut Vec<Content>,
) {
    let (entries, more) = capped(whole, list, total, entries);
    rows.extend(entries);
    rows.extend(more);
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
fn claim_text(facts: &FileFacts, why: Option<&str>) -> Text {
    let claims = match &facts.claims {
        Part::Read(claims) => claims,
        Part::Refused(reason) => return refused(reason, why),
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

fn named(name: &str, value: Text) -> Text {
    Text::Join(vec![key(name), plain(": "), value])
}

/// A profile's description, "no description" without one.
fn description(description: Option<&String>) -> Text {
    description.map_or_else(|| key("info-profile-nodesc"), |name| plain(name.clone()))
}

/// An output intent; one of pages alone with those (`on`). `unread`: why the profile embedded in it
/// could not be read.
fn intent_entry(intent: &Intent, unread: Option<&ProfileUnread>, on: Option<Text>) -> Content {
    let name = intent_name(intent);
    let title = match intent.subtype.as_deref() {
        Some(subtype) => {
            let short = units::intent_standard(subtype);
            Text::Join(vec![name.clone(), plain(" · "), plain(short)])
        }
        None => name.clone(),
    };
    let mut rows: Vec<Content> = on.into_iter().map(note).collect();
    if let Some(condition) = &intent.condition
        && name != plain(condition.clone())
    {
        rows.push(note(plain(condition.clone())));
    }
    let profile = match (&intent.profile, intent.profile_ref) {
        (Some(profile), _) => description(profile.description.as_ref()),
        (None, external) => match unread {
            Some(ProfileUnread { reason, why }) => {
                Text::message("info-profile-unread", refused_args(reason, Some(why)))
            }
            None if external => key("info-profile-external"),
            None => key("info-profile-none"),
        },
    };
    rows.push(note(named("info-profile", profile)));
    rows.extend(gray(
        (intent.profile.as_ref()).map_or_else(Vec::new, profile_parts),
    ));
    if let Some(registry) = &intent.registry_name {
        rows.push(note(named("info-registry", plain(registry.clone()))));
    }
    entry(title, rows)
}

/// The output intents: the document's, then those of pages under a heading of their own, which stand
/// on their pages in place of the document's (ISO 32000-2, 7.7.3.3, Table 31, and 14.11.5). One cap
/// and one switch for both.
fn intent_rows(
    facts: &FileFacts,
    beyond: &Beyond,
    pages: usize,
    whole: &Whole,
    rows: &mut Vec<Content>,
) {
    let list = match &facts.intents {
        Part::Refused(reason) => {
            rows.push(value("info-intent", refused(reason, beyond.intents)));
            &[][..]
        }
        Part::Read(list) => {
            rows.push(match list.len() {
                0 => value("info-intent", key("info-none")),
                1 => note(key("info-intent")),
                n => note(Text::message("info-intents", vec![("n", n.to_string())])),
            });
            list
        }
    };
    let of_pages: usize = beyond.pages.iter().map(|own| own.intents.len()).sum();
    let unread = |of: &'_ [Option<ProfileUnread>], at: usize| of.get(at).cloned().flatten();
    let entries = (list.iter().enumerate())
        .map(|(at, intent)| intent_entry(intent, unread(&beyond.unread, at).as_ref(), None))
        .chain(beyond.pages.iter().flat_map(|own| {
            own.intents.iter().enumerate().map(|(at, intent)| {
                let on = units::pages(&own.pages, pages);
                intent_entry(intent, unread(&own.unread, at).as_ref(), Some(on))
            })
        }));
    let (mut entries, more) = capped(whole, List::Intents, list.len() + of_pages, entries);
    let own = entries.split_off(list.len().min(entries.len()));
    rows.extend(entries);
    if of_pages > 0 {
        let n = vec![("n", of_pages.to_string())];
        rows.push(note(Text::message("info-intents-pages", n)));
        rows.extend(own);
    }
    rows.extend(more);
}

/// The profile the pictures are shown through, with the mark of the file's own or, of one an extension
/// gave, what it stands in place of, and why the file's is not used
/// where the entry of the output intents does not say it.
fn simulation_rows(simulation: &Simulation, rows: &mut Vec<Content>) {
    rows.push(note(key("info-simulation")));
    // The mark of the file's own profile has a line of its own: beside a long name it would be cut.
    let (name, mark) = match simulation {
        Simulation::Own { description: name } => (
            description(name.as_ref()),
            Some(note(key("info-simulation-own"))),
        ),
        Simulation::BuiltIn { .. } => (key("info-simulation-built-in"), None),
        Simulation::Given { name, file } => {
            let instead = match &**file {
                Simulation::Own {
                    description: Some(own),
                } => Text::Join(vec![
                    key("info-simulation-instead"),
                    plain(" "),
                    plain(own.clone()),
                ]),
                Simulation::Own { description: None } => key("info-simulation-instead-unnamed"),
                Simulation::BuiltIn { .. } | Simulation::Given { .. } => {
                    key("info-simulation-instead-built-in")
                }
            };
            (plain(name.clone()), Some(note(instead)))
        }
    };
    let file = match simulation {
        Simulation::Given { file, .. } => file,
        file => file,
    };
    let reason = match file {
        Simulation::BuiltIn {
            reason: Some(reason),
        } => match reason {
            IntentUnused::NoIntent => None,
            IntentUnused::NoProfile => Some(key("info-unused-no-profile")),
            IntentUnused::External => Some(key("info-unused-external")),
            IntentUnused::Space(space) => {
                let space = vec![("space", space.clone())];
                Some(Text::message("info-unused-space", space))
            }
            IntentUnused::TooLarge => Some(key("info-unused-large")),
            IntentUnused::Damaged => Some(key("info-unused-damaged")),
        },
        _ => None,
    };
    let reason =
        reason.map(|reason| note(Text::Join(vec![key("info-unused"), plain(" "), reason])));
    rows.push(entry(name, mark.into_iter().chain(reason).collect()));
}

/// What a profile's header gives: its type (space and class), its ICC version.
fn profile_parts(profile: &Profile) -> Vec<Text> {
    let class = profile.class.as_ref().map(|class| units::icc_class(class));
    let mut kind: Vec<Text> = profile.space.iter().map(plain).collect();
    if !kind.is_empty() && class.is_some() {
        kind.push(plain(" "));
    }
    kind.extend(class);
    let version = (profile.version.as_ref())
        .map(|version| Text::message("info-icc", vec![("version", version.clone())]));
    let kind = (!kind.is_empty()).then_some(Text::Join(kind));
    kind.into_iter().chain(version).collect()
}

/// A profile of objects: its name; where the window's
/// choice is about it, whether its objects are `converted`, with its pages beside where those are one
/// range; then a gray line, begun by the pages in any other case.
fn profile_entry(
    name: Option<&String>,
    pages: (&[[u32; 2]], usize),
    converted: Option<bool>,
    mut parts: Vec<Text>,
) -> Content {
    let on = units::pages(pages.0, pages.1);
    let state = converted.map(|converted| match converted {
        true => Content::Warning(key("info-profile-converted")),
        false => note(key("info-profile-ignored")),
    });
    let mut rows = Vec::new();
    let beside = state.is_some() && matches!(pages.0, [_]);
    if beside {
        let on = Text::Join(vec![plain("· "), on]);
        rows.push(row(state.into_iter().chain([note(on)]).collect(), None));
    } else {
        rows.extend(state.map(|state| row(vec![state], None)));
        parts.insert(0, on);
    }
    rows.extend(gray(parts));
    entry(description(name), rows)
}

/// The profiles of objects under their heading: those of the information, then those the drawing
/// alone found, then those not read, an entry a cause; with the window's choice about them.
fn profile_rows(
    list: &[ProfileUse],
    objects: Option<&ObjectProfiles>,
    pages: usize,
    whole: &Whole,
    rows: &mut Vec<Content>,
) {
    let others = objects.map_or(&[][..], |objects| &objects.others);
    let unread = objects.map_or(&[][..], |objects| &objects.unread);
    let total = list.len() + others.len() + unread.len();
    if total == 0 {
        rows.push(value("info-profiles-title", key("info-none")));
        return;
    }
    let title = Text::message("info-profiles", vec![("n", total.to_string())]);
    rows.push(note(title));
    if let Some(objects) = objects {
        rows.push(Content::Toggle {
            label: key("info-profiles-use"),
            on: objects.used,
            run: Invocation {
                id: PROFILES_USED.to_string(),
                settings: json!({ "on": !objects.used }),
            },
            enabled: true,
        });
    }
    let known = list.iter().enumerate().map(|(index, used)| {
        let object = objects.and_then(|objects| objects.listed.get(index)?.as_ref());
        let converted = object.map(|of| of.converted);
        let on = object.map_or(&used.pages, |of| &of.pages);
        let mut parts = profile_parts(&used.profile);
        parts.extend(used.contexts.iter().filter_map(|context| match context {
            UseContext::Page => None,
            UseContext::Annotation => Some(key("info-context-annotation")),
            UseContext::Smask => Some(key("info-context-smask")),
        }));
        let name = used.profile.description.as_ref();
        profile_entry(name, (on, pages), converted, parts)
    });
    let found = others.iter().map(|of| {
        let name = of.description.as_ref();
        profile_entry(name, (&of.pages, pages), Some(of.converted), Vec::new())
    });
    let used = objects.is_some_and(|objects| objects.used);
    let unread = unread.iter().map(|of| {
        // What Messages says of them: more is not known while the profiles are used.
        let state = match used {
            true => Content::Warning(key("info-profile-may")),
            false => note(key("info-profile-ignored")),
        };
        let on = gray(vec![units::pages(&of.pages, pages)]);
        let name = key(&format!("info-profiles-unread-{}", of.cause));
        entry(name, [state].into_iter().chain(on).collect())
    });
    let entries = known.chain(found).chain(unread);
    listed(whole, List::Profiles, total, entries, rows);
}

fn space_entry(space: &ifpdf_view_extension::ColorSpace, pages: usize) -> Content {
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
    entry(plain(title), vec![note(units::pages(&space.pages, pages))])
}

/// The rows of a read information after its states: `pages`, the document's pages. Of a file
/// that is not a PDF, its format and its page's name; what a PDF alone has is not in that format.
/// Of a file a PDF was made of, its format, and in place
/// of the version and the claim of a PDF that is no file the same words; the lists are the made PDF's,
/// which is what the window shows.
fn document_rows(
    facts: &FileFacts,
    beyond: &Beyond,
    objects: Option<&ObjectProfiles>,
    pages: usize,
    whole: &Whole,
    rows: &mut Vec<Content>,
) {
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
        rows.push(value("info-claim", claim_text(facts, beyond.claim)));
    }
    rows.push(Content::Rule);
    intent_rows(facts, beyond, pages, whole, rows);
    simulation_rows(&facts.simulation, rows);
    rows.push(Content::Rule);
    match &facts.spaces {
        Part::Refused(reason) => {
            rows.push(value("info-spaces-title", refused(reason, beyond.report)));
        }
        Part::Read(list) if list.is_empty() => {
            rows.push(value("info-spaces-title", key("info-none")));
        }
        Part::Read(list) => {
            let title = Text::message("info-spaces", vec![("n", list.len().to_string())]);
            rows.push(note(title));
            let entries = list.iter().map(|space| space_entry(space, pages));
            listed(whole, List::Spaces, list.len(), entries, rows);
        }
    }
    rows.push(Content::Rule);
    match &facts.profiles {
        Part::Refused(reason) => {
            rows.push(value("info-profiles-title", refused(reason, beyond.report)));
        }
        Part::Read(list) => profile_rows(list, objects, pages, whole, rows),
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
        let beyond = beyond(reach, window)?;
        gaps_row(!facts.unread.is_empty(), &beyond.lacks, &mut rows);
        let pages = shown.map_or(0, |shown| shown.pages);
        let objects = objects(reach, window)?;
        let whole = whole(reach, window)?;
        document_rows(&facts, &beyond, objects.as_ref(), pages, &whole, &mut rows);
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
            let args = refused_args(reason, beyond(reach, window)?.report);
            rows.push(label(Text::message("fonts-refused", args)));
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
