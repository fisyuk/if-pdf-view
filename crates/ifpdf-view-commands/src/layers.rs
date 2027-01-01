//! The view's layers and their commands: the shown state
//! of each layer of the file information where it differs from print, the layer shown alone with
//! the changes it replaced, "Show all layers", the folded nodes of the tree and the configuration
//! of layers all of it is over. Per window, reset
//! by every opening, kept across pages, never saved or written. Every command reads (nothing in
//! the document changes), none is offered to the MCP server; on a window with no document each
//! changes nothing and returns `Ok`; before the file information, or with its layers refused,
//! each is refused (`layer.unknown`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ifpdf_view_document::{FileInfo, Layer, Layers, Node, info};
use ifpdf_view_drawing::LayerChoice;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::extension::Registrar;
use crate::info::InfoState;
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, Spec};
use crate::session::objects::MembersShown;
use crate::session::{RunContext, Session, WindowId};

pub const LAYER_VISIBLE: CommandId = CommandId::new("layer.visible");
pub const LAYER_ALONE: CommandId = CommandId::new("layer.alone");
pub const LAYER_ALL: CommandId = CommandId::new("layer.all");
pub const LAYER_PRINTED: CommandId = CommandId::new("layer.printed");
pub const LAYER_CONFIGURATION: CommandId = CommandId::new("layer.configuration");
pub const LAYER_FOLD: CommandId = CommandId::new("layer.fold");
pub const LAYER_SELECT: CommandId = CommandId::new("layer.select");

/// The two last rows of the tree of Objects as `layer.fold` names them: the forms on several layers,
/// and those outside the layers.
pub(crate) const SEVERAL: &str = "several";
pub(crate) const OUTSIDE: &str = "none";

/// The layers of a window's view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewLayers {
    /// The configuration picked, as [`FileInfo::configuration`] counts them: what is shown, "print"
    /// below included, is over it.
    pub(crate) configuration: usize,
    /// An item's shown state where it differs from its print state; while a layer is shown
    /// alone, the alone set's.
    pub(crate) changes: BTreeMap<usize, bool>,
    /// The item shown alone and the changes it replaced.
    pub(crate) alone: Option<(usize, BTreeMap<usize, bool>)>,
    /// "Show all layers": every optional content drawn (`Absent`); `alone` and `changes` stay
    /// beneath it.
    pub(crate) all: bool,
    /// The nodes of the tree whose fold differs from its start ([`ViewLayers::folded`]), by path.
    pub(crate) folded: BTreeSet<Vec<usize>>,
    /// Whether the forms on several layers and those outside the layers are folded.
    pub(crate) last_folded: [bool; 2],
    /// The item whose row is chosen in Objects: the one choice there with a form's
    /// ([`Session::objects_state_ref`]), and the document's, so a page turn leaves it.
    pub(crate) chosen: Option<usize>,
    /// The choice the view's pictures are drawn with, kept by the session.
    pub(crate) choice: LayerChoice,
}

/// A part of the status line: a message id and its arguments.
pub type StatusPart = (&'static str, Vec<(&'static str, String)>);

impl ViewLayers {
    /// The configuration picked: 0 the file's default, then the others in its order. The place a
    /// person sees is one more.
    pub fn configuration(&self) -> usize {
        self.configuration
    }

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

    /// Whether the pictures are drawn with other layers than the configuration picked prints:
    /// [`ViewLayers::printed`] is false also for a layer
    /// alone that changes nothing, and every layer is drawn too where the engine refused
    /// `/OCProperties`, with nothing switched.
    pub fn switched(&self) -> bool {
        match self.choice {
            // Over the default only what is switched is given.
            LayerChoice::States(_) => self.configuration == 0 || !self.changes.is_empty(),
            LayerChoice::Absent => self.all,
            LayerChoice::Document => false,
        }
    }

