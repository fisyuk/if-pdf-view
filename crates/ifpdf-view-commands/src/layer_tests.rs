//! The view's layers: `testing::layers_pdf()` through `run_json`,
//! drawn by the stub of `session_tests.rs`, its layers the engine's information of the sample.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use ifpdf_host::Cancel;
use ifpdf_view_document::info::FormOc;
use ifpdf_view_document::testing::{
    MEMBERSHIP, ObjectsPage, configurations_pdf, form, layers_pdf, membership_forms_pdf,
    objects_pages_pdf,
};
use ifpdf_view_document::{Document, FileInfo, Layers, Refused, info};
use ifpdf_view_drawing::{
    Composite, DrawError, LayerChoice, OwnColor, PageBoxes, PlatesRequest, Render, ShownInks, Tile,
    WideColor,
};
use ifpdf_view_extension as wire;
use serde_json::{Value, json};

use super::{
    A4, Bench, Folder, Kind, Stub, a4_ground, a4_raster, bench_in_flight, calls_at, level_ppis,
    poll_but, prepare_sized, release_until,
};
use crate::guest::Origin;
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
        Content::Parts {
            head, items, foot, ..
        } => [head, items, foot].concat(),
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

    // All shown over a layer alone: no row with the mark of one; a right click shows it alone, an eye
    // leaves the rest on.
    bench.run("layer.printed", json!({}));
    visible(&mut bench, "Deutsch", true);
    alone(&mut bench, "Text");
    let marked = |bench: &Bench| {
        let shown_alone = |item: &Content| {
            matches!(item, Content::Mark { label: Text::Key(key), .. }
                if *key == TextKey::message("layers-alone-mark"))
        };
        let rows = list(bench, crate::panels::OBJECTS).rows.into_iter();
        let marked = rows.filter(|(_, row)| {
            matches!(row, Some(Content::Row { items, .. }) if items.iter().any(shown_alone))
        });
        marked.count()
    };
    assert_eq!(marked(&bench), 1);
    bench.run("layer.all", json!({}));
    assert_eq!(marked(&bench), 0);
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
    // The drawer says why and what is drawn.
    let said = |bench: &Bench, why: &str| {
        let lines = bench.panel(bench.window, crate::panels::OBJECTS);
        lines.iter().filter(|line| *line == why).count()
    };
    let why = "The layers could not be read: a stub's bad /OCProperties. All content is drawn.";
    assert_eq!(said(&bench, why), 1);
    bench.drain(&stub);

    // A failed gathering: drawn as printed; under the page the drawer shows the gathering's error alone.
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
    let error = bench
        .registrar
        .text_tables()
        .error(&Language::ENGLISH, error);
    assert_eq!(bench.panel(w, crate::panels::OBJECTS)[2..], [error]);
    bench.drain(&stub);

    // A refused report: the same, the report's refusal in the drawer.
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
    let why = "The layers could not be read: the data is damaged";
    assert_eq!(said(&bench, why), 1);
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
        let lines = bench.panel(bench.window, crate::panels::OBJECTS);
        let mut lines = lines.into_iter();
        (lines.find(|line| line.starts_with("Configuration"))).unwrap_or_default()
    };
    let mut bench = opened(stub.clone(), &folder);
    bench.drain(&stub);
    assert_eq!(list(&bench), "");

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
/// The engine reads a million items: each configuration costs its 1000 layers, and the intents of the
/// layers, asked once for all of them, as many again, so 999 are read.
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
        (|_| (), "Configuration 998, Configuration 999"),
    ] {
        let stub = Stub::inks();
        let mut bench = Bench::new(Edited::new(&stub, edit, false, true), 2);
        bench.open(&path);
        bench.drain(&stub);
        let lines = bench.panel(bench.window, crate::panels::OBJECTS);
        let mut lists = lines.iter();
        let list = lists.find(|line| line.starts_with("Configuration: (Default)"));
        let list = list.expect("the list");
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
    // The form of two layers and, under its one layer, the other; and the readings started so far.
    unfold(&mut bench, "A");
    let state = |bench: &Bench| {
        let hidden = ["", "A"].map(|above| {
            let (dimmed, tooltip) = form_under(bench, above);
            let says = tooltip.contains("Hidden by layers");
            assert_eq!(dimmed, says, "the look and the word");
            dimmed
        });
        (hidden.to_vec(), bench.session.memberships_generation())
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
    unfold(&mut bench, "Dieline");
    let row = |bench: &Bench| form_under(bench, "Dieline");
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

/// a row asked alone is that of the whole list, with layers on a page and on one where a
/// layer not painted there stands over one that is, and with forms; each says its parent, the nearest row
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
    let layers = check(&mut bench, crate::panels::OBJECTS);
    assert!(layers.count >= 8, "{}", layers.count);
    bench.run("layer.configuration", json!({ "configuration": 3 }));
    bench.run("view.page.next", json!({}));
    check(&mut bench, crate::panels::OBJECTS);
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

/// Unfolds the row of the layer named `name`.
fn unfold(bench: &mut Bench, name: &str) {
    let layers = bench.session.layers_of(bench.window).unwrap().unwrap();
    let path = crate::layers::path_of(&layers.tree, item(bench, name)).expect("in the tree");
    let node = crate::layers::path_text(&path);
    bench.run("layer.fold", json!({ "node": node, "folded": false }));
}

/// The row of the one form right under the row of the layer named `above` (none: one of the last two
/// rows): whether it is dimmed, and its tooltip in English.
fn form_under(bench: &Bench, above: &str) -> (bool, String) {
    let mut under = String::new();
    let mut found = Vec::new();
    for (_, dimmed, tooltip) in rows(bench, crate::panels::OBJECTS) {
        let tooltip = tooltip.unwrap_or_default();
        let name = tooltip.lines().next().unwrap_or_default();
        if name != "Form" {
            under = name.to_string();
        } else if under == above {
            found.push((dimmed, tooltip));
        }
    }
    let [row] = &found[..] else {
        panic!("not one form under {above:?}: {found:?}");
    };
    row.clone()
}

/// The layers' rows in English, by name: whether dimmed, and the tooltip's lines under the name.
fn layer_lines(bench: &Bench) -> BTreeMap<String, (bool, Vec<String>)> {
    let rows = rows(bench, crate::panels::OBJECTS).into_iter();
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

/// The information's layers read anew with nothing known of what is painted.
fn unpainted(info: &mut FileInfo) {
    let report = info.report.as_ref().expect("a report");
    let mut data = report.data.clone();
    data.layer_inks = None;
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
        // One dimmed as hidden alone has no word of the page.
        let lines = lines.filter(|(_, (dimmed, lines))| {
            *dimmed && lines.last().is_none_or(|last| last != "Hidden")
        });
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
        let absent = dimmed(bench);
        ["Artwork", "Text"].map(|name| !absent.iter().any(|(of, _)| of == name))
    };
    assert_eq!(seen(&bench), [true, true]);
    visible(&mut bench, "Artwork", false);
    assert_eq!(seen(&bench), [true, true]);
    bench.run("layer.fold", json!({ "node": "0", "folded": true }));
    assert!(seen(&bench)[0], "folded over Text");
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
    assert!(!dimmed(&bench).iter().any(|(name, _)| name == "Old version"));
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

/// A file of the layers Cut, Print and Notes, the last in no order. Its forms: one on Cut, in which is another that is no copy; one on no layer; one
/// under a dictionary of Cut that shows it while Cut is off; one under a plain dictionary of Cut. The
/// first page has the first two, the second all four, drawn from the last.
fn placed_pdf() -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = ["Cut", "Print", "Notes"]
        .map(|name| format!("<< /Type /OCG /Name ({name}) >>").into_bytes())
        .to_vec();
    let fill = "0 0 0 1 k 10 10 30 30 re f";
    let inner = "<< /XObject << /Inner 7 0 R >> >>";
    objects.extend([
        form("/OC 3 0 R", inner, "/Inner Do"),
        form("", "<< >>", fill),
        form("/Name (Loose)", "<< >>", fill),
        form(
            "/OC << /Type /OCMD /OCGs 3 0 R /P /AllOff >>",
            "<< >>",
            fill,
        ),
        form("/OC << /Type /OCMD /OCGs 3 0 R >>", "<< >>", fill),
    ]);
    let page = |content: &str| {
        let forms = "<< /XObject << /On 6 0 R /Off 8 0 R /Turned 9 0 R /Plain 10 0 R >> \
             /Properties << /Print 4 0 R >> >>";
        ["", forms, content].map(String::from)
    };
    objects_pages_pdf(
        "/OCProperties << /OCGs [3 0 R 4 0 R 5 0 R] /D << /Order [3 0 R 4 0 R] >> \
             /Configs [<< /Name (Without) /OFF [3 0 R] >>] >>",
        objects,
        &[
            page("/On Do /Off Do"),
            page("/Plain Do /Turned Do /Off Do /On Do /OC /Print BDC 0 0 5 5 re f EMC"),
        ],
    )
}

/// A bench with [`placed_pdf`] open, Objects beside it and its forms read.
fn placed(folder: &Folder, stub: &Arc<Stub>) -> Bench {
    placed_with(folder, stub, Vec::new())
}

/// [`placed`] in a program with `guests`.
fn placed_with(folder: &Folder, stub: &Arc<Stub>, guests: Vec<Placed>) -> Bench {
    let mut bench = Bench::new(stub.clone(), 2);
    for guest in guests {
        let registered = bench.registrar.guest(Origin::Module, Box::new(guest));
        registered.expect("the guest registers");
    }
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("placed.pdf", &placed_pdf()));
    let points = bench.registrar.give_points(&mut bench.session);
    points.expect("View's points hold");
    let objects = json!({ "id": crate::panels::OBJECTS, "open": true });
    bench.run("window.drawer", objects);
    bench.drain(stub);
    bench
}

/// The rows of the tree of Objects in English, each by its level, its name and its count, a late one
/// by none; the one chosen, with a `>` before its name.
fn tree(bench: &Bench) -> Vec<Option<(u32, String, String)>> {
    let say = |item: &Content| crate::panels::lines(bench.registrar.text_tables(), item).concat();
    let rows = list(bench, crate::panels::OBJECTS).rows.into_iter();
    let rows = rows.map(|(_, row)| {
        let Some(Content::Row {
            items,
            tree,
            selected,
            ..
        }) = row
        else {
            return None;
        };
        let name = items.iter().find(|item| matches!(item, Content::Label(_)));
        let count = items
            .iter()
            .find(|item| matches!(item, Content::Cells { .. }));
        let mark = if selected { ">" } else { "" };
        let name = format!("{mark}{}", name.map(say).unwrap_or_default());
        Some((
            tree?.level,
            name,
            count.map(say).unwrap_or_default().replace("| ", ""),
        ))
    });
    rows.collect()
}

/// What [`tree`] gives for the rows `rows`.
fn told(rows: &[(u32, &str, &str)]) -> Vec<Option<(u32, String, String)>> {
    let row = |(level, name, count): &(u32, &str, &str)| {
        Some((*level, name.to_string(), count.to_string()))
    };
    rows.iter().map(row).collect()
}

/// the layers of the document stand once each on every page, with the forms of the page
/// under them and their number; a turn of the page keeps the folds and the layer chosen, and not the form
/// chosen. A form is told to be by a condition where its dictionary goes against the layer, not where a configuration does.
#[test]
fn the_layers_hold_the_forms_of_the_page() {
    let folder = Folder::new("layers-forms");
    let stub = Stub::inks();
    let mut bench = placed(&folder, &stub);
    let outside = "Not in the file's layer list (1)";
    let first = told(&[
        (1, "Cut", "1"),
        (1, "Print", ""),
        (1, outside, ""),
        (2, "Notes", ""),
        (1, "Placed outside the layers", "1"),
        (2, "Form", ""),
    ]);
    assert_eq!(tree(&bench).len(), first.len(), "{:?}", tree(&bench));
    let without_sizes = |bench: &Bench| {
        let rows = tree(bench).into_iter();
        let rows = rows.map(|row| {
            row.map(|(level, name, count)| {
                let form = name.trim_start_matches('>') == "Form";
                (level, name, if form { String::new() } else { count })
            })
        });
        rows.collect::<Vec<_>>()
    };
    assert_eq!(without_sizes(&bench), first);
    let lines = |bench: &Bench| bench.panel(bench.window, crate::panels::OBJECTS);
    assert_eq!(lines(&bench)[1], "Page 1 of 2 · 3 layers");

    // A layer chosen, then a form: one choice; the layer again.
    let cut = json!({ "layer": id(&bench, "Cut") });
    let roots = |bench: &Bench| {
        let layout = bench.session.objects_layout(bench.window).expect("read");
        layout
            .roots
            .iter()
            .map(|node| (node.form, node.placement))
            .collect::<Vec<_>>()
    };
    let form = roots(&bench)[1];
    bench.run("layer.select", cut.clone());
    assert!(without_sizes(&bench).contains(&Some((1, ">Cut".into(), "1".into()))));
    bench.run(
        "objects.select",
        json!({ "form": form.0, "placement": form.1 }),
    );
    assert!(without_sizes(&bench).contains(&Some((2, ">Form".into(), String::new()))));
    assert!(without_sizes(&bench).contains(&Some((1, "Cut".into(), "1".into()))));
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    let chosen = |bench: &Bench| {
        let rows = tree(bench).into_iter().flatten();
        let rows = rows.filter(|(_, name, _)| name.starts_with('>'));
        rows.map(|(_, name, _)| name).collect::<Vec<_>>()
    };
    assert_eq!(chosen(&bench), [""; 0], "the form of the page before");
    bench.run("view.page.previous", json!({}));
    bench.run("layer.select", cut);
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    let second = told(&[
        (1, ">Cut", "3"),
        (1, "Print", ""),
        (1, outside, ""),
        (2, "Notes", ""),
        (1, "Placed outside the layers", "1"),
        (2, "Form", ""),
    ]);
    assert_eq!(without_sizes(&bench), second);
    assert_eq!(lines(&bench)[1], "Page 2 of 2 · 3 layers");

    // Two layers off: the page line has those of the page shown, and page 1 has nothing on "Print".
    for (name, on) in [("Cut", false), ("Print", false)] {
        bench.run(
            "layer.visible",
            json!({ "layer": id(&bench, name), "on": on }),
        );
    }
    bench.drain(&stub);
    assert_eq!(
        lines(&bench)[1],
        "Page 2 of 2 · 3 layers · hidden on this page: 2"
    );
    bench.run("view.page.previous", json!({}));
    bench.drain(&stub);
    for view in ["imposition", "structure"] {
        bench.run("objects.view", json!({ "view": view }));
        assert_eq!(
            lines(&bench)[1],
            "Page 1 of 2 · 3 layers · hidden on this page: 1",
            "{view}"
        );
    }
    bench.run("layer.all", json!({}));
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);

    // The page's paintings not known: no row says anything of the page.
    let words = layer_lines(&bench)["Notes"].1.join(" ");
    assert!(words.contains("Not on page 2"), "{words}");
    let mut other = opened(Edited::new(&stub, unpainted, false, true), &folder);
    other.drain(&stub);
    let words = layer_lines(&other)
        .into_values()
        .flat_map(|(_, lines)| lines);
    assert!(words.into_iter().all(|line| !line.contains("on page")));
    // The file keeps off Dieline, Deutsch and Old version; the state of Notes changes nothing.
    let line = &other.panel(other.window, crate::panels::OBJECTS)[1];
    assert!(line.contains(" layers · hidden: 3 · "), "{line}");

    // The facts of the three forms on Cut, as the file prints and under a configuration without Cut.
    let facts = |bench: &mut Bench| -> Vec<String> {
        let all = roots(bench);
        let mut facts = Vec::new();
        for (form, placement) in all {
            bench.run(
                "objects.select",
                json!({ "form": form, "placement": placement }),
            );
            let lines = lines(bench).into_iter();
            let mut on = lines.filter_map(|line| {
                Some(
                    line.trim()
                        .strip_prefix("Layers")?
                        .trim_start_matches(':')
                        .trim()
                        .to_string(),
                )
            });
            facts.push(on.next().unwrap_or_default());
        }
        facts
    };
    let as_printed = facts(&mut bench);
    let (own, turned) = ("Cut".to_string(), "Cut, by a condition".to_string());
    let count = |of: &String| as_printed.iter().filter(|fact| *fact == of).count();
    assert_eq!((count(&own), count(&turned)), (2, 1), "{as_printed:?}");
    bench.run("layer.configuration", json!({ "configuration": 2 }));
    bench.drain(&stub);
    assert_eq!(
        shown(&bench, &["Cut"]),
        [false],
        "the configuration without it"
    );
    assert_eq!(facts(&mut bench), as_printed);
}

