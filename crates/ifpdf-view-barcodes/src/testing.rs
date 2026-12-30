//! The test codes of `testdata/codes.txt`, whose modules another program made, and a painter
//! of plates that paints as the engine does, every pixel a shape touches; for the tests of this
//! crate and of the crates over it (feature `testing`).

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::{Bits, Code, DARK, SIDE, Type, Verdict};

/// A code of the file.
#[derive(Clone)]
pub struct Sample {
    pub kind: Type,
    pub text: String,
    pub add_on: Option<String>,
    pub verdict: Verdict,
    pub modules: Modules,
}

#[derive(Clone)]
pub enum Modules {
    /// Bars and spaces in turn, from a bar, in modules.
    Bars(Vec<f64>),
    /// Rows from the top, true is dark.
    Cells(Vec<Vec<bool>>),
}

/// A wide element of the codes of two widths, in modules.
pub const WIDE: f64 = 2.5;

/// All codes of the file, in its order.
pub fn codes() -> Vec<Sample> {
    parse(include_str!("../testdata/codes.txt"))
}

/// The QR code of version 1 of `testdata/codes-light-edge.txt`, its row 0 light from column 8 to
/// 12.
pub fn light_edge() -> Sample {
    parse(include_str!("../testdata/codes-light-edge.txt")).remove(0)
}

fn parse(file: &str) -> Vec<Sample> {
    file.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let [kind, text, add_on, check, modules] = fields[..] else {
                unreachable!("five fields a line");
            };
            let kind = match kind {
                "ean13" => Type::Ean13,
                "ean8" => Type::Ean8,
                "upca" => Type::UpcA,
                "upce" => Type::UpcE,
                "itf14" => Type::Itf14,
                "itf" => Type::Itf,
                "code128" => Type::Code128,
                "gs1-128" => Type::Gs1_128,
                "code39" => Type::Code39,
                "dm" => Type::DataMatrix,
                "gs1-dm" => Type::Gs1DataMatrix,
                "qr" => Type::Qr,
                "gs1-qr" => Type::Gs1Qr,
                other => unreachable!("no type {other}"),
            };
            Sample {
                kind,
                text: plain(text),
                add_on: (add_on != "-").then(|| add_on.to_string()),
                verdict: match check.split_once('>') {
                    Some((found, expected)) => Verdict::Wrong {
                        found: found.to_string(),
                        expected: expected.to_string(),
                    },
                    None if check == "right" => Verdict::Right,
                    None => Verdict::None,
                },
                modules: if crate::find::is_linear(kind) {
                    let width = |element| match element {
                        'n' => 1.0,
                        'w' => WIDE,
                        digit => f64::from(digit.to_digit(10).unwrap()),
                    };
                    Modules::Bars(modules.chars().map(width).collect())
                } else {
                    let row = |row: &str| row.chars().map(|cell| cell == '1').collect();
                    Modules::Cells(modules.split('/').map(row).collect())
                },
            }
        })
        .collect()
}

/// The code of the file with this content, the first one.
pub fn code(text: &str) -> Sample {
    let found = codes().into_iter().find(|sample| sample.text == text);
    found.unwrap()
}

/// A linear code damaged: a dark stripe `modules` wide over its whole height, from 40 % of its
/// length on.
pub fn smeared(sample: &Sample, modules: f64) -> Sample {
    let Modules::Bars(widths) = &sample.modules else {
        unreachable!("a linear code");
    };
    let from = 0.4 * widths.iter().sum::<f64>();
    let mut bars = vec![[from, from + modules]];
    let mut at = 0.0;
    for (index, width) in widths.iter().enumerate() {
        if index % 2 == 0 {
            bars.push([at, at + width]);
        }
        at += width;
    }
    bars.sort_by(|one, other| one[0].total_cmp(&other[0]));
    let mut joined: Vec<[f64; 2]> = Vec::new();
    for [from, to] in bars {
        match joined.last_mut() {
            Some(last) if from <= last[1] => last[1] = last[1].max(to),
            _ => joined.push([from, to]),
        }
    }
    let gaps = joined.windows(2).map(|two| two[1][0] - two[0][1]);
    let gaps = gaps.map(Some).chain([None]);
    let widths = joined.iter().zip(gaps);
    let widths = widths.flat_map(|([from, to], gap)| std::iter::once(to - from).chain(gap));
    Sample {
        modules: Modules::Bars(widths.collect()),
        ..sample.clone()
    }
}