    /// This state in another version of the file, by its information `new` and the `old` one: the
    /// configuration picked only where both list the same ones, by count, names and order; what is
    /// switched, alone or shown whole only over the configuration it was switched in, and where
    /// both list the same layer names in the same order, for a change goes by a layer's place, as the
    /// layer chosen does; the folded nodes, but a tree that is another one for the pick lost is open; never the choice,
    /// whose object ids are the old file's.
    pub(crate) fn crossed(&self, old: Option<&FileInfo>, new: Option<&FileInfo>) -> ViewLayers {
        let was = old.and_then(|info| info.configuration(self.configuration).ok());
        let now = new.and_then(|info| info.layers().ok());
        let same = (was.zip(now)).is_some_and(|(was, now)| {
            let names = |of: &Layers| of.items.iter().map(|item| item.name.clone()).collect();
            let (was, now): (Vec<_>, Vec<_>) = (names(was), names(now));
            was == now
        });
        let kept = self.configuration == 0
            || (old.zip(new)).is_some_and(|(old, new)| configurations(old) == configurations(new));
        let mut folded = self.folded.clone();
        if !kept && was.map(|of| &of.tree) != now.map(|of| &of.tree) {
            folded.clear();
        }
        let configuration = if kept { self.configuration } else { 0 };
        if !(same && kept) {
            return ViewLayers {
                configuration,
                folded,
                last_folded: self.last_folded,
                chosen: self.chosen.filter(|_| same),
                ..ViewLayers::default()
            };
        }
        ViewLayers {
            configuration,
            changes: self.changes.clone(),
            alone: self.alone.clone(),
            all: self.all,
            folded,
            last_folded: self.last_folded,
            chosen: self.chosen,
            choice: LayerChoice::default(),
        }
    }

    /// This state in a version that adds to this one, by its information `new` and the `old` one: as
    /// [`ViewLayers::crossed`], but a layer is found again by its object, which an addition does not
    /// renumber (ISO 32000-2, 7.5.6), wherever it stands in the list now. What is gone falls away; the
    /// one alone hides what is new, as it hides every other.
    pub(crate) fn carried(&self, old: Option<&FileInfo>, new: Option<&FileInfo>) -> ViewLayers {
        let crossed = self.crossed(old, new);
        let was = old.and_then(|info| info.configuration(self.configuration).ok());
        let now = new.and_then(|info| info.configuration(crossed.configuration).ok());
        let (Some(was), Some(now), true) = (was, now, crossed.configuration == self.configuration)
        else {
            return crossed;
        };
        let to = |item: usize| {
            let id = was.items.get(item)?.id;
            now.items.iter().position(|layer| layer.id == id)
        };
        let mut carried = ViewLayers {
            configuration: crossed.configuration,
            folded: crossed.folded,
            last_folded: crossed.last_folded,
            chosen: self.chosen.and_then(to),
            ..ViewLayers::default()
        };
        let beneath = (self.alone.as_ref()).map_or(&self.changes, |(_, replaced)| replaced);
        for (item, on) in beneath {
            if let Some(item) = to(*item) {
                carried.put(now, item, *on);
            }
        }
        if let Some(item) = self.alone().and_then(to) {
            // Refused where the new version locks it: what stood beneath shows then.
            let _ = carried.show_alone(now, item);
        }
        carried.all = self.all;
        carried
    }

    /// Whether `node`, at `path`, is folded: a layer with no sublayers, which may have the forms of a
    /// page under it, starts folded, every other node open.
    pub fn folded(&self, node: &Node, path: &[usize]) -> bool {
        starts_folded(node) != self.folded.contains(path)
    }

