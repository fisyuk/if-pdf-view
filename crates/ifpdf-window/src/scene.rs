//! The help's scene runner: a scene's picture
//! drawn in a session of its own, never the user's. A fresh shell with the default arrangement,
//! the asked language, the running system's platform, the least tile memory and no disk tiles
//! opens the scene's sample; the frame is laid out in a Masonry `RenderRoot` at the scene's size
//! and scale with the application's fonts; each `run` waits until the view is settled; the crop
//! and the anchors are resolved, and `imaging_vello_cpu` draws the picture. `--draw-scene`, the
//! test `scenes` and the Help window call [`draw_scene`].

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;
use std::fs::{DirBuilder, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use ifpdf_ui::look;
use ifpdf_view_commands::{
    Display, Error, Extension, Invocation, Language, Mods, PointerEvent, PointerKind, Registrar,
    SurfacePoint, TILE_MEMORY_MIB, ViewExtension, WindowId,
};
use ifpdf_view_drawing::Render;
use ifpdf_view_help::{Anchor, Callout, Crop, SAMPLE_PATH, Scene};
use masonry::app::WindowSizePolicy;
use masonry::app::{RenderRoot, RenderRootOptions, RenderRootSignal, VisualLayerKind};
use masonry::core::{ErasedAction, NewWidget, Widget, WidgetId};
use masonry::dpi::LogicalSize;
use masonry::imaging::record::{Scene as Recorded, replay_transformed};
use masonry::imaging::{PaintSink, Painter};
use masonry::kurbo::{Affine, Point, Rect};
use masonry::parley::{FontContext, LayoutContext};
use masonry::peniko::{Color, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use serde_json::Value;

use crate::callout::{Detail, Place, Target, places};
use crate::file_question;
use crate::frame::{self, FrameState, Part, Spot};
use crate::help_window::{Badge, LEAST_COLUMN, paint_badges};
use crate::menu::Platform;
use crate::renderer::Processor;
use crate::settings_window;
use crate::shell::{Input, Shell};
use crate::view;

/// The rounds of refresh and widget actions a settle may take before the scene is refused: the
/// frame's own rounds end in a few.
const ROUNDS: usize = 200;
/// The window's base color under the frame, as the application's window has it.
const BASE: Color = look::color::GROUND;
/// Between two states of a scene in their row, and the widest the row may be, logical pixels.
const GAP: f64 = 8.0;
const WIDEST: f64 = 1600.0;

/// How a scene is drawn: the interface's language and the display's scale.
#[derive(Clone, Debug)]
pub struct Look {
    pub language: Language,
    pub scale: f64,
}

/// A drawn scene: its pixels and what its callouts point at.
#[derive(Clone, Debug)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// RGBA rows of `width`, no padding, opaque.
    pub rgba: Vec<u8>,
    /// What the callouts point at, numbered from 1 in this order.
    pub callouts: Vec<Target>,
}

impl Picture {
    /// The picture as a PNG file's bytes.
    pub fn png(&self) -> Result<Vec<u8>, SceneError> {
        let size = tiny_skia::IntSize::from_wh(self.width, self.height)
            .ok_or_else(|| SceneError::Raster("an empty picture".into()))?;
        let pixmap = tiny_skia::Pixmap::from_vec(self.rgba.clone(), size)
            .ok_or_else(|| SceneError::Raster("the pixels do not fill the picture".into()))?;
        pixmap
            .encode_png()
            .map_err(|error| SceneError::Raster(error.to_string()))
    }

    /// The picture, drawn at `scale`, with the badges of its callouts painted in, as the Help window
    /// paints them over it at its full size; refused where one has no place beside its target, at
    /// that size or in the smallest Help window.
    pub(crate) fn with_badges(self, scale: f64) -> Result<Picture, SceneError> {
        if self.callouts.is_empty() {
            return Ok(self);
        }
        let places = self.places(scale, 1.0)?;
        let least = LEAST_COLUMN / (f64::from(self.width) / scale);
        self.places(scale, least.min(1.0))?;
        let image = ImageBrush::new(ImageData {
            data: self.rgba.into(),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::Alpha,
            width: self.width,
            height: self.height,
        });
        let mut scene = Recorded::new();
        {
            let (mut fonts, mut layouts) = (FontContext::new(), LayoutContext::new());
            let sink: &mut dyn PaintSink = &mut scene;
            let mut painter = Painter::new(sink);
            painter.draw_image(&image, Affine::IDENTITY);
            let badges: Vec<(Place, Badge)> = (places.into_iter().enumerate())
                .map(|(i, place)| (place, Badge::new(&mut fonts, &mut layouts, i + 1)))
                .collect();
            paint_badges(&badges, &mut painter, Affine::scale(scale));
        }
        let rgba = rasterized(&mut scene, self.width, self.height)?;
        Ok(Picture { rgba, ..self })
    }

    /// The places of its badges where the picture, drawn at `scale`, is shown at `shrink` of its
    /// logical size; refused where a callout has none on the side its scene names.
    fn places(&self, scale: f64, shrink: f64) -> Result<Vec<Place>, SceneError> {
        let detail = Detail::new(&self.rgba, self.width, self.height, scale);
        let targets: Vec<_> = self.callouts.iter().map(|each| each.at(scale)).collect();
        places(&detail, &targets, shrink).map_err(|index| {
            let side = (self.callouts.get(index).and_then(|each| each.side))
                .map_or(String::new(), |side| format!(" `{}`", side.word()));
            SceneError::Anchor {
                number: index + 1,
                why: format!(
                    "no room{side} beside its target for its badge where the picture is shown at \
                     {shrink:.2} of its size"
                ),
            }
        })
    }

    /// What the callouts point at as text, one `<n> <x0> <y0> <x1> <y1>[ <side>]` line each: what is
    /// kept beside the PNG.
    pub fn callout_lines(&self) -> String {
        let mut text = String::new();
        for (n, Target { rect, side }) in self.callouts.iter().enumerate() {
            let [x0, y0, x1, y1] = rect;
            text.push_str(&format!("{} {x0:.1} {y0:.1} {x1:.1} {y1:.1}", n + 1));
            if let Some(side) = side {
                text.push_str(&format!(" {}", side.word()));
            }
            text.push('\n');
        }
        text
    }
}

/// Why a scene was not drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum SceneError {
    /// The sample the scene names is not compiled in.
    Sample(String),
    /// The session did not start, or the sample did not open.
    Start(Error),
    /// A `run` was refused, or left the window this message.
    Command { id: String, error: Error },
    /// The view did not settle within the rounds of [`ROUNDS`].
    Unsettled,
    /// The crop is not shown.
    Crop(String),
    /// The point of the `pointer` is not in the document area.
    Pointer(f64, f64),
    /// The states of the scene make a row of this width, over [`WIDEST`].
    Wide(f64),
    /// A callout's anchor is not shown or lies outside the crop, or its badge has no place.
    Anchor { number: usize, why: String },
    /// The cancel flag was raised.
    Canceled,
    /// The rasterizer or the PNG writer refused.
    Raster(String),
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SceneError::Sample(name) => write!(f, "no sample `{name}`"),
            SceneError::Start(error) => write!(f, "the session did not start: {error}"),
            SceneError::Command { id, error } => write!(f, "`run {id}` was refused: {error}"),
            SceneError::Unsettled => write!(f, "the view did not settle"),
            SceneError::Crop(what) => write!(f, "the crop `{what}` is not shown"),
            SceneError::Pointer(x, y) => {
                write!(
                    f,
                    "`pointer {x} {y}`: the point is not in the document area"
                )
            }
            SceneError::Wide(width) => write!(
                f,
                "the states in a row are {width:.0} logical pixels wide, the limit is {WIDEST}"
            ),
            SceneError::Anchor { number, why } => write!(f, "callout {number}: {why}"),
            SceneError::Canceled => write!(f, "canceled"),
            SceneError::Raster(why) => write!(f, "the picture was not drawn: {why}"),
        }
    }
}

