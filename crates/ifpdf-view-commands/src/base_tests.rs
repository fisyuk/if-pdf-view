//! What a program without a document has of View's own commands, with an extension of its own, Acme's
//! garden; and that each option of View's
//! settings is taken.

use std::collections::BTreeSet;
use std::sync::Arc;

use ifpdf_view_extension as wire;
use serde_json::json;

use super::{BASE, Base};
use crate::jobs::Jobs;
use crate::registry::{Command, NoOutput, NoSettings, Spec};
use crate::session::key_sets::KEYS_SET;
use crate::updates::UpdateCommands;
use crate::{
    Chord, CommandId, Content, Error, Invocation, Key, Mods, Platform, Registrar, RunContext,
    Session, SettingsTab, TOOLBAR_PLACE, ViewExtension,
};

const PLANT: CommandId = CommandId::new("garden.plant");
const TAB: SettingsTab = SettingsTab::Module("garden.settings");

struct Garden;

impl wire::Guest for Garden {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: "garden".to_string(),
                name: "garden-name".to_string(),
                ..Default::default()
            },
            settings_tabs: vec![wire::SettingsTabDecl {
                id: TAB.id().to_string(),
                title: "garden-name".to_string(),
                place: wire::SettingsPlace::Tab,
            }],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "garden-name = Garden\ncommand-garden-plant = Plant\ncommand-garden-shears = Shears\n".to_string(),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let button = || wire::Content::Setting {
            label: wire::Text::Key("garden-name".to_string()),
            control: Box::new(wire::Content::Button {
                label: wire::Text::Key("garden-name".to_string()),
                run: wire::Invocation {
                    id: PLANT.as_str().to_string(),
                    settings: json!({}),
                },
                enabled: true,
                tip: None,
            }),
            note: None,
        };
        Ok(match request {
            wire::Request::SettingsTab { .. } => wire::Response::Content(Some(button())),
            _ => wire::Response::Done,
        })
    }
}

/// On the chord View opens a file with.
struct Plant;

impl Command for Plant {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(PLANT).chord(Chord::new(Mods::PRIMARY, Key::O))
    }

    fn run(&self, _: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        Ok(NoOutput {})
    }
}

fn with_garden(r: &mut Registrar) {
    let own = Box::new(|r: &mut Registrar| r.command(Plant));
    (r.guest_module_with(Arc::new(|| Box::new(Garden)), own)).expect("the garden registers");
}

fn session(r: &Registrar) -> Session {
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    r.give_points(&mut session).expect("the points hold");
    session
}

/// of View's own there are the commands of the list, each once, and nothing beside them; the
/// chord of one left out is free.
#[test]
fn the_base_has_the_commands_of_its_list_alone() {
    let mut r = Registrar::new();
    r.add(&Base).expect("the base registers");
    let ids: Vec<_> = r.registry().specs().map(|spec| spec.id.as_str()).collect();
    let listed: BTreeSet<_> = BASE.iter().map(CommandId::as_str).collect();
    assert_eq!(ids.iter().copied().collect::<BTreeSet<_>>(), listed);
    assert_eq!(ids.len(), BASE.len());
    assert_eq!(
        (r.tools().count(), r.checks().count(), r.panels().count()),
        (0, 0, 0)
    );
    assert!(r.guests().is_empty());

    with_garden(&mut r);
    let open = r.registry().by_chord(Chord::new(Mods::PRIMARY, Key::O));
    assert_eq!(open.map(|spec| spec.id), Some(PLANT));
}




#[test]
fn a_row_of_the_settings_stands_where_its_command_is_registered() {
    let mut r = Registrar::new();
    r.add(&Base).expect("the base registers");
    with_garden(&mut r);
    let base = session(&r);
    let tabs: Vec<_> = base
        .settings_tabs()
        .into_iter()
        .map(|(tab, _)| tab)
        .collect();
    let own = [SettingsTab::View, SettingsTab::Controls, SettingsTab::Log];
    assert_eq!(tabs, [&own[..], &[TAB]].concat());
    let run = |tab| {
        let content = format!("{:?}", base.settings_content(tab, None));
        let ids = content.split("Invocation { id: \"").skip(1);
        ids.map(|id| id.split('"').next().unwrap_or_default().to_string())
            .collect::<BTreeSet<_>>()
    };
    let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<BTreeSet<_>>();
    assert_eq!(run(SettingsTab::View), ids(&["app.language"]));
    // The page of the keys is the Window's.
    assert_eq!(run(SettingsTab::Controls), ids(&[]));
    assert_eq!(run(SettingsTab::Log), ids(&["log.keep"]));
    assert_eq!(run(TAB), ids(&[PLANT.as_str()]));
    for tab in SettingsTab::ALL
        .into_iter()
        .filter(|tab| !tabs.contains(tab))
    {
        let content = base.settings_content(tab, None);
        assert_eq!(content, crate::Content::List(Vec::new()), "{tab:?}");
    }

    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View registers");
    let view = session(&r);
    let tabs: Vec<_> = view
        .settings_tabs()
        .into_iter()
        .map(|(tab, _)| tab)
        .collect();
    assert_eq!(tabs[..SettingsTab::ALL.len()], SettingsTab::ALL);
    for tab in SettingsTab::ALL {
        let rows = view.own_rows(tab, None);
        assert!(
            rows.iter().all(|(id, _)| view.registered(id.as_str())),
            "{tab:?}"
        );
        // The pages the Window makes.
        let keys = match tab {
            SettingsTab::Controls => Some(KEYS_SET.as_str()),
            SettingsTab::Toolbar => Some(TOOLBAR_PLACE.as_str()),
            _ => None,
        };
        let by: BTreeSet<_> = rows.iter().map(|(id, _)| id.as_str()).chain(keys).collect();
        let told = tab.commands().iter().map(CommandId::as_str).collect();
        assert_eq!(by, told, "{tab:?}");
    }
}

