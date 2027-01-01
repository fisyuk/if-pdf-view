//! The tool options bar in rows, in the place of a
//! clipped row: it decides at layout, as the toolbar does. Rows of 32: the tool's name and the
//! deeper zoom's button, then the needed items, each with its gap; one that does not fit whole, 8
//! before the edge, goes to the next row from x 8, and those after it follow it. An item alone on a
//! row and wider than it gets the row's width. The last needed item, if it has a short form, takes
//! it where the whole one with `last` whole after it does not fit; it goes to the next row only
//! where its short form does not fit either: so it is short before `last` is. A needed item before
//! it with a short form takes that one where the whole one, with what follows it at its least
//! (each needed item after it and `last` in the narrower of their forms, with their gaps), does
//! not fit on its row and the short one with them does; else it is whole, and goes to the next row
//! where it does not fit. One that yields (a
//! switch) is judged with `last` whole in what follows it: it takes its short form where the whole
//! one with that does not fit and the short one with the needed items after it at their least does,
//! so it is short before `last` is, as the last needed item is. `last` stands 12
//! after them on their row; where it
//! is not whole, its short form stands where that one is whole, else the whole one, cut at the edge;
//! the one not laid is stashed. The plate lies under the
//! rows: from the field of a length where it fits whole there, else from the bar's left edge, 8 at
//! its ends and 16 between its items, wrapping as the rows do.
//!
//! The items of a tool's `Content::List` with no `Content::Row` in it are needed items too, 32 apart,
//! with no short form: none yields its words, each that does not fit goes to the next row.
//!
//!
//! The widget lies over the document from its second row on and takes no pointer itself: beside
//! what is on a row the page has it. The rows from the second on and the plate have grounds, the
//! bar's color with a hairline under it, each as wide as what is on it; a ground takes the pointer
//! but the hint's, made once with its answer.

use std::cell::Cell;
use std::rc::Rc;

use crate::look::color::{BAR, HAIRLINE};
use crate::look::size::{GAP, GAP_SMALL, LINE, OPTIONS, PANEL_MARGIN};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PropertiesRef,
    RegisterCtx, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LenDef, LenReq, Length, SizeDef};
use tracing::{Span, trace_span};

/// The first item's place, and the room kept before the edge.
const EDGE: f64 = PANEL_MARGIN;
/// Between the plate's items.
const PLATE: f64 = 2.0 * GAP;

/// The ground of a row over the document or of the plate.
pub struct Ground {
    takes: bool,
}

impl Widget for Ground {
    type Action = NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        self.takes
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        0.0.px()
    }

    fn layout(&mut self, _: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, _: Size) {}

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let size = ctx.content_box().size();
        painter.fill(size.to_rect(), BAR).draw();
        let y = size.height - LINE.get() / 2.0;
        let line = Line::new(Point::new(0.0, y), Point::new(size.width, y));
        painter
            .stroke(line, &Stroke::new(LINE.get()), HAIRLINE)
            .draw();
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Ground", id = id.trace())
    }
}

/// What the bar holds, made by the frame from a tool's options.
pub struct Parts {
    /// The head and the needed items.
    pub items: Vec<Item<NewWidget<dyn Widget>>>,
    /// The index in `items` of the field the plate hangs from.
    pub field: Option<usize>,
    pub last: Option<Item<NewWidget<dyn Widget>>>,
    pub plate: Vec<NewWidget<dyn Widget>>,
    /// Whether the plate's ground takes the pointer: not the hint's.
    pub takes: bool,
    /// The help's "?" at the first row's right end.
    pub help: Option<NewWidget<dyn Widget>>,
}

/// An item: the gap before it, the whole one and its short form; whether it yields, taking its
/// short form before `last` takes its own.
pub struct Item<W> {
    pub gap: f64,
    pub whole: W,
    pub short: Option<W>,
    pub yields: bool,
}

#[derive(Default)]
pub struct Options {
    items: Vec<Item<WidgetPod<dyn Widget>>>,
    /// Whether the short form of each item is the one laid.
    shorts: Vec<bool>,
    field: Option<usize>,
    last: Option<Item<WidgetPod<dyn Widget>>>,
    /// Whether the short form of `last` is the one laid.
    shorter: bool,
    plate: Vec<WidgetPod<dyn Widget>>,
    /// The grounds of the rows from the second on, one for each row there can be.
    rows: Vec<WidgetPod<Ground>>,
    /// The grounds of the plate's rows.
    plates: Vec<WidgetPod<Ground>>,
    help: Option<WidgetPod<dyn Widget>>,
    /// Where its last row or its plate ended at the last layout, shared with the frame.
    bottom: Rc<Cell<f64>>,
}

