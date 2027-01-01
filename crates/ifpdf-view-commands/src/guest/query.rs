//! The answers of a guest's queries,
//! read only, from the session's own passes; and an extension's settings,
//! read from its old keys once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use ifpdf_view_browse::{Beyond, PageIntents, ProfileUnread};
use ifpdf_view_document::{FileInfo, NotUsed};
use ifpdf_view_drawing::{Overlay, PictureProfile, WideColor};
use ifpdf_view_extension as wire;
use ifpdf_view_qc::Of;
use ifpdf_view_qc::snap::PlaceKind;
use serde_json::Value;

use super::{failure, page_point, shows, unit, view_point, wire_text};
use crate::Live;
use crate::arrangement::Arrangement;
use crate::session::curve::StoredCurve;
use crate::session::{Session, WindowId};
use crate::view::DocumentId;

/// What reads an extension's settings from the keys it kept before it became one: its value of
/// [`Arrangement::extension_settings`], `None` where those keys hold nothing of it.
pub type Before = fn(&Arrangement) -> Option<Value>;

#[cfg(test)]
impl super::Hosted {
    /// What a test's request gives, and how many times it asked where an end snaps
    /// ([`wire::Query::Snap`]); the tool in hand is `tool`.
    pub(crate) fn snaps_asked(
        &self,
        session: &Session,
        tool: &str,
        request: wire::Request,
    ) -> (wire::Response, usize) {
        struct Count<'s>(&'static str, &'s Session, &'s str, usize);
        impl wire::Reach for Count<'_> {
            fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, wire::Failure> {
                self.3 += usize::from(matches!(query, wire::Query::Snap { .. }));
                match query {
                    wire::Query::Tool { .. } => Ok(wire::Answer::Tool(Some(self.2.to_string()))),
                    query => look(self.0, self.1, query),
                }
            }
        }
        let mut reach = Count(self.id, session, tool, 0);
        let given = self.call(&mut reach, request).expect("an answer");
        (given, reach.3)
    }
}

