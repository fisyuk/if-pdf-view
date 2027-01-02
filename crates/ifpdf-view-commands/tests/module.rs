//! A module's extensions: a small module written with
//! public items alone, registered beside View or in the place of a built-in extension left out.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{
    AbsentRow, Action, Arrangement, Availability, BUILT_IN, CanvasAt, CanvasPart, CanvasParts,
    Command, CommandId, Content, EntryRow, EntryTabs, Error, Extension, Gray, GuestMaker, HAND,
    Invocation, Language, NoOutput, NoSettings, Origin, OwnPart, PanelCanvas, PanelView, Registrar,
    RunContext, Session, SettingsTab, Spec, Text, TextKey, ToolView, Unavailable, ViewExtension,
    ViewKind, ViewWithout, WindowId, WindowRequest, ZOOM_IN, visible_sections,
};
use ifpdf_view_extension as wire;
use ifpdf_view_extension::canvas::{self, Act, Area, Canvas, Layer, Named, Part, Place, Rect};
use serde_json::{Value, json};

mod counting;
use counting::{Count, Trial};

/// The module's texts: an argument `shelf` that no table of View's has, and a code of its own.
const ENGLISH: &str = "shop-name = Shop\nshop-about = Sells sizes\nshop-shelf = Shelf { $shelf }\npanel-shop-shelf = Shelves\n\
    error-shop-closed = Closed on shelf { $shelf }\nerror-shop-too-big = Too big for shelf { $shelf }\n";
const RUSSIAN: &str = "shop-name = Лавка\nshop-about = Продаёт размеры\n\
    shop-shelf = Полка { $shelf }\npanel-shop-shelf = Полки\nerror-shop-closed = Закрыто на полке { $shelf }\n\
    error-shop-too-big = Не влезает на полку { $shelf }\n";

fn message(key: &str, name: &str, value: &str) -> wire::Text {
    wire::Text::Message {
        key: key.to_string(),
        args: vec![(name.to_string(), value.to_string())],
    }
}

/// The module's guest: it answers as its declaration's commands, panels and sizes need.
struct Shop(wire::Declaration);

/// The id of a size given by a module that asks for the sizes given while it is asked for its own.
const STRAYS: &str = "stray";

/// A module's table: one tab of one size, its name of the module's own message.
fn sizes(id: &str) -> wire::SizeTable {
    let size = wire::GivenSize {
        id: format!("{id}-size"),
        name: message("shop-shelf", "shelf", "9"),
        size: wire::SizeValue::Mm(4.0),
        estimate: wire::Estimate::Both,
        measured: wire::Text::Key("shop-name".to_string()),
        about: Vec::new(),
    };
    let tab = wire::SizeTab {
        id: id.to_string(),
        name: wire::Text::Key("shop-name".to_string()),
        choose: wire::Invocation {
            id: "shop.choose".to_string(),
            settings: json!({}),
        },
        rows: vec![size],
    };
    wire::SizeTable {
        tabs: vec![tab],
        chosen: 0,
    }
}

impl wire::Guest for Shop {
    fn declare(&self) -> wire::Declaration {
        self.0.clone()
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        use wire::{Request, Response};
        Ok(match request {
            Request::Run { command, .. } if command == "shop.close" => {
                return Err(wire::Failure::new("shop.closed").arg("shelf", 3));
            }
            Request::Run { command, .. } if command == "shop.refuse" => {
                return Err(wire::Failure::new("command.settings")
                    .arg("id", command)
                    .arg("reason", "not today"));
            }
            Request::Run {
                command, settings, ..
            } if command == "shop.fail" => {
                let key = settings["key"].as_str().unwrap_or_default();
                return Err(wire::Failure::new(key).arg("shelf", 3));
            }
            Request::Run { command, .. } if command == "shop.kept" => {
                match reach.ask(wire::Query::Settings)? {
                    wire::Answer::Settings(kept) => Response::Output(kept),
                    _ => Response::Output(json!({})),
                }
            }
            Request::Run { .. } => Response::Output(json!({})),
            Request::Sizes => {
                if self.0.about.id == STRAYS {
                    // Whatever it is told, it answers as if nothing were wrong.
                    let _ = reach.ask(wire::Query::Sizes);
                }
                Response::Sizes(sizes(&self.0.about.id))
            }
            Request::Panel { .. } => Response::Content(Some(wire::Content::Label(message(
                "shop-shelf",
                "shelf",
                "7",
            )))),
            Request::Plan { .. } => Response::Plan(None),
            _ => Response::Done,
        })
    }
}

/// A declaration of the module's extension `id`.
fn shop(id: &str) -> wire::Declaration {
    let table = |language: &str, ftl: &str| wire::TextTable {
        language: language.to_string(),
        ftl: ftl.to_string(),
    };
    wire::Declaration {
        about: wire::About {
            id: id.to_string(),
            version: "2.0".to_string(),
            author: "The Shop".to_string(),
            name: "shop-name".to_string(),
            about: "shop-about".to_string(),
        },
        texts: vec![table("en", ENGLISH), table("ru", RUSSIAN)],
        ..Default::default()
    }
}

/// One that gives sizes.
fn giving(id: &str) -> wire::Declaration {
    wire::Declaration {
        sizes: true,
        ..shop(id)
    }
}

fn command(id: &str) -> wire::CommandDecl {
    wire::CommandDecl {
        id: id.to_string(),
        settings: json!({ "type": "object" }),
        output: json!({ "type": "object" }),
        menu: None,
        chord: None,
        toolbar: None,
        mcp: false,
        ..Default::default()
    }
}

fn tool(id: &str) -> wire::ToolDecl {
    wire::ToolDecl {
        id: id.to_string(),
        ..Default::default()
    }
}

fn check(id: &str) -> wire::CheckDecl {
    wire::CheckDecl {
        id: id.to_string(),
        group: wire::CheckGroup::Find,
        icon: wire::Icon::default(),
        tool: None,
    }
}

fn panel(id: &str) -> wire::PanelDecl {
    wire::PanelDecl {
        id: id.to_string(),
        place: wire::PanelPlace::Side,
        contexts: Vec::new(),
        full_mode: false,
        title: "panel-shop-shelf".to_string(),
        window: None,
    }
}

fn place(point: wire::PlacePoint, id: &str, after: &str) -> wire::Place {
    wire::Place {
        point,
        id: id.to_string(),
        after: after.to_string(),
    }
}

fn maker(declaration: &wire::Declaration) -> GuestMaker {
    let declaration = declaration.clone();
    Arc::new(move || Box::new(Shop(declaration.clone())))
}

struct Bench {
    r: Registrar,
    session: Session,
    window: WindowId,
    jobs: Jobs,
    files: Vec<Folder>,
}

/// A folder of a test's own, gone with it.
struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// View without the extensions `left`, then the module's `shops`.
fn bench(left: &'static [&'static str], shops: &[wire::Declaration]) -> Bench {
    let mut r = Registrar::new();
    r.add(&ViewWithout(left)).expect("View registers");
    for shop in shops {
        r.guest_module(maker(shop)).expect("the module registers");
    }
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let window = session.open_window();
    Bench {
        r,
        session,
        window,
        jobs: Jobs::new(1, None),
        files: Vec::new(),
    }
}

impl Bench {
    fn run(&mut self, id: &str, settings: Value) -> Result<Value, Error> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.r.registry().run_json(&mut cx, id, settings)
    }

    fn words(&self, language: &str, text: &Text) -> String {
        let get = |key: &TextKey, args: &[(&'static str, String)]| {
            let text = (self.r.text_tables()).get(&Language::new(language), key, args);
            text.unwrap_or_else(|| format!("?{key:?}"))
        };
        match text {
            Text::Key(key) => get(key, &[]),
            Text::Message { key, args } => get(key, args),
            Text::Plain(text) => text.clone(),
            Text::Join(texts) => texts
                .iter()
                .map(|text| self.words(language, text))
                .collect(),
        }
    }

    /// The switches of the Extensions tab, by their names and credits in English.
    fn rows(&self) -> Vec<String> {
        let Content::List(tab) = self.session.settings_content(SettingsTab::Extensions, None)
        else {
            panic!("the tab is a list");
        };
        let Some(Content::List(rows)) = tab.last() else {
            panic!("the tab's rows");
        };
        (rows.iter())
            .filter_map(|row| match row {
                // Behind the switch may stand the buttons of its settings.
                Content::Row { items, .. } => items.iter().find_map(|item| match item {
                    Content::Toggle { label, .. } => Some(self.words("en", label)),
                    _ => None,
                }),
                _ => None,
            })
            .collect()
    }

    /// Why an extension is stopped, if it is.
    fn stopped(&self, id: &str) -> Option<String> {
        let hosted = self.r.guests().iter().find(|guest| guest.id() == id);
        hosted.expect("it registered").stopped()
    }

    fn tools(&self) -> Vec<&'static str> {
        self.r.tools().map(|(_, tool)| tool.id).collect()
    }

    fn checks(&self) -> Vec<&'static str> {
        (self.session.checks())
            .map(|check| check.spec().id)
            .collect()
    }
}

/// The size's field of the gauge's bar, with no document open.
fn size_field(bench: &Bench) -> (Vec<Vec<EntryRow>>, Option<EntryTabs>) {
    let gauge = bench.r.make_tool("view.gauge").expect("the gauge");
    let bar = gauge.options(&ToolView::new(&bench.session, bench.window));
    let mut parts = vec![bar.expect("its bar")];
    while let Some(part) = parts.pop() {
        match part {
            Content::Entry {
                key, rows, tabs, ..
            } if key == "size" => return (rows, tabs),
            Content::List(more) => parts.extend(more),
            Content::Line(left, right) => parts.extend([*left, *right]),
            Content::Bar {
                needed,
                last,
                under,
            } => {
                parts.extend(
                    needed
                        .into_iter()
                        .chain(last.map(|last| *last))
                        .chain(under),
                );
            }
            _ => {}
        }
    }
    panic!("no size's field");
}

/// What stands right behind `id` in `ids`.
fn behind<'a>(ids: &[&'a str], id: &str) -> Option<&'a str> {
    let at = ids.iter().position(|own| *own == id)?;
    ids.get(at + 1).copied()
}

/// a module's own message, with an argument no table of View's has, shows in
/// both languages; it refuses by a code of View's and by one of its own; its row credits its
/// author.
#[test]
fn a_module_speaks_by_its_own_texts_and_codes() {
    let mut declaration = shop("shop");
    declaration.commands = vec![command("shop.close"), command("shop.refuse")];
    declaration.panels = vec![panel("shop.shelf")];
    declaration.sizes = true;
    let mut bench = bench(&[], &[declaration]);

    let view = PanelView::new(&bench.session, bench.window);
    let shown = (bench.r.find_panel("shop.shelf").expect("its panel")).content(&view);
    let Content::Label(shown) = shown else {
        panic!("its label, not {shown:?}");
    };
    assert_eq!(bench.words("en", &shown), "Shelf 7");
    assert_eq!(bench.words("ru", &shown), "Полка 7");

    let (_, tabs) = size_field(&bench);
    let tabs = tabs.expect("the sizes given").tabs;
    let [row] = tabs.last().expect("the module's tab").rows.as_slice() else {
        panic!("one row of the module's");
    };
    assert_eq!(bench.words("en", &row.label), "Shelf 9");
    assert_eq!(bench.words("ru", &row.label), "Полка 9");

    let refused = bench.run("shop.refuse", json!({})).expect_err("refused");
    assert_eq!(
        (refused.code, refused.get("reason")),
        ("command.settings", Some("not today"))
    );
    let closed = bench.run("shop.close", json!({})).expect_err("refused");
    assert_eq!(closed.code, "shop.closed", "{closed}");
    let told = |tag| (bench.r.text_tables()).error(&Language::new(tag), &closed);
    assert_eq!(told("en"), "Closed on shelf 3");
    assert_eq!(told("ru"), "Закрыто на полке 3");

    let rows = bench.rows();
    assert_eq!(rows.last().map(String::as_str), Some("Shop  ·  The Shop"));
}

/// a code of a module's own works as it spells it, with a hyphen too, and one
/// with no text is the guest's failure.
#[test]
fn a_modules_code_works_as_it_is_spelled() {
    let mut declaration = shop("shop");
    declaration.commands = vec![wire::CommandDecl {
        settings: json!({ "type": "object", "properties": { "key": {} } }),
        ..command("shop.fail")
    }];
    let fail = |bench: &mut Bench, key: &str| {
        let settings = json!({ "key": key });
        bench.run("shop.fail", settings).expect_err("it fails")
    };
    let mut first = bench(&[], &[declaration.clone()]);
    let big = fail(&mut first, "shop.too-big");
    assert_eq!(
        (big.code, big.get("shelf")),
        ("shop.too-big", Some("3")),
        "{big}"
    );
    let told = |tag| (first.r.text_tables()).error(&Language::new(tag), &big);
    assert_eq!(told("en"), "Too big for shelf 3");
    assert_eq!(told("ru"), "Не влезает на полку 3");

    let small = fail(&mut first, "shop.too-small");
    assert_eq!(small.code, "extension.failed", "{small}");
    let reason = small.get("reason").unwrap_or_default();
    assert!(reason.contains("shop.too-small"), "{small}");

    // A guest has one spelling of a text, so this one is in a bench of its own.
    let mut second = bench(&[], &[declaration]);
    let dots = fail(&mut second, "shop.too.big");
    assert_eq!(
        (dots.code, dots.get("shelf")),
        ("shop.too.big", Some("3")),
        "{dots}"
    );
}

/// a module's tool in the place of a built-in extension's stands where that one stood; without
/// it the extension left out has no row and no switch; an id no built-in extension has is refused.
#[test]
fn a_module_stands_in_the_place_of_a_built_in_extension() {
    const TAPE: &str = "view.tape";
    let whole = bench(&[], &[]);
    let mut declaration = shop(TAPE);
    declaration.tools = vec![tool(TAPE)];
    let replaced = bench(&[TAPE], &[declaration]);
    assert_eq!(replaced.tools(), whole.tools(), "the same places");
    let row = whole
        .rows()
        .iter()
        .position(|row| row.starts_with("Tape Measure"));
    let row = row.expect("the Tape Measure's row");
    assert_eq!(
        replaced.rows().get(row).map(String::as_str),
        Some("Shop  ·  The Shop")
    );
    assert_eq!(replaced.rows().len(), whole.rows().len());

    let mut without = bench(&[TAPE], &[]);
    assert!(!without.tools().contains(&TAPE));
    let left: Vec<_> = (whole.rows().into_iter())
        .filter(|row| !row.starts_with("Tape Measure"))
        .collect();
    assert_eq!(without.rows(), left);
    let switch = json!({ "id": TAPE, "on": true });
    let refused = (without.run("app.extension", switch)).expect_err("nothing to switch");
    assert_eq!(refused.code, "command.settings", "{refused}");

    let unknown = Registrar::new().add(&ViewWithout(&["view.tapes"]));
    let unknown = unknown.expect_err("no such extension");
    assert_eq!(unknown.code, "command.settings", "{unknown}");
}

/// with nobody to give sizes the gauge's list has the user's alone, and no size is taken by an
/// id.
#[test]
fn a_gauge_with_no_sizes_given() {
    let mut bench = bench(&[], &[]);
    let (rows, tabs) = size_field(&bench);
    assert_eq!((rows.len(), tabs), (1, None), "Free alone");
    let refused = bench.run("gauge.show", json!({ "rule": "shop.sizes-size" }));
    assert_eq!(refused.expect_err("no such size").code, "command.settings");
}

