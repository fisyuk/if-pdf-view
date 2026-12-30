//! Barcodes (`view.barcodes`): its ids, its icons, the settings of its commands and what View's own
//! bench and tests ask it, and View's own guest, the frame alone ([`guest`]).

use std::sync::Arc;

use ifpdf_view_extension as wire;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wire::{Content, Failure, Query, Reach, Request, Response, Text};

use super::ask::{Again, CodesAsk, FrameAt, Handed, Work};
use super::frames::{
    Frames, Next, Sight, ask_held, done, look, look_piece, native, out_of_place, output,
    region_piece, save, settings, work_of,
};
use super::list::{ListedCode, frame_state, listed_codes};
use super::read::{AreaRead, Found, FoundCode, Look};
use super::records::{Record, gather};
use super::section::{
    Further, Rows, counted, counted_status, frame_layers_off, frame_marks, frame_said,
    frame_status, frame_tags, heading, just_read, list_marks, quiet_line, rows, toggle, tool_line,
};
use crate::common::{NoOutput, command};
use crate::{CodeRowsSettings, CodeShowSettings, CodesPageSettings, SwitchSettings};

pub const BARCODES: &str = "view.barcodes";
/// Its finder: View registers its frame's commands `barcodes.frame` and `barcodes.clear`.
pub const FINDER: &str = "barcodes";
/// Its tool.
pub const BARCODE: &str = "view.barcode";
pub const BARCODES_LIST: &str = "barcodes.list";
pub const BARCODES_SHOW: &str = "barcodes.show";
pub const BARCODES_ROWS: &str = "barcodes.rows";
pub const BARCODES_COPY: &str = "barcodes.copy";
pub const BARCODES_POPUPS: &str = "barcodes.popups";
pub const BARCODES_POPUP: &str = "barcodes.popup";
/// No command and declared nowhere: what the guest holds of a window's page, natively
/// ([`CodesHeld`]), for View's own bench and tests. What else a guest answers them so has an id that
/// begins with it.
pub const BARCODES_HELD: &str = "barcodes.held";

/// No command and declared nowhere: the status line's part that no check says,
/// a [`Response::Text`], empty with nothing to say.
///
/// [`Response::Text`]: ifpdf_view_extension::Response::Text
pub const BARCODES_ASIDE: &str = "barcodes.aside";

/// Five upright bars of unequal width.
pub const BARCODES_ICON: &str =
    "M4 5V19M7.5 5V19M8.5 5V19M12 5V19M15.5 5V19M16.5 5V19M17.5 5V19M20.5 5V19";
/// A frame's corners around a few bars.
pub const BARCODE_ICON: &str = "M3 7V3H7M17 3H21V7M21 17V21H17M7 21H3V17M7.5 7V17M9.5 7V17M11 7V17M13.5 7V17M15.5 7V17M16.5 7V17";

/// The settings of `barcodes.copy`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeCopySettings {
    /// The row, from 1.
    pub row: usize,
    /// The code of the row, from 1, as the "k of n" under the open row counts them; by default the
    /// one shown of the open row, the first of another.
    #[serde(default)]
    pub code: Option<usize>,
    /// The page of the row, from 1; the window's by default.
    #[serde(default)]
    pub page: Option<usize>,
}

/// The settings of `barcodes.popup`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PopupSettings {
    /// The code, from 1 as the frame's codes stand.
    pub code: usize,
    /// Open it to the full pop-up; false closes it.
    pub open: bool,
}

/// Its settings as kept, shared by every guest of Barcodes; the old key `barcode_popups` of the
/// arrangement is read once by View's `before` reader. Each is written only while it is not its
/// default.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Opening the section, or picking its tool, reads the page shown: in an
    /// extension that reads whole pages. View's own guest does nothing by it and writes it back as
    /// it was.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub page: bool,
    /// The pop-ups stand on the page.
    #[serde(skip_serializing_if = "Clone::clone")]
    pub popups: bool,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            page: false,
            popups: true,
        }
    }
}

/// What the guest holds of a page of a window, as the list is made ([`BARCODES_HELD`]).
pub struct CodesHeld {
    pub found: Arc<Found>,
    /// The pages with something to show, ascending.
    pub told: Vec<(usize, Arc<Found>)>,
    /// The open row and which of its codes was gone to.
    pub open: Option<(usize, usize)>,
    pub all: bool,
    /// What the frame held read; none where none is held.
    pub frame: Option<Arc<Found>>,
    /// The frames' looks of the page, a frame after another.
    pub framed: Vec<usize>,
    pub popup: Option<usize>,
}

