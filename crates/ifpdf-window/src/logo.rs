//! The icon of the About window: a program's own PNG, or View's, below.
//!
//! ifPDF View's application icon, the [`Logo`], © 2026 Fisyuk Ilya, all rights reserved. It is not under this
//! repository's license; it may be used unchanged to refer to ifPDF View.
//!
//! The drawing of `icons/` (`tests/app_icon.rs`, `draw_master`): its paths and colors, filled as
//! vectors, without the margin that the icon files keep for the system.

use std::io::Cursor;

use ifpdf_view_commands::Icon;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PropertiesRef, RegisterCtx,
    Widget, WidgetId, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, BezPath, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::{Color, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use tracing::{Span, trace_span};

use crate::widgets::icon::path_of;

/// The widget's side, and the picture's square.
pub(crate) const SIDE: f64 = 88.0;
const BOX: f64 = 1024.0;

const GROUND: Icon = Icon(
    "M224 0H800C949 0 1024 75 1024 224V800C1024 949 949 1024 800 1024H224C75 1024 0 949 0 800V224\
     C0 75 75 0 224 0Z",
);
/// The outline of the eye: what is inside the lids has the ground's color again.
const LIDS: Icon = Icon("M42 512C230 58.67 794 58.67 982 512C794 965.33 230 965.33 42 512Z");
const INSIDE: Icon = Icon(
    "M133.52 512C284.91 117.33 739.09 117.33 890.48 512C739.09 906.67 284.91 906.67 133.52 512Z",
);
const LETTERS: Icon = Icon(
    "M4 28H20V40C20 45 23 48 28 48V24C28 11 35 4 48 4H61L56 17H49C45 17 43 20 43 24V28H60L55 40H43\
     V61H28C13 61 4 54 4 41Z",
);
const DOT: Icon = Icon("M4 6H20V22H4Z");

const GROUND_COLOR: Color = Color::from_rgb8(0xd6, 0xf4, 0xa9);
const LIDS_COLOR: Color = Color::from_rgb8(0x69, 0x7f, 0x26);
const LETTERS_COLOR: Color = Color::from_rgb8(0x37, 0x25, 0x57);
const DOT_COLOR: Color = Color::from_rgb8(0x69, 0x7f, 0x26);

/// Where the letters and the dot stand on the ground.
const LETTERS_AT: (f64, f64) = (268.25, 293.25);
const LETTERS_SCALE: f64 = 7.5;

/// Whose icon the About window shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// ifPDF View's own, the [`Logo`].
    View,
    /// A program's: the bytes of a PNG.
    Png(&'static [u8]),
}

/// The sides a program's PNG may have, in pixels: sharp at a display's scale of 2, and no more to
/// decode than its largest icon file.
const SIDES: std::ops::RangeInclusive<u32> = 176..=1024;

/// Why a program's icon is refused at its start, by the header of the file alone; `None`: it is not.
pub(crate) fn refused(kind: Kind) -> Option<String> {
    let Kind::Png(file) = kind else {
        return None;
    };
    // The signature, then the first chunk: its length, its name, the width and the height
    // (<https://www.w3.org/TR/png-3/#11IHDR>).
    let number = |at: usize| {
        let bytes = file.get(at..at + 4)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    };
    let named = file.starts_with(b"\x89PNG\r\n\x1a\n") && file.get(12..16) == Some(b"IHDR");
    match (named, number(16), number(20)) {
        (true, Some(width), Some(height)) if width != height => {
            Some(format!("its icon is {width} × {height} pixels, not square"))
        }
        (true, Some(side), Some(_)) if !SIDES.contains(&side) => Some(format!(
            "its icon has {side} pixels a side, not {} to {}",
            SIDES.start(),
            SIDES.end()
        )),
        (true, Some(_), Some(_)) => None,
        _ => Some("its icon is no PNG".to_string()),
    }
}

/// The widget of the icon; none for a program's file that does not decode.
pub(crate) fn widget(kind: Kind) -> Option<WidgetPod<dyn Widget>> {
    match kind {
        Kind::View => Some(NewWidget::new(Logo::new()).erased().to_pod()),
        Kind::Png(file) => match decoded(file) {
            Ok(own) => Some(NewWidget::new(own).erased().to_pod()),
            Err(error) => {
                tracing::warn!(%error, "the program's icon does not decode");
                None
            }
        },
    }
}

/// The pixels of a program's icon.
fn decoded(file: &[u8]) -> Result<Own, png::DecodingError> {
    let mut decoder = png::Decoder::new(Cursor::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let mut bytes = vec![0; reader.output_buffer_size().unwrap_or_default()];
    let info = reader.next_frame(&mut bytes)?;
    bytes.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes,
        png::ColorType::Rgb => (bytes.as_chunks::<3>().0.iter())
            .flat_map(|[r, g, b]| [*r, *g, *b, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => (bytes.as_chunks::<2>().0.iter())
            .flat_map(|[gray, a]| [*gray, *gray, *gray, *a])
            .collect(),
        // The transformation leaves no palette.
        png::ColorType::Grayscale | png::ColorType::Indexed => (bytes.iter())
            .flat_map(|gray| [*gray, *gray, *gray, 255])
            .collect(),
    };
    Ok(Own {
        side: info.width,
        rgba,
        shown: None,
    })
}

/// A program's own icon, 88 × 88.
pub(crate) struct Own {
    side: u32,
    /// Not multiplied by the alpha.
    rgba: Vec<u8>,
    /// The picture at the display's scale it was last painted for, and its side in pixels.
    shown: Option<(u32, ImageBrush)>,
}

impl Widget for Own {
    type Action = ();

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        SIDE.px()
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        // The display's own pixels, for the renderer shrinks a picture by its nearest ones alone.
        let side = ((SIDE * ctx.scale_factor()).round() as u32).clamp(1, self.side.max(1));
        if self.shown.as_ref().is_none_or(|(at, _)| *at != side) {
            let rgba = crate::renderer::shrunk(self.side, self.side, &self.rgba, side, side);
            let image = ImageBrush::new(ImageData {
                data: rgba.into(),
                format: ImageFormat::Rgba8,
                alpha_type: ImageAlphaType::Alpha,
                width: side,
                height: side,
            });
            self.shown = Some((side, image));
        }
        if let Some((side, image)) = &self.shown {
            painter.draw_image(image, Affine::scale(SIDE / f64::from(*side)));
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Own", id = id.trace())
    }
}

/// The icon, 88 × 88.
pub(crate) struct Logo {
    /// Each path at the widget's size, with its color, from the ground up.
    paths: Vec<(BezPath, Color)>,
}

impl Logo {
    pub(crate) fn new() -> Logo {
        let ground = Affine::scale(SIDE / BOX);
        let letters = ground * Affine::translate(LETTERS_AT) * Affine::scale(LETTERS_SCALE);
        let paths = [
            (GROUND, ground, GROUND_COLOR),
            (LIDS, ground, LIDS_COLOR),
            (INSIDE, ground, GROUND_COLOR),
            (LETTERS, letters, LETTERS_COLOR),
            (DOT, letters, DOT_COLOR),
        ];
        Logo {
            paths: (paths.into_iter())
                .filter_map(|(path, at, color)| Some((at * path_of(path)?, color)))
                .collect(),
        }
    }
}

impl Widget for Logo {
    type Action = ();

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        SIDE.px()
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        for (path, color) in &self.paths {
            painter.fill(path, *color).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Logo", id = id.trace())
    }
}