/// an extension that asks for the sizes given while it is asked for its own is stopped, and the
/// gauge answers its bar without it.
#[test]
fn an_extension_that_strays_giving_its_sizes_is_stopped() {
    let mut stray = giving(STRAYS);
    (stray.about.name, stray.about.about) = ("stray-name".to_string(), "stray-name".to_string());
    for table in &mut stray.texts {
        table.ftl = "stray-name = Stray\n".to_string();
    }
    let given = [giving("shop.sizes"), stray];
    let bench = bench(&[], &given);
    let (_, tabs) = size_field(&bench);
    let ids: Vec<_> = (tabs.expect("the shop's tab").tabs.iter())
        .map(|tab| tab.run.id.clone())
        .collect();
    assert_eq!(ids, ["shop.choose"]);
    let why = bench.stopped(STRAYS).expect("stopped");
    assert!(why.contains("while it gives its sizes"), "{why}");
    for id in ["view.gauge", "shop.sizes"] {
        assert_eq!(bench.stopped(id), None);
    }
}

/// the places a module declares. Its check and its first tool share an id and stand by
/// different ones; its tool under an id of View's list stands by the list; its section by its
/// place, in a stored arrangement that lacks it too; a place nobody registered, or a check's of
/// another group, is the end.
#[test]
fn a_module_stands_by_its_places() {
    use wire::PlacePoint::{Check, Panel, Tool};
    const LEFT: &[&str] = &["view.barcodes"];
    let mut codes = shop("view.barcodes");
    codes.tools = vec![tool("view.barcodes")];
    codes.checks = vec![check("view.barcodes")];
    codes.panels = vec![panel("shop.shelf")];
    codes.places = vec![
        place(Check, "view.barcodes", "view.break"),
        place(Tool, "view.barcodes", "view.gauge"),
        place(Panel, "shop.shelf", "view.navigator"),
    ];
    let mut late = shop("shop");
    late.texts.clear();
    late.tools = vec![tool(ifpdf_view_commands::BARCODE), tool("shop.lost")];
    late.checks = vec![check("shop.lost"), check("shop.strange")];
    late.places = vec![
        place(Tool, "shop.lost", "view.nowhere"),
        place(Check, "shop.lost", "view.nowhere"),
        // Simulate Flexo is of the other group.
        place(Check, "shop.strange", "view.flexo"),
    ];
    let bench = bench(LEFT, &[codes, late]);

    let checks = bench.checks();
    assert_eq!(behind(&checks, "view.break"), Some("view.barcodes"));
    assert_eq!(behind(&checks, "view.barcodes"), Some("view.overlap"));
    assert_eq!(
        behind(&checks, "view.overlap"),
        Some("shop.lost"),
        "the end of its group"
    );
    assert_eq!(behind(&checks, "shop.lost"), Some("shop.strange"));

    let tools = bench.tools();
    assert_eq!(behind(&tools, "view.gauge"), Some("view.barcodes"));
    assert_eq!(
        behind(&tools, "view.barcodes"),
        Some(ifpdf_view_commands::BARCODE)
    );
    assert_eq!(tools.last(), Some(&"shop.lost"));

    let panels: Vec<_> = (bench.session.panels().iter())
        .map(|spec| spec.id)
        .collect();
    assert_eq!(behind(&panels, "view.navigator"), Some("shop.shelf"));
    let mut stored = bench
        .session
        .arrangement(bench.window)
        .expect("its frame")
        .clone();
    let sections = |arrangement: &ifpdf_view_commands::Arrangement| -> Vec<String> {
        arrangement
            .layout
            .sections
            .iter()
            .map(|section| section.id.clone())
            .collect()
    };
    let whole = sections(&stored);
    assert!(whole.iter().any(|id| id == "shop.shelf"), "{whole:?}");
    stored
        .layout
        .sections
        .retain(|section| section.id != "shop.shelf");
    assert_eq!(sections(&stored.merge(bench.session.panels())), whole);
}

/// a module's extension under Hybrid Preview's id reads what the user set there
/// before the modes were parted: the carry-over is the store's own, no part of an extension.
#[test]
fn a_module_in_a_modes_place_reads_what_the_user_set() {
    let mut own = shop("view.hybrid");
    own.commands = vec![command("shop.kept")];
    let mut bench = bench(&[], &[own]);
    let defaults = bench.session.start_arrangement().to_json();
    let mut before: Value = serde_json::from_str(&defaults).expect("the defaults");
    let object = before.as_object_mut().expect("the store");
    assert!(object.remove("modes_parted").is_some());
    let both = json!({ "hybrid_fading": 40, "wireframe_images": false });
    object.insert(
        "extension_settings".to_string(),
        json!({ "view.modes": both }),
    );
    let read = Arrangement::from_json(&before.to_string()).expect("the store of before");
    bench.session.set_start_arrangement(read);
    let kept = bench.run("shop.kept", json!({})).expect("it is asked");
    assert_eq!(kept, json!({ "fading": 40, "images": false }));
}

/// Who says that the module's extensions it holds back cannot be used now, and the commands left
/// out for a time.
#[derive(Default)]
struct Till {
    /// The built-in extensions the program names, and those asked about.
    built_in: Vec<&'static str>,
    asked: Mutex<BTreeSet<String>>,
    held: Mutex<Vec<&'static str>>,
    withheld: Mutex<Vec<&'static str>>,
    gray: Mutex<Vec<Gray>>,
    /// What the user may do about what is held back: a command's id.
    action: Option<&'static str>,
    panics: AtomicBool,
    revision: std::sync::atomic::AtomicU64,
}

impl Till {
    fn hold(&self, ids: &[&'static str]) {
        *self.held.lock().unwrap() = ids.to_vec();
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().iter().cloned().collect()
    }

    fn leave_gray(&self, groups: Vec<Gray>) {
        *self.gray.lock().unwrap() = groups;
        self.revision.fetch_add(1, Ordering::SeqCst);
    }

    fn leave_out(&self, ids: &[&'static str]) {
        *self.withheld.lock().unwrap() = ids.to_vec();
        self.revision.fetch_add(1, Ordering::SeqCst);
    }
}

impl Availability for Till {
    fn built_in(&self) -> Vec<&'static str> {
        self.built_in.clone()
    }

    fn unavailable(&self, id: &str) -> Option<Unavailable> {
        self.asked.lock().unwrap().insert(id.to_string());
        let held = self.held.lock().unwrap().contains(&id);
        held.then(|| Unavailable {
            reason: Text::Message {
                key: TextKey::message("shop-shelf"),
                args: vec![("shelf", "4".to_string())],
            },
            more: None,
            action: self.action.map(|id| Action {
                label: Text::Key(TextKey::message("shop-name")),
                run: Invocation::bare(id),
            }),
        })
    }

    fn absent(&self) -> Vec<AbsentRow> {
        Vec::new()
    }

    fn withheld(&self) -> Vec<&'static str> {
        assert!(
            !self.panics.load(Ordering::SeqCst),
            "the provider is broken"
        );
        self.withheld.lock().unwrap().clone()
    }

    fn gray(&self) -> Vec<Gray> {
        self.gray.lock().unwrap().clone()
    }

    fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// a module's extension that cannot be used any more gives way at the next poll as one switched
/// off does, its commands refused with the module's reason; the user's switch stays as it was, so
/// that it works once it can be used again, unless he had switched it off. A part of View, and a
/// module's guest in the place of one, that the program has not named is not asked about.
#[test]
fn an_extension_that_cannot_be_used_gives_way_and_comes_back() {
    let mut own = shop("shop");
    own.commands = vec![command("shop.sell")];
    own.tools = vec![tool("shop.tool")];
    let mut second = shop("shop.second");
    second.texts.clear();
    second.commands = vec![command("second.sell")];
    let mut tape = shop("view.tape");
    tape.texts.clear();
    tape.tools = vec![tool("view.tape")];
    let mut bench = bench(&["view.tape"], &[own, second, tape]);
    let till = Arc::new(Till::default());
    (bench.r.availability(till.clone())).expect("the first");
    let another = bench.r.availability(till.clone());
    assert_eq!(another.expect_err("one a program").code, "point.taken");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");
    bench
        .run("app.extension", json!({ "id": "shop.second", "on": false }))
        .expect("the user's switch");
    bench
        .run("tool.pick", json!({ "id": "shop.tool" }))
        .expect("the module's tool");

    till.hold(&["shop", "shop.second", "view.tape", "view.meter"]);
    assert!(bench.session.poll(&bench.jobs), "shown anew");
    assert_eq!(bench.session.tool(bench.window), Some(HAND));
    for id in ["shop.sell", "second.sell"] {
        let refused = bench.run(id, json!({})).expect_err("it cannot be used");
        assert_eq!(refused.code, "extension.unavailable", "{refused}");
        let told = |tag| (bench.r.text_tables()).error(&Language::new(tag), &refused);
        assert_eq!([told("en"), told("ru")], ["Shelf 4", "Полка 4"]);
    }
    let switched = bench.run("app.extension", json!({ "id": "shop", "on": false }));
    assert_eq!(
        switched.expect_err("its switch is disabled").code,
        "extension.unavailable"
    );
    for id in ["view.tape", "view.meter"] {
        assert!(bench.session.offers(id), "{id} is View's");
    }
    assert_eq!(till.asked(), ["shop", "shop.second"]);

    till.hold(&[]);
    bench.session.poll(&bench.jobs);
    bench.run("shop.sell", json!({})).expect("it works again");
    bench
        .run("tool.pick", json!({ "id": "shop.tool" }))
        .expect("its tool too");
    let refused = bench.run("second.sell", json!({}));
    assert_eq!(
        refused.expect_err("the user's switch, kept").code,
        "extension.off"
    );
}

/// A group of what `extension` holds back gray, with no reason told.
fn gray(extension: &'static str, ids: Option<&[&'static str]>) -> Gray {
    Gray {
        extension,
        ids: ids.map(<[_]>::to_vec),
        why: None,
    }
}

/// what a program leaves gray stands at its place and is refused by its id with no
/// reason, whatever else holds it back: left out too, its extension unavailable, switched off by the
/// user or both. A name of View's or of another extension is passed by, and what comes alive runs.
#[test]
fn what_stands_gray_is_offered_and_runs_nothing() {
    let mut own = shop("shop");
    own.commands = vec![command("shop.sell"), command("shop.keep")];
    own.tools = vec![tool("shop.tool")];
    let mut second = shop("shop.second");
    second.texts.clear();
    second.commands = vec![wire::CommandDecl {
        settings: json!({ "type": "object", "properties": { "path": { "type": "string" } } }),
        ..command("second.sell")
    }];
    second.tools = vec![tool("second.tool")];
    second.checks = vec![check("second.check")];
    second.formats = vec![wire::FormatDecl {
        id: "second.plan".to_string(),
        name: "Plan".to_string(),
        extensions: vec!["plan".to_string()],
        starts: Vec::new(),
        gives: wire::Gives::Command {
            id: "second.sell".to_string(),
            several: false,
        },
        turns: false,
    }];
    let mut bench = bench(&[], &[own, second]);
    let till = Arc::new(Till::default());
    (bench.r.availability(till.clone())).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");

    // Of each: whether it is offered, the help lists it and it can be used, and the code of its run.
    let told = |bench: &mut Bench, id: &'static str| {
        let (run, settings) = match id.rsplit('.').next() {
            Some("tool") => ("tool.pick", json!({ "id": id })),
            Some("check") => ("check.pick", json!({ "id": id, "on": false })),
            _ => (id, json!({})),
        };
        let session = &bench.session;
        let can = match run {
            "tool.pick" => session.tool_available(bench.window, id),
            "check.pick" => session.checks().any(|check| check.spec().id == id),
            _ => session.command_available(bench.window, id),
        };
        let shown = [session.offers(id), session.offer().lists(id), can];
        (
            shown,
            bench.run(run, settings).err().map(|error| error.code),
        )
    };
    let polled = |bench: &mut Bench| assert!(bench.session.poll(&bench.jobs), "shown anew");
    let (command_no, tool_no) = (Some("command.unavailable"), Some("tool.unavailable"));
    let away = Some("extension.unavailable");
    let second_ids = ["second.sell", "second.tool", "second.check"];

    till.hold(&["shop.second"]);
    let own_two = || gray("shop", Some(&["shop.sell", "shop.tool", "second.sell"]));
    let of_view = || gray("view", Some(&[ZOOM_IN.as_str()]));
    till.leave_gray(vec![own_two(), of_view()]);
    polled(&mut bench);
    assert_eq!(
        told(&mut bench, "shop.sell"),
        ([true, true, false], command_no)
    );
    assert_eq!(
        told(&mut bench, "shop.tool"),
        ([true, true, false], tool_no)
    );
    assert_eq!(told(&mut bench, "shop.keep"), ([true; 3], None));
    let view = told(&mut bench, ZOOM_IN.as_str());
    assert_eq!(view, ([true; 3], None), "View's own");
    for id in second_ids {
        let (shown, code) = told(&mut bench, id);
        assert_eq!((&shown[..2], code), (&[false; 2][..], away), "{id}");
    }
    assert!(!bench.session.offer().pages("shop.second"));

    till.leave_gray(vec![own_two(), gray("shop.second", None)]);
    polled(&mut bench);
    let refusals = [command_no, tool_no, tool_no];
    for (id, code) in second_ids.into_iter().zip(refusals) {
        assert_eq!(told(&mut bench, id), ([true, true, false], code), "{id}");
    }
    assert!(!bench.session.extension_on("shop.second"));
    assert!(bench.session.offer().pages("shop.second"));
    let file = bench.run("file.open", json!({ "path": "/no/such.plan" }));
    assert_eq!(
        file.expect_err("its command is gray").code,
        "command.unavailable"
    );

    till.leave_out(&["shop.sell"]);
    polled(&mut bench);
    assert_eq!(told(&mut bench, "shop.sell"), ([false; 3], command_no));

    // The user's switch, which one unavailable refuses.
    till.hold(&[]);
    polled(&mut bench);
    let switch = |on: bool| json!({ "id": "shop.second", "on": on });
    (bench.run("app.extension", switch(false))).expect("the user's switch");
    let hidden = |bench: &mut Bench| {
        for (id, code) in second_ids.into_iter().zip(refusals) {
            let (shown, refused) = told(bench, id);
            assert_eq!((shown[0], shown[2], refused), (false, false, code), "{id}");
        }
        assert!(!bench.session.offer().pages("shop.second"));
    };
    hidden(&mut bench);
    till.hold(&["shop.second"]);
    polled(&mut bench);
    hidden(&mut bench);

    till.hold(&[]);
    till.leave_out(&[]);
    till.leave_gray(Vec::new());
    polled(&mut bench);
    assert_eq!(told(&mut bench, "second.sell").1, Some("extension.off"));
    (bench.run("app.extension", switch(true))).expect("the user's switch");
    for id in ["shop.sell", "shop.tool"].into_iter().chain(second_ids) {
        assert_eq!(told(&mut bench, id), ([true; 3], None), "{id}");
    }
}

/// a tool and a quality control tool that go gray give way in every window, in a tab not
/// shown too, a section's tool with its section; what else the extension has in hand and on stays.
#[test]
fn what_goes_gray_gives_way_alone() {
    let mut own = shop("shop");
    own.tools = ["shop.finder", "shop.pin", "shop.keep"].map(tool).to_vec();
    let find = wire::CheckDecl {
        tool: Some("shop.finder".to_string()),
        ..check("shop.find")
    };
    own.checks = vec![find, check("shop.other")];
    let mut bench = bench(&[], &[own]);
    let till = Arc::new(Till::default());
    (bench.r.availability(till.clone())).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");
    let shown = bench.window;
    let hidden = bench.session.open_tab(shown);
    let other = bench.session.open_window();
    let pick = |bench: &mut Bench, window: WindowId, run: &str, id: &str| {
        bench.window = window;
        bench.run(run, json!({ "id": id })).expect(id);
    };
    let has = |bench: &Bench, window: WindowId| {
        let check = bench.session.view(window).and_then(|view| view.check());
        let tool = bench.session.tool(window).map(str::to_string);
        (tool, check.map(str::to_string))
    };
    let both = |tool: &str, check: &str| (Some(tool.to_string()), Some(check.to_string()));
    pick(&mut bench, shown, "check.pick", "shop.find");
    pick(&mut bench, hidden, "check.pick", "shop.find");
    pick(&mut bench, other, "check.pick", "shop.other");
    pick(&mut bench, other, "tool.pick", "shop.keep");
    let found = both("shop.finder", "shop.find");
    assert_eq!(
        [shown, hidden].map(|tab| has(&bench, tab)),
        [found.clone(), found.clone()]
    );
    let kept = both("shop.keep", "shop.other");
    assert_eq!(has(&bench, other), kept);

    till.leave_gray(vec![gray("shop", Some(&["shop.find"]))]);
    assert!(bench.session.poll(&bench.jobs), "shown anew");
    let none = (Some(HAND.to_string()), None);
    assert_eq!(
        [shown, hidden].map(|tab| has(&bench, tab)),
        [none.clone(), none.clone()]
    );
    assert_eq!(has(&bench, other), kept, "the rest of the extension");
    assert!(!bench.session.tool_available(shown, "shop.finder"));

    pick(&mut bench, shown, "tool.pick", "shop.pin");
    till.leave_gray(vec![gray("shop", Some(&["shop.pin"]))]);
    bench.session.poll(&bench.jobs);
    assert_eq!(has(&bench, shown), none);
    pick(&mut bench, shown, "check.pick", "shop.find");
    assert_eq!(has(&bench, shown), found, "alive again");
    assert_eq!(has(&bench, other), kept);
}