impl std::error::Error for SceneError {}

/// Draws `scene` in a session of its own over View's extension and `more`, by `render`, as
/// `look` says. `cancel` is read between statements, while waiting, and before rasterizing.
pub fn draw_scene(
    scene: &Scene,
    more: &[&dyn Extension],
    render: Arc<dyn Render>,
    look: &Look,
    cancel: &AtomicBool,
) -> Result<Picture, SceneError> {
    let canceled = || cancel.load(Ordering::Relaxed);
    let sample = ifpdf_view_help::sample(&scene.sample)
        .ok_or_else(|| SceneError::Sample(scene.sample.clone()))?;
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).map_err(SceneError::Start)?;
    for extension in more {
        registrar.add(*extension).map_err(SceneError::Start)?;
    }
    // No picture shows the name; a scene that does must be given the program's own.
    let mut shell = Shell::new(&crate::Identity::view().name, registrar, render, None, None)
        .map_err(SceneError::Start)?;
    let mut start = shell.session().start_arrangement().clone();
    start.language = look.language.tag().to_string();
    start.tile_memory_mib = TILE_MEMORY_MIB[0];
    start.deeper_map = false;
    shell.set_start_arrangement(start);
    shell.set_tile_folder(None);
    // The shell takes the running system's platform.
    let platform = Platform::current();
    crate::content::set_language(look.language.clone());
    let window = shell.open_window();
    let (width, height) = scene.window;
    let (root, state) = frame::frame(shell.texts(), platform, None);
    let (root, actions) = laid(root, (f64::from(width), f64::from(height)), look.scale);
    // There until the scene is drawn: a run may read it anew (the unit of a drawing).
    let file = SampleFile::write(&scene.sample, sample)
        .map_err(|why| SceneError::Start(Error::new("open.host").arg("reason", why)))?;
    let mut run = Run {
        shell,
        window,
        root,
        state,
        actions,
        platform,
    };
    run.pump(&canceled)?;
    let opened = run
        .shell
        .try_run(run.window, Invocation::open_path(&file.path_text()));
    opened.map_err(SceneError::Start)?;
    run.pump(&canceled)?;
    if let Some(view) = run.shell.session().view(run.window)
        && let Some(error) = view.message()
        && view.document().is_none()
    {
        return Err(SceneError::Start(error.clone()));
    }
    let mut states = Vec::new();
    for done in 0..=scene.runs.len() {
        if canceled() {
            return Err(SceneError::Canceled);
        }
        for _ in scene.states.iter().filter(|before| **before == done) {
            let crop = run.crop(&scene.crop)?;
            states.push(rasterize(&mut run.root, BASE, crop, look.scale)?);
        }
        let Some((id, settings)) = scene.runs.get(done) else {
            break;
        };
        // The files stay until the run has settled.
        let (settings, _files) = with_samples(settings)?;
        let invocation = Invocation {
            id: id.clone(),
            settings,
        };
        let before = run.message();
        let result = run.shell.try_run(run.window, invocation);
        result.map_err(|error| SceneError::Command {
            id: id.clone(),
            error,
        })?;
        run.pump(&canceled)?;
        // A command may answer at once and tell by the window's message alone what went wrong.
        if let Some(error) = run.message().filter(|now| before.as_ref() != Some(now)) {
            return Err(SceneError::Command {
                id: id.clone(),
                error,
            });
        }
    }
    if canceled() {
        return Err(SceneError::Canceled);
    }
    if let Some((x, y)) = scene.pointer {
        run.rest(x, y)?;
        run.pump(&canceled)?;
    }
    if !states.is_empty() {
        return in_a_row(&states, look.scale);
    }
    match scene.crop {
        Crop::Settings => return run.settings(look.scale, &canceled),
        Crop::Question => return run.question(look.scale, &canceled),
        _ => {}
    }
    let crop = run.crop(&scene.crop)?;
    let mut callouts = Vec::new();
    for (i, Callout { anchor, side }) in scene.callouts.iter().enumerate() {
        let number = i + 1;
        let target = run.anchor(anchor, crop).ok_or_else(|| SceneError::Anchor {
            number,
            why: format!("{anchor:?} is not shown"),
        })?;
        if !crop.contains(target.center()) {
            return Err(SceneError::Anchor {
                number,
                why: format!("{anchor:?} lies outside the crop"),
            });
        }
        let shown =
            (target.intersect(crop) - crop.origin().to_vec2()).scale_from_origin(look.scale);
        callouts.push(Target {
            rect: [shown.x0, shown.y0, shown.x1, shown.y1],
            side: *side,
        });
    }
    if canceled() {
        return Err(SceneError::Canceled);
    }
    let picture = rasterize(&mut run.root, BASE, crop, look.scale)?;
    Ok(Picture {
        callouts,
        ..picture
    })
}

