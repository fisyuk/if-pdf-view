//! The area of the page a window shows: the crop box, or with "Show
//! Whole Media Box" (`view.media`) the whole media box, of the same open document.
//! The wish is the
//! window's, never stored. A turn of the switch acts at once ([`Session::turn_area`]); as soon as
//! the first of another file's reading is over; in a document of more pages than [`AT_ONCE`] once
//! its boxes are read, by a job ([`Session::turn_long`]). It keeps what the person has there and what is
//! known of the file.

use std::sync::Arc;

use ifpdf_view_document::{Document, GivenProfile, Tilt};

use super::file_shares::Weighs;
use super::meter::MeterMark;
use super::thumbnails::AT_ONCE;
use super::{
    DocumentId, Kind, Next, Open, Session, View, WindowId, draw_error, guarded, raise_picture,
    refuse_page, trial,
};
use crate::extension::PagePoint;
use crate::history::Spot;
use crate::view::apply;

/// What an opening's end needs of its window: how much a kept store may hold beside files of a usual
/// length, whether the window wishes the whole media box, by what its file is weighed, and the
/// profile given for its document, which the first picture of that document made anew or read again
/// is drawn by.
#[derive(Clone)]
pub(crate) struct Shows {
    pub limit: u64,
    pub whole: bool,
    pub given: Option<Arc<GivenProfile>>,
    pub weighs: Weighs,
}

/// `document` by the area wished, `whole` the media box; as it is where that would read the boxes of
/// more pages than [`AT_ONCE`] here, on the interface's thread.
pub(super) fn wished(document: &Document, whole: bool) -> Document {
    let at_once = document.page_count() <= AT_ONCE || document.cropped_known().is_some();
    document.by_media(if at_once {
        whole
    } else {
        document.shows_media()
    })
}

/// `view.media`'s act: the whole media box wished in the window as `shown` says, or the other way
/// where it is left out.
pub(crate) fn show_media(session: &mut Session, window: WindowId, shown: Option<bool>) {
    session.with_view(window, |view| {
        view.whole_media = shown.unwrap_or(!view.whole_media);
    });
    session.turn_area(window);
}

impl View {
    /// The window wishes the page's whole media box.
    pub fn whole_media(&self) -> bool {
        self.whole_media
    }

    /// The crop box's top left corner in the points of the page as it is shown; 0, 0 while the crop
    /// box is the area shown upright, and with no page read.
    pub(crate) fn corner(&self) -> [f64; 2] {
        let boxes = self.page_boxes().and_then(|boxes| boxes.as_ref().ok());
        let corner = boxes.map_or([0.0, 0.0], |boxes| boxes.corner());
        match self.upright.filter(|_| self.tilt != Tilt::NONE) {
            Some(size) => apply(self.tilt.affine(size), corner),
            None => corner,
        }
    }

    /// A page point as it is kept and told: from the crop box's top left, so that it is the same
    /// place whichever area is shown. Of a page shown at an angle it
    /// is turned with it, about that corner.
    pub(crate) fn told(&self, at: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.corner();
        [at[0] - x, at[1] - y]
    }

    /// The page point of one told ([`View::told`]) of the page shown.
    pub(crate) fn untold(&self, at: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.corner();
        [at[0] + x, at[1] + y]
    }

    /// The area's point where the middle of `spot`, a place of the page shown, lies now.
    pub(crate) fn spot_at(&self, spot: &Spot) -> Option<[f64; 2]> {
        let mut center = spot.center?;
        if spot.tilt != self.tilt {
            center = self.tilt.turn(spot.tilt.back().turn(center));
        }
        self.area_point(self.untold(center))
    }

    /// This view of the document `old` shows by its other area, with what the person has there. What
    /// is kept in the page's points moves by the crop box's corner.
    pub(super) fn of_other_area(self, old: &View) -> View {
        let ([x, y], [was_x, was_y]) = (self.corner(), old.corner());
        let by = [x - was_x, y - was_y];
        let mut view = self.made_anew(old);
        view.kept = view.kept.of_other_area(by);
        // The frame in the points of this area, for what the meter holds to have its home; the
        // session asks for the treatment itself anew.
        if let Some(treatment) = &mut view.treatment
            && let Some(repeat) = &mut std::sync::Arc::make_mut(treatment).repeat
        {
            let [left, top, right, bottom] = repeat.frame;
            repeat.frame = [left + by[0], top + by[1], right + by[0], bottom + by[1]];
            repeat.cut = None;
        }
        view
    }

    /// Whether `point` lies in the area of the page shown, its copies left out.
    fn in_area(&self, point: PagePoint) -> bool {
        let frame = self.page_device().zip(self.upright);
        frame.is_some_and(|(device, [width, height])| {
            let area = [0.0, 0.0, width, height];
            crate::tape::inside(device, area, [point.x, point.y])
        })
    }

