//! The reticle of the deeper zoom: what marks the tool's point
//! in the lens, and what measures the artwork around it. Ticks at the sides stand at a true
//! distance; the corners of the lower chevrons stand at the same distances down; a curve over a
//! base line tells a type size by a capital's height. A tool that places a line has it drawn over
//! the sight, at its angle as seen, open about the aim and before the sight's texts.
//!
//!
//! Lengths are logical pixels from the middle of the aim's pixel, y down, unless said otherwise.
//! It stands upright on the screen whatever the view's turn and whatever the line's angle.
//! `examples/stack_atlas.rs` takes this very file, so nothing here is named by `crate::`.

use ifpdf_ui::look::color;
use ifpdf_view_commands::{Language, Units};
use masonry::core::BrushIndex;
use masonry::imaging::Painter;
use masonry::imaging::record::Glyph;
use masonry::kurbo::{Affine, BezPath, Cap, Join, PathEl, Point, Rect, Stroke, Vec2};
use masonry::parley::{Layout, PositionedLayoutItem};
use masonry::peniko::{Color, Fill, FontData, Style};

thread_local! {
    /// The interface's language, for the sign of the numbers and for the words of the page (`words`),
    /// which asks here: nothing here may name it.
    static LANGUAGE: std::cell::RefCell<Language> =
        const { std::cell::RefCell::new(Language::ENGLISH) };
}

/// Sets the language of what is made from now on: the numbers of the marks, the words of the page.
pub fn set_language(language: Language) {
    LANGUAGE.set(language);
}

/// The interface's language.
pub fn language() -> Language {
    LANGUAGE.with_borrow(Language::clone)
}

/// The number `text` with the language's decimal sign.
fn signed(text: &str) -> String {
    LANGUAGE.with_borrow(|language| language.numbers(text))
}

/// What stands in the middle, the choice of the settings, for every tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sight {
    Chevron,
    Crosshair,
}

/// What is not cut stands within this, the inner edge of the ring's light line; a tool's line runs
/// to the lens's edge.
const WHOLE: f64 = 86.0;
const EDGE: f64 = 90.0;

/// The width of a stroke's white and of the color over it, and of a text's white outline.
const WHITE: f64 = 3.0;
const COLORED: f64 = 1.0;
const OUTLINE: f64 = 2.4;

/// The cross's arms are from the first to the second of these.
const ARMS: [f64; 2] = [3.0, 10.0];
/// The tool's line is open within this of the aim, so that the cross's arms and the upper
/// chevron's legs stay clear of it at any angle.
const OPEN: f64 = 20.0;
/// The upper chevron's corner, below the aim so that its white begins under the aim's pixel; how
/// far its legs go to the side and down, and a lower chevron's, whose corner is on its mark.
const UPPER: f64 = 2.0;
const UPPER_LEGS: (f64, f64) = (6.0, 10.0);
const LOWER_LEGS: (f64, f64) = (4.0, 7.0);
/// The steps the lower chevrons stand at.
const LOWER: [f64; 3] = [2.0, 4.0, 6.0];

/// Two ticks stand at least so far apart; a tick's height, and each fifth one's, with its number.
const STEP: f64 = 6.0;
const TICK: f64 = 3.5;
const LONG: f64 = 7.0;
/// A piece of the tool's line shorter than this is left out: it would show as a dot.
const PIECE: f64 = 3.0;

/// A number's size and baseline, and its unit's where it does not fit beside: of the cross, then of
/// the chevrons.
const PLAIN: (f64, [f64; 2]) = (9.0, [11.0, 20.0]);
const AIMED: (f64, [f64; 2]) = (8.0, [-10.0, -19.0]);
/// From a number to its unit.
const GAP: f64 = 2.5;
/// A text's box over its baseline and under it, in shares of its size.
const ABOVE: f64 = 0.72;
const BELOW: f64 = 0.2;

/// The curve of the type sizes: where each stands across and its size in points, before the power
/// of two; its base line; its numbers over their marks and their size; its unit.
const SIZES: [(f64, f64); 5] = [
    (-64.0, 12.0),
    (-54.0, 10.0),
    (-43.0, 8.0),
    (-31.0, 6.0),
    (-17.0, 4.0),
];
const POWERS: [f64; 6] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0];
const BASE: f64 = 52.0;
const BASE_SIDES: [f64; 2] = [-70.0, -11.0];
const SIZE_OVER: f64 = 5.5;
const SIZE_TEXT: f64 = 7.5;
const SIZE_UNIT: (f64, Point) = (8.0, Point::new(-40.0, 61.0));
/// The tallest of its capitals is at least so high, and under twice that.
const TALLEST: f64 = 20.0;

/// The reticle without its texts' widths: its strokes as one path and its texts, each with its tick;
/// and the tool's line, if any.
#[derive(Clone, Debug, PartialEq)]
pub struct Marks {
    strokes: BezPath,
    texts: Vec<Word>,
    /// The distance of two ticks; 0 without a scale.
    step: f64,
    /// The numbers' baseline, and the unit's where it does not fit beside them.
    baselines: [f64; 2],
    /// The tool's line: its angle as seen, degrees counterclockwise from the level, 0 up to 180.
    line: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
struct Word {
    text: String,
    size: f64,
    spot: Spot,
}

/// Where a text stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    /// A number of the scale, its middle on this tick, to the left negative. The first of its side
    /// may move toward the aim to stand whole.
    Number { tick: f64, first: bool },
    /// The scale's unit, after the outermost number shown on the right.
    Unit,
    /// The middle of its baseline.
    Here(Point),
}

