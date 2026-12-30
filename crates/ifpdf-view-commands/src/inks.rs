//! The view's inks and their commands:
//! the listed inks with their own screen colors, the hidden ones, the one shown
//! alone (in its color or in black) and the display colors; the kinds and the print order.
//! Per window, reset by every opening, kept across pages, never written. Every command reads (nothing in the document changes), none is offered to the MCP
//! server; on a window with no document each changes nothing and returns `Ok`.
//! the kinds and the order the file and the host give, each with its source, under the user's.
//! an ink's printing method, which may bring its kind.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use ifpdf_view_document::{Applied, FileKind, FileValues, source_order};
use ifpdf_view_drawing::{
    InkKind, Overlay, ShownInk, ShownInks, Substrate, SubstrateKind, WideColor, shade, shaded,
};
use ifpdf_view_host::{InkClass, InkDefinition};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::Error;
use crate::extension::Registrar;
use crate::keys::{Chord, Key, Mods};
use crate::methods::{MethodName, Methods, built_in_methods};
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, Spec};
use crate::session::{RunContext, WindowId};

pub const INK_VISIBLE: CommandId = CommandId::new("ink.visible");
pub const INK_ALONE: CommandId = CommandId::new("ink.alone");
pub const INK_ALONE_NEXT: CommandId = CommandId::new("ink.alone.next");
pub const INK_ALONE_PREVIOUS: CommandId = CommandId::new("ink.alone.previous");
pub const INK_ALL: CommandId = CommandId::new("ink.all");
pub const INK_BLACK: CommandId = CommandId::new("ink.black");
pub const INK_COLOR_RGB: CommandId = CommandId::new("ink.color.rgb");
pub const INK_COLOR_LAB: CommandId = CommandId::new("ink.color.lab");
pub const INK_COLOR_RESET: CommandId = CommandId::new("ink.color.reset");
pub const INK_KIND: CommandId = CommandId::new("ink.kind");
pub const INK_METHOD: CommandId = CommandId::new("ink.method");
pub const INK_ORDER_MOVE: CommandId = CommandId::new("ink.order.move");
pub const INK_ORDER_RESET: CommandId = CommandId::new("ink.order.reset");

/// The keys of the first places of the Inks list: each shows the ink there alone.
pub(crate) const PLACE_KEYS: [Key; 9] = [
    Key::Digit1,
    Key::Digit2,
    Key::Digit3,
    Key::Digit4,
    Key::Digit5,
    Key::Digit6,
    Key::Digit7,
    Key::Digit8,
    Key::Digit9,
];

/// An ink's display color: RGB as entered, or Lab (D50) as entered with its color by the
/// render's `from_lab`, so a picker reopens in its model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DisplayColor {
    Rgb([u8; 3]),
    Lab { lab: [f32; 3], color: WideColor },
}

impl DisplayColor {
    /// The sRGB of a swatch, the picker's and an extension's.
    pub fn rgb(&self) -> [u8; 3] {
        match self {
            DisplayColor::Rgb(rgb) => *rgb,
            DisplayColor::Lab { color, .. } => color.srgb(),
        }
    }

    /// The color the page is composed with: a Lab is not cut to sRGB.
    pub fn wide(&self) -> WideColor {
        match self {
            DisplayColor::Rgb(rgb) => WideColor::from_srgb(*rgb),
            DisplayColor::Lab { color, .. } => *color,
        }
    }
}

/// One ink of a window's document: a plate of its pages.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedInk {
    /// Its name as the gathering spells it, matched to a plate by the same text.
    pub name: String,
    /// A spot ink; a process ink else.
    pub spot: bool,
    /// Whether the document has it, and so the list of inks: only a process ink may be left out,
    /// for every page has its plate.
    pub listed: bool,
    /// Whether the page shown uses it, on a hidden layer too; listed dimmed else.
    pub on_page: bool,
    /// Its own screen color: the solid of the color the composite shows it in, that the file
    /// gives it on the page, else that of its CMYK equivalent. `None` while unknown: an ink with
    /// neither, whose plate no drawn page has given yet.
    pub swatch: Option<[u8; 3]>,
    /// The Lab of that solid itself (`to_lab`), the one the file may give the ink: where sRGB does
    /// not hold it, not the Lab of the swatch, which is cut.
    pub lab: Option<[f32; 3]>,
    /// The shade near the substrate and its Lab: `Some` when the swatch lies near
    /// it; the own color while the ink's kind is Opaque, Technical or Varnish.
    pub shade: Option<([u8; 3], [f32; 3])>,
}

impl ListedInk {
    /// Its own color and that color's Lab for `kind`: the shade while the kind is
    /// Opaque, Technical or Varnish and the shade is set, else the swatch.
    pub fn own(&self, kind: InkKind) -> (Option<[u8; 3]>, Option<[f32; 3]>) {
        match self.shade {
            Some((rgb, lab)) if kind.shaded() => (Some(rgb), Some(lab)),
            _ => (self.swatch, self.lab),
        }
    }
}

/// The shade of a swatch on the view's substrate, the one caller of `shade`:
/// none on clear film, as no ink is near a film the eye looks through.
pub(crate) fn shade_of(swatch: [u8; 3], substrate: &Substrate) -> Option<[u8; 3]> {
    if substrate.kind == SubstrateKind::Clear {
        return None;
    }
    shade(swatch, substrate.color)
}

/// The shade a page shows an ink in: an Opaque ink's grows with its opacity from the swatch.
///
fn shade_of_kind(swatch: [u8; 3], shade: [u8; 3], (kind, opacity): Pair) -> [u8; 3] {
    match kind {
        InkKind::Opaque => shaded(swatch, shade, opacity),
        _ => shade,
    }
}

/// Where the value of an ink that applies comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueSource {
    /// No source names the ink: Normal, or its place in the plate order.
    Default,
    File,
    /// The file's values of the ink disagree, or disagreeing arrays name it; none applies.
    FileDiffers,
    Host,
    /// The user's change.
    Changed,
    /// The printing method's entry in View's library.
    Method,
}

/// A source's kind of one ink and its opacity (0–255), by the source that gives it.
type Sourced = (InkKind, u8, ValueSource);

/// A kind with its opacity (0–255): a value of an ink, whoever gave it, as the modes read it.
type Pair = (InkKind, u8);

/// `kind` with `opacity`, as its giver has them, read in `overlay`.
/// Simple: Opaque from 128 up, else Normal; Simulation: Opaque at its opacity,
/// Normal below one percent.
fn read((kind, opacity): Pair, overlay: Overlay) -> Pair {
    match kind {
        InkKind::Technical | InkKind::Varnish => (kind, kind.opacity()),
        InkKind::Normal | InkKind::Opaque => match overlay {
            Overlay::Simple if opacity >= 128 => (InkKind::Opaque, u8::MAX),
            Overlay::Simulation if opacity >= 2 => (InkKind::Opaque, opacity),
            _ => (InkKind::Normal, 0),
        },
    }
}

/// The kind of an ink as the screen names it: Semi-opaque is our own, a way an Opaque
/// pair reads, not a kind that a file carries; in the order of the Kind list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShownKind {
    #[default]
    Normal,
    Opaque,
    SemiOpaque,
    Technical,
    Varnish,
}

impl ShownKind {
    pub const ALL: [ShownKind; 5] = [
        ShownKind::Normal,
        ShownKind::Opaque,
        ShownKind::SemiOpaque,
        ShownKind::Technical,
        ShownKind::Varnish,
    ];

