//! The reader of ASCII DXF, by the published DXF reference: group code and value on two lines each;
//! HEADER, the LAYER and LTYPE tables, BLOCKS and ENTITIES. Inserts are expanded after their totals are
//! counted.

use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;

use super::{
    Arc, By, Color, Dashed, DxfDrawing, DxfError, DxfLayer, DxfNote, DxfPath, DxfUnit, LineGroup,
    Shown, Spline, Step,
};
use crate::line_types::{LineType, pattern};
use crate::names::{self, Key, Page, Text, code_page, folded, key, readable};
use ifpdf_view_shapes::flatten::Budget;
use ifpdf_view_shapes::model::{MAX_SEGMENTS, Point, ShapeError};

/// The most entities of a drawing, inserts expanded, each insert's instances among them.
const MAX_ENTITIES: usize = 1_000_000;
/// The deepest nesting of inserts.
const MAX_DEPTH: usize = 16;
/// The most characters of the name of a layer, a line type or a block (the reference, `$EXTNAMES`)
/// and, by the same bound, of an entity's type: an entity of a block takes them anew at every
/// insert, so one with no bound would hold the reading for minutes.
const MAX_NAME: usize = 255;
/// A bulge below this bends no step: read as a straight one (ours; a 10 mm step's sagitta
/// 5·10⁻⁶ mm). A subnormal bulge would put its circle's center at infinity, and the whole
/// drawing would be refused (`Coordinate`).
const MIN_BULGE: f64 = 1.0e-6;
/// A reduced ellipse sweep below this, of a raw sweep over π, is a whole turn whose 2π was written
/// rounded upward (ours).
const ROUNDED_TURN: f64 = 1.0e-4;
/// The start of a binary DXF (the reference, p. 259).
const BINARY_SENTINEL: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\x00";

/// A group code and its value, with the line of the code.
#[derive(Clone, Copy)]
struct Pair<'a> {
    code: i32,
    value: &'a [u8],
    line: usize,
}

impl Pair<'_> {
    fn is(&self, code: i32, value: &str) -> bool {
        self.code == code && self.value.eq_ignore_ascii_case(value.as_bytes())
    }

    fn text(&self) -> String {
        names::read(self.value, None)
    }

    fn num(&self) -> Result<f64, DxfError> {
        let broken = DxfError::Broken {
            line: self.line + 1,
        };
        let v: f64 = std::str::from_utf8(self.value)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(broken.clone())?;
        if v.is_finite() { Ok(v) } else { Err(broken) }
    }

    fn int(&self) -> Result<i64, DxfError> {
        std::str::from_utf8(self.value)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(DxfError::Broken {
                line: self.line + 1,
            })
    }

    /// The length of an element of a line type, or none: no value of a type refuses the drawing.
    fn length(&self) -> Option<f64> {
        self.num().ok()
    }

    /// The scale of line types: 1 where the value cannot be one.
    fn scale(&self) -> f64 {
        self.num().ok().filter(|scale| *scale > 0.0).unwrap_or(1.0)
    }

    /// The red, green and blue of a true color, blue its lowest byte; none when the value is no
    /// such number: the color number holds then.
    fn true_color(&self) -> Option<[u8; 3]> {
        match u32::try_from(self.int().ok()?).ok()?.to_be_bytes() {
            [0, rgb @ ..] => Some(rgb),
            _ => None,
        }
    }
}

/// A name within [`MAX_NAME`], an escape counted as the character it stands for.
fn bounded(name: String) -> Result<String, DxfError> {
    if name.len() > MAX_NAME && readable(&name).chars().count() > MAX_NAME {
        return Err(DxfError::TooLarge);
    }
    Ok(name)
}

/// The pairs of a file, comments (999) passed over.
struct Pairs<'a> {
    rest: &'a [u8],
    line: usize,
    back: Option<Pair<'a>>,
}

impl<'a> Pairs<'a> {
    fn next_line(&mut self) -> Option<&'a [u8]> {
        if self.rest.is_empty() {
            return None;
        }
        let (line, rest) = match self.rest.iter().position(|&b| b == b'\n') {
            Some(i) => (self.rest.get(..i)?, self.rest.get(i + 1..)?),
            None => (self.rest, &[][..]),
        };
        self.rest = rest;
        self.line += 1;
        Some(line.trim_ascii())
    }

    fn next(&mut self) -> Result<Option<Pair<'a>>, DxfError> {
        if let Some(p) = self.back.take() {
            return Ok(Some(p));
        }
        loop {
            let Some(code) = self.next_line() else {
                return Ok(None);
            };
            let line = self.line;
            let value = self.next_line().ok_or(DxfError::Broken { line })?;
            let code = std::str::from_utf8(code)
                .ok()
                .and_then(|s| s.parse::<i32>().ok())
                .ok_or(DxfError::Broken { line })?;
            if code != 999 {
                return Ok(Some(Pair { code, value, line }));
            }
        }
    }

    /// The next pair; the end of the file there is a file without its end.
    fn must(&mut self) -> Result<Pair<'a>, DxfError> {
        let line = self.line + 1;
        self.next()?.ok_or(DxfError::Broken { line })
    }

    fn push_back(&mut self, p: Pair<'a>) {
        self.back = Some(p);
    }
}

/// The number of a layer's or a line type's name, kept once: its place in [`Reader::names`].
type Name = Key<u32>;

impl Name {
    fn at(self) -> usize {
        self.0 as usize
    }
}

/// An entity's own layer, color and line type, as written, and what goes with the type
/// ([`Dashed`]).
#[derive(Clone, Copy)]
struct Common {
    layer: Name,
    color: Option<i64>,
    true_color: Option<[u8; 3]>,
    line_type: Option<Name>,
    type_scale: f64,
    corners: bool,
}

/// An entity as read, drawing units, in its own coordinates.
enum Ent {
    Line(Common, Point, Point),
    /// A circle or an arc in object coordinates: center, radius, the angles of an arc.
    Circle(Common, [f64; 3], Point, f64, Option<(f64, f64)>),
    /// Center, major axis end, ratio, parameters, extrusion.
    Ellipse(Common, Point, Point, f64, f64, f64, [f64; 3]),
    /// Vertices with their bulges, closed, the extrusion (none: a 3D polyline, world).
    Poly(Common, Vec<(Point, f64)>, bool, Option<[f64; 3]>),
    Spline(Common, Result<Spline, DxfNote>),
    Insert(Common, Insert),
    Skip(Common, String),
    /// An entity of paper space (group code 67 = 1: a border, a title block), not of the drawing.
    Paper,
}

struct Insert {
    name: String,
    at: Point,
    scale: Point,
    turn: f64,
    cols: usize,
    rows: usize,
    step: Point,
    ext: [f64; 3],
}

struct Block {
    base: Point,
    external: bool,
    ents: Vec<Ent>,
}

struct TableLayer {
    name: Text<'static>,
    frozen: bool,
    color: Option<i64>,
    true_color: Option<[u8; 3]>,
    line_type: Option<Text<'static>>,
}

