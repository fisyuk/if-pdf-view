//! The raster a window's pictures stand on. The **sheet** is
//! the page's raster at one ppi as the engine draws it: its tiles, its calls, the cache and the
//! disk are the sheet's. The **field** is the pictures': the sheet itself, or with Simulate
//! Seamless Print three frames by three, the page's own in the middle, where every pixel asks the
//! repeat which pixel of the sheet it shows. No copy is ever laid beside another, so no zoom can
//! show a line between them. On an axis that does not repeat the field is the frame once.
//!
//! A pixel the frame's edge cuts mixes what lies inside and outside; in its place stands the
//! nearest one wholly inside. So a solid over the frame has no light seam at any ppi and
//! smoothing, and nothing outside the frame is seen. The copies stand a step apart: the
//! frame's side, or less where Overhang moves them closer or By ink's step sets it; a
//! place in an overlap also reads the copy before, whose frame still holds it ([`Field::lent`]).
//! With a staggered cut the die decides instead: a place reads the home ⌊u − m · S⌋ of its
//! own copy or of a lender, with no edge rule of the frame, and the lenders reach past each step
//! cell's edge as far as the cut.

use std::sync::Arc;

use crate::cut::{Cut, CutPlace};
use crate::tiles::{center_out, tile_cells};
use crate::{Region, TILE_SIDE};




const WHOLE: f64 = 1e-6;

/// What the window repeats, in the view's points: the frame's
/// left, top, right and bottom from the page's top left, y down; the step from one copy to the
/// next on each axis; which axes repeat, columns first;
/// the staggered cut or an ink's shape; the color the layout's faults are marked
/// in, `None` while they are hidden. The one lattice every place that knows where a
/// copy stands takes it from.
#[derive(Clone, Debug, PartialEq)]
pub struct Repeat {
    pub frame: [f64; 4],
    pub step: [f64; 2],
    pub repeats: [bool; 2],
    pub cut: Option<Arc<Cut>>,
    pub faults: Option<[u8; 3]>,
    /// The page stands on the raster's bottom row, as the engine draws it; a page of a format's file
    /// stands on the top one.
    pub bottom: bool,
}

impl Repeat {
    /// How far the page's top stands below the raster's top, pixels: `rows` the raster's, `height`
    /// the page's in points, `per` pixels a point. The raster's height is rounded at every ppi, so a
    /// page on its bottom row stands off its top by up to half a row, up or down.
    pub fn down(&self, rows: u32, height: f64, per: f64) -> f64 {
        if self.bottom {
            f64::from(rows) - height * per
        } else {
            0.0
        }
    }

    /// The copy a point of the view lies in on each axis: ⌊(v − low) / step⌋; 0 across an axis that
    /// does not repeat.
    pub fn copy_of(&self, at: [f64; 2]) -> [i64; 2] {
        let one = |v: f64, low: f64, step: f64, repeats: bool| {
            if repeats && step.is_finite() && step > 0.0 {
                ((v - low) / step).floor() as i64
            } else {
                0
            }
        };
        let ([left, top, ..], [x, y], [across, down]) = (self.frame, self.step, self.repeats);
        [one(at[0], left, x, across), one(at[1], top, y, down)]
    }

    /// Whether the copies lie over each other by more than a rounded side: with no cut, whose
    /// outlines tell the layout's faults, those are then told by the plates ([`crate::faults`]).
    pub fn overlaps(&self) -> bool {
        let ([left, top, right, bottom], [x, y]) = (self.frame, self.step);
        let [across, down] = self.repeats;
        let over = |side: f64, step: f64| side - step > WHOLE;
        self.cut.is_none() && ((across && over(right - left, x)) || (down && over(bottom - top, y)))
    }

    /// The offsets of the copies the stage shows: −step, 0, step on an axis that repeats, 0 on one
    /// that does not; across, then down.
    pub fn offsets(&self) -> Vec<[f64; 2]> {
        let steps = |step: f64, repeats: bool| {
            if repeats {
                vec![-step, 0.0, step]
            } else {
                vec![0.0]
            }
        };
        let ([x, y], [across, down]) = (self.step, self.repeats);
        let downs = steps(y, down);
        let pairs = steps(x, across).into_iter();
        pairs
            .flat_map(|dx| downs.iter().map(move |dy| [dx, *dy]))
            .collect()
    }

    /// The step on each axis that repeats, 0 on one that does not.
    fn by(&self) -> [f64; 2] {
        let ([x, y], [across, down]) = (self.step, self.repeats);
        [if across { x } else { 0.0 }, if down { y } else { 0.0 }]
    }

    /// The own frame and a step past each of its edges on an axis that repeats.
    pub fn stage(&self) -> [f64; 4] {
        let [left, top, right, bottom] = self.frame;
        let [x, y] = self.by();
        [left - x, top - y, right + x, bottom + y]
    }

    /// What one copy covers about its own place: the frame, or the cut's box cut to its step cell
    /// (the frame from its low edges, a step long) grown by a step each way, and to the frame
    /// across an axis that does not repeat.
    pub fn span(&self) -> [f64; 4] {
        let Some(cut) = &self.cut else {
            return self.frame;
        };
        let [l, t, r, b] = cut.bounds();
        let reach = |low: f64, high: f64, step: f64, repeats: bool| {
            if repeats {
                (low - step, low + 2.0 * step)
            } else {
                (low, high)
            }
        };
        let ([left, top, right, bottom], [x, y]) = (self.frame, self.step);
        let [across, down] = self.repeats;
        let ((x0, x1), (y0, y1)) = (reach(left, right, x, across), reach(top, bottom, y, down));
        [l.max(x0), t.max(y0), r.min(x1), b.min(y1)]
    }

    /// The seam lines' places, upright then level: the own frame's edges and, where the copies
    /// overlap, its neighbors' edges within it; none across an axis that does not repeat.
    pub fn seams(&self) -> [Vec<f64>; 2] {
        let one = |low: f64, high: f64, step: f64, repeats: bool| {
            if !repeats {
                Vec::new()
            } else if step < high - low {
                vec![low, high - step, low + step, high]
            } else {
                vec![low, high]
            }
        };
        let ([left, top, right, bottom], [x, y]) = (self.frame, self.step);
        let [across, down] = self.repeats;
        [one(left, right, x, across), one(top, bottom, y, down)]
    }
}

