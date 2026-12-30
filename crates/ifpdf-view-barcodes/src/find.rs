//! The codes of an area of a plate: its lines read one by one, equal readings of neighboring lines
//! put together, and what is doubtful told apart.

use std::cmp::Ordering;

use crate::bits::{Bits, Stretch};
use crate::linear::{self, Reading, Runs};
use crate::matrix::matrix_codes;
use crate::pharmacode::{self, Beyond, Paint};
use crate::upright::{self, Upright};
use crate::zones::{Asked, Zones};
use crate::{
    Answer, Code, Cut, Place, Turned, Type, Verdict, around, components, look, square, within,
    zones,
};

/// Millimeters between two lines.
const STEP: f64 = 0.5;
/// Lines that agree before a code counts.
const AGREE: u32 = 3;
/// Millimeters without a reading a code may have across its bars.
const GAP: f64 = 2.0;
/// The least height of a Pharmacode's bars in the page's search, in millimeters: PG's least with
/// one sensor head. Text and textures give bars of 3 to 4.6 mm.
///
const HIGH_PAGE: f64 = 5.0;
/// The least height of a Pharmacode's bars in a frame the user draws, in millimeters: PG's least
/// with two sensor heads. A frame is the user's intent.
const HIGH_FRAME: f64 = 3.0;

/// The page an area is read on: its plates of the same size as the one read, this one among them
/// or not, by which a Pharmacode stands clear (rule (C), [`pharmacode::clear`]); and whether the
/// area is a frame the user draws, where a Pharmacode's bars may be shorter than in the page's
/// search.
#[derive(Clone, Copy)]
pub struct Page<'a> {
    pub plates: &'a [Bits],
    pub frame: bool,
}

impl Page<'_> {
    /// The least height of a Pharmacode's bars here, in millimeters.
    fn high(self) -> f64 {
        if self.frame { HIGH_FRAME } else { HIGH_PAGE }
    }
}
/// What comes nearer than this to the edge of the area is left out, in millimeters. Half a
/// millimeter under the 3 drawn around a candidate at an angle ([`AROUND`]), which may come out
/// that much larger than it was seen; a straight place's second look has more ([`crate::AROUND`]).
pub(crate) const EDGE: f64 = 2.5;
/// The least height of what looks like a linear code, for a second look and to be told, in
/// millimeters.
const PLACE: f64 = 2.0;
pub(crate) const TOLD: f64 = 4.0;
/// Pixels a module below which a linear code is read with doubt, and a check is not called wrong,
/// which a first look never does.
pub(crate) const SURE: f64 = 3.0;
const WRONG: f64 = 6.0;
/// The resolution of a linear code's second look.
pub(crate) const AGAIN: f64 = 1200.0;
/// The highest resolution at which a matrix code is read, in ppi: above it rows drawn with gaps
/// between them fall apart.
const MATRIX: f64 = 600.0;
/// Under this resolution a look is the first one, at which the zones are looked for.
const FIRST: f64 = 600.0;
/// How many lines go by between two looks at the stop flag.
pub(crate) const PATIENCE: usize = 64;

/// The bits an area is read of: what the functions below share.
pub struct Field<'a> {
    pub bits: &'a Bits,
    /// `[x0, y0, x1, y1]` in pixels, inside the page.
    pub area: [u32; 4],
    /// Pixels a millimeter.
    pub mm: f64,
}

impl Field<'_> {
    /// Whether something may be cut here: a side of the area is not the page's own edge, or a tile
    /// in it is not drawn.
    pub(crate) fn open(&self) -> bool {
        let [x0, y0, x1, y1] = self.area;
        let page = [self.bits.width(), self.bits.height()];
        x0 > 0
            || y0 > 0
            || x1 < page[0]
            || y1 < page[1]
            || !self.bits.drawn(self.area.map(f64::from))
    }

    /// The ends of a stretch of a line, along the row or the column, where the edge of what is
    /// read cuts it: the page's own edge cuts nothing.
    pub(crate) fn cut_ends(&self, down: bool, edges: &[i32]) -> [Option<i32>; 2] {
        let page = if down {
            self.bits.height()
        } else {
            self.bits.width()
        };
        let page = i32::try_from(page).unwrap_or(i32::MAX);
        let first = edges.first().copied().filter(|at| *at > 0);
        let last = edges.last().copied().filter(|at| *at < page);
        [first, last]
    }
}

/// The codes of `area`, `[x0, y0, x1, y1]` in pixels, on a plate drawn at `ppi`. What comes near
/// its edge (the page's own edge aside) or a tile not drawn yet is left out, and named in
/// [`Answer::cut`] with what else is cut there: a larger area gives it whole. `page`: the page it
/// lies on ([`Page`]). `None`: stopped.
pub fn read(
    bits: &Bits,
    page: Page<'_>,
    area: [u32; 4],
    ppi: f64,
    stop: &dyn Fn() -> bool,
) -> Option<Answer> {
    let [x0, y0, x1, y1] = area;
    let field = Field {
        bits,
        area: [x0, y0, x1.min(bits.width()), y1.min(bits.height())],
        mm: ppi / 25.4,
    };
    let mut found = Answer::default();
    for down in [false, true] {
        linear_codes(
            &field,
            Some(page.plates),
            page.high(),
            down,
            stop,
            &mut found,
        )?;
    }
    if ppi <= MATRIX {
        matrix_codes(&field, stop, &mut found)?;
    }
    let zones = if ppi < FIRST {
        zones::zones(&field, &found, stop)?
    } else {
        Zones::default()
    };
    let mut answer = settle(&field, found, zones.places);
    answer.turned = zones.turned;
    ask(&field, page, ppi, zones.asked, stop, &mut answer)?;
    Some(answer)
}

/// The zones at an angle that may as well be a table's rules, each read upright at once: a candidate
/// ([`Answer::turned`]) only where that shows a code, by a reading or by lines that look like one's.
/// One that cannot be drawn has nothing to judge by: it is a candidate still, and so told as cut,
/// where its squares make a zone without the loose ones; else it is named as cut and not told.
fn ask(
    field: &Field<'_>,
    page: Page<'_>,
    ppi: f64,
    asked: Vec<Asked>,
    stop: &dyn Fn() -> bool,
    answer: &mut Answer,
) -> Option<()> {
    for Asked { zone, firm } in asked {
        if stop() {
            return None;
        }
        // As `read_turned` skips it.
        let middle = middle(around(&zone.corners));
        let held = |code: &Code| !code.slants() && code.holds(middle);
        if answer.codes.iter().any(held) {
            continue;
        }
        match read_one(field, page, &zone, ppi, Way::Asked, stop)? {
            Err(_) if firm => answer.turned.push(zone),
            Err(rect) => answer.cut.push(Cut { rect, told: false }),
            Ok(read) if read.codes.is_empty() && read.places.is_empty() => {}
            Ok(_) => answer.turned.push(zone),
        }
    }
    Some(())
}

/// How a candidate is read ([`read_one`]).
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// A matrix candidate once more with its area grown, where its reading names a code cut.
    Grown,
    /// As it is.
    Once,
    /// Only what a reading or the lines show of a code: no zone and no place of its own.
    Asked,
}




const AROUND: f64 = 3.0;
/// The largest side of a matrix candidate, in millimeters, the bound of the components; grown to
/// the code its reading names cut it may be twice that, for the code lies on one side of a finder.
const MOST_MATRIX: f64 = 100.0;

