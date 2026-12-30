//! The Magnifier, the built-in extension `view.magnifier`: a left drag zooms to its
//! rectangle (`view.zoom.rect`), a left click zooms in one step about the press and a right click
//! out (`view.zoom.set`); the wheel is View's, the Hand's, as it is every tool's. Its zoom is View's
//! zoom commands; it keeps per window the press (its surface point and button) and the pointer's
//! last surface point, and changes nothing but by an invocation.

use std::collections::HashMap;

use ifpdf_view_extension::{
    Aim, Chord, Content, Declaration, Failure, Guest, Icon, Invocation, Mark, Mods, PointerButton,
    PointerEvent, PointerKind, PointerShape, Reach, Reply, Request, Response, Shape, Shows, Space,
    Style, Text, ToolDecl, ToolbarPlace,
};
use serde_json::json;

use crate::{about, shows};

/// The Magnifier's id, its tool's and its extension's.
pub const MAGNIFIER: &str = "view.magnifier";

/// The Magnifier's icon: the zoom buttons' lens and handle with nothing inside (View's pointer
/// over the document shows it too, its shape `Lens`).
pub const MAGNIFIER_ICON: &str =
    "M10 3C14 3 17 6 17 10C17 14 14 17 10 17C6 17 3 14 3 10C3 6 6 3 10 3ZM15 15L21 21";

/// The toolbar's group of what moves about the document, View's first.
pub const NAVIGATE: u16 = 1;

/// A release within this many logical pixels of the press on both axes is a click, and before that
/// no rectangle is drawn: a toolkit's default distance for the start of a drag.
/// View's other tools take 3, where a short line is meant; a rectangle that small
/// would zoom about a hundred times.
const CLICK: f64 = 10.0;

/// The zoom of a click: by this factor, a right click's by 1 over it. View goes on from where its own
/// steps came to, so that a click there and back is the same zoom again.
const FACTOR: f64 = 2.0;

const ZOOM_FIT: &str = "view.zoom.fit";
const ZOOM_SET: &str = "view.zoom.set";
const ZOOM_RECT: &str = "view.zoom.rect";

/// A window's Magnifier: the press and the last point of the pointer.
#[derive(Clone, Copy, Default)]
struct Window {
    press: Option<([f64; 2], PointerButton)>,
    last: [f64; 2],
}

/// The guest: its windows by number, each dropped as it closes.
#[derive(Default)]
pub struct Magnifier {
    windows: HashMap<u64, Window>,
}

impl Magnifier {
    pub fn new() -> Magnifier {
        Magnifier::default()
    }
}

fn invocation(id: &str, settings: serde_json::Value) -> Reply {
    Reply::Run(Invocation {
        id: id.to_string(),
        settings,
    })
}

/// The rectangle from the press to `to`, both clamped to the area, its corners in order:
/// `[left, top, right, bottom]`.
fn rectangle(press: [f64; 2], to: [f64; 2], area: [f64; 2]) -> [f64; 4] {
    let clamp = |p: [f64; 2]| [p[0].clamp(0.0, area[0]), p[1].clamp(0.0, area[1])];
    let (a, b) = (clamp(press), clamp(to));
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[0].max(b[0]),
        a[1].max(b[1]),
    ]
}

/// A release within `CLICK` of the press on both axes.
fn click(press: [f64; 2], at: [f64; 2]) -> bool {
    (at[0] - press[0]).abs() <= CLICK && (at[1] - press[1]).abs() <= CLICK
}