/// The raster of the pictures, and where it stands on the page's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// The sides of the page raster (`Render::raster`).
    pub sheet: (u32, u32),
    /// The field's own sides; the sheet's without a repeat.
    pub raster: (u32, u32),
    /// Where the field's top left pixel stands on the sheet's grid: `[0, 0]` without a repeat.
    pub corner: [i64; 2],
    /// The frame's left, top, right and bottom in pixels of the sheet, not rounded but for an edge
    /// within [`WHOLE`] of a whole pixel.
    frame: Option<[f64; 4]>,
    /// Which axes repeat; on the other the field is the frame once.
    repeats: [bool; 2],
    /// The step on each axis, pixels of the sheet; the frame's side across one that does not
    /// repeat.
    step: [f64; 2],
    /// How far a copy reaches past its step cell's low and high edge on each axis, pixels of the
    /// sheet, at most a step: 0 and the side less the step, or the cut's reach past each; 0 where
    /// none.
    reach: [[f64; 2]; 2],
    /// The cut's id and where it stands on the sheet.
    cut: Option<(u64, CutPlace)>,
}

/// An axis of a field: the sheet's side, the field's corner and side, the frame's low and high
/// edge, whether it repeats, the step, how far a copy reaches past each edge of its step cell and
/// whether a cut decides, all in pixels of the sheet.
struct Axis {
    size: u32,
    corner: i64,
    raster: u32,
    frame: Option<[f64; 2]>,
    repeats: bool,
    step: f64,
    reach: [f64; 2],
    cut: bool,
}

/// The pixels of a sheet's side of `size` wholly inside the frame's edges `low` and `high`, the first
/// and the last; where there is none, those of the sheet.
fn inside(low: f64, high: f64, size: u32) -> (i64, i64) {
    let last = i64::from(size) - 1;
    match (
        (low.ceil() as i64).max(0),
        (high.floor() as i64 - 1).min(last),
    ) {
        (first, most) if first <= most => (first, most),
        _ => (0, last.max(0)),
    }
}

/// `len` pixels of the field from `at` on, read from the sheet's from `from` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub at: i64,
    pub len: u32,
    pub from: u32,
}

impl Field {
    /// The sheet alone.
    pub fn page(sheet: (u32, u32)) -> Field {
        Field {
            sheet,
            raster: sheet,
            corner: [0, 0],
            frame: None,
            repeats: [false; 2],
            step: [0.0; 2],
            reach: [[0.0; 2]; 2],
            cut: None,
        }
    }

    /// The frame and a step past each edge, or the frame once across an axis that does not repeat.
    /// `page`: its sides; `repeat`: in the view's points. The rows count from where the page's top
    /// stands on the raster ([`Repeat::down`]). An edge within 1e-6 px of a whole pixel is taken as
    /// on it, the step's ends too, and a step within it of the side is the side. A copy reaches past
    /// its step cell's high edge by the side less the step; with a cut, past each edge as far as the
    /// cut's box does, at most a step. `None`: a side or a step that is not finite or not over 0.
    pub fn repeat(sheet: (u32, u32), page: [f64; 2], repeat: &Repeat, ppi: u32) -> Option<Field> {
        let per = f64::from(ppi) / 72.0;
        let page_top = repeat.down(sheet.1, page[1], per);
        let row = |y: f64| y * per + page_top;
        let whole = |at: f64| {
            let near = at.round();
            if (at - near).abs() <= WHOLE { near } else { at }
        };
        let [left, top, right, bottom] = repeat.frame;
        let frame = [left * per, row(top), right * per, row(bottom)].map(whole);
        let ([x_step, y_step], [across, down]) = (repeat.step, repeat.repeats);
        let step = |low: f64, high: f64, step: f64, repeats: bool| {
            if !repeats {
                return Some(high - low);
            }
            let end = low + step * per;
            let end = if (end - high).abs() <= WHOLE {
                high
            } else {
                whole(end)
            };
            let step = end - low;
            (step.is_finite() && step > 0.0).then_some(step)
        };
        let [x_step, y_step] = [
            step(frame[0], frame[2], x_step, across)?,
            step(frame[1], frame[3], y_step, down)?,
        ];
        let side = |from: f64, to: f64, step: f64, repeats: bool| {
            let length = to - from;
            let reach = if repeats { step } else { 0.0 };
            let first = (from - reach).floor();
            let sides = (to + reach).ceil() - first;
            let fits = length > 0.0 && first.is_finite() && sides <= f64::from(u32::MAX);
            fits.then_some((first as i64, sides as u32))
        };
        let (x, width) = side(frame[0], frame[2], x_step, across)?;
        let (y, height) = side(frame[1], frame[3], y_step, down)?;
        // How far a copy reaches past its step cell's edges, at most a step.
        let past = |amount: f64, step: f64, repeats: bool| {
            let lends = repeats && amount.is_finite() && amount > 0.0;
            if lends { amount.min(step) } else { 0.0 }
        };
        let mut reach = [
            [0.0, past(frame[2] - frame[0] - x_step, x_step, across)],
            [0.0, past(frame[3] - frame[1] - y_step, y_step, down)],
        ];
        let mut cut = None;
        if let Some(die) = &repeat.cut {
            let place = CutPlace {
                per,
                down: page_top,
            };
            let [l, t, r, b] = die.bounds();
            let ([l, r], [t, b]) = ([l * per, r * per], [t, b].map(|v| v * per + place.down));
            reach = [
                [
                    past(frame[0] - l, x_step, across),
                    past(r - (frame[0] + x_step), x_step, across),
                ],
                [
                    past(frame[1] - t, y_step, down),
                    past(b - (frame[1] + y_step), y_step, down),
                ],
            ];
            cut = Some((die.id(), place));
        }
        Some(Field {
            sheet,
            raster: (width, height),
            corner: [x, y],
            frame: Some(frame),
            repeats: repeat.repeats,
            step: [x_step, y_step],
            reach,
            cut,
        })
    }

    /// Whether the field repeats a frame of the sheet.
    pub fn repeats(&self) -> bool {
        self.frame.is_some()
    }

    /// Whether a copy reaches past its step cell on either axis, or a cut decides.
    pub fn lends(&self) -> bool {
        let reaches = self.reach.iter().flatten().any(|amount| *amount > 0.0);
        self.frame.is_some() && (self.cut.is_some() || reaches)
    }

    /// Where the staggered cut stands on the sheet, and its id; `None` without one.
    pub fn cut(&self) -> Option<(u64, CutPlace)> {
        self.cut.filter(|_| self.frame.is_some())
    }

    /// The field from edge to edge.
    pub fn whole(&self) -> Region {
        Region {
            x: 0,
            y: 0,
            width: self.raster.0,
            height: self.raster.1,
        }
    }

    /// The rectangle of the sheet the whole field reads: the sheet, or the frame's pixels and those
    /// its neighbors lend.
    pub fn shown(&self) -> Region {
        let parts = self.parts(self.whole(), 0);
        parts.first().copied().unwrap_or(self.whole())
    }

