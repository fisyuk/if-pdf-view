//! The proxies of a guest's panels, its marks shown whatever the tool and its answers to View's
//! color picker.
//!

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use ifpdf_view_extension as wire;

use super::{Hosted, InPanel, Look, Stands, Within, fits, icon, keep};
use crate::extension::{
    Content, Holding, Overlay, Panel, PanelContext, PanelPlace, PanelSpec, PanelView,
};
use crate::session::panel_window::WindowContent;
use crate::session::quality::{ColorPick, MarkColor, MarkPick};
use crate::session::{Session, WindowId};
use crate::{Error, Invocation, PanelRows, RowsHeld, RowsMoved, ShowRow, Text, TextKey};

/// A guest's panel.
pub(super) struct GuestPanel {
    pub(super) hosted: Arc<Hosted>,
    pub(super) spec: PanelSpec,
}

impl GuestPanel {
    /// The proxy of a declared panel, its title checked by the registrar.
    pub(super) fn new(hosted: Arc<Hosted>, decl: &wire::PanelDecl) -> GuestPanel {
        let spec = PanelSpec {
            id: keep(decl.id.clone()),
            place: match &decl.place {
                wire::PanelPlace::Side => PanelPlace::Side,
                wire::PanelPlace::Drawer(i) => PanelPlace::Drawer(icon(i.clone())),
            },
            contexts: (decl.contexts.iter())
                .map(|context| match context {
                    wire::PanelContext::Tool(tool) => PanelContext::Tool(keep(tool.clone())),
                    wire::PanelContext::Asked => PanelContext::Asked,
                })
                .collect(),
            full_mode: decl.full_mode,
            debug_only: false,
            window: decl.window.as_ref().map(|own| keep(own.command.clone())),
        };
        GuestPanel { hosted, spec }
    }
}

impl Panel for GuestPanel {
    fn spec(&self) -> PanelSpec {
        self.spec.clone()
    }

    /// Its content by [`wire::Request::Panel`].
    fn content(&self, cx: &PanelView<'_>) -> Content {
        let drawer = matches!(self.spec.place, PanelPlace::Drawer(_));
        (self.hosted).panel(cx.session(), cx.window(), (self.spec.id, drawer))
    }
}

impl Hosted {
    /// Whether the guest offers its `panel` in `window` now ([`wire::Request::Offered`]): not
    /// where it is stopped or fails, or its extension is off: the guest is not asked then.
    fn offers(&self, session: &Session, window: WindowId, panel: &str) -> bool {
        if self.stopped().is_some() || !session.extension_on(self.id) {
            return false;
        }
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::Offered {
            window: window.0,
            panel: panel.to_string(),
        };
        match self.call(&mut reach, request) {
            Ok(wire::Response::Offered(offered)) => offered,
            Ok(_) => {
                self.stop("an answer out of place to `offered`".to_string());
                false
            }
            Err(error) => {
                tracing::warn!(panel, %error, "extension's panel offers nothing");
                false
            }
        }
    }

    /// What the guest shows in `window` at `panel`, `drawer` where that is one; an empty list
    /// where the guest has none or fails, or its extension is off: the guest is not asked then.
    fn panel(&self, session: &Session, window: WindowId, (panel, drawer): (&str, bool)) -> Content {
        let empty = || Content::List(Vec::new());
        if self.stopped().is_some() || !session.extension_on(self.id) {
            return empty();
        }
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::Panel {
            window: window.0,
            panel: panel.to_string(),
        };
        let navigator = || crate::navigator::overview(session, window);
        let place = InPanel {
            id: panel,
            drawer,
            navigator: &navigator,
            pictures: std::cell::RefCell::default(),
        };
        let content = match self.call(&mut reach, request) {
            Ok(wire::Response::Content(content)) => {
                content.map(|content| self.shown(session, window, content, &place))
            }
            Ok(_) => Some(Err("an answer out of place to `panel`".to_string())),
            Err(error) => {
                tracing::warn!(panel, %error, "extension's panel failed");
                None
            }
        };
        match content {
            // Its rows are asked after its content, and that call may have stopped it.
            Some(Ok(_)) if self.stopped().is_some() => empty(),
            Some(Ok(content)) => content,
            Some(Err(reason)) => {
                self.stop(reason);
                empty()
            }
            None => empty(),
        }
    }

