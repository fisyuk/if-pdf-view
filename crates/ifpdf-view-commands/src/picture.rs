//! A picture an extension draws in a panel: what the
//! person does with it goes to the extension's attendant, whose answer is a command; the size of
//! its place is kept here, one for each place, for an attendant only reads the session.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use ifpdf_host::Cancel;
use ifpdf_view_document::Document;
use ifpdf_view_drawing::{
    DrawError, Drawn, Kept, Region, Render, ShownInks, Substrate, TileCache, fetch,
};
use ifpdf_view_extension::Image;

use super::schedule::{compose_tile, plates_request};
use super::{Session, WindowId};
use crate::jobs::{Job, JobError, Jobs, Wake};
use crate::view::apply;
use crate::{Button, Error, Invocation, Text};

/// A picture as a panel shows it ([`crate::Content::Picture`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PanelPicture {
    pub panel: String,
    /// The picture's own, once a panel.
    pub id: String,
    /// The image fills its place whatever its sides; none: the background alone.
    pub image: Option<Arc<Image>>,
    /// The place's height over its width in a section, 0.1 to 4.
    pub ratio: f64,
    /// What a screen reader says.
    pub name: Text,
}

/// What the person did with a picture, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureAct<'a> {
    pub window: WindowId,
    pub panel: &'a str,
    pub picture: &'a str,
    /// In the panel's own window, not in its section or drawer.
    pub own_window: bool,
    pub act: PictureDo,
    /// The image the person saw, the extension's own `Arc` handed back: of a click and of every
    /// step of a drag the one shown when the button went down, of a double click the one at its own
    /// press, the second one, of the wheel, a pinch and a size the one shown as it comes. None where
    /// none was shown at that moment, also when one has come since.
    ///
    /// The extension finds its picture by it: it keeps a [`Weak`](std::sync::Weak) of each image it
    /// has drawn, which holds no pixels, beside what the image shows, and compares the pointers
    /// (`Arc::as_ptr`, `Weak::as_ptr`). View holds every image that can still come back, so an entry
    /// whose `Weak` is dead can be forgotten: no time and no count is to be guessed.
    pub image: Option<&'a Arc<Image>>,
}

/// An act on a picture. Places in display pixels are from the picture's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PictureDo {
    /// Once placed and at each change: display pixels, the display's scale, the color the widget
    /// itself paints behind the picture. An image of other sides is stretched to the whole place,
    /// across and down apart.
    Size {
        size: [u32; 2],
        scale: f64,
        behind: [u8; 3],
    },
    /// The step since the last one, logical pixels; Shift as it was at the press.
    Drag {
        step: [f64; 2],
        /// Where the button went down, display pixels: given with the first step of a press alone,
        /// so it also says that a drag begins. That step holds the whole way from there.
        from: Option<[f64; 2]>,
        button: Button,
        shift: bool,
    },
    /// Display pixels; a press let go within 3 logical pixels.
    Click {
        at: [f64; 2],
        button: Button,
        shift: bool,
    },
    /// Display pixels.
    Double { at: [f64; 2] },
    /// Logical pixels, above 0 for the wheel turned up (what is under it moves down); the place as
    /// a share of the picture's sides.
    Wheel { by: f64, at: [f64; 2] },
    /// The factor's change, 0 for none; the place as a share of the picture's sides.
    Pinch { by: f64, at: [f64; 2] },
}

/// The size last given of a picture's place ([`PictureDo::Size`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureSize {
    pub size: [u32; 2],
    pub scale: f64,
    pub behind: [u8; 3],
    /// Of the panel's own window, not of its section or drawer.
    pub own_window: bool,
}

/// What of a window's page a picture shows ([`Session::page_picture`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PictureOf {
    /// `[x0, y0, x1, y1]` in the page's default user space, points; what is off the page is cut.
    pub area: [f64; 4],
    /// The least pixels of its longer side, 1 to [`PagePicture::LONGEST`].
    pub longest: u32,
    /// Composed as the window composes its own choice, over white: a substrate in them is not
    /// laid.
    pub inks: ShownInks,
}

/// A page's picture, or a part's.
#[derive(Clone, Debug, PartialEq)]
pub struct PagePicture {
    /// Opaque. Its longer side is `longest` pixels or up to one step of the resolution more, 1 ppi: read
    /// the sides here.
    pub image: Arc<Image>,
    /// From the page's default user space to the image's pixels, y down, 0, 0 its top left corner:
    /// `[a, b, c, d, e, f]`, x' = a x + c y + e.
    pub to_image: [f64; 6],
}

impl PagePicture {
    /// The most that can be asked of the longer side.
    pub const LONGEST: u32 = 4096;
}

/// The resolutions a page is drawn at, whole ppi.
const PPI: RangeInclusive<f64> = 1.0..=4800.0;
/// The last digits that the way through the page's device matrix leaves: a number this near a whole
/// one is that.
const WITHIN: f64 = 1e-6;

/// The page's picture refused, or failed in its job.
fn refused(reason: impl Into<String>) -> Error {
    Error::new("page.picture").arg("reason", reason.into())
}

