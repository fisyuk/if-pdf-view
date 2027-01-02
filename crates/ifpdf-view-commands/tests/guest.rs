//! the one path of extensions over a
//! native test guest: the registrar's refusals hold for a guest, requests and answers cross the
//! border unchanged, settings over 64 KiB are not kept, a failing guest leaves the session
//! working, and an outside guest runs only its own and never replaces a text of View's.

use std::sync::{Arc, Mutex};

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{
    Attendant, Attending, Content, Error, Invocation, Language, Mark, MenuEntry, Mode, Mods,
    Origin, Overlay, PagePoint, PanelView, PointerEvent, PointerKind, Registrar, Reply, RunContext,
    SETTINGS_MAX, Session, SettingsTab, Shape, Space, Style, SurfacePoint, Text, TextKey,
    ToolContext, ToolView, Turn, ViewExtension, ViewKind, WindowId,
};
use ifpdf_view_document::Tilt;
use ifpdf_view_extension as wire;
use serde_json::{Value, json};

mod counting;
mod crossing;

const TABLE: &str =
    "error-probe-bad = Bad { $name }.\nprobe-big = Big dots\nprobe-name = Dot Probe\n";

/// A guest whose answers the test scripts, and which logs every request it gets.
struct Probe {
    declaration: wire::Declaration,
    log: Arc<Mutex<Vec<wire::Request>>>,
}

fn command(id: &str, chord: Option<wire::Chord>) -> wire::CommandDecl {
    wire::CommandDecl {
        id: id.to_string(),
        settings: json!({ "type": "object", "properties": { "n": {}, "size": {} } }),
        output: json!({ "type": "object" }),
        menu: None,
        chord,
        toolbar: None,
        mcp: false,
        ..Default::default()
    }
}

fn tool(id: &str) -> wire::ToolDecl {
    wire::ToolDecl {
        id: id.to_string(),
        chord: None,
        icon: wire::Icon::default(),
        toolbar: None,
        shape: wire::PointerShape::Cross,
        aim: true,
        twice: None,
        ..Default::default()
    }
}

fn declaration(id: &str, commands: &[&str], tools: &[&str]) -> wire::Declaration {
    wire::Declaration {
        about: wire::About {
            id: id.to_string(),
            version: "1.0".to_string(),
            author: "Test".to_string(),
            name: "probe-name".to_string(),
            about: "probe-about".to_string(),
        },
        commands: commands.iter().map(|id| command(id, None)).collect(),
        tools: tools.iter().map(|id| tool(id)).collect(),
        texts: vec![wire::TextTable {
            language: "en".to_string(),
            ftl: TABLE.to_string(),
        }],
        ..Default::default()
    }
}

fn point() -> wire::PagePoint {
    wire::PagePoint {
        page: 1,
        x: 5.0,
        y: 7.0,
    }
}

impl wire::Guest for Probe {
    fn declare(&self) -> wire::Declaration {
        self.declaration.clone()
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        self.log.lock().unwrap().push(request.clone());
        let run = |id: &str| wire::Invocation {
            id: id.to_string(),
            settings: json!({}),
        };
        Ok(match request {
            wire::Request::Run {
                command, settings, ..
            } => match command.as_str() {
                "probe.echo" => {
                    let unit = reach.ask(wire::Query::Unit)?;
                    let stored = reach.ask(wire::Query::Settings)?;
                    wire::Response::Output(json!({
                        "settings": settings,
                        "unit": serde_json::to_value(unit).unwrap(),
                        "stored": serde_json::to_value(stored).unwrap(),
                    }))
                }
                "probe.save" => {
                    let size = settings["size"].as_u64().unwrap() as usize;
                    let text = Value::String("x".repeat(size - 2));
                    reach.ask(wire::Query::Save { settings: text })?;
                    wire::Response::Output(json!({}))
                }
                "probe.fail" => return Err(wire::Failure::new("probe.bad").arg("name", "x")),
                "probe.tell" => {
                    let [how, words] = ["how", "words"].map(|of| settings["n"][of].as_str());
                    let words = words.unwrap_or_default();
                    let failure = |key: &str| wire::Failure::new(key);
                    return Err(match how.unwrap_or_default() {
                        "its error" => failure("probe.bad").arg("name", words).arg("name", words),
                        "no error of its" => failure(words).arg("name", words),
                        "its end" => failure(wire::STOPPED).arg("reason", words),
                        "its end untold" => failure(wire::STOPPED).arg("why", words),
                        _ => panic!("{words}"),
                    });
                }
                "probe.stranger" => {
                    return Err(wire::Failure::new("probe.bad").arg("stranger", "x"));
                }
                "probe.areas" => {
                    return Err(wire::Failure::new("areas.points")
                        .arg("points", 9_000_000)
                        .arg("most", wire::AreaShapes::POINTS_MAX));
                }
                "probe.panic" => panic!("the probe breaks"),
                _ => wire::Response::Done,
            },
            // Its own command, the Hand and its own tool: an outside guest may run each.
            wire::Request::Pointer { event, .. }
                if event.button == Some(wire::PointerButton::Primary) =>
            {
                let pick = |tool: &str| wire::Invocation {
                    id: "tool.pick".to_string(),
                    settings: json!({ "id": tool }),
                };
                let runs = [run("probe.echo"), pick("view.hand"), pick("probe.dot")];
                wire::Response::Reply(wire::Reply::Menu(
                    (runs.into_iter())
                        .map(|run| wire::MenuEntry::Run {
                            label: wire::Text::Key("probe-big".to_string()),
                            run,
                            checked: None,
                            swatch: None,
                        })
                        .collect(),
                ))
            }
            // View's command that switches an extension off, deep in a submenu: it may not.
            wire::Request::Pointer { event, .. }
                if event.button == Some(wire::PointerButton::Middle) =>
            {
                let off = wire::Invocation {
                    id: "app.extension".to_string(),
                    settings: json!({ "id": "view.tape", "on": false }),
                };
                wire::Response::Reply(wire::Reply::Menu(vec![wire::MenuEntry::Submenu {
                    label: wire::Text::Key("probe-big".to_string()),
                    entries: vec![wire::MenuEntry::Run {
                        label: wire::Text::Key("probe-big".to_string()),
                        run: off,
                        checked: None,
                        swatch: None,
                    }],
                }]))
            }
            wire::Request::Pointer { .. } => wire::Response::Reply(wire::Reply::Menu(vec![
                wire::MenuEntry::Run {
                    label: wire::Text::message("probe-big", vec![("name", "a".to_string())]),
                    run: run("probe.echo"),
                    checked: Some(true),
                    swatch: None,
                },
                wire::MenuEntry::Separator,
            ])),
            wire::Request::Overlay { .. } => wire::Response::Marks(vec![wire::Mark {
                space: wire::Space::Page(1),
                shape: wire::Shape::Line([1.0, 2.0], [3.0, 4.0]),
                style: wire::Style::Measure,
            }]),
            wire::Request::Aim { .. } => wire::Response::Aim(wire::Aim::At {
                point: point(),
                line: None,
            }),
            _ => wire::Response::Done,
        })
    }
}

type Log = Arc<Mutex<Vec<wire::Request>>>;

fn probe(declaration: wire::Declaration) -> (Box<dyn wire::Guest>, Log) {
    let log = Log::default();
    let guest = Probe {
        declaration,
        log: Arc::clone(&log),
    };
    (Box::new(guest), log)
}

/// Registers a guest of `origin`, one from outside over its JSON.
fn register(r: &mut Registrar, origin: Origin, guest: Box<dyn wire::Guest>) -> Result<(), Error> {
    r.guest(origin, crossing::of(origin, guest))
}

fn view() -> Registrar {
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View's extension registers");
    r
}

/// A case of refusal: what it is, the guest's origin and declaration, the error's code and one
/// argument.
type Case = (
    &'static str,
    Origin,
    wire::Declaration,
    &'static str,
    (&'static str, &'static str),
);

/// What a registrar holds by name: its extensions, commands and tools, whether the probe's table
/// is among its texts, and a text of View's (Settings' first tab) in English and Russian.
type Holds = (
    Vec<String>,
    Vec<String>,
    Vec<String>,
    bool,
    [Option<String>; 2],
);

fn holds(r: &Registrar) -> Holds {
    let view =
        |tag: &str| (r.text_tables()).get(&Language::new(tag), &TextKey::message(VIEW_TEXT), &[]);
    (
        r.extensions().iter().map(|e| e.to_string()).collect(),
        r.registry()
            .specs()
            .map(|s| s.id.as_str().to_string())
            .collect(),
        r.tools().map(|(_, t)| t.id.to_string()).collect(),
        (r.text_tables()).has(&Language::new("en"), &TextKey::message("probe-big")),
        [view("en"), view("ru")],
    )
}

/// A text of View's an outside table tries to replace.
const VIEW_TEXT: &str = "settings-tab-view";

/// The probe's declaration with one table of `language` in place of its own.
fn with_table(id: &str, language: &str, ftl: &str) -> wire::Declaration {
    wire::Declaration {
        texts: vec![wire::TextTable {
            language: language.to_string(),
            ftl: ftl.to_string(),
        }],
        ..declaration(id, &[], &[])
    }
}

/// The titles View reads by the ids of what the probe declares, and its own texts.
const TITLES: &str = "\
probe-name = Dot Probe
error-probe-bad = Bad
command-probe-echo = Echo
command-probe-codes-frame = Find
command-probe-codes-clear = Clear
tool-probe-dot = Dot
    .description = Puts a dot
check-probe-look = Look
    .menu = Look
panel-probe-rows = Rows
";

/// The registrar's refusals hold for a guest, a refused guest leaves nothing of it registered
/// (the registrar goes on to the next one), and an outside guest never names what is View's: no
/// id, no double click of View's command, no text of View's in any language, no language View
/// does not ship.
#[test]
fn a_guest_meets_every_refusal_of_the_registrar() {
    let refused = |origin, declaration: wire::Declaration| -> Error {
        let (guest, _) = probe(declaration);
        let mut r = view();
        let before = holds(&r);
        let error = register(&mut r, origin, guest).expect_err("refused");
        assert_eq!(holds(&r), before, "a refused guest left a part: {error}");
        error
    };
    let chord = |mods: wire::Mods, key: &str| wire::Chord {
        mods,
        key: key.to_string(),
    };
    let primary = wire::Mods {
        primary: true,
        ..wire::Mods::default()
    };
    let primary_alt = wire::Mods {
        alt: true,
        ..primary
    };
    // One of each thing named by its id, each title in its table beside `other`.
    let whole = |other: &str| wire::Declaration {
        panels: vec![wire::PanelDecl {
            id: "probe.rows".to_string(),
            place: wire::PanelPlace::Side,
            contexts: Vec::new(),
            full_mode: false,
            title: "panel-probe-rows".to_string(),
            window: None,
        }],
        checks: vec![wire::CheckDecl {
            id: "probe.look".to_string(),
            group: wire::CheckGroup::Find,
            icon: wire::Icon::default(),
            tool: None,
        }],
        finders: vec![wire::FinderDecl {
            id: "probe.codes".to_string(),
            ..Default::default()
        }],
        texts: vec![wire::TextTable {
            language: "en".to_string(),
            ftl: format!("{TITLES}{other}"),
        }],
        ..declaration("probe", &["probe.echo"], &["probe.dot"])
    };
    // A title of View's, and of something the guest does not declare.
    let strangers = [
        "panel-view-navigator",
        "panel-probe-other",
        "check-view-coverage",
        "check-probe-other",
        "tool-view-hand",
        "tool-probe-other",
        "command-file-open",
        "command-probe-other",
        "command-probe-codes",
    ];
    // The modes `modes` of the guest `id`, with the field they show the page by.
    let modes = |id: &str, modes: &[(&str, Option<wire::Chord>)]| wire::Declaration {
        modes: (modes.iter())
            .map(|(id, chord)| wire::ModeDecl {
                id: id.to_string(),
                chord: chord.clone(),
                icon: wire::Icon::default(),
            })
            .collect(),
        treats: vec![wire::Field::Outlines],
        ..declaration(id, &["probe.echo"], &[])
    };
    let strangers = strangers.map(|title| -> Case {
        (
            "a table that names a title not its own",
            Origin::Outside,
            whole(&format!("{title} = Hacked\n")),
            "extension.outside",
            ("name", title),
        )
    });
    let cases: [Case; 19] = [
        (
            "an outside id under `view.`",
            Origin::Outside,
            declaration("view.probe", &["view.probe.echo"], &[]),
            "extension.outside",
            ("name", "view.probe"),
        ),
        (
            "an outside id under a prefix View uses",
            Origin::Outside,
            declaration("file", &["file.probe"], &[]),
            "extension.outside",
            ("name", "file"),
        ),
        (
            "a command outside the guest's prefix",
            Origin::Outside,
            declaration("probe", &["probe.echo", "other.echo"], &[]),
            "extension.outside",
            ("name", "other.echo"),
        ),
        (
            "a tool outside the guest's prefix",
            Origin::Outside,
            declaration("probe", &[], &["other.dot"]),
            "extension.outside",
            ("name", "other.dot"),
        ),
        (
            "a reserved chord",
            Origin::BuiltIn,
            wire::Declaration {
                commands: vec![command("probe.echo", Some(chord(primary, "H")))],
                ..declaration("view.probe", &[], &[])
            },
            "command.reserved",
            ("id", "probe.echo"),
        ),
        (
            "a chord taken by View's Magnifier, after a command that registers",
            Origin::Outside,
            wire::Declaration {
                commands: vec![
                    command("probe.echo", None),
                    command("probe.zoom", Some(chord(wire::Mods::default(), "Z"))),
                ],
                ..declaration("probe", &[], &["probe.dot"])
            },
            "command.chord",
            ("id", "probe.zoom"),
        ),
        (
            "a double click that runs View's command",
            Origin::Outside,
            wire::Declaration {
                tools: vec![wire::ToolDecl {
                    twice: Some(wire::Invocation {
                        id: "app.extension".to_string(),
                        settings: json!({ "id": "view.tape", "on": false }),
                    }),
                    ..tool("probe.dot")
                }],
                ..declaration("probe", &[], &[])
            },
            "extension.outside",
            ("name", "app.extension"),
        ),
        (
            "a table that names a text of View's",
            Origin::Outside,
            with_table(
                "probe",
                "ru",
                &format!("probe-big = Big\n{VIEW_TEXT} = Hacked\n"),
            ),
            "extension.outside",
            ("name", VIEW_TEXT),
        ),
        (
            "a table whose prefix is that of a text of View's",
            Origin::Outside,
            with_table("settings", "en", &format!("{VIEW_TEXT} = Hacked\n")),
            "text.taken",
            ("id", VIEW_TEXT),
        ),
        (
            "a table in a language View does not ship",
            Origin::Outside,
            with_table("probe", "de", "probe-big = Big\n"),
            "extension.outside",
            ("name", "de"),
        ),
        (
            "the opacity of an ink, a native one's alone",
            Origin::Outside,
            wire::Declaration {
                opacity: true,
                ..declaration("probe", &[], &[])
            },
            "extension.outside",
            ("name", "opacity"),
        ),
        (
            "a second owner of the repeat",
            Origin::BuiltIn,
            wire::Declaration {
                treats: vec![wire::Field::Repeat],
                ..declaration("view.probe", &[], &[])
            },
            "point.taken",
            ("name", "repeat"),
        ),
        (
            "a mode's id out of the form",
            Origin::BuiltIn,
            modes("view.probe", &[("Probe", None)]),
            "command.id",
            ("id", "Probe"),
        ),
        (
            "a mode under the id of another extension's",
            Origin::BuiltIn,
            modes("view.probe", &[("view.wireframe", None)]),
            "command.taken",
            ("first", "view.modes"),
        ),
        (
            "two modes of one id",
            Origin::BuiltIn,
            modes(
                "view.probe",
                &[("probe.faded", None), ("probe.faded", None)],
            ),
            "command.taken",
            ("first", "view.probe"),
        ),
        (
            "a mode's chord taken by Wireframe",
            Origin::BuiltIn,
            modes(
                "view.probe",
                &[("probe.faded", Some(chord(primary_alt, "Y")))],
            ),
            "command.chord",
            ("taken", "view.wireframe"),
        ),
        (
            "a mode outside the guest's prefix",
            Origin::Outside,
            modes("probe", &[("other.faded", None)]),
            "extension.outside",
            ("name", "other.faded"),
        ),
        (
            "a mode without the field it shows the page by",
            Origin::BuiltIn,
            wire::Declaration {
                treats: Vec::new(),
                ..modes("view.probe", &[("probe.faded", None)])
            },
            "extension.failed",
            (
                "reason",
                "the mode `probe.faded` without the field `outlines`",
            ),
        ),
        (
            "the outlines without a mode",
            Origin::BuiltIn,
            modes("view.probe", &[]),
            "extension.failed",
            ("reason", "the field `outlines` without a mode"),
        ),
    ];
    for (case, origin, declaration, code, (name, value)) in cases.into_iter().chain(strangers) {
        let error = refused(origin, declaration);
        assert_eq!(error.code, code, "{case}: {error}");
        assert_eq!(error.get(name), Some(value), "{case}: {error}");
    }
    let (guest, _) = probe(whole(""));
    let mut r = view();
    register(&mut r, Origin::Outside, guest).expect("a guest within its prefix registers");
    let (again, _) = probe(declaration("probe", &[], &[]));
    let error = register(&mut r, Origin::Outside, again).expect_err("one id once");
    assert_eq!(error.code, "extension.outside", "{error}");
}

struct Bench {
    r: Registrar,
    session: Session,
    window: WindowId,
    jobs: Jobs,
    log: Log,
}

impl Bench {
    fn new() -> Bench {
        let mut r = view();
        let commands = [
            "probe.echo",
            "probe.save",
            "probe.fail",
            "probe.stranger",
            "probe.panic",
        ];
        let (guest, log) = probe(declaration("probe", &commands, &["probe.dot"]));
        register(&mut r, Origin::Outside, guest).expect("the probe registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        Bench {
            r,
            session,
            window,
            jobs: Jobs::new(1, None),
            log,
        }
    }

    fn run(&mut self, id: &str, settings: Value) -> Result<Value, Error> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.r.registry().run_json(&mut cx, id, settings)
    }

    fn last(&self) -> wire::Request {
        self.log.lock().unwrap().last().cloned().expect("a request")
    }
}

/// A request reaches the guest as View sent it, and its answer comes back as View's own.
#[test]
fn requests_and_answers_cross_the_border() {
    let mut bench = Bench::new();
    let output = bench.run("probe.echo", json!({ "n": 1 })).expect("it runs");
    assert_eq!(
        bench.last(),
        wire::Request::Run {
            window: Some(bench.window.0),
            command: "probe.echo".to_string(),
            settings: json!({ "n": 1 }),
        }
    );
    assert_eq!(
        output,
        json!({ "settings": { "n": 1 }, "unit": { "unit": "millimeters" }, "stored": { "settings": null } })
    );

    let mut tool = bench.r.make_tool("probe.dot").expect("the tool is made");
    let event = PointerEvent {
        kind: PointerKind::Down,
        button: Some(ifpdf_view_commands::Button::Secondary),
        mods: Mods::SHIFT,
        surface: SurfacePoint { x: 10.0, y: 20.0 },
        page: Some(PagePoint {
            page: 1,
            x: 5.0,
            y: 7.0,
        }),
    };
    let reply = tool.pointer(&mut ToolContext::new(&bench.session, bench.window), &event);
    assert_eq!(
        bench.last(),
        wire::Request::Pointer {
            window: bench.window.0,
            tool: "probe.dot".to_string(),
            event: wire::PointerEvent {
                kind: wire::PointerKind::Down,
                button: Some(wire::PointerButton::Secondary),
                mods: wire::Mods {
                    shift: true,
                    ..wire::Mods::default()
                },
                surface: [10.0, 20.0],
                page: Some(point()),
            },
        }
    );
    assert_eq!(
        reply,
        Reply::Menu(vec![
            MenuEntry::Run {
                label: Text::Message {
                    key: TextKey::message("probe-big"),
                    args: vec![("name", "a".to_string())],
                },
                run: Invocation::bare("probe.echo"),
                checked: Some(true),
                swatch: None,
            },
            MenuEntry::Separator,
        ])
    );

    let look = ToolView::new(&bench.session, bench.window);
    let mut overlay = Overlay::default();
    tool.overlay(&look, &mut overlay);
    assert_eq!(
        overlay.marks,
        [Mark {
            space: Space::Page(1),
            shape: Shape::Line([1.0, 2.0], [3.0, 4.0]),
            style: Style::Measure,
        }]
    );
    assert_eq!(
        tool.aim(&look),
        ifpdf_view_commands::Aim::At {
            point: PagePoint {
                page: 1,
                x: 5.0,
                y: 7.0
            },
            line: None
        }
    );

    let error = bench.run("probe.fail", json!({})).expect_err("it fails");
    assert_eq!((error.code, error.get("name")), ("probe.bad", Some("x")));
    let error = bench
        .run("probe.stranger", json!({}))
        .expect_err("it fails");
    assert_eq!(
        (error.code, error.get("id")),
        ("extension.failed", Some("probe")),
        "an argument outside its texts: {error}"
    );
}