impl Options {
    /// Where its last row ends, for what the frame lays under it.
    pub fn bottom(&self) -> Rc<Cell<f64>> {
        Rc::clone(&self.bottom)
    }

    /// The bar's content in the place of what it held.
    pub fn set(this: &mut WidgetMut<'_, Self>, parts: Parts) {
        let w = &mut *this.widget;
        let old = (w.items.drain(..).chain(w.last.take()))
            .flat_map(|item| std::iter::once(item.whole).chain(item.short))
            .chain(w.plate.drain(..))
            .chain(w.help.take())
            .collect::<Vec<_>>();
        let grounds = w
            .rows
            .drain(..)
            .chain(w.plates.drain(..))
            .collect::<Vec<_>>();
        let ground = |takes: bool| NewWidget::new(Ground { takes }).to_pod();
        w.rows = (1..parts.items.len()).map(|_| ground(true)).collect();
        w.plates = parts.plate.iter().map(|_| ground(parts.takes)).collect();
        let pods = |item: Item<NewWidget<dyn Widget>>| Item {
            gap: item.gap,
            whole: item.whole.to_pod(),
            short: item.short.map(NewWidget::to_pod),
            yields: item.yields,
        };
        w.items = parts.items.into_iter().map(pods).collect();
        w.shorts = vec![false; w.items.len()];
        w.field = parts.field;
        w.last = parts.last.map(pods);
        w.plate = parts.plate.into_iter().map(NewWidget::to_pod).collect();
        w.help = parts.help.map(NewWidget::to_pod);
        for pod in old {
            this.ctx.remove_child(pod);
        }
        for pod in grounds {
            this.ctx.remove_child(pod);
        }
        this.ctx.children_changed();
    }
}

/// What the bar holds, by id: its items (the tool's name first) as laid, which of them are short,
/// `last`, the plate's items and the plate's grounds, a row's each.
#[cfg(any(test, feature = "testing"))]
pub struct Held {
    pub items: Vec<WidgetId>,
    pub shorts: Vec<bool>,
    pub last: Option<WidgetId>,
    pub plate: Vec<WidgetId>,
    pub grounds: Vec<WidgetId>,
}

#[cfg(any(test, feature = "testing"))]
impl Options {
    pub fn held(&self) -> Held {
        Held {
            items: (self.items.iter().zip(&self.shorts))
                .map(|(item, short)| match (&item.short, short) {
                    (Some(pod), true) => pod.id(),
                    _ => item.whole.id(),
                })
                .collect(),
            shorts: self.shorts.clone(),
            last: self
                .last
                .as_ref()
                .map(|last| match (&last.short, self.shorter) {
                    (Some(short), true) => short.id(),
                    _ => last.whole.id(),
                }),
            plate: self.plate.iter().map(WidgetPod::id).collect(),
            grounds: self.plates.iter().map(WidgetPod::id).collect(),
        }
    }
}

/// The whole size of a child, as the clipped row of before had it: as wide as its content, at most
/// a row high.
fn whole(ctx: &mut LayoutCtx<'_>, pod: &mut WidgetPod<dyn Widget>, width: f64) -> Size {
    let auto = SizeDef::new(LenDef::MaxContent, LenDef::FitContent(OPTIONS.px()));
    ctx.compute_size(pod, auto, Size::new(width, OPTIONS).into())
}

