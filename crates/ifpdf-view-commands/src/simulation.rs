//! The profile an extension gives for the document of a window, in place of that of the file's output
//! intent: read by a job, put in force, taken back. View keeps it
//! while its document is shown in that window and stores it nowhere. And the one given for the files
//! opened from then on: it stands in the program and is laid on as a document comes into its
//! window, from where on it is that window's gift.

use std::sync::Arc;

use ifpdf_view_document::{Document, FileInfo, GivenProfile, ProfileRefused};
use ifpdf_view_drawing::{
    ObjectProfiles, PictureProfile, file_sha256, output_key, picture_sha256, prepare,
};
use ifpdf_view_extension as wire;

use super::{
    DocumentId, Job, JobError, JobHandle, JobResult, Jobs, Open, Opened, RunContext, Session, View,
    Way, WindowId, object_profiles,
};
use crate::extension::{Registrar, Text};
use crate::registry::{Command, NoOutput, NoSettings, Spec};
use crate::texts::TextKey;
use crate::timing::{CallLog, JobLog};
use crate::{CommandId, Error, InfoState, remarks};

/// The command of the strip's button: the document of the window is seen through the profile of its own
/// output intent again, whoever gave the other.
pub const SIMULATION_OWN: CommandId = CommandId::new("simulation.own");

/// A profile given for the document of a window, and the extension that gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Gift {
    pub by: &'static str,
    pub profile: Arc<GivenProfile>,
}

/// The profile the files opened are seen through, those of `files`.
pub(super) struct Standing {
    gift: Gift,
    files: wire::OpenedFiles,
}

/// What a gift is given for, each with one reading at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum GiftFor {
    /// The document of a window.
    Window(WindowId),
    /// The files opened from then on.
    Opened,
}

impl GiftFor {
    /// The window of its lines in the job log.
    fn window(self) -> Option<WindowId> {
        match self {
            GiftFor::Window(window) => Some(window),
            GiftFor::Opened => None,
        }
    }
}

/// A gift being read.
pub(super) struct GiftJob {
    by: &'static str,
    name: String,
    /// Of one [`GiftFor::Opened`]: the files it is for once it stands.
    files: wire::OpenedFiles,
    reading: Reading,
}

enum Reading {
    /// Its job starts at the next poll.
    Due(Arc<[u8]>),
    Runs(JobHandle, JobLog),
}

/// What its job gives.
type Read = Result<Arc<GivenProfile>, ProfileRefused>;

/// The strip over the page of a document seen through a profile that is not its file's.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileStrip {
    pub text: Text,
    /// Whether the profile can be taken back now: not while another is being read.
    pub returns: bool,
}

/// Whether a profile for `files` is for the file with `picture`: by what the file is seen through
/// without any gift, for the job that opened it may have laid one on.
fn is_for(files: wire::OpenedFiles, picture: &PictureProfile) -> bool {
    let file = match picture {
        PictureProfile::Given { file, .. } => file.as_ref(),
        file => file,
    };
    match files {
        wire::OpenedFiles::Every => true,
        wire::OpenedFiles::WithoutOwn => matches!(file, PictureProfile::BuiltIn(_)),
    }
}

/// The status line's words on the simulation profile.
#[derive(Clone, Debug, PartialEq)]
pub struct SimulationStatus {
    pub text: Text,
    /// It is not the file's, or the file's is left out: yellow, first in the line. Else the built-in
    /// one of a file that brings none, plain and in its middle.
    pub warns: bool,
}

