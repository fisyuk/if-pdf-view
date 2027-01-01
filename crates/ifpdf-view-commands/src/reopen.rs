//! `reopen.json` in the state folder:
//! what the windows show when the program ends to be replaced, read once by the next start,
//! whatever its version. And what is not kept: the values set by hand, told before the press.

use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use ifpdf_view_drawing::PictureProfile;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::extension::Text;
use crate::history::Spot;
use crate::problem::{Pdf, State};
use crate::session::simulation::Gift;
use crate::session::{Session, WindowId};
use crate::substrate::ViewSubstrate;
use crate::tabs::RowId;
use crate::texts::TextKey;
use crate::view::Zoom;

/// The file's name in the state folder.
pub const FILE: &str = "reopen.json";
/// The form this program writes and reads.
const VERSION: u32 = 1;
/// Older than this many seconds, a week, it is dropped.
const KEPT: u64 = 7 * 24 * 60 * 60;

/// Where a document window stands on the screen, as the Window tells it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    /// The frame's corner in pixels, on macOS the system's points times `scale`; none where the
    /// system tells no place (Wayland).
    pub position: Option<[i32; 2]>,
    /// The scale `position` was kept at; none in a list of the first release.
    #[serde(default)]
    pub scale: Option<f64>,
    /// The size inside the frame, in logical pixels.
    pub size: [f64; 2],
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub full_screen: bool,
}

/// Where a document stands among the tabs of its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptTab {
    /// The number of its row: the same for the documents of one window.
    row: u64,
    /// The place in the row, from 0, as the row stood when this was written.
    place: usize,
    shown: bool,
}

/// One document: a window of its own, or a tab of one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptWindow {
    pub place: Option<WindowPlace>,
    /// The file it shows or opens; none for an empty window and for a document of a host.
    pub file: Option<PathBuf>,
    /// None while the document is still being opened.
    pub(crate) spot: Option<Spot>,
    /// None in a list of a program without tabs: a window of its own.
    #[serde(default)]
    pub(crate) tab: Option<KeptTab>,
}

/// The documents by when they were last in front, the front one last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reopen {
    version: u32,
    /// When it was written, in seconds since 1970.
    at: u64,
    pub windows: Vec<KeptWindow>,
}

/// What the next start makes of a [`Reopen`].
#[derive(Clone, Debug, PartialEq)]
pub struct Again {
    /// The documents to open, the front one last, each with a file that is there. With none such,
    /// one empty window at the front one's place, so never none.
    pub windows: Vec<KeptWindow>,
    /// The names of the files that are gone, the front window's first.
    pub gone: Vec<String>,
}

/// One window to make of an [`Again`]: its tabs in their order, by their places in
/// [`Again::windows`], never none; and the one it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgainRow {
    pub tabs: Vec<usize>,
    pub shown: usize,
}

impl Again {
    /// The windows to make, the front one last. Tabs closed one by one were each written by the row
    /// of its time: of two at one place the one closed first stands first, of several shown the one
    /// closed last counts.
    pub fn rows(&self) -> Vec<AgainRow> {
        let tab_of = |at: usize| self.windows.get(at).and_then(|kept| kept.tab);
        let mut rows: Vec<(Option<u64>, AgainRow)> = Vec::new();
        for (at, kept) in self.windows.iter().enumerate() {
            let number = kept.tab.map(|tab| tab.row);
            let same = |(row, _): &(Option<u64>, _)| number.is_some() && *row == number;
            let (mut tabs, was) = match rows.iter().position(same) {
                Some(place) => {
                    let (_, row) = rows.remove(place);
                    (row.tabs, Some(row.shown))
                }
                None => (Vec::new(), None),
            };
            tabs.push(at);
            let is_shown = |at: &usize| tab_of(*at).is_none_or(|tab| tab.shown);
            // With the one shown gone, the one last in front.
            let shown = was
                .filter(|was| is_shown(was) && !is_shown(&at))
                .unwrap_or(at);
            rows.push((number, AgainRow { tabs, shown }));
        }
        (rows.into_iter().map(|(_, row)| row))
            .map(|mut row| {
                let place = |at: &usize| tab_of(*at).map_or(0, |tab| tab.place);
                row.tabs.sort_by_key(place);
                row
            })
            .collect()
    }
}

