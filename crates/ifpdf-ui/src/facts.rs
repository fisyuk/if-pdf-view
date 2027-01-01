//! What is told in columns: a row's values, each column with its place set in place, and a block
//! of facts, a name and what there is to say of it.

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PropertiesRef, RegisterCtx,
    Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::peniko::Color;
use masonry::properties::ContentColor;
use masonry::widgets::Label;
use tracing::{Span, trace_span};

use crate::line::given;
use crate::list_row::ROW;
use crate::look;
use crate::look::size::{GAP_LARGE, GAP_SMALL, by_text};

/// The width of a hairline, and its color.
const LINE: f64 = look::size::LINE.get();
const HAIRLINE: Color = look::color::HAIRLINE;
/// The texts' room from the row's right end, logical pixels.
const INSET: f64 = GAP_LARGE;

/// A label's natural width, in a measure or a layout.
macro_rules! natural {
    ($ctx:expr, $pod:expr) => {
        $ctx.compute_length(
            $pod,
            LenDef::MaxContent,
            LayoutSize::NONE,
            Axis::Horizontal,
            None,
        )
        .get()
    };
}

/// A row's values in columns: each right-aligned in a column [`CELL`] wide, wider
/// where its text needs it, the last one `INSET` from the row's right end. A moving point sets
/// its texts in place.
pub struct Cells {
    cells: Vec<WidgetPod<Label>>,
    shown: Vec<String>,
    /// The first column is the Inkspector's Original: dim, and every column wider.
    original: bool,
    /// A column is as wide as its text.
    close: bool,
}

/// A value's column, logical pixels.
const CELL: f64 = by_text(52.0);
/// The same where the first column is the Original, logical pixels.
pub const CELL_ORIGINAL: f64 = by_text(72.0);
/// The least room between two values, logical pixels.
const CELL_GAP: f64 = GAP_SMALL;

/// The column of a value `text` wide, `least` at least.
fn cell_width(text: f64, least: f64) -> f64 {
    least.max(text + CELL_GAP)
}

/// The color of the column `index`.
fn cell_color(index: usize, original: bool) -> ContentColor {
    ContentColor::new(if original && index == 0 {
        look::color::SECONDARY
    } else {
        look::color::LABEL
    })
}

impl Cells {
    pub fn new(texts: Vec<String>, original: bool) -> Self {
        let cell = |(index, text): (usize, &String)| {
            let label = NewWidget::new(look::label(text.clone()));
            label.with_props(cell_color(index, original)).to_pod()
        };
        Cells {
            cells: texts.iter().enumerate().map(cell).collect(),
            shown: texts,
            original,
            close: false,
        }
    }

    /// Of a tree's row, whose numbers stand in no columns: no wider than they need, and in less than
    /// that the inset gives way before them, then they are not shown.
    pub fn close(self) -> Self {
        Cells {
            close: true,
            ..self
        }
    }

    /// The least column.
    fn least(&self) -> f64 {
        if self.close {
            0.0
        } else if self.original {
            CELL_ORIGINAL
        } else {
            CELL
        }
    }

    /// Sets the texts in place, as many as there are columns; the row keeps its widgets.
    pub fn set(this: &mut WidgetMut<'_, Self>, texts: Vec<String>, original: bool) {
        if this.widget.original != original {
            this.widget.original = original;
            if let Some(first) = this.widget.cells.first_mut() {
                this.ctx.get_mut(first).insert_prop(cell_color(0, original));
            }
            this.ctx.request_layout();
        }
        let cells = this.widget.cells.iter_mut().zip(&mut this.widget.shown);
        let mut changed = false;
        for ((cell, shown), text) in cells.zip(texts) {
            if *shown != text {
                Label::set_text(&mut this.ctx.get_mut(cell), text.clone());
                *shown = text;
                changed = true;
            }
        }
        if changed {
            // The columns follow the texts' widths.
            this.ctx.request_layout();
            this.ctx.request_accessibility_update();
        }
    }
}

impl Widget for Cells {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for cell in &mut self.cells {
            ctx.register_child(cell);
        }
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal if self.close && len_req == LenReq::MinContent => Length::ZERO,
            Axis::Horizontal => {
                let least = self.least();
                let columns = self.cells.iter_mut();
                let width: f64 = columns
                    .map(|cell| cell_width(natural!(ctx, cell), least))
                    .sum();
                (width + INSET).px()
            }
            Axis::Vertical => ROW.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let least = self.least();
        let mut right = size.width - INSET;
        if self.close {
            let columns = self.cells.iter_mut();
            let need: f64 = columns.map(|cell| natural!(ctx, cell) + CELL_GAP).sum();
            let need = need - CELL_GAP;
            right = right.max(need.min(size.width));
            // A part of a number would be another number.
            if need > size.width + 0.01 {
                ctx.set_clip_path(Rect::ZERO);
            } else {
                ctx.clear_clip_path();
            }
        }
        for cell in self.cells.iter_mut().rev() {
            let width = natural!(ctx, cell);
            let height = ctx
                .compute_length(
                    cell,
                    LenDef::MaxContent,
                    LayoutSize::NONE,
                    Axis::Vertical,
                    Some(width.px()),
                )
                .get();
            ctx.run_layout(cell, Size::new(width, height));
            ctx.place_child(
                cell,
                Point::new(right - width, (size.height - height) / 2.0),
            );
            right -= cell_width(width, least);
        }
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        _painter: &mut Painter<'_>,
    ) {
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    /// The values one after another: a row is named by them too.
    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        let shown = self.shown.iter().map(String::as_str);
        let label = Vec::from_iter(shown.filter(|text| !text.is_empty())).join(" ");
        if !label.is_empty() {
            node.set_label(label);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        self.cells.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Cells", id = id.trace())
    }
}

