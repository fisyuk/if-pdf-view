//! What a guest of Barcodes holds of its documents and windows, and its frame:
//! its region, its second looks, its record, the open row and the pop-up.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use ifpdf_view_barcodes::{Bits, DARK};
use ifpdf_view_extension as wire;
use serde::Serialize;
use serde_json::{Value, json};
use wire::{Answer, Failure, Query, Reach, Response};

use super::ask::{Again, CodesAsk, FrameAt, Work};
use super::guest::{
    BARCODE, BARCODES, BARCODES_COPY, BARCODES_POPUP, CodeCopySettings, CodesHeld, FINDER, Kept,
    PopupSettings,
};
use super::read::{Due, Found, FoundCode, LOOKS, Look, PPI, PlateRead, RowKey};
use super::records::{Beside, Record, Told};
use super::section::readings;
use crate::CodeGo;
use crate::common::NoOutput;

/// A tile's side, pixels.
const SIDE: u32 = 256;

pub fn out_of_place(query: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", BARCODES)
        .arg("reason", format!("an answer out of place to `{query}`"))
}

pub fn output(value: impl Serialize) -> Result<Response, Failure> {
    let value = serde_json::to_value(value).map_err(|error| {
        Failure::new("command.output")
            .arg("id", BARCODES)
            .arg("reason", error)
    })?;
    Ok(Response::Output(value))
}

pub fn done() -> Result<Response, Failure> {
    output(NoOutput {})
}

/// An answer to one of the guest's own questions.
pub fn native<T: Clone + Send + Sync + 'static>(
    reach: &mut dyn Reach,
    ask: CodesAsk,
) -> Result<T, Failure> {
    match reach.ask(Query::Native(wire::Native::new(ask)))? {
        Answer::Native(answer) => answer.of::<T>().cloned(),
        _ => None,
    }
    .ok_or_else(|| out_of_place("native"))
}

pub fn ask_held(reach: &mut dyn Reach, window: u64) -> Result<Option<wire::Held>, Failure> {
    let finder = FINDER.to_string();
    match reach.ask(Query::Held { window, finder })? {
        Answer::Held(held) => Ok(held),
        _ => Err(out_of_place("held")),
    }
}

pub fn ask_kept(reach: &mut dyn Reach) -> Result<Kept, Failure> {
    match reach.ask(Query::Settings)? {
        Answer::Settings(Value::Null) => Ok(Kept::default()),
        Answer::Settings(value) => Ok(serde_json::from_value(value).unwrap_or_default()),
        _ => Err(out_of_place("settings")),
    }
}

/// The guest's settings as they stand after a command.
pub fn save(reach: &mut dyn Reach, kept: &Kept) -> Result<Response, Failure> {
    let Response::Output(settings) = output(kept)? else {
        return Err(out_of_place("save"));
    };
    match reach.ask(Query::Save { settings })? {
        Answer::Done => done(),
        _ => Err(out_of_place("save")),
    }
}

/// The settings of the command `id`.
pub fn settings<S: serde::de::DeserializeOwned>(id: &str, value: Value) -> Result<S, Failure> {
    serde_json::from_value(value).map_err(|error| {
        Failure::new("command.settings")
            .arg("id", id)
            .arg("reason", error)
    })
}

/// What a request sees of its window.
pub struct Sight {
    pub window: u64,
    pub shows: Option<wire::Shows>,
    pub document: u64,
    pub layers: u64,
    pub kept: Kept,
    /// Every ink the window lists.
    pub inks: Vec<wire::ListedInk>,
    pub substrate: wire::Substrate,
    pub unit: wire::Unit,
}

impl Sight {
    pub fn of(reach: &mut dyn Reach, window: u64) -> Result<Sight, Failure> {
        let Answer::Shows(shows) = reach.ask(Query::Shows { window })? else {
            return Err(out_of_place("shows"));
        };
        let Answer::Layers(layers) = reach.ask(Query::Layers { window })? else {
            return Err(out_of_place("layers"));
        };
        let Answer::Inks(inks) = reach.ask(Query::Inks { window })? else {
            return Err(out_of_place("inks"));
        };
        let Answer::Unit(unit) = reach.ask(Query::Unit)? else {
            return Err(out_of_place("unit"));
        };
        let (inks, substrate) = inks.map_or_else(Default::default, |of| (of.listed, of.substrate));
        Ok(Sight {
            window,
            document: shows.as_ref().map_or(0, |shows| shows.document),
            shows,
            layers: layers.map_or(0, |layers| layers.key),
            kept: ask_kept(reach)?,
            inks,
            substrate,
            unit,
        })
    }

