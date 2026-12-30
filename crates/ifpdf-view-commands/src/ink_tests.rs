



use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ifpdf_host::Cancel;
use ifpdf_view_document::info::HintFrom;
use ifpdf_view_document::testing::{inks_pdf, pages_pdf, sourced_screens, sourced_values};
use ifpdf_view_document::{
    Applied, Document, FileInfo, FileInk, FileKind, FileOrder, FileValues, Origin, Reading, Refused,
};
use ifpdf_view_drawing::{
    Composite, DrawError, EngineRender, InkKind, Overlay, OwnColor, PlatesRequest, Render,
    ShownInks, Tile, ViewImage, WideColor, testing::overprinted,
};
use ifpdf_view_extension as wire;
use ifpdf_view_host::{Handle, HostError, InkClass, InkDefinition, Resources};
use serde_json::json;

use super::breaks::settle;
use super::{Bench, Folder, Kind, Stub, to_corner};
use crate::inks::{DisplayColor, ShownKind};
use crate::{KeptMethod, Language, MethodKind, TextKey};

pub(super) const PANTONE: &str = "PANTONE 485 C";
/// The centers of the stub's squares on page 1, raster pixels: Black's, "PANTONE 485 C"'s and
/// "Die cut"'s.
const PANTONE_AT: (u32, u32) = (28, 60);
const DIE_CUT_AT: (u32, u32) = (28, 92);

/// A bench with `stub`, an area of 800 × 600 at scale 1 and `inks_pdf()` open and drawn.
pub(super) fn opened(stub: &Arc<Stub>, folder: &Folder) -> Bench {
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    let path = folder.file("inks.pdf", &inks_pdf());
    bench.open(&path);
    bench.drain(stub);
    bench
}

/// The status line's inks part, in English.
fn status(bench: &Bench) -> String {
    let texts = bench.registrar.text_tables();
    bench
        .view()
        .inks_status()
        .iter()
        .map(|(id, args)| {
            texts
                .get(&Language::ENGLISH, &TextKey::message(*id), args)
                .unwrap()
        })
        .collect()
}

fn names(shown: &ShownInks) -> Vec<&str> {
    shown.inks.iter().map(|ink| ink.name.as_str()).collect()
}

/// The shown image's pixel at raster pixel `(x, y)`.
fn pixel(bench: &Bench, (x, y): (u32, u32)) -> [u8; 3] {
    let image = bench.view().shown().expect("an image");
    let region = image.region;
    let at = ((y - region.y) * region.width + (x - region.x)) as usize * 4;
    [image.rgba[at], image.rgba[at + 1], image.rgba[at + 2]]
}

/// the ink state through the seven commands, its status texts, its life across pages and
/// openings, and the list before and without the file information.
#[test]
fn the_ink_state() {
    let folder = Folder::new("14-t-s1");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let listed: Vec<&str> = bench
        .view()
        .inks()
        .list()
        .iter()
        .map(|ink| ink.name.as_str())
        .collect();
    assert_eq!(listed.len(), 7, "{listed:?}");
    assert_eq!(&listed[..4], ["Cyan", "Magenta", "Yellow", "Black"]);
    let white = bench.view().inks().find("White").expect("White");
    assert!(!white.on_page, "White has no plate on page 1");
    assert_eq!(status(&bench), "");

    bench.run("ink.visible", json!({ "ink": "Die cut", "on": false }));
    assert!(!names(&bench.session.shown_inks(bench.window)).contains(&"Die cut"));
    assert_eq!(status(&bench), "Inks: 6 of 7");
    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    assert_eq!(status(&bench), "Cyan alone");
    bench.run("ink.visible", json!({ "ink": "Magenta", "on": true }));
    let inks = bench.view().inks();
    assert_eq!((inks.alone(), inks.hidden("Die cut")), (None, true));
    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    assert_eq!(bench.view().inks().alone(), None, "the same ink again");
    bench.run("ink.alone", json!({ "ink": "Cyan" }));
    bench.run("ink.black", json!({ "on": true }));
    assert_eq!(status(&bench), "Cyan alone, in black");
    assert!(bench.session.shown_inks(bench.window).black);

    let own = bench
        .view()
        .inks()
        .find("Die cut")
        .expect("Die cut")
        .clone();
    let rgb = |bench: &mut Bench, [r, g, b]: [u8; 3]| {
        bench.run(
            "ink.color.rgb",
            json!({ "ink": "Die cut", "r": r, "g": g, "b": b }),
        );
    };
    rgb(&mut bench, [0, 0, 0]);
    assert_eq!(status(&bench), "Cyan alone, in black, ink colors changed");
    rgb(&mut bench, own.swatch.expect("a swatch"));
    assert_eq!(bench.view().inks().color("Die cut"), None, "its own RGB");
    bench.run(
        "ink.color.lab",
        json!({ "ink": "Die cut", "l": 50, "a": 0, "b": 0 }),
    );
    let lab = [50.0, 0.0, 0.0];
    assert_eq!(
        bench.view().inks().color("Die cut"),
        Some(&DisplayColor::Lab {
            lab,
            color: ifpdf_view_drawing::testing::from_lab(lab)
        })
    );
    let [l, a, b] = own.lab.expect("a Lab").map(crate::inks::one_decimal);
    bench.run(
        "ink.color.lab",
        json!({ "ink": "Die cut", "l": l, "a": a, "b": b }),
    );
    assert_eq!(bench.view().inks().color("Die cut"), None, "its own Lab");
    rgb(&mut bench, [1, 2, 3]);
    bench.run("ink.color.reset", json!({ "ink": "Die cut" }));
    assert_eq!(bench.view().inks().color("Die cut"), None, "reset");
    bench.run("ink.all", json!({}));
    assert_eq!(names(&bench.session.shown_inks(bench.window)).len(), 7);
    assert_eq!(status(&bench), "");

    let code =
        |bench: &mut Bench, id: &str, settings| bench.try_run(id, settings).unwrap_err().code;
    assert_eq!(
        code(
            &mut bench,
            "ink.visible",
            json!({ "ink": "nope", "on": true })
        ),
        "ink.unknown"
    );
    assert_eq!(
        code(
            &mut bench,
            "ink.color.rgb",
            json!({ "ink": "Cyan", "r": 256, "g": 0, "b": 0 })
        ),
        "command.settings"
    );
    assert_eq!(
        code(
            &mut bench,
            "ink.color.lab",
            json!({ "ink": "Cyan", "l": 50, "a": -129, "b": 0 })
        ),
        "command.settings"
    );

    bench.run("ink.visible", json!({ "ink": "Die cut", "on": false }));
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    assert!(
        bench.view().inks().hidden("Die cut"),
        "a page change keeps it"
    );
    assert!(bench.view().inks().find("White").expect("White").on_page);
    bench.open(&folder.0.join("inks.pdf"));
    bench.drain(&stub);
    assert_eq!(status(&bench), "", "an opening shows every ink");
    assert!(!bench.view().inks().hidden("Die cut"));

    // The information not yet read, then refused: the page's plates are listed.
    let gathering = Arc::new(super::Gathering {
        stub: Stub::inks(),
        calls: Default::default(),
        entries: std::sync::Mutex::new(std::sync::mpsc::channel().0),
        latch: Default::default(),
    });
    let mut bench = Bench::new(gathering.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.0.join("inks.pdf"));
    bench.poll_until(|s| s.view(bench_window(s)).is_some_and(|v| v.shown().is_some()));
    let plates = ["Cyan", "Magenta", "Yellow", "Black", PANTONE, "Die cut"];
    let listed = |bench: &Bench| -> Vec<String> {
        let list = bench.view().inks().list();
        list.iter().map(|ink| ink.name.clone()).collect()
    };
    assert_eq!(listed(&bench), plates, "reading");
    bench.run("ink.visible", json!({ "ink": "Die cut", "on": false }));
    gathering.release();
    bench.session.settle(&bench.jobs);
    let mut bench = Bench::new(Arc::new(Refusing(Stub::inks())), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.0.join("inks.pdf"));
    bench.session.settle(&bench.jobs);
    assert_eq!(listed(&bench), plates, "refused");

    // A refused Lab conversion is the command's error; no color is set, nothing composed again.
    let error = bench
        .try_run(
            "ink.color.lab",
            json!({ "ink": "Cyan", "l": 50, "a": 0, "b": 0 }),
        )
        .unwrap_err();
    assert_eq!(
        (error.code, error.get("ink")),
        ("ink.lab.refused", Some("Cyan"))
    );
    assert_eq!(bench.view().inks().color("Cyan"), None);
    // The substrate's: its own code, the substrate stays the default.
    let error = bench
        .try_run("substrate.color.lab", json!({ "l": 50, "a": 0, "b": 0 }))
        .unwrap_err();
    assert_eq!(error.code, "substrate.lab.refused");
    assert_eq!(bench.view().substrate(), crate::ViewSubstrate::default());
    bench.session.poll(&bench.jobs);
    let w = bench.window;
    assert!(bench.session.stops(w, Kind::Composite).is_empty());
}

/// a document of one Separation Cyan lists Cyan alone, though its pages have ink on
/// all four plates; the picture, the file's look and the total go by all four, and no plate of a
/// process ink not listed comes back as a spot ink.
#[test]
fn the_picture_goes_by_every_plate() {
    let folder = Folder::new("inks-not-listed");
    let stub = Stub::inks();
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    let cyan = ifpdf_view_document::testing::separation("Cyan", [1.0, 0.0, 0.0, 0.0]);
    let page = (
        format!("<< /ColorSpace << /C {cyan} >> >>"),
        b"/C cs 1 scn 0 0 99 99 re f".to_vec(),
    );
    let file = folder.file(
        "cyan.pdf",
        &pages_pdf(595.0, 842.0, &[page.clone(), page.clone(), page]),
    );
    bench.open(&file);
    bench.drain(&stub);
    points(&mut bench);
    bench.run("tool.pick", json!({ "id": crate::METER }));
    let point = json!({ "page": 1, "x": 100.0, "y": 600.0 });
    bench.run("meter.point", point);
    bench.drain(&stub);
    let reading = bench.view().meter().readings.first().expect("a reading");
    assert!(reading.sums["Magenta"] > 0, "Magenta has ink there");
    assert_eq!(reading.total_sum, reading.sums.values().sum::<u64>());

    // The stub's page of the four plates alone.
    bench.session.go_to_page(bench.window, |_, _| 3);
    bench.drain(&stub);
    let inks = bench.view().inks();
    let listed: Vec<(&str, bool)> = (inks.list().iter())
        .map(|ink| (ink.name.as_str(), ink.spot))
        .collect();
    assert_eq!(listed, [("Cyan", false)]);
    assert_eq!(rows(&bench).len(), 2, "All inks and Cyan");
    let four = ["Cyan", "Magenta", "Yellow", "Black"];
    assert_eq!(names(&bench.session.shown_inks(bench.window)), four);
    assert_eq!(names(&inks.filed()), four);
}

fn bench_window(session: &crate::Session) -> crate::WindowId {
    session.windows()[0]
}

/// A stub whose file information refuses the inks (the report) and whose Lab conversion refuses.
struct Refusing(Arc<Stub>);

impl Render for Refusing {
    fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.0.plates(d, r)
    }

    fn composite(
        &self,
        d: &Document,
        t: &Tile,
        s: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.0.composite(d, t, s)
    }

    fn tints(&self, d: &Document, e: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.0.tints(d, e)
    }

    fn from_lab(&self, _: [f32; 3]) -> Result<WideColor, DrawError> {
        Err(DrawError::Refused {
            code: "color.stub",
            message: "a stub's refusal".to_string(),
        })
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.0.to_lab(color)
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.0.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.0.raster(d, page, ppi)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> FileInfo {
        let mut info = document.info(cancel);
        info.report = Err(Refused {
            code: "pdf.stub".to_string(),
            message: "a stub's refusal".to_string(),
        });
        info
    }
}

/// once the first need settles, an ink change starts a composite job and no plates job
/// (the tile cache would hide a plates job's render, so the jobs themselves are looked at);
/// a pan inside the held tiles starts neither; a page change renders.
#[test]
fn an_ink_change_draws_no_plates() {
    let folder = Folder::new("14-t-s2");
    let stub = Stub::inks();
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 2.0 }));
    bench.drain(&stub);
    let (plates, composites) = (stub.calls(), stub.composites());
    let w = bench.window;
    for (id, settings) in [
        ("ink.visible", json!({ "ink": "Die cut", "on": false })),
        ("ink.alone", json!({ "ink": "Cyan" })),
        ("ink.kind", json!({ "ink": PANTONE, "kind": "opaque" })),
        ("ink.order.move", json!({ "ink": PANTONE, "to": 1 })),
        ("ink.order.reset", json!({})),
    ] {
        bench.run(id, settings);
        bench.session.poll(&bench.jobs);
        assert!(
            bench.session.stops(w, Kind::Plates).is_empty(),
            "{id}: no plates job"
        );
        assert!(
            !bench.session.stops(w, Kind::Composite).is_empty(),
            "{id}: a composite job"
        );
        bench.drain(&stub);
    }
    assert_eq!(stub.calls(), plates, "an ink change renders nothing");
    assert!(stub.composites() > composites, "it composes again");
    let composites = stub.composites();
    bench.run("view.pan", json!({ "dx": -5.0, "dy": -5.0 }));
    bench.drain(&stub);
    assert_eq!(
        (stub.calls(), stub.composites()),
        (plates, composites),
        "a pan inside"
    );
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    assert!(stub.calls() > plates, "a page change renders");
}

/// The Inks section's rows as the panel shows them: each ink (the "All inks" row first) with its
/// eye open or closed, and whether its row is highlighted.
fn rows(bench: &Bench) -> Vec<(String, bool, bool)> {
    let lines = bench.panel(bench.window, crate::INKS);
    let mut out = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let (selected, eye) = match (line.trim(), lines.get(at + 1)) {
            ("*", Some(eye)) => (true, eye.trim()),
            ("-", Some(eye)) => (false, eye.trim()),
            _ => continue,
        };
        let (open, label) = match (eye.strip_prefix("(o) "), eye.strip_prefix("(/) ")) {
            (Some(label), _) => (true, label),
            (_, Some(label)) => (false, label),
            _ => continue,
        };
        let name = label
            .strip_prefix("Hide ")
            .or_else(|| label.strip_prefix("Show "))
            .unwrap_or(label);
        out.push((name.replace(['\u{2068}', '\u{2069}'], ""), open, selected));
    }
    out
}

/// The names of the open eyes, the "All inks" row apart.
fn open_eyes(bench: &Bench) -> Vec<String> {
    let all = rows(bench).into_iter().skip(1);
    all.filter(|(_, open, _)| *open)
        .map(|(name, ..)| name)
        .collect()
}

/// An ink command, then the one composite job it asks for and no plates job.
fn step(bench: &mut Bench, stub: &Arc<Stub>, id: &str, settings: serde_json::Value) {
    bench.run(id, settings);
    bench.session.poll(&bench.jobs);
    let w = bench.window;
    assert!(
        bench.session.stops(w, Kind::Plates).is_empty(),
        "{id}: no plates job"
    );
    bench.drain(stub);
}

/// an eye is open exactly when its ink is shown; a click on an eye changes that ink and
/// nothing else on the screen, also while one is alone; black holds whenever exactly one ink
/// with a plate on the page is shown, by a right click or by the eyes; every change composes
/// alone, no plates call.
#[test]
fn the_eyes_say_what_is_shown() {
    let folder = Folder::new("144-t1");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let plates = stub.calls();
    let every = open_eyes(&bench);
    assert_eq!(every.len(), 7, "every ink's eye is open: {every:?}");
    let one = |ink: &str| json!({ "ink": ink });
    let eye = |ink: &str, on: bool| json!({ "ink": ink, "on": on });
    let others = |keep: &[&str]| -> Vec<String> {
        let all = every.iter().filter(|ink| !keep.contains(&ink.as_str()));
        all.cloned().collect()
    };

    // Magenta alone, one ink hidden by hand first.
    step(&mut bench, &stub, "ink.visible", eye("Die cut", false));
    let by_hand = (open_eyes(&bench), image(&bench));
    step(&mut bench, &stub, "ink.alone", one("Magenta"));
    assert_eq!(open_eyes(&bench), ["Magenta"], "one eye open");
    let highlighted: Vec<_> = rows(&bench).into_iter().filter(|row| row.2).collect();
    assert_eq!(highlighted, [("Magenta".to_string(), true, true)]);
    step(&mut bench, &stub, "ink.alone", one("Magenta"));
    assert!(
        (open_eyes(&bench), image(&bench)) == by_hand,
        "the way back: the eyes and the picture as before, Die cut hidden again"
    );
    // The way back also after going from one alone ink to another.
    step(&mut bench, &stub, "ink.alone", one("Magenta"));
    step(&mut bench, &stub, "ink.alone", one("Cyan"));
    step(&mut bench, &stub, "ink.alone", one("Cyan"));
    assert!(
        (open_eyes(&bench), image(&bench)) == by_hand,
        "the way back after one alone ink to another"
    );

    // Cyan's eye while Magenta is alone shows both, and nothing else changes.
    step(&mut bench, &stub, "ink.alone", one("Magenta"));
    step(&mut bench, &stub, "ink.visible", eye("Cyan", true));
    assert_eq!(open_eyes(&bench), ["Cyan", "Magenta"]);
    assert!(
        rows(&bench).iter().all(|row| !row.2 || row.0 == "All inks"),
        "no ink row highlighted"
    );
    let two = image(&bench);
    step(&mut bench, &stub, "ink.all", json!({}));
    for ink in others(&["Cyan", "Magenta"]) {
        step(&mut bench, &stub, "ink.visible", eye(&ink, false));
    }
    assert!(image(&bench) == two, "the picture of the eyes alone");
    // Magenta's own open eye, while it is alone: it is hidden and none is left.
    step(&mut bench, &stub, "ink.all", json!({}));
    step(&mut bench, &stub, "ink.alone", one("Magenta"));
    step(&mut bench, &stub, "ink.visible", eye("Magenta", false));
    assert!(open_eyes(&bench).is_empty(), "none left");
    assert!(names(&bench.session.shown_inks(bench.window)).is_empty());

    // black by a right click, then the same picture by the eyes.
    step(&mut bench, &stub, "ink.all", json!({}));
    let paper = image(&bench);
    step(&mut bench, &stub, "ink.black", json!({ "on": true }));
    assert!(
        image(&bench) == paper,
        "black with every ink shown has no effect"
    );
    step(&mut bench, &stub, "ink.alone", one("Magenta"));
    let right_click = image(&bench);
    assert!(right_click != paper && right_click != two);
    assert_eq!(status(&bench), "Magenta alone, in black");
    step(&mut bench, &stub, "ink.all", json!({}));
    assert!(
        image(&bench) == paper,
        "two or more shown: the switch has no effect"
    );
    for ink in others(&["Magenta"]) {
        step(&mut bench, &stub, "ink.visible", eye(&ink, false));
    }
    assert!(bench.view().inks().alone().is_none());
    assert!(
        image(&bench) == right_click,
        "the eyes, byte for byte the right click"
    );
    assert_eq!(status(&bench), "Magenta alone, in black");
    // An eye opened: colors at once; closed: black again.
    step(&mut bench, &stub, "ink.visible", eye("Cyan", true));
    assert!(image(&bench) == two, "Cyan and Magenta, in their colors");
    step(&mut bench, &stub, "ink.visible", eye("Cyan", false));
    assert!(image(&bench) == right_click, "black again");
    // A listed ink that is not on the page, left open: still black.
    assert!(!bench.view().inks().find("White").expect("White").on_page);
    step(&mut bench, &stub, "ink.visible", eye("White", true));
    assert_eq!(open_eyes(&bench), ["Magenta", "White"]);
    assert!(
        image(&bench) == right_click,
        "White draws nothing on this page"
    );
    assert_eq!(status(&bench), "Magenta alone, in black");
    // Without black the status still says "alone" of the one ink the eyes left.
    step(&mut bench, &stub, "ink.black", json!({ "on": false }));
    assert_eq!(status(&bench), "Magenta alone");
    assert_eq!(stub.calls(), plates, "an eye renders nothing");
}