/// The actions of a window's widgets, in their order.
type Actions = Rc<RefCell<VecDeque<(ErasedAction, WidgetId)>>>;

/// The widgets of a window of `size`, logical pixels, laid out at `scale` with the application's
/// fonts, and where their actions come.
fn laid(root: NewWidget<impl Widget>, size: (f64, f64), scale: f64) -> (RenderRoot, Actions) {
    let actions = Actions::default();
    let sink = {
        let actions = Rc::clone(&actions);
        move |signal| {
            if let RenderRootSignal::Action(action, widget) = signal {
                actions.borrow_mut().push_back((action, widget));
            }
        }
    };
    let options = RenderRootOptions {
        default_properties: Arc::new(look::properties()),
        use_system_fonts: true,
        size_policy: WindowSizePolicy::User,
        size: LogicalSize::new(size.0, size.1).to_physical(scale),
        scale_factor: scale,
        test_font: None,
    };
    (RenderRoot::new(root, sink, options), actions)
}

/// The room kept for the picture of `scene` until it is drawn, logical pixels: the size of a window
/// of its own, the scene's window in a row for its states, else the scene's window.
pub(crate) fn room(scene: &Scene) -> (f64, f64) {
    let (width, height) = (f64::from(scene.window.0), f64::from(scene.window.1));
    match scene.crop {
        Crop::Settings => settings_window::SIZE,
        Crop::Question => file_question::SIZE,
        _ if scene.states.is_empty() => (width, height),
        _ => ((width * scene.states.len() as f64).min(WIDEST), height),
    }
}

/// A scene's session while it runs.
struct Run {
    shell: Shell,
    window: WindowId,
    root: RenderRoot,
    state: FrameState,
    actions: Actions,
    platform: Platform,
}

impl Run {
    /// The application's round until settled: the session waited for, what it shows brought to
    /// the widgets, their actions given to the session, until no widget acts and no job runs.
    fn pump(&mut self, canceled: &dyn Fn() -> bool) -> Result<(), SceneError> {
        for _ in 0..ROUNDS {
            self.shell.aimed(self.window);
            if !self.shell.settle_unless(canceled) {
                return Err(SceneError::Canceled);
            }
            let _ = self.shell.take_copy();
            let texts = self.shell.texts();
            view::refresh(&mut self.root, &self.shell.shown(self.window), texts);
            let (window, state) = (self.window, &mut self.state);
            let (data, ran) = frame::to_show(
                &mut self.root,
                &mut self.shell,
                window,
                state,
                self.platform,
            );
            let texts = self.shell.texts();
            frame::refresh(&mut self.root, texts, &data, &mut self.state);
            // A layout pass lets the widgets report their sizes.
            let _ = self.root.redraw();
            let actions: Vec<_> = self.actions.borrow_mut().drain(..).collect();
            if actions.is_empty() && !ran && !self.shell.session().busy() {
                return Ok(());
            }
            for (action, widget) in actions {
                if let Some(input) = frame::input_of(&self.state, widget, action) {
                    self.shell.input(self.window, input);
                }
            }
        }
        Err(SceneError::Unsettled)
    }

    /// The Settings window as the runs left it, on a display that is the same on every computer.
    fn settings(&mut self, scale: f64, canceled: &dyn Fn() -> bool) -> Result<Picture, SceneError> {
        let (root, mut state) = settings_window::root(Instant::now());
        let display = Display {
            name: "LCD 24".to_string(),
            logical: [1920.0, 1080.0],
            reported: Some([527.0, 296.0]),
            model: None,
        };
        settings_window::set_display(&mut state, Some(display));
        let (mut root, actions) = laid(root, settings_window::SIZE, scale);
        for _ in 0..ROUNDS {
            if !self.shell.settle_unless(canceled) {
                return Err(SceneError::Canceled);
            }
            let tab = self.shell.session().settings_shown();
            settings_window::round(&mut root, &mut state, &mut self.shell);
            let _ = root.redraw();
            let acts: Vec<_> = actions.borrow_mut().drain(..).collect();
            // Another tab may bring news an attendant is yet to have.
            if acts.is_empty() && self.shell.session().settings_shown() == tab {
                let all = whole(&root);
                return rasterize(&mut root, settings_window::WINDOW, all, scale);
            }
            for (action, widget) in acts {
                let input = settings_window::act(&mut root, &mut state, widget, action);
                settings_window::into_view(&mut root, &mut state);
                if let Some(input) = input {
                    self.shell.input(self.window, input);
                }
            }
        }
        Err(SceneError::Unsettled)
    }