/// The strokes and the texts of a reticle. `scale`: logical pixels a millimeter; one of zero or not
/// finite gives the sight alone. `line`: the tool's line, its angle as seen; it is only kept, for
/// [`Laid`] to draw over the sight, which is the same with it and without it. `words`: the unit's
/// and the type sizes'.
pub fn marks(scale: f64, unit: Units, sight: Sight, line: Option<f64>, words: [&str; 2]) -> Marks {
    Marks {
        line,
        ..sight_marks(scale, unit, sight, words)
    }
}

/// [`marks`] without a line.
fn sight_marks(scale: f64, unit: Units, sight: Sight, words: [&str; 2]) -> Marks {
    let mut strokes = BezPath::new();
    match sight {
        Sight::Crosshair => {
            for way in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let [from, to] = ARMS.map(|at| (Vec2::from(way) * at).to_point());
                line(&mut strokes, from, to);
            }
        }
        Sight::Chevron => chevron(&mut strokes, UPPER, UPPER_LEGS),
    }
    let (size, baselines) = match sight {
        Sight::Chevron => AIMED,
        Sight::Crosshair => PLAIN,
    };
    let mut marks = Marks {
        strokes,
        texts: Vec::new(),
        step: 0.0,
        baselines,
        line: None,
    };
    let Some((step, digits, power)) = step_of(scale, unit) else {
        return marks;
    };
    marks.step = step;
    // The sight stands where the first tick would.
    let ticks = (2..).map(|n| (n, n as f64 * step));
    for (n, at) in ticks.take_while(|(_, at)| *at <= WHOLE) {
        let fifth = n % 5 == 0;
        let high = if fifth { LONG } else { TICK };
        for tick in [-at, at] {
            line(
                &mut marks.strokes,
                Point::new(tick, 0.0),
                Point::new(tick, -high),
            );
            if fifth {
                let first = n == 5;
                marks.texts.push(Word {
                    text: decimal(digits * n, power),
                    size,
                    spot: Spot::Number { tick, first },
                });
            }
        }
    }
    marks.texts.push(Word {
        text: words[0].to_string(),
        size,
        spot: Spot::Unit,
    });
    if sight == Sight::Chevron {
        for at in LOWER.map(|steps| steps * step) {
            if legs_whole(at, LOWER_LEGS) {
                chevron(&mut marks.strokes, at, LOWER_LEGS);
            }
        }
        type_sizes(&mut marks, scale, words[1]);
    }
    marks
}

/// Where each text stands, the left end of its baseline, by the widths laid out; `None`: left out,
/// for the ring would cut it. The tool's line moves none.
pub fn placed(marks: &Marks, widths: &[f64]) -> Vec<Option<Point>> {
    // The outermost number shown so far on the right: its place and width.
    let mut outer: Option<(Point, f64)> = None;
    let place = |(word, &width): (&Word, &f64)| {
        let boxed = |at: Point| text_box(at, width, word.size);
        match word.spot {
            Spot::Here(middle) => {
                Some(middle - Vec2::new(width / 2.0, 0.0)).filter(|at| is_whole(boxed(*at)))
            }
            Spot::Number { tick, first } => {
                let at = Point::new(tick - width / 2.0, marks.baselines[0]);
                let by = inward(boxed(at));
                let at = at + by;
                let near = by == Vec2::ZERO || first && by.hypot() < marks.step / 2.0;
                let at = Some(at).filter(|at| near && is_whole(boxed(*at)));
                if tick > 0.0 {
                    outer = at.map(|at| (at, width)).or(outer);
                }
                at
            }
            Spot::Unit => {
                let (at, wide) = outer?;
                let beside = Point::new(at.x + wide + GAP, at.y);
                if is_whole(boxed(beside)) {
                    return Some(beside);
                }
                let own = Point::new(at.x + (wide - width) / 2.0, marks.baselines[1]);
                let own = own + inward(boxed(own));
                Some(own).filter(|at| is_whole(boxed(*at)))
            }
        }
    };
    marks.texts.iter().zip(widths).map(place).collect()
}

/// A text's box by the left end of its baseline, its width and its size.
fn text_box(at: Point, width: f64, size: f64) -> Rect {
    Rect::new(at.x, at.y - ABOVE * size, at.x + width, at.y + BELOW * size)
}

/// The tool's line in pieces: the boxes of the texts shown, by `places` and `widths`, grown by
/// [`WHITE`] so that the line's white stays off a text's outline, are [`cut`] out of the line at
/// `marks.line`; empty without a line.
fn line_of(marks: &Marks, widths: &[f64], places: &[Option<Point>]) -> BezPath {
    let Some(angle) = marks.line else {
        return BezPath::new();
    };
    let boxes: Vec<Rect> = (marks.texts.iter().zip(widths).zip(places))
        .filter_map(|((word, width), at)| {
            Some(text_box((*at)?, *width, word.size).inflate(WHITE, WHITE))
        })
        .collect();
    cut(angle, &boxes)
}

