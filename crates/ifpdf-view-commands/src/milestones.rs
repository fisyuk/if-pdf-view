//! The milestones of an action: the definitions of the speed
//! test, moved here from its driver
//! (`examples/speed.rs`) so that the driver and the session's timing log compute them by one
//! code. A tracker is made at a command and updated after it; its inputs are explicit: the
//! raster of the view's page at its ppi, the visible region of that raster, and the ppi's full
//! k. The driver passes its own records, the session its own. A page's thumbnail under its first
//! pictures is not drawn for the view and is counted by none (`Session::own_pictures`).

use std::collections::HashSet;
use std::sync::{Arc, Weak};

use ifpdf_view_drawing::{ROUGH_K, Region, ViewImage, tile_cells, tile_region};

use crate::{Session, WindowId};

/// Whether a picture is of its ppi's own tiles, not a stand-in made from finer ones.
/// A rough picture is one, at k 0: it counts for
/// `first` and `screen`, never for `sharp`, the exact picture's time. Every milestone that takes a
/// picture by its ppi asks this.
pub fn own(picture: &ViewImage) -> bool {
    !picture.stand_in()
}

/// Which rule an action's milestones follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Only pictures made after the command count (a zoom, a page, an opening, layers, a turn).
    Drawn,
    /// A pan: the pictures held at the command at the same ppi count too.
    Pan,
    /// An ink change: `screen` and `sharp` at the first poll the view is on screen, `sharp` later
    /// where the picture there is a rough one; no `first`.
    Ink,
}

/// One update's inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inputs {
    /// The raster of the view's page at its ppi.
    pub raster: (u32, u32),
    /// The region of that raster the view shows.
    pub visible: Region,
    /// The k of the ppi's full pass, once a full call returned.
    pub full_k: Option<u8>,
}

/// The milestones reached, in ms from the command.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Milestones {
    /// A new picture places a visible cell not held at the command.
    pub first: Option<f64>,
    /// Every visible cell covered.
    pub screen: Option<f64>,
    /// Every visible cell covered at the full pass's k.
    pub sharp: Option<f64>,
    /// The first poll at or after `sharp` where the caller found the window quiet.
    pub settled: Option<f64>,
    pub k_screen: Option<u8>,
    pub k_sharp: Option<u8>,
    pub full_k: Option<u8>,
    /// Every visible cell was held at the command before any `first`: `first` is missing, not
    /// late.
    pub no_first: bool,
    /// The ink rule: the shown image at `screen` is not the one shown at the command.
    pub new_shown: bool,
}

/// A picture held at the command: its identity and placement, never its pixels. A `Weak` keeps
/// the identity unique (a new picture at a freed address is never taken for a held one) without
/// keeping an old screen's pixels alive.
struct Held {
    picture: Weak<ViewImage>,
    page: usize,
    ppi: u32,
    cells: Vec<(u32, u32)>,
}

/// What the pictures give at one update.
struct Coverage {
    /// A counted new picture places a visible cell not held at the command.
    first: bool,
    /// Whether any visible cell was not held at the command.
    new_cells: bool,
    /// Every visible cell covered: the least, over the cells, of the largest k covering it.
    k: Option<u8>,
}

/// The milestones of one command in one window, made at the command.
pub struct Tracker {
    rule: Rule,
    held: Vec<Held>,
    /// The shown image at the command (the ink rule).
    shown: Option<Weak<ViewImage>>,
    /// Pictures over the window's smoothing ceiling do not count ([`Tracker::within_ceiling`]).
    within_ceiling: bool,
    reached: Milestones,
}

impl Tracker {
    /// A tracker of a command about to run in `window`: the pictures the session holds now are
    /// the held ones, their cells computed once.
    pub fn new(session: &Session, window: WindowId, rule: Rule) -> Tracker {
        let held = session
            .own_pictures(window)
            .iter()
            .filter(|picture| own(picture))
            .map(|picture| Held {
                picture: Arc::downgrade(picture),
                page: picture.page,
                ppi: picture.ppi,
                cells: tile_cells(picture.region, picture.raster).unwrap_or_default(),
            })
            .collect();
        let shown = session
            .view(window)
            .and_then(|view| view.shown())
            .map(Arc::downgrade);
        Tracker {
            rule,
            held,
            shown,
            within_ceiling: false,
            reached: Milestones::default(),
        }
    }

    /// The tracker with another rule: the session knows an action's kind only after its
    /// command ran.
    pub fn with_rule(mut self, rule: Rule) -> Tracker {
        self.rule = rule;
        self
    }

    /// The tracker of a redraw from scratch: no picture counts as held before it,
    /// so `first` is its first piece over any visible cell.
    pub fn redrawn(mut self) -> Tracker {
        self.held.clear();
        self
    }

    /// The tracker of a new smoothing or of a tool that goes by samples: a picture whose k is over
    /// the window's ceiling now is of the smoothing before, though made after the command. A
    /// rough one (k 0) counts as ever.
    pub(crate) fn within_ceiling(mut self) -> Tracker {
        self.within_ceiling = true;
        self
    }