/// View's own Barcodes, the frame alone: what the frames of a
/// document read, with each code's content and check; a code is wrong by its check digit alone.
pub fn guest() -> Box<dyn wire::Guest> {
    Box::new(FrameGuest::default())
}

#[derive(Default)]
struct FrameGuest {
    frames: Frames<()>,
}

/// The pages with something to show, ascending, each with its list.
type Pages = Vec<(usize, Arc<Found>)>;

/// What `barcodes.list` gives: the codes the frames read of a page. [`FrameList`]'s keys, and what
/// only View's own Barcodes says.
///
/// [`FrameList`]: super::list::FrameList
#[derive(Serialize, JsonSchema)]
struct OwnList {
    /// From 1.
    page: usize,
    codes: Vec<OwnCode>,
    /// The corners of each place that looks like a code and is not read, in millimeters.
    unread: Vec<[[f64; 2]; 4]>,
    /// The state of the frame held on the page, if any: `waiting`, `reading`, `read`, `stopped`
    /// or `failed`.
    frame: Option<&'static str>,
    /// How many layers are off in this window: a code on one of them is not found. 0 before the
    /// file's information is read.
    layers_off: usize,
}

/// A code of `barcodes.list`.
#[derive(Serialize, JsonSchema)]
struct OwnCode {
    #[serde(flatten)]
    code: ListedCode,
    /// true: something stands within 5 modules of an ITF-14 or a UPC-E; false says nothing of the
    /// zone.
    quiet_zone_not_free: bool,
}

/// What View's own Barcodes adds to a code's lines.
fn further(found: Option<&FoundCode>) -> Further {
    Further {
        before_turn: (found.and_then(|found| quiet_line(&found.code)))
            .into_iter()
            .collect(),
        ..Further::default()
    }
}

/// How many layers are off in a window.
fn layers_off(reach: &mut dyn Reach, window: u64) -> Result<usize, Failure> {
    match reach.ask(Query::Layers { window })? {
        wire::Answer::Layers(layers) => Ok(layers.map_or(0, |layers| layers.off)),
        _ => Err(out_of_place("layers")),
    }
}

impl FrameGuest {
    /// What the frames read of a page.
    fn list(&self, sight: &Sight, page: usize) -> Arc<Found> {
        let Some(record) = self.frames.record(sight, page) else {
            return Arc::default();
        };
        let framed = record.framed.iter();
        let asked = sight.asked(framed.clone().flat_map(|of| &of.read.plates));
        let told = record.own.get((record.version, asked), |(_, asked)| {
            gather(framed.map(|read| (read, true)), asked, &())
        });
        Arc::clone(&told.found)
    }

    fn told(&self, sight: &Sight) -> Pages {
        let pages = self.frames.pages(sight).into_iter();
        pages
            .map(|page| (page, self.list(sight, page)))
            .filter(|(_, found)| !found.rows.is_empty() || !found.unread.is_empty())
            .collect()
    }

