//! What looks like a linear code, read or not. The trap is a
//! table of nutrition facts, whose rules are as many as a code's bars and as even.

use crate::bits::Stretch;
use crate::find::SURE;

/// The longest run inside a code, in millimeters: four modules of a Code 128 of 1.016 mm, GS1's
/// largest, and a little for what the press and the pixels add. What
/// is read around a place is wider ([`crate::AROUND`]): else the light beside a code is a run
/// inside it, and the edge of what is read cuts the code.
pub(crate) const RUN: f64 = 4.2;
/// The longest run inside a retail code, in millimeters, four modules of 0.660 mm: a line with a
/// longer one is a code's only where it is [`even`], else it is cut there. Condensed letters 6 mm
/// high and more have their strokes that far apart, each at a distance of its own.
const LONG: f64 = 2.7;
/// The widest space between two halves of one place, in millimeters ([`Places::finish`]): two codes
/// stand farther apart.
const BESIDE: f64 = 2.7;
/// The least edges on a line.
pub(crate) const EDGES: usize = 26;
/// The least edges of a piece of a code that the edge of the area cuts.
///
pub(crate) const PIECE: usize = 18;
/// The least mean of the narrow bar and the narrow space, in millimeters; at a second look, whose
/// pixels are finer, [`SURE`] pixels are enough where the line is [`even`].
const THIN: f64 = 0.12;
/// The least part of the runs of a line under [`THIN`], or with one over [`LONG`], that are one
/// narrow run or two to four, and how far each may lie from them, in narrow runs: a code's are, but
/// for its damage; the lines of a fine screen, whose dots grow along it, are of every width between.
const EVEN: f64 = 0.85;
const NARROW: std::ops::RangeInclusive<f64> = 0.7..=1.3;
const WIDE: std::ops::RangeInclusive<f64> = 1.7..=4.3;

/// The least part of the distances between like edges, from each to the next, that are one in a
/// screen, each within [`ONE`] of their median: a dot begins at every period, however its dots grow.
/// Of a sound code four in five are at most, in an ITF of the pairs `30`.
///
const PITCH: f64 = 0.85;
const ONE: f64 = 0.15;
/// The least median, in pixels, at which that is asked: [`ONE`] of it is a pixel, and below that
/// three and four modules of a thin code are one distance.
const COARSE: f64 = 6.8;

/// How far apart the same edge may stand on two neighboring lines, in millimeters: a pixel of 300
/// ppi. The same length at every ppi, so that a second look at 1200 finds a code a few degrees
/// aslant as well as the first.
const NEAR: f64 = 0.085;

/// A part of a line that looks like one across a linear code.
#[derive(Clone)]
pub struct Line {
    /// Whether its first run is dark.
    dark: bool,
    edges: Vec<i32>,
}

impl Line {
    /// Its first and last edge, and how many edges it has.
    pub fn ends(&self) -> ([i32; 2], usize) {
        let first = self.edges.first().copied().unwrap_or(0);
        let last = self.edges.last().copied().unwrap_or(first);
        ([first, last], self.edges.len())
    }
}

/// The parts of a stretch with at least `least` edges that look like a line across a code.
pub fn lines(stretch: &Stretch, mm: f64, least: usize) -> Vec<Line> {
    let mut out = Vec::new();
    let mut from = 0;
    let runs = stretch.edges.len().saturating_sub(1);
    for run in 0..=runs {
        if run < runs && width(&stretch.edges, run) <= RUN * mm {
            continue;
        }
        // The runs `from..run` are short, their edges `from..=run`.
        split(stretch, [from, run], mm, least, &mut out);
        from = run + 1;
    }
    out
}

/// Puts in the runs `from..to` if they look like a line across a code. Where only the widest run
/// speaks against it, the light margin or the gap before an add-on, or is [`LONG`], the parts beside
/// it are asked by themselves.
fn split(stretch: &Stretch, [from, to]: [usize; 2], mm: f64, least: usize, out: &mut Vec<Line>) {
    let Some(edges) = stretch.edges.get(from..=to) else {
        return;
    };
    if edges.len() < least {
        return;
    }
    let widest = (from..to).max_by_key(|run| width(&stretch.edges, *run) as u32);
    let long = widest.is_some_and(|run| width(&stretch.edges, run) > LONG * mm);
    match alike(edges, mm) {
        Alike::Yes if !long || even(edges, runs(edges).map(|(narrow, _)| narrow)) => {
            out.push(Line {
                dark: stretch.dark ^ (from % 2 == 1),
                edges: edges.to_vec(),
            });
        }
        Alike::No if !long => {}
        _ => {
            if let Some(widest) = widest {
                split(stretch, [from, widest], mm, least, out);
                split(stretch, [widest + 1, to], mm, least, out);
            }
        }
    }
}

