




use std::collections::{BTreeMap, HashMap};

use crate::info::{self, DefSource, InkData, Pages};
use crate::layers::{everything, holds, joined};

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




#[derive(Clone, Debug, PartialEq)]
pub struct DocumentInk {
    /// As [`Ink::name`].
    pub name: String,
    pub kind: InkKind,
    /// As [`Ink::equivalent`].
    pub equivalent: Option<[f64; 4]>,
    /// The document has the ink, used or not: one that every painting gives zero, too.
    pub declared: bool,
    /// The pages whose visible drawing uses the ink itself: neither a hidden layer nor `All` counts.
    pub visible: Pages,
    /// The pages that use it, as `joined` gives them.
    in_use: Pages,
}

impl DocumentInk {
    /// Whether `page` (from 1) uses the ink, on a hidden layer too: some painting there gives it a
    /// value above zero, or it is not known that none does.
    pub fn on_page(&self, page: usize) -> bool {
        holds(&self.in_use, page)
    }
}

/// What the information tells of one ink: the pages in no order until [`document_inks`] joins them.
#[derive(Default)]
struct Told {
    declared: bool,
    in_use: Pages,
    visible: Pages,
    /// The pages that set the ink, for a spot ink.
    set: Pages,
    /// Of an ink without a record: the first definition's.
    equivalent: Option<[f64; 4]>,
}

/// By kind and name, as the engine's lists have the inks.
type ByInk<'a> = BTreeMap<(info::InkKind, &'a str), Told>;

/// The inks of a document whose information is refused: the four process inks, on every page.
pub(crate) fn not_read() -> Vec<DocumentInk> {
    document_inks(&[], ByInk::new(), &everything())
}

/// The inks of a file a format's reader gave, which is known whole.
pub(crate) fn of_format(gathered: &[InkData]) -> Vec<DocumentInk> {
    let mut told = ByInk::new();
    for ink in gathered {
        let own = told.entry((ink.kind, &ink.name)).or_default();
        own.declared = true;
        own.in_use.extend(ink.painted.iter().flatten());
        own.visible.extend(ink.painted.iter().flatten());
    }
    document_inks(gathered, told, &[])
}

/// The inks of a PDF by its information: `data` with the inks by their values and under the layers.
/// Whether an ink gets nothing the engine alone tells, by `zero`.
pub(crate) fn of_pdf(data: &info::Data) -> Vec<DocumentInk> {
    let values = data.ink_values.as_ref();
    // The pages the lists tell nothing of, or not all.
    let unknown = values.map_or_else(everything, |values| {
        joined([&values.missing[..], &values.missing_hidden].concat())
    });
    let on_unknown = |pages: &Pages| common(&joined(pages.clone()), &unknown);
    let mut told = ByInk::new();
    for ink in &data.inks {
        let own = told.entry((ink.kind, &ink.name)).or_default();
        let painted = ink.painted.as_ref().map(on_unknown).unwrap_or_default();
        own.in_use.extend(&painted);
        own.visible.extend(painted);
        own.set.extend(ink.plates.iter().flatten());
    }
    for ink in data.layer_inks.iter().flatten().flat_map(|set| &set.inks) {
        // This list alone gives no kind.
        let kind = match ink.name.as_str() {
            "All" => info::InkKind::All,
            name if PROCESS.contains(&name) => info::InkKind::Process,
            _ => info::InkKind::Spot,
        };
        let own = told.entry((kind, &ink.name)).or_default();
        own.in_use.extend(on_unknown(&ink.pages));
    }
    if let Some(values) = values {
        for ink in &values.inks {
            let own = told.entry((ink.kind, &ink.name)).or_default();
            let used = [&ink.above[..], &ink.unknown].concat();
            let set = ink.set.as_ref().is_some_and(|set| !set.is_empty());
            own.declared |= set || !used.is_empty() || !ink.zero.is_empty();
            own.in_use.extend(&used);
            own.visible.extend(used);
        }
        for ink in values.layers.iter().flatten().flat_map(|set| &set.inks) {
            let own = told.entry((ink.kind, &ink.name)).or_default();
            let used = [&ink.above[..], &ink.unknown].concat();
            own.declared |= !used.is_empty() || !ink.zero.is_empty();
            own.in_use.extend(used);
        }
        for ink in &values.hidden_spots {
            let own = told.entry((info::InkKind::Spot, &ink.name)).or_default();
            let pages = ink.definitions.iter().flat_map(|one| &one.pages);
            own.set.extend(pages);
            own.equivalent = ink.definitions.first().and_then(|first| first.equivalent);
        }
    }
    // Where every ink is in use: `All` is there, or the page is not known.
    let all = (told.iter())
        .filter(|((kind, _), _)| *kind == info::InkKind::All)
        .flat_map(|(_, all)| &all.in_use);
    let every = joined(all.chain(&unknown).copied().collect());
    document_inks(&data.inks, told, &every)
}