    fn command(
        &mut self,
        reach: &mut dyn Reach,
        window: Option<u64>,
        id: &str,
        value: Value,
    ) -> Result<Response, Failure> {
        let window = window.ok_or_else(|| Failure::new("command.window").arg("id", id))?;
        let sight = self.frames.sight(reach, window)?;
        match id {
            BARCODES_POPUP => {
                let of: PopupSettings = settings(id, value)?;
                let held = ask_held(reach, window)?;
                let frame = held.map(|held| self.frames.frame(&sight, &held, &()));
                let count = frame.map_or(0, |told| told.found.codes.len());
                self.frames.popup(window, &of, count)
            }
            BARCODES_POPUPS => {
                let of: SwitchSettings = settings(id, value)?;
                let mut kept = sight.kept.clone();
                kept.popups = of.on.unwrap_or(!kept.popups);
                save(reach, &kept)
            }
            BARCODES_LIST => {
                let of: CodesPageSettings = settings(id, value)?;
                let page = sight.page_of(of.page)?;
                let held = ask_held(reach, window)?;
                let found = self.list(&sight, page);
                let codes = listed_codes(&found, &found).into_iter();
                // The word goes by the code's place, for the rows have an order of their own.
                let tight = |index: usize| found.codes.get(index).is_some_and(|of| of.code.tight);
                output(OwnList {
                    page,
                    codes: codes
                        .map(|(index, code)| OwnCode {
                            code,
                            quiet_zone_not_free: tight(index),
                        })
                        .collect(),
                    unread: found.unread.iter().map(|place| place.mm).collect(),
                    frame: frame_state(held.as_ref(), page),
                    layers_off: layers_off(reach, window)?,
                })
            }
            BARCODES_SHOW => {
                let of: CodeShowSettings = settings(id, value)?;
                let Some(row) = of.row else {
                    self.frames.window(window).open = None;
                    return done();
                };
                let page = sight.page_of(of.page)?;
                let found = self.list(&sight, page);
                self.frames.show(window, (page, row), of.go, &found)
            }
            BARCODES_ROWS => {
                let of: CodeRowsSettings = settings(id, value)?;
                self.frames.window(window).all = of.all;
                done()
            }
            BARCODES_COPY => {
                let of: CodeCopySettings = settings(id, value)?;
                let page = sight.page_of(of.page)?;
                let found = self.list(&sight, page);
                self.frames.copy(window, page, &of, &found)
            }
            BARCODES_HELD => {
                let of: CodesPageSettings = settings(id, value)?;
                let held = ask_held(reach, window)?;
                let page = of.page.or(sight.page()).unwrap_or(1);
                let frame = held.map(|held| self.frames.frame(&sight, &held, &()));
                let frame = frame.map(|told| Arc::clone(&told.found));
                let (found, told) = (self.list(&sight, page), self.told(&sight));
                let held = self.frames.held(&sight, (page, found), told, frame);
                Ok(Response::Native(wire::Native::new(held)))
            }
            // The frame's state where the pop-ups are off.
            BARCODES_ASIDE => {
                let held = ask_held(reach, window)?.filter(|_| !sight.kept.popups);
                let mut said = Vec::new();
                if let Some(held) = held {
                    let found = Arc::clone(&self.frames.frame(&sight, &held, &()).found);
                    said.extend(frame_status(&held, &found));
                    let none = found.codes.is_empty() && found.unread.is_empty();
                    if none && held.state == wire::HeldState::Read {
                        let off = frame_layers_off(&held, &found, layers_off(reach, window)?);
                        said.extend(
                            off.into_iter()
                                .flat_map(|off| [Text::Plain(". ".to_string()), off]),
                        );
                    }
                }
                Ok(Response::Text(Text::Join(said)))
            }
            _ => Err(Failure::new("command.unknown").arg("id", id)),
        }
    }

    /// The frame held: its region drawn and read by View, then its second looks.
    fn plan(
        &mut self,
        reach: &mut dyn Reach,
        window: u64,
        home: [f64; 4],
    ) -> Result<Option<wire::Piece>, Failure> {
        let sight = self.frames.sight(reach, window)?;
        let Some(page) = sight.page() else {
            return Ok(None);
        };
        // View refuses a frame too large, or of a page that cannot be drawn, and keeps one that waits
        // for the census: its region is given all the same.
        let Some(at) = native::<Option<FrameAt>>(reach, CodesAsk::Frame(window))? else {
            return Ok(Some(region_piece(page, home)));
        };
        let (due, left) = match self.frames.next(&sight, page, &at, |_| None) {
            Next::Region => return Ok(Some(region_piece(page, home))),
            Next::Look(due, left) => (due, left),
            Next::Read => {
                self.frames.end(window);
                return Ok(None);
            }
        };
        let work = Work {
            document: sight.document,
            layers: sight.layers,
            again: Again::Look(due.clone()),
            ppi: at.ppi,
            raster: (0, 0),
            frame: true,
        };
        look_piece(reach, (window, page), (work, left), &due).map(Some)
    }

    /// What View, or a job of the guest's own, read of a frame.
    fn found(
        &mut self,
        window: u64,
        piece: &wire::Piece,
        output: &wire::Output,
    ) -> Result<(), Failure> {
        if let wire::Output::Codes(handed) = output {
            let handed = handed.of::<Handed>().ok_or_else(|| out_of_place("found"))?;
            let of = (handed.document, handed.layers, piece.page);
            let read = Record::new(AreaRead::framed(handed.read.clone()), ());
            self.frames.region(window, of, read);
            return Ok(());
        }
        // Read already: what it gave came before.
        if matches!(output, wire::Output::Again) {
            return Ok(());
        }
        let work = work_of(piece)?;
        let looks = match (output, &work.again) {
            (wire::Output::Native(made), Again::Look(_)) => made.of::<Vec<Look>>().cloned(),
            // Over the memory's bound: its places not read.
            (wire::Output::Memory, Again::Look(due)) => Some(due.unread()),
            _ => None,
        };
        let looks = looks.ok_or_else(|| out_of_place("found"))?;
        self.frames.read(window, (work, piece.page), |of| {
            of.read.looked += 1;
            of.read.looks.extend(looks);
        });
        Ok(())
    }