/// The answer of a query that changes nothing.
pub(super) fn look(
    id: &str,
    session: &Session,
    query: wire::Query,
) -> Result<wire::Answer, wire::Failure> {
    super::fits::query(&query).map_err(|reason| failure(id, &reason))?;
    let of = |window: u64| WindowId(window);
    Ok(match query {
        wire::Query::Shows { window } => wire::Answer::Shows(shows(session, window)),
        wire::Query::Linked { window } => wire::Answer::Linked(session.wire_link(of(window))),
        wire::Query::Tabs { window } => wire::Answer::Tabs(session.wire_tabs(of(window))),
        wire::Query::Unit => wire::Answer::Unit(unit(session.units())),
        wire::Query::Tool { window } => {
            wire::Answer::Tool(session.tool(of(window)).map(str::to_string))
        }
        wire::Query::Hint { tool, key } => {
            wire::Answer::Text(wire_text(session.deeper_hint(&tool, &key)))
        }
        wire::Query::Settings => wire::Answer::Settings(
            (session.start_arrangement().extension_settings.get(id))
                .cloned()
                .unwrap_or(Value::Null),
        ),
        wire::Query::About { window } => {
            wire::Answer::About(session.asked_about(of(window), id).cloned())
        }
        wire::Query::Save { .. } => {
            return Err(failure(id, "settings are saved only by a command"));
        }
        // The window draws again after a tool's handled event and after a command.
        wire::Query::Redraw { .. } => wire::Answer::Done,
        wire::Query::Inks { window } => wire::Answer::Inks(inks(session, of(window))),
        wire::Query::Reading {
            window,
            at: wire::ReadAt::Point(point),
        } => wire::Answer::Reading(reading(session.meter_at(of(window), view_point(point)))),
        wire::Query::Edge { window, at, along } => {
            wire::Answer::Edge(session.gauge_edge(of(window), at, along))
        }
        wire::Query::Snap { window, at, along } => {
            let place = session.snap_place(of(window), at, along);
            wire::Answer::Snap(place.map(|place| wire::SnapPlace {
                at: place.at,
                kind: match place.kind {
                    PlaceKind::End => wire::SnapKind::End,
                    PlaceKind::Corner => wire::SnapKind::Corner,
                    PlaceKind::Crossing => wire::SnapKind::Crossing,
                    PlaceKind::Line => wire::SnapKind::Line,
                },
            }))
        }
        wire::Query::Letter { window, at } => wire::Answer::Letter(
            (session.gauge_letter(of(window), at)).map(|(run, font, target)| wire::Letter {
                size: run.size,
                x_height: run.x_height,
                cap_height: run.cap_height,
                corners: run.corners,
                font: font.name,
                embedded: font.embedded,
                target,
            }),
        ),
        wire::Query::Checked { window } => wire::Answer::Checked(session.checked(of(window))),
        wire::Query::Press => wire::Answer::Press(press(session)),
        wire::Query::Reading {
            window,
            at:
                wire::ReadAt::Area {
                    page,
                    left,
                    bottom,
                    right,
                    top,
                },
        } => wire::Answer::Reading(reading(session.area_reading(
            of(window),
            crate::PageRect {
                page,
                left,
                bottom,
                right,
                top,
            },
        ))),
        wire::Query::Info { window } => wire::Answer::Info(info(session, of(window))),
        wire::Query::Stage { window } => wire::Answer::Stage(stage(session, of(window))),
        wire::Query::Die { window, ink } => wire::Answer::Die(session.die_of(of(window), &ink)),
        // Asked in a job alone (`guest/finder.rs`).
        wire::Query::Canceled => {
            return Err(failure(id, "only a job asks whether it is canceled"));
        }
        // Asked by a format's own calls alone (`guest/neighbors.rs`).
        wire::Query::FilesBeside | wire::Query::FileOf { .. } | wire::Query::FileNamed { .. } => {
            return Err(failure(
                id,
                "only a format asks of the files beside its own",
            ));
        }
        wire::Query::Meter { window } => wire::Answer::Meter(meter(session, of(window))),
        wire::Query::Boxes { window } => wire::Answer::Boxes(boxes(session, of(window))),
        wire::Query::Name { window } => wire::Answer::Name(
            (session.view(of(window)))
                .filter(|view| view.document.is_some())
                .and_then(|view| view.document_name())
                .map(|name| name.to_string()),
        ),
        wire::Query::Printed { window } => wire::Answer::Printed(printed(session, of(window))),
        wire::Query::Ways { window, microns } => {
            wire::Answer::Ways(ways(session, of(window), microns))
        }
        wire::Query::Repeat { window } => wire::Answer::Repeat(repeat(session, of(window))),
        wire::Query::Layers { window } => wire::Answer::Layers(layers(session, of(window))),
        wire::Query::SimulationProfile { window } => {
            wire::Answer::SimulationProfile(simulation_profile(id, session, of(window)))
        }
        wire::Query::Held { window, finder } => {
            // Of its own finders alone: another extension's state is not its to read.
            let own = (session.finder_of(id, &finder))
                .ok_or_else(|| failure(id, "the frame of a finder not its own"))?;
            wire::Answer::Held(session.held_of(of(window), own))
        }
        wire::Query::Language => wire::Answer::Language(session.language().tag().to_string()),
        wire::Query::Sizes => {
            native_alone(id, session, "the sizes given")?;
            wire::Answer::Sizes(
                (session.listing.guests.iter())
                    .filter(|hosted| hosted.gives(session, id))
                    .filter_map(|hosted| hosted.size_table(session))
                    .collect(),
            )
        }
        wire::Query::Pass { window, finder } => {
            native_alone(id, session, "how far a pass is")?;
            // Of its own finders alone, as the frame held.
            let own = (session.finder_of(id, &finder))
                .ok_or_else(|| failure(id, "the pass of a finder not its own"))?;
            wire::Answer::Pass(session.pass_far(of(window), own))
        }
        wire::Query::Raster { window, page, ppi } => {
            native_alone(id, session, "the pixels of a page")?;
            wire::Answer::Raster(session.raster_of(of(window), page, ppi))
        }
        wire::Query::LeftOut { window, page } => {
            native_alone(id, session, "the paints left out of a page")?;
            wire::Answer::LeftOut(session.left_out_by(of(window), id, page))
        }
        wire::Query::Mode { window } => {
            let mode = session.view(of(window)).map(|view| view.mode());
            wire::Answer::Mode(mode.map(|mode| mode.id().to_string()))
        }
        wire::Query::Whole { window } => wire::Answer::Whole(whole(session, of(window))),
        wire::Query::Native(question) => super::native::answer(id, session, &question)?,
    })
}

/// A question of a native guest's alone: an outside one is stopped for asking `what`.
fn native_alone(id: &str, session: &Session, what: &str) -> Result<(), wire::Failure> {
    let hosted = session.guest(id);
    match hosted.filter(|hosted| !hosted.origin.native()) {
        Some(outside) => {
            outside.stop(format!("an outside extension asks for {what}"));
            Err(failure(id, "a question of a native extension's alone"))
        }
        None => Ok(()),
    }
}

/// Which long lists of the file information the window shows whole (`View::whole`, set by
/// `view.info.whole`); none for a window that does not exist.
fn whole(session: &Session, window: WindowId) -> wire::Whole {
    use crate::info::InfoList;
    let Some(view) = session.view(window) else {
        return wire::Whole::default();
    };
    wire::Whole {
        intents: view.whole(InfoList::Intents),
        spaces: view.whole(InfoList::Spaces),
        profiles: view.whole(InfoList::Profiles),
        fonts: view.whole(InfoList::Fonts),
    }
}

