//! A window's scene in the colors of the displays it stands on:
//! where nothing else converts to a display, [`screened`] hands the renderer the same scene with
//! every color through the display's table. The toolkit gives its renderer no word of the window it
//! draws, so [`for_window`] stands round the call that draws one. A drawing that does not go through
//! [`screened`], as a report's snapshot, has today's colors wherever it is called.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_view_drawing::work::Budget;
use ifpdf_view_drawing::{DITHER, ScreenTable};
use masonry::imaging::record::{Glyph, ValidateError};
use masonry::imaging::render::RenderSource;
use masonry::imaging::{
    BlurredRoundedRect, Brush, BrushRef, ClipRef, ContextRef, FillRef, GeometryRef, GlyphRunRef,
    GroupRef, ImageBrush, ImageRef, PaintSink, StrokeRef,
};
use masonry::kurbo::{Rect, Shape as _};
use masonry::peniko::color::{DynamicColor, Srgb};
use masonry::peniko::{Blob, Color, ImageAlphaType, ImageData, ImageFormat, WeakBlob};
use masonry_winit::app::WindowId;

/// One part of a window with one display's table; the first is the [`WHOLE`] window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Area {
    /// The left, top, right and bottom sides in the window's pixels.
    pub(crate) rect: [u32; 4],
    /// None where the colors stay today's.
    pub(crate) table: Option<Arc<ScreenTable>>,
}

/// The sides of a whole window, of any size: a window that grows is not cut before its areas are made
/// anew.
pub(crate) const WHOLE: [u32; 4] = [0, 0, u32::MAX, u32::MAX];

impl Area {
    fn rect(&self) -> Rect {
        let [left, top, right, bottom] = self.rect.map(f64::from);
        Rect::new(left, top, right, bottom)
    }

    /// Whether the draw fills with an image wholly outside the area: nothing of it is seen there.
    fn beyond(&self, draw: &FillRef<'_>) -> bool {
        if !matches!(draw.brush, BrushRef::Image(_)) {
            return false;
        }
        let bounds = match &draw.shape {
            GeometryRef::Rect(rect) => *rect,
            GeometryRef::RoundedRect(rect) => rect.rect(),
            GeometryRef::Path(path) => path.bounding_box(),
            GeometryRef::OwnedPath(path) => path.bounding_box(),
        };
        let (at, own) = (draw.transform.transform_rect_bbox(bounds), self.rect());
        at.x1 <= own.x0 || at.x0 >= own.x1 || at.y1 <= own.y0 || at.y0 >= own.y1
    }
}

/// An image and a table, by their ids.
type Key = (u64, u64);

/// An image in a display's colors, kept while its source lives and is drawn.
struct Kept {
    source: WeakBlob<u8>,
    pixels: Blob<u8>,
    /// The window's draw that last had it.
    drawn: u64,
}

/// What one window keeps between its draws.
#[derive(Default)]
struct Copies {
    draws: u64,
    of: HashMap<Key, Kept>,
}

/// What a drawing's conversion took.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Conversion {
    pub(crate) began: Instant,
    pub(crate) took: Duration,
    /// The images converted anew.
    pub(crate) bytes: usize,
}

thread_local! {
    /// The window about to be drawn, and its areas.
    static AREAS: RefCell<Option<(WindowId, Vec<Area>)>> = const { RefCell::new(None) };
    /// The table all displays share.
    static SHARED: RefCell<Option<Arc<ScreenTable>>> = const { RefCell::new(None) };
    static KEPT: RefCell<HashMap<WindowId, Copies>> = RefCell::default();
    static LAST: Cell<Option<Conversion>> = const { Cell::new(None) };
}

/// Runs `draw`, whose first drawing is of `window`, with its areas; without any that drawing has
/// today's colors.
pub(crate) fn for_window<T>(window: WindowId, areas: Vec<Area>, draw: impl FnOnce() -> T) -> T {
    /// Puts the former areas back, on a panic too.
    struct Former(Option<(WindowId, Vec<Area>)>);
    impl Drop for Former {
        fn drop(&mut self) {
            AREAS.set(self.0.take());
        }
    }
    let _former = Former(AREAS.replace(Some((window, areas))));
    draw()
}

