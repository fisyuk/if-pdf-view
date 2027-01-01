//! The tree of the forms placed on a page and the layout data they carry: the nesting
//! comes from the file information's forms (`ifpdf_info::FormPlacement::parent`), the data from
//! each form's `/PieceInfo` (ISO 32000-2, 14.5) as the engine's raw tree
//! (`ifpdf_geometry::form_piece_info`), named by our own names.
//!
//!
//! The reading never fails the page: a part not read is a note, the rest is read. Only a cancel
//! ends it.

use std::collections::{HashMap, HashSet};
use std::fmt;

use std::sync::Arc;

use ifpdf_geometry::{Node as Raw, TreeOptions, form_piece_info};
use ifpdf_host::Cancel;
use ifpdf_model::{Body, Dict, ObjId, Object, Parsed};

use crate::stopped;

/// The literal keys of the layout program's data: the only place
/// the code writes them.
pub mod keys {
    /// The `/PieceInfo` key of the tabular exports' data (row Layout data).
    pub const LAYOUT: &str = "EskoPNBrix";
    /// The data dictionary of a `/PieceInfo` entry (ISO 32000-2, 14.5).
    pub const DATA: &str = "Private";
    /// The kind of data (row Data class).
    pub const CLASS: &str = "class";
    /// The content flag (row Content flag).
    pub const CONTENT_FLAG: &str = "OneUp";
    /// The parameters and their name (row Content name).
    pub const PARAM: &str = "param";
    pub const PARAM_NAME: &str = "name";
    /// The item data (row Item).
    pub const ITEM: &str = "annot";
    /// The graphic's sizes: trim size and margins (rows Trim size, Margins).
    pub const GRAPHIC: &str = "InternalForm";
    pub const TRIM_SIZE: &str = "Borders";
    pub const MARGINS: &str = "Margins";
    /// The station's properties (rows Name to Time stamp).
    pub const EDITOR: &str = "StationEditor";
    pub const PROPERTIES: &str = "FormProp";
    pub const NAME: &str = "Name";
    pub const ALIAS: &str = "PseudoName";
    pub const DIE_SHAPE: &str = "DieType";
    pub const BLEED: &str = "BleedValue";
    pub const PAGE: &str = "Page";
    pub const TIME_STAMP: &str = "TimeStamp";
    /// The die shape that is the trim size.
    pub const DIE_TRIM: &str = "Borders";
    /// A group's object name in the data.
    pub const OBJECT_NAME: &str = "EskoPNBrixONAM";
    /// The native export's grid data and its count, `[across down]`.
    pub const GRID: &str = "Esko_GridLayout";
    pub const COUNT: &str = "Count";
    /// The native export's link of a station to its one-up, and its relative address.
    pub const LINK: &str = "Esko_PageRef";
    pub const ADDRESS: &str = "URI";
}

/// The most nodes of a tree.
pub const MAX_NODES: usize = 65_536;
/// The most levels of a tree.
pub const MAX_DEPTH: usize = 64;
/// The most bytes of a name or text; beyond, it is cut with a note.
pub const MAX_TEXT: usize = 1024;
/// The most bytes read of a page to tell which of its forms are equal ([`repeats`]): of the streams as they are
/// stored and of the other objects as they are compared. Past it no more of them are told.
pub const MAX_READ: usize = 128 << 20;
/// The most levels of values in values gone down for it, each form in a form four or so.
const MAX_LEVELS: usize = 256;
/// Points per millimeter.
const PER_MM: f64 = 72.0 / 25.4;
/// The reading order's and the lattice's rounding: 0.01 pt.
const STEPS_PER_POINT: f64 = 100.0;

/// The forms placed on a page as a tree, with the layout data they carry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// The placements the page's own content or an annotation paints, in reading order.
    pub roots: Vec<Node>,
    /// A form on the page carries the layout program's data.
    pub has_data: bool,
    pub notes: Vec<LayoutNote>,
}

/// What a node is, by the data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Its children include a node with item data.
    Group,
    /// A child of a grid.
    Copy,
    /// Item data, or a content form placed without an item.
    Item,
    /// No layout data.
    Form,
}

/// A placement on the page; an item and its content folded into one.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: Kind,
    /// The name the data gives; none: the window says the kind.
    pub name: Option<String>,
    /// The node's outer form and the index of its placement in that form's `placements`: the
    /// node's identity in commands.
    pub form: [u32; 2],
    pub placement: usize,
    /// The optional content in effect at that placement, the enclosing forms' too
    /// (`ifpdf_info::FormPlacement::oc`).
    pub oc: Vec<ifpdf_info::FormOc>,
    /// The outer form's space to the page's default user space.
    pub matrix: [f64; 6],
    /// The outer form's `/BBox` corners through `matrix`: lower left, lower right, upper right,
    /// upper left of the box; a turned form gives a turned box.
    pub corners: [[f64; 2]; 4],
    /// Present when the node's forms carry layout data.
    pub properties: Option<Properties>,
    pub grid: Option<Grid>,
    /// In reading order.
    pub children: Vec<Node>,
}

/// Copies of one station or one content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// Both present when the copies form a full lattice, or the export's grid data counts them.
    pub across: Option<u32>,
    pub down: Option<u32>,
    pub copies: u32,
}

/// The layout data of a node, each only when written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties {
    pub name: Option<String>,
    pub alias: Option<String>,
    pub content_name: Option<String>,
    pub object_name: Option<String>,
    /// Points, width then height (the data writes height then width, mm).
    pub trim_size: Option<[f64; 2]>,
    pub margins: Option<[Number; 4]>,
    pub bleed: Option<Bleed>,
    /// As written.
    pub die_shape: Option<String>,
    pub page: Option<i64>,
    pub time_stamp: Option<i64>,
    /// The one-up's file name, never a path.
    pub source_file: Option<String>,
}

/// A typed number: its value and its text as written.
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub value: f64,
    pub text: String,
}

/// A station's bleed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bleed {
    /// From a typed number, millimeters.
    Mm(f64),
    /// From an integer, its unit not known.
    Raw(i64),
}

/// A property of the data, for notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Property {
    Data,
    Name,
    Alias,
    ContentName,
    ObjectName,
    TrimSize,
    Margins,
    Bleed,
    DieShape,
    Page,
    TimeStamp,
    SourceFile,
    GridCount,
}

/// A bound of the reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bound {
    /// [`MAX_NODES`]: the placements beyond it are left out.
    Nodes,
    /// [`MAX_DEPTH`]: the levels below it are left out.
    Depth,
    /// [`MAX_TEXT`]: a form's text cut.
    Text { form: [u32; 2], property: Property },
    /// The engine's bounds of a raw tree, hit on a form.
    Tree([u32; 2]),
}

/// A part not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutNote {
    /// A form whose data could not be read: its id.
    FormUnread([u32; 2]),
    /// A property of a form not read.
    PropertyUnread {
        form: [u32; 2],
        property: Property,
    },
    Bound(Bound),
    /// A placement whose enclosing one is not listed: made a root.
    Orphan {
        form: [u32; 2],
        placement: usize,
    },
}

/// Why there is no layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutError {
    Canceled,
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LayoutError::Canceled => f.write_str("canceled"),
        }
    }
}

impl std::error::Error for LayoutError {}

impl Node {
    /// The box's bounds, `[left, bottom, right, top]`.
    pub fn bounds(&self) -> [f64; 4] {
        let xs = self.corners.map(|c| c[0]);
        let ys = self.corners.map(|c| c[1]);
        let min = |v: [f64; 4]| v.into_iter().fold(f64::INFINITY, f64::min);
        let max = |v: [f64; 4]| v.into_iter().fold(f64::NEG_INFINITY, f64::max);
        [min(xs), min(ys), max(xs), max(ys)]
    }

    /// The box's edge lengths, points: along the form's x axis, then its y axis.
    pub fn size(&self) -> [f64; 2] {
        let [a, b, c, _] = self.corners;
        [distance(a, b), distance(b, c)]
    }

    /// The form's x axis on the page, degrees counterclockwise from 0 to 360, and whether the
    /// matrix mirrors (its determinant is negative).
    pub fn rotation(&self) -> (f64, bool) {
        let [a, b, c, d, _, _] = self.matrix;
        let degrees = b.atan2(a).to_degrees().rem_euclid(360.0);
        let degrees = if (degrees - 360.0).abs() < 1e-9 {
            0.0
        } else {
            degrees
        };
        (degrees, a * d - b * c < 0.0)
    }

