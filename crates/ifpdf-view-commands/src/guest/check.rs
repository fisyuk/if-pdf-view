//! A guest's quality control tools and its fields of the composite:
//! the proxies of View's `Check` and of a field's owner, and an extension's part of a
//! window's treatment built by View's passes.

use std::sync::Arc;

use ifpdf_view_extension as wire;
use ifpdf_view_extension::Reach;

use super::{Hosted, Look, Stands};
use crate::Error;
use crate::extension::{
    Check, CheckSpec, Content, FieldOwner, Invocation, Mark, ModeOwner, Overlay, PanelView, Shape,
    Space, Text, TreatField, TreatmentPart,
};
use crate::session::omitted::{Sight, bounding};
use crate::session::{Session, WindowId};
use crate::view::{Areas, Outlines, Treatment, View, apply};

/// The reach of a call with no window: nothing of View.
struct Bare;

impl Reach for Bare {
    fn ask(&mut self, _query: wire::Query) -> Result<wire::Answer, wire::Failure> {
        Err(wire::Failure::new("extension.failed").arg("reason", "no query here"))
    }
}

/// The field of the composite a part of a treatment fills: areas answer for a marking.
fn field_of(part: &wire::Treatment) -> wire::Field {
    match part {
        wire::Treatment::Marking(_) | wire::Treatment::Areas(_) => wire::Field::Marking,
        wire::Treatment::Print(_) => wire::Field::Print,
        wire::Treatment::Shift(_) => wire::Field::Shift,
        wire::Treatment::Repeat(_) => wire::Field::Repeat,
        wire::Treatment::Outlines(_) => wire::Field::Outlines,
    }
}

/// A marking's look as View's: one color, or a color by the number of inks at a place.
fn mark_look(look: &wire::MarkLook) -> ifpdf_view_drawing::Look {
    let artwork = crate::session::quality::artwork(look.fading);
    match &look.colors {
        wire::MarkColors::One(color) => ifpdf_view_drawing::Look::one(*color, artwork),
        wire::MarkColors::ByCount(colors) => {
            let table = std::array::from_fn(|count| colors.get(count).copied().flatten());
            ifpdf_view_drawing::Look::table(table, artwork)
        }
    }
}

/// What the print goes by, as an extension asks it: its numbers, or the press's curve where one is
/// loaded.
fn flexo_of(session: &Session, print: wire::Print) -> ifpdf_view_qc::Flexo {
    use ifpdf_view_qc::{Flexo, Numbers};
    let numbers = |dot, prints, range| Flexo::Numbers(Numbers { dot, prints, range });
    match print {
        wire::Print::Numbers { dot, prints, range } => numbers(dot, prints, range),
        wire::Print::Curve {
            compensated,
            dot,
            prints,
        } => match session.flexo_curve() {
            Some(stored) => session.curved(stored, compensated, dot, prints),
            None => session.flexo(),
        },
    }
}

/// A guest's part, refused where its geometry or a number does not fit the window's page or its
/// range (`fits::treatment`); a repeat before a page is shown is no part.
fn fitting(
    session: &Session,
    window: WindowId,
    part: wire::Treatment,
) -> Result<Option<wire::Treatment>, String> {
    let page = session.view(window).and_then(|view| view.page_size());
    super::fits::treatment(&part, page)?;
    let unseen = page.is_none() && matches!(part, wire::Treatment::Repeat(_));
    Ok((!unseen).then_some(part))
}

/// Two parts of one window's treatment as one: each field from the part that fills it.
fn joined(into: Treatment, part: Treatment) -> Treatment {
    Treatment {
        repeat: part.repeat.or(into.repeat),
        shift: part.shift.or(into.shift),
        print: part.print.or(into.print),
        marking: part.marking.or(into.marking),
        areas: part.areas.or(into.areas),
        outlines: part.outlines.or(into.outlines),
        ..into
    }
}

