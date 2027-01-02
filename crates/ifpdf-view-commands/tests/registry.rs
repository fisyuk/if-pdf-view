//! The registry, the texts and the jobs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use ifpdf_view_commands::base::BASE;
use ifpdf_view_commands::jobs::{Job, JobError, Jobs};
use ifpdf_view_commands::{
    Chord, Command, CommandId, Content, ENGLISH_TEXTS, ERROR_CODES, Error, Extension, GuestMaker,
    HAND, Icon, Key, Language, MINIMIZE, MIRROR, Mods, NoOutput, NoSettings, Offer, Panel,
    PanelContext, PanelSpec, PanelView, Platform, PointerEvent, PointerShape, RUSSIAN_TEXTS,
    Registrar, Registry, Reply, RunContext, Session, Spec, TextKey, Texts, Tool, ToolContext,
    ToolSpec, ViewExtension, standard_shortcuts,
};
use ifpdf_view_extension as wire;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A command that does nothing, with the spec it is given.
struct Plain(Spec);

impl Command for Plain {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.0.clone()
    }

    fn run(&self, _cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        Ok(NoOutput {})
    }
}

fn plain(id: &'static str) -> Plain {
    Plain(Spec::new(CommandId::new(id)))
}

/// A command whose output is a number, not an object.
struct Counting;

impl Command for Counting {
    type Settings = NoSettings;
    type Output = u32;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new("test.count"))
    }

    fn run(&self, _cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<u32, Error> {
        Ok(1)
    }
}

/// An extension of one command and one table, by name.
struct Bringing {
    name: &'static str,
    command: Option<&'static str>,
    ftl: Option<&'static str>,
}

impl Extension for Bringing {
    fn name(&self) -> &'static str {
        self.name
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        if let Some(id) = self.command {
            r.command(plain(id))?;
        }
        if let Some(ftl) = self.ftl {
            r.texts(Language::ENGLISH, ftl)?;
        }
        Ok(())
    }
}

/// A section shown with a tool: its id and the tool's.
struct Contextual(&'static str, &'static str);

impl Panel for Contextual {
    fn spec(&self) -> PanelSpec {
        PanelSpec::side(self.0).when(PanelContext::Tool(self.1))
    }

    fn content(&self, _cx: &PanelView<'_>) -> Content {
        Content::List(Vec::new())
    }
}

/// A tool that takes nothing: its id and chord.
struct Idle(&'static str, Option<Chord>);

impl Tool for Idle {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            id: self.0,
            chord: self.1,
            icon: Icon("M4 4H20V20H4Z"),
            toolbar: None,
            shape: PointerShape::default(),
        }
    }

    fn pointer(&mut self, _cx: &mut ToolContext<'_>, _e: &PointerEvent) -> Reply {
        Reply::Ignored
    }
}

/// An extension of a section shown with a tool, a tool and a command `test.hide`, each if set.
struct Pointing {
    name: &'static str,
    panel: Option<(&'static str, &'static str)>,
    tool: Option<(&'static str, Option<Chord>)>,
    command: Option<Chord>,
}

impl Pointing {
    fn new(name: &'static str) -> Pointing {
        Pointing {
            name,
            panel: None,
            tool: None,
            command: None,
        }
    }
}

impl Extension for Pointing {
    fn name(&self) -> &'static str {
        self.name
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        if let Some((id, tool)) = self.panel {
            r.panel(Box::new(Contextual(id, tool)))?;
        }
        if let Some((id, chord)) = self.tool {
            r.tool(Box::new(move || Box::new(Idle(id, chord))))?;
        }
        if let Some(chord) = self.command {
            r.command(Plain(Spec::new(CommandId::new("test.hide")).chord(chord)))?;
        }
        Ok(())
    }
}

