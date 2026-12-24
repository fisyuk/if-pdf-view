//! The trial extension of a pass over a page: it counts
//! the blocks and the tiles it is handed and the inks of the pieces it asks for, and reads nothing
//! of them. It stands on the interface alone, so it shows that the interface is enough for a pass.

#![allow(dead_code, reason = "each crate that takes it in uses a part of it")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use ifpdf_view_extension as wire;
use serde_json::json;

/// The resolution of the pass, where a test names no other.
pub const PPI: u32 = 400;

/// The pixels of a page and the blocks of it taken.
pub struct Taken {
    pub raster: (u32, u32),
    pub blocks: BTreeSet<usize>,
}

/// What a pass was told, and how many of its blocks may still be taken.
#[derive(Default)]
pub struct Told {
    /// The tiles handed over by [`wire::TilePass::taken`], by document: their places and inks, each
    /// with the times it came.
    pub tiles: BTreeMap<u64, BTreeMap<(u32, u32, String), usize>>,
    pub pages: BTreeMap<u64, Taken>,
    /// The blocks in the order they were handed over, each with its page.
    pub order: Vec<(usize, usize)>,
    pub forgotten: Vec<u64>,
    /// The pages whose tiles were let go.
    pub let_go: Vec<usize>,
    /// The keys of the passes that made the blocks handed over, and of those whose readings came
    /// back while this one was planned: of a long one with `/long` after it.
    pub made: BTreeSet<String>,
    pub read: Vec<String>,
    /// How each page was told to have ended when it was last asked what is read next of it.
    pub ended: BTreeMap<usize, Option<wire::PassEnd>>,
    /// Asked what it reads next of the page whose urgent reading ran.
    pub asked_beside: bool,
    /// The pixels and the plates asked whether they fit: once a page begun and a resolution.
    pub fitted: Vec<((u32, u32), usize)>,
    /// The pages' sizes in tiles the pass was asked to name its blocks for.
    pub asked: Vec<(u32, u32)>,
    /// Its calls that the promises of an order from the top are of, as they came.
    pub steps: Vec<Step>,
    /// The takes begun and those let through.
    pub begun: usize,
    pub through: usize,
}

/// A call of a pass, by its page and its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Take(usize, usize),
    /// The end of a take.
    Made(usize, usize),
    Taken(usize, usize),
    LetGo(usize),
}

/// A pass that counts tiles: a take waits in its job until it is let through.
#[derive(Default)]
pub struct Count {
    pub key: String,
    told: Mutex<Told>,
    gate: Condvar,
    /// Its urgent reading, due as soon as a block is drawn.
    pub reading: Arc<OneRead>,
    /// Its long reading, not urgent, due once the page is drawn or has ended.
    pub long: Arc<OneRead>,
    /// The call it panics in.
    pub breaks: OnceLock<&'static str>,
    /// The rows of the blocks it asks for, of the page's width; none: 4 tiles a side.
    pub rows: OnceLock<u32>,
    /// The order it asks its blocks in.
    pub order: OnceLock<wire::BlockOrder>,
    /// Its resolutions, and the most pixels of all plates it takes a page of; [`PPI`] and any.
    pub ppis: OnceLock<Vec<u32>>,
    pub most: OnceLock<u64>,
}

/// One reading of a pass, where it is due: held in its job until it is let go. An urgent one is
/// held also where View stops it; a long one then ends with nothing and stays due.
#[derive(Default)]
pub struct OneRead {
    due: AtomicBool,
    /// The page read now; 0: none.
    page: AtomicUsize,
    let_go: AtomicBool,
    pub begun: AtomicUsize,
}

impl OneRead {
    /// Due once more, held in its job until [`OneRead::let_go`].
    pub fn once(&self) {
        self.let_go.store(false, Ordering::SeqCst);
        self.due.store(true, Ordering::SeqCst);
    }

    pub fn let_go(&self) {
        self.let_go.store(true, Ordering::SeqCst);
    }

    /// The page whose reading runs, held; 0: none.
    pub fn page(&self) -> usize {
        self.page.load(Ordering::SeqCst)
    }

    pub fn begun(&self) -> usize {
        self.begun.load(Ordering::SeqCst)
    }

    fn due(&self) -> bool {
        self.due.load(Ordering::SeqCst)
    }

