



use std::collections::{BTreeMap, HashMap};

use ifpdf_model::page_tree::PageTree;
use ifpdf_model::{Error, ObjId, Object, Value};

use crate::Document;
use crate::file_info::features_shown;
use crate::info::{self, DefSource, InkData, Pages};
use crate::intent_profile::decoded;
use crate::layers::{everything, holds, joined, unknown};

/// Process or spot. `All` is not a plate and is never listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InkKind {
    Process,
    Spot,
}

/// One plate of the document: whether its ink is declared and in use, [`DocumentInk`] tells.
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    /// The name as the gathering spells it (`ifpdf_info::name`, the engine's text of a PDF name),
    /// the same text the plates of a render get by the same function.
    pub name: String,
    pub kind: InkKind,
    /// The pages, as ranges `[first, last]` from 1, where the ink has a plate; `None` for a
    /// process ink, whose plates always exist.
    pub plates: Option<Pages>,
    /// Its CMYK at 100 %, each 0–1: a process ink's own; a spot ink's from its first definition
    /// (`InkDefData::equivalent`, the engine's `ifpdf_inks::equivalent`), `None` where the
    /// engine gives none (an alternate other than DeviceCMYK or DeviceGray).
    pub equivalent: Option<[f64; 4]>,
}

impl Ink {
    /// Whether the ink has a plate on `page` (from 1): a process ink always, a spot ink when one
    /// of its ranges holds the page. A spot ink with no plate anywhere is on no page.
    pub fn on_page(&self, page: usize) -> bool {
        match self.kind {
            InkKind::Process => true,
            InkKind::Spot => self.plates.as_ref().is_some_and(|ranges| {
                ranges.iter().any(|[first, last]| {
                    let first = usize::try_from(*first).unwrap_or(usize::MAX);
                    let last = usize::try_from(*last).unwrap_or(usize::MAX);
                    first <= page && page <= last
                })
            }),
        }
    }
}

/// The process inks in plate order.
pub const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

/// The plates of `gathered` in the document's plate order
/// (`InkData::order`): the four process inks first, which a render always has, declared or not,
/// then the spot inks; `All` dropped.
pub fn inks(gathered: &[InkData]) -> Vec<Ink> {
    let mut spots: Vec<&InkData> = gathered
        .iter()
        .filter(|ink| ink.kind == info::InkKind::Spot)
        .collect();
    spots.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
    let process = PROCESS.iter().enumerate().map(|(index, name)| {
        let mut equivalent = [0.0; 4];
        if let Some(channel) = equivalent.get_mut(index) {
            *channel = 1.0;
        }
        Ink {
            name: (*name).to_string(),
            kind: InkKind::Process,
            plates: None,
            equivalent: Some(equivalent),
        }
    });
    let spots = spots.into_iter().map(|ink| Ink {
        name: ink.name.clone(),
        kind: InkKind::Spot,
        plates: ink.plates.clone(),
        equivalent: ink.definitions.first().and_then(|first| first.equivalent),
    });
    process.chain(spots).collect()
}

/// One ink of the document as its list takes it. The four process inks always have one each,
/// declared or not.
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentInk {
    /// As [`Ink::name`].
    pub name: String,
    pub kind: InkKind,
    /// As [`Ink::equivalent`]; `None` too for a spot ink that only a form on a hidden layer has.
    pub equivalent: Option<[f64; 4]>,
    /// The document has the ink, used or not.
    pub declared: bool,
    /// The pages that use it, as `joined` gives them.
    in_use: Pages,
}

impl DocumentInk {
    /// Whether `page` (from 1) uses the ink, on a hidden layer too.
    pub fn on_page(&self, page: usize) -> bool {
        holds(&self.in_use, page)
    }
}

/// The inks of a document whose information is refused: the four process inks, on every page.
pub(crate) fn not_read() -> Vec<DocumentInk> {
    let all = [const { Pages::new() }; 4].map(|_| everything());
    document_inks(&[], &BTreeMap::new(), all, true, &[])
}

/// The inks of a file a format's reader gave, which is known whole.
pub(crate) fn of_format(gathered: &[InkData]) -> Vec<DocumentInk> {
    let painted = painted(gathered, &[]);
    let used = PROCESS.map(|name| painted.get(name).cloned().unwrap_or_default());
    document_inks(gathered, &painted, used, false, &[])
}

