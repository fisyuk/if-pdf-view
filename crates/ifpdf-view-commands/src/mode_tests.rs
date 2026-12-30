//! a window's mode, its commands and keys, the two settings
//! of the application, what the mode asks of the composites, the switches with the checks, and the
//! composites waiting for the page's geometry.

use std::collections::HashMap;
use std::sync::Arc;

use ifpdf_view_document::testing::{boxed_pages_pdf, wire_pdf};
use ifpdf_view_drawing::{Composite, DrawError, EngineRender, Region};
use ifpdf_view_extension as wire;
use serde_json::json;

use super::breaks::settle;
use super::inks::{opened, points};
use super::over::pick;
use super::{A4, Bench, Folder, Kind, Stub};
use crate::arrangement::Arrangement;
use crate::extension::{Content, Text};
use crate::jobs::JobError;
use crate::keys::{Chord, Key, Mods};
use crate::session::draw_error;
use crate::session::geometry::{no_crosses, no_outlines};
use crate::texts::TextKey;
use crate::{BREAK, CommandId, FLEXO, Mode};

const SHOP: Mode = Mode::Of("shop.faded");
const WIREFRAME: Mode = Mode::Of("view.wireframe");
const MODES: [&str; 3] = ["view.preview", "shop.faded", "view.wireframe"];

/// A module's extension, not one of View's: one mode of the window, which keeps 40 of the artwork
/// and outlines no images' frames, with a line of its own on the options bar.
struct Shop;

/// The line the module's mode has on the options bar.
fn shop_line() -> wire::Content {
    wire::Content::Label(wire::Text::Plain("The shop's line".to_string()))
}

impl wire::Guest for Shop {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: "shop".to_string(),
                name: "command-shop-faded".to_string(),
                ..Default::default()
            },
            modes: vec![wire::ModeDecl {
                id: "shop.faded".to_string(),
                ..Default::default()
            }],
            treats: vec![wire::Field::Outlines],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "command-shop-faded = Faded\n    .description = Show the page faded.\n"
                    .to_string(),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Treatment { window, .. } => {
                let mode = match reach.ask(wire::Query::Mode { window })? {
                    wire::Answer::Mode(mode) => mode,
                    _ => None,
                };
                let asked = mode.is_some_and(|mode| mode == "shop.faded");
                wire::Response::Treatment(asked.then_some(wire::Treatment::Outlines(
                    wire::Outlines {
                        artwork: 40,
                        images: false,
                    },
                )))
            }
            wire::Request::ModeOptions { .. } => wire::Response::Contents(vec![shop_line()]),
            _ => wire::Response::Done,
        })
    }
}

/// The module's extension registered after View's, then the points given to the session.
pub(super) fn points_with_shop(bench: &mut Bench) {
    (bench.registrar.guest_module(Arc::new(|| Box::new(Shop)))).expect("the module registers");
    points(bench);
}

/// one window in each of two modes of two extensions. One extension switched off
/// takes its own window alone back to Preview with nothing asked of the outlines, and its command,
/// which could not end the mode any more, is refused; on again, no window is in the mode by itself.
/// Then the other way round.
#[test]
fn an_extension_off_ends_the_modes() {
    let folder = Folder::new("182-modes-off");
    let stub = Stub::new(A4, false);
    let mut bench = opened(&stub, &folder);
    points_with_shop(&mut bench);
    let windows = [bench.window, bench.session.open_window()];
    let both = [SHOP, WIREFRAME];
    let commands = both.map(Mode::id);
    for (window, command) in windows.into_iter().zip(commands) {
        bench.window = window;
        bench.run(command, json!({ "on": true }));
    }
    let modes =
        |bench: &Bench| windows.map(|w| bench.session.view(w).map(|view| view.mode()).unwrap());
    assert_eq!(modes(&bench), both);
    for (at, extension) in ["shop", "view.modes"].into_iter().enumerate() {
        bench.window = windows[at];
        assert!(outlines(&bench).is_some());
        let switch = |on: bool| json!({ "id": extension, "on": on });
        let mut one_ended = both;
        one_ended[at] = Mode::Preview;
        bench.run("app.extension", switch(false));
        assert_eq!(modes(&bench), one_ended, "{extension} off");
        assert_eq!(outlines(&bench), None);
        let refused = bench.try_run(commands[at], json!({})).unwrap_err();
        assert_eq!(refused.code, "extension.off");
        bench.run("app.extension", switch(true));
        assert_eq!(modes(&bench), one_ended, "{extension} on again");
        bench.run(commands[at], json!({}));
        assert_eq!(modes(&bench), both);
    }
}

