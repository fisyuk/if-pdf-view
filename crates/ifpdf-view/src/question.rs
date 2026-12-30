//! The window that asks or tells in the frame of the Update window, one thing at a time: what becomes
//! of unsaved work before its document goes, whether to end the program with work at risk,
//! then the settings file the start did not take, then the
//! question before files opened together make more than ten windows
//! with the groups that wait for an answer.

use std::collections::VecDeque;
use std::time::Instant;

use ifpdf_view_commands::reopen::{AtRisk, ReportRisk};
use ifpdf_view_commands::{Language, Platform, TextKey, Texts, Unsaved, WindowId};
use masonry::core::NewWidget;
use masonry::widgets::Flex;

use crate::shell::groups::Group;
use crate::store::Unread;
use crate::update_window::{self as frame, Asked, Line, State};
use crate::view::Tree;

/// The most windows or tabs a group opens unasked.
const MOST: usize = 10;

/// The most documents with unsaved work named one by one.
const NAMED: usize = 5;

/// Whether the group opens only after the question: each of its parts is a document's window or tab.
pub(crate) fn is_asked_of(group: &Group) -> bool {
    group.parts.len() > MOST
}

/// A group held until the question is answered, and the window it was given to.
#[derive(Debug)]
pub(crate) struct Held {
    pub(crate) window: WindowId,
    pub(crate) group: Group,
}

/// What is asked before something is left (`ending.rs`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Left {
    /// These documents have unsaved work.
    Unsaved(Vec<Unsaved>),
    /// The program's end, over this.
    Program(AtRisk),
    /// The document of this name goes, over this.
    Document(String, AtRisk),
}

/// What the window shows now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shown<'a> {
    Leave(&'a Left),
    Settings(&'a Unread),
    /// So many documents opened together, each in a window of its own, or in a tab.
    Documents(usize),
    Tabs(usize),
}

/// What waits to be shown: what a leaving would lose, the settings file not taken, and the groups held, those not answered yet,
/// the first asked about now, and those answered Yes.
#[derive(Debug, Default)]
pub(crate) struct Question {
    left: Option<Left>,
    unread: Option<Unread>,
    waiting: VecDeque<Held>,
    yes: Vec<Held>,
}

impl Question {
    pub(crate) fn ask(&mut self, held: Held) {
        self.waiting.push_back(held);
    }

    pub(crate) fn tell(&mut self, unread: Unread) {
        self.unread = Some(unread);
    }

    /// The question before something is left as the round has it; none: it is over. Whether one
    /// stood.
    pub(crate) fn leave(&mut self, left: Option<Left>) -> bool {
        std::mem::replace(&mut self.left, left).is_some()
    }

    /// What is shown now; none with nothing to ask or tell.
    pub(crate) fn shown(&self) -> Option<Shown<'_>> {
        let documents = |held: &Held| match (held.group.tabs, held.group.parts.len()) {
            (true, count) => Shown::Tabs(count),
            (false, count) => Shown::Documents(count),
        };
        (self.left.as_ref().map(Shown::Leave))
            .or_else(|| self.unread.as_ref().map(Shown::Settings))
            .or_else(|| self.waiting.front().map(documents))
    }

    /// The answer to what is shown. `None` while another waits, which is then shown in
    /// the same window: a window opened now would cover the question, and on Wayland nothing brings
    /// it forward again. Else the groups answered Yes, to open in the order they came.
    pub(crate) fn answer(&mut self, yes: bool) -> Option<Vec<Held>> {
        if self.left.take().is_none() && self.unread.take().is_none() {
            self.yes.extend(self.waiting.pop_front().filter(|_| yes));
        }
        (self.waiting.is_empty()).then(|| std::mem::take(&mut self.yes))
    }
}

/// The window's root, as the Update window's.
pub(crate) fn root(now: Instant) -> (NewWidget<Flex>, State) {
    frame::root(now)
}