fn args(error: &Error) -> Vec<(&'static str, &str)> {
    error.args.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

/// the registry and the registrar refuse what would shadow View or cannot be carried,
/// naming both sides.
#[test]
fn registration_refusals_name_both_sides() {
    let mut r = Registrar::new();
    let first = Bringing {
        name: "first",
        command: Some("test.open"),
        ftl: Some("test-label = One\n"),
    };
    r.add(&first).expect("the first extension registers");

    let again = Bringing {
        name: "second",
        command: Some("test.open"),
        ftl: None,
    };
    let error = r.add(&again).expect_err("a taken id is refused");
    assert_eq!(error.code, "command.taken");
    assert_eq!(
        args(&error),
        [
            ("id", "test.open"),
            ("first", "first"),
            ("second", "second")
        ]
    );

    let texts = Bringing {
        name: "third",
        command: None,
        ftl: Some("other = Two\ntest-label = Three\n"),
    };
    let error = r.add(&texts).expect_err("a taken text id is refused");
    assert_eq!(error.code, "text.taken");
    assert_eq!(
        args(&error),
        [
            ("id", "test-label"),
            ("language", "en"),
            ("first", "first"),
            ("second", "third")
        ]
    );

    let mut registry = Registry::new();
    let zoom = Chord::new(Mods::PRIMARY, Key::Equal);
    registry
        .add(Plain(Spec::new(CommandId::new("view.zoom.in")).chord(zoom)))
        .expect("the first chord registers");
    let error = registry
        .add(Plain(Spec::new(CommandId::new("view.bigger")).chord(zoom)))
        .expect_err("a taken chord is refused");
    assert_eq!(error.code, "command.chord");
    assert_eq!(
        args(&error),
        [
            ("chord", "Primary+Equal"),
            ("id", "view.bigger"),
            ("taken", "view.zoom.in")
        ]
    );

    // a further chord is bound with its settings and taken as the first one is.
    let more = Chord::new(Mods::NONE, Key::Digit3);
    let place = json!({ "place": 3 });
    registry
        .add(Plain(
            Spec::new(CommandId::new("view.more")).also(more, place.clone()),
        ))
        .expect("a further chord registers");
    let mut own = Registrar::new();
    own.command(Plain(
        Spec::new(CommandId::new("view.more")).also(more, place.clone()),
    ))
    .expect("a further chord registers");
    let keys = standard_shortcuts(&own, &Offer::default(), Platform::current());
    let run = keys.run_of(more).expect("the further chord is bound");
    assert_eq!((run.id.as_str(), &run.settings), ("view.more", &place));
    let further = Spec::new(CommandId::new("view.further"));
    for (spec, taken) in [
        (further.clone().also(zoom, json!({})), "view.zoom.in"),
        (further.clone().chord(more), "view.more"),
    ] {
        let error = registry.add(Plain(spec)).expect_err("a taken chord");
        assert_eq!(error.code, "command.chord");
        assert_eq!(error.get("taken"), Some(taken));
    }
    let mut r = Registrar::new();
    r.add(&Pointing {
        tool: Some(("test.lens", Some(more))),
        ..Pointing::new("lens")
    })
    .expect("the tool registers");
    for (chord, code) in [
        (more, "command.chord"),
        (Chord::new(Mods::NONE, Key::F10), "command.reserved"),
    ] {
        let error = r
            .command(Plain(further.clone().also(chord, json!({}))))
            .expect_err("a further chord is a tool's or the system's");
        assert_eq!(error.code, code);
    }

    for id in ["View.zoom", "zoom", "view.zoom-fit"] {
        let error = registry.add(plain(id)).expect_err("a bad id is refused");
        assert_eq!(error.code, "command.id");
        assert_eq!(args(&error), [("id", id), ("source", "application")]);
    }

    let error = registry
        .add(Counting)
        .expect_err("an output that is not an object is refused");
    assert_eq!(error.code, "command.schema");
    assert_eq!(
        args(&error),
        [
            ("id", "test.count"),
            ("which", "output"),
            ("type", "integer")
        ]
    );

    // A panel's context is checked once every extension has registered.
    let mut r = Registrar::new();
    r.add(&Pointing {
        panel: Some(("test.early", "test.late")),
        ..Pointing::new("early")
    })
    .expect("a context naming a later extension's tool registers");
    r.add(&Pointing {
        tool: Some(("test.late", None)),
        ..Pointing::new("late")
    })
    .expect("the tool registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session)
        .expect("a context of a tool registered later holds");
    let mut r = Registrar::new();
    r.add(&Pointing {
        panel: Some(("test.lone", "test.nobody")),
        ..Pointing::new("lone")
    })
    .expect("the panel registers");
    let error = r
        .give_points(&mut session)
        .expect_err("a context nobody registers is refused");
    assert_eq!(error.code, "panel.context");
    assert_eq!(
        args(&error),
        [
            ("panel", "test.lone"),
            ("context", "test.nobody"),
            ("source", "lone")
        ]
    );

    // A chord the systems' menus own is refused for a command and a tool.
    let hide = Chord::new(Mods::PRIMARY, Key::H);
    let menu = Chord::new(Mods::NONE, Key::F10);
    for (chord, tool) in [(hide, false), (hide, true), (menu, false)] {
        let extension = Pointing {
            tool: tool.then_some(("test.hider", Some(chord))),
            command: (!tool).then_some(chord),
            ..Pointing::new("keys")
        };
        let error = Registrar::new()
            .add(&extension)
            .expect_err("a reserved chord is refused");
        assert_eq!(error.code, "command.reserved");
        let id = if tool { "test.hider" } else { "test.hide" };
        let chord = chord.to_string();
        assert_eq!(args(&error), [("chord", chord.as_str()), ("id", id)]);
    }
}

/// A guest of a tool `<id>.tool` and a section `<id>.shelf` shown with the tool `context`.
struct Shelved {
    id: &'static str,
    context: &'static str,
}

impl Shelved {
    fn maker(id: &'static str, context: &'static str) -> GuestMaker {
        Arc::new(move || Box::new(Shelved { id, context }))
    }
}

impl wire::Guest for Shelved {
    fn declare(&self) -> wire::Declaration {
        let id = self.id;
        wire::Declaration {
            about: wire::About {
                id: id.to_string(),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: format!("panel-{id}-shelf = Shelf\ntool-{id}-tool = Tool\n"),
            }],
            tools: vec![wire::ToolDecl {
                id: format!("{id}.tool"),
                ..Default::default()
            }],
            panels: vec![wire::PanelDecl {
                id: format!("{id}.shelf"),
                place: wire::PanelPlace::Side,
                contexts: vec![wire::PanelContext::Tool(self.context.to_string())],
                full_mode: false,
                title: format!("panel-{id}-shelf"),
                window: None,
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        _request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        Ok(wire::Response::Done)
    }
}

/// an outside guest whose section names a tool nobody registered is refused whole, and
/// the start goes on with the next one; a module's own such mistake still stops the start.
#[test]
fn an_outside_guest_of_an_unknown_context_does_not_stop_the_start() {
    let view = || {
        let mut r = Registrar::new();
        r.add(&ViewExtension).expect("View registers");
        r
    };
    let refused = [
        ("panel", "acme.shelf"),
        ("context", "view.nobody"),
        ("source", "acme"),
    ];
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));

    let mut r = view();
    let load = |r: &mut Registrar, id, context| {
        let make = Shelved::maker(id, context);
        r.guest_loaded(make(), make, [1; 32])
    };
    let error = load(&mut r, "acme", "view.nobody").expect_err("no such tool");
    assert_eq!(error.code, "panel.context");
    assert_eq!(args(&error), refused);
    load(&mut r, "hand", HAND).expect("a tool of View");
    load(&mut r, "own", "own.tool").expect("its own tool");
    r.give_points(&mut session).expect("the start goes on");
    assert!(!r.extensions().contains(&"acme"));
    assert!(r.guests().iter().all(|guest| guest.id() != "acme"));
    assert!(r.tools().all(|(source, _)| source != "acme"));
    let shelves: Vec<_> = (r.panels().map(|(_, panel)| panel.spec().id))
        .filter(|id| id.ends_with(".shelf"))
        .collect();
    assert_eq!(shelves, ["hand.shelf", "own.shelf"]);
    let tool = TextKey::tool_title("acme.tool");
    assert!(!r.text_tables().has(&Language::ENGLISH, &tool));

    let mut r = view();
    (r.guest_module(Shelved::maker("acme", "view.nobody"))).expect("the module registers");
    let error = (r.give_points(&mut session)).expect_err("a module's mistake is loud");
    assert_eq!(error.code, "panel.context");
    assert_eq!(args(&error), refused);
}

/// Settings without `deny_unknown_fields`: only the schema stops a misspelled key.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
struct ZoomSettings {
    percent: u32,
}

#[derive(Serialize, JsonSchema)]
struct ZoomOutput {
    percent: u32,
}

struct Zoom;

impl Command for Zoom {
    type Settings = ZoomSettings;
    type Output = ZoomOutput;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new("view.zoom"))
    }

    fn run(&self, _cx: &mut RunContext<'_>, settings: ZoomSettings) -> Result<ZoomOutput, Error> {
        Ok(ZoomOutput {
            percent: settings.percent,
        })
    }
}

