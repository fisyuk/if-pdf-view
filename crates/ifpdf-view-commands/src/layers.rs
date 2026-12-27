//! The view's layers and their commands: the shown state
//! of each layer of the file information where it differs from print, the layer shown alone with
//! the changes it replaced, "Show all layers" and the folded nodes of the tree. Per window, reset
//! by every opening, kept across pages, never saved or written. Every command reads (nothing in
//! the document changes), none is offered to the MCP server; on a window with no document each
//! changes nothing and returns `Ok`; before the file information, or with its layers refused,
//! each is refused (`layer.unknown`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ifpdf_view_document::{FileInfo, Layers, Node, info};
use ifpdf_view_drawing::LayerChoice;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::extension::Registrar;
use crate::info::InfoState;
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, Spec};
use crate::session::{RunContext, Session, WindowId};

pub const LAYER_VISIBLE: CommandId = CommandId::new("layer.visible");
pub const LAYER_ALONE: CommandId = CommandId::new("layer.alone");
pub const LAYER_ALL: CommandId = CommandId::new("layer.all");
pub const LAYER_PRINTED: CommandId = CommandId::new("layer.printed");
pub const LAYER_FOLD: CommandId = CommandId::new("layer.fold");

/// The layers of a window's view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewLayers {
    /// An item's shown state where it differs from its print state; while a layer is shown
    /// alone, the alone set's.
    pub(crate) changes: BTreeMap<usize, bool>,
    /// The item shown alone and the changes it replaced.
    pub(crate) alone: Option<(usize, BTreeMap<usize, bool>)>,
    /// "Show all layers": every optional content drawn (`Absent`); `alone` and `changes` stay
    /// beneath it.
    pub(crate) all: bool,
    /// The folded nodes of the tree, by path.
    pub(crate) folded: BTreeSet<Vec<usize>>,
    /// The choice the view's pictures are drawn with, kept by the session.
    pub(crate) choice: LayerChoice,
}

impl ViewLayers {
    /// Whether "Show all layers" is on.
    pub fn all(&self) -> bool {
        self.all
    }

    /// The item shown alone.
    pub fn alone(&self) -> Option<usize> {
        self.alone.as_ref().map(|(item, _)| *item)
    }

    /// Whether the view shows the print state: nothing changed, none alone, not all.
    pub fn printed(&self) -> bool {
        !self.all && self.alone.is_none() && self.changes.is_empty()
    }

    /// Whether the pictures are drawn with other layers than the print's own:
    /// [`ViewLayers::printed`] is false also for a layer alone that changes nothing, and every
    /// layer is drawn too where the engine refused `/OCProperties`, with nothing switched.
    pub fn switched(&self) -> bool {
        match self.choice {
            LayerChoice::States(_) => true,
            LayerChoice::Absent => self.all,
            LayerChoice::Document => false,
        }
    }

    /// This state in another version of the file, by its layers `new` and the `old` ones: what is
    /// switched, alone or shown whole only where both list the same names in the same order, for a
    /// change goes by a layer's place; the folded nodes; never the choice, whose object ids are the
    /// old file's.
    pub(crate) fn crossed(&self, old: Option<&Layers>, new: Option<&Layers>) -> ViewLayers {
        let names = |of: &Layers| of.items.iter().map(|item| item.name.clone()).collect();
        let same = (old.zip(new)).is_some_and(|(old, new)| {
            let (old, new): (Vec<_>, Vec<_>) = (names(old), names(new));
            old == new
        });
        let folded = self.folded.clone();
        if !same {
            return ViewLayers {
                folded,
                ..ViewLayers::default()
            };
        }
        ViewLayers {
            changes: self.changes.clone(),
            alone: self.alone.clone(),
            all: self.all,
            folded,
            choice: LayerChoice::default(),
        }
    }

    /// Whether the node at `path` is folded.
    pub fn folded(&self, path: &[usize]) -> bool {
        self.folded.contains(path)
    }

