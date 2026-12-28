//! What is made of the plates' answers that View's passes and a frame's calls read: the second
//! looks due and what they gave, and the list of codes gathered from them.
//! What a guest tells of a code besides, it keeps
//! beside the record ([`super::Beside`]). Of the engine nothing is asked here.

pub use ifpdf_view_barcodes::{AROUND, both};
use ifpdf_view_barcodes::{
    Answer, Bits, Code, Page, Place, Type, Verdict, read, read_turned, reversed, within,
};
use schemars::JsonSchema;
use serde::Serialize;

/// The resolution of the search, and what it goes down to on a page whose bits would pass the
/// bound.
pub const PPI: [u32; 3] = [300, 200, 150];

/// The most second looks of a page.
pub const LOOKS: usize = 40;

pub const MM: f64 = 25.4;

/// What the passes read of a plate, as the core hands it over ([`AreaRead::take`]).
#[derive(Clone)]
pub struct PlateRead {
    pub name: String,
    pub answer: Answer,
    pub turned: Answer,
}

impl PlateRead {
    /// Its straight and turned answers as one.
    pub fn both(&self) -> std::borrow::Cow<'_, Answer> {
        if self.turned == Answer::default() {
            return std::borrow::Cow::Borrowed(&self.answer);
        }
        std::borrow::Cow::Owned(both(self.answer.clone(), self.turned.clone()))
    }
}

/// A place due for its second look, on one plate or several, in pixels of the search.
#[derive(Clone, Debug)]
pub struct Due {
    pub rect: [f64; 4],
    pub again: f64,
    /// Each plate with its own place there and whether it may be told.
    pub plates: Vec<(String, [f64; 4], bool)>,
    /// A turned place, looked at alone: its upright area read turned.
    pub turned: Option<Box<Place>>,
}

impl Due {
    /// Adds a plate's place to the dues: to the one of the same place and resolution, or as a due
    /// of its own; a turned place always alone.
    pub fn add(dues: &mut Vec<Due>, name: &str, place: &Place) {
        let one = (name.to_string(), place.rect, place.told);
        let alone = place.turned().is_some();
        let same = |due: &&mut Due| {
            !alone
                && due.turned.is_none()
                && due.again == place.again
                && one_place(due.rect, place.rect)
        };
        match dues.iter_mut().find(same) {
            Some(due) => {
                let ([x0, y0, x1, y1], [u0, v0, u1, v1]) = (due.rect, place.rect);
                due.rect = [x0.min(u0), y0.min(v0), x1.max(u1), y1.max(v1)];
                due.plates.push(one);
            }
            None => dues.push(Due {
                rect: place.rect,
                again: place.again,
                plates: vec![one],
                turned: alone.then(|| Box::new(place.clone())),
            }),
        }
    }

    /// Whether it goes before the turned passes: a straight place that may be told,
    /// the common straight code read at its look.
    pub fn first(&self) -> bool {
        self.turned.is_none() && self.plates.iter().any(|(_, _, told)| *told)
    }

    /// The corners of a plate's place `rect` of it: a turned place's along it.
    pub fn corners(&self, rect: [f64; 4]) -> Corners {
        self.turned
            .as_ref()
            .map_or_else(|| upright(rect), |place| place.corners)
    }

    /// What its look draws, in pixels at its resolution: the place and `AROUND`; a turned
    /// place's upright area (`Place::look`). `ppi`: the search's.
    pub fn area(&self, ppi: u32) -> [f64; 4] {
        match &self.turned {
            Some(place) => place.look(f64::from(ppi)),
            None => {
                let by = self.again / f64::from(ppi);
                let more = AROUND * self.again / MM;
                let [x0, y0, x1, y1] = self.rect.map(|side| side * by);
                [x0 - more, y0 - more, x1 + more, y1 + more]
            }
        }
    }