/// Next goes over every ink with a plate on the page in the list's order, one hidden
/// by hand too, then to the inks shown before; Previous goes round the other way. `ink.alone`
/// takes a place of the list or a name.
#[test]
fn the_inks_one_by_one() {
    let folder = Folder::new("149-i1");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let of_page = |bench: &Bench| -> Vec<String> {
        let list = bench.view().inks().list().iter();
        list.filter(|ink| ink.on_page)
            .map(|ink| ink.name.clone())
            .collect()
    };
    let inks = of_page(&bench);
    let hide = json!({ "ink": "Die cut", "on": false });
    step(&mut bench, &stub, "ink.visible", hide);
    assert!(inks.iter().any(|ink| ink == "Die cut") && !inks.iter().any(|ink| ink == "White"));
    let start = (open_eyes(&bench), image(&bench));

    for ink in &inks {
        step(&mut bench, &stub, "ink.alone.next", json!({}));
        assert_eq!(open_eyes(&bench), [ink.as_str()]);
        assert!(image(&bench) != start.1, "{ink} alone on the screen");
    }
    step(&mut bench, &stub, "ink.alone.next", json!({}));
    assert!(
        (open_eyes(&bench), image(&bench)) == start,
        "past the last ink: the eyes and the picture of the start"
    );
    step(&mut bench, &stub, "ink.alone.previous", json!({}));
    assert_eq!(open_eyes(&bench), inks[inks.len() - 1..]);
    step(&mut bench, &stub, "ink.alone.next", json!({}));

    let second = json!({ "place": 2 });
    step(&mut bench, &stub, "ink.alone", second.clone());
    assert_eq!(open_eyes(&bench), ["Magenta"]);
    step(&mut bench, &stub, "ink.alone", second);
    assert!((open_eyes(&bench), image(&bench)) == start, "as before");
    let generation = |bench: &Bench| bench.session.views[&bench.window].composite_generation;
    let composed = generation(&bench);
    bench.run("ink.alone", json!({ "place": 99 }));
    assert!((open_eyes(&bench), image(&bench)) == start, "no such place");
    assert_eq!(generation(&bench), composed, "nothing is composed again");
    for settings in [json!({}), json!({ "ink": "Cyan", "place": 1 })] {
        let error = bench.try_run("ink.alone", settings).expect_err("not one");
        assert_eq!(error.code, "command.settings");
    }
}

/// composites of a stale ink state are dropped, the newer state's applied.
#[test]
fn a_stale_composite_is_dropped() {
    let folder = Folder::new("14-t-s3");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let before = Arc::clone(bench.view().shown().expect("an image"));
    let tiles = bench.view().held.as_ref().expect("held").tiles.len();
    stub.composites_gated.store(true, Ordering::SeqCst);
    bench.run("ink.visible", json!({ "ink": "Die cut", "on": false }));
    let first = stub.composites();
    // A job's tiles compose over its grant from the process's budget, shared with the tests
    // running beside this one: a tile past the grant waits behind a gated one, so the job
    // is in flight once one of its calls is, and its gates are opened until it returns.
    bench.poll_until(|_| stub.composites() > first);
    bench.run("ink.all", json!({}));
    bench.session.poll(&bench.jobs);
    let newer = |from: usize| {
        stub.composed.lock().unwrap()[from..]
            .iter()
            .any(|call| names(&call.shown).contains(&"Die cut"))
    };
    assert!(!newer(first), "one composite job in flight");
    bench.all_sent(&stub);
    assert_eq!(stub.composites(), first + tiles, "the first job's tiles");
    bench.session.poll(&bench.jobs);
    assert!(
        Arc::ptr_eq(bench.view().shown().expect("an image"), &before),
        "the first state's composites are not applied"
    );
    bench.poll_until(|_| newer(first + tiles));
    stub.composites_gated.store(false, Ordering::SeqCst);
    bench.drain(&stub);
    let call = stub.composed.lock().unwrap();
    assert_eq!(names(&call.last().expect("a call").shown).len(), 7);
    drop(call);
    assert!(!Arc::ptr_eq(
        bench.view().shown().expect("an image"),
        &before
    ));
    assert_ne!(pixel(&bench, DIE_CUT_AT), [255; 3], "Die cut shown");
}

/// The composite calls after `from`: whether each composes a base (its shown inks lack
/// "PANTONE 485 C").
fn bases_since(stub: &Stub, from: usize) -> Vec<bool> {
    let calls = stub.composed.lock().unwrap();
    calls[from..]
        .iter()
        .map(|call| !names(&call.shown).contains(&PANTONE))
        .collect()
}



fn tried(color: [u8; 3]) -> [u8; 3] {
    let base = [PANTONE_AT.0 as u8, PANTONE_AT.1 as u8, 40];
    overprinted(&[(base, 255), (color, 255)])
}


#[test]
fn the_trial() {
    let folder = Folder::new("14-t-t1");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    bench.session.set_rough(false);
    // The ground's composites after the zoom would count among "the composites".
    bench.session.set_ground(false);
    let w = bench.window;
    let tiles = bench.view().held.as_ref().expect("held").tiles.len();
    let before = bench.view().shown().expect("an image").rgba.clone();
    let own = bench.view().inks().find(PANTONE).expect("listed").clone();

    // 1. One base per tile at the opening; moves compose nothing.
    let (plates, from) = (stub.calls(), stub.composites());
    bench.session.trial_start(w, PANTONE);
    bench.drain(&stub);
    assert_eq!(
        bases_since(&stub, from),
        vec![true; tiles],
        "one base a tile"
    );
    let mut last = [0; 3];
    for step in 0..10u8 {
        last = [step * 20, 255 - step * 20, 100];
        bench.session.trial_color(w, DisplayColor::Rgb(last));
        bench.drain(&stub);
    }
    assert_eq!(
        (stub.calls(), stub.composites()),
        (plates, from + tiles),
        "a move composes nothing"
    );
    assert_eq!(pixel(&bench, PANTONE_AT), tried(last));
    assert_eq!(pixel(&bench, DIE_CUT_AT), {
        let image = &before;
        let region = bench.view().shown().unwrap().region;
        let at = ((DIE_CUT_AT.1 - region.y) * region.width + (DIE_CUT_AT.0 - region.x)) as usize;
        [image[at * 4], image[at * 4 + 1], image[at * 4 + 2]]
    });
    assert_eq!(bench.view().inks().color(PANTONE), None, "no change kept");
    assert_eq!(status(&bench), "");
    bench
        .session
        .trial_color(w, DisplayColor::Rgb(own.swatch.expect("a swatch")));
    bench.drain(&stub);
    assert_eq!(bench.view().shown().unwrap().rgba, before, "its own color");
    assert_eq!(stub.composites(), from + tiles);
    bench.session.trial_end(w);
    bench.drain(&stub);
    assert_eq!(bench.view().shown().unwrap().rgba, before, "Cancel");

    // 2. A zoom during a trial composes bases for the new need, at each k.
    bench.session.trial_start(w, PANTONE);
    bench.session.trial_color(w, DisplayColor::Rgb([0, 255, 0]));
    bench.drain(&stub);
    let from = stub.composites();
    bench.session.zoom_by(w, 2.0);
    to_corner(&mut bench.session, w, [false, false]);
    bench.drain(&stub);
    let tiles = bench.view().held.as_ref().expect("held").tiles.len();
    assert_eq!(
        bases_since(&stub, from),
        vec![true; 2 * tiles],
        "k 1, then 4"
    );
    assert_eq!(pixel(&bench, PANTONE_AT), tried([0, 255, 0]));
    let from = stub.composites();
    bench.session.trial_end(w);
    bench.drain(&stub);
    assert_eq!(
        bases_since(&stub, from),
        vec![false; tiles],
        "the composites"
    );
    assert_ne!(pixel(&bench, PANTONE_AT), tried([0, 255, 0]));
    let before = bench.view().shown().expect("an image").rgba.clone();

    // 3. Late results: an apply after Cancel, a base of the opening before.
    bench.session.trial_start(w, PANTONE);
    bench.drain(&stub);
    let shown = Arc::clone(bench.view().shown().unwrap());
    bench.session.trial_color(w, DisplayColor::Rgb([0, 0, 255]));
    bench.session.poll(&bench.jobs);
    assert!(bench.session.busy(), "its apply in flight");
    bench.session.trial_end(w);
    bench.drain(&stub);
    assert!(
        Arc::ptr_eq(bench.view().shown().unwrap(), &shown),
        "no apply after Cancel: the image before the picker opened"
    );
    stub.composites_gated.store(true, Ordering::SeqCst);
    bench.session.trial_start(w, PANTONE);
    bench.session.poll(&bench.jobs);
    bench.session.trial_end(w);
    bench.session.trial_start(w, "Die cut");
    stub.composites_gated.store(false, Ordering::SeqCst);
    bench.drain(&stub);
    bench.session.trial_color(w, DisplayColor::Rgb([0, 255, 0]));
    bench.drain(&stub);
    let at = |image: &[u8], (x, y): (u32, u32)| {
        let region = bench.view().shown().unwrap().region;
        let at = ((y - region.y) * region.width + (x - region.x)) as usize * 4;
        [image[at], image[at + 1], image[at + 2]]
    };
    assert_eq!(
        pixel(&bench, PANTONE_AT),
        at(&before, PANTONE_AT),
        "PANTONE 485 C in its own color"
    );
    bench.session.trial_end(w);
    bench.drain(&stub);
    assert_eq!(
        bench.view().shown().unwrap().rgba,
        before,
        "Cancel restores"
    );

    // 4. OK: the command, then the end; the trial's image until the composites come.
    bench.session.trial_start(w, PANTONE);
    bench
        .session
        .trial_color(w, DisplayColor::Rgb([200, 220, 240]));
    bench.drain(&stub);
    let trial = Arc::clone(bench.view().shown().unwrap());
    bench.run(
        "ink.color.rgb",
        json!({ "ink": PANTONE, "r": 200, "g": 220, "b": 240 }),
    );
    bench.session.trial_end(w);
    assert!(
        Arc::ptr_eq(bench.view().shown().unwrap(), &trial),
        "no flash"
    );
    bench.drain(&stub);
    let base = [PANTONE_AT.0 as u8, PANTONE_AT.1 as u8, 40];
    let stub_x = [0, 1, 2].map(|i| base[i].saturating_sub(255 - [200, 220, 240][i]));
    assert_eq!(
        pixel(&bench, PANTONE_AT),
        stub_x,
        "the stub's composite with X"
    );
    bench.run("ink.color.reset", json!({ "ink": PANTONE }));
    bench.drain(&stub);

    // 5. An opening ends the trial before the new document's jobs.
    bench.session.trial_start(w, PANTONE);
    bench.drain(&stub);
    bench.open(&folder.0.join("inks.pdf"));
    assert!(bench.session.trial(w).is_none());
    let from = stub.composites();
    bench.drain(&stub);
    assert!(
        bases_since(&stub, from).iter().all(|base| !base),
        "no base after the opening"
    );
}

/// a trial's job stopped by the first number typed frees no slot but its own as it
/// returns: the job begun anew at the same composite generation holds the next one.
#[test]
fn a_stopped_trial_job_frees_its_own_slot() {
    let folder = Folder::new("trial-slot");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let w = bench.window;
    bench.session.trial_start(w, PANTONE);
    bench.session.trial_color(w, DisplayColor::Rgb([0, 255, 0]));
    bench.session.poll(&bench.jobs);
    let (generation, trial) = bench.view().composing.expect("a base job");
    bench.session.trial_value(w, semi_opaque(50));
    bench.session.poll(&bench.jobs);
    let next = bench.view().composing;
    assert!(next.is_some_and(|next| next != (generation, trial)), "anew");
    let stopped = Err(crate::session::JobError::Stopped);
    bench.session.apply_composite(w, generation, trial, stopped);
    assert_eq!(bench.view().composing, next, "the new job's slot");
    bench.drain(&stub);
}

/// A Semi-opaque number as the picker tries it.
fn semi_opaque(percent: u8) -> Option<(InkKind, u8)> {
    Some((InkKind::Opaque, crate::opacity_at(percent)))
}

/// The stub's "PANTONE 485 C" square on page 1, raster pixels.
fn in_pantone(x: u32, y: u32) -> bool {
    (16..40).contains(&x) && (48..72).contains(&y)
}

/// The shown image: its region and bytes.
fn image(bench: &Bench) -> (ifpdf_view_drawing::Region, Vec<u8>) {
    let image = bench.view().shown().expect("an image");
    (image.region, image.rgba.clone())
}

/// The pixels of `image` inside (`true`) or outside "PANTONE 485 C"'s square.
fn pixels(
    (region, rgba): &(ifpdf_view_drawing::Region, Vec<u8>),
    inside: bool,
) -> Vec<((u32, u32), [u8; 3])> {
    let mut out = Vec::new();
    for y in region.y..region.y + region.height {
        for x in region.x..region.x + region.width {
            if in_pantone(x, y) == inside {
                let at = ((y - region.y) * region.width + (x - region.x)) as usize * 4;
                out.push(((x, y), [rgba[at], rgba[at + 1], rgba[at + 2]]));
            }
        }
    }
    out
}

/// the composite job composes the covered tile.
#[test]
fn the_composite_job_covers() {
    let folder = Folder::new("17-t-o2");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let before = image(&bench);
    bench.run("ink.alone", json!({ "ink": PANTONE }));
    bench.drain(&stub);
    let alone = image(&bench);
    bench.run("ink.alone", json!({ "ink": PANTONE }));
    bench.drain(&stub);
    assert_eq!(image(&bench), before, "every ink again");

    bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "opaque" }));
    bench.drain(&stub);
    let opaque = image(&bench);
    assert_eq!(opaque.0, before.0, "the same region");
    assert!(!pixels(&opaque, true).is_empty(), "the square is shown");
    assert_eq!(
        pixels(&opaque, true),
        pixels(&alone, true),
        "inside its square: PANTONE 485 C alone"
    );
    assert_eq!(
        pixels(&opaque, false),
        pixels(&before, false),
        "every other pixel as before"
    );
    bench.run("ink.order.move", json!({ "ink": PANTONE, "to": 1 }));
    bench.drain(&stub);
    assert_eq!(image(&bench), before, "printed first: it covers nothing");
    // The back side: printed first, it covers the inks printed after it; the side change
    // recomposes the covered tile.
    bench.run("view.back", json!({}));
    bench.drain(&stub);
    assert_eq!(
        pixels(&image(&bench), true),
        pixels(&alone, true),
        "the back side, inside its square: PANTONE 485 C alone"
    );
}

/// the trial's base is covered by the full shown list, its apply reads the
/// covered planes.
#[test]
fn the_trial_over_covered_planes() {
    let folder = Folder::new("17-t-o3");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let w = bench.window;
    bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "opaque" }));
    bench.drain(&stub);
    let before = image(&bench);

    bench.session.trial_start(w, PANTONE);
    bench.session.trial_color(w, DisplayColor::Rgb([0, 128, 0]));
    bench.drain(&stub);
    let tried = image(&bench);
    assert!(
        pixels(&tried, true)
            .iter()
            .all(|(_, pixel)| *pixel == [0, 128, 0]),
        "inside its square only the tried color: {:?}",
        pixels(&tried, true).first()
    );
    bench.session.trial_end(w);
    bench.drain(&stub);

    bench.session.trial_start(w, "Cyan");
    bench.session.trial_color(w, DisplayColor::Rgb([0, 0, 255]));
    bench.drain(&stub);
    assert_eq!(
        pixels(&image(&bench), true),
        pixels(&before, true),
        "Cyan lies under PANTONE 485 C: its square as before"
    );
    bench.session.trial_end(w);
    bench.drain(&stub);
}

