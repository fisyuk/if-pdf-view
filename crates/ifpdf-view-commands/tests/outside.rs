//! Outside extensions as a program's own loader brings them: guests
//! known by their JSON alone (`crossing`), registered by `guest_loaded`, with no loader here.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{
    AbsentRow, Action, Availability, Content, Error, Extension, GuestMaker, HAND, Icon, Invocation,
    Language, Origin, Refused, Registrar, RunContext, Session, SettingsTab, Source, Text, TextKey,
    Unavailable, ViewExtension, WindowId, ZOOM_IN,
};
use ifpdf_view_drawing::Tile;
use ifpdf_view_extension as wire;
use serde_json::{Value, json};

mod crossing;

mod sheet;

/// A folder of a test's own, gone with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("ifpdf-view-outside-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("a scratch folder");
        Folder(folder)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).expect("the file is written");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A session of `r`'s points and one window.
struct Bench {
    r: Registrar,
    session: Session,
    window: WindowId,
    jobs: Jobs,
}

impl Bench {
    fn new(r: Registrar) -> Bench {
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        session.set_area(window, 800.0, 600.0, 1.0);
        Bench {
            r,
            session,
            window,
            jobs: Jobs::new(2, None),
        }
    }

    fn run(&mut self, id: &str, settings: Value) -> Result<Value, Error> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.r.registry().run_json(&mut cx, id, settings)
    }

    /// Opens the file and polls until nothing runs.
    fn open(&mut self, path: &Path) {
        let source = Source::Path(path.to_path_buf());
        self.session.open(self.window, source, &self.jobs);
        let start = Instant::now();
        self.session.poll(&self.jobs);
        while self.session.busy() {
            assert!(start.elapsed() < Duration::from_secs(60), "it is drawn");
            std::thread::yield_now();
            self.session.poll(&self.jobs);
        }
        let message = self.session.view(self.window).and_then(|v| v.message());
        assert_eq!(message, None);
    }

    fn words(&self, text: &Text) -> String {
        let get = |key: &TextKey, args: &[(&'static str, String)]| {
            let text = (self.r.text_tables()).get(&Language::ENGLISH, key, args);
            text.unwrap_or_else(|| format!("?{key:?}"))
        };
        match text {
            Text::Key(key) => get(key, &[]),
            Text::Message { key, args } => get(key, args),
            Text::Plain(text) => text.clone(),
            Text::Join(texts) => texts.iter().map(|text| self.words(text)).collect(),
        }
    }

    /// What Settings shows under "Other extensions", row by row: the words, of a switch whether it
    /// is on and whether it works, of a button whether it works.
    fn others(&self) -> Vec<(String, Vec<bool>)> {
        let tab = self.session.settings_content(SettingsTab::Extensions, None);
        let rows = match tab {
            Content::List(mut tab) => tab.pop(),
            other => panic!("{other:?}"),
        };
        let Some(Content::List(rows)) = rows else {
            panic!("the tab's rows: {rows:?}");
        };
        let title = Text::Key(TextKey::message("settings-extensions-other"));
        (rows.iter())
            .skip_while(|row| !matches!(row, Content::Part { text, .. } if *text == title))
            .filter_map(|row| match row {
                Content::Row { items, .. } => items.last(),
                _ => None,
            })
            .map(|shown| match shown {
                Content::Toggle {
                    label, on, enabled, ..
                } => (self.words(label), vec![*on, *enabled]),
                Content::Button { label, enabled, .. } => (self.words(label), vec![*enabled]),
                Content::Label(text) => (self.words(text), Vec::new()),
                other => panic!("{other:?}"),
            })
            .collect()
    }
}

fn view() -> Registrar {
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View registers");
    r
}

/// The sample's reader of its sheet, one instance a file.
struct Sheets(sheet::Reader);

impl wire::Guest for Sheets {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: "sample".to_string(),
                version: "1.0".to_string(),
                ..Default::default()
            },
            formats: vec![sheet::declaration()],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        (self.0.answer(reach, &request)).unwrap_or(Ok(wire::Response::Done))
    }
}

