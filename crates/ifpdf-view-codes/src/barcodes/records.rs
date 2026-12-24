//! The records of codes as a guest of Barcodes keeps them, with what it knows of a code beside
//! them, and the lists gathered from them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use ifpdf_view_barcodes::{Answer, Code, Verdict};
use ifpdf_view_extension::apply;

use super::read::{
    AreaRead, CodeInk, CodeRow, Corners, Found, FoundCode, MM, PPI, RowKey, UnreadPlace, around,
    middle, one_place,
};

/// What a guest keeps beside a record of codes, by code, and tells of a code by it: `()`,
/// nothing.
pub trait Beside: Default {
    /// Of a window: what it is told by.
    type By: Clone + PartialEq;
    /// Of a code in a list.
    type Of: Clone;
    /// What it keeps of a page beside what the frames read there.
    type Page: Default;

    /// Of a code of its record.
    fn of(&self, code: &Code) -> Self::Of;
    /// Whether `new` is told in place of `known`, of one code of two records.
    fn better(new: &Self::Of, known: &Self::Of, by: &Self::By) -> bool;
    /// Whether it makes the code wrong.
    fn wrong(of: &Self::Of, by: &Self::By) -> bool;
}

impl Beside for () {
    type By = ();
    type Of = ();
    /// The list of the page, by its version and the plates asked.
    type Page = Cached<(u64, Vec<String>), Told<()>>;

    fn of(&self, _: &Code) {}

    fn better((): &(), (): &(), (): &()) -> bool {
        false
    }

    fn wrong((): &(), (): &()) -> bool {
        false
    }
}

/// A value kept until what it was made of changes.
pub struct Cached<K, T>(Mutex<Option<(K, Arc<T>)>>);

impl<K, T> Default for Cached<K, T> {
    fn default() -> Self {
        Cached(Mutex::new(None))
    }
}

impl<K: PartialEq, T> Cached<K, T> {
    /// The value of `key`, made by `make` where the one kept is of another.
    pub fn get(&self, key: K, make: impl FnOnce(&K) -> T) -> Arc<T> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, value)) = &*kept
            && *of == key
        {
            return Arc::clone(value);
        }
        let value = Arc::new(make(&key));
        *kept = Some((key, Arc::clone(&value)));
        value
    }
}

/// A list gathered, and what its guest knows beside of each of its codes, in their order.
#[derive(Clone, Debug)]
pub struct Told<T> {
    pub found: Arc<Found>,
    pub beside: Vec<T>,
}

impl<T> Default for Told<T> {
    fn default() -> Self {
        Told {
            found: Arc::default(),
            beside: Vec::new(),
        }
    }
}

/// What a list depends on: the record's version, the search's end, the inks asked, the window's.
type Key<B> = (u64, bool, Vec<String>, <B as Beside>::By);

/// A record with what its guest keeps beside it.
pub struct Record<B: Beside> {
    pub read: AreaRead,
    pub beside: B,
    told: Cached<Key<B>, Told<B::Of>>,
}

impl<B: Beside> Record<B> {
    pub fn new(read: AreaRead, beside: B) -> Self {
        Record {
            read,
            beside,
            told: Cached::default(),
        }
    }

    /// The list on the plates `asked`, kept until something it depends on changes.
    pub fn told(&self, asked: Vec<String>, ended: bool, by: &B::By) -> Arc<Told<B::Of>> {
        let key = (self.read.version, ended, asked, by.clone());
        self.told
            .get(key, |(_, ended, asked, by)| self.gather(asked, *ended, by))
    }

    pub fn gather(&self, asked: &[String], ended: bool, by: &B::By) -> Told<B::Of> {
        let (codes, places) = self.read.collect(asked, ended);
        let codes = (codes.into_iter())
            .map(|(code, inks)| {
                let of = self.beside.of(&code);
                (code, inks, of)
            })
            .collect();
        tell::<B>((self.read.ppi, self.read.to_page), codes, places, by)
    }
}