impl Reopen {
    /// What the next start makes of the list, `there` telling whether a file is still there.
    pub fn again(self, there: impl Fn(&Path) -> bool) -> Again {
        let place = self.windows.last().and_then(|kept| kept.place);
        let with_files = self.windows.into_iter().filter(|kept| kept.file.is_some());
        let (mut windows, lost): (Vec<_>, Vec<_>) =
            with_files.partition(|kept| kept.file.as_deref().is_some_and(&there));
        // One file of two windows is named once.
        let mut files: Vec<PathBuf> = Vec::new();
        for file in lost.into_iter().rev().filter_map(|kept| kept.file) {
            if !files.contains(&file) {
                tracing::info!(file = %file.display(), "did not open again");
                files.push(file);
            }
        }
        let gone = files.iter().map(|file| {
            let name = file.file_name().unwrap_or(file.as_os_str());
            name.to_string_lossy().into_owned()
        });
        let gone = gone.collect();
        if windows.is_empty() {
            windows.push(KeptWindow {
                place,
                file: None,
                spot: None,
                tab: None,
            });
        }
        Again { windows, gone }
    }

    /// Writes it into `folder` by a temporary file and a rename.
    pub fn write(&self, folder: &Path) -> io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let temporary = folder.join(format!("{FILE}.{}.tmp", std::process::id()));
        std::fs::write(&temporary, serde_json::to_vec(self)?)?;
        std::fs::rename(&temporary, folder.join(FILE))
    }

    /// Takes it from `folder` at the time `now`: only one of the copies that start at once has it,
    /// and it is emptied before any file is opened, so a file that brings the program down
    /// does so once. None is there, it does not read, or it is over a week old: none.
    pub fn claim(folder: &Path, now: u64) -> Option<Reopen> {
        let read = match take(&folder.join(FILE), File::try_lock) {
            Ok(bytes) if bytes.is_empty() => return None,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            read => read.and_then(|bytes| Ok(serde_json::from_slice::<Reopen>(&bytes)?)),
        };
        let mut reopen = read
            .inspect_err(|error| tracing::warn!(%error, "the files of the last run are not read"))
            .ok()?;
        if reopen.version != VERSION || now.saturating_sub(reopen.at) > KEPT {
            tracing::info!(at = reopen.at, "the files of an older run are not opened");
            return None;
        }
        for spot in reopen.windows.iter_mut().filter_map(|w| w.spot.as_mut()) {
            // The file is anybody's text: a turn and a scale of the view's own.
            spot.orientation = spot.orientation.turned(0);
            if let Zoom::Scale(by) | Zoom::Near(by) | Zoom::Pixels(by) = spot.zoom
                && by <= 0.0
            {
                spot.zoom = Zoom::Fit;
            }
        }
        Some(reopen)
    }

    /// Deletes it from `folder`: the program goes on after all.
    pub(crate) fn delete(folder: &Path) {
        if let Err(error) = std::fs::remove_file(folder.join(FILE))
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "the list of the files to open again is not deleted");
        }
    }
}

