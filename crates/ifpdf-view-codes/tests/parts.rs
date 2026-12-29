


use std::collections::BTreeMap;
use std::sync::Arc;

use ifpdf_view_barcodes::testing::{
    self, How, Modules, Plate, Sample, WIDE, code, codes, draw, ean, read_code, smeared,
};
use ifpdf_view_barcodes::{
    Answer, Bits, Code, Page, Place, Turned, Type, Verdict, read as read_straight, read_turned,
    shape,
};
use ifpdf_view_codes::CodeGo;
use ifpdf_view_codes::barcodes::guest::CodeCopySettings;
use ifpdf_view_codes::barcodes::list::frame_state;
use ifpdf_view_codes::barcodes::section::{
    Further, Rows, details, frame_layers_off, heading, just_read, list_marks, rows,
};
use ifpdf_view_codes::barcodes::{
    Again, AreaRead, Beside, CodeRow, Due, Found, FoundCode, FrameAt, Frames, Look, Next, Record,
    Sight, UnreadPlace, Work, bits_dark_from, gather, look_dark_from, look_piece, own_piece, piece,
    work_of,
};
use ifpdf_view_extension as wire;
use serde_json::json;
use wire::{Answer as Told, Content, Failure, Query, Reach, Text};

/// The side of a tile, as View hands the samples.
const TILE: u32 = 256;

/// The modules a nominal element is wide, its wide part [`WIDE`] of them.
fn modules(element: &shape::Element) -> f64 {
    element.narrow + element.wide * WIDE
}

/// what a measure needs of a symbol is there from outside: the bars and spaces of a linear
/// code by its content as wide as the test codes have them (made by another program), EAN-13's
/// guard bars where its make-up puts them,
/// the cells of a matrix code, the bars of a Pharmacode, and
/// the upright bits of a code drawn turned, along a line through its middle.
#[test]
fn a_symbol_is_built_from_outside() {
    let mut seen = 0;
    for sample in codes() {
        match &sample.modules {
            Modules::Bars(widths) if shape::is_linear(sample.kind) => {
                let Some(elements) = shape::elements(sample.kind, &sample.text, widths) else {
                    continue;
                };
                for (at, (element, width)) in elements.iter().zip(widths).enumerate() {
                    let same = element.gap || (modules(element) - width).abs() < 1e-9;
                    assert!(same, "{:?} {}: {at}", sample.kind, sample.text);
                }
                seen += 1;
            }
            Modules::Cells(rows) if !shape::is_linear(sample.kind) => {
                let side = rows.len() as f64;
                assert_eq!(shape::cells(side * 4.0, 4.01), side, "{:?}", sample.kind);
                seen += 1;
            }
            _ => panic!("{:?}: bars or cells", sample.kind),
        }
    }
    assert!(seen > 8, "{seen} symbols built");

    let elements = shape::elements(Type::Ean13, "4006381333931", &[]).expect("an EAN-13");
    let starts: Vec<f64> = (elements.iter())
        .scan(0.0, |at, element| {
            let from = *at;
            *at += modules(element);
            Some(from)
        })
        .collect();
    assert_eq!(elements.iter().map(modules).sum::<f64>(), 95.0);
    let guards = shape::guard_bars(Type::Ean13).iter().map(|at| starts[*at]);
    let guards: Vec<f64> = guards.collect();
    assert_eq!(guards, [0.0, 2.0, 46.0, 48.0, 92.0, 94.0]);

    let (pharmacode, _) = ifpdf_view_barcodes::testing::pharmacode(1234, [1.0, 3.0, 2.0], 0.0, 0.0);
    let Modules::Bars(widths) = &pharmacode.modules else {
        panic!("bars");
    };
    let thick: Vec<bool> = widths.iter().step_by(2).map(|wide| *wide > 2.0).collect();
    assert_eq!(shape::bars("1234"), Some(thick));

    // Drawn at 30°, brought upright.
    let mut plate = Plate {
        width: 1024,
        height: 1024,
        ppi: 600.0,
        samples: vec![0; 1024 * 1024],
    };
    let (sample, how) = (
        code("4006381333931"),
        How {
            at: [18.0, 14.0],
            module: 0.2,
            height: 8.0,
            angle: 30.0,
            ..How::default()
        },
    );
    draw(&mut plate, &sample, &how);
    let mut bits = Bits::new(plate.width, plate.height);
    for tile in 0..(plate.width / TILE) * (plate.height / TILE) {
        let (column, row) = (tile % (plate.width / TILE), tile / (plate.width / TILE));
        let from = (row * TILE * plate.width + column * TILE) as usize;
        bits.set_tile(column, row, &plate.samples[from..], plate.width as usize);
    }
    let field = shape::Field {
        bits: &bits,
        area: [0, 0, plate.width, plate.height],
        mm: 600.0 / 25.4,
    };
    let turned = Turned {
        corners: (ifpdf_view_barcodes::testing::corners(&sample, &how))
            .map(|corner| corner.map(|side| side * field.mm)),
        turn: how.angle,
        matrix: false,
    };
    let upright: shape::Upright = shape::draw(&field, &turned, 8.0, 8).expect("whole on the plate");
    let middle = |corners: [[f64; 2]; 4]| {
        [0, 1].map(|side| corners.iter().map(|corner| corner[side]).sum::<f64>() / 4.0)
    };
    let [x0, y0, x1, y1] = upright.area.map(i64::from);
    // The line across it that goes through the middle of the code on its plate.
    let away = |y: &i64| {
        let near = |x: i64| {
            let [on, code] = [upright.back([x as f64, *y as f64]), middle(turned.corners)];
            (on[0] - code[0]).hypot(on[1] - code[1]) as i64
        };
        (x0..x1).map(near).min()
    };
    let through = (y0..y1).min_by_key(away).expect("a line");
    let row: Vec<bool> = (x0..x1)
        .map(|x| upright.bits.get(x, through) == Some(true))
        .collect();
    let bars = row.windows(2).filter(|two| !two[0] && two[1]).count();
    assert_eq!(bars, elements.len().div_ceil(2), "the bars of the symbol");
    assert_eq!(shape::module(&read("1", 0.0)), 1.0);
}