    /// An axis: columns (0) or rows (1).
    fn axis(&self, axis: usize) -> Axis {
        let first = axis == 0;
        fn pick<T>(first: bool, x: T, y: T) -> T {
            if first { x } else { y }
        }
        Axis {
            size: pick(first, self.sheet.0, self.sheet.1),
            corner: pick(first, self.corner[0], self.corner[1]),
            raster: pick(first, self.raster.0, self.raster.1),
            frame: self.frame.map(|f| pick(first, [f[0], f[2]], [f[1], f[3]])),
            repeats: pick(first, self.repeats[0], self.repeats[1]),
            step: pick(first, self.step[0], self.step[1]),
            reach: pick(first, self.reach[0], self.reach[1]),
            cut: self.cut.is_some(),
        }
    }

    /// What the columns (axis 0) or rows (1) `from..to` read; they may lie past the field's edge:
    /// the repeat goes on there, the sheet does not, nor the one frame of an axis that does not
    /// repeat.
    pub fn runs(&self, axis: usize, from: i64, to: i64) -> Vec<Run> {
        let Axis {
            size,
            corner,
            raster,
            frame,
            repeats,
            step,
            cut,
            ..
        } = self.axis(axis);
        let Some([low, high]) = frame else {
            let (at, end) = (from.max(0), to.min(i64::from(size)));
            let run = |len| Run {
                at,
                len,
                from: at as u32,
            };
            let len = u32::try_from(end - at).ok().filter(|len| *len > 0);
            return len.map(run).into_iter().collect();
        };
        let last = i64::from(size) - 1;
        let (first, most) = inside(low, high, size);
        let mut runs: Vec<Run> = Vec::new();
        let mut take = |at: i64, len: i64, from: i64| {
            if len > 0 {
                runs.push(Run {
                    at,
                    len: len as u32,
                    from: from as u32,
                });
            }
        };
        // Each pixel brought into those wholly inside, from `shift` on from `at..end`; with a cut
        // each its home, none off the sheet.
        let mut bring = |at: i64, end: i64, shift: i64| {
            if cut {
                let (at, end) = (at.max(-shift), end.min(last + 1 - shift));
                take(at, end - at, at + shift);
                return;
            }
            let inside = (first - shift).clamp(at, end);
            let outside = (most + 1 - shift).clamp(inside, end);
            for pixel in at..inside {
                take(pixel, 1, first);
            }
            take(inside, outside - inside, inside + shift);
            for pixel in outside..end {
                take(pixel, 1, most);
            }
        };
        if !repeats {
            // The frame once: each pixel its own place, nothing past the field's edge.
            let (at, end) = (from.max(0), to.min(i64::from(raster)));
            if at < end {
                bring(at, end, corner);
            }
            return runs;
        }
        let middle = |at: i64| (at + corner) as f64 + 0.5;
        let copy = |at: i64| ((middle(at) - low) / step).floor();
        let place = |at: i64, copy: f64| (middle(at) - copy * step).floor() as i64;
        let mut at = from;
        while at < to {
            let copy = copy(at);
            // Where the copy's step cell begins and the next one does. A step under two pixels goes
            // pixel by pixel: a pixel may skip several.
            let (begins, ends) = if step < 2.0 {
                (at, at + 1)
            } else {
                let edge = |copy: f64| (low + copy * step - corner as f64 - 0.5).ceil() as i64;
                (edge(copy), edge(copy + 1.0).max(at + 1))
            };
            // From the copy's beginning, not from `at`, so that a part of it reads what the whole
            // does.
            let shift = place(begins, copy) - begins;
            let end = ends.min(to);
            bring(at, end, shift);
            at = end;
        }
        runs
    }

    /// What the copy before (`side` 0: left, above) or after (1) the one a pixel of `from..to`
    /// stands in by the step lends it on `axis`: where that
    /// copy's span (the frame, or with a cut the cut's box) reaches past the step cell's edge to
    /// the pixel's middle, a middle on that copy's edge included, its home pixel ⌊u − (m ∓ 1) · S⌋, brought into that copy's frame without
    /// a cut and as it is with one, none off the sheet; none elsewhere.
    pub fn lent(&self, axis: usize, side: usize, from: i64, to: i64) -> Vec<Run> {
        let Axis {
            size,
            corner,
            frame,
            step,
            reach: [past_low, past_high],
            cut,
            ..
        } = self.axis(axis);
        // The copy before lends as far as it reaches past its step cell's high edge, the one after
        // past its low edge.
        let amount = if side == 0 { past_high } else { past_low };
        let Some([low, high]) = frame.filter(|_| amount > 0.0 && from < to) else {
            return Vec::new();
        };
        // With a cut the mask decides: a pixel more, for the home's middle may lie half a pixel
        // past the place's.
        let amount = if cut { amount + 1.0 } else { amount };
        let (inner, outer) = inside(low, high, size);
        let middle = |at: i64| (at + corner) as f64 + 0.5;
        let copy = |at: i64| ((middle(at) - low) / step).floor();
        let one = |at: i64| -> Option<u32> {
            let (u, copy) = (middle(at), copy(at));
            // The copy before holds a middle on its frame's edge too: a row or column that edge
            // halves is both copies', whatever the smoothing.
            let (within, lender) = if side == 0 {
                (u - (low + copy * step) <= amount, copy - 1.0)
            } else {
                ((low + (copy + 1.0) * step) - u < amount, copy + 1.0)
            };
            let under = (u - lender * step).floor();
            let pixel = within.then(|| {
                if cut {
                    under
                } else {
                    under.clamp(inner as f64, outer as f64)
                }
            })?;
            (pixel >= 0.0 && pixel < f64::from(size)).then_some(pixel as u32)
        };
        // The places within the amount of an edge, a pixel more each way for the rounding.
        let reach = amount.ceil() as i64 + 1;
        let mut spans: Vec<(i64, i64)> = Vec::new();
        let (first, last) = (copy(from) as i64, copy(to - 1) as i64);
        for copy in first..=last + 1 {
            let edge = low + copy as f64 * step - corner as f64 - 0.5;
            let at = edge.ceil() as i64;
            let span = if side == 0 {
                (at - 1, at + reach)
            } else {
                (at - reach, at + 1)
            };
            let span = (span.0.max(from), span.1.min(to));
            match spans.last_mut() {
                Some(last) if span.0 <= last.1 => last.1 = last.1.max(span.1),
                _ if span.0 < span.1 => spans.push(span),
                _ => {}
            }
        }
        let mut runs: Vec<Run> = Vec::new();
        for (begins, ends) in spans {
            for at in begins..ends {
                let Some(pixel) = one(at) else {
                    continue;
                };
                match runs.last_mut() {
                    Some(run)
                        if run.at + i64::from(run.len) == at && run.from + run.len == pixel =>
                    {
                        run.len += 1;
                    }
                    _ => runs.push(Run {
                        at,
                        len: 1,
                        from: pixel,
                    }),
                }
            }
        }
        runs
    }