    /// The choice the view's pictures are drawn with.
    pub fn choice(&self) -> &LayerChoice {
        &self.choice
    }

    /// Whether `item` is shown: every item while all are; else its change; else its print state.
    pub fn shown(&self, layers: &Layers, item: usize) -> bool {
        if self.all {
            return true;
        }
        self.state(layers, item)
    }

    /// The item's state beneath "Show all layers".
    fn state(&self, layers: &Layers, item: usize) -> bool {
        match self.changes.get(&item) {
            Some(on) => *on,
            None => layers.items.get(item).is_some_and(|layer| layer.print),
        }
    }

    /// The choice of this state: `Absent` while all are shown or the engine refused
    /// `/OCProperties`; else `States` of every change, sorted by id; else `Document`.
    /// `Document` too with no layer information (`None`: before it, its gathering failed or its
    /// report refused) and for a file with no layers.
    pub(crate) fn choose(&self, layers: Option<Result<&Layers, ()>>) -> LayerChoice {
        match layers {
            None => LayerChoice::Document,
            Some(Err(())) => LayerChoice::Absent,
            Some(Ok(layers)) if layers.items.is_empty() => LayerChoice::Document,
            Some(Ok(_)) if self.all => LayerChoice::Absent,
            Some(Ok(_)) if self.changes.is_empty() => LayerChoice::Document,
            Some(Ok(layers)) => {
                let mut states: Vec<([u32; 2], bool)> = self
                    .changes
                    .iter()
                    .filter_map(|(item, on)| layers.items.get(*item).map(|layer| (layer.id, *on)))
                    .collect();
                states.sort_unstable();
                LayerChoice::States(states)
            }
        }
    }

    /// The status line's part, a message id and its arguments: none as printed.
    pub fn status(&self, layers: &Layers) -> Option<(&'static str, Vec<(&'static str, String)>)> {
        if self.all {
            return Some(("status-layers-all", Vec::new()));
        }
        if let Some((item, _)) = &self.alone {
            return Some(("status-layers-alone", vec![("layer", name(layers, *item))]));
        }
        (!self.changes.is_empty()).then(|| {
            (
                "status-layers-changed",
                vec![("changed", self.changes.len().to_string())],
            )
        })
    }

    /// Sets `item`'s state beneath all, keeping only a state that differs from print.
    fn put(&mut self, layers: &Layers, item: usize, on: bool) {
        if layers
            .items
            .get(item)
            .is_some_and(|layer| layer.print == on)
        {
            self.changes.remove(&item);
        } else {
            self.changes.insert(item, on);
        }
    }

    /// Leaves the layer shown alone: the changes it replaced back.
    fn leave_alone(&mut self) {
        if let Some((_, replaced)) = self.alone.take() {
            self.changes = replaced;
        }
    }

    /// Makes the picture on the screen the changes it stands for, for a click on an eye changes
    /// that layer alone: the alone set's stay
    /// as they are; of all layers shown, every one that counts, is not locked and shares no radio
    /// set with another is on, the rest as before "all" and "alone".
    fn settle(&mut self, layers: &Layers) {
        if !self.all {
            self.alone = None;
            return;
        }
        self.leave_alone();
        self.all = false;
        for (item, layer) in layers.items.iter().enumerate() {
            if layer.counts && !layer.locked && mates(layers, item).next().is_none() {
                self.put(layers, item, true);
            }
        }
    }

    /// `layer.visible`: settles all and alone, then sets the state; on, with the radio
    /// rule: every other member of each of its sets off; and with the layers above it in
    /// the tree, but a locked or inert one and one whose set has another member on. A locked
    /// item changed, itself or as a set's member, is refused, as is an inert one.
    fn visible(&mut self, layers: &Layers, item: usize, on: bool) -> Result<(), Error> {
        switchable(layers, item)?;
        self.settle(layers);
        if self.state(layers, item) != on {
            unlocked(layers, item)?;
        }
        if on {
            for member in mates(layers, item) {
                if self.state(layers, member) {
                    unlocked(layers, member)?;
                    self.put(layers, member, false);
                }
            }
        }
        self.put(layers, item, on);
        if on && let Some(path) = path_of(&layers.tree, item) {
            for above in ancestors(&layers.tree, &path) {
                let taken = mates(layers, above).any(|member| self.state(layers, member));
                if !kept(layers, above) && !taken {
                    self.put(layers, above, true);
                }
            }
        }
        Ok(())
    }

    /// `layer.alone`: the layer, its ancestors and descendants in the tree on,
    /// every other switchable layer off, locked and inert ones as they are; no second member
    /// of a set on. The same layer again: the changes before back; not while all are shown,
    /// where it is not seen alone.
    fn show_alone(&mut self, layers: &Layers, item: usize) -> Result<(), Error> {
        switchable(layers, item)?;
        let again = !self.all && self.alone() == Some(item);
        self.all = false;
        self.leave_alone();
        if again {
            return Ok(());
        }
        if !self.state(layers, item) {
            unlocked(layers, item)?;
        }
        for member in mates(layers, item) {
            if self.state(layers, member) {
                unlocked(layers, member)?;
            }
        }
        let mut result: BTreeMap<usize, bool> = (0..layers.items.len())
            .map(|j| (j, kept(layers, j) && self.state(layers, j)))
            .collect();
        let mut on = vec![item];
        if let Some(path) = path_of(&layers.tree, item) {
            on.extend(ancestors(&layers.tree, &path));
            if let Some(node) = layers.node(&path) {
                descendants(node.children(), &mut on);
            }
        }
        for j in on {
            if kept(layers, j) {
                continue;
            }
            let taken = mates(layers, j).any(|m| result.get(&m).copied().unwrap_or(false));
            if j == item || !taken {
                result.insert(j, true);
            }
        }
        let before = std::mem::take(&mut self.changes);
        for (j, state) in result {
            self.put(layers, j, state);
        }
        self.alone = Some((item, before));
        Ok(())
    }
}