    /// A panel's content as View draws it: a drawer's may be a long list or have one among its items.
    fn shown(
        &self,
        session: &Session,
        window: WindowId,
        content: wire::Content,
        place: &InPanel<'_>,
    ) -> Result<Content, String> {
        let mut before: Option<String> = None;
        let stands = Stands {
            panel: Some(Within::Panel(place)),
            near: Some(session.zoomed_in(window)),
        };
        let mut item = |content| match content {
            wire::Content::Rows {
                id,
                count,
                height,
                show,
            } if place.drawer => {
                if let Some(before) = before.replace(id.clone()) {
                    return Err(format!(
                        "two long lists, `{before}` and `{id}`, in one panel"
                    ));
                }
                let list = PanelRows {
                    panel: place.id.to_string(),
                    id,
                    count,
                    height: fits::row_height(height),
                    apart: false,
                    show: show.map(|show| ShowRow {
                        row: show.row,
                        request: show.request,
                        top: show.place == Some(wire::RowPlace::Top),
                    }),
                    rows: Vec::new(),
                    keys: Vec::new(),
                    moved: None,
                };
                self.rows(session, window, list).map(Content::Rows)
            }
            content => self.fill(content, stands),
        };
        match content {
            wire::Content::List(items) => {
                let items: Result<_, _> = items.into_iter().map(item).collect();
                items.map(Content::List)
            }
            content => item(content),
        }
    }

    /// `list` with the rows it has places for, asked of the guest now ([`wire::Request::Rows`]). A
    /// failure of its own leaves them late. Of rows with keys that have moved since the list was shown
    /// last those at the new places, and what moved.
    fn rows(
        &self,
        session: &Session,
        window: WindowId,
        mut list: PanelRows,
    ) -> Result<PanelRows, String> {
        let asked = session.rows_asked(window, list.list(), list.count);
        let ask = |range| self.rows_of(session, window, &list, range);
        let mut given: Vec<Given> = asked.into_iter().map(ask).collect::<Result<_, _>>()?;
        let mut moved = None;
        let held = session.rows_held(window, list.list());
        // No range left to ask: every place it held is past the end of a list that got shorter.
        let keyed = given.is_empty() || given.iter().any(|given| given.keyed);
        let followed = match held.filter(|_| keyed) {
            Some(held) => self.follow(session, window, (&list, held), &given)?,
            None if twice(keys(&given).map(|(_, key)| key)) => Followed::Lost("two equal keys"),
            None => Followed::Stands,
        };
        match followed {
            Followed::Stands => {}
            Followed::Moved(now, by) => (given, moved) = (now, Some(by)),
            // As a list without keys, this once.
            Followed::Lost(why) => {
                tracing::debug!(
                    panel = list.panel,
                    why,
                    "the keys of a long list do not tell"
                );
                given.iter_mut().for_each(|given| given.keys.clear());
            }
        }
        list.keys = keys(&given).collect();
        list.rows = given.into_iter().flat_map(|given| given.rows).collect();
        list.moved = moved;
        Ok(list)
    }

    /// The rows of one range of `list`, asked of the guest now.
    fn rows_of(
        &self,
        session: &Session,
        window: WindowId,
        list: &PanelRows,
        asked: Range<u32>,
    ) -> Result<Given, String> {
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::Rows {
            window: window.0,
            panel: list.panel.clone(),
            id: list.id.clone(),
            from: asked.start,
            to: asked.end,
        };
        let (rows, keys, keyed) = match self.call(&mut reach, request) {
            Ok(wire::Response::Rows(rows)) => (rows, Vec::new(), false),
            Ok(wire::Response::KeyedRows(rows)) => {
                let (rows, keys) = rows.into_iter().map(|keyed| (keyed.row, keyed.key)).unzip();
                (rows, keys, true)
            }
            Ok(_) => return Err("an answer out of place to `rows`".to_string()),
            Err(error) => {
                tracing::warn!(panel = list.panel, %error, "extension's rows failed");
                (Vec::new(), Vec::new(), false)
            }
        };
        if rows.len() > asked.len() {
            let (given, asked) = (rows.len(), asked.len());
            return Err(format!(
                "{given} rows of a long list where {asked} were asked"
            ));
        }
        let mut rows = rows.into_iter();
        let row = |index| {
            let row = rows.next().flatten().map(|row| self.list_row(row));
            Ok((index, row.transpose()?))
        };
        Ok(Given {
            rows: asked.clone().map(row).collect::<Result<_, String>>()?,
            keys: asked.clone().zip(keys).collect(),
            range: asked,
            keyed,
        })
    }

