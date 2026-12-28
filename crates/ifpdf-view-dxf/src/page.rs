//! The page of a drawing: one PDF page of the drawing's real
//! size with a margin round it, its hatches under its lines, all in their colors on the background, each
//! layer an optional content group. Equal input gives equal bytes: no date, no `/ID`, no compression.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

use ifpdf_view_extension::{LINES_TAG, Stopped};
use ifpdf_view_shapes::geom::Bbox;
use ifpdf_view_shapes::{Path, Point, Segment};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::aside::{Beside, Drawn, Item};
use crate::hatches::{Hatched, Hollow, Part, Rank};
use crate::line_types::{Lists, lists};
use crate::names::readable;
use crate::read::Map;
use crate::texts::{Letters, Words};
use crate::{Color, DxfDrawing, DxfUnit, Shown};

/// What a drawing is shown on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Background {
    /// Black, a part of the page, as the programs that draw have it.
    #[default]
    Black,
    /// The bare page.
    White,
    /// The bare page, the light lines on it darkened ([`darkened`]).
    Darkened,
}

/// The greatest relative luminance whose contrast to white, 1.05 / (L + 0.05), is 3: what the
/// parts of a graphic one must see have at least
/// (<https://www.w3.org/TR/WCAG22/#non-text-contrast>).
const LIGHTEST: f64 = 0.3;
/// A separate path under a pixel across and down may mark none (width 0, [`content`]), so one whose
/// box is smaller than this on both sides, points, begins with a point of its own: a pixel at 25 % on
/// a display of scale 1, or this part of the page's longer side where that is more.
const SHORT: f64 = 4.0;
const SHORT_PART: f64 = 1.0 / 256.0;
/// The margin round the drawing: this part of its longer side, and at least so many points.
const MARGIN: f64 = 0.05;
const MARGIN_LEAST: f64 = 1.0;
/// The longest side of a drawing, points: 70 m.
pub(crate) const SIDE_MAX: f64 = 200_000.0;
/// The grays 250 to 254: the published tables differ, these stand until measured.
const GRAYS: [u8; 5] = [51, 91, 132, 173, 214];
/// The stop is looked at once in so many paths.
pub(crate) const PATHS_A_LOOK: usize = 1024;

/// Why there is no page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unpaged {
    /// No path to draw.
    Empty,
    /// A side over [`SIDE_MAX`].
    Far,
    Stopped,
}

/// The page of a drawing.
#[derive(Debug, PartialEq)]
pub(crate) struct Paged {
    pub(crate) pdf: Vec<u8>,
    /// The box of the lines, the page's `/ArtBox`, where the paths have it; of a drawing without lines
    /// that of everything.
    pub(crate) lines: Bbox,
    /// The line types were too large to show: the lines are solid.
    pub(crate) undashed: bool,
    /// The numbers of the dimensions and solids with something that is not on the page: what
    /// [`DxfDrawing::beside`] left out, what lies too far away, and all where the lists of their colors
    /// would be too large.
    pub(crate) left_out: BTreeSet<usize>,
    /// How many hatches are not, not even by their outline.
    pub(crate) hatches_left_out: usize,
    /// How many are on it by their outline alone: for what the file does not hold, and past a bound.
    pub(crate) untold: usize,
    pub(crate) many: usize,
    /// There are letters on it.
    pub(crate) letters: bool,
}