/// The status line's words on `picture`, that of a file that is a PDF itself where `own_pdf`:
/// none under the file's own profile, and none on
/// the built-in one of any other file, which is not for print.
pub(crate) fn status_of(picture: &PictureProfile, own_pdf: bool) -> Option<SimulationStatus> {
    match picture {
        PictureProfile::Given { name, file, .. } => {
            let id = match **file {
                PictureProfile::Own { .. } => "status-simulation",
                PictureProfile::BuiltIn(_) | PictureProfile::Given { .. } => {
                    "status-simulation-built-in"
                }
            };
            let name = crate::remarks::named(name).unwrap_or_default();
            Some(SimulationStatus {
                text: Text::Message {
                    key: TextKey::message(id),
                    args: vec![("profile", name)],
                },
                warns: true,
            })
        }
        PictureProfile::BuiltIn(Some(reason)) if own_pdf => {
            let built_in = Text::Key(TextKey::message("status-built-in"));
            Some(match crate::remarks::left_out(reason) {
                Some(why) => SimulationStatus {
                    text: Text::Join(vec![why, Text::Plain(". ".to_string()), built_in]),
                    warns: true,
                },
                None => SimulationStatus {
                    text: built_in,
                    warns: false,
                },
            })
        }
        PictureProfile::Own { .. } | PictureProfile::BuiltIn(_) => None,
    }
}

impl View {
    /// The profile given for the window's document, in force or the same as the file's.
    pub(crate) fn given(&self) -> Option<&Gift> {
        self.given.as_ref()
    }

    /// `gift`, another than before, is in force from now on: a strip closed told of the other one.
    fn gets(&mut self, gift: Option<Gift>) {
        self.given = gift;
        self.strip_closed = false;
    }
}

impl Opened {
    /// Lays the profile of `gift` on the document where the job that made it did not: another was
    /// given meanwhile, or that one taken back. The links are there, of both.
    pub(super) fn seen_through(&mut self, gift: Option<&Gift>) {
        let given = gift.map(|gift| &gift.profile);
        if self.document.given() != given {
            self.document = self.document.under(given.map(Arc::clone));
            self.picture = prepare(&self.document);
        }
    }
}

impl Open {
    /// Lays the profile of `gift` on the document, or takes away the one there: the one place that
    /// does either.
    fn see_through(&mut self, gift: Option<&Gift>) {
        self.document = self
            .document
            .under(gift.map(|gift| Arc::clone(&gift.profile)));
        self.picture = prepare(&self.document);
        if let Some(walking) = &mut self.walking {
            walking.document = self.document.clone();
        }
        self.profiles.under(&self.document);
    }

    /// Whether it is a PDF itself, neither made of another file nor drawn by a format's reader.
    fn own_pdf(&self) -> bool {
        self.document.made().is_none() && self.document.format().is_none()
    }

    /// Makes View's own warnings and the words of the strip, by `info`, the file's information where
    /// it is there, and by the walk of the pages once that has ended; `honored`: the embedded profiles
    /// of CMYK objects are used. A made PDF has none: its colors are its maker's, and no other program
    /// will convert it.
    fn warn_of_colors(&mut self, info: Option<&FileInfo>, honored: bool) {
        if !self.own_pdf() {
            return;
        }
        let own = self.document.intent_profile().and_then(Result::ok);
        // The profile the plates are made by: the warnings tell of ink values. Under a given one no
        // output intent's is used.
        let plates = matches!(self.picture.of_plates(), PictureProfile::Own { .. });
        let used = own.filter(|_| plates).map(|own| &own.sha256);
        let walked = self.walked.as_deref();
        let colors = info.and_then(|info| info.print_colors(used, walked));
        let mixed = colors.as_ref().is_some_and(|colors| {
            let pages = [
                &colors.rgb,
                &colors.lab,
                &colors.rgb_group,
                &colors.gray_group,
            ];
            colors.profiled_gray || pages.iter().any(|pages| !pages.is_empty())
        });
        let others = || {
            let (info, own) = info.zip(own)?;
            Some(honored && object_profiles::others(info, walked, &own.sha256))
        };
        let foreign = match &self.picture {
            PictureProfile::Given {
                name,
                picture_alone: false,
                file,
            } => match &**file {
                PictureProfile::Own { description } if mixed || others() == Some(true) => {
                    Some(remarks::of_foreign(name, description.as_deref()))
                }
                _ => None,
            },
            _ => None,
        };
        let (strip, warning) = foreign.map(|of| (of.strip, of.warning)).unzip();
        let mut said: Vec<_> = (warning.into_iter())
            .chain(remarks::of_left_out(&self.picture))
            .collect();
        if let Some(colors) = &colors {
            let pages = self.document.page_count();
            said.extend(remarks::of_colors(colors, &self.picture, pages));
        }
        self.remarks = said;
        self.foreign = strip;
    }
}