/// The menu's checks of the three modes: the toolbar's `current` is the same answer.
fn checks(bench: &Bench) -> [bool; 3] {
    let registry = bench.registrar.registry();
    MODES.map(|id| registry.checked(id, &bench.session, bench.window) == Some(true))
}

/// What the window's treatment asks of the outlines: the artwork kept and Image frames.
fn outlines(bench: &Bench) -> Option<(u8, bool)> {
    let treatment = bench.view().treatment.as_deref()?;
    treatment
        .outlines
        .map(|asked| (asked.artwork, asked.images))
}

#[test]
fn modes_of_a_window() {
    let folder = Folder::new("179-modes");
    let stub = Stub::new(A4, false);
    let mut bench = opened(&stub, &folder);
    points_with_shop(&mut bench);
    let registry = bench.registrar.registry();
    let bound = |chord| registry.by_chord(chord).map(|spec| spec.id.as_str());
    let alt = Mods::PRIMARY.with(Mods::ALT);
    assert_eq!(bound(Chord::new(alt, Key::Y)), Some("view.wireframe"));

    // A window opens in Preview; a mode goes on and back, the boxes on with it and kept.
    assert_eq!(
        (checks(&bench), bench.view().boxes_shown()),
        ([true, false, false], false)
    );
    bench.run("shop.faded", json!({}));
    assert_eq!(bench.view().mode(), SHOP);
    assert_eq!(
        (checks(&bench), bench.view().boxes_shown()),
        ([false, true, false], true)
    );
    let other = bench.session.open_window();
    assert_eq!(
        bench.session.view(other).map(|view| view.mode()),
        Some(Mode::Preview)
    );
    bench.run("shop.faded", json!({}));
    assert_eq!(
        (checks(&bench), bench.view().boxes_shown()),
        ([true, false, false], true)
    );
    assert_eq!(outlines(&bench), None);

    // `{ "on": … }` sets: `false` leaves only its own mode.
    bench.run("view.boxes", json!({ "shown": false }));
    bench.run("view.wireframe", json!({ "on": true }));
    bench.run("view.wireframe", json!({ "on": true }));
    bench.run("shop.faded", json!({ "on": false }));
    assert_eq!(checks(&bench), [false, false, true]);
    assert!(bench.view().boxes_shown());
    assert_eq!(
        outlines(&bench),
        Some((0, true)),
        "Wireframe keeps nothing of the artwork"
    );
    bench.run("shop.faded", json!({ "on": true }));
    assert_eq!(checks(&bench), [false, true, false]);
    bench.run("shop.faded", json!({ "on": false }));
    assert_eq!(checks(&bench), [true, false, false]);
    bench.run("view.wireframe", json!({}));
    bench.run("view.preview", json!({}));
    assert_eq!(checks(&bench), [true, false, false]);

    // Wireframe's setting: absent while its default, stored and read back, in its extension's entry.
    //
    let entry = |bench: &Bench| {
        let whole = serde_json::to_value(&bench.session.start).expect("stored");
        whole["extension_settings"]["view.modes"].clone()
    };
    assert_eq!(entry(&bench), json!(null));
    bench.run("wireframe.images", json!({ "on": false }));
    let kept = json!({ "wireframe_images": false });
    assert_eq!(entry(&bench), kept);
    let back = Arrangement::from_json(&bench.session.start.to_json()).expect("read back");
    assert_eq!(back.extension_settings["view.modes"], kept);
    bench.run("view.wireframe", json!({}));
    assert_eq!(outlines(&bench), Some((0, false)));
    bench.run("wireframe.images", json!({ "on": true }));
    assert_eq!(outlines(&bench), Some((0, true)));

    // the module's mode beside Wireframe, of two extensions: in the View menu, on
    // the options bar and in what is asked of the composites, straight from one to the other.
    let mut menu: Vec<_> = (bench.registrar.registry().specs())
        .filter_map(|spec| Some((spec.menu?, spec.id.as_str())))
        .filter(|(_, id)| MODES.contains(id))
        .map(|(place, id)| ((place.group, place.order), id))
        .collect();
    menu.sort_by_key(|(place, _)| *place);
    assert_eq!(
        menu.into_iter().map(|(_, id)| id).collect::<Vec<_>>(),
        MODES
    );
    let bar = |bench: &Bench| match &bench.session.mode_options(bench.window)[..] {
        [
            Content::Label(Text::Key(title)),
            Content::Label(Text::Plain(line)),
        ] => (title.clone(), Some(line.clone())),
        [
            Content::Label(Text::Key(title)),
            Content::Toggle { run, .. },
        ] => {
            assert_eq!(run.id, "wireframe.images");
            (title.clone(), None)
        }
        other => panic!("{other:?}"),
    };
    let own = (
        TextKey::command_title(CommandId::new("shop.faded")),
        Some("The shop's line".to_string()),
    );
    let wireframe = (TextKey::command_title(crate::WIREFRAME), None);
    for (id, asked, shown) in [
        ("shop.faded", (40, false), &own),
        ("view.wireframe", (0, true), &wireframe),
        ("shop.faded", (40, false), &own),
    ] {
        bench.run(id, json!({ "on": true }));
        assert_eq!(outlines(&bench), Some(asked), "{id}");
        assert_eq!(bar(&bench), *shown, "{id}");
    }

    // a marking check sets Preview; a mode ends a marking check alone.
    bench.run("view.wireframe", json!({ "on": true }));
    bench.run("check.pick", pick(BREAK, true));
    assert_eq!(
        (bench.view().mode(), bench.view().check),
        (Mode::Preview, Some(BREAK))
    );
    bench.run("shop.faded", json!({ "on": true }));
    assert_eq!((bench.view().mode(), bench.view().check), (SHOP, None));
    bench.run("view.preview", json!({}));
    bench.run("check.pick", pick(FLEXO, true));
    bench.drain(&stub);
    bench.run("shop.faded", json!({ "on": true }));
    assert_eq!(
        (bench.view().mode(), bench.view().check),
        (SHOP, Some(FLEXO))
    );
    let treatment = bench.view().treatment.as_deref().expect("a treatment");
    assert!(treatment.print.is_some(), "Simulate Flexo still prints");
    assert_eq!(outlines(&bench), Some((40, false)));
}

