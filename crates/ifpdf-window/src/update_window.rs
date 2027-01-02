//! The window of the updates:
//! the session's one state shown, each control running
//! its command. Closing it stops nothing. The buttons are made again only when they change, so
//! that a download's progress or a wait's seconds take no focus away.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ifpdf_ui::look;
use ifpdf_ui::look::color::LABEL;
use ifpdf_view_commands::log_rows::EVERY;
use ifpdf_view_commands::reopen::WRITING;
use ifpdf_view_commands::updates::{
    BrokenBy, Checks, UPDATE_CANCEL, UPDATE_CHECK, UPDATE_CHECKS, UPDATE_DOWNLOAD, UPDATE_INSTALL,
    UPDATE_PAUSE, UpdateState, UpdateStep,
};
use ifpdf_view_commands::{
    Error, Invocation, Language, Platform, Registrar, Session, TextKey, Texts,
};
use ifpdf_view_help::parse_entry;
use ifpdf_view_updates::replace::{Reason, Way};
use masonry::accesskit::{Live, Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, CollectionWidget, ErasedAction, LayoutCtx, MeasureCtx, NewWidget,
    PaintCtx, PropertiesRef, RegisterCtx, StyleProperty, Widget, WidgetId, WidgetTag,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::parley::{FontWeight, OverflowWrap};
use masonry::peniko::Color;
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{ContentColor, Gap, LineBreaking, Padding};
use masonry::widgets::{Button, ButtonPress, Flex, Label, ProgressBar};
use serde_json::json;
use tracing::{Span, trace_span};

use crate::content::SECONDARY;
use crate::view::Tree;
use crate::widgets::scroll::Scroll;

/// The window's size in logical pixels, and its least.
pub(crate) const SIZE: (f64, f64) = (CONTENT + 2.0 * MARGIN, 340.0);
pub(crate) const MIN_SIZE: (f64, f64) = (CONTENT + 2.0 * MARGIN, 240.0);

pub(crate) const MARGIN: f64 = look::size::WINDOW_MARGIN;
/// The widest row of buttons fits, 523 in Russian with GNOME's font.
///
const CONTENT: f64 = look::size::by_service(540.0);
pub(crate) const GAP: f64 = look::size::GAP;
pub(crate) const HEAD_SIZE: f32 = look::size::HEAD;
pub(crate) const TEXT_SIZE: f32 = look::size::TEXT_SERVICE;

const ROOT: WidgetTag<Flex> = WidgetTag::named("update root");
const SCROLL: WidgetTag<Scroll<Flex>> = WidgetTag::named("update scroll");
const BODY: WidgetTag<Flex> = WidgetTag::named("update body");
const BUTTONS: WidgetTag<Flex> = WidgetTag::named("update buttons");
const SPOKEN: WidgetTag<Spoken> = WidgetTag::named("update spoken");

/// What a control asks of the driver.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Asked {
    Run(Invocation),
    /// Run it, then close the window.
    RunAndClose(Invocation),
    /// Put it on the clipboard.
    Copy(String),
    /// Show the file in its folder.
    Show(PathBuf),
    /// Yes to the question of another window of this frame (`question.rs`).
    Yes,
    /// Don't Save, there.
    Drop,
    Close,
}

/// A line of the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Line {
    Head(String),
    Text(String),
    /// A note over the buttons that wants to be read.
    Note(String),
    /// How much of the package is there, 0 to 1.
    Progress(f64),
    /// The heading of the news, then each entry's title and text.
    News(String),
    Entry(String, String),
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Model {
    lines: Vec<Line>,
    /// The main one last.
    buttons: Vec<(String, Asked)>,
    /// What a screen reader says once this changes: the words with no seconds and with the
    /// progress at every tenth alone.
    spoken: String,
}

/// The news of an offer in a language: parsed once.
struct News {
    of: (String, u32, Language),
    entries: Vec<(String, String)>,
}