impl Session {
    /// Makes View's own warnings of the document `id` anew, and the words of its strip: the one place
    /// that does, for all they are made of is here.
    pub(super) fn warn_of_colors(&mut self, id: DocumentId) {
        // The tab Differences shows the document of its second file, by the same choice.
        let honored = (self.views.values())
            .any(|view| view.document == Some(id) && view.profiles == ObjectProfiles::Used);
        let info = match self.info.get(&id) {
            Some(InfoState::Ready(info)) => Some(&**info),
            _ => None,
        };
        if let Some(open) = self.documents.get_mut(&id) {
            open.warn_of_colors(info, honored);
        }
    }

    /// `by` gives the profile of `bytes`, called `name`, for the document of `window`: it takes the
    /// place of one still being read, and is in force once it is read. The picture stays meanwhile.
    pub(crate) fn give_profile(
        &mut self,
        window: WindowId,
        by: &'static str,
        name: String,
        bytes: Arc<[u8]>,
    ) {
        self.read_gift(
            GiftFor::Window(window),
            GiftJob {
                by,
                name,
                files: wire::OpenedFiles::Every,
                reading: Reading::Due(bytes),
            },
        );
    }

    /// `by` gives the profile of `bytes`, called `name`, for those of the files opened from now on
    /// that `files` says: it takes the place of the one that stands once it is read. The windows that
    /// show a document keep theirs.
    pub(crate) fn give_on_open(
        &mut self,
        by: &'static str,
        name: String,
        bytes: Arc<[u8]>,
        files: wire::OpenedFiles,
    ) {
        self.read_gift(
            GiftFor::Opened,
            GiftJob {
                by,
                name,
                files,
                reading: Reading::Due(bytes),
            },
        );
    }

    fn read_gift(&mut self, of: GiftFor, job: GiftJob) {
        self.end_gift(of);
        self.gifts.insert(of, job);
    }

    /// `by` takes back what it gave for `window`, read or not: the file's own profile is in force
    /// again. Nothing where the last gift there is another's.
    pub(crate) fn take_back_profile(&mut self, window: WindowId, by: &str) {
        if self.reads_gift(window, by) {
            self.end_gift(GiftFor::Window(window));
        }
        let given = self.views.get(&window).and_then(View::given);
        if given.is_some_and(|gift| gift.by == by) {
            self.put_in_force(window, None);
        }
    }

    /// `by` takes back what it gave for the files opened, read or not. Nothing where the last one is
    /// another's.
    pub(crate) fn take_back_on_open(&mut self, by: &str) {
        let read = self.gifts.get(&GiftFor::Opened);
        if read.is_some_and(|job| job.by == by) {
            self.end_gift(GiftFor::Opened);
        }
        if (self.standing.take_if(|standing| standing.gift.by == by)).is_some() {
            tracing::info!(extension = by, "no profile for the files opened any more");
        }
    }

    /// The profile a document that comes into `window` by `way` is seen through: the one given for
    /// the document it takes the place of; where the person opens a file, whose picture is `picture`,
    /// the one that stands for the files opened, if it is for this one. A gift still being read for
    /// the window goes with it, or ends there.
    pub(super) fn gift_for(
        &mut self,
        window: WindowId,
        way: &Way,
        picture: &PictureProfile,
    ) -> Option<Gift> {
        if matches!(way, Way::Opening) {
            self.end_gift(GiftFor::Window(window));
            let standing = self.standing.as_ref()?;
            return is_for(standing.files, picture).then(|| standing.gift.clone());
        }
        self.views.get(&window)?.given.clone()
    }

    /// Whether a file seen through `gift`, with `picture`, would be so again as it is opened anew.
    pub(crate) fn given_on_open(&self, gift: &Gift, picture: &PictureProfile) -> bool {
        (self.standing.as_ref())
            .is_some_and(|standing| standing.gift == *gift && is_for(standing.files, picture))
    }

