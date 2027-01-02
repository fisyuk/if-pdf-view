//! An extension built outside the crate, as an extension of the application is.
//!

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{
    BARCODES, BREAK, COVERAGE, Check, CheckGroup, CheckSpec, Chord, Command, CommandId, Content,
    Error, ExtSelection, Extension, FLEXO, Icon, Invocation, Key, Language, MISREGISTRATION, Mark,
    Mods, NoOutput, NoSettings, OVERLAP, Overlay, PagePoint, Panel, PanelSpec, PanelView,
    PointerEvent, PointerKind, PointerShape, Registrar, Reply, RunContext, Selection,
    SelectionKind, Session, Shape, Space, Spec, Style, SurfacePoint, Text, TextKey, Tool,
    ToolContext, ToolSpec, ToolView, ViewExtension,
};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

/// A command of the extension: it names the object picked.
struct Name;

#[derive(Serialize, JsonSchema)]
struct Named {
    name: String,
}

impl Command for Name {
    type Settings = NoSettings;
    type Output = Named;

    fn spec(&self) -> ifpdf_view_commands::Spec {
        ifpdf_view_commands::Spec::new(CommandId::new("test.name")).mcp()
    }

    fn run(&self, _cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<Named, Error> {
        Ok(Named {
            name: "picked".to_string(),
        })
    }
}

/// A tool that counts its clicks; its factory counts the tools made.
struct Picker {
    number: usize,
    clicks: usize,
}

impl Tool for Picker {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            id: "test.pick",
            chord: Some(Chord::new(Mods::NONE, Key::P)),
            icon: Icon("M4 4H20V20H4Z"),
            toolbar: None,
            shape: PointerShape::default(),
        }
    }

    fn pointer(&mut self, _cx: &mut ToolContext<'_>, e: &PointerEvent) -> Reply {
        if e.kind != PointerKind::Down {
            return Reply::Ignored;
        }
        self.clicks += 1;
        Reply::Run(Invocation {
            id: "test.name".to_string(),
            settings: json!({}),
        })
    }

    fn overlay(&self, _cx: &ToolView<'_>, out: &mut Overlay) {
        out.push(Mark {
            space: Space::Surface,
            shape: Shape::Label {
                at: [0.0, 0.0],
                from: [0.0, 0.0],
                lines: vec![Text::Plain(format!(
                    "tool {} clicked {}",
                    self.number, self.clicks
                ))],
            },
            style: Style::Guide,
        });
    }
}

struct Objects;

impl Panel for Objects {
    fn spec(&self) -> PanelSpec {
        PanelSpec::side("test.objects")
    }

    fn content(&self, _cx: &PanelView<'_>) -> Content {
        Content::List(vec![
            Content::Label(Text::Key(TextKey::message("test-objects"))),
            Content::Button {
                label: Text::Plain("Name".to_string()),
                run: Invocation {
                    id: "test.name".to_string(),
                    settings: json!({}),
                },
                enabled: true,
                tip: None,
            },
        ])
    }
}

/// An object of the extension that a person can select.
#[derive(Debug)]
struct Object(u32);

impl ExtSelection for Object {
    fn kind(&self) -> &'static str {
        "test.object"
    }

    fn to_json(&self) -> Value {
        json!({ "object": self.0 })
    }
}

struct TestExtension {
    made: Arc<AtomicUsize>,
}

impl Extension for TestExtension {
    fn name(&self) -> &'static str {
        "test"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.command(Name)?;
        let made = Arc::clone(&self.made);
        r.tool(Box::new(move || {
            Box::new(Picker {
                number: made.fetch_add(1, Ordering::SeqCst),
                clicks: 0,
            })
        }))?;
        r.panel(Box::new(Objects))?;
        r.check(Arc::new(Finder("test.finder")))?;
        r.selection_kind(SelectionKind {
            name: "test.object",
        })?;
        r.texts(
            Language::ENGLISH,
            "command-test-name = Name\n    .description = Name the object picked.\n\
             test-objects = Objects\n",
        )
    }
}

/// A quality control tool under `id`.
struct Finder(&'static str);

impl Check for Finder {
    fn spec(&self) -> CheckSpec {
        CheckSpec {
            id: self.0,
            group: CheckGroup::Find,
            icon: Icon("M4 4H20V20H4Z"),
        }
    }

    fn settings(&self, _cx: &PanelView<'_>) -> Vec<Content> {
        Vec::new()
    }

    fn status(&self, _cx: &PanelView<'_>) -> Text {
        Text::Plain("Finding".to_string())
    }
}

/// An extension that reuses a quality control tool of View.
struct Recheck;

impl Extension for Recheck {
    fn name(&self) -> &'static str {
        "recheck"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.check(Arc::new(Finder(COVERAGE)))
    }
}

/// A command under the id of View's `app.quit`.
struct OwnQuit;

impl Command for OwnQuit {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> ifpdf_view_commands::Spec {
        ifpdf_view_commands::Spec::new(CommandId::new("app.quit"))
    }