/// The inks of the PDF `document`, `engine` its model, by its information: `data` with the inks
/// under the layers, the forms and the features with every layer shown. Once `stopped` says so the
/// list is not whole.
pub(crate) fn of_pdf(
    document: &Document,
    engine: &ifpdf_model::Document,
    data: &info::Data,
    notes: &[info::Note],
    stopped: &dyn Fn() -> bool,
) -> Vec<DocumentInk> {
    let painted = painted(&data.inks, data.layer_inks.as_deref().unwrap_or_default());
    let of = |name: &str| painted.get(name).cloned().unwrap_or_default();
    // Where every ink is in use: `All` paints there, or the page is not known.
    let every = joined([of("All"), not_known(data, notes)].concat());
    let mut used = PROCESS.map(|name| joined([of(name), every.clone()].concat()));
    convert(document, engine, data, &mut used, stopped);
    // Overprint mode 1 leaves the components at zero of a color of four unmarked, in DeviceCMYK,
    // CalCMYK and the output intent's ICCBased (ISO 32000-2, 8.6.7, 8.6.5.7): the space tells of
    // all four.
    let four = data.color_spaces.iter().any(|space| {
        let drawn = |context: &info::Context| *context != info::Context::Smask;
        space.components == 4 && space.contexts.iter().any(drawn)
    });
    document_inks(&data.inks, &painted, used, four, &every)
}

/// The pages each ink is painted on, on a hidden layer too, by name: an entry for every ink that
/// has a record or is painted under a layer.
fn painted<'a>(gathered: &'a [InkData], layers: &'a [info::LayerInks]) -> BTreeMap<&'a str, Pages> {
    let mut painted: BTreeMap<&str, Pages> = BTreeMap::new();
    for ink in gathered {
        let pages = painted.entry(&ink.name).or_default();
        pages.extend(ink.painted.iter().flatten());
    }
    for ink in layers.iter().flat_map(|set| &set.inks) {
        painted.entry(&ink.name).or_default().extend(&ink.pages);
    }
    for pages in painted.values_mut() {
        *pages = joined(std::mem::take(pages));
    }
    painted
}

/// The process inks, in use on the pages `used` and all declared where `four`, then the spot inks:
/// those with a record, then by name those only `painted` has. Where `every` ink is in use, a spot
/// ink is that the page sets.
fn document_inks(
    gathered: &[InkData],
    painted: &BTreeMap<&str, Pages>,
    used: [Pages; 4],
    four: bool,
    every: &[[u32; 2]],
) -> Vec<DocumentInk> {
    let mut left = painted.clone();
    left.remove("All");
    let mut used = used.into_iter();
    let mut out = Vec::new();
    for ink in inks(gathered) {
        let own = left.remove(ink.name.as_str());
        let (declared, in_use) = match ink.kind {
            InkKind::Process => {
                let in_use = used.next().unwrap_or_default();
                (four || own.is_some() || !in_use.is_empty(), in_use)
            }
            InkKind::Spot => {
                let set = common(&joined(ink.plates.unwrap_or_default()), every);
                (true, joined([own.unwrap_or_default(), set].concat()))
            }
        };
        out.push(DocumentInk {
            name: ink.name,
            kind: ink.kind,
            equivalent: ink.equivalent,
            declared,
            in_use,
        });
    }
    out.extend(left.into_iter().map(|(name, in_use)| DocumentInk {
        name: name.to_string(),
        kind: InkKind::Spot,
        equivalent: None,
        declared: true,
        in_use,
    }));
    out
}

/// The pages of which it is not known what they paint: those the layers do not know, less the ones
/// they give for a JPEG 2000 image alone, where every such image has its `/ColorSpace`. A page that
/// hides something stays: a hidden image is not listed.
fn not_known(data: &info::Data, notes: &[info::Note]) -> Pages {
    let unknown = unknown(data, notes);
    if unknown == everything() {
        return unknown;
    }
    let jpx = |features: &Vec<String>| features.iter().any(|feature| feature == "image_jpx");
    let told = (data.pages.iter())
        .filter(|page| page.features.as_ref().is_some_and(jpx))
        .flat_map(|page| &page.numbers);
    let hiding = (data.features_shown.iter().flatten()).flat_map(|entry| &entry.pages);
    let lacking = (data.images.iter())
        .filter(|image| {
            image.roles.contains(&info::Role::Image) && image.space.is_none() && !image.image_mask
        })
        .flat_map(|image| &image.pages);
    let kept = joined(
        (data.unread.iter())
            .chain(hiding)
            .chain(lacking)
            .copied()
            .collect(),
    );
    without(&unknown, &without(&joined(told.copied().collect()), &kept))
}

/// What the conversion of a transparency group to the plates' space adds to the process inks in
/// use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Added {
    Nothing,
    Black,
    Four,
}

/// What the features of a page with every layer shown say of its groups.
#[derive(Clone, Copy, Default)]
struct Grouped {
    page: bool,
    /// A group of a form and an isolated one, not always the same.
    isolated: bool,
    /// A pattern's cell or a Type 3 glyph, whose forms the engine does not list.
    unlisted: bool,
}