/// `modes_settings_from_before`: a session whose
/// store, read after the extensions registered as the application reads it, holds the key Wireframe
/// kept before `view.modes` became an extension, off its default, shows the old value and keeps only
/// the extension's entry.
#[test]
fn modes_settings_from_before() {
    let folder = Folder::new("82-modes-before");
    let stub = Stub::new(A4, false);
    let mut bench = opened(&stub, &folder);
    // The extensions registered first, then the store read, as the application starts.
    points(&mut bench);
    let mut stored: serde_json::Value =
        serde_json::from_str(&Arrangement::defaults(&[]).to_json()).expect("the defaults");
    stored["wireframe_images"] = json!(false);
    let read = Arrangement::from_json(&stored.to_string()).expect("the old form");
    bench.session.set_start_arrangement(read);

    bench.run("view.wireframe", json!({}));
    assert_eq!(outlines(&bench), Some((0, false)));
    let shown: Vec<_> = (bench.session.mode_options(bench.window).into_iter())
        .filter_map(|content| match content {
            Content::Toggle { on, .. } => Some(on),
            _ => None,
        })
        .collect();
    assert_eq!(shown, [false], "the options bar");

    let kept: serde_json::Value =
        serde_json::from_str(&bench.session.start_arrangement().to_json()).expect("the store");
    assert_eq!(
        kept["extension_settings"]["view.modes"],
        json!({ "wireframe_images": false }),
        "the extension's entry"
    );
    assert!(
        kept.get("wireframe_images").is_none(),
        "the old key never written again"
    );
}




