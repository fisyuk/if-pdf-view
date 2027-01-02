//! The scenes of the help. `exported` exports the
//! shipped help and so draws every scene a page shows, in both languages at scale 2. `scenes` draws
//! the fixture scenes and the shipped scenes no page shows at scale 1, in English by the engine and
//! in Russian by the frame tests' drawing stub (the language moves the layout, not the document's
//! raster); a pass passes when its scene is drawn once settled and every callout lies inside the
//! crop. With `IFPDF_HELP_SCENES=<id,…>` `scenes` draws those alone, by the engine in both languages,
//! and `exported` does nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use ifpdf_view::{App, ExportError, Identity, Look, Stamp, draw_scene, update_sends};
use ifpdf_view_commands::Language;
use ifpdf_view_document::Document;
use ifpdf_view_drawing::{
    Composite, DrawError, EngineRender, OwnColor, PageBoxes, PlatesRequest, Render, ShownInks,
    Tile, WideColor, testing,
};
use ifpdf_view_help::{Help, parse_scene, site};
use ifpdf_view_updates::Https;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

/// The scenes whose commands need the document's raster: the engine draws both passes.
const RASTER: [&str; 0] = [];

/// The frame tests' drawing stub over the engine's page geometry.
struct Plates;

impl Render for Plates {
    fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
        testing::plates(d.hash(), EngineRender.raster(d, r.page, r.ppi)?, r)
    }

    fn composite(
        &self,
        _: &Document,
        t: &Tile,
        s: &ShownInks,
    ) -> Result<Composite<u16>, DrawError> {
        Ok(testing::composite(t, s))
    }

    fn tints(&self, _: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        Ok(testing::tints(equivalent))
    }

    fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
        Ok(testing::from_lab(lab))
    }

    fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
        Ok(testing::to_lab(color))
    }

    fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
        EngineRender.size(d, page)
    }

    fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
        EngineRender.raster(d, page, ppi)
    }

    fn boxes(&self, d: &Document, page: usize) -> Result<PageBoxes, DrawError> {
        EngineRender.boxes(d, page)
    }
}

/// The fixture scenes of `tests/fixtures/help/scenes`, by id.
fn fixtures() -> Vec<(String, String)> {
    let folder =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ifpdf-window/tests/fixtures/help/scenes");
    let mut scenes: Vec<(String, String)> = std::fs::read_dir(folder)
        .expect("the fixture scenes")
        .map(|entry| {
            let path = entry.expect("a fixture scene").path();
            let id = path
                .file_stem()
                .expect("a name")
                .to_string_lossy()
                .into_owned();
            (id, std::fs::read_to_string(&path).expect("a fixture scene"))
        })
        .collect();
    scenes.sort();
    scenes
}

