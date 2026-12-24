//! The logo of ifPDF, © 2026 Fisyuk Ilya, all rights reserved. It is not under this repository's
//! license; it may be used unchanged to refer to ifPDF.
//!
//! The family's application icon:
//! its paths and colors as they stand there, filled as vectors.

use ifpdf_view_commands::Icon;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, PaintCtx, PropertiesRef, RegisterCtx, Widget,
    WidgetId,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, BezPath, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use crate::widgets::icon::path_of;

/// The widget's side, and the picture's square.
pub(crate) const SIDE: f64 = 88.0;
const BOX: f64 = 1024.0;

const GROUND: Icon = Icon(
    "M224 0H800C949 0 1024 75 1024 224V800C1024 949 949 1024 800 1024H224C75 1024 0 949 0 800V224\
     C0 75 75 0 224 0Z",
);
const LETTERS: Icon = Icon(
    "M4 28H20V40C20 45 23 48 28 48V24C28 11 35 4 48 4H61L56 17H49C45 17 43 20 43 24V28H60L55 40H43\
     V61H28C13 61 4 54 4 41Z",
);
const DOT: Icon = Icon("M4 6H20V22H4Z");

const GROUND_COLOR: Color = Color::from_rgb8(0xd6, 0xf4, 0xa9);
const LETTERS_COLOR: Color = Color::from_rgb8(0x37, 0x25, 0x57);
const DOT_COLOR: Color = Color::from_rgb8(0x69, 0x7f, 0x26);

/// Where the letters and the dot stand on the ground.
const LETTERS_AT: (f64, f64) = (151.0, 151.0);
const LETTERS_SCALE: f64 = 11.28;

/// The logo, 88 × 88.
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
