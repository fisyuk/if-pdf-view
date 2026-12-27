//! The pointer over the document surface: each tool's
//! `PointerShape` shown by the system's own shape where the system has the asked picture, else
//! by our own picture, the same on every system. The look is chosen by the window's
//! `Platform`, never by the build's target, so a test sees every system's looks. The gauge's
//! slanted lines take the
//! systems' diagonal resize shapes.

use ifpdf_view_commands::{HAND_ICON, Icon, MAGNIFIER_ICON, METER_ICON, PointerShape};
use masonry::core::CursorIcon;
use masonry::kurbo::{BezPath, PathEl};
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::menu::Platform;

/// How a shape shows: the system's shape, or our picture of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    System(PointerShape),
    Ours(PointerShape),
}

impl Default for Look {
    fn default() -> Look {
        Look::System(PointerShape::Arrow)
    }
}





pub(crate) fn look(shape: PointerShape, platform: Platform) -> Look {
    match shape {
        PointerShape::Hand | PointerShape::HandClosed if platform == Platform::Windows => {
            Look::Ours(shape)
        }
        PointerShape::Lens | PointerShape::Eyedropper | PointerShape::EyedropperArea => {
            Look::Ours(shape)
        }
        _ => Look::System(shape),
    }
}

/// The icon the surface gives Masonry: the system's, or the marker `Cell` for our picture,
/// which the driver then sets (`app.rs`).
pub(crate) fn icon(look: Look) -> CursorIcon {
    match look {
        Look::Ours(_) => CursorIcon::Cell,
        Look::System(PointerShape::Hand) => CursorIcon::Grab,
        Look::System(PointerShape::HandClosed) => CursorIcon::Grabbing,
        Look::System(PointerShape::Cross) => CursorIcon::Crosshair,
        Look::System(PointerShape::Move) => CursorIcon::Move,
        Look::System(PointerShape::EdgeLevel) => CursorIcon::RowResize,
        Look::System(PointerShape::EdgeUpright) => CursorIcon::ColResize,
        Look::System(PointerShape::EdgeRising) => CursorIcon::NwseResize,
        Look::System(PointerShape::EdgeFalling) => CursorIcon::NeswResize,
        Look::System(_) => CursorIcon::Default,
    }
}

/// The picture of ours to set over the `icon` Masonry shows: the marker gives the shell's `look`,
/// which a window of a panel has none of; on Windows the hands are ours, whoever asks for them, the
/// Navigator too.
pub(crate) fn over(
    icon: CursorIcon,
    look: Option<Look>,
    platform: Platform,
) -> Option<PointerShape> {
    match (icon, look) {
        (CursorIcon::Cell, Some(Look::Ours(shape))) => Some(shape),
        (CursorIcon::Grab, _) if platform == Platform::Windows => Some(PointerShape::Hand),
        (CursorIcon::Grabbing, _) if platform == Platform::Windows => {
            Some(PointerShape::HandClosed)
        }
        _ => None,
    }
}

/// Our pictures' side in logical pixels, on every display.
const SIDE: u32 = 32;

/// Our pictures' side in pixels on a display of `scale`.
pub(crate) fn side(scale: f64) -> u16 {
    (f64::from(SIDE) * scale).round() as u16
}

/// The closed hand: the open hand's fingers folded into the palm, their knuckles in a row.
const CLOSED_HAND: Icon = Icon(
    "M8 12.5V11C8 9.5 10 9.5 10 11M10 11V10.5C10 9 12 9 12 10.5V11M12 11V10.5C12 9 14 9 14 10.5\
     V11M14 11C14 9.5 16 9.5 16 11V14C16 18 14 21 11 21C8 21 7 19.5 5 16C4.3 14.8 5.8 13.6 6.8 14.6\
     L8 15.8V12.5",
);

/// The Inkspector's pointer in its Area mode: the corners of a small frame, the first at the hot
/// spot, and an eyedropper of half the size under it on the right.
const AREA: Icon = Icon(
    "M2 5.5V2H5.5M9.5 2H13V5.5M13 8.5V12H9.5M5.5 12H2V8.5\
     M12.5 22.5L13 20.5L17.5 16M12.5 22.5L14.5 22L19 17.5M16.5 15L20 18.5M18.3 16.7L20.5 14.5\
     C21.5 13.5 23 15 22 16L19.8 18.2",
);

/// One of our pictures: `side` × `side` RGBA, not premultiplied, rows from the top; its hot spot.
pub(crate) struct Picture {
    pub side: u16,
    pub rgba: Vec<u8>,
    pub hot: (u16, u16),
}

/// The shapes we draw ourselves on some system.
pub(crate) const OURS: [PointerShape; 5] = [
    PointerShape::Hand,
    PointerShape::HandClosed,
    PointerShape::Lens,
    PointerShape::Eyedropper,
    PointerShape::EyedropperArea,
];

