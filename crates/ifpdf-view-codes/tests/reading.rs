//! The reading of codes as a program that is no extension takes it:
//! these tests name nothing of the interface, and are built without the feature `guest` too.

use ifpdf_view_barcodes::testing::{
    self, How, Plate, Sample, code, codes, draw, read_code, smeared,
};
use ifpdf_view_barcodes::{
    Answer, Code, Page, Place, Type, Verdict, read as read_straight, read_turned,
};
#[expect(unused_imports, reason = "the names such a program is promised")]
use ifpdf_view_codes::barcodes::{
    AreaRead, Beside, Cached, CodeInk, CodeRow, Corners, Due, Found, FoundCode, LOOKS, Look, MM,
    PPI as PPIS, Record, RowKey, Told, around as rect_around, gather, holds, list::ListedCode,
    list::listed_codes, meet, middle, one_place, upright,
};

const PPI: u32 = 300;
const PLATE: &str = "Black";

fn corners(x: f64) -> [[f64; 2]; 4] {
    [
        [x, 400.0],
        [x, 300.0],
        [x + 200.0, 300.0],
        [x + 200.0, 400.0],
    ]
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
