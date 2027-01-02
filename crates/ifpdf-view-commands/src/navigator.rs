//! The navigator: the page in small with a frame around
//! what the window shows, and the zoom under it. What the person does in it is a command any
//! other way could run; the acts speak in **shown points**, points of the page as it is shown
//! (turned, mirrored), y down from the top left of the box it shows as. While Simulate Seamless
//! Print is on the page here is the stage, the page's frame and its copies.

use std::sync::Arc;

use ifpdf_view_drawing::{Cut, ViewImage};
use serde_json::json;

use crate::extension::Invocation;
use crate::view::{Askew, Orientation, View, Zoom};
use crate::viewing::{PAN, WHEEL_ZOOM, ZOOM_FIT, ZOOM_RECT, ZOOM_SET};

/// The navigator's section: a guest of its own crate, which places the overview and the zoom row;
/// the overview's picture and the acts are the core's.
pub const NAVIGATOR: &str = ifpdf_view_browse::NAVIGATOR;

/// What the navigator draws: data alone, compared by the frame at every refresh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Navigator {
    /// The page in small (`View::overview`), paper while there is none.
    pub picture: Option<Arc<ViewImage>>,
    /// The paper's color ([`View::paper`]).
    pub paper: [u8; 3],
    /// The sides of the page as shown, points; `None` for a page whose size is not known.
    pub sides: Option<[f64; 2]>,
    /// The page's angle and its own sides while it is shown at one: what lies outside it in the box is
    /// no page.
    pub askew: Option<Askew>,
    pub orientation: Orientation,
    /// What the window shows: left, top, right, bottom in shown points. Along an axis where the
    /// page moves, the window's own extent, past the page's edge too, so that its middle is the
    /// window's; along any other the page's side.
    pub frame: Option<[f64; 4]>,
    /// The color of the seam lines; `None` without them.
    pub seams: Option<[u8; 3]>,
    /// Where the seam lines stand, upright then level, in the view's points,
    /// with the map of the view's points onto
    /// the stage as shown, points from its top left; `None` without them.
    pub seam_places: Option<([Vec<f64>; 2], [f64; 6])>,
    /// The staggered cut the seam lines follow while it is in effect, with the map of the
    /// view's points onto the stage as shown, points from its top left (kurbo's `Affine`
    /// coefficients); `None` while the seam lines are the frame's.
    pub seam_cut: Option<(Arc<Cut>, [f64; 6])>,
}

/// The map of the view's points onto its stage as shown, points from the stage's top left.
fn stage_map(view: &View) -> Option<[f64; 6]> {
    let [left, top, _, _] = view.shown_stage()?;
    let [a, b, c, d, e, f] = view.orientation().affine(view.size?);
    Some([a, b, c, d, e - left, f - top])
}

/// What the person does in the navigator, in shown points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NavigatorAct {
    /// The point to the middle of the window, the same zoom; a point off the page is the
    /// nearest one on it.
    Center([f64; 2]),
    /// The rectangle (left, top, right, bottom), cut to the page, fills the window.
    Rect([f64; 4]),
    /// The wheel turned by so many logical pixels, up above 0: zooms about the window's middle.
    Wheel(f64),
    /// The slider's knob at 0 (Fit to Window) to 1 (the zoom's limit).
    Slide(f64),
}

/// What the navigator draws, as shown: its sides in points and the place of its top left corner on
/// the surface, logical pixels.
fn stage(view: &View) -> Option<([f64; 2], [f64; 2])> {
    let [left, top, right, bottom] = view.shown_stage()?;
    let (scale, [x, y]) = (view.scale(), view.origin());
    let corner = [x + left * scale, y + top * scale];
    Some(([right - left, bottom - top], corner))
}

/// The slider's ends: the scale of Fit and the zoom's limit; `None` without a page, an area or
/// room between them.
fn slider(view: &View) -> Option<[f64; 2]> {
    let ends = [view.scale_of(Zoom::Fit)?, limit(view)];
    (ends[1] > ends[0]).then_some(ends)
}

