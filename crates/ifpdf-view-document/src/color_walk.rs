//! What the objects of a page are painted in, and through which transparency groups: the facts the
//! file information joins or leaves out. It
//! tells pages by color space, not which objects; the space of a group and a profile inside JPEG 2000
//! data are in none of its lists.
//!
//! The walk reads what the information reads, or the two would name other pages: the same layers, no
//! appearance a viewer makes, the visible paints alone, nothing inside a soft mask, no text shown in
//! mode 3 or 7. The interpreter is the engine's, `ifpdf_content`; no type of it leaves this module.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_content::{
    Color, ColorSpace, Flow, Group, Image, Interpreter, Omitted, Operator, Options, Paint,
    PaintKind, Scope, ScopeKey, Sink, Src, icc_header,
};
use ifpdf_host::Cancel;
use ifpdf_image::JpxColor;
use ifpdf_model::filter::Work;
use ifpdf_model::{AnnotationChoice, ObjId, Object};

use crate::info::{InkKind, Pages, Role};
use crate::print_colors::converted;
use crate::{Document, FileInfo, Kind};

/// The stack of a walk's thread: that of View's own workers.
const STACK: usize = 8 << 20;

/// The most bytes the image headers of a page may read, and the most the keys of its second walk may
/// take: the ceilings the interpreter has for a page (`ifpdf_content::Limits`, `decoded` and `held`).
const PAGE_BYTES: usize = 1 << 28;

/// The bytes counted for the starts of the patterns in a key: as many as frames may stand one in
/// another, each of about a hundred bytes.
const PATTERN_BYTES: usize = 4096;

/// The most bytes read of a profile for its header, none of them kept: the bound the information
/// decodes a profile by.
const HEADER_BYTES: usize = 64 << 20;

/// The most bytes of the CMYK profiles a walk decodes and keeps. A walk may take 256 MB beyond the
/// information and takes 190 with a heavy page on each thread,
/// so this, with the growth of the one in hand, stays under the rest. It holds 16 profiles of
/// 2 MB, as many as the session keeps conversions of.
const PROFILES_BYTES: usize = 32 << 20;

/// The most bytes of one of them: half of all, so that no single profile takes the place of the
/// others, and eight times the 2 MB of a usual one.
const PROFILE_BYTES: usize = 16 << 20;

/// The most profiles kept. The bytes alone do not bound them: a header and nothing else takes 128,
/// and each is a warning of its own.
const PROFILES_MAX: usize = 64;

/// What an object is, in the order the warnings name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ObjectKind {
    /// A stencil mask too, painted in the fill color.
    Image,
    InlineImage,
    /// What a glyph of a Type 3 font paints too.
    Text,
    /// A fill or a stroke.
    Path,
    /// A shading pattern too, whatever it fills.
    Shading,
}

/// The class of a color space, that of the base for an Indexed one and an uncolored pattern. A
/// Separation and a DeviceN have none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ColorClass {
    Rgb,
    Lab,
    Gray,
    Cmyk,
}

/// A CMYK profile the information does not list where the walk found it. Its bytes are the walk's,
/// for a while ([`ColorWalk::profile_bytes`]).
#[derive(Debug, PartialEq, Eq)]
pub struct WalkProfile {
    pub sha256: [u8; 32],
    /// The text of its `desc` tag.
    pub description: Option<String>,
}

/// A profile that was not read. The engine may read it all the same, and tell it by the digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnreadProfile {
    /// Its digest, none where its bytes were not decoded.
    pub sha256: Option<[u8; 32]>,
    pub cause: NotRead,
}

/// Why a profile was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotRead {
    /// It has more bytes than one may have.
    TooLarge,
    /// The bytes of all or their number were spent before it.
    TooMany,
    /// Another size than its header says.
    Damaged,
    /// The walk did read it, and who asks the walk tried no conversion by it: so many were before.
    Unchecked,
}

/// The facts of a page.
#[derive(Clone, Debug, Default)]
pub struct PageColors {
    /// The kinds of the objects of each class.
    pub kinds: BTreeMap<ColorClass, BTreeSet<ObjectKind>>,
    /// An object of CMYK, of gray, or of a Separation or DeviceN that names a process ink has an
    /// RGB group among those round it.
    pub in_rgb_group: bool,
    /// The same of CMYK and of process inks, and of a gray group.
    pub in_gray_group: bool,
    /// The profiles in the alternate of a painted spot ink, in the space of a group round CMYK, gray
    /// or process inks, and inside JPEG 2000 data, by digest.
    pub profiles: Vec<Arc<WalkProfile>>,
    /// Such profiles that were not read: past a bound of the walk's, or of another size than its
    /// header says.
    pub unread_profiles: BTreeSet<UnreadProfile>,
    /// The page was walked twice: a group whose space is not DeviceCMYK stands on it.
    pub twice: bool,
    /// The JPEG 2000 headers read, and the time they took.
    pub headers: u32,
    pub headers_time: Duration,
}

/// The facts of the pages walked, joined: what the warnings are made of. The pages of each are
/// ranges, sorted and joined once, by the job of the walk: the warnings are made on the interface's
/// thread, of a document of millions of pages too.
#[derive(Clone, Debug, Default)]
pub struct ColorFacts {
    kinds: BTreeMap<ColorClass, Kinds>,
    rgb_group: Pages,
    gray_group: Pages,
    profiles: BTreeMap<[u8; 32], (Arc<WalkProfile>, Pages)>,
    unread_profiles: BTreeMap<UnreadProfile, Pages>,
}

/// The kinds of the objects of a class.
#[derive(Clone, Debug, Default)]
struct Kinds {
    /// The pages with any of them.
    known: Pages,
    of: BTreeMap<ObjectKind, Pages>,
}

impl ColorFacts {
    /// Of `pages`, by their numbers; one refused or stopped gives nothing.
    pub fn of<'a>(pages: impl IntoIterator<Item = (u32, &'a WalkEnd)>) -> ColorFacts {
        let mut pages: Vec<_> = pages.into_iter().collect();
        pages.sort_unstable_by_key(|(page, _)| *page);
        let mut facts = ColorFacts::default();
        for (page, end) in pages {
            let WalkEnd::Walked(colors) = end else {
                continue;
            };
            for (class, kinds) in &colors.kinds {
                let of_class = facts.kinds.entry(*class).or_default();
                for kind in kinds {
                    add(&mut of_class.known, page);
                    add(of_class.of.entry(*kind).or_default(), page);
                }
            }
            if colors.in_rgb_group {
                add(&mut facts.rgb_group, page);
            }
            if colors.in_gray_group {
                add(&mut facts.gray_group, page);
            }
            for profile in &colors.profiles {
                let of = facts.profiles.entry(profile.sha256);
                let (_, pages) = of.or_insert_with(|| (Arc::clone(profile), Pages::new()));
                add(pages, page);
            }
            for unread in &colors.unread_profiles {
                add(facts.unread_profiles.entry(*unread).or_default(), page);
            }
        }
        facts
    }

    /// The CMYK profiles found, each with its pages.
    pub fn profiles(&self) -> impl Iterator<Item = (&WalkProfile, Pages)> {
        (self.profiles.values()).map(|(profile, pages)| (profile.as_ref(), pages.clone()))
    }

    /// The profiles that were not read ([`PageColors::unread_profiles`]), each with its pages.
    pub fn unread_profiles(&self) -> impl Iterator<Item = (UnreadProfile, Pages)> {
        (self.unread_profiles.iter()).map(|(unread, pages)| (*unread, pages.clone()))
    }

    /// The pages with CMYK, gray or process inks in an RGB group, and with CMYK or process inks in a
    /// gray one.
    pub(crate) fn groups(&self) -> [Pages; 2] {
        [self.rgb_group.clone(), self.gray_group.clone()]
    }

    /// The kinds of the objects of `class`, each with its pages, in the order of [`ObjectKind`];
    /// empty where a page of `named`, those the information names for the class, has none known: a
    /// list told by half would read as the whole.
    pub(crate) fn kinds_on(&self, class: ColorClass, named: &Pages) -> Vec<(ObjectKind, Pages)> {
        let known = self.kinds.get(&class);
        let Some(kinds) = known.filter(|kinds| covers(&kinds.known, named)) else {
            return Vec::new();
        };
        (kinds.of.iter())
            .map(|(kind, pages)| (*kind, pages.clone()))
            .collect()
    }
}

