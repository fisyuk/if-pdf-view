//! The toolbar: two blocks with a label each and a hairline
//! before them, the fields that outlive a new set of buttons (the zoom and the page, in View) among the
//! buttons. Where the window is too narrow for the whole row, parts of it go step by step, and come
//! back in a wider one: the labels and the room between the runs, the page count (the status line says
//! it too), the words of buttons, in whose place come their icons, the buttons by their
//! [`Place::yields`], and last what no menu item does in its place, as the page field, for none takes a
//! page number. The units' button stands at the right edge, the room before it taking what
//! the row leaves; the steps go by the row's own end. It is the row's last, after the
//! later groups too: a hairline stands only where the group grows, so none stands between such a
//! group and the units.

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
    PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Widget, WidgetId, WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::properties::{ContentColor, Padding};
use tracing::{Span, trace_span};

use crate::given::Given;
use crate::look::color::{HAIRLINE, SECONDARY};
use crate::look::size::{self, FIELD_PAD, GAP_LARGE, GAP_SMALL, ICON_BAR, TOOLBAR, middle};
use crate::{combo_box, look, strip};

/// Between two buttons, and before the first and after the last.
const GAP: f64 = GAP_SMALL;
/// Before a run while nothing is left out.
const APART: f64 = size::GAP;
/// Between two groups, the hairline in the middle; between a label and its first button.
const GROUPS: f64 = GAP_LARGE;
/// From the toolbar's top to the hairline's, which is as high as an icon, and from its bottom; the
/// hairline's width.
const LINE: f64 = middle(TOOLBAR, ICON_BAR);
const HAIR: f64 = size::LINE.get();
/// The last step: nothing is left that may go.
const STEPS: u8 = 6;
/// The step after which the words of buttons have turned into icons.
const ICONS: u8 = 2;
/// The top of the words in the zoom field and the units' button: under its border.
const WORDS: f64 = FIELD_PAD.0 + HAIR;

/// Where an item stands among those before it, and when it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// A hairline stands between two items of different groups.
    pub group: u16,
    /// The first of a run: more room stands before it while the window has it.
    pub apart: bool,
    /// When a button goes from a window too narrow for the whole toolbar: 1 at the step after the
    /// page count, which goes after the labels, 2 at the next; 0 and anything above 2 never.
    pub yields: u8,
}

/// What stands at a place of the toolbar.
pub struct Item {
    place: Place,
    /// The label of a block.
    name: bool,
    /// The step after which it is left out; none stays.
    goes: Option<u8>,
    what: What,
    /// At the toolbar's right edge, one flexible gap before it: the units.
    pinned: bool,
    /// The switch it is a button of: which one, and its name for a screen reader.
    switch: Option<(Given, String)>,
    /// The enabled icon buttons in it, which the arrows go over.
    stops: Vec<WidgetId>,
}

/// The widget of an [`Item`]: its own, or one of those the toolbar keeps, by its index.
enum What {
    Own(WidgetPod<dyn Widget>),
    Kept(usize),
}

impl Item {
    /// The label of a block, its text on the zoom field's line.
    pub fn name(place: Place, text: &str) -> Item {
        Item {
            name: true,
            ..Item::count(place, text).goes(0)
        }
    }

    /// The page count, in the look of a block's label.
    pub fn count(place: Place, text: &str) -> Item {
        let top = middle(TOOLBAR, combo_box::HEIGHT) + WORDS;
        let label = NewWidget::new(look::label(text))
            .with_props((ContentColor::new(SECONDARY), Padding::top(top.px())));
        Item::new(place, What::Own(label.erased().to_pod())).goes(1)
    }

    /// A button, its own room above it.
    pub fn button(place: Place, button: NewWidget<dyn Widget>) -> Item {
        let item = Item::new(place, What::Own(button.to_pod()));
        // An extension sends any number, so no sum.
        match place.yields {
            1 => item.goes(3),
            2 => item.goes(4),
            _ => item,
        }
    }

