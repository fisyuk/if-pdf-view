//! A row in the place of the toolkit's `Flex` where the place may be narrower than what stands in it:
//! the toolkit never makes an inflexible child narrower than its content asks, so one long
//! text widens the whole panel. Here a child is rigid, takes the rest of the width, or has its own
//! width and gives way down to a least one where they do not all fit. Where they fit, each stands where
//! the toolkit's row puts it.

use crate::look::size::{DEFAULT_GAP, GAP_SMALL};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PropertiesRef,
    RegisterCtx, Widget, WidgetId, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use tracing::{Span, trace_span};

/// Between two children one under another.
const UNDER: f64 = GAP_SMALL;

/// How wide a child is.
enum Wide {
    /// As its content asks.
    Rigid,
    /// So too, or this where it is given, and less where the row is narrower than all of it.
    Own(Option<f64>),
    /// What the others leave, shared among such; this at the least, or its content's least.
    Rest(f64),
}

enum Part {
    Widget(WidgetPod<dyn Widget>, Wide),
    Space(f64),
}

pub struct Line {
    parts: Vec<Part>,
    gap: f64,
    /// Its children stand at its top, not at its middle.
    top: bool,
    /// They stand at its right end, where they leave room.
    end: bool,
    /// Where they do not fit side by side with this much for each, they go one under another.
    folds: Option<f64>,
    /// One under another, a child that takes the rest is as wide as the row, not as its content asks.
    across: bool,
}

/// The widths of things that ask for `whole` and give way down to `least` in `room`: the widest first,
/// all to one width, so that a short one stays whole beside a long one.
pub fn given(whole: &[f64], least: &[f64], room: f64) -> Vec<f64> {
    let least = |at: usize| least.get(at).copied().unwrap_or(0.0);
    let at = |cap: f64| {
        let each = whole.iter().enumerate();
        each.map(move |(at, whole)| whole.min(cap.max(least(at))))
    };
    if whole.iter().sum::<f64>() <= room + 0.01 {
        return whole.to_vec();
    }
    // The sum grows with the cap in straight pieces between these.
    let mut steps: Vec<f64> = whole.to_vec();
    steps.extend((0..whole.len()).map(least));
    steps.sort_by(f64::total_cmp);
    let mut from = 0.0;
    for to in steps {
        let [low, high] = [from, to].map(|cap| at(cap).sum::<f64>());
        if high > room {
            let part = ((room - low) / (high - low)).clamp(0.0, 1.0);
            return at(from + (to - from) * part).collect();
        }
        from = to;
    }
    whole.to_vec()
}

/// The width of each part of `$line` in `$width`, or where nothing bounds it.
macro_rules! widths {
    ($line:expr, $ctx:expr, $width:expr) => {{
        let mut rigid = $line.gaps();
        let mut asks = Vec::new();
        for part in &mut $line.parts {
            asks.push(match part {
                Part::Space(space) => {
                    rigid += *space;
                    Ask::Rigid(*space)
                }
                Part::Widget(pod, wide) => {
                    let mut own = |auto: LenDef| {
                        let none = LayoutSize::NONE;
                        $ctx.compute_length(pod, auto, none, Axis::Horizontal, None)
                            .get()
                    };
                    match wide {
                        Wide::Rigid => {
                            let own = own(LenDef::MaxContent);
                            rigid += own;
                            Ask::Rigid(own)
                        }
                        Wide::Own(width) => {
                            let whole = width.unwrap_or_else(|| own(LenDef::MaxContent));
                            Ask::Own(whole, own(LenDef::MinContent).min(whole))
                        }
                        Wide::Rest(least) => {
                            let whole = own(LenDef::MaxContent);
                            Ask::Rest(whole, own(LenDef::MinContent).max(least.min(whole)))
                        }
                    }
                }
            });
        }
        let width = $width;
        match (&width, $line.folds) {
            (Room::Least, Some(_)) => (folded(&asks, None, false), true),
            (Room::Of(width), Some(least)) if rigid + needs(&asks, least) > *width + 0.01 => {
                (folded(&asks, Some(*width), $line.across), true)
            }
            _ => (shared(&asks, rigid, width), false),
        }
    }};
}

/// What a part asks for: its width, whole and at the least.
enum Ask {
    Rigid(f64),
    Own(f64, f64),
    Rest(f64, f64),
}

/// The width a row is laid in.
enum Room {
    Least,
    Whole,
    Of(f64),
}

/// What the parts that give way take side by side with `least` for each that is wider.
fn needs(asks: &[Ask], least: f64) -> f64 {
    let each = asks.iter().map(|ask| match ask {
        Ask::Rigid(_) => 0.0,
        Ask::Own(whole, own) | Ask::Rest(whole, own) => own.max(whole.min(least)),
    });
    each.sum()
}

