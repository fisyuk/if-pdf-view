//! What comes of a leaving:
//! the program ends, a window closes or takes another file, or it waits for a save, asks, or stays.
//! Without a window: fed with what is at risk and the time.

use std::time::{Duration, Instant};

use ifpdf_view_commands::WindowId;
use ifpdf_view_commands::reopen::{AtRisk, FailedSave};

/// How long a leaving waits for a file being saved before it asks; the bound the program's end has
/// for its own waits too (`EXIT_WAIT` in `app.rs`).
const WAIT: Duration = Duration::from_secs(2);

/// Who ends the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// Quit, or the closing of the last document window.
    Person,
    /// The system, on macOS: Quit of the Dock's menu, another program, a log-out.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    System,
    /// An update that takes the program's place: its own window has named what is lost.
    Update,
}

/// What is left: one at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Leave {
    #[default]
    Program,
    /// A document window that closes and is not the last one.
    Window(WindowId),
    /// The document of a window, for another file or another version in its place.
    File(WindowId),
}

impl Leave {
    /// The window whose document alone goes.
    pub(crate) fn window(self) -> Option<WindowId> {
        match self {
            Leave::Program => None,
            Leave::Window(window) | Leave::File(window) => Some(window),
        }
    }
}

/// What a round sees of what is left.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Seen {
    /// Of the whole program, whatever is left.
    pub(crate) risk: AtRisk,
    /// The save that failed since the last round.
    pub(crate) failed: Option<FailedSave>,
    /// An append writes there: it hears no stop.
    pub(crate) writes: bool,
    /// A save the person asked for there has not ended.
    pub(crate) saves: bool,
    /// So many documents there have unsaved work.
    pub(crate) unsaved: usize,
    /// An extension said that its save does not take place, or that it cannot put its draft away.
    pub(crate) stays: bool,
    /// An extension has something not put away there.
    pub(crate) holds: bool,
}

/// What a round does about the leaving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Nothing,
    /// Look again then: a file is being saved. No question stands.
    Wait(Instant),
    /// An extension puts something away, and nothing is asked. `tell`: it is to hear of this try.
    Hold {
        tell: bool,
    },
    /// The question stands, `forward` where it is to come to the front.
    Ask {
        ask: Ask,
        forward: bool,
    },
    /// The leaving is called off; the window that tells of the failed save, or of the report,
    /// comes to the front.
    Stay(Option<FailedSave>),
    /// The program ends.
    End,
    /// The window closes, or what takes its document's place comes.
    Go(Leave),
}

/// What is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// Whether the unsaved work of the documents is saved.
    Unsaved,
    /// Whether to go on over this; over an append only to stay.
    Risk(AtRisk),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Off,
    /// For a file, until then.
    Waits(Instant),
    /// The question on the documents' unsaved work stands; `away` as below.
    Documents { away: bool },
    /// The sentence on a save of a document stands.
    Saves,
    /// The question on the report and View's own files stands.
    Asks {
        /// A report was among the lines.
        report: bool,
        /// Another window of View has gained the focus since the question came.
        away: bool,
    },
    /// All is asked, and an extension puts something away, for as long as it takes.
    Holds,
    /// The person said to go on: the next round looks what else there is.
    GoesOn,
    /// The next round does it.
    Answered(Act),
}

/// A leaving, from its beginning to the answer.
#[derive(Debug, Default)]
pub(crate) struct Ending {
    leave: Leave,
    stage: Stage,
    /// The person gave up the report and View's own files: they are not asked about again.
    agreed: bool,
    /// The person gave up the saves under way, and they were told to stop: that they fail then is no
    /// news. Until the person is asked about unsaved work again, for a save asked for there is a new one.
    stopped: bool,
    /// Since when a file of View's own is being saved, and since when an append writes.
    saving: Option<Instant>,
    writing: Option<Instant>,
    /// The document windows a dialog for the place of a file is open over, and one whose dialog was
    /// closed without a name.
    dialogs: Vec<WindowId>,
    nameless: Option<WindowId>,
    /// What holds the leaving has heard of this try.
    told: bool,
    /// Such a dialog over what is being left was closed since the last round.
    closed: bool,
    /// The last round.
    looked: Option<Instant>,
}

impl Ending {
    /// What the next round is to look at, where `begin` is to begin: what is being left goes on, but
    /// the program's end takes its place.
    pub(crate) fn leave(&self, begin: Option<Leave>) -> Leave {
        match begin {
            Some(begin) if self.is_off() || begin == Leave::Program => begin,
            _ => self.leave,
        }
    }

