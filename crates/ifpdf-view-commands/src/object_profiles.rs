//! The embedded profiles of CMYK objects, honored or ignored: the
//! window's choice ([`PROFILES_USED`], at first the setting's, [`APP_PROFILES`]) and what is known of
//! such profiles ([`Known`]), by which alone the command, the checkbox of the drawer Document, the
//! status line and the warning in Messages are there.
//!
//! Three sources tell of a profile: the file information, with all its pages; the walk
//! of the pages, with all the pages of what the first does not
//! name: the space of a transparency group, the alternate of a spot ink, a profile inside a JPEG
//! 2000 image; and the engine's answers to the drawings, which find the same on the pages drawn.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ifpdf_view_document::info::{Context, Pages};
use ifpdf_view_document::{
    ColorFacts, ColorWalk, Document, FileInfo, NotRead, Tilt, UnreadProfile,
};
use ifpdf_view_drawing::{
    Conversion, Drawn, ImageFilter, LayerChoice, LineWeight, ObjectProfiles, PaintsOut, TileCache,
    kept_intent, output_key, plates_key, simulation_sha256,
};
use ifpdf_view_extension as wire;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{RunContext, Session, WindowId};
use crate::extension::Registrar;
use crate::registry::{Command, MenuId, MenuPlace, NoOutput, Spec};
use crate::{CommandId, Error, InfoState};

/// `profiles.used`: "Use Embedded Profiles of CMYK Objects", of the window it runs in.
pub const PROFILES_USED: CommandId = CommandId::new("profiles.used");
/// `app.profiles`: how files open, with the profiles or by the numbers; no menu.
pub const APP_PROFILES: CommandId = CommandId::new("app.profiles");

/// The most conversions kept of a document, some 2 MB each: a profile past them has no name where a
/// page has several.
const CONVERSIONS_MAX: usize = 16;

/// A profile the file information names or the walk of the pages finds, as their worker read it.
pub(crate) struct Read {
    pub sha256: [u8; 32],
    description: Option<String>,
    pages: Vec<[u32; 2]>,
    /// The samples of pure black converted, 0/0/0/255 where it stays; none where the profile's bytes
    /// are not known.
    black: Option<[u8; 4]>,
    conversion: Option<Arc<Conversion>>,
}

/// The profiles of `info` that convert: of four components, others than the simulation profile, used
/// beyond soft masks, and with a way into the simulation profile. A damaged one converts nothing, so
/// it is left out.
pub(crate) fn read(document: &Document, info: &FileInfo, stopped: impl Fn() -> bool) -> Vec<Read> {
    let used = info.profiles().unwrap_or_default();
    let used = (used.iter()).filter(|used| {
        used.components == 4 && used.contexts.iter().any(|of| *of != Context::Smask)
    });
    let mut readings = Readings::of(document);
    for used in used {
        if stopped() {
            break;
        }
        let Some(sha256) = digest(&used.profile.sha256) else {
            continue;
        };
        let conversion = || match &used.object {
            Some(object) => {
                let bytes = document.embedded_profile(object)?;
                Some(Some(Conversion::new(document, &bytes)?))
            }
            None => Some(None),
        };
        let description = used.profile.description.clone();
        readings.take(sha256, description, used.pages.clone(), conversion);
    }
    readings.list
}

/// Whether a CMYK object has another embedded profile than `own`, the file's: by `info`, and by what
/// the walk of the pages told, `walked`, once it has ended. A damaged one counts: it is not read here.
pub(crate) fn others(info: &FileInfo, walked: Option<&ColorFacts>, own: &[u8; 32]) -> bool {
    let used = info.profiles().unwrap_or_default();
    let named = used.iter().any(|used| {
        used.components == 4
            && used.contexts.iter().any(|of| *of != Context::Smask)
            && digest(&used.profile.sha256).as_ref() != Some(own)
    });
    named || walked.is_some_and(|facts| facts.profiles().any(|(of, _)| of.sha256 != *own))
}