/// an outside guest's own words of a failure are told in 255 characters, on one
/// line that nothing in them turns, whatever way it fails: its error with its arguments, one it has not, its end, its panic, a
/// command it may not run and a declaration refused. A built-in guest's are View's own: those of a
/// refusal are told whole, on such a line too, those it is stopped for are cut as well.
///
#[test]
fn what_an_outside_guest_says_of_a_failure_is_cut() {
    // The separators of lines and paragraphs, and what turns the text's direction (UAX #9).
    const TURNS: &str =
        "\u{2028}\u{2029}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}";
    let long = "ю".repeat(1 << 16);
    let words = format!("first\r\n{TURNS}\u{1b}second {long}");
    let line = format!("first second {long}");
    let cut = |error: &Error| {
        let told = error.args.iter().map(|(_, value)| value);
        let turns = |c: char| c.is_control() || TURNS.contains(c);
        let fits = |told: &String| told.chars().count() <= 255 && !told.contains(turns);
        let mut names: Vec<&str> = error.args.iter().map(|(name, _)| *name).collect();
        names.dedup();
        assert_eq!(names.len(), error.args.len(), "each argument once");
        assert!(told.clone().all(fits), "{}: over the limit", error.code);
        let named = told.clone().any(|told| told.contains("first second"));
        assert!(named, "{}: its words are told", error.code);
    };
    let guest = |origin| {
        let mut r = view();
        let (guest, _) = probe(declaration("probe", &["probe.tell"], &["probe.dot"]));
        register(&mut r, origin, guest).expect("the probe registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        (r, session, window)
    };
    for how in [
        "its error",
        "no error of its",
        "its end",
        "its end untold",
        "its panic",
    ] {
        let told = |origin| {
            let (r, mut session, window) = guest(origin);
            let jobs = Jobs::new(1, None);
            let mut cx = RunContext::new(&mut session, Some(window), &jobs);
            let settings = json!({ "n": { "how": how, "words": words } });
            (r.registry().run_json(&mut cx, "probe.tell", settings)).expect_err(how)
        };
        cut(&told(Origin::Outside));
        let whole = told(Origin::BuiltIn);
        let stops = matches!(how, "its end" | "its end untold" | "its panic");
        assert_eq!(whole.code == "extension.stopped", stops, "{how}");
        if stops {
            cut(&whole);
        } else {
            let told = whole.args.iter().any(|(_, told)| told.contains(&line));
            assert!(told, "{how}: {} of a built-in one", whole.code);
        }
    }

    let named = format!("other.{words}");
    let refused = |declaration| {
        let error =
            (register(&mut view(), Origin::Outside, probe(declaration).0)).expect_err("refused");
        assert_eq!(error.code, "extension.outside");
        cut(&error);
    };
    refused(declaration("probe", &[&named], &[]));
    refused(wire::Declaration {
        tools: vec![wire::ToolDecl {
            twice: Some(wire::Invocation {
                id: named.clone(),
                settings: json!({}),
            }),
            ..tool("probe.dot")
        }],
        ..declaration("probe", &[], &[])
    });
}

/// an outside guest's code is its own as it spells it, hyphens and dots, one
/// spelling for each text, and begins with `<id>.`.
#[test]
fn an_outside_guests_code_works_as_it_spells_it() {
    let mut declared = declaration("probe", &["probe.tell"], &["probe.dot"]);
    declared.texts[0]
        .ftl
        .push_str("error-probe-too-big = Too big { $name }.\n");
    let mut r = view();
    register(&mut r, Origin::Outside, probe(declared).0).expect("the probe registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let window = session.open_window();
    let jobs = Jobs::new(1, None);
    let mut told = |key: &str| {
        let mut cx = RunContext::new(&mut session, Some(window), &jobs);
        let settings = json!({ "n": { "how": "no error of its", "words": key } });
        (r.registry().run_json(&mut cx, "probe.tell", settings)).expect_err(key)
    };
    // In this order: the first spelling a text is told in is its one.
    for (key, code) in [
        ("probe-too.big", "extension.failed"),
        ("probe.too-big", "probe.too-big"),
        ("probe.too.big", "extension.failed"),
        ("probe.bad", "probe.bad"),
    ] {
        assert_eq!(told(key).code, code, "{key}");
    }
}

/// the refusal of too many points, given back by a native guest's command, is View's own
/// error with its numbers in both languages. A code View does not know, or has no text for, would be
/// read as "failed".
#[test]
fn a_native_guest_tells_of_too_many_points() {
    let mut r = view();
    let (guest, _) = probe(declaration("probe", &["probe.areas"], &["probe.dot"]));
    register(&mut r, Origin::BuiltIn, guest).expect("the probe registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let window = session.open_window();
    let jobs = Jobs::new(1, None);
    let mut cx = RunContext::new(&mut session, Some(window), &jobs);
    let error = (r.registry().run_json(&mut cx, "probe.areas", json!({}))).expect_err("refused");
    assert_eq!(error.code, "areas.points");
    assert_eq!(error.get("points"), Some("9000000"));
    assert_eq!(error.get("most"), Some("8388608"));
    // With no text a language falls back to English, and English to the bare code.
    let texts = [Language::ENGLISH, Language::new("ru")];
    let texts = texts.map(|language| r.text_tables().error(&language, &error));
    for (told, bare) in texts.iter().zip([&error.to_string(), &texts[0]]) {
        let numbers = told.contains("9000000") && told.contains("8388608");
        assert!(numbers && told != bare, "{told}");
    }
}

/// Settings of 64 KiB are kept; one byte more is the guest's failure, and nothing is kept.
#[test]
fn settings_over_64_kib_are_not_kept() {
    let mut bench = Bench::new();
    let stored = |bench: &Bench| {
        let a = bench.session.start_arrangement();
        a.extension_settings
            .get("probe")
            .map(|v| v.to_string().len())
    };
    bench
        .run("probe.save", json!({ "size": SETTINGS_MAX }))
        .expect("64 KiB are kept");
    assert_eq!(stored(&bench), Some(SETTINGS_MAX));
    let error = bench
        .run("probe.save", json!({ "size": SETTINGS_MAX + 1 }))
        .expect_err("one byte more is refused");
    assert_eq!(error.code, "extension.failed", "{error}");
    assert_eq!(stored(&bench), Some(SETTINGS_MAX), "the kept ones stay");
}

/// A guest that panics is stopped for the session: its proxies are inert, its tool gives way to
/// the Hand, View's own commands run.
#[test]
fn a_failing_guest_is_stopped_and_view_runs_on() {
    let mut bench = Bench::new();
    let error = bench.run("probe.panic", json!({})).expect_err("it panics");
    assert_eq!(error.code, "extension.stopped", "{error}");
    assert!(
        error
            .get("reason")
            .is_some_and(|r| r.contains("the probe breaks")),
        "{error}"
    );
    let said = bench.r.text_tables().error(&Language::ENGLISH, &error);
    assert!(said.contains("“Dot Probe”"), "by its title: {said}");
    let count = bench.log.lock().unwrap().len();
    let error = bench.run("probe.echo", json!({})).expect_err("stopped");
    assert_eq!(error.code, "extension.stopped", "{error}");

    let mut tool = bench.r.make_tool("probe.dot").expect("the tool is made");
    let event = PointerEvent {
        kind: PointerKind::Down,
        button: None,
        mods: Mods::NONE,
        surface: SurfacePoint { x: 1.0, y: 1.0 },
        page: None,
    };
    let reply = tool.pointer(&mut ToolContext::new(&bench.session, bench.window), &event);
    assert_eq!(
        reply,
        Reply::Run(Invocation {
            id: "tool.pick".to_string(),
            settings: json!({ "id": "view.hand" }),
        }),
        "its tool gives way to the Hand"
    );
    let mut overlay = Overlay::default();
    tool.overlay(&ToolView::new(&bench.session, bench.window), &mut overlay);
    assert!(overlay.marks.is_empty(), "it draws nothing");
    assert_eq!(bench.log.lock().unwrap().len(), count, "nothing reaches it");

    bench
        .run("tool.pick", json!({ "id": "view.magnifier" }))
        .expect("View's own commands run");
}

/// An outside guest runs its own commands and picks the Hand or its own tool; a run of anything
/// else of View's, even deep in a menu, is refused: the guest is stopped (`extension.outside`)
/// and its tool gives way to the Hand.
#[test]
fn an_outside_guest_runs_only_its_own() {
    let mut bench = Bench::new();
    let mut tool = bench.r.make_tool("probe.dot").expect("the tool is made");
    let press = |button| PointerEvent {
        kind: PointerKind::Down,
        button: Some(button),
        mods: Mods::NONE,
        surface: SurfacePoint { x: 1.0, y: 1.0 },
        page: None,
    };
    let entry = |run: Invocation| MenuEntry::Run {
        label: Text::Key(TextKey::message("probe-big")),
        run,
        checked: None,
        swatch: None,
    };
    let pick = |id: &str| Invocation {
        id: "tool.pick".to_string(),
        settings: json!({ "id": id }),
    };
    let reply = tool.pointer(
        &mut ToolContext::new(&bench.session, bench.window),
        &press(ifpdf_view_commands::Button::Primary),
    );
    assert_eq!(
        reply,
        Reply::Menu(vec![
            entry(Invocation::bare("probe.echo")),
            entry(pick("view.hand")),
            entry(pick("probe.dot")),
        ])
    );
    bench.run("probe.echo", json!({})).expect("not stopped");

    let reply = tool.pointer(
        &mut ToolContext::new(&bench.session, bench.window),
        &press(ifpdf_view_commands::Button::Middle),
    );
    assert_eq!(
        reply,
        Reply::Run(pick("view.hand")),
        "its tool gives way to the Hand"
    );
    let error = bench.run("probe.echo", json!({})).expect_err("stopped");
    assert_eq!(error.code, "extension.stopped", "{error}");
    let reason = error.get("reason").unwrap_or_default();
    assert!(
        reason.contains("extension.outside") && reason.contains("app.extension"),
        "{error}"
    );
    assert!(
        bench.session.extension_on("view.tape"),
        "the Tape Measure is on"
    );
}

/// an extension switched off is offered nowhere a window looks (the palette, the menu's and
/// the toolbar's commands, the tools a chord picks) and refuses every run; its tool in hand gives
/// way to the Hand and its check in use goes off; the switch round-trips through the stored
/// arrangement; on again, it is back. `view.overlap` for a check, `view.tape` for a tool. The four
/// extensions with panels lose their sections and drawers, no command opens one, a guest among
/// them is not asked for its content, and the arrangement keeps the places.
#[test]
fn an_extension_off_is_offered_nowhere() {
    let r = view();
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    let jobs = Jobs::new(1, None);
    let run = |session: &mut Session, id: &str, settings: Value| {
        let mut cx = RunContext::new(session, Some(w), &jobs);
        r.registry().run_json(&mut cx, id, settings)
    };
    let palette = |session: &Session| -> Vec<&str> {
        session.checks().map(|check| check.spec().id).collect()
    };
    let owned = |extension: &str| -> Vec<&str> {
        (r.registry().specs())
            .map(|spec| spec.id.as_str())
            .filter(|id| r.registry().source(id) == Some(extension))
            .collect()
    };
    run(&mut session, "tool.pick", json!({ "id": "view.tape" })).expect("the tape in hand");
    run(&mut session, "check.pick", json!({ "id": "view.overlap" })).expect("overlaps on");
    assert!(palette(&session).contains(&"view.overlap"));
    assert!(!owned("view.tape").is_empty() && !owned("view.overlap").is_empty());

    for id in ["view.tape", "view.overlap"] {
        run(
            &mut session,
            "app.extension",
            json!({ "id": id, "on": false }),
        )
        .expect("off");
    }
    assert_eq!(session.tool(w), Some("view.hand"), "the Hand takes over");
    assert!(session.check(w).is_none(), "the check in use goes off");
    assert!(
        !palette(&session).contains(&"view.overlap"),
        "no palette icon"
    );
    for extension in ["view.tape", "view.overlap"] {
        for id in owned(extension) {
            assert!(!session.offers(id), "{id} offered");
            let error = run(&mut session, id, json!({})).expect_err(id);
            assert_eq!(
                (error.code, error.get("id")),
                ("extension.off", Some(extension))
            );
        }
    }
    assert!(
        !session.offers("view.tape"),
        "no tool button, no chord picks it"
    );
    for (id, settings) in [
        ("tool.pick", json!({ "id": "view.tape" })),
        ("check.pick", json!({ "id": "view.overlap" })),
    ] {
        let error = run(&mut session, id, settings).expect_err(id);
        assert_eq!(error.code, "extension.off", "{id}: {error}");
    }

    let offered = |session: &Session, id: &str| session.offered_panels().iter().any(|p| p.id == id);
    let sections = session.start_arrangement().layout.sections.clone();
    for (extension, panels) in [
        ("view.navigator", &["view.navigator"][..]),
        ("view.document", &["view.document", "view.fonts"]),
    ] {
        assert!(panels.iter().all(|id| offered(&session, id)), "{extension}");
        let off = json!({ "id": extension, "on": false });
        run(&mut session, "app.extension", off).expect("off");
        for id in panels {
            assert!(!offered(&session, id), "{id} offered");
            let spec = session.panels().iter().find(|p| p.id == *id).unwrap();
            let command = match spec.is_side() {
                true => "window.section",
                false => "window.drawer",
            };
            let error = run(&mut session, command, json!({ "id": id })).expect_err(id);
            assert_eq!(
                (error.code, error.get("id")),
                ("extension.off", Some(extension))
            );
            let panel = r.find_panel(id).expect("registered");
            if r.guests().iter().any(|guest| guest.id() == extension) {
                let content = panel.content(&PanelView::new(&session, w));
                assert!(matches!(content, Content::List(items) if items.is_empty()));
            }
        }
        let on = json!({ "id": extension, "on": true });
        run(&mut session, "app.extension", on).expect("on");
        assert!(panels.iter().all(|id| offered(&session, id)), "{extension}");
    }
    assert_eq!(
        session.start_arrangement().layout.sections,
        sections,
        "kept"
    );

    let stored = session.start_arrangement().to_json();
    let mut next = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut next).expect("the points hold");
    next.set_start_arrangement(ifpdf_view_commands::Arrangement::from_json(&stored).unwrap());
    assert!(!next.extension_on("view.tape") && !next.extension_on("view.overlap"));
    assert!(next.extension_on("view.gauge"), "the others stay on");
    assert!(
        !palette(&next).contains(&"view.overlap"),
        "off after a restart"
    );

    for id in ["view.tape", "view.overlap"] {
        run(
            &mut session,
            "app.extension",
            json!({ "id": id, "on": true }),
        )
        .expect("on");
    }
    assert!(palette(&session).contains(&"view.overlap"), "back");
    run(&mut session, "tool.pick", json!({ "id": "view.tape" })).expect("back in hand");
    assert!(
        session.start_arrangement().extensions.is_empty(),
        "stored only off"
    );
}



#[test]
fn the_core_is_no_extension() {
    let r = view();
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    let jobs = Jobs::new(1, None);
    let mut cx = RunContext::new(&mut session, Some(w), &jobs);
    let off = json!({ "id": "view", "on": false });
    let error = (r.registry().run_json(&mut cx, "app.extension", off)).expect_err("refused");
    assert_eq!(error.code, "command.settings", "{error}");
    let mut stored = session.start_arrangement().clone();
    stored.extensions.insert("view".to_string(), false);
    session.set_start_arrangement(stored);
    for id in ["app.extension", "app.settings", "tool.pick"] {
        assert!(session.offers(id), "{id} offered");
    }
}

/// Whether the finding guest's job runs its `Work`.
static WORKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A guest with a finder and a tool that drags its frame: one piece planned, whose `Work`
/// runs until its reach says it is canceled, or 30 s pass.
#[derive(Default)]
struct Finding {
    planned: bool,
}

impl wire::Guest for Finding {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("finding", &[], &[]);
        declaration.texts.clear();
        declaration.finders = vec![wire::FinderDecl {
            id: "finding.codes".to_string(),
            ..Default::default()
        }];
        declaration.tools = vec![wire::ToolDecl {
            aim: false,
            frame: Some("finding.codes".to_string()),
            ..tool("finding.reader")
        }];
        declaration
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            // A frame's piece, once; nothing of the page.
            wire::Request::Plan { frame: Some(_), .. }
                if !std::mem::replace(&mut self.planned, true) =>
            {
                wire::Response::Plan(Some(wire::Piece {
                    page: 1,
                    region: [0, 0, 16, 16],
                    ppi: 72,
                    plates: vec!["Black".to_string()],
                    reader: wire::Reader::Guest(json!({})),
                    red: false,
                }))
            }
            wire::Request::Plan { .. } => wire::Response::Plan(None),
            wire::Request::Work { .. } => {
                WORKING.store(true, std::sync::atomic::Ordering::SeqCst);
                let start = std::time::Instant::now();
                while start.elapsed() < std::time::Duration::from_secs(30) {
                    if reach.ask(wire::Query::Canceled)? == wire::Answer::Canceled(true) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                wire::Response::Output(json!({}))
            }
            wire::Request::Overlay { .. } => wire::Response::Marks(Vec::new()),
            wire::Request::Options { .. } => wire::Response::Content(None),
            wire::Request::Shape { .. } => wire::Response::Shape(wire::PointerShape::Cross),
            _ => wire::Response::Done,
        })
    }
}

