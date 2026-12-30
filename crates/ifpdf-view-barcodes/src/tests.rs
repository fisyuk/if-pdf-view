


use crate::find::{Field, settle};
use crate::gs1::{Part, parts_in};
use crate::matrix::bounds;
use crate::testing::{
    How, Modules, Plate, Sample, block, code, codes, corners, draw, light_edge, pharmacode,
    pictured, read_code, smeared, ten,
};
use crate::zones::{STRAIGHT, Sums, smooth, sums};
use crate::{
    Answer, Bits, Code, Page, Place, Turned, Type, Verdict, both, read, read_turned, reversed,
    together,
};

const MM: f64 = 25.4;

fn all(bits: &Bits, ppi: f64) -> Answer {
    let area = [0, 0, bits.width(), bits.height()];
    read_area(bits, area, ppi)
}

/// A frame the user draws, on a page whose plates are not given.
const FRAME: Page<'static> = Page {
    plates: &[],
    frame: true,
};

/// What the session reads of an area in a frame: straight, then turned,
/// the codes together.
fn read_area(bits: &Bits, area: [u32; 4], ppi: f64) -> Answer {
    read_among(bits, FRAME, area, ppi)
}

/// `read_area` of a plate on `page`.
fn read_among(bits: &Bits, page: Page<'_>, area: [u32; 4], ppi: f64) -> Answer {
    let answer = read(bits, page, area, ppi, &|| false).unwrap();
    let turned = read_turned(
        bits,
        page,
        area,
        ppi,
        &answer.turned,
        &answer.codes,
        &|| false,
    )
    .unwrap();
    both(answer, turned)
}

/// The size of a code on the plate, and a plate that leaves 5 mm and more around it.
fn alone(sample: &Sample, how: &How, ppi: f64) -> (Plate, [f64; 4]) {
    let (wide, high) = match &sample.modules {
        Modules::Bars(widths) => (widths.iter().sum::<f64>() * how.module, how.height),
        Modules::Cells(rows) => (
            rows[0].len() as f64 * how.module,
            rows.len() as f64 * how.module,
        ),
    };
    let size = if how.turns.is_multiple_of(2) {
        [wide, high]
    } else {
        [high, wide]
    };
    let [left, top] = how.at;
    let mut plate = Plate::new([left + size[0] + 6.0, top + size[1] + 6.0], ppi);
    let frame = draw(&mut plate, sample, how);
    (plate, frame)
}

fn is(code: &Code, sample: &Sample) -> bool {
    (code.kind, &code.text, &code.add_on, &code.verdict)
        == (sample.kind, &sample.text, &sample.add_on, &sample.verdict)
}

/// A name for a message: the type and the beginning of the content.
fn name(sample: &Sample) -> String {
    let text: String = sample.text.chars().take(24).collect();
    format!("{:?} {text:?} {:?}", sample.kind, sample.add_on)
}

fn linear() -> Vec<Sample> {
    let bars = |sample: &Sample| matches!(sample.modules, Modules::Bars(_));
    codes().into_iter().filter(bars).collect()
}

/// Whether the frame found and the one drawn are one within `by` millimeters, the add-on's side
/// aside: the frame of a code is without it.
fn framed(code: &Code, frame: [f64; 4], ppi: f64, by: f64) -> bool {
    let sides = code.rect().map(|side| side * MM / ppi);
    let near = |index: usize| (sides[index] - frame[index]).abs() <= by;
    near(0) && near(1) && (near(2) || code.add_on.is_some()) && near(3)
}

// the linear codes.

#[test]
fn every_linear_code_of_the_file_is_read() {
    for (index, sample) in linear().iter().enumerate() {
        for reduction in [0.0, 0.04] {
            let how = How {
                at: [5.0 + 0.013 * index as f64, 5.0],
                reduction,
                ..How::default()
            };
            let (plate, frame) = alone(sample, &how, 300.0);
            let answer = all(&plate.bits(|_, _| false), 300.0);
            let name = name(sample);
            if let Verdict::Wrong { .. } = sample.verdict {
                // 3.1 pixels a module: the reading may be at fault, it is for the second look.
                assert!(answer.codes.is_empty(), "{name}: {:?}", answer.codes);
                let [place] = &answer.places[..] else {
                    panic!("{name}: {:?}", answer.places);
                };
                assert!(
                    is(place.read.as_ref().unwrap(), sample),
                    "{name}: {place:?}"
                );
                continue;
            }
            let [code] = &answer.codes[..] else {
                panic!("{name}, reduction {reduction}: {answer:?}");
            };
            assert!(is(code, sample), "{name}: {code:?}");
            assert!(
                framed(code, frame, 300.0, 0.2),
                "{name}: {code:?}, {frame:?}"
            );
            assert!(answer.places.is_empty(), "{name}: {:?}", answer.places);
        }
    }
}

#[test]
fn a_linear_code_is_read_in_every_turn_and_light_on_dark() {
    let mut seen = Vec::new();
    for sample in linear() {
        if seen.contains(&sample.kind) || sample.add_on.is_some() {
            continue;
        }
        seen.push(sample.kind);
        for (turns, light) in [
            (0, false),
            (1, false),
            (2, false),
            (3, false),
            (0, true),
            (1, true),
        ] {
            let how = How {
                at: [5.03, 5.07],
                turns,
                light,
                ..How::default()
            };
            let (plate, frame) = alone(&sample, &how, 300.0);
            let answer = all(&plate.bits(|_, _| false), 300.0);
            let name = format!("{}, {turns} turns, light {light}", name(&sample));
            let [code] = &answer.codes[..] else {
                panic!("{name}: {answer:?}");
            };
            assert!(is(code, &sample) && code.light == light, "{name}: {code:?}");
            assert!(
                framed(code, frame, 300.0, 0.2),
                "{name}: {code:?}, {frame:?}"
            );
            // Its own lower left corner goes around with the turn, clockwise.
            let [x0, y0, x1, y1] = code.rect();
            let foot = [[x0, y1], [x0, y0], [x1, y0], [x1, y1]][usize::from(turns)];
            assert_eq!(code.corners[0], foot, "{name}");
        }
    }
    assert_eq!(seen.len(), 9);
}