/// while the forms of a page turned to are read, the rows of the page before hold their
/// places as late ones: a layer's eye stays under the hand and works. The forms come: the list tells where
/// the rows went.
#[test]
fn the_layers_stay_while_the_forms_are_read() {
    use crate::session::objects::waits;
    let of = |since: u64, read: bool| waits(Duration::from_millis(since), read).is_some();
    assert_eq!(
        [0, 199, 200].map(|since| of(since, false)),
        [true, true, false]
    );
    assert_eq!([0, 199, 200].map(|since| of(since, true)), [false; 3]);

    let folder = Folder::new("layers-held");
    let stub = Stub::inks();
    let mut bench = placed(&folder, &stub);
    unfold(&mut bench, "Cut");
    let layout = bench.session.objects_layout(bench.window).expect("read");
    let outer = layout.roots.iter().find(|node| !node.children.is_empty());
    let outer = outer.expect("the form with one in it");
    let fold = json!({ "form": outer.form, "placement": outer.placement, "folded": false });
    bench.run("objects.fold", fold);
    // The layers by their places.
    let places = |bench: &Bench| -> Vec<(u32, String)> {
        let at = list(bench, crate::panels::OBJECTS).rows.into_iter();
        let rows = at.map(|(at, _)| at).zip(tree(bench));
        let rows = rows.filter_map(|(at, row)| row.map(|(_, name, _)| (at, name)));
        rows.filter(|(_, name)| name != "Form").collect()
    };
    let before = places(&bench);
    let held = list(&bench, crate::panels::OBJECTS);
    assert_eq!(before[..2], [(0, "Cut".into()), (3, "Print".into())]);

    bench.run("view.page.next", json!({}));
    for _ in 0..2 {
        bench.session.hold_objects(bench.window);
        assert_eq!(places(&bench), before);
        let forms = tree(&bench).into_iter().filter(Option::is_none).count();
        assert_eq!(
            forms as u32 + before.len() as u32,
            held.count,
            "the forms are late"
        );
        // The first poll starts the reading, whose end the next takes.
        if !bench.session.objects_reads(bench.window) {
            bench.session.poll(&bench.jobs);
        }
    }
    assert!(shown(&bench, &["Print"])[0]);
    visible(&mut bench, "Print", false);
    assert!(!shown(&bench, &["Print"])[0]);
    assert!(
        layer_lines(&bench)["Print"]
            .1
            .contains(&"Hidden".to_string())
    );

    let rows = 0..held.count;
    bench.session.set_rows_held(
        bench.window,
        Some(crate::RowsHeld {
            panel: held.panel.clone(),
            id: held.id.clone(),
            ranges: vec![rows],
            keys: held.keys.clone(),
            read: Some(3),
            focused: None,
        }),
    );
    bench.drain(&stub);
    let now = list(&bench, crate::panels::OBJECTS);
    let moved = now.moved.expect("the list tells what moved");
    let print = places(&bench).into_iter().find(|(_, name)| name == "Print");
    let print = print.expect("its row").0;
    assert_ne!(print, 3);
    assert!(moved.rows.contains(&(3, Some(print))), "{:?}", moved.rows);
    assert_eq!(moved.kept, Some((3, print)));
}

