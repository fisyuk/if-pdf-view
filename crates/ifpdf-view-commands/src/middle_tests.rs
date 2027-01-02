//! the window of a program without a document, Acme's garden, from
//! the session. Its list is open at the first start, its middle panel stands nowhere else, and what
//! cannot stand in the middle refuses the start.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ifpdf_view_extension as wire;
use serde_json::{Value, json};

use crate::base::Base;
use crate::jobs::Jobs;
use crate::registry::{Command, NoOutput, NoSettings, Spec};
use crate::{
    Attendant, Attending, Closing, CommandId, Content, Error, News, Registrar, RunContext, Session,
    Text, Turn, WindowId,
};

const PLOT: &str = "garden.plot";
const NOTES: &str = "garden.notes";
const BEDS: &str = "garden.beds";
const PLANT: &str = "garden.plant";

/// The garden; with what makes its plot no middle, and whether it answers wrong there.
#[derive(Clone, Default)]
struct Garden {
    window: bool,
    format: bool,
    wrong: bool,
}

impl wire::Guest for Garden {
    fn declare(&self) -> wire::Declaration {
        let face = wire::PanelFace::default;
        // The place where one works comes before the list.
        let panels = [
            (PLOT, wire::PanelPlace::Work(face())),
            (NOTES, wire::PanelPlace::Work(face())),
            (BEDS, wire::PanelPlace::Source(face())),
            (PLANT, wire::PanelPlace::Detail(face())),
        ];
        let own = (self.window).then(|| wire::OwnWindow {
            command: "garden.open".to_string(),
        });
        let decl = |(id, place)| wire::PanelDecl {
            window: own.clone().filter(|_| id == PLOT),
            ..wire::PanelDecl::new(id, place)
        };
        let format = wire::FormatDecl {
            id: "garden.seeds".to_string(),
            name: "garden-name".to_string(),
            extensions: vec!["seeds".to_string()],
            starts: Vec::new(),
            gives: wire::Gives::Pages,
            turns: false,
        };
        wire::Declaration {
            about: wire::About {
                id: "garden".to_string(),
                name: "garden-name".to_string(),
                ..Default::default()
            },
            panels: panels.into_iter().map(decl).collect(),
            formats: self.format.then_some(format).into_iter().collect(),
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "garden-name = Garden\npanel-garden-plot = Plot\npanel-garden-notes = Notes\n\
                      panel-garden-beds = Beds\npanel-garden-plant = Plant\n\
                      command-garden-open = Open\n"
                    .to_string(),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let title = wire::Text::Plain("Plot 1".to_string());
        Ok(match request {
            wire::Request::Window { .. } if !self.wrong => {
                wire::Response::Window(Box::new(wire::WindowContent::new(title)))
            }
            _ => wire::Response::Done,
        })
    }
}

/// What would open the plot in a window of its own.
struct Open;

impl Command for Open {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new("garden.open"))
    }

    fn run(&self, _: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        Ok(NoOutput {})
    }
}

/// What the garden's attendant hears of windows of their own and of their closing, and its draft.
#[derive(Clone, Default)]
struct Heard(Arc<Mutex<Vec<News>>>, Arc<Mutex<Draft>>);

#[derive(Default)]
struct Draft {
    /// Something is not put away.
    waits: bool,
    /// The window it says at its next turn that stays.
    stays: Option<WindowId>,
    panics: bool,
}

impl Attendant for Heard {
    fn news(&mut self, _: &mut Attending<'_>, news: News) {
        if matches!(news, News::PanelWindow { .. } | News::Closing { .. }) {
            self.0.lock().expect("heard").push(news);
        }
    }

    fn closing(&self, _: WindowId) -> Closing {
        match self.draft().waits {
            true => Closing::Wait,
            false => Closing::Go,
        }
    }

    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        if let Some(window) = self.draft().stays.take() {
            cx.stay(window);
        }
        let panics = self.draft().panics;
        assert!(!panics, "the garden's turn panics");
        Turn::default()
    }
}