/// Adds `page` to `pages`, none of which is after it.
fn add(pages: &mut Pages, page: u32) {
    match pages.last_mut() {
        Some([_, last]) if page <= last.saturating_add(1) => *last = page,
        _ => pages.push([page; 2]),
    }
}

/// Whether `known`, sorted and joined, has every page of `named`.
fn covers(known: &Pages, named: &Pages) -> bool {
    // Those named are mostly sorted too: the range looked for is the last one found or the next.
    let mut at = 0;
    named.iter().filter(|[from, to]| from <= to).all(|range| {
        let holds = |at: usize| known.get(at).is_some_and(|of| within(of, range));
        at = match [at, at + 1].into_iter().find(|at| holds(*at)) {
            Some(at) => at,
            None => known.partition_point(|[_, last]| *last < range[0]),
        };
        holds(at)
    })
}

fn within([first, last]: &[u32; 2], [from, to]: &[u32; 2]) -> bool {
    first <= from && to <= last
}

/// How the walk of a page ended.
#[derive(Clone, Debug)]
pub enum WalkEnd {
    Walked(PageColors),
    /// The interpreter refuses the page, or one of its image headers cannot be read.
    Refused,
    /// Stopped before its end: nothing is known.
    Stopped,
}

/// A page begun: its place in the order the pages are begun in, its number, and the flag that stops
/// it.
#[derive(Debug)]
pub struct Begun {
    order: usize,
    pub page: u32,
    pub cancel: Cancel,
}

/// The two ways to end a walk early, from any thread. One for each call of
/// [`ColorWalk::walk`].
#[derive(Debug, Default)]
pub struct WalkStop(Mutex<Hands>);

#[derive(Debug, Default)]
struct Hands {
    /// No page begins any more.
    ended: bool,
    /// Every page in hand stops too.
    stopped: bool,
    begun: usize,
    /// The pages in hand, by the order they were begun in.
    pages: BTreeMap<usize, Cancel>,
}

impl WalkStop {
    /// No new page begins, and every page in hand stops but the one begun first.
    pub fn give_way(&self) {
        let mut hands = locked(&self.0);
        hands.ended = true;
        hands.pages.values().skip(1).for_each(Cancel::cancel);
    }

    /// No new page begins, and every page in hand stops.
    pub fn stop(&self) {
        let mut hands = locked(&self.0);
        hands.ended = true;
        hands.stopped = true;
        hands.pages.values().for_each(Cancel::cancel);
    }

    /// Whether the walk was stopped, and did not only give way: what is made of its pages stops too.
    pub fn is_stopped(&self) -> bool {
        locked(&self.0).stopped
    }

    /// Takes the next of `pages`, those of this walk; none once it is to end.
    pub fn begin(&self, pages: &[u32]) -> Option<Begun> {
        let mut hands = locked(&self.0);
        let order = hands.begun;
        let page = *pages.get(order).filter(|_| !hands.ended)?;
        hands.begun += 1;
        let cancel = Cancel::new();
        hands.pages.insert(order, cancel.clone());
        Some(Begun {
            order,
            page,
            cancel,
        })
    }

    /// The page is walked or stopped.
    pub fn done(&self, begun: &Begun) {
        locked(&self.0).pages.remove(&begun.order);
    }
}

/// Stops the other pages where a thread of the walk panics: the panic ends the whole walk.
struct Whole<'a>(&'a WalkStop);

impl Drop for Whole<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.stop();
        }
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the reading of a profile gave.
#[derive(Clone, Debug)]
enum Found {
    Profile(Arc<WalkProfile>),
    /// Not of CMYK, or its stream cannot be read, and the engine converts nothing by it.
    Nothing,
    /// Past a bound, or of another size than its header says: what it is stays unknown.
    Unread(UnreadProfile),
}

impl Found {
    fn unread(sha256: Option<[u8; 32]>, cause: NotRead) -> Found {
        Found::Unread(UnreadProfile { sha256, cause })
    }
}

/// The bounds of the profiles of a walk.
#[derive(Debug)]
struct Bounds {
    bytes: usize,
    of_one: usize,
    number: usize,
}

/// The profiles of a document's walk. One lock for all, held while one is decoded: no two are in
/// hand at once, so the bytes counted are all there are.
#[derive(Debug)]
struct Profiles {
    bounds: Bounds,
    /// What each object gave, read once.
    read: BTreeMap<ObjId, Found>,
    /// Those kept, one for equal bytes.
    kept: BTreeMap<[u8; 32], Arc<WalkProfile>>,
    /// Their bytes until they are released, by the digest.
    bytes: BTreeMap<[u8; 32], Arc<Vec<u8>>>,
}

impl Default for Profiles {
    fn default() -> Profiles {
        Profiles {
            bounds: Bounds {
                bytes: PROFILES_BYTES,
                of_one: PROFILE_BYTES,
                number: PROFILES_MAX,
            },
            read: BTreeMap::new(),
            kept: BTreeMap::new(),
            bytes: BTreeMap::new(),
        }
    }
}

impl Profiles {
    /// The most bytes the next profile may have.
    fn room(&self) -> usize {
        let held: usize = self.bytes.values().map(|bytes| bytes.len()).sum();
        let left = self.bounds.bytes.saturating_sub(held);
        left.min(self.bounds.of_one)
    }

    /// Why a profile past `room` is not read.
    fn past(&self, room: usize) -> NotRead {
        if room < self.bounds.of_one {
            NotRead::TooMany
        } else {
            NotRead::TooLarge
        }
    }
}

/// The walk of a document, once made; none in it where the document has none.
pub(crate) type Made = OnceLock<Option<Arc<ColorWalk>>>;

/// The walk of a document's pages, and what they share.
#[derive(Debug)]
pub struct ColorWalk {
    engine: Arc<ifpdf_model::Document>,
    pages: Vec<u32>,
    chosen: Vec<u32>,
    /// The descriptions the information has, by the digest in hex.
    described: BTreeMap<String, Option<String>>,
    /// Whether a profile of three components is of Lab data, by its object.
    lab: Mutex<BTreeMap<ObjId, bool>>,
    profiles: Mutex<Profiles>,
}