impl Grouped {
    fn of(features: Option<&Vec<String>>) -> Grouped {
        let has = |name: &str| (features.into_iter().flatten()).any(|feature| feature == name);
        Grouped {
            page: has("page_group"),
            isolated: has("form_group") && has("group_isolated"),
            unlisted: has("tiling_colored") || has("tiling_uncolored") || has("text_type3"),
        }
    }
}

/// Adds to `used`, on the pages with one to three process inks in use, those that the conversion
/// of a transparency group gives: a group whose color space is not the plates' own is converted to
/// them (ISO 32000-2, 11.4.7 and Table 145, `CS`), which the engine's information does not follow.
fn convert(
    document: &Document,
    engine: &ifpdf_model::Document,
    data: &info::Data,
    used: &mut [Pages; 4],
    stopped: &dyn Fn() -> bool,
) {
    let all = (used.iter()).fold(everything(), |all, pages| common(&all, pages));
    let some = without(&joined(used.concat()), &all);
    let Some(features) = features_shown(data).filter(|_| !some.is_empty()) else {
        return;
    };
    // The first entry that holds a page is its own.
    let mut entries: Vec<(u32, usize, u32, Grouped)> = Vec::new();
    for (place, (pages, features)) in features.enumerate() {
        let grouped = Grouped::of(features);
        entries.extend(
            pages
                .iter()
                .map(|[first, last]| (*first, place, *last, grouped)),
        );
    }
    let shown = data.features_shown.as_ref().map_or(0, Vec::len);
    let (mut hiding, mut own): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .partition(|(_, place, ..)| *place < shown);
    hiding.sort_unstable_by_key(|(first, place, ..)| (*first, *place));
    own.sort_unstable_by_key(|(first, place, ..)| (*first, *place));
    let of = |entries: &[(u32, usize, u32, Grouped)], page: u32| {
        let at = entries.partition_point(|(first, ..)| *first <= page);
        let (_, _, last, grouped) = entries.get(at.checked_sub(1)?)?;
        (page <= *last).then_some(*grouped)
    };
    let mut plates = PlatesProfile {
        document,
        engine,
        held: HashMap::new(),
    };
    let mut forms = Forms::new(engine, data.forms.as_deref().unwrap_or_default());
    let tree = engine.page_tree();
    let (mut black, mut four) = (Pages::new(), Pages::new());
    for page in some.iter().flat_map(|[first, last]| *first..=*last) {
        if stopped() {
            return;
        }
        let Some(grouped) = of(&hiding, page).or_else(|| of(&own, page)) else {
            continue;
        };
        let mut added = Added::Nothing;
        if grouped.page {
            added = page_group(engine, &tree, &mut plates, page);
        }
        if grouped.isolated {
            let by_forms = match forms.on(&mut plates, page) {
                None if grouped.unlisted => Added::Four,
                found => found.unwrap_or(Added::Nothing),
            };
            added = added.max(by_forms);
        }
        match added {
            Added::Nothing => {}
            Added::Black => black.push([page, page]),
            Added::Four => four.push([page, page]),
        }
    }
    for (index, pages) in used.iter_mut().enumerate() {
        pages.extend(&four);
        if PROCESS.get(index) == Some(&"Black") {
            pages.extend(&black);
        }
        *pages = joined(std::mem::take(pages));
    }
}

/// Which profiles of the file are the one its plates are drawn in, by their bytes, as the engine
/// tells a profile it need not convert from: two streams may hold one profile.
struct PlatesProfile<'a> {
    document: &'a Document,
    engine: &'a ifpdf_model::Document,
    /// By the object of a stream, once read.
    held: HashMap<ObjId, bool>,
}

impl PlatesProfile<'_> {
    /// Whether the stream `id` holds that profile, [`Document::intent_profile`]. Without one the
    /// plates are drawn in the engine's built-in profile, which this crate does not have: no
    /// stream is told as that one, so a group in it adds all four. Nor is it known here that the
    /// Drawing crate refuses an intent's profile for its tables: a group in that one adds nothing.
    fn is(&mut self, id: ObjId) -> bool {
        let Some(Ok(own)) = self.document.intent_profile() else {
            return false;
        };
        let engine = self.engine;
        id == own.stream
            || *self.held.entry(id).or_insert_with(|| {
                // A longer profile is another one. A filter before the last may give more bytes
                // than the profile has, for its data may not compress.
                let most = own.bytes.len().saturating_mul(2);
                decoded(engine, id, most).is_ok_and(|bytes| crate::sha256(&bytes) == own.sha256)
            })
    }
}

/// The isolated groups of the forms the pages paint, each read once.
struct Forms<'a> {
    engine: &'a ifpdf_model::Document,
    forms: &'a [info::FormData],
    /// The page and the form of each placement, ascending; made at the first question.
    placed: Option<Vec<(u32, usize)>>,
    /// By form, once read: what its isolated group adds, none without one.
    read: HashMap<usize, Option<Added>>,
}

