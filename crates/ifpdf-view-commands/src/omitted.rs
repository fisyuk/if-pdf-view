//! What the engine left out of the part of the page the window shows,
//! and what it drew there with a repair:
//! the lists under the window's last message in
//! Messages, a row per object left out and a row per defect repaired; the frames of the rows shown
//! while Messages is open; the marks "Drawn with omissions" and "Drawn with repairs" of the page
//! shown, its triangle, which stands for the errors and warnings about the file too, and
//! its wrench; and the commands `omitted.show`, `omitted.list`,
//! `omitted.others`, `omitted.rows`, `repaired.show`, `repaired.list` and `notes.show`,
//! `remarks.list` of the remarks about the file and `messages.copy` of the open row;
//! and what a
//! note of the engine's leads to.
//! Where a click on a row
//! leads and its bold frame are `places.rs`'s.
//!
//! The sets are the cache's, by the window's document and its `Drawn::options()`
//! ([`ifpdf_view_drawing::TileCache::notes`]): a page not drawn yet has none known and is never
//! called clean. The notice is the window's: of the page's set, the records that meet the part
//! of the page the view shows now and every record without a place ([`Sight::meets`], the one
//! predicate every reader of both sets goes through); a page not shown has none. A page is drawn
//! with omissions when the engine's record holds an object, never by the words of its notes.
//! The engine's texts are shown word for word; no code or engine id is shown or
//! given. Nothing here joins Quality Control.
//!
//! A file that is not a PDF may give a spot ink no color: the composite leaves such an ink out, and
//! the notice names it with the objects.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use ifpdf_view_drawing::{
    Kind, LayerPlace, Omission, PageNote, PageNotes, Reason, Repair, RepairReason,
};
use ifpdf_view_extension::Level;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::places::{
    self, Kept, Open, Opened, PlaceGo, Places, REMARKS_SHOW, RemarksShowSettings, Which, page_rect,
};
use super::{InfoState, Session, WindowId, meter};
use crate::arrangement::PAGE_GO;
use crate::layers::ShownLayers;
use crate::panels::WRONG_ICON;
use crate::registry::{Command, CommandId, NoOutput, NoSettings, Spec};
use crate::remarks::{self, REMARKS_TITLE};
use crate::session::thumbnails::Signs;
use crate::view::{DrawState, View, apply, invert};
use crate::{
    Content, Error, Icon, Invocation, Language, Mark, Overlay, PageRect, PanelView, Registrar,
    RunContext, Shape, Space, Style, Text, TextKey,
};

/// `omitted.show`: an object of a page's list shown.
pub const OMITTED_SHOW: CommandId = CommandId::new("omitted.show");
/// `omitted.list`: a page's objects not drawn and notes as data.
pub const OMITTED_LIST: CommandId = CommandId::new("omitted.list");
/// `omitted.others`: the engine's notes in Messages shown or hidden.
pub const OMITTED_OTHERS: CommandId = CommandId::new("omitted.others");
/// `omitted.rows`: every row of the lists in Messages, or the first ones.
pub const OMITTED_ROWS: CommandId = CommandId::new("omitted.rows");

/// `repaired.show`: an object of a defect the engine repaired shown.
pub const REPAIRED_SHOW: CommandId = CommandId::new("repaired.show");
/// `notes.show`: the object a note of the engine's is about, shown.
pub const NOTES_SHOW: CommandId = CommandId::new("notes.show");
/// `repaired.list`: the objects of a page the engine drew with a repair, by defect.
pub const REPAIRED_LIST: CommandId = CommandId::new("repaired.list");
/// `remarks.list`: the errors, warnings and notes about the file as data.
pub const REMARKS_LIST: CommandId = CommandId::new("remarks.list");
/// `messages.copy`: the text of the open row on the clipboard.
pub const MESSAGES_COPY: CommandId = CommandId::new("messages.copy");

/// The rows each list shows until `omitted.rows` asks for all: two items each, 50 items, as
/// `TREE_CAP`. The frames share the bound.
const ROWS: usize = 25;
/// The two headings of Messages, by their text keys: what a sign at the page opens Messages at.
const OMITTED_TITLE: &str = "omitted-title";
const REPAIRED_TITLE: &str = "repaired-title";
/// The side of a sign at the page, the triangle or the wrench, and its distances, logical pixels:
/// from the page's corner, from the area's, and between the two.
const SIGN: f64 = 16.0;
const OUTSIDE: f64 = 6.0;
const INSIDE: f64 = 8.0;
const BETWEEN: f64 = 4.0;
/// The most objects of a defect in the window that are framed before its row is clicked.
const CROWD: usize = 25;
/// A wrench, our own: an object drawn with a repair.
const REPAIRED_ICON: Icon = Icon(
    "M14.6 3.6A5.6 5.6 0 0 0 9.2 11L3.6 16.6A2.7 2.7 0 0 0 7.4 20.4L13 14.8A5.6 5.6 0 0 0 20.4 \
     9.4L17 11.2L12.8 7Z",
);

/// The wrench at the page, from its box's top left corner: the outline of [`REPAIRED_ICON`], its
/// grid from 3 to 21 laid on [`SIGN`], its arcs cut into chords. One polygon and not
/// [`Shape::Lines`], which equals only itself: the overlay would be new at every look and the page
/// painted again at every move of the pointer.
const WRENCH: [[f64; 2]; 21] = [
    [10.3, 0.5],
    [8.4, 0.9],
    [6.8, 1.9],
    [5.7, 3.4],
    [5.3, 5.2],
    [5.5, 7.1],
    [0.5, 12.1],
    [0.0, 13.1],
    [0.1, 14.3],
    [0.7, 15.3],
    [1.7, 15.9],
    [2.9, 16.0],
    [3.9, 15.5],
    [8.9, 10.5],
    [10.8, 10.7],
    [12.6, 10.3],
    [14.1, 9.2],
    [15.1, 7.6],
    [15.5, 5.7],
    [12.4, 7.3],
    [8.7, 3.6],
];

/// A sign at the page: its box in the area, left, top, right and
/// bottom, how bad what it stands for is, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Sign {
    pub at: [f64; 4],
    /// Its color: red for an error, yellow for a warning.
    pub level: Level,
    pub name: Text,
    pub tip: Text,
    /// The text key of the heading its press opens Messages at.
    pub heading: &'static str,
}

/// What a sign may stand for: how bad it is, the sign's name, a sentence of its tooltip, and the
/// heading in Messages.
struct Cause {
    level: Level,
    name: &'static str,
    tip: &'static str,
    heading: &'static str,
}

const FILE_ERRORS: Cause = Cause {
    level: Level::Error,
    name: "remarks-mark",
    tip: "remarks-mark-tip",
    heading: REMARKS_TITLE,
};
const MISSING: Cause = Cause {
    level: Level::Error,
    name: "omitted-mark",
    tip: "omitted-mark-tip",
    heading: OMITTED_TITLE,
};
const FILE_WARNINGS: Cause = Cause {
    level: Level::Warning,
    name: "remarks-warning-mark",
    tip: "remarks-warning-mark-tip",
    heading: REMARKS_TITLE,
};
const CONVERTED: Cause = Cause {
    level: Level::Warning,
    name: "profiles-mark",
    tip: "profiles-mark-tip",
    heading: REMARKS_TITLE,
};
const KEPT_OFF: Cause = Cause {
    level: Level::Warning,
    name: "layers-kept-off-mark",
    tip: "layers-kept-off-mark-tip",
    heading: REMARKS_TITLE,
};
/// The wrench's one cause.
const MENDED: Cause = Cause {
    level: Level::Warning,
    name: "repaired-mark",
    tip: "repaired-mark-tip",
    heading: REPAIRED_TITLE,
};

/// What the triangle stands for, the worst first, whose color, name and heading it has: the worst
/// remark about the file is of the level `file`, an object of the page is `missing`, one is
/// `converted` by its embedded profile, and a layer the file keeps off is or may be on it, `kept_off`.
fn causes(file: Level, missing: bool, converted: bool, kept_off: bool) -> Vec<&'static Cause> {
    let causes = [
        (file == Level::Error).then_some(&FILE_ERRORS),
        missing.then_some(&MISSING),
        (file == Level::Warning).then_some(&FILE_WARNINGS),
        converted.then_some(&CONVERTED),
        kept_off.then_some(&KEPT_OFF),
    ];
    causes.into_iter().flatten().collect()
}

/// A tooltip of a sentence for each cause.
fn sentences(causes: &[&Cause]) -> Text {
    if let [one] = causes {
        return key(one.tip);
    }
    let mut parts = Vec::new();
    for cause in causes {
        if !parts.is_empty() {
            parts.push(Text::Plain(" ".to_string()));
        }
        parts.push(key(cause.tip));
    }
    Text::Join(parts)
}

/// A window's state of the lists in Messages: the notes unfolded, every row shown, and the open row,
/// one of either list or of the remarks about the file: opening one closes another's.
#[derive(Clone, Debug, Default)]
pub(crate) struct OmittedShown {
    pub others: bool,
    all: bool,
    pub open: Option<Open>,
}

impl OmittedShown {
    /// The rows each list shows: the first [`ROWS`], or all after `omitted.rows`.
    fn bound(&self, rows: usize) -> usize {
        if self.all { rows } else { rows.min(ROWS) }
    }

    /// The open row, when it is of what `view` shows ([`Open::holds`]).
    pub fn opened(&self, view: &View) -> Option<&Open> {
        self.open.as_ref().filter(|open| open.holds(view))
    }
}

/// The window's notice: of the page shown's set under the window's options,
/// the records that meet the part of the page the view shows now.
pub(crate) struct Omitted {
    /// The page shown.
    pub page: usize,
    /// The page shown's set; `None` while it is not drawn yet.
    notes: Option<Arc<PageNotes>>,
    /// The indices from 0, in the engine's order, of the set's omissions that meet ([`Sight`]).
    met: Vec<usize>,
    /// The inks of the page the picture lacks ([`colorless`]).
    inks: Vec<String>,
    /// What the notes tell of the part shown.
    told: Told,
    /// The row open in the window, when it is of what it shows, its turn's place among how many, and
    /// whether there are more.
    open: Option<(Opened, usize, Places)>,
    /// The rows kept from the click on the open row, while the window looks where it left it.
    kept: Option<Arc<Kept>>,
    /// Whether a list of places brought the window nearer ([`Session::zoomed_in`]).
    near: bool,
    shown: OmittedShown,
}

/// What the page's notes tell of the part of the page the window shows, where they name nothing in
/// it: "None" is said of a part a call has looked at, and of no other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told {
    /// An extension hides objects of it: the notes are of the drawings of the whole page,
    /// which may never have been made of this part.
    Hidden,
    /// It is drawn, or will be: a call in flight may still bring a record of it.
    Waiting,
    /// The drawing was stopped before a call looked at it.
    Stopped,
    /// The drawing was refused before a call looked at it.
    Refused,
    /// The notes tell of all of it.
    Whole,
}

impl Told {
    /// Of what `view` shows; `noted`: the page has notes, without which nothing is ever whole.
    fn of(view: &View, noted: bool) -> Told {
        if view.hides_paints() {
            return Told::Hidden;
        }
        if view.drawing() {
            return Told::Waiting;
        }
        let undrawn = match view.state() {
            DrawState::Stopped => Told::Stopped,
            DrawState::Refused(_) => Told::Refused,
            // The window may be finished while its margin is drawn.
            DrawState::Idle | DrawState::Drawing if noted => return Told::Whole,
            DrawState::Idle | DrawState::Drawing => return Told::Waiting,
        };
        if noted && view.processed() {
            Told::Whole
        } else {
            undrawn
        }
    }