impl Document {
    /// The walk of this document, whose information is `info`; none for a file that is not a PDF and
    /// for a refused report. Made once, at the first call, off the interface's thread: it reads the
    /// group of every page. A panic of the engine gives none.
    pub fn color_walk(&self, info: &FileInfo) -> Option<Arc<ColorWalk>> {
        let made = || {
            let walk = catch_unwind(AssertUnwindSafe(|| self.new_color_walk(info)));
            walk.ok().flatten().map(Arc::new)
        };
        self.colors.get_or_init(made).clone()
    }

    fn new_color_walk(&self, info: &FileInfo) -> Option<ColorWalk> {
        let Kind::Pdf(engine) = &self.kind else {
            return None;
        };
        let data = &info.report.as_ref().ok()?.data;
        let unread = numbers(&data.unread);
        let pages: Vec<u32> = (1..=data.page_count)
            .filter(|page| !unread.contains(page))
            .collect();
        let chosen = match self.made() {
            Some(_) => BTreeSet::new(),
            None => chosen(engine, info, &pages),
        };
        let intents = data
            .output_intents
            .iter()
            .filter_map(|i| i.profile.as_ref());
        let used = data.profiles.iter().map(|used| &used.profile);
        Some(ColorWalk {
            engine: Arc::clone(engine),
            chosen: (pages.iter().copied())
                .filter(|page| chosen.contains(page))
                .collect(),
            pages,
            described: (intents.chain(used))
                .map(|profile| (profile.sha256.clone(), profile.description.clone()))
                .collect(),
            lab: Mutex::default(),
            profiles: Mutex::default(),
        })
    }
}

/// The numbers of the ranges.
pub(crate) fn numbers(pages: &Pages) -> BTreeSet<u32> {
    pages.iter().flat_map(|[from, to]| *from..=*to).collect()
}

/// The pages the information lets have a fact.
fn chosen(engine: &ifpdf_model::Document, info: &FileInfo, pages: &[u32]) -> BTreeSet<u32> {
    let Ok(report) = &info.report else {
        return BTreeSet::new();
    };
    // A file not meant for CMYK print has no warning of RGB, Lab or groups. A profile that is only the
    // space of a group there is told by the drawing alone: an accepted gap.
    if info.print_colors(None, None).is_none() {
        return BTreeSet::new();
    }
    let data = &report.data;
    let mut out = BTreeSet::new();
    for image in &data.images {
        if image.space.is_none() && !image.image_mask && image.roles.contains(&Role::Image) {
            out.extend(numbers(&image.pages));
        }
    }
    let mut add = |pages: &Pages| out.extend(numbers(pages));
    let (rgb, lab) = converted(data);
    add(&rgb);
    add(&lab);
    for page in &data.pages {
        let grouped = |features: &Vec<String>| features.iter().any(|f| f == "group_isolated");
        if page.features.as_ref().is_none_or(grouped) {
            add(&page.numbers);
        }
    }
    for ink in data.inks.iter().filter(|ink| ink.kind == InkKind::Spot) {
        let of_profile = |alternate: &str, components| alternate == "ICCBased" && components == 4;
        (ink.definitions.iter())
            .filter(|definition| of_profile(&definition.alternate, definition.components))
            .for_each(|definition| add(&definition.pages));
    }
    let left: Vec<u32> = (pages.iter().copied())
        .filter(|page| !out.contains(page) && page_group(engine, *page))
        .collect();
    out.extend(left);
    out
}

/// Whether the group of `page` names a space other than DeviceCMYK. One the dictionary holds in
/// another way than by its name counts as another: a page too many costs a walk, not a fact.
fn page_group(engine: &ifpdf_model::Document, page: u32) -> bool {
    let page = usize::try_from(page).ok().and_then(|n| engine.page(n));
    let Some(Ok(group)) = page.and_then(Result::ok).map(|page| page.group()) else {
        return false;
    };
    let space =
        (group.value).and_then(|group| group.key(b"CS").or_else(|| group.key(b"ColorSpace")));
    space.is_some_and(|space| {
        !matches!(space.object(), Some(Object::Name(name)) if name.as_bytes() == b"DeviceCMYK")
    })
}

impl ColorWalk {
    /// The most threads of a walk. A heavy page takes about 40 MB while it is walked, and a walk may
    /// take 256 MB beyond the information: on 18 cores each
    /// with such a page it took 727 MB.
    pub const THREADS: usize = 5;

    /// Every page the information has read.
    pub fn pages(&self) -> &[u32] {
        &self.pages
    }

    /// Those of them that may have a fact.
    pub fn chosen(&self) -> &[u32] {
        &self.chosen
    }

    /// Walks `pages` in their order on `threads` threads, and tells `ended` of each page begun, on
    /// the thread that walked it. A panic of the walk is this call's, once every thread has ended.
    pub fn walk(
        &self,
        pages: &[u32],
        threads: usize,
        stop: &WalkStop,
        ended: &(dyn Fn(u32, WalkEnd) + Sync),
    ) {
        let layers = (self.engine.layers()).unwrap_or_else(|_| self.engine.layers_absent());
        let work = || {
            let whole = Whole(stop);
            let options = Options {
                annotations: AnnotationChoice::WithoutMarkup,
                ..Options::default()
            };
            let mut interpreter = Interpreter::with_layers(&self.engine, layers.clone(), options);
            interpreter.set_gs_reading(true);
            while let Some(begun) = stop.begin(pages) {
                interpreter.set_cancel(begun.cancel.clone());
                let colors = self.page(&interpreter, begun.page, &begun.cancel);
                stop.done(&begun);
                let end = match colors {
                    _ if begun.cancel.is_cancelled() => WalkEnd::Stopped,
                    Some(colors) => WalkEnd::Walked(colors),
                    None => WalkEnd::Refused,
                };
                ended(begun.page, end);
            }
            drop(whole);
        };
        std::thread::scope(|scope| {
            let threads = threads.min(pages.len()).max(1);
            let begun = (0..threads)
                .map_while(|_| {
                    let thread = std::thread::Builder::new().stack_size(STACK);
                    thread.spawn_scoped(scope, work).ok()
                })
                .count();
            // The system gives no thread: the pages are still walked.
            if begun == 0 {
                work();
            }
        });
    }

    /// The facts of `page`; none where it is refused or stopped.
    fn page(
        &self,
        interpreter: &Interpreter<'_>,
        page: u32,
        cancel: &Cancel,
    ) -> Option<PageColors> {
        let page = self.engine.page(usize::try_from(page).ok()?)?.ok()?;
        let mut paints = Paints::new(self, cancel);
        interpreter.census(&page, &mut paints).ok()?;
        if paints.failed || cancel.is_cancelled() {
            return None;
        }
        // The census enters a region once for its spaces, whatever group it stands in: what it left
        // out may stand in one.
        if paints.grouped {
            paints.colors.twice = true;
            paints.at = At::default();
            paints.around.clear();
            paints.placed = Some(Placed::default());
            interpreter.run(&page, &mut paints).ok()?;
            if paints.failed || cancel.is_cancelled() {
                return None;
            }
        }
        for source in std::mem::take(&mut paints.sources) {
            if cancel.is_cancelled() {
                return None;
            }
            let found = self.profile(source, cancel)?;
            paints.found(found);
        }
        paints.colors.profiles = paints.inner.into_values().collect();
        Some(paints.colors)
    }

    /// Whether the profile's data are Lab.
    fn is_lab(&self, profile: &Src) -> bool {
        let Src::Value(value) = profile else {
            return false;
        };
        let known = value
            .id()
            .and_then(|id| locked(&self.lab).get(&id).copied());
        known.unwrap_or_else(|| {
            let lab = icc_header(&self.engine, value, HEADER_BYTES).0.lab();
            if let Some(id) = value.id() {
                locked(&self.lab).insert(id, lab);
            }
            lab
        })
    }