/// a kind tried is the picture of the same pick by `ink.kind`, with no color tried
/// and with one, in both readings of the kinds; canceled, the first picture is back. Under a
/// treatment a pick of Technical waits, and is taken up as the treatment goes.
#[test]
fn a_kind_is_tried_as_ok_sets_it() {
    let folder = Folder::new("kind-tried");
    let green = DisplayColor::Rgb([0, 128, 0]);
    for overlay in ["simple", "simulation"] {
        let stub = Stub::inks();
        let mut bench = opened(&stub, &folder);
        points(&mut bench);
        let w = bench.window;
        bench.run("app.overlay", json!({ "mode": overlay }));
        bench.drain(&stub);
        let first = image(&bench);
        let kinds = [
            ("opaque", InkKind::Opaque),
            ("technical", InkKind::Technical),
            ("varnish", InkKind::Varnish),
            ("normal", InkKind::Normal),
        ];
        // The pictures OK gives.
        let mut given = Vec::new();
        for (word, _) in kinds {
            bench.run("ink.kind", json!({ "ink": PANTONE, "kind": word }));
            bench.drain(&stub);
            given.push(image(&bench));
        }
        assert!(given[0] != first && given[2] != given[0], "{overlay}");
        bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "opaque" }));
        let [r, g, b] = green.rgb();
        let color = json!({ "ink": PANTONE, "r": r, "g": g, "b": b });
        bench.run("ink.color.rgb", color);
        bench.drain(&stub);
        let colored = image(&bench);
        bench.run("ink.color.reset", json!({ "ink": PANTONE }));
        bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "normal" }));
        bench.drain(&stub);
        assert!(image(&bench) == first);

        bench.session.trial_start(w, PANTONE);
        for ((word, kind), given) in kinds.into_iter().zip(&given) {
            bench.session.trial_value(w, Some((kind, kind.opacity())));
            bench.drain(&stub);
            assert!(image(&bench) == *given, "{overlay}: {word}");
        }
        let opaque = Some((InkKind::Opaque, u8::MAX));
        bench.session.trial_value(w, opaque);
        bench.session.trial_color(w, green);
        bench.drain(&stub);
        assert!(image(&bench) == colored, "{overlay}: a color too");
        bench.session.trial_end(w);
        bench.drain(&stub);
        assert!(image(&bench) == first, "{overlay}: canceled");

        let technical = Some((InkKind::Technical, u8::MAX));
        let tool = |on: bool| json!({ "id": crate::MISREGISTRATION, "on": on });
        bench.run("check.pick", tool(true));
        bench.drain(&stub);
        let treated = image(&bench);
        bench.session.trial_start(w, PANTONE);
        bench.session.trial_value(w, technical);
        bench.drain(&stub);
        assert!(image(&bench) == treated, "{overlay}: it waits for OK");
        bench.run("check.pick", tool(false));
        assert!(bench.session.trial_value(w, technical), "taken up");
        bench.drain(&stub);
        assert!(image(&bench) == given[1], "{overlay}: the treatment gone");
        bench.session.trial_end(w);
        bench.drain(&stub);
    }
}

/// the kinds, the print order, the shade, the back side, pages and openings.
#[test]
fn the_kinds_and_the_order() {
    let folder = Folder::new("17-t-s4");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let w = bench.window;
    let of = |bench: &Bench, name: &str| {
        let shown = bench.session.shown_inks(bench.window);
        let ink = shown.inks.iter().find(|ink| ink.name == name).cloned();
        ink.map(|ink| (ink.kind, ink.opacity, ink.color.map(WideColor::srgb)))
    };
    let listed = |bench: &Bench| -> Vec<String> {
        let list = bench.view().inks().list();
        list.iter().map(|ink| ink.name.clone()).collect()
    };
    let code =
        |bench: &mut Bench, id: &str, settings| bench.try_run(id, settings).unwrap_err().code;
    let plate_order = listed(&bench);

    // Kinds.
    let kind = |bench: &mut Bench, ink: &str, kind: &str| {
        bench.run("ink.kind", json!({ "ink": ink, "kind": kind }));
    };
    kind(&mut bench, PANTONE, "opaque");
    assert_eq!(of(&bench, PANTONE), Some((InkKind::Opaque, 255, None)));
    assert_eq!(status(&bench), "Inks: 7 of 7, ink kinds changed");
    kind(&mut bench, PANTONE, "technical");
    assert_eq!(of(&bench, PANTONE), Some((InkKind::Technical, 255, None)));
    kind(&mut bench, PANTONE, "varnish");
    assert_eq!(of(&bench, PANTONE), Some((InkKind::Varnish, 0, None)));
    kind(&mut bench, PANTONE, "normal");
    assert_eq!(of(&bench, PANTONE), Some((InkKind::Normal, 0, None)));
    assert_eq!(status(&bench), "");
    let glossy = json!({ "ink": PANTONE, "kind": "glossy" });
    assert_eq!(code(&mut bench, "ink.kind", glossy), "command.settings");
    let nope = json!({ "ink": "nope", "kind": "opaque" });
    assert_eq!(code(&mut bench, "ink.kind", nope), "ink.unknown");

    // Order.
    let to = |bench: &mut Bench, ink: &str, to: usize| {
        bench.try_run("ink.order.move", json!({ "ink": ink, "to": to }))
    };
    to(&mut bench, PANTONE, 1).expect("moved");
    assert_eq!(listed(&bench)[0], PANTONE);
    assert_eq!(status(&bench), "Inks: 7 of 7, print order changed");
    for place in [0, 8] {
        let refused = to(&mut bench, PANTONE, place).unwrap_err();
        assert_eq!(refused.code, "command.settings", "to {place}");
    }
    let moves = bench.view().inks().moves.len();
    to(&mut bench, PANTONE, 1).expect("its own place");
    assert_eq!(
        bench.view().inks().moves.len(),
        moves,
        "its own place: no move"
    );
    bench.run("ink.order.reset", json!({}));
    assert_eq!(listed(&bench), plate_order);
    assert_eq!(status(&bench), "");

    // The shade, page 2: White's swatch is the paper.
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    let shade = Some([232, 232, 232]);
    kind(&mut bench, "White", "opaque");
    assert_eq!(of(&bench, "White").map(|o| o.2), Some(shade));
    assert_eq!(status(&bench), "Inks: 7 of 7, ink kinds changed");
    let white = |bench: &mut Bench, [r, g, b]: [u8; 3]| {
        bench.run(
            "ink.color.rgb",
            json!({ "ink": "White", "r": r, "g": g, "b": b }),
        );
    };
    white(&mut bench, [255, 255, 255]);
    assert!(
        bench.view().inks().color("White").is_some(),
        "paper white kept"
    );
    assert_eq!(of(&bench, "White").map(|o| o.2), Some(Some([255; 3])));
    assert_eq!(
        status(&bench),
        "Inks: 7 of 7, ink colors changed, ink kinds changed"
    );
    bench.run("ink.color.reset", json!({ "ink": "White" }));
    assert_eq!(of(&bench, "White").map(|o| o.2), Some(shade));
    white(&mut bench, [232, 232, 232]);
    assert_eq!(bench.view().inks().color("White"), None, "the own color");
    for (name, kind_of) in [
        ("technical", InkKind::Technical),
        ("varnish", InkKind::Varnish),
    ] {
        kind(&mut bench, "White", name);
        assert_eq!(
            of(&bench, "White"),
            Some((kind_of, kind_of.opacity(), shade))
        );
    }
    kind(&mut bench, "White", "normal");
    assert_eq!(of(&bench, "White").map(|o| o.2), Some(None));

    // Sides.
    kind(&mut bench, PANTONE, "opaque");
    to(&mut bench, "Cyan", 3).expect("moved");
    let order = listed(&bench);
    let names_of = |bench: &Bench| -> Vec<String> {
        let shown = bench.session.shown_inks(bench.window);
        shown.inks.iter().map(|ink| ink.name.clone()).collect()
    };
    assert!(!bench.session.shown_inks(w).back);
    bench.run("view.back", json!({}));
    assert_eq!(names_of(&bench), order, "the back side: print order");
    assert!(bench.session.shown_inks(w).back);
    bench.run("view.mirror", json!({}));
    assert_eq!(names_of(&bench), order, "mirrored too");
    assert!(bench.session.shown_inks(w).back);
    bench.run("view.back", json!({}));
    assert!(!bench.session.shown_inks(w).back, "the front again");

    // Pages, the other ink commands, openings.
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    bench.run("ink.all", json!({}));
    bench.run("ink.color.reset", json!({ "ink": PANTONE }));
    assert_eq!(listed(&bench), order, "kept");
    assert_eq!(bench.view().inks().kind(PANTONE), InkKind::Opaque, "kept");
    bench.open(&folder.0.join("inks.pdf"));
    bench.drain(&stub);
    assert_eq!(listed(&bench), plate_order, "an opening resets the order");
    assert_eq!(bench.view().inks().kind(PANTONE), InkKind::Normal);

    // A move while the file information is read, replayed by name when it is ready.
    let gathering = Arc::new(super::Gathering {
        stub: Stub::inks(),
        calls: Default::default(),
        entries: std::sync::Mutex::new(std::sync::mpsc::channel().0),
        latch: Default::default(),
    });
    let mut bench = Bench::new(gathering.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.0.join("inks.pdf"));
    bench.poll_until(|s| s.view(bench_window(s)).is_some_and(|v| v.shown().is_some()));
    bench.run("view.page.next", json!({}));
    bench.poll_until(|s| {
        s.view(bench_window(s))
            .is_some_and(|v| v.inks().find("White").is_some())
    });
    to(&mut bench, "Cyan", 5).expect("moved");
    assert_eq!(
        listed(&bench),
        ["Magenta", "Yellow", "Black", "White", "Cyan"]
    );
    gathering.release();
    bench.session.settle(&bench.jobs);
    assert_eq!(
        listed(&bench),
        [
            "Magenta", "Yellow", "Black", PANTONE, "Die cut", "White", "Cyan"
        ],
        "ready: Cyan still after White"
    );
    bench.run("ink.order.reset", json!({}));
    assert_eq!(listed(&bench), plate_order);
}

/// Kraft: Paper or board of RGB (190, 150, 105).
const KRAFT: [u8; 3] = [190, 150, 105];

/// Whether raster pixel (`x`, `y`) lies less than 2 pixels from "PANTONE 485 C"'s square.
fn near_pantone(x: u32, y: u32) -> bool {
    (15..41).contains(&x) && (47..73).contains(&y)
}

/// the page's color before its picture is the substrate's, and white for one ink alone
/// in black, a film with no substrate: brown there would flash as white does on kraft.
#[test]
fn the_paper_is_the_substrate_but_of_a_black_film() {
    let folder = Folder::new("paper");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let paper = |bench: &Bench| {
        let view = bench.session.view(bench.window).expect("the window");
        let navigator = crate::navigator::overview(&bench.session, bench.window);
        assert_eq!(navigator.expect("a page").paper, view.paper());
        view.paper()
    };
    assert_eq!(paper(&bench), [255; 3]);
    let [r, g, b] = KRAFT;
    bench.run("substrate.color.rgb", json!({ "r": r, "g": g, "b": b }));
    assert_eq!(paper(&bench), KRAFT);
    bench.run("ink.alone", json!({ "ink": PANTONE }));
    assert_eq!(
        paper(&bench),
        KRAFT,
        "one ink in its color is on the substrate"
    );
    bench.run("ink.black", json!({ "on": true }));
    assert_eq!(paper(&bench), [255; 3]);
}

/// the composite job lays the substrate, by the covered share, over the
/// trial's fold planes too, never on one ink in black.
#[test]
fn the_composite_job_lays_the_substrate() {
    let folder = Folder::new("17-t-b4");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let w = bench.window;
    let paper = image(&bench);
    bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "opaque" }));
    bench.drain(&stub);
    let opaque = image(&bench);
    bench.run("ink.alone", json!({ "ink": PANTONE }));
    bench.run("ink.black", json!({ "on": true }));
    bench.drain(&stub);
    let black = image(&bench);
    bench.run("ink.black", json!({ "on": false }));
    bench.run("ink.alone", json!({ "ink": PANTONE }));
    bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "normal" }));
    bench.drain(&stub);
    assert_eq!(image(&bench), paper, "every ink again, on white paper");

    // (a) Kraft under every pixel.
    let [r, g, b] = KRAFT;
    bench.run("substrate.color.rgb", json!({ "r": r, "g": g, "b": b }));
    bench.drain(&stub);
    let kraft = image(&bench);
    assert_eq!(kraft.0, paper.0, "(a) the same region");
    let laid: Vec<u8> = paper
        .1
        .chunks(4)
        .flat_map(|pixel| {
            let own = [pixel[0], pixel[1], pixel[2]];
            let [r, g, b] = overprinted(&[(own, 255), (KRAFT, 255)]);
            [r, g, b, pixel[3]]
        })
        .collect();
    assert!(laid != paper.1, "(a) kraft changes the image");
    assert_eq!(kraft.1, laid, "(a) every pixel on kraft");

    // (b) An opaque ink hides the kraft.
    bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "opaque" }));
    bench.drain(&stub);
    assert!(!pixels(&opaque, true).is_empty(), "(b) the square is shown");
    assert_eq!(
        pixels(&image(&bench), true),
        pixels(&opaque, true),
        "(b) inside its square: as on white paper"
    );

    // (c) Its trial: the tried color inside its square, kraft away from it.
    bench.session.trial_start(w, PANTONE);
    bench.session.trial_color(w, DisplayColor::Rgb([0, 128, 0]));
    bench.drain(&stub);
    let tried = image(&bench);
    assert!(
        pixels(&tried, true)
            .iter()
            .all(|(_, pixel)| *pixel == [0, 128, 0]),
        "(c) inside its square only the tried color: {:?}",
        pixels(&tried, true).first()
    );
    let away = |image: &(ifpdf_view_drawing::Region, Vec<u8>)| -> Vec<((u32, u32), [u8; 3])> {
        pixels(image, false)
            .into_iter()
            .filter(|((x, y), _)| !near_pantone(*x, *y))
            .collect()
    };
    assert_eq!(away(&tried), away(&kraft), "(c) away from its square");
    bench.session.trial_end(w);
    bench.drain(&stub);

    // (d) One ink in black: the film, no substrate.
    bench.run("ink.alone", json!({ "ink": PANTONE }));
    bench.run("ink.black", json!({ "on": true }));
    bench.drain(&stub);
    assert_eq!(image(&bench), black, "(d) alone in black");
}

/// a substrate change starts composite jobs only, and
/// leaves the picture generation and a held meter reading as they are.
#[test]
fn a_substrate_change_draws_no_plates() {
    let folder = Folder::new("17-t-b5");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    let w = bench.window;
    bench.run("meter.point", json!({ "page": 1, "x": 50.0, "y": 700.0 }));
    bench.drain(&stub);
    let reading = bench.view().meter().readings.first().cloned();
    assert!(reading.is_some(), "a held reading");
    let plates = stub.calls();
    let pictures = bench.session.views[&w].picture_generation;
    let meters = bench.session.views[&w].meter_generation;
    for (id, settings) in [
        (
            "substrate.color.rgb",
            json!({ "r": 190, "g": 150, "b": 105 }),
        ),
        ("substrate.kind", json!({ "kind": "clear" })),
    ] {
        let composites = stub.composites();
        bench.run(id, settings);
        bench.session.poll(&bench.jobs);
        assert!(
            bench.session.stops(w, Kind::Plates).is_empty(),
            "{id}: no plates job"
        );
        assert!(
            bench.session.stops(w, Kind::Meter).is_empty(),
            "{id}: no meter job"
        );
        assert!(
            !bench.session.stops(w, Kind::Composite).is_empty(),
            "{id}: a composite job"
        );
        bench.drain(&stub);
        assert!(stub.composites() > composites, "{id}: it composes again");
        assert_eq!(
            bench.session.views[&w].picture_generation, pictures,
            "{id}: the picture generation"
        );
        assert_eq!(
            bench.session.views[&w].meter_generation, meters,
            "{id}: the meter generation"
        );
        assert_eq!(
            bench.view().meter().readings.first().cloned(),
            reading,
            "{id}: the held reading"
        );
    }
    assert_eq!(stub.calls(), plates, "a substrate change renders nothing");
}

/// the substrate's kinds and colors, the
/// refusals, the status, the shade near it, its life across pages, sides, ink commands and
/// openings.
#[test]
fn the_substrate_state() {
    use crate::substrate::ViewSubstrate;
    use ifpdf_view_drawing::{Substrate, SubstrateKind, testing};
    let folder = Folder::new("17-t-s6");
    let stub = Stub::inks();
    let mut bench = opened(&stub, &folder);
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    let drawn = |bench: &Bench| bench.session.shown_inks(bench.window).substrate;
    let substrate = |kind, color| Substrate { kind, color };
    let rgb = |bench: &mut Bench, [r, g, b]: [u8; 3]| {
        bench.run("substrate.color.rgb", json!({ "r": r, "g": g, "b": b }));
    };
    let kind = |bench: &mut Bench, kind: &str| {
        bench.run("substrate.kind", json!({ "kind": kind }));
    };
    use SubstrateKind::{Clear, Metallized, Paper};
    let changed = "Inks: 7 of 7, substrate changed";

    // Kinds and colors.
    assert_eq!(drawn(&bench), Substrate::default(), "white paper first");
    assert_eq!(status(&bench), "");
    kind(&mut bench, "clear");
    assert_eq!(drawn(&bench), substrate(Clear, [255; 3]));
    assert_eq!(status(&bench), changed);
    rgb(&mut bench, [200, 150, 100]);
    assert_eq!(drawn(&bench), substrate(Clear, [200, 150, 100]));
    kind(&mut bench, "clear");
    assert_eq!(
        drawn(&bench),
        substrate(Clear, [200, 150, 100]),
        "the same kind: nothing"
    );
    kind(&mut bench, "paper");
    assert_eq!(drawn(&bench), substrate(Paper, [255; 3]), "paper's default");
    assert_eq!(status(&bench), "");
    rgb(&mut bench, KRAFT);
    assert_eq!(drawn(&bench), substrate(Paper, KRAFT));
    assert_eq!(status(&bench), changed);
    bench.run(
        "substrate.color.lab",
        json!({ "l": 70.0, "a": 0.0, "b": 0.0 }),
    );
    let lab = [70.0, 0.0, 0.0];
    assert_eq!(
        bench.view().substrate(),
        ViewSubstrate {
            kind: Paper,
            color: DisplayColor::Lab {
                lab,
                color: testing::from_lab(lab)
            }
        },
        "kept as Lab"
    );
    kind(&mut bench, "metallized");
    assert_eq!(drawn(&bench), substrate(Metallized, [192; 3]));
    let code =
        |bench: &mut Bench, id: &str, settings| bench.try_run(id, settings).unwrap_err().code;
    let glass = json!({ "kind": "glass" });
    assert_eq!(
        code(&mut bench, "substrate.kind", glass),
        "command.settings"
    );
    let over = json!({ "r": 256, "g": 0, "b": 0 });
    assert_eq!(
        code(&mut bench, "substrate.color.rgb", over),
        "command.settings"
    );
    let lab_over = json!({ "l": 101.0, "a": 0.0, "b": 0.0 });
    assert_eq!(
        code(&mut bench, "substrate.color.lab", lab_over),
        "command.settings"
    );
    assert_eq!(
        drawn(&bench),
        substrate(Metallized, [192; 3]),
        "refused: kept"
    );
    bench.run("substrate.reset", json!({}));
    assert_eq!(drawn(&bench), Substrate::default(), "reset: white paper");
    assert_eq!(status(&bench), "");

    // The shade near the substrate: White's swatch is the paper on page 2.
    let white = |bench: &Bench| {
        let shown = bench.session.shown_inks(bench.window);
        let ink = shown.inks.iter().find(|ink| ink.name == "White").cloned();
        ink.map(|ink| ink.color.map(WideColor::srgb))
    };
    bench.run("ink.kind", json!({ "ink": "White", "kind": "opaque" }));
    assert_eq!(
        white(&bench),
        Some(Some([232; 3])),
        "the shade on white paper"
    );
    rgb(&mut bench, KRAFT);
    assert_eq!(white(&bench), Some(None), "not near kraft: its own color");
    kind(&mut bench, "clear");
    assert_eq!(white(&bench), Some(None), "no ink is near clear film");
    bench.run("substrate.reset", json!({}));
    assert_eq!(white(&bench), Some(Some([232; 3])), "the shade again");

    // Pages, sides and ink commands keep it.
    rgb(&mut bench, KRAFT);
    let kraft = substrate(Paper, KRAFT);
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    assert_eq!(drawn(&bench), kraft, "a page");
    bench.run("view.back", json!({}));
    assert_eq!(drawn(&bench), kraft, "the back side");
    for (id, settings) in [
        ("ink.all", json!({})),
        ("ink.color.reset", json!({ "ink": PANTONE })),
        ("ink.order.reset", json!({})),
    ] {
        bench.run(id, settings);
        assert_eq!(drawn(&bench), kraft, "{id}");
    }
    bench.open(&folder.0.join("inks.pdf"));
    bench.drain(&stub);
    assert_eq!(drawn(&bench), Substrate::default(), "an opening resets it");

    // A swatch first learned on kraft: White's, from page 2's plates while the file
    // information is read.
    let gathering = Arc::new(super::Gathering {
        stub: Stub::inks(),
        calls: Default::default(),
        entries: std::sync::Mutex::new(std::sync::mpsc::channel().0),
        latch: Default::default(),
    });
    let mut bench = Bench::new(gathering.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.0.join("inks.pdf"));
    bench.poll_until(|s| s.view(bench_window(s)).is_some_and(|v| v.shown().is_some()));
    assert_eq!(
        bench.view().inks().find("White"),
        None,
        "White not listed yet"
    );
    rgb(&mut bench, KRAFT);
    bench.run("view.page.next", json!({}));
    bench.poll_until(|s| {
        s.view(bench_window(s))
            .is_some_and(|v| v.inks().find("White").is_some())
    });
    bench.run("ink.kind", json!({ "ink": "White", "kind": "opaque" }));
    assert_eq!(
        white(&bench),
        Some(None),
        "first learned on kraft: no shade"
    );
    gathering.release();
    bench.session.settle(&bench.jobs);
}