    pub fn page(&self) -> Option<usize> {
        self.shows.as_ref().map(|shows| shows.page)
    }

    /// The page a command names, the window's by default.
    pub fn page_of(&self, page: Option<usize>) -> Result<usize, Failure> {
        let (shown, pages) = self.shows.as_ref().map_or((1, 0), |s| (s.page, s.pages));
        let page = page.unwrap_or(shown);
        if self.shows.is_some() && !(1..=pages).contains(&page) {
            return Err(Failure::new("barcodes.page").arg("page", page));
        }
        Ok(page)
    }

    /// The plates whose codes are told, each once: every printing one, whatever its eye.
    ///
    pub fn asked<'a>(&self, plates: impl IntoIterator<Item = &'a PlateRead>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for PlateRead { name, .. } in plates {
            let mut listed = self.inks.iter().filter(|ink| ink.name == *name);
            let technical = (listed.next()).is_some_and(|i| i.kind == wire::InkKind::Technical);
            if !technical && !out.contains(name) {
                out.push(name.clone());
            }
        }
        out
    }

    /// Whether the eye of an ink is closed, or another shown alone hides it.
    pub fn hidden(&self, name: &str) -> bool {
        self.inks.iter().any(|ink| ink.name == name && !ink.shown)
    }
}

/// What was read of a page under a choice of layers: each frame, one after the other, and what the
/// guest keeps of the page itself.
pub struct PageRecord<B: Beside> {
    pub framed: Vec<Record<B>>,
    /// Raised with every frame's answer.
    pub version: u64,
    pub own: B::Page,
}

impl<B: Beside> Default for PageRecord<B> {
    fn default() -> Self {
        PageRecord {
            framed: Vec::new(),
            version: 0,
            own: B::Page::default(),
        }
    }
}

impl<B: Beside> PageRecord<B> {
    /// The record of the frame of these pixels of the page.
    pub fn frame_mut(&mut self, within: Option<[f64; 4]>) -> Option<&mut Record<B>> {
        let mut framed = self.framed.iter_mut().rev();
        framed.find(|record| record.read.within == within)
    }
}

/// The pages of a document under one choice of layers.
type Pages<B> = HashMap<usize, PageRecord<B>>;

/// What the guest holds of a document by the number of its opening: its pages under the present
/// choice of layers and the one before it, the present first.
pub struct Document<B: Beside> {
    choices: Vec<(u64, Pages<B>)>,
}

impl<B: Beside> Default for Document<B> {
    fn default() -> Self {
        Document {
            choices: Vec::new(),
        }
    }
}

impl<B: Beside> Document<B> {
    pub fn of(&self, layers: u64) -> Option<&Pages<B>> {
        let choice = self.choices.iter().find(|(of, _)| *of == layers);
        choice.map(|(_, pages)| pages)
    }

    pub fn of_mut(&mut self, layers: u64) -> Option<&mut Pages<B>> {
        let choice = self.choices.iter_mut().find(|(of, _)| *of == layers);
        choice.map(|(_, pages)| pages)
    }

    /// The pages of a choice of layers that something is read under now: it becomes the present
    /// one, one older than the one before it goes.
    pub fn present(&mut self, layers: u64, page: usize) -> &mut PageRecord<B> {
        let at = self.choices.iter().position(|(of, _)| *of == layers);
        let choice = at.map_or_else(|| (layers, HashMap::new()), |at| self.choices.remove(at));
        self.choices.truncate(1);
        self.choices.push(choice);
        self.choices.rotate_right(1);
        self.choices[0].1.entry(page).or_default()
    }
}

/// The frame of a window in work: where, under which layers, and once its region is read the
/// second looks left to make, at most [`LOOKS`], fixed for it.
struct Framing {
    within: [f64; 4],
    layers: u64,
    dues: Option<VecDeque<Due>>,
}

/// What the guest holds of a window: the document it showed last, its open row by its page and its
/// content, which of its codes was gone to, all rows or the first ones, the frame's pop-up open and
/// the frame in work.
#[derive(Default)]
pub struct Window {
    pub document: Option<u64>,
    pub open: Option<(usize, RowKey)>,
    pub at: usize,
    pub all: bool,
    pub popup: Option<usize>,
    framing: Option<Framing>,
}

