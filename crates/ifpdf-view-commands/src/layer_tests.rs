//! The view's layers: `testing::layers_pdf()` through `run_json`,
//! drawn by the stub of `session_tests.rs`, its layers the engine's information of the sample.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use ifpdf_host::Cancel;
use ifpdf_view_document::info::FormOc;
use ifpdf_view_document::testing::{
    MEMBERSHIP, configurations_pdf, layers_pdf, membership_forms_pdf, objects_pages_pdf,
};
use ifpdf_view_document::{Document, FileInfo, Layers, Refused, info};
use ifpdf_view_drawing::{
    Composite, DrawError, LayerChoice, OwnColor, PageBoxes, PlatesRequest, Render, ShownInks, Tile,
    WideColor,
};
use serde_json::{Value, json};

use super::{
    A4, Bench, Folder, Kind, Stub, a4_ground, a4_raster, bench_in_flight, calls_at, level_ppis,
    poll_but, prepare_sized, release_until,
};
use crate::info::InfoState;
use crate::jobs::JobError;
use crate::layers::ShownLayers;
use crate::{Content, DrawState, Language, Text, TextKey};

/// Renders by `Stub`, the file information edited by `edit`; `refuse`, a `plates` call of the
/// print state is refused, as by a bad `/OCProperties`; `info` waits until `gate` is open.
struct Edited {
    stub: Arc<Stub>,
    edit: fn(&mut FileInfo),
    refuse: bool,
    gate: (Mutex<bool>, Condvar),
}

impl Edited {
    fn new(stub: &Arc<Stub>, edit: fn(&mut FileInfo), refuse: bool, open: bool) -> Arc<Edited> {
        Arc::new(Edited {
            stub: Arc::clone(stub),
            edit,
            refuse,
            gate: (Mutex::new(open), Condvar::new()),
        })
    }

    fn open(&self) {
        *self.gate.0.lock().unwrap() = true;
        self.gate.1.notify_all();
    }
}

impl Render for Edited {
    fn plates(&self, document: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        if self.refuse && request.drawn.layers == LayerChoice::Document {
            return Err(DrawError::Refused {
                code: "draw.page",
                message: "a stub's bad /OCProperties".to_string(),
            });
        }
        self.stub.plates(document, request)
    }

    fn composite(
        &self,
        document: &Document,
        tile: &Tile,
        shown: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        self.stub.composite(document, tile, shown)
    }

    fn tints(&self, document: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        self.stub.tints(document, equivalent)
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        self.stub.from_lab(lab)
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        self.stub.to_lab(color)
    }

    fn size(&self, document: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        self.stub.size(document, page)
    }

    fn boxes(&self, document: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        self.stub.boxes(document, page)
    }

    fn raster(&self, document: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        self.stub.raster(document, page, ppi)
    }

    fn info(&self, document: &Document, cancel: &Cancel) -> FileInfo {
        let mut open = self.gate.0.lock().unwrap();
        while !*open {
            open = self.gate.1.wait(open).unwrap();
        }
        drop(open);
        let mut info = document.info(cancel);
        (self.edit)(&mut info);
        info
    }
}