    /// The word in the place of a number.
    fn word(self) -> &'static str {
        match self {
            Told::Waiting => "omitted-waiting-short",
            Told::Hidden | Told::Stopped | Told::Refused => "omitted-undrawn-short",
            Told::Whole => "omitted-none-short",
        }
    }

    /// The line where the list has no row; `noted` as in [`Told::of`].
    fn line(self, noted: bool) -> &'static str {
        match self {
            Told::Hidden => "omitted-left-out",
            Told::Waiting if noted => "omitted-drawing",
            Told::Waiting => "omitted-unknown",
            // After a refusal no advice: a page the engine cannot draw is refused each time.
            Told::Stopped => "omitted-undrawn-stopped",
            Told::Refused => "omitted-undrawn",
            Told::Whole => "omitted-none",
        }
    }
}

impl Omitted {
    /// Whether the engine counted objects of the page past its list: how many of them the window
    /// shows, or are listed by another call, is not known.
    fn more(&self) -> bool {
        (self.notes.iter()).any(|notes| !notes.more().is_empty())
    }

    /// Whether the notice has anything to tell: an object or an ink listed, or more past the list.
    fn any(&self) -> bool {
        !self.met.is_empty() || !self.inks.is_empty() || self.more()
    }

    /// The number of the notice: the records that meet and the inks, which carry no place, with a
    /// plus where there may be more; `None` where the list has none of them.
    fn number(&self) -> Option<String> {
        let count = self.met.len() + self.inks.len();
        (count > 0).then(|| at_least(count, self.more()))
    }

    /// The object rows of Messages in order: the records listed ([`Omitted::listed`]), each with its
    /// index in the page's whole list, then the page's `more` by reason, then the inks.
    fn rows(&self) -> Vec<Row<'_>> {
        let Some(notes) = self.notes.as_deref() else {
            return Vec::new();
        };
        let mut rows: Vec<Row<'_>> = (self.listed().into_iter())
            .filter_map(|index| Some(Row::Object(index, notes.omissions().get(index)?)))
            .collect();
        for (reason, _) in notes.more() {
            let like = (notes.omissions().iter()).find(|omission| omission.reason_id() == reason);
            rows.push(Row::More(reason, like));
        }
        rows.extend(self.inks.iter().map(|ink| Row::Ink(ink)));
        rows
    }

    /// The rows each list shows: the first [`ROWS`], or all after `omitted.rows`.
    fn bound(&self, rows: usize) -> usize {
        self.shown.bound(rows)
    }

    /// The omissions Messages lists: those kept from the click, whether they meet or not, then the
    /// others that meet, in the engine's order.
    fn listed(&self) -> Vec<usize> {
        let mut listed = (self.kept.iter())
            .flat_map(|kept| kept.omissions.iter().copied())
            .collect::<Vec<_>>();
        let known: HashSet<usize> = listed.iter().copied().collect();
        listed.extend((self.met.iter().copied()).filter(|index| !known.contains(index)));
        listed
    }

    /// The rows of "Repaired" Messages lists, of `repaired`: those kept from the click, then the
    /// others that meet, then the reasons without a defect.
    fn defects_listed<'a>(&self, repaired: &'a Repaired) -> Vec<Listed<'a>> {
        let kept = self.kept.as_deref().map_or(&[][..], |kept| &kept.defects);
        let meeting = |defect: usize| {
            repaired.rows.iter().find_map(|row| match row {
                RepairRow::Defect { at, met } if *at == defect => Some(&met[..]),
                _ => None,
            })
        };
        let of = |at: usize, line: Option<bool>| {
            let defect = repaired.notes.defects().get(at)?;
            let met = meeting(at);
            // Dimmed, it is told of by all its objects on the page.
            let told = met.unwrap_or(defect.objects());
            if met.is_none() && told.is_empty() {
                return None;
            }
            let unplaced = || {
                let one = told.len() <= 1 && !(defect.cut() && told.len() == 1);
                !one && (defect.cut() || repaired.at(told).any(|one| one.bounds().is_none()))
            };
            Some(Listed::Defect {
                at,
                told,
                dimmed: met.is_none(),
                unplaced: line.unwrap_or_else(unplaced),
            })
        };
        let known: HashSet<usize> = kept.iter().map(|(at, _)| *at).collect();
        let new = repaired.rows.iter().filter_map(|row| match row {
            RepairRow::Defect { at, .. } if known.contains(at) => None,
            RepairRow::Defect { at, .. } => of(*at, None),
            RepairRow::Unlisted(why) => Some(Listed::Reason(*why)),
        });
        (kept.iter())
            .filter_map(|(at, line)| of(*at, Some(*line)))
            .chain(new)
            .collect()
    }

    /// The place in turn of the open row, from 0, and its places, when `row` is it.
    fn turn(&self, row: Opened) -> Option<(usize, &Places)> {
        let (open, at, places) = self.open.as_ref()?;
        (*open == row).then_some((*at, places))
    }

    /// The buttons under the row `row`, which runs `show`, where it is the open one and has a place
    /// ([`places::buttons`]).
    fn buttons(&self, row: Opened, show: &Invocation) -> Option<Content> {
        let (at, places) = self.turn(row)?;
        places::buttons(at, (&places.list, places.more), self.near, show)
    }
}

/// What a note of the engine's leads to now ([`Session::note_leads`]).
pub(crate) struct Leads {
    called: Called,
    pub to: To,
}

/// What the row of a note is called, where the note has no layer's name.
enum Called {
    /// By the number of the object it names.
    Object,
    /// As the form XObject it names, by its number.
    Form,
    /// By the kinds of the objects it leads to; and the number of the only one, where that has one.
    /// The object the note names is then the content stream of the operator it is about.
    Kinds(Text, Option<[u32; 2]>),
}

pub(crate) enum To {
    /// Objects of the lists above, each with its place in turn among its row's ([`Places::list`])
    /// and its bounds, one at least; and whether there may be more.
    Records {
        turn: Vec<(Opened, usize, [f64; 4])>,
        more: bool,
    },
    /// Its own places, one at least.
    Places(Places),
    /// No place, and the text of why; none of a note with neither a mark nor an object.
    Nowhere(Option<&'static str>),
}

/// A row of "Repaired" as Messages lists it.
enum Listed<'a> {
    /// A defect: its index from 0 in [`PageNotes::defects`]; the places in [`PageNotes::repairs`] of
    /// the objects the row tells of, those that meet or, of a kept row with none, `dimmed`, all;
    /// and whether the line that not all the places are known stands under it.
    Defect {
        at: usize,
        told: &'a [usize],
        dimmed: bool,
        unplaced: bool,
    },
    /// [`RepairRow::Unlisted`].
    Reason(RepairReason),
}

/// Where the window looks at its page: all that the one predicate of its notice reads of the view.
/// Two are equal by value, so a notice made under one holds
/// under an equal one. The place is the view's present one, not that of a picture standing in for
/// it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sight {
    /// The page's device matrix and the visible part of the page, `None` for an area that shows
    /// none of it; both missing while the page's boxes are not read or refused ([`View::device`]).
    part: Option<([f64; 6], Option<[f64; 4]>)>,
    /// The offsets of the copies the stage shows: `[0, 0]` alone, or, while Seamless Print is on,
    /// every one of [`ifpdf_view_drawing::Repeat::offsets`], for the copies are this page's.
    offsets: Vec<[f64; 2]>,
}

impl Sight {
    /// The visible part is the box that bounds [`View::page_point`] of the area's four corners,
    /// met with [`View::stage`] (past it the area shows no page), in page points: from the page's
    /// top left, y down, unturned.
    pub(crate) fn of(view: &View) -> Sight {
        let part = view.device().and_then(|device| {
            let [left, top, right, bottom] = view.stage()?;
            let area = view.area();
            let corners = [
                [0.0, 0.0],
                [area.width, 0.0],
                [0.0, area.height],
                [area.width, area.height],
            ];
            let seen = bounding(corners.map(|corner| view.page_point(corner)))?;
            let part = [
                seen[0].max(left),
                seen[1].max(top),
                seen[2].min(right),
                seen[3].min(bottom),
            ];
            // An area wholly past the stage shows no part of the page.
            let empty = part[0] > part[2] || part[1] > part[3];
            Some((device, (!empty).then_some(part)))
        });
        let offsets = view
            .repetition()
            .map_or_else(|| vec![[0.0, 0.0]], |repeat| repeat.offsets());
        Sight { part, offsets }
    }

    /// Whether a record of the page shown, whichever set it is of, meets the part of it in sight,
    /// in any of its copies ([`Sight::copies`]). A record without bounds always meets.
    pub(crate) fn meets(&self, bounds: Option<[f64; 4]>) -> bool {
        bounds.is_none_or(|bounds| self.copies(bounds).next().is_some())
    }

    /// The offsets, in shown points, of the copies in which a record of these bounds meets the part
    /// in sight: the box that bounds the bounds' four corners as [`View::shown_point`] gives them,
    /// moved by the offset, meets the visible part, touching edges included. While the page's boxes
    /// are not read or refused, the page itself.
    pub(super) fn copies(
        &self,
        [left, bottom, right, top]: [f64; 4],
    ) -> impl Iterator<Item = [f64; 2]> {
        let corners = [[left, bottom], [right, bottom], [right, top], [left, top]];
        let shown =
            (self.part).and_then(|(device, _)| bounding(corners.map(|at| Some(apply(device, at)))));
        self.shown_copies(shown)
    }

    /// The same of a box already in shown points, `[left, top, right, bottom]`.
    pub(crate) fn shown_copies(&self, shown: Option<[f64; 4]>) -> impl Iterator<Item = [f64; 2]> {
        let placed = self.part.and_then(|(_, part)| Some((shown?, part)));
        (self.offsets.iter().copied()).filter(move |[dx, dy]| match placed {
            None => [*dx, *dy] == [0.0, 0.0],
            Some((_, None)) => false,
            Some(([x0, y0, x1, y1], Some(part))) => {
                x0 + dx <= part[2] && x1 + dx >= part[0] && y0 + dy <= part[3] && y1 + dy >= part[1]
            }
        })
    }
}

/// The window's repairs: the rows of "Repaired", of the set of the page shown and of
/// where the window looks. The status line, Messages, Pages and the marks of the page all ask it,
/// so none tells of a repair another does not. What the user sets in Messages is no part of it.
pub(crate) struct Repaired {
    notes: Arc<PageNotes>,
    sight: Sight,
    rows: Vec<RepairRow>,
}

/// The windows' last [`Repaired`], one for each: an ask of the same set from the same place gets
/// the kept one, for one comes at every move of the pointer.
pub(crate) type KeptRepaired = Mutex<HashMap<WindowId, Arc<Repaired>>>;

/// A row of "Repaired".
enum RepairRow {
    /// A defect: its index from 0 in [`PageNotes::defects`], and the places in
    /// [`PageNotes::repairs`] of its objects that meet ([`Sight::meets`]).
    Defect { at: usize, met: Vec<usize> },
    /// A reason the engine counted repairs of and lists no defect of.
    Unlisted(RepairReason),
}

/// A count as a text's `number`, with a plus where there may be more.
pub(crate) fn at_least(count: usize, more: bool) -> String {
    format!("{count}{}", if more { "+" } else { "" })
}

