//! The other of two files at the same place: which tab
//! it is, the command that shows it, and the one that shows the two by turns. Of two that blink the
//! one behind is drawn as the one shown is, and a beat turns only while both stand sharp.

use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::changed::FileStatus;
use super::linked::name_of;
use super::turn::sharp;
use super::{RunContext, Session, WindowId};
use crate::Error;
use crate::arrangement::BLINK_EVERY;
use crate::builtin::{TAB_BLINK, TAB_SWAP};
use crate::extension::Registrar;
use crate::keys::{Chord, Key, Mods};
use crate::registry::{Command, MenuId, MenuPlace, NoOutput, NoSettings, Spec};
use crate::tabs::RowId;
use crate::view::DrawState;
use crate::{Text, TextKey};

/// A wait for a picture is said once it has lasted this long: a short one at a pan flickers not.
const SAID_AFTER: Duration = Duration::from_millis(300);

/// `window.tab.swap`.
struct Swap;

impl Command for Swap {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TAB_SWAP)
            .menu(MenuPlace::new(MenuId::Window, 1, 2))
            .chord(Chord::new(Mods::NONE, Key::X))
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        let window =
            window.ok_or_else(|| Error::new("command.window").arg("id", TAB_SWAP.as_str()))?;
        cx.session().swap(window);
        Ok(NoOutput {})
    }
}

/// The settings of `window.tab.blink`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlinkSettings {
    /// Whether the two files are shown by turns; absent, the other way, but with `every`, which alone
    /// turns nothing on or off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    /// How long each of the two is shown, in milliseconds, from 300 to 2000: for every window, and
    /// kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<u32>,
}

/// `window.tab.blink`.
struct BlinkFiles;

impl Command for BlinkFiles {
    type Settings = BlinkSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TAB_BLINK).menu(MenuPlace::new(MenuId::Window, 1, 3))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: BlinkSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        let window =
            window.ok_or_else(|| Error::new("command.window").arg("id", TAB_BLINK.as_str()))?;
        if let Some(every) = settings.every {
            if !BLINK_EVERY.contains(&every) {
                let (least, most) = (BLINK_EVERY.start(), BLINK_EVERY.end());
                return Err(Error::new("command.settings")
                    .arg("id", TAB_BLINK.as_str())
                    .arg(
                        "reason",
                        format!("`every` is {least} to {most}, not {every}"),
                    ));
            }
            cx.session()
                .set_application(|arrangement| arrangement.blink_every = every);
        }
        if settings.on.is_some() || settings.every.is_none() {
            cx.session().blink(window, settings.on);
        }
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        Some(session.blinking(window).is_some())
    }
}

/// The blinking of a window's two files, the one shown and the one drawn behind it.
#[derive(Debug, Default)]
pub(super) struct Blink {
    /// Since when nothing has been in the way of a turn, or since the last one; none while something
    /// is.
    clear: Option<Instant>,
    /// Since when a picture is waited for, and of which file by now.
    waits: Option<(Instant, WindowId)>,
    /// A hand or a covered window holds the beat.
    held: bool,
    /// The last look at all of it.
    looked: Option<Instant>,
    /// The panes its window had before it, which it gets back.
    pub(super) panes: Vec<WindowId>,
}

impl Blink {
    /// When the wait is to be said, or has been.
    fn said_at(&self) -> Option<Instant> {
        self.waits.map(|(since, _)| since + SAID_AFTER)
    }

    /// Whom the status line names as waited for.
    fn said(&self) -> Option<WindowId> {
        let late = self.said_at().zip(self.looked);
        late.filter(|(at, looked)| looked >= at)?;
        self.waits.map(|(_, window)| window)
    }
}

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Swap)?;
    r.command(BlinkFiles)
}

impl Session {
    /// The other file of the window `window` stands in, to the one it shows: among the tabs
    /// linked with that one, the one shown last before it, else the next of them. A tab that cannot
    /// be linked is never it and has none. To the tab Differences it is the file that one stands for.
    ///
    pub fn other_of(&self, window: WindowId) -> Option<WindowId> {
        let shown = self.shown_tab(window).filter(|tab| self.can_link(*tab))?;
        if let Some(file) = self.tabs.file_of(shown) {
            return Some(file).filter(|file| self.can_link(*file));
        }
        let linked = self.linked_with(shown);
        (self.tabs).other(shown, |tab| linked.contains(&tab) && self.can_link(tab))
    }

    /// The tab whose pane X gives to the other file: the one shown in the window of `window`, but where
    /// that is the tab Differences beside one of its files alone, that file.
    pub fn swaps_from(&self, window: WindowId) -> Option<WindowId> {
        let shown = self.shown_tab(window)?;
        let beside = self.tabs.compared(shown).and_then(|of| {
            let panes = self.panes(shown);
            let mut seen = of.files().into_iter().filter(|file| panes.contains(file));
            seen.next().filter(|_| seen.next().is_none())
        });
        beside.or(Some(shown))
    }

