//! Two files aligned by points: what one or two
//! places of one file, clicked in another too, say of how its page lies on the other's. Over any key
//! of a view, with no session and no toolkit, as [`crate::link`].
//!
//! A file can stand at an angle of its own. The points are told of
//! the upright page, so an angle moves none of them, and the ways between them are read there; the
//! stand is between the two pages as they are shown. Of two files the second takes the angle.

use ifpdf_view_document::Tilt;

use crate::laid::Laid;
use crate::link::{Links, ONE_SCALE, Stand, one_scale};
use crate::view::Orientation;

/// The most the size of the artwork may be; the least is 1 over it.
pub(crate) const SIZE_MOST: f64 = 20.0;
/// How many times the errors of its two clicks B lies from A at least.
const FAR: f64 = 10.0;
/// How near to a quarter turn two points tell one, degrees.
const QUARTER: f64 = 2.0;
/// How far off a quarter turn they deny one.
const ASKEW: f64 = 10.0;
/// The largest difference of two shifts that are one, points.
const ONE_PLACE: f64 = 0.01;
/// What a tilt told in thousandths of a degree can miss the angle of two points by, and no more is
/// told of it.
const ROUNDED: f64 = 0.001;

/// A place clicked in a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Point {
    /// Points from the crop box's top left corner of the upright page, y down.
    pub at: [f64; 2],
    /// How far off the click can be, points of the same page.
    pub error: f64,
}

/// A quarter turn, the mirror or the angle of one file alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Clockwise; counterclockwise below 0.
    Quarters(i8),
    Mirror,
    /// To so many quarter turns, 0 to 3, and this tilt under them.
    Angle(u8, Tilt),
}

impl Step {
    /// The picture that stands in `of`, after this step on the screen.
    pub(crate) fn of(self, of: Orientation) -> Orientation {
        match self {
            Step::Quarters(quarters) => of.turned(quarters),
            Step::Mirror => of.mirror(),
            Step::Angle(turns, _) => of.at(turns),
        }
    }

    /// The tilt of a file at `tilt` after this step.
    pub(crate) fn tilt(self, tilt: Tilt) -> Tilt {
        match self {
            Step::Angle(_, to) => to,
            Step::Quarters(_) | Step::Mirror => tilt,
        }
    }
}

/// How the other's page is turned to the own one as the two stand on the screen.
fn seen(stand: &Stand) -> Orientation {
    stand.look.undone().of_front()
}

/// The other's page turned by `turn` and made `size` times as large, its point `other` on the own
/// point `own`.
fn about(size: f64, turn: Orientation, own: [f64; 2], other: [f64; 2]) -> Laid {
    let laid = Laid {
        size,
        turn,
        shift: [0.0, 0.0],
    };
    let [x, y] = laid.way(other);
    Laid {
        shift: [own[0] - x, own[1] - y],
        ..laid
    }
}

/// `stand` after `step` of the own file alone, which stands in `own` and at `tilt`, the other one in
/// `other` (18): the own point `pivot` of the upright page keeps its place. `one_place`: of two views of
/// one document at one angle a place stays the same place, and the look alone changes.
pub(crate) fn stepped(
    stand: &Stand,
    [own, other]: [Orientation; 2],
    tilt: Tilt,
    step: Step,
    pivot: [f64; 2],
    one_place: bool,
) -> Stand {
    let look = other.undone().after(step.of(own));
    let turned = Stand { look, ..*stand };
    if one_place {
        return turned;
    }
    let under = stand.laid().inverse().at(tilt.turn(pivot));
    let pivot = step.tilt(tilt).turn(pivot);
    let Laid { size, turn, shift } = about(stand.size, seen(&turned), pivot, under);
    Stand {
        size,
        turn,
        shift,
        ..turned
    }
}

/// What the ways from A to B in the two files say.
#[derive(Clone, Copy, Debug)]
struct Ways {
    /// How much larger the other's artwork is on the own page.
    size: f64,
    /// The directions of the own way and the other's, degrees clockwise from the right.
    own: f64,
    other: f64,
    /// By how much the clicks leave the angle between the two open, degrees.
    open: f64,
}

impl Ways {
    /// None where B is too near to A in either file, or the size out of bounds (6, "Bounds").
    fn of(a: [Point; 2], b: [Point; 2]) -> Option<Ways> {
        let mut ways = a.into_iter().zip(b).map(|(a, b)| {
            let [x, y] = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
            (x.hypot(y), a.error + b.error, y.atan2(x).to_degrees())
        });
        let (own, other) = ways.next().zip(ways.next())?;
        let near = |(long, error, _): (f64, f64, f64)| long <= 0.0 || long <= FAR * error;
        if near(own) || near(other) {
            return None;
        }
        let size = match (own.0 - other.0).abs() <= own.1 + other.1 {
            true => 1.0,
            false => own.0 / other.0,
        };
        ((1.0 / SIZE_MOST..=SIZE_MOST).contains(&size)).then(|| Ways {
            size,
            own: own.2,
            other: other.2,
            open: (own.1 / own.0 + other.1 / other.0).to_degrees(),
        })
    }

    /// By how many degrees clockwise the own way lies past the other's, the other's page mirrored or not,
    /// the two pages shown at `tilts`.
    fn past(&self, mirrored: bool, [own, other]: [Tilt; 2]) -> f64 {
        match mirrored {
            true => self.own - (180.0 - self.other) + own.degrees() + other.degrees(),
            false => self.own - self.other + own.degrees() - other.degrees(),
        }
    }

    /// The quarter turn nearest to what they say of pages shown at `tilts`, the other's mirrored or not,
    /// and by how many degrees clockwise the own one is past it.
    fn left(&self, mirrored: bool, tilts: [Tilt; 2]) -> (Orientation, f64) {
        let quarters = self.past(mirrored, tilts) / 90.0;
        let whole = quarters.round();
        // Two directions and two tilts lie less than 630 degrees apart.
        (
            looked(mirrored).turned(whole as i8),
            (quarters - whole) * 90.0,
        )
    }

