//! The profiles a document's plates and picture are made by:
//! the CMYK profile of the file's output intent
//! ([`ifpdf_view_document::Document::intent_profile`]) where it is fit, else the engine's built-in
//! ISO Coated v2. A profile an extension gives stands in the place of the file's,
//! one of five to seven inks for the picture alone, whose plates
//! stay the file's. So the two are asked apart: [`plates`]
//! tells what the plates are made by, [`picture`] what the picture goes through. One set serves every
//! document of one profile, for as long as one of them lives.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError, Weak};
use std::thread;

use ifpdf_icc::{ErrorKind, Intent, Limits, Model, Options, Precalc, Profile, Transform};
use ifpdf_preview::{ScreenLink, Show, SpotColour, wide_profile};
use ifpdf_render::{Bits, Error, Plane, Plates, Profiles, Samples};
use ifpdf_view_document::{Document, GivenProfile, IntentProfile, NotUsed, ProfileRefused};

use crate::channels::{self, Channels};
use crate::{DrawError, Plate, Render, WideColor, preview_error, refused};

/// What a CMYK profile gives: the plates and the picture.
struct Colors {
    /// Into the profile's inks: the objects of a page in RGB, Lab and ICC colors.
    profiles: Profiles,
    picture: Arc<Picture>,
}

/// What a picture goes through.
pub(crate) struct Picture {
    /// From the profile's inks to the wide RGB of the page's picture, on the calling thread: the
    /// tiles are split over threads by their job.
    pub(crate) screen: ScreenLink,
    /// The inks' colors by [`Picture::table`].
    tables: Mutex<HashMap<[u16; 4], OwnColor>>,
    /// The channels a spot ink of a page may be, those of a profile of five to seven inks beyond the
    /// four of process, in their order.
    further: Vec<Further>,
}

/// A channel of a profile beyond Cyan, Magenta, Yellow and Black.
pub(crate) struct Further {
    /// Its number, from 0.
    pub(crate) channel: usize,
    /// The ink it is of, as the profile names it.
    name: String,
    /// Its 256 tones, the other channels 0: the ink's square is so its pixel on the page.
    pub(crate) tones: OwnColor,
}

/// The color of a spot ink by its table of 256 tones, from paper to the solid; a clone shares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnColor(Arc<SpotColour>);

impl OwnColor {
    pub(crate) fn new(table: SpotColour) -> OwnColor {
        OwnColor(Arc::new(table))
    }

    /// The color of the words `tints`, three of the wide RGB a tone, as [`OwnColor::tints`] gives
    /// them.
    pub(crate) fn of_tints(tints: [[u16; 3]; 256]) -> OwnColor {
        OwnColor::new(SpotColour::from_tints(tints))
    }

    /// A straight line in the words from paper to `solid`: a substrate's, by the share left
    /// uncovered.
    pub fn straight(solid: WideColor) -> OwnColor {
        // Paper alone has no curve to give.
        let paper = SpotColour::from_tints([[u16::MAX; 3]; 256]);
        OwnColor::new(paper.with_solid(solid.words(), &paper))
    }

    /// The color `solid` on the tint curve of this ink, or on that of `pale` where this one is too
    /// near white to have a curve.
    fn with_solid(&self, solid: WideColor, pale: &OwnColor) -> OwnColor {
        OwnColor::new(self.0.with_solid(solid.words(), &pale.0))
    }

    pub(crate) fn tints(&self) -> &[[u16; 3]; 256] {
        self.0.tints()
    }

    /// The table, as the engine's composite takes it.
    pub(crate) fn table(&self) -> &SpotColour {
        &self.0
    }

    /// The solid. In sRGB it is the ink's square, by the way the page's picture goes: its pixel
    /// there.
    pub fn solid(&self) -> WideColor {
        let [.., solid] = *self.tints();
        WideColor::new(solid)
    }
}

/// The CMYK of process Black, whose curve serves an ink too pale for one of its own.
const BLACK: [u16; 4] = [0, 0, 0, 32760];

/// The `color` a person picked for the ink of `plate`, in all its tones: on the ink's own curve, by
/// the color the file gives it, else by its CMYK; an ink of neither, or a pale one, on Black's. The
/// picture and a trial both take it from here, so OK changes nothing on the page.
pub fn picked_tints(
    render: &dyn Render,
    document: &Document,
    plate: Option<&Plate>,
    color: WideColor,
) -> Result<OwnColor, DrawError> {
    let black = render.tints(document, BLACK)?;
    let own = match plate.map(|plate| (plate.own(), plate.equivalent)) {
        Some((Some(own), _)) => own.clone(),
        Some((None, Some(equivalent))) => render.tints(document, equivalent)?,
        Some((None, None)) | None => black.clone(),
    };
    Ok(own.with_solid(color, &black))
}

/// The most tables a profile keeps, 1.5 MB of them.
const TABLES: usize = 1024;

impl Colors {
    /// The profiles with their link, some 50 ms.
    fn new(profiles: Profiles) -> Result<Colors, Error> {
        let picture = Arc::new(Picture {
            screen: ScreenLink::new(&profiles, 1)?,
            tables: Mutex::default(),
            further: Vec::new(),
        });
        Ok(Colors { profiles, picture })
    }
}