/// Two pages: one that the form of 3 × 2 stations fills, placed twice one over the other, beside a column
/// of three copies in a form placed once; one that a form fills, placed twice side by side, with another in
/// it on a layer that is off.
fn stepped_pdf() -> Vec<u8> {
    let group: String = (0..6)
        .map(|at| {
            let (x, y) = (5 + 60 * (at % 3), 5 + 50 * (at / 3));
            format!("q 0.25 0 0 0.4 {x} {y} cm /S Do Q ")
        })
        .collect();
    let column: String = (0..3)
        .map(|at| format!("q 0.9 0 0 0.3 10 {} cm /C Do Q ", 33 * at))
        .collect();
    let objects = vec![
        form("", "<< >>", "0 0 200 100 re f"),
        form(
            "",
            "<< /XObject << /A 3 0 R >> >>",
            "q 0.5 0 0 0.5 20 20 cm /A Do Q",
        ),
        form("", "<< /XObject << /S 4 0 R >> >>", &group),
        form("", "<< /XObject << /C 3 0 R >> >>", &column),
        b"<< /Type /OCG /Name (Die) >>".to_vec(),
        form(
            "",
            "<< /XObject << /A 3 0 R >> /Properties << /L 7 0 R >> >>",
            "/OC /L BDC q 0.5 0 0 0.5 0 0 cm /A Do Q EMC",
        ),
    ];
    let page = |resources: &str, content: &str| -> ObjectsPage {
        [String::new(), resources.to_string(), content.to_string()]
    };
    objects_pages_pdf(
        "/OCProperties << /OCGs [7 0 R] /D << /Order [7 0 R] /OFF [7 0 R] >> >>",
        objects,
        &[
            page(
                "<< /XObject << /G 5 0 R /K 6 0 R >> >>",
                "q 0.9 0 0 0.5 0 50 cm /G Do Q q 0.9 0 0 0.5 0 0 cm /G Do Q q 0.1 0 0 1 180 0 cm /K Do Q",
            ),
            page(
                "<< /XObject << /F 8 0 R >> >>",
                "q 0.5 0 0 1 0 0 cm /F Do Q q 0.5 0 0 1 100 0 cm /F Do Q",
            ),
        ],
    )
}