    /// The angle what the clicks leave open hides.
    fn hides(&self, degrees: f64) -> bool {
        degrees.abs() <= self.open.max(ROUNDED)
    }

    /// The same where they bear a mirror a person has set in a file that cannot be turned (19).
    fn borne(&self, mirrored: bool, tilts: [Tilt; 2]) -> Option<Orientation> {
        let (turn, off) = self.left(mirrored, tilts);
        (off.abs() <= QUARTER.max(self.open)).then_some(turn)
    }

    /// Whether the other's page is mirrored, as they say by themselves of files whose link has it so or
    /// not (6, 20). The link's own reading is denied on the upright pages, and by `given` too, the tilts
    /// the two have and these points did not give.
    fn told(&self, link: bool, given: Option<[Tilt; 2]>) -> bool {
        let off = |mirrored: bool, tilts: [Tilt; 2]| self.left(mirrored, tilts).1.abs();
        let tells = off(!link, UPRIGHT) <= QUARTER
            && off(link, UPRIGHT) >= ASKEW
            && given.is_none_or(|tilts| off(link, tilts) >= ASKEW)
            && self.open < QUARTER;
        link != tells
    }

    /// The turn of the stand and the tilt of the file `of`, by which the own way is `left` degrees past
    /// the other's, the other file at its tilt of `tilts`.
    fn solved(
        &self,
        mirrored: bool,
        tilts: [Tilt; 2],
        of: Which,
        left: f64,
    ) -> (Orientation, Tilt) {
        let past = self.past(mirrored, of.put(tilts, Tilt::NONE)) - left;
        let past = past - 360.0 * (past / 360.0).round();
        // The tilt asked stands on the left of the equation with its sign, or on the right; under the
        // mirror it changes sides.
        let (turns, tilt) = Tilt::apart(past, of == Which::Own || mirrored).unwrap_or_default();
        (looked(mirrored).at(turns), tilt)
    }

    /// The same by the points alone: an angle that what the clicks leave open hides is none, and the two
    /// stand alike.
    fn given(&self, mirrored: bool, tilts: [Tilt; 2], of: Which) -> (Orientation, Tilt) {
        let (_, left) = self.left(mirrored, UPRIGHT);
        let left = if self.hides(left) { left } else { 0.0 };
        self.solved(mirrored, tilts, of, left)
    }
}

/// Two upright pages.
const UPRIGHT: [Tilt; 2] = [Tilt::NONE; 2];

/// The other's page, mirrored or not, before any turn.
fn looked(mirrored: bool) -> Orientation {
    match mirrored {
        true => Orientation::UPRIGHT.mirror(),
        false => Orientation::UPRIGHT,
    }
}

/// One of the two files of points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Which {
    Own,
    Other,
}

impl Which {
    /// What the two have is told in pairs, the own one first.
    pub(crate) fn of<T>(self, [own, other]: [T; 2]) -> T {
        match self {
            Which::Own => own,
            Which::Other => other,
        }
    }

    /// The pair with this one's replaced.
    fn put<T>(self, [own, other]: [T; 2], to: T) -> [T; 2] {
        match self {
            Which::Own => [to, other],
            Which::Other => [own, to],
        }
    }
}

/// The two files of points as they are shown now.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Now {
    pub tilts: [Tilt; 2],
    /// Whether each can be shown at another angle.
    pub turns: [bool; 2],
    /// Which of the two is the second file, who takes the angle.
    pub second: Which,
}

/// The whole points of two files.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Points<K> {
    pub files: [K; 2],
    /// The pages they were clicked on.
    pub pages: [usize; 2],
    pub a: [Point; 2],
    pub b: Option<[Point; 2]>,
    /// How the first file stands to the second by them, and the tilts of the two it is made for.
    pub stand: Stand,
    pub tilts: [Tilt; 2],
    /// The same before the first point, and the marks of a hand of the two then (10, 17).
    pub before: Stand,
    pub tilts_before: [Tilt; 2],
    pub hands: [bool; 2],
    /// The place holds by A alone: B contradicts a turn or a mirror set by hand (19).
    by_a: bool,
    /// The mirror set by hand with both points there.
    mirror: Option<bool>,
    /// The angle between the two came from these points, and not from a person or with the files.
    gave: bool,
    /// What [`Points::gave`] was before the mirror by hand turned the picture over the line from A to B:
    /// a second press brings that back.
    turned_over: Option<bool>,
    /// The file that was to take the angle cannot be turned: what is left over is told.
    leaves: bool,
}

impl<K: Copy + Eq> Points<K> {
    /// The first point of two files that stand as `link` says; [`Points::reckon`] gives the stand.
    pub(crate) fn first(
        files: [K; 2],
        pages: [usize; 2],
        a: [Point; 2],
        link: &Stand,
        tilts: [Tilt; 2],
    ) -> Self {
        Points {
            files,
            pages,
            a,
            b: None,
            stand: *link,
            tilts,
            before: *link,
            tilts_before: tilts,
            hands: [false; 2],
            by_a: false,
            mirror: None,
            gave: false,
            turned_over: None,
            leaves: false,
        }
    }

    /// The same as the other file has them.
    pub(crate) fn turned_about(&self) -> Self {
        let swap = |[own, other]: [Point; 2]| [other, own];
        let [own, other] = self.files;
        Points {
            files: [other, own],
            pages: [self.pages[1], self.pages[0]],
            a: swap(self.a),
            b: self.b.map(swap),
            stand: self.stand.inverse(),
            tilts: [self.tilts[1], self.tilts[0]],
            before: self.before.inverse(),
            tilts_before: [self.tilts_before[1], self.tilts_before[0]],
            hands: [self.hands[1], self.hands[0]],
            ..*self
        }
    }