    /// Whether the whole of `mark` lies in the area of the page shown.
    fn holds(&self, mark: &MeterMark) -> bool {
        match mark {
            MeterMark::Points(points) => points.iter().all(|point| self.in_area(*point)),
            MeterMark::Area(rect) => {
                let corner = |x, y| {
                    let page = rect.page;
                    self.in_area(PagePoint { page, x, y })
                };
                corner(rect.left, rect.top) && corner(rect.right, rect.bottom)
            }
        }
    }
}

impl Session {
    /// What an opening needs of `window`, the other files counted `beside` its own.
    pub(super) fn shows(&self, window: WindowId, beside: bool) -> Shows {
        let view = self.views.get(&window);
        Shows {
            limit: self.kept_limit,
            whole: view.is_some_and(|view| view.whole_media),
            given: (view.and_then(View::given)).map(|gift| Arc::clone(&gift.profile)),
            weighs: Weighs {
                shares: self.file_shares.clone(),
                memory: self.machine_memory,
                own: self.own_hold(window),
                beside,
            },
        }
    }

    /// The hold of the document `window` shows on its file's share, where no other window shows it.
    fn own_hold(&self, window: WindowId) -> Option<u64> {
        let id = self.views.get(&window)?.document?;
        let elsewhere =
            (self.views.iter()).any(|(other, view)| *other != window && view.document == Some(id));
        let open = self.documents.get(&id).filter(|_| !elsewhere)?;
        Some(open.hold.number())
    }

    /// Shows the document of `window` by the area the window wishes, where that is another one
    /// ([`Document::by_media`]). A document on its way into the window is shown so as it comes. While
    /// the one shown stands still for the first of a reading, no other picture of it could be drawn, so
    /// it keeps the one it has and is turned once it lives again, if it is still there. A long one
    /// whose boxes are not read yet is turned by [`Session::turn_long`].
    pub(super) fn turn_area(&mut self, window: WindowId) {
        let view = self.views.get(&window).filter(|view| !view.stands_still());
        let turned = view.and_then(|view| {
            let id = view.document?;
            let shown = &self.documents.get(&id)?.document;
            let document = wished(shown, view.whole_media);
            (document.shows_media() != shown.shows_media()).then_some((id, document))
        });
        if let Some((id, document)) = turned {
            self.telling_links(|session| session.show_area(window, id, document));
        }
    }

    /// Turns the windows that wish the whole media box and show a document whose boxes have been read
    /// since, whole or not; whether there is one.
    pub(super) fn turn_long(&mut self) -> bool {
        let waits = |view: &View| {
            let open = view.document.and_then(|id| self.documents.get(&id));
            view.whole_media
                && !view.stands_still()
                && open.is_some_and(|open| {
                    !open.document.shows_media() && open.document.cropped_known() == Some(true)
                })
        };
        let windows: Vec<WindowId> = (self.views.iter())
            .filter(|(_, view)| waits(view))
            .map(|(window, _)| *window)
            .collect();
        for window in &windows {
            self.turn_area(*window);
        }
        !windows.is_empty()
    }

    /// Shows `document`, the one of number `old` by its other area. Nothing is opened, read or
    /// gathered again: the open document goes on, its store with it, under another number, so that
    /// whatever was found on its pages or is on its way for the number it had goes by itself, as it
    /// does with a document that leaves the window.
    fn show_area(&mut self, window: WindowId, old: DocumentId, document: Document) {
        // The document may be at work: drawn, read, searched.
        self.stop_search(window);
        self.stop_searches();
        self.clear_frame(window);
        // What comes into the window goes on coming: another file, or another version of this one.
        self.stop_kinds(window, |kind| {
            !matches!(kind, Kind::Opening | Kind::Making | Kind::Reload)
        });
        let asked = self.asked_before(window);
        self.release_map(window);
        self.near.remove(&window);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        // The picture in flight is of the area gone: its page, ppi and region may be this one's.
        raise_picture(view);
        trial::drop_trial(view);
        view.in_flight = None;
        view.composing = None;
        let (page, name) = (view.page, view.name.clone().unwrap_or_default());
        let (given, strip_closed) = (view.given.clone(), view.strip_closed);
        let Some(open) = self.documents.remove(&old) else {
            return;
        };
        self.next_document += 1;
        let id = DocumentId(self.next_document);
        let next = Next {
            id,
            name,
            pages: document.page_count(),
            means: document.format().is_some(),
            lines: document.made().is_some_and(|made| made.lines),
            anchors: Arc::default(),
            boxes: Some(
                guarded(|| self.render.boxes(&document, page)).map_err(|error| draw_error(&error)),
            ),
            given,
            strip_closed,
            output: ifpdf_view_drawing::output_key(&document),
            media: document.shows_media(),
            waits: None,
        };
        let size = guarded(|| self.render.size(&document, page));
        let handle = open.handle.clone();
        let (open, found) = open.by_area(old, document);
        self.documents.insert(id, open);
        self.renumber(old, id);
        self.host_queue.push((window, id, handle));
        let mut old_view = None;
        if let Some(next) = self.next_view(window, next)
            && let Some(view) = self.views.get_mut(&window)
        {
            // Its sides and its angle first: the corner that what is kept moves by is turned too.
            let mut next = View {
                tilt: view.tilt,
                ..next
            };
            if let (Ok(size), Some(open)) = (&size, self.documents.get(&id)) {
                next.take_page(&open.document, *size);
            }
            let next = View {
                coming: view.coming,
                ..next.of_other_area(view)
            };
            let old = std::mem::replace(view, next);
            let place = old.spot();
            old_view = Some(old);
            match size {
                Ok(_) => {
                    self.stay(window, place, None);
                    self.drop_outside(window);
                }
                Err(error) => refuse_page(view, &error),
            }
        }
        self.drop_unused_with(old_view, Vec::new());
        self.drop_and_reclaim(found, true);
        self.ask_information(id);
        self.refresh_inks(window);
        // The information is there already: the first picture is drawn by it, and the engine's
        // answers kept of this area are heard.
        self.hear_profiles(true);
        self.relayer(window);
        // The file is the same and its log too: the line of a document that comes is left to it.
        if !self.views.get(&window).is_some_and(View::comes) {
            self.document_line(window, None);
        }
        self.differences_go_over(window, true);
        self.asks_anew(window, Some(asked));
        self.tell_guests(window, |window| ifpdf_view_extension::Request::Opened {
            window,
            again: true,
        });
        // What a guest holds in the page's space holds still; the stage is another one.
        self.tell_guests(window, |window| ifpdf_view_extension::Request::Frame {
            window,
        });
        self.reloaded_linked(window);
    }