    /// The one rule: an Opaque pair whose opacity rounds to 1–99 % is Semi-opaque.
    /// The pair is one as a mode reads it, so the Simple mode, which reads Opaque at 100 %,
    /// has none.
    pub fn of(kind: InkKind, opacity: u8) -> ShownKind {
        match kind {
            InkKind::Normal => ShownKind::Normal,
            InkKind::Opaque if (1..100).contains(&percent(opacity)) => ShownKind::SemiOpaque,
            InkKind::Opaque => ShownKind::Opaque,
            InkKind::Technical => ShownKind::Technical,
            InkKind::Varnish => ShownKind::Varnish,
        }
    }

    /// The kind the composite knows: Semi-opaque is Opaque there.
    pub fn ink_kind(self) -> InkKind {
        match self {
            ShownKind::Normal => InkKind::Normal,
            ShownKind::Opaque | ShownKind::SemiOpaque => InkKind::Opaque,
            ShownKind::Technical => InkKind::Technical,
            ShownKind::Varnish => InkKind::Varnish,
        }
    }
}

/// An opacity (0–255) in percent, rounded.
pub(crate) fn percent(opacity: u8) -> u8 {
    ((u32::from(opacity) * 100 + 127) / 255) as u8
}

/// The opacity (0–255) of a percent; [`percent`] of it is the same percent.
pub fn opacity_at(percent: u8) -> u8 {
    ((u32::from(percent.min(100)) * 255 + 50) / 100) as u8
}

/// Whether two values are one: the kind and the percent.
fn same(a: Pair, b: Pair) -> bool {
    a.0 == b.0 && percent(a.1) == percent(b.1)
}

/// The inks of a window's view. What is drawn, measured or marked goes by every ink of the plates;
/// what the person sees and picks goes by the listed ones. An ink
/// not listed has no choices of the person: one made is kept under its name and holds again when
/// the ink is listed. The moves alone hold always, for they are places in the one order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inks {
    /// Every ink in print order: the source order, then each move.
    every: Vec<ListedInk>,
    /// The listed inks of `every`, in its order.
    list: Vec<ListedInk>,
    /// The names of the inks of `every` that are not listed.
    unlisted: BTreeSet<String>,
    /// The source order's names: the plate order under the file's order, then the
    /// host's places.
    pub(crate) source: Vec<String>,
    /// The plate order's names.
    plates: Vec<String>,
    /// The file's values once the information has arrived (empty when refused); `None` while
    /// it is pending.
    pub(crate) file: Option<FileValues>,
    /// The host's ink definitions once it has answered (empty for an error); `None` while its
    /// job runs.
    pub(crate) host: Option<Vec<InkDefinition>>,
    /// What the host and the file give each ink by name, its method left out: the host's over the
    /// file's; an ink the file's values disagree on and the host does not name has `FileDiffers`
    /// with Normal.
    given: BTreeMap<String, Sourced>,
    /// The inks whose file kind is the standard's default and not the file's word
    /// ([`FileInk::implied`]).
    implied: BTreeSet<String>,
    /// The kind each source gives, the ink's method among them, by ink name.
    sourced: BTreeMap<String, Sourced>,
    /// View's library of printing methods: the session's, the same in every window.
    methods: Arc<Methods>,
    /// The methods the user chose, by ink name, where they are other than the file's; `None` is
    /// Not Set.
    chosen: BTreeMap<String, Option<MethodName>>,
    /// The inks the host places in the order.
    host_placed: BTreeSet<String>,
    pub(crate) hidden: BTreeSet<String>,
    pub(crate) alone: Option<String>,
    pub(crate) black: bool,
    pub(crate) colors: BTreeMap<String, DisplayColor>,
    /// The user's values, by ink name, as they were given; the source's value is not stored.
    pub(crate) kinds: BTreeMap<String, Pair>,
    /// The user's moves in turn: the ink, then the ink it follows, `None` for first.
    pub(crate) moves: Vec<(String, Option<String>)>,
    /// How the values are read: the session's, the same in every
    /// window.
    pub(crate) overlay: Overlay,
}

impl Inks {
    /// The listed inks in print order, the first printed first.
    pub fn list(&self) -> &[ListedInk] {
        &self.list
    }

    /// Every ink in print order, listed or not.
    pub(crate) fn every(&self) -> &[ListedInk] {
        &self.every
    }

    /// Whether what the person chose for `ink` holds: not while the ink is not listed.
    pub(crate) fn holds(&self, ink: &str) -> bool {
        !self.unlisted.contains(ink)
    }

    /// Whether `ink` is in the hidden set: what the eyes keep, beside the one alone by a right
    /// click. The screen's own question is [`Inks::is_shown`].
    pub fn hidden(&self, ink: &str) -> bool {
        self.hidden.contains(ink) && self.holds(ink)
    }

    /// Whether the person has chosen nothing for any ink, listed or not.
    pub(crate) fn untouched(&self) -> bool {
        self.hidden.is_empty()
            && self.alone.is_none()
            && !self.black
            && self.colors.is_empty()
            && self.kinds.is_empty()
            && self.moves.is_empty()
            && self.chosen.is_empty()
    }

    /// How many listed inks are in the hidden set.
    pub(crate) fn hidden_count(&self) -> usize {
        let hidden = self.list.iter().filter(|ink| self.hidden(&ink.name));
        hidden.count()
    }

    /// Whether a listed ink has a display color.
    fn recolored(&self) -> bool {
        self.list.iter().any(|ink| self.color(&ink.name).is_some())
    }

    /// Whether `ink` is shown: the one alone by a right click, also if it
    /// was hidden by hand, and no other; with none alone, every ink not hidden. An eye is open
    /// exactly when this holds.
    pub fn is_shown(&self, ink: &str) -> bool {
        match &self.alone {
            Some(alone) => alone == ink,
            None => !self.hidden(ink),
        }
    }

    /// The ink the page shows by itself: the one alone by a right click,
    /// else the only shown ink the page uses (a shown ink it does not use draws nothing).
    fn lone(&self) -> Option<&str> {
        if let Some(alone) = &self.alone {
            return Some(alone);
        }
        let mut drawn = self
            .list
            .iter()
            .filter(|ink| ink.on_page && !self.hidden(&ink.name));
        match (drawn.next(), drawn.next()) {
            (Some(only), None) => Some(&only.name),
            _ => None,
        }
    }

    /// The ink the person left alone, by a right click or by the eyes: where another file has none
    /// of its name, nothing of what the person chose would show.
    pub(crate) fn left_alone(&self) -> Option<&str> {
        self.lone()
            .filter(|_| self.alone.is_some() || self.hidden_count() > 0)
    }

    /// Every ink shown, none alone.
    pub(crate) fn show_all(&mut self) {
        self.alone = None;
        self.hidden.clear();
    }

    /// Whether these show the inks that `other` shows, by what the person chose: the hidden ones,
    /// the one alone and its black.
    fn shows_as(&self, other: &Inks) -> bool {
        (&self.hidden, &self.alone, self.black) == (&other.hidden, &other.alone, other.black)
    }

    /// Shows the inks as `led` does, by name: the one alone, listed here or not, its black, and of
    /// the hidden ones each that `led` lists. An ink `led` does not list stays as it is.
    pub(crate) fn show_as(&mut self, led: &Inks) {
        self.alone.clone_from(&led.alone);
        self.black = led.black;
        for ink in &led.list {
            if led.hidden.contains(&ink.name) {
                self.hidden.insert(ink.name.clone());
            } else {
                self.hidden.remove(&ink.name);
            }
        }
    }