/// What the repeat's settings make of the window's page, the core's computation
/// (`Session::repeat_effect`), with the frame in the hand and the own frame kept.
fn repeat(session: &Session, window: WindowId) -> Option<wire::RepeatEffect> {
    use crate::session::repeat::{DieState, InkState, RepeatBox};
    let view = session.view(window)?;
    let effect = session.repeat_effect(view)?;
    let why = |why: [Option<&str>; 2]| why.map(|why| why.map(str::to_string));
    let frame_box = |by: RepeatBox| match by {
        RepeatBox::Trim => wire::FrameBox::Trim,
        RepeatBox::Bleed => wire::FrameBox::Bleed,
        RepeatBox::Crop => wire::FrameBox::Crop,
        RepeatBox::Media => wire::FrameBox::Media,
        RepeatBox::Custom => wire::FrameBox::Custom,
        RepeatBox::Ink => wire::FrameBox::Ink,
    };
    let by = session.repeat_by();
    let color = session.seam_color();
    let settings = wire::RepeatSettings {
        by: frame_box(by),
        boxed: frame_box(view.frame_by(by).map_or(by, |(by, _)| by)),
        own: session.repeat_own(),
        ink: session.repeat_ink(),
        shape: session.ink_shape(),
        copies: session.repeat_copies().repeats(),
        trim: session.plate_trim(),
        overhang: session.overhang(),
        lines: session.seam_lines(),
        faults: session.layout_faults(),
        color: (wire_text(color.words()), color.rgb()),
        unit: unit(view.units()),
        boxes: RepeatBox::ALL.map(|one| match view.frame_of(one) {
            None => wire::BoxFrame::Absent,
            Some(Ok(frame)) => wire::BoxFrame::Frame(frame),
            Some(Err(unfit)) => wire::BoxFrame::Unfit(unfit.name().to_string()),
        }),
        frame_inks: crate::session::repeat::frame_inks(view),
        die_inks: crate::session::repeat::die_inks(view),
    };
    let shown = view.repetition().map(|repeat| {
        Box::new(wire::RepeatShown {
            frame: repeat.frame,
            step: repeat.step,
            repeats: repeat.repeats,
            cut: repeat.cut.is_some(),
            drawn: session.repeat_drawn(view, &repeat),
        })
    });
    Some(wire::RepeatEffect {
        by: frame_box(effect.by),
        frame: effect.repeat.frame,
        step: effect.repeat.step,
        repeats: effect.repeat.repeats,
        trimmed: effect.trimmed,
        trim_why: why(effect.trim_why),
        overhang_why: why(effect.overhang_why),
        die: effect.die.map(|(ink, state)| {
            let state = match state {
                DieState::Cut => wire::CutState::Cut,
                DieState::Reading => wire::CutState::Reading,
                DieState::Open => wire::CutState::Open,
                DieState::Failed(why) => wire::CutState::Failed(why),
            };
            (ink, state)
        }),
        ink: effect.ink.map(|(ink, state)| {
            let state = match state {
                InkState::Frame => wire::InkFrame::Frame,
                InkState::Shape => wire::InkFrame::Shape,
                InkState::Reading => wire::InkFrame::Reading,
                InkState::Empty => wire::InkFrame::Empty,
                InkState::Outside => wire::InkFrame::Outside,
                InkState::Open => wire::InkFrame::Open,
                InkState::Failed(why) => wire::InkFrame::Failed(why),
            };
            (ink, state)
        }),
        held: view.sides.as_ref().map(|hold| hold.frame),
        own: session.own_frame(view),
        on: view.repeats(),
        settings: Some(Box::new(settings)),
        faults: session.layout_faults().then(|| session.seam_rgb()),
        shown,
    })
}

/// The window's choice of the file's layers: how many of them are off, and the tile store's key
/// of the choice.
fn layers(session: &Session, window: WindowId) -> Option<wire::Layers> {
    let view = session.view(window)?;
    Some(wire::Layers {
        off: session.layers_off(window),
        key: view.read_as().options(),
    })
}

/// The profile the window's document is shown through, as the extension `id` is told it.
fn simulation_profile(
    id: &str,
    session: &Session,
    window: WindowId,
) -> Option<wire::SimulationProfile> {
    use crate::session::simulation::hex;
    let view = session.view(window)?;
    let document = session.document(view.document()?)?;
    let picture = session.picture_profile(view.document()?);
    Some(wire::SimulationProfile {
        simulation: simulation(picture),
        picture_alone: picture.is_some_and(|picture| picture.of_plates() != picture),
        sha256: hex(&ifpdf_view_drawing::picture_sha256(document)),
        file_sha256: hex(&ifpdf_view_drawing::file_sha256(document)),
        given: view.given().map(|gift| match gift.by == id {
            true => wire::Giver::Asking,
            false => wire::Giver::Another,
        }),
        reading: session.reads_gift(window, id),
        object_profiles: view.profiles() == ifpdf_view_drawing::ObjectProfiles::Used,
    })
}

