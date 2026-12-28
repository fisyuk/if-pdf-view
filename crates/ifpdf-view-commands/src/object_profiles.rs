//! The embedded profiles of CMYK objects, honored or ignored: the
//! window's choice ([`PROFILES_USED`], at first the setting's, [`APP_PROFILES`]) and what is known of
//! such profiles ([`Known`]), by which alone the command, the checkbox of the drawer Document, the
//! status line and the warning in Messages are there.
//!
//! Two sources tell of a profile: the file information, with all its pages, and the
//! engine's answers to the drawings, which find what the first does not name: the space of a
//! transparency group, the alternate of a spot ink, a profile inside a JPEG 2000 image.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ifpdf_view_document::info::Context;
use ifpdf_view_document::{Document, FileInfo};
use ifpdf_view_drawing::{
    Conversion, Drawn, ImageFilter, LayerChoice, LineWeight, ObjectProfiles, TileCache,
    simulation_sha256,
};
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

/// A profile the file information names, as the gathering's worker read it.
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
    let mut simulation = None;
    let mut list = Vec::new();
    for used in used {
        if stopped() {
            break;
        }
        let Some(sha256) = digest(&used.profile.sha256) else {
            continue;
        };
        if sha256 == *simulation.get_or_insert_with(|| simulation_sha256(document)) {
            continue;
        }
        let conversion = match &used.object {
            Some(object) => {
                let bytes = document.embedded_profile(object);
                match bytes.and_then(|bytes| Conversion::new(document, &bytes)) {
                    Some(conversion) => Some(Arc::new(conversion)),
                    None => continue,
                }
            }
            None => None,
        };
        let black = (conversion.as_ref()).and_then(|of| of.convert([0, 0, 0, 255]));
        list.push(Read {
            sha256,
            description: used.profile.description.clone(),
            pages: used.pages.clone(),
            black,
            conversion: conversion.filter(|_| list.len() < CONVERSIONS_MAX),
        });
    }
    list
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
    /// An answer under [`ObjectProfiles::Ignored`] says an object is converted all the same.
    kept: bool,
}

/// A CMYK profile of a document's objects other than the simulation profile.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ObjectProfile {
    pub sha256: [u8; 32],
    pub description: Option<String>,
    /// Its pages, sorted, the ranges joined.
    pub pages: Vec<[u32; 2]>,
    /// The file information names it, not an answer of the engine alone.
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
/// none is taken back, so a switch takes no profile off the list.
#[derive(Default)]
pub(crate) struct Known {
    read: Vec<Read>,
    told: BTreeMap<[u8; 32], Told>,
    /// Those with the earlier page first.
    list: Vec<ObjectProfile>,
}

impl Known {
    /// The conversion of a profile.
    pub fn conversion(&self, sha256: &[u8; 32]) -> Option<Arc<Conversion>> {
        let of = self.read.iter().find(|read| read.sha256 == *sha256)?;
        of.conversion.clone()
    }

    pub fn set_read(&mut self, read: Vec<Read>) {
        self.read = read;
        self.join();
    }

    /// Takes the engine's answers to the drawings of `document` under `layers`, its lines of the
    /// weight `lines` or of 1, by which an area is read.
    pub fn hear(
        &mut self,
        cache: &TileCache,
        document: &Document,
        (layers, lines): (&LayerChoice, LineWeight),
    ) {
        let mut heard = false;
        let mut weights = vec![LineWeight::default(), lines];
        weights.dedup();
        for profiles in [ObjectProfiles::Used, ObjectProfiles::Ignored] {
            for images in [ImageFilter::Document, ImageFilter::Off] {
                for &lines in &weights {
                    let drawn = Drawn {
                        layers: layers.clone(),
                        images,
                        profiles,
                        opaque: false,
                        lines,
                    };
                    for (page, notes) in cache.drawn_notes(document, &drawn) {
                        for profile in notes.profiles() {
                            let kept = profiles == ObjectProfiles::Ignored && !profile.replaced;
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
        let mut list: Vec<ObjectProfile> = (self.read.iter())
            .map(|read| {
                let told = self.told.get(&read.sha256);
                let pages = [read.pages.clone(), told.map(of).unwrap_or_default()].concat();
                ObjectProfile {
                    sha256: read.sha256,
                    description: read.description.clone(),
                    pages: ranges(pages),
                    by_info: true,
                    black: read.black,
                    kept: told.is_some_and(|told| told.kept),
                }
            })
            .collect();
        let read: BTreeSet<[u8; 32]> = list.iter().map(|of| of.sha256).collect();
        let told = (self.told.iter()).filter(|(sha256, _)| !read.contains(*sha256));
        list.extend(told.map(|(sha256, told)| ObjectProfile {
            sha256: *sha256,
            description: told.description.clone(),
            pages: ranges(of(told)),
            by_info: false,
            black: None,
            kept: told.kept,
        }));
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
    /// simulation profile: by it alone the command is on, the checkbox and the status are there.
    pub(crate) fn has_object_profiles(&self, window: WindowId) -> bool {
        (self.object_profiles(window)).is_some_and(|known| !known.list.is_empty())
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
        let list = &self.object_profiles(window)?.list;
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
        (!list.is_empty()).then(|| ifpdf_view_browse::ObjectProfiles {
            used,
            listed: listed.collect(),
            others: list.iter().filter(|of| !of.by_info).map(told).collect(),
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
                let drawn = (&view.layers.choice, view.drawn().lines);
                (open.profiles).hear(&self.cache, &open.document, drawn);
            }
        }
    }

    /// Takes or leaves the profiles in `window`: a changed choice draws the view again, as another
    /// choice of layers does ([`Session::relayer`]).
    pub(crate) fn use_profiles(&mut self, window: WindowId, used: ObjectProfiles) {
        if self
            .views
            .get(&window)
            .is_none_or(|view| view.profiles == used)
        {
            return;
        }
        self.draw_anew(window, |view| view.profiles = used);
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
                    Err(refused) => Error::new("info.read").arg("reason", &refused.message),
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
