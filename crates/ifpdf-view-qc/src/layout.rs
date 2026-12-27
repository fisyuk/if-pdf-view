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

use ifpdf_geometry::{Node as Raw, TreeOptions, form_piece_info};
use ifpdf_host::Cancel;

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
}