/// The widths of the parts one under another in `width`, or the least ones; a space takes none. With
/// `across` one that takes the rest has all of `width`.
fn folded(asks: &[Ask], width: Option<f64>, across: bool) -> Vec<f64> {
    let each = asks.iter().map(|ask| match ask {
        Ask::Rigid(own) => *own,
        Ask::Rest(whole, least) if across => width.unwrap_or(*whole).max(*least),
        Ask::Own(whole, least) | Ask::Rest(whole, least) => {
            width.map_or(*least, |width| whole.min(width).max(*least))
        }
    });
    each.collect()
}

fn shared(asks: &[Ask], rigid: f64, room: Room) -> Vec<f64> {
    let own = asks.iter().filter_map(|ask| match ask {
        Ask::Own(whole, least) => Some((*whole, *least)),
        _ => None,
    });
    let (whole, least): (Vec<f64>, Vec<f64>) = own.unzip();
    let rest = |of: fn(f64, f64) -> f64| {
        let each = asks.iter().filter_map(|ask| match ask {
            Ask::Rest(whole, least) => Some(of(*whole, *least)),
            _ => None,
        });
        let count = each.clone().count() as f64;
        (each.fold(0.0, f64::max), count)
    };
    let (least_rest, count) = rest(|_, least| least);
    let (own, rest) = match room {
        Room::Least => (least, least_rest),
        Room::Whole => (whole, rest(|whole, _| whole).0),
        Room::Of(width) => {
            let left = width - rigid;
            let own = given(&whole, &least, (left - least_rest * count).max(0.0));
            let rest = (left - own.iter().sum::<f64>()).max(0.0) / count.max(1.0);
            (own, rest)
        }
    };
    let mut own = own.into_iter();
    let each = asks.iter().map(|ask| match ask {
        Ask::Rigid(width) => *width,
        Ask::Own(..) => own.next().unwrap_or(0.0),
        Ask::Rest(..) => rest,
    });
    each.collect()
}

impl Default for Line {
    fn default() -> Line {
        Line::new()
    }
}

impl Line {
    pub fn new() -> Line {
        Line {
            parts: Vec::new(),
            gap: DEFAULT_GAP.get(),
            top: false,
            end: false,
            folds: None,
            across: false,
        }
    }

    /// Its children one under another, each as wide as it asks at the most, where they do not fit side
    /// by side whole or, the wider ones, with `least` for each.
    pub fn folding(self, least: f64) -> Line {
        Line {
            folds: Some(least),
            ..self
        }
    }

    /// One that folds, in which a child that takes the rest takes the whole row where they stand one under
    /// another too.
    pub fn across(self) -> Line {
        Line {
            across: true,
            ..self
        }
    }

    /// Nothing between its parts but its spaces.
    pub fn close(self) -> Line {
        self.gap(0.0)
    }

    /// This between any two of its parts, a space too.
    pub fn gap(self, gap: f64) -> Line {
        Line { gap, ..self }
    }

    /// Its children at its top, not at its middle.
    pub fn top(self) -> Line {
        Line { top: true, ..self }
    }

    /// Its children at its right end where they leave room.
    pub fn end(self) -> Line {
        Line { end: true, ..self }
    }

    fn with(mut self, widget: NewWidget<impl Widget + ?Sized>, wide: Wide) -> Line {
        self.parts
            .push(Part::Widget(widget.erased().to_pod(), wide));
        self
    }

    /// A child as wide as it asks, always.
    pub fn rigid(self, widget: NewWidget<impl Widget + ?Sized>) -> Line {
        self.with(widget, Wide::Rigid)
    }

    /// A child as wide as it asks where there is room for it.
    pub fn own(self, widget: NewWidget<impl Widget + ?Sized>) -> Line {
        self.with(widget, Wide::Own(None))
    }

    /// A child `width` wide where there is room for it.
    pub fn column(self, widget: NewWidget<impl Widget + ?Sized>, width: f64) -> Line {
        self.with(widget, Wide::Own(Some(width)))
    }

    /// A child as wide as the others leave.
    pub fn rest(self, widget: NewWidget<impl Widget + ?Sized>) -> Line {
        self.rest_from(widget, 0.0)
    }

    /// The same, the others giving way before it is narrower than `least`.
    pub fn rest_from(self, widget: NewWidget<impl Widget + ?Sized>, least: f64) -> Line {
        self.with(widget, Wide::Rest(least))
    }