/// The name of an item as a person reads it: its `/Name`, else its id.
pub(crate) fn name(layers: &Layers, item: usize) -> String {
    layers
        .items
        .get(item)
        .and_then(|layer| layer.name.clone())
        .unwrap_or_else(|| layers.id_text(item))
}

/// Whether the layers a window shows, `shown`, hide a form placed under the optional content `oc`,
/// whose layers are indexes into `listed`: one hidden
/// entry hides it. An entry with no layer switched from print is as it prints; a switched group is
/// the other way round. Nothing is claimed where the answer is not known: an entry the engine
/// could not read, and a membership dictionary with a layer switched, whose `printed` does not
/// turn over with it.
pub(crate) fn hidden(oc: &[info::FormOc], listed: &[info::LayerData], shown: &LayerChoice) -> bool {
    let states = match shown {
        LayerChoice::Absent => return false,
        LayerChoice::Document => &[][..],
        LayerChoice::States(states) => states.as_slice(),
    };
    let switched = |layer: &usize| {
        let layer = listed.get(*layer);
        layer.is_some_and(|layer| states.binary_search_by_key(&layer.id, |s| s.0).is_ok())
    };
    oc.iter().any(|entry| {
        let Some(printed) = entry.printed else {
            return false;
        };
        match (entry.layers.iter().any(switched), entry.membership) {
            (false, _) => !printed,
            (true, false) => printed,
            (true, true) => false,
        }
    })
}

/// Refuses an inert item (`layer.inert`): its state changes nothing.
fn switchable(layers: &Layers, item: usize) -> Result<(), Error> {
    match layers.items.get(item) {
        Some(layer) if layer.counts => Ok(()),
        _ => Err(Error::new("layer.inert").arg("layer", name(layers, item))),
    }
}

/// Refuses a locked item (`layer.locked`, naming it).
fn unlocked(layers: &Layers, item: usize) -> Result<(), Error> {
    match layers.items.get(item) {
        Some(layer) if layer.locked => {
            Err(Error::new("layer.locked").arg("layer", name(layers, item)))
        }
        _ => Ok(()),
    }
}