/// The sizes given in one document window: by panel, picture and whether in the own window.
type Sizes = HashMap<(String, String, bool), PictureSize>;

/// What the session keeps for the pictures of its document windows.
#[derive(Default)]
pub(crate) struct Pictures {
    sizes: HashMap<WindowId, Sizes>,
    /// The worker each window's pictures are drawn on, begun at the first frame: a frame
    /// waits for no place in the session's pool and for no other window.
    workers: HashMap<WindowId, Jobs>,
    wake: Option<Wake>,
    collect: Option<Wake>,
}

impl Pictures {
    /// The one worker of a window's pictures.
    pub(super) fn worker(&mut self, window: WindowId) -> &Jobs {
        let (wake, collect) = (&self.wake, &self.collect);
        (self.workers.entry(window))
            .or_insert_with(|| Jobs::with_hooks(1, wake.clone(), None, collect.clone()))
    }

    /// `threads` workers for the pages in small, woken and collected as a picture's worker is.
    ///
    pub(super) fn workers(&self, threads: usize) -> Jobs {
        Jobs::with_hooks(threads, self.wake.clone(), None, self.collect.clone())
    }

    /// A document window is closed: its frames are stopped, its sizes go.
    pub(super) fn forget(&mut self, window: WindowId) {
        self.workers.remove(&window);
        self.sizes.remove(&window);
    }
}

impl Session {
    /// The shell's wake for the ends of the pictures' frames. For the workers begun after it.
    pub fn set_picture_wake(&mut self, wake: Option<Wake>) {
        self.pictures.wake = wake;
    }

    /// The shell's collect hook for the pictures' workers, as its own pool has it: a frame
    /// that ends after its window closed returns its memory. For the workers begun after it.
    pub fn set_picture_collect(&mut self, collect: Option<Wake>) {
        self.pictures.collect = collect;
    }

    /// An act on a picture given to the attendant of the extension its panel belongs to, within
    /// that extension's border; the command answered is the caller's to run in the window. A size
    /// is kept whether or not anybody hears it. Nobody is called before the attendant was told
    /// [`crate::News::On`], nor while its extension is off, cannot be used or is stopped.
    pub fn picture_act(&mut self, act: PictureAct<'_>) -> Option<Invocation> {
        if !self.windows().contains(&act.window) {
            return None;
        }
        if let PictureDo::Size {
            size,
            scale,
            behind,
        } = act.act
        {
            let kept = PictureSize {
                size,
                scale,
                behind,
                own_window: act.own_window,
            };
            let place = (
                act.panel.to_string(),
                act.picture.to_string(),
                act.own_window,
            );
            let sizes = self.pictures.sizes.entry(act.window).or_default();
            sizes.insert(place, kept);
        }
        let source = self.panel_sources.get(act.panel).copied()?;
        self.picture_attended(source, act)
    }

    /// The size last given of a picture: in the panel's own window while that is open and has given
    /// one, else in the section.
    pub fn picture_size(
        &self,
        window: WindowId,
        panel: &str,
        picture: &str,
    ) -> Option<PictureSize> {
        let own = self.picture_size_at(window, panel, picture, true);
        let own = own.filter(|_| self.panel_window(window, panel));
        own.or_else(|| self.picture_size_at(window, panel, picture, false))
    }

    /// The size last given of a picture at one of its places alone: in the panel's own window, or in
    /// its section or drawer.
    pub fn picture_size_at(
        &self,
        window: WindowId,
        panel: &str,
        picture: &str,
        own_window: bool,
    ) -> Option<PictureSize> {
        let sizes = self.pictures.sizes.get(&window)?;
        let place = (panel.to_string(), picture.to_string(), own_window);
        sizes.get(&place).copied()
    }