impl NavigatorAct {
    /// The command the act runs on the view as it is now; none when it changes nothing.
    pub fn invocation(self, view: &View) -> Option<Invocation> {
        let (sides, [left, top]) = stage(view)?;
        let (scale, aim) = (view.scale(), view.aim());
        let run = |id: crate::CommandId, settings| {
            Some(Invocation {
                id: id.as_str().to_string(),
                settings,
            })
        };
        // By the way from where the steps before came to, not from the scale shown.
        let zoom = |to: f64| {
            if view.aims_at(to) {
                return None;
            }
            run(ZOOM_SET, json!({ "factor": to / aim }))
        };
        match self {
            NavigatorAct::Center([x, y]) => {
                // The middle of the window is shown point c: the page moves by (c - p) at the scale.
                // Along an axis where the page does not move it stays in the middle.
                let by = |moves: bool, middle: f64, origin: f64, to: f64, side: f64| {
                    f64::from(u8::from(moves)) * (middle - origin - to.clamp(0.0, side) * scale)
                };
                let ([moves_x, moves_y], [middle_x, middle_y]) = (view.moves(), view.center());
                let dx = by(moves_x, middle_x, left, x, sides[0]);
                let dy = by(moves_y, middle_y, top, y, sides[1]);
                if dx == 0.0 && dy == 0.0 {
                    return None;
                }
                run(PAN, json!({ "dx": dx, "dy": dy }))
            }
            NavigatorAct::Rect([x0, y0, x1, y1]) => {
                let x = |x: f64| left + x.clamp(0.0, sides[0]) * scale;
                let y = |y: f64| top + y.clamp(0.0, sides[1]) * scale;
                let (x0, y0, x1, y1) = (x(x0), y(y0), x(x1), y(y1));
                if x1 <= x0 && y1 <= y0 {
                    return None;
                }
                let rect = json!({ "left": x0, "top": y0, "right": x1, "bottom": y1 });
                run(ZOOM_RECT, rect)
            }
            NavigatorAct::Wheel(by) => {
                let to = view.scale_of(Zoom::Scale(aim * WHEEL_ZOOM.powf(by)))?;
                zoom(to)
            }
            NavigatorAct::Slide(to) => {
                let [low, high] = slider(view)?;
                if to <= 0.0 {
                    let fits = view.zoom() == Zoom::Fit;
                    return (!fits).then(|| run(ZOOM_FIT, json!({})))?;
                }
                zoom(low * (high / low).powf(to.min(1.0)))
            }
        }
    }
}

/// The overview of a window's page with its frame and the repeat's seams, as the core reads them:
/// the Navigator's, and a guest's panel's where it asks for one.
/// `None` without a document.
pub(crate) fn overview(session: &crate::Session, window: crate::WindowId) -> Option<Navigator> {
    let view = session.view(window)?;
    view.document()?;
    let stage = stage(view);
    let frame = stage.map(|(sides, [left, top])| {
        let (area, [moves_x, moves_y]) = (view.area(), view.moves());
        let ends = |moves: bool, origin: f64, area: f64, side: f64| {
            if moves {
                [0.0, area].map(|pixel| (pixel - origin) / view.scale())
            } else {
                [0.0, side]
            }
        };
        let [left, right] = ends(moves_x, left, area.width, sides[0]);
        let [top, bottom] = ends(moves_y, top, area.height, sides[1]);
        [left, top, right, bottom]
    });
    Some(Navigator {
        picture: view.overview().cloned(),
        paper: view.paper(),
        sides: stage.map(|(sides, _)| sides),
        askew: view.askew(),
        orientation: view.orientation(),
        frame,
        seams: session.seams(window),
        seam_places: (session.seam_places(window)).zip(stage_map(view)),
        seam_cut: (session.seam_cut(window)).zip(stage_map(view)),
    })
}

/// The zoom's limit in a window: the scale of the deepest level at its display's scale.
pub(crate) fn limit(view: &View) -> f64 {
    view.levels()[1] / view.area().scale
}

/// The Navigator section: the built-in extension `view.navigator`, a guest.
pub(crate) fn guest() -> Box<dyn ifpdf_view_extension::Guest> {
    Box::new(ifpdf_view_browse::Navigator::new())
}