    /// How the two stood before the first point, and the tilts for it, where the file `first` of the two
    /// is shown at `tilt` now: both have turned together since.
    pub(crate) fn before_at(&self, first: Which, tilt: Tilt) -> (Stand, [Tilt; 2]) {
        let (files, was) = (self.files, self.tilts_before);
        let mut links = Links::default();
        let [own, other] = files;
        links.link(own, other, self.before);
        let swing = tilt.thousandths() - first.of(was).thousandths();
        let turned = links.turning(first.of(files), swing, &[(own, was[0]), (other, was[1])]);
        links.turn_together(&turned, None);
        let stand = links.between(own, other);
        match (stand, turned.as_slice()) {
            (Some(stand), [own, other]) if swing != 0 => (stand, [own.to, other.to]),
            _ => (self.before, was),
        }
    }

    /// By how many points the two lie on each other (16).
    pub(crate) fn count(&self) -> u8 {
        if self.b.is_some() && !self.by_a { 2 } else { 1 }
    }

    /// The stand with the other's page in `turn`, the side of the sheet as in `link`: A on A, with
    /// both points in force the middle between them on the other's.
    fn lay(&mut self, link: &Stand, size: f64, turn: Orientation, by_a: bool) {
        let middle = |a: Point, b: Point| {
            let ([ax, ay], [bx, by]) = (a.at, b.at);
            [f64::midpoint(ax, bx), f64::midpoint(ay, by)]
        };
        let [own, other] = self.a;
        let [own, other] = match self.b.filter(|_| !by_a) {
            Some([own_b, other_b]) => [middle(own, own_b), middle(other, other_b)],
            None => [own.at, other.at],
        };
        let [own, other] = [self.tilts[0].turn(own), self.tilts[1].turn(other)];
        let Laid { size, turn, shift } = about(size, turn, own, other);
        let look = turn.undone();
        self.by_a = by_a;
        self.stand = Stand {
            page: page_less(self.pages),
            turn,
            shift,
            size,
            zoom: 1.0 / size,
            // Over and back again is the side alone.
            look: if link.look.back() {
                look.turn_over().mirror()
            } else {
                look
            },
        };
    }

    /// The stand by the points as they are now, and the angle of the second file, of two files that
    /// stand as `link` and `now` say; `false`, and nothing changed,
    /// where B is out of bounds.
    pub(crate) fn reckon(&mut self, link: &Stand, now: Now) -> bool {
        let Some(b) = self.b else {
            self.tilts = now.tilts;
            self.lay(link, 1.0, seen(link), false);
            return true;
        };
        let Some(ways) = Ways::of(self.a, b) else {
            return false;
        };
        let given = (!self.gave).then_some(now.tilts);
        let mirrored = (self.mirror).unwrap_or_else(|| ways.told(seen(link).mirrored(), given));
        self.tilts = now.tilts;
        self.turned_over = None;
        self.leaves = !now.second.of(now.turns);
        if self.leaves {
            let turn = match self.mirror {
                None => Some(ways.left(mirrored, now.tilts).0),
                Some(_) => ways.borne(mirrored, now.tilts),
            };
            self.lay(link, ways.size, turn.unwrap_or(seen(link)), turn.is_none());
            return true;
        }
        let (mut turn, left) = ways.left(mirrored, now.tilts);
        if self.gave || !ways.hides(left) {
            let tilt;
            (turn, tilt) = ways.given(mirrored, now.tilts, now.second);
            self.tilts = now.second.put(now.tilts, tilt);
            self.gave = true;
        }
        self.lay(link, ways.size, turn, false);
        true
    }

    /// `step` of the first file by hand has given `link` ([`stepped`] about A) and the tilts of `now`:
    /// both points hold where they bear it, else A alone.
    pub(crate) fn step(&mut self, link: &Stand, step: Step, now: Now) {
        let turn = seen(link);
        self.tilts = now.tilts;
        let Some(ways) = self.b.and_then(|b| Ways::of(self.a, b)) else {
            self.lay(link, 1.0, turn, false);
            return;
        };
        if step == Step::Mirror {
            self.turn_over(link, &ways, now);
            return;
        }
        if let Step::Angle(..) = step {
            self.gave = false;
        }
        let (wanted, left) = ways.left(turn.mirrored(), now.tilts);
        let bears = match step {
            // What is left over in a file that cannot be turned no quarter turn changes.
            Step::Quarters(_) if self.leaves => {
                self.mirror.is_none() || ways.borne(turn.mirrored(), now.tilts).is_some()
            }
            _ => ways.hides(left),
        };
        self.turned_over = None;
        self.lay(link, ways.size, turn, wanted != turn || !bears);
    }

    /// The mirror by hand, which has given `link`. A file that can be turned is turned over the line from
    /// A to B, what was left over between the two ways with it, and a second press brings it back; no
    /// angle changes where both points hold without it. One that cannot takes the quarter turn the points
    /// want with the mirror, if they bear it.
    fn turn_over(&mut self, link: &Stand, ways: &Ways, now: Now) {
        let mirrored = seen(link).mirrored();
        self.mirror = Some(mirrored);
        self.leaves = !now.turns[0];
        if self.leaves {
            let turn = ways.borne(mirrored, now.tilts);
            self.lay(link, ways.size, turn.unwrap_or(seen(link)), turn.is_none());
            return;
        }
        let (mut turn, left) = ways.left(mirrored, now.tilts);
        if !ways.hides(left) {
            let (_, was) = ways.left(!mirrored, now.tilts);
            if self.by_a || !ways.hides(was) {
                (turn, self.tilts[0]) = ways.given(mirrored, now.tilts, Which::Own);
                (self.gave, self.turned_over) = (true, None);
            } else {
                (turn, self.tilts[0]) = ways.solved(mirrored, now.tilts, Which::Own, -was);
                (self.gave, self.turned_over) = match self.turned_over {
                    Some(gave) => (gave, None),
                    None => (true, Some(self.gave)),
                };
            }
        }
        self.lay(link, ways.size, turn, false);
    }