/// What the frame held asks next.
pub enum Next {
    /// Its region, drawn and read by View.
    Region,
    /// A second look, and how many are left with it.
    Look(Due, usize),
    /// Every look is made.
    Read,
}

/// The documents and the windows of a guest of Barcodes, with what it keeps beside its records.
pub struct Frames<B: Beside> {
    pub windows: HashMap<u64, Window>,
    pub documents: HashMap<u64, Document<B>>,
}

impl<B: Beside> Default for Frames<B> {
    fn default() -> Self {
        Frames {
            windows: HashMap::new(),
            documents: HashMap::new(),
        }
    }
}

impl<B: Beside> Frames<B> {
    pub fn window(&mut self, window: u64) -> &mut Window {
        self.windows.entry(window).or_default()
    }

    /// What a request sees of its window, whose document is held from here on.
    pub fn sight(&mut self, reach: &mut dyn Reach, window: u64) -> Result<Sight, Failure> {
        let sight = Sight::of(reach, window)?;
        if sight.shows.is_some() {
            self.window(window).document = Some(sight.document);
        }
        self.documents.entry(sight.document).or_default();
        Ok(sight)
    }

    /// A window closed or showing another document: forgotten, and with it each document no
    /// window it knows shows.
    pub fn forget(&mut self, window: u64) {
        self.windows.remove(&window);
        let shown: Vec<u64> = self.windows.values().filter_map(|of| of.document).collect();
        self.documents.retain(|number, _| shown.contains(number));
    }

    /// A page changed lets the open row go with the frame, but where it is the page of the row
    /// asked for.
    pub fn turned(&mut self, reach: &mut dyn Reach, window: u64) -> Result<Response, Failure> {
        let Answer::Shows(shows) = reach.ask(Query::Shows { window })? else {
            return Err(out_of_place("shows"));
        };
        let page = shows.map(|shows| shows.page);
        let window = self.window(window);
        window.popup = None;
        window.open.take_if(|(of, _)| Some(*of) != page);
        Ok(Response::Done)
    }

    pub fn record(&self, sight: &Sight, page: usize) -> Option<&PageRecord<B>> {
        (self.documents.get(&sight.document)?.of(sight.layers)?).get(&page)
    }

    /// The pages something was read of under the layers shown, ascending.
    pub fn pages(&self, sight: &Sight) -> Vec<usize> {
        let pages = (self.documents.get(&sight.document)).and_then(|of| of.of(sight.layers));
        let mut pages: Vec<usize> = (pages.into_iter())
            .flat_map(|of| of.keys().copied())
            .collect();
        pages.sort_unstable();
        pages
    }

    /// What the frame held found.
    pub fn frame(&self, sight: &Sight, held: &wire::Held, by: &B::By) -> Arc<Told<B::Of>> {
        let record = self.record(sight, held.page).and_then(|record| {
            record.framed.iter().rev().find(|record| {
                // As View writes a frame's pixels, to the last digit.
                let ppi = f64::from(record.read.ppi);
                record.read.within == Some(held.home.map(|side| side * ppi / 72.0))
            })
        });
        record.map_or_else(Arc::default, |record| {
            record.told(sight.asked(&record.read.plates), true, by)
        })
    }

    /// The frame held as planned: begun anew where it is another than the one in work, with the
    /// record `given` where its page answers for it, and then what it asks next.
    pub fn next(
        &mut self,
        sight: &Sight,
        page: usize,
        at: &FrameAt,
        given: impl FnOnce(&Self) -> Option<Record<B>>,
    ) -> Next {
        let framing = self.windows.get(&sight.window);
        let framing = framing.and_then(|of| of.framing.as_ref());
        let begun = framing.filter(|of| of.within == at.within && of.layers == sight.layers);
        if begun.is_none() {
            let given = given(self);
            let dues = given.as_ref().map(|given| {
                let dues = given.read.dues(&sight.asked(&given.read.plates));
                dues.into_iter().take(LOOKS).collect()
            });
            if let Some(given) = given {
                self.keep_frame((sight.document, sight.layers, page), given);
            }
            let window = self.window(sight.window);
            window.popup = None;
            window.framing = Some(Framing {
                within: at.within,
                layers: sight.layers,
                dues,
            });
        }
        let framing = self.windows.get_mut(&sight.window);
        let Some(dues) = framing.and_then(|of| of.framing.as_mut()?.dues.as_mut()) else {
            return Next::Region;
        };
        let record = (self.documents.get_mut(&sight.document))
            .and_then(|of| of.of_mut(sight.layers)?.get_mut(&page));
        let Some(record) = record.and_then(|record| record.frame_mut(Some(at.within))) else {
            return Next::Read;
        };
        if dues.is_empty() {
            // And the places of a plate asked only since are looked at.
            let left = LOOKS.saturating_sub(record.read.looked);
            let asked = sight.asked(&record.read.plates);
            dues.extend(record.read.dues(&asked).into_iter().take(left));
        }
        let left = dues.len();
        dues.front()
            .map_or(Next::Read, |due| Next::Look(due.clone(), left))
    }