/// The profiles the walk of the pages found.
#[derive(Default)]
pub(crate) struct Walked {
    /// Those that convert, as [`read`] has those of the information.
    pub list: Vec<Read>,
    /// The profiles that were not read, or not tried once [`CONVERSIONS_MAX`] were, each with its
    /// pages.
    pub unread: Vec<(UnreadProfile, Pages)>,
}

/// The profiles `walk`, that of the pages of `document`, found, `facts` what its pages tell. Asks
/// `stopped` before each, and gives none where it says so. The walk keeps their bytes: under another
/// simulation profile they are read again.
pub(crate) fn walked(
    document: &Document,
    walk: &ColorWalk,
    facts: &ColorFacts,
    stopped: impl Fn() -> bool,
) -> Option<Walked> {
    let mut readings = Readings::of(document);
    let mut unread: Vec<_> = facts.unread_profiles().collect();
    let mut tried = 0;
    for (profile, pages) in facts.profiles() {
        if stopped() {
            return None;
        }
        let mut past = false;
        let conversion = || {
            // Of a hostile file each may cost a conversion that fails.
            past = tried == CONVERSIONS_MAX;
            let bytes = walk.profile_bytes(&profile.sha256).filter(|_| !past)?;
            tried += 1;
            Some(Some(Conversion::new(document, &bytes)?))
        };
        let description = profile.description.clone();
        readings.take(profile.sha256, description, pages.clone(), conversion);
        if past {
            let sha256 = Some(profile.sha256);
            let cause = NotRead::Unchecked;
            unread.push((UnreadProfile { sha256, cause }, pages));
        }
    }
    Some(Walked {
        list: readings.list,
        unread,
    })
}

/// What the gathering of a document's information gives of its profiles.
pub(crate) struct Gathered {
    /// The [`plates_key`] they were read by.
    pub output: Option<[u8; 32]>,
    pub read: Vec<Read>,
    /// Those the walk of the pages found, read by the same, where it had ended.
    pub walked: Option<Walked>,
}

impl Gathered {
    /// That of information that failed, asked by `output`.
    pub fn none(output: Option<[u8; 32]>) -> Gathered {
        Gathered {
            output,
            read: Vec::new(),
            walked: None,
        }
    }
}

/// The reading of a document's profiles one after another.
struct Readings<'a> {
    document: &'a Document,
    simulation: Option<[u8; 32]>,
    list: Vec<Read>,
}

impl Readings<'_> {
    fn of(document: &Document) -> Readings<'_> {
        Readings {
            document,
            simulation: None,
            list: Vec::new(),
        }
    }

    /// Takes the profile of the digest unless it is the simulation profile or `conversion` gives
    /// none: it has no way into that one. An inner none is of one whose bytes are not known.
    fn take(
        &mut self,
        sha256: [u8; 32],
        description: Option<String>,
        pages: Vec<[u32; 2]>,
        conversion: impl FnOnce() -> Option<Option<Conversion>>,
    ) {
        let document = self.document;
        if sha256 == *(self.simulation).get_or_insert_with(|| simulation_sha256(document)) {
            return;
        }
        let Some(conversion) = conversion() else {
            return;
        };
        let black = (conversion.as_ref()).and_then(|of| of.convert([0, 0, 0, 255]));
        let kept = self.list.len() < CONVERSIONS_MAX;
        self.list.push(Read {
            sha256,
            description,
            pages,
            black,
            conversion: conversion.filter(|_| kept).map(Arc::new),
        });
    }
}

/// The bytes of a digest in hexadecimal.
fn digest(hex: &str) -> Option<[u8; 32]> {
    let mut bytes = [0; 32];
    if hex.len() != 64 {
        return None;
    }
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * at..2 * at + 2)?, 16).ok()?;
    }
    Some(bytes)
}

/// What the engine's answers told of a profile.
#[derive(Default)]
struct Told {
    description: Option<String>,
    pages: BTreeSet<usize>,
    /// An answer under [`ObjectProfiles::Ignored`] says an object is converted all the same; of the
    /// file's output intent's under a given one, an answer under either.
    kept: bool,
}

