//! The proxies of a guest's panels, its marks shown whatever the tool and its answers to View's
//! color picker.
//!

use std::ops::Range;
use std::sync::Arc;

use ifpdf_view_extension as wire;

use super::{Hosted, InPanel, LongRow, Look, Origin, Stands, Within, fits, icon, keep, tree_item};
use crate::extension::{
    Content, Holding, Overlay, Panel, PanelContext, PanelMeaning, PanelPlace, PanelSpec, PanelView,
};
use crate::session::canvas::CanvasAt;
use crate::session::panel_window::WindowContent;
use crate::session::quality::{ColorPick, MarkColor, MarkPick};
use crate::session::rows::{kept, moved_ranges, twice};
use crate::session::{Session, WindowId};
use crate::{
    Ends, Error, Invocation, Own, PanelRows, RowsHeld, RowsMoved, ShowRow, Text, TextKey, ViewKind,
};

/// A guest's panel.
pub(super) struct GuestPanel {
    pub(super) hosted: Arc<Hosted>,
    pub(super) spec: PanelSpec,
}

impl GuestPanel {
    /// The proxy of a declared panel, its title checked by the registrar. A place or a context that
    /// this View does not know is refused by the reason it gives, never taken for another.
    pub(super) fn new(hosted: Arc<Hosted>, decl: &wire::PanelDecl) -> Result<GuestPanel, String> {
        let strange = |what: &str| format!("{what} this View does not know, of `{}`", decl.id);
        let place = match &decl.place {
            wire::PanelPlace::Side | wire::PanelPlace::Detail(_) => PanelPlace::Side,
            wire::PanelPlace::Drawer(i) => PanelPlace::Drawer(icon(i.clone())),
            wire::PanelPlace::Source(face) | wire::PanelPlace::Work(face) => {
                PanelPlace::Drawer(icon(face.icon.clone()))
            }
            wire::PanelPlace::Structure => PanelPlace::Structure,
            _ => return Err(strange("a panel's place")),
        };
        let meaning = match &decl.place {
            wire::PanelPlace::Source(_) => Some(PanelMeaning::Source),
            wire::PanelPlace::Detail(_) => Some(PanelMeaning::Detail),
            wire::PanelPlace::Work(_) => Some(PanelMeaning::Work),
            _ => None,
        };
        let contexts = (decl.contexts.iter()).map(|context| match context {
            wire::PanelContext::Tool(tool) => Ok(PanelContext::Tool(keep(tool.clone()))),
            wire::PanelContext::Asked => Ok(PanelContext::Asked),
            _ => Err(strange("a panel's context")),
        });
        // A section has no form for its word and its width.
        let face = match &decl.place {
            wire::PanelPlace::Source(face) | wire::PanelPlace::Work(face) => Some(face),
            _ => None,
        };
        let mut spec = PanelSpec::side(keep(decl.id.clone()));
        spec.place = place;
        spec.contexts = contexts.collect::<Result<_, _>>()?;
        spec.full_mode = decl.full_mode;
        spec.window = decl.window.as_ref().map(|own| keep(own.command.clone()));
        spec.work = matches!(decl.place, wire::PanelPlace::Work(_));
        spec.word = face.and_then(|face| face.word.clone()).map(keep);
        spec.wide = face.is_some_and(|face| face.wide);
        spec.meaning = meaning;
        Ok(GuestPanel { hosted, spec })
    }
}

impl Panel for GuestPanel {
    fn spec(&self) -> PanelSpec {
        self.spec.clone()
    }