    /// Where the rows `held` stand now, by the keys of those `given` for the places they had; where any
    /// moved, by the guest ([`wire::Request::RowsAt`]), and the rows at the places they moved to.
    fn follow(
        &self,
        session: &Session,
        window: WindowId,
        (list, held): (&PanelRows, &RowsHeld),
        given: &[Given],
    ) -> Result<Followed, String> {
        let own = |(_, key): &(u32, u64)| *key;
        if twice(held.keys.iter().map(own)) || twice(keys(given).map(|(_, key)| key)) {
            return Ok(Followed::Lost("two equal keys"));
        }
        let stands = |(index, key): &(u32, u64)| {
            let given = given.iter().find(|given| given.range.contains(index));
            *index < list.count && given.is_none_or(|given| given.key(*index) == Some(*key))
        };
        if held.keys.iter().all(stands) {
            return Ok(Followed::Stands);
        }

        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::RowsAt {
            window: window.0,
            panel: list.panel.clone(),
            id: list.id.clone(),
            keys: held.keys.iter().map(own).collect(),
        };
        let at = match self.call(&mut reach, request) {
            Ok(wire::Response::RowsAt(at)) => at,
            Ok(_) => return Err("an answer out of place to `rows_at`".to_string()),
            Err(error) => {
                tracing::debug!(panel = list.panel, %error, "extension's keys failed");
                return Ok(Followed::Lost("a failure"));
            }
        };
        if at.len() > held.keys.len() {
            let (given, asked) = (at.len(), held.keys.len());
            return Err(format!("{given} indexes of rows where {asked} were asked"));
        }
        let mut at = at.into_iter();
        let rows: Vec<(u32, Option<u32>)> = (held.keys.iter())
            .map(|(index, _)| (*index, at.next().flatten().filter(|now| *now < list.count)))
            .collect();
        if twice(rows.iter().filter_map(|(_, now)| *now)) {
            return Ok(Followed::Lost("two rows at one index"));
        }

        let kept = held.read.and_then(|read| kept(&rows, read));
        let ranges = moved_ranges(held, &rows, kept, list.count);
        let mut now = Vec::with_capacity(ranges.len());
        for range in ranges {
            now.push(match given.iter().find(|given| given.range == range) {
                Some(given) => given.clone(),
                None => self.rows_of(session, window, list, range)?,
            });
        }
        let keyed = |(was, _): &(u32, u32)| {
            let key = held.keys.iter().find(|(index, _)| index == was);
            key.map(|(_, key)| *key)
        };
        // Another there: the extension changed its list between two calls.
        let changed = kept.is_some_and(|kept| {
            let now = now.iter().find(|given| given.range.contains(&kept.1));
            now.is_some_and(|given| given.key(kept.1) != keyed(&kept))
        });
        if changed {
            return Ok(Followed::Lost("the list changed between two calls"));
        }
        if twice(keys(&now).map(|(_, key)| key)) {
            return Ok(Followed::Lost("two equal keys"));
        }
        Ok(Followed::Moved(now, RowsMoved { rows, kept }))
    }

    /// A row of a long list: what stands in a panel alone, a list too, is refused in it.
    fn list_row(&self, row: wire::Content) -> Result<Content, String> {
        if !matches!(row, wire::Content::Row { .. }) {
            return Err("a row of a long list that is none".to_string());
        }
        (self.content(row)).map_err(|reason| format!("in a row of a long list: {reason}"))
    }
}