    /// The ink shown alone.
    pub fn alone(&self) -> Option<&str> {
        self.alone.as_deref()
    }

    /// `ink` alone; the same ink again, the inks shown before.
    fn toggle_alone(&mut self, ink: String) {
        self.alone = (self.alone.as_ref() != Some(&ink)).then_some(ink);
    }

    /// The next or the previous ink of the page alone, a hidden one too; past the last
    /// and before the first none is alone: the inks shown before.
    fn step(&mut self, forward: bool) {
        let at = self
            .alone
            .as_ref()
            .and_then(|alone| self.list.iter().position(|ink| ink.name == *alone));
        let next = if forward {
            self.list
                .iter()
                .skip(at.map_or(0, |at| at + 1))
                .find(|ink| ink.on_page)
        } else {
            self.list
                .iter()
                .take(at.unwrap_or(self.list.len()))
                .rfind(|ink| ink.on_page)
        };
        self.alone = next.map(|ink| ink.name.clone());
    }

    /// Whether an ink shown alone shows in black.
    pub fn black(&self) -> bool {
        self.black
    }

    /// The display color of `ink`, if changed.
    pub fn color(&self, ink: &str) -> Option<&DisplayColor> {
        self.colors.get(ink).filter(|_| self.holds(ink))
    }

    /// The inks of a new view over the library, read in `overlay`.
    pub(crate) fn of(methods: Arc<Methods>, overlay: Overlay) -> Inks {
        Inks {
            methods,
            overlay,
            ..Inks::default()
        }
    }

    /// These inks with what the user set in `old`; the list and what the file and the host say stay
    /// these.
    pub(crate) fn set_as(self, old: &Inks) -> Inks {
        Inks {
            chosen: old.chosen.clone(),
            hidden: old.hidden.clone(),
            alone: old.alone.clone(),
            black: old.black,
            colors: old.colors.clone(),
            kinds: old.kinds.clone(),
            moves: old.moves.clone(),
            ..self
        }
    }

    /// The mode the values are read in.
    pub fn overlay(&self) -> Overlay {
        self.overlay
    }

    /// The library anew: the kinds the methods bring are worked out again; what the user set
    /// stays.
    pub(crate) fn set_methods(&mut self, methods: Arc<Methods>) {
        self.methods = methods;
        self.source_kinds();
    }

    /// The printing method of `ink`: the user's choice, else the one the file names.
    pub fn method(&self, ink: &str) -> Option<MethodName> {
        match self.chosen.get(ink).filter(|_| self.holds(ink)) {
            Some(chosen) => chosen.clone(),
            None => self.file_method(ink),
        }
    }

    /// Where the method of `ink` comes from: `Changed` for the user's choice, `File` for the
    /// file's, else `Default`.
    pub fn source_of_method(&self, ink: &str) -> ValueSource {
        if self.chosen.contains_key(ink) && self.holds(ink) {
            ValueSource::Changed
        } else if self.file_method(ink).is_some() {
            ValueSource::File
        } else {
            ValueSource::Default
        }
    }

    /// The method the file names; `None` also while the file is still being read.
    pub fn file_method(&self, ink: &str) -> Option<MethodName> {
        let named = self.file.as_ref()?.inks.get(ink)?.method.as_deref()?;
        self.methods.named(named)
    }

    /// The methods an ink of these can be given ([`crate::Session::method_choices`]).
    pub(crate) fn method_choices(&self) -> Vec<MethodName> {
        let own = (self.methods.own()).map(|name| MethodName::Own(name.to_string()));
        let library = built_in_methods().map(MethodName::BuiltIn).chain(own);
        let mut choices: Vec<MethodName> = library.collect();
        for listed in &self.list {
            let named = [self.file_method(&listed.name), self.method(&listed.name)];
            for method in named.into_iter().flatten() {
                if !choices.contains(&method) {
                    choices.push(method);
                }
            }
        }
        choices
    }

    /// The user's own kind as the mode in force reads his value, also one that equals its source's
    /// and reads as that.
    pub fn user_kind(&self, ink: &str) -> Option<ShownKind> {
        let (kind, opacity) = read(self.user_value(ink)?, self.overlay);
        Some(ShownKind::of(kind, opacity))
    }

    /// The user's own value, a kind and an opacity (0–255), as it was given.
    pub fn user_value(&self, ink: &str) -> Option<(InkKind, u8)> {
        self.kinds.get(ink).copied().filter(|_| self.holds(ink))
    }

    /// Gives `ink` an opacity of the user's own, 1 to 99 percent; `None`, or the percent its source
    /// gives it, leaves the source's value.
    pub(crate) fn set_opacity(&mut self, ink: &str, percent: Option<u8>) {
        let given = read(self.given_value(ink), Overlay::Simulation);
        let own = percent.map(|percent| (InkKind::Opaque, opacity_at(percent)));
        match own.filter(|own| !same(*own, given)) {
            Some(own) => self.kinds.insert(ink.to_string(), own),
            None => self.kinds.remove(ink),
        };
    }

    /// Sets `pair` as the user's own value, for a picture alone.
    pub(crate) fn try_value(&mut self, ink: &str, pair: Pair) {
        self.kinds.insert(ink.to_string(), pair);
    }

    /// The kind and the opacity as the source gives them, and the source, with `method` as the
    /// ink's (`None`: Not Set), the user's own kind left out: a method that is not the file's
    /// counts as chosen. The first that speaks: a chosen method's kind, the host's, the file's,
    /// the file's method's, else Normal. A method's kind goes to a spot ink alone and never over
    /// Technical or Varnish.
    fn value_under(&self, ink: &str, method: Option<&MethodName>) -> Sourced {
        let given = self.given.get(ink).copied();
        let brought = method
            .filter(|_| self.find(ink).is_some_and(|one| one.spot))
            .and_then(|method| self.methods.value(method));
        let kept = matches!(given, Some((InkKind::Technical | InkKind::Varnish, ..)));
        if let Some((kind, opacity)) = brought
            && !kept
        {
            let chosen = method != self.file_method(ink).as_ref();
            let silent = match given {
                None | Some((.., ValueSource::FileDiffers)) => true,
                Some((.., ValueSource::File)) => self.implied.contains(ink),
                Some(_) => false,
            };
            if chosen || silent {
                return (kind, opacity, ValueSource::Method);
            }
        }
        given.unwrap_or((InkKind::Normal, 0, ValueSource::Default))
    }

    /// The kind of `ink` that applies: the user's, else the source's, else Normal; read
    /// in the mode in force.
    pub fn kind(&self, ink: &str) -> InkKind {
        self.kind_in(ink, self.overlay)
    }

    /// [`Inks::kind`] read in `overlay`.
    pub fn kind_in(&self, ink: &str, overlay: Overlay) -> InkKind {
        self.value(ink, overlay).0
    }

    /// The kind and the opacity of `ink` that apply, read in `overlay`.
    pub fn value(&self, ink: &str, overlay: Overlay) -> (InkKind, u8) {
        read(
            self.user_value(ink).unwrap_or(self.given_value(ink)),
            overlay,
        )
    }

    /// The opacity of `ink` in percent, as the mode in force reads it.
    pub fn opacity(&self, ink: &str) -> u8 {
        percent(self.value(ink, self.overlay).1)
    }