/// The bytes of the file at `path`, which is emptied; none for whoever comes second. A rename would
/// not tell the first from the second: on Windows it goes by the open file, so both go through. The
/// file is not deleted, for by then another copy may have put a new list at its path. In a folder
/// without locks two copies started at one moment may both have the bytes.
fn take(path: &Path, lock: impl Fn(&File) -> Result<(), TryLockError>) -> io::Result<Vec<u8>> {
    let mut file = File::options().read(true).write(true).open(path)?;
    match lock(&file) {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(Vec::new()),
        Err(TryLockError::Error(error)) => {
            tracing::warn!(%error, "the state folder has no locks: gone on as if alone");
        }
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    file.set_len(0)?;
    Ok(bytes)
}

/// Where the report of a problem stands at the program's end, one at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportRisk {
    /// Typed, neither sent nor saved, nor a zip of it as it stands on its way.
    Typed,
    Sending,
    /// The report is sent, its PDF on its way.
    Uploading,
    /// The report is sent, its PDF stopped on the way.
    Interrupted,
}

/// What of a person's work the program's end would cut or lose, beside the values set by hand
/// that [`Session::not_kept`] names: the one answer for the question at the end and for the
/// Update window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtRisk {
    pub report: Option<ReportRisk>,
    /// A file is being saved: a report's zip, a timing log, a key set.
    pub file: bool,
    /// An append writes a document's file: it hears no stop, so the end waits for it.
    pub append: bool,
}

/// Where the error of a save that failed is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailedSave {
    /// In the Report window.
    Report,
    /// In the Settings window, at the keyboard's part of Controls.
    Keys,
    /// In a document window.
    Window(WindowId),
}

/// What the session keeps for it.
#[derive(Default)]
pub(crate) struct Reopening {
    places: HashMap<RowId, WindowPlace>,
    /// The spot a window goes to once the opening of that generation shows its document.
    spots: HashMap<WindowId, (u64, Spot)>,
    /// The files that did not open again, told in the window once it opens nothing.
    gone: Option<(WindowId, String)>,
    /// The windows closed since the person has the command that installs the update by hand, the
    /// last one last; none before that.
    closed: Option<Vec<KeptWindow>>,
    /// The documents about to close that are among those already ([`Session::keep_row`]).
    kept: Vec<WindowId>,
}

impl Reopening {
    /// The opening `from` of a window begins again as `to`: the window goes to its spot with that one.
    pub(crate) fn follow(&mut self, window: WindowId, from: u64, to: u64) {
        if let Some((generation, _)) = self.spots.get_mut(&window)
            && *generation == from
        {
            *generation = to;
        }
    }
}

/// The text of an append under way among the work that runs: it hears no stop.
pub const WRITING: &str = "update-work-writing";

impl Reopening {
    /// The window of the system is gone.
    pub(crate) fn forget_place(&mut self, row: RowId) {
        self.places.remove(&row);
    }
}

impl Session {
    /// The place of a document window, told by the Window.
    pub fn set_window_place(&mut self, window: WindowId, place: WindowPlace) {
        if let Some(row) = self.row(window) {
            self.reopening_mut().places.insert(row, place);
        }
    }

    /// The windows by when they were last in front, the front one last.
    pub fn windows_by_front(&self) -> Vec<WindowId> {
        let mut windows = self.windows().to_vec();
        windows.sort_by_key(|window| self.front_order(*window));
        windows
    }

    /// The windows as they stand, by when they were last in front.
    pub fn windows_to_reopen(&self, at: u64) -> Reopen {
        let windows = self.windows_by_front();
        let windows = windows
            .iter()
            .filter_map(|window| self.window_as_is(*window));
        Reopen {
            version: VERSION,
            at,
            windows: windows.collect(),
        }
    }

    fn window_as_is(&self, window: WindowId) -> Option<KeptWindow> {
        // The tab Differences is no file; its second one is written as the one shown for it.
        if self.is_differences(window) {
            return None;
        }
        let view = self.view(window)?;
        // One being made anew shows the same file: the window is at its place all the while.
        let other = view.opening() && !self.makes_anew(window);
        let opens = other.then(|| self.opening_path(window)).flatten();
        let shown = || self.source_path(view.document()?);
        Some(KeptWindow {
            place: (self.row(window))
                .and_then(|row| self.reopening_ref().places.get(&row).copied()),
            spot: view.spot().filter(|_| opens.is_none()),
            file: opens.or_else(shown).map(Path::to_path_buf),
            tab: self.row(window).and_then(|row| {
                let place = (self.tabs(window).iter()).position(|tab| *tab == window)?;
                Some(KeptTab {
                    row: row.number(),
                    place,
                    shown: self.is_shown(window) || self.stands_for_shown(window),
                })
            }),
        })
    }

