//! The live trial of a display color and of an ink's kind and
//! percent: what the picker's OK would leave,
//! shown on the whole visible document while the picker is open. Per window, in the session,
//! beside the view's inks; never a command, never in the view's `colors`, the status line, the
//! settings or a file. Its bases are composed once per opening (and again for the tiles a need
//! change adds); a move only multiplies the ink's plate over them.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use ifpdf_view_drawing::{
    Composite, Covered, InkKind, LineWeight, Look, Region, Tile, TileKey, TrialLevels, ViewImage,
    area_over, fade_over,
};

use super::comment_pass::FoldComments;
use super::schedule::Parts;
use super::{Kind, Session, WindowId};
use crate::inks::DisplayColor;
use crate::view::View;

/// The fold's planes of one tile, as the print has them while the window's tool shifts or prints:
/// covered, or the tile itself when nothing is covered.
#[derive(Debug)]
pub(crate) enum FoldPlanes {
    Tile(Arc<Tile>),
    Covered(Covered),
}

impl FoldPlanes {
    /// The tile the apply reads its planes from.
    pub fn tile(&self) -> &Tile {
        match self {
            FoldPlanes::Tile(tile) => tile,
            FoldPlanes::Covered(covered) => covered.tile(),
        }
    }

    /// The share of the substrate left uncovered per tile sample; `None`: 255.
    pub fn share(&self) -> Option<&[u8]> {
        match self {
            FoldPlanes::Tile(_) => None,
            FoldPlanes::Covered(covered) => covered.share(),
        }
    }
}

/// The base of a tile's ground, a pixel of its own: what the move lays it with
/// is the tile's.
#[derive(Debug)]
pub(crate) struct GroundBase {
    pub base: Composite<u16>,
    pub planes: FoldPlanes,
    pub levels: Option<TrialLevels>,
}

/// What a base job keeps of one tile for the apply: the fold's planes and, with a marking, the
/// tile's mask, of the tile's own planes, never the covered ones, and its look; with
/// a mode's outlines the artwork's fading and their mask, none for a refused
/// query; with an extension's areas their layer and fading.
#[derive(Debug)]
pub(crate) struct Fold {
    pub planes: FoldPlanes,
    /// The levels over the base in the Simulation mode, where the tile has them.
    pub levels: Option<TrialLevels>,
    /// The bases of the ground of a tile with lines, in the order of `Tile::grounds`.
    pub grounds: Vec<GroundBase>,
    /// The layers of the page's comments over it.
    pub comments: Option<FoldComments>,
    pub marked: Option<(Vec<u8>, Look)>,
    pub areas: Option<FoldAreas>,
    /// The mask of the layout's faults and their look, where the tile has any.
    pub faults: Option<(Vec<u8>, Look)>,
    pub fade: Option<u8>,
    pub outlines: Option<Vec<u8>>,
    /// The weight of lines the tile was asked with, by which its lines are mixed.
    pub weight: LineWeight,
}

/// An extension's areas over one tile: how much of the
/// artwork stays, and the layer of `area_layer`, none where no area is. No color under them has a
/// part in it, so the composite job and a trial's apply lay it alike.
#[derive(Debug)]
pub(crate) struct FoldAreas {
    pub artwork: u8,
    pub layer: Option<Vec<u8>>,
}

impl FoldAreas {
    /// Fades the artwork of `region` in `rgba`, rows of `width` pixels whose top left is `origin`,
    /// and lays the areas over it.
    pub fn lay(&self, region: Region, rgba: &mut [u8], origin: (u32, u32), width: u32) {
        fade_over(region, self.artwork, rgba, origin, width);
        if let Some(layer) = &self.layer {
            area_over(region, layer, rgba, origin, width);
        }
    }
}

/// A window's trial.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trial {
    /// The ink tried.
    pub ink: String,
    /// The newest color tried; `None` until the first change.
    pub color: Option<DisplayColor>,
    /// The kind and the opacity tried.
    pub value: Option<(InkKind, u8)>,
    /// The bases by tile, at the view's composite and trial generations.
    pub bases: HashMap<TileKey, Arc<Composite<u16>>>,
    /// The fold's planes by tile, covered by the full shown list, and the tile's mask
    /// of the marked places, for the apply.
    pub folds: HashMap<TileKey, Arc<Fold>>,
    /// The bases of a trial that leaves the ink no color: of all the inks, this one uncolored.
    pub owns: HashMap<TileKey, Arc<Composite<u16>>>,
    /// What the apply takes of a tile over `owns`: their levels hold the ink, those of `bases`
    /// do not.
    pub own_folds: HashMap<TileKey, Arc<Fold>>,
    /// The trial's image not shown, drawn into by the next apply.
    pub spare: Option<ViewImage>,
    /// An apply job is in flight.
    pub applying: bool,
    /// The time of the last base job.
    pub base_time: Option<Duration>,
}

impl Session {
    /// The picker of `ink` opened: the trial starts under a new trial generation, and its base
    /// job starts at the next `poll`.
    pub fn trial_start(&mut self, window: WindowId, ink: &str) {
        self.end_trial_jobs(window);
        if let Some(view) = self.views.get_mut(&window)
            && view.document.is_some()
        {
            view.trial_generation += 1;
            view.trial = Some(Trial {
                ink: ink.to_string(),
                ..Trial::default()
            });
        }
    }