const NAMED: [&str; 4] = [
    "view.navigator",
    "view.document",
    "view.gauge",
    "view.barcodes",
];

/// A built-in extension the program names is refused as a module's is where it cannot be used, from
/// the start on: each of its commands and tools and its switch with the provider's reason, its
/// panels in no list. Its row says the reason over the provider's button, its box empty and
/// dimmed, the user's choice kept.
#[test]
fn a_built_in_extension_the_program_names() {
    let mut bench = bench(&[], &[shop("shop")]);
    let till = Arc::new(Till {
        built_in: NAMED.to_vec(),
        action: Some("app.settings"),
        ..Till::default()
    });
    till.hold(&NAMED);
    (bench.r.availability(till.clone())).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");
    let mut asked = [&NAMED[..], &["shop"]].concat();
    asked.sort_unstable();
    assert_eq!(till.asked(), asked);

    let registry = bench.r.registry();
    let mut runs: Vec<(String, String, Option<String>)> = Vec::new();
    for spec in registry.specs() {
        let id = spec.id.as_str();
        let of = registry.source(id).unwrap_or_default();
        runs.push((of.to_string(), id.to_string(), None));
    }
    let tools = bench.r.tools().map(|(of, tool)| (of, "tool.pick", tool.id));
    let checks = (bench.r.checks()).map(|(of, check)| (of, "check.pick", check.spec().id));
    let picks = (tools.chain(checks))
        .map(|(of, run, id)| (of.to_string(), run.to_string(), Some(id.to_string())));
    runs.extend(picks);
    runs.retain(|(of, ..)| NAMED.contains(&of.as_str()));
    assert!(runs.len() > 20, "{runs:?}");
    let panels: Vec<_> = (bench.r.panels())
        .filter(|(of, _)| NAMED.contains(of))
        .map(|(_, panel)| panel.spec().id)
        .collect();
    assert_eq!(panels, ["view.document", "view.fonts", "view.navigator"]);
    let refused = |bench: &mut Bench, id: &str, settings: Value, of: &str| {
        let refused = bench.run(id, settings).expect_err(id);
        assert_eq!(
            (refused.code, refused.get("id")),
            ("extension.unavailable", Some(of)),
            "{id}"
        );
        let told = (bench.r.text_tables()).error(&Language::ENGLISH, &refused);
        assert_eq!(told, "Shelf 4", "{id}");
    };
    for (of, id, picked) in runs {
        let settings = (picked.as_ref()).map_or(json!({}), |id| json!({ "id": id }));
        assert!(
            !bench.session.offers(picked.as_ref().unwrap_or(&id)),
            "{id}"
        );
        refused(&mut bench, &id, settings, &of);
    }
    for id in NAMED {
        let switch = json!({ "id": id, "on": false });
        refused(&mut bench, "app.extension", switch, id);
        assert!(!bench.session.extension_on(id), "{id}");
    }
    let offered: Vec<_> = (bench.session.offered_panels().iter())
        .map(|spec| spec.id)
        .collect();
    assert!(panels.iter().all(|id| !offered.contains(id)), "{offered:?}");

    let row = |bench: &Bench| {
        let rows = rows_of(bench, "Size Gauge");
        let Content::Toggle { on, enabled, .. } = rows[0] else {
            panic!("{:?}", rows[0]);
        };
        let Content::Label(line) = &rows[1] else {
            panic!("{:?}", rows[1]);
        };
        let button = matches!(rows[2], Content::Button { enabled: true, .. });
        ((on, enabled), bench.words("en", line), button)
    };
    let gone = ((false, false), "Shelf 4".to_string(), true);
    assert_eq!(row(&bench), gone);
    till.hold(&[]);
    bench.session.poll(&bench.jobs);
    let ((on, enabled), about, button) = row(&bench);
    assert_eq!((on, enabled, button), (true, true, false));
    assert_ne!(about, "Shelf 4");
    let switch = json!({ "id": "view.gauge", "on": false });
    bench.run("app.extension", switch).expect("it works again");
    till.hold(&NAMED);
    bench.session.poll(&bench.jobs);
    assert_eq!(row(&bench), gone);
    till.hold(&[]);
    bench.session.poll(&bench.jobs);
    assert_eq!(row(&bench), ((false, true), about, false), "his own choice");
}

/// A name no built-in extension has stops the start by the refusal of [`ViewWithout`].
#[test]
fn a_misspelled_built_in_extension_stops_the_start() {
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View registers");
    let till = Till {
        built_in: vec!["view.tape", "view.tap"],
        ..Till::default()
    };
    let named = r.availability(Arc::new(till)).expect_err("no such id");
    let left = (Registrar::new().add(&ViewWithout(&["view.tap"]))).expect_err("no such id");
    for refused in [&named, &left] {
        assert_eq!(
            (refused.code, refused.get("id")),
            ("command.settings", Some("app.extension"))
        );
        let reason = refused.get("reason").expect("why");
        assert!(reason.contains("“view.tap”"), "{reason}");
    }
}

/// Named, a module's guest in the place of a built-in extension left out is asked about by the
/// same id; a place nobody took is not, and stays off.
#[test]
fn a_named_place_is_asked_about_whoever_holds_it() {
    let mut tape = shop("view.tape");
    tape.texts.clear();
    tape.commands = vec![command("tape.sell")];
    tape.tools = vec![tool("view.tape")];
    let mut bench = bench(&["view.tape", "view.gauge"], &[shop("shop"), tape]);
    let till = Arc::new(Till {
        built_in: vec!["view.tape", "view.gauge"],
        ..Till::default()
    });
    (bench.r.availability(till.clone())).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");
    assert_eq!(till.asked(), ["shop", "view.tape"]);
    let pick = json!({ "id": "view.tape" });
    (bench.run("tool.pick", pick.clone())).expect("the module's tool");

    assert!(!bench.session.extension_on("view.gauge"), "left out alone");
    till.hold(&["view.tape", "view.gauge"]);
    assert!(bench.session.poll(&bench.jobs), "shown anew");
    assert_eq!(bench.session.tool(bench.window), Some(HAND));
    for (id, settings) in [("tape.sell", json!({})), ("tool.pick", pick.clone())] {
        let refused = bench.run(id, settings).expect_err("it cannot be used");
        assert_eq!(refused.code, "extension.unavailable", "{refused}");
    }
    assert!(!bench.session.extension_on("view.gauge"));

    till.hold(&[]);
    bench.session.poll(&bench.jobs);
    (bench.run("tool.pick", pick)).expect("it is back");
}

/// The rows of the Extensions tab from the one whose switch is named `name` on, what each shows after
/// its mark.
fn rows_of(bench: &Bench, name: &str) -> Vec<Content> {
    let tab = bench
        .session
        .settings_content(SettingsTab::Extensions, None);
    let Content::List(tab) = tab else {
        panic!("the tab is a list");
    };
    let Some(Content::List(rows)) = tab.into_iter().last() else {
        panic!("the tab's rows");
    };
    let shows = (rows.into_iter()).filter_map(|row| match row {
        Content::Row { mut items, .. } => items.pop(),
        _ => None,
    });
    let named = |row: &Content| matches!(row, Content::Toggle { label, .. } if bench.words("en", label).starts_with(name));
    shows.skip_while(|row| !named(row)).collect()
}

/// the box of an extension that cannot be used is empty and dimmed, the user's choice
/// kept, and is on again by itself.
#[test]
fn the_box_of_an_extension_that_cannot_be_used() {
    let mut own = shop("shop");
    own.about.name = "shop-about".to_string();
    let mut bench = bench(&[], &[own]);
    let till = Arc::new(Till::default());
    bench.r.availability(till.clone()).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");
    let shows = |bench: &Bench| {
        let extensions = &bench.session.start_arrangement().extensions;
        let kept = extensions.get("shop").copied().unwrap_or(true);
        match rows_of(bench, "Sells sizes").first() {
            Some(Content::Toggle { on, enabled, .. }) => ([*on, *enabled], kept),
            other => panic!("{other:?}"),
        }
    };
    for on in [false, true] {
        (bench.run("app.extension", json!({ "id": "shop", "on": on }))).expect("the switch");
        assert_eq!(shows(&bench), ([on, true], on));
        till.hold(&["shop"]);
        bench.session.poll(&bench.jobs);
        assert_eq!(shows(&bench), ([false, false], on));
        till.hold(&[]);
        bench.session.poll(&bench.jobs);
        assert_eq!(shows(&bench), ([on, true], on));
    }
}

/// the button under the row of an extension that cannot be used is dimmed while the
/// extension of its command is switched off, over the words that command refuses by, and works once
/// it is on.
#[test]
fn the_button_of_a_row_whose_command_cannot_run() {
    let mut own = shop("shop");
    own.about.name = "shop-about".to_string();
    let mut second = shop("shop.second");
    second.texts.clear();
    second.commands = vec![command("second.sell")];
    let mut bench = bench(&[], &[own, second]);
    let till = Arc::new(Till {
        action: Some("second.sell"),
        ..Till::default()
    });
    bench.r.availability(till.clone()).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");
    let switch = |bench: &mut Bench, id: &str, on: bool| {
        (bench.run("app.extension", json!({ "id": id, "on": on }))).expect("the switch");
    };
    till.hold(&["shop"]);
    bench.session.poll(&bench.jobs);

    let button = |bench: &Bench| {
        let rows = rows_of(bench, "Sells sizes");
        // The switch, the reason, the button, then what stands under it.
        let Content::Button { enabled, .. } = &rows[2] else {
            panic!("{:?}", rows[2]);
        };
        let under = match &rows[3] {
            Content::Label(text) => Some(["en", "ru"].map(|tag| bench.words(tag, text))),
            _ => None,
        };
        (*enabled, under)
    };
    assert_eq!(button(&bench), (true, None));
    switch(&mut bench, "shop.second", false);
    let refused = bench.run("second.sell", json!({})).expect_err("it is off");
    let texts = bench.r.text_tables();
    let words = ["en", "ru"].map(|tag| texts.error(&Language::new(tag), &refused));
    assert_ne!(words[0], words[1]);
    assert_eq!(button(&bench), (false, Some(words)));
    switch(&mut bench, "shop.second", true);
    assert_eq!(button(&bench), (true, None));
}

/// why a program holds parts of an extension back stands under the extension's own two
/// rows, group by group, the names of each on a dimmed line, one alike once, and none where it is
/// all of the extension; a button whose command is gray is dimmed with no words of its own. A
/// group with no reason, an extension that cannot be used and one switched off tell none.
#[test]
fn why_it_stands_gray_is_told_in_the_settings_alone() {
    let mut own = shop("shop");
    own.about.name = "shop-about".to_string();
    own.texts[0].ftl += "command-shop-sell = Sell\ntool-shop-tool = Knife\ntool-shop-other = Knife\n\
        tool-shop-pin = Pin\n";
    own.commands = vec![command("shop.sell")];
    own.tools = ["shop.tool", "shop.other", "shop.pin"].map(tool).to_vec();
    let mut second = shop("second");
    second.texts.clear();
    second.commands = vec![command("second.sell")];
    let mut bench = bench(&[], &[own, second]);
    let till = Arc::new(Till::default());
    bench.r.availability(till.clone()).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");

    let because = |shelf: &str, run: Option<&'static str>, mut group: Gray| {
        group.why = Some(Unavailable {
            reason: Text::Message {
                key: TextKey::message("shop-shelf"),
                args: vec![("shelf", shelf.to_string())],
            },
            more: None,
            action: run.map(|id| Action {
                label: Text::Plain(format!("Run {id}")),
                run: Invocation::bare(id),
            }),
        });
        group
    };
    // The rows under the extension's first one, up to the next extension's: the words of each,
    // whether it is dimmed, and of a button whether it works.
    let under = |bench: &Bench| -> Vec<(String, bool)> {
        let Content::List(tab) = (bench.session).settings_content(SettingsTab::Extensions, None)
        else {
            panic!("the tab is a list");
        };
        let Some(Content::List(rows)) = tab.into_iter().last() else {
            panic!("the tab's rows");
        };
        let items = |row| match row {
            Content::Row {
                mut items, dimmed, ..
            } => (items.pop().expect("a row shows something"), dimmed),
            other => panic!("{other:?}"),
        };
        (rows.into_iter().map(items))
            .skip_while(|(item, _)| match item {
                Content::Toggle { label, .. } => !bench.words("en", label).starts_with("Sells"),
                _ => true,
            })
            .skip(1)
            .take_while(|(item, _)| !matches!(item, Content::Toggle { .. }))
            .map(|(item, dimmed)| match item {
                Content::Label(text) => (bench.words("en", &text), dimmed),
                Content::Button { label, enabled, .. } => (bench.words("en", &label), !enabled),
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let row = |words: &str, dimmed| (words.to_string(), dimmed);
    let about = row("Sells sizes", false);
    assert_eq!(under(&bench), std::slice::from_ref(&about));

    till.leave_gray(vec![
        because(
            "1",
            Some("second.sell"),
            gray("shop", Some(&["shop.tool", "shop.other", "shop.sell"])),
        ),
        because("2", None, gray("shop", Some(&["shop.pin"]))),
    ]);
    bench.session.poll(&bench.jobs);
    let told = [
        about.clone(),
        row("Knife, Sell", true),
        row("Shelf 1", false),
        row("Run second.sell", false),
        row("Pin", true),
        row("Shelf 2", false),
    ];
    assert_eq!(under(&bench), told);
    let switch = |on: bool| json!({ "id": "shop", "on": on });
    (bench.run("app.extension", switch(false))).expect("the switch");
    assert_eq!(under(&bench), std::slice::from_ref(&about), "switched off");
    (bench.run("app.extension", switch(true))).expect("the switch");

    till.leave_gray(vec![because("3", Some("shop.sell"), gray("shop", None))]);
    bench.session.poll(&bench.jobs);
    let whole = [
        about.clone(),
        row("Shelf 3", false),
        row("Run shop.sell", true),
    ];
    assert_eq!(under(&bench), whole);
    till.hold(&["shop"]);
    bench.session.poll(&bench.jobs);
    assert_eq!(under(&bench), [row("Shelf 4", false)], "its own reason");
    till.hold(&[]);
    till.leave_gray(vec![gray("shop", None)]);
    bench.session.poll(&bench.jobs);
    assert_eq!(under(&bench), [about], "no reason given");
}

/// A module's extension with no guest, and its command.
struct Plain;

impl Extension for Plain {
    fn name(&self) -> &'static str {
        "shop.plain"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.command(Plain)
    }
}

impl Command for Plain {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new("plain.sell"))
    }

    fn run(&self, _cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        Ok(NoOutput {})
    }
}

