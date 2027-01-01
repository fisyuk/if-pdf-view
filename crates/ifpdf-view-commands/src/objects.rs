//! The tree of the forms placed on a PDF window's page and their layout data, for the Objects
//! drawer: read in a job of its own while Objects is open, for the page
//! shown, once the file information is ready; stopped by `view.draw.stop` and by a page change;
//! its answer kept per document and page. Selection and folds are per window, dropped at a page
//! or document change. Beside it, in the same way, what the engine shows of the forms under a
//! membership dictionary with layers switched ([`Memberships`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ifpdf_host::Cancel;
use ifpdf_view_drawing::LayerChoice;
use ifpdf_view_qc::layout::{
    self, ByLayer, Layout, LayoutError, Node, Place, Repeat, Repeats, by_layer, read_layout,
    repeats,
};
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
pub(crate) const OBJECTS_SHOW: &str = "objects.show";
pub(crate) const OBJECTS_VIEW: &str = "objects.view";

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

/// The forms of a page as they are kept: their tree, where its top level stands among the layers, and what
/// is laid on it on a grid.
#[derive(Default)]
pub(crate) struct PageForms {
    pub(crate) layout: Layout,
    pub(crate) groups: ByLayer,
    pub(crate) repeats: Repeats,
    /// Of each form of the top level, whether nothing is in it.
    bare: Vec<bool>,
    /// Where each form stands in the tree: the index at each level, from the top.
    places: HashMap<NodeKey, Vec<usize>>,
    /// The copies Imposition has a row of: the index of their repeat, and their place in it.
    copies: HashMap<NodeKey, (usize, usize)>,
    /// The repeats that stand under the copy of another, by the two indexes of that one.
    under: HashMap<(usize, usize), Vec<usize>>,
}

impl PageForms {
    fn new(layout: Layout, groups: ByLayer, repeats: Repeats) -> PageForms {
        fn walk(nodes: &[Node], path: &mut Vec<usize>, out: &mut HashMap<NodeKey, Vec<usize>>) {
            for (index, node) in nodes.iter().enumerate() {
                path.push(index);
                out.entry((node.form, node.placement))
                    .or_insert_with(|| path.clone());
                walk(&node.children, path, out);
                path.pop();
            }
        }
        let mut places = HashMap::new();
        walk(&layout.roots, &mut Vec::new(), &mut places);
        let (mut copies, mut under) = (HashMap::new(), HashMap::<_, Vec<usize>>::new());
        for (at, repeat) in repeats.repeats.iter().enumerate() {
            let own = repeat.sets.first().into_iter().flat_map(|set| &set.copies);
            copies.extend(own.enumerate().map(|(place, copy)| (*copy, (at, place))));
            if let Some(around) = repeat.inside {
                under.entry(around).or_default().push(at);
            }
        }
        PageForms {
            bare: (layout.roots.iter().map(|node| node.children.is_empty())).collect(),
            layout,
            groups,
            repeats,
            places,
            copies,
            under,
        }
    }

    /// The forms from the top of the tree down to that of `key`.
    fn down_to(&self, key: NodeKey) -> impl Iterator<Item = &Node> {
        let mut nodes = Some(self.layout.roots.as_slice());
        let path = self.places.get(&key).into_iter().flatten();
        path.map_while(move |index| {
            let node = nodes?.get(*index)?;
            nodes = Some(&node.children);
            Some(node)
        })
    }

    /// Whether nothing is in the form of the top level at `index`, told without a look at it.
    pub(crate) fn bare(&self, index: usize) -> bool {
        self.bare.get(index).copied().unwrap_or_default()
    }

    /// The form of `key`.
    pub(crate) fn node(&self, key: NodeKey) -> Option<&Node> {
        self.down_to(key).last()
    }

    /// Where `node` stands among the copies of its repeat, where it is a closed one
    /// ([`Repeats::closed`]).
    pub(crate) fn closed(&self, node: &Node) -> Option<Place> {
        let key = (node.form, node.placement);
        self.repeats.closed.get(&key).copied()
    }