impl Repaired {
    /// A defect has a row where an object of it meets, or where it has an object left and the
    /// engine may have counted more of it, for those have no place; and so has a reason without a
    /// defect. A defect whose objects are all left out has none.
    fn of(notes: Arc<PageNotes>, sight: Sight) -> Repaired {
        let repairs = notes.repairs();
        let defects = notes.defects().iter().enumerate();
        let rows = (defects.filter_map(|(at, defect)| {
            let met: Vec<usize> = (defect.objects().iter().copied())
                .filter(|&place| {
                    (repairs.get(place)).is_some_and(|repair| sight.meets(repair.bounds()))
                })
                .collect();
            let counted = defect.cut() && !defect.objects().is_empty();
            (!met.is_empty() || counted).then_some(RepairRow::Defect { at, met })
        }))
        .chain(notes.unlisted().iter().copied().map(RepairRow::Unlisted))
        .collect();
        Repaired { notes, sight, rows }
    }

    /// The number of defects, for the heading and the status line; `None` with no row. Not of
    /// objects: one may be under several defects.
    fn number(&self) -> Option<String> {
        (!self.rows.is_empty()).then(|| at_least(self.rows.len(), self.notes.defects_cut()))
    }

    /// The repairs at `places`.
    fn at<'a>(&'a self, places: &'a [usize]) -> impl Iterator<Item = &'a Repair> {
        (places.iter()).filter_map(|&place| self.notes.repairs().get(place))
    }

    /// The places of the objects of the rows Messages shows that are framed, in the window. The
    /// objects of a defect are framed together or not at all: the open one's, but for the one in turn,
    /// whose frame is the bold one, and those of each other defect the engine lists whole, whose
    /// places are all known and of which at most [`CROWD`] are in the window.
    fn framed(&self, omitted: &Omitted) -> Vec<[f64; 4]> {
        let listed = omitted.defects_listed(self);
        let mut framed = Vec::new();
        for one in listed.iter().take(omitted.bound(listed.len())) {
            let Listed::Defect {
                at,
                told,
                dimmed: false,
                ..
            } = one
            else {
                continue;
            };
            let Some(defect) = self.notes.defects().get(*at) else {
                continue;
            };
            let turn = omitted.turn(Opened::Defect(*at)).map(|(at, _)| at);
            let whole = || {
                !defect.cut()
                    && told.len() <= CROWD
                    && (self.at(defect.objects())).all(|repair| repair.bounds().is_some())
            };
            if turn.is_none() && !whole() {
                continue;
            }
            let placed = self.at(defect.objects()).filter_map(Repair::bounds);
            framed.extend(
                (placed.enumerate())
                    .filter(|(at, bounds)| turn != Some(*at) && self.sight.meets(Some(*bounds)))
                    .map(|(_, bounds)| bounds),
            );
        }
        framed
    }
}

/// The frame of the object at `place`, on the page `view` shows, in the colors of `level`; `strong`
/// for the open row's in turn and for a place shown. It goes round the part of it the page shows.
fn frame(view: &View, place: PageRect, strong: bool, level: Level) -> Mark {
    let PageRect {
        page,
        left,
        bottom,
        right,
        top,
    } = places::part_shown(view, place);
    Mark {
        space: Space::Page(page),
        shape: Shape::Frame {
            corners: [[left, bottom], [right, bottom], [right, top], [left, top]],
            strong,
        },
        style: Style::Sign(level),
    }
}

/// [`frame`] in every copy of the page in which `sight` has the object, as the sign
/// counts them. The part the page shows is cut at home, once; then the frame moves by the copy's
/// offset, in shown points: a place moved before the cut would be cut by the page's own edge.
pub(super) fn frames(
    view: &View,
    sight: &Sight,
    place: PageRect,
    strong: bool,
    level: Level,
) -> Vec<Mark> {
    let home = frame(view, place, strong, level);
    let bounds = [place.left, place.bottom, place.right, place.top];
    let moved = |[dx, dy]: [f64; 2]| {
        let mut mark = home.clone();
        if [dx, dy] != [0.0, 0.0]
            && let Shape::Frame { corners, .. } = &mut mark.shape
        {
            let device = view.device()?;
            let back = invert(device)?;
            *corners = corners.map(|corner| {
                let [x, y] = apply(device, corner);
                apply(back, [x + dx, y + dy])
            });
        }
        Some(mark)
    };
    sight.copies(bounds).filter_map(moved).collect()
}

/// The box `[left, top, right, bottom]` that bounds the points; `None` where one is missing.
pub(crate) fn bounding(points: impl IntoIterator<Item = Option<[f64; 2]>>) -> Option<[f64; 4]> {
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for point in points {
        let [x, y] = point?;
        out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
    }
    Some(out)
}