/// An EAN-13, UPC-A or EAN-8 of these digits, its check digit with them, its characters 1,
/// 2, 7 and 8 with their bars and spaces moved by 1/13 module as GS1 Table 5-10 asks.
///
pub fn ean(kind: Type, text: &str) -> Sample {
    let elements = crate::linear::elements(kind, text, &[]).unwrap();
    let widths = elements
        .iter()
        .map(|element| element.modules(0.0))
        .collect();
    Sample {
        kind,
        text: text.to_string(),
        add_on: None,
        verdict: crate::linear::check_digit(text),
        modules: Modules::Bars(widths),
    }
}

/// A block on its own plate: `size` millimeters, `apart` millimeters from the side of `rect` (a
/// code's `[x0, y0, x1, y1]` as [`draw`] gives it, in millimeters) that `side` names, across
/// from that side's middle; 0 left, 1 top, 2 right, 3 bottom of the plate.
pub fn beside(rect: [f64; 4], side: usize, apart: f64, [wide, high]: [f64; 2]) -> [f64; 4] {
    let [x0, y0, x1, y1] = rect;
    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    match side {
        0 => [
            x0 - apart - wide,
            my - high / 2.0,
            x0 - apart,
            my + high / 2.0,
        ],
        1 => [
            mx - wide / 2.0,
            y0 - apart - high,
            mx + wide / 2.0,
            y0 - apart,
        ],
        2 => [
            x1 + apart,
            my - high / 2.0,
            x1 + apart + wide,
            my + high / 2.0,
        ],
        _ => [
            mx - wide / 2.0,
            y1 + apart,
            mx + wide / 2.0,
            y1 + apart + high,
        ],
    }
}

/// A block beside the code drawn `how`, turned with it: `size` millimeters, `apart` millimeters
/// from the side of the code upright that `side` names as in [`beside`], its corners on the plate
/// in millimeters, for [`Plate::fill_turned`].
pub fn block(sample: &Sample, how: &How, side: usize, apart: f64, size: [f64; 2]) -> [[f64; 2]; 4] {
    let (wide, high) = extent(sample, how);
    let [x0, y0, x1, y1] = beside([0.0, 0.0, wide, high], side, apart, size);
    let quarter = |[x, y]: [f64; 2]| {
        let [x0, y0, ..] = placed([x, y, x, y], [wide, high], how);
        [x0, y0]
    };
    let turned = if how.turns.is_multiple_of(2) {
        [wide, high]
    } else {
        [high, wide]
    };
    let (turn, _) = turner(turned, how);
    [[x0, y1], [x0, y0], [x1, y0], [x1, y1]].map(|corner| turn(quarter(corner)))
}

/// The code's width and height upright, in millimeters.
fn extent(sample: &Sample, how: &How) -> (f64, f64) {
    match &sample.modules {
        Modules::Bars(widths) => (widths.iter().sum::<f64>() * how.module, how.height),
        Modules::Cells(rows) => (
            rows[0].len() as f64 * how.module,
            rows.len() as f64 * how.module,
        ),
    }
}

/// The code of two widths with its wide elements of `ratio` modules, for the file's [`WIDE`].
pub fn wide(sample: &Sample, ratio: f64) -> Sample {
    let Modules::Bars(widths) = &sample.modules else {
        unreachable!("a linear code");
    };
    let widths = widths
        .iter()
        .map(|width| if *width > 1.0 { ratio } else { *width })
        .collect();
    Sample {
        modules: Modules::Bars(widths),
        ..sample.clone()
    }
}

