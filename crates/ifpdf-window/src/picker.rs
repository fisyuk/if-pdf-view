//! The color picker's state, the Window's, not the session's:
//! the ink, its current color, the new color with its hue, saturation and value, the fields'
//! model and texts, whether anything changed since it opened. Each change tries what OK would leave:
//! the color, the kind and the percent;
//! OK gives its one command, Cancel none. No toolkit
//! here: the widget (`widgets/picker.rs`) sends [`PickerInput`]s and draws [`PickerShown`].
//! the pending kind with its list, open or closed, and
//! the pending place in the print order, which is not tried; both apply at OK, the kind first, then
//! the color, then the place. the substrate's picker, its pending
//! kind of the three and its color, applied at OK only.
//! the pending printing method with its list, which may bring
//! the pending kind; OK applies the method, then the kind, the color and the place.
//! a mark's picker, its ready colors, each set by
//! one click that closes it; any other at OK, no live trial. What it sets, it is told
//! (`Session::mark_pick`). opened from the
//! options bar's swatch, it stands under the swatch ([`PickerShown::corner`]); so it does opened from
//! a swatch of a panel's own window, in that window ([`PickerShown::own`]).
//! the pending percent of a Semi-opaque ink, a field
//! where an extension lets it be set; the number is tried as the color is, and OK gives it by the
//! command that extension named.

use ifpdf_view_commands::{
    APP_SETTINGS, DisplayColor, INK_COLOR_LAB, INK_COLOR_RGB, INK_KIND, INK_METHOD, INK_ORDER_MOVE,
    Inks, Invocation, MARK_PICKER, MarkColor, MarkPick, MethodName, OpacityField,
    SUBSTRATE_COLOR_LAB, SUBSTRATE_COLOR_RGB, SUBSTRATE_KIND, SUBSTRATE_RESET, Session, ShownKind,
    Text, TextKey, ValueSource, ViewSubstrate, WindowId, opacity_at, source_words,
};
use ifpdf_view_drawing::{InkKind, Overlay, SubstrateKind};
use serde_json::json;

use crate::content;

/// The place of the Opacity row's field among the picker's: after the three of the color.
pub(crate) const OPACITY: usize = 3;
/// The percent of an ink that has none, picked Semi-opaque.
const HALF: u8 = 50;

/// The color field's sides and the hue strip's height, logical pixels.
pub(crate) const FIELD: (f64, f64) = (200.0, 160.0);

/// The fields' model: R, G, B as integers, or L, a, b at one decimal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Model {
    #[default]
    Rgb,
    Lab,
}

/// Whose color the picker sets.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Form {
    Ink,
    /// The substrate's, its pending kind.
    Substrate(SubstrateKind),
    /// A mark's.
    Mark(MarkPick),
}

/// An input of the picker: the swatch opening it, or its widget's action.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PickerInput {
    /// The ink's swatch clicked; `top` is its row's top in the window.
    Open {
        ink: String,
        top: f64,
    },
    /// The substrate's swatch clicked; `top` is its row's top in the window.
    OpenSubstrate {
        top: f64,
    },
    /// A mark's swatch clicked: the command that sets its color, without the color; `top` is its
    /// row's top in the window. From the options bar, `corner` is the swatch's lower left
    /// in the window. From a panel's own window, `panel`, both are of the swatch
    /// in that window.
    OpenMark {
        command: Invocation,
        top: f64,
        corner: Option<[f64; 2]>,
        panel: Option<&'static str>,
    },
    /// A ready color of a mark's picker clicked, by its place.
    Ready(usize),
    /// A press or drag in the color field, in its own coordinates (200 × 160).
    Field {
        x: f64,
        y: f64,
    },
    /// A press or drag in the hue strip, down from its top (160).
    Hue {
        y: f64,
    },
    /// A field's text applied: the focus left it.
    Text {
        index: usize,
        text: String,
    },
    /// Enter in a field: its text applied, then OK.
    Entered {
        index: usize,
        text: String,
    },
    Switch(Model),
    Reset,
    Ok,
    Cancel,
    /// A press on the Kind button: the list opened, or closed when open.
    KindList,
    /// A kind of the open list pressed: the pending kind, the list closed.
    Kind(ShownKind),
    /// A substrate kind of the open list pressed: the pending kind, the list closed.
    SubstrateKind(SubstrateKind),
    /// Up (`false`) or Down (`true`) on the focused Kind button: the pending kind stepped.
    KindStep(bool),
    /// A press on the Printing method button: its list opened, or closed when open.
    MethodList,
    /// A row of the open method list pressed, from the top: Not Set, the methods, then
    /// "Printing Methods…"; the list closed.
    Method(usize),
    /// Up (`false`) or Down (`true`) on the focused method button: the pending method stepped.
    MethodStep(bool),
    /// Up or Down in the Opacity row's field, by the greater step or not: from the `text` typed and
    /// not yet applied, where it is a number, else from the pending one.
    OpacityStep {
        up: bool,
        greater: bool,
        text: Option<String>,
    },
    /// A press elsewhere while the list is open, or Escape: the list closed.
    CloseList,
    /// ▲ or ▼: the pending place one earlier or later.
    Earlier,
    Later,
}

