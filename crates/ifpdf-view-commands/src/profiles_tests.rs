//! The choice about the embedded profiles of CMYK objects:
//! pages of `testing::fields_pdf` drawn by the engine, read through the commands.

use std::cell::Cell;
use std::collections::BTreeSet;

use ifpdf_view_document::testing::{
    cmyk_profile, converted_pdf, fields_pdf, form, icc_stream, inner_profile_pdf,
    objects_pages_pdf, pale_cmyk_profile,
};
use ifpdf_view_document::{ColorFacts, FileInfo, WalkStop};
use ifpdf_view_drawing::{
    Drawn, EngineRender, ObjectProfiles, OwnColor, PageBoxes, PageNotes, WideColor,
};
use ifpdf_view_extension as wire;
use ifpdf_view_meter::{By, Outcome};
use ifpdf_view_qc::block_sums;

use super::inks::points;
use super::over::pick;
use super::*;
use crate::extension::{Content, ToolView};
use crate::session::meter::METER;
use crate::session::object_profiles::{self, APP_PROFILES, PROFILES_USED};
use crate::session::originals::Original;

/// The color of the fields, as the operators and as the samples have it.
const COLOR: &str = "0.2 0.4 0.6 0.2";
const SAMPLES: [u64; 4] = [51, 102, 153, 51];

/// The engine, its calls counted; `strays`: what it draws with the profiles ignored has another k
/// than asked.
#[derive(Default)]
struct Engine {
    calls: AtomicUsize,
    strays: bool,
}

impl Render for Engine {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        Ok(self.plates_noted(document, request)?.0)
    }

    fn plates_noted(
        &self,
        document: &Document,
        request: &PlatesRequest,
    ) -> Result<(Vec<Tile>, PageNotes), DrawError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let (mut tiles, notes) = EngineRender.plates_noted(document, request)?;
        if self.strays && request.drawn.profiles == ObjectProfiles::Ignored {
            tiles.iter_mut().for_each(|tile| tile.key.k += 1);
        }
        Ok((tiles, notes))
    }

    fn composite(
        &self,
        d: &Document,
        t: &Tile,
        s: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        EngineRender.composite(d, t, s)
    }

    fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        EngineRender.tints(d, equivalent)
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

    fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        EngineRender.boxes(d, page)
    }
}

/// A bench of `render`, `pdf` opened after the setting is `on`.
fn opened(render: &Arc<Engine>, folder: &Folder, pdf: &[u8], on: bool) -> Bench {
    let mut bench = Bench::new(Arc::clone(render) as Arc<dyn Render>, 2);
    points(&mut bench);
    bench.session.set_area(bench.window, 400.0, 300.0, 1.0);
    bench.run(APP_PROFILES.as_str(), json!({ "on": on }));
    bench.open(&folder.file("fields.pdf", pdf));
    bench.session.settle(&bench.jobs);
    bench
}

fn choose(bench: &mut Bench, on: bool) {
    bench.run(PROFILES_USED.as_str(), json!({ "on": on }));
    bench.session.settle(&bench.jobs);
}

/// Holds a point in the middle of the field `at` of `count`.
pub(super) fn hold(bench: &mut Bench, at: usize, count: usize, add: bool) {
    let x = (at as f64 + 0.5) * 200.0 / count as f64;
    let point = json!({ "page": 1, "x": x, "y": 50, "add": add });
    bench.run("meter.point", point);
    bench.session.settle(&bench.jobs);
}

fn process(sums: &std::collections::BTreeMap<String, u64>) -> [u64; 4] {
    ["Cyan", "Magenta", "Yellow", "Black"].map(|ink| sums.get(ink).copied().unwrap_or(0))
}