/// settings are checked against the schema before the command runs.
#[test]
fn settings_are_checked_against_the_schema() {
    let mut registry = Registry::new();
    registry.add(Zoom).expect("the command registers");
    let jobs = Jobs::new(1, None);
    let mut session = Session::new(std::sync::Arc::new(ifpdf_view_drawing::EngineRender));
    let mut cx = RunContext::new(&mut session, None, &jobs);

    let error = registry
        .run_json(&mut cx, "view.zoom", json!({ "percnt": 200 }))
        .expect_err("a key outside the schema is refused");
    assert_eq!(error.code, "command.settings");
    assert_eq!(error.get("key"), Some("percnt"));

    let error = registry
        .run_json(&mut cx, "view.zoom", json!({ "percent": "big" }))
        .expect_err("a value of the wrong type is refused");
    assert_eq!(error.code, "command.settings");

    let output = registry
        .run_json(&mut cx, "view.zoom", json!({ "percent": 200 }))
        .expect("valid settings run");
    assert_eq!(output, json!({ "percent": 200 }));
}

/// every number a Russian message shows is in `NUMBER()`, which gives it the comma.
/// By the text of both tables, the program's and the commands': an argument right before a unit; the
/// arguments with decimals that no unit follows, listed here (but `panel-timing-times`, which
/// `the_timing_drawer_rows` reads); and no two numbers are parted by a comma, which would run them
/// together.
#[test]
fn every_russian_number_has_the_comma() {
    const UNITS: [&str; 14] = [
        "мм²",
        "мм",
        "пт²",
        "пт",
        "дюйм²",
        "\"",
        "%",
        "°",
        "×",
        "мс",
        "кБ",
        "МБ",
        "ГБ",
        "lpi",
    ];
    // Of each message, or of its three in the units ("*"), the numbers with no unit after them.
    let unitless: [(&str, &[&str]); 21] = [
        ("margins-across-*", &["left"]),
        ("margins-down-*", &["top"]),
        ("objects-at-*", &["x"]),
        ("tape-from-*", &["x"]),
        ("tape-to-*", &["x"]),
        ("gauge-height-near-*", &["d"]),
        ("gauge-width-near-*", &["d"]),
        ("gauge-slant-near-*", &["d"]),
        ("status-misregistration", &["d"]),
        ("status-misregistration-small", &["d"]),
        ("error-misregistration-apart", &["most"]),
        ("error-flexo-prints", &["least", "most"]),
        ("remark-dxf-unit-scaled", &["scale"]),
        ("error-flexo-range", &["least"]),
        ("error-flexo-first", &["least"]),
        ("error-repeat-amount", &["least", "most"]),
        ("error-repeat-own", &["least"]),
        ("error-repeat-step", &["least", "most"]),
        ("source-file-value", &["value"]),
        ("profiles-black", &["c", "m", "y", "k"]),
        ("source-host-value", &["value"]),
    ];
    let ftl = RUSSIAN_TEXTS;
    // Each message's text, its blanks dropped inside the braces.
    let mut messages: std::collections::BTreeMap<&str, String> = Default::default();
    let mut id = "";
    for line in ftl.lines().filter(|line| !line.starts_with('#')) {
        let text = match line.split_once('=') {
            Some((name, text)) if !line.starts_with(' ') => {
                id = name.trim();
                text
            }
            _ => line,
        };
        let text = text.trim_end().replace("{ ", "{").replace(" }", "}");
        messages.entry(id).or_default().push_str(&(text + "\n"));
    }
    let before_a_unit = |rest: &str| {
        let rest = rest.strip_prefix([' ', '\u{a0}']).unwrap_or(rest);
        let unit = |unit: &&str| {
            let after = rest.strip_prefix(*unit);
            after.is_some_and(|after| !after.starts_with(char::is_alphanumeric))
        };
        // Seconds end the line: elsewhere "с" is the word "with".
        UNITS.iter().any(unit) || rest.lines().next() == Some("с")
    };
    let mut wrong = Vec::new();
    for (id, text) in &messages {
        for part in text.split("{$").skip(1) {
            let (name, rest) = part.split_once('}').unwrap_or((part, ""));
            // A selector (`{$number -> …`) shows no number itself.
            if !name.contains("->") && before_a_unit(rest) {
                wrong.push(format!("{id}: ${name} before a unit"));
            }
        }
        if text.contains(")}, {NUMBER(") {
            wrong.push(format!("{id}: a comma between two numbers"));
        }
    }
    for (message, arguments) in unitless {
        let ids = match message.strip_suffix('*') {
            Some(start) => ["mm", "in", "pt"]
                .map(|unit| format!("{start}{unit}"))
                .to_vec(),
            None => vec![message.to_string()],
        };
        for (id, argument) in (ids.iter()).flat_map(|id| arguments.iter().map(move |a| (id, a))) {
            let text = messages.get(id.as_str()).map_or("", String::as_str);
            let told = text.contains(&format!("{{NUMBER(${argument})}}"));
            if !told || text.contains(&format!("{{${argument}}}")) {
                wrong.push(format!("{id}: ${argument}"));
            }
        }
    }
    assert!(wrong.is_empty(), "not in NUMBER(): {wrong:#?}");
}

/// a program built on View is told by its own name. No message writes View's; one
/// asked for without `app` tells the program's, and one given `app` keeps the one given.
#[test]
fn no_message_names_the_program_itself() {
    for table in [ENGLISH_TEXTS, RUSSIAN_TEXTS] {
        let messages = table.lines().filter(|line| !line.starts_with('#'));
        let named: Vec<&str> = messages
            .filter(|line| line.contains("ifPDF View"))
            .collect();
        assert_eq!(named, [""; 0]);
    }
    let mut r = Registrar::new();
    r.program("acme-proof", "Acme Proof");
    r.add(&ViewExtension).expect("View's extension registers");
    let help = TextKey::message("command-help-show");
    for (app, told) in [(None, "Acme Proof Help"), (Some("Another"), "Another Help")] {
        let args: Vec<_> = app.iter().map(|app| ("app", app.to_string())).collect();
        let text = r.text_tables().get(&Language::ENGLISH, &help, &args);
        assert_eq!(text.as_deref(), Some(told));
    }
}