/// Degrees about a Data Matrix candidate's solid side at which it is read once more where it reads
/// nothing there: with the side's own angle, five reads at most.
///
const NEAR: [f64; 4] = [0.25, -0.25, 0.5, -0.5];
/// The parts of a pixel by which a damaged turned code is drawn again at the first look: it reads or
/// not by where its bars fall on the pixels.
const PHASES: [f64; 3] = [0.5, 0.25, 0.75];








pub fn read_turned(
    bits: &Bits,
    page: Page<'_>,
    area: [u32; 4],
    ppi: f64,
    given: &[Turned],
    known: &[Code],
    stop: &dyn Fn() -> bool,
) -> Option<Answer> {
    let [x0, y0, x1, y1] = area;
    let field = Field {
        bits,
        area: [x0, y0, x1.min(bits.width()), y1.min(bits.height())],
        mm: ppi / 25.4,
    };
    let mut candidates: Vec<Turned> = given.to_vec();
    let mut cut = Vec::new();
    let mut rows = Vec::new();
    if ppi < FIRST {
        let found = components::candidates(&field, known, stop)?;
        let mut matrix = found.turned;
        // The largest first: a code read holds the candidates of its finders.
        let room = |turned: &Turned| size(around(&turned.corners));
        matrix.sort_by(|one, other| {
            room(other)
                .partial_cmp(&room(one))
                .unwrap_or(Ordering::Equal)
        });
        candidates.extend(matrix);
        cut.extend(found.cut);
        rows = found.rows;
    }
    // A straight reading at a slant holds no candidate: its zone gives it its corners.
    let holders: Vec<&Code> = (known.iter()).filter(|code| !code.slants()).collect();
    let mut codes: Vec<Code> = Vec::new();
    let mut places: Vec<Place> = Vec::new();
    let mut held_back: Vec<Code> = Vec::new();
    // The rows of bars last, each with whether its bars are a Pharmacode's.
    let all = (candidates.iter().map(|candidate| (candidate, None)))
        .chain((rows.iter()).map(|row| (&row.turned, Some(row.pharmacode))));
    for (candidate, bars) in all {
        if stop() {
            return None;
        }
        let middle = middle(around(&candidate.corners));
        let held = |code: &Code| code.holds(middle);
        if holders.iter().any(|code| held(code)) || codes.iter().any(held) {
            continue;
        }
        match read_one(&field, page, candidate, ppi, Way::Grown, stop)? {
            // A row of bars is cut only where its bars are a Pharmacode's: a row of italic letters
            // by a frame's side does not grow the frame.
            Err(rect) => {
                if bars != Some(false) {
                    cut.push(Cut { rect, told: true });
                }
            }
            Ok(mut answer) => {
                // A row of bars that reads nothing is no place and no cut: bars alone are no code,
                // for a letter can be one. A reading in doubt is one.
                if bars.is_some() && answer.codes.is_empty() {
                    answer.places.retain(|place| place.read.is_some());
                    answer.cut.clear();
                }
                for code in answer.codes {
                    if !codes.iter_mut().any(|other| other.join(&code)) {
                        codes.push(code);
                    }
                }
                for code in answer.held {
                    if !held_back.iter().any(|other| other.same(&code)) {
                        held_back.push(code);
                    }
                }
                places.extend(answer.places);
                cut.extend(answer.cut);
            }
        }
    }
    // What a code read holds is no place and no piece: a neighbor at an upright side.
    let frames: Vec<[[f64; 2]; 4]> = known.iter().chain(&codes).map(add_on_corners).collect();
    let held = |rect: [f64; 4]| (frames.iter()).any(|frame| within(frame, 0.0, middle(rect)));
    // Where slivers alone hold it ([`Code::slants`]), a reading in doubt of the same code stays: its
    // second look gives the code its corners and its turn.
    let sliver = |place: &Place| {
        let mut over = (known.iter().chain(&codes))
            .filter(|code| within(&add_on_corners(code), 0.0, middle(place.rect)));
        (place.read.as_ref()).is_some_and(|read| over.all(|code| code.slants() && code.reads(read)))
    };
    places.retain(|place| !held(place.rect) || sliver(place));
    cut.retain(|one| !held(one.rect));
    let mut left: Vec<Place> = Vec::new();
    for place in places {
        let one = |other: &Place| within(&other.corners, 0.0, middle(place.rect));
        if !left.iter().any(one) {
            left.push(place);
        }
    }
    // A cut within a place is looked at with it: the finders of a QR code too fine to read name it
    // cut, each.
    cut.retain(|one| !(left.iter()).any(|place| within(&place.corners, 0.0, middle(one.rect))));
    // A held one that a code read holds is no more held.
    held_back.retain(|code| !(frames.iter()).any(|frame| within(frame, 0.0, middle(code.rect()))));
    Some(Answer {
        codes,
        places: left,
        cut,
        turned: Vec::new(),
        held: held_back,
    })
}

/// The rectangle a turned place's second look reads at `ppi`, in its pixels at `ppi` too: the
/// rectangle around its upright area, which [`read_turned`] draws.
pub(crate) fn look_area(turned: &Turned, ppi: f64) -> [f64; 4] {
    upright::reach(turned, AROUND * ppi / 25.4)
}