/// The ways the core draws a shift of `microns` by on the window's document (`Session::apart_by`)
/// at its picture's ppi, and the shift its picture carries.
fn ways(session: &Session, window: WindowId, microns: u32) -> Option<wire::Ways> {
    let view = session.view(window)?;
    let apart = session.apart_by(window, microns)?;
    let ppi = view.ppi();
    let of = view.inks();
    let mut inks: Vec<&str> = (of.every().iter())
        .map(|ink| ink.name.as_str())
        .filter(|name| of.kind(name) != ifpdf_view_drawing::InkKind::Technical)
        .collect();
    inks.sort_unstable();
    inks.dedup();
    Some(wire::Ways {
        inks: (inks.into_iter())
            .map(|ink| wire::InkOffset {
                ink: ink.to_string(),
                offset: apart.offset(ink, ppi),
            })
            .collect(),
        reach: apart.reach(ppi),
        shown: session.shown_microns(window),
        present: session.shown_apart(window) == Some(apart),
    })
}

/// The print the window's picture carries over its whole visible region (`Session::shown_print`),
/// whatever print is asked now.
fn printed(session: &Session, window: WindowId) -> Option<wire::Printed> {
    use ifpdf_view_qc::Flexo;
    let printed = session.shown_print(window)?;
    let (print, compensates) = match &printed.by {
        Flexo::Numbers(numbers) => (
            wire::Print::Numbers {
                dot: numbers.dot,
                prints: numbers.prints,
                range: numbers.range,
            },
            false,
        ),
        Flexo::Curve(curved) => (
            wire::Print::Curve {
                compensated: curved.compensated,
                dot: curved.dot,
                prints: curved.prints,
            },
            curved.curve.compensates(),
        ),
    };
    Some(wire::Printed {
        print,
        compensates,
        file: printed.file.clone(),
    })
}

/// What is converted for the guests once and answered shared: the queries of the press and of the
/// file information are asked on the path of every frame, and what they give is large.
#[derive(Default)]
pub(crate) struct Shared {
    curve: Mutex<Option<(StoredCurve, Arc<wire::PressCurve>)>>,
    facts: Mutex<OfInfo<wire::FileFacts>>,
    beyond: Mutex<OfInfo<Beyond>>,
}

/// By document, its file information with the profile of its pictures, and what these were converted
/// to.
type OfInfo<T> = HashMap<DocumentId, ((Arc<FileInfo>, Option<PictureProfile>), Arc<T>)>;

/// What `file`, the information of `document`, is converted to by `make`, with the profile `picture`
/// where it names that: made once.
fn once<T>(
    kept: &Mutex<OfInfo<T>>,
    document: DocumentId,
    file: &Arc<FileInfo>,
    picture: Option<&PictureProfile>,
    make: impl FnOnce() -> T,
) -> Arc<T> {
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(((of, by), made)) = kept.get(&document)
        && Arc::ptr_eq(of, file)
        && by.as_ref() == picture
    {
        return Arc::clone(made);
    }
    let made = Arc::new(make());
    let of = (Arc::clone(file), picture.cloned());
    kept.insert(document, (of, Arc::clone(&made)));
    made
}

impl Shared {
    /// The curve loaded, made at the first ask after it was: another one is another `Arc`.
    fn curve(&self, stored: &StoredCurve) -> Arc<wire::PressCurve> {
        let mut kept = self.curve.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, made)) = kept.as_ref()
            && Arc::ptr_eq(&of.curve, &stored.curve)
            && of.path == stored.path
        {
            return Arc::clone(made);
        }
        let curve = &stored.curve;
        let ink = |of: Of| wire::InkCurve {
            of: curve_of(of),
            first: Some(curve.first(of, false)).filter(|first| *first != u32::MAX),
            prints: (0..=1000)
                .map(|i| curve.on_print(of, f64::from(i) / 10.0, false))
                .collect(),
        };
        let inks = Of::PROCESS.into_iter().chain([Of::Common]);
        let print =
            |i: u32, compensated| curve.on_print(Of::Common, f64::from(i) / 10.0, compensated);
        let made = Arc::new(wire::PressCurve {
            name: stored.name(),
            compensates: curve.compensates(),
            first: [curve.least_first(false), curve.least_first(true)],
            path: stored.path.clone(),
            points: curve.points().to_vec(),
            weakens: curve.weakens(),
            newer: curve.newer(),
            prints: (0..=1000)
                .map(|i| [print(i, false), print(i, true)])
                .collect(),
            inks: (inks.filter(|_| curve.per_ink())).map(ink).collect(),
            past: curve.past(),
        });
        *kept = Some((stored.clone(), Arc::clone(&made)));
        made
    }

    /// The facts of a document's file information, made at the first ask after it was read.
    fn facts(
        &self,
        document: DocumentId,
        file: &Arc<FileInfo>,
        picture: Option<&PictureProfile>,
    ) -> Arc<wire::FileFacts> {
        once(&self.facts, document, file, picture, || {
            facts(file, picture, 1)
        })
    }

    /// Lets go the facts of the documents no view shows.
    pub(crate) fn drop_unused(&mut self, shown: &[DocumentId]) {
        let kept = self.facts.get_mut();
        (kept.unwrap_or_else(PoisonError::into_inner)).retain(|id, _| shown.contains(id));
        let kept = self.beyond.get_mut();
        (kept.unwrap_or_else(PoisonError::into_inner)).retain(|id, _| shown.contains(id));
    }
}