    /// A job that draws the page a window shows, or a part of it, as the window draws it: with its
    /// layers, its images and its smoothing, from its tiles where it has them, in the inks asked,
    /// without a treatment, a trial or marks. It takes what it needs of the session now; it runs
    /// where it is given to ([`Attending::start`](crate::Attending::start)), or within another job by
    /// [`Job::run`], and its value is a [`PagePicture`]. `page.picture` where there is nothing to draw.
    pub fn page_picture(&self, window: WindowId, of: PictureOf) -> Result<Job, Error> {
        let view = (self.view(window)).ok_or_else(|| refused("no window"))?;
        let open = (view.document()).and_then(|id| self.documents.get(&id));
        let open = open.ok_or_else(|| refused("no document"))?;
        if view.asks_nothing() {
            return Err(refused("the document still opens"));
        }
        let (Some(device), Some(size)) = (view.device(), view.size) else {
            return Err(refused("the page's boxes are not read"));
        };
        let [x0, y0, x1, y1] = of.area;
        if !(of.area.iter().all(|v| v.is_finite()) && x0 < x1 && y0 < y1) {
            return Err(refused("no area"));
        }
        if !(1..=PagePicture::LONGEST).contains(&of.longest) {
            return Err(refused(format!("a side of {} pixels", of.longest)));
        }
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|at| apply(device, at));
        let [xs, ys] = [corners.map(|[x, _]| x), corners.map(|[_, y]| y)];
        let least = |of: [f64; 4]| of.into_iter().fold(f64::INFINITY, f64::min);
        let most = |of: [f64; 4]| of.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let region = [
            least(xs).max(0.0),
            least(ys).max(0.0),
            most(xs).min(size[0]),
            most(ys).min(size[1]),
        ];
        let sides = [region[2] - region[0], region[3] - region[1]];
        if !(sides[0] > 0.0 && sides[1] > 0.0) {
            return Err(refused("no page under the area"));
        }
        let long = sides[0].max(sides[1]);
        let ppi = (f64::from(of.longest) * 72.0 / long - WITHIN).ceil();
        let ppi = ppi.clamp(*PPI.start(), *PPI.end());
        if long * ppi / 72.0 > f64::from(Image::MAX_SIDE) {
            return Err(refused("the area is too large"));
        }
        let part = Part {
            render: Arc::clone(&self.render),
            cache: self.cache.clone(),
            document: open.document.clone(),
            kept: open.kept.clone(),
            page: view.page(),
            drawn: view.drawn(),
            ceiling: view.ceiling(),
            inks: ShownInks {
                substrate: Substrate::default(),
                ..of.inks
            },
            region,
            ppi: ppi as u32,
            device,
        };
        Ok(Job::new(move |stop| {
            let cancel = Cancel::new();
            let flag = cancel.clone();
            stop.on_stop(move || flag.cancel());
            Ok(Box::new(part.draw(cancel)?))
        }))
    }

    /// The own window of a panel is closed: the sizes given in it go.
    pub(super) fn own_sizes_gone(&mut self, window: WindowId, panel: &str) {
        if let Some(sizes) = self.pictures.sizes.get_mut(&window) {
            sizes.retain(|(of, _, own), _| !(*own && of == panel));
        }
    }
}

/// The end of the job at a drawing refused: a stop, else `page.picture` with the reason.
fn failed(error: DrawError) -> JobError {
    match error {
        DrawError::Canceled => JobError::Stopped,
        error => JobError::Failed(refused(error.to_string())),
    }
}

/// A part of a page to draw, taken from the session.
struct Part {
    render: Arc<dyn Render>,
    cache: TileCache,
    document: Document,
    kept: Kept,
    page: usize,
    drawn: Drawn,
    ceiling: u8,
    inks: ShownInks,
    /// Shown points, y down: `[left, top, right, bottom]`.
    region: [f64; 4],
    ppi: u32,
    /// From user space to shown points.
    device: [f64; 6],
}

impl Part {
    /// The tiles of its region composed in its inks and laid into one image, the sides rounded outward
    /// to whole pixels.
    fn draw(&self, cancel: Cancel) -> Result<PagePicture, JobError> {
        let render = self.render.as_ref();
        let raster = render.raster(&self.document, self.page, self.ppi);
        let (width, height) = raster.map_err(failed)?;
        let k = f64::from(self.ppi) / 72.0;
        let first = |v: f64| (v * k + WITHIN).floor() as u32;
        let end = |v: f64, most: u32| ((v * k - WITHIN).ceil() as u32).min(most);
        let [left, top] = [first(self.region[0]), first(self.region[1])];
        let [right, bottom] = [end(self.region[2], width), end(self.region[3], height)];
        let area = Region {
            x: left,
            y: top,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
        };
        let row = area.width as usize * 4;
        let mut rgba = vec![255_u8; row * area.height as usize];
        let ceiling = (self.ceiling, self.ceiling);
        let (page, kept, drawn) = (self.page, &self.kept, self.drawn.clone());
        let request = plates_request(page, self.ppi, area, ceiling, kept, drawn, cancel);
        let inks = (&self.inks, &self.inks);
        for tile in fetch(&self.cache, render, &self.document, &request).map_err(failed)? {
            let composite =
                compose_tile(render, &self.document, &tile, inks).map_err(|error| match error {
                    JobError::Failed(error) => JobError::Failed(refused(error.to_string())),
                    other => other,
                })?;
            let from = composite.region;
            let [x0, x1] = [from.x.max(left), (from.x + from.width).min(right)];
            if x0 >= x1 {
                continue;
            }
            let wide = (x1 - x0) as usize * 4;
            for y in from.y.max(top)..(from.y + from.height).min(bottom) {
                let to = (y - top) as usize * row + (x0 - left) as usize * 4;
                let at = ((y - from.y) as usize * from.width as usize + (x0 - from.x) as usize) * 4;
                if let (Some(to), Some(pixels)) = (
                    rgba.get_mut(to..to + wide),
                    composite.rgba.get(at..at + wide),
                ) {
                    to.copy_from_slice(pixels);
                }
            }
        }
        let image = Image::new(area.width, area.height, Arc::new(rgba));
        let [a, b, c, d, e, f] = self.device.map(|v| v * k);
        Ok(PagePicture {
            image: image.ok_or_else(|| {
                failed(DrawError::Refused {
                    code: "draw.empty",
                    message: "no pixel under the area".to_string(),
                })
            })?,
            to_image: [a, b, c, d, e - f64::from(left), f - f64::from(top)],
        })
    }
}