    /// The profile of the object `id`, read once; none once `cancel` is set, which is asked again
    /// after the wait for another thread's.
    fn profile(&self, id: ObjId, cancel: &Cancel) -> Option<Found> {
        let mut profiles = locked(&self.profiles);
        if cancel.is_cancelled() {
            return None;
        }
        if let Some(found) = profiles.read.get(&id) {
            return Some(found.clone());
        }
        let room = profiles.room();
        let found = match decoded(&self.engine, id, room) {
            Ok(Some(bytes)) => self.keep(&mut profiles, Cow::Owned(bytes)),
            Ok(None) => Found::unread(None, profiles.past(room)),
            Err(NoProfile) => Found::Nothing,
        };
        profiles.read.insert(id, found.clone());
        Some(found)
    }

    /// Keeps the profile of `bytes` among `profiles`, one for equal bytes.
    fn keep(&self, profiles: &mut Profiles, bytes: Cow<'_, [u8]>) -> Found {
        if data_space(&bytes) != Some(b"CMYK") {
            return Found::Nothing;
        }
        if bytes.len() > profiles.bounds.of_one {
            return Found::unread(None, NotRead::TooLarge);
        }
        let sha256 = crate::sha256(&bytes);
        // ICC.1:2022, 7.2.2: the field is the exact size of the profile. With another one its tables
        // are read wrong, as an output intent's are (`intent_profile.rs`).
        let size = (bytes.first_chunk::<4>()).map(|size| u32::from_be_bytes(*size));
        if size.map(u64::from) != u64::try_from(bytes.len()).ok() {
            return Found::unread(Some(sha256), NotRead::Damaged);
        }
        if let Some(kept) = profiles.kept.get(&sha256) {
            return Found::Profile(Arc::clone(kept));
        }
        if bytes.len() > profiles.room() || profiles.kept.len() >= profiles.bounds.number {
            return Found::unread(Some(sha256), NotRead::TooMany);
        }
        let hex: String = sha256.iter().map(|byte| format!("{byte:02x}")).collect();
        let description = match self.described.get(&hex) {
            Some(known) => known.clone(),
            None => ifpdf_model::icc::description(&bytes, &mut Vec::new()),
        };
        let profile = Arc::new(WalkProfile {
            sha256,
            description,
        });
        let mut bytes = bytes.into_owned();
        bytes.shrink_to_fit();
        profiles.bytes.insert(sha256, Arc::new(bytes));
        profiles.kept.insert(sha256, Arc::clone(&profile));
        Found::Profile(profile)
    }

    /// The bytes of a profile the walk has kept; none once they are released.
    pub fn profile_bytes(&self, sha256: &[u8; 32]) -> Option<Arc<Vec<u8>>> {
        locked(&self.profiles).bytes.get(sha256).cloned()
    }

    /// Lets go of the bytes of every profile, once what is wanted of them is read.
    pub fn release_profiles(&self) {
        locked(&self.profiles).bytes.clear();
    }
}

/// The data space in a profile's header (ICC.1:2022, 7.2.6).
fn data_space(profile: &[u8]) -> Option<&[u8; 4]> {
    profile.get(16..20)?.first_chunk()
}

/// What the facts need of a color space. Two spaces of equal traits give equal facts, so the traits
/// stand for the space in the key of a repeat: the interpreter makes a new space at each `cs`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Traits {
    class: Option<ColorClass>,
    /// A Separation or DeviceN that names a process ink.
    process: bool,
    /// The profile of four components in the alternate of a spot ink.
    alternate: Option<ObjId>,
}

/// What the groups round a paint do to it.
#[derive(Clone, Debug, Default)]
struct Groups {
    rgb: bool,
    gray: bool,
    /// One of them is not drawn, and nothing in it is.
    undrawn: bool,
    /// The profiles of four components.
    profiles: Vec<ObjId>,
}

/// The place in the content: what holds for a paint, saved where a region is entered.
#[derive(Clone, Debug, Default)]
struct At {
    groups: Rc<Groups>,
    /// Inside a glyph of a Type 3 font.
    glyph: bool,
    /// The region, by its number in [`Placed`].
    node: u32,
    /// What the last operator that enters a region gives it.
    call: Option<Rc<Call>>,
}

/// What a region takes from the paint or the `Do` that enters it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Call {
    fill: Traits,
    stroke: Traits,
    key: ScopeKey,
}

/// A region of the second walk under the region round it, and so under the whole chain.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    round: u32,
    /// Form, cell or glyph.
    level: u8,
    object: ObjId,
    code: u32,
    call: Option<Rc<Call>>,
}

/// The regions the second walk has entered.
#[derive(Debug, Default)]
struct Placed {
    places: BTreeMap<Place, u32>,
    last: u32,
    bytes: usize,
}

/// The color of the data of a JPEG 2000 image.
#[derive(Clone, Debug)]
enum Inner {
    Cmyk,
    Rgb,
    Gray,
    Of(ColorClass),
    Profile(ColorClass, Found),
}

/// The sink of both walks of a page.
struct Paints<'a> {
    walk: &'a ColorWalk,
    cancel: &'a Cancel,
    at: At,
    /// The places round the one in hand, inner last.
    around: Vec<At>,
    colors: PageColors,
    /// The profiles to read, by their objects.
    sources: BTreeSet<ObjId>,
    inner: BTreeMap<[u8; 32], Arc<WalkProfile>>,
    images: BTreeMap<ObjId, Inner>,
    work: Work,
    /// An isolated group with a space other than DeviceCMYK was entered.
    grouped: bool,
    /// The page is not walked.
    failed: bool,
    /// The second walk.
    placed: Option<Placed>,
}