impl Picture {
    /// The link of a profile of five to seven inks with its further channels, 0.1 to 0.2 s.
    fn wide(profile: &[u8], channels: Channels) -> Result<Picture, Error> {
        let screen = ScreenLink::with_profile(profile, channels.process, 1)?;
        let further = (channels.further.into_iter())
            .filter_map(|(channel, name)| Some((channel, name?)))
            .map(|(channel, name)| {
                let tones = tones(&screen, channel)?;
                Ok(Further {
                    channel,
                    name,
                    tones,
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Picture {
            screen,
            tables: Mutex::default(),
            further,
        })
    }

    /// Which of the `plates` of a tile, all of them, are channels of the profile: each by its place
    /// there, no two one channel.
    pub(crate) fn channels(&self, plates: &[Plate]) -> Vec<(usize, &Further)> {
        let names = plates.iter().map(|plate| plate.name.as_str());
        (self.further.iter())
            .filter_map(|of| Some((channels::plate_of(names.clone(), &of.name)?, of)))
            .collect()
    }

    /// The color of an ink by its CMYK `equivalent`, its tints straight to it: of one the file gives
    /// no color of its own, and of a process ink's square. Kept, for one takes some
    /// 10 us and every tile asks for each of its spot inks; at [`TABLES`] all go, so a file of more
    /// inks pays only that time.
    pub(crate) fn table(&self, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
        let kept = || self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(table) = kept().get(&equivalent) {
            return Ok(table.clone());
        }
        // Outside the lock: the other tiles go on.
        let table = OwnColor::new(self.screen.recipe(equivalent).map_err(preview_error)?);
        let mut tables = kept();
        if tables.len() >= TABLES {
            tables.clear();
        }
        tables.insert(equivalent, table.clone());
        Ok(table)
    }
}

/// The tones of `channel` alone through `screen`, from paper to the solid.
fn tones(screen: &ScreenLink, channel: usize) -> Result<OwnColor, Error> {
    let row = Plates {
        width: 256,
        height: 1,
        bits: Bits::Eight,
        capacity: 0,
        free: 0,
        planes: vec![Plane {
            name: ifpdf_model::Name::new(b"tones"),
            samples: Samples::U8((0..=u8::MAX).collect()),
            equivalent: None,
        }],
        shared: None,
    };
    let mut words = [0; 4 * 256];
    screen.compose(&row, &[Show::Channel(channel)], &mut words)?;
    let mut tints = [[0; 3]; 256];
    for (tint, [red, green, blue, _]) in tints.iter_mut().zip(words.as_chunks().0) {
        *tint = [*red, *green, *blue];
    }
    Ok(OwnColor::of_tints(tints))
}

/// Between Lab D50 and the wide RGB, for the colors a person picks and the Lab of an ink: one pair
/// for the process, of no document's profile. Relative colorimetric with black point compensation,
/// as the page's colors go; without a table, which would only interpolate, for they serve one color
/// at a time.
struct LabLinks {
    from: Transform,
    to: Transform,
}

fn lab_links() -> Result<&'static LabLinks, DrawError> {
    static LINKS: LazyLock<Result<LabLinks, DrawError>> = LazyLock::new(|| {
        let limits = Limits::default();
        let lab = Profile::lab_d50();
        let wide = Profile::from_bytes(wide_profile(), &limits).map_err(link_error)?;
        let options = Options {
            intent: Intent::RelativeColorimetric,
            black_point_compensation: true,
            precalc: Precalc::Off,
        };
        let link = |(from, model), (to, into)| {
            Transform::new(from, model, to, into, &options, &limits).map_err(link_error)
        };
        Ok(LabLinks {
            from: link((&lab, Model::Lab), (&wide, Model::Rgb))?,
            to: link((&wide, Model::Rgb), (&lab, Model::Lab))?,
        })
    });
    LINKS.as_ref().map_err(DrawError::clone)
}

fn link_error(error: ifpdf_icc::Error) -> DrawError {
    refused("draw.link", error)
}

/// A Lab color in the wide RGB, cut to it channel by channel, by the words of the profile connection
/// space (ICC.1:2022, 6.3.4.2): a value outside its range is cut to it, no number is its low end.
pub(crate) fn from_lab([l, a, b]: [f32; 3]) -> Result<WideColor, DrawError> {
    let word = |part: f32| (f64::from(part) * 65535.0 + 0.5).clamp(0.0, 65535.0) as u16;
    let lab = [l / 100.0, (a + 128.0) / 255.0, (b + 128.0) / 255.0].map(word);
    let mut words = [0; 3];
    (lab_links()?.from)
        .apply(&lab, &mut words)
        .map_err(link_error)?;
    Ok(WideColor::new(words))
}

/// The way back.
pub(crate) fn to_lab(color: WideColor) -> Result<[f32; 3], DrawError> {
    let mut lab = [0; 3];
    (lab_links()?.to)
        .apply(&color.words(), &mut lab)
        .map_err(link_error)?;
    let [l, a, b] = lab.map(|word| f64::from(word) / 65535.0);
    Ok([l * 100.0, a * 255.0 - 128.0, b * 255.0 - 128.0].map(|value| value as f32))
}

/// The profile a document's picture is shown through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PictureProfile {
    /// The file's own, with its description.
    Own { description: Option<String> },
    /// The built-in one, and why the file's is not used; no reason for a file that is not a PDF.
    BuiltIn(Option<NotUsed>),
    /// The one an extension gave, by its name, and what is shown without it, `Own` or `BuiltIn`.
    Given {
        name: String,
        /// Of five to seven inks: the picture alone goes through it, while the plates and the ink
        /// values are by `file`.
        picture_alone: bool,
        file: Box<PictureProfile>,
    },
}

impl PictureProfile {
    /// The profile the document's plates are made by, whose the ink values are.
    pub fn of_plates(&self) -> &PictureProfile {
        match self {
            PictureProfile::Given {
                picture_alone: true,
                file,
                ..
            } => file,
            all => all,
        }
    }
}

/// The profile an extension hands over, read and with every link built, some 50 ms, one of five to
/// seven inks 0.1 to 0.2 s: for a job's thread. The links stay for as long as it is held.
pub fn given(name: &str, bytes: Arc<[u8]>) -> Result<Arc<GivenProfile>, ProfileRefused> {
    let given = GivenProfile::read(name, bytes)?;
    if given.picture_alone() {
        wide_picture(&given)?;
    } else {
        own_colors(&given.profile).map_err(|unfit| match unfit {
            Unfit::TooLarge => ProfileRefused::TooLarge,
            Unfit::Damaged => ProfileRefused::Damaged,
            Unfit::NoLink => ProfileRefused::NoConversion,
        })?;
    }
    Ok(Arc::new(given))
}

/// The given profile `document` is drawn by: none with nothing given, and where the given bytes are
/// those of the file's profile, for then nothing is replaced and all is as the file has it. What
/// depends on a given profile asks this and never [`Document::given`].
pub(crate) fn in_force(document: &Document) -> Option<&Arc<GivenProfile>> {
    let given = document.given()?;
    (given.profile.sha256 != file_sha256(document)).then_some(given)
}

/// The given profile in force that the plates of `document` are made by; none under one of the
/// picture alone.
fn given_to_plates(document: &Document) -> Option<&Arc<GivenProfile>> {
    in_force(document).filter(|given| !given.picture_alone())
}

/// The given profile in force that the picture of `document` alone goes through.
pub(crate) fn picture_alone(document: &Document) -> Option<&Arc<GivenProfile>> {
    in_force(document).filter(|given| given.picture_alone())
}

/// The SHA-256 of the given profile the picture of `document` goes through, which
/// [`crate::Drawn::output`] has for it; none while the file's own profile is in force.
pub fn output_key(document: &Document) -> Option<[u8; 32]> {
    in_force(document).map(|given| given.profile.sha256)
}

/// That of the given profile its plates are made by: for what depends on the plates and not on the
/// picture. None while the file's own makes them, under a given one of the picture alone too.
pub fn plates_key(document: &Document) -> Option<[u8; 32]> {
    given_to_plates(document).map(|given| given.profile.sha256)
}

/// Builds the links of the document's picture, some 50 ms for a profile new to the process, and tells
/// the profile: for the end of an opening, off the interface's thread. Whoever draws without it gets
/// the same links at the first call.
pub fn prepare(document: &Document) -> PictureProfile {
    let file = prepare_own(document);
    match in_force(document) {
        Some(given) => {
            if let Err(error) = picture(document) {
                // Every picture says so too.
                tracing::warn!(%error, "no links for the given profile");
            }
            PictureProfile::Given {
                name: given.name.clone(),
                picture_alone: given.picture_alone(),
                file: Box::new(file),
            }
        }
        None => file,
    }
}

/// The profile of the file's own pictures, its links built.
fn prepare_own(document: &Document) -> PictureProfile {
    let reason = match document.intent_profile() {
        None => None,
        Some(Err(reason)) => Some(reason.clone()),
        Some(Ok(own)) => match own_colors(own) {
            Ok(_) => {
                return PictureProfile::Own {
                    description: own.description.clone(),
                };
            }
            Err(unfit) => Some(unfit.not_used()),
        },
    };
    if let Err(error) = built_in() {
        // Every picture says so too.
        tracing::warn!(%error, "no links for the built-in profiles");
    }
    PictureProfile::BuiltIn(reason)
}

/// What the document's plates are made by. Under a given profile of the picture alone it is the very
/// set of the file's own state: the engine's store compares sets by pointer, and another one would
/// have it read each page again.
pub(crate) fn plates(document: &Document) -> Result<Profiles, DrawError> {
    Ok(cmyk_colors(document)?.profiles.clone())
}

/// What the document's picture goes through: called for every tile and swatch.
pub(crate) fn picture(document: &Document) -> Result<Arc<Picture>, DrawError> {
    match picture_alone(document) {
        // As in `cmyk_colors`.
        Some(given) => wide_picture(given)
            .map_err(|reason| refused("draw.link", format!("the given profile: {reason:?}"))),
        None => Ok(Arc::clone(&cmyk_colors(document)?.picture)),
    }
}

/// The colors of the CMYK profile the document's plates are made by.
fn cmyk_colors(document: &Document) -> Result<Arc<Colors>, DrawError> {
    if let Some(given) = given_to_plates(document) {
        // Its links were built before it was given: never the file's picture in its place.
        return own_colors(&given.profile)
            .map_err(|unfit| refused("draw.link", format!("the given profile: {unfit:?}")));
    }
    match document.intent_profile().and_then(Result::ok) {
        Some(own) => own_colors(own).or_else(|_| built_in()),
        None => built_in(),
    }
}

/// The SHA-256 of the document's simulation profile: the one its plates are made by. A CMYK object
/// with these very bytes keeps its numbers.
pub fn simulation_sha256(document: &Document) -> [u8; 32] {
    plates_key(document).unwrap_or_else(|| file_sha256(document))
}

/// That of the profile its picture goes through: another one only under a given profile of the
/// picture alone.
pub fn picture_sha256(document: &Document) -> [u8; 32] {
    output_key(document).unwrap_or_else(|| file_sha256(document))
}

/// That of the profile the file itself has: its output intent's, or the built-in one's.
pub fn file_sha256(document: &Document) -> [u8; 32] {
    static BUILT_IN: LazyLock<[u8; 32]> =
        LazyLock::new(|| ifpdf_view_document::sha256(built_in_profiles().bytes().output));
    own_in_use(document).map_or(*BUILT_IN, |own| own.sha256)
}

/// The SHA-256 of the output intent's profile whose objects keep their numbers under a given one,
/// though it is not the simulation profile then: read as `DeviceCMYK`, as they are under their own.
/// None while the plates are made by the file's profile.
pub fn kept_intent(document: &Document) -> Option<[u8; 32]> {
    given_to_plates(document)?;
    let own = document.intent_profile().and_then(Result::ok)?;
    Some(own.sha256)
}

/// The bytes of the document's simulation profile, for [`Document::info_for`]: which inks get
/// nothing holds for the plates made by it and no others, so under another given profile the
/// information is asked again.
pub fn output_profile(document: &Document) -> &[u8] {
    if let Some(given) = given_to_plates(document) {
        return &given.profile.bytes;
    }
    own_in_use(document).map_or(built_in_profiles().bytes().output, |own| &own.bytes)
}

/// The file's own profile where the plates are made by it.
fn own_in_use(document: &Document) -> Option<&Arc<IntentProfile>> {
    let own = document.intent_profile().and_then(Result::ok);
    own.filter(|own| own_colors(own).is_ok())
}

/// From the inks of an object's profile to the inks of the document's simulation profile, by the
/// options the engine draws with, not by those of [`check`].
/// An object with a rendering intent or a black point key of its own is drawn by others.
pub struct Conversion(Transform);

impl Conversion {
    /// None for a profile that gives no such conversion. Some 40 ms: off the interface's thread.
    pub fn new(document: &Document, profile: &[u8]) -> Option<Conversion> {
        let limits = Limits::default();
        let plates = plates(document).ok()?;
        let from = Profile::from_bytes(profile, &limits).ok()?;
        let to = Profile::from_bytes(plates.bytes().output, &limits).ok()?;
        let options = Options {
            intent: Intent::RelativeColorimetric,
            black_point_compensation: true,
            precalc: Precalc::High,
        };
        (Transform::new(&from, Model::Cmyk, &to, Model::Cmyk, &options, &limits).ok())
            .map(Conversion)
    }

