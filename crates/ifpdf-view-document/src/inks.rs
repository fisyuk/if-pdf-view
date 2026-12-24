


use crate::info::{self, InkData, Pages};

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
pub(crate) const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;
    use crate::testing::names_pdf;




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
}