/// What the test's guest keeps beside a record: the widths it measured, by the code's content.
#[derive(Default)]
struct Widths(BTreeMap<String, f64>);

impl Beside for Widths {
    /// The least width that is not wrong.
    type By = f64;
    type Of = Option<f64>;
    type Page = ();

    fn of(&self, code: &Code) -> Option<f64> {
        self.0.get(&code.text).copied()
    }

    fn better(new: &Option<f64>, known: &Option<f64>, _: &f64) -> bool {
        new.is_some() && known.is_none()
    }

    fn wrong(of: &Option<f64>, by: &f64) -> bool {
        of.is_some_and(|width| width < *by)
    }
}

/// View's side of a table: the pixels of a page at a resolution.
struct Table;

impl Reach for Table {
    fn ask(&mut self, query: Query) -> Result<Told, Failure> {
        match query {
            Query::Raster { ppi, .. } => Ok(Told::Raster(Some((10 * ppi, 8 * ppi)))),
            Query::Canceled => Ok(Told::Canceled(false)),
            _ => panic!("a query out of place"),
        }
    }
}

const PPI: u32 = 300;
const PLATE: &str = "Black";
const WINDOW: u64 = 1;
const PAGE: usize = 1;

fn corners(x: f64) -> [[f64; 2]; 4] {
    [
        [x, 400.0],
        [x, 300.0],
        [x + 200.0, 300.0],
        [x + 200.0, 400.0],
    ]
}

/// A code read at `x` pixels, turned by nothing.
fn read(text: &str, x: f64) -> Code {
    read_code(Type::Ean13, text, corners(x))
}

/// A place not read, at `x` pixels.
fn place(x: f64) -> Place {
    Place {
        rect: [x, 300.0, x + 200.0, 400.0],
        read: None,
        again: 1200.0,
        told: true,
        corners: corners(x),
        turn: 0.0,
    }
}