/// Whether no switch of another layer changes `item`: a locked or an inert one.
fn kept(layers: &Layers, item: usize) -> bool {
    (layers.items.get(item)).is_some_and(|layer| layer.locked || !layer.counts)
}

/// The other members of every set of `item`.
fn mates(layers: &Layers, item: usize) -> impl Iterator<Item = usize> + '_ {
    layers
        .sets_of(item)
        .flat_map(|set| set.iter().copied())
        .filter(move |member| *member != item)
}

/// The tree path of `item`'s first node.
fn path_of(nodes: &[Node], item: usize) -> Option<Vec<usize>> {
    for (index, node) in nodes.iter().enumerate() {
        if matches!(node, Node::Layer { item: at, .. } if *at == item) {
            return Some(vec![index]);
        }
        if let Some(mut rest) = path_of(node.children(), item) {
            rest.insert(0, index);
            return Some(rest);
        }
    }
    None
}

/// The layers above the node at `path`, nearest first.
fn ancestors(tree: &[Node], path: &[usize]) -> Vec<usize> {
    let mut above = Vec::new();
    let mut nodes = tree;
    for index in path.iter().take(path.len().saturating_sub(1)) {
        let Some(node) = nodes.get(*index) else {
            break;
        };
        if let Node::Layer { item, .. } = node {
            above.push(*item);
        }
        nodes = node.children();
    }
    above.reverse();
    above
}

/// The layers under `nodes`, in tree order.
fn descendants(nodes: &[Node], out: &mut Vec<usize>) {
    for node in nodes {
        if let Node::Layer { item, .. } = node {
            out.push(*item);
        }
        descendants(node.children(), out);
    }
}

/// The tree path of a node as `layer.fold` takes it: "0/2".
pub fn path_text(path: &[usize]) -> String {
    path.iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join("/")
}

/// The path of a `layer.fold` setting.
fn parse_path(text: &str) -> Option<Vec<usize>> {
    text.split('/').map(|part| part.parse().ok()).collect()
}

impl Session {
    /// The file's layers for a window's document: `None` with no layer information, before it,
    /// with its gathering failed or its report refused (the document drawn as printed); `Err`
    /// with the engine's refusal of `/OCProperties` (`layer_config.refused`).
    pub fn layers_of(&self, window: WindowId) -> Option<Result<&Layers, ()>> {
        let id = self.view(window)?.document?;
        match self.file_info(id)? {
            InfoState::Ready(info) if info.report.is_ok() => Some(info.layers().map_err(|_| ())),
            InfoState::Reading | InfoState::Ready(_) | InfoState::Failed(_) => None,
        }
    }

    /// How many of the file's layers that count are off in a window.
    pub(crate) fn layers_off(&self, window: WindowId) -> usize {
        let (Some(view), Some(Ok(layers))) = (self.view(window), self.layers_of(window)) else {
            return 0;
        };
        let items = layers.items.iter().enumerate();
        items
            .filter(|(item, layer)| layer.counts && !view.layers.shown(layers, *item))
            .count()
    }

    /// The file information of a window's document, when gathered.
    fn ready_info(&self, window: WindowId) -> Option<Arc<FileInfo>> {
        let id = self.view(window)?.document?;
        match self.file_info(id)? {
            InfoState::Ready(info) => Some(Arc::clone(info)),
            _ => None,
        }
    }

    /// The status line's layers part of a window.
    pub fn layers_status(
        &self,
        window: WindowId,
    ) -> Option<(&'static str, Vec<(&'static str, String)>)> {
        let layers = self.layers_of(window)?.ok()?;
        self.view(window)?.layers().status(layers)
    }

    /// Makes the window's choice the one of its layer state and information; a changed choice
    /// draws the view again.
    pub(crate) fn relayer(&mut self, window: WindowId) {
        let Some(view) = self.view(window) else {
            return;
        };
        let choice = view.layers.choose(self.layers_of(window));
        if view.layers.choice == choice {
            return;
        }
        self.draw_anew(window, |view| view.layers.choice = choice);
    }
}