    /// What is known of the file of the document `old`, and what is on its way of it, is that of
    /// `new`, the same document by its other area.
    fn renumber(&mut self, old: DocumentId, new: DocumentId) {
        if let Some(known) = self.info.remove(&old) {
            self.info.insert(new, known);
        }
        if let Some(job) = self.info_job.as_mut().filter(|job| job.document == old) {
            job.document = new;
        }
        if let Some(job) = self.walk_job.as_mut().filter(|job| job.document == old) {
            job.document = new;
        }
        let queued = self.info_queue.iter_mut().chain(&mut self.walk_queue);
        for id in queued.filter(|id| **id == old) {
            *id = new;
        }
    }

    /// What the meter holds outside the area `window` shows now goes, as `meter.point` and
    /// `meter.area` would refuse it; so does the mark kept from before the repeat, whole, where any
    /// of it lies outside the page shown, or it would come back as the repeat ends.
    pub(super) fn drop_outside(&mut self, window: WindowId) {
        self.with_view(window, |view| {
            let kept = view.marked.take();
            view.marked = kept.filter(|[before, _]| view.holds(before));
            let frame = crate::tape::frame(view);
            let read = view.meter_read;
            let mark = match view.meter.mark.take() {
                Some(MeterMark::Points(points)) => {
                    let inside = |point: &PagePoint| {
                        frame.is_some_and(|(device, stage)| {
                            crate::tape::inside(device, stage, [point.x, point.y])
                        })
                    };
                    view.meter_read = points.iter().take(read).filter(|at| inside(at)).count();
                    let points: Vec<_> = points.into_iter().filter(inside).collect();
                    (!points.is_empty()).then_some(MeterMark::Points(points))
                }
                Some(MeterMark::Area(rect)) => (view.meets_stage(rect))
                    .then_some(MeterMark::Area(rect))
                    .filter(|_| view.cut_to_copy(rect).is_some()),
                None => None,
            };
            view.meter.mark = mark;
        });
    }
}

impl Open {
    /// This document, of number `old`, shown as `document`, itself by its other area: with what is
    /// known of the file, and nothing found on its pages, which is given beside it, to be let go.
    fn by_area(mut self, old: DocumentId, document: Document) -> (Open, impl Send + 'static) {
        if let Some(walking) = &mut self.walking {
            walking.document = document.clone();
        }
        self.anew_of.push(old);
        let found = (
            std::mem::take(&mut self.marks),
            std::mem::take(&mut self.codes),
            std::mem::take(&mut self.dies),
            std::mem::take(&mut self.layouts),
            std::mem::take(&mut self.sides),
            std::mem::take(&mut self.small),
        );
        // The rooms of the calls at rest are those of this area too, as of a document that comes.
        let open = Open {
            document,
            around_grown: 0,
            around_bytes: 0,
            around_capped: false,
            prepare_grown: 0,
            prepare_bytes: 0,
            prepare_capped: false,
            map_grown: 0,
            map_grown_most: 0,
            map_bytes: 0,
            map_capped: false,
            held: std::collections::HashMap::new(),
            came: std::time::Instant::now(),
            ..self
        };
        (open, found)
    }
}