    /// The repeat that has a row of its own with the copy `key` in Imposition, and the place of the copy.
    pub(crate) fn copy(&self, key: NodeKey) -> Option<(&Repeat, usize)> {
        let (at, place) = self.copies.get(&key)?;
        Some((self.repeats.repeats.get(*at)?, *place))
    }

    /// The repeats in a copy of another, by the indexes of both; at the top those in none.
    pub(crate) fn repeats_in(&self, copy: Option<(usize, usize)>) -> Vec<(usize, &Repeat)> {
        let all = self.repeats.repeats.iter().enumerate();
        match copy {
            None => all.filter(|(_, repeat)| repeat.inside.is_none()).collect(),
            Some(copy) => (self.under.get(&copy).into_iter().flatten())
                .filter_map(|at| Some((*at, self.repeats.repeats.get(*at)?)))
                .collect(),
        }
    }

    /// What `picked` is in `view`: what the rows, the facts, the box on
    /// the page and "Show on Page" go by. In Structure a form inside a closed copy is the outermost such
    /// copy, in Imposition only a repeat and a copy with a row are anything.
    pub(crate) fn seen(&self, view: ObjectsView, picked: Picked) -> Option<Seen<'_>> {
        match (view, picked.repeat) {
            (ObjectsView::Structure, true) => None,
            (ObjectsView::Structure, false) => {
                let closed = self.down_to(picked.key).find(|n| self.closed(n).is_some());
                closed.or_else(|| self.node(picked.key)).map(Seen::Node)
            }
            (ObjectsView::Imposition, true) => {
                let (repeat, place) = self.copy(picked.key)?;
                (place == 0).then_some(Seen::Repeat(repeat))
            }
            (ObjectsView::Imposition, false) => {
                self.copy(picked.key)?;
                self.node(picked.key).map(Seen::Node)
            }
        }
    }
}

/// The two views of the forms of a page in Objects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ObjectsView {
    /// The layers with the forms placed on them, as the file nests them.
    #[default]
    Structure,
    /// The repeats with their copies.
    Imposition,
}

impl ObjectsView {
    pub(crate) const ALL: [ObjectsView; 2] = [ObjectsView::Structure, ObjectsView::Imposition];

    /// The view named `name`; an unknown name is Structure.
    pub(crate) fn of(name: &str) -> ObjectsView {
        let mut all = ObjectsView::ALL.into_iter();
        all.find(|view| view.name() == name).unwrap_or_default()
    }

    /// Its name in the settings and the stored form.
    pub(crate) fn name(self) -> &'static str {
        match self {
            ObjectsView::Structure => "structure",
            ObjectsView::Imposition => "imposition",
        }
    }
}

/// A row of Objects as its commands name it: a form, or a repeat by its first copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Picked {
    pub(crate) key: NodeKey,
    pub(crate) repeat: bool,
}

/// What is chosen, or under the pointer, in the view shown.
#[derive(Clone, Copy)]
pub(crate) enum Seen<'a> {
    Node(&'a Node),
    Repeat(&'a Repeat),
}

impl Seen<'_> {
    /// The corners of its box on the page, around; a repeat's the box around its copies.
    fn corners(self) -> [[f64; 2]; 4] {
        match self {
            Seen::Node(node) => node.corners,
            Seen::Repeat(repeat) => {
                let [l, b, r, t] = (repeat.sets.first()).map_or([0.0; 4], |set| set.around);
                [[l, b], [r, b], [r, t], [l, t]]
            }
        }
    }
}

/// A page's forms kept, or why there are none.
pub(crate) type Kept = Arc<Result<PageForms, Error>>;

/// A node's identity: its outer form and the index of its placement.
pub(crate) type NodeKey = ([u32; 2], usize);

/// What one window's tree shows beside the layout: kept for one document and page.
#[derive(Default)]
pub(crate) struct TreeState {
    /// The document and page the state belongs to.
    key: Option<(DocumentId, usize)>,
    /// The row under the pointer, and the one chosen, as they were given: what they are in the view shown
    /// tells [`PageForms::seen`].
    pub(crate) hovered: Option<Picked>,
    pub(crate) selected: Option<Picked>,
    /// The nodes whose fold differs from their start.
    pub(crate) toggled: HashSet<NodeKey>,
    /// The repeats unfolded in Imposition, by their first copies.
    pub(crate) unfolded: HashSet<NodeKey>,
    /// The page turned from, until the list has gone over to this one.
    past: Option<Past>,
}