/// The tiles of page 1 whole at `ppi` under `profiles`, by the engine itself.
fn plates(bench: &Bench, ppi: u32, profiles: ObjectProfiles) -> (Region, Vec<Tile>) {
    let id = bench.view().document().expect("a document");
    let document = &bench.session.documents[&id].document;
    let (width, height) = EngineRender.raster(document, 1, ppi).expect("the raster");
    let region = Region {
        x: 0,
        y: 0,
        width,
        height,
    };
    let kept = ifpdf_view_drawing::Kept::new(document, 1 << 26);
    let drawn = Drawn {
        profiles,
        ..Drawn::default()
    };
    let request = crate::session::schedule::plates_request(
        1,
        ppi,
        region,
        (1, 4),
        &kept,
        drawn,
        Cancel::new(),
    );
    let tiles = EngineRender.plates(document, &request).expect("the plates");
    (region, tiles)
}

/// Test 3: after a switch the held point, the check of total ink coverage and the layers' key an
/// extension keeps its readings by are of the new choice. (The frame held and a piece's key:
/// `held_frame_tests.rs`.)
#[test]
fn a_switch_reaches_every_reading_of_the_page() {
    let folder = Folder::new("profiles-readings");
    let own = cmyk_profile("Shop");
    let pdf = fields_pdf(&[(&own, "")], &[&[&format!("/P0 cs {COLOR} sc")]]);
    let mut bench = opened(&Arc::default(), &folder, &pdf, true);
    let window = bench.window;
    bench.run("coverage.measured", json!({ "on": true }));
    bench.run("check.pick", pick(crate::COVERAGE, true));
    hold(&mut bench, 0, 1, false);
    let key = |bench: &Bench| {
        let query = wire::Query::Layers { window: window.0 };
        match bench.session.answer_for_test(query) {
            wire::Answer::Layers(Some(layers)) => layers.key,
            other => panic!("{other:?}"),
        }
    };
    let mut seen = Vec::new();
    for (on, profiles) in [
        (true, ObjectProfiles::Used),
        (false, ObjectProfiles::Ignored),
    ] {
        choose(&mut bench, on);
        let ppi = bench.session.meter_ppi(window);
        let (region, tiles) = plates(&bench, ppi, profiles);
        let of_tiles: u64 = (tiles[0].plates.iter())
            .map(|plate| u64::from(plate.samples[plate.samples.len() / 2]))
            .sum();
        let reading = bench.view().meter().readings[0].clone();
        assert_eq!(reading.total_sum, of_tiles, "the held point, {on}");
        let most = |cells: &[u16]| cells.iter().copied().max();
        let drawn = most(&block_sums(&tiles, region, 1, &BTreeSet::new()));
        let checked = bench.session.check_cells(window);
        assert_eq!(most(&checked), drawn, "the check, {on}");
        seen.push((of_tiles, drawn, key(&bench)));
    }
    assert!(seen[0].0 != seen[1].0 && seen[0].1 != seen[1].1 && seen[0].2 != seen[1].2);
}

/// Test 4: the switch back draws nothing.
#[test]
fn a_switch_back_draws_nothing() {
    let folder = Folder::new("profiles-back");
    let own = cmyk_profile("Shop");
    let pdf = fields_pdf(&[(&own, "")], &[&[&format!("/P0 cs {COLOR} sc")]]);
    let render = Arc::new(Engine::default());
    let mut bench = opened(&render, &folder, &pdf, true);
    let calls = || render.calls.load(Ordering::SeqCst);
    let shown = |bench: &Bench| bench.view().shown().expect("an image").rgba.clone();
    let (first, before) = (calls(), shown(&bench));
    choose(&mut bench, false);
    let there = calls();
    assert!(there > first && shown(&bench) != before);
    choose(&mut bench, true);
    assert_eq!(calls(), there);
    assert!(shown(&bench) == before);
}

/// What the comparison told of a point on each field in turn, and by which profile.
fn told(bench: &mut Bench, count: usize) -> Vec<(Original, Option<By>)> {
    (0..count)
        .map(|at| {
            hold(bench, at, count, false);
            let original = bench.view().meter().originals[0].clone();
            let by = match bench.session.originals(bench.window).remove(0) {
                Outcome::Converted { by, .. } => Some(by),
                Outcome::Same | Outcome::Mixed => None,
            };
            (original, by)
        })
        .collect()
}