impl<'a> Paints<'a> {
    fn new(walk: &'a ColorWalk, cancel: &'a Cancel) -> Paints<'a> {
        Paints {
            walk,
            cancel,
            at: At::default(),
            around: Vec::new(),
            colors: PageColors::default(),
            sources: BTreeSet::new(),
            inner: BTreeMap::new(),
            images: BTreeMap::new(),
            work: Work::new(PAGE_BYTES),
            grouped: false,
            failed: false,
            placed: None,
        }
    }

    fn traits(&self, space: &ColorSpace) -> Traits {
        let of = |class| Traits {
            class: Some(class),
            ..Traits::default()
        };
        match space {
            ColorSpace::DeviceRGB | ColorSpace::CalRGB(_) => of(ColorClass::Rgb),
            ColorSpace::Lab(_) => of(ColorClass::Lab),
            ColorSpace::DeviceGray | ColorSpace::CalGray(_) => of(ColorClass::Gray),
            ColorSpace::DeviceCMYK | ColorSpace::CalCMYK(_) => of(ColorClass::Cmyk),
            ColorSpace::IccBased { profile, .. } => match space.components() {
                1 => of(ColorClass::Gray),
                3 if self.walk.is_lab(profile) => of(ColorClass::Lab),
                3 => of(ColorClass::Rgb),
                4 => of(ColorClass::Cmyk),
                _ => Traits::default(),
            },
            ColorSpace::Indexed { base, .. } | ColorSpace::Pattern { base: Some(base) } => {
                self.traits(base)
            }
            ColorSpace::Pattern { base: None } => Traits::default(),
            ColorSpace::Separation { alternate, .. } | ColorSpace::DeviceN { alternate, .. } => {
                Traits {
                    class: None,
                    process: (0..space.components()).any(|at| space.process_plane(at).is_some()),
                    // `All` and the process inks go to their plates past the alternate.
                    alternate: profile_of(alternate).filter(|_| !space.spots().is_empty()),
                }
            }
        }
    }

    /// Takes a profile that converts on the page.
    fn found(&mut self, found: Found) {
        match found {
            Found::Profile(profile) => {
                self.inner.insert(profile.sha256, profile);
            }
            Found::Nothing => {}
            Found::Unread(unread) => {
                self.colors.unread_profiles.insert(unread);
            }
        }
    }

    /// The traits of a color, for the key of a repeat.
    fn traits_of(&self, color: &Color<'_>) -> Traits {
        let shading = color.pattern.as_ref().and_then(|p| p.shading.as_ref());
        self.traits(shading.map_or(&color.space, |(space, _)| space))
    }

    /// An object of the kind `kind` painted in a space.
    fn told(&mut self, kind: ObjectKind, traits: Traits) {
        let kind = if self.at.glyph {
            ObjectKind::Text
        } else {
            kind
        };
        if let Some(class) = traits.class {
            self.colors.kinds.entry(class).or_default().insert(kind);
        }
        let groups = &self.at.groups;
        if groups.undrawn {
            return;
        }
        self.sources.extend(traits.alternate);
        let inked = traits.class == Some(ColorClass::Cmyk) || traits.process;
        if inked || traits.class == Some(ColorClass::Gray) {
            self.colors.in_rgb_group |= groups.rgb;
            self.sources.extend(&groups.profiles);
        }
        self.colors.in_gray_group |= inked && groups.gray;
    }

    /// An object painted in a color. A colored cell paints in colors of its own.
    fn color(&mut self, kind: ObjectKind, color: &Color<'_>) {
        match &color.pattern {
            Some(pattern) => match &pattern.shading {
                Some((space, _)) => self.told(ObjectKind::Shading, self.traits(space)),
                None if pattern.uncolored => self.told(kind, self.traits(&color.space)),
                None => {}
            },
            None if matches!(*color.space, ColorSpace::Pattern { .. }) => {}
            None => self.told(kind, self.traits(&color.space)),
        }
    }

    /// An image of JPEG 2000 data without `/ColorSpace`: ISO 32000-2, 7.4.9 takes the color
    /// information of the data. The information lists the space, by the same mapping,
    /// and neither the image nor a profile inside it.
    fn of_data(&mut self, image: &Image) -> Flow {
        let of_data = (image.filters.last()).is_some_and(|name| name.as_bytes() == b"JPXDecode");
        if !of_data {
            return Flow::Continue;
        }
        let id = match &image.dict {
            Src::Value(value) => value.id(),
            Src::Inline(_) => None,
        };
        let known = id.and_then(|id| self.images.get(&id).cloned());
        let Some(inner) = known.or_else(|| self.header(image)) else {
            self.failed = !self.cancel.is_cancelled();
            return Flow::Stop;
        };
        if let Some(id) = id {
            self.images.insert(id, inner.clone());
        }
        // A `/Default*` of the page's in place of the device space.
        let device = |default: &Option<Arc<ColorSpace>>, space: ColorSpace| {
            let space = default.as_deref().unwrap_or(&space);
            (self.traits(space), profile_of(space))
        };
        let (traits, own) = match &inner {
            Inner::Cmyk => device(&image.default_cmyk, ColorSpace::DeviceCMYK),
            Inner::Rgb => device(&image.default_rgb, ColorSpace::DeviceRGB),
            Inner::Gray => device(&image.gray_default_space, ColorSpace::DeviceGray),
            Inner::Of(class) | Inner::Profile(class, _) => {
                let class = Some(*class);
                (
                    Traits {
                        class,
                        ..Traits::default()
                    },
                    None,
                )
            }
        };
        self.told(ObjectKind::Image, traits);
        if !self.at.groups.undrawn {
            self.sources.extend(own);
            if let Inner::Profile(_, found) = inner {
                self.found(found);
            }
        }
        Flow::Continue
    }

    /// The color of the image's data out of their header; nothing is decoded.
    fn header(&mut self, image: &Image) -> Option<Inner> {
        if self.cancel.is_cancelled() {
            return None;
        }
        let started = Instant::now();
        // Any size: a page may be drawn with an image over the engine's limit.
        let limits = ifpdf_image::Limits {
            image_bytes: u64::MAX,
            ..ifpdf_image::Limits::default()
        };
        let opened = ifpdf_image::open(&self.walk.engine, image, None, &limits, &mut self.work);
        self.colors.headers += 1;
        self.colors.headers_time += started.elapsed();
        Some(match opened.ok()?.layout().jpx.as_ref()? {
            JpxColor::Cmyk => Inner::Cmyk,
            JpxColor::Rgb => Inner::Rgb,
            JpxColor::Gray => Inner::Gray,
            JpxColor::SRgb | JpxColor::SYcc | JpxColor::RommRgb => Inner::Of(ColorClass::Rgb),
            JpxColor::SGray => Inner::Of(ColorClass::Gray),
            JpxColor::Lab(_) => Inner::Of(ColorClass::Lab),
            JpxColor::Icc(profile) => match data_space(profile)? {
                b"CMYK" => {
                    let mut profiles = locked(&self.walk.profiles);
                    let found = (self.walk).keep(&mut profiles, Cow::Borrowed(profile));
                    Inner::Profile(ColorClass::Cmyk, found)
                }
                b"Lab " => Inner::Of(ColorClass::Lab),
                b"GRAY" => Inner::Of(ColorClass::Gray),
                _ => Inner::Of(ColorClass::Rgb),
            },
        })
    }

    /// The groups inside `group` of a page or of an isolated form.
    fn inside(&mut self, group: &Group) {
        let Some(space) = group.space.as_ref().or(group.color_space.as_ref()) else {
            return;
        };
        let mut groups = Groups::clone(&self.at.groups);
        // Outside ISO 32000-2, 11.6.6, Table 145: the engine reads no space of a page there, passes
        // over the Lab of a form and draws no form with another.
        let lab = |profile| self.walk.is_lab(profile);
        match &**space {
            ColorSpace::Lab(_) => return,
            ColorSpace::IccBased { profile, .. } if space.components() == 3 && lab(profile) => {
                groups.undrawn = true;
            }
            ColorSpace::Indexed { .. }
            | ColorSpace::Pattern { .. }
            | ColorSpace::Separation { .. }
            | ColorSpace::DeviceN { .. } => groups.undrawn = true,
            space => match self.traits(space).class {
                Some(ColorClass::Rgb) => groups.rgb = true,
                Some(ColorClass::Gray) => groups.gray = true,
                _ => groups.profiles.extend(profile_of(space)),
            },
        }
        self.at.groups = Rc::new(groups);
    }

    /// What an operator gives the regions it enters.
    fn call(&mut self, state: &ifpdf_content::GState<'_>, visible: bool) {
        self.at.call = Some(Rc::new(Call {
            fill: self.traits_of(&state.fill),
            stroke: self.traits_of(&state.stroke),
            key: ScopeKey::call(state, visible, false),
        }));
    }

    /// Enters a region of the second walk; `Skip` for one entered before in the same place with the
    /// same call.
    fn place(&mut self, level: u8, object: Option<ObjId>, code: u32) -> Flow {
        let Some(placed) = &mut self.placed else {
            return Flow::Continue;
        };
        let next = placed.last + 1;
        // A region without an object is never known to be the same.
        if let Some(object) = object {
            let place = Place {
                round: self.at.node,
                level,
                object,
                code,
                call: self.at.call.clone(),
            };
            if let Some(node) = placed.places.get(&place) {
                self.at.node = *node;
                return Flow::Skip;
            }
            let patterned =
                |call: &Rc<Call>| call.fill.class.is_none() || call.stroke.class.is_none();
            let more = place.call.as_ref().is_some_and(patterned);
            placed.bytes += 2 * size_of::<(Place, u32)>()
                + size_of::<Call>()
                + if more { PATTERN_BYTES } else { 0 };
            if placed.bytes > PAGE_BYTES {
                self.failed = true;
                return Flow::Stop;
            }
            placed.places.insert(place, next);
        }
        placed.last = next;
        self.at.node = next;
        Flow::Continue
    }
}