/// An extension's part of a window's treatment as View's, built by View's passes from the window
/// as the core's checks build theirs.
/// The sums at the measurement resolution are Total Ink Coverage's own, `of` its id.
///
fn treated(session: &Session, of: &str, window: WindowId, part: wire::Treatment) -> Treatment {
    use crate::session::{breaks, flexo, meter, misregistration, overlaps};
    let Some(view) = session.view(window) else {
        return Treatment::default();
    };
    match part {
        wire::Treatment::Marking(marking) => {
            let look = mark_look(&marking.look);
            let marking = match marking.pass {
                wire::MarkPass::Over { limit } => {
                    let own = of == crate::COVERAGE;
                    let sums = own.then(|| session.page_sums(window)).flatten();
                    meter::over_of(view, limit, look, sums)
                }
                wire::MarkPass::Weak { dot } => breaks::marking(view, &session.flexo(), dot, look),
                wire::MarkPass::Overlap => overlaps::marking(view, look),
            };
            Treatment {
                marking: Some(marking),
                ..Treatment::default()
            }
        }
        wire::Treatment::Areas(areas) => Treatment {
            areas: Some(Areas {
                page: areas.page,
                shapes: areas.shapes,
                looks: (areas.looks.iter())
                    .map(|look| (look.color, look.opacity))
                    .collect(),
                artwork: crate::session::quality::artwork(areas.fading),
            }),
            ..Treatment::default()
        },
        wire::Treatment::Print(print) => Treatment {
            print: Some(flexo::printed(
                view,
                flexo_of(session, print),
                session.flexo_file(),
            )),
            ..Treatment::default()
        },
        wire::Treatment::Shift(shift) => Treatment {
            shift: (session.apart_by(window, shift.microns))
                .map(|apart| misregistration::shift(view, apart)),
            ..Treatment::default()
        },
        wire::Treatment::Repeat(repeat) => Treatment {
            repeat: Some(ifpdf_view_drawing::Repeat {
                frame: repeat.frame,
                step: repeat.step,
                repeats: repeat.repeats,
                cut: (repeat.cut).and_then(|cut| session.kept_cut(view, &cut.ink)),
                faults: repeat.faults,
                bottom: session.on_bottom_row(view),
            }),
            ..Treatment::default()
        },
        wire::Treatment::Outlines(outlines) => Treatment {
            outlines: Some(Outlines {
                artwork: outlines.artwork,
                images: outlines.images,
            }),
            ..Treatment::default()
        },
    }
}

/// A guest's quality control tool: View's section, `check.pick` and the one check in use a
/// window stay the core's; the guest answers its rows, status, note, overlay, a file dropped and
/// its part of the treatment.
pub(super) struct GuestCheck {
    pub(super) hosted: Arc<Hosted>,
    pub(super) spec: CheckSpec,
    pub(super) tool: Option<&'static str>,
    /// The fields of the window's treatment it fills while it is the check in use: `Marking`,
    /// `Print`, `Shift`.
    pub(super) treats: Vec<wire::Field>,
}

impl GuestCheck {
    /// One call of a request; `None` on a failure.
    fn ask(&self, reach: &mut dyn Reach, request: wire::Request) -> Option<wire::Response> {
        match self.hosted.call(reach, request) {
            Ok(response) => Some(response),
            Err(error) => {
                tracing::warn!(check = self.spec.id, %error, "extension's check failed");
                None
            }
        }
    }

    /// A request of the window, the session read only.
    fn look(
        &self,
        cx: &PanelView<'_>,
        request: impl FnOnce(u64, String) -> wire::Request,
    ) -> Option<wire::Response> {
        let mut reach = Look {
            id: self.hosted.id,
            session: cx.session(),
        };
        self.ask(&mut reach, request(cx.window().0, self.spec.id.to_string()))
    }

    /// Whether its section, holding a tool, was left for another tool in the window: then it
    /// says nothing and draws nothing, and is not asked, as every check that
    /// holds a tool.
    fn aside(&self, cx: &PanelView<'_>) -> bool {
        self.tool.is_some() && cx.session().section_aside(cx.window())
    }

    /// A converted answer, or its fallback and the guest stopped.
    fn kept<T>(&self, answer: Result<T, String>, fallback: T) -> T {
        answer.unwrap_or_else(|reason| {
            self.hosted.stop(reason);
            fallback
        })
    }
}

/// The marks of a check in the copies of the page shown, while the window repeats it: each copy is
/// print, and a check speaks of the print. The same marks
/// in each copy whose box meets the part in sight, the page's own left out; a mark off what a copy
/// covers has none, nor has a band, which crosses the whole view as it is; a [`Shape::Lines`] is not
/// measured and has all.
fn copies(view: &View, marks: &[Mark]) -> Vec<Mark> {
    let (Some(repeat), Some(device)) = (view.repetition(), view.device()) else {
        return Vec::new();
    };
    let (sight, span) = (Sight::of(view), repeat.span());
    let within = |[left, top, right, bottom]: [f64; 4]| {
        left < span[2] && right > span[0] && top < span[3] && bottom > span[1]
    };
    let mut out = Vec::new();
    for mark in marks {
        let Space::Page(page) = mark.space else {
            continue;
        };
        if page != view.page() || matches!(mark.shape, Shape::Band { .. }) {
            continue;
        }
        let of = |by: [f64; 2]| {
            (by != [0.0, 0.0]).then(|| Mark {
                space: Space::Copy { page, by },
                ..mark.clone()
            })
        };
        if matches!(mark.shape, Shape::Lines(_)) {
            out.extend(repeat.offsets().into_iter().filter_map(of));
        } else if let Some(shown) = shown_box(&mark.shape, device).filter(|at| within(*at)) {
            out.extend(sight.shown_copies(Some(shown)).filter_map(of));
        }
    }
    out
}