/// Test 6: a point has two numbers only where an object of the file has the second, with the profile
/// that made the first, where it can be told.
#[test]
fn a_point_tells_only_numbers_of_the_file() {
    let folder = Folder::new("profiles-outcomes");
    let (own, pale) = (cmyk_profile("Shop"), pale_cmyk_profile("Pale"));
    let twin = cmyk_profile("Twin");
    let (first, second) = (format!("/P0 cs {COLOR} sc"), format!("/P1 cs {COLOR} sc"));
    let object = |name: &str| Some(By::Object(Some(name.to_string())));

    let pdf = fields_pdf(
        &[(&own, "")],
        &[
            &[&first],
            &[&first, "/Over gs /S cs 0.7 sc"],
            &["/Half gs /P0 cs 0 0 0 0.2 sc"],
            &["0.2 0.5 0.8 rg"],
            &[&format!("{COLOR} k")],
        ],
    );
    let mut bench = opened(&Arc::default(), &folder, &pdf, true);
    let fields = told(&mut bench, 5);
    for (at, spot) in [(0, 0), (1, 179)] {
        let (Original::Told(reading), by) = &fields[at] else {
            panic!("{at}: {:?}", fields[at]);
        };
        assert_eq!(process(&reading.sums), SAMPLES, "{at}");
        assert_eq!(reading.sums.get("Spot").copied().unwrap_or(0), spot, "{at}");
        assert_eq!(*by, object("Shop"), "{at}");
    }
    assert_eq!(fields[2], (Original::Mixed, None), "K under transparency");
    assert_eq!(fields[3], (Original::Same, None), "RGB");
    assert_eq!(fields[4], (Original::Same, None), "untagged");

    let both: &[&[&str]] = &[&[&first], &[&second]];
    let by = |profiles: [&[u8]; 2]| {
        let pdf = fields_pdf(&profiles.map(|profile| (profile, "")), both);
        let mut bench = opened(&Arc::default(), &folder, &pdf, true);
        told(&mut bench, 2)
            .into_iter()
            .map(|(_, by)| by)
            .collect::<Vec<_>>()
    };
    assert_eq!(by([&own, &pale]), [object("Shop"), object("Pale")]);
    assert_eq!(by([&own, &twin]), [Some(By::Unnamed), Some(By::Unnamed)]);

    let strays = Arc::new(Engine {
        strays: true,
        ..Engine::default()
    });
    let pdf = fields_pdf(&[(&own, "")], &[&[&first]]);
    let mut bench = opened(&strays, &folder, &pdf, true);
    assert_eq!(told(&mut bench, 1), [(Original::Same, None)], "another k");
}

