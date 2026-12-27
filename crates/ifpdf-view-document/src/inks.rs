


use std::collections::HashMap;

use crate::info::{self, DefSource, InkData, Pages};

/// Process or spot. `All` is not a plate and is never listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InkKind {
    Process,
    Spot,
}

/// One ink of the document.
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

/// The process inks in plate order. The gathering may lack a record for a process ink no page
/// marks (engine `ifpdf_info`, `InkKind::Process`), but a render always has the four process
/// plates, so the list always starts with them.
pub const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

/// The inks of `gathered` in the document's plate order
/// (`InkData::order`): the four process inks first, then the spot inks; `All` dropped.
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
    use crate::Document;
    use crate::testing::{mix_first_pdf, names_pdf, two_separations_pdf};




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