    /// Whether nothing is being left.
    pub(crate) fn is_off(&self) -> bool {
        self.stage == Stage::Off
    }

    /// A round: `begin` where something is to be left now, `seen` what there is of
    /// [`Ending::leave`].
    pub(crate) fn look(&mut self, begin: Option<(Leave, By)>, seen: Seen, now: Instant) -> Act {
        self.saving = (seen.risk.file).then(|| self.saving.unwrap_or(now));
        self.writing = (seen.risk.append).then(|| self.writing.unwrap_or(now));
        let since = self.looked.replace(now).unwrap_or(now);
        let nameless = self.nameless.take();
        let closed = std::mem::take(&mut self.closed);
        let left = seen.writes || seen.saves || seen.unsaved > 0;
        match self.stage {
            Stage::Answered(Act::End) if left || seen.holds => {
                self.agreed = true;
                self.stage = Stage::Waits(now + WAIT);
            }
            Stage::Answered(act) => {
                self.stage = Stage::Off;
                return act;
            }
            Stage::GoesOn => self.stage = Stage::Waits(now + WAIT),
            _ => {}
        }
        let mut forward = begin.is_some();
        if let Some((leave, by)) = begin {
            let leave = self.leave(Some(leave));
            if self.leave != leave || self.is_off() {
                (self.leave, self.stage) = (leave, Stage::Off);
                (self.agreed, self.stopped) = (by == By::Update, false);
            }
            self.told = false;
            let asked_about = self.asked_about(&seen, now);
            match (by, &mut self.stage) {
                // The program's end waits for a save just begun (`Shell::finish_saves`), and for an
                // append (`finish_appends`).
                (By::System, Stage::Off) if !asked_about => return Act::End,
                (By::System, Stage::Off | Stage::Waits(_)) => self.stage = Stage::Waits(now),
                (By::Person | By::Update, Stage::Off) => self.stage = Stage::Waits(now + WAIT),
                (_, Stage::Documents { away } | Stage::Asks { away, .. }) => *away = false,
                _ => {}
            }
        }
        if self.is_off() {
            return Act::Nothing;
        }
        // The answer's own stop of View's saves is no failure.
        let own = |failed: &FailedSave| !matches!(failed, FailedSave::Window(_));
        let failed = (seen.failed).filter(|failed| !(self.stopped || self.agreed && own(failed)));
        let nameless = seen.saves && nameless.is_some_and(|window| self.is_of(window));
        if failed.is_some() || seen.stays || nameless {
            self.stage = Stage::Off;
            return Act::Stay(failed);
        }
        match self.stage {
            Stage::Documents { .. } if seen.unsaved > 0 => {
                let ask = Ask::Unsaved;
                return Act::Ask { ask, forward };
            }
            // Saved, or taken back, with no answer, and the person works on.
            Stage::Documents { away: true } => {
                self.stage = Stage::Off;
                return Act::Stay(None);
            }
            Stage::Saves if seen.writes || seen.saves => {
                let ask = Ask::Risk(of_save(seen));
                return Act::Ask { ask, forward };
            }
            Stage::Holds if seen.holds => return self.goes(Act::Nothing, seen),
            // Put away: what there is to ask about by now is asked first.
            Stage::Documents { .. } | Stage::Saves | Stage::Holds => {
                self.stage = Stage::Waits(now + WAIT);
            }
            _ => {}
        }
        if let Stage::Waits(until) = self.stage {
            // The time stands still while the person names a file.
            let named = closed || self.dialogs.iter().any(|window| self.is_of(*window));
            let until = until + if named { now - since } else { Duration::ZERO };
            self.stage = Stage::Waits(until);
            let risk = seen.risk;
            let own = risk.report.is_some() || (risk.file && !self.stopped);
            let waits = seen.writes || seen.saves;
            if waits && now >= until {
                self.stage = Stage::Saves;
                let ask = Ask::Risk(of_save(seen));
                return Act::Ask { ask, forward: true };
            }
            if !waits && seen.unsaved > 0 {
                self.stage = Stage::Documents { away: false };
                let ask = Ask::Unsaved;
                return Act::Ask { ask, forward: true };
            }
            if !waits && self.leave != Leave::Program {
                return self.goes(Act::Go(self.leave), seen);
            }
            if !waits && (self.agreed || !own) {
                return self.goes(Act::End, seen);
            }
            if waits || (risk.report.is_none() && now < until) {
                return Act::Wait(until);
            }
            forward = true;
            self.stage = Stage::Asks {
                report: false,
                away: false,
            };
        }
        let Stage::Asks { report, away } = &mut self.stage else {
            return Act::Nothing;
        };
        let risk = AtRisk {
            append: false,
            ..seen.risk
        };
        *report |= risk.report.is_some();
        if risk.report.is_some() || risk.file {
            let ask = Ask::Risk(risk);
            return Act::Ask { ask, forward };
        }
        let act = match (*report, *away) {
            // The number and the link of a sent report are seen nowhere else.
            (true, _) => Act::Stay(Some(FailedSave::Report)),
            (false, true) => Act::Stay(None),
            (false, false) if left => {
                self.stage = Stage::GoesOn;
                return self.look(None, seen, now);
            }
            (false, false) => return self.goes(Act::End, seen),
        };
        self.stage = Stage::Off;
        act
    }

