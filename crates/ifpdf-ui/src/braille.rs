//! A line of braille's cells: each cell
//! 16 wide, its six places 6 apart, the raised dots 4 across in the text's color and the empty
//! places gray points, red where the cell is unknown or unsure; under each its letter. As many
//! cells to a line as the width holds, 16 in 260; the rest goes on below, indented by half a cell,
//! 15 there.

use crate::look;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PropertiesRef,
    RegisterCtx, Widget, WidgetId, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Circle, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::peniko::Color;
use masonry::widgets::Label;
use tracing::{Span, trace_span};

/// A cell's width, the places' pitch across and down, the raised dot's radius, the empty place's.
pub(crate) const CELL: f64 = 16.0;
const PITCH: f64 = 6.0;
const DOT: f64 = 2.0;
const EMPTY: f64 = 0.8;
/// The gap above a line's places, their height, and the gap under them.
const TOP: f64 = 4.0;
const PLACES: f64 = 2.0 * PITCH + 2.0 * DOT;
const UNDER: f64 = 2.0;
/// The line of a frame around a cell, and what it leaves free at the dots.
const FRAME: f64 = look::size::LINE.get();

const PLACE: Color = look::color::braille::PLACE;

pub struct BrailleLine {
    /// Each cell's raised dots, bits 0 to 5 for dots 1 to 6, whether they are red, and whether a red
    /// frame stands around the cell.
    cells: Vec<(u8, bool, bool)>,
    /// What stands under each cell.
    letters: Vec<WidgetPod<Label>>,
    /// The line's text, its accessible name.
    label: String,
    /// The raised dots' color and the red one.
    ink: Color,
    wrong: Color,
    /// The cells' places of the last layout, the top left corner of each.
    places: Vec<Point>,
}

impl BrailleLine {
    /// `cells` with `letters` under them, one for each; `label` the line's text.
    pub fn new(
        label: String,
        cells: Vec<(u8, bool, bool)>,
        letters: Vec<NewWidget<Label>>,
        ink: Color,
        wrong: Color,
    ) -> BrailleLine {
        BrailleLine {
            cells,
            letters: letters.into_iter().map(NewWidget::to_pod).collect(),
            label,
            ink,
            wrong,
            places: Vec::new(),
        }
    }

    /// The cells' corners in a `width`, a line of `height` for each line of cells: as many as fit
    /// in the first line, at least one; the others below, half a cell in.
    fn places(&self, width: f64, height: f64) -> Vec<Point> {
        let fit = |indent: f64| (((width - indent) / CELL).floor() as usize).max(1);
        let (mut places, mut line, mut at) = (Vec::new(), 0, 0);
        for _ in &self.cells {
            let indent = if line == 0 { 0.0 } else { CELL / 2.0 };
            if at == fit(indent) {
                (line, at) = (line + 1, 0);
            }
            let indent = if line == 0 { 0.0 } else { CELL / 2.0 };
            places.push(Point::new(indent + at as f64 * CELL, line as f64 * height));
            at += 1;
        }
        places
    }

    /// A line's height: the places, and the tallest letter under them.
    fn line_height(&mut self, ctx: &mut MeasureCtx<'_>) -> f64 {
        let mut letter: f64 = 0.0;
        for pod in &mut self.letters {
            let height = ctx.compute_length(
                pod,
                LenDef::MaxContent,
                LayoutSize::NONE,
                Axis::Vertical,
                None,
            );
            letter = letter.max(height.get());
        }
        TOP + PLACES + UNDER + letter
    }
}

impl Widget for BrailleLine {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for letter in &mut self.letters {
            ctx.register_child(letter);
        }
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let whole = self.cells.len() as f64 * CELL;
        match axis {
            Axis::Horizontal => match len_req {
                LenReq::MinContent => CELL.min(whole).px(),
                LenReq::MaxContent => whole.px(),
                LenReq::FitContent(space) => space.get().min(whole).max(CELL.min(whole)).px(),
            },
            Axis::Vertical => {
                let width = cross_length.map_or(f64::INFINITY, |width| width.get());
                let height = self.line_height(ctx);
                let lines = (self.places(width, 1.0).iter())
                    .map(|at| at.y as usize + 1)
                    .max()
                    .unwrap_or(0);
                (lines as f64 * height).px()
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let mut letter: f64 = 0.0;
        let mut sizes = Vec::new();
        for pod in &mut self.letters {
            let width = (ctx.compute_length(
                pod,
                LenDef::MaxContent,
                LayoutSize::NONE,
                Axis::Horizontal,
                None,
            ))
            .get();
            let height = (ctx.compute_length(
                pod,
                LenDef::MaxContent,
                LayoutSize::NONE,
                Axis::Vertical,
                Some(width.px()),
            ))
            .get();
            letter = letter.max(height);
            sizes.push(Size::new(width, height));
        }
        self.places = self.places(size.width, TOP + PLACES + UNDER + letter);
        for ((pod, at), letter) in self.letters.iter_mut().zip(&self.places).zip(sizes) {
            ctx.run_layout(pod, letter);
            let middle = at.x + CELL / 2.0;
            ctx.place_child(
                pod,
                Point::new(middle - letter.width / 2.0, at.y + TOP + PLACES + UNDER),
            );
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        for ((dots, wrong, framed), at) in self.cells.iter().zip(&self.places) {
            if *framed {
                // Half of the gap between two cells is its own, so two frames do not touch.
                let side = (CELL - PITCH - 2.0 * DOT) / 2.0 - 2.0 * FRAME;
                let places = Rect::new(at.x, at.y + TOP, at.x + CELL, at.y + TOP + PLACES);
                let line = places.inset((-side, 2.0 * FRAME)).inset(-FRAME / 2.0);
                painter.stroke(line, &Stroke::new(FRAME), self.wrong).draw();
            }
            // Dots 1 to 3 down the left column, 4 to 6 down the right one.
            let left = at.x + CELL / 2.0 - PITCH / 2.0;
            for place in 0..6u8 {
                let (column, row) = (f64::from(place / 3), f64::from(place % 3));
                let middle = Point::new(left + column * PITCH, at.y + TOP + DOT + row * PITCH);
                if dots & (1 << place) != 0 {
                    let color = if *wrong { self.wrong } else { self.ink };
                    painter.fill(Circle::new(middle, DOT), color).draw();
                } else {
                    painter.fill(Circle::new(middle, EMPTY), PLACE).draw();
                }
            }
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Image
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.label.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        self.letters.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("BrailleLine", id = id.trace())
    }
}