    /// The frame of a window has nothing left to read.
    pub fn end(&mut self, window: u64) {
        self.window(window).framing = None;
    }

    /// A frame's region read: its second looks are fixed, its record kept.
    pub fn region(&mut self, window: u64, at: (u64, u64, usize), record: Record<B>) {
        let framing = &mut self.window(window).framing;
        let of = |of: &&mut Framing| Some(of.within) == record.read.within;
        if let Some(framing) = framing.as_mut().filter(of) {
            let dues = record.read.frame_dues().into_iter().take(LOOKS);
            framing.dues = Some(dues.collect());
        }
        self.keep_frame(at, record);
    }

    /// A frame's record takes the place of the one that same frame gave.
    fn keep_frame(&mut self, (document, layers, page): (u64, u64, usize), new: Record<B>) {
        let record = self.documents.entry(document).or_default();
        let record = record.present(layers, page);
        (record.framed).retain(|known| known.read.within != new.read.within);
        record.framed.push(new);
        record.version += 1;
    }

    /// What a piece of the frame in work read, a look's or the guest's own, is kept by `keep`; a
    /// look made is due no more.
    pub fn read(
        &mut self,
        window: u64,
        (work, page): (&Work, usize),
        keep: impl FnOnce(&mut Record<B>),
    ) {
        let framing = self.windows.get_mut(&window);
        let framing = framing.and_then(|of| of.framing.as_mut());
        let within = framing.as_ref().map(|framing| framing.within);
        if let (Again::Look(_), Some(framing)) = (&work.again, framing)
            && let Some(dues) = &mut framing.dues
        {
            dues.pop_front();
        }
        let record = self.documents.entry(work.document).or_default();
        let record = record.present(work.layers, page);
        if let Some(read) = record.frame_mut(within) {
            keep(read);
            read.read.version += 1;
            record.version += 1;
        }
    }

    /// The open row by its number in `found` of `page`, and which of its codes is shown: the one
    /// gone to, the first where the row has fewer under these layers.
    pub fn open(&self, window: u64, page: usize, found: &Found) -> Option<(usize, usize)> {
        let window = self.windows.get(&window)?;
        let (_, open) = window.open.as_ref().filter(|(of, _)| *of == page)?;
        let (row, of) = found.rows.iter().enumerate().find(|(_, row)| {
            let first = row.codes.first().and_then(|index| found.codes.get(*index));
            first.is_some_and(|code| code.key() == *open)
        })?;
        let at = (window.at < of.codes.len()).then_some(window.at);
        Some((row, at.unwrap_or(0)))
    }

    /// `barcodes.show` of the row `row`, from 1, of the list `found` of `page`: opens it and goes
    /// to its first code; of the open row to the current code again, or to the one before or after
    /// it by `go`, round. Another page first, one step of the history.
    pub fn show(
        &mut self,
        window: u64,
        (page, row): (usize, usize),
        go: Option<CodeGo>,
        found: &Found,
    ) -> Result<Response, Failure> {
        let codes = codes_of(found, row)?;
        let shown = self.open(window, page, found);
        let window = self.window(window);
        window.at = match shown {
            Some((open, at)) if open + 1 == row => match go {
                None => at,
                Some(CodeGo::Next) => (at + 1) % codes.len(),
                Some(CodeGo::Previous) => (at + codes.len() - 1) % codes.len(),
            },
            _ => 0,
        };
        window.open = codes.first().map(|first| (page, first.key()));
        let Some(code) = codes.get(window.at) else {
            return done();
        };
        Ok(Response::Ran {
            output: json!({}),
            effects: vec![wire::Effect::Show {
                page,
                rect: code.bounds(),
                tool: Some(BARCODE.to_string()),
            }],
        })
    }