/// The linear code as a picture of `ppi` in the file has it, its module `module` millimeters: every
/// edge on the nearest whole pixel of the picture, the first `offset` pixels past one.
pub fn pictured(sample: &Sample, module: f64, ppi: f64, offset: f64) -> Sample {
    let Modules::Bars(widths) = &sample.modules else {
        unreachable!("a linear code");
    };
    let pixels = module * ppi / 25.4;
    let mut at = offset;
    let widths = widths.iter().map(|width| {
        let from = at.round();
        at += width * pixels;
        (at.round() - from) / pixels
    });
    Sample {
        modules: Modules::Bars(widths.collect()),
        ..sample.clone()
    }
}



pub fn ten() -> Sample {
    let sample = code("0123456789ABCDEFGHIJ");
    let Modules::Bars(widths) = &sample.modules else {
        unreachable!("a linear code");
    };
    // A character is nine elements and the gap after it: the start `*` and its gap, the first ten
    // characters, the stop `*`.
    let cut = [&widths[..110], &widths[210..]].concat();
    let sample = Sample {
        text: "0123456789".to_string(),
        modules: Modules::Bars(cut),
        ..sample.clone()
    };
    wide(&sample, 3.0)
}

/// A Pharmacode of `value`, its thin bar, thick bar and gap `[thin, thick, gap]` millimeters wide,
/// and how to draw it: its bars come by PG's weights, from
/// the lowest position up an odd value giving a thin bar and an even one a thick bar, the lowest at
/// the right. Its bars are 8 mm high (PG's standard) and stand 6 mm from the plate's sides (PG's
/// free zone on labels) where the plate leaves 6 mm beyond them; `angle` degrees clockwise, and
/// moved `offset` millimeters along it.
pub fn pharmacode(
    value: u32,
    [thin, thick, gap]: [f64; 3],
    angle: f64,
    offset: f64,
) -> (Sample, How) {
    let mut bars = Vec::new();
    let mut left = value;
    while left > 0 {
        let even = left.is_multiple_of(2);
        bars.push(if even { thick } else { thin });
        left = (left - if even { 2 } else { 1 }) / 2;
    }
    let mut widths = Vec::new();
    for bar in bars.into_iter().rev() {
        if !widths.is_empty() {
            widths.push(gap);
        }
        widths.push(bar);
    }
    let sample = Sample {
        kind: Type::Pharmacode,
        text: value.to_string(),
        add_on: None,
        verdict: Verdict::None,
        modules: Modules::Bars(widths),
    };
    let (sin, cos) = angle.to_radians().sin_cos();
    let how = How {
        at: [6.0 + offset * cos, 6.0 + offset * sin],
        module: 1.0,
        height: 8.0,
        angle,
        ..How::default()
    };
    (sample, how)
}

/// A code as read, of `kind` and `text`, its corners pixels of the plate from its own lower left
/// one, clockwise; its module a pixel, its check none: for the crates over this one that tell a
/// code with no plate read.
pub fn read_code(kind: Type, text: &str, corners: [[f64; 2]; 4]) -> Code {
    Code {
        kind,
        text: text.to_string(),
        add_on: None,
        verdict: Verdict::None,
        corners,
        light: false,
        module: 1.0,
        gain: 0.0,
        tight: false,
    }
}

fn plain(text: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hex = [bytes.next().unwrap(), bytes.next().unwrap()];
            let hex = std::str::from_utf8(&hex).unwrap();
            out.push(u8::from_str_radix(hex, 16).unwrap());
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).unwrap()
}