/// Test 7: the command, the checkbox, the status and the warning are there by what the file has, not
/// by the choice: not for the simulation profile alone nor for a soft mask's, both ways opened; for
/// the profile of a group's space by the engine's answer, after the switch too. A space with a range
/// of its own is converted all the same, and the list says so.
#[test]
fn the_choice_is_there_for_a_profile_that_converts() {
    let folder = Folder::new("profiles-rule");
    let own = cmyk_profile("Shop");
    let field = format!("/P0 cs {COLOR} sc");
    // Whether the command is on; the checkbox; the status; the warnings.
    let there = |bench: &Bench| {
        let (session, window) = (&bench.session, bench.window);
        (
            session.command_available(window, PROFILES_USED.as_str()),
            session.profiles_told(window).map(|told| told.used),
            session.profiles_status(window).is_some(),
            session.profile_remarks(window).len(),
        )
    };
    for (name, pdf) in [
        ("the simulation profile", &converted_pdf(&own)),
        ("a soft mask", &inner_profile_pdf(&own, true)),
    ] {
        for on in [true, false] {
            let bench = opened(&Arc::default(), &folder, pdf, on);
            assert_eq!(there(&bench), (false, None, false, 0), "{name}, {on}");
        }
    }
    let group = inner_profile_pdf(&own, false);
    let mut bench = opened(&Arc::default(), &folder, &group, true);
    assert_eq!(there(&bench), (true, Some(true), false, 1), "a group");
    // Before the engine answers under the new choice, too: the checkbox stays under the pointer.
    bench.run(PROFILES_USED.as_str(), json!({ "on": false }));
    assert_eq!(there(&bench), (true, Some(false), true, 0), "a group");
    bench.session.settle(&bench.jobs);
    assert_eq!(there(&bench), (true, Some(false), true, 0), "a group");

    let ranged = fields_pdf(&[(&own, "/Range [0 0.9 0 1 0 1 0 1]")], &[&[&field]]);
    for (pdf, converted) in [
        (&ranged, true),
        (&fields_pdf(&[(&own, "")], &[&[&field]]), false),
    ] {
        let bench = opened(&Arc::default(), &folder, pdf, false);
        let told = bench.session.profiles_told(bench.window).expect("a list");
        let states: Vec<_> = told
            .listed
            .iter()
            .flatten()
            .map(|of| of.converted)
            .collect();
        assert_eq!(states, [converted]);
    }
}

/// a profile the walk alone finds stands with all its pages
/// and its black, and one that the information, the walk and the drawing all tell of stands once. So
/// does one the walk does not read, longer than its header says, but the engine converts by.
#[test]
fn a_profile_of_the_walk_stands_once() {
    let folder = Folder::new("profiles-walk");
    let own = cmyk_profile("Shop");
    let longer = [&own[..], &[0; 4]].concat();
    let objects = |own: &[u8]| {
        let group = "/Group << /S /Transparency /I true /CS [/ICCBased 3 0 R] >>";
        vec![
            icc_stream(own),
            form(group, "<< >>", "0 0 0 1 k 0 0 200 100 re f"),
        ]
    };
    let resources = "<< /ColorSpace << /P0 [/ICCBased 3 0 R] >> /XObject << /F 4 0 R >> >>";
    let page = |content: &str| ["", resources, content].map(String::from);
    let object = format!("/P0 cs {COLOR} sc 0 0 9 9 re f");
    for (own, first, by_info) in [
        (&own, "/F Do", false),
        (&own, &*format!("/F Do {object}"), true),
        (&longer, "/F Do", false),
        (&longer, &*format!("/F Do {object}"), true),
    ] {
        let pages = [page(first), page("/F Do"), page("/F Do")];
        let pdf = objects_pages_pdf("", objects(own), &pages);
        let mut bench = opened(&Arc::default(), &folder, &pdf, true);
        let window = bench.window;
        bench.poll_until(|session| session.walked(window));
        let [of] = bench.session.converting(window) else {
            panic!("one profile: {:?}", bench.session.converting(window));
        };
        assert_eq!((of.pages.as_slice(), of.by_info), (&[[1, 3]][..], by_info));
        assert_eq!(of.description.as_deref(), Some("Shop"));
        let known = by_info || *own != longer;
        assert_eq!(of.black.is_some(), known, "its bytes are known");
        assert!(bench.session.unread_profiles(window).is_empty());
    }
}

