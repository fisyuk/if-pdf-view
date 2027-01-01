//! The report's snapshot, from the request to the draft. A picture belongs to
//! the document window it was asked for, a tab of a window of the system as that may be: the tab
//! shown when it comes back decides nothing. Where the tab is hidden, the window turns to it, as at
//! a click on it, and the picture is taken once that document's picture stands.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ifpdf_view_commands::WindowId;
use masonry::peniko::ImageData;

use crate::shell::Shell;

/// How long the document asked for may take to stand on the screen before its snapshot is given
/// up.
const WAIT: Duration = Duration::from_secs(30);

/// Between two looks at a document whose picture is awaited.
const LOOK: Duration = Duration::from_millis(50);

struct Asked {
    window: WindowId,
    until: Instant,
    /// Whether its tab was turned to for this picture: once, so that a person's turn away stays.
    turned: bool,
    /// The rounds the window of the system was busy with its passes.
    rounds: u32,
}

#[derive(Default)]
pub(crate) struct Shots {
    asked: Vec<Asked>,
    /// The thumbnail, with the picture of the draft it is of.
    thumbnail: Option<(Arc<Vec<u8>>, ImageData)>,
}

impl Shots {
    /// A picture of `window` asked, by `help.report`, the box or Retake.
    pub(crate) fn ask(&mut self, window: WindowId, now: Instant) {
        self.asked.retain(|asked| asked.window != window);
        self.asked.push(Asked {
            window,
            until: now + WAIT,
            turned: false,
            rounds: 0,
        });
    }

    /// Looks at each picture asked. One whose document stands in its window goes to `draw`, which
    /// draws it or says that it cannot yet, having seen to the next round itself; one that cannot
    /// come is given up. When to look again: at those whose document does not stand yet, and at
    /// once after one was given up, so that the Report window says so.
    pub(crate) fn round(
        &mut self,
        shell: &mut Shell,
        now: Instant,
        mut draw: impl FnMut(&mut Shell, WindowId, &mut u32) -> bool,
    ) -> Option<Instant> {
        let mut again: Option<Instant> = None;
        let mut look = |at: Instant| again = Some(again.map_or(at, |was| was.min(at)));
        for mut asked in std::mem::take(&mut self.asked) {
            let window = asked.window;
            let draft = shell.session().report_draft();
            let gone = shell.session().view(window).is_none();
            // The report is of another window by now, which has its own picture asked; or it
            // is closed to changes.
            let of_it = draft.reported() == Some(window) || gone && draft.reported().is_none();
            if !of_it {
                continue;
            }
            // A draft on its way takes no picture: the request is kept, to be met or told of once
            // a sending that failed or was stopped leaves the draft free. Past its time the round
            // that frees the draft finds it.
            if draft.busy() {
                if now < asked.until {
                    look(now + LOOK);
                }
                self.asked.push(asked);
                continue;
            }
            if gone || now >= asked.until {
                shell.refuse_report_snapshot();
                look(now);
                continue;
            }
            if shell.session().hidden(window) && !asked.turned {
                asked.turned = true;
                shell.turn_for_report(window);
            }
            let session = shell.session();
            // Every pane is in the picture.
            let mut panes = session.panes(window).iter();
            let stands = !session.hidden(window)
                && (!asked.turned || panes.all(|pane| session.picture_stands(*pane)));
            if !stands {
                look(now + LOOK);
            } else if draw(shell, window, &mut asked.rounds) {
                continue;
            }
            self.asked.push(asked);
        }
        again
    }

    /// The picture of `window` came, its PNG and its thumbnail: into the draft, and the thumbnail
    /// with it, or neither.
    pub(crate) fn came(
        &mut self,
        shell: &mut Shell,
        window: WindowId,
        png: Vec<u8>,
        thumbnail: ImageData,
    ) {
        if shell.session().view(window).is_none() {
            let reported = shell.session().report_draft().reported();
            if reported.is_none_or(|reported| reported == window) {
                shell.refuse_report_snapshot();
            }
        } else if shell.set_report_snapshot(window, png)
            && let Some(shot) = shell.session().report_draft().shot.clone()
        {
            self.thumbnail = Some((shot, thumbnail));
        }
    }