/// How a code is drawn. Lengths are in millimeters.
#[derive(Clone, Copy)]
pub struct How {
    /// The upper left corner of the code as it stands on the plate.
    pub at: [f64; 2],
    pub module: f64,
    /// The height of the bars; a matrix code has its own.
    pub height: f64,
    /// Quarter turns clockwise.
    pub turns: u8,
    /// Degrees clockwise beyond the quarter turns, about the code's middle; `at` is then the upper
    /// left corner of the rectangle around it.
    pub angle: f64,
    /// Seen from behind.
    pub mirrored: bool,
    /// Dark ground first, 3 mm around, then the bars left open in it.
    pub light: bool,
    /// Taken from every bar, half at each side; from every row of a matrix code, below. Less
    /// than 0: wider.
    pub reduction: f64,
    /// How much lower the guard bars of EAN and UPC reach than the others (GS1, 5.2.3.2).
    pub guards: f64,
}

impl Default for How {
    fn default() -> Self {
        Self {
            at: [5.0, 5.0],
            module: 0.264,
            height: 8.0,
            turns: 0,
            angle: 0.0,
            mirrored: false,
            light: false,
            reduction: 0.0,
            guards: 0.0,
        }
    }
}

/// One plate, 255 full ink.
pub struct Plate {
    pub width: u32,
    pub height: u32,
    pub ppi: f64,
    pub samples: Vec<u8>,
}

impl Plate {
    /// An empty plate of this size in millimeters.
    pub fn new([width, height]: [f64; 2], ppi: f64) -> Self {
        let pixels = |size: f64| (size * ppi / 25.4).ceil() as u32;
        let (width, height) = (pixels(width), pixels(height));
        Self {
            width,
            height,
            ppi,
            samples: vec![0; width as usize * height as usize],
        }
    }

    /// Paints every pixel the rectangle `[x0, y0, x1, y1]` in millimeters touches.
    pub fn fill(&mut self, rect: [f64; 4], value: u8) {
        let [x0, y0, x1, y1] = rect.map(|place| place * self.ppi / 25.4);
        // A hair less than a pixel is no touch: the sums above are not exact.
        let from = |place: f64| (place + 1e-6).floor().max(0.0) as usize;
        let to = |place: f64, size: u32| (place - 1e-6).ceil().clamp(0.0, f64::from(size)) as usize;
        let (left, right) = (from(x0), to(x1, self.width));
        if left >= right {
            return;
        }
        for row in from(y0)..to(y1, self.height) {
            let start = row * self.width as usize;
            self.samples[start + left..start + right].fill(value);
        }
    }

    /// Paints every pixel the shape of four corners in millimeters touches, a rectangle turned:
    /// by the separating axes of the pixel's square and the shape, as the engine paints.
    pub fn fill_turned(&mut self, corners: [[f64; 2]; 4], value: u8) {
        let corners = corners.map(|corner| corner.map(|place| place * self.ppi / 25.4));
        // A hair less than a pixel is no touch, as in `fill`.
        let hair = 1e-6;
        let (xs, ys) = (corners.map(|[x, _]| x), corners.map(|[_, y]| y));
        let low = |sides: [f64; 4]| sides.into_iter().fold(f64::INFINITY, f64::min);
        let high = |sides: [f64; 4]| sides.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let (left, right) = ((low(xs) + hair).floor().max(0.0), (high(xs) - hair).ceil());
        let (top, bottom) = ((low(ys) + hair).floor().max(0.0), (high(ys) - hair).ceil());
        let (right, bottom) = (
            right.min(f64::from(self.width)) as usize,
            bottom.min(f64::from(self.height)) as usize,
        );
        // The shape's own axes, the normals of its sides, and its extent along each.
        let axes: [([f64; 2], f64, f64); 4] = std::array::from_fn(|index| {
            let ([ax, ay], [bx, by]) = (corners[index], corners[(index + 1) % 4]);
            let normal = [ay - by, bx - ax];
            let along = corners.map(|[x, y]| x * normal[0] + y * normal[1]);
            (normal, low(along), high(along))
        });
        for row in top as usize..bottom {
            // Only the columns that may touch, by each axis along the row, a column more each
            // side for the rounding: the test below decides; this only spares the debug build
            // the rest of the rectangle around a thin turned bar.
            let y = row as f64;
            let (mut first, mut last) = (left, right as f64);
            for ([nx, ny], from, to) in &axes {
                if nx.abs() < 1e-9 {
                    continue;
                }
                let half = (nx.abs() + ny.abs()) / 2.0;
                let base = (y + 0.5) * ny;
                let [one, other] = [from - half - base, to + half - base].map(|at| at / nx - 0.5);
                first = first.max((one.min(other)).floor() - 1.0);
                last = last.min((one.max(other)).ceil() + 2.0);
            }
            let columns = first.max(left) as usize..(last.max(first).min(right as f64) as usize);
            for column in columns {
                let x = column as f64;
                // By index, not by a closure: the tests' debug build calls each.
                let (mut index, mut apart) = (0, false);
                while index < axes.len() && !apart {
                    let ([nx, ny], from, to) = axes[index];
                    let middle = (x + 0.5) * nx + (y + 0.5) * ny;
                    let half = (nx.abs() + ny.abs()) / 2.0;
                    let reach = hair * nx.hypot(ny);
                    apart = middle + half <= from + reach || middle - half >= to - reach;
                    index += 1;
                }
                if !apart {
                    self.samples[row * self.width as usize + column] = value;
                }
            }
        }
    }