    /// Shows the other file of the window `window` stands in; nothing where there is none.
    fn swap(&mut self, window: WindowId) {
        let from = self.swaps_from(window);
        if let Some(file) = from.filter(|file| self.shown_tab(window) != Some(*file)) {
            let tab = self.shown_tab(window);
            let of = tab.and_then(|tab| self.tabs.compared(tab));
            let other = of.and_then(|of| of.files().into_iter().find(|other| *other != file));
            self.telling_tabs(|session| {
                session.glance(file);
                if let Some(other) = other.filter(|other| session.can_link(*other)) {
                    session.glance(other);
                }
            });
            return;
        }
        if let Some(other) = self.other_of(window) {
            self.glance(other);
        }
    }

    /// `other`, come from another window, gets the area and the display of `shown`: Fit is another
    /// in its former area.
    fn stand_in(&mut self, other: WindowId, shown: WindowId) {
        if let Some(view) = self.views.get(&shown) {
            let (area, display) = (view.area, view.display.clone());
            self.place(other, Some(area), Some(display));
        }
    }

    /// The two files that blink in the window `window` stands in: the one shown, then the one drawn
    /// behind it.
    pub fn blinking(&self, window: WindowId) -> Option<[WindowId; 2]> {
        Some([self.shown_tab(window)?, self.drawn_tab(window)?])
    }

    /// The panes of the window `window` stands in; while two files blink there those it had before and
    /// gets back, without the tabs that left it since: of the two one alone has a pane at a beat.
    pub(super) fn panes_kept(&self, window: WindowId) -> Vec<WindowId> {
        let Some(row) = self.row(window) else {
            return Vec::new();
        };
        let panes = (self.blinks.get(&row)).map_or(self.tabs.panes(row), |blink| &blink.panes);
        let own = |tab: &WindowId| self.tabs.of(*tab) == Some(row);
        panes.iter().copied().filter(own).collect()
    }

    /// `window.tab.blink`: the two files of the window blink from now on or no more; the other way
    /// with no `on`. The one shown stays until the first beat.
    fn blink(&mut self, window: WindowId, on: Option<bool>) {
        let is = self.blinking(window).is_some();
        if on.unwrap_or(!is) == is {
            return;
        }
        if is {
            self.stop_blinking(window);
            return;
        }
        // Two files blink, never the tab Differences.
        if let Some(file) = (self.shown_tab(window)).and_then(|tab| self.tabs.file_of(tab)) {
            self.glance(file);
        }
        let shown = self.shown_tab(window).zip(self.row(window));
        let Some(((shown, row), other)) = shown.zip(self.other_of(window)) else {
            return;
        };
        // The two are compared without the points.
        self.leave_points(shown);
        self.stand_in(other, shown);
        match self.colors.get(&shown).cloned() {
            Some(color) => self.colors.insert(other, color),
            None => self.colors.remove(&other),
        };
        let panes = self.tabs.panes(row).to_vec();
        self.tabs.close_pane(other);
        self.tabs.draw(other);
        self.settle_tabs();
        self.panes_changed();
        let blink = Blink {
            panes,
            ..Blink::default()
        };
        self.blinks.insert(row, blink);
    }

    /// The blinking in the window `window` stands in ends, and the file seen stays: called first in
    /// whatever ends it, before the row changes. Whether two blinked there.
    pub fn stop_blinking(&mut self, window: WindowId) -> bool {
        self.row(window)
            .is_some_and(|row| self.stop_blinking_in(row))
    }

    /// [`Session::stop_blinking`] where `window` is one of the two.
    pub(super) fn stop_blinking_of(&mut self, window: WindowId) {
        if (self.blinking(window)).is_some_and(|both| both.contains(&window)) {
            self.stop_blinking(window);
        }
    }

    pub(super) fn stop_blinking_in(&mut self, row: RowId) -> bool {
        let blink = self.blinks.remove(&row);
        let blinks = self.tabs.drawn(row).is_some();
        if blinks {
            self.tabs.undraw(row);
            if let Some(blink) = blink {
                self.tabs.give_back(row, blink.panes);
            }
            self.settle_tabs();
            self.panes_changed();
        }
        blinks
    }