    /// A change in the picker: the color OK would set now.
    pub fn trial_color(&mut self, window: WindowId, color: DisplayColor) {
        if let Some(view) = self.views.get_mut(&window)
            && let Some(trial) = &mut view.trial
        {
            trial.color = Some(color);
            super::resume(view);
        }
    }

    /// The kind and the opacity OK would leave the ink in the picker, none while they are the ones
    /// in force. Whether what is tried is another than before: the window's treatment may keep the
    /// kind from the page ([`View::may_try`]), so the picker says it again at every refresh. The
    /// bases of one Semi-opaque number serve every other; any other change begins the trial's
    /// bases anew, for a kind changes what covers what, and two kinds may look alike.
    pub fn trial_value(&mut self, window: WindowId, asked: Option<(InkKind, u8)>) -> bool {
        let Some(view) = self.views.get(&window) else {
            return false;
        };
        let Some(trial) = &view.trial else {
            return false;
        };
        let value = asked.filter(|(kind, _)| view.may_try(&trial.ink, *kind));
        let before = trial.value;
        if value == before {
            return false;
        }
        let number = |value: Option<(InkKind, u8)>| matches!(value, Some((InkKind::Opaque, opacity)) if opacity < u8::MAX);
        let anew = !(number(before) && number(value));
        if anew {
            self.end_trial_jobs(window);
        }
        if let Some(view) = self.views.get_mut(&window)
            && let Some(trial) = &mut view.trial
        {
            trial.value = value;
            if anew {
                trial.bases.clear();
                trial.folds.clear();
                trial.owns.clear();
                trial.own_folds.clear();
                view.trial_generation += 1;
            }
            super::resume(view);
        }
        true
    }

    /// Cancel, or after OK's command: the trial ends. The kept composites, when of the current
    /// composite generation and covering the need, make the view's image at once; else the trial's
    /// image stays until its replacement is complete.
    pub fn trial_end(&mut self, window: WindowId) {
        self.end_trial_jobs(window);
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.trial.take().is_none() {
            return;
        }
        view.trial_generation += 1;
        let Some(held) = Session::shown_pass(view) else {
            return;
        };
        let k = held.k();
        let parts = Session::held_now(view).map(|held| Parts::of(view, held));
        let complete =
            held.complete() && (parts.as_ref()).is_some_and(|parts| parts.done(&view.composites));
        if !complete {
            return;
        }
        let key = super::schedule::ShownKey {
            page: held.need.page,
            ppi: held.need.ppi,
            weight: held.need.drawn.lines,
            field: held.need.field,
            region: view.imaged(held),
            k,
            what: super::schedule::What::Shown(view.composite_generation),
            inks: view.ink_generation,
            tilt: held.need.drawn.tilt,
        };
        if view.shown_key.as_ref() == Some(&key) {
            return;
        }
        let image = ViewImage::new(key.page, key.ppi, held.need.field, key.region);
        let mut image = image.at(key.tilt);
        for cell in parts.iter().flat_map(Parts::shown) {
            if let Some(composite) = view.composites.get(&cell.key) {
                image.place(composite);
            }
        }
        let quick = held.quick;
        if view
            .partial
            .as_ref()
            .is_some_and(|partial| partial.need.same(&held.need))
        {
            view.partial = None;
        }
        view.shown_quick = quick;
        view.shown_k = key.k;
        view.shown_key = Some(key);
        view.shown_treatment = view.treatment.clone();
        view.shown = Some(Arc::new(image));
    }

    /// Whether every held tile of the window's need has its trial base (`tile_time --trial`),
    /// and the base job's time.
    pub fn trial_ready(&self, window: WindowId) -> Option<Option<Duration>> {
        let view = self.views.get(&window)?;
        let trial = view.trial.as_ref()?;
        let held = view.held.as_ref()?;
        Parts::of(view, held)
            .done(&trial.bases)
            .then_some(trial.base_time)
    }

    /// The window's trial: the ink and the newest color.
    pub fn trial(&self, window: WindowId) -> Option<(&str, Option<&DisplayColor>)> {
        let trial = self.views.get(&window)?.trial.as_ref()?;
        Some((trial.ink.as_str(), trial.color.as_ref()))
    }

    /// The kind and the opacity the window tries.
    pub fn tried_value(&self, window: WindowId) -> Option<(InkKind, u8)> {
        self.views.get(&window)?.trial.as_ref()?.value
    }

    /// Cancels the window's trial jobs in flight: a base job is stopped, an apply is dropped at
    /// `poll` by its trial generation.
    fn end_trial_jobs(&mut self, window: WindowId) {
        let Some(view) = self.views.get_mut(&window) else {
            return;
        };
        if view.trial.is_none() {
            return;
        }
        let trial_generation = view.trial_generation;
        let mut stopped = false;
        for job in &self.running {
            if job.window == window && job.kind == Kind::Composite && job.trial == trial_generation
            {
                job.handle.stop();
                stopped = true;
            }
        }
        if stopped {
            view.composing = None;
        }
    }
}

/// Ends a view's trial without its jobs: an opening or a closed document.
pub(crate) fn drop_trial(view: &mut View) {
    if view.trial.take().is_some() {
        view.trial_generation += 1;
    }
}