    /// The status line's part on the simulation profile of `window`: one an extension gave, and in
    /// place of which, or the built-in one, and why where the file's is left out.
    pub fn simulation_status(&self, window: WindowId) -> Option<SimulationStatus> {
        let id = self.views.get(&window)?.document?;
        let open = self.documents.get(&id)?;
        status_of(&open.picture, open.own_pdf())
    }

    /// The strip over the page of `window`: its document is seen through a profile that is not the
    /// file's, and its colors may no longer match by it. On the tab Differences it is that of its second
    /// file. None once the person closed it; nor where two files blink, for it would come and go with
    /// them.
    pub fn profile_strip(&self, window: WindowId) -> Option<ProfileStrip> {
        let view = self.views.get(&self.compared_file(window))?;
        if view.strip_closed || self.blinking(window).is_some() {
            return None;
        }
        Some(ProfileStrip {
            text: self.documents.get(&view.document?)?.foreign.clone()?,
            returns: self.has_foreign_profile(window),
        })
    }

    /// Closes that strip of `window` until another profile is in force there, or a file is opened.
    pub fn close_profile_strip(&mut self, window: WindowId) {
        let file = self.compared_file(window);
        if let Some(view) = self.views.get_mut(&file) {
            view.strip_closed = true;
        }
    }

    /// Whether [`SIMULATION_OWN`] has a profile to take back in `window`: one is in force for its
    /// document, and none is being read, which would come after it and undo it.
    pub(super) fn has_foreign_profile(&self, window: WindowId) -> bool {
        let file = self.compared_file(window);
        let reads = |of| self.gifts.contains_key(&GiftFor::Window(of));
        let picture = || self.picture_profile(self.views.get(&file)?.document?);
        !reads(window) && !reads(file) && matches!(picture(), Some(PictureProfile::Given { .. }))
    }

    /// The person takes back the profile given for the document of `window`, whoever gave it; the one
    /// given for the files opened stands.
    fn see_as_own(&mut self, window: WindowId) {
        if self.has_foreign_profile(window) {
            self.put_in_force(self.compared_file(window), None);
        }
    }

    /// Whether a gift of `by` is being read for `window`.
    pub(crate) fn reads_gift(&self, window: WindowId, by: &str) -> bool {
        let read = self.gifts.get(&GiftFor::Window(window));
        read.is_some_and(|job| job.by == by)
    }

    /// Whether `id` has a profile in a window, one that stands for the files opened, or one being
    /// read.
    pub(super) fn gives_profile(&self, id: &str) -> bool {
        (self.gifts.values()).any(|job| job.by == id)
            || (self.standing.as_ref()).is_some_and(|standing| standing.gift.by == id)
            || (self.views.values()).any(|view| view.given().is_some_and(|gift| gift.by == id))
    }

    /// Ends the reading of a gift for `of`, with no news.
    pub(super) fn end_gift(&mut self, of: GiftFor) {
        if let Some(job) = self.gifts.remove(&of)
            && let Reading::Runs(handle, log) = job.reading
        {
            handle.stop();
            self.gift_read(of, &handle, &log, "stopped");
        }
    }

    fn gift_read(&mut self, of: GiftFor, handle: &JobHandle, log: &JobLog, outcome: &'static str) {
        let (call, now) = (CallLog::ran(handle, outcome), std::time::Instant::now());
        let ended = (outcome, None);
        self.job_ended(of.window(), "profile", log, ended, call.as_ref(), now);
    }

    /// Whether an opening of `window` that ended with `result` waits with it: a profile for the files
    /// opened may come that is for this one, and laid on later it would have the page drawn twice.
    /// Such a profile is being read, and that one or the one in force meanwhile, which stays where that
    /// one is refused, is for this file; or an extension that may give one has not heard that it is on.
    /// An error waits for nothing, nor does a document made anew, which keeps its window's profile.
    pub(super) fn waits_at_door(&self, window: WindowId, result: &JobResult) -> bool {
        let opened = (result.as_ref().ok()).and_then(|value| value.downcast_ref::<Opened>());
        let Some(opened) = opened else {
            return false;
        };
        let is_read = || {
            let read = self.gifts.get(&GiftFor::Opened);
            read.is_some_and(|job| {
                let meanwhile = self.standing.as_ref().map(|standing| standing.files);
                (meanwhile.into_iter().chain([job.files]))
                    .any(|files| is_for(files, &opened.picture))
            })
        };
        !self.makes_anew(window) && (is_read() || self.on_to_be_told())
    }