/// Through the middle at `angle` as seen, counterclockwise from the level, from [`OPEN`] to [`EDGE`]
/// both ways, less what lies in `boxes`; a piece shorter than [`PIECE`] is left out. Each piece
/// runs outward, the side the angle points to first.
fn cut(angle: f64, boxes: &[Rect]) -> BezPath {
    let (sin, cos) = angle.to_radians().sin_cos();
    // Counterclockwise as seen on a surface whose y runs down.
    let way = Vec2::new(cos, -sin);
    let mut pieces = BezPath::new();
    for way in [way, -way] {
        // The stretches of the half within a box, as distances from the middle.
        let mut within: Vec<[f64; 2]> = (boxes.iter())
            .filter_map(|rect| {
                let mut span = [OPEN, EDGE];
                let sides = [(rect.x0, rect.x1, way.x), (rect.y0, rect.y1, way.y)];
                for (low, high, toward) in sides {
                    if toward == 0.0 {
                        if low > 0.0 || high < 0.0 {
                            return None;
                        }
                        continue;
                    }
                    let [a, b] = [low / toward, high / toward];
                    span = [span[0].max(a.min(b)), span[1].min(a.max(b))];
                }
                (span[0] <= span[1]).then_some(span)
            })
            .collect();
        within.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut from = OPEN;
        for [start, end] in within.into_iter().chain([[EDGE, EDGE]]) {
            if start - from >= PIECE {
                line(
                    &mut pieces,
                    (way * from).to_point(),
                    (way * start).to_point(),
                );
            }
            from = from.max(end);
        }
    }
    pieces
}

/// A reticle with its texts laid out, and the tool's line in pieces: all that [`draw`] needs.
pub struct Laid {
    marks: Marks,
    texts: Vec<TextLine>,
    places: Vec<Option<Point>>,
    line: BezPath,
}

/// A text laid out: its width, and its glyphs from the left end of its baseline.
#[derive(Clone)]
struct TextLine {
    width: f64,
    runs: Vec<Run>,
}

#[derive(Clone)]
struct Run {
    font: FontData,
    size: f32,
    coords: Vec<i16>,
    skew: Option<Affine>,
    glyphs: Vec<Glyph>,
}

impl Laid {
    /// `marks` with their texts in place. `lay` lays a text out in a size, by one weight and font;
    /// it is asked only for what `before` has not.
    pub fn new(
        marks: Marks,
        before: Option<&Laid>,
        mut lay: impl FnMut(&str, f64) -> Layout<BrushIndex>,
    ) -> Laid {
        let held = |word: &Word| {
            let before = before?;
            (before.marks.texts.iter().zip(&before.texts))
                .find(|(held, _)| held.text == word.text && held.size == word.size)
                .map(|(_, line)| line.clone())
        };
        let texts: Vec<TextLine> = (marks.texts.iter())
            .map(|word| held(word).unwrap_or_else(|| TextLine::of(&lay(&word.text, word.size))))
            .collect();
        let widths: Vec<f64> = texts.iter().map(|line| line.width).collect();
        let places = placed(&marks, &widths);
        let line = line_of(&marks, &widths, &places);
        Laid {
            marks,
            texts,
            places,
            line,
        }
    }

    pub fn marks(&self) -> &Marks {
        &self.marks
    }

    /// The texts shown, each with the middle of its baseline.
    #[cfg(any(test, feature = "testing"))]
    pub fn shown(&self) -> Vec<(&str, Point)> {
        (self.marks.texts.iter())
            .zip(&self.texts)
            .zip(&self.places)
            .filter_map(|((word, line), at)| {
                let middle = (*at)? + Vec2::new(line.width / 2.0, 0.0);
                Some((word.text.as_str(), middle))
            })
            .collect()
    }
}

impl TextLine {
    fn of(layout: &Layout<BrushIndex>) -> TextLine {
        let mut runs = Vec::new();
        for item in layout.lines().flat_map(|line| line.items()) {
            let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                continue;
            };
            let run = glyphs.run();
            let skew = run.synthesis().skew();
            let mut x = glyphs.offset();
            runs.push(Run {
                font: run.font().clone(),
                size: run.font_size(),
                coords: (run.normalized_coords().iter())
                    .map(|coord| coord.to_bits())
                    .collect(),
                skew: skew.map(|angle| Affine::skew(f64::from(angle.to_radians().tan()), 0.0)),
                glyphs: (glyphs.glyphs())
                    .map(|glyph| {
                        let at = x + glyph.x;
                        x += glyph.advance;
                        Glyph {
                            id: glyph.id,
                            x: at,
                            y: glyph.y,
                        }
                    })
                    .collect(),
            });
        }
        TextLine {
            width: f64::from(layout.width()),
            runs,
        }
    }
}

/// Draws the reticle, `to` taking the middle of the aim's pixel to its place on a surface at
/// `place` in a window of display scale `display`: the sight's strokes, its ticks on whole device
/// pixels ([`on_pixels`]), the tool's line, the texts. All the white first, then all the color, or
/// one mark's white would cover its neighbor.
pub fn draw(
    painter: &mut Painter<'_>,
    to: Affine,
    place: Point,
    display: f64,
    reticle: &Laid,
    color: Color,
) {
    let origin = place + (to * Point::ORIGIN).to_vec2();
    let sight = on_pixels(reticle, origin, display);
    let outline = Stroke::new(OUTLINE).with_join(Join::Round);
    let text = [Style::Stroke(outline), Style::Fill(Fill::NonZero)];
    for ((width, color), text) in [(WHITE, color::page::LIGHT), (COLORED, color)]
        .iter()
        .zip(text)
    {
        for strokes in [&sight, &reticle.line] {
            if strokes.is_empty() {
                continue;
            }
            painter
                .stroke(strokes, &style(*width), *color)
                .transform(to)
                .draw();
        }
        for (line, at) in reticle.texts.iter().zip(&reticle.places) {
            let Some(at) = at else {
                continue;
            };
            for run in &line.runs {
                painter
                    .glyphs(&run.font, *color)
                    .transform(to * Affine::translate(at.to_vec2()))
                    .glyph_transform(run.skew)
                    .font_size(run.size)
                    .normalized_coords(&run.coords)
                    .draw(&text, &run.glyphs);
            }
        }
    }
}

