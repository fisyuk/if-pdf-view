//! The file's layers (optional content groups) as View lists them:
//! the engine's layer information (`ifpdf_info::Data::layers`, `layer_config`) as a tree
//! of `/Order` (ISO 32000-2:2020, §8.11.4.3, Table 99), its radio sets and the layers in no
//! `/Order` place in a last group; what is painted under each of them, page by page, and the
//! processing steps of the inks, from
//! `ifpdf_info::Data::layer_inks`. View reads no layer fact from the file itself.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use ifpdf_info as info;

use crate::Refused;
use crate::file_info::features_shown;

/// The code of the engine's note of a limit reached: what is past it is not in the data.
const LIMIT: &str = "info.limit";

/// The most page ranges and steps the paintings may take to work out: the engine bounds its list
/// by its length (`ifpdf_info::LAYER_ITEMS`), and a set of many layers on many pages is their
/// product. Past it nothing is claimed.
const WORK: usize = 1 << 24;

/// A processing step (ISO 19593-1), in the file's own words, checked against no list.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Step {
    pub group: String,
    pub kind: Option<String>,
}

/// "Structural, Cutting"; without a type the group alone.
impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.group)?;
        match &self.kind {
            Some(kind) => write!(f, ", {kind}"),
            None => Ok(()),
        }
    }
}

/// The processing steps of an ink: those of the layers it is painted under, on all pages, printed
/// or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InkSteps {
    /// Each once, in the order of the file's layers; one with [`Layer::step`], for a file may
    /// paint every ink under every step.
    pub steps: Vec<Arc<Step>>,
    /// It is painted outside any step too.
    pub outside: bool,
}

/// One layer (OCG) of the file, once per object id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    /// The OCG's object number and generation: the key of the view's state and of the engine's
    /// `LayerChoice::States`.
    pub id: [u32; 2],
    /// `/Name` as text.
    pub name: Option<String>,
    /// On when printed: `/D`, then the Print event's `/AS` entries (the engine's reading).
    pub print: bool,
    /// On in `/D` alone, without `/AS`.
    pub default: bool,
    /// In `/D`'s `/Locked`: no switch changes it.
    pub locked: bool,
    /// False when the group's state changes nothing in the drawing (§8.11.2.3): its content is
    /// always drawn and printed.
    pub counts: bool,
    /// Its processing step.
    pub step: Option<Arc<Step>>,
}

/// Page ranges `[first, last]`, from 1, ascending and apart.
type Pages = Vec<[u32; 2]>;

/// Where an item is painted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Painted {
    pages: Pages,
    /// By a layer above it in the tree: the pages where it is painted without that layer.
    without: BTreeMap<usize, Pages>,
}

/// A node of the layer tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// A layer, an index into [`Layers::items`], with its sublayers.
    Layer { item: usize, children: Vec<Node> },
    /// An `/Order` label over its children.
    Label { text: String, children: Vec<Node> },
    /// The last group: the layers in no `/Order` place.
    Outside { children: Vec<Node> },
}

impl Node {
    pub fn children(&self) -> &[Node] {
        match self {
            Node::Layer { children, .. }
            | Node::Label { children, .. }
            | Node::Outside { children } => children,
        }
    }
}

/// The file's layers: the items, their tree, the radio sets and `/D`'s name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layers {
    pub items: Vec<Layer>,
    pub tree: Vec<Node>,
    /// `/RBGroups`, each a set of indices into `items`.
    pub sets: Vec<Vec<usize>>,
    /// `/D`'s `/Name`.
    pub name: Option<String>,
    /// The inks with a processing step, by name.
    steps: BTreeMap<String, InkSteps>,
    /// By item.
    painted: Vec<Painted>,
    /// The pages of which `painted` may lack something.
    unknown: Pages,
}