/// The profiles the walk of a hostile file found: no more than 16 are tried, the pages of the others
/// are told as not checked; the reading ends where it is stopped, not where the walk gives way; and the
/// walk keeps their bytes, by which they are read again under a given profile.
#[test]
fn the_reading_of_the_walks_profiles_is_bounded_and_stopped() {
    const COUNT: usize = 18;
    let objects = (0..COUNT).map(|at| icc_stream(&cmyk_profile(&format!("Shop {at}"))));
    let page = |at: usize| {
        let spot = format!(
            "<< /ColorSpace << /S [/Separation /Spot [/ICCBased {} 0 R] << /FunctionType 2 \
             /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0.6 0.9 0] /N 1 >>] >> >>",
            3 + at
        );
        [String::new(), spot, "/S cs 1 scn 0 0 60 60 re f".into()]
    };
    let pages: Vec<_> = (0..COUNT).map(page).collect();
    let document = Document::open(objects_pages_pdf("", objects.collect(), &pages));
    let document = document.expect("the file opens");
    let info = document.info(&Cancel::new());
    let walk = document.color_walk(&info).expect("a report");
    let ended = Mutex::new(Vec::new());
    walk.walk(walk.chosen(), 2, &WalkStop::default(), &|page, end| {
        ended.lock().expect("no panic").push((page, end));
    });
    let ended = ended.into_inner().expect("no panic");
    let facts = ColorFacts::of(ended.iter().map(|(page, end)| (*page, end)));
    let read =
        |stopped: &dyn Fn() -> bool| object_profiles::walked(&document, &walk, &facts, stopped);
    let held = || {
        let kept = facts
            .profiles()
            .map(|(of, _)| walk.profile_bytes(&of.sha256));
        kept.flatten().count()
    };

    // Closed while they are read, after the second.
    let asked = Cell::new(0);
    let closed = || {
        asked.set(asked.get() + 1);
        asked.get() > 2
    };
    assert!(read(&closed).is_none());
    assert_eq!(held(), COUNT);

    let stop = WalkStop::default();
    stop.give_way();
    let found = read(&|| stop.is_stopped()).expect("a walk that gives way goes on");
    assert_eq!(found.list.len(), 16);
    let unchecked = ifpdf_view_document::NotRead::Unchecked;
    assert!(found.unread.iter().all(|(of, _)| of.cause == unchecked));
    let unread = found.unread.iter().flat_map(|(_, pages)| pages);
    assert_eq!(unread.map(|[first, last]| last - first + 1).sum::<u32>(), 2);
    assert_eq!(held(), COUNT, "read again under another simulation profile");
    stop.stop();
    assert!(read(&|| stop.is_stopped()).is_none());
}

/// A profile the walk did not read, here one of another size than its header says, is told as such:
/// in Messages, by an entry with the cause in Document and by the choice about it, never as a file
/// without profiles.
#[test]
fn a_profile_not_read_is_not_the_absence_of_profiles() {
    let folder = Folder::new("profiles-not-read");
    let mut damaged = cmyk_profile("Shop");
    damaged.extend([0; 4]);
    let objects = vec![
        icc_stream(&damaged),
        form(
            "/Group << /S /Transparency /I true /CS [/ICCBased 3 0 R] >>",
            "<< >>",
            "0 0 0 1 k 0 0 200 100 re f",
        ),
    ];
    let resources = "<< /XObject << /F 4 0 R >> >>";
    let pages = ["0 0 0 1 k 0 0 9 9 re f", "/F Do"]
        .map(|content| ["", resources, content].map(String::from));
    let stub = Stub::inks();
    let render = Arc::new(super::inks::Edited {
        stub: stub.clone(),
        edit: Box::new(|_| ()),
    });
    let mut bench = Bench::new(render, 2);
    bench.session.set_rest(Duration::from_millis(20));
    bench.open(&folder.file("damaged.pdf", &objects_pages_pdf("", objects, &pages)));
    bench.drain(&stub);
    let window = bench.window;
    bench.poll_until(|session| session.walked(window));

    assert!(bench.session.converting(window).is_empty());
    let texts = bench.registrar.text_tables();
    let said: Vec<_> = (bench.session.profile_remarks(window).iter())
        .map(|remark| remark.text.words(Some(texts), &crate::Language::ENGLISH))
        .collect();
    assert_eq!(
        said,
        [
            "Page 2 may use embedded CMYK profiles that were not read: too large, too many or damaged. \
          Colors with them may be converted."
        ]
    );
    let told = bench.session.profiles_told(window).expect("a list");
    assert_eq!(told.others, []);
    let unread: Vec<_> = (told.unread.iter())
        .map(|of| (of.cause, of.pages.as_slice()))
        .collect();
    assert_eq!(unread, [("damaged", &[[2, 2]][..])]);
    let rows = |bench: &Bench| {
        let lines = bench.panel(window, crate::DOCUMENT);
        let from = (lines.iter()).position(|line| line.starts_with("Profiles of objects"));
        lines[from.expect("the profiles")..].to_vec()
    };
    let rows_of = |mark: &str, state: &str| {
        [
            "Profiles of objects (1)",
            &format!("{mark} Use embedded profiles of CMYK objects"),
            "-",
            "  Not read: damaged",
            state,
            "page 2",
        ]
        .map(String::from)
        .to_vec()
    };
    assert_eq!(rows(&bench), rows_of("[x]", "! May be converted"));
    bench.run(PROFILES_USED.as_str(), json!({ "on": false }));
    assert_eq!(rows(&bench), rows_of("[ ]", "Ignored"));
    assert!(bench.session.profile_remarks(window).is_empty());
    assert!(bench.session.profiles_status(window).is_some());
}