/// a command the program leaves out is one nobody registered, before its settings are
/// looked at, whoever's guest or none registered it, and is back with the next revision; what is
/// View's own, a tool or nobody's is passed by. A provider that panics is asked no more.
#[test]
fn a_command_left_out_for_a_time_is_unknown_and_comes_back() {
    let mut own = shop("shop");
    own.commands = vec![command("shop.sell")];
    own.tools = vec![tool("shop.tool")];
    let mut tape = shop("view.tape");
    tape.texts.clear();
    tape.commands = vec![command("tape.sell")];
    let mut bench = bench(&["view.tape"], &[own, tape]);
    let mut outside = shop("out");
    for table in &mut outside.texts {
        table.ftl = "out-name = Out\nout-about = Sells outside\n".to_string();
    }
    outside.about.name = "out-name".to_string();
    outside.about.about = "out-about".to_string();
    outside.commands = vec![command("out.sell")];
    (bench.r.guest_made(Origin::Outside, maker(&outside))).expect("the outside one registers");
    bench.r.add(&Plain).expect("the plain one registers");
    let till = Arc::new(Till::default());
    bench.r.availability(till.clone()).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");

    let registry = bench.r.registry();
    let of_built_in = (registry.specs().map(|spec| spec.id.as_str()))
        .find(|id| {
            let source = registry.source(id);
            BUILT_IN
                .iter()
                .any(|own| Some(own.id) == source && own.id != "view.tape")
        })
        .expect("a command of a built-in extension");
    let passed_by = [ZOOM_IN.as_str(), of_built_in, "shop.tool", "shop.nobody"];
    let commands = ["shop.sell", "tape.sell", "out.sell", "plain.sell"];

    till.leave_out(&[&commands[..], &passed_by[..]].concat());
    assert!(bench.session.poll(&bench.jobs), "shown anew");
    for id in commands {
        assert!(!bench.session.offers(id), "{id} offered");
        let refused = bench.run(id, json!({ "no": "such" })).expect_err(id);
        assert_eq!(
            (refused.code, refused.get("id")),
            ("command.unknown", Some(id))
        );
    }
    for id in passed_by {
        assert!(bench.session.offers(id), "{id} taken away");
    }
    let picked = bench.run("tool.pick", json!({ "id": "shop.tool" }));
    picked.expect("a tool has its gate");

    till.leave_out(&["shop.sell"]);
    bench.session.poll(&bench.jobs);
    for id in &commands[1..] {
        bench.run(id, json!({})).expect("it is back");
    }

    till.panics.store(true, Ordering::SeqCst);
    till.leave_out(&[]);
    bench.session.poll(&bench.jobs);
    assert!(!bench.session.offers("shop.sell"), "the last answers stand");
}

