//! The area of the page a window shows, by the command of the switch and the engine.
//! A user point is reckoned here from the boxes the
//! test's own page has, never from what View read of them.

use std::path::Path;
use std::sync::Arc;

use ifpdf_view_document::testing::{
    SHEET_CROPS, boxed_pages_pdf, form, marked_sheet_pdf, objects_pages_pdf,
};
use ifpdf_view_drawing::{EngineRender, TILE_DISK_BYTES, TileCache, TileStore};
use serde_json::{Value, json};

use super::inks::{Latch, Sourced};
use super::tape::{in_hand, lines, state};
use super::{Bench, Folder, Stub};
use crate::RepeatBox;
use crate::extension::{PagePoint, PageRect};
use crate::session::meter::MeterMark;
use crate::session::omitted::To;
use crate::session::repeat::Unfit;
use crate::session::thumbnails::AT_ONCE;
use crate::{DocumentId, WindowId};

/// The media box of the pages of [`marked_sheet_pdf`].
const SHEET: [f64; 4] = [0.0, 0.0, 320.0, 240.0];

/// A bench of the engine whose window, 400 × 300, shows the file at `path`; nothing is due.
fn bench_of(path: &Path) -> Bench {
    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    bench.session.set_area(bench.window, 400.0, 300.0, 1.0);
    bench.open(path);
    bench.session.settle(&bench.jobs);
    bench
}

/// The switch in `window`, with no poll after it.
fn wish(bench: &mut Bench, window: WindowId, on: bool) {
    bench.run_in(window, "view.media", json!({ "shown": on }));
}

fn turn(bench: &mut Bench, on: bool) {
    wish(bench, bench.window, on);
    bench.session.settle(&bench.jobs);
}

fn shown(bench: &Bench) -> DocumentId {
    bench.view().document().expect("a document")
}

/// Whether the window shows the whole media box.
fn whole(bench: &Bench) -> bool {
    bench.session.documents[&shown(bench)]
        .document
        .shows_media()
}

/// The point in the middle of `window` from the top left of the area shown, in points.
fn middle(bench: &Bench, window: WindowId) -> [f64; 2] {
    let view = bench.session.view(window).expect("the window");
    view.page_point(view.center()).expect("a page")
}

/// [`middle`] in user space, on a page shown by the box `area`.
fn user_middle(bench: &Bench, window: WindowId, area: [f64; 4]) -> [f64; 2] {
    let [x, y] = middle(bench, window);
    [area[0] + x, area[3] - y]
}

#[track_caller]
fn assert_near(a: [f64; 2], b: [f64; 2], what: &str) {
    let near = |i: usize| (a[i] - b[i]).abs() < 1e-6;
    assert!(near(0) && near(1), "{what}: {a:?} for {b:?}");
}

fn line(from: [f64; 2], to: [f64; 2]) -> Value {
    json!({ "page": 1, "from_x": from[0], "from_y": from[1], "to_x": to[0], "to_y": to[1] })
}

fn point([x, y]: [f64; 2]) -> PagePoint {
    PagePoint { page: 1, x, y }
}

/// Moves the page of `window` so that the user point `at` of the area `area` stands in the middle.
fn stand(bench: &mut Bench, window: WindowId, scale: f64, area: [f64; 4], at: [f64; 2]) {
    bench.run_in(window, "view.zoom.set", json!({ "scale": scale }));
    let view = bench.session.view(window).expect("the window");
    let place = view.area_point([at[0] - area[0], area[3] - at[1]]);
    let ([x, y], [middle, level]) = (place.expect("a page"), view.center());
    bench.session.pan(window, middle - x, level - y);
    assert_near(user_middle(bench, window, area), at, "it stands there");
}

