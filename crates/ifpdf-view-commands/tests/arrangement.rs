//! The arrangement of a window's frame: visible sections, the merge with today's panels and the
//! stored form.

use std::sync::Arc;

use ifpdf_view_commands::jobs::Jobs;
use ifpdf_view_commands::{
    Arrangement, Content, Error, Extension, Holding, Icon, Panel, PanelContext, PanelSpec,
    PanelView, Registrar, RunContext, SectionState, Session, ViewExtension, visible_sections,
};
use serde_json::{Value, json};

fn state(id: &str) -> SectionState {
    SectionState {
        id: id.to_string(),
        open: true,
        folded: false,
        full: false,
    }
}

fn ids(sections: &[SectionState]) -> Vec<&str> {
    sections.iter().map(|section| section.id.as_str()).collect()
}

/// sections follow the tool, keep the user's order and stay closed when the user closed
/// them.
#[test]
fn visible_sections_follow_the_tool_and_the_order() {
    let panels = [
        PanelSpec::side("test.a"),
        PanelSpec::side("test.b").when(PanelContext::Tool("test.t1")),
        PanelSpec::side("test.d"),
    ];
    let mut a = Arrangement::defaults(&panels);
    a.sections = vec![state("test.d"), state("test.a"), state("test.b")];
    let shown = |a: &Arrangement, tool: &str| -> Vec<&str> {
        visible_sections(a, &panels, Holding::tool(tool))
            .iter()
            .map(|spec| spec.id)
            .collect()
    };
    assert_eq!(shown(&a, "view.hand"), ["test.d", "test.a"]);
    assert_eq!(shown(&a, "test.t1"), ["test.d", "test.a", "test.b"]);
    a.sections[2].open = false;
    assert_eq!(
        shown(&a, "test.t1"),
        ["test.d", "test.a"],
        "B closed stays closed"
    );
    a.sections[0].folded = true;
    assert_eq!(
        shown(&a, "test.t1"),
        ["test.d", "test.a"],
        "a folded section is listed"
    );
}

/// a stored arrangement merged with today's panels, and the stored form read back.
#[test]
fn stored_arrangements_merge_and_read_back() {
    let panels = [
        PanelSpec::side("test.a"),
        PanelSpec::side("test.b"),
        PanelSpec::side("test.c"),
    ];
    let mut folded = state("test.c");
    folded.folded = true;
    let stored = Arrangement {
        drawer: Some("test.gone".to_string()),
        side_width: 9000.0,
        sections: vec![state("test.x"), folded, state("test.a")],
        ..Arrangement::defaults(&[])
    };
    let merged = stored.merge(&panels);
    assert_eq!(
        ids(&merged.sections),
        ["test.x", "test.b", "test.c", "test.a"],
        "a new section stands before the one registered after it"
    );
    let last = Arrangement {
        sections: vec![state("test.x"), state("test.b"), state("test.a")],
        ..Arrangement::defaults(&[])
    };
    assert_eq!(
        ids(&last.merge(&panels).sections),
        ["test.x", "test.b", "test.a", "test.c"],
        "with none registered after it, at the end"
    );
    assert_eq!(merged.section("test.b"), Some(&state("test.b")));
    assert!(merged.section("test.c").is_some_and(|c| c.folded));
    assert_eq!(merged.drawer, None);
    assert_eq!(merged.side_width, 480.0);

    let text = merged.to_json();
    assert_eq!(Arrangement::from_json(&text), Ok(merged));
    let second = text.replacen("\"version\": 1", "\"version\": 2", 1);
    assert_ne!(second, text);
    for broken in [second.as_str(), &text[..text.len() / 2]] {
        let error = Arrangement::from_json(broken).expect_err("refused");
        assert_eq!(error.code, "arrangement.read");
    }
}

/// the form a build from before the move wrote, with the user's order:
/// Layers folded, Document full, Inks and Fonts after them, the drawer Quality Control open.
/// Against View's panels of today the Navigator and Quality Control, sections new to it, stand
/// first in their own order, Layers stays folded and before Inks, Document is full, no drawer is open; written and read back it is the
/// same. With no `prepare` in it, "Prepare on Open" reads off.
#[test]
fn a_form_from_before_the_move_is_read() {
    let stored = r#"{
      "version": 1, "toolbar": true, "side": true, "drawer": "view.quality",
      "drawer_width": 240.0, "side_width": 280.0,
      "sections": [
        { "id": "view.layers", "open": true, "folded": true, "full": false },
        { "id": "view.document", "open": true, "folded": false, "full": true },
        { "id": "view.inks", "open": true, "folded": false, "full": false },
        { "id": "view.fonts", "open": true, "folded": false, "full": false }
      ],
      "meter_dpi": 300, "coverage_limit": 300, "keep_logs": true, "smoothing": true,
      "smoothing_grid": 4, "language": "en", "tile_memory_mib": 1024, "tile_disk_gib": 4,
      "debug_panel": false, "choices_only": true
    }"#;
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).unwrap();
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    registrar.give_points(&mut session).unwrap();
    let merged = Arrangement::from_json(stored)
        .expect("the stored form reads")
        .merge(session.panels());
    let shown: Vec<&str> = visible_sections(&merged, session.panels(), Holding::tool("view.hand"))
        .iter()
        .map(|spec| spec.id)
        .collect();
    assert_eq!(
        shown,
        ["view.navigator", "view.quality", "view.layers", "view.inks"]
    );
    assert!(merged.section("view.layers").is_some_and(|s| s.folded));
    assert!(merged.section("view.document").is_some_and(|s| s.full));
    assert_eq!(merged.drawer, None);
    assert!(
        !merged.prepare,
        "Prepare on Open is off in a form without it"
    );
    let again = Arrangement::from_json(&merged.to_json()).expect("it reads back");
    assert_eq!(again.merge(session.panels()), merged);

    // A stored `false`, as an earlier View wrote a choice of Off, still reads off.
    let chosen = stored.replace(r#""version": 1,"#, r#""version": 1, "prepare": false,"#);
    assert_ne!(chosen, stored);
    assert!(!Arrangement::from_json(&chosen).expect("it reads").prepare);
}