    /// The samples of the plates of CMYK for the ink values `inks` of 255, as the file has them.
    pub fn convert(&self, inks: [u8; 4]) -> Option<[u8; 4]> {
        let mut out = [0; 4];
        self.0
            .apply(&inks.map(|ink| u16::from(ink) * 257), &mut out)
            .ok()?;
        // 16 bits to 8, to the nearest.
        Some(out.map(|ink| u8::try_from((u32::from(ink) + 128) / 257).unwrap_or(u8::MAX)))
    }
}

impl std::fmt::Debug for Conversion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Conversion")
    }
}

/// The engine's own profiles, one set for the process.
fn built_in_profiles() -> &'static Profiles {
    static PROFILES: LazyLock<Profiles> = LazyLock::new(Profiles::default);
    &PROFILES
}

/// The built-in profiles with their links, built at the first use.
fn built_in() -> Result<Arc<Colors>, DrawError> {
    static BUILT_IN: OnceLock<Result<Arc<Colors>, DrawError>> = OnceLock::new();
    let built = BUILT_IN.get_or_init(|| {
        let colors = Colors::new(built_in_profiles().clone()).map_err(preview_error)?;
        Ok(Arc::new(colors))
    });
    built.clone()
}

/// Why a profile gives no colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unfit {
    TooLarge,
    /// The engine cannot read it.
    Damaged,
    /// Read, it gives no link to the inks or from them.
    NoLink,
}

impl Unfit {
    fn not_used(self) -> NotUsed {
        match self {
            Unfit::TooLarge => NotUsed::TooLarge,
            Unfit::Damaged | Unfit::NoLink => NotUsed::Damaged,
        }
    }
}

/// A profile's colors, or why it is not used.
type Outcome = Result<Arc<Colors>, Unfit>;

/// A profile in use, by its bytes' SHA-256, with what is made of it.
struct Entry<T> {
    sha256: [u8; 32],
    /// The readings of the documents that use it: with the last one gone the entry goes at the
    /// next profile new to the table.
    users: Vec<Weak<IntentProfile>>,
    outcome: Arc<OnceLock<T>>,
}