/// An area read: one code and two places not read.
fn area(within: Option<[f64; 4]>) -> AreaRead {
    let mut read_so_far = AreaRead::new(PPI, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    read_so_far.within = within;
    let answer = Answer {
        codes: vec![read("4006381333931", 100.0)],
        places: vec![place(600.0), place(1100.0)],
        ..Answer::default()
    };
    read_so_far.take(PLATE, answer, Answer::default());
    read_so_far
}

fn sight() -> Sight {
    Sight {
        window: WINDOW,
        shows: None,
        document: 7,
        layers: 0,
        kept: Default::default(),
        inks: Vec::new(),
        substrate: Default::default(),
        unit: wire::Unit::Millimeters,
    }
}

fn work(again: Again) -> Work {
    let sight = sight();
    Work {
        document: sight.document,
        layers: sight.layers,
        again,
        ppi: PPI,
        raster: (0, 0),
        frame: true,
    }
}

/// The parts of a piece that say how it waits: what is left with it, and whether it waits for the
/// memory.
fn waits(piece: &wire::Piece) -> (usize, bool) {
    match &piece.reader {
        wire::Reader::Native { left, waits, .. } => (*left, *waits),
        reader => panic!("{reader:?}"),
    }
}

/// A frame held on the page.
fn held(state: wire::HeldState) -> wire::Held {
    wire::Held {
        page: PAGE,
        rect: [0.0; 4],
        home: [0.0; 4],
        state,
        late: false,
        percent: None,
        failed: None,
        showing: false,
    }
}

/// a guest with measures of its own reads a frame over a page it has read: the record it gives
/// takes the place of a call for the region, and what is left is the looks its places are due; its
/// pieces, a look's and one of its own, wait for no memory; what it kept beside the record tells its
/// codes, with its own reason for wrong and its own lines before the turn and after it.
#[test]
fn a_guest_of_its_own_measures_stands_on_the_frames() {
    let within = [0.0, 0.0, 1500.0, 600.0];
    let (sight, at) = (
        sight(),
        FrameAt {
            ppi: PPI,
            within,
            trim: None,
        },
    );
    let mut frames = Frames::<Widths>::default();
    let page = Record::new(area(Some(within)), Widths::default());
    let mut next = frames.next(&sight, PAGE, &at, |_| Some(page));
    let mut left = Vec::new();
    while let Next::Look(due, count) = next {
        assert!(due.first(), "a straight place that may be told");
        let look = work(Again::Look(due.clone()));
        let piece = look_piece(&mut Table, (WINDOW, PAGE), (look, count), &due).unwrap();
        assert_eq!(waits(&piece), (count, false), "a look");
        let asked = work_of(&piece).expect("its own input");
        assert_eq!(asked.raster, (10 * piece.ppi, 8 * piece.ppi));
        frames.read(WINDOW, (asked, PAGE), |record| {
            record.read.looked += 1;
            record.read.looks.push(Look {
                plate: PLATE.to_string(),
                place: due.rect,
                corners: due.corners(due.rect),
                told: due.first(),
                answer: Answer::default(),
            });
        });
        left.push(count);
        next = frames.next(&sight, PAGE, &at, |_| panic!("it is in work"));
    }
    assert!(matches!(next, Next::Read), "no call for its region");
    assert_eq!(left, [2, 1]);

    // A piece of its own: what it measured is kept beside the record.
    let own = work(Again::Own(wire::Native::new("the first code")));
    let drawn = (2400, true, [100.0, 100.0, 300.0, 200.0]);
    let key = "the first code".to_string();
    let piece = own_piece(&mut Table, (WINDOW, PAGE), (own, 2), drawn, key).unwrap();
    assert_eq!((waits(&piece), piece.red), ((2, false), true));
    let asked = work_of(&piece).expect("its own input");
    let Again::Own(input) = &asked.again else {
        panic!("its own");
    };
    assert_eq!(input.of::<&str>(), Some(&"the first code"));
    frames.read(WINDOW, (asked, PAGE), |record| {
        record.beside.0.insert("4006381333931".to_string(), 0.2);
    });
    let held = wire::Held {
        home: within.map(|side| side * 72.0 / f64::from(PPI)),
        ..held(wire::HeldState::Read)
    };
    for (least, wrong) in [(0.1, false), (0.3, true)] {
        let told = frames.frame(&sight, &held, &least);
        assert_eq!(told.beside, [Some(0.2)]);
        assert_eq!(told.found.codes[0].wrong, wrong, "the least {least}");
    }

    let mut found = frames.frame(&sight, &held, &0.1).found.codes[0].clone();
    found.turn = 30;
    let line = |words: &str| Content::Label(Text::Plain(words.to_string()));
    let further = Further {
        before_turn: vec![line("before")],
        after: vec![line("after")],
    };
    let lines = details(&found, further);
    let turn = lines.iter().position(
        |line| matches!(line, Content::Detail { name: Text::Key(key), .. } if key == "code-turned"),
    );
    let turn = turn.expect("the turn");
    assert_eq!(lines[turn - 1], line("before"));
    assert_eq!(lines[turn + 1..], [line("after")]);
}

/// of a page still being read the places not read are not told, and once it ended they are; the
/// section's heading holds the button of whoever reads the page.
#[test]
fn a_page_not_ended_says_so() {
    let record = Record::new(area(None), Widths::default());
    let told = |ended| {
        let told = record.told(vec![PLATE.to_string()], ended, &0.0);
        (told.found.codes.len(), told.found.unread.len())
    };
    assert_eq!(
        [told(false), told(true), told(false)],
        [(1, 0), (1, 2), (1, 0)]
    );

    let button = wire::Invocation {
        id: "codes.find".to_string(),
        settings: json!({}),
    };
    let label = Text::Plain("Find".to_string());
    let heading = heading(None, Some((label.clone(), button.clone())));
    let Content::Heading { button: held, .. } = heading else {
        panic!("a heading");
    };
    assert_eq!(held, Some((label, button)));
}

/// one piece brings all inks of a place, a code in 20 % of one and another in
/// full ink of the next; a guest cuts each plate at half of its own ink, asked once a plate, and
/// both codes are read, by the bits and by the second look.
#[test]
fn a_guest_gives_each_plate_of_a_piece_its_threshold() {
    let inks = [
        ("Varnish", "4006381333931", 51),
        ("Black", "5901234123457", u8::MAX),
    ];
    let plates = inks.map(|(ink, text, full)| {
        let mut plate = Plate::new([37.0, 19.0], 600.0);
        draw(&mut plate, &ean(Type::Ean13, text), &How::default());
        plate
            .samples
            .iter_mut()
            .for_each(|at| *at = (*at).min(full));
        wire::Plate {
            ink: ink.to_string(),
            width: plate.width,
            height: plate.height,
            samples: plate.samples.into(),
        }
    });
    let [width, height] = [plates[0].width, plates[0].height];
    let region = [0, 0, width, height];
    let rect = region.map(f64::from);
    let due = Due {
        rect,
        again: 600.0,
        plates: (inks.iter())
            .map(|(ink, ..)| (ink.to_string(), rect, true))
            .collect(),
        turned: None,
    };
    let mut work = work(Again::Look(due.clone()));
    work.raster = (width, height);
    let piece = piece(PAGE, region, wire::Reader::Codes);
    let mut asked = Vec::new();
    let mut half = |plate: &wire::Plate| {
        asked.push(plate.ink.clone());
        plate.samples.iter().max().copied().unwrap_or_default() / 2 + 1
    };
    let text = |answer: &Answer| {
        let codes = answer.codes.iter().map(|code| code.text.clone());
        codes.collect::<Vec<_>>()
    };

    let bits = bits_dark_from(&piece, &work, plates.clone(), &mut half);
    for ((ink, bits), (name, code, _)) in bits.iter().zip(inks) {
        let page = Page {
            plates: &[],
            frame: true,
        };
        let answer = ifpdf_view_barcodes::read(bits, page, region, 600.0, &|| false);
        assert_eq!(
            (ink.as_str(), text(&answer.expect("read"))),
            (name, vec![code.to_string()])
        );
    }

    let at = (&work, &due);
    let looks = look_dark_from(&mut Table, &piece, at, plates.to_vec(), &mut half);
    let looks: Vec<_> = (looks.iter())
        .map(|look| (look.plate.as_str(), text(&look.answer)))
        .collect();
    let want = inks.map(|(ink, code, _)| (ink, vec![code.to_string()]));
    assert_eq!(looks, want);
    assert_eq!(asked, ["Varnish", "Black", "Varnish", "Black"]);
}

/// The sound `LOT-12345` of the file, which holds it with a wrong check character too.
fn lot() -> Sample {
    let sound = |sample: &Sample| sample.text == "LOT-12345" && sample.verdict == Verdict::Right;
    codes().into_iter().find(sound).expect("the sound code")
}

/// An EAN-13 and `other` under it along their bars, 1 mm apart, both 0.33 mm at 30°, as a page's
/// search reads and gathers them: the texts read, and how many places are told as not read.
fn neighbors(other: &Sample) -> (Vec<String>, usize) {
    let ean = code("4006381333931");
    let how = How {
        at: [10.0, 10.0],
        module: 0.33,
        angle: 30.0,
        ..How::default()
    };
    let middle = |sample: &Sample, how: &How| {
        let corners = testing::corners(sample, how);
        [0, 1].map(|side| corners.iter().map(|corner| corner[side]).sum::<f64>() / 4.0)
    };
    let (sin, cos) = how.angle.to_radians().sin_cos();
    let apart = how.height + 1.0;
    let ([x, y], [u, v]) = (middle(&ean, &how), middle(other, &how));
    let under = How {
        at: [10.0 + x - u - apart * sin, 10.0 + y - v + apart * cos],
        ..how
    };
    let plate = |ppi: f64| {
        let mut plate = Plate::new([60.0, 50.0], ppi);
        draw(&mut plate, &ean, &how);
        draw(&mut plate, other, &under);
        plate.bits(|_, _| false)
    };
    let page = Page {
        plates: &[],
        frame: false,
    };
    let bits = plate(f64::from(PPI));
    let all = [0, 0, bits.width(), bits.height()];
    let mut answer = read_straight(&bits, page, all, f64::from(PPI), &|| false).expect("read");
    let (zones, ppi) = (std::mem::take(&mut answer.turned), f64::from(PPI));
    let turned = read_turned(&bits, page, all, ppi, &zones, &answer.codes, &|| false);
    let mut read_so_far = AreaRead::new(PPI, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    read_so_far.take(PLATE, answer, turned.expect("read"));
    for due in read_so_far.dues(&[PLATE.to_string()]) {
        let bits = [(PLATE.to_string(), plate(due.again))];
        let area = due.area(PPI).map(|side| side.max(0.0) as u32);
        let looks = due.looks(&bits, area, PPI, false, &|| false);
        read_so_far.looks.extend(looks.expect("not stopped"));
        read_so_far.looked += 1;
    }
    let told = Record::new(read_so_far, ()).told(vec![PLATE.to_string()], true, &());
    let mut texts: Vec<String> = (told.found.codes.iter())
        .map(|found| found.code.text.clone())
        .collect();
    texts.sort();
    (texts, told.found.unread.len())
}

/// Two codes turned alike side by side: the rectangle around the longer one holds the other's
/// middle, and neither is lost for it, read or not.
#[test]
fn a_neighbor_turned_alike_is_not_lost() {
    let lot = lot();
    let both = ["4006381333931", "LOT-12345"].map(str::to_string).to_vec();
    assert_eq!(neighbors(&lot), (both, 0), "two sound codes");
    // One module dark over its whole height, at 40 % of its length.
    let ean = vec!["4006381333931".to_string()];
    assert_eq!(neighbors(&smeared(&lot, 1.0)), (ean, 1), "one damaged");
}

/// A code of 400 by 200 pixels turned by 30°, its middle at 500, 500.
fn turned() -> Code {
    around([500.0, 500.0], [400.0, 200.0], 30.0)
}

/// A straight reading of a few of its lines, which slants by some 10°, its middle at `x`, 500.
fn sliver(x: f64) -> Code {
    let mut code = around([x, 500.0], [300.0, 10.0], 0.0);
    let [_, _, c2, c3] = &mut code.corners;
    c2[1] += 50.0;
    c3[1] += 50.0;
    code
}

fn around([x, y]: [f64; 2], [long, high]: [f64; 2], angle: f64) -> Code {
    let (sin, cos) = angle.to_radians().sin_cos();
    let corners = [[-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0], [1.0, 1.0]];
    let corners = corners.map(|[u, v]| {
        let (u, v) = (u * long / 2.0, v * high / 2.0);
        [x + u * cos - v * sin, y + u * sin + v * cos]
    });
    read_code(Type::Ean13, "4006381333931", corners)
}

/// Two slivers of one turned code on one ink, the second of them on another too, and the code read
/// turned on a third: one code, by the turned reading's corners, with every ink once.
#[test]
fn slivers_on_other_inks_are_one_code() {
    let plates = [
        ("Cyan", vec![sliver(480.0), sliver(520.0)]),
        ("Magenta", vec![sliver(520.0)]),
        ("Black", vec![turned()]),
    ];
    let mut read_so_far = AreaRead::new(PPI, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    for (ink, codes) in &plates {
        let answer = Answer {
            codes: codes.clone(),
            ..Answer::default()
        };
        read_so_far.take(ink, answer, Answer::default());
    }
    let (codes, _) = read_so_far.collect(&plates.map(|(ink, _)| ink.to_string()), true);
    let [(code, inks)] = codes.as_slice() else {
        panic!("one code: {codes:?}");
    };
    assert_eq!(code.corners, turned().corners);
    let mut inks: Vec<&str> = inks.iter().map(|ink| ink.name.as_str()).collect();
    inks.sort_unstable();
    assert_eq!(inks, ["Black", "Cyan", "Magenta"]);
}

/// Two frames over one turned code, the one with two slivers of it, one of them told with the word of
/// its quiet zone, the other with the whole code: it is listed once, by the better corners and with
/// the word, whichever frame came first, and where one reading gives the slivers and the whole.
#[test]
fn frames_over_one_code_give_it_once() {
    let record = |straight: Vec<Code>, turned: Vec<Code>| {
        let mut read = AreaRead::new(PPI, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let [straight, turned] = [straight, turned].map(|codes| Answer {
            codes,
            ..Answer::default()
        });
        read.take(PLATE, straight, turned);
        Record::new(read, ())
    };
    let mut second = sliver(520.0);
    second.tight = true;
    let slivers = vec![sliver(480.0), second];
    let whole = record(Vec::new(), vec![turned()]);
    let at_once = record(slivers.clone(), vec![turned()]);
    let slivers = record(slivers, Vec::new());
    let listed = |records: &[&Record<()>]| {
        let records = records.iter().map(|record| (*record, true));
        let told = gather(records, &[PLATE.to_string()], &());
        let codes = told.found.codes.iter().map(|found| found.code.clone());
        codes.collect::<Vec<_>>()
    };
    assert_eq!(listed(&[&slivers]).len(), 2, "the slivers alone");
    let ways: [&[_]; 3] = [&[&slivers, &whole], &[&whole, &slivers], &[&at_once]];
    for records in ways {
        let codes = listed(records);
        let [code] = codes.as_slice() else {
            panic!("one code: {codes:?}");
        };
        assert_eq!((code.corners, code.tight), (turned().corners, true));
    }
}

/// The look at a place whose code a sliver has read already goes after that at a place with no
/// reading, wherever it stands: a frame makes so many looks alone.
#[test]
fn a_place_read_already_is_looked_at_last() {
    let whole = turned();
    let doubt = Place {
        rect: whole.rect(),
        read: Some(whole.clone()),
        again: 600.0,
        told: true,
        corners: whole.corners,
        turn: 30.0,
    };
    let mut read = AreaRead::new(PPI, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let answer = Answer {
        codes: vec![sliver(500.0)],
        places: vec![doubt.clone(), place(1100.0)],
        ..Answer::default()
    };
    read.take(PLATE, answer, Answer::default());
    let asked = [PLATE.to_string()];
    for dues in [read.frame_dues(), read.dues(&asked)] {
        let rects: Vec<_> = dues.iter().map(|due| due.rect).collect();
        assert_eq!(rects, [place(1100.0).rect, doubt.rect]);
    }
}

/// A list of one row of `count` equal codes.
fn equal(count: usize) -> Found {
    let code = |at: usize| {
        let code = read("4006381333931", 300.0 * at as f64);
        FoundCode {
            inks: Vec::new(),
            page: code.corners,
            mm: code.corners,
            turn: 0,
            wrong: false,
            code,
        }
    };
    Found {
        codes: (0..count).map(code).collect(),
        rows: vec![CodeRow {
            codes: (0..count).collect(),
        }],
        unread: Vec::new(),
    }
}

/// An open row that has fewer codes under another choice of layers shows its first one, the same in
/// its mark and its Copy, and goes on from it; the former choice brings the code gone to back.
#[test]
fn an_open_row_with_fewer_codes_shows_its_first() {
    let mut frames = Frames::<Widths>::default();
    let (four, two) = (equal(4), equal(2));
    for _ in 0..4 {
        frames
            .show(WINDOW, (PAGE, 1), Some(CodeGo::Next), &four)
            .expect("shown");
    }
    assert_eq!(frames.open(WINDOW, PAGE, &four), Some((0, 3)));

    let open = frames.open(WINDOW, PAGE, &two);
    assert_eq!(open, Some((0, 0)));
    let of = CodeCopySettings {
        row: 1,
        ..CodeCopySettings::default()
    };
    assert!(frames.copy(WINDOW, PAGE, &of, &two).is_ok(), "its first");
    let strong = |mark: &wire::Mark| matches!(mark.shape, wire::Shape::Frame { strong: true, .. });
    let marks: Vec<bool> = list_marks(PAGE, &two, open).iter().map(strong).collect();
    assert_eq!(marks, [true, false]);

    assert_eq!(frames.open(WINDOW, PAGE, &four), Some((0, 3)));
    frames
        .show(WINDOW, (PAGE, 1), Some(CodeGo::Next), &two)
        .expect("shown");
    assert_eq!(frames.open(WINDOW, PAGE, &two), Some((0, 1)));
}

/// The buttons are the open row's, so no other looks selected: the row a frame has just read does while
/// none is open on any page of the list, and stands in the list past its first rows either way. So does
/// the open row, once no frame has just read it.
#[test]
fn the_open_row_alone_is_selected() {
    let own = |at: usize| {
        let mut found = equal(1);
        found.codes[0].code.text = format!("{at}");
        found
    };
    let many = {
        let of = (0..40).map(own);
        let codes: Vec<FoundCode> = of.flat_map(|found| found.codes).collect();
        let rows = (0..codes.len()).map(|at| CodeRow { codes: vec![at] });
        Found {
            rows: rows.collect(),
            codes,
            unread: Vec::new(),
        }
    };
    let last = many.codes.len() - 1;
    let just = just_read(&own(last));
    let (other, here) = (PAGE, PAGE + 1);
    let pages = [(other, Arc::new(equal(1))), (here, Arc::new(many))];
    let listed = |read: bool, open: Option<(usize, usize)>| -> Vec<(bool, bool)> {
        let list = rows(&Rows {
            page: here,
            pages: &pages,
            just: just.clone().filter(|_| read),
            all: false,
            open: &|page, _| open.filter(|(of, _)| *of == page).map(|(_, row)| (row, 0)),
            further: &|_, _| Further::default(),
            notes: &|_| Vec::new(),
        });
        let row = |content: &Content| match content {
            Content::Row {
                items, selected, ..
            } => {
                let Some(Content::Fold { folded, .. }) = items.first() else {
                    return None;
                };
                Some((*folded == Some(false), *selected))
            }
            _ => None,
        };
        list.iter().filter_map(row).collect()
    };
    let selected = |open: Option<(usize, usize)>| listed(true, open);
    let none = selected(None);
    let of = |rows: &[(bool, bool)]| rows.iter().filter(|(_, selected)| *selected).count();
    assert_eq!(of(&none), 1, "the row just read");
    for open in [(here, 0), (here, last), (other, 0)] {
        let rows = selected(Some(open));
        assert_eq!(rows.len(), none.len(), "{open:?}: the same rows");
        assert_eq!(of(&rows), 1, "{open:?}");
        assert!(rows.contains(&(true, true)), "{open:?}: the open one");
    }
    let first = listed(false, None);
    for (at, more) in [(0, 0), (20, 1), (last, 1)] {
        let rows = listed(false, Some((here, at)));
        assert_eq!(rows.len(), first.len() + more, "row {at}");
        let open: Vec<_> = rows.iter().filter(|(open, _)| *open).collect();
        assert_eq!(open, [&(true, true)], "row {at}: the open one");
        assert_eq!(of(&rows), 1, "row {at}");
    }
}

/// A frame whose reading was stopped while it showed is not one that failed.
#[test]
fn the_list_tells_a_stopped_frame_from_a_failed_one() {
    for (error, state) in [
        ("frame.stopped", "stopped"),
        ("barcodes.frame-large", "failed"),
    ] {
        let held = wire::Held {
            failed: Some(Failure::new(error)),
            ..held(wire::HeldState::Failed)
        };
        assert_eq!(frame_state(Some(&held), PAGE), Some(state), "{error}");
    }
}

/// The layers off are told of a frame that found nothing at all, and of no other.
#[test]
fn a_frame_that_finds_nothing_tells_the_layers_off() {
    use wire::HeldState::{Read, Reading};
    let place = UnreadPlace {
        page: corners(0.0),
        mm: corners(0.0),
    };
    let unread = Found {
        unread: vec![place],
        ..Found::default()
    };
    let told = Text::message("codes-layers-off", vec![("n", "2".to_string())]);
    for (what, state, found, off, said) in [
        ("nothing found", Read, Found::default(), 2, Some(told)),
        ("no layer off", Read, Found::default(), 0, None),
        ("a code found", Read, equal(1), 2, None),
        ("a place not read", Read, unread, 2, None),
        ("not read yet", Reading, Found::default(), 2, None),
    ] {
        assert_eq!(frame_layers_off(&held(state), &found, off), said, "{what}");
    }
}