/// One candidate read upright; `Err`: its upright area cannot be drawn, as a rectangle on the plate.
///
///
///
///
fn read_one(
    field: &Field<'_>,
    page: Page<'_>,
    candidate: &Turned,
    ppi: f64,
    way: Way,
    stop: &dyn Fn() -> bool,
) -> Option<Result<Answer, [f64; 4]>> {
    let matrix = candidate.matrix;
    let zoned = ppi < FIRST && way != Way::Asked;
    let [c0, c1, ..] = candidate.corners;
    let grow = AROUND * field.mm;
    let band = if matrix {
        1
    } else {
        (STEP * field.mm).round() as u32
    };
    // Variant (b): a linear candidate at its sharpest angle; a matrix one by its solid side, the
    // L of a Data Matrix, drawn upright once more.
    // At its own angle where the one refined reaches beyond what may be drawn.
    let mut candidate = candidate.clone();
    let mut sharp = None;
    if !matrix {
        let turned = upright::sharpest(field, &candidate, grow);
        if let Ok(drawn) = upright::draw(field, &turned, grow, band) {
            (candidate, sharp) = (turned, Some(drawn));
        }
    }
    let drawn = match sharp {
        Some(drawn) => Ok(drawn),
        None => upright::draw(field, &candidate, grow, band),
    };
    let mut upright = match drawn {
        Ok(upright) => upright,
        Err(corners) => return Some(Err(around(&corners))),
    };
    let solid = if matrix {
        upright::solid_side(&upright, grow)
    } else {
        None
    };
    if let Some(turn) = solid {
        let refined = Turned {
            turn: candidate.turn + turn,
            ..candidate.clone()
        };
        if let Ok(again) = upright::draw(field, &refined, grow, band) {
            (candidate, upright) = (refined, again);
        }
    }
    let Some(mut answer) = read_upright(
        &upright,
        field.mm,
        [matrix, zoned],
        ppi,
        grow,
        page.high(),
        stop,
    )?
    else {
        return Some(Ok(Answer::default()));
    };
    // A candidate drawn and read once more, `around` pixels about it. The outer `None`: stopped.
    let again = |turned: &Turned, around: f64| -> Option<Option<(upright::Upright, Answer)>> {
        if stop() {
            return None;
        }
        let Ok(drawn) = upright::draw(field, turned, around, band) else {
            return Some(None);
        };
        let kinds = [matrix, zoned];
        let read = read_upright(&drawn, field.mm, kinds, ppi, grow, page.high(), stop)?;
        Some(read.map(|read| (drawn, read)))
    };
    let nothing = |answer: &Answer| {
        answer.codes.is_empty()
            && answer.places.is_empty()
            && !answer.cut.iter().any(|one| one.told)
    };
    // A Data Matrix that reads nothing and names nothing at its solid side's angle is read at
    // `NEAR` about it, the first that reads or gives a place taken.
    //
    if solid.is_some() && nothing(&answer) {
        for offset in NEAR {
            let tried = Turned {
                turn: candidate.turn + offset,
                ..candidate.clone()
            };
            if let Some((drawn, read)) = again(&tried, grow)?
                && !(read.codes.is_empty() && read.places.is_empty())
            {
                (candidate, upright, answer) = (tried, drawn, read);
                break;
            }
        }
    }
    if !matrix && zoned && answer.codes.is_empty() && !answer.places.is_empty() {
        for part in PHASES {
            if let Some((drawn, read)) = again(&candidate, grow + part)?
                && !read.codes.is_empty()
            {
                (upright, answer) = (drawn, read);
                break;
            }
        }
    }
    let candidate = &candidate;
    if matrix && way == Way::Grown && answer.codes.is_empty() {
        let [a0, b0, a1, b1] = upright.area.map(f64::from);
        let own = [a0 + grow, b0 + grow, a1 - grow, b1 - grow];
        let wider =
            (answer.cut.iter())
                .filter(|one| one.told)
                .fold(own, |[x0, y0, x1, y1], one| {
                    let [u0, v0, u1, v1] = one.rect;
                    [x0.min(u0), y0.min(v0), x1.max(u1), y1.max(v1)]
                });
        if wider != own && size(wider) <= (2.0 * MOST_MATRIX * field.mm).powi(2) {
            let wider = Turned {
                corners: upright.rect(wider),
                ..candidate.clone()
            };
            return read_one(field, page, &wider, ppi, Way::Once, stop);
        }
    }
    // A Pharmacode that does not stand clear on the plates is no code and no place (rule (C)).
    let clear = |code: &Code| {
        code.kind != Type::Pharmacode || pharmacode::clear(code, field.bits, page.plates, true)
    };
    let codes: Vec<Code> = (answer.codes.into_iter())
        .filter(|code| is_linear(code.kind) != matrix)
        .map(|code| back(&upright, code, matrix))
        .filter(clear)
        .collect();
    let held: Vec<Code> = (answer.held.into_iter())
        .map(|code| back(&upright, code, matrix))
        .filter(clear)
        .collect();
    let mut places: Vec<Place> = (answer.places.into_iter())
        .filter(|place| (place.again == AGAIN) != matrix)
        .map(|place| {
            let corners = upright.corners(place.corners);
            Place {
                rect: around(&corners),
                read: place.read.map(|code| back(&upright, code, matrix)),
                corners,
                turn: candidate.turn,
                ..place
            }
        })
        .filter(|place| place.read.as_ref().is_none_or(clear))
        .collect();
    if !matrix && codes.is_empty() {
        // A zone that reads no code is a place, at the first look; at the second where the lines
        // see it again. A reading in doubt says more, but its look needs the zone's room: the rows
        // that read alone cut the code across its bars.
        let doubt: Vec<Place> = (places.iter())
            .filter(|place| place.read.is_some())
            .map(|place| Place {
                rect: around(&candidate.corners),
                corners: candidate.corners,
                ..place.clone()
            })
            .collect();
        let seen = zoned || !places.is_empty();
        places = if !doubt.is_empty() {
            doubt
        } else if seen {
            let side = f64::from(zones::side(field.mm));
            let along = (c1[0] - c0[0]).hypot(c1[1] - c0[1]) - 2.0 * side;
            vec![Place {
                rect: around(&candidate.corners),
                read: None,
                again: AGAIN,
                told: along >= TOLD * field.mm,
                corners: candidate.corners,
                turn: candidate.turn,
            }]
        } else {
            Vec::new()
        };
    }
    // A side of the upright bits cuts what lies beside the candidate: named where it looks like a
    // code; a side alone, as a screen has, is the candidate's own edge, not the area's.
    let cut = (answer.cut.into_iter())
        .filter(|one| one.told)
        .map(|one| Cut {
            rect: around(&upright.rect(one.rect)),
            ..one
        })
        .collect();
    Some(Ok(Answer {
        codes,
        places,
        cut,
        turned: Vec::new(),
        held,
    }))
}




fn read_upright(
    upright: &Upright,
    mm: f64,
    [matrix, zoned]: [bool; 2],
    ppi: f64,
    grow: f64,
    high: f64,
    stop: &dyn Fn() -> bool,
) -> Option<Option<Answer>> {
    let inner = Field {
        bits: &upright.bits,
        area: upright.area,
        mm,
    };
    let mut found = Answer::default();
    if matrix {
        if ppi <= MATRIX {
            matrix_codes(&inner, stop, &mut found)?;
        }
    } else {



        let [a0, b0, a1, b1] = upright.area;
        let across = (f64::from(a1 - a0) - 2.0 * grow) / mm;
        let line = inner.bits.line(false, (b0 + b1) / 2, a0, a1);
        if zones::no_code(&line, across) {
            let mut seen = Vec::new();
            for stretch in &line {
                let cut = inner
                    .cut_ends(false, &stretch.edges)
                    .map(|end| end.is_some());
                read_pharmacodes(stretch, cut, Paint::upright(mm), &mut seen);
            }
            if !seen.iter().any(|(_, seen)| !seen.cut) {
                return Some(None);
            }
        }
        linear_codes(&inner, None, high, false, stop, &mut found)?;
    }
    let zones = if !matrix && zoned {
        zones::zones(&inner, &found, stop)?.places
    } else {
        Vec::new()
    };
    Some(Some(settle(&inner, found, zones)))
}

/// A code read upright, on the plate. A linear one's corners are the rectangle along the upright
/// bits that holds them, each where the one read was: read at a slant there, its top and foot lie
/// along the rows, and the ends of a line stand to a pixel.
fn back(upright: &Upright, code: Code, matrix: bool) -> Code {
    let corners = if matrix {
        code.corners
    } else {
        let [x0, y0, x1, y1] = around(&code.corners);
        let (y0, y1) = bar_ends(upright, [x0, y0, x1, y1]);
        // The nearest in its own rectangle: of a low sliver both rows lie near one side of the grown
        // one.
        let own = square(around(&code.corners)).into_iter();
        let corners: Vec<_> = own.zip(square([x0, y0, x1, y1])).collect();
        code.corners.map(|[x, y]| {
            let near = |([u, v], _): &([f64; 2], [f64; 2])| (u - x).hypot(v - y);
            let nearest = (corners.iter()).min_by(|one, other| near(one).total_cmp(&near(other)));
            nearest.map_or([x, y], |(_, grown)| *grown)
        })
    };
    Code {
        corners: upright.corners(corners),
        ..code
    }
    .upward()
}