/// A CMYK profile of a document's objects other than the simulation profile.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ObjectProfile {
    pub sha256: [u8; 32],
    pub description: Option<String>,
    /// Its pages, sorted, the ranges joined.
    pub pages: Vec<[u32; 2]>,
    /// The file information names it, not the walk of the pages or an answer of the engine alone.
    pub by_info: bool,
    /// The samples of pure black converted ([`Read::black`]).
    pub black: Option<[u8; 4]>,
    /// Converted while the profiles are ignored too: a space with a `/Range` of its own.
    pub kept: bool,
}

impl ObjectProfile {
    pub fn on(&self, page: usize) -> bool {
        (self.pages.iter()).any(|&[first, last]| (first as usize..=last as usize).contains(&page))
    }
}

/// What is known of a document's profiles. The engine's answers under either choice are joined and
/// none is taken back, so a switch takes no profile off the list. The list is joined by the
/// simulation profile in force ([`Known::under`]).
#[derive(Default)]
pub(crate) struct Known {
    /// The digest of the simulation profile, whose objects keep their numbers: never on the list.
    simulation: Option<[u8; 32]>,
    /// The digest of the output intent's under a given one ([`kept_intent`]): on the list only where
    /// the engine says that it converts an object.
    intent: Option<[u8; 32]>,
    /// The [`plates_key`] of the document.
    output: Option<[u8; 32]>,
    /// The one [`Known::read`] was read by, once it was, a failure too; and the one of
    /// [`Known::walked`], once the walk has ended.
    read_by: Option<Option<[u8; 32]>>,
    walked_by: Option<Option<[u8; 32]>>,
    read: Vec<Read>,
    /// Those the walk of the pages found.
    walked: Vec<Read>,
    /// Those the walk did not read.
    not_read: Vec<(UnreadProfile, Pages)>,
    /// The pages with one of them that nothing else names, by the cause, and those of any.
    unread: BTreeMap<NotRead, Pages>,
    unread_pages: Pages,
    told: BTreeMap<[u8; 32], Told>,
    /// Those with the earlier page first.
    list: Vec<ObjectProfile>,
}

impl Known {
    /// The conversion of a profile; none while the only one known is into another profile than the
    /// simulation profile.
    pub fn conversion(&self, sha256: &[u8; 32]) -> Option<Arc<Conversion>> {
        let read = (self.read.iter()).filter(|_| self.read_by == Some(self.output));
        let walked = (self.walked.iter()).filter(|_| self.walked_by == Some(self.output));
        let mut all = read.chain(walked);
        all.find(|read| read.sha256 == *sha256)?.conversion.clone()
    }

    /// Joins the list anew by the simulation profile `document` is seen through now.
    pub fn under(&mut self, document: &Document) {
        self.simulation = Some(simulation_sha256(document));
        self.intent = kept_intent(document);
        self.output = plates_key(document);
        self.join();
    }

    /// Whether all there is was read by `output`; what the walk found counts once it has ended.
    pub fn read_by(&self, output: Option<[u8; 32]>) -> bool {
        self.read_by == Some(output) && self.walked_by.is_none_or(|by| by == output)
    }

    /// Takes what the information's gathering gave.
    pub fn set_read(&mut self, gathered: Gathered) {
        self.read = gathered.read;
        self.read_by = Some(gathered.output);
        match gathered.walked {
            Some(walked) => self.set_walked(walked, gathered.output),
            None => self.join(),
        }
    }

    /// Takes what the walk of the pages found, read by `output`, with no more conversions than
    /// [`CONVERSIONS_MAX`] in all.
    pub fn set_walked(&mut self, Walked { mut list, unread }: Walked, output: Option<[u8; 32]>) {
        self.walked_by = Some(output);
        let room = CONVERSIONS_MAX.saturating_sub(self.read.len());
        for of in list.iter_mut().skip(room) {
            of.conversion = None;
        }
        self.walked = list;
        self.not_read = unread;
        self.join();
    }

    /// Whether no profile is known, and none is known to be there unread.
    fn is_empty(&self) -> bool {
        self.list.is_empty() && self.unread_pages.is_empty()
    }