    /// The thumbnail of the picture the draft holds; none where it holds another or none.
    pub(crate) fn thumbnail(&self, shell: &Shell) -> Option<&ImageData> {
        let shot = shell.session().report_draft().shot.as_ref()?;
        let (of, thumbnail) = self.thumbnail.as_ref()?;
        Arc::ptr_eq(of, shot).then_some(thumbnail)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use ifpdf_view_commands::{Invocation, Registrar, ViewExtension, WindowId, WindowRequest};
    use serde_json::{Value, json};

    use super::{Shots, WAIT};
    use crate::shell::{OpenFrom, Shell};
    use crate::view::tests::{File, Stub, three_pages};

    /// Two documents as tabs of one window, the first shown: the driver's part without the windows
    /// of the system, each of which shows the tab of its row.
    struct Stage {
        shell: Shell,
        shots: Shots,
        tabs: [WindowId; 2],
        _files: [File; 2],
    }

    impl Stage {
        fn new() -> Stage {
            let mut registrar = Registrar::new();
            registrar.add(&ViewExtension).expect("View's extension");
            let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
                .expect("the shell starts");
            let first = shell.open_window();
            let tabs = [first, shell.open_tab_beside(first)];
            let files = ["report-shot-first", "report-shot-second"]
                .map(|name| File::new(name, &three_pages()));
            for (tab, file) in tabs.iter().zip(&files) {
                shell.set_place(*tab, 400.0, 300.0, 1.0, None);
                shell.open_path(*tab, file.path(), OpenFrom::CommandLine);
            }
            shell.settle();
            Stage {
                shell,
                shots: Shots::default(),
                tabs,
                _files: files,
            }
        }

        /// The command `id` in the tab shown, and the snapshots it asks for taken up.
        fn run(&mut self, id: &str, settings: Value) {
            let shown = self.shell.session().shown_tab(self.tabs[0]);
            let window = shown.unwrap_or(self.tabs[1]);
            let id = id.to_string();
            self.shell.run(window, Invocation { id, settings });
            for request in self.shell.take_requests() {
                if let WindowRequest::Snapshot(window) = request {
                    self.shots.ask(window, Instant::now());
                }
            }
            self.shell.settle();
        }

        /// The person turns to the second tab.
        fn turns_away(&mut self) {
            self.shell.turn_for_report(self.tabs[1]);
            self.shell.settle();
        }

        /// Rounds of the driver until no picture is awaited: the documents drawn, each as it stood.
        fn drawn(&mut self) -> Vec<WindowId> {
            let mut drawn = Vec::new();
            for _ in 0..10 {
                self.shots
                    .round(&mut self.shell, Instant::now(), |shell, window, _| {
                        let session = shell.session();
                        assert_eq!(session.shown_tab(window), Some(window), "its tab is shown");
                        assert!(session.picture_stands(window), "its picture stands");
                        drawn.push(window);
                        true
                    });
                // The screen has what the tabs show, so polls go on after a turn.
                self.shell.refreshed();
                self.shell.settle();
                if self.shots.asked.is_empty() {
                    break;
                }
            }
            drawn
        }

        /// The picture `name` of `window` comes back from its thread.
        fn comes(&mut self, window: WindowId, name: &str) {
            let thumbnail = crate::report_window::thumbnail(1, 1, vec![name.len() as u8; 4]);
            let png = name.as_bytes().to_vec();
            self.shots.came(&mut self.shell, window, png, thumbnail);
        }

        /// The draft's picture and the thumbnail the Report window shows.
        fn held(&self) -> (Option<String>, Option<u8>) {
            let shot = self.shell.session().report_draft().shot.as_ref();
            let thumbnail = self.shots.thumbnail(&self.shell);
            (
                shot.map(|png| String::from_utf8_lossy(png).into_owned()),
                thumbnail.map(|image| image.data.data()[0]),
            )
        }

        fn refused(&self) -> Option<&str> {
            let refusal = self.shell.session().report_draft().refusal.as_ref();
            refusal.map(|error| error.code)
        }
    }

    fn holds(name: &str) -> (Option<String>, Option<u8>) {
        (Some(name.to_string()), Some(name.len() as u8))
    }

    /// a picture asked for a document in a hidden tab, by Retake and by the box put on
    /// again, is taken of that document, its tab turned to. Defect: the picture was drawn of the
    /// tab shown and dropped, its thumbnail shown all the same.
    #[test]
    fn a_snapshot_of_a_hidden_tab_is_taken_of_it() {
        let mut stage = Stage::new();
        let [first, _] = stage.tabs;
        stage.run("help.report", json!({}));
        assert_eq!(stage.drawn(), [first]);
        stage.comes(first, "one");

        stage.turns_away();
        stage.run("report.retake", json!({}));
        assert_eq!(stage.drawn(), [first]);
        stage.comes(first, "three");
        assert_eq!(stage.held(), holds("three"));

        // The window enlarged while the tab was hidden: the picture kept is not of what it shows
        // now, so none is taken until the new one has come.
        stage.turns_away();
        stage.run("report.retake", json!({}));
        // The first round turns to the tab; its window of the system has not taken it over yet.
        stage
            .shots
            .round(&mut stage.shell, Instant::now(), |_, _, _| false);
        stage.shell.set_place(first, 1200.0, 900.0, 2.0, None);
        stage
            .shots
            .round(&mut stage.shell, Instant::now(), |_, _, _| {
                panic!("the picture kept is taken")
            });
        assert_eq!(stage.drawn(), [first]);

        // Sent words or none, a draft without a picture asks for one when the box comes on.
        let mut stage = Stage::new();
        let [first, _] = stage.tabs;
        stage.run("report.edit", json!({ "snapshot": false }));
        stage.run("help.report", json!({}));
        assert_eq!(stage.drawn(), []);
        stage.turns_away();
        stage.run("report.edit", json!({ "snapshot": true }));
        assert_eq!(stage.drawn(), [first]);
        stage.comes(first, "boxed");
        assert_eq!(stage.held(), holds("boxed"));
    }

    /// the tab shown when a picture comes back decides nothing; one of another document
    /// gets neither into the draft nor into the thumbnail.
    #[test]
    fn a_snapshot_belongs_to_the_document_it_was_asked_for() {
        let mut stage = Stage::new();
        let [first, second] = stage.tabs;
        stage.run("help.report", json!({}));
        assert_eq!(stage.drawn(), [first]);
        stage.turns_away();
        stage.comes(first, "one");
        assert_eq!(stage.held(), holds("one"));
        stage.comes(second, "other");
        assert_eq!(stage.held(), holds("one"));
    }

    /// the reported tab closed before its picture comes, drawn or not yet: the old picture
    /// stays, and the Report window says that none was taken.
    #[test]
    fn a_snapshot_of_a_closed_tab_is_told() {
        for drawn in [false, true] {
            let mut stage = Stage::new();
            let [first, _] = stage.tabs;
            stage.run("help.report", json!({}));
            assert_eq!(stage.drawn(), [first]);
            stage.comes(first, "one");
            stage.run("report.retake", json!({}));
            if drawn {
                assert_eq!(stage.drawn(), [first]);
            }
            stage.shell.close_window(first);
            stage.shell.settle();
            assert_eq!(stage.refused(), None);
            if drawn {
                stage.comes(first, "three");
            } else {
                assert_eq!(stage.drawn(), []);
            }
            assert_eq!(stage.refused(), Some("report.snapshot"), "drawn: {drawn}");
            assert_eq!(stage.held(), holds("one"));
        }

        // A document that does not stand in time, its tab turned away from: given up.
        let mut stage = Stage::new();
        let [first, _] = stage.tabs;
        stage.run("help.report", json!({}));
        assert_eq!(stage.drawn(), [first]);
        stage.comes(first, "one");
        stage.turns_away();
        stage.run("report.retake", json!({}));
        stage
            .shots
            .round(&mut stage.shell, Instant::now(), |_, _, _| false);
        stage.turns_away();
        for (later, told) in [(Duration::ZERO, None), (WAIT, Some("report.snapshot"))] {
            let now = Instant::now() + later;
            stage.shots.round(&mut stage.shell, now, |_, _, _| {
                panic!("a hidden tab taken")
            });
            assert_eq!(stage.refused(), told);
        }
        assert_eq!(stage.held(), holds("one"));
    }
}