/// A line of a block of [`Facts`]: a name, none for a remark, and its value; a table's heads; a
/// table's row, one cell taking the whole width.
pub enum FactRow<T> {
    Line(Option<T>, T),
    Heads(Vec<T>),
    Row(Vec<T>),
}

/// Between a name and its value, and between two columns of a table.
const FACT_GAP: f64 = GAP_SMALL;
/// Over and under a line, as those of [`Detail`](crate::detail::Detail).
const FACT_PAD: f64 = 1.0;
/// Between a table's hairline and its row's text, and over a table's heads and the line after
/// it.
const TABLE_GAP: f64 = GAP_SMALL;

/// A block of facts: the head on a line
/// of [`ROW`], then the lines, each name in the block's column, as wide as the widest name and
/// never under `least`, the value [`FACT_GAP`] after it; where the room beside the column is
/// under `least`, each name on a row of its own across the block and its value under it. A
/// remark has no name: its value in the value's column, or from the left edge where values go
/// under their names. A table in three columns, the first that of the names where the values
/// fit, each column at least as wide as its widest value, a hairline over each row. Asks for all
/// the width there is.
pub struct Facts {
    head: WidgetPod<dyn Widget>,
    lines: Vec<FactRow<WidgetPod<Label>>>,
    least: f64,
    /// The hairlines over a table's rows, and their run, from the last layout.
    rules: Vec<f64>,
    width: f64,
}

/// Where a block's labels go, in the order of [`Facts::labels`]: the origin, width and height
/// of each; the hairlines' heights; the block's height.
struct FactPlan {
    places: Vec<(f64, f64, f64, f64)>,
    rules: Vec<f64>,
    height: f64,
    width: f64,
}

impl Facts {
    pub fn new(
        head: NewWidget<dyn Widget>,
        lines: Vec<FactRow<NewWidget<Label>>>,
        least: f64,
    ) -> Self {
        let pods =
            |cells: Vec<NewWidget<Label>>| cells.into_iter().map(NewWidget::to_pod).collect();
        Facts {
            head: head.to_pod(),
            lines: (lines.into_iter())
                .map(|line| match line {
                    FactRow::Line(name, value) => {
                        FactRow::Line(name.map(NewWidget::to_pod), value.to_pod())
                    }
                    FactRow::Heads(cells) => FactRow::Heads(pods(cells)),
                    FactRow::Row(cells) => FactRow::Row(pods(cells)),
                })
                .collect(),
            least,
            rules: Vec::new(),
            width: 0.0,
        }
    }

    /// The labels in the order of the lines.
    fn labels(&mut self) -> impl Iterator<Item = &mut WidgetPod<Label>> {
        self.lines.iter_mut().flat_map(|line| match line {
            FactRow::Line(name, value) => name.iter_mut().chain([value]).collect::<Vec<_>>(),
            FactRow::Heads(cells) | FactRow::Row(cells) => cells.iter_mut().collect(),
        })
    }