    /// The sources' value of `ink`, its method's among them, as they give it.
    fn given_value(&self, ink: &str) -> Pair {
        let sourced = self.sourced.get(ink);
        sourced.map_or((InkKind::Normal, 0), |(kind, opacity, _)| (*kind, *opacity))
    }

    /// The kind of `ink` that applies as the screen names it, in the mode in force.
    pub fn shown_kind(&self, ink: &str) -> ShownKind {
        let (kind, opacity) = self.value(ink, self.overlay);
        ShownKind::of(kind, opacity)
    }

    /// The kind the sources give `ink` with `method` as its own (`None`: Not Set), the user's
    /// kind left out, as the screen names it in the mode in force, and its source.
    pub fn shown_kind_under(
        &self,
        ink: &str,
        method: Option<&MethodName>,
    ) -> (ShownKind, ValueSource) {
        let (kind, opacity, source) = self.value_under(ink, method);
        let (kind, opacity) = read((kind, opacity), self.overlay);
        (ShownKind::of(kind, opacity), source)
    }

    /// The kinds the picker's list offers `ink`, `method` pending, in the order of
    /// [`ShownKind::ALL`]: Semi-opaque where the `door` is open, an extension letting its percent be
    /// set, or where a percent is there without it: the user's
    /// own, unless `reset`, or the sources'. Never in the simple mode, which reads none.
    pub fn kind_choices(
        &self,
        ink: &str,
        method: Option<&MethodName>,
        door: bool,
        reset: bool,
    ) -> Vec<ShownKind> {
        let semi = Some(ShownKind::SemiOpaque);
        let own = (!reset).then(|| self.user_kind(ink)).flatten();
        let semi = door || own == semi || Some(self.shown_kind_under(ink, method).0) == semi;
        (ShownKind::ALL.into_iter())
            .filter(|&kind| semi || kind != ShownKind::SemiOpaque)
            .collect()
    }

    /// Whether the user's value of `ink` is other than its source's as both are read in `overlay`.
    /// In Simulation the reading is the value itself, by kind and percent.
    fn differs(&self, ink: &str, overlay: Overlay) -> bool {
        self.user_value(ink)
            .is_some_and(|own| !same(read(own, overlay), read(self.given_value(ink), overlay)))
    }

    /// How many listed inks the user has given a value other than their source's, whatever the mode.
    pub(crate) fn own_values(&self) -> usize {
        let own = self.list.iter().map(|ink| &ink.name);
        own.filter(|ink| self.differs(ink, Overlay::Simulation))
            .count()
    }

    /// The kind the sources give `ink`, its method among them: [`Inks::shown_kind_under`] of the
    /// method that applies, so a chosen method's kind can go over the host's.
    pub fn source_kind(&self, ink: &str) -> ShownKind {
        self.source_kind_in(ink, self.overlay)
    }

    /// [`Inks::source_kind`] read in `overlay`.
    fn source_kind_in(&self, ink: &str, overlay: Overlay) -> ShownKind {
        let (kind, opacity) = read(self.given_value(ink), overlay);
        ShownKind::of(kind, opacity)
    }

    /// The opacity (0–255) the sources keep for `ink`, `None` where no source gives a kind.
    pub fn source_opacity(&self, ink: &str) -> Option<u8> {
        self.sourced
            .get(ink)
            .filter(|(.., source)| *source != ValueSource::FileDiffers)
            .map(|(_, opacity, _)| *opacity)
    }

    /// Where the kind of `ink` comes from: `Changed` while the user's differs from the
    /// source's; an equal one kept while a source is pending reads as the source's.
    pub fn source_of_kind(&self, ink: &str) -> ValueSource {
        if self.differs(ink, self.overlay) {
            return ValueSource::Changed;
        }
        let sourced = self.sourced.get(ink);
        sourced.map_or(ValueSource::Default, |(.., source)| *source)
    }

    /// Where the place of `ink` comes from: `Changed` for an ink the user moved, else the
    /// highest source that names it: the host's places, an applied file array, disagreeing ones.
    pub fn source_of_place(&self, ink: &str) -> ValueSource {
        if self.order_changed() && self.moves.iter().any(|(moved, _)| moved == ink) {
            return ValueSource::Changed;
        }
        if self.host_placed.contains(ink) {
            return ValueSource::Host;
        }
        self.file_place(ink)
    }

    /// The source of the kind of `ink` that applies and the number its words carry: the
    /// opacity the source keeps, in the simple mode alone.
    pub fn kind_source(&self, ink: &str) -> (ValueSource, Option<u8>) {
        let source = self.source_of_kind(ink);
        let worded = self.overlay == Overlay::Simple && source != ValueSource::Changed;
        let opacity = worded.then(|| self.source_opacity(ink)).flatten();
        (source, opacity)
    }

    /// What `ink` has in the mode in force with `method` as its own and `own` as the user's value,
    /// `None` for the source's: its kind and opacity, the opacity in percent, its source, and the
    /// number the source's words carry, as [`Inks::kind_source`] gives it. A value of the user's equal to its source's,
    /// by the kind and the percent, reads as that.
    pub fn value_after(
        &self,
        ink: &str,
        method: Option<&MethodName>,
        own: Option<(InkKind, u8)>,
    ) -> ((InkKind, u8), u8, ValueSource, Option<u8>) {
        let (given, opacity, source) = self.value_under(ink, method);
        let under = read((given, opacity), self.overlay);
        let has = own.map_or(under, |own| read(own, self.overlay));
        if !same(has, under) {
            return (has, percent(has.1), ValueSource::Changed, None);
        }
        let worded = (self.overlay == Overlay::Simple).then_some(opacity);
        (has, percent(has.1), source, worded)
    }

    /// The source of `place` (from 1) as `ink`'s place in the print order, pending in a picker:
    /// `Changed` while it is not its place in the source order.
    pub fn place_source(&self, ink: &str, place: usize) -> ValueSource {
        let at = self.listed_of(&self.source).position(|name| name == ink);
        if at.map(|at| at + 1) != Some(place) {
            return ValueSource::Changed;
        }
        if self.host_placed.contains(ink) {
            return ValueSource::Host;
        }
        self.file_place(ink)
    }

    /// The file's source of `ink`'s place: an applied array names it, disagreeing ones do, or
    /// none.
    fn file_place(&self, ink: &str) -> ValueSource {
        match self.file.as_ref().map(|file| &file.order) {
            Some(order) if order.named.contains(ink) => match order.order {
                Applied::Applied(_) => ValueSource::File,
                Applied::Differ => ValueSource::FileDiffers,
                Applied::Absent => ValueSource::Default,
            },
            _ => ValueSource::Default,
        }
    }

    /// Whether a source is still to answer: the file's information or the host.
    pub fn pending(&self) -> bool {
        self.file.is_none() || self.host.is_none()
    }

    /// Whether any ink's kind, as the mode in force shows it, is other than its source's.
    pub fn kinds_changed(&self) -> bool {
        let mut own = self.kinds.keys();
        own.any(|ink| self.shown_kind(ink) != self.source_kind(ink))
    }

    /// Whether any ink has its source's kind in the mode in force and another opacity.
    pub fn opacities_changed(&self) -> bool {
        let mut own = self.kinds.keys();
        own.any(|ink| {
            self.differs(ink, self.overlay) && self.shown_kind(ink) == self.source_kind(ink)
        })
    }