    /// What its look gives of each of its plates, of the plates' `bits` over `area` (left, top,
    /// right, bottom, pixels at its resolution), in pixels of the search's `ppi`; `frame`: in a
    /// frame. A Pharmacode stands clear on every plate. `None`: stopped.
    pub fn looks(
        &self,
        bits: &[(String, Bits)],
        area: [u32; 4],
        ppi: u32,
        frame: bool,
        stop: &dyn Fn() -> bool,
    ) -> Option<Vec<Look>> {
        let plates: Vec<Bits> = bits.iter().map(|(_, bits)| bits.clone()).collect();
        let on = Page {
            plates: &plates,
            frame,
        };
        let looks = self.plates.iter().map(|(name, place, told)| {
            let answer = match bits.iter().find(|(plate, _)| plate == name) {
                Some((_, bits)) => self.read(bits, on, area, ppi, stop)?,
                None => Answer::default(),
            };
            Some(Look {
                plate: name.clone(),
                place: *place,
                corners: self.corners(*place),
                told: *told,
                answer,
            })
        });
        looks.collect()
    }

    /// What its look gives where the memory's bound refused it: each of its places as it was, not
    /// read.
    pub fn unread(&self) -> Vec<Look> {
        let looks = self.plates.iter().map(|(name, rect, told)| Look {
            plate: name.clone(),
            place: *rect,
            corners: self.corners(*rect),
            told: *told,
            answer: Answer {
                places: vec![Place {
                    rect: *rect,
                    read: None,
                    again: self.again,
                    told: *told,
                    corners: self.corners(*rect),
                    turn: self.turned.as_ref().map_or(0.0, |place| place.turn),
                }],
                ..Answer::default()
            },
        });
        looks.collect()
    }

    /// What its look reads of a plate's bits over `area`, in pixels of the search's `ppi`: a
    /// turned place by its candidate alone; `page`: its plates drawn for the look, and whether in a
    /// frame. `None`: stopped.
    pub fn read(
        &self,
        bits: &Bits,
        page: Page<'_>,
        area: [u32; 4],
        ppi: u32,
        stop: &dyn Fn() -> bool,
    ) -> Option<Answer> {
        let by = self.again / f64::from(ppi);
        let answer = match self.turned.as_ref().and_then(|place| place.turned()) {
            Some(mut given) => {
                given.corners = given.corners.map(|corner| corner.map(|side| side * by));
                read_turned(bits, page, area, self.again, &[given], &[], stop)?
            }
            None => read(bits, page, area, self.again, stop)?,
        };
        Some(answer.scaled(1.0 / by))
    }
}

/// What a second look gave of a plate.
#[derive(Clone)]
pub struct Look {
    pub plate: String,
    pub place: [f64; 4],
    /// Its place's corners: a turned place's along it.
    pub corners: Corners,
    pub told: bool,
    pub answer: Answer,
}

/// What was read of a page or a frame, and what is made of it: the second looks, the list.
#[derive(Clone)]
pub struct AreaRead {
    pub ppi: u32,
    /// From the points of the page as shown to its default user space.
    pub to_page: [f64; 6],
    /// The frame as dragged, in pixels: what counts. None for the page.
    pub within: Option<[f64; 4]>,
    pub plates: Vec<PlateRead>,
    /// The second looks made, and what they gave.
    pub looked: usize,
    pub looks: Vec<Look>,
    /// Raised with every answer.
    pub version: u64,
}

impl AreaRead {
    pub fn new(ppi: u32, to_page: [f64; 6]) -> Self {
        Self {
            ppi,
            to_page,
            within: None,
            plates: Vec::new(),
            looked: 0,
            looks: Vec::new(),
            version: 0,
        }
    }

    /// The record of a frame read, with the answers of its plates and its looks.
    pub fn framed(read: FrameRead) -> Self {
        let plates = (read.answers.into_iter()).map(|(name, answer)| PlateRead {
            name,
            answer,
            turned: Answer::default(),
        });
        Self {
            within: Some(read.within),
            plates: plates.collect(),
            looked: read.looked,
            looks: read.looks,
            ..Self::new(read.ppi, read.to_page)
        }
    }