/// The process inks, then the spot inks: those with a record, then by name those only `told` has.
/// On the pages `every` each process ink is in use, and each spot ink that the page sets.
fn document_inks(gathered: &[InkData], told: ByInk<'_>, every: &[[u32; 2]]) -> Vec<DocumentInk> {
    let made = |ink: &Ink, told: Told| {
        let (declared, more) = match ink.kind {
            InkKind::Process => (told.declared, every.to_vec()),
            InkKind::Spot => (true, common(&joined(told.set), every)),
        };
        let in_use = joined([told.in_use, more].concat());
        DocumentInk {
            name: ink.name.clone(),
            kind: ink.kind,
            equivalent: ink.equivalent.or(told.equivalent),
            declared: declared || !in_use.is_empty(),
            visible: joined(told.visible),
            in_use,
        }
    };
    let listed = inks(gathered);
    // From here on by the names of `listed` too.
    let mut told: ByInk<'_> = told;
    let mut out = Vec::new();
    for ink in &listed {
        let kind = match ink.kind {
            InkKind::Process => info::InkKind::Process,
            InkKind::Spot => info::InkKind::Spot,
        };
        let own = told.remove(&(kind, ink.name.as_str())).unwrap_or_default();
        out.push(made(ink, own));
    }
    let left = told
        .into_iter()
        .filter(|((kind, _), _)| *kind == info::InkKind::Spot);
    out.extend(left.map(|((_, name), own)| {
        let ink = &Ink {
            name: name.to_string(),
            kind: InkKind::Spot,
            plates: None,
            equivalent: None,
        };
        made(ink, own)
    }));
    out
}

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
    use crate::testing::{mix_first_pdf, names_pdf, page_pdf, separation, two_separations_pdf};
    use crate::{Document, FormatError, FormatFile, FormatInk, FormatPage};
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





    #[test]
    fn the_inks_declared_and_in_use() {
        /// What it holds, its bytes, the inks in use and those only declared.
        type File<'a> = (&'a str, Vec<u8>, &'a [&'a str], &'a [&'a str]);
        const RECT: &str = "10 10 20 20 re f";
        const RGB: &str = "/Group << /S /Transparency /CS /DeviceRGB >>";
        const HIDDEN: &str = "/OCProperties << /OCGs [5 0 R] /D << /OFF [5 0 R] >> >>";
        const LAYER: (&str, Option<&[u8]>) = ("/Type /OCG /Name (Off)", None);
        const IN_LAYER: &str = "/Properties << /L 5 0 R >>";
        const FORM: &str = "/Type /XObject /Subtype /Form /BBox [0 0 100 100]";
        const ALL: [&str; 4] = PROCESS;
        const ALL_AND_S: [&str; 5] = ["Cyan", "Magenta", "Yellow", "Black", "S"];
        let cyan = separation("Cyan", [1.0, 0.0, 0.0, 0.0]);
        let spaces = |names: &str| format!("/Resources << /ColorSpace << {names} >> >>");
        let one_cyan = spaces(&format!("/C {cyan}"));
        let cyan_drawn = format!("/C cs 1 scn {RECT}");
        let black = format!("0 g {RECT}");
        let spot = separation("S", [0.0, 1.0, 0.0, 0.0]);
        let one_spot = spaces(&format!("/S {spot}"));
        let all = separation("All", [1.0, 1.0, 1.0, 1.0]);
        let beside_all = spaces(&format!("/S {spot} /A {all}"));
        let isolated_hidden =
            format!("{FORM} /Group << /S /Transparency /I true /CS /DeviceRGB >> /OC 5 0 R");
        let spot_form = format!("{FORM} /OC 5 0 R {beside_all}");
        // A page of the hidden form `entries` that draws `content`.
        let hidden_form = |entries: &str, content: &str| {
            page_pdf(
                HIDDEN,
                "/Resources << /XObject << /F 6 0 R >> >>",
                "/F Do",
                &[LAYER, (entries, Some(content.as_bytes()))],
            )
        };
        let files: [File<'_>; 16] = [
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
                hidden_form(&isolated_hidden, &black),
                &ALL,
                &[],
            ),
            (
                "a CMYK black",
                page_pdf("", "", &format!("0 0 0 1 k {RECT}"), &[]),
                &["Black"],
                &["Cyan", "Magenta", "Yellow"],
            ),
            (
                "a CMYK white alone",
                page_pdf("", "", &format!("0 0 0 0 k {RECT}"), &[]),
                &[],
                &ALL,
            ),
            (
                "a spot ink at tint 0 beside a gray",
                page_pdf("", &one_spot, &format!("/S cs 0 scn {RECT} {black}"), &[]),
                &["Black"],
                &["S"],
            ),
            (
                "a CMYK color on a hidden layer",
                page_pdf(
                    HIDDEN,
                    &format!("/Resources << {IN_LAYER} >>"),
                    &format!("/OC /L BDC 0 1 0 0 k {RECT} EMC"),
                    &[LAYER],
                ),
                &["Magenta"],
                &["Cyan", "Yellow", "Black"],
            ),
            (
                "overprint mode 1 on a hidden layer",
                page_pdf(
                    HIDDEN,
                    &format!(
                        "/Resources << {IN_LAYER} /ExtGState << /O << /OP true /op true /OPM 1 >> \
                         >> >>"
                    ),
                    &format!("/OC /L BDC /O gs 1 0 0 0 k {RECT} EMC"),
                    &[LAYER],
                ),
                &["Cyan"],
                &["Magenta", "Yellow", "Black"],
            ),
            (
                "a Separation Cyan set and not painted",
                page_pdf("", &one_cyan, &format!("/C cs 1 scn {black}"), &[]),
                &["Black"],
                &["Cyan"],
            ),
            (
                "a spot ink in a form of a hidden layer",
                hidden_form(&spot_form, &format!("/S cs 1 scn {RECT}")),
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
                    &beside_all,
                    &format!("/S cs 1 scn /A cs 1 scn {RECT}"),
                    &[],
                ),
                &ALL_AND_S,
                &[],
            ),
            (
                "that ink and a gray beside All at tint 0",
                page_pdf(
                    "",
                    &beside_all,
                    &format!("/S cs 1 scn {black} /A cs 0 scn {RECT}"),
                    &[],
                ),
                &["Black"],
                &["S"],
            ),
            (
                "a form of a hidden layer with that ink and All",
                hidden_form(&spot_form, &format!("/S cs 1 scn /A cs 1 scn {RECT}")),
                &ALL_AND_S,
                &[],
            ),
            ("an empty page", page_pdf("", "", "", &[]), &[], &[]),
        ];
        let mut read = BTreeMap::new();
        for (what, pdf, used, declared) in files {
            let info = Document::open(pdf).expect(what).info(&Cancel::new());
            let inks = info.document_inks;
            assert_eq!(told(&inks), [used.to_vec(), declared.to_vec()], "{what}");
            read.insert(what, inks);
        }
        let of = |what: &str, name: &str| {
            let ink = read[what].iter().find(|ink| ink.name == name);
            ink.unwrap_or_else(|| panic!("{what}: {name}"))
        };
        let hidden_spot = of("a spot ink in a form of a hidden layer", "S");
        assert_eq!(hidden_spot.equivalent, Some([0.0, 1.0, 0.0, 0.0]));
        for (what, name, visible) in [
            ("a CMYK black", "Cyan", false),
            ("a CMYK black", "Black", true),
            ("a CMYK color on a hidden layer", "Magenta", false),
            ("a gray under an RGB page group", "Cyan", true),
            ("that ink beside All", "Cyan", false),
        ] {
            let pages: &[[u32; 2]] = if visible { &[[1, 1]] } else { &[] };
            assert_eq!(of(what, name).visible, pages, "{what}: {name}");
        }

        // A page past a bound of the engine, by data made by hand: no small file reaches one.
        let document = Document::open(page_pdf("", &one_cyan, &cyan_drawn, &[])).expect("opens");
        let mut data = (document.info(&Cancel::new()).report.expect("the report")).data;
        data.layer_inks = Some(vec![info::LayerInks {
            layers: Vec::new(),
            inks: vec![info::LayerInk {
                name: "S".to_string(),
                pages: vec![[1, 1]],
            }],
        }]);
        let page = vec![[1, 1]];
        for (missing, missing_hidden) in [(page.clone(), Pages::new()), (Pages::new(), page)] {
            data.ink_values = Some(info::InkValueData {
                inks: Vec::new(),
                layers: Some(Vec::new()),
                hidden_spots: Vec::new(),
                missing,
                missing_hidden,
            });
            assert_eq!(told(&of_pdf(&data)), [ALL_AND_S.to_vec(), Vec::new()]);
        }

        let reader = std::sync::Arc::new(TwoInks([
            FormatPage {
                name: None,
                size: [10.0, 10.0],
                bleed: None,
                trim: None,
                inks: vec![1],
                anchor: [0.0; 2],
            },
            FormatPage {
                name: None,
                size: [10.0, 10.0],
                bleed: None,
                trim: None,
                inks: vec![0],
                anchor: [0.0; 2],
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
            _: crate::Tilt,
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