fn width(edges: &[i32], run: usize) -> f64 {
    match (edges.get(run), edges.get(run + 1)) {
        (Some(from), Some(to)) => f64::from(to - from),
        _ => 0.0,
    }
}

enum Alike {
    Yes,
    No,
    /// All rules hold but the last: the widest runs are too wide for a code of such narrow ones.
    TooWide,
}

/// The four rules on the narrow and the wide runs of both colors, and the one on their pitch.
fn alike(edges: &[i32], mm: f64) -> Alike {
    let runs = runs(edges);
    let [(narrow, wide), (other, broad)] = runs;
    let mean = (narrow + other) / 2.0;
    let thin = THIN * mm;
    let code = mean >= thin.min(SURE)
        && (mean >= thin || even(edges, [narrow, other]))
        && narrow <= 3.0 * other + 1.0
        && other <= 3.0 * narrow + 1.0
        && uneven(runs)
        // Below that a pixel makes a run wide or narrow.
        && (mean < 2.0 * SURE || both(edges, [narrow, other]))
        && !one_pitch(edges);
    match code {
        false => Alike::No,
        true if (wide + broad) / 2.0 > 4.5 * mean + 1.0 => Alike::TooWide,
        true => Alike::Yes,
    }
}

/// The narrow run and the widest one of each color, from the first run and from the second. The
/// narrow one is the mean of the runs within a pixel of the tenth percentile: at two pixels a
/// module the percentile alone is the least that rounding makes of it. At least three edges.
fn runs(edges: &[i32]) -> [(f64, f64); 2] {
    [0, 1].map(|first| {
        let mut widths: Vec<f64> = (first..edges.len() - 1)
            .step_by(2)
            .map(|run| width(edges, run))
            .collect();
        let tenth = widths.len() / 10;
        let (_, least, _) = widths.select_nth_unstable_by(tenth, f64::total_cmp);
        let least = *least;
        let near = || widths.iter().filter(|width| **width <= least + 1.0);
        let narrow = near().sum::<f64>() / near().count() as f64;
        (narrow, widths.iter().copied().fold(0.0, f64::max))
    })
}

/// Whether the runs of a line, of its first color and of the second, are the narrow ones or whole
/// parts of them ([`EVEN`]).
fn even(edges: &[i32], narrow: [f64; 2]) -> bool {
    let runs = edges.len().saturating_sub(1);
    let of = |run: usize| {
        width(edges, run)
            / if run.is_multiple_of(2) {
                narrow[0]
            } else {
                narrow[1]
            }
    };
    let whole = (0..runs).map(of);
    let whole = whole.filter(|run| NARROW.contains(run) || WIDE.contains(run));
    whole.count() as f64 >= EVEN * runs as f64
}

/// Whether a tenth of the runs of each color at least is wide: every code of bars has both widths in
/// its bars and in its spaces (a Pharmacode in its bars alone, and it is read, not told), strokes of
/// one width have not.
fn both(edges: &[i32], narrow: [f64; 2]) -> bool {
    narrow.iter().enumerate().all(|(first, narrow)| {
        let runs = (first..edges.len().saturating_sub(1)).step_by(2);
        let widths = runs.map(|run| width(edges, run));
        let count = widths.clone().count();
        10 * widths.filter(|width| *width >= 1.7 * narrow).count() >= count
    })
}

/// Rule 3: the widest bar and the widest space together are at least three narrow runs.
fn uneven([(narrow, wide), (other, broad)]: [(f64, f64); 2]) -> bool {
    wide + broad >= 3.0 * ((narrow + other) / 2.0)
}

/// Whether the edges of a line stand at one pitch, as a screen's do ([`PITCH`]).
fn one_pitch(edges: &[i32]) -> bool {
    let like = |two: (&i32, &i32)| f64::from(two.1 - two.0);
    let mut apart: Vec<f64> = edges.iter().zip(edges.iter().skip(2)).map(like).collect();
    if apart.is_empty() {
        return false;
    }
    let middle = apart.len() / 2;
    let (_, median, _) = apart.select_nth_unstable_by(middle, f64::total_cmp);
    let median = *median;
    let one = |apart: &&f64| (**apart - median).abs() <= ONE * median;
    median >= COARSE && apart.iter().filter(one).count() as f64 > PITCH * apart.len() as f64
}