    /// Whether a value of `source` applies and makes a difference. `File` or `Host`: a kind not
    /// Normal, or an order other than the one below it. `Method`: an ink whose kind reads as its
    /// method's and is not the one it would have without the method.
    fn values_from(&self, source: ValueSource) -> bool {
        if source == ValueSource::Method {
            return self.list.iter().any(|ink| {
                let name = &ink.name;
                let (kind, opacity, _) = self.value_under(name, None);
                let without = read((kind, opacity), self.overlay);
                self.source_of_kind(name) == ValueSource::Method
                    && !same(self.value(name, self.overlay), without)
            });
        }
        let kind = (self.sourced.iter()).any(|(ink, (kind, opacity, from))| {
            *from == source
                && self.holds(ink)
                && read((*kind, *opacity), self.overlay).0 != InkKind::Normal
        });
        let below = self.file_order();
        let below = self.listed_of(&below);
        let order = match source {
            ValueSource::File => !below.eq(self.listed_of(&self.plates)),
            _ => {
                self.host_placed.iter().any(|ink| self.holds(ink))
                    && !below.eq(self.listed_of(&self.source))
            }
        };
        kind || order
    }

    /// The names of `order` that are not of inks left out of the list.
    fn listed_of<'a>(&'a self, order: &'a [String]) -> impl Iterator<Item = &'a String> {
        order.iter().filter(|ink| self.holds(ink))
    }

    /// Whether the print order of the listed inks differs from their source order.
    pub fn order_changed(&self) -> bool {
        let list = self.list.iter().map(|ink| &ink.name);
        !list.eq(self.listed_of(&self.source))
    }

    /// The own color of `ink` and its Lab: the shade while its kind is Opaque,
    /// Technical or Varnish and the shade is set, else the swatch.
    pub fn own_color(&self, ink: &str) -> (Option<[u8; 3]>, Option<[f32; 3]>) {
        self.own_color_in(ink, self.overlay)
    }

    /// [`Inks::own_color`] by the kind read in `overlay`.
    pub(crate) fn own_color_in(
        &self,
        ink: &str,
        overlay: Overlay,
    ) -> (Option<[u8; 3]>, Option<[f32; 3]>) {
        self.find(ink).map_or((None, None), |listed| {
            listed.own(self.kind_in(ink, overlay))
        })
    }

    /// The color `ink` is shown in in `overlay`: the user's, else [`Inks::shade_drawn`].
    pub(crate) fn shown_color(&self, ink: &str, overlay: Overlay) -> Option<WideColor> {
        self.color(ink)
            .map(DisplayColor::wide)
            .or_else(|| self.shade_drawn(ink, overlay).map(WideColor::from_srgb))
    }

    /// The shade while it is the own color of `ink` in `overlay`: that of its solid, whatever its
    /// opacity; `None` while the own color is the swatch.
    pub(crate) fn shade_shown(&self, ink: &str, overlay: Overlay) -> Option<[u8; 3]> {
        let listed = self.find(ink)?;
        listed
            .shade
            .filter(|_| self.kind_in(ink, overlay).shaded())
            .map(|(rgb, _)| rgb)
    }

    /// The shade the page shows `ink` in ([`shade_of_kind`]).
    pub(crate) fn shade_drawn(&self, ink: &str, overlay: Overlay) -> Option<[u8; 3]> {
        let shade = self.shade_shown(ink, overlay)?;
        let swatch = self.find(ink)?.swatch.unwrap_or(shade);
        Some(shade_of_kind(swatch, shade, self.value(ink, overlay)))
    }

    /// Takes `plates` (every ink in plate order) under the sources' values with the
    /// user's moves replayed by name.
    pub(crate) fn relist(&mut self, plates: Vec<ListedInk>) {
        self.plates = plates.iter().map(|ink| ink.name.clone()).collect();
        let unlisted = plates.iter().filter(|ink| !ink.listed);
        self.unlisted = unlisted.map(|ink| ink.name.clone()).collect();
        self.every = plates;
        self.resolve();
        self.replay();
    }

    /// The sources' kinds and the source order from the file's values and the host's
    /// definitions over the plate order; once no source is pending, a user's value equal to its
    /// source's, by kind and percent, is dropped.
    fn resolve(&mut self) {
        let empty = FileValues::default();
        let file = self.file.as_ref().unwrap_or(&empty);
        let host = self.host.as_deref().unwrap_or(&[]);
        let mut given = BTreeMap::new();
        let mut implied = BTreeSet::new();
        for name in &self.plates {
            let defined: Vec<&InkDefinition> = host
                .iter()
                .filter(|definition| {
                    definition.name == *name || definition.aliases.iter().any(|a| a == name)
                })
                .collect();
            let from_host = agreed(
                defined
                    .iter()
                    .filter_map(|definition| host_kind(definition)),
            );
            let from_file = match file.inks.get(name).map(|ink| &ink.kind) {
                Some(Applied::Applied((kind, opacity))) => {
                    Applied::Applied((ink_kind(*kind), *opacity))
                }
                Some(Applied::Differ) => Applied::Differ,
                _ => Applied::Absent,
            };
            let value = match (from_host, from_file) {
                (Applied::Applied((kind, opacity)), _) => Some((kind, opacity, ValueSource::Host)),
                (_, Applied::Applied((kind, opacity))) => Some((kind, opacity, ValueSource::File)),
                (_, Applied::Differ) => Some((InkKind::Normal, 0, ValueSource::FileDiffers)),
                _ => None,
            };
            if let Some(value) = value {
                given.insert(name.clone(), value);
            }
            if file.inks.get(name).is_some_and(|ink| ink.implied()) {
                implied.insert(name.clone());
            }
        }
        self.given = given;
        self.implied = implied;
        if self.file.is_some() {
            let chosen = std::mem::take(&mut self.chosen);
            self.chosen = chosen
                .into_iter()
                .filter(|(ink, choice)| *choice != self.file_method(ink))
                .collect();
        }
        let below = self.file_order();
        let mut places = Vec::new();
        for name in &below {
            let wanted = agreed(
                host.iter()
                    .filter(|d| d.name == *name || d.aliases.iter().any(|a| a == name))
                    .filter_map(|definition| definition.order),
            );
            if let Applied::Applied(place) = wanted {
                places.push((name.clone(), place));
            }
        }
        self.host_placed = places.iter().map(|(name, _)| name.clone()).collect();
        self.source = host_places(&below, &places);
        self.source_kinds();
        if !self.pending() {
            // An ink with a method keeps a kind equal to its source's: the library may change.
            let mut kinds = std::mem::take(&mut self.kinds);
            kinds.retain(|ink, own| {
                let given = read(self.given_value(ink), Overlay::Simulation);
                !self.holds(ink) || self.method(ink).is_some() || !same(*own, given)
            });
            self.kinds = kinds;
        }
    }

    /// The kind each ink's sources give it, its method among them.
    fn source_kinds(&mut self) {
        self.sourced = self
            .every
            .iter()
            .filter_map(|ink| {
                let method = self.method(&ink.name);
                let value = self.value_under(&ink.name, method.as_ref());
                (value.2 != ValueSource::Default).then(|| (ink.name.clone(), value))
            })
            .collect();
    }

    /// The plate order under the file's applied order.
    fn file_order(&self) -> Vec<String> {
        match self.file.as_ref().map(|file| &file.order.order) {
            Some(Applied::Applied(order)) => {
                source_order(&self.plates, std::slice::from_ref(order))
                    .unwrap_or_else(|| self.plates.clone())
            }
            _ => self.plates.clone(),
        }
    }