    /// From now on each window is kept as it stands when it closes: any end of the program may be
    /// the one before the installation by hand, and a desktop has its windows closed one by one.
    pub(crate) fn begin_closed(&mut self) {
        self.reopening_mut().closed.get_or_insert_default();
    }

    /// The window of the system `window` stands in is about to close with all its documents: each is
    /// kept as the row stands now, before the first leaves it.
    pub fn keep_row(&mut self, window: WindowId) {
        let mut tabs = self.tabs(window).to_vec();
        tabs.sort_by_key(|tab| self.front_order(*tab));
        for tab in &tabs {
            self.keep_closed(*tab);
        }
        self.reopening_mut().kept = tabs;
    }

    /// The document is about to close.
    pub(crate) fn keep_closed(&mut self, window: WindowId) {
        if self.reopening_ref().closed.is_none() || self.reopening_ref().kept.contains(&window) {
            return;
        }
        let kept = self.window_as_is(window);
        if let Some(closed) = &mut self.reopening_mut().closed {
            closed.extend(kept);
        }
    }

    /// The person works on: what was closed before stays closed.
    pub(crate) fn forget_closed(&mut self) {
        if let Some(closed) = &mut self.reopening_mut().closed {
            closed.clear();
        }
    }

    /// The list of the windows kept at their closing, taken at the program's end; none without any.
    pub fn take_closed(&mut self, at: u64) -> Option<Reopen> {
        let windows = self.reopening_mut().closed.take()?;
        (!windows.is_empty()).then_some(Reopen {
            version: VERSION,
            at,
            windows,
        })
    }

    /// The window, whose file has just been given to be opened, goes to the place `kept` has once
    /// its document shows.
    pub fn restore(&mut self, window: WindowId, kept: &KeptWindow) {
        let Some(view) = self.view(window) else {
            return;
        };
        let generation = view.opening_generation;
        if let Some(spot) = kept.spot {
            (self.reopening_mut().spots).insert(window, (generation, spot));
        }
    }

    /// Tells in `window`, once its own file is there, which `files` did not open again.
    pub fn tell_gone(&mut self, window: WindowId, files: &[String]) {
        self.reopening_mut().gone = Some((window, files.join(", ")));
    }

    /// Takes each window whose document came to its place; whether one moved.
    pub(crate) fn poll_reopening(&mut self) -> bool {
        let mut there = Vec::new();
        let mut spots = std::mem::take(&mut self.reopening_mut().spots);
        spots.retain(|window, (generation, spot)| {
            let Some(view) = self.view(*window) else {
                return false;
            };
            if view.opening_generation != *generation {
                return false;
            }
            // The place counts from the area's middle: it waits for the area and the page's size.
            match view.spot() {
                Some(here) if !view.opening() && here.center.is_some() => {
                    there.push((*window, *spot));
                    false
                }
                shown => view.opening() || shown.is_some(),
            }
        });
        self.reopening_mut().spots = spots;
        for (window, spot) in &there {
            self.go_to_spot(*window, spot);
        }
        let gone = self.reopening_mut().gone.take();
        let (told, waits) = match gone {
            Some((window, files)) if self.view(window).is_some_and(|v| v.opening()) => {
                (None, Some((window, files)))
            }
            gone => (gone, None),
        };
        self.reopening_mut().gone = waits;
        let tells = told.is_some();
        if let Some((window, files)) = told {
            self.refuse(window, Error::new("reopen.gone").arg("files", files));
        }
        tells || !there.is_empty()
    }