/// What a guest gave for one range of a long list.
#[derive(Clone)]
struct Given {
    range: Range<u32>,
    rows: Vec<(u32, Option<Content>)>,
    keys: Vec<(u32, u64)>,
    /// It answered with keys.
    keyed: bool,
}

impl Given {
    /// The key of the row at `index`.
    fn key(&self, index: u32) -> Option<u64> {
        let own = self.keys.iter().find(|(own, _)| *own == index);
        own.map(|(_, key)| *key)
    }
}

/// How the rows a list held stand to those given now.
enum Followed {
    Stands,
    Moved(Vec<Given>, RowsMoved),
    /// The keys do not tell, for this reason.
    Lost(&'static str),
}

fn keys(given: &[Given]) -> impl Iterator<Item = (u32, u64)> {
    given.iter().flat_map(|given| given.keys.iter().copied())
}

fn twice<T: Eq + std::hash::Hash>(mut all: impl Iterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    !all.all(|one| seen.insert(one))
}

/// The row that keeps its place on the screen, by its former and its new index: `read`, else the nearest
/// after it that is there, else the nearest before it, of the `rows` that stood in one unbroken run with
/// it. The run round a focused row out of view is another.
fn kept(rows: &[(u32, Option<u32>)], read: u32) -> Option<(u32, u32)> {
    let at = rows.iter().position(|(was, _)| *was == read)?;
    let mut runs = rows.chunk_by(|a, b| a.0 + 1 == b.0);
    let mut from = 0;
    let run = runs.find(|run| {
        from += run.len();
        at < from
    })?;
    let there = |(was, now): &(u32, Option<u32>)| Some((*was, (*now)?));
    let (before, after) = run.split_at(at + run.len() - from);
    (after.iter().find_map(there)).or_else(|| before.iter().rev().find_map(there))
}

/// The ranges `held` had places for, moved with their rows: the view's by as much as the `kept` row, the
/// focused row's own by as much as that row, none where that row is gone. In order, within `count`, joined
/// where they meet.
fn moved_ranges(
    held: &RowsHeld,
    rows: &[(u32, Option<u32>)],
    kept: Option<(u32, u32)>,
    count: u32,
) -> Vec<Range<u32>> {
    let now = |was: u32| {
        rows.iter()
            .find(|(own, _)| *own == was)
            .map(|(_, now)| *now)
    };
    let has = |range: &Range<u32>, row: Option<u32>| row.is_some_and(|row| range.contains(&row));
    let by = |range: &Range<u32>, (was, now): (u32, u32)| {
        let to = |index: u32| {
            let index = i64::from(index) + i64::from(now) - i64::from(was);
            // Within a `u32` by the clamp.
            index.clamp(0, i64::from(count)) as u32
        };
        to(range.start)..to(range.end)
    };
    let mut ranges = Vec::new();
    for range in &held.ranges {
        let view = match held.read {
            Some(_) => has(range, held.read),
            None => held.ranges.len() == 1 || !has(range, held.focused),
        };
        let focused = held.focused.filter(|row| range.contains(row));
        if view {
            ranges.push(by(range, kept.unwrap_or((0, 0))));
        }
        // Its key may not be known yet: then it is where it was.
        if let Some(row) = focused
            && let Some(to) = now(row).unwrap_or(Some(row))
        {
            match view {
                // In view, and gone from there by itself: its own place, with its neighbors.
                true => ranges.push(to.saturating_sub(1)..to.saturating_add(2).min(count)),
                false => ranges.push(by(range, (row, to))),
            }
        }
        if !view && focused.is_none() {
            ranges.push(by(range, (0, 0)));
        }
    }
    ranges.retain(|range| !range.is_empty());
    ranges.sort_by_key(|range| range.start);
    ranges.dedup_by(|next, range| {
        let meet = next.start <= range.end;
        if meet {
            range.end = range.end.max(next.end);
        }
        meet
    });
    ranges
}

impl Hosted {
    /// What the guest shows in the own window of its `panel` ([`wire::Request::Window`]); nothing where
    /// it is stopped or fails, or its extension is off. A part out of place stops it, and so does an
    /// outside guest's answer, which has no way to open a window.
    pub(crate) fn own_window(
        &self,
        session: &Session,
        window: WindowId,
        panel: &str,
    ) -> WindowContent {
        if self.stopped().is_some() || !session.extension_on(self.id) {
            return WindowContent::default();
        }
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::Window {
            window: window.0,
            panel: panel.to_string(),
        };
        let navigator = || crate::navigator::overview(session, window);
        let place = InPanel {
            id: panel,
            drawer: false,
            navigator: &navigator,
            pictures: std::cell::RefCell::default(),
        };
        let stands = Stands {
            panel: Some(Within::Panel(&place)),
            near: Some(session.zoomed_in(window)),
        };
        let part = |content: Option<wire::Content>| {
            (content.map(|content| self.fill(content, stands))).transpose()
        };
        let parts = |shown: wire::WindowContent| {
            let picture = match part(shown.picture)? {
                Some(Content::Picture(picture)) => Some(picture),
                Some(_) => return Err("a window's picture that is none".to_string()),
                None => None,
            };
            Ok(WindowContent {
                title: self.text(shown.title)?,
                picture,
                above: part(shown.above)?,
                beside: part(shown.beside)?,
                status: shown.status.map(|text| self.text(text)).transpose()?,
            })
        };
        let content = match self.call(&mut reach, request) {
            Ok(wire::Response::Window(shown)) if self.origin.native() => parts(*shown),
            Ok(_) => Err("an answer out of place to `window`".to_string()),
            Err(error) => {
                tracing::warn!(panel, %error, "extension's window failed");
                return WindowContent::default();
            }
        };
        content.unwrap_or_else(|reason| {
            self.stop(reason);
            WindowContent::default()
        })
    }