/// An object row of Messages, of the page shown.
enum Row<'a> {
    /// An omission: its index from 0 in the page's list, the omission.
    Object(usize, &'a Omission),
    /// A reason of the page's `more`: the engine's reason id, and an omission of the page with
    /// that id, whose engine text stands for a reason this View does not know.
    More(&'a str, Option<&'a Omission>),
    /// An ink of the page with no color, by name.
    Ink(&'a str),
}

/// The spot inks of `page` the picture of `view` lacks for want of a color: an ink to which the
/// file, no PDF, gives none ([`ifpdf_view_document::FormatInk::cmyk`]), shown with the others and
/// not in black, with no color chosen for it. The composite leaves its plate out.
fn colorless(document: &ifpdf_view_document::Document, page: usize, view: &View) -> Vec<String> {
    let Some(file) = document.format() else {
        return Vec::new();
    };
    let shown = view.inks().shown();
    let of_page = (page.checked_sub(1).and_then(|at| file.pages().get(at))).into_iter();
    (of_page.flat_map(|page| &page.inks))
        .filter_map(|ink| file.inks().get(*ink))
        .filter(|ink| ink.process().is_none() && ink.cmyk.is_none() && !shown.black)
        .filter(|ink| (shown.inks.iter()).any(|one| one.name == ink.name && one.color.is_none()))
        .map(|ink| ink.name.clone())
        .collect()
}

impl Session {
    /// The window's notice, by one look of the cache and [`Sight`]; `None` with no document.
    pub(crate) fn omitted(&self, window: WindowId) -> Option<Omitted> {
        let view = self.views.get(&window)?;
        let open = view.document.and_then(|id| self.documents.get(&id))?;
        let notes = self
            .cache
            .notes(&open.document, view.page, &view.drawn_whole());
        let sight = Sight::of(view);
        let met = (notes.iter())
            .flat_map(|notes| notes.omissions().iter().enumerate())
            .filter(|(_, omission)| sight.meets(omission.bounds()))
            .map(|(index, _)| index)
            .collect();
        let inks = match notes {
            Some(_) => colorless(&open.document, view.page, view),
            None => Vec::new(),
        };
        let opened = view.omitted.opened(view);
        let open = opened.and_then(|open| {
            let places = self.places(window, view.page, open.row)?;
            Some((open.row, open.at, places))
        });
        let kept = opened
            .and_then(|open| open.kept.clone())
            .filter(|kept| kept.sight == sight);
        let told = Told::of(view, notes.is_some());
        Some(Omitted {
            page: view.page,
            notes,
            met,
            inks,
            told,
            open,
            kept,
            near: view.zoomed_in.is_some(),
            shown: view.omitted.clone(),
        })
    }

    /// The window's repairs, made anew only when the page's set or the window's sight changed;
    /// `None` with no document or a page not drawn yet.
    pub(crate) fn repaired(&self, window: WindowId) -> Option<Arc<Repaired>> {
        let view = self.views.get(&window)?;
        let notes = self.page_notes(window, view.page)?;
        let sight = Sight::of(view);
        let mut kept = (self.repaired.lock()).unwrap_or_else(PoisonError::into_inner);
        let same = (kept.get(&window))
            .filter(|kept| Arc::ptr_eq(&kept.notes, &notes) && kept.sight == sight);
        if let Some(same) = same {
            return Some(Arc::clone(same));
        }
        let made = Arc::new(Repaired::of(notes, sight));
        kept.insert(window, Arc::clone(&made));
        Some(made)
    }

    /// The set of a page of the window's document under its options, nothing hidden by an extension;
    /// `None` with no document or the page not drawn yet.
    pub(super) fn page_notes(&self, window: WindowId, page: usize) -> Option<Arc<PageNotes>> {
        let view = self.views.get(&window)?;
        let open = view.document.and_then(|id| self.documents.get(&id))?;
        self.cache.notes(&open.document, page, &view.drawn_whole())
    }

    /// What the notes "Engine notes" shows lead to; empty while it is folded.
    pub(crate) fn notes_lead(&self, window: WindowId, omitted: &Omitted) -> Vec<Leads> {
        let Some(notes) = (omitted.notes.as_deref()).filter(|_| omitted.shown.others) else {
            return Vec::new();
        };
        (0..omitted.bound(notes.notes().len()))
            .map_while(|at| self.note_leads(window, omitted.page, notes, at))
            .collect()
    }

    /// What the note `at`, from 0, of `notes`, those of `page`, leads to: one with a mark to records
    /// of the lists above, one that concerns objects drawn as written to those
    /// ([`PageNotes::concerned`]), one on optional content to the content of its layer on the page
    /// shown, another with an object to the placements of a form XObject. `None` where there is no
    /// such note.
    pub(super) fn note_leads(
        &self,
        window: WindowId,
        page: usize,
        notes: &PageNotes,
        at: usize,
    ) -> Option<Leads> {
        let note = notes.notes().get(at)?;
        let view = self.views.get(&window)?;
        if notes.carried(note) || notes.repaired(note) {
            let to = record_places(notes, note);
            let called = Called::Object;
            return Some(Leads { called, to });
        }
        if let Some(leads) = concerned_places(page, notes, note) {
            return Some(leads);
        }
        let (form, to) = match note.object() {
            Some(object) if note.of_optional_content() => {
                (false, self.layer_place(view, page, object))
            }
            Some(object) => {
                let layers = self.shown_layers(window);
                self.form_places(view, page, object, layers.as_ref())
            }
            None => (false, To::Nowhere(None)),
        };
        let called = if form { Called::Form } else { Called::Object };
        Some(Leads { called, to })
    }

    /// Where the content of the layer, or of the rule over layers, `object` is on `page`: known of
    /// the page shown alone, by its walk.
    fn layer_place(&self, view: &View, page: usize, object: [u32; 2]) -> To {
        if view.means || page != view.page {
            return To::Nowhere(Some(NO_PLACE));
        }
        let place = match self.walk_held(view) {
            None => return To::Nowhere(Some(WAITING)),
            Some(walk) => walk.as_ref().ok().and_then(|walk| walk.layer(object)),
        };
        match place {
            Some(LayerPlace::At(bounds)) => To::Places(Places {
                list: vec![page_rect(page, bounds)],
                more: false,
            }),
            Some(LayerPlace::Hidden) => To::Nowhere(Some(HIDDEN)),
            None => To::Nowhere(Some(NO_PLACE)),
        }
    }

    /// Whether `object` is a form XObject, and its placements on `page` by the file information, in
    /// its order: the box of its `/BBox` where the content places it. Left out are those off the page
    /// and those the layers shown hide, by the rule of Objects ([`crate::layers::hidden`]).
    fn form_places(
        &self,
        view: &View,
        page: usize,
        object: [u32; 2],
        layers: Option<&ShownLayers<'_>>,
    ) -> (bool, To) {
        let unknown = (false, To::Nowhere(Some(NO_PLACE)));
        let data = match view.document.and_then(|id| self.file_info(id)) {
            Some(InfoState::Reading) => return (false, To::Nowhere(Some(WAITING))),
            Some(InfoState::Ready(info)) => info.report.as_ref().map(|report| &report.data),
            Some(InfoState::Failed(_)) | None => return unknown,
        };
        let (Ok(data), Ok(number)) = (data, u32::try_from(page)) else {
            return unknown;
        };
        let mut forms = data.forms.iter().flatten();
        let Some(form) = forms.find(|form| form.id == object) else {
            return unknown;
        };
        let shown = data.pages.iter().find(|page| {
            let numbers = &mut page.numbers.iter();
            numbers.any(|[first, last]| (*first..=*last).contains(&number))
        });
        let wide = (view.page_boxes().and_then(|boxes| boxes.as_ref().ok()))
            .is_some_and(|boxes| view.page == page && boxes.cropped().is_some());
        let area = shown.and_then(|page| {
            let boxes = page.boxes.as_ref()?;
            Some(if wide { boxes.media } else { boxes.crop })
        });
        let mut hidden = false;
        let mut list = Vec::new();
        for placement in form.placements.iter().filter(|one| one.page == number) {
            let [left, bottom, right, top] = form.bbox;
            let corners = [[left, bottom], [right, bottom], [right, top], [left, top]];
            let bounds = meter::bounds(&corners.map(|corner| apply(placement.matrix, corner)));
            if area.is_some_and(|area| meter::cut(bounds, area).is_none()) {
                continue;
            }
            let hides = |shown| crate::layers::hidden(&placement.oc, &data.layers, shown);
            if layers.is_some_and(hides) {
                hidden = true;
            } else {
                list.push(page_rect(page, bounds));
            }
        }
        let to = if !list.is_empty() {
            To::Places(Places { list, more: false })
        } else if hidden {
            To::Nowhere(Some(HIDDEN))
        } else {
            To::Nowhere(Some(NO_PLACE))
        };
        (true, to)
    }

    /// The inks of a page of the window's document its picture lacks ([`colorless`]).
    fn page_colorless(&self, window: WindowId, page: usize) -> Vec<String> {
        (self.views.get(&window))
            .and_then(|view| Some((view, self.documents.get(&view.document?)?)))
            .map_or_else(Vec::new, |(view, open)| {
                colorless(&open.document, page, view)
            })
    }

    /// The status line's part "Drawn with omissions (2 objects): see Messages" of the window's
    /// notice, counting its objects, that of its repairs, counting their defects, or one of both;
    /// with no number of objects where the engine only counted them; none for a window with neither
    /// or a page not drawn yet.
    pub fn omitted_status(&self, window: WindowId) -> Option<Text> {
        let omitted = (self.omitted(window).filter(Omitted::any)).map(|omitted| omitted.number());
        let repaired = (self.repaired(window)).and_then(|repaired| repaired.number());
        // The argument `number` picks the plural (`texts.rs`).
        Some(match (omitted, repaired) {
            (Some(Some(omitted)), Some(repaired)) => message(
                "status-omitted-repaired",
                &[("omitted", omitted), ("repaired", repaired)],
            ),
            (Some(None), Some(repaired)) => {
                message("status-omitted-some-repaired", &[("repaired", repaired)])
            }
            (Some(Some(omitted)), None) => message("status-omitted", &[("number", omitted)]),
            (Some(None), None) => key("status-omitted-some"),
            (None, Some(repaired)) => message("status-repaired", &[("number", repaired)]),
            (None, None) => return None,
        })
    }

    /// The signs at the page that stand, the triangle and the wrench: the triangle, when the
    /// window's notice has anything or the file has errors or warnings, a made PDF's known
    /// before the page is drawn, any other's after it, with the file's
    /// information, and the wrench, when "Repaired" has a row.
    /// The wrench alone stands in the triangle's place, which never depends on it; with the
    /// triangle, right of it, or left of it where it would cross the area's right edge. A sign's
    /// box, [`SIGN`] on a side, is the overlay's, the press's, the pointer's and that of its texts.
    pub fn signs(&self, window: WindowId) -> [Option<Sign>; 2] {
        let missing = (self.omitted(window)).is_some_and(|omitted| omitted.any());
        let page = self.view(window).map_or(0, View::page);
        let converted = self.converted_on(window, page);
        let file = remarks::worst(self.remarks(window));
        let causes = causes(file, missing, converted, self.kept_off_here(window));
        let mended = (self.repaired(window)).is_some_and(|repaired| !repaired.rows.is_empty());
        let place = (!causes.is_empty() || mended).then(|| self.sign_place(window));
        let Some(([left, top], width)) = place.flatten() else {
            return [None, None];
        };
        let beside = if left + 2.0 * SIGN + BETWEEN <= width {
            left + SIGN + BETWEEN
        } else {
            left - SIGN - BETWEEN
        };
        let wrench = if causes.is_empty() { left } else { beside };
        let sign = |left: f64, causes: &[&Cause]| {
            let worst = causes.first()?;
            Some(Sign {
                at: [left, top, left + SIGN, top + SIGN],
                level: worst.level,
                name: key(worst.name),
                tip: sentences(causes),
                heading: worst.heading,
            })
        };
        let mended = if mended { &[&MENDED][..] } else { &[] };
        [sign(left, &causes), sign(wrench, mended)]
    }

    /// The top left corner of the first sign at the page, and the area's width: 6 outside the shown
    /// page's top right corner, or, where the sign would not stand there wholly inside the part of the
    /// document area with nothing laid over it ([`Session::set_free_top`]), 8 inside that part's top
    /// right corner.
    fn sign_place(&self, window: WindowId) -> Option<([f64; 2], f64)> {
        let view = self.views.get(&window)?;
        let (area, free) = (view.area(), view.free_top());
        // The shown box's top right corner, whatever the turns and the mirror: `affine` maps
        // the page onto `[0, sides]` from the origin.
        let corner = view.page_size().map(|size| {
            let ([x, y], [width, _]) = (view.origin(), view.orientation().sides(size));
            [x + width * view.scale(), y]
        });
        let at = corner
            .map(|[x, y]| [x + OUTSIDE, y - OUTSIDE - SIGN])
            .filter(|&[left, top]| {
                left >= 0.0 && top >= free && left + SIGN <= area.width && top + SIGN <= area.height
            });
        let at = at.unwrap_or([area.width - INSIDE - SIGN, free + INSIDE]);
        Some((at, area.width))
    }

    /// The sign whose box `at`, a point of the area, is inside, the triangle or the wrench, by the
    /// text key of its heading in Messages: a primary press there is the sign's, ahead of the
    /// current tool.
    pub fn omitted_press(&self, window: WindowId, at: [f64; 2]) -> Option<&'static str> {
        self.signs(window).into_iter().flatten().find_map(|sign| {
            let [left, top, right, bottom] = sign.at;
            let inside = (left..=right).contains(&at[0]) && (top..=bottom).contains(&at[1]);
            inside.then_some(sign.heading)
        })
    }

    /// The pointer over the box of the triangle or of the wrench: the arrow, whatever tool is
    /// current, at the pointer's last place; none elsewhere or with no sign.
    pub fn omitted_shape(&self, window: WindowId) -> Option<crate::PointerShape> {
        let (at, _) = self.views.get(&window)?.pointer_at()?;
        self.omitted_press(window, at)
            .is_some()
            .then(crate::PointerShape::default)
    }

    /// What the engine left out of the part of the page shown the window shows, on it: the
    /// signs at the page ([`Session::signs`]), the triangle and the wrench, 16 logical pixels in
    /// [`Style::Sign`] of their level; and while Messages is the window's open drawer, whatever tool is
    /// current, the frames of the objects of its rows in the window: yellow of the warnings about the
    /// file and of the repairs ([`Repaired::framed`]), red over them of the errors about the file and
    /// of each object row that has bounds, and last, bold, that of the open row's place in turn, not
    /// there in a dark step of its blinking.
    pub fn omitted_overlay(&self, window: WindowId, overlay: &mut Overlay) {
        let [triangle, wrench] = self.signs(window);
        if let Some(Sign { at, level, .. }) = triangle {
            let [left, top, ..] = at;
            let middle = left + SIGN / 2.0;
            let shapes = [
                Shape::Polygon(vec![
                    [middle, top],
                    [left + SIGN, top + SIGN],
                    [left, top + SIGN],
                ]),
                Shape::Line([middle, top + 6.0], [middle, top + 11.0]),
                Shape::Line([middle, top + 12.0], [middle, top + 14.0]),
            ];
            for shape in shapes {
                overlay.push(Mark {
                    space: Space::Surface,
                    shape,
                    style: Style::Sign(level),
                });
            }
        }
        if let Some(Sign { at, level, .. }) = wrench {
            let [left, top, ..] = at;
            overlay.push(Mark {
                space: Space::Surface,
                shape: Shape::Polygon(WRENCH.map(|[x, y]| [left + x, top + y]).to_vec()),
                style: Style::Sign(level),
            });
        }
        // Whether the bold frame is lit is asked at every look, with none too.
        let bold = self.bold(window);
        let lit = bold.is_some_and(|(open, ..)| self.lit(window, open));
        let Some(view) = (self.views.get(&window)).filter(|_| self.messages_open(window)) else {
            return;
        };
        // Yellow, red over them, the bold one last; equal boxes of one level and weight are one.
        let mut thin = self.remarks_framed(view, window);
        if let Some(omitted) = self.omitted(window)
            && let Some(notes) = omitted.notes.as_deref()
        {
            let page = omitted.page;
            if let Some(repaired) = self.repaired(window) {
                let framed = repaired.framed(&omitted).into_iter();
                thin.extend(framed.map(|bounds| (Level::Warning, page_rect(page, bounds))));
            }
            // Messages' object rows are the records listed before the page's `more`: the first rows
            // shown are of them.
            let listed = omitted.listed();
            let meets: HashSet<usize> = omitted.met.iter().copied().collect();
            let bound = omitted.bound(listed.len() + notes.more().len());
            let framed = (listed.into_iter().take(bound))
                .filter(|index| meets.contains(index))
                .filter(|index| omitted.turn(Opened::Omission(*index)).is_none())
                .filter_map(|index| notes.omissions().get(index)?.bounds());
            thin.extend(framed.map(|bounds| (Level::Error, page_rect(page, bounds))));
        }
        let sight = Sight::of(view);
        let mut drawn = HashSet::new();
        for level in [Level::Warning, Level::Error] {
            for (_, place) in thin.iter().filter(|(of, _)| *of == level) {
                let sides = [place.left, place.bottom, place.right, place.top];
                if drawn.insert((level == Level::Error, sides.map(f64::to_bits))) {
                    let copies = frames(view, &sight, *place, false, level);
                    copies.into_iter().for_each(|mark| overlay.push(mark));
                }
            }
        }
        if let Some((_, level, place)) = bold.filter(|_| lit) {
            let copies = frames(view, &sight, place, true, level);
            copies.into_iter().for_each(|mark| overlay.push(mark));
        }
    }

    /// The places of the remarks about the file that are framed on the page `window` shows, in sight,
    /// but for the one in turn: by the rule of a defect ([`Repaired::framed`]), all of a remark or
    /// none.
    fn remarks_framed(&self, view: &View, window: WindowId) -> Vec<(Level, PageRect)> {
        let sight = Sight::of(view);
        let open = view.omitted.opened(view);
        let mut framed = Vec::new();
        for (index, remark) in self.remarks(window).iter().enumerate() {
            let turn = open.filter(|open| open.row == Opened::Remark(index));
            let met: Vec<(usize, PageRect)> = (remark.places.iter().copied().enumerate())
                .filter(|(_, place)| {
                    let sides = [place.left, place.bottom, place.right, place.top];
                    place.page == view.page && sight.meets(Some(sides))
                })
                .collect();
            if turn.is_none() && (remark.more || met.len() > CROWD) {
                continue;
            }
            let others = met
                .into_iter()
                .filter(|(at, _)| turn.is_none_or(|open| open.at != *at));
            framed.extend(others.map(|(_, place)| (remark.level, place)));
        }
        framed
    }

    /// The open row of `window` where it is a remark's: its index in [`Session::remarks`] and its place
    /// in turn, both from 0.
    pub(crate) fn remark_turn(&self, window: WindowId) -> Option<(usize, usize)> {
        let view = self.views.get(&window)?;
        view.omitted.opened(view).and_then(|open| match open.row {
            Opened::Remark(index) => Some((index, open.at)),
            _ => None,
        })
    }

    /// The rows Messages lists of both lists of the page shown, for a click on one of them to keep.
    pub(super) fn rows_listed(&self, window: WindowId) -> places::RowsListed {
        let Some(omitted) = self.omitted(window) else {
            return (Vec::new(), Vec::new());
        };
        let defects = self.repaired(window).map_or_else(Vec::new, |repaired| {
            let listed = omitted.defects_listed(&repaired).into_iter();
            let defects = listed.filter_map(|one| match one {
                Listed::Defect { at, unplaced, .. } => Some((at, unplaced)),
                Listed::Reason(_) => None,
            });
            defects.collect()
        });
        (omitted.listed(), defects)
    }

    /// The page of a command on the lists: the window's by default; one the document lacks is the
    /// error of `barcodes.list`.
    fn omitted_page(&self, window: WindowId, page: Option<usize>) -> Result<usize, Error> {
        let view = self.views.get(&window);
        let (shown, pages) = view.map_or((1, 0), |view| (view.page, view.pages));
        let page = page.unwrap_or(shown);
        if view.is_some_and(|view| view.document.is_some()) && !(1..=pages).contains(&page) {
            return Err(Error::new("barcodes.page").arg("page", page));
        }
        Ok(page)
    }

    /// `omitted.show`: goes to the page of the omission `at` (from 1) of a page's list, the
    /// window's page by default, brings its place where known and makes it the window's open one, all
    /// one step of the history ([`Session::show_row`]). With no `at`, closes
    /// the open one; with no document, nothing; an `at` the list lacks is `omitted.object`.
    fn show_omitted(
        &mut self,
        window: WindowId,
        page: Option<usize>,
        at: Option<usize>,
    ) -> Result<(), Error> {
        let Some(at) = at else {
            self.with_view(window, |view| view.omitted.open = None);
            return Ok(());
        };
        if !self.has_document(window) {
            return Ok(());
        }
        let page = self.omitted_page(window, page)?;
        let row = at.checked_sub(1).map(Opened::Omission);
        let (row, places) = row
            .and_then(|row| Some((row, self.places(window, page, row)?)))
            .ok_or_else(|| Error::new("omitted.object").arg("page", page).arg("at", at))?;
        let by = omitted_run(page, at);
        self.show_row(window, page, row, &places, Which::Own, by)
    }

    /// `repaired.show`: as `omitted.show`, of the defect `at` (from 1) of a page's list: brings one
    /// of its objects with a place, `which` ([`Session::show_row`]). An `at` the
    /// list lacks, or one with no object left, is `repaired.defect`.
    fn show_repaired(
        &mut self,
        window: WindowId,
        page: Option<usize>,
        at: Option<usize>,
        which: Which,
    ) -> Result<(), Error> {
        let Some(at) = at else {
            self.with_view(window, |view| view.omitted.open = None);
            return Ok(());
        };
        if !self.has_document(window) {
            return Ok(());
        }
        let page = self.omitted_page(window, page)?;
        let row = at.checked_sub(1).map(Opened::Defect);
        let (row, places) = row
            .and_then(|row| Some((row, self.places(window, page, row)?)))
            .ok_or_else(|| {
                Error::new("repaired.defect")
                    .arg("page", page)
                    .arg("at", at)
            })?;
        self.show_row(window, page, row, &places, which, repaired_run(page, at))
    }

    /// `notes.show`: goes to what the note `at` (from 1) of a page is about, as `omitted.show`: to
    /// `which` of its own places, "Engine notes" unfolded so that its row is there, or to one of the
    /// objects of the lists above, whose row becomes the open one, so that it says where the turn is
    /// and has the buttons, which go by its own turn. The note's own row has none then, so each press
    /// on it goes on to the next of the note's; the first
    /// is the first in sight, else the first of all. A note the page lacks, or one
    /// with no place known now, is `notes.place`.
    fn show_note(
        &mut self,
        window: WindowId,
        page: Option<usize>,
        at: Option<usize>,
        go: Option<PlaceGo>,
    ) -> Result<(), Error> {
        let Some(at) = at else {
            self.with_view(window, |view| view.omitted.open = None);
            return Ok(());
        };
        if !self.has_document(window) {
            return Ok(());
        }
        let page = self.omitted_page(window, page)?;
        let refused = || Error::new("notes.place").arg("page", page).arg("at", at);
        let index = at.checked_sub(1).ok_or_else(refused)?;
        let leads = (self.page_notes(window, page))
            .and_then(|notes| self.note_leads(window, page, &notes, index))
            .ok_or_else(refused)?;
        let by = note_run(page, at);
        match leads.to {
            To::Nowhere(_) => Err(refused()),
            To::Places(places) => {
                let which = Which::of(None, go);
                self.show_row(window, page, Opened::Note(index), &places, which, by)?;
                self.with_view(window, |view| view.omitted.others = true);
                Ok(())
            }
            To::Records { turn, .. } => {
                let next = self.views.get(&window).and_then(|view| {
                    let here = page == view.page;
                    let open = (view.omitted.opened(view).filter(|_| here))
                        .and_then(|open| turn_of(&turn, open.row, open.at));
                    let sight = Sight::of(view);
                    let first = || {
                        let seen = |one: &(_, _, _)| here && sight.meets(Some(one.2));
                        turn.iter().position(seen).unwrap_or(0)
                    };
                    let go = go.unwrap_or(PlaceGo::Next);
                    turn.get(open.map_or_else(first, |at| go.from(at, turn.len())))
                });
                let &(row, place, _) = next.ok_or_else(refused)?;
                let places = self.places(window, page, row).ok_or_else(refused)?;
                self.show_row(window, page, row, &places, Which::At(place + 1), by)
            }
        }
    }

    /// The number of the object the open row `open` is at, where the engine gives one.
    fn object_in_turn(&self, window: WindowId, open: &Open) -> Option<[u32; 2]> {
        let notes = self.page_notes(window, open.page)?;
        match open.row {
            Opened::Omission(at) => notes.omissions().get(at)?.object(),
            Opened::Defect(at) => {
                let objects = notes.defects().get(at)?.objects().iter();
                let repairs = objects.filter_map(|&at| notes.repairs().get(at));
                (repairs.filter(|repair| repair.bounds().is_some()))
                    .nth(open.at)?
                    .object()
            }
            Opened::Note(at) => {
                let note = notes.notes().get(at)?;
                // Those with a place alone.
                let (objects, _) = notes.concerned(note);
                match objects.is_empty() {
                    true => note.object(),
                    false => objects.get(open.at)?.object(),
                }
            }
            Opened::Remark(_) => None,
        }
    }

    /// What `messages.copy` copies: the open row as Messages shows it, in one line: its page, the
    /// words of its row, the number of the object it is at where they lack it, and the text under it.
    /// `None` where Messages shows no open row.
    fn open_row_words(&self, window: WindowId) -> Option<Vec<Text>> {
        let view = self.views.get(&window)?;
        let open = view.omitted.opened(view)?;
        let (page, show) = match open.row {
            Opened::Omission(at) => (open.page, omitted_run(open.page, at + 1)),
            Opened::Defect(at) => (open.page, repaired_run(open.page, at + 1)),
            Opened::Note(at) => (open.page, note_run(open.page, at + 1)),
            Opened::Remark(at) => {
                let place = self.remarks(window).get(at)?.places.get(open.at)?;
                (place.page, places::remark_run(at + 1))
            }
        };
        let Content::List(rows) = crate::panels::messages(&PanelView::new(self, window)) else {
            return None;
        };
        let (mut row, mut under) = (Vec::new(), Vec::new());
        for content in &rows {
            match content {
                Content::Row { items, run, .. } if run.as_ref() == Some(&show) => {
                    row.extend(items.iter().filter_map(said));
                }
                Content::Under { text, run } if *run == show => under.extend(said(text)),
                _ => {}
            }
        }
        if row.is_empty() && under.is_empty() {
            return None;
        }
        let object = (self.object_in_turn(window, open).map(object_name))
            .filter(|object| !row.contains(object));
        let page = message("panel-pages-page", &[("n", page.to_string())]);
        Some(
            [page]
                .into_iter()
                .chain(row)
                .chain(object)
                .chain(under)
                .collect(),
        )
    }
}