#[test]
fn host_places_are_absolute() {
    let names =
        |list: &[&str]| -> Vec<String> { list.iter().map(|name| name.to_string()).collect() };
    let merged = names(&["C", "M", "Y", "K", "White", "Green"]);
    let places = [(String::from("White"), 1), (String::from("C"), 2)];
    assert_eq!(
        crate::host_places(&merged, &places),
        names(&["White", "C", "M", "Y", "K", "Green"])
    );
    // White 9 is clamped to 6; Green takes 6 first by its place, White the last free place
    // before it.
    let base = names(&["C", "M", "Y", "K", "Green", "White"]);
    let places = [(String::from("White"), 9), (String::from("Green"), 6)];
    assert_eq!(
        crate::host_places(&base, &places),
        names(&["C", "M", "Y", "K", "White", "Green"])
    );
}

/// A latch a test opens: closed, a call waits on it; open, every later call passes.
#[derive(Default)]
pub(super) struct Latch(std::sync::Mutex<bool>, std::sync::Condvar);

impl Latch {
    pub(super) fn wait(&self) {
        let mut open = self.0.lock().unwrap();
        while !*open {
            open = self.1.wait(open).unwrap();
        }
    }

    pub(super) fn open(&self) {
        *self.0.lock().unwrap() = true;
        self.1.notify_all();
    }
}




pub(super) struct Sourced {
    pub(super) stub: Arc<Stub>,
    pub(super) gate: Option<Arc<Latch>>,
    pub(super) order: Option<FileOrder>,

    pub(super) values: Option<FileValues>,
}


const FILE_ORDER: [&str; 7] = ifpdf_view_document::testing::SOURCED_ORDER;

impl Render for Sourced {
    fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.stub.plates(d, r)
    }

    fn composite(
        &self,
        d: &Document,
        t: &Tile,
        s: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.stub.composite(d, t, s)
    }

    fn tints(&self, d: &Document, e: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.stub.tints(d, e)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.stub.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.stub.to_lab(color)
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.stub.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.stub.raster(d, page, ppi)
    }

    fn boxes(&self, d: &Document, page: usize) -> Result<ifpdf_view_drawing::PageBoxes, DrawError> {
        self.stub.boxes(d, page)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> FileInfo {
        if let Some(gate) = &self.gate {
            gate.wait();
        }
        let mut info = document.info(cancel);
        info.values = self.values.clone().unwrap_or_else(sourced_values);
        if let Some(order) = &self.order {
            info.values.order = order.clone();
        }
        info.screens = sourced_screens();
        info
    }
}

/// A host whose ink definitions wait on `gate`; `None` answers an error.
pub(super) struct TestHost {
    pub(super) gate: Arc<Latch>,
    pub(super) inks: Option<Vec<InkDefinition>>,
}

impl Resources for TestHost {
    fn inks(&self, _doc: &Handle) -> Result<Vec<InkDefinition>, HostError> {
        self.gate.wait();
        self.inks
            .clone()
            .ok_or_else(|| HostError::Refused("a test host's refusal".to_string()))
    }
}

/// A host's definition of `name`: its class, opacity and place.
pub(super) fn defined(
    name: &str,
    kind: InkClass,
    opacity: Option<f64>,
    order: Option<u32>,
) -> InkDefinition {
    InkDefinition {
        name: name.to_string(),
        aliases: Vec::new(),
        kind,
        prints: kind != InkClass::Technical,
        lab: [100.0, 0.0, 0.0],
        tints: Vec::new(),
        opacity,
        order,
        cxf: None,
    }
}

/// The listed inks' names in print order.
fn order(bench: &Bench) -> Vec<String> {
    let inks = bench.view().inks();
    inks.list().iter().map(|ink| ink.name.clone()).collect()
}

/// The registered tools, panels and quality control tools given to the session, as the shell
/// gives them.
pub(super) fn points(bench: &mut Bench) {
    (bench.registrar.give_points(&mut bench.session)).expect("the points");
}

/// A bench of `render` with `host`'s ink definitions, `inks_pdf()` opened: polled until the
/// opening applies (the information may wait).
pub(super) fn sourced_bench(
    render: Arc<dyn Render>,
    host: Option<Arc<dyn Resources>>,
    folder: &Folder,
) -> Bench {
    sourced(Bench::new(render, 3), host, None, folder)
}

/// [`sourced_bench`] in `bench`; the settings are `start` where one is given, set after the points,
/// as the shell sets those it read.
fn sourced(
    mut bench: Bench,
    host: Option<Arc<dyn Resources>>,
    start: Option<crate::Arrangement>,
    folder: &Folder,
) -> Bench {
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    if let Some(host) = host {
        bench.session.set_resources(host);
    }
    points(&mut bench);
    if let Some(start) = start {
        bench.session.set_start_arrangement(start);
    }
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    let w = bench.window;
    bench.poll_until(|s| s.view(w).is_some_and(|v| v.document().is_some()));
    bench
}

pub(super) fn ready(session: &crate::Session, window: crate::WindowId) -> bool {
    session
        .view(window)
        .and_then(|view| view.document())
        .and_then(|id| session.file_info(id))
        .is_some_and(|state| matches!(state, crate::InfoState::Ready(_)))
}





#[test]
fn the_file_values_apply_at_ready() {
    use crate::ValueSource;
    let folder = Folder::new("17-t-s7a");
    let stub = Stub::inks();
    let gate = Arc::new(Latch::default());
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate: Some(gate.clone()),
        order: None,
        values: None,
    });
    let host = Arc::new(ifpdf_view_host::memory::MemoryHost::new());
    let mut bench = sourced_bench(render, Some(host), &folder);
    let w = bench.window;
    // (a) Gathering, on page 2 (White's): every kind Normal, the page's plate order; White
    // Opaque is a change.
    bench.run("view.page.next", json!({}));
    stub.open_all();
    bench.poll_until(|s| s.view(w).is_some_and(|v| v.inks().find("White").is_some()));
    let plates = order(&bench);
    for name in &plates {
        assert_eq!(bench.view().inks().kind(name), InkKind::Normal, "{name}");
    }
    bench.run("ink.kind", json!({ "ink": "White", "kind": "opaque" }));
    let inks = bench.view().inks();
    assert_eq!(inks.source_of_kind("White"), ValueSource::Changed);
    assert!(inks.kinds_changed());
    // (e) Before `Ready`, on page 1, the meter counts "Die cut".
    bench.run("view.page.previous", json!({}));
    bench.poll_until(|s| {
        stub.open_all();
        s.view(w)
            .is_some_and(|v| v.page() == 1 && v.page_size().is_some())
    });
    let ppi = 300.0;
    let (x, y) = DIE_CUT_AT;
    bench.run("tool.pick", json!({ "id": "view.meter" }));
    let point = json!({
        "page": 1,
        "x": (f64::from(x) + 0.5) * 72.0 / ppi,
        "y": 842.0 - (f64::from(y) + 0.5) * 72.0 / ppi,
    });
    bench.run("meter.point", point);
    stub.open_all();
    // The reading of page 1's list: a reading made before page 1's tiles list "Die cut" is
    // dropped when the list changes.
    bench.poll_until(|s| {
        stub.open_all();
        s.view(w)
            .is_some_and(|v| !v.meter().readings.is_empty() && v.inks().find("Die cut").is_some())
    });
    let before = bench.view().meter().readings.first().cloned().unwrap();
    let die_cut = before.sums.get("Die cut").copied().unwrap_or(0);
    assert!(die_cut > 0, "the point lies on Die cut: {before:?}");
    assert_eq!(before.total_sum, before.sums.values().sum::<u64>());
    // (b) `Ready`: the file's values; the memory host answered with nothing.
    gate.open();
    bench.drain(&stub);
    assert!(ready(&bench.session, w));
    let inks = bench.view().inks();
    assert_eq!(inks.kind("White"), InkKind::Opaque);
    assert_eq!(inks.kind(PANTONE), InkKind::Opaque);
    assert_eq!(inks.source_opacity(PANTONE), Some(179));
    assert_eq!(inks.kind("Die cut"), InkKind::Technical);
    assert_eq!(order(&bench), FILE_ORDER.map(String::from));
    assert_eq!(inks.source_of_kind("White"), ValueSource::File);
    assert!(inks.kinds.is_empty(), "(a)'s equal change dropped");
    assert_eq!(status(&bench), "Inks: 7 of 7, ink values from the file");
    // (e) After `Ready` the total leaves the file's Technical ink out.
    let after = bench
        .view()
        .meter()
        .readings
        .first()
        .cloned()
        .expect("read again");
    assert_eq!(after.total_sum, after.sums.values().sum::<u64>() - die_cut);
    // (c) A change from the file's kind is kept; the file's kind clears it.
    bench.run("ink.kind", json!({ "ink": "White", "kind": "normal" }));
    assert_eq!(
        bench.view().inks().source_of_kind("White"),
        ValueSource::Changed
    );
    assert!(
        status(&bench).ends_with(", ink kinds changed"),
        "{}",
        status(&bench)
    );
    bench.run("ink.kind", json!({ "ink": "White", "kind": "opaque" }));
    assert_eq!(
        bench.view().inks().source_of_kind("White"),
        ValueSource::File
    );
    assert!(!bench.view().inks().kinds_changed());
    // (d) A move, then the reset: the file's order.
    bench.run("ink.order.move", json!({ "ink": "Cyan", "to": 7 }));
    let inks = bench.view().inks();
    assert_eq!(inks.source_of_place("Cyan"), ValueSource::Changed);
    assert_eq!(inks.source_of_place("Magenta"), ValueSource::File);
    bench.run("ink.order.reset", json!({}));
    assert_eq!(order(&bench), FILE_ORDER.map(String::from));
    assert_eq!(
        bench.view().inks().source_of_place("Cyan"),
        ValueSource::File
    );
    // (i) A new opening drops the user's changes.
    bench.run("ink.kind", json!({ "ink": "White", "kind": "normal" }));
    bench.run("ink.order.move", json!({ "ink": "Cyan", "to": 7 }));
    bench.open(&folder.file("inks.pdf", &inks_pdf()));
    bench.drain(&stub);
    assert_eq!(bench.view().inks().kind("White"), InkKind::Opaque);
    assert_eq!(order(&bench), FILE_ORDER.map(String::from));
    assert_eq!(status(&bench), "Inks: 7 of 7, ink values from the file");
}


#[test]
fn the_host_values_win() {
    use crate::ValueSource;
    let folder = Folder::new("17-t-s7f");
    let stub = Stub::inks();
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate: None,
        order: None,
        values: None,
    });
    let host = ifpdf_view_host::memory::MemoryHost::new();
    host.set_inks(vec![
        defined("White", InkClass::Varnish, None, Some(1)),
        defined(PANTONE, InkClass::Spot, Some(0.2), None),
        defined("Cyan", InkClass::Process, None, Some(2)),
    ]);
    let mut bench = sourced_bench(render, Some(Arc::new(host)), &folder);
    bench.run("app.overlay", json!({ "mode": "simple" }));
    bench.drain(&stub);
    let inks = bench.view().inks();
    assert_eq!(inks.kind("White"), InkKind::Varnish);
    assert_eq!(inks.source_of_kind("White"), ValueSource::Host);
    assert_eq!(inks.kind(PANTONE), InkKind::Normal);
    assert_eq!(inks.source_of_kind(PANTONE), ValueSource::Host);
    assert_eq!(inks.source_opacity(PANTONE), Some(51));
    assert_eq!(inks.kind("Cyan"), InkKind::Normal, "a class gives no kind");
    assert_eq!(inks.kind("Die cut"), InkKind::Technical, "the file's");
    assert_eq!(
        order(&bench),
        [
            "White", "Cyan", "Magenta", "Black", "Yellow", PANTONE, "Die cut"
        ]
    );
    assert_eq!(inks.source_of_place("White"), ValueSource::Host);
    assert_eq!(inks.source_of_place("Magenta"), ValueSource::File);
    assert_eq!(
        status(&bench),
        "Inks: 7 of 7, ink values from the file, ink values from another program"
    );
}

/// the host's answer is the document's: neither Esc nor an opening that fails, before
/// it is there, loses it.
#[test]
fn the_hosts_answer_outlives_a_stop() {
    for fails in [false, true] {
        let folder = Folder::new("host-stop");
        let stub = Stub::inks();
        let mut bench = Bench::new(stub.clone(), 1);
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        let host = ifpdf_view_host::memory::MemoryHost::new();
        let inks = vec![defined("White", InkClass::Varnish, None, None)];
        host.set_inks(inks.clone());
        bench.session.set_resources(Arc::new(host));
        bench.open(&folder.file("inks.pdf", &inks_pdf()));
        // The one worker is held once the file is read: the host's job waits.
        let (_, held) = bench.hold(Kind::Geometry, 0);
        let w = bench.window;
        bench.poll_until(|session| {
            session
                .view(w)
                .is_some_and(|view| view.document().is_some())
        });
        assert!(bench.view().inks().pending());
        let shown = bench.view().document();
        if fails {
            bench.open(&folder.file("broken.pdf", b"no PDF"));
        } else {
            bench.run("view.draw.stop", json!({}));
        }
        drop(held);
        bench.drain(&stub);
        assert_eq!(bench.message().is_some(), fails);
        assert_eq!(bench.view().document(), shown);
        assert!(!bench.view().inks().pending(), "fails: {fails}");
        assert_eq!(bench.view().inks().host, Some(inks));
    }
}



#[test]
fn a_late_host_keeps_the_users_kind() {
    use crate::ValueSource;
    let folder = Folder::new("17-t-s7g");
    let stub = Stub::inks();
    let refusing = TestHost {
        gate: Arc::new(Latch::default()),
        inks: None,
    };
    refusing.gate.open();
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate: None,
        order: None,
        values: None,
    });
    let mut bench = sourced_bench(render, Some(Arc::new(refusing)), &folder);
    bench.drain(&stub);
    assert!(!bench.view().inks().pending());
    assert_eq!(bench.view().inks().kind("White"), InkKind::Opaque);
    assert_eq!(order(&bench), FILE_ORDER.map(String::from));
    assert_eq!(status(&bench), "Inks: 7 of 7, ink values from the file");

    let info_gate = Arc::new(Latch::default());
    let host = Arc::new(TestHost {
        gate: Arc::new(Latch::default()),
        inks: Some(vec![defined("White", InkClass::Varnish, None, None)]),
    });
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate: Some(info_gate.clone()),
        order: None,
        values: None,
    });
    let mut bench = sourced_bench(render, Some(host.clone()), &folder);
    let w = bench.window;
    bench.run("view.page.next", json!({}));
    bench.poll_until(|s| {
        stub.open_all();
        s.view(w).is_some_and(|v| v.inks().find("White").is_some())
    });
    bench.run("ink.kind", json!({ "ink": "White", "kind": "opaque" }));
    info_gate.open();
    bench.poll_until(|s| ready(s, w));
    let inks = bench.view().inks();
    assert!(inks.pending(), "the host has not answered");
    assert_eq!(inks.kind("White"), InkKind::Opaque);
    assert_eq!(inks.source_of_kind("White"), ValueSource::File);
    assert!(!inks.kinds_changed());
    assert_eq!(
        inks.kind(PANTONE),
        InkKind::Opaque,
        "the file's values do not wait"
    );
    host.gate.open();
    bench.drain(&stub);
    let inks = bench.view().inks();
    assert!(!inks.pending());
    assert_eq!(inks.kind("White"), InkKind::Opaque);
    assert_eq!(inks.source_of_kind("White"), ValueSource::Changed);
}



#[test]
fn the_file_orders_sources() {
    use crate::ValueSource;
    let folder = Folder::new("17-t-s7h");
    let stub = Stub::inks();
    let named: std::collections::BTreeSet<String> = ["White", "Cyan"].map(String::from).into();
    let differ = Arc::new(Sourced {
        stub: stub.clone(),
        gate: None,
        values: None,
        order: Some(FileOrder {
            order: Applied::Differ,
            named: named.clone(),
        }),
    });
    let mut bench = sourced_bench(differ, None, &folder);
    bench.drain(&stub);
    let plates = [
        "Cyan", "Magenta", "Yellow", "Black", PANTONE, "Die cut", "White",
    ];
    assert_eq!(order(&bench), plates.map(String::from));
    let inks = bench.view().inks();
    assert_eq!(inks.source_of_place("White"), ValueSource::FileDiffers);
    assert_eq!(inks.source_of_place("Magenta"), ValueSource::Default);

    let base = plates.map(String::from).to_vec();
    let partial = ifpdf_view_document::source_order(&base, &[vec!["White".into(), "Cyan".into()]])
        .expect("no cycle");
    let applied = Arc::new(Sourced {
        stub: stub.clone(),
        gate: None,
        values: None,
        order: Some(FileOrder {
            order: Applied::Applied(partial.clone()),
            named,
        }),
    });
    let mut bench = sourced_bench(applied, None, &folder);
    bench.drain(&stub);
    assert_eq!(order(&bench), partial);
    assert_eq!(order(&bench)[0], "Magenta", "Magenta moves");
    let inks = bench.view().inks();
    assert_eq!(inks.source_of_place("Magenta"), ValueSource::Default);
    assert_eq!(inks.source_of_place("White"), ValueSource::File);
}