/// What the picker shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PickerShown {
    /// The opening's number: another opening makes a new widget.
    pub opening: u64,
    pub ink: String,
    /// The ink row's top in the window.
    pub top: f64,
    /// Opened from the options bar's swatch: the swatch's lower left in the window, the box's top
    /// left then, moved only to stay inside the window.
    pub corner: Option<[f64; 2]>,
    /// Opened from a panel's own window, where it stands then; none: in the document window.
    pub own: Option<OwnSwatch>,
    /// The ink's color when the picker opened: the display color when changed, else its own.
    pub current: Option<[u8; 3]>,
    pub new: [u8; 3],
    /// The new color's hue (degrees), saturation and value.
    pub hsv: [f64; 3],
    pub model: Model,
    pub fields: [String; 3],
    /// Fields whose text is not a number in range: outlined red, OK does nothing.
    pub invalid: [bool; 3],
    /// The pending kind.
    pub kind: ShownKind,
    /// The rows of the Kind list, of an ink's picker; empty in the others.
    pub kinds: Vec<ShownKind>,
    /// Of an ink's picker in the Simulation mode, the Opacity row: the percent OK would leave of
    /// a Semi-opaque kind, else no number; its source is the kind's.
    pub opacity: Option<Option<u8>>,
    /// The field that stands in that row for its number, where the kind is Semi-opaque and an
    /// extension lets the number be set.
    pub entry: Option<OpacityEntry>,
    /// Whether the Kind list is open.
    pub listing: bool,
    /// The pending place in the print order, 1-based, of `count` listed inks.
    pub place: usize,
    pub count: usize,
    pub form: Form,
    /// The sources of the pending kind, place and method; empty but in an ink's
    /// picker.
    pub sources: [Text; 3],
    /// The pending method's name, or "Not Set"; empty but in an ink's picker, as are
    /// `methods` and `marked`.
    pub method: Text,
    /// The method list's rows: Not Set, the methods, then "Printing Methods…".
    pub methods: Vec<Text>,
    /// The pending method's row in the list; `None` where it has none.
    pub marked: Option<usize>,
    /// Whether the method list is open.
    pub method_listing: bool,
}

/// The swatch of a panel's own window that opened a mark's picker.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OwnSwatch {
    pub panel: &'static str,
    /// The color's command as the swatch names it ([`mark_command`]): the picker closes once no
    /// swatch of the window does.
    pub command: Invocation,
}

/// The Opacity row's field.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OpacityEntry {
    pub text: String,
    /// The text is no number from 1 to 99: outlined red, OK does nothing.
    pub invalid: bool,
    /// The note of the extension that lets the number be set.
    pub tip: Option<Text>,
}

/// The command a run of [`MARK_PICKER`] names, a swatch's: the color's command with its settings
/// but the color; `None` for any other run.
pub(crate) fn mark_command(run: &Invocation) -> Option<Invocation> {
    if run.id != MARK_PICKER {
        return None;
    }
    Some(Invocation {
        id: run.settings.get("id")?.as_str()?.to_string(),
        settings: run.settings.get("settings")?.clone(),
    })
}

/// No source: the substrate's or a mark's picker, or a picker before its sources are known.
fn no_sources() -> [Text; 3] {
    std::array::from_fn(|_| no_text())
}

/// The empty text.
fn no_text() -> Text {
    Text::Plain(String::new())
}

/// A text of the picker's by its message's id.
fn message(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

/// What an input leaves: the picker open, or closed with OK's commands in order.
#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    Stay,
    /// The picker stays open and this runs: the settings, from the method list.
    Run(Invocation),
    Close(Vec<Invocation>),
}

/// A printing method picked in the picker.
#[derive(Clone, Debug, PartialEq)]
enum MethodPick {
    /// A row of the list: a method, or Not Set.
    Named(Option<MethodName>),
    /// Reset: the file's method.
    File,
}

/// What the picker keeps of an ink's percent.
#[derive(Default)]
struct Number {
    /// The extension the field was asked of; none while there was nobody to ask. The answer is
    /// kept as it is, a field or nothing, until another would answer.
    asked: Option<&'static str>,
    field: Option<OpacityField>,
    /// The percent typed or stepped to.
    typed: Option<u8>,
    /// A text applied that is no percent.
    wrong: Option<String>,
}

impl Number {
    /// Nothing typed any more.
    fn forget(&mut self) {
        self.typed = None;
        self.wrong = None;
    }
}

/// What OK gives an ink's kind and percent.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sent {
    /// By `ink.kind`.
    Kind(ShownKind),
    /// A percent of one's own, by the extension's command.
    Percent(u8),
}

/// The percent a text of the Opacity row's field says: a whole number from 1 to 99, for 0 is
/// Normal and 100 Opaque.
fn percent_of(text: &str) -> Option<u8> {
    let number = text.trim().parse::<u8>().ok();
    number.filter(|number| (1..=99).contains(number))
}

/// The picker of one window.
pub(crate) struct PickerState {
    shown: PickerShown,
    /// Anything changed since it opened: a press in the field or strip, a field edited, Reset.
    changed: bool,
    /// The ink's picker keeps only what was picked in it: the rest is
    /// read from the view's inks in every round.
    picked_kind: Option<ShownKind>,
    picked_place: Option<usize>,
    picked_method: Option<MethodPick>,
    /// Reset was pressed: the file's method, and no kind of the user's own.
    reset: bool,
    /// The method was picked after the kind: what it brings goes over that kind.
    method_last: bool,
    /// The methods the list offers, without "Not Set".
    choices: Vec<MethodName>,
    /// The substrate's picker: the substrate when it opened.
    substrate: Option<ViewSubstrate>,
    number: Number,
    /// What the page tries ([`PickerState::trying`]), of the last refresh.
    tried: Option<(InkKind, u8)>,
    /// The Lab somebody gave, that the picker opened with or that was typed last, and its sRGB:
    /// the square's color alone does not tell it.
    given: Option<([f32; 3], [u8; 3])>,
}