/// A layer command's settings: the layer by its id, "12 0".
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LayerSettings {
    layer: String,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VisibleSettings {
    layer: String,
    on: bool,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AllSettings {
    /// Left out: switches it.
    #[serde(default)]
    on: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoLayerSettings {}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FoldSettings {
    /// The node's tree path, "0/2".
    node: String,
    /// Left out: switches it.
    #[serde(default)]
    folded: Option<bool>,
}

/// What a layer command does to the layer state of the window it runs in.
type Act<S> = fn(&Layers, &mut ViewLayers, S) -> Result<(), Error>;

/// A layer command on the window it runs in.
struct OnLayers<S> {
    spec: Spec,
    act: Act<S>,
    /// The setting a refusal before the information names.
    named: fn(&S) -> String,
    check: Option<fn(&ViewLayers) -> bool>,
}

impl<S> Command for OnLayers<S>
where
    S: Serialize + serde::de::DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
{
    type Settings = S;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<NoOutput, Error> {
        let Some(window) = cx.window() else {
            return Ok(NoOutput {});
        };
        let session = cx.session();
        let Some(view) = session.view(window).filter(|view| view.document.is_some()) else {
            return Ok(NoOutput {});
        };
        let mut state = view.layers.clone();
        let unknown = || Error::new("layer.unknown").arg("layer", (self.named)(&settings));
        let info = session.ready_info(window).ok_or_else(unknown)?;
        let layers = info.layers().map_err(|_| unknown())?;
        (self.act)(layers, &mut state, settings)?;
        session.with_view(window, |view| view.layers = state);
        session.relayer(window);
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        let check = self.check?;
        Some(check(&session.view(window)?.layers))
    }
}

/// The item of a `layer` setting (`layer.unknown` else).
fn item(layers: &Layers, layer: &str) -> Result<usize, Error> {
    layers
        .find(layer)
        .ok_or_else(|| Error::new("layer.unknown").arg("layer", layer))
}

/// Registers the five layer commands.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(OnLayers::<VisibleSettings> {
        spec: Spec::new(LAYER_VISIBLE),
        act: |layers, state, s| {
            let item = item(layers, &s.layer)?;
            state.visible(layers, item, s.on)
        },
        named: |s| s.layer.clone(),
        check: None,
    })?;
    r.command(OnLayers::<LayerSettings> {
        spec: Spec::new(LAYER_ALONE),
        act: |layers, state, s| {
            let item = item(layers, &s.layer)?;
            state.show_alone(layers, item)
        },
        named: |s| s.layer.clone(),
        check: None,
    })?;
    r.command(OnLayers::<NoLayerSettings> {
        spec: Spec::new(LAYER_PRINTED).menu(MenuPlace::new(MenuId::View, 5, 1)),
        act: |_, state, _| {
            state.all = false;
            state.alone = None;
            state.changes.clear();
            Ok(())
        },
        named: |_| String::new(),
        check: None,
    })?;
    r.command(OnLayers::<AllSettings> {
        spec: Spec::new(LAYER_ALL).menu(MenuPlace::new(MenuId::View, 5, 2)),
        act: |_, state, s| {
            state.all = s.on.unwrap_or(!state.all);
            Ok(())
        },
        named: |_| String::new(),
        check: Some(ViewLayers::all),
    })?;
    r.command(OnLayers::<FoldSettings> {
        spec: Spec::new(LAYER_FOLD),
        act: |layers, state, s| {
            let path = parse_path(&s.node)
                .filter(|path| layers.node(path).is_some())
                .ok_or_else(|| Error::new("layer.unknown").arg("layer", s.node.clone()))?;
            let folded = s.folded.unwrap_or(!state.folded.contains(&path));
            if folded {
                state.folded.insert(path);
            } else {
                state.folded.remove(&path);
            }
            Ok(())
        },
        named: |s| s.node.clone(),
        check: None,
    })
}