#[test]
fn composites_wait_for_the_walk() {
    let folder = Folder::new("179-wait");
    let stub = Stub::new(A4, false);
    let mut bench = opened(&stub, &folder);
    let jobs = |bench: &Bench, kind: Kind| {
        let running = bench.session.running.iter();
        running
            .filter(|job| job.window == bench.window && job.kind == kind)
            .count()
    };
    bench.run("view.wireframe", json!({}));
    bench.session.poll(&bench.jobs);
    assert_eq!(jobs(&bench, Kind::Geometry), 1, "the page's walk");
    assert_eq!(
        jobs(&bench, Kind::Composite),
        0,
        "no composite before the walk"
    );
    bench
        .session
        .running
        .retain(|job| job.kind != Kind::Geometry);
    let generation = bench.view().geometry.generation;
    let refused = Err(JobError::Failed(crate::Error::new("draw.page")));
    bench
        .session
        .apply_geometry(bench.window, generation, refused);
    bench.session.poll(&bench.jobs);
    assert!(
        jobs(&bench, Kind::Composite) > 0 || bench.view().composing.is_some(),
        "the composites start"
    );
    assert_eq!(bench.message(), Some("draw.page"));
    bench.drain(&stub);
    assert_eq!(bench.message(), Some("draw.page"));
    // The refused walk's Wireframe: the artwork faded to white, no outlines.
    let composites = &bench.view().composites;
    let white = |made: &Composite| made.rgba.chunks(4).all(|pixel| pixel[..3] == [255; 3]);
    assert!(!composites.is_empty(), "the composites made");
    assert!(composites.values().all(|made| white(made)), "white");
    // A refusal held from Preview is told once a mode is on again.
    bench.run("view.preview", json!({}));
    let view = bench
        .session
        .views
        .get_mut(&bench.window)
        .expect("the window");
    view.message = None;
    let generation = view.geometry.generation;
    let refused = crate::Error::new("draw.page")
        .arg("code", "pdf.unsupported")
        .arg("message", "a thing of tomorrow")
        .arg("why", "feature");
    let answer = Err(JobError::Failed(refused.clone()));
    (bench.session).apply_geometry(bench.window, generation, answer);
    assert_eq!(bench.message(), None, "no word in Preview");
    bench.run("view.wireframe", json!({}));
    bench.drain(&stub);
    let told = bench.view().message.clone();
    let told = told.expect("told on the mode's return");
    says_the_outlines_are_missing(&told, &refused);
}

/// `told` is `refused` said of the outlines, not of the page, which is drawn: in both languages
/// another sentence than the page's, with the same reason in it.
fn says_the_outlines_are_missing(told: &crate::Error, refused: &crate::Error) {
    assert_eq!(told.code, refused.code);
    let message = refused.get("message").expect("the engine's words");
    for (language, table) in [
        (crate::Language::ENGLISH, crate::ENGLISH_TEXTS),
        (crate::Language::RUSSIAN, crate::RUSSIAN_TEXTS),
    ] {
        let mut texts = crate::Texts::new();
        texts.add("view", &language, table).expect("View's texts");
        let [said, page] = [told, refused].map(|error| texts.error(&language, error));
        assert_ne!(said, page);
        assert_eq!(said.contains(message), page.contains(message), "{said}");
        assert!(!said.contains("{$"), "unfilled: {said}");
    }
}

/// A page too heavy for the outlines or for the crosses alone: in both languages the sentence of a
/// page too complex, as for the renderer's own limit, and never the engine's code or words.
#[test]
fn a_page_too_heavy_for_the_outlines_says_so() {
    let outlines = |code: &'static str| {
        no_outlines(draw_error(&DrawError::Refused {
            code,
            message: format!("{code}: objects of the page: 5 needed, the limit is 4"),
        }))
    };
    for (language, table) in [
        (crate::Language::ENGLISH, crate::ENGLISH_TEXTS),
        (crate::Language::RUSSIAN, crate::RUSSIAN_TEXTS),
    ] {
        let mut texts = crate::Texts::new();
        texts.add("view", &language, table).expect("View's texts");
        let said = |error: crate::Error| texts.error(&language, &error);
        let [walk, crosses] = [outlines("geometry.limit"), no_crosses("geometry.limit")].map(said);
        assert_eq!(walk, said(outlines("render.limit")));
        assert_eq!(crosses, said(no_crosses("render.limit")));
        assert!(!walk.contains("needed"), "the engine's words: {walk}");
        let other = said(no_crosses("geometry.options"));
        assert_ne!(other, crosses);
        for text in [walk, crosses, other] {
            assert!(
                !text.contains("geometry.") && !text.contains("{$"),
                "{text}"
            );
        }
    }
}