/// a frame dragged by a guest's tool is read in a job of the guest's own
/// instance; Stop Drawing cancels it, its reach says so, and the one thread of the pool is free
/// again within 5 s (principle 8).
#[test]
fn a_guest_job_sees_stop_drawing() {
    use std::time::{Duration, Instant};
    let mut r = view();
    let make: ifpdf_view_commands::GuestMaker = Arc::new(|| Box::new(Finding::default()));
    r.guest_made(Origin::BuiltIn, make)
        .expect("the finding guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    session.set_area(w, 800.0, 600.0, 1.0);
    let jobs = Jobs::new(1, None);
    let dir = std::env::temp_dir().join(format!("ifpdf-82-t6-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("t6.pdf");
    std::fs::write(&pdf, ifpdf_view_document::testing::marked_pdf("Dragged")).unwrap();
    let run = |session: &mut Session, id: &str, settings: Value| {
        let mut cx = RunContext::new(session, Some(w), &jobs);
        r.registry().run_json(&mut cx, id, settings)
    };
    let settle = |session: &mut Session, until: &dyn Fn(&Session) -> bool, what: &str| {
        let start = Instant::now();
        while !until(session) {
            session.poll(&jobs);
            assert!(start.elapsed() < Duration::from_secs(60), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    run(
        &mut session,
        "file.open",
        json!({ "path": pdf.to_str().unwrap() }),
    )
    .expect("it opens");
    settle(&mut session, &|s| !s.busy(), "the page is drawn");
    run(&mut session, "tool.pick", json!({ "id": "finding.reader" })).expect("the tool in hand");

    let mut tool = r.make_tool("finding.reader").expect("the tool is made");
    let at = |kind, x: f64| PointerEvent {
        kind,
        button: Some(ifpdf_view_commands::Button::Primary),
        mods: Mods::NONE,
        surface: SurfacePoint { x, y: x },
        page: Some(PagePoint {
            page: 1,
            x: x / 4.0,
            y: x / 4.0,
        }),
    };
    let mut reply = Reply::Ignored;
    for event in [
        at(PointerKind::Down, 100.0),
        at(PointerKind::Move, 200.0),
        at(PointerKind::Up, 200.0),
    ] {
        reply = tool.pointer(&mut ToolContext::new(&session, w), &event);
    }
    let Reply::Run(hold) = reply else {
        panic!("the drag holds a frame: {reply:?}");
    };
    assert_eq!(hold.id, "finding.codes.frame");
    run(&mut session, &hold.id, hold.settings).expect("the frame is held");
    settle(
        &mut session,
        &|_| WORKING.load(std::sync::atomic::Ordering::SeqCst),
        "the guest's job works",
    );

    run(&mut session, "view.draw.stop", json!({})).expect("Stop Drawing");
    let stopped = Instant::now();
    let free = jobs.spawn(ifpdf_view_commands::jobs::Job::new(|_| Ok(Box::new(()))));
    while free.try_result().is_none() {
        session.poll(&jobs);
        assert!(
            stopped.elapsed() < Duration::from_secs(5),
            "the job keeps the pool's thread after Stop Drawing"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A marked page in a fresh folder of its own, removed when dropped.
struct Page {
    dir: std::path::PathBuf,
    pdf: std::path::PathBuf,
}

impl Page {
    fn new(name: &str) -> Page {
        Page::of(name, ifpdf_view_document::testing::marked_pdf("Guest"))
    }

    /// The file `bytes` in a fresh folder of its own.
    fn of(name: &str, bytes: Vec<u8>) -> Page {
        let dir = std::env::temp_dir().join(format!("ifpdf-82-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = dir.join("page.pdf");
        std::fs::write(&pdf, bytes).unwrap();
        Page { dir, pdf }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Polls `session` until `until` holds, at most 60 s.
fn settle(session: &mut Session, jobs: &Jobs, until: &dyn Fn(&Session) -> bool, what: &str) {
    let start = std::time::Instant::now();
    while !until(session) {
        session.poll(jobs);
        assert!(
            start.elapsed() < std::time::Duration::from_secs(60),
            "{what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Why the guest `id` of `r` is stopped, if it is.
fn stopped(r: &Registrar, id: &str) -> Option<String> {
    (r.guests().iter())
        .find(|hosted| hosted.id() == id)
        .and_then(|hosted| hosted.stopped())
}

/// A guest owning the repeat, answering it with `repeat`, and counting the asks.
struct Repeating {
    repeat: wire::Repeat,
    asked: Arc<std::sync::atomic::AtomicUsize>,
}

impl wire::Guest for Repeating {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("repeating", &[], &[]);
        declaration.texts.clear();
        declaration.treats = vec![wire::Field::Repeat];
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Treatment {
                field: wire::Field::Repeat,
                ..
            } => {
                (self.asked).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                wire::Response::Treatment(Some(wire::Treatment::Repeat(self.repeat.clone())))
            }
            _ => wire::Response::Done,
        })
    }
}

/// A page at an angle repeats nothing, though the owner of the repeat answers one unasked, and
/// repeats again once upright.
#[test]
fn a_guests_repeat_gives_way_to_an_angle() {
    let page = Page::new("repeat-angle");
    let mut r = Registrar::new();
    let make: ifpdf_view_commands::GuestMaker = Arc::new(|| {
        Box::new(Repeating {
            repeat: wire::Repeat {
                frame: [0.0, 0.0, 20.0, 20.0],
                step: [20.0, 20.0],
                repeats: [true, true],
                cut: None,
                faults: None,
            },
            asked: Arc::default(),
        })
    });
    r.guest_made(Origin::BuiltIn, make)
        .expect("the repeating guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    session.set_area(w, 800.0, 600.0, 1.0);
    let jobs = Jobs::new(1, None);
    let source = ifpdf_view_commands::Source::Path(page.pdf.clone());
    session.open(w, source, &jobs);
    for (thousandths, axes) in [(0, Some([true; 2])), (10_000, None), (0, Some([true; 2]))] {
        let tilt = Tilt::of(thousandths).expect("an angle");
        session.look(w, None, |turn, _| (turn, tilt));
        let seen = |s: &Session| {
            let view = s.view(w).expect("the window");
            view.page_size().is_some() && !s.busy()
        };
        settle(&mut session, &jobs, &seen, "the page is drawn");
        let view = session.view(w).expect("the window");
        assert_eq!((view.tilt(), view.repeat_axes()), (tilt, axes));
    }
}

/// An outside guest is untrusted (principle 8): a repeat whose frame is off the page or not
/// finite, or whose step is none or past the core's limits, is refused and the guest stopped;
/// a repeat inside the page is taken.
#[test]
fn a_hostile_repeat_is_refused() {
    let page = Page::new("repeat");
    let repeat = |frame: [f64; 4], step: [f64; 2]| wire::Repeat {
        frame,
        step,
        repeats: [true, true],
        cut: None,
        faults: None,
    };
    let rows = [
        (
            "inside the page",
            repeat([0.0, 0.0, 20.0, 20.0], [20.0, 20.0]),
            false,
        ),
        (
            "off the page",
            repeat([0.0, 0.0, 1.0e6, 20.0], [1.0e6, 20.0]),
            true,
        ),
        (
            "not finite",
            repeat([0.0, 0.0, f64::NAN, 20.0], [20.0, 20.0]),
            true,
        ),
        ("no step", repeat([0.0, 0.0, 20.0, 20.0], [0.0, 20.0]), true),
        (
            "a step past twice the side",
            repeat([0.0, 0.0, 20.0, 20.0], [41.0, 20.0]),
            true,
        ),
        (
            "a step under half the side",
            repeat([0.0, 0.0, 20.0, 20.0], [20.0, 9.0]),
            true,
        ),
    ];
    for (what, repeat, refused) in rows {
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut r = Registrar::new();
        let (answer, count) = (repeat.clone(), Arc::clone(&asked));
        let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
            Box::new(Repeating {
                repeat: answer.clone(),
                asked: Arc::clone(&count),
            })
        });
        r.guest_made(Origin::BuiltIn, make)
            .expect("the repeating guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let w = session.open_window();
        session.set_area(w, 800.0, 600.0, 1.0);
        let jobs = Jobs::new(1, None);
        session.open(
            w,
            ifpdf_view_commands::Source::Path(page.pdf.clone()),
            &jobs,
        );
        let seen = |s: &Session| {
            asked.load(std::sync::atomic::Ordering::SeqCst) > 0 && !s.busy()
                || stopped(&r, "repeating").is_some()
        };
        settle(&mut session, &jobs, &seen, what);
        assert_eq!(
            stopped(&r, "repeating").is_some(),
            refused,
            "{what}: {:?}",
            stopped(&r, "repeating")
        );
    }
}

/// An outside guest with a mode of the window, which keeps `artwork` of the page's color.
struct Faded {
    artwork: Arc<std::sync::atomic::AtomicU8>,
}

impl wire::Guest for Faded {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            modes: vec![wire::ModeDecl {
                id: "faded.page".to_string(),
                ..Default::default()
            }],
            treats: vec![wire::Field::Outlines],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "command-faded-page = Faded\n    .description = Show the page faded.\n"
                    .to_string(),
            }],
            ..declaration("faded", &[], &[])
        }
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Treatment { .. } => {
                wire::Response::Treatment(Some(wire::Treatment::Outlines(wire::Outlines {
                    artwork: self.artwork.load(std::sync::atomic::Ordering::SeqCst),
                    images: false,
                })))
            }
            wire::Request::ModeOptions { mode, .. } => {
                wire::Response::Contents(vec![wire::Content::Label(wire::Text::Plain(mode))])
            }
            _ => wire::Response::Done,
        })
    }
}

/// an outside extension's mode of the window goes on, its title and its own line on
/// the options bar; an answer over the page's whole color stops it: the window is back in Preview,
/// told once why, and the mode does not go on again.
#[test]
fn an_outside_mode_goes_on_until_its_extension_is_stopped() {
    let page = Page::new("faded");
    let artwork = Arc::new(std::sync::atomic::AtomicU8::new(100));
    let mut r = view();
    let guest = Faded {
        artwork: Arc::clone(&artwork),
    };
    (r.guest(Origin::Outside, Box::new(guest))).expect("the guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    session.set_area(w, 800.0, 600.0, 1.0);
    let jobs = Jobs::new(1, None);
    let source = || ifpdf_view_commands::Source::Path(page.pdf.clone());
    session.open(w, source(), &jobs);
    let done = |session: &Session| !session.busy();
    settle(&mut session, &jobs, &done, "the page is drawn");
    let run = |session: &mut Session, id: &str| {
        let mut cx = RunContext::new(session, Some(w), &jobs);
        r.registry().run_json(&mut cx, id, json!({}))
    };
    let mode = |session: &Session| session.view(w).expect("the window").mode();
    let told = |session: &Session| {
        let view = session.view(w).expect("the window");
        view.message().map(|error| error.code)
    };

    run(&mut session, "faded.page").expect("the mode goes on");
    settle(&mut session, &jobs, &done, "the mode is drawn");
    assert_eq!(mode(&session), Mode::Of("faded.page"));
    let title = TextKey::message("command-faded-page");
    assert_eq!(
        session.mode_options(w),
        [
            Content::Label(Text::Key(title)),
            Content::Label(Text::Plain("faded.page".to_string())),
        ]
    );
    assert_eq!((stopped(&r, "faded"), told(&session)), (None, None));

    artwork.store(101, std::sync::atomic::Ordering::SeqCst);
    run(&mut session, "view.boxes").expect("the window is read again");
    let over = |session: &Session| stopped(&r, "faded").is_some() && !session.busy();
    settle(&mut session, &jobs, &over, "101 stops it");
    session.poll(&jobs);
    assert_eq!(mode(&session), Mode::Preview);
    assert_eq!(told(&session), Some("extension.stopped"));
    // Another document takes the message away, and it is not told again.
    session.open(w, source(), &jobs);
    settle(&mut session, &jobs, &done, "the page is drawn again");
    let again = run(&mut session, "faded.page").expect_err("a stopped extension's mode");
    assert_eq!(again.code, "extension.stopped");
    settle(&mut session, &jobs, &done, "nothing follows");
    assert_eq!((mode(&session), told(&session)), (Mode::Preview, None));
}

/// A guest whose tool declares the painted edges, answering what it reads now with `answer`, and
/// counting the asks.
struct WantsReads {
    answer: wire::Response,
    asked: Arc<std::sync::atomic::AtomicUsize>,
}

impl wire::Guest for WantsReads {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("reading", &[], &[]);
        declaration.texts.clear();
        declaration.tools = vec![wire::ToolDecl {
            reads: vec![wire::Read::Geometry],
            ..tool("reading.tool")
        }];
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Reads { .. } => {
                (self.asked).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                self.answer.clone()
            }
            wire::Request::Overlay { .. } => wire::Response::Marks(Vec::new()),
            wire::Request::Options { .. } => wire::Response::Content(None),
            wire::Request::Shape { .. } => wire::Response::Shape(wire::PointerShape::Cross),
            _ => wire::Response::Done,
        })
    }
}




#[test]
fn a_hostile_reads_answer_is_refused() {
    let page = Page::new("reads");
    let reads = |reads: &[wire::Read]| wire::Response::Reads(reads.to_vec());
    let rows = [
        ("the declared read", reads(&[wire::Read::Geometry]), false),
        ("none now", reads(&[]), false),
        ("a read not declared", reads(&[wire::Read::Letters]), true),
        ("an answer out of place", wire::Response::Done, true),
    ];
    for (what, answer, refused) in rows {
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut r = view();
        let count = Arc::clone(&asked);
        let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
            let guest = Box::new(WantsReads {
                answer: answer.clone(),
                asked: Arc::clone(&count),
            });
            crossing::of(Origin::Outside, guest)
        });
        r.guest_made(Origin::Outside, make)
            .expect("the reading guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let w = session.open_window();
        session.set_area(w, 800.0, 600.0, 1.0);
        let jobs = Jobs::new(1, None);
        session.open(
            w,
            ifpdf_view_commands::Source::Path(page.pdf.clone()),
            &jobs,
        );
        settle(&mut session, &jobs, &|s| !s.busy(), what);
        let mut cx = RunContext::new(&mut session, Some(w), &jobs);
        (r.registry())
            .run_json(&mut cx, "tool.pick", json!({ "id": "reading.tool" }))
            .expect("the tool in hand");
        let seen = |s: &Session| {
            asked.load(std::sync::atomic::Ordering::SeqCst) > 0 && !s.busy()
                || stopped(&r, "reading").is_some()
        };
        settle(&mut session, &jobs, &seen, what);
        assert_eq!(
            stopped(&r, "reading").is_some(),
            refused,
            "{what}: {:?}",
            stopped(&r, "reading")
        );
    }
}

/// A guest whose finder plans one piece, `piece`, of a frame or, with `whole`, of the page, and
/// records the plates its job got.
struct Naming {
    piece: wire::Piece,
    whole: bool,
    worked: Arc<Mutex<Option<Vec<wire::Plate>>>>,
}

impl wire::Guest for Naming {
    fn declare(&self) -> wire::Declaration {
        Finding::default().declare()
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Plan { frame, .. } => {
                let asked = frame.is_none() == self.whole;
                wire::Response::Plan(asked.then(|| self.piece.clone()))
            }
            wire::Request::Work { plates, .. } => {
                *self.worked.lock().unwrap() = Some(plates);
                wire::Response::Output(json!({}))
            }
            wire::Request::Overlay { .. } => wire::Response::Marks(Vec::new()),
            wire::Request::Options { .. } => wire::Response::Content(None),
            wire::Request::Shape { .. } => wire::Response::Shape(wire::PointerShape::Cross),
            _ => wire::Response::Done,
        })
    }
}

/// A piece of the page's first 16 × 16 pixels at 72 ppi naming `plates`, read by the guest.
fn piece(plates: &[&str]) -> wire::Piece {
    wire::Piece {
        page: 1,
        region: [0, 0, 16, 16],
        ppi: 72,
        plates: plates.iter().map(|plate| plate.to_string()).collect(),
        reader: wire::Reader::Guest(json!({})),
        red: false,
    }
}

/// A frame held on `page` and read by a guest whose finder plans `piece`: whether the guest is
/// stopped, and the plates its job got, where it ran.
fn frame_read(page: &Page, piece: wire::Piece, what: &str) -> (bool, Option<Vec<wire::Plate>>) {
    piece_read(page, piece, what, Origin::BuiltIn, false)
}

/// [`frame_read`] by an extension of `origin`, one from outside too in this process: what it plans
/// has no JSON, and View's own refusal is what is tested. With `whole` the piece is planned for
/// the page, and no frame is held.
fn piece_read(
    page: &Page,
    piece: wire::Piece,
    what: &str,
    origin: Origin,
    whole: bool,
) -> (bool, Option<Vec<wire::Plate>>) {
    let worked = Arc::new(Mutex::new(None));
    let mut r = view();
    let flag = Arc::clone(&worked);
    let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
        Box::new(Naming {
            piece: piece.clone(),
            whole,
            worked: Arc::clone(&flag),
        })
    });
    r.guest_made(origin, make)
        .expect("the naming guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    session.set_area(w, 800.0, 600.0, 1.0);
    let jobs = Jobs::new(1, None);
    session.open(
        w,
        ifpdf_view_commands::Source::Path(page.pdf.clone()),
        &jobs,
    );
    settle(&mut session, &jobs, &|s| !s.busy(), "the page is drawn");
    if !whole {
        let frame = json!({ "page": 1, "left": 0.0, "bottom": 0.0, "right": 40.0, "top": 40.0 });
        let mut cx = RunContext::new(&mut session, Some(w), &jobs);
        let held = r.registry().run_json(&mut cx, "finding.codes.frame", frame);
        held.unwrap_or_else(|error| panic!("{what}: the frame is held: {error}"));
    }
    let ends = |s: &Session| {
        let state = s
            .frame_held_by(w, "finding.codes")
            .map(|frame| &frame.state);
        let failed = matches!(state, Some(ifpdf_view_commands::FrameState::Failed(_)));
        failed || worked.lock().unwrap().is_some() || stopped(&r, "finding").is_some()
    };
    settle(&mut session, &jobs, &ends, what);
    let got = worked.lock().unwrap().take();
    (stopped(&r, "finding").is_some(), got)
}

/// A piece naming no plate or one plate twice is refused before anything renders: the guest is
/// stopped and its job never runs; a piece naming one plate is read. One naming more plates than
/// the store holds of its tiles, the page having none of them, is an error: no job makes them. A
/// pass planned for a frame and a reading of codes planned for the page are refused too.
#[test]
fn a_hostile_piece_is_refused() {
    let page = Page::new("piece");
    let rows: [(&str, Vec<&str>, bool); 3] = [
        ("one plate", vec!["Black"], false),
        ("no plate", vec![], true),
        ("a plate twice", vec!["Black", "Black"], true),
    ];
    for (what, plates, refused) in rows {
        let (stopped, got) = frame_read(&page, piece(&plates), what);
        assert_eq!((stopped, got.is_some()), (refused, !refused), "{what}");
    }
    let names: Vec<String> = (0..40_000).map(|n| format!("Plate {n}")).collect();
    let many = wire::Piece {
        ppi: 600,
        ..piece(&names.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let (stopped, got) = frame_read(&page, many, "40,000 plates");
    assert_eq!((stopped, got.is_some()), (false, false), "40,000 plates");
    // A native extension's own readers out of their place: a pass is the page's, View's reading of
    // codes a frame's.
    let pass: Arc<dyn wire::TilePass> = Arc::new(counting::Count::default());
    let pass = wire::Reader::Pass {
        key: "one".to_string(),
        pass: wire::Native::new(pass),
    };
    let readers = [
        ("a pass for a frame", pass, false),
        ("a reading of codes for the page", wire::Reader::Codes, true),
    ];
    for (what, reader, whole) in readers {
        let piece = wire::Piece {
            reader,
            ..piece(&["Black"])
        };
        let (stopped, got) = piece_read(&page, piece, what, Origin::BuiltIn, whole);
        assert_eq!((stopped, got.is_some()), (true, false), "{what}");
    }
}




#[test]
fn a_piece_gets_the_red_light() {
    let page = Page::new("red");
    let lit = wire::Piece {
        region: [0, 0, 600, 800],
        red: true,
        ..piece(&["GuestInk"])
    };
    let (stopped, got) = frame_read(&page, lit.clone(), "the red light");
    assert!(!stopped, "the piece is read");
    let plates = got.expect("its job ran");
    let [ink, red] = plates.as_slice() else {
        panic!("the named plate and the red light: {}", plates.len());
    };
    assert_eq!((ink.ink.as_str(), red.ink.as_str()), ("GuestInk", ""));
    assert_eq!((red.width, red.height), (ink.width, ink.height));
    let most = ink.samples.iter().copied().max().unwrap_or(0);
    let least = ink.samples.iter().copied().min().unwrap_or(0);
    assert!(most > least, "the region holds ink and paper");
    let at = |value: u8| ink.samples.iter().position(|sample| *sample == value);
    let (inked, paper) = (at(most).unwrap(), at(least).unwrap());
    assert!(
        red.samples[inked] < red.samples[paper],
        "darker under the ink"
    );
    let nameless = wire::Piece {
        plates: vec!["GuestInk".to_string(), String::new()],
        ..lit
    };
    let (stopped, got) = frame_read(&page, nameless, "a plate of no name");
    assert_eq!((stopped, got.is_some()), (true, false));
}

/// A guest whose finder plans a piece of the page or the frame each time it is asked, never done,
/// logging each piece planned and each handed back; its command does nothing.
struct Searching {
    id: &'static str,
    log: Arc<Mutex<Vec<&'static str>>>,
    /// The same piece each time, not the next one.
    same: bool,
    /// Told that its piece was read already, it plans another from then on.
    other: bool,
    /// Native pieces over one region: the first by a key of its own, then the same each time.
    native: bool,
    /// The work of a piece panics.
    panics: bool,
}

impl wire::Guest for Searching {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration(self.id, &[], &[]);
        declaration.texts.clear();
        declaration.commands = vec![command(&format!("{}.again", self.id), None)];
        declaration.finders = vec![wire::FinderDecl {
            id: format!("{}.codes", self.id),
            ..Default::default()
        }];
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let log = |entry| self.log.lock().unwrap().push(entry);
        Ok(match request {
            wire::Request::Plan { .. } => {
                log("plan");
                let planned = self.log.lock().unwrap().len() as u32;
                let other = self.other && self.log.lock().unwrap().contains(&"again");
                let left = match self.same {
                    true if other => 100,
                    true => 0,
                    false => planned % 500,
                };
                wire::Response::Plan(Some(wire::Piece {
                    page: 1,
                    region: [left, 0, left + 16, 16],
                    ppi: 72,
                    plates: vec!["Black".to_string()],
                    reader: match self.native {
                        true => wire::Reader::Native {
                            key: if planned == 1 { "one" } else { "other" }.to_string(),
                            input: wire::Native::new(planned),
                            left: 1,
                            waits: false,
                            document_store: false,
                        },
                        false => wire::Reader::Guest(json!({})),
                    },
                    red: false,
                }))
            }
            wire::Request::Work { .. } if self.panics => panic!("a broken file"),
            wire::Request::Work { .. } if self.native => {
                wire::Response::Native(wire::Native::new(()))
            }
            wire::Request::Work { .. } => wire::Response::Output(json!({})),
            wire::Request::Found { output, .. } => {
                let again = matches!(output, wire::Output::Again);
                let native = matches!(output, wire::Output::Native(_));
                assert!(again || native == self.native);
                log(if again { "again" } else { "found" });
                wire::Response::Done
            }
            wire::Request::Run { .. } => wire::Response::Output(json!({})),
            _ => wire::Response::Done,
        })
    }
}

/// A guest's search of the page goes by the gates of View's own finders: a piece starts only
/// when a search may, never beside another in flight, so a guest planning without end cannot
/// pile up jobs (principle 8).
#[test]
fn a_hostile_search_waits_its_turn() {
    let page = Page::new("search");
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut r = view();
    let kept = Arc::clone(&log);
    let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
        Box::new(Searching {
            id: "searching",
            log: Arc::clone(&kept),
            same: false,
            other: false,
            native: false,
            panics: false,
        })
    });
    r.guest_made(Origin::BuiltIn, make)
        .expect("the searching guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    session.set_area(w, 800.0, 600.0, 1.0);
    let jobs = Jobs::new(1, None);
    session.open(
        w,
        ifpdf_view_commands::Source::Path(page.pdf.clone()),
        &jobs,
    );
    let found = |log: &[&str]| log.iter().filter(|entry| **entry == "found").count();
    settle(
        &mut session,
        &jobs,
        &|_| found(&log.lock().unwrap()) >= 3,
        "the search goes on piece by piece",
    );
    let log = log.lock().unwrap();
    let mut flying = 0;
    for entry in log.iter() {
        flying += if *entry == "plan" { 1 } else { -1 };
        assert!(flying <= 1, "two pieces in flight: {log:?}");
    }
}

/// A guest planning without end the piece it has read is told so once, and its second plan of it ends
/// its search there: the finder after it gets its turn; after a command of the guest's the piece is read once more. A frame's reading
/// ends the same way, and the same frame dragged again is read again.
#[test]
fn a_piece_planned_again_ends_the_search() {
    let page = Page::new("again");
    let mut r = view();
    let logs = ["first", "second", "third"].map(|id| {
        let log = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&log);
        let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
            Box::new(Searching {
                id,
                log: Arc::clone(&kept),
                same: true,
                other: false,
                native: id == "third",
                panics: false,
            })
        });
        (r.guest_made(Origin::BuiltIn, make)).expect("the guest registers");
        log
    });
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    session.set_area(w, 800.0, 600.0, 1.0);
    let jobs = Jobs::new(1, None);
    let source = ifpdf_view_commands::Source::Path(page.pdf.clone());
    session.open(w, source, &jobs);
    let count = |at: usize, what: &str| {
        let log = logs[at].lock().unwrap();
        log.iter().filter(|entry| **entry == what).count()
    };
    let found = |at: usize| count(at, "found");
    settle(&mut session, &jobs, &|_| found(2) >= 2, "the third's turn");
    let quiet = |s: &Session| !s.busy();
    settle(&mut session, &jobs, &quiet, "the searches end");
    // The third's pieces are native: two over one region, told apart by their keys alone.
    assert_eq!([found(0), found(1), found(2)], [1, 1, 2]);

    let run = |session: &mut Session, id: &str, settings: Value| {
        let mut cx = RunContext::new(session, Some(w), &jobs);
        (r.registry().run_json(&mut cx, id, settings)).expect(id);
    };
    run(&mut session, "first.again", json!({}));
    settle(&mut session, &jobs, &|_| found(0) >= 2, "due again");
    settle(&mut session, &jobs, &quiet, "ended again");
    assert_eq!([found(0), found(1), found(2)], [2, 1, 2]);

    for (at, times) in [(1, 2), (1, 3), (2, 3), (2, 4)] {
        let codes = ["first.codes", "second.codes", "third.codes"][at];
        let read = |s: &Session| {
            let state = s.frame_held_by(w, codes).map(|frame| &frame.state);
            matches!(state, Some(ifpdf_view_commands::FrameState::Read))
        };
        let frame = json!({ "page": 1, "left": 0.0, "bottom": 0.0, "right": 40.0, "top": 40.0 });
        run(&mut session, &format!("{codes}.frame"), frame);
        settle(&mut session, &jobs, &read, "the frame is read to its end");
        assert_eq!(found(at), times);
    }
    // Once a page's search and once a frame.
    assert_eq!([0, 1, 2].map(|at| count(at, "again")), [2, 3, 3]);
}

/// A guest told that the piece it plans was read already is asked for the next one in the same poll,
/// for no later poll would come of it, and that piece is read.
#[test]
fn a_piece_planned_again_brings_the_next_one() {
    let page = Page::new("again-other");
    let mut r = view();
    let log = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&log);
    let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
        Box::new(Searching {
            id: "searching",
            log: Arc::clone(&kept),
            same: true,
            other: true,
            native: false,
            panics: false,
        })
    });
    r.guest_made(Origin::BuiltIn, make)
        .expect("the searching guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    session.set_area(w, 800.0, 600.0, 1.0);
    let jobs = Jobs::new(1, None);
    let source = ifpdf_view_commands::Source::Path(page.pdf.clone());
    session.open(w, source, &jobs);
    // The polls stop at the one that plans a second time.
    let plans = |log: &[&str]| log.iter().filter(|entry| **entry == "plan").count();
    let twice = |_: &Session| plans(&log.lock().unwrap()) >= 2;
    settle(&mut session, &jobs, &twice, "planned again");
    let told = log.lock().unwrap().clone();
    assert_eq!(told, ["plan", "found", "plan", "again", "plan"]);
    settle(&mut session, &jobs, &|s| !s.busy(), "the search ends");
    let found = |log: &[&str]| log.iter().filter(|entry| **entry == "found").count();
    assert_eq!(found(&log.lock().unwrap()), 2, "the next piece is read");
}

/// A panic in the work of a native piece, a file that breaks a look, ends that piece as an error:
/// its extension is not stopped, and a frame goes to its own end. A panic in the work of a piece
/// of the interface stops its extension, as ever.
#[test]
fn a_panic_in_a_native_piece_stops_no_extension() {
    for native in [true, false] {
        let page = Page::new(&format!("panics-{native}"));
        let mut r = view();
        let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
            Box::new(Searching {
                id: "first",
                log: Arc::default(),
                same: true,
                other: false,
                native,
                panics: true,
            })
        });
        (r.guest_made(Origin::BuiltIn, make)).expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let w = session.open_window();
        session.set_area(w, 800.0, 600.0, 1.0);
        let jobs = Jobs::new(1, None);
        let source = ifpdf_view_commands::Source::Path(page.pdf.clone());
        session.open(w, source, &jobs);
        settle(&mut session, &jobs, &|s| !s.busy(), "the search ends");
        let mut run = |id: &str, settings: Value| {
            let mut cx = RunContext::new(&mut session, Some(w), &jobs);
            r.registry().run_json(&mut cx, id, settings)
        };
        let frame = json!({ "page": 1, "left": 0.0, "bottom": 0.0, "right": 40.0, "top": 40.0 });
        assert_eq!(
            run("first.again", json!({})).is_ok(),
            native,
            "native {native}"
        );
        run("first.codes.frame", frame).expect("the core's own command");
        let state = |s: &Session| match s.frame_held_by(w, "first.codes").map(|held| &held.state) {
            Some(ifpdf_view_commands::FrameState::Failed(error)) => Some(error.code),
            _ => None,
        };
        settle(&mut session, &jobs, &|s| state(s).is_some(), "it ends");
        let ends = if native {
            "job.panicked"
        } else {
            "extension.stopped"
        };
        assert_eq!(state(&session), Some(ends));
    }
}

/// A piece of View's own search of codes, and one with a native input, are a built-in extension's
/// alone: an outside one that plans either is stopped before anything renders.
#[test]
fn an_outside_extension_plans_no_native_piece() {
    let lit = wire::Piece {
        page: 1,
        region: [0, 0, 16, 16],
        ppi: 72,
        plates: vec!["Black".to_string()],
        reader: wire::Reader::Codes,
        red: false,
    };
    let native = wire::Reader::Native {
        key: "one".to_string(),
        input: wire::Native::new(()),
        left: 1,
        waits: false,
        document_store: false,
    };
    let page = Page::new("outside");
    for reader in [lit.reader.clone(), native] {
        let piece = wire::Piece {
            reader,
            ..lit.clone()
        };
        let what = format!("{:?}", piece.reader);
        let (stopped, got) = piece_read(&page, piece, &what, Origin::Outside, false);
        assert_eq!((stopped, got.is_some()), (true, false), "{what}");
    }
}

/// An extension switched off before its frame is read is not asked to read it, and the frame goes:
/// a frame left unread would hold back the searches of the other finders.
#[test]
fn an_extension_off_reads_no_frame() {
    let page = Page::new("frame-off");
    let mut r = view();
    let log = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&log);
    let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
        Box::new(Searching {
            id: "searching",
            log: Arc::clone(&kept),
            same: true,
            other: false,
            native: false,
            panics: false,
        })
    });
    (r.guest_made(Origin::BuiltIn, make)).expect("the guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    session.set_area(w, 800.0, 600.0, 1.0);
    let jobs = Jobs::new(1, None);
    let source = ifpdf_view_commands::Source::Path(page.pdf.clone());
    session.open(w, source, &jobs);
    let quiet = |s: &Session| !s.busy();
    let searched = |_: &Session| log.lock().unwrap().contains(&"found");
    settle(&mut session, &jobs, &searched, "searched while on");
    settle(&mut session, &jobs, &quiet, "the search ends");
    let asked = log.lock().unwrap().clone();
    let run = |session: &mut Session, id: &str, settings: Value| {
        let mut cx = RunContext::new(session, Some(w), &jobs);
        (r.registry().run_json(&mut cx, id, settings)).expect(id);
    };
    let frame = json!({ "page": 1, "left": 0.0, "bottom": 0.0, "right": 40.0, "top": 40.0 });
    run(&mut session, "searching.codes.frame", frame);
    let off = json!({ "id": "searching", "on": false });
    run(&mut session, "app.extension", off);
    session.poll(&jobs);
    settle(&mut session, &jobs, &quiet, "nothing to read");
    assert_eq!(*log.lock().unwrap(), asked, "not asked while off");
    assert!(session.frame_held_by(w, "searching.codes").is_none());
}



struct Asking;

impl wire::Guest for Asking {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("asking", &[], &[]);
        declaration.texts.clear();
        let settings = json!({
            "type": "object",
            "properties": { "query": {}, "address": {}, "command": {}, "effects": {} }
        });
        declaration.commands = [
            "asking.ask",
            "asking.browse",
            "asking.run",
            "asking.effects",
        ]
        .map(|id| wire::CommandDecl {
            settings: settings.clone(),
            ..command(id, None)
        })
        .to_vec();
        declaration
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Run {
                command, settings, ..
            } if command == "asking.browse" => wire::Response::Ran {
                output: json!({}),
                effects: vec![wire::Effect::Browse {
                    address: settings["address"].as_str().unwrap_or_default().to_string(),
                }],
            },
            wire::Request::Run {
                command, settings, ..
            } if command == "asking.run" => wire::Response::Ran {
                output: json!({}),
                effects: vec![wire::Effect::Run {
                    command: serde_json::from_value(settings["command"].clone())
                        .map_err(|error| wire::Failure::new("asking.bad").arg("reason", error))?,
                }],
            },
            wire::Request::Run {
                command, settings, ..
            } if command == "asking.effects" => wire::Response::Ran {
                output: json!({}),
                effects: serde_json::from_value(settings["effects"].clone())
                    .map_err(|error| wire::Failure::new("asking.bad").arg("reason", error))?,
            },
            wire::Request::Run { settings, .. } => {
                let query = serde_json::from_value(settings["query"].clone())
                    .map_err(|error| wire::Failure::new("asking.bad").arg("reason", error))?;
                let answer = reach.ask(query)?;
                wire::Response::Output(json!({ "answer": serde_json::to_value(answer).unwrap() }))
            }
            _ => wire::Response::Done,
        })
    }
}

/// A session with the asking guest of `origin` and a window of 800 × 600 logical pixels at a
/// display scale of 2 showing a marked page, drawn.
struct Asked {
    r: Registrar,
    session: Session,
    window: WindowId,
    jobs: Jobs,
    _page: Page,
}

impl Asked {
    fn new(name: &str, origin: Origin) -> Asked {
        Asked::with(name, origin, None)
    }

    /// The bench with `other` beside the asking guest, of the same origin.
    fn with(name: &str, origin: Origin, other: Option<Box<dyn wire::Guest>>) -> Asked {
        Asked::made(origin, other, Page::new(name))
    }

    /// The asking guest of `origin` and a window showing `page`, drawn.
    fn of(origin: Origin, page: Page) -> Asked {
        Asked::made(origin, None, page)
    }

    fn made(origin: Origin, other: Option<Box<dyn wire::Guest>>, page: Page) -> Asked {
        let mut r = view();
        register(&mut r, origin, Box::new(Asking)).expect("the asking guest registers");
        if let Some(other) = other {
            register(&mut r, origin, other).expect("the other guest registers");
        }
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        session.set_area(window, 800.0, 600.0, 2.0);
        let mut asked = Asked {
            r,
            session,
            window,
            jobs: Jobs::new(1, None),
            _page: page,
        };
        let path = asked._page.pdf.to_str().unwrap().to_string();
        asked
            .run("file.open", json!({ "path": path }))
            .expect("it opens");
        settle(
            &mut asked.session,
            &asked.jobs,
            &|s| !s.busy(),
            "the page is drawn",
        );
        asked
    }

    fn run(&mut self, id: &str, settings: Value) -> Result<Value, Error> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.r.registry().run_json(&mut cx, id, settings)
    }

    /// View's answer to `query`, asked during a run of the guest's command.
    fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, Error> {
        let query = serde_json::to_value(query).unwrap();
        let output = self.run("asking.ask", json!({ "query": query }))?;
        Ok(serde_json::from_value(output["answer"].clone()).expect("an answer"))
    }
}