/// The warning of the layers the file keeps off, in Messages and in `remarks.list` alike, with its button;
/// and the name and the sentence of the sign at the page, which are those in Pages.
fn kept_off(bench: &mut Bench) -> (Option<String>, Option<[String; 2]>) {
    let texts = bench.registrar.text_tables();
    let say = |text: &Text| text.words(Some(texts), &Language::ENGLISH);
    let [sign, _] = bench.session.signs(bench.window);
    let sign = sign.map(|sign| [say(&sign.name), say(&sign.tip)]);
    let small = bench.session.thumbnails(bench.window).expect("the pages");
    let small = small
        .signs
        .map(|signs| [say(&signs.marks[0].1), say(&signs.tip)]);
    assert_eq!(small, sign, "in Pages");
    let lines = items(bench, crate::MESSAGES);
    let at = (lines.iter()).position(|line| matches!(line, Content::Whole(_)));
    let text = at.map(|at| match &lines[at..] {
        [Content::Whole(text), Content::Button { label, .. }, ..] => {
            assert_eq!(say(label), "Open Objects");
            text.clone()
        }
        other => panic!("no button under the line: {other:?}"),
    });
    let line = text.as_ref().map(say);
    // This bench runs a command without texts.
    let text = text.map(|text| text.words(None, &Language::ENGLISH));
    let listed = bench.try_run("remarks.list", json!({})).expect("listed");
    let listed = listed["remarks"].as_array().expect("remarks");
    let listed: Vec<_> = listed.iter().filter_map(|of| of["text"].as_str()).collect();
    assert_eq!(listed, text.as_deref().into_iter().collect::<Vec<_>>());
    (line, sign)
}