impl<'a> Forms<'a> {
    fn new(engine: &'a ifpdf_model::Document, forms: &'a [info::FormData]) -> Forms<'a> {
        Forms {
            engine,
            forms,
            placed: None,
            read: HashMap::new(),
        }
    }

    /// What the isolated groups of the forms on `page` add; none without one.
    fn on(&mut self, plates: &mut PlatesProfile<'_>, page: u32) -> Option<Added> {
        let (engine, forms) = (self.engine, self.forms);
        let placed = self.placed.get_or_insert_with(|| {
            let mut placed: Vec<(u32, usize)> = (forms.iter().enumerate())
                .flat_map(|(index, form)| form.placements.iter().map(move |on| (on.page, index)))
                .collect();
            placed.sort_unstable();
            placed.dedup();
            placed
        });
        let start = placed.partition_point(|(on, _)| *on < page);
        let here = placed.get(start..).unwrap_or_default().iter();
        let read = &mut self.read;
        here.take_while(|(on, _)| *on == page)
            .filter_map(|(_, index)| {
                *read.entry(*index).or_insert_with(|| {
                    let [number, generation] = forms.get(*index)?.id;
                    let id = ObjId::new(number, u16::try_from(generation).unwrap_or(u16::MAX));
                    isolated_group(engine, plates, id).unwrap_or(Some(Added::Four))
                })
            })
            .max()
    }
}

/// What the page's own group adds.
fn page_group(
    engine: &ifpdf_model::Document,
    tree: &PageTree<'_>,
    plates: &mut PlatesProfile<'_>,
    page: u32,
) -> Added {
    let page = usize::try_from(page).unwrap_or(usize::MAX);
    // The page's own dictionary alone: its boxes and resources cost more than all the rest here.
    let own = (tree.page(page).ok()).and_then(|(_, id)| engine.value(id).ok()?);
    let group = match own {
        Some(own) => value_of(engine, own.key(b"Group")).ok(),
        // A page written straight into its `/Kids`.
        None => (engine.page(page)).and_then(|page| Some(page.ok()?.group().ok()?.value)),
    };
    match group {
        Some(None) => Added::Nothing,
        Some(Some(group)) if group.dict().is_some() => space(engine, plates, &group),
        _ => Added::Four,
    }
}

/// What the group of the form `id` adds, none where it is not isolated: only an isolated one has a
/// color space of its own (ISO 32000-2, Table 145, `CS`).
fn isolated_group(
    engine: &ifpdf_model::Document,
    plates: &mut PlatesProfile<'_>,
    id: ObjId,
) -> Result<Option<Added>, Error> {
    let Some(form) = engine.value(id)? else {
        return Ok(Some(Added::Four));
    };
    let Some(group) = value_of(engine, form.key(b"Group"))? else {
        return Ok(None);
    };
    let isolated = value_of(engine, group.key(b"I"))?;
    let isolated = isolated.is_some_and(|value| value.object() == Some(&Object::Bool(true)));
    Ok(isolated.then(|| space(engine, plates, &group)))
}

/// What a conversion from the color space of `group` to the plates' adds.
fn space(engine: &ifpdf_model::Document, plates: &mut PlatesProfile<'_>, group: &Value) -> Added {
    let mut read = || -> Result<Added, Error> {
        let Some(space) = value_of(engine, group.key(b"CS"))? else {
            return Ok(Added::Nothing);
        };
        let family = match value_of(engine, space.item(0))? {
            Some(family) => family,
            None => space.clone(),
        };
        let Some(Object::Name(family)) = family.object() else {
            return Ok(Added::Four);
        };
        Ok(match family.as_bytes() {
            b"DeviceCMYK" => Added::Nothing,
            b"DeviceGray" => Added::Black,
            b"ICCBased" => {
                let profile = value_of(engine, space.item(1))?.and_then(|value| value.id());
                match profile.is_some_and(|profile| plates.is(profile)) {
                    true => Added::Nothing,
                    false => Added::Four,
                }
            }
            _ => Added::Four,
        })
    };
    read().unwrap_or(Added::Four)
}

/// The value itself, a reference followed; none for null and a missing object, which are an absent
/// key (ISO 32000-2, 7.3.7, 7.3.10). The model refuses a chain of references with no end.
fn value_of(engine: &ifpdf_model::Document, value: Option<Value>) -> Result<Option<Value>, Error> {
    let mut value = value;
    for _ in 0..REFERENCES {
        match value.as_ref().and_then(Value::object) {
            Some(Object::Ref(id)) => value = engine.value(*id)?,
            Some(Object::Null) => return Ok(None),
            _ => break,
        }
    }
    Ok(value)
}

/// The most references followed to one value.
const REFERENCES: usize = 16;