/// Our picture of `shape` for a display of `scale`: its icon's path scaled by 4/3, a 2 px black
/// stroke over a 4 px white one, round caps and joins, all times `scale`; the hot spot at the eyedropper's tip (3, 21), the area frame's
/// corner (2, 2), the lens's center (10, 10), the hands' palm (12, 13). `None` for a shape we
/// never draw.
pub(crate) fn picture(shape: PointerShape, scale: f64) -> Option<Picture> {
    let (icon, hot) = match shape {
        PointerShape::Hand => (HAND_ICON, (12.0, 13.0)),
        PointerShape::HandClosed => (CLOSED_HAND, (12.0, 13.0)),
        PointerShape::Lens => (MAGNIFIER_ICON, (10.0, 10.0)),
        PointerShape::Eyedropper => (METER_ICON, (3.0, 21.0)),
        PointerShape::EyedropperArea => (AREA, (2.0, 2.0)),
        _ => return None,
    };
    // The icon's square of 24 units to the picture's pixels.
    let units = SIDE as f32 * scale as f32 / 24.0;
    let side = side(scale);
    let path = BezPath::from_svg(icon.0).ok()?;
    let mut builder = PathBuilder::new();
    let at = |p: masonry::kurbo::Point| (p.x as f32 * units, p.y as f32 * units);
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(p) => {
                let (x, y) = at(p);
                builder.move_to(x, y);
            }
            PathEl::LineTo(p) => {
                let (x, y) = at(p);
                builder.line_to(x, y);
            }
            PathEl::QuadTo(a, p) => {
                let ((ax, ay), (x, y)) = (at(a), at(p));
                builder.quad_to(ax, ay, x, y);
            }
            PathEl::CurveTo(a, b, p) => {
                let ((ax, ay), (bx, by), (x, y)) = (at(a), at(b), at(p));
                builder.cubic_to(ax, ay, bx, by, x, y);
            }
            PathEl::ClosePath => builder.close(),
        }
    }
    let path = builder.finish()?;
    let mut pixmap = Pixmap::new(side.into(), side.into())?;
    for (width, gray) in [(4.0, 255), (2.0, 0)] {
        let mut paint = Paint::default();
        paint.set_color_rgba8(gray, gray, gray, 255);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: width * scale as f32,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();
    let spot = |v: f64| (v * f64::from(units)).round() as u16;
    Some(Picture {
        side,
        rgba,
        hot: (spot(hot.0), spot(hot.1)),
    })
}

#[cfg(test)]
mod tests {
    use ifpdf_view_commands::PointerShape;

    use masonry::core::CursorIcon;

    use super::{Look, OURS, over, picture};
    use crate::menu::Platform;

    /// the hands of the Navigator are ours on Windows, where winit has none, and the
    /// system's where it has them; the marker gives the shell's look on both.
    #[test]
    fn our_hands_on_windows_alone() {
        let lens = Some(Look::Ours(PointerShape::Lens));
        for platform in [Platform::Windows, Platform::Linux] {
            let own = |shape| (platform == Platform::Windows).then_some(shape);
            for look in [None, lens] {
                let over = |icon| over(icon, look, platform);
                assert_eq!(over(CursorIcon::Grab), own(PointerShape::Hand));
                assert_eq!(over(CursorIcon::Grabbing), own(PointerShape::HandClosed));
                assert_eq!(over(CursorIcon::Default), None);
                let marker = look.map(|_| PointerShape::Lens);
                assert_eq!(over(CursorIcon::Cell), marker);
            }
        }
    }

    /// our pictures are 32 logical pixels at every scale, with black and white
    /// pixels, so they show on any page; the eyedropper's hot spot lies on its solid tip, so a
    /// reading is taken where it points.
    #[test]
    fn our_pictures() {
        for (scale, side) in [(1.0, 32), (1.25, 40), (2.0, 64)] {
            for shape in OURS {
                let picture = picture(shape, scale).unwrap_or_else(|| panic!("no {shape:?}"));
                let of = format!("{shape:?} at {scale}");
                assert_eq!(picture.side, side, "{of}");
                assert_eq!(picture.rgba.len(), usize::from(side).pow(2) * 4, "{of}");
                let pixels: Vec<&[u8]> = picture.rgba.chunks(4).collect();
                let solid = |rgb: u8| pixels.iter().any(|p| **p == [rgb, rgb, rgb, 255]);
                assert!(solid(0), "{of} has black pixels");
                assert!(solid(255), "{of} has white pixels");
                let (x, y) = picture.hot;
                assert!(x < side && y < side, "{of}");
                if shape == PointerShape::Eyedropper {
                    let alpha = pixels[usize::from(y) * usize::from(side) + usize::from(x)][3];
                    assert!(alpha >= 128, "{of}: the tip at {x}, {y}: alpha {alpha}");
                }
            }
        }
    }
}
