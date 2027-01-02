//! What the Inkspector's held points have in the file, where an embedded profile converts a CMYK
//! object: a job of its own after the point's
//! reading reads the same pixel with the profiles ignored and, where that differs, with
//! transparency off too, so that every number told is one some object of the file has.

use std::collections::BTreeSet;
use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_drawing::{DrawError, Drawn, ObjectProfiles, Region, Tile, fetch};
use ifpdf_view_meter::{By, Outcome};
use ifpdf_view_qc::{Ink, Reading, read};

use super::meter::{MeterMark, meter_inks};
use super::schedule::{census_spots, plates_request};
use super::{Kind, Running, Session, WindowId};
use crate::jobs::{Job, JobError, JobResult, Jobs};
use crate::view::View;

/// A held point's reading beside the one with the embedded profiles ignored.
#[derive(Clone, Debug, PartialEq)]
pub enum Original {
    /// The same, or not comparable.
    Same,
    /// The reading with the profiles ignored, no transparency in it.
    Told(Reading),
    /// Another, but transparency mixes it.
    Mixed,
}

/// Whether two sets of tiles have the same sample of every plate at the pixel `region` of the page
/// raster; a plate not there is empty.
fn alike(
    (page, ppi): (usize, u32),
    tiles: [&[Arc<Tile>]; 2],
    region: Region,
    cancel: &Cancel,
) -> Result<bool, JobError> {
    let plates = tiles.iter().flat_map(|tiles| tiles.iter());
    let names: BTreeSet<&str> = plates
        .flat_map(|tile| tile.plates.iter().map(|plate| plate.name.as_str()))
        .collect();
    let inks: Vec<Ink> = (names.iter())
        .map(|name| Ink {
            name: (*name).to_string(),
            counted: true,
        })
        .collect();
    let read = |tiles: &[Arc<Tile>]| {
        read(page, ppi, tiles, region, &inks, cancel).map_err(|_| JobError::Stopped)
    };
    let (one, other) = (read(tiles[0])?, read(tiles[1])?);
    Ok((names.iter()).all(|name| {
        let sum = |reading: &Reading| reading.sums.get(*name).copied().unwrap_or(0);
        sum(&one) == sum(&other)
    }))
}

/// The samples of the process inks of a point's reading.
fn process(reading: &Reading) -> [u8; 4] {
    ["Cyan", "Magenta", "Yellow", "Black"].map(|ink| {
        let sample = reading.sums.get(ink).copied().unwrap_or(0);
        u8::try_from(sample).unwrap_or(u8::MAX)
    })
}