/// The pages of `of` that are not in `out`, both as [`joined`] gives them.
fn without(of: &[[u32; 2]], out: &[[u32; 2]]) -> Pages {
    let mut left = Pages::new();
    let mut out = out.iter().peekable();
    for &[first, last] in of {
        let mut next = Some(first);
        while let (Some(from), Some(&&[start, end])) = (next, out.peek()) {
            if end < from {
                out.next();
                continue;
            }
            if start > last {
                break;
            }
            if start > from {
                left.push([from, start - 1]);
            }
            next = end.checked_add(1).filter(|next| *next <= last);
        }
        left.extend(next.map(|from| [from, last]));
    }
    left
}

/// The pages in both, both as [`joined`] gives them.
fn common(one: &[[u32; 2]], other: &[[u32; 2]]) -> Pages {
    without(one, &without(one, other))
}

/// How far apart, in ten thousandths, two colors of an ink may stand and still be one written in
/// two ways: a table of 8 bits holds a value to 1/255.
const ONE_COLOR: i32 = 50;

/// How many different definitions of `ink` the file is told to have.
/// A Separation space and a `/Colorants` entry must agree (ISO 15930-7:2010,
/// 6.4.3.4; ISO 19005-2:2011, 6.2.4.4): every one counts, for the engine has merged the equal ones.
/// An entry of the source `devicen` is the ink's part in a mix, which stands beside a Separation in
/// many sound files: it counts only where its color and those of all counted are known and it is
/// none of them. With such entries alone the first with a color counts.
pub fn definitions_told(ink: &InkData) -> usize {
    let mixed = |one: &&info::InkDefData| one.source == DefSource::Devicen;
    // The engine gives four decimals.
    let color = |one: &info::InkDefData| -> Option<[i32; 4]> {
        let values = one.equivalent?;
        Some(values.map(|value| (value * 10_000.0).round() as i32))
    };
    let own = || ink.definitions.iter().filter(|one| !mixed(one));
    let mut told = own().count();
    // The colors counted by cells of the least step that tells two apart: the colors that may be
    // one with another are in its cell and those around it, however many a file lists.
    let cell = |color: [i32; 4]| color.map(|value| value.div_euclid(ONE_COLOR + 1));
    let mut counted: HashMap<[i32; 4], Vec<[i32; 4]>> = HashMap::new();
    for one in own() {
        let Some(color) = color(one) else {
            return told;
        };
        counted.entry(cell(color)).or_default().push(color);
    }
    for color in ink.definitions.iter().filter(mixed).filter_map(color) {
        let own = cell(color);
        let known = (0..81).any(|side: i32| {
            let [a, b, c, d] = own;
            let around = [
                a + side % 3 - 1,
                b + side / 3 % 3 - 1,
                c + side / 9 % 3 - 1,
                d + side / 27 - 1,
            ];
            counted.get(&around).is_some_and(|colors| {
                let one = |other: &[i32; 4]| {
                    let mut apart = color.iter().zip(other).map(|(a, b)| (a - b).abs());
                    apart.all(|apart| apart <= ONE_COLOR)
                };
                colors.iter().any(one)
            })
        });
        if !known {
            counted.entry(own).or_default().push(color);
            told += 1;
        }
    }
    told.max(ink.definitions.len().min(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{
        cmyk_profile, mix_first_pdf, names_pdf, page_pdf, separation, two_separations_pdf,
    };
    use crate::{FormatError, FormatFile, FormatInk, FormatPage};
    use ifpdf_host::Cancel;

    /// The names of the inks in use on page 1, then those only declared.
    fn told(inks: &[DocumentInk]) -> [Vec<&str>; 2] {
        assert!(inks.iter().map(|ink| ink.name.as_str()).take(4).eq(PROCESS));
        let names = |used: bool| {
            (inks.iter())
                .filter(|ink| ink.on_page(1) == used && (used || ink.declared))
                .map(|ink| ink.name.as_str())
                .collect()
        };
        assert!(inks.iter().all(|ink| ink.declared || !ink.on_page(1)));
        [names(true), names(false)]
    }

    /// the inks in use and those only declared, a file for each branch of the rules.
    /// Defects: an ink the document has that is missing or told as not on the page, and one it has
    /// not.
    #[test]
    fn the_inks_declared_and_in_use() {
        /// What it holds, its bytes, the inks in use and those only declared.
        type File<'a> = (&'a str, Vec<u8>, &'a [&'a str], &'a [&'a str]);
        const RECT: &str = "10 10 20 20 re f";
        const RGB: &str = "/Group << /S /Transparency /CS /DeviceRGB >>";
        const HIDDEN: &str = "/OCProperties << /OCGs [5 0 R] /D << /OFF [5 0 R] >> >>";
        const LAYER: (&str, Option<&[u8]>) = ("/Type /OCG /Name (Off)", None);
        const FORM: &str = "/Type /XObject /Subtype /Form /BBox [0 0 100 100]";
        const ALL: [&str; 4] = PROCESS;
        let cyan = separation("Cyan", [1.0, 0.0, 0.0, 0.0]);
        let spaces = |names: &str| format!("/Resources << /ColorSpace << {names} >> >>");
        let one_cyan = spaces(&format!("/C {cyan}"));
        let cyan_drawn = format!("/C cs 1 scn {RECT}");
        let black = format!("0 g {RECT}");
        let spot = separation("S", [0.0, 1.0, 0.0, 0.0]);
        let isolated = format!("{FORM} /Group << /S /Transparency /I true /CS /DeviceRGB >>");
        let isolated_hidden = format!("{isolated} /OC 5 0 R");
        let plain = format!("{FORM} /Group << /S /Transparency /CS /DeviceRGB >>");
        let spot_form = format!("{FORM} /OC 5 0 R /Resources << /ColorSpace << /S {spot} >> >>");
        let cell = "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 100 100] \
                    /XStep 100 /YStep 100 /Resources << /XObject << /F 6 0 R >> >>";
        let profile = cmyk_profile("The plates");
        let another = cmyk_profile("Another press");
        let unfit = {
            // Half its size in the field of the header.
            let mut whole = profile.clone();
            let half = u32::try_from(whole.len() / 2).expect("a small profile");
            whole[..4].copy_from_slice(&half.to_be_bytes());
            whole
        };
        let one_intent = |subtype: &str, object: u32| {
            format!(
                "<< /Type /OutputIntent /S /{subtype} /OutputConditionIdentifier (X) \
                 /DestOutputProfile {object} 0 R >>"
            )
        };
        let intent = format!("/OutputIntents [{}]", one_intent("GTS_PDFX", 5));
        // The first is not the one the plates are drawn by.
        let two_intents = format!(
            "/OutputIntents [{} {}]",
            one_intent("GTS_PDFA1", 5),
            one_intent("GTS_PDFX", 6)
        );
        // A gray under a page group in the profile of the object `group`; the profiles stand from 5.
        let grouped = |catalog: &str, group: u32, profiles: &[&[u8]]| {
            let objects: Vec<_> = (profiles.iter())
                .map(|bytes| ("/N 4", Some(*bytes)))
                .collect();
            let group = format!("/Group << /S /Transparency /CS [/ICCBased {group} 0 R] >>");
            page_pdf(catalog, &group, &black, &objects)
        };
        // Object 5 is the soft mask's group and 6 the state with it.
        let masked =
            |more: &str| format!("/ExtGState << /M 6 0 R >> /ColorSpace << /C {cyan} >> {more}");
        let mask = (
            "/Type /ExtGState /SMask << /S /Luminosity /G 5 0 R >>",
            None,
        );
        let files: [File<'_>; 20] = [
            (
                "a Separation Cyan",
                page_pdf("", &one_cyan, &cyan_drawn, &[]),
                &["Cyan"],
                &[],
            ),
            ("a gray", page_pdf("", "", &black, &[]), &["Black"], &[]),
            (
                "a gray under an RGB page group",
                page_pdf("", RGB, &black, &[]),
                &ALL,
                &[],
            ),
            (
                "a gray in an isolated RGB group on a hidden layer",
                page_pdf(
                    HIDDEN,
                    "/Resources << /XObject << /F 6 0 R >> >>",
                    "/F Do",
                    &[LAYER, (&isolated_hidden, Some(black.as_bytes()))],
                ),
                &ALL,
                &[],
            ),
            (
                "that group in a pattern's cell",
                page_pdf(
                    "",
                    "/Resources << /Pattern << /P 5 0 R >> >>",
                    &format!("/Pattern cs /P scn {RECT}"),
                    &[(cell, Some(b"/F Do")), (&isolated, Some(black.as_bytes()))],
                ),
                &ALL,
                &[],
            ),
            (
                "a gray beside groups that convert nothing",
                page_pdf(
                    "",
                    &format!(
                        "/Group << /S /Transparency /I true /CS /DeviceCMYK >> /Resources << {} >>",
                        masked("/XObject << /F 7 0 R >>")
                    ),
                    &format!("/F Do /M gs {black}"),
                    &[
                        (&isolated, Some(black.as_bytes())),
                        mask,
                        (&plain, Some(black.as_bytes())),
                    ],
                ),
                &["Black"],
                &[],
            ),
            (
                "a Separation Cyan under a gray page group",
                page_pdf(
                    "",
                    &format!("/Group << /S /Transparency /CS /DeviceGray >> {one_cyan}"),
                    &cyan_drawn,
                    &[],
                ),
                &["Cyan", "Black"],
                &[],
            ),
            (
                "a gray under a page group in the output intent's profile",
                grouped(&intent, 5, &[&profile]),
                &["Black"],
                &[],
            ),
            (
                "a gray under a page group in another profile",
                grouped(&intent, 6, &[&profile, &another]),
                &ALL,
                &[],
            ),
            (
                "a gray under a page group in the second intent's profile, the PDF/X one",
                grouped(&two_intents, 6, &[&another, &profile]),
                &["Black"],
                &[],
            ),
            (
                "a gray under a page group in the first intent's profile, not the PDF/X one",
                grouped(&two_intents, 5, &[&another, &profile]),
                &ALL,
                &[],
            ),
            (
                "a gray under a page group in the output intent's profile, which is unfit",
                grouped(&intent, 5, &[&unfit]),
                &ALL,
                &[],
            ),
            (
                "a gray under a page group in another stream of the output intent's profile",
                grouped(&intent, 6, &[&profile, &profile]),
                &["Black"],
                &[],
            ),
            (
                "the output intent's profile in overprint mode 1",
                page_pdf(
                    &intent,
                    "/Resources << /ColorSpace << /I [/ICCBased 5 0 R] >> /ExtGState << /O << \
                     /OP true /op true /OPM 1 >> >> >>",
                    &format!("/O gs /I cs 1 0 0 0 scn {RECT}"),
                    &[("/N 4", Some(&profile))],
                ),
                &["Cyan"],
                &["Magenta", "Yellow", "Black"],
            ),
            (
                "a CMYK color in a soft mask alone",
                page_pdf(
                    "",
                    &format!("/Resources << {} >>", masked("")),
                    &format!("/M gs {cyan_drawn}"),
                    &[
                        (&isolated, Some(format!("0 0 0 0.5 k {RECT}").as_bytes())),
                        mask,
                    ],
                ),
                &["Cyan"],
                &[],
            ),
            (
                "a CMYK color on a hidden layer",
                page_pdf(
                    HIDDEN,
                    "/Resources << /Properties << /L 5 0 R >> >>",
                    &format!("/OC /L BDC 0 1 0 0 k {RECT} EMC"),
                    &[LAYER],
                ),
                &ALL,
                &[],
            ),
            (
                "a spot ink in a form of a hidden layer",
                page_pdf(
                    HIDDEN,
                    "/Resources << /XObject << /F 6 0 R >> >>",
                    "/F Do",
                    &[
                        LAYER,
                        (&spot_form, Some(format!("/S cs 1 scn {RECT}").as_bytes())),
                    ],
                ),
                &["S"],
                &[],
            ),
            (
                "a spot ink set and not painted",
                page_pdf(
                    "",
                    &spaces(&format!("/S {spot} /C {cyan}")),
                    &format!("/S cs 1 scn {cyan_drawn}"),
                    &[],
                ),
                &["Cyan"],
                &["S"],
            ),
            (
                "that ink beside All",
                page_pdf(
                    "",
                    &spaces(&format!(
                        "/S {spot} /A {}",
                        separation("All", [1.0, 1.0, 1.0, 1.0])
                    )),
                    &format!("/S cs 1 scn /A cs 1 scn {RECT}"),
                    &[],
                ),
                &["Cyan", "Magenta", "Yellow", "Black", "S"],
                &[],
            ),
            ("an empty page", page_pdf("", "", "", &[]), &[], &[]),
        ];
        for (what, pdf, used, declared) in files {
            let info = Document::open(pdf).expect(what).info(&Cancel::new());
            let inks = &info.document_inks;
            assert_eq!(told(inks), [used.to_vec(), declared.to_vec()], "{what}");
        }

        // A JPEG 2000 image, by data made by hand, without its `/ColorSpace` and with one.
        let document = Document::open(page_pdf("", &one_cyan, &cyan_drawn, &[])).expect("opens");
        let info = document.info(&Cancel::new());
        let mut data = info.report.expect("the report").data;
        data.layer_inks = Some(Vec::new());
        for page in &mut data.pages {
            page.features = Some(vec!["image".to_string(), "image_jpx".to_string()]);
        }
        let space = info::SpaceData {
            family: "Separation".to_string(),
            components: Some(1),
            colorants: vec!["Cyan".to_string()],
        };
        for (space, used) in [(None, &ALL[..]), (Some(space), &["Cyan"])] {
            data.images = vec![info::ImageData {
                object: "9 0".to_string(),
                roles: vec![info::Role::Image],
                width: Some(1),
                height: Some(1),
                bits: Some(8),
                space,
                image_mask: false,
                contexts: vec![info::Context::Page],
                pages: vec![[1, 1]],
            }];
            let engine = document.engine().expect("a PDF");
            let inks = of_pdf(&document, engine, &data, &[], &|| false);
            assert_eq!(
                told(&inks),
                [used.to_vec(), Vec::new()],
                "a JPEG 2000 image"
            );
        }

        let reader = std::sync::Arc::new(TwoInks([
            FormatPage {
                name: None,
                size: [10.0, 10.0],
                bleed: None,
                trim: None,
                inks: vec![1],
            },
            FormatPage {
                name: None,
                size: [10.0, 10.0],
                bleed: None,
                trim: None,
                inks: vec![0],
            },
        ]));
        let info = Document::of_format(reader, 1, [0; 32], [0; 32], std::time::Duration::ZERO)
            .info(&Cancel::new());
        assert_eq!(told(&info.document_inks), [vec!["S"], vec!["Black"]]);
    }

    /// A reader's file of two pages with the inks Black and "S".
    struct TwoInks([FormatPage; 2]);

    impl FormatFile for TwoInks {
        fn format(&self) -> &str {
            "Two inks"
        }

        fn pages(&self) -> &[FormatPage] {
            &self.0
        }

        fn inks(&self) -> &[FormatInk] {
            static INKS: std::sync::LazyLock<[FormatInk; 2]> = std::sync::LazyLock::new(|| {
                ["Black", "S"].map(|name| FormatInk {
                    name: name.to_string(),
                    cmyk: None,
                })
            });
            &*INKS
        }

        fn draw(
            &self,
            _: usize,
            _: u32,
            _: [u32; 4],
            _: &Cancel,
        ) -> Result<Vec<Vec<u8>>, FormatError> {
            Err(FormatError::Canceled)
        }
    }




    #[test]
    fn the_inks_of_the_gathering() {
        let document = Document::open(names_pdf()).expect("names_pdf opens");
        let info = document.info(&ifpdf_host::Cancel::new());
        let listed = inks(info.inks().expect("the inks"));
        let names: Vec<&str> = listed.iter().map(|ink| ink.name.as_str()).collect();
        assert_eq!(names, ["Cyan", "Magenta", "Yellow", "Black", "Grün", "S2"]);
        let grun = &listed[4];
        assert_eq!(grun.kind, InkKind::Spot);
        assert!(grun.on_page(1) && !grun.on_page(2));
        let s2 = &listed[5];
        assert_eq!(
            [1, 2, 3, 4].map(|page| s2.on_page(page)),
            [false, true, true, false]
        );
        assert!(listed[0].on_page(3));
    }

    /// the definitions told, by lists made by hand and by the engine's reading of
    /// two files. Defects: a warning on a sound file, whose mix writes an ink's color in another
    /// way or stands first; a conflict passed over.
    #[test]
    fn the_definitions_told() {
        let one = |source, black: Option<f64>| info::InkDefData {
            source,
            alternate: "DeviceCMYK".to_string(),
            components: 4,
            function: Some(2),
            equivalent: black.map(|black| [0.0, 1.0, 0.0, black]),
            pages: vec![[1, 1]],
        };
        let own = |black| one(DefSource::Separation, black);
        let entry = |black| one(DefSource::Colorants, black);
        let mix = |black| one(DefSource::Devicen, black);
        let mut ink = InkData {
            name: "X".to_string(),
            kind: info::InkKind::Spot,
            plates: None,
            painted: None,
            dropped: None,
            order: 0,
            definitions: Vec::new(),
            mixing: Vec::new(),
        };
        for (definitions, told, what) in [
            (vec![own(Some(0.3)), entry(Some(0.3))], 2, "colorants"),
            (vec![own(Some(0.3)), mix(Some(0.304))], 1, "one color"),
            (vec![mix(Some(0.304)), own(Some(0.3))], 1, "a mix first"),
            (vec![own(Some(0.3)), mix(Some(0.5))], 2, "another color"),
            (vec![own(Some(0.3)), mix(None)], 1, "a mix not known"),
            (vec![mix(Some(0.3))], 1, "one mix"),
            (vec![mix(None)], 1, "one mix not known"),
            (vec![mix(Some(0.3)), mix(Some(0.3))], 1, "equal mixes"),
            (vec![mix(Some(0.3)), mix(Some(0.5))], 2, "mixes apart"),
            (
                vec![mix(None), mix(Some(0.3)), mix(Some(0.5))],
                2,
                "one not known before mixes apart",
            ),
        ] {
            ink.definitions = definitions;
            assert_eq!(definitions_told(&ink), told, "{what}");
        }

        let told = |pdf: Vec<u8>| {
            let info = Document::open(pdf)
                .expect("the file opens")
                .info(&ifpdf_host::Cancel::new());
            let inks = info.inks().expect("the inks");
            let x = inks.iter().find(|ink| ink.name == "X").expect("X");
            (x.definitions[0].source, definitions_told(x))
        };
        assert_eq!(told(two_separations_pdf()), (DefSource::Separation, 2));
        assert_eq!(told(mix_first_pdf()), (DefSource::Devicen, 1));
    }
}