/// A page drawn whose boxes are refused, its MediaBox past what a number holds: a mode keeps its
/// fading without the outlines, and the window's message says why.
#[test]
fn a_page_without_boxes_keeps_the_fading() {
    let folder = Folder::new("modes-no-boxes");
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 900.0, 600.0, 1.0);
    let far = format!("9{}.0", "0".repeat(300));
    let boxes = format!(
        "/MediaBox [0 0 {far} {far}] /CropBox [0 0 0.0000001 0.0000001] /UserUnit 10000000000"
    );
    let page = (
        boxes,
        "<< >>".to_string(),
        b"0 0 0 1 k 0 0 1 1 re f".to_vec(),
    );
    bench.open(&folder.file("no-boxes.pdf", &boxed_pages_pdf(&[page])));
    let every = |made: &HashMap<(u32, u32), Arc<Composite>>, meant: fn(u8) -> bool| {
        let mut pixels = made.values().flat_map(|made| made.rgba.chunks(4));
        !made.is_empty() && pixels.all(|pixel| pixel[..3].iter().all(|v| meant(*v)))
    };
    assert!(every(&composed(&mut bench), |v| v < 128), "painted");
    assert_eq!(bench.message(), None);
    bench.run("view.wireframe", json!({}));
    assert!(every(&composed(&mut bench), |v| v == 255), "faded to white");
    let refused = bench.view().boxes.clone().expect("a page").unwrap_err();
    let told = bench.view().message.clone().expect("a message");
    says_the_outlines_are_missing(&told, &refused);
}

/// the window's composites at the shown inks by cell, once its jobs end.
fn composed(bench: &mut Bench) -> HashMap<(u32, u32), Arc<Composite>> {
    settle(bench);
    let composites = bench.view().composites.values();
    (composites.map(|made| ((made.key.column, made.key.row), Arc::clone(made)))).collect()
}





fn outlined(preview: &Composite, wire: &Composite, case: &str) -> [Vec<i64>; 2] {
    assert_eq!(preview.region, wire.region, "{case}: one cell");
    let Region { width, height, .. } = preview.region;
    let (w, h) = (i64::from(width), i64::from(height));
    let rgb = |rgba: &[u8], [x, y]: [i64; 2]| {
        let at = usize::try_from((y * w + x) * 4).expect("a pixel");
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    };
    let paper = [255; 3];
    let all = || (0..h).flat_map(move |y| (0..w).map(move |x| [x, y]));
    let cyan = (all().map(|at| rgb(&preview.rgba, at))).find(|color| *color != paper);
    let cyan = cyan.unwrap_or_else(|| panic!("{case}: Cyan in the cell"));
    for at in all() {
        let color = rgb(&preview.rgba, at);
        assert!(
            color == paper || color == cyan,
            "{case}: crisp at {at:?}: {color:?}, Cyan {cyan:?}"
        );
    }
    let inked = |[x, y]: [i64; 2]| rgb(&preview.rgba, [x, y]) == cyan;
    let inside = |[x, y]: [i64; 2]| (0..w).contains(&x) && (0..h).contains(&y);
    let near = |[x, y]: [i64; 2]| {
        let around = (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| [x + dx, y + dy]));
        let mut around = around.filter(|at| inside(*at));
        around.any(|at| inked(at) != inked([x, y]))
    };
    let coverage = |at: [i64; 2]| {
        let [r, g, b] = rgb(&wire.rgba, at);
        assert!(r == g && g == b, "{case}: the outline gray at {at:?}");
        255 - i64::from(r)
    };
    // The cell's own border is skipped: an edge of a neighbor cell's could lie within 2 of it.
    for [x, y] in all().filter(|[x, y]| (2..w - 2).contains(x) && (2..h - 2).contains(y)) {
        if !near([x, y]) {
            assert_eq!(
                coverage([x, y]),
                0,
                "{case}: white far from the edges at {x}, {y}"
            );
        }
    }
    // Across each side: `across` turns (along, across) into the cell's place.
    let sides = |across: &dyn Fn(i64, i64) -> [i64; 2], [along_end, across_end]: [i64; 2]| {
        let mut places = Vec::new();
        for along in 3..along_end - 3 {
            for edge in 3..across_end - 2 {
                let straight = (along - 3..=along + 3).all(|row| {
                    let same = |at| inked(across(row, at)) == inked(across(along, at));
                    inked(across(row, edge - 1)) != inked(across(row, edge))
                        && (edge - 3..edge + 3).all(same)
                });
                if !straight {
                    continue;
                }
                let (mut sum, mut moment) = (0, 0.0);
                for at in edge - 3..edge + 3 {
                    let covered = coverage(across(along, at));
                    sum += covered;
                    moment += covered as f64 * (at as f64 + 0.5);
                }
                assert!(sum > 0, "{case}: an outline across {edge} at {along}");
                let centroid = moment / sum as f64;
                assert!(
                    (centroid - edge as f64).abs() <= 0.2,
                    "{case}: the outline's centroid {centroid} across the edge {edge} at {along}"
                );
                if !places.contains(&edge) {
                    places.push(edge);
                }
            }
        }
        places
    };
    let vertical = sides(&|y, x| [x, y], [h, w]);
    let horizontal = sides(&|x, y| [x, y], [w, h]);
    [vertical, horizontal]
}






