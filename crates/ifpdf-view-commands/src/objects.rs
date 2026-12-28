//! The tree of the forms placed on a PDF window's page and their layout data, for the Objects
//! drawer: read in a job of its own while Objects is open, for the page
//! shown, once the file information is ready; stopped by `view.draw.stop` and by a page change;
//! its answer kept per document and page. Selection, folds and lists shown whole are per window,
//! dropped at a page or document change.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_qc::layout::{self, Layout, LayoutError, Node, read_layout};
use ifpdf_view_shapes::Point;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Kind, Running, Session, WindowId};
use crate::extension::{Mark, Overlay, Shape, Space, Style};
use crate::info::InfoState;
use crate::jobs::{Job, JobError, Jobs};
use crate::registry::{Command, CommandId, NoOutput, NoSettings, Spec};
use crate::view::DocumentId;
use crate::{Error, PageRect, Registrar, RunContext};

pub(crate) const OBJECTS_HIGHLIGHT: &str = "objects.highlight";
pub(crate) const OBJECTS_SELECT: &str = "objects.select";
pub(crate) const OBJECTS_FOLD: &str = "objects.fold";
pub(crate) const OBJECTS_WHOLE: &str = "objects.whole";
pub(crate) const OBJECTS_SHOW: &str = "objects.show";

/// The segments of `polys` over page `page` as lines in the measuring look: how a Panels row
/// lights its panel and an Objects row its node's box;
/// `count` the segments, for the capacity.
pub(crate) fn line_marks(polys: &[Vec<Point>], count: usize, page: usize) -> Vec<Mark> {
    let mut marks = Vec::with_capacity(count);
    for poly in polys {
        for w in poly.windows(2) {
            if let [a, b] = w {
                marks.push(Mark {
                    space: Space::Page(page),
                    shape: Shape::Line([a.x, a.y], [b.x, b.y]),
                    style: Style::Measure,
                });
            }
        }
    }
    marks
}

/// A page's tree kept: the layout read, or why there is none.
pub(crate) type Kept = Arc<Result<Layout, Error>>;

/// A node's identity: its outer form and the index of its placement.
pub(crate) type NodeKey = ([u32; 2], usize);

/// What one window's tree shows beside the layout: kept for one document and page.
#[derive(Default)]
pub(crate) struct TreeState {
    /// The document and page the state belongs to.
    key: Option<(DocumentId, usize)>,
    /// The node under the pointer.
    pub(crate) hovered: Option<NodeKey>,
    pub(crate) selected: Option<NodeKey>,
    /// The nodes whose fold differs from their start.
    pub(crate) toggled: HashSet<NodeKey>,
    /// The lists of children shown whole: a node's, or none for the top list.
    pub(crate) whole: HashSet<Option<NodeKey>>,
}

impl TreeState {
    /// Whether `node`, which has children, shows folded: its start,
    /// switched where it was toggled.
    pub(crate) fn folded(&self, node: &Node) -> bool {
        starts_folded(node) != self.toggled.contains(&(node.form, node.placement))
    }
}

/// A node's fold at the start.
fn starts_folded(node: &Node) -> bool {
    !(node.kind == layout::Kind::Group && node.grid.is_none())
}

/// The PDF windows' trees of Objects.
#[derive(Default)]
pub(crate) struct Objects {
    generation: u64,
    /// Each window's reading in flight: its document, page and generation.
    reading: HashMap<WindowId, (DocumentId, usize, u64)>,
    /// A window's reading stopped by `view.draw.stop`: not started again for that document and
    /// page while the drawer stays open on it.
    stopped: HashMap<WindowId, (DocumentId, usize)>,
    state: HashMap<WindowId, TreeState>,
}

/// What Objects shows for a PDF window's page.
pub(crate) enum ObjectsShown<'a> {
    /// The file information or the reading runs.
    Reading,
    /// The reading was stopped.
    Stopped,
    /// The file information failed, or the page could not be read: the reason.
    Failed(Error),
    /// The page's tree.
    Read { layout: &'a Layout },
}

/// The file information a reading needs: none while it runs, its failure, or the information.
fn ready(info: &InfoState) -> Option<Result<Arc<ifpdf_view_document::FileInfo>, Error>> {
    match info {
        InfoState::Reading => None,
        InfoState::Failed(error) => Some(Err(error.clone())),
        InfoState::Ready(info) => Some(match &info.report {
            Err(refused) => Err(crate::error::info_refused(refused)),
            Ok(_) => Ok(info.clone()),
        }),
    }
}

