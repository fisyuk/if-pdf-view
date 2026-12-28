//! The toolbar: two blocks with a label each and a hairline
//! before them, the zoom field and the page field with the page count among the buttons. Where the
//! window is too narrow for the whole row, parts of it go step by step, and come back in a wider
//! one: the labels and the room between the runs, the page count (the status line says it too), the
//! buttons by their [`ToolbarPlace::yields`], and last the page field, for no menu item takes a
//! page number. The units' button stands at the right edge, the room before it taking what
//! the row leaves; the steps go by the row's own end.

use ifpdf_view_commands::{ToolbarPlace, ZOOM_FIELD};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
    PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::properties::{ContentColor, Padding};
use masonry::widgets::Label;
use tracing::{Span, trace_span};

use crate::content::SECONDARY;
use crate::frame::{HAIRLINE, TOOLBAR};
use crate::widgets::strip;
use crate::widgets::zoom_field::{self, ZoomField};

/// Between two buttons, and before the first and after the last.
const GAP: f64 = 4.0;
/// Before a run while nothing is left out.
const APART: f64 = 8.0;
/// Between two groups, the hairline in the middle; between a label and its first button.
const GROUPS: f64 = 12.0;
/// From the toolbar's top to the hairline's, and from its bottom.
const LINE: f64 = 10.0;
/// The last step: nothing is left that may go.
const STEPS: u8 = 5;
/// The top of the words in the zoom field and the units' button: 3 under a border of 1.
const WORDS: f64 = 4.0;

/// What stands at a place of the toolbar.
pub(crate) struct Item {
    place: ToolbarPlace,
    /// The label of a block.
    name: bool,
    /// The step after which it is left out; none stays.
    goes: Option<u8>,
    what: What,
    /// At the toolbar's right edge, one flexible gap before it: the units.
    pinned: bool,
    /// The name of the switch it is a button of.
    switch: Option<String>,
    /// The enabled icon buttons in it, which the arrows go over.
    stops: Vec<WidgetId>,
}

/// The widget of an [`Item`]: its own, or one of the two fields, which the toolbar keeps.
enum What {
    Own(WidgetPod<dyn Widget>),
    Zoom,
    Page,
}

impl Item {
    /// The label of a block, its text on the zoom field's line.
    pub(crate) fn name(place: ToolbarPlace, text: &str) -> Item {
        Item {
            name: true,
            ..Item::count(place, text).goes(0)
        }
    }

    /// The page count, in the look of a block's label.
    pub(crate) fn count(place: ToolbarPlace, text: &str) -> Item {
        let top = (TOOLBAR - zoom_field::HEIGHT) / 2.0 + WORDS;
        let label = NewWidget::new(Label::new(text))
            .with_props((ContentColor::new(SECONDARY), Padding::top(top.px())));
        Item::new(place, What::Own(label.erased().to_pod())).goes(1)
    }

    /// A button, or the units; its own room above it.
    pub(crate) fn button(place: ToolbarPlace, button: NewWidget<dyn Widget>) -> Item {
        let item = Item::new(place, What::Own(button.to_pod()));
        // An extension sends any number, so no sum.
        match place.yields {
            1 => item.goes(2),
            2 => item.goes(3),
            _ => item,
        }
    }

    /// The units' button, at the toolbar's right edge while the row leaves room:
    /// apart from the Measure tools before it.
    pub(crate) fn units(place: ToolbarPlace, button: NewWidget<dyn Widget>) -> Item {
        Item {
            pinned: true,
            ..Item::button(place, button)
        }
    }

    /// The place of the zoom field, which the toolbar keeps.
    pub(crate) fn zoom(place: ToolbarPlace) -> Item {
        Item::new(place, What::Zoom)
    }

    /// The place of the page field, which the toolbar keeps too.
    pub(crate) fn page(place: ToolbarPlace) -> Item {
        Item::new(place, What::Page).goes(4)
    }

    fn new(place: ToolbarPlace, what: What) -> Item {
        Item {
            place,
            name: false,
            goes: None,
            what,
            pinned: false,
            switch: None,
            stops: Vec::new(),
        }
    }

    /// The button as one of the switch of this name, if any.
    pub(crate) fn one_of(mut self, switch: Option<String>) -> Item {
        self.switch = switch;
        self
    }

