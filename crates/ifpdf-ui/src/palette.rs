//! The palette of the quality control tools: icon
//! buttons 32 × 32, 4 apart, 14 between two groups with a hairline in the middle; as many in a row
//! as the width holds, the others in further rows, no hairline at a row's start. Groups joined
//! together go to a new row together where they do not fit whole in the rest of a row;
//! wider than a row, they wrap as the others.

use crate::look::color::HAIRLINE;
use crate::look::size;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
    PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Widget, WidgetId, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use tracing::{Span, trace_span};

use super::icon::IconButton;
use super::strip;

/// A button's side and its icon's.
pub const SIDE: f64 = size::BAR_BUTTON;
pub const ICON: f64 = size::ICON_TOOL;
/// Between the buttons, across and down, and between two groups.
const GAP: f64 = size::GAP_SMALL;
const GROUPS: f64 = 14.0;
/// The hairline's height: short of a button by a gap above and below; its width.
const LINE: f64 = SIDE - 2.0 * GAP;
const THIN: f64 = size::LINE.get();

pub struct Palette {
    /// The buttons in their order, each whether it is the first of its group; the first of groups
    /// that others join, the width of them all.
    buttons: Vec<(WidgetPod<IconButton>, bool, Option<f64>)>,
    /// The hairlines of the last layout: the middle of each.
    lines: Vec<Point>,
    /// What it is called for a screen reader.
    name: String,
}

impl Palette {
    /// A palette of `groups` of buttons, each button [`SIDE`] square
    /// ([`IconButton::in_palette`]), in their order; each group whether it is joined to the one
    /// before it.
    pub fn new(groups: Vec<(Vec<NewWidget<IconButton>>, bool)>, name: String) -> Palette {
        let width = |count: usize| count as f64 * (SIDE + GAP) - GAP;
        let counts: Vec<(usize, bool)> = (groups.iter())
            .map(|(group, joined)| (group.len(), *joined))
            .collect();
        let mut buttons = Vec::new();
        for (index, (group, joined)) in groups.into_iter().enumerate() {
            let after = counts.get(index + 1..).unwrap_or_default();
            let others = after.iter().take_while(|(_, joined)| *joined);
            let block = (others.clone().next().is_some() && !joined).then(|| {
                let others = others.map(|(count, _)| GROUPS + width(*count));
                width(group.len()) + others.sum::<f64>()
            });
            for (at, button) in group.into_iter().enumerate() {
                let first = at == 0;
                buttons.push((button.to_pod(), first, block.filter(|_| first)));
            }
        }
        Palette {
            buttons,
            lines: Vec::new(),
            name,
        }
    }

    /// The places of the buttons in a `width` and the middles of the hairlines.
    fn places(&self, width: f64) -> (Vec<Point>, Vec<Point>) {
        let (mut places, mut lines) = (Vec::new(), Vec::new());
        // The end of the row's last button.
        let (mut end, mut y) = (None::<f64>, 0.0);
        for (_, first, block) in &self.buttons {
            let gap = if *first { GROUPS } else { GAP };
            // Groups joined together stand whole in a row's rest, or start a row.
            let fits = |end: f64| {
                let whole = |block: f64| block > width || end + gap + block <= width;
                end + gap + SIDE <= width && block.is_none_or(whole)
            };
            let x = match end {
                Some(end) if fits(end) => {
                    if *first {
                        lines.push(Point::new(end + gap / 2.0, y + SIDE / 2.0));
                    }
                    end + gap
                }
                Some(_) => {
                    y += SIDE + GAP;
                    0.0
                }
                None => 0.0,
            };
            places.push(Point::new(x, y));
            end = Some(x + SIDE);
        }
        (places, lines)
    }
}

impl Widget for Palette {
    type Action = NoAction;

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let stops: Vec<WidgetId> = self.children_ids().into_iter().collect();
        strip::step(ctx, event, Axis::Horizontal, &stops);
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for (button, _, _) in &mut self.buttons {
            ctx.register_child(button);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let width = match (axis, len_req) {
            (Axis::Horizontal, LenReq::MinContent) => 0.0,
            (Axis::Horizontal, LenReq::FitContent(space)) => space.get(),
            (Axis::Horizontal, LenReq::MaxContent) => f64::INFINITY,
            (Axis::Vertical, _) => cross_length.map_or(f64::INFINITY, |width| width.get()),
        };
        let (places, _) = self.places(width);
        let ends = places.iter().map(|at| match axis {
            Axis::Horizontal => at.x + SIDE,
            Axis::Vertical => at.y + SIDE,
        });
        ends.fold(0.0, f64::max).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (places, lines) = self.places(size.width);
        self.lines = lines;
        for ((button, _, _), at) in self.buttons.iter_mut().zip(places) {
            ctx.run_layout(button, Size::new(SIDE, SIDE));
            ctx.place_child(button, at);
            // Its tooltip stands clear of every row.
            let (button, _) = ctx.get_raw(button);
            button.set_group(size.to_rect() - at.to_vec2());
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        for at in &self.lines {
            let (x, y) = (at.x.floor() + THIN / 2.0, at.y);
            let line = Line::new((x, y - LINE / 2.0), (x, y + LINE / 2.0));
            painter.stroke(line, &Stroke::new(THIN), HAIRLINE).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Toolbar
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        strip::tell(node, &self.name, Axis::Horizontal);
    }

    fn children_ids(&self) -> ChildrenIds {
        self.buttons
            .iter()
            .map(|(button, _, _)| button.id())
            .collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Palette", id = id.trace())
    }
}