    /// What the program's end loses and does not bring back, a line a document; empty when there
    /// is nothing. What one press brings back is not named.
    pub fn not_kept(&self) -> Vec<Text> {
        let count = |id: &str, count: usize| {
            let args = vec![("number", count.to_string())];
            (count > 0).then(|| Text::Message {
                key: TextKey::message(id),
                args,
            })
        };
        let plain = |text: &str| Text::Plain(text.to_string());
        let windows = self.windows().iter().filter_map(|window| {
            let view = self.view(*window)?;
            let document = view.document()?;
            let inks = &view.inks;
            let substrate = view.substrate() != ViewSubstrate::default();
            let host = self.source_path(document).is_none();
            let layers = self.layers_of(*window).and_then(Result::ok);
            let configuration = layers.and_then(|layers| view.layers.picked(layers));
            // An extension's own: the profile it gave, which View stores nowhere. One the same as
            // the file's replaces nothing, and nothing is lost with it. Nor is one that stands for
            // the files opened, this one among them: the file opens again under it.
            let picture = self.picture_profile(document);
            let goes = |gift: &&Gift| {
                picture.is_some_and(|picture| {
                    matches!(picture, PictureProfile::Given { .. })
                        && !self.given_on_open(gift, picture)
                })
            };
            let profile = view.given().filter(goes).map(|gift| {
                let name = crate::remarks::named(&gift.profile.name).unwrap_or_default();
                let giver = self.guest(gift.by).map_or_else(
                    || plain(gift.by),
                    |guest| Text::Key(TextKey::message(&guest.about().name)),
                );
                let given = Text::Message {
                    key: TextKey::message("update-lost-profile"),
                    args: vec![("profile", name)],
                };
                Text::Join(vec![given, plain(" "), giver])
            });
            let lost = [
                count("update-lost-kinds", inks.own_values()),
                count("update-lost-hidden", inks.hidden_count()),
                configuration.map(|name| Text::Message {
                    key: TextKey::message("update-lost-configuration"),
                    args: vec![("name", name)],
                }),
                count("update-lost-layers", view.layers.changes.len()),
                count("update-lost-left-out", view.pages_left_out()),
                substrate.then(|| Text::Key(TextKey::message("update-lost-substrate"))),
                profile,
                count("update-lost-points", view.meter.points().len()),
                host.then(|| Text::Key(TextKey::message("update-lost-host"))),
            ];
            let unsaved = self.unsaved_work(*window).into_iter().map(|what| {
                let lead = Text::Key(TextKey::message("update-lost-unsaved"));
                Text::Join(vec![lead, plain(" "), what])
            });
            let lost: Vec<Text> = lost.into_iter().flatten().chain(unsaved).collect();
            let name = plain(view.document_name()?);
            let mut line = vec![name, plain(": ")];
            for (at, text) in lost.into_iter().enumerate() {
                line.extend((at > 0).then(|| plain(", ")));
                line.push(text);
            }
            (line.len() > 2).then_some(Text::Join(line))
        });
        let mut lines: Vec<Text> = windows.collect();
        let report = match self.at_risk().report {
            Some(ReportRisk::Typed) => Some("update-lost-report"),
            Some(ReportRisk::Interrupted) => Some("update-lost-pdf"),
            _ => None,
        };
        lines.extend(report.map(|id| Text::Key(TextKey::message(id))));
        lines
    }

    /// The report and the files the program's end would cut or lose now.
    pub fn at_risk(&self) -> AtRisk {
        let draft = self.report_draft();
        let words = [&draft.title, &draft.description];
        let typed = words.iter().any(|text| !text.trim().is_empty()) || !draft.pictures.is_empty();
        let sent = matches!(draft.state, State::Sent { .. });
        let kept = sent || draft.is_saved() || draft.taken() || self.report_ref().saves_it();
        let report = match draft.pdf {
            _ if draft.sending() => Some(ReportRisk::Sending),
            Pdf::Uploading { .. } => Some(ReportRisk::Uploading),
            Pdf::Interrupted { .. } => Some(ReportRisk::Interrupted),
            _ => (typed && !kept).then_some(ReportRisk::Typed),
        };
        AtRisk {
            report,
            file: self.log_saving() || self.report_saving() || self.exporting_keys(),
            append: self.append_writes(None),
        }
    }