    /// Nothing is left to ask: `act` comes, unless an extension holds it.
    fn goes(&mut self, act: Act, seen: Seen) -> Act {
        if !seen.holds {
            self.stage = Stage::Off;
            return act;
        }
        self.stage = Stage::Holds;
        let tell = !std::mem::replace(&mut self.told, true);
        Act::Hold { tell }
    }

    /// The person's answer to the question: to go on, the work saved or given up by then, or Cancel.
    /// The next round does it.
    pub(crate) fn answer(&mut self, yes: bool) {
        match self.stage {
            Stage::Documents { .. } => self.stopped = false,
            Stage::Saves => self.stopped = yes,
            _ => {}
        }
        self.stage = match self.stage {
            Stage::Documents { .. } | Stage::Saves if yes => Stage::GoesOn,
            Stage::Documents { .. } | Stage::Saves => Stage::Answered(Act::Stay(None)),
            Stage::Asks { report, .. } => Stage::Answered(match yes {
                true => Act::End,
                false => Act::Stay(report.then_some(FailedSave::Report)),
            }),
            stage => stage,
        };
    }

    /// Another window of View than the question has gained the focus.
    pub(crate) fn left(&mut self) {
        if let Stage::Documents { away } | Stage::Asks { away, .. } = &mut self.stage {
            *away = true;
        }
    }

    /// A dialog for the place of a file opens over `window`, or is over; `named` where the person
    /// chose one.
    pub(crate) fn dialog(&mut self, window: WindowId, open: bool, named: bool) {
        let before = self.dialogs.len();
        self.dialogs.retain(|other| *other != window);
        self.closed |= !open && self.dialogs.len() < before && self.is_of(window);
        if open {
            self.dialogs.push(window);
        } else if !named {
            self.nameless = Some(window);
        }
    }

    /// Whether `window` is what is being left, or a part of it.
    fn is_of(&self, window: WindowId) -> bool {
        self.leave.window().is_none_or(|left| left == window)
    }

    /// Whether the program ends without another word from the person: Quit waits for a file alone, or
    /// is the answer given. What another copy gives then would go with it.
    pub(crate) fn is_coming(&self) -> bool {
        self.leave == Leave::Program
            && matches!(
                self.stage,
                Stage::Waits(_) | Stage::Holds | Stage::GoesOn | Stage::Answered(Act::End)
            )
    }

    /// Whether an end by the system would be asked about now: a report or a document's work is at risk, an
    /// extension has something not put away, or a file has been in the saving, or in the writing, for
    /// [`WAIT`].
    pub(crate) fn asked_about(&self, seen: &Seen, now: Instant) -> bool {
        let long = |since: Instant| now >= since + WAIT;
        seen.risk.report.is_some()
            || seen.unsaved > 0
            || seen.holds
            || [self.saving, self.writing].into_iter().flatten().any(long)
    }

    /// When the file being saved or written will be asked about, if later than `now`.
    #[cfg(target_os = "macos")]
    pub(crate) fn asked_at(&self, now: Instant) -> Option<Instant> {
        let since = [self.saving, self.writing].into_iter().flatten();
        since.map(|since| since + WAIT).filter(|at| *at > now).min()
    }
}