/// The page shown before a turn: its forms' rows hold their places, as late ones, until those of the new
/// page are read ([`waits`]), for the layers stand between them and must not move under the hand.
///
struct Past {
    page: usize,
    toggled: HashSet<NodeKey>,
    /// When the turn was seen.
    turned: Instant,
    /// Whether the list was made with the places held since: it is to be made anew at their end.
    shown: AtomicBool,
    /// Whether the list's place was left empty for the extension that holds it: to be made anew too.
    empty: AtomicBool,
}

/// How long the rows of the former page hold their places at most.
const HELD: Duration = Duration::from_millis(200);

/// How long after a page turn the list stands by what it had, `since` the turn: to its end while the new
/// page's is not `read`; none once it is, or once the time is over.
pub(crate) fn waits(since: Duration, read: bool) -> Option<Duration> {
    (!read && since < HELD).then_some(HELD)
}

/// What stands in the place of the list of Structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListPlace {
    /// View's own list.
    Own,
    /// That of the extension in the place.
    Given,
    /// Nothing: theirs may still come.
    Empty,
}

/// What stands there, `turned` the time since the last page turn, if any, and `given` whether the answer of
/// the extension that holds the place has a list; none where nobody was asked.
pub(crate) fn list_place(turned: Option<Duration>, given: Option<bool>) -> ListPlace {
    match given {
        None => ListPlace::Own,
        Some(true) => ListPlace::Given,
        Some(false) => match turned.and_then(|turned| waits(turned, false)) {
            Some(_) => ListPlace::Empty,
            None => ListPlace::Own,
        },
    }
}

impl TreeState {
    /// The state for the document and page `shown`, `read` whether the forms of the page it was for are.
    /// A turn before the list has gone over keeps the page whose rows it stands by, and waits anew.
    fn turn(&mut self, shown: Option<(DocumentId, usize)>, read: bool) {
        let was = std::mem::take(self);
        self.key = shown;
        let Some((document, page)) = was.key else {
            return;
        };
        if shown.is_none_or(|(now, _)| now != document) {
            return;
        }
        let held = (was.past).filter(|past| waits(past.turned.elapsed(), read).is_some());
        let (page, toggled) = held.map_or((page, was.toggled), |past| (past.page, past.toggled));
        self.past = Some(Past {
            page,
            toggled,
            turned: Instant::now(),
            shown: AtomicBool::new(false),
            empty: AtomicBool::new(false),
        });
    }
}

/// Whether `node`, which has children, shows folded: its start,
/// switched where it is `toggled`.
pub(crate) fn folded(toggled: Option<&HashSet<NodeKey>>, node: &Node) -> bool {
    let switched = toggled.is_some_and(|of| of.contains(&(node.form, node.placement)));
    starts_folded(node) != switched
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
    memberships: Memberships,
}

/// Whether content under each membership dictionary is shown, by the dictionary's object.
pub(crate) type MembersShown = BTreeMap<[u32; 2], bool>;

/// The windows' readings of what the engine shows of a file's membership dictionaries
/// ([`ifpdf_view_document::FileInfo::memberships`]) with layers switched: the picture is drawn by
/// the same answer, and View reads no rule of a dictionary itself.
/// An answer is for one document and one choice.
#[derive(Default)]
struct Memberships {
    generation: u64,
    /// Each window's reading in flight, with its generation.
    reading: HashMap<WindowId, (MembersKey, u64)>,
    /// A window's reading stopped by `view.draw.stop` ([`Session::hold_memberships`]): not started
    /// again until the window's key is another.
    stopped: HashMap<WindowId, MembersKey>,
    /// Each window's last answer.
    answers: HashMap<WindowId, (MembersKey, MembersShown)>,
}

/// What a window's membership dictionaries are read for: its document and its layers.
type MembersKey = (DocumentId, LayerChoice);