/// The rows of the upright bits where the bars of a linear code read in `[x0, y0, x1, y1]` end, up
/// and down: rows with half the edges of its middle row at least, from its own top and foot.
///
///
fn bar_ends(upright: &Upright, [x0, y0, x1, y1]: [f64; 4]) -> (f64, f64) {
    let bits = &upright.bits;
    let [from, to] = [x0.floor().max(0.0) as u32, x1.ceil().max(0.0) as u32];
    let edges = |row: u32| -> usize {
        (bits.line(false, row, from, to).iter())
            .map(|stretch| stretch.edges.len().saturating_sub(2))
            .sum()
    };
    let (top, foot) = (y0.max(0.0) as u32, (y1.ceil().max(1.0) as u32) - 1);
    let least = edges((top + foot) / 2).div_ceil(2).max(1);
    let [_, area_top, _, area_foot] = upright.area;
    let mut up = top;
    while up > area_top && edges(up - 1) >= least {
        up -= 1;
    }
    let mut down = foot;
    while down + 1 < area_foot && edges(down + 1) >= least {
        down += 1;
    }
    (f64::from(up), f64::from(down + 1))
}

/// A straight and a turned reading of one area as one answer:
/// the codes by [`together`].
///
///
///
///
pub fn both(mut answer: Answer, turned: Answer) -> Answer {
    let frames: Vec<[[f64; 2]; 4]> = turned.codes.iter().map(add_on_corners).collect();
    let held = |rect: [f64; 4]| (frames.iter()).any(|frame| within(frame, 0.0, middle(rect)));
    answer.places.retain(|place| !held(place.rect));
    answer.places.extend(turned.places);
    answer.cut.extend(turned.cut);
    together(&mut answer.codes, turned.codes);
    together(&mut answer.held, turned.held);
    answer.turned.clear();
    answer
}

/// The codes of a straight and a turned reading of one area as one list: a turned code the same as
/// a straight one is dropped, and a straight reading at a slant takes its corners; its content,
/// verdict and rank stay its own. Of several such readings of
/// one code, slivers that its lines read apart, one is left, with the word of the quiet zone of any
/// of them. A Pharmacode's takes the turned one's `text` too, and so its other reading: the straight
/// one at 2° to 10° short of a quarter turn turns at that quarter turn, the turned one at its own
/// angle, so where a half turn lies between them their first readings differ.
///
pub fn together(codes: &mut Vec<Code>, turned: Vec<Code>) {
    for mut code in turned {
        // `join` gives the one left the word of `code` alone.
        code.tight |= (codes.iter()).any(|known| known.tight && known.clone().join(&code));
        let mut one = false;
        codes.retain_mut(|known| !known.join(&code) || !std::mem::replace(&mut one, true));
        if !one {
            codes.push(code);
        }
    }
}

/// The places of the lines `step` pixels apart that cross `from..to`. They stand on the page's
/// grid, not on the area's: a larger area finds the same.
pub(crate) fn grid(step: f64, from: u32, to: u32) -> impl Iterator<Item = u32> {
    let first = (f64::from(from) / step).ceil() as u32;
    (first..)
        .map(move |line| (f64::from(line) * step).round() as u32)
        .skip_while(move |at| *at < from)
        .take_while(move |at| *at < to)
}

/// Where a line of a group lies: the line, and the ends of the code on it.
#[derive(Clone, Copy)]
struct At {
    line: u32,
    from: i32,
    to: i32,
}


struct Seen {
    kind: Type,
    text: String,
    add_on: Option<String>,
    verdict: Verdict,
    /// From the first bar to the end of the last, along the line.
    from: i32,
    to: i32,
    module: f64,
    gain: f64,
    /// A light margin beside it is short ([`Reading::tight`]).
    tight: bool,
    /// A Pharmacode's bars all alike near the width that tells thin from thick; of the other types
    /// a wrong check of what looks damaged ([`Reading::stray`]), or a code that no check proves at
    /// the page's edge ([`Seen::at_edge`]).
    doubt: bool,
    /// A cut end of the stretch cuts it: a Pharmacode, or a code that asks for a margin and may be
    /// a part of a longer one ([`Seen::at_edge`]).
    cut: bool,
    /// Where the row of bars goes on beyond a Pharmacode ([`pharmacode::Reading::beyond`]).
    beyond: [Option<[i32; 2]>; 2],
}

impl From<Reading> for Seen {
    fn from(reading: Reading) -> Seen {
        Seen {
            kind: reading.kind,
            text: reading.text,
            add_on: reading.add_on,
            verdict: reading.verdict,
            from: reading.from,
            to: reading.to,
            module: reading.module,
            gain: reading.gain,
            tight: reading.tight,
            doubt: reading.stray,
            cut: false,
            beyond: [None; 2],
        }
    }
}

impl Seen {
    /// The light at an edge counts as far as it is seen, for the types that ask for a margin:
    /// `at_end` as [`Reading::at_end`], `cut` whether the
    /// edge of what is read cuts that side. A cut side with so little light that it may be a space
    /// of a longer code cuts the code: a larger area reads it whole. At the page's own edge nothing
    /// more can be drawn: under a margin a right check proves the code, which gets the word of the
    /// quiet zone, and without one it is in doubt.
    fn at_edge(mut self, at_end: [Option<f64>; 2], cut: [bool; 2]) -> Seen {
        if !asks_margin(self.kind) {
            return self;
        }
        for (light, cut) in at_end.into_iter().zip(cut) {
            let Some(light) = light else { continue };
            if cut {
                self.cut |= light < linear::INSIDE;
            } else if light < linear::MARGIN {
                let right = self.verdict == Verdict::Right;
                self.tight |= right;
                self.doubt |= !right;
            }
        }
        self
    }

    fn pharmacode(reading: pharmacode::Reading, paint: Paint) -> Seen {
        Seen {
            kind: Type::Pharmacode,
            text: reading.text,
            add_on: None,
            verdict: Verdict::None,
            from: reading.from,
            to: reading.to,
            module: reading.module,
            gain: paint.gain,
            tight: false,
            doubt: reading.doubt,
            cut: reading.cut,
            beyond: reading.beyond,
        }
    }
}

/// Equal readings of neighboring lines.
struct Group {
    reading: Seen,
    light: bool,
    /// Read against the direction of the line.
    back: bool,
    first: At,
    last: At,
    lines: u32,
    /// The sums of the modules and the gains.
    module: f64,
    gain: f64,
    /// The lines beside which a light margin is short.
    tight: u32,
    /// The lines in doubt.
    doubt: u32,
    /// The lines on which the row of bars goes on before a Pharmacode, and after it.
    beyond: [Vec<Beyond>; 2],
    add_ons: Vec<(String, u32)>,
}

impl Group {
    fn add(&mut self, at: At, reading: Seen) {
        self.last = at;
        self.lines += 1;
        self.module += reading.module;
        self.gain += reading.gain;
        self.tight += u32::from(reading.tight);
        self.doubt += u32::from(reading.doubt);
        self.go_on(at, reading.beyond);
        self.note(reading.add_on);
    }

    fn go_on(&mut self, at: At, beyond: [Option<[i32; 2]>; 2]) {
        let ends = [at.from, at.to];
        for ((rows, bars), end) in self.beyond.iter_mut().zip(beyond).zip(ends) {
            let line = at.line;
            rows.extend(bars.map(|bars| Beyond { line, end, bars }));
        }
    }

    /// Where it begins (0) or ends (1) along `line`.
    fn end_at(&self, end: usize, line: u32) -> f64 {
        let along = |at: At| f64::from(if end == 0 { at.from } else { at.to });
        let lines = f64::from(self.last.line - self.first.line).max(1.0);
        let slope = (along(self.last) - along(self.first)) / lines;
        along(self.first) + slope * (f64::from(line) - f64::from(self.first.line))
    }