#[test]
fn shows_gives_the_surface_and_the_ppi() {
    let mut asked = Asked::new("shows", Origin::Outside);
    let window = asked.window.0;
    let wire::Answer::Shows(Some(shows)) = asked.ask(wire::Query::Shows { window }).unwrap() else {
        panic!("a page is shown");
    };
    assert_eq!((shows.area, shows.display), ([800.0, 600.0], 2.0));
    assert_eq!(
        shows.ppi,
        (72.0 * shows.scale * shows.display).round() as u32
    );
}




#[test]
fn the_meter_is_read_as_the_core_holds_it() {
    let mut asked = Asked::new("meter", Origin::Outside);
    let window = asked.window.0;
    let point = json!({ "page": 1, "x": 20.0, "y": 20.0 });
    asked.run("meter.point", point).expect("a point is held");
    let w = asked.window;
    let read = |s: &Session| {
        s.view(w)
            .is_some_and(|view| !view.meter().readings.is_empty())
    };
    settle(&mut asked.session, &asked.jobs, &read, "the point is read");
    let wire::Answer::Meter(Some(meter)) = asked.ask(wire::Query::Meter { window }).unwrap() else {
        panic!("the window's meter");
    };
    let wire::Answer::Shows(Some(shows)) = asked.ask(wire::Query::Shows { window }).unwrap() else {
        panic!("a page is shown");
    };
    let held = wire::PagePoint {
        page: 1,
        x: 20.0,
        y: 20.0,
    };
    assert_eq!(meter.mark, Some(wire::MeterMark::Points(vec![held])));
    assert_eq!((meter.mode, meter.carried), (wire::MeterMode::Points, None));
    let [reading] = meter.readings.as_slice() else {
        panic!("one reading: {:?}", meter.readings);
    };
    assert_eq!(reading.ppi, meter.ppi, "read at the measurement resolution");
    assert_ne!(reading.ppi, shows.ppi, "not at the picture's ppi");
    assert_eq!(meter.print, None, "no Simulate Flexo");

    asked
        .run("meter.mode", json!({ "mode": "area" }))
        .expect("the mode");
    let wire::Answer::Meter(Some(meter)) = asked.ask(wire::Query::Meter { window }).unwrap() else {
        panic!("the window's meter");
    };
    assert_eq!(meter.mode, wire::MeterMode::Area);
    let none = asked.ask(wire::Query::Meter {
        window: window + 99,
    });
    assert_eq!(none.unwrap(), wire::Answer::Meter(None), "no such window");
}

/// the meter says that the layers were switched from the print's.
#[test]
fn the_meter_says_that_layers_are_switched() {
    let page = Page::of("meter-layers", ifpdf_view_document::testing::layers_pdf());
    let mut asked = Asked::of(Origin::Outside, page);
    let window = asked.window.0;
    let mut switched = || match asked.ask(wire::Query::Meter { window }).unwrap() {
        wire::Answer::Meter(Some(meter)) => meter.switched,
        other => panic!("the window's meter: {other:?}"),
    };
    assert!(!switched(), "as opened");
    let dieline = json!({ "layer": "10 0", "on": true });
    asked.run("layer.visible", dieline).expect("a layer");
    let answer = asked.ask(wire::Query::Meter { window }).unwrap();
    assert!(matches!(answer, wire::Answer::Meter(Some(meter)) if meter.switched));
}



#[test]
fn the_inks_list_the_hidden_ones_too() {
    let mut asked = Asked::new("inks", Origin::Outside);
    let window = asked.window.0;
    let inks = |asked: &mut Asked| match asked.ask(wire::Query::Inks { window }).unwrap() {
        wire::Answer::Inks(Some(inks)) => inks,
        other => panic!("the inks: {other:?}"),
    };
    let before = inks(&mut asked);
    let shown: Vec<&str> = before.inks.iter().map(|ink| ink.name.as_str()).collect();
    let listed_shown: Vec<&str> = (before.listed.iter())
        .filter(|ink| ink.shown)
        .map(|ink| ink.name.as_str())
        .collect();
    assert_eq!(
        shown, listed_shown,
        "the shown inks are the listed ones shown"
    );
    let first = (before.listed.iter())
        .find(|ink| ink.on_page)
        .expect("an ink on the page")
        .clone();
    let hide = json!({ "ink": first.name, "on": false });
    asked.run("ink.visible", hide).expect("the eye closes");
    let after = inks(&mut asked);
    assert!(after.inks.iter().all(|ink| ink.name != first.name));
    let hidden = (after.listed.iter()).find(|ink| ink.name == first.name);
    let expected = wire::ListedInk {
        shown: false,
        ..first.clone()
    };
    assert_eq!(hidden, Some(&expected), "listed still, not shown");
    assert_eq!(after.listed.len(), before.listed.len());

    assert_eq!(after.substrate, wire::Substrate::default(), "white paper");
    asked
        .run("substrate.kind", json!({ "kind": "clear" }))
        .expect("a clear film");
    assert_eq!(inks(&mut asked).substrate.kind, wire::SubstrateKind::Clear);
}




#[test]
fn a_built_in_command_browses_and_an_outside_one_may_not() {
    let address = "https://example.org/rule?id=1";
    let browse = |origin: Origin, given: &str| {
        let mut asked = Asked::new("browse", origin);
        let mut cx = RunContext::new(&mut asked.session, Some(asked.window), &asked.jobs);
        let ran =
            asked
                .r
                .registry()
                .run_json(&mut cx, "asking.browse", json!({ "address": given }));
        let requests = cx.take_requests();
        let stopped = stopped(&asked.r, "asking");
        (
            ran.map_err(|error| error.code),
            requests,
            stopped.is_some(),
            asked.window,
        )
    };
    let (ran, requests, stopped, window) = browse(Origin::BuiltIn, address);
    assert_eq!(ran, Ok(json!({})));
    assert_eq!(
        requests,
        [ifpdf_view_commands::WindowRequest::Browse {
            window,
            address: address.to_string()
        }]
    );
    assert!(!stopped);
    for (origin, given) in [
        (Origin::BuiltIn, "http://example.org/"),
        (Origin::BuiltIn, "https://example.org/a b"),
        (Origin::BuiltIn, "mailto:rules@example.org"),
        (Origin::Outside, address),
    ] {
        let (ran, requests, stopped, _) = browse(origin, given);
        assert_eq!(ran, Err("extension.stopped"), "{origin:?} {given}");
        assert!(requests.is_empty() && stopped, "{origin:?} {given}");
    }
}

/// An attendant that asks for the addresses given, all at its next turn.
struct Browsing(Arc<Mutex<Vec<String>>>);

impl Attendant for Browsing {
    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        let window = cx.session().windows()[0];
        for address in std::mem::take(&mut *self.0.lock().expect("whole")) {
            cx.request(ifpdf_view_commands::WindowRequest::Browse { window, address });
        }
        Turn::default()
    }
}

/// an address may be made at run time, as many as asked; a module's attendant has what
/// is no address View browses dropped and goes on, and may ask for a letter and for a local server
/// of a debug build.
#[test]
fn an_address_made_at_run_time_is_browsed_by_its_rule() {
    let mut r = view();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let own = Arc::clone(&asked);
    (r.guest_module_with(
        Arc::new(|| Box::new(Asking)),
        Box::new(move |r| r.attendant(Box::new(Browsing(own)))),
    ))
    .expect("the module registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let window = session.open_window();
    let jobs = Jobs::new(1, None);
    let addresses = |requests: Vec<ifpdf_view_commands::WindowRequest>| -> Vec<String> {
        (requests.into_iter())
            .map(|request| match request {
                ifpdf_view_commands::WindowRequest::Browse { address, .. } => address,
                other => panic!("{other:?}"),
            })
            .collect()
    };

    let made: Vec<String> = (0..257)
        .map(|n| format!("https://example.org/{n}"))
        .collect();
    let mut cx = RunContext::new(&mut session, Some(window), &jobs);
    for address in &made {
        let settings = json!({ "address": address });
        (r.registry().run_json(&mut cx, "asking.browse", settings)).expect("it browses");
    }
    assert_eq!(addresses(cx.take_requests()), made);

    let long = |bytes: usize| {
        let head = "https://example.org/";
        format!("{head}{}", "a".repeat(bytes - head.len()))
    };
    let dropped = [
        "file:///etc/hosts".to_string(),
        "http://example.org:80/".to_string(),
        "http://localhost:80@example.org".to_string(),
        "http://localhost:/".to_string(),
        "http://localhost:123456/".to_string(),
        "mailto:".to_string(),
        long(2049),
    ];
    let mut passed = vec!["mailto:rules@example.org".to_string(), long(2048)];
    let local = ["http://localhost:8080/a", "http://localhost:80"].map(str::to_string);
    let mut given = [&dropped[..], &passed[..], &local[..]].concat();
    if cfg!(debug_assertions) {
        passed.extend(local);
    }
    asked.lock().expect("whole").append(&mut given);
    session.poll(&jobs);
    let mut cx = RunContext::new(&mut session, None, &jobs);
    r.registry().run_asked(&mut cx);
    assert_eq!(addresses(cx.take_requests()), passed);
    assert_eq!(stopped(&r, "asking"), None, "the module goes on");
}

/// E, the interface's language: `en` where the arrangement names none (`Arrangement::language`),
/// then the one chosen.
#[test]
fn the_language_is_the_interface_one() {
    let mut asked = Asked::new("language", Origin::BuiltIn);
    let answer = asked.ask(wire::Query::Language).unwrap();
    assert_eq!(answer, wire::Answer::Language("en".to_string()));
    asked
        .run("app.language", json!({ "language": "ru" }))
        .unwrap();
    let answer = asked.ask(wire::Query::Language).unwrap();
    assert_eq!(answer, wire::Answer::Language("ru".to_string()));
}

/// What a native extension alone may ask stops an outside one.
#[test]
fn a_query_of_the_native_ones_stops_an_outside_guest() {
    let queries = [
        ("sizes", wire::Query::Sizes),
        (
            "pass",
            wire::Query::Pass {
                window: 1,
                finder: "asking.find".to_string(),
            },
        ),
        (
            "raster",
            wire::Query::Raster {
                window: 1,
                page: 1,
                ppi: 300,
            },
        ),
    ];
    for (name, query) in queries {
        let mut asked = Asked::new(name, Origin::Outside);
        assert!(asked.ask(query).is_err(), "{name}");
        assert!(stopped(&asked.r, "asking").is_some(), "{name}");
    }
}

/// E, the clipboard and a place shown: a built-in guest's command gives its text to the clipboard
/// and has its window go to a page, its place brought into view; an outside guest asking either, a
/// page the document has not or a tool not its own stops the guest, and nothing is done.
#[test]
fn a_built_in_command_copies_and_shows_a_place() {
    let effects = |origin: Origin, effects: Value| {
        let page = Page::of("effects", ifpdf_view_document::testing::braille_pdf());
        let mut asked = Asked::of(origin, page);
        let ran = asked.run("asking.effects", json!({ "effects": effects }));
        let shown = asked.session.view(asked.window).map(|view| view.page());
        let copied = asked.session.take_copy();
        let stopped = stopped(&asked.r, "asking").is_some();
        (ran.map_err(|error| error.code), shown, copied, stopped)
    };
    let copy = json!({ "copy": { "text": "a text" } });
    let show = json!({ "show": { "page": 2, "rect": [10.0, 10.0, 40.0, 30.0], "tool": null } });
    let both = json!([copy, show]);
    assert_eq!(
        effects(Origin::BuiltIn, both.clone()),
        (Ok(json!({})), Some(2), Some("a text".to_string()), false)
    );
    let off = json!([{ "show": { "page": 99, "rect": [0.0, 0.0, 1.0, 1.0], "tool": null } }]);
    let foreign = json!([
        { "copy": { "text": "a text" } },
        { "show": { "page": 2, "rect": [0.0, 0.0, 1.0, 1.0], "tool": "view.hand" } }
    ]);
    for (origin, asked) in [
        (Origin::Outside, json!([copy])),
        (Origin::Outside, json!([show])),
        (Origin::Outside, json!([{ "size_taken": { "id": null } }])),
        // Of a guest that makes no PDF, whatever its origin.
        (Origin::BuiltIn, json!(["remake"])),
        (Origin::BuiltIn, off),
        (Origin::BuiltIn, foreign),
    ] {
        let (ran, shown, copied, stopped) = effects(origin, asked.clone());
        assert_eq!(ran, Err("extension.stopped"), "{origin:?} {asked}");
        assert_eq!((shown, copied, stopped), (Some(1), None, true), "{asked}");
    }
}




#[test]
fn a_command_done_ends_its_own_refusal() {
    let mut asked = Asked::new("message", Origin::Outside);
    let w = asked.window;
    let message = |asked: &Asked| {
        let view = asked.session.view(w).expect("the window");
        view.message().map(|error| error.code)
    };
    let unit = json!({ "query": "unit" });
    asked.session.refuse(w, Error::new("asking.bad"));
    let _ = asked.run("asking.ask", json!({ "query": 7 }));
    assert_eq!(
        message(&asked),
        Some("asking.bad"),
        "a failed command leaves it"
    );
    asked.run("asking.ask", unit.clone()).expect("it runs");
    assert_eq!(message(&asked), None, "the next command done ends it");
    asked.session.refuse(w, Error::new("open.pdf"));
    asked.run("asking.ask", unit).expect("it runs");
    assert_eq!(message(&asked), Some("open.pdf"), "another word's stays");
}

/// A guest owning the repeat whose command changes nothing but is counted, as its asks are.
struct Treating {
    asked: Arc<std::sync::atomic::AtomicUsize>,
}

impl wire::Guest for Treating {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("treating", &["treating.set"], &[]);
        declaration.texts.clear();
        declaration.treats = vec![wire::Field::Repeat];
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Treatment { .. } => {
                (self.asked).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                wire::Response::Treatment(None)
            }
            wire::Request::Run { .. } => wire::Response::Output(json!({})),
            _ => wire::Response::Done,
        })
    }
}




#[test]
fn a_command_has_every_window_treated_at_once() {
    let page = Page::new("treated");
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    // Alone: View's own Simulate Seamless Print owns the repeat.
    let mut r = Registrar::new();
    let count = Arc::clone(&asked);
    let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
        Box::new(Treating {
            asked: Arc::clone(&count),
        })
    });
    r.guest_made(Origin::BuiltIn, make)
        .expect("the treating guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let windows = [session.open_window(), session.open_window()];
    let jobs = Jobs::new(1, None);
    for w in windows {
        session.set_area(w, 800.0, 600.0, 1.0);
        session.open(
            w,
            ifpdf_view_commands::Source::Path(page.pdf.clone()),
            &jobs,
        );
    }
    settle(&mut session, &jobs, &|s| !s.busy(), "the pages are drawn");
    let before = asked.load(std::sync::atomic::Ordering::SeqCst);
    let mut cx = RunContext::new(&mut session, Some(windows[0]), &jobs);
    r.registry()
        .run_json(&mut cx, "treating.set", json!({}))
        .expect("it runs");
    let after = asked.load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        after >= before + 2,
        "each window asked within the run: {before} to {after}"
    );
}



#[test]
fn the_press_says_whether_its_curve_is_in_effect() {
    let mut asked = Asked::new("press", Origin::Outside);
    let press = |asked: &mut Asked| match asked.ask(wire::Query::Press).unwrap() {
        wire::Answer::Press(press) => press,
        other => panic!("the press: {other:?}"),
    };
    let none = press(&mut asked);
    assert_eq!((none.curve, none.in_effect), (None, false));
    let file = asked._page.dir.join("press.dgc");
    let points = [[0.0, 0.0], [2.0, 4.0], [50.0, 60.0], [100.0, 100.0]];
    std::fs::write(
        &file,
        ifpdf_view_document::testing::curve_file(&points, &[], 3),
    )
    .unwrap();
    let path = file.to_str().unwrap().to_string();
    asked
        .run("flexo.curve", json!({ "path": path }))
        .expect("it reads");
    let loaded = |s: &Session| s.flexo_curve().is_some();
    settle(
        &mut asked.session,
        &asked.jobs,
        &loaded,
        "the curve is read",
    );
    let by_curve = press(&mut asked);
    assert!(
        by_curve.curve.is_some() && by_curve.in_effect,
        "{by_curve:?}"
    );
    asked
        .run("flexo.way", json!({ "way": "numbers" }))
        .expect("the numbers");
    let by_numbers = press(&mut asked);
    assert!(
        by_numbers.curve.is_some() && !by_numbers.in_effect,
        "{by_numbers:?}"
    );
}



#[test]
fn the_boxes_are_the_pages() {
    let mut asked = Asked::new("boxes", Origin::Outside);
    let window = asked.window.0;
    let wire::Answer::Boxes(Some(boxes)) = asked.ask(wire::Query::Boxes { window }).unwrap() else {
        panic!("the page's boxes");
    };
    let wire::Answer::Shows(Some(shows)) = asked.ask(wire::Query::Shows { window }).unwrap() else {
        panic!("a page is shown");
    };
    assert_eq!(boxes.media.rect, [0.0, 0.0, 200.0, 200.0]);
    assert_eq!(boxes.media.rect, shows.stage, "the page is the stage");
    assert_eq!(boxes.media.frame, Some(boxes.media.rect));
    assert_eq!((boxes.trim.declared, boxes.trim.frame), (false, None));
    assert_eq!((boxes.rotate, boxes.user_unit), (0, 1.0));
}



#[test]
fn the_name_is_the_files() {
    let mut asked = Asked::new("name", Origin::Outside);
    let window = asked.window.0;
    let file = asked
        ._page
        .pdf
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let name = asked.ask(wire::Query::Name { window }).unwrap();
    assert_eq!(name, wire::Answer::Name(Some(file)));
    let none = asked
        .ask(wire::Query::Name {
            window: window + 99,
        })
        .unwrap();
    assert_eq!(none, wire::Answer::Name(None));
}







#[test]
fn the_press_gives_its_curve_whole() {
    let mut asked = Asked::new("press-whole", Origin::Outside);
    let press = |asked: &mut Asked| match asked.ask(wire::Query::Press).unwrap() {
        wire::Answer::Press(press) => press,
        other => panic!("the press: {other:?}"),
    };
    let file = asked._page.dir.join("press.dgc");
    let points = [[0.0, 0.0], [2.0, 4.0], [50.0, 60.0], [100.0, 100.0]];
    let bytes = ifpdf_view_document::testing::curve_file(&points, &[50.0; 256], 3);
    std::fs::write(&file, bytes).unwrap();
    let path = file.to_str().unwrap().to_string();
    asked
        .run("flexo.curve", json!({ "path": path }))
        .expect("it reads");
    assert_eq!(press(&mut asked).reading.as_deref(), Some("press.dgc"));
    let loaded = |s: &Session| s.flexo_curve().is_some();
    settle(
        &mut asked.session,
        &asked.jobs,
        &loaded,
        "the curve is read",
    );
    let now = press(&mut asked);
    assert!(
        now.compensated,
        "the file's compensation, its plates as they start"
    );
    let curve = now.curve.expect("a curve");
    assert_eq!((now.reading, now.note), (None, None));
    assert_eq!(
        (curve.path.clone(), curve.name.clone()),
        (path, "press.dgc".to_string())
    );
    assert_eq!(curve.points, points);
    assert!(curve.compensates && curve.prints.len() == 1001);
    for (i, plain) in [(0, 0.0), (20, 4.0), (500, 60.0), (1000, 100.0)] {
        assert_eq!(curve.prints[i], [plain, 60.0], "the print of {i}");
    }
    for compensated in [false, true] {
        let plates = json!({ "compensated": compensated });
        asked.run("flexo.plates", plates).expect("the plates");
        assert_eq!(press(&mut asked).compensated, compensated);
    }
    asked
        .run("check.pick", json!({ "id": "view.flexo", "on": true }))
        .expect("Simulate Flexo in hand");
    std::fs::write(
        &file,
        ifpdf_view_document::testing::curve_file(&points[1..], &[], 3),
    )
    .unwrap();
    asked.session.focus_gained();
    let noted = |s: &Session| s.curve_note().is_some();
    settle(
        &mut asked.session,
        &asked.jobs,
        &noted,
        "the file is looked",
    );
    assert_eq!(press(&mut asked).note, Some(wire::CurveNote::Changed));
}




#[test]
fn the_print_shown_is_the_pictures() {
    let mut asked = Asked::new("printed", Origin::Outside);
    let window = asked.window.0;
    let drawn = |asked: &mut Asked| {
        // The poll schedules the picture of the treatment asked; the settle waits it drawn.
        asked.session.poll(&asked.jobs);
        settle(&mut asked.session, &asked.jobs, &|s| !s.busy(), "drawn");
        match asked.ask(wire::Query::Printed { window }).unwrap() {
            wire::Answer::Printed(printed) => printed,
            other => panic!("the print: {other:?}"),
        }
    };
    let press = |asked: &mut Asked| match asked.ask(wire::Query::Press).unwrap() {
        wire::Answer::Press(press) => press,
        other => panic!("the press: {other:?}"),
    };
    assert_eq!(drawn(&mut asked), None, "no print before Simulate Flexo");
    asked
        .run("check.pick", json!({ "id": "view.flexo", "on": true }))
        .expect("Simulate Flexo in hand");
    let by_numbers = drawn(&mut asked).expect("the numbers' print");
    let dot = press(&mut asked).dot;
    assert!(
        matches!(by_numbers.print, wire::Print::Numbers { dot: d, .. } if d == dot),
        "{by_numbers:?} {dot}"
    );
    assert_eq!((by_numbers.compensates, by_numbers.file), (false, None));
    let file = asked._page.dir.join("press.dgc");
    let points = [[0.0, 0.0], [2.0, 4.0], [50.0, 60.0], [100.0, 100.0]];
    let bytes = ifpdf_view_document::testing::curve_file(&points, &[50.0; 256], 3);
    std::fs::write(&file, bytes).unwrap();
    let path = file.to_str().unwrap().to_string();
    asked
        .run("flexo.curve", json!({ "path": path }))
        .expect("it reads");
    let loaded = |s: &Session| s.flexo_curve().is_some();
    settle(
        &mut asked.session,
        &asked.jobs,
        &loaded,
        "the curve is read",
    );
    let by_curve = drawn(&mut asked).expect("the curve's print");
    let curve = press(&mut asked).curve.expect("a curve");
    assert!(
        matches!(by_curve.print, wire::Print::Curve { .. }),
        "{by_curve:?}"
    );
    assert_eq!(
        (by_curve.compensates, by_curve.file),
        (curve.compensates, Some(curve.name.clone()))
    );
}







#[test]
fn the_ways_are_the_cores() {
    let mut asked = Asked::new("ways", Origin::Outside);
    let window = asked.window.0;
    let ways = |asked: &mut Asked, microns| match asked.ask(wire::Query::Ways { window, microns }) {
        Ok(wire::Answer::Ways(Some(ways))) => ways,
        other => panic!("the ways: {other:?}"),
    };
    let still = ways(&mut asked, 0);
    assert_eq!((still.reach, still.shown, still.present), (0, None, false));
    assert!(still.inks.iter().all(|ink| ink.offset == [0, 0]));
    let wire::Answer::Inks(Some(inks)) = asked.ask(wire::Query::Inks { window }).unwrap() else {
        panic!("the inks");
    };
    let mut listed: Vec<String> = (inks.listed.into_iter())
        .filter(|ink| ink.kind != wire::InkKind::Technical)
        .map(|ink| ink.name)
        .collect();
    listed.sort();
    let named: Vec<String> = still.inks.into_iter().map(|ink| ink.ink).collect();
    assert!(!named.is_empty());
    assert_eq!(named, listed);
    asked
        .run("misregistration.apart", json!({ "apart": 0.5 }))
        .expect("the distance");
    asked
        .run(
            "check.pick",
            json!({ "id": "view.misregistration", "on": true }),
        )
        .expect("Simulate Misregistration in hand");
    asked.session.poll(&asked.jobs);
    settle(&mut asked.session, &asked.jobs, &|s| !s.busy(), "drawn");
    let apart = asked.session.apart(asked.window).expect("the core's try");
    let ppi = asked.session.view(asked.window).unwrap().ppi();
    let shifted = ways(&mut asked, apart.microns);
    assert_eq!(shifted.shown, Some(apart.microns));
    assert_eq!(shifted.reach, apart.reach(ppi));
    assert!(shifted.reach > 0, "{shifted:?}");
    for ink in &shifted.inks {
        assert_eq!(ink.offset, apart.offset(&ink.ink, ppi), "{}", ink.ink);
    }
    assert!(shifted.present, "the ways drawn");
    asked
        .run("misregistration.again", json!({}))
        .expect("Shift Again");
    let again = ways(&mut asked, apart.microns);
    assert_eq!((again.shown, again.present), (Some(apart.microns), false));
    asked.session.poll(&asked.jobs);
    settle(&mut asked.session, &asked.jobs, &|s| !s.busy(), "drawn");
    assert!(ways(&mut asked, apart.microns).present, "drawn again");
    let far = asked.ask(wire::Query::Ways {
        window,
        microns: 10_001,
    });
    assert!(far.is_err(), "{far:?}");
    assert_eq!(stopped(&asked.r, "asking"), None);
}