    /// What the points leave, as the strip tells it (6, 19); none where both hold but for the clicks'
    /// own errors, or with one. An angle is left over by a file that cannot be turned alone.
    pub(crate) fn off(&self) -> Option<Off> {
        let (a, b) = (self.a, self.b?);
        let way = |[x, y]: [f64; 2], [to_x, to_y]: [f64; 2]| (x - to_x).hypot(y - to_y);
        if self.by_a {
            let own = self.tilts[0].turn(b[0].at);
            let other = self.tilts[1].turn(b[1].at);
            return Some(Off::ByA(way(own, self.stand.laid().at(other))));
        }
        if !self.leaves {
            return None;
        }
        let (_, left) = Ways::of(a, b)?.left(self.stand.turn.mirrored(), self.tilts);
        let degrees = left.abs();
        let each = way(a[0].at, b[0].at) * (degrees.to_radians() / 2.0).sin();
        let clicks = [a, b].map(|[own, other]| own.error + other.error * self.stand.size);
        (each > clicks[0].max(clicks[1])).then_some(Off::Askew { degrees, each })
    }

    /// By how many degrees clockwise the second file's artwork is turned to the first one's, this pair
    /// told from the first: the quarter turns and the angle in one number, as it lies in the files and
    /// not as the pages are turned on the screen. An angle the other way has no sign: which way, the
    /// field tells.
    pub(crate) fn turned_by(&self) -> String {
        let [own, other] = self.tilts.map(Tilt::thousandths);
        // The tilts under the turn from the one page to the other, as one.
        let under = if self.stand.turn.mirrored() {
            other + own
        } else {
            other - own
        };
        let (more, tilt) = Tilt::apart(f64::from(-under) / 1000.0, false).unwrap_or_default();
        let told = tilt.told(self.stand.turn.undone().turns() + more, false);
        told.trim_start_matches('-').to_string()
    }

    /// What the clicks leave open of the place the points give (17), on the first page as it is shown.
    pub(crate) fn open(&self) -> Open {
        let error = |[own, other]: [Point; 2]| own.error + other.error * self.stand.size;
        let a = error(self.a);
        let [x, y] = self.tilts[0].turn(self.a[0].at);
        let alone = Open {
            pivot: [x, y],
            at: a,
            by: 0.0,
            clicks: a,
            turned: None,
        };
        let Some(b) = self.b else {
            return alone;
        };
        let both = a + error(b);
        let [b_x, b_y] = self.tilts[0].turn(b[0].at);
        let by = both / (b_x - x).hypot(b_y - y);
        if self.by_a {
            return Open { by, ..alone };
        }
        let turned = match self.off() {
            Some(Off::Askew { degrees, .. }) => Some(degrees),
            _ => None,
        };
        Open {
            pivot: [f64::midpoint(x, b_x), f64::midpoint(y, b_y)],
            at: both / 2.0,
            by: by + turned.unwrap_or(0.0).to_radians(),
            clicks: both,
            turned,
        }
    }

    /// Whether the two, shown at `tilts`, still stand as the points gave it (13).
    fn holds(&self, now: &Stand, tilts: [Tilt; 2]) -> bool {
        let Stand { page, turn, .. } = self.stand;
        let near = |now: f64, was: f64| (now - was).abs() <= ONE_PLACE;
        (page, turn, self.tilts) == (now.page, now.turn, tilts)
            && near(now.shift[0], self.stand.shift[0])
            && near(now.shift[1], self.stand.shift[1])
            && one_scale(now.size, self.stand.size, ONE_SCALE)
            && one_scale(now.zoom, self.stand.zoom, ONE_SCALE)
    }
}

/// What the clicks of the points leave open of the place they give, in points of the first page (17).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Open {
    /// The place held best.
    pub pivot: [f64; 2],
    /// How far off the second page can lie there.
    pub at: f64,
    /// By how much more for each point of the way from there.
    pub by: f64,
    /// What the clicks the place goes by can be off together.
    pub clicks: f64,
    /// The degrees by which the artwork is turned past the quarter turn, where the strip tells it: a
    /// part of `by`.
    pub turned: Option<f64>,
}

impl Open {
    /// The same told from the corner of the page shown, `corner` that of the crop box on it.
    pub(crate) fn on_page(self, corner: [f64; 2]) -> Open {
        Open {
            pivot: [self.pivot[0] + corner[0], self.pivot[1] + corner[1]],
            ..self
        }
    }
}

/// By how much two points do not lie on each other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Off {
    /// A holds alone: B is this far off, points of the first page.
    ByA(f64),
    /// The artwork is turned by `degrees` past the quarter turn: each point is off by `each`, points
    /// of the first page.
    Askew { degrees: f64, each: f64 },
}

/// The first page's number less the second's.
fn page_less([own, other]: [usize; 2]) -> i64 {
    let number = |page: usize| i64::try_from(page).unwrap_or(i64::MAX);
    number(own).saturating_sub(number(other))
}

/// A point clicked in one file and in no other yet. Its letter comes with the second click.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Half<K> {
    pub file: K,
    pub page: usize,
    pub at: Point,
    /// The last click that was to make it whole lay too near to point A.
    pub near: bool,
}

/// The points of all linked files: those of each two aligned with each other, the two aligned last
/// at the end, and one half point at most in a set of linked files.
#[derive(Clone, Debug)]
pub(crate) struct Aligned<K> {
    pairs: Vec<Points<K>>,
    halves: Vec<Half<K>>,
}

impl<K> Default for Aligned<K> {
    fn default() -> Aligned<K> {
        Aligned {
            pairs: Vec::new(),
            halves: Vec::new(),
        }
    }
}