/// The press as the core holds it: the minimum dot, the curve loaded with its print of every tenth
/// of a percent (where Simulate Flexo's graph samples it, 0.1 % or 0.5 % apart), the read on its
/// way, the note of the look after the file, and whether its plates are compensated
/// (`Session::flexo`'s `compensated`).
fn press(session: &Session) -> wire::Press {
    use crate::session::curve::CurveNote;
    wire::Press {
        dot: session.minimum_dot(),
        curve: (session.flexo_curve()).map(|stored| session.shared.curve(stored)),
        in_effect: session.flexo_file().is_some(),
        reading: session.curve_reading(),
        note: session.curve_note().map(|note| match note {
            CurveNote::Changed => wire::CurveNote::Changed,
            CurveNote::Gone => wire::CurveNote::Gone,
        }),
        compensated: session.flexo_compensated(),
    }
}

/// The boxes of the window's page as read, each with its frame as Simulate Seamless Print takes
/// it (`View::frame_of`); none with no document or while they are not read.
fn boxes(session: &Session, window: WindowId) -> Option<wire::PageBoxes> {
    use crate::session::repeat::Unfit;
    let view = session.view(window)?;
    view.document?;
    let boxes = view.boxes.as_ref()?.as_ref().ok()?;
    let one = |shown: ifpdf_view_drawing::ShownBox| {
        let r = shown.rect;
        let rect = [r.left, r.top, r.right, r.bottom];
        let fitted = shown.declared.then(|| view.fitted(rect)).flatten();
        wire::PageBox {
            declared: shown.declared,
            rect,
            frame: fitted.and_then(Result::ok),
            outside: matches!(fitted, Some(Err(Unfit::Outside))),
        }
    };
    Some(wire::PageBoxes {
        media: one(boxes.media),
        crop: one(boxes.crop),
        bleed: one(boxes.bleed),
        trim: one(boxes.trim),
        art: one(boxes.art),
        rotate: boxes.rotate,
        user_unit: boxes.user_unit,
    })
}

/// A window's Inkspector as the core holds it ([`wire::Query::Meter`]): its marks, readings and
/// jobs are the core's (`meter.rs`); none with no such window.
fn meter(session: &Session, window: WindowId) -> Option<wire::Meter> {
    use crate::session::meter::{MeterMark, MeterMode, shown_lends, shown_shift};
    let view = session.view(window)?;
    let state = view.meter();
    let flexo = view.check() == Some(crate::session::flexo::FLEXO);
    Some(wire::Meter {
        mark: state.mark.as_ref().map(|mark| match mark {
            MeterMark::Points(points) => {
                wire::MeterMark::Points(points.iter().map(|p| page_point(*p)).collect())
            }
            MeterMark::Area(r) => wire::MeterMark::Area {
                page: r.page,
                left: r.left,
                bottom: r.bottom,
                right: r.right,
                top: r.top,
            },
        }),
        readings: state.readings.iter().map(values).collect(),
        carried: (state.carried).map(|carried| wire::Carried {
            point: page_point(carried.point),
            add: carried.add,
        }),
        mode: match state.mode {
            MeterMode::Points => wire::MeterMode::Points,
            MeterMode::Area => wire::MeterMode::Area,
        },
        epoch: state.epoch,
        ppi: session.meter_ppi(window),
        shifted: shown_shift(view).is_some(),
        lent: shown_lends(view).is_some(),
        print: flexo.then(|| match session.shown_print(window) {
            Some(printed) => meter_print(view, &printed.by),
            None => wire::MeterPrint {
                table: None,
                inks: Vec::new(),
            },
        }),
        switched: view.layers().switched(),
    })
}

/// The tables of the print `by`: the common one, and those of the inks that print otherwise, hidden
/// ones and those not listed too, for the pop-up reads them all.
fn meter_print(view: &crate::view::View, by: &ifpdf_view_qc::Flexo) -> wire::MeterPrint {
    let mut made = HashMap::new();
    let mut table = |of| made.entry(of).or_insert_with(|| by.table_by(of)).to_vec();
    let every = view.inks().every().iter();
    let own = every.map(|ink| (&ink.name, by.of(&ink.name)));
    wire::MeterPrint {
        table: Some(table(Of::Common)),
        inks: own
            .filter(|(_, of)| *of != Of::Common)
            .map(|(ink, of)| wire::InkTable {
                ink: ink.clone(),
                table: table(of),
            })
            .collect(),
    }
}

/// A curve's name of View's as the interface's.
fn curve_of(of: Of) -> wire::CurveOf {
    match of {
        Of::Common => wire::CurveOf::Common,
        Of::None => wire::CurveOf::None,
        Of::Cyan => wire::CurveOf::Cyan,
        Of::Magenta => wire::CurveOf::Magenta,
        Of::Yellow => wire::CurveOf::Yellow,
        Of::Black => wire::CurveOf::Black,
    }
}