    /// Its content by [`wire::Request::Panel`].
    fn content(&self, cx: &PanelView<'_>) -> Content {
        (self.hosted).panel(cx.session(), cx.window(), (self.spec.id, self.spec.place))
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

    /// What the guest shows in `window` at `panel`, which stands in `place`; an empty list
    /// where the guest has none or fails, or its extension is off: the guest is not asked then. Nor is
    /// one not of View's own for a drawer on the tab Differences, where it stands for the file beside.
    fn panel(
        &self,
        session: &Session,
        window: WindowId,
        (panel, place): (&str, PanelPlace),
    ) -> Content {
        let drawer = matches!(place, PanelPlace::Drawer(_));
        let asked = !(drawer && session.is_differences(window)) || session.owns(self.id);
        (asked
            .then(|| self.answered(session, window, (panel, place)))
            .flatten())
        .unwrap_or_else(|| Content::List(Vec::new()))
    }

    /// [`Hosted::panel`]; none in place of the empty list.
    fn answered(
        &self,
        session: &Session,
        window: WindowId,
        (panel, place): (&str, PanelPlace),
    ) -> Option<Content> {
        if self.stopped().is_some() || !session.extension_on(self.id) {
            return None;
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
            drawer: place != PanelPlace::Side,
            structure: place == PanelPlace::Structure,
            navigator: &navigator,
            canvas: &|id| {
                let own_window = false;
                session.canvas_key(panel, id, CanvasAt { window, own_window })
            },
            pictures: std::cell::RefCell::default(),
            main: std::cell::Cell::default(),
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
        match content? {
            // Its rows are asked after its content, and that call may have stopped it.
            Ok(content) => self.stopped().is_none().then_some(content),
            Err(reason) => {
                self.stop(reason);
                None
            }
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
            ..Stands::default()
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
                    // As far as in View's list, in whose place it stands.
                    apart: place.structure,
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
        let mut listed = |items: Vec<wire::Content>| -> Result<Vec<Content>, String> {
            let mut shown = Vec::with_capacity(items.len());
            for content in items {
                match content {
                    wire::Content::CommentButtons(n)
                        if place.drawer && self.origin == Origin::BuiltIn =>
                    {
                        shown.extend(session.comment_buttons(window, n));
                    }
                    content => shown.push(item(content)?),
                }
            }
            Ok(shown)
        };
        match content {
            wire::Content::List(items) => listed(items).map(Content::List),
            // The place of Structure has three parts of its own ([`Session::in_structure`]).
            wire::Content::Pinned(pinned) if place.drawer && !place.structure => {
                let end = |which: &str, items| {
                    (self.contents(items, stands))
                        .map_err(|reason| format!("in the {which} of a list: {reason}"))
                };
                Ok(Content::Parts {
                    head: end("head", pinned.head)?,
                    items: listed(pinned.body)?,
                    foot: end("foot", pinned.foot)?,
                    ends: Ends::Given,
                })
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
        let of = list.apart.then_some((session, window));
        let row = |index| {
            let row = rows.next().flatten();
            let row = row.map(|row| self.list_row(row, list, of));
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

    /// Its buttons for `comment` ([`wire::Request::CommentButtons`]); none where its call fails, or why
    /// the answer stops it.
    fn buttons(
        &self,
        session: &Session,
        window: WindowId,
        comment: wire::ChosenComment,
    ) -> Result<Vec<Content>, String> {
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::CommentButtons {
            window: window.0,
            comment,
        };
        let items = match self.call(&mut reach, request) {
            Ok(wire::Response::Contents(items)) => items,
            Ok(_) => return Err("an answer out of place to `comment_buttons`".to_string()),
            Err(error) => {
                tracing::warn!(extension = self.id, %error, "extension's buttons failed");
                return Ok(Vec::new());
            }
        };
        let button = |item| match item {
            wire::Content::Button { .. } => self.content(item),
            _ => Err("an item under a comment that is no button".to_string()),
        };
        items.into_iter().map(button).collect()
    }

    /// A row of a long list: what stands in a panel alone, a list too, is refused in it. In the place of
    /// Structure, with the window `of` it, also a layer's.
    fn list_row(
        &self,
        row: wire::Content,
        list: &PanelRows,
        of: Option<(&Session, WindowId)>,
    ) -> Result<Content, String> {
        let stands = Stands {
            row: Some(LongRow {
                panel: &list.panel,
                tall: list.height >= wire::kinds::RowLines::Two.height(),
            }),
            ..Stands::default()
        };
        let row = match (row, of) {
            (row @ wire::Content::Row { .. }, _) => self.fill(row, stands),
            (row @ wire::Content::LayerRow { .. }, Some(of)) => self.layer_row(row, of),
            _ => return Err("a row of a long list that is none".to_string()),
        };
        row.map_err(|reason| format!("in a row of a long list: {reason}"))
    }

    /// A [`wire::Content::LayerRow`] as View's own list has it.
    fn layer_row(
        &self,
        row: wire::Content,
        (session, window): (&Session, WindowId),
    ) -> Result<Content, String> {
        let wire::Content::LayerRow {
            layer,
            fold,
            count,
            selected,
            run,
            hover,
            tree,
        } = row
        else {
            return Err("no layer's row".to_string());
        };
        if !matches!(*fold, wire::Content::Fold { .. }) {
            return Err("a layer's row whose fold is none".to_string());
        }
        let of = crate::panels::LayerRow {
            fold: self.content(*fold)?,
            tree: tree.map(tree_item),
            count: count.map(|count| self.text(count)).transpose()?,
            selected,
            run: (run.map(|run| self.invocation(run)).transpose())
                .map_err(|error| error.to_string())?,
            hover: hover.map(|hover| self.hover(hover)).transpose()?,
            absent: None,
        };
        Ok(crate::panels::given_layer_row(session, window, layer, of))
    }
}

/// What the guest in the place of the list of Structure answered: its list, if any, and what stands
/// before and after it.
pub(crate) struct InStructure {
    pub(crate) before: Vec<Content>,
    pub(crate) list: Option<PanelRows>,
    pub(crate) after: Vec<Content>,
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

impl Hosted {
    /// What the guest shows of its `panel` at the end of the status line of a program's window
    /// ([`crate::Edges`]): a few things in one row, each a label, a mark, a link or a button. Anything
    /// else has no room in the line and stops it.
    pub(crate) fn state(&self, session: &Session, window: WindowId, panel: &str) -> Vec<Content> {
        let place = PanelPlace::Side;
        let items = match self.answered(session, window, (panel, place)) {
            Some(Content::List(items)) => items,
            one => one.into_iter().collect(),
        };
        let stands = |item: &Content| {
            matches!(
                item,
                Content::Label(_)
                    | Content::Mark { .. }
                    | Content::Link { .. }
                    | Content::Press { .. }
                    | Content::Button { .. }
            )
        };
        if items.iter().all(stands) {
            return items;
        }
        self.stop(format!(
            "`{panel}` shows in the status line what does not stand there: a label, a mark, a link, a \
             press and a button do, alone or in a list"
        ));
        Vec::new()
    }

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
            structure: false,
            navigator: &navigator,
            canvas: &|id| {
                let own_window = true;
                session.canvas_key(panel, id, CanvasAt { window, own_window })
            },
            pictures: std::cell::RefCell::default(),
            main: std::cell::Cell::default(),
        };
        let stands = Stands {
            panel: Some(Within::Panel(&place)),
            near: Some(session.zoomed_in(window)),
            ..Stands::default()
        };
        let part = |content: Option<wire::Content>| {
            (content.map(|content| self.fill(content, stands))).transpose()
        };
        let parts = |shown: wire::WindowContent| {
            let canvas_of = |own: &Own| match ViewKind::of(own) {
                Some(ViewKind::Canvas(canvas)) => Some(canvas.clone()),
                _ => None,
            };
            let (picture, canvas) = match part(shown.picture)? {
                Some(Content::Picture(picture)) => (Some(picture), None),
                Some(Content::Own(own)) if let Some(canvas) = canvas_of(&own) => {
                    (None, Some(canvas))
                }
                Some(_) => return Err("a window's picture that is none".to_string()),
                None => (None, None),
            };
            Ok(WindowContent {
                title: self.text(shown.title)?,
                picture,
                canvas,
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
            ..Stands::default()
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
            unasked: false,
        }
    }

    /// Whether View has not stopped the guest that registered `panel`: a look that takes no lock.
    pub(crate) fn guest_runs(&self, panel: &str) -> bool {
        (self.panel_source(panel))
            .and_then(|id| self.guest(id))
            .is_some_and(|hosted| !hosted.is_stopped())
    }

    /// Whether the guest that registered `panel` offers it in `window` now ([`Hosted::offers`]).
    pub(crate) fn guest_offers(&self, window: WindowId, panel: &str) -> bool {
        (self.panel_source(panel))
            .and_then(|id| self.guest(id))
            .is_some_and(|hosted| hosted.offers(self, window, panel))
    }

    /// What the guest whose panel holds the place of the list of Structure shows there; none where none
    /// does or it is not asked or fails: off, out of its context, on the tab Differences.
    pub(crate) fn in_structure(&self, window: WindowId) -> Option<InStructure> {
        let of = |spec: &&&PanelSpec| spec.place == PanelPlace::Structure;
        let offered = self.offered_panels();
        let spec = offered.iter().find(of)?;
        if self.is_differences(window) || !self.holding(window).shows(spec) {
            return None;
        }
        let hosted = self.guest(self.panel_source(spec.id)?)?;
        let content = hosted.answered(self, window, (spec.id, spec.place))?;
        let items = match content {
            Content::List(items) => items,
            content => vec![content],
        };
        let mut shown = InStructure {
            before: Vec::new(),
            list: None,
            after: Vec::new(),
        };
        for item in items {
            match item {
                Content::Rows(list) => shown.list = Some(list),
                item if shown.list.is_none() => shown.before.push(item),
                item => shown.after.push(item),
            }
        }
        Some(shown)
    }

    /// The buttons of the on guests for the comment `n`, from 1, of the list Comments was just told,
    /// in the order of their registration. What fails or
    /// is out of place is that guest's alone.
    fn comment_buttons(&self, window: WindowId, n: usize) -> Vec<Content> {
        let mut buttons = Vec::new();
        let Some(comment) = self.chosen_comment(window, n) else {
            return buttons;
        };
        for hosted in &self.listing.guests {
            let on = hosted.stopped().is_none() && self.extension_on(hosted.id);
            if !hosted.comment_buttons || !on {
                continue;
            }
            match hosted.buttons(self, window, comment.clone()) {
                Ok(own) => buttons.extend(own),
                Err(reason) => hosted.stop(reason),
            }
        }
        buttons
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