/// every built-in command, tool, panel and error code of the crate and every message of
/// the frame has its texts in English and Russian.
#[test]
fn every_text_is_in_english_and_russian() {
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View's extension registers");
    let texts = r.text_tables();
    let mut keys = Vec::new();
    for spec in r.registry().specs() {
        keys.push(TextKey::command_title(spec.id));
        keys.push(TextKey::command_description(spec.id));
    }
    assert_eq!(
        keys.len(),
        520,
        "nineteen built-in commands, among them New Tab, five of the help, the swap and the blinking of two files, their tab Differences with \
         its fading, its resolution and its marks on the files, the files side by side and the pane closed, twenty-six of viewing, eight of the linked windows, three of edge smoothing, twenty-six of \
         the application's settings, four of the toolbar, six of the debug panel, twenty of the \
         frame, three of the information, thirteen of the inks, seven of the layers, one of the embedded profiles, one of the file's own simulation profile, four of the \
         substrate, seven of the meter and twenty-two of quality control, eight of the barcodes, thirteen of the repeat, \
         four of the tape, twelve of the gauge, three of the deeper zoom, the size of the help's text and four of \
         the timing log, eight of \
         the report of a problem and ten of what the engine left out and repaired, of its notes, of the remarks and their places, and of the copy of a row of them, three of the modes, \
         five of the Objects tree, four of the comments, the background and the unit of DXF drawings, the opacity of an ink and of a \
         printing method, each a title and a description"
    );
    for (_, spec) in r.tools() {
        keys.push(TextKey::tool_title(spec.id));
        keys.push(TextKey::tool_description(spec.id));
    }
    for (_, panel) in r.panels() {
        keys.push(TextKey::panel_title(panel.spec().id));
    }
    assert_eq!(
        keys.len(),
        520 + 16 + 14,
        "the hand, the magnifier, the ink meter, the tape measure, the size gauge, the barcode tool, the points of linked files, the angle, each a title and a \
         description, and fourteen panels, the navigator one, Ink Details, Fonts, Annotations and Differences"
    );
    for (_, check) in r.checks() {
        keys.push(TextKey::check_title(check.spec().id));
        keys.push(TextKey::check_menu(check.spec().id));
    }
    keys.extend(ERROR_CODES.iter().map(|code| TextKey::error(code)));
    for message in [
        "view-empty",
        "view-open",
        "status-page",
        "status-zoom",
        "status-smoothing-lower",
        "status-smoothing-none",
        "status-preview",
        "status-preview-own",
        "status-color-hdr",
        "status-color-unknown",
        "status-color-none",
        "status-color-unused",
        "status-color-shared",
        "status-color-several",
        "status-color-system",
        "status-color-made",
        "status-color-profile",
        "status-color-own",
        "status-display-unknown",
        "status-changed",
        "status-gone",
        "status-reloading",
        "status-waiting-file",
        "changed-on-disk",
        "changed-failed",
        "changed-close",
        "status-drawing",
        "status-stopped",
        "status-opening",
        "status-turned",
        "turn-angle",
        "status-images-unsmoothed",
        "status-mirrored",
        "status-back",
        "status-inks-some",
        "status-layers-configuration",
        "status-layers-changed",
        "status-layers-alone",
        "status-layers-all",
        "status-left-out",
        "status-coverage",
        "status-break",
        "status-break-wait",
        "status-break-nothing",
        "status-overlap",
        "status-overlap-wait",
        "status-overlap-few",
        "status-overlap-closed",
        "status-flexo",
        "status-flexo-none",
        "status-flexo-wait",
        "status-misregistration",
        "status-misregistration-small",
        "status-misregistration-wait",
        "meter-file",
        "meter-print",
        "meter-file-only",
        "meter-moved",
        "meter-layers",
        "check-group-find",
        "check-group-simulate",
        "check-note",
        "coverage-over",
        "coverage-measured",
        "over-note",
        "break-dot",
        "look-color",
        "look-red",
        "look-green",
        "look-blue",
        "look-magenta",
        "look-orange",
        "look-cyan",
        "look-brown",
        "look-fading",
        "break-note",
        "break-wait",
        "overlap-note",
        "overlap-note-number",
        "overlap-any",
        "overlap-unit",
        "overlap-add",
        "overlap-number",
        "overlap-remove",
        "overlap-show",
        "overlap-hide",
        "overlap-picker",
        "overlap-picker-any",
        "coverage-picker",
        "break-picker",
        "gauge-picker",
        "repeat-picker",
        "flexo-dot",
        "flexo-prints",
        "flexo-range",
        "flexo-graph",
        "flexo-graph-name",
        "flexo-light",
        "flexo-whole",
        "flexo-file",
        "flexo-print",
        "flexo-holds",
        "flexo-note",
        "tape-snap",
        "gauge-direction-height",
        "gauge-direction-width",
        "gauge-height",
        "gauge-width",
        "gauge-size",
        "gauge-sizes",
        "gauge-free",
        "gauge-snap",
        "gauge-estimate",
        "gauge-hint",
        "gauge-hint-deeper",
        "gauge-larger",
        "gauge-name",
        "gauge-remove",
        "gauge-fraction",
        "gauge-fraction-mm",
        "gauge-note",
        "gauge-letter",
        "gauge-letter-loose",
        "gauge-font-unnamed",
        "gauge-type-both",
        "gauge-type-x",
        "gauge-unit-mm",
        "gauge-unit-in",
        "gauge-unit-pt",
        "gauge-size-mm",
        "gauge-size-in",
        "gauge-size-pt",
        "gauge-keep-mm",
        "gauge-keep-in",
        "gauge-keep-pt",
        "gauge-height-mm",
        "gauge-height-in",
        "gauge-height-pt",
        "gauge-height-near-mm",
        "gauge-height-near-in",
        "gauge-height-near-pt",
        "gauge-width-mm",
        "gauge-width-in",
        "gauge-width-pt",
        "gauge-width-near-mm",
        "gauge-width-near-in",
        "gauge-width-near-pt",
        "gauge-x-height-mm",
        "gauge-x-height-in",
        "gauge-x-height-pt",
        "gauge-cap-height-mm",
        "gauge-cap-height-in",
        "gauge-cap-height-pt",
        "misregistration-apart",
        "misregistration-unit",
        "misregistration-between",
        "misregistration-again",
        "misregistration-several",
        "misregistration-measure",
        "misregistration-small",
        "misregistration-one",
        "status-repeat",
        "status-repeat-wait",
        "repeat-note",
        "repeat-by",
        "repeat-box",
        "repeat-absent",
        "repeat-outside",
        "repeat-lines",
        "repeat-faults",
        "status-inks-alone",
        "status-inks-alone-black",
        "status-inks-recolored",
        "status-inks-kinds",
        "status-inks-opacity",
        "status-inks-order",
        "status-inks-substrate",
        "menu-file",
        "menu-edit",
        "menu-view",
        "menu-document",
        "menu-tools",
        "menu-window",
        "menu-help",
        "menu-fold-section",
        "menu-move-section-up",
        "menu-move-section-down",
        "menu-edge-smoothing",
        "menu-open-recent",
        "menu-smoothing-off",
        "menu-smoothing-2x2",
        "menu-smoothing-4x4",
        "inks-all",
        "inks-all-key",
        "inks-alone-key",
        "inks-hide",
        "inks-show",
        "inks-not-on-page",
        "inks-black",
        "inks-opaque-tip",
        "inks-semi-opaque-tip",
        "inks-technical-tip",
        "inks-varnish-tip",
        "inks-reset-order",
        "picker-new",
        "picker-current",
        "picker-reset",
        "picker-cancel",
        "picker-ok",
        "picker-rgb",
        "picker-lab",
        "picker-field",
        "picker-saturation",
        "picker-value",
        "picker-hue",
        "picker-kind",
        "picker-order",
        "picker-method",
        "picker-manage-methods",
        "picker-ready",
        "picker-opens",
        "picker-earlier",
        "picker-later",
        "picker-place",
        "kind-normal",
        "kind-opaque",
        "kind-semi-opaque",
        "kind-technical",
        "kind-varnish",
        "inks-substrate",
        "inks-substrate-tip",
        "substrate-paper",
        "substrate-clear",
        "substrate-metallized",
        "picker-substrate",
        "status-inks-file",
        "status-inks-host",
        "status-inks-method",
        "source-method",
        "method-not-set",
        "ink-details-color",
        "ink-details-screening",
        "ink-details-angle",
        "ink-details-ruling",
        "ink-details-dot",
        "ink-details-pages",
        "ink-details-rest",
        "ink-details-ruling-value",
        "ink-details-angle-value",
        "ink-details-method",
        "ink-details-step",
        "ink-details-step-partly",
        "layers-step",
        "layers-hidden-with",
        "ink-details-alternate",
        "ink-details-definitions",
        "ink-details-definitions-value",
        "ink-details-solidity",
        "ink-details-ink-list",
        "ink-details-order",
        "ink-details-dropped",
        "ink-details-all",
        "ink-details-refused",
        "screen-default",
        "screen-threshold",
        "screen-type",
        "screen-function",
        "screen-unread",
        "source-file",
        "source-file-value",
        "source-host",
        "source-host-value",
        "source-default",
        "source-changed",
        "source-differ",
        "info-where-intent",
        "info-where-space",
        "info-values-differ",
        "info-process-ignored",
        "menu-about",
        "menu-quit",
        "menu-exit",
        "menu-hide",
        "menu-hide-others",
        "menu-show-all",
        "menu-services",
        "menu-undo",
        "menu-redo",
        "menu-cut",
        "menu-copy",
        "menu-paste",
        "menu-select-all",
        "edit-cut",
        "edit-copy",
        "edit-paste",
        "edit-select-all",
        "menu-minimize",
        "menu-zoom",
        "menu-bring-all-to-front",
        "menu-hide-toolbar",
        "menu-show-toolbar",
        "menu-hide-comparison-bar",
        "menu-show-comparison-bar",
        "menu-hide-side-panel",
        "menu-show-side-panel",
        "frame-tooltip",
        "frame-fold",
        "frame-drawers",
        "row-hidden",
        "row-selected",
        "fold-expanded",
        "fold-collapsed",
        "frame-close",
        "frame-zoom",
        "frame-zoom-list",
        "frame-page",
        "frame-pages",
        "frame-units",
        "frame-units-list",
        "panel-messages-none",
        "panel-document-file",
        "panel-document-page",
        "panel-pages-page",
        "info-reading",
        "info-refused",
        "info-none",
        "info-unnamed",
        "info-more",
        "layers-configuration-cut",
        "update-lost-configuration",
        "info-size",
        "info-version",
        "info-version-header",
        "info-claim",
        "info-claim-unrecognized",
        "info-claims-several",
        "info-intent",
        "info-intents",
        "info-intents-pages",
        "info-profile",
        "info-profile-nodesc",
        "info-profile-external",
        "info-profile-none",
        "info-profile-unread",
        "info-registry",
        "info-simulation",
        "info-profiles-unread-large",
        "info-profiles-unread-many",
        "info-profiles-unread-damaged",
        "info-profiles-unread-unchecked",
        "info-profile-converted",
        "info-profile-may",
        "info-profile-ignored",
        "info-icc",
        "info-profiles-use",
        "info-simulation-own",
        "info-simulation-built-in",
        "info-simulation-instead",
        "info-simulation-instead-unnamed",
        "info-simulation-instead-built-in",
        "info-unused",
        "info-unused-no-profile",
        "info-unused-external",
        "info-unused-space",
        "info-unused-class",
        "info-unused-large",
        "info-unused-damaged",
        "info-unused-many",
        "info-spaces-title",
        "info-spaces",
        "info-profiles-title",
        "info-profiles",
        "info-context-annotation",
        "info-context-smask",
        "info-not-painted",
        "info-ink-equivalent",
        "info-unread",
        "info-partly",
        "fonts-refused",
        "fonts-none",
        "fonts-count-one",
        "fonts-count",
        "font-type",
        "font-embedded-name",
        "font-embedded-no",
        "font-embedded-part",
        "font-embedded-whole",
        "font-shown",
        "font-pages",
        "pages-size",
        "pages-rotation",
        "pages-user-unit",
        "pages-margins",
        "pages-show-boxes",
        "pages-title-all",
        "pages-boxes-refused",
        "box-media",
        "box-crop",
        "box-bleed",
        "box-trim",
        "box-art",
        "box-unset-media",
        "box-unset-crop",
        "section-more",
        "section-less",
        "number-plain",
        "number-percent",
        "number-degrees",
        "length-size-mm",
        "length-size-in",
        "length-size-pt",
        "length-each-mm",
        "length-each-in",
        "length-each-pt",
        "margins-across-mm",
        "margins-across-in",
        "margins-across-pt",
        "margins-down-mm",
        "margins-down-in",
        "margins-down-pt",
        "units-button-mm",
        "units-button-in",
        "units-button-pt",
        "units-mm",
        "units-in",
        "units-pt",
        "pages-all",
        "pages-one",
        "pages-several",
        "size-bytes",
        "size-kb",
        "size-mb",
        "size-gb",
        "icc-class-scnr",
        "icc-class-mntr",
        "icc-class-prtr",
        "icc-class-link",
        "icc-class-spac",
        "icc-class-abst",
        "icc-class-nmcl",
        "magnifier-hint",
        "settings-debug",
        "settings-note-debug",
        "settings-tab-tools",
        "settings-differences-ppi",
        "settings-note-differences-ppi",
        "settings-deeper",
        "deeper-zoom-note",
        "settings-reticle",
        "settings-units",
        "settings-display",
        "settings-display-system",
        "settings-display-ruler",
        "settings-display-unknown",
        "settings-display-none",
        "settings-display-calibrate",
        "settings-display-done",
        "settings-display-line",
        "settings-display-measured",
        "settings-display-reset",
        "settings-note-display",
        "reticle-chevron",
        "reticle-crosshair",
        "reticle-note",
        "settings-prepare",
        "settings-prepare-on",
        "settings-prepare-off",
        "settings-note-prepare",
        "command-profiles-used-hint",
        "meter-original",
        "meter-converted-short",
        "meter-converted",
        "meter-converted-unnamed",
        "meter-converted-file",
        "meter-converted-mixed",
        "meter-converted-mixed-short",
        "profiles-objects-page",
        "profiles-objects-pages",
        "profiles-objects-all",
        "profiles-have",
        "profiles-converted",
        "profiles-uses-page",
        "profiles-uses-pages",
        "profiles-uses-all",
        "profiles-embedded",
        "profiles-embedded-many",
        "profiles-colors",
        "profiles-unread",
        "profiles-unnamed",
        "profiles-take-numbers",
        "profiles-mark",
        "profiles-mark-tip",
        "status-simulation",
        "status-simulation-built-in",
        "status-built-in",
        "status-profiles-ignored",
        // The linked windows: their menu, their sign, the status line.
        "menu-link-with",
        "menu-blink-speed",
        // The files side by side: their submenu, the bar's buttons, a pane's head.
        "panes-one",
        "panes-two",
        "panes-three",
        "pane-alone",
        "pane-close",
        "menu-blink-every",
        "title-blink",
        "menu-unlink",
        "sign-link",
        "sign-link-tip",
        "sign-link-tip-many",
        "sign-link-tip-alone",
        "sign-link-tip-alone-many",
        // The tab Differences: its section, the status line.
        "differences-only",
        "differences-fading",
        "differences-on-files",
        "differences-unsure",
        "differences-unmarked-points",
        "differences-unmarked-size",
        "differences-unmarked-turned",
        "differences-beyond",
        "differences-ppi",
        "status-differences-looking",
        "status-differences-none",
        "status-differences-failed",
        "status-differences-large",
        "status-linked",
        "status-linked-many",
        "status-linked-alone",
        "status-linked-no-page",
        "status-linked-before",
        "error-profiles-none",
        "error-profiles-reading",
        "settings-display-profile",
        "settings-display-profile-on",
        "settings-display-profile-off",
        "settings-display-profile-system",
        "settings-note-display-profile",
        "settings-profiles",
        "settings-profiles-on",
        "settings-profiles-off",
        "settings-note-profiles",
        "prepare-mark",
        "prepare-now",
        "settings-mouse",
        "settings-keys",
        "settings-wheel",
        "settings-wheel-shift",
        "settings-wheel-primary",
        "settings-wheel-up-down",
        "settings-wheel-left-right",
        "settings-wheel-zoom",
        "settings-wheel-pages",
        "settings-wheel-off",
        "settings-note-wheel",
        "settings-files-new",
        "settings-files-new-tab",
        "settings-files-new-window",
        "settings-note-files-new",
        "settings-files-outside",
        "settings-files-outside-same-tab",
        "settings-files-outside-new-tab",
        "settings-files-outside-same-window",
        "settings-files-outside-new-window",
        "settings-note-files-outside-tab",
        "settings-note-files-outside-window",
        "settings-disk-location",
        "settings-disk-location-system",
        "settings-disk-location-beside",
        "settings-disk-location-both",
        "settings-note-disk-location",
        "settings-close",
        "settings-note-free-on-close",
        "settings-note-free-disk-on-close",
        "deeper-zoom-tip",
        "tape-hint-deeper",
        "meter-hint-deeper",
        "meter-hint-area-deeper",
        "debug-smoothing",
        "debug-piece",
        "debug-keep-logs",
        "debug-last",
        "debug-first",
        "debug-screen",
        "debug-sharp",
        "debug-calls",
        "debug-pieces",
        "debug-pass-quick",
        "debug-pass-full",
        "debug-probing",
        "debug-around",
        "debug-around-off",
        "debug-around-ahead",
        "debug-around-half",
        "debug-around-one",
        "debug-rest-order",
        "debug-rest-auto",
        "debug-rest-ring",
        "debug-rest-sharp",
        "debug-map",
        "debug-map-off",
        "debug-map-on",
        "debug-guard",
        "debug-guard-off",
        "debug-guard-on",
        "debug-guard-note",
        "debug-around-served",
        "debug-around-work",
        "about-version",
        "about-version-alone",
        "about-development",
        "about-time",
        "about-source",
        "about-engine",
        "about-system",
        "about-graphics",
        "about-copy",
        "about-close",
        "about-author",
        // Told by View when the system opens no browser.
        "error-browser-open",
        // Told by View of an extension's address, and of files chosen for a document gone.
        "error-browser-site",
        "error-window-another-several",
        // Told by View when it opens none for a report's link.
        "error-browser-report",
        // Told by View on Linux when a copy or a paste fails.
        "error-clipboard-refused",
        "error-clipboard-unread",
        // Told by View of a text a field does not take.
        "error-number-range",
        "error-number-least",
        "error-number-whole",
        "error-number-digits",
        "error-number-length",
        "error-number-read",
        // Told by View of files opened together, and on Linux of a drop not read.
        "error-open-several",
        "error-open-several-flatpak",
        "error-drop-unread",
        // Why a PDF is not opened: of its errors and of the strip.
        "pdf-why-damaged",
        "pdf-why-encrypted",
        "pdf-why-unsupported",
        "pdf-why-bomb",
        "read-why",
        // Of a save's error, where its new file is kept.
        "save-kept",
        "pdf-why-bomb-advice",
        "pdf-why-large",
        "pdf-why-memory",
        "pdf-why-memory-beside",
        "open-many-title",
        "open-many-text",
        "open-many-text-tabs",
        "menu-close-tab",
        "menu-close-window",
        "menu-tab-new-window",
        "menu-tab-to-window",
        "tabs-name",
        "tabs-close",
        "tabs-all",
        "compare-speed-tip",
        "compare-seconds",
        "open-many-cancel",
        "open-many-open",
        "quit-title",
        "quit-yes",
        "exit-title",
        "exit-yes",
        "quit-report",
        "quit-sending",
        "quit-pdf",
        "quit-file",
        // The settings file the start does not take.
        "settings-unread",
        "settings-newer",
        "settings-aside",
        "settings-stuck",
        "report-terms-rights",
        "report-terms-data",
        // What the engine left out.
        "status-omitted",
        "omitted-title",
        "omitted-count",
        "omitted-none-short",
        "omitted-waiting-short",
        "omitted-note",
        "omitted-object",
        "omitted-others",
        "omitted-unknown",
        "omitted-left-out",
        "omitted-undrawn",
        "omitted-undrawn-short",
        "omitted-undrawn-stopped",
        "omitted-none",
        "omitted-drawing",
        "omitted-all",
        "omitted-first",
        "omitted-mark",
        "omitted-mark-tip",
        "omitted-part",
        "omitted-no-place",
        "omitted-hidden",
        "omitted-layer",
        "omitted-more",
        "status-omitted-some",
        "status-omitted-some-repaired",
        // What the engine drew with a repair.
        "status-repaired",
        "status-omitted-repaired",
        "repaired-title",
        "repaired-count",
        "repaired-note",
        "repaired-mark",
        "repaired-mark-tip",
        "omitted-repaired-mark-tip",
        "repaired-unplaced",
        // What the maker of a made PDF says of it.
        "status-remark-errors",
        "status-remark-warnings",
        "status-remark-both",
        "remarks-title",
        "remark-error",
        "remark-warning",
        "place-at",
        "place-count",
        "place-previous",
        "place-next",
        "place-zoom",
        "place-zoom-back",
        "place-copy",
        "remarks-mark",
        "remarks-mark-tip",
        "remarks-warning-mark",
        "remarks-warning-mark-tip",
        // The colors View converts and the output intents that differ.
        "colors-rgb",
        "colors-lab",
        "colors-rgb-group",
        "colors-gray-group",
        "colors-kind-image",
        "colors-kind-inline",
        "colors-kind-text",
        "colors-kind-path",
        "colors-kind-shading",
        "colors-partly",
        "colors-converted",
        "colors-converted-built-in",
        "colors-converted-unnamed",
        "intents-differ",
        "intents-not-used",
        "intents-same-name",
        "intents-differ-none",
        "intents-built-in",
        "intents-given",
        "intent-previewed",
        "intent-previewed-built-in",
        // A profile that is not the file's: the strip and the warning.
        "foreign-profile",
        "foreign-colors",
        "foreign-converted",
        "profiles-same-name-given",
        // Custom Ink Opacity, whose tables are View's.
        "extension-view-opacity",
        "extension-view-opacity-about",
        "ink-opacity-range",
    ] {
        keys.push(TextKey::message(message));
    }
    // The kinds and the reasons of what the engine left out.
    for kind in ifpdf_view_drawing::Kind::ALL {
        keys.push(TextKey::message(format!("omitted-kind-{}", kind.name())));
    }
    for reason in ifpdf_view_drawing::Reason::ALL {
        keys.push(TextKey::message(format!(
            "omitted-reason-{}",
            reason.name()
        )));
    }
    for reason in ifpdf_view_drawing::RepairReason::ALL {
        keys.push(TextKey::message(format!(
            "repaired-reason-{}",
            reason.name()
        )));
    }
    let mut missing = Vec::new();
    for language in [Language::ENGLISH, Language::RUSSIAN] {
        for key in &keys {
            if !texts.has(&language, key) {
                missing.push(format!("{} {key:?}", language.tag()));
            }
        }
    }
    assert!(missing.is_empty(), "missing: {missing:#?}");
}