/// Whether `kept` is the key `now`.
fn same_members(kept: &MembersKey, now: Option<(DocumentId, &LayerChoice)>) -> bool {
    now == Some((kept.0, &kept.1))
}

/// What Objects shows for a PDF window's page.
pub(crate) enum ObjectsShown<'a> {
    /// The file information or the reading runs.
    Reading,
    /// The reading was stopped.
    Stopped,
    /// The file information failed, or the page could not be read: the reason.
    Failed(Error),
    /// The page's forms.
    Read(&'a PageForms),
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
    /// whose document stands still ([`crate::View::stands_still`]), or another drawer.
    pub(super) fn objects_key(&self, window: WindowId) -> Option<(DocumentId, usize)> {
        if self.open_drawer(window) != Some(crate::panels::OBJECTS) {
            return None;
        }
        let view = self.views.get(&window)?;
        if view.asks_nothing() {
            return None;
        }
        Some((view.document?, view.page))
    }





    pub(crate) fn schedule_objects(&mut self, jobs: &Jobs) -> bool {
        let mut over = false;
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
            if self.hidden(window) {
                continue;
            }
            if key.is_some() {
                self.objects.state.entry(window).or_default();
            }
            self.turn_objects(window, shown);
            over |= self.end_held(window);
            let objects = &mut self.objects;
            if objects
                .stopped
                .get(&window)
                .is_some_and(|k| key != Some(*k))
            {
                objects.stopped.remove(&window);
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
                    (open.layouts).insert(page, Arc::new(Ok(PageForms::default())));
                }
                continue;
            };
            let generation = self.objects.generation + 1;
            self.objects.generation = generation;
            let handle = jobs.spawn(Job::new(move |stop| {
                let cancel = Cancel::new();
                let flag = cancel.clone();
                stop.on_stop(move || flag.cancel());
                let data = info.report.as_ref().ok().map(|report| &report.data);
                let forms = (data.and_then(|data| data.forms.as_deref())).unwrap_or_default();
                let listed = data.map_or(&[][..], |data| data.layers.as_slice());
                let number = u32::try_from(page).unwrap_or(u32::MAX);
                match read_layout(&engine, forms, number, &cancel) {
                    Ok(layout) => {
                        let groups = by_layer(&layout, listed);
                        let pages = data.map_or(&[][..], |data| data.pages.as_slice());
                        let holds = |[first, last]: &[u32; 2]| (*first..=*last).contains(&number);
                        let own = pages.iter().find(|page| page.numbers.iter().any(holds));
                        let trim = own.and_then(|page| Some(page.boxes.as_ref()?.trim));
                        let repeats = repeats(Some(&engine), &layout, trim, &cancel);
                        let repeats = repeats.map_err(|_| JobError::Stopped)?;
                        Ok(Box::new(PageForms::new(layout, groups, repeats)))
                    }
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
        over
    }

    /// Whether the forms of a page have been read, or will not be: stopped, failed or refused.
    fn objects_ended(&self, window: WindowId, (document, page): (DocumentId, usize)) -> bool {
        let open = self.documents.get(&document);
        open.is_some_and(|open| open.layouts.contains_key(&page))
            || self.objects.stopped.get(&window) == Some(&(document, page))
            || matches!(self.info.get(&document).and_then(ready), Some(Err(_)))
    }

    /// Takes a window's tree state, where it has one, over to the document and page `shown`.
    fn turn_objects(&mut self, window: WindowId, shown: Option<(DocumentId, usize)>) {
        let held = self.objects.state.get(&window);
        let Some(was) = held.map(|state| state.key).filter(|key| *key != shown) else {
            return;
        };
        let read = was.is_some_and(|was| self.objects_ended(window, was));
        if let Some(state) = self.objects.state.get_mut(&window) {
            state.turn(shown, read);
        }
    }

    /// The former page's forms, with its folds, while their rows hold their places in the list of Objects.
    pub(crate) fn objects_held(&self, window: WindowId) -> Option<(&PageForms, &HashSet<NodeKey>)> {
        let state = self.objects_state_ref(window)?;
        let (past, key) = (state.past.as_ref()?, state.key?);
        waits(past.turned.elapsed(), self.objects_ended(window, key))?;
        let open = self.documents.get(&key.0)?;
        let forms = open.layouts.get(&past.page)?.as_ref().as_ref().ok()?;
        past.shown.store(true, Ordering::Relaxed);
        Some((forms, &past.toggled))
    }

    /// Whether the list of a window was made with places held that are held no longer.
    fn end_held(&mut self, window: WindowId) -> bool {
        let state = self.objects.state.get(&window);
        let Some((past, key)) = state.and_then(|state| state.past.as_ref().zip(state.key)) else {
            return false;
        };
        let over = |made: &AtomicBool, read| {
            waits(past.turned.elapsed(), read).is_none() && made.swap(false, Ordering::Relaxed)
        };
        over(&past.shown, self.objects_ended(window, key)) | over(&past.empty, false)
    }

    /// What stands in the place of the list of Structure as it is made now ([`list_place`]).
    pub(crate) fn objects_place(&self, window: WindowId, given: Option<bool>) -> ListPlace {
        let past = (self.objects_state_ref(window)).and_then(|state| state.past.as_ref());
        let place = list_place(past.map(|past| past.turned.elapsed()), given);
        if let Some(past) = past {
            (past.empty).store(place == ListPlace::Empty, Ordering::Relaxed);
        }
        place
    }

    /// The turn just made is never over by the time, for a test that looks at the places held.
    #[cfg(test)]
    pub(crate) fn hold_objects(&mut self, window: WindowId) {
        let past = self
            .objects_state(window)
            .and_then(|state| state.past.as_mut());
        past.expect("a turn").turned = Instant::now() + Duration::from_secs(3600);
    }

    /// Whether the forms of the page `window` shows are being read, for a test.
    #[cfg(test)]
    pub(crate) fn objects_reads(&self, window: WindowId) -> bool {
        self.stops(window, Kind::Objects)
            .iter()
            .any(|stop| !stop.is_stopped())
    }

    /// When a list made with the former page's places is to be made anew at the latest, also past
    /// already: a poll then tells it ([`Session::schedule_objects`]).
    pub(crate) fn objects_wake(&self) -> Option<Instant> {
        let of = |window: &WindowId| {
            self.objects_key(*window)?;
            let past = self.objects.state.get(window)?.past.as_ref()?;
            let waits = [&past.shown, &past.empty].map(|made| made.load(Ordering::Relaxed));
            waits.contains(&true).then(|| past.turned + HELD)
        };
        let shown = (self.windows.iter()).filter(|window| self.is_seen(**window));
        shown.filter_map(of).min()
    }

    /// No form is chosen in a window any more: a layer is, or nothing.
    pub(crate) fn unselect_object(&mut self, window: WindowId) {
        if let Some(state) = self.objects_state(window) {
            state.selected = None;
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
        let kept = match result.map(|value| value.downcast::<PageForms>()) {
            Ok(Ok(forms)) => Ok(*forms),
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

    /// The document and the layers whose membership dictionaries a window asks for: while Objects or
    /// Messages, which name the forms hidden, is open on a document whose information has any and
    /// whose layers are switched; as the file prints, the information has the answer.
    fn memberships_key(&self, window: WindowId) -> Option<(DocumentId, &LayerChoice)> {
        let drawer = self.open_drawer(window)?;
        if ![crate::panels::OBJECTS, crate::panels::MESSAGES].contains(&drawer) {
            return None;
        }
        let view = self.views.get(&window)?;
        let (document, choice) = (view.document?, view.layers().choice());
        if view.asks_nothing() || !matches!(choice, LayerChoice::States(_)) {
            return None;
        }
        let info = self.info.get(&document).and_then(ready)?.ok()?;
        (!info.memberships.is_empty()).then_some((document, choice))
    }

    /// At each poll: a reading for another document or other layers is stopped, a stop of the
    /// person's for them forgotten; a window whose key has no answer, no reading in flight and no
    /// stop starts one.
    pub(crate) fn schedule_memberships(&mut self, jobs: &Jobs) {
        for window in self.windows.clone() {
            let key = self.memberships_key(window);
            let held = &self.objects.memberships;
            let reads = (held.reading.get(&window)).map(|(kept, _)| same_members(kept, key));
            let stopped = (held.stopped.get(&window)).map(|kept| same_members(kept, key));
            let answers = held.answers.get(&window);
            let answered = answers.is_some_and(|(kept, _)| same_members(kept, key));
            let due = !answered && reads != Some(true) && stopped != Some(true);
            let due = key.filter(|_| due).map(|(id, choice)| (id, choice.clone()));
            if reads == Some(false) {
                self.objects.memberships.reading.remove(&window);
                self.stop_jobs(window, Some(Kind::Memberships));
            }
            if stopped == Some(false) && !self.hidden(window) {
                self.objects.memberships.stopped.remove(&window);
            }
            let Some(key) = due else {
                continue;
            };
            let engine = (self.documents.get(&key.0)).and_then(|open| open.document.engine());
            let (Some(engine), Some(Ok(info))) =
                (engine.cloned(), self.info.get(&key.0).and_then(ready))
            else {
                continue;
            };
            let choice = key.1.clone();
            let handle = jobs.spawn(Job::new(move |stop| {
                let cancel = Cancel::new();
                let flag = cancel.clone();
                stop.on_stop(move || flag.cancel());
                let shown = choice.shows(&engine, &info.memberships, &cancel);
                if ifpdf_view_drawing::canceled(&cancel) {
                    return Err(JobError::Stopped);
                }
                Ok(Box::new(shown))
            }));
            let log = self.job_spawned(Some(window), "memberships", Vec::new());
            let held = &mut self.objects.memberships;
            held.generation += 1;
            let generation = held.generation;
            held.reading.insert(window, (key, generation));
            self.running.push(Running {
                window,
                kind: Kind::Memberships,
                generation,
                trial: 0,
                handle,
                log,
            });
        }
    }

    /// The end of a reading of membership dictionaries: its answer is kept, one with nothing in it
    /// for a failure, which would only fail again. A stop leaves the key unread: the person's is
    /// noted where it is made ([`Session::hold_memberships`]), and after any other a poll reads
    /// again. The end of a reading no longer in flight is dropped.
    pub(crate) fn apply_memberships(
        &mut self,
        window: WindowId,
        generation: u64,
        result: crate::jobs::JobResult,
    ) -> bool {
        let held = &mut self.objects.memberships;
        let current = held.reading.get(&window).map(|(_, current)| *current);
        if current != Some(generation) {
            return false;
        }
        let Some((key, _)) = held.reading.remove(&window) else {
            return false;
        };
        let shown = match result.map(|value| value.downcast::<MembersShown>()) {
            Err(JobError::Stopped) => return false,
            Ok(Ok(shown)) => *shown,
            Ok(Err(_)) | Err(_) => MembersShown::new(),
        };
        held.answers.insert(window, (key, shown));
        true
    }

    /// The tab of `window` is hidden: its readings stop, to be asked again when it is shown.
    pub(super) fn leave_objects(&mut self, window: WindowId) {
        self.objects.reading.remove(&window);
        self.objects.memberships.reading.remove(&window);
        self.stop_jobs(window, Some(Kind::Objects));
        self.stop_jobs(window, Some(Kind::Memberships));
    }

    /// `view.draw.stop` ends a window's reading of membership dictionaries until its document or
    /// its layers are others.
    pub(super) fn hold_memberships(&mut self, window: WindowId) {
        let held = &mut self.objects.memberships;
        if let Some((key, _)) = held.reading.get(&window) {
            held.stopped.insert(window, key.clone());
        }
    }

    /// What the engine shows of the membership dictionaries of `document` with the layers `choice`,
    /// where a window has the answer.
    pub(crate) fn members_shown(
        &self,
        window: WindowId,
        document: DocumentId,
        choice: &LayerChoice,
    ) -> Option<&MembersShown> {
        let (key, shown) = self.objects.memberships.answers.get(&window)?;
        same_members(key, Some((document, choice))).then_some(shown)
    }

    /// What Objects shows for a PDF window; none for an empty one.
    pub(crate) fn objects_shown(&self, window: WindowId) -> Option<ObjectsShown<'_>> {
        let view = self.views.get(&window)?;
        let document = view.document?;
        let open = self.documents.get(&document)?;
        if let Some(kept) = open.layouts.get(&view.page) {
            return Some(match kept.as_ref() {
                Ok(forms) => ObjectsShown::Read(forms),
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
        self.objects.state.entry(window).or_default();
        self.turn_objects(window, shown);
        self.objects.state.get_mut(&window)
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
        let (Some(forms), Some(state)) =
            (self.objects_forms(window), self.objects_state_ref(window))
        else {
            return;
        };
        let seen = |picked: Option<Picked>| forms.seen(self.objects_view(window), picked?);
        let Some(seen) = seen(state.hovered).or_else(|| seen(state.selected)) else {
            return;
        };
        let Some(page) = self.views.get(&window).map(|v| v.page) else {
            return;
        };
        let mut ring: Vec<Point> = (seen.corners().iter())
            .map(|&[x, y]| Point { x, y })
            .collect();
        ring.extend(ring.first().copied());
        out.marks.extend(line_marks(&[ring], 4, page));
    }

    /// The page's forms a PDF window shows, once read.
    fn objects_forms(&self, window: WindowId) -> Option<&PageForms> {
        match self.objects_shown(window)? {
            ObjectsShown::Read(forms) => Some(forms),
            _ => None,
        }
    }

    /// The page's tree a PDF window shows, once read.
    #[cfg(test)]
    pub(crate) fn objects_layout(&self, window: WindowId) -> Option<&Layout> {
        self.objects_forms(window).map(|forms| &forms.layout)
    }

    /// The view of Objects a window is in.
    pub(crate) fn objects_view(&self, window: WindowId) -> ObjectsView {
        let arrangement = self.arrangement(window);
        arrangement.map_or_else(ObjectsView::default, |a| ObjectsView::of(&a.objects_view))
    }

    /// The node of `key` in the tree the window shows; refused for the command `id` where the
    /// tree has no such node, or is not read.
    fn objects_node(&self, window: WindowId, id: &str, key: NodeKey) -> Result<&Node, Error> {
        (self.objects_forms(window))
            .and_then(|forms| forms.node(key))
            .ok_or_else(|| not_there(id, key))
    }

    /// Refused for the command `id` where the page has no such form, or no repeat of that first copy.
    fn objects_there(&self, window: WindowId, id: &str, picked: Picked) -> Result<(), Error> {
        self.objects_node(window, id, picked.key)?;
        let forms = self.objects_forms(window).filter(|_| picked.repeat);
        match forms.map(|forms| forms.seen(ObjectsView::Imposition, picked)) {
            Some(None) => Err(not_there(id, picked.key)),
            _ => Ok(()),
        }
    }

    /// `objects.highlight`: the node under the pointer, or none.
    fn objects_highlight(&mut self, window: WindowId, of: Option<Picked>) -> Result<(), Error> {
        if let Some(picked) = of {
            self.objects_there(window, OBJECTS_HIGHLIGHT, picked)?;
        }
        if let Some(state) = self.objects_state(window) {
            state.hovered = of;
        }
        Ok(())
    }

    /// `objects.select`: the node whose properties show, or none.
    fn objects_select(&mut self, window: WindowId, of: Option<Picked>) -> Result<(), Error> {
        if let Some(picked) = of {
            self.objects_there(window, OBJECTS_SELECT, picked)?;
        }
        if let Some(state) = self.objects_state(window) {
            state.selected = of;
        }
        // One choice in a window: a layer's goes.
        self.with_view(window, |view| view.layers.chosen = None);
        Ok(())
    }

    /// `objects.fold`: folds or unfolds a node with children; with no `folded`, switches it.
    fn objects_fold(
        &mut self,
        window: WindowId,
        Picked { key, repeat }: Picked,
        folded: Option<bool>,
    ) -> Result<(), Error> {
        if repeat {
            self.objects_there(window, OBJECTS_FOLD, Picked { key, repeat })?;
            if let Some(state) = self.objects_state(window) {
                let open = folded.map_or(!state.unfolded.contains(&key), |folded| !folded);
                if open {
                    state.unfolded.insert(key);
                } else {
                    state.unfolded.remove(&key);
                }
            }
            return Ok(());
        }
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

    /// `objects.show`: zooms so the selected node's box fills the area; its page
    /// bounds go through the view's page-to-area mapping first, as a message's object does. With
    /// none selected, nothing.
    fn objects_show(&mut self, window: WindowId) -> Result<(), Error> {
        let Some(picked) = self.objects_state_ref(window).and_then(|s| s.selected) else {
            return Ok(());
        };
        let forms =
            (self.objects_forms(window)).ok_or_else(|| not_there(OBJECTS_SHOW, picked.key))?;
        let [left, bottom, right, top] = match forms.seen(self.objects_view(window), picked) {
            Some(Seen::Node(node)) => node.bounds(),
            Some(Seen::Repeat(repeat)) => match repeat.sets.first() {
                Some(set) => set.around,
                None => return Ok(()),
            },
            None => return Ok(()),
        };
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

    /// `objects.view`: the drawer in `view`, opened where it is closed.
    pub(crate) fn objects_go(&mut self, window: WindowId, view: ObjectsView) -> Result<(), Error> {
        let Some(frame) = self.frame_mut(window) else {
            return Ok(());
        };
        if ObjectsView::of(&frame.arrangement.objects_view) != view {
            // Of the window; a new one starts with it, whatever its arrangement.
            frame.arrangement.objects_view = view.name().to_string();
            self.start.objects_view = view.name().to_string();
            self.changed = true;
        }
        self.arrange(window, |layout, _| {
            layout.drawer = Some(crate::panels::OBJECTS.to_string());
            Ok(())
        })
    }

    /// Forgets a window's readings and its tree state.
    pub(crate) fn forget_objects(&mut self, window: WindowId) {
        let objects = &mut self.objects;
        objects.reading.remove(&window);
        objects.stopped.remove(&window);
        objects.state.remove(&window);
        objects.memberships.reading.remove(&window);
        objects.memberships.stopped.remove(&window);
        objects.memberships.answers.remove(&window);
    }

    /// The Objects readings started so far, for the tests.
    #[cfg(test)]
    pub(crate) fn objects_generation(&self) -> u64 {
        self.objects.generation
    }

    /// The readings of membership dictionaries started so far, for the tests.
    #[cfg(test)]
    pub(crate) fn memberships_generation(&self) -> u64 {
        self.objects.memberships.generation
    }
}

/// The refusal of the command `id` for a form, or a repeat, that is not there.
fn not_there(id: &str, ([n, g], i): NodeKey) -> Error {
    Error::new("command.settings")
        .arg("id", id)
        .arg("key", "form")
        .arg("reason", format!("{n} {g}, {i}"))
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
    /// The repeat whose first copy the form is, in Imposition.
    #[serde(default)]
    repeat: bool,
}

impl NodeSettings {
    /// The node named, none, or refused for the command `id` with one of the two left out.
    fn key(&self, id: &str) -> Result<Option<Picked>, Error> {
        match (self.form, self.placement) {
            (Some(form), Some(placement)) => Ok(Some(Picked {
                key: (form, placement),
                repeat: self.repeat,
            })),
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
    /// The repeat whose first copy the form is, in Imposition.
    #[serde(default)]
    repeat: bool,
    /// Left out: switches it.
    #[serde(default)]
    folded: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ViewSettings {
    view: ObjectsView,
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
        act: |s, w, of| {
            let key = (of.form, of.placement);
            let repeat = of.repeat;
            s.objects_fold(w, Picked { key, repeat }, of.folded)
        },
    })?;
    r.command(OnObjects::<NoSettings> {
        id: OBJECTS_SHOW,
        act: |s, w, _| s.objects_show(w),
    })?;
    r.command(OnObjects::<ViewSettings> {
        id: OBJECTS_VIEW,
        act: |s, w, of| s.objects_go(w, of.view),
    })
}