    /// Whether one of the openings that wait has nothing to wait for any more: nothing else is sure
    /// to bring the next poll. While a profile is read its job does.
    pub(super) fn door_opens(&self) -> bool {
        (self.at_door.iter()).any(|(job, result)| !self.waits_at_door(job.window, result))
    }

    /// Shows the documents opened that have nothing to wait for any more; those of an opening
    /// stopped or replaced since go. Whether anything shown changed.
    fn poll_door(&mut self) -> bool {
        let mut changed = false;
        for (job, result) in std::mem::take(&mut self.at_door) {
            let (window, generation) = (job.window, job.generation);
            if !self.awaits(window, generation) {
                self.drop_result(result);
            } else if self.waits_at_door(window, &result) {
                self.at_door.push((job, result));
            } else {
                if !self.touched.contains(&window) {
                    self.touched.push(window);
                }
                changed |= self.apply_opening(window, generation, result);
            }
        }
        changed
    }

    /// Starts the reading of the gifts due and takes those read, then the openings that waited for
    /// one; whether anything shown changed.
    pub(super) fn poll_gifts(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        let windows = self.windows.iter().copied().map(GiftFor::Window);
        let every: Vec<_> = windows.chain([GiftFor::Opened]).collect();
        for of in every {
            let Some(job) = self.gifts.get(&of) else {
                continue;
            };
            match &job.reading {
                Reading::Due(bytes) => {
                    let (name, bytes) = (job.name.clone(), Arc::clone(bytes));
                    let read = Job::new(move |_| {
                        let read: Read = ifpdf_view_drawing::given(&name, bytes);
                        Ok(Box::new(read))
                    });
                    let handle = match of {
                        GiftFor::Window(_) => jobs.spawn_apart(read),
                        // The openings wait for it: behind no other work.
                        GiftFor::Opened => jobs.spawn_alone(read),
                    };
                    let log = self.job_spawned(of.window(), "profile", Vec::new());
                    if let Some(job) = self.gifts.get_mut(&of) {
                        job.reading = Reading::Runs(handle, log);
                    }
                    self.stages.spawned = true;
                }
                Reading::Runs(handle, _) => {
                    let Some(result) = handle.try_result() else {
                        continue;
                    };
                    let Some(GiftJob {
                        by,
                        name,
                        files,
                        reading,
                    }) = self.gifts.remove(&of)
                    else {
                        continue;
                    };
                    // The giver's `reading` is over, whatever came of it.
                    changed = true;
                    if let Reading::Runs(handle, log) = &reading {
                        let outcome = if result.is_ok() { "finished" } else { "failed" };
                        self.gift_read(of, handle, log, outcome);
                    }
                    let read = match result.map(|value| value.downcast::<Read>()) {
                        Ok(Ok(read)) => *read,
                        // Nobody but the end of the gift stops it.
                        Err(JobError::Stopped) => continue,
                        Err(error) => {
                            tracing::warn!(reason = %error.to_error(), "a given profile is not read");
                            Err(ProfileRefused::Damaged)
                        }
                        Ok(Err(_)) => Err(ProfileRefused::Damaged),
                    };
                    match (read, of) {
                        (Ok(profile), GiftFor::Window(window)) => {
                            self.put_in_force(window, Some(Gift { by, profile }));
                        }
                        (Ok(profile), GiftFor::Opened) => {
                            tracing::info!(
                                extension = by,
                                ?files,
                                "a profile for the files opened"
                            );
                            let gift = Gift { by, profile };
                            self.standing = Some(Standing { gift, files });
                        }
                        (Err(reason), of) => self.refuse_gift(of, by, name, &reason),
                    }
                }
            }
        }
        changed | self.poll_door()
    }