#[test]
fn the_repeat_in_effect_is_the_cores() {
    let mut asked = Asked::new("repeat", Origin::Outside);
    let window = asked.window.0;
    let repeat = |asked: &mut Asked| {
        asked.session.poll(&asked.jobs);
        settle(&mut asked.session, &asked.jobs, &|s| !s.busy(), "drawn");
        match asked.ask(wire::Query::Repeat { window }).unwrap() {
            wire::Answer::Repeat(Some(effect)) => effect,
            other => panic!("the repeat: {other:?}"),
        }
    };
    asked
        .run("repeat.by", json!({ "frame": "media" }))
        .expect("the media box");
    asked.run("repeat.on", json!({ "on": true })).expect("on");
    let by_media = repeat(&mut asked);
    let wire::Answer::Boxes(Some(boxes)) = asked.ask(wire::Query::Boxes { window }).unwrap() else {
        panic!("the boxes");
    };
    let wire::Answer::Stage(Some(stage)) = asked.ask(wire::Query::Stage { window }).unwrap() else {
        panic!("the stage");
    };
    assert_eq!(by_media.by, wire::FrameBox::Media);
    assert_eq!(Some(by_media.frame), boxes.media.frame);
    assert_eq!(
        (by_media.frame, by_media.step, by_media.repeats),
        (stage.frame, stage.step, stage.repeats)
    );
    assert_eq!((by_media.held, by_media.own), (None, None));
    let [left, bottom, right, top] = [20.0, 30.0, 120.0, 150.0];
    let rect = json!({ "page": 1, "left": left, "bottom": bottom, "right": right, "top": top });
    asked
        .run("repeat.own", json!({ "rect": rect }))
        .expect("an own frame");
    let own = repeat(&mut asked);
    let wire::Answer::Shows(Some(shows)) = asked.ask(wire::Query::Shows { window }).unwrap() else {
        panic!("a page is shown");
    };
    let [a, b, c, d, e, f] = shows.device.expect("the device matrix");
    let at = |x: f64, y: f64| [a * x + c * y + e, b * x + d * y + f];
    let ([l, t], [r, bo]) = (at(left, top), at(right, bottom));
    assert_eq!(own.own, Some([l, t, r, bo]));
    assert_eq!((own.by, own.frame), (wire::FrameBox::Custom, [l, t, r, bo]));
}

/// A guest that notes the windows told of a change of their link.
struct HearsLinks(Arc<Mutex<Vec<u64>>>);

impl wire::Guest for HearsLinks {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("hearing", &[], &[]);
        declaration.texts.clear();
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        if let wire::Request::Linked { window } = request {
            self.0.lock().unwrap().push(window);
        }
        Ok(wire::Response::Done)
    }
}

/// a built-in guest links two windows by a `pair` of a turn, a mirror,
/// a shift, a size and a zoom, on pages whose crop boxes stand at unlike places: its window stands so
/// at once and looks like the other, `Query::Linked` gives the same pair back and the other window's
/// the inverse, and the news reaches both windows then and at Unlink. One with no size has 1; a size
/// out of its bounds is refused, and a `pair` the schema refuses stops the guest. Defects: a pair given the
/// wrong way round; a size lost on one of the two ways, or between the corners of the boxes.
#[test]
fn a_built_in_guest_links_windows_by_a_pair() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let hears = Box::new(HearsLinks(told.clone()));
    let page = Page::of("links", ifpdf_view_document::testing::marked_sheet_pdf());
    let mut asked = Asked::made(Origin::BuiltIn, Some(hears), page);
    let own = asked.window;
    let path = asked._page.pdf.to_str().unwrap().to_string();
    let other = asked.session.open_window();
    asked.session.set_area(other, 800.0, 600.0, 2.0);
    asked.window = other;
    asked
        .run("file.open", json!({ "path": path }))
        .expect("the other opens");
    asked
        .run("view.media", json!({ "shown": true }))
        .expect("the media box");
    settle(
        &mut asked.session,
        &asked.jobs,
        &|s| !s.busy(),
        "the page is drawn",
    );
    // Both pages larger than their windows, so that both move.
    asked
        .run("view.zoom.set", json!({ "scale": 12.0 }))
        .expect("the other zooms");
    asked.window = own;
    asked
        .run("view.page.go", json!({ "page": 2 }))
        .expect("the page");
    let shows = |asked: &mut Asked, window: WindowId| {
        let query = wire::Query::Shows { window: window.0 };
        let wire::Answer::Shows(Some(shows)) = asked.ask(query).unwrap() else {
            panic!("a page is shown");
        };
        shows
    };
    let link = |asked: &mut Asked, window: WindowId| {
        let query = wire::Query::Linked { window: window.0 };
        let wire::Answer::Linked(linked) = asked.ask(query).unwrap() else {
            panic!("the link");
        };
        linked
    };
    let guest_runs = |asked: &mut Asked, id: &str, settings: Value| {
        let command = json!({ "id": id, "settings": settings });
        asked.run("asking.run", json!({ "command": command }))
    };
    assert_eq!(link(&mut asked, own), None);

    // The other's page mirrored, turned by a quarter clockwise, made smaller and brought back over
    // the own one.
    let [_, _, width, height] = shows(&mut asked, other).stage;
    assert_eq!([width, height], [320.0, 240.0], "the media box");
    let size = 0.75;
    let pair = wire::LinkPair {
        page: 1,
        shift: [size * height + 3.0, size * width - 2.0],
        size,
        zoom: 1.5,
        turn: 1,
        mirror: true,
        points: 0,
    };
    let settings = json!({ "window": other.0, "pair": pair });
    guest_runs(&mut asked, "view.link", settings).expect("the guest links");
    let (here, there) = (shows(&mut asked, own), shows(&mut asked, other));
    assert!((here.scale / there.scale - 1.5).abs() < 1e-9);
    let middle = [400.0, 300.0];
    let [x, y] = there.shown(middle);
    // Mirrored, (x, y) is (-x, y); turned clockwise with y down, that is (-y, -x).
    let due = [pair.shift[0] - size * y, pair.shift[1] - size * x];
    let stands = here.shown(middle);
    let near = |a: [f64; 2], b: [f64; 2]| (0..2).all(|at| (a[at] - b[at]).abs() < 1e-6);
    assert!(near(stands, due), "{stands:?} for {due:?}");
    // Alike to the eye: a step on the screen is the same step of the picture in both.
    let [right, start] = [there.shown([415.0, 300.0]), [x, y]];
    let along = [size * (start[1] - right[1]), size * (start[0] - right[0])];
    let seen = here.shown([400.0 + 15.0 * 1.5 * size, 300.0]);
    assert!(near([seen[0] - stands[0], seen[1] - stands[1]], along));

    let linked = |window: WindowId, pair| {
        let window = window.0;
        let windows = vec![wire::LinkedWindow {
            window,
            alone: false,
            pair,
        }];
        Some(wire::Linked {
            alone: false,
            windows,
        })
    };
    assert_eq!(link(&mut asked, own), linked(other, pair));
    // A mirrored quarter turn is its own inverse, and it swaps the axes of the shift, which is in
    // points of the other's page then.
    let back = link(&mut asked, other).expect("the other's link").windows[0].pair;
    assert_eq!((back.page, back.turn, back.mirror), (-1, 1, true));
    let shift = [pair.shift[1] / size, pair.shift[0] / size];
    assert!(near(back.shift, shift), "{back:?}");
    assert!((back.zoom * 1.5 - 1.0).abs() < 1e-12);
    assert!((back.size * size - 1.0).abs() < 1e-12);
    let both = [own.0, other.0];
    assert_eq!(std::mem::take(&mut *told.lock().unwrap()), both);
    guest_runs(&mut asked, "view.unlink", Value::Null).expect("the guest unlinks");
    assert_eq!(std::mem::take(&mut *told.lock().unwrap()), both);
    assert_eq!(link(&mut asked, other), None);

    let mut plain = json!({ "window": other.0, "pair": pair });
    let left_out = plain["pair"].as_object_mut().unwrap().remove("size");
    assert!(left_out.is_some());
    guest_runs(&mut asked, "view.link", plain).expect("a pair with no size");
    let plain = link(&mut asked, own).expect("linked").windows[0].pair;
    assert_eq!(plain, wire::LinkPair { size: 1.0, ..pair });
    for size in [0.0, 21.0] {
        let out = json!({ "window": other.0, "pair": wire::LinkPair { size, ..pair } });
        let ran = asked.run("view.link", out).map_err(|error| error.args);
        let args = ran.expect_err("out of the bounds");
        let reason = args.iter().find(|(name, _)| *name == "reason");
        let reason = reason.map(|(_, reason)| reason.as_str());
        assert_eq!(reason, Some("“size” must be 0.05 to 20"), "{size}");
    }
    guest_runs(&mut asked, "view.unlink", Value::Null).expect("the guest unlinks again");
    let none = json!({ "window": other.0, "pair": wire::LinkPair { zoom: 0.0, ..pair } });
    let ran = guest_runs(&mut asked, "view.link", none).map_err(|error| error.code);
    assert_eq!(ran, Err("extension.stopped"));
    assert!(stopped(&asked.r, "asking").is_some());
    assert!(!asked.session.linked(own));
}

/// `Query::Linked` tells by how many points two files lie on each other by now, and the
/// news reaches both windows at each change of it, also where no page moves. Defects: a count told only
/// with a page that moves; one that stays where the place no longer holds by the points.
#[test]
fn the_count_of_points_is_told() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let hears = Box::new(HearsLinks(told.clone()));
    let page = Page::of("points", ifpdf_view_document::testing::marked_sheet_pdf());
    let mut asked = Asked::made(Origin::BuiltIn, Some(hears), page);
    let own = asked.window;
    let path = asked._page.pdf.to_str().unwrap().to_string();
    let other = asked.session.open_window();
    asked.session.set_area(other, 800.0, 600.0, 2.0);
    asked.window = other;
    (asked.run("file.open", json!({ "path": path }))).expect("the other opens");
    settle(
        &mut asked.session,
        &asked.jobs,
        &|s| !s.busy(),
        "the page is drawn",
    );
    let run = |asked: &mut Asked, window: WindowId, id: &str, settings: Value| {
        asked.window = window;
        let ran = asked.run(id, settings);
        assert!(ran.is_ok(), "{id}: {:?}", ran.err().map(|error| error.args));
    };
    for window in [own, other] {
        run(
            &mut asked,
            window,
            "view.zoom.set",
            json!({ "scale": 12.0 }),
        );
    }
    run(&mut asked, own, "view.link", json!({ "window": other.0 }));
    told.lock().unwrap().clear();

    let count = |asked: &mut Asked| {
        let query = wire::Query::Linked { window: own.0 };
        let wire::Answer::Linked(Some(linked)) = asked.ask(query).unwrap() else {
            panic!("the link");
        };
        linked.windows[0].pair.points
    };
    let point = |page: usize, [x, y]: [f64; 2]| {
        let point = json!({ "page": page, "at": [x, y], "error": 0.02 });
        ("view.link.point", point)
    };
    let pair = json!({
        "page": 0, "shift": [2.0, 1.0], "zoom": 1.0, "turn": 0, "mirror": false, "points": 2
    });
    let none = || json!({});
    // B stands at 30 degrees to A: a mirror by hand turns the file by its angle, and both hold. The two are
    // of one document at one place, so that no page moves by the points of it.
    let (a, b) = ([100.0, 80.0], [151.96, 110.0]);
    let (one, two) = (point(1, a), point(1, b));
    // What is run, in which window, the count then, whether that is news.
    let rows = [
        (own, one.clone(), 0, false),
        (other, one, 1, true),
        (own, two.clone(), 1, false),
        (other, two.clone(), 2, true),
        (other, ("view.link.mirror", none()), 2, true),
        (other, ("view.link.mirror", none()), 2, true),
        (own, ("view.page.go", json!({ "page": 2 })), 2, false),
        (own, point(2, a), 2, false),
        (other, point(2, a), 1, true),
        (other, ("view.link.points.clear", none()), 0, true),
        (own, point(2, a), 0, false),
        (other, point(2, a), 1, true),
        (other, ("view.link.alone", none()), 1, true),
        (other, ("view.link.alone", none()), 1, true),
        (other, ("view.link.alone", none()), 1, true),
        (
            other,
            ("view.pan", json!({ "dx": 30.0, "dy": 0.0 })),
            1,
            false,
        ),
        (other, ("view.link.alone", none()), 0, true),
        (
            own,
            ("view.link", json!({ "window": other.0, "pair": pair })),
            0,
            true,
        ),
    ];
    for (at, (window, (id, settings), points, news)) in rows.into_iter().enumerate() {
        run(&mut asked, window, id, settings);
        assert_eq!(count(&mut asked), points, "row {at}, {id}");
        let heard = std::mem::take(&mut *told.lock().unwrap());
        let due = if news {
            vec![own.0, other.0]
        } else {
            Vec::new()
        };
        assert_eq!(heard, due, "row {at}, {id}");
    }
}

/// A guest that notes the windows told of a change of their tabs.
struct HearsTabs(Arc<Mutex<Vec<u64>>>);

impl wire::Guest for HearsTabs {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("hearing", &[], &[]);
        declaration.texts.clear();
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        if let wire::Request::Tabs { window } = request {
            self.0.lock().unwrap().push(window);
        }
        Ok(wire::Response::Done)
    }
}

/// `Query::Tabs` gives the documents of a window in the order of its tabs with the one
/// shown, after an opening, a turn, a move and a close; the news comes once for each window of the
/// system changed, by its document shown, and not for a window opened. Defect: the documents in the
/// order they were opened.
#[test]
fn a_guest_knows_the_tabs_of_a_window() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let hears = Box::new(HearsTabs(told.clone()));
    let mut asked = Asked::with("tabs", Origin::BuiltIn, Some(hears));
    let one = asked.window;
    // The tabs as each of `windows` has them, and who heard of them since.
    let stands = |asked: &mut Asked, rows: &[(&[WindowId], WindowId)], news: &[WindowId]| {
        for (tabs, shown) in rows {
            let due = wire::Tabs {
                shown: shown.0,
                windows: tabs.iter().map(|tab| tab.0).collect(),
            };
            for tab in *tabs {
                let query = wire::Query::Tabs { window: tab.0 };
                assert_eq!(asked.ask(query).unwrap(), wire::Answer::Tabs(due.clone()));
            }
        }
        let mut heard = std::mem::take(&mut *told.lock().unwrap());
        heard.sort_unstable();
        assert_eq!(heard, news.iter().map(|tab| tab.0).collect::<Vec<_>>());
    };
    stands(&mut asked, &[(&[one], one)], &[]);

    // Each right of the first: the order of the row is not that of the openings.
    let two = asked.session.open_tab(one);
    stands(&mut asked, &[(&[one, two], one)], &[one]);
    let three = asked.session.open_tab(one);
    stands(&mut asked, &[(&[one, three, two], one)], &[one]);
    assert!(asked.session.turn(three));
    stands(&mut asked, &[(&[one, three, two], three)], &[three]);

    let alone = asked.session.open_window();
    stands(&mut asked, &[(&[alone], alone)], &[]);
    assert!(asked.session.move_tab(three, Some(alone), Some(0)));
    let rows: [(&[WindowId], WindowId); 2] = [(&[one, two], one), (&[three, alone], three)];
    stands(&mut asked, &rows, &[one, three]);
    assert!(asked.session.move_tab(alone, None, None));
    let rows: [(&[WindowId], WindowId); 2] = [(&[three], three), (&[alone], alone)];
    stands(&mut asked, &rows, &[three, alone]);

    assert!(asked.session.close_window(one));
    stands(&mut asked, &[(&[two], two)], &[two]);
    assert!(asked.session.close_window(two));
    stands(&mut asked, &[], &[]);
    let gone = asked.ask(wire::Query::Tabs { window: two.0 });
    let none = wire::Tabs {
        shown: 0,
        windows: Vec::new(),
    };
    assert_eq!(gone.unwrap(), wire::Answer::Tabs(none));
}

/// the pair of two linked windows is told by the corners of the pages shown, so the
/// news of the link reaches both windows when one of them shows its other area, and when the page
/// turned to has its crop box elsewhere. Defect: the news of a changed link alone.
#[test]
fn the_guests_hear_of_a_pair_told_by_another_corner() {
    use ifpdf_view_document::testing::{SHEET_CROPS, marked_sheet_pdf};
    let told = Arc::new(Mutex::new(Vec::new()));
    let hears = Box::new(HearsLinks(told.clone()));
    let page = Page::of("linked-area", marked_sheet_pdf());
    let mut asked = Asked::made(Origin::BuiltIn, Some(hears), page);
    let own = asked.window;
    let path = asked._page.pdf.to_str().unwrap().to_string();
    let other = asked.session.open_window();
    asked.session.set_area(other, 800.0, 600.0, 2.0);
    asked.window = other;
    asked
        .run("file.open", json!({ "path": path }))
        .expect("the other opens");
    let drawn = |s: &Session| !s.busy();
    settle(&mut asked.session, &asked.jobs, &drawn, "it is drawn");
    asked.window = own;
    asked
        .run("view.link", json!({ "window": other.0 }))
        .expect("linked");
    let both = [own.0, other.0];
    assert_eq!(std::mem::take(&mut *told.lock().unwrap()), both);
    let shifts = |asked: &mut Asked| {
        [own, other].map(|window| {
            let query = wire::Query::Linked { window: window.0 };
            let wire::Answer::Linked(Some(linked)) = asked.ask(query).unwrap() else {
                panic!("the link");
            };
            linked.windows[0].pair.shift
        })
    };
    assert_eq!(shifts(&mut asked), [[0.0, 0.0], [0.0, 0.0]]);

    asked
        .run("view.media", json!({ "shown": true }))
        .expect("the media box");
    let whole = |s: &Session| s.view(own).and_then(|v| v.page_size()) == Some([320.0, 240.0]);
    settle(&mut asked.session, &asked.jobs, &whole, "it is whole");
    for (page, [left, _, _, top]) in (1..).zip(SHEET_CROPS) {
        if page > 1 {
            asked
                .run("view.page.go", json!({ "page": page }))
                .expect("the page");
        }
        // The crop box's top left corner from the media box's, 240 points high.
        let [x, y] = [left, 240.0 - top];
        assert_eq!(shifts(&mut asked), [[x, y], [-x, -y]], "page {page}");
        let heard = std::mem::take(&mut *told.lock().unwrap());
        assert_eq!(heard, both, "page {page}");
    }
}





#[test]
fn a_built_in_guest_runs_the_boxes_and_no_other() {
    let shown = |asked: &Asked| asked.session.view(asked.window).unwrap().boxes_shown();
    let guest_runs = |asked: &mut Asked, id: &str, settings: Value| {
        let command = json!({ "id": id, "settings": settings });
        asked.run("asking.run", json!({ "command": command }))
    };
    let mut asked = Asked::new("run", Origin::BuiltIn);
    let before = shown(&asked);
    guest_runs(&mut asked, "view.boxes", Value::Null).expect("the guest switches");
    assert_eq!(shown(&asked), !before);
    asked
        .run("view.boxes", Value::Null)
        .expect("the command switches");
    assert_eq!(shown(&asked), before);
    guest_runs(&mut asked, "view.boxes", json!({ "shown": !before })).expect("the guest sets");
    assert_eq!(shown(&asked), !before);
    assert_eq!(stopped(&asked.r, "asking"), None);
    for (origin, id, settings) in [
        (Origin::Outside, "view.boxes", json!({ "shown": true })),
        (Origin::BuiltIn, "view.units", json!({})),
        (Origin::BuiltIn, "view.boxes", json!({ "shown": "yes" })),
        (
            Origin::BuiltIn,
            "view.boxes",
            json!({ "shown": true, "more": 1 }),
        ),
    ] {
        let mut asked = Asked::new("run-refused", origin);
        let before = shown(&asked);
        let ran = guest_runs(&mut asked, id, settings.clone()).map_err(|error| error.code);
        assert_eq!(ran, Err("extension.stopped"), "{origin:?} {id} {settings}");
        assert!(stopped(&asked.r, "asking").is_some(), "{origin:?} {id}");
        assert_eq!(shown(&asked), before, "{origin:?} {id} {settings}");
    }
}

/// A guest placing View's overview in its panel and in its tool's options.
struct Overviewing;

impl wire::Guest for Overviewing {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("probe", &[], &["probe.dot"]);
        declaration.texts[0]
            .ftl
            .push_str("panel-probe-overview = Overview\n");
        declaration.panels = vec![wire::PanelDecl {
            id: "probe.overview".to_string(),
            place: wire::PanelPlace::Side,
            contexts: Vec::new(),
            full_mode: false,
            title: "panel-probe-overview".to_string(),
            window: None,
        }];
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Panel { .. } | wire::Request::Options { .. } => {
                wire::Response::Content(Some(wire::Content::List(vec![wire::Content::Navigator])))
            }
            _ => wire::Response::Done,
        })
    }
}





#[test]
fn a_panel_shows_the_cores_navigator_and_nothing_else_does() {
    let mut asked = Asked::with("overview", Origin::BuiltIn, Some(Box::new(Overviewing)));
    asked.run("view.zoom.fit", json!({})).expect("Fit");
    let content = |asked: &Asked, id: &str| {
        let (_, panel) = (asked.r.panels())
            .find(|(_, panel)| panel.spec().id == id)
            .expect("the panel");
        panel.content(&PanelView::new(&asked.session, asked.window))
    };
    let Content::List(core) = content(&asked, "view.navigator") else {
        panic!("the Navigator's rows");
    };
    fn own(item: &Content) -> Option<&ViewKind> {
        match item {
            Content::Own(own) => ViewKind::of(own),
            _ => None,
        }
    }
    let page = own(&core[0]);
    assert!(
        matches!(page, Some(ViewKind::Navigator(_))),
        "{:?}",
        core[0]
    );
    assert_eq!(
        content(&asked, "probe.overview"),
        Content::List(vec![core[0].clone()])
    );
    let window = asked.window.0;
    let wire::Answer::Shows(Some(shows)) = asked.ask(wire::Query::Shows { window }).unwrap() else {
        panic!("a page is shown");
    };
    assert_eq!(shows.fit, Some(shows.scale));
    assert_eq!(shows.limit * shows.display, ifpdf_view_commands::MAX_LEVEL);
    let Some(ViewKind::ZoomRow {
        text: Text::Message { args, .. },
        ..
    }) = own(&core[1])
    else {
        panic!("the zoom row: {:?}", core[1]);
    };
    assert_eq!(args[0].1, format!("{}", shows.percent.round()));
    assert_eq!(stopped(&asked.r, "probe"), None);
    let tool = asked.r.make_tool("probe.dot").expect("the tool is made");
    let options = tool.options(&ToolView::new(&asked.session, asked.window));
    assert_eq!(options, None);
    assert!(stopped(&asked.r, "probe").is_some(), "elsewhere it stops");
}



struct Previewing {
    window: Option<wire::OwnWindow>,
}

impl wire::Guest for Previewing {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("probe", &["probe.open"], &["probe.dot"]);
        declaration.panels = vec![wire::PanelDecl {
            id: "probe.preview".to_string(),
            place: wire::PanelPlace::Side,
            contexts: Vec::new(),
            full_mode: false,
            title: "panel-probe-preview".to_string(),
            window: self.window.clone(),
        }];
        declaration
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Panel { .. } => {
                reach.ask(wire::Query::Native(wire::Native::new(7_u32)))?;
                wire::Response::Content(Some(wire::Content::List(Vec::new())))
            }
            _ => wire::Response::Done,
        })
    }
}

/// A command of an extension switched off is refused by the extension's title, not its id. A native
/// question of a type View does not know stops a guest.
#[test]
fn a_command_switched_off_and_an_unknown_native_question() {
    let guest = || Some(Box::new(Previewing { window: None }) as Box<dyn wire::Guest>);
    let mut asked = Asked::with("switched-off", Origin::Outside, guest());
    (asked.run("app.extension", json!({ "id": "probe", "on": false }))).expect("off");
    let error = asked.run("probe.open", Value::Null).expect_err("refused");
    let said = asked.r.text_tables().error(&Language::ENGLISH, &error);
    assert!(
        error.code == "extension.off" && said.contains("“Dot Probe”"),
        "{said}"
    );
    let asked = Asked::with("native", Origin::BuiltIn, guest());
    let panel = asked.r.find_panel("probe.preview").expect("the panel");
    let content = panel.content(&PanelView::new(&asked.session, asked.window));
    assert_eq!(content, Content::List(Vec::new()));
    let reason = stopped(&asked.r, "probe").expect("it stops");
    assert!(reason.contains("native question"), "{reason}");
}

/// A panel's own window: the header's button runs the extension's own command; another's command
/// refuses the guest whole.
#[test]
fn a_panels_own_window_is_its_extensions() {
    for (command, refused) in [("probe.open", None), ("app.quit", Some("extension.failed"))] {
        let mut r = view();
        let window = Some(wire::OwnWindow {
            command: command.to_string(),
        });
        let guest = Box::new(Previewing { window });
        let error = register(&mut r, Origin::Outside, guest)
            .err()
            .map(|error| error.code);
        assert_eq!(error, refused, "{command}");
        let spec =
            (r.panels()).find_map(|(_, p)| (p.spec().id == "probe.preview").then(|| p.spec()));
        let runs = spec.map(|spec| spec.window);
        assert_eq!(
            runs,
            refused.is_none().then_some(Some(command)),
            "{command}"
        );
    }
}