impl Heard {
    fn take(&self) -> Vec<News> {
        std::mem::take(&mut *self.0.lock().expect("heard"))
    }

    fn draft(&self) -> MutexGuard<'_, Draft> {
        self.1.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Bench {
    r: Registrar,
    session: Session,
    jobs: Jobs,
    heard: Heard,
}

impl Bench {
    fn new(garden: Garden, middle: &str) -> Result<Bench, Error> {
        Bench::made(garden, Some(middle))
    }

    fn made(garden: Garden, middle: Option<&str>) -> Result<Bench, Error> {
        let heard = Heard::default();
        let mut r = Registrar::new();
        r.add(&Base)?;
        middle.map_or(Ok(()), |middle| r.middle(middle))?;
        let attendant = Box::new(heard.clone());
        let window = garden.window;
        let own = Box::new(move |r: &mut Registrar| {
            if window {
                r.command(Open)?;
            }
            r.attendant(attendant)
        });
        r.guest_module_with(Arc::new(move || Box::new(garden.clone())), own)?;
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        r.give_points(&mut session)?;
        let jobs = Jobs::new(1, None);
        Ok(Bench {
            r,
            session,
            jobs,
            heard,
        })
    }

    fn run(&mut self, window: WindowId, id: &str, settings: Value) -> Result<Value, Error> {
        let mut cx = RunContext::new(&mut self.session, Some(window), &self.jobs);
        self.r.registry().run_json(&mut cx, id, settings)
    }