    /// Tells the giver alone why its profile is not taken; the one before it stays.
    fn refuse_gift(&self, of: GiftFor, by: &str, name: String, reason: &ProfileRefused) {
        let reason = wire_reason(reason);
        tracing::info!(of = ?of, extension = by, ?reason, "a given profile is refused");
        let news = match of {
            GiftFor::Window(window) => wire::Request::SimulationRefused {
                window: window.0,
                name,
                reason,
            },
            GiftFor::Opened => wire::Request::SimulationOnOpenRefused { name, reason },
        };
        self.tell_guest(by, news);
    }

    /// The document of `window` is seen through `gift`, or by the file's own profile again;
    /// nothing where it is already. What the profile does not change stays: the place, the search,
    /// what is held.
    fn put_in_force(&mut self, window: WindowId, gift: Option<Gift>) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let (Some(id), true) = (view.document, view.given != gift) else {
            return;
        };
        let Some(open) = self.documents.get_mut(&id) else {
            return;
        };
        let by = gift.as_ref().or(view.given.as_ref()).map(|gift| gift.by);
        open.see_through(gift.as_ref());
        let output = output_key(&open.document);
        log_in_force(window, by, &open.document);
        if view.output == output {
            self.with_view(window, |view| view.gets(gift));
        } else {
            self.draw_anew(window, |view| {
                view.gets(gift);
                view.output = output;
                // Kept by the inks' names alone.
                view.swatches.clear();
                view.shades.clear();
            });
            self.let_pictures_go(id);
            self.ask_information(id);
        }
        // They name the profile, the same bytes by another name too, whatever is known of the file.
        self.warn_of_colors(id);
        self.hear_profiles(true);
        self.tell_guests(window, |window| wire::Request::Simulation { window });
    }

    /// Lets go of what was drawn of the document `id` under another profile and has no key that says
    /// so: its pages in small, those in flight stopped, and the finders' store, for its memory.
    fn let_pictures_go(&mut self, id: DocumentId) {
        self.stop_thumbnails(|document, _| document == id);
        let Some(open) = self.documents.get_mut(&id) else {
            return;
        };
        let small = std::mem::take(&mut open.small);
        let codes = open.codes.take_store();
        self.let_store_go(codes);
        self.drop_and_reclaim(small, true);
    }
}

struct Own;

impl Command for Own {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(SIMULATION_OWN).mcp()
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            cx.session().see_as_own(window);
        }
        Ok(NoOutput {})
    }
}

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Own)
}

/// The log's line of the profile the document of `window` is seen through from now on, given or
/// taken back by `by`.
pub(super) fn log_in_force(window: WindowId, by: Option<&str>, document: &Document) {
    tracing::info!(
        window = window.0,
        extension = by,
        in_force = %hex(&picture_sha256(document)),
        file = %hex(&file_sha256(document)),
        "the simulation profile"
    );
}

/// The reason as the extension's.
fn wire_reason(reason: &ProfileRefused) -> wire::ProfileRefused {
    match reason {
        ProfileRefused::TooLarge => wire::ProfileRefused::TooLarge,
        ProfileRefused::NotIcc => wire::ProfileRefused::NotIcc,
        ProfileRefused::TooManyInks(inks) => wire::ProfileRefused::TooManyInks(*inks),
        ProfileRefused::NotCmyk(space) => wire::ProfileRefused::NotCmyk(space.clone()),
        ProfileRefused::NotPrint(class) => wire::ProfileRefused::NotPrint(class.clone()),
        ProfileRefused::NoConversion => wire::ProfileRefused::NoConversion,
        ProfileRefused::UnknownInks(inks) => wire::ProfileRefused::UnknownInks(*inks),
        // Not whole, and what a later version of the crate may add.
        _ => wire::ProfileRefused::Damaged,
    }
}

/// A digest in 64 lower-case digits.
pub(crate) fn hex(digest: &[u8; 32]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