/// The box of a shape of the page's user space in shown points; none for the two not measured.
fn shown_box(shape: &Shape, device: [f64; 6]) -> Option<[f64; 4]> {
    let of = |points: &[[f64; 2]]| {
        let shown = points.iter().map(|at| Some(apply(device, *at)));
        bounding(shown).filter(|_| !points.is_empty())
    };
    match shape {
        Shape::Line(a, b) => of(&[*a, *b]),
        Shape::Rectangle {
            left,
            bottom,
            right,
            top,
        } => of(&[
            [*left, *bottom],
            [*right, *bottom],
            [*right, *top],
            [*left, *top],
        ]),
        Shape::Polygon(points) => of(points),
        Shape::Label { at, .. }
        | Shape::Number { at, .. }
        | Shape::Letter { at, .. }
        | Shape::Ring { at } => of(&[*at]),
        Shape::Frame { corners, .. } => of(corners),
        Shape::Lines(_) | Shape::Band { .. } => None,
    }
}

/// The answer that stops a guest for a request answered out of place.
fn out_of_place<T>(request: &str) -> Result<T, String> {
    Err(format!("an answer out of place to `{request}`"))
}

impl Check for GuestCheck {
    fn spec(&self) -> CheckSpec {
        self.spec
    }

    fn settings(&self, cx: &PanelView<'_>) -> Vec<Content> {
        let response = self.look(cx, |window, check| wire::Request::CheckSettings {
            window,
            check,
        });
        let stands = Stands {
            panel: None,
            near: Some(cx.session().zoomed_in(cx.window())),
            ..Stands::default()
        };
        let rows = match response {
            Some(wire::Response::Contents(rows)) => self.hosted.contents(rows, stands),
            Some(_) => out_of_place("check_settings"),
            None => Ok(Vec::new()),
        };
        self.kept(rows, Vec::new())
    }

    fn takes(&self, path: &str) -> Option<Invocation> {
        let request = wire::Request::Takes {
            check: self.spec.id.to_string(),
            path: path.to_string(),
        };
        let run = match self.ask(&mut Bare, request) {
            Some(wire::Response::Takes(run)) => (run.map(|run| self.hosted.invocation(run)))
                .transpose()
                .map_err(|error| error.to_string()),
            Some(_) => out_of_place("takes"),
            None => Ok(None),
        };
        self.kept(run, None)
    }

    fn note(&self, cx: &PanelView<'_>) -> Option<Text> {
        let response = self.look(cx, |window, check| wire::Request::CheckNote {
            window,
            check,
        });
        let note = match response {
            Some(wire::Response::Note(note)) => note.map(|text| self.hosted.text(text)).transpose(),
            Some(_) => out_of_place("check_note"),
            None => Ok(None),
        };
        self.kept(note, None)
    }

    fn status(&self, cx: &PanelView<'_>) -> Text {
        if self.aside(cx) {
            return Text::Plain(String::new());
        }
        let response = self.look(cx, |window, check| wire::Request::CheckStatus {
            window,
            check,
        });
        let status = match response {
            Some(wire::Response::Text(text)) => self.hosted.text(text),
            Some(_) => out_of_place("check_status"),
            None => Ok(Text::Plain(String::new())),
        };
        self.kept(status, Text::Plain(String::new()))
    }

    fn overlay(&self, cx: &PanelView<'_>, out: &mut Overlay) {
        if self.aside(cx) {
            return;
        }
        let response = self.look(cx, |window, check| wire::Request::CheckOverlay {
            window,
            check,
        });
        let marks = match response {
            Some(wire::Response::Marks(marks)) => (marks.into_iter())
                .map(|mark| self.hosted.mark(mark))
                .collect::<Result<Vec<_>, _>>(),
            Some(_) => out_of_place("check_overlay"),
            None => Ok(Vec::new()),
        };
        let marks = self.kept(marks, Vec::new());
        let copies = (cx.session().view(cx.window())).map(|view| copies(view, &marks));
        out.marks.extend(marks);
        out.marks.extend(copies.into_iter().flatten());
    }