    /// Whether a Pharmacode read as `code`, by lines along the rows or `down` the columns, is a part
    /// of a longer row of bars ([`pharmacode::goes_on`]). `all`: the groups of the field. A bar that
    /// is the end of a linear code beside it is none of the row's, as in [`beside_codes`], also
    /// where that code is read on other lines alone: a Pharmacode in its margin hides it.
    fn in_a_row(&self, field: &Field<'_>, down: bool, code: &Code, all: &[Group]) -> bool {
        let [x0, y0, x1, y1] = code.rect();
        let ends = if down { [x0, x1] } else { [y0, y1] };
        let lines = f64::from(self.last.line - self.first.line).max(1.0);
        let slope = f64::from(self.last.from - self.first.from) / lines;
        let bar = |along: f64, line: f64| {
            let [x, y] = if down { [line, along] } else { [along, line] };
            field.bits.get(x.floor() as i64, y.floor() as i64) == Some(!self.light)
        };
        let gap = GAP * field.mm;
        let codes: Vec<&Group> = (all.iter())
            .filter(|other| other.reading.kind != Type::Pharmacode)
            .filter(|other| other.light == self.light && other.lines >= AGREE)
            .filter(|other| f64::from(other.first.line) <= f64::from(self.last.line) + gap)
            .filter(|other| f64::from(self.first.line) <= f64::from(other.last.line) + gap)
            .collect();
        (self.beyond.iter().zip([false, true])).any(|(rows, after)| {
            let free = |row: &&Beyond| {
                let [near, _] = row.bars;
                let near = f64::from(if after {
                    row.end + near
                } else {
                    row.end - near
                });
                let steady = f64::from(pharmacode::STEADY);
                !(codes.iter())
                    .any(|code| (code.end_at(usize::from(!after), row.line) - near).abs() <= steady)
            };
            let rows: Vec<Beyond> = rows.iter().filter(free).copied().collect();
            pharmacode::goes_on(&rows, self.lines, after, ends, slope, field.mm, &bar)
        })
    }

    fn note(&mut self, add_on: Option<String>) {
        let Some(add_on) = add_on else { return };
        match self.add_ons.iter_mut().find(|(text, _)| *text == add_on) {
            Some((_, lines)) => *lines += 1,
            None => self.add_ons.push((add_on, 1)),
        }
    }

    /// Whether its lines leave it in doubt: a Pharmacode one of them, for it has no check; a code
    /// of another type fewer than [`AGREE`] that are sure.
    fn doubt(&self) -> bool {
        match self.reading.kind {
            Type::Pharmacode => self.doubt > 0,
            _ => self.lines - self.doubt < AGREE,
        }
    }

    /// Whether a reading at `at` is the next line of this one.
    fn fits(&self, at: At, reading: &Seen, (light, back): (bool, bool), gap: f64) -> bool {
        let lines = f64::from(at.line - self.last.line);
        // A code may stand up to some ten degrees aslant.
        let near = |one: i32, other: i32| f64::from((one - other).abs()) <= 2.0 + 0.2 * lines;
        self.light == light
            && self.back == back
            && lines <= gap
            && near(at.from, self.last.from)
            && near(at.to, self.last.to)
            && self.reading.kind == reading.kind
            && self.reading.text == reading.text
            && self.reading.verdict == reading.verdict
            && self.reading.cut == reading.cut
    }
}

/// The linear codes of the field's lines along its rows, or down its columns. `plates`: on a
/// plate, the page's, by which a Pharmacode stands clear; `None`: the field is the upright drawing
/// of a turned candidate, whose widths count as `Paint::upright` says and whose codes are judged
/// turned back (`read_one`). `high`: the least height of a Pharmacode's bars, in millimeters
/// ([`Page`]).
fn linear_codes(
    field: &Field<'_>,
    plates: Option<&[Bits]>,
    high: f64,
    down: bool,
    stop: &dyn Fn() -> bool,
    found: &mut Answer,
) -> Option<()> {
    let upright = plates.is_none();
    let [x0, y0, x1, y1] = field.area;
    let (lines, along) = if down {
        ([x0, x1], [y0, y1])
    } else {
        ([y0, y1], [x0, x1])
    };
    let step = (STEP * field.mm).max(1.0);
    let gap = GAP * field.mm;
    let mut open: Vec<Group> = Vec::new();
    let mut done: Vec<Group> = Vec::new();
    let mut places = look::Places::default();
    let mut pieces = look::Places::default();
    let near = EDGE * field.mm;
    let paint = if upright {
        Paint::upright(field.mm)
    } else {
        Paint::plate(field.mm)
    };
    let mut readings = Vec::new();
    for (count, line) in grid(step, lines[0], lines[1]).enumerate() {
        if count % PATIENCE == 0 && stop() {
            return None;
        }
        let (mut alike, mut cut) = (Vec::new(), Vec::new());
        for stretch in field.bits.line(down, line, along[0], along[1]) {
            let [first, last] = field.cut_ends(down, &stretch.edges);
            for found in look::lines(&stretch, field.mm, look::PIECE) {
                // A piece of a code whose end comes near an edge that cuts it.
                let ([from, to], edges) = found.ends();
                let at_edge = first.is_some_and(|edge| f64::from(from - edge) <= near)
                    || last.is_some_and(|edge| f64::from(edge - to) <= near);
                if at_edge {
                    cut.push(found.clone());
                }
                if edges >= look::EDGES {
                    alike.push(found);
                }
            }
            let cut = [first.is_some(), last.is_some()];
            read_stretch(&stretch, cut, paint, upright, &mut readings);
        }
        places.add(line, gap as u32, field.mm, alike);
        pieces.add(line, gap as u32, field.mm, cut);
        for (side, reading) in readings.drain(..) {
            let at = At {
                line,
                from: reading.from,
                to: reading.to,
            };
            let place = |group: &&mut Group| group.fits(at, &reading, side, gap);
            match open.iter_mut().find(place) {
                Some(group) => group.add(at, reading),
                None => open.push(group(at, side, reading)),
            }
        }
        let near = |group: &Group| f64::from(line - group.last.line) <= gap;
        let (still, over) = open.into_iter().partition(near);
        open = still;
        done.extend(over);
    }
    done.extend(open);
    for group in done.iter().filter(|group| group.lines >= AGREE) {
        let code = code(field, down, group);
        if group.reading.cut && code.kind != Type::Pharmacode {
            found.cut.push(Cut {
                rect: code.rect(),
                told: true,
            });
            continue;
        }
        if code.kind == Type::Pharmacode {
            // Its bars as high as `high`, a pixel aside; a cut one is named, not read. One as high
            // as a frame asks and lower than `high` is held back, sure and whole ([`Answer::held`]).
            let [c0, c1, ..] = code.corners;
            let height = (c1[0] - c0[0]).hypot(c1[1] - c0[1]);
            let lower = |bound: f64| height < bound * field.mm - paint.gain;
            if lower(HIGH_FRAME) {
                continue;
            }
            // Its bars' ends and gaps clear on every plate, or it is dropped (rule (C)).
            if plates.is_some_and(|plates| !pharmacode::clear(&code, field.bits, plates, false)) {
                continue;
            }
            // On a plate a row of bars that goes on beside it proves it is no code.
            if !upright && group.in_a_row(field, down, &code, &done) {
                continue;
            }
            let held = lower(high);
            if group.reading.cut {
                if !held {
                    found.cut.push(Cut {
                        rect: code.rect(),
                        told: true,
                    });
                }
                continue;
            }
            if held {
                let code = code.upward();
                if !(doubt(&code, field.mm) || group.doubt()) {
                    found.held.push(code);
                }
                continue;
            }
        }
        let code = code.upward();
        if doubt(&code, field.mm) || group.doubt() {
            found
                .places
                .push(Place::straight(code.rect(), Some(code), AGAIN, true));
        } else {
            found.codes.push(code);
        }
    }
    let rect = |place: &look::Found| {
        let ([from, to], [first, last]) = (place.along.map(f64::from), place.lines);
        let (first, last) = (f64::from(first), f64::from(last + 1));
        if down {
            [first, from, last, to]
        } else {
            [from, first, to, last]
        }
    };
    for place in places.finish(PLACE * field.mm, field.mm) {
        let [first, last] = place.lines;
        let told = f64::from(last - first) >= TOLD * field.mm;
        found
            .places
            .push(Place::straight(rect(&place), None, AGAIN, told));
    }
    for piece in pieces.finish(PLACE * field.mm, field.mm) {
        found.cut.push(Cut {
            rect: rect(&piece),
            told: true,
        });
    }
    Some(())
}