/// The sight's strokes with each tick of the scale (a stroke from `(x, 0)` straight up) moved to
/// the nearest whole device pixels, the rest as they are. `origin`: the middle of the aim's pixel
/// in the window's logical pixels, its fraction of a device pixel included; `scale`: the display
/// scale. A colored stroke an odd number of device pixels wide gets its middle on a pixel's middle,
/// an even one between two, and its white with it, so that no tick is spread pale over two
/// pixels; none moves more than half a device pixel.
pub fn on_pixels(laid: &Laid, origin: Point, scale: f64) -> BezPath {
    if !scale.is_finite() || scale <= 0.0 {
        return laid.marks.strokes.clone();
    }
    let odd = (COLORED * scale).round().rem_euclid(2.0) == 1.0;
    let snap = |x: f64| {
        let device = (origin.x + x) * scale;
        let whole = if odd {
            (device - 0.5).round() + 0.5
        } else {
            device.round()
        };
        whole / scale - origin.x
    };
    let mut strokes = BezPath::new();
    let mut elements = laid.marks.strokes.elements().iter().peekable();
    while let Some(&element) = elements.next() {
        if let (PathEl::MoveTo(from), Some(PathEl::LineTo(to))) = (element, elements.peek())
            && from.y == 0.0
            && from.x == to.x
            && to.y < 0.0
        {
            let x = snap(from.x);
            strokes.move_to((x, from.y));
            strokes.line_to((x, to.y));
            elements.next();
            continue;
        }
        strokes.push(element);
    }
    strokes
}

/// The distance of two ticks and the length it stands for, its digits and their power of ten: the
/// smallest of 1, 2, 5 times a power of ten with the ticks [`STEP`] apart at least.
fn step_of(scale: f64, unit: Units) -> Option<(f64, u64, i32)> {
    let one = match unit {
        Units::Millimeters => scale,
        Units::Inches => scale * 25.4,
        Units::Points => scale * 25.4 / 72.0,
    };
    if !one.is_finite() || one <= 0.0 {
        return None;
    }
    let power = (STEP / one).log10().floor() as i32;
    [(1, power), (2, power), (5, power), (1, power + 1)]
        .into_iter()
        .map(|(digits, power)| {
            let ten = 10_f64.powi(power.abs());
            let step = one * digits as f64;
            let step = if power < 0 { step / ten } else { step * ten };
            (step, digits, power)
        })
        .find(|(step, ..)| step.is_finite() && *step >= STEP)
}

/// `digits` times that power of ten, with no zeros at the end of a fraction and the decimal sign of
/// the interface's language.
fn decimal(mut digits: u64, mut power: i32) -> String {
    while power < 0 && digits != 0 && digits.is_multiple_of(10) {
        digits /= 10;
        power += 1;
    }
    let places = power.unsigned_abs() as usize;
    if power >= 0 {
        return format!("{digits}{}", "0".repeat(places));
    }
    let text = format!("{digits:0>wide$}", wide = places + 1);
    let (whole, part) = text.split_at(text.len() - places);
    signed(&format!("{whole}.{part}"))
}

/// The curve of the type sizes by a capital's height, where a power of two gives one.
fn type_sizes(marks: &mut Marks, scale: f64, unit: &str) {
    let capital = |size: f64| ifpdf_view_commands::CAPITAL_SHARE * size * scale * 25.4 / 72.0;
    let fits = |times: &f64| (TALLEST..2.0 * TALLEST).contains(&capital(SIZES[0].1 * times));
    let Some(times) = POWERS.into_iter().find(fits) else {
        return;
    };
    let [from, to] = BASE_SIDES.map(|x| Point::new(x, BASE));
    line(&mut marks.strokes, from, to);
    let points = SIZES.map(|(x, size)| Point::new(x, BASE - capital(size * times)));
    let [first, .., last] = points;
    marks.strokes.move_to(first);
    let mut around = vec![first];
    around.extend(points);
    around.push(last);
    for piece in around.windows(4) {
        // Each piece leaves and comes along the chord of the neighbors.
        if let [before, from, to, after] = *piece {
            let leaves = from + (to - before) / 6.0;
            let comes = to - (after - from) / 6.0;
            marks.strokes.curve_to(leaves, comes, to);
        }
    }
    for (point, (_, size)) in points.into_iter().zip(SIZES) {
        line(&mut marks.strokes, point, point - Vec2::new(0.0, TICK));
        marks.texts.push(Word {
            // Halves and quarters of whole numbers: exact.
            text: signed(&(size * times).to_string()),
            size: SIZE_TEXT,
            spot: Spot::Here(point - Vec2::new(0.0, SIZE_OVER)),
        });
    }
    marks.texts.push(Word {
        text: unit.to_string(),
        size: SIZE_UNIT.0,
        spot: Spot::Here(SIZE_UNIT.1),
    });
}

/// The style of the strokes.
fn style(width: f64) -> Stroke {
    Stroke::new(width)
        .with_caps(Cap::Butt)
        .with_join(Join::Round)
}

fn line(strokes: &mut BezPath, from: Point, to: Point) {
    strokes.move_to(from);
    strokes.line_to(to);
}

/// A chevron under its corner, which stands `at` below the aim.
fn chevron(strokes: &mut BezPath, at: f64, (side, down): (f64, f64)) {
    strokes.move_to((-side, at + down));
    strokes.line_to((0.0, at));
    strokes.line_to((side, at + down));
}

/// Whether a chevron's legs with their white stand whole, by the corners of a leg's end.
fn legs_whole(at: f64, (side, down): (f64, f64)) -> bool {
    let leg = Vec2::new(side, down);
    let across = leg.turn_90().normalize() * (WHITE / 2.0);
    [across, -across]
        .into_iter()
        .all(|across| (Vec2::new(0.0, at) + leg + across).hypot() <= WHOLE)
}