/// Primary+M, the system's Minimize on macOS, is
/// bound to Minimize and to no other command of the registry; Mirror is Primary+Shift+M.
#[test]
fn primary_m_is_minimize_only() {
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View's extension registers");
    let registry = r.registry();
    let primary_m = Chord::new(Mods::PRIMARY, Key::M);
    let bound: Vec<CommandId> = registry
        .specs()
        .filter(|spec| spec.chord == Some(primary_m))
        .map(|spec| spec.id)
        .collect();
    assert_eq!(bound, [MINIMIZE]);
    let keys = standard_shortcuts(&r, &Offer::default(), Platform::current());
    let of = |chord| keys.by_chord(chord).map(|row| row.id.id());
    assert_eq!(of(primary_m), Some(MINIMIZE.as_str()));
    let primary_shift_m = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::M);
    assert_eq!(of(primary_shift_m), Some(MIRROR.as_str()));
}

/// a command whose button goes from a narrow window's toolbar is in a menu.
#[test]
fn what_leaves_the_toolbar_is_in_a_menu() {
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View's extension registers");
    for spec in r.registry().specs() {
        let yields = spec.toolbar.is_some_and(|(place, _)| place.yields > 0);
        assert!(!yields || spec.menu.is_some(), "{}", spec.id.as_str());
    }
}