    /// The item whose row is chosen in Objects.
    pub fn chosen(&self) -> Option<usize> {
        self.chosen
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

    /// The choice of this state over `layers`, those of the configuration picked: `Absent`
    /// while all are shown or the engine refused `/OCProperties`; else, over the default
    /// configuration, `States` of every change, sorted by id, and `Document` without one; over
    /// another one, `States` of every layer that counts, for the engine reads a layer not given by
    /// `/D`, in a membership dictionary without `/AS`. `Document` too with no layer information (`None`: before it, its gathering failed or its
    /// report refused) and for a file with no layers.
    pub(crate) fn choose(&self, layers: Option<Result<&Layers, ()>>) -> LayerChoice {
        match layers {
            None => LayerChoice::Document,
            Some(Err(())) => LayerChoice::Absent,
            Some(Ok(layers)) if layers.items.is_empty() => LayerChoice::Document,
            Some(Ok(_)) if self.all => LayerChoice::Absent,
            Some(Ok(layers)) => {
                let given = |(item, layer): &(usize, &Layer)| {
                    self.changes.contains_key(item) || (self.configuration > 0 && layer.counts)
                };
                let mut states: Vec<([u32; 2], bool)> = (layers.items.iter().enumerate())
                    .filter(given)
                    .map(|(item, layer)| (layer.id, self.state(layers, item)))
                    .collect();
                if states.is_empty() {
                    return LayerChoice::Document;
                }
                states.sort_unstable();
                LayerChoice::States(states)
            }
        }
    }

    /// The status line's parts over `layers`, those of the configuration picked: that one's
    /// name, or its place in the list, where it is not the default; then what is switched. None as
    /// the default prints.
    pub fn status(&self, layers: &Layers) -> Vec<StatusPart> {
        let mut parts = Vec::new();
        if let Some(name) = self.picked(layers) {
            parts.push(("status-layers-configuration", vec![("name", name)]));
        }
        if self.all {
            parts.push(("status-layers-all", Vec::new()));
        } else if let Some((item, _)) = &self.alone {
            parts.push(("status-layers-alone", vec![("layer", name(layers, *item))]));
        } else if !self.changes.is_empty() {
            let changed = self.changes.len().to_string();
            parts.push(("status-layers-changed", vec![("changed", changed)]));
        }
        parts
    }

    /// The name of the configuration picked, whose are `layers`, or its place in the list; none for
    /// the default.
    pub(crate) fn picked(&self, layers: &Layers) -> Option<String> {
        let place = || (self.configuration + 1).to_string();
        (self.configuration > 0).then(|| named(layers).map_or_else(place, str::to_string))
    }

    /// Back to what the configuration picked prints.
    fn print(&mut self) {
        self.all = false;
        self.alone = None;
        self.changes.clear();
    }

    /// Picks the configuration `n` of `info`, as it prints; the folded nodes stay where its tree is
    /// the one before, for a fold goes by its place there. `None`, with nothing changed, where the
    /// file has no such one.
    fn pick(&mut self, info: &FileInfo, n: usize) -> Option<()> {
        if n > info.configurations().len() {
            return None;
        }
        let [before, picked] = [self.configuration, n].map(|n| info.configuration(n).ok());
        if before?.tree != picked?.tree {
            self.folded.clear();
        }
        self.print();
        self.configuration = n;
        Some(())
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

/// A node's fold at the start.
fn starts_folded(node: &Node) -> bool {
    matches!(node, Node::Layer { children, .. } if children.is_empty())
}

/// The name of an item as a person reads it: its `/Name`, else its id.
pub(crate) fn name(layers: &Layers, item: usize) -> String {
    layers
        .items
        .get(item)
        .and_then(|layer| layer.name.as_deref())
        .map_or_else(|| layers.id_text(item), str::to_string)
}

/// The `/Name` of the configuration of `layers`; none where it is blank.
pub(crate) fn named(layers: &Layers) -> Option<&str> {
    let name = layers.name.as_deref();
    name.filter(|name| !name.trim().is_empty())
}

/// What tells the list of the file's configurations from another one: the names in order, the
/// default's first, and how many are not kept.
fn configurations(info: &FileInfo) -> (Vec<Option<&str>>, usize) {
    let all = info.layers().into_iter().chain(info.configurations());
    let names = all.map(|of| of.name.as_deref()).collect();
    (names, info.configurations_left())
}

/// The layers a window shows, for [`hidden`]: its choice, with what the engine shows of the
/// membership dictionaries of its document under that choice where it is read. The session alone
/// makes it ([`Session::shown_layers`]), so no caller leaves the answers out.
pub(crate) struct ShownLayers<'a> {
    choice: &'a LayerChoice,
    members: Option<&'a MembersShown>,
}

impl<'a> ShownLayers<'a> {
    #[cfg(test)]
    pub(crate) fn of(choice: &'a LayerChoice, members: Option<&'a MembersShown>) -> Self {
        ShownLayers { choice, members }
    }
}

/// Whether the layers a window shows, `shown`, hide a form placed under the optional content `oc`,
/// whose layers are indexes into `listed`: one hidden
/// entry hides it. An entry with no layer switched from print is as it prints; a switched group, whose
/// given state is not the one `/D` prints, is the other way round; a membership dictionary with a layer
/// given is as the engine shows it under the choice: its `printed`
/// does not turn over with the layer and may turn over though the layer is given as it prints, as the
/// engine reads `/P` without `/AS` then. Nothing is claimed where the answer is not known:
/// an entry the engine could not read, such a dictionary not read yet, and a direct one, which has no
/// object to ask by.
pub(crate) fn hidden(
    oc: &[info::FormOc],
    listed: &[info::LayerData],
    shown: &ShownLayers<'_>,
) -> bool {
    let states = match shown.choice {
        LayerChoice::Absent => return false,
        LayerChoice::Document => &[][..],
        LayerChoice::States(states) => states.as_slice(),
    };
    let given = |layer: &usize| {
        let layer = listed.get(*layer)?;
        let at = states.binary_search_by_key(&layer.id, |s| s.0).ok()?;
        let (_, on) = states.get(at)?;
        Some(*on != (layer.print == info::State::On))
    };
    oc.iter().any(|entry| {
        let Some(printed) = entry.printed else {
            return false;
        };
        let mut given = entry.layers.iter().filter_map(given);
        if entry.membership {
            if given.next().is_none() {
                return !printed;
            }
            let answers = entry.object.zip(shown.members);
            answers.and_then(|(object, members)| members.get(&object)) == Some(&false)
        } else {
            given.any(|switched| switched) == printed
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
pub(crate) fn path_of(nodes: &[Node], item: usize) -> Option<Vec<usize>> {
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
pub(crate) fn ancestors(tree: &[Node], path: &[usize]) -> Vec<usize> {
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
    /// The file's layers for a window's document, as the configuration picked there has them:
    /// `None` with no layer information, before it,
    /// with its gathering failed or its report refused (the document drawn as printed); `Err`
    /// with the engine's refusal of `/OCProperties` (`layer_config.refused`).
    pub fn layers_of(&self, window: WindowId) -> Option<Result<&Layers, ()>> {
        let view = self.view(window)?;
        match self.file_info(view.document?)? {
            InfoState::Ready(info) if info.report.is_ok() => {
                let layers = info.configuration(view.layers.configuration);
                Some(layers.map_err(|_| ()))
            }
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

    /// How many of them are painted on the page shown, and whether what is painted there is known: where not,
    /// all that are off, and nothing may be said of the page.
    pub(crate) fn layers_off_here(&self, window: WindowId) -> (usize, bool) {
        let (Some(view), Some(Ok(layers))) = (self.view(window), self.layers_of(window)) else {
            return (0, true);
        };
        let (page, known) = (view.page(), layers.known(view.page()));
        let off = (layers.items.iter().enumerate()).filter(|(item, layer)| {
            let here = !known || layers.painted(*item, page);
            layer.counts && here && !view.layers.shown(layers, *item)
        });
        (off.count(), known)
    }

    /// The layers the file itself keeps off, as its default configuration has them, and the items of them
    /// that count, do not print, are painted somewhere, or may be in a file with a page not known, and are
    /// not shown in `window` now; none of a document that keeps its layers in the section on the right.
    pub(crate) fn layers_kept_off(&self, window: WindowId) -> Option<(&Layers, Vec<usize>)> {
        let view = self.view(window)?;
        let now = self.layers_of(window)?.ok()?;
        let InfoState::Ready(info) = self.file_info(view.document?)? else {
            return None;
        };
        let layers = info.layers().ok()?;
        // The items are the same in the same order in both.
        let off = (layers.items.iter().enumerate())
            .filter(|(item, layer)| {
                let painted = || (layers.pages_of(&[*item])).is_none_or(|pages| !pages.is_empty());
                layer.counts && !layer.print && !view.layers.shown(now, *item) && painted()
            })
            .map(|(item, _)| item);
        let off: Vec<usize> = off.collect();
        (!off.is_empty() && !self.layers_aside(window)).then_some((layers, off))
    }

    /// Whether one of [`Session::layers_kept_off`] is painted on the page shown, or may be.
    pub(crate) fn kept_off_here(&self, window: WindowId) -> bool {
        let page = self.view(window).map_or(0, crate::View::page);
        self.layers_kept_off(window).is_some_and(|(layers, off)| {
            !layers.known(page) || off.iter().any(|item| layers.painted(*item, page))
        })
    }

    /// Whether the document of `window` keeps its layers in the section on the right, for the time being:
    /// a drawing of lines an extension makes. Every other has them in Objects.
    pub(crate) fn layers_aside(&self, window: WindowId) -> bool {
        let document = self.view(window).and_then(|view| view.document);
        let made = (document.and_then(|id| self.document(id))).and_then(|document| document.made());
        made.is_some_and(|made| made.lines)
    }

    /// The file information of a window's document, when gathered.
    pub(crate) fn ready_info(&self, window: WindowId) -> Option<Arc<FileInfo>> {
        let id = self.view(window)?.document?;
        match self.file_info(id)? {
            InfoState::Ready(info) => Some(Arc::clone(info)),
            _ => None,
        }
    }

    /// The layers a window shows, for [`hidden`]; none for a window without a document.
    pub(crate) fn shown_layers(&self, window: WindowId) -> Option<ShownLayers<'_>> {
        let view = self.view(window)?;
        let choice = view.layers().choice();
        let members = self.members_shown(window, view.document?, choice);
        Some(ShownLayers { choice, members })
    }

    /// The status line's layers parts of a window.
    pub fn layers_status(&self, window: WindowId) -> Vec<StatusPart> {
        let (Some(view), Some(Ok(layers))) = (self.view(window), self.layers_of(window)) else {
            return Vec::new();
        };
        view.layers().status(layers)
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
struct ConfigurationSettings {
    /// The place in the list: 1 the default, then the others in the document's order.
    configuration: usize,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FoldSettings {
    /// The node's tree path, "0/2"; "several" or "none", the row of the forms on several layers or of
    /// those outside the layers.
    node: String,
    /// Left out: switches it.
    #[serde(default)]
    folded: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SelectSettings {
    /// The layer by its id, "12 0"; left out: nothing is chosen.
    #[serde(default)]
    layer: Option<String>,
}

/// What a layer command does to the layer state of the window it runs in, by the layers of the
/// configuration picked there.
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
        let layers = info.configuration(state.configuration);
        let layers = layers.map_err(|_| unknown())?;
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

/// `layer.configuration`.
struct Configuration;

impl Command for Configuration {
    type Settings = ConfigurationSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LAYER_CONFIGURATION)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: ConfigurationSettings,
    ) -> Result<NoOutput, Error> {
        let Some(window) = cx.window() else {
            return Ok(NoOutput {});
        };
        let session = cx.session();
        let Some(view) = session.view(window).filter(|view| view.document.is_some()) else {
            return Ok(NoOutput {});
        };
        let mut state = view.layers.clone();
        let place = settings.configuration;
        let picked = (session.ready_info(window)).and_then(|info| {
            let n = place.checked_sub(1)?;
            state.pick(&info, n)
        });
        picked.ok_or_else(|| Error::new("layer.configuration").arg("n", place.to_string()))?;
        session.with_view(window, |view| view.layers = state);
        session.relayer(window);
        Ok(NoOutput {})
    }
}

/// `layer.select`: the layer whose row is chosen in Objects, in place of a form chosen there, or
/// none.
struct Select;

impl Command for Select {
    type Settings = SelectSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(LAYER_SELECT)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: SelectSettings) -> Result<NoOutput, Error> {
        let Some(window) = cx.window() else {
            return Ok(NoOutput {});
        };
        let session = cx.session();
        if session.view(window).is_none_or(|v| v.document.is_none()) {
            return Ok(NoOutput {});
        }
        let chosen = match &settings.layer {
            None => None,
            Some(layer) => match session.layers_of(window) {
                Some(Ok(layers)) => Some(item(layers, layer)?),
                _ => return Err(Error::new("layer.unknown").arg("layer", layer.clone())),
            },
        };
        session.with_view(window, |view| view.layers.chosen = chosen);
        session.unselect_object(window);
        Ok(NoOutput {})
    }
}

/// Registers the seven layer commands.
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
            state.print();
            Ok(())
        },
        named: |_| String::new(),
        check: None,
    })?;
    r.command(Configuration)?;
    r.command(Select)?;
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
            if let Some(last) = [SEVERAL, OUTSIDE].iter().position(|row| *row == s.node) {
                if let Some(now) = state.last_folded.get_mut(last) {
                    *now = s.folded.unwrap_or(!*now);
                }
                return Ok(());
            }
            let path = parse_path(&s.node);
            let node = path.as_ref().and_then(|path| layers.node(path));
            let (Some(path), Some(node)) = (&path, node) else {
                return Err(Error::new("layer.unknown").arg("layer", s.node));
            };
            let folded = s.folded.unwrap_or(!state.folded(node, path));
            if folded == starts_folded(node) {
                state.folded.remove(path);
            } else {
                state.folded.insert(path.clone());
            }
            Ok(())
        },
        named: |s| s.node.clone(),
        check: None,
    })
}