    /// The icon button as one the arrows go over, where it is enabled.
    pub(crate) fn reached(mut self, enabled: bool) -> Item {
        if let What::Own(button) = &self.what {
            self.stops.extend(enabled.then(|| button.id()));
        }
        self
    }

    /// The items with the buttons of a switch, which stand side by side, as one [`Switch`] at the
    /// place of the first.
    fn with_switches(items: Vec<Item>) -> Vec<Item> {
        let (mut whole, mut items) = (Vec::new(), items.into_iter().peekable());
        while let Some(item) = items.next() {
            let Some(name) = item.switch.clone() else {
                whole.push(item);
                continue;
            };
            let place = item.place;
            let rest =
                std::iter::from_fn(|| items.next_if(|next| next.switch.as_ref() == Some(&name)));
            let mut stops = Vec::new();
            let buttons = (std::iter::once(item).chain(rest))
                .inspect(|item| stops.extend(&item.stops))
                .filter_map(|item| match item.what {
                    What::Own(button) => Some(button),
                    What::Zoom | What::Page => None,
                })
                .collect();
            let switch = NewWidget::new(Switch { name, buttons });
            whole.push(Item {
                stops,
                ..Item::button(place, switch.erased())
            });
        }
        whole
    }

    fn goes(mut self, step: u8) -> Item {
        self.goes = Some(step);
        self
    }

    /// Whether it is left out at this step.
    fn gone(&self, step: u8) -> bool {
        self.goes.is_some_and(|goes| goes < step)
    }
}

/// The buttons of which exactly one is pressed, as far apart as any two of the toolbar's: told as
/// a [`Choice`](super::choice::Choice) is, a radio group named by its label.
struct Switch {
    name: String,
    buttons: Vec<WidgetPod<dyn Widget>>,
}

impl Widget for Switch {
    type Action = NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for button in &mut self.buttons {
            ctx.register_child(button);
        }
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        let lengths = self.buttons.iter_mut().map(|button| {
            let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
            ctx.compute_length(button, whole, none, axis, None).get()
        });
        match axis {
            Axis::Horizontal => lengths.reduce(|all, width| all + GAP + width),
            Axis::Vertical => lengths.reduce(f64::max),
        }
        .unwrap_or(0.0)
        .px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let mut x = 0.0;
        for button in &mut self.buttons {
            let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
            let width = ctx.compute_length(button, whole, none, Axis::Horizontal, None);
            ctx.run_layout(button, Size::new(width.get(), size.height));
            ctx.place_child(button, Point::new(x, 0.0));
            x += width.get() + GAP;
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::RadioGroup
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        self.buttons.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Switch", id = id.trace())
    }
}

pub(crate) struct Toolbar {
    zoom: WidgetPod<ZoomField>,
    /// Stashed while none of the `items` is its place.
    page: WidgetPod<ZoomField>,
    /// In the order they stand in.
    items: Vec<Item>,
    /// The hairlines of the last layout, and its step.
    lines: Vec<f64>,
    step: u8,
    /// What it is called for a screen reader.
    name: String,
}

impl Toolbar {
    /// A toolbar of the zoom field alone, the page field without a place.
    pub(crate) fn new(
        zoom: NewWidget<ZoomField>,
        page: NewWidget<ZoomField>,
        name: String,
    ) -> Toolbar {
        Toolbar {
            zoom: zoom.to_pod(),
            page: page.to_pod(),
            items: vec![Item::zoom(ZOOM_FIELD)],
            lines: Vec::new(),
            step: 0,
            name,
        }
    }

    /// It is called `name` now.
    pub(crate) fn set_name(this: &mut WidgetMut<'_, Self>, name: String) {
        this.widget.name = name;
        this.ctx.request_accessibility_update();
    }

    /// Replaces all but the zoom field and the page field, which keep their edits and their focus.
    /// One of the `items` is the zoom field's place, one may be the page field's.
    pub(crate) fn set(this: &mut WidgetMut<'_, Self>, items: Vec<Item>) {
        let items = Item::with_switches(items);
        for item in std::mem::replace(&mut this.widget.items, items) {
            if let What::Own(pod) = item.what {
                this.ctx.remove_child(pod);
            }
        }
        this.ctx.children_changed();
    }