    /// The window that asks about the opened file; refused where nothing is asked.
    fn question(&mut self, scale: f64, canceled: &dyn Fn() -> bool) -> Result<Picture, SceneError> {
        let (root, mut state) = file_question::root(self.window);
        let (mut root, actions) = laid(root, file_question::SIZE, scale);
        for _ in 0..ROUNDS {
            if !self.shell.settle_unless(canceled) {
                return Err(SceneError::Canceled);
            }
            let question = self.shell.session_mut().file_question(self.window);
            let question = question
                .ok_or_else(|| SceneError::Crop("question: nothing is asked".to_string()))?;
            let of = (self.shell.texts(), self.shell.session().language());
            file_question::round(&mut root, &mut state, question, of);
            let _ = root.redraw();
            let acts: Vec<_> = actions.borrow_mut().drain(..).collect();
            if acts.is_empty() {
                let all = whole(&root);
                return rasterize(&mut root, crate::panel_window::WINDOW, all, scale);
            }
            for (action, widget) in acts {
                // Nobody answers here: an action is the news of a focus alone.
                let _ = file_question::act(&state, widget, &action);
                file_question::into_view(&mut root, &state);
            }
        }
        Err(SceneError::Unsettled)
    }

    /// Rests the pointer over a point of the current page, in points of its user space.
    fn rest(&mut self, x: f64, y: f64) -> Result<(), SceneError> {
        let at = (self.area_point(x, y)).ok_or(SceneError::Pointer(x, y))?;
        let moved = PointerEvent {
            kind: PointerKind::Move,
            button: None,
            mods: Mods::NONE,
            surface: SurfacePoint { x: at.x, y: at.y },
            page: None,
        };
        self.shell.input(self.window, Input::Pointer(moved));
        Ok(())
    }

    /// The point of the document area, from its corner, over a point of the current page; none
    /// outside the area.
    fn area_point(&self, x: f64, y: f64) -> Option<Point> {
        let view = self.shell.session().view(self.window)?;
        let [x, y] = view.area_point(view.shown_point(x, y)?)?;
        let area = frame::spot_rect(&self.root, &self.state, Spot::Document)?;
        let point = Point::new(x, y);
        area.size().to_rect().contains(point).then_some(point)
    }

    /// The window's last message.
    fn message(&self) -> Option<Error> {
        let view = self.shell.session().view(self.window)?;
        view.message().cloned()
    }

    /// The crop's rectangle in the window, logical pixels.
    fn crop(&self, crop: &Crop) -> Result<Rect, SceneError> {
        let whole = whole(&self.root);
        let spot = match crop {
            Crop::Window => return Ok(whole),
            Crop::Document => Spot::Document,
            Crop::Toolbar => Spot::Toolbar,
            Crop::Options => Spot::Options,
            // A section whose header is scrolled away does not say what it is.
            Crop::Section(panel) if self.target(Spot::SectionHeader(panel)).is_none() => {
                return Err(SceneError::Crop(format!("{crop:?}")));
            }
            Crop::Section(panel) => Spot::Section(panel),
            Crop::Drawer(panel) => Spot::Drawer(panel),
            Crop::Settings | Crop::Question => {
                return Err(SceneError::Crop(format!("{crop:?}")));
            }
        };
        frame::spot_rect(&self.root, &self.state, spot)
            .and_then(|rect| frame::in_sight(&self.root, self.part_of(spot), rect))
            .map(|rect| rect.intersect(whole))
            .filter(|rect| rect.area() > 0.0)
            .ok_or_else(|| SceneError::Crop(format!("{crop:?}")))
    }

    /// An anchor's rectangle in the window, logical pixels: a part's, or of no size at a page point
    /// brought through the view's transform. Of the controls that run one command it is the first in
    /// `crop`, from the top, then from the left.
    fn anchor(&self, anchor: &Anchor, crop: Rect) -> Option<Rect> {
        let spot = match anchor {
            Anchor::Button(id) => Spot::Button(id),
            Anchor::Section(panel) => Spot::SectionHeader(panel),
            Anchor::Drawer(panel) => Spot::DrawerTitle(panel),
            Anchor::Check(id) => Spot::Check(id),
            Anchor::Control(command) => {
                return frame::controls(&self.root, &self.state, command)
                    .into_iter()
                    .filter_map(|(part, whole)| self.seen(part, whole))
                    .filter(|seen| crop.contains(seen.center()))
                    .min_by(|a, b| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));
            }
            Anchor::Options => Spot::Options,
            Anchor::Status => Spot::Status,
            Anchor::Page(x, y) => {
                let area = frame::spot_rect(&self.root, &self.state, Spot::Document)?;
                let point = area.origin() + self.area_point(*x, *y)?.to_vec2();
                return Some(Rect::from_points(point, point));
            }
        };
        self.target(spot)
    }

    /// The part `spot` is in, by which it scrolls.
    fn part_of(&self, spot: Spot<'_>) -> Part {
        match part_of(spot) {
            // The drawer whole, or its title, which keeps its place.
            Part::Drawer if frame::in_parts(&self.state) => Part::Fixed,
            part => part,
        }
    }

    /// The part of `spot` in sight; none where the center of the whole is not.
    fn target(&self, spot: Spot<'_>) -> Option<Rect> {
        let whole = frame::spot_rect(&self.root, &self.state, spot)?;
        self.seen(self.part_of(spot), whole)
    }

    /// The part of `whole`, a rectangle of `part`, in sight; none where its center is not.
    fn seen(&self, part: Part, whole: Rect) -> Option<Rect> {
        let seen = frame::in_sight(&self.root, part, whole)?;
        seen.contains(whole.center()).then_some(seen)
    }
}

