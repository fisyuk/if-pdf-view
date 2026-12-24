//! The file's layers (optional content groups) as View lists them:
//! the engine's layer information (`ifpdf_info::Data::layers`, `layer_config`) as a tree
//! of `/Order` (ISO 32000-2:2020, §8.11.4.3, Table 99), its radio sets and the layers in no
//! `/Order` place in a last group. View reads no layer fact from the file itself.

use std::collections::BTreeMap;

use ifpdf_info as info;

use crate::Refused;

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
}

impl Layers {
    /// The layers of the engine's information: `Err` with the engine's refusal of
    /// `/OCProperties` (`layer_config.refused`). Without `/OCProperties` there are none.
    pub fn read(data: &info::Data) -> Result<Layers, Refused> {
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
        Ok(Layers {
            items,
            tree,
            sets,
            name: config.and_then(|config| config.name.clone()),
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
    use crate::Document;
    use crate::testing::{layers_heavy_pdf, layers_pdf, layers_pdf_unordered};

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
        let twice = Layers::read(&data).expect("the layers");
        assert_eq!(twice.items.len(), 9);
        assert_eq!(twice.items[0].name.as_deref(), Some("Artwork"));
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