/// The table all displays share, for a drawing no areas are set for; none where they differ.
pub(crate) fn share(table: Option<Arc<ScreenTable>>) {
    SHARED.set(table);
}

/// `window` is closed, or has no areas any more: its kept copies go.
pub(crate) fn forget(window: WindowId) {
    KEPT.with_borrow_mut(|kept| kept.remove(&window));
}

/// What the last drawing's conversion took; `None` where there was none, and once taken.
pub(crate) fn take_conversion() -> Option<Conversion> {
    LAST.take()
}

/// Runs `draw` with `source` in the colors of the areas in force, or with `source` itself. The areas
/// are taken: what else the toolkit draws in the same call, the first frames of new windows, is of
/// other windows.
pub(crate) fn screened<T>(
    source: &mut dyn RenderSource,
    draw: impl FnOnce(&mut dyn RenderSource) -> T,
) -> T {
    let (window, areas) = match AREAS.take() {
        Some((window, areas)) => (Some(window), areas),
        None => {
            let whole = |table| Area {
                rect: WHOLE,
                table: Some(table),
            };
            (
                None,
                SHARED
                    .with_borrow(Clone::clone)
                    .map(whole)
                    .into_iter()
                    .collect(),
            )
        }
    };
    if areas.iter().all(|area| area.table.is_none()) {
        return draw(source);
    }
    let began = Instant::now();
    let of = |window| KEPT.with_borrow_mut(|kept| kept.remove(&window));
    let mut copies = window.and_then(of).unwrap_or_default();
    let bytes = copies.fill(source, &areas);
    LAST.set(Some(Conversion {
        began,
        took: began.elapsed(),
        bytes,
    }));
    let drawn = draw(&mut Screened {
        source,
        areas: &areas,
        copies: &copies,
    });
    if let Some(window) = window {
        KEPT.with_borrow_mut(|kept| kept.insert(window, copies));
    }
    drawn
}

impl Copies {
    /// Another draw of the window: what `source` shows in `areas` is converted where it was not, and
    /// what is gone or was not drawn twice is dropped. The bytes converted.
    fn fill(&mut self, source: &mut dyn RenderSource, areas: &[Area]) -> usize {
        self.draws += 1;
        let mut walk = Walk {
            area: None,
            seen: HashMap::new(),
        };
        for area in areas.iter().filter(|area| area.table.is_some()) {
            walk.area = Some(area);
            source.paint_into(&mut walk);
        }
        let mut wanted = Vec::new();
        for (key, (image, table)) in walk.seen {
            match self.of.entry(key) {
                Entry::Occupied(mut kept) => kept.get_mut().drawn = self.draws,
                Entry::Vacant(_) => wanted.push((key, image, table)),
            }
        }
        self.of
            .retain(|_, kept| self.draws - kept.drawn < 2 && kept.source.upgrade().is_some());
        let mut bytes = 0;
        for (key, source, pixels) in convert(&wanted) {
            bytes += pixels.len();
            let kept = Kept {
                source,
                pixels: Blob::new(Arc::new(pixels)),
                drawn: self.draws,
            };
            self.of.insert(key, kept);
        }
        bytes
    }

    fn get(&self, image: &ImageData, table: &ScreenTable) -> Option<&Blob<u8>> {
        let kept = self.of.get(&(image.data.id(), table.id()))?;
        Some(&kept.pixels)
    }
}

/// The rows of a band, a multiple of the dither's: a piece has five.
const BAND: usize = 8 * DITHER;
/// The bytes one thread converts sooner than others start.
const FEW: usize = 4 << 17;