/// The window shows `shown`; `app` is the program's name.
pub(crate) fn refresh(
    tree: &mut impl Tree,
    state: &mut State,
    (texts, language, platform, app): (&Texts, &Language, Platform, &str),
    shown: Shown<'_>,
) {
    let documents = match shown {
        Shown::Documents(documents) | Shown::Tabs(documents) => documents,
        Shown::Leave(_) | Shown::Settings(_) => 0,
    };
    let with = |id: &str, name: &'static str, value: String| {
        let args = [(name, value), ("app", app.to_string())];
        (texts.get(language, &TextKey::message(id), &args)).unwrap_or_default()
    };
    let say = |id: &str| with(id, "number", documents.to_string());
    let (lines, buttons) = match shown {
        Shown::Leave(Left::Unsaved(documents)) => {
            let word = |what: &ifpdf_view_commands::Text| what.words(Some(texts), language);
            let (head, lines, save) = match &documents[..] {
                [one] => {
                    let what = one.what.iter().map(word);
                    (
                        with("unsaved-title", "name", one.name.clone()),
                        (what.map(|what| with("unsaved-what", "what", what))).collect::<Vec<_>>(),
                        "unsaved-save",
                    )
                }
                _ => {
                    let named = documents.iter().take(NAMED).map(|of| {
                        let what: Vec<String> = of.what.iter().map(word).collect();
                        format!("{}: {}", of.name, what.join(", "))
                    });
                    let more = documents.len().saturating_sub(NAMED);
                    let more = (more > 0).then(|| with("unsaved-more", "number", more.to_string()));
                    (
                        with("unsaved-titles", "number", documents.len().to_string()),
                        named.chain(more).collect(),
                        "unsaved-save-all",
                    )
                }
            };
            let head = std::iter::once(Line::Head(head));
            (
                head.chain(lines.into_iter().map(Line::Text)).collect(),
                vec![
                    (say("open-many-cancel"), Asked::Close),
                    (say("unsaved-drop"), Asked::Drop),
                    (say(save), Asked::Yes),
                ],
            )
        }
        Shown::Leave(Left::Document(name, risk)) => {
            let text = match risk.append {
                true => "close-writing",
                false => "quit-file",
            };
            // Nothing stops an append: there is only the wait to call off.
            let yes = (!risk.append).then(|| (say("close-yes"), Asked::Yes));
            let cancel = (say("open-many-cancel"), Asked::Close);
            let head = with("close-title", "name", name.clone());
            (
                vec![Line::Head(head), Line::Text(say(text))],
                std::iter::once(cancel).chain(yes).collect(),
            )
        }
        Shown::Leave(Left::Program(risk)) => {
            // The command's own word on each system.
            let (title, yes) = match platform {
                Platform::Windows => ("exit-title", "exit-yes"),
                _ => ("quit-title", "quit-yes"),
            };
            let report = risk.report.map(|report| match report {
                ReportRisk::Typed => "quit-report",
                ReportRisk::Sending => "quit-sending",
                ReportRisk::Uploading | ReportRisk::Interrupted => "quit-pdf",
            });
            let texts = (report.into_iter())
                .chain(risk.file.then_some("quit-file"))
                .chain(risk.append.then_some("quit-writing"));
            let yes = (!risk.append).then(|| (say(yes), Asked::Yes));
            let cancel = (say("open-many-cancel"), Asked::Close);
            let head = std::iter::once(Line::Head(say(title)));
            (
                head.chain(texts.map(|id| Line::Text(say(id)))).collect(),
                std::iter::once(cancel).chain(yes).collect(),
            )
        }
        Shown::Documents(_) | Shown::Tabs(_) => (
            vec![
                Line::Head(say("open-many-title")),
                Line::Text(say(match shown {
                    Shown::Tabs(_) => "open-many-text-tabs",
                    _ => "open-many-text",
                })),
            ],
            vec![
                (say("open-many-cancel"), Asked::Close),
                (say("open-many-open"), Asked::Yes),
            ],
        ),
        Shown::Settings(unread) => {
            let head = match unread.newer {
                true => "settings-newer",
                false => "settings-unread",
            };
            let text = match unread.aside {
                true => "settings-aside",
                false => "settings-stuck",
            };
            (
                vec![
                    Line::Head(say(head)),
                    Line::Text(say(text)),
                    Line::Note(unread.path.display().to_string()),
                ],
                vec![
                    (say("update-show"), Asked::Show(unread.path.clone())),
                    (say("update-close"), Asked::Close),
                ],
            )
        }
    };
    let row = frame::row(buttons, platform, |asked| *asked == Asked::Close);
    frame::show(tree, state, frame::with(lines, row, None));
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use ifpdf_view_commands::reopen::{AtRisk, ReportRisk};
    use ifpdf_view_commands::{Language, Platform, Text, Unsaved, WindowId};
    use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};

    use super::{Held, Left, Question, Shown, is_asked_of, refresh, root};
    use crate::shell::record::tests::Bench;
    use crate::testing::default_property_set;
    use crate::update_window::tests::{pressed, told};
    use crate::update_window::{Asked, SIZE};

    /// `count` documents, a command file and the name of a file on a server.
    fn held(bench: &Bench, count: usize) -> Held {
        let documents = (0..count).map(|at| format!("{at}.pdf"));
        let files: Vec<_> = documents.chain(["p.plan".to_string()]).collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let (window, group) = bench.group(&files, &[(0, "r.pdf")]);
        Held { window, group }
    }

    /// What of the groups is given back to open: the documents, whether the command file is with the
    /// first, and the names left out.
    fn whole(groups: Vec<Held>) -> Vec<(usize, usize, usize)> {
        (groups.iter().map(|held| &held.group))
            .map(|group| (group.parts.len(), group.parts[0].len(), group.lost.len()))
            .collect()
    }



    #[test]
    fn many_windows_are_asked_about_first() {
        let bench = Bench::new(false);
        assert!(
            !is_asked_of(&held(&bench, 10).group),
            "a command file beside ten"
        );
        assert!(is_asked_of(&held(&bench, 11).group));

        for (yes, opens) in [(true, vec![(11, 2, 1)]), (false, vec![])] {
            let mut question = Question::default();
            question.ask(held(&bench, 11));
            assert_eq!(question.shown(), Some(Shown::Documents(11)));
            let over = question.answer(yes).map(whole);
            assert_eq!(over, Some(opens), "answered {yes}");
            assert_eq!(question.shown(), None);
        }

        // the question at the end goes before the group, and its Cancel gives it back.
        let mut question = Question::default();
        question.ask(held(&bench, 11));
        let file = AtRisk {
            file: true,
            ..AtRisk::default()
        };
        let left = Left::Program(file);
        question.leave(Some(left.clone()));
        assert_eq!(question.shown(), Some(Shown::Leave(&left)));
        assert!(question.answer(false).is_none());
        assert_eq!(question.shown(), Some(Shown::Documents(11)));
        let over = question.answer(true).map(whole);
        assert_eq!(over, Some(vec![(11, 2, 1)]));

        for first in [true, false] {
            for second in [true, false] {
                let mut question = Question::default();
                question.ask(held(&bench, 11));
                question.ask(held(&bench, 12));
                assert_eq!(
                    question.shown(),
                    Some(Shown::Documents(11)),
                    "the one that came first"
                );
                assert!(question.answer(first).is_none(), "nothing opens yet");
                assert_eq!(question.shown(), Some(Shown::Documents(12)));
                let over = question.answer(second).map(whole);
                let groups = [(first, (11, 2, 1)), (second, (12, 2, 1))];
                let opens = groups.into_iter().filter(|(yes, _)| *yes);
                let opens: Vec<_> = opens.map(|(_, group)| group).collect();
                assert_eq!(over, Some(opens), "answered {first}, {second}");
            }
        }
    }

    /// the words of the question and what its buttons ask, Open the main one, which
    /// stands last. Defect: a plural that does not agree.
    #[test]
    fn the_question_names_the_number() {
        let bench = Bench::new(false);
        let texts = bench.shell.texts();
        let (root, mut state) = root(Instant::now());
        let mut params = TestHarnessParams::default();
        params.window_size = (SIZE.0 as u32, SIZE.1 as u32).into();
        params.max_screenshot_size = 16 * TestHarnessParams::KIBIBYTE;
        let mut harness = TestHarness::create_with(default_property_set(), root, params);
        let rows = [
            (
                Language::ENGLISH,
                11,
                "Open 11 documents?",
                ["Cancel", "Open"],
            ),
            (
                Language::RUSSIAN,
                11,
                "Открыть 11 документов?",
                ["Отмена", "Открыть"],
            ),
            (
                Language::RUSSIAN,
                21,
                "Открыть 21 документ?",
                ["Отмена", "Открыть"],
            ),
            (
                Language::RUSSIAN,
                22,
                "Открыть 22 документа?",
                ["Отмена", "Открыть"],
            ),
        ];
        for (language, count, head, [cancel, open]) in rows {
            let buttons = [(cancel, Asked::Close), (open, Asked::Yes)];
            let mut buttons = buttons.map(|(name, asked)| (name.to_string(), asked));
            // on Windows the act stands first.
            for platform in [Platform::Linux, Platform::Windows] {
                let of = (texts, &language, platform, "ifPDF View");
                refresh(&mut harness, &mut state, of, Shown::Documents(count));
                assert_eq!(state.head(), head);
                assert_eq!(pressed(&mut harness, &state), buttons, "{head}");
                buttons.reverse();
            }
        }
        // at the end each system's own word; the lines are of what is at risk.
        let risk = AtRisk {
            report: Some(ReportRisk::Typed),
            file: true,
            ..AtRisk::default()
        };
        for (language, platform, head, buttons) in [
            (
                Language::ENGLISH,
                Platform::MacOs,
                "Quit ifPDF View?",
                [("Cancel", Asked::Close), ("Quit", Asked::Yes)],
            ),
            (
                Language::ENGLISH,
                Platform::Windows,
                "Exit ifPDF View?",
                [("Exit", Asked::Yes), ("Cancel", Asked::Close)],
            ),
            (
                Language::RUSSIAN,
                Platform::Windows,
                "Выйти из ifPDF View?",
                [("Выйти", Asked::Yes), ("Отмена", Asked::Close)],
            ),
        ] {
            let of = (texts, &language, platform, "ifPDF View");
            let left = Left::Program(risk);
            refresh(&mut harness, &mut state, of, Shown::Leave(&left));
            assert_eq!(state.head(), head);
            let buttons = buttons.map(|(name, asked)| (name.to_string(), asked));
            assert_eq!(pressed(&mut harness, &state), buttons, "{head}");
        }

        // the documents with unsaved work, five of them by name, *Don't Save* apart from
        // *Save*. Defects: a list without end; a button that ends a write.
        let work = |at: usize| Unsaved {
            window: WindowId(at as u64),
            name: format!("Label {at}.pdf"),
            what: vec![Text::Plain(format!("{at} notes"))],
        };
        let (one, seven) = (vec![work(2)], (1..=7).map(work).collect::<Vec<_>>());
        let append = AtRisk {
            append: true,
            ..AtRisk::default()
        };
        let closes = Left::Document("Label 2.pdf".to_string(), append);
        let cancel = || ("Cancel", Asked::Close);
        let drop = || ("Don't Save", Asked::Drop);
        let save_all = ("Save All", Asked::Yes);
        for (left, platform, lines, buttons) in [
            (
                Left::Unsaved(one),
                Platform::Linux,
                vec!["Save changes to “Label 2.pdf”?", "Not saved: 2 notes."],
                vec![cancel(), drop(), ("Save", Asked::Yes)],
            ),
            (
                Left::Unsaved(seven.clone()),
                Platform::Windows,
                vec![
                    "Save changes to 7 documents?",
                    "Label 1.pdf: 1 notes",
                    "Label 2.pdf: 2 notes",
                    "Label 3.pdf: 3 notes",
                    "Label 4.pdf: 4 notes",
                    "Label 5.pdf: 5 notes",
                    "and 2 more",
                ],
                vec![save_all, drop(), cancel()],
            ),
            (
                Left::Program(append),
                Platform::MacOs,
                vec![
                    "Quit ifPDF View?",
                    "A document is still being written. ifPDF View closes when that is done.",
                ],
                vec![cancel()],
            ),
            (
                closes,
                Platform::MacOs,
                vec![
                    "Close “Label 2.pdf”?",
                    "The document is still being written. It closes when that is done.",
                ],
                vec![cancel()],
            ),
        ] {
            let of = (texts, &Language::ENGLISH, platform, "ifPDF View");
            refresh(&mut harness, &mut state, of, Shown::Leave(&left));
            assert_eq!(told(&state), lines);
            let named = |(name, asked): (&str, Asked)| (name.to_string(), asked);
            let buttons: Vec<_> = buttons.into_iter().map(named).collect();
            assert_eq!(pressed(&mut harness, &state), buttons, "{lines:?}");
        }
        let of = (texts, &Language::RUSSIAN, Platform::Linux, "ifPDF View");
        let left = Left::Unsaved(seven);
        refresh(&mut harness, &mut state, of, Shown::Leave(&left));
        assert_render_snapshot!(harness, "question_1_unsaved");
    }
}