impl Window {
    fn pointer(&mut self, shows: Option<&Shows>, e: &PointerEvent) -> Reply {
        let at = e.surface;
        match e.kind {
            // The proxy gives an ignored wheel to View's, the Hand's.
            PointerKind::Wheel { .. } => Reply::Ignored,
            PointerKind::Down => {
                let button = match e.button {
                    Some(button @ (PointerButton::Primary | PointerButton::Secondary)) => button,
                    _ => return Reply::Ignored,
                };
                if self.press.is_some() || shows.is_none() {
                    return Reply::Ignored;
                }
                self.press = Some((at, button));
                self.last = at;
                Reply::Handled
            }
            PointerKind::Move if self.press.is_some() => {
                self.last = at;
                Reply::Handled
            }
            PointerKind::Up => {
                let Some((press, button)) = self.press.filter(|(_, b)| e.button == Some(*b)) else {
                    return Reply::Ignored;
                };
                self.press = None;
                let Some(shows) = shows else {
                    return Reply::Handled;
                };
                let zoom = |factor: f64| {
                    invocation(
                        ZOOM_SET,
                        json!({ "factor": factor, "at": { "x": press[0], "y": press[1] } }),
                    )
                };
                match button {
                    PointerButton::Secondary => zoom(1.0 / FACTOR),
                    _ if click(press, at) => zoom(FACTOR),
                    _ => {
                        let [left, top, right, bottom] = rectangle(press, at, shows.area);
                        invocation(
                            ZOOM_RECT,
                            json!({ "left": left, "top": top, "right": right, "bottom": bottom }),
                        )
                    }
                }
            }
            PointerKind::Leave if self.press.take().is_some() => Reply::Handled,
            _ => Reply::Ignored,
        }
    }

    /// During a left press past `CLICK` on either axis: the rectangle from the press to the
    /// pointer, clamped to the area.
    fn overlay(&self, shows: Option<&Shows>) -> Vec<Mark> {
        let (Some((press, PointerButton::Primary)), Some(shows)) = (self.press, shows) else {
            return Vec::new();
        };
        if click(press, self.last) {
            return Vec::new();
        }
        let [left, top, right, bottom] = rectangle(press, self.last, shows.area);
        vec![Mark {
            space: Space::Surface,
            shape: Shape::Rectangle {
                left,
                bottom,
                right,
                top,
            },
            style: Style::Selection,
        }]
    }
}

impl Guest for Magnifier {
    fn declare(&self) -> Declaration {
        Declaration {
            about: about(MAGNIFIER, "tool-view-magnifier"),
            tools: vec![ToolDecl {
                id: MAGNIFIER.to_string(),
                chord: Some(Chord {
                    mods: Mods::default(),
                    key: "Z".to_string(),
                }),
                icon: Icon(MAGNIFIER_ICON.to_string()),
                toolbar: Some(ToolbarPlace {
                    group: NAVIGATE,
                    order: 1,
                    apart: false,
                    yields: 0,
                }),
                shape: PointerShape::Lens,
                aim: false,
                twice: Some(Invocation {
                    id: ZOOM_FIT.to_string(),
                    settings: json!({}),
                }),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        Ok(match request {
            Request::Pointer { window, event, .. } => {
                let shows = shows(reach, MAGNIFIER, window)?;
                let state = self.windows.entry(window).or_default();
                Response::Reply(state.pointer(shows.as_ref(), &event))
            }
            Request::Key { window, event, .. } => {
                let state = self.windows.entry(window).or_default();
                let dropped = event.key == "Escape" && state.press.take().is_some();
                Response::Reply(if dropped {
                    Reply::Handled
                } else {
                    Reply::Ignored
                })
            }
            Request::Overlay { window, .. } => {
                let Some(state) = self.windows.get(&window).copied() else {
                    return Ok(Response::Marks(Vec::new()));
                };
                let shows = shows(reach, MAGNIFIER, window)?;
                Response::Marks(state.overlay(shows.as_ref()))
            }
            Request::Options { .. } => Response::Content(Some(Content::Label(Text::Key(
                "magnifier-hint".to_string(),
            )))),
            Request::Shape { .. } => Response::Shape(PointerShape::Lens),
            Request::Aim { .. } => Response::Aim(Aim::Away),
            // It finds nothing and keeps no box over the document.
            Request::Tags { .. } => Response::Tags(Vec::new()),
            Request::Popup { .. } => Response::Popup(None),
            Request::Menu { .. } => Response::Menu(None),
            Request::Closed { window } => {
                self.windows.remove(&window);
                Response::Done
            }
            // The news and the requests of what the Magnifier does not hold: nothing to do.
            _ => Response::Done,
        })
    }
}