/// Whether the edges of a line are those of a comb of equal lines, which rule 3 refuses, or stand
/// at one pitch, as a screen's or equal strokes in a row: so is a zone across which such a line runs
/// (`zones.rs`). At least three edges.
pub(crate) fn comb(edges: &[i32]) -> bool {
    !uneven(runs(edges)) || one_pitch(edges)
}

/// Neighboring lines of one place.
struct Track {
    /// The line it began at, and the last.
    first: u32,
    last: u32,
    line: Line,
    from: i32,
    to: i32,
}

/// A place that looks like a linear code, in pixels along and across its lines.
pub struct Found {
    pub along: [i32; 2],
    pub lines: [u32; 2],
}

/// Puts the lines of one direction together into places.
#[derive(Default)]
pub struct Places {
    open: Vec<Track>,
    out: Vec<Found>,
}

impl Places {
    /// The lines found at `at`. A place goes on over at most `gap` pixels that do not look like
    /// it.
    pub fn add(&mut self, at: u32, gap: u32, mm: f64, lines: Vec<Line>) {
        let near = (NEAR * mm).round() as i32;
        let open = std::mem::take(&mut self.open);
        let (still, over) = open.into_iter().partition(|track| at - track.last <= gap);
        self.open = still;
        self.close(over);
        for line in lines {
            let ends = (line.edges.first().copied(), line.edges.last().copied());
            let (Some(from), Some(to)) = ends else {
                continue;
            };
            match self
                .open
                .iter_mut()
                .find(|track| same(&track.line, &line, near))
            {
                Some(track) => {
                    track.last = at;
                    track.from = track.from.min(from);
                    track.to = track.to.max(to);
                    track.line = line;
                }
                None => self.open.push(Track {
                    first: at,
                    last: at,
                    line,
                    from,
                    to,
                }),
            }
        }
    }

    fn close(&mut self, tracks: Vec<Track>) {
        self.out.extend(tracks.into_iter().map(|track| Found {
            along: [track.from, track.to],
            lines: [track.first, track.last],
        }));
    }

    /// The places at least `high` pixels high, from line to line: letters of that height are
    /// none. Two side by side, no farther than [`BESIDE`], are one: where a
    /// thin space is lost, the rules above see two halves, and neither can be read alone.
    pub fn finish(mut self, high: f64, mm: f64) -> Vec<Found> {
        let open = std::mem::take(&mut self.open);
        self.close(open);
        self.out
            .retain(|found| f64::from(found.lines[1] - found.lines[0]) >= high);
        self.out.sort_by_key(|found| found.along[0]);
        let mut out: Vec<Found> = Vec::new();
        for found in self.out {
            let beside = |other: &&mut Found| {
                let first = other.lines[0].max(found.lines[0]);
                let last = other.lines[1].min(found.lines[1]);
                let [one, two] =
                    [other.lines, found.lines].map(|[first, last]| f64::from(last - first));
                f64::from(found.along[0] - other.along[1]) <= BESIDE * mm
                    && f64::from(last.saturating_sub(first)) >= 0.8 * one.max(two)
            };
            match out.iter_mut().find(beside) {
                Some(other) => {
                    other.along[1] = other.along[1].max(found.along[1]);
                    other.lines[0] = other.lines[0].min(found.lines[0]);
                    other.lines[1] = other.lines[1].max(found.lines[1]);
                }
                None => out.push(found),
            }
        }
        out
    }
}

/// Whether nine of ten edges of both lines stand within [`NEAR`] of one of the other that goes the
/// same way, from light to dark or back: the edges of a fine screen stand so close that any two
/// lines of it would agree otherwise.
fn same(one: &Line, other: &Line, near: i32) -> bool {
    let mut pairs = 0;
    for dark in [false, true] {
        let like = |line: &Line| usize::from(line.dark != dark);
        let mut first = one.edges.iter().skip(like(one)).step_by(2).peekable();
        let mut second = other.edges.iter().skip(like(other)).step_by(2).peekable();
        while let (Some(a), Some(b)) = (first.peek(), second.peek()) {
            match **a - **b {
                off if off.abs() <= near => {
                    pairs += 1;
                    first.next();
                    second.next();
                }
                off if off < 0 => _ = first.next(),
                _ => _ = second.next(),
            }
        }
    }
    10 * pairs >= 9 * one.edges.len().max(other.edges.len())
}