    /// What the guest shows at its tab `tab` of the Settings window
    /// ([`wire::Request::SettingsTab`]), where no picture of the core's stands. A failure of its own
    /// shows its words and leaves it running; stopped, by this very answer too, it shows why, and
    /// one stopped before is not asked.
    pub(crate) fn settings_tab(&self, session: &Session, tab: &str) -> Content {
        if let Some(why) = session.stopped(self.id) {
            return Content::Warning(why);
        }
        let content = match self.settings_answer(session, tab, Stands::default()) {
            Ok(content) => content.unwrap_or_else(|reason| {
                self.stop(reason);
                Content::List(Vec::new())
            }),
            Err(error) => Content::Warning(Text::Message {
                key: TextKey::error(error.code),
                args: error.args,
            }),
        };
        (session.stopped(self.id)).map_or(content, Content::Warning)
    }

    /// The rows of its page `tab` among View's own on the Color tab
    /// ([`wire::SettingsPlace::Color`]), no field of them taking the focus by itself. None where it
    /// answers none, is stopped or fails: its words would stand there with no word whose they are. An
    /// answer that is no list of settings alone stops it.
    pub(crate) fn color_rows(&self, session: &Session, tab: &str) -> Vec<Content> {
        if self.stopped().is_some() {
            return Vec::new();
        }
        let stands = Stands {
            panel: Some(Within::ViewTab),
            near: None,
        };
        let Ok(content) = self.settings_answer(session, tab, stands) else {
            return Vec::new();
        };
        let is_setting = |row: &Content| matches!(row, Content::Setting { .. });
        let rows = content.and_then(|content| match content {
            Content::List(rows) if rows.iter().all(is_setting) => Ok(rows),
            _ => Err("an answer for the Color tab that is no list of settings".to_string()),
        });
        rows.unwrap_or_else(|reason| {
            self.stop(reason);
            Vec::new()
        })
    }