    /// Takes the engine's answers to the drawings of `document` under `layers`, whatever the weight of
    /// its lines ([`TileCache::drawn_notes`]).
    pub fn hear(&mut self, cache: &TileCache, document: &Document, layers: &LayerChoice) {
        let mut heard = false;
        for profiles in [ObjectProfiles::Used, ObjectProfiles::Ignored] {
            for images in [ImageFilter::Document, ImageFilter::Off] {
                let drawn = Drawn {
                    layers: layers.clone(),
                    images,
                    profiles,
                    opaque: false,
                    comments: false,
                    lines: LineWeight::default(),
                    output: output_key(document),
                    media: document.shows_media(),
                    paints_out: PaintsOut::default(),
                    tilt: Tilt::NONE,
                };
                for (page, notes) in cache.drawn_notes(document, &drawn) {
                    for profile in notes.profiles() {
                        let asked = profiles == ObjectProfiles::Ignored
                            || self.intent == Some(profile.sha256);
                        let kept = asked && !profile.replaced;
                        let told = (self.told.entry(profile.sha256)).or_insert_with(|| Told {
                            description: profile.description.clone(),
                            ..Told::default()
                        });
                        heard |= told.pages.insert(page) || kept && !told.kept;
                        told.kept |= kept;
                    }
                }
            }
        }
        if heard {
            self.join();
        }
    }

    fn join(&mut self) {
        let of = |told: &Told| {
            let page = |page: &usize| u32::try_from(*page).unwrap_or(u32::MAX);
            (told.pages.iter())
                .map(|at| [page(at); 2])
                .collect::<Vec<_>>()
        };
        // Those whose objects keep their numbers.
        let stays = |sha256: &[u8; 32]| {
            let kept = self.told.get(sha256).is_some_and(|told| told.kept);
            self.simulation == Some(*sha256) || self.intent == Some(*sha256) && !kept
        };
        // Black converted by another simulation profile is not told.
        let [read_now, walked_now] =
            [self.read_by, self.walked_by].map(|by| by == Some(self.output));
        let by_info = |sha256: &[u8; 32]| self.read.iter().any(|read| read.sha256 == *sha256);
        let walked = |sha256: &[u8; 32]| self.walked.iter().find(|of| of.sha256 == *sha256);
        let found = self.walked.iter().filter(|of| !by_info(&of.sha256));
        let mut list: Vec<ObjectProfile> = (self.read.iter().map(|read| (read, true)))
            .chain(found.map(|of| (of, false)))
            .filter(|(read, _)| !stays(&read.sha256))
            .map(|(read, by_info)| {
                let current = if by_info { read_now } else { walked_now };
                let told = self.told.get(&read.sha256);
                let mut pages = read.pages.clone();
                pages.extend(walked(&read.sha256).iter().flat_map(|of| &of.pages));
                pages.extend(told.map(of).unwrap_or_default());
                ObjectProfile {
                    sha256: read.sha256,
                    description: read.description.clone(),
                    pages: ranges(pages),
                    by_info,
                    black: read.black.filter(|_| current),
                    kept: told.is_some_and(|told| told.kept),
                }
            })
            .collect();
        let read: BTreeSet<[u8; 32]> = list.iter().map(|of| of.sha256).collect();
        let told =
            (self.told.iter()).filter(|(sha256, _)| !read.contains(*sha256) && !stays(sha256));
        list.extend(told.map(|(sha256, told)| ObjectProfile {
            sha256: *sha256,
            description: told.description.clone(),
            pages: ranges(of(told)),
            by_info: false,
            black: None,
            kept: told.kept,
        }));
        // One the walk did not read may be known all the same, by the information or by a drawing that
        // converts by it: it does so on the walk's pages too.
        let mut unread: BTreeMap<NotRead, Pages> = BTreeMap::new();
        for (not_read, pages) in &self.not_read {
            if not_read.sha256.as_ref().is_some_and(stays) {
                continue;
            }
            match (list.iter_mut()).find(|of| Some(of.sha256) == not_read.sha256) {
                Some(of) => {
                    of.pages.extend(pages);
                    of.pages = ranges(std::mem::take(&mut of.pages));
                }
                None => unread.entry(not_read.cause).or_default().extend(pages),
            }
        }
        for pages in unread.values_mut() {
            *pages = ranges(std::mem::take(pages));
        }
        self.unread_pages = ranges(unread.values().flatten().copied().collect());
        self.unread = unread;
        list.sort_by_key(|of| of.pages.first().copied());
        self.list = list;
    }
}