    /// Whether the picture of `window` is all it will be at the place it is at: full, with nothing
    /// more to ask or under way, no version of its file being read, and its page the other's.
    fn stands_sharp(&self, window: WindowId) -> bool {
        self.views.get(&window).is_some_and(|view| {
            let drawn = !matches!(view.state, DrawState::Stopped | DrawState::Refused(_));
            let here = (view.shown_key.as_ref())
                .is_some_and(|key| (key.page, key.ppi) == (view.page, view.ppi()));
            drawn && here && sharp(view) && !view.being_opened()
        }) && !self.draws(window)
            && matches!(self.need_at(window, None), Ok(None))
            && self.linked_missing(window).is_none()
            && self.file_status(window) != Some(FileStatus::Reloading)
    }

    /// Whether something but a picture holds the beat of a window: nobody sees it, or it is
    /// among `held`, those a person has the hands on.
    fn holds_beat(&self, shown: WindowId, held: &[WindowId]) -> bool {
        held.contains(&shown) || self.frame(shown).is_none_or(|frame| !frame.seen)
    }

    /// The beat of the windows whose files blink, once a round: where both have stood sharp and
    /// nothing has held them for the period, the two change places. The count begins anew at the
    /// turn itself, so one that comes late is not made up for. `held`: the files shown that a person
    /// has the hands on. Whether something shown changed.
    pub fn beat(&mut self, now: Instant, held: &[WindowId]) -> bool {
        let period = Duration::from_millis(u64::from(self.start.blink_every));
        let mut changed = false;
        for row in self.blinks.keys().copied().collect::<Vec<_>>() {
            let shown = self.tabs.shown(row);
            let Some([shown, behind]) = shown.and_then(|shown| self.blinking(shown)) else {
                continue;
            };
            let mut both = [shown, behind].into_iter();
            let late = both.find(|tab| !self.stands_sharp(*tab));
            let holds = self.holds_beat(shown, held);
            let Some(blink) = self.blinks.get_mut(&row) else {
                continue;
            };
            let said = blink.said();
            blink.looked = Some(now);
            blink.held = holds;
            blink.waits = late.map(|tab| (blink.waits.map_or(now, |(since, _)| since), tab));
            let clear = late.is_none() && !holds;
            blink.clear = clear.then(|| blink.clear.unwrap_or(now));
            changed |= said != blink.said();
            if blink.clear.is_some_and(|since| now >= since + period) {
                blink.clear = Some(now);
                self.turn_by_beat(row, [shown, behind]);
                changed = true;
            }
        }
        changed
    }

    /// The one drawn is shown and the one shown is drawn. No [`Session::turn`], which ends the
    /// blinking: nobody leaves or comes, so no job of either stops.
    fn turn_by_beat(&mut self, row: RowId, [shown, behind]: [WindowId; 2]) {
        self.telling_tabs(|session| {
            session.tabs.exchange(row);
            session.front_after(behind, shown);
        });
        self.turned = true;
    }

    /// A person's hands changed with no round after it: a beat held from now on counts anew. Whether
    /// one is held no more, whose count a round has to begin.
    pub fn hands_on_beat(&mut self, held: &[WindowId]) -> bool {
        let mut freed = false;
        for row in self.blinks.keys().copied().collect::<Vec<_>>() {
            let holds = (self.tabs.shown(row)).is_some_and(|shown| self.holds_beat(shown, held));
            if let Some(blink) = self.blinks.get_mut(&row) {
                freed |= blink.held && !holds;
                if holds {
                    blink.held = true;
                    blink.clear = None;
                }
            }
        }
        freed
    }

    /// When the next beat is due, or a wait is to be said: once, for in a lasting one nothing else
    /// makes a round. None while the beat is held, whose end is an event.
    pub(super) fn beat_wake(&self) -> Option<Instant> {
        let period = Duration::from_millis(u64::from(self.start.blink_every));
        let of = |blink: &Blink| {
            let Some(looked) = blink.looked else {
                return Some(Instant::now());
            };
            if blink.held {
                return None;
            }
            let said = blink.said_at().filter(|at| *at > looked);
            blink.clear.map(|since| since + period).or(said)
        };
        self.blinks.values().filter_map(of).min()
    }

    /// The wait of the blinking in the status line of `window`: for which file, by `names`; none
    /// where it does not wait, or not long.
    pub fn blink_status(&self, window: WindowId, names: &[(WindowId, String)]) -> Option<Text> {
        let late = self.blinks.get(&self.row(window)?)?.said()?;
        Some(Text::Message {
            key: TextKey::message("status-blink-waits"),
            args: vec![("name", name_of(names, late))],
        })
    }

    /// How long each of two files that blink is shown, in milliseconds.
    pub fn blink_every(&self) -> u32 {
        self.start.blink_every
    }

    /// Whether the comparison bar is shown where two linked files are compared.
    pub fn comparison_bar(&self) -> bool {
        self.start.comparison_bar
    }
}