/// Whether all four corners are within [`WHOLE`] of the middle, but for the rounding.
fn is_whole(rect: Rect) -> bool {
    let x = rect.x0.abs().max(rect.x1.abs());
    let y = rect.y0.abs().max(rect.y1.abs());
    x.hypot(y) <= WHOLE + 1e-9
}

/// How far a text is to move along the scale, toward the aim, to stand whole.
fn inward(rect: Rect) -> Vec2 {
    let aside = rect.y0.abs().max(rect.y1.abs());
    let room = (WHOLE * WHOLE - aside * aside).max(0.0).sqrt();
    let by = (room - rect.x1).min(0.0) + (-room - rect.x0).max(0.0);
    Vec2::new(by, 0.0)
}

#[cfg(test)]
mod tests {
    use masonry::kurbo::{Line, ParamCurve, ParamCurveNearest, PathEl, PathSeg, Shape, StrokeOpts};

    use super::*;

    const WORDS: [&str; 2] = ["mm", "pt"];
    const UNITS: [Units; 3] = [Units::Millimeters, Units::Inches, Units::Points];
    const SIGHTS: [Sight; 2] = [Sight::Chevron, Sight::Crosshair];

    /// Logical pixels a millimeter where the lens shows `level` times 72 pixels to the inch.
    fn scale_at(level: f64) -> f64 {
        level * 72.0 / 25.4
    }

    /// The straight strokes, each from its foot.
    fn lines(marks: &Marks) -> Vec<Line> {
        (marks.strokes.segments())
            .filter_map(|segment| match segment {
                PathSeg::Line(line) => Some(line),
                _ => None,
            })
            .collect()
    }

    /// The corners of the chevrons, from the top.
    fn corners(marks: &Marks) -> Vec<f64> {
        let legs = lines(marks);
        (legs.windows(2))
            .filter(|legs| legs[0].p1 == legs[1].p0 && legs[0].p1.x == 0.0)
            .map(|legs| legs[0].p1.y)
            .collect()
    }

    /// The ticks of the scale to the right: how far each stands and how high it is.
    fn ticks(marks: &Marks) -> Vec<(f64, f64)> {
        (lines(marks).into_iter())
            .filter(|line| line.p0.y == 0.0 && line.p0.x > 0.0 && line.p1.x == line.p0.x)
            .map(|line| (line.p0.x, -line.p1.y))
            .collect()
    }

    /// The strokes' white as drawn, in straight pieces.
    fn white(strokes: &BezPath) -> Vec<Line> {
        let opts = StrokeOpts::default();
        let outline = masonry::kurbo::stroke(strokes.clone(), &style(WHITE), &opts, 0.001);
        assert_eq!(outline.winding(Point::ZERO), 0, "the aim itself is clear");
        let mut flat = BezPath::new();
        masonry::kurbo::flatten(&outline, 0.001, |el: PathEl| flat.push(el));
        let pieces = flat.segments();
        pieces
            .map(|piece| Line::new(piece.start(), piece.end()))
            .collect()
    }




    #[test]
    fn the_scale_at_every_zoom() {
        let zooms = [0.2, 0.4, 0.8, 1.6, 3.2, 16.0];
        type Row = (f64, &'static [&'static str]);
        let table: [(Units, [Row; 6]); 3] = [
            (
                Units::Millimeters,
                [
                    (11.34, &["25"]),
                    (9.07, &["10"]),
                    (9.07, &["5"]),
                    (9.07, &["2.5"]),
                    (7.26, &["1", "2"]),
                    (9.07, &["0.25"]),
                ],
            ),
            (
                Units::Inches,
                [
                    (11.52, &["1"]),
                    (11.52, &["0.5"]),
                    (11.52, &["0.25"]),
                    (9.22, &["0.1"]),
                    (9.22, &["0.05"]),
                    (9.22, &["0.01"]),
                ],
            ),
            (
                Units::Points,
                [
                    (8.0, &["50", "100"]),
                    (8.0, &["25", "50"]),
                    (6.4, &["10", "20"]),
                    (6.4, &["5", "10"]),
                    (6.4, &["2.5", "5"]),
                    (6.4, &["0.5", "1"]),
                ],
            ),
        ];
        for (unit, rows) in table {
            for (zoom, (step, numbers)) in zooms.into_iter().zip(rows) {
                for sight in SIGHTS {
                    let what = format!("{unit:?} at {zoom}, {sight:?}");
                    let marks = marks(scale_at(4.0 * zoom), unit, sight, None, WORDS);
                    assert!(
                        (marks.step - step).abs() <= 0.0051,
                        "{what}: {}",
                        marks.step
                    );
                    let step = marks.step;
                    let due: Vec<(f64, f64)> = (2..20)
                        .map(|n| (f64::from(n) * step, if n % 5 == 0 { 7.0 } else { 3.5 }))
                        .filter(|(at, _)| *at <= 86.0)
                        .collect();
                    assert_eq!(ticks(&marks), due, "{what}");
                    for way in [1.0, -1.0] {
                        let side: Vec<(&str, f64)> = (marks.texts.iter())
                            .filter_map(|word| match word.spot {
                                Spot::Number { tick, .. } if tick * way > 0.0 => {
                                    Some((word.text.as_str(), tick * way))
                                }
                                _ => None,
                            })
                            .collect();
                        let due: Vec<(&str, f64)> = (numbers.iter().zip([5.0, 10.0]))
                            .map(|(number, steps)| (*number, steps * step))
                            .collect();
                        assert_eq!(side, due, "{what}");
                    }
                    if sight == Sight::Chevron {
                        let due: Vec<f64> = [2.0, 4.0, 6.0].map(|steps| steps * step).into();
                        assert_eq!(corners(&marks)[1..], due, "{what}");
                    }
                }
            }
        }
        let inches = marks(scale_at(4.0), Units::Inches, Sight::Chevron, None, WORDS);
        let step = inches.step;
        assert!((step - 14.4).abs() < 1e-9, "0.05 in");
        assert_eq!(
            corners(&inches)[1..],
            [2.0 * step, 4.0 * step],
            "the third is cut"
        );