/// `pages` sorted, those that touch or overlap joined.
fn ranges(mut pages: Vec<[u32; 2]>) -> Vec<[u32; 2]> {
    pages.sort_unstable();
    let mut joined: Vec<[u32; 2]> = Vec::new();
    for [first, last] in pages {
        match joined.last_mut() {
            Some(run) if first <= run[1].saturating_add(1) => run[1] = run[1].max(last),
            _ => joined.push([first, last]),
        }
    }
    joined
}

impl Session {
    /// The profiles known of the document `window` shows: none with no document.
    pub(crate) fn object_profiles(&self, window: WindowId) -> Option<&Known> {
        let id = self.views.get(&window)?.document?;
        self.documents.get(&id).map(|open| &open.profiles)
    }

    /// Whether the document of `window` has a CMYK object with an embedded profile other than the
    /// simulation profile, or one that was not read and may be such: by it alone the command is on,
    /// the checkbox and the status are there.
    pub(crate) fn has_object_profiles(&self, window: WindowId) -> bool {
        (self.object_profiles(window)).is_some_and(|known| !known.is_empty())
    }

    /// The pages of `window` that may have objects converted by a profile that was not read: none
    /// while the profiles are ignored.
    pub(crate) fn unread_profiles(&self, window: WindowId) -> &[[u32; 2]] {
        let honored =
            (self.views.get(&window)).is_some_and(|view| view.profiles == ObjectProfiles::Used);
        let known = self.object_profiles(window).filter(|_| honored);
        known.map_or(&[], |known| known.unread_pages.as_slice())
    }

    /// The profiles that convert objects in `window` now: none while they are ignored.
    pub(crate) fn converting(&self, window: WindowId) -> &[ObjectProfile] {
        let honored =
            (self.views.get(&window)).is_some_and(|view| view.profiles == ObjectProfiles::Used);
        let known = self.object_profiles(window).filter(|_| honored);
        known.map_or(&[], |known| known.list.as_slice())
    }

    /// What the drawer Document tells of the profiles in `window`: none while the choice is about no
    /// profile of the document.
    pub(crate) fn profiles_told(
        &self,
        window: WindowId,
    ) -> Option<ifpdf_view_browse::ObjectProfiles> {
        let view = self.views.get(&window)?;
        let known = self.object_profiles(window)?;
        let list = &known.list;
        let used = view.profiles == ObjectProfiles::Used;
        let told = |of: &ObjectProfile| ifpdf_view_browse::ObjectProfile {
            description: of.description.clone(),
            pages: of.pages.clone(),
            converted: used || of.kept,
        };
        let listed = match self.info.get(&view.document?) {
            Some(InfoState::Ready(info)) => info.profiles().unwrap_or_default(),
            _ => &[],
        };
        let listed = listed.iter().map(|used| {
            let sha256 = digest(&used.profile.sha256)?;
            list.iter().find(|of| of.sha256 == sha256).map(told)
        });
        // Those not read are told too, or the list would say that there are none.
        let unread = (known.unread.iter()).map(|(cause, pages)| ifpdf_view_browse::NotRead {
            cause: match cause {
                NotRead::TooLarge => "large",
                NotRead::TooMany => "many",
                NotRead::Damaged => "damaged",
                NotRead::Unchecked => "unchecked",
            },
            pages: pages.clone(),
        });
        let others = list.iter().filter(|of| !of.by_info).map(told);
        (!known.is_empty()).then(|| ifpdf_view_browse::ObjectProfiles {
            used,
            listed: listed.collect(),
            others: others.collect(),
            unread: unread.collect(),
        })
    }

