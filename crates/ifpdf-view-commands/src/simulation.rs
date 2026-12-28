//! The profile an extension gives for the document of a window, in place of that of the file's output
//! intent: read by a job, put in force, taken back. View keeps it
//! while its document is shown in that window and stores it nowhere.

use std::sync::Arc;

use ifpdf_view_document::{GivenProfile, ProfileRefused};
use ifpdf_view_drawing::{PictureProfile, file_sha256, output_key, prepare, simulation_sha256};
use ifpdf_view_extension as wire;

use super::{
    DocumentId, Job, JobError, JobHandle, Jobs, Open, Opened, Session, View, Way, WindowId,
};
use crate::InfoState;
use crate::extension::Text;
use crate::texts::TextKey;
use crate::timing::{CallLog, JobLog};

/// A profile given for the document of a window, and the extension that gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Gift {
    pub by: &'static str,
    pub profile: Arc<GivenProfile>,
}

/// A gift being read, the window's one.
pub(super) struct GiftJob {
    by: &'static str,
    name: String,
    reading: Reading,
}

enum Reading {
    /// Its job starts at the next poll.
    Due(Arc<[u8]>),
    Runs(JobHandle, JobLog),
}

/// What its job gives.
type Read = Result<Arc<GivenProfile>, ProfileRefused>;

impl View {
    /// The profile given for the window's document, in force or the same as the file's.
    pub(crate) fn given(&self) -> Option<&Gift> {
        self.given.as_ref()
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
}

impl Session {
    /// `by` gives the profile of `bytes`, called `name`, for the document of `window`: it takes the
    /// place of one still being read, and is in force once it is read. The picture stays meanwhile.
    pub(crate) fn give_profile(
        &mut self,
        window: WindowId,
        by: &'static str,
        name: String,
        bytes: Arc<[u8]>,
    ) {
        self.end_gift(window);
        let reading = Reading::Due(bytes);
        self.gifts.insert(window, GiftJob { by, name, reading });
    }

    /// `by` takes back what it gave for `window`, read or not: the file's own profile is in force
    /// again. Nothing where the last gift there is another's.
    pub(crate) fn take_back_profile(&mut self, window: WindowId, by: &str) {
        if self.gifts.get(&window).is_some_and(|job| job.by == by) {
            self.end_gift(window);
        }
        let given = self.views.get(&window).and_then(View::given);
        if given.is_some_and(|gift| gift.by == by) {
            self.put_in_force(window, None);
        }
    }

    /// The profile a document that comes into `window` by `way` is seen through: the one given for
    /// the document it takes the place of, but where the person opens a file. A gift still being
    /// read goes with it, or ends there.
    pub(super) fn gift_for(&mut self, window: WindowId, way: &Way) -> Option<Gift> {
        if matches!(way, Way::Opening) {
            self.end_gift(window);
            return None;
        }
        self.views.get(&window)?.given.clone()
    }

    /// The status line's part, in yellow: the picture of `window` is shown through a profile an
    /// extension gave, and in place of which.
    pub fn simulation_status(&self, window: WindowId) -> Option<Text> {
        let id = self.views.get(&window)?.document?;
        let Some(PictureProfile::Given { name, file }) = self.picture_profile(id) else {
            return None;
        };
        let id = match **file {
            PictureProfile::Own { .. } => "status-simulation",
            _ => "status-simulation-built-in",
        };
        let name = crate::remarks::named(name).unwrap_or_default();
        Some(Text::Message {
            key: TextKey::message(id),
            args: vec![("profile", name)],
        })
    }

    /// Whether a gift of `by` is being read for `window`.
    pub(crate) fn reads_gift(&self, window: WindowId, by: &str) -> bool {
        self.gifts.get(&window).is_some_and(|job| job.by == by)
    }

    /// Whether `id` has a profile in a window, or one being read.
    pub(super) fn gives_profile(&self, id: &str) -> bool {
        (self.gifts.values()).any(|job| job.by == id)
            || (self.views.values()).any(|view| view.given().is_some_and(|gift| gift.by == id))
    }