/// The readings of a stretch, bars dark and bars light, both ways, a Pharmacode in the line's own
/// direction alone; the ends are given along the line whatever the way. `(light, back)` goes with
/// each. `cut`: whether its first and its last end are cut (`Field::cut_ends`); `upright`: on the
/// upright drawing of a turned candidate.
fn read_stretch(
    stretch: &Stretch,
    cut: [bool; 2],
    paint: Paint,
    upright: bool,
    out: &mut Vec<((bool, bool), Seen)>,
) {
    let first = out.len();
    read_pharmacodes(stretch, cut, paint, out);
    let mut codes = Vec::new();
    read_codes(stretch, cut, upright, out, &mut codes);
    if let Some(pharmacodes) = out.get_mut(first..) {
        beside_codes(pharmacodes, &codes);
    }
}

/// The row of bars beyond a Pharmacode is none of its own where the nearest bar there is another
/// code's: the first or the last one of a linear code of `codes`, each its color and its two ends;
/// or that of another Pharmacode beyond which it does not go on, while it goes on at no other side
/// of this one. So two side by side stay, and of three in a row, which groups of equal strokes make
/// too, all go.
fn beside_codes(read: &mut [((bool, bool), Seen)], codes: &[(bool, [i32; 2])]) {
    // The near edge of the nearest bar at a side.
    let near = |seen: &Seen, side: usize| match (side, seen.beyond) {
        (0, [Some([bar, _]), _]) => Some(seen.from - bar),
        (1, [_, Some([bar, _])]) => Some(seen.to + bar),
        _ => None,
    };
    for ((light, _), seen) in read.iter_mut() {
        for side in [0, 1] {
            let own = |(color, ends): &(bool, [i32; 2])| {
                color == light && ends.get(1 - side).copied() == near(seen, side)
            };
            if codes.iter().any(own)
                && let Some(beyond) = seen.beyond.get_mut(side)
            {
                *beyond = None;
            }
        }
    }
    // Of each Pharmacode its color, its ends and where the row goes on.
    let all: Vec<(bool, [i32; 2], [bool; 2])> = (read.iter())
        .filter(|(_, seen)| seen.kind == Type::Pharmacode)
        .map(|((light, _), seen)| {
            let on = seen.beyond.map(|beyond| beyond.is_some());
            (*light, [seen.from, seen.to], on)
        })
        .collect();
    for ((light, _), seen) in read.iter_mut() {
        let side = match seen.beyond {
            [Some(_), None] => 0,
            [None, Some(_)] => 1,
            _ => continue,
        };
        let ends_there = |(color, ends, on): &(bool, [i32; 2], [bool; 2])| {
            color == light
                && ends.get(1 - side).copied() == near(seen, side)
                && on.get(side) == Some(&false)
        };
        if all.iter().any(ends_there) {
            seen.beyond = [None; 2];
        }
    }
}

/// The linear codes of a stretch as [`read_stretch`] has them, and into `codes` of each its color
/// and its two ends along the line, its add-on with it.
fn read_codes(
    stretch: &Stretch,
    cut: [bool; 2],
    upright: bool,
    out: &mut Vec<((bool, bool), Seen)>,
    codes: &mut Vec<(bool, [i32; 2])>,
) {
    let runs = stretch.edges.len().saturating_sub(1);
    if runs < 25 {
        // No code has fewer: Code 128 of one character.
        return;
    }
    let turned: Vec<i32> = stretch.edges.iter().rev().map(|edge| -edge).collect();
    let mut found = Vec::new();
    for light in [false, true] {
        for back in [false, true] {
            // The color of the first run in this direction.
            let dark = if back {
                stretch.dark ^ runs.is_multiple_of(2)
            } else {
                stretch.dark
            };
            // The upright drawing has short margins of its own making: its edge cuts nothing.
            let cut = match (upright, back) {
                (true, _) => [false; 2],
                (false, true) => [cut[1], cut[0]],
                (false, false) => cut,
            };
            let runs = Runs {
                edges: if back { &turned } else { &stretch.edges },
                first_bar: usize::from(dark == light),
                cut,
            };
            linear::read(&runs, &mut found);
            out.extend(found.drain(..).map(|mut reading| {
                let (from, end) = (reading.from, reading.end);
                codes.push((light, if back { [-end, -from] } else { [from, end] }));
                if back {
                    (reading.from, reading.to) = (-reading.to, -reading.from);
                }
                let at_end = reading.at_end;
                let seen = Seen::from(reading);
                let seen = if upright {
                    seen
                } else {
                    seen.at_edge(at_end, cut)
                };
                ((light, back), seen)
            }));
        }
    }
}

/// The Pharmacodes of a stretch, bars dark and bars light, in the line's own direction alone: the
/// other way is a code's second reading, not a second code.
fn read_pharmacodes(
    stretch: &Stretch,
    cut: [bool; 2],
    paint: Paint,
    out: &mut Vec<((bool, bool), Seen)>,
) {
    // Two margins, two bars and a gap at least.
    if stretch.edges.len() < 6 {
        return;
    }
    let mut pharmacodes = Vec::new();
    for light in [false, true] {
        let first_bar = usize::from(stretch.dark == light);
        pharmacode::read(
            &stretch.edges,
            first_bar,
            !light,
            cut,
            paint,
            &mut pharmacodes,
        );
        let seen = pharmacodes
            .drain(..)
            .map(|one| Seen::pharmacode(one, paint));
        out.extend(seen.map(|seen| ((light, false), seen)));
    }
}

fn group(at: At, (light, back): (bool, bool), mut reading: Seen) -> Group {
    let add_on = reading.add_on.take();
    let mut group = Group {
        light,
        back,
        first: at,
        last: at,
        lines: 1,
        module: reading.module,
        gain: reading.gain,
        tight: u32::from(reading.tight),
        doubt: u32::from(reading.doubt),
        beyond: [Vec::new(), Vec::new()],
        add_ons: Vec::new(),
        reading,
    };
    group.go_on(at, group.reading.beyond);
    group.note(add_on);
    group
}

/// The types read only with light beside them, [`linear::MARGIN`].
fn asks_margin(kind: Type) -> bool {
    matches!(kind, Type::Itf | Type::Itf14 | Type::UpcE)
}

/// Whether the reading may be at fault instead of the code: every line of a vector code crosses
/// the same pixel columns and repeats one rounding error, so lines that agree prove nothing. A wrong
/// check of a first look always, for at its few pixels damage passes for rounding, but where a
/// second look, which has [`crate::AROUND`] beside the place, could not show the margin the type
/// asks for ([`Seen::at_edge`]). `mm`: pixels a millimeter.
fn doubt(code: &Code, mm: f64) -> bool {
    let seen_again = !asks_margin(code.kind) || code.module * linear::MARGIN < crate::AROUND * mm;
    let least = match code.verdict {
        Verdict::Wrong { .. } if mm * 25.4 < FIRST && seen_again => return true,
        Verdict::Wrong { .. } => WRONG,
        _ => SURE,
    };
    code.module < least
}