/// The texts of a note without a place: why it has none.
const NO_PLACE: &str = "omitted-no-place";
const WAITING: &str = "omitted-waiting-short";
const HIDDEN: &str = "omitted-hidden";

/// The records `note` leads to that have bounds ([`PageNotes::records`]): the omissions, then the
/// objects of defects.
fn record_places(notes: &PageNotes, note: &PageNote) -> To {
    let records = notes.records(note);
    let mut turn = Vec::new();
    let mut more = false;
    for index in records.omissions {
        let Some(omission) = notes.omissions().get(index) else {
            continue;
        };
        more |= (notes.more().iter()).any(|(reason, _)| reason == omission.reason_id());
        turn.extend((omission.bounds()).map(|bounds| (Opened::Omission(index), 0, bounds)));
    }
    let bounds = |object: usize| notes.repairs().get(object).and_then(Repair::bounds);
    for (index, object) in records.objects {
        let Some(defect) = notes.defects().get(index) else {
            continue;
        };
        more |= defect.cut();
        // The turn of a defect counts its objects that have bounds.
        let mut placed = (defect.objects().iter()).filter(|one| bounds(**one).is_some());
        let at = placed.position(|one| *one == object);
        let one = (at.zip(bounds(object))).map(|(at, of)| (Opened::Defect(index), at, of));
        turn.extend(one);
    }
    if turn.is_empty() {
        To::Nowhere(Some(NO_PLACE))
    } else {
        To::Records { turn, more }
    }
}

/// Where a note leads that concerns objects drawn as written ([`PageNotes::concerned`]): to their
/// places on `page`, the row the note's own, for they have none above. `None` where it has none.
fn concerned_places(page: usize, notes: &PageNotes, note: &PageNote) -> Option<Leads> {
    let (objects, more) = notes.concerned(note);
    let list: Vec<PageRect> = (objects.iter())
        .filter_map(|object| object.bounds())
        .map(|bounds| page_rect(page, bounds))
        .collect();
    if list.is_empty() {
        return None;
    }
    let one = match objects.as_slice() {
        [one] if !more => one.object(),
        _ => None,
    };
    let kinds = kind_names(objects.iter().map(|object| object.kind()));
    Some(Leads {
        called: Called::Kinds(kinds, one),
        to: To::Places(Places { list, more }),
    })
}