    /// Which axes repeat, columns first.
    pub(crate) fn axes(&self) -> [bool; 2] {
        self.repeats
    }

    /// The copy a place of the field stands in by the step on `axis`, ⌊(u − L) / S⌋: the copy its
    /// own reading is of, the one before lending it being one less; 0 across an axis that does not
    /// repeat or without a repeat.
    pub(crate) fn copy_index(&self, axis: usize, at: i64) -> i64 {
        let Axis {
            corner,
            frame,
            repeats,
            step,
            ..
        } = self.axis(axis);
        match frame {
            Some([low, _]) if repeats && step > 0.0 => {
                (((at + corner) as f64 + 0.5 - low) / step).floor() as i64
            }
            _ => 0,
        }
    }

    /// What the columns (axis 0) or rows (1) `from..to` read, their own pixels and the lent ones.
    fn read(&self, axis: usize, from: i64, to: i64) -> Vec<Run> {
        let mut runs = self.runs(axis, from, to);
        runs.extend(self.lent(axis, 0, from, to));
        runs.extend(self.lent(axis, 1, from, to));
        runs
    }

    /// The stretches of the sheet an axis of `start..start + length` reads, the lent pixels
    /// included: two whose cells meet or touch are one.
    fn stretches(&self, axis: usize, start: u32, length: u32, past: u32) -> Vec<(u32, u32)> {
        let size = if axis == 0 {
            self.raster.0
        } else {
            self.raster.1
        };
        let (from, to) = (i64::from(start), i64::from(start) + i64::from(length));
        let past = i64::from(past);
        let from = if start == 0 { from - past } else { from };
        let to = if to >= i64::from(size) { to + past } else { to };
        let mut read: Vec<(u32, u32)> = (self.read(axis, from, to).iter())
            .map(|run| (run.from, run.from + run.len))
            .collect();
        read.sort_unstable();
        let mut out: Vec<(u32, u32)> = Vec::new();
        for (from, to) in read {
            match out.last_mut() {
                Some(last) if from / TILE_SIDE <= (last.1 - 1) / TILE_SIDE + 1 => {
                    last.1 = last.1.max(to);
                }
                _ => out.push((from, to)),
            }
        }
        out
    }

    /// The boxes of the sheet `region` reads: itself without a repeat, else up to three on each
    /// axis (in an overlap a copy's end, the next one's start and the lender's end), no cell of one
    /// beside a cell of another. `past`: how many pixels further it reads where it
    /// ends at the field's own edge (a shift's reach), for the repeat goes on there; without a
    /// repeat nothing does.
    pub fn parts(&self, region: Region, past: u32) -> Vec<Region> {
        if !self.repeats() {
            return vec![region];
        }
        let columns = self.stretches(0, region.x, region.width, past);
        let rows = self.stretches(1, region.y, region.height, past);
        let part = |&(top, bottom): &(u32, u32)| {
            columns.iter().map(move |&(left, right)| Region {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            })
        };
        rows.iter().flat_map(part).collect()
    }

    /// The sheet's cells `region` reads, row by row; none of a region outside the field.
    pub fn cells(&self, region: Region, past: u32) -> Vec<(u32, u32)> {
        let parts = self.parts(region, past).into_iter();
        let mut cells: Vec<(u32, u32)> = parts
            .flat_map(|part| tile_cells(part, self.sheet).unwrap_or_default())
            .collect();
        if self.repeats() {
            cells.sort_unstable_by_key(|&(column, row)| (row, column));
        }
        cells
    }

    /// The sheet's cells in the order they are asked: without a repeat [`center_out`], with one
    /// the same on the screen. First those the `visible` region of the field shows somewhere, then
    /// by the distance from its middle to the nearest pixel that shows the cell, then by row and
    /// column.
    pub fn order(&self, cells: &[(u32, u32)], visible: Region) -> Vec<(u32, u32)> {
        if !self.repeats() {
            return center_out(cells, visible);
        }
        // Of a column or a row of cells: whether it is seen, and how far its nearest pixel is
        // from the middle, in half pixels.
        let near = |axis: usize, cell: u32, (start, length): (u32, u32), size: u32| {
            let (low, high) = (i64::from(start), i64::from(start) + i64::from(length));
            let middle = low + high;
            let (first, end) = (
                cell.saturating_mul(TILE_SIDE),
                (cell + 1).saturating_mul(TILE_SIDE),
            );
            let mut best = (true, i64::MAX);
            for run in self.read(axis, 0, i64::from(size)) {
                let (from, to) = (run.from.max(first), (run.from + run.len).min(end));
                if from >= to {
                    continue;
                }
                let at = run.at + i64::from(from - run.from);
                let until = at + i64::from(to - from);
                let far = (2 * at - middle).max(middle - 2 * until).max(0);
                best = (best.0 && !(at < high && until > low), best.1.min(far));
            }
            best
        };
        let mut columns = std::collections::HashMap::new();
        let mut rows = std::collections::HashMap::new();
        let mut keyed: Vec<_> = (cells.iter())
            .map(|&(column, row)| {
                let x = *(columns.entry(column))
                    .or_insert_with(|| near(0, column, (visible.x, visible.width), self.raster.0));
                let y = *(rows.entry(row))
                    .or_insert_with(|| near(1, row, (visible.y, visible.height), self.raster.1));
                let far = |v: i64| i128::from(v) * i128::from(v);
                (
                    (x.0 || y.0, far(x.1) + far(y.1), row, column),
                    (column, row),
                )
            })
            .collect();
        keyed.sort_unstable_by_key(|(key, _)| *key);
        keyed.into_iter().map(|(_, cell)| cell).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashSet};

    /// A frame on a page, in points, at a ppi, and where it stands on the sheet in pixels.
    struct Case {
        sheet: (u32, u32),
        page: [f64; 2],
        frame: [f64; 4],
        ppi: u32,
        on_sheet: [f64; 4],
    }

    impl Case {
        fn field(&self) -> Field {
            Field::repeat(self.sheet, self.page, &self.repeat(), self.ppi).expect("a frame")
        }