impl Session {
    /// The document and page a PDF window shows with Objects open; none for an empty window, one
    /// where another file is being read, or another drawer.
    fn objects_key(&self, window: WindowId) -> Option<(DocumentId, usize)> {
        let drawer = self.arrangement(window)?.drawer.as_deref();
        if drawer != Some(crate::panels::OBJECTS) {
            return None;
        }
        let view = self.views.get(&window)?;
        if view.stands_still() {
            return None;
        }
        Some((view.document?, view.page))
    }




    pub(crate) fn schedule_objects(&mut self, jobs: &Jobs) {
        for window in self.windows.clone() {
            let key = self.objects_key(window);
            let shown = (self.views.get(&window)).and_then(|v| Some((v.document?, v.page)));
            let objects = &mut self.objects;
            if let Some(&(document, page, _)) = objects.reading.get(&window)
                && key != Some((document, page))
            {
                objects.reading.remove(&window);
                self.stop_jobs(window, Some(Kind::Objects));
            }
            let objects = &mut self.objects;
            if objects
                .stopped
                .get(&window)
                .is_some_and(|k| key != Some(*k))
            {
                objects.stopped.remove(&window);
            }
            if let Some(state) = objects.state.get_mut(&window)
                && state.key != shown
            {
                *state = TreeState {
                    key: shown,
                    ..TreeState::default()
                };
            }
            let Some((document, page)) = key else {
                continue;
            };
            let busy =
                objects.reading.contains_key(&window) || objects.stopped.contains_key(&window);
            let Some(open) = self.documents.get(&document) else {
                continue;
            };
            if busy || open.layouts.contains_key(&page) {
                continue;
            }
            let Some(Ok(info)) = self.info.get(&document).and_then(ready) else {
                // The drawer says why from the information's state: nothing to read.
                continue;
            };
            let Some(engine) = open.document.engine().cloned() else {
                // A file that is not a PDF has no objects: no job.
                if let Some(open) = self.documents.get_mut(&document) {
                    (open.layouts).insert(page, Arc::new(Ok(Layout::default())));
                }
                continue;
            };
            let generation = self.objects.generation + 1;
            self.objects.generation = generation;
            let handle = jobs.spawn(Job::new(move |stop| {
                let cancel = Cancel::new();
                let flag = cancel.clone();
                stop.on_stop(move || flag.cancel());
                let forms = (info.report.as_ref().ok())
                    .and_then(|report| report.data.forms.as_deref())
                    .unwrap_or_default();
                let number = u32::try_from(page).unwrap_or(u32::MAX);
                match read_layout(&engine, forms, number, &cancel) {
                    Ok(layout) => Ok(Box::new(layout)),
                    Err(LayoutError::Canceled) => Err(JobError::Stopped),
                }
            }));
            let log = self.job_spawned(Some(window), "objects", Vec::new());
            self.running.push(Running {
                window,
                kind: Kind::Objects,
                generation,
                trial: 0,
                handle,
                log,
            });
            (self.objects.reading).insert(window, (document, page, generation));
        }
    }

    /// A reading's answer: kept for its document and page; a stop marks the window's key
    /// stopped. An answer no longer in flight (its page left) is dropped.
    pub(crate) fn apply_objects(
        &mut self,
        window: WindowId,
        generation: u64,
        result: crate::jobs::JobResult,
    ) -> bool {
        let objects = &mut self.objects;
        let Some(&(document, page, current)) = objects.reading.get(&window) else {
            return false;
        };
        if current != generation {
            return false;
        }
        objects.reading.remove(&window);
        let kept = match result.map(|value| value.downcast::<Layout>()) {
            Ok(Ok(layout)) => Ok(*layout),
            Ok(Err(_)) => Err(Error::new("structure.read")
                .arg("reason", "not a tree")
                .arg("why", "objects")),
            Err(JobError::Stopped) => {
                objects.stopped.insert(window, (document, page));
                return true;
            }
            Err(error) => Err(error.to_error()),
        };
        if let Some(open) = self.documents.get_mut(&document) {
            open.layouts.insert(page, Arc::new(kept));
        }
        true
    }