/// The sRGB of a hue (degrees), saturation and value, each channel rounded.
pub(crate) fn rgb_of([h, s, v]: [f64; 3]) -> [u8; 3] {
    let c = v * s;
    let sector = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (sector % 2.0 - 1.0).abs());
    let (r, g, b) = match sector as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|channel| ((channel + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// The hue, saturation and value of an 8-bit sRGB color; a gray keeps `hue`.
pub(crate) fn hsv_of(rgb: [u8; 3], hue: f64) -> [f64; 3] {
    let [r, g, b] = rgb.map(|channel| f64::from(channel) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let s = if max > 0.0 { d / max } else { 0.0 };
    let h = if d == 0.0 {
        hue
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    [h, s, max]
}

/// A Lab value at one decimal, as a field shows it (no "-0.0"), with the sign of the interface's
/// language.
fn one_decimal(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    let text = format!("{:.1}", if rounded == 0.0 { 0.0 } else { rounded });
    content::language().numbers(&text)
}

impl PickerState {
    /// The picker of `ink` in `window`, its row's top at `top`; `None` with no such ink.
    pub(crate) fn open(
        session: &Session,
        window: WindowId,
        ink: &str,
        top: f64,
        opening: u64,
    ) -> Option<PickerState> {
        let inks = session.view(window)?.inks();
        inks.find(ink)?;
        let display = inks.color(ink);
        // The display color when changed, else the own color: the shade near the substrate.
        let current = display.map(DisplayColor::rgb).or(inks.own_color(ink).0);
        let kind = inks.shown_kind(ink);
        let list = inks.list();
        let place = list.iter().position(|listed| listed.name == ink)? + 1;
        let new = current.unwrap_or([255, 255, 255]);
        let model = match display {
            Some(DisplayColor::Lab { .. }) => Model::Lab,
            _ => Model::Rgb,
        };
        let mut picker = PickerState {
            shown: PickerShown {
                opening,
                ink: ink.to_string(),
                top,
                corner: None,
                own: None,
                current,
                new,
                hsv: hsv_of(new, 0.0),
                model,
                fields: Default::default(),
                invalid: [false; 3],
                kind,
                kinds: Vec::new(),
                opacity: None,
                entry: None,
                listing: false,
                place,
                count: list.len(),
                form: Form::Ink,
                sources: no_sources(),
                method: no_text(),
                methods: Vec::new(),
                marked: None,
                method_listing: false,
            },
            changed: false,
            picked_kind: None,
            picked_place: None,
            picked_method: None,
            reset: false,
            method_last: false,
            choices: Vec::new(),
            substrate: None,
            number: Number::default(),
            tried: None,
            given: None,
        };
        match display {
            Some(DisplayColor::Lab { lab, .. }) => picker.give(*lab),
            _ => picker.fields_of_new(session, window),
        }
        picker.refresh(session, window);
        Some(picker)
    }

    /// The ink's pending method, kind and place: the picked one, else
    /// what `Inks` has now; then their sources, "changed" while the pending value differs
    /// from its source's, and the method list's rows. Whether anything shown changed.
    pub(crate) fn refresh(&mut self, session: &Session, window: WindowId) -> bool {
        if self.shown.form != Form::Ink {
            return false;
        }
        let Some(inks) = session.view(window).map(|view| view.inks()) else {
            return false;
        };
        let before = self.shown.clone();
        let by = session.opacity_by(window);
        if self.number.asked != by {
            self.number.asked = by;
            self.number.field = session.opacity_field(window, &self.shown.ink);
        }
        let choices = session.method_choices(window);
        // One's own method may be removed while the picker is open.
        if let Some(MethodPick::Named(Some(method))) = &self.picked_method
            && !choices.contains(method)
        {
            self.picked_method = None;
            self.method_last = false;
        }
        let ink = &self.shown.ink;
        let list = inks.list();
        let at = list.iter().position(|listed| listed.name == *ink);
        let count = list.len();
        let pending = self.pending_method(inks);
        let kind = self.pending_kind(inks);
        let semi = kind == ShownKind::SemiOpaque;
        if !semi || self.number.field.is_none() {
            self.number.forget();
        }
        if let Some(at) = at {
            self.shown.count = count;
            self.shown.place = self.picked_place.unwrap_or(at + 1).min(count);
        }
        self.shown.kind = kind;
        self.shown.kinds = self.kind_choices(inks);
        // The value OK would leave: by the command it sends, else the one the ink has.
        let ink = &self.shown.ink;
        let after = match self.sent(inks) {
            // Semi-opaque drops the user's own value: the source's is the ink's.
            Some(Sent::Kind(ShownKind::SemiOpaque)) => None,
            Some(Sent::Kind(kind)) => Some((kind.ink_kind(), kind.ink_kind().opacity())),
            Some(Sent::Percent(percent)) => Some((InkKind::Opaque, opacity_at(percent))),
            None => inks.user_value(ink),
        };
        let (value, percent, source, opacity) = inks.value_after(ink, pending.as_ref(), after);
        let of_kind = source_words(source, opacity);
        let number = semi.then_some(percent);
        self.shown.opacity = (inks.overlay() == Overlay::Simulation).then_some(number);
        let Number { field, wrong, .. } = &self.number;
        self.shown.entry = field.as_ref().filter(|_| semi).map(|field| OpacityEntry {
            text: wrong.clone().unwrap_or_else(|| percent.to_string()),
            invalid: wrong.is_some(),
            tip: field.tip.clone(),
        });
        let other = value != inks.value(ink, inks.overlay());
        self.tried = (self.shown.entry.is_some() || other).then_some(value);
        let file = inks.file_method(ink);
        let of_method = match (pending == file, &file) {
            (true, Some(_)) => ValueSource::File,
            (true, None) => ValueSource::Default,
            (false, _) => ValueSource::Changed,
        };
        self.shown.sources = [
            of_kind,
            source_words(inks.place_source(ink, self.shown.place), None),
            source_words(of_method, None),
        ];
        self.shown.method =
            (pending.as_ref()).map_or_else(|| message("method-not-set"), MethodName::text);
        self.shown.marked = match &pending {
            None => Some(0),
            Some(method) => choices
                .iter()
                .position(|one| one == method)
                .map(|at| at + 1),
        };
        self.shown.methods = std::iter::once(message("method-not-set"))
            .chain(choices.iter().map(MethodName::text))
            .chain([message("picker-manage-methods")])
            .collect();
        self.choices = choices;
        self.shown != before
    }

    /// The method OK would give the ink: the one picked, the file's after Reset, else the ink's.
    fn pending_method(&self, inks: &Inks) -> Option<MethodName> {
        match &self.picked_method {
            Some(MethodPick::Named(method)) => method.clone(),
            Some(MethodPick::File) => inks.file_method(&self.shown.ink),
            None => inks.method(&self.shown.ink),
        }
    }

    /// The kind OK would give the ink, the first that applies: a kind picked here,
    /// unless the method picked after it brings one; what the method picked here brings, never
    /// over a Technical or Varnish by hand; the user's own kind, unless Reset was pressed; what
    /// the sources give under the pending method.
    fn pending_kind(&self, inks: &Inks) -> ShownKind {
        let ink = &self.shown.ink;
        let own = (!self.reset).then(|| inks.user_kind(ink)).flatten();
        let hand = self.picked_kind.or(own);
        let pending = self.pending_method(inks);
        let (under, source) = inks.shown_kind_under(ink, pending.as_ref());
        let brought = (self.picked_method.is_some()
            && source == ValueSource::Method
            && !matches!(hand, Some(ShownKind::Technical | ShownKind::Varnish)))
        .then_some(under);
        // A pick of Semi-opaque stands while the list has it.
        let picked = (self.picked_kind).filter(|kind| self.kind_choices(inks).contains(kind));
        match picked {
            Some(picked) if !(self.method_last && brought.is_some()) => picked,
            _ => brought.or(own).unwrap_or(under),
        }
    }

    /// The kinds the list offers now.
    fn kind_choices(&self, inks: &Inks) -> Vec<ShownKind> {
        let method = self.pending_method(inks);
        let door = self.number.field.is_some();
        inks.kind_choices(&self.shown.ink, method.as_ref(), door, self.reset)
    }

    /// The percent pending of a Semi-opaque kind, the first that
    /// applies: the one typed; what the method picked here brings; the user's own in force, unless
    /// Reset was pressed; the sources' under the pending method; a half.
    fn pending_percent(&self, inks: &Inks) -> u8 {
        let ink = &self.shown.ink;
        let method = self.pending_method(inks);
        let semi = ShownKind::SemiOpaque;
        let (under, source) = inks.shown_kind_under(ink, method.as_ref());
        let brought =
            self.picked_method.is_some() && source == ValueSource::Method && under == semi;
        let own = (!self.reset && !brought && inks.user_kind(ink) == Some(semi))
            .then(|| inks.user_value(ink))
            .flatten();
        let has = own.is_some() || under == semi;
        let below = || has.then(|| inks.value_after(ink, method.as_ref(), own).1);
        self.number.typed.or_else(below).unwrap_or(HALF)
    }

    /// What OK sends of the pending kind and percent: nothing
    /// where the ink then has them, unless Reset finds a value of the user's own, one hidden under
    /// an equal source too; a percent other than the sources' is the extension's to set.
    fn sent(&self, inks: &Inks) -> Option<Sent> {
        let ink = &self.shown.ink;
        let own = inks.user_value(ink);
        // Where OK sends no `ink.method`, the pending method is the ink's.
        let method = self.pending_method(inks);
        let under = inks.shown_kind_under(ink, method.as_ref()).0;
        let has = inks.user_kind(ink).unwrap_or(under);
        let kind = self.pending_kind(inks);
        let percent = (kind == ShownKind::SemiOpaque).then(|| self.pending_percent(inks));
        let is = |own| percent.is_none_or(|it| it == inks.value_after(ink, method.as_ref(), own).1);
        if kind == has && is(own) && !(self.reset && own.is_some()) {
            return None;
        }
        Some(match percent {
            Some(percent) if under != kind || !is(None) => Sent::Percent(percent),
            _ => Sent::Kind(kind),
        })
    }

    /// The kind and the opacity the page tries: those OK would leave, while they are not the ones in
    /// force or the percent's field is in the row.
    pub(crate) fn trying(&self) -> Option<(InkKind, u8)> {
        self.tried
    }

    /// The substrate's picker in `window`, its row's top at `top`; `None` with no
    /// document.
    pub(crate) fn open_substrate(
        session: &Session,
        window: WindowId,
        top: f64,
        opening: u64,
    ) -> Option<PickerState> {
        let view = session.view(window)?;
        view.document()?;
        let substrate = view.substrate();
        let current = substrate.color.rgb();
        let model = match substrate.color {
            DisplayColor::Lab { .. } => Model::Lab,
            DisplayColor::Rgb(_) => Model::Rgb,
        };
        let mut picker = PickerState {
            shown: PickerShown {
                opening,
                ink: String::new(),
                top,
                corner: None,
                own: None,
                current: Some(current),
                new: current,
                hsv: hsv_of(current, 0.0),
                model,
                fields: Default::default(),
                invalid: [false; 3],
                kind: ShownKind::Normal,
                kinds: Vec::new(),
                opacity: None,
                entry: None,
                listing: false,
                place: 0,
                count: 0,
                form: Form::Substrate(substrate.kind),
                sources: no_sources(),
                method: no_text(),
                methods: Vec::new(),
                marked: None,
                method_listing: false,
            },
            changed: false,
            picked_kind: None,
            picked_place: None,
            picked_method: None,
            reset: false,
            method_last: false,
            choices: Vec::new(),
            substrate: Some(substrate),
            number: Number::default(),
            tried: None,
            given: None,
        };
        match substrate.color {
            DisplayColor::Lab { lab, .. } => picker.give(lab),
            DisplayColor::Rgb(_) => picker.fields_of_new(session, window),
        }
        Some(picker)
    }

    /// The picker of a mark's color, which `command` sets, its row's top at `top`, or at
    /// the bar's swatch's `corner`; `None` where the mark is not there. It needs no
    /// document: the tool can be on without one.
    pub(crate) fn open_mark(
        session: &Session,
        window: WindowId,
        command: &Invocation,
        (top, corner, panel): (f64, Option<[f64; 2]>, Option<&'static str>),
        opening: u64,
    ) -> Option<PickerState> {
        let pick = session.mark_pick(command)?;
        let color = pick.color.rgb();
        let mut picker = PickerState {
            shown: PickerShown {
                opening,
                ink: String::new(),
                top,
                corner,
                own: panel.map(|panel| OwnSwatch {
                    panel,
                    command: command.clone(),
                }),
                current: Some(color),
                new: color,
                hsv: hsv_of(color, 0.0),
                model: Model::Rgb,
                fields: Default::default(),
                invalid: [false; 3],
                kind: ShownKind::Normal,
                kinds: Vec::new(),
                opacity: None,
                entry: None,
                listing: false,
                place: 0,
                count: 0,
                form: Form::Mark(pick),
                sources: no_sources(),
                method: no_text(),
                methods: Vec::new(),
                marked: None,
                method_listing: false,
            },
            changed: false,
            picked_kind: None,
            picked_place: None,
            picked_method: None,
            reset: false,
            method_last: false,
            choices: Vec::new(),
            substrate: None,
            number: Number::default(),
            tried: None,
            given: None,
        };
        picker.fields_of_new(session, window);
        Some(picker)
    }

    pub(crate) fn form(&self) -> &Form {
        &self.shown.form
    }

    pub(crate) fn shown(&self) -> &PickerShown {
        &self.shown
    }

    pub(crate) fn ink(&self) -> &str {
        &self.shown.ink
    }

    /// Takes `lab` as given for the new color, and shows it.
    fn give(&mut self, lab: [f32; 3]) {
        self.given = Some((lab, self.shown.new));
        self.shown.fields = lab.map(one_decimal);
    }

    /// The Lab of the new color: the one given for it; else, for the ink's own color in the kind
    /// pending, the ink's; else that of its sRGB. The square's Lab in place of the first two would
    /// be a color nobody picked.
    fn lab_of_new(&self, session: &Session, window: WindowId) -> Option<[f32; 3]> {
        let new = self.shown.new;
        let given = self.given.filter(|(_, rgb)| *rgb == new);
        let own = || {
            let inks = session.view(window)?.inks();
            let ink = (self.shown.form == Form::Ink).then(|| inks.find(&self.shown.ink))??;
            let (rgb, lab) = ink.own(self.pending_kind(inks).ink_kind());
            lab.filter(|_| rgb == Some(new))
        };
        (given.map(|(lab, _)| lab))
            .or_else(own)
            .or_else(|| session.to_lab(window, new))
    }

    /// The fields' texts from the new color in the model: RGB as integers, Lab at one decimal.
    fn fields_of_new(&mut self, session: &Session, window: WindowId) {
        let lab = (self.shown.model == Model::Lab).then(|| self.lab_of_new(session, window));
        let shown = &mut self.shown;
        shown.invalid = [false; 3];
        shown.fields = match lab {
            None => shown.new.map(|channel| channel.to_string()),
            Some(lab) => lab.map_or_else(Default::default, |lab| lab.map(one_decimal)),
        };
    }

    /// The fields read as the model's numbers; `None` while one is not a number in range, each
    /// such field marked.
    fn parsed(&mut self) -> Option<[f32; 3]> {
        let ranges = match self.shown.model {
            Model::Rgb => [(0.0, 255.0); 3],
            Model::Lab => [(0.0, 100.0), (-128.0, 127.0), (-128.0, 127.0)],
        };
        let mut values = [0.0_f32; 3];
        let model = self.shown.model;
        let fields = self.shown.fields.iter().zip(ranges);
        let out = values.iter_mut().zip(self.shown.invalid.iter_mut());
        for ((text, (low, high)), (slot, invalid)) in fields.zip(out) {
            let text = text.trim();
            // In Lab a comma reads as the point, once: `0,4`, `-,4`.
            let value = match model {
                Model::Rgb => text.parse::<u8>().ok().map(f32::from),
                Model::Lab => (text.replacen(',', ".", 1).parse::<f32>().ok())
                    .filter(|value| value.is_finite()),
            };
            match value.filter(|value| (low..=high).contains(value)) {
                Some(value) => {
                    *slot = value;
                    *invalid = false;
                }
                None => *invalid = true,
            }
        }
        (!self.shown.invalid.contains(&true)).then_some(values)
    }

    /// The color OK would set now: RGB the fields' integers; Lab the fields as shown with
    /// the session's `from_lab` of them.
    fn color(&mut self, session: &Session, window: WindowId) -> Option<DisplayColor> {
        let values = self.parsed()?;
        match self.shown.model {
            Model::Rgb => Some(DisplayColor::Rgb(values.map(|value| value as u8))),
            Model::Lab => {
                let lab = values.map(|value| (value * 10.0).round() / 10.0);
                let color = session.from_lab(window, lab)?;
                Some(DisplayColor::Lab { lab, color })
            }
        }
    }

    /// Tries the color OK would set; the substrate's and a mark's picker try nothing.
    ///
    fn try_color(&mut self, session: &mut Session, window: WindowId) {
        if let Some(color) = self.color(session, window) {
            self.trial(session, window, color);
        }
    }

    /// Tries `color` on an ink's picker.
    fn trial(&self, session: &mut Session, window: WindowId, color: DisplayColor) {
        if self.shown.form == Form::Ink {
            session.trial_color(window, color);
        }
    }

    /// The pending color set to `rgb` from outside the fields (a kind's default, Reset).
    fn set_new(&mut self, session: &Session, window: WindowId, rgb: [u8; 3]) {
        let [h, ..] = self.shown.hsv;
        self.shown.new = rgb;
        self.shown.hsv = hsv_of(rgb, h);
        self.changed = true;
        self.given = None;
        self.fields_of_new(session, window);
    }

    /// A substrate kind picked: another than the pending one sets it and its default color; the
    /// pending one again changes nothing, so a typed color stays.
    fn pick_substrate(&mut self, session: &Session, window: WindowId, kind: SubstrateKind) {
        if self.shown.form == Form::Substrate(kind) {
            return;
        }
        self.shown.form = Form::Substrate(kind);
        self.set_new(session, window, kind.default_color());
    }

    /// The new color set from the hue, saturation and value; the fields follow; tried.
    fn set_hsv(&mut self, session: &mut Session, window: WindowId, hsv: [f64; 3]) {
        self.shown.hsv = hsv;
        self.shown.new = rgb_of(hsv);
        self.changed = true;
        self.fields_of_new(session, window);
        self.try_color(session, window);
    }

    /// Applies one input.
    pub(crate) fn input(
        &mut self,
        session: &mut Session,
        window: WindowId,
        input: PickerInput,
    ) -> Step {
        let step = self.step(session, window, input);
        self.refresh(session, window);
        if self.shown.form == Form::Ink {
            session.trial_value(window, self.trying());
        }
        step
    }

    fn step(&mut self, session: &mut Session, window: WindowId, input: PickerInput) -> Step {
        let [h, s, v] = self.shown.hsv;
        match input {
            PickerInput::Open { .. }
            | PickerInput::OpenSubstrate { .. }
            | PickerInput::OpenMark { .. } => {}
            PickerInput::Ready(index) => {
                if let Form::Mark(pick) = &self.shown.form
                    && let Some((_, color)) = pick.ready().nth(index)
                {
                    return Step::Close(vec![pick.run(color)]);
                }
            }
            PickerInput::Field { x, y } => {
                let s = (x / FIELD.0).clamp(0.0, 1.0);
                let v = (1.0 - y / FIELD.1).clamp(0.0, 1.0);
                self.set_hsv(session, window, [h, s, v]);
            }
            PickerInput::Hue { y } => {
                let h = (360.0 * y / FIELD.1).clamp(0.0, 360.0);
                self.set_hsv(session, window, [h, s, v]);
            }
            PickerInput::Text { index, text } => self.apply_text(session, window, index, text),
            PickerInput::Entered { index, text } => {
                self.apply_text(session, window, index, text);
                return self.ok(session, window);
            }
            // Without a document nothing converts to Lab: a mark's picker stays in RGB.
            PickerInput::Switch(Model::Lab)
                if matches!(self.shown.form, Form::Mark(_))
                    && session.to_lab(window, self.shown.new).is_none() => {}
            PickerInput::Switch(model) => {
                if model != self.shown.model {
                    self.shown.model = model;
                    self.fields_of_new(session, window);
                    if self.changed {
                        self.try_color(session, window);
                    }
                }
            }
            PickerInput::Reset if matches!(self.shown.form, Form::Substrate(_)) => {
                // White paper.
                self.shown.form = Form::Substrate(SubstrateKind::Paper);
                self.set_new(session, window, SubstrateKind::Paper.default_color());
            }
            // A mark's picker has no Reset.
            PickerInput::Reset if self.shown.form != Form::Ink => {}
            PickerInput::Reset => {
                // The file's method and no kind of the user's own, a picked place
                // stays; then that kind's own color.
                self.picked_method = Some(MethodPick::File);
                self.picked_kind = None;
                self.reset = true;
                self.method_last = false;
                self.number.forget();
                let Some(inks) = session.view(window).map(|view| view.inks()) else {
                    return Step::Stay;
                };
                let kind = self.pending_kind(inks);
                let Some(own) = inks
                    .find(&self.shown.ink)
                    .and_then(|listed| listed.own(kind.ink_kind()).0)
                else {
                    return Step::Stay;
                };
                self.set_new(session, window, own);
                self.try_color(session, window);
            }
            PickerInput::Ok => return self.ok(session, window),
            PickerInput::Cancel => return Step::Close(Vec::new()),
            PickerInput::KindList => {
                self.shown.listing = !self.shown.listing;
                self.shown.method_listing = false;
            }
            PickerInput::Kind(kind) => {
                self.pick_kind(kind);
                self.shown.listing = false;
            }
            PickerInput::MethodList => {
                self.shown.method_listing = !self.shown.method_listing;
                self.shown.listing = false;
            }
            // The last row, after "Not Set" and the methods: the settings.
            PickerInput::Method(row) if row == self.choices.len() + 1 => {
                self.shown.method_listing = false;
                return Step::Run(Invocation {
                    id: APP_SETTINGS.as_str().to_string(),
                    settings: json!({ "tab": "methods" }),
                });
            }
            PickerInput::Method(row) => {
                self.pick_method(session, window, row);
                self.shown.method_listing = false;
            }
            PickerInput::MethodStep(later) => {
                let at = self.shown.marked.unwrap_or(0);
                let to = if later {
                    (at + 1).min(self.choices.len())
                } else {
                    at.saturating_sub(1)
                };
                if Some(to) != self.shown.marked {
                    self.pick_method(session, window, to);
                }
            }
            PickerInput::OpacityStep { up, greater, text } => {
                if let Some(inks) = session.view(window).map(|view| view.inks())
                    && let Some(OpacityField { step, .. }) = &self.number.field
                {
                    let typed = text.as_deref().and_then(percent_of);
                    let from = typed.unwrap_or_else(|| self.pending_percent(inks));
                    let [small, great] = *step;
                    let by = if greater { great } else { small };
                    let to = f64::from(from) + if up { by } else { -by };
                    self.number.typed = Some(to.round().clamp(1.0, 99.0) as u8);
                    self.number.wrong = None;
                }
            }
            PickerInput::SubstrateKind(kind) => {
                self.pick_substrate(session, window, kind);
                self.shown.listing = false;
            }
            PickerInput::KindStep(later) if matches!(self.shown.form, Form::Substrate(_)) => {
                let all = SubstrateKind::ALL;
                let at = all
                    .iter()
                    .position(|&kind| self.shown.form == Form::Substrate(kind));
                let at = match (at, later) {
                    (Some(at), true) => (at + 1).min(all.len() - 1),
                    (Some(at), false) => at.saturating_sub(1),
                    (None, _) => 0,
                };
                let kind = all.get(at).copied().unwrap_or_default();
                self.pick_substrate(session, window, kind);
            }
            PickerInput::KindStep(later) => {
                let kinds = &self.shown.kinds;
                let at = kinds.iter().position(|&kind| kind == self.shown.kind);
                let at = match (at, later) {
                    (Some(at), true) => (at + 1).min(kinds.len().saturating_sub(1)),
                    (Some(at), false) => at.saturating_sub(1),
                    (None, _) => 0,
                };
                let kind = kinds.get(at).copied().unwrap_or_default();
                if kind != self.shown.kind {
                    self.pick_kind(kind);
                }
            }
            PickerInput::CloseList => {
                self.shown.listing = false;
                self.shown.method_listing = false;
            }
            PickerInput::Earlier => self.pick_place((self.shown.place - 1).max(1)),
            PickerInput::Later => self.pick_place((self.shown.place + 1).min(self.shown.count)),
        }
        Step::Stay
    }

    /// A kind picked: it goes over what a method picked before it brings.
    fn pick_kind(&mut self, kind: ShownKind) {
        self.picked_kind = Some(kind);
        self.method_last = false;
    }

    /// The method of a list row picked: 0 is Not Set, then the methods. What it brings goes over a
    /// percent typed before it.
    fn pick_method(&mut self, session: &Session, window: WindowId, row: usize) {
        let method = match row.checked_sub(1) {
            None => None,
            Some(at) => match self.choices.get(at) {
                Some(method) => Some(method.clone()),
                None => return,
            },
        };
        let brings = session.view(window).is_some_and(|view| {
            let (_, source) = (view.inks()).shown_kind_under(&self.shown.ink, method.as_ref());
            source == ValueSource::Method
        });
        if brings {
            self.number.forget();
        }
        self.picked_method = Some(MethodPick::Named(method));
        self.method_last = true;
    }

    /// Another place than the shown one picked.
    fn pick_place(&mut self, place: usize) {
        if place != self.shown.place {
            self.picked_place = Some(place);
        }
    }

    /// A field's text applied: RGB directly, Lab by the session's `from_lab` of the three; the
    /// field and the strip move to the result. A text not a number in range is marked.
    fn apply_text(&mut self, session: &mut Session, window: WindowId, index: usize, text: String) {
        if index == OPACITY {
            self.apply_percent(text);
            return;
        }
        let Some(field) = self.shown.fields.get_mut(index) else {
            return;
        };
        if *field == text && self.shown.invalid.get(index) == Some(&false) {
            return;
        }
        *field = text;
        let Some(color) = self.color(session, window) else {
            return;
        };
        let [h, ..] = self.shown.hsv;
        self.shown.new = color.rgb();
        self.shown.hsv = hsv_of(color.rgb(), h);
        match color {
            DisplayColor::Rgb(rgb) => self.shown.fields = rgb.map(|channel| channel.to_string()),
            DisplayColor::Lab { lab, .. } => self.give(lab),
        }
        self.changed = true;
        self.trial(session, window, color);
    }

    /// The Opacity row's text applied, while its field is there: a percent is pending, any other
    /// text marked, the percent before it still tried.
    fn apply_percent(&mut self, text: String) {
        let Some(entry) = &self.shown.entry else {
            return;
        };
        if entry.text == text {
            return;
        }
        match percent_of(&text) {
            Some(percent) => {
                self.number.typed = Some(percent);
                self.number.wrong = None;
            }
            None => self.number.wrong = Some(text),
        }
    }

    /// OK, by the picker's form.
    fn ok(&mut self, session: &Session, window: WindowId) -> Step {
        match self.shown.form {
            Form::Ink => self.ink_ok(session, window),
            Form::Substrate(kind) => self.substrate_ok(session, window, kind),
            Form::Mark(_) => self.mark_ok(session, window),
        }
    }

    /// A mark's OK: nothing while a field is wrong; else its command with the
    /// new color, unless that is the color it opened with.
    fn mark_ok(&mut self, session: &Session, window: WindowId) -> Step {
        if self.color(session, window).is_none() {
            return Step::Stay;
        }
        let Form::Mark(pick) = &self.shown.form else {
            return Step::Close(Vec::new());
        };
        let new = MarkColor::new(self.shown.new);
        let run = (new != pick.color).then(|| pick.run(new));
        Step::Close(run.into_iter().collect())
    }

    /// An ink's OK: nothing while a field is wrong; else, in order, `ink.method` if a method was
    /// picked, or Reset pressed, and it is not the ink's; `ink.kind`, or the extension's command
    /// with the percent, as [`PickerState::sent`] says (the own color the color compares with
    /// follows it); the model's command with
    /// the fields if the color changed; `ink.order.move` if the picked place is not the ink's;
    /// nothing changed: closes, runs nothing.
    fn ink_ok(&mut self, session: &Session, window: WindowId) -> Step {
        let Some(values) = self.parsed().filter(|_| self.number.wrong.is_none()) else {
            return Step::Stay;
        };
        let Some(inks) = session.view(window).map(|view| view.inks()) else {
            return Step::Close(Vec::new());
        };
        let ink = self.shown.ink.clone();
        let mut runs = Vec::new();
        let pending = self.pending_method(inks);
        if (self.picked_method.is_some() || self.reset) && pending != inks.method(&ink) {
            runs.push(Invocation {
                id: INK_METHOD.as_str().to_string(),
                settings: json!({ "ink": ink, "method": pending.as_ref().map(MethodName::id) }),
            });
        }
        match (self.sent(inks), &self.number.field) {
            (Some(Sent::Kind(kind)), _) => {
                let kind = match kind {
                    ShownKind::Normal => "normal",
                    ShownKind::Opaque => "opaque",
                    ShownKind::SemiOpaque => "semi-opaque",
                    ShownKind::Technical => "technical",
                    ShownKind::Varnish => "varnish",
                };
                runs.push(Invocation {
                    id: INK_KIND.as_str().to_string(),
                    settings: json!({ "ink": ink, "kind": kind }),
                });
            }
            (Some(Sent::Percent(percent)), Some(OpacityField { run, key, .. })) => runs.extend(
                content::with_number(run.clone(), key.clone(), f64::from(percent)),
            ),
            _ => {}
        }
        if self.changed {
            runs.push(self.color_run(&ink, values));
        }
        let at = inks.list().iter().position(|listed| listed.name == ink);
        if let Some(to) = self
            .picked_place
            .filter(|&to| at.map(|at| at + 1) != Some(to))
        {
            runs.push(Invocation {
                id: INK_ORDER_MOVE.as_str().to_string(),
                settings: json!({ "ink": ink, "to": to }),
            });
        }
        Step::Close(runs)
    }

    /// The substrate's OK: nothing while a field is wrong; else `substrate.kind` when
    /// the kind changed, then the model's color command when the pending color differs from the
    /// substrate's after that (the kind's default after a kind change); nothing changed: closes,
    /// runs nothing.
    fn substrate_ok(&mut self, session: &Session, window: WindowId, kind: SubstrateKind) -> Step {
        let Some(opened) = self.substrate else {
            return Step::Close(Vec::new());
        };
        let Some(values) = self.parsed() else {
            return Step::Stay;
        };
        let Some(pending) = self.color(session, window) else {
            return Step::Stay;
        };
        // Paper or board in white is the default substrate: `substrate.reset`, in either model.
        if kind == SubstrateKind::Paper && pending.rgb() == [255; 3] {
            let reset = Invocation {
                id: SUBSTRATE_RESET.as_str().to_string(),
                settings: json!({}),
            };
            let runs = if opened == ViewSubstrate::default() {
                Vec::new()
            } else {
                vec![reset]
            };
            return Step::Close(runs);
        }
        let mut runs = Vec::new();
        let after = if kind == opened.kind {
            opened
        } else {
            let name = match kind {
                SubstrateKind::Paper => "paper",
                SubstrateKind::Clear => "clear",
                SubstrateKind::Metallized => "metallized",
            };
            runs.push(Invocation {
                id: SUBSTRATE_KIND.as_str().to_string(),
                settings: json!({ "kind": name }),
            });
            ViewSubstrate::of(kind)
        };
        let differs = match (pending, after.color) {
            (DisplayColor::Rgb(new), DisplayColor::Rgb(old)) => new != old,
            (DisplayColor::Lab { lab: new, .. }, DisplayColor::Lab { lab: old, .. }) => {
                new.map(|v| (v * 10.0).round()) != old.map(|v| (v * 10.0).round())
            }
            (new, old) => new.rgb() != old.rgb(),
        };
        if differs {
            runs.push(match self.shown.model {
                Model::Rgb => {
                    let [r, g, b] = values.map(|value| value as u8);
                    Invocation {
                        id: SUBSTRATE_COLOR_RGB.as_str().to_string(),
                        settings: json!({ "r": r, "g": g, "b": b }),
                    }
                }
                Model::Lab => {
                    let [l, a, b] = values;
                    Invocation {
                        id: SUBSTRATE_COLOR_LAB.as_str().to_string(),
                        settings: json!({ "l": l, "a": a, "b": b }),
                    }
                }
            });
        }
        Step::Close(runs)
    }

    /// The model's color command with the fields' values.
    fn color_run(&self, ink: &str, values: [f32; 3]) -> Invocation {
        match self.shown.model {
            Model::Rgb => {
                let [r, g, b] = values.map(|value| value as u8);
                Invocation {
                    id: INK_COLOR_RGB.as_str().to_string(),
                    settings: json!({ "ink": ink, "r": r, "g": g, "b": b }),
                }
            }
            Model::Lab => {
                let [l, a, b] = values;
                Invocation {
                    id: INK_COLOR_LAB.as_str().to_string(),
                    settings: json!({ "ink": ink, "l": l, "a": a, "b": b }),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_view_commands::ShownKind;

    use super::{Form, Model, Number, PickerShown, PickerState, no_sources, no_text};

    /// A Lab picker whose fields hold `fields`.
    fn lab(fields: [&str; 3]) -> PickerState {
        PickerState {
            shown: PickerShown {
                opening: 1,
                ink: "Cyan".to_string(),
                top: 0.0,
                corner: None,
                own: None,
                current: None,
                new: [255, 255, 255],
                hsv: [0.0; 3],
                model: Model::Lab,
                fields: fields.map(str::to_string),
                invalid: [false; 3],
                kind: ShownKind::Normal,
                kinds: Vec::new(),
                opacity: None,
                entry: None,
                listing: false,
                place: 1,
                count: 1,
                form: Form::Ink,
                sources: no_sources(),
                method: no_text(),
                methods: Vec::new(),
                marked: None,
                method_listing: false,
            },
            changed: false,
            picked_kind: None,
            picked_place: None,
            picked_method: None,
            reset: false,
            method_last: false,
            choices: Vec::new(),
            substrate: None,
            number: Number::default(),
            tried: None,
            given: None,
        }
    }

    /// a Lab field reads one comma as the point, a sign before it too; a
    /// comma alone, or two, mark the field.
    #[test]
    fn a_lab_comma() {
        assert_eq!(lab(["0,4", "-,4", "50"]).parsed(), Some([0.4, -0.4, 50.0]));
        for odd in [",", "1,2,3"] {
            let mut picker = lab(["50", odd, "0"]);
            assert_eq!(picker.parsed(), None, "{odd:?}");
            assert_eq!(picker.shown.invalid, [false, true, false], "{odd:?}");
        }
    }
}