    /// Ends the reading of a gift for `window`, with no news.
    pub(super) fn end_gift(&mut self, window: WindowId) {
        if let Some(job) = self.gifts.remove(&window)
            && let Reading::Runs(handle, log) = job.reading
        {
            handle.stop();
            self.gift_read(window, &handle, &log, "stopped");
        }
    }

    fn gift_read(
        &mut self,
        window: WindowId,
        handle: &JobHandle,
        log: &JobLog,
        outcome: &'static str,
    ) {
        let (call, now) = (CallLog::ran(handle, outcome), std::time::Instant::now());
        let ended = (outcome, None);
        self.job_ended(Some(window), "profile", log, ended, call.as_ref(), now);
    }

    /// Starts the reading of the gifts due and takes those read; whether anything shown changed.
    pub(super) fn poll_gifts(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        for window in self.windows.clone() {
            let Some(job) = self.gifts.get_mut(&window) else {
                continue;
            };
            match &job.reading {
                Reading::Due(bytes) => {
                    let (name, bytes) = (job.name.clone(), Arc::clone(bytes));
                    let handle = jobs.spawn_apart(Job::new(move |_| {
                        let read: Read = ifpdf_view_drawing::given(&name, bytes);
                        Ok(Box::new(read))
                    }));
                    let log = self.job_spawned(Some(window), "profile", Vec::new());
                    if let Some(job) = self.gifts.get_mut(&window) {
                        job.reading = Reading::Runs(handle, log);
                    }
                    self.stages.spawned = true;
                }
                Reading::Runs(handle, _) => {
                    let Some(result) = handle.try_result() else {
                        continue;
                    };
                    let Some(GiftJob { by, name, reading }) = self.gifts.remove(&window) else {
                        continue;
                    };
                    // The giver's `reading` is over, whatever came of it.
                    changed = true;
                    if let Reading::Runs(handle, log) = &reading {
                        let outcome = if result.is_ok() { "finished" } else { "failed" };
                        self.gift_read(window, handle, log, outcome);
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
                    match read {
                        Ok(profile) => {
                            self.put_in_force(window, Some(Gift { by, profile }));
                        }
                        Err(reason) => self.refuse_gift(window, by, &name, &reason),
                    }
                }
            }
        }
        changed
    }

    /// Tells the giver alone why its profile is not taken; the one before it stays.
    fn refuse_gift(&self, window: WindowId, by: &str, name: &str, reason: &ProfileRefused) {
        let why = wire_reason(reason);
        tracing::info!(window = window.0, extension = by, reason = ?why, "a given profile is refused");
        let news = wire::Request::SimulationRefused {
            window: window.0,
            name: name.to_string(),
            reason: why,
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
        tracing::info!(
            window = window.0,
            extension = by,
            in_force = %hex(&simulation_sha256(&open.document)),
            file = %hex(&file_sha256(&open.document)),
            "the simulation profile"
        );
        // The warnings name the profile, the same bytes by another name too.
        if let Some(InfoState::Ready(info)) = self.info.get(&id) {
            open.warn_of_colors(info);
        }
        if view.output == output {
            self.with_view(window, |view| view.given = gift);
        } else {
            self.draw_anew(window, |view| {
                view.given = gift;
                view.output = output;
                // Kept by the inks' names alone.
                view.swatches.clear();
                view.shades.clear();
            });
            self.let_pictures_go(id);
            self.ask_information(id);
        }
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

/// The reason as the extension's.
fn wire_reason(reason: &ProfileRefused) -> wire::ProfileRefused {
    match reason {
        ProfileRefused::TooLarge => wire::ProfileRefused::TooLarge,
        ProfileRefused::NotIcc => wire::ProfileRefused::NotIcc,
        ProfileRefused::TooManyInks(inks) => wire::ProfileRefused::TooManyInks(*inks),
        ProfileRefused::NotCmyk(space) => wire::ProfileRefused::NotCmyk(space.clone()),
        ProfileRefused::NotPrint(class) => wire::ProfileRefused::NotPrint(class.clone()),
        ProfileRefused::NoConversion => wire::ProfileRefused::NoConversion,
        // Not whole, and what a later version of the crate may add.
        _ => wire::ProfileRefused::Damaged,
    }
}

/// A digest in 64 lower-case digits.
pub(crate) fn hex(digest: &[u8; 32]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
