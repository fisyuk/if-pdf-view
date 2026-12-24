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

use ifpdf_view_commands::{
    Error, Extension, Invocation, Language, Registrar, TILE_MEMORY_MIB, ViewExtension, WindowId,
};
use ifpdf_view_drawing::Render;
use ifpdf_view_help::{Anchor, Crop, Scene};
use masonry::app::WindowSizePolicy;
use masonry::app::{RenderRoot, RenderRootOptions, RenderRootSignal, VisualLayerKind};
use masonry::core::{ErasedAction, WidgetId};
use masonry::dpi::LogicalSize;
use masonry::imaging::record::{Scene as Recorded, replay_transformed};
use masonry::imaging::{PaintSink, Painter};
use masonry::kurbo::{Affine, Point, Rect};
use masonry::parley::{FontContext, LayoutContext};
use masonry::peniko::{Color, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use masonry::theme::default_property_set;

use crate::frame::{self, FrameState, Spot};
use crate::help_window::Badge;
use crate::menu::Platform;
use crate::renderer::Processor;
use crate::shell::Shell;
use crate::view;

/// The rounds of refresh and widget actions a settle may take before the scene is refused: the
/// frame's own rounds end in a few.
const ROUNDS: usize = 200;
/// The window's base color under the frame, as the application's window has it.
const BASE: Color = Color::from_rgb8(0x29, 0x29, 0x29);

/// How a scene is drawn: the interface's language and the display's scale.
#[derive(Clone, Debug)]
pub struct Look {
    pub language: Language,
    pub scale: f64,
}

/// A drawn scene: its pixels and its callouts' points.
#[derive(Clone, Debug)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// RGBA rows of `width`, no padding, opaque.
    pub rgba: Vec<u8>,
    /// The callouts' points in the picture's pixels, numbered from 1 in this order.
    pub callouts: Vec<[f64; 2]>,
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
    /// paints them over it; refused where the picture's edge would cut one.
    pub(crate) fn with_badges(self, scale: f64) -> Result<Picture, SceneError> {
        if self.callouts.is_empty() {
            return Ok(self);
        }
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let reach = Badge::REACH * scale;
        for (i, [x, y]) in self.callouts.iter().enumerate() {
            let edge = x.min(*y).min(width - x).min(height - y);
            if edge < reach {
                return Err(SceneError::Anchor {
                    number: i + 1,
                    why: format!(
                        "{:.1} logical pixels from the picture's edge, which cuts its badge: at \
                         least {}",
                        edge / scale,
                        Badge::REACH
                    ),
                });
            }
        }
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
            for (i, [x, y]) in self.callouts.iter().enumerate() {
                let place = Affine::translate((*x, *y)) * Affine::scale(scale);
                Badge::new(&mut fonts, &mut layouts, i + 1).paint(&mut painter, place);
            }
        }
        let rgba = rasterized(&mut scene, self.width, self.height)?;
        Ok(Picture { rgba, ..self })
    }

    /// The callouts' points as text, one `<n> <x> <y>` line each: what is kept beside the PNG.
    pub fn callout_lines(&self) -> String {
        let mut text = String::new();
        for (n, [x, y]) in self.callouts.iter().enumerate() {
            text.push_str(&format!("{} {x:.1} {y:.1}\n", n + 1));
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
    /// A `run` was refused.
    Command { id: String, error: Error },
    /// The view did not settle within the rounds of [`ROUNDS`].
    Unsettled,
    /// The crop is not shown.
    Crop(String),
    /// A callout's anchor is not shown, or lies outside the crop.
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
    let (root, state) = frame::frame(shell.texts(), platform);
    let actions = Rc::new(RefCell::new(VecDeque::new()));
    let sink = {
        let actions = Rc::clone(&actions);
        move |signal| {
            if let RenderRootSignal::Action(action, widget) = signal {
                actions.borrow_mut().push_back((action, widget));
            }
        }
    };
    let root = RenderRoot::new(
        root,
        sink,
        RenderRootOptions {
            default_properties: Arc::new(default_property_set()),
            use_system_fonts: true,
            size_policy: WindowSizePolicy::User,
            size: LogicalSize::new(f64::from(width), f64::from(height)).to_physical(look.scale),
            scale_factor: look.scale,
            test_font: None,
        },
    );
    let mut run = Run {
        shell,
        window,
        root,
        state,
        actions,
        platform,
    };
    run.pump(&canceled)?;
    {
        let file = SampleFile::write(&scene.sample, sample)
            .map_err(|why| SceneError::Start(Error::new("open.host").arg("reason", why)))?;
        let opened = run
            .shell
            .try_run(run.window, Invocation::open_path(&file.path_text()));
        opened.map_err(SceneError::Start)?;
        run.pump(&canceled)?;
    }
    if let Some(view) = run.shell.session().view(run.window)
        && let Some(error) = view.message()
        && view.document().is_none()
    {
        return Err(SceneError::Start(error.clone()));
    }
    for (id, settings) in &scene.runs {
        if canceled() {
            return Err(SceneError::Canceled);
        }
        let invocation = Invocation {
            id: id.clone(),
            settings: settings.clone(),
        };
        let result = run.shell.try_run(run.window, invocation);
        result.map_err(|error| SceneError::Command {
            id: id.clone(),
            error,
        })?;
        run.pump(&canceled)?;
    }
    if canceled() {
        return Err(SceneError::Canceled);
    }
    let crop = run.crop(&scene.crop)?;
    let mut callouts = Vec::new();
    for (i, anchor) in scene.callouts.iter().enumerate() {
        let number = i + 1;
        let point = run.anchor(anchor).ok_or_else(|| SceneError::Anchor {
            number,
            why: format!("{anchor:?} is not shown"),
        })?;
        if !crop.contains(point) {
            return Err(SceneError::Anchor {
                number,
                why: format!("{anchor:?} lies outside the crop"),
            });
        }
        callouts.push([
            (point.x - crop.x0) * look.scale,
            (point.y - crop.y0) * look.scale,
        ]);
    }
    if canceled() {
        return Err(SceneError::Canceled);
    }
    run.rasterize(crop, look.scale, callouts)
}

/// A scene's session while it runs.
struct Run {
    shell: Shell,
    window: WindowId,
    root: RenderRoot,
    state: FrameState,
    actions: Rc<RefCell<VecDeque<(ErasedAction, WidgetId)>>>,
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
            let data = self.shell.frame(self.window, self.platform);
            frame::refresh(&mut self.root, texts, &data, &mut self.state);
            // A layout pass lets the widgets report their sizes.
            let _ = self.root.redraw();
            let actions: Vec<_> = self.actions.borrow_mut().drain(..).collect();
            if actions.is_empty() && !self.shell.session().busy() {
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

    /// The crop's rectangle in the window, logical pixels.
    fn crop(&self, crop: &Crop) -> Result<Rect, SceneError> {
        let window = self.root.size();
        let scale = self.root.scale_factor();
        let (width, height) = (f64::from(window.width), f64::from(window.height));
        let whole = Rect::new(0.0, 0.0, width / scale, height / scale);
        let spot = match crop {
            Crop::Window => return Ok(whole),
            Crop::Document => Spot::Document,
            Crop::Toolbar => Spot::Toolbar,
            Crop::Options => Spot::Options,
            Crop::Section(panel) => Spot::Section(panel),
            Crop::Drawer(panel) => Spot::Drawer(panel),
        };
        frame::spot_rect(&self.root, &self.state, spot)
            .map(|rect| rect.intersect(whole))
            .filter(|rect| rect.area() > 0.0)
            .ok_or_else(|| SceneError::Crop(format!("{crop:?}")))
    }

    /// An anchor's point in the window, logical pixels: a part's center, or a page point through
    /// the view's transform.
    fn anchor(&self, anchor: &Anchor) -> Option<Point> {
        let spot = match anchor {
            Anchor::Button(id) => Spot::Button(id),
            Anchor::Section(panel) => Spot::SectionHeader(panel),
            Anchor::Drawer(panel) => Spot::DrawerTitle(panel),
            Anchor::Check(id) => Spot::Check(id),
            Anchor::Options => Spot::Options,
            Anchor::Status => Spot::Status,
            Anchor::Page(x, y) => {
                let view = self.shell.session().view(self.window)?;
                let shown = view.shown_point(*x, *y)?;
                let [ax, ay] = view.area_point(shown)?;
                let area = frame::spot_rect(&self.root, &self.state, Spot::Document)?;
                let point = Point::new(area.x0 + ax, area.y0 + ay);
                return area.contains(point).then_some(point);
            }
        };
        frame::spot_rect(&self.root, &self.state, spot).map(|rect| rect.center())
    }

    /// The crop's pixels at `scale`.
    fn rasterize(
        &mut self,
        crop: Rect,
        scale: f64,
        callouts: Vec<[f64; 2]>,
    ) -> Result<Picture, SceneError> {
        let (layers, _) = self.root.redraw();
        let width = (crop.width() * scale).round() as u32;
        let height = (crop.height() * scale).round() as u32;
        let mut scene = Recorded::new();
        {
            let mut painter = Painter::new(&mut scene);
            let all = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
            painter.fill_rect(all, BASE);
            let place =
                Affine::translate((-crop.x0 * scale, -crop.y0 * scale)) * Affine::scale(scale);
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
            callouts,
        })
    }
}

/// The scene's pixels, RGBA rows of `width` with no padding.
fn rasterized(scene: &mut Recorded, width: u32, height: u32) -> Result<Vec<u8>, SceneError> {
    let mut processor = Processor::default();
    let pixels = (processor.draw(scene, width, height))
        .map_err(|error| SceneError::Raster(format!("{error:?}")))?;
    Ok(pixels.to_vec())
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
        let path = folder.join(format!("{name}.pdf"));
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
/// drawn into `<dir>/<scene>.png`, its callouts' points into `<dir>/<scene>.txt`, one line
/// `<scene> <ms>` printed per draw. The first error ends the run with its line.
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
        let picture = draw_scene(&scene, &[], Arc::clone(&render), &look, &never)
            .map_err(|error| format!("{named}: {error}"))?;
        let ms = began.elapsed().as_millis();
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

    /// The crop and the anchor `options` are the options bar's band, `OPTIONS` high at the
    /// center column's top, not the column the bar's widget spans.
    #[test]
    fn options_is_the_bar() {
        let text = "sample label\nwindow 800 500\ncrop options\ncallout 1 options\n";
        let scene = ifpdf_view_help::parse_scene(text).expect("the scene parses");
        let look = Look {
            language: Language::new("en"),
            scale: 1.0,
        };
        let render = Arc::new(crate::view::tests::Stub);
        let picture = draw_scene(&scene, &[], render, &look, &AtomicBool::new(false))
            .expect("the scene is drawn");
        assert_eq!(f64::from(picture.height), frame::OPTIONS);
        let [[_, y]] = picture.callouts[..] else {
            panic!("one callout: {:?}", picture.callouts);
        };
        assert!((0.0..=frame::OPTIONS).contains(&y), "{y}");
    }

    /// The badges at scale 2 on a gray picture of 60 by 40 logical pixels: one the edge would cut is
    /// refused by its number; one in the middle has its color 8 logical pixels from its center, and
    /// the picture's gray 13 from it.
    #[test]
    fn badges() {
        let gray = [0x90, 0x90, 0x90, 0xff];
        let picture = |callouts| Picture {
            width: 120,
            height: 80,
            rgba: gray.repeat(120 * 80),
            callouts,
        };
        let middle = [60.0, 40.0];
        let cut = picture(vec![middle, [60.0, 10.0]]).with_badges(2.0);
        let Err(SceneError::Anchor { number, why }) = cut else {
            panic!("a badge at the edge is refused");
        };
        assert_eq!(number, 2, "{why}");
        assert!(why.starts_with("5.0 logical pixels"), "{why}");

        let drawn = (picture(vec![middle]).with_badges(2.0)).expect("a badge in the middle");
        assert_eq!((drawn.width, drawn.height), (120, 80));
        let blue = crate::widgets::icon::CURRENT.to_rgba8().to_u8_array();
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let at = |logical: i32| {
                let (x, y) = (60 + 2 * logical * dx, 40 + 2 * logical * dy);
                let start = usize::try_from(4 * (120 * y + x)).expect("in the picture");
                drawn.rgba[start..start + 4].to_vec()
            };
            assert_eq!(at(8), blue, "{dx} {dy}: the badge");
            assert_eq!(at(13), gray, "{dx} {dy}: the picture");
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
            refused(SampleFile::write_in(planted.clone(), "label", b"sample")),
            Some(ErrorKind::AlreadyExists)
        );
        assert_eq!(kept().as_deref(), Some(&b"mine"[..]));
        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&planted, &link).expect("a link planted");
            assert_eq!(
                refused(SampleFile::write_in(link, "label", b"sample")),
                Some(ErrorKind::AlreadyExists)
            );
            assert_eq!(kept().as_deref(), Some(&b"mine"[..]));
        }
        let fresh = SampleFile::write_in(root.join("fresh"), "label", b"sample")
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