/// The command on a file whose information was not read, the gathering failed or its report refused:
/// it says so, and does not say that the file has no such profile.
#[test]
fn unread_information_is_not_the_absence_of_profiles() {
    let folder = Folder::new("profiles-unread");
    let pdf = fields_pdf(&[], &[&["0 0 0 1 k"]]);
    let answer = |edit: fn(&mut FileInfo)| {
        let stub = Stub::inks();
        let render = Arc::new(super::inks::Edited {
            stub: stub.clone(),
            edit: Box::new(edit),
        });
        let mut bench = Bench::new(render, 2);
        bench.open(&folder.file("unread.pdf", &pdf));
        bench.drain(&stub);
        let answer = bench.try_run(PROFILES_USED.as_str(), json!({}));
        answer.expect_err("no profile is known").code
    };
    assert_eq!(answer(|_| ()), "profiles.none");
    assert_eq!(answer(|_| panic!("a failed gathering")), "info.read");
    let refused = |info: &mut FileInfo| {
        info.report = Err(ifpdf_view_document::Refused {
            code: "pdf.malformed".to_string(),
            message: "a refused report".to_string(),
        });
    };
    assert_eq!(answer(refused), "info.read");
}

/// Test 9: a document opens by the setting; the choice after that is the window's, kept where the
/// document is made anew and unknown to another window with it.
#[test]
fn the_choice_is_the_windows() {
    let folder = Folder::new("profiles-window");
    let own = cmyk_profile("Shop");
    let pdf = fields_pdf(&[(&own, "")], &[&[&format!("/P0 cs {COLOR} sc")]]);
    let mut bench = opened(&Arc::default(), &folder, &pdf, false);
    assert_eq!(bench.view().profiles(), ObjectProfiles::Ignored);
    let two = bench.session.open_window();
    let path = Folder::path("profiles-window").join("fields.pdf");
    bench.run_in(two, "file.open", json!({ "path": path.to_str().unwrap() }));
    bench.session.settle(&bench.jobs);
    choose(&mut bench, true);
    assert_eq!(bench.view().profiles(), ObjectProfiles::Used);
    let other = bench.session.views.remove(&two).expect("a view");
    assert_eq!(other.profiles(), ObjectProfiles::Ignored);
    let anew = other.made_anew(bench.view());
    assert_eq!(anew.profiles(), ObjectProfiles::Used);
}

/// An extension of this test's whose tool shows columns in its pop-up.
struct Columns;