/// E, the window's layers: how many of the file's layers are off in the window, and a key of the
/// choice, the same each time the window comes to the same choice.
#[test]
fn the_layers_are_the_windows() {
    let page = Page::of("layers", ifpdf_view_document::testing::braille_pdf());
    let mut asked = Asked::of(Origin::Outside, page);
    let window = asked.window.0;
    let layers = |asked: &mut Asked| match asked.ask(wire::Query::Layers { window }).unwrap() {
        wire::Answer::Layers(Some(layers)) => layers,
        other => panic!("the window's layers: {other:?}"),
    };
    let w = asked.window;
    let read = |s: &Session| s.layers_of(w).is_some();
    settle(&mut asked.session, &asked.jobs, &read, "the layers read");
    let layer = {
        let layers = asked.session.layers_of(w).unwrap().unwrap();
        let [number, generation] = layers.items[0].id;
        format!("{number} {generation}")
    };
    let mut seen = Vec::new();
    for on in [false, true, false, true] {
        if !seen.is_empty() {
            let settings = json!({ "layer": layer, "on": on });
            asked
                .run("layer.visible", settings)
                .expect("the layer turns");
        }
        seen.push(layers(&mut asked));
    }
    let offs: Vec<usize> = seen.iter().map(|layers| layers.off).collect();
    assert_eq!(offs, [1, 0, 1, 0], "the file's one layer, off by default");
    assert_ne!(seen[1].key, seen[0].key, "another choice, another key");
    assert_eq!(seen[3], seen[1], "the same choice again, the same key");
    let none = asked.ask(wire::Query::Layers { window: window + 1 });
    assert_eq!(none.unwrap(), wire::Answer::Layers(None));
}

/// What the reading guest was handed back.
type Handed = Arc<Mutex<Vec<(wire::Piece, wire::Output)>>>;

/// A guest whose finder plans a piece of the page shown once its command `reading.read` has run or
/// its tool was picked, until it has that piece, and View's reading of the codes in a frame until
/// it has its end; its command `reading.held` asks the frame held for `finder`.
struct Reading {
    handed: Handed,
    wants: bool,
    /// With a check `reading.check` that holds its tool: the status and overlay asked of it.
    check: Option<Asks>,
}

/// The requests of a check asked, by name.
type Asks = Arc<Mutex<Vec<&'static str>>>;

impl Reading {
    /// Whether it was handed a piece of the page, not of a frame.
    fn has_page(&self) -> bool {
        (self.handed.lock().unwrap().iter()).any(|(piece, _)| of_page(piece))
    }
}

/// Whether a piece of the reading guest's is of the page: it reads that itself.
fn of_page(piece: &wire::Piece) -> bool {
    matches!(piece.reader, wire::Reader::Guest(_))
}

impl wire::Guest for Reading {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("reading", &[], &[]);
        declaration.texts.clear();
        let settings = json!({ "type": "object", "properties": { "finder": {} } });
        declaration.commands = ["reading.read", "reading.held"]
            .map(|id| wire::CommandDecl {
                settings: settings.clone(),
                ..command(id, None)
            })
            .to_vec();
        declaration.finders = vec![wire::FinderDecl {
            id: "reading.codes".to_string(),
            ..Default::default()
        }];
        declaration.tools = vec![wire::ToolDecl {
            aim: false,
            frame: Some("reading.codes".to_string()),
            ..tool("reading.reader")
        }];
        if self.check.is_some() {
            declaration.checks = vec![wire::CheckDecl {
                id: "reading.check".to_string(),
                group: wire::CheckGroup::Find,
                icon: wire::Icon::default(),
                tool: Some("reading.reader".to_string()),
            }];
        }
        declaration
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Run { command, .. } if command == "reading.read" => {
                self.wants = true;
                wire::Response::Output(json!({}))
            }
            wire::Request::Run {
                window, settings, ..
            } => {
                let finder = settings["finder"].as_str().unwrap_or_default().to_string();
                let window = window.unwrap_or_default();
                let answer = reach.ask(wire::Query::Held { window, finder })?;
                wire::Response::Output(json!({ "answer": serde_json::to_value(answer).unwrap() }))
            }
            wire::Request::Plan { frame: None, .. } if self.wants && !self.has_page() => {
                wire::Response::Plan(Some(piece(&["GuestInk"])))
            }
            wire::Request::Plan {
                frame: Some([l, t, r, b]),
                ..
            } => {
                let region = [l.floor(), t.floor(), r.ceil(), b.ceil()].map(|side| side as u32);
                // Each frame read once.
                let read = (self.handed.lock().unwrap().iter())
                    .any(|(piece, _)| !of_page(piece) && piece.region == region);
                wire::Response::Plan((!read).then(|| wire::Piece {
                    region,
                    reader: wire::Reader::Codes,
                    ..piece(&[])
                }))
            }
            wire::Request::Work { .. } => wire::Response::Output(json!({})),
            wire::Request::Plan { .. } => wire::Response::Plan(None),
            // Its setting: the page shown read at each pick of its tool.
            wire::Request::Shown { tool, .. } if tool == "reading.reader" => {
                self.wants = true;
                wire::Response::Done
            }
            wire::Request::Found { piece, output, .. } => {
                self.handed.lock().unwrap().push((piece, output));
                wire::Response::Done
            }
            wire::Request::CheckStatus { .. } => {
                (self.check.iter()).for_each(|asks| asks.lock().unwrap().push("status"));
                wire::Response::Text(wire::Text::Plain("said".to_string()))
            }
            wire::Request::CheckOverlay { .. } => {
                (self.check.iter()).for_each(|asks| asks.lock().unwrap().push("overlay"));
                wire::Response::Marks(Vec::new())
            }
            wire::Request::Overlay { .. } => wire::Response::Marks(Vec::new()),
            wire::Request::Tags { .. } => wire::Response::Tags(Vec::new()),
            wire::Request::Options { .. } => wire::Response::Content(None),
            wire::Request::Shape { .. } => wire::Response::Shape(wire::PointerShape::Cross),
            _ => wire::Response::Done,
        })
    }
}

/// A session with the reading guest, built in, and a window showing a marked page, drawn.
fn reading_bench(name: &str) -> (Registrar, Session, WindowId, Jobs, Handed, Page) {
    reading_bench_of(name, None)
}

/// [`reading_bench`], the guest with its check when `check` is given.
fn reading_bench_of(
    name: &str,
    check: Option<Asks>,
) -> (Registrar, Session, WindowId, Jobs, Handed, Page) {
    let handed = Handed::default();
    let mut r = view();
    let of = Arc::clone(&handed);
    let make: ifpdf_view_commands::GuestMaker = Arc::new(move || {
        Box::new(Reading {
            handed: Arc::clone(&of),
            wants: false,
            check: check.clone(),
        })
    });
    r.guest_made(Origin::BuiltIn, make)
        .expect("the reading guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    session.set_area(w, 800.0, 600.0, 1.0);
    let jobs = Jobs::new(1, None);
    let page = Page::new(name);
    let source = ifpdf_view_commands::Source::Path(page.pdf.clone());
    session.open(w, source, &jobs);
    settle(&mut session, &jobs, &|s| !s.busy(), "the page is drawn");
    (r, session, w, jobs, handed, page)
}

/// E, a tool shown (`wire::Request::Shown`): the guest whose tool is picked hears it, and its
/// finder's plan of the page shown is asked again though its search of that page had ended, so
/// the piece of the page its setting asks is read; nothing before the pick.
#[test]
fn a_guest_hears_its_tool_picked() {
    let (r, mut session, w, jobs, handed, _page) = reading_bench("shown");
    settle(
        &mut session,
        &jobs,
        &|s| !s.busy(),
        "its search of the page ends",
    );
    assert!(handed.lock().unwrap().is_empty(), "nothing read unasked");
    let mut cx = RunContext::new(&mut session, Some(w), &jobs);
    r.registry()
        .run_json(&mut cx, "tool.pick", json!({ "id": "reading.reader" }))
        .expect("the tool in hand");
    let read = |_: &Session| !handed.lock().unwrap().is_empty();
    settle(&mut session, &jobs, &read, "the page read at the pick");
    let (piece, _) = handed.lock().unwrap()[0].clone();
    assert!(of_page(&piece), "{piece:?}");
}

/// E, the frame held: a guest's finder has none before its frame command; then its page, the
/// frame as given and at home, and its state as the core holds it, waiting or reading before its
/// end and read after it, with no error. Another's finder is refused.
#[test]
fn the_frame_held_is_read_as_the_core_holds_it() {
    let (r, mut session, w, jobs, handed, _page) = reading_bench("held");
    let held = |session: &mut Session, finder: &str| {
        let mut cx = RunContext::new(session, Some(w), &jobs);
        let settings = json!({ "finder": finder });
        let output = r.registry().run_json(&mut cx, "reading.held", settings)?;
        let answer: wire::Answer = serde_json::from_value(output["answer"].clone()).unwrap();
        let wire::Answer::Held(held) = answer else {
            panic!("a frame held: {answer:?}");
        };
        Ok::<_, Error>(held)
    };
    assert_eq!(held(&mut session, "reading.codes").unwrap(), None);
    let mm = |side: f32| f64::from(ifpdf_view_document::testing::mm(side));
    let rect = [mm(10.0), mm(10.0), mm(30.0), mm(25.0)];
    let [left, bottom, right, top] = rect;
    let frame = json!({ "page": 1, "left": right, "bottom": top, "right": left, "top": bottom });
    let mut cx = RunContext::new(&mut session, Some(w), &jobs);
    r.registry()
        .run_json(&mut cx, "reading.codes.frame", frame)
        .expect("the frame is held");
    let before = held(&mut session, "reading.codes").unwrap().expect("held");
    let reads = [wire::HeldState::Waiting, wire::HeldState::Reading];
    assert!(reads.contains(&before.state), "{before:?}");
    assert_eq!(
        (before.page, before.rect, before.failed.clone()),
        (1, rect, None)
    );
    let [l, t, r_, b] = before.home;
    assert!(l < r_ && t < b, "at home, from the top: {:?}", before.home);
    let ended = |_: &Session| !handed.lock().unwrap().is_empty();
    settle(&mut session, &jobs, &ended, "the frame read");
    let after = held(&mut session, "reading.codes").unwrap().expect("held");
    assert_eq!(
        (after.state, after.failed, after.rect),
        (wire::HeldState::Read, None, rect)
    );
    assert!(held(&mut session, "barcodes").is_err(), "another's finder");
}




#[test]
fn a_section_left_for_another_tool_is_not_asked() {
    let asks = Asks::default();
    let (r, mut session, w, jobs, _handed, _page) = reading_bench_of("aside", Some(asks.clone()));
    let pick = |session: &mut Session, id: &str| {
        let mut cx = RunContext::new(session, Some(w), &jobs);
        r.registry()
            .run_json(&mut cx, "tool.pick", json!({ "id": id }))
            .expect("the tool in hand");
    };
    let drawn = |session: &Session| {
        let status = session.check_status(w);
        let mut overlay = Overlay::default();
        if let Some(check) = session.check(w) {
            check.overlay(&PanelView::new(session, w), &mut overlay);
        }
        (status, overlay.marks.len())
    };
    let on = |session: &Session| session.view(w).and_then(|view| view.check());
    pick(&mut session, "reading.reader");
    assert_eq!(on(&session), Some("reading.check"), "its tool puts it on");
    let said = Some(Text::Plain("said".to_string()));
    assert_eq!(drawn(&session), (said.clone(), 0));
    assert_eq!(*asks.lock().unwrap(), ["status", "overlay"]);
    asks.lock().unwrap().clear();
    pick(&mut session, "view.hand");
    assert_eq!(
        on(&session),
        Some("reading.check"),
        "the section stays open"
    );
    assert_eq!(drawn(&session), (Some(Text::Plain(String::new())), 0));
    assert!(
        asks.lock().unwrap().is_empty(),
        "{:?}",
        asks.lock().unwrap()
    );
    pick(&mut session, "reading.reader");
    assert_eq!(drawn(&session), (said, 0));
    assert_eq!(*asks.lock().unwrap(), ["status", "overlay"]);
}




#[test]
fn the_first_frame_read_puts_its_tools_check_on() {
    let (r, mut session, w, jobs, handed, _page) = reading_bench_of("first", Some(Asks::default()));
    let run = |session: &mut Session, id: &str, settings: Value| {
        let mut cx = RunContext::new(session, Some(w), &jobs);
        r.registry()
            .run_json(&mut cx, id, settings)
            .expect("it runs");
    };
    let on = |session: &Session| session.view(w).and_then(|view| view.check());
    let mm = |side: f32| f64::from(ifpdf_view_document::testing::mm(side));
    let frame = |from: f32| {
        let (left, right) = (mm(from), mm(from + 20.0));
        json!({ "page": 1, "left": left, "bottom": mm(10.0), "right": right, "top": mm(25.0) })
    };
    let handed = &handed;
    let read = |n: usize| move |_: &Session| handed.lock().unwrap().len() == n;
    run(&mut session, "reading.codes.frame", frame(10.0));
    assert_eq!(on(&session), None, "none before the frame is read");
    settle(&mut session, &jobs, &read(1), "the first frame read");
    assert_eq!(on(&session), Some("reading.check"));
    let off = json!({ "id": "reading.check", "on": false });
    run(&mut session, "check.pick", off);
    run(&mut session, "reading.codes.frame", frame(40.0));
    settle(&mut session, &jobs, &read(2), "the second frame read");
    assert_eq!(on(&session), None, "the first frame of the document alone");
}



#[test]
fn shows_names_the_document_opened() {
    let mut asked = Asked::new("document", Origin::Outside);
    let (window, w) = (asked.window.0, asked.window);
    let document = |asked: &mut Asked| {
        let wire::Answer::Shows(Some(shows)) = asked.ask(wire::Query::Shows { window }).unwrap()
        else {
            panic!("a page is shown");
        };
        let held = (asked.session.view(w)).and_then(|view| view.document());
        assert_eq!(Some(shows.document), held.map(|id| id.0));
        shows.document
    };
    let first = document(&mut asked);
    let other = Page::new("document-other");
    let path = other.pdf.to_str().unwrap().to_string();
    asked
        .run("file.open", json!({ "path": path }))
        .expect("it opens");
    settle(&mut asked.session, &asked.jobs, &|s| !s.busy(), "drawn");
    assert_ne!(document(&mut asked), first);
}

/// A guest with a command whose menu entry carries a check: it
/// answers `wrong` where it should answer the check, and logs every request it gets.
struct Checking {
    on: bool,
    wrong: bool,
    log: Log,
}

impl wire::Guest for Checking {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            checked: vec!["probe.on".to_string()],
            ..declaration("probe", &["probe.on", "probe.plain"], &[])
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        self.log.lock().unwrap().push(request.clone());
        Ok(match request {
            wire::Request::Run { command, .. } if command == "probe.on" => {
                self.on = !self.on;
                wire::Response::Output(json!({}))
            }
            wire::Request::Checked { .. } if !self.wrong => wire::Response::Checked(self.on),
            _ => wire::Response::Done,
        })
    }
}

/// A guest's command it names checked shows its answer in the menu, and only that command is
/// asked; a guest naming for its check a command it does not declare, View's or another guest's,
/// is refused at registration; an answer out of place stops it and the entry has no check.
#[test]
fn a_guest_checks_its_own_commands_alone() {
    let checking = |wrong: bool| {
        let log = Log::default();
        let guest = Checking {
            on: false,
            wrong,
            log: Arc::clone(&log),
        };
        let mut r = view();
        register(&mut r, Origin::Outside, Box::new(guest)).expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        (r, session, window, log)
    };
    let (r, mut session, window, log) = checking(false);
    let checked = |session: &Session, id: &str| r.registry().checked(id, session, window);
    assert_eq!(checked(&session, "probe.on"), Some(false));
    let jobs = Jobs::new(1, None);
    let mut cx = RunContext::new(&mut session, Some(window), &jobs);
    (r.registry().run_json(&mut cx, "probe.on", json!({}))).expect("it runs");
    assert_eq!(checked(&session, "probe.on"), Some(true));
    assert_eq!(checked(&session, "probe.plain"), None);
    let asked: Vec<_> = (log.lock().unwrap().iter())
        .filter_map(|request| match request {
            wire::Request::Checked { window: w, command } => Some((*w, command.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(asked, vec![(window.0, "probe.on".to_string()); 2]);
    // View's command, or one of another guest registered before it.
    for (stranger, others) in [("view.boxes", None), ("probe.on", Some("probe"))] {
        let mut r = view();
        if let Some(first) = others {
            let (guest, _) = probe(declaration(first, &["probe.on"], &[]));
            register(&mut r, Origin::Outside, guest).expect("the first registers");
        }
        let (guest, _) = probe(wire::Declaration {
            checked: vec![stranger.to_string()],
            texts: Vec::new(),
            ..declaration("other", &["other.on"], &[])
        });
        let error =
            (register(&mut r, Origin::Outside, guest)).expect_err("another's check is refused");
        assert_eq!(error.code, "extension.failed", "{stranger}: {error}");
        assert!(
            r.registry()
                .specs()
                .all(|spec| spec.id.as_str() != "other.on")
        );
    }
    let (r, session, window, _) = checking(true);
    assert_eq!(r.registry().checked("probe.on", &session, window), None);
    assert!(
        stopped(&r, "probe").is_some(),
        "an answer out of place stops it"
    );
}

/// The entries of the window's Quality Control section's palette, by what each runs.
fn palette_runs(r: &Registrar, session: &Session, window: WindowId) -> Vec<String> {
    let (_, panel) = (r.panels())
        .find(|(_, panel)| panel.spec().id == "view.quality")
        .expect("the section");
    let Content::List(items) = panel.content(&PanelView::new(session, window)) else {
        panic!("the section's rows");
    };
    (items.iter())
        .filter_map(|item| match item {
            Content::Palette(groups) => Some(groups),
            _ => None,
        })
        .flatten()
        .flat_map(|group| group.items.iter().map(|item| item.run.id.clone()))
        .collect()
}

/// Simulate Seamless Print's commands stay View's, registered under `view.seamless` beside its
/// guest: every `repeat.*` command is the extension's, and its switch off
/// refuses each and offers none (no menu entry, toolbar button or chord), and takes its palette
/// entry out of the Quality Control section.
#[test]
fn seamless_off_refuses_its_commands() {
    let r = view();
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let w = session.open_window();
    let jobs = Jobs::new(1, None);
    let run = |session: &mut Session, id: &str, settings: Value| {
        let mut cx = RunContext::new(session, Some(w), &jobs);
        r.registry().run_json(&mut cx, id, settings)
    };
    let ids: Vec<String> = (r.registry().specs())
        .map(|spec| spec.id.as_str().to_string())
        .filter(|id| id.starts_with("repeat."))
        .collect();
    assert!(ids.contains(&"repeat.on".to_string()), "{ids:?}");
    for id in &ids {
        assert_eq!(r.registry().source(id), Some("view.seamless"), "{id}");
        assert!(session.offers(id), "{id} offered while on");
    }
    assert!(palette_runs(&r, &session, w).contains(&"repeat.on".to_string()));

    run(
        &mut session,
        "app.extension",
        json!({ "id": "view.seamless", "on": false }),
    )
    .expect("off");
    for id in &ids {
        assert!(!session.offers(id), "{id} offered");
        let error = run(&mut session, id, json!({})).expect_err(id);
        assert_eq!(
            (error.code, error.get("id")),
            ("extension.off", Some("view.seamless")),
            "{id}"
        );
    }
    assert!(!palette_runs(&r, &session, w).contains(&"repeat.on".to_string()));
}

/// A guest with a switch beside any check: its entry runs `run`, its status tells the window's
/// mode as `Query::Mode` answers it; `out_of_place` answers its entry with nothing it may.
struct Switching {
    run: &'static str,
    out_of_place: bool,
}

impl wire::Guest for Switching {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            switches: vec![wire::SwitchDecl {
                id: "probe.switch".to_string(),
                group: wire::CheckGroup::Find,
                icon: wire::Icon("M0 0H24V24H0Z".to_string()),
            }],
            texts: Vec::new(),
            ..declaration("probe", &["probe.on"], &[])
        }
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Switch { .. } if self.out_of_place => wire::Response::Done,
            wire::Request::Switch { .. } => wire::Response::Switch(Some(wire::SwitchPart {
                label: wire::Text::Plain("Probe".to_string()),
                on: true,
                run: wire::Invocation {
                    id: self.run.to_string(),
                    settings: json!({}),
                },
                note: None,
                rows: vec![wire::Content::Label(wire::Text::Plain("row".to_string()))],
            })),
            wire::Request::SwitchStatus { window, .. } => {
                let mut mode = |window| match reach.ask(wire::Query::Mode { window }) {
                    Ok(wire::Answer::Mode(mode)) => format!("{mode:?}"),
                    other => panic!("{other:?}"),
                };
                let text = format!("{} {}", mode(window), mode(window + 1000));
                wire::Response::Note(Some(wire::Text::Plain(text)))
            }
            _ => wire::Response::Done,
        })
    }
}

/// A guest's switch stands in the Quality Control section beside any check, with its entry, its
/// rows and its status part, and reads the window's mode; an entry running another's command or
/// an answer out of place stops it and its entry goes; a switch's id outside the form, not its
/// own or declared twice is refused at registration.
#[test]
fn a_guests_switch_stands_beside_any_check() {
    let switching = |run: &'static str, out_of_place: bool| {
        let mut r = view();
        let guest = Switching { run, out_of_place };
        register(&mut r, Origin::Outside, Box::new(guest)).expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        (r, session, window)
    };
    let (r, mut session, w) = switching("probe.on", false);
    let runs = palette_runs(&r, &session, w);
    assert!(runs.contains(&"probe.on".to_string()), "{runs:?}");
    let status = |session: &Session| session.repeat_status(w);
    let plain = |text: &str| Some(Text::Plain(text.to_string()));
    assert_eq!(status(&session), plain("Some(\"view.preview\") None"));
    let jobs = Jobs::new(1, None);
    let mut cx = RunContext::new(&mut session, Some(w), &jobs);
    (r.registry().run_json(&mut cx, "view.wireframe", json!({}))).expect("Wireframe");
    assert_eq!(status(&session), plain("Some(\"view.wireframe\") None"));

    for (run, out_of_place) in [("view.boxes", false), ("probe.on", true)] {
        let (r, session, w) = switching(run, out_of_place);
        assert!(
            !palette_runs(&r, &session, w).contains(&run.to_string()),
            "{run}"
        );
        assert!(stopped(&r, "probe").is_some(), "{run}: stopped");
        assert_eq!(
            session.repeat_status(w),
            None,
            "a stopped guest tells nothing"
        );
    }

    for (ids, code) in [
        (vec!["probe.Switch"], "point.name"),
        (vec!["other.switch"], "extension.outside"),
        (vec!["probe.switch", "probe.switch"], "point.taken"),
    ] {
        let mut r = view();
        let (guest, _) = probe(wire::Declaration {
            switches: (ids.iter())
                .map(|id| wire::SwitchDecl {
                    id: id.to_string(),
                    group: wire::CheckGroup::Simulate,
                    icon: wire::Icon("M0 0H24V24H0Z".to_string()),
                })
                .collect(),
            texts: Vec::new(),
            ..declaration("probe", &["probe.on"], &[])
        });
        let error = (register(&mut r, Origin::Outside, guest)).expect_err("refused");
        assert_eq!(error.code, code, "{ids:?}: {error}");
    }
}

/// a tab of the settings window outside the form, one another extension has or the same
/// one twice, a second one on the Color tab, and any of an outside extension are refused at
/// registration.
#[test]
fn a_settings_tab_out_of_place_is_refused() {
    use wire::SettingsPlace::{Color, Page};
    let with_tabs = |id: &str, ids: &[&str], place| {
        let (guest, _) = probe(wire::Declaration {
            settings_tabs: (ids.iter())
                .map(|id| wire::SettingsTabDecl {
                    id: id.to_string(),
                    title: "probe-tab".to_string(),
                    place,
                })
                .collect(),
            texts: Vec::new(),
            ..declaration(id, &[], &[])
        });
        guest
    };
    let mut r = view();
    (register(
        &mut r,
        Origin::Module,
        with_tabs("first", &["first.tab"], Page),
    ))
    .expect("a tab");
    for (origin, ids, place, code) in [
        (Origin::Module, vec!["tab"], Page, "point.name"),
        (Origin::Module, vec!["probe.Tab"], Page, "point.name"),
        (Origin::Module, vec!["first.tab"], Page, "point.taken"),
        (
            Origin::Module,
            vec!["probe.tab", "probe.tab"],
            Page,
            "point.taken",
        ),
        (
            Origin::Module,
            vec!["probe.tab", "probe.other"],
            Color,
            "extension.failed",
        ),
        (
            Origin::Outside,
            vec!["probe.tab"],
            Page,
            "extension.outside",
        ),
    ] {
        let guest = with_tabs("probe", &ids, place);
        let error = (register(&mut r, origin, guest)).expect_err("refused");
        assert_eq!(error.code, code, "{ids:?}: {error}");
    }
}

/// A guest whose panel shows its tree.
///
struct Treeing(Vec<wire::TreeNode>);