    /// The drawer open at the left and the sections in sight at the right.
    fn sides(&self, window: WindowId) -> (Option<&str>, Vec<&str>) {
        let layout = &self.session.arrangement(window).expect("the window").layout;
        let open = (layout.sections.iter()).filter(|section| layout.side && section.open);
        (
            layout.drawer.as_deref(),
            open.map(|section| section.id.as_str()).collect(),
        )
    }
}

/// The list and the chosen thing are in sight at the first start, whichever panel registered first;
/// the list closed stays closed in what is kept, and Reset Arrangement opens it again.
#[test]
fn the_list_is_open_until_it_is_closed() {
    let mut bench = Bench::new(Garden::default(), PLOT).expect("it starts");
    let window = bench.session.open_window();
    let first = (Some(BEDS), vec![PLANT]);
    assert_eq!(bench.sides(window), first);

    let close = json!({ "id": BEDS, "open": false });
    (bench.run(window, "window.drawer", close)).expect("the list closes");
    let closed = (None, vec![PLANT]);
    assert_eq!(bench.sides(window), closed);
    let kept = bench.session.arrangement(window).expect("kept").clone();
    let mut next = Bench::new(Garden::default(), PLOT).expect("it starts again");
    next.session.set_start_arrangement(kept);
    let again = next.session.open_window();
    assert_eq!(next.sides(again), closed);

    (bench.run(window, "window.arrangement.reset", json!({}))).expect("the arrangement is reset");
    assert_eq!(bench.sides(window), first);
}

/// The middle panel stands in no list of panels and no layout, and is not shown by its id. For the
/// session it is in a window of its own from the opening of the window to its end, and a stopped one
/// says why.
#[test]
fn the_middle_panel_stands_nowhere_else() {
    let mut bench = Bench::new(Garden::default(), PLOT).expect("it starts");
    let window = bench.session.open_window();
    let all = [NOTES, BEDS, PLANT];
    let offered = bench.session.offered_panels();
    assert_eq!(offered.iter().map(|spec| spec.id).collect::<Vec<_>>(), all);
    let listed = bench.r.panels().map(|(_, panel)| panel.spec().id);
    assert_eq!(listed.collect::<Vec<_>>(), all);
    let layout = bench.session.arrangement(window).expect("the window");
    assert!(!layout.to_json().contains(PLOT));
    let refused = bench.run(window, "panel.show", json!({ "id": PLOT }));
    assert_eq!(refused.unwrap_err().code, "panel.unknown");

    let news = |on| News::PanelWindow {
        window,
        panel: PLOT,
        on,
    };
    assert!(bench.session.panel_window(window, PLOT));
    for heard in [vec![news(true)], Vec::new()] {
        bench.session.poll(&bench.jobs);
        assert_eq!(bench.heard.take(), heard);
    }
    let shown = bench.session.window_content(window, PLOT);
    assert_eq!(shown.title, Text::Plain("Plot 1".to_string()));
    bench.session.close_window(window);
    assert!(!bench.session.panel_window(window, PLOT));
    for heard in [vec![news(false)], Vec::new()] {
        bench.session.poll(&bench.jobs);
        assert_eq!(bench.heard.take(), heard);
    }
    let wrong = Garden {
        wrong: true,
        ..Garden::default()
    };
    let mut bench = Bench::new(wrong, PLOT).expect("it starts");
    let window = bench.session.open_window();
    let stopped = bench.session.window_content(window, PLOT).beside;
    assert!(matches!(stopped, Some(Content::Warning(_))), "{stopped:?}");
}

/// What cannot stand in the middle refuses the start, and so does a second one.
#[test]
fn what_cannot_be_the_middle_refuses_the_start() {
    let code = |garden, middle| {
        let refused = Bench::new(garden, middle)
            .err()
            .expect("the start is refused");
        (refused.code, format!("{:?}", refused.args))
    };
    assert_eq!(code(Garden::default(), "garden.shed").0, "panel.unknown");
    let window = Garden {
        window: true,
        ..Garden::default()
    };
    let format = Garden {
        format: true,
        ..Garden::default()
    };
    for (garden, names) in [(window, PLOT), (format, "Window::files")] {
        let (code, args) = code(garden, PLOT);
        assert_eq!(code, "extension.failed");
        assert!(args.contains(names), "{args}");
    }
    let mut r = Registrar::new();
    r.middle(PLOT).expect("the first");
    assert_eq!(r.middle(BEDS).unwrap_err().code, "point.taken");
}

/// a draft not put away holds the window and the program; its `stay` counts once it has heard of the
/// closing and while that leaving stands. One stopped holds nothing, and no window of View's own is asked
/// about.
#[test]
fn a_draft_holds_the_window() {
    let mut bench = Bench::new(Garden::default(), PLOT).expect("it starts");
    let window = bench.session.open_window();
    bench.session.poll(&bench.jobs);
    bench.heard.take();
    let of = [Some(window), None];
    let held = |bench: &Bench| of.map(|of| bench.session.closing_held(of));
    assert_eq!(held(&bench), [false; 2]);
    bench.heard.draft().waits = true;
    assert_eq!(held(&bench), [true; 2]);

    let stays = |bench: &mut Bench| {
        bench.heard.draft().stays = Some(window);
        bench.session.poll(&bench.jobs);
        bench.session.take_stay(Some(window))
    };
    assert!(!stays(&mut bench), "nothing is being left");
    for of in of {
        bench.session.tell_closing(of);
        assert_eq!(bench.heard.take(), [News::Closing { window }]);
        bench.heard.draft().waits = false;
        assert!(stays(&mut bench), "whatever it answers by then");
        bench.session.closing_over();
        assert!(!stays(&mut bench), "that leaving is over");
        bench.heard.draft().waits = true;
    }

    bench.heard.draft().panics = true;
    bench.session.poll(&bench.jobs);
    assert!(bench.session.extension_stopped("garden"));
    assert_eq!(held(&bench), [false; 2]);

    let mut bench = Bench::made(Garden::default(), None).expect("it starts");
    bench.session.open_window();
    bench.session.poll(&bench.jobs);
    bench.heard.draft().waits = true;
    assert!(!bench.session.closing_held(None), "a window of View's own");
}