        /// Its frame repeated all around, a frame's side apart.
        fn repeat(&self) -> Repeat {
            let [left, top, right, bottom] = self.frame;
            Repeat {
                cut: None,
                frame: self.frame,
                step: [right - left, bottom - top],
                repeats: [true; 2],
                faults: None,
                bottom: true,
            }
        }

        /// Its frame repeated all around, the copies moved closer by `overlap` points.
        fn overlapping(&self, overlap: [f64; 2]) -> Repeat {
            let repeat = self.repeat();
            Repeat {
                step: [0, 1].map(|axis| repeat.step[axis] - overlap[axis]),
                ..repeat
            }
        }

        /// The low and the high edge of the frame on an axis, and the sheet's side.
        fn axis(&self, axis: usize) -> (f64, f64, u32) {
            let side = [self.sheet.0, self.sheet.1][axis];
            (self.on_sheet[axis], self.on_sheet[axis + 2], side)
        }
    }

    /// Random frames from a fixed seed (xorshift): `sides` bounds their sides in pixels, the first
    /// of them by `first`; every third one's first side flush with the page's right or top edge where
    /// `flush`.
    fn cases(count: usize, first: [f64; 2], sides: [f64; 2], flush: bool) -> Vec<Case> {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move |[low, high]: [f64; 2]| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            low + (high - low) * ((state >> 11) as f64 / (1u64 << 53) as f64)
        };
        (0..count)
            .map(|index| {
                let ppi = next([1.0, 4608.0]) as u32;
                let per = f64::from(ppi) / 72.0;
                let mut size = [next(first), next(sides)];
                if index % 2 == 1 {
                    size.swap(0, 1);
                }
                let room = [next([3.0, 300.0]), next([3.0, 300.0])];
                let page = [0, 1].map(|axis| (size[axis] + room[axis]) / per);
                let mut at = [0, 1].map(|axis| next([0.0, room[axis]]));
                if flush && index % 3 == 0 {
                    // The thin side is the flush one.
                    at = if index % 2 == 0 {
                        [room[0], at[1]]
                    } else {
                        [at[0], 0.0]
                    };
                }
                let sheet = page.map(|side| (side * per).round().max(1.0));
                let top = sheet[1] - page[1] * per;
                Case {
                    sheet: (sheet[0] as u32, sheet[1] as u32),
                    page,
                    frame: [at[0], at[1], at[0] + size[0], at[1] + size[1]].map(|v| v / per),
                    ppi,
                    on_sheet: [at[0], top + at[1], at[0] + size[0], top + at[1] + size[1]],
                }
            })
            .collect()
    }

    /// What each pixel of `from..to` of an axis shows, asked pixel by pixel.
    fn shown(field: &Field, axis: usize, from: i64, to: i64) -> Vec<u32> {
        let one = |at: i64| {
            let runs = field.runs(axis, at, at + 1);
            assert!(matches!(runs[..], [Run { len: 1, .. }]), "{at}: {runs:?}");
            assert_eq!(runs[0].at, at);
            runs[0].from
        };
        (from..to).map(one).collect()
    }

    fn side(field: &Field, axis: usize) -> i64 {
        i64::from([field.raster.0, field.raster.1][axis])
    }

    /// every whole pixel of the frame but its first and last is shown three times, each no
    /// more than half a pixel from its place plus a whole number of frames, in the own copy on its
    /// own pixel; no pixel not wholly inside is shown.
    #[test]
    fn a_pixel_is_shown_in_every_copy() {
        for (index, case) in cases(300, [20.0, 900.0], [20.0, 900.0], false)
            .iter()
            .enumerate()
        {
            let field = case.field();
            for axis in 0..2 {
                let (low, high, _) = case.axis(axis);
                let length = high - low;
                let shown = shown(&field, axis, 0, side(&field, axis));
                let runs = field.runs(axis, 0, side(&field, axis));
                let whole: Vec<u32> = (runs.iter())
                    .flat_map(|run| run.from..run.from + run.len)
                    .collect();
                assert_eq!(whole, shown, "{index}: the runs of a part are the whole's");
                // An edge on a pixel's border up to the rounding of the numbers.
                let inside = |pixel: u32| {
                    f64::from(pixel) >= low - 1e-6 && f64::from(pixel + 1) <= high + 1e-6
                };
                assert!(
                    shown.iter().all(|pixel| inside(*pixel)),
                    "{index}: outside seen"
                );
                let mut places: Vec<Vec<i64>> = vec![Vec::new(); case.axis(axis).2 as usize];
                for (at, from) in (field.corner[axis]..).zip(&shown) {
                    places[*from as usize].push(at);
                }
                let first = (low + 1e-6).ceil() as u32 + 1;
                for pixel in first..(high - 1e-6).floor() as u32 - 1 {
                    let at = &places[pixel as usize];
                    assert_eq!(at.len(), 3, "{index}: {pixel} in {at:?}");
                    assert_eq!(at[1], i64::from(pixel), "{index}: the own copy");
                    for (at, copy) in at.iter().zip([-1.0, 0.0, 1.0]) {
                        let off = *at as f64 - f64::from(pixel) - copy * length;
                        assert!(off.abs() <= 0.5 + 1e-6, "{index}: {pixel} is {off} off");
                    }
                }
            }
        }
    }

    /// a side under two pixels, the sheet's rounded side under the frame's edge: every pixel
    /// shows one the frame touches, the sheet's outermost where it touches none of it.
    #[test]
    fn a_thin_frame_stays_on_the_sheet() {
        for (index, case) in cases(50, [0.05, 2.0], [0.05, 60.0], true)
            .iter()
            .enumerate()
        {
            let field = case.field();
            for axis in 0..2 {
                let (low, high, size) = case.axis(axis);
                for pixel in shown(&field, axis, -40, side(&field, axis) + 40) {
                    assert!(pixel < size, "{index}: {pixel} of {size}");
                    let touched =
                        f64::from(pixel) < high + 1e-6 && f64::from(pixel + 1) > low - 1e-6;
                    let off = (high <= 1e-6 && pixel == 0)
                        || (low >= f64::from(size) - 1e-6 && pixel + 1 == size);
                    assert!(touched || off, "{index}: {pixel} by {low}..{high}");
                }
            }
        }
    }

    /// the engine stands the page on the raster's bottom row, so on a sheet one row taller
    /// every row read is one further down. A page of a format's file stands on the top one:
    /// there every row stays, and a cut stands right on the page's points.
    #[test]
    fn the_rows_count_from_the_bottom() {
        for case in cases(40, [20.0, 300.0], [20.0, 300.0], false) {
            let field = case.field();
            let sheet = (case.sheet.0, case.sheet.1 + 1);
            let taller = Field::repeat(sheet, case.page, &case.repeat(), case.ppi).unwrap();
            assert_eq!(taller.corner[1], field.corner[1] + 1);
            let down: Vec<u32> = (shown(&field, 1, 0, side(&field, 1)).iter())
                .map(|row| row + 1)
                .collect();
            assert_eq!(shown(&taller, 1, 0, side(&field, 1)), down);
            let [left, top, right, bottom] = case.frame;
            let outline = vec![[left, top], [right, top], [right, bottom], [left, bottom]];
            let face = crate::cut::CutFace {
                outline,
                holes: Vec::new(),
            };
            let cut = Cut::new(&[face], &ifpdf_host::Cancel::new()).unwrap();
            let on_top = |rows: u32, cut: Option<Cut>| {
                let repeat = Repeat {
                    bottom: false,
                    cut: cut.map(Arc::new),
                    ..case.repeat()
                };
                Field::repeat((case.sheet.0, rows), case.page, &repeat, case.ppi).unwrap()
            };
            // Both with a row to spare under the page.
            let [one, two] = [1, 2].map(|more| on_top(case.sheet.1 + more, None));
            assert_eq!(two.corner, one.corner);
            let rows = |field: &Field| shown(field, 1, 0, side(field, 1));
            assert_eq!(rows(&two), rows(&one));
            let (_, place) = on_top(case.sheet.1, cut).cut().expect("the cut");
            assert_eq!(place.down, 0.0);
        }
    }

    /// the parts of a region hold exactly the cells its pixels read, in at most four boxes,
    /// no two side by side.
    #[test]
    fn the_parts_are_the_cells_read() {
        let mut most = 0;
        let spans = cases(120, [300.0, 2500.0], [300.0, 2500.0], false);
        for (index, case) in spans.iter().enumerate() {
            let field = case.field();
            // A region of each size and place, and one at each end of the field.
            let cut = |axis: usize| {
                let side = side(&field, axis) as u32;
                let length = (side / (2 + (index as u32 + axis as u32) % 9)).max(1);
                let start = [0, side - length, (side - length) / 3 * 2][(index / 3 + axis) % 3];
                (start, length)
            };
            let ((x, width), (y, height)) = (cut(0), cut(1));
            let region = Region {
                x,
                y,
                width,
                height,
            };
            for past in [0, 90] {
                let read = |axis: usize, start: u32, length: u32| -> BTreeSet<u32> {
                    let (mut from, mut to) = (i64::from(start), i64::from(start + length));
                    if from == 0 {
                        from -= i64::from(past);
                    }
                    if to == side(&field, axis) {
                        to += i64::from(past);
                    }
                    let pixels = shown(&field, axis, from, to);
                    pixels.iter().map(|pixel| pixel / TILE_SIDE).collect()
                };
                let (columns, rows) = (read(0, x, width), read(1, y, height));
                let wanted: HashSet<(u32, u32)> = (rows.iter())
                    .flat_map(|row| columns.iter().map(move |column| (*column, *row)))
                    .collect();
                let parts = field.parts(region, past);
                most = most.max(parts.len());
                assert!(parts.len() <= 4, "{index}: {parts:?}");
                let of = |part: &Region| tile_cells(*part, case.sheet).unwrap();
                let cells: Vec<(u32, u32)> = parts.iter().flat_map(of).collect();
                assert_eq!(cells.len(), wanted.len(), "{index}: no cell twice");
                assert_eq!(cells.into_iter().collect::<HashSet<_>>(), wanted, "{index}");
                for (at, one) in parts.iter().enumerate() {
                    for other in &parts[at + 1..] {
                        let beside = of(one).iter().any(|a| {
                            let near = |b: &(u32, u32)| a.0.abs_diff(b.0) + a.1.abs_diff(b.1) <= 1;
                            of(other).iter().any(near)
                        });
                        assert!(!beside, "{index}: {one:?} beside {other:?}");
                    }
                }
            }
        }
        assert_eq!(most, 4, "a region over a corner");
    }

    /// over a corner the cell that shows the window's middle is asked first, and every cell
    /// in sight before every other.
    #[test]
    fn the_middle_of_the_screen_goes_first() {
        for (index, case) in cases(60, [1500.0, 2500.0], [1500.0, 2500.0], false)
            .iter()
            .enumerate()
        {
            let field = case.field();
            // The corner where the own copy meets the right and the lower one, near the middle.
            let corner = [0, 1].map(|axis| (case.axis(axis).1 as i64 - field.corner[axis]) as u32);
            let visible = Region {
                x: corner[0] - 400 + index as u32,
                y: corner[1] - 300 - index as u32,
                width: 800,
                height: 600,
            };
            let region = Region {
                x: visible.x - 256,
                y: visible.y - 256,
                width: visible.width + 512,
                height: visible.height + 512,
            };
            let cells = field.cells(region, 0);
            let order = field.order(&cells, visible);
            assert_eq!(order.iter().collect::<HashSet<_>>(), cells.iter().collect());
            let middle = [visible.x + 400, visible.y + 300].map(i64::from);
            let at = [0, 1].map(|axis| shown(&field, axis, middle[axis], middle[axis] + 1)[0]);
            assert_eq!(order[0], (at[0] / TILE_SIDE, at[1] / TILE_SIDE), "{index}");
            let seen: HashSet<(u32, u32)> = field.cells(visible, 0).into_iter().collect();
            let (first, rest) = order.split_at(seen.len());
            assert!(first.iter().all(|cell| seen.contains(cell)), "{index}");
            assert!(rest.iter().all(|cell| !seen.contains(cell)), "{index}");
        }
    }

    /// Numbers from 0 to 1 from a fixed seed (xorshift), another than the frames'.
    fn draws() -> impl FnMut() -> f64 {
        let mut state = 0xD1B5_4A32_D192_ED03u64;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64
        }
    }




    fn rule([low, high]: [f64; 2], size: u32, at: i64) -> (i64, u32) {
        by_step([low, high], high - low, size, at)
    }

    /// The rule by a step `step`: the field's corner, and the pixel shown, ⌊u − m · S⌋ with
    /// m = ⌊(u − L) / S⌋, brought into those wholly inside the frame and on the sheet.
    fn by_step([low, high]: [f64; 2], step: f64, size: u32, at: i64) -> (i64, u32) {
        let corner = (low - step).floor() as i64;
        let u = (at + corner) as f64 + 0.5;
        let copy = ((u - low) / step).floor();
        let first = (low.ceil() as i64).max(0);
        let most = (high.floor() as i64 - 1).min(i64::from(size) - 1);
        let place = ((u - copy * step).floor() as i64).clamp(first, most);
        (corner, place as u32)
    }

    /// on an axis that does not repeat the field is the frame once, each pixel its own place
    /// or, where the frame's edge cuts it, the nearest one wholly inside, and nothing is read past
    /// its edges; on the other axis the field is that of a repeat all around, run for run.
    #[test]
    fn one_axis_shows_the_frame_once() {
        let frames = cases(300, [20.0, 900.0], [20.0, 900.0], false);
        for (index, case) in frames.iter().enumerate() {
            let all = case.field();
            for along in 0..2 {
                let across = 1 - along;
                let mut repeats = [false; 2];
                repeats[along] = true;
                let repeat = Repeat {
                    cut: None,
                    repeats,
                    ..case.repeat()
                };
                let field = Field::repeat(case.sheet, case.page, &repeat, case.ppi).unwrap();
                let length = side(&all, along);
                let runs = |field: &Field| field.runs(along, -40, length + 40);
                assert_eq!(runs(&field), runs(&all), "{index}: along");
                assert_eq!(field.corner[along], all.corner[along], "{index}");
                let (low, high, _) = case.axis(across);
                let (first, end) = (low.floor() as i64, high.ceil() as i64);
                assert_eq!(field.corner[across], first, "{index}");
                assert_eq!(side(&field, across), end - first, "{index}");
                let inside = (low.ceil() as i64, high.floor() as i64 - 1);
                let shown = shown(&field, across, 0, end - first);
                for (at, pixel) in (first..).zip(shown) {
                    let own = at.clamp(inside.0, inside.1);
                    assert_eq!(i64::from(pixel), own, "{index}: {at} across");
                }
                assert_eq!(field.runs(across, -40, 0), [], "{index}: before");
                assert_eq!(field.runs(across, end - first, end - first + 40), []);
            }
        }
    }

    /// the lent runs of a part are the whole's, with an overlap and without, and the
    /// lender's pixel its frame's edge cuts is brought inside.
    ///
    #[test]
    fn a_neighbor_lends_past_its_frame() {
        let mut next = draws();
        let frames = cases(300, [20.0, 900.0], [20.0, 900.0], false);
        for (index, case) in frames.iter().enumerate() {
            let per = f64::from(case.ppi) / 72.0;
            let half = [0, 1].map(|axis| (case.axis(axis).1 - case.axis(axis).0) / 2.0);
            let overlap = half.map(|half| next() * half / per);
            let repeat = case.overlapping(if index % 10 == 0 { [0.0; 2] } else { overlap });
            let field = Field::repeat(case.sheet, case.page, &repeat, case.ppi).unwrap();
            for axis in 0..2 {
                let (from, to) = (-40, side(&field, axis) + 40);
                for side in 0..2 {
                    let mut each: Vec<u32> = Vec::new();
                    for at in from..to {
                        let runs = field.lent(axis, side, at, at + 1);
                        assert!(runs.iter().all(|run| (run.at, run.len) == (at, 1)));
                        each.extend(runs.first().map(|run| run.from));
                    }
                    let whole: Vec<u32> = (field.lent(axis, side, from, to).iter())
                        .flat_map(|run| run.from..run.from + run.len)
                        .collect();
                    assert_eq!(whole, each, "{index}: the runs of a part are the whole's");
                }
            }
        }
        // The lender's pixel its frame's edge cuts is brought inside: at an edge on 59.7 px an
        // overlap of 0.3 px lends pixel 58, not 59.
        let repeat = Repeat {
            cut: None,
            frame: [20.0, 20.0, 59.7, 60.0],
            step: [39.4, 39.7],
            repeats: [true; 2],
            faults: None,
            bottom: true,
        };
        let field = Field::repeat((100, 100), [100.0, 100.0], &repeat, 72).unwrap();
        let at = 59 - field.corner[0];
        let lent = field.lent(0, 0, at, at + 1);
        assert_eq!(
            lent,
            [Run {
                at,
                len: 1,
                from: 58
            }]
        );
    }

    /// copies a step apart. Over the three steps on each axis and a step past them, each place
    /// reads its own copy's ⌊u − m · S⌋ brought into the frame's whole pixels, m = ⌊(u − L) / S⌋;
    /// the copy before ⌊u − (m − 1) · S⌋ brought there exactly where u − L − m · S ≤ W − S; the copy
    /// after nothing.
    ///
    #[test]
    fn the_copies_stand_a_step_apart() {
        let mut next = draws();
        for index in 0..200 {
            let ppi = 72 + (next() * 229.0) as u32;
            let per = f64::from(ppi) / 72.0;
            let size = [0, 1].map(|_| 20.0 + next() * 280.0);
            let room = [0, 1].map(|_| 3.0 + next() * 300.0);
            let page = [0, 1].map(|axis| (size[axis] + room[axis]) / per);
            let sheet = page.map(|side| (side * per).round().max(1.0));
            let down = sheet[1] - page[1] * per;
            let mut at = [0, 1].map(|axis| next() * room[axis]);
            let whole = index < 40;
            if whole {
                at = [at[0].round(), (down + at[1]).round() - down];
            }
            let mut edges = [at[0], down + at[1], at[0] + size[0], down + at[1] + size[1]];
            if whole {
                edges = edges.map(f64::round);
            }
            let frame = [
                edges[0] / per,
                (edges[1] - down) / per,
                edges[2] / per,
                (edges[3] - down) / per,
            ];
            let overlap: [f64; 2] = std::array::from_fn(|axis| {
                let side = edges[axis + 2] - edges[axis];
                if index % 10 == 5 {
                    0.0
                } else {
                    next() * side / 2.0
                }
            });
            let repeat = Repeat {
                cut: None,
                frame,
                step: [0, 1].map(|axis| frame[axis + 2] - frame[axis] - overlap[axis] / per),
                repeats: [true; 2],
                faults: None,
                bottom: true,
            };
            let sheet = (sheet[0] as u32, sheet[1] as u32);
            let field = Field::repeat(sheet, page, &repeat, ppi).expect("a frame");
            for axis in 0..2 {
                let size = [sheet.0, sheet.1][axis];
                let (low, high) = (field.frame.unwrap()[axis], field.frame.unwrap()[axis + 2]);
                let step = field.step[axis];
                let (first, most) = inside(low, high, size);
                let past = step.ceil() as i64;
                let (from, to) = (-past, side(&field, axis) + past);
                let corner = by_step([low, high], step, size, 0).0;
                assert_eq!(field.corner[axis], corner, "{index}: axis {axis}");
                for at in from..to {
                    let u = (at + corner) as f64 + 0.5;
                    let m = ((u - low) / step).floor();
                    let own = by_step([low, high], step, size, at).1;
                    assert_eq!(
                        shown(&field, axis, at, at + 1),
                        [own],
                        "{index}: {axis} {at}"
                    );
                    let before = field.lent(axis, 0, at, at + 1);
                    let amount = high - low - step;
                    let near = amount > 0.0 && u - low - m * step <= amount;
                    let lent = ((u - (m - 1.0) * step).floor() as i64).clamp(first, most);
                    let expected = near.then_some(lent as u32);
                    let got = before.first().map(|run| run.from);
                    assert_eq!(got, expected, "{index}: axis {axis} at {at}");
                    assert_eq!(field.lent(axis, 1, at, at + 1), [], "{index}: {axis} {at}");
                    if overlap[axis] == 0.0 {
                        assert_eq!(
                            own,
                            rule([low, high], size, at).1,
                            "{index}: the field's rule"
                        );
                    }
                }
            }
        }
    }

    /// a frame whose edges lie on whole pixels, given in points, and moved by 1e-9 px reads
    /// as the rule on its whole edges, run for run and lent pixel for lent pixel as the unmoved
    /// one; moved by 1e-4 px, as the rule on the moved edges.
    #[test]
    fn an_edge_near_a_whole_pixel_is_on_it() {
        let mut next = draws();
        let frames = cases(300, [20.0, 900.0], [20.0, 900.0], false);
        for (index, case) in frames.iter().enumerate() {
            let per = f64::from(case.ppi) / 72.0;
            let whole = case.on_sheet.map(f64::round);
            let height = f64::from(case.sheet.1);
            let point = |row: f64| case.page[1] - (height - row) / per;
            // A whole step, the side less up to half of it.
            let step: [f64; 2] = std::array::from_fn(|axis| {
                let side = whole[axis + 2] - whole[axis];
                (side - next() * side / 2.0).round().max(1.0)
            });
            let field = |px: [f64; 4]| {
                let repeat = Repeat {
                    cut: None,
                    frame: [px[0] / per, point(px[1]), px[2] / per, point(px[3])],
                    step: step.map(|step| step / per),
                    repeats: [true; 2],
                    faults: None,
                    bottom: true,
                };
                Field::repeat(case.sheet, case.page, &repeat, case.ppi).unwrap()
            };
            let on = field(whole);
            for by in [1e-9, 1e-4] {
                let moved: [f64; 4] =
                    std::array::from_fn(|edge| whole[edge] + by * [1.0, -1.0][(index + edge) % 2]);
                let near = field(moved);
                let edges = if by < 1e-6 { whole } else { moved };
                for axis in 0..2 {
                    let size = [case.sheet.0, case.sheet.1][axis];
                    let (from, to) = (-40, side(&near, axis) + 40);
                    let by_rule = (from..to)
                        .map(|at| by_step([edges[axis], edges[axis + 2]], step[axis], size, at));
                    let (corners, pixels): (Vec<i64>, Vec<u32>) = by_rule.unzip();
                    assert_eq!(near.corner[axis], corners[0], "{index}: {by} axis {axis}");
                    assert_eq!(
                        shown(&near, axis, from, to),
                        pixels,
                        "{index}: {by} axis {axis}"
                    );
                    if by < 1e-6 {
                        assert_eq!(near.runs(axis, from, to), on.runs(axis, from, to));
                        for side in 0..2 {
                            let lent = |field: &Field| field.lent(axis, side, from, to);
                            assert_eq!(lent(&near), lent(&on), "{index}: axis {axis} side {side}");
                        }
                    }
                }
            }
        }
    }

    /// with an overlap the parts of a region hold exactly the cells its own and its lent
    /// pixels read, in at most nine boxes,
    /// no two side by side, and its cells
    /// are theirs.
    #[test]
    fn the_parts_hold_the_lent_cells() {
        let mut next = draws();
        let spans = cases(120, [300.0, 2500.0], [300.0, 2500.0], false);
        for (index, case) in spans.iter().enumerate() {
            let per = f64::from(case.ppi) / 72.0;
            let half = [0, 1].map(|axis| (case.axis(axis).1 - case.axis(axis).0) / 2.0);
            let repeat = case.overlapping(half.map(|half| next() * half / per));
            let field = Field::repeat(case.sheet, case.page, &repeat, case.ppi).unwrap();
            let cut = |axis: usize| {
                let side = side(&field, axis) as u32;
                let length = (side / (2 + (index as u32 + axis as u32) % 7)).max(1);
                let start = [0, side - length, (side - length) / 2][(index / 3 + axis) % 3];
                (start, length)
            };
            let ((x, width), (y, height)) = (cut(0), cut(1));
            let region = Region {
                x,
                y,
                width,
                height,
            };
            for past in [0, 90] {
                let read = |axis: usize, start: u32, length: u32| -> BTreeSet<u32> {
                    let (mut from, mut to) = (i64::from(start), i64::from(start + length));
                    if from == 0 {
                        from -= i64::from(past);
                    }
                    if to == side(&field, axis) {
                        to += i64::from(past);
                    }
                    let mut pixels = shown(&field, axis, from, to);
                    for (side, at) in (0..2).flat_map(|side| (from..to).map(move |at| (side, at))) {
                        pixels.extend(
                            field
                                .lent(axis, side, at, at + 1)
                                .iter()
                                .map(|run| run.from),
                        );
                    }
                    pixels.iter().map(|pixel| pixel / TILE_SIDE).collect()
                };
                let (columns, rows) = (read(0, x, width), read(1, y, height));
                let wanted: HashSet<(u32, u32)> = (rows.iter())
                    .flat_map(|row| columns.iter().map(move |column| (*column, *row)))
                    .collect();
                let parts = field.parts(region, past);
                assert!(parts.len() <= 9, "{index}: {parts:?}");
                let of = |part: &Region| tile_cells(*part, case.sheet).unwrap();
                let cells: Vec<(u32, u32)> = parts.iter().flat_map(of).collect();
                assert_eq!(cells.len(), wanted.len(), "{index}: no cell twice");
                assert_eq!(cells.into_iter().collect::<HashSet<_>>(), wanted, "{index}");
                let asked: HashSet<(u32, u32)> = field.cells(region, past).into_iter().collect();
                assert_eq!(asked, wanted, "{index}: the cells");
                for (at, one) in parts.iter().enumerate() {
                    for other in &parts[at + 1..] {
                        let beside = of(one).iter().any(|a| {
                            let near = |b: &(u32, u32)| a.0.abs_diff(b.0) + a.1.abs_diff(b.1) <= 1;
                            of(other).iter().any(near)
                        });
                        assert!(!beside, "{index}: {one:?} beside {other:?}");
                    }
                }
            }
        }
    }
}