impl wire::Guest for Treeing {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = declaration("probe", &[], &[]);
        declaration.texts[0]
            .ftl
            .push_str("panel-probe-tree = Tree\n");
        declaration.panels = vec![wire::PanelDecl {
            id: "probe.tree".to_string(),
            place: wire::PanelPlace::Side,
            contexts: Vec::new(),
            full_mode: false,
            title: "panel-probe-tree".to_string(),
            window: None,
        }];
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Panel { .. } => {
                wire::Response::Content(Some(wire::Content::Tree(self.0.clone())))
            }
            _ => wire::Response::Done,
        })
    }
}

/// A guest whose panel shows the content it holds.
struct Showing(wire::Content);

impl wire::Guest for Showing {
    fn declare(&self) -> wire::Declaration {
        Treeing(Vec::new()).declare()
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Panel { .. } => wire::Response::Content(Some(self.0.clone())),
            _ => wire::Response::Done,
        })
    }
}

/// What the panel of a guest showing `content` shows, asked twice, and why the guest is stopped,
/// if it is.
fn shown_twice(content: wire::Content) -> ([Content; 2], Option<String>) {
    let mut r = view();
    (register(&mut r, Origin::BuiltIn, Box::new(Showing(content)))).expect("the guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let window = session.open_window();
    let panel = r.find_panel("probe.tree").expect("the panel");
    let once = || panel.content(&PanelView::new(&session, window));
    let shown = [once(), once()];
    (shown, stopped(&r, "probe"))
}

/// a name out of a file in an extension's text neither turns the line nor breaks it: what
/// disturbs it is a space. A plain text keeps the line breaks it is written with.
#[test]
fn a_text_of_an_extension_is_shown_undisturbed() {
    let name = "a\u{202e}b\u{7}c\r\nd".to_string();
    let args = |name: &str| vec![("n", name.to_string())];
    let key = "codes-layers-off";
    let shown = |text| {
        let ([shown, _], stopped) = shown_twice(wire::Content::Label(text));
        assert_eq!(stopped, None);
        shown
    };
    let plain = Text::Plain("a b c\nd".to_string());
    assert_eq!(
        shown(wire::Text::Plain(name.clone())),
        Content::Label(plain)
    );
    let message = Text::Message {
        key: TextKey::message(key),
        args: args("a b c d"),
    };
    let told = wire::Text::message(key, args(&name));
    assert_eq!(shown(told), Content::Label(message));
}

/// A guest showing one content in its panel, in its tool's options and, where it has one, at its tab
/// of the settings.
struct Placing {
    content: wire::Content,
    tab: bool,
}

impl wire::Guest for Placing {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = Treeing(Vec::new()).declare();
        declaration.commands = vec![command("probe.go", None)];
        declaration.tools = vec![tool("probe.dot")];
        if self.tab {
            declaration.settings_tabs.push(wire::SettingsTabDecl {
                id: "probe.tab".to_string(),
                title: "panel-probe-tree".to_string(),
                place: wire::SettingsPlace::Page,
            });
        }
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Panel { .. }
            | wire::Request::Options { .. }
            | wire::Request::SettingsTab { .. } => {
                wire::Response::Content(Some(self.content.clone()))
            }
            wire::Request::Window { .. } => wire::Response::Window(Box::new(wire::WindowContent {
                title: wire::Text::Plain("Wide".to_string()),
                picture: None,
                above: Some(self.content.clone()),
                beside: None,
                status: None,
            })),
            _ => wire::Response::Done,
        })
    }
}

/// a picture stands in a panel of a native guest alone, once an id, its ratio within
/// bounds; out of its place, from outside or twice it stops the guest, as a slider with no number to
/// run does. A slider's knob is taken into its row.
#[test]
fn a_picture_and_a_slider_out_of_place_stop_the_guest() {
    let plain = || wire::Text::Plain(String::new());
    let pixels = |bytes: usize| -> Arc<dyn AsRef<[u8]> + Send + Sync> { Arc::new(vec![9; bytes]) };
    let side = wire::Image::MAX_SIDE;
    assert_eq!(side, 8192);
    for (width, height, bytes, made) in [
        (2, 3, 24, true),
        (side, 1, 4 * side as usize, true),
        (0, 3, 0, false),
        (side + 1, 1, 4 * (side as usize + 1), false),
        (1, side + 1, 4 * (side as usize + 1), false),
        (2, 3, 23, false),
        (2, 3, 25, false),
    ] {
        let image = wire::Image::new(width, height, pixels(bytes));
        assert_eq!(image.is_some(), made, "{width} x {height}, {bytes} bytes");
    }

    let image = wire::Image::new(2, 3, pixels(24));
    let picture = |ratio| wire::Content::Picture {
        id: "p".to_string(),
        image: image.clone(),
        ratio,
        name: plain(),
    };
    let slider = |at, max, [low, high, knob]: [&str; 3]| {
        let run = |id: &str| wire::Invocation {
            id: id.to_string(),
            settings: json!({}),
        };
        wire::Content::Slider {
            label: plain(),
            at,
            text: plain(),
            ends: [(plain(), run(low)), (plain(), run(high))],
            run: run(knob),
            key: "at".to_string(),
            max,
        }
    };
    let own = ["probe.go"; 3];
    let asked = |origin, content: wire::Content| {
        let mut r = view();
        let tab = origin == Origin::Module;
        // A picture has no JSON: from outside it comes as it is, to View's own refusal.
        let bare = matches!(
            content,
            wire::Content::Picture { .. } | wire::Content::Canvas { .. }
        );
        let guest = Box::new(Placing { content, tab });
        let registers = match bare {
            true => r.guest(origin, guest),
            false => register(&mut r, origin, guest),
        };
        registers.expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        (r, session, window)
    };
    let in_panel = |origin, content| {
        let (r, session, window) = asked(origin, content);
        let panel = r.find_panel("probe.tree").expect("the panel");
        let shown = panel.content(&PanelView::new(&session, window));
        (shown, stopped(&r, "probe").is_some())
    };
    let native = [Origin::Module, Origin::BuiltIn];
    let any = [Origin::Module, Origin::BuiltIn, Origin::Outside];
    let nothing = Content::List(Vec::new());

    for origin in native {
        for (given, kept) in [(0.05, 0.1), (0.75, 0.75), (9.0, 4.0), (f64::NAN, 0.75)] {
            let (shown, stop) = in_panel(origin, picture(given));
            let Content::Picture(shown) = shown else {
                panic!("{origin:?}, {given}: {shown:?}");
            };
            assert!(!stop, "{origin:?}, {given}");
            assert_eq!(
                (shown.panel.as_str(), shown.id.as_str()),
                ("probe.tree", "p")
            );
            assert_eq!((&shown.image, shown.ratio), (&image, kept), "{given}");
        }
        let twice = wire::Content::List(vec![picture(1.0), picture(1.0)]);
        assert_eq!(in_panel(origin, twice), (nothing.clone(), true), "twice");
        let (r, session, window) = asked(origin, picture(1.0));
        let tool = r.make_tool("probe.dot").expect("the tool is made");
        assert_eq!(tool.options(&ToolView::new(&session, window)), None);
        assert!(
            stopped(&r, "probe").is_some(),
            "{origin:?}: the options bar"
        );
    }
    let (r, session, _) = asked(Origin::Module, picture(1.0));
    let shown = session.settings_content(SettingsTab::Module("probe.tab"), None);
    assert!(matches!(shown, Content::Warning(_)), "{shown:?}");
    assert!(stopped(&r, "probe").is_some(), "a tab of the settings");
    let outside = in_panel(Origin::Outside, picture(1.0));
    assert_eq!(outside, (nothing.clone(), true), "from outside");

    // A canvas stands where a picture may, its id one among both.
    let canvas = || wire::Content::Canvas {
        id: "p".to_string(),
        ratio: 1.0,
        name: plain(),
    };
    let both = wire::Content::List(vec![picture(1.0), canvas()]);
    for (origin, content, bar, reason) in [
        (Origin::Module, canvas(), false, "nobody registered"),
        (Origin::Module, both, false, "two pictures or canvases `p`"),
        (Origin::Outside, canvas(), false, "an outside extension"),
        (Origin::Module, canvas(), true, "out of a panel"),
    ] {
        let (r, session, window) = asked(origin, content);
        if bar {
            let tool = r.make_tool("probe.dot").expect("the tool is made");
            assert_eq!(tool.options(&ToolView::new(&session, window)), None);
        } else {
            let panel = r.find_panel("probe.tree").expect("the panel");
            assert_eq!(panel.content(&PanelView::new(&session, window)), nothing);
        }
        let why = stopped(&r, "probe").expect(reason);
        assert!(why.contains(reason), "{reason}: {why}");
    }

    for origin in any {
        for (given, knob) in [(7.0, 1.0), (-1.0, 0.0), (0.25, 0.25)] {
            let (shown, stop) = in_panel(origin, slider(given, 100.0, own));
            let Content::Slider { at, max, .. } = shown else {
                panic!("{origin:?}, {given}: {shown:?}");
            };
            assert_eq!((at, max, stop), (knob, 100.0, false), "{given}");
        }
        for (at, max) in [
            (0.5, 0.0),
            (0.5, -1.0),
            (0.5, f64::NAN),
            (0.5, f64::INFINITY),
            (f64::NAN, 100.0),
        ] {
            let refused = in_panel(origin, slider(at, max, own));
            assert_eq!(
                refused,
                (nothing.clone(), true),
                "{origin:?}: {at} of {max}"
            );
        }
    }
    // What a panel's own window shows is no answer from outside.
    for origin in any {
        let (r, session, window) = asked(origin, slider(0.5, 100.0, own));
        let shown = session.window_content(window, "probe.tree");
        let outside = origin == Origin::Outside;
        assert_eq!(shown.above.is_none(), outside, "{origin:?}: {shown:?}");
        assert_eq!(stopped(&r, "probe").is_some(), outside, "{origin:?}");
    }
    // A button's rule: one from outside runs its own commands alone.
    for at in 0..3 {
        let mut runs = own;
        runs[at] = "nobody.has";
        let another = in_panel(Origin::Outside, slider(0.5, 100.0, runs));
        assert_eq!(another, (nothing.clone(), true), "{runs:?}");
    }

    // a wrapped text that takes a press keeps its words and its command.
    let under = |id: &str| wire::Content::Under {
        text: wire::Text::Plain("Two\nlines".to_string()),
        run: wire::Invocation {
            id: id.to_string(),
            settings: json!({ "n": 2 }),
        },
    };
    for origin in any {
        let (shown, stop) = in_panel(origin, under("probe.go"));
        let Content::Under { text, run } = shown else {
            panic!("{origin:?}: {shown:?}");
        };
        let words = Content::Whole(Text::Plain("Two\nlines".to_string()));
        assert_eq!((*text, stop), (words, false), "{origin:?}");
        assert_eq!(
            (run.id.as_str(), run.settings),
            ("probe.go", json!({ "n": 2 }))
        );
    }
    let another = in_panel(Origin::Outside, under("nobody.has"));
    assert_eq!(another, (nothing.clone(), true), "another's command");
}

/// a number field's range that is not finite or has its least above its most stops the
/// guest; one of a length is not read.
#[test]
fn a_range_no_number_is_in_stops_the_guest() {
    let shown = |range: [f64; 2], length: Option<wire::LengthField>| {
        let plain = || wire::Text::Plain(String::new());
        shown_twice(wire::Content::Stepped {
            amount: Box::new(wire::Content::Amount {
                label: plain(),
                value: 0.0,
                decimals: 0,
                unit: plain(),
                tip: None,
                run: wire::Invocation {
                    id: "probe.go".to_string(),
                    settings: json!({}),
                },
                key: "at".to_string(),
                enabled: true,
                length,
                range: Some(range),
                check: None,
            }),
            step: [1.0, 10.0],
        })
        .1
    };
    for range in [
        [180.0, -180.0],
        [f64::NAN, 180.0],
        [-180.0, f64::NAN],
        [f64::NEG_INFINITY, 180.0],
        [-180.0, f64::INFINITY],
    ] {
        let why = shown(range, None).expect("stopped");
        assert!(why.contains("range"), "{range:?}: {why}");
    }
    for range in [[-180.0, 180.0], [5.0, 5.0]] {
        assert_eq!(shown(range, None), None, "{range:?}");
    }
    let length = wire::LengthField {
        shown: wire::Unit::Millimeters,
        decimals: [1, 3, 1],
        key: "unit".to_string(),
    };
    assert_eq!(shown([180.0, -180.0], Some(length)), None, "a length");
}

/// The icons of a guest's answers are kept for the process, so they are bounded: 256 paths a
/// guest, 4096 bytes a path; past them the generic icon, those kept before still shown, and
/// another guest's not lost.
#[test]
fn the_icons_of_answers_are_bounded() {
    let mark = |path: String| wire::Content::Mark {
        icon: wire::Icon(path),
        label: wire::Text::Plain(String::new()),
    };
    let paths = |name: u32| (0..300).map(move |n| format!("M{name} {n}H9"));
    let icons = |content: &Content| -> Vec<String> {
        let Content::List(items) = content else {
            panic!("a list: {content:?}");
        };
        let path = |item: &Content| match item {
            Content::Mark { icon, .. } => icon.0.to_string(),
            other => panic!("a mark: {other:?}"),
        };
        items.iter().map(path).collect()
    };
    for name in [82, 83] {
        let given: Vec<String> = paths(name).collect();
        let marks = given.iter().cloned().map(mark).collect();
        let (shown, stop) = shown_twice(wire::Content::List(marks));
        assert_eq!(stop, None);
        for content in &shown {
            let shown = icons(content);
            assert_eq!(shown[..256], given[..256], "kept");
            assert!(shown[256..].iter().all(String::is_empty), "the generic");
        }
    }
    let long = |bytes: usize| format!("M{}", "0".repeat(bytes - 1));
    let marks = vec![mark(long(4096)), mark(long(4097))];
    let (shown, _) = shown_twice(wire::Content::List(marks));
    assert_eq!(icons(&shown[0]), [long(4096), String::new()]);
}

/// An entry's chosen tab is one of its tabs, else the guest is stopped and nothing of it reaches
/// the field, which counts from it; tabs without places hold the first.
#[test]
fn a_hostile_entry_is_refused() {
    let text = || wire::Text::Plain(String::new());
    let run = || wire::Invocation {
        id: "probe.go".to_string(),
        settings: json!({}),
    };
    let entry = |places: usize, chosen: usize| {
        let tab = wire::EntryTab {
            label: text(),
            run: run(),
            rows: Vec::new(),
        };
        wire::Content::Entry {
            label: text(),
            list: text(),
            value: text(),
            takes: wire::Takes::Words,
            rows: Vec::new(),
            tabs: Some(wire::EntryTabs {
                tabs: vec![tab; places],
                chosen,
            }),
            run: run(),
            key: "value".to_string(),
            wide: false,
            entered: None,
            focus: false,
        }
    };
    let rows = [
        (2, 1, false),
        (0, 0, false),
        (2, 2, true),
        (2, usize::MAX, true),
        (0, 1, true),
    ];
    for (places, chosen, refused) in rows {
        let ([shown, _], stop) = shown_twice(entry(places, chosen));
        let what = format!("{chosen} of {places}");
        assert_eq!(stop.is_some(), refused, "{what}: {stop:?}");
        assert_eq!(matches!(shown, Content::Entry { .. }), !refused, "{what}");
    }
}

/// a guest's field of several lines comes out as View's in a section and in a panel's
/// own window; on a tab of Settings and in a row, one of a long list too, it stops the guest.
#[test]
fn a_field_of_several_lines_stands_in_a_panel() {
    let lines = |focus| wire::Content::Lines {
        label: wire::Text::Plain("Remark".to_string()),
        value: "one\ntwo".to_string(),
        run: wire::Invocation {
            id: "probe.go".to_string(),
            settings: json!({ "note": 3 }),
        },
        key: "text".to_string(),
        focus,
    };
    let own = |focus| Content::Lines {
        label: Text::Plain("Remark".to_string()),
        value: "one\ntwo".to_string(),
        run: Invocation {
            id: "probe.go".to_string(),
            settings: json!({ "note": 3 }),
        },
        key: "text".to_string(),
        focus,
    };
    let asked = |guest: Box<dyn wire::Guest>| {
        let mut r = view();
        register(&mut r, Origin::Module, guest).expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        (r, session, window)
    };
    for focus in [true, false] {
        let content = lines(focus);
        let (r, session, window) = asked(Box::new(Placing { content, tab: true }));
        let panel = r.find_panel("probe.tree").expect("the panel");
        assert_eq!(panel.content(&PanelView::new(&session, window)), own(focus));
        let shown = session.window_content(window, "probe.tree");
        assert_eq!(shown.above, Some(own(focus)));
        assert_eq!(stopped(&r, "probe"), None);
        session.settings_content(SettingsTab::Module("probe.tab"), None);
        let reason = stopped(&r, "probe").expect("a tab of Settings stops it");
        assert!(reason.contains("out of a panel"), "{reason}");
    }

    let row = wire::Content::Row {
        items: vec![lines(false)],
        selected: false,
        dimmed: false,
        tooltip: None,
        run: None,
        context: None,
        tree: None,
        hover: None,
    };
    let content = wire::Content::List(vec![row.clone()]);
    let (r, session, window) = asked(Box::new(Placing {
        content,
        tab: false,
    }));
    let panel = r.find_panel("probe.tree").expect("the panel");
    panel.content(&PanelView::new(&session, window));
    let reason = stopped(&r, "probe").expect("a row stops it");
    assert!(reason.contains("out of a panel"), "{reason}");

    let list = wire::Content::Rows {
        id: "l".to_string(),
        count: 1,
        height: 24.0,
        show: None,
    };
    let (r, mut session, window) = asked(Box::new(Listing {
        place: wire::PanelPlace::Drawer(wire::Icon::default()),
        content: wire::Content::List(vec![list]),
        rows: vec![Some(row)],
    }));
    let near = ifpdf_view_commands::RowsNear {
        panel: "probe.tree".to_string(),
        id: "l".to_string(),
        ranges: std::iter::once(0..1).collect(),
    };
    session.set_rows_near(window, near);
    let panel = r.find_panel("probe.tree").expect("the panel");
    panel.content(&PanelView::new(&session, window));
    let reason = stopped(&r, "probe").expect("a row of a long list stops it");
    assert!(reason.contains("out of a panel"), "{reason}");
}

/// a guest's tree is View's, node for node, at
/// `TREE_DEPTH_MAX` levels and at `TREE_NODES_MAX` nodes; one level or one node more stops the
/// guest, its panel empty.
#[test]
fn a_hostile_tree_is_refused() {
    let wire_node = |children| wire::TreeNode {
        content: wire::Content::Label(wire::Text::Plain("n".to_string())),
        children,
    };
    let node = |children| ifpdf_view_commands::TreeNode {
        content: Content::Label(Text::Plain("n".to_string())),
        children,
    };
    let deep = |levels: usize| (0..levels).fold(Vec::new(), |under, _| vec![wire_node(under)]);
    let wide = |nodes: usize| vec![wire_node(Vec::new()); nodes];
    let shown = |tree: Vec<wire::TreeNode>| {
        let mut r = view();
        (register(&mut r, Origin::BuiltIn, Box::new(Treeing(tree)))).expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        let (_, panel) = (r.panels())
            .find(|(_, panel)| panel.spec().id == "probe.tree")
            .expect("the panel");
        let content = panel.content(&PanelView::new(&session, window));
        (content, stopped(&r, "probe"))
    };
    let max = wire::TREE_DEPTH_MAX;
    let deepest = (0..max).fold(Vec::new(), |under, _| vec![node(under)]);
    assert_eq!(shown(deep(max)), (Content::Tree(deepest), None));
    let (content, stop) = shown(deep(max + 1));
    assert_eq!(content, Content::List(Vec::new()));
    assert!(stop.is_some_and(|reason| reason.contains("levels")));
    let most = vec![node(Vec::new()); wire::TREE_NODES_MAX];
    assert_eq!(
        shown(wide(wire::TREE_NODES_MAX)),
        (Content::Tree(most), None)
    );
    let (content, stop) = shown(wide(wire::TREE_NODES_MAX + 1));
    assert_eq!(content, Content::List(Vec::new()));
    assert!(stop.is_some_and(|reason| reason.contains("nodes")));
}

/// A guest with one panel and in it `content`, whose list's rows are answered by `rows`.
struct Listing {
    place: wire::PanelPlace,
    content: wire::Content,
    rows: Vec<Option<wire::Content>>,
}

impl wire::Guest for Listing {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = Treeing(Vec::new()).declare();
        declaration.panels[0].place = self.place.clone();
        declaration.commands = vec![command("probe.go", None)];
        declaration.tools = vec![tool("probe.dot")];
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Panel { .. } | wire::Request::Options { .. } => {
                wire::Response::Content(Some(self.content.clone()))
            }
            wire::Request::Rows { .. } => wire::Response::Rows(self.rows.clone()),
            wire::Request::Window { .. } => wire::Response::Window(Box::new(
                wire::WindowContent::new(wire::Text::Plain("Own".to_string()))
                    .controls(self.content.clone()),
            )),
            _ => wire::Response::Done,
        })
    }
}

/// a long list stands once in a panel, a drawer's, as its content or an item of its
/// top list; its rows are rows, no more than asked, with nothing in them that stands in a panel
/// alone. Anything else stops the guest; a row not given is late, and that is no fault.
#[test]
fn rows_out_of_place_stop_the_guest() {
    let label = || wire::Content::Label(wire::Text::Plain("n".to_string()));
    let row_of = |item| wire::Content::Row {
        items: vec![item],
        selected: false,
        dimmed: false,
        tooltip: None,
        run: None,
        context: None,
        tree: None,
        hover: None,
    };
    let row = || Some(row_of(label()));
    let list = |id: &str| wire::Content::Rows {
        id: id.to_string(),
        count: 9,
        height: 24.0,
        show: None,
    };
    // The list `l` has places for the rows 2 to 5.
    let shown = |place, content, rows| {
        let mut r = view();
        let guest = Listing {
            place,
            content,
            rows,
        };
        register(&mut r, Origin::BuiltIn, Box::new(guest)).expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        let asked = 2..5;
        let near = ifpdf_view_commands::RowsNear {
            panel: "probe.tree".to_string(),
            id: "l".to_string(),
            ranges: vec![asked],
        };
        session.set_rows_near(window, near);
        let panel = r.find_panel("probe.tree").expect("the panel");
        let content = panel.content(&PanelView::new(&session, window));
        (content, stopped(&r, "probe"))
    };
    let drawer = || wire::PanelPlace::Drawer(wire::Icon::default());
    let top = |items| wire::Content::List(items);

    let own = Content::Row {
        items: vec![Content::Label(Text::Plain("n".to_string()))],
        selected: false,
        dimmed: false,
        tooltip: None,
        run: None,
        context: None,
        tree: Some(ifpdf_view_commands::TreeItem {
            level: 2,
            expanded: None,
            parent: Some(1),
        }),
        hover: None,
        stop: None,
    };
    // a button's reason and a row's parent come as given.
    let button = wire::Content::Button {
        label: wire::Text::Plain("n".to_string()),
        run: wire::Invocation {
            id: "probe.run".to_string(),
            settings: json!({}),
        },
        enabled: false,
        tip: Some(wire::Text::Plain("why".to_string())),
    };
    let mut child = row_of(label());
    if let wire::Content::Row { tree, .. } = &mut child {
        *tree = Some(wire::TreeItem {
            level: 2,
            expanded: None,
            parent: Some(1),
        });
    }
    let good = ifpdf_view_commands::PanelRows {
        keys: Vec::new(),
        moved: None,
        panel: "probe.tree".to_string(),
        id: "l".to_string(),
        count: 9,
        height: 24.0,
        apart: false,
        show: None,
        rows: vec![(2, Some(own)), (3, None), (4, None)],
    };
    // The second is late by its `None`, the third by an answer one short.
    assert_eq!(
        shown(
            drawer(),
            top(vec![label(), button, list("l")]),
            vec![Some(child), None]
        ),
        (
            Content::List(vec![
                Content::Label(Text::Plain("n".to_string())),
                Content::Button {
                    label: Text::Plain("n".to_string()),
                    run: Invocation::bare("probe.run"),
                    enabled: false,
                    tip: Some(Text::Plain("why".to_string())),
                },
                Content::Rows(good),
            ]),
            None
        )
    );

    let one = || top(vec![list("l")]);
    let picture = wire::Content::Navigator;
    for (what, place, content, rows, reason) in [
        (
            "a side section",
            wire::PanelPlace::Side,
            one(),
            vec![],
            "out of a drawer",
        ),
        ("too deep", drawer(), top(vec![one()]), vec![], "deeper"),
        (
            "a second",
            drawer(),
            top(vec![list("l"), list("m")]),
            vec![],
            "two long lists",
        ),
        ("too many rows", drawer(), one(), vec![row(); 4], "4 rows"),
        (
            "no row",
            drawer(),
            one(),
            vec![Some(label())],
            "that is none",
        ),
        (
            "a list in a row",
            drawer(),
            one(),
            vec![Some(row_of(list("m")))],
            "in a row",
        ),
        (
            "the Navigator in a row",
            drawer(),
            one(),
            vec![Some(row_of(picture))],
            "in a row",
        ),
    ] {
        let (content, stop) = shown(place, content, rows);
        assert_eq!(content, Content::List(Vec::new()), "{what}");
        assert!(
            stop.as_ref().is_some_and(|stop| stop.contains(reason)),
            "{what}: {stop:?}"
        );
    }
}