    /// The inks again from the source order and the moves: each taken out and put directly after
    /// the one it follows, or first; a move whose ink or anchor is not there is skipped. One order
    /// for all, whatever is listed, for the picture goes by it.
    fn replay(&mut self) {
        let mut list = std::mem::take(&mut self.every);
        list.sort_by_key(|ink| {
            self.source
                .iter()
                .position(|name| *name == ink.name)
                .unwrap_or(usize::MAX)
        });
        for (ink, after) in &self.moves {
            let Some(from) = list.iter().position(|listed| listed.name == *ink) else {
                continue;
            };
            if after
                .as_ref()
                .is_some_and(|after| after == ink || !list.iter().any(|l| l.name == *after))
            {
                continue;
            }
            let moved = list.remove(from);
            let to = match after {
                Some(after) => list
                    .iter()
                    .position(|listed| listed.name == *after)
                    .map_or(list.len(), |at| at + 1),
                None => 0,
            };
            list.insert(to, moved);
        }
        self.every = list;
        self.pick();
    }

    /// The listed part of every ink again.
    fn pick(&mut self) {
        let listed = self.every.iter().filter(|ink| ink.listed);
        self.list = listed.cloned().collect();
    }

    /// Gives every ink its shade of `shades`.
    pub(crate) fn reshade(&mut self, shades: &HashMap<String, ([u8; 3], [f32; 3])>) {
        for ink in &mut self.every {
            ink.shade = shades.get(&ink.name).copied();
        }
        self.pick();
    }

    /// The ink of `name`, listed or not.
    pub fn find(&self, name: &str) -> Option<&ListedInk> {
        self.every.iter().find(|ink| ink.name == name)
    }

    /// The inks the composite shows, in print order: the one alone, else every ink, listed or
    /// not, less the hidden ones, each with its display color. Black holds whenever exactly one ink
    /// is shown: the one alone by a right click on every page, else the only
    /// shown ink the page uses, the shown inks it does not use left out; with two or more
    /// shown the switch has no effect.
    pub fn shown(&self) -> ShownInks {
        self.shown_in(self.overlay)
    }

    /// [`Inks::shown`] read in `overlay`.
    pub(crate) fn shown_in(&self, overlay: Overlay) -> ShownInks {
        let shown = |name: &str| {
            let (kind, opacity) = self.value(name, overlay);
            ShownInk {
                name: name.to_string(),
                color: self.shown_color(name, overlay),
                kind,
                opacity,
            }
        };
        match self.lone() {
            Some(lone) if self.alone.is_some() || self.black => ShownInks {
                inks: vec![shown(lone)],
                black: self.black,
                overlay,
                ..ShownInks::default()
            },
            _ => ShownInks {
                inks: self
                    .every
                    .iter()
                    .filter(|ink| !self.hidden(&ink.name))
                    .map(|ink| shown(&ink.name))
                    .collect(),
                overlay,
                ..ShownInks::default()
            },
        }
    }

    /// The inks as the file has them, whatever the user changed: the source order,
    /// each of the kind and the opacity the file gives it, read by the mode in force, in
    /// its own color for them on white, none hidden.
    pub fn filed(&self) -> ShownInks {
        let white = Substrate::default();
        let shown = |ink: &ListedInk| {
            let method = self.file_method(&ink.name);
            let (kind, opacity, _) = self.value_under(&ink.name, method.as_ref());
            let (kind, opacity) = read((kind, opacity), self.overlay);
            let near = |swatch| Some((swatch, shade_of(swatch, &white)?));
            let shade = (ink.swatch.filter(|_| kind.shaded())).and_then(near);
            ShownInk {
                name: ink.name.clone(),
                color: shade.map(|(swatch, shade)| {
                    WideColor::from_srgb(shade_of_kind(swatch, shade, (kind, opacity)))
                }),
                kind,
                opacity,
            }
        };
        ShownInks {
            inks: (self.source.iter())
                .filter_map(|name| self.find(name).map(shown))
                .collect(),
            overlay: self.overlay,
            ..ShownInks::default()
        }
    }

    /// Whether `color` for `ink` is the ink's own: its own color's RGB, or in Lab
    /// its own color's Lab at one decimal; such a value clears the change.
    pub fn own(&self, ink: &str, color: &DisplayColor) -> bool {
        if self.find(ink).is_none() {
            return false;
        }
        let (rgb, own_lab) = self.own_color(ink);
        match color {
            DisplayColor::Rgb(color) => rgb == Some(*color),
            DisplayColor::Lab { lab, .. } => {
                own_lab.is_some_and(|own| own.map(one_decimal) == lab.map(one_decimal))
            }
        }
    }

    /// The status line's part, message ids and their arguments, said one after another;
    /// empty while every ink is shown in its own color and `substrate`, whether the substrate is
    /// not white paper, is false.
    pub fn status(&self, substrate: bool) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
        let mut parts = Vec::new();
        // One ink alone: by a right click, or left by the eyes (another ink
        // hidden) and by the same count as black's; in black the picture is that film whatever
        // the eyes did.
        let alone = self
            .lone()
            .filter(|_| self.alone.is_some() || self.black || self.hidden_count() > 0);
        if let Some(alone) = alone {
            let id = if self.black {
                "status-inks-alone-black"
            } else {
                "status-inks-alone"
            };
            parts.push((id, vec![("ink", alone.to_string())]));
        } else if self.hidden_count() > 0
            || self.recolored()
            || self.kinds_changed()
            || self.opacities_changed()
            || self.order_changed()
            || substrate
            || self.values_from(ValueSource::File)
            || self.values_from(ValueSource::Host)
            || self.values_from(ValueSource::Method)
        {
            let all = self.list.len();
            let shown = all - self.hidden_count();
            parts.push((
                "status-inks-some",
                vec![("shown", shown.to_string()), ("all", all.to_string())],
            ));
        }
        if self.values_from(ValueSource::File) {
            parts.push(("status-inks-file", Vec::new()));
        }
        if self.values_from(ValueSource::Host) {
            parts.push(("status-inks-host", Vec::new()));
        }
        if self.values_from(ValueSource::Method) {
            parts.push(("status-inks-method", Vec::new()));
        }
        if self.recolored() {
            parts.push(("status-inks-recolored", Vec::new()));
        }
        if self.kinds_changed() {
            parts.push(("status-inks-kinds", Vec::new()));
        }
        if self.opacities_changed() {
            parts.push(("status-inks-opacity", Vec::new()));
        }
        if self.order_changed() {
            parts.push(("status-inks-order", Vec::new()));
        }
        if substrate {
            parts.push(("status-inks-substrate", Vec::new()));
        }
        parts
    }

    /// Turns the ink alone by a right click into the hidden set it stands for: every other
    /// listed ink hidden, it shown, whatever the eyes held before; the way back is forgotten.
    /// An ink hidden by hand and not listed now (the list is the page's plates while the file
    /// information is read, or for good when it is refused) stays in the set.
    fn settle(&mut self) {
        if let Some(alone) = self.alone.take() {
            self.hidden
                .extend(self.list.iter().map(|ink| ink.name.clone()));
            self.hidden.remove(&alone);
        }
    }

    /// Refuses an ink not listed (`ink.unknown`).
    pub(crate) fn known(&self, ink: &str) -> Result<(), Error> {
        if self.find(ink).is_some_and(|ink| ink.listed) {
            Ok(())
        } else {
            Err(Error::new("ink.unknown").arg("ink", ink))
        }
    }
}

