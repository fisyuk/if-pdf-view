//! what a list picks and how it divides, and the right end
//! that stays where it is while the left side, the arrangement and the window's width change.
//!

use std::sync::{Arc, Mutex};

use ifpdf_view_commands::{
    COVERAGE, Command, CommandId, Icon, NoOutput, NoSettings, PAGE_FIRST, RunContext, Spec,
    SwitchOf, TOOL_PICK, TOOLBAR_PLACE, TOOLBAR_REMOVE, TOOLBAR_RESTORE, ToolbarIcon, ToolbarSlot,
};
use ifpdf_view_extension as wire;
use masonry::core::WindowEvent;
use masonry::dpi::PhysicalSize;
use masonry::kurbo::Rect;
use masonry_testing::assert_render_snapshot;
use serde_json::json;

use super::*;
use crate::app::LEAST;
use crate::frame::TOOLBAR_ROW;
use crate::shell::{SwitchShown, ToolbarItem};
use crate::testing::{Bench, data, rect};
use crate::{
    App, Attendant, Attending, Error, Extension, Identity, Invocation, Registrar, Turn, WindowId,
};

/// What an entry is named by in a list, its count as `count`.
fn name_of(entry: &ToolbarEntry) -> String {
    let name = match entry {
        ToolbarEntry::Button(item)
            if [TOOL_PICK, CHECK_PICK]
                .iter()
                .any(|id| id.as_str() == item.run.id) =>
        {
            item.run.settings["id"].as_str().expect("the tool's id")
        }
        ToolbarEntry::Button(item) => &item.run.id,
        ToolbarEntry::Units(_) => "units",
        ToolbarEntry::Zoom => "zoom",
        ToolbarEntry::Page => "page",
        ToolbarEntry::Count(_) => "count",
        ToolbarEntry::Name(name) => name,
    };
    name.to_string()
}

fn list(left: &[&str], right: &[&str]) -> ToolbarList {
    let side = |ids: &[&str]| ids.iter().map(|id| (*id).into()).collect();
    ToolbarList {
        left: side(left),
        right: side(right),
        off: Vec::new(),
    }
}

/// a divider counts between two that are there, a switch stands whole at the first of its names, the
/// page with its count, a tool by its own id; what nobody names is not there.
#[test]
fn a_list_picks_and_divides() {
    let button = |id: &str, settings, switch: Option<SwitchOf>| {
        let item = ToolbarItem {
            icon: Icon("M0 0H1"),
            title: id.to_string(),
            tooltip: id.to_string(),
            run: Invocation {
                id: id.to_string(),
                settings,
            },
            twice: None,
            current: false,
            enabled: true,
            word: None,
            switch: switch.map(|of| SwitchShown {
                of,
                name: "Views".to_string(),
            }),
            rank: 0,
        };
        ToolbarEntry::Button(item)
    };
    let of = Some(SwitchOf {
        owner: "acme",
        name: "acme-views",
    });
    let place = ToolbarPlace::new(1, 3).apart().yields(2);
    let given = [
        ToolbarEntry::Name("Navigate".to_string()),
        button("acme.open", json!({}), None),
        button(TOOL_PICK.as_str(), json!({ "id": "acme.hand" }), None),
        ToolbarEntry::Zoom,
        ToolbarEntry::Page,
        ToolbarEntry::Count("of 3".to_string()),
        button("acme.draft", json!({ "on": true }), of),
        button("acme.proof", json!({ "on": true }), of),
        button("acme.plain", json!({}), None),
        button("acme.last", json!({}), None),
    ];
    let given = given.map(|entry| (place, entry)).into();
    let list = [
        "divider",
        "acme.open",
        "divider",
        "acme.absent",
        "divider",
        "acme.hand",
        "page",
        "acme.proof",
        "divider",
        "space",
        "acme.draft",
        "divider",
        "acme.last",
        "divider",
        "zoom",
    ];
    let (laid, spaces) = laid(&list.map(str::to_string), given);
    let laid: Vec<_> = (laid.iter())
        .map(|(place, entry)| (name_of(entry), place.group, place.yields))
        .collect();
    let laid: Vec<_> = (laid.iter())
        .map(|(name, group, yields)| (name.as_str(), *group, *yields))
        .collect();
    assert_eq!(
        laid,
        [
            ("acme.open", 0, 2),
            ("acme.hand", 1, 2),
            ("page", 1, 2),
            ("count", 1, 2),
            ("acme.draft", 1, 2),
            ("acme.proof", 1, 2),
            ("acme.last", 0, 0),
            ("zoom", 1, 0),
        ]
    );
    assert_eq!(spaces, [6]);
}