/// each kind of the three and the main button in each place it may stand in, and out of
/// it, where it stops the guest with the reason.
#[test]
fn a_kind_out_of_its_place_stops_the_guest() {
    use wire::{PanelPlace, kinds};
    #[derive(Clone, Copy, Debug)]
    enum In {
        Drawer,
        Source,
        Work,
        Structure,
        Section,
        OwnWindow,
        Bar,
        /// In a row of the long list of a drawer.
        Row,
        /// In a row of one whose rows are of two lines.
        TallRow,
    }
    let plain = |text: &str| wire::Text::Plain(text.to_string());
    let label = || wire::Content::Label(plain("n"));
    let rows = |id: &str| wire::Content::from(kinds::Rows::new(id, 9));
    let pinned = |head, body| -> wire::Content {
        kinds::Pinned {
            head,
            body,
            ..Default::default()
        }
        .into()
    };
    let list = wire::Content::List;
    let go = || wire::Invocation::new("probe.go", json!({}));
    let main = || wire::Content::from(kinds::MainButton::new(plain("Go"), go()));
    let button = || wire::Content::Button {
        label: plain("b"),
        run: go(),
        enabled: true,
        tip: None,
    };
    let line = |one, other| wire::Content::Line(Box::new(one), Box::new(other));
    let two = || wire::Content::from(kinds::TwoLines::new(plain("n")));
    let controls = || -> wire::Content {
        let number = kinds::Number::new(plain("n"), kinds::Typed::Number(4.0), "n", go());
        kinds::Controls {
            controls: vec![kinds::Control::Number(number)],
        }
        .into()
    };
    let picture = || wire::Content::Picture {
        id: "p".to_string(),
        image: None,
        ratio: 1.0,
        name: plain("p"),
    };
    let group = |content| wire::Content::Group {
        title: plain("g"),
        folded: true,
        run: go(),
        side: None,
        content: Box::new(content),
    };
    let good = || pinned(vec![label()], vec![rows("l")]);
    let row_of = |item| -> wire::Content {
        kinds::Row {
            items: vec![item],
            ..Default::default()
        }
        .into()
    };

    let cases: Vec<(&str, In, wire::Content, Option<&str>)> = vec![
        ("pinned", In::Drawer, good(), None),
        ("pinned", In::Source, good(), None),
        ("pinned", In::Work, good(), None),
        (
            "pinned, of words",
            In::Drawer,
            pinned(vec![], vec![label()]),
            None,
        ),
        ("pinned", In::Structure, good(), Some("a head and a foot")),
        ("pinned", In::Section, good(), Some("a head and a foot")),
        ("pinned", In::OwnWindow, good(), Some("a head and a foot")),
        ("pinned", In::Bar, good(), Some("a head and a foot")),
        (
            "pinned in a list",
            In::Drawer,
            list(vec![good()]),
            Some("a head and a foot"),
        ),
        ("pinned", In::Row, row_of(good()), Some("a head and a foot")),
        (
            "a list in a head",
            In::Drawer,
            pinned(vec![rows("l")], vec![]),
            Some("in the head"),
        ),
        (
            "two lists",
            In::Drawer,
            pinned(vec![], vec![rows("l"), rows("m")]),
            Some("two long lists"),
        ),
        ("main", In::Section, main(), None),
        ("main", In::OwnWindow, main(), None),
        (
            "main in a foot",
            In::Drawer,
            kinds::Pinned {
                foot: vec![main()],
                ..Default::default()
            }
            .into(),
            None,
        ),
        (
            "main in a group",
            In::Section,
            list(vec![group(list(vec![label(), main()]))]),
            None,
        ),
        (
            "two main, one in a closed group",
            In::Section,
            list(vec![main(), group(main())]),
            Some("two main buttons"),
        ),
        (
            "two main, in a head and a list",
            In::Drawer,
            pinned(vec![main()], vec![main()]),
            Some("two main buttons"),
        ),
        (
            "main in a row",
            In::Section,
            row_of(main()),
            Some("a main button"),
        ),
        ("main", In::Row, row_of(main()), Some("a main button")),
        (
            "main in a line",
            In::Section,
            line(label(), main()),
            Some("a main button"),
        ),
        ("main, button", In::Section, line(main(), button()), None),
        ("button, main", In::OwnWindow, line(button(), main()), None),
        (
            "main and a button in a group",
            In::Section,
            list(vec![group(list(vec![label(), line(button(), main())]))]),
            None,
        ),
        (
            "main and a button in a foot",
            In::Drawer,
            kinds::Pinned {
                foot: vec![line(main(), button())],
                ..Default::default()
            }
            .into(),
            None,
        ),
        (
            "main and a button in a row",
            In::Section,
            row_of(line(button(), main())),
            Some("a main button"),
        ),
        (
            "main, button",
            In::Bar,
            line(main(), button()),
            Some("a main button"),
        ),
        (
            "two main in a line",
            In::Section,
            line(main(), main()),
            Some("a main button"),
        ),
        (
            "two main, one beside a button",
            In::Section,
            list(vec![line(button(), main()), main()]),
            Some("two main buttons"),
        ),
        ("main", In::Bar, main(), Some("a main button")),
        ("two lines", In::Section, row_of(two()), None),
        (
            "two lines alone",
            In::Section,
            two(),
            Some("no item of a row"),
        ),
        (
            "two lines twice",
            In::Section,
            kinds::Row {
                items: vec![two(), two()],
                ..Default::default()
            }
            .into(),
            Some("two names"),
        ),
        ("two lines", In::Row, row_of(two()), Some("RowLines::Two")),
        ("two lines", In::TallRow, row_of(two()), None),
        ("a picture", In::Row, row_of(picture()), None),
        (
            "a picture in a line",
            In::Row,
            row_of(wire::Content::Line(Box::new(label()), Box::new(picture()))),
            Some("a picture out of a panel"),
        ),
        (
            "a picture",
            In::Section,
            row_of(picture()),
            Some("of no long list"),
        ),
        ("controls", In::Drawer, controls(), None),
        ("controls", In::OwnWindow, controls(), None),
        ("controls in a row", In::Section, row_of(controls()), None),
        (
            "controls in a group",
            In::Section,
            list(vec![group(controls())]),
            None,
        ),
        (
            "controls",
            In::Row,
            row_of(controls()),
            Some("side by side"),
        ),
        ("controls", In::Bar, controls(), Some("side by side")),
        (
            "controls in a bar's row",
            In::Bar,
            row_of(controls()),
            Some("side by side"),
        ),
        (
            "no controls",
            In::Section,
            kinds::Controls::default().into(),
            Some("no control"),
        ),
    ];
    for (what, at, content, reason) in cases {
        let face = || wire::PanelFace::new("M4 4h16v16H4z");
        let place = match at {
            In::Drawer | In::Row | In::TallRow | In::Bar => PanelPlace::Drawer(face().icon),
            In::Source => PanelPlace::Source(face()),
            In::Work => PanelPlace::Work(face()),
            In::Structure => PanelPlace::Structure,
            In::Section | In::OwnWindow => PanelPlace::Side,
        };
        let (content, given) = match at {
            In::Row => (rows("l"), vec![Some(content)]),
            In::TallRow => {
                let mut rows = kinds::Rows::new("l", 9);
                rows.lines = kinds::RowLines::Two;
                (rows.into(), vec![Some(content)])
            }
            _ => (content, vec![]),
        };
        let mut r = view();
        let guest = Listing {
            place,
            content,
            rows: given,
        };
        register(&mut r, Origin::BuiltIn, Box::new(guest)).expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        let asked = 2..5;
        let near = ifpdf_view_commands::RowsNear {
            panel: "probe.tree".to_string(),
            id: "l".to_string(),
            ranges: vec![asked],
        };
        session.set_rows_near(window, near);
        match at {
            In::Bar => {
                let tool = r.make_tool("probe.dot").expect("the tool is made");
                tool.options(&ToolView::new(&session, window));
            }
            In::OwnWindow => {
                session.window_content(window, "probe.tree");
            }
            _ => {
                let panel = r.find_panel("probe.tree").expect("the panel");
                panel.content(&PanelView::new(&session, window));
            }
        }
        let stop = stopped(&r, "probe");
        match reason {
            None => assert_eq!(stop, None, "{what}, {at:?}"),
            Some(reason) => assert!(
                stop.as_ref().is_some_and(|stop| stop.contains(reason)),
                "{what}, {at:?}: {stop:?}"
            ),
        }
    }
}

/// A panel of each place, its content the long list of [`Listing`].
struct Roles;

impl Roles {
    fn panels() -> [(&'static str, wire::PanelPlace); 5] {
        let face = || wire::PanelFace::new("M4 4h16v16H4z");
        [
            ("probe.side", wire::PanelPlace::Side),
            ("probe.drawer", wire::PanelPlace::Drawer(face().icon)),
            ("probe.source", wire::PanelPlace::Source(face())),
            ("probe.detail", wire::PanelPlace::Detail(face())),
            ("probe.work", wire::PanelPlace::Work(face())),
        ]
    }
}

impl wire::Guest for Roles {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = Treeing(Vec::new()).declare();
        for table in &mut declaration.texts {
            for (id, _) in Roles::panels() {
                table.ftl += &format!("panel-{} = Panel\n", id.replace('.', "-"));
            }
        }
        declaration.panels = (Roles::panels().into_iter())
            .map(|(id, place)| wire::PanelDecl::new(id, place))
            .collect();
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(match request {
            wire::Request::Panel { .. } => {
                wire::Response::Content(Some(wire::kinds::Rows::new("l", 9).into()))
            }
            _ => wire::Response::Done,
        })
    }
}

/// A panel's role stands where the older place of its kind does: a source and a work as a drawer with
/// its icon, a detail as a side section; and a long list shows in the first two and stops the extension
/// in the third.
#[test]
fn a_role_stands_where_the_older_place_does() {
    let asked = |id: &str| {
        let mut r = view();
        register(&mut r, Origin::BuiltIn, Box::new(Roles)).expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        let panel = r.find_panel(id).expect("the panel");
        let content = panel.content(&PanelView::new(&session, window));
        let list = matches!(content, Content::Rows(_));
        (panel.spec().place, list, stopped(&r, "probe").is_some())
    };
    let [side, drawer] = ["probe.side", "probe.drawer"].map(asked);
    assert_eq!((drawer.1, drawer.2), (true, false), "a list in a drawer");
    assert_eq!((side.1, side.2), (false, true), "a list in a section");
    assert_ne!(side.0, drawer.0);
    assert_eq!(asked("probe.source"), drawer);
    assert_eq!(asked("probe.work"), drawer);
    assert_eq!(asked("probe.detail"), side);
}

/// A guest with a drawer and in it the long list `l` of a row for each of `keys`: what its answers say,
/// and every request for its rows, in order.
struct Keyed {
    keys: Vec<u64>,
    asked: Arc<Mutex<Vec<String>>>,
    /// Its answer to `Rows`, else the rows by its keys.
    rows: Option<wire::Response>,
    /// Its answer to `RowsAt`, else by its keys; none in it: a failure.
    at: Option<Option<wire::Response>>,
}

/// A row that says its key.
fn row_of_key(key: u64) -> wire::Content {
    wire::Content::Row {
        items: vec![wire::Content::Label(wire::Text::Plain(key.to_string()))],
        selected: false,
        dimmed: false,
        tooltip: None,
        run: None,
        context: None,
        tree: None,
        hover: None,
    }
}

impl wire::Guest for Keyed {
    fn declare(&self) -> wire::Declaration {
        let mut declaration = Treeing(Vec::new()).declare();
        declaration.panels[0].place = wire::PanelPlace::Drawer(wire::Icon::default());
        declaration
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let mut asked = self.asked.lock().unwrap();
        Ok(match request {
            wire::Request::Panel { .. } => wire::Response::Content(Some(wire::Content::Rows {
                id: "l".to_string(),
                count: self.keys.len() as u32,
                height: 24.0,
                show: None,
            })),
            wire::Request::Rows { from, to, .. } => {
                asked.push(format!("{from}..{to}"));
                let keys = &self.keys[from as usize..to as usize];
                let row = |key: &u64| wire::KeyedRow {
                    key: *key,
                    row: Some(row_of_key(*key)),
                };
                let keyed = || wire::Response::KeyedRows(keys.iter().map(row).collect());
                self.rows.clone().unwrap_or_else(keyed)
            }
            wire::Request::RowsAt { keys, .. } => {
                asked.push("at".to_string());
                let at = |key| self.keys.iter().position(|own| own == key);
                let at = |key| at(key).map(|at| at as u32);
                match &self.at {
                    Some(answer) => (answer.clone()).ok_or_else(|| wire::Failure::new("no"))?,
                    None => wire::Response::RowsAt(keys.iter().map(at).collect()),
                }
            }
            _ => wire::Response::Done,
        })
    }
}

/// What the list `l` of `guest` shows in a window that held `keys` at `ranges`, its row `read` being
/// read and `focused` with the focus; none of a guest that was stopped, for the reason.
fn followed(
    guest: Keyed,
    keys: &[u64],
    ranges: &[std::ops::Range<u32>],
    (read, focused): (Option<u32>, Option<u32>),
    near: &[std::ops::Range<u32>],
) -> Result<ifpdf_view_commands::PanelRows, String> {
    let mut r = view();
    register(&mut r, Origin::BuiltIn, Box::new(guest)).expect("the guest registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    let window = session.open_window();
    let (panel, id) = ("probe.tree".to_string(), "l".to_string());
    let near = ifpdf_view_commands::RowsNear {
        panel: panel.clone(),
        id: id.clone(),
        ranges: near.to_vec(),
    };
    session.set_rows_near(window, near);
    let places = ranges.iter().cloned().flatten();
    let held = ifpdf_view_commands::RowsHeld {
        panel,
        id,
        ranges: ranges.to_vec(),
        keys: places.map(|at| (at, keys[at as usize])).collect(),
        read,
        focused,
    };
    session.set_rows_held(window, Some(held));
    let panel = r.find_panel("probe.tree").expect("the panel");
    let content = panel.content(&PanelView::new(&session, window));
    match content {
        Content::Rows(list) => Ok(list),
        _ => Err(stopped(&r, "probe").expect("it was stopped")),
    }
}

/// the rows a list held are found again by their keys, the one being read or the nearest
/// left keeps its place, and the rows are asked where they moved to: no more requests than that takes.
#[test]
#[allow(clippy::single_range_in_vec_init)] // Each is a list of ranges.
fn the_rows_of_a_long_list_are_found_by_their_keys() {
    let was: Vec<u64> = (0..60).collect();
    let without = |gone: std::ops::Range<u64>| -> Vec<u64> {
        let stays = was.iter().filter(|key| !gone.contains(key));
        stays.copied().collect()
    };
    let more = |rows: u64, keys: &[u64]| -> Vec<u64> {
        (1000..1000 + rows).chain(keys.iter().copied()).collect()
    };
    let middle: Vec<u64> = [&was[..26], &[1000, 1001, 1002], &was[26..]].concat();
    let turned: Vec<u64> = [&was[30..], &was[..30]].concat();
    let mut equal = was.clone();
    equal[24] = 23;
    let view = [20..30];
    let both = [4..7, 20..30];
    let read = (Some(22), None);
    let far = (Some(22), Some(5));
    let at = |answer: Option<wire::Response>| (None, Some(answer));
    let indexes = |index: u32| wire::Response::RowsAt(vec![Some(index); 10]);
    let plain = was[20..30].iter().map(|key| Some(row_of_key(*key)));
    let plain = (Some(wire::Response::Rows(plain.collect())), None);

    // What is held, how it stands now, what the guest answers; the requests; the rows given, and what
    // moved: the kept row. No keys told: as a list without them.
    type Ranges<'a> = &'a [std::ops::Range<u32>];
    type Kept = Option<(u32, u32)>;
    let own = (None, None);
    #[allow(clippy::type_complexity)]
    let cases: Vec<(
        &str,
        (&[u64], Ranges<'_>, (Option<u32>, Option<u32>)),
        Vec<u64>,
        (Option<wire::Response>, Option<Option<wire::Response>>),
        (&[&str], Ranges<'_>),
        (bool, Option<Kept>),
    )> = vec![
        (
            "nothing moved",
            (&was, &view, read),
            was.clone(),
            own.clone(),
            (&["20..30"], &[20..30]),
            (true, None),
        ),
        (
            "rows above",
            (&was, &view, read),
            more(40, &was),
            own.clone(),
            (&["20..30", "at", "60..70"], &[60..70]),
            (true, Some(Some((22, 62)))),
        ),
        (
            "rows in the middle",
            (&was, &view, read),
            middle,
            own.clone(),
            (&["20..30", "at"], &[20..30]),
            (true, Some(Some((22, 22)))),
        ),
        (
            "two groups that changed places",
            (&was, &view, read),
            turned,
            own.clone(),
            (&["20..30", "at", "50..60"], &[50..60]),
            (true, Some(Some((22, 52)))),
        ),
        (
            "the row gone, one after it",
            (&was, &view, read),
            without(22..23),
            own.clone(),
            (&["20..30", "at", "19..29"], &[19..29]),
            (true, Some(Some((23, 22)))),
        ),
        (
            "gone with all after it, the places past the end",
            (&was, &view, read),
            without(22..60),
            own.clone(),
            (&["20..22", "at"], &[20..22]),
            (true, Some(Some((21, 21)))),
        ),
        (
            "every place past the end",
            (&was, &view, read),
            was[20..40].to_vec(),
            own.clone(),
            (&["at", "0..10"], &[0..10]),
            (true, Some(Some((22, 2)))),
        ),
        (
            "all in view gone, the focused row far off there",
            (&was, &both, far),
            more(3, &without(20..30)),
            own.clone(),
            (&["4..7", "20..30", "at", "7..10"], &[7..10, 20..30]),
            (true, Some(None)),
        ),
        (
            "the focused row far off gone",
            (&was, &both, far),
            without(5..6),
            own.clone(),
            (&["4..7", "20..30", "at", "19..29"], &[19..29]),
            (true, Some(Some((22, 21)))),
        ),
        (
            "equal keys",
            (&was, &view, read),
            equal,
            own.clone(),
            (&["20..30"], &[20..30]),
            (false, None),
        ),
        (
            "equal indexes",
            (&was, &view, read),
            more(40, &was),
            at(Some(indexes(3))),
            (&["20..30", "at"], &[20..30]),
            (false, None),
        ),
        (
            "a failure",
            (&was, &view, read),
            more(40, &was),
            at(None),
            (&["20..30", "at"], &[20..30]),
            (false, None),
        ),
        (
            "rows without keys",
            (&was, &view, read),
            was.clone(),
            plain,
            (&["20..30"], &[20..30]),
            (false, None),
        ),
    ];
    let run = |what: &str,
               (held, ranges, looks): (&[u64], Ranges<'_>, (Option<u32>, Option<u32>)),
               now: Vec<u64>,
               (rows, at): (Option<wire::Response>, Option<Option<wire::Response>>),
               near: Ranges<'_>,
               (requests, given): (&[&str], Ranges<'_>),
               (keyed, moved): (bool, Option<Kept>)| {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let guest = Keyed {
            keys: now.clone(),
            asked: Arc::clone(&asked),
            rows,
            at,
        };
        let list = followed(guest, held, ranges, looks, near).expect(what);
        assert_eq!(*asked.lock().unwrap(), requests, "{what}");
        let given: Vec<u32> = given.iter().cloned().flatten().collect();
        let key = |at: &u32| (*at, now[*at as usize]);
        let row = |at: &u32| {
            let label = Content::Label(Text::Plain(now[*at as usize].to_string()));
            (*at, label)
        };
        let shown = list.rows.iter().map(|(at, row)| match row {
            Some(Content::Row { items, .. }) => (*at, items[0].clone()),
            other => panic!("{what}: {other:?}"),
        });
        let expected: Vec<_> = given.iter().map(row).collect();
        assert_eq!(shown.collect::<Vec<_>>(), expected, "{what}");
        let keys: Vec<_> = given.iter().filter(|_| keyed).map(key).collect();
        assert_eq!(list.keys, keys, "{what}");
        let places = ranges.iter().cloned().flatten();
        let to = |at: u32| now.iter().position(|key| *key == held[at as usize]);
        let rows = places.map(|at| (at, to(at).map(|to| to as u32))).collect();
        let moved = moved.map(|kept| ifpdf_view_commands::RowsMoved { rows, kept });
        assert_eq!(list.moved, moved, "{what}");
    };
    for (what, held, now, answers, asks, moves) in cases {
        run(what, held, now, answers, held.1, asks, moves);
    }
    // The places are at the new indexes, and the list has not told them yet.
    let held = more(40, &was);
    run(
        "rows added again",
        (&held, &[60..70], (Some(62), None)),
        [&[2000, 2001][..], &held].concat(),
        own,
        &view,
        (&["60..70", "at", "62..72"], &[62..72]),
        (true, Some(Some((62, 64)))),
    );

    // what stops it.
    let row = |row| wire::KeyedRow { key: 1, row };
    let none = wire::Content::Label(wire::Text::Plain("n".to_string()));
    for (what, rows, at, reason) in [
        (
            "too many",
            Some(wire::Response::KeyedRows(vec![row(None); 11])),
            None,
            "11 rows",
        ),
        (
            "no row",
            Some(wire::Response::KeyedRows(vec![row(Some(none))])),
            None,
            "that is none",
        ),
        (
            "too many indexes",
            None,
            Some(Some(wire::Response::RowsAt(vec![None; 11]))),
            "11 indexes",
        ),
        (
            "another answer",
            None,
            Some(Some(wire::Response::Done)),
            "`rows_at`",
        ),
    ] {
        let guest = Keyed {
            keys: more(40, &was),
            asked: Arc::default(),
            rows,
            at,
        };
        let stop = followed(guest, &was, &view, read, &view).expect_err(what);
        assert!(stop.contains(reason), "{what}: {stop}");
    }
}

/// the buttons under an open row take a turn that is one of its count and a place
/// of finite sides, in a panel; anything else stops the guest. Defect: "0 of 3" on the screen.
#[test]
fn a_place_that_is_none_stops_the_guest() {
    let run = || wire::Invocation {
        id: "probe.run".to_string(),
        settings: json!({}),
    };
    let places = |turn: Option<(u32, u32)>, top: f64| wire::Content::Places {
        depth: 1,
        turn: turn.map(|(at, count)| wire::Turn {
            at,
            count,
            previous: run(),
            next: run(),
        }),
        page: 1,
        rect: [10.0, 20.0, 30.0, top],
        right: Vec::new(),
        copy: Some(run()),
    };
    let place = json!({ "page": 1, "left": 10.0, "bottom": 20.0, "right": 30.0, "top": 40.0 });
    for (content, stops) in [
        (places(None, 40.0), false),
        (places(Some((1, 3)), 40.0), false),
        (places(Some((3, 3)), 40.0), false),
        (places(Some((0, 3)), 40.0), true),
        (places(Some((4, 3)), 40.0), true),
        (places(Some((0, 0)), 40.0), true),
        (places(None, f64::NAN), true),
        (places(None, f64::INFINITY), true),
    ] {
        let mut r = view();
        let what = format!("{content:?}");
        let guest = Listing {
            place: wire::PanelPlace::Side,
            content,
            rows: Vec::new(),
        };
        register(&mut r, Origin::BuiltIn, Box::new(guest)).expect("the guest registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session).expect("the points hold");
        let window = session.open_window();
        let panel = r.find_panel("probe.tree").expect("the panel");
        let shown = panel.content(&PanelView::new(&session, window));
        assert_eq!(stopped(&r, "probe").is_some(), stops, "{what}");
        let own = match &shown {
            Content::Own(own) => ViewKind::of(own),
            _ => None,
        };
        match own {
            Some(ViewKind::Places { zoom, near, .. }) => {
                assert_eq!(
                    (zoom.id.as_str(), &zoom.settings),
                    ("view.zoom.place", &place)
                );
                assert!(!near && !stops, "{what}");
            }
            _ => assert!(stops && shown == Content::List(Vec::new()), "{what}"),
        }
    }
}

/// `Whole` gives the lists View's command
/// `view.info.whole` shows whole in the window, each list by its own name; none for a window that
/// does not exist.
#[test]
fn the_whole_lists_are_the_windows() {
    let mut asked = Asked::new("whole", Origin::Outside);
    let window = asked.window.0;
    let whole = |asked: &mut Asked, window: u64| match asked.ask(wire::Query::Whole { window }) {
        Ok(wire::Answer::Whole(whole)) => whole,
        other => panic!("the lists shown whole: {other:?}"),
    };
    let mut expected = wire::Whole::default();
    assert_eq!(whole(&mut asked, window), expected, "all capped at first");
    for list in ["profiles", "fonts", "intents", "spaces"] {
        let settings = json!({ "list": list, "whole": true });
        asked.run("view.info.whole", settings).expect("it runs");
        match list {
            "intents" => expected.intents = true,
            "spaces" => expected.spaces = true,
            "profiles" => expected.profiles = true,
            _ => expected.fonts = true,
        }
        assert_eq!(whole(&mut asked, window), expected, "{list}");
    }
    let none = whole(&mut asked, window + 99);
    assert_eq!(none, wire::Whole::default());
}