/// The window's own state.
pub(crate) struct State {
    shown: Option<Model>,
    bound: Vec<(WidgetId, Asked)>,
    news: Option<News>,
    /// When the seconds of a wait change.
    second: Option<Instant>,
    repaint: Option<Instant>,
}

/// The texts of the window: the tables, the language and what is said of the two builds.
struct Say<'a> {
    texts: &'a Texts,
    language: Language,
    args: Vec<(&'static str, String)>,
}

impl Say<'_> {
    fn say(&self, id: &str) -> String {
        self.key(&TextKey::message(id), &[])
    }

    fn with(&self, id: &str, name: &'static str, value: u64) -> String {
        self.key(&TextKey::message(id), &[(name, value.to_string())])
    }

    fn key(&self, key: &TextKey, more: &[(&'static str, String)]) -> String {
        let args = [self.args.as_slice(), more].concat();
        self.texts
            .get(&self.language, key, &args)
            .unwrap_or_default()
    }

    fn error(&self, why: &Error) -> String {
        self.key(&TextKey::error(why.code), &why.args)
    }
}

/// The entries of the offer dated above the running build. One that does not parse is a line in
/// the log, and the rest is shown.
fn news<'s>(session: &Session, running: u32, kept: &'s mut Option<News>) -> &'s [(String, String)] {
    let Some(offer) = session.update_offer() else {
        return &[];
    };
    let language = session.language();
    let of = (offer.version.clone(), offer.number, language.clone());
    let same = kept.as_ref().is_some_and(|news| news.of == of);
    if !same {
        let dated = offer.news.iter().filter(|entry| entry.dated.0 > running);
        let entries = dated.filter_map(|entry| {
            let parsed = parse_entry(&entry.name, &entry.text, Some(entry.dated.clone()));
            let parsed = parsed.inspect_err(|error| {
                tracing::warn!(
                    entry = entry.name,
                    ?error,
                    "an entry of the update is left out"
                );
            });
            let parsed = parsed.ok()?;
            Some(match language == Language::RUSSIAN {
                true => parsed.ru,
                false => parsed.en,
            })
        });
        let entries = entries.collect();
        *kept = Some(News { of, entries });
    }
    kept.as_ref().map_or(&[], |news| &news.entries)
}

fn bare(id: ifpdf_view_commands::CommandId) -> Asked {
    Asked::Run(Invocation::bare(id.as_str()))
}

/// Seconds left of a wait, a part of one counted as one.
fn seconds(at: Instant, now: Instant) -> u64 {
    let left = at.saturating_duration_since(now);
    left.as_secs() + u64::from(left.subsec_nanos() > 0)
}