/// A command that panics.
struct Panicking;

impl Command for Panicking {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new("test.panic"))
    }

    fn run(&self, _cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        panic!("the test panics");
    }
}

/// a panic of a command or a job is an error and leaves the registry and the pool
/// usable; stopping a job reaches every flag it registered.
#[test]
fn panics_are_errors_and_stops_reach_every_flag() {
    let mut registry = Registry::new();
    registry.add(Panicking).expect("the command registers");
    registry
        .add(plain("test.calm"))
        .expect("the command registers");
    let jobs = Jobs::new(1, None);
    let mut session = Session::new(std::sync::Arc::new(ifpdf_view_drawing::EngineRender));
    let mut cx = RunContext::new(&mut session, None, &jobs);
    let error = registry
        .run_json(&mut cx, "test.panic", Value::Null)
        .expect_err("a panic is an error");
    assert_eq!(error.code, "command.panicked");
    assert_eq!(error.get("id"), Some("test.panic"));
    assert_eq!(error.get("message"), Some("the test panics"));
    assert_eq!(
        registry.run_json(&mut cx, "test.calm", Value::Null),
        Ok(json!({}))
    );

    let panicked = jobs.spawn(Job::new(|_| panic!("the job panics"))).wait();
    assert!(
        matches!(&panicked, Err(JobError::Panicked(m)) if m == "the job panics"),
        "{panicked:?}"
    );
    let next = jobs.spawn(Job::new(|_| Ok(Box::new(7u32)))).wait();
    assert_eq!(
        next.ok().and_then(|value| value.downcast::<u32>().ok()),
        Some(Box::new(7))
    );

    let render = Arc::new(AtomicBool::new(false));
    let read = Arc::new(AtomicBool::new(false));
    let (ready, registered) = mpsc::channel();
    let handle = jobs.spawn(Job::new({
        let (render, read) = (Arc::clone(&render), Arc::clone(&read));
        move |stop| {
            stop.on_stop(move || render.store(true, Ordering::SeqCst));
            stop.on_stop(move || read.store(true, Ordering::SeqCst));
            let _ = ready.send(());
            while !stop.is_stopped() {
                std::thread::yield_now();
            }
            Err(JobError::Stopped)
        }
    }));
    registered.recv().expect("the job registers its hooks");
    handle.stop();
    assert!(matches!(handle.wait(), Err(JobError::Stopped)));
    assert!(render.load(Ordering::SeqCst), "the first flag is set");
    assert!(read.load(Ordering::SeqCst), "the second flag is set");
}