#[test]
fn a_wireframe_tile() {
    let folder = Folder::new("179-t5");
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 900.0, 600.0, 1.0);
    bench.open(&folder.file("wire.pdf", &wire_pdf()));
    settle(&mut bench);
    // Each case at 150 ppi: a page or the repeat may change the zoom.
    let both = |bench: &mut Bench| {
        bench.run("view.zoom.set", json!({ "scale": 150.0 / 72.0 }));
        settle(bench);
        assert_eq!(bench.view().ppi(), 150);
        bench.run("view.preview", json!({}));
        let preview = composed(bench);
        bench.run("view.wireframe", json!({ "on": true }));
        let wire = composed(bench);
        (preview, wire)
    };

    let (preview, wire) = both(&mut bench);
    let edges = outlined(&preview[&(0, 0)], &wire[&(0, 0)], "page 1");
    assert_eq!(
        edges.map(|places| places.len()),
        [2, 2],
        "page 1: four sides"
    );

    bench.run("view.page.go", json!({ "page": 2 }));
    let (preview, wire) = both(&mut bench);
    let edges = outlined(&preview[&(0, 0)], &wire[&(0, 0)], "page 2");
    assert_eq!(
        edges.map(|places| places.len()),
        [2, 2],
        "page 2: four sides"
    );

    bench.run("view.page.go", json!({ "page": 1 }));
    bench.run("repeat.on", json!({ "on": true }));
    let (preview, wire) = both(&mut bench);
    let field = (bench.view().held.as_ref()).map(|held| held.need.field);
    let field = field.expect("a pass");
    assert!(field.repeats());
    // Every column of the cell read from a copy to the right of the page's own: a field pixel
    // stands right of the sheet's pixel it shows.
    let moved_right = |made: &Composite| {
        let Region { x, width, .. } = made.region;
        let runs = field.runs(0, i64::from(x), i64::from(x + width));
        let right = |run: &ifpdf_view_drawing::Run| run.at + field.corner[0] > i64::from(run.from);
        !runs.is_empty() && runs.iter().all(right)
    };
    let inked = |made: &Composite| made.rgba.chunks(4).any(|pixel| pixel[..3] != [255; 3]);
    let mut cells: Vec<_> = (preview.iter())
        .filter(|(_, made)| moved_right(made) && inked(made))
        .collect();
    cells.sort_by_key(|(cell, _)| **cell);
    let (cell, made) = cells.first().expect("a cell of a copy to the right");
    let edges = outlined(made, &wire[*cell], "the repeat");
    assert!(!edges[0].is_empty(), "the repeat: a side across the cell");
}