    /// The draft's changes, where [`Session::not_kept`] has a line on the report.
    pub(crate) fn report_named(&self) -> Option<u64> {
        let report = self.at_risk().report;
        matches!(report, Some(ReportRisk::Typed | ReportRisk::Interrupted))
            .then(|| self.report_draft().changes())
    }

    /// The save that failed since the last call: the program's end is called off for it.
    pub fn take_failed_save(&mut self) -> Option<FailedSave> {
        let window = self.take_failed_log(None).map(FailedSave::Window);
        let keys = self.take_failed_export().then_some(FailedSave::Keys);
        let report = self.take_failed_zip().then_some(FailedSave::Report);
        report.or(keys).or(window)
    }

    /// [`Session::take_failed_save`] of the saves of `window` alone: its close, or another file in it,
    /// is called off.
    pub fn take_failed_save_of(&mut self, window: WindowId) -> Option<FailedSave> {
        self.take_failed_log(Some(window)).map(FailedSave::Window)
    }

    /// The work a person started and the program's end would cut, by its text. First of all an append
    /// that writes, which nobody can stop ([`WRITING`]): the end would wait for it, and the update's
    /// helper for the end.
    pub(crate) fn running_work(&self) -> Option<&'static str> {
        let risk = self.at_risk();
        if risk.append {
            return Some(WRITING);
        }
        match risk.report {
            Some(ReportRisk::Sending | ReportRisk::Uploading) => Some("update-work-report"),
            _ => risk.file.then_some("update-work-file"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs::{File, TryLockError};
    use std::io;
    use std::sync::{Arc, Barrier};

    use super::{KEPT, KeptWindow, Reopen, VERSION, WindowPlace, take};




    #[test]
    fn the_list_is_read_once() {
        let folder = std::env::temp_dir().join(format!("ifpdf-view-reopen-{}", std::process::id()));
        let kept = Reopen {
            version: VERSION,
            at: 1000,
            windows: vec![KeptWindow {
                place: Some(WindowPlace {
                    position: Some([-5, 7]),
                    scale: Some(2.0),
                    size: [800.0, 600.5],
                    maximized: false,
                    full_screen: true,
                }),
                file: Some("/a/label.pdf".into()),
                spot: None,
                tab: None,
            }],
        };
        let now = 1000 + KEPT;
        // What stands in the folder, by name and length: a red run tells it.
        let stood = || {
            let files = std::fs::read_dir(&folder)
                .unwrap()
                .map(|file| file.unwrap());
            let files = files.map(|file| (file.file_name(), file.metadata().unwrap().len()));
            files.collect::<Vec<(OsString, u64)>>()
        };
        let emptied: [(OsString, u64); 1] = [(super::FILE.into(), 0)];
        for round in 0..200 {
            kept.write(&folder).unwrap();
            let start = Arc::new(Barrier::new(4));
            let readers = [(); 4].map(|()| {
                let (folder, start) = (folder.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    Reopen::claim(&folder, now)
                })
            });
            let read = readers.map(|reader| reader.join().unwrap());
            let read: Vec<_> = read.iter().flatten().collect();
            assert_eq!(read, [&kept], "round {round}: {:?} stood", stood());
            assert_eq!(stood(), emptied, "round {round}");
        }

        kept.write(&folder).unwrap();
        assert_eq!(Reopen::claim(&folder, now + 1), None);
        std::fs::write(folder.join(super::FILE), b"{\"version\":1,").unwrap();
        assert_eq!(Reopen::claim(&folder, now), None);
        assert_eq!(stood(), emptied, "after a broken list");

        // A folder without locks: the list once all the same.
        kept.write(&folder).unwrap();
        let no_locks = |_: &File| Err(TryLockError::Error(io::ErrorKind::Unsupported.into()));
        let taken = [(); 2].map(|()| take(&folder.join(super::FILE), no_locks).unwrap());
        assert_eq!(taken, [serde_json::to_vec(&kept).unwrap(), Vec::new()]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// the list as the released version writes it, without the scale,
    /// is read; a new list holds it.
    #[test]
    fn the_list_of_the_first_release_is_read() {
        let released = concat!(
            r#"{"version":1,"at":1000,"windows":[{"place":{"position":[3892,2324],"#,
            r#""size":[1200.0,782.0],"maximized":false,"full_screen":false},"#,
            r#""file":"/a/label.pdf","spot":null}]}"#,
        );
        let mut read: Reopen = serde_json::from_str(released).unwrap();
        let mut place = WindowPlace {
            position: Some([3892, 2324]),
            scale: None,
            size: [1200.0, 782.0],
            maximized: false,
            full_screen: false,
        };
        assert_eq!(read.windows[0].place, Some(place));
        assert_eq!(read.clone().again(|_| true).windows, read.windows);
        place.scale = Some(2.0);
        read.windows[0].place = Some(place);
        let written = serde_json::to_string(&read).unwrap();
        assert!(written.contains(r#""scale":2.0"#), "{written}");
    }

    /// The windows the next start makes: one for each file that is there, in the kept order, two for
    /// a file kept twice; none for an empty one; one empty window, at the front one's place, only
    /// where no file is there. The files gone are named, the front window's first.
    #[test]
    fn a_window_for_each_file_that_is_there() {
        let kept = |at: i32, file: Option<&str>| KeptWindow {
            place: Some(WindowPlace {
                position: Some([at, at]),
                scale: None,
                size: [800.0, 600.0],
                maximized: false,
                full_screen: false,
            }),
            file: file.map(Into::into),
            spot: None,
            tab: None,
        };
        let [a, b] = [1, 2].map(|at| kept(at, Some(["/x/a.pdf", "/x/b.pdf"][at as usize - 1])));
        let lost = |at, name: &str| kept(at, Some(&format!("/gone/{name}")));
        let empty = |at| kept(at, None);
        let twice = KeptWindow {
            place: empty(3).place,
            ..a.clone()
        };
        let cases = [
            (
                "two files",
                vec![a.clone(), b.clone()],
                vec![a.clone(), b.clone()],
                vec![],
            ),
            (
                "the front one gone",
                vec![a.clone(), lost(3, "c.pdf")],
                vec![a.clone()],
                vec!["c.pdf"],
            ),
            (
                "one behind gone",
                vec![lost(3, "c.pdf"), b.clone()],
                vec![b.clone()],
                vec!["c.pdf"],
            ),
            (
                "all gone",
                vec![lost(3, "c.pdf"), lost(4, "d.pdf")],
                vec![empty(4)],
                vec!["d.pdf", "c.pdf"],
            ),
            (
                "an empty one in front",
                vec![a.clone(), b.clone(), empty(5)],
                vec![a.clone(), b.clone()],
                vec![],
            ),
            (
                "an empty one behind",
                vec![empty(5), b.clone()],
                vec![b],
                vec![],
            ),
            (
                "empty ones alone",
                vec![empty(5), empty(6)],
                vec![empty(6)],
                vec![],
            ),
            (
                "one file twice",
                vec![a.clone(), twice.clone()],
                vec![a, twice],
                vec![],
            ),
        ];
        for (name, windows, made, gone) in cases {
            let list = Reopen {
                version: VERSION,
                at: 1000,
                windows,
            };
            let again = list.again(|file| file.starts_with("/x"));
            assert_eq!(again.windows, made, "{name}");
            assert_eq!(again.gone, gone, "{name}");
        }
    }
}