    /// Takes what the passes read of a plate so far, in place of what they had.
    pub fn take(&mut self, plate: &str, answer: Answer, turned: Answer) {
        self.name(plate);
        if let Some(of) = self.plates.iter_mut().find(|of| of.name == plate) {
            (of.answer, of.turned) = (answer, turned);
        }
        self.version += 1;
    }

    /// Names a plate of the page: nothing is read of it yet where it is new.
    pub fn name(&mut self, plate: &str) {
        if !self.plates.iter().any(|of| of.name == plate) {
            self.plates.push(PlateRead {
                name: plate.to_string(),
                answer: Answer::default(),
                turned: Answer::default(),
            });
        }
    }

    /// The second look that gives the answer for a place of a plate.
    pub fn look_at(&self, plate: &str, rect: [f64; 4]) -> Option<&Look> {
        self.look_on(plate, &Ground::upright(rect))
    }

    /// The second look that gives the answer for what stands at `ground` of a plate.
    fn look_on(&self, plate: &str, ground: &Ground) -> Option<&Look> {
        (self.looks.iter())
            .find(|look| look.plate == plate && Ground::of(&look.corners).is_at(ground))
    }

    /// Whether a second look somewhere on the page has read the same: a sheet of equal labels
    /// costs one.
    pub fn confirmed(&self, place: &Place) -> bool {
        place.read.as_ref().is_some_and(|read| {
            let mut codes = self.looks.iter().flat_map(|look| &look.answer.codes);
            codes.any(|code| equal(code, read))
        })
    }

    /// The places due for a second look on the plates `asked`.
    pub fn dues(&self, asked: &[String]) -> Vec<Due> {
        if self.looked >= LOOKS {
            return Vec::new();
        }
        let plates = self.plates.iter().filter(|p| asked.contains(&p.name));
        self.due(plates, |plate, place| {
            let ground = Ground::of(&place.corners);
            self.look_on(plate, &ground).is_none() && !self.confirmed(place)
        })
    }

    /// The second looks of a frame just read, fixed for it: every place that counts, on every
    /// plate, whatever an earlier one of them reads.
    pub fn frame_dues(&self) -> Vec<Due> {
        self.due(self.plates.iter(), |_, _| true)
    }