    /// Runs in the job of `page` until it is let go; false where it was stopped.
    fn run(&self, page: usize, stopped: Option<&dyn Fn() -> bool>) -> bool {
        self.begun.fetch_add(1, Ordering::SeqCst);
        if stopped.is_none() {
            self.due.store(false, Ordering::SeqCst);
        }
        self.page.store(page, Ordering::SeqCst);
        let mut whole = true;
        while whole && !self.let_go.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
            whole = !stopped.is_some_and(|stopped| stopped());
        }
        if whole {
            self.due.store(false, Ordering::SeqCst);
        }
        self.page.store(0, Ordering::SeqCst);
        whole
    }
}

/// What a pass made of a block: its key, the places and inks of the tiles.
type Made = (String, Vec<(u32, u32, String)>);

impl Count {
    pub fn told(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap()
    }

    fn enter(&self, call: &str) {
        assert!(
            self.breaks.get() != Some(&call),
            "the pass broke in `{call}`"
        );
    }

    pub fn let_through(&self, takes: usize) {
        self.told().through = takes;
        self.gate.notify_all();
    }

    /// Whether every tile of the page is handed over once a plate, of two plates or more.
    pub fn whole(&self, document: u64) -> bool {
        let told = self.told();
        let (Some(page), Some(tiles)) = (told.pages.get(&document), told.tiles.get(&document))
        else {
            return false;
        };
        let (wide, high) = page.raster;
        let inks: BTreeSet<&String> = tiles.keys().map(|(.., ink)| ink).collect();
        let places = (0..high)
            .step_by(256)
            .flat_map(|y| (0..wide).step_by(256).map(move |x| (x, y)));
        let all: BTreeSet<(u32, u32, String)> = places
            .flat_map(|(x, y)| inks.iter().map(move |ink| (x, y, ink.to_string())))
            .collect();
        inks.len() >= 2 && tiles.values().all(|times| *times == 1) && tiles.keys().eq(all.iter())
    }

    /// The documents whose blocks were taken, with their count.
    pub fn taken(&self) -> Vec<(u64, usize)> {
        let told = self.told();
        (told.pages.iter())
            .map(|(document, page)| (*document, page.blocks.len()))
            .collect()
    }

    /// The blocks of `page` in the order they were handed over.
    pub fn blocks(&self, page: usize) -> Vec<usize> {
        let told = self.told();
        let of = told.order.iter().filter(|(at, _)| *at == page);
        of.map(|(_, block)| *block).collect()
    }

    /// A take waits in its job.
    pub fn held(&self) -> bool {
        let told = self.told();
        told.begun > told.through
    }

    /// Whether a reading is due of `page`; of one whose reading failed none may be asked.
    fn due(&self, page: &wire::PassPage) -> Option<bool> {
        if page.ended == Some(wire::PassEnd::Broken) || !page.drawn.contains(&true) {
            return None;
        }
        let over = page.ended.is_some() || !page.drawn.contains(&false);
        match (self.reading.due(), self.long.due() && over) {
            (true, _) => Some(true),
            (false, true) => Some(false),
            (false, false) => None,
        }
    }
}

impl wire::TilePass for Count {
    fn ppis(&self) -> Vec<u32> {
        self.enter("ppis");
        self.ppis.get().cloned().unwrap_or(vec![PPI])
    }

    fn fits(&self, raster: (u32, u32), plates: usize) -> Result<(), wire::Failure> {
        self.enter("fits");
        self.told().fitted.push((raster, plates));
        let bytes = u64::from(raster.0) * u64::from(raster.1) * plates as u64;
        match self.most.get().is_some_and(|most| bytes > *most) {
            true => Err(wire::Failure::new("extension.failed").arg("reason", "too large")),
            false => Ok(()),
        }
    }

    fn block_tiles(&self, tiles: (u32, u32)) -> (u32, u32) {
        self.enter("block_tiles");
        self.told().asked.push(tiles);
        self.rows.get().map_or((4, 4), |rows| (tiles.0, *rows))
    }

    fn order(&self) -> wire::BlockOrder {
        self.order.get().copied().unwrap_or_default()
    }