    fn run(&self, _cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        Ok(NoOutput {})
    }
}

/// An extension that reuses a command of View.
struct Reusing;

impl Extension for Reusing {
    fn name(&self) -> &'static str {
        "reusing"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.command(OwnQuit)
    }
}

/// A tool picked by Primary+K.
struct KTool;

impl Tool for KTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            id: "test.knife",
            chord: Some(Chord::new(Mods::PRIMARY, Key::K)),
            icon: Icon("M4 4L20 20"),
            toolbar: None,
            shape: PointerShape::default(),
        }
    }

    fn pointer(&mut self, _cx: &mut ToolContext<'_>, _e: &PointerEvent) -> Reply {
        Reply::Ignored
    }
}

/// A command on Primary+K.
struct KCommand;

impl Command for KCommand {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> ifpdf_view_commands::Spec {
        ifpdf_view_commands::Spec::new(CommandId::new("test.k"))
            .chord(Chord::new(Mods::PRIMARY, Key::K))
    }

    fn run(&self, _cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        Ok(NoOutput {})
    }
}

/// Extension "a" brings the tool on Primary+K, extension "b" the command on it.
struct OnK(&'static str);

impl Extension for OnK {
    fn name(&self) -> &'static str {
        self.0
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        if self.0 == "a" {
            r.tool(Box::new(|| Box::new(KTool)))
        } else {
            r.command(KCommand)
        }
    }
}

/// an extension built outside the crate registers beside View's own and works through
/// the registry; reusing a command or a quality control tool of View is refused, naming both.
/// the extension's quality control tool, handed to the session, is picked as
/// View's own.
#[test]
fn an_extension_registers_beside_view() {
    let made = Arc::new(AtomicUsize::new(0));
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View's extension registers");
    r.add(&TestExtension {
        made: Arc::clone(&made),
    })
    .expect("the test extension registers");

    let built_in = ifpdf_view_commands::BUILT_IN.map(|extension| extension.id);
    let extensions: Vec<_> = (["view"].into_iter())
        .chain(built_in)
        .chain(["test"])
        .collect();
    assert_eq!(
        r.extensions(),
        extensions,
        "View's fifteen right after View"
    );
    assert_eq!(r.registry().source("app.quit"), Some("view"));
    assert_eq!(r.registry().source("test.name"), Some("test"));
    let tools: Vec<_> = r.tools().map(|(source, spec)| (source, spec.id)).collect();
    assert_eq!(
        tools,
        [
            ("view", "view.hand"),
            ("view.magnifier", "view.magnifier"),
            ("view.meter", "view.meter"),
            ("view.tape", "view.tape"),
            ("view.gauge", "view.gauge"),
            ("view.barcodes", "view.barcode"),
            ("view", "view.link.points"),
            ("view", "view.turn.to"),
            ("test", "test.pick")
        ]
    );
    let panels: Vec<_> = r
        .panels()
        .map(|(source, panel)| (source, panel.spec().id))
        .collect();
    assert_eq!(panels.len(), 15, "View's fourteen and the extension's");
    assert_eq!(panels[14], ("test", "test.objects"));
    let checks: Vec<_> = r.checks().map(|(s, check)| (s, check.spec().id)).collect();
    assert_eq!(
        checks,
        [
            (COVERAGE, COVERAGE),
            (BREAK, BREAK),
            (BARCODES, BARCODES),
            (OVERLAP, OVERLAP),
            (FLEXO, FLEXO),
            (MISREGISTRATION, MISREGISTRATION),
            ("test", "test.finder")
        ]
    );
    let kinds: Vec<_> = r.selection_kinds().map(|(s, k)| (s, k.name)).collect();
    assert_eq!(kinds, [("test", "test.object")]);
    let title = TextKey::command_title(CommandId::new("test.name"));
    assert_eq!(
        r.text_tables().get(&Language::RUSSIAN, &title, &[]),
        Some("Name".to_string()),
        "a message missing in Russian falls back to English"
    );
    // the registrar gives the texts the titles of the built-in extensions and, where
    // no program gave its own, View's name.
    let off = Error::new("extension.off").arg("id", "view.tape");
    assert_eq!(
        r.text_tables().error(&Language::ENGLISH, &off),
        "The extension “Tape Measure” is switched off."
    );
    let quit = TextKey::message("menu-quit");
    assert_eq!(
        (r.text_tables().get(&Language::ENGLISH, &quit, &[])).as_deref(),
        Some("Quit ifPDF View")
    );

    // One tool per window, each with the extension's captured state.
    let mut session = Session::new(std::sync::Arc::new(ifpdf_view_drawing::EngineRender));
    let window = session.open_window();
    let mut first = r.make_tool("test.pick").expect("the tool is made");
    let second = r.make_tool("test.pick").expect("the tool is made");
    assert_eq!(
        made.load(Ordering::SeqCst),
        3,
        "one to read the spec, two for windows"
    );
    let down = PointerEvent {
        kind: PointerKind::Down,
        button: None,
        mods: Mods::NONE,
        surface: SurfacePoint { x: 10.0, y: 20.0 },
        page: Some(PagePoint {
            page: 1,
            x: 5.0,
            y: 7.0,
        }),
    };
    let reply = first.pointer(&mut ToolContext::new(&session, window), &down);
    let Reply::Run(invocation) = reply else {
        panic!("the click runs a command: {reply:?}");
    };
    let mut overlay = Overlay::default();
    first.overlay(&ToolView::new(&session, window), &mut overlay);
    second.overlay(&ToolView::new(&session, window), &mut overlay);
    let labels: Vec<_> = overlay
        .marks
        .iter()
        .map(|mark| match &mark.shape {
            Shape::Label { lines, .. } => match lines.as_slice() {
                [Text::Plain(text)] => text.as_str(),
                _ => "",
            },
            _ => "",
        })
        .collect();
    assert_eq!(labels, ["tool 1 clicked 1", "tool 2 clicked 0"]);

    let jobs = Jobs::new(1, None);
    let mut cx = RunContext::new(&mut session, Some(window), &jobs);
    let output = r
        .registry()
        .run_json(&mut cx, &invocation.id, invocation.settings)
        .expect("the invocation runs");
    assert_eq!(output, json!({ "name": "picked" }));

    r.give_points(&mut session).expect("the points hold");
    let mut cx = RunContext::new(&mut session, Some(window), &jobs);
    (r.registry())
        .run_json(&mut cx, "check.pick", json!({ "id": "test.finder" }))
        .expect("the extension's tool is picked");
    let on = session.check(window).map(|check| check.spec().id);
    assert_eq!(on, Some("test.finder"));

    let selection = Selection::Other(Box::new(Object(4)));
    let Selection::Other(object) = &selection else {
        panic!("the selection is the extension's");
    };
    assert_eq!(
        (object.kind(), object.to_json()),
        ("test.object", json!({ "object": 4 }))
    );

    let error = r.add(&Reusing).expect_err("reusing a command is refused");
    assert_eq!(error.code, "command.taken");
    assert_eq!(error.get("id"), Some("app.quit"));
    assert_eq!(error.get("first"), Some("view"));
    assert_eq!(error.get("second"), Some("reusing"));

    let error = r.add(&Recheck).expect_err("reusing a tool is refused");
    let args = ["point", "name", "first", "second"].map(|name| error.get(name));
    assert_eq!(
        (error.code, args),
        (
            "point.taken",
            [
                Some("check"),
                Some(COVERAGE),
                Some(COVERAGE),
                Some("recheck")
            ]
        )
    );

    // A command never takes a chord a tool of another extension holds.
    let mut r = Registrar::new();
    r.add(&OnK("a")).expect("the tool on Primary+K registers");
    let error = r
        .add(&OnK("b"))
        .expect_err("a command on a tool's chord is refused");
    assert_eq!(error.code, "command.chord");
    assert_eq!(error.get("id"), Some("test.k"));
    assert_eq!(error.get("taken"), Some("test.knife"));
}