/// the switch on and off keeps the place, the line and the points the person has there; what is
/// set outside the crop box goes with it.
#[test]
fn the_switch_keeps_the_place_and_the_marks() {
    let folder = Folder::new("area-place");
    let mut bench = in_hand(bench_of(&folder.file("sheet.pdf", &marked_sheet_pdf())));
    let (window, crop) = (bench.window, SHEET_CROPS[0]);
    let (from, to, held) = ([80.0, 70.0], [200.0, 150.0], [120.0, 90.0]);
    stand(&mut bench, window, 8.0, crop, [130.0, 110.0]);
    bench.run("tape.set", line(from, to));
    let at = |[x, y]: [f64; 2]| json!({ "page": 1, "x": x, "y": y });
    bench.run("meter.point", at(held));
    bench.session.settle(&bench.jobs);
    let told = |bench: &Bench| {
        let (view, tape) = (bench.view(), state(bench).held.map(|of| (of.from, of.to)));
        (view.meter().mark.clone(), tape, view.scale())
    };
    let before = told(&bench);
    let points = Some(MeterMark::Points(vec![point(held)]));
    assert_eq!(
        (&before.0, before.1),
        (&points, Some((point(from), point(to))))
    );
    assert_eq!(bench.view().page_size(), Some([200.0, 140.0]));

    turn(&mut bench, true);
    assert_eq!(bench.view().page_size(), Some([320.0, 240.0]));
    assert!(whole(&bench));
    assert_near(user_middle(&bench, window, SHEET), [130.0, 110.0], "on");
    assert_eq!(told(&bench), before);
    turn(&mut bench, false);
    assert_eq!((whole(&bench), told(&bench)), (false, before.clone()));
    assert_eq!(bench.view().page_size(), Some([200.0, 140.0]));
    assert_near(user_middle(&bench, window, crop), [130.0, 110.0], "off");

    turn(&mut bench, true);
    bench.run("tape.set", line([20.0, 20.0], to));
    bench.run("meter.point", at([30.0, 220.0]));
    bench.session.settle(&bench.jobs);
    assert!(told(&bench).0.is_some() && told(&bench).1.is_some());
    turn(&mut bench, false);
    assert_eq!((told(&bench).0, told(&bench).1), (None, None));

    // The place the keys lead back to moves by the corner too.
    stand(&mut bench, window, 4.0, crop, [130.0, 110.0]);
    while bench.view().scale() * 240.0 > 300.0 {
        bench.run("view.zoom.out", json!({}));
    }
    for on in [true, false] {
        turn(&mut bench, on);
        while bench.view().scale() < 4.0 {
            bench.run("view.zoom.in", json!({}));
        }
        let area = if on { SHEET } else { crop };
        assert_near(
            user_middle(&bench, window, area),
            [130.0, 110.0],
            "in again",
        );
        while bench.view().scale() * 240.0 > 300.0 {
            bench.run("view.zoom.out", json!({}));
        }
    }
}

/// both areas' tiles are those of one document, in memory and on the disk, whichever is shown.
#[test]
fn the_tiles_of_both_areas_are_the_document_s() {
    let folder = Folder::new("area-tiles");
    let path = folder.file("sheet.pdf", &marked_sheet_pdf());
    let document = ifpdf_view_document::Document::open(marked_sheet_pdf()).expect("a PDF");
    let hash = document.hash();
    let name = hash.iter().map(|b| format!("{b:02x}")).collect::<String>();

    let mut bench = Bench::new(Arc::new(EngineRender), 2);
    let tiles = folder.0.join("tiles");
    let store = TileStore::open(&tiles, TILE_DISK_BYTES).expect("the store opens");
    (bench.session).set_tile_cache(TileCache::new(1 << 30, Some(store.clone())));
    bench.run("app.cache.free.disk", json!({ "on": true }));
    bench.session.set_area(bench.window, 400.0, 300.0, 1.0);
    bench.open(&path);
    bench.session.settle(&bench.jobs);
    for on in [false, true, false] {
        turn(&mut bench, on);
        assert_eq!(
            super::cache::on_disk(&store, &tiles),
            std::slice::from_ref(&name),
            "{on}"
        );
        let closed = bench.session.closed_contents(&[]);
        assert_eq!(closed, std::collections::HashSet::from([hash]), "{on}");
        let shown = [shown(&bench)];
        assert!(bench.session.closed_contents(&shown).is_empty(), "{on}");
    }
}