/// The listed inks a window shows, in print order, and every ink listed; `None` with no document. By
/// the simple reading whatever the mode, as [`listed_inks`]: the interface knows an ink that covers
/// and one that does not.
pub(crate) fn inks(session: &Session, window: WindowId) -> Option<wire::Inks> {
    let view = session.view(window)?;
    view.document?;
    let shown = view.shown_inks_in(Overlay::Simple);
    let (mut listed, substrate) = listed_inks(view);
    for ink in &mut listed {
        let choice = ink.kind != wire::InkKind::Technical && Of::process(&ink.name).is_none();
        ink.curve = choice.then(|| curve_of(session.flexo_ink(&ink.name)));
    }
    Some(wire::Inks {
        inks: (shown.inks.into_iter())
            .filter(|ink| view.inks().holds(&ink.name))
            .map(|ink| wire::ShownInk {
                name: ink.name,
                color: ink.color.map(WideColor::srgb),
                kind: ink_kind(ink.kind),
                opacity: ink.opacity,
            })
            .collect(),
        black: shown.black,
        listed,
        substrate,
    })
}

fn ink_kind(kind: ifpdf_view_drawing::InkKind) -> wire::InkKind {
    match kind {
        ifpdf_view_drawing::InkKind::Normal => wire::InkKind::Normal,
        ifpdf_view_drawing::InkKind::Opaque => wire::InkKind::Opaque,
        ifpdf_view_drawing::InkKind::Technical => wire::InkKind::Technical,
        ifpdf_view_drawing::InkKind::Varnish => wire::InkKind::Varnish,
    }
}

/// Every ink listed for a view's document, shown or hidden, and its substrate; the curves chosen for
/// the inks are the session's ([`inks`]).
pub(crate) fn listed_inks(view: &crate::view::View) -> (Vec<wire::ListedInk>, wire::Substrate) {
    use ifpdf_view_drawing::SubstrateKind as Kind;
    let inks = view.inks();
    let listed = inks.list().iter().map(|ink| wire::ListedInk {
        name: ink.name.clone(),
        on_page: ink.on_page,
        shown: inks.is_shown(&ink.name),
        kind: ink_kind(inks.kind_in(&ink.name, Overlay::Simple)),
        own: inks.own_color_in(&ink.name, Overlay::Simple).0,
        chosen: inks.color(&ink.name).map(|color| color.rgb()),
        shade: inks.shade_shown(&ink.name, Overlay::Simple),
        curve: None,
    });
    let substrate = view.substrate.drawn();
    let kind = match substrate.kind {
        Kind::Paper => wire::SubstrateKind::Paper,
        Kind::Clear => wire::SubstrateKind::Clear,
        Kind::Metallized => wire::SubstrateKind::Metallized,
    };
    let color = substrate.color;
    (listed.collect(), wire::Substrate { kind, color })
}

/// The repeat the window's picture carries: its frame, step, axes and the copies' offsets; none
/// where it repeats nothing.
fn stage(session: &Session, window: WindowId) -> Option<wire::Stage> {
    let repeat = session.view(window)?.repetition()?;
    Some(wire::Stage {
        frame: repeat.frame,
        step: repeat.step,
        repeats: repeat.repeats,
        offsets: repeat.offsets(),
    })
}

/// The file information of the window's document as the Document and Fonts sections read it;
/// none with no document.
fn info(session: &Session, window: WindowId) -> Option<wire::Info> {
    use crate::info::InfoState;
    let view = session.view(window)?;
    let document = view.document?;
    let picture = session.picture_profile(document);
    Some(match session.file_info(document) {
        None | Some(InfoState::Reading) => wire::Info::Reading,
        Some(InfoState::Failed(error)) => {
            wire::Info::Failed(crate::session::held_frame::read_error(error))
        }
        // Of a file that is not a PDF they name the page shown, so they are not the document's alone.
        Some(InfoState::Ready(file)) if file.format.is_some() => {
            wire::Info::Ready(Arc::new(facts(file, picture, view.page)))
        }
        Some(InfoState::Ready(file)) => {
            wire::Info::Ready(session.shared.facts(document, file, picture))
        }
    })
}

/// What the information of the window's document tells beyond its facts, made at the first ask after
/// it was read; empty while it is not there.
pub(super) fn beyond(session: &Session, window: WindowId) -> Arc<Beyond> {
    use crate::info::InfoState;
    let document = session.view(window).and_then(|view| view.document);
    let info = document.and_then(|id| Some((id, session.file_info(id)?)));
    let Some((document, InfoState::Ready(file))) = info else {
        return Arc::default();
    };
    once(&session.shared.beyond, document, file, None, || {
        let why = |refused: &ifpdf_view_document::Refused| crate::error::why(&refused.code);
        let unread = |of: &ifpdf_view_document::ProfilesUnread| {
            let told = |refused: &ifpdf_view_document::Refused| ProfileUnread {
                reason: refused.message.clone(),
                why: why(refused),
            };
            of.iter().map(|one| one.as_ref().map(told)).collect()
        };
        let own = file
            .report
            .iter()
            .flat_map(|report| &report.data.page_output_intents);
        let mut own_unread = file.page_profiles_unread.iter();
        Beyond {
            lacks: file.lacks(),
            claim: file.claims.as_ref().err().map(why),
            intents: file.output_intents().err().map(why),
            report: file.report.as_ref().err().map(why),
            unread: unread(&file.profiles_unread),
            pages: own
                .map(|own| PageIntents {
                    pages: own.pages.clone(),
                    intents: own.output_intents.iter().map(intent).collect(),
                    unread: own_unread.next().map(unread).unwrap_or_default(),
                })
                .collect(),
        }
    })
}