/// The window of the session's state at `now`; `running` is the running build's number.
fn model(
    (session, registrar): (&Session, &Registrar),
    running: u32,
    kept: &mut Option<News>,
    now: Instant,
) -> Model {
    let say = Say {
        texts: registrar.text_tables(),
        language: session.language(),
        args: session.update_args(),
    };
    let text = |id: &str| Line::Text(say.say(id));
    let head = |id: &str| Line::Head(say.say(id));
    let again = |step: UpdateStep| match step {
        UpdateStep::Check => bare(UPDATE_CHECK),
        UpdateStep::Line => Asked::Run(Invocation {
            id: UPDATE_CHECK.as_str().to_string(),
            settings: json!({ "line": true }),
        }),
        UpdateStep::Download => bare(UPDATE_DOWNLOAD),
        UpdateStep::Open | UpdateStep::Install => bare(UPDATE_INSTALL),
    };
    let package = |buttons: &mut Vec<(String, Asked)>| {
        if let Some(package) = session.update_package() {
            buttons.push((say.say("update-show"), Asked::Show(package.to_path_buf())));
        }
    };
    let button = |id: &str, asked: Asked| (say.say(id), asked);
    let install = |id: &str, settings: serde_json::Value| {
        let id_of = UPDATE_INSTALL.as_str().to_string();
        let run = Invocation {
            id: id_of,
            settings,
        };
        button(id, Asked::Run(run))
    };
    let command = session.update_command();
    let copy = command
        .clone()
        .map(|command| button("update-copy", Asked::Copy(command)));
    let close = button("update-close", Asked::Close);
    let later = button("update-later", Asked::Close);
    let check = button("update-again", bare(UPDATE_CHECK));
    let offered = || vec![head("update-available"), text("update-available-more")];
    let size = session.update_offer().map_or(1, |offer| offer.file.size);
    let part = session.update_held() as f64 / size.max(1) as f64;
    let coming = || {
        vec![
            head("update-downloading"),
            Line::Progress(part),
            text("update-progress"),
        ]
    };
    let cancel = button("update-cancel", bare(UPDATE_CANCEL));

    // The system installs it, and has done so.
    let system = session.update_by_system();
    let installed = session.update_is_installed();
    let itself = session.update_replaces();
    let ready = head(match itself {
        true => "update-ready",
        false if installed => "update-installed",
        false => "update-downloaded",
    });
    let lost = || {
        let lost = session.not_kept();
        (!lost.is_empty()).then(|| {
            let lost = lost
                .iter()
                .map(|text| crate::content::text(say.texts, text));
            let lines: Vec<String> = [say.say("update-lost")].into_iter().chain(lost).collect();
            Line::Note(lines.join("\n"))
        })
    };
    // The sentence over that list points at it; with none, all opens again.
    let ready_more = |more: &str, lost: &str| match session.not_kept().is_empty() {
        true => text(more),
        false => text(lost),
    };

    // The source's button, when the program has its command.
    let of_source = |command: Option<&str>| {
        let mut specs = registrar.registry().specs();
        let spec = specs.find(|spec| Some(spec.id.as_str()) == command)?;
        let title = say.key(&TextKey::command_title(spec.id), &[]);
        Some((title, bare(spec.id)))
    };

    let mut spoken = None;
    let (lines, buttons) = match session.update_state() {
        UpdateState::Question => {
            let words = [
                say.say(session.update_checks_note()),
                session.update_sends(),
                say.say("update-question-where"),
            ];
            let answer = |id: &str, checks: Checks| {
                let id_of = UPDATE_CHECKS.as_str().to_string();
                let settings = json!({ "checks": checks });
                let run = Invocation {
                    id: id_of,
                    settings,
                };
                button(id, Asked::RunAndClose(run))
            };
            (
                vec![head("update-question"), Line::Text(words.join(" "))],
                vec![
                    answer("update-checks-manual", Checks::Manual),
                    answer("update-question-yes", Checks::Auto),
                ],
            )
        }
        UpdateState::Checking => {
            let stop = Asked::RunAndClose(Invocation::bare(UPDATE_CANCEL.as_str()));
            (
                vec![head("update-checking")],
                vec![button("update-stop", stop)],
            )
        }
        UpdateState::Current => (
            vec![head("update-current"), text("update-current-more")],
            vec![close],
        ),
        UpdateState::Unfit => (vec![text("update-unfit")], vec![close]),
        UpdateState::Needs => {
            let mut lines = offered();
            lines.push(Line::Note(say.say("update-needs")));
            (lines, vec![close])
        }
        UpdateState::Available => {
            let mut lines = offered();
            lines.extend(system.then(|| text("update-system-more")));
            let entries = news(session, running, kept);
            if !entries.is_empty() {
                lines.push(Line::News(say.say("update-news")));
                let entries = entries.iter().cloned();
                lines.extend(entries.map(|(title, text)| Line::Entry(title, text)));
            }
            let line = session.update_line();
            lines.extend(line.map(|line| Line::Note(line.to_string())));
            if system && session.update_may_ask() {
                lines.push(text("update-system-asks"));
            }
            lines.extend(session.update_hint().map(|id| Line::Note(say.say(id))));
            let press = match system {
                true => "update-system",
                false => "update-download",
            };
            (lines, vec![later, button(press, bare(UPDATE_DOWNLOAD))])
        }
        UpdateState::Unread => {
            let mut lines = offered();
            lines.push(Line::Note(say.say("update-unread")));
            let again = button("update-again", again(UpdateStep::Line));
            (lines, vec![later, again])
        }
        UpdateState::Asks {
            text: words,
            command,
            step,
        } => {
            let mut lines = match step {
                UpdateStep::Check => vec![head("update-unknown")],
                _ => offered(),
            };
            lines.push(Line::Note(words.clone()));
            let mut buttons = vec![later, button("update-again", again(*step))];
            buttons.extend(of_source(command.as_deref()));
            (lines, buttons)
        }
        UpdateState::Downloading => {
            let tenth = (part * 10.0) as u64 * 10;
            spoken = Some(format!("{}. {tenth}%", say.say("update-downloading")));
            let pause = button("update-pause", bare(UPDATE_PAUSE));
            (coming(), vec![cancel, pause])
        }
        UpdateState::Installing => {
            let tenth = (part * 10.0) as u64 * 10;
            let head = say.say("update-installing");
            spoken = Some(format!("{head}. {tenth}%"));
            (vec![Line::Head(head), Line::Progress(part)], vec![cancel])
        }
        UpdateState::Installed | UpdateState::Starting => {
            let more = ready_more("update-installed-more", "update-installed-lost");
            let mut lines = vec![ready, more];
            lines.extend(lost());
            let mut buttons = vec![later];
            if *session.update_state() == UpdateState::Installed {
                buttons.push(install("update-start-again", json!({})));
            }
            (lines, buttons)
        }
        UpdateState::Paused => {
            let mut lines = coming();
            lines.push(text("update-paused"));
            let on = button("update-continue", bare(UPDATE_DOWNLOAD));
            (lines, vec![cancel, on])
        }
        UpdateState::Broken { at, by } => {
            let mut lines = coming();
            let key = match by {
                BrokenBy::Connection => "update-broken",
                BrokenBy::Server => "update-unavailable",
                BrokenBy::Proxy => "update-proxy-later",
            };
            let wait = say.with(key, "number", seconds(*at, now));
            // The words before the seconds alone.
            spoken = wait.split_once('.').map(|(broken, _)| format!("{broken}."));
            lines.push(Line::Text(wait));
            let on = button("update-try-now", bare(UPDATE_DOWNLOAD));
            (lines, vec![cancel, on])
        }
        UpdateState::Busy => {
            let mut lines = offered();
            lines.push(Line::Note(say.say("update-busy")));
            let again = button("update-again", again(UpdateStep::Download));
            (lines, vec![close, again])
        }
        UpdateState::Downloaded { why, way } => {
            let mut lines = vec![ready];
            if let Way::ByHand(reason) = way {
                let reason = match reason {
                    Some(reason) => Some(say.say(hand(*reason))),
                    None => session.update_failure().map(|why| say.error(&why)),
                };
                lines.extend(reason.map(Line::Note));
                for (at, id) in ["first", "second", "third"].into_iter().enumerate() {
                    let step = say.say(&format!("update-step-{id}"));
                    lines.push(Line::Text(format!("{}. {step}", at + 1)));
                }
                lines.extend(command.clone().map(Line::Note));
            } else {
                lines.push(ready_more("update-ready-more", "update-ready-lost"));
            }
            lines.extend(lost());
            lines.extend(session.update_line().map(|line| Line::Note(line.into())));
            lines.extend(why.as_ref().map(|why| {
                Line::Note(format!(
                    "{}. {}",
                    say.say("update-check-failed"),
                    say.error(why)
                ))
            }));
            let asked = session.update_asked();
            lines.extend(asked.map(|(text, _)| Line::Note(text.to_string())));
            let of_source = asked.and_then(|(_, command)| of_source(command));
            let mut buttons = vec![later];
            match copy {
                _ if itself => {}
                // The row has no room for both, and the last button opens the package.
                _ if of_source.is_some() => {}
                Some(copy) => buttons.push(copy),
                None => package(&mut buttons),
            }
            let press = match itself {
                true => "update-restart",
                false => "update-install",
            };
            buttons.extend(of_source);
            buttons.push(install(press, json!({})));
            (lines, buttons)
        }
        UpdateState::Opening => (
            vec![head("update-file")],
            vec![button("update-stop", bare(UPDATE_CANCEL))],
        ),
        UpdateState::Working { work, only_close } => {
            let stop = json!({ "stop_work": true, "only_close": only_close });
            let ends = match itself {
                true => "update-stop-update",
                false if installed => "update-stop-update",
                false => "update-stop-work",
            };
            let wait = button("update-wait", bare(UPDATE_CANCEL));
            // An append hears no stop: there is nothing but to wait for it.
            let buttons = match *work == WRITING {
                true => vec![wait],
                false => vec![install(ends, stop), wait],
            };
            (vec![ready, Line::Note(say.say(work))], buttons)
        }
        UpdateState::Copies => (
            vec![ready, Line::Note(say.say("update-copies"))],
            vec![later, install("update-again", json!({}))],
        ),
        UpdateState::NoOpener => {
            let mut lines = vec![
                head("update-downloaded"),
                Line::Note(say.say("update-no-opener")),
            ];
            lines.extend(command.map(Line::Note));
            let mut buttons = vec![later];
            buttons.extend(copy);
            buttons.push(install("update-only-close", json!({ "only_close": true })));
            (lines, buttons)
        }
        UpdateState::Failed {
            step: UpdateStep::Install,
            why,
        } if system => {
            let mut lines = match installed {
                true => vec![ready],
                false => vec![head("update-install-failed"), text("update-in-place-open")],
            };
            lines.push(Line::Text(say.error(why)));
            let by_hand = Invocation {
                id: UPDATE_DOWNLOAD.as_str().to_string(),
                settings: json!({ "by_hand": true }),
            };
            let by_hand = button("update-by-hand", Asked::Run(by_hand));
            let again = button("update-again", again(UpdateStep::Download));
            (lines, vec![close, by_hand, again])
        }
        UpdateState::Failed {
            step: UpdateStep::Install,
            why,
        } => {
            let place = match session.update_not_back() {
                Some(old) => {
                    let path = old.path.display().to_string();
                    let args = [("old", old.version.clone()), ("path", path)];
                    Line::Text(say.key(&TextKey::message("update-not-back"), &args))
                }
                None => text("update-in-place-open"),
            };
            let why = Line::Text(say.error(why));
            let mut buttons = Vec::new();
            package(&mut buttons);
            buttons.push(close);
            buttons.push(button("update-again", again(UpdateStep::Install)));
            (vec![head("update-install-failed"), place, why], buttons)
        }
        UpdateState::Failed { step, why } => {
            let stage = match step {
                UpdateStep::Download => "update-download-failed",
                UpdateStep::Open => "update-open-failed",
                _ => "update-check-failed",
            };
            let why = Line::Text(say.error(why));
            let mut buttons = vec![close];
            package(&mut buttons);
            buttons.push(check);
            (vec![head(stage), text("update-in-place"), why], buttons)
        }
        // Not asked yet: a check given up elsewhere.
        _ => {
            let now = button("update-check-now", bare(UPDATE_CHECK));
            (vec![text("update-unknown")], vec![close, now])
        }
    };
    let out = |asked: &Asked| [Asked::Close, bare(UPDATE_CANCEL)].contains(asked);
    let row = row(buttons, session.shortcuts().platform(), out);
    with(lines, row, spoken)
}