/// a file by an outside reader has the tiles it has by the same reader built in, and
/// a key of its own in the disk store for each component, so that no version of an extension is
/// given another's tiles.
#[test]
fn a_file_by_an_outside_guest() {
    const SIZE: [u32; 2] = [60, 40];
    let ink = |name: &str, cmyk| wire::SheetInk {
        name: name.to_string(),
        cmyk,
    };
    let sheets = wire::Sheets {
        pages: vec![wire::Sheet {
            name: None,
            size: SIZE.map(f64::from),
            bleed: None,
            trim: None,
            inks: vec![0, 1],
            anchor: [0.0; 2],
        }],
        inks: vec![
            ink("Magenta", None),
            ink("Varnish", Some([0, 500, 1000, 0])),
        ],
        about: None,
    };
    let samples = SIZE[0] * SIZE[1];
    let plates = [3, 7].map(|step| (0..samples).map(|at| (at * step % 256) as u8).collect());
    let folder = Folder::new("sheet");
    let file = folder.file("a.sheet", &sheet::write(&sheets, &[SIZE], &plates));

    let drawn = |origin: Origin, component: [u8; 32]| -> Vec<Arc<Tile>> {
        let make: GuestMaker =
            Arc::new(move || crossing::of(origin, Box::new(Sheets(sheet::Reader::default()))));
        let mut r = view();
        match origin {
            Origin::Outside => r.guest_loaded(make(), make, component),
            _ => r.guest_made(origin, make),
        }
        .expect("the reader registers");
        let mut bench = Bench::new(r);
        bench.open(&file);
        let view = bench.session.view(bench.window).expect("the window");
        let mut tiles: Vec<_> = (view.held_tiles().iter())
            .filter(|tile| tile.key.ppi == view.ppi())
            .cloned()
            .collect();
        tiles.sort_by_key(|tile| (tile.key.row, tile.key.column));
        assert!(!tiles.is_empty(), "the page is drawn");
        tiles
    };
    let built_in = drawn(Origin::BuiltIn, [0; 32]);
    let outside = [[1; 32], [2; 32]].map(|component| drawn(Origin::Outside, component));
    let plates = |tiles: &[Arc<Tile>]| -> Vec<_> {
        (tiles.iter())
            .flat_map(|tile| tile.plates.iter().map(move |plate| (tile.region, plate)))
            .map(|(at, plate)| (at, plate.name.clone(), plate.equivalent, &plate.samples))
            .map(|(at, name, equivalent, samples)| (at, name, equivalent, samples.to_vec()))
            .collect()
    };
    for tiles in &outside {
        assert!(plates(tiles) == plates(&built_in), "the same tiles");
    }
    let [one, other] = outside.each_ref().map(|tiles| tiles[0].key.hash);
    let own = built_in[0].key.hash;
    assert!(
        one != other && one != own && other != own,
        "one key of two readers"
    );
}

/// An outside extension of a tool and a command, which notes what View asks it.
struct Selling(Arc<Mutex<Vec<wire::Request>>>);