/// View, a module's extension that gives a size, and one of two passes for each of `finders`; a page
/// of two blocks or more shown.
fn counting(name: &str, finders: &[&'static str]) -> (Bench, Vec<[Arc<Count>; 2]>) {
    let mut bench = bench(&[], &[giving("shop.sizes")]);
    bench.jobs = Jobs::new(4, None);
    let mut passes = Vec::new();
    for finder in finders {
        let trial = Trial::new(&format!("shop.{finder}"), finder);
        passes.push(trial.passes.clone());
        let make: GuestMaker = Arc::new(trial.maker());
        bench.r.guest_module(make).expect("the module registers");
    }
    bench
        .r
        .give_points(&mut bench.session)
        .expect("the points hold");
    bench.open(name);
    (bench, passes)
}

impl Bench {
    /// A page of two inks shown in the window.
    fn open(&mut self, name: &str) {
        let dir =
            std::env::temp_dir().join(format!("ifpdf-view-{name}-module-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{name}.pdf"));
        self.files.push(Folder(dir));
        std::fs::write(&file, ifpdf_view_document::testing::inks_pdf()).unwrap();
        self.session.set_area(self.window, 400.0, 400.0, 1.0);
        self.run("file.open", json!({ "path": file.to_str().unwrap() }))
            .unwrap();
        self.until("the file shown", |bench| {
            let view = bench.session.view(bench.window).unwrap();
            (view.document_name()).is_some_and(|shown| shown.starts_with(name))
        });
    }

    fn until(&mut self, what: &str, holds: impl Fn(&Bench) -> bool) {
        let start = Instant::now();
        while !holds(self) {
            self.session.poll(&self.jobs);
            assert!(start.elapsed() < Duration::from_secs(60), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// a pass is handed each tile of a page once a plate; the document closed while a block is
/// taken in its job, the page is forgotten and nothing of it comes after. A frame of the module's
/// finder off the page is refused with the module's own code.
#[test]
fn a_pass_has_each_tile_once_and_nothing_of_a_page_forgotten() {
    let (mut bench, passes) = counting("pass", &["tiles"]);
    let [pass, _] = &passes[0];
    let off = json!({ "page": 1, "left": -90.0, "bottom": -90.0, "right": -80.0, "top": -80.0 });
    assert_eq!(
        bench.run("tiles.frame", off).unwrap_err().code,
        "tiles.outside"
    );

    pass.let_through(1);
    bench.run("tiles.read", json!({})).unwrap();
    bench.until("a second block held", |_| {
        pass.held() && pass.taken().len() == 1
    });
    let [(document, 1)] = pass.taken()[..] else {
        panic!("one block taken: {:?}", pass.taken())
    };
    bench.open("pass-other");
    assert_eq!(pass.told().forgotten, [document], "closed: forgotten");
    pass.let_through(usize::MAX);
    // Asked still, it goes on with the page shown now.
    bench.until("the other page whole", |_| {
        (pass.taken().iter()).any(|(of, _)| *of != document && pass.whole(*of))
    });
    assert_eq!(pass.taken()[0], (document, 1), "nothing of it after");
}




#[test]
fn nothing_of_a_pass_let_go_reaches_the_next() {
    for reads in [false, true] {
        let (mut bench, passes) = counting(&format!("keys-{reads}"), &["tiles"]);
        let [first, second] = &passes[0];
        if reads {
            first.reading.once();
            second.reading.once();
        }
        first.let_through(1);
        bench.run("tiles.read", json!({})).unwrap();
        bench.until("a block held, and a reading", |_| {
            first.held() && first.taken().len() == 1 && first.reading.page() == usize::from(reads)
        });
        let taken = first.taken();
        let [(document, 1)] = taken[..] else {
            panic!("one block taken: {taken:?}")
        };
        bench.run("tiles.read", json!({ "pass": 1 })).unwrap();
        assert_eq!(first.told().forgotten, [document]);
        if reads {
            // Beside a reading nothing is begun before the block's job ends.
            first.let_through(usize::MAX);
        }
        bench.until("the page begun for the other", |_| {
            second.told().fitted.len() == 1
        });
        for pass in [first, second] {
            pass.reading.let_go();
            pass.let_through(usize::MAX);
        }
        // Its reading begins once the first's has ended.
        bench.until("the other whole and read", |_| {
            second.whole(document) && second.told().read.is_empty() != reads
        });
        assert_eq!(first.taken(), taken);
        let told = second.told();
        assert_eq!(told.made, BTreeSet::from([second.key.clone()]));
        assert_eq!(told.read, vec![second.key.clone(); usize::from(reads)]);
    }
}

/// a pass is asked once, for the page's size in tiles, the size of its
/// blocks, and is handed each tile of the page once a plate in the blocks it asked for.
#[test]
fn a_pass_names_the_blocks_it_is_handed() {
    let (mut bench, passes) = counting("strips", &["tiles"]);
    let [pass, _] = &passes[0];
    pass.rows.set(2).unwrap();
    pass.let_through(usize::MAX);
    bench.run("tiles.read", json!({})).unwrap();
    bench.until("the page whole", |_| {
        let taken = pass.taken();
        taken
            .first()
            .is_some_and(|(document, _)| pass.whole(*document))
    });
    assert_eq!(pass.told().asked, [(7, 5)]);
    let [(_, strips)] = pass.taken()[..] else {
        panic!("one document: {:?}", pass.taken())
    };
    assert_eq!(strips, 3);
}

/// A page ended whose urgent reading runs keeps its place while another page is searched, and is
/// not asked what it reads next, which might begin its pass anew under the reading; handed over,
/// with nothing more to read, its tiles go.
#[test]
fn a_page_being_read_keeps_its_place() {
    let (mut bench, passes) = counting("read", &["tiles"]);
    let [pass, _] = &passes[0];
    pass.reading.once();
    pass.let_through(1);
    bench.run("tiles.read", json!({})).unwrap();
    bench.until("a block and a reading held", |_| {
        pass.held() && pass.reading.page() == 1
    });
    bench.run("tiles.stop", json!({})).unwrap();
    pass.let_through(2);
    bench.run("tiles.read", json!({ "page": 2 })).unwrap();
    bench.until("a block of the second page held", |_| {
        pass.told().begun == 3
    });
    assert!(!pass.told().asked_beside);
    assert_eq!(pass.told().let_go, [0; 0]);
    pass.reading.let_go();
    bench.until("the reading handed over", |_| {
        pass.told().read == [pass.key.as_str()]
    });
    pass.let_through(usize::MAX);
    bench.until("its tiles gone", |_| pass.told().let_go == [1]);
}

/// A pass that panics, in any of its calls, stops its extension with the panic's words, and
/// nothing else: the window goes on, its commands too.
#[test]
fn a_pass_that_panics_stops_its_extension_alone() {
    let calls = [
        "ppis",
        "fits",
        "block_tiles",
        "take",
        "taken",
        "next",
        "run",
        "let_tiles_go",
        "forget",
    ];
    for call in calls {
        let (mut bench, passes) = counting(&format!("breaks-{call}"), &["tiles"]);
        let [pass, _] = &passes[0];
        pass.breaks.set(call).unwrap();
        pass.reading.once();
        pass.reading.let_go();
        pass.let_through(1);
        bench.run("tiles.read", json!({})).unwrap();
        if ["let_tiles_go", "forget"].contains(&call) {
            bench.until("a block taken and read", |_| !pass.told().read.is_empty());
            match call {
                "forget" => bench.open("breaks-other"),
                _ => _ = bench.run("tiles.read", json!({ "page": 2 })).unwrap(),
            }
        }
        bench.until(call, |bench| bench.stopped("shop.tiles").is_some());
        pass.let_through(usize::MAX);
        let refused = bench.run("tiles.read", json!({})).unwrap_err();
        assert_eq!(refused.code, "extension.stopped", "{refused}");
        let why = refused.get("reason").unwrap();
        assert!(why.contains(&format!("in `{call}`")), "{why}");
        bench
            .run("gauge.show", json!({ "rule": "shop.sizes-size" }))
            .expect("the gauge works on");
    }
}

/// The passes of two finders in one window stand apart: one stopped, or its extension switched
/// off, the other goes on to its end; asked again, the first goes on where it stood, each tile of
/// both taken once and no page forgotten before the document closes.
#[test]
fn two_passes_in_one_window_stand_apart() {
    let (mut bench, passes) = counting("two", &["tiles", "marks"]);
    let (tiles, marks) = (&passes[0][0], &passes[1][0]);
    let blocks = |pass: &Arc<Count>| pass.taken().first().map_or(0, |(_, blocks)| *blocks);
    tiles.let_through(1);
    marks.let_through(1);
    bench.run("tiles.read", json!({})).unwrap();
    bench.run("marks.read", json!({})).unwrap();
    bench.until("the first pass at its second block", |_| {
        tiles.held() && blocks(tiles) == 1
    });
    assert_eq!(blocks(marks), 0, "one piece at a time");

    // Stopped by its command, its block in the job is not taken; the other goes on.
    bench.run("tiles.stop", json!({})).unwrap();
    tiles.let_through(2);
    bench.until("the second pass at its second block", |_| {
        marks.held() && blocks(marks) == 1
    });
    assert_eq!(blocks(tiles), 1);

    // Asked again, then switched off with its extension: the other's block flies on.
    bench.run("tiles.read", json!({})).unwrap();
    bench
        .run("app.extension", json!({ "id": "shop.tiles", "on": false }))
        .unwrap();
    marks.let_through(usize::MAX);
    let document = marks.taken()[0].0;
    bench.until("the second pass whole", |_| marks.whole(document));
    assert_eq!(blocks(tiles), 1);

    tiles.let_through(usize::MAX);
    bench
        .run("app.extension", json!({ "id": "shop.tiles", "on": true }))
        .unwrap();
    bench.run("tiles.read", json!({})).unwrap();
    bench.until("the first pass whole", |_| tiles.whole(document));
    let forgotten = || [tiles, marks].map(|pass| pass.told().forgotten.clone());
    assert_eq!(forgotten(), [Vec::<u64>::new(), Vec::new()]);
    bench.open("two-other");
    assert_eq!(forgotten(), [vec![document], vec![document]]);
}

/// while its window waits for its level a module's command, and
/// the frame of its finder, are refused where it says so and run where it does not; the wait over,
/// each runs.
#[test]
fn a_command_that_says_so_is_refused_while_the_window_waits() {
    let mut declaration = shop("shop");
    let refused = |id: &str| wire::CommandDecl {
        refused_waiting: true,
        ..command(id)
    };
    declaration.commands = vec![refused("shop.mark"), command("shop.tell")];
    let finder = |id: &str, refused_waiting| wire::FinderDecl {
        id: id.to_string(),
        refused_waiting,
        ..Default::default()
    };
    declaration.finders = vec![finder("shop.held", true), finder("shop.free", false)];
    let mut bench = bench(&[], &[declaration]);
    let tiles =
        std::env::temp_dir().join(format!("ifpdf-view-module-tiles-{}", std::process::id()));
    let store = ifpdf_view_drawing::TileStore::open(&tiles, 1 << 30).unwrap();
    bench.files.push(Folder(tiles));
    let cache = ifpdf_view_drawing::TileCache::new(1 << 30, Some(store));
    bench.session.set_tile_cache(cache);
    bench
        .session
        .set_prepare(ifpdf_view_commands::Prepare::Open);
    bench.open("waits");

    let frame = json!({ "page": 1, "left": 9.0, "bottom": 9.0, "right": 90.0, "top": 90.0 });
    let ran = |bench: &mut Bench| {
        [
            ("shop.mark", json!({})),
            ("shop.tell", json!({})),
            ("shop.held.frame", frame.clone()),
            ("shop.held.clear", json!({})),
            ("shop.free.frame", frame.clone()),
        ]
        .map(|(id, settings)| bench.run(id, settings).err().map(|error| error.code))
    };
    assert!(bench.session.waiting(bench.window));
    let refused = Some("view.preparing");
    assert_eq!(ran(&mut bench), [refused, None, refused, None, None]);
    bench.until("the level built", |bench| {
        !bench.session.waiting(bench.window)
    });
    assert_eq!(ran(&mut bench), [None; 5]);
}

/// `app.settings` shows the window at the tab asked for by its id, a module's or one of
/// View's own, and where it stands without one. A tab nobody has and one of an extension that is off
/// or cannot be used are refused, and then no window shows.
#[test]
fn the_settings_open_at_a_tab_by_its_id() {
    let mut own = shop("shop");
    let page = |id: &str, place| wire::SettingsTabDecl {
        id: id.to_string(),
        title: "shop-name".to_string(),
        place,
    };
    own.settings_tabs = vec![
        page("shop.settings", wire::SettingsPlace::Page),
        page("shop.colors", wire::SettingsPlace::Color),
    ];
    let mut bench = bench(&[], &[own]);
    let till = Arc::new(Till::default());
    (bench.r.availability(till.clone())).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");
    let ask = |bench: &mut Bench, settings: Value| {
        let mut cx = RunContext::new(&mut bench.session, Some(bench.window), &bench.jobs);
        let ran = (bench.r.registry()).run_json(&mut cx, "app.settings", settings);
        let shows = cx.take_requests().len();
        (ran.map(|_| shows).map_err(|error| error.code), shows)
    };
    let module = SettingsTab::Module("shop.settings");
    for (at, (settings, tab)) in [
        (json!({ "tab": "shop.settings" }), Some(module)),
        (json!({ "tab": "shop.colors" }), Some(SettingsTab::Color)),
        (json!({ "tab": "memory" }), Some(SettingsTab::Memory)),
        (json!({ "tab": "controls" }), Some(SettingsTab::Controls)),
        // Its name while it held the keys alone.
        (json!({ "tab": "shortcuts" }), Some(SettingsTab::Controls)),
        (json!({}), None),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(ask(&mut bench, settings), (Ok(1), 1));
        assert_eq!(bench.session.settings_asked(), (at as u64 + 1, tab));
    }
    let before = bench.session.settings_asked();
    let by_id = json!({ "tab": "shop.settings" });
    let refused = |code| (Err(code), 0);
    let unknown = ask(&mut bench, json!({ "tab": "shop.other" }));
    assert_eq!(unknown, refused("command.settings"));
    (bench.run("app.extension", json!({ "id": "shop", "on": false }))).expect("off");
    assert_eq!(ask(&mut bench, by_id.clone()), refused("extension.off"));
    let colors = ask(&mut bench, json!({ "tab": "shop.colors" }));
    assert_eq!(colors, refused("extension.off"));
    (bench.run("app.extension", json!({ "id": "shop", "on": true }))).expect("on");
    till.hold(&["shop"]);
    bench.session.poll(&bench.jobs);
    assert_eq!(ask(&mut bench, by_id), refused("extension.unavailable"));
    assert_eq!(bench.session.settings_asked(), before);
}

/// where an extension's pages of settings stand: one that asks for it in the row of tabs, the
/// others behind the buttons of the extension's row in the list, one named "Settings…", more each by
/// its title, and the tab `app.settings` gives for each; one on the Color tab has the button alone.
/// Off, the buttons are dimmed; stopped, they work; of one that cannot be used there are none.
#[test]
fn an_extensions_pages_stand_behind_its_row() {
    let page = |id: &str, title: &str, place| wire::SettingsTabDecl {
        id: id.to_string(),
        title: title.to_string(),
        place,
    };
    let table = |language: &str, ftl: &str| wire::TextTable {
        language: language.to_string(),
        ftl: ftl.to_string(),
    };
    let with = |id: &str, pages: &[wire::SettingsTabDecl]| {
        let mut declaration = shop(id);
        declaration.settings_tabs = pages.to_vec();
        let name = format!("{id}-name = {id}\n");
        // The first brings the shop's words, which are every extension's.
        match id {
            "one" => declaration.texts[0].ftl += &name,
            _ => declaration.texts = vec![table("en", &name)],
        }
        declaration.about.name = format!("{id}-name");
        declaration
    };
    // `none` has no page; `both` a tab and a page, `color` a tab and rows on the Color tab.
    let shops = [
        with(
            "one",
            &[page("one.page", "shop-name", wire::SettingsPlace::Page)],
        ),
        with(
            "two",
            &[
                page("two.first", "shop-name", wire::SettingsPlace::Page),
                page("two.second", "shop-about", wire::SettingsPlace::Page),
            ],
        ),
        with(
            "both",
            &[
                page("both.tab", "shop-name", wire::SettingsPlace::Tab),
                page("both.page", "shop-about", wire::SettingsPlace::Page),
            ],
        ),
        with(
            "color",
            &[
                page("color.tab", "shop-name", wire::SettingsPlace::Tab),
                page("color.rows", "shop-about", wire::SettingsPlace::Color),
            ],
        ),
        with("none", &[]),
    ];
    let mut bench = bench(&[], &shops);
    let till = Arc::new(Till::default());
    (bench.r.availability(till.clone())).expect("the first");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");

    let row = |bench: &Bench| -> Vec<&'static str> {
        let tabs = bench.session.settings_tabs().into_iter();
        tabs.map(|(tab, _)| tab.id())
            .skip(SettingsTab::ALL.len())
            .collect()
    };
    // The buttons of the row of `id`: their words, the tab each opens and whether it works.
    let buttons = |bench: &Bench, id: &str| -> Vec<(String, String, bool)> {
        let Content::List(tab) = (bench.session).settings_content(SettingsTab::Extensions, None)
        else {
            panic!("the tab is a list");
        };
        let Some(Content::List(rows)) = tab.last() else {
            panic!("the tab's rows");
        };
        let items = rows.iter().find_map(|row| match row {
            Content::Row { items, .. } => match &items[..] {
                [_, Content::Toggle { run, .. }, buttons @ ..] if run.settings["id"] == id => {
                    Some(buttons)
                }
                _ => None,
            },
            _ => None,
        });
        (items.expect("its row").iter())
            .map(|item| match item {
                Content::Button {
                    label,
                    run,
                    enabled,
                    ..
                } => {
                    assert_eq!(run.id, "app.settings");
                    let tab = run.settings["tab"].as_str().expect("a tab").to_string();
                    (bench.words("en", label), tab, *enabled)
                }
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let button = |words: &str, tab: &str, on| (words.to_string(), tab.to_string(), on);
    let two = |on| {
        vec![
            button("Shop", "two.first", on),
            button("Sells sizes", "two.second", on),
        ]
    };
    let shown = |bench: &Bench, id: &str| -> Vec<bool> {
        let pages = bench.session.settings_pages().into_iter();
        let own = pages.filter(|page| page.extension == id);
        own.map(|page| page.on).collect()
    };
    let ask = |bench: &mut Bench, tab: &str| {
        let ran = bench.run("app.settings", json!({ "tab": tab }));
        (ran.map(|_| bench.session.settings_asked().1.expect("a tab").id()))
            .map_err(|error| error.code)
    };

    assert_eq!(row(&bench), ["both.tab", "color.tab"]);
    let settings = |tab, on| vec![button("Settings…", tab, on)];
    assert_eq!(buttons(&bench, "one"), settings("one.page", true));
    assert_eq!(buttons(&bench, "two"), two(true));
    assert_eq!(buttons(&bench, "both"), settings("both.page", true));
    assert_eq!(buttons(&bench, "color"), settings("color.rows", true));
    assert!(shown(&bench, "color").is_empty(), "no page with a head");
    assert_eq!(ask(&mut bench, "color.rows"), Ok("color"));
    assert_eq!(buttons(&bench, "none"), []);
    for tab in [
        "one.page",
        "two.first",
        "two.second",
        "both.tab",
        "both.page",
    ] {
        assert_eq!(ask(&mut bench, tab), Ok(tab));
    }

    for id in ["two", "both", "color"] {
        (bench.run("app.extension", json!({ "id": id, "on": false }))).expect("off");
    }
    assert_eq!(row(&bench), [""; 0], "its tab goes with it");
    assert_eq!(buttons(&bench, "two"), two(false), "dimmed");
    assert_eq!(shown(&bench, "two"), [false, false]);
    assert_eq!(ask(&mut bench, "two.second"), Err("extension.off"));

    // Its answer to a page asked for is out of place, which stops it.
    let page = (bench.session).settings_content(SettingsTab::Module("one.page"), None);
    assert!(bench.stopped("one").is_some());
    let again = (bench.session).settings_content(SettingsTab::Module("one.page"), None);
    assert_eq!(page, again, "the page says why");
    assert_eq!(buttons(&bench, "one"), settings("one.page", true));
    assert_eq!(ask(&mut bench, "one.page"), Ok("one.page"));

    till.hold(&["one"]);
    bench.session.poll(&bench.jobs);
    let Content::List(tab) = (bench.session).settings_content(SettingsTab::Extensions, None) else {
        panic!("the tab is a list");
    };
    assert!(!format!("{tab:?}").contains("one.page"), "no button");
    assert_eq!(shown(&bench, "one"), [false]);
    assert_eq!(ask(&mut bench, "one.page"), Err("extension.unavailable"));
}

/// What a guest with rows on the Color tab answers next, in the test's hand.
type Rows = Arc<Mutex<Result<Option<wire::Content>, wire::Failure>>>;

/// A guest with a page on the Color tab.
struct Colored(&'static str, Rows);

impl wire::Guest for Colored {
    fn declare(&self) -> wire::Declaration {
        let id = self.0;
        let mut own = shop(id);
        // The first brings the shop's words, which are every extension's.
        if id != "first" {
            own.texts.clear();
        }
        own.commands = vec![command(&format!("{id}.set"))];
        own.texts.push(wire::TextTable {
            language: "en".to_string(),
            ftl: format!("command-{id}-set = Set\n"),
        });
        own.settings_tabs = vec![wire::SettingsTabDecl {
            id: format!("{id}.colors"),
            title: "shop-name".to_string(),
            place: wire::SettingsPlace::Color,
        }];
        own
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        match request {
            wire::Request::SettingsTab { .. } => {
                self.1.lock().unwrap().clone().map(wire::Response::Content)
            }
            _ => Ok(wire::Response::Done),
        }
    }
}

/// the rows two extensions give stand on the Color tab under View's own, in the order
/// the extensions registered, and no field of them takes the focus by itself. One that answers none,
/// an empty list or a failure, is off or answers another thing than settings leaves the tab as it is
/// without it.
#[test]
fn an_extensions_rows_stand_on_the_color_tab() {
    let color = |bench: &Bench| match (bench.session).settings_content(SettingsTab::Color, None) {
        Content::List(rows) => rows,
        other => panic!("{other:?}"),
    };
    let own = color(&bench(&[], &[]));
    assert!(!own.is_empty());

    let word = |id: &str| wire::Text::Key(id.to_string());
    let row = |label: &str, control| wire::Content::Setting {
        label: word(label),
        control: Box::new(control),
        note: None,
    };
    let two_rows = || {
        vec![
            row("shop-name", wire::Content::Label(word("shop-about"))),
            row("shop-about", wire::Content::Label(word("shop-name"))),
        ]
    };
    let field = wire::Content::Entry {
        label: word("shop-name"),
        list: word("shop-name"),
        value: word("shop-about"),
        takes: wire::Takes::Words,
        rows: Vec::new(),
        tabs: None,
        run: wire::Invocation {
            id: "second.set".to_string(),
            settings: json!({}),
        },
        key: "name".to_string(),
        wide: false,
        entered: None,
        focus: true,
    };
    let field = row("shop-name", wire::Content::List(vec![field]));
    let list = |rows| Ok(Some(wire::Content::List(rows)));
    let first: Rows = Arc::new(Mutex::new(list(two_rows())));
    let second: Rows = Arc::new(Mutex::new(list(vec![field])));

    let mut bench = bench(&[], &[]);
    for (id, rows) in [("first", &first), ("second", &second)] {
        let rows = Arc::clone(rows);
        (bench.r)
            .guest_module(Arc::new(move || Box::new(Colored(id, Arc::clone(&rows)))))
            .expect("the module registers");
    }
    (bench.r.give_points(&mut bench.session)).expect("the points hold");

    let text = |id: &'static str| Text::Key(TextKey::message(id));
    let row = |label, control| Content::Setting {
        label: text(label),
        control: Box::new(control),
        note: None,
    };
    let of_first = [
        row("shop-name", Content::Label(text("shop-about"))),
        row("shop-about", Content::Label(text("shop-name"))),
    ];
    let field = Content::Entry {
        label: text("shop-name"),
        list: text("shop-name"),
        value: text("shop-about"),
        takes: ifpdf_view_commands::Takes::Words,
        rows: Vec::new(),
        tabs: None,
        run: Invocation {
            id: "second.set".to_string(),
            settings: json!({}),
        },
        key: "name".to_string(),
        wide: false,
        entered: None,
        focus: false,
    };
    let of_second = [row("shop-name", Content::List(vec![field]))];
    let all = [&own[..], &of_first, &of_second].concat();
    let without = [&own[..], &of_second].concat();
    assert_eq!(color(&bench), all);

    for (case, answer) in [
        ("none", Ok(None)),
        ("an empty list", list(Vec::new())),
        (
            "a failure",
            Err(wire::Failure::new("shop.closed").arg("shelf", 3)),
        ),
    ] {
        *first.lock().unwrap() = answer;
        assert_eq!(color(&bench), without, "{case}");
    }
    *first.lock().unwrap() = list(two_rows());
    assert_eq!(color(&bench), all, "it goes on");
    let switch = |bench: &mut Bench, on: bool| {
        (bench.run("app.extension", json!({ "id": "first", "on": on }))).expect("the switch");
    };
    switch(&mut bench, false);
    assert_eq!(color(&bench), without, "off");
    switch(&mut bench, true);
    assert_eq!(color(&bench), all, "on again");

    let mut strays = two_rows();
    strays.push(wire::Content::Row {
        items: two_rows(),
        selected: false,
        dimmed: false,
        tooltip: None,
        run: None,
        context: None,
        tree: None,
        hover: None,
    });
    *first.lock().unwrap() = list(strays);
    assert_eq!(color(&bench), without, "a row among them");
    assert!(bench.stopped("first").is_some());
    assert_eq!(bench.stopped("second"), None);
}

/// the choice of the language is the first row of View, where `app.settings` still leads by
/// the id its tab had.
#[test]
fn the_language_is_the_first_row_of_view() {
    let mut bench = bench(&[], &[]);
    (bench.run("app.settings", json!({ "tab": "language" }))).expect("it is known");
    assert_eq!(bench.session.settings_asked().1, Some(SettingsTab::View));
    let Content::List(rows) = bench.session.settings_content(SettingsTab::View, None) else {
        panic!("the tab is a list");
    };
    let Some(Content::Setting { control, .. }) = rows.first() else {
        panic!("a setting");
    };
    let Content::Choice { options, .. } = &**control else {
        panic!("a choice");
    };
    assert!(options.iter().all(|(_, run)| run.id == "app.language"));
}

/// What a guest that offers its panels by its own answer says, in the test's hand, and the panels
/// it was asked of.
#[derive(Default)]
struct Says {
    offered: AtomicBool,
    /// It offers them while its own tool is in hand, in place of `offered`.
    by_tool: AtomicBool,
    /// It answers something else.
    strays: AtomicBool,
    asked: Mutex<BTreeSet<String>>,
}

impl Says {
    /// The panels it was asked of since the last call.
    fn asked(&self) -> Vec<String> {
        let asked = std::mem::take(&mut *self.asked.lock().unwrap());
        asked.into_iter().collect()
    }
}

/// A guest with a section and a drawer offered by its answer ([`Says`]).
struct Offering(Arc<Says>);

impl wire::Guest for Offering {
    fn declare(&self) -> wire::Declaration {
        let mut own = shop("shop");
        for table in &mut own.texts {
            table.ftl.push_str("panel-shop-counter = Counter\n");
        }
        let asked = |id: &str, title: &str, place| wire::PanelDecl {
            title: title.to_string(),
            place,
            contexts: vec![wire::PanelContext::Asked],
            ..panel(id)
        };
        let drawer = wire::PanelPlace::Drawer(wire::Icon::default());
        own.panels = vec![
            asked("shop.shelf", "panel-shop-shelf", wire::PanelPlace::Side),
            asked("shop.counter", "panel-shop-counter", drawer),
        ];
        own.tools = vec![tool("shop.tool")];
        own
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let wire::Request::Offered { window, panel } = request else {
            return Ok(wire::Response::Done);
        };
        self.0.asked.lock().unwrap().insert(panel);
        if self.0.strays.load(Ordering::SeqCst) {
            return Ok(wire::Response::Done);
        }
        let offered = if self.0.by_tool.load(Ordering::SeqCst) {
            let hand = reach.ask(wire::Query::Tool { window })?;
            hand == wire::Answer::Tool(Some("shop.tool".to_string()))
        } else {
            self.0.offered.load(Ordering::SeqCst)
        };
        Ok(wire::Response::Offered(offered))
    }
}

/// a panel its guest offers by its own answer shows only while it says so. A drawer
/// left open is still open once it says so again, whatever tool was picked meanwhile; one offered by
/// the tool in hand closes with it. A guest off or stopped, and one whose section the user closed,
/// is not asked.
#[test]
fn a_panel_shows_while_its_guest_says_so() {
    let mut bench = bench(&[], &[]);
    let says = Arc::new(Says::default());
    let made = Arc::clone(&says);
    (bench.r)
        .guest_module(Arc::new(move || Box::new(Offering(Arc::clone(&made)))))
        .expect("the module registers");
    (bench.r.give_points(&mut bench.session)).expect("the points hold");
    let shown = |bench: &Bench| -> Vec<&'static str> {
        let session = &bench.session;
        let layout = session.layout(bench.window).expect("a frame");
        let holding = session.holding(bench.window);
        // Of every registered panel: an extension that is off is not asked even so.
        (visible_sections(layout, session.panels(), holding).into_iter())
            .chain((session.panels().iter()).filter(|spec| spec.is_drawer() && holding.shows(spec)))
            .map(|panel| panel.id)
            .filter(|id| id.starts_with("shop."))
            .collect()
    };
    let drawer = |bench: &Bench| {
        let arrangement = bench.session.arrangement(bench.window).expect("a frame");
        arrangement.layout.drawer.clone()
    };
    let pick = |bench: &mut Bench, tool: &str| {
        (bench.run("tool.pick", json!({ "id": tool }))).expect("a tool");
    };
    let both = ["shop.shelf", "shop.counter"];
    let open = Some("shop.counter".to_string());
    let say = |says: &AtomicBool, it: bool| says.store(it, Ordering::SeqCst);

    say(&says.offered, true);
    (bench.run("window.drawer", json!({ "id": "shop.counter" }))).expect("the drawer opens");
    assert_eq!(shown(&bench), both);
    say(&says.offered, false);
    assert!(shown(&bench).is_empty(), "it says no");
    says.asked();
    assert!(bench.session.in_sight(bench.window, "shop.shelf"));
    assert!(says.asked().is_empty(), "its answer is taken for yes");
    say(&says.offered, true);
    assert_eq!(
        (shown(&bench), drawer(&bench)),
        (both.to_vec(), open.clone())
    );
    say(&says.offered, false);
    pick(&mut bench, "view.tape");
    say(&says.offered, true);
    let back = (shown(&bench), drawer(&bench));
    assert_eq!(
        back,
        (both.to_vec(), open.clone()),
        "another tool meanwhile"
    );

    says.asked();
    (bench.run(
        "window.section",
        json!({ "id": "shop.shelf", "open": false }),
    ))
    .expect("closed");
    assert_eq!(shown(&bench), ["shop.counter"]);
    assert_eq!(says.asked(), ["shop.counter"], "a closed section");
    (bench.run(
        "window.section",
        json!({ "id": "shop.shelf", "open": true }),
    ))
    .expect("open");

    (bench.run("app.extension", json!({ "id": "shop", "on": false }))).expect("off");
    says.asked();
    assert!(shown(&bench).is_empty(), "off");
    pick(&mut bench, HAND);
    assert!(says.asked().is_empty(), "off, it is not asked");
    (bench.run("app.extension", json!({ "id": "shop", "on": true }))).expect("on");
    assert_eq!(
        (shown(&bench), drawer(&bench)),
        (both.to_vec(), open.clone())
    );

    say(&says.by_tool, true);
    pick(&mut bench, "shop.tool");
    assert_eq!((shown(&bench), drawer(&bench)), (both.to_vec(), open));
    pick(&mut bench, HAND);
    assert_eq!(drawer(&bench), None, "no of the new tool");

    say(&says.by_tool, false);
    say(&says.strays, true);
    assert!(shown(&bench).is_empty(), "another answer");
    let stopped = bench.stopped("shop").expect("it is stopped");
    assert_eq!(stopped, "an answer out of place to `offered`");
    says.asked();
    say(&says.strays, false);
    assert!(shown(&bench).is_empty(), "stopped");
    assert!(!bench.session.in_sight(bench.window, "shop.shelf"));
    assert!(says.asked().is_empty(), "stopped, it is not asked");
}

/// a program that takes View as a library keeps the guard with its own writer: the set
/// taken in the session, asked on another thread. Catches a guard, or the name it tells, that only
/// this crate reaches.
#[test]
fn a_program_asks_before_it_writes_over_an_open_file() {
    let mut bench = bench(&[], &[]);
    bench.open("label");
    let folder = &bench.files.last().expect("the file's folder").0;
    let (label, other) = (folder.join("label.pdf"), folder.join("other.pdf"));
    std::fs::copy(&label, &other).expect("a file not open");
    let open = bench.session.open_files();
    let asked = std::thread::spawn(move || [label, other].map(|target| open.refuse(&target)));
    let refused = Error::new("save.open").arg("name", "label.pdf");
    assert_eq!(asked.join().expect("it answers"), [Err(refused), Ok(())]);
}

/// An extension that lets an opacity be set: a field for every ink but [`BARE`], its command with
/// the effect on an ink or, where its settings name one, on a printing method.
struct Tint {
    declaration: wire::Declaration,
    /// The command of the field it answers with.
    runs: &'static str,
    /// The range of that field.
    range: Option<[f64; 2]>,
    /// The inks and the printing methods it was asked of, each with the percent told.
    asked: Asked,
}

type Asked = Arc<Mutex<Vec<(String, u8)>>>;

/// The ink [`Tint`] has no field for.
const BARE: &str = "Magenta";
const TINT: &str = "shop.tint.set";

impl wire::Guest for Tint {
    fn declare(&self) -> wire::Declaration {
        self.declaration.clone()
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        use wire::{Request, Response};
        Ok(match request {
            Request::Run { settings, .. } => {
                let percent = settings["percent"].as_u64().map(|percent| percent as u8);
                let effect = match settings["method"].as_str() {
                    Some(method) => wire::Effect::MethodOpacity {
                        method: method.to_string(),
                        percent: percent.unwrap_or_default(),
                    },
                    None => wire::Effect::Opacity {
                        ink: settings["ink"].as_str().unwrap_or_default().to_string(),
                        percent,
                    },
                };
                Response::Ran {
                    output: json!({}),
                    effects: vec![effect],
                }
            }
            Request::InkOpacity { .. } | Request::MethodOpacity { .. } => {
                let (of, name, percent) = match request {
                    Request::MethodOpacity { method, percent } => ("method", method, percent),
                    Request::InkOpacity { ink, percent, .. } => ("ink", ink, percent),
                    _ => return Ok(Response::Done),
                };
                let mut asked = self.asked.lock().unwrap();
                asked.push((name.clone(), percent));
                let amount = wire::Content::Amount {
                    label: wire::Text::Plain(String::new()),
                    value: f64::from(percent),
                    decimals: 0,
                    unit: wire::Text::Plain(String::new()),
                    tip: Some(wire::Text::Key("shop-name".to_string())),
                    run: wire::Invocation {
                        id: self.runs.to_string(),
                        settings: json!({ of: name }),
                    },
                    key: "percent".to_string(),
                    enabled: true,
                    length: None,
                    range: self.range,
                    check: None,
                };
                Response::Content((name != BARE).then(|| wire::Content::Stepped {
                    amount: Box::new(amount),
                    step: [1.0, 5.0],
                }))
            }
            _ => Response::Done,
        })
    }
}

/// Its maker, declaring the field for an opacity as `opens` says.
fn tint(opens: bool, runs: &'static str, range: Option<[f64; 2]>) -> (GuestMaker, Asked) {
    let asked = Asked::default();
    let told = asked.clone();
    let make = move || -> Box<dyn wire::Guest> {
        Box::new(Tint {
            declaration: wire::Declaration {
                opacity: opens,
                commands: vec![wire::CommandDecl {
                    settings: json!({
                        "type": "object",
                        "properties": { "ink": {}, "method": {}, "percent": {} },
                    }),
                    ..command(TINT)
                }],
                ..shop("shop.tint")
            },
            runs,
            range,
            asked: told.clone(),
        })
    };
    (Arc::new(make), asked)
}

/// the door for an own opacity of an ink from the extension's side: who is asked
/// for the field, with what, and what an answer or an effect out of place does.
#[test]
fn an_extension_sets_an_inks_opacity() {
    const INK: &str = "Cyan";
    let open = |name: &str, made: Option<GuestMaker>| {
        let mut bench = bench(&["view.opacity"], &[]);
        if let Some(made) = made {
            bench.r.guest_module(made).expect("the module registers");
            (bench.r.give_points(&mut bench.session)).expect("the points hold");
        }
        bench.open(name);
        bench.until("the inks listed", |bench| {
            let view = bench.session.view(bench.window).unwrap();
            view.inks().find(INK).is_some()
        });
        bench
    };
    let field = |bench: &Bench, ink: &str| bench.session.opacity_field(bench.window, ink);
    let drawn = |bench: &Bench| {
        let shown = bench.session.shown_inks(bench.window);
        let ink = shown.inks.iter().find(|ink| ink.name == INK);
        ink.map(|ink| (ink.kind, ink.opacity)).expect("shown")
    };
    let set = |bench: &mut Bench, percent: Value| {
        bench.run(TINT, json!({ "ink": INK, "percent": percent }))
    };
    let opaque = |opacity| (ifpdf_view_drawing::InkKind::Opaque, opacity);

    assert_eq!(field(&open("tint-none", None), INK), None, "nobody to ask");

    let (made, asked) = tint(true, TINT, None);
    let mut bench = open("tint", Some(made));
    let source = drawn(&bench);
    set(&mut bench, json!(60)).expect("set");
    assert_eq!(drawn(&bench), opaque(153));
    let given = field(&bench, INK).expect("a field");
    assert_eq!(
        (given.run.id.as_str(), given.key.as_str(), given.step),
        (TINT, "percent", [1.0, 5.0])
    );
    assert_eq!(given.run.settings, json!({ "ink": INK }));
    assert_eq!(field(&bench, BARE), None, "no field for this ink");
    assert_eq!(
        *asked.lock().unwrap(),
        [(INK.to_string(), 60), (BARE.to_string(), 0)]
    );
    set(&mut bench, Value::Null).expect("the source's again");
    assert_eq!(drawn(&bench), source);
    let unlisted = bench.run(TINT, json!({ "ink": "No such", "percent": 60 }));
    assert_eq!(unlisted.expect_err("refused").code, "ink.unknown");
    assert_eq!(bench.stopped("shop.tint"), None);
    let second = bench.r.guest_module(Arc::new(|| {
        Box::new(Shop(wire::Declaration {
            opacity: true,
            texts: Vec::new(),
            ..shop("shop.other")
        }))
    }));
    let second = second.expect_err("a second owner");
    assert_eq!(
        (second.code, second.get("name"), second.get("first")),
        ("point.taken", Some("opacity"), Some("shop.tint"))
    );
    // beside View's own tool, a module's of its id.
    let mut whole = self::bench(&[], &[]);
    let twin = whole.r.guest_module(maker(&shop("view.opacity")));
    let twin = twin.expect_err("the id is View's");
    assert_eq!(
        (twin.code, twin.get("name")),
        ("extension.taken", Some("view.opacity"))
    );

    for (name, opens, percent) in [
        ("tint-0", true, 0),
        ("tint-100", true, 100),
        ("tint-undeclared", false, 60),
    ] {
        let mut bench = open(name, Some(tint(opens, TINT, None).0));
        let before = drawn(&bench);
        set(&mut bench, json!(percent)).expect_err(name);
        assert!(bench.stopped("shop.tint").is_some(), "{name}");
        assert_eq!(drawn(&bench), before, "{name}");
        assert_eq!(field(&bench, INK), None, "{name}");
    }

    for (name, runs, range, told) in [
        ("tint-foreign", "ink.kind", None, "ink.kind"),
        ("tint-range", TINT, Some([180.0, -180.0]), "range"),
    ] {
        let bench = open(name, Some(tint(true, runs, range).0));
        assert_eq!(field(&bench, INK), None, "{name}");
        let why = bench.stopped("shop.tint").expect(name);
        assert!(why.contains(told), "{why}");
    }
}

/// View's own tool. What its field for a process ink runs sets the ink, its command sets
/// a method, and each refuses 0 and 100 by itself. Defects: a field whose key its command does not
/// know; a number let through, for which View stops the tool.
#[test]
fn views_own_tool_sets_an_ink_and_a_method() {
    const INK: &str = "Cyan";
    let mut bench = bench(&[], &[]);
    bench.open("own-opacity");
    bench.until("the inks listed", |bench| {
        let view = bench.session.view(bench.window).unwrap();
        view.inks().find(INK).is_some()
    });
    let field = bench.session.opacity_field(bench.window, INK);
    let field = field.expect("a field for a process ink");
    let mut settings = field.run.settings.clone();
    settings[&field.key] = json!(60);
    bench.run(&field.run.id, settings).expect("set");
    let flexo = |percent: u8| json!({ "method": "flexo", "percent": percent });
    bench.run("method.opacity", flexo(60)).expect("set");

    let has = |bench: &Bench| {
        let shown = bench.session.shown_inks(bench.window);
        let ink = shown.inks.iter().find(|ink| ink.name == INK);
        let methods = &bench.session.start_arrangement().methods;
        let methods = serde_json::to_value(methods).expect("they are written");
        (ink.expect("shown").opacity, methods)
    };
    let kept = json!([{ "name": "flexo", "kind": "not-set", "percent": 60 }]);
    assert_eq!(has(&bench), (153, kept.clone()), "60 % of 255");
    for percent in [0, 100] {
        let ink = json!({ "ink": INK, "percent": percent });
        for (id, settings) in [("ink.opacity", ink), ("method.opacity", flexo(percent))] {
            let refused = bench.run(id, settings).expect_err("refused");
            assert_eq!(refused.code, "command.settings", "{id} at {percent}");
            assert_eq!(has(&bench), (153, kept.clone()), "{id} at {percent}");
            assert_eq!(bench.stopped("view.opacity"), None, "{id} at {percent}");
        }
    }
}

/// the opacity a printing method brings, from the extension's side: what its effect
/// keeps and what it is asked of the tab's rows, and what an answer or an effect out of place does.
#[test]
fn an_extension_sets_a_methods_opacity() {
    let with = |made: GuestMaker| {
        let mut bench = bench(&["view.opacity"], &[]);
        bench.r.guest_module(made).expect("the module registers");
        (bench.r.give_points(&mut bench.session)).expect("the points hold");
        bench
    };
    let made = |opens| with(tint(opens, TINT, None).0);
    // The Printing Methods tab, asked of the session as the window asks it.
    let tab = |bench: &Bench| {
        let content = (bench.session).settings_content(SettingsTab::Methods, None);
        format!("{content:?}")
    };
    let set = |bench: &mut Bench, method: &str, percent: u8| {
        bench.run(TINT, json!({ "method": method, "percent": percent }))
    };
    let kept = |bench: &Bench| {
        let methods = &bench.session.start_arrangement().methods;
        serde_json::to_value(methods).expect("they are written")
    };

    let mut bench = made(true);
    for (method, percent) in [("", 60), ("flexo", 60), ("Stamp", 40)] {
        set(&mut bench, method, percent).expect(method);
    }
    let methods = json!([
        { "name": "flexo", "kind": "not-set", "percent": 60 },
        { "name": "Stamp", "kind": "not-set", "percent": 40 },
    ]);
    assert_eq!(kept(&bench), methods);
    assert_eq!(bench.stopped("shop.tint"), None);

    for (opens, percent) in [(true, 0), (true, 100), (false, 60)] {
        let mut bench = made(opens);
        set(&mut bench, "flexo", percent).expect_err("refused");
        assert!(bench.stopped("shop.tint").is_some(), "{opens} {percent}");
        assert_eq!(kept(&bench), json!([]), "{opens} {percent}");
    }

    let (tinted, asked) = tint(true, TINT, None);
    let mut bench = with(tinted);
    for percent in [50, 60] {
        asked.lock().unwrap().clear();
        tab(&bench);
        let of_flexo = (asked.lock().unwrap().iter())
            .filter(|(method, _)| method == "flexo")
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(of_flexo, [("flexo".to_string(), percent)]);
        set(&mut bench, "flexo", 60).expect("set");
    }

    // Stopped by its answer, and the same call gives the tab without its door.
    let bench = with(tint(true, "ink.kind", None).0);
    let shown = tab(&bench);
    let why = bench.stopped("shop.tint").expect("stopped");
    assert!(why.contains("ink.kind"), "{why}");
    assert!(!shown.contains("app.method.add"), "{shown}");

    // One that does not know the request goes on; the tab is open, with no Semi-opaque.
    let bench = with(Arc::new(|| {
        Box::new(Shop(wire::Declaration {
            opacity: true,
            ..shop("shop.other")
        }))
    }));
    let shown = tab(&bench);
    assert_eq!(bench.stopped("shop.other"), None);
    assert!(shown.contains("app.method.add"), "{shown}");
    assert!(!shown.contains("kind-semi-opaque"), "{shown}");
}

/// What a guest with buttons for the chosen comment answers next, in the test's hand, and what it was
/// asked of since the test last looked.
struct Buttoned {
    id: &'static str,
    answer: Mutex<Result<Vec<wire::Content>, wire::Failure>>,
    asked: Mutex<Vec<wire::ChosenComment>>,
}

impl Buttoned {
    fn new(id: &'static str) -> Arc<Buttoned> {
        Arc::new(Buttoned {
            id,
            answer: Mutex::new(Ok(Vec::new())),
            asked: Mutex::default(),
        })
    }

    fn say(&self, answer: Result<Vec<wire::Content>, wire::Failure>) {
        *self.answer.lock().unwrap() = answer;
    }

    fn asked(&self) -> Vec<wire::ChosenComment> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    /// Its button, by its place among its own.
    fn button(&self, n: u32) -> wire::Content {
        wire::Content::Button {
            label: wire::Text::Plain(format!("{} {n}", self.id)),
            run: wire::Invocation {
                id: "shop.answer".to_string(),
                settings: json!({ "n": n }),
            },
            enabled: true,
            tip: None,
        }
    }
}

/// The guest itself.
struct Answering(Arc<Buttoned>);

impl wire::Guest for Answering {
    fn declare(&self) -> wire::Declaration {
        let mut own = shop(self.0.id);
        // The first brings the shop's words, which are every extension's.
        if self.0.id != "first" {
            own.texts.clear();
        }
        own.comment_buttons = true;
        own
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let wire::Request::CommentButtons { comment, .. } = request else {
            return Ok(wire::Response::Done);
        };
        self.0.asked.lock().unwrap().push(comment);
        self.0
            .answer
            .lock()
            .unwrap()
            .clone()
            .map(wire::Response::Contents)
    }
}

/// A page with three annotations: "Named", an object of generation 2 with a name, "Bare", written
/// straight into the page's list, and an answer to the first.
fn commented_pdf() -> Vec<u8> {
    let objects = [
        (0, "<< /Type /Catalog /Pages 2 0 R >>"),
        (0, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (
            0,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Resources << >> /Annots [4 2 R \
             << /Type /Annot /Subtype /Text /Rect [50 50 70 70] /Contents (Bare) >> 5 0 R] >>",
        ),
        (
            2,
            "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /NM (one) /Contents (Named) >>",
        ),
        (
            0,
            "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /IRT 4 2 R /Contents (Answered) >>",
        ),
    ];
    let mut out = String::from("%PDF-1.7\n");
    let mut table = String::from("0000000000 65535 f \n");
    for (index, (generation, body)) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} {generation:05} n \n", out.len()));
        out.push_str(&format!("{} {generation} obj\n{body}\nendobj\n", index + 1));
    }
    let (at, size) = (out.len(), objects.len() + 1);
    out.push_str(&format!(
        "xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n"
    ));
    out.into_bytes()
}

/// the extensions with buttons for the chosen comment are told which it is, and their
/// buttons stand under it in the order they registered, before its replies. Nothing chosen, none is
/// asked; what one answers amiss is that one's alone, and an outside extension has no such buttons.
#[test]
fn extensions_have_buttons_under_the_chosen_comment() {
    let guests = [Buttoned::new("first"), Buttoned::new("second")];
    let [first, second] = &guests;
    let drawer = |bench: &Bench| {
        let panel = bench.r.find_panel("view.comments").expect("Comments");
        match panel.content(&PanelView::new(&bench.session, bench.window)) {
            Content::List(rows) => rows,
            other => panic!("{other:?}"),
        }
    };
    let opened = |guests: &[Arc<Buttoned>], name: &str| {
        let mut bench = bench(&[], &[]);
        for guest in guests {
            let guest = Arc::clone(guest);
            (bench.r)
                .guest_module(Arc::new(move || Box::new(Answering(Arc::clone(&guest)))))
                .expect("the module registers");
        }
        (bench.r.give_points(&mut bench.session)).expect("the points hold");
        let folder = format!("ifpdf-view-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        bench.files.push(Folder(folder.clone()));
        let [pdf, beside] = ["box.pdf", "box.xfdf"].map(|name| folder.join(name));
        std::fs::write(&pdf, commented_pdf()).unwrap();
        let form = "<?xml version='1.0' encoding='UTF-8'?>\n\
             <xfdf xmlns='http://ns.adobe.com/xfdf/'><annots><text rect='0,0,9,9'/>\
             <text page='0' rect='0,0,9,9'><contents>Beside</contents></text></annots></xfdf>";
        std::fs::write(&beside, form).unwrap();
        bench.session.set_area(bench.window, 400.0, 400.0, 1.0);
        (bench.run("file.open", json!({ "path": pdf.to_str().unwrap() }))).expect("it opens");
        (bench.run(
            "window.drawer",
            json!({ "id": "view.comments", "open": true }),
        ))
        .expect("the drawer opens");
        bench.session.settle(&bench.jobs);
        (bench, beside.to_str().unwrap().to_string())
    };
    // Chosen by its text, as the list numbers it.
    let choose = |bench: &mut Bench, text: &str| {
        let list = bench.run("comments.list", json!({})).expect("the list");
        let listed = list["comments"].as_array().expect("comments").iter();
        let at = listed.clone().position(|comment| comment["text"] == text);
        let n = at.unwrap_or_else(|| panic!("no {text}: {list}")) + 1;
        (bench.run("comments.show", json!({ "n": n }))).expect("it is shown");
        bench.session.settle(&bench.jobs);
    };
    let (mut bench, path) = opened(&guests, "comment-buttons");
    let (mut without, _) = opened(&[], "comment-without-buttons");

    // (b), (d)
    assert_eq!(drawer(&bench), drawer(&without));
    assert_eq!(
        [first.asked(), second.asked()],
        [vec![], vec![]],
        "no choice"
    );

    // (a)
    let told = |name: Option<&str>, object, beside| wire::ChosenComment {
        page: 1,
        name: name.map(str::to_string),
        object,
        beside,
    };
    let file = wire::CommentFile {
        path: Some(path),
        place: 2,
    };
    for (text, comment) in [
        ("Bare", told(None, None, None)),
        ("Beside", told(None, None, Some(file))),
        ("Named", told(Some("one"), Some([4, 2]), None)),
    ] {
        choose(&mut bench, text);
        choose(&mut without, text);
        assert_eq!(
            drawer(&bench),
            drawer(&without),
            "{text}: no buttons, no room"
        );
        let asked = vec![comment];
        assert_eq!(
            [first.asked(), second.asked()],
            [asked.clone(), asked],
            "{text}"
        );
    }

    // (c)
    let plain = drawer(&without);
    let shown = |bench: &Bench| -> Vec<String> {
        let rows = drawer(bench);
        let own = |row: &Content| match row {
            Content::Button { label, run, .. } if run.id == "shop.answer" => {
                Some(bench.words("en", label))
            }
            _ => None,
        };
        let buttons: Vec<_> = rows.iter().filter_map(own).collect();
        if let Some(at) = rows.iter().position(|row| own(row).is_some()) {
            let at_text = |text: &str| {
                let is = |row: &Content| format!("{row:?}").contains(text);
                rows.iter().position(is).expect("a row")
            };
            assert!(at_text("Named") < at, "under the comment");
            assert_eq!(at_text("Answered").min(at), at, "before the replies");
            let mut rest = rows.clone();
            rest.drain(at..at + buttons.len());
            assert_eq!(rest, plain, "together, and the rest as without them");
        }
        buttons
    };
    first.say(Ok(vec![first.button(1), first.button(2)]));
    second.say(Ok(vec![second.button(1)]));
    assert_eq!(shown(&bench), ["first 1", "first 2", "second 1"]);

    // (e), and one that is off.
    first.say(Err(wire::Failure::new("shop.closed").arg("shelf", 3)));
    assert_eq!(shown(&bench), ["second 1"]);
    first.say(Ok(vec![first.button(1)]));
    assert_eq!(shown(&bench), ["first 1", "second 1"], "it answers again");
    (bench.run("app.extension", json!({ "id": "second", "on": false }))).expect("off");
    second.asked();
    assert_eq!(shown(&bench), ["first 1"]);
    assert_eq!(second.asked(), [], "off, it is not asked");
    (bench.run("app.extension", json!({ "id": "second", "on": true }))).expect("on");

    // (f)
    let label = wire::Content::Label(wire::Text::Plain("first".to_string()));
    first.say(Ok(vec![first.button(1), label]));
    assert_eq!(shown(&bench), ["second 1"]);
    let reason = bench.stopped("first").expect("it is stopped");
    assert_eq!(reason, "an item under a comment that is no button");
    assert_eq!(bench.stopped("second"), None);
    assert_eq!(bench.stopped("view.comments"), None);
    first.asked();
    assert_eq!(shown(&bench), ["second 1"]);
    assert_eq!(first.asked(), [], "stopped, it is not asked");

    // (b), the drawer closed.
    (bench.run(
        "window.drawer",
        json!({ "id": "view.comments", "open": false }),
    ))
    .expect("closed");
    second.asked();
    bench.session.settle(&bench.jobs);
    assert_eq!(second.asked(), [], "closed");

    // (g)
    let outside = Answering(Buttoned::new("first"));
    let refused = Registrar::new().guest(Origin::Outside, Box::new(outside));
    let refused = refused.expect_err("from outside");
    assert_eq!(refused.code, "extension.outside");
    assert!(
        format!("{refused:?}").contains("comment_buttons"),
        "{refused:?}"
    );
}



#[test]
fn a_switch_or_an_arrangement_out_of_place_is_refused() {
    let button = |id: &str, order, name: &str, rank| wire::CommandDecl {
        settings: json!({ "type": "object", "properties": { "on": { "type": "boolean" } } }),
        toolbar: Some(wire::Button {
            place: wire::ToolbarPlace {
                group: 1,
                order,
                ..Default::default()
            },
            switch: Some(wire::SwitchPlace {
                name: name.to_string(),
                rank,
            }),
            ..Default::default()
        }),
        ..command(id)
    };
    let fellow = |second: wire::CommandDecl| wire::Declaration {
        commands: vec![button("shop.one", 1, "shop-name", 0), second],
        checked: ["shop.one", "shop.two"].map(str::to_string).into(),
        ..shop("shop")
    };
    let sound = fellow(button("shop.two", 1, "shop-name", 1));
    let arranged = |id: &str| wire::Declaration {
        arrangements: vec![wire::ArrangementDecl {
            id: id.to_string(),
            hidden: Vec::new(),
        }],
        ..shop("shop")
    };
    let module = |declaration: &wire::Declaration, origin| {
        let mut r = Registrar::new();
        r.add(&ViewExtension).expect("View registers");
        let first = wire::Declaration {
            about: wire::About {
                id: "first".to_string(),
                name: "first-name".to_string(),
                about: "first-name".to_string(),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "first-name = First\n".to_string(),
            }],
            ..arranged("first.view")
        };
        r.guest_module(maker(&first)).expect("the first registers");
        r.guest_made(origin, maker(declaration))
    };
    for declaration in [&sound, &arranged("shop.view")] {
        module(declaration, Origin::Module).expect("it registers");
    }

    let failed = "extension.failed";
    let unchecked = wire::Declaration {
        checked: vec!["shop.one".to_string()],
        ..sound.clone()
    };
    let no_setting = wire::CommandDecl {
        settings: json!({ "type": "object" }),
        ..button("shop.two", 1, "shop-name", 1)
    };
    let wordless = wire::PanelFace {
        word: Some("shop-word".to_string()),
        ..wire::PanelFace::default()
    };
    let wordless = wire::Declaration {
        panels: vec![wire::PanelDecl::new(
            "shop.bench",
            wire::PanelPlace::Work(wordless),
        )],
        ..shop("shop")
    };
    let (own, out) = (Origin::Module, Origin::Outside);
    let cases = [
        (wordless, own, failed, "the word of its panel `shop.bench`"),
        (
            fellow(button("shop.two", 2, "shop-name", 1)),
            own,
            failed,
            "shop.two",
        ),
        (
            fellow(button("shop.two", 1, "shop-name", 0)),
            own,
            failed,
            "shop.two",
        ),
        (unchecked, own, failed, "checked"),
        (fellow(no_setting), own, failed, "`on`"),
        (
            fellow(button("shop.two", 1, "menu-view", 1)),
            own,
            failed,
            "menu-view",
        ),
        (arranged("shop.View"), own, "point.name", "shop.View"),
        (arranged("first.view"), own, "point.taken", "first.view"),
        (
            arranged("shop.view"),
            out,
            "extension.outside",
            "arrangements",
        ),
    ];
    for (declaration, origin, code, named) in cases {
        let error = module(&declaration, origin).expect_err(named);
        assert_eq!(error.code, code, "{named}: {error}");
        assert!(error.to_string().contains(named), "{named}: {error}");
    }
}

/// What the test says to the parts of a canvas, and what they did.
#[derive(Default)]
struct Easel {
    /// Each part made and each gone, by its place.
    notes: Mutex<Vec<String>>,
    shows: Mutex<Canvas>,
    panics: AtomicBool,
}

impl Easel {
    fn note(&self, what: &str, at: &str) {
        (self.notes.lock().expect("whole")).push(format!("{what} {at}"));
    }

    /// What was noted since the last look, in no order of its own.
    fn noted(&self) -> Vec<String> {
        let mut notes = std::mem::take(&mut *self.notes.lock().expect("whole"));
        notes.sort();
        notes
    }
}

struct Sheet(Arc<Easel>, String);

impl Part for Sheet {
    fn show(&mut self, _: &Place<'_>) -> Canvas {
        self.0.shows.lock().expect("whole").clone()
    }

    fn event(&mut self, _: &Place<'_>, _: &Act) -> canvas::Answer {
        assert!(!self.0.panics.load(Ordering::Relaxed), "a torn sheet");
        canvas::Answer::taken()
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        self.0.note("gone", &self.1);
    }
}

const SHELF: &str = "shop.shelf";
/// In place of a panel: over the page.
const PAGE: &str = "page";

/// A guest with the canvas `id` in its panel and in the own window of it.
struct Easeled(&'static str);

impl wire::Guest for Easeled {
    fn declare(&self) -> wire::Declaration {
        let window = Some(wire::OwnWindow::new("shop.open"));
        wire::Declaration {
            commands: vec![command("shop.open")],
            panels: vec![wire::PanelDecl {
                window,
                ..panel(SHELF)
            }],
            ..shop("shop")
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let canvas = || wire::Content::Canvas {
            id: self.0.to_string(),
            ratio: 9.0,
            name: wire::Text::Key("shop-name".to_string()),
        };
        Ok(match request {
            wire::Request::Panel { .. } => wire::Response::Content(Some(canvas())),
            wire::Request::Window { .. } => {
                let title = wire::Text::Key("shop-name".to_string());
                let shown = wire::WindowContent::new(title).picture(canvas());
                wire::Response::Window(Box::new(shown))
            }
            _ => wire::Response::Done,
        })
    }
}

/// View, an extension that stands alone, and the shop, whose guest names the canvas `id` and whose
/// own part registers `sheet` in each of `panels`, or the canvas over the page for [`PAGE`].
fn easeled(
    id: &'static str,
    panels: &'static [&'static str],
    easel: &Arc<Easel>,
) -> Result<Bench, Error> {
    let mut it = bench(&[], &[]);
    it.r.add(&Plain).expect("it registers");
    let easel = Arc::clone(easel);
    let own: OwnPart = Box::new(move |r| {
        for panel in panels {
            let (easel, over) = (Arc::clone(&easel), *panel == PAGE);
            let make = move |at: CanvasAt| {
                let place = match (over, at.own_window) {
                    (true, _) => " page",
                    (_, true) => " own",
                    _ => "",
                };
                let at = format!("{}{place}", at.window.0);
                easel.note("made", &at);
                Box::new(Sheet(Arc::clone(&easel), at)) as Box<dyn Part>
            };
            if over {
                r.page_canvas(Text::Key(TextKey::message("shop-name")), Box::new(make))?;
            } else {
                r.canvas(panel, "sheet", Box::new(make))?;
            }
        }
        Ok(())
    });
    (it.r).guest_module_with(Arc::new(move || Box::new(Easeled(id))), own)?;
    it.session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    it.r.give_points(&mut it.session).expect("the points hold");
    it.window = it.session.open_window();
    Ok(it)
}

impl Bench {
    /// What the shop's panel shows in `window`.
    fn shelf(&self, window: WindowId) -> Content {
        let panel = self.r.find_panel(SHELF).expect("the panel");
        panel.content(&PanelView::new(&self.session, window))
    }

    /// The parts of its canvases, none made yet.
    fn parts(&self) -> CanvasParts {
        self.r.canvas_parts(self.jobs.waker())
    }

    fn sheet(&self, parts: &CanvasParts, window: WindowId) -> CanvasPart {
        let shelf = self.shelf(window);
        match canvas_of(&shelf) {
            Some(canvas) => parts.part(canvas.key).expect("a part"),
            None => panic!("{shelf:?}"),
        }
    }

    fn own_sheet(&self, parts: &CanvasParts, window: WindowId) -> CanvasPart {
        let shown = self.session.window_content(window, SHELF);
        assert_eq!(shown.picture, None);
        let canvas = shown.canvas.expect("a canvas");
        parts.part(canvas.key).expect("a part")
    }

    /// The part over the page of `window`, where a canvas stands there.
    fn over(&self, parts: &CanvasParts, window: WindowId) -> Option<CanvasPart> {
        let found = self.session.page_canvases(window);
        assert!(found.len() <= 1, "{found:?}");
        let canvas = found.into_iter().next()?;
        assert_eq!(self.words("en", &canvas.name), "Shop");
        Some(parts.part(canvas.key).expect("a part"))
    }

    /// Opens in `window` a page whose crop box is smaller than its media box.
    fn open_cropped(&mut self, window: WindowId, name: &str) {
        let boxes = "/MediaBox [0 0 300 300] /CropBox [30 20 270 250]".to_string();
        let page = (boxes, "<< >>".to_string(), b"0 g 50 50 90 90 re f".to_vec());
        let dir = std::env::temp_dir().join(format!(
            "ifpdf-view-over-page-{name}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("a folder");
        let file = dir.join("page.pdf");
        self.files.push(Folder(dir));
        let bytes = ifpdf_view_document::testing::boxed_pages_pdf(&[page]);
        std::fs::write(&file, bytes).expect("a file");
        self.session.set_area(window, 400.0, 400.0, 1.0);
        let path = json!({ "path": file.to_str().expect("a path of Unicode") });
        self.run_in(window, "file.open", path);
        self.session.settle(&self.jobs);
    }

    fn run_in(&mut self, window: WindowId, id: &str, settings: Value) {
        let mut cx = RunContext::new(&mut self.session, Some(window), &self.jobs);
        let ran = self.r.registry().run_json(&mut cx, id, settings);
        ran.unwrap_or_else(|error| panic!("{id}: {error}"));
    }
}

/// The canvas a panel shows, where it shows one.
fn canvas_of(content: &Content) -> Option<&PanelCanvas> {
    match content {
        Content::Own(own) => match ViewKind::of(own) {
            Some(ViewKind::Canvas(canvas)) => Some(canvas),
            _ => None,
        },
        _ => None,
    }
}

struct NoLook;

impl canvas::Look for NoLook {
    fn size(&self, _: canvas::SizeName) -> f64 {
        1.0
    }

    fn text(&self, _: canvas::TextRole, _: &str) -> [f64; 2] {
        [0.0; 2]
    }

    fn rgba(&self, _: canvas::ColorName) -> [u8; 4] {
        [0; 4]
    }
}

/// a canvas has one part for each place, a document window and in it the section or
/// the own window, made once and kept whatever is asked anew; it goes with its place, for every tab
/// an own window showed. An extension switched off keeps its parts. One that panics is stopped
/// with its reason, its parts forgotten and not dropped, and the others run on.
#[test]
fn a_canvas_has_one_part_for_each_place() {
    let easel = Arc::new(Easel::default());
    let mut it = easeled("sheet", &[SHELF], &easel).expect("it registers");
    let [a, b] = [it.window, it.session.open_window()];
    let tab = it.session.open_tab(a);
    let open = WindowRequest::PanelWindow {
        window: a,
        panel: SHELF,
        on: true,
    };
    RunContext::new(&mut it.session, Some(a), &it.jobs).request(open);

    let parts = it.parts();
    let places = |it: &Bench| {
        let (sheet, own) = (|of| it.sheet(&parts, of), |of| it.own_sheet(&parts, of));
        [sheet(a), sheet(b), own(a), own(tab)]
    };
    let first = places(&it);
    (it.run("app.language", json!({ "language": "ru" }))).expect("the language is set");
    parts.settle(&it.session);
    assert_eq!(places(&it), first);
    for (n, part) in first.iter().enumerate() {
        assert!(!first[..n].contains(part), "{part:?} stands in two places");
    }
    drop(first);
    let made = [
        format!("made {}", a.0),
        format!("made {} own", a.0),
        format!("made {}", b.0),
        format!("made {} own", tab.0),
    ];
    assert_eq!(easel.noted(), sorted(made));

    it.session.panel_window_closed(a, SHELF);
    parts.settle(&it.session);
    let gone = [format!("gone {} own", a.0), format!("gone {} own", tab.0)];
    assert_eq!(easel.noted(), sorted(gone));
    it.session.close_window(b);
    parts.settle(&it.session);
    assert_eq!(easel.noted(), [format!("gone {}", b.0)]);

    let kept = it.sheet(&parts, a);
    for (on, shown) in [(false, false), (true, true)] {
        (it.run("app.extension", json!({ "id": "shop", "on": on }))).expect("it is switched");
        parts.settle(&it.session);
        let now = canvas_of(&it.shelf(a)).and_then(|now| parts.part(now.key));
        assert_eq!(now, shown.then(|| kept.clone()), "switched on: {on}");
    }

    let look = NoLook;
    let place = Place::new([10.0, 10.0], 1.0, &look, kept.waker());
    assert!(kept.event(&place, &Act::Focus(true)).taken);
    easel.panics.store(true, Ordering::Relaxed);
    assert_eq!(
        kept.event(&place, &Act::Focus(false)),
        canvas::Answer::passed()
    );
    let why = it.stopped("shop").expect("it is stopped");
    assert!(why.contains("a torn sheet"), "{why}");
    assert_eq!(kept.show(&place), None);
    assert_eq!(it.shelf(a), Content::List(Vec::new()));
    (it.run("plain.sell", json!({}))).expect("another extension's command runs");
    drop(kept);
    it.session.close_window(a);
    parts.settle(&it.session);
    assert_eq!(easel.noted(), [""; 0], "neither made nor dropped");
}





#[test]
fn a_canvas_over_the_page_stands_with_its_document() {
    let easel = Arc::new(Easel::default());
    let mut it = easeled("sheet", &[SHELF, PAGE], &easel).expect("it registers");
    let a = it.window;
    let b = it.session.open_tab(a);
    let parts = it.parts();
    assert_eq!(it.over(&parts, a), None, "no document yet");
    assert_eq!(it.session.page_document(a), None);
    it.open_cropped(a, "first");
    it.open_cropped(b, "second");
    let first = it.over(&parts, a).expect("over the first");
    let second = it.over(&parts, b).expect("over the second");
    assert!(first != second && first != it.sheet(&parts, a));
    let made = [
        format!("made {}", a.0),
        format!("made {} page", a.0),
        format!("made {} page", b.0),
    ];
    assert_eq!(easel.noted(), sorted(made));

    // The same document: turned, nearer, by another area of its pages, in another language, with an
    // opening begun and stopped.
    let number = it.session.page_document(a).expect("a document");
    assert_ne!(it.session.page_document(b), Some(number));
    let known = it.session.view(a).and_then(|view| view.document());
    for (id, settings) in [
        ("view.turn.clockwise", json!({})),
        ("view.zoom.in", json!({})),
        ("view.media", json!({ "shown": true })),
        ("app.language", json!({ "language": "ru" })),
    ] {
        it.run_in(a, id, settings);
        it.session.settle(&it.jobs);
        assert_eq!(it.session.page_document(a), Some(number), "{id}");
    }
    let by_area = it.session.view(a).and_then(|view| view.document());
    assert_ne!(
        by_area, known,
        "the other area is a document of the session's own"
    );
    it.run_in(a, "app.language", json!({ "language": "en" }));
    let path = json!({ "path": it.files[1].0.join("page.pdf").to_str().expect("of Unicode") });
    it.run_in(a, "file.open", path);
    it.run_in(a, "view.draw.stop", json!({}));
    it.session.settle(&it.jobs);
    assert_eq!(it.session.page_document(a), Some(number), "stopped");
    assert_eq!(it.over(&parts, a).as_ref(), Some(&first));

    // Another file in the window: the canvas stays.
    it.open_cropped(a, "third");
    assert_ne!(it.session.page_document(a), Some(number));
    assert_eq!(it.over(&parts, a).as_ref(), Some(&first));

    for (on, stands) in [(false, None), (true, Some(&first))] {
        it.run_in(a, "app.extension", json!({ "id": "shop", "on": on }));
        parts.settle(&it.session);
        assert_eq!(it.over(&parts, a).as_ref(), stands, "switched on: {on}");
    }

    it.run_in(a, "view.link", json!({ "window": b.0 }));
    it.run_in(a, "window.tab.differences", json!({}));
    it.session.settle(&it.jobs);
    let tab = it.session.shown_tab(a).expect("its tab");
    assert!(it.session.is_differences(tab));
    let pages = it.session.view(tab).and_then(|view| view.document());
    assert!(pages.is_some(), "it shows pages");
    assert_eq!(it.over(&parts, tab), None);

    it.session.close_window(b);
    parts.settle(&it.session);
    assert_eq!(easel.noted(), [""; 0], "a widget still has it");
    drop(second);
    assert_eq!(easel.noted(), [format!("gone {} page", b.0)]);

    easel.panics.store(true, Ordering::Relaxed);
    let look = NoLook;
    let place = Place::new([10.0, 10.0], 1.0, &look, first.waker());
    assert_eq!(first.event(&place, &Act::Placed), canvas::Answer::passed());
    assert!(it.stopped("shop").is_some());
    assert_eq!(it.over(&parts, a), None);
    drop(first);
    it.session.close_window(a);
    parts.settle(&it.session);
    assert_eq!(easel.noted(), [""; 0], "forgotten, not dropped");
}

fn sorted<const N: usize>(mut notes: [String; N]) -> [String; N] {
    notes.sort();
    notes
}

/// a canvas out of place is refused at the start, each by its code and what is wrong;
/// one that nobody registered, and a wrong answer of a part, stop the extension with the reason. A
/// rectangle the wrong way round is no wrong answer.
#[test]
fn a_canvas_out_of_place_or_a_wrong_answer_stops_its_extension() {
    let easel = Arc::new(Easel::default());
    let other: &[&[&str]] = &[&["shop.cellar"], &["layers"]];
    for panels in other {
        let error = easeled("sheet", panels, &easel).err().expect(panels[0]);
        assert_eq!(error.code, "extension.failed");
        assert!(error.to_string().contains(panels[0]), "{error}");
    }
    let twice: [&[&str]; 2] = [&[SHELF, SHELF], &[PAGE, PAGE]];
    for panels in twice {
        let error = easeled("sheet", panels, &easel).err().expect("twice");
        assert_eq!(error.code, "point.taken", "{panels:?}");
    }
    let mut it = easeled("sheet", &[SHELF], &easel).expect("it registers");
    let make = |_: CanvasAt| -> Box<dyn Part> { unreachable!("it is refused") };
    let outside = it.r.canvas(SHELF, "other", Box::new(make));
    let over = Text::Plain("Over".to_string());
    for refused in [outside, it.r.page_canvas(over, Box::new(make))] {
        let error = refused.expect_err("outside of an own part");
        assert_eq!(error.code, "extension.failed");
    }

    let it = easeled("nobodys", &[SHELF], &easel).expect("it registers");
    assert_eq!(it.shelf(it.window), Content::List(Vec::new()));
    let why = it.stopped("shop").expect("it is stopped");
    assert!(why.contains("nobodys"), "{why}");
    assert_eq!(easel.noted(), [""; 0], "no part is made");

    let layer = |id: u32, at: f64, x: f64| Layer {
        id,
        at: [1.0, 0.0, 0.0, 1.0, at, 0.0],
        things: Arc::new([Rect {
            rect: [x, 9.0, 0.0, 0.0],
            ..Rect::default()
        }
        .into()]),
        ..Layer::default()
    };
    let named = |id: u32, layer: u32, x: f64| Named {
        id,
        layer,
        rect: [x, 9.0, 0.0, 0.0],
        ..Named::default()
    };
    let canvas = |layers: &[Layer], named: &[Named]| Canvas {
        layers: layers.to_vec(),
        named: named.into(),
        ..Canvas::default()
    };
    let sound = canvas(
        &[layer(1, 0.0, 9.0), layer(2, 5.0, 9.0)],
        &[named(1, 2, 9.0), named(2, 2, 9.0)],
    );
    let nan = f64::NAN;
    for (what, wrong) in [
        ("the place of layer 1", canvas(&[layer(1, nan, 9.0)], &[])),
        ("a thing of layer 1", canvas(&[layer(1, 0.0, nan)], &[])),
        (
            "the named part 7",
            canvas(&[layer(1, 0.0, 9.0)], &[named(7, 1, nan)]),
        ),
        (
            "two layers 1",
            canvas(&[layer(1, 0.0, 9.0), layer(1, 0.0, 9.0)], &[]),
        ),
        (
            "two named parts 7",
            canvas(&[layer(1, 0.0, 9.0)], &[named(7, 1, 9.0), named(7, 1, 9.0)]),
        ),
        (
            "the cut of layer 1",
            canvas(
                &[Layer {
                    cut: Some([0.0, nan, 9.0, 9.0]),
                    ..layer(1, 0.0, 9.0)
                }],
                &[],
            ),
        ),
        (
            "an area",
            Canvas {
                areas: Arc::new([Area {
                    rect: [0.0, 9.0, nan, 9.0],
                    ..Area::default()
                }]),
                ..sound.clone()
            },
        ),
        // Its `Arc` is the one read before, and the layer it is of is gone.
        (
            "of the layer 2",
            Canvas {
                layers: vec![layer(1, 0.0, 9.0)],
                ..sound.clone()
            },
        ),
    ] {
        let it = easeled("sheet", &[SHELF], &easel).expect("it registers");
        let part = it.sheet(&it.parts(), it.window);
        let look = NoLook;
        let place = Place::new([10.0, 10.0], 1.0, &look, part.waker());
        *easel.shows.lock().expect("whole") = sound.clone();
        assert_eq!(part.show(&place), Some(sound.clone()), "before {what}");
        *easel.shows.lock().expect("whole") = wrong;
        assert_eq!(part.show(&place), None, "{what}");
        let why = it.stopped("shop").expect(what);
        assert!(why.contains(what), "{what}: {why}");
    }
}