/// The row of `buttons` in the platform's order. Theirs is that of macOS and GNOME, the act last; on
/// Windows it stands first, and the way `out` without an act last
/// (<https://learn.microsoft.com/en-us/windows/win32/uxguide/win-dialog-box>, "Present the
/// commit buttons in the following order").
pub(crate) fn row(
    mut buttons: Vec<(String, Asked)>,
    platform: Platform,
    out: impl Fn(&Asked) -> bool,
) -> Vec<(String, Asked)> {
    if platform == Platform::Windows {
        buttons.reverse();
        buttons.sort_by_key(|(_, asked)| out(asked));
    }
    buttons
}

/// Why a copy cannot replace itself, by its message.
fn hand(reason: Reason) -> &'static str {
    match reason {
        Reason::Moved => "update-hand-moved",
        Reason::Image => "update-hand-image",
        Reason::Download => "update-hand-download",
        Reason::Network => "update-hand-network",
        Reason::Locks => "update-hand-locks",
        Reason::Installer => "update-hand-installer",
        Reason::Folder => "update-hand-folder",
        Reason::Others => "update-hand-others",
        Reason::Permissions => "update-hand-permissions",
        Reason::Another => "update-hand-another",
    }
}

/// The window of `lines`, spoken as they stand unless `spoken` says it shorter.
pub(crate) fn with(
    lines: Vec<Line>,
    buttons: Vec<(String, Asked)>,
    spoken: Option<String>,
) -> Model {
    let spoken = spoken.unwrap_or_else(|| {
        let words = lines.iter().filter_map(|line| match line {
            Line::Head(text) | Line::Text(text) | Line::Note(text) => Some(text.as_str()),
            _ => None,
        });
        words.collect::<Vec<_>>().join("\n")
    });
    Model {
        lines,
        buttons,
        spoken,
    }
}