    /// The node at `path` of child indices below this one.
    pub fn at(&self, path: &[usize]) -> Option<&Node> {
        let mut node = self;
        for &i in path {
            node = node.children.get(i)?;
        }
        Some(node)
    }
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Parses a typed number: a letter, `#`, a decimal number with
/// digits on at least one side of the point and a sign allowed; nothing else.
pub fn typed_number(text: &str) -> Option<f64> {
    let mut chars = text.chars();
    if !chars.next()?.is_ascii_alphabetic() {
        return None;
    }
    let number = chars.as_str().strip_prefix('#')?;
    let digits = number.strip_prefix(['-', '+']).unwrap_or(number);
    let (before, after) = digits.split_once('.').unwrap_or((digits, ""));
    let all = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if (before.is_empty() && after.is_empty()) || !all(before) || !all(after) {
        return None;
    }
    number.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The last segment of an address, after its last `/` or `\`, percent-decoded (RFC 3986, 2.1);
/// none when empty.
pub fn file_name(address: &str) -> Option<String> {
    let last = address.rsplit(['/', '\\']).next().unwrap_or(address);
    let bytes = last.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = |j: usize| bytes.get(j).and_then(|h| (*h as char).to_digit(16));
        match (b, hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    let name = String::from_utf8_lossy(&out).into_owned();
    (!name.is_empty()).then_some(name)
}

/// The forms of a page's top level by where they are placed: indexes into [`Layout::roots`], in
/// reading order ([`by_layer`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ByLayer {
    /// Under one layer, by its object.
    pub layers: HashMap<[u32; 2], Vec<usize>>,
    /// Under a membership dictionary of more than one layer.
    pub several: Vec<usize>,
    /// Under no listed layer. What is inside them may lie on layers.
    pub outside: Vec<usize>,
}

/// A layer a form is placed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnLayer {
    /// The layer's object.
    pub layer: [u32; 2],
    /// Not by its state alone: by a visibility expression, or by a dictionary of this one layer that
    /// does not print as the layer does. Both states are those of the file's default configuration.
    pub condition: bool,
}

/// Groups the forms of the top level of `layout` by the innermost optional content in effect where
/// each is placed; `listed` are the layers of the same report, which that content indexes. What lies
/// inside a form does not move it: a page wrapped in one form has it in [`ByLayer::outside`].
pub fn by_layer(layout: &Layout, listed: &[ifpdf_info::LayerData]) -> ByLayer {
    let mut groups = ByLayer::default();
    for (index, node) in layout.roots.iter().enumerate() {
        let named = (node.oc.last()).map_or_else(Vec::new, |entry| named(entry, listed));
        match named[..] {
            [] => groups.outside.push(index),
            [layer] => groups.layers.entry(layer).or_default().push(index),
            _ => groups.several.push(index),
        }
    }
    groups
}

/// The layers of every optional content in effect where `node` is placed, those of a dictionary joined,
/// each once, from the outermost in.
pub fn layers_on(node: &Node, listed: &[ifpdf_info::LayerData]) -> Vec<OnLayer> {
    let mut on = Vec::new();
    for entry in &node.oc {
        let named = named(entry, listed);
        let turned = |layer: [u32; 2]| {
            let own = listed.iter().find(|own| own.id == layer);
            (own.zip(entry.printed))
                .is_some_and(|(own, printed)| (own.print == ifpdf_info::State::On) != printed)
        };
        let alone = named.len() == 1;
        for &layer in &named {
            let condition = entry.membership && (entry.expression || (alone && turned(layer)));
            let layer = OnLayer { layer, condition };
            if !on.contains(&layer) {
                on.push(layer);
            }
        }
    }
    on
}

/// The layers of the forms nested in `node` on which it is not placed itself, each once. It goes by
/// the forms: the layers of the paths and texts of a form are not known here.
pub fn layers_inside(node: &Node, listed: &[ifpdf_info::LayerData]) -> Vec<OnLayer> {
    fn walk(
        nodes: &[Node],
        listed: &[ifpdf_info::LayerData],
        own: &[OnLayer],
        inside: &mut Vec<OnLayer>,
    ) {
        for node in nodes {
            for layer in layers_on(node, listed) {
                if !own.contains(&layer) && !inside.contains(&layer) {
                    inside.push(layer);
                }
            }
            walk(&node.children, listed, own, inside);
        }
    }
    let mut inside = Vec::new();
    walk(
        &node.children,
        listed,
        &layers_on(node, listed),
        &mut inside,
    );
    inside
}

/// The layers `entry` names, each once: `listed` may have one twice.
fn named(entry: &ifpdf_info::FormOc, listed: &[ifpdf_info::LayerData]) -> Vec<[u32; 2]> {
    let mut named = Vec::new();
    for layer in entry.layers.iter().filter_map(|&index| listed.get(index)) {
        if !named.contains(&layer.id) {
            named.push(layer.id);
        }
    }
    named
}

/// What one form's data says.
#[derive(Clone, Debug, Default)]
struct FormRead {
    /// Item data (row Item).
    item: bool,
    /// The content flag.
    content: bool,
    /// Any of the program's data.
    data: bool,
    properties: Properties,
    /// The native export's grid count, `[across, down]`.
    count: Option<[u32; 2]>,
    notes: Vec<LayoutNote>,
}

/// Reads the tree of the forms placed on `page` (from 1) and the layout data they carry, from the
/// file information's `forms` as they are; never walks a content stream. Each form with a
/// `/PieceInfo` is read once however often it is placed, the reads spread over the cores.
pub fn read_layout(
    document: &ifpdf_model::Document,
    forms: &[ifpdf_info::FormData],
    page: u32,
    cancel: &Cancel,
) -> Result<Layout, LayoutError> {
    let mut notes = Vec::new();
    let flat = flatten(forms, page, &mut notes);
    let placed: HashSet<[u32; 2]> = flat.nodes.iter().map(|n| n.form).collect();
    let mut ids: Vec<[u32; 2]> = Vec::new();
    let mut seen = HashSet::new();
    for form in forms.iter().filter(|f| f.piece_info) {
        if placed.contains(&form.id) && seen.insert(form.id) {
            ids.push(form.id);
        }
    }
    let reads = read_forms(document, &ids, cancel)?;
    let has_data = reads.values().any(|r| r.data);
    for id in &ids {
        match reads.get(id) {
            Some(read) => notes.extend(read.notes.iter().copied()),
            None => notes.push(LayoutNote::FormUnread(*id)),
        }
    }
    let mut builder = Builder {
        flat: &flat,
        reads: &reads,
        notes: &mut notes,
    };
    let mut roots: Vec<Built> = (flat.roots.iter()).map(|&k| builder.build(k, 1)).collect();
    let grid = builder.finish_children(&mut roots, None, None);
    debug_assert!(grid.is_none());
    Ok(Layout {
        roots: roots.into_iter().map(|b| b.node).collect(),
        has_data,
        notes,
    })
}

/// A placement on the page, before the tree is built.
struct Flat<'a> {
    form: [u32; 2],
    placement: usize,
    oc: &'a [ifpdf_info::FormOc],
    matrix: [f64; 6],
    corners: [[f64; 2]; 4],
    children: Vec<usize>,
}

struct Flattened<'a> {
    nodes: Vec<Flat<'a>>,
    roots: Vec<usize>,
}

/// The placements on `page`, linked to their enclosing ones.
fn flatten<'a>(
    forms: &'a [ifpdf_info::FormData],
    page: u32,
    notes: &mut Vec<LayoutNote>,
) -> Flattened<'a> {
    let mut nodes = Vec::new();
    let mut parents = Vec::new();
    let mut index = HashMap::new();
    'forms: for form in forms {
        let [x0, y0, x1, y1] = form.bbox;
        for (i, placement) in form.placements.iter().enumerate() {
            if placement.page != page {
                continue;
            }
            if nodes.len() >= MAX_NODES {
                notes.push(LayoutNote::Bound(Bound::Nodes));
                break 'forms;
            }
            let m = placement.matrix;
            let at = |x: f64, y: f64| [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
            index.insert((form.id, i), nodes.len());
            parents.push(placement.parent.as_ref().map(|p| (p.form, p.placement)));
            nodes.push(Flat {
                form: form.id,
                placement: i,
                oc: &placement.oc,
                matrix: m,
                corners: [at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)],
                children: Vec::new(),
            });
        }
    }
    let mut roots = Vec::new();
    for (k, parent) in parents.into_iter().enumerate() {
        let enclosing = parent.and_then(|key| index.get(&key).copied());
        match (parent, enclosing) {
            (Some(_), Some(j)) if j != k => {
                if let Some(node) = nodes.get_mut(j) {
                    node.children.push(k);
                }
            }
            (None, _) => roots.push(k),
            (Some(_), _) => {
                if let Some(node) = nodes.get(k) {
                    notes.push(LayoutNote::Orphan {
                        form: node.form,
                        placement: node.placement,
                    });
                }
                roots.push(k);
            }
        }
    }
    Flattened { nodes, roots }
}

/// One `form_piece_info` per form, over the available cores.
fn read_forms(
    document: &ifpdf_model::Document,
    ids: &[[u32; 2]],
    cancel: &Cancel,
) -> Result<HashMap<[u32; 2], FormRead>, LayoutError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let per = ids.len().div_ceil(threads.clamp(1, ids.len())).max(1);
    let parts: Vec<Vec<([u32; 2], FormRead)>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (ids.chunks(per))
            .map(|part| {
                scope.spawn(move || {
                    let mut options = TreeOptions::default();
                    options.cancel = cancel.clone();
                    let mut out = Vec::with_capacity(part.len());
                    for &id in part {
                        if stopped(cancel) {
                            break;
                        }
                        out.push((id, read_one(document, id, &options)));
                    }
                    out
                })
            })
            .collect();
        (handles.into_iter())
            .map(|h| h.join().unwrap_or_default())
            .collect()
    });
    if stopped(cancel) {
        return Err(LayoutError::Canceled);
    }
    Ok(parts.into_iter().flatten().collect())
}

fn read_one(document: &ifpdf_model::Document, id: [u32; 2], options: &TreeOptions) -> FormRead {
    match form_piece_info(document, id, options) {
        Err(_) => FormRead {
            notes: vec![LayoutNote::FormUnread(id)],
            ..FormRead::default()
        },
        Ok(found) => {
            let mut read = match &found.tree {
                Some(tree) => read_tree(tree, id),
                None => FormRead::default(),
            };
            if found.warnings.iter().any(|w| w.code == "geometry.tree_cut") {
                read.notes.push(LayoutNote::Bound(Bound::Tree(id)));
            }
            read
        }
    }
}

/// The node behind a reference.
fn deref(mut node: &Raw) -> &Raw {
    // A reference's object is never a reference in a PDF; the bound keeps a malformed tree safe.
    for _ in 0..4 {
        match node {
            Raw::Object { node: inner, .. } => node = inner,
            _ => break,
        }
    }
    node
}

fn dict(node: &Raw) -> Option<&[(Vec<u8>, Raw)]> {
    match deref(node) {
        Raw::Dict(entries) => Some(entries),
        Raw::Stream { dict, .. } => Some(dict),
        _ => None,
    }
}

fn get<'a>(entries: &'a [(Vec<u8>, Raw)], key: &str) -> Option<&'a Raw> {
    (entries.iter())
        .find(|(k, _)| k.as_slice() == key.as_bytes())
        .map(|(_, v)| v)
}

/// The value at `path` of dictionaries.
fn dig<'a>(entries: &'a [(Vec<u8>, Raw)], path: &[&str]) -> Option<&'a Raw> {
    let (last, inner) = path.split_last()?;
    let mut at = entries;
    for key in inner {
        at = dict(get(at, key)?)?;
    }
    get(at, last)
}

/// The text of a string or a name, as written.
fn raw_text(node: &Raw) -> Option<String> {
    match deref(node) {
        Raw::String(bytes) => Some(ifpdf_info::text(bytes)),
        Raw::Name(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

/// Reads one form's `/PieceInfo` tree.
fn read_tree(tree: &Raw, form: [u32; 2]) -> FormRead {
    let mut read = FormRead::default();
    let Some(top) = dict(tree) else {
        return read;
    };
    let mut reader = Reader {
        form,
        notes: Vec::new(),
    };
    if let Some(value) = get(top, keys::LAYOUT) {
        read.data = true;
        match dict(value).and_then(|d| get(d, keys::DATA)).and_then(dict) {
            Some(private) => reader.classic(private, &mut read),
            None => reader.unread(Property::Data),
        }
    }
    if let Some(value) = get(top, keys::GRID) {
        read.data = true;
        let count = dict(value).and_then(|d| dig(d, &[keys::DATA, keys::COUNT]));
        let pair = count.and_then(|c| match deref(c) {
            Raw::Array(items) => match items.as_slice() {
                [Raw::Int(a), Raw::Int(d)] => {
                    let a = u32::try_from(*a).ok().filter(|v| *v > 0)?;
                    let d = u32::try_from(*d).ok().filter(|v| *v > 0)?;
                    Some([a, d])
                }
                _ => None,
            },
            _ => None,
        });
        match pair {
            Some(pair) => read.count = Some(pair),
            None => reader.unread(Property::GridCount),
        }
    }
    if let Some(value) = get(top, keys::LINK) {
        read.data = true;
        let address = dict(value).and_then(|d| dig(d, &[keys::DATA, keys::ADDRESS]));
        match address.and_then(raw_text).and_then(|a| file_name(&a)) {
            Some(name) => {
                read.properties.source_file = Some(reader.cut(name, Property::SourceFile));
            }
            None if address.is_some() => reader.unread(Property::SourceFile),
            None => {}
        }
    }
    read.notes = reader.notes;
    read
}

struct Reader {
    form: [u32; 2],
    notes: Vec<LayoutNote>,
}

impl Reader {
    fn unread(&mut self, property: Property) {
        self.notes.push(LayoutNote::PropertyUnread {
            form: self.form,
            property,
        });
    }

    /// `text` within [`MAX_TEXT`] bytes, cut at a character with a note.
    fn cut(&mut self, mut text: String, property: Property) -> String {
        if text.len() > MAX_TEXT {
            let mut end = MAX_TEXT;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            self.notes.push(LayoutNote::Bound(Bound::Text {
                form: self.form,
                property,
            }));
        }
        text
    }

    /// A text property: a string or a name; anything else a note.
    fn text(&mut self, node: Option<&Raw>, property: Property) -> Option<String> {
        let node = node?;
        match raw_text(node) {
            Some(text) => Some(self.cut(text, property)),
            None => {
                self.unread(property);
                None
            }
        }
    }

    fn integer(&mut self, node: Option<&Raw>, property: Property) -> Option<i64> {
        match deref(node?) {
            Raw::Int(value) => Some(*value),
            _ => {
                self.unread(property);
                None
            }
        }
    }

    /// An array of `N` typed numbers.
    fn numbers<const N: usize>(
        &mut self,
        node: Option<&Raw>,
        property: Property,
    ) -> Option<[Number; N]> {
        let node = node?;
        let read = match deref(node) {
            Raw::Array(items) if items.len() == N => (items.iter())
                .map(|item| {
                    let text = raw_text(item)?;
                    let value = typed_number(&text)?;
                    Some(Number { value, text })
                })
                .collect::<Option<Vec<Number>>>()
                .and_then(|v| <[Number; N]>::try_from(v).ok()),
            _ => None,
        };
        if read.is_none() {
            self.unread(property);
        }
        read
    }

    /// The tabular exports' data.
    fn classic(&mut self, private: &[(Vec<u8>, Raw)], read: &mut FormRead) {
        read.content = get(private, keys::CONTENT_FLAG).is_some();
        read.item = get(private, keys::ITEM).is_some();
        let p = &mut read.properties;
        p.content_name = self.text(
            dig(private, &[keys::PARAM, keys::PARAM_NAME]),
            Property::ContentName,
        );
        p.object_name = self.text(get(private, keys::OBJECT_NAME), Property::ObjectName);
        let Some(item) = get(private, keys::ITEM) else {
            return;
        };
        let Some(item) = dict(item) else {
            self.unread(Property::Data);
            return;
        };
        let trim = self.numbers::<2>(
            dig(item, &[keys::GRAPHIC, keys::TRIM_SIZE]),
            Property::TrimSize,
        );
        // Height, then width, mm.
        p.trim_size = trim.map(|[h, w]| [w.value * PER_MM, h.value * PER_MM]);
        p.margins = self.numbers::<4>(
            dig(item, &[keys::GRAPHIC, keys::MARGINS]),
            Property::Margins,
        );
        let station = |key: &str| dig(item, &[keys::EDITOR, keys::PROPERTIES, key]);
        p.name = self.text(station(keys::NAME), Property::Name);
        p.alias = self.text(station(keys::ALIAS), Property::Alias);
        p.die_shape = self.text(station(keys::DIE_SHAPE), Property::DieShape);
        p.page = self.integer(station(keys::PAGE), Property::Page);
        p.time_stamp = self.integer(station(keys::TIME_STAMP), Property::TimeStamp);
        p.bleed = match station(keys::BLEED).map(deref) {
            None => None,
            Some(Raw::Int(value)) => Some(Bleed::Raw(*value)),
            Some(node) => match raw_text(node).as_deref().and_then(typed_number) {
                Some(mm) => Some(Bleed::Mm(mm)),
                None => {
                    self.unread(Property::Bleed);
                    None
                }
            },
        };
    }
}

/// A node built, with what its parent needs to class it.
struct Built {
    node: Node,
    /// Item data on its outer form.
    item: bool,
}

struct Builder<'a> {
    flat: &'a Flattened<'a>,
    reads: &'a HashMap<[u32; 2], FormRead>,
    notes: &'a mut Vec<LayoutNote>,
}

impl Builder<'_> {
    /// The node of placement `k` at `depth` (the roots at 1).
    fn build(&mut self, k: usize, depth: usize) -> Built {
        let flat = self.flat;
        let Some(at) = flat.nodes.get(k) else {
            return Built {
                node: Node {
                    kind: Kind::Form,
                    name: None,
                    form: [0, 0],
                    placement: 0,
                    oc: Vec::new(),
                    matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                    corners: [[0.0; 2]; 4],
                    properties: None,
                    grid: None,
                    children: Vec::new(),
                },
                item: false,
            };
        };
        let reads = self.reads;
        let read = reads.get(&at.form);
        let item = read.is_some_and(|r| r.item);
        let mut content = read.is_some_and(|r| r.content);
        let mut properties = read.filter(|r| r.data).map(|r| r.properties.clone());
        let mut kids = at.children.as_slice();
        // Folding: an item whose only child carries the content flag takes its children.
        if let (true, [only]) = (item, kids) {
            let child = flat.nodes.get(*only);
            let child_read = child.and_then(|c| reads.get(&c.form));
            if let (Some(child), Some(child_read)) = (child, child_read.filter(|r| r.content)) {
                kids = child.children.as_slice();
                let p = properties.get_or_insert_with(Properties::default);
                let c = &child_read.properties;
                if p.content_name.is_none() {
                    p.content_name.clone_from(&c.content_name);
                }
                if p.source_file.is_none() {
                    p.source_file.clone_from(&c.source_file);
                }
                content = false;
            }
        }
        let mut children = Vec::new();
        if !kids.is_empty() {
            if depth >= MAX_DEPTH {
                let note = LayoutNote::Bound(Bound::Depth);
                if !self.notes.contains(&note) {
                    self.notes.push(note);
                }
            } else {
                children = kids.iter().map(|&c| self.build(c, depth + 1)).collect();
            }
        }
        let has_item_child = children.iter().any(|c| c.item);
        let count = read.and_then(|r| r.count);
        let grid = self.finish_children(&mut children, count, Some((at.form, at.placement)));
        let kind = if has_item_child {
            Kind::Group
        } else if item || content {
            Kind::Item
        } else {
            Kind::Form
        };
        let name = properties.as_ref().and_then(|p| name_of(kind, p));
        Built {
            node: Node {
                kind,
                name,
                form: at.form,
                placement: at.placement,
                oc: at.oc.to_vec(),
                matrix: at.matrix,
                corners: at.corners,
                properties,
                grid,
                children: children.into_iter().map(|b| b.node).collect(),
            },
            item,
        }
    }

    /// Sorts `children` into reading order and finds whether they are a grid's copies, classing
    /// them as copies when so; `count` is the node's grid data, `owner` the node (none: the
    /// roots, never a grid).
    fn finish_children(
        &mut self,
        children: &mut [Built],
        count: Option<[u32; 2]>,
        owner: Option<([u32; 2], usize)>,
    ) -> Option<Grid> {
        children.sort_by_key(|b| reading_key(&b.node));
        let owner = owner?;
        if children.len() < 2 {
            return None;
        }
        let first = children.first().map(|b| b.node.form);
        let one_form = children.iter().all(|b| Some(b.node.form) == first);
        let content_name =
            |b: &Built| (b.node.properties.as_ref()).and_then(|p| p.content_name.clone());
        let first_name = children.first().and_then(content_name);
        let one_content = first_name.is_some()
            && children
                .iter()
                .all(|b| b.item && content_name(b) == first_name);
        if !one_form && !one_content {
            return None;
        }
        let copies = u32::try_from(children.len()).unwrap_or(u32::MAX);
        let mut grid = Grid {
            across: None,
            down: None,
            copies,
        };
        if let Some([across, down]) = lattice(children.iter().map(|b| &b.node)) {
            grid.across = Some(across);
            grid.down = Some(down);
        }
        match count {
            Some([a, d]) if u64::from(a) * u64::from(d) == u64::from(copies) => {
                grid.across = Some(a);
                grid.down = Some(d);
            }
            Some(_) => self.notes.push(LayoutNote::PropertyUnread {
                form: owner.0,
                property: Property::GridCount,
            }),
            None => {}
        }
        for child in children.iter_mut() {
            child.node.kind = Kind::Copy;
            child.node.name = (child.node.properties.as_ref()).and_then(|p| name_of(Kind::Copy, p));
        }
        Some(grid)
    }
}

/// The name the data gives a node of `kind`.
fn name_of(kind: Kind, p: &Properties) -> Option<String> {
    let object = if kind == Kind::Group {
        p.object_name.clone()
    } else {
        None
    };
    object
        .or_else(|| p.name.clone())
        .or_else(|| p.alias.clone())
        .or_else(|| p.content_name.clone())
}

/// A value in steps of 0.01 pt.
fn steps(value: f64) -> i64 {
    (value * STEPS_PER_POINT).round() as i64
}

/// Reading order: the box's top, down the page; then its left; then the form and placement.
fn reading_key(node: &Node) -> (i64, i64, [u32; 2], usize) {
    let [left, _, _, top] = node.bounds();
    (-steps(top), steps(left), node.form, node.placement)
}

/// `[across, down]` when the boxes' lower-left corners form a full lattice.
fn lattice<'a>(nodes: impl Iterator<Item = &'a Node>) -> Option<[u32; 2]> {
    let corners: Vec<(i64, i64)> = nodes
        .map(|n| {
            let [l, b, _, _] = n.bounds();
            (steps(l), steps(b))
        })
        .collect();
    let xs: HashSet<i64> = corners.iter().map(|c| c.0).collect();
    let ys: HashSet<i64> = corners.iter().map(|c| c.1).collect();
    let pairs: HashSet<(i64, i64)> = corners.iter().copied().collect();
    let full =
        xs.len().checked_mul(ys.len()) == Some(corners.len()) && pairs.len() == corners.len();
    full.then(|| {
        let across = u32::try_from(xs.len()).unwrap_or(u32::MAX);
        let down = u32::try_from(ys.len()).unwrap_or(u32::MAX);
        [across, down]
    })
}

/// A placement of a form: the form and the index of its placement, as [`Node::form`] and
/// [`Node::placement`].
pub type Placed = ([u32; 2], usize);

/// The repeats of a page: one thing laid on a grid, as the labels of a sheet are ([`repeats`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Repeats {
    /// By the area their copies take, the largest first.
    pub repeats: Vec<Repeat>,
    /// The closed copies: those of a repeat with both its rows and its columns, whose copies together cover
    /// a quarter or more of what they stand in. What is inside such a copy is the same in each, so a tree of
    /// the page shows nothing under it, and what leads to a form inside leads to the copy. Copies of a small
    /// thing, as an icon twice side by side in a label, stay open. This is the one test of a closed copy.
    pub closed: HashMap<Placed, Place>,
}

/// Where a copy stands among the copies of its repeat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// From 0, in reading order.
    pub at: usize,
    pub of: usize,
}

/// One thing laid on a grid, or several that lie over each other at each place, as a die line and the
/// design under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Repeat {
    /// Both or neither: by a full lattice, or by the file's own count of its copies.
    pub across: Option<u32>,
    pub down: Option<u32>,
    /// The copies of each of the things; the first, of the largest copies, stands for the repeat.
    pub sets: Vec<Copies>,
    /// The copy of another repeat it lies in: the index of that one and the place of the copy.
    pub inside: Option<(usize, usize)>,
}

/// The copies of one thing.
#[derive(Clone, Debug, PartialEq)]
pub struct Copies {
    /// In reading order.
    pub copies: Vec<Placed>,
    /// The size of a copy's box, points ([`Node::size`]).
    pub size: [f64; 2],
    /// The box around them all: left, bottom, right, top.
    pub around: [f64; 4],
    /// From one copy to the next across and down, between the lower left corners of their boxes, points
    /// along the axes of the page; none for one column or one row, or without a full lattice.
    pub step: [Option<Spread>; 2],
    /// Between the facing sides of two neighbors' boxes; below 0 they overlap.
    pub gap: [Option<Spread>; 2],
}

/// The least and the greatest of the distances along an axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread {
    pub least: f64,
    pub greatest: f64,
}

impl Spread {
    /// The one distance, where all are the same but for the rounding of the file's numbers.
    pub fn even(self) -> Option<f64> {
        (self.greatest - self.least <= SAME).then_some(self.least)
    }

    fn with(spread: Option<Spread>, value: f64) -> Option<Spread> {
        let Spread { least, greatest } = spread.unwrap_or(Spread {
            least: value,
            greatest: value,
        });
        Some(Spread {
            least: least.min(value),
            greatest: greatest.max(value),
        })
    }
}

/// Two distances this near are one: twice the rounding of [`STEPS_PER_POINT`].
const SAME: f64 = 0.02 + 1e-9;

/// The repeats of the page of `layout`: every grid of it, and among the placements of the page itself and
/// of every form that is no grid, each thing whose copies make a full lattice. Those that lie over each
/// other, place by place, are one.
///
/// A copy is told by its content name; else by its form, or by a form of its own in `document` that is of one
/// size with the others and equal to them in all that is painted: the bytes of its content as they are stored,
/// its resources, and by the same rule the forms below it, whatever their object numbers. Two layers are never
/// equal. Without `document`, and past [`MAX_READ`], such forms are not told, so a repeat may be missing, but
/// none is wrong. Forms equal to the eye and written in another way are not told either: a page without a
/// repeat here may still be an imposition.
///
/// `page` is the box of the page that is printed, the effective trim box
/// (`ifpdf_info::Boxes::trim`): what the placements of the page itself stand in. Where it is not known,
/// the share they cover of it is not asked.
pub fn repeats(
    document: Option<&ifpdf_model::Document>,
    layout: &Layout,
    page: Option<[f64; 4]>,
    cancel: &Cancel,
) -> Result<Repeats, LayoutError> {
    repeats_within(document, layout, page, cancel, MAX_READ)
}

/// [`repeats`], `most` bytes read at most.
fn repeats_within(
    document: Option<&ifpdf_model::Document>,
    layout: &Layout,
    page: Option<[f64; 4]>,
    cancel: &Cancel,
    most: usize,
) -> Result<Repeats, LayoutError> {
    let mut found = Found {
        sets: Vec::new(),
        page,
        contents: Contents {
            document,
            most,
            ..Contents::default()
        },
    };
    let top = Around {
        copy: None,
        room: page,
    };
    found.walk(&layout.roots, None, top, cancel)?;
    let groups = found.joined(cancel)?;
    Ok(found.repeats(groups))
}

/// The least share of what they stand in that the copies of a closed repeat cover together.
///
const NOTABLE: f64 = 0.25;

/// What the forms of a level of the tree stand in.
#[derive(Clone, Copy, Default)]
struct Around {
    /// The nearest copy around them: its set and its place.
    copy: Option<(usize, usize)>,
    /// The box of the form around them, cut to the page's, or the page's; none where it is not known.
    room: Option<[f64; 4]>,
}

/// The part of `own` inside `other`; without an area where they do not meet.
fn cut(own: [f64; 4], other: [f64; 4]) -> [f64; 4] {
    [
        own[0].max(other[0]),
        own[1].max(other[1]),
        own[2].min(other[2]),
        own[3].min(other[3]),
    ]
}

/// The copies of one thing as they are found.
struct Set<'a> {
    nodes: Vec<&'a Node>,
    boxes: Vec<[f64; 4]>,
    /// Across and down.
    grid: Option<[u32; 2]>,
    /// Whether the boxes make a full lattice, so that they stand row by row.
    lattice: bool,
    within: Around,
}

impl Set<'_> {
    /// The area of its first copy.
    fn area(&self) -> f64 {
        self.boxes.first().copied().map_or(0.0, area)
    }

    fn whole(&self) -> f64 {
        self.boxes.iter().copied().map(area).sum()
    }

    /// Whether its copies are closed ([`Repeats::closed`]).
    fn closes(&self) -> bool {
        let covers = |room: [f64; 4]| {
            let copies = self.boxes.iter().map(|own| area(cut(*own, room)));
            copies.sum::<f64>() >= NOTABLE * area(room)
        };
        let room = self.within.room.filter(|room| area(*room) > 0.0);
        self.grid.is_some() && room.is_none_or(covers)
    }

    /// Whether it lies over `other`: as many rows and columns, each copy as far from the one at its place
    /// as the first, and their boxes overlapping.
    fn over(&self, other: &Set<'_>) -> bool {
        let by = |at: usize| {
            let (own, their) = (self.boxes.get(at)?, other.boxes.get(at)?);
            Some([own[0] - their[0], own[1] - their[1]])
        };
        let Some(first) = by(0) else {
            return false;
        };
        let near = |at: usize| {
            by(at).is_some_and(|by| {
                by.iter()
                    .zip(&first)
                    .all(|(by, first)| (by - first).abs() <= SAME)
            })
        };
        self.grid == other.grid
            && self.boxes.len() == other.boxes.len()
            && (self.boxes.iter().zip(&other.boxes)).all(|(own, their)| overlap(*own, *their))
            && (0..self.boxes.len()).all(near)
    }

    fn copies(&self) -> Copies {
        let (mut step, mut gap) = ([None; 2], [None; 2]);
        let across = self
            .grid
            .filter(|_| self.lattice)
            .map_or(0, |grid| grid[0] as usize);
        for (at, own) in self.boxes.iter().enumerate().filter(|_| across > 0) {
            // The one to the left, in its row, and the one above.
            let left = (at % across > 0).then(|| self.boxes.get(at - 1)).flatten();
            let above = at.checked_sub(across).and_then(|at| self.boxes.get(at));
            if let Some(left) = left {
                step[0] = Spread::with(step[0], own[0] - left[0]);
                gap[0] = Spread::with(gap[0], own[0] - left[2]);
            }
            if let Some(above) = above {
                step[1] = Spread::with(step[1], above[1] - own[1]);
                gap[1] = Spread::with(gap[1], above[1] - own[3]);
            }
        }
        Copies {
            copies: self.nodes.iter().map(|node| placed(node)).collect(),
            size: self.nodes.first().map_or([0.0; 2], |node| node.size()),
            around: (self.boxes.iter().copied())
                .reduce(|[x0, y0, x1, y1], [l, b, r, t]| {
                    [x0.min(l), y0.min(b), x1.max(r), y1.max(t)]
                })
                .unwrap_or_default(),
            step,
            gap,
        }
    }
}

fn placed(node: &Node) -> Placed {
    (node.form, node.placement)
}

fn area([left, bottom, right, top]: [f64; 4]) -> f64 {
    (right - left).max(0.0) * (top - bottom).max(0.0)
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// The most cells one box is looked for in ([`Found::joined`]).
const MOST_CELLS: f64 = 4096.0;

/// How many forms lie in `node`.
fn inside(node: &Node) -> usize {
    (node.children.iter()).map(|child| 1 + inside(child)).sum()
}

/// What forms are compared by, the cheap first ([`Contents::equal`]).
#[derive(Clone, Copy)]
enum Sign {
    Length,
    Bytes,
    All,
}

/// An object as it is compared with others ([`Contents`]).
#[derive(Clone, Copy)]
struct Told {
    /// Equal for equal objects.
    whole: u32,
    /// The same without the `/Matrix` of a stream's dictionary: a form of its own may be turned by it, as one
    /// form is by where it is placed.
    unplaced: u32,
    by: By,
}

/// What a reference to an object stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    /// What is in it.
    Content,
    /// The object itself: a layer is the one the file turns on and off by this object, and a page is its own.
    Itself,
    /// The object itself, for something in it leads back: shared resources that list the very forms that use
    /// them. Whoever refers to such an object does so too, whichever of them is read first.
    Round,
}

/// A stream read and the number of its bytes.
type StreamRead = (Arc<Parsed>, u32);

/// Which forms of a page are equal ([`repeats`]): each object read gets a number, the same for equal ones.
/// Equal is exact, not by a hash, and each object is read once.
#[derive(Default)]
struct Contents<'a> {
    document: Option<&'a ifpdf_model::Document>,
    /// The forms looked at, for the length of their streams; none for what is no stream.
    forms: HashMap<[u32; 2], Option<Arc<Parsed>>>,
    /// The streams read, by the length and a hash of their bytes, and the number of each object's.
    streams: HashMap<(usize, u64), Vec<StreamRead>>,
    stream_of: HashMap<ObjId, u32>,
    values: HashMap<Vec<u8>, u32>,
    /// None while the object is being read.
    told: HashMap<ObjId, Option<Told>>,
    /// The bytes read, and the most of them.
    spent: usize,
    most: usize,
}

/// What a stream's dictionary says of the file and not of what is painted; `/Length` is that of the bytes.
const KEPT_BESIDE: [&[u8]; 7] = [
    b"Length",
    b"PieceInfo",
    b"Metadata",
    b"LastModified",
    b"Name",
    b"StructParent",
    b"StructParents",
];

fn stream_of(parsed: &Parsed) -> Option<&ifpdf_model::Stream> {
    match &parsed.body {
        Body::Stream(stream) => Some(stream),
        Body::Object(_) => None,
    }
}

impl Contents<'_> {
    /// Of each of `nodes`, all in one form or on the page, that is `free`: what it has in common with its
    /// equals, where another form than its own is among them. The cheap signs first: the size, the length of
    /// the content, its bytes, then all else. Where the bound is met, none at all: of the equal ones some
    /// would be missing, and those left could make a grid that is not there.
    fn equal(
        &mut self,
        nodes: &[Node],
        free: &[bool],
        cancel: &Cancel,
    ) -> Result<Vec<Option<(usize, usize)>>, LayoutError> {
        let none = || Ok(vec![None; nodes.len()]);
        if self.document.is_none() || self.over() {
            return none();
        }
        let mut keys = of_one_size(nodes, free);
        several(nodes, &mut keys);
        for sign in [Sign::Length, Sign::Bytes, Sign::All] {
            for (key, node) in keys.iter_mut().zip(nodes) {
                let Some((size, _)) = *key else { continue };
                if stopped(cancel) {
                    return Err(LayoutError::Canceled);
                }
                *key = self.sign(node.form, sign).map(|sign| (size, sign));
                if self.over() {
                    return none();
                }
            }
            several(nodes, &mut keys);
        }
        Ok(keys)
    }

    fn sign(&mut self, form: [u32; 2], sign: Sign) -> Option<usize> {
        let parsed = self.form(form)?;
        let number = match sign {
            Sign::Length => return Some(stream_of(&parsed)?.data.len()),
            Sign::Bytes => self.stream(number_of(form)?, &parsed)?,
            Sign::All => self.object(number_of(form)?, 0)?.unplaced,
        };
        usize::try_from(number).ok()
    }

    fn over(&self) -> bool {
        self.spent > self.most
    }

    fn form(&mut self, form: [u32; 2]) -> Option<Arc<Parsed>> {
        if let Some(known) = self.forms.get(&form) {
            return known.clone();
        }
        let read = number_of(form).and_then(|id| self.document?.get(id).ok().flatten());
        let read = read.filter(|parsed| stream_of(parsed).is_some());
        self.forms.insert(form, read.clone());
        read
    }

    /// The number of the bytes of the stream `parsed`, as they are stored; none past the bound.
    fn stream(&mut self, id: ObjId, parsed: &Arc<Parsed>) -> Option<u32> {
        if let Some(known) = self.stream_of.get(&id) {
            return Some(*known);
        }
        let data: &[u8] = &stream_of(parsed)?.data;
        self.spent = self.spent.saturating_add(data.len());
        if self.over() {
            return None;
        }
        let next = u32::try_from(self.stream_of.len()).ok()?;
        let same = (self.streams).entry((data.len(), mixed(data))).or_default();
        let spent = &mut self.spent;
        let equal = |(own, _): &&StreamRead| {
            let equal = stream_of(own).is_some_and(|own| *own.data == *data);
            // Different ones of one hash are read again and again: that counts too.
            *spent = spent.saturating_add(if equal { 0 } else { data.len() });
            equal
        };
        let number = match same.iter().find(equal) {
            Some((_, number)) => *number,
            None => {
                same.push((parsed.clone(), next));
                next
            }
        };
        self.stream_of.insert(id, number);
        Some(number)
    }

    /// The number of `value`, as [`Contents::value`] writes it.
    fn number(&mut self, value: Vec<u8>) -> u32 {
        self.spent = self.spent.saturating_add(value.len());
        let next = u32::try_from(self.values.len()).unwrap_or(u32::MAX);
        *self.values.entry(value).or_insert(next)
    }

    /// The object `id`, `level` levels down; none while it is being read, and past the bound.
    fn object(&mut self, id: ObjId, level: usize) -> Option<Told> {
        if let Some(known) = self.told.get(&id) {
            return *known;
        }
        if self.over() {
            return None;
        }
        self.told.insert(id, None);
        let form = self.forms.get(&[id.num, u32::from(id.r#gen)]).cloned();
        let parsed = form.flatten().or_else(|| self.document?.get(id).ok()?);
        let mut round = false;
        let told = match parsed.as_ref().map(|parsed| &parsed.body) {
            Some(Body::Stream(stream)) => {
                let bytes = self.stream(id, parsed.as_ref()?)?;
                let mut own = vec![b'S'];
                own.extend(bytes.to_le_bytes());
                own.extend(self.pairs(&stream.dict, &KEPT_BESIDE, level, &mut round));
                let unplaced = self.number(own);
                let whole = match stream.dict.get(b"Matrix") {
                    Some(matrix) => {
                        let mut own = vec![b'M'];
                        own.extend(unplaced.to_le_bytes());
                        self.value(matrix, level + 1, &mut own, &mut round);
                        self.number(own)
                    }
                    None => unplaced,
                };
                Some((whole, unplaced))
            }
            Some(Body::Object(object)) if !lasting(object) => {
                let mut own = Vec::new();
                self.value(object, level + 1, &mut own, &mut round);
                let whole = match own.first_chunk::<5>() {
                    // An array or a dictionary has its number, the same as one that stands in its place.
                    Some([b'c', number @ ..]) if own.len() == 5 => u32::from_le_bytes(*number),
                    _ => self.number(own),
                };
                Some((whole, whole))
            }
            _ => None,
        };
        let told = match told {
            Some((whole, unplaced)) => Told {
                whole,
                unplaced,
                by: if round { By::Round } else { By::Content },
            },
            // A layer, a page, or what cannot be read.
            None => Told {
                whole: 0,
                unplaced: 0,
                by: By::Itself,
            },
        };
        self.told.insert(id, Some(told));
        Some(told)
    }

    /// Writes `value` so that equal ones are written alike, each array and dictionary in it by its number.
    /// `round`: something in it leads back to what is being read.
    fn value(&mut self, value: &Object, level: usize, out: &mut Vec<u8>, round: &mut bool) {
        if level > MAX_LEVELS {
            self.spent = usize::MAX;
        }
        if self.over() {
            return;
        }
        let mut text = |kind: u8, bytes: &[u8]| {
            out.push(kind);
            out.extend(bytes.len().to_le_bytes());
            out.extend(bytes);
        };
        match value {
            Object::Null => out.push(b'n'),
            Object::Bool(on) => out.push(if *on { b't' } else { b'f' }),
            Object::Int(number) => {
                out.push(b'i');
                out.extend(number.to_le_bytes());
            }
            Object::Real(number) => {
                let number = number.value();
                // 1.0 is 1; beyond the numbers a real has exactly, it is not asked.
                if number.fract() == 0.0 && number.abs() < 9e15 {
                    out.push(b'i');
                    out.extend((number as i64).to_le_bytes());
                } else {
                    out.push(b'r');
                    out.extend(number.to_bits().to_le_bytes());
                }
            }
            Object::Str(bytes) => text(b's', bytes),
            Object::Name(name) => text(b'/', name.as_bytes()),
            Object::Array(items) => {
                let mut own = vec![b'['];
                for item in items {
                    self.value(item, level + 1, &mut own, round);
                }
                let number = self.number(own);
                out.push(b'c');
                out.extend(number.to_le_bytes());
            }
            Object::Dict(dict) => {
                let own = self.pairs(dict, &[], level, round);
                let number = self.number(own);
                out.push(b'c');
                out.extend(number.to_le_bytes());
            }
            Object::Ref(id) => {
                let told = self.object(*id, level + 1);
                *round |= told.is_none_or(|told| told.by == By::Round);
                match told.filter(|told| told.by == By::Content) {
                    Some(told) => {
                        out.push(b'c');
                        out.extend(told.whole.to_le_bytes());
                    }
                    None => {
                        out.push(b'o');
                        out.extend(id.num.to_le_bytes());
                        out.extend(id.r#gen.to_le_bytes());
                    }
                }
            }
        }
    }

    /// The entries of `dict` but `beside`, in the order of their names; one that is null is none
    /// (ISO 32000-2, 7.3.7). A stream's `/Matrix` is left out too: [`Told::unplaced`].
    fn pairs(&mut self, dict: &Dict, beside: &[&[u8]], level: usize, round: &mut bool) -> Vec<u8> {
        let placed = |name: &[u8]| !beside.is_empty() && name == b"Matrix";
        let mut pairs: Vec<(&[u8], &Object)> = (dict.iter())
            .map(|(name, value)| (name.as_bytes(), value))
            .filter(|(name, value)| {
                !beside.contains(name) && !placed(name) && !matches!(value, Object::Null)
            })
            .collect();
        pairs.sort_by_key(|(name, _)| *name);
        let mut own = vec![b'<'];
        for (name, value) in pairs {
            own.extend(name.len().to_le_bytes());
            own.extend(name);
            self.value(value, level + 1, &mut own, round);
        }
        own
    }
}

/// A hash of `data` that only parts most of what differs: the equal are compared. Eight bytes at a time, for
/// a page has tens of megabytes of it.
fn mixed(data: &[u8]) -> u64 {
    const ODD: u64 = 0x9e37_79b9_7f4a_7c15;
    let (words, rest) = data.as_chunks::<8>();
    let add = |hash: u64, word: u64| (hash.rotate_left(23) ^ word).wrapping_mul(ODD);
    let hash = (words.iter()).fold(0, |hash, word| add(hash, u64::from_le_bytes(*word)));
    rest.iter()
        .fold(hash, |hash, byte| add(hash, u64::from(*byte)))
}

fn number_of([number, generation]: [u32; 2]) -> Option<ObjId> {
    Some(ObjId::new(number, u16::try_from(generation).ok()?))
}

/// Whether `object` is told by its place in the file and not by what it says: a layer, which the file turns on
/// and off by its object, and a page or a part of the page tree, which leads to all the others.
fn lasting(object: &Object) -> bool {
    let kind = object.as_dict().and_then(|dict| dict.get(b"Type"));
    let lasting: [&[u8]; 4] = [b"OCG", b"Page", b"Pages", b"Catalog"];
    kind.and_then(Object::as_name)
        .is_some_and(|kind| lasting.contains(&kind))
}

/// Of each of `nodes` that is `free` the number of its size on the page, so that those turned on their side
/// stand apart from the others: a sheet has them beside its grid. Two next to each other in the order of the sizes,
/// and no further apart than two distances that are one ([`SAME`]), have the same. Not by rounding, which
/// would part two that lie on the two sides of a step.
fn of_one_size(nodes: &[Node], free: &[bool]) -> Vec<Option<(usize, usize)>> {
    let mut order: Vec<(usize, [f64; 2], usize)> = (nodes.iter().zip(free).enumerate())
        .filter(|(_, (_, free))| **free)
        .map(|(at, (node, _))| {
            let [left, bottom, right, top] = node.bounds();
            (0, [right - left, top - bottom], at)
        })
        .collect();
    for side in [|size: [f64; 2]| size[0], |size: [f64; 2]| size[1]] {
        order.sort_by(|a, b| a.0.cmp(&b.0).then(side(a.1).total_cmp(&side(b.1))));
        let (mut run, mut last) = (0, None);
        for entry in &mut order {
            let here = (entry.0, side(entry.1));
            let apart = |(run, value): (usize, f64)| run != here.0 || here.1 - value > SAME;
            run += usize::from(last.is_some_and(apart));
            last = Some(here);
            entry.0 = run;
        }
    }
    let mut keys = vec![None; nodes.len()];
    for (run, _, at) in order {
        if let Some(key) = keys.get_mut(at) {
            *key = Some((run, 0));
        }
    }
    keys
}

/// Leaves of `keys`, one for each of `nodes`, those that two different forms have.
fn several(nodes: &[Node], keys: &mut [Option<(usize, usize)>]) {
    let mut first: HashMap<(usize, usize), ([u32; 2], bool)> = HashMap::new();
    for (key, node) in keys.iter().zip(nodes) {
        if let Some(key) = key {
            let (form, several) = first.entry(*key).or_insert((node.form, false));
            *several |= *form != node.form;
        }
    }
    for key in keys {
        *key = key.filter(|key| first.get(key).is_some_and(|(_, several)| *several));
    }
}

/// The sets of copies in the order of the tree: one stands before those inside its copies.
struct Found<'a> {
    sets: Vec<Set<'a>>,
    page: Option<[f64; 4]>,
    contents: Contents<'a>,
}

impl<'a> Found<'a> {
    /// The sets among `nodes`, all the children of one node, `grid` theirs, and below them; `within` what
    /// is around them.
    fn walk(
        &mut self,
        nodes: &'a [Node],
        grid: Option<&Grid>,
        within: Around,
        cancel: &Cancel,
    ) -> Result<(), LayoutError> {
        if stopped(cancel) {
            return Err(LayoutError::Canceled);
        }
        let boxes: Vec<[f64; 4]> = nodes.iter().map(Node::bounds).collect();
        // Of each node the set and the place it takes in it.
        let mut copy_of: HashMap<usize, (usize, usize)> = HashMap::new();
        let mut add = |sets: &mut Vec<Set<'a>>, mut at: Vec<usize>, grid: Option<[u32; 2]>| {
            let of = |at: &usize| boxes.get(*at).copied().unwrap_or_default();
            let full = lattice(at.iter().filter_map(|at| nodes.get(*at)));
            if full.is_some() {
                at.sort_by_key(|at| (-steps(of(at)[1]), steps(of(at)[0])));
            }
            for (place, at) in at.iter().enumerate() {
                copy_of.insert(*at, (sets.len(), place));
            }
            sets.push(Set {
                boxes: at.iter().map(of).collect(),
                nodes: at.iter().filter_map(|at| nodes.get(*at)).collect(),
                grid,
                lattice: full.is_some() && full == grid,
                within,
            });
        };
        match grid {
            Some(grid) => {
                let counted = grid
                    .across
                    .zip(grid.down)
                    .map(|(across, down)| [across, down]);
                add(&mut self.sets, (0..nodes.len()).collect(), counted);
            }
            None => {
                let mut left = vec![true; nodes.len()];
                let name = |at: usize| {
                    let node = nodes.get(at)?;
                    let item = matches!(node.kind, Kind::Item | Kind::Group);
                    let properties = node.properties.as_ref().filter(|_| item);
                    properties?.content_name.as_deref()
                };
                let mut take = |sets: &mut Vec<Set<'a>>, left: &mut [bool], at: Vec<usize>| {
                    if let Some(full) = lattice(at.iter().filter_map(|at| nodes.get(*at))) {
                        for at in &at {
                            if let Some(left) = left.get_mut(*at) {
                                *left = false;
                            }
                        }
                        add(sets, at, Some(full));
                    }
                };
                for at in alike(nodes.len(), name) {
                    take(&mut self.sets, &mut left, at);
                }
                // Before the forms one by one: where a sheet has both, a form placed twice and its equal
                // placed twice are four copies.
                let equal = self.contents.equal(nodes, &left, cancel)?;
                for at in alike(nodes.len(), |at| equal.get(at).copied().flatten()) {
                    take(&mut self.sets, &mut left, at);
                }
                let form = |at: usize| {
                    let free = left.get(at).is_some_and(|left| *left);
                    nodes.get(at).filter(|_| free).map(|node| node.form)
                };
                for at in alike(nodes.len(), form) {
                    take(&mut self.sets, &mut left, at);
                }
            }
        }
        for (at, node) in nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.children.is_empty())
        {
            let own = node.bounds();
            let within = Around {
                copy: copy_of.get(&at).copied().or(within.copy),
                room: Some(self.page.map_or(own, |page| cut(own, page))),
            };
            self.walk(&node.children, node.grid.as_ref(), within, cancel)?;
        }
        Ok(())
    }

    /// The sets each of `set`'s copies lie in, from the nearest out.
    fn around(&self, set: usize) -> impl Iterator<Item = usize> {
        let up = |set: &usize| Some(self.sets.get(*set)?.within.copy?.0);
        std::iter::successors(up(&set), up)
    }

    /// The sets that are one repeat, each with its others: those that lie over each other, but for two of
    /// which one lies in a copy of the other. Each is compared with those its first copy meets alone: a
    /// page may have tens of thousands.
    fn joined(&self, cancel: &Cancel) -> Result<Vec<Vec<usize>>, LayoutError> {
        let mut of: Vec<usize> = (0..self.sets.len()).collect();
        let mut groups: Vec<Vec<usize>> = of.iter().map(|set| vec![*set]).collect();
        let mut order = of.clone();
        let area = |set: &usize| self.sets.get(*set).map_or(0.0, Set::area);
        order.sort_by(|a, b| area(b).total_cmp(&area(a)).then(a.cmp(b)));
        let mut cells: HashMap<(u32, i32, i64, i64), Vec<usize>> = HashMap::new();
        let mut levels: Vec<(u32, i32)> = Vec::new();
        for set in order {
            if stopped(cancel) {
                return Err(LayoutError::Canceled);
            }
            let Some(own) = self.sets.get(set).filter(|own| own.grid.is_some()) else {
                continue;
            };
            let Some(first) = own
                .boxes
                .first()
                .copied()
                .filter(|own| own.iter().all(|v| v.is_finite()))
            else {
                continue;
            };
            let across = own.grid.map_or(0, |grid| grid[0]);
            // The cells of a level it touches; none where it is too long for them.
            let touched = |level: i32| {
                let cell = |value: f64| (value / 2f64.powi(level)).floor();
                let [x0, y0, x1, y1] = first.map(cell);
                let fits = (x1 - x0 + 1.0) * (y1 - y0 + 1.0) <= MOST_CELLS;
                let columns = (x0 as i64..=x1 as i64).filter(move |_| fits);
                columns.flat_map(move |x| (y0 as i64..=y1 as i64).map(move |y| (x, y)))
            };
            // The cells of a level are as large as the longer side of the boxes kept there, so that each is in
            // four at most.
            let side = (first[2] - first[0]).max(first[3] - first[1]).max(1.0);
            let level = side.log2().ceil() as i32;
            let mut met = Vec::new();
            for (_, kept) in levels.iter().filter(|(of, _)| *of == across) {
                for (x, y) in touched(*kept) {
                    met.extend(
                        cells
                            .get(&(across, *kept, x, y))
                            .into_iter()
                            .flatten()
                            .copied(),
                    );
                }
            }
            met.sort_unstable();
            met.dedup();
            for other in met {
                let (Some(&a), Some(&b)) = (of.get(set), of.get(other)) else {
                    continue;
                };
                let apart = a != b && {
                    let lies = |sets: usize, group: usize| {
                        let sets = groups.get(sets).into_iter().flatten();
                        let mut around = sets.flat_map(|set| self.around(*set));
                        around.any(|around| of.get(around) == Some(&group))
                    };
                    !lies(a, b) && !lies(b, a)
                };
                if apart && self.sets.get(other).is_some_and(|other| own.over(other)) {
                    let moved = groups.get_mut(a).map(std::mem::take).unwrap_or_default();
                    for set in &moved {
                        if let Some(of) = of.get_mut(*set) {
                            *of = b;
                        }
                    }
                    if let Some(group) = groups.get_mut(b) {
                        group.extend(moved);
                    }
                }
            }
            if !levels.contains(&(across, level)) {
                levels.push((across, level));
            }
            for (x, y) in touched(level) {
                cells.entry((across, level, x, y)).or_default().push(set);
            }
        }
        groups.retain(|group| !group.is_empty());
        Ok(groups)
    }

    /// The `groups` of sets as the repeats of the page.
    fn repeats(&self, mut groups: Vec<Vec<usize>>) -> Repeats {
        let set = |set: &usize| self.sets.get(*set);
        for group in &mut groups {
            let key = |at: &usize| {
                let first = set(at).and_then(|set| set.nodes.first());
                (
                    set(at).map_or(0.0, Set::area),
                    first.map_or(0, |node| inside(node)),
                )
            };
            let mut keyed: Vec<_> = group.iter().map(|at| (key(at), *at)).collect();
            keyed.sort_by(|((a, m), i), ((b, n), j)| b.total_cmp(a).then(n.cmp(m)).then(i.cmp(j)));
            *group = keyed.into_iter().map(|(_, at)| at).collect();
        }
        let whole = |group: &Vec<usize>| group.first().and_then(set).map_or(0.0, Set::whole);
        groups.sort_by(|a, b| {
            whole(b)
                .total_cmp(&whole(a))
                .then(a.first().cmp(&b.first()))
        });
        let of: HashMap<usize, usize> = (groups.iter().enumerate())
            .flat_map(|(at, group)| group.iter().map(move |set| (*set, at)))
            .collect();
        let mut found = Repeats::default();
        for (at, group) in groups.iter().enumerate() {
            let grid = group.first().and_then(set).and_then(|set| set.grid);
            let around = |set: &Set<'_>| {
                let (around, place) = set.within.copy?;
                Some((*of.get(&around)?, place)).filter(|(around, _)| *around != at)
            };
            for set in group.iter().filter_map(set).filter(|set| set.closes()) {
                let places = set.nodes.iter().enumerate();
                found.closed.extend(places.map(|(at, node)| {
                    let of = set.nodes.len();
                    (placed(node), Place { at, of })
                }));
            }
            found.repeats.push(Repeat {
                across: grid.map(|grid| grid[0]),
                down: grid.map(|grid| grid[1]),
                sets: group.iter().filter_map(set).map(Set::copies).collect(),
                inside: group.iter().filter_map(set).find_map(around),
            });
        }
        // Repeats joined of several things may lie in each other, round: one of them stands by itself.
        for at in 0..found.repeats.len() {
            let up = |at: &usize| Some(found.repeats.get(*at)?.inside?.0);
            let mut around = std::iter::successors(up(&at), up).take(4 * MAX_DEPTH);
            if around.any(|around| around == at)
                && let Some(repeat) = found.repeats.get_mut(at)
            {
                repeat.inside = None;
            }
        }
        found
    }
}

/// The indexes up to `count` with the same key, two or more of each, in the order of the first.
fn alike<K: Eq + std::hash::Hash>(
    count: usize,
    key: impl Fn(usize) -> Option<K>,
) -> Vec<Vec<usize>> {
    let mut places: HashMap<K, usize> = HashMap::new();
    let mut all: Vec<Vec<usize>> = Vec::new();
    for at in 0..count {
        let Some(key) = key(at) else { continue };
        let place = *places.entry(key).or_insert(all.len());
        match all.get_mut(place) {
            Some(own) => own.push(at),
            None => all.push(vec![at]),
        }
    }
    all.retain(|own| own.len() > 1);
    all
}

#[cfg(test)]
mod tests {
    //! typed numbers.

    use super::*;

    #[test]
    fn t5_typed_numbers() {

        assert_eq!(typed_number("f#77.399994"), Some(77.399994));
        assert_eq!(typed_number("f#12.5"), Some(12.5));
        assert_eq!(typed_number("f#7."), Some(7.0));
        assert_eq!(typed_number("f#.625"), Some(0.625));
        assert_eq!(typed_number("f#-3.5"), Some(-3.5));
        assert_eq!(typed_number("f#+2"), Some(2.0));
        assert_eq!(typed_number("f#-2."), Some(-2.0));
        for refused in [
            "f#", "#9", "f9", "f#.", "f#1e5", "f#--1", "f#9.9.9", "", "f#-", "ff#1",
        ] {
            assert_eq!(typed_number(refused), None, "{refused:?}");
        }
    }

    /// where the forms of a page stand among its layers, and the layers named of a form.
    #[test]
    fn the_forms_by_their_layers() {
        use ifpdf_info::{FormOc, LayerData, State};

        let layer = |id: u32, print: State| LayerData {
            id: [id, 0],
            name: None,
            default: print,
            print,
            print_set: false,
            locked: false,
            counts: true,
            processing_step: None,
        };
        // The first is listed twice, so that an index here is no place in a list without repeats.
        let (on, off) = (State::On, State::Off);
        let listed = [layer(1, on), layer(1, on), layer(2, on), layer(3, off)];
        let entry = |membership: bool, layers: &[usize], printed: bool| FormOc {
            object: None,
            membership,
            layers: layers.to_vec(),
            printed: Some(printed),
            expression: false,
        };
        let group = |index: usize| entry(false, &[index], listed[index].print == on);
        let node = |placement: usize, oc: Vec<FormOc>, children: Vec<Node>| Node {
            kind: Kind::Form,
            name: None,
            form: [9, 0],
            placement,
            oc,
            matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            corners: [[0.0; 2]; 4],
            properties: None,
            grid: None,
            children,
        };
        let expression = FormOc {
            expression: true,
            ..entry(true, &[2], true)
        };
        let layout = Layout {
            roots: vec![
                node(0, vec![group(2)], Vec::new()),
                node(1, vec![entry(true, &[3], false)], Vec::new()),
                node(2, vec![entry(true, &[1, 2], true)], Vec::new()),
                node(3, Vec::new(), Vec::new()),
                // One layer, named twice.
                node(4, vec![entry(true, &[0, 1], true)], Vec::new()),
                // On a layer, with a form on another inside.
                node(
                    5,
                    vec![group(1)],
                    vec![node(6, vec![group(1), group(2)], Vec::new())],
                ),
                // On none, with a form on a layer inside; a group that is no layer names none.
                node(7, Vec::new(), vec![node(8, vec![group(3)], Vec::new())]),
                node(9, vec![entry(false, &[], true)], Vec::new()),
                // The innermost tells.
                node(10, vec![group(1), group(2)], Vec::new()),
                node(11, vec![entry(true, &[3], true)], Vec::new()),
                node(12, vec![expression], Vec::new()),
            ],
            ..Layout::default()
        };
        let groups = by_layer(&layout, &listed);
        let of = |id: u32| groups.layers.get(&[id, 0]).cloned().unwrap_or_default();
        assert_eq!(
            [of(1), of(2), of(3)],
            [vec![4, 5], vec![0, 8, 10], vec![1, 9]]
        );
        assert_eq!(groups.several, [2]);
        assert_eq!(groups.outside, [3, 6, 7]);

        let plain = |id: u32| OnLayer {
            layer: [id, 0],
            condition: false,
        };
        let condition = |id: u32| OnLayer {
            condition: true,
            ..plain(id)
        };
        let named = |root: usize| {
            let node = &layout.roots[root];
            [layers_on(node, &listed), layers_inside(node, &listed)]
        };
        assert_eq!(named(1), [vec![plain(3)], vec![]]);
        assert_eq!(named(2), [vec![plain(1), plain(2)], vec![]]);
        assert_eq!(named(4), [vec![plain(1)], vec![]]);
        assert_eq!(named(5), [vec![plain(1)], vec![plain(2)]]);
        assert_eq!(named(6), [vec![], vec![plain(3)]]);
        assert_eq!(named(8), [vec![plain(1), plain(2)], vec![]]);
        assert_eq!(named(9), [vec![condition(3)], vec![]], "shown as it is off");
        assert_eq!(named(10), [vec![condition(2)], vec![]], "an expression");
    }

    /// the repeats of a page and its closed copies, of plain forms.
    #[test]
    fn the_repeats_of_a_page() {
        // A form `w` by `h` with its lower left corner at `x`, `y`, and what is in it.
        fn at(form: u32, [x, y]: [f64; 2], [w, h]: [f64; 2], children: Vec<Node>) -> Node {
            Node {
                kind: Kind::Form,
                name: None,
                form: [form, 0],
                // Each placement by its place on the page: no two of one form stand on one spot here.
                placement: (x * 10.0) as usize * 10_000 + (y * 10.0) as usize,
                oc: Vec::new(),
                matrix: [1.0, 0.0, 0.0, 1.0, x, y],
                corners: [[x, y], [x + w, y], [x + w, y + h], [x, y + h]],
                properties: None,
                grid: None,
                children,
            }
        }
        // As the reading makes it: the children of one form are a grid.
        fn around(form: u32, children: Vec<Node>) -> Node {
            let copies = u32::try_from(children.len()).expect("a count");
            let full = lattice(children.iter());
            let children: Vec<Node> = (children.into_iter())
                .map(|node| Node {
                    kind: Kind::Copy,
                    ..node
                })
                .collect();
            let of = |side: usize| children.iter().map(move |node| node.bounds()[side]);
            let size = [2, 3].map(|side| of(side).fold(0.0, f64::max));
            let node = at(form, [0.0, 0.0], size, children);
            let (across, down) = (full.map(|full| full[0]), full.map(|full| full[1]));
            Node {
                grid: Some(Grid {
                    across,
                    down,
                    copies,
                }),
                ..node
            }
        }
        fn found_on(page: Option<[f64; 4]>, roots: Vec<Node>) -> Repeats {
            let layout = Layout {
                roots,
                ..Layout::default()
            };
            repeats(None, &layout, page, &Cancel::new()).expect("not canceled")
        }
        fn found(roots: Vec<Node>) -> Repeats {
            found_on(None, roots)
        }
        // The copies of `form`, `size` each, whose corners are at every `xs` and `ys`, the upper row first.
        fn grid(form: u32, xs: &[f64], ys: &[f64], size: [f64; 2]) -> Vec<Node> {
            let rows = ys.iter().rev();
            rows.flat_map(|y| xs.iter().map(|x| at(form, [*x, *y], size, Vec::new())))
                .collect()
        }
        // Each copy of every set is closed, with its place in its set and their number.
        let all_closed = |found: &Repeats| {
            let sets = found.repeats.iter().flat_map(|repeat| &repeat.sets);
            let each = sets.flat_map(|set| {
                let of = set.copies.len();
                (set.copies.iter().enumerate()).map(move |(at, copy)| (*copy, Place { at, of }))
            });
            each.collect::<HashMap<_, _>>() == found.closed
        };
        let grids = |found: &Repeats| -> Vec<(Option<u32>, Option<u32>, usize)> {
            let of = |repeat: &Repeat| (repeat.across, repeat.down, repeat.sets.len());
            found.repeats.iter().map(of).collect()
        };
        let even = |spread: Option<Spread>| spread.and_then(Spread::even).map(f64::round);

        // Even across, uneven down; the file's numbers are rounded.
        let sheet = found(vec![around(
            1,
            grid(2, &[0.0, 60.0, 120.01], &[0.0, 50.0, 110.0], [50.0, 40.0]),
        )]);
        assert_eq!(grids(&sheet), [(Some(3), Some(3), 1)]);
        assert!(all_closed(&sheet));
        let set = &sheet.repeats[0].sets[0];
        assert_eq!(
            [even(set.step[0]), even(set.gap[0])],
            [Some(60.0), Some(10.0)]
        );
        let spread = |least, greatest| Some(Spread { least, greatest });
        assert_eq!(
            [set.step[1], set.gap[1]],
            [spread(50.0, 60.0), spread(10.0, 20.0)]
        );

        // One row, straight on the page, of boxes that overlap.
        let row = found(grid(2, &[0.0, 45.0, 90.0], &[10.0], [50.0, 40.0]));
        assert_eq!(grids(&row), [(Some(3), Some(1), 1)]);
        let set = &row.repeats[0].sets[0];
        assert_eq!(
            [even(set.step[0]), even(set.gap[0])],
            [Some(45.0), Some(-5.0)]
        );
        assert_eq!([set.step[1], set.gap[1]], [None, None]);
        assert!(all_closed(&row));

        // No full lattice, and one artwork twice on one spot: repeats, and no copy of them closed.
        let mut steps = grid(2, &[0.0, 60.0], &[0.0, 50.0], [50.0, 40.0]);
        steps.pop();
        let mut spot = vec![at(3, [0.0, 0.0], [500.0, 700.0], Vec::new()); 2];
        spot[1].placement += 1;
        for open in [steps, spot] {
            let open = found(vec![around(1, open)]);
            assert_eq!(grids(&open), [(None, None, 1)]);
            assert!(open.closed.is_empty());
            assert_eq!(open.repeats[0].sets[0].step, [None, None]);
        }

        // Copies straight on the page beside a form placed twice at random.
        let mut page = grid(2, &[0.0, 60.0], &[0.0, 50.0], [50.0, 40.0]);
        page.push(at(4, [300.0, 300.0], [10.0, 10.0], Vec::new()));
        page.push(at(4, [420.0, 511.0], [10.0, 10.0], Vec::new()));
        let page = found(page);
        assert_eq!(grids(&page), [(Some(2), Some(2), 1)]);
        assert!(all_closed(&page));

        // One form that holds 28 labels and two marks: the marks are in no repeat.
        let (xs, ys) = (
            [0.0, 60.0, 120.0, 180.0],
            [0.0, 50.0, 100.0, 150.0, 200.0, 250.0, 300.0],
        );
        let mut labels = grid(2, &xs, &ys, [50.0, 40.0]);
        labels.push(at(5, [300.0, 400.0], [9.0, 9.0], Vec::new()));
        labels.push(at(5, [10.0, 420.0], [9.0, 9.0], Vec::new()));
        let labels = found(vec![at(1, [0.0, 0.0], [320.0, 430.0], labels)]);
        assert_eq!(grids(&labels), [(Some(4), Some(7), 1)]);
        assert!(all_closed(&labels));
        let first = labels.repeats[0].sets[0].copies[0];
        assert_eq!(labels.closed[&first], Place { at: 0, of: 28 });
        let upper_left = at(2, [0.0, 300.0], [50.0, 40.0], Vec::new());
        assert_eq!(first, placed(&upper_left), "in reading order");

        // A die line under a larger design, with a grid in each copy of the die line: one repeat, and that
        // grid in the copy at its place.
        let (xs, ys) = ([10.0, 110.0], [10.0, 110.0]);
        let mut die = grid(6, &xs, &ys, [80.0, 80.0]);
        for node in &mut die {
            let [x, y, _, _] = node.bounds();
            let dots = grid(8, &[x, x + 20.0, x + 40.0], &[y + 5.0], [18.0, 60.0]);
            node.grid = Some(Grid {
                across: Some(3),
                down: Some(1),
                copies: 3,
            });
            node.children = dots;
        }
        let design = grid(7, &[7.0, 107.0], &[7.0, 107.0], [86.0, 86.0]);
        let both = found(die.into_iter().chain(design).collect());
        assert_eq!(both.repeats[0].sets.len(), 2);
        let sizes: Vec<[f64; 2]> = both.repeats[0].sets.iter().map(|set| set.size).collect();
        assert_eq!(sizes, [[86.0, 86.0], [80.0, 80.0]], "named by the larger");
        assert_eq!(both.repeats.len(), 5);
        let mut under: Vec<_> = both.repeats[1..].iter().map(|dots| dots.inside).collect();
        under.sort_unstable();
        assert_eq!(under, [0, 1, 2, 3].map(|place| Some((0, place))));
        for dots in &both.repeats[1..] {
            let Some((_, place)) = dots.inside else {
                continue;
            };
            let (around, own) = (
                both.repeats[0].sets[1].copies[place],
                dots.sets[0].copies[0],
            );
            assert_eq!(
                around.1,
                own.1 - 50,
                "its first dot is at its corner, 5 over it"
            );
        }
        assert!(all_closed(&both));

        // Two blocks side by side of the same rows and columns are two repeats, the larger first.
        let mut blocks = grid(2, &[0.0, 60.0], &[0.0, 50.0], [40.0, 40.0]);
        blocks.extend(grid(3, &[200.0, 260.0], &[0.0, 50.0], [50.0, 40.0]));
        let blocks = found(blocks);
        assert_eq!(
            grids(&blocks),
            [(Some(2), Some(2), 1), (Some(2), Some(2), 1)]
        );
        assert_eq!(blocks.repeats[0].sets[0].copies[0].0, [3, 0]);
        assert!(all_closed(&blocks));

        // One icon twice side by side in a label is a repeat and stays open; two labels that fill the page,
        // in a form whose box goes far beyond it, close.
        let page = Some([0.0, 0.0, 600.0, 800.0]);
        let icons = grid(2, &[10.0, 40.0], &[10.0], [20.0, 20.0]);
        let icons = found_on(page, vec![at(1, [0.0, 0.0], [300.0, 200.0], icons)]);
        assert_eq!(grids(&icons), [(Some(2), Some(1), 1)]);
        assert!(icons.closed.is_empty());
        let halves = grid(2, &[0.0, 300.0], &[0.0], [300.0, 800.0]);
        let halves = found_on(page, vec![at(1, [0.0, 0.0], [5000.0, 5000.0], halves)]);
        assert_eq!(grids(&halves), [(Some(2), Some(1), 1)]);
        assert!(all_closed(&halves));
    }

    /// four forms of their own in a row, each with a graphics state, a layer and a form below
    /// it in objects of its own, are copies where they are equal. A difference in one of them leaves three.
    #[test]
    fn equal_forms_are_copies() {
        use ifpdf_view_document::testing::{form, objects_pages_pdf};

        struct Own {
            content: &'static str,
            state: &'static str,
            layer: u32,
            below: &'static str,
            matrix: &'static str,
        }
        const SAME: Own = Own {
            content: "/GS gs /OC /L BDC 0 0 1 rg 0 0 80 50 re f EMC /In Do",
            state: "<< /Type /ExtGState /CA 0.5 /ca .50 >>",
            layer: 3,
            below: "1 0 0 rg 9 9 20 20 re f",
            matrix: "",
        };
        // The layers are 3 and 4, alike but for their objects; of copy `k` the state is 5 + 3k, the form below
        // it the next, the copy itself the next.
        let sheet = |fourth: Own| {
            let layer = b"<< /Type /OCG /Name (White) >>".to_vec();
            let mut objects = vec![layer.clone(), layer];
            for (k, own) in [SAME, SAME, SAME, fourth].into_iter().enumerate() {
                let state = 5 + 3 * k;
                let resources = format!(
                    "<< /ExtGState << /GS {state} 0 R >> /Properties << /L {} 0 R >> \
                     /XObject << /In {} 0 R >> >>",
                    own.layer,
                    state + 1
                );
                objects.push(own.state.as_bytes().to_vec());
                objects.push(form("", "<< >>", own.below));
                let data = format!("/LastModified (D:2027010{k}) {}", own.matrix);
                objects.push(form(&data, &resources, own.content));
            }
            row(objects, [7, 10, 13, 16])
        };
        // The four of them side by side on a page, and over them the first once more, turned on its side.
        fn row(objects: Vec<Vec<u8>>, forms: [u32; 4]) -> Vec<u8> {
            let names = forms.map(|form| format!("/F{form} {form} 0 R")).join(" ");
            let drawn = forms.iter().enumerate();
            let drawn =
                drawn.map(|(k, form)| format!("q .25 0 0 .25 {} 0 cm /F{form} Do Q", 50 * k));
            let page = [
                String::new(),
                format!("<< /XObject << {names} >> >>"),
                drawn.collect::<Vec<_>>().join(" ")
                    + &format!(" q 0 .25 -.25 0 90 40 cm /F{} Do Q", forms[0]),
            ];
            let layers = "/OCProperties << /OCGs [3 0 R 4 0 R] /D << >> >>";
            objects_pages_pdf(layers, objects, &[page])
        }
        // The copies of each repeat of the page.
        let copies = |bytes: Vec<u8>, most: usize| -> Vec<Vec<u32>> {
            let limits = ifpdf_model::Limits::default();
            let document = ifpdf_model::Document::open(ifpdf_model::Bytes::from(bytes), &limits);
            let document = document.expect("the file opens");
            let mut request = ifpdf_info::Request::default();
            request.forms = true;
            let cancel = Cancel::new();
            let report = ifpdf_info::info_request(&document, &request, &cancel);
            let forms = report.expect("the census").data.forms.expect("the forms");
            let layout = read_layout(&document, &forms, 1, &cancel).expect("not canceled");
            let found = repeats_within(Some(&document), &layout, None, &cancel, most);
            let found = found.expect("not canceled").repeats;
            let forms = found.iter().map(|repeat| {
                let copies = repeat.sets.iter().flat_map(|set| &set.copies);
                copies.map(|(form, _)| form[0]).collect()
            });
            forms.collect()
        };

        let all = [vec![7, 10, 13, 16]];
        assert_eq!(copies(sheet(SAME), MAX_READ), all);
        let turned = Own {
            matrix: "/Matrix [-1 0 0 -1 200 100]",
            ..SAME
        };
        assert_eq!(copies(sheet(turned), MAX_READ), all, "turned by its matrix");
        let differs = [
            Own {
                content: "/GS gs /OC /L BDC 0 0 1 rg 0 0 80 60 re f EMC /In Do",
                ..SAME
            },
            Own {
                state: "<< /Type /ExtGState /CA 0.5 /ca .51 >>",
                ..SAME
            },
            Own { layer: 4, ..SAME },
            Own {
                below: "1 0 0 rg 9 9 20 21 re f",
                ..SAME
            },
        ];
        for (at, own) in differs.into_iter().enumerate() {
            let found = copies(sheet(own), MAX_READ);
            assert_eq!(found, [vec![7, 10, 13]], "difference {at}");
        }

        // Forms that share the resources they are themselves listed in lead back to themselves.
        let listed = b"<< /XObject << /A 4 0 R /B 5 0 R /C 6 0 R /D 7 0 R >> >>".to_vec();
        let mut objects = vec![listed];
        objects.extend([(); 4].map(|()| form("", "3 0 R", "0 0 80 50 re f")));
        assert_eq!(copies(row(objects, [4, 5, 6, 7]), MAX_READ), [[4, 5, 6, 7]]);

        // Past the bound none is told: three read and the fourth not are no row of three.
        let read = 3 * SAME.content.len() + 1;
        assert_eq!(copies(sheet(SAME), read), [[0; 0]; 0]);
    }
}