/// The profile object of a space of four components by a profile.
fn profile_of(space: &ColorSpace) -> Option<ObjId> {
    match space {
        ColorSpace::IccBased {
            profile: Src::Value(value),
            ..
        } if space.components() == 4 => value.id(),
        _ => None,
    }
}

impl Sink for Paints<'_> {
    fn omitted(&mut self, _: Omitted) {}

    fn operator(&mut self, operator: &Operator<'_>) -> Flow {
        if self.placed.is_some() && operator.name == b"Do" {
            self.call(operator.state, operator.visible);
        }
        Flow::Continue
    }

    fn enter(&mut self, scope: &Scope<'_>) -> Flow {
        self.around.push(self.at.clone());
        let flow = match scope {
            Scope::Page { group } => {
                if let Some(group) = group {
                    self.inside(group);
                }
                Flow::Continue
            }
            Scope::Form { form, group, .. } => {
                if let Some(group) = group.filter(|group| group.isolated) {
                    let space = group.space.as_ref().or(group.color_space.as_ref());
                    self.grouped |=
                        space.is_some_and(|space| !matches!(**space, ColorSpace::DeviceCMYK));
                    self.inside(group);
                }
                self.place(1, form.id(), 0)
            }
            Scope::Pattern { pattern, .. } => self.place(2, pattern.id(), 0),
            // What is shown in mode 3 or 7 and what a soft mask paints is no ink.
            Scope::Glyph { render: 3 | 7, .. } | Scope::SoftMask { .. } => Flow::Skip,
            Scope::Glyph { font, code, .. } => {
                self.at.glyph = true;
                self.place(3, font.id(), *code)
            }
            Scope::Annotation { .. } => self.place(4, None, 0),
        };
        // A region's own regions have calls of their own.
        self.at.call = None;
        flow
    }

    fn leave(&mut self, _: &Scope<'_>) {
        self.at = self.around.pop().unwrap_or_default();
    }

    fn paint(&mut self, paint: &Paint<'_>) -> Flow {
        let state = paint.state;
        if self.placed.is_some() {
            let tiling = |color: &Color<'_>| color.pattern.as_ref().is_some_and(|p| p.tiling);
            let glyphs = match &paint.kind {
                PaintKind::Text { font, .. } => font.type3.is_some(),
                _ => false,
            };
            if glyphs || tiling(&state.fill) || tiling(&state.stroke) {
                self.call(state, paint.visible);
            }
        }
        if !paint.visible {
            return Flow::Continue;
        }
        match &paint.kind {
            PaintKind::Path { fill, stroke, .. } => {
                if fill.is_some() {
                    self.color(ObjectKind::Path, &state.fill);
                }
                if *stroke {
                    self.color(ObjectKind::Path, &state.stroke);
                }
            }
            // The glyphs of a Type 3 font tell for themselves.
            PaintKind::Text { font, .. } if font.type3.is_some() => {}
            PaintKind::Text { .. } => {
                if matches!(state.text.render, 0 | 2 | 4 | 6) {
                    self.color(ObjectKind::Text, &state.fill);
                }
                if matches!(state.text.render, 1 | 2 | 5 | 6) {
                    self.color(ObjectKind::Text, &state.stroke);
                }
            }
            PaintKind::Image(image) => {
                let kind = if image.inline() {
                    ObjectKind::InlineImage
                } else {
                    ObjectKind::Image
                };
                if image.masks.stencil {
                    self.color(kind, &state.fill);
                } else if let Some(space) = &image.space {
                    self.told(kind, self.traits(space));
                } else {
                    return self.of_data(image);
                }
            }
            PaintKind::Shading { space, .. } => self.told(ObjectKind::Shading, self.traits(space)),
        }
        Flow::Continue
    }
}

/// An object that is no stream, or one that cannot be read.
struct NoProfile;