    /// The left edges of what stands at this `step`, for the `widths` of all, the hairlines, and
    /// the row's end.
    fn places(&self, widths: &[f64], step: u8) -> (Vec<Option<f64>>, Vec<f64>, f64) {
        let (mut places, mut lines) = (Vec::new(), Vec::new());
        let (mut end, mut last) = (0.0, None::<&Item>);
        for (item, width) in self.items.iter().zip(widths) {
            if item.gone(step) {
                places.push(None);
                continue;
            }
            let gap = match last {
                Some(last) if last.place.group != item.place.group => {
                    lines.push(end + GROUPS / 2.0);
                    GROUPS
                }
                Some(last) if last.name => GROUPS,
                _ if item.place.apart && step == 0 => APART,
                _ => GAP,
            };
            places.push(Some(end + gap));
            end += gap + width;
            last = Some(item);
        }
        (places, lines, end)
    }
}

impl Widget for Toolbar {
    type Action = NoAction;

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        let shown = self.items.iter().filter(|item| !item.gone(self.step));
        let stops: Vec<_> = shown.flat_map(|item| item.stops.clone()).collect();
        strip::step(ctx, event, Axis::Horizontal, &stops);
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.zoom);
        ctx.register_child(&mut self.page);
        for item in &mut self.items {
            if let What::Own(pod) = &mut item.what {
                ctx.register_child(pod);
            }
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Vertical, _) => TOOLBAR.px(),
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        // Every child's own size, the ones left out before too; the buttons stay on whole pixels.
        macro_rules! size {
            ($pod:expr) => {{
                let [width, height] = [Axis::Horizontal, Axis::Vertical].map(|axis| {
                    let (whole, none) = (LenDef::MaxContent, LayoutSize::NONE);
                    let length = ctx.compute_length($pod, whole, none, axis, None);
                    length.get().ceil()
                });
                Size::new(width, height)
            }};
        }
        let [zoom, page] = [&mut self.zoom, &mut self.page].map(|pod| size!(pod));
        let sizes: Vec<Size> = (self.items.iter_mut())
            .map(|item| match &mut item.what {
                What::Own(pod) => size!(pod),
                What::Zoom => zoom,
                What::Page => page,
            })
            .collect();
        let widths: Vec<f64> = sizes.iter().map(|size| size.width).collect();
        let step = (0..STEPS).find(|step| self.places(&widths, *step).2 + GAP <= size.width);
        self.step = step.unwrap_or(STEPS);
        let (places, lines, _) = self.places(&widths, self.step);
        self.lines = lines;
        let right = size.width - GAP;
        if !(self.items.iter()).any(|item| matches!(item.what, What::Page)) {
            ctx.set_stashed(&mut self.page, true);
        }
        for ((item, size), x) in self.items.iter_mut().zip(sizes).zip(places) {
            let pod = match &mut item.what {
                What::Own(pod) => pod,
                What::Zoom => {
                    ctx.run_layout(&mut self.zoom, size);
                    ctx.place_child(&mut self.zoom, Point::new(x.unwrap_or(0.0), 0.0));
                    continue;
                }
                What::Page => {
                    ctx.set_stashed(&mut self.page, x.is_none());
                    if let Some(x) = x {
                        ctx.run_layout(&mut self.page, size);
                        ctx.place_child(&mut self.page, Point::new(x, 0.0));
                    }
                    continue;
                }
            };
            ctx.set_stashed(pod, x.is_none());
            // The pinned one ends at the right edge, the gap before it taking the room left.
            let x = x.map(|x| match item.pinned {
                true => x.max(right - size.width),
                false => x,
            });
            if let Some(x) = x {
                ctx.run_layout(pod, size);
                ctx.place_child(pod, Point::new(x, 0.0));
            }
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let bottom = ctx.content_box().height() - LINE;
        for x in &self.lines {
            let x = x.floor() + 0.5;
            let line = Line::new((x, LINE), (x, bottom));
            painter.stroke(line, &Stroke::new(1.0), HAIRLINE).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Toolbar
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        strip::tell(node, &self.name, Axis::Horizontal);
    }

    fn children_ids(&self) -> ChildrenIds {
        let id = |item: &Item| match &item.what {
            What::Own(pod) => pod.id(),
            What::Zoom => self.zoom.id(),
            What::Page => self.page.id(),
        };
        let mut ids: ChildrenIds = self.items.iter().map(id).collect();
        // Without a place it is a child all the same.
        if !ids.contains(&self.page.id()) {
            ids.push(self.page.id());
        }
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Toolbar", id = id.trace())
    }
}