    fn take(
        &self,
        page: &wire::PassPage,
        block: usize,
        tiles: &[wire::PassTile<'_>],
    ) -> wire::Native {
        self.enter("take");
        let mut told = self.told();
        told.begun += 1;
        told.steps.push(Step::Take(page.page, block));
        let own = told.begun;
        let mut through = self
            .gate
            .wait_while(told, |told| own > told.through)
            .unwrap();
        through.steps.push(Step::Made(page.page, block));
        let mut out: Vec<(u32, u32, String)> = Vec::new();
        for tile in tiles {
            for plate in &tile.plates {
                assert_eq!(plate.samples.len(), (tile.width * tile.height) as usize);
                out.push((tile.x, tile.y, plate.ink.to_string()));
            }
        }
        wire::Native::new::<Made>((self.key.clone(), out))
    }

    fn taken(&self, page: &wire::PassPage, block: usize, made: wire::Native) {
        self.enter("taken");
        let mut told = self.told();
        let (key, made) = made.into_inner::<Made>().unwrap();
        told.made.insert(key);
        told.order.push((page.page, block));
        told.steps.push(Step::Taken(page.page, block));
        let tiles = told.tiles.entry(page.document).or_default();
        for tile in made {
            *tiles.entry(tile).or_default() += 1;
        }
        let new = || Taken {
            raster: page.raster,
            blocks: BTreeSet::new(),
        };
        let of = told.pages.entry(page.document).or_insert_with(new);
        of.blocks.insert(block);
    }

    fn next(&self, page: &wire::PassPage) -> Option<wire::PassRead> {
        self.enter("next");
        self.told().ended.insert(page.page, page.ended);
        if self.reading.page() == page.page {
            self.told().asked_beside = true;
        }
        let urgent = self.due(page)?;
        let (reading, key) = match urgent {
            true => (Arc::clone(&self.reading), self.key.clone()),
            false => (Arc::clone(&self.long), format!("{}/long", self.key)),
        };
        let page = page.page;
        let breaks = self.breaks.get() == Some(&"run");
        let run = move |stopped: &dyn Fn() -> bool| {
            assert!(!breaks, "the pass broke in `run`");
            let whole = reading.run(page, (!urgent).then_some(stopped));
            whole.then(|| wire::Native::new(key))
        };
        Some(wire::PassRead {
            urgent,
            run: Box::new(run),
        })
    }

    fn let_tiles_go(&self, page: &wire::PassPage) {
        self.enter("let_tiles_go");
        let mut told = self.told();
        told.let_go.push(page.page);
        told.steps.push(Step::LetGo(page.page));
    }

    fn forget(&self, page: &wire::PassPage) {
        self.enter("forget");
        self.told().forgotten.push(page.document);
    }
}

/// A piece of a page the trial asks for by itself, once the pages asked are read.
#[derive(Clone)]
pub struct Look {
    pub key: &'static str,
    pub page: usize,
    pub region: [u32; 4],
    pub ppi: u32,
    pub red: bool,
}

/// The native pieces it asks for, and what came of them.
#[derive(Default)]
pub struct Looks {
    /// Those of a page still to come.
    pub due: Mutex<Vec<Look>>,
    /// The keys of those that came, each with the inks of its plates, the red light's empty; none
    /// for one over the bound of the memory.
    pub came: Mutex<Vec<(String, Option<Vec<String>>)>>,
    /// Whether a frame's piece is asked for in red.
    pub red: AtomicBool,
    /// The look of the inks each piece of a frame was asked for with, as the pieces came.
    pub framed: Mutex<Vec<String>>,
}

/// The trial: the two passes of its finder and its own pieces.
#[derive(Clone)]
pub struct Trial {
    declaration: wire::Declaration,
    finder: &'static str,
    /// Another document shown in its window, or another choice of layers, is searched too.
    follows: bool,
    pub passes: [Arc<Count>; 2],
    pub looks: Arc<Looks>,
}

impl Trial {
    /// The trial of `finder` as the extension `id`: `<finder>.read` begins the pass, of the first
    /// page, of `page` or of `pages` one after another, by the first of its passes or by that of
    /// the number `pass`; `<finder>.stop` ends it.
    pub fn new(id: &str, finder: &'static str) -> Trial {
        let passes = ["one", "other"].map(|which| {
            Arc::new(Count {
                key: format!("{finder}.{which}"),
                ..Default::default()
            })
        });
        // The word for a frame off the page is View's own of its own finder.
        let own = |words: &str| match finder {
            "barcodes" => String::new(),
            _ => format!("error-{finder}-outside = {words}\n"),
        };
        let table = |language: &str, words: &str| wire::TextTable {
            language: language.to_string(),
            ftl: format!("trial-{finder} = {words}\n{}", own(words)),
        };
        let command = |of: &str, settings| wire::CommandDecl {
            id: format!("{finder}.{of}"),
            settings,
            output: json!({ "type": "object" }),
            ..Default::default()
        };
        let number = json!({ "type": "integer" });
        let asked = json!({ "type": "object", "properties": {
            "page": number,
            "pages": { "type": "array", "items": number },
            "pass": number,
        } });
        // In the place of a built-in extension with a check it brings one of that id.
        let check = id.starts_with("view.").then(|| wire::CheckDecl {
            id: id.to_string(),
            group: wire::CheckGroup::Find,
            icon: wire::Icon::default(),
            tool: None,
        });
        let name = format!("trial-{finder}");
        let declaration = wire::Declaration {
            about: wire::About {
                id: id.to_string(),
                version: "2.0".to_string(),
                author: "The Shop".to_string(),
                name: name.clone(),
                about: name,
            },
            texts: vec![table("en", "Off the page"), table("ru", "Вне полосы")],
            commands: vec![
                command("read", asked),
                command("stop", json!({ "type": "object" })),
            ],
            finders: vec![wire::FinderDecl {
                id: finder.to_string(),
                inks: true,
                ..Default::default()
            }],
            checks: check.into_iter().collect(),
            ..Default::default()
        };
        Trial {
            declaration,
            finder,
            follows: true,
            passes,
            looks: Arc::default(),
        }
    }