/// the layers the file itself keeps off are told in Messages and at the page, by the default
/// configuration, until they are shown; what the person switches off is not.
#[test]
fn the_layers_the_file_keeps_off() {
    let folder = Folder::new("kept-off-layers");
    let stub = Stub::inks();
    let mut bench = opened(stub.clone(), &folder);
    let points = bench.registrar.give_points(&mut bench.session);
    points.expect("View's points hold");
    bench.drain(&stub);
    let line = |names: &str, pages: &str| {
        let what = format!("These layers do not print: {names}{pages}.");
        Some(format!(
            "{what} The file itself says so, and they are not shown here."
        ))
    };
    let sign = Some([
        "Not every layer is shown".to_string(),
        "Not every layer is shown: those the file itself keeps off are listed in Messages."
            .to_string(),
    ]);
    let all = line("Deutsch, Dieline, Old version", " (all pages)");
    assert_eq!(kept_off(&mut bench), (all.clone(), sign.clone()));
    assert_eq!(bench.session.remarks_status(bench.window), None);
    assert_eq!(status(&bench), "");

    bench.run("objects.view", json!({ "view": "imposition" }));
    let objects = |open: bool| json!({ "id": crate::panels::OBJECTS, "open": open });
    bench.run("window.drawer", objects(false));
    let button = items(&bench, crate::MESSAGES)
        .into_iter()
        .find_map(|item| match item {
            Content::Button { run, .. } => Some(run),
            _ => None,
        });
    let button = button.expect("the button");
    bench.run(&button.id, button.settings);
    let arrangement = bench
        .session
        .arrangement(bench.window)
        .expect("the window's");
    assert_eq!(
        arrangement.layout.drawer.as_deref(),
        Some(crate::panels::OBJECTS)
    );
    assert_eq!(arrangement.objects_view, "structure");

    visible(&mut bench, "Dieline", true);
    let two = line("Deutsch, Old version", " (page 1)");
    assert_eq!(kept_off(&mut bench), (two.clone(), sign.clone()));
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    assert_eq!(kept_off(&mut bench), (two, None), "page 2 has neither");
    bench.run("view.page.previous", json!({}));
    bench.run("layer.all", json!({}));
    bench.drain(&stub);
    assert_eq!(kept_off(&mut bench), (None, None));

    bench.run("layer.printed", json!({}));
    visible(&mut bench, "Text", false);
    bench.drain(&stub);
    assert_eq!(kept_off(&mut bench), (all, sign.clone()), "not of Text");
    assert_eq!(status(&bench), "Layers: 1 changed");

    // Another configuration picked: the print state is still the default one's.
    let path = folder.file("configurations.pdf", &configurations_pdf());
    bench.open(&path);
    bench.drain(&stub);
    bench.run("layer.configuration", json!({ "configuration": 2 }));
    bench.drain(&stub);
    let picked = line("Dieline, Old version", " (all pages)");
    assert_eq!(kept_off(&mut bench), (picked, sign.clone()));
    assert_eq!(status(&bench), "Layer configuration: Deutsch");

    // What is painted is not known: every page may have them.
    let mut other = opened(Edited::new(&stub, unpainted, false, true), &folder);
    other.drain(&stub);
    let unknown = line("Deutsch, Dieline, Old version", "");
    assert_eq!(kept_off(&mut other), (unknown.clone(), sign.clone()));
    other.run("view.page.next", json!({}));
    other.drain(&stub);
    assert_eq!(kept_off(&mut other), (unknown, sign));

    let names = ["A", " ", "B\nC", "D"].map(|name| (name, "12 0".to_string()));
    let four = crate::remarks::of_kept_off(&names, Some(&[[2, 3]]), 4).text;
    let texts = bench.registrar.text_tables();
    let four = four.words(Some(texts), &Language::ENGLISH);
    assert_eq!(
        Some(four),
        line("A, 12 0, B C … and 1 more", " (pages 2–3)")
    );

    // A drawing of lines keeps the section.
    let made = ifpdf_view_document::MadeOf {
        id: "shop.lines".to_string(),
        format: "Lines".to_string(),
        bytes: 1,
        hash: [0; 32],
        hash_time: Duration::ZERO,
        time: Duration::ZERO,
        lines: true,
    };
    let mut drawing = opened(stub.clone(), &folder);
    drawing.drain(&stub);
    assert!(kept_off(&mut drawing).0.is_some());
    let open = drawing.session.documents.values_mut().next().expect("open");
    open.document = Document::open_made(layers_pdf(), made).expect("the drawing opens");
    assert_eq!(kept_off(&mut drawing), (None, None));
}