/// The words of a label or a note of a row.
fn said(content: &Content) -> Option<Text> {
    match content {
        Content::Label(text) | Content::Note(text) | Content::Whole(text) => Some(text.clone()),
        _ => None,
    }
}

/// The place in `turn` of the open row `row` whose own turn is at `at`.
fn turn_of(turn: &[(Opened, usize, [f64; 4])], row: Opened, at: usize) -> Option<usize> {
    (turn.iter()).position(|(of, place, _)| *of == row && *place == at)
}

fn key(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

fn message(id: &str, args: &[(&'static str, String)]) -> Text {
    Text::Message {
        key: TextKey::message(id),
        args: args.to_vec(),
    }
}

fn run(id: CommandId, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

/// What the row of the omission `at`, from 1, of `page` runs.
fn omitted_run(page: usize, at: usize) -> Invocation {
    run(OMITTED_SHOW, json!({ "page": page, "at": at }))
}

/// What the row of the defect `at`, from 1, of `page` runs.
fn repaired_run(page: usize, at: usize) -> Invocation {
    run(REPAIRED_SHOW, json!({ "page": page, "defect": at }))
}

/// What the row of the note `at`, from 1, of `page` runs.
fn note_run(page: usize, at: usize) -> Invocation {
    run(NOTES_SHOW, json!({ "page": page, "note": at }))
}

fn row(
    items: Vec<Content>,
    (selected, dimmed): (bool, bool),
    tooltip: Option<Text>,
    go: Invocation,
) -> Content {
    Content::Row {
        items,
        selected,
        dimmed,
        tooltip,
        run: Some(go),
        context: None,
        tree: None,
        hover: None,
        stop: None,
    }
}

fn triangle() -> Content {
    Content::Mark {
        icon: WRONG_ICON,
        label: key("omitted-title"),
        level: MISSING.level,
    }
}

fn wrench() -> Content {
    Content::Mark {
        icon: REPAIRED_ICON,
        label: key("repaired-title"),
        level: MENDED.level,
    }
}

fn kind_name(kind: Kind) -> Text {
    key(&format!("omitted-kind-{}", kind.name()))
}

/// The names of `kinds`, each once, in the order they come: "Fill, Text".
fn kind_names(kinds: impl IntoIterator<Item = Kind>) -> Text {
    let mut told: Vec<Kind> = Vec::new();
    let mut names = Vec::new();
    for kind in kinds {
        if told.contains(&kind) {
            continue;
        }
        if !told.is_empty() {
            names.push(Text::Plain(", ".to_string()));
        }
        told.push(kind);
        names.push(kind_name(kind));
    }
    Text::Join(names)
}

fn object_name([number, generation]: [u32; 2]) -> Text {
    message(
        "omitted-object",
        &[
            ("number", number.to_string()),
            ("generation", generation.to_string()),
        ],
    )
}

fn object_note(object: [u32; 2]) -> Content {
    Content::Note(object_name(object))
}

/// The note under a row, over the drawer's whole width: our text `ours` of the reason, then the
/// clause in parentheses where there is one; for a reason this View does not know, which has none,
/// the engine's text `like` in place of ours, or nothing. A press on it is one on the row, which runs
/// `go`.
fn reason(
    ours: Option<String>,
    clause: Option<&str>,
    like: Option<&str>,
    go: &Invocation,
) -> Option<Content> {
    let text = match (ours, clause) {
        (None, _) => Text::Plain(like?.to_string()),
        (Some(ours), None) => key(&ours),
        (Some(ours), Some(clause)) => {
            Text::Join(vec![key(&ours), Text::Plain(format!(" ({clause})"))])
        }
    };
    Some(Content::Note(text).under(go))
}

/// Our text of a reason of an omission; `None` for one this View does not know.
fn omitted_reason(reason: Reason) -> Option<String> {
    (reason != Reason::Other).then(|| format!("omitted-reason-{}", reason.name()))
}

/// Our text of a reason of a repair; `None` for one this View does not know.
fn repaired_reason(reason: RepairReason) -> Option<String> {
    (reason != RepairReason::Other).then(|| format!("repaired-reason-{}", reason.name()))
}

/// The button of a list past its bound: "All 31", or "First 25" while all are shown.
fn rows_button(all: bool, rows: usize, out: &mut Vec<Content>) {
    if rows > ROWS {
        let label = match all {
            true => message("omitted-first", &[("count", ROWS.to_string())]),
            false => message("omitted-all", &[("count", rows.to_string())]),
        };
        out.push(Content::Button {
            label,
            run: run(OMITTED_ROWS, json!({ "all": !all })),
            enabled: true,
            tip: None,
        });
    }
}

/// The object rows Messages shows, all of the page shown, each with its reason under it: the
/// open one's alone is selected, one kept with nothing in the window dimmed.
fn object_rows(omitted: &Omitted, rows: &[Row<'_>], out: &mut Vec<Content>) {
    let page = omitted.page;
    let go = || run(PAGE_GO, json!({ "page": page }));
    for one in rows.iter().take(omitted.bound(rows.len())) {
        match *one {
            Row::Object(index, omission) => {
                let mut items = vec![triangle(), Content::Label(kind_name(omission.kind()))];
                items.extend(omission.object().map(object_note));
                if !omission.whole() {
                    items.push(Content::Note(key("omitted-part")));
                }
                if omission.bounds().is_none() {
                    items.push(Content::Note(key("omitted-no-place")));
                }
                let show = omitted_run(page, index + 1);
                let tip = Some(Text::Plain(omission.text().to_string()));
                let selected = omitted.turn(Opened::Omission(index)).is_some();
                let dimmed = !omitted.met.contains(&index);
                out.push(row(items, (selected, dimmed), tip, show.clone()));
                // An object of a kind the engine does not draw yet is not the file's defect,
                // whatever its reason id.
                let why = match omission.not_drawn_yet() {
                    true => Reason::Unmodeled,
                    false => omission.reason(),
                };
                out.extend(reason(
                    omitted_reason(why),
                    omission.clause(),
                    Some(omission.text()),
                    &show,
                ));
                out.extend(omitted.buttons(Opened::Omission(index), &show));
            }
            Row::More(id, like) => {
                out.push(row(
                    vec![triangle(), Content::Label(key("omitted-more"))],
                    (false, false),
                    None,
                    go(),
                ));
                let like = like.map(Omission::text);
                out.extend(reason(omitted_reason(Reason::of(id)), None, like, &go()));
            }
            Row::Ink(ink) => {
                let name = message("omitted-ink", &[("ink", ink.to_string())]);
                out.push(row(
                    vec![triangle(), Content::Label(name)],
                    (false, false),
                    None,
                    go(),
                ));
                out.push(Content::Note(key("omitted-ink-reason")).under(&go()));
            }
        }
    }
    rows_button(omitted.shown.all, rows.len(), out);
}

/// The rows of "Repaired" that Messages shows: the wrench, the kinds of the objects in
/// the window, or of all where none is, their number, and under it the reason; where the row has a
/// number and not every object a place, that it is so. One object of a defect listed whole has its
/// number in the file and "Place unknown" in place of the count. The open row's count is the place in
/// turn of all on the page; a kept one with nothing in the window is dimmed and tells of all.
fn repaired_rows(
    omitted: &Omitted,
    repaired: &Repaired,
    rows: &[Listed<'_>],
    out: &mut Vec<Content>,
) {
    let page = omitted.page;
    for one in rows.iter().take(omitted.bound(rows.len())) {
        let (at, met, dimmed, unplaced) = match one {
            Listed::Defect {
                at,
                told,
                dimmed,
                unplaced,
            } => (*at, *told, *dimmed, *unplaced),
            Listed::Reason(why) => {
                let items = vec![wrench(), Content::Label(key("omitted-no-place"))];
                let go = run(PAGE_GO, json!({ "page": page }));
                out.push(row(items, (false, false), None, go.clone()));
                out.extend(reason(repaired_reason(*why), None, None, &go));
                continue;
            }
        };
        let defect = repaired.notes.defects().get(at);
        let Some((defect, first)) =
            defect.and_then(|defect| Some((defect, repaired.notes.repairs().get(defect.first())?)))
        else {
            continue;
        };
        let told = if met.is_empty() {
            defect.objects()
        } else {
            met
        };
        let kinds = kind_names(repaired.at(told).map(Repair::kind));
        let mut items = vec![wrench(), Content::Label(kinds)];
        let turn = omitted.turn(Opened::Defect(at));
        let note = turn.and_then(|(at, all)| places::turn_note(at, all.list.len(), all.more));
        match (met, defect.cut()) {
            _ if note.is_some() => items.extend(note),
            ([], _) => items.push(Content::Note(key("omitted-no-place"))),
            ([_], false) => {
                for repair in repaired.at(met) {
                    items.extend(repair.object().map(object_note));
                    if repair.bounds().is_none() {
                        items.push(Content::Note(key("omitted-no-place")));
                    }
                }
            }
            (met, cut) => {
                let number = at_least(met.len(), cut);
                items.push(Content::Note(message(
                    "omitted-count",
                    &[("number", number)],
                )));
            }
        }
        let show = repaired_run(page, at + 1);
        let tip = Some(Text::Plain(first.text().to_string()));
        out.push(row(items, (turn.is_some(), dimmed), tip, show.clone()));
        let ours = repaired_reason(first.reason());
        out.extend(reason(ours, first.clause(), Some(first.text()), &show));
        if unplaced {
            out.push(Content::Note(key("repaired-unplaced")).under(&show));
        }
        out.extend(omitted.buttons(Opened::Defect(at), &show));
    }
    rows_button(omitted.shown.all, rows.len(), out);
}

/// The rows of the engine's notes on the page shown, unfolded, all of them (a note carries no
/// place of its own), in the form of the lists above them: a row with the triangle where an omission
/// carries the note, the wrench where a repair does, then its layer, the kinds of the objects it
/// concerns, its object, or else the words of its first mark; its text under the row, over the
/// drawer's whole width. A note with neither mark nor object is its text alone. A row that leads
/// somewhere, by `leads`, one for each note, goes there and stands selected while its place is the
/// open one; another says why it does not, and runs nothing.
fn note_rows(omitted: &Omitted, notes: &PageNotes, leads: &[Leads], out: &mut Vec<Content>) {
    let all = notes.notes();
    for (index, (note, leads)) in all.iter().zip(leads).enumerate() {
        let (carried, repaired) = (notes.carried(note), notes.repaired(note));
        let mut items = Vec::new();
        items.extend(carried.then(triangle));
        items.extend(repaired.then(wrench));
        let mark = (carried.then_some(OMITTED_TITLE)).or(repaired.then_some(REPAIRED_TITLE));
        let object = note.object();
        let layer = note
            .layer()
            .map(|name| message("omitted-layer", &[("name", name.into())]));
        let open = omitted.open.as_ref();
        let (turn, count, more, why) = match &leads.to {
            To::Places(places) => {
                let at = omitted.turn(Opened::Note(index)).map(|(at, _)| at);
                (at, places.list.len(), places.more, None)
            }
            To::Records { turn, more } => {
                let at = open.and_then(|(row, at, _)| turn_of(turn, *row, *at));
                (at, turn.len(), *more, None)
            }
            To::Nowhere(why) => (None, 0, false, *why),
        };
        let beside = (turn.and_then(|at| places::turn_note(at, count, more)))
            .or(why.map(|why| Content::Note(key(why))));
        // The number is beside the name or in the tooltip where the name is another, and in the
        // tooltip where a word beside it may cut it.
        let number = object.map(object_name);
        let (name, own, tooltip) = match (layer, &leads.called, object) {
            (Some(layer), ..) => (Some(layer), None, number),
            (None, Called::Kinds(kinds, one), _) => (Some(kinds.clone()), *one, number),
            (None, Called::Form, Some(_)) => (Some(key("omitted-kind-form")), object, None),
            (None, _, Some(_)) => (number.clone(), None, number.filter(|_| beside.is_some())),
            (None, _, None) => (mark.map(key), None, None),
        };
        let rowless = name.is_none();
        let show = note_run(omitted.page, index + 1);
        let go = (count > 0).then_some(show);
        if let Some(name) = name {
            items.push(Content::Label(name));
            items.extend(own.map(object_note));
            items.extend(beside);
            out.push(Content::Row {
                items,
                selected: turn.is_some(),
                dimmed: false,
                tooltip,
                run: go.clone(),
                context: None,
                tree: None,
                hover: None,
                stop: None,
            });
        }
        let text = Content::Note(Text::Plain(note.text().to_string()));
        let text = match &go {
            Some(go) => text.under(go),
            None => text,
        };
        // Notes one after another under a row stand line under line, as one text: a note with no
        // row of its own after another one is a list of its own, the list's gap under it.
        let joined = rowless && matches!(out.last().map(Content::told), Some(Content::Note(_)));
        out.push(if joined {
            Content::List(vec![text])
        } else {
            text
        });
        out.extend(go.and_then(|go| omitted.buttons(Opened::Note(index), &go)));
    }
    rows_button(omitted.shown.all, all.len(), out);
}

/// Messages' lists under the window's last message: the heading with the
/// number of the window's notice and the object rows; where the window has a repair, the heading
/// with the count of its defects and their rows, which stands as long as a row does; the fold of the page shown's engine notes, their
/// number an item of its own after its words, so that a narrow drawer cuts the words alone.
/// "None" only of a part the notes tell of ([`Told`]): a call in flight may bring a record of it, a
/// stop or a refusal may have come before any call looked at it, and what is not known is never
/// shown as clean. With no row "Not Drawn" has a line at all
/// times, so that no row under it moves as the window begins and ends drawing. `leads` is
/// [`Session::notes_lead`].
pub(crate) fn messages(
    omitted: &Omitted,
    repaired: Option<&Repaired>,
    leads: &[Leads],
) -> Vec<Content> {
    let rows = omitted.rows();
    // Where nothing of a list is in the window.
    let none = || key(omitted.told.word());
    let right = match (&omitted.notes, omitted.number()) {
        (None, _) => none(),
        (Some(_), Some(number)) => message("omitted-count", &[("number", number)]),
        (Some(_), None) if omitted.more() => key("omitted-no-place"),
        (Some(_), None) => none(),
    };
    let mut out = vec![Content::Heading {
        text: key(OMITTED_TITLE),
        tip: Some(key("omitted-note")),
        right: Some(right),
        button: None,
    }];
    let Some(notes) = omitted.notes.as_deref() else {
        out.push(Content::Note(key(omitted.told.line(false))));
        return out;
    };
    if rows.is_empty() {
        out.push(Content::Note(key(omitted.told.line(true))));
    }
    object_rows(omitted, &rows, &mut out);
    let listed = repaired.map(|repaired| (repaired, omitted.defects_listed(repaired)));
    if let Some((repaired, listed)) = listed.filter(|(_, listed)| !listed.is_empty()) {
        let number = repaired.number();
        out.push(Content::Heading {
            text: key(REPAIRED_TITLE),
            tip: Some(key("repaired-note")),
            right: Some(number.map_or_else(none, |number| {
                message("repaired-count", &[("number", number)])
            })),
            button: None,
        });
        repaired_rows(omitted, repaired, &listed, &mut out);
    }
    let others = notes.notes().len();
    if others > 0 {
        let label = key("omitted-others");
        let fold = run(OMITTED_OTHERS, json!({ "shown": !omitted.shown.others }));
        out.push(Content::Row {
            items: vec![
                Content::Fold {
                    depth: 0,
                    folded: Some(!omitted.shown.others),
                    run: Some(fold.clone()),
                    label: label.clone(),
                },
                Content::Label(label),
                Content::Note(Text::Plain(others.to_string())),
            ],
            selected: false,
            dimmed: false,
            tooltip: None,
            run: Some(fold),
            context: None,
            tree: None,
            hover: None,
            stop: None,
        });
        if omitted.shown.others {
            note_rows(omitted, notes, leads, &mut out);
        }
    }
    out
}

/// The signs of the page shown in Pages, the ones at the page: the triangle, the wrench or both,
/// and one tooltip for both, a sentence for each cause; an omission and a repair with nothing said
/// about the file have a sentence of their own. `None` with neither sign.
pub(crate) fn marked_page(
    file: Level,
    omitted: &Omitted,
    repaired: Option<&Repaired>,
    converted: bool,
    kept_off: bool,
) -> Option<Signs> {
    let missing = omitted.any();
    let mended = repaired.is_some_and(|repaired| !repaired.rows.is_empty());
    let mut all = causes(file, missing, converted, kept_off);
    let triangle = all.first().copied();
    all.extend(mended.then_some(&MENDED));
    if all.is_empty() {
        return None;
    }
    let mark = |cause: &Cause, icon| (icon, key(cause.name), cause.level);
    let marks = [
        triangle.map(|cause| mark(cause, WRONG_ICON)),
        mended.then(|| mark(&MENDED, REPAIRED_ICON)),
    ];
    Some(Signs {
        marks: marks.into_iter().flatten().collect(),
        tip: match (file, missing && mended && !converted && !kept_off) {
            (Level::Note, true) => key("omitted-repaired-mark-tip"),
            _ => sentences(&all),
        },
    })
}

/// The settings of `omitted.show`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OmittedShowSettings {
    /// The page, from 1; the window's by default.
    #[serde(default)]
    pub page: Option<usize>,
    /// The object, from 1 in the page's list; left out, the open one is closed.
    #[serde(default)]
    pub at: Option<usize>,
}

/// The settings of `omitted.list` and `repaired.list`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OmittedPageSettings {
    /// The page, from 1; the window's by default.
    #[serde(default)]
    pub page: Option<usize>,
}

/// The settings of `repaired.show`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepairedShowSettings {
    /// The page, from 1; the window's by default.
    #[serde(default)]
    pub page: Option<usize>,
    /// The defect, from 1 in the page's list; left out, the open row is closed.
    #[serde(default)]
    pub defect: Option<usize>,
    /// The object, from 1 among those of the defect in `repaired.list` that have bounds; left out,
    /// the open row's current one, or of a row not open the first in the window, else the first of
    /// all.
    #[serde(default)]
    pub place: Option<usize>,
    /// Of the open row, the object to go on to from the current one, round; of no effect on a row not
    /// open or with `place`.
    #[serde(default)]
    pub go: Option<PlaceGo>,
}

/// The settings of `notes.show`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesShowSettings {
    /// The page, from 1; the window's by default.
    #[serde(default)]
    pub page: Option<usize>,
    /// The note, from 1 in the page's list; left out, the open row is closed.
    #[serde(default)]
    pub note: Option<usize>,
    /// Of the open row, the object to go on to from the current one, round; left out, the current
    /// one. A note about objects of the lists above, whose row is then the open one, goes on to the
    /// next of them when left out.
    #[serde(default)]
    pub go: Option<PlaceGo>,
}

/// The settings of `omitted.others`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OmittedOthersSettings {
    /// The other notes shown; left out, switched.
    #[serde(default)]
    pub shown: Option<bool>,
}

/// The settings of `omitted.rows`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OmittedRowsSettings {
    /// Every row, not the first ones alone.
    pub all: bool,
}