/// The switch of the module, at the right edge in three of the four lists.
const SWITCH: [&str; 2] = ["acme.sheet", "acme.parts"];
/// The arrangements of the three lists after the first.
const ARRANGED: [&str; 3] = ["acme.short", "acme.alone", "acme.left"];

/// A module with a switch of two long words, three arrangements and an attendant that says which one is
/// in effect, as the test puts it down.
#[derive(Clone, Default)]
struct Acme(Arc<Mutex<Option<(WindowId, &'static str)>>>);

impl wire::Guest for Acme {
    fn declare(&self) -> wire::Declaration {
        let command = |(rank, id): (usize, &str)| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({
                "type": "object", "properties": { "on": { "type": "boolean" } }
            }),
            output: json!({ "type": "object" }),
            menu: Some(wire::MenuPlace::mine(wire::Menu::Tools)),
            toolbar: Some(wire::Button {
                place: wire::ToolbarPlace {
                    group: 1,
                    order: 0,
                    apart: false,
                    yields: 0,
                },
                icon: wire::Icon("M5 5H19V19H5Z".to_string()),
                words: true,
                switch: Some(wire::SwitchPlace {
                    name: "acme-name".to_string(),
                    rank: u8::try_from(rank).expect("two"),
                }),
            }),
            ..Default::default()
        };
        let arrangement = |id: &str| wire::ArrangementDecl {
            id: id.to_string(),
            hidden: Vec::new(),
        };
        wire::Declaration {
            about: wire::About {
                id: "acme".to_string(),
                name: "acme-name".to_string(),
                about: "acme-name".to_string(),
                ..Default::default()
            },
            commands: SWITCH.into_iter().enumerate().map(command).collect(),
            checked: SWITCH.map(str::to_string).into(),
            arrangements: ARRANGED.map(arrangement).into(),
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "acme-name = Acme\ncommand-acme-sheet = The Whole Sheet\n\
                      command-acme-parts = Parts Side by Side\n"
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
        Ok(match request {
            wire::Request::Checked { command, .. } => wire::Response::Checked(command == SWITCH[0]),
            _ => wire::Response::Done,
        })
    }
}

impl Attendant for Acme {
    fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
        if let Some((window, word)) = self.0.lock().expect("whole").take() {
            cx.arrange(window, (!word.is_empty()).then_some(word));
        }
        Turn::default()
    }
}

impl Extension for Acme {
    fn name(&self) -> &'static str {
        "acme-module"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let (guest, attendant) = (self.clone(), self.clone());
        r.guest_module_with(
            Arc::new(move || Box::new(guest.clone())),
            Box::new(move |r| r.attendant(Box::new(attendant))),
        )
    }
}

/// What stands on the toolbar, a button of a switch as any other: its name, whether it is shown, and
/// where it is.
pub(crate) fn row(bench: &Bench) -> Vec<(String, bool, Rect)> {
    let children = bench.harness.get_widget(TOOLBAR_ROW).children();
    let widgets = (children.into_iter()).flat_map(|child| match child.short_type_name() {
        "Switch" => child.children(),
        _ => std::iter::once(child).collect(),
    });
    let places = widgets.map(|child| (!child.ctx().is_stashed(), rect(bench, child.id())));
    (data(bench).toolbar.iter().zip(places))
        .map(|((_, entry), (shown, at))| (name_of(entry), shown, at))
        .collect()
}