    /// The looks at the places of `plates` that count and that `wanted` names by the plate. Last those
    /// at a code read already, a sliver whose corners they mend: under [`LOOKS`] they push out no
    /// place without a reading.
    fn due<'a>(
        &self,
        plates: impl Iterator<Item = &'a PlateRead>,
        wanted: impl Fn(&str, &Place) -> bool,
    ) -> Vec<Due> {
        let (mut out, mut last): (Vec<Due>, Vec<(&str, Place)>) = Default::default();
        for plate in plates {
            let both = plate.both();
            for place in &both.places {
                if !self.counts(place.rect) || !wanted(&plate.name, place) {
                    continue;
                }
                let ground = Ground::of(&place.corners);
                let read = |code: &Code| Ground::of_code(code).is_at(&ground);
                match both.codes.iter().any(read) {
                    true => last.push((&plate.name, place.clone())),
                    false => Due::add(&mut out, &plate.name, place),
                }
            }
        }
        for (plate, place) in &last {
            Due::add(&mut out, plate, place);
        }
        out
    }

    /// Whether the middle of a rectangle lies in the frame as dragged; all of a page
    /// counts.
    fn counts(&self, rect: [f64; 4]) -> bool {
        self.within.is_none_or(|within| holds(within, middle(rect)))
    }

    /// The codes read on the plates `asked`, each with its inks, and the places not read.
    pub fn collect(&self, asked: &[String], ended: bool) -> Gathered {
        // A place looked at keeps the answer of that look, whatever later passes read there.
        let mut codes: Vec<(Code, Vec<CodeInk>, ())> = Vec::new();
        let mut unread: Vec<Corners> = Vec::new();
        let told = ended || self.looked >= LOOKS;
        // A frame tells what its middle is in, and what is still cut there.
        let counts = |rect: [f64; 4]| self.counts(rect);
        for of in self.plates.iter().filter(|p| asked.contains(&p.name)) {
            let (name, answer) = (&of.name, of.both());
            let looked = |ground: Ground| self.look_on(name, &ground);
            if self.within.is_some() {
                let cut = answer.cut.iter().filter(|cut| cut.told);
                unread.extend((cut.map(|cut| cut.rect).filter(|rect| counts(*rect))).map(upright));
            }
            let mut add = |code: &Code| {
                if !counts(code.rect()) {
                    return;
                }
                let ink = CodeInk {
                    name: name.clone(),
                    gaps: code.light,
                };
                put(&mut codes, (code.clone(), vec![ink], ()), |(), ()| false);
            };
            for code in &answer.codes {
                // A sliver of a turned code goes only for a code that the look at its place reads.
                let gone = looked(Ground::of_code(code)).is_some_and(|look| {
                    let ground = Ground::of(&look.corners);
                    let here = |code: &Code| ground.is_at(&Ground::of_code(code));
                    !code.slants() || look.answer.codes.iter().any(here)
                });
                if !gone {
                    add(code);
                }
            }
            for place in &answer.places {
                match &place.read {
                    _ if looked(Ground::of(&place.corners)).is_some() => {}
                    Some(read) if self.confirmed(place) => add(read),
                    _ if told && place.told && counts(place.rect) => unread.push(place.corners),
                    _ => {}
                }
            }
            for look in self.looks.iter().filter(|look| look.plate == *name) {
                let ground = Ground::of(&look.corners);
                let here = |code: &&Code| ground.is_at(&Ground::of_code(code));
                let mut read = look.answer.codes.iter().filter(here).peekable();
                // Nothing read there: told if the look finds the place again, for a halftone
                // rarely looks like a code at both resolutions.
                // By rectangles: a turned place's look reads its own candidate alone.
                let again = |place: &Place| meet(ground.rect, around(&place.corners));
                if read.peek().is_none()
                    && look.told
                    && counts(look.place)
                    && look.answer.places.iter().any(again)
                {
                    unread.push(look.corners);
                }
                read.for_each(&mut add);
            }
        }
        // A stretch of a code that looks like a shorter one, read on another plate.
        let grounds: Vec<(Ground, usize)> = codes
            .iter()
            .map(|(code, ..)| (Ground::of_code(code), code.text.len()))
            .collect();
        let mut index = 0;
        codes.retain(|(code, ..)| {
            let own = index;
            index += 1;
            let at = middle(code.rect());
            !grounds.iter().enumerate().any(|(other, (ground, length))| {
                other != own && *length > code.text.len() && ground.holds(at)
            })
        });
        let read: Vec<Ground> = grounds.into_iter().map(|(ground, _)| ground).collect();
        let codes = codes.into_iter().map(|(code, inks, ())| (code, inks));
        (codes.collect(), not_read(&read, unread))
    }
}

/// Puts a code with its inks, and what is known `beside` it, into a list: the first code that it
/// joins ([`Code::join`]) takes in the others that it joins, slivers of one code, with their inks and
/// their words, and `beside` what is `better`.
pub(super) fn put<T>(
    codes: &mut Vec<(Code, Vec<CodeInk>, T)>,
    (code, inks, beside): (Code, Vec<CodeInk>, T),
    better: impl Fn(&T, &T) -> bool,
) {
    let mut one: Vec<usize> = Vec::new();
    for (index, (known, ..)) in codes.iter_mut().enumerate() {
        if known.join(&code) {
            one.push(index);
        }
    }
    let Some((first, others)) = one.split_first() else {
        codes.push((code, inks, beside));
        return;
    };
    let mut joined = vec![(code, inks, beside)];
    joined.extend(others.iter().rev().map(|index| codes.remove(*index)));
    let Some((known, own, kept)) = codes.get_mut(*first) else {
        return;
    };
    for (code, inks, beside) in joined {
        known.tight |= code.tight;
        for ink in inks {
            if !own.iter().any(|known| known.name == ink.name) {
                own.push(ink);
            }
        }
        if better(&beside, kept) {
            *kept = beside;
        }
    }
}