/// The block of `ink` in the Ink Details drawer, its head left out: up to the next hairline.
fn facts(bench: &Bench, ink: &str) -> Vec<String> {
    let lines = bench.panel(bench.window, crate::INK_DETAILS);
    let head = format!("# {ink} | ");
    let at = (lines.iter())
        .position(|line| line.starts_with(&head))
        .unwrap_or_else(|| panic!("{ink} in {lines:#?}"));
    (lines[at + 1..].iter())
        .take_while(|line| *line != "----")
        .map(|line| line.trim().to_string())
        .collect()
}

/// The information of `stub`'s document, edited by `edit`.
pub(super) struct Edited {
    pub(super) stub: Arc<Stub>,
    pub(super) edit: Box<dyn Fn(&mut FileInfo) + Send + Sync>,
}

impl Render for Edited {
    fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.stub.plates(d, r)
    }

    fn composite(
        &self,
        d: &Document,
        t: &Tile,
        s: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.stub.composite(d, t, s)
    }

    fn tints(&self, d: &Document, e: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.stub.tints(d, e)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.stub.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.stub.to_lab(color)
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.stub.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.stub.raster(d, page, ppi)
    }

    fn boxes(&self, d: &Document, page: usize) -> Result<ifpdf_view_drawing::PageBoxes, DrawError> {
        self.stub.boxes(d, page)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> FileInfo {
        let mut info = document.info(cancel);
        (self.edit)(&mut info);
        info
    }
}

/// `hints_pdf()`'s White, Copper and Black in Ink Details, the
/// information given a printing method on White, a second definition and dropped pages on
/// Copper and an ink All: each block's lines in their order, a remark after its readings, the
/// file's print order only where it is not the head's, All last.
#[test]
fn the_file_lines_in_ink_details() {
    use ifpdf_view_document::info;
    use ifpdf_view_document::testing::hints_pdf;
    let folder = Folder::new("166-t-i1");
    let stub = Stub::inks();
    // `listed`: the output intent's array of 9 counted as View's list is, so that White can
    // stand at its file's place.
    let open = |listed: Option<u32>| {
        let render = Arc::new(Edited {
            stub: stub.clone(),
            edit: Box::new(move |file| {
                let white = file.values.inks.entry("White".to_string()).or_default();
                white.method = Some("OffsetLithography".to_string());
                for reading in &mut white.readings {
                    if let (Reading::Place { count, .. }, Some(listed)) = (reading, listed) {
                        *count = listed;
                    }
                }
                let inks = &mut file.report.as_mut().expect("the report").data.inks;
                let copper = (inks.iter_mut())
                    .find(|ink| ink.name == "Copper")
                    .expect("Copper");
                copper.definitions[0].source = info::DefSource::Separation;
                let mut other = copper.definitions[0].clone();
                other.alternate = "DeviceGray".to_string();
                copper.definitions.push(other);
                copper.dropped = Some(vec![[2, 2]]);
                let mut all = copper.clone();
                all.name = "All".to_string();
                all.kind = info::InkKind::All;
                all.definitions.clear();
                all.dropped = None;
                inks.push(all);
            }),
        });
        let mut bench = Bench::new(render, 2);
        bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
        points(&mut bench);
        bench.open(&folder.file("hints.pdf", &hints_pdf()));
        bench.drain(&stub);
        bench
    };
    let first = open(None);
    let listed = (first.session.view(first.window)).map(|view| view.inks().list().len());
    let mut bench = open(listed.and_then(|n| u32::try_from(n).ok()));
    let lines = bench.panel(bench.window, crate::INK_DETAILS);
    // In each block no line twice.
    let mut block: Vec<&String> = Vec::new();
    for line in lines.iter().chain([&"----".to_string()]) {
        if line == "----" {
            block.clear();
        } else {
            assert!(!block.contains(&line), "{line} twice: {lines:#?}");
            block.push(line);
        }
    }
    let copper = facts(&bench, "Copper");
    let differ = (copper.iter())
        .position(|line| line == "! values differ, none applied")
        .unwrap_or_else(|| panic!("{copper:?}"));
    assert_eq!(
        copper[differ - 2..differ],
        ["Solidity: 1 · output intent", "Solidity: 0 · color space"].map(String::from)
    );
    assert!(
        copper.contains(&"Definitions: ! 2 different".to_string()),
        "{copper:?}"
    );
    let dropped = (copper.iter()).position(|line| line == "Dropped on: 2");
    assert!(dropped.is_some_and(|at| at > differ), "{copper:?}");
    let black = facts(&bench, "Black");
    let ignored = (black.iter()).position(|line| line == "not applied to a process ink");
    let solidity = (black.iter()).position(|line| line.starts_with("Solidity: "));
    assert_eq!(
        ignored.zip(solidity).map(|(i, s)| i - s),
        Some(1),
        "right after its solidity: {black:?}"
    );
    let white = facts(&bench, "White");
    assert_eq!(white[1], "Printing method: Offset", "{white:?}");
    // The user's own after it, a name of his own as written.
    keep_methods(&mut bench, &[("Stamp", MethodKind::NotSet, None)]);
    for (method, line) in [
        (
            json!("screen"),
            "Printing method: Screen Printing (changed)",
        ),
        (json!("Stamp"), "Printing method: Stamp (changed)"),
        (json!(null), "Printing method: Not Set (changed)"),
        (json!("offset"), "Printing method: Offset"),
    ] {
        bench.run("ink.method", json!({ "ink": "White", "method": method }));
        let white = facts(&bench, "White");
        assert!(white.iter().any(|fact| fact == line), "{line}: {white:?}");
    }
    // The file's place of White against its head's: told only where they are not one.
    let head = (lines.iter())
        .find_map(|line| line.strip_prefix("# White | "))
        .expect("White's head");
    let count = head.rsplit(' ').next().expect("a count");
    let place = format!("9 of {count}");
    let file = format!("Print order: {place} · output intent");
    assert_eq!(white.contains(&file), head != place, "{head}: {white:?}");
    bench.run("ink.order.move", json!({ "ink": "White", "to": 9 }));
    assert!(
        !facts(&bench, "White").contains(&file),
        "at its file's place"
    );
    bench.run("ink.order.move", json!({ "ink": "White", "to": 1 }));
    let white = facts(&bench, "White");
    assert!(white.contains(&file), "after the move: {file} in {white:?}");
    // All last, a block without a swatch's place.
    let lines = bench.panel(bench.window, crate::INK_DETAILS);
    let heads: Vec<&String> = (lines.iter())
        .filter(|line| line.starts_with("# "))
        .collect();
    assert_eq!(heads.last().map(|head| head.as_str()), Some("# All"));
    let at = lines.iter().position(|line| line == "# All").expect("All");
    assert_eq!(lines[at + 1].trim(), "Kind: all inks");
}

/// each kind mark's tooltip ends with its source; the number of a partial opacity is the
/// source's in Simple and the rule's in Simulation.
#[test]
fn the_value_lines() {
    let folder = Folder::new("17-t-s8");
    let stub = Stub::inks();
    // The marks' sources.
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate: None,
        order: None,
        values: None,
    });
    let mut bench = sourced_bench(render, None, &folder);
    bench.drain(&stub);
    for (mode, partial) in [
        (
            "simulation",
            "~ Semi-opaque, 70 %: covers the inks printed before it by 70 % (from the file)",
        ),
        (
            "simple",
            "~ Opaque: hides the inks printed before it (from the file, 0.7)",
        ),
    ] {
        bench.run("app.overlay", json!({ "mode": mode }));
        let lines = bench.panel(bench.window, crate::INKS);
        for mark in [
            "~ Opaque: hides the inks printed before it (from the file)",
            partial,
            "~ Technical: not printed, drawn over all inks (from the file)",
        ] {
            assert!(
                lines.iter().any(|line| line.trim() == mark),
                "{mode}, {mark}: {lines:#?}"
            );
        }
    }
}

/// Semi-opaque is the sources' alone: a row and `ink.kind` for an ink a source gives
/// 1–99 %, refused for one none does, changing nothing; no row in Simple.
#[test]
fn semi_opaque_is_the_sources_alone() {
    let folder = Folder::new("ink-semi-opaque");
    let (mut bench, _stub) = opacities(1.0, 0.3, &folder);
    let has_row = |bench: &Bench, ink: &str| {
        let inks = bench.view().inks();
        let choices = inks.kind_choices(ink, inks.method(ink).as_ref(), false, false);
        choices.contains(&crate::ShownKind::SemiOpaque)
    };
    let kind = |kind: &str, ink: &str| json!({ "ink": ink, "kind": kind });
    assert!(has_row(&bench, PANTONE));
    for ink in ["White", "Cyan"] {
        assert!(!has_row(&bench, ink), "{ink}");
        let before = bench.view().inks().clone();
        let refused = bench
            .try_run("ink.kind", kind("semi-opaque", ink))
            .unwrap_err();
        assert_eq!(refused.code, "ink.semi.refused", "{ink}");
        assert_eq!(bench.view().inks(), &before, "{ink}");
    }
    bench.run("ink.kind", kind("opaque", PANTONE));
    assert!(bench.view().inks().user_kind(PANTONE).is_some());
    bench.run("ink.kind", kind("semi-opaque", PANTONE));
    assert_eq!(bench.view().inks().user_kind(PANTONE), None);
    bench.run("app.overlay", json!({ "mode": "simple" }));
    for ink in [PANTONE, "White", "Cyan"] {
        assert!(!has_row(&bench, ink), "{ink}");
    }
}

/// A bench whose host gives `White` and [`PANTONE`] these opacities, on page 2, where White is
/// listed with its swatch, the paper.
fn opacities(white: f64, pantone: f64, folder: &Folder) -> (Bench, Arc<Stub>) {
    let stub = Stub::inks();
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate: None,
        order: None,
        values: None,
    });
    let host = ifpdf_view_host::memory::MemoryHost::new();
    host.set_inks(vec![
        defined("White", InkClass::White, Some(white), None),
        defined(PANTONE, InkClass::Spot, Some(pantone), None),
    ]);
    let mut bench = sourced_bench(render, Some(Arc::new(host)), folder);
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    (bench, stub)
}

/// The kind and the opacity `ink` is shown with, and its color.
fn drawn(bench: &Bench, ink: &str) -> (InkKind, u8, Option<[u8; 3]>) {
    let shown = bench.view().shown_inks();
    let ink = shown.inks.iter().find(|one| one.name == ink);
    ink.map(|ink| (ink.kind, ink.opacity, ink.color.map(WideColor::srgb)))
        .expect("a shown ink")
}

/// a source's opacity in both modes and a change by hand over it: no switch of the mode
/// loses or leaves a value, and the measures and the extensions see one reading.
#[test]
fn a_partial_opacity_in_both_modes() {
    use InkKind::{Normal, Opaque};
    let folder = Folder::new("ink-opacity");
    let (mut bench, stub) = opacities(0.7, 0.3, &folder);
    let mode = |bench: &mut Bench, mode: &str| {
        bench.run("app.overlay", json!({ "mode": mode }));
        bench.drain(&stub);
    };
    let kind = |bench: &mut Bench, kind: &str| {
        bench.run("ink.kind", json!({ "ink": PANTONE, "kind": kind }));
    };
    let value = |bench: &Bench, ink: &str| {
        let (kind, opacity, _) = drawn(bench, ink);
        (kind, opacity)
    };
    // The status line counts a change, and the program's end loses it.
    let changed = |bench: &Bench| {
        let lost = bench.session.not_kept();
        let lost = lost
            .iter()
            .any(|line| english(bench, line).contains("kind"));
        (status(bench).contains("ink kinds changed"), lost)
    };
    let outside = |bench: &Bench| {
        let lit = crate::session::barcodes::Lit::of(bench.view());
        let told = crate::guest::told_inks(&bench.session, bench.window);
        (lit, told.expect("a document"))
    };

    // As the sources give them, there and back.
    let read = |bench: &Bench| [PANTONE, "White"].map(|ink| value(bench, ink));
    let ours = [(Opaque, 77), (Opaque, 179)];
    assert_eq!(read(&bench), ours, "0.3 and 0.7 of 255");
    let seen = outside(&bench);
    mode(&mut bench, "simple");
    assert_eq!(read(&bench), [(Normal, 0), (Opaque, 255)]);
    assert!(outside(&bench) == seen, "one reading for the measures");
    mode(&mut bench, "simulation");
    assert_eq!(read(&bench), ours);
    assert_eq!(changed(&bench), (false, false));

    // Opaque by hand where 30 % reads as Normal is 100 %, a change though both are Opaque.
    mode(&mut bench, "simple");
    kind(&mut bench, "opaque");
    assert_eq!(value(&bench, PANTONE), (Opaque, 255));
    assert_eq!(changed(&bench), (true, true));
    mode(&mut bench, "simulation");
    assert_eq!(value(&bench, PANTONE), (Opaque, 255));
    assert_eq!(changed(&bench), (true, true));
    kind(&mut bench, "semi-opaque");
    assert_eq!(value(&bench, PANTONE), (Opaque, 77), "the host's again");
    assert_eq!(changed(&bench), (false, false));

    // Normal by hand reads in Simple as the source does, and is kept.
    kind(&mut bench, "normal");
    assert_eq!(changed(&bench), (true, true));
    mode(&mut bench, "simple");
    assert_eq!(changed(&bench), (false, true));
    mode(&mut bench, "simulation");
    assert_eq!(value(&bench, PANTONE), (Normal, 0));
    kind(&mut bench, "semi-opaque");
    assert_eq!(value(&bench, PANTONE), (Opaque, 77));

    // An ink without a method: Simple reads both as Normal, and a turned page drops nothing.
    let (mut bench, stub) = opacities(0.3, 0.3, &folder);
    bench.run("ink.kind", json!({ "ink": "White", "kind": "normal" }));
    bench.run("app.overlay", json!({ "mode": "simple" }));
    for turn in ["view.page.previous", "view.page.next"] {
        bench.run(turn, json!({}));
        bench.drain(&stub);
    }
    bench.run("app.overlay", json!({ "mode": "simulation" }));
    bench.drain(&stub);
    assert_eq!(value(&bench, "White"), (Normal, 0), "the choice is kept");

    // The shade that shows a white on white paper grows with the opacity.
    for (opacity, color) in [(0.01, 255), (0.6, 242), (1.0, 232)] {
        let (bench, _stub) = opacities(opacity, 0.3, &folder);
        assert_eq!(drawn(&bench, "White").2, Some([color; 3]), "{opacity}");
    }
}

/// an opacity of the user's own in both modes: the pair is kept through a switch,
/// the status line goes by what the mode shows, and one equal to the source's is not kept.
#[test]
fn an_own_opacity_in_both_modes() {
    use crate::ShownKind::{Opaque, SemiOpaque};
    let folder = Folder::new("ink-own-opacity");
    let (mut bench, stub) = opacities(1.0, 0.3, &folder);
    let mode = |bench: &mut Bench, mode: &str| {
        bench.run("app.overlay", json!({ "mode": mode }));
        bench.drain(&stub);
    };
    let set = |bench: &mut Bench, ink: &str, percent: u8| {
        let mut inks = bench.session.take_inks(bench.window).expect("a document");
        inks.set_opacity(ink, Some(percent));
        bench.session.put_inks(bench.window, inks, true);
        bench.drain(&stub);
    };
    let shown = |bench: &Bench, ink: &str| {
        let inks = bench.view().inks();
        (inks.shown_kind(ink), inks.opacity(ink))
    };
    // What the status line says is changed: the kinds, the opacity.
    let said = |bench: &Bench| {
        let status = status(bench);
        [", ink kinds changed", ", ink opacity changed"].map(|words| status.contains(words))
    };

    set(&mut bench, PANTONE, 60);
    assert_eq!(shown(&bench, PANTONE), (SemiOpaque, 60));
    assert_eq!(said(&bench), [false, true]);
    mode(&mut bench, "simple");
    assert_eq!(shown(&bench, PANTONE), (Opaque, 100));
    assert_eq!(said(&bench), [true, false]);
    mode(&mut bench, "simulation");
    assert_eq!(shown(&bench, PANTONE), (SemiOpaque, 60), "kept");

    let semi = json!({ "ink": PANTONE, "kind": "semi-opaque" });
    bench.run("ink.kind", semi);
    assert_eq!(shown(&bench, PANTONE), (SemiOpaque, 30));
    assert_eq!(bench.view().inks().user_kind(PANTONE), None);
    set(&mut bench, PANTONE, 30);
    assert_eq!(bench.view().inks().user_kind(PANTONE), None, "the source's");
    assert_eq!(said(&bench), [false, false]);

    set(&mut bench, "Cyan", 60);
    assert_eq!(said(&bench), [true, false], "over no source");
    bench.run("ink.kind", json!({ "ink": "Cyan", "kind": "normal" }));
    assert_eq!(said(&bench), [false, false]);
    set(&mut bench, "White", 60);
    assert_eq!(said(&bench), [true, false], "over a source's 100 %");
}

/// the mode of the application: both open windows compose again with no plate call, it
/// is Simulation where nothing is stored, and the choice outlives a restart.
#[test]
fn the_mode_reaches_every_window() {
    let folder = Folder::new("ink-opacity-mode");
    let (mut bench, stub) = opacities(0.7, 0.3, &folder);
    let first = bench.window;
    let second = bench.session.open_window();
    super::open_in(
        &mut bench,
        &stub,
        second,
        &folder.file("second.pdf", &inks_pdf()),
    );
    let overlays =
        |bench: &Bench| [first, second].map(|window| bench.session.shown_inks(window).overlay);
    assert_eq!(overlays(&bench), [Overlay::Simulation; 2], "nothing stored");
    let plates = stub.calls();
    bench.run("app.overlay", json!({ "mode": "simple" }));
    // One poll starts both, and the next one may already find a job of them ended.
    bench.session.poll(&bench.jobs);
    for window in [first, second] {
        assert!(composing(&bench, window), "{window:?}");
    }
    bench.drain(&stub);
    assert_eq!(overlays(&bench), [Overlay::Simple; 2]);
    assert_eq!(stub.calls(), plates, "no plates");

    let stored = bench.session.take_arrangement_change().expect("a change");
    let read = crate::Arrangement::from_json(&stored.to_json()).unwrap();
    let mut next = Bench::new(stub.clone(), 1);
    next.session.set_start_arrangement(read);
    let window = next.session.open_window();
    for window in [next.window, window] {
        assert_eq!(next.session.shown_inks(window).overlay, Overlay::Simple);
    }
}