/// the same right end stands at the same spot in the same form in every arrangement, whatever stands
/// before it; the left side gives way from its end, and nothing overlaps or runs over the edge.
#[test]
fn the_right_end_stays() {
    let acme = Acme::default();
    let identity = Identity::new("acme-proof", "Acme Proof", "1.0.0");
    let app = (App::new(identity).extension(acme.clone())).expect("the module registers");
    // All of View's own, as the toolbar has them without a list.
    let registrar = app.registrar();
    let commands = (registrar.registry().specs())
        .filter_map(|spec| Some((spec.toolbar?.0, spec.id.as_str())))
        .filter(|(_, id)| !SWITCH.contains(id));
    let tools = (registrar.tools()).filter_map(|(_, tool)| Some((tool.toolbar?, tool.id)));
    let mut all: Vec<_> = commands.chain(tools).collect();
    all.push((ifpdf_view_commands::ZOOM_FIELD, ToolbarList::ZOOM));
    all.sort_by_key(|(place, _)| (place.group, place.order));
    let long: Vec<&str> = all.iter().map(|(_, id)| *id).collect();
    let short = ["file.open", ToolbarList::DIVIDER, ToolbarList::ZOOM];
    let end = [ToolbarList::UNITS, ToolbarList::DIVIDER, SWITCH[0]];
    let app = (app.toolbar(list(&long, &end)))
        .toolbar_in(ARRANGED[0], list(&short, &end))
        .toolbar_in(ARRANGED[1], list(&short, &SWITCH[1..]))
        .toolbar_in(ARRANGED[2], list(&[&long[..], &end].concat(), &[]));
    let mut bench = Bench::new(app, (1200, 464), 1.0);
    assert_render_snapshot!(bench.harness, "toolbar_3_list");

    let of = |row: &[(String, bool, Rect)], id: &str| -> Rect {
        let (_, shown, at) = row.iter().find(|(name, ..)| name == id).expect("its place");
        assert!(shown, "{id} has gone");
        *at
    };
    let whole = row(&bench);
    let switch = of(&whole, SWITCH[1]).x1 - of(&whole, SWITCH[0]).x0;
    let units = of(&whole, "units").width();
    let least = LEAST.width;
    // Between the switch alone and the units before it, by two fifths of the toolbar.
    let middle = ((switch + 32.0) / 0.4).round();
    assert!(switch > least * 0.4, "{switch} fits the least window");
    assert!(units > 32.0, "{units}: the units fit too");
    for width in [1200.0, middle, least] {
        let size = PhysicalSize::new(width as u32, 464);
        (bench.harness).process_window_event(WindowEvent::Resize(size));
        let rows = ["", ARRANGED[0], ARRANGED[1], ARRANGED[2]].map(|word| {
            *acme.0.lock().expect("whole") = Some((bench.window(), word));
            bench.settle();
            row(&bench)
        });
        for (at, row) in rows.iter().enumerate() {
            let case = format!("list {} at {width}", at + 1);
            let mut end = 0.0;
            for (name, _, at) in row.iter().filter(|(_, shown, _)| *shown) {
                assert!(at.x0 >= end + 4.0, "{case}: {name} at {at}, over {end}");
                end = at.x1;
            }
            assert!(end + 4.0 <= width, "{case}: ends at {end}");
            let gone = row.iter().any(|(_, shown, _)| !shown);
            let narrow = [0, 3].contains(&at) && width < 1200.0;
            assert_eq!(gone, narrow, "{case}: {row:?}");
        }
        for id in SWITCH {
            let at = [0, 1, 2].map(|list| of(&rows[list], id));
            assert_eq!(at, [at[0]; 3], "{id} at {width}");
            assert_eq!(at[0].width() > 32.0, width > least, "{id} at {width}");
        }
        assert_eq!(of(&rows[0], "units"), of(&rows[1], "units"), "at {width}");
        if width == least {
            // Of the left side's that no step of every toolbar takes, the end has gone.
            let goes = |name: &str| {
                all.iter()
                    .any(|(place, id)| *id == name && place.yields > 0)
            };
            for (list, right) in [(&rows[0], 3), (&rows[3], 0)] {
                let left = &list[..list.len() - right];
                let left: Vec<_> = (left.iter().filter(|(name, ..)| !goes(name)))
                    .map(|(_, shown, _)| *shown)
                    .collect();
                assert!(left.is_sorted_by(|one, next| one >= next), "{list:?}");
                assert_eq!((left.first(), left.last()), (Some(&true), Some(&false)));
            }
        }
    }
}

