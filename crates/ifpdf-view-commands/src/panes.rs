//! Two or three files side by side in one window: which tabs stand in
//! its panes, and that one which comes there is linked with the one beside it. How linked panes share
//! one Fit is [`super::linked`]'s.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{RunContext, Session, WindowId};
use crate::Error;
use crate::builtin::{PANE_CLOSE, PANES};
use crate::extension::{Holding, PanelSpec, Registrar};
use crate::panels::nothing_in;
use crate::registry::{Command, CommandId, NoOutput, Spec};

/// The most panes a window has.
pub const PANES_MOST: usize = 3;

/// The settings of `window.panes`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanesSettings {
    /// How many documents of the window are shown side by side, 1 to 3.
    pub count: usize,
    /// The number of the document that is the active one from then on, a tab of this window; absent,
    /// the one that is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<u64>,
}

/// The settings of `window.pane.close`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PaneCloseSettings {
    /// The number of the document whose pane goes, a tab of this window; absent, the active one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<u64>,
}

fn refused(id: CommandId, reason: String) -> Error {
    Error::new("command.settings")
        .arg("id", id.as_str())
        .arg("reason", reason)
}

/// The document a command of the panes is about: `tab` of the window it runs in, else the active one
/// there.
fn aimed(cx: &mut RunContext<'_>, id: CommandId, tab: Option<u64>) -> Result<WindowId, Error> {
    let window = cx.window();
    let window = window.ok_or_else(|| Error::new("command.window").arg("id", id.as_str()))?;
    let session = cx.session();
    match tab.map(WindowId) {
        Some(tab) if session.tabs(window).contains(&tab) => Ok(tab),
        Some(tab) => Err(refused(
            id,
            format!("`tab` {} is not of this window", tab.0),
        )),
        None => Ok(session.shown_tab(window).unwrap_or(window)),
    }
}

/// `window.panes`. In no menu by itself: its submenu has a row for each count.
struct SideBySide;

impl Command for SideBySide {
    type Settings = PanesSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(PANES)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PanesSettings) -> Result<NoOutput, Error> {
        let tab = aimed(cx, PANES, settings.tab)?;
        let (session, count) = (cx.session(), settings.count);
        let most = session.tabs(tab).len().min(PANES_MOST);
        if !(1..=most).contains(&count) {
            return Err(refused(
                PANES,
                format!("`count` is 1 to {most}, not {count}"),
            ));
        }
        // Alone it comes beside nobody.
        if count == 1 {
            session.glance(tab);
        } else {
            session.turn(tab);
        }
        session.set_panes(tab, count);
        Ok(NoOutput {})
    }
}

/// `window.pane.close`: the last row of the same submenu.
struct ClosePane;

impl Command for ClosePane {
    type Settings = PaneCloseSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(PANE_CLOSE)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PaneCloseSettings) -> Result<NoOutput, Error> {
        let tab = aimed(cx, PANE_CLOSE, settings.tab)?;
        cx.session().close_pane(tab);
        Ok(NoOutput {})
    }
}

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(SideBySide)?;
    r.command(ClosePane)
}

impl Session {
    /// The documents in the panes of the window `window` stands in, in their order; one of them is
    /// the active one.
    pub fn panes(&self, window: WindowId) -> &[WindowId] {
        self.row(window).map_or(&[], |row| self.tabs.panes(row))
    }

    /// Whether the drawer `id` has something to show for the kind of the file the panels of `window`
    /// go by or, in a window of several panes, of a file in any of them, so a press in another pane
    /// takes no button off the strip. With no document there, every drawer has.
    pub fn drawer_has(&self, window: WindowId, id: &str) -> bool {
        let has = |tab: WindowId| {
            (self.shown(tab)).is_none_or(|open| !nothing_in(&open.document).contains(&id))
        };
        self.tabs_asked(window).into_iter().any(has)
    }

    /// The tabs a drawer of `window` is asked of: the one its panels go by and, in a window of several
    /// panes, each of those. Never the tab shown alone: nothing may move as a person goes from one pane
    /// to the other, at X and at a beat of blinking.
    pub(super) fn tabs_asked(&self, window: WindowId) -> Vec<WindowId> {
        let Some(frame) = self.frame(window).filter(|_| !self.hidden(window)) else {
            return vec![window];
        };
        let mut tabs = vec![frame.panels_of];
        let panes = self.panes_kept(window);
        if panes.len() > 1 {
            tabs.extend(panes.into_iter().filter(|pane| *pane != frame.panels_of));
        }
        tabs
    }

    /// Whether the drawer `spec` is offered for the tab `tab` itself. On the tab Differences no guest
    /// but View's own is asked: another's has what it has with nobody to ask.
    pub(super) fn drawer_offered_in(&self, tab: WindowId, spec: &PanelSpec, unasked: bool) -> bool {
        let foreign = (self.panel_source(spec.id)).is_some_and(|source| !self.owns(source));
        if foreign && self.is_differences(tab) {
            return Holding::tool(self.tool(tab).unwrap_or_default()).shows(spec);
        }
        let holding = Holding {
            unasked,
            ..self.holding(tab)
        };
        holding.shows(spec)
    }

    /// Whether the drawer `spec` is offered in `window` now, for any of the tabs it is asked of.
    /// `unasked`: no guest is asked, one that View has not stopped is taken to say yes.
    pub(crate) fn drawer_offered(&self, window: WindowId, spec: &PanelSpec, unasked: bool) -> bool {
        self.panel_off(spec.id).is_none()
            && (self.debug_panel() || !spec.debug_only)
            && (self.tabs_asked(window).into_iter())
                .any(|tab| self.drawer_offered_in(tab, spec, unasked))
    }