    /// A button at the toolbar's right edge while the row leaves room, the row's last, apart from those
    /// before it: the units.
    pub fn at_end(place: Place, button: NewWidget<dyn Widget>) -> Item {
        Item {
            pinned: true,
            ..Item::button(place, button)
        }
    }

    /// The place of the widget `index` of those the toolbar keeps.
    pub fn kept(place: Place, index: usize) -> Item {
        Item::new(place, What::Kept(index))
    }

    /// It goes at the last step, after all the buttons that may.
    pub fn goes_last(self) -> Item {
        self.goes(5)
    }

    fn new(place: Place, what: What) -> Item {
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

    /// The button as one of this switch, if any.
    pub fn one_of(mut self, switch: Option<(Given, String)>) -> Item {
        self.switch = switch;
        self
    }

    /// The icon button as one the arrows go over, where it is enabled.
    pub fn reached(mut self, enabled: bool) -> Item {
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
            let Some((of, name)) = item.switch.clone() else {
                whole.push(item);
                continue;
            };
            let place = item.place;
            let fellow = |next: &Item| next.switch.as_ref().is_some_and(|(its, _)| *its == of);
            let rest = std::iter::from_fn(|| items.next_if(fellow));
            let mut stops = Vec::new();
            let buttons = (std::iter::once(item).chain(rest))
                .inspect(|item| stops.extend(&item.stops))
                .filter_map(|item| match item.what {
                    What::Own(button) => Some(button),
                    What::Kept(_) => None,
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
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        let asked = match len_req {
            LenReq::MinContent => LenDef::MinContent,
            _ => LenDef::MaxContent,
        };
        let lengths = (self.buttons.iter_mut()).map(|button| {
            let none = LayoutSize::NONE;
            ctx.compute_length(button, asked, none, axis, None).get()
        });
        match axis {
            Axis::Horizontal => lengths.reduce(|all, width| all + GAP + width),
            Axis::Vertical => lengths.reduce(f64::max),
        }
        .unwrap_or(0.0)
        .px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        // All its words or all its icons.
        let [words, icons] = [LenDef::MaxContent, LenDef::MinContent].map(|asked| {
            let widths = self.buttons.iter_mut().map(|button| {
                let none = LayoutSize::NONE;
                (ctx.compute_length(button, asked, none, Axis::Horizontal, None)).get()
            });
            widths.collect::<Vec<_>>()
        });
        let gaps = GAP * self.buttons.len().saturating_sub(1) as f64;
        let fit = words.iter().sum::<f64>() + gaps <= size.width;
        let mut x = 0.0;
        for (button, width) in self.buttons.iter_mut().zip(if fit { words } else { icons }) {
            ctx.run_layout(button, Size::new(width, size.height));
            ctx.place_child(button, Point::new(x, 0.0));
            x += width + GAP;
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

pub struct Toolbar {
    /// What outlives a new set of `items`; stashed while none of them is its place.
    kept: Vec<WidgetPod<dyn Widget>>,
    /// In the order they stand in.
    items: Vec<Item>,
    /// The hairlines of the last layout, and its step.
    lines: Vec<f64>,
    step: u8,
    /// What it is called for a screen reader.
    name: String,
}

impl Toolbar {
    /// A toolbar of these `items`, which keeps the widgets `kept` ([`Item::kept`]).
    pub fn new(kept: Vec<NewWidget<dyn Widget>>, items: Vec<Item>, name: String) -> Toolbar {
        Toolbar {
            kept: kept.into_iter().map(NewWidget::to_pod).collect(),
            items: Item::with_switches(items),
            lines: Vec::new(),
            step: 0,
            name,
        }
    }

    /// It is called `name` now.
    pub fn set_name(this: &mut WidgetMut<'_, Self>, name: String) {
        this.widget.name = name;
        this.ctx.request_accessibility_update();
    }

    /// Replaces all but what it keeps, which stays with its edit and its focus: one of the `items` at
    /// most is the place of each ([`Item::kept`]).
    pub fn set(this: &mut WidgetMut<'_, Self>, items: Vec<Item>) {
        let items = Item::with_switches(items);
        for item in std::mem::replace(&mut this.widget.items, items) {
            if let What::Own(pod) = item.what {
                this.ctx.remove_child(pod);
            }
        }
        this.ctx.children_changed();
    }

    /// The left edges of what stands at this `step`, for the `sizes` of all, the hairlines, and
    /// the row's end.
    fn places(&self, sizes: &[Size], step: u8) -> (Vec<Option<f64>>, Vec<f64>, f64) {
        let (mut places, mut lines) = (Vec::new(), Vec::new());
        let (mut end, mut last) = (0.0, None::<&Item>);
        for (item, size) in self.items.iter().zip(sizes) {
            if item.gone(step) {
                places.push(None);
                continue;
            }
            let gap = match last {
                Some(last) if last.place.group < item.place.group => {
                    lines.push(end + GROUPS / 2.0);
                    GROUPS
                }
                Some(last) if last.name => GROUPS,
                _ if item.place.apart && step == 0 => APART,
                _ => GAP,
            };
            places.push(Some(end + gap));
            end += gap + size.width;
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
        for pod in &mut self.kept {
            ctx.register_child(pod);
        }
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
            ($pod:expr, $asked:expr) => {{
                let [width, height] = [Axis::Horizontal, Axis::Vertical].map(|axis| {
                    let length = ctx.compute_length($pod, $asked, LayoutSize::NONE, axis, None);
                    length.get().ceil()
                });
                Size::new(width, height)
            }};
        }
        let kept = self.kept.iter_mut();
        let kept: Vec<Size> = kept.map(|pod| size!(pod, LenDef::MaxContent)).collect();
        // With the words of the buttons, and with their icons.
        let [words, icons] = [LenDef::MaxContent, LenDef::MinContent].map(|asked| {
            let sizes = self.items.iter_mut().map(|item| match &mut item.what {
                What::Own(pod) => size!(pod, asked),
                What::Kept(index) => kept.get(*index).copied().unwrap_or_default(),
            });
            sizes.collect::<Vec<Size>>()
        });
        let sizes = |step: u8| if step > ICONS { &icons } else { &words };
        let step = (0..STEPS).find(|step| self.places(sizes(*step), *step).2 + GAP <= size.width);
        self.step = step.unwrap_or(STEPS);
        let (places, lines, _) = self.places(sizes(self.step), self.step);
        let sizes = sizes(self.step).clone();
        self.lines = lines;
        let right = size.width - GAP;
        for (index, pod) in self.kept.iter_mut().enumerate() {
            let its = |item: &Item| matches!(item.what, What::Kept(at) if at == index);
            if !self.items.iter().any(its) {
                ctx.set_stashed(pod, true);
            }
        }
        for ((item, size), x) in self.items.iter_mut().zip(sizes).zip(places) {
            let pod = match &mut item.what {
                What::Own(pod) => pod,
                What::Kept(index) => match self.kept.get_mut(*index) {
                    Some(pod) => pod,
                    None => continue,
                },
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
            let x = x.floor() + HAIR / 2.0;
            let line = Line::new((x, LINE), (x, bottom));
            painter.stroke(line, &Stroke::new(HAIR), HAIRLINE).draw();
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
            What::Own(pod) => Some(pod.id()),
            What::Kept(index) => self.kept.get(*index).map(WidgetPod::id),
        };
        let mut ids: ChildrenIds = self.items.iter().filter_map(id).collect();
        // Without a place it is a child all the same.
        for pod in &self.kept {
            if !ids.contains(&pod.id()) {
                ids.push(pod.id());
            }
        }
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Toolbar", id = id.trace())
    }
}