/// A part of the file information, read or refused.
fn part<T, U>(
    read: Result<&[T], &ifpdf_view_document::Refused>,
    each: impl Fn(&T) -> U,
) -> wire::Part<Vec<U>> {
    match read {
        Ok(list) => wire::Part::Read(list.iter().map(each).collect()),
        Err(refused) => wire::Part::Refused(refused.message.clone()),
    }
}

/// An output intent as the guest's.
fn intent(intent: &ifpdf_view_document::info::IntentData) -> wire::Intent {
    wire::Intent {
        condition_identifier: intent.condition_identifier.clone(),
        condition: intent.condition.clone(),
        subtype: intent.subtype.clone(),
        profile: intent.profile.as_ref().map(profile),
        profile_ref: intent.profile_ref,
        registry_name: intent.registry_name.clone(),
    }
}

/// An ICC profile's header as the guest's.
fn profile(profile: &ifpdf_view_document::info::ProfileData) -> wire::Profile {
    wire::Profile {
        description: profile.description.clone(),
        space: profile.space.clone(),
        class: profile.class.clone(),
        version: profile.version.clone(),
    }
}

/// The profile of the pictures as the guest's.
fn simulation(picture: Option<&PictureProfile>) -> wire::Simulation {
    let reason = match picture {
        Some(PictureProfile::Own { description }) => {
            return wire::Simulation::Own {
                description: description.clone(),
            };
        }
        Some(PictureProfile::Given { name, file, .. }) => {
            return wire::Simulation::Given {
                name: name.clone(),
                file: Box::new(simulation(Some(file))),
            };
        }
        Some(PictureProfile::BuiltIn(reason)) => reason.as_ref(),
        None => None,
    };
    wire::Simulation::BuiltIn {
        reason: reason.and_then(|reason| match reason {
            NotUsed::NoIntent => Some(wire::IntentUnused::NoIntent),
            NotUsed::NoProfile => Some(wire::IntentUnused::NoProfile),
            NotUsed::External => Some(wire::IntentUnused::External),
            NotUsed::Space(space) => Some(wire::IntentUnused::Space(space.clone())),
            NotUsed::Class(class) => Some(wire::IntentUnused::Class(class.clone())),
            NotUsed::TooLarge => Some(wire::IntentUnused::TooLarge),
            NotUsed::Damaged => Some(wire::IntentUnused::Damaged),
            // The entry of the intent says "too many profiles".
            NotUsed::TooMany => None,
        }),
    }
}

/// What the Document and Fonts sections read of the file information (`panels.rs`) and of the
/// profile of its pictures, page `page` (from 1) shown.
fn facts(file: &FileInfo, picture: Option<&PictureProfile>, page: usize) -> wire::FileFacts {
    use ifpdf_view_document::info;
    let given = (file.report.as_ref().ok()).and_then(|report| {
        (report.data.metadata.gts_pdfx_version.clone())
            .or_else(|| report.data.document_info.get("GTS_PDFXVersion").cloned())
    });
    wire::FileFacts {
        bytes: file.bytes,
        version: file.version.clone(),
        header: file.header.clone(),
        claims: match &file.claims {
            Ok(claims) => wire::Part::Read(
                (claims.claims.iter())
                    .map(|claim| claim.part.name.to_string())
                    .collect(),
            ),
            Err(refused) => wire::Part::Refused(refused.message.clone()),
        },
        given,
        intents: part(file.output_intents(), intent),
        spaces: part(file.color_spaces(), |space: &info::ColorSpaceData| {
            wire::ColorSpace {
                family: space.family.clone(),
                components: space.components,
                pages: space.pages.clone(),
            }
        }),
        profiles: part(file.profiles(), |used: &info::ProfileUseData| {
            wire::ProfileUse {
                profile: profile(&used.profile),
                pages: used.pages.clone(),
                contexts: (used.contexts.iter())
                    .map(|context| match context {
                        info::Context::Page => wire::UseContext::Page,
                        info::Context::Annotation => wire::UseContext::Annotation,
                        info::Context::Smask => wire::UseContext::Smask,
                    })
                    .collect(),
            }
        }),
        fonts: part(file.fonts(), |font: &info::FontData| wire::Font {
            name: font.name.clone(),
            subset: font.subset,
            subtype: font.subtype.clone(),
            descendant: font.descendant.clone(),
            embedded: font.embedded,
            substitute: font.substitute.clone(),
            pages: font.pages.clone(),
        }),
        unread: file.unread().to_vec(),
        simulation: simulation(picture),
        format: file.format.as_ref().map(|format| wire::FormatFacts {
            name: format.name.clone(),
            page: (page.checked_sub(1)).and_then(|index| format.pages.get(index)?.clone()),
        }),
        made: file.made.clone(),
    }
}