    /// `barcodes.copy` of a code of the list `found` of `page`.
    pub fn copy(
        &self,
        window: u64,
        page: usize,
        of: &CodeCopySettings,
        found: &Found,
    ) -> Result<Response, Failure> {
        let codes = codes_of(found, of.row)?;
        // The code shown: a Pharmacode's row holds its codes of either reading, each its line.
        let open = self.open(window, page, found);
        let shown = open.and_then(|(row, at)| (row + 1 == of.row).then_some(at));
        let at = (of.code).map_or(Some(shown.unwrap_or(0)), |code| code.checked_sub(1));
        let Some(FoundCode { code, .. }) = at.and_then(|at| codes.get(at)) else {
            return Err(code_past(BARCODES_COPY, codes.len()));
        };
        let text = readings(code).unwrap_or_else(|| code.text.clone());
        Ok(Response::Ran {
            output: json!({}),
            effects: vec![wire::Effect::Copy { text }],
        })
    }

    /// `barcodes.popup` of a frame of `count` codes.
    pub fn popup(
        &mut self,
        window: u64,
        of: &PopupSettings,
        count: usize,
    ) -> Result<Response, Failure> {
        if of.code == 0 || of.code > count {
            return Err(code_past(BARCODES_POPUP, count));
        }
        let popup = &mut self.window(window).popup;
        let index = of.code - 1;
        *popup = match of.open {
            true => Some(index),
            false => popup.filter(|at| *at != index),
        };
        done()
    }

    /// [`BARCODES_HELD`](super::guest::BARCODES_HELD) of a page, whose list is `found`.
    pub fn held(
        &self,
        sight: &Sight,
        (page, found): (usize, Arc<Found>),
        told: Vec<(usize, Arc<Found>)>,
        frame: Option<Arc<Found>>,
    ) -> CodesHeld {
        let window = self.windows.get(&sight.window);
        CodesHeld {
            open: self.open(sight.window, page, &found),
            found,
            told,
            all: window.is_some_and(|of| of.all),
            frame,
            framed: (self.record(sight, page).into_iter())
                .flat_map(|record| record.framed.iter().map(|of| of.read.looked))
                .collect(),
            popup: window.and_then(|of| of.popup),
        }
    }
}

/// A `code` of the command `id` that is not one of its `count`: with none, only a frame that has
/// none is asked.
fn code_past(id: &str, count: usize) -> Failure {
    let reason = match count {
        0 => "code names nothing: no code is read in a frame of this window".to_string(),
        _ => format!("code is 1–{count}"),
    };
    Failure::new("command.settings")
        .arg("id", id)
        .arg("key", "code")
        .arg("reason", reason)
}

/// The codes of the row `row`, from 1, of a list.
fn codes_of(found: &Found, row: usize) -> Result<Vec<&FoundCode>, Failure> {
    let of = row.checked_sub(1).and_then(|row| found.rows.get(row));
    let codes: Vec<&FoundCode> = (of.into_iter().flat_map(|row| &row.codes))
        .filter_map(|index| found.codes.get(*index))
        .collect();
    match codes.is_empty() {
        true => Err(Failure::new("barcodes.row").arg("row", row)),
        false => Ok(codes),
    }
}

/// A piece of a page at the first ppi.
pub fn piece(page: usize, region: [u32; 4], reader: wire::Reader) -> wire::Piece {
    let [ppi, ..] = PPI;
    wire::Piece {
        page,
        region,
        ppi,
        plates: Vec::new(),
        reader,
        red: false,
    }
}

/// The region of a frame at `home`, drawn and read by View.
pub fn region_piece(page: usize, home: [f64; 4]) -> wire::Piece {
    let [x0, y0, x1, y1] = home;
    let region = [x0.floor(), y0.floor(), x1.ceil(), y1.ceil()];
    let region = region.map(|side| side.max(0.0) as u32);
    piece(page, region, wire::Reader::Codes)
}