/// The bytes of the profile's stream; none where it has more than `most`.
fn decoded(
    engine: &ifpdf_model::Document,
    id: ObjId,
    most: usize,
) -> Result<Option<Vec<u8>>, NoProfile> {
    if most == 0 {
        return Ok(None);
    }
    let value = engine.value(id).ok().flatten().ok_or(NoProfile)?;
    let stream = value.stream().ok_or(NoProfile)?;
    let mut bytes = Vec::new();
    let mut work = Work::new(most);
    match engine.decode(stream, most, &mut work, |block| {
        bytes.extend_from_slice(block);
    }) {
        Ok(_) => Ok(Some(bytes)),
        Err(error) if error.kind == ifpdf_model::ErrorKind::Limit => Ok(None),
        Err(_) => Err(NoProfile),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::{Arc, Mutex};

    use ifpdf_host::Cancel;

    use super::{
        Bounds, ColorClass, ColorFacts, ColorWalk, NotRead, ObjectKind, PageColors, WalkEnd,
        WalkProfile, WalkStop, locked, numbers,
    };
    use crate::info::Context;
    use crate::testing::{
        Jp2Color, cmyk_profile, filtered_hidden_pdf, form, icc_stream, inks_pdf, jpeg2000,
        layers_pdf, mixed_colors_pdf, objects_pages_pdf, profile_of, separation, stream,
    };
    use crate::{Document, FileInfo};

    /// Every page of `pdf` walked, on two threads.
    fn walked(pdf: Vec<u8>) -> (FileInfo, Arc<ColorWalk>, BTreeMap<u32, WalkEnd>) {
        let document = Document::open(pdf).expect("the file opens");
        let info = document.info(&Cancel::new());
        let walk = document.color_walk(&info).expect("a report");
        let ended = Mutex::new(BTreeMap::new());
        walk.walk(walk.pages(), 2, &WalkStop::default(), &|page, end| {
            ended.lock().expect("no panic").insert(page, end);
        });
        let ended = ended.into_inner().expect("no panic");
        (info, walk, ended)
    }

    fn colors(end: &WalkEnd) -> &PageColors {
        match end {
            WalkEnd::Walked(colors) => colors,
            other => panic!("the page is walked: {other:?}"),
        }
    }

    /// Whether the page has a fact a warning is made of.
    fn has_fact(colors: &PageColors) -> bool {
        let warned = [ColorClass::Rgb, ColorClass::Lab];
        warned.iter().any(|class| colors.kinds.contains_key(class))
            || colors.in_rgb_group
            || colors.in_gray_group
            || !colors.profiles.is_empty()
    }

    /// Holds the walk against the information: each page's classes are those of `color_spaces`.
    fn as_the_information(pdf: Vec<u8>) {
        let (info, _, ended) = walked(pdf);
        let data = &info.report.as_ref().expect("a report").data;
        let mut told: BTreeMap<u32, BTreeSet<ColorClass>> = BTreeMap::new();
        for space in &data.color_spaces {
            if space.contexts.iter().all(|c| *c == Context::Smask) {
                continue;
            }
            let class = match (space.family.as_str(), space.components) {
                ("Lab", _) => ColorClass::Lab,
                (_, 1) => ColorClass::Gray,
                (_, 3) => ColorClass::Rgb,
                (_, 4) => ColorClass::Cmyk,
                other => panic!("no class: {other:?}"),
            };
            for page in numbers(&space.pages) {
                told.entry(page).or_default().insert(class);
            }
        }
        assert_eq!(ended.len(), data.page_count as usize);
        for (page, end) in &ended {
            let classes: BTreeSet<_> = colors(end).kinds.keys().copied().collect();
            assert_eq!(classes, told.remove(page).unwrap_or_default(), "{page}");
        }
    }


    #[test]
    fn the_kinds_of_each_page_are_the_objects_of_the_information() {
        use ColorClass::{Cmyk, Gray, Lab, Rgb};
        use ObjectKind::{Image, InlineImage, Path, Shading, Text};
        let image = |entries: &str, bytes: &[u8]| {
            let dict = format!("/Type /XObject /Subtype /Image /Width 1 /Height 1 {entries}");
            stream(&dict, bytes)
        };
        let lab = "[/Lab << /WhitePoint [0.9642 1 0.8249] /Range [-128 127 -128 127] >>]";
        let objects = vec![
            image("/BitsPerComponent 8 /ColorSpace /DeviceRGB", &[200, 0, 0]),
            image("/BitsPerComponent 1 /ImageMask true", &[0]),
            image(
                "/BitsPerComponent 8 /ColorSpace [/Indexed /DeviceRGB 0 <C80000>]",
                &[0],
            ),
            image(
                &format!("/BitsPerComponent 8 /ColorSpace {lab}"),
                &[128, 200, 128],
            ),
            b"<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 200 0] /Function \
              << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >>"
                .to_vec(),
            b"<< /Type /Pattern /PatternType 2 /Shading 7 0 R >>".to_vec(),
            stream(
                "/Type /Pattern /PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 10 10] \
                 /XStep 10 /YStep 10 /Resources << >>",
                b"0 0 5 5 re f",
            ),
            b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
              /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 11 0 R >> /Encoding \
              << /Type /Encoding /Differences [97 /a] >> /FirstChar 97 /LastChar 97 \
              /Widths [1000] /Resources << >> >>"
                .to_vec(),
            stream("", b"1000 0 d0 1 0 0 rg 0 0 800 800 re f"),
            form(
                "/Group << /S /Transparency /CS /DeviceRGB >>",
                "<< >>",
                "1 0 0 rg 0 0 100 100 re f",
            ),
            b"<< /Type /OCG /Name (Off) >>".to_vec(),
        ];
        let resources = format!(
            "<< /XObject << /Rgb 3 0 R /Stencil 4 0 R /Indexed 5 0 R /Lab 6 0 R >> \
             /Shading << /Sh 7 0 R >> /Pattern << /ShP 8 0 R /Un 9 0 R >> \
             /ColorSpace << /UnP [/Pattern /DeviceRGB] /Spot {} >> \
             /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> /T3 10 0 R >> \
             /ExtGState << /M << /SMask << /Type /Mask /S /Luminosity /G 12 0 R >> >> >> \
             /Properties << /Off 13 0 R >> >>",
            separation("Spot", [0.0, 0.6, 0.9, 0.0])
        );
        let drawn = |name: &str| format!("1 0 0 rg q 50 0 0 50 0 0 cm /{name} Do Q");
        let rgb = |kind| vec![(Rgb, kind)];
        let rows: Vec<(String, Vec<(ColorClass, ObjectKind)>)> = vec![
            (drawn("Rgb"), rgb(Image)),
            (drawn("Stencil"), rgb(Image)),
            (
                "q 50 0 0 50 0 0 cm BI /W 1 /H 1 /BPC 8 /CS /RGB ID abc EI Q".into(),
                rgb(InlineImage),
            ),
            ("BT /F 20 Tf 1 0 0 rg 10 10 Td (A) Tj ET".into(), rgb(Text)),
            (
                "BT /F 20 Tf 3 Tr 1 0 0 rg 10 10 Td (A) Tj ET".into(),
                vec![],
            ),
            ("1 0 0 rg 0 0 50 50 re f".into(), rgb(Path)),
            (
                "0 0 0 1 k 1 0 0 RG 10 10 50 50 re B".into(),
                vec![(Rgb, Path), (Cmyk, Path)],
            ),
            ("/Sh sh".into(), rgb(Shading)),
            ("/Pattern cs /ShP scn 0 0 50 50 re f".into(), rgb(Shading)),
            (drawn("Indexed"), rgb(Image)),
            ("/UnP cs 1 0 0 /Un scn 0 0 50 50 re f".into(), rgb(Path)),
            ("BT /T3 20 Tf 10 10 Td (a) Tj ET".into(), rgb(Text)),
            ("/M gs 0 0 0 1 k 0 0 50 50 re f".into(), vec![(Cmyk, Path)]),
            ("/OC /Off BDC 1 0 0 rg 0 0 50 50 re f EMC".into(), vec![]),
            (drawn("Lab"), vec![(Lab, Image)]),
            (
                "0 0 0 1 k 0 0 9 9 re f 0.5 g 9 0 9 9 re f /Spot cs 1 scn 20 0 9 9 re f".into(),
                vec![(Gray, Path), (Cmyk, Path)],
            ),
        ];
        let pages: Vec<_> = (rows.iter())
            .map(|(content, _)| [String::new(), resources.clone(), content.clone()])
            .collect();
        let catalog = "/OCProperties << /OCGs [13 0 R] /D << /Order [13 0 R] /OFF [13 0 R] >> >>";
        let pdf = objects_pages_pdf(catalog, objects, &pages);
        let (_, walk, ended) = walked(pdf);
        for (page, (content, expected)) in (1..).zip(&rows) {
            let colors = colors(&ended[&page]);
            let told: Vec<_> = (colors.kinds.iter())
                .flat_map(|(class, kinds)| kinds.iter().map(move |kind| (*class, *kind)))
                .collect();
            assert_eq!(told, *expected, "{content}");
            assert!(
                !has_fact(colors) || walk.chosen().contains(&page),
                "a fact on a page not chosen: {content}"
            );
        }
        assert!(!walk.chosen().contains(&(rows.len() as u32)));

        for pdf in [
            mixed_colors_pdf(),
            inks_pdf(),
            layers_pdf(),
            filtered_hidden_pdf(),
        ] {
            as_the_information(pdf);
        }
    }


    #[test]
    fn a_jpeg_2000_image_tells_its_color_by_its_header() {
        use ColorClass::{Cmyk, Gray, Lab, Rgb};
        let profile = cmyk_profile("Inside");
        let mut broken = jpeg2000(3, &Jp2Color::Enumerated(16), 0);
        // The marker that begins the code stream.
        let at = (broken.windows(4))
            .position(|bytes| bytes == b"\xff\x4f\xff\x51")
            .expect("a code stream");
        broken[at] = 0;
        let own = "ICCBased";
        let enumerated = |components, space| jpeg2000(components, &Jp2Color::Enumerated(space), 0);
        let bare = || jpeg2000(3, &Jp2Color::None, 0);
        let of_profile = jpeg2000(4, &Jp2Color::Profile(profile.clone()), 0);
        // What the page has in place of DeviceRGB: a profile of Lab data, for one of RGB would not
        // differ and Lab itself is no default space (ISO 32000-2, 8.6.5.6).
        let instead = "/ColorSpace << /DefaultRGB [/ICCBased 11 0 R] >>";
        let rows = [
            (enumerated(3, 16), "", Some((Rgb, own))),
            (enumerated(4, 12), "", Some((Cmyk, "DeviceCMYK"))),
            (enumerated(3, 14), "", Some((Lab, "Lab"))),
            (enumerated(1, 17), "", Some((Gray, own))),
            (bare(), "", Some((Rgb, "DeviceRGB"))),
            (bare(), instead, Some((Lab, own))),
            (of_profile, "", Some((Cmyk, own))),
            (broken, "", None),
        ];
        let page = |(at, instead): (usize, &str)| {
            [
                String::new(),
                format!("<< /XObject << /I {} 0 R >> {instead} >>", 3 + at),
                "0 0 0 1 k 0 0 9 9 re f q 50 0 0 50 0 0 cm /I Do Q".into(),
            ]
        };
        let pages: Vec<_> = (rows.iter().enumerate())
            .map(|(at, (_, instead, _))| page((at, *instead)))
            .collect();
        let mut objects: Vec<_> = rows.iter().map(|(image, _, _)| image.clone()).collect();
        objects.push(icc_stream(&profile_of("Lab data", b"Lab ")));
        let (info, walk, ended) = walked(objects_pages_pdf("", objects, &pages));
        let data = &info.report.as_ref().expect("a report").data;
        for (page, (_, _, expected)) in (1..).zip(&rows) {
            assert!(walk.chosen().contains(&page), "{page}");
            // The information has the space of the data, beside that of the rectangle.
            let spaces: BTreeSet<_> = (data.color_spaces.iter())
                .filter(|space| numbers(&space.pages).contains(&page))
                .map(|space| space.family.as_str())
                .collect();
            let family = expected.map(|(_, family)| family);
            let wanted: BTreeSet<_> = family.into_iter().chain(["DeviceCMYK"]).collect();
            assert_eq!(spaces, wanted, "{page}");
            let Some((class, _)) = expected else {
                assert!(matches!(ended[&page], WalkEnd::Refused), "{page}");
                continue;
            };
            let colors = colors(&ended[&page]);
            assert!(colors.kinds[class].contains(&ObjectKind::Image), "{page}");
            let bytes = |of: &Arc<WalkProfile>| walk.profile_bytes(&of.sha256).expect("kept");
            let inside: Vec<_> = (colors.profiles.iter())
                .map(|of| bytes(of).to_vec())
                .collect();
            let within = (page == 7).then(|| profile.clone());
            assert_eq!(inside, within.into_iter().collect::<Vec<_>>(), "{page}");
        }
        // The sixth page has a profile of Lab data, by which RGB and Lab are told apart: the space of
        // the first has no profile to tell it by, and stays RGB.
        let colors = info.print_colors(None, None).expect("for CMYK print");
        assert_eq!(numbers(&colors.rgb), BTreeSet::from([1, 5]));
        assert_eq!(numbers(&colors.lab), BTreeSet::from([3, 6]));
    }

    /// The pages `1` to `4`, each painted by a spot ink over a CMYK profile of its own, the last
    /// over the bytes of the first once more: what is found within `bounds`, by the pages with a
    /// profile and the pages with one not read, by the cause.
    fn bounded(
        profiles: [Vec<u8>; 3],
        bounds: Bounds,
    ) -> (Vec<u32>, BTreeMap<NotRead, BTreeSet<u32>>) {
        let again = profiles[0].clone();
        let objects = (profiles.iter().chain([&again]))
            .map(|profile| icc_stream(profile))
            .collect();
        let page = |object: usize| {
            let spot = format!(
                "<< /ColorSpace << /S [/Separation /Spot [/ICCBased {object} 0 R] \
                 << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0.6 0.9 0] /N 1 >>] >> >>"
            );
            [String::new(), spot, "/S cs 1 scn 0 0 60 60 re f".into()]
        };
        let pdf = objects_pages_pdf("", objects, &[3, 4, 5, 6].map(page));
        let document = Document::open(pdf).expect("the file opens");
        let info = document.info(&Cancel::new());
        let walk = document.color_walk(&info).expect("a report");
        locked(&walk.profiles).bounds = bounds;
        let ended = Mutex::new(Vec::new());
        walk.walk(&[1, 2, 3, 4], 1, &WalkStop::default(), &|page, end| {
            ended.lock().expect("no panic").push((page, end));
        });
        let ended = ended.into_inner().expect("no panic");
        let facts = ColorFacts::of(ended.iter().map(|(page, end)| (*page, end)));
        let read = facts.profiles().flat_map(|(_, pages)| numbers(&pages));
        let mut read: Vec<u32> = read.collect();
        read.sort_unstable();
        let mut unread: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for (of, pages) in facts.unread_profiles() {
            unread.entry(of.cause).or_default().extend(numbers(&pages));
        }
        (read, unread)
    }

    /// The profiles of a hostile file: past the bytes of one, of all or the number, and with another
    /// size than its header says, a profile is told as not read by its cause, and those before it
    /// stay.
    #[test]
    fn the_profiles_past_a_bound_are_told_as_not_read() {
        let same = || ["A", "B", "C"].map(cmyk_profile);
        let size = same()[0].len();
        let open = || Bounds {
            bytes: usize::MAX,
            of_one: usize::MAX,
            number: usize::MAX,
        };
        assert_eq!(bounded(same(), open()), (vec![1, 2, 3, 4], BTreeMap::new()));
        let unread =
            |cause, pages: &[u32]| BTreeMap::from([(cause, pages.iter().copied().collect())]);

        let mut large = same();
        large[1] = cmyk_profile(&"B".repeat(100));
        let of_one = Bounds {
            of_one: size,
            ..open()
        };
        let large = bounded(large, of_one);
        assert_eq!(large, (vec![1, 3, 4], unread(NotRead::TooLarge, &[2])));
        // Of the second page's profile one byte has no room any more.
        let bytes = Bounds {
            bytes: 2 * size - 1,
            ..open()
        };
        let spent = unread(NotRead::TooMany, &[2, 3, 4]);
        assert_eq!(bounded(same(), bytes), (vec![1], spent));
        // The first profile once more is no other one.
        let number = Bounds {
            number: 2,
            ..open()
        };
        let many = unread(NotRead::TooMany, &[3]);
        assert_eq!(bounded(same(), number), (vec![1, 2, 4], many));

        let mut longer = same();
        longer[1].extend([0; 4]);
        let mut cut = same();
        cut[1].truncate(size - 4);
        for damaged in [longer, cut] {
            let two = unread(NotRead::Damaged, &[2]);
            assert_eq!(bounded(damaged, open()), (vec![1, 3, 4], two));
        }
    }
}