    /// The rows under the check's icon.
    fn settings(&mut self, reach: &mut dyn Reach, window: u64) -> Result<Vec<Content>, Failure> {
        let sight = self.frames.sight(reach, window)?;
        let held = ask_held(reach, window)?;
        let tool = reach.ask(Query::Tool { window })?;
        let off = layers_off(reach, window)?;
        let told = self.told(&sight);
        let any = told.iter().any(|(_, found)| !found.codes.is_empty());
        let count = (sight.page().is_some() && any).then(|| counted(&told));
        let list = (sight.page()).map(|page| self.rows(&sight, page, told, (held.as_ref(), off)));
        Ok(vec![
            heading(count, None),
            tool_line(&tool),
            toggle("codes-popups", sight.kept.popups, BARCODES_POPUPS),
            Content::List(list.unwrap_or_default()),
        ])
    }

    /// The list; `off`: how many layers are off in the window.
    fn rows(
        &self,
        sight: &Sight,
        page: usize,
        told: Pages,
        (held, off): (Option<&wire::Held>, usize),
    ) -> Vec<Content> {
        let found = |held| Arc::clone(&self.frames.frame(sight, held, &()).found);
        // The row the frame held has just read.
        let just = held.filter(|held| held.state == wire::HeldState::Read);
        let just = just.and_then(|held| just_read(&found(held)));
        // The pages' lines stand where the rows are not all of the page shown.
        let pages = match told.iter().any(|(of, _)| *of != page) {
            true => told,
            false => vec![(page, self.list(sight, page))],
        };
        let mut out = rows(&Rows {
            page,
            pages: &pages,
            just,
            all: (self.frames.windows.get(&sight.window)).is_some_and(|of| of.all),
            open: &|page, found| self.frames.open(sight.window, page, found),
            further: &|page, index| {
                let list = pages.iter().find(|(of, _)| *of == page);
                further(list.and_then(|(_, found)| found.codes.get(index)))
            },
            notes: &|_| Vec::new(),
        });
        // What the frame's pop-up would say, where the pop-ups are off.
        let frame = held.filter(|held| !sight.kept.popups && held.page == page);
        if let Some(held) = frame {
            let found = found(held);
            let said = [
                frame_said(held, &found),
                frame_layers_off(held, &found, off),
            ];
            out.extend(said.into_iter().flatten().map(Content::Note));
        }
        out
    }

    /// The check's part of the status line: the codes the frames read, nothing where there is none.
    fn status(&mut self, reach: &mut dyn Reach, window: u64) -> Result<Text, Failure> {
        let sight = self.frames.sight(reach, window)?;
        let told = self.told(&sight);
        Ok(
            match told.iter().any(|(_, found)| !found.codes.is_empty()) {
                true => counted_status(&told, "status-codes"),
                false => Text::Join(Vec::new()),
            },
        )
    }

    /// What the check draws: the frame of every code read, and of each place not read.
    fn check_overlay(
        &mut self,
        reach: &mut dyn Reach,
        window: u64,
    ) -> Result<Vec<wire::Mark>, Failure> {
        let sight = self.frames.sight(reach, window)?;
        let told = self.told(&sight).into_iter();
        let marks = told.flat_map(|(page, found)| {
            list_marks(page, &found, self.frames.open(window, page, &found))
        });
        Ok(marks.collect())
    }

    fn overlay(&mut self, reach: &mut dyn Reach, window: u64) -> Result<Vec<wire::Mark>, Failure> {
        let sight = self.frames.sight(reach, window)?;
        let (Some(shows), Some(held)) = (&sight.shows, ask_held(reach, window)?) else {
            return Ok(Vec::new());
        };
        let told = self.frames.frame(&sight, &held, &());
        Ok(frame_marks(shows, &held, &told.found))
    }

    fn tags(&mut self, reach: &mut dyn Reach, window: u64) -> Result<Vec<wire::Tag>, Failure> {
        let sight = self.frames.sight(reach, window)?;
        let (Some(shows), Some(held)) = (&sight.shows, ask_held(reach, window)?) else {
            return Ok(Vec::new());
        };
        if !sight.kept.popups {
            return Ok(Vec::new());
        }
        let off = layers_off(reach, window)?;
        let told = self.frames.frame(&sight, &held, &());
        let listed = self.list(&sight, shows.page);
        let open = self.frames.windows.get(&window).and_then(|of| of.popup);
        let lists = (&*told.found, &*listed);
        let further = |index: usize| further(told.found.codes.get(index));
        let mut tags = frame_tags(shows, &held, lists, open, &further);
        // Under "No barcode found", the one line of the one pop-up.
        let off = frame_layers_off(&held, &told.found, off);
        if let (Some(off), Some(wire::Tag { rows, .. })) = (off, tags.first_mut())
            && let Content::List(rows) = rows
        {
            rows.push(Content::Label(off));
        }
        Ok(tags)
    }
}