    /// The trial whose takes all go through, and whose search is of the document it began in.
    pub fn open(id: &str, finder: &'static str) -> Trial {
        let mut trial = Trial::new(id, finder);
        trial.follows = false;
        for pass in &trial.passes {
            pass.let_through(usize::MAX);
        }
        trial
    }

    /// What makes its guest, for the registrar and for each job.
    pub fn maker(&self) -> impl Fn() -> Box<dyn wire::Guest> + Send + Sync + 'static {
        let trial = self.clone();
        move || {
            Box::new(Counter {
                trial: trial.clone(),
                window: None,
                reads: Vec::new(),
                at: 0,
                anew: false,
                far: Vec::new(),
            })
        }
    }
}

/// The trial's guest.
struct Counter {
    trial: Trial,
    /// The window it was asked in, the pages asked for and the number of their pass.
    window: Option<u64>,
    reads: Vec<usize>,
    at: usize,
    /// Asked since the last plan: a page that ended goes on.
    anew: bool,
    /// The pages of the pass as told at the last plan.
    far: Vec<wire::PageFar>,
}

impl Counter {
    fn pass(&self) -> &Arc<Count> {
        &self.trial.passes[self.at]
    }

    /// The piece of the pass over a page, or with no region the readings alone.
    fn block(&self, page: usize, region: [u32; 4]) -> wire::Piece {
        let pass: Arc<dyn wire::TilePass> = Arc::clone(self.pass()) as _;
        let reader = wire::Reader::Pass {
            key: self.pass().key.clone(),
            pass: wire::Native::new(pass),
        };
        piece(page, region, PPI, reader, false)
    }

    /// The next piece of the pages asked, then the readings due, then its own pieces.
    fn plan(&mut self) -> Option<wire::Piece> {
        let anew = std::mem::take(&mut self.anew);
        let of = |page: usize| self.far.iter().find(|far| far.page.page == page);
        // A page drawn whole is named until its readings are done; one that ended is not.
        let next = self.reads.iter().copied().find(|page| {
            of(*page).is_none_or(|far| {
                let left = far.next.is_some() || self.pass().due(&far.page).is_some();
                left && (anew || far.page.ended.is_none())
            })
        });
        if let Some(page) = next {
            return Some(self.block(page, [0, 0, u32::MAX, u32::MAX]));
        }
        let due = |far: &&wire::PageFar| self.pass().due(&far.page).is_some();
        if let Some(far) = self.far.iter().find(due) {
            return Some(self.block(far.page.page, [0; 4]));
        }
        let looks = self.trial.looks.due.lock().unwrap();
        let look = (looks.first()).filter(|look| self.reads.contains(&look.page))?;
        let reader = native(look.key.to_string());
        Some(piece(look.page, look.region, look.ppi, reader, look.red))
    }