impl wire::Guest for Columns {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: "columns".to_string(),
                name: "tool-columns-tool".to_string(),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "tool-columns-tool = Columns\n    .description = Columns.\n".to_string(),
            }],
            tools: vec![wire::ToolDecl {
                id: "columns.tool".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let cells = ["1", "2"].map(|text| wire::Text::Plain(text.to_string()));
        Ok(match request {
            wire::Request::Popup { .. } => wire::Response::Popup(Some(wire::Popup {
                rows: wire::Content::Cells(cells.to_vec()),
                width: 100.0,
                target: [0.0; 4],
                clear: Vec::new(),
            })),
            _ => wire::Response::Done,
        })
    }
}

/// The cells of a pop-up: each row's texts, and whether the first is dim.
fn cells(bench: &Bench, content: &Content, out: &mut Vec<(Vec<String>, bool)>) {
    match content {
        Content::List(items) | Content::Row { items, .. } => {
            items.iter().for_each(|item| cells(bench, item, out));
        }
        Content::Cells { texts, original } => {
            let tables = bench.registrar.text_tables();
            let line = |text: &crate::Text| {
                crate::panels::lines(tables, &Content::Label(text.clone())).concat()
            };
            out.push((texts.iter().map(line).collect(), *original));
        }
        _ => {}
    }
}

/// Test 10: the columns of the pop-up, the dim one the Original's of a single held converted point
/// alone: not of a mixed one, of several, of a point in the hand after it, of another tool's.
#[test]
fn the_dim_column_is_the_originals() {
    let folder = Folder::new("profiles-popup");
    let own = cmyk_profile("Shop");
    let pdf = fields_pdf(
        &[(&own, "")],
        &[
            &[&format!("/P0 cs {COLOR} sc")],
            &["/Half gs /P0 cs 0 0 0 0.2 sc"],
        ],
    );
    let mut bench = opened(&Arc::default(), &folder, &pdf, true);
    (bench.registrar.guest_module(Arc::new(|| Box::new(Columns)))).expect("it registers");
    points(&mut bench);
    bench.run("tool.pick", json!({ "id": METER }));
    let rows = |bench: &Bench, tool: &str| {
        let tool = bench.registrar.make_tool(tool).expect("the tool");
        let popup = tool.popup(&ToolView::new(&bench.session, bench.window));
        let mut out = Vec::new();
        cells(bench, &popup.expect("a pop-up").rows, &mut out);
        out
    };
    // The head, the count of the columns, whether every row's first or none is dim.
    let shape = |rows: &[(Vec<String>, bool)]| {
        let dim = rows[0].1;
        assert!(rows.iter().all(|row| row.1 == dim), "{rows:?}");
        assert!(rows.iter().all(|row| row.0.len() == rows[0].0.len()));
        (rows[0].0.join("|"), dim)
    };
    hold(&mut bench, 0, 2, false);
    let converted = rows(&bench, METER);
    assert_eq!(shape(&converted), ("Original|Converted".to_string(), true));
    let cyan = &converted[1].0;
    assert_eq!(cyan[0], "20.0", "the file's");
    assert_ne!(cyan[1], cyan[0], "the picture's");
    let other = rows(&bench, "columns.tool");
    assert_eq!(other, [(vec!["1".to_string(), "2".to_string()], false)]);

    let dragged = json!({ "at": { "page": 1, "x": 50.0, "y": 40.0 } });
    bench.run("meter.live", dragged);
    assert!(
        rows(&bench, METER)
            .iter()
            .all(|row| !row.1 && row.0.len() == 1)
    );
    bench.run("meter.live", json!({}));

    hold(&mut bench, 1, 2, false);
    assert!(
        rows(&bench, METER)
            .iter()
            .all(|row| !row.1 && row.0.len() == 1)
    );
    hold(&mut bench, 0, 2, true);
    let two = shape(&rows(&bench, METER));
    assert_eq!(two, ("1|2".to_string(), false));

    hold(&mut bench, 0, 2, false);
    bench.run("check.pick", pick(crate::FLEXO, true));
    bench.session.settle(&bench.jobs);
    let print = shape(&rows(&bench, METER));
    assert_eq!(print, ("Original|Converted|Print".to_string(), true));
}
