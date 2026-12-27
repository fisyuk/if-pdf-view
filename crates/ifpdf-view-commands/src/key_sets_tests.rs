//! The person's sets of keys.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::jobs::Jobs;
use crate::keys::{Chord, Platform};
use crate::layout::Layout;
use crate::layout::tests::{FRENCH, GERMAN, layout};
use crate::{
    Arrangement, HAND, METER, MINIMIZE, MIRROR, Registrar, RowId, RunContext, Session,
    TURN_CLOCKWISE, ViewExtension, WindowId,
};

struct Bench {
    registrar: Registrar,
    session: Session,
    jobs: Jobs,
    window: WindowId,
}

impl Bench {
    /// View on Linux with `stored` over the settings of a first start.
    fn new(stored: Value) -> Bench {
        Bench::with(stored, Platform::Linux, Layout::default())
    }

    /// The same on `platform` under `layout`.
    fn with(stored: Value, platform: Platform, layout: Layout) -> Bench {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        session.set_platform(platform);
        session.set_layout(layout);
        registrar.give_points(&mut session).expect("the points");
        let mut form = json!(Arrangement::defaults(&[]));
        for (name, value) in stored.as_object().expect("the fields") {
            form[name] = value.clone();
        }
        let form = Arrangement::from_json(&form.to_string()).expect("the start reads it");
        session.set_start_arrangement(form);
        let window = session.open_window();
        Bench {
            registrar,
            session,
            jobs: Jobs::new(1, None),
            window,
        }
    }

    /// Runs a command; its error's code.
    fn run(&mut self, id: &str, settings: Value) -> Result<(), &'static str> {
        let mut cx = RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        let ran = self.registrar.registry().run_json(&mut cx, id, settings);
        ran.map(|_| ()).map_err(|error| error.code)
    }

    fn give(&mut self, row: &RowId, keys: &str, take: bool) -> Result<(), &'static str> {
        let settings = json!({ "row": row, "keys": keys, "take": take });
        self.run("app.keys.give", settings)
    }

    /// What `keys` run: the row's id.
    fn runs(&self, keys: &str) -> Option<&str> {
        let chord = Chord::read(keys).expect("a chord");
        (self.session.shortcuts().by_chord(chord)).map(|row| row.id.id())
    }

    /// The names of the own sets, and the chosen one's.
    fn names(&self) -> (Vec<String>, Option<String>) {
        let sets = self.session.key_sets().into_iter().map(|set| set.name);
        (sets.collect(), self.session.key_set().map(|set| set.name))
    }

    fn stored(&self) -> Value {
        json!(self.session.start_arrangement())
    }
}

/// Test 3: the first change in Standard makes one own set, the next ones change it; the sets are
/// copied, renamed and deleted, Standard never; `take` does not go past a refusal.
#[test]
fn the_sets_of_keys() {
    let mut bench = Bench::new(json!({}));
    let hand = RowId::tool(HAND);
    let stop = RowId::command(crate::DRAW_STOP.as_str());
    for (row, keys) in [(&hand, "Escape"), (&stop, "K"), (&stop, "")] {
        assert_eq!(bench.give(row, keys, true), Err("keys.refused"), "{keys}");
    }
    assert_eq!(
        bench.give(&RowId::tool("no.tool"), "K", true),
        Err("keys.unknown")
    );
    assert_eq!(bench.give(&hand, "Hyper+K", true), Err("keys.unknown"));
    assert_eq!(bench.give(&hand, "Primary+R", false), Err("keys.taken"));
    for (id, settings) in [
        ("app.keys.rename", json!({ "name": "Mine" })),
        ("app.keys.delete", json!({})),
    ] {
        assert_eq!(bench.run(id, settings), Err("keys.ready"));
    }
    assert_eq!(bench.run("app.keys.back", json!({ "row": hand })), Ok(()));
    assert_eq!(bench.names(), (vec![], None), "nothing changed");

    assert_eq!(bench.give(&hand, "H", false), Ok(()));
    assert_eq!(bench.give(&hand, "Primary+R", true), Ok(()));
    let mine = "My Set".to_string();
    assert_eq!(bench.names(), (vec![mine.clone()], Some(mine.clone())));
    assert_eq!(
        (bench.runs("H"), bench.runs("Primary+R")),
        (None, Some(HAND))
    );

    // The copy is chosen and changes alone.
    assert_eq!(bench.run("app.keys.duplicate", json!({})), Ok(()));
    let copy = "My Set 2".to_string();
    assert_eq!(
        bench.names(),
        (vec![mine.clone(), copy.clone()], Some(copy.clone()))
    );
    assert_eq!(bench.run("app.keys.back", json!({ "row": hand })), Ok(()));
    assert_eq!(bench.runs("Primary+R"), Some(TURN_CLOCKWISE.as_str()));
    for (name, given) in [
        (" My Set ", "My Set 2"),
        ("Standard", "Standard 2"),
        ("  ", "Standard 2"),
        ("Left Hand", "Left Hand"),
    ] {
        assert_eq!(
            bench.run("app.keys.rename", json!({ "name": name })),
            Ok(())
        );
        assert_eq!(bench.names().1.as_deref(), Some(given));
    }
    assert_eq!(
        bench.run("app.keys.set", json!({ "id": "9" })),
        Err("keys.unknown")
    );
    assert_eq!(bench.run("app.keys.set", json!({ "id": "1" })), Ok(()));
    assert_eq!(bench.runs("Primary+R"), Some(HAND));
    assert_eq!(bench.run("app.keys.delete", json!({})), Ok(()));
    assert_eq!(bench.names(), (vec!["Left Hand".to_string()], None));
    assert_eq!(bench.runs("Primary+R"), Some(TURN_CLOCKWISE.as_str()));
}