/// the area last wished stands, whatever was on its way, a reload too, and the disk is not asked
/// for the file.
#[test]
fn the_last_wish_stands() {
    let folder = Folder::new("area-wish");
    let path = folder.file("sheet.pdf", &marked_sheet_pdf());
    let mut bench = bench_of(&path);
    let window = bench.window;
    for (what, reload) in [("alone", false), ("in a reload", true)] {
        for last in [true, false] {
            if reload {
                let mut other = marked_sheet_pdf();
                other.extend_from_slice(if last { b"\n%1\n" } else { b"\n%22\n" });
                std::fs::write(&path, other).expect("another version");
                bench.run("file.reload", json!({}));
            }
            // A poll starts what the area asks: the next wish finds it in flight.
            for on in [last, !last, last] {
                wish(&mut bench, window, on);
                bench.session.poll(&bench.jobs);
            }
            bench.session.settle(&bench.jobs);
            assert_eq!(whole(&bench), last, "{what}");
            wish(&mut bench, window, !last);
            bench.session.poll(&bench.jobs);
            wish(&mut bench, window, last);
            bench.session.settle(&bench.jobs);
            assert_eq!(whole(&bench), last, "{what}, there and back");
        }
    }
    // The area comes while the reload waits for the workers, both held: with an ink alone its picture
    // asks for the new file's information first. The new version comes still.
    let mut other = marked_sheet_pdf();
    other.extend_from_slice(b"\n%333\n");
    std::fs::write(&path, &other).expect("another version");
    let file = ifpdf_view_document::Document::open(other).expect("a PDF");
    let file = file.file_hash();
    let now = |bench: &Bench| {
        let shown = &bench.session.documents[&shown(bench)].document;
        shown.file_hash() == file
    };
    bench.run("ink.alone", json!({ "ink": "Orange" }));
    turn(&mut bench, false);
    let held = bench.hold_workers(2);
    let given = bench.jobs.given();
    bench.run("file.reload", json!({}));
    // The job that makes the document, then the one that gathers its information.
    let start = crate::hang_tests::start();
    while bench.jobs.given() < given + 2 {
        start.check("the reload gathers");
        bench.session.poll(&bench.jobs);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    // At once, while the reload is on its way.
    wish(&mut bench, window, true);
    assert_eq!(bench.view().page_size(), Some([320.0, 240.0]));
    assert!(bench.session.reload_begun(window) && !now(&bench));
    drop(held);
    bench.session.settle(&bench.jobs);
    assert!(now(&bench) && whole(&bench), "the version just written");

    // While another file is read nothing of this one is drawn: the picture stays till the reading
    // ends, by a refusal or a stop, and then the area is the one wished.
    let broken = folder.file("broken.pdf", b"no PDF");
    for (stop, on) in [(false, false), (true, true)] {
        let picture = |bench: &Bench| bench.view().shown().map(Arc::as_ptr);
        let before = picture(&bench);
        let held = bench.hold_readings();
        bench.open(&broken);
        wish(&mut bench, window, on);
        bench.session.poll(&bench.jobs);
        assert!(before.is_some() && picture(&bench) == before, "{stop}");
        assert_eq!(whole(&bench), !on, "{stop}");
        // Held to the end of the round: a new picture may take the address of one that is gone.
        let _kept = bench.view().shown().cloned();
        if stop {
            bench.session.stop_drawing(window);
        }
        drop(held);
        bench.session.settle(&bench.jobs);
        assert_eq!(whole(&bench), on, "{stop}");
        assert!(picture(&bench).is_some_and(|new| Some(new) != before));
        assert_eq!(bench.message(), (!stop).then_some("open.pdf"));
    }

    std::fs::remove_file(&path).expect("the file goes");
    turn(&mut bench, false);
    turn(&mut bench, true);
    assert!(whole(&bench), "with no file");
    assert_eq!(bench.view().page_size(), Some([320.0, 240.0]));
}

/// From, To and Position are told from the crop box's corner in both areas; a page with no crop
/// box has the measure's own numbers to the last bit.
#[test]
fn the_numbers_are_from_the_crop_box() {
    let folder = Folder::new("area-numbers");
    let paint = form("", "<< >>", "0 0 0 1 k 0 0 40 20 re f");
    let page = [
        "/CropBox [20 10 180 90]",
        "<< /XObject << /F 3 0 R >> >>",
        "q 0.2 0 0 0.2 50 30 cm /F Do Q",
    ];
    let pdf = objects_pages_pdf("", vec![paint], &[page.map(String::from)]);
    let mut bench = in_hand(bench_of(&folder.file("form.pdf", &pdf)));
    bench.run("tape.show", json!({ "ends": true }));
    bench.run(
        "window.drawer",
        json!({ "id": crate::panels::OBJECTS, "open": true }),
    );
    bench.session.settle(&bench.jobs);
    let of = {
        let layout = bench.session.objects_layout(bench.window);
        let node = &layout.expect("the page's objects").roots[0];
        json!({ "form": node.form, "placement": node.placement })
    };
    let told = |bench: &mut Bench| {
        let out = bench.try_run("tape.set", line([20.0, 60.0], [100.0, 90.0]));
        bench.run("objects.select", of.clone());
        let panel = bench.panel(bench.window, crate::panels::OBJECTS);
        let position = panel.into_iter().find(|row| row.contains("Position"));
        let position = position.expect("the position");
        (out.expect("the line"), position, lines(bench))
    };
    let off = told(&mut bench);
    // The crop box's left edge, 30 points under its top; its top edge, 80 from its left.
    assert_eq!(off.0["from"], json!([0.0, 30.0]));
    assert_eq!(off.0["to"], json!([80.0, 0.0]));
    assert!(off.2.iter().any(|line| line.contains("0.00")), "{off:?}");
    assert!(!off.2.iter().any(|line| line.contains("−0.00")), "{off:?}");
    turn(&mut bench, true);
    assert_eq!(told(&mut bench), off);
    let out = bench.try_run("tape.set", line([5.0, 60.0], [100.0, 90.0]));
    assert_eq!(out.expect("the line")["from"], json!([-15.0, 30.0]));

    let boxes = "/MediaBox [0 0 595.32 841.92]".to_string();
    let pdf = boxed_pages_pdf(&[(boxes, "<< >>".to_string(), Vec::new())]);
    let mut bench = in_hand(bench_of(&folder.file("plain.pdf", &pdf)));
    let (from, to) = ([100.1, 700.7], [333.3, 41.9]);
    let out = bench.try_run("tape.set", line(from, to)).expect("the line");
    let (device, stage) = crate::tape::frame(bench.view()).expect("the page");
    let measured = crate::tape::measure(device, stage, point(from), point(to));
    assert_eq!(out, serde_json::to_value(measured).expect("its JSON"));
}

/// a box may be the frame where it lies in the area shown, and the frame of no choice stays the
/// trim box; what the meter holds stays through a repeat and the switch, and what it keeps from before
/// the repeat does not come back outside the area.
#[test]
fn the_frame_goes_by_the_area_shown() {
    let folder = Folder::new("area-frame");
    let page = |trim: &str, bleed: &str| {
        let boxes = format!(
            "/MediaBox [0 0 320 240] /CropBox [60 50 260 190] /TrimBox [{trim}] /BleedBox [{bleed}]"
        );
        let content = b"0 0 0 1 k 0 0 320 240 re f".to_vec();
        (boxes, "<< >>".to_string(), content)
    };
    let pages = [
        page("80 70 240 170", "50 40 270 200"),
        page("40 30 280 210", "40 30 280 210"),
    ];
    let mut bench = bench_of(&folder.file("frames.pdf", &boxed_pages_pdf(&pages)));
    let frame = |bench: &Bench| bench.view().frame_by(bench.session.repeat_by());
    let by_bleed = json!({ "frame": "bleed" });
    let outside = |bench: &Bench| bench.view().frame_of(RepeatBox::Bleed);
    assert_eq!(outside(&bench), Some(Err(Unfit::Outside)));
    let refused = bench.try_run("repeat.by", by_bleed.clone());
    assert_eq!(refused.expect_err("outside").code, "repeat.frame");
    // The trim box from the top left of the crop box, then of the media box.
    let trims = [[20.0, 20.0, 180.0, 120.0], [80.0, 70.0, 240.0, 170.0]];
    assert_eq!(frame(&bench), Some((RepeatBox::Trim, trims[0])));
    turn(&mut bench, true);
    assert_eq!(frame(&bench), Some((RepeatBox::Trim, trims[1])));
    bench.run("repeat.by", by_bleed);
    let bleed = [50.0, 40.0, 270.0, 200.0];
    assert_eq!(frame(&bench), Some((RepeatBox::Bleed, bleed)));
    turn(&mut bench, false);
    assert_eq!(frame(&bench), Some((RepeatBox::Trim, trims[0])));

    bench.run("view.page.go", json!({ "page": 2 }));
    bench.session.settle(&bench.jobs);
    let crop = [0.0, 0.0, 200.0, 140.0];
    assert_eq!(frame(&bench), Some((RepeatBox::Crop, crop)));
    turn(&mut bench, true);
    let by = bench.view().frame_by(RepeatBox::Trim);
    assert_eq!(by, Some((RepeatBox::Trim, [40.0, 30.0, 280.0, 210.0])));

    // Inside the crop box, outside the trim box: a turn of the switch moves nothing the meter holds.
    bench.run("view.page.go", json!({ "page": 1 }));
    turn(&mut bench, false);
    bench.run("repeat.by", json!({ "frame": "trim" }));
    let held = [70.0, 60.0];
    let point_at = |[x, y]: [f64; 2]| json!({ "page": 1, "x": x, "y": y });
    let repeat = |bench: &mut Bench, on: bool| {
        bench.run("repeat.on", json!({ "on": on }));
        bench.session.settle(&bench.jobs);
    };
    bench.run("meter.point", point_at(held));
    repeat(&mut bench, true);
    turn(&mut bench, true);
    turn(&mut bench, false);
    turn(&mut bench, true);
    repeat(&mut bench, false);
    let mark = bench.view().meter().mark.clone();
    assert_eq!(mark, Some(MeterMark::Points(vec![point(held)])));

    // In the bleed box's ring outside the crop box: its place in the trim box's frame stays, not it.
    bench.run("repeat.by", json!({ "frame": "bleed" }));
    bench.run("meter.point", point_at([55.0, 100.0]));
    repeat(&mut bench, true);
    turn(&mut bench, false);
    repeat(&mut bench, false);
    let Some(MeterMark::Points(points)) = bench.view().meter().mark.clone() else {
        panic!("the point's place in the frame: {:?}", bench.view().meter());
    };
    for at in points {
        let inside = (60.0..=260.0).contains(&at.x) && (50.0..=190.0).contains(&at.y);
        assert!(inside, "{at:?}");
    }
}

/// linked windows of one file stand at one user point whichever area each shows, on a page
/// whose crop box is elsewhere too; a pair an extension gives is by the corners of the pages shown.
#[test]
fn linked_windows_stand_at_one_user_point() {
    let folder = Folder::new("area-linked");
    let path = folder.file("sheet.pdf", &marked_sheet_pdf());
    let mut bench = bench_of(&path);
    let (one, two) = (bench.window, bench.session.open_window());
    bench.session.set_area(two, 400.0, 300.0, 1.0);
    bench.run_in(two, "file.open", json!({ "path": path }));
    wish(&mut bench, one, true);
    bench.session.settle(&bench.jobs);
    stand(&mut bench, one, 8.0, SHEET, [130.0, 110.0]);
    stand(&mut bench, two, 8.0, SHEET_CROPS[0], [130.0, 110.0]);
    bench.run_in(one, "view.link", json!({ "window": two.0 }));
    for (leader, page) in [(one, 2), (two, 1), (two, 2), (one, 1)] {
        bench.run_in(leader, "view.page.go", json!({ "page": page }));
        bench.session.settle(&bench.jobs);
        // A page begins at its top, outside the crop box where the whole page is shown.
        let area = if leader == one {
            SHEET
        } else {
            SHEET_CROPS[page - 1]
        };
        stand(&mut bench, leader, 8.0, area, [140.0, 100.0]);
        let here = user_middle(&bench, one, SHEET);
        let there = user_middle(&bench, two, SHEET_CROPS[page - 1]);
        assert_near(here, there, &format!("page {page} led by {leader:?}"));
    }

    // Mirrored left to right, then turned clockwise by a quarter, y down: x, y to −y, −x.
    // Given to either window, for the corner turned is that of the other.
    let shift = [230.0, 220.0];
    let pair = json!({ "page": 0, "shift": shift, "size": 1.0, "zoom": 1.0, "turn": 1, "mirror": true, "points": 0 });
    for (own, other, area) in [(one, two, SHEET_CROPS[0]), (two, one, SHEET)] {
        bench.run_in(one, "view.unlink", json!({}));
        stand(&mut bench, other, 8.0, area, [130.0, 110.0]);
        let link = json!({ "window": other.0, "pair": pair.clone() });
        bench.run_in(own, "view.link", link);
        for (leader, by) in [(other, 24.0), (own, -40.0)] {
            bench.run_in(leader, "view.pan", json!({ "dx": by, "dy": by }));
            bench.session.settle(&bench.jobs);
            let [x, y] = middle(&bench, other);
            let asked = [shift[0] - y, shift[1] - x];
            let what = format!("the pair of {own:?} led by {leader:?}");
            assert_near(middle(&bench, own), asked, &what);
        }
        let told = bench.session.wire_link(own).expect("linked");
        let told = serde_json::to_value(told.windows[0].pair).expect("its JSON");
        assert_eq!(told, pair);
    }
}

/// what goes by the boxes of the page shown goes by the media box with the switch on: an end
/// snaps to the crop box's frame and to the media box's edge, a mode's outlines lie where the page
/// does, and Messages leads to a form outside the crop box.
#[test]
fn what_goes_by_the_page_shown_goes_by_the_media_box() {
    let folder = Folder::new("area-boxes");
    // A `re` of the form that paints nothing has an operand too many: its note leads to the form.
    let mut form =
        b"<< /Type /XObject /Subtype /Form /BBox [0 0 20 10] /Length 41 >>\nstream\n".to_vec();
    form.extend_from_slice(b"0 0 0 1 k 9 0 0 20 10 re n 0 0 20 10 re f\nendstream");
    let page = [
        "/CropBox [50 20 150 80]",
        "<< /XObject << /F 3 0 R >> >>",
        "q 1 0 0 1 60 30 cm /F Do Q q 1 0 0 1 10 40 cm /F Do Q",
    ];
    let pdf = objects_pages_pdf("", vec![form], &[page.map(String::from)]);
    let mut bench = in_hand(bench_of(&folder.file("form.pdf", &pdf)));
    let window = bench.window;
    let places = |bench: &Bench| {
        let notes = bench.session.page_notes(window, 1).expect("the notes");
        let leads = (0..notes.notes().len())
            .find_map(|at| bench.session.note_leads(window, 1, &notes, at))
            .expect("a note");
        let To::Places(places) = leads.to else {
            panic!("the form's places");
        };
        let sides = |of: &PageRect| [of.left, of.bottom, of.right, of.top];
        places.list.iter().map(sides).collect::<Vec<_>>()
    };
    let (inside, outside) = ([60.0, 30.0, 80.0, 40.0], [10.0, 40.0, 30.0, 50.0]);
    assert_eq!(places(&bench), [inside]);
    turn(&mut bench, true);
    assert_eq!(places(&bench), [inside, outside]);

    // The page is 200 × 100; its boxes' left edges, and a place near each with nothing painted.
    for edge in [0.0, 50.0] {
        let place = bench.session.snap_place(window, [edge + 0.2, 75.0], None);
        assert_near(place.expect("an edge").at, [edge, 75.0], "it snaps");
    }
    bench.run("view.wireframe", json!({ "on": true }));
    bench.session.settle(&bench.jobs);
    let wire = bench.session.wire_of(window).flatten().expect("a mode");
    let [a, b, c, d, e, f] = wire.place.matrix(72, 100, [0.0, 0.0]);
    let [x, y] = [50.0, 80.0];
    let at = [a * x + c * y + e, b * x + d * y + f];
    assert_near(at, [50.0, 20.0], "the crop box's corner on the raster");
}

/// the open comment is closed by a turn, the comments themselves stay.
#[test]
fn a_turn_closes_the_open_comment() {
    use crate::Content;
    let folder = Folder::new("area-comment");
    let pdf = ifpdf_view_document::testing::commented_pdf(0, true);
    let mut bench = bench_of(&folder.file("commented.pdf", &pdf));
    // The comments listed, and how many of them are chosen.
    let rows = |bench: &Bench| {
        let id = "view.comments";
        let panel = bench.registrar.find_panel(id).expect("registered");
        let of = crate::PanelView::new(&bench.session, bench.window).of(id);
        let Content::List(rows) = panel.content(&of) else {
            panic!("the drawer is a list");
        };
        let chosen = (rows.iter()).filter_map(|row| match row {
            Content::Row { selected, .. } => Some(*selected),
            _ => None,
        });
        let chosen: Vec<bool> = chosen.collect();
        (
            chosen.len(),
            chosen.iter().filter(|chosen| **chosen).count(),
        )
    };
    let (all, none) = rows(&bench);
    assert!(all > 0 && none == 0);
    for on in [true, false] {
        bench.run("comments.show", json!({ "n": 1 }));
        bench.session.settle(&bench.jobs);
        assert_eq!(rows(&bench), (all, 1));
        turn(&mut bench, on);
        assert_eq!(rows(&bench), (all, 0), "{on}");
    }
}

/// in a document of more pages than are read at once Show Media Box reads no page on the
/// interface's thread: the area turns by itself once a job has read the boxes, before the rest of
/// the information; in a shorter one at once.
#[test]
fn a_long_document_turns_once_its_boxes_are_read() {
    let folder = Folder::new("area-long");
    for (pages, long) in [(AT_ONCE + 1, true), (3, false)] {
        let page = |number| {
            let crop = if number == pages {
                "/CropBox [10 10 100 100]"
            } else {
                ""
            };
            let boxes = format!("/MediaBox [0 0 200 200] {crop}");
            (boxes, "<< >>".to_string(), Vec::new())
        };
        let pdf = boxed_pages_pdf(&(1..=pages).map(page).collect::<Vec<_>>());
        let stub = Stub::new([200.0, 200.0], false);
        let gate = Arc::<Latch>::default();
        let render = Sourced {
            stub: stub.clone(),
            gate: Some(Arc::clone(&gate)),
            order: None,
            values: None,
        };
        // The one worker holds the information, the other does what is asked beside it.
        let mut bench = Bench::new(Arc::new(render), 2);
        bench.session.set_area(bench.window, 400.0, 300.0, 1.0);
        let workers = [0, 1].map(|_| {
            let (hold, held) = std::sync::mpsc::channel::<()>();
            bench.jobs.spawn(crate::jobs::Job::new(move |_| {
                let _ = held.recv();
                Ok(Box::new(()))
            }));
            hold
        });
        bench.open(&folder.file("area.pdf", &pdf));
        let w = bench.window;
        bench.poll_until(|session| {
            session
                .view(w)
                .is_some_and(|view| view.document().is_some())
        });

        wish(&mut bench, w, true);
        assert_eq!(whole(&bench), !long, "{pages} pages: by the command itself");
        if long {
            drop(workers);
            bench.all_sent(&stub);
            assert!(!whole(&bench), "before any poll");
            bench.session.poll(&bench.jobs);
            assert!(whole(&bench), "the information still held");
        }
        gate.open();
    }
}