    /// The rule the tracker follows.
    pub fn rule(&self) -> Rule {
        self.rule
    }

    /// The milestones reached so far.
    pub fn milestones(&self) -> &Milestones {
        &self.reached
    }

    /// Evaluates the milestones at `now` (ms from the command). `inputs` is `None` when the
    /// caller has no raster or visible region yet; the ink rule needs none.
    pub fn update(
        &mut self,
        session: &Session,
        window: WindowId,
        now: f64,
        inputs: Option<Inputs>,
    ) {
        if self.rule == Rule::Ink {
            if self.reached.sharp.is_none() && session.on_screen(window) {
                let now_shown = session.view(window).and_then(|view| view.shown());
                if self.reached.screen.is_none() {
                    self.reached.new_shown = match (&self.shown, now_shown) {
                        (Some(before), Some(after)) => {
                            !std::ptr::eq(before.as_ptr(), Arc::as_ptr(after))
                        }
                        (None, Some(_)) => true,
                        _ => false,
                    };
                    self.reached.screen = Some(now);
                }
                if (session.view(window)).is_some_and(|view| view.shown_k() != ROUGH_K) {
                    self.reached.sharp = Some(now);
                }
            }
            return;
        }
        let Some(inputs) = inputs else {
            return;
        };
        let Some(cover) = self.coverage(session, window, inputs) else {
            return;
        };
        let reached = &mut self.reached;
        if reached.first.is_none() && cover.first {
            reached.first = Some(now);
        }
        if reached.first.is_none() && !cover.new_cells {
            reached.no_first = true;
        }
        if reached.screen.is_none()
            && let Some(k) = cover.k
        {
            reached.screen = Some(now);
            reached.k_screen = Some(k);
        }
        if reached.sharp.is_none()
            && let (Some(k), Some(full)) = (cover.k, inputs.full_k)
            && k >= full
        {
            reached.sharp = Some(now);
            reached.k_sharp = Some(k);
            reached.full_k = Some(full);
        }
    }

    /// `settled` at `now`: the first call at or after `sharp` with `quiet` (the caller's own
    /// reading: the view on screen and no job of its window running).
    pub fn settle(&mut self, now: f64, quiet: bool) {
        if self.reached.settled.is_none() && self.reached.sharp.is_some() && quiet {
            self.reached.settled = Some(now);
        }
    }

    /// The coverage of the view's visible cells at its ppi by the pictures made after the
    /// command, and, for a pan, by those held at the command at the same ppi.
    fn coverage(&self, session: &Session, window: WindowId, inputs: Inputs) -> Option<Coverage> {
        let view = session.view(window)?;
        view.document()?;
        let (page, ppi) = (view.page(), view.ppi());
        let Inputs {
            raster, visible, ..
        } = inputs;
        let cells = tile_cells(visible, raster).ok()?;
        let count_held = self.rule == Rule::Pan;
        let most = self.within_ceiling.then(|| view.ceiling());
        let at = |picture: &ViewImage| {
            own(picture)
                && picture.page == page
                && picture.ppi == ppi
                && most.is_none_or(|most| picture.k() <= most)
        };
        let was_held = |picture: &Arc<ViewImage>| {
            self.held
                .iter()
                .any(|held| std::ptr::eq(held.picture.as_ptr(), Arc::as_ptr(picture)))
        };
        let cells_of = |picture: &ViewImage| tile_cells(picture.region, picture.raster);
        let held_cells: HashSet<(u32, u32)> = self
            .held
            .iter()
            .filter(|held| held.page == page && held.ppi == ppi)
            .flat_map(|held| held.cells.iter().copied())
            .collect();
        let new: HashSet<(u32, u32)> = cells
            .iter()
            .copied()
            .filter(|cell| !held_cells.contains(cell))
            .collect();
        let pictures: Vec<Arc<ViewImage>> = session
            .own_pictures(window)
            .into_iter()
            .filter(|picture| at(picture) && (count_held || !was_held(picture)))
            .collect();
        let first = pictures
            .iter()
            .filter(|picture| !was_held(picture))
            .any(|picture| {
                cells_of(picture).is_ok_and(|placed| placed.iter().any(|c| new.contains(c)))
            });
        let k = cells
            .iter()
            .map(|&(column, row)| {
                let part = intersect(tile_region(column, row, raster), visible)?;
                pictures
                    .iter()
                    .filter(|picture| inside(picture.region, part))
                    .map(|picture| picture.k())
                    .max()
            })
            .collect::<Option<Vec<u8>>>()
            .and_then(|ks| ks.into_iter().min());
        Some(Coverage {
            first,
            new_cells: !new.is_empty(),
            k,
        })
    }
}

fn intersect(a: Region, b: Region) -> Option<Region> {
    let left = a.x.max(b.x);
    let top = a.y.max(b.y);
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    (left < right && top < bottom).then_some(Region {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

fn inside(outer: Region, inner: Region) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}