impl Session {
    /// Starts the comparison of the first held point read and not compared, in a window that honors
    /// the profiles, on a page known to have one: after every reading that is due, which a newer
    /// one stops.
    pub(super) fn schedule_original(&mut self, window: WindowId, jobs: &Jobs) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let compares = matches!(view.meter.mark, Some(MeterMark::Points(_)))
            && view.meter.originals.len() < view.meter.readings.len()
            && !view.meter_halted
            && !view.asks_nothing();
        let runs = |job: &Running| {
            job.window == window && matches!(job.kind, Kind::Meter | Kind::Original)
        };
        if !compares
            || !self.converted_on(window, view.page)
            || self
                .running
                .iter()
                .any(|job| runs(job) && job.log.stop.is_none())
        {
            return;
        }
        // One read at several places has no pixel of its own.
        while let Some(view) = self.views.get_mut(&window)
            && let Some(None) = view.meter.ks.get(view.meter.originals.len())
        {
            view.meter.originals.push(Original::Same);
        }
        self.start_original(window, jobs);
    }

    fn start_original(&mut self, window: WindowId, jobs: &Jobs) {
        let Some(view) = self.views.get(&window) else {
            return;
        };
        let Some(open) = view.document.and_then(|id| self.documents.get(&id)) else {
            return;
        };
        let next = view.meter.originals.len();
        let (Some(reading), Some(Some(k))) =
            (view.meter.readings.get(next), view.meter.ks.get(next))
        else {
            return;
        };
        let (page, ppi, region, k) = (reading.page, reading.ppi, reading.region, *k);
        let inks = meter_inks(view);
        let document = view.picture_document(&open.document).clone();
        let kept = open.kept.clone();
        let drawn = view.picture_drawn();
        let spots = census_spots(view.document.and_then(|id| self.info.get(&id)), page);
        let (render, cache) = (Arc::clone(&self.render), self.cache.clone());
        let generation = view.meter_generation;
        let handle = jobs.spawn(Job::new(move |stop| {
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            // The tiles at the pixel, none where the engine gives another k than asked.
            let tiles = |drawn: Drawn| {
                let ks = (k, k);
                let mut request =
                    plates_request(page, ppi, region, ks, &kept, drawn, cancel.clone());
                request.spots = spots;
                let tiles = fetch(&cache, render.as_ref(), &document, &request);
                let tiles = tiles.map_err(|error| match error {
                    DrawError::Canceled => JobError::Stopped,
                    error => JobError::Failed(super::draw_error(&error)),
                })?;
                Ok(tiles.iter().all(|tile| tile.key.k == k).then_some(tiles))
            };
            let ignored = Drawn {
                profiles: ObjectProfiles::Ignored,
                ..drawn.clone()
            };
            let opaque = Drawn {
                opaque: true,
                ..ignored.clone()
            };
            let original = 'told: {
                let (Some(shown), Some(numbers)) = (tiles(drawn)?, tiles(ignored)?) else {
                    break 'told Original::Same;
                };
                if alike((page, ppi), [&shown, &numbers], region, &cancel)? {
                    break 'told Original::Same;
                }
                let Some(opaque) = tiles(opaque)? else {
                    break 'told Original::Same;
                };
                if !alike((page, ppi), [&numbers, &opaque], region, &cancel)? {
                    break 'told Original::Mixed;
                }
                let read = read(page, ppi, &numbers, region, &inks, &cancel);
                Original::Told(read.map_err(|_| JobError::Stopped)?)
            };
            Ok(Box::new(original))
        }));
        let log = self.job_spawned(Some(window), "original", Vec::new());
        self.running.push(Running {
            window,
            kind: Kind::Original,
            generation,
            trial: 0,
            handle,
            log,
        });
    }

    /// Takes a comparison of the window's current meter generation; one that failed tells nothing,
    /// as the reading itself stands.
    pub(super) fn apply_original(
        &mut self,
        window: WindowId,
        generation: u64,
        result: JobResult,
    ) -> bool {
        let Some(view) = self.views.get_mut(&window) else {
            return false;
        };
        if generation != view.meter_generation
            || view.meter.originals.len() >= view.meter.readings.len()
        {
            return false;
        }
        let original = match result {
            Ok(value) => match value.downcast::<Original>() {
                Ok(original) => *original,
                Err(_) => return false,
            },
            Err(JobError::Stopped) => return false,
            Err(_) => Original::Same,
        };
        view.meter.originals.push(original);
        true
    }

    /// The outcomes of a window's held points in their order, those compared; none while a point is
    /// carried.
    pub(crate) fn originals(&self, window: WindowId) -> Vec<Outcome> {
        let Some(view) = self.views.get(&window) else {
            return Vec::new();
        };
        if view.meter.carried.is_some() {
            return Vec::new();
        }
        let points = view.meter.readings.iter().zip(&view.meter.originals);
        points
            .map(|(reading, original)| match original {
                Original::Same => Outcome::Same,
                Original::Mixed => Outcome::Mixed,
                Original::Told(own) => Outcome::Converted {
                    original: crate::guest::reading_values(own),
                    by: self.converted_by(window, process(own), process(reading)),
                },
            })
            .collect()
    }

    /// Whether the pop-up of the held points has the column Original: one point, converted.
    pub(crate) fn has_original(&self, window: WindowId) -> bool {
        let points = self
            .views
            .get(&window)
            .map_or(0, |view| view.meter.points().len());
        points == 1
            && matches!(
                self.originals(window).as_slice(),
                [Outcome::Converted { .. }]
            )
    }

    /// The profile that sends the numbers `from` of the page shown to `to`: the page's only one; of
    /// several, the one whose conversion gives `to` within 1 of 255 on each ink.
    fn converted_by(&self, window: WindowId, from: [u8; 4], to: [u8; 4]) -> By {
        let page = self.views.get(&window).map_or(0, View::page);
        let here: Vec<_> = (self.converting(window).iter())
            .filter(|of| of.on(page))
            .collect();
        if let [one] = here.as_slice() {
            let name = one.description.clone();
            return if one.by_info {
                By::Object(name)
            } else {
                By::File(name)
            };
        }
        if here.iter().all(|of| !of.by_info) {
            return By::File(None);
        }
        let known = self.object_profiles(window);
        let gives = |sha256: &[u8; 32]| {
            let given = known?.conversion(sha256)?.convert(from)?;
            Some(
                given
                    .iter()
                    .zip(to)
                    .all(|(given, to)| given.abs_diff(to) <= 1),
            )
        };
        let mut names = (here.iter())
            .filter(|of| gives(&of.sha256) == Some(true))
            .map(|of| &of.description);
        match names.next() {
            Some(name) if names.all(|other| other == name) => By::Object(name.clone()),
            _ => By::Unnamed,
        }
    }
}