/// Counts the warnings of the session's log.
struct Warnings(Arc<AtomicUsize>, Mutex<u64>);

impl tracing::Subscriber for Warnings {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() == tracing::Level::WARN && metadata.target().ends_with("key_sets")
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        let mut last = self.1.lock().expect("the spans");
        *last += 1;
        tracing::span::Id::from_u64(*last)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, _: &tracing::Event<'_>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Test 4: a stored form with pieces this build does not know starts, with a line in the log for
/// each, and writes them back whole; Reset Layout keeps the sets.
#[test]
fn a_foreign_piece_of_the_stored_keys() {
    let foreign = [
        json!({ "command": "view.of.tomorrow", "keys": "F6", "since": 2 }),
        json!({ "tool": HAND, "keys": "Hyper+K" }),
        json!({ "tool": HAND, "keys": "Escape" }),
        json!({ "gesture": ["a", "b"] }),
        json!("words"),
    ];
    let mut entries = foreign.to_vec();
    entries.push(json!({ "tool": METER, "keys": "F7" }));
    let set = json!({ "id": "4", "name": "Mine", "keys": entries, "made": "later" });
    let start = |stored: Value| {
        let lines = Arc::new(AtomicUsize::new(0));
        let warnings = Warnings(Arc::clone(&lines), Mutex::new(0));
        let bench = tracing::subscriber::with_default(warnings, || Bench::new(stored));
        (bench, lines.load(Ordering::Relaxed))
    };

    let (mut bench, lines) = start(json!({ "key_set": "4", "key_sets": [set, 7] }));
    assert_eq!(
        lines,
        foreign.len() + 1,
        "a line for each and for the set that is none"
    );
    assert_eq!((bench.runs("F6"), bench.runs("F7")), (None, Some(METER)));
    assert_eq!(bench.runs("Escape"), Some(crate::DRAW_STOP.as_str()));
    let mirror = RowId::command(crate::MIRROR.as_str());
    assert_eq!(bench.give(&mirror, "F8", false), Ok(()));
    assert_eq!(bench.run("window.arrangement.reset", json!({})), Ok(()));
    let mut kept = entries.clone();
    kept.push(json!({ "command": crate::MIRROR.as_str(), "keys": "F8" }));
    let stored = bench.stored();
    assert_eq!(stored["key_set"], json!("4"));
    let kept = json!({ "id": "4", "name": "Mine", "keys": kept, "made": "later" });
    assert_eq!(stored["key_sets"], json!([kept, 7]));

    // A choice of nobody, and sets that are no list: Standard's keys, and the fields stay.
    for stored in [
        json!({ "key_set": "5", "key_sets": [] }),
        json!({ "key_sets": { "1": "F5" } }),
    ] {
        let (mut bench, lines) = start(stored.clone());
        assert_eq!((lines, bench.session.key_set()), (1, None), "{stored}");
        assert_eq!(bench.runs("Primary+R"), Some(TURN_CLOCKWISE.as_str()));
        let wheel = json!({ "held": "none", "does": "zoom" });
        assert_eq!(bench.run("app.wheel", wheel), Ok(()));
        for (name, value) in stored.as_object().expect("the fields") {
            assert_eq!(bench.stored()[name], *value);
        }
    }
}

/// Test 7: an extension switched off takes its rows and frees their keys; back on, its own keys
/// meet those given meanwhile, and the later win.
#[test]
fn an_extensions_keys_go_and_come() {
    let mut bench = Bench::new(json!({}));
    let meter = RowId::tool(METER);
    let hand = RowId::tool(HAND);
    let extension = bench.session.owner(METER).expect("its extension");
    assert_eq!(bench.give(&meter, "F7", false), Ok(()));
    let switch = |on| json!({ "id": extension, "on": on });
    assert_eq!(bench.run("app.extension", switch(false)), Ok(()));
    assert_eq!(bench.session.shortcuts().row(&meter), None);
    assert_eq!(bench.runs("F7"), None);
    assert_eq!(bench.run("app.extension", switch(true)), Ok(()));
    assert_eq!(bench.runs("F7"), Some(METER));
    assert_eq!(bench.run("app.extension", switch(false)), Ok(()));
    assert_eq!(bench.give(&hand, "F7", false), Ok(()));
    assert_eq!(bench.run("app.extension", switch(true)), Ok(()));
    assert_eq!(bench.runs("F7"), Some(HAND));
    let row = bench.session.shortcuts().row(&meter).expect("its row");
    assert_eq!(row.keys, None);
}

/// own keys stay on their places under every layout, and their names follow it; what is
/// refused by the letter is refused to new keys, and to stored ones only where it does not take away
/// what worked, but for the system's own chords.
#[test]
fn own_keys_stay_on_their_places() {
    let set = |entries: Value| {
        let set = json!({ "id": "1", "name": "Mine", "keys": entries });
        json!({ "key_set": "1", "key_sets": [set] })
    };
    let entry = |row: &RowId, keys: &str| {
        let mut entry = json!(row);
        entry["keys"] = json!(keys);
        entry
    };
    let entries = |bench: &Bench| bench.stored()["key_sets"][0]["keys"].clone();
    let (meter, hand) = (RowId::tool(METER), RowId::tool(HAND));
    let mirror = RowId::command(MIRROR.as_str());

    let mut bench = Bench::new(set(json!([entry(&meter, "Primary+Y")])));
    assert_eq!(bench.runs("Primary+Y"), Some(METER));
    bench.session.set_layout(layout(GERMAN));
    assert_eq!(bench.runs("Primary+Z"), Some(METER), "the key at Y");
    let map = bench.session.shortcuts();
    let keys = map.of_tool(METER).expect("its keys");
    assert_eq!(map.chord_text(keys, Platform::Linux), "Ctrl+Z");
    assert_eq!(bench.give(&hand, "Equal", false), Ok(()));
    let both = json!([entry(&meter, "Primary+Y"), entry(&hand, "BracketRight")]);
    assert_eq!(entries(&bench), both);
    bench.session.set_layout(Layout::default());
    assert_eq!(bench.runs("Primary+Y"), Some(METER));
    assert_eq!(bench.runs("BracketRight"), Some(HAND));

    let french = |entries, platform| Bench::with(set(entries), platform, layout(FRENCH));
    let mut bench = french(json!([entry(&meter, "Primary+Q")]), Platform::Linux);
    assert_eq!(bench.runs("Primary+A"), Some(METER), "stored, it acts");
    assert_eq!(bench.give(&hand, "Primary+A", true), Err("keys.refused"));
    assert_eq!(bench.give(&mirror, "Primary+Q", true), Ok(()));
    let both = json!([entry(&meter, "Primary+Q"), entry(&mirror, "Primary+A")]);
    assert_eq!(entries(&bench), both);
    let bench = french(both, Platform::Linux);
    assert_eq!(bench.runs("Primary+Q"), Some(MIRROR.as_str()), "read again");

    let own = json!([
        entry(&meter, "Primary+Semicolon"),
        entry(&hand, "Primary+Shift+Minus")
    ]);
    let bench = french(own, Platform::MacOs);
    assert_eq!(bench.runs("Primary+M"), Some(MINIMIZE.as_str()));
    assert_eq!(bench.runs("Primary+Shift+Slash"), Some(HAND));
}

/// another layout is another map, by which every window's texts follow; the same one is
/// not.
#[test]
fn another_layout_is_another_map() {
    let mut bench = Bench::new(json!({}));
    let of = |bench: &Bench| Arc::clone(bench.session.shortcuts());
    let us = of(&bench);
    bench.session.set_layout(layout(GERMAN));
    let german = of(&bench);
    assert!(!Arc::ptr_eq(&us, &german));
    bench.session.set_layout(layout(GERMAN));
    assert!(Arc::ptr_eq(&german, &of(&bench)));
}