        let sizes: [(f64, &[&str]); 8] = [
            (0.05, &[]),
            (0.1, &["96", "80", "64", "48", "32"]),
            (0.2, &["48", "40", "32", "24", "16"]),
            (0.4, &["24", "20", "16", "12", "8"]),
            (0.8, &["12", "10", "8", "6", "4"]),
            (1.6, &["6", "5", "4", "3", "2"]),
            (3.2, &["3", "2.5", "2", "1.5", "1"]),
            (16.0, &[]),
        ];
        for (zoom, sizes) in sizes {
            let marks = marks(
                scale_at(4.0 * zoom),
                Units::Inches,
                Sight::Chevron,
                None,
                WORDS,
            );
            let shown = (marks.texts.iter())
                .filter(|word| matches!(word.spot, Spot::Here(_)))
                .map(|word| word.text.as_str());
            let unit = (!sizes.is_empty()).then_some("pt");
            let due = sizes.iter().copied().chain(unit);
            assert!(shown.eq(due), "at {zoom}: {:?}", marks.texts);
            for (size, x) in sizes.iter().zip([-64.0, -54.0, -43.0, -31.0, -17.0]) {
                // A point of the page is 4 times the zoom's pixels.
                let high = 0.716 * size.parse::<f64>().unwrap() * 4.0 * zoom;
                let mark = lines(&marks).into_iter().find(|line| line.p0.x == x);
                let mark = mark.expect("the size's mark").p0;
                assert!((52.0 - mark.y - high).abs() < 1e-9, "{size} pt at {zoom}");
            }
        }

        // in Russian both kinds of numbers have the comma.
        set_language(Language::RUSSIAN);
        let russian = marks(
            scale_at(4.0 * 3.2),
            Units::Inches,
            Sight::Chevron,
            None,
            WORDS,
        );
        set_language(Language::ENGLISH);
        let numbers: Vec<&str> = (russian.texts.iter())
            .map(|word| word.text.as_str())
            .filter(|text| text.starts_with(|c: char| c.is_ascii_digit()))
            .collect();
        let due = ["0,05", "0,05", "3", "2,5", "2", "1,5", "1"];
        assert_eq!(numbers, due, "{:?}", russian.texts);