impl Layers {
    /// The layers of the engine's information: `Err` with the engine's refusal of
    /// `/OCProperties` (`layer_config.refused`). Without `/OCProperties` there are none. `notes`
    /// are the same report's.
    pub fn read(data: &info::Data, notes: &[info::Note]) -> Result<Layers, Refused> {
        if let Some(refused) = data
            .layer_config
            .as_ref()
            .and_then(|config| config.refused.as_ref())
        {
            return Err(Refused {
                code: refused.code.clone(),
                message: refused.text.clone(),
            });
        }
        // An id met again keeps its first item (no panic, no second row).
        let mut items: Vec<Layer> = Vec::new();
        let mut first: BTreeMap<[u32; 2], usize> = BTreeMap::new();
        let mut map: Vec<usize> = Vec::with_capacity(data.layers.len());
        for layer in &data.layers {
            let item = *first.entry(layer.id).or_insert_with(|| {
                items.push(Layer {
                    id: layer.id,
                    name: layer.name.clone(),
                    print: layer.print == info::State::On,
                    default: layer.default == info::State::On,
                    locked: layer.locked,
                    counts: layer.counts,
                    step: layer.processing_step.as_ref().map(|step| {
                        Arc::new(Step {
                            group: step.group.clone(),
                            kind: step.kind.clone(),
                        })
                    }),
                });
                items.len() - 1
            });
            map.push(item);
        }
        let config = data.layer_config.as_ref();
        let order = config.map_or(&[][..], |config| config.order.as_slice());
        let mut placed = vec![false; items.len()];
        let mut at = 0;
        let mut tree = build(order, &mut at, 0, &map, &mut placed);
        let outside: Vec<Node> = (0..items.len())
            .filter(|&item| !placed.get(item).copied().unwrap_or(true))
            .map(|item| Node::Layer {
                item,
                children: Vec::new(),
            })
            .collect();
        if order.is_empty() {
            tree.extend(outside);
        } else if !outside.is_empty() {
            tree.push(Node::Outside { children: outside });
        }
        let sets = config
            .map(|config| {
                config
                    .rb_groups
                    .iter()
                    .map(|group| {
                        let mut set: Vec<usize> = Vec::new();
                        for item in group.iter().filter_map(|&index| map.get(index).copied()) {
                            if !set.contains(&item) {
                                set.push(item);
                            }
                        }
                        set
                    })
                    .filter(|set| !set.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let mut layers = Layers {
            items,
            tree,
            sets,
            name: config.and_then(|config| config.name.clone()),
            steps: BTreeMap::new(),
            painted: Vec::new(),
            unknown: unknown(data, notes),
        };
        layers.paintings(data.layer_inks.as_deref().unwrap_or_default(), &map);
        Ok(layers)
    }

    /// Fills `steps` and `painted` from the engine's `sets`, whose layers `map` turns into items;
    /// past [`WORK`] neither, and no page is known.
    fn paintings(&mut self, sets: &[info::LayerInks], map: &[usize]) {
        let mut left = WORK;
        let mut spend = |cost: usize| {
            left = left.checked_sub(cost)?;
            Some(())
        };
        let mut above = vec![BTreeSet::new(); self.items.len()];
        let done = over(&self.tree, &mut Vec::new(), &mut above, &mut spend)
            .and_then(|()| self.gather(sets, map, &above, &mut spend));
        match done {
            Some((steps, painted)) => {
                self.steps = steps;
                self.painted = painted;
            }
            None => self.unknown = everything(),
        }
    }

    fn gather(
        &self,
        sets: &[info::LayerInks],
        map: &[usize],
        above: &[BTreeSet<usize>],
        spend: &mut impl FnMut(usize) -> Option<()>,
    ) -> Option<(BTreeMap<String, InkSteps>, Vec<Painted>)> {
        let mut steps: BTreeMap<&str, (BTreeSet<usize>, bool)> = BTreeMap::new();
        let mut painted = vec![Painted::default(); self.items.len()];
        for set in sets {
            let under: BTreeSet<usize> = (set.layers.iter())
                .filter_map(|&index| map.get(index).copied())
                .collect();
            let stepped: Vec<usize> = (under.iter().copied())
                .filter(|&item| self.items.get(item).is_some_and(|l| l.step.is_some()))
                .collect();
            spend(stepped.len().saturating_mul(set.inks.len()))?;
            for ink in &set.inks {
                let (of, outside) = steps.entry(&ink.name).or_default();
                of.extend(&stepped);
                *outside |= stepped.is_empty();
            }
            let pages = joined(
                set.inks
                    .iter()
                    .flat_map(|ink| &ink.pages)
                    .copied()
                    .collect(),
            );
            for &item in &under {
                let (Some(own), Some(above)) = (painted.get_mut(item), above.get(item)) else {
                    continue;
                };
                spend(pages.len().saturating_mul(1 + above.len()))?;
                own.pages.extend(&pages);
                for &layer in above.difference(&under) {
                    own.without.entry(layer).or_default().extend(&pages);
                }
            }
        }
        for own in &mut painted {
            own.pages = joined(std::mem::take(&mut own.pages));
            for pages in own.without.values_mut() {
                *pages = joined(std::mem::take(pages));
            }
        }
        let steps = steps.into_iter().filter(|(_, (of, _))| !of.is_empty());
        let steps = steps.map(|(ink, (of, outside))| {
            let mut met = BTreeSet::new();
            let steps = (of.iter())
                .filter_map(|&item| self.items.get(item)?.step.as_ref())
                .filter(|step| met.insert(Arc::as_ref(step)));
            let steps = steps.cloned().collect();
            (ink.to_string(), InkSteps { steps, outside })
        });
        Some((steps.collect(), painted))
    }

    /// The processing steps of the ink named `ink`; none without one.
    pub fn ink_steps(&self, ink: &str) -> Option<&InkSteps> {
        self.steps.get(ink)
    }

    /// Whether everything painted under a layer on `page` (from 1) is known: where not, nothing
    /// may be claimed by [`Layers::painted`] and [`Layers::only_under`].
    pub fn known(&self, page: usize) -> bool {
        !holds(&self.unknown, page)
    }

    /// Whether something is painted under `item` on `page`, shown or not.
    pub fn painted(&self, item: usize, page: usize) -> bool {
        (self.painted.get(item)).is_some_and(|own| holds(&own.pages, page))
    }

    /// Whether `item` is painted on `page`, and there under `above`, a layer above it in the
    /// tree, every time: the tree alone does not say so, for content need not be nested.
    pub fn only_under(&self, item: usize, above: usize, page: usize) -> bool {
        self.painted.get(item).is_some_and(|own| {
            let without = own.without.get(&above);
            holds(&own.pages, page) && !without.is_some_and(|pages| holds(pages, page))
        })
    }

    /// The item's id as the commands take it: "12 0".
    pub fn id_text(&self, item: usize) -> String {
        self.items
            .get(item)
            .map(|layer| format!("{} {}", layer.id[0], layer.id[1]))
            .unwrap_or_default()
    }

    /// The item of an id written as [`Layers::id_text`] gives it.
    pub fn find(&self, text: &str) -> Option<usize> {
        let mut parts = text.split_whitespace();
        let number: u32 = parts.next()?.parse().ok()?;
        let generation: u32 = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        self.items
            .iter()
            .position(|layer| layer.id == [number, generation])
    }

    /// The items whose print state differs from their `/D` state.
    pub fn differs(&self) -> Vec<usize> {
        (0..self.items.len())
            .filter(|&item| {
                self.items
                    .get(item)
                    .is_some_and(|layer| layer.print != layer.default)
            })
            .collect()
    }

    /// The node at a tree path ("0/2" as indices).
    pub fn node(&self, path: &[usize]) -> Option<&Node> {
        let (first, rest) = path.split_first()?;
        let mut node = self.tree.get(*first)?;
        for index in rest {
            node = node.children().get(*index)?;
        }
        Some(node)
    }

    /// The sets an item is a member of.
    pub fn sets_of(&self, item: usize) -> impl Iterator<Item = &Vec<usize>> {
        self.sets.iter().filter(move |set| set.contains(&item))
    }
}

fn everything() -> Pages {
    vec![[1, u32::MAX]]
}

/// The pages of which the layer inks may lack something: all, without the list or
/// past a limit; the unread ones; those whose run with every layer shown failed; and those with a
/// JPEG 2000 image, which the engine leaves out where it has no `/ColorSpace`.
fn unknown(data: &info::Data, notes: &[info::Note]) -> Pages {
    let limited = notes.iter().any(|note| note.code == LIMIT);
    let (false, Some(_), Some(features)) = (limited, &data.layer_inks, features_shown(data)) else {
        return everything();
    };
    let lacking = features.filter(|(_, features)| {
        features.is_none_or(|features| features.iter().any(|feature| feature == "image_jpx"))
    });
    let pages = lacking.flat_map(|(pages, _)| pages).chain(&data.unread);
    joined(pages.copied().collect())
}

/// `pages` ascending, the ranges that meet as one.
fn joined(mut pages: Pages) -> Pages {
    pages.sort_unstable();
    let mut out = Pages::new();
    for [first, last] in pages {
        match out.last_mut() {
            Some([_, end]) if first <= end.saturating_add(1) => *end = last.max(*end),
            _ => out.push([first, last]),
        }
    }
    out
}

/// Whether `pages`, as [`joined`] gives them, hold `page`.
fn holds(pages: &[[u32; 2]], page: usize) -> bool {
    let Ok(page) = u32::try_from(page) else {
        return false;
    };
    let at = pages.partition_point(|[_, last]| *last < page);
    pages.get(at).is_some_and(|[first, _]| *first <= page)
}

/// Adds to `above`, by item, the layers above each layer of `nodes`; `path` are those above
/// `nodes`. `None` as `spend` refuses.
fn over(
    nodes: &[Node],
    path: &mut Vec<usize>,
    above: &mut [BTreeSet<usize>],
    spend: &mut impl FnMut(usize) -> Option<()>,
) -> Option<()> {
    for node in nodes {
        let Node::Layer { item, children } = node else {
            over(node.children(), path, above, spend)?;
            continue;
        };
        spend(path.len())?;
        if let Some(own) = above.get_mut(*item) {
            own.extend(path.iter().filter(|layer| *layer != item));
        }
        path.push(*item);
        over(children, path, above, spend)?;
        path.pop();
    }
    Some(())
}

/// The nodes of `order` from `at` at `level` (the engine's pre-order list: an entry's children
/// follow it with level + 1). An entry whose layer is not listed lifts its children.
fn build(
    order: &[info::OrderEntry],
    at: &mut usize,
    level: u32,
    map: &[usize],
    placed: &mut [bool],
) -> Vec<Node> {
    let mut nodes = Vec::new();
    while let Some(entry) = order.get(*at) {
        if entry.level < level {
            break;
        }
        if entry.level > level {
            // A level skipped: its entries stand at this level.
            nodes.extend(build(order, at, entry.level, map, placed));
            continue;
        }
        *at += 1;
        let children = build(order, at, level + 1, map, placed);
        match (entry.layer.and_then(|index| map.get(index)), &entry.label) {
            (Some(&item), _) => {
                if let Some(seen) = placed.get_mut(item) {
                    *seen = true;
                }
                nodes.push(Node::Layer { item, children });
            }
            (None, Some(text)) => nodes.push(Node::Label {
                text: text.clone(),
                children,
            }),
            (None, None) => nodes.extend(children),
        }
    }
    nodes
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use super::{Layers, Node};
    use crate::testing::{layers_heavy_pdf, layers_pdf, layers_pdf_unordered};
    use crate::{Document, info};

    fn gathered(bytes: Vec<u8>) -> crate::FileInfo {
        Document::open(bytes)
            .expect("the sample opens")
            .info(&Cancel::new())
    }

    /// The tree as names: a layer by its name, a label in quotes, the last group as `outside`.
    fn names(layers: &Layers, nodes: &[Node]) -> Vec<String> {
        nodes
            .iter()
            .map(|node| {
                let head = match node {
                    Node::Layer { item, .. } => {
                        layers.items[*item].name.clone().unwrap_or_default()
                    }
                    Node::Label { text, .. } => format!("\"{text}\""),
                    Node::Outside { .. } => String::from("outside"),
                };
                let children = names(layers, node.children());
                if children.is_empty() {
                    head
                } else {
                    format!("{head} [{}]", children.join(", "))
                }
            })
            .collect()
    }

    fn item(layers: &Layers, name: &str) -> usize {
        layers
            .items
            .iter()
            .position(|layer| layer.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no layer {name}"))
    }

    /// the layer model of a real gathering of the sample.
    #[test]
    fn the_layers_of_the_sample() {
        let info = gathered(layers_pdf());
        let layers = info.layers().expect("the layers");
        assert_eq!(layers.items.len(), 9, "{layers:#?}");
        assert_eq!(
            names(layers, &layers.tree),
            [
                "Artwork [Text, Images]",
                "\"Languages\" [English, Deutsch]",
                "Dieline",
                "Varnish",
                "Notes",
                "outside [Old version]",
            ]
        );
        let dieline = item(layers, "Dieline");
        assert!(!layers.items[dieline].print);
        assert!(layers.items[dieline].default);
        assert_eq!(layers.differs(), [dieline]);
        assert!(layers.items[item(layers, "Varnish")].locked);
        assert!(!layers.items[item(layers, "Notes")].counts);
        assert!(layers.items[item(layers, "Artwork")].counts);
        assert_eq!(
            layers.sets,
            [vec![item(layers, "English"), item(layers, "Deutsch")]]
        );
        assert_eq!(layers.find(&layers.id_text(dieline)), Some(dieline));
        assert_eq!(layers.find("99 0"), None);
        assert_eq!(layers.name.as_deref(), Some("Layers sample"));

        let unordered = gathered(layers_pdf_unordered());
        let unordered = unordered.layers().expect("the layers");
        assert_eq!(
            names(unordered, &unordered.tree),
            [
                "Artwork",
                "Text",
                "Images",
                "English",
                "Deutsch",
                "Dieline",
                "Varnish",
                "Notes",
                "Old version",
            ]
        );

        // An id met twice keeps its first item.
        let report = info.report.as_ref().expect("the report");
        let mut data = report.data.clone();
        let mut twin = data.layers[0].clone();
        twin.name = Some(String::from("Twin"));
        data.layers.push(twin);
        let twice = Layers::read(&data, &report.notes).expect("the layers");
        assert_eq!(twice.items.len(), 9);
        assert_eq!(twice.items[0].name.as_deref(), Some("Artwork"));
    }

    /// what is painted under each layer and the steps of the inks, by the engine's
    /// reading of the sample, then by the same data edited: where the engine did not read or
    /// record a page whole nothing is known of it, and a step recorded there stands.
    #[test]
    fn the_steps_and_the_pages_of_layers() {
        let info = gathered(layers_pdf());
        let layers = info.layers().expect("the layers");
        let steps = |layers: &Layers, ink: &str| {
            layers.ink_steps(ink).map(|of| {
                let words: Vec<String> = of.steps.iter().map(ToString::to_string).collect();
                (words.join("; "), of.outside)
            })
        };
        let said = |words: &str, outside: bool| Some((words.to_string(), outside));
        assert_eq!(
            steps(layers, "Die cut"),
            said("Structural, Cutting", false),
            "a layer that does not print counts"
        );
        assert_eq!(steps(layers, "Varnish"), said("Varnish", false));
        assert_eq!(steps(layers, "Black"), None);
        let [art, text, die, varnish] =
            ["Artwork", "Text", "Dieline", "Varnish"].map(|name| item(layers, name));
        assert_eq!([1, 2].map(|page| layers.known(page)), [true, true]);
        assert_eq!(
            [art, text, die].map(|item| [1, 2].map(|page| layers.painted(item, page))),
            [[true, true], [true, false], [true, true]]
        );
        assert_eq!(
            [1, 2].map(|page| layers.only_under(text, art, page)),
            [true, false],
            "on page 2 Text is not painted"
        );

        let report = info.report.as_ref().expect("the report");
        assert_eq!(report.data.layer_inks, None, "only the layers read it");
        let mut data = report.data.clone();
        let set = |layers: &[usize], inks: &[(&str, u32)]| info::LayerInks {
            layers: layers.to_vec(),
            inks: (inks.iter())
                .map(|(name, page)| info::LayerInk {
                    name: name.to_string(),
                    pages: vec![[*page, *page]],
                })
                .collect(),
        };
        // The data's layers are the items here: no id is met twice.
        data.layer_inks = Some(vec![
            set(&[], &[("Die cut", 2)]),
            set(&[text], &[("Black", 1)]),
            set(&[die], &[("Die cut", 1), ("Both", 1)]),
            set(&[die, varnish], &[("Both", 2)]),
        ]);
        let edited = Layers::read(&data, &report.notes).expect("the layers");
        assert_eq!(steps(&edited, "Die cut"), said("Structural, Cutting", true));
        assert_eq!(
            steps(&edited, "Both"),
            said("Structural, Cutting; Varnish", false)
        );
        assert!(!edited.painted(art, 1), "a parent that paints nothing");
        assert!(edited.painted(text, 1));
        assert!(
            !edited.only_under(text, art, 1),
            "it stands outside Artwork"
        );

        let known = |data: &info::Data, notes: &[info::Note]| {
            let layers = Layers::read(data, notes).expect("the layers");
            assert_eq!(steps(&layers, "Die cut"), said("Structural, Cutting", true));
            [1, 2].map(|page| layers.known(page))
        };
        assert_eq!(known(&data, &report.notes), [true, true]);
        let limit = info::Note {
            page: None,
            code: "info.limit".into(),
            text: String::from("constructed"),
        };
        assert_eq!(known(&data, &[limit]), [false, false], "a limit");
        let unread = info::Data {
            unread: vec![[2, 2]],
            ..data.clone()
        };
        assert_eq!(known(&unread, &[]), [true, false], "not read");
        let entry = |features: Option<&[&str]>| info::ShownFeatures {
            pages: vec![[1, 1]],
            features: features.map(|names| names.iter().map(|name| name.to_string()).collect()),
        };
        let mut shown = data.clone();
        shown.features_shown = Some(vec![entry(None)]);
        assert_eq!(known(&shown, &[]), [false, true], "the run failed");
        shown.features_shown = Some(vec![entry(Some(&["image", "image_jpx"]))]);
        assert_eq!(known(&shown, &[]), [false, true], "a JPEG 2000 image");
        let mut own = data.clone();
        own.features_shown = Some(Vec::new());
        for page in &mut own.pages {
            if page.numbers == [[2, 2]] {
                page.features = Some(vec![String::from("image_jpx")]);
            }
        }
        assert_eq!(known(&own, &[]), [true, false], "in the page's own list");
    }

    /// Writes `layers.pdf` and `layers_heavy.pdf` into the folder `IFPDF_VIEW_PROBE_DIR` names.
    #[test]
    #[ignore = "writes the probes: IFPDF_VIEW_PROBE_DIR=<folder> cargo test -p ifpdf-view-document write_the_probes -- --ignored"]
    fn write_the_probes() {
        let folder = std::env::var_os("IFPDF_VIEW_PROBE_DIR")
            .map(std::path::PathBuf::from)
            .expect("IFPDF_VIEW_PROBE_DIR names the folder for the probes");
        std::fs::create_dir_all(&folder).expect("the folder");
        std::fs::write(folder.join("layers.pdf"), layers_pdf()).expect("layers.pdf");
        std::fs::write(folder.join("layers_heavy.pdf"), layers_heavy_pdf())
            .expect("layers_heavy.pdf");
    }
}