/// dropping the pool stops the running job, never runs the queued ones, answers each of
/// them `Stopped` and does not wait for the worker. The running job holds its worker until
/// the drop has returned: a drop that waited for it would hold the closing of the program until a
/// drawing ends.
#[test]
fn dropping_the_pool_stops_jobs_and_does_not_wait() {
    let jobs = Jobs::new(1, None);
    let (started, running) = mpsc::channel();
    let (returned, held) = mpsc::channel::<()>();
    let (tell, told) = mpsc::channel();
    let looping = jobs.spawn(Job::new(move |stop| {
        let _ = started.send(());
        while !stop.is_stopped() {
            std::thread::yield_now();
        }
        // The bound ends a drop that waits for this job; it measures none that does not.
        let _ = tell.send(held.recv_timeout(Duration::from_secs(60)).is_ok());
        Err(JobError::Stopped)
    }));
    running.recv().expect("the first job runs");
    let ran: Vec<Arc<AtomicBool>> = (0..3).map(|_| Arc::new(AtomicBool::new(false))).collect();
    let queued: Vec<_> = ran
        .iter()
        .map(|flag| {
            let flag = Arc::clone(flag);
            jobs.spawn(Job::new(move |_| {
                flag.store(true, Ordering::SeqCst);
                Ok(Box::new(()))
            }))
        })
        .collect();
    drop(jobs);
    assert!(looping.stopper().is_stopped(), "the running job is stopped");
    let _ = returned.send(());
    assert_eq!(told.recv(), Ok(true), "the drop waited for the running job");
    for handle in queued {
        assert!(matches!(handle.wait(), Err(JobError::Stopped)));
    }
    assert!(
        ran.iter().all(|flag| !flag.load(Ordering::SeqCst)),
        "no queued job ran"
    );
}

