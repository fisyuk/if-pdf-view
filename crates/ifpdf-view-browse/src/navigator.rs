//! The Navigator's section, the built-in extension
//! `view.navigator`: the page in small with a frame around what the window shows, then the zoom
//! row. The picture is View's overview, placed by reference ([`Content::Navigator`], View fills it
//! in a panel); what the person does in it View turns into its commands, as on any Navigator.
//! The zoom row's place and percent come from what the window shows ([`Shows`]).

use ifpdf_view_extension::{
    Answer, Content, Declaration, Failure, Guest, PanelDecl, PanelPlace, Query, Reach, Request,
    Response, Shows, Text,
};

use crate::{about, out_of_place, shows};

/// The Navigator's id, its section's and its extension's.
pub const NAVIGATOR: &str = "view.navigator";

/// The guest: it holds nothing.
#[derive(Default)]
pub struct Navigator;

impl Navigator {
    pub fn new() -> Navigator {
        Navigator
    }
}

/// The slider's ends: the scale of Fit and the zoom's limit; `None` without Fit's scale or room
/// between them.
fn slider(shows: &Shows) -> Option<[f64; 2]> {
    let ends = [shows.fit?, shows.limit];
    (ends[1] > ends[0]).then_some(ends)
}

/// The knob's place, 0 to 1: equal steps are equal ratios.
fn place(shows: &Shows) -> f64 {
    let Some([low, high]) = slider(shows) else {
        return 0.0;
    };
    ((shows.scale / low).ln() / (high / low).ln()).clamp(0.0, 1.0)
}

/// The section: with no document, the empty view's line; else the overview, then the zoom row
/// once the page's size is known.
fn section(reach: &mut dyn Reach, window: u64) -> Result<Content, Failure> {
    let Some(shows) = shows(reach, NAVIGATOR, window)? else {
        let name = match reach.ask(Query::Name { window })? {
            Answer::Name(name) => name,
            _ => return Err(out_of_place(NAVIGATOR, "name")),
        };
        return Ok(match name {
            Some(_) => Content::List(vec![Content::Navigator]),
            None => Content::Label(Text::Key("view-empty".to_string())),
        });
    };
    let percent = format!("{}", shows.percent.round());
    Ok(Content::List(vec![
        Content::Navigator,
        Content::ZoomRow {
            at: place(&shows),
            text: Text::Message {
                key: "status-zoom".to_string(),
                args: vec![("percent".to_string(), percent)],
            },
        },
    ]))
}

impl Guest for Navigator {
    fn declare(&self) -> Declaration {
        Declaration {
            about: about(NAVIGATOR, "panel-view-navigator"),
            panels: vec![PanelDecl {
                id: NAVIGATOR.to_string(),
                place: PanelPlace::Side,
                contexts: Vec::new(),
                full_mode: false,
                title: "panel-view-navigator".to_string(),
                window: None,
            }],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        Ok(match request {
            Request::Panel { window, panel } if panel == NAVIGATOR => {
                Response::Content(Some(section(reach, window)?))
            }
            Request::Panel { .. } => Response::Content(None),
            // The news: the Navigator holds nothing.
            _ => Response::Done,
        })
    }
}