/// "Process Inks in the List", on and off again, in two windows of Red and White, White
/// Opaque: in the first White is moved directly under Black while the setting is on, in the second
/// the file's order puts White first. The list has the file's two inks alone, or with the process
/// inks at the head of the plate order, dimmed, the file's order and the move laid over them; the
/// picture stays, its order too, and no plates are asked. What was chosen for a process ink goes
/// from the picture with its row and comes back with it.
#[test]
fn the_process_inks_always_listed() {
    let folder = Folder::new("inks-always-listed");
    let stub = Stub::inks();
    let of = |name: &str, intent: &str| {
        let spot = ifpdf_view_document::testing::separation;
        let spaces = format!(
            "/R {} /W {}",
            spot("Red", [0.0, 1.0, 1.0, 0.0]),
            spot("White", [0.0; 4])
        );
        let bytes = ifpdf_view_document::testing::page_pdf(
            intent,
            &format!("/Resources << /ColorSpace << {spaces} >> >>"),
            "/R cs 1 scn 0 0 50 50 re f /W cs 1 scn 50 50 50 50 re f",
            &[],
        );
        folder.file(name, &bytes)
    };
    let mut bench = Bench::new(stub.clone(), 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&of("moved.pdf", ""));
    bench.drain(&stub);
    let windows = [bench.window, bench.session.open_window()];
    let ordered = "/OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier \
                   (Custom) /MixingHints << /PrintingOrder [/White /Cyan /Magenta /Yellow /Black \
                   /Red] >> >>]";
    super::open_in(&mut bench, &stub, windows[1], &of("ordered.pdf", ordered));
    bench.session.settle(&bench.jobs);
    for window in windows {
        let opaque = json!({ "ink": "White", "kind": "opaque" });
        bench.run_in(window, "ink.kind", opaque);
    }
    bench.run("app.process", json!({ "on": true }));
    // The list's own number: directly after Black.
    bench.run("ink.order.move", json!({ "ink": "White", "to": 5 }));
    bench.session.settle(&bench.jobs);

    // The stub's page has plates of two more spot inks, after all of the file's.
    let listed = |bench: &Bench| {
        windows.map(|window| {
            let view = bench.session.view(window).expect("the window");
            let list = view.inks().list().iter().map(|ink| {
                let dimmed = if ink.on_page { "" } else { " -" };
                format!("{}{dimmed}", ink.name)
            });
            let ours: Vec<String> = list
                .filter(|name| ![PANTONE, "Die cut"].contains(&name.as_str()))
                .collect();
            ours.join(", ")
        })
    };
    let drawn = |bench: &Bench| windows.map(|window| bench.session.shown_inks(window));
    let on = [
        "Cyan -, Magenta -, Yellow -, Black -, White, Red",
        "White, Cyan -, Magenta -, Yellow -, Black -, Red",
    ];
    assert_eq!(listed(&bench), on);
    let (before, plates) = (drawn(&bench), stub.calls());
    for (process, expected) in [
        (false, ["White, Red"; 2]),
        (true, on),
        (false, ["White, Red"; 2]),
    ] {
        bench.run("app.process", json!({ "on": process }));
        bench.drain(&stub);
        assert_eq!(listed(&bench), expected, "{process}");
        assert_eq!(drawn(&bench), before, "{process}: the picture");
    }

    bench.run("app.process", json!({ "on": true }));
    bench.run("ink.visible", json!({ "ink": "Magenta", "on": false }));
    let color = json!({ "ink": "Cyan", "r": 200, "g": 100, "b": 0 });
    bench.run("ink.color.rgb", color);
    bench.run("ink.kind", json!({ "ink": "Cyan", "kind": "opaque" }));
    bench.drain(&stub);
    let chosen = drawn(&bench);
    let composed = bench.view().composite_generation;
    bench.run("app.process", json!({ "on": false }));
    assert_eq!(drawn(&bench), before, "as the file gives them");
    assert!(
        bench.view().composite_generation > composed,
        "composed again"
    );
    bench.run("app.process", json!({ "on": true }));
    assert_eq!(drawn(&bench), chosen, "the choices hold again");
    bench.drain(&stub);
    assert_eq!(stub.calls(), plates, "no plates");
}

/// The engine, its calls for plates and for composites counted.
#[derive(Default)]
struct Counted {
    plates: AtomicUsize,
    composites: AtomicUsize,
}

impl Counted {
    fn calls(&self) -> [usize; 2] {
        [&self.plates, &self.composites].map(|calls| calls.load(Ordering::SeqCst))
    }
}

impl Render for Counted {
    fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        self.plates.fetch_add(1, Ordering::SeqCst);
        EngineRender.plates(d, r)
    }

    fn composite(
        &self,
        d: &Document,
        t: &Tile,
        s: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.composites.fetch_add(1, Ordering::SeqCst);
        EngineRender.composite(d, t, s)
    }

    fn tints(&self, d: &Document, e: [u16; 4]) -> Result<OwnColor, DrawError> {
        EngineRender.tints(d, e)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        EngineRender.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        EngineRender.to_lab(color)
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        EngineRender.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        EngineRender.raster(d, page, ppi)
    }
}

/// A page of 200 × 200 pt, unsmoothed: a build of three inks on its left half, `over` it, all
/// overprinted, with the color spaces `W`, a White without an equivalent, and `S`, [`PANTONE`]; the
/// host gives one of them its opacity.
fn over_a_build(
    folder: &Folder,
    over: &str,
    (ink, class, opacity): (&str, InkClass, f64),
) -> (Bench, Arc<Counted>) {
    let space = |name: &str, solid: &str| {
        format!(
            "[/Separation /{name} /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] \
             /C1 [{solid}] /N 1 >>]"
        )
    };
    let resources = format!(
        "<< /ExtGState << /O << /OP true /op true /OPM 1 >> >> /ColorSpace << /W {} /S {} >> >>",
        space("White", "0 0 0 0"),
        space("PANTONE#20485#20C", "0 0.95 1 0")
    );
    let content = format!("/O gs 0.6 0.4 0.2 0 k 0 0 100 200 re f {over}");
    let pdf = pages_pdf(200.0, 200.0, &[(resources, content.into_bytes())]);
    let render = Arc::new(Counted::default());
    let mut bench = Bench::new(render.clone(), 2);
    bench.session.set_area(bench.window, 400.0, 400.0, 1.0);
    let host = ifpdf_view_host::memory::MemoryHost::new();
    host.set_inks(vec![defined(ink, class, Some(opacity), None)]);
    bench.session.set_resources(Arc::new(host));
    bench.run("view.smoothing.set", json!({ "mode": "off" }));
    points(&mut bench);
    bench.open(&folder.file("build.pdf", &pdf));
    settle(&mut bench);
    (bench, render)
}

/// colors tried over the levels of a White of 60 %, on a page of 200 × 200 pt with a
/// build of three inks on its left half and a White over its middle, solid above and a tint below,
/// all overprinted; unsmoothed, so that no pixel is an edge's. The trial's picture is the one OK
/// gives, and a move composes nothing.
#[test]
fn a_trial_over_levels() {
    let folder = Folder::new("ink-opacity-trial");
    let white = "/W cs 1 scn 50 100 100 60 re f 0.5 scn 50 40 100 60 re f";
    let (mut bench, render) = over_a_build(&folder, white, ("White", InkClass::White, 0.6));
    let w = bench.window;
    assert_eq!(
        drawn(&bench, "White"),
        (InkKind::Opaque, 153, Some([242; 3]))
    );

    let color = |ink: &str, [r, g, b]: [u8; 3]| json!({ "ink": ink, "r": r, "g": g, "b": b });
    let shown = |bench: &Bench| Arc::clone(bench.view().shown().expect("an image"));
    let to = |bench: &mut Bench, rgb: [u8; 3]| {
        bench.session.trial_color(w, DisplayColor::Rgb(rgb));
        settle(bench);
        shown(bench)
    };
    // Ends the trial as OK does; the picture is the one tried.
    let ok = |bench: &mut Bench, tried: &ViewImage, id: &str, settings| {
        bench.run(id, settings);
        bench.session.trial_end(w);
        settle(bench);
        assert!(shown(bench).rgba == tried.rgba, "{id}: what OK gives");
    };
    // The White alone on paper, right of the build.
    let alone = |image: &ViewImage| {
        let [x, y] = [250, 140].map(|at| at * image.region.width as usize / 400);
        let at = (y * image.region.width as usize + x) * 4;
        [0, 1, 2].map(|channel| image.rgba[at + channel])
    };

    // (a) The White, recolored already: another color, there and back, then Reset's own.
    bench.run("ink.color.rgb", color("White", [250, 200, 80]));
    settle(&mut bench);
    bench.session.trial_start(w, "White");
    settle(&mut bench);
    let stand = render.calls();
    let green = to(&mut bench, [0, 160, 90]);
    let other = to(&mut bench, [90, 0, 160]);
    assert!(green.rgba != other.rgba);
    assert_eq!(render.calls(), stand, "a move composes nothing");
    let own = bench
        .view()
        .inks()
        .shade_shown("White", Overlay::Simulation);
    assert_eq!(own, Some([232; 3]), "the color Reset puts in the fields");
    let own = own.expect("a shade");
    let reset = to(&mut bench, own);
    assert_eq!(alone(&reset), [242; 3], "the shade of 60 %");
    assert!(to(&mut bench, [0, 160, 90]).rgba == green.rgba);
    assert!(to(&mut bench, own).rgba == reset.rgba);
    assert_eq!(render.calls(), stand, "its own color is a move too");
    let green = to(&mut bench, [0, 160, 90]);
    ok(
        &mut bench,
        &green,
        "ink.color.rgb",
        color("White", [0, 160, 90]),
    );
    bench.session.trial_start(w, "White");
    let reset = to(&mut bench, own);
    ok(
        &mut bench,
        &reset,
        "ink.color.reset",
        json!({ "ink": "White" }),
    );

    // (b) Cyan under the White, recolored, on brown board.
    bench.run("ink.color.rgb", color("White", [250, 200, 80]));
    bench.run(
        "substrate.color.rgb",
        json!({ "r": 181, "g": 137, "b": 94 }),
    );
    settle(&mut bench);
    bench.session.trial_start(w, "Cyan");
    settle(&mut bench);
    let stand = render.calls();
    let tried = to(&mut bench, [0, 160, 90]);
    assert_eq!(render.calls(), stand, "a move composes nothing");
    ok(
        &mut bench,
        &tried,
        "ink.color.rgb",
        color("Cyan", [0, 160, 90]),
    );

    // (c) On a tinted clear film from the back: the film's tint lies over the mix.
    bench.run("substrate.kind", json!({ "kind": "clear" }));
    bench.run(
        "substrate.color.rgb",
        json!({ "r": 200, "g": 230, "b": 255 }),
    );
    bench.run("view.back", json!({}));
    settle(&mut bench);
    bench.session.trial_start(w, "Cyan");
    settle(&mut bench);
    let tried = to(&mut bench, [90, 0, 160]);
    ok(
        &mut bench,
        &tried,
        "ink.color.rgb",
        color("Cyan", [90, 0, 160]),
    );
}

/// a number tried ends in the picture OK gives, byte for byte, from three starts: a
/// solid White of 100 %, whose tiles have no levels until then; one that is Normal by hand; and a
/// spot ink with neither a display color nor a shade, which stands in the engine's sum but while
/// a color is tried.
#[test]
fn a_number_tried_is_what_ok_gives() {
    let folder = Folder::new("ink-own-opacity-trial");
    let shown = |bench: &Bench| Arc::clone(bench.view().shown().expect("an image"));
    let color = |bench: &mut Bench, rgb: [u8; 3]| {
        bench
            .session
            .trial_color(bench.window, DisplayColor::Rgb(rgb));
        settle(bench);
        shown(bench)
    };
    let number = |bench: &mut Bench, percent: u8| {
        bench
            .session
            .trial_value(bench.window, semi_opaque(percent));
        settle(bench);
        shown(bench)
    };
    let set = |bench: &mut Bench, ink: &str, percent: u8| {
        let mut inks = bench.session.take_inks(bench.window).expect("a document");
        inks.set_opacity(ink, Some(percent));
        bench.session.put_inks(bench.window, inks, true);
    };
    let ok = |bench: &mut Bench, ink: &str, percent: u8, tried: &ViewImage| {
        set(bench, ink, percent);
        bench.run("ink.color.reset", json!({ "ink": ink }));
        bench.session.trial_end(bench.window);
        settle(bench);
        assert!(shown(bench).rgba == tried.rgba, "{ink}: what OK gives");
    };
    let solid = |space: &str| format!("/{space} cs 1 scn 50 40 100 120 re f");

    // The White of 100 %, recolored.
    let white = ("White", InkClass::White, 1.0);
    let (mut bench, render) = over_a_build(&folder, &solid("W"), white);
    let recolored = json!({ "ink": "White", "r": 250, "g": 200, "b": 80 });
    bench.run("ink.color.rgb", recolored);
    settle(&mut bench);
    let full = shown(&bench);
    bench.session.trial_start(bench.window, "White");
    settle(&mut bench);
    let sixty = number(&mut bench, 60);
    assert!(sixty.rgba != full.rgba);
    let stand = render.calls();
    let other = color(&mut bench, [0, 160, 90]);
    let own = bench.view().inks().own_color("White").0.expect("a shade");
    let reset = color(&mut bench, own);
    assert!(sixty.rgba != other.rgba && other.rgba != reset.rgba);
    let forty = number(&mut bench, 40);
    assert!(forty.rgba != reset.rgba);
    assert_eq!(render.calls(), stand, "a move composes nothing");
    ok(&mut bench, "White", 40, &forty);
    // The number in force shows the picture in force.
    let now = shown(&bench);
    bench.session.trial_start(bench.window, "White");
    let tried = number(&mut bench, 40);
    assert!(Arc::ptr_eq(&now, &tried), "the composites in force");

    // The White of 100 %, Normal by hand.
    let (mut bench, _) = over_a_build(&folder, &solid("W"), white);
    bench.run("ink.kind", json!({ "ink": "White", "kind": "normal" }));
    settle(&mut bench);
    bench.session.trial_start(bench.window, "White");
    settle(&mut bench);
    let sixty = number(&mut bench, 60);
    ok(&mut bench, "White", 60, &sixty);

    // The spot ink.
    let spot = (PANTONE, InkClass::Spot, 1.0);
    let (mut bench, render) = over_a_build(&folder, &solid("S"), spot);
    assert_eq!(drawn(&bench, PANTONE), (InkKind::Opaque, 255, None));
    bench.session.trial_start(bench.window, PANTONE);
    settle(&mut bench);
    let sixty = number(&mut bench, 60);
    let stand = render.calls();
    let other = color(&mut bench, [0, 160, 90]);
    assert!(sixty.rgba != other.rgba);
    let own = bench.view().inks().own_color(PANTONE).0.expect("a swatch");
    assert!(color(&mut bench, own).rgba == sixty.rgba, "back over owns");
    let forty = number(&mut bench, 40);
    assert!(forty.rgba != sixty.rgba);
    assert_eq!(render.calls(), stand, "a move composes nothing");
    ok(&mut bench, PANTONE, 40, &forty);
}

/// Ink Details, a block an ink.
///
///
#[test]
fn the_ink_details() {
    use ifpdf_view_document::testing::screens_pdf;
    let folder = Folder::new("166-t-d1");
    let stub = Stub::inks();
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    points(&mut bench);
    bench.open(&folder.file("screens.pdf", &screens_pdf()));
    bench.drain(&stub);
    let lines = bench.panel(bench.window, crate::INK_DETAILS);
    assert_eq!(lines[0], "Page 1 of 2", "{lines:#?}");
    let screening = |lines: &[String]| -> Vec<String> {
        (lines.iter())
            .filter(|line| {

                ![
                    "Kind: ",
                    "Printing method: ",
                    "Color: ",
                    "Alternate: ",
                    "Solidity: ",
                    "Ink list: ",
                    "Print order: ",
                    "Pages: ",
                ]
                .iter()
                .any(|n| line.starts_with(n))
            })
            .cloned()
            .collect()
    };
    let table = |rows: &[&str]| -> Vec<String> {
        let mut table = vec!["Angle | Ruling | Dot shape".to_string()];
        table.extend(rows.iter().map(|row| format!("-- {row}")));
        table
    };
    let three = |angle: &str, ruling: &str, dot: Option<&str>| -> Vec<String> {
        let mut lines = vec![format!("Angle: {angle}"), format!("Ruling: {ruling}")];
        lines.extend(dot.map(|dot| format!("Dot shape: {dot}")));
        lines
    };
    let one = |word: &str| vec![format!("Screening: {word}")];
    let page1 = [
        (
            "Cyan",
            table(&[
                "15° | 120 lpi | XR1",
                "22.5° | 120 lpi | XR1",
                "other objects: not set",
            ]),
        ),
        ("Green", three("45°", "150 lpi", Some("C"))),
        ("Gold", one("threshold screen")),
        ("Silver", three("7.5°", "133.3 lpi", Some("Round"))),
        ("Tin", three("45°", "120 lpi", None)),
        ("Lead", three("0°", "100 lpi", Some("own dot function"))),
        ("Copper", one("not read")),
        ("Zinc", one("threshold screen")),
    ];
    for (ink, expected) in &page1 {
        assert_eq!(&screening(&facts(&bench, ink)), expected, "{ink}");
    }
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    let lines = bench.panel(bench.window, crate::INK_DETAILS);
    assert_eq!(lines[0], "Page 2 of 2");
    for (ink, _) in &page1 {
        assert_eq!(
            screening(&facts(&bench, ink)),
            Vec::<String>::new(),
            "{ink}: only the default"
        );
    }


    let gate = Arc::new(Latch::default());
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate: Some(gate.clone()),
        order: None,
        values: None,
    });
    let mut bench = sourced_bench(render, None, &folder);
    let w = bench.window;
    stub.open_all();
    bench.poll_until(|s| {
        s.view(w)
            .is_some_and(|v| v.inks().find("Die cut").is_some())
    });
    assert!(!ready(&bench.session, w));
    assert_eq!(
        facts(&bench, "Die cut"),
        ["Kind: Normal", "Color: from the file"]
    );
    gate.open();
    bench.poll_until(|s| ready(s, w));
    bench.drain(&stub);
    let die = facts(&bench, "Die cut");
    assert_eq!(die[0], "Kind: Technical", "{die:?}");
    assert!(
        die.last().is_some_and(|line| line.starts_with("Pages: ")),
        "{die:?}"
    );
    assert_eq!(
        screening(&facts(&bench, "Cyan")),
        Vec::<String>::new(),
        "page 1"
    );
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    assert_eq!(
        screening(&facts(&bench, "Cyan")),
        table(&["15° | 120 lpi | XR1", "other objects: not set"])
    );
    assert_eq!(
        screening(&facts(&bench, "Black")),
        table(&["45° | 120 lpi | XR1", "other objects: not set"])
    );
    assert_eq!(
        screening(&facts(&bench, "White")),
        three("45°", "150 lpi", Some("C"))
    );
    assert_eq!(screening(&facts(&bench, "Magenta")), Vec::<String>::new());

    // The user's changes, each read at once.
    bench.run(
        "ink.color.rgb",
        json!({ "ink": PANTONE, "r": 0, "g": 0, "b": 0 }),
    );
    let color = facts(&bench, PANTONE)
        .into_iter()
        .find(|line| line.starts_with("Color: "));
    assert_eq!(color.as_deref(), Some("Color: changed"));
    bench.run("ink.kind", json!({ "ink": "Magenta", "kind": "varnish" }));
    assert_eq!(facts(&bench, "Magenta")[0], "Kind: Varnish");
    let count = order(&bench).len();
    bench.run("ink.order.move", json!({ "ink": "Cyan", "to": count }));
    let lines = bench.panel(w, crate::INK_DETAILS);
    let heads: Vec<&String> = lines.iter().filter(|line| line.starts_with("# ")).collect();
    assert_eq!(
        heads.last().map(|line| line.as_str()),
        Some(format!("# Cyan | {count} of {count}").as_str()),
        "{lines:#?}"
    );
}