struct ChordCommand(Chord);

impl Command for ChordCommand {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new("test.chorded")).chord(self.0)
    }

    fn run(&self, _cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        Ok(NoOutput {})
    }
}


struct ChordTool(Chord);

impl Tool for ChordTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            id: "test.chorded",
            chord: Some(self.0),
            icon: Icon("M4 4H20V20H4Z"),
            toolbar: None,
            shape: PointerShape::default(),
        }
    }

    fn pointer(&mut self, _cx: &mut ToolContext<'_>, _e: &PointerEvent) -> Reply {
        Reply::Ignored
    }
}

/// An extension that registers a command, or a tool, on `chord`.
struct Chorded {
    chord: Chord,
    tool: bool,
}

impl Extension for Chorded {
    fn name(&self) -> &'static str {
        "chorded"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let chord = self.chord;
        if self.tool {
            r.tool(Box::new(move || Box::new(ChordTool(chord))))
        } else {
            r.command(ChordCommand(chord))
        }
    }
}

/// plain Space lends the Hand in every tool, so an extension's command or tool on
/// it is refused, naming the Hand; Space with a modifier is any other chord.
#[test]
fn plain_space_is_the_hands() {
    for tool in [false, true] {
        let mut r = Registrar::new();
        r.add(&ViewExtension).expect("View's extension registers");
        let space = Chord::new(Mods::NONE, Key::Space);
        let error = r
            .add(&Chorded { chord: space, tool })
            .expect_err("plain Space is refused");
        assert_eq!(error.code, "command.chord", "tool: {tool}");
        assert_eq!(error.get("taken"), Some("view.hand"), "tool: {tool}");

        let mut r = Registrar::new();
        r.add(&ViewExtension).expect("View's extension registers");
        let shift = Chord::new(Mods::SHIFT, Key::Space);
        r.add(&Chorded { chord: shift, tool })
            .unwrap_or_else(|error| panic!("Shift+Space registers (tool: {tool}): {error}"));
    }
}