/// An affine map: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy)]
struct Map {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Map {
    const ID: Map = Map {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    fn apply(&self, p: Point) -> Point {
        Point {
            x: self.a * p.x + self.c * p.y + self.e,
            y: self.b * p.x + self.d * p.y + self.f,
        }
    }

    fn vec(&self, v: Point) -> Point {
        Point {
            x: self.a * v.x + self.c * v.y,
            y: self.b * v.x + self.d * v.y,
        }
    }

    /// This map after `inner`.
    fn after(&self, inner: &Map) -> Map {
        let o = self.apply(Point {
            x: inner.e,
            y: inner.f,
        });
        let i = self.vec(Point {
            x: inner.a,
            y: inner.b,
        });
        let j = self.vec(Point {
            x: inner.c,
            y: inner.d,
        });
        Map {
            a: i.x,
            b: i.y,
            c: j.x,
            d: j.y,
            e: o.x,
            f: o.y,
        }
    }
}

/// The map from object coordinates of extrusion `n` to the world's (the reference, the
/// arbitrary axis algorithm), when `n` lies along ±z: +z as is, −z mirrors x. Else none.
fn ocs(n: [f64; 3]) -> Option<Map> {
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if !(l > 0.0 && l.is_finite()) {
        return None;
    }
    let [x, y, z] = [n[0] / l, n[1] / l, n[2] / l];
    if x.abs() >= 1.0e-9 || y.abs() >= 1.0e-9 {
        return None;
    }
    Some(if z > 0.0 {
        Map::ID
    } else {
        Map { a: -1.0, ..Map::ID }
    })
}

/// The sign of z of an extrusion along ±z, else none.
fn z_sign(n: [f64; 3]) -> Option<f64> {
    ocs(n).map(|m| m.a)
}

struct Reader {
    names: Vec<Text<'static>>,
    by_name: HashMap<Text<'static>, Name>,
    version: Option<String>,
    /// The code page of the names that are not UTF-8, and its name as written.
    page: Option<Page>,
    code_page: Option<String>,
    /// A name was read byte by byte.
    by_byte: bool,
    unit: Option<DxfUnit>,
    table: Vec<TableLayer>,
    /// Each LAYER table name's entry, and each ASCII-uppercased name's first entry.
    table_exact: HashMap<Text<'static>, usize>,
    table_folded: HashMap<Text<'static>, usize>,
    /// The LTYPE table; each ASCII-uppercased name's first entry, none where it cannot be read.
    line_types: Vec<LineType>,
    type_by_name: HashMap<Text<'static>, Option<usize>>,
    /// `$LTSCALE`.
    type_scale: f64,
    blocks: Vec<Block>,
    block_by_name: HashMap<Text<'static>, usize>,
    block_names: Vec<Text<'static>>,
    model: Vec<Ent>,
    /// Entities and segments read, before expanding.
    read_ents: usize,
    read_segs: usize,
    /// LAYER table entries read, bounded as entities are.
    read_layers: usize,
    /// LTYPE table entries and their elements read, bounded as entities are.
    read_types: usize,
    /// BLOCK entries read, bounded as entities are.
    read_blocks: usize,
}

const DEFAULT_EXT: [f64; 3] = [0.0, 0.0, 1.0];

pub(super) fn read(bytes: &[u8]) -> Result<DxfDrawing, DxfError> {
    if bytes.starts_with(BINARY_SENTINEL) {
        return Err(DxfError::Binary);
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut pairs = Pairs {
        rest: bytes,
        line: 0,
        back: None,
    };
    match pairs.next() {
        Ok(Some(p)) if p.is(0, "SECTION") => pairs.push_back(p),
        _ => return Err(DxfError::NotDxf),
    }
    let mut r = Reader {
        names: Vec::new(),
        by_name: HashMap::new(),
        version: None,
        page: None,
        code_page: None,
        by_byte: false,
        unit: None,
        table: Vec::new(),
        table_exact: HashMap::new(),
        table_folded: HashMap::new(),
        line_types: Vec::new(),
        type_by_name: HashMap::new(),
        type_scale: 1.0,
        blocks: Vec::new(),
        block_by_name: HashMap::new(),
        block_names: Vec::new(),
        model: Vec::new(),
        read_ents: 0,
        read_segs: 0,
        read_layers: 0,
        read_types: 0,
        read_blocks: 0,
    };
    loop {
        let p = pairs.must()?;
        if p.is(0, "EOF") {
            break;
        }
        if !p.is(0, "SECTION") {
            continue;
        }
        let name = pairs.must()?;
        if name.code != 2 {
            pairs.push_back(name);
            continue;
        }
        if name.is(2, "HEADER") {
            r.header(&mut pairs)?;
        } else if name.is(2, "TABLES") {
            r.tables(&mut pairs)?;
        } else if name.is(2, "BLOCKS") {
            r.blocks(&mut pairs)?;
        } else if name.is(2, "ENTITIES") {
            let mut ents = Vec::new();
            r.entities(&mut pairs, &mut ents, "ENDSEC")?;
            r.model.extend(ents);
        } else {
            loop {
                if pairs.must()?.is(0, "ENDSEC") {
                    break;
                }
            }
        }
    }
    r.expand()
}

impl Reader {
    fn name(&mut self, s: &str) -> Name {
        if let Some(&n) = self.by_name.get(&key(s)) {
            return n;
        }
        let n = Key(u32::try_from(self.names.len()).unwrap_or(u32::MAX));
        self.names.push(key(s).owned());
        self.by_name.insert(key(s).owned(), n);
        n
    }

    /// The name of a layer, a line type or a block in the drawing's code page.
    fn named(&mut self, pair: &Pair) -> Result<String, DxfError> {
        bounded(names::decoded(pair.value, self.page).unwrap_or_else(|| {
            self.by_byte = true;
            names::by_byte(pair.value)
        }))
    }

    fn header(&mut self, pairs: &mut Pairs) -> Result<(), DxfError> {
        let mut var = String::new();
        loop {
            let p = pairs.must()?;
            match p.code {
                0 if p.is(0, "ENDSEC") => return Ok(()),
                9 => var = p.text(),
                1 if var == "$ACADVER" => self.version = Some(p.text()),
                3 if var == "$DWGCODEPAGE" => {
                    let name = p.text();
                    self.page = code_page(&name);
                    self.code_page = self.page.map(|_| name);
                }
                40 if var == "$LTSCALE" => self.type_scale = p.scale(),
                70 if var == "$INSUNITS" => self.unit = DxfUnit::from_code(p.int()?),
                _ => {}
            }
        }
    }

    fn tables(&mut self, pairs: &mut Pairs) -> Result<(), DxfError> {
        loop {
            let p = pairs.must()?;
            if p.is(0, "ENDSEC") {
                return Ok(());
            }
            if p.is(0, "LTYPE") {
                self.line_type(pairs)?;
            }
            if !p.is(0, "LAYER") {
                continue;
            }
            self.read_layers += 1;
            if self.read_layers > MAX_ENTITIES {
                return Err(DxfError::TooLarge);
            }
            let mut l = TableLayer {
                name: key(""),
                frozen: false,
                color: None,
                true_color: None,
                line_type: None,
            };
            loop {
                let q = pairs.must()?;
                match q.code {
                    0 => {
                        pairs.push_back(q);
                        break;
                    }
                    2 => l.name = key(&self.named(&q)?).owned(),
                    70 => l.frozen = q.int()? & 1 != 0,
                    62 => l.color = Some(q.int()?),
                    420 => l.true_color = q.true_color(),
                    6 => l.line_type = Some(key(&self.named(&q)?).owned()),
                    _ => {}
                }
            }
            if !self.table_exact.contains_key(&l.name) {
                let i = self.table.len();
                self.table_exact.insert(l.name.clone(), i);
                self.table_folded
                    .entry(folded(&l.name.0).owned())
                    .or_insert(i);
                self.table.push(l);
            }
        }
    }

    /// One entry of the LTYPE table. No value of it refuses the drawing: an element that is no number
    /// makes the type one that cannot be read, and an entry whose name is over the bound is passed
    /// over.
    fn line_type(&mut self, pairs: &mut Pairs) -> Result<(), DxfError> {
        let mut name = None;
        let mut elements = Some(Vec::new());
        let mut symbols = false;
        loop {
            self.read_types += 1;
            if self.read_types > MAX_ENTITIES {
                return Err(DxfError::TooLarge);
            }
            let q = loop {
                let q = pairs.must()?;
                if matches!(q.code, 0 | 2 | 49 | 74) {
                    break q;
                }
            };
            match q.code {
                0 => {
                    pairs.push_back(q);
                    break;
                }
                // Read as the names of the lines are, so that they are found by it.
                2 => {
                    let read = names::decoded(q.value, self.page);
                    name = bounded(read.unwrap_or_else(|| names::by_byte(q.value))).ok();
                }
                49 => {
                    elements = elements.zip(q.length()).map(|(mut elements, length)| {
                        elements.push(length);
                        elements
                    });
                }
                _ => symbols |= q.int().is_ok_and(|kind| kind > 0),
            }
        }
        let Some(name) = name else {
            return Ok(());
        };
        let found = folded(&name);
        if !self.type_by_name.contains_key(&found) {
            let place = elements.map(|elements| {
                self.line_types.push(LineType {
                    pattern: pattern(&elements),
                    symbols,
                });
                self.line_types.len() - 1
            });
            self.type_by_name.insert(found.owned(), place);
        }
        Ok(())
    }

    fn blocks(&mut self, pairs: &mut Pairs) -> Result<(), DxfError> {
        loop {
            let p = pairs.must()?;
            if p.is(0, "ENDSEC") {
                return Ok(());
            }
            if !p.is(0, "BLOCK") {
                continue;
            }
            self.read_blocks += 1;
            if self.read_blocks > MAX_ENTITIES {
                return Err(DxfError::TooLarge);
            }
            let mut name = String::new();
            let mut base = Point { x: 0.0, y: 0.0 };
            let mut flags = 0i64;
            loop {
                let q = pairs.must()?;
                match q.code {
                    0 => {
                        pairs.push_back(q);
                        break;
                    }
                    2 => name = self.named(&q)?,
                    10 => base.x = q.num()?,
                    20 => base.y = q.num()?,
                    70 => flags = q.int()?,
                    _ => {}
                }
            }
            let mut ents = Vec::new();
            self.entities(pairs, &mut ents, "ENDBLK")?;
            loop {
                let q = pairs.must()?;
                if q.code == 0 {
                    pairs.push_back(q);
                    break;
                }
            }
            let found = folded(&name);
            if !self.block_by_name.contains_key(&found) {
                self.block_by_name.insert(found.owned(), self.blocks.len());
                self.block_names.push(key(&name).owned());
                self.blocks.push(Block {
                    base,
                    external: flags & 4 != 0,
                    ents,
                });
            }
        }
    }

    /// Entities up to `(0, end)`, which is taken.
    fn entities(
        &mut self,
        pairs: &mut Pairs,
        out: &mut Vec<Ent>,
        end: &str,
    ) -> Result<(), DxfError> {
        loop {
            let p = pairs.must()?;
            if p.is(0, end) || p.is(0, "ENDSEC") || p.is(0, "EOF") {
                if !p.is(0, end) {
                    pairs.push_back(p);
                }
                return Ok(());
            }
            if p.code != 0 {
                continue;
            }
            let written = bounded(p.text())?;
            let ty = written.to_ascii_uppercase();
            if ty == "SEQEND" {
                self.skip_entity(pairs)?;
                continue;
            }
            self.read_ents += 1;
            if self.read_ents > MAX_ENTITIES {
                return Err(DxfError::TooLarge);
            }
            let e = self.entity(pairs, &ty, &written)?;
            out.push(e);
        }
    }

    fn skip_entity(&mut self, pairs: &mut Pairs) -> Result<(), DxfError> {
        loop {
            let q = pairs.must()?;
            if q.code == 0 {
                pairs.push_back(q);
                return Ok(());
            }
        }
    }

    fn seg(&mut self, n: usize) -> Result<(), DxfError> {
        self.read_segs = self.read_segs.saturating_add(n);
        if self.read_segs > MAX_SEGMENTS {
            Err(DxfError::TooLarge)
        } else {
            Ok(())
        }
    }

    /// One entity's pairs, up to the next code 0 (a POLYLINE's vertices and end too).
    fn entity(&mut self, pairs: &mut Pairs, ty: &str, written: &str) -> Result<Ent, DxfError> {
        let zero = self.name("0");
        let mut c = Common {
            layer: zero,
            color: None,
            true_color: None,
            line_type: None,
            type_scale: 1.0,
            corners: false,
        };
        let mut ext = DEFAULT_EXT;
        let mut v = [0.0f64; 8]; // 10, 20, 11, 21, 40, 41, 42, 50/51 by entity
        let mut angles = (0.0f64, 0.0f64);
        let mut ratio = 1.0f64;
        let mut params = (0.0f64, TAU);
        let mut flags = 0i64;
        let mut paper = false;
        let mut verts: Vec<(Point, f64)> = Vec::new();
        let mut knots: Vec<f64> = Vec::new();
        let mut ctrl: Vec<Point> = Vec::new();
        let mut weights: Vec<f64> = Vec::new();
        let mut fit = false;
        let mut degree = 0i64;
        let mut ins = Insert {
            name: String::new(),
            at: Point { x: 0.0, y: 0.0 },
            scale: Point { x: 1.0, y: 1.0 },
            turn: 0.0,
            cols: 1,
            rows: 1,
            step: Point { x: 0.0, y: 0.0 },
            ext: DEFAULT_EXT,
        };
        loop {
            let q = pairs.must()?;
            let code = q.code;
            if code == 0 {
                pairs.push_back(q);
                break;
            }
            match code {
                8 => {
                    let name = self.named(&q)?;
                    c.layer = self.name(&name);
                }
                62 => c.color = Some(q.int()?),
                420 => c.true_color = q.true_color(),
                6 => {
                    let name = self.named(&q)?;
                    c.line_type = Some(self.name(&name));
                }
                48 => c.type_scale = q.scale(),
                210 => ext[0] = q.num()?,
                220 => ext[1] = q.num()?,
                230 => ext[2] = q.num()?,
                // Absent or 0: model space; 1: paper space (the reference, common codes).
                67 => paper = q.int()? == 1,
                _ => {}
            }
            match (ty, code) {
                ("LINE" | "CIRCLE" | "ARC" | "ELLIPSE", 10) => v[0] = q.num()?,
                ("LINE" | "CIRCLE" | "ARC" | "ELLIPSE", 20) => v[1] = q.num()?,
                ("LINE" | "ELLIPSE", 11) => v[2] = q.num()?,
                ("LINE" | "ELLIPSE", 21) => v[3] = q.num()?,
                ("CIRCLE" | "ARC", 40) => v[4] = q.num()?,
                ("ARC", 50) => angles.0 = q.num()?,
                ("ARC", 51) => angles.1 = q.num()?,
                ("ELLIPSE", 40) => ratio = q.num()?,
                ("ELLIPSE", 41) => params.0 = q.num()?,
                ("ELLIPSE", 42) => params.1 = q.num()?,
                ("LWPOLYLINE", 10) => {
                    self.seg(1)?;
                    verts.push((
                        Point {
                            x: q.num()?,
                            y: 0.0,
                        },
                        0.0,
                    ));
                }
                ("LWPOLYLINE", 20) => {
                    if let Some(last) = verts.last_mut() {
                        last.0.y = q.num()?;
                    }
                }
                ("LWPOLYLINE", 42) => {
                    if let Some(last) = verts.last_mut() {
                        last.1 = q.num()?;
                    }
                }
                ("LWPOLYLINE" | "POLYLINE" | "SPLINE", 70) => flags = q.int()?,
                ("SPLINE", 71) => degree = q.int()?,
                ("SPLINE", 40) => {
                    self.seg(1)?;
                    knots.push(q.num()?);
                }
                ("SPLINE", 41) => {
                    self.seg(1)?;
                    weights.push(q.num()?);
                }
                ("SPLINE", 10) => {
                    self.seg(1)?;
                    ctrl.push(Point {
                        x: q.num()?,
                        y: 0.0,
                    });
                }
                ("SPLINE", 20) => {
                    if let Some(last) = ctrl.last_mut() {
                        last.y = q.num()?;
                    }
                }
                ("SPLINE", 11) => fit = true,
                ("INSERT", 2) => ins.name = self.named(&q)?,
                ("INSERT", 10) => ins.at.x = q.num()?,
                ("INSERT", 20) => ins.at.y = q.num()?,
                ("INSERT", 41) => ins.scale.x = q.num()?,
                ("INSERT", 42) => ins.scale.y = q.num()?,
                ("INSERT", 50) => ins.turn = q.num()?,
                ("INSERT", 70) => ins.cols = count(q.int()?),
                ("INSERT", 71) => ins.rows = count(q.int()?),
                ("INSERT", 44) => ins.step.x = q.num()?,
                ("INSERT", 45) => ins.step.y = q.num()?,
                _ => {}
            }
        }
        let at = |i: usize, j: usize| Point {
            x: v.get(i).copied().unwrap_or(0.0),
            y: v.get(j).copied().unwrap_or(0.0),
        };
        if paper {
            // A POLYLINE's vertices are taken all the same, so the next entity starts after them.
            if ty == "POLYLINE" {
                self.vertices(pairs, flags)?;
            }
            return Ok(Ent::Paper);
        }
        c.corners = matches!(ty, "LWPOLYLINE" | "POLYLINE") && flags & 128 == 0;
        Ok(match ty {
            "LINE" => {
                self.seg(1)?;
                Ent::Line(c, at(0, 1), at(2, 3))
            }
            "CIRCLE" | "ARC" => {
                self.seg(1)?;
                let arc = (ty == "ARC").then_some(angles);
                Ent::Circle(c, ext, at(0, 1), v[4].abs(), arc)
            }
            "ELLIPSE" => {
                self.seg(1)?;
                Ent::Ellipse(c, at(0, 1), at(2, 3), ratio, params.0, params.1, ext)
            }
            "LWPOLYLINE" => Ent::Poly(c, verts, flags & 1 != 0, Some(ext)),
            "POLYLINE" => {
                let (verts, n) = self.vertices(pairs, flags)?;
                if flags & (16 | 64) != 0 {
                    Ent::Skip(c, written.to_string())
                } else {
                    let _ = n;
                    let ext = (flags & 8 == 0).then_some(ext);
                    Ent::Poly(c, verts, flags & 1 != 0, ext)
                }
            }
            "SPLINE" => Ent::Spline(c, spline(degree, knots, ctrl, weights, fit)),
            "INSERT" => {
                ins.ext = ext;
                Ent::Insert(c, ins)
            }
            _ => Ent::Skip(c, written.to_string()),
        })
    }

    /// A POLYLINE's VERTEX entities up to its SEQEND; a spline frame's control points (flag
    /// 16) are no points of the path (the reference, VERTEX).
    fn vertices(
        &mut self,
        pairs: &mut Pairs,
        poly_flags: i64,
    ) -> Result<(Vec<(Point, f64)>, usize), DxfError> {
        let mut verts = Vec::new();
        loop {
            let p = pairs.must()?;
            if p.code != 0 {
                continue;
            }
            if !p.is(0, "VERTEX") {
                if p.is(0, "SEQEND") {
                    self.skip_entity(pairs)?;
                } else {
                    pairs.push_back(p);
                }
                let n = verts.len();
                return Ok((verts, n));
            }
            let mut pt = Point { x: 0.0, y: 0.0 };
            let mut bulge = 0.0;
            let mut flags = 0i64;
            loop {
                let q = pairs.must()?;
                match q.code {
                    0 => {
                        pairs.push_back(q);
                        break;
                    }
                    10 => pt.x = q.num()?,
                    20 => pt.y = q.num()?,
                    42 => bulge = q.num()?,
                    70 => flags = q.int()?,
                    _ => {}
                }
            }
            if flags & 16 != 0 || poly_flags & (16 | 64) != 0 {
                continue;
            }
            self.seg(1)?;
            verts.push((pt, if poly_flags & 8 != 0 { 0.0 } else { bulge }));
        }
    }
}

/// An array's count: below 1 is 1.
fn count(n: i64) -> usize {
    usize::try_from(n.max(1)).unwrap_or(1)
}

/// A spline that holds together, else why not.
fn spline(
    degree: i64,
    knots: Vec<f64>,
    ctrl: Vec<Point>,
    weights: Vec<f64>,
    fit: bool,
) -> Result<Spline, DxfNote> {
    if ctrl.is_empty() && fit {
        return Err(DxfNote::FitPointsOnly(1));
    }
    let bad = Err(DxfNote::BadSpline(1));
    let Ok(p) = usize::try_from(degree) else {
        return bad;
    };
    let n = ctrl.len();
    if !(1..=25).contains(&p)
        || n < p + 1
        || knots.len() != n + p + 1
        || knots.windows(2).any(|w| w.first() > w.get(1))
        || !(weights.is_empty() || weights.len() == n)
        || weights.iter().any(|&w| w <= 0.0)
    {
        return bad;
    }
    let s = Spline {
        degree: p,
        ctrl: ctrl
            .iter()
            .enumerate()
            .map(|(i, c)| [c.x, c.y, weights.get(i).copied().unwrap_or(1.0)])
            .collect(),
        knots,
    };
    if s.spans().next().is_none() {
        return bad;
    }
    Ok(s)
}

/// The walk of the drawing, inserts expanded.
struct Walk<'r> {
    r: &'r Reader,
    /// Each name's entry in the LAYER table.
    table_of: Vec<Option<usize>>,
    used_mask: Vec<bool>,
    /// The groups with their entities and length.
    groups: Vec<(Group<'r>, usize, f64)>,
    group_of: HashMap<Group<'r>, usize>,
    used: Vec<Name>,
    skipped: Vec<(Text<'r>, usize)>,
    /// Each skipped entity type's place in `skipped`.
    skipped_at: HashMap<Text<'r>, usize>,
    zero: usize,
    off_plane: usize,
    paper: usize,
    fit_only: usize,
    bad_spline: usize,
    /// The blocks not drawn, each with its reason once.
    blocks: Vec<(Undrawn, Text<'r>)>,
    /// Those in `blocks`.
    noted: HashSet<(Undrawn, Text<'r>)>,
    paths: Vec<DxfPath>,
    /// What the entity in hand is shown by, and what it is dashed by.
    shown: Shown,
    dashed: Dashed,
    /// The line types met that the table does not have or that cannot be read, each once, and the
    /// place of each by its ASCII-uppercased name.
    unread: Vec<Text<'r>>,
    unread_at: HashMap<Text<'r>, usize>,
    ents: usize,
    segs: usize,
    /// The pieces of all the splines' lengths of the reading, one bound for the whole walk.
    lengths: Budget,
}

/// What one group is of: the layer, the color number and the line type.
type Group<'r> = (Name, Option<u8>, Text<'r>);

/// Why a block is not drawn.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Undrawn {
    External,
    Missing,
    Cycle,
}

/// The context of a block's entities: the map to the world, the insert's color and line type, and
/// what the insert is shown by.
#[derive(Clone)]
struct Ctx<'r> {
    map: Map,
    color: Option<u8>,
    line_type: Option<Text<'r>>,
    shown: Shown,
    by: By,
    inside: bool,
    stack: Vec<usize>,
}

impl Reader {
    /// The LAYER table entry of a name: the name's own, else the first of the name in another
    /// ASCII case.
    fn table_index(&self, name: &Text) -> Option<usize> {
        (self.table_exact.get(name))
            .or_else(|| self.table_folded.get(&folded(&name.0)))
            .copied()
    }

    fn block(&self, name: &str) -> Option<usize> {
        self.block_by_name.get(&folded(name)).copied()
    }

    /// Entities and segments of each block, inserts expanded, saturating; a block inside
    /// itself counts its insert alone. Without recursion: any depth of nesting.
    fn totals(&self) -> Vec<(usize, usize)> {
        let n = self.blocks.len();
        let mut done: Vec<Option<(usize, usize)>> = vec![None; n];
        let mut on: Vec<bool> = vec![false; n];
        for root in 0..n {
            if done.get(root).is_some_and(Option::is_some) {
                continue;
            }
            // (block, next entity, entities, segments)
            let mut stack: Vec<(usize, usize, usize, usize)> = vec![(root, 0, 0, 0)];
            if let Some(o) = on.get_mut(root) {
                *o = true;
            }
            while let Some(&(b, i, _, _)) = stack.last() {
                let e = self.blocks.get(b).and_then(|bl| bl.ents.get(i));
                let (ents, segs, child) = match e {
                    None => {
                        let Some((_, _, ents, segs)) = stack.pop() else {
                            break;
                        };
                        if let Some(d) = done.get_mut(b) {
                            *d = Some((ents, segs));
                        }
                        if let Some(o) = on.get_mut(b) {
                            *o = false;
                        }
                        continue;
                    }
                    Some(Ent::Insert(_, ins)) => {
                        let cells = ins.cols.saturating_mul(ins.rows);
                        let k = self
                            .block(&ins.name)
                            .filter(|&k| !self.blocks.get(k).is_some_and(|bl| bl.external));
                        match k.map(|k| (k, done.get(k).copied().flatten())) {
                            Some((k, None)) if !on.get(k).copied().unwrap_or(true) => {
                                (0, 0, Some(k))
                            }
                            Some((_, t)) => {
                                let t = t.unwrap_or_default();
                                (
                                    cells.saturating_add(cells.saturating_mul(t.0)),
                                    cells.saturating_mul(t.1),
                                    None,
                                )
                            }
                            None => (cells, 0, None),
                        }
                    }
                    Some(e) => (1, ent_segs(e), None),
                };
                if let Some(k) = child {
                    if let Some(o) = on.get_mut(k) {
                        *o = true;
                    }
                    stack.push((k, 0, 0, 0));
                    continue;
                }
                if let Some(top) = stack.last_mut() {
                    top.1 += 1;
                    top.2 = top.2.saturating_add(ents);
                    top.3 = top.3.saturating_add(segs);
                }
            }
        }
        done.into_iter().map(Option::unwrap_or_default).collect()
    }

    fn expand(self) -> Result<DxfDrawing, DxfError> {
        let totals = self.totals();
        let (mut ents, mut segs) = (0usize, 0usize);
        for e in &self.model {
            if let Ent::Insert(_, ins) = e {
                let cells = ins.cols.saturating_mul(ins.rows);
                ents = ents.saturating_add(cells);
                if let Some(t) = self.block(&ins.name).and_then(|k| totals.get(k)) {
                    ents = ents.saturating_add(cells.saturating_mul(t.0));
                    segs = segs.saturating_add(cells.saturating_mul(t.1));
                }
            } else {
                ents = ents.saturating_add(1);
                segs = segs.saturating_add(ent_segs(e));
            }
        }
        if ents > MAX_ENTITIES || segs > MAX_SEGMENTS {
            return Err(DxfError::TooLarge);
        }
        let table_of = (self.names.iter())
            .map(|name| self.table_index(name))
            .collect();
        let mut w = Walk {
            r: &self,
            used_mask: vec![false; self.names.len()],
            table_of,
            groups: Vec::new(),
            group_of: HashMap::new(),
            used: Vec::new(),
            skipped: Vec::new(),
            skipped_at: HashMap::new(),
            zero: 0,
            off_plane: 0,
            paper: 0,
            fit_only: 0,
            bad_spline: 0,
            blocks: Vec::new(),
            noted: HashSet::new(),
            paths: Vec::new(),
            shown: Shown::default(),
            dashed: Dashed {
                by: By::Solid,
                scale: 1.0,
                corners: false,
            },
            unread: Vec::new(),
            unread_at: HashMap::new(),
            ents: 0,
            segs: 0,
            lengths: Budget::new(MAX_SEGMENTS),
        };
        let ctx = Ctx {
            map: Map::ID,
            color: None,
            line_type: None,
            shown: Shown::default(),
            by: By::Solid,
            inside: false,
            stack: Vec::new(),
        };
        w.walk(&self.model, &ctx)?;
        // The names leave as plain texts here alone.
        let groups = (w.groups.iter())
            .map(|((layer, color, line_type), count, length)| {
                let name =
                    (w.table_layer(*layer).map(|l| &l.name)).or_else(|| self.names.get(layer.at()));
                LineGroup {
                    layer: name.map(|name| name.0.to_string()).unwrap_or_default(),
                    color: *color,
                    line_type: line_type.0.to_string(),
                    count: *count,
                    length: *length,
                }
            })
            .collect();
        let mut layers: Vec<DxfLayer> = self
            .table
            .iter()
            .map(|t| DxfLayer {
                name: t.name.0.to_string(),
                off: t.frozen || t.color.is_some_and(|c| c < 0),
            })
            .collect();
        // The table's entries stand first in `layers`, in its order, so a name's entry there is its
        // place; a used name with none gets the next one.
        for &n in &w.used {
            if let (Some(place @ None), Some(name)) =
                (w.table_of.get_mut(n.at()), self.names.get(n.at()))
            {
                *place = Some(layers.len());
                layers.push(DxfLayer {
                    name: name.0.to_string(),
                    off: false,
                });
            }
        }
        for path in &mut w.paths {
            let place = w.table_of.get(path.shown.layer).copied().flatten();
            path.shown.layer = place.unwrap_or_default();
        }
        let mut notes: Vec<DxfNote> = w
            .skipped
            .iter()
            .map(|(entity, count)| DxfNote::Skipped {
                entity: entity.0.to_string(),
                count: *count,
            })
            .collect();
        if w.zero > 0 {
            notes.push(DxfNote::ZeroLength(w.zero));
        }
        if w.off_plane > 0 {
            notes.push(DxfNote::OffPlane(w.off_plane));
        }
        if w.paper > 0 {
            notes.push(DxfNote::PaperSpace(w.paper));
        }
        if w.fit_only > 0 {
            notes.push(DxfNote::FitPointsOnly(w.fit_only));
        }
        if w.bad_spline > 0 {
            notes.push(DxfNote::BadSpline(w.bad_spline));
        }
        notes.extend(w.blocks.into_iter().map(|(why, name)| {
            let name = name.0.into_owned();
            match why {
                Undrawn::External => DxfNote::ExternalBlock(name),
                Undrawn::Missing => DxfNote::MissingBlock(name),
                Undrawn::Cycle => DxfNote::BlockCycle(name),
            }
        }));
        Ok(DxfDrawing {
            version: self.version.clone(),
            code_page: self.code_page.clone(),
            by_byte: self.by_byte,
            unit: self.unit,
            groups,
            layers,
            notes,
            unread: w.unread.iter().map(|name| name.0.to_string()).collect(),
            type_scale: self.type_scale,
            paths: w.paths,
            line_types: self.line_types,
        })
    }
}

/// The segments an entity stores.
fn ent_segs(e: &Ent) -> usize {
    match e {
        Ent::Line(..) | Ent::Circle(..) | Ent::Ellipse(..) => 1,
        Ent::Poly(_, v, ..) => v.len(),
        Ent::Spline(_, Ok(s)) => s.ctrl.len().saturating_add(s.knots.len()),
        _ => 0,
    }
}

fn sub(a: Point, b: Point) -> Point {
    Point {
        x: a.x - b.x,
        y: a.y - b.y,
    }
}

fn perp(a: Point) -> Point {
    Point { x: -a.y, y: a.x }
}

/// The angle in degrees reduced to [0, 360), then radians.
fn degrees(a: f64) -> f64 {
    a.rem_euclid(360.0).to_radians()
}

/// A sweep brought into (0, full]: never by a loop.
fn sweep(from: f64, to: f64, full: f64) -> f64 {
    let s = (to - from).rem_euclid(full);
    if s > 0.0 && s < full { s } else { full }
}

impl<'r> Walk<'r> {
    fn count(&mut self, segs: usize) -> Result<(), DxfError> {
        self.ents = self.ents.saturating_add(1);
        self.segs = self.segs.saturating_add(segs);
        if self.ents > MAX_ENTITIES || self.segs > MAX_SEGMENTS {
            Err(DxfError::TooLarge)
        } else {
            Ok(())
        }
    }

    fn use_layer(&mut self, n: Name) {
        if let Some(u) = self.used_mask.get_mut(n.at())
            && !*u
        {
            *u = true;
            self.used.push(n);
        }
    }

    fn table_layer(&self, n: Name) -> Option<&'r TableLayer> {
        let i = (*self.table_of.get(n.at())?)?;
        self.r.table.get(i)
    }

    /// The entity's color number: its own, its block's, else its layer's. The groups are made by it.
    fn color(&self, c: &Common, ctx: &Ctx) -> Option<u8> {
        match c.color {
            Some(k @ 1..=255) => u8::try_from(k).ok(),
            Some(0) => ctx.inside.then_some(ctx.color).flatten(),
            _ => self.layer_color(c.layer),
        }
    }

    fn layer_color(&self, n: Name) -> Option<u8> {
        let c = self.table_layer(n)?.color?.checked_abs()?;
        u8::try_from(c).ok().filter(|&c| c >= 1)
    }

    /// What the entity is shown by: on layer 0 inside a block, by the insert's layer. A true color
    /// is stronger than the number beside it, on the entity and on the layer.
    fn shown(&self, c: &Common, ctx: &Ctx) -> Shown {
        let zero = || (self.r.names.get(c.layer.at())).is_some_and(|name| *name == key("0"));
        let layer = if ctx.inside && zero() {
            ctx.shown.layer
        } else {
            c.layer.at()
        };
        let color = match (c.true_color, c.color) {
            (Some(rgb), _) => Some(Color::Rgb(rgb)),
            (None, Some(k @ 1..=255)) => u8::try_from(k).ok().map(Color::Number),
            (None, Some(0)) => ctx.inside.then_some(ctx.shown.color).flatten(),
            _ => u32::try_from(layer).ok().map(Key).and_then(|n| {
                let own = self.table_layer(n).and_then(|l| l.true_color);
                own.map(Color::Rgb)
                    .or_else(|| self.layer_color(n).map(Color::Number))
            }),
        };
        Shown { layer, color }
    }

    /// The entity's line type: its own, its block's, else its layer's.
    fn line_type(&self, c: &Common, ctx: &Ctx<'r>) -> Text<'r> {
        let r = self.r;
        let own = c.line_type.and_then(|n| r.names.get(n.at()));
        match own {
            Some(t) if ctx.inside && folded(&t.0) == key("BYBLOCK") => {
                (ctx.line_type.clone()).unwrap_or_else(|| t.borrowed())
            }
            Some(t) if folded(&t.0) != key("BYLAYER") => t.borrowed(),
            _ => (self.table_layer(c.layer))
                .and_then(|l| l.line_type.as_ref())
                .map_or(key("CONTINUOUS"), Text::borrowed),
        }
    }

    /// What the page dashes the entity by, `shown` what it is shown by: its own type, by block the
    /// insert's, by layer that of the layer it is shown on.
    fn dashed(&mut self, c: &Common, ctx: &Ctx<'r>, shown: Shown) -> Dashed {
        let r = self.r;
        let own = (c.line_type.and_then(|n| r.names.get(n.at())))
            .filter(|t| folded(&t.0) != key("BYLAYER"));
        let found = own.or_else(|| {
            let layer = Key(u32::try_from(shown.layer).ok()?);
            self.table_layer(layer)?.line_type.as_ref()
        });
        let by = match found {
            None => By::Solid,
            Some(t) => {
                let name = folded(&t.0);
                if own.is_some() && name == key("BYBLOCK") {
                    ctx.by
                } else if (["CONTINUOUS", "BYLAYER", "BYBLOCK"].iter()).any(|n| name == key(n)) {
                    By::Solid
                } else if let Some(&Some(place)) = r.type_by_name.get(&name) {
                    By::Type(place)
                } else {
                    By::Unread(*self.unread_at.entry(name).or_insert_with(|| {
                        self.unread.push(t.borrowed());
                        self.unread.len() - 1
                    }))
                }
            }
        };
        Dashed {
            by,
            scale: c.type_scale,
            corners: c.corners,
        }
    }

    fn group(&mut self, c: &Common, ctx: &Ctx<'r>) -> usize {
        let group = (c.layer, self.color(c, ctx), self.line_type(c, ctx));
        if let Some(&g) = self.group_of.get(&group) {
            return g;
        }
        let g = self.groups.len();
        self.groups.push((group.clone(), 0, 0.0));
        self.group_of.insert(group, g);
        g
    }

    fn block_note(&mut self, why: Undrawn, name: Text<'r>) {
        let note = (why, name);
        if self.noted.insert(note.clone()) {
            self.blocks.push(note);
        }
    }

    fn walk(&mut self, ents: &'r [Ent], ctx: &Ctx<'r>) -> Result<(), DxfError> {
        for e in ents {
            let c = match e {
                Ent::Line(c, ..)
                | Ent::Circle(c, ..)
                | Ent::Ellipse(c, ..)
                | Ent::Poly(c, ..)
                | Ent::Spline(c, _)
                | Ent::Insert(c, _)
                | Ent::Skip(c, _) => *c,
                Ent::Paper => {
                    self.count(0)?;
                    self.paper += 1;
                    continue;
                }
            };
            self.use_layer(c.layer);
            self.shown = self.shown(&c, ctx);
            self.dashed = self.dashed(&c, ctx, self.shown);
            match e {
                Ent::Skip(_, ty) => {
                    self.count(0)?;
                    match self.skipped_at.get(&key(ty)) {
                        Some(&i) => {
                            if let Some(s) = self.skipped.get_mut(i) {
                                s.1 += 1;
                            }
                        }
                        None => {
                            self.skipped_at.insert(key(ty), self.skipped.len());
                            self.skipped.push((key(ty), 1));
                        }
                    }
                }
                Ent::Line(_, a, b) => {
                    self.count(1)?;
                    let g = self.group(&c, ctx);
                    let (a, b) = (ctx.map.apply(*a), ctx.map.apply(*b));
                    let length = ifpdf_view_shapes::geom::dist(a, b);
                    self.tally(g, length);
                    if a == b {
                        self.zero += 1;
                    } else {
                        self.paths.push(DxfPath {
                            group: g,
                            shown: self.shown,
                            dashed: self.dashed,
                            start: a,
                            steps: vec![Step::Line(b)],
                            closed: false,
                        });
                    }
                }
                Ent::Circle(_, ext, center, r, angles) => {
                    self.count(1)?;
                    let Some(o) = ocs(*ext) else {
                        self.off_plane += 1;
                        continue;
                    };
                    let g = self.group(&c, ctx);
                    if *r == 0.0 {
                        self.tally(g, 0.0);
                        self.zero += 1;
                        continue;
                    }
                    let (t0, sw) = match angles {
                        Some((a, b)) => {
                            let (a, b) = (degrees(*a), degrees(*b));
                            (a, sweep(a, b, TAU))
                        }
                        None => (0.0, TAU),
                    };
                    let local = Arc {
                        c: *center,
                        u: Point { x: *r, y: 0.0 },
                        v: Point { x: 0.0, y: *r },
                        t0,
                        sweep: sw,
                        end: Point { x: 0.0, y: 0.0 },
                    };
                    self.arc_path(g, &ctx.map.after(&o), local, angles.is_none());
                }
                Ent::Ellipse(_, center, major, ratio, p0, p1, ext) => {
                    self.count(1)?;
                    let Some(nz) = z_sign(*ext) else {
                        self.off_plane += 1;
                        continue;
                    };
                    let g = self.group(&c, ctx);
                    if major.x == 0.0 && major.y == 0.0 {
                        self.tally(g, 0.0);
                        self.zero += 1;
                        continue;
                    }
                    // N × M with N = (0, 0, ±1).
                    let minor = Point {
                        x: -nz * major.y * ratio,
                        y: nz * major.x * ratio,
                    };
                    let t0 = p0.rem_euclid(TAU);
                    let t1 = p1.rem_euclid(TAU);
                    let mut swept = sweep(t0, t1, TAU);
                    if swept < ROUNDED_TURN && p1 - p0 > std::f64::consts::PI {
                        swept = TAU;
                    }
                    let local = Arc {
                        c: *center,
                        u: *major,
                        v: minor,
                        t0,
                        sweep: swept,
                        end: Point { x: 0.0, y: 0.0 },
                    };
                    let whole = local.sweep >= TAU;
                    self.arc_path(g, &ctx.map, local, whole);
                }
                Ent::Poly(_, verts, closed, ext) => {
                    let n = verts.len();
                    self.count(n)?;
                    let o = match ext {
                        Some(x) => match ocs(*x) {
                            Some(o) => o,
                            None => {
                                self.off_plane += 1;
                                continue;
                            }
                        },
                        None => Map::ID,
                    };
                    let g = self.group(&c, ctx);
                    let m = ctx.map.after(&o);
                    self.poly_path(g, &m, verts, *closed);
                }
                Ent::Spline(_, s) => {
                    self.count(match s {
                        Ok(s) => s.ctrl.len(),
                        Err(_) => 0,
                    })?;
                    match s {
                        Err(DxfNote::FitPointsOnly(_)) => self.fit_only += 1,
                        Err(_) => self.bad_spline += 1,
                        Ok(s) => {
                            let g = self.group(&c, ctx);
                            let mut s = s.clone();
                            for p in &mut s.ctrl {
                                let q = ctx.map.apply(Point { x: p[0], y: p[1] });
                                p[0] = q.x;
                                p[1] = q.y;
                            }
                            let length = match s.length(&mut self.lengths) {
                                Ok(length) => length,
                                // A point beyond any range: `paths` refuses the drawing.
                                Err(ShapeError::Coordinate) => f64::INFINITY,
                                Err(ShapeError::TooLarge { .. }) => {
                                    return Err(DxfError::TooLarge);
                                }
                            };
                            self.tally(g, length);
                            if let Some(start) = s.first() {
                                self.paths.push(DxfPath {
                                    group: g,
                                    shown: self.shown,
                                    dashed: self.dashed,
                                    start,
                                    steps: vec![Step::Spline(Box::new(s))],
                                    closed: false,
                                });
                            }
                        }
                    }
                }
                Ent::Insert(_, ins) => self.insert(&c, ins, ctx)?,
                // Counted before its layer is taken: never part of the drawing.
                Ent::Paper => {}
            }
        }
        Ok(())
    }

    fn tally(&mut self, g: usize, length: f64) {
        if let Some(gr) = self.groups.get_mut(g) {
            gr.1 += 1;
            gr.2 += length;
        }
    }

    fn arc_path(&mut self, g: usize, m: &Map, local: Arc, whole: bool) {
        let mut arc = Arc {
            c: m.apply(local.c),
            u: m.vec(local.u),
            v: m.vec(local.v),
            ..local
        };
        arc.end = arc.at(arc.t0 + arc.sweep);
        let start = arc.at(arc.t0);
        if whole {
            arc.end = start;
        }
        self.tally(g, arc.length());
        self.paths.push(DxfPath {
            group: g,
            shown: self.shown,
            dashed: self.dashed,
            start,
            steps: vec![Step::Arc(arc)],
            closed: whole,
        });
    }

    fn poly_path(&mut self, g: usize, m: &Map, verts: &[(Point, f64)], closed: bool) {
        let mut steps: Vec<Step> = Vec::new();
        let mut length = 0.0;
        let n = verts.len();
        let pieces = if closed { n } else { n.saturating_sub(1) };
        for i in 0..pieces {
            let (Some(&(a, bulge)), Some(&(b, _))) = (verts.get(i), verts.get((i + 1) % n)) else {
                continue;
            };
            if a == b {
                self.zero += 1;
                continue;
            }
            if bulge.abs() < MIN_BULGE {
                let (pa, pb) = (m.apply(a), m.apply(b));
                length += ifpdf_view_shapes::geom::dist(pa, pb);
                steps.push(Step::Line(pb));
                continue;
            }
            // A bulge is the tangent of a quarter of the arc's angle, negative clockwise.
            let d = sub(b, a);
            let k = (1.0 - bulge * bulge) / (4.0 * bulge);
            let center = Point {
                x: (a.x + b.x) / 2.0 + perp(d).x * k,
                y: (a.y + b.y) / 2.0 + perp(d).y * k,
            };
            let u = sub(a, center);
            let v = if bulge > 0.0 {
                perp(u)
            } else {
                Point { x: u.y, y: -u.x }
            };
            let arc = Arc {
                c: m.apply(center),
                u: m.vec(u),
                v: m.vec(v),
                t0: 0.0,
                sweep: 4.0 * bulge.abs().atan(),
                end: m.apply(b),
            };
            length += arc.length();
            steps.push(Step::Arc(arc));
        }
        let first = verts.first().map(|v| m.apply(v.0));
        self.tally(g, length);
        // A step dropped has equal ends: the path stays whole from the first vertex.
        if let (Some(start), false) = (first, steps.is_empty()) {
            self.paths.push(DxfPath {
                group: g,
                shown: self.shown,
                dashed: self.dashed,
                start,
                steps,
                closed,
            });
        }
    }

    fn insert(&mut self, c: &Common, ins: &'r Insert, ctx: &Ctx<'r>) -> Result<(), DxfError> {
        self.count(0)?;
        let r = self.r;
        let Some(k) = r.block(&ins.name) else {
            self.block_note(Undrawn::Missing, key(&ins.name));
            return Ok(());
        };
        let (Some(block), Some(name)) = (r.blocks.get(k), r.block_names.get(k)) else {
            return Ok(());
        };
        if block.external {
            self.block_note(Undrawn::External, name.borrowed());
            return Ok(());
        }
        if ctx.stack.contains(&k) || ctx.stack.len() >= MAX_DEPTH {
            self.block_note(Undrawn::Cycle, name.borrowed());
            return Ok(());
        }
        let Some(o) = ocs(ins.ext) else {
            self.off_plane += 1;
            return Ok(());
        };
        let color = self.color(c, ctx);
        let line_type = self.line_type(c, ctx);
        let (shown, by) = (self.shown, self.dashed.by);
        let (s, co) = degrees(ins.turn).sin_cos();
        // Turned, scaled, the base point at the origin.
        let place = Map {
            a: co * ins.scale.x,
            b: s * ins.scale.x,
            c: -s * ins.scale.y,
            d: co * ins.scale.y,
            e: 0.0,
            f: 0.0,
        };
        let base = Map {
            e: -block.base.x,
            f: -block.base.y,
            ..Map::ID
        };
        let mut stack = ctx.stack.clone();
        stack.push(k);
        for row in 0..ins.rows {
            for col in 0..ins.cols {
                if row > 0 || col > 0 {
                    self.count(0)?;
                }
                let off = Point {
                    x: col as f64 * ins.step.x,
                    y: row as f64 * ins.step.y,
                };
                let shift = Map {
                    e: ins.at.x + co * off.x - s * off.y,
                    f: ins.at.y + s * off.x + co * off.y,
                    ..Map::ID
                };
                let m = ctx.map.after(&o).after(&shift).after(&place).after(&base);
                let inner = Ctx {
                    map: m,
                    color,
                    line_type: Some(line_type.clone()),
                    shown,
                    by,
                    inside: true,
                    stack: stack.clone(),
                };
                self.walk(&block.ents, &inner)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::COMPARED;

    /// A layer per line, half of them in the LAYER table, an entity type, a missing block and an
    /// empty block of their own, each inserted once: a name is found without a scan. By scans the
    /// comparisons of names grow with the square of the names, millions here.
    #[test]
    fn a_name_is_found_without_a_scan() {
        const N: usize = 2_000;
        let all = |one: &dyn Fn(usize) -> String| (0..N).map(one).collect::<String>();
        let table = all(&|i| format!("0\nLAYER\n2\nT{i}\n70\n0\n62\n7\n"));
        let blocks = all(&|i| format!("0\nBLOCK\n2\nb{i}\n0\nENDBLK\n"));
        let entities = all(&|i| {
            let line = |layer| format!("0\nLINE\n8\n{layer}{i}\n20\n{i}\n11\n1\n21\n{i}\n");
            let insert = |block| format!("0\nINSERT\n2\n{block}{i}\n");
            line("T") + &line("u") + &format!("0\nX{i}\n8\n0\n") + &insert("M") + &insert("b")
        });
        let text = format!(
            "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n{table}0\nENDTAB\n0\nENDSEC\n\
             0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n\
             0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n"
        );
        let before = COMPARED.get();
        let drawing = read(text.as_bytes()).expect("a drawing");
        let compared = COMPARED.get() - before;
        // The layers with 0, that of the inserts and the types; a note for each type and missing
        // block.
        let counts = (
            drawing.layers.len(),
            drawing.notes.len(),
            drawing.paths.len(),
        );
        assert_eq!(counts, (2 * N + 1, 2 * N, 2 * N));
        let names = 5 * N;
        assert!(compared <= 16 * names, "{compared} for {names} names");
    }
}