type Table<T> = Mutex<Vec<Entry<T>>>;

static OWN: Table<Outcome> = Mutex::new(Vec::new());

/// The given profiles of the picture alone.
static WIDE: Table<Result<Arc<Picture>, ProfileRefused>> = Mutex::new(Vec::new());

fn own_colors(own: &Arc<IntentProfile>) -> Outcome {
    kept(&OWN, own, || build(&own.bytes))
}

/// The picture of a profile of five to seven inks.
fn wide_picture(given: &GivenProfile) -> Result<Arc<Picture>, ProfileRefused> {
    kept(&WIDE, &given.profile, || build_wide(given))
}

/// What `table` has of the profile `own`, made by `build` at the first call.
fn kept<T: Clone>(table: &Table<T>, own: &Arc<IntentProfile>, build: impl FnOnce() -> T) -> T {
    let outcome = {
        let mut table = table.lock().unwrap_or_else(PoisonError::into_inner);
        match table.iter_mut().find(|entry| entry.sha256 == own.sha256) {
            Some(entry) => {
                if !(entry.users.iter()).any(|user| std::ptr::eq(user.as_ptr(), Arc::as_ptr(own))) {
                    entry.users.retain(|user| user.strong_count() > 0);
                    entry.users.push(Arc::downgrade(own));
                }
                entry.outcome.clone()
            }
            None => {
                table.retain(|entry| entry.users.iter().any(|user| user.strong_count() > 0));
                let outcome = Arc::new(OnceLock::new());
                table.push(Entry {
                    sha256: own.sha256,
                    users: vec![Arc::downgrade(own)],
                    outcome: outcome.clone(),
                });
                outcome
            }
        }
    };
    // Outside the table's lock: another profile's documents do not wait for this one's link.
    outcome.get_or_init(build).clone()
}

/// The picture of the profile, once the engine takes its tables and its channels are told.
fn build_wide(given: &GivenProfile) -> Result<Arc<Picture>, ProfileRefused> {
    let bytes = &given.profile.bytes;
    let refused = |error: Error| {
        tracing::info!(%error, "a profile is not used");
        match error {
            Error::Limit { .. } => ProfileRefused::TooLarge,
            _ => ProfileRefused::NoConversion,
        }
    };
    let Some(channels) = channels::channels(bytes)? else {
        // What the engine refuses goes first: a cut table is no unclear order.
        ScreenLink::with_profile(bytes, [0, 1, 2, 3], 1).map_err(refused)?;
        return Err(ProfileRefused::UnknownInks(given.inks));
    };
    let picture = Picture::wide(bytes, channels).map_err(refused)?;
    Ok(Arc::new(picture))
}

/// The profile's colors, once the profile gives every link of the plates and the picture.
fn build(own: &Arc<[u8]>) -> Outcome {
    let bytes = built_in_profiles().bytes();
    let profiles = Profiles::new(
        Arc::from(bytes.gray),
        Arc::from(bytes.rgb),
        own.clone(),
        own.clone(),
    );
    let (checked, colors) = thread::scope(|scope| {
        let check = thread::Builder::new()
            .name("profile check".into())
            .spawn_scoped(scope, || check(own));
        let colors = Colors::new(profiles).map_err(|error| match error {
            Error::Limit { .. } => Unfit::TooLarge,
            // One the engine cannot read `check` has told.
            _ => Unfit::NoLink,
        });
        let checked = match check {
            Ok(check) => check.join().unwrap_or(Err(Unfit::Damaged)),
            // The system gives no thread.
            Err(_) => self::check(own),
        };
        (checked, colors)
    });
    checked?;
    Ok(Arc::new(colors?))
}