/// One more button of the module's switch, after its own two.
struct One(&'static str, u8);

const MORE: [&str; 2] = ["acme.two", "acme.three"];

impl Command for One {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        let of = SwitchOf {
            owner: "acme",
            name: "acme-name",
        };
        Spec::new(CommandId::new(self.0))
            .toolbar(ToolbarPlace::new(1, 0), Icon("M5 5H19"))
            .one_of(of, self.1)
    }

    fn run(&self, _: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        Ok(NoOutput {})
    }
}

impl Extension for One {
    fn name(&self) -> &'static str {
        self.0
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.command(One(self.0, self.1))
    }
}

/// The toolbar of the window: its entries by name but the names of groups, and the places of its
/// dividers, each the number of entries before it. Where a list says it, a divider is a group; on the
/// usual toolbar also where a button stands apart.
fn drawn(bench: &Bench) -> (Vec<String>, Vec<usize>) {
    let toolbar = data(bench).toolbar.into_iter();
    let toolbar: Vec<_> = toolbar
        .filter(|(_, entry)| !matches!(entry, ToolbarEntry::Name(_)))
        .collect();
    let divided = toolbar.windows(2).enumerate().filter(|(_, two)| {
        let (one, next) = (&two[0].0, &two[1].0);
        one.group != next.group || next.apart
    });
    let divided = divided.map(|(at, _)| at + 1).collect();
    (
        toolbar.iter().map(|(_, entry)| name_of(entry)).collect(),
        divided,
    )
}

/// the usual toolbar written down as a list, by a divider put on and taken off, has the buttons and
/// the dividers it had; so has one with a switch whose first buttons are off with their module. With one
/// button of it left the switch is on the toolbar no more, and the tab has no row of it.
#[test]
fn the_usual_toolbar_written_down_is_the_same() {
    let write = |bench: &mut Bench| {
        let usual = drawn(bench);
        assert!(!bench.session().toolbar_rows().own);
        bench.run(TOOLBAR_PLACE.as_str(), json!({ "row": "divider", "to": 1 }));
        bench.run(TOOLBAR_REMOVE.as_str(), json!({ "row": "divider:0" }));
        assert!(bench.session().toolbar_rows().own, "nothing is written");
        assert_eq!(drawn(bench), usual);
        usual
    };
    let switch = |names: Vec<String>| -> Vec<String> {
        let own = |name: &String| SWITCH.iter().chain(&MORE).any(|id| id == name);
        names.into_iter().filter(own).collect()
    };
    // The switch's buttons without the module's; the name its row has then.
    for (more, named) in [(&MORE[..], &MORE[..1]), (&MORE[..1], &[])] {
        let app = App::new(Identity::new("acme-proof", "Acme Proof", "1.0.0"));
        let mut app = (app.extension(Acme::default())).expect("the module registers");
        for (rank, id) in (2..).zip(more) {
            app = (app.extension(One(id, rank))).expect("the button registers");
        }
        let mut bench = Bench::new(app, (1200, 464), 1.0);
        let (names, dividers) = write(&mut bench);
        assert!(dividers.len() > 1, "{dividers:?}");
        assert_eq!(switch(names), [&SWITCH[..], more].concat());

        bench.run("app.extension", json!({ "id": "acme", "on": false }));
        bench.run(TOOLBAR_RESTORE.as_str(), json!({}));
        let (names, _) = write(&mut bench);
        let left = if named.is_empty() { &[] } else { more };
        assert_eq!(switch(names), left);
        let rows = bench.session().toolbar_rows();
        let keys = |rows: Vec<ifpdf_view_commands::ToolbarRow>| {
            switch(rows.into_iter().map(|row| row.key).collect())
        };
        assert_eq!(
            [keys(rows.shown), keys(rows.off)],
            [named.to_vec(), Vec::new()]
        );
    }
}