#[test]
fn scenes() {
    let only: Option<Vec<String>> = std::env::var("IFPDF_HELP_SCENES")
        .ok()
        .map(|ids| ids.split(',').map(str::to_string).collect());
    let help = Help::builtin();
    // `exported` draws those a page shows.
    let shown = match only {
        Some(_) => Vec::new(),
        None => site::scenes(help),
    };
    let shipped = (help
        .scene_ids()
        .filter(|id| !shown.iter().any(|shown| shown == id)))
    .map(|id| {
        let text = help.scene(id).unwrap_or_default().to_string();
        (format!("shipped {id}"), id.to_string(), text)
    });
    let fixtures = (fixtures().into_iter()).map(|(id, text)| (format!("fixture {id}"), id, text));
    let mut failed = Vec::new();
    for (name, id, text) in shipped.chain(fixtures) {
        if only.as_ref().is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let scene = match parse_scene(&text) {
            Ok(scene) => scene,
            Err(error) => {
                failed.push(format!("{name}: line {}: {}", error.line, error.text));
                continue;
            }
        };
        for language in ["en", "ru"] {
            let engine = language == "en" || only.is_some() || RASTER.contains(&id.as_str());
            let render: Arc<dyn Render> = if engine {
                Arc::new(EngineRender)
            } else {
                Arc::new(Plates)
            };
            let look = Look {
                language: Language::new(language),
                scale: 1.0,
            };
            let began = Instant::now();
            match draw_scene(&scene, &[], render, &look, &AtomicBool::new(false)) {
                Ok(picture) => {
                    let (w, h) = (f64::from(picture.width), f64::from(picture.height));
                    let outside = (picture.callouts.iter()).position(|target| {
                        let [x0, y0, x1, y1] = target.rect;
                        x0 < 0.0 || y0 < 0.0 || x1 > w || y1 > h || x0 > x1 || y0 > y1
                    });
                    if let Some(n) = outside {
                        failed.push(format!("{name} {language}: callout {} outside", n + 1));
                    }
                    eprintln!(
                        "{name} {language}: drawn in {} ms, {}x{}",
                        began.elapsed().as_millis(),
                        picture.width,
                        picture.height
                    );
                }
                Err(error) => failed.push(format!("{name} {language}: {error}")),
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The files under `folder` by their path in it.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in std::fs::read_dir(next).expect("a folder of the export") {
            let path = entry.expect("an entry of the export").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let inside = path.strip_prefix(folder).expect("a file of the export");
            let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
            let bytes = std::fs::read(&path).expect("a file of the export");
            out.insert(parts.join("/"), bytes);
        }
    }
    out
}

/// The tags a fragment opens, each with its attributes. A `<` in a text would be escaped, so every
/// one here begins a tag.
fn tags(fragment: &str) -> Vec<(&str, Vec<(&str, &str)>)> {
    let mut out = Vec::new();
    for piece in fragment.split('<').skip(1) {
        let (tag, _) = piece.split_once('>').expect("a tag has its end");
        if let Some(closed) = tag.strip_prefix('/') {
            assert!(TAGS.contains(&closed), "</{closed}>");
            continue;
        }
        let (name, rest) = tag.split_once(' ').unwrap_or((tag, ""));
        let mut parts = rest.split('"');
        let mut attributes = Vec::new();
        while let (Some(key), Some(value)) = (parts.next(), parts.next()) {
            attributes.push((key.trim_matches([' ', '=']), value));
        }
        out.push((name, attributes));
    }
    out
}

/// The tags and attributes a fragment may have, and no other (the doc comment of
/// `ifpdf_view_help::site`).
const TAGS: [&str; 21] = [
    "h2",
    "h3",
    "p",
    "ul",
    "ol",
    "li",
    "table",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
    "strong",
    "em",
    "kbd",
    "a",
    "img",
    "figure",
    "figcaption",
    "aside",
    "span",
];
const ATTRIBUTES: [&str; 8] = [
    "id", "class", "href", "src", "alt", "width", "height", "lang",
];

/// The shipped help exported twice as a program that looks for updates does it: the same bytes, the
/// files the index lists and no other, and only marks, addresses and pictures the site can take.
#[test]
fn exported() {
    if std::env::var_os("IFPDF_HELP_SCENES").is_some() {
        return;
    }
    let base = std::env::temp_dir().join(format!("ifpdf-view-help-export-{}", std::process::id()));
    std::fs::create_dir(&base).expect("a temporary folder");
    let stamp = Stamp {
        version: "1.2.3".to_string(),
        view: "0123456789ab".to_string(),
        commit: "ba9876543210".to_string(),
    };
    let export = |name: &str| {
        // Its address is never asked: the export has no network.
        let source = Https::new("https://example.org/a", update_sends).expect("an address");
        let app = App::new(Identity::view()).updates(Arc::new(source), "public", &[[1; 32]][..]);
        let folder = base.join(name);
        app.export_help(&stamp, &folder).map(|()| files(&folder))
    };
    let first = export("first");
    let entries = Help::builtin().entries();
    if entries.iter().all(|entry| entry.dated.is_none()) {
        // A tree without git's history, as the public one is proved in.
        std::fs::remove_dir_all(&base).expect("the test's own folder");
        let Err(ExportError::Help(problems)) = first else {
            panic!(
                "What's New without a date is not exported: {:?}",
                first.err()
            );
        };
        assert_eq!(problems.len(), 1, "{problems:#?}");
        assert!(problems[0].contains("git dated no entry"), "{problems:?}");
        return;
    }
    let second = first.and_then(|first| Ok((first, export("second")?)));
    std::fs::remove_dir_all(&base).expect("the test's own folder");
    let (first, second) = second.unwrap_or_else(|error| panic!("{error}"));
    let names = |files: &BTreeMap<String, Vec<u8>>| files.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&first), names(&second));
    for (path, bytes) in &first {
        assert!(second[path] == *bytes, "{path}: other bytes");
    }

    let json = |path: &str| -> Value {
        serde_json::from_slice(&first[path]).unwrap_or_else(|error| panic!("{path}: {error}"))
    };
    let index = json("index.json");
    let list = |value: &Value| value.as_array().expect("an array").clone();
    let text = |value: &Value| value.as_str().expect("a text").to_string();
    let mut listed: Vec<String> = Vec::new();
    for file in list(&index["files"]) {
        let path = text(&file["path"]);
        let bytes = &first[&path];
        assert_eq!(file["bytes"], bytes.len(), "{path}");
        let hash: String = (Sha256::digest(bytes).iter())
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(file["sha256"], hash, "{path}");
        listed.push(path);
    }
    listed.push("index.json".to_string());
    listed.sort();
    assert_eq!(listed, names(&first));

    let addresses: BTreeSet<String> = list(&index["pages"])
        .iter()
        .map(|page| text(&page["address"]))
        .collect();
    // The ids of a fragment in its language, every mark of it checked.
    let marks = |of: &str, fragment: &str, language: &str| -> Vec<String> {
        let mut ids = Vec::new();
        for (tag, attributes) in tags(fragment) {
            assert!(TAGS.contains(&tag), "{of}: <{tag}>");
            for (key, value) in attributes {
                assert!(ATTRIBUTES.contains(&key), "{of}: {key} of <{tag}>");
                match key {
                    "id" => ids.push(value.to_string()),
                    "href" => {
                        let english = match language {
                            "ru" => value.strip_prefix("/ru"),
                            _ => Some(value),
                        };
                        let page = english.is_some_and(|english| addresses.contains(english));
                        assert!(page, "{of}: {value} is no page of the index");
                    }
                    "src" => {
                        let file = value.strip_prefix("/view/help/").unwrap_or(value);
                        assert!(first.contains_key(file), "{of}: {value} is no file");
                    }
                    _ => {}
                }
            }
        }
        let once: BTreeSet<&String> = ids.iter().collect();
        assert_eq!(once.len(), ids.len(), "{of}: an id twice in {ids:?}");
        ids
    };
    let fragment = |language: &str, id: &str| {
        String::from_utf8(first[&format!("{language}/{id}.html")].clone()).expect("UTF-8")
    };
    for page in list(&index["pages"]) {
        let id = text(&page["id"]);
        if id == "whats-new" {
            continue;
        }
        let ids = |language: &str| marks(&id, &fragment(language, &id), language);
        assert_eq!(
            ids("en"),
            ids("ru"),
            "{id}: the ids are the same in both languages"
        );
    }
    let news = json("whats-new.json");
    for entry in (list(&news["entries"]).iter()).chain(&list(&news["first_preview"])) {
        let name = text(&entry["name"]);
        for language in ["en", "ru"] {
            marks(&name, &text(&entry["html"][language]), language);
        }
    }
    let commands = fragment("en", "all-commands");
    assert!(
        commands.contains("Check for Updates…"),
        "the updates' commands are missing"
    );
}