impl Widget for Options {
    type Action = NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for pod in self.rows.iter_mut().chain(&mut self.plates) {
            ctx.register_child(pod);
        }
        let all = self.items.iter_mut().chain(&mut self.last);
        for item in all {
            ctx.register_child(&mut item.whole);
            if let Some(short) = &mut item.short {
                ctx.register_child(short);
            }
        }
        for pod in self.plate.iter_mut().chain(&mut self.help) {
            ctx.register_child(pod);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match len_req {
            LenReq::FitContent(space) => space,
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let width = size.width;
        let room = (width - 2.0 * EDGE).max(0.0);
        let put = |ctx: &mut LayoutCtx<'_>, pod: &mut WidgetPod<dyn Widget>, at: Rect| {
            ctx.run_layout(pod, at.size());
            ctx.place_child(pod, at.origin());
        };
        // What the last needed item keeps room for after it: `last` whole.
        let after = match &mut self.last {
            Some(last) => last.gap + whole(ctx, &mut last.whole, width).width,
            None => 0.0,
        };
        // What follows each needed item at its least: those after it and `last`, each in the
        // narrower of its forms, with its gap.
        let narrow = |ctx: &mut LayoutCtx<'_>, item: &mut Item<WidgetPod<dyn Widget>>| {
            let it = whole(ctx, &mut item.whole, width).width;
            let small = item
                .short
                .as_mut()
                .map(|short| whole(ctx, short, width).width);
            item.gap + small.map_or(it, |small| small.min(it))
        };
        let least_last = match &mut self.last {
            Some(last) => narrow(ctx, last),
            None => 0.0,
        };
        let mut rest = least_last;
        let mut follows = Vec::with_capacity(self.items.len());
        for item in self.items.iter_mut().rev() {
            follows.push(rest);
            rest += narrow(ctx, item);
        }
        follows.reverse();
        let count = self.items.len();
        self.shorts = vec![false; count];
        // The rows: the end of what is on each.
        let mut ends: Vec<f64> = Vec::new();
        let mut field_x = None;
        let laid = (self.items.iter_mut().zip(self.shorts.iter_mut())).zip(follows);
        for (index, ((item, laid_short), follows)) in laid.enumerate() {
            let it = whole(ctx, &mut item.whole, width);
            let small = item.short.as_mut().map(|short| whole(ctx, short, width));
            let fits = |x: f64, it: f64| x + it <= width - EDGE;
            let ending = index + 1 == count;
            let yields = item.yields;
            // the last needed item's short form where the whole one with `last` whole
            // after it is cut, and the short one is not; an earlier one's where the whole one with
            // what follows it at its least is cut on its row, and the short one with them is not.
            // an earlier one that yields counts `last` whole in what follows it, and
            // its short form stands where it fits with the needed items after it, as the last
            // needed item's does alone: `last` is cut before a switch leaves the row.
            let short = |x: f64| match small {
                Some(small) if ending => !fits(x, it.width + after) && fits(x, small.width),
                Some(small) if yields => {
                    !fits(x, it.width + follows - least_last + after)
                        && fits(x, small.width + follows - least_last)
                }
                Some(small) => !fits(x, it.width + follows) && fits(x, small.width + follows),
                None => false,
            };
            let mut x = ends.last().map_or(EDGE, |end| end + item.gap);
            let least = match small {
                Some(small) if ending => small.width.min(it.width),
                Some(small) if short(x) => small.width,
                _ => it.width,
            };
            if ends.is_empty() || !fits(x, least) && index > 0 {
                if !ends.is_empty() {
                    x = EDGE;
                }
                ends.push(EDGE);
            }
            *laid_short = short(x);
            let shorter = *laid_short;
            ctx.set_stashed(&mut item.whole, shorter);
            let (pod, it) = match (&mut item.short, small) {
                (Some(pod), Some(small)) => {
                    ctx.set_stashed(pod, !shorter);
                    if shorter {
                        (pod, small)
                    } else {
                        (&mut item.whole, it)
                    }
                }
                _ => (&mut item.whole, it),
            };
            let row = ends.len() - 1;
            let shown = it.width.min(room.max(1.0));
            let y = row as f64 * OPTIONS + ((OPTIONS - it.height) / 2.0).max(0.0);
            put(
                ctx,
                pod,
                Rect::new(x, y, x + shown, y + it.height.min(OPTIONS)),
            );
            if Some(index) == self.field {
                field_x = Some(x);
            }
            if let Some(end) = ends.last_mut() {
                *end = x + shown;
            }
        }
        if ends.is_empty() {
            ends.push(0.0);
        }
        self.shorter = false;
        if let Some(Item {
            gap,
            whole: all,
            short,
            ..
        }) = &mut self.last
        {
            let row = ends.len() - 1;
            let x = ends
                .get(row)
                .map_or(EDGE, |end| if *end > 0.0 { end + *gap } else { EDGE });
            // the short form where the whole one is cut and it is whole.
            let it = whole(ctx, all, width);
            let small = short.as_mut().map(|short| whole(ctx, short, width));
            let fits = |it: Size| x + it.width <= width - EDGE;
            self.shorter = !fits(it) && small.is_some_and(fits);
            ctx.set_stashed(all, self.shorter);
            if let Some(short) = short.as_mut() {
                ctx.set_stashed(short, !self.shorter);
            }
            let (pod, it) = match (short, small) {
                (Some(short), Some(small)) if self.shorter => (short, small),
                _ => (all, it),
            };
            let y = row as f64 * OPTIONS + ((OPTIONS - it.height) / 2.0).max(0.0);
            put(
                ctx,
                pod,
                Rect::new(x, y, x + it.width, y + it.height.min(OPTIONS)),
            );
            if let Some(end) = ends.get_mut(row) {
                *end = (x + it.width).min(width - EDGE);
            }
        }
        // The "?" at the first row's right end, 4 clear of what is on that row; where the row has
        // no room for it, not shown: the rows stand as without it.
        if let Some(pod) = &mut self.help {
            let it = whole(ctx, pod, width);
            let x = width - EDGE - it.width;
            let fits = ends.first().is_none_or(|end| end + GAP_SMALL <= x);
            ctx.set_stashed(pod, !fits);
            if fits {
                let y = ((OPTIONS - it.height) / 2.0).max(0.0);
                put(ctx, pod, Rect::new(x, y, x + it.width, y + it.height));
            }
        }
        for (index, ground) in self.rows.iter_mut().enumerate() {
            let row = index + 1;
            let end = ends.get(row).copied();
            ctx.set_stashed(ground, end.is_none());
            if let Some(end) = end {
                let top = row as f64 * OPTIONS;
                let at = Rect::new(0.0, top, (end + EDGE).min(width), top + OPTIONS);
                ctx.run_layout(ground, at.size());
                ctx.place_child(ground, at.origin());
            }
        }
        // The plate: from the field where it fits whole there, else from the left edge.
        let sizes: Vec<Size> = self
            .plate
            .iter_mut()
            .map(|pod| whole(ctx, pod, width))
            .collect();
        let need = sizes.iter().map(|it| it.width).sum::<f64>()
            + PLATE * sizes.len().saturating_sub(1) as f64
            + 2.0 * EDGE;
        let left = field_x
            .map(|x| x - EDGE)
            .filter(|left| left + need <= width)
            .unwrap_or(0.0);
        let top = ends.len() as f64 * OPTIONS;
        let inside = (width - left - 2.0 * EDGE).max(1.0);
        let mut plate_ends: Vec<f64> = Vec::new();
        for (pod, it) in self.plate.iter_mut().zip(&sizes) {
            let mut x = plate_ends.last().map_or(left + EDGE, |end| end + PLATE);
            if plate_ends.is_empty() || x + it.width > width - EDGE {
                x = left + EDGE;
                plate_ends.push(x);
            }
            let row = plate_ends.len() - 1;
            let shown = it.width.min(inside);
            let y = top + row as f64 * OPTIONS + ((OPTIONS - it.height) / 2.0).max(0.0);
            put(
                ctx,
                pod,
                Rect::new(x, y, x + shown, y + it.height.min(OPTIONS)),
            );
            if let Some(end) = plate_ends.last_mut() {
                *end = x + shown;
            }
        }
        for (index, ground) in self.plates.iter_mut().enumerate() {
            let end = plate_ends.get(index).copied();
            ctx.set_stashed(ground, end.is_none());
            if let Some(end) = end {
                let y = top + index as f64 * OPTIONS;
                let at = Rect::new(left, y, (end + EDGE).min(width), y + OPTIONS);
                ctx.run_layout(ground, at.size());
                ctx.place_child(ground, at.origin());
            }
        }
        self.bottom.set(top + plate_ends.len() as f64 * OPTIONS);
        ctx.set_clip_path(size.to_rect());
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let grounds = self.rows.iter().chain(&self.plates).map(WidgetPod::id);
        let all = self.items.iter().chain(&self.last);
        let all = all.flat_map(|item| std::iter::once(&item.whole).chain(&item.short));
        let items = all.map(WidgetPod::id);
        let plate = self.plate.iter().map(WidgetPod::id);
        let help = self.help.iter().map(WidgetPod::id);
        grounds.chain(items).chain(plate).chain(help).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Options", id = id.trace())
    }
}
