//! The sizes of the page boxes at their frames: while the frames are shown and the
//! pointer is at a line of one, the document surface paints a row of labels at the bottom left
//! inside the outermost frame, a label per drawn box: a plate of the box's color with its name,
//! joined to a dark plate with its size. They are paint alone, no widget, so that every press, the
//! wheel and the pointer's look go to the page under them.

use masonry::core::{BrushIndex, StyleProperty, StyleSet, render_text};
use masonry::imaging::Painter;
use masonry::kurbo::{
    Affine, Line, ParamCurveNearest as _, Point, Rect, RoundedRect, Size, Stroke,
};
use masonry::parley::{FontContext, FontWeight, Layout, LayoutContext};
use masonry::peniko::Color;
use masonry::theme;

use ifpdf_view_commands::BOX_COLORS;

use crate::widgets::elided::lay_text;

/// The logical pixels from a frame's line within which the pointer is at it.
const REACH: f64 = 6.0;
/// The logical pixels between the row and the frame's lines, or the edges of the visible area.
const ROOM: f64 = 6.0;
/// Between the labels of a line, and between the lines.
const GAP: f64 = 4.0;
/// A plate's room beside its text: at the sides of the name, of the size, above and below.
const NAME_PAD: f64 = 6.0;
const SIZE_PAD: f64 = 7.0;
const TOP_PAD: f64 = 2.0;
/// A plate's corners.
const ROUND: f64 = 3.0;
/// The size's plate, dark over the page.
const SIZE_BACK: Color = Color::from_rgba8(0x29, 0x29, 0x29, 0xEB);
/// The thin light edge of a plate and the line between its two parts: Crop's black stands apart
/// from the dark plate by the line, and both from a dark page by the edge.
const EDGE: Color = Color::from_rgb8(0xC8, 0xC8, 0xC8);
/// The color of the name on each box's color, in the order of [`BOX_COLORS`]: white, but black on
/// Art's green, on which white has a contrast of 3.5:1, under the 4.5:1 of text (WCAG 2.2,
/// 1.4.3), and black 6:1.
const NAME_INKS: [Color; 5] = [
    Color::WHITE,
    Color::WHITE,
    Color::WHITE,
    Color::WHITE,
    Color::BLACK,
];

/// A box's label laid out: its place in [`BOX_COLORS`], its name and its size.
pub(crate) struct SizeLabel {
    pub index: usize,
    name: Layout<BrushIndex>,
    size: Layout<BrushIndex>,
}

impl SizeLabel {
    /// The label of the box at `index`, its texts in the interface's normal size.
    pub fn new(
        font: &mut FontContext,
        layout: &mut LayoutContext<BrushIndex>,
        index: usize,
        name: &str,
        size: &str,
    ) -> Self {
        let mut styles = StyleSet::new(theme::TEXT_SIZE_NORMAL);
        theme::default_text_styles(&mut styles);
        let size = lay_text(font, layout, &styles, size, None);
        styles.insert(StyleProperty::FontWeight(FontWeight::MEDIUM));
        let name = lay_text(font, layout, &styles, name, None);
        SizeLabel { index, name, size }
    }

    fn name_width(&self) -> f64 {
        f64::from(self.name.width()).ceil() + 2.0 * NAME_PAD
    }

    /// The label's plates together.
    pub fn plate(&self) -> Size {
        let width = self.name_width() + f64::from(self.size.width()).ceil() + 2.0 * SIZE_PAD;
        let height = f64::from(self.name.height().max(self.size.height())).ceil() + 2.0 * TOP_PAD;
        Size::new(width, height)
    }
}

/// Whether `at` is within reach of one of `lines`, the whole line of a dashed frame included.
pub(crate) fn near(lines: &[Line], at: Point) -> bool {
    let reach = REACH * REACH;
    (lines.iter()).any(|line| line.nearest(at, 1e-9).distance_sq <= reach)
}

/// Where the labels of `plates` stand, for the frames drawn within `frame` and the visible
/// `area`: from the bottom left inside `frame`, or the nearest place inside `area` where that is
/// out of it. A row wider than its frame starts at the frame's left all the same and reaches over
/// the page; a label that does not fit the area's width from there goes on in the line above. Only
/// where not even the widest label fits does the row start further left.
pub(crate) fn places(frame: Rect, plates: &[Size], area: Rect) -> Vec<Rect> {
    let widest = plates.iter().fold(0.0_f64, |most, p| most.max(p.width));
    let x = (frame.x0 + ROOM)
        .min(area.x1 - ROOM - widest)
        .max(area.x0 + ROOM)
        .round();
    let room = area.x1 - ROOM - x;
    // Each label's line and its distance from the row's left.
    let mut at = Vec::with_capacity(plates.len());
    let (mut line, mut end) = (0_u32, 0.0_f64);
    for plate in plates {
        if end > 0.0 && end + GAP + plate.width > room {
            line += 1;
            end = 0.0;
        }
        let left = if end > 0.0 { end + GAP } else { 0.0 };
        at.push((line, left));
        end = left + plate.width;
    }
    let height = plates.iter().fold(0.0_f64, |most, p| most.max(p.height));
    let lines = f64::from(line) * (height + GAP) + height;
    let bottom = (frame.y1 - ROOM)
        .max(area.y0 + ROOM + lines)
        .min(area.y1 - ROOM)
        .round();
    (plates.iter().zip(at))
        .map(|(plate, (line, left))| {
            let y1 = bottom - f64::from(line) * (height + GAP);
            Rect::new(x + left, y1 - height, x + left + plate.width, y1)
        })
        .collect()
}

/// Paints `label` over `plate`.
pub(crate) fn draw(painter: &mut Painter<'_>, label: &SizeLabel, plate: Rect) {
    let split = plate.x0 + label.name_width();
    let [r, g, b] = BOX_COLORS.get(label.index).copied().unwrap_or_default();
    let name = Rect::new(plate.x0, plate.y0, split, plate.y1);
    painter
        .fill(
            RoundedRect::from_rect(name, (ROUND, 0.0, 0.0, ROUND)),
            Color::from_rgb8(r, g, b),
        )
        .draw();
    let size = Rect::new(split, plate.y0, plate.x1, plate.y1);
    painter
        .fill(
            RoundedRect::from_rect(size, (0.0, ROUND, ROUND, 0.0)),
            SIZE_BACK,
        )
        .draw();
    let divider = Line::new((split + 0.5, plate.y0), (split + 0.5, plate.y1));
    painter.stroke(divider, &Stroke::new(1.0), EDGE).draw();
    painter
        .stroke(
            RoundedRect::from_rect(plate.inset(-0.5), ROUND - 0.5),
            &Stroke::new(1.0),
            EDGE,
        )
        .draw();
    let ink = NAME_INKS.get(label.index).copied().unwrap_or(Color::WHITE);
    let texts = [
        (&label.name, plate.x0 + NAME_PAD, ink),
        (&label.size, split + SIZE_PAD, Color::WHITE),
    ];
    for (text, x, color) in texts {
        let y = plate.y0 + ((plate.height() - f64::from(text.height())) / 2.0).round();
        render_text(
            painter,
            Affine::translate((x, y)),
            text,
            &[color.into()],
            true,
        );
    }
}