    /// What Objects shows for a PDF window; none for an empty one.
    pub(crate) fn objects_shown(&self, window: WindowId) -> Option<ObjectsShown<'_>> {
        let view = self.views.get(&window)?;
        let document = view.document?;
        let open = self.documents.get(&document)?;
        if let Some(kept) = open.layouts.get(&view.page) {
            return Some(match kept.as_ref() {
                Ok(layout) => ObjectsShown::Read { layout },
                Err(error) => ObjectsShown::Failed(error.clone()),
            });
        }
        if (self.objects.stopped.get(&window)) == Some(&(document, view.page)) {
            return Some(ObjectsShown::Stopped);
        }
        match self.info.get(&document).and_then(ready) {
            Some(Err(error)) => Some(ObjectsShown::Failed(error)),
            _ => Some(ObjectsShown::Reading),
        }
    }

    /// A window's tree state for the page it shows, made on first use.
    pub(crate) fn objects_state(&mut self, window: WindowId) -> Option<&mut TreeState> {
        let view = self.views.get(&window)?;
        let shown = Some((view.document?, view.page));
        let state = self.objects.state.entry(window).or_default();
        if state.key != shown {
            *state = TreeState {
                key: shown,
                ..TreeState::default()
            };
        }
        Some(state)
    }

    /// A window's tree state, if it has one for the page it shows.
    pub(crate) fn objects_state_ref(&self, window: WindowId) -> Option<&TreeState> {
        let view = self.views.get(&window)?;
        let shown = Some((view.document?, view.page));
        self.objects.state.get(&window).filter(|s| s.key == shown)
    }

    /// The marks of the node under the pointer, else of the selected one: its box's four edges
    /// over the page shown, as a Panels row lights its panel; only while Objects is
    /// open on that page, as Messages draws only while its drawer is open (principle 9).
    pub fn objects_overlay(&self, window: WindowId, out: &mut Overlay) {
        if self.objects_key(window).is_none() {
            return;
        }
        let Some(ObjectsShown::Read { layout }) = self.objects_shown(window) else {
            return;
        };
        let Some(state) = self.objects_state_ref(window) else {
            return;
        };
        let Some(key) = state.hovered.or(state.selected) else {
            return;
        };
        let Some(page) = self.views.get(&window).map(|v| v.page) else {
            return;
        };
        if let Some(node) = find(&layout.roots, key) {
            let mut ring: Vec<Point> = (node.corners.iter())
                .map(|&[x, y]| Point { x, y })
                .collect();
            ring.extend(ring.first().copied());
            out.marks.extend(line_marks(&[ring], 4, page));
        }
    }

    /// The page's tree a PDF window shows, once read.
    pub(crate) fn objects_layout(&self, window: WindowId) -> Option<&Layout> {
        match self.objects_shown(window)? {
            ObjectsShown::Read { layout } => Some(layout),
            _ => None,
        }
    }

    /// The node of `key` in the tree the window shows; refused for the command `id` where the
    /// tree has no such node, or is not read.
    fn objects_node(&self, window: WindowId, id: &str, key: NodeKey) -> Result<&Node, Error> {
        (self.objects_layout(window))
            .and_then(|layout| find(&layout.roots, key))
            .ok_or_else(|| {
                let ([n, g], i) = key;
                Error::new("command.settings")
                    .arg("id", id)
                    .arg("key", "form")
                    .arg("reason", format!("{n} {g}, {i}"))
            })
    }

    /// `objects.highlight`: the node under the pointer, or none.
    fn objects_highlight(&mut self, window: WindowId, key: Option<NodeKey>) -> Result<(), Error> {
        if let Some(key) = key {
            self.objects_node(window, OBJECTS_HIGHLIGHT, key)?;
        }
        if let Some(state) = self.objects_state(window) {
            state.hovered = key;
        }
        Ok(())
    }

    /// `objects.select`: the node whose properties show, or none.
    fn objects_select(&mut self, window: WindowId, key: Option<NodeKey>) -> Result<(), Error> {
        if let Some(key) = key {
            self.objects_node(window, OBJECTS_SELECT, key)?;
        }
        if let Some(state) = self.objects_state(window) {
            state.selected = key;
        }
        Ok(())
    }

    /// `objects.fold`: folds or unfolds a node with children; with no `folded`, switches it.
    fn objects_fold(
        &mut self,
        window: WindowId,
        key: NodeKey,
        folded: Option<bool>,
    ) -> Result<(), Error> {
        let start = starts_folded(self.objects_node(window, OBJECTS_FOLD, key)?);
        if let Some(state) = self.objects_state(window) {
            let now = start != state.toggled.contains(&key);
            if folded.unwrap_or(!now) == start {
                state.toggled.remove(&key);
            } else {
                state.toggled.insert(key);
            }
        }
        Ok(())
    }

    /// `objects.whole`: shows a node's list of children whole, or the top list with none.
    fn objects_whole(&mut self, window: WindowId, key: Option<NodeKey>) -> Result<(), Error> {
        match key {
            Some(key) => drop(self.objects_node(window, OBJECTS_WHOLE, key)?),
            None if self.objects_layout(window).is_none() => return Ok(()),
            None => {}
        }
        if let Some(state) = self.objects_state(window) {
            state.whole.insert(key);
        }
        Ok(())
    }

    /// `objects.show`: zooms so the selected node's box fills the area; its page
    /// bounds go through the view's page-to-area mapping first, as a message's object does. With
    /// none selected, nothing.
    fn objects_show(&mut self, window: WindowId) -> Result<(), Error> {
        let Some(key) = self.objects_state_ref(window).and_then(|s| s.selected) else {
            return Ok(());
        };
        let [left, bottom, right, top] = self.objects_node(window, OBJECTS_SHOW, key)?.bounds();
        let Some(view) = self.views.get(&window) else {
            return Ok(());
        };
        let rect = PageRect {
            page: view.page,
            left,
            bottom,
            right,
            top,
        };
        let Some([l, t, r, b]) = super::meter::shown_rect(view, rect) else {
            return Ok(());
        };
        let ends = [view.area_point([l, t]), view.area_point([r, b])];
        let [Some([x0, y0]), Some([x1, y1])] = ends else {
            return Ok(());
        };
        let area = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
        self.zoom_rect(window, area);
        Ok(())
    }

    /// Forgets a window's readings and its tree state.
    pub(crate) fn forget_objects(&mut self, window: WindowId) {
        let objects = &mut self.objects;
        objects.reading.remove(&window);
        objects.stopped.remove(&window);
        objects.state.remove(&window);
    }

    /// The Objects readings started so far, for the tests.
    #[cfg(test)]
    pub(crate) fn objects_generation(&self) -> u64 {
        self.objects.generation
    }
}