/// An object of `omitted.list`, by View's names: no code and no engine id.
#[derive(Serialize, JsonSchema)]
pub struct ListedObject {
    /// View's name of the kind: `fill`, `stroke`, `fill-stroke`, `text`, `image`,
    /// `inline-image`, `form`, `shading`, `annotation`, `stream`, `xobject`, or `other`.
    pub kind: String,
    /// View's name of the reason, as `omitted-reason-<name>` names its text; `other` for one
    /// this View does not know, whose `text` says it. Where `not_drawn_yet` is true the row's
    /// text is `omitted-reason-unmodeled`'s.
    pub reason: String,
    /// Whether the engine left the object out because it does not draw its kind yet: the file is
    /// not at fault.
    pub not_drawn_yet: bool,
    /// The clause of ISO 32000-2 that names the defect, where one does.
    pub clause: Option<String>,
    /// The engine's text of the object, word for word.
    pub text: String,
    /// The object's box: left, bottom, right, top, in points of the page's default user space,
    /// unrotated, before clipping; null where the engine does not know it.
    pub bounds: Option<[f64; 4]>,
    /// The number and generation of the object.
    pub object: Option<[u32; 2]>,
    /// Left out wholly; false for a mask not applied while its object is drawn.
    pub whole: bool,
}

/// What is past the engine's list of a page, by reason.
#[derive(Serialize, JsonSchema)]
pub struct ListedMore {
    /// View's name of the reason, as the listed ones have it.
    pub reason: String,
    pub count: u64,
}

/// A note of `omitted.list`. No code: some of the engine's codes carry a foreign program's
/// name.
#[derive(Serialize, JsonSchema)]
pub struct ListedNote {
    /// The engine's text, word for word, as Messages shows it.
    pub text: String,
    /// The number and generation of the object the engine names.
    pub object: Option<[u32; 2]>,
    /// Whether an object of `objects` was left out with this note.
    pub not_drawn: bool,
    /// Whether an object was drawn with a repair with this note.
    pub repaired: bool,
}

/// The output of `omitted.list`.
#[derive(Serialize, JsonSchema)]
pub struct OmittedList {
    pub page: usize,
    /// Whether the page is drawn so far under the window's options with nothing hidden by an
    /// extension: before, nothing is known.
    pub known: bool,
    /// The objects the engine left out, in its order; `at` of `omitted.show` counts from 1 here.
    pub objects: Vec<ListedObject>,
    /// Whether `objects` are all the engine left out of the parts of the page drawn so far with
    /// nothing hidden by an extension; false where it counted more, or nothing is drawn yet.
    pub complete: bool,
    /// The objects past the engine's list, counted by reason, the most one call of it counted: some
    /// may be in `objects` by another call, so these are no numbers of objects to add.
    pub more: Vec<ListedMore>,
    /// The names of the page's inks the picture lacks, for the file gives them no color and none
    /// is chosen in the window; only a file that is not a PDF has such.
    pub inks: Vec<String>,
    /// The engine's notes, in its order.
    pub notes: Vec<ListedNote>,
}