/// The images in the displays' colors, by the threads the budget gives. The one place that looks at an
/// image's format: RGBA of 8 bits with straight alpha is all the program has, and another one is
/// drawn as it is.
fn convert<'a>(
    wanted: &'a [(Key, ImageData, Arc<ScreenTable>)],
) -> Vec<(Key, WeakBlob<u8>, Vec<u8>)> {
    let known = |image: &ImageData| {
        let known = image.format == ImageFormat::Rgba8 && image.alpha_type == ImageAlphaType::Alpha;
        if !known {
            static SAID: Once = Once::new();
            SAID.call_once(|| {
                let (format, alpha) = (image.format, image.alpha_type);
                tracing::warn!(
                    ?format,
                    ?alpha,
                    "an image is not shown through the display's profile"
                );
            });
        }
        known && image.width > 0
    };
    let mut made: Vec<_> = (wanted.iter().filter(|(_, image, _)| known(image)))
        .map(|wanted| (wanted, vec![0; wanted.1.data.len()]))
        .collect();
    let mut bands: Vec<(&'a [u8], &mut [u8], usize, &'a ScreenTable)> = Vec::new();
    for ((_, image, table), pixels) in &mut made {
        let width = image.width as usize;
        let band = 4 * width * BAND;
        let of = image.data.data().chunks(band).zip(pixels.chunks_mut(band));
        bands.extend(of.map(|(from, to)| (from, to, width, &**table)));
    }
    let (count, bytes) = (
        bands.len(),
        bands.iter().map(|(from, ..)| from.len()).sum::<usize>(),
    );
    let bands = Mutex::new(bands.into_iter());
    let work = || {
        loop {
            let band = bands.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some((from, to, width, table)) = band else {
                break;
            };
            to.copy_from_slice(from);
            table.pixels(to, width);
        }
    };
    if bytes <= FEW {
        work();
    } else {
        let grant = Budget::process().job(count);
        std::thread::scope(|scope| {
            for _ in 1..grant.threads() {
                scope.spawn(work);
            }
            work();
        });
    }
    drop(bands);
    (made.into_iter())
        .map(|((key, image, _), pixels)| (*key, image.data.downgrade(), pixels))
        .collect()
}

/// The first walk over a scene: the images each area shows, with its table.
struct Walk<'a> {
    area: Option<&'a Area>,
    seen: HashMap<Key, (ImageData, Arc<ScreenTable>)>,
}

impl Walk<'_> {
    fn brush(&mut self, brush: &BrushRef<'_>) {
        if let BrushRef::Image(brush) = brush
            && let ImageRef::Raster(image) = brush.image
            && let Some(table) = self.area.and_then(|area| area.table.as_ref())
        {
            (self.seen.entry((image.data.id(), table.id())))
                .or_insert_with(|| (image.clone(), table.clone()));
        }
    }
}

impl PaintSink for Walk<'_> {
    fn push_clip(&mut self, _: ClipRef<'_>) {}
    fn pop_clip(&mut self) {}
    fn push_group(&mut self, _: GroupRef<'_>) {}
    fn pop_group(&mut self) {}

    fn fill(&mut self, draw: FillRef<'_>) {
        if !self.area.is_some_and(|area| area.beyond(&draw)) {
            self.brush(&draw.brush);
        }
    }

    fn stroke(&mut self, draw: StrokeRef<'_>) {
        self.brush(&draw.brush);
    }

    fn glyph_run(&mut self, draw: GlyphRunRef<'_>, _: &mut dyn Iterator<Item = Glyph>) {
        self.brush(&draw.brush);
    }

    fn blurred_rounded_rect(&mut self, _: BlurredRoundedRect) {}
}

/// A source round the window's own: the same scene for each area, in its colors.
struct Screened<'a> {
    source: &'a mut dyn RenderSource,
    areas: &'a [Area],
    copies: &'a Copies,
}

impl Screened<'_> {
    /// `paint` for each area: the first whole, the next ones over it, each cut to its rectangle.
    fn each(
        &mut self,
        sink: &mut dyn PaintSink,
        paint: impl Fn(&mut dyn RenderSource, &mut dyn PaintSink) -> Result<(), ValidateError>,
    ) -> Result<(), ValidateError> {
        for (n, area) in self.areas.iter().enumerate() {
            if n > 0 {
                sink.push_clip(ClipRef::fill(area.rect()));
            }
            let mut colored = Colored {
                sink: &mut *sink,
                area,
                copies: self.copies,
            };
            let painted = paint(&mut *self.source, &mut colored);
            if n > 0 {
                sink.pop_clip();
            }
            painted?;
        }
        Ok(())
    }
}