/// the page's own copies are closed, and whatever leads into one leads to it; a repeat and a
/// station are chosen in Imposition alone; what the layers hide in a closed copy is told in its facts.
#[test]
fn the_closed_copies_of_a_page() {
    let folder = Folder::new("closed-copies");
    let path = folder.file("stepped.pdf", &stepped_pdf());
    let mut bench = Bench::new(Stub::new([200.0, 100.0], false), 2);
    let points = bench.registrar.give_points(&mut bench.session);
    points.expect("View's points hold");
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&path);
    bench.run("objects.view", json!({ "view": "structure" }));
    bench.session.settle(&bench.jobs);
    bench.near(bench.window, 0..u32::MAX);

    let of = |node: &ifpdf_view_qc::layout::Node| json!({ "form": node.form, "placement": node.placement });
    let with = |mut of: Value, more: Value| {
        let more = more.as_object().expect("settings").clone();
        of.as_object_mut().expect("settings").extend(more);
        of
    };
    let roots = |bench: &Bench| {
        let layout = bench.session.objects_layout(bench.window).expect("read");
        layout.roots.clone()
    };
    // The rows marked as chosen ([`tree`]).
    let chosen = |bench: &Bench| {
        let mut rows = tree(bench);
        rows.retain(|row| {
            row.as_ref()
                .is_some_and(|(_, name, _)| name.starts_with('>'))
        });
        rows
    };
    // The facts, and the box on the page.
    let facts = |bench: &Bench| -> Vec<String> {
        let panel = bench
            .registrar
            .find_panel(crate::panels::OBJECTS)
            .expect("Objects");
        let of = crate::PanelView::new(&bench.session, bench.window).of(crate::panels::OBJECTS);
        let Content::Parts { foot, .. } = panel.content(&of) else {
            panic!("in parts");
        };
        crate::panels::lines(bench.registrar.text_tables(), &Content::List(foot))
    };
    let marks = |bench: &Bench| {
        let mut out = crate::Overlay::default();
        bench.session.objects_overlay(bench.window, &mut out);
        out.marks
    };
    // The page's own copies: no fold, nothing under them, also after one is unfolded.
    let all = roots(&bench);
    let groups: Vec<_> = all
        .iter()
        .filter(|node| node.form == [5, 0])
        .cloned()
        .collect();
    let column = all
        .iter()
        .find(|node| node.form == [6, 0])
        .expect("the column")
        .clone();
    assert_eq!(groups.len(), 2);
    bench.run(
        "objects.fold",
        with(of(&column), json!({ "folded": false })),
    );
    let whole = tree(&bench);
    for group in &groups {
        bench.run("objects.fold", with(of(group), json!({ "folded": false })));
    }
    assert_eq!(tree(&bench), whole, "a closed copy opens to nothing");
    let mut forms = whole;
    forms.retain(|row| row.as_ref().is_some_and(|(_, name, _)| name == "Form"));
    let copies = [
        (2, "Form", "1 of 2"),
        (2, "Form", "1 × 3, 3 copies"),
        (3, "Form", "1 of 3"),
        (3, "Form", "2 of 3"),
        (3, "Form", "3 of 3"),
        (2, "Form", "2 of 2"),
    ];
    assert_eq!(forms, told(&copies));

    // An artwork in a station of the lower group: in Structure it is the group.
    // The first or the last in reading order.
    let ordered = |nodes: &[ifpdf_view_qc::layout::Node], last: bool| {
        let mut nodes = nodes.to_vec();
        nodes.sort_by(|a, b| {
            let [a, b] = [a.bounds(), b.bounds()];
            b[1].total_cmp(&a[1]).then(a[0].total_cmp(&b[0]))
        });
        nodes[if last { nodes.len() - 1 } else { 0 }].clone()
    };
    let lower = ordered(&groups, true);
    bench.run("objects.select", of(&lower));
    let group = (chosen(&bench), facts(&bench), marks(&bench));
    assert_eq!(group.0, told(&[(2, ">Form", "2 of 2")]));
    bench.run("objects.select", of(&lower.children[0].children[0]));
    assert_eq!(
        (chosen(&bench), facts(&bench), marks(&bench)),
        group,
        "the group's"
    );

    // A station: itself in Imposition, the group in Structure.
    let view = |bench: &mut Bench, view: &str| bench.run("objects.view", json!({ "view": view }));
    view(&mut bench, "imposition");
    assert_eq!(chosen(&bench), told(&[]), "an artwork has no row here");
    assert_eq!(marks(&bench), []);
    let folded = [
        (1, "Form", "1 × 2, 2 copies"),
        (1, "Form", "1 × 3, 3 copies"),
    ];
    assert_eq!(tree(&bench), told(&folded));
    let pair = with(of(&ordered(&groups, false)), json!({ "repeat": true }));
    bench.run("objects.fold", with(pair, json!({ "folded": false })));
    bench.run("objects.fold", with(of(&lower), json!({ "folded": false })));
    let first = ordered(&lower.children, false);
    let repeat = with(of(&first), json!({ "repeat": true }));
    bench.run(
        "objects.fold",
        with(repeat.clone(), json!({ "folded": false })),
    );
    bench.run("objects.select", of(&first));
    let station = (chosen(&bench), facts(&bench), marks(&bench));
    assert_eq!(station.0, told(&[(4, ">Form", "1 of 6")]));
    assert_eq!(station.1[0], "Copy: 1 of 6, row 1");
    view(&mut bench, "structure");
    assert_eq!((chosen(&bench), facts(&bench), marks(&bench)), group);
    view(&mut bench, "imposition");
    assert_eq!(
        (chosen(&bench), facts(&bench), marks(&bench)),
        station,
        "again"
    );

    // The repeat of the stations: in Structure nothing.
    bench.run("objects.select", repeat);
    assert_eq!(chosen(&bench), told(&[(3, ">Form", "3 × 2, 6 copies")]));
    assert_eq!(marks(&bench).len(), 4);
    view(&mut bench, "structure");
    assert_eq!((chosen(&bench), marks(&bench)), (told(&[]), Vec::new()));
    assert_eq!(
        facts(&bench),
        ["Click a row to see where it lies and what is in it."]
    );

    // What the layers hide inside a closed copy.
    bench.run("view.page.next", json!({}));
    bench.session.settle(&bench.jobs);
    let inside = |bench: &mut Bench| -> Vec<(bool, Vec<String>)> {
        let copies = roots(bench);
        assert_eq!(copies.len(), 2);
        let told = copies.iter().map(|copy| {
            bench.run("objects.select", of(copy));
            let all = rows(bench, crate::panels::OBJECTS);
            let dimmed = all.iter().any(|(selected, dimmed, _)| *selected && *dimmed);
            let mut lines = facts(bench);
            lines.retain(|line| line.contains("Hidden inside"));
            (dimmed, lines)
        });
        told.collect()
    };
    let hidden = (false, vec!["  Hidden inside   1 of 1".to_string()]);
    assert_eq!(inside(&mut bench), [hidden.clone(), hidden]);
    bench.run("layer.all", json!({}));
    assert_eq!(
        inside(&mut bench),
        [(false, Vec::new()), (false, Vec::new())]
    );
}