/// a store as an earlier View wrote it, with the section, the
/// drawer, the switches, the entries and the old keys of tools that have left View, is read whole:
/// the user's own settings are kept, no drawer is open, and the store written again still holds the
/// unknown ids, for an extension that has them, and none of the three old keys.
#[test]
fn a_store_that_names_the_tools_that_left_is_read() {
    let stored = r#"{
      "version": 1, "toolbar": true, "side": true, "drawer": "view.structure",
      "drawer_width": 240.0, "side_width": 333.0,
      "sections": [
        { "id": "view.fold", "open": true, "folded": true, "full": false },
        { "id": "view.quality", "open": true, "folded": false, "full": false },
        { "id": "view.inks", "open": true, "folded": false, "full": false }
      ],
      "meter_dpi": 600, "coverage_limit": 300, "keep_logs": true, "smoothing": true,
      "smoothing_grid": 4, "language": "ru", "tile_memory_mib": 1024, "tile_disk_gib": 4,
      "debug_panel": false, "choices_only": true, "choices_only_all": true,
      "braille_page": true, "braille_popups": false, "braille_language": "de",
      "extension_settings": {
        "view.hybrid": { "outlines": true },
        "view.braille": { "page": true, "popups": false, "language": "de" }
      },
      "extensions": {
        "view.structure": false, "view.fold": false, "view.cad": false,
        "view.hybrid": false, "view.braille": false
      }
    }"#;
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).unwrap();
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    registrar.give_points(&mut session).unwrap();
    let merged = Arrangement::from_json(stored)
        .expect("the store reads")
        .merge(session.panels());
    assert_eq!(merged.drawer, None, "a drawer nobody has");
    let own = (merged.side_width, merged.meter_ppi, merged.language.clone());
    let kept = (333.0, 600, "ru".to_string());
    assert_eq!(own, kept, "the user's own settings");

    let before: Value = serde_json::from_str(stored).unwrap();
    let written: Value = serde_json::from_str(&merged.to_json()).unwrap();
    assert!(merged.section("view.fold").is_some_and(|s| s.folded));
    for key in ["extensions", "extension_settings"] {
        assert_eq!(written[key], before[key], "{key}: kept for who has them");
    }
    for key in ["braille_page", "braille_popups", "braille_language"] {
        assert!(written.get(key).is_none(), "{key}: written again");
    }
}


struct Full;

impl Panel for Full {
    fn spec(&self) -> PanelSpec {
        PanelSpec::drawer("test.full", Icon::NONE).with_full_mode()
    }

    fn content(&self, _cx: &PanelView<'_>) -> Content {
        Content::List(Vec::new())
    }
}

struct FullExtension;

impl Extension for FullExtension {
    fn name(&self) -> &'static str {
        "test"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        r.panel(Box::new(Full))
    }
}




#[test]
fn the_full_mode_is_kept_with_the_arrangement() {
    let mut registrar = Registrar::new();
    registrar
        .add(&ViewExtension)
        .expect("View's extension registers");
    registrar
        .add(&FullExtension)
        .expect("the test's extension registers");
    let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
    registrar
        .give_points(&mut session)
        .expect("View's points hold");
    let jobs = Jobs::new(1, None);
    let window = session.open_window();
    let run = |session: &mut Session, id: &str, settings: serde_json::Value| {
        let mut cx = RunContext::new(session, Some(window), &jobs);
        registrar.registry().run_json(&mut cx, id, settings)
    };
    let full = |a: &Arrangement| a.section("test.full").is_some_and(|s| s.full);
    run(
        &mut session,
        "window.section.full",
        json!({ "id": "test.full" }),
    )
    .expect("the drawer has a full mode");
    let arranged = session.arrangement(window).expect("a frame").clone();
    assert!(full(&arranged));

    let text = arranged.to_json();
    let read = Arrangement::from_json(&text).expect("the stored form reads");
    assert!(full(&read));
    assert!(full(&read.merge(session.panels())));
    let older = text
        .replace(",\n      \"full\": true", "")
        .replace(",\n      \"full\": false", "");
    assert!(!older.contains("\"full\""), "{older}");
    let older = Arrangement::from_json(&older).expect("the first stored form reads");
    assert!(!full(&older));

    let error = run(
        &mut session,
        "window.section.full",
        json!({ "id": "view.inks" }),
    )
    .expect_err("Inks has no full mode");
    assert_eq!(error.code, "panel.unknown");
    run(&mut session, "window.arrangement.reset", json!({})).expect("the reset runs");
    assert!(!full(session.arrangement(window).expect("a frame")));
}