/// what a person puts on stands in every window, in one opened later and after the settings are
/// written and read, the units at the edge; its button of a quality control tool works as the palette's;
/// Restore brings back the usual toolbar whole.
#[test]
fn a_persons_toolbar_is_every_window_s() {
    let app = App::new(Identity::new("acme-proof", "Acme Proof", "1.0.0"));
    let tools: Vec<_> = app.registrar().tools().map(|(_, tool)| tool.id).collect();
    let mut bench = Bench::new(app, (1200, 464), 1.0);
    // One that no quality control tool stands for.
    let icon = |id: &str| bench.session().toolbar_icon(id);
    let held = |id: &&str| matches!(icon(id), None | Some(ToolbarIcon::Check(..)));
    let tool = tools
        .into_iter()
        .find(|id| !held(id))
        .expect("a tool without a button");
    let usual = data(&bench).toolbar;
    let first = bench.window();
    let second = bench.new_window();
    let end = [COVERAGE, tool, PAGE_FIRST.as_str(), "space", "units"];
    for id in end {
        bench.run(TOOLBAR_PLACE.as_str(), json!({ "row": id }));
    }
    let (names, _) = drawn(&bench);
    let put = [COVERAGE, tool, PAGE_FIRST.as_str(), "units"].map(str::to_string);
    assert!(names.ends_with(&put), "{put:?}: {names:?}");
    assert_eq!(data(&bench).toolbar_spaces, Some(vec![names.len() - 1]));
    let row = row(&bench);
    let (first_button, units) = (row[0].2, row.last().expect("the units").2);
    assert_eq!(units.x1, 1200.0 - first_button.x0, "at the edge");
    bench.go_to(first);
    assert_eq!(drawn(&bench).0, names);

    let pick = json!({ "id": COVERAGE, "on": true });
    let pressed = |bench: &Bench| {
        let toolbar = data(bench).toolbar;
        let mut buttons = toolbar.into_iter().filter_map(|(_, entry)| match entry {
            ToolbarEntry::Button(item) => Some(item),
            _ => None,
        });
        let button = buttons.find(|item| item.run.settings["id"] == COVERAGE);
        button.expect("the button").current
    };
    let by = |bench: &mut Bench| {
        let found = bench.find(CHECK_PICK.as_str(), &pick);
        let button = (found.iter()).find(|at| rect(bench, at.widget()).y0 < 50.0);
        *button.expect("its button on the toolbar")
    };
    assert!(!pressed(&bench));
    let button = by(&mut bench);
    bench.click(button);
    let check = (bench.session().check(first)).map(|check| check.spec().id);
    assert_eq!((check, pressed(&bench)), (Some(COVERAGE), true));

    let kept = bench.session().start_arrangement().to_json();
    let read = ifpdf_view_commands::Arrangement::from_json(&kept).expect("the store reads it");
    bench.shell.session_mut().set_start_arrangement(read);
    let third = bench.new_window();
    assert!(third != first && third != second);
    assert_eq!(drawn(&bench).0, names);

    bench.run(TOOLBAR_RESTORE.as_str(), json!({}));
    for window in [first, second, third] {
        bench.go_to(window);
        let now = data(&bench).toolbar;
        let all = |toolbar: &[(ToolbarPlace, ToolbarEntry)]| -> Vec<String> {
            toolbar.iter().map(|(_, entry)| name_of(entry)).collect()
        };
        assert_eq!(all(&now), all(&usual), "{window:?}");
    }
}

/// A person's own toolbar as it looks: a quality control tool pressed, a button in the middle between two
/// spaces, the units at the edge.
#[test]
fn a_persons_toolbar_as_it_looks() {
    let usual = ToolbarList {
        left: vec![
            ToolbarSlot::fixed("file.open"),
            ToolbarList::DIVIDER.into(),
            "view.hand".into(),
            "view.magnifier".into(),
            ToolbarList::ZOOM.into(),
        ],
        right: Vec::new(),
        off: Vec::new(),
    };
    let app = App::new(Identity::new("acme-proof", "Acme Proof", "1.0.0")).toolbar(usual);
    let mut bench = Bench::new(app, (1200, 464), 1.0);
    let middle = ["divider", COVERAGE, "space", "view.turn.clockwise", "space"];
    for id in middle.into_iter().chain(["units"]) {
        bench.run(TOOLBAR_PLACE.as_str(), json!({ "row": id }));
    }
    bench.run(CHECK_PICK.as_str(), json!({ "id": COVERAGE, "on": true }));
    assert_render_snapshot!(bench.harness, "toolbar_4_own");
}