/// What the sentence on the save of a document says: that it writes, or that it has not begun to.
fn of_save(seen: Seen) -> AtRisk {
    AtRisk {
        append: seen.writes,
        file: !seen.writes,
        report: None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use ifpdf_view_commands::WindowId;
    use ifpdf_view_commands::reopen::{AtRisk, FailedSave, ReportRisk};

    use super::{Act, Ask, By, Ending, Leave, Seen};

    /// What a row does to the end before its round.
    #[derive(Clone, Copy)]
    enum Does {
        Quit,
        System,
        Fails(FailedSave),
        Focus,
        Round,
    }

    /// A round: what is done before it, its time in milliseconds, what is at risk, what comes.
    type Row = (Does, u64, AtRisk, Act);

    fn seen(risk: AtRisk, failed: Option<FailedSave>) -> Seen {
        Seen {
            risk,
            failed,
            ..Seen::default()
        }
    }

    /// what is at risk and the time, to what comes of the end. Defects: a question that
    /// flashes at each save, a Quit that never ends; View left open without a word after a failed
    /// save; an empty question, a sent report's number lost with its window; View closed under the
    /// person's hands, the last Quit not obeyed; a log-out called off for a file of a moment.
    #[test]
    fn what_comes_of_the_end() {
        use Does::{Fails, Focus, Quit, Round, System};
        let none = AtRisk::default();
        let file = AtRisk { file: true, ..none };
        let report = |report| AtRisk {
            report: Some(report),
            ..none
        };
        let typed = report(ReportRisk::Typed);
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let ask = |risk, forward| Act::Ask {
            ask: Ask::Risk(risk),
            forward,
        };
        let (first, still) = (true, false);
        let to_report = Act::Stay(Some(FailedSave::Report));
        let to_keys = Act::Stay(Some(FailedSave::Keys));
        let rows: [(&str, Vec<Row>); 13] = [
            ("nothing asked", vec![(Round, 0, typed, Act::Nothing)]),
            ("nothing at risk", vec![(Quit, 0, none, Act::End)]),
            (
                "a save that ends in time",
                vec![
                    (Quit, 0, file, Act::Wait(at(2_000))),
                    (Round, 1_999, file, Act::Wait(at(2_000))),
                    (Round, 1_999, none, Act::End),
                ],
            ),
            (
                "a long save, Quit pressed twice",
                vec![
                    (Quit, 0, file, Act::Wait(at(2_000))),
                    (Quit, 1_500, file, Act::Wait(at(2_000))),
                    (Round, 2_000, file, ask(file, first)),
                    (Round, 2_100, file, ask(file, still)),
                ],
            ),
            (
                "words typed in the wait",
                vec![
                    (Quit, 0, file, Act::Wait(at(2_000))),
                    (Round, 10, typed, ask(typed, first)),
                ],
            ),
            (
                "a failed save in the wait",
                vec![
                    (Quit, 0, file, Act::Wait(at(2_000))),
                    (Fails(FailedSave::Keys), 10, none, to_keys),
                    (Round, 20, none, Act::Nothing),
                ],
            ),
            (
                "a failed save under the question",
                vec![
                    (Quit, 0, typed, ask(typed, first)),
                    (Fails(FailedSave::Report), 10, typed, to_report),
                ],
            ),
            (
                "a report sent under the question",
                vec![
                    (
                        Quit,
                        0,
                        report(ReportRisk::Sending),
                        ask(report(ReportRisk::Sending), first),
                    ),
                    (Round, 10, none, to_report),
                ],
            ),
            (
                "a report saved under the question",
                vec![
                    (Quit, 0, typed, ask(typed, first)),
                    (Round, 10, file, ask(file, still)),
                    (Round, 20, none, to_report),
                ],
            ),
            (
                "a file alone, the person at work",
                vec![
                    (Quit, 0, file, Act::Wait(at(2_000))),
                    (Round, 2_000, file, ask(file, first)),
                    (Focus, 2_010, file, ask(file, still)),
                    (Round, 2_020, none, Act::Stay(None)),
                ],
            ),
            (
                "the same with a later Quit",
                vec![
                    (Quit, 0, file, Act::Wait(at(2_000))),
                    (Round, 2_000, file, ask(file, first)),
                    (Focus, 2_010, file, ask(file, still)),
                    (Quit, 2_020, file, ask(file, first)),
                    (Round, 2_030, none, Act::End),
                ],
            ),
            (
                "the system, a save just begun",
                vec![
                    (Round, 0, file, Act::Nothing),
                    (System, 1_999, file, Act::End),
                ],
            ),
            (
                "the system, a long save",
                vec![
                    (Round, 0, file, Act::Nothing),
                    (System, 2_000, file, ask(file, first)),
                ],
            ),
        ];
        for (name, rounds) in rows {
            let mut ending = Ending::default();
            for (n, (does, ms, risk, act)) in rounds.into_iter().enumerate() {
                let (mut quit, mut failed) = (None, None);
                match does {
                    Quit => quit = Some((Leave::Program, By::Person)),
                    System => quit = Some((Leave::Program, By::System)),
                    Fails(save) => failed = Some(save),
                    Focus => ending.left(),
                    Round => {}
                }
                let seen = seen(risk, failed);
                assert_eq!(ending.look(quit, seen, at(ms)), act, "{name}, {n}");
                // Defect: a second start's files are taken by a copy that ends with them.
                let waits = matches!(act, Act::Wait(_));
                assert_eq!(ending.is_coming(), waits, "{name}, {n}: comes");
            }
        }
        for (quit, act) in [(true, Act::End), (false, to_report)] {
            let mut ending = Ending::default();
            let begin = Some((Leave::Program, By::Person));
            ending.look(begin, seen(typed, None), start);
            ending.answer(quit);
            assert_eq!(ending.is_coming(), quit);
            // The answer's own stop of the saves is no failure.
            let failed = Some(FailedSave::Keys);
            assert_eq!(ending.look(None, seen(typed, failed), start), act);
            assert_eq!(ending.look(None, seen(typed, None), start), Act::Nothing);
        }
    }

    /// what an extension has not put away holds a window, or the
    /// program, as long as it takes, and what was begun goes on by itself. Defects: the end of the
    /// wrong one of the two; a log-out that loses the draft; a window nobody can close; one gone before
    /// the person has read why its draft is not written.
    #[test]
    fn what_is_not_put_away_holds_it() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let goes = Seen::default();
        let waits = Seen {
            holds: true,
            ..goes
        };
        let stays = |seen: Seen| Seen {
            stays: true,
            ..seen
        };
        let asks = |seen: Seen| Seen { unsaved: 1, ..seen };
        let (told, still) = (Act::Hold { tell: true }, Act::Hold { tell: false });
        let question = |forward| Act::Ask {
            ask: Ask::Unsaved,
            forward,
        };
        let window = Leave::Window(WindowId(1));
        let begins = [
            (window, By::Person),
            (Leave::Program, By::Person),
            (Leave::Program, By::System),
            (Leave::Program, By::Update),
        ];
        for (leave, by) in begins {
            let gone = match leave {
                Leave::Program => Act::End,
                leave => Act::Go(leave),
            };
            // Each round: whether the person tries, what is seen and what comes.
            type Round = (bool, Seen, Act);
            let rows: [(&str, Vec<Round>); 6] = [
                ("nobody waits", vec![(true, goes, gone)]),
                (
                    "put away, however long it takes, and only once",
                    vec![
                        (true, waits, told),
                        (false, waits, still),
                        (false, goes, gone),
                        (false, goes, Act::Nothing),
                    ],
                ),
                (
                    "a second try tells it again",
                    vec![
                        (true, waits, told),
                        (true, waits, told),
                        (false, goes, gone),
                    ],
                ),
                (
                    "a question that came meanwhile is asked before",
                    vec![
                        (true, waits, told),
                        (false, asks(waits), still),
                        (false, asks(goes), question(true)),
                    ],
                ),
                (
                    "called off",
                    vec![
                        (true, waits, told),
                        (false, stays(waits), Act::Stay(None)),
                        (false, waits, Act::Nothing),
                        (true, goes, gone),
                    ],
                ),
                (
                    "called off by one that lets go in the same round",
                    vec![
                        (true, waits, told),
                        (false, stays(goes), Act::Stay(None)),
                        (false, goes, Act::Nothing),
                        (true, goes, gone),
                    ],
                ),
            ];
            for (name, rounds) in rows {
                let mut ending = Ending::default();
                for (n, (tries, seen, act)) in rounds.into_iter().enumerate() {
                    let begin = tries.then_some((leave, by));
                    let now = at(60_000 * n as u64);
                    let came = ending.look(begin, seen, now);
                    assert_eq!(came, act, "{name}, {n}, {leave:?} {by:?}");
                    let comes = leave == Leave::Program && matches!(act, Act::Hold { .. });
                    assert_eq!(ending.is_coming(), comes, "{name}, {n}: comes");
                }
            }
        }
        // What the update's own window has named is not asked about as the extension lets go.
        let report = |seen: Seen| Seen {
            risk: AtRisk {
                report: Some(ReportRisk::Typed),
                ..AtRisk::default()
            },
            ..seen
        };
        let asks = |forward| Act::Ask {
            ask: Ask::Risk(report(goes).risk),
            forward,
        };
        for (by, comes) in [
            (By::Update, [told, Act::End]),
            (By::Person, [asks(true), asks(false)]),
        ] {
            let mut ending = Ending::default();
            let begin = Some((Leave::Program, by));
            let came = [
                ending.look(begin, report(waits), at(0)),
                ending.look(None, report(goes), at(60_000)),
            ];
            assert_eq!(came, comes, "{by:?}");
        }
        // The system's end passes by what is not asked about.
        assert!(Ending::default().asked_about(&waits, start));
        assert!(!Ending::default().asked_about(&goes, start));
    }

    /// a leaving with unsaved work, round by round. Defects: the report asked about first; a
    /// program ended over a save that failed or an append that writes; a question on top of the dialog
    /// for a file's name; a leaving that never ends.
    #[test]
    fn a_leaving_with_unsaved_work() {
        let window = WindowId(1);
        let (closes, file, quits) = (Leave::Window(window), Leave::File(window), Leave::Program);
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let clean = Seen::default();
        let work = Seen {
            unsaved: 1,
            ..clean
        };
        let saves = Seen {
            saves: true,
            ..work
        };
        let append = |of: Seen| Seen {
            writes: true,
            risk: AtRisk {
                append: true,
                ..of.risk
            },
            ..of
        };
        let typed = AtRisk {
            report: Some(ReportRisk::Typed),
            ..AtRisk::default()
        };
        let typed_beside = |seen: Seen| Seen {
            risk: typed,
            ..seen
        };
        let documents = |forward| Act::Ask {
            ask: Ask::Unsaved,
            forward,
        };
        let risk = |risk, forward| Act::Ask {
            ask: Ask::Risk(risk),
            forward,
        };
        let waiting = AtRisk {
            file: true,
            ..AtRisk::default()
        };
        let writing = AtRisk {
            append: true,
            ..AtRisk::default()
        };
        let failure = Some(FailedSave::Window(window));
        let fails = Seen {
            failed: failure,
            ..work
        };
        let by = |leave| {
            move |ending: &mut Ending, seen, now| ending.look(Some((leave, By::Person)), seen, now)
        };
        let system = |ending: &mut Ending, seen, now| {
            ending.look(Some((Leave::Program, By::System)), seen, now)
        };
        let round = |ending: &mut Ending, seen, now| ending.look(None, seen, now);
        let says = |yes| {
            move |ending: &mut Ending, seen, now| {
                ending.answer(yes);
                ending.look(None, seen, now)
            }
        };
        let dialog = |open, named| {
            move |ending: &mut Ending, seen, now| {
                ending.dialog(window, open, named);
                ending.look(None, seen, now)
            }
        };
        for leave in [closes, file, quits] {
            let gone = match leave {
                Leave::Program => Act::End,
                leave => Act::Go(leave),
            };
            let begins = || {
                let mut ending = Ending::default();
                let act = by(leave)(&mut ending, work, start);
                assert_eq!(act, documents(true), "{leave:?}");
                assert_eq!(round(&mut ending, work, at(9_000)), documents(false));
                ending
            };
            let mut ending = begins();
            assert_eq!(says(false)(&mut ending, work, at(1)), Act::Stay(None));
            assert_eq!(round(&mut ending, work, at(2)), Act::Nothing, "canceled");

            // A save that ends; with work left it is asked about again.
            let mut ending = begins();
            let until = Act::Wait(at(2_010));
            assert_eq!(says(true)(&mut ending, saves, at(10)), until);
            assert_eq!(round(&mut ending, work, at(20)), documents(true));
            assert_eq!(says(true)(&mut ending, saves, at(30)), Act::Wait(at(2_030)));
            assert_eq!(round(&mut ending, clean, at(40)), gone);

            let mut ending = begins();
            assert_eq!(says(true)(&mut ending, saves, at(10)), until);
            assert_eq!(round(&mut ending, fails, at(20)), Act::Stay(failure));
            assert_eq!(round(&mut ending, work, at(30)), Act::Nothing);

            // A save that waits for more than 2 s, then writes: given up in the first, never in the
            // second, whose end goes on by itself.
            let mut ending = begins();
            assert_eq!(says(true)(&mut ending, saves, at(10)), until);
            assert_eq!(round(&mut ending, saves, at(2_010)), risk(waiting, true));
            let writes = append(saves);
            assert_eq!(round(&mut ending, writes, at(2_020)), risk(writing, false));
            assert_eq!(round(&mut ending, clean, at(5_000)), gone);
            let mut ending = begins();
            says(true)(&mut ending, saves, at(10));
            round(&mut ending, saves, at(2_010));
            assert_eq!(says(true)(&mut ending, clean, at(2_020)), gone);
            // What the answer stopped fails then; a save asked for after it that fails is news.
            let mut ending = begins();
            says(true)(&mut ending, saves, at(10));
            round(&mut ending, saves, at(2_010));
            let stopped = Seen {
                failed: failure,
                ..clean
            };
            assert_eq!(says(true)(&mut ending, stopped, at(2_020)), gone);
            let mut ending = begins();
            says(true)(&mut ending, saves, at(10));
            round(&mut ending, saves, at(2_010));
            assert_eq!(says(true)(&mut ending, work, at(2_020)), documents(true));
            says(true)(&mut ending, saves, at(2_030));
            assert_eq!(round(&mut ending, fails, at(2_040)), Act::Stay(failure));

            // The person names a file for longer than 2 s, and then does or does not.
            for named in [true, false] {
                let mut ending = begins();
                assert_eq!(says(true)(&mut ending, saves, at(10)), until);
                let named_since = dialog(true, true)(&mut ending, saves, at(10));
                assert_eq!(named_since, until);
                assert_eq!(round(&mut ending, saves, at(3_010)), Act::Wait(at(5_010)));
                let over = dialog(false, named)(&mut ending, saves, at(5_990));
                let stays = Act::Stay(None);
                assert_eq!(over, if named { Act::Wait(at(7_990)) } else { stays });
            }
        }

        // The documents first, then the report; no further than Cancel at the second.
        let mut ending = Ending::default();
        let begun = by(quits)(&mut ending, typed_beside(work), start);
        assert_eq!(begun, documents(true));
        let given_up = typed_beside(clean);
        assert_eq!(says(true)(&mut ending, given_up, at(10)), risk(typed, true));
        let stays = Act::Stay(Some(FailedSave::Report));
        assert_eq!(says(false)(&mut ending, given_up, at(20)), stays);

        // A file of View's own beside the save given up: stopped with it, not asked about again, and
        // no failure. The report is asked about all the same.
        for (risk_left, act) in [(waiting, Act::End), (typed, risk(typed, true))] {
            let mut ending = Ending::default();
            by(quits)(&mut ending, work, start);
            says(true)(&mut ending, saves, at(10));
            assert_eq!(round(&mut ending, saves, at(2_010)), risk(waiting, true));
            let left = Seen {
                risk: risk_left,
                failed: Some(FailedSave::Keys),
                ..clean
            };
            assert_eq!(says(true)(&mut ending, left, at(2_020)), act);
        }

        // Quit takes the place of a window's leaving; another window's does not.
        let mut ending = Ending::default();
        assert_eq!(by(closes)(&mut ending, work, start), documents(true));
        let other = Leave::Window(WindowId(2));
        assert_eq!(by(other)(&mut ending, work, at(1)), documents(true));
        assert_eq!(ending.leave(Some(other)), closes);
        assert_eq!(by(quits)(&mut ending, work, at(2)), documents(true));
        assert_eq!(says(true)(&mut ending, clean, at(3)), Act::End);

        // The system's end: asked about over unsaved work, not over an append of a moment.
        let mut ending = Ending::default();
        assert_eq!(system(&mut ending, work, start), documents(true));
        let writes = append(clean);
        let mut ending = Ending::default();
        assert_eq!(round(&mut ending, writes, start), Act::Nothing);
        assert_eq!(system(&mut ending, writes, at(1_999)), Act::End);
        let mut ending = Ending::default();
        assert_eq!(by(quits)(&mut ending, writes, start), Act::Wait(at(2_000)));
        assert_eq!(round(&mut ending, writes, at(2_000)), risk(writing, true));
        assert_eq!(round(&mut ending, clean, at(9_000)), Act::End);
    }
}