/// The whole of a window, logical pixels.
fn whole(root: &RenderRoot) -> Rect {
    let (size, scale) = (root.size(), root.scale_factor());
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    Rect::new(0.0, 0.0, width / scale, height / scale)
}

/// The pixels at `scale` of `crop` in the window of `root`, over the window's color `base`; no
/// callout.
fn rasterize(
    root: &mut RenderRoot,
    base: Color,
    crop: Rect,
    scale: f64,
) -> Result<Picture, SceneError> {
    let (layers, _) = root.redraw();
    let width = (crop.width() * scale).round() as u32;
    let height = (crop.height() * scale).round() as u32;
    let mut scene = Recorded::new();
    {
        let mut painter = Painter::new(&mut scene);
        let all = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        painter.fill_rect(all, base);
        let place = Affine::translate((-crop.x0 * scale, -crop.y0 * scale)) * Affine::scale(scale);
        for layer in &layers.layers {
            if let VisualLayerKind::Scene(recorded) = &layer.kind {
                replay_transformed(recorded, &mut scene, place * layer.transform);
            }
        }
    }
    Ok(Picture {
        width,
        height,
        rgba: rasterized(&mut scene, width, height)?,
        callouts: Vec::new(),
    })
}

/// The pictures of a scene's states drawn at `scale`, from left to right in a row, [`GAP`] apart,
/// their tops level, on the window's base color.
fn in_a_row(pictures: &[Picture], scale: f64) -> Result<Picture, SceneError> {
    let gap = (GAP * scale).round() as u32;
    let gaps = gap * (pictures.len() as u32).saturating_sub(1);
    let width = pictures.iter().map(|each| each.width).sum::<u32>() + gaps;
    let height = pictures.iter().map(|each| each.height).max().unwrap_or(0);
    let logical = f64::from(width) / scale;
    if logical > WIDEST {
        return Err(SceneError::Wide(logical));
    }
    let base = BASE.to_rgba8().to_u8_array();
    let mut rgba = base.repeat(width as usize * height as usize);
    let mut left = 0;
    for picture in pictures {
        let own = 4 * picture.width as usize;
        let rows = rgba.chunks_exact_mut(4 * width as usize);
        for (row, from) in rows.zip(picture.rgba.chunks_exact(own)) {
            for (to, from) in row.iter_mut().skip(left).zip(from) {
                *to = *from;
            }
        }
        left += own + 4 * gap as usize;
    }
    Ok(Picture {
        width,
        height,
        rgba,
        callouts: Vec::new(),
    })
}

/// The part of the frame `spot` is in, by which it scrolls.
fn part_of(spot: Spot<'_>) -> Part {
    match spot {
        Spot::Section(_) | Spot::SectionHeader(_) | Spot::Check(_) => Part::Sections,
        Spot::Drawer(_) | Spot::DrawerTitle(_) => Part::Drawer,
        Spot::Toolbar | Spot::Button(_) => Part::Toolbar,
        Spot::Options => Part::Options,
        Spot::Document | Spot::Status => Part::Fixed,
    }
}

/// The scene's pixels, RGBA rows of `width` with no padding.
fn rasterized(scene: &mut Recorded, width: u32, height: u32) -> Result<Vec<u8>, SceneError> {
    let mut processor = Processor::default();
    let pixels = (processor.draw(scene, width, height))
        .map_err(|error| SceneError::Raster(format!("{error:?}")))?;
    Ok(pixels.to_vec())
}

/// `settings` with the path of a sample in place of every text at the top level that names its file,
/// and those files, there until they are dropped.
fn with_samples(settings: &Value) -> Result<(Value, Vec<SampleFile>), SceneError> {
    let (mut settings, mut files) = (settings.clone(), Vec::new());
    let texts = settings.as_object_mut().into_iter();
    for text in texts.flat_map(|settings| settings.values_mut()) {
        let Some(name) = text
            .as_str()
            .and_then(|text| text.strip_prefix(SAMPLE_PATH))
        else {
            continue;
        };
        let bytes = ifpdf_view_help::sample(name);
        let bytes = bytes.ok_or_else(|| SceneError::Sample(name.to_string()))?;
        let file = SampleFile::write(name, bytes)
            .map_err(|why| SceneError::Start(Error::new("open.host").arg("reason", why)))?;
        *text = Value::String(file.path_text());
        files.push(file);
    }
    Ok((settings, files))
}

/// The sample written where the disk host can open it, removed when dropped: an opening takes
/// a path or a handle, and the samples are bytes compiled in. Its own fresh folder per draw, so
/// two draws never share a file: a random name, created anew and private to the user, never one
/// found there already (a shared temporary folder lets another user plant a folder or a link
/// under a name it can guess), and the file created anew in it.
struct SampleFile {
    folder: PathBuf,
    path: PathBuf,
}