fn code(field: &Field<'_>, down: bool, group: &Group) -> Code {
    let lines = f64::from(group.lines);
    let (top, bottom) = (
        f64::from(grow(field, down, group.first, -1)),
        f64::from(grow(field, down, group.last, 1) + 1),
    );
    // The four corners as the line sees them: where it begins and ends, at its first and at its
    // last line.
    let at = |along: i32, across: f64| {
        let along = f64::from(along);
        if down {
            [across, along]
        } else {
            [along, across]
        }
    };
    let first = [at(group.first.from, top), at(group.first.to, top)];
    let last = [at(group.last.from, bottom), at(group.last.to, bottom)];
    // From the code's own lower left corner, clockwise. A line across reads an upright code from
    // its left; a line down reads one turned clockwise, whose foot is at the left.
    let corners = match (down, group.back) {
        (false, false) => [last[0], first[0], first[1], last[1]],
        (false, true) => [first[1], last[1], last[0], first[0]],
        (true, false) => [first[0], last[0], last[1], first[1]],
        (true, true) => [last[1], first[1], first[0], last[0]],
    };
    let add_on = group
        .add_ons
        .iter()
        .filter(|(_, lines)| *lines >= AGREE)
        .max_by_key(|(_, lines)| *lines)
        .map(|(text, _)| text.clone());
    Code {
        kind: group.reading.kind,
        text: group.reading.text.clone(),
        add_on,
        verdict: group.reading.verdict.clone(),
        corners,
        light: group.light,
        module: group.module / lines,
        gain: group.gain / lines,
        tight: group.tight >= AGREE,
    }
}

/// The last pixel line from `at` on, upward (`way` -1) or downward, that still has the same bars:
/// the lines read are half a millimeter apart.
fn grow(field: &Field<'_>, down: bool, at: At, way: i32) -> u32 {
    let (Ok(from), Ok(to)) = (u32::try_from(at.from), u32::try_from(at.to)) else {
        return at.line;
    };
    let edges = |line: u32| match field.bits.line(down, line, from, to).as_slice() {
        [stretch] => stretch.edges.clone(),
        _ => Vec::new(),
    };
    let bars = edges(at.line);
    let mut last = at.line;
    for _ in 0..(STEP * field.mm).ceil() as u32 {
        let Some(next) = last.checked_add_signed(way) else {
            break;
        };
        let here = edges(next);
        let same = here.len() == bars.len()
            && here
                .iter()
                .zip(&bars)
                .all(|(one, other)| (one - other).abs() <= 2);
        if !same {
            break;
        }
        last = next;
    }
    last
}

/// The answer without its doubles and without what lies at the edge of the area; `zones` are the
/// places of the zones (`zones.rs`). The held Pharmacodes ([`Answer::held`]) beside the codes,
/// moving none of them.
pub(crate) fn settle(field: &Field<'_>, found: Answer, zones: Vec<Place>) -> Answer {
    let Answer {
        codes,
        places,
        cut: edges,
        held: holding,
        ..
    } = found;
    let mut kept: Vec<Code> = Vec::new();
    for code in codes {
        let one = |other: &&mut Code| rivals(field, other, &code) || bands(field, other, &code);
        let Some(other) = kept.iter_mut().find(one) else {
            kept.push(code);
            continue;
        };
        let tight = other.reads(&code) && (other.tight || code.tight);
        if rank(&code) > rank(other) {
            *other = code;
        }
        other.tight |= tight;
    }
    let inside = |code: &Code| {
        kept.iter().any(|other| {
            is_linear(code.kind)
                && (!is_linear(other.kind) || code.text.len() < other.text.len())
                && share_of(&code.corners, &other.corners) > 0.5
        })
    };
    let nested: Vec<bool> = kept.iter().map(inside).collect();
    let mut nested = nested.into_iter();
    kept.retain(|_| !nested.next().unwrap_or(false));

    // A reading in doubt first: it says more than a place not read. Then the zones, which a place
    // that a line saw in part would hold off, and then that place and the places of matrix codes.
    let (mut read, seen): (Vec<_>, Vec<_>) =
        places.into_iter().partition(|place| place.read.is_some());
    let order = |place: &Place| place.read.as_ref().map(rank);
    read.sort_by(|one, other| {
        order(other)
            .partial_cmp(&order(one))
            .unwrap_or(Ordering::Equal)
    });
    // Each with whether it is a zone.
    let mut left: Vec<(Place, bool)> = Vec::new();
    let all = (read.into_iter().map(|place| (place, false)))
        .chain(zones.into_iter().map(|place| (place, true)))
        .chain(seen.into_iter().map(|place| (place, false)));
    for (place, zone) in all {
        let near = |rect: [f64; 4]| share(place.rect, wider(rect, GAP * field.mm)) >= 0.5;
        if kept.iter().any(|code| near(with_add_on(code))) {
            continue;
        }
        let line = !zone && place.read.is_none() && place.again == AGAIN;
        match left.iter_mut().find(|(one, _)| near(one.rect)) {
            // A place of the lines within a zone: the zone takes in its rectangle and its word,
            // for the zone may have lost a square at the code's end.
            Some((one, true)) if line => {
                let ([x0, y0, x1, y1], [u0, v0, u1, v1]) = (one.rect, place.rect);
                one.rect = [x0.min(u0), y0.min(v0), x1.max(u1), y1.max(v1)];
                one.corners = square(one.rect);
                one.told |= place.told;
            }
            Some(_) => {}
            None => left.push((place, zone)),
        }
    }
    let left: Vec<Place> = left.into_iter().map(|(place, _)| place).collect();
    let (kept, out): (Vec<Code>, Vec<Code>) =
        (kept.into_iter()).partition(|code| whole(field, code.rect()));
    let (left, gone): (Vec<Place>, Vec<Place>) =
        (left.into_iter()).partition(|place| whole(field, place.rect));
    let named = (out.iter().map(Code::rect))
        .chain(gone.iter().map(|place| place.rect))
        .map(|rect| Cut { rect, told: true });
    let mut cut: Vec<Cut> = Vec::new();
    for one in named.chain(edges) {
        // What a code read holds is no piece; of two that are one place the larger stands.
        let held = |code: &Code| holds(with_add_on(code), middle(one.rect));
        if kept.iter().any(held) {
            continue;
        }
        let same = |other: &&mut Cut| {
            other.told == one.told
                && (holds(other.rect, middle(one.rect)) || holds(one.rect, middle(other.rect)))
        };
        match cut.iter_mut().find(same) {
            Some(other) if size(one.rect) > size(other.rect) => *other = one,
            Some(_) => {}
            None => cut.push(one),
        }
    }
    // A held Pharmacode as the codes are kept: of two rivals the better; none a code kept rivals
    // or mostly holds, none at the edge of the area.
    let mut held: Vec<Code> = Vec::new();
    for code in holding {
        let over = |other: &Code| {
            rivals(field, other, &code) || share_of(&code.corners, &other.corners) > 0.5
        };
        if kept.iter().any(over) {
            continue;
        }
        match held.iter_mut().find(|other| rivals(field, other, &code)) {
            Some(other) if rank(&code) > rank(other) => *other = code,
            Some(_) => {}
            None => held.push(code),
        }
    }
    held.retain(|code| whole(field, code.rect()));
    Answer {
        codes: kept,
        places: left,
        cut,
        turned: Vec::new(),
        held,
    }
}