/// Whether the profile gives its links to sRGB and from it under each rendering intent. The
/// picture's own links are of one intent and one way alone; without a table of the others the engine
/// leaves the converted objects out of the page and draws the rest.
/// Nothing is sampled, so it costs a third of a link.
fn check(own: &[u8]) -> Result<(), Unfit> {
    let unfit = |error: ifpdf_icc::Error, unfit: Unfit| {
        tracing::info!(%error, "a profile is not used");
        match error.kind {
            ErrorKind::Limit => Unfit::TooLarge,
            _ => unfit,
        }
    };
    let refused = |error| unfit(error, Unfit::Damaged);
    let unlinked = |error| unfit(error, Unfit::NoLink);
    let limits = Limits::default();
    let own = Profile::from_bytes(own, &limits).map_err(refused)?;
    let rgb = Profile::from_bytes(built_in_profiles().bytes().rgb, &limits).map_err(refused)?;
    for intent in [
        Intent::Perceptual,
        Intent::RelativeColorimetric,
        Intent::Saturation,
        Intent::AbsoluteColorimetric,
    ] {
        let options = Options {
            intent,
            black_point_compensation: true,
            precalc: Precalc::Off,
        };
        Transform::new(&own, Model::Cmyk, &rgb, Model::Rgb, &options, &limits).map_err(unlinked)?;
        Transform::new(&rgb, Model::Rgb, &own, Model::Cmyk, &options, &limits).map_err(unlinked)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ifpdf_host::Cancel;
    use ifpdf_view_document::testing::{
        Embedded, WIDE_INKS, black_points_pdf, cmyk_profile, converted_pdf, fields_for_pdf,
        fields_pdf, icc_stream, intents_page_pdf, pale_cmyk_profile, printed_pdf, profile_of,
        profile_of_black, separation, stream, wide_profile as made_wide_profile,
    };

    use super::{wide_profile as wide_rgb, *};
    use crate::{
        Composite, Drawn, EngineRender, ObjectProfiles, PageNotes, PlatesRequest, Region, Render,
        ShownInk, ShownInks, Tile, TileCache, WideColor, fetch, tile_cells,
    };

    fn document(profile: Option<Vec<u8>>) -> Document {
        Document::open(printed_pdf(profile)).expect("the file opens")
    }

    /// The one tile of a page of `width` × 100 points.
    fn tile_of(document: &Document, width: u32) -> Tile {
        drawn_as(document, width, Drawn::default())
    }

    /// The same drawn as `drawn` says.
    fn drawn_as(document: &Document, width: u32, drawn: Drawn) -> Tile {
        noted_as(document, width, drawn).0
    }

    /// With the page's notes; `drawn` gets the document's output.
    fn noted_as(document: &Document, width: u32, drawn: Drawn) -> (Tile, crate::PageNotes) {
        let drawn = Drawn {
            output: output_key(document),
            ..drawn
        };
        let request = PlatesRequest {
            page: 1,
            ppi: 72,
            region: Region {
                x: 0,
                y: 0,
                width,
                height: 100,
            },
            max_k: 1,
            kept: None,
            cancel: Cancel::new(),
            drawn,
            spots: None,
            ceiling: 4,
            rough: false,
        };
        let (mut tiles, notes) =
            (EngineRender.plates_noted(document, &request)).expect("the plates");
        (tiles.remove(0), notes)
    }

    /// The page's one tile and its picture in all its inks.
    fn drawn(document: &Document) -> (Tile, Vec<u8>) {
        let tile = tile_of(document, 200);
        let inks = tile.plates.iter().map(|plate| ShownInk {
            name: plate.name.clone(),
            color: None,
            kind: crate::InkKind::Normal,
            opacity: 0,
        });
        let shown = ShownInks {
            inks: inks.collect(),
            black: false,
            back: false,
            substrate: crate::Substrate::default(),
            overlay: crate::Overlay::Simple,
        };
        let picture = EngineRender
            .composite(document, &tile, &shown)
            .expect("the picture");
        (tile, picture.srgb().rgba)
    }

    /// The samples of the plates of CMYK at the middle of each of the `N` equal fields side by
    /// side on a tile 100 high.
    fn process<const N: usize>(tile: &Tile) -> [[u8; 4]; N] {
        std::array::from_fn(|field| {
            ["Cyan", "Magenta", "Yellow", "Black"].map(|name| {
                let plate = tile.plates.iter().find(|plate| plate.name == name);
                plate.map_or(0, |plate| {
                    let width = plate.samples.len() / 100;
                    plate.samples[50 * width + width * (2 * field + 1) / (2 * N)]
                })
            })
        })
    }

    /// the file's profile changes the picture and a swatch, and
    /// no sample of DeviceCMYK or of a spot ink; the same page without the intent is drawn as ever,
    /// before the file, after it and beside it. An object tagged with that profile keeps its
    /// numbers.
    #[test]
    fn the_picture_goes_through_the_files_profile_and_leaks_into_no_other() {
        let (own, twin) = (document(Some(cmyk_profile("T2"))), document(None));
        assert!(matches!(prepare(&own), PictureProfile::Own { .. }));
        let before = drawn(&twin);
        let (ours, beside) = thread::scope(|scope| {
            let ours = scope.spawn(|| drawn(&own));
            let beside = scope.spawn(|| drawn(&twin));
            (ours.join().expect("ours"), beside.join().expect("beside"))
        });
        assert_eq!(samples(&ours.0), samples(&before.0));
        // A pixel of each half.
        for at in [50 * 200 + 50, 50 * 200 + 150] {
            let pixel = |picture: &[u8]| picture[4 * at..4 * at + 4].to_vec();
            assert_ne!(pixel(&ours.1), pixel(&before.1), "at {at}");
        }

        let swatch = |document: &Document| EngineRender.tints(document, [0, 19656, 29484, 0]);
        assert_ne!(swatch(&own).expect("ours"), swatch(&twin).expect("beside"));
        for (name, (tile, picture)) in [("beside", beside), ("after", drawn(&twin))] {
            assert_eq!(samples(&tile), samples(&before.0), "{name}");
            assert!(picture == before.1, "{name}: the picture");
        }
        let tagged = Document::open(converted_pdf(&cmyk_profile("T2"))).expect("the file opens");
        // The same 20/40/60/10 as DeviceCMYK, over the left half of both pages.
        let [numbers, _] = process(&before.0);
        let [own, _] = process(&drawn(&tagged).0);
        assert_eq!(own, numbers, "ICCBased CMYK");
    }

    /// a converted color has black point compensation where the
    /// file leaves it open, and the file's own ON and OFF win.
    #[test]
    fn a_converted_color_is_compensated_unless_the_file_forbids_it() {
        let document = Document::open(black_points_pdf()).expect("the file opens");
        let [open, on, off] = process(&tile_of(&document, 240));
        assert_eq!(open, on);
        assert_ne!(open, off);
    }

    /// with the profiles ignored an object with another profile
    /// has its numbers, those of the untagged field beside it, and nothing else changes: not an
    /// object with the simulation profile, not DeviceCMYK, not RGB.
    #[test]
    fn an_ignored_profile_gives_the_objects_numbers() {
        let own = cmyk_profile("Own of the fields");
        let simulation = built_in_profiles().bytes().output;
        let document = Document::open(fields_pdf(
            &[(&own, ""), (simulation, "")],
            &[
                &["/P0 cs 0.2 0.4 0.6 0.1 sc"],
                &["/P1 cs 0.2 0.4 0.6 0.1 sc"],
                &["0.2 0.4 0.6 0.1 k"],
                &["0.2 0.5 0.8 rg"],
            ],
        ))
        .expect("the file opens");
        let used: [_; 4] = process(&tile_of(&document, 200));
        let ignored = Drawn {
            profiles: ObjectProfiles::Ignored,
            ..Drawn::default()
        };
        let ignored: [_; 4] = process(&drawn_as(&document, 200, ignored));
        assert_ne!(used[0], used[2]);
        assert_eq!(ignored[0], ignored[2]);
        assert_eq!(used[1..], ignored[1..]);
    }

    /// the conversion kept for the texts and for the name of a
    /// point's profile gives the numbers of the plates.
    #[test]
    fn the_kept_conversion_is_the_drawings() {
        let own = pale_cmyk_profile("Own, for the conversion");
        let document = Document::open(fields_pdf(
            &[(&own, "")],
            &[&["/P0 cs 0 0 0 1 sc"], &["/P0 cs 0.9 0.9 0.7 0.4 sc"]],
        ))
        .expect("the file opens");
        let drawn: [_; 2] = process(&tile_of(&document, 200));
        // The second color tells the engine's precalculated table from none, by 14 of 255.
        let bytes = document.embedded_profile("5 0").expect("its bytes");
        let conversion = Conversion::new(&document, &bytes).expect("a conversion");
        for (inks, drawn) in [[0, 0, 0, 255], [230, 230, 179, 102]]
            .into_iter()
            .zip(drawn)
        {
            let told = conversion.convert(inks).expect("the numbers");
            let near = told.iter().zip(drawn).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "{inks:?}: {told:?} told, {drawn:?} drawn");
        }
    }

    /// a profile without its way into the inks is refused, and the page is drawn by the
    /// built-in set with its RGB object, which that profile would leave out.
    #[test]
    fn a_profile_without_its_way_into_the_inks_loses_no_object() {
        let mut profile = cmyk_profile("T3");
        // The first is the tag table's: the signatures stand before the data.
        let tag = profile.windows(4).position(|name| name == b"B2A0");
        profile[tag.expect("the tag")..][..4].copy_from_slice(b"none");
        let document = Document::open(converted_pdf(&profile)).expect("the file opens");
        assert_eq!(
            prepare(&document),
            PictureProfile::BuiltIn(Some(NotUsed::Damaged))
        );
        let [_, rgb] = process(&drawn(&document).0);
        assert_ne!(rgb, [0; 4], "the RGB object is inked");
    }

    pub(crate) fn given_of(profile: &[u8]) -> Arc<GivenProfile> {
        given("Given", Arc::from(profile)).expect("the profile is taken")
    }




    #[test]
    fn a_given_profile_is_the_files_own() {
        let [own, given, third] = [
            cmyk_profile("As if, the file's"),
            pale_cmyk_profile("As if, the given"),
            profile_of_black("As if, a third", 0.5),
        ];
        // The image lies in the sixth of seven fields, under a spot of 0 % that overprints it.
        let image = "q 29 0 0 100 142.5 0 cm /Im Do Q /Over gs /S cs 0 scn";
        let page = |intent: Option<&[u8]>| {
            let pdf = fields_for_pdf(
                intent,
                &[(&third, "")],
                &[
                    &["0.2 0.4 0.6 0.1 k"],
                    &["/S cs 0.7 scn"],
                    &["0.2 0.5 0.8 rg"],
                    &["/L cs 60 -40 30 sc"],
                    &["/G cs 0.4 sc"],
                    &[image],
                    &["/P0 cs 0.2 0.4 0.6 0.1 sc"],
                ],
            );
            Document::open(pdf).expect("the file opens")
        };
        let wanted = drawn(&page(Some(&given)));
        let given = given_of(&given);
        let screen = profile_of("Screen", b"RGB ");
        for (what, intent) in [
            ("no intent", None),
            ("an RGB one", Some(&screen)),
            ("a CMYK one", Some(&own)),
        ] {
            let file = page(intent.map(Vec::as_slice));
            assert_ne!(drawn(&file).0.plates, wanted.0.plates, "{what}: the file's");
            let under = drawn(&file.under(Some(given.clone())));
            assert_eq!(under.0.plates, wanted.0.plates, "{what}");
            assert!(under.1 == wanted.1, "{what}: the picture");
        }
    }

    /// Check 2: the objects tagged with a CMYK profile under a given one. Defects: an object of the
    /// file's own printing condition converted; a branch that asks whether a profile is given and not
    /// whether it is in force, whose tiles would lie under the file's own key.
    #[test]
    fn tagged_objects_under_a_given_profile() {
        let [own, given, third] = [
            cmyk_profile("Tagged, the file's"),
            pale_cmyk_profile("Tagged, the given"),
            profile_of_black("Tagged, a third", 0.5),
        ];
        let paints =
            ["/P0 cs", "/P1 cs", "/P2 cs"].map(|space| format!("{space} 0.9 0.9 0.7 0.4 sc"));
        let fields = [
            &[paints[0].as_str()][..],
            &[&paints[1]],
            &[&paints[2]],
            &["0.9 0.9 0.7 0.4 k"],
        ];
        let profiles = [
            (own.as_slice(), ""),
            (given.as_slice(), ""),
            (third.as_slice(), ""),
        ];
        let file = Document::open(fields_for_pdf(Some(&own), &profiles, &fields));
        let file = file.expect("the file opens").under(Some(given_of(&given)));
        let conversion = Conversion::new(&file, &third).expect("a conversion");
        let converted = conversion.convert([230, 230, 179, 102]).expect("numbers");
        for profiles in [ObjectProfiles::Used, ObjectProfiles::Ignored] {
            let (tile, notes) = noted_as(
                &file,
                200,
                Drawn {
                    profiles,
                    ..Drawn::default()
                },
            );
            let [of_own, of_given, of_third, plain] = process(&tile);
            assert_eq!([of_own, of_given], [plain; 2], "{profiles:?}");
            let wanted = match profiles {
                ObjectProfiles::Used => converted,
                ObjectProfiles::Ignored => plain,
            };
            let near = of_third.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "{profiles:?}: {of_third:?} drawn, {wanted:?} told");
            let named: Vec<_> = notes.profiles().iter().map(|of| of.sha256).collect();
            assert_eq!(named, [ifpdf_view_document::sha256(&third)], "{profiles:?}");
        }
        assert_ne!(converted, [230, 230, 179, 102]);

        // The very profile of the file, on an object the listed mode draws otherwise: in a group of
        // another ICC-based CMYK space the engine gives overprint mode 1 to DeviceCMYK alone.
        let group = "/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Resources << /ColorSpace \
                     << /P0 [/ICCBased 5 0 R] >> /ExtGState << /Over << /op true /OPM 1 >> >> >> \
                     /Group << /S /Transparency /I true /CS [/ICCBased 7 0 R] >>";
        let content = "1 0 0 0 k 0 0 200 100 re f /Over gs /P0 cs 0 0.5 0 0 sc 0 0 200 100 re f";
        let file = Document::open(intents_page_pdf(
            &[("GTS_PDFX", "Custom", Embedded::Profile(own.clone()))],
            "<< /XObject << /F 6 0 R >> /ExtGState << /H << /ca 0.5 >> >> >>",
            "/H gs /F Do",
            vec![
                icc_stream(&own),
                stream(group, content.as_bytes()),
                icc_stream(&third),
            ],
        ));
        let file = file.expect("the file opens");
        let same = file.under(Some(given_of(&own)));
        assert_eq!(output_key(&same), None);
        assert_eq!(tile_of(&same, 200), tile_of(&file, 200));
        assert_eq!(prepare(&same), prepare(&file));
        // Under a profile of the picture alone the plates are the file's, this object's too.
        let wide = file.under(Some(given_of(&wide("Tagged, six inks"))));
        let same = samples(&tile_of(&wide, 200)) == samples(&tile_of(&file, 200));
        assert!(same, "the plates under a profile of the picture alone");
    }

    /// A profile of the six inks of [`WIDE_INKS`], named.
    pub(crate) fn wide(description: &str) -> Vec<u8> {
        made_wide_profile(description, &WIDE_INKS, true)
    }

    fn samples(tile: &Tile) -> Vec<(String, Vec<u8>)> {
        (tile.plates.iter())
            .map(|plate| (plate.name.clone(), plate.samples.to_vec()))
            .collect()
    }




    #[test]
    fn a_profile_of_six_inks_is_of_the_picture_alone() {
        let [own, third] = [
            cmyk_profile("Six inks, the file's"),
            profile_of_black("Six inks, a third", 0.5),
        ];
        let resources = format!(
            "<< /ColorSpace << /P [/ICCBased 5 0 R] /S {} /V {} >> \
             /ExtGState << /Over << /op true /OP true /OPM 1 >> >> >>",
            separation("Spot", [0.0, 0.6, 0.9, 0.0]),
            separation("Varnish", [0.3, 0.0, 0.0, 0.2]),
        );
        let fields = [
            "0.2 0.4 0.6 0.1 k",
            "0.2 0.5 0.8 rg",
            "/P cs 0.2 0.4 0.6 0.1 sc",
            // Over the DeviceCMYK that lies under it.
            "/Over gs /V cs 0.6 scn",
            "/V cs 1 scn",
            "/S cs 1 scn",
        ];
        let mut content = "0.2 0.4 0.6 0.1 k 90 0 30 100 re f ".to_string();
        for (at, paint) in fields.iter().enumerate() {
            content += &format!("q {paint} {} 0 30 100 re f Q ", 30 * at);
        }
        let intent = [("GTS_PDFX", "Custom", Embedded::Profile(own))];
        let pdf = intents_page_pdf(&intent, &resources, &content, vec![icc_stream(&third)]);
        let file = Document::open(pdf).expect("the file opens");
        let press = wide("Six inks");
        let under = file.under(Some(given_of(&press)));

        let [(plain, of_file), (tile, notes)] =
            [&file, &under].map(|document| noted_as(document, 200, Drawn::default()));
        assert!(samples(&tile) == samples(&plain), "the plates");
        assert_eq!(notes.profiles(), of_file.profiles());
        assert!(!notes.profiles().is_empty(), "the tagged object is told");

        // The words in the order of the profile's channels: Violet, Black, Cyan, Yellow, Magenta,
        // Varnish.
        let limits = Limits::default();
        let [from, to] =
            [&press, wide_rgb()].map(|bytes| Profile::from_bytes(bytes, &limits).expect("reads"));
        let options = Options {
            intent: Intent::RelativeColorimetric,
            black_point_compensation: true,
            precalc: Precalc::Off,
        };
        let link = Transform::from_inks(&from, &to, Model::Rgb, &options, &limits).expect("links");
        let through = |inks: [f64; 6]| {
            let mut words = [0; 3];
            let inks = inks.map(|ink| (ink * 65535.0).round() as u16);
            link.apply(&inks, &mut words).expect("a color");
            words
        };
        let pictured = |varnish: Option<WideColor>| {
            let inks = tile.plates.iter().map(|plate| ShownInk {
                name: plate.name.clone(),
                color: varnish.filter(|_| plate.name == "Varnish"),
                kind: crate::InkKind::Normal,
                opacity: 0,
            });
            let shown = ShownInks {
                inks: inks.collect(),
                black: false,
                back: false,
                substrate: crate::Substrate::default(),
                overlay: crate::Overlay::Simple,
            };
            let picture = EngineRender.composite(&under, &tile, &shown);
            let picture = picture.expect("the picture");
            // The pixel at the middle of each field.
            [0, 1, 2, 3, 4, 5].map(|field| {
                let at = 4 * (50 * 200 + 30 * field + 15);
                [picture.rgba[at], picture.rgba[at + 1], picture.rgba[at + 2]]
            })
        };
        let near = |a: [u16; 3], b: [u16; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 257);
        let picture = pictured(None);
        for (what, pixel, inks) in [
            ("DeviceCMYK", picture[0], [0.0, 0.1, 0.2, 0.6, 0.4, 0.0]),
            (
                "Varnish over it",
                picture[3],
                [0.0, 0.1, 0.2, 0.6, 0.4, 0.6],
            ),
            ("Varnish alone", picture[4], [0.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
            ("Spot", picture[5], [0.0, 0.0, 0.0, 0.9, 0.6, 0.0]),
        ] {
            let wanted = through(inks);
            assert!(near(pixel, wanted), "{what}: {pixel:?}, not {wanted:?}");
        }
        let square = tile.plates.iter().find(|plate| plate.name == "Varnish");
        let square = square.and_then(Plate::own).expect("its tones").solid();
        assert!(near(square.words(), picture[4]), "{square:?}: its square");

        let red = WideColor::from_srgb([220, 30, 30]);
        let picked = pictured(Some(red));
        assert!(
            near(picked[4], red.words()),
            "a picked color: {:?}",
            picked[4]
        );
        assert_eq!(picked[0], picture[0]);
    }



    #[test]
    fn an_unclear_order_of_inks_is_told_apart_from_a_cut_table() {
        let mut inks = WIDE_INKS;
        inks[5].1 = [55.0, 70.0, 5.0];
        let two_magentas = made_wide_profile("Two magentas", &inks, false);
        let mut cut = made_wide_profile("Cut", &WIDE_INKS, false);
        // The nodes of `A2B0`, from the second half on, and the curves behind them.
        let table = cut
            .windows(4)
            .position(|name| name == b"mft1")
            .expect("a table");
        let nodes = table + 48 + 6 * 256;
        let end = nodes + 3 * 64;
        cut[nodes + 3 * 32..end].fill(0);
        for (what, profile, reason) in [
            ("two magentas", two_magentas, ProfileRefused::UnknownInks(6)),
            ("a cut table", cut, ProfileRefused::NoConversion),
        ] {
            assert_eq!(
                given(what, Arc::from(profile)).err(),
                Some(reason),
                "{what}"
            );
        }
    }

    /// The engine, counting the cells asked of it.
    #[derive(Default)]
    pub(crate) struct Asked(AtomicUsize);

    impl Asked {
        /// The cells asked since the last look.
        pub(crate) fn cells(&self) -> usize {
            self.0.swap(0, Ordering::SeqCst)
        }
    }

    impl Render for Asked {
        fn plates(&self, d: &Document, request: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
            Ok(self.plates_noted(d, request)?.0)
        }

        fn plates_noted(
            &self,
            document: &Document,
            request: &PlatesRequest,
        ) -> Result<(Vec<Tile>, PageNotes), DrawError> {
            let raster = self.raster(document, request.page, request.ppi)?;
            let cells = tile_cells(request.region, raster)?.len();
            self.0.fetch_add(cells, Ordering::SeqCst);
            EngineRender.plates_noted(document, request)
        }

        fn composite(
            &self,
            document: &Document,
            tile: &Tile,
            shown: &ShownInks,
        ) -> Result<Composite<u16>, DrawError> {
            EngineRender.composite(document, tile, shown)
        }

        fn tints(&self, d: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
            EngineRender.tints(d, equivalent)
        }

        fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
            EngineRender.from_lab(lab)
        }

        fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
            EngineRender.to_lab(color)
        }

        fn size(&self, d: &Document, page: usize) -> Result<[f64; 2], DrawError> {
            EngineRender.size(d, page)
        }

        fn raster(&self, d: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
            EngineRender.raster(d, page, ppi)
        }
    }

    /// Over DeviceCMYK two spot inks, one by DeviceCMYK and one by Lab, half transparent.
    pub(crate) const TWO_SPOTS: &str = "0.1 0.2 0.3 0.4 k 0 0 200 100 re f /S cs 0.7 sc \
         10 10 100 60 re f q /Half gs /T cs 0.8 sc 50 20 110 70 re f Q";

    /// A page of 200 × 100 points for print by `intent`, with the spot inks of [`TWO_SPOTS`] and the
    /// space `/P` of the profile `tag`: 3 × 2 tiles at [`PPI`].
    pub(crate) fn page_for(intent: &[u8], tag: &[u8], content: &str) -> Document {
        let resources = format!(
            "<< /ColorSpace << /P [/ICCBased 5 0 R] /S {} /T [/Separation /Varnish [/Lab << \
             /WhitePoint [0.9642 1 0.8249] /Range [-128 127 -128 127] >>] << /FunctionType 2 \
             /Domain [0 1] /C0 [100 0 0] /C1 [50 60 -30] /N 1 >>] >> /ExtGState << /Half \
             << /ca 0.5 >> >> >>",
            separation("Spot", [0.0, 0.6, 0.9, 0.0])
        );
        let intent = [("GTS_PDFX", "Custom", Embedded::Profile(intent.to_vec()))];
        let pdf = intents_page_pdf(&intent, &resources, content, vec![icc_stream(tag)]);
        Document::open(pdf).expect("the file opens")
    }

    /// The columns of pixels of the page of [`page_for`] at this ppi, of 600 × 300.
    pub(crate) const PPI: u32 = 216;
    pub(crate) const ALL: std::ops::Range<u32> = 0..600;

    /// The request of [`asked_of`].
    pub(crate) fn request_of(
        document: &Document,
        profiles: ObjectProfiles,
        columns: std::ops::Range<u32>,
    ) -> PlatesRequest {
        PlatesRequest {
            page: 1,
            ppi: PPI,
            region: Region {
                x: columns.start,
                y: 0,
                width: columns.end - columns.start,
                height: 300,
            },
            max_k: 4,
            kept: None,
            cancel: Cancel::new(),
            drawn: Drawn {
                profiles,
                output: output_key(document),
                ..Drawn::default()
            },
            spots: None,
            ceiling: 4,
            rough: false,
        }
    }

    /// The smoothed tiles of `columns` through `cache`, in the order of their cells.
    pub(crate) fn asked_of(
        cache: &TileCache,
        render: &Asked,
        document: &Document,
        profiles: ObjectProfiles,
        columns: std::ops::Range<u32>,
    ) -> Vec<Arc<Tile>> {
        let request = request_of(document, profiles, columns);
        let mut tiles = fetch(cache, render, document, &request).expect("the tiles");
        tiles.sort_unstable_by_key(|tile| (tile.key.row, tile.key.column));
        tiles
    }





    #[test]
    fn a_tile_taken_over_is_the_engines() {
        use ObjectProfiles::{Ignored, Used};
        let [own, first, second, third] = [
            cmyk_profile("Taken over, the file's"),
            pale_cmyk_profile("Taken over, P"),
            profile_of_black("Taken over, Q", 0.5),
            profile_of_black("Taken over, a third", 0.7),
        ];
        let [p, q] = [&first, &second].map(|profile| Some(given_of(profile)));
        // The page's ink Varnish is a channel of it.
        let w = Some(given_of(&wide("Taken over, six inks")));
        let plain = "0.1 0.2 0.3 0.4 k 0 0 200 100 re f 0.5 g 20 20 90 60 re f";
        let tagged = "0.1 0.2 0.3 0.4 k 0 0 200 100 re f /P cs 0.9 0.9 0.7 0.4 sc 20 5 160 90 re f";
        let logo = format!("{TWO_SPOTS} 0.2 0.5 0.8 rg 176 5 15 90 re f");
        let (whole, apart) = (&[ALL][..], &[0..512, 512..600][..]);
        for (what, content, tag, profiles, [from, to], requests, cells) in [
            ("spots", TWO_SPOTS, &third, Used, [&None, &p], whole, 1),
            ("P to Q", TWO_SPOTS, &third, Used, [&p, &q], whole, 1),
            ("no spot", plain, &third, Used, [&None, &p], whole, 0),
            ("RGB", &logo, &third, Used, [&None, &p], apart, 2),
            ("a third", tagged, &third, Ignored, [&None, &p], whole, 0),
            ("of P", tagged, &first, Ignored, [&p, &q], whole, 6),
            ("of the file", tagged, &own, Used, [&p, &None], whole, 6),
            // Asked whole, the cell drawn for the colors would have another mark than its twin.
            ("six inks", &logo, &third, Used, [&None, &w], apart, 1),
            ("back", &logo, &third, Used, [&w, &None], apart, 1),
            ("P to six inks", &logo, &third, Used, [&p, &w], apart, 2),
        ] {
            let page = page_for(&own, tag, content);
            let [from, to] = [from, to].map(|given| page.under(given.clone()));
            let (render, cache) = (Asked::default(), TileCache::new(1 << 30, None));
            let ask = |cache: &TileCache, document: &Document, columns: &std::ops::Range<u32>| {
                asked_of(cache, &render, document, profiles, columns.clone())
            };
            for columns in requests {
                ask(&cache, &from, columns);
            }
            assert_eq!(render.cells(), 6, "{what}: the first state");
            let tiles = ask(&cache, &to, &ALL);
            assert_eq!(render.cells(), cells, "{what}: the cells asked");
            let anew = TileCache::new(1 << 30, None);
            for columns in requests {
                ask(&anew, &to, columns);
            }
            assert!(tiles == ask(&anew, &to, &ALL), "{what}: the tiles");
            let drawn = Drawn {
                profiles,
                output: output_key(&to),
                ..Drawn::default()
            };
            let [told, wanted] = [&cache, &anew].map(|cache| {
                cache
                    .notes(&to, 1, &drawn)
                    .expect("notes")
                    .profiles()
                    .to_vec()
            });
            assert_eq!(told, wanted, "{what}: the profiles");
        }
    }

    /// Check 3, the reason only the links tell.
    #[test]
    fn a_given_profile_without_its_way_into_the_inks_is_refused() {
        let mut profile = cmyk_profile("One way");
        let tag = profile.windows(4).position(|name| name == b"B2A0");
        profile[tag.expect("the tag")..][..4].copy_from_slice(b"none");
        let refused = given("One way", Arc::from(profile)).err();
        assert_eq!(refused, Some(ProfileRefused::NoConversion));
    }

    /// the documents of one profile share one set, which lives as long as one of them and no
    /// longer, and the table holds one reading of each. Its profiles are this test's own.
    #[test]
    fn one_set_serves_the_documents_of_one_profile() {
        let readings = |sha256: [u8; 32]| {
            let table = OWN.lock().expect("the table");
            (table.iter().find(|entry| entry.sha256 == sha256)).map(|entry| entry.users.len())
        };
        let miss = |name: &str| {
            let other = document(Some(cmyk_profile(name)));
            cmyk_colors(&other).expect("the colors of another profile");
        };
        let [first, second] = [(); 2].map(|()| document(Some(cmyk_profile("T4"))));
        let sha256 = first
            .intent_profile()
            .expect("a PDF")
            .expect("its profile")
            .sha256;
        let set = cmyk_colors(&first).expect("the colors");
        assert!(!Arc::ptr_eq(&set, &built_in().expect("the built-in")));
        for _ in 0..5 {
            for document in [&first, &second] {
                assert!(Arc::ptr_eq(
                    &set,
                    &cmyk_colors(document).expect("the colors")
                ));
            }
        }
        assert_eq!(readings(sha256), Some(2));
        drop(first);
        miss("T4, a second profile");
        assert!(Arc::ptr_eq(
            &set,
            &cmyk_colors(&second).expect("the colors")
        ));
        drop(second);
        miss("T4, a third profile");
        assert_eq!(readings(sha256), None);
    }
}