impl RenderSource for Screened<'_> {
    /// The scene's own check: what is changed after it are colors, and images of the same size.
    fn validate(&self) -> Result<(), ValidateError> {
        self.source.validate()
    }

    fn paint_into(&mut self, sink: &mut dyn PaintSink) {
        // This way of painting has no error to give.
        let _ = self.each(sink, |source, sink| {
            source.paint_into(sink);
            Ok(())
        });
    }

    fn paint_after_validation(&mut self, sink: &mut dyn PaintSink) -> Result<(), ValidateError> {
        self.each(sink, |source, sink| source.paint_after_validation(sink))
    }
}

/// A sink before the renderer's: every brush through the area's table.
struct Colored<'a> {
    sink: &'a mut dyn PaintSink,
    area: &'a Area,
    copies: &'a Copies,
}

/// `color` as `table` shows it, its opacity kept.
fn through(table: &ScreenTable, color: Color) -> Color {
    let [r, g, b, alpha] = color.components;
    let [r, g, b] = table.color([r, g, b]);
    Color::new([r, g, b, alpha])
}

impl Colored<'_> {
    fn brush(&self, brush: BrushRef<'_>) -> Brush {
        let Some(table) = self.area.table.as_deref() else {
            return brush.to_owned();
        };
        match brush {
            BrushRef::Solid(color) => Brush::Solid(through(table, color)),
            BrushRef::Gradient(gradient) => {
                let mut gradient = gradient.clone();
                for stop in gradient.stops.iter_mut() {
                    let color = through(table, stop.color.to_alpha_color::<Srgb>());
                    stop.color = DynamicColor::from_alpha_color(color);
                }
                Brush::Gradient(gradient)
            }
            BrushRef::Image(brush) => {
                if let ImageRef::Raster(image) = brush.image
                    && let Some(pixels) = self.copies.get(image, table)
                {
                    let data = pixels.clone();
                    let image = ImageData {
                        data,
                        ..image.clone()
                    };
                    return Brush::Image(ImageBrush::new(image).with_sampler(brush.sampler));
                }
                Brush::Image(brush.to_owned())
            }
        }
    }
}

impl PaintSink for Colored<'_> {
    fn push_context(&mut self, context: ContextRef<'_>) {
        self.sink.push_context(context);
    }

    fn pop_context(&mut self) {
        self.sink.pop_context();
    }

    fn push_clip(&mut self, clip: ClipRef<'_>) {
        self.sink.push_clip(clip);
    }

    fn pop_clip(&mut self) {
        self.sink.pop_clip();
    }

    /// View pushes no group, and so no filter or mask: handed on as it is.
    fn push_group(&mut self, group: GroupRef<'_>) {
        self.sink.push_group(group);
    }

    fn pop_group(&mut self) {
        self.sink.pop_group();
    }

    fn fill(&mut self, draw: FillRef<'_>) {
        if self.area.beyond(&draw) {
            return;
        }
        let brush = self.brush(draw.brush);
        self.sink.fill(FillRef {
            brush: brush.as_ref(),
            ..draw
        });
    }

    fn stroke(&mut self, draw: StrokeRef<'_>) {
        let brush = self.brush(draw.brush);
        self.sink.stroke(StrokeRef {
            brush: brush.as_ref(),
            ..draw
        });
    }

    fn glyph_run(&mut self, draw: GlyphRunRef<'_>, glyphs: &mut dyn Iterator<Item = Glyph>) {
        let brush = self.brush(draw.brush);
        let draw = GlyphRunRef {
            brush: brush.as_ref(),
            ..draw
        };
        self.sink.glyph_run(draw, glyphs);
    }

    fn blurred_rounded_rect(&mut self, draw: BlurredRoundedRect) {
        let color = match &self.area.table {
            Some(table) => through(table, draw.color),
            None => draw.color,
        };
        self.sink
            .blurred_rounded_rect(BlurredRoundedRect { color, ..draw });
    }
}

#[cfg(test)]
mod tests;