    /// The drawers `window` offers now, in the order of registration, those the person put away among
    /// them: the Window menu's.
    pub fn drawers_offered(&self, window: WindowId) -> Vec<&PanelSpec> {
        (self.panels.iter())
            .filter(|spec| spec.is_drawer() && self.drawer_offered(window, spec, false))
            .collect()
    }

    /// The drawers with a place among the icons or the tabs of `window`, offered now or not: those the
    /// arrangement shows that have something for the file's kind, and the stored one.
    pub(super) fn drawers_placed(&self, window: WindowId) -> Vec<&PanelSpec> {
        self.drawers_placed_by(window, self.bare(window))
    }

    /// [`Session::drawers_placed`] by the arrangement in effect or by the `usual` one, which has every
    /// drawer.
    pub(super) fn drawers_placed_by(&self, window: WindowId, usual: bool) -> Vec<&PanelSpec> {
        let layout = match usual {
            true => self.arrangement(window).map(|form| &form.layout),
            false => self.layout(window),
        };
        let stored = layout.and_then(|layout| layout.drawer.as_deref());
        let chosen = |id: &str| usual || self.drawer_shown(window, id);
        let shown = |id: &str| chosen(id) && self.drawer_has(window, id);
        (self.panels.iter())
            .filter(|spec| spec.is_drawer() && (shown(spec.id) || Some(spec.id) == stored))
            .collect()
    }

    /// The drawers that have their icon on the strip of `window` or their tab over the column, in the
    /// order of registration.
    pub fn drawers_at_hand(&self, window: WindowId) -> Vec<&PanelSpec> {
        let mut drawers = self.drawers_placed(window);
        drawers.retain(|spec| self.drawer_offered(window, spec, false));
        drawers
    }

    /// Gives the window `window` stands in `count` panes (P.3): the active document stays, others of
    /// its tabs come beside it or leave. No more panes than tabs. Whether the panes are others now.
    pub fn set_panes(&mut self, window: WindowId, count: usize) -> bool {
        let Some(row) = self.row(window) else {
            return false;
        };
        self.stop_blinking(window);
        let before = self.tabs.panes(row).to_vec();
        let linked = (self.shown_tab(window)).map_or_else(Vec::new, |tab| self.linked_with(tab));
        self.tabs
            .set_panes(row, count.max(1), |tab| linked.contains(&tab));
        // The same panes too: one alone is glanced at before.
        self.panels_follow(row, true);
        let panes = self.tabs.panes(row).to_vec();
        if panes == before {
            return false;
        }
        self.settle_tabs();
        for comer in panes.into_iter().filter(|tab| !before.contains(tab)) {
            self.mark_joins(comer);
            // Nothing is asked for it before the window has given it its area.
            self.turned = true;
        }
        self.panes_changed();
        true
    }

    /// Takes the pane of `window` away; its tab stays. `false`: it stands in none, or in the only one.
    pub fn close_pane(&mut self, window: WindowId) -> bool {
        self.stop_blinking(window);
        self.telling_tabs(|session| {
            let gone = session.tabs.close_pane(window);
            if gone {
                if let Some(row) = session.row(window) {
                    session.panels_follow(row, true);
                }
                session.settle_tabs();
                session.panes_changed();
            }
            gone
        })
    }

    /// `window` came into a pane, or another document came to stand there: beside others it is to be
    /// linked with one of them, once it can be (P.4). One in no pane owes it ([`Linked::owed`]).
    ///
    /// [`Linked::owed`]: super::linked::Linked::owed
    pub(super) fn mark_joins(&mut self, window: WindowId) {
        if self.is_differences(window) {
            return;
        }
        let (seen, may) = (self.is_seen(window), self.may_join(window));
        let linked = &mut self.linked;
        linked.owed.retain(|owed| *owed != window);
        if !seen {
            linked.owed.push(window);
        } else if may && !linked.joins.contains(&window) {
            linked.joins.push(window);
        }
    }

    fn may_join(&self, window: WindowId) -> bool {
        self.is_seen(window) && self.panes(window).len() > 1
    }

    /// The panes of a window are others now: who came is linked, and Fit is that of the panes there
    /// are.
    pub(super) fn panes_changed(&mut self) {
        self.join_panes();
        self.fit_panes(None);
    }

    /// Links each document that came into a pane and can be linked by now with its partner. Whether
    /// one was.
    pub(super) fn join_panes(&mut self) -> bool {
        let mut joined = false;
        for comer in std::mem::take(&mut self.linked.joins) {
            if !self.may_join(comer) {
                if !self.is_seen(comer) {
                    self.mark_joins(comer);
                }
                continue;
            }
            let partner = (self.can_link(comer))
                .then(|| self.partner(comer))
                .flatten();
            match partner {
                Some(partner) => {
                    self.pair(comer, partner);
                    joined = true;
                }
                None => self.linked.joins.push(comer),
            }
        }
        joined
    }

    /// Whose place, scale and inks a document that came into a pane takes (P.4): the active one's, or
    /// where it is that itself, those of the other active last. One that moves alone only where there
    /// is no other, for the link would end that. The tab Differences stands for its file.
    fn partner(&self, comer: WindowId) -> Option<WindowId> {
        let panes = self.tabs.panes_after(comer).into_iter();
        let mut panes: Vec<WindowId> = panes.map(|pane| self.compared_file(pane)).collect();
        panes.retain(|pane| *pane != comer && self.can_link(*pane));
        let with = panes.iter().find(|pane| !self.linked_alone(**pane));
        with.or(panes.first()).copied()
    }
}