/// A point's reading as the guest's.
fn reading(live: Live) -> wire::Reading {
    match live {
        Live::None => wire::Reading::None,
        Live::Wait => wire::Reading::Wait,
        Live::Ready(r) => wire::Reading::Ready(values(&r)),
    }
}

/// A reading's values as the guest's.
pub(crate) fn values(r: &crate::session::meter::Reading) -> wire::Values {
    wire::Values {
        page: r.page,
        ppi: r.ppi,
        region: [
            r.region.x,
            r.region.y,
            r.region.x + r.region.width,
            r.region.y + r.region.height,
        ],
        pixels: r.pixels,
        sums: r.sums.clone(),
        total_sum: r.total_sum,
        total_max: r.total_max,
    }
}

impl Session {
    /// An area's reading ([`wire::Query::Reading`] of an area): the window's meter's while it
    /// holds that very area, `Wait` while its job reads it; none else. The area is held by a run
    /// of `meter.area`, whose job is the core's; its end is told by [`Session::area_read`].
    pub(crate) fn area_reading(&self, window: WindowId, area: crate::PageRect) -> Live {
        use crate::session::meter::MeterMark;
        let Some(view) = self.view(window) else {
            return Live::None;
        };
        match &view.meter.mark {
            Some(MeterMark::Area(held)) if *held == area => (view.meter.readings.first())
                .map_or(Live::Wait, |reading| Live::Ready(reading.clone())),
            _ => Live::None,
        }
    }

    /// A window's meter job has landed: where it read the held area, the guest whose tool is in
    /// hand there is told by [`wire::Request::Read`]; an answer out of place stops it.
    pub(crate) fn area_read(&self, window: WindowId) {
        use crate::session::meter::MeterMark;
        let read = self.view(window).is_some_and(|view| {
            matches!(view.meter.mark, Some(MeterMark::Area(_))) && !view.meter.readings.is_empty()
        });
        let Some(tool) = self.tool(window).filter(|_| read) else {
            return;
        };
        let Some(extension) = self.owner(tool) else {
            return;
        };
        let Some(hosted) = (self.listing.guests.iter())
            .find(|hosted| hosted.id == extension && hosted.stopped().is_none())
        else {
            return;
        };
        let mut reach = super::Look {
            id: hosted.id,
            session: self,
        };
        match hosted.call(&mut reach, wire::Request::Read { window: window.0 }) {
            Ok(wire::Response::Done) => {}
            Ok(_) => hosted.stop("an answer out of place to `read`".to_string()),
            Err(error) => tracing::warn!(extension = hosted.id, %error, "extension's read failed"),
        }
    }

    /// Writes each built-in guest's settings read from its old keys to its entry of
    /// [`Arrangement::extension_settings`], once: where the entry is still missing. Reset Layout
    /// keeps the entry, so the old keys are never read again. Called in one place, at the end of
    /// [`Session::set_start_arrangement`]: the stored arrangement is read after the extensions
    /// registered, and before it is read there are no old keys.
    pub(crate) fn settings_from_before(&mut self) {
        let found: Vec<(&'static str, Value)> = (self.listing.guests.iter())
            .filter(|hosted| {
                !self
                    .start_arrangement()
                    .extension_settings
                    .contains_key(hosted.id)
            })
            .filter_map(|hosted| Some((hosted.id, (hosted.before?)(self.start_arrangement())?)))
            .collect();
        for (id, settings) in found {
            self.set_application(|a| {
                a.extension_settings
                    .entry(id.to_string())
                    .or_insert_with(|| settings.clone());
            });
        }
    }
}

impl Session {
    /// An ink's die on the window's page ([`wire::Query::Die`]) as the repeat's By ink… reads
    /// it: from what is kept (a read for the shape serves a box ask too), `Reading` while nothing
    /// is; none with no document.
    pub(crate) fn die_of(&self, window: WindowId, ink: &str) -> Option<wire::Die> {
        use crate::session::repeat::{DieRead, Unfit};
        let view = self.view(window)?;
        view.document?;
        Some(match self.kept_die(view, view.page, ink, false) {
            None => wire::Die::Reading,
            Some(DieRead::Failed(why)) => wire::Die::Failed(why.clone()),
            Some(DieRead::Read { bounds, cut }) => {
                let fitted = bounds.and_then(|bounds| view.fitted(bounds));
                wire::Die::Read {
                    frame: fitted.and_then(Result::ok),
                    outside: matches!(fitted, Some(Err(Unfit::Outside))),
                    area: cut.as_ref().map(|cut| cut.area()),
                }
            }
        })
    }
}