        for sight in SIGHTS {
            for wrong in [0.0, -1.0, f64::NAN, f64::INFINITY] {
                let marks = marks(wrong, Units::Millimeters, sight, None, WORDS);
                assert!(marks.texts.is_empty(), "{sight:?} at {wrong}");
                let alone = match sight {
                    Sight::Crosshair => 4,
                    Sight::Chevron => 2,
                };
                assert_eq!(lines(&marks).len(), alone, "{sight:?} at {wrong}");
            }
            for zoom in zooms {
                let marks = marks(scale_at(4.0 * zoom), Units::Points, sight, None, WORDS);
                // What of the white is above 0.5 under the aim, at its sides and over it.
                let nearest = (white(&marks.strokes).into_iter())
                    .filter_map(|piece| {
                        let (a, b) = match piece {
                            Line { p0, p1 } if p0.y <= p1.y => (p0, p1),
                            Line { p0, p1 } => (p1, p0),
                        };
                        let low = 0.5 - 0.01;
                        let part = ((low - a.y) / (b.y - a.y)).clamp(0.0, 1.0);
                        let b = if b.y > low { a.lerp(b, part) } else { b };
                        let near = Line::new(a, b).nearest(Point::ZERO, 1e-9);
                        (a.y <= low).then(|| near.distance_sq.sqrt())
                    })
                    .fold(f64::INFINITY, f64::min);
                assert!(nearest >= 3.0 - 0.01, "{sight:?} at {zoom}: {nearest}");
            }
        }
    }

    /// by widths given, over every zoom: what is shown is whole and no text lies on another;
    /// a number's digits, without the unit, stand on their tick; no side is without one; the unit
    /// is there once; a lower chevron is there or not, never cut.
    #[test]
    fn a_number_stands_on_its_tick() {
        let width = |word: &str, unit: f64| -> f64 {
            let digit = |c: char| match c {
                '0'..='9' => 5.0,
                '.' => 2.5,
                _ => f64::NAN,
            };
            let wide: f64 = word.chars().map(digit).sum();
            if wide.is_nan() { unit } else { wide }
        };
        let shown = |marks: &Marks, unit: f64| -> Vec<(Word, Rect)> {
            let widths: Vec<f64> = (marks.texts.iter())
                .map(|word| width(&word.text, unit))
                .collect();
            let places = placed(marks, &widths);
            assert_eq!(places.len(), marks.texts.len());
            (marks.texts.iter().zip(widths).zip(places))
                .filter_map(|((word, width), at)| {
                    let (at, size) = (at?, word.size);
                    let rect = Rect::new(at.x, at.y - 0.72 * size, at.x + width, at.y + 0.2 * size);
                    Some((word.clone(), rect))
                })
                .collect()
        };
        // From 5 % at 2 times to the largest level, 64, by equal shares.
        let (least, most) = (0.1_f64, 64.0_f64);
        for n in 0..=500 {
            let level = least * (most / least).powf(f64::from(n) / 500.0);
            for (unit, sight) in UNITS.iter().flat_map(|unit| SIGHTS.map(|s| (*unit, s))) {
                let marks = marks(scale_at(level), unit, sight, None, WORDS);
                let half = marks.step / 2.0;
                for word in [15.0, 23.0] {
                    let what = format!("{unit:?}, {sight:?} at {level}, the unit {word} wide");
                    let shown = shown(&marks, word);
                    for (n, (word, rect)) in shown.iter().enumerate() {
                        let corner = Vec2::new(
                            rect.x0.abs().max(rect.x1.abs()),
                            rect.y0.abs().max(rect.y1.abs()),
                        );
                        assert!(corner.hypot() <= 86.0 + 1e-6, "{what}: {word:?} is cut");
                        for (other, on) in &shown[n + 1..] {
                            let over = rect.intersect(*on);
                            assert!(
                                over.width() <= 1e-6 || over.height() <= 1e-6,
                                "{what}: {word:?} on {other:?}"
                            );
                        }
                        if let Spot::Number { tick, .. } = word.spot {
                            let off = (tick - rect.center().x) * tick.signum();
                            assert!((-1e-6..half).contains(&off), "{what}: {word:?} {off} off");
                        }
                    }
                    for way in [1.0, -1.0] {
                        let on = |word: &Word| matches!(word.spot, Spot::Number { tick, .. } if tick * way > 0.0);
                        assert!(
                            shown.iter().any(|(word, _)| on(word)),
                            "{what}: a bare side"
                        );
                    }
                    let units = shown.iter().filter(|(word, _)| word.spot == Spot::Unit);
                    assert_eq!(units.count(), 1, "{what}");
                }
                if sight == Sight::Chevron {
                    let lower = corners(&marks).split_off(1);
                    assert!(lower.len() >= 2, "{unit:?} at {level}: {lower:?}");
                    let mut strokes = BezPath::new();
                    for at in lower {
                        chevron(&mut strokes, at, LOWER_LEGS);
                    }
                    let far = white(&strokes)
                        .into_iter()
                        .map(|line| line.p0.to_vec2().hypot());
                    let far = far.fold(0.0, f64::max);
                    assert!(
                        far <= 86.0 + 0.01,
                        "{unit:?} at {level}: a chevron at {far}"
                    );
                }
            }
        }
        for sight in SIGHTS {
            let numbers = |zoom: f64| -> Vec<String> {
                let marks = marks(scale_at(4.0 * zoom), Units::Points, sight, None, WORDS);
                let right =
                    |word: &Word| matches!(word.spot, Spot::Number { tick, .. } if tick > 0.0);
                (shown(&marks, 15.0).into_iter())
                    .filter(|(word, _)| right(word))
                    .map(|(word, _)| word.text)
                    .collect()
            };
            assert_eq!(numbers(0.8), ["10", "20"], "{sight:?}");
            assert_eq!(numbers(0.2), ["50"], "{sight:?}: the 100 would be cut");
        }
    }








    #[test]
    fn the_line_over_the_sight() {
        let width = |word: &Word| -> f64 {
            let digit = |c: char| match c {
                '0'..='9' => 5.0,
                '.' => 2.5,
                _ => f64::NAN,
            };
            let wide: f64 = word.text.chars().map(digit).sum();
            if wide.is_nan() { 15.0 } else { wide }
        };
        // Each piece by its ends' distances from the aim along the angle's way.
        let along = |angle: f64, line: &BezPath| -> Vec<(f64, f64)> {
            let (sin, cos) = f64::to_radians(angle).sin_cos();
            let way = Vec2::new(cos, -sin);
            (line.segments())
                .map(|piece| [piece.start(), piece.end()].map(|end| end.to_vec2().dot(way)))
                .map(|[from, to]| (from, to))
                .collect()
        };
        let near = |got: &[(f64, f64)], want: &[(f64, f64)]| {
            got.len() == want.len()
                && (got.iter().zip(want))
                    .all(|(a, b)| (a.0 - b.0).abs() <= 1e-9 && (a.1 - b.1).abs() <= 1e-9)
        };
        let whole = [(20.0, 90.0), (-20.0, -90.0)];
        let angles = [0.0, 90.0].into_iter();
        let angles = angles.chain((0..20).map(|n| 3.0 + 9.0 * f64::from(n)));
        let angles: Vec<f64> = angles.collect();
        for n in 0..30 {
            let level = 0.1 * 640_f64.powf(f64::from(n) / 29.0);
            for sight in SIGHTS {
                let of =
                    |line: Option<f64>| marks(scale_at(level), Units::Points, sight, line, WORDS);
                let without = of(None);
                let widths: Vec<f64> = without.texts.iter().map(width).collect();
                let places = placed(&without, &widths);
                let what = format!("{sight:?} at {level}");
                // (a): the angle is only kept.
                let with = of(Some(24.0));
                let bare = Marks {
                    line: None,
                    ..with.clone()
                };
                assert_eq!(bare, without, "{what}");
                assert_eq!(placed(&with, &widths), places, "{what}");
                let shown: Vec<Rect> = (without.texts.iter().zip(&widths).zip(&places))
                    .filter_map(|((word, width), at)| {
                        let (at, size) = ((*at)?, word.size);
                        let rect =
                            Rect::new(at.x, at.y - 0.72 * size, at.x + width, at.y + 0.2 * size);
                        Some(rect)
                    })
                    .collect();
                for &angle in &angles {
                    let what = format!("{what}, {angle}");
                    let line = line_of(&of(Some(angle)), &widths, &places);
                    let (sin, cos) = f64::to_radians(angle).sin_cos();
                    for piece in line.segments() {
                        let piece = Line::new(piece.start(), piece.end());
                        for end in [piece.p0, piece.p1] {
                            // (b): across the line through the aim, nothing.
                            let off = end.x * sin + end.y * cos;
                            assert!(off.abs() <= 1e-9, "{what}: {end:?} off the line");
                            // Counterclockwise: above the aim it leans right under 90, left
                            // over it.
                            if end.y < 0.0 && angle != 0.0 && angle != 90.0 {
                                let right = end.x > 0.0;
                                assert_eq!(right, angle < 90.0, "{what}: {end:?} clockwise");
                            }
                            // (c)
                            let far = end.to_vec2().hypot();
                            let within = (20.0 - 1e-9..=90.0 + 1e-9).contains(&far);
                            assert!(within, "{what}: {end:?} at {far}");
                        }
                        assert!(piece.length() >= 3.0 - 1e-9, "{what}: {piece:?}");
                        // (d): by points 0.1 apart.
                        let steps = (piece.length() / 0.1).ceil();
                        for k in 0..=steps as u32 {
                            let p = piece.eval(f64::from(k) / steps);
                            for rect in &shown {
                                let x = (rect.x0 - p.x).max(p.x - rect.x1).max(0.0);
                                let y = (rect.y0 - p.y).max(p.y - rect.y1).max(0.0);
                                let apart = x.hypot(y);
                                assert!(apart >= 3.0 - 1e-6, "{what}: {p:?} {apart} off {rect:?}");
                            }
                        }
                    }
                    // (e)
                    let got = along(angle, &line);
                    let want: Vec<(f64, f64)> = match (sight, angle == 0.0) {
                        (Sight::Chevron, true) => {
                            let capital = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0]
                                .map(|times| 0.716 * 12.0 * times * level)
                                .into_iter()
                                .find(|capital| (20.0..40.0).contains(capital));
                            if capital.is_some_and(|capital| capital >= 38.1) {
                                vec![(20.0, 90.0), (-20.0, -56.0), (-72.0, -90.0)]
                            } else {
                                whole.into()
                            }
                        }
                        _ if angle == 0.0 || angle == 90.0 => whole.into(),
                        _ => continue,
                    };
                    assert!(near(&got, &want), "{what}: {got:?}");
                }
            }
        }
        let across = |from: f64, to: f64| Rect::new(from, -5.0, to, 5.0);
        // The boxes, and the pieces left as above.
        type Row<'a> = (&'a [Rect], &'a [(f64, f64)]);
        let table: [Row; 4] = [
            (&[], &whole),
            (
                &[across(40.0, 50.0)],
                &[(20.0, 40.0), (50.0, 90.0), (-20.0, -90.0)],
            ),
            (
                &[across(40.0, 50.0), across(52.0, 60.0)],
                &[(20.0, 40.0), (60.0, 90.0), (-20.0, -90.0)],
            ),
            (
                &[
                    Rect::new(40.0, 5.0, 50.0, 10.0),
                    Rect::new(-15.0, -15.0, 15.0, 15.0),
                ],
                &whole,
            ),
        ];
        for (boxes, want) in table {
            assert_eq!(along(0.0, &cut(0.0, boxes)), want, "{boxes:?}");
        }
    }

    /// at display scale 1 and 2, the aim's middle at 0, 0.3 and 0.5 of a
    /// device pixel, at 80 % and at 160 % at 4 times: every tick of the scale stands on whole
    /// device pixels, the colored stroke's middle at a pixel's middle where its width in device
    /// pixels is odd and between two where even, at most half a device pixel from its true place,
    /// as high as before; every other stroke as it was.
    #[test]
    fn the_ticks_on_device_pixels() {
        let segments = |strokes: &BezPath| -> Vec<Line> {
            (strokes.segments())
                .map(|segment| Line::new(segment.start(), segment.end()))
                .collect()
        };
        for level in [0.8, 1.6] {
            let scale = scale_at(level * 4.0);
            let laid = Laid {
                marks: marks(scale, Units::Millimeters, Sight::Chevron, None, WORDS),
                texts: Vec::new(),
                places: Vec::new(),
                line: BezPath::new(),
            };
            let true_ones = segments(&laid.marks.strokes);
            for display in [1.0, 2.0] {
                let odd = display == 1.0;
                for fraction in [0.0, 0.3, 0.5] {
                    let origin = Point::new(200.0, 120.0) + Vec2::splat(fraction / display);
                    let seen = format!("{level} at display {display}, origin {fraction}");
                    let snapped = segments(&on_pixels(&laid, origin, display));
                    assert_eq!(snapped.len(), true_ones.len(), "{seen}");
                    let mut ticks = 0;
                    for (was, now) in true_ones.iter().zip(&snapped) {
                        let tick = was.p0.y == 0.0 && was.p1.x == was.p0.x && was.p1.y < 0.0;
                        if !tick {
                            assert_eq!(was, now, "{seen}");
                            continue;
                        }
                        ticks += 1;
                        assert_eq!((now.p0.x, now.p0.y, now.p1.y), (now.p1.x, 0.0, was.p1.y));
                        let device = (origin.x + now.p0.x) * display;
                        let middle = if odd { device - 0.5 } else { device };
                        assert!((middle - middle.round()).abs() < 1e-9, "{seen}: {now:?}");
                        let moved = (now.p0.x - was.p0.x).abs() * display;
                        assert!(moved <= 0.5 + 1e-9, "{seen}: {was:?} by {moved}");
                    }
                    assert!(ticks >= 4, "{seen}: {ticks} ticks");
                }
            }
        }
    }
}