    /// How many parts it has: the place of the next one.
    // Nobody asks whether a line is empty.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Whether a child of it takes the rest of the width.
    pub fn rests(&self) -> bool {
        let rest = |part: &Part| matches!(part, Part::Widget(_, Wide::Rest(_)));
        self.parts.iter().any(rest)
    }

    /// A child as wide as the others leave, at the place `at` among the parts.
    pub fn rest_at(mut self, at: usize, widget: NewWidget<impl Widget + ?Sized>) -> Line {
        let part = Part::Widget(widget.erased().to_pod(), Wide::Rest(0.0));
        self.parts.insert(at.min(self.parts.len()), part);
        self
    }

    pub fn space(mut self, space: f64) -> Line {
        self.parts.push(Part::Space(space));
        self
    }

    fn gaps(&self) -> f64 {
        self.parts.len().saturating_sub(1) as f64 * self.gap
    }
}

impl Widget for Line {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for part in &mut self.parts {
            if let Part::Widget(pod, _) = part {
                ctx.register_child(pod);
            }
        }
    }

    /// All the room there is, across and down, as the toolkit's row.
    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let least = match len_req {
            LenReq::FitContent(space) => space,
            _ => Length::ZERO,
        };
        if axis == Axis::Horizontal {
            let room = match len_req {
                LenReq::MaxContent => Room::Whole,
                _ => Room::Least,
            };
            let (widths, folded) = widths!(self, ctx, room);
            let own = match folded {
                true => (self.parts.iter().zip(widths))
                    .filter(|(part, _)| matches!(part, Part::Widget(..)))
                    .fold(0.0, |most, (_, width)| width.max(most)),
                false => widths.iter().sum::<f64>() + self.gaps(),
            };
            return least.max(own.px());
        }
        let room = cross_length.map_or(Room::Whole, |width| Room::Of(width.get()));
        let (widths, folded) = widths!(self, ctx, room);
        let (mut high, mut under) = (0.0_f64, 0.0);
        for (part, width) in self.parts.iter_mut().zip(widths) {
            if let Part::Widget(pod, _) = part {
                let (auto, none) = (LenDef::MaxContent, LayoutSize::NONE);
                let own = ctx.compute_length(pod, auto, none, axis, Some(width.px()));
                let own = own.get();
                if folded {
                    high = under + own;
                    under = high + UNDER;
                } else {
                    high = high.max(own);
                }
            }
        }
        least.max(high.px())
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (mut widths, folded) = widths!(self, ctx, Room::Of(size.width));
        if folded {
            let mut y = 0.0;
            for (part, width) in self.parts.iter_mut().zip(widths) {
                if let Part::Widget(pod, _) = part {
                    let (auto, none) = (LenDef::MaxContent, LayoutSize::NONE);
                    let own = Some(width.px());
                    let high = ctx.compute_length(pod, auto, none, Axis::Vertical, own);
                    ctx.run_layout(pod, Size::new(width, high.get()));
                    ctx.place_child(pod, Point::new(0.0, y));
                    y += high.get() + UNDER;
                }
            }
            return ctx.clear_baselines();
        }
        if self.end {
            // A text on several lines is as wide as its longest one.
            for (part, width) in self.parts.iter_mut().zip(&mut widths) {
                if let Part::Widget(pod, _) = part {
                    let fit = LenDef::FitContent(width.px());
                    let own = ctx.compute_length(pod, fit, size.into(), Axis::Horizontal, None);
                    *width = own.get().min(*width);
                }
            }
        }
        let free = size.width - widths.iter().sum::<f64>() - self.gaps();
        let mut x = if self.end { free.max(0.0) } else { 0.0 };
        let mut first = None;
        for (at, (part, width)) in self.parts.iter_mut().zip(widths).enumerate() {
            if let Part::Widget(pod, _) = part {
                let fit = LenDef::FitContent(size.height.px());
                let own = Some(width.px());
                let high = ctx.compute_length(pod, fit, size.into(), Axis::Vertical, own);
                ctx.run_layout(pod, Size::new(width, high.get()));
                let y = match self.top {
                    true => 0.0,
                    false => (size.height - high.get()) / 2.0,
                };
                ctx.place_child(pod, Point::new(x, y));
                first.get_or_insert(at);
            }
            x += width + self.gap;
        }
        match first.and_then(|at| self.parts.get(at)) {
            Some(Part::Widget(pod, _)) => ctx.derive_baselines(pod),
            _ => ctx.clear_baselines(),
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        let pods = self.parts.iter().filter_map(|part| match part {
            Part::Widget(pod, _) => Some(pod.id()),
            Part::Space(_) => None,
        });
        pods.collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Line", id = id.trace())
    }
}