impl<K: Copy + Eq> Aligned<K> {
    /// The points of `own` with each file it has some with, those with the one aligned last first.
    fn all(&self, own: K) -> impl Iterator<Item = Points<K>> {
        let of = self.pairs.iter().rev();
        of.filter_map(move |points| match points.files {
            [first, _] if first == own => Some(*points),
            [_, second] if second == own => Some(points.turned_about()),
            _ => None,
        })
    }

    /// The points a file shows: its own with the file it was aligned with last (2).
    pub(crate) fn shown(&self, own: K) -> Option<Points<K>> {
        self.all(own).next()
    }

    /// The points of the two, `own` the first of them.
    pub(crate) fn between(&self, own: K, other: K) -> Option<Points<K>> {
        self.all(own).find(|points| points.files[1] == other)
    }

    /// Whether `own` has points with a file that is not `but`.
    pub(crate) fn with_another(&self, own: K, but: K) -> bool {
        self.all(own).any(|points| points.files[1] != but)
    }

    /// Every file aligned with `own` by points in force, straight or by another one, and `own` the
    /// first of them (15). `tilt` tells at what angle a file is shown.
    pub(crate) fn reached(&self, own: K, links: &Links<K>, tilt: impl Fn(K) -> Tilt) -> Vec<K> {
        self.reached_by(own, links, tilt, |_| true)
    }