/// A file's values of one ink: the kind its mixing hints give (`said`), or the standard's default
/// for an ink they leave out, and the method the file names.
fn file_ink(kind: Applied<(FileKind, u8)>, said: bool, method: Option<&str>) -> FileInk {
    let from = if said {
        HintFrom::Ink
    } else {
        HintFrom::Unspecified
    };
    let solidity = Reading::Solidity {
        value: 0.0,
        from,
        origin: Origin::Intent,
    };
    FileInk {
        kind,
        readings: vec![solidity],
        method: method.map(str::to_string),
    }
}

/// Puts methods into the settings: each its name, its kind and its percent.
fn keep_methods(bench: &mut Bench, methods: &[(&str, MethodKind, Option<u8>)]) {
    let kept = |&(name, kind, percent): &(&str, _, _)| KeptMethod {
        name: name.to_string(),
        kind,
        percent,
    };
    let kept: Vec<KeptMethod> = methods.iter().map(kept).collect();
    (bench.session).set_application(|arrangement| arrangement.methods = kept.clone());
}

/// A drawer whose file says `file` of `ink`, its information held by `gate`, over the stub given.
fn saying(ink: &str, file: FileInk, gate: Option<Arc<Latch>>) -> (Arc<Sourced>, Arc<Stub>) {
    let stub = Stub::inks();
    let mut values = FileValues::default();
    values.inks.insert(ink.to_string(), file);
    let render = Arc::new(Sourced {
        stub: stub.clone(),
        gate,
        order: None,
        values: Some(values),
    });
    (render, stub)
}

/// A bench for [`open_methods`], whose file says `file` of [`PANTONE`]: View without its own
/// Custom Ink Opacity, in whose place [`Opener`] comes.
fn opener_bench(file: FileInk, folder: &Folder) -> (Bench, Arc<Stub>) {
    method_bench_without(&["view.opacity"], PANTONE, file, None, None, folder)
}

/// A bench whose file says `file` of `ink` and whose host defines `host`, its information held
/// by `gate`; the library's screen printing is Opaque and its flexo Normal.
fn method_bench(
    ink: &str,
    file: FileInk,
    host: Option<InkDefinition>,
    gate: Option<Arc<Latch>>,
    folder: &Folder,
) -> (Bench, Arc<Stub>) {
    method_bench_without(&[], ink, file, host, gate, folder)
}

/// [`method_bench`] with the built-in extensions `left` out.
fn method_bench_without(
    left: &'static [&'static str],
    ink: &str,
    file: FileInk,
    host: Option<InkDefinition>,
    gate: Option<Arc<Latch>>,
    folder: &Folder,
) -> (Bench, Arc<Stub>) {
    let (render, stub) = saying(ink, file, gate);
    let answering = TestHost {
        gate: Arc::new(Latch::default()),
        inks: Some(host.into_iter().collect()),
    };
    answering.gate.open();
    let bench = Bench::without(left, render, 3);
    let mut bench = sourced(bench, Some(Arc::new(answering)), None, folder);
    let kept = [
        ("screen", MethodKind::Opaque),
        ("flexo", MethodKind::Normal),
    ];
    keep_methods(&mut bench, &kept.map(|(name, kind)| (name, kind, None)));
    (bench, stub)
}

fn method_id(bench: &Bench, ink: &str) -> Option<String> {
    let method = bench.view().inks().method(ink)?;
    Some(method.id().to_string())
}

/// The kind of `ink`, its source, its method and the method's source.
fn said(
    bench: &Bench,
    ink: &str,
) -> (
    InkKind,
    crate::ValueSource,
    Option<String>,
    crate::ValueSource,
) {
    let inks = bench.view().inks();
    (
        inks.kind(ink),
        inks.source_of_kind(ink),
        method_id(bench, ink),
        inks.source_of_method(ink),
    )
}


struct Wins {
    case: &'static str,
    ink: &'static str,
    file: FileInk,
    host: Option<InkDefinition>,
    chosen: &'static [Option<&'static str>],
    kind: (InkKind, crate::ValueSource),
    method: (Option<&'static str>, crate::ValueSource),
}

/// which of the user's choice, the host, the file and the two methods gives an ink
/// its kind, and where the method comes from.
#[test]
fn what_wins_for_an_inks_kind() {
    use crate::ValueSource::{Changed, Default as Plain, File, FileDiffers, Host, Method};
    use InkKind::{Normal, Opaque, Technical, Varnish};
    let screen = Some("ScreenPrinting");
    let inkjet = Some("InkJet");
    let absent = |method| file_ink(Applied::Absent, false, method);
    let zero = |method| file_ink(Applied::Applied((FileKind::Normal, 0)), true, method);
    let left_out = |method| file_ink(Applied::Applied((FileKind::Normal, 0)), false, method);
    let differ = |method| file_ink(Applied::Differ, true, method);
    let opaque = file_ink(Applied::Applied((FileKind::Opaque, 255)), true, None);
    let mut technical = file_ink(Applied::Applied((FileKind::Technical, 255)), true, None);
    technical.readings = vec![Reading::InkList {
        attribute: "technical".to_string(),
    }];
    let clear = defined("White", InkClass::Spot, Some(0.0), None);
    let varnish = defined("White", InkClass::Varnish, None, None);
    let row = |case, file, host, chosen, kind, method| Wins {
        case,
        ink: "White",
        file,
        host,
        chosen,
        kind,
        method,
    };
    let by_file = (Some("screen"), File);
    let picked = (Some("screen"), Changed);
    let unset = (Some("inkjet"), Changed);
    let cases = vec![
        row(
            "the file silent",
            absent(screen),
            None,
            &[][..],
            (Opaque, Method),
            by_file,
        ),
        row(
            "the file's solidity 0",
            zero(screen),
            None,
            &[],
            (Normal, File),
            by_file,
        ),
        row(
            "the host's opacity 0",
            absent(screen),
            Some(clear.clone()),
            &[],
            (Normal, Host),
            by_file,
        ),
        row(
            "chosen over the file",
            zero(None),
            None,
            &[Some("screen")],
            (Opaque, Method),
            picked,
        ),
        row(
            "chosen over the host",
            absent(None),
            Some(clear.clone()),
            &[Some("screen")],
            (Opaque, Method),
            picked,
        ),
        row(
            "Not Set after it, the file's",
            zero(None),
            None,
            &[Some("screen"), Some("inkjet")],
            (Normal, File),
            unset,
        ),
        row(
            "Not Set after it, the host's",
            absent(None),
            Some(clear),
            &[Some("screen"), Some("inkjet")],
            (Normal, Host),
            unset,
        ),
        row(
            "flexo over the file's Opaque",
            opaque,
            None,
            &[Some("flexo")],
            (Normal, Method),
            (Some("flexo"), Changed),
        ),
        row(
            "over technical",
            technical,
            None,
            &[Some("screen")],
            (Technical, File),
            picked,
        ),
        row(
            "over the host's varnish",
            absent(None),
            Some(varnish),
            &[Some("screen")],
            (Varnish, Host),
            picked,
        ),
        row(
            "left out of the hints",
            left_out(screen),
            None,
            &[],
            (Opaque, Method),
            by_file,
        ),
        row(
            "left out, by a method Not Set",
            left_out(inkjet),
            None,
            &[],
            (Normal, File),
            (Some("inkjet"), File),
        ),
        row(
            "values differ",
            differ(screen),
            None,
            &[],
            (Opaque, Method),
            by_file,
        ),
        row(
            "values differ, Not Set",
            differ(inkjet),
            None,
            &[],
            (Normal, FileDiffers),
            (Some("inkjet"), File),
        ),
        Wins {
            ink: "Cyan",
            ..row(
                "a process ink",
                absent(screen),
                None,
                &[],
                (Normal, Plain),
                by_file,
            )
        },
        row(
            "the user's Not Set over the file's",
            absent(screen),
            None,
            &[None],
            (Normal, Plain),
            (None, Changed),
        ),
        row(
            "the file's own again",
            absent(screen),
            None,
            &[None, Some("screen")],
            (Opaque, Method),
            by_file,
        ),
    ];
    let folder = Folder::new("17-t-m3");
    for case in cases {
        let (mut bench, stub) = method_bench(case.ink, case.file, case.host, None, &folder);
        bench.drain(&stub);
        for method in case.chosen {
            bench.run("ink.method", json!({ "ink": case.ink, "method": method }));
        }
        let (kind, source) = case.kind;
        let method = case.method.0.map(str::to_string);
        assert_eq!(
            said(&bench, case.ink),
            (kind, source, method, case.method.1),
            "{}",
            case.case
        );
        if source == Method {
            let opacity = if kind == Opaque { 255 } else { 0 };
            assert_eq!(bench.view().inks().source_opacity(case.ink), Some(opacity));
        }
        if case.case == "flexo over the file's Opaque" {
            assert!(status(&bench).ends_with(", ink kinds by the printing method"));
        }
    }

    // A choice made while the file is being read: the file's own goes as no change at its
    // arrival, and Not Set takes another one back.
    for chosen in [&[Some("screen")][..], &[Some("flexo"), None]] {
        let gate = Arc::new(Latch::default());
        let file = absent(screen);
        let (mut bench, stub) = method_bench("White", file, None, Some(gate.clone()), &folder);
        let w = bench.window;
        bench.run("view.page.next", json!({}));
        bench.poll_until(|s| {
            stub.open_all();
            s.view(w).is_some_and(|v| v.inks().find("White").is_some())
        });
        for method in chosen {
            bench.run("ink.method", json!({ "ink": "White", "method": method }));
        }
        gate.open();
        bench.drain(&stub);
        let method = Some("screen".to_string());
        assert_eq!(said(&bench, "White"), (Opaque, Method, method, File));
    }

    // A new opening drops the choice; the library stays.
    let (mut bench, stub) = method_bench("White", absent(screen), None, None, &folder);
    bench.drain(&stub);
    bench.run("ink.method", json!({ "ink": "White", "method": "flexo" }));
    bench.open(&folder.file("again.pdf", &inks_pdf()));
    bench.drain(&stub);
    let method = Some("screen".to_string());
    assert_eq!(said(&bench, "White"), (Opaque, Method, method, File));
}

/// Whether the command starts a composite job and no plates job in `window`.
fn composes(bench: &mut Bench, window: crate::WindowId) -> bool {
    bench.session.poll(&bench.jobs);
    composing(bench, window)
}

/// Whether the last poll left a composite job and no plates job in `window`.
fn composing(bench: &Bench, window: crate::WindowId) -> bool {
    assert!(bench.session.stops(window, Kind::Plates).is_empty());
    !bench.session.stops(window, Kind::Composite).is_empty()
}

/// a change of the library reaches the inks by the method in every window, composes
/// again where the inks shown differ and nowhere else, and never loses a kind set by hand.
#[test]
fn a_change_of_the_library() {
    use crate::ValueSource::{Changed, Default as Plain, Method};
    use InkKind::{Normal, Opaque};
    let folder = Folder::new("17-t-m4");
    let file = file_ink(Applied::Absent, false, Some("Flexography"));
    let (mut bench, stub) = opener_bench(file, &folder);
    open_methods(&mut bench);
    bench.run(
        "app.method.kind",
        json!({ "method": "flexo", "kind": "not-set" }),
    );
    bench.drain(&stub);
    let first = bench.window;
    let front = bench.session.open_window();
    bench.window = front;
    bench.session.set_area(front, 800.0, 600.0, 1.0);
    bench.open(&folder.file("front.pdf", &inks_pdf()));
    bench.drain(&stub);
    bench.run("ink.method", json!({ "ink": PANTONE, "method": null }));
    bench.drain(&stub);
    let flexo = |bench: &mut Bench, kind: &str| {
        bench.run(
            "app.method.kind",
            json!({ "method": "flexo", "kind": kind }),
        );
    };

    // The library's Opaque composes the first window as `ink.kind` would, and no other.
    let plates = stub.calls();
    bench.window = first;
    let before = image(&bench);
    let composites = stub.composites();
    flexo(&mut bench, "opaque");
    assert!(composes(&mut bench, first), "the window with the ink");
    assert!(!composes(&mut bench, front), "the window without");
    bench.drain(&stub);
    let (by_method, count) = (image(&bench), stub.composites() - composites);
    assert!(by_method != before, "the picture changes");
    flexo(&mut bench, "opaque");
    assert!(!composes(&mut bench, first) && !composes(&mut bench, front));
    let by_the_method = ", ink kinds by the printing method";
    assert!(
        status(&bench).ends_with(by_the_method),
        "{}",
        status(&bench)
    );
    bench.window = front;
    assert!(!status(&bench).contains("printing method"));
    for (window, again) in [(first, true), (front, false)] {
        bench.window = window;
        bench.run("view.back", json!({}));
        assert_eq!(composes(&mut bench, window), again, "a turn to the back");
        bench.drain(&stub);
        bench.run("view.back", json!({}));
        bench.drain(&stub);
    }
    bench.window = first;
    flexo(&mut bench, "not-set");
    bench.drain(&stub);
    let composites = stub.composites();
    bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "opaque" }));
    bench.drain(&stub);
    assert_eq!(image(&bench), by_method);
    assert_eq!(
        stub.composites() - composites,
        count,
        "composed once either way"
    );
    bench.run("ink.kind", json!({ "ink": PANTONE, "kind": "normal" }));
    bench.drain(&stub);
    assert_eq!(stub.calls(), plates, "no plates");

    // Another method that brings nothing: the name alone.
    bench.run("ink.method", json!({ "ink": PANTONE, "method": "inkjet" }));
    assert!(!composes(&mut bench, first), "the inks shown are the same");
    assert_eq!(method_id(&bench, PANTONE), Some("inkjet".to_string()));
    bench.run("ink.method", json!({ "ink": PANTONE, "method": "flexo" }));
    bench.drain(&stub);

    // A kind by hand outlives the library's way there and back, a new listing between.
    let relist = |bench: &mut Bench, stub: &Arc<Stub>| {
        for id in ["view.page.next", "view.page.previous"] {
            bench.run(id, json!({}));
            bench.drain(stub);
        }
    };
    let kind = |bench: &Bench| {
        let inks = bench.view().inks();
        (inks.kind(PANTONE), inks.source_of_kind(PANTONE))
    };
    for (from, by_hand, to) in [("not-set", Opaque, "opaque"), ("opaque", Normal, "not-set")] {
        flexo(&mut bench, from);
        let word = if by_hand == Opaque {
            "opaque"
        } else {
            "normal"
        };
        bench.run("ink.kind", json!({ "ink": PANTONE, "kind": word }));
        flexo(&mut bench, to);
        relist(&mut bench, &stub);
        flexo(&mut bench, from);
        relist(&mut bench, &stub);
        assert_eq!(kind(&bench), (by_hand, Changed), "flexo from {from}");
    }

    // The user's own method removed: the ink keeps the name, its kind falls back.
    bench.run(
        "app.method.add",
        json!({ "name": "Stamp", "entered": true }),
    );
    bench.run(
        "app.method.kind",
        json!({ "method": "Stamp", "kind": "opaque" }),
    );
    bench.run("ink.method", json!({ "ink": "White", "method": "Stamp" }));
    let white = |bench: &Bench| {
        let (kind, source, method, _) = said(bench, "White");
        (kind, source, method)
    };
    let stamp = Some("Stamp".to_string());
    assert_eq!(white(&bench), (Opaque, Method, stamp.clone()));
    bench.run("app.method.remove", json!({ "method": "Stamp" }));
    assert_eq!(white(&bench), (Normal, Plain, stamp));

    // A host's places apply and no method brings a kind: the status line names no method.
    let file = file_ink(Applied::Absent, false, Some("InkJet"));
    let placed = defined("White", InkClass::Spot, None, Some(1));
    let (mut bench, stub) = method_bench("White", file, Some(placed), None, &folder);
    bench.drain(&stub);
    let line = status(&bench);
    assert!(line.contains("from another program"), "{line}");
    assert!(!line.contains("printing method"), "{line}");
}

/// An extension that opens the library of printing methods ([`wire::Declaration::opacity`]): its
/// command [`BRINGS`] lets a method bring a percent, by a field for each but offset and [`BARE`].
struct Opener;

const OPENER: &str = "opener";
const BRINGS: &str = "opener.method";
const BARE: &str = "Bare";