/// The value several entries of one source give: none, the one they agree on, or `Differ`.
fn agreed<T: PartialEq>(values: impl Iterator<Item = T>) -> Applied<T> {
    let mut agreed = Applied::Absent;
    for value in values {
        agreed = match agreed {
            Applied::Absent => Applied::Applied(value),
            Applied::Applied(earlier) if earlier == value => Applied::Applied(earlier),
            _ => return Applied::Differ,
        };
    }
    agreed
}

/// A file's kind as the view's.
fn ink_kind(kind: FileKind) -> InkKind {
    match kind {
        FileKind::Normal => InkKind::Normal,
        FileKind::Opaque => InkKind::Opaque,
        FileKind::Technical => InkKind::Technical,
        FileKind::Varnish => InkKind::Varnish,
    }
}

/// An opacity 0–1 (clamped) on the plates' scale, ⌊v · 255 + 0.5⌋.
fn opacity_of(value: f64) -> u8 {
    let clamped = if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    };
    (clamped * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8
}

/// The kind a host's definition gives and its opacity: Varnish and Technical by their
/// class; a process, spot or white ink by its `opacity`,
/// none without it.
fn host_kind(definition: &InkDefinition) -> Option<(InkKind, u8)> {
    let opacity = definition.opacity.map(opacity_of);
    match definition.kind {
        InkClass::Varnish => Some((InkKind::Varnish, opacity.unwrap_or(0))),
        InkClass::Technical => Some((InkKind::Technical, opacity.unwrap_or(255))),
        _ => opacity.map(|opacity| {
            let kind = if opacity >= 128 {
                InkKind::Opaque
            } else {
                InkKind::Normal
            };
            (kind, opacity)
        }),
    }
}

/// The host's order over `base`, the file's order: each
/// `(ink, place)` is a laydown place from 1, absolute. The inks the host places take those
/// places, sorted by (place, place in `base`): each the first free place at or after its own
/// (clamped to the list's length), else the last free place before it; the other inks fill the
/// free places in `base`'s order. An ink not in `base`, or placed twice after its first, is
/// dropped.
pub fn host_places(base: &[String], places: &[(String, u32)]) -> Vec<String> {
    let count = base.len();
    // (the host's place, the place in `base`, the slot it asks for, the ink)
    let mut placed: Vec<(u32, usize, usize, &String)> = Vec::new();
    for (name, place) in places {
        let Some(index) = base.iter().position(|listed| listed == name) else {
            continue;
        };
        if placed.iter().any(|(_, _, _, earlier)| *earlier == name) {
            continue;
        }
        let want = usize::try_from(*place)
            .unwrap_or(usize::MAX)
            .clamp(1, count.max(1))
            - 1;
        placed.push((*place, index, want, name));
    }
    placed.sort();
    let mut slots: Vec<Option<&String>> = vec![None; count];
    for (_, _, want, name) in &placed {
        let free = (*want..count)
            .find(|&slot| slots.get(slot).is_some_and(Option::is_none))
            .or_else(|| {
                (0..*want)
                    .rev()
                    .find(|&slot| slots.get(slot).is_some_and(Option::is_none))
            });
        if let Some(slot) = free.and_then(|slot| slots.get_mut(slot)) {
            *slot = Some(*name);
        }
    }
    let mut rest = base
        .iter()
        .filter(|name| !placed.iter().any(|(_, _, _, placed)| placed == name));
    slots
        .into_iter()
        .filter_map(|slot| slot.or_else(|| rest.next()))
        .cloned()
        .collect()
}