    /// The same by those points alone of which `by` says so.
    pub(crate) fn reached_by(
        &self,
        own: K,
        links: &Links<K>,
        tilt: impl Fn(K) -> Tilt,
        by: impl Fn(&Points<K>) -> bool,
    ) -> Vec<K> {
        let mut reached = vec![own];
        let mut at = 0;
        while let Some(own) = reached.get(at).copied() {
            for points in self.all(own).filter(&by) {
                let other = points.files[1];
                let holds = (links.between(own, other))
                    .is_some_and(|now| points.holds(&now, [tilt(own), tilt(other)]));
                if holds && !reached.contains(&other) {
                    reached.push(other);
                }
            }
            at += 1;
        }
        reached
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// The points of two files in the place of those they had: the two are aligned last.
    pub(crate) fn put(&mut self, points: Points<K>) {
        self.take(points.files);
        self.pairs.push(points);
    }

    /// The points of two files in the place of those they had, and the two are aligned no later for it.
    pub(crate) fn renew(&mut self, points: Points<K>) {
        for of in &mut self.pairs {
            if of.files == points.files {
                *of = points;
            } else if of.files == points.turned_about().files {
                *of = points.turned_about();
            }
        }
    }

    /// `files` have turned together: the points between them hold by the stand and the tilts there are
    /// now.
    pub(crate) fn turned_together(
        &mut self,
        files: &[K],
        links: &Links<K>,
        tilt: impl Fn(K) -> Tilt,
    ) {
        for points in &mut self.pairs {
            let [own, other] = points.files;
            if files.contains(&own)
                && files.contains(&other)
                && let Some(now) = links.between(own, other)
            {
                (points.stand, points.tilts) = (now, [tilt(own), tilt(other)]);
            }
        }
    }

    pub(crate) fn take(&mut self, [own, other]: [K; 2]) {
        (self.pairs).retain(|of| of.files != [own, other] && of.files != [other, own]);
    }

    /// The half point of the set of `links` in which `key` is.
    pub(crate) fn half(&self, key: K, links: &Links<K>) -> Option<Half<K>> {
        let mut halves = self.halves.iter();
        (halves.find(|half| links.between(half.file, key).is_some())).copied()
    }

    /// The half point of a set, in the place of the one it had.
    pub(crate) fn put_half(&mut self, half: Half<K>, links: &Links<K>) {
        self.take_half(half.file, links);
        self.halves.push(half);
    }

    /// The half point of the set stays one: the click lay too near to point A (6, "Bounds").
    pub(crate) fn refuse_half(&mut self, key: K, links: &Links<K>) {
        let mut halves = self.halves.iter_mut();
        if let Some(half) = halves.find(|half| links.between(half.file, key).is_some()) {
            half.near = true;
        }
    }

    pub(crate) fn take_half(&mut self, key: K, links: &Links<K>) {
        (self.halves).retain(|half| links.between(half.file, key).is_none());
    }

    /// After a change of `links` or of an angle: points of two files that no longer stand as these gave
    /// it go, and a half point of a file linked with none (13). Of two sets made one the later half
    /// stays. `tilt` as in [`Aligned::reached`].
    pub(crate) fn keep_true(&mut self, links: &Links<K>, tilt: impl Fn(K) -> Tilt) {
        self.pairs.retain(|points| {
            let [own, other] = points.files;
            (links.between(own, other))
                .is_some_and(|now| points.holds(&now, [tilt(own), tilt(other)]))
        });
        for half in std::mem::take(&mut self.halves) {
            if links.linked(half.file) {
                self.put_half(half, links);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_view_document::Tilt;

    use super::{Now, Point, Points, Step, Which, stepped};
    use crate::laid::Laid;
    use crate::link::Stand;
    use crate::view::Orientation;

    const UPRIGHT: Orientation = Orientation::UPRIGHT;
    /// Points of a millimeter.
    const MM: f64 = 72.0 / 25.4;
    /// The error of a corner caught.
    const CAUGHT: f64 = 0.02;
    const LEVEL: [Tilt; 2] = [Tilt::NONE; 2];

    fn link(turn: Orientation) -> Stand {
        Stand {
            turn,
            zoom: 0.5,
            look: turn.undone(),
            ..Stand::SAME
        }
    }

    /// The way `long` at `angle` degrees clockwise from the right.
    fn way(long: f64, angle: f64) -> [f64; 2] {
        let (down, right) = angle.to_radians().sin_cos();
        [long * right, long * down]
    }

    fn plus([x, y]: [f64; 2], [dx, dy]: [f64; 2]) -> [f64; 2] {
        [x + dx, y + dy]
    }

    /// The points of two files: B of the second `long` from A at `angle`, the page of the second
    /// turned by `turn`, `size` times as large and askew by `askew` degrees on the first.
    fn points(turn: Orientation, size: f64, askew: f64, long: f64, angle: f64) -> Points<u8> {
        clicked(turn, size, askew, long, angle, CAUGHT)
    }

    /// The same by clicks that miss by `error`.
    fn clicked(
        turn: Orientation,
        size: f64,
        askew: f64,
        long: f64,
        angle: f64,
        error: f64,
    ) -> Points<u8> {
        let [x, y] = turn.way(way(long, angle));
        let along = y.atan2(x).to_degrees() + askew;
        let ([own, other], stand) = ([[310.0, 240.0], [95.0, 410.0]], Stand::SAME);
        let point = |at| Point { at, error };
        let mut points = Points::first([1, 2], [1, 1], [own, other].map(point), &stand, LEVEL);
        points.b = Some([
            point(plus(own, way(size * long, along))),
            point(plus(other, way(long, angle))),
        ]);
        points
    }

    fn tilt(degrees: f64) -> Tilt {
        Tilt::of((degrees * 1000.0).round() as i32).expect("a tilt")
    }

    /// The two files shown at `tilts`, the second of them the later in the row; each can be turned.
    fn at(tilts: [f64; 2]) -> Now {
        Now {
            tilts: tilts.map(tilt),
            turns: [true; 2],
            second: Which::Other,
        }
    }

    /// Two files that cannot be turned.
    fn fixed() -> Now {
        Now {
            turns: [false; 2],
            ..at([0.0; 2])
        }
    }

    /// The tilts the points ask for, degrees.
    fn tilts(points: &Points<u8>) -> [f64; 2] {
        points.tilts.map(Tilt::degrees)
    }

    /// By how much A and B of the second file miss those of the first.
    fn misses(points: &Points<u8>) -> [f64; 2] {
        [Some(points.a), points.b].map(|of| {
            let [own, other] = of.expect("a whole point").map(|point| point.at);
            let (own, other) = (points.tilts[0].turn(own), points.tilts[1].turn(other));
            let [x, y] = points.stand.laid().at(other);
            (x - own[0]).hypot(y - own[1])
        })
    }

    fn near(a: f64, b: f64, by: f64) -> bool {
        (a - b).abs() <= by
    }

    /// what two points say, row by row a branch of 5, 6 and 20; of files that cannot be turned, for
    /// what the rows leave over.
    #[test]
    fn points_to_a_stand() {
        let (quarter, mirrored) = (UPRIGHT.turned(1), UPRIGHT.mirror());
        let both = mirrored.turned(1);
        let (long, size) = (300.0 * MM, 1.0);
        // What the link has, the two files, what the points take of the turn, by how much the files
        // are askew to that.
        type Row = (&'static str, Orientation, Points<u8>, Orientation, f64, f64);
        let rows: [Row; 13] = [
            (
                "as they stand",
                UPRIGHT,
                points(UPRIGHT, size, 0.0, long, 32.0),
                UPRIGHT,
                size,
                0.0,
            ),
            (
                "under the errors",
                UPRIGHT,
                points(UPRIGHT, 1.0 + 0.07 / long, 0.0, long, 32.0),
                UPRIGHT,
                size,
                0.0,
            ),
            (
                "over the errors",
                UPRIGHT,
                points(UPRIGHT, 1.0 + 0.09 / long, 0.0, long, 32.0),
                UPRIGHT,
                1.0 + 0.09 / long,
                0.0,
            ),
            (
                "125 %",
                UPRIGHT,
                points(UPRIGHT, 1.25, 0.0, long, 32.0),
                UPRIGHT,
                1.25,
                0.0,
            ),
            (
                "turned",
                UPRIGHT,
                points(quarter, size, 0.0, long, 32.0),
                quarter,
                size,
                0.0,
            ),
            (
                "0.1 degrees left",
                UPRIGHT,
                points(UPRIGHT, size, 0.1, long, 32.0),
                UPRIGHT,
                size,
                0.1,
            ),
            (
                "mirrored, told",
                UPRIGHT,
                points(mirrored, size, 0.0, long, 32.0),
                mirrored,
                size,
                0.0,
            ),
            (
                "mirrored and turned, told",
                UPRIGHT,
                points(both, size, 0.0, long, 32.0),
                both,
                size,
                0.0,
            ),
            (
                "mirrored, level",
                UPRIGHT,
                points(mirrored, size, 0.0, long, 0.0),
                UPRIGHT.turned(2),
                size,
                0.0,
            ),
            (
                "mirrored, at 45",
                UPRIGHT,
                points(mirrored, size, 0.0, long, 45.0),
                quarter,
                size,
                0.0,
            ),
            (
                "plain and askew",
                UPRIGHT,
                points(UPRIGHT, size, 26.0, long, 20.0),
                UPRIGHT,
                size,
                26.0,
            ),
            (
                "the link mirrored, the files plain",
                mirrored,
                points(UPRIGHT, size, 0.0, long, 32.0),
                UPRIGHT,
                size,
                0.0,
            ),
            (
                "the link mirrored, and the files",
                mirrored,
                points(mirrored, size, 0.0, long, 20.0),
                mirrored,
                size,
                0.0,
            ),
        ];
        for (what, turn, mut points, to, size, askew) in rows {
            assert!(points.reckon(&link(turn), fixed()), "{what}");
            let stand = points.stand;
            assert_eq!((stand.turn, stand.look), (to, to.undone()), "{what}");
            assert!(near(stand.size, size, 1e-9), "{what}: {}", stand.size);
            assert!(near(stand.size * stand.zoom, 1.0, 1e-12), "{what}");
            // A chord: half of it at each point.
            let left = size * long * (askew / 2.0).to_radians().sin();
            let under = if what == "under the errors" {
                0.04
            } else {
                1e-6
            };
            for miss in misses(&points) {
                assert!(near(miss, left, under), "{what}: {miss} for {left}");
            }
            assert_eq!(points.count(), 2, "{what}");
        }
        let left = long * 0.05_f64.to_radians().sin() / MM;
        assert!(near(left, 0.26, 0.005), "0.1 degrees over 300 mm: {left}");

        // One point: the shift alone, and artwork of one size at one size.
        let mut one = points(UPRIGHT, 1.25, 0.0, long, 32.0);
        one.b = None;
        assert!(one.reckon(&link(both), fixed()));
        let Stand {
            turn, size, zoom, ..
        } = one.stand;
        assert_eq!((turn, size, zoom, one.count()), (both, 1.0, 1.0, 1));
        let [x, y] = one.stand.laid().at(one.a[1].at);
        assert!(near(x, one.a[0].at[0], 1e-9) && near(y, one.a[0].at[1], 1e-9));
    }


    #[test]
    fn a_second_point_out_of_bounds_is_none() {
        // Ten times the errors of the two clicks.
        let least = 10.0 * 2.0 * CAUGHT;
        let rows = [
            (points(UPRIGHT, 2.0, 0.0, least - 0.001, 10.0), false),
            (points(UPRIGHT, 2.0, 0.0, least + 0.001, 10.0), true),
            (points(UPRIGHT, 0.5, 0.0, 2.0 * least - 0.002, 10.0), false),
            (points(UPRIGHT, 0.5, 0.0, 2.0 * least + 0.002, 10.0), true),
            (points(UPRIGHT, 21.0, 0.0, 30.0, 10.0), false),
            (points(UPRIGHT, 1.0 / 21.0, 0.0, 300.0, 10.0), false),
            (points(UPRIGHT, 19.9, 0.0, 30.0, 10.0), true),
        ];
        for (row, (mut points, set)) in rows.into_iter().enumerate() {
            let was = points.stand;
            assert_eq!(
                points.reckon(&link(UPRIGHT), at([0.0; 2])),
                set,
                "row {row}"
            );
            assert!(set || points.stand == was, "row {row}");
        }
    }

    /// The first file after `step` about A, of two that stand on the screen as `link` says and can turn or
    /// not as `now` says.
    fn step(points: &mut Points<u8>, step: Step, now: Now) -> Stand {
        let looks = [points.stand.look, UPRIGHT];
        let [own, other] = points.tilts;
        let stand = stepped(&points.stand, looks, own, step, points.a[0].at, false);
        let tilts = [step.tilt(own), other];
        points.step(&stand, step, Now { tilts, ..now });
        stand
    }

    /// The same of the other file.
    fn step_other(points: &mut Points<u8>, by: Step, now: Now) {
        let mut other = points.turned_about();
        step(&mut other, by, now);
        *points = other.turned_about();
    }

    /// Both points lie, and hold.
    fn lie(what: &str, points: &Points<u8>, under: f64) {
        let misses = misses(points);
        assert!(
            misses.iter().all(|miss| *miss < under),
            "{what}: {misses:?}"
        );
        assert!(points.count() == 2 && points.off().is_none(), "{what}");
    }


    #[test]
    fn points_to_an_angle() {
        let mirrored = UPRIGHT.mirror();
        let (long, size) = (300.0 * MM, 1.0);
        // By a thousandth of a degree the two ends of AB are this far from their places.
        let under = long * 0.001_f64.to_radians();
        // What the link has, the artwork of the two, the tilts before, the turn of the stand and the
        // second's tilt by the points.
        let rows = [
            ("askew", UPRIGHT, (UPRIGHT, -0.3), [0.0, 0.0], UPRIGHT, -0.3),
            (
                "the first at 5",
                UPRIGHT,
                (UPRIGHT, -0.3),
                [5.0, 0.0],
                UPRIGHT,
                4.7,
            ),
            (
                "mirrored, the first at 5",
                mirrored,
                (mirrored, -0.3),
                [5.0, 0.0],
                mirrored,
                -4.7,
            ),
            (
                "out of the range",
                UPRIGHT,
                (UPRIGHT, 40.0),
                [30.0, 0.0],
                UPRIGHT.turned(1),
                -20.0,
            ),
        ];
        for (what, turn, (artwork, askew), before, to, second) in rows {
            let mut points = points(artwork, size, askew, long, 32.0);
            let mut link = link(turn);
            let mut now = at(before);
            for _ in 0..2 {
                assert!(points.reckon(&link, now), "{what}");
                let [first, tilt] = tilts(&points);
                assert!(
                    first == before[0] && near(tilt, second, 1e-9),
                    "{what}: {tilt}"
                );
                assert_eq!(points.stand.turn, to, "{what}");
                lie(what, &points, under);
                // Once more by what there is now.
                (link, now) = (points.stand, at([first, tilt]));
            }
        }

        // The file under the hand is the second one: it takes the angle still.
        let mut points = points(UPRIGHT, size, -0.3, long, 32.0);
        let now = Now {
            second: Which::Own,
            ..at([0.0, 5.0])
        };
        assert!(points.reckon(&link(UPRIGHT), now));
        assert_eq!(tilts(&points), [5.3, 5.0]);
        lie("the second under the hand", &points, under);
    }

    /// what the clicks leave open is no angle, one given by a person in it stays, and one the points
    /// gave goes with them.
    #[test]
    fn an_angle_within_the_clicks() {
        let long = 300.0 * MM;
        // Half a degree, by four clicks.
        let error = long * 0.5_f64.to_radians() / 4.0;
        let free = |askew: f64| clicked(UPRIGHT, 1.0, askew, long, 32.0, error);

        let mut alike = free(-0.3);
        assert!(alike.reckon(&link(UPRIGHT), at([5.0, 0.0])));
        assert_eq!(tilts(&alike), [5.0, 5.0]);

        let mut given = free(-0.3);
        assert!(given.reckon(&link(UPRIGHT), at([0.0, -0.3])));
        assert_eq!(tilts(&given), [0.0, -0.3]);
        for _ in 0..2 {
            step_other(&mut given, Step::Mirror, at([0.0; 2]));
            assert_eq!(given.count(), 2);
        }
        assert_eq!(tilts(&given), [0.0, -0.3]);

        let mut moved = free(-1.0);
        assert!(moved.reckon(&link(UPRIGHT), at([0.0; 2])));
        assert_eq!(tilts(&moved), [0.0, -1.0]);
        moved.b = free(-1.3).b;
        let link = moved.stand;
        assert!(moved.reckon(&link, at([0.0, -1.0])));
        assert_eq!(tilts(&moved), [0.0, -1.3]);
    }

    /// artwork askew by 12 degrees that the points alone take for mirrored.
    #[test]
    fn askew_and_taken_for_mirrored() {
        let long = 300.0 * MM;
        let under = long * 0.001_f64.to_radians();
        // AB at 39 degrees in the first.
        let mut points = points(UPRIGHT, 1.0, -12.0, long, 51.0);
        let clicked = points;
        assert!(points.reckon(&link(UPRIGHT), at([0.0; 2])));
        assert!(points.stand.turn.mirrored());
        step_other(&mut points, Step::Mirror, at([0.0; 2]));
        let plain = |what: &str, points: &Points<u8>, second: f64| {
            let [first, tilt] = tilts(points);
            assert!(first == 0.0 && near(tilt, second, 1e-9), "{what}: {tilt}");
            assert!(!points.stand.turn.mirrored(), "{what}");
            lie(what, points, under);
        };
        plain("by hand", &points, -12.0);

        // B of the second three degrees on.
        let [own, other] = points.b.expect("both points");
        let on = plus(points.a[1].at, way(long, 54.0));
        points.b = Some([own, Point { at: on, ..other }]);
        let (stand, now) = (points.stand, tilts(&points));
        assert!(points.reckon(&stand, at(now)));
        plain("B moved", &points, -15.0);

        // Turned so by hand first, the link's reading is the near one.
        let mut points = clicked;
        assert!(points.reckon(&link(UPRIGHT), at([0.0, -12.2])));
        plain("by hand before", &points, -12.0);
    }

    /// a mirror and a turn by hand with both points there; the mirror of a file that cannot be
    /// turned.
    #[test]
    fn what_was_done_last_holds() {
        let long = 200.0 * MM;
        let aligned = |angle: f64| {
            let mut points = points(UPRIGHT, 1.0, 0.0, long, angle);
            assert!(points.reckon(&link(UPRIGHT), at([0.0; 2])));
            points
        };

        // Level they bear the mirror: the file had come upside down, and now does not.
        let mut level = aligned(0.0);
        step(&mut level, Step::Mirror, fixed());
        assert_eq!(level.stand.turn, UPRIGHT.mirror().turned(2));
        assert!(misses(&level).iter().all(|miss| *miss < 1e-6));
        assert_eq!(level.count(), 2);

        // B moved to where they do not: the mirror stays, by A alone.
        let sloped = aligned(30.0);
        let (b, stood) = (sloped.b, level.stand.turn);
        level.b = b;
        let link = level.stand;
        assert!(level.reckon(&link, fixed()));
        assert_eq!((level.stand.turn, level.count()), (stood, 1));
        assert!(misses(&level)[0] < 1e-9);

        // At 30 degrees the picture is mirrored on the screen, and B is off by the chord.
        let mut mirrored = sloped;
        let now = step(&mut mirrored, Step::Mirror, fixed());
        assert_eq!(mirrored.stand.turn, now.turn);
        let [a, off] = misses(&mirrored);
        assert!(a < 1e-9 && near(off / MM, 346.0, 0.5), "{}", off / MM);
        assert_eq!(mirrored.count(), 1);

        // A turn contradicts B, and turned back both hold.
        let mut turned = sloped;
        step(&mut turned, Step::Quarters(1), at([0.0; 2]));
        assert_eq!((turned.stand.turn, turned.count()), (UPRIGHT.turned(3), 1));
        assert!(misses(&turned)[0] < 1e-9);
        step(&mut turned, Step::Quarters(-1), at([0.0; 2]));
        assert_eq!((turned.stand.turn, turned.count()), (UPRIGHT, 2));
    }

    /// the step is on the way the file itself stands, whichever way the other does, and the
    /// pivot keeps its place.
    #[test]
    fn a_step_is_the_files_own() {
        let side = UPRIGHT.turned(1);
        for (own, other, step) in [
            (UPRIGHT, side, Step::Mirror),
            (side, UPRIGHT.mirror(), Step::Quarters(1)),
        ] {
            let look = other.undone().after(own);
            let stand = Stand {
                turn: look.undone().of_front(),
                shift: [30.0, -12.0],
                size: 1.25,
                look,
                ..Stand::SAME
            };
            let pivot = [110.0, 70.0];
            let now = stepped(&stand, [own, other], Tilt::NONE, step, pivot, false);
            let to = match step {
                Step::Mirror => own.mirror(),
                Step::Quarters(quarters) => own.turned(quarters),
                Step::Angle(turns, _) => own.at(turns),
            };
            assert_eq!(other.after(now.look), to, "{step:?}");
            // The picture of the other file on the screen does not move about the pivot: what lay
            // beside it on the own page is the same step away.
            let seen = |laid: Laid, by: Orientation, at: [f64; 2]| {
                let [x, y] = laid.at(at);
                by.way([x - pivot[0], y - pivot[1]])
            };
            for at in [[0.0, 0.0], [90.0, 20.0]] {
                let (was, is) = (seen(stand.laid(), own, at), seen(now.laid(), to, at));
                assert!(near(was[0], is[0], 1e-9) && near(was[1], is[1], 1e-9));
            }
        }
    }
}