impl SampleFile {
    /// `name` is the file's own, with its extension: an opening goes by it.
    fn write(name: &str, bytes: &[u8]) -> Result<SampleFile, String> {
        static DRAWS: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir();
        let mut tries = 0;
        loop {
            let draw = DRAWS.fetch_add(1, Ordering::Relaxed);
            let random = RandomState::new().hash_one((std::process::id(), draw, Instant::now()));
            let folder = root.join(format!("ifpdf-view-scene-{random:016x}"));
            match SampleFile::write_in(folder, name, bytes) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists && tries < 8 => tries += 1,
                written => return written.map_err(|error| error.to_string()),
            }
        }
    }

    /// The sample in `folder`, which must not exist yet: a folder, a file or a link already there
    /// is refused and left as it is.
    fn write_in(folder: PathBuf, name: &str, bytes: &[u8]) -> std::io::Result<SampleFile> {
        let builder = DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut builder = builder;
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder
        };
        builder.create(&folder)?;
        let path = folder.join(name);
        let file = SampleFile { folder, path };
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file.path)?
            .write_all(bytes)?;
        Ok(file)
    }

    fn path_text(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

impl Drop for SampleFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir(&self.folder);
    }
}

/// `--draw-scene <scene id or file> … --out <dir> [--language en|ru] [--scale <s>]`: each scene
/// drawn into `<dir>/<scene>.png` with its badges at full size, what its callouts point at into
/// `<dir>/<scene>.txt`, one line `<scene> <ms>` printed per draw. The first error ends the run with
/// its line; a callout with no place for its badge is one, at full size or in the smallest Help
/// window.
pub(crate) fn command_line(
    arguments: impl Iterator<Item = std::ffi::OsString>,
    out: &mut dyn std::io::Write,
) -> Result<(), String> {
    let mut scenes = Vec::new();
    let mut folder = None;
    let mut language = Language::ENGLISH;
    let mut scale = 1.0;
    let mut arguments = arguments.map(|argument| argument.to_string_lossy().into_owned());
    while let Some(argument) = arguments.next() {
        let mut value = |name: &str| {
            arguments
                .next()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match argument.as_str() {
            "--out" => folder = Some(PathBuf::from(value("--out")?)),
            "--language" => {
                language = match value("--language")?.as_str() {
                    "en" => Language::ENGLISH,
                    "ru" => Language::RUSSIAN,
                    other => return Err(format!("no language `{other}`: en or ru")),
                }
            }
            "--scale" => {
                let text = value("--scale")?;
                scale = text
                    .parse::<f64>()
                    .ok()
                    .filter(|scale| (0.5..=4.0).contains(scale))
                    .ok_or_else(|| format!("the scale `{text}` is not 0.5 to 4"))?;
            }
            _ => scenes.push(argument),
        }
    }
    let folder = folder.ok_or("--out <dir> is missing")?;
    if scenes.is_empty() {
        return Err("no scene named".into());
    }
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let look = Look { language, scale };
    let render: Arc<dyn Render> = Arc::new(ifpdf_view_drawing::EngineRender);
    let never = AtomicBool::new(false);
    for named in &scenes {
        let (id, text) = scene_text(named)?;
        let scene = ifpdf_view_help::parse_scene(&text)
            .map_err(|error| format!("{named}, line {}: {}", error.line, error.text))?;
        let began = Instant::now();
        let refused = |error: SceneError| format!("{named}: {error}");
        let picture = draw_scene(&scene, &[], Arc::clone(&render), &look, &never);
        let picture = picture.map_err(refused)?;
        let ms = began.elapsed().as_millis();
        let picture = picture.with_badges(scale).map_err(refused)?;
        let png = picture.png().map_err(|error| format!("{named}: {error}"))?;
        let write = |path: PathBuf, bytes: &[u8]| {
            std::fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))
        };
        write(folder.join(format!("{id}.png")), &png)?;
        write(
            folder.join(format!("{id}.txt")),
            picture.callout_lines().as_bytes(),
        )?;
        writeln!(out, "{id} {ms}").map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// A scene named on the command line: a file's text and its stem, else a scene of the help.
fn scene_text(named: &str) -> Result<(String, String), String> {
    let path = Path::new(named);
    if path.is_file() {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{named}: {error}"))?;
        let id = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| named.to_string());
        return Ok((id, text));
    }
    let help = ifpdf_view_help::Help::builtin();
    help.scene(named)
        .map(|text| (named.to_string(), text.to_string()))
        .ok_or_else(|| format!("no scene `{named}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scene's text drawn with the drawing stub, in English.
    fn drawn(text: &str, scale: f64) -> Result<Picture, SceneError> {
        let scene = ifpdf_view_help::parse_scene(text).expect("the scene parses");
        let look = Look {
            language: Language::ENGLISH,
            scale,
        };
        let render = Arc::new(crate::view::tests::Stub);
        draw_scene(&scene, &[], render, &look, &AtomicBool::new(false))
    }

    /// A run's second file: the text of its settings is the file's path, and the scene is drawn with
    /// the curve it holds; a file that is no curve leaves the window a message, and the scene is
    /// refused by the run.
    #[test]
    fn second_file() {
        let scene = |file: &str| {
            let run = format!("run flexo.curve {{\"path\":\"sample:{file}\"}}");
            drawn(
                &format!("sample label\nwindow 800 500\n{run}\ncrop window\n"),
                1.0,
            )
        };
        let picture = scene("plate.acv").expect("a curve file is read");
        assert_eq!((picture.width, picture.height), (800, 500));
        let refused = scene("label.pdf").expect_err("a page is no curve");
        let SceneError::Command { id, .. } = &refused else {
            panic!("refused otherwise: {refused}");
        };
        assert_eq!(id, "flexo.curve");
    }

    /// What a scene of `label` in a window 1100 wide shows, `rest` its crop and callouts.
    fn of_label(height: u32, rest: &str) -> Result<Picture, SceneError> {
        drawn(
            &format!("sample label\nwindow 1100 {height}\n{rest}\n"),
            1.0,
        )
    }

    /// A control is the widget that runs the command, the first of several. What is scrolled out of
    /// the side panel is no target and no crop: at the lower height the panel ends between the top of
    /// what is named and its center, which stands over the status line.
    #[test]
    fn controls() {
        let two = |crop: &str, first: &str, second: &str| {
            let rest = format!("crop {crop}\ncallout 1 {first}\ncallout 2 {second}");
            let picture = of_label(1000, &rest).unwrap_or_else(|error| panic!("{rest}: {error}"));
            [picture.callouts[0].rect, picture.callouts[1].rect]
        };
        let [control, check] = two("window", "control repeat.on", "check repeat.on");
        assert_eq!(control, check, "a switch among the checks");
        let [control, button] = two("toolbar", "control view.mirror", "button view.mirror");
        assert_eq!(control, button, "a button of the toolbar");
        let [all, visible] = two("window", "control ink.all", "control ink.visible");
        assert_eq!(visible[1], all[3], "the first ink stands under All inks");
        // A check's lines over the inks put their heading at the edge of a low panel.
        const LOW: u32 = 476;
        let under = "run check.pick {\"id\":\"view.coverage\"}";
        let callout = format!("{under}\ncrop window\ncallout 1 section view.inks");
        let cropped = format!("{under}\ncrop section view.inks");
        for (rest, low, high) in [
            (&*callout, LOW, 1000),
            (&*cropped, LOW, 1000),
            ("crop window\ncallout 1 control ink.black", 720, 800),
        ] {
            let refused = of_label(low, rest).expect_err(rest);
            assert!(
                matches!(
                    &refused,
                    SceneError::Crop(_) | SceneError::Anchor { number: 1, .. }
                ),
                "{rest}: {refused}"
            );
            of_label(high, rest).unwrap_or_else(|error| panic!("{rest}: {error}"));
        }
    }

    /// The crop and the anchor `options` are the options bar's band, `OPTIONS` high at the
    /// center column's top, not the column the bar's widget spans.
    #[test]
    fn options_is_the_bar() {
        let text = "sample label\nwindow 800 500\ncrop options\ncallout 1 options\n";
        let picture = drawn(text, 1.0).expect("the scene is drawn");
        assert_eq!(f64::from(picture.height), frame::OPTIONS);
        let [target] = picture.callouts[..] else {
            panic!("one callout: {:?}", picture.callouts);
        };
        let bar = [0.0, 0.0, f64::from(picture.width), frame::OPTIONS];
        assert_eq!((target.rect, target.side), (bar, None));
    }

    /// The states of a scene are the pictures of the scenes that end at each, from left to right, the
    /// gap between them scaled with them.
    #[test]
    fn states() {
        let mirror = "run view.mirror {}\n";
        let scene = |rest: &str| {
            let text = format!("sample label\nwindow 640 400\ncrop document\n{rest}");
            drawn(&text, 2.0).unwrap_or_else(|error| panic!("{rest}: {error}"))
        };
        let row = scene(&format!("state\n{mirror}state\n"));
        let (first, second) = (scene(""), scene(mirror));
        assert!(first.rgba != second.rgba, "the two states differ");
        let (width, gap) = (first.width as usize, 2 * GAP as usize);
        let across = 2 * width + gap;
        assert_eq!(
            (row.width as usize, row.height),
            (across, first.height),
            "two pictures of {width} and the gap"
        );
        let base = BASE.to_rgba8().to_u8_array().repeat(gap);
        let rows = (first.rgba.chunks_exact(4 * width)).zip(second.rgba.chunks_exact(4 * width));
        for (y, (line, (left, right))) in row.rgba.chunks_exact(4 * across).zip(rows).enumerate() {
            assert!(line == [left, &base[..], right].concat(), "the row {y}");
        }
    }

    /// The pointer rests over the point its statement names, before the picture is taken: the loupe of
    /// the tool shows there. The stub draws page 1 as 300 × 400 points while the label's own box is
    /// 249.4 high, so its lower edge on the screen is at y = -150.6 of user space; the point stands
    /// nearer to it than the bars over the document area are high, so a point counted from the window's
    /// corner falls off the page and opens no loupe. One off the area is refused.
    #[test]
    fn pointer() {
        let scene = |on: bool, point: &str| {
            let text = format!(
                "sample label\nwindow 640 400\nrun tool.pick {{\"id\":\"view.tape\"}}\n\
                 run tool.deeper {{\"on\":{on}}}\npointer {point}\ncrop document\n"
            );
            drawn(&text, 1.0)
        };
        let of_page = |on| scene(on, "150 -145").expect("a point of the page");
        assert!(of_page(true).rgba != of_page(false).rgba, "no loupe");
        let refused = scene(true, "150 -2000").expect_err("a point off the area");
        assert_eq!(refused, SceneError::Pointer(150.0, -2000.0), "{refused}");
    }

    /// The Settings window opens on the tab the scene's run asks for, the question about a file where
    /// one is asked; each picture is the whole window. The answer makes the drawing anew from the
    /// opened file, and nothing is asked any more.
    #[test]
    fn own_windows() {
        let scene = |sample: &str, rest: &str| {
            drawn(&format!("sample {sample}\nwindow 800 500\n{rest}\n"), 1.0)
        };
        let tab = |tab: &str| {
            let rest = format!("run app.settings {{\"tab\":\"{tab}\"}}\ncrop settings");
            scene("label", &rest).unwrap_or_else(|error| panic!("{rest}: {error}"))
        };
        let size = |picture: &Picture| (f64::from(picture.width), f64::from(picture.height));
        let (view, controls) = (tab("view"), tab("controls"));
        assert_eq!(size(&view), settings_window::SIZE);
        assert_eq!(size(&controls), settings_window::SIZE);
        assert!(view.rgba != controls.rgba, "the tab asked for");
        let question = scene("drawing.dxf", "crop question").expect("the unit is asked");
        assert_eq!(size(&question), file_question::SIZE);
        let refused = scene("label", "crop question").expect_err("nothing is asked");
        assert!(matches!(refused, SceneError::Crop(_)), "{refused}");
        let answered = "run dxf.unit {\"unit\":\"in\"}\ncrop question";
        let refused = scene("drawing.dxf", answered).expect_err("the unit is given");
        assert!(matches!(refused, SceneError::Crop(_)), "{refused}");
    }

    /// The badges at scale 2 on a gray picture of 100 by 80 logical pixels: a callout with no
    /// room on the side it names is refused by its number, one that has none in the smallest Help
    /// window alone too; beside a target in the middle the badge, its line
    /// and the dot at the line's end stand at the rule's places, in their color, and off them, across
    /// the line, is the picture's gray.
    #[test]
    fn badges() {
        let gray = [0x90, 0x90, 0x90, 0xff];
        let picture = |callouts| Picture {
            width: 200,
            height: 160,
            rgba: gray.repeat(200 * 160),
            callouts,
        };
        let middle = Target {
            rect: [90.0, 70.0, 110.0, 90.0],
            side: None,
        };
        let top = Target {
            rect: [20.0, 0.0, 40.0, 20.0],
            side: Some(ifpdf_view_help::Side::Above),
        };
        let cut = picture(vec![middle, top]).with_badges(2.0);
        let Err(SceneError::Anchor { number, why }) = cut else {
            panic!("a badge with no place is refused");
        };
        assert_eq!(number, 2, "{why}");

        let wide = Picture {
            width: 1000,
            height: 160,
            rgba: gray.repeat(1000 * 160),
            callouts: vec![Target {
                rect: [490.0, 20.0, 510.0, 40.0],
                side: Some(ifpdf_view_help::Side::Above),
            }],
        };
        wide.places(1.0, 1.0).expect("a place at full size");
        let cut = wide.with_badges(1.0);
        assert!(
            matches!(cut, Err(SceneError::Anchor { number: 1, .. })),
            "none at the least column"
        );

        let whole = picture(vec![middle]);
        let [Place { center, end }] = whole.places(2.0, 1.0).expect("a place")[..] else {
            panic!("one place");
        };
        let drawn = whole.with_badges(2.0).expect("a badge beside the middle");
        assert_eq!((drawn.width, drawn.height), (200, 160));
        let blue = crate::widgets::icon::CURRENT.to_rgba8().to_u8_array();
        let at = |point: Point| {
            let (x, y) = ((point.x * 2.0) as usize, (point.y * 2.0) as usize);
            let start = 4 * (200 * y + x);
            drawn.rgba[start..start + 4].to_vec()
        };
        let along = (end - center).normalize();
        let across = masonry::kurbo::Vec2::new(-along.y, along.x);
        let line = center + along * (Badge::REACH + 3.0);
        for (what, point, off) in [
            ("the badge", center + across * 8.0, 5.0),
            ("the line", line, 3.0),
            ("the dot", end + across * 1.5, 3.0),
        ] {
            assert_eq!(at(point), blue, "{what}");
            assert_eq!(at(point + across * off), gray, "off {what}");
        }
    }

    fn refused(written: std::io::Result<SampleFile>) -> Option<ErrorKind> {
        written.err().map(|error| error.kind())
    }

    /// A name found in the temporary folder is never written through: a folder already there,
    /// with a file of its own at the sample's name, and on Unix a link to that folder, are refused
    /// and left as they were; a fresh name is written and removed with its draw.
    #[test]
    fn sample_folder_found_is_refused() {
        let root = std::env::temp_dir().join(format!(
            "ifpdf-view-scene-test-{:016x}",
            RandomState::new().hash_one(std::process::id())
        ));
        std::fs::create_dir(&root).expect("the test's folder");
        let planted = root.join("planted");
        std::fs::create_dir(&planted).expect("a folder planted");
        std::fs::write(planted.join("label.pdf"), b"mine").expect("a file planted");
        let kept = || std::fs::read(planted.join("label.pdf")).ok();
        assert_eq!(
            refused(SampleFile::write_in(
                planted.clone(),
                "label.pdf",
                b"sample"
            )),
            Some(ErrorKind::AlreadyExists)
        );
        assert_eq!(kept().as_deref(), Some(&b"mine"[..]));
        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&planted, &link).expect("a link planted");
            assert_eq!(
                refused(SampleFile::write_in(link, "label.pdf", b"sample")),
                Some(ErrorKind::AlreadyExists)
            );
            assert_eq!(kept().as_deref(), Some(&b"mine"[..]));
        }
        let fresh = SampleFile::write_in(root.join("fresh"), "label.pdf", b"sample")
            .expect("a fresh folder is written");
        assert_eq!(
            std::fs::read(&fresh.path).ok().as_deref(),
            Some(&b"sample"[..])
        );
        drop(fresh);
        assert!(!root.join("fresh").exists());
        std::fs::remove_dir_all(&root).expect("the test's folder removed");
    }
}