    /// The answer to [`wire::Request::SettingsTab`] for `tab`, none an empty list, or why it is out of
    /// place; its own failure, which the log is told.
    fn settings_answer(
        &self,
        session: &Session,
        tab: &str,
        stands: Stands<'_>,
    ) -> Result<Result<Content, String>, Error> {
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::SettingsTab {
            tab: tab.to_string(),
        };
        match self.call(&mut reach, request) {
            Ok(wire::Response::Content(Some(content))) => Ok(self.fill(content, stands)),
            Ok(wire::Response::Content(None)) => Ok(Ok(Content::List(Vec::new()))),
            Ok(_) => Ok(Err("an answer out of place to `settings_tab`".to_string())),
            Err(error) => {
                tracing::warn!(tab, %error, "extension's settings failed");
                Err(error)
            }
        }
    }
}

/// What a guest's command answers the picker of its mark: [`wire::Request::Pick`], answered by
/// [`wire::Reply::Pick`], or by nothing where the command takes no color.
pub(super) fn pick(hosted: &Arc<Hosted>, command: &'static str) -> ColorPick {
    let hosted = Arc::clone(hosted);
    Arc::new(move |session: &Session, run: &Invocation| {
        if hosted.stopped().is_some() || !session.extension_on(hosted.id) {
            return None;
        }
        let mut reach = Look {
            id: hosted.id,
            session,
        };
        let request = wire::Request::Pick {
            command: command.to_string(),
            settings: run.settings.clone(),
        };
        let reply = match hosted.call(&mut reach, request) {
            Ok(wire::Response::Reply(wire::Reply::Pick { title, color, run })) => {
                let picked = (hosted.text(title)).and_then(|title| {
                    Ok((title, hosted.invocation(run).map_err(|e| e.to_string())?))
                });
                picked
                    .map(|(title, run)| Some(MarkPick::channels(title, MarkColor::new(color), run)))
            }
            Ok(wire::Response::Reply(wire::Reply::Ignored) | wire::Response::Done) => Ok(None),
            Ok(_) => Err("an answer out of place to `pick`".to_string()),
            Err(error) => {
                tracing::warn!(command, %error, "extension's pick failed");
                Ok(None)
            }
        };
        reply.unwrap_or_else(|reason| {
            hosted.stop(reason);
            None
        })
    })
}

impl Session {
    /// What holds in a window for its panels' contexts: its tool, and the way to ask the guest of a
    /// panel offered by its answer. [`Hosted::call`] holds that guest's lock, so what this gives is
    /// never asked inside a guest's call, a query of a guest's or its [`super::Act`] included.
    pub fn holding(&self, window: WindowId) -> Holding<'_> {
        Holding {
            tool: self.tool(window).unwrap_or_default(),
            asks: Some((self, window)),
        }
    }

    /// Whether the guest that registered `panel` offers it in `window` now ([`Hosted::offers`]).
    pub(crate) fn guest_offers(&self, window: WindowId, panel: &str) -> bool {
        (self.panel_source(panel))
            .and_then(|id| self.guest(id))
            .is_some_and(|hosted| hosted.offers(self, window, panel))
    }

    /// The marks the on guests show whatever the tool in hand ([`wire::Request::Marks`]), laid
    /// with the window's overlay each time it is laid. A failure is the guest's alone.
    pub fn guest_marks(&self, window: WindowId, out: &mut Overlay) {
        for hosted in &self.listing.guests {
            if !hosted.marks || hosted.stopped().is_some() || !self.extension_on(hosted.id) {
                continue;
            }
            let mut reach = Look {
                id: hosted.id,
                session: self,
            };
            let marks = match hosted.call(&mut reach, wire::Request::Marks { window: window.0 }) {
                Ok(wire::Response::Marks(marks)) => (marks.into_iter())
                    .map(|mark| hosted.mark(mark))
                    .collect::<Result<Vec<_>, _>>(),
                Ok(_) => Err("an answer out of place to `marks`".to_string()),
                Err(error) => {
                    tracing::warn!(extension = hosted.id, %error, "extension's marks failed");
                    Ok(Vec::new())
                }
            };
            match marks {
                Ok(marks) => marks.into_iter().for_each(|mark| out.push(mark)),
                Err(reason) => hosted.stop(reason),
            }
        }
    }
}

/// A guest panel's title other than the message View reads for it is refused (`point.name`).
pub(super) fn check_title(source: &str, decl: &wire::PanelDecl) -> Result<(), Error> {
    if decl.title == TextKey::panel_title(&decl.id).id {
        return Ok(());
    }
    Err(Error::new("point.name")
        .arg("point", "panel")
        .arg("name", decl.title.as_str())
        .arg("source", source))
}