    /// The plate as bits; the tiles for which `missing` says so are not drawn.
    pub fn bits(&self, missing: impl Fn(u32, u32) -> bool) -> Bits {
        self.bits_dark_from(DARK, missing)
    }

    /// `bits`, dark from the sample `dark` on.
    pub fn bits_dark_from(&self, dark: u8, missing: impl Fn(u32, u32) -> bool) -> Bits {
        let mut bits = Bits::dark_from(self.width, self.height, dark);
        for row in 0..self.height.div_ceil(SIDE) {
            for column in 0..self.width.div_ceil(SIDE) {
                if !missing(column, row) {
                    let start = (row * SIDE) as usize * self.width as usize;
                    let samples = &self.samples[start + (column * SIDE) as usize..];
                    bits.set_tile(column, row, samples, self.width as usize);
                }
            }
        }
        bits
    }
}

/// Draws the code and gives the rectangle it stands in, the add-on with it, `[x0, y0, x1, y1]` in
/// millimeters.
pub fn draw(plate: &mut Plate, sample: &Sample, how: &How) -> [f64; 4] {
    // The shapes of the code upright, its upper left corner at 0.
    let mut shapes: Vec<[f64; 4]> = Vec::new();
    let half = how.reduction / 2.0;
    let (wide, high) = match &sample.modules {
        Modules::Bars(widths) => {
            let guards = crate::linear::guard_bars(sample.kind);
            let mut at = 0.0;
            for (index, width) in widths.iter().enumerate() {
                let next = at + width * how.module;
                if index % 2 == 0 {
                    let low = how.height
                        + if guards.contains(&index) {
                            how.guards
                        } else {
                            0.0
                        };
                    shapes.push([at + half, 0.0, next - half, low]);
                }
                at = next;
            }
            (at, how.height)
        }
        Modules::Cells(rows) => {
            for (y, row) in rows.iter().enumerate() {
                let y = y as f64 * how.module;
                let mut x = 0;
                while x < row.len() {
                    let run = row[x..].iter().take_while(|cell| **cell == row[x]).count();
                    if row[x] {
                        let (from, to) = (x as f64 * how.module, (x + run) as f64 * how.module);
                        shapes.push([from, y, to, y + how.module - how.reduction]);
                    }
                    x += run;
                }
            }
            (
                rows[0].len() as f64 * how.module,
                rows.len() as f64 * how.module,
            )
        }
    };
    let [left, top] = how.at;
    let (width, height) = if how.turns.is_multiple_of(2) {
        (wide, high)
    } else {
        (high, wide)
    };
    if how.angle != 0.0 {
        return draw_turned(plate, shapes, [wide, high], [width, height], how);
    }
    let frame = [left, top, left + width, top + height];
    if how.light {
        let around = [left - 3.0, top - 3.0, frame[2] + 3.0, frame[3] + 3.0];
        plate.fill(around, 255);
    }
    for shape in shapes {
        let [x0, y0, x1, y1] = placed(shape, [wide, high], how);
        let rect = [left + x0, top + y0, left + x1, top + y1];
        plate.fill(rect, if how.light { 0 } else { 255 });
    }
    frame
}