/// every `Error::new("…")` literal of the crate's sources and of `ifpdf-program`'s is in
/// `ERROR_CODES`, so every code a person can meet has its texts. A code of `ifpdf-program` is
/// told by its own tables too, for a program without the commands.
#[test]
fn every_error_literal_is_listed() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let program = root.join("../ifpdf-program/src");
    let mut own = Texts::new();
    for (language, table) in [
        (Language::ENGLISH, ifpdf_program::texts::ENGLISH_TEXTS),
        (Language::RUSSIAN, ifpdf_program::texts::RUSSIAN_TEXTS),
    ] {
        own.add("program", &language, table).expect("its table");
    }
    let mut unlisted = Vec::new();
    let mut untold = Vec::new();
    let (mut found, mut of_program) = (0, 0);
    let mut folders = vec![root.join("src"), program.clone()];
    let mut paths = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("the sources are readable") {
            let path = entry.expect("an entry of the sources").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                paths.push(path);
            }
        }
    }
    for path in paths {
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(&path).expect("a source reads");
        for (index, _) in source.match_indices("Error::new(") {
            let rest = source[index + "Error::new(".len()..].trim_start();
            let Some(literal) = rest.strip_prefix('"') else {
                continue;
            };
            let code = &literal[..literal.find('"').expect("the literal ends")];
            found += 1;
            if !ERROR_CODES.contains(&code) {
                unlisted.push(format!("{}: {code}", path.display()));
            }
            if path.starts_with(&program) {
                of_program += 1;
                let key = TextKey::error(code);
                if ![Language::ENGLISH, Language::RUSSIAN]
                    .iter()
                    .all(|l| own.has(l, &key))
                {
                    untold.push(code.to_string());
                }
            }
        }
    }
    assert!(
        found > of_program && of_program > 0,
        "the search finds the literals of both"
    );
    assert!(unlisted.is_empty(), "not in ERROR_CODES: {unlisted:#?}");
    assert!(
        untold.is_empty(),
        "not in the tables of ifpdf-program: {untold:#?}"
    );
}

/// Every code `ifpdf_view_updates::Error::code` gives is in `ERROR_CODES` too: the crate passes
/// it on by no literal of its own. `update.busy` is a state of the window, never told as an error.
#[test]
fn every_code_of_the_updates_is_listed() {
    let source = include_str!("../../ifpdf-view-updates/src/lib.rs");
    let codes: Vec<&str> = (source.split("Some(\"").skip(1))
        .filter_map(|rest| rest.split('"').next())
        .filter(|code| code.starts_with("update."))
        .collect();
    assert!(codes.contains(&"update.busy"), "the search finds the codes");
    let unlisted: Vec<_> = (codes.into_iter())
        .filter(|code| *code != "update.busy" && !ERROR_CODES.contains(code))
        .collect();
    assert!(unlisted.is_empty(), "not in ERROR_CODES: {unlisted:#?}");
}

/// the base is told of a command of View's own by a mark
/// or by who hands it in, never by its id. Three ids stand there for every program: the command that
/// opens a file, and the two the stored rows of tools and of quality control tools run.
#[test]
fn the_base_names_no_command_of_views_own() {
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View registers");
    let shared = ["file.open", "tool.pick", "check.pick"];
    let own: Vec<String> = (r.registry().specs())
        .filter(|spec| !BASE.contains(&spec.id) && !shared.contains(&spec.id.as_str()))
        .map(|spec| format!("\"{}\"", spec.id.as_str()))
        .collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut folders = vec![root.join("../ifpdf-program/src")];
    let mut sources = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("the sources") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|end| end == "rs") {
                sources += 1;
                let text = std::fs::read_to_string(&path).expect("a source");
                let named: Vec<_> = own.iter().filter(|id| text.contains(*id)).collect();
                assert!(named.is_empty(), "{path:?} names {named:?}");
            }
        }
    }
    assert!(sources > 0 && own.len() > sources);
}