impl wire::Guest for Selling {
    fn declare(&self) -> wire::Declaration {
        let table = |language: &str, name: &str, about: &str| wire::TextTable {
            language: language.to_string(),
            ftl: format!("out-name = {name}\nout-about = {about}\n"),
        };
        wire::Declaration {
            about: wire::About {
                id: "out".to_string(),
                version: "1.2".to_string(),
                author: "Acme".to_string(),
                name: "out-name".to_string(),
                about: "out-about".to_string(),
            },
            commands: vec![wire::CommandDecl {
                id: "out.sell".to_string(),
                settings: json!({ "type": "object" }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            tools: vec![wire::ToolDecl {
                id: "out.dot".to_string(),
                ..Default::default()
            }],
            texts: vec![
                table("en", "Out", "Sells outside"),
                table("ru", "Вне", "Продаёт снаружи"),
            ],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let runs = matches!(request, wire::Request::Run { .. });
        self.0.lock().unwrap().push(request);
        Ok(match runs {
            true => wire::Response::Output(json!({ "sold": 1 })),
            false => wire::Response::Done,
        })
    }
}

/// A module that brings the words of what is held back.
struct Shelves;

impl Extension for Shelves {
    fn name(&self) -> &'static str {
        "shelves"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.texts(
            Language::ENGLISH,
            "shelves-held = On shelf { $shelf }\nshelves-take = Take It\n",
        )?;
        r.texts(
            Language::RUSSIAN,
            "shelves-held = На полке { $shelf }\nshelves-take = Взять\n",
        )
    }
}

fn on_shelf(shelf: &str) -> Text {
    Text::Message {
        key: TextKey::message("shelves-held"),
        args: vec![("shelf", shelf.to_string())],
    }
}

/// Holds `out` back at every odd revision.
#[derive(Default)]
struct Holding(AtomicU64);

impl Availability for Holding {
    fn unavailable(&self, id: &str) -> Option<Unavailable> {
        let held = id == "out" && self.revision() % 2 == 1;
        held.then(|| Unavailable {
            reason: on_shelf("4"),
            more: None,
            action: Some(Action {
                label: Text::Key(TextKey::message("shelves-take")),
                run: Invocation::bare(ZOOM_IN.as_str()),
            }),
        })
    }

    fn absent(&self) -> Vec<AbsentRow> {
        Vec::new()
    }

    fn revision(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// an outside extension the program's provider holds back gives way as a module's
/// does, told in the provider's words, and works again once let go; one refused by the program's
/// loader is told in the module's words too.
#[test]
fn held_back_and_back_again() {
    let asked = Arc::<Mutex<Vec<wire::Request>>>::default();
    let log = Arc::clone(&asked);
    let make: GuestMaker =
        Arc::new(move || crossing::of(Origin::Outside, Box::new(Selling(Arc::clone(&log)))));
    let mut r = view();
    r.add(&Shelves).expect("the module registers");
    (r.guest_loaded(make(), make, [1; 32])).expect("the outside one registers");
    r.refused(Refused {
        name: "Late".to_string(),
        version: Some("3.0".to_string()),
        author: Some("Else".to_string()),
        reason: on_shelf("9"),
    });
    let holding = Arc::new(Holding::default());
    r.availability(holding.clone()).expect("the first");
    let mut bench = Bench::new(r);
    let folder = Folder::new("held");
    let page = ("<< >>".to_string(), Vec::new());
    let pdf = folder.file(
        "a.pdf",
        &ifpdf_view_document::testing::pages_pdf(60.0, 40.0, &[page]),
    );
    let pick = json!({ "id": "out.dot" });
    // Whether a file opened is told the guest.
    let told = |bench: &mut Bench| {
        asked.lock().unwrap().clear();
        bench.open(&pdf);
        let asked = asked.lock().unwrap();
        (asked.iter()).any(|request| matches!(request, wire::Request::Opened { .. }))
    };
    let row = |words: &str, state: &[bool]| (words.to_string(), state.to_vec());
    let late = [
        row("Late  ·  3.0  ·  Else", &[false, false]),
        row("On shelf 9", &[]),
    ];
    let name = "Out  ·  1.2  ·  Acme";
    let works = [row(name, &[true, true]), row("Sells outside", &[])];
    let works = [&works[..], &late].concat();

    (bench.run("tool.pick", pick.clone())).expect("its tool");
    assert!(told(&mut bench), "the window's news reaches it");
    assert_eq!(bench.others(), works);

    holding.0.fetch_add(1, Ordering::SeqCst);
    assert!(bench.session.poll(&bench.jobs), "shown anew");
    assert_eq!(bench.session.tool(bench.window), Some(HAND));
    let refused = (bench.run("out.sell", json!({}))).expect_err("it cannot be used");
    assert_eq!(refused.code, "extension.unavailable");
    let words = ["en", "ru"].map(|tag| bench.r.text_tables().error(&Language::new(tag), &refused));
    assert_eq!(words, ["On shelf 4", "На полке 4"]);
    let held = [
        row(name, &[false, false]),
        row("On shelf 4", &[]),
        row("Take It", &[true]),
    ];
    assert_eq!(bench.others(), [&held[..], &late].concat());
    assert!(!told(&mut bench), "the window's news reaches it no more");

    holding.0.fetch_add(1, Ordering::SeqCst);
    bench.session.poll(&bench.jobs);
    assert_eq!(
        bench.run("out.sell", json!({})),
        Ok(json!({ "sold": 1 })),
        "its command"
    );
    bench.run("tool.pick", pick).expect("its tool again");
    assert_eq!(bench.session.tool(bench.window), Some("out.dot"));
    assert_eq!(bench.others(), works);
}

/// The icon of a refused extension is not looked for by its name, a word of its folder: named by
/// the id of a built-in one, its row has none, and the built-in one's row keeps its own.
#[test]
fn a_refused_extension_named_as_a_built_in_one() {
    const TAKEN: &str = "view.barcodes";
    // The icons of the tab's extensions beside the words of their rows' first line.
    let icons = |r: Registrar| -> Vec<(String, Icon)> {
        let bench = Bench::new(r);
        let tab = (bench.session).settings_content(SettingsTab::Extensions, None);
        let Content::List(tab) = tab else {
            panic!("{tab:?}");
        };
        let Some(Content::List(rows)) = tab.last() else {
            panic!("{tab:?}");
        };
        (rows.iter())
            .filter_map(|row| match row {
                Content::Row { items, .. } => match &items[..] {
                    [Content::Mark { icon, .. }, Content::Toggle { label, .. }] => {
                        Some((bench.words(label), *icon))
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect()
    };
    let own = icons(view());
    let barcodes =
        |(name, icon): &(String, Icon)| name.starts_with("Barcodes") && *icon != Icon::NONE;
    assert!(own.iter().any(barcodes), "{own:?}");
    let mut r = view();
    r.refused(Refused {
        name: TAKEN.to_string(),
        version: None,
        author: None,
        reason: Text::Plain("Broken".to_string()),
    });
    assert_eq!(
        icons(r),
        [own, vec![(TAKEN.to_string(), Icon::NONE)]].concat()
    );
}