pub(crate) fn label(
    text: &str,
    (size, weight): (f32, FontWeight),
    color: Color,
) -> NewWidget<Label> {
    let text = look::label(text.to_string())
        .with_style(StyleProperty::FontSize(size))
        .with_style(StyleProperty::FontWeight(weight))
        .with_style(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
    let label = NewWidget::new(text).with_props(LineBreaking::WordWrap);
    match color == LABEL {
        true => label,
        false => label.with_props(ContentColor::new(color)),
    }
}

/// The widgets of a line, one under another.
fn widgets(line: &Line) -> Vec<NewWidget<dyn Widget>> {
    let plain = (TEXT_SIZE, FontWeight::NORMAL);
    let strong = (TEXT_SIZE, FontWeight::SEMI_BOLD);
    match line {
        Line::Head(text) => {
            let head = label(text, (HEAD_SIZE, FontWeight::SEMI_BOLD), LABEL);
            vec![head.erased()]
        }
        Line::Text(text) => vec![label(text, plain, SECONDARY).erased()],
        Line::Note(text) => vec![label(text, plain, LABEL).erased()],
        Line::Progress(part) => vec![NewWidget::new(ProgressBar::new(Some(*part))).erased()],
        Line::News(title) => vec![label(title, strong, LABEL).erased()],
        Line::Entry(title, text) => vec![
            label(title, strong, LABEL).erased(),
            label(text, plain, SECONDARY).erased(),
        ],
    }
}

/// The window's root with nothing in it yet: the first refresh fills it. Made at `now`, it asks
/// its repaint (`fronted`).
pub(crate) fn root(now: Instant) -> (NewWidget<Flex>, State) {
    let body = Flex::column().cross_axis_alignment(CrossAxisAlignment::Stretch);
    let body = NewWidget::new(body)
        .with_tag(BODY)
        .with_props(Gap::new(GAP.px()));
    let body = Scroll::new(body).at_most(CONTENT);
    let buttons = NewWidget::new(Flex::row())
        .with_tag(BUTTONS)
        .with_props(Gap::new(GAP.px()));
    let root = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with(NewWidget::new(body).with_tag(SCROLL), 1.0)
        .with_fixed(NewWidget::new(Spoken(String::new())).with_tag(SPOKEN))
        .with_fixed(buttons);
    let root = NewWidget::new(root)
        .with_tag(ROOT)
        .with_props((Padding::all(MARGIN.px()), Gap::new(GAP.px())));
    let state = State {
        shown: None,
        bound: Vec::new(),
        news: None,
        second: None,
        repaint: Some(now + EVERY),
    };
    (root, state)
}

/// The window shown as the session stands at `now`.
pub(crate) fn refresh(
    tree: &mut impl Tree,
    state: &mut State,
    of: (&Session, &Registrar),
    running: u32,
    now: Instant,
) {
    let model = model(of, running, &mut state.news, now);
    state.second = match of.0.update_state() {
        UpdateState::Broken { at, .. } if *at > now => {
            let whole = Duration::from_secs(seconds(*at, now).saturating_sub(1));
            at.checked_sub(whole)
        }
        _ => None,
    };
    show(tree, state, model);
}

/// Shows `model` in the window: only what changed is made again.
pub(crate) fn show(tree: &mut impl Tree, state: &mut State, model: Model) {
    let shown = state.shown.as_ref();
    if shown.is_none_or(|shown| shown.lines != model.lines) {
        tree.edit(BODY, |mut body| {
            Flex::clear(&mut body);
            for widget in model.lines.iter().flat_map(widgets) {
                Flex::add_fixed(&mut body, widget);
            }
        });
    }
    if shown.is_none_or(|shown| shown.buttons != model.buttons) {
        let mut bound = Vec::new();
        tree.edit(BUTTONS, |mut buttons| {
            Flex::clear(&mut buttons);
            Flex::add_spacer(&mut buttons, 1.0);
            for (text, asked) in &model.buttons {
                let text = look::label(text.clone()).with_style(StyleProperty::FontSize(TEXT_SIZE));
                let button = NewWidget::new(Button::new(NewWidget::new(text)));
                bound.push((button.id(), asked.clone()));
                Flex::add_fixed(&mut buttons, button);
            }
        });
        state.bound = bound;
    }
    if shown.is_none_or(|shown| shown.spoken != model.spoken) {
        tree.edit(SPOKEN, |mut spoken| {
            spoken.widget.0.clone_from(&model.spoken);
            spoken.ctx.request_accessibility_update();
        });
    }
    state.shown = Some(model);
}

/// A control's action.
pub(crate) fn act(state: &State, (widget, action): (WidgetId, &ErasedAction)) -> Option<Asked> {
    let bound = state.bound.iter().find(|(id, _)| *id == widget);
    (action.is::<ButtonPress>()).then(|| Some(bound?.1.clone()))?
}

/// The window made, focused or fronted at `now`: one repaint asked `EVERY` later (as the About
/// window's).
pub(crate) fn fronted(state: &mut State, now: Instant) {
    state.repaint = Some(now + EVERY);
}

/// The window's repaint asked once it is due at `now` (`fronted`).
pub(crate) fn repaint(tree: &mut impl Tree, state: &mut State, now: Instant) {
    if state.repaint.is_some_and(|at| at <= now) {
        state.repaint = None;
        tree.edit(ROOT, |mut root| root.ctx.request_render());
    }
}

/// When the window asks a round with no event of its own: its repaint, the next second of a wait.
pub(crate) fn wake(state: &State) -> Option<Instant> {
    state.repaint.into_iter().chain(state.second).min()
}

/// The window's title in `language`.
pub(crate) fn title(texts: &Texts, language: &Language) -> String {
    (texts.get(language, &TextKey::message("update-title"), &[])).unwrap_or_default()
}

/// The package this copy of the program came in; none for any other copy.
pub(crate) fn system(identity: &crate::Identity) -> Option<ifpdf_view_updates::System> {
    use ifpdf_view_updates::System;
    if cfg!(target_os = "macos") {
        let program = std::env::current_exe().ok()?;
        in_bundle(&program).then_some(System::MacosUniversal)
    } else if cfg!(windows) {
        cfg!(target_arch = "x86_64").then_some(System::WindowsX64)
    } else {
        if let Ok(info) = std::fs::read_to_string("/.flatpak-info") {
            return of_flatpak(&info, identity).then_some(System::LinuxX64Flatpak);
        }
        #[cfg(target_os = "linux")]
        if let Some(folder) = std::env::current_exe().ok()?.parent() {
            let marker = ifpdf_view_updates::replace::archive::Marker::of(folder)?;
            let ours =
                marker.product == identity.id && marker.system == System::LinuxX64Archive.name();
            return ours.then_some(System::LinuxX64Archive);
        }
        None
    }
}

/// Whether `program` is the one of a bundle: `<name>.app/Contents/MacOS/<program>`.
fn in_bundle(program: &Path) -> bool {
    let mut above = program.ancestors().skip(1);
    let named = |path: Option<&Path>, name: &str| path.is_some_and(|path| path.ends_with(name));
    named(above.next(), "MacOS")
        && named(above.next(), "Contents")
        && (above.next()).is_some_and(|app| app.extension().is_some_and(|end| end == "app"))
}

/// Whether `/.flatpak-info` is of this program: `name` in its section `[Application]` is the ID the
/// system knows it by, not [`crate::Identity::id`]
/// (flatpak-metadata(5), <https://docs.flatpak.org/en/latest/flatpak-command-reference.html>).
fn of_flatpak(info: &str, identity: &crate::Identity) -> bool {
    let Some(id) = identity.app_id else {
        return false;
    };
    let mut lines = info.lines().map(str::trim);
    lines.any(|line| line == "[Application]")
        && (lines.take_while(|line| !line.starts_with('[')))
            .any(|line| line.strip_prefix("name=") == Some(id))
}

/// Tells its words to a screen reader when they change, and shows nothing. They are its node's name: of
/// a live node the systems announce the name, not the value.
pub(crate) struct Spoken(pub(crate) String);

impl Spoken {
    /// Tells `words`, the same ones as before too: only a name that changes is announced, and a blank at
    /// its end is heard by nobody.
    pub(crate) fn say(this: &mut masonry::core::WidgetMut<'_, Self>, mut words: String) {
        if this.widget.0 == words {
            words.push(' ');
        }
        this.widget.0 = words;
        this.ctx.request_accessibility_update();
    }

    /// Takes `words` back, if they are what it last told: they hold no more, and a screen reader that
    /// comes to the window would read them as part of it.
    pub(crate) fn drop(this: &mut masonry::core::WidgetMut<'_, Self>, words: &str) {
        if this.widget.0.trim_end() == words.trim_end() {
            this.widget.0.clear();
            this.ctx.request_accessibility_update();
        }
    }
}

impl Widget for Spoken {
    type Action = ();

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        Length::ZERO
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::Status
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_live(Live::Polite);
        if !self.0.is_empty() {
            node.set_label(self.0.clone());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Spoken", id = id.trace())
    }
}

#[cfg(test)]
#[path = "update_window_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
mod width_tests {
    use std::time::Instant;

    use masonry::widgets::Flex;
    use masonry_testing::TestHarness;

    use super::{BODY, CONTENT, Line, Model, SCROLL, SIZE, root, show};
    use crate::testing::{default_property_set, on_ground};

    /// The window `times` as wide as at first, showing `lines`.
    fn window(times: f64, lines: Vec<Line>) -> TestHarness<Flex> {
        let (root, mut state) = root(Instant::now());
        let mut params = on_ground();
        params.window_size = ((SIZE.0 * times) as u32, SIZE.1 as u32).into();
        let mut harness = TestHarness::create_with(default_property_set(), root, params);
        let model = Model {
            lines,
            buttons: Vec::new(),
            spoken: String::new(),
        };
        show(&mut harness, &mut state, model);
        harness
    }

    fn words() -> String {
        "A line of the window that is longer than its content is wide, ".repeat(2)
    }

    /// in a window wider than the content a text that wraps has the room of its lines: no
    /// row lies on the next one, and none is wider than the content.
    #[test]
    fn a_wide_window_keeps_the_rows_apart() {
        let next = Line::Text("The next one".to_string());
        let harness = window(1.4, vec![Line::Text(words()), next]);
        crate::testing::rows_apart(&harness, BODY);
        let body = harness.get_widget(BODY).ctx().border_box();
        assert_eq!(body.width(), CONTENT);
    }

    /// What's New longer than the window ends before the bar.
    #[test]
    fn nothing_lies_under_the_bar() {
        let harness = window(1.0, vec![Line::Entry("Fixed".to_string(), words()); 12]);
        crate::widgets::scroll::clear_of_bar(&harness, SCROLL);
    }
}