/// A shape of the code upright, `[x0, y0, x1, y1]` from its upper left corner, after the quarter
/// turns and the mirror of `how`.
fn placed(shape: [f64; 4], [wide, high]: [f64; 2], how: &How) -> [f64; 4] {
    let [x0, y0, x1, y1] = shape;
    let (x0, x1) = if how.mirrored {
        (wide - x1, wide - x0)
    } else {
        (x0, x1)
    };
    match how.turns % 4 {
        0 => [x0, y0, x1, y1],
        1 => [high - y1, x0, high - y0, x1],
        2 => [wide - x1, high - y1, wide - x0, high - y0],
        _ => [y0, wide - x1, y1, wide - x0],
    }
}

/// Where a point of the code after its quarter turns stands on the plate, turned by `how.angle`
/// about its middle, and the rectangle around the code turned.
fn turner(size: [f64; 2], how: &How) -> (impl Fn([f64; 2]) -> [f64; 2], [f64; 4]) {
    let [width, height] = size;
    let (sin, cos) = how.angle.to_radians().sin_cos();
    let half = [
        (width * cos.abs() + height * sin.abs()) / 2.0,
        (width * sin.abs() + height * cos.abs()) / 2.0,
    ];
    let [left, top] = how.at;
    let middle = [left + half[0], top + half[1]];
    let turn = move |[x, y]: [f64; 2]| {
        let (x, y) = (x - width / 2.0, y - height / 2.0);
        // Clockwise as the plate is seen, its y downward.
        [middle[0] + x * cos - y * sin, middle[1] + x * sin + y * cos]
    };
    let frame = [left, top, middle[0] + half[0], middle[1] + half[1]];
    (turn, frame)
}

fn draw_turned(
    plate: &mut Plate,
    shapes: Vec<[f64; 4]>,
    upright: [f64; 2],
    size: [f64; 2],
    how: &How,
) -> [f64; 4] {
    let (turn, frame) = turner(size, how);
    let corners = |[x0, y0, x1, y1]: [f64; 4]| [[x0, y1], [x0, y0], [x1, y0], [x1, y1]].map(&turn);
    if how.light {
        plate.fill_turned(corners([-3.0, -3.0, size[0] + 3.0, size[1] + 3.0]), 255);
    }
    for shape in shapes {
        let value = if how.light { 0 } else { 255 };
        plate.fill_turned(corners(placed(shape, upright, how)), value);
    }
    frame
}

/// The corners of a code as drawn, not mirrored, in millimeters: from its own lower left,
/// clockwise, as `Code::corners` gives them; an add-on is part of its rectangle.
pub fn corners(sample: &Sample, how: &How) -> [[f64; 2]; 4] {
    let (wide, high) = extent(sample, how);
    let size = if how.turns.is_multiple_of(2) {
        [wide, high]
    } else {
        [high, wide]
    };
    let upright = [[0.0, high], [0.0, 0.0], [wide, 0.0], [wide, high]];
    let quarter = |[x, y]: [f64; 2]| {
        let [x0, y0, ..] = placed([x, y, x, y], [wide, high], how);
        [x0, y0]
    };
    let (turn, _) = turner(size, how);
    upright.map(|corner| turn(quarter(corner)))
}