/// A guest whose one panel stands in `place` and shows `items`, its long list's rows being `rows`.
struct Placed {
    name: &'static str,
    place: wire::PanelPlace,
    says: Arc<Mutex<Says>>,
}

#[derive(Default)]
struct Says {
    items: Vec<wire::Content>,
    rows: Vec<wire::Content>,
    /// How often its panel was asked.
    asked: usize,
}

impl Placed {
    fn new(name: &'static str, place: wire::PanelPlace, says: &Arc<Mutex<Says>>) -> Placed {
        Placed {
            name,
            place,
            says: Arc::clone(says),
        }
    }
}

impl wire::Guest for Placed {
    fn declare(&self) -> wire::Declaration {
        wire::Declaration {
            about: wire::About {
                id: self.name.to_string(),
                name: format!("{}-name", self.name),
                version: "1.0.0".to_string(),
                author: "Test".to_string(),
                ..Default::default()
            },
            panels: vec![wire::PanelDecl {
                id: format!("{}.list", self.name),
                place: self.place.clone(),
                contexts: Vec::new(),
                full_mode: false,
                title: format!("panel-{}-list", self.name),
                window: None,
            }],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: format!("{0}-name = A\npanel-{0}-list = A\n", self.name),
            }],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let mut says = self.says.lock().unwrap();
        Ok(match request {
            wire::Request::Panel { .. } => {
                says.asked += 1;
                wire::Response::Content(Some(wire::Content::List(says.items.clone())))
            }
            wire::Request::Rows { from, to, .. } => {
                let rows = says.rows.iter().skip(from as usize);
                let rows = rows.take((to - from) as usize).cloned().map(Some);
                wire::Response::Rows(rows.collect())
            }
            _ => wire::Response::Done,
        })
    }
}

/// A label of a guest's, and it as View has it.
fn said(text: &str) -> wire::Content {
    wire::Content::Label(wire::Text::Plain(text.to_string()))
}

fn shows(content: &[Content], text: &str) -> bool {
    content.contains(&Content::Label(Text::Plain(text.to_string())))
}

/// The list `l` of a guest's, of `count` rows.
fn guests_list(count: u32) -> wire::Content {
    wire::Content::Rows {
        id: "l".to_string(),
        count,
        height: 24.0,
        show: None,
    }
}

/// A [`wire::Content::LayerRow`] of the layer `layer` with `fold`.
fn row_of_layer(layer: [u32; 2], fold: wire::Content) -> wire::Content {
    wire::Content::LayerRow {
        layer,
        fold: Box::new(fold),
        count: None,
        selected: false,
        run: None,
        hover: None,
        tree: None,
    }
}

fn no_fold() -> wire::Content {
    wire::Content::Fold {
        depth: 0,
        folded: None,
        run: None,
        label: wire::Text::Plain(String::new()),
    }
}

/// The drawer Objects of `window`: what scrolls, its list's name and what stands at the foot.
fn drawer(bench: &Bench, window: crate::WindowId) -> (Vec<Content>, Option<String>, Vec<Content>) {
    let panel = bench.registrar.find_panel(crate::panels::OBJECTS);
    let panel = panel.expect("the panel");
    match panel.content(&crate::PanelView::new(&bench.session, window)) {
        Content::Parts { items, foot, .. } => {
            let list = items.iter().find_map(|item| match item {
                Content::Rows(list) => Some(list.panel.clone()),
                _ => None,
            });
            (items, list, foot)
        }
        content => panic!("{content:?}"),
    }
}