/// What a code or a place covers, by which it is told whether two are one: its rectangle, or where
/// it stands at an angle its own corners, for the rectangle around them holds its neighbors.
pub(super) struct Ground {
    rect: [f64; 4],
    turned: Option<Corners>,
}

impl Ground {
    fn upright(rect: [f64; 4]) -> Ground {
        Ground { rect, turned: None }
    }

    /// Of a place's corners: a straight place's are its rectangle's.
    fn of(corners: &Corners) -> Ground {
        let rect = around(corners);
        Ground {
            rect,
            turned: (*corners != upright(rect)).then_some(*corners),
        }
    }

    /// Of a code: a straight reading's corners may slant, and its turn is a quarter turn.
    pub(super) fn of_code(code: &Code) -> Ground {
        Ground {
            rect: code.rect(),
            turned: (!code.turn().is_multiple_of(90)).then_some(code.corners),
        }
    }

    fn holds(&self, point: [f64; 2]) -> bool {
        match &self.turned {
            Some(corners) => within(corners, 0.0, point),
            None => holds(self.rect, point),
        }
    }

    /// Whether both are one place: the middle of one lies in the other.
    fn is_at(&self, other: &Ground) -> bool {
        self.holds(middle(other.rect)) || other.holds(middle(self.rect))
    }
}

/// The places of `unread`, each once, that are none of the codes `read`.
pub(super) fn not_read(read: &[Ground], unread: Vec<Corners>) -> Vec<Corners> {
    let mut places: Vec<Corners> = Vec::new();
    for corners in unread {
        let ground = Ground::of(&corners);
        if !read.iter().any(|code| code.is_at(&ground))
            && !places.iter().any(|known| Ground::of(known).is_at(&ground))
        {
            places.push(corners);
        }
    }
    places
}

/// What a frame's job reads.
#[derive(Clone)]
pub struct FrameRead {
    pub ppi: u32,
    /// From the points of the page as shown to its default user space.
    pub to_page: [f64; 6],
    pub within: [f64; 4],
    pub answers: Vec<(String, Answer)>,
    pub looks: Vec<Look>,
    /// The looks it made itself, of its own [`LOOKS`].
    pub looked: usize,
}

/// The codes read, each with its inks, and the places not read, in pixels of a record.
pub type Gathered = (Vec<(Code, Vec<CodeInk>)>, Vec<Corners>);

/// The corners of a place in pixels, from its own lower left one, clockwise.
pub type Corners = [[f64; 2]; 4];

/// The corners of an upright rectangle, as [`Corners`].
pub const fn upright([x0, y0, x1, y1]: [f64; 4]) -> Corners {
    [[x0, y1], [x0, y0], [x1, y0], [x1, y1]]
}

/// The upright rectangle around corners.
pub fn around(corners: &Corners) -> [f64; 4] {
    let [first, ..] = *corners;
    corners.iter().fold(
        [first[0], first[1], first[0], first[1]],
        |[x0, y0, x1, y1], [x, y]| [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)],
    )
}

/// An ink a code stands in.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, JsonSchema)]
pub struct CodeInk {
    pub name: String,
    /// The bars are left open in it.
    pub gaps: bool,
}

