//! The question before files opened together make more than ten windows:
//! the groups that wait for an answer, and what the
//! window shows, in the frame of the Update window.

use std::collections::VecDeque;
use std::time::Instant;

use ifpdf_view_commands::{Language, Platform, TextKey, Texts, WindowId};
use masonry::core::NewWidget;
use masonry::widgets::Flex;

use crate::shell::groups::Group;
use crate::update_window::{self as frame, Asked, Line, State};
use crate::view::Tree;

/// The most windows a group opens unasked.
const MOST: usize = 10;

/// Whether the group opens only after the question: each of its parts is a document's window.
pub(crate) fn is_asked_of(group: &Group) -> bool {
    group.parts.len() > MOST
}

/// A group held until the question is answered, and the window it was given to.
#[derive(Debug)]
pub(crate) struct Held {
    pub(crate) window: WindowId,
    pub(crate) group: Group,
}

/// The groups held: those not answered yet, the first asked about now, and those answered Yes.
#[derive(Debug, Default)]
pub(crate) struct Question {
    waiting: VecDeque<Held>,
    yes: Vec<Held>,
}

impl Question {
    pub(crate) fn ask(&mut self, held: Held) {
        self.waiting.push_back(held);
    }

    /// How many documents are asked about now; none with nothing to ask.
    pub(crate) fn documents(&self) -> Option<usize> {
        self.waiting.front().map(|held| held.group.parts.len())
    }

    /// The answer about the first group. `None` while another waits, which is then asked about in
    /// the same window: a window opened now would cover the question, and on Wayland nothing brings
    /// it forward again. Else the groups answered Yes, to open in the order they came.
    pub(crate) fn answer(&mut self, yes: bool) -> Option<Vec<Held>> {
        self.yes.extend(self.waiting.pop_front().filter(|_| yes));
        (self.waiting.is_empty()).then(|| std::mem::take(&mut self.yes))
    }
}

/// The window's root, as the Update window's.
pub(crate) fn root(now: Instant) -> (NewWidget<Flex>, State) {
    frame::root(now)
}

/// The window asks about `documents` files.
pub(crate) fn refresh(
    tree: &mut impl Tree,
    state: &mut State,
    (texts, language, platform): (&Texts, &Language, Platform),
    documents: usize,
) {
    let say = |id: &str| {
        let args = [("number", documents.to_string())];
        (texts.get(language, &TextKey::message(id), &args)).unwrap_or_default()
    };
    let lines = vec![
        Line::Head(say("open-many-title")),
        Line::Text(say("open-many-text")),
    ];
    let buttons = vec![
        (say("open-many-cancel"), Asked::Close),
        (say("open-many-open"), Asked::Yes),
    ];
    let row = frame::row(buttons, platform, |asked| *asked == Asked::Close);
    frame::show(tree, state, frame::with(lines, row, None));
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use ifpdf_view_commands::{Language, Platform};
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::{Held, Question, is_asked_of, refresh, root};
    use crate::shell::record::tests::Bench;
    use crate::testing::default_property_set;
    use crate::update_window::tests::pressed;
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
            assert_eq!(question.documents(), Some(11));
            let over = question.answer(yes).map(whole);
            assert_eq!(over, Some(opens), "answered {yes}");
            assert_eq!(question.documents(), None);
        }

        for first in [true, false] {
            for second in [true, false] {
                let mut question = Question::default();
                question.ask(held(&bench, 11));
                question.ask(held(&bench, 12));
                assert_eq!(question.documents(), Some(11), "the one that came first");
                assert!(question.answer(first).is_none(), "nothing opens yet");
                assert_eq!(question.documents(), Some(12));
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
                let of = (texts, &language, platform);
                refresh(&mut harness, &mut state, of, count);
                assert_eq!(state.head(), head);
                assert_eq!(pressed(&mut harness, &state), buttons, "{head}");
                buttons.reverse();
            }
        }
    }
}