fn middle([x0, y0, x1, y1]: [f64; 4]) -> [f64; 2] {
    [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
}

fn holds([x0, y0, x1, y1]: [f64; 4], [x, y]: [f64; 2]) -> bool {
    x0 <= x && x <= x1 && y0 <= y && y <= y1
}

fn size([x0, y0, x1, y1]: [f64; 4]) -> f64 {
    (x1 - x0) * (y1 - y0)
}

/// Whether a type is of bars, not of cells.
pub fn is_linear(kind: Type) -> bool {
    !matches!(
        kind,
        Type::DataMatrix | Type::Gs1DataMatrix | Type::Qr | Type::Gs1Qr
    )
}

/// Whether only one of the two can be true: one code of both colors, or a code whose damaged
/// lines agree on another content. Two sound codes are never rivals for standing close together.
fn rivals(field: &Field<'_>, one: &Code, other: &Code) -> bool {
    if one.same(other) {
        return true;
    }
    let near = |a: f64, b: f64| (a - b).abs() <= 5.0 * one.module;
    let ([x0, y0, x1, y1], [u0, v0, u1, v1]) = (one.rect(), other.rect());
    let sound = |code: &Code| code.verdict == Verdict::Right;
    one.kind == other.kind
        && one.light == other.light
        && !(sound(one) && sound(other))
        && share(one.rect(), wider(other.rect(), 1.5 * STEP * field.mm)) > 0.0
        && (near(x0, u0) && near(x1, u1) || near(y0, v0) && near(y1, v1))
}

/// Whether both are bands of one code that damage across it parts: one content over the same ends,
/// and the bars go on between them. Two codes have light between them.
fn bands(field: &Field<'_>, one: &Code, other: &Code) -> bool {
    if !(is_linear(one.kind)
        && one.kind == other.kind
        && one.light == other.light
        && one.text == other.text)
    {
        return false;
    }
    let near = |a: f64, b: f64| (a - b).abs() <= 5.0 * one.module;
    let ([x0, y0, x1, y1], [u0, v0, u1, v1]) = (one.rect(), other.rect());
    let level = one.turn().is_multiple_of(180);
    // The ends along the lines, and the gap from the last line of the one to the first of the other.
    let ([from, to], [last, first]) = if level && near(x0, u0) && near(x1, u1) {
        ([x0.max(u0), x1.min(u1)], [y1.min(v1) - 1.0, y0.max(v0)])
    } else if !level && near(y0, v0) && near(y1, v1) {
        ([y0.max(v0), y1.min(v1)], [x1.min(u1) - 1.0, x0.max(u0)])
    } else {
        return false;
    };
    let edges = |line: f64| -> usize {
        let line = (field.bits).line(!level, line as u32, from as u32, to as u32);
        (line.iter())
            .map(|stretch| stretch.edges.len().saturating_sub(2))
            .sum()
    };
    let least = edges(last).min(edges(first)).div_ceil(2).max(1);
    let step = (STEP * field.mm / 2.0).max(1.0);
    let count = ((first - last - 1.0) / step).ceil().max(0.0) as u32;
    (0..count).all(|at| edges(last + 1.0 + f64::from(at) * step) >= least)
}

/// Of two rivals the sound one, then the larger.
fn rank(code: &Code) -> (bool, f64) {
    let [x0, y0, x1, y1] = code.rect();
    (
        !matches!(code.verdict, Verdict::Wrong { .. }),
        (x1 - x0) * (y1 - y0),
    )
}

/// The rectangle of a code, with the room of its add-on when it has one.
pub(crate) fn with_add_on(code: &Code) -> [f64; 4] {
    around(&add_on_corners(code))
}

/// The corners of a code, with the room of its add-on when it has one: 12 modules of distance and
/// 47 of five digits, beyond the right end of its own foot. The add-on looks like a code by itself.
pub(crate) fn add_on_corners(code: &Code) -> [[f64; 2]; 4] {
    let [c0, c1, c2, c3] = code.corners;
    if code.add_on.is_none() {
        return code.corners;
    }
    let long = (c3[0] - c0[0]).hypot(c3[1] - c0[1]).max(1e-9);
    let room = 59.0 * code.module / long;
    let by = [(c3[0] - c0[0]) * room, (c3[1] - c0[1]) * room];
    let moved = |[x, y]: [f64; 2]| [x + by[0], y + by[1]];
    [c0, c1, moved(c2), moved(c3)]
}

/// The part of the first shape of four corners that lies in the second, both convex.
fn share_of(of: &[[f64; 2]; 4], within: &[[f64; 2]; 4]) -> f64 {
    let area = |points: &[[f64; 2]]| {
        let mut sum = 0.0;
        for (index, [x, y]) in points.iter().enumerate() {
            let [u, v] = points
                .get((index + 1) % points.len())
                .copied()
                .unwrap_or([*x, *y]);
            sum += x * v - u * y;
        }
        sum / 2.0
    };
    let way = area(within).signum();
    // The first clipped by each side of the second (Sutherland and Hodgman, 1974).
    let mut clipped: Vec<[f64; 2]> = of.to_vec();
    for (index, [ax, ay]) in within.iter().enumerate() {
        let [bx, by] = within.get((index + 1) % 4).copied().unwrap_or([*ax, *ay]);
        let side = |[x, y]: [f64; 2]| way * ((bx - ax) * (y - ay) - (by - ay) * (x - ax));
        let mut next = Vec::new();
        for (at, point) in clipped.iter().enumerate() {
            let following = clipped
                .get((at + 1) % clipped.len())
                .copied()
                .unwrap_or(*point);
            let (here, there) = (side(*point), side(following));
            if here >= 0.0 {
                next.push(*point);
            }
            if (here >= 0.0) != (there >= 0.0) {
                let part = here / (here - there);
                next.push([
                    point[0] + part * (following[0] - point[0]),
                    point[1] + part * (following[1] - point[1]),
                ]);
            }
        }
        clipped = next;
        if clipped.is_empty() {
            return 0.0;
        }
    }
    area(&clipped).abs() / area(of).abs().max(1.0)
}

/// The part of the first rectangle that lies in the second.
fn share(of: [f64; 4], within: [f64; 4]) -> f64 {
    let [x0, y0, x1, y1] = of;
    let [u0, v0, u1, v1] = within;
    let wide = (x1.min(u1) - x0.max(u0)).max(0.0);
    let high = (y1.min(v1) - y0.max(v0)).max(0.0);
    wide * high / ((x1 - x0) * (y1 - y0)).max(1.0)
}

fn wider([x0, y0, x1, y1]: [f64; 4], by: f64) -> [f64; 4] {
    [x0 - by, y0 - by, x1 + by, y1 + by]
}

/// Whether the rectangle keeps its distance from what is not read here.
fn whole(field: &Field<'_>, rect: [f64; 4]) -> bool {
    let [x0, y0, x1, y1] = wider(rect, EDGE * field.mm);
    let [left, top, right, bottom] = field.area;
    let page = [field.bits.width(), field.bits.height()];
    (left == 0 || x0 >= f64::from(left))
        && (top == 0 || y0 >= f64::from(top))
        && (right == page[0] || x1 <= f64::from(right))
        && (bottom == page[1] || y1 <= f64::from(bottom))
        && field.bits.drawn([x0, y0, x1, y1])
}