    /// Whether an object of `page` is converted in `window` by its embedded profile.
    pub(crate) fn converted_on(&self, window: WindowId, page: usize) -> bool {
        self.converting(window).iter().any(|of| of.on(page))
    }

    /// The status line's part: the profiles the document has are ignored in `window`.
    pub fn profiles_status(&self, window: WindowId) -> Option<&'static str> {
        let ignored = self.views.get(&window)?.profiles == ObjectProfiles::Ignored;
        (ignored && self.has_object_profiles(window)).then_some("status-profiles-ignored")
    }

    /// Hears the engine's answers again for every document shown, when a page's notes came or
    /// `anew`.
    pub(super) fn hear_profiles(&mut self, anew: bool) {
        let notes = self.cache.notes_changes();
        if notes == self.profiles_heard && !anew {
            return;
        }
        self.profiles_heard = notes;
        for view in self.views.values() {
            if let Some(open) = view.document.and_then(|id| self.documents.get_mut(&id)) {
                (open.profiles).hear(&self.cache, &open.document, &view.layers.choice);
            }
        }
    }

    /// Takes or leaves the profiles in `window`: a changed choice draws the view again, as another
    /// choice of layers does ([`Session::relayer`]), and the guests are told of it.
    pub(crate) fn use_profiles(&mut self, window: WindowId, used: ObjectProfiles) {
        if self
            .views
            .get(&window)
            .is_none_or(|view| view.profiles == used)
        {
            return;
        }
        self.draw_anew(window, |view| view.profiles = used);
        if let Some(id) = self.views.get(&window).and_then(|view| view.document) {
            self.warn_of_colors(id);
        }
        self.tell_guests(window, |window| wire::Request::Simulation { window });
    }

    /// The setting's choice, by which a document opens.
    pub(super) fn opening_profiles(&self) -> ObjectProfiles {
        if self.start.object_profiles {
            ObjectProfiles::Used
        } else {
            ObjectProfiles::Ignored
        }
    }
}

/// The settings of [`PROFILES_USED`].
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UsedSettings {
    /// Left out: switches it.
    #[serde(default)]
    on: Option<bool>,
}

struct Used;

impl Command for Used {
    type Settings = UsedSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(PROFILES_USED)
            .menu(MenuPlace::new(MenuId::View, 5, 3))
            .hint("command-profiles-used-hint")
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: UsedSettings) -> Result<NoOutput, Error> {
        let Some(window) = cx.window() else {
            return Ok(NoOutput {});
        };
        let session = cx.session();
        let Some(id) = session.view(window).and_then(|view| view.document) else {
            return Ok(NoOutput {});
        };
        if !session.has_object_profiles(window) {
            // Unread information names no profile, which is not to say that the file has none.
            return Err(match session.file_info(id) {
                None | Some(InfoState::Reading) => Error::new("profiles.reading"),
                Some(InfoState::Failed(error)) => error.clone(),
                Some(InfoState::Ready(info)) => match info.profiles() {
                    Ok(_) => Error::new("profiles.none"),
                    Err(refused) => crate::error::info_refused(refused),
                },
            });
        }
        let now = session.view(window).map(|view| view.profiles) == Some(ObjectProfiles::Used);
        let used = if settings.on.unwrap_or(!now) {
            ObjectProfiles::Used
        } else {
            ObjectProfiles::Ignored
        };
        session.use_profiles(window, used);
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        Some(session.view(window)?.profiles == ObjectProfiles::Used)
    }
}

/// The settings of [`APP_PROFILES`].
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenSettings {
    on: bool,
}

struct OpenWith;

impl Command for OpenWith {
    type Settings = OpenSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_PROFILES)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: OpenSettings) -> Result<NoOutput, Error> {
        let on = settings.on;
        (cx.session()).set_application(|arrangement| arrangement.object_profiles = on);
        Ok(NoOutput {})
    }
}

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Used)?;
    r.command(OpenWith)
}