    fn tool(&self) -> Option<&'static str> {
        self.tool
    }

    fn treatment(&self, session: &Session, window: WindowId) -> TreatmentPart {
        if self.treats.is_empty() || self.hosted.stopped().is_some() {
            return TreatmentPart::default();
        }
        // Each field it fills asked apart: an extension owning two answers for each.
        let mut treatment = Treatment::default();
        for &field in &self.treats {
            let mut reach = Look {
                id: self.hosted.id,
                session,
            };
            let request = wire::Request::Treatment {
                window: window.0,
                field,
            };
            let part = match self.ask(&mut reach, request) {
                Some(wire::Response::Treatment(None)) | None => Ok(None),
                Some(wire::Response::Treatment(Some(part))) if field_of(&part) == field => {
                    fitting(session, window, part)
                }
                Some(_) => out_of_place("treatment"),
            };
            if let Some(part) = self.kept(part, None) {
                treatment = joined(treatment, treated(session, self.hosted.id, window, part));
            }
        }
        TreatmentPart(treatment)
    }
}

/// A guest's field of the composite, `Repeat` or `Outlines`, asked while its extension is on,
/// by its field: `Repeat` for every window, `Outlines` for one in a mode of the guest's.
pub(super) struct GuestField {
    pub(super) hosted: Arc<Hosted>,
    pub(super) field: wire::Field,
}

impl FieldOwner for GuestField {
    fn treatment(&self, session: &Session, window: WindowId) -> Treatment {
        if self.hosted.stopped().is_some() {
            return Treatment::default();
        }
        let mut reach = Look {
            id: self.hosted.id,
            session,
        };
        let request = wire::Request::Treatment {
            window: window.0,
            field: self.field,
        };
        match self.hosted.call(&mut reach, request) {
            Ok(wire::Response::Treatment(Some(part))) if field_of(&part) == self.field => {
                match fitting(session, window, part) {
                    Ok(Some(part)) => treated(session, self.hosted.id, window, part),
                    Ok(None) => Treatment::default(),
                    Err(reason) => {
                        self.hosted.stop(reason);
                        Treatment::default()
                    }
                }
            }
            Ok(wire::Response::Treatment(None)) => Treatment::default(),
            Ok(wire::Response::Treatment(Some(_))) => {
                self.hosted
                    .stop("a part of another field than asked".to_string());
                Treatment::default()
            }
            Ok(_) => {
                self.hosted
                    .stop("an answer out of place to `treatment`".to_string());
                Treatment::default()
            }
            Err(error) => {
                tracing::warn!(extension = self.hosted.id, %error, "extension's field failed");
                Treatment::default()
            }
        }
    }
}

/// A guest's modes of the window beside Preview: each its own line of the options bar.
pub(super) struct GuestMode(pub(super) Arc<Hosted>);

impl ModeOwner for GuestMode {
    fn options(&self, session: &Session, window: WindowId, id: &str) -> Option<Vec<Content>> {
        let hosted = &self.0;
        if hosted.stopped().is_some() {
            return None;
        }
        let mut reach = Look {
            id: hosted.id,
            session,
        };
        let request = wire::Request::ModeOptions {
            window: window.0,
            mode: id.to_string(),
        };
        let line = match hosted.call(&mut reach, request) {
            Ok(wire::Response::Contents(line)) => hosted.contents(line, Stands::default()),
            Ok(_) => out_of_place("mode_options"),
            Err(error) => {
                tracing::warn!(extension = hosted.id, %error, "extension's mode failed");
                Ok(Vec::new())
            }
        };
        let line = line.map_err(|reason| hosted.stop(reason)).ok()?;
        hosted.stopped().is_none().then_some(line)
    }

    fn stopped(&self) -> Option<Error> {
        (self.0.stopped().is_some()).then(|| self.0.stopped_error())
    }
}

/// The core's form of a field a guest may own whatever the check; none for the fields of a check.
pub(super) fn own_field(field: wire::Field) -> Option<TreatField> {
    match field {
        wire::Field::Repeat => Some(TreatField::Repeat),
        wire::Field::Outlines => Some(TreatField::Outlines),
        wire::Field::Marking | wire::Field::Print | wire::Field::Shift => None,
    }
}