/// A bench with `render`, an area of 800 × 600 at scale 1 and `layers_pdf()` opened.
fn opened(render: Arc<dyn Render>, folder: &Folder) -> Bench {
    let mut bench = Bench::new(render, 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    let path = folder.file("layers.pdf", &layers_pdf());
    bench.open(&path);
    bench
}

/// The item of the layer named `name`.
fn item(bench: &Bench, name: &str) -> usize {
    let layers = bench.session.layers_of(bench.window);
    let layers = layers.expect("the information").expect("the layers");
    layers
        .items
        .iter()
        .position(|layer| layer.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no layer {name}"))
}

/// The id of the layer named `name`, as the engine's choice takes it.
fn pair(bench: &Bench, name: &str) -> [u32; 2] {
    let layers = bench.session.layers_of(bench.window).unwrap().unwrap();
    layers.items[item(bench, name)].id
}

/// The id of the layer named `name`, as the commands take it: "12 0".
fn id(bench: &Bench, name: &str) -> String {
    let [number, generation] = pair(bench, name);
    format!("{number} {generation}")
}

/// The shown state of each layer named.
fn shown(bench: &Bench, names: &[&str]) -> Vec<bool> {
    let layers = bench.session.layers_of(bench.window).unwrap().unwrap();
    names
        .iter()
        .map(|name| bench.view().layers().shown(layers, item(bench, name)))
        .collect()
}

/// The status line's layers parts, in English, a bar between them.
fn status(bench: &Bench) -> String {
    let texts = bench.registrar.text_tables();
    let parts = bench.session.layers_status(bench.window).into_iter();
    let parts = parts.map(|(id, args)| {
        texts
            .get(&Language::ENGLISH, &TextKey::message(id), &args)
            .unwrap()
    });
    parts.collect::<Vec<_>>().join(" | ")
}

fn choice(bench: &Bench) -> LayerChoice {
    bench.view().layers().choice().clone()
}

/// Runs `id` on the layer named `name` with `more` settings.
pub(super) fn on_layer(
    bench: &mut Bench,
    id_: &str,
    name: &str,
    more: Option<bool>,
) -> Result<Value, crate::Error> {
    let layer = id(bench, name);
    let settings = match more {
        Some(on) => json!({ "layer": layer, "on": on }),
        None => json!({ "layer": layer }),
    };
    bench.try_run(id_, settings)
}

fn visible(bench: &mut Bench, name: &str, on: bool) {
    on_layer(bench, "layer.visible", name, Some(on)).unwrap();
}

fn alone(bench: &mut Bench, name: &str) {
    on_layer(bench, "layer.alone", name, None).unwrap();
}

const TREE: [&str; 8] = [
    "Artwork",
    "Text",
    "Images",
    "English",
    "Deutsch",
    "Dieline",
    "Old version",
    "Varnish",
];

/// The layers of [`TREE`] on, and the status line's part.
fn picture(bench: &Bench) -> (Vec<&'static str>, String) {
    let on = TREE.into_iter().zip(shown(bench, &TREE));
    let on = on.filter_map(|(name, on)| on.then_some(name)).collect();
    (on, status(bench))
}

/// The items of the panel `id`.
fn items(bench: &Bench, id: &str) -> Vec<Content> {
    let panel = bench.registrar.find_panel(id).expect("the panel");
    let content = panel.content(&crate::PanelView::new(&bench.session, bench.window).of(id));
    match content {
        Content::List(items) => items,
        content => panic!("no list: {content:?}"),
    }
}

/// The long list of the panel `id`.
fn list(bench: &Bench, id: &str) -> crate::PanelRows {
    let list = items(bench, id).into_iter().find_map(|item| match item {
        Content::Rows(list) => Some(list),
        _ => None,
    });
    list.expect("its long list")
}

/// The rows of a panel, those of its long list among them: whether each is highlighted and dimmed, and
/// its tooltip in English.
fn rows(bench: &Bench, id: &str) -> Vec<(bool, bool, Option<String>)> {
    let say = |tip: Text| {
        crate::panels::lines(bench.registrar.text_tables(), &Content::Label(tip)).concat()
    };
    let items = items(bench, id).into_iter().flat_map(|item| match item {
        Content::Rows(list) => list.rows.into_iter().filter_map(|(_, row)| row).collect(),
        item => vec![item],
    });
    let rows = items.filter_map(|item| match item {
        Content::Row {
            selected,
            dimmed,
            tooltip,
            ..
        } => Some((selected, dimmed, tooltip.map(say))),
        _ => None,
    });
    rows.collect()
}

/// the layer state through the five commands, their refusals and status
/// texts, a click on an eye while one layer is alone or all are shown, its life across pages and
/// openings; the commands before the information; a page refused for a bad
/// `/OCProperties` asked again with every layer when the information arrives; a failed
/// gathering and a refused report drawn as printed.
#[test]
fn the_layer_state() {
    let folder = Folder::new("111-t-s1");
    let stub = Stub::inks();
    let mut bench = opened(stub.clone(), &folder);
    bench.drain(&stub);
    assert_eq!(status(&bench), "");
    assert_eq!(choice(&bench), LayerChoice::Document);
    assert!(!bench.view().layers().switched(), "as opened");

    visible(&mut bench, "Dieline", true);
    assert_eq!(status(&bench), "Layers: 1 changed");
    assert!(bench.view().layers().switched(), "Dieline switched");
    let dieline = pair(&bench, "Dieline");
    assert_eq!(choice(&bench), LayerChoice::States(vec![(dieline, true)]));
    visible(&mut bench, "Deutsch", true);
    assert_eq!(shown(&bench, &["English", "Deutsch"]), [false, true]);
    assert_eq!(status(&bench), "Layers: 3 changed");
    let code = |result: Result<Value, crate::Error>| result.unwrap_err().code;
    let varnish = on_layer(&mut bench, "layer.visible", "Varnish", Some(false));
    assert_eq!(code(varnish), "layer.locked");
    let notes = on_layer(&mut bench, "layer.visible", "Notes", Some(true));
    assert_eq!(code(notes), "layer.inert");
    let unknown = bench.try_run("layer.visible", json!({ "layer": "99 0", "on": true }));
    assert_eq!(code(unknown), "layer.unknown");
    assert_eq!(
        status(&bench),
        "Layers: 3 changed",
        "a refusal changes nothing"
    );

    alone(&mut bench, "Text");
    assert_eq!(
        shown(&bench, &TREE),
        [true, true, false, false, false, false, false, true]
    );
    assert_eq!(status(&bench), "Text alone");
    alone(&mut bench, "Text");
    assert_eq!(status(&bench), "Layers: 3 changed");
    assert_eq!(
        shown(&bench, &["Dieline", "Deutsch", "English"]),
        [true, true, false],
        "the three changes back"
    );
    alone(&mut bench, "Text");
    visible(&mut bench, "Images", false);
    assert_eq!(bench.view().layers().alone(), None);
    let alone_kept = vec!["Artwork", "Text", "Varnish"];
    let said = |changed: usize| format!("Layers: {changed} changed");
    assert_eq!(picture(&bench), (alone_kept.clone(), said(2)));
    alone(&mut bench, "Varnish");
    assert_eq!(status(&bench), "Varnish alone");
    alone(&mut bench, "Varnish");
    assert_eq!(status(&bench), "Layers: 2 changed");
    let changed = choice(&bench);

    bench.run("layer.all", json!({}));
    assert_eq!(status(&bench), "All layers shown");
    assert_eq!(choice(&bench), LayerChoice::Absent);
    assert!(bench.view().layers().switched(), "all shown");
    assert!(shown(&bench, &TREE).iter().all(|on| *on));
    bench.run("layer.all", json!({}));
    assert_eq!(status(&bench), "Layers: 2 changed");
    assert_eq!(choice(&bench), changed);

    bench.run("view.page.next", json!({}));
    assert_eq!(bench.view().page(), 2);
    assert_eq!(status(&bench), "Layers: 2 changed");
    assert_eq!(choice(&bench), changed);
    visible(&mut bench, "Images", true);
    let on = vec!["Artwork", "Text", "Images", "Varnish"];
    assert_eq!(picture(&bench), (on, said(1)));

    // A sublayer takes along the layer above it; a set keeps one member on.
    bench.run("layer.printed", json!({}));
    alone(&mut bench, "Dieline");
    visible(&mut bench, "Text", true);
    let on = vec!["Artwork", "Text", "Dieline", "Varnish"];
    assert_eq!(picture(&bench), (on, said(3)));
    visible(&mut bench, "English", true);
    visible(&mut bench, "Deutsch", true);
    let on = vec!["Artwork", "Text", "Deutsch", "Dieline", "Varnish"];
    assert_eq!(picture(&bench), (on, said(4)));

    // All shown over a layer alone: no row highlighted; a right click shows it alone, an eye
    // leaves the rest on.
    bench.run("layer.printed", json!({}));
    visible(&mut bench, "Deutsch", true);
    alone(&mut bench, "Text");
    let highlighted = |bench: &Bench| {
        let rows = rows(bench, crate::panels::LAYERS);
        rows.iter().filter(|(selected, ..)| *selected).count()
    };
    assert_eq!(highlighted(&bench), 1);
    bench.run("layer.all", json!({}));
    assert_eq!(highlighted(&bench), 0);
    alone(&mut bench, "Text");
    assert_eq!(picture(&bench), (alone_kept, "Text alone".to_string()));
    bench.run("layer.all", json!({}));
    visible(&mut bench, "Images", false);
    let on = vec![
        "Artwork",
        "Text",
        "Deutsch",
        "Dieline",
        "Old version",
        "Varnish",
    ];
    assert_eq!(picture(&bench), (on, said(5)));

    bench.run("layer.printed", json!({}));
    assert_eq!(status(&bench), "");
    assert_eq!(choice(&bench), LayerChoice::Document);

    visible(&mut bench, "Dieline", true);
    bench.drain(&stub);
    let path = folder.file("layers.pdf", &layers_pdf());
    bench.open(&path);
    bench.drain(&stub);
    assert!(
        bench.view().layers().printed(),
        "a new opening shows the print state"
    );
    assert_eq!(choice(&bench), LayerChoice::Document);
    assert_eq!(status(&bench), "");

    // English locked too: Deutsch on would turn it off.
    let lock = |info: &mut FileInfo| {
        if let Ok(layers) = &mut info.layers {
            for layer in &mut layers.items {
                if layer.name.as_deref() == Some("English") {
                    layer.locked = true;
                }
            }
        }
    };
    let mut bench = opened(Edited::new(&stub, lock, false, true), &folder);
    bench.drain(&stub);
    let error = on_layer(&mut bench, "layer.visible", "Deutsch", Some(true)).unwrap_err();
    assert_eq!(
        (error.code, error.args),
        ("layer.locked", vec![("layer", "English".to_string())])
    );

    // Artwork off in print and locked, then in a set with Varnish, which is on: Text switched on
    // is not refused and leaves it off.
    let locked = |info: &mut FileInfo| {
        let artwork = &mut info.layers.as_mut().unwrap().items[0];
        (artwork.print, artwork.locked) = (false, true);
    };
    let in_a_set = |info: &mut FileInfo| {
        let layers = info.layers.as_mut().unwrap();
        layers.items[0].print = false;
        let named = |name: &str| {
            let mut items = layers.items.iter();
            items.position(|layer| layer.name.as_deref() == Some(name))
        };
        let set = ["Artwork", "Varnish"].map(|name| named(name).unwrap());
        layers.sets.push(set.to_vec());
    };
    let edits: [fn(&mut FileInfo); 2] = [locked, in_a_set];
    for edit in edits {
        let mut bench = opened(Edited::new(&stub, edit, false, true), &folder);
        bench.drain(&stub);
        visible(&mut bench, "Text", false);
        visible(&mut bench, "Text", true);
        assert_eq!(shown(&bench, &["Artwork", "Text"]), [false, true]);
        assert_eq!(status(&bench), "");
        bench.drain(&stub);
    }

    // Before the information: every layer command refused, the page drawn as printed.
    let reading = Edited::new(&stub, |_| {}, false, false);
    let mut bench = opened(reading.clone(), &folder);
    let w = bench.window;
    bench.poll_until(|s| s.on_screen(w));
    let document = bench.view().document().expect("a document");
    assert_eq!(bench.session.file_info(document), Some(&InfoState::Reading));
    let before = bench.try_run("layer.visible", json!({ "layer": "5 0", "on": true }));
    assert_eq!(code(before), "layer.unknown");
    assert_eq!(code(bench.try_run("layer.all", json!({}))), "layer.unknown");
    assert_eq!(choice(&bench), LayerChoice::Document);
    reading.open();
    bench.drain(&stub);

    // A bad `/OCProperties`: the page refused, then asked again with every layer.
    let refuse = |info: &mut FileInfo| {
        info.layers = Err(Refused {
            code: "layers.read".to_string(),
            message: "a stub's bad /OCProperties".to_string(),
        });
    };
    let refusing = Edited::new(&stub, refuse, true, false);
    let mut bench = opened(refusing.clone(), &folder);
    let w = bench.window;
    bench.poll_until(|s| {
        s.view(w)
            .is_some_and(|v| matches!(v.state(), DrawState::Refused(_)))
    });
    assert_eq!(bench.message(), Some("draw.page"));
    refusing.open();
    bench.poll_until(|s| s.on_screen(w));
    assert_eq!(choice(&bench), LayerChoice::Absent);
    assert!(!bench.view().layers().switched(), "nobody switched them");
    assert_eq!(bench.message(), None);
    // The section says why and what is drawn.
    assert_eq!(
        bench.panel(w, crate::panels::LAYERS),
        ["The layers could not be read: a stub's bad /OCProperties. All content is drawn."]
    );
    bench.drain(&stub);

    // A failed gathering: drawn as printed; the section shows the gathering's error alone.
    let failed = Edited::new(&stub, |_| panic!("a stub's failed gathering"), false, true);
    let mut bench = opened(failed, &folder);
    let w = bench.window;
    let failed = |s: &crate::session::Session| {
        let document = s.view(w).and_then(|view| view.document());
        matches!(
            document.and_then(|d| s.file_info(d)),
            Some(InfoState::Failed(_))
        )
    };
    bench.poll_until(failed);
    let document = bench.view().document().expect("a document");
    assert_eq!(choice(&bench), LayerChoice::Document);
    let Some(InfoState::Failed(error)) = bench.session.file_info(document) else {
        unreachable!("polled until failed");
    };
    let said = bench
        .registrar
        .text_tables()
        .error(&Language::ENGLISH, error);
    assert_eq!(bench.panel(w, crate::panels::LAYERS), [said]);
    bench.drain(&stub);

    // A refused report: the same, the report's refusal in the section.
    let report = |info: &mut FileInfo| {
        let refused = Refused {
            code: "pdf.malformed".to_string(),
            message: "a stub's refused report".to_string(),
        };
        info.report = Err(refused.clone());
        info.layers = Err(refused);
    };
    let mut bench = opened(Edited::new(&stub, report, false, true), &folder);
    bench.drain(&stub);
    assert_eq!(choice(&bench), LayerChoice::Document);
    assert_eq!(
        bench.panel(bench.window, crate::panels::LAYERS),
        ["The layers could not be read: the data is damaged"]
    );
    bench.drain(&stub);
}

/// a configuration picked shows the layers as it prints, the state of every layer
/// that counts given; "As printed" goes back to it; the default is 1; a place not in the list
/// changes nothing; the next opening shows the default. A file with the default alone has no list.
#[test]
fn a_configuration_of_the_layers() {
    let folder = Folder::new("layer-configurations");
    let stub = Stub::inks();
    let list = |bench: &Bench| {
        let lines = bench.panel(bench.window, crate::panels::LAYERS);
        lines.first().cloned().unwrap()
    };
    let mut bench = opened(stub.clone(), &folder);
    bench.drain(&stub);
    assert!(!list(&bench).starts_with("Configuration"));

    let path = folder.file("configurations.pdf", &configurations_pdf());
    bench.open(&path);
    bench.drain(&stub);
    assert_eq!(
        list(&bench),
        "Configuration: (Default) Layers sample, Deutsch, Configuration 3"
    );
    assert_eq!(status(&bench), "");
    let pick = |bench: &mut Bench, place: usize| {
        bench.try_run("layer.configuration", json!({ "configuration": place }))
    };
    pick(&mut bench, 2).unwrap();
    let on = ["Artwork", "Text", "Images", "Deutsch", "Varnish"];
    let mut states = TREE.map(|name| (pair(&bench, name), on.contains(&name)));
    states.sort_unstable();
    let printed = LayerChoice::States(states.to_vec());
    assert_eq!(choice(&bench), printed, "every layer but the inert Notes");
    assert!(bench.view().layers().printed());
    assert!(!bench.view().layers().switched(), "as this one prints");
    let said = "Layer configuration: Deutsch".to_string();
    assert_eq!(picture(&bench), (on.to_vec(), said.clone()));
    assert_eq!(
        list(&bench),
        "Configuration: Default Layers sample, (Deutsch), Configuration 3"
    );
    // Whether each layer has a printer, and what is said of one that prints otherwise.
    let lines = layer_lines(&bench);
    let prints = TREE.map(|name| lines[name].1[0].as_str());
    let otherwise = "Does not print, on in this configuration's default view";
    let expected = TREE.map(|name| match name {
        "Dieline" => otherwise,
        _ if on.contains(&name) => "Prints",
        _ => "Does not print",
    });
    assert_eq!(prints, expected);

    visible(&mut bench, "Images", false);
    assert!(bench.view().layers().switched(), "an eye clicked");
    assert_eq!(status(&bench), format!("{said} | Layers: 1 changed"));
    let texts = bench.registrar.text_tables();
    let lost = bench.session.not_kept();
    let lost: Vec<_> = (lost.iter())
        .map(|line| line.words(Some(texts), &Language::ENGLISH))
        .collect();
    let said_lost = "the layer configuration “Deutsch”, 1 layer switched";
    assert_eq!(lost, [format!("configurations.pdf: {said_lost}")]);
    let before = bench.view().layers().clone();
    for place in [0, 4] {
        let error = pick(&mut bench, place).unwrap_err();
        assert_eq!(
            (error.code, error.args),
            ("layer.configuration", vec![("n", place.to_string())])
        );
        assert_eq!(*bench.view().layers(), before, "{place}");
    }
    bench.run("layer.printed", json!({}));
    assert_eq!(choice(&bench), printed, "back to this configuration");

    pick(&mut bench, 1).unwrap();
    assert_eq!(choice(&bench), LayerChoice::Document);
    assert_eq!(status(&bench), "");
    pick(&mut bench, 3).unwrap();
    assert_eq!(status(&bench), "Layer configuration: 3");
    bench.open(&path);
    bench.drain(&stub);
    assert_eq!(bench.view().layers().configuration(), 0);
    assert_eq!(choice(&bench), LayerChoice::Document);
}

/// More layers in the configurations than the engine reads: the list ends by saying so, without a
/// number and not to be picked, also where no other configuration was read.
#[test]
fn configurations_the_engine_leaves_out() {
    const LAYERS: usize = 1000;
    let folder = Folder::new("layer-configurations-left-out");
    let ocgs: String = (3..3 + LAYERS).map(|id| format!("{id} 0 R ")).collect();
    let configs = "<< >> ".repeat(1001);
    let catalog = format!("/OCProperties << /OCGs [{ocgs}] /D << >> /Configs [{configs}] >>");
    let layer = b"<< /Type /OCG /Name (Layer) >>".to_vec();
    let page = ["", "<< >>", "0 0 9 9 re f"].map(String::from);
    let pdf = objects_pages_pdf(&catalog, vec![layer; LAYERS], &[page]);
    let path = folder.file("many.pdf", &pdf);
    let none: fn(&mut FileInfo) = |info| info.configurations.clear();
    for (edit, before) in [
        (none, "(Default)"),
        (|_| (), "Configuration 999, Configuration 1000"),
    ] {
        let stub = Stub::inks();
        let mut bench = Bench::new(Edited::new(&stub, edit, false, true), 2);
        bench.open(&path);
        bench.drain(&stub);
        let lines = bench.panel(bench.window, crate::panels::LAYERS);
        let list = &lines[0];
        assert!(list.starts_with("Configuration: (Default)"), "{list}");
        let end = format!("{before}, -… and more, not read-");
        assert!(list.ends_with(&end), "{list}");
    }
}

/// whether the layers shown hide a form, by its optional content's entries: each line
/// of the rule, a group and a membership dictionary over one switched layer apart. such a
/// dictionary goes by the engine's answer, where there is one.
#[test]
fn a_form_under_layers() {
    let info = Document::open(layers_pdf()).unwrap().info(&Cancel::new());
    let listed = &info.report.as_ref().unwrap().data.layers;
    let at = |name: &str| {
        let mut layers = listed.iter();
        layers.position(|layer| layer.name.as_deref() == Some(name))
    };
    let (art, die) = (at("Artwork").unwrap(), at("Dieline").unwrap());
    let entry = |membership: bool, layers: &[usize], printed: Option<bool>| FormOc {
        object: None,
        membership,
        layers: layers.to_vec(),
        printed,
        expression: false,
    };
    let group = |printed: bool| entry(false, &[die], Some(printed));
    let member = |printed: bool| entry(true, &[die], Some(printed));
    let hidden = |shown: &LayerChoice, oc: &[FormOc]| {
        crate::layers::hidden(oc, listed, &ShownLayers::of(shown, None))
    };

    let all = LayerChoice::Absent;
    assert!(!hidden(&all, &[group(false), member(false)]));
    let printed = LayerChoice::Document;
    let switched = LayerChoice::States(vec![(listed[die].id, true)]);
    let other = LayerChoice::States(vec![(listed[art].id, false)]);
    for shown in [&printed, &switched] {
        assert!(!hidden(shown, &[]));
        assert!(!hidden(shown, &[entry(false, &[die], None)]), "not known");
    }
    for shown in [&printed, &other] {
        for membership in [false, true] {
            let of = |printed: bool| entry(membership, &[die], Some(printed));
            assert!(hidden(shown, &[of(false)]), "as it prints");
            assert!(!hidden(shown, &[of(true)]), "as it prints");
        }
    }
    assert!(!hidden(&switched, &[group(false)]), "a group switched on");
    assert!(hidden(&switched, &[group(true)]), "a group switched off");
    for of in [
        member(false),
        member(true),
        entry(true, &[art, die], Some(false)),
        entry(true, &[art, die], Some(true)),
    ] {
        assert!(!hidden(&switched, &[of]), "nothing claimed");
    }
    // Every state given, as under a configuration picked, this one as it prints.
    let given = LayerChoice::States(vec![(listed[die].id, false)]);
    assert!(hidden(&given, &[group(false)]), "as it prints");
    assert!(!hidden(&given, &[group(true)]), "as it prints");
    for printed in [false, true] {
        assert!(!hidden(&given, &[member(printed)]), "nothing claimed");
    }
    let artwork = entry(false, &[art], Some(true));
    assert!(hidden(&printed, &[artwork, group(false)]), "one hides it");

    let object = Some([12, 0]);
    for shows in [false, true] {
        let answers = BTreeMap::from([([12, 0], shows)]);
        let answered = |choice: &LayerChoice, of: FormOc| {
            let shown = ShownLayers::of(choice, Some(&answers));
            crate::layers::hidden(&[of], listed, &shown)
        };
        for printed in [false, true] {
            let read = FormOc {
                object,
                ..member(printed)
            };
            assert_eq!(answered(&switched, read.clone()), !shows, "as answered");
            assert_eq!(answered(&other, read), !printed, "as it prints");
            let direct = answered(&switched, member(printed));
            assert!(!direct, "a direct one: nothing claimed");
            let group = FormOc {
                object,
                ..group(printed)
            };
            assert_eq!(answered(&switched, group), printed, "a group by its rule");
        }
    }
}

/// the row of a form under a membership dictionary goes by the engine's answer, read once
/// for a document and its layers: not as the file prints, not at a poll or another page; a late
/// answer is dropped, a reading that ends without the person's stop is read again, and one they
/// stopped is not.
#[test]
fn a_form_under_a_membership_dictionary() {
    let folder = Folder::new("objects-membership");
    let stub = Stub::inks();
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("members.pdf", &membership_forms_pdf()));
    let points = bench.registrar.give_points(&mut bench.session);
    points.expect("View's points hold");
    let objects = json!({ "id": crate::panels::OBJECTS, "open": true });
    bench.run("window.drawer", objects);
    bench.drain(&stub);
    // The two rows, and the readings started so far.
    let state = |bench: &Bench| {
        let rows = rows(bench, crate::panels::OBJECTS).into_iter();
        let hidden = rows.map(|(_, dimmed, tooltip)| {
            let says = tooltip.unwrap().contains("Hidden by layers");
            assert_eq!(dimmed, says, "the look and the word");
            dimmed
        });
        let hidden: Vec<bool> = hidden.collect();
        (hidden, bench.session.memberships_generation())
    };
    let (seen, first) = (vec![false, false], vec![true, false]);
    let window = bench.window;
    assert_eq!(state(&bench), (seen.clone(), 0), "as it prints");

    visible(&mut bench, "A", false);
    bench.drain(&stub);
    assert_eq!(state(&bench), (first.clone(), 1), "A off");
    visible(&mut bench, "A", true);
    bench.drain(&stub);
    assert_eq!(state(&bench), (seen.clone(), 1), "A on");
    visible(&mut bench, "A", false);
    bench.run("view.page.next", json!({}));
    for _ in 0..10 {
        bench.drain(&stub);
    }
    assert_eq!(state(&bench), (first.clone(), 1), "page 2");

    visible(&mut bench, "A", true);
    visible(&mut bench, "A", false);
    visible(&mut bench, "B", false);
    bench.drain(&stub);
    assert_eq!(state(&bench), (first.clone(), 2), "both off");

    // The end of the reading before, with another answer, while the next is in flight.
    visible(&mut bench, "B", true);
    bench.session.poll(&bench.jobs);
    let late = Box::new(BTreeMap::from([(MEMBERSHIP, true)]));
    assert!(!bench.session.apply_memberships(window, 2, Ok(late)));
    bench.drain(&stub);
    assert_eq!(state(&bench), (first.clone(), 3), "a late answer");

    // The end of a reading stopped by something else than the person.
    visible(&mut bench, "A", true);
    visible(&mut bench, "B", false);
    bench.session.poll(&bench.jobs);
    let stopped = Err(JobError::Stopped);
    bench.session.apply_memberships(window, 4, stopped);
    bench.drain(&stub);
    assert_eq!(state(&bench), (first, 5), "read again");

    visible(&mut bench, "A", false);
    bench.session.poll(&bench.jobs);
    bench.run("view.draw.stop", json!({}));
    let stopped = Err(JobError::Stopped);
    bench.session.apply_memberships(window, 6, stopped);
    for _ in 0..10 {
        bench.drain(&stub);
    }
    assert_eq!(state(&bench), (seen, 6), "stopped by the person");
}

/// the row of a form in Objects is dimmed, and its tooltip says why, while the layers
/// shown in the window hide it.
#[test]
fn the_objects_follow_the_layers() {
    let folder = Folder::new("objects-layers");
    let stub = Stub::inks();
    let mut bench = opened(stub.clone(), &folder);
    let points = bench.registrar.give_points(&mut bench.session);
    points.expect("View's points hold");
    let objects = json!({ "id": crate::panels::OBJECTS, "open": true });
    bench.run("window.drawer", objects);
    bench.session.settle(&bench.jobs);
    let row = |bench: &Bench| match &rows(bench, crate::panels::OBJECTS)[..] {
        [(_, dimmed, tooltip)] => (*dimmed, tooltip.clone().unwrap()),
        rows => panic!("not one row: {rows:?}"),
    };
    let hidden = (true, "Form\nHidden by layers".to_string());
    let seen = (false, "Form".to_string());
    assert_eq!(row(&bench), hidden, "Dieline does not print");
    visible(&mut bench, "Dieline", true);
    assert_eq!(row(&bench), seen, "Dieline on");
    bench.run("layer.printed", json!({}));
    assert_eq!(row(&bench), hidden, "as printed again");
    bench.run("layer.all", json!({}));
    assert_eq!(row(&bench), seen, "all layers");
    bench.drain(&stub);
}

/// a row asked alone is that of the whole list, in Layers on a page and on one where a
/// layer not painted there stands over one that is, and in Objects; each says its parent, the nearest row
/// before it one level up.
#[test]
fn the_rows_asked_are_those_of_the_whole() {
    let check = |bench: &mut Bench, panel: &str| -> crate::PanelRows {
        let window = bench.window;
        bench.near(window, 0..u32::MAX);
        let whole = list(bench, panel);
        let level = |row: &Option<Content>| match row {
            Some(Content::Row { tree, .. }) => tree.expect("a tree's row"),
            row => panic!("no row: {row:?}"),
        };
        assert_eq!(whole.rows.len(), whole.count as usize, "{panel}");
        for (index, (at, row)) in whole.rows.iter().enumerate() {
            assert_eq!(*at as usize, index, "{panel}");
            let own = level(row);
            let mut before = whole.rows[..index].iter().rev();
            let above = before.find(|(_, row)| level(row).level + 1 == own.level);
            assert_eq!(own.parent, above.map(|(at, _)| *at), "{panel}, {at}");
            bench.near(window, *at..at + 1);
            let alone = list(bench, panel);
            assert_eq!(alone.count, whole.count, "{panel}, {at}");
            assert_eq!(alone.rows, [(*at, row.clone())], "{panel}, {at}");
        }
        whole
    };

    let folder = Folder::new("rows-asked");
    let stub = Stub::inks();
    let mut bench = Bench::new(stub.clone(), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    let path = folder.file("configurations.pdf", &configurations_pdf());
    bench.open(&path);
    bench.drain(&stub);
    bench.run("layer.fold", json!({ "node": "0", "folded": true }));
    let layers = check(&mut bench, crate::panels::LAYERS);
    assert!(layers.count >= 8, "{}", layers.count);
    bench.run("layer.configuration", json!({ "configuration": 3 }));
    bench.run("view.page.next", json!({}));
    check(&mut bench, crate::panels::LAYERS);
    bench.near(bench.window, 0..u32::MAX);
    assert!(!layer_lines(&bench)["Notes"].0, "over Artwork");
    bench.drain(&stub);

    let path = folder.file("sheet.pdf", &super::layout_sheet().bytes);
    let mut bench = Bench::new(Stub::new([1000.0, 800.0], false), 2);
    let points = bench.registrar.give_points(&mut bench.session);
    points.expect("View's points hold");
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&path);
    let objects = json!({ "id": crate::panels::OBJECTS, "open": true });
    bench.run("window.drawer", objects);
    bench.session.settle(&bench.jobs);
    fn opened(node: &ifpdf_view_qc::layout::Node, out: &mut Vec<Value>) {
        if !node.children.is_empty() {
            out.push(json!({ "form": node.form, "placement": node.placement, "folded": false }));
            node.children.iter().for_each(|child| opened(child, out));
        }
    }
    let mut folds = Vec::new();
    let layout = bench.session.objects_layout(bench.window);
    let roots = &layout.expect("the page's objects").roots;
    opened(
        super::named(roots, "Block one").expect("the block"),
        &mut folds,
    );
    for fold in folds {
        bench.run("objects.fold", fold);
    }
    let objects = check(&mut bench, crate::panels::OBJECTS);
    assert!(objects.count > 10, "{}", objects.count);
}

/// The layers' rows in English, by name: whether dimmed, and the tooltip's lines under the name.
fn layer_lines(bench: &Bench) -> BTreeMap<String, (bool, Vec<String>)> {
    let rows = rows(bench, crate::panels::LAYERS).into_iter();
    let rows = rows.filter_map(|(_, dimmed, tooltip)| {
        let tooltip = tooltip?;
        let (name, lines) = tooltip.split_once('\n')?;
        let lines = lines.lines().map(str::to_string).collect();
        Some((name.to_string(), (dimmed, lines)))
    });
    rows.collect()
}

/// The information's layers read anew with `sets` painted: each its layers, by their place in the
/// file, all on page 1.
fn painted(info: &mut FileInfo, sets: &[&[usize]], edit: fn(&mut info::Data)) {
    let report = info.report.as_ref().unwrap();
    let mut data = report.data.clone();
    let sets = sets.iter().map(|layers| info::LayerInks {
        layers: layers.to_vec(),
        inks: vec![info::LayerInk {
            name: "Black".to_string(),
            pages: vec![[1, 1]],
        }],
    });
    data.layer_inks = Some(sets.collect());
    edit(&mut data);
    info.layers = Layers::read(&data, &report.notes);
}

/// a layer's row is dimmed, and its tooltip says why, while nothing of it is on the
/// page: nothing painted there, or all of it under a layer above that is off. Its processing step
/// in the tooltip and in Ink Details.
#[test]
fn the_layers_of_the_page() {
    let folder = Folder::new("layers-of-the-page");
    let stub = Stub::inks();
    let mut bench = opened(stub.clone(), &folder);
    bench.drain(&stub);
    // The rows dimmed, each with the last line of its tooltip.
    let dimmed = |bench: &Bench| -> Vec<(String, String)> {
        let lines = layer_lines(bench).into_iter();
        let lines = lines.filter(|(_, (dimmed, _))| *dimmed);
        lines
            .map(|(name, (_, lines))| (name, lines.last().unwrap().clone()))
            .collect()
    };
    let say = |names: &[&str], why: &str| -> Vec<(String, String)> {
        let names = names.iter();
        names.map(|n| (n.to_string(), why.to_string())).collect()
    };
    assert_eq!(layer_lines(&bench).len(), 9);
    assert_eq!(dimmed(&bench), []);
    let step = "Processing step: Structural, Cutting".to_string();
    assert!(layer_lines(&bench)["Dieline"].1.contains(&step));
    let details = bench.panel(bench.window, crate::panels::INK_DETAILS);
    let of = |step: &str| details.iter().any(|line| line.contains(step));
    assert!(of("Structural, Cutting"), "{details:?}");
    bench.run("view.page.next", json!({}));
    let elsewhere = [
        "Deutsch",
        "English",
        "Images",
        "Notes",
        "Old version",
        "Text",
        "Varnish",
    ];
    assert_eq!(dimmed(&bench), say(&elsewhere, "Not on page 2"));

    bench.run("view.page.previous", json!({}));
    let die = layer_lines(&bench)["Dieline"].clone();
    visible(&mut bench, "Artwork", false);
    assert_eq!(
        dimmed(&bench),
        say(&["Images", "Text"], "Hidden with Artwork")
    );
    assert_eq!(shown(&bench, &["Images", "Text"]), [true, true]);
    assert_eq!(layer_lines(&bench)["Dieline"], die);
    bench.run("view.page.next", json!({}));
    assert_eq!(dimmed(&bench), say(&elsewhere, "Not on page 2"));
    bench.run("view.page.previous", json!({}));
    bench.run("layer.all", json!({}));
    assert_eq!(dimmed(&bench), [], "all layers shown");
    bench.drain(&stub);

    // Text painted outside Artwork, which paints nothing itself.
    let apart = |info: &mut FileInfo| painted(info, &[&[1]], |_| ());
    let mut bench = opened(Edited::new(&stub, apart, false, true), &folder);
    bench.drain(&stub);
    let seen = |bench: &Bench| {
        let lines = layer_lines(bench);
        ["Artwork", "Text"].map(|name| !lines[name].0)
    };
    assert_eq!(seen(&bench), [true, true]);
    visible(&mut bench, "Artwork", false);
    assert_eq!(seen(&bench), [true, true]);
    bench.run("layer.fold", json!({ "node": "0", "folded": true }));
    assert!(!layer_lines(&bench)["Artwork"].0, "folded over Text");
    bench.drain(&stub);

    // Notes, inert and off, over Old version: it hides nothing.
    let inert = |info: &mut FileInfo| {
        painted(info, &[&[7, 8]], |data| {
            let order = &mut data.layer_config.as_mut().unwrap().order;
            let notes = order.iter().position(|entry| entry.layer == Some(7));
            let below = info::OrderEntry {
                level: 1,
                label: None,
                layer: Some(8),
            };
            order.insert(notes.unwrap() + 1, below);
        });
    };
    let mut bench = opened(Edited::new(&stub, inert, false, true), &folder);
    bench.drain(&stub);
    assert_eq!(shown(&bench, &["Notes"]), [false]);
    assert!(!layer_lines(&bench)["Old version"].0);
}

/// a switch draws the view again by the engine, with the new choice; going back reads
/// the cache and shows the image before the switch; while the switch's tiles are in flight no
/// tile of the old choice is composed.
#[test]
fn a_switch_draws_again_and_going_back_reads_the_cache() {
    let folder = Folder::new("111-t-s2");
    let stub = Stub::new(A4, false);
    let mut bench = opened(stub.clone(), &folder);
    let w = bench.window;
    bench.drain(&stub);
    assert!(bench.session.on_screen(w));
    let before = bench.view().shown().expect("an image").rgba.clone();
    let dieline = pair(&bench, "Dieline");
    let calls = stub.calls();
    visible(&mut bench, "Dieline", true);
    bench.poll_until(|s| s.on_screen(w));
    assert!(stub.calls() > calls, "the switch draws again");
    bench.drain(&stub);
    let switched = LayerChoice::States(vec![(dieline, true)]);
    for call in &stub.calls.lock().unwrap()[calls..] {
        assert_eq!(call.layers, switched);
    }
    let calls = stub.calls();
    visible(&mut bench, "Dieline", false);
    bench.poll_until(|s| s.on_screen(w));
    assert_eq!(stub.calls(), calls, "going back reads the cache");
    assert!(
        bench.view().shown().expect("an image").rgba == before,
        "the image before the switch"
    );
    bench.drain(&stub);
    assert_eq!(stub.calls(), calls);

    // The switch's tiles gated: nothing of the old choice composed, nothing on the screen.
    let stub = Stub::new(A4, true);
    let mut bench = opened(stub.clone(), &folder);
    let w = bench.window;
    bench.drain(&stub);
    visible(&mut bench, "Dieline", true);
    bench.poll_until(|_| bench_in_flight(&stub));
    let composites = stub.composites();
    for _ in 0..50 {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        !bench.session.on_screen(w),
        "the old choice is not on the screen"
    );
    assert_eq!(
        stub.composites(),
        composites,
        "no composite of the old choice"
    );
    bench.drain(&stub);
    assert!(bench.session.on_screen(w));
}

/// a layer's eye clicked while the ground's call runs stops that call's job
/// (its result would be thrown away), and the new layers' need is asked before it returns.
#[test]
fn a_layer_change_stops_the_ground() {
    let folder = Folder::new("114-t-q2");
    let stub = Stub::new(A4, true);
    let mut bench = opened(stub.clone(), &folder);
    bench.drain(&stub);
    bench.run("view.zoom.set", json!({ "scale": 4.0 }));
    let ground = a4_ground();
    let ground_call = release_until(&mut bench, &stub, None, |stub, i| stub.call(i).1 == ground);
    let w = bench.window;
    let stops = bench.session.stops(w, Kind::Ground);
    assert!(!stops.is_empty(), "the ground's job runs");
    let calls = stub.calls();
    visible(&mut bench, "Dieline", true);
    assert!(
        stops.iter().all(crate::jobs::JobStop::is_stopped),
        "the ground's job is stopped"
    );
    bench.poll_until(|_| stub.calls() > calls);
    let dieline = pair(&bench, "Dieline");
    assert_eq!(
        stub.calls.lock().unwrap()[calls].layers,
        LayerChoice::States(vec![(dieline, true)]),
        "the new layers' call, the ground's gate still closed"
    );
    assert!(
        !*stub.calls.lock().unwrap()[ground_call]
            .gate
            .0
            .lock()
            .unwrap()
    );
    bench.drain(&stub);
}

/// A window that waits for its level when the information arrives and changes the choice of layers
/// waits for the level of the new choice, all of it, and no longer. Defects: the wait ends by the
/// blocks of the old choice; it never ends.
#[test]
fn a_waiting_window_opens_with_the_level_of_its_choice() {
    let refuse = |info: &mut FileInfo| {
        info.layers = Err(Refused {
            code: "layers.read".to_string(),
            message: "a stub's bad /OCProperties".to_string(),
        });
    };
    let mut made = None;
    let make = |stub: Arc<Stub>| -> Arc<dyn Render> {
        let render = Edited::new(&stub, refuse, false, false);
        made = Some(Arc::clone(&render));
        render
    };
    let (open, setup) = (crate::Prepare::Open, (A4, 520.0, 64, true));
    let (mut bench, stub, _folder, _store) =
        prepare_sized("level-choice", open, setup, &layers_pdf(), make, |_| {});
    let (w, (low, _)) = (bench.window, level_ppis(&bench));
    let edited = made.expect("the render");
    // A block of the old choice is done, others are at their gates.
    poll_but(&mut bench, &stub, low, |_, stub| {
        !calls_at(stub, (1, low)).is_empty()
    });
    stub.open(calls_at(&stub, (1, low))[0]);
    edited.open();
    let choice = |s: &crate::session::Session| s.view(w).map(|view| view.layers.choice.clone());
    bench.poll_until(|s| choice(s) == Some(LayerChoice::Absent));
    assert!(bench.session.waiting(w), "its level is not drawn");
    let start = crate::hang_tests::start();
    while bench.session.waiting(w) {
        stub.open_all();
        bench.session.poll(&bench.jobs);
        start.check("the wait ends");
        std::thread::sleep(Duration::from_millis(1));
    }
    let raster = a4_raster(low);
    let cells = |choice: LayerChoice| {
        let calls = stub.calls.lock().unwrap();
        let of = (calls.iter()).filter(|call| (call.page, call.ppi) == (1, low));
        let of = of.filter(|call| call.layers == choice);
        let cells = of.flat_map(|call| {
            ifpdf_view_drawing::tile_cells(call.region, raster).expect("on the page")
        });
        cells.collect::<HashSet<_>>().len()
    };
    let side = |pixels: u32| pixels.div_ceil(ifpdf_view_drawing::TILE_SIDE) as usize;
    assert_eq!(cells(LayerChoice::Absent), side(raster.0) * side(raster.1));
    bench.session.set_prepare(crate::Prepare::Off);
    bench.drain(&stub);
}