    /// A frame's one piece, asked for again once the window's inks look another way.
    fn frame(
        &self,
        reach: &mut dyn wire::Reach,
        window: u64,
    ) -> Result<Option<wire::Piece>, wire::Failure> {
        let finder = self.trial.finder.to_string();
        let wire::Answer::Held(Some(held)) = reach.ask(wire::Query::Held { window, finder })?
        else {
            return Ok(None);
        };
        let look = inks(reach, window)?;
        if self.trial.looks.framed.lock().unwrap().last() == Some(&look) {
            return Ok(None);
        }
        let [x0, y0, x1, y1] = held.home.map(|side| side.max(0.0) * f64::from(PPI) / 72.0);
        let region = [x0.floor(), y0.floor(), x1.ceil(), y1.ceil()].map(|side| side as u32);
        let red = self.trial.looks.red.load(Ordering::SeqCst);
        Ok(Some(piece(held.page, region, PPI, native(look), red)))
    }
}

/// The look of a window's inks: their kinds and colors, and the substrate.
pub fn inks(reach: &mut dyn wire::Reach, window: u64) -> Result<String, wire::Failure> {
    Ok(match reach.ask(wire::Query::Inks { window })? {
        wire::Answer::Inks(Some(inks)) => format!("{:?} {:?}", inks.listed, inks.substrate),
        _ => String::new(),
    })
}

fn native(key: String) -> wire::Reader {
    wire::Reader::Native {
        key,
        input: wire::Native::new(()),
        left: 1,
        waits: false,
        document_store: false,
    }
}

fn piece(page: usize, region: [u32; 4], ppi: u32, reader: wire::Reader, red: bool) -> wire::Piece {
    wire::Piece {
        page,
        region,
        ppi,
        plates: Vec::new(),
        reader,
        red,
    }
}

impl wire::Guest for Counter {
    fn declare(&self) -> wire::Declaration {
        self.trial.declaration.clone()
    }

    fn handle(
        &mut self,
        reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        use wire::{Request, Response};
        Ok(match request {
            Request::Run {
                window,
                command,
                settings,
            } => {
                self.window = window;
                let number = |name: &str, or| settings[name].as_u64().map_or(or, |at| at as usize);
                self.at = number("pass", 0);
                self.anew = command.ends_with(".read");
                // What is asked is of what the window shows now, whatever was told before it.
                self.far.clear();
                let pages = settings["pages"].as_array().map(|pages| {
                    let pages = pages.iter().filter_map(serde_json::Value::as_u64);
                    pages.map(|page| page as usize).collect()
                });
                let pages = pages.unwrap_or_else(|| vec![number("page", 1)]);
                self.reads = if self.anew { pages } else { Vec::new() };
                Response::Output(json!({}))
            }
            Request::Plan {
                window,
                finder,
                frame: None,
            } => {
                let asked = reach.ask(wire::Query::Pass { window, finder })?;
                let wire::Answer::Pass(far) = asked else {
                    panic!("an answer out of place")
                };
                let others = !self.far.is_empty() && far.pages.is_empty();
                self.far = far.pages;
                if others && !self.trial.follows {
                    self.reads.clear();
                }
                let asked = self.window == Some(window);
                Response::Plan(asked.then(|| self.plan()).flatten())
            }
            Request::Plan {
                window,
                frame: Some(_),
                ..
            } => Response::Plan(self.frame(reach, window)?),
            Request::Work { plates, .. } => {
                let inks: Vec<String> = plates.into_iter().map(|plate| plate.ink).collect();
                Response::Native(wire::Native::new(inks))
            }
            Request::Found { piece, output, .. } => {
                let looks = &self.trial.looks;
                match (piece.reader, output) {
                    (wire::Reader::Pass { .. }, wire::Output::Native(made)) => {
                        let key = made.into_inner::<String>().unwrap();
                        self.pass().told().read.push(key);
                    }
                    (wire::Reader::Native { key, .. }, output) => {
                        let read = match output {
                            wire::Output::Native(made) => made.into_inner::<Vec<String>>(),
                            _ => None,
                        };
                        let mut due = looks.due.lock().unwrap();
                        match due.iter().position(|look| look.key == key) {
                            Some(at) => _ = due.remove(at),
                            None => looks.framed.lock().unwrap().push(key.clone()),
                        }
                        looks.came.lock().unwrap().push((key, read));
                    }
                    _ => {}
                }
                Response::Done
            }
            _ => Response::Done,
        })
    }
}