/// `omitted.list` of a page's set and of its inks with no color.
fn listed(page: usize, notes: Option<&PageNotes>, inks: Vec<String>) -> OmittedList {
    let object = |omission: &Omission| ListedObject {
        kind: omission.kind().name().to_string(),
        reason: omission.reason().name().to_string(),
        not_drawn_yet: omission.not_drawn_yet(),
        clause: omission.clause().map(str::to_string),
        text: omission.text().to_string(),
        bounds: omission.bounds(),
        object: omission.object(),
        whole: omission.whole(),
    };
    OmittedList {
        page,
        known: notes.is_some(),
        objects: (notes.iter())
            .flat_map(|notes| notes.omissions().iter().map(object))
            .collect(),
        complete: notes.is_some_and(|notes| notes.more().is_empty()),
        more: (notes.iter())
            .flat_map(|notes| notes.more())
            .map(|(reason, count)| ListedMore {
                reason: Reason::of(reason).name().to_string(),
                count: *count,
            })
            .collect(),
        inks,
        notes: (notes.iter())
            .flat_map(|set| {
                (set.notes().iter()).map(|note| ListedNote {
                    text: note.text().to_string(),
                    object: note.object(),
                    not_drawn: set.carried(note),
                    repaired: set.repaired(note),
                })
            })
            .collect(),
    }
}

/// An object of a defect of `repaired.list`.
#[derive(Serialize, JsonSchema)]
pub struct RepairedObject {
    /// View's name of the kind, as in [`ListedObject::kind`].
    pub kind: String,
    /// The object's box: left, bottom, right, top, in points of the page's default user space,
    /// unrotated, before clipping; null where the engine does not know it.
    pub bounds: Option<[f64; 4]>,
    /// The number and generation of the object.
    pub object: Option<[u32; 2]>,
}

/// A defect of `repaired.list`, by View's names: no code, no engine id and no place in a stream.
#[derive(Serialize, JsonSchema)]
pub struct RepairedDefect {
    /// Its number, from 1: the `defect` of `repaired.show`.
    pub defect: usize,
    /// View's name of the reason, as `repaired-reason-<name>` names its text; `other` for one
    /// this View does not know, whose `text` says it.
    pub reason: String,
    /// The clause of ISO 32000-2 that names the defect, where one does.
    pub clause: Option<String>,
    /// The engine's text of the defect, word for word.
    pub text: String,
    /// Whether `objects` are all of them; false where the engine may have counted more.
    pub complete: bool,
    /// The objects drawn with the repair, each once, in the engine's order.
    pub objects: Vec<RepairedObject>,
}

/// The output of `repaired.list`.
#[derive(Serialize, JsonSchema)]
pub struct RepairedList {
    pub page: usize,
    /// Whether the page is drawn so far under the window's options with nothing hidden by an
    /// extension: before, nothing is known.
    pub known: bool,
    /// The defects with an object drawn; one whose objects are all left out is missing here, and
    /// the others keep their numbers.
    pub defects: Vec<RepairedDefect>,
    /// The engine's records past its list, counted by reason, the most one call of it counted: an
    /// object has a record for each cause, so these are no numbers of objects.
    pub more: Vec<ListedMore>,
}

/// `repaired.list` of a page's set.
fn listed_repairs(page: usize, notes: Option<&PageNotes>) -> RepairedList {
    let object = |repair: &Repair| RepairedObject {
        kind: repair.kind().name().to_string(),
        bounds: repair.bounds(),
        object: repair.object(),
    };
    let defects = |notes: &PageNotes| {
        let repairs = notes.repairs();
        (notes.defects().iter().enumerate())
            .filter(|(_, defect)| !defect.objects().is_empty())
            .filter_map(|(at, defect)| {
                let first = repairs.get(defect.first())?;
                Some(RepairedDefect {
                    defect: at + 1,
                    reason: first.reason().name().to_string(),
                    clause: first.clause().map(str::to_string),
                    text: first.text().to_string(),
                    complete: !defect.cut(),
                    objects: (defect.objects().iter())
                        .filter_map(|&at| repairs.get(at).map(object))
                        .collect(),
                })
            })
            .collect()
    };
    RepairedList {
        page,
        known: notes.is_some(),
        defects: notes.map(defects).unwrap_or_default(),
        more: (notes.iter())
            .flat_map(|notes| notes.more_repairs())
            .map(|(reason, count)| ListedMore {
                reason: RepairReason::of(reason).name().to_string(),
                count: *count,
            })
            .collect(),
    }
}

/// A command on the window's lists.
struct OnOmitted<S, O> {
    spec: Spec,
    act: fn(&mut Session, WindowId, S) -> Result<O, Error>,
}

impl<S, O> Command for OnOmitted<S, O>
where
    S: Serialize + serde::de::DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
    O: Serialize + JsonSchema + Send + Sync + 'static,
{
    type Settings = S;
    type Output = O;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<O, Error> {
        let window = cx
            .window()
            .ok_or_else(|| Error::new("command.window").arg("id", self.spec.id.as_str()))?;
        (self.act)(cx.session(), window, settings)
    }
}

/// A place of [`ListedRemark`].
#[derive(Serialize, JsonSchema)]
pub struct ListedPlace {
    /// From 1.
    pub page: usize,
    /// Left, bottom, right, top, in points of the page's default user space, as `omitted.list`
    /// gives a box.
    pub bounds: [f64; 4],
}

/// A remark of `remarks.list`.
#[derive(Serialize, JsonSchema)]
pub struct ListedRemark {
    /// The number `remarks.show` takes, from 1.
    pub remark: usize,
    /// `error`, `warning` or `note`.
    pub level: String,
    /// In English, whatever the window's language.
    pub text: String,
    /// Where its objects stand.
    pub places: Vec<ListedPlace>,
    /// Whether more places were given than are listed.
    pub more: bool,
    /// Whether `remarks.show` with its number opens the question about the file.
    pub asks: bool,
}

/// The output of `remarks.list`. A note says that the file's information was not read or not whole,
/// and why where it failed as a whole or the output intents were refused.
#[derive(Serialize, JsonSchema)]
pub struct RemarksList {
    /// Whether the file's information is read: before, View's own warnings are not known. Later
    /// ones may still join: those of the walk of the pages, until `walked`, one of a profile that
    /// only the drawing of its page finds, one of an extension.
    /// A page or a list that could not be read leaves it true.
    pub known: bool,
    /// Whether the information as a whole could not be read: `known` stays false, and no waiting
    /// helps.
    pub failed: bool,
    /// Whether the warnings of colors are whole: the pages were walked for the kinds of the
    /// objects, their transparency groups and profiles, or no walk will come. False while the
    /// information is still to come. A page the walk could not read leaves it true.
    pub walked: bool,
    pub remarks: Vec<ListedRemark>,
}

/// `remarks.list`: the remarks about the window's file in the order of Messages, in English.
struct ListRemarks;

impl Command for ListRemarks {
    type Settings = NoSettings;
    type Output = RemarksList;

    fn spec(&self) -> Spec {
        Spec::new(REMARKS_LIST).mcp()
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<RemarksList, Error> {
        let window = cx
            .window()
            .ok_or_else(|| Error::new("command.window").arg("id", REMARKS_LIST.as_str()))?;
        let texts = cx.texts();
        let session = cx.session();
        // A report the engine refused arrives as an information read.
        let id = session.view(window).and_then(View::document);
        let (known, failed) = match id.and_then(|id| session.file_info(id)) {
            Some(InfoState::Ready(info)) => (info.report.is_ok(), info.report.is_err()),
            Some(InfoState::Failed(_)) => (false, true),
            Some(InfoState::Reading) | None => (false, false),
        };
        let (remarks, _) = session.listed_remarks(window);
        let remarks = (remarks.iter().enumerate())
            .map(|(at, remark)| ListedRemark {
                remark: at + 1,
                level: match remark.level {
                    Level::Error => "error",
                    Level::Warning => "warning",
                    Level::Note => "note",
                }
                .to_string(),
                text: remark.text.words(texts, &Language::ENGLISH),
                places: (remark.places.iter())
                    .map(|place| ListedPlace {
                        page: place.page,
                        bounds: [place.left, place.bottom, place.right, place.top],
                    })
                    .collect(),
                more: remark.more,
                asks: remark.asks,
            })
            .collect();
        Ok(RemarksList {
            known,
            failed,
            walked: session.walked(window),
            remarks,
        })
    }
}

/// `messages.copy`: the open row of Messages on the clipboard, one line in the language of the
/// interface; nothing where no row is open.
struct CopyMessage;

impl Command for CopyMessage {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(MESSAGES_COPY)
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        let window = cx
            .window()
            .ok_or_else(|| Error::new("command.window").arg("id", MESSAGES_COPY.as_str()))?;
        let texts = cx.texts();
        let session = cx.session();
        if let Some(words) = session.open_row_words(window) {
            let language = session.language();
            let words = words.iter().map(|text| text.words(texts, &language));
            let line = words.collect::<Vec<_>>().join(" · ");
            session.copy(line.lines().collect::<Vec<_>>().join(" "));
        }
        Ok(NoOutput {})
    }
}

/// Registers the commands of the lists of Messages.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(ListRemarks)?;
    r.command(CopyMessage)?;
    r.command(OnOmitted::<OmittedShowSettings, NoOutput> {
        spec: Spec::new(OMITTED_SHOW),
        act: |s, w, of| s.show_omitted(w, of.page, of.at).map(|()| NoOutput {}),
    })?;
    r.command(OnOmitted::<OmittedPageSettings, OmittedList> {
        spec: Spec::new(OMITTED_LIST).mcp(),
        act: |s, w, of| {
            let page = s.omitted_page(w, of.page)?;
            let inks = s.page_colorless(w, page);
            Ok(listed(page, s.page_notes(w, page).as_deref(), inks))
        },
    })?;
    r.command(OnOmitted::<RepairedShowSettings, NoOutput> {
        spec: Spec::new(REPAIRED_SHOW),
        act: |s, w, of| {
            let which = Which::of(of.place, of.go);
            (s.show_repaired(w, of.page, of.defect, which)).map(|()| NoOutput {})
        },
    })?;
    r.command(OnOmitted::<RemarksShowSettings, NoOutput> {
        spec: Spec::new(REMARKS_SHOW),
        act: |s, w, of| {
            let which = Which::of(of.place, of.go);
            (s.show_remark(w, of.remark, which)).map(|()| NoOutput {})
        },
    })?;
    r.command(OnOmitted::<NotesShowSettings, NoOutput> {
        spec: Spec::new(NOTES_SHOW),
        act: |s, w, of| {
            s.show_note(w, of.page, of.note, of.go)
                .map(|()| NoOutput {})
        },
    })?;
    r.command(OnOmitted::<OmittedPageSettings, RepairedList> {
        spec: Spec::new(REPAIRED_LIST).mcp(),
        act: |s, w, of| {
            let page = s.omitted_page(w, of.page)?;
            Ok(listed_repairs(page, s.page_notes(w, page).as_deref()))
        },
    })?;
    r.command(OnOmitted::<OmittedOthersSettings, NoOutput> {
        spec: Spec::new(OMITTED_OTHERS),
        act: |s, w, of| {
            s.with_view(w, |view| {
                view.omitted.others = of.shown.unwrap_or(!view.omitted.others);
                // No frame stands without its row.
                let open = view.omitted.open.as_ref().map(|open| open.row);
                if !view.omitted.others && matches!(open, Some(Opened::Note(_))) {
                    view.omitted.open = None;
                }
            });
            Ok(NoOutput {})
        },
    })?;
    r.command(OnOmitted::<OmittedRowsSettings, NoOutput> {
        spec: Spec::new(OMITTED_ROWS),
        act: |s, w, of| {
            s.with_view(w, |view| view.omitted.all = of.all);
            Ok(NoOutput {})
        },
    })
}

#[cfg(test)]
#[path = "omitted_tests.rs"]
mod tests;