/// A Lab value at one decimal, as the commands take it.
pub(crate) fn one_decimal(value: f32) -> f32 {
    (value * 10.0).round() / 10.0
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VisibleSettings {
    ink: String,
    on: bool,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InkSettings {
    ink: String,
}

/// The settings of `ink.alone`: the ink by its name or by its place, one of the two.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AloneSettings {
    #[serde(default)]
    ink: Option<String>,
    /// The place in the Inks list, from 1; no ink there, nothing changes.
    #[serde(default)]
    place: Option<usize>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BlackSettings {
    on: bool,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoInkSettings {}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RgbSettings {
    ink: String,
    r: u8,
    g: u8,
    b: u8,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LabSettings {
    ink: String,
    /// 0–100, one decimal.
    l: f32,
    /// −128–127, one decimal.
    a: f32,
    /// −128–127, one decimal.
    b: f32,
}

/// A kind as `ink.kind` takes it.
#[derive(Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum KindSetting {
    #[default]
    Normal,
    Opaque,
    #[serde(rename = "semi-opaque")]
    SemiOpaque,
    Technical,
    Varnish,
}

impl From<KindSetting> for ShownKind {
    fn from(kind: KindSetting) -> ShownKind {
        match kind {
            KindSetting::Normal => ShownKind::Normal,
            KindSetting::Opaque => ShownKind::Opaque,
            KindSetting::SemiOpaque => ShownKind::SemiOpaque,
            KindSetting::Technical => ShownKind::Technical,
            KindSetting::Varnish => ShownKind::Varnish,
        }
    }
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct KindSettings {
    ink: String,
    kind: KindSetting,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MethodSettings {
    ink: String,
    /// A built-in method's id or a name; none is Not Set.
    #[serde(default)]
    method: Option<String>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MoveSettings {
    ink: String,
    /// The place in the print order, 1 to the number of listed inks.
    to: usize,
}

/// What an ink command does to the inks of the window it runs in.
type Act<S> = fn(&mut RunContext<'_>, WindowId, &mut Inks, S) -> Result<(), Error>;

/// An ink command on the window it runs in.
struct OnInks<S> {
    spec: Spec,
    act: Act<S>,
    /// Composes again only where the inks shown differ, not on any change of the inks.
    by_shown: bool,
    /// For a command that changes which inks show: what the inks of a window linked with this one
    /// do before they show as this one's ([`Session::lead_inks`]).
    linked: Option<fn(&mut Inks)>,
}

impl<S> Command for OnInks<S>
where
    S: Serialize + serde::de::DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
{
    type Settings = S;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<NoOutput, Error> {
        let Some(window) = cx.window() else {
            return Ok(NoOutput {});
        };
        let shown = self.by_shown.then(|| cx.session().shown_inks(window));
        let Some(mut inks) = cx.session().take_inks(window) else {
            return Ok(NoOutput {});
        };
        let before = inks.clone();
        let done = (self.act)(cx, window, &mut inks, settings);
        let changed = shown.is_none() && inks != before;
        let led = self.linked.filter(|_| !inks.shows_as(&before));
        cx.session().put_inks(window, inks, changed);
        if let Some(first) = led {
            cx.session().lead_inks(window, first);
        }
        if let Some(shown) = shown {
            cx.session().compose_if_shown_differs(window, &shown);
        }
        done.map(|()| NoOutput {})
    }
}

/// Registers the thirteen ink commands.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    let bare = |key| Chord::new(Mods::NONE, key);
    r.command(OnInks::<VisibleSettings> {
        linked: Some(Inks::settle),
        spec: Spec::new(INK_VISIBLE),
        by_shown: false,
        act: |_, _, inks, s| {
            inks.known(&s.ink)?;
            // A click on an eye changes that ink and nothing else on the screen:
            // an ink alone first becomes the hidden set it stands for.
            inks.settle();
            if s.on {
                inks.hidden.remove(&s.ink);
            } else {
                inks.hidden.insert(s.ink);
            }
            Ok(())
        },
    })?;
    let mut alone = Spec::new(INK_ALONE);
    for (place, key) in (1..).zip(PLACE_KEYS) {
        alone = alone.also(bare(key), json!({ "place": place }));
    }
    r.command(OnInks::<AloneSettings> {
        linked: Some(|_| {}),
        spec: alone,
        by_shown: false,
        act: |_, _, inks, s| {
            match (s.ink, s.place) {
                (Some(ink), None) => {
                    inks.known(&ink)?;
                    inks.toggle_alone(ink);
                }
                (None, Some(place)) => {
                    let at = place.checked_sub(1).and_then(|at| inks.list.get(at));
                    if let Some(ink) = at.map(|ink| ink.name.clone()) {
                        inks.toggle_alone(ink);
                    }
                }
                _ => {
                    return Err(Error::new("command.settings")
                        .arg("id", INK_ALONE.as_str())
                        .arg("reason", "one of “ink” and “place”"));
                }
            }
            Ok(())
        },
    })?;
    r.command(OnInks::<NoInkSettings> {
        linked: Some(Inks::show_all),
        spec: Spec::new(INK_ALL)
            .menu(MenuPlace::new(MenuId::View, 5, 0))
            .chord(bare(Key::Digit0)),
        act: |_, _, inks, _| {
            inks.show_all();
            Ok(())
        },
        by_shown: false,
    })?;
    r.command(OnInks::<NoInkSettings> {
        linked: Some(|_| {}),
        spec: Spec::new(INK_ALONE_NEXT)
            .repeats()
            .menu(MenuPlace::new(MenuId::View, 5, 0))
            .chord(bare(Key::Period)),
        act: |_, _, inks, _| {
            inks.step(true);
            Ok(())
        },
        by_shown: false,
    })?;
    r.command(OnInks::<NoInkSettings> {
        linked: Some(|_| {}),
        spec: Spec::new(INK_ALONE_PREVIOUS)
            .repeats()
            .menu(MenuPlace::new(MenuId::View, 5, 0))
            .chord(bare(Key::Comma)),
        act: |_, _, inks, _| {
            inks.step(false);
            Ok(())
        },
        by_shown: false,
    })?;
    r.command(OnInks::<BlackSettings> {
        linked: Some(|_| {}),
        spec: Spec::new(INK_BLACK),
        by_shown: false,
        act: |_, _, inks, s| {
            inks.black = s.on;
            Ok(())
        },
    })?;
    r.command(OnInks::<RgbSettings> {
        linked: None,
        spec: Spec::new(INK_COLOR_RGB),
        by_shown: false,
        act: |_, _, inks, s| {
            inks.known(&s.ink)?;
            set_color(inks, s.ink, DisplayColor::Rgb([s.r, s.g, s.b]));
            Ok(())
        },
    })?;
    r.command(OnInks::<LabSettings> {
        linked: None,
        spec: Spec::new(INK_COLOR_LAB),
        by_shown: false,
        act: |cx, window, inks, s| {
            let outside = |value: f32, low: f32, high: f32| !(low..=high).contains(&value);
            if outside(s.l, 0.0, 100.0)
                || outside(s.a, -128.0, 127.0)
                || outside(s.b, -128.0, 127.0)
            {
                return Err(Error::new("command.settings")
                    .arg("id", INK_COLOR_LAB.as_str())
                    .arg("reason", "l is 0–100, a and b −128–127"));
            }
            inks.known(&s.ink)?;
            let lab = [s.l, s.a, s.b].map(one_decimal);
            let color = cx
                .session()
                .from_lab(window, lab)
                .ok_or_else(|| Error::new("ink.lab.refused").arg("ink", s.ink.clone()))?;
            set_color(inks, s.ink, DisplayColor::Lab { lab, color });
            Ok(())
        },
    })?;
    r.command(OnInks::<InkSettings> {
        linked: None,
        spec: Spec::new(INK_COLOR_RESET),
        by_shown: false,
        act: |_, _, inks, s| {
            inks.known(&s.ink)?;
            inks.colors.remove(&s.ink);
            Ok(())
        },
    })?;
    r.command(OnInks::<KindSettings> {
        linked: None,
        spec: Spec::new(INK_KIND),
        act: |_, _, inks, s| {
            inks.known(&s.ink)?;
            // The source's kind as the mode in force reads it clears the change: the ink
            // has the source's opacity again.
            let kind = ShownKind::from(s.kind);
            if kind == ShownKind::SemiOpaque {
                // The command has no percent: it brings back the source's alone.
                if inks.source_kind_in(&s.ink, Overlay::Simulation) != kind {
                    return Err(Error::new("ink.semi.refused").arg("ink", s.ink));
                }
                inks.kinds.remove(&s.ink);
            } else if kind == inks.source_kind(&s.ink) {
                inks.kinds.remove(&s.ink);
            } else {
                let kind = kind.ink_kind();
                inks.kinds.insert(s.ink, (kind, kind.opacity()));
            }
            Ok(())
        },
        by_shown: false,
    })?;
    r.command(OnInks::<MethodSettings> {
        linked: None,
        spec: Spec::new(INK_METHOD),
        act: |cx, _, inks, s| {
            inks.known(&s.ink)?;
            let method = s.method.as_deref();
            let choice = method.and_then(|name| inks.methods.named(name));
            // A name of the user's own comes by the library, which an extension opens.
            if let Some(name) = &choice
                && !cx.session().methods_open()
                && !inks.method_choices().contains(name)
            {
                return Err(Error::new("method.unknown").arg("method", name.id()));
            }
            // The file's choice is no change; while the file is being read it names none.
            if choice == inks.file_method(&s.ink) {
                inks.chosen.remove(&s.ink);
            } else {
                inks.chosen.insert(s.ink, choice);
            }
            inks.source_kinds();
            Ok(())
        },
        by_shown: true,
    })?;
    r.command(OnInks::<MoveSettings> {
        linked: None,
        spec: Spec::new(INK_ORDER_MOVE),
        by_shown: false,
        act: |_, _, inks, s| {
            inks.known(&s.ink)?;
            let count = inks.list.len();
            if !(1..=count).contains(&s.to) {
                return Err(Error::new("command.settings")
                    .arg("id", INK_ORDER_MOVE.as_str())
                    .arg("reason", format!("to is 1–{count}")));
            }
            let others: Vec<&str> = inks
                .list
                .iter()
                .map(|ink| ink.name.as_str())
                .filter(|name| *name != s.ink)
                .collect();
            let after =
                s.to.checked_sub(2)
                    .and_then(|at| others.get(at))
                    .map(|name| (*name).to_string());
            let at = inks.list.iter().position(|ink| ink.name == s.ink);
            if at.map(|at| at + 1) != Some(s.to) {
                inks.moves.push((s.ink, after));
                inks.replay();
            }
            Ok(())
        },
    })?;
    r.command(OnInks::<NoInkSettings> {
        linked: None,
        spec: Spec::new(INK_ORDER_RESET),
        by_shown: false,
        act: |_, _, inks, _| {
            inks.moves.clear();
            inks.replay();
            Ok(())
        },
    })
}

/// Sets `ink`'s display color; its own color clears the change.
pub(crate) fn set_color(inks: &mut Inks, ink: String, color: DisplayColor) {
    if inks.own(&ink, &color) {
        inks.colors.remove(&ink);
    } else {
        inks.colors.insert(ink, color);
    }
}