/// What a thing on the page is written as, points.
enum What<'a> {
    Stroke(&'a Path),
    Fill(&'a Path),
    Words(&'a Words, Map),
    /// A solid hatch.
    Solid(&'a Path),
    /// Lines of the pattern of a hatch, with the place of the list that tells their rank.
    Lines(usize, &'a Path),
}

/// What the color of a thing is set for.
#[derive(Clone, Copy, PartialEq)]
enum Paint {
    Stroke,
    Fill,
    /// A solid hatch, whose color is the file's ([`color_of_solid`]).
    Solid,
}

impl What<'_> {
    fn paint(&self) -> Paint {
        match self {
            What::Stroke(_) | What::Lines(..) => Paint::Stroke,
            What::Fill(_) | What::Words(..) => Paint::Fill,
            What::Solid(_) => Paint::Solid,
        }
    }
}

/// The fonts of the page and the codes of their characters: codes from [`FIRST`] on in the order the
/// characters come, [`CODES`] to an object, then a further object of the same name.
#[derive(Default)]
struct Codes {
    /// The font of each object, and its characters.
    objects: Vec<(usize, Vec<char>)>,
    /// The object of a character of a font, and its code there.
    of: HashMap<(usize, char), (usize, usize)>,
    /// The last object of each font.
    last: HashMap<usize, usize>,
}

const FIRST: usize = 32;
const CODES: usize = 224;

/// The letters of one text object at the most: the engine compares each ring of a run with each
/// letter's outline, and the drawer each ring with the others.
const WORDS: usize = 250;

impl Codes {
    fn code(&mut self, font: usize, character: char) -> (usize, usize) {
        if let Some(found) = self.of.get(&(font, character)) {
            return *found;
        }
        let last = self.last.get(&font).copied();
        let free =
            last.filter(|at| (self.objects.get(*at)).is_some_and(|(_, all)| all.len() < CODES));
        let at = free.unwrap_or_else(|| {
            self.objects.push((font, Vec::new()));
            self.last.insert(font, self.objects.len() - 1);
            self.objects.len() - 1
        });
        let mut code = FIRST;
        if let Some((_, characters)) = self.objects.get_mut(at) {
            code += characters.len();
            characters.push(character);
        }
        self.of.insert((font, character), (at, code));
        (at, code)
    }

    /// The objects of the fonts, the first of number `first`: of each its own and its descriptor.
    fn written(&self, names: &[String], first: usize) -> Vec<String> {
        let mut out = Vec::new();
        for (id, (font, characters)) in (first..).step_by(2).zip(&self.objects) {
            let font = names.get(*font).map_or("", |font| font);
            let letters = Letters::of(font);
            let mut name = String::new();
            for byte in font.bytes() {
                match byte {
                    b'0'..=b'9' | b'a'..=b'z' | b'-' | b'_' | b'.' => name.push(byte.into()),
                    _ => {
                        let _ = write!(name, "#{byte:02X}");
                    }
                }
            }
            let (mut widths, mut codes) = (String::new(), String::new());
            for character in characters {
                let width = letters.advance(*character).unwrap_or(0.0) * 1000.0;
                let _ = write!(widths, "{} ", (width * 100.0).round() / 100.0);
                let _ = write!(codes, "/uni{:04X} ", u32::from(*character));
            }
            let [ascent, descent, capitals] =
                letters.heights().map(|height| (height * 1000.0).round());
            out.push(format!(
                "<< /Type /Font /Subtype /TrueType /BaseFont /{name} /FirstChar {FIRST} /LastChar {} \
                 /Widths [{}] /FontDescriptor {} 0 R \
                 /Encoding << /Type /Encoding /Differences [{FIRST} {}] >> >>",
                FIRST + characters.len().saturating_sub(1),
                widths.trim_end(),
                id + 1,
                codes.trim_end()
            ));
            out.push(format!(
                "<< /Type /FontDescriptor /FontName /{name} /Flags {} /FontBBox [0 -{descent} 1000 {ascent}] \
                 /ItalicAngle 0 /Ascent {ascent} /Descent -{descent} /CapHeight {capitals} /StemV 80 >>",
                letters.flags()
            ));
        }
        out
    }
}

/// Letters as text objects, each of no more than [`WORDS`] of one object of a font.
fn write(out: &mut String, codes: &mut Codes, letters: Letters, words: &Words, map: Map) {
    let coded: Vec<_> = (words.string.chars())
        .map(|character| (character, codes.code(words.font, character)))
        .collect();
    let mut x = 0.0;
    for run in coded
        .chunk_by(|(_, (a, _)), (_, (b, _))| a == b)
        .flat_map(|run| run.chunks(WORDS))
    {
        let Some((_, (object, _))) = run.first() else {
            continue;
        };
        let at = map.apply(Point { x, y: 0.0 });
        let _ = write!(out, "BT /F{object} 1 Tf ");
        if words.spacing != 0.0 {
            fine(out, words.spacing);
            out.push_str("Tc ");
        }
        for part in [map.a, map.b, map.c, map.d] {
            fine(out, part);
        }
        numbers(out, &[at.x, at.y]);
        out.push_str("Tm <");
        for (character, (_, code)) in run {
            let _ = write!(out, "{code:02X}");
            x += letters.advance(*character).unwrap_or(0.0) + words.spacing;
        }
        out.push_str("> Tj ET\n");
    }
    if words.spacing != 0.0 {
        out.push_str("0 Tc\n");
    }
}

/// A number the letters of a line are multiplied by, finer than [`numbers`] has it.
fn fine(out: &mut String, value: f64) {
    let text = format!("{value:.7}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    out.push_str(if text == "-0" { "0" } else { text });
    out.push(' ');
}

/// The PDF of `paths`, made by [`DxfDrawing::paths`] of this `drawing` in `size`, its unit and scale, on
/// `background`, over them and, of hatches, under them of what [`DxfDrawing::beside`] made in the same;
/// `most` bounds the lists that tell how the lines are dashed.
pub(crate) fn page(
    drawing: &DxfDrawing,
    paths: &[Path],
    beside: Beside<'_>,
    size: (DxfUnit, f64),
    background: Background,
    most: [usize; 2],
    stopped: &Stopped,
) -> Result<Paged, Unpaged> {
    let Beside {
        mut items,
        mut left_out,
        mut hatches,
        mut hatches_left_out,
    } = beside;
    let own = extent(paths, stopped)?;
    if own.as_ref().is_some_and(|b| !fits(b)) {
        return Err(Unpaged::Far);
    }
    let lists_of = |hatches: &[Hatched], items: &[Item], dashes: bool| {
        lists(
            drawing,
            (hatches, items),
            size,
            background,
            (most, dashes),
            stopped,
        )
    };
    let mut lists = lists_of(&hatches, &items, true)?;
    let mut undashed = lists == Lists::TooLarge;
    if undashed && !(hatches.is_empty() && items.is_empty()) {
        // With no list the drawer would show no fill: the colors alone, else the lines alone.
        lists = lists_of(&hatches, &items, false)?;
        if lists == Lists::TooLarge {
            left_out.extend(items.drain(..).map(|item| item.of));
            hatches_left_out += hatches.drain(..).count();
            lists = lists_of(&[], &[], true)?;
            undashed = lists == Lists::TooLarge;
        }
    }
    let lists = &lists;
    // One at a time from the box of the lines: what would make the page too large is not on it.
    let mut whole = own.unwrap_or(Bbox::of_points([]));
    let on: Vec<bool> = (items.iter())
        .map(|item| {
            let mut wider = whole;
            widen(&mut wider, item.drawn.path());
            let fit = fits(&wider);
            if fit {
                whole = wider;
            }
            fit
        })
        .collect();
    let off = items.iter().zip(&on).filter(|(_, on)| !**on);
    left_out.extend(off.map(|(item, _)| item.of));
    let own = own.or((whole.x0 <= whole.x1).then_some(whole));
    // A hatch by the box of its loops, once all else has its place.
    let hatches: Vec<(Hatched, bool)> = (hatches.into_iter())
        .map(|hatch| {
            let b = hatch.around;
            let wider = Bbox {
                x0: whole.x0.min(b.x0),
                y0: whole.y0.min(b.y0),
                x1: whole.x1.max(b.x1),
                y1: whole.y1.max(b.y1),
            };
            let fit = fits(&wider);
            if fit {
                whole = wider;
            }
            (hatch, fit)
        })
        .collect();
    hatches_left_out += hatches.iter().filter(|(_, on)| !on).count();
    let hollow = |why: Hollow| {
        let on = hatches.iter().filter(|(_, on)| *on);
        on.filter(|(hatch, _)| hatch.hollow == Some(why)).count()
    };
    let [untold, many] = [Hollow::Untold, Hollow::Many].map(hollow);
    if whole.x0 > whole.x1 {
        return Err(Unpaged::Empty);
    }
    let own = own.unwrap_or(whole);
    let b = &whole;
    let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
    let m = (w.max(h) * MARGIN).max(MARGIN_LEAST);
    let size = [w + 2.0 * m, h + 2.0 * m];
    let shift = Point {
        x: m - b.x0,
        y: m - b.y0,
    };
    // The lists that tell the drawer which lines of the patterns to show, one for those alike.
    let mut ranks: Vec<Rank> = Vec::new();
    let mut rank_at: HashMap<Rank, usize> = HashMap::new();
    let mut parts = Vec::new();
    for (hatch, on) in &hatches {
        parts.extend(hatch.parts.iter().map(|part| {
            let what = match part {
                Part::Outline(path) => What::Stroke(path),
                Part::Solid(path) => What::Solid(path),
                Part::Lines(rank, path) => {
                    let at = *rank_at.entry(*rank).or_insert_with(|| {
                        ranks.push(*rank);
                        ranks.len() - 1
                    });
                    What::Lines(at, path)
                }
            };
            (hatch.shown, what, *on)
        }));
    }
    let things = (parts.into_iter())
        .chain(
            (drawing.drawn().zip(paths)).map(|(line, path)| (line.shown, What::Stroke(path), true)),
        )
        .chain((items.iter().zip(on)).map(|(item, on)| {
            let what = match &item.drawn {
                Drawn::Line(_, path) => What::Stroke(path),
                Drawn::Fill(path) => What::Fill(path),
                Drawn::Words(words, map, _) => What::Words(words, *map),
            };
            (item.shown, what, on)
        }));
    let mut codes = Codes::default();
    let fonts = &drawing.aside.fonts;
    let (content, used) = content(
        things,
        background,
        lists,
        size,
        shift,
        (&mut codes, fonts),
        stopped,
    )?;

    // The catalog, the pages, the page and its content, then a group for each layer.
    const GROUPS: usize = 5;
    let own_layers = drawing.layers.iter().map(|layer| (&layer.name, layer.off));
    let layers: Vec<_> = own_layers
        .chain(drawing.aside.layers.iter().map(|name| (name, false)))
        .enumerate()
        .filter(|(place, _)| used.contains(place))
        .zip(GROUPS..)
        .map(|((place, layer), id)| (place, layer, id))
        .collect();
    let refs = |off_alone: bool| -> String {
        (layers.iter())
            .filter(|(_, (_, off), _)| *off || !off_alone)
            .map(|(.., id)| format!("{id} 0 R "))
            .collect()
    };
    let mut names: String = (layers.iter())
        .map(|(place, _, id)| format!("/L{place} {id} 0 R "))
        .collect();
    if let Lists::Of { lists, .. } = lists {
        for (i, list) in lists.iter().enumerate() {
            let _ = write!(names, "/D{i} {list} ");
        }
    }
    for (i, rank) in ranks.iter().enumerate() {
        let _ = write!(names, "/H{i} << ");
        if let Some(widest) = rank.widest {
            names.push_str("/Widest ");
            numbers(&mut names, &[f64::from(widest) / 1.0e4]);
        }
        names.push_str(if rank.dashes {
            "/Dashes true >> "
        } else {
            ">> "
        });
    }
    let after = GROUPS + layers.len();
    let mut fonts: String = (0..codes.objects.len())
        .map(|at| format!("/F{at} {} 0 R ", after + 2 * at))
        .collect();
    if !fonts.is_empty() {
        fonts = format!(" /Font << {fonts}>>");
    }
    let [all, off] = [refs(false), refs(true)];
    let [all, off] = [all.trim_end(), off.trim_end()];
    let mut media = String::new();
    numbers(&mut media, &[0.0, 0.0, size[0], size[1]]);
    let mut art = String::new();
    let [left, bottom] = [m + own.x0 - b.x0, m + own.y0 - b.y0];
    let [right, top] = [m + own.x1 - b.x0, m + own.y1 - b.y0];
    numbers(&mut art, &[left, bottom, right, top]);
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [{all}] \
             /D << /Order [{all}] /OFF [{off}] >> >> >>"
        ),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [{}] /ArtBox [{}] \
             /Resources << /Properties << {names}>>{fonts} >> /Contents 4 0 R >>",
            media.trim_end(),
            art.trim_end()
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    objects.extend(layers.iter().map(|(_, (name, _), _)| {
        let name: String = (readable(name).encode_utf16())
            .map(|unit| format!("{unit:04X}"))
            .collect();
        format!("<< /Type /OCG /Name <FEFF{name}> >>")
    }));
    objects.extend(codes.written(&drawing.aside.fonts, after));

    let mut pdf = "%PDF-1.7\n".to_string();
    let mut xref = String::new();
    for (id, object) in (1..).zip(&objects) {
        let _ = writeln!(xref, "{:010} 00000 n ", pdf.len());
        let _ = writeln!(pdf, "{id} 0 obj\n{object}\nendobj");
    }
    let (count, start) = (objects.len() + 1, pdf.len());
    let _ = write!(
        pdf,
        "xref\n0 {count}\n0000000000 65535 f \n{xref}\
         trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    );
    Ok(Paged {
        pdf: pdf.into_bytes(),
        lines: own,
        undashed,
        left_out,
        hatches_left_out,
        untold,
        many,
        letters: !codes.objects.is_empty(),
    })
}

fn fits(b: &Bbox) -> bool {
    b.x1 - b.x0 <= SIDE_MAX && b.y1 - b.y0 <= SIDE_MAX
}

/// The page's content, and the places of the layers it shows: of `things`, in the order of the lists,
/// what each is shown by, what it is and whether it is on the page.
fn content<'a>(
    things: impl Iterator<Item = (Shown, What<'a>, bool)>,
    background: Background,
    lists: &Lists,
    [width, height]: [f64; 2],
    shift: Point,
    (codes, fonts): (&mut Codes, &[String]),
    stopped: &Stopped,
) -> Result<(String, BTreeSet<usize>), Unpaged> {
    let mut out = String::new();
    if background == Background::Black {
        out.push_str("0 g ");
        numbers(&mut out, &[0.0, 0.0, width, height]);
        out.push_str("re f\n");
    }
    // Width 0 is the thinnest line of the device, one pixel at every zoom (ISO 32000-2, 8.4.3.2). The
    // standard advises against it, for it depends on the device: here that is what is wanted, and this
    // PDF is View's alone, never saved.
    out.push_str("0 w 1 j 1 J\n");
    let short = SHORT.max(width.max(height) * SHORT_PART);
    let mut used = BTreeSet::new();
    // What the last path was shown by and painted as, and the lists of its levels: that of a hatch's
    // lines, then that of every thing.
    let mut last: Option<(Shown, Paint)> = None;
    let mut level = None;
    for (i, (shown, what, on)) in things.enumerate() {
        if i % PATHS_A_LOOK == 0 && stopped.is_set() {
            return Err(Unpaged::Stopped);
        }
        if !on {
            continue;
        }
        let paint = what.paint();
        let hatch = match what {
            What::Lines(at, _) => Some(at),
            _ => None,
        };
        let list = match lists {
            Lists::Of { of, .. } => of.get(i).copied(),
            Lists::None | Lists::TooLarge => None,
        };
        let list = list.map(|list| (hatch, list));
        let same = last.is_some_and(|(last, _)| last.layer == shown.layer);
        if !(same && level == list) {
            close(&mut out, level.take());
        }
        if !same {
            if last.is_some() {
                out.push_str("EMC\n");
            }
            let _ = writeln!(out, "/OC /L{} BDC", shown.layer);
            used.insert(shown.layer);
        }
        if !same || last.is_some_and(|(last, was)| last.color != shown.color || was != paint) {
            let color = stroke(match paint {
                Paint::Stroke | Paint::Fill => color_on(background, shown.color),
                Paint::Solid => color_of_solid(background, shown.color),
            });
            numbers(&mut out, &color);
            out.push_str(match (color.len(), paint != Paint::Stroke) {
                (1, false) => "G\n",
                (_, false) => "RG\n",
                (1, true) => "g\n",
                (_, true) => "rg\n",
            });
        }
        last = Some((shown, paint));
        // Marked content of View's own, which `ifpdf-view-drawing` finds by this tag (`dashes.rs`
        // there): a PDF reader passes it over (ISO 32000-2, 14.6.1). So is the one round it, by which
        // the lines of a dense hatch are thinned.
        if let Some((hatch, line)) = list.filter(|_| level.is_none()) {
            if let Some(hatch) = hatch {
                let _ = writeln!(out, "/IFPDFHatch /H{hatch} BDC");
            }
            let _ = writeln!(out, "/{LINES_TAG} /D{line} BDC");
            level = list;
        }
        match what {
            What::Stroke(path) => draw(&mut out, path, shift, short, "S\n"),
            What::Fill(path) => draw(&mut out, path, shift, 0.0, "f\n"),
            What::Solid(path) => draw(&mut out, path, shift, 0.0, "f*\n"),
            What::Lines(_, path) => draw(&mut out, path, shift, 0.0, "S\n"),
            What::Words(words, map) => {
                let letters = Letters::of(fonts.get(words.font).map_or("", |font| font));
                let map = Map {
                    e: map.e + shift.x,
                    f: map.f + shift.y,
                    ..map
                };
                write(&mut out, codes, letters, words, map);
            }
        }
    }
    close(&mut out, level);
    if last.is_some() {
        out.push_str("EMC");
    }
    Ok((out, used))
}

/// Ends the levels of a thing: that of its list, and round it that of a hatch.
fn close(out: &mut String, level: Option<(Option<usize>, usize)>) {
    if let Some((hatch, _)) = level {
        out.push_str(if hatch.is_some() {
            "EMC\nEMC\n"
        } else {
            "EMC\n"
        });
    }
}

/// One path, painted by `operator`; one smaller than `short` on both sides with a point at its start, in
/// a subpath of its own before it: the round cap marks the pixel it is in.
fn draw(out: &mut String, path: &Path, shift: Point, short: f64, operator: &str) {
    let mut b = Bbox::of_points([]);
    widen(&mut b, path);
    if let Some(&Segment::MoveTo(p)) = path.0.first()
        && b.x1 - b.x0 < short
        && b.y1 - b.y0 < short
    {
        for operator in ["m ", "l "] {
            numbers(out, &[p.x + shift.x, p.y + shift.y]);
            out.push_str(operator);
        }
    }
    for segment in &path.0 {
        let (points, operator): (&[Point], _) = match segment {
            Segment::MoveTo(p) => (std::slice::from_ref(p), "m "),
            Segment::LineTo(p) => (std::slice::from_ref(p), "l "),
            Segment::CurveTo(a, b, c) => (&[*a, *b, *c], "c "),
            Segment::Close => (&[], "h "),
        };
        for p in points {
            numbers(out, &[p.x + shift.x, p.y + shift.y]);
        }
        out.push_str(operator);
    }
    out.push_str(operator);
}

/// Numbers with a space after each, at most 4 decimals (0.00004 mm).
pub(crate) fn numbers(out: &mut String, values: &[f64]) {
    for value in values {
        let start = out.len();
        let _ = write!(out, "{value:.4}");
        let kept = out.trim_end_matches('0').trim_end_matches('.').len();
        out.truncate(kept.max(start));
        if out.get(start..) == Some("-0") {
            out.truncate(start);
            out.push('0');
        }
        out.push(' ');
    }
}

/// A channel of 255 as a PDF has it.
fn part(channel: u8) -> f64 {
    f64::from(channel) / 255.0
}

/// The operands of the stroking color: one for `G`, for a gray is of black ink alone, else the three
/// of `RG`.
pub(crate) fn stroke(rgb: [u8; 3]) -> Vec<f64> {
    match rgb {
        [r, g, b] if r == g && g == b => vec![part(r)],
        rgb => rgb.map(part).to_vec(),
    }
}

/// The color a line shown by this one has on `background`. Color 7 and a line with no color are the
/// background's opposite; and a line of the very color of the ground would be no line, so it is the
/// opposite too: 255 and a white true color are black on white, a black one is white on black.
pub(crate) fn color_on(background: Background, shown: Option<Color>) -> [u8; 3] {
    const BLACK: [u8; 3] = [0; 3];
    const WHITE: [u8; 3] = [u8::MAX; 3];
    let file = match shown {
        Some(Color::Rgb(rgb)) => rgb,
        Some(Color::Number(number)) => color(Some(number)),
        None => color(None),
    };
    match (background, shown) {
        (Background::Black, _) if file == BLACK => WHITE,
        (Background::White, _) if file == WHITE => BLACK,
        (Background::Darkened, Some(Color::Number(0 | 7)) | None) => BLACK,
        (Background::Darkened, _) => darkened(file),
        _ => file,
    }
}

/// The color of a solid hatch: the file's on every ground, for the lines on it are told from it by
/// theirs; only number 7 and none are the ground's opposite.
pub(crate) fn color_of_solid(background: Background, shown: Option<Color>) -> [u8; 3] {
    match shown {
        Some(Color::Rgb(rgb)) => rgb,
        Some(Color::Number(number)) if !matches!(number, 0 | 7) => color(Some(number)),
        _ => color_on(background, shown),
    }
}

/// A color lighter than [`LIGHTEST`] brought down to it, its hue kept: the linear channels are
/// scaled together. Rounded down, so the contrast of the numbers to white is never under 3.
fn darkened(rgb: [u8; 3]) -> [u8; 3] {
    let linear = rgb.map(|channel| match part(channel) {
        low if low <= 0.04045 => low / 12.92,
        channel => ((channel + 0.055) / 1.055).powf(2.4),
    });
    let [r, g, b] = linear;
    // The relative luminance (<https://www.w3.org/TR/WCAG22/#dfn-relative-luminance>).
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luminance <= LIGHTEST {
        return rgb;
    }
    linear.map(|channel| {
        let encoded = match channel * LIGHTEST / luminance {
            low if low <= 0.003_130_8 => low * 12.92,
            channel => 1.055 * channel.powf(1.0 / 2.4) - 0.055,
        };
        (255.0 * encoded).floor() as u8
    })
}

/// The color of a number of group code 62, the
/// white of 7 and of no color for a black background.
fn color(number: Option<u8>) -> [u8; 3] {
    const FULL: u8 = u8::MAX;
    match number {
        Some(1) => [FULL, 0, 0],
        Some(2) => [FULL, FULL, 0],
        Some(3) => [0, FULL, 0],
        Some(4) => [0, FULL, FULL],
        Some(5) => [0, 0, FULL],
        Some(6) => [FULL, 0, FULL],
        Some(8) => [128; 3],
        Some(9) => [192; 3],
        Some(n @ 10..=249) => {
            // 24 hues by 15 degrees, each at five strengths, pure and pale.
            let strength = match n % 10 / 2 {
                0 => 1.0,
                1 => 0.65,
                2 => 0.5,
                3 => 0.3,
                _ => 0.15,
            };
            let least = if n % 2 == 1 { 0.5 } else { 0.0 };
            // The hue in sixths of the circle, 0 red.
            let hue = f64::from(n / 10 - 1) / 4.0;
            // 1 within a sixth of the channel's own hue, falling to 0 over the next.
            [0.0, 2.0, 4.0].map(|own: f64| {
                let away = (hue - own).abs();
                let pure = (2.0 - away.min(6.0 - away)).clamp(0.0, 1.0);
                (255.0 * strength * (least + (1.0 - least) * pure)).round() as u8
            })
        }
        Some(n @ 250..=254) => [GRAYS.get(usize::from(n - 250)).copied().unwrap_or(FULL); 3],
        Some(0 | 7 | 255) | None => [FULL; 3],
    }
}

/// The least rectangle over the paths, none without one.
fn extent(paths: &[Path], stopped: &Stopped) -> Result<Option<Bbox>, Unpaged> {
    let mut b = Bbox::of_points([]);
    for (i, path) in paths.iter().enumerate() {
        if i % PATHS_A_LOOK == 0 && stopped.is_set() {
            return Err(Unpaged::Stopped);
        }
        widen(&mut b, path);
    }
    Ok((b.x0 <= b.x1).then_some(b))
}

/// `b` made wide enough for `path`, a curve by its extremes: its control points lie outside it.
pub(crate) fn widen(b: &mut Bbox, path: &Path) {
    let mut take = |p: Point| {
        b.x0 = b.x0.min(p.x);
        b.y0 = b.y0.min(p.y);
        b.x1 = b.x1.max(p.x);
        b.y1 = b.y1.max(p.y);
    };
    let mut at = Point { x: 0.0, y: 0.0 };
    for segment in &path.0 {
        match *segment {
            Segment::MoveTo(p) | Segment::LineTo(p) => {
                take(p);
                at = p;
            }
            Segment::CurveTo(p1, p2, p3) => {
                let x = [at.x, p1.x, p2.x, p3.x];
                let y = [at.y, p1.y, p2.y, p3.y];
                for t in turns(x).into_iter().chain(turns(y)) {
                    if t > 0.0 && t < 1.0 {
                        take(Point {
                            x: cubic(x, t),
                            y: cubic(y, t),
                        });
                    }
                }
                take(p3);
                at = p3;
            }
            Segment::Close => {}
        }
    }
}

/// The parameters where a cubic of one axis turns: the roots of its derivative, not finite where
/// there is none.
fn turns([p0, p1, p2, p3]: [f64; 4]) -> [f64; 2] {
    let a = p3 - 3.0 * p2 + 3.0 * p1 - p0;
    let b = 2.0 * (p2 - 2.0 * p1 + p0);
    let c = p1 - p0;
    let q = -0.5 * (b + (b * b - 4.0 * a * c).sqrt().copysign(b));
    [q / a, c / q]
}

/// A cubic of one axis at `t`.
fn cubic([p0, p1, p2, p3]: [f64; 4], t: f64) -> f64 {
    let s = 1.0 - t;
    s * s * s * p0 + 3.0 * s * s * t * p1 + 3.0 * s * t * t * p2 + t * t * t * p3
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aside::BOUNDS;
    use crate::hatches::tests::squares;
    use crate::line_types::LISTS;
    use crate::read_dxf;

    /// The pairs of `text`, written `code value` a line, as a DXF writes them.
    fn pairs(text: &str) -> String {
        (text.lines().map(str::trim).filter(|line| !line.is_empty()))
            .map(|line| {
                let (code, value) = line.split_once(' ').expect("a code and its value");
                format!("{code}\n{value}\n")
            })
            .collect()
    }

    fn line(layer: &str, color: &str, [x0, y0, x1, y1]: [f64; 4]) -> String {
        format!("0 LINE\n8 {layer}\n{color}\n10 {x0}\n20 {y0}\n11 {x1}\n21 {y1}\n")
    }

    /// The drawing of these sections.
    fn drawn(sections: [&str; 3]) -> DxfDrawing {
        scaled("1", sections)
    }

    /// The drawing of these sections with this `$LTSCALE`.
    fn scaled(types: &str, [tables, blocks, entities]: [&str; 3]) -> DxfDrawing {
        let section = |name: &str, inside: &str| format!("0 SECTION\n2 {name}\n{inside}0 ENDSEC\n");
        let tables = format!("0 TABLE\n2 LAYER\n{tables}0 ENDTAB\n");
        let text = section("HEADER", &format!("9 $LTSCALE\n40 {types}\n"))
            + &section("TABLES", &tables)
            + &section("BLOCKS", blocks)
            + &section("ENTITIES", entities)
            + "0 EOF\n";
        read_dxf(pairs(&text).as_bytes()).expect("a drawing")
    }

    /// The PDF of a drawing of these sections on `on`, a unit of it `mm` millimeters.
    fn paged(on: Background, sections: [&str; 3], mm: f64) -> Result<Vec<u8>, Unpaged> {
        written(&drawn(sections), on, mm, LISTS)
    }

    /// The PDF of a drawing on `on`, a unit of it `mm` millimeters, its lists no more than `most`.
    fn written(
        drawing: &DxfDrawing,
        on: Background,
        mm: f64,
        most: [usize; 2],
    ) -> Result<Vec<u8>, Unpaged> {
        Ok(made(drawing, on, mm, most)?.pdf)
    }

    /// The same, and what of the drawing is not on it.
    fn made(
        drawing: &DxfDrawing,
        on: Background,
        mm: f64,
        most: [usize; 2],
    ) -> Result<Paged, Unpaged> {
        let (unit, never) = (crate::DxfUnit::Millimeters, Stopped::never());
        let paths = drawing.paths(unit, mm).expect("its paths");
        let beside = (drawing.beside(unit, mm, BOUNDS.steps, &never)).expect("no stop");
        page(drawing, &paths, beside, (unit, mm), on, most, &never)
    }

    /// Millimeters in a point.
    const POINT: f64 = 25.4 / 72.0;

    /// The page of a drawing 100 x 40 points: the background, the runs of a layer, the colors, a
    /// block shown by the layer it is inserted on, the groups with the one that is off, the boxes.
    /// On white nothing is written under the lines, and color 7 is black. A layer's name is
    /// written with an escape in the drawing and as it is read in the PDF. Of two lines the one under
    /// 4 points both across and up begins with a point of its own.
    #[test]
    fn the_page_is_written() {
        const WALLS: &str = r"Стен\U+044B";
        let layer = |name: &str, color: i32| format!("0 LAYER\n2 {name}\n70 0\n62 {color}\n");
        let tables = layer("Red", 1) + &layer("Unused", 3) + &layer("Off", -8) + &layer(WALLS, 7);
        let blocks = "0 BLOCK\n2 INNER\n".to_string()
            + &line("0", "", [0.0, 0.0, 10.0, 0.0])
            + "0 ENDBLK\n0 BLOCK\n2 OUTER\n0 INSERT\n8 0\n2 INNER\n0 ENDBLK\n";
        let entities = line("Red", "", [0.0, 0.0, 100.0, 0.0])
            + &line("Red", "62 7", [100.0, 0.0, 100.0, 40.0])
            + &line(WALLS, "", [100.0, 40.0, 0.0, 40.0])
            + &line("Red", "", [0.0, 40.0, 0.0, 0.0])
            + &line("Off", "", [50.0, 0.0, 50.0, 40.0])
            + &line("Red", "", [50.0, 20.0, 53.0, 22.0])
            + &line("Red", "", [50.0, 20.0, 53.0, 25.0])
            + "0 INSERT\n8 Red\n2 INNER\n10 20\n20 10\n"
            + "0 INSERT\n8 Off\n2 OUTER\n10 20\n20 20\n";
        let on_black = "\
0 g 0 0 110 50 re f
0 w 1 j 1 J
/OC /L0 BDC
1 0 0 RG
5 5 m 105 5 l S
1 G
105 5 m 105 45 l S
EMC
/OC /L3 BDC
1 G
105 45 m 5 45 l S
EMC
/OC /L0 BDC
1 0 0 RG
5 45 m 5 5 l S
EMC
/OC /L2 BDC
0.502 G
55 5 m 55 45 l S
EMC
/OC /L0 BDC
1 0 0 RG
55 25 m 55 25 l 55 25 m 58 27 l S
55 25 m 58 30 l S
25 15 m 35 15 l S
EMC
/OC /L2 BDC
0.502 G
25 25 m 35 25 l S
EMC
endstream";
        let on_white = (on_black.replace("0 g 0 0 110 50 re f\n", "")).replace("\n1 G", "\n0 G");
        for (background, content) in [
            (Background::Black, on_black),
            (Background::White, &on_white),
            (Background::Darkened, &on_white),
        ] {
            let pdf = paged(background, [&tables, &blocks, &entities], POINT).expect("a page");
            let pdf = String::from_utf8(pdf).expect("text alone");
            let written = pdf.split_once("stream\n").expect("a stream").1;
            let written = written.split_once("\nendobj").expect("its end").0;
            assert_eq!(written, content, "{background:?}");
            for part in [
                "/MediaBox [0 0 110 50] /ArtBox [5 5 105 45] ",
                "/Properties << /L0 5 0 R /L2 6 0 R /L3 7 0 R >>",
                "/OCProperties << /OCGs [5 0 R 6 0 R 7 0 R] \
                 /D << /Order [5 0 R 6 0 R 7 0 R] /OFF [6 0 R] >> >>",
                "5 0 obj\n<< /Type /OCG /Name <FEFF005200650064> >>",
                "6 0 obj\n<< /Type /OCG /Name <FEFF004F00660066> >>",
                "7 0 obj\n<< /Type /OCG /Name <FEFF042104420435043D044B> >>",
            ] {
                assert!(pdf.contains(part), "{background:?}, {part}:\n{pdf}");
            }
        }
    }

    /// The boxes of the only page of `pdf`: the page's, then the drawing's.
    fn boxes(pdf: &[u8]) -> [Vec<f64>; 2] {
        let pdf = String::from_utf8_lossy(pdf);
        ["/MediaBox [", "/ArtBox ["].map(|name| {
            let after = pdf.split_once(name).expect("the box").1;
            let inside = after.split_once(']').expect("its end").0;
            (inside.split(' ').map(|n| n.parse().expect("a number"))).collect()
        })
    }

    /// The quarter from the end of the major axis to that of the minor of an ellipse with the half
    /// axes 200 and 100 turned by 30 degrees: x = 200 cos 30° cos t - 100 sin 30° sin t falls from
    /// 100√3 to -50, y = 200 sin 30° cos t + 100 cos 30° sin t rises from 100 to
    /// √(100² + (50√3)²) = 50√7 and falls to 50√3. And a drawing of no size has a page.
    #[test]
    fn the_extent_is_that_of_the_curves() {
        let root = f64::sqrt;
        let (major, quarter) = ([100.0 * root(3.0), 100.0], std::f64::consts::FRAC_PI_2);
        let ellipse = format!(
            "0 ELLIPSE\n8 0\n10 0\n20 0\n11 {}\n21 {}\n40 0.5\n41 0\n42 {quarter}\n",
            major[0], major[1]
        );
        let [_, art] = boxes(&paged(Background::Black, ["", "", &ellipse], POINT).expect("a page"));
        let size = [art[2] - art[0], art[3] - art[1]];
        let expected = [
            100.0 * root(3.0) + 50.0,
            50.0 * root(7.0) - 50.0 * root(3.0),
        ];
        for (size, expected) in size.iter().zip(expected) {
            assert!((size - expected).abs() < 0.001, "{size} and {expected}");
        }

        let point = "0 SPLINE\n8 0\n71 1\n40 0\n40 0\n40 1\n40 1\n10 7\n20 7\n10 7\n20 7\n";
        let [media, art] =
            boxes(&paged(Background::Black, ["", "", point], POINT).expect("a page"));
        assert_eq!(media, [0.0, 0.0, 2.0, 2.0]);
        assert_eq!(art, [1.0; 4]);
    }



    #[test]
    fn colors_follow_the_table() {
        let table = [
            (8, [0x80, 0x80, 0x80]),
            (9, [0xC0, 0xC0, 0xC0]),
            (11, [0xFF, 0x80, 0x80]),
            (22, [0xA6, 0x29, 0x00]),
            (33, [0xA6, 0x7C, 0x53]),
            (44, [0x80, 0x60, 0x00]),
            (66, [0x39, 0x4D, 0x00]),
            (77, [0x39, 0x4D, 0x26]),
            (109, [0x13, 0x26, 0x18]),
            (163, [0x53, 0x68, 0xA6]),
            (200, [0xBF, 0x00, 0xFF]),
            (231, [0xFF, 0x80, 0xBF]),
        ];
        for (number, rgb) in table {
            let found = color(Some(number));
            let near = found.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "{number}: {found:?} and {rgb:?}");
        }
    }

    /// Every number on the darkened background: a color whose contrast to white is 3 or more is the
    /// file's; another ends between 3 and 3.05, its linear channels in the file's proportion as
    /// near as the rounding lets them. On white the colors are the file's but for 255.
    #[test]
    fn light_lines_are_darkened() {
        let linear = |channel: f64| match channel / 255.0 {
            low if low <= 0.04045 => low / 12.92,
            channel => ((channel + 0.055) / 1.055).powf(2.4),
        };
        let contrast = |rgb: [u8; 3]| {
            let [r, g, b] = rgb.map(|channel| linear(f64::from(channel)));
            1.05 / (0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05)
        };
        let mut lighter = 0;
        for number in (0..=255).map(Some).chain([None]) {
            let shown = color_on(Background::Darkened, number.map(Color::Number));
            if matches!(number, Some(0 | 7) | None) {
                assert_eq!(shown, [0; 3], "{number:?}");
                continue;
            }
            let file = color(number);
            if contrast(file) >= 3.0 {
                assert_eq!(shown, file, "{number:?}");
                continue;
            }
            lighter += 1;
            let found = contrast(shown);
            assert!((3.0..3.05).contains(&found), "{number:?}: {found}");
            // Each channel was rounded down by less than one: the one factor all three were scaled
            // by lies between those its channel and the next one up would give.
            let factors = file.iter().zip(shown).filter(|(file, _)| **file > 0);
            let (least, most) =
                factors.fold((0.0_f64, f64::MAX), |(least, most), (file, shown)| {
                    let of = |up: f64| linear(f64::from(shown) + up) / linear(f64::from(*file));
                    (least.max(of(0.0)), most.min(of(1.0)))
                });
            assert!(least <= most, "{number:?}: {file:?} and {shown:?}");
            assert!((file.iter().zip(shown)).all(|(file, shown)| *file > 0 || shown == 0));
        }
        assert!(lighter > 0);
        let on = |background, number| color_on(background, Some(Color::Number(number)));
        assert_eq!(on(Background::Darkened, 2), [154, 154, 0]);
        assert_eq!(on(Background::White, 2), color(Some(2)));
        assert_eq!(on(Background::White, 255), [0; 3]);
    }

    /// The color each path of `pdf` is stroked with, in its order.
    fn strokes(pdf: &[u8]) -> Vec<[u8; 3]> {
        let pdf = String::from_utf8_lossy(pdf);
        let written = pdf.split_once("stream\n").expect("a stream").1;
        let mut color = None;
        let mut out = Vec::new();
        for line in written.lines().take_while(|line| *line != "endstream") {
            let channels = |numbers: &str| -> Vec<u8> {
                (numbers.split(' '))
                    .map(|n| (255.0 * n.parse::<f64>().expect("a number")).round() as u8)
                    .collect()
            };
            if let Some(rgb) = line.strip_suffix(" RG") {
                color = channels(rgb).try_into().ok();
            } else if let Some(gray) = line.strip_suffix(" G") {
                color = channels(gray).first().map(|&gray| [gray; 3]);
            } else if line.ends_with(" S") {
                out.push(color.expect("a color before the path"));
            }
        }
        out
    }

    /// A true color of a line, of its layer or of its insert is on the page in place of the number
    /// beside it, one of the ground's own color as its opposite, and a value that is no color
    /// leaves the number. What the reader gives out is that of the drawing without true colors.
    #[test]
    fn true_colors_are_shown() {
        let tables = "0 LAYER\n2 T\n70 0\n62 1\n420 1193046\n0 LAYER\n2 N\n70 0\n62 1\n";
        let at = |y: f64| [0.0, y, 9.0, y];
        let blocks = "0 BLOCK\n2 B\n".to_string()
            + &line("0", "", at(0.0))
            + &line("N", "62 0", at(1.0))
            + "0 ENDBLK\n";
        let entities = line("T", "", at(0.0))
            + &line("T", "62 5", at(1.0))
            + &line("N", "62 3\n420 255", at(2.0))
            + &line("N", "420 0", at(3.0))
            + &line("N", "420 16777215", at(4.0))
            + &line("N", "420 x", at(5.0))
            + &line("N", "420 16777216", at(6.0))
            + "0 INSERT\n8 T\n2 B\n20 7\n"
            + "0 INSERT\n8 N\n2 B\n20 9\n420 65280\n";
        let sections = [tables, &blocks, &entities];

        // 1193046 is 123456 in hexadecimal.
        let (layer, blue, red) = ([0x12, 0x34, 0x56], [0, 0, 255], [255, 0, 0]);
        let number = |n| color_on(Background::Darkened, Some(Color::Number(n)));
        for (background, black, white, green) in [
            (Background::Black, [255; 3], [255; 3], [0, 255, 0]),
            (Background::White, [0; 3], [0; 3], [0, 255, 0]),
            // As the numbers of these colors are.
            (Background::Darkened, [0; 3], number(255), number(3)),
        ] {
            let pdf = paged(background, sections, 1.0).expect("a page");
            let expected = [
                layer, blue, blue, black, white, red, red, // the lines
                layer, layer, // of the block on T
                red, green, // of the block on N
            ];
            assert_eq!(strokes(&pdf), expected, "{background:?}");
        }

        let plain = sections.map(|section| -> String {
            (section.lines().filter(|line| !line.starts_with("420 ")))
                .map(|line| format!("{line}\n"))
                .collect()
        });
        let [with, without] = [drawn(sections), drawn(plain.each_ref().map(String::as_str))];
        assert_eq!(with.groups, without.groups);
        assert_eq!(with.layers, without.layers);
        assert_eq!(with.notes, without.notes);
        assert_eq!(with.line_groups(), without.line_groups());
        let paths = |drawing: &DxfDrawing| drawing.paths(crate::DxfUnit::Millimeters, 1.0);
        assert_eq!(paths(&with), paths(&without));
    }

    /// An entry of the LTYPE table of these elements.
    fn line_type(name: &str, elements: &[&str]) -> String {
        let elements = elements.iter().map(|element| format!("49 {element}\n"));
        format!("0 LTYPE\n2 {name}\n") + &elements.collect::<String>()
    }

    /// The list each path of a page has, in its order; none where it stands in no level of View's.
    fn told(pdf: &[u8]) -> Vec<Option<String>> {
        let pdf = String::from_utf8_lossy(pdf);
        let (before, written) = pdf.split_once("stream\n").expect("a stream");
        let mut open = Vec::new();
        let mut out = Vec::new();
        for line in written.lines().take_while(|line| *line != "endstream") {
            if line.ends_with(" BDC") {
                open.push(line);
            } else if line == "EMC" {
                open.pop().expect("an open level");
            } else if line.ends_with(" S") {
                assert!(
                    open.first()
                        .is_some_and(|level| level.starts_with("/OC /L"))
                );
                out.push(open.get(1).map(|level| {
                    let name = level.strip_prefix("/IFPDFLine ").expect("the tag");
                    let name = name.replace(" BDC", " << ");
                    let list = before.split_once(&name).expect("its list").1;
                    list.split_once(" >>").expect("its end").0.to_string()
                }));
            }
        }
        assert_eq!(open.len(), 0);
        out
    }

    /// The type of a line is its own, its layer's or its insert's, and on layer 0 in a block that of
    /// the insert's layer; its size goes by `$LTSCALE` and group code 48; the elements side by side
    /// of one kind are one, and a dash comes first. A page with a dashed line tells every line's
    /// color, a solid one's too, in one level for lines alike.
    #[test]
    fn lines_tell_how_they_are_dashed() {
        let layer =
            |name: &str, line_type: &str| format!("0 LAYER\n2 {name}\n70 0\n62 1\n6 {line_type}\n");
        let tables = layer("0", "DOT")
            + &layer("S", "CONTINUOUS")
            + &layer("A", "dashed")
            + &line_type("Dashed", &["5", "-2.5"])
            + &line_type("DASHED", &["7", "-7"])
            + &line_type("DOT", &["-0.0", "-2"])
            + &line_type("LETTERS", &["5", "-2", "-2"])
            + &line_type("TURNED", &["-1", "3", "2", "-1"])
            + &line_type("ENDS", &["4", "-1", "2"]);
        let at = |y: f64| [0.0, y, 90.0, y];
        let blocks = "0 BLOCK\n2 B\n".to_string()
            + &line("S", "6 BYBLOCK", at(0.0))
            + &line("0", "", at(1.0))
            + "0 ENDBLK\n";
        let poly = |flags: i32| {
            format!("0 LWPOLYLINE\n8 A\n70 {flags}\n10 0\n20 9\n10 90\n20 9\n10 90\n20 99\n")
        };
        let entities = line("S", "6 dAShed", at(0.0))
            + &line("S", "6 DASHED", at(0.5))
            + &line("A", "", at(1.0))
            + &line("A", "48 0.5", at(2.0))
            + "0 INSERT\n8 A\n2 B\n6 ENDS\n"
            + &line("S", "6 LETTERS", at(3.0))
            + &line("S", "6 TURNED", at(4.0))
            + &poly(0)
            + &poly(128)
            + &line("S", "62 8", at(5.0));
        let drawing = scaled("2", [&tables, &blocks, &entities]);
        let pdf = written(&drawing, Background::White, POINT, LISTS).expect("a page");
        let dashed = "/Color [1 0 0] /Dash [10 5]";
        let corners = format!("{dashed} /Corners true");
        let expected = [
            dashed,
            dashed,
            dashed,
            "/Color [1 0 0] /Dash [5 2.5]",
            "/Color [1 0 0] /Dash [8 2 4 0]",
            dashed,
            "/Color [1 0 0] /Dash [10 8]",
            "/Color [1 0 0] /Dash [10 4]",
            &corners,
            dashed,
            "/Color [0.502]",
        ];
        assert_eq!(told(&pdf), expected.map(|list| Some(list.to_string())));
        let text = String::from_utf8(pdf).expect("text alone");
        let first = "/OC /L1 BDC\n1 0 0 RG\n/IFPDFLine /D0 BDC\n";
        let (_, run) = text.split_once(first).expect("the first level");
        let run = run.split_once("EMC\nEMC\n").expect("its end").0;
        assert_eq!(run.matches(" S\n").count(), 2, "{run}");

        let dot = scaled("1", [&tables, "", &line("0", "", at(0.0))]);
        let pdf = written(&dot, Background::White, POINT, LISTS).expect("a page");
        let expected = Some("/Color [1 0 0] /Dash [0 2]".to_string());
        assert_eq!(told(&pdf), [expected]);

        // For whom the paths are read, line types change nothing.
        let layers = tables.split("0 LTYPE").next().expect("the layers");
        let plain = scaled("2", [layers, &blocks, &entities]);
        assert_eq!(drawing.groups, plain.groups);
        assert_eq!(drawing.layers, plain.layers);
        assert_eq!(drawing.notes, plain.notes);
        assert_eq!(drawing.line_groups(), plain.line_groups());
        let paths = |drawing: &DxfDrawing| drawing.paths(crate::DxfUnit::Millimeters, 1.0);
        assert_eq!(paths(&drawing), paths(&plain));
        let pdf = written(&plain, Background::White, POINT, LISTS).expect("a page");
        assert!(!String::from_utf8_lossy(&pdf).contains("/IFPDFLine"));
    }

    /// No value of a line type refuses a drawing: a scale that is none is 1; a type with an element
    /// that is no number, or longer than any page, is solid, and the page is that of the drawing
    /// without it; an entry with too long a name is passed over.
    #[test]
    fn a_line_type_refuses_no_drawing() {
        let paged = |types: &str, own: &str, tables: &str| {
            let lines = line("0", &format!("6 T\n{own}"), [0.0, 0.0, 90.0, 0.0]);
            let drawing = scaled(types, [tables, "", &lines]);
            written(&drawing, Background::White, POINT, LISTS).expect("a page")
        };
        let good = line_type("T", &["5", "-2.5"]);
        let expected = Some("/Color [0] /Dash [5 2.5]".to_string());
        for (types, own) in [
            ("1", ""),
            ("abc", ""),
            ("1", "48 abc"),
            ("0", "48 -3"),
            ("1e999", ""),
        ] {
            let pdf = paged(types, own, &good);
            assert_eq!(told(&pdf), std::slice::from_ref(&expected), "{types} {own}");
        }
        let long = line_type(&"N".repeat(300), &["1", "-1"]) + &good;
        assert_eq!(told(&paged("1", "", &long)), [expected]);
        let none = paged("2", "", "");
        for elements in [
            ["abc", "-2.5"],
            ["1e308", "-2.5"],
            ["0.0001", "-0.0002"],
            ["5", "0"],
        ] {
            let pdf = paged("2", "", &line_type("T", &elements));
            assert!(pdf == none, "{elements:?}");
        }
    }

    /// Over either bound the page tells nothing of dashes and has all its lines.
    #[test]
    fn too_large_line_types_are_left_out() {
        let tables = line_type("A", &["1", "-1", "2", "-2"]) + &line_type("B", &["3", "-3"]);
        let at = |y: f64| [0.0, y, 90.0, y];
        let lines = line("0", "6 A", at(0.0)) + &line("0", "6 B", at(1.0));
        let drawing = drawn([&tables, "", &lines]);
        let lists = |most| {
            let pdf = written(&drawing, Background::White, POINT, most).expect("a page");
            told(&pdf).iter().map(Option::is_some).collect::<Vec<_>>()
        };
        // Two lists of 8 more than their 4 and 2 numbers.
        assert_eq!(lists([4, 22]), [true; 2]);
        assert_eq!(lists([3, 22]), [false; 2]);
        assert_eq!(lists([4, 21]), [false; 2]);
    }

    /// The picture of a dimension is its block, in the place, the layer and the colors an insert of it
    /// would have, and moved by its point 12 only where the block is not its own. It stands over the
    /// lines in a level of the page with its color, and the box of the drawing stays that of its lines.
    /// Where the lists are too large the dashes go first, then the dimensions.
    #[test]
    fn a_dimension_is_its_block() {
        let tables = "0 LAYER\n2 0\n70 0\n62 5\n0 LAYER\n2 Cut\n70 0\n62 1\n6 DASHED\n".to_string()
            + &line_type("DASHED", &["5", "-2.5"]);
        let blocks = "0 BLOCK\n2 ARROW\n0 SOLID\n8 0\n62 0\n".to_string()
            + "10 0\n20 0\n11 -3\n21 1\n12 -3\n22 -1\n0 ENDBLK\n0 BLOCK\n2 *D1\n"
            + &line("0", "", [0.0, 30.0, 100.0, 30.0])
            + &line("Deep", "", [0.0, 0.0, 0.0, 40.0])
            + "0 SOLID\n8 0\n62 0\n10 20\n20 10\n11 30\n21 10\n12 20\n22 20\n13 30\n23 20\n"
            + "0 INSERT\n8 0\n62 0\n2 ARROW\n10 50\n20 30\n41 2\n42 2\n50 90\n"
            + "0 POINT\n8 0\n10 500\n20 500\n0 ENDBLK\n0 BLOCK\n2 *D2\n"
            + &line("0", "", [60.0, 10.0, 70.0, 10.0])
            + "0 ENDBLK\n";
        let cut = line("Cut", "", [0.0, 0.0, 100.0, 0.0]);
        let dimension =
            |block: &str, more: &str| format!("0 DIMENSION\n8 Dims\n62 3\n2 {block}\n{more}");
        let entities = dimension("*D1", "70 32\n10 7\n20 7\n")
            + &dimension("*D2", "12 10\n22 15\n70 32\n")
            + &cut
            + &dimension("*D2", "12 10\n22 15\n70 0\n")
            + &dimension("*D3", "70 32\n");
        let drawing = drawn([&tables, &blocks, &entities]);
        assert_eq!(drawing.aside.without_picture, 1);
        assert_eq!(
            (drawing.aside.left_out, drawing.aside.notes.as_slice()),
            (0, [].as_slice())
        );

        let content = "\
0 w 1 j 1 J
/OC /L1 BDC
1 0 0 RG
/IFPDFLine /D0 BDC
5 5 m 105 5 l S
EMC
EMC
/OC /L2 BDC
0 G
/IFPDFLine /D1 BDC
5 35 m 105 35 l S
EMC
EMC
/OC /L3 BDC
0 G
/IFPDFLine /D1 BDC
5 5 m 5 45 l S
EMC
EMC
/OC /L2 BDC
0 1 0 rg
/IFPDFLine /D2 BDC
25 15 m 35 15 l 35 25 l 25 25 l h f
55 35 m 53 29 l 57 29 l 57 29 l h f
EMC
0 G
/IFPDFLine /D1 BDC
65 15 m 75 15 l S
75 30 m 85 30 l S
EMC
EMC
endstream";
        let sheet = made(&drawing, Background::White, POINT, LISTS).expect("a page");
        assert_eq!(sheet.left_out.len(), 0);
        let pdf = String::from_utf8(sheet.pdf).expect("text alone");
        let written = pdf.split_once("stream\n").expect("a stream").1;
        assert_eq!(written.split_once("\nendobj").expect("its end").0, content);
        assert!(
            pdf.contains("/MediaBox [0 0 110 50] /ArtBox [5 5 105 5] "),
            "{pdf}"
        );
        // The layer Deep, by its code units.
        assert!(
            pdf.contains("7 0 obj\n<< /Type /OCG /Name <FEFF0044006500650070>"),
            "{pdf}"
        );

        // The dashes have two numbers.
        let dashless = made(&drawing, Background::White, POINT, [1, LISTS[1]]).expect("a page");
        assert!(dashless.undashed && dashless.left_out.is_empty());
        let dashless = String::from_utf8(dashless.pdf).expect("text alone");
        let shown = |pdf: &str| pdf.split_once("xref\n").expect("its table").0.to_string();
        assert_eq!(shown(&dashless), shown(&pdf.replace(" /Dash [5 2.5]", "")));
        let small = made(&drawing, Background::White, POINT, [1, 1]).expect("a page");
        assert_eq!(small.left_out.len(), 3);
        let alone = drawn([&tables, "", &cut]);
        let alone = made(&alone, Background::White, POINT, [1, 1]).expect("a page");
        assert!(small.pdf == alone.pdf);
    }

    /// A solid beside a line of its color is filled in that color; with `$FILLMODE` 0, or with its
    /// corners in one line, it is its outline. A text goes on in a further text object after 250
    /// letters, from where they end, and in a further font after 224 different characters; the space
    /// between its letters is its own alone.
    #[test]
    fn texts_and_solids_are_written() {
        let content = |header: &str, entities: &str| -> String {
            let drawing = scaled(&format!("1\n{header}"), ["", "", entities]);
            let sheet = made(&drawing, Background::White, POINT, LISTS).expect("a page");
            assert_eq!(sheet.left_out.len(), 0);
            let pdf = String::from_utf8(sheet.pdf).expect("text alone");
            let content = pdf.split_once("stream\n").expect("a stream").1;
            content.split_once("\nendstream").expect("its end").0.into()
        };

        let red = line("0", "62 1", [0.0, 0.0, 100.0, 0.0]);
        let solid = "0 SOLID\n8 0\n62 1\n10 20\n20 10\n11 30\n21 10\n";
        let square = format!("{red}{solid}12 20\n22 20\n13 30\n23 20\n");
        let flat = format!("{red}{solid}12 40\n22 10\n13 50\n23 10\n");
        // Each path with the color it is painted in.
        let painted = |header: &str, entities: &str| -> Vec<String> {
            let (mut stroke, mut fill) = (String::new(), String::new());
            let mut out = Vec::new();
            for row in content(header, entities).lines() {
                let (rest, operator) = row.rsplit_once(' ').unwrap_or(("", row));
                match operator {
                    "G" | "RG" => stroke = rest.into(),
                    "g" | "rg" => fill = rest.into(),
                    "S" => out.push(format!("{stroke}: {row}")),
                    "f" => out.push(format!("{fill}: {row}")),
                    _ => {}
                }
            }
            out
        };
        let under = "1 0 0: 5 5 m 105 5 l S";
        let around = "1 0 0: 25 15 m 35 15 l 35 25 l 25 25 l h";
        assert_eq!(painted("", &square), [under, &format!("{around} f")]);
        let hollow = painted("9 $FILLMODE\n70 0\n", &square);
        assert_eq!(hollow, [under, &format!("{around} S")]);
        let along = "1 0 0: 25 15 m 35 15 l 55 15 l 45 15 l h S";
        assert_eq!(painted("", &flat), [under, along]);

        // The advances of an `H` and an `n` of Sans, of 1/2048 of the size;
        // the size is 2.048 points.
        const H: f64 = 1479.0;
        const N: f64 = 1139.0;
        let different: String = ('\u{100}'..'\u{1E0}').collect();
        let texts = format!(
            "0 MTEXT\n8 0\n10 0\n20 0\n40 1.409\n1 \\T2;{}\n",
            "H".repeat(251)
        ) + &format!("0 TEXT\n8 0\n10 0\n20 9\n40 1.409\n1 H{different}\n");
        // Of each text object the font, the space between letters, the start and the letters.
        let mut objects: Vec<(String, f64, f64, usize)> = Vec::new();
        let mut apart = 0.0;
        for row in content("", &texts).lines() {
            let words: Vec<&str> = row.split(' ').collect();
            let before = |operator: &str, by: usize| -> Option<&str> {
                let at = words.iter().position(|word| *word == operator)?;
                words.get(at.checked_sub(by)?).copied()
            };
            let number = |text: &str| -> f64 { text.parse().expect("a number") };
            apart = before("Tc", 1).map_or(apart, number);
            if let (Some(font), Some(x), Some(codes)) =
                (before("Tf", 2), before("Tm", 2), before("Tj", 1))
            {
                let letters = (codes.len() - "<>".len()) / 2;
                objects.push((font.into(), apart, number(x), letters));
            }
        }
        let found: Vec<_> = (objects.iter())
            .map(|(font, .., letters)| (font.as_str(), *letters))
            .collect();
        assert_eq!(found, [("/F0", 250), ("/F0", 1), ("/F0", 224), ("/F1", 1)]);
        for ((_, apart, ..), expected) in objects.iter().zip([N, N, 0.0, 0.0]) {
            assert!((apart * 2048.0 - expected).abs() < 1.0e-3, "{apart}");
        }
        let gone = objects[1].2 - objects[0].2;
        assert!((gone - 250.0 * (H + N) / 1000.0).abs() < 1.0e-3, "{gone}");
    }

    /// The hatches come first, those of blocks and of dimensions too, a pattern with its map: here mirrored
    /// and turned, twice as long along its lines. Only its lines stand in the level the drawer thins by,
    /// the middle one without a width. A solid is what its style leaves of the loops, in the color of the
    /// file on every ground. The drawing's box stays that of its lines, and is that of a hatch where there
    /// is nothing else.
    #[test]
    fn hatches_lie_under_the_lines() {
        let hatch = |head: &str, loops: &[[f64; 3]], more: &str| {
            squares(head, loops, more).replace(',', "\n")
        };
        let tables = "0 LAYER\n2 0\n70 0\n62 5\n0 LAYER\n2 Cut\n70 0\n62 1\n";
        let pattern = "75 0,76 1,78 1,53 0,43 0,44 0,45 1,46 4,79 2,49 3,49 -2";
        let blocks = "0 BLOCK\n2 P\n".to_string()
            + &hatch("8 0,62 0,10 0,20 0,70 0", &[[0.0, 0.0, 10.0]], pattern)
            + "0 ENDBLK\n0 BLOCK\n2 *D1\n"
            + &hatch(
                "8 0,62 0,10 0,20 0,70 1",
                &[[60.0, 10.0, 10.0]],
                "75 0,76 1",
            )
            + "0 ENDBLK\n";
        let cut = line("Cut", "", [0.0, 0.0, 100.0, 0.0]);
        let red = |solid: u8, loops: [f64; 3], more: &str| {
            hatch(&format!("8 Cut,62 1,10 0,20 0,70 {solid}"), &[loops], more)
        };
        let entities = cut.clone()
            + "0 INSERT\n8 Cut\n62 3\n2 P\n10 40\n20 40\n41 -2\n42 1\n50 90\n"
            + "0 DIMENSION\n8 Dims\n62 5\n2 *D1\n70 32\n"
            + &red(0, [80.0, 10.0, 10.0], "75 0,76 1")
            + &red(1, [80.0, 25.0, 5.0], "75 0,76 1,98 0,450 1");
        // The pattern covers s * 0.6 / 4 + s * s / 40 of its area, a third at 1.7258.
        let content = "\
0 w 1 j 1 J
/OC /L1 BDC
0 1 0 RG
/IFPDFHatch /H0 BDC
/IFPDFLine /D0 BDC
41 43 m 41 37 l 41 33 m 41 27 l S
EMC
EMC
/IFPDFHatch /H1 BDC
/IFPDFLine /D0 BDC
45 45 m 45 39 l 45 35 m 45 29 l 37 41 m 37 35 l 37 31 m 37 25 l S
EMC
EMC
EMC
/OC /L2 BDC
0 0 1 rg
/IFPDFLine /D1 BDC
65 15 m 75 15 l 75 25 l 65 25 l 65 15 l h f*
EMC
EMC
/OC /L1 BDC
1 0 0 RG
/IFPDFLine /D2 BDC
85 15 m 95 15 l 95 25 l 85 25 l 85 15 l h S
85 30 m 90 30 l 90 35 l 85 35 l 85 30 l h S
5 5 m 105 5 l S
EMC
EMC
endstream";
        let sheet = made(
            &drawn([tables, &blocks, &entities]),
            Background::White,
            POINT,
            LISTS,
        );
        let sheet = sheet.expect("a page");
        assert_eq!((sheet.left_out.len(), sheet.hatches_left_out), (0, 0));
        let pdf = String::from_utf8(sheet.pdf).expect("text alone");
        let written = pdf.split_once("stream\n").expect("a stream").1;
        assert_eq!(written.split_once("\nendobj").expect("its end").0, content);
        for told in [
            "/MediaBox [0 0 110 50] /ArtBox [5 5 105 5] ",
            "/H0 << /Dashes true >> /H1 << /Widest 1.72 /Dashes true >> ",
        ] {
            assert!(pdf.contains(told), "{told}: {pdf}");
        }

        // The rows of a page of these entities that paint or set a color to fill with, but for the ground.
        let painted = |on: Background, header: &str, entities: &str| -> Vec<String> {
            let drawing = scaled(&format!("1\n{header}"), [tables, &blocks, entities]);
            let pdf = written_of(made(&drawing, on, POINT, LISTS));
            assert!(header.is_empty() || !pdf.contains("/IFPDFHatch"), "{pdf}");
            let rows = pdf.lines().filter(|row| {
                [" S", " f*", " g", " rg"]
                    .iter()
                    .any(|end| row.ends_with(end))
            });
            rows.map(str::to_string).collect()
        };
        let [outer, middle, inner] = [
            "5 5 m 15 5 l 15 15 l 5 15 l 5 5 l h ",
            "7 7 m 13 7 l 13 13 l 7 13 l 7 7 l h ",
            "9 9 m 11 9 l 11 11 l 9 11 l 9 9 l h ",
        ];
        for (style, left) in [
            [inner, outer, middle].concat(),
            [outer, middle].concat(),
            outer.to_string(),
        ]
        .iter()
        .enumerate()
        {
            let loops = [[4.0, 4.0, 2.0], [0.0, 0.0, 10.0], [2.0, 2.0, 6.0]];
            let solid = hatch(
                "8 0,62 2,10 0,20 0,70 1",
                &loops,
                &format!("75 {style},76 1"),
            );
            let rows = painted(Background::Black, "", &(cut.clone() + &solid));
            assert_eq!(
                rows[..2],
                ["1 1 0 rg".to_string(), format!("{left}f*")],
                "{style}"
            );
        }
        for (on, seventh) in [
            (Background::Black, "1 g"),
            (Background::White, "0 g"),
            (Background::Darkened, "0 g"),
        ] {
            for (color, expected) in [("420 16777215", "1 g"), ("420 0", "0 g"), ("62 7", seventh)]
            {
                let head = format!("8 0,{color},10 0,20 0,70 1");
                let solid = hatch(&head, &[[0.0, 0.0, 10.0]], "75 0,76 1");
                let rows = painted(on, "", &(cut.clone() + &solid));
                let at = rows
                    .iter()
                    .position(|row| row.ends_with("f*"))
                    .expect("a solid");
                assert_eq!(rows[at - 1], expected, "{color} {on:?}");
            }
        }
        // By their outline where the drawing shows no fill: no row but strokes.
        let hollow = painted(Background::White, "9 $FILLMODE\n70 0\n", &entities);
        assert_eq!(hollow.len(), 5);
        assert!(
            hollow
                .iter()
                .all(|row| row.ends_with(" l h S") || row.ends_with("105 5 l S"))
        );

        let alone = hatch("8 0,10 0,20 0,70 0", &[[20.0, 30.0, 10.0]], pattern);
        let [media, art] =
            boxes(&paged(Background::Black, ["", "", &alone], POINT).expect("a page"));
        assert_eq!(
            (media, art),
            (vec![0.0, 0.0, 12.0, 12.0], vec![1.0, 1.0, 11.0, 11.0])
        );
    }

    fn written_of(sheet: Result<Paged, Unpaged>) -> String {
        String::from_utf8(sheet.expect("a page").pdf).expect("text alone")
    }
}