impl wire::Guest for FrameGuest {
    fn declare(&self) -> wire::Declaration {
        let name = BARCODES.replace('.', "-");
        wire::Declaration {
            about: wire::About {
                id: BARCODES.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: format!("check-{name}"),
                // The words of a frame: `extension-<name>-about` is left to an extension that
                // stands in this place with texts of its own.
                about: format!("extension-{name}-frame-about"),
            },
            commands: vec![
                command::<PopupSettings, NoOutput>(BARCODES_POPUP, false),
                command::<SwitchSettings, NoOutput>(BARCODES_POPUPS, false),
                wire::CommandDecl {
                    title: Some("command-barcodes-list-frames".to_string()),
                    ..command::<CodesPageSettings, OwnList>(BARCODES_LIST, true)
                },
                wire::CommandDecl {
                    refused_waiting: true,
                    ..command::<CodeShowSettings, NoOutput>(BARCODES_SHOW, false)
                },
                command::<CodeRowsSettings, NoOutput>(BARCODES_ROWS, false),
                command::<CodeCopySettings, NoOutput>(BARCODES_COPY, false),
            ],
            tools: vec![wire::ToolDecl {
                id: BARCODE.to_string(),
                icon: wire::Icon(BARCODE_ICON.to_string()),
                shape: wire::PointerShape::Cross,
                frame: Some(FINDER.to_string()),
                ..Default::default()
            }],
            checks: vec![wire::CheckDecl {
                id: BARCODES.to_string(),
                group: wire::CheckGroup::Find,
                icon: wire::Icon(BARCODES_ICON.to_string()),
                tool: Some(BARCODE.to_string()),
            }],
            finders: vec![wire::FinderDecl {
                id: FINDER.to_string(),
                mcp: true,
                inks: false,
                refused_waiting: true,
            }],
            places: vec![wire::Place {
                point: wire::PlacePoint::Check,
                id: BARCODES.to_string(),
                after: "view.break".to_string(),
            }],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        Ok(match request {
            Request::Run {
                window,
                command,
                settings,
            } => return self.command(reach, window, &command, settings),
            // Made anew too: the records go by the document's number.
            Request::Opened { window, .. } | Request::Closed { window } => {
                self.frames.forget(window);
                Response::Done
            }
            Request::Page { window } => return self.frames.turned(reach, window),
            Request::Frame { .. }
            | Request::Linked { .. }
            | Request::Tabs { .. }
            | Request::Read { .. }
            | Request::Shown { .. }
            | Request::Simulation { .. }
            | Request::SimulationRefused { .. }
            | Request::SimulationOnOpenRefused { .. }
            | Request::SizeTaken { .. } => Response::Done,
            Request::Plan { window, frame, .. } => Response::Plan(match frame {
                Some(home) => self.plan(reach, window, home)?,
                None => None,
            }),
            Request::Work { piece, plates, .. } => {
                let work = work_of(&piece)?;
                let Again::Look(due) = &work.again else {
                    return Err(out_of_place("work"));
                };
                Response::Native(wire::Native::new(look(reach, &piece, (work, due), plates)))
            }
            Request::Found {
                window,
                piece,
                output,
                ..
            } => {
                self.found(window, &piece, &output)?;
                Response::Done
            }
            Request::CheckSettings { window, .. } => {
                Response::Contents(self.settings(reach, window)?)
            }
            Request::CheckStatus { window, .. } => Response::Text(self.status(reach, window)?),
            Request::CheckNote { .. } => Response::Note(None),
            Request::CheckOverlay { window, .. } => {
                Response::Marks(self.check_overlay(reach, window)?)
            }
            Request::Overlay { window, .. } => Response::Marks(self.overlay(reach, window)?),
            Request::Tags { window, .. } => Response::Tags(self.tags(reach, window)?),
            Request::Popup { .. } => Response::Popup(None),
            Request::Menu { .. } => Response::Menu(None),
            Request::Options { .. } => Response::Content(None),
            Request::Shape { .. } => Response::Shape(wire::PointerShape::Cross),
            Request::Aim { .. } => Response::Aim(wire::Aim::Away),
            Request::Pointer { .. } | Request::Key { .. } => Response::Reply(wire::Reply::Ignored),
            Request::Takes { .. } => Response::Takes(None),
            _ => return Err(out_of_place("request")),
        })
    }
}