/// The node of `key` among `nodes` and their descendants.
pub(crate) fn find(nodes: &[Node], key: NodeKey) -> Option<&Node> {
    nodes.iter().find_map(|node| {
        if (node.form, node.placement) == key {
            Some(node)
        } else {
            find(&node.children, key)
        }
    })
}

/// A node's settings: its outer form and its placement, both or neither (none).
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NodeSettings {
    /// The outer form's object number and generation, `[12, 0]`.
    #[serde(default)]
    form: Option<[u32; 2]>,
    /// The index of its placement in that form's placements.
    #[serde(default)]
    placement: Option<usize>,
}

impl NodeSettings {
    /// The node named, none, or refused for the command `id` with one of the two left out.
    fn key(&self, id: &str) -> Result<Option<NodeKey>, Error> {
        match (self.form, self.placement) {
            (Some(form), Some(placement)) => Ok(Some((form, placement))),
            (None, None) => Ok(None),
            (form, _) => Err(Error::new("command.settings")
                .arg("id", id)
                .arg("key", if form.is_some() { "placement" } else { "form" })
                .arg("reason", "form and placement go together")),
        }
    }
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FoldSettings {
    form: [u32; 2],
    placement: usize,
    /// Left out: switches it.
    #[serde(default)]
    folded: Option<bool>,
}

/// A command of the Objects tree on the window it runs in: it reads, has no menu place, is not
/// offered to the MCP server.
struct OnObjects<S> {
    id: &'static str,
    act: fn(&mut Session, WindowId, S) -> Result<(), Error>,
}

impl<S> Command for OnObjects<S>
where
    S: Serialize + serde::de::DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
{
    type Settings = S;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CommandId::new(self.id))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<NoOutput, Error> {
        let window = cx
            .window()
            .ok_or_else(|| Error::new("command.window").arg("id", self.id))?;
        (self.act)(cx.session(), window, settings)?;
        Ok(NoOutput {})
    }
}


pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(OnObjects::<NodeSettings> {
        id: OBJECTS_HIGHLIGHT,
        act: |s, w, of| s.objects_highlight(w, of.key(OBJECTS_HIGHLIGHT)?),
    })?;
    r.command(OnObjects::<NodeSettings> {
        id: OBJECTS_SELECT,
        act: |s, w, of| s.objects_select(w, of.key(OBJECTS_SELECT)?),
    })?;
    r.command(OnObjects::<FoldSettings> {
        id: OBJECTS_FOLD,
        act: |s, w, of| s.objects_fold(w, (of.form, of.placement), of.folded),
    })?;
    r.command(OnObjects::<NodeSettings> {
        id: OBJECTS_WHOLE,
        act: |s, w, of| s.objects_whole(w, of.key(OBJECTS_WHOLE)?),
    })?;
    r.command(OnObjects::<NoSettings> {
        id: OBJECTS_SHOW,
        act: |s, w, _| s.objects_show(w),
    })
}