/// A piece of the guest's own in a job of its own, `work` but its raster: `area` drawn at `ppi`,
/// with the red light where asked. `key`: what it looks for, which tells it from another over its
/// region: its places and its plate, or its code. `left`: the pieces of a frame left with it, looks
/// and measures, for which a frame of View's own never waits.
pub fn own_piece(
    reach: &mut dyn Reach,
    (window, page): (u64, usize),
    (mut work, left): (Work, usize),
    (ppi, red, [x0, y0, x1, y1]): (u32, bool, [f64; 4]),
    key: String,
) -> Result<wire::Piece, Failure> {
    work.raster = match reach.ask(Query::Raster { window, page, ppi })? {
        Answer::Raster(raster) => raster.unwrap_or_default(),
        _ => return Err(out_of_place("raster")),
    };
    let side = |from: f64, to: f64, size: u32| {
        let from = (from.max(0.0) as u32).min(size.saturating_sub(1));
        (from, (to.max(0.0).ceil() as u32).max(from + 1))
    };
    let ((x0, x1), (y0, y1)) = (side(x0, x1, work.raster.0), side(y0, y1, work.raster.1));
    let input = wire::Native::new(work);
    Ok(wire::Piece {
        ppi,
        red,
        ..piece(
            page,
            [x0, y0, x1, y1],
            wire::Reader::Native {
                key,
                input,
                left,
                waits: false,
                document_store: false,
            },
        )
    })
}

/// The second look `due`, `work` but its raster and what it reads.
pub fn look_piece(
    reach: &mut dyn Reach,
    at: (u64, usize),
    (work, left): (Work, usize),
    due: &Due,
) -> Result<wire::Piece, Failure> {
    let drawn = (due.again as u32, false, due.area(work.ppi));
    own_piece(reach, at, (work, left), drawn, format!("{due:?}"))
}

/// A piece of the guest's own as its job is given it.
pub fn work_of(piece: &wire::Piece) -> Result<&Work, Failure> {
    let wire::Reader::Native { input, .. } = &piece.reader else {
        return Err(out_of_place("work"));
    };
    input.of::<Work>().ok_or_else(|| out_of_place("work"))
}

/// The plates View rendered of a piece as bits, dark from [`DARK`] on.
pub fn bits_of(
    piece: &wire::Piece,
    work: &Work,
    plates: impl IntoIterator<Item = wire::Plate>,
) -> Vec<(String, Bits)> {
    bits_dark_from(piece, work, plates, |_| DARK)
}

/// [`bits_of`] with each plate cut from a sample of its own ([`Bits::dark_from`]), which `dark`,
/// called once a plate, gives by its ink and its samples.
pub fn bits_dark_from(
    piece: &wire::Piece,
    work: &Work,
    plates: impl IntoIterator<Item = wire::Plate>,
    mut dark: impl FnMut(&wire::Plate) -> u8,
) -> Vec<(String, Bits)> {
    let [x0, y0, ..] = piece.region;
    let bits = plates.into_iter().map(|plate| {
        let mut bits = Bits::dark_from(work.raster.0, work.raster.1, dark(&plate));
        let wide = plate.width as usize;
        for y in (0..plate.height).step_by(SIDE as usize) {
            for x in (0..plate.width).step_by(SIDE as usize) {
                let from = y as usize * wide + x as usize;
                let samples = plate.samples.get(from..).unwrap_or_default();
                bits.set_tile((x0 + x) / SIDE, (y0 + y) / SIDE, samples, wide);
            }
        }
        (plate.ink, bits)
    });
    bits.collect()
}

/// Runs `read` with what tells that its job is canceled.
pub fn canceled<T>(reach: &mut dyn Reach, read: impl FnOnce(&dyn Fn() -> bool) -> T) -> T {
    let reach = RefCell::new(reach);
    read(&|| {
        let asked = reach.borrow_mut().ask(Query::Canceled);
        !matches!(asked, Ok(Answer::Canceled(false)))
    })
}

/// A second look read in its job; a canceled one gives none, and View drops it.
pub fn look(
    reach: &mut dyn Reach,
    piece: &wire::Piece,
    (work, due): (&Work, &Due),
    plates: Vec<wire::Plate>,
) -> Vec<Look> {
    look_dark_from(reach, piece, (work, due), plates, |_| DARK)
}

/// [`look`] with each plate cut as [`bits_dark_from`] cuts it.
pub fn look_dark_from(
    reach: &mut dyn Reach,
    piece: &wire::Piece,
    (work, due): (&Work, &Due),
    plates: Vec<wire::Plate>,
    dark: impl FnMut(&wire::Plate) -> u8,
) -> Vec<Look> {
    let bits = bits_dark_from(piece, work, plates, dark);
    let looks = canceled(reach, |stop| {
        due.looks(&bits, piece.region, work.ppi, work.frame, stop)
    });
    looks.unwrap_or_default()
}