/// an extension in the place of the list of Structure: its list stands there with its later
/// items at the foot; without one View's list and facts stand under what it says; View's alone where it is
/// not asked. A layer's row is View's own, in that place alone. One panel has the place, of no outside
/// extension.
#[test]
fn an_extension_has_the_place_of_the_list() {
    let (own, theirs) = (crate::panels::OBJECTS, "shop.list");
    let folder = Folder::new("layers-place");
    let stub = Stub::inks();
    let (says, other) = (Arc::default(), Arc::default());
    let icon = wire::PanelPlace::Drawer(wire::Icon::default());
    let mut bench = placed_with(
        &folder,
        &stub,
        vec![
            Placed::new("shop", wire::PanelPlace::Structure, &says),
            Placed::new("other", icon, &other),
        ],
    );
    let window = bench.window;
    for (bench, origin) in [
        (&mut bench.registrar, Origin::Module),
        (&mut crate::Registrar::new(), Origin::Outside),
    ] {
        let guest = Placed::new("second", wire::PanelPlace::Structure, &says);
        let refused = bench.guest(origin, Box::new(guest));
        assert_eq!(refused.expect_err("refused").code, "panel.place");
    }

    let click = |foot: &[Content]| {
        let hint = Content::Note(Text::Key(TextKey::message("objects-choose")));
        foot == [hint]
    };
    // A page just opened was not turned to: nothing waits.
    says.lock().unwrap().items = vec![said("above")];
    let (items, list, foot) = drawer(&bench, window);
    assert!(shows(&items, "above"), "{items:?}");
    assert_eq!(list.as_deref(), Some(own));
    assert!(click(&foot), "{foot:?}");

    visible(&mut bench, "Print", false);
    let print = {
        let rows = self::list(&bench, own).rows.into_iter();
        let (mut rows, name) = (rows.filter_map(|(_, row)| row), Text::Plain("Print".into()));
        let row = rows.find(|row| {
            matches!(row, Content::Row { items, .. } if items.contains(&Content::Label(name.clone())))
        });
        row.expect("View's row")
    };
    let id = {
        let layers = bench.session.layers_of(window).expect("read").unwrap();
        let item = |name: &str| {
            let own = |layer: &&ifpdf_view_document::Layer| layer.name.as_deref() == Some(name);
            layers.items.iter().find(own).expect("the layer").id
        };
        item("Print")
    };
    *says.lock().unwrap() = Says {
        items: vec![said("above"), guests_list(2), said("under")],
        rows: vec![
            row_of_layer(id, no_fold()),
            row_of_layer([99, 0], no_fold()),
        ],
        asked: 0,
    };
    bench.session.set_rows_near(
        window,
        crate::RowsNear {
            panel: theirs.to_string(),
            id: "l".to_string(),
            ranges: std::iter::once(0..2).collect(),
        },
    );
    let (items, list, foot) = drawer(&bench, window);
    assert!(shows(&items, "above") && !shows(&items, "under"));
    assert_eq!(list.as_deref(), Some(theirs));
    assert!(foot.len() == 1 && shows(&foot, "under"), "{foot:?}");
    let given = items.iter().find_map(|item| match item {
        Content::Rows(list) => Some(list.rows.clone()),
        _ => None,
    });
    let given = given.expect("their list");
    let mut wanted = print;
    if let Content::Row {
        items, tree, run, ..
    } = &mut wanted
    {
        items[0] = Content::Fold {
            depth: 0,
            folded: None,
            run: None,
            label: Text::Plain(String::new()),
        };
        (*tree, *run) = (None, None);
    }
    assert_eq!(given[0], (0, Some(wanted)));
    assert!(
        matches!(&given[1].1, Some(Content::Row { items, .. }) if items.is_empty()),
        "{given:?}"
    );

    // Where it is not asked.
    let asked = |bench: &Bench, window| {
        says.lock().unwrap().asked = 0;
        let (items, list, _) = drawer(bench, window);
        let asked = says.lock().unwrap().asked;
        (shows(&items, "above"), list, asked)
    };
    bench.run("objects.view", json!({ "view": "imposition" }));
    let (above, _, asks) = asked(&bench, window);
    assert_eq!((above, asks), (false, 0), "Imposition");
    assert!(!bench.session.in_sight(window, theirs));
    for shown in [true, false, true] {
        bench.run("panel.show", json!({ "id": theirs, "shown": shown }));
        assert_eq!(bench.session.in_sight(window, theirs), shown);
        assert_eq!(bench.session.in_sight(window, own), shown);
    }
    let views = (false, Some(own.to_string()), 0);
    let switch = |on: bool| json!({ "id": "shop", "on": on });
    bench.run("app.extension", switch(false));
    assert_eq!(asked(&bench, window), views, "switched off");
    bench.run("app.extension", switch(true));
    assert_eq!(asked(&bench, window).1.as_deref(), Some(theirs));

    let second = bench.session.open_tab(window);
    let path = folder.file("second.pdf", &placed_pdf());
    bench.run_in(second, "file.open", json!({ "path": path }));
    bench.drain(&stub);
    bench.run_in(window, "view.link", json!({ "window": second.0 }));
    bench.session.turn(second);
    bench.run_in(second, "window.tab.differences", json!({}));
    bench.drain(&stub);
    let tab = bench.session.shown_tab(window).expect("the tab");
    assert!(bench.session.is_differences(tab));
    assert_eq!(asked(&bench, tab), views, "the tab Differences");

    // A layer's row in another panel, and one whose fold is none.
    let stopped = |bench: &Bench, name: &str| {
        let guest = bench.session.guest(name).expect("the guest");
        guest.stopped().unwrap_or_default()
    };
    other.lock().unwrap().items = vec![guests_list(1)];
    other.lock().unwrap().rows = vec![row_of_layer(id, no_fold())];
    let near = crate::RowsNear {
        panel: "other.list".to_string(),
        id: "l".to_string(),
        ranges: std::iter::once(0..1).collect(),
    };
    bench.session.set_rows_near(window, near);
    let panel = bench.registrar.find_panel("other.list").expect("the panel");
    panel.content(&crate::PanelView::new(&bench.session, window));
    assert!(stopped(&bench, "other").contains("is none"));
    says.lock().unwrap().rows = vec![row_of_layer(id, said("no fold"))];
    let (_, list, _) = drawer(&bench, window);
    assert_eq!(list.as_deref(), Some(own), "stopped, View's list stands");
    assert!(stopped(&bench, "shop").contains("fold"));
}

/// after a page turn an answer without a list leaves its place empty for 200 ms, so that
/// View's list does not come between two of theirs; then View's stands.
#[test]
fn the_place_of_the_list_waits_after_a_turn() {
    use crate::session::objects::{ListPlace, list_place};
    let of = |turned: Option<u64>, given| list_place(turned.map(Duration::from_millis), given);
    let at = [Some(0), Some(199), Some(200), None];
    assert_eq!(
        at.map(|turned| of(turned, Some(false))),
        [
            ListPlace::Empty,
            ListPlace::Empty,
            ListPlace::Own,
            ListPlace::Own
        ]
    );
    assert_eq!(at.map(|turned| of(turned, None)), [ListPlace::Own; 4]);
    assert_eq!(
        at.map(|turned| of(turned, Some(true))),
        [ListPlace::Given; 4]
    );

    let folder = Folder::new("layers-wait");
    let stub = Stub::inks();
    let says = Arc::default();
    let guest = Placed::new("shop", wire::PanelPlace::Structure, &says);
    let mut bench = placed_with(&folder, &stub, vec![guest]);
    let window = bench.window;
    bench.run("view.page.next", json!({}));
    bench.drain(&stub);
    bench.session.hold_objects(window);
    says.lock().unwrap().items = vec![said("above")];
    let (items, list, _) = drawer(&bench, window);
    assert_eq!((shows(&items, "above"), list), (true, None));
    assert!(
        bench.session.objects_wake().is_some(),
        "the end of the wait is told"
    );
    says.lock().unwrap().items = vec![guests_list(1)];
    assert_eq!(drawer(&bench, window).1.as_deref(), Some("shop.list"));
    assert!(bench.session.objects_wake().is_none());
}