/// with the base and an extension that declares a button the tab of
/// the toolbar stands after View and its commands run.
#[test]
fn the_base_has_the_toolbar_of_an_extension() {
    struct Shears;

    impl Command for Shears {
        type Settings = NoSettings;
        type Output = NoOutput;

        fn spec(&self) -> Spec {
            let place = crate::ToolbarPlace::new(1, 0);
            Spec::new(CommandId::new("garden.shears")).toolbar(place, crate::Icon("M5 5H19"))
        }

        fn run(&self, _: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
            Ok(NoOutput {})
        }
    }

    let mut r = Registrar::new();
    r.add(&Base).expect("the base registers");
    let own = Box::new(|r: &mut Registrar| r.command(Plant).and_then(|()| r.command(Shears)));
    (r.guest_module_with(Arc::new(|| Box::new(Garden)), own)).expect("the garden registers");
    let mut base = session(&r);
    let tabs = base.settings_tabs().into_iter().map(|(tab, _)| tab);
    let first: Vec<_> = tabs.take(2).collect();
    assert_eq!(first, [SettingsTab::View, SettingsTab::Toolbar]);
    let jobs = Jobs::new(1, None);
    let mut cx = RunContext::new(&mut base, None, &jobs);
    (r.registry())
        .run_json(&mut cx, TOOLBAR_PLACE.as_str(), json!({ "row": "divider" }))
        .expect("the command runs");
    let rows = base.toolbar_rows();
    assert_eq!((rows.own, rows.shown.len()), (true, 2));
}

/// What each row of `tab` with a choice or a checkbox offers, and the place of the one in effect; a
/// checkbox has one option, what a click does, and stands at 0 while it is on.
fn offered(session: &Session, tab: SettingsTab) -> Vec<(String, Vec<Invocation>, Option<usize>)> {
    let Content::List(rows) = session.settings_content(tab, None) else {
        panic!("{tab:?} is no list");
    };
    let row = |row| {
        let Content::Setting { label, control, .. } = row else {
            return None;
        };
        let (options, chosen) = match *control {
            Content::Choice {
                options, chosen, ..
            } => (options.into_iter().map(|(_, run)| run).collect(), chosen),
            Content::Pick {
                options, chosen, ..
            } => (
                options.into_iter().map(|option| option.run).collect(),
                Some(chosen),
            ),
            Content::Toggle { run, on, .. } => (vec![run], on.then_some(0)),
            _ => return None,
        };
        Some((format!("{label:?}"), options, chosen))
    };
    rows.into_iter().filter_map(row).collect()
}

/// each option of each setting is taken by its command, and the row then says that this one is
/// in effect; a click on a checkbox turns it. The system is the one where every choice stands. Left
/// out are the tabs of the printing methods, of the extensions and of the toolbar, whose rows are made by
/// hand.
#[test]
fn each_option_of_a_setting_is_taken_and_then_in_effect() {
    let mut r = Registrar::new();
    r.add(&ViewExtension).expect("View registers");
    r.add(&UpdateCommands).expect("the updates register");
    let mut session = session(&r);
    session.set_platform(Platform::Windows);
    let jobs = Jobs::new(1, None);
    let run = |session: &mut Session, run: &Invocation| {
        let mut cx = RunContext::new(session, None, &jobs);
        (r.registry()
            .run_json(&mut cx, &run.id, run.settings.clone()))
        .unwrap_or_else(|error| panic!("{run:?}: {error}"));
    };
    let by_hand = [
        SettingsTab::Methods,
        SettingsTab::Extensions,
        SettingsTab::Toolbar,
    ];
    let tabs = (SettingsTab::ALL.into_iter())
        .filter(|tab| !by_hand.contains(tab))
        .chain([SettingsTab::Updates]);
    for tab in tabs {
        let rows = offered(&session, tab);
        assert!(!rows.is_empty(), "{tab:?} has no choice");
        for (at, (label, options, chosen)) in rows.iter().enumerate() {
            let now = |session: &Session| offered(session, tab)[at].2;
            if let [_] = options[..] {
                for _ in 0..2 {
                    let before = now(&session);
                    let click = offered(&session, tab)[at].1[0].clone();
                    run(&mut session, &click);
                    assert_ne!(now(&session), before, "{label}: {click:?}");
                }
                continue;
            }
            assert!(chosen.is_some(), "{label} has none in effect");
            // The first once more, after another one.
            for n in (0..options.len()).chain([0]) {
                run(&mut session, &options[n]);
                assert_eq!(now(&session), Some(n), "{label}: {:?}", options[n]);
            }
        }
    }
}