    /// The places at `width`; `size` gives a label's natural width for `None`, its height at a
    /// width else.
    fn plan(
        &mut self,
        width: f64,
        size: &mut dyn FnMut(&mut WidgetPod<Label>, Option<f64>) -> f64,
    ) -> FactPlan {
        let mut column = self.least;
        let mut needs = [0.0_f64; 3];
        let mut heads = [0.0_f64; 3];
        for line in &mut self.lines {
            let (cells, needs) = match line {
                FactRow::Line(name, _) => {
                    if let Some(name) = name {
                        column = column.max(size(name, None));
                    }
                    continue;
                }
                FactRow::Row(cells) if cells.len() > 1 => (cells, &mut needs),
                FactRow::Heads(cells) => (cells, &mut heads),
                FactRow::Row(_) => continue,
            };
            for (need, cell) in needs.iter_mut().zip(cells.iter_mut()) {
                *need = need.max(size(cell, None));
            }
        }
        // The table's columns: the first that of the names where the values fit whole, the
        // heads too where they fit, else they wrap.
        let aligned = column + FACT_GAP;
        let [w0, w1, w2] = needs;
        let [h0, h1, h2] = heads;
        let whole = [w0.max(h0), w1.max(h1), w2.max(h2)];
        if aligned + whole[1] + FACT_GAP + whole[2] <= width {
            needs = whole;
        }
        // Wider together than the block, the widest of them wrap inside a word.
        let needs = given(&needs, &[0.0; 3], (width - 2.0 * FACT_GAP).max(0.0));
        let [need0, need1, need2] = needs[..] else {
            unreachable!("three columns");
        };
        let second = if aligned + need1 + FACT_GAP + need2 <= width {
            aligned
        } else {
            (width - need1 - FACT_GAP - need2)
                .min(aligned)
                .max(need0 + FACT_GAP)
        };
        let least = second + need1 + FACT_GAP;
        let third = (second + (width - second) / 2.0)
            .min(width - need2)
            .max(least);
        let columns = [
            (0.0, second - FACT_GAP),
            (second, third - FACT_GAP),
            (third, width),
        ];
        let mut plan = FactPlan {
            places: Vec::new(),
            rules: Vec::new(),
            height: 0.0,
            width,
        };
        // Values under their names where the room beside the column is under the least column.
        let under = width - column - FACT_GAP < self.least;
        let mut y = ROW;
        let mut after_table = false;
        for line in &mut self.lines {
            let row = matches!(line, FactRow::Row(_));
            match line {
                FactRow::Line(name, value) => {
                    if after_table {
                        y += TABLE_GAP;
                        after_table = false;
                    }
                    y += FACT_PAD;
                    if under {
                        if let Some(name) = name {
                            let name = size(name, Some(width));
                            plan.places.push((0.0, y, width, name));
                            y += name;
                        }
                        let value = size(value, Some(width));
                        plan.places.push((0.0, y, width, value));
                        y += value + FACT_PAD;
                    } else {
                        let across = (width - column - FACT_GAP).max(0.0);
                        let name = name.as_mut().map_or(0.0, |name| {
                            let tall = size(name, Some(column));
                            plan.places.push((0.0, y, column, tall));
                            tall
                        });
                        let value = size(value, Some(across));
                        plan.places.push((column + FACT_GAP, y, across, value));
                        y += name.max(value) + FACT_PAD;
                    }
                }
                FactRow::Heads(cells) | FactRow::Row(cells) => {
                    y += TABLE_GAP;
                    if row {
                        plan.rules.push(y - TABLE_GAP / 2.0);
                    }
                    let mut tallest: f64 = 0.0;
                    let whole = cells.len() == 1;
                    for (at, cell) in cells.iter_mut().enumerate() {
                        let column = columns.get(at).copied();
                        let (x, end) = column.filter(|_| !whole).unwrap_or((0.0, width));
                        let across = (end - x).max(0.0);
                        let tall = size(cell, Some(across));
                        tallest = tallest.max(tall);
                        plan.places.push((x, y, across, tall));
                    }
                    y += tallest;
                    after_table = true;
                }
            }
        }
        plan.height = y + FACT_PAD;
        plan
    }
}

/// A label's natural width for `None`, its height at a width else.
macro_rules! fact_size {
    ($ctx:expr) => {
        &mut |pod: &mut WidgetPod<Label>, width: Option<f64>| match width {
            None => natural!($ctx, pod),
            Some(width) => $ctx
                .compute_length(
                    pod,
                    LenDef::MaxContent,
                    LayoutSize::NONE,
                    Axis::Vertical,
                    Some(width.px()),
                )
                .get(),
        }
    };
}

impl Widget for Facts {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.head);
        for label in self.labels() {
            ctx.register_child(label);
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
        match (axis, len_req) {
            (Axis::Vertical, _) => {
                let width = cross_length.map_or(0.0, Length::get);
                self.plan(width, fact_size!(ctx)).height.px()
            }
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.head, Size::new(size.width, ROW));
        ctx.place_child(&mut self.head, Point::ZERO);
        let plan = self.plan(size.width, fact_size!(ctx));
        let places = plan.places.iter();
        for (label, (x, y, width, height)) in self.labels().zip(places) {
            ctx.run_layout(label, Size::new(*width, *height));
            ctx.place_child(label, Point::new(*x, *y));
        }
        self.rules = plan.rules;
        self.width = plan.width;
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        for y in &self.rules {
            let y = y.floor() + LINE / 2.0;
            let line = Line::new(Point::new(0.0, y), Point::new(self.width, y));
            painter.stroke(line, &Stroke::new(LINE), HAIRLINE).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        _node: &mut Node,
    ) {
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids = ChildrenIds::new();
        ids.push(self.head.id());
        for line in &self.lines {
            match line {
                FactRow::Line(name, value) => {
                    ids.extend(name.as_ref().map(WidgetPod::id));
                    ids.push(value.id());
                }
                FactRow::Heads(cells) | FactRow::Row(cells) => {
                    for cell in cells {
                        ids.push(cell.id());
                    }
                }
            }
        }
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Facts", id = id.trace())
    }
}