#[test]
fn a_wrong_check_is_told_at_1200_ppi_alone_and_a_thin_sound_code_never() {
    let wrong_check = |sample: &Sample| matches!(sample.verdict, Verdict::Wrong { .. });
    for sample in linear().iter().filter(|sample| wrong_check(sample)) {
        // At 300 ppi: `every_linear_code_of_the_file_is_read`.
        let (plate, _) = alone(sample, &How::default(), 1200.0);
        let answer = all(&plate.bits(|_, _| false), 1200.0);
        let [code] = &answer.codes[..] else {
            panic!("{}: {answer:?}", name(sample));
        };
        assert!(is(code, sample), "{code:?}");
        // A first look states none, however many pixels a module has: 7.8 here.
        let how = How {
            module: 0.66,
            ..How::default()
        };
        let (plate, _) = alone(sample, &how, 300.0);
        let answer = all(&plate.bits(|_, _| false), 300.0);
        let read = |place: &Place| place.read.as_ref().is_some_and(|code| is(code, sample));
        assert!(answer.codes.is_empty(), "{answer:?}");
        assert!(answer.places.iter().any(read), "{answer:?}");
    }
    // Through both looks, by three sources of rounding: the drawn code, the upright drawing of a
    // turned one, and a picture in the file.
    let mut failed = Vec::new();
    for (index, sample) in linear()
        .into_iter()
        .filter(|one| wrong_check(one))
        .enumerate()
    {
        let mut cells = vec![(sample.clone(), 0.66, 0.0), (sample.clone(), 0.33, 12.0)];
        let offsets = if index == 0 { 4 } else { 1 };
        cells.extend((0..offsets).map(|quarter| {
            let module = 0.264;
            let picture = pictured(&sample, module, 300.0, f64::from(quarter) / 4.0);
            (picture, module, 0.0)
        }));
        // A module so large that a second look shows no margin beside the code.
        if sample.kind == Type::Itf14 {
            cells.push((sample.clone(), 2.0, 0.0));
        }
        for (at, (shown, module, angle)) in cells.into_iter().enumerate() {
            let how = How {
                at: [12.0; 2],
                module,
                height: 12.0,
                angle,
                ..How::default()
            };
            let size = extent(&shown, &how).map(|side| side + 12.0);
            let found = looks(size, |plate| {
                draw(plate, &shown, &how);
            });
            let what = wrong(&[&sample], &found);
            failed.extend(what.map(|what| format!("{}, cell {at}: {what}", name(&sample))));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    // Digits of the manual calculation of GS1, 7.9.1: 4006381333937 asks for 1.
    let sample = code("4006381333937");
    let (found, expected) = ("7".to_string(), "1".to_string());
    assert_eq!(sample.verdict, Verdict::Wrong { found, expected });

    let sound = linear()
        .into_iter()
        .find(|sample| sample.text == "LOT-12345" && !wrong_check(sample))
        .unwrap();
    for module in [0.17, 0.20] {
        for step in 0..20 {
            let how = How {
                // Twenty offsets to the pixels, in both resolutions.
                at: [5.0 + MM / 300.0 * f64::from(step) / 20.0, 5.0],
                module,
                ..How::default()
            };
            let (plate, _) = alone(&sound, &how, 300.0);
            let answer = all(&plate.bits(|_, _| false), 300.0);
            assert!(answer.codes.is_empty(), "{module}, {step}: {answer:?}");
            let (plate, _) = alone(&sound, &how, 1200.0);
            let answer = all(&plate.bits(|_, _| false), 1200.0);
            let [code] = &answer.codes[..] else {
                panic!("{module}, {step}: {answer:?}");
            };
            assert!(is(code, &sound), "{module}, {step}: {code:?}");
        }
    }
}

#[test]
fn a_code_that_runs_into_a_tile_not_drawn_gives_nothing() {
    let sample = code("4006381333931");
    // 25.1 × 8 mm; the corner of four tiles, at 21.7 mm, lies in it.
    let how = How {
        at: [10.0, 17.0],
        ..How::default()
    };
    let (plate, _) = alone(&sample, &how, 300.0);
    assert_eq!(all(&plate.bits(|_, _| false), 300.0).codes.len(), 1);
    // No code and no place: what is cut is named apart.
    let nothing = |answer: Answer| answer.codes.is_empty() && answer.places.is_empty();
    for missing in [[1, 0], [0, 1], [1, 1]] {
        let bits = plate.bits(|column, row| [column, row] == missing);
        assert!(nothing(all(&bits, 300.0)), "{missing:?}");
    }
    // The same for the edge of the area, with everything drawn.
    let bits = plate.bits(|_, _| false);
    let area = [0, 0, bits.width(), 256];
    assert!(nothing(read_area(&bits, area, 300.0)));
}

// nothing there.

/// Numbers with no order, the same at every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        // Knuth's linear congruential generator, MMIX.
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// The forms of an American nutrition panel.
#[derive(Clone, Copy, Debug)]
enum Form {
    Standard,
    /// With columns of digits between rules.
    Tabular,
    /// Its lines run on as text.
    Linear,
}

/// The width of a panel, in millimeters.
const PANEL: f64 = 55.0;

/// Paints an American nutrition panel, `at` its upper left corner, turned by a quarter when
/// `turned`, and gives its frame, in millimeters.
fn panel(plate: &mut Plate, at: [f64; 2], form: Form, turned: bool) -> [f64; 4] {
    let shapes = panel_shapes(form);
    let mut frame = [f64::INFINITY, f64::INFINITY, 0.0, 0.0];
    for [x0, y0, x1, y1] in shapes {
        let [x0, y0, x1, y1] = if turned {
            [y0, x0, y1, x1]
        } else {
            [x0, y0, x1, y1]
        };
        let rect = [at[0] + x0, at[1] + y0, at[0] + x1, at[1] + y1];
        plate.fill(rect, 255);
        frame = [
            frame[0].min(rect[0]),
            frame[1].min(rect[1]),
            frame[2].max(rect[2]),
            frame[3].max(rect[3]),
        ];
    }
    frame
}

/// The size of a panel upright, in millimeters.
fn panel_size(form: Form) -> [f64; 2] {
    let shapes = panel_shapes(form);
    let size = |axis: usize| shapes.iter().map(|shape| shape[axis]).fold(0.0, f64::max);
    [size(2), size(3)]
}

/// The shapes of a panel upright from its upper left corner, `[x0, y0, x1, y1]` in millimeters: a
/// title, bars of 7 and 3 points, 18 rows between hairlines with their text at the left and at
/// the right and the middle blank, and text at the foot.
fn panel_shapes(form: Form) -> Vec<[f64; 4]> {
    let mut dice = Dice(55);
    let mut out = Vec::new();
    let hairline = 0.09;
    if let Form::Linear = form {
        text(&mut out, &mut dice, [0.0, 0.0], 3.0, 0.48, PANEL);
        out.push([0.0, 3.5, PANEL, 3.5 + hairline]);
        for line in 0..6 {
            let y = 4.2 + 1.6 * f64::from(line);
            text(&mut out, &mut dice, [0.0, y], 1.2, 0.2, PANEL);
        }
        return out;
    }
    text(&mut out, &mut dice, [0.0, 0.0], 5.0, 0.8, PANEL);
    let mut y = 5.8;
    out.push([0.0, y, PANEL, y + 2.5]);
    y += 2.5;
    let first = y;
    for row in 0..18 {
        let indent = if row % 3 == 2 { 3.0 } else { 0.0 };
        match row {
            0 => {}
            2 => {
                out.push([0.0, y, PANEL, y + 1.06]);
                y += 1.06;
            }
            _ => out.push([indent, y, PANEL, y + hairline]),
        }
        let long = 12.0 + (dice.roll() % 16) as f64;
        text(&mut out, &mut dice, [indent, y + 0.3], 1.4, 0.22, long);
        text(&mut out, &mut dice, [PANEL - 5.0, y + 0.3], 1.4, 0.22, 5.0);
        if let Form::Tabular = form {
            for column in 0..3 {
                let x = 31.0 + 7.0 * f64::from(column);
                text(&mut out, &mut dice, [x + 0.6, y + 0.3], 1.4, 0.22, 4.0);
            }
        }
        y += 2.0;
    }
    if let Form::Tabular = form {
        for column in 0..3 {
            let x = 31.0 + 7.0 * f64::from(column);
            out.push([x, first, x + hairline, y]);
        }
    }
    out.push([0.0, y, PANEL, y + 2.5]);
    y += 3.0;
    for line in 0..4 {
        let y = y + 1.6 * f64::from(line);
        text(&mut out, &mut dice, [0.0, y], 1.2, 0.2, PANEL);
    }
    out
}

/// Words of letters `high` millimeters high and of strokes `stroke` wide, `long` millimeters from
/// `[x, y]`, their upper left corner. A letter is a box 0.6 as wide as high, 0.15 of the height
/// from the next; a word is 2 to 8 letters, a letter's width from the next.
fn text(
    out: &mut Vec<[f64; 4]>,
    dice: &mut Dice,
    [x, y]: [f64; 2],
    high: f64,
    stroke: f64,
    long: f64,
) {
    let wide = 0.6 * high;
    let mut at = x;
    loop {
        let letters = 2 + dice.roll() % 7;
        for _ in 0..letters {
            if at + wide > x + long {
                return;
            }
            letter(out, dice, [at, y], [wide, high], stroke);
            at += wide + 0.15 * high;
        }
        at += wide;
    }
}

/// One stem at the left or two at both sides; a bar across at its top, its middle and its foot,
/// each at odds of one half; a stroke aslant from corner to corner at odds of one third.
fn letter(
    out: &mut Vec<[f64; 4]>,
    dice: &mut Dice,
    [x, y]: [f64; 2],
    [wide, high]: [f64; 2],
    stroke: f64,
) {
    out.push([x, y, x + stroke, y + high]);
    if dice.roll().is_multiple_of(2) {
        out.push([x + wide - stroke, y, x + wide, y + high]);
    }
    for bar in [y, y + (high - stroke) / 2.0, y + high - stroke] {
        if dice.roll().is_multiple_of(2) {
            out.push([x, bar, x + wide, bar + stroke]);
        }
    }
    if dice.roll().is_multiple_of(3) {
        // Steps of 0.02 mm, each as wide as the stroke is across the slope.
        let across = stroke * wide.hypot(high) / high;
        let steps = (high / 0.02).ceil();
        for step in 0..steps as u32 {
            let (from, to) = (f64::from(step) / steps, f64::from(step + 1) / steps);
            let left = x + from * (wide - across);
            out.push([left, y + from * high, left + across, y + to * high]);
        }
    }
}

/// The side of a plate of 3000 × 3000 pixels, in millimeters.
const SIDE: f64 = 254.0;

fn nothing(name: &str, plate: &Plate) {
    let answer = all(&plate.bits(|_, _| false), 300.0);
    assert_eq!(answer, Answer::default(), "{name}");
}

#[test]
fn nothing_is_found_in_noise() {
    // The noise is 1500 × 1500 pixels: in a debug build it is the slowest.
    let mut dice = Dice(47);
    let mut noise = Plate::new([SIDE / 2.0, SIDE / 2.0], 300.0);
    for sample in &mut noise.samples {
        *sample = dice.roll() as u8;
    }
    nothing("noise", &noise);
}

#[test]
fn nothing_is_found_in_a_halftone() {
    // Lines an inch, degrees, and the plate's side. The edges of the first stand so close that
    // those of two lines agree by chance, if their way is not asked; the dots of the second make
    // frames of a Data Matrix, with no light around them.
    for (lines, angle, side) in [(85.0, 37.5f64, SIDE), (133.0, 15.0, SIDE / 2.0)] {
        let mut halftone = Plate::new([side, side], 300.0);
        let (turn, width) = (angle.to_radians(), halftone.width as usize);
        let cell = std::f64::consts::TAU * lines / 300.0;
        for (index, sample) in halftone.samples.iter_mut().enumerate() {
            let (x, y) = ((index % width) as f64, (index / width) as f64);
            let (u, v) = (
                x * turn.cos() + y * turn.sin(),
                y * turn.cos() - x * turn.sin(),
            );
            // Dots from 10 to 90 %, from the left to the right.
            let tone = 0.1 + 0.8 * x / width as f64;
            let dot = ((u * cell).cos() + (v * cell).cos() + 2.0) / 4.0;
            *sample = if dot < tone { 255 } else { 0 };
        }
        nothing(&format!("halftone of {lines} lines"), &halftone);
    }
}

#[test]
fn nothing_is_found_in_a_table_a_target_and_a_text() {
    let mut dice = Dice(48);
    // A table of nutrition facts, the same trap turned, and the lines of its digits.
    let mut table = Plate::new([SIDE, SIDE], 300.0);
    for turned in [false, true] {
        let mut put = |[x0, y0, x1, y1]: [f64; 4]| {
            let rect = if turned {
                [y0 + 120.0, x0, y1 + 120.0, x1]
            } else {
                [x0, y0, x1, y1]
            };
            table.fill(rect, 255);
        };
        // Rows of three heights, a heavier rule at every fourth; no digits in the last 12 mm.
        let mut y = 10.0;
        for line in 0..45 {
            let rule = if line % 4 == 0 { 0.75 } else { 0.25 };
            put([10.0, y, 72.0, y + rule]);
            y += rule + [1.3, 1.8, 2.2][line % 3];
            for place in 0..20 {
                // Digits of strokes 0.2 mm wide, a small print of 0.6 mm.
                let x = 12.0 + 2.5 * f64::from(place);
                let form = dice.roll();
                for (bit, stroke) in [
                    [0.0, 0.0, 0.8, 0.2],
                    [0.0, 0.5, 0.8, 0.7],
                    [0.0, 1.0, 0.8, 1.2],
                    [0.0, 0.0, 0.2, 0.6],
                    [0.0, 0.6, 0.2, 1.2],
                    [0.6, 0.0, 0.8, 0.6],
                    [0.6, 0.6, 0.8, 1.2],
                ]
                .into_iter()
                .enumerate()
                {
                    if form >> bit & 1 == 1 {
                        let [a, b, c, d] = stroke;
                        put([x + a, y - 0.9 + b / 2.0, x + c, y - 0.9 + d / 2.0]);
                    }
                }
            }
        }
    }
    nothing("table", &table);

    // A target of lines a pixel wide, and of two and three.
    let mut target = Plate::new([SIDE, SIDE], 300.0);
    for (block, pixels) in [1u32, 2, 3].into_iter().enumerate() {
        let pixel = MM / 300.0;
        for line in 0..120 {
            let at = 20.0 + f64::from(line * 2 * pixels) * pixel;
            let (wide, top) = (f64::from(pixels) * pixel, 20.0 + 70.0 * block as f64);
            target.fill([at, top, at + wide, top + 30.0], 255);
            target.fill(
                [
                    130.0,
                    at + 70.0 * block as f64,
                    160.0,
                    at + 70.0 * block as f64 + wide,
                ],
                255,
            );
        }
    }
    nothing("target", &target);

    let mut text = Plate::new([SIDE, SIDE], 300.0);
    letters(&mut dice, |rect| text.fill(rect, 255));
    nothing("text", &text);
}

/// A text: stems and bars of letters 2 mm high, in lines 3 mm apart, on a plate of `SIDE`.
fn letters(dice: &mut Dice, mut put: impl FnMut([f64; 4])) {
    for line in 0..75 {
        let y = 10.0 + 3.0 * f64::from(line);
        let mut x = 10.0;
        while x < SIDE - 15.0 {
            let form = dice.roll();
            let wide = 0.9 + (form % 7) as f64 * 0.12;
            for (bit, [a, b, c, d]) in [
                [0.0, 0.0, 0.28, 2.0],
                [wide - 0.28, 0.0, wide, 2.0],
                [0.0, 0.0, wide, 0.2],
                [0.0, 0.9, wide, 1.1],
                [0.0, 1.8, wide, 2.0],
            ]
            .into_iter()
            .enumerate()
            {
                if form >> (bit + 4) & 1 == 1 {
                    put([x + a, y + b, x + c, y + d]);
                }
            }
            x += wide + if form.is_multiple_of(6) { 1.0 } else { 0.25 };
        }
    }
}

/// 25 upright strokes of one width, their spacings `many` widths in a random order, turned by
/// `angle`.
fn strokes(seed: u64, many: u64, angle: f64) -> (Vec<Code>, Vec<[f64; 4]>) {
    let mut dice = Dice(seed);
    let mut pick = |from: f64, to: f64| from + (to - from) * (dice.roll() % 1000) as f64 / 1000.0;
    let (wide, high) = (pick(0.3, 1.2), pick(5.0, 12.0));
    let spaces: Vec<f64> = (0..many).map(|_| pick(0.5, 4.0)).collect();
    let mut at = 0.0;
    let mut strokes = vec![at];
    for _ in 0..24 {
        at += wide + spaces[pick(0.0, many as f64) as usize];
        strokes.push(at);
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let on = |x: f64, y: f64| {
        let left = 12.0 + high * sin;
        [left + x * cos - y * sin, 12.0 + x * sin + y * cos]
    };
    let [right, _] = on(at + wide, 0.0);
    let [_, low] = on(at + wide, high);
    looks([right + 12.0, low + 12.0], |plate| {
        for x in &strokes {
            let far = x + wide;
            let stroke = [on(*x, high), on(*x, 0.0), on(far, 0.0), on(far, high)];
            plate.fill_turned(stroke, 255);
        }
    })
}

/// By spacings of two widths, and of three, a line of them has wide and narrow runs in plenty.
/// Turned they go through the zones.
#[test]
fn strokes_of_one_width_are_no_code() {
    for (many, angle) in [(2, 0.0), (3, 0.0), (2, 12.0), (3, 12.0)] {
        // Its strokes read as no Pharmacode, which has no check.
        let found = strokes(6, many, angle);
        assert_eq!(wrong(&[], &found), None, "{many} spacings, {angle}°");
    }
}

#[test]
fn a_code_too_thin_for_300_ppi_is_a_place() {
    let sample = code("0123456789ABCDEFGHIJ");
    assert_eq!(sample.kind, Type::Code39);
    for (step, module) in (0..8).map(|step| (step, [0.17, 0.15][step % 2])) {
        let how = How {
            at: [5.0 + 0.011 * step as f64, 5.0],
            module,
            ..How::default()
        };
        let (mut plate, frame) = alone(&sample, &how, 300.0);
        if step % 2 == 1 {
            // So thin that it is never read, in a light box on a dark ground, whose margin is
            // narrower than the widest run a code may have.
            let [x0, y0, x1, y1] = frame;
            plate.fill([0.0, 0.0, x1 + 9.0, y1 + 9.0], 255);
            plate.fill([x0 - 1.9, y0 - 1.0, x1 + 1.9, y1 + 1.0], 0);
            draw(&mut plate, &sample, &how);
        }
        let answer = all(&plate.bits(|_, _| false), 300.0);
        assert!(answer.codes.is_empty(), "{answer:?}");
        let [place] = &answer.places[..] else {
            panic!("{step}: {answer:?}");
        };
        assert!(place.told && place.again == 1200.0, "{place:?}");
        assert!(step % 2 == 0 || place.read.is_none(), "{step}: {place:?}");
        // The place of its zone, grown by a square, holds it.
        let ([x0, y0, x1, y1], [u0, v0, u1, v1]) =
            (place.rect.map(|side| side * MM / 300.0), frame);
        let beyond = [u0 - x0, v0 - y0, x1 - u1, y1 - v1];
        assert!(
            beyond.iter().all(|by| (0.0..=4.5).contains(by)),
            "{step}: {place:?}, {frame:?}"
        );
    }
}

#[test]
fn a_damaged_code_aslant_is_a_place_at_both_looks() {
    // A code no line reads, for a patch lies over some of its bars, three degrees aslant: the
    // second look, whose pixels are four times finer, is to find its place again.
    let sample = code("4006381333931");
    let Modules::Bars(widths) = &sample.modules else {
        unreachable!("a linear code");
    };
    let (module, high) = (0.3, 20.0);
    let (sin, cos) = 3f64.to_radians().sin_cos();
    let dark = |x: f64, y: f64| {
        let (x, y) = (x - 8.0, y - 5.0);
        let (along, down) = (x * cos + y * sin, y * cos - x * sin);
        if !(0.0..high).contains(&down) {
            return false;
        }
        let mut at = 0.0;
        let bar = widths.iter().enumerate().find_map(|(index, width)| {
            at += width * module;
            (along < at).then_some(index % 2 == 0)
        });
        along >= 0.0 && bar.is_some_and(|bar| bar || (12.0..13.2).contains(&along))
    };
    for ppi in [300.0, 1200.0] {
        let mut plate = Plate::new([45.0, 32.0], ppi);
        let wide = plate.width as usize;
        for (index, sample) in plate.samples.iter_mut().enumerate() {
            let (x, y) = ((index % wide) as f64, (index / wide) as f64);
            let mm = |pixel: f64| pixel * 25.4 / ppi;
            // Every pixel touched, as the engine paints: its corners stand for it.
            let touched = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
            let touched = touched.into_iter().any(|(u, v)| dark(mm(x + u), mm(y + v)));
            *sample = if touched { 255 } else { 0 };
        }
        let found = all(&plate.bits(|_, _| false), ppi);
        assert_eq!(found.codes, [], "{ppi} ppi");
        assert!(found.places.iter().any(|place| place.told), "{ppi} ppi");
    }
}

/// The plate's ground `[x0, y0, x1, y1]`, in millimeters, as a screen of `lines` an inch turned by
/// `angle` degrees, its dots from 10 to 90 % from the left to the right and stretched to lines.
fn line_screen(plate: &mut Plate, [x0, y0, x1, y1]: [f64; 4], lines: f64, angle: f64) {
    let (sin, cos) = angle.to_radians().sin_cos();
    let (wide, mm) = (plate.width as usize, MM / plate.ppi);
    for (index, sample) in plate.samples.iter_mut().enumerate() {
        let [x, y] = [index % wide, index / wide].map(|at| at as f64 * mm);
        if (x0..x1).contains(&x) && (y0..y1).contains(&y) {
            let tone = 0.1 + 0.8 * (x - x0) / (x1 - x0);
            let across = (x * cos + y * sin) * std::f64::consts::TAU * lines / MM;
            *sample = if (across.cos() + 1.0) / 2.0 < tone {
                255
            } else {
                0
            };
        }
    }
}

#[test]
fn a_damaged_thin_code_is_told_and_a_screen_is_not() {
    let (sample, how) = (
        smeared(&code("4006381333931"), 1.0),
        How {
            at: [10.0, 10.0],
            module: 0.10,
            ..How::default()
        },
    );
    let [wide, high] = size_of(&sample, &how);
    let (codes, told) = looks([wide + 20.0, high + 20.0], |plate| {
        draw(plate, &sample, &how);
    });
    assert_eq!((codes.len(), told.len()), (0, 1), "0.10 mm: {codes:?}");
    // Most distances between its like edges are one, for its digits are; not all, as a screen's.
    let digits = "3030303030303030";
    let widths = crate::linear::elements(Type::Itf, digits, &[]).unwrap();
    let even = Sample {
        kind: Type::Itf,
        text: digits.to_string(),
        add_on: None,
        verdict: Verdict::None,
        modules: Modules::Bars(widths.iter().map(|one| one.modules(2.5)).collect()),
    };
    let (sample, how) = (
        smeared(&even, 3.0),
        How {
            module: 0.25,
            ..how
        },
    );
    let [wide, high] = size_of(&sample, &how);
    let (codes, told) = looks([wide + 20.0, high + 20.0], |plate| {
        draw(plate, &sample, &how);
    });
    assert_eq!((codes.len(), told.len()), (0, 1), "an even ITF: {codes:?}");
    // As fine as such a code, which its lines alone would tell; and coarser ones, of one pitch.
    for (lines, angle) in [(85.0, 0.0), (133.0, 45.0), (65.0, 15.0), (85.0, 45.0)] {
        let found = looks([44.0, 44.0], |plate| {
            line_screen(plate, [9.0, 9.0, 35.0, 35.0], lines, angle);
        });
        assert_eq!(found, (Vec::new(), Vec::new()), "{lines} lines at {angle}°");
    }
}

/// A light stripe in the third digit of the UPC-E leaves elements 0.4 of a module off, which read as
/// another digit, and the check fails: no fault of the code's.
#[test]
fn a_damaged_code_has_no_wrong_check() {
    let sample = bleached(&code("02739175"), 3.0);
    // Read at the first look alone, and at the second.
    for module in [0.66, 0.33] {
        let how = How {
            at: [12.0, 12.0],
            module,
            height: 20.0,
            ..How::default()
        };
        let [across, high] = size_of(&sample, &how);
        let (codes, told) = looks([across + 24.0, high + 24.0], |plate| {
            draw(plate, &sample, &how);
        });
        assert_eq!((codes.len(), told.len()), (0, 1), "{module} mm: {codes:?}");
    }
}

#[test]
fn a_damaged_large_code_is_told() {
    let sound = |sample: &Sample| sample.text == "LOT-12345" && sample.verdict == Verdict::Right;
    let lot = codes().into_iter().find(sound).unwrap();
    for (sample, module, wide) in [(code("4006381333931"), 0.66, 3.0), (lot, 0.94, 1.0)] {
        let sample = smeared(&sample, wide);
        let how = How {
            at: [12.0, 12.0],
            module,
            height: 20.0,
            ..How::default()
        };
        let [across, high] = size_of(&sample, &how);
        let (codes, told) = looks([across + 24.0, high + 24.0], |plate| {
            draw(plate, &sample, &how);
        });
        assert_eq!((codes.len(), told.len()), (0, 1), "{module} mm: {codes:?}");
    }
    // The strokes of condensed letters, as far apart as such a code's bars, by no module.
    let (_, told) = looks([80.0, 26.0], |plate| {
        let mut x = 10.0;
        for space in [1.1, 1.6, 3.2, 1.55, 2.6].into_iter().cycle().take(20) {
            plate.fill([x, 10.0, x + 0.7, 16.0], 255);
            // Their feet, in one line: no Pharmacode.
            plate.fill([x, 15.6, x + 0.7 + space, 16.0], 255);
            x += 0.7 + space;
        }
    });
    assert!(told.is_empty(), "letters: {told:?}");
}

// the matrix codes.

fn cells(sample: &Sample) -> &Vec<Vec<bool>> {
    match &sample.modules {
        Modules::Cells(rows) => rows,
        Modules::Bars(_) => unreachable!("a matrix code"),
    }
}

/// The code with these cells, columns and rows, turned over.
fn damaged(sample: &Sample, wrong: &[(usize, usize)]) -> Sample {
    let mut rows = cells(sample).clone();
    for (column, row) in wrong {
        rows[*row][*column] ^= true;
    }
    Sample {
        modules: Modules::Cells(rows),
        ..sample.clone()
    }
}

fn the_code(sample: &Sample, how: &How, ppi: f64, what: &str) {
    let (plate, frame) = alone(sample, how, ppi);
    let answer = all(&plate.bits(|_, _| false), ppi);
    let name = format!("{}, {what}", name(sample));
    let [code] = &answer.codes[..] else {
        panic!("{name}: {answer:?}");
    };
    assert!(
        is(code, sample) && code.light == how.light,
        "{name}: {code:?}"
    );
    assert!(
        framed(code, frame, ppi, 0.15),
        "{name}: {code:?}, {frame:?}"
    );
    assert!(answer.places.is_empty(), "{name}: {:?}", answer.places);
    // Its own lower left corner goes around with the turn, clockwise.
    let [x0, y0, x1, y1] = code.rect();
    let foot = [[x0, y1], [x0, y0], [x1, y0], [x1, y1]][usize::from(how.turns)];
    let near = |axis: usize| (code.corners[0][axis] - foot[axis]).abs() < 1.5;
    assert!(how.mirrored || near(0) && near(1), "{name}: {code:?}");
}

#[test]
fn a_matrix_code_is_read_in_every_turn_mirrored_and_light_on_dark() {
    let matrix = |sample: &Sample| matches!(sample.modules, Modules::Cells(_));
    let samples: Vec<Sample> = codes().into_iter().filter(matrix).collect();
    // QR of versions 1, 7 and 25 and two of GS1, Data Matrix of 10 × 10, 32 × 32 and 8 × 32 and one
    // of GS1; the separators of the GS1 codes stand in their content.
    let gs1 = |sample: &&Sample| matches!(sample.kind, Type::Gs1Qr | Type::Gs1DataMatrix);
    assert_eq!((samples.len(), samples.iter().filter(gs1).count()), (9, 3));
    assert!(
        samples
            .iter()
            .filter(gs1)
            .all(|sample| sample.text.contains('\u{1d}'))
    );
    for (index, sample) in samples.iter().enumerate() {
        let how = How {
            at: [5.03 + 0.017 * index as f64, 5.07],
            module: 0.33,
            ..How::default()
        };
        for turns in 0..4 {
            the_code(
                sample,
                &How { turns, ..how },
                300.0,
                &format!("{turns} turns"),
            );
        }
        the_code(
            sample,
            &How {
                mirrored: true,
                ..how
            },
            300.0,
            "mirrored",
        );
        // The plate before its ground is as wide as a bar painted, but is none.
        let light = How {
            light: true,
            at: [3.0 + 1.3 * how.module, 5.07],
            ..how
        };
        the_code(sample, &light, 300.0, "light");
        for ppi in [300.0, 600.0] {
            let gaps = How {
                reduction: 0.04,
                ..how
            };
            the_code(
                sample,
                &gaps,
                ppi,
                &format!("gaps between the rows, {ppi} ppi"),
            );
        }
        // There such rows are apart, so no matrix code is asked for.
        let (plate, _) = alone(sample, &how, 1200.0);
        let left = all(&plate.bits(|_, _| false), 1200.0);
        assert_eq!(left.codes, [], "{}", name(sample));
    }
}

#[test]
fn a_damaged_qr_code_is_read_up_to_the_limits_of_its_fixed_patterns() {
    let find = |version: usize| {
        let of =
            |sample: &Sample| sample.kind == Type::Qr && cells(sample).len() == 17 + 4 * version;
        codes().into_iter().find(of).unwrap()
    };
    let how = How {
        module: 0.33,
        ..How::default()
    };
    let answer = |sample: &Sample| {
        let (plate, _) = alone(sample, &how, 300.0);
        all(&plate.bits(|_, _| false), 300.0)
    };
    // Four wrong modules of a corner, off the lines through its middle; then a fifth.
    let corner = [(0, 0), (6, 0), (0, 6), (6, 6), (1, 1)];
    let sample = find(1);
    assert_eq!(answer(&damaged(&sample, &corner[..4])).codes.len(), 1);
    assert_eq!(answer(&damaged(&sample, &corner)).codes, []);
    // The timing line of version 7 has 29 modules: two may be wrong, the third is one in ten passed.
    let timing = [(12, 6), (19, 6), (27, 6)];
    let sample = find(7);
    assert_eq!(answer(&damaged(&sample, &timing[..2])).codes.len(), 1);
    let left = answer(&damaged(&sample, &timing));
    let [place] = &left.places[..] else {
        panic!("{left:?}");
    };
    assert!(
        left.codes.is_empty() && place.told && place.again == 600.0,
        "{left:?}"
    );
}

#[test]
fn false_corners_end_within_the_bound() {
    // 6080 whole corners in even rows, none of a code.
    let corner: Vec<Vec<bool>> = (0..7i32)
        .map(|row| {
            (0..7i32)
                .map(|column| (column - 3).abs().max((row - 3).abs()) != 2)
                .collect()
        })
        .collect();
    let corner = Sample {
        kind: Type::Qr,
        text: String::new(),
        add_on: None,
        verdict: Verdict::None,
        modules: Modules::Cells(corner),
    };
    let mut plate = Plate::new([290.0, 276.0], 300.0);
    for (column, row) in (0..80).flat_map(|column| (0..76).map(move |row| (column, row))) {
        let how = How {
            at: [2.0 + 3.6 * f64::from(column), 2.0 + 3.6 * f64::from(row)],
            module: 0.33,
            ..How::default()
        };
        draw(&mut plate, &corner, &how);
    }
    let bits = plate.bits(|_, _| false);
    assert_eq!(bounds(&bits), (6000, 4000));
    assert_eq!(all(&bits, 300.0).codes, []);
}

// the parts of a GS1 code.

#[test]
fn a_gs1_string_is_split_by_its_identifiers() {
    let split = |text: &str| {
        let (parts, left) = parts_in(text, 2026);
        let told = |part: Part| {
            let check = match part.verdict {
                Verdict::None => "",
                Verdict::Right => " right",
                Verdict::Wrong { .. } => " wrong",
            };
            format!("({}) {}{check}", part.id, part.value)
        };
        (parts.into_iter().map(told).collect::<Vec<_>>(), left)
    };
    let told = |parts: &[&str], left: Option<&str>| {
        let parts = parts.iter().map(|part| (*part).to_string()).collect();
        (parts, left.map(str::to_string))
    };
    // An article with its net weight: none needs a separator.
    assert_eq!(
        split("01040063813339313103001250"),
        told(&["(01) 04006381333931 right", "(3103) 1.250"], None)
    );
    // A batch ends at the separator, and does not swallow the date after it.
    assert_eq!(
        split("0104006381333937\u{1d}10LOT-17\u{1d}17270331"),
        told(
            &[
                "(01) 04006381333937 wrong",
                "(10) LOT-17",
                "(17) 2027-03-31"
            ],
            None
        )
    );
    assert_eq!(
        split("10LOT-1717270331"),
        told(&["(10) LOT-1717270331"], None)
    );
    // The month alone, a day that is none, a year of the century before.
    assert_eq!(
        split("152702001527023011770101"),
        told(&["(15) 2027-02", "(15) 270230", "(11) 1977-01-01"], None)
    );
    // An unknown number of a known length, with its value; one of none; a string cut in a part.
    assert_eq!(split("8200x.y"), told(&["(8200) x.y"], None));
    assert_eq!(split("21A1\u{1d}0512"), told(&["(21) A1"], Some("0512")));
    assert_eq!(
        split("30121\u{1d}012112"),
        told(&["(30) 121"], Some("012112"))
    );
    let names = |text: &str| parts_in(text, 2026).0.first().and_then(|part| part.name);
    assert_eq!(names("3100001250"), Some("gs1-310"));
    assert_eq!((names("3712"), names("8200x")), (Some("gs1-30"), None));
}

// thin linear codes, found at 300 ppi and read at their second look.

/// Whether two rectangles are one place, and whether they meet: the session's own rules
/// (`ifpdf-view-codes`, `barcodes/read.rs`), written again.
fn one_place(a: [f64; 4], b: [f64; 4]) -> bool {
    at_one(&crate::square(a), &crate::square(b))
}

/// `one_place` of what stands at an angle too, each by its corners ([`ground`]).
fn at_one(a: &[[f64; 2]; 4], b: &[[f64; 2]; 4]) -> bool {
    holds_middle(a, b) || holds_middle(b, a)
}

/// Whether the middle of `b` lies in `a`: in its rectangle where it stands straight.
fn holds_middle(a: &[[f64; 2]; 4], b: &[[f64; 2]; 4]) -> bool {
    let ([x0, y0, x1, y1], [u0, v0, u1, v1]) = (crate::around(a), crate::around(b));
    let [x, y] = [(u0 + u1) / 2.0, (v0 + v1) / 2.0];
    let straight = *a == crate::square([x0, y0, x1, y1]);
    let inside = (x0..=x1).contains(&x) && (y0..=y1).contains(&y);
    inside && (straight || crate::within(a, 0.0, [x, y]))
}

/// What a code covers: its corners where it stands at an angle, else its rectangle.
fn ground(code: &Code) -> [[f64; 2]; 4] {
    if code.turn().is_multiple_of(90) {
        crate::square(code.rect())
    } else {
        code.corners
    }
}

fn meet(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// What the session gives for a plate `size` millimeters painted by `paint`: read whole at 300
/// ppi; every place drawn again at 1200 ppi, the whole plate, and read over the place and `AROUND`,
/// not widened to whole tiles, a turned place at its own resolution by `read_turned`; then gathered
/// as the session gathers (`barcodes/records.rs`, `gather`). The codes, and the places told as
/// "Looks like a barcode, not read", in pixels of 300 ppi.
fn looks(size: [f64; 2], paint: impl Fn(&mut Plate)) -> (Vec<Code>, Vec<[f64; 4]>) {
    looks_at(size, 300.0, paint)
}

/// `looks` with the first look at `ppi`, its codes and places in pixels of `ppi`.
fn looks_at(size: [f64; 2], ppi: f64, paint: impl Fn(&mut Plate)) -> (Vec<Code>, Vec<[f64; 4]>) {
    let mut plate = Plate::new(size, ppi);
    paint(&mut plate);
    let first = all(&plate.bits(|_, _| false), ppi);
    // The places of one look, as the session puts them together; a turned one alone.
    let mut dues: Vec<([f64; 4], bool)> = Vec::new();
    let mut turned: Vec<&Place> = Vec::new();
    for place in &first.places {
        if place.turned().is_some() {
            turned.push(place);
            continue;
        }
        match dues
            .iter_mut()
            .find(|(rect, _)| one_place(*rect, place.rect))
        {
            Some((rect, told)) => {
                let [u0, v0, u1, v1] = place.rect;
                *rect = [
                    rect[0].min(u0),
                    rect[1].min(v0),
                    rect[2].max(u1),
                    rect[3].max(v1),
                ];
                *told |= place.told;
            }
            None => dues.push((place.rect, place.told)),
        }
    }
    let mut fine = None;
    let mut looked = Vec::new();
    for (rect, told) in dues {
        let bits: &Bits = fine.get_or_insert_with(|| {
            let mut plate = Plate::new(size, 1200.0);
            paint(&mut plate);
            plate.bits(|_, _| false)
        });
        let around = crate::AROUND * 1200.0 / MM;
        let [x0, y0, x1, y1] = rect.map(|side| side * 1200.0 / ppi);
        let area = [x0 - around, y0 - around, x1 + around, y1 + around];
        let page = [f64::from(bits.width()), f64::from(bits.height())];
        assert!(
            area[0] > 0.0 && area[1] > 0.0 && area[2] < page[0] && area[3] < page[1],
            "the area of a look on the plate's edge: {rect:?}"
        );
        let area = [
            area[0].floor() as u32,
            area[1].floor() as u32,
            area[2].ceil() as u32,
            area[3].ceil() as u32,
        ];
        let answer = read(bits, FRAME, area, 1200.0, &|| false)
            .unwrap()
            .scaled(ppi / 1200.0);
        looked.push((crate::square(rect), told, answer));
    }
    for place in turned {
        let again = place.again;
        let mut plate = Plate::new(size, again);
        paint(&mut plate);
        let bits = plate.bits(|_, _| false);
        let by = again / ppi;
        let [x0, y0, x1, y1] = place.look(ppi);
        let area = [
            x0.floor().max(0.0) as u32,
            y0.floor().max(0.0) as u32,
            x1.ceil() as u32,
            y1.ceil() as u32,
        ];
        let given = Answer {
            places: vec![place.clone()],
            ..Answer::default()
        }
        .scaled(by);
        let given: Vec<Turned> = given.places.iter().filter_map(Place::turned).collect();
        let answer = read_turned(&bits, FRAME, area, again, &given, &[], &|| false).unwrap();
        looked.push((place.corners, place.told, answer.scaled(1.0 / by)));
    }
    let mut codes: Vec<Code> = Vec::new();
    let mut add = |code: &Code| {
        let mut one = false;
        codes.retain_mut(|known| !known.join(code) || !std::mem::replace(&mut one, true));
        if !one {
            codes.push(code.clone());
        }
    };
    for code in &first.codes {
        // A sliver of a turned code stays where the look at its place reads no code.
        let gone = |(place, _, answer): &([[f64; 2]; 4], bool, Answer)| {
            let read = || answer.codes.iter().any(|code| at_one(place, &ground(code)));
            at_one(place, &ground(code)) && (!code.slants() || read())
        };
        if !looked.iter().any(gone) {
            add(code);
        }
    }
    let mut told = Vec::new();
    for (place, may, answer) in &looked {
        let here = |code: &&Code| at_one(place, &ground(code));
        let mut read = answer.codes.iter().filter(here).peekable();
        // By rectangles: a turned place's look reads its own candidate alone.
        let again = |found: &Place| meet(crate::around(place), found.rect);
        if read.peek().is_none() && *may && answer.places.iter().any(again) {
            told.push(*place);
        }
        read.for_each(&mut add);
    }
    // A stretch of a code that looks like a shorter one.
    let grounds: Vec<([[f64; 2]; 4], usize)> = codes
        .iter()
        .map(|code| (ground(code), code.text.len()))
        .collect();
    codes.retain(|code| {
        !(grounds.iter()).any(|(longer, length)| {
            *length > code.text.len() && holds_middle(longer, &ground(code))
        })
    });
    let told = told
        .into_iter()
        .filter(|place| !codes.iter().any(|code| at_one(&ground(code), place)))
        .map(|place| crate::around(&place))
        .collect();
    (codes, told)
}

/// The size of a linear code drawn, in millimeters.
fn size_of(sample: &Sample, how: &How) -> [f64; 2] {
    let Modules::Bars(widths) = &sample.modules else {
        unreachable!("a linear code");
    };
    let long = widths.iter().sum::<f64>() * how.module;
    if how.turns.is_multiple_of(2) {
        [long, how.height]
    } else {
        [how.height, long]
    }
}

/// What is wrong when the codes found are not those of `samples` alone, each once, or something
/// is told.
fn wrong(samples: &[&Sample], (codes, told): &(Vec<Code>, Vec<[f64; 4]>)) -> Option<String> {
    let all = samples
        .iter()
        .all(|sample| codes.iter().filter(|code| is(code, sample)).count() == 1);
    if all && codes.len() == samples.len() && told.is_empty() {
        return None;
    }
    let read: Vec<String> = codes
        .iter()
        .map(|code| format!("{:?} {:?}", code.kind, code.text))
        .collect();
    Some(format!("read {read:?}, told {told:?}"))
}

/// A thin code alone, 6 mm high, 10 mm from the plate's edges and `3 step + step / 8` pixels of
/// 300 ppi off them, through both looks: the steps spread over the grid of squares of 24 pixels
/// and over a pixel.
fn thin(sample: &Sample, module: f64, step: u32, turns: u8) -> Option<String> {
    let off = 10.0 + MM / 300.0 * f64::from(step) * (3.0 + 1.0 / 8.0);
    let how = How {
        at: [off, off],
        module,
        height: 6.0,
        turns,
        ..How::default()
    };
    let [wide, high] = size_of(sample, &how);
    let found = looks([wide + 21.0, high + 21.0], |plate| {
        draw(plate, sample, &how);
    });
    wrong(&[sample], &found)
        .map(|what| format!("{}, {module} mm, step {step}: {what}", name(sample)))
}


fn thin_codes() -> Vec<Sample> {
    vec![
        ten(),
        sound(Type::Code128),
        code("4006381333931"),
        code("02739175"),
        code("15400141288763"),
    ]
}

#[test]
fn a_thin_linear_code_is_found_and_read() {
    let mut failed = Vec::new();
    for sample in &thin_codes() {
        for module in [0.13, 0.15, 0.17] {
            failed.extend((0..8).filter_map(|step| thin(sample, module, step, 0)));
        }
    }
    assert!(failed.is_empty(), "{} of 120: {failed:#?}", failed.len());
}

#[test]
fn a_thin_code_turned_is_found_and_read() {
    let mut failed = Vec::new();
    for module in [0.13, 0.17] {
        failed.extend((0..8).filter_map(|step| thin(&ten(), module, step, 1)));
    }
    // The UPC-E needs the ends of a zone, here across a turned code's bars.
    let upc_e = code("02739175");
    failed.extend((0..8).filter_map(|step| thin(&upc_e, 0.13, step, 1)));
    assert!(failed.is_empty(), "{} of 24: {failed:#?}", failed.len());
}


fn thin_ten(at: [f64; 2], turns: u8) -> How {
    How {
        at,
        module: 0.13,
        height: 6.0,
        turns,
        ..How::default()
    }
}

#[test]
fn two_linear_codes_one_under_the_other_are_both_read() {
    let upc = code("036000291452");
    let over = How {
        at: [10.0, 10.0],
        module: 0.33,
        height: 15.0,
        ..How::default()
    };
    let under = thin_ten([10.0, 28.0], 0);
    let ([wide, _], [long, high]) = (size_of(&upc, &over), size_of(&ten(), &under));
    let found = looks([wide.max(long) + 20.0, 28.0 + high + 10.0], |plate| {
        draw(plate, &upc, &over);
        draw(plate, &ten(), &under);
    });
    assert_eq!(wrong(&[&upc, &ten()], &found), None);
}

#[test]
fn a_linear_code_beside_a_qr_code_is_read() {
    let qr = code("IFPDF VIEW 1");
    let square = How {
        at: [10.0, 10.0],
        module: 0.33,
        ..How::default()
    };
    let side = cells(&qr).len() as f64 * 0.33;
    let beside = thin_ten([10.0 + side + 4.0, 10.0], 0);
    let [long, high] = size_of(&ten(), &beside);
    let found = looks([20.0 + side + 4.0 + long, 20.0 + side.max(high)], |plate| {
        draw(plate, &qr, &square);
        draw(plate, &ten(), &beside);
    });
    assert_eq!(wrong(&[&qr, &ten()], &found), None);
}

#[test]
fn a_code_beside_a_rule_is_read_and_told() {
    let (rule, ground) = ([0.3, 21.0], [10.0, 21.0]);
    // Left, right and, by the drawing upright, at an angle; a ground is dark for 10 modules or
    // more, and here a line parts it so near that the light beyond it says nothing.
    let cells = [
        (Type::Itf14, 0.0, 0, Some(rule)),
        (Type::Itf14, 0.0, 2, Some(rule)),
        (Type::Itf14, 30.0, 2, Some(rule)),
        (Type::Itf14, 0.0, 2, Some(ground)),
        (Type::Itf14, 0.0, 2, None),
        (Type::UpcE, 0.0, 0, Some(rule)),
        (Type::UpcE, 0.0, 2, Some(rule)),
        (Type::UpcE, 30.0, 2, Some(rule)),
        (Type::UpcE, 0.0, 2, None),
    ];
    let mut failed = Vec::new();
    for (kind, angle, side, beside) in cells {
        let sample = first_of(kind);
        let how = How {
            at: [22.0, 22.0],
            module: 0.33,
            height: 15.0,
            angle,
            ..How::default()
        };
        let found = looks(extent(&sample, &how).map(|side| side + 22.0), |plate| {
            draw(plate, &sample, &how);
            if let Some(size) = beside {
                let apart = 2.0 * how.module;
                let mut fill = |apart, size| {
                    plate.fill_turned(block(&sample, &how, side, apart, size), 255);
                };
                fill(apart, size);
                if size == ground {
                    fill(2.0 * apart + ground[0], rule);
                }
            }
        });
        let word = found.0.iter().any(|code| code.tight) != beside.is_some();
        let what = wrong(&[&sample], &found).or(word.then(|| "the wrong word".to_string()));
        failed.extend(what.map(|what| format!("{kind:?}, {angle}°, {side}, {beside:?}: {what}")));
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// An ITF whose first 14 digits pass the check of an ITF-14, and the widths of a stop follow them;
/// its wide elements `ratio` modules.
fn longer_itf(ratio: f64) -> Sample {
    let text = "0538023427078956";
    let widths = crate::linear::elements(Type::Itf, text, &[]).unwrap();
    Sample {
        kind: Type::Itf,
        text: text.to_string(),
        add_on: None,
        verdict: Verdict::None,
        modules: Modules::Bars(widths.iter().map(|one| one.modules(ratio)).collect()),
    }
}

#[test]
fn a_longer_itf_holds_no_itf_14() {
    // The edge, in millimeters, 5 modules beyond that stop; and in the last half millimeter of the
    // wide space after it, 152.16 to 155.2 mm, where the light is over `EDGE`.
    for (ratio, edge) in [(2.5, 142.5), (3.0, 154.9)] {
        let sample = longer_itf(ratio);
        let how = How {
            at: [15.0, 15.0],
            module: 1.016,
            height: 15.0,
            ..How::default()
        };
        let mut plate = Plate::new(extent(&sample, &how).map(|side| side + 15.0), 300.0);
        draw(&mut plate, &sample, &how);
        let bits = plate.bits(|_, _| false);
        let codes = all(&bits, 300.0).codes;
        assert!(
            matches!(codes.as_slice(), [code] if is(code, &sample)),
            "{ratio}, whole: {codes:?}"
        );
        // The area ends there, and a larger one reads it whole.
        let pixel = (edge * 300.0 / MM) as u32;
        let cut = read_area(&bits, [0, 0, pixel, bits.height()], 300.0);
        assert!(cut.codes.is_empty(), "{ratio}, cut: {:?}", cut.codes);
        assert!(cut.cut.iter().any(|one| one.told), "{ratio}: {cut:?}");
    }
    // The page itself ends there: nothing more can be drawn, and the check is right.
    let sample = longer_itf(3.0);
    let how = How {
        at: [15.0, 15.0],
        module: 1.016,
        height: 15.0,
        ..How::default()
    };
    let mut plate = Plate::new([154.9, 45.0], 300.0);
    draw(&mut plate, &sample, &how);
    let codes = all(&plate.bits(|_, _| false), 300.0).codes;
    assert!(
        matches!(codes.as_slice(), [code] if code.kind == Type::Itf14 && code.tight),
        "the page's edge: {codes:?}"
    );
}

/// The page's own edge `light` modules beyond a code's last bar.
#[test]
fn a_code_at_the_page_edge() {
    let at_edge = |sample: &Sample, light: f64| {
        let how = How {
            at: [12.0, 12.0],
            module: 0.508,
            height: 15.0,
            ..How::default()
        };
        let [right, foot] = extent(sample, &how);
        let mut plate = Plate::new([right + light * how.module, foot + 12.0], 300.0);
        draw(&mut plate, sample, &how);
        all(&plate.bits(|_, _| false), 300.0)
    };
    for kind in [Type::Itf14, Type::UpcE] {
        let sample = first_of(kind);
        for (light, tight) in [(0.0, true), (3.0, true), (6.0, false)] {
            let codes = at_edge(&sample, light).codes;
            assert!(
                matches!(codes.as_slice(), [code] if is(code, &sample) && code.tight == tight),
                "{kind:?}, {light} modules: {codes:?}"
            );
        }
    }
    // No check digit to prove it.
    let sample = longer_itf(2.5);
    let answer = at_edge(&sample, 3.0);
    let read = |place: &Place| place.read.as_ref().is_some_and(|code| is(code, &sample));
    assert!(answer.codes.is_empty(), "{:?}", answer.codes);
    assert!(answer.places.iter().any(read), "{:?}", answer.places);
}

#[test]
fn a_nutrition_panel_gives_no_place() {
    for form in [Form::Standard, Form::Tabular, Form::Linear] {
        for turned in [false, true] {
            let [wide, high] = panel_size(form);
            let size = if turned { [high, wide] } else { [wide, high] };
            let mut plate = Plate::new([size[0] + 20.0, size[1] + 20.0], 300.0);
            panel(&mut plate, [10.0, 10.0], form, turned);
            nothing(&format!("{form:?}, turned {turned}"), &plate);
        }
    }
}

#[test]
fn a_code_beside_a_nutrition_panel_is_read_and_the_panel_not_told() {
    let [wide, high] = panel_size(Form::Standard);
    let mut failed = Vec::new();
    for turned in [false, true] {
        // Its bars along the rules, 3 mm beside the panel, as on a label.
        let (how, size) = if turned {
            let how = thin_ten([20.0, 10.0 + wide + 3.0], 0);
            let [_, code] = size_of(&ten(), &how);
            (how, [high + 20.0, 10.0 + wide + 3.0 + code + 10.0])
        } else {
            let how = thin_ten([10.0 + wide + 3.0, 20.0], 1);
            let [code, _] = size_of(&ten(), &how);
            (how, [10.0 + wide + 3.0 + code + 10.0, high + 20.0])
        };
        let found = looks(size, |plate| {
            panel(plate, [10.0, 10.0], Form::Standard, turned);
            draw(plate, &ten(), &how);
        });
        failed.extend(wrong(&[&ten()], &found).map(|what| format!("turned {turned}: {what}")));
        // The first look alone, which `looks` tells only through a place found again: every place
        // within the code's frame and 4.5 mm around (two squares and rounding), none on the panel.
        let mut plate = Plate::new(size, 300.0);
        let [p0, q0, p1, q1] = panel(&mut plate, [10.0, 10.0], Form::Standard, turned);
        let [c0, d0, c1, d1] = draw(&mut plate, &ten(), &how);
        for place in all(&plate.bits(|_, _| false), 300.0).places {
            let [x0, y0, x1, y1] = place.rect.map(|side| side * MM / 300.0);
            let near = x0 >= c0 - 4.5 && y0 >= d0 - 4.5 && x1 <= c1 + 4.5 && y1 <= d1 + 4.5;
            let on_panel = x0 < p1 && p0 < x1 && y0 < q1 && q0 < y1;
            if !near || on_panel {
                failed.push(format!(
                    "turned {turned}: a place at 300 ppi {:?}",
                    place.rect
                ));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn the_word_sums_are_the_pixel_sums() {
    let mut dice = Dice(7);
    let mut noise = Plate::new([60.0, 60.0], 300.0);
    for sample in &mut noise.samples {
        *sample = if dice.roll().is_multiple_of(2) {
            255
        } else {
            0
        };
    }
    let mut plates = vec![("noise", noise)];
    for (name, degrees) in [("+30", 30.0f64), ("-30", -30.0)] {
        // Lines two pixels wide, five apart.
        let mut lines = Plate::new([60.0, 60.0], 300.0);
        let (sin, cos) = degrees.to_radians().sin_cos();
        let wide = lines.width as usize;
        for (index, sample) in lines.samples.iter_mut().enumerate() {
            let (x, y) = ((index % wide) as f64, (index / wide) as f64);
            *sample = if (x * cos + y * sin).rem_euclid(5.0) < 2.0 {
                255
            } else {
                0
            };
        }
        plates.push((name, lines));
    }
    for (name, plate) in &plates {
        let bits = plate.bits(|_, _| false);
        let pixel = |x: u32, y: u32| i32::from(bits.get(x.into(), y.into()).unwrap());
        // Across the edge of a word; across the edges of four tiles, and of words.
        for (side, at) in [24, 16]
            .into_iter()
            .flat_map(|side| [(side, [59, 10]), (side, [249, 247])])
        {
            let [x0, y0] = at;
            let mut count = Sums::default();
            for y in y0..y0 + side {
                for x in x0..x0 + side {
                    count.h += u32::from(pixel(x, y) != pixel(x + 1, y));
                    count.v += u32::from(pixel(x, y) != pixel(x, y + 1));
                    if x + 1 < x0 + side && y + 1 < y0 + side {
                        let (a, b) = (pixel(x, y), pixel(x + 1, y));
                        let (c, d) = (pixel(x, y + 1), pixel(x + 1, y + 1));
                        let (gx, gy) = (b + d - a - c, c + d - a - b);
                        count.xx += (gx * gx) as u32;
                        count.yy += (gy * gy) as u32;
                        count.xy += gx * gy;
                    }
                }
            }
            let words = sums(&bits, at, side);
            assert_eq!(words, count, "{name}, {side} at {at:?}");
            let (xx, yy, xy) = (
                f64::from(count.xx),
                f64::from(count.yy),
                f64::from(count.xy),
            );
            let lambda = (xx + yy + (xx - yy).hypot(2.0 * xy)) / 2.0;
            assert!(
                lambda <= 4.0 * f64::from(count.h + count.v),
                "{name}, {side} at {at:?}"
            );
        }
    }
}

#[test]
fn the_running_sums_are_the_plain_ones() {
    let mut dice = Dice(9);
    let mut noise = Plate::new([60.0, 60.0], 300.0);
    for sample in &mut noise.samples {
        *sample = if dice.roll().is_multiple_of(2) {
            255
        } else {
            0
        };
    }
    let bits = noise.bits(|_, _| false);
    // At the page's own corner, beyond which it is light; across words and tiles; at its far end.
    let far = (bits.width() - 24, bits.height() - 24);
    for (x, y) in [(0, 0), (59, 10), (249, 247), far] {
        let running = smooth(&bits, [x, y], 24);
        let mut plain = Vec::new();
        for (row, column) in (0..26 * 26).map(|index| (index / 26, index % 26)) {
            let (u, v) = (i64::from(x) + column - 1, i64::from(y) + row - 1);
            let around = (0..25).map(|index| (u - 2 + index % 5, v - 2 + index / 5));
            let dark = around.filter(|(u, v)| bits.get(*u, *v) == Some(true));
            plain.push(dark.count() as u8);
        }
        assert_eq!(running, plain, "at {x}, {y}");
    }
}

#[test]
fn a_zone_takes_in_the_line_place_it_holds_off() {
    let bits = Plate::new([100.0, 100.0], 300.0).bits(|_, _| false);
    let field = Field {
        bits: &bits,
        area: [0, 0, bits.width(), bits.height()],
        mm: 300.0 / MM,
    };
    let place = |rect: [f64; 4], told: bool| Place::straight(rect, None, 1200.0, told);
    // A place of the lines half within the zone, reaching past its end.
    let found = Answer {
        codes: Vec::new(),
        places: vec![place([400.0, 210.0, 560.0, 290.0], false)],
        ..Answer::default()
    };
    let zone = place([200.0, 200.0, 500.0, 300.0], true);
    let settled = settle(&field, found, vec![zone]);
    assert_eq!(settled.places, [place([200.0, 200.0, 560.0, 300.0], true)]);
    // A zone 40 pixels along the bars, 3.4 mm, holding off a place of the lines that is told.
    let found = Answer {
        codes: Vec::new(),
        places: vec![place([210.0, 195.0, 490.0, 250.0], true)],
        ..Answer::default()
    };
    let zone = place([200.0, 200.0, 500.0, 240.0], false);
    let settled = settle(&field, found, vec![zone]);
    assert_eq!(settled.places, [place([200.0, 195.0, 500.0, 250.0], true)]);
}

/// Two readings of one code, the smaller one's lines alone by a rule: the larger one is kept, with the
/// word of the quiet zone, whichever came first.
#[test]
fn the_code_kept_has_the_word_of_its_rival() {
    let bits = Plate::new([100.0, 100.0], 300.0).bits(|_, _| false);
    let field = Field {
        bits: &bits,
        area: [0, 0, bits.width(), bits.height()],
        mm: 300.0 / MM,
    };
    let of = |[x0, y0, x1, y1]: [f64; 4]| {
        let corners = [[x0, y1], [x0, y0], [x1, y0], [x1, y1]];
        read_code(Type::Itf14, "15400141288763", corners)
    };
    let large = of([200.0, 200.0, 500.0, 300.0]);
    let mut small = of([200.0, 230.0, 500.0, 270.0]);
    small.tight = true;
    let mut kept = large.clone();
    kept.tight = true;
    for codes in [[&large, &small], [&small, &large]] {
        let found = Answer {
            codes: codes.map(Code::clone).to_vec(),
            ..Answer::default()
        };
        assert_eq!(settle(&field, found, Vec::new()).codes, [kept.clone()]);
    }
}

/// A ground of strokes finer than a code of the least module can be:
/// its zone does not count.
///
#[test]
fn a_zone_finer_than_the_least_module_gives_no_place() {
    // On whole squares of 300 ppi, 24 pixels: strokes a pixel wide a pixel apart, every fifth
    // space three pixels, so no comb; 10 edges in 12 pixels, 9.8 a millimeter, over the 7.7 of
    // one edge in 0.13 mm.
    let pixel = MM / 300.0;
    let mut fine = Plate::new([960.0 * pixel, 600.0 * pixel], 300.0);
    for cycle in 0..40 {
        for stroke in 0..5 {
            let at = f64::from(240 + 12 * cycle + 2 * stroke) * pixel;
            fine.fill([at, 240.0 * pixel, at + pixel, 360.0 * pixel], 255);
        }
    }
    nothing("strokes finer than 0.13 mm", &fine);
}

/// the bound of a plate's bits counts the tiles really made of noise, whole ones
/// where the page's sides are no multiple of 256.
#[test]
fn the_most_bits_are_those_of_noise() {
    let side = 300;
    let mut bits = Bits::new(side, side);
    let mut seed = 1u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) as u8
    };
    for (column, row) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let samples: Vec<u8> = (0..256 * 256).map(|_| noise()).collect();
        bits.set_tile(column, row, &samples, 256);
    }
    assert_eq!(bits.held(), Bits::most(side, side));
}

// what is cut.

/// The pixels of a tile.
const TILE: u32 = 256;

/// The answer of the area on one side of a border of tiles at 300 ppi that cuts the code from
/// `side` (0 left, 1 above, 2 right, 3 below of the area), its middle 3.1 mm inside, the tiles
/// beyond not drawn; and the code's rectangle in pixels.
fn cut_from(sample: &Sample, how: How, size: [f64; 2], side: usize) -> (Answer, [f64; 4]) {
    cut_at(sample, how, size, side, 3.1).0
}

/// `cut_from` with the code's middle `inward` millimeters inside the area, and the plate's bits
/// drawn whole.
fn cut_at(
    sample: &Sample,
    how: How,
    size: [f64; 2],
    side: usize,
    inward: f64,
) -> ((Answer, [f64; 4]), Bits) {
    let tile = f64::from(TILE) * MM / 300.0;
    // The border on the axis the side cuts, with room for the code on either side of it.
    let axis = side % 2;
    let tiles = ((size[axis] / 2.0 + 8.2) / tile).ceil();
    let border = tiles * tile;
    let inward = if side < 2 { inward } else { -inward };
    let mut at = [5.0, 5.0];
    at[axis] = border + inward - size[axis] / 2.0;
    let mut extent = [size[0] + 10.0, size[1] + 10.0];
    // Room for the code's far end, moved inward.
    extent[axis] = (border + size[axis] / 2.0 + 8.2).max(border + inward + size[axis] / 2.0 + 5.0);
    let mut plate = Plate::new(extent, 300.0);
    let frame = draw(&mut plate, sample, &How { at, ..how });
    let line = tiles as u32;
    let beyond = |column: u32, row: u32| {
        let at = if axis == 0 { column } else { row };
        if side < 2 { at < line } else { at >= line }
    };
    let bits = plate.bits(beyond);
    let mut area = [0, 0, bits.width(), bits.height()];
    if side < 2 {
        area[axis] = line * TILE;
    } else {
        area[axis + 2] = line * TILE;
    }
    let answer = read_area(&bits, area, 300.0);
    let whole = plate.bits(|_, _| false);
    ((answer, frame.map(|side| side * 300.0 / MM)), whole)
}

#[test]
fn what_an_edge_cuts_is_named() {
    let module = 0.4;
    let mut samples: Vec<Sample> = codes()
        .into_iter()
        .filter(|sample| match &sample.modules {
            Modules::Cells(rows) => rows[0].len() as f64 * module > 6.0,
            Modules::Bars(_) => false,
        })
        .collect();
    let upc_e = codes().into_iter().find(|sample| sample.kind == Type::UpcE);
    samples.extend(upc_e);
    let mut lost = Vec::new();
    for sample in &samples {
        for turns in 0..4 {
            let how = How {
                module,
                turns,
                ..How::default()
            };
            let size = match &sample.modules {
                Modules::Cells(rows) if turns % 2 == 0 => [rows[0].len(), rows.len()],
                Modules::Cells(rows) => [rows.len(), rows[0].len()],
                Modules::Bars(_) => [0, 0],
            };
            let size = match size {
                [0, 0] => size_of(sample, &how),
                cells => cells.map(|cells| cells as f64 * module),
            };
            for side in 0..4 {
                let (answer, frame) = cut_from(sample, how, size, side);
                if !answer.cut.iter().any(|cut| meet(cut.rect, frame)) {
                    lost.push(format!("{} turned {turns}, from {side}", name(sample)));
                }
            }
        }
    }
    assert!(lost.is_empty(), "nothing named: {lost:#?}");
    // Nothing is cut where the area is the page: noise of cells of 3 pixels, a fine screen.
    let mut dice = Dice(15);
    let mut noise = Plate::new([SIDE / 4.0, SIDE / 4.0], 300.0);
    let width = noise.width as usize;
    let cells: Vec<u8> = (0..width * width / 9 + width)
        .map(|_| dice.roll() as u8)
        .collect();
    for (index, sample) in noise.samples.iter_mut().enumerate() {
        let (x, y) = (index % width / 3, index / width / 3);
        *sample = cells[y * width.div_ceil(3) + x];
    }
    let mut screen = Plate::new([SIDE / 4.0, SIDE / 4.0], 300.0);
    let cell = std::f64::consts::TAU * 150.0 / 300.0;
    for (index, sample) in screen.samples.iter_mut().enumerate() {
        let (x, y) = ((index % width) as f64, (index / width) as f64);
        let dot = ((x * cell).cos() + (y * cell).cos() + 2.0) / 4.0;
        *sample = if dot < 0.5 { 255 } else { 0 };
    }
    for (what, plate) in [("noise", &noise), ("a fine screen", &screen)] {
        nothing(what, plate);
    }
}



/// The far corner of the rectangle around a code drawn `how`, in millimeters.
fn extent(sample: &Sample, how: &How) -> [f64; 2] {
    let corners = corners(sample, how);
    let most = |axis: usize| {
        (corners.iter())
            .map(|corner| corner[axis])
            .fold(0.0, f64::max)
    };
    [most(0), most(1)]
}

/// A plate with the code drawn `how`, 6 mm and more beyond the rectangle around it.
fn turned_plate(sample: &Sample, how: &How, ppi: f64) -> Plate {
    let [x1, y1] = extent(sample, how);
    let mut plate = Plate::new([x1 + 6.0, y1 + 6.0], ppi);
    draw(&mut plate, sample, how);
    plate
}

/// What is wrong with the codes read of one drawn `how`: not one, not of `sample`, its turn more
/// than a degree from `turn`, or a corner farther than a module from the one drawn.
fn off(codes: &[Code], sample: &Sample, how: &How, ppi: f64, turn: f64) -> Option<String> {
    let [code] = codes else {
        let read: Vec<_> = codes.iter().map(|code| (code.kind, &code.text)).collect();
        return Some(format!("{}: read {read:?}", name(sample)));
    };
    let drawn = corners(sample, how).map(|corner| corner.map(|side| side * ppi / MM));
    let module = how.module * ppi / MM;
    let far = (code.corners.iter().zip(&drawn))
        .map(|(one, other)| (one[0] - other[0]).hypot(one[1] - other[1]))
        .fold(0.0, f64::max);
    let apart = (f64::from(code.turn()) - turn).rem_euclid(360.0);
    let apart = apart.min(360.0 - apart);
    let right = is(code, sample) && code.light == how.light;
    (!right || apart > 1.0 || far > module).then(|| {
        format!(
            "{}: turn {}, a corner {far:.1} pixels off: {code:?}",
            name(sample),
            code.turn()
        )
    })
}

/// What is wrong with the first look at 300 ppi at a code drawn `how`: `off`, or a place.
fn first_look(sample: &Sample, how: &How) -> Option<String> {
    let plate = turned_plate(sample, how, 300.0);
    let answer = all(&plate.bits(|_, _| false), 300.0);
    let places = (!answer.places.is_empty()).then(|| format!("places {:?}", answer.places));
    (off(&answer.codes, sample, how, 300.0, how.angle).or(places))
        .map(|what| format!("{} mm at {}°: {what}", how.module, how.angle))
}

fn first_of(kind: Type) -> Sample {
    let of = |sample: &Sample| sample.kind == kind && sample.add_on.is_none();
    codes().into_iter().find(of).unwrap()
}

#[test]
fn a_linear_code_at_any_angle_is_read() {
    use Type::{Code39, Code128, Ean8, Ean13, Itf14, UpcE};
    let samples = [Ean13, Ean8, UpcE, Itf14, Code128, Code39].map(first_of);
    let [ean, .., code39] = &samples;
    let how = |module: f64, angle: f64| How {
        module,
        angle,
        ..How::default()
    };
    let mut failed = Vec::new();
    for sample in &samples {
        for angle in [12.0, 30.0, 45.0] {
            failed.extend(first_look(sample, &how(0.33, angle)));
        }
        // Half a pixel aside.
        let aside = How {
            at: [5.0 + MM / 600.0, 5.0],
            ..how(0.33, 45.0)
        };
        failed.extend(first_look(sample, &aside));
    }
    for sample in [ean, code39] {
        for angle in [135.0, 210.0, 300.0] {
            failed.extend(first_look(sample, &how(0.33, angle)));
        }
    }
    // Its corners within a module: the turn over enough rows along the bars.
    let sound = |sample: &Sample| sample.text == "LOT-12345" && sample.verdict == Verdict::Right;
    let lot = codes().into_iter().find(sound).unwrap();
    failed.extend(first_look(&lot, &how(0.3, 160.0)));
    // Read with doubt, then by one look; never wrong.
    for sample in &samples {
        for angle in [30.0, 45.0] {
            let how = how(0.25, angle);
            let [wide, high] = extent(sample, &how);
            let found = looks([wide + 6.0, high + 6.0], |plate| {
                draw(plate, sample, &how);
            });
            let what =
                wrong(&[sample], &found).or_else(|| off(&found.0, sample, &how, 300.0, angle));
            failed.extend(what.map(|what| format!("0.25 mm at {angle}°: {what}")));
        }
    }


    let straight = how(0.33, STRAIGHT - 0.5);
    let plate = turned_plate(ean, &straight, 300.0);
    let codes = all(&plate.bits(|_, _| false), 300.0).codes;
    if !matches!(&codes[..], [code] if is(code, ean) && code.turn() == 0) {
        failed.push(format!("{}°: {codes:?}", straight.angle));
    }
    failed.extend(first_look(ean, &how(0.33, 6.0)));
    assert!(failed.is_empty(), "{} failed: {failed:#?}", failed.len());
}

#[test]
fn a_thin_code_at_an_angle_is_read() {
    let ean = code("4006381333931");
    let (code128, itf) = (first_of(Type::Code128), first_of(Type::Itf14));
    let mut failed = Vec::new();
    // The agreement of sums of pixels, twice; half the density; half of it on squares that agree
    // by the pixels; a reading in doubt in the whole of its zone; a zone of no square at the full
    // density, longer than one widened across its bars may be.
    for (sample, ppi, module, height, angle) in [
        (&ean, 300.0, 0.13, 8.0, 30.0),
        (&code128, 300.0, 0.13, 8.0, 20.0),
        (&ean, 200.0, 0.17, 8.0, 30.0),
        (&ean, 200.0, 0.15, 8.0, 45.0),
        (&ean, 300.0, 0.2, 8.0, 30.0),
        (&itf, 300.0, 1.016, 32.0, 30.0),
    ] {
        let how = How {
            at: [10.0, 10.0],
            module,
            height,
            angle,
            ..How::default()
        };
        let [wide, high] = extent(sample, &how);
        let found = looks_at([wide + 10.0, high + 10.0], ppi, |plate| {
            draw(plate, sample, &how);
        });
        failed.extend(wrong(&[sample], &found).map(|what| {
            format!(
                "{}, {module} mm at {angle}°, {ppi} ppi: {what}",
                name(sample)
            )
        }));
    }
    assert!(failed.is_empty(), "{} failed: {failed:#?}", failed.len());
}

#[test]
fn a_matrix_code_at_any_angle_is_read() {
    let of = |kind: Type, rows: usize, columns: usize| {
        let sides = |sample: &Sample| match &sample.modules {
            Modules::Cells(cells) => (cells.len(), cells[0].len()) == (rows, columns),
            Modules::Bars(_) => false,
        };
        codes()
            .into_iter()
            .find(|sample| sample.kind == kind && sides(sample))
            .unwrap()
    };
    let (qr1, qr25) = (of(Type::Qr, 21, 21), of(Type::Qr, 117, 117));
    let (qr2, qr3, qr7) = (
        of(Type::Gs1Qr, 25, 25),
        of(Type::Gs1Qr, 29, 29),
        of(Type::Qr, 45, 45),
    );
    let (dm10, dm22) = (
        of(Type::DataMatrix, 10, 10),
        of(Type::Gs1DataMatrix, 22, 22),
    );
    let (dm8, dm32) = (of(Type::DataMatrix, 8, 32), of(Type::DataMatrix, 32, 32));
    let how = |module: f64, angle: f64| How {
        module,
        angle,
        ..How::default()
    };
    let mut failed = Vec::new();
    for sample in [&qr1, &qr25, &dm10, &dm22, &dm8] {
        for angle in [12.0, 30.0, 45.0] {
            failed.extend(first_look(sample, &how(0.5, angle)));
        }
    }
    for sample in [&qr1, &dm10] {
        failed.extend(first_look(sample, &how(0.5, 210.0)));
        let light = How {
            light: true,
            ..how(0.5, 30.0)
        };
        failed.extend(first_look(sample, &light).map(|what| format!("light, {what}")));
    }
    for sample in [&qr2, &qr3, &qr7, &dm32] {
        failed.extend(first_look(sample, &how(0.5, 30.0)));
    }
    // The finders alone are candidates; the code around one is over 100 mm a side.
    failed.extend(first_look(&qr1, &how(3.0, 30.0)));
    // Read, or by a look at 600 ppi.
    for sample in [&qr2, &dm22] {
        let how = how(0.25, 30.0);
        let [wide, high] = extent(sample, &how);
        let found = looks([wide + 6.0, high + 6.0], |plate| {
            draw(plate, sample, &how);
        });
        let what = wrong(&[sample], &found).or_else(|| off(&found.0, sample, &how, 300.0, 30.0));
        failed.extend(what.map(|what| format!("0.25 mm: {what}")));
    }
    // Its row 0 light between two finders: the rest stops a module under the top.
    failed.extend(first_look(&light_edge(), &how(1.0, 30.0)));
    assert!(failed.is_empty(), "{} failed: {failed:#?}", failed.len());
}

#[test]
fn a_turned_code_is_listed_once_with_its_own_turn() {
    // A code at 30°, 400 pixels long and 200 high, and two readings of it by straight lines: a few
    // lines each, slivers that slant.
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let on = |along: f64, down: f64| {
        [
            500.0 + along * cos - down * sin,
            100.0 + along * sin + down * cos,
        ]
    };
    let whole = [
        on(0.0, 200.0),
        on(0.0, 0.0),
        on(400.0, 0.0),
        on(400.0, 200.0),
    ];
    let ean = |corners| read_code(Type::Ean13, "4006381333931", corners);
    let sliver = |down: f64| {
        let [[x0, y0], [x1, y1]] = [on(0.0, down), on(400.0, down)];
        [
            [x0, y0 + 6.0],
            [x0, y0 - 6.0],
            [x1, y1 - 6.0],
            [x1, y1 + 6.0],
        ]
    };
    let mut codes = vec![ean(sliver(100.0)), ean(sliver(150.0))];
    together(&mut codes, vec![ean(whole)]);
    let corners: Vec<_> = codes.iter().map(|code| code.corners).collect();
    assert_eq!(corners, [whole], "two slivers and the turned code");

    // The straight places in it: one goes where the turned code is read; where a turned place alone
    // holds it, it keeps its look.
    let small = |[x, y]: [f64; 2]| [x - 20.0, y - 10.0, x + 20.0, y + 10.0];
    let rect = small(on(300.0, 170.0));
    let straight = |read: Option<Code>| Answer {
        places: vec![Place::straight(rect, read, 1200.0, true)],
        ..Answer::default()
    };
    let read = Answer {
        codes: vec![ean(whole)],
        ..Answer::default()
    };
    assert_eq!(both(straight(None), read.clone()), read, "on a code read");
    let place = Place {
        rect: crate::around(&whole),
        read: None,
        again: 1200.0,
        told: true,
        corners: whole,
        turn: 30.0,
    };
    let alone = Answer {
        places: vec![place],
        ..Answer::default()
    };
    let doubt = ean(crate::square(rect));
    let places = both(straight(Some(doubt)), alone).places;
    assert_eq!(places.len(), 2, "on a turned place: {places:?}");

    // Through both looks.
    let how = How {
        at: [10.0, 10.0],
        module: 0.2,
        angle: 6.0,
        ..How::default()
    };
    let sample = code("4006381333931");
    let [wide, high] = extent(&sample, &how);
    let found = looks([wide + 10.0, high + 10.0], |plate| {
        draw(plate, &sample, &how);
    });
    assert_eq!(wrong(&[&sample], &found), None);
    assert_eq!(found.0[0].turn(), 6);

    // Thin codes whose slivers or places stood beside the turned reading, or gave its corners.
    let cells = [
        (Type::Ean13, 0.25, 18.0, 297.9, [10.394, 10.701]),
        (Type::Itf14, 0.25, 20.0, 117.0, [10.560, 10.890]),
        (Type::UpcE, 0.25, 20.0, 241.4, [10.366, 10.973]),
        (Type::Ean13, 0.264, 14.0, 314.8, [10.921, 10.874]),
        (Type::Code128, 0.25, 17.0, 107.7, [10.566, 10.575]),
    ];
    let cells = cells.map(|(kind, module, height, angle, at)| {
        let how = How {
            at,
            module,
            height,
            angle,
            ..How::default()
        };
        turned_cell(&sound(kind), &how, None, angle)
    });
    let failed: Vec<String> = cells.into_iter().flatten().collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The sound code of a type that the cells of turned codes draw.
fn sound(kind: Type) -> Sample {
    let lot = |of: &Sample| of.text == "LOT-12345" && of.verdict == Verdict::Right;
    match kind {
        Type::Code128 => codes().into_iter().find(lot).unwrap(),
        Type::Code39 => ten(),
        _ => first_of(kind),
    }
}

/// What is wrong with a turned code through both looks: not read, or not once, or something told
/// beside it, or its turn not `turn`. `stripe`: its damage, of so many modules over the whole
/// height from 40 % of the length, light or dark.
fn turned_cell(
    sample: &Sample,
    how: &How,
    stripe: Option<(f64, bool)>,
    turn: f64,
) -> Option<String> {
    let shown = match stripe {
        Some((modules, true)) => bleached(sample, modules),
        Some((modules, false)) => smeared(sample, modules),
        None => sample.clone(),
    };
    let found = looks(extent(&shown, how).map(|side| side + 12.0), |plate| {
        draw(plate, &shown, how);
    });
    let turns: Vec<u16> = found.0.iter().map(Code::turn).collect();
    let apart = |of: &u16| {
        let apart = (f64::from(*of) - turn).rem_euclid(360.0);
        apart.min(360.0 - apart)
    };
    // A turn within 2° of a quarter turn is that quarter turn.
    let wrong = wrong(&[sample], &found)
        .or_else(|| turns.iter().any(|turn| apart(turn) > 2.0).then(String::new));
    wrong.map(|what| {
        let (kind, module, angle) = (sample.kind, how.module, how.angle);
        format!("{kind:?} {module} mm at {angle}°: turns {turns:?}, {what}")
    })
}

/// [`smeared`] with a light stripe: the bars are gone there.
fn bleached(sample: &Sample, modules: f64) -> Sample {
    let Modules::Bars(widths) = &sample.modules else {
        unreachable!("a linear code");
    };
    let from = 0.4 * widths.iter().sum::<f64>();
    let to = from + modules;
    let (mut bars, mut at) = (Vec::new(), 0.0);
    for (index, wide) in widths.iter().enumerate() {
        let end = at + wide;
        if index % 2 == 0 {
            let parts = [[at, end.min(from)], [at.max(to), end]];
            bars.extend(parts.into_iter().filter(|[from, to]| to > from));
        }
        at = end;
    }
    let ends = bars.into_iter().flatten().collect::<Vec<f64>>();
    Sample {
        modules: Modules::Bars(ends.windows(2).map(|two| two[1] - two[0]).collect()),
        ..sample.clone()
    }
}

#[test]
fn a_damaged_turned_code_is_read_once() {
    // The first Code 128 is read by a sliver alone, which has no turn but the quarter turn near it.
    let cells = [
        (Type::Code39, 0.25, 15.0, 270.3, [10.545, 10.228], 2.0, true),
        (Type::UpcE, 0.5, 11.0, 268.9, [10.813, 10.444], 2.0, false),
        (
            Type::Code128,
            0.25,
            20.0,
            346.1,
            [10.500, 10.754],
            2.0,
            true,
        ),
        (Type::Itf14, 0.5, 10.0, 53.5, [10.227, 10.730], 1.0, true),
        (Type::UpcE, 0.3, 12.0, 16.3, [10.045, 10.974], 2.0, false),
        (Type::Code128, 0.3, 10.0, 272.7, [10.990, 10.613], 2.0, true),
    ];
    let cells = cells.map(|(kind, module, height, angle, at, wide, light)| {
        let how = How {
            at,
            module,
            height,
            angle,
            ..How::default()
        };
        let turn = if angle == 346.1 { 0.0 } else { angle };
        turned_cell(&sound(kind), &how, Some((wide, light)), turn)
    });
    let failed: Vec<String> = cells.into_iter().flatten().collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Equal codes, one above the other: neither is a band of the other, nor its double.
#[test]
fn two_equal_codes_stay_two() {
    let sample = code("4006381333931");
    for angle in [0.0f64, 30.0] {
        let how = |at| How {
            at,
            module: 0.33,
            height: 10.0,
            angle,
            ..How::default()
        };
        // 1.5 mm between them along their bars.
        let (sin, cos) = angle.to_radians().sin_cos();
        let one = how([20.0, 12.0]);
        let [a, b] = [corners(&sample, &one), corners(&sample, &how([20.0, 30.0]))];
        let by = [0, 1].map(|axis| a[1][axis] - b[1][axis] + 11.5 * [-sin, cos][axis]);
        let other = how([20.0 + by[0], 30.0 + by[1]]);
        let [size, more] = [extent(&sample, &one), extent(&sample, &other)];
        let size = [size[0].max(more[0]) + 12.0, size[1].max(more[1]) + 12.0];
        let (codes, told) = looks(size, |plate| {
            draw(plate, &sample, &one);
            draw(plate, &sample, &other);
        });
        let right = codes.iter().filter(|code| is(code, &sample)).count();
        let seen = (codes.len(), right, told.len());
        assert_eq!(seen, (2, 2, 0), "{angle}°: {codes:?}, {told:?}");
    }
}

/// The corners of a rectangle in millimeters turned by `angle` degrees clockwise about `about`.
fn turned_rect([x0, y0, x1, y1]: [f64; 4], about: [f64; 2], angle: f64) -> [[f64; 2]; 4] {
    let (sin, cos) = angle.to_radians().sin_cos();
    [[x0, y1], [x0, y0], [x1, y0], [x1, y1]].map(|[x, y]| {
        let (x, y) = (x - about[0], y - about[1]);
        [about[0] + x * cos - y * sin, about[1] + x * sin + y * cos]
    })
}

#[test]
fn nothing_is_found_at_an_angle() {
    let mut halftone = Plate::new([SIDE / 2.0, SIDE / 2.0], 300.0);
    let (turn, width) = (45f64.to_radians(), halftone.width as usize);
    let cell = std::f64::consts::TAU * 133.0 / 300.0;
    for (index, sample) in halftone.samples.iter_mut().enumerate() {
        let (x, y) = ((index % width) as f64, (index / width) as f64);
        let (u, v) = (
            x * turn.cos() + y * turn.sin(),
            y * turn.cos() - x * turn.sin(),
        );
        let tone = 0.1 + 0.8 * x / width as f64;
        let dot = ((u * cell).cos() + (v * cell).cos() + 2.0) / 4.0;
        *sample = if dot < tone { 255 } else { 0 };
    }

    let answer = all(&halftone.bits(|_, _| false), 300.0);
    let added = (answer.places.iter()).any(|place| place.told || place.turned().is_some());
    assert!(
        answer.codes.is_empty() && !added && answer.cut.is_empty(),
        "halftone at 45°: {answer:?}"
    );
    for form in [Form::Standard, Form::Tabular, Form::Linear] {
        let [wide, high] = panel_size(form);
        let side = wide.hypot(high) + 20.0;
        let mut plate = Plate::new([side, side], 300.0);
        let at = [(side - wide) / 2.0, (side - high) / 2.0];
        for [x0, y0, x1, y1] in panel_shapes(form) {
            let rect = [at[0] + x0, at[1] + y0, at[0] + x1, at[1] + y1];
            plate.fill_turned(turned_rect(rect, [side / 2.0; 2], 30.0), 255);
        }
        nothing(&format!("{form:?} at 30°"), &plate);
    }
    let mut text = Plate::new([SIDE, SIDE], 300.0);
    letters(&mut Dice(48), |rect| {
        text.fill_turned(turned_rect(rect, [SIDE / 2.0; 2], 30.0), 255);
    });
    nothing("text at 30°", &text);
    // Equal lines of 0.25 mm, a comb.
    let mut comb = Plate::new([40.0, 40.0], 300.0);
    for line in 0..40 {
        let x = 10.0 + 0.5 * f64::from(line);
        comb.fill_turned(
            turned_rect([x, 14.0, x + 0.25, 26.0], [20.0, 20.0], 30.0),
            255,
        );
    }
    nothing("a comb at 30°", &comb);
}

#[test]
fn what_an_edge_cuts_at_an_angle_is_named() {
    let (ean, qr) = (code("4006381333931"), code("IFPDF VIEW 1"));
    let how = How {
        module: 0.4,
        angle: 30.0,
        ..How::default()
    };
    let size = |sample: &Sample| {
        extent(
            sample,
            &How {
                at: [0.0, 0.0],
                ..how
            },
        )
    };
    let mut lost = Vec::new();
    for sample in [&ean, &qr] {
        for side in 0..4 {
            let ((answer, frame), whole) = cut_at(sample, how, size(sample), side, 3.1);
            if !answer.cut.iter().any(|cut| meet(cut.rect, frame)) {
                lost.push(format!("{} from {side}: nothing named", name(sample)));
            }
            if all(&whole, 300.0).codes.len() != 1 {
                lost.push(format!("{} from {side}: not read whole", name(sample)));
            }
        }
    }
    // Wholly in the area, its upright area across the tiles not drawn.
    for side in 0..4 {
        let inward = size(&ean)[side % 2] / 2.0 + 1.5;
        let ((answer, frame), whole) = cut_at(&ean, how, size(&ean), side, inward);
        let named = answer.cut.iter().any(|cut| meet(cut.rect, frame));
        let read = all(&whole, 300.0).codes.len();
        if !answer.codes.is_empty() || !named || read != 1 {
            lost.push(format!(
                "inside, from {side}: {answer:?}, read whole {read}"
            ));
        }
    }
    // A zone with few squares at the full density, its upright area across the tiles not drawn: told
    // where the squares that need no looser bound make a zone, else named, that the frame grows.
    let lot = |sample: &Sample| sample.text == "LOT-12345" && sample.verdict == Verdict::Right;
    let lot = codes().into_iter().find(lot).unwrap();
    for (module, angle, side, told) in [(0.33, 135.0, 1, true), (0.66, 60.0, 0, false)] {
        let how = How {
            at: [0.0, 0.0],
            module,
            height: 20.0,
            angle,
            ..How::default()
        };
        let size = extent(&lot, &how);
        let ((answer, frame), whole) = cut_at(&lot, how, size, side, size[side] / 2.0 + 1.5);
        let mut cuts = answer.cut.iter().filter(|cut| meet(cut.rect, frame));
        let read = all(&whole, 300.0).codes.len();
        if !cuts.any(|cut| cut.told || !told) || read != 1 {
            lost.push(format!(
                "{module} mm at {angle}°: {answer:?}, read whole {read}"
            ));
        }
    }
    // Two along their bars, 1 mm apart, of two contents:
    // the lower one given alone, the upper is cut.
    let other = code("2987654321096");
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let up = (how.height + 1.0) * cos;
    let lower = How {
        at: [10.0, 10.0 + up],
        ..how
    };
    let upper = How {
        at: [10.0 + (how.height + 1.0) * sin, 10.0],
        ..how
    };
    let [wide, high] = extent(&ean, &lower);
    let mut plate = Plate::new([wide + 20.0, high + 10.0], 300.0);
    draw(&mut plate, &ean, &lower);
    draw(&mut plate, &other, &upper);
    let bits = plate.bits(|_, _| false);
    let given = Turned {
        corners: corners(&ean, &lower).map(|corner| corner.map(|side| side * 300.0 / MM)),
        turn: 30.0,
        matrix: false,
    };
    let area = [0, 0, bits.width(), bits.height()];
    let alone = read_turned(&bits, FRAME, area, 300.0, &[given], &[], &|| false).unwrap();
    lost.extend(off(&alone.codes, &ean, &lower, 300.0, 30.0).map(|what| format!("given: {what}")));
    let around_upper = crate::around(&corners(&other, &upper).map(|c| c.map(|s| s * 300.0 / MM)));
    if !alone.cut.iter().any(|cut| meet(cut.rect, around_upper)) {
        lost.push(format!("the upper not named: {:?}", alone.cut));
    }
    let both = all(&bits, 300.0).codes;
    for (sample, how) in [(&ean, &lower), (&other, &upper)] {
        let one: Vec<Code> = (both.iter())
            .filter(|code| {
                let [x0, y0, x1, y1] = crate::around(&corners(sample, how));
                code.holds([(x0 + x1) / 2.0 * 300.0 / MM, (y0 + y1) / 2.0 * 300.0 / MM])
            })
            .cloned()
            .collect();
        lost.extend(off(&one, sample, how, 300.0, 30.0).map(|what| format!("both: {what}")));
    }
    assert!(lost.is_empty(), "{lost:#?}");
}



/// PG's sizes: the thin bar, the thick bar and the gap, in
/// millimeters; each puts a bar or a gap on another side of a bound of the reader.
const STANDARD: [f64; 3] = [0.5, 1.5, 1.0];
const MINIATURE: [f64; 3] = [0.35, 1.0, 0.65];
const LEAST: [f64; 3] = [0.3, 0.9, 0.55];
const LARGEST: [f64; 3] = [0.7, 2.5, 2.5];
/// PG's least thick bar over its most thin one: the split's bound.
const SPLIT: [f64; 3] = [0.7, 1.3, 0.9];

/// A quarter pixel of 300 ppi, in millimeters.
const QUARTER: f64 = MM / 300.0 / 4.0;

/// PG's figure (4.6): 25 read from the left, 20 from the right.
const FIGURE: [&str; 2] = ["25", "20"];

/// A plate with a Pharmacode drawn `how`, 6 mm and more beyond it; a code left open in its ink
/// stands on a ground to the plate's edges.
fn pharmacode_plate(sample: &Sample, how: &How, ppi: f64) -> Plate {
    let [x1, y1] = extent(sample, how);
    let mut plate = Plate::new([x1 + 6.0, y1 + 6.0], ppi);
    if how.light {
        plate.fill([0.0, 0.0, x1 + 6.0, y1 + 6.0], 255);
    }
    draw(&mut plate, sample, how);
    plate
}

/// What is wrong with the codes read of a Pharmacode drawn `how`: not one; not a Pharmacode whose
/// two readings are `readings`; of another ink; its turn more than a degree from `turn`; or a
/// corner farther than a `thin` bar from the one drawn, the drawn ones gone round by two where
/// their turn is 90 to 269.
fn pharmacode_off(
    codes: &[Code],
    (sample, how): (&Sample, &How),
    ppi: f64,
    thin: f64,
    [text, other]: [&str; 2],
    turn: f64,
) -> Option<String> {
    let [code] = codes else {
        let read: Vec<_> = codes.iter().map(|code| (code.kind, &code.text)).collect();
        return Some(format!("read {read:?}"));
    };
    let mut drawn = corners(sample, how).map(|corner| corner.map(|side| side * ppi / MM));
    let drawn_turn = (how.angle + 90.0 * f64::from(how.turns)).rem_euclid(360.0);
    if (90.0..270.0).contains(&drawn_turn) {
        drawn.rotate_left(2);
    }
    let far = (code.corners.iter().zip(&drawn))
        .map(|(one, other)| (one[0] - other[0]).hypot(one[1] - other[1]))
        .fold(0.0, f64::max);
    let apart = (f64::from(code.turn()) - turn).rem_euclid(360.0);
    let apart = apart.min(360.0 - apart);
    let right = code.kind == Type::Pharmacode
        && code.text == text
        && reversed(&code.text).as_deref() == Some(other)
        && code.light == how.light;
    (!right || apart > 1.0 || far > thin * ppi / MM).then(|| {
        format!(
            "turn {}, a corner {far:.1} pixels off: {code:?}",
            code.turn()
        )
    })
}

/// What is wrong with the first look at `ppi` at a Pharmacode of `size` alone, drawn `how`:
/// `pharmacode_off`, or a place or a cut.
fn pharmacode_alone(
    sample: &Sample,
    how: &How,
    size: [f64; 3],
    ppi: f64,
    readings: [&str; 2],
    turn: f64,
) -> Option<String> {
    let plate = pharmacode_plate(sample, how, ppi);
    let answer = all(&plate.bits(|_, _| false), ppi);
    let more = (!answer.places.is_empty() || !answer.cut.is_empty())
        .then(|| format!("places {:?}, cut {:?}", answer.places, answer.cut));
    let what = pharmacode_off(&answer.codes, (sample, how), ppi, size[0], readings, turn).or(more);
    what.map(|what| {
        format!(
            "{} of {size:?} at {}° and {} quarter turns, {} mm aside, {ppi} ppi: {what}",
            sample.text,
            how.angle,
            how.turns,
            how.at[0] - 6.0
        )
    })
}

#[test]
fn a_pharmacode_is_read_straight() {
    let mut failed = Vec::new();
    let values = [
        (3, ["3", "3"]),
        (4, ["4", "5"]),
        (25, FIGURE),
        (131_070, ["131070", "131070"]),
        (100_000, ["100000", "99680"]),
    ];
    for (value, readings) in values {
        let (sample, how) = pharmacode(value, STANDARD, 0.0, 0.0);
        failed.extend(pharmacode_alone(
            &sample, &how, STANDARD, 300.0, readings, 0.0,
        ));
    }
    // The other sizes; along the least, the largest and the split one, which edges a pixel rounds
    // out.
    for (size, offsets) in [(MINIATURE, 1), (LEAST, 4), (LARGEST, 4), (SPLIT, 4)] {
        for step in 0..offsets {
            let (sample, how) = pharmacode(25, size, 0.0, f64::from(step) * QUARTER);
            failed.extend(pharmacode_alone(&sample, &how, size, 300.0, FIGURE, 0.0));
        }
    }
    // A quarter turn clockwise: read from its other end, its turn brought to 270.
    let (sample, how) = pharmacode(25, STANDARD, 0.0, 0.0);
    let quarter = How { turns: 1, ..how };
    failed.extend(pharmacode_alone(
        &sample,
        &quarter,
        STANDARD,
        300.0,
        ["20", "25"],
        270.0,
    ));
    let light = How { light: true, ..how };
    failed.extend(pharmacode_alone(
        &sample, &light, STANDARD, 300.0, FIGURE, 0.0,
    ));
    // At 150 ppi the least size is a place, read with doubt, and its look at 1200 ppi reads it.
    for step in 0..4 {
        let (sample, how) = pharmacode(25, LEAST, 0.0, f64::from(step) * 2.0 * QUARTER);
        let plate = pharmacode_plate(&sample, &how, 150.0);
        let first = all(&plate.bits(|_, _| false), 150.0);
        let doubt = |place: &Place| place.read.as_ref().is_some_and(|code| code.text == "25");
        if !first.codes.is_empty() || !matches!(&first.places[..], [place] if doubt(place)) {
            failed.push(format!("150 ppi, step {step}: {first:?}"));
        }
        let size = [f64::from(plate.width), f64::from(plate.height)].map(|side| side * MM / 150.0);
        let (codes, told) = looks_at(size, 150.0, |plate| {
            draw(plate, &sample, &how);
        });
        let what = pharmacode_off(&codes, (&sample, &how), 150.0, LEAST[0], FIGURE, 0.0);
        let what = what.or_else(|| (!told.is_empty()).then(|| format!("told {told:?}")));
        failed.extend(what.map(|what| format!("its look, step {step}: {what}")));
    }
    assert!(failed.is_empty(), "{} failed: {failed:#?}", failed.len());
}

#[test]
fn nothing_false_is_read_as_a_pharmacode_and_a_cut_one_is_named() {
    let mut failed = Vec::new();
    // Three bars 0.5 mm wide with gaps of 0.8 mm, `high` millimeters high, between blocks of ink
    // 4 mm wide, `before` and `after` millimeters away; read in a frame, or in the page's search.
    let three = |before: f64, after: f64, high: f64, frame: bool| {
        let (sample, how) = pharmacode(7, [0.5, 1.5, 0.8], 0.0, 0.0);
        let how = How {
            at: [10.0 + before, 6.0],
            height: high,
            ..how
        };
        let end = how.at[0] + 3.0 * 0.5 + 2.0 * 0.8 + after;
        let mut plate = Plate::new([end + 10.0, high + 12.0], 300.0);
        plate.fill([6.0, 6.0, 10.0, 6.0 + high], 255);
        plate.fill([end, 6.0, end + 4.0, 6.0 + high], 255);
        draw(&mut plate, &sample, &how);
        let bits = plate.bits(|_, _| false);
        let area = [0, 0, bits.width(), bits.height()];
        let page = Page { plates: &[], frame };
        (read_among(&bits, page, area, 300.0), sample, how)
    };
    let nothing = |what: &str, answer: &Answer| {
        (!answer.codes.is_empty() || !answer.places.is_empty())
            .then(|| format!("{what}: {:?}, places {:?}", answer.codes, answer.places))
    };
    let (block, ..) = three(2.0, 3.0, 5.0, true);
    failed.extend(nothing("a block 2 mm before", &block));
    // The rule's own edge: "III" alone in 3 mm of light is a Pharmacode, 5 mm high in a frame,
    // where its bars may be 3 mm high (PG's least with two sensor heads).
    let (light, sample, how) = three(3.0, 3.0, 5.0, true);
    let what = pharmacode_off(&light.codes, (&sample, &how), 300.0, 0.5, ["7", "7"], 0.0);
    failed.extend(what.map(|what| format!("3 mm of light: {what}")));
    let (low, ..) = three(3.0, 3.0, 2.5, true);
    failed.extend(nothing("2.5 mm high", &low));
    // In the page's search its bars are 5 mm high (PG's least with one sensor head): 4.5 mm high
    // it is read in a frame and not listed, 6 mm high it is listed.
    let (framed, sample, how) = three(3.0, 3.0, 4.5, true);
    let what = pharmacode_off(&framed.codes, (&sample, &how), 300.0, 0.5, ["7", "7"], 0.0);
    failed.extend(what.map(|what| format!("4.5 mm high, a frame: {what}")));
    let (short, ..) = three(3.0, 3.0, 4.5, false);
    failed.extend(nothing("4.5 mm high, the page's search", &short));
    let (tall, sample, how) = three(3.0, 3.0, 6.0, false);
    let what = pharmacode_off(&tall.codes, (&sample, &how), 300.0, 0.5, ["7", "7"], 0.0);
    failed.extend(what.map(|what| format!("6 mm high, the page's search: {what}")));
    // Rule (C). Two outlined letters "I", strokes of 0.5 mm round a hollow 0.8 mm wide, 10 mm
    // high, 0.8 mm apart: across their middles four bars of 0.5 mm with gaps of 0.8, each ending
    // in its letter's stroke across.
    let mut letters = Plate::new([26.0, 22.0], 300.0);
    for left in [10.0, 12.6] {
        let (right, top, foot) = (left + 1.8, 6.0, 16.0);
        letters.fill([left, top, right, top + 0.5], 255);
        letters.fill([left, foot - 0.5, right, foot], 255);
        letters.fill([left, top, left + 0.5, foot], 255);
        letters.fill([right - 0.5, top, right, foot], 255);
    }
    failed.extend(nothing(
        "outlined letters",
        &all(&letters.bits(|_, _| false), 300.0),
    ));
    // Four stripes 0.5 mm wide, 6 mm long and 1.0 mm apart, ending in bands of another ink: a
    // code alone on their plate, nothing among the page's plates.
    let (mut stripes, mut bands) = (
        Plate::new([26.0, 22.0], 300.0),
        Plate::new([26.0, 22.0], 300.0),
    );
    for at in 0..4 {
        let left = 10.0 + f64::from(at) * 1.5;
        stripes.fill([left, 8.0, left + 0.5, 14.0], 255);
    }
    bands.fill([6.0, 4.0, 20.0, 8.0], 255);
    bands.fill([6.0, 14.0, 20.0, 18.0], 255);
    let (stripes, bands) = (stripes.bits(|_, _| false), bands.bits(|_, _| false));
    let area = [0, 0, stripes.width(), stripes.height()];
    let alone = read_among(&stripes, FRAME, area, 300.0);
    if !matches!(&alone.codes[..], [code] if code.text == "15") {
        failed.push(format!("stripes alone: {:?}", alone.codes));
    }
    let plates = [stripes.clone(), bands];
    failed.extend(nothing(
        "stripes ending in another ink",
        &read_among(
            &stripes,
            Page {
                plates: &plates,
                frame: true,
            },
            area,
            300.0,
        ),
    ));
    // The same stripes and bands turned 30° about the plates' middle: read turned alone, and
    // nothing among the page's plates.
    let turn = |[left, top, right, foot]: [f64; 4]| {
        let (sin, cos) = 30.0_f64.to_radians().sin_cos();
        [[left, top], [right, top], [right, foot], [left, foot]].map(|[x, y]| {
            let (x, y) = (x - 13.0, y - 11.0);
            [13.0 + x * cos - y * sin, 11.0 + x * sin + y * cos]
        })
    };
    let (mut stripes, mut bands) = (
        Plate::new([26.0, 22.0], 300.0),
        Plate::new([26.0, 22.0], 300.0),
    );
    for at in 0..4 {
        let left = 10.0 + f64::from(at) * 1.5;
        stripes.fill_turned(turn([left, 8.0, left + 0.5, 14.0]), 255);
    }
    bands.fill_turned(turn([6.0, 4.0, 20.0, 8.0]), 255);
    bands.fill_turned(turn([6.0, 14.0, 20.0, 18.0]), 255);
    let (stripes, bands) = (stripes.bits(|_, _| false), bands.bits(|_, _| false));
    let alone = read_among(&stripes, FRAME, area, 300.0);
    if !matches!(&alone.codes[..], [code] if code.text == "15") {
        failed.push(format!("stripes alone at 30°: {:?}", alone.codes));
    }
    let plates = [stripes.clone(), bands];
    failed.extend(nothing(
        "stripes ending in another ink at 30°",
        &read_among(
            &stripes,
            Page {
                plates: &plates,
                frame: true,
            },
            area,
            300.0,
        ),
    ));
    // Gaps of 0.8, 2.0 and 0.8 mm: over the gaps' ratio.
    let (sample, how) = pharmacode(15, [0.5, 1.5, 0.8], 0.0, 0.0);
    let uneven = Sample {
        modules: Modules::Bars(vec![0.5, 0.8, 0.5, 2.0, 0.5, 0.8, 0.5]),
        ..sample
    };
    let plate = pharmacode_plate(&uneven, &how, 300.0);
    failed.extend(nothing(
        "gaps 0.8, 2.0, 0.8",
        &all(&plate.bits(|_, _| false), 300.0),
    ));
    // 131 070 whose area ends at its eighth bar: no shorter value, but cut; the page reads it.
    let (sample, how) = pharmacode(131_070, STANDARD, 0.0, 0.0);
    let plate = pharmacode_plate(&sample, &how, 300.0);
    let bits = plate.bits(|_, _| false);
    let eighth = ((how.at[0] + 7.0 * (1.5 + 1.0)) * 300.0 / MM).floor() as u32;
    let cut = read_area(&bits, [0, 0, eighth, bits.height()], 300.0);
    let frame = crate::around(&corners(&sample, &how)).map(|side| side * 300.0 / MM);
    if !cut.codes.is_empty() || !cut.cut.iter().any(|one| meet(one.rect, frame)) {
        failed.push(format!("the area to its eighth bar: {cut:?}"));
    }
    let whole = all(&bits, 300.0).codes;
    let readings = ["131070", "131070"];
    let what = pharmacode_off(&whole, (&sample, &how), 300.0, STANDARD[0], readings, 0.0);
    failed.extend(what.map(|what| format!("the page: {what}")));


    let (sample, how) = pharmacode(25, STANDARD, 0.0, 0.0);
    let plate = pharmacode_plate(&sample, &how, 300.0);
    let bits = plate.bits(|_, _| false);
    let [last, _] = extent(&sample, &how);
    let short = ((last + 2.7) * 300.0 / MM).floor() as u32;
    let cut = read_area(&bits, [0, 0, short, bits.height()], 300.0);
    let frame = crate::around(&corners(&sample, &how)).map(|side| side * 300.0 / MM);
    if !cut.codes.is_empty() || !cut.cut.iter().any(|one| meet(one.rect, frame)) {
        failed.push(format!("the area 2.7 mm after its last bar: {cut:?}"));
    }
    // Tiles not drawn across it, from each side: cut; once drawn, read.
    for side in 0..4 {
        let ((answer, frame), whole) = cut_at(&sample, how, size_of(&sample, &how), side, 3.1);
        if !answer.codes.is_empty() || !answer.cut.iter().any(|one| meet(one.rect, frame)) {
            failed.push(format!("tiles not drawn from {side}: {answer:?}"));
        }
        let read = all(&whole, 300.0).codes;
        if !matches!(&read[..], [code] if code.text == "25") {
            failed.push(format!("drawn, from {side}: {read:?}"));
        }
    }
    // The plate's edge 1 mm after its last bar is no margin.
    let [x1, y1] = extent(&sample, &how);
    let mut plate = Plate::new([x1 + 1.0, y1 + 6.0], 300.0);
    draw(&mut plate, &sample, &how);
    failed.extend(nothing(
        "the plate's edge",
        &all(&plate.bits(|_, _| false), 300.0),
    ));
    assert!(failed.is_empty(), "{} failed: {failed:#?}", failed.len());
}

/// A Pharmacode has no start, stop or check: what stands beside it is the only proof there is.
#[test]
fn a_longer_row_is_no_pharmacode() {
    let kinds = |codes: &[Code]| -> Vec<(Type, String)> {
        let mut kinds: Vec<_> = (codes.iter())
            .map(|code| (code.kind, code.text.clone()))
            .collect();
        kinds.sort_by(|one, other| one.1.cmp(&other.1));
        kinds
    };
    let own = |samples: &[&Sample]| -> Vec<(Type, String)> {
        let mut kinds: Vec<_> = (samples.iter())
            .map(|sample| (sample.kind, sample.text.clone()))
            .collect();
        kinds.sort_by(|one, other| one.1.cmp(&other.1));
        kinds
    };
    // Strokes of one width, a wider space after every fourth.
    let strokes = |plate: &mut Plate| {
        let mut x = 12.0;
        for stroke in 1..=25 {
            plate.fill([x, 12.0, x + 0.5, 22.0], 255);
            x += 0.5 + if stroke % 4 == 0 { 3.5 } else { 1.0 };
        }
    };
    let found = looks([80.0, 34.0], strokes);
    assert_eq!(found, (Vec::new(), Vec::new()), "strokes");
    // At two spaces, a part of the row at one pitch: a zone there would be looked at again, and that
    // part alone read.
    let two = looks([106.0, 41.0], |plate| {
        let mut x = 15.0;
        for space in "111110100000010010110001 ".chars() {
            plate.fill([x, 15.0, x + 0.4971, 25.523], 255);
            x += 0.4971 + if space == '1' { 0.8325 } else { 3.895 };
        }
    });
    assert!(two.0.is_empty(), "strokes at two spaces: {two:?}");
    // The first strokes, and an ITF-14 far below that begins where their second four do.
    let itf = first_of(Type::Itf14);
    let how = How {
        at: [20.5, 32.0],
        module: 0.5,
        height: 15.0,
        ..How::default()
    };
    let size = extent(&itf, &how).map(|side| side + 12.0);
    let below = looks(size, |plate| {
        strokes(plate);
        draw(plate, &itf, &how);
    });
    assert_eq!(kinds(&below.0), own(&[&itf]), "strokes over an ITF-14");
    assert!(below.1.is_empty(), "strokes over an ITF-14: {below:?}");
    // A damaged code: three modules of it are wide enough for a margin.
    let shown = smeared(&first_of(Type::Ean13), 3.0);
    let how = How {
        at: [12.0, 12.0],
        module: 1.016,
        height: 20.0,
        ..How::default()
    };
    let found = looks(extent(&shown, &how).map(|side| side + 12.0), |plate| {
        draw(plate, &shown, &how);
    });
    assert_eq!((found.0.len(), found.1.len()), (0, 1), "damaged: {found:?}");

    // The Pharmacode 25, and `other` 4 mm to its right or left with the same top edge.
    let (sample, how) = pharmacode(25, STANDARD, 0.0, 0.0);
    let pair = |other: &Sample, module: f64, height: f64, left: bool, by: f64| {
        let [long, high] = size_of(&sample, &how);
        let beside = How {
            module,
            height,
            ..How::default()
        };
        let [wide, tall] = extent(
            other,
            &How {
                at: [0.0; 2],
                ..beside
            },
        );
        let from = 12.0 + by;
        let (here, there) = if left {
            (from + wide + 4.0, from)
        } else {
            (from, from + long + 4.0)
        };
        let at = |x: f64, of: How| How {
            at: [x, 12.0],
            ..of
        };
        let size = [from + long + 4.0 + wide + 12.0, high.max(tall) + 24.0];
        (size, at(here, how), at(there, beside))
    };
    let both_read = |what: &str, other: &Sample, module: f64, height: f64, left: bool| {
        let (size, one, two) = pair(other, module, height, left, 0.0);
        let (codes, told) = looks(size, |plate| {
            draw(plate, &sample, &one);
            draw(plate, other, &two);
        });
        assert_eq!(kinds(&codes), own(&[&sample, other]), "{what}");
        assert!(told.is_empty(), "{what}: {told:?}");
    };
    both_read("two side by side", &sample, 1.0, 8.0, false);
    let ean = first_of(Type::Ean13);
    both_read("an EAN-13 to the right", &ean, 0.33, 20.0, false);
    both_read("an EAN-13 to the left", &ean, 0.33, 20.0, true);
    // The Pharmacode stands in its margin of 5 modules: it is read on the lines below alone.
    both_read("an ITF-14", &first_of(Type::Itf14), 0.8, 20.0, false);
    // Read by the second look alone.
    both_read("a thin Code 128", &sound(Type::Code128), 0.15, 8.0, false);
    // Its cells are no bars, for they do not go on from line to line: in the first fewer than nine
    // lines of ten have two that could be bars, in the second nine, at distances of their own.
    for (what, kind) in [
        ("a Data Matrix", Type::DataMatrix),
        ("a GS1 DataMatrix", Type::Gs1DataMatrix),
    ] {
        let matrix = codes().into_iter().find(|sample| match &sample.modules {
            Modules::Cells(rows) => sample.kind == kind && rows.len() >= 16,
            Modules::Bars(_) => false,
        });
        both_read(what, &matrix.unwrap(), 0.5, 0.0, false);
    }

    // The area ends in the middle of the EAN-13, as a frame around the Pharmacode alone does.
    let (size, one, two) = pair(&ean, 0.33, 20.0, false, 0.0);
    let mut plate = Plate::new(size, 300.0);
    draw(&mut plate, &sample, &one);
    draw(&mut plate, &ean, &two);
    let bits = plate.bits(|_, _| false);
    let edge = (two.at[0] + size_of(&ean, &two)[0] / 2.0) * 300.0 / MM;
    let answer = read(
        &bits,
        FRAME,
        [0, 0, edge as u32, bits.height()],
        300.0,
        &|| false,
    );
    assert_eq!(
        kinds(&answer.unwrap().codes),
        own(&[&sample]),
        "a row that is cut"
    );

    // At 150 ppi a code of 0.25 mm is read at some offsets alone: the Pharmacode as it is alone.
    let lot = sound(Type::Code128);
    let reads = |codes: &[Code]| kinds(codes).contains(&own(&[&sample])[0]);
    for quarter in 0..4 {
        let by = f64::from(quarter) / 4.0 * MM / 150.0;
        let (size, one, two) = pair(&lot, 0.25, 8.0, false, by);
        let [alone, beside] = [false, true].map(|beside| {
            let found = looks_at(size, 150.0, |plate| {
                draw(plate, &sample, &one);
                if beside {
                    draw(plate, &lot, &two);
                }
            });
            reads(&found.0)
        });
        assert_eq!((alone, beside), (true, true), "150 ppi, offset {quarter}");
    }

    // Beside it strokes over half its height, and a box's rules, which run on past both its ends.
    let [right, _] = extent(
        &sample,
        &How {
            at: [12.0; 2],
            ..how
        },
    );
    let short = [4.0, 5.5, 8.0].map(|apart| [apart, 12.0, 16.0]);
    let rules = [4.0, 8.0].map(|apart| [apart, 6.0, 26.0]);
    for (what, beside) in [("short strokes", &short[..]), ("rules", &rules[..])] {
        let (codes, told) = looks([right + 24.0, 38.0], |plate| {
            draw(
                plate,
                &sample,
                &How {
                    at: [12.0; 2],
                    ..how
                },
            );
            for [apart, top, foot] in beside {
                let x = right + apart;
                plate.fill([x, *top, x + 0.5, *foot], 255);
            }
        });
        assert_eq!(kinds(&codes), own(&[&sample]), "{what}");
        assert!(told.is_empty(), "{what}: {told:?}");
    }
}

#[test]
fn a_pharmacode_at_any_angle_is_read() {
    let mut failed = Vec::new();
    let mut turned = |value: u32, size: [f64; 3], angle: f64, readings: [&str; 2], turn: f64| {
        let (sample, how) = pharmacode(value, size, angle, 0.0);
        failed.extend(pharmacode_alone(&sample, &how, size, 300.0, readings, turn));
    };


    let back = ["20", "25"];
    for (angle, readings, turn) in [
        (6.0, FIGURE, 6.0),
        (30.0, FIGURE, 30.0),
        (84.0, FIGURE, 84.0),
        (210.0, back, 30.0),
        (300.0, FIGURE, 300.0),
    ] {
        turned(25, STANDARD, angle, readings, turn);
    }
    turned(100_000, STANDARD, 30.0, ["100000", "99680"], 30.0);
    // Sixteen thick bars, as even as a comb.
    turned(131_070, STANDARD, 30.0, ["131070", "131070"], 30.0);
    turned(25, LEAST, 30.0, FIGURE, 30.0);
    turned(25, LARGEST, 30.0, FIGURE, 30.0);
    assert!(failed.is_empty(), "{} failed: {failed:#?}", failed.len());
}

/// The plate as bits dark from `dark` on.
fn cut(plate: &Plate, dark: u8) -> Bits {
    plate.bits_dark_from(dark, |_, _| false)
}

/// The dark pixels of the bits, row by row.
fn dark_pixels(bits: &Bits) -> Vec<[u32; 2]> {
    (0..bits.height())
        .flat_map(|y| (0..bits.width()).map(move |x| [x, y]))
        .filter(|[x, y]| bits.get(i64::from(*x), i64::from(*y)) == Some(true))
        .collect()
}

/// every tile of a plate is cut by its own threshold, a sample under it light
/// and from it on dark; a sample of 0 is light at any threshold.
#[test]
fn a_plate_is_dark_from_its_own_sample() {
    for dark in 0..=u8::MAX {
        let least = dark.max(1);
        let mut bits = Bits::dark_from(2 * crate::SIDE, crate::SIDE, dark);
        for column in 0..2 {
            bits.set_tile(column, 0, &[least - 1, least, 0], 3);
            let x = column * crate::SIDE;
            let cut = [0, 1, 2].map(|at| bits.get(i64::from(x + at), 0));
            assert_eq!(cut, [Some(false), Some(true), Some(false)], "{dark}");
        }
        // Tiles cut by another threshold are not taken in.
        let mut other =
            Bits::dark_from(2 * crate::SIDE, crate::SIDE, if least == 1 { 2 } else { 1 });
        other.set_tile(0, 0, &[u8::MAX; 3], 3);
        bits.take(&other);
        assert_eq!(bits.get(0, 0), Some(false), "{dark}");
    }
}

/// a code printed in 20 % of an ink leaves the plate of 50 % empty and is read whole by
/// the plate dark from any ink on, its bits those of the same code in full ink.
#[test]
fn a_code_in_a_light_ink_is_read_by_a_threshold_of_its_own() {
    let sample = code("4006381333931");
    let (mut plate, _) = alone(&sample, &How::default(), 600.0);
    let full = cut(&plate, crate::DARK);
    plate.samples.iter_mut().for_each(|ink| *ink /= 5);
    let first = plate.bits(|_, _| false);
    assert_eq!(dark_pixels(&first), Vec::<[u32; 2]>::new());
    assert_eq!(all(&first, plate.ppi).codes, Vec::new());
    let second = cut(&plate, 1);
    assert_eq!(dark_pixels(&second), dark_pixels(&full));
    let codes = all(&second, plate.ppi).codes;
    assert!(
        matches!(&codes[..], [read] if is(read, &sample)),
        "{codes:?}"
    );
}

/// cut at half of its own ink, the bars of a code in 20 % with smoothed edges
/// are as wide as the same code's in full ink, while "above 0" makes them wider.
#[test]
fn half_of_its_own_ink_keeps_the_width_of_the_bars() {
    // Each pixel's ink by the share of it that 4 by 4 finer pixels cover.
    const FINE: u32 = 4;
    let sample = code("4006381333931");
    let (fine, _) = alone(&sample, &How::default(), 600.0 * f64::from(FINE));
    let smoothed = |ink: u32| {
        let (width, height) = (fine.width / FINE, fine.height / FINE);
        let share = |x: u32, y: u32| {
            let covered = (0..FINE * FINE)
                .filter(|at| {
                    let place = (y * FINE + at / FINE) * fine.width + x * FINE + at % FINE;
                    fine.samples[place as usize] > 0
                })
                .count() as u32;
            ((covered * ink + FINE * FINE / 2) / (FINE * FINE)) as u8
        };
        let samples = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        Plate {
            width,
            height,
            ppi: 600.0,
            samples: samples.map(|(x, y)| share(x, y)).collect(),
        }
    };
    let (full, light) = (smoothed(255), smoothed(51));
    let want = dark_pixels(&cut(&full, crate::DARK));
    assert_eq!(dark_pixels(&cut(&light, 26)), want);
    assert!(dark_pixels(&cut(&light, 1)).len() > want.len());
}