/// A code of a page.
#[derive(Clone, Debug)]
pub struct FoundCode {
    /// Its corners in pixels of the search.
    pub code: Code,
    pub inks: Vec<CodeInk>,
    /// Its corners in points of the page's default user space, from its own lower left one,
    /// clockwise.
    pub page: [[f64; 2]; 4],
    /// The same in millimeters from the top left corner of the page as shown.
    pub mm: [[f64; 2]; 4],
    /// Whole degrees clockwise as seen on the page as shown, 0 to 359, of its upward side; within
    /// 2° of a quarter turn that quarter turn ([`Code::turn`]).
    pub turn: u16,
    /// Its check digit wrong, or a fault of what its guest knows beside ([`Beside::wrong`]).
    ///
    /// [`Beside::wrong`]: super::Beside::wrong
    pub wrong: bool,
}

impl FoundCode {
    /// The corners its frame goes through: its
    /// own, or where its turn is a quarter turn those of the upright rectangle around them, each
    /// its own corner's nearest: a straight code's own corners as they are.
    pub fn framed(&self) -> [[f64; 2]; 4] {
        if !self.turn.is_multiple_of(90) {
            return self.page;
        }
        let [x0, y0, x1, y1] = self.bounds();
        let near = |v: f64, a: f64, b: f64| if (v - a).abs() <= (v - b).abs() { a } else { b };
        let snapped = (self.page).map(|[x, y]| [near(x, x0, x1), near(y, y0, y1)]);
        let whole = [[x0, y0], [x0, y1], [x1, y0], [x1, y1]];
        match whole.iter().all(|corner| snapped.contains(corner)) {
            true => snapped,
            false => upright([x0, y0, x1, y1]),
        }
    }

    /// Its place on the page: left, bottom, right, top.
    pub fn bounds(&self) -> [f64; 4] {
        around(&self.page)
    }

    pub fn key(&self) -> RowKey {
        let code = &self.code;
        let value = |text: &str| text.parse::<u32>().unwrap_or_default();
        let content = match other_reading(code) {
            Some(other) if value(&other) < value(&code.text) => (other, Some(code.text.clone())),
            other => (code.text.clone(), other),
        };
        (
            code.kind,
            content,
            code.add_on.clone(),
            code.verdict.clone(),
            self.inks.clone(),
        )
    }
}

/// What makes codes equal: type, content, add-on, check, inks. A Pharmacode's content is its two
/// readings, the smaller first, for a half turn reads the same bars the other way.
///
pub type RowKey = (
    Type,
    (String, Option<String>),
    Option<String>,
    Verdict,
    Vec<CodeInk>,
);

/// A Pharmacode's reading from its other end; none for another type.
pub fn other_reading(code: &Code) -> Option<String> {
    (code.kind == Type::Pharmacode)
        .then(|| reversed(&code.text))
        .flatten()
}

/// A row of the list: equal codes, by their places in [`Found::codes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeRow {
    pub codes: Vec<usize>,
}

/// What is found on a page so far.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub codes: Vec<FoundCode>,
    /// The codes with a fault first, then from the top of the page down.
    pub rows: Vec<CodeRow>,
    /// Places that look like a code and were not read.
    pub unread: Vec<UnreadPlace>,
}

/// A place that looks like a code and was not read, its corners as of a [`FoundCode`].
#[derive(Clone, Debug)]
pub struct UnreadPlace {
    pub page: [[f64; 2]; 4],
    pub mm: [[f64; 2]; 4],
}

pub fn middle([x0, y0, x1, y1]: [f64; 4]) -> [f64; 2] {
    [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
}

pub fn holds([x0, y0, x1, y1]: [f64; 4], [x, y]: [f64; 2]) -> bool {
    (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
}

/// Whether two rectangles are one place: the middle of one lies in the other.
pub fn one_place(a: [f64; 4], b: [f64; 4]) -> bool {
    holds(a, middle(b)) || holds(b, middle(a))
}

pub fn meet(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Whether two readings are equal in type, content and check.
pub fn equal(one: &Code, other: &Code) -> bool {
    (one.kind, &one.text, &one.verdict) == (other.kind, &other.text, &other.verdict)
}