/// The codes in the order of reading, in rows, with their places on the page: pixels of `ppi`,
/// `to_page` from the points of the page as shown to its default user space.
fn tell<B: Beside>(
    (ppi, to_page): (u32, [f64; 6]),
    codes: Vec<(Code, Vec<CodeInk>, B::Of)>,
    unread: Vec<Corners>,
    by: &B::By,
) -> Told<B::Of> {
    let ppi = f64::from(ppi);
    let points = |[x, y]: [f64; 2]| apply(to_page, [x * 72.0 / ppi, y * 72.0 / ppi]);
    let mm = |corner: [f64; 2]| corner.map(|side| side * MM / ppi);
    let mut codes: Vec<(FoundCode, B::Of)> = codes
        .into_iter()
        .map(|(code, inks, of)| {
            // The pixels of the search are of the page as shown.
            let turn = code.turn();
            let found = FoundCode {
                page: code.corners.map(points),
                mm: code.corners.map(mm),
                turn,
                inks,
                wrong: matches!(code.verdict, Verdict::Wrong { .. }) || B::wrong(&of, by),
                code,
            };
            (found, of)
        })
        .collect();
    // From the top down, what stands within half a centimeter as one line.
    codes.sort_by_key(|(found, _)| {
        let [x, y] = middle(found.code.rect()).map(|side| side * MM / ppi);
        ((y / 5.0) as i64, (x * 100.0) as i64)
    });
    let (codes, beside): (Vec<FoundCode>, Vec<B::Of>) = codes.into_iter().unzip();
    let mut rows: Vec<CodeRow> = Vec::new();
    let mut known: HashMap<RowKey, usize> = HashMap::new();
    for (index, found) in codes.iter().enumerate() {
        let next = rows.len();
        let row = *known.entry(found.key()).or_insert(next);
        match rows.get_mut(row) {
            Some(row) => row.codes.push(index),
            None => rows.push(CodeRow { codes: vec![index] }),
        }
    }
    rows.sort_by_key(|row| {
        let first = row.codes.first().and_then(|index| codes.get(*index));
        !first.is_some_and(|found| found.wrong)
    });
    let unread = unread
        .into_iter()
        .map(|corners| UnreadPlace {
            page: corners.map(points),
            mm: corners.map(mm),
        })
        .collect();
    Told {
        found: Arc::new(Found {
            codes,
            rows,
            unread,
        }),
        beside,
    }
}

/// The list of what several records read, each with whether its places are told, on the plates
/// `asked`: brought to the first ppi, the same code at the same place once, a place not read only
/// where none of them read a code.
pub fn gather<'a, B: Beside + 'a>(
    records: impl Iterator<Item = (&'a Record<B>, bool)>,
    asked: &[String],
    by: &B::By,
) -> Told<B::Of> {
    let [ppi, ..] = PPI;
    let mut codes: Vec<(Code, Vec<CodeInk>, B::Of)> = Vec::new();
    let mut unread: Vec<Corners> = Vec::new();
    let mut to_page = None;
    for (
        Record {
            read: of, beside, ..
        },
        ended,
    ) in records
    {
        let scale = f64::from(ppi) / f64::from(of.ppi);
        let (read, places) = of.collect(asked, ended);
        let (read, inks): (Vec<Code>, Vec<Vec<CodeInk>>) = read.into_iter().unzip();
        let known: Vec<B::Of> = read.iter().map(|code| beside.of(code)).collect();
        let read = Answer {
            codes: read,
            ..Answer::default()
        };
        let read = read.scaled(scale).codes.into_iter().zip(inks).zip(known);
        for ((code, inks), of) in read {
            match codes.iter_mut().find(|(known, ..)| known.same(&code)) {
                Some((_, known, kept)) => {
                    let new: Vec<CodeInk> = (inks.into_iter())
                        .filter(|ink| !known.iter().any(|of| of.name == ink.name))
                        .collect();
                    known.extend(new);
                    if B::better(&of, kept, by) {
                        *kept = of;
                    }
                }
                None => codes.push((code, inks, of)),
            }
        }
        let scaled = |corners: Corners| corners.map(|corner| corner.map(|side| side * scale));
        unread.extend(places.into_iter().map(scaled));
        to_page.get_or_insert(of.to_page);
    }
    let mut places: Vec<Corners> = Vec::new();
    for corners in unread {
        let rect = around(&corners);
        if !codes.iter().any(|(code, ..)| one_place(code.rect(), rect))
            && !places.iter().any(|known| one_place(around(known), rect))
        {
            places.push(corners);
        }
    }
    to_page.map_or_else(Told::default, |to_page| {
        tell::<B>((ppi, to_page), codes, places, by)
    })
}