impl wire::Guest for Opener {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: OPENER.to_string(),
                version: "1.0".to_string(),
                author: "Opener".to_string(),
                name: "opener-name".to_string(),
                about: "opener-name".to_string(),
            },
            opacity: true,
            commands: vec![wire::CommandDecl {
                id: BRINGS.to_string(),
                settings: json!({
                    "type": "object",
                    "properties": { "method": {}, "percent": {} },
                }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "opener-name = Opener\ncommand-opener-method = Bring\n".to_string(),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Run { settings, .. } => wire::Response::Ran {
                output: json!({}),
                effects: vec![wire::Effect::MethodOpacity {
                    method: settings["method"].as_str().unwrap_or_default().to_string(),
                    percent: settings["percent"].as_u64().unwrap_or_default() as u8,
                }],
            },
            // Of the two it has no field for, one answer is none and the other a field not enabled.
            wire::Request::MethodOpacity { method, percent } => {
                let enabled = method != "offset";
                let given = method != BARE;
                let amount = wire::Content::Amount {
                    label: wire::Text::Plain(String::new()),
                    value: f64::from(percent),
                    decimals: 0,
                    unit: wire::Text::Plain(String::new()),
                    tip: None,
                    run: wire::Invocation {
                        id: BRINGS.to_string(),
                        settings: json!({ "method": method }),
                    },
                    key: "percent".to_string(),
                    enabled,
                    length: None,
                    range: None,
                    check: None,
                };
                wire::Response::Content(given.then(|| wire::Content::Stepped {
                    amount: Box::new(amount),
                    step: [1.0, 5.0],
                }))
            }
            _ => wire::Response::Done,
        })
    }
}

/// The attendant of [`Opener`]: its turn panics once it is told to, which stops the extension.
struct Falls(Arc<AtomicBool>);

impl crate::Attendant for Falls {
    fn turn(&mut self, _: &mut crate::Attending<'_>) -> crate::Turn {
        assert!(!self.0.load(Ordering::SeqCst), "told to");
        crate::Turn::default()
    }
}

/// Registers [`Opener`] with the session of [`opener_bench`]; what is given tells its attendant to
/// panic.
fn open_methods(bench: &mut Bench) -> Arc<AtomicBool> {
    let falls = Arc::new(AtomicBool::new(false));
    let told = Arc::clone(&falls);
    let own = Box::new(move |r: &mut crate::Registrar| r.attendant(Box::new(Falls(told))));
    (bench
        .registrar
        .guest_module_with(Arc::new(|| Box::new(Opener)), own))
    .expect("it registers");
    points(bench);
    falls
}

/// where no extension opens the library, the commands undo what was set and no more,
/// and an ink takes a method its window lists.
#[test]
fn the_commands_of_a_closed_library() {
    let folder = Folder::new("closed-library");
    let file = file_ink(Applied::Absent, false, Some("HotStamp"));
    let (mut bench, stub) = opener_bench(file, &folder);
    bench.drain(&stub);
    let given = [
        ("flexo", MethodKind::NotSet, Some(60)),
        ("screen", MethodKind::Opaque, None),
        ("Stamp", MethodKind::Normal, None),
    ];
    let kept = |bench: &Bench| -> Vec<(String, MethodKind, Option<u8>)> {
        let methods = bench.session.start.methods.iter();
        methods
            .map(|one| (one.name.clone(), one.kind, one.percent))
            .collect()
    };
    let as_given = |at: &[usize]| -> Vec<(String, MethodKind, Option<u8>)> {
        let of = |&at: &usize| (given[at].0.to_string(), given[at].1, given[at].2);
        at.iter().map(of).collect()
    };
    let code = |ran: Result<serde_json::Value, crate::Error>| ran.err().map(|error| error.code);
    let refused = Some("method.refused");
    let add = |name: &str, entered: bool| json!({ "name": name, "entered": entered });
    let set = |method: &str, kind: &str| json!({ "method": method, "kind": kind });
    for (id, settings, ends, left) in [
        ("app.method.add", add("Foil", true), refused, &[0, 1, 2][..]),
        ("app.method.add", add("Foil", false), None, &[0, 1, 2]),
        (
            "app.method.kind",
            set("offset", "normal"),
            refused,
            &[0, 1, 2],
        ),
        (
            "app.method.kind",
            set("Foil", "opaque"),
            refused,
            &[0, 1, 2],
        ),
        ("app.method.kind", set("Foil", "not-set"), None, &[0, 1, 2]),
        ("app.method.kind", set("flexo", "not-set"), None, &[0, 1, 2]),
        ("app.method.kind", set("screen", "not-set"), None, &[0, 2]),
        (
            "app.method.remove",
            json!({ "method": "Stamp" }),
            None,
            &[0, 1],
        ),
    ] {
        keep_methods(&mut bench, &given);
        let ran = bench.try_run(id, settings.clone());
        assert_eq!(code(ran), ends, "{id} {settings}");
        assert_eq!(kept(&bench), as_given(left), "{id} {settings}");
    }

    keep_methods(&mut bench, &given);
    let give = |bench: &mut Bench, method: Option<&str>| {
        let settings = json!({ "ink": "White", "method": method });
        code(bench.try_run("ink.method", settings))
    };
    for method in [Some("offset"), Some("hotstamp"), None, Some("Stamp")] {
        assert_eq!(give(&mut bench, method), None, "{method:?}");
    }
    bench.run("app.method.remove", json!({ "method": "Stamp" }));
    assert_eq!(give(&mut bench, Some("Stamp")), None, "the ink's own");
    assert_eq!(give(&mut bench, Some("Foil")), Some("method.unknown"));
    assert_eq!(method_id(&bench, "White"), Some("Stamp".to_string()));
    open_methods(&mut bench);
    assert_eq!(give(&mut bench, Some("Foil")), None, "the library open");
}

/// a method's percent is Semi-opaque in Simulation and one half or the other in
/// Simple; it acts while an extension opens the library and is kept either way.
#[test]
fn a_method_brings_a_percent() {
    use crate::ValueSource::{Default as Plain, Method};
    use ShownKind::{Normal, Opaque, SemiOpaque};
    let folder = Folder::new("method-percent");
    let file = file_ink(Applied::Absent, false, Some("Flexography"));
    let (mut bench, stub) = opener_bench(file, &folder);
    let falls = open_methods(&mut bench);
    bench.drain(&stub);
    let has = |bench: &Bench| {
        let inks = bench.view().inks();
        let value = (inks.shown_kind(PANTONE), inks.opacity(PANTONE));
        (value, inks.source_of_kind(PANTONE))
    };
    let mode = |bench: &mut Bench, mode: &str| {
        bench.run("app.overlay", json!({ "mode": mode }));
    };

    for (percent, simple) in [(40, (Normal, 0)), (60, (Opaque, 100))] {
        bench.run(BRINGS, json!({ "method": "flexo", "percent": percent }));
        mode(&mut bench, "simple");
        assert_eq!(has(&bench).0, simple, "{percent} in Simple");
        mode(&mut bench, "simulation");
        assert_eq!(has(&bench), ((SemiOpaque, percent), Method));
    }
    bench.drain(&stub);
    let kept = bench.session.start.methods.clone();
    let brought = ((SemiOpaque, 60), Method);
    let window = bench.window;

    for (on, then) in [(false, ((Normal, 0), Plain)), (true, brought)] {
        bench.run("app.extension", json!({ "id": OPENER, "on": on }));
        assert_eq!(has(&bench), then, "switched {on}");
        assert!(composes(&mut bench, window), "switched {on}");
        assert_eq!(bench.session.start.methods, kept, "switched {on}");
        bench.drain(&stub);
    }

    // Stopped within a poll, at its attendant's turn: the same poll closes the library.
    falls.store(true, Ordering::SeqCst);
    assert!(composes(&mut bench, window), "stopped");
    assert_eq!(has(&bench), ((Normal, 0), Plain), "stopped");
    assert_eq!(bench.session.start.methods, kept, "stopped");
}

/// a percent in the settings a person has stored acts with View's own tool, on at first,
/// waits while it is switched off, and starts so where that is stored. Defects: the id of the tool
/// spelled otherwise than the stored one; the library closed where the settings come after the points.
#[test]
fn a_stored_percent_acts_with_views_own_tool() {
    use crate::ValueSource::{Default as Plain, Method};
    use ShownKind::{Normal, SemiOpaque};
    let folder = Folder::new("stored-percent");
    let by_method = ((SemiOpaque, 60), Method);
    let not_set = ((Normal, 0), Plain);
    for (switched, first) in [(None, by_method), (Some(false), not_set)] {
        let file = file_ink(Applied::Absent, false, Some("Flexography"));
        let (render, stub) = saying(PANTONE, file, None);
        let bench = Bench::new(render, 3);
        let form = bench.session.start_arrangement().to_json();
        let mut form: serde_json::Value = serde_json::from_str(&form).unwrap();
        form["methods"] = json!([{ "name": "flexo", "kind": "not-set", "percent": 60 }]);
        if let Some(on) = switched {
            form["extensions"] = json!({ "view.opacity": on });
        }
        let start = crate::Arrangement::from_json(&form.to_string()).unwrap();
        let mut bench = sourced(bench, None, Some(start), &folder);
        bench.drain(&stub);
        let has = |bench: &Bench| {
            let inks = bench.view().inks();
            let value = (inks.shown_kind(PANTONE), inks.opacity(PANTONE));
            (value, inks.source_of_kind(PANTONE))
        };
        assert_eq!(has(&bench), first, "stored {switched:?}");
        for (on, then) in [(false, not_set), (true, by_method)] {
            let switch = json!({ "id": "view.opacity", "on": on });
            bench.run("app.extension", switch);
            assert_eq!(has(&bench), then, "stored {switched:?}, switched {on}");
        }
    }
}

fn english(bench: &Bench, text: &crate::Text) -> String {
    let texts = bench.registrar.text_tables();
    let get = |key, args: &[_]| texts.get(&Language::ENGLISH, key, args).expect("a text");
    match text {
        crate::Text::Key(key) => get(key, &[]),
        crate::Text::Message { key, args } => get(key, args),
        crate::Text::Plain(plain) => plain.clone(),
        crate::Text::Join(parts) => parts.iter().map(|part| english(bench, part)).collect(),
    }
}

/// A row of the Printing Methods tab in English: its label, its note and each part of its line, with
/// everything the part runs.
type MethodRow = (String, Option<String>, Vec<String>);

/// The rows of the Printing Methods tab under its note.
fn method_rows(bench: &Bench) -> Vec<MethodRow> {
    use crate::Content;
    let content = bench
        .session
        .settings_content(crate::SettingsTab::Methods, None);
    let Content::List(rows) = content else {
        panic!("{content:?}")
    };
    assert!(
        matches!(rows[0], Content::Explained { .. }),
        "{:?}",
        rows[0]
    );
    let said = |text: &crate::Text| english(bench, text);
    let part = |part: &Content| match part {
        Content::Label(text) => said(text),
        Content::Button { label, run, .. } => format!("[{}] {}", said(label), runs(run)),
        Content::Entry { run, .. } => format!("a field, {}", run.id),
        Content::Pick {
            options, chosen, ..
        } => {
            let option = |(at, one): (usize, &crate::PickOption)| {
                let mark = if at == *chosen { "> " } else { "" };
                let run = if one.enabled {
                    runs(&one.run)
                } else {
                    "gray".to_string()
                };
                format!("{mark}{}: {run}", said(&one.name))
            };
            let options: Vec<_> = options.iter().enumerate().map(option).collect();
            options.join("; ")
        }
        Content::Stepped { amount, step } => {
            let Content::Amount {
                value,
                unit,
                run,
                key,
                range,
                ..
            } = amount.as_ref()
            else {
                panic!("{amount:?}")
            };
            let unit = said(unit);
            format!(
                "{value} {unit} at {key}, {step:?} in {range:?}: {}",
                runs(run)
            )
        }
        other => panic!("{other:?}"),
    };
    let row = |row: &Content| {
        let Content::Setting {
            label,
            control,
            note,
        } = row
        else {
            panic!("{row:?}")
        };
        let parts = match control.as_ref() {
            Content::List(parts) => parts.iter().map(part).collect(),
            control => vec![part(control)],
        };
        // A state of the document.
        let in_sight = matches!(note, None | Some(crate::SettingNote::InSight(_)));
        assert!(in_sight, "{note:?}");
        (
            said(label),
            note.as_ref().map(|note| said(note.text())),
            parts,
        )
    };
    rows[1..].iter().map(row).collect()
}

/// What an invocation runs, in a [`MethodRow`].
fn runs(run: &crate::Invocation) -> String {
    format!("{} {}", run.id, run.settings)
}

/// what the tab shows of each method and all that it runs, in both states of the
/// library; an extension's field for the percent, and a method it gives none for ([`Opener`]).
#[test]
fn the_methods_open_and_closed() {
    let folder = Folder::new("methods-tab");
    let file = file_ink(Applied::Absent, false, Some("HotStamp"));
    let (mut bench, stub) = opener_bench(file, &folder);
    bench.drain(&stub);
    let kept = [
        ("offset", MethodKind::NotSet, Some(60)),
        ("gravure", MethodKind::NotSet, Some(60)),
        ("Stamp", MethodKind::Opaque, None),
        ("Foil", MethodKind::NotSet, Some(60)),
        (BARE, MethodKind::NotSet, None),
    ];
    keep_methods(&mut bench, &kept);

    let kind = |method: &str, kind: &str| {
        format!(
            "app.method.kind {}",
            json!({ "method": method, "kind": kind })
        )
    };
    let remove = |method: &str| {
        let run = json!({ "method": method });
        format!("[Remove] app.method.remove {run}")
    };
    let reset = |method: &str| format!("[Reset] {}", kind(method, "not-set"));
    let not_set = || "Not Set".to_string();
    // The built-ins but the first two as the library sets none of them.
    let rest: Vec<_> = (crate::methods::built_in_methods().skip(2))
        .map(|id| {
            let name = crate::methods::MethodName::BuiltIn(id).text();
            (id, format!("{}:", english(&bench, &name)))
        })
        .collect();
    let row =
        |name: &str, line: &[String]| -> MethodRow { (name.to_string(), None, line.to_vec()) };

    let mut closed = vec![
        row(
            "Stamp:",
            &["Opaque".to_string(), reset("Stamp"), remove("Stamp")],
        ),
        row("Foil:", &[not_set(), remove("Foil")]),
        row("Bare:", &[not_set(), remove(BARE)]),
        row("HotStamp:", &[not_set()]),
        row("Offset:", &[not_set()]),
        row("Gravure:", &[not_set()]),
    ];
    closed[3].1 = Some("Named in an open document.".to_string());
    closed.extend(rest.iter().map(|(_, name)| row(name, &[not_set()])));
    assert_eq!(method_rows(&bench), closed);

    open_methods(&mut bench);
    // The kinds of `method`, the one chosen marked; the fourth runs `semi` where there is one.
    let kinds = |method: &str, chosen: usize, semi: Option<String>| {
        let kinds = [
            ("Not Set", "not-set"),
            ("Normal", "normal"),
            ("Opaque", "opaque"),
        ];
        let all = (kinds.iter())
            .map(|(name, id)| format!("{name}: {}", kind(method, id)))
            .chain(semi.map(|run| format!("Semi-opaque: {run}")));
        let all: Vec<_> = (all.enumerate())
            .map(|(at, one)| format!("{}{one}", if at == chosen { "> " } else { "" }))
            .collect();
        all.join("; ")
    };
    let brings = |method: &str, percent: u8| {
        let run = json!({ "method": method, "percent": percent });
        Some(format!("{BRINGS} {run}"))
    };
    let number = |method: &str| {
        let run = json!({ "method": method });
        format!("60 % at percent, [1.0, 5.0] in Some([1.0, 99.0]): {BRINGS} {run}")
    };
    let gray = Some("gray".to_string());
    let mut open = vec![
        row("Add Method:", &["a field, app.method.add".to_string()]),
        row(
            "Stamp:",
            &[kinds("Stamp", 2, brings("Stamp", 50)), remove("Stamp")],
        ),
        row(
            "Foil:",
            &[
                kinds("Foil", 3, brings("Foil", 60)),
                number("Foil"),
                remove("Foil"),
            ],
        ),
        row("Bare:", &[kinds(BARE, 0, None), remove(BARE)]),
        row("HotStamp:", &[kinds("HotStamp", 0, brings("HotStamp", 50))]),
        row("Offset:", &[kinds("offset", 3, gray), "60 %".to_string()]),
        row(
            "Gravure:",
            &[
                kinds("gravure", 3, brings("gravure", 60)),
                number("gravure"),
            ],
        ),
    ];
    let named = "Named in an open document. Kept once you choose what it brings.";
    open[4].1 = Some(named.to_string());
    open.extend((rest.iter()).map(|(id, name)| row(name, &[kinds(id, 0, brings(id, 50))])));
    let shown = method_rows(&bench);
    for (shown, expected) in shown.iter().zip(&open) {
        assert_eq!(shown, expected);
    }
    assert_eq!(shown.len(), open.len());
}




#[test]
fn the_library_on_its_tab() {
    let folder = Folder::new("17-t-m5");
    let file = file_ink(Applied::Absent, false, Some("HotStamp"));
    let (mut bench, stub) = opener_bench(file, &folder);
    open_methods(&mut bench);
    bench.drain(&stub);
    bench.run(
        "app.method.add",
        json!({ "name": "Stamp", "entered": true }),
    );
    let kept = bench.session.start.methods.clone();
    let rows = |bench: &Bench| -> Vec<(String, bool, bool)> {
        // Under the field that adds a method.
        let rows = method_rows(bench).into_iter().skip(1);
        rows.map(|(name, note, line)| {
            let last = line.last().expect("a part");
            (name, note.is_some(), last.starts_with("[Remove]"))
        })
        .collect()
    };
    let row = |name: &str, noted, removable| (format!("{name}:"), noted, removable);
    let built_in: Vec<_> = crate::methods::built_in_methods()
        .map(|id| {
            let name = crate::methods::MethodName::BuiltIn(id).text();
            row(&english(&bench, &name), false, false)
        })
        .collect();
    let mut open = vec![row("Stamp", false, true), row("HotStamp", true, false)];
    open.extend(built_in.clone());
    assert_eq!(rows(&bench), open);

    assert!(bench.session.close_window(bench.window));
    let mut closed = vec![row("Stamp", false, true)];
    closed.extend(built_in);
    assert_eq!(rows(&bench), closed);
    assert_eq!(bench.session.start.methods, kept);

    bench.window = bench.session.open_window();
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("again.pdf", &inks_pdf()));
    bench.drain(&stub);
    assert_eq!(rows(&bench), open);
    assert_eq!(bench.session.start.methods, kept);

    let opaque = json!({ "method": "HotStamp", "kind": "opaque" });
    bench.run("app.method.kind", opaque);
    assert_eq!(
        rows(&bench)[..2],
        [row("Stamp", false, true), row("HotStamp", false, true)]
    );
    assert!(bench.session.close_window(bench.window));
    assert_eq!(rows(&bench)[1], row("HotStamp", false, true));
}
