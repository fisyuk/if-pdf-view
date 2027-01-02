//! The toolbar: two blocks with a label each and a hairline
//! before them, the fields that outlive a new set of buttons (the zoom and the page, in View) among the
//! buttons. Where the window is too narrow for the whole row, parts of it go step by step, and come
//! back in a wider one: the labels and the room between the runs, the page count (the status line says
//! it too), the words of buttons, in whose place come their icons, the buttons by their
//! [`Place::yields`], and last what no menu item does in its place, as the page field, for none takes a
//! page number.
//!
//! A list, a program's or a person's, may have spaces ([`Item::space`]), which
//! share the free room equally: what stands after the last one is pinned and ends at the edge. In a
//! narrow window the spaces shrink to nothing first; what is pinned stays while anything stands at its
//! left, whose rest goes one at a time from its end after the steps above.

use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx,
    PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, TextEvent, Widget, WidgetId,
    WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Line, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::properties::{ContentColor, Padding};
use tracing::{Span, trace_span};

use crate::given::Given;
use crate::look::color::{HAIRLINE, SECONDARY};
use crate::look::size::{self, FIELD_PAD, GAP_LARGE, GAP_SMALL, ICON_BAR, TOOLBAR, middle};
use crate::press::right_press;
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
/// The last step: nothing is left that may go, but what a list leaves one at a time after it.
const STEPS: usize = 6;
/// The step after which the words of buttons have turned into icons.
const ICONS: usize = 2;
/// Of the toolbar's width, what the run from a button at the right of a list to the edge may take with
/// the words; over it the button has its icon.
const WORDED: f64 = 2.0 / 5.0;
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
    goes: Option<usize>,
    what: What,
    /// Of a list after its last space: at the toolbar's right edge.
    pinned: bool,
    /// Of a list.
    listed: bool,
    /// The switch it is a button of: which one, and its name for a screen reader.
    switch: Option<(Given, String)>,
    /// The enabled icon buttons in it, which the arrows go over.
    stops: Vec<WidgetId>,
    /// The button it is, of a switch the first one: what the menu of a right press on it is of.
    button: Option<WidgetId>,
}

/// The toolbar's menu is asked for, by a right press or by the menu key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolbarMenu {
    /// The button it is asked of, of a switch any of its; none beside the buttons.
    pub of: Option<WidgetId>,
    /// In the window: the point of the press, or that button's box.
    pub at: Rect,
    /// The key asked: the button has the focus.
    pub key: bool,
}

/// The widget of an [`Item`]: its own, or one of those the toolbar keeps, by its index.
enum What {
    Own(WidgetPod<dyn Widget>),
    Kept(usize),
    /// None: a share of the free room.
    Space,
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
        let item = Item {
            button: Some(button.id()),
            ..Item::new(place, What::Own(button.to_pod()))
        };
        // An extension sends any number, so no sum.
        match place.yields {
            1 => item.goes(3),
            2 => item.goes(4),
            _ => item,
        }
    }

    /// A space of a list: no hairline stands at it.
    pub fn space() -> Item {
        let place = Place {
            group: 0,
            apart: false,
            yields: 0,
        };
        Item::new(place, What::Space)
    }

    /// The place of the widget `index` of those the toolbar keeps.
    pub fn kept(place: Place, index: usize) -> Item {
        Item::new(place, What::Kept(index))
    }

    /// It goes at the last step, after all the buttons that may.
    pub fn goes_last(self) -> Item {
        self.goes(5)
    }

    /// The item as one of a list, after its last space (`right`) or before it. After it the item is pinned
    /// and has no turn of its own to go.
    pub fn listed(self, right: bool) -> Item {
        Item {
            pinned: right,
            listed: true,
            goes: self.goes.filter(|_| !right),
            ..self
        }
    }

    fn new(place: Place, what: What) -> Item {
        Item {
            place,
            name: false,
            goes: None,
            what,
            pinned: false,
            listed: false,
            switch: None,
            stops: Vec::new(),
            button: None,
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
            let (place, goes) = (item.place, item.goes);
            let (pinned, listed, first) = (item.pinned, item.listed, item.button);
            let fellow = |next: &Item| next.switch.as_ref().is_some_and(|(its, _)| *its == of);
            let rest = std::iter::from_fn(|| items.next_if(fellow));
            let mut stops = Vec::new();
            let buttons = (std::iter::once(item).chain(rest))
                .inspect(|item| stops.extend(&item.stops))
                .filter_map(|item| match item.what {
                    What::Own(button) => Some(button),
                    What::Kept(_) | What::Space => None,
                })
                .collect();
            let switch = NewWidget::new(Switch { name, buttons });
            whole.push(Item {
                goes,
                pinned,
                listed,
                stops,
                button: first,
                ..Item::new(place, What::Own(switch.erased().to_pod()))
            });
        }
        Item::take_turns(&mut whole);
        whole
    }

    /// In a list, what has no turn to go gets one after today's steps: the left side from its end, then
    /// the right one from its beginning. One never goes: the last at the right edge, without a right side
    /// the first of the left.
    fn take_turns(items: &mut [Item]) {
        let stays = |item: &&mut Item| item.listed && item.goes.is_none();
        let (left, right): (Vec<_>, Vec<_>) =
            (items.iter_mut().filter(stays)).partition(|item| !item.pinned);
        let skipped = usize::from(right.is_empty());
        let left = left.into_iter().skip(skipped).rev();
        let last = right.len().saturating_sub(1);
        for (at, item) in left.chain(right.into_iter().take(last)).enumerate() {
            item.goes = Some(STEPS + at);
        }
    }

    fn goes(mut self, step: usize) -> Item {
        self.goes = Some(step);
        self
    }

    /// Whether it is left out at this step.
    fn gone(&self, step: usize) -> bool {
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
    step: usize,
    /// Where each of `items` stands since the last layout; none of one left out and of a space.
    boxes: Vec<Option<Rect>>,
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
            boxes: Vec::new(),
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

    /// The menu key found the focus on its `button`, whose box in the window is `at`: asks for the menu.
    pub fn ask_menu(this: &mut WidgetMut<'_, Self>, button: WidgetId, at: Rect) {
        this.ctx.submit_action::<ToolbarMenu>(ToolbarMenu {
            of: Some(button),
            at,
            key: true,
        });
    }

    /// Which items have their words up to the step [`ICONS`], and which after it. At the right side of a
    /// list a button goes by the run from it to the edge, all of it with words, whatever the step: so the
    /// same right end stands alike before any left side and after any other right one.
    fn worded(&self, words: &[Size], width: f64) -> [Vec<bool>; 2] {
        let mut worded = [true, false].map(|all| vec![all; self.items.len()]);
        let (mut run, mut after) = (0.0, None::<&Item>);
        for (at, (item, size)) in self.items.iter().zip(words).enumerate().rev() {
            if !(item.listed && item.pinned) {
                break;
            }
            run += size.width
                + after.map_or(0.0, |after| match item.place.group < after.place.group {
                    true => GROUPS,
                    false => GAP,
                });
            after = Some(item);
            for worded in &mut worded {
                if let Some(worded) = worded.get_mut(at) {
                    *worded = run <= width * WORDED;
                }
            }
        }
        worded
    }

    /// The left edges of what stands at this `step`, for the `sizes` of all, and the hairlines, each with
    /// how many spaces stand before it, and the row's end, the spaces taking nothing.
    fn places(&self, sizes: &[Size], step: usize) -> Places {
        let (mut places, mut lines) = (Vec::new(), Vec::new());
        let (mut end, mut last, mut spaces) = (0.0, None::<&Item>, 0);
        for (item, size) in self.items.iter().zip(sizes) {
            if matches!(item.what, What::Space) {
                // No hairline between what it parts.
                (last, spaces) = (None, spaces + 1);
            }
            if matches!(item.what, What::Space) || item.gone(step) {
                places.push(None);
                continue;
            }
            let gap = match last {
                Some(last) if last.place.group < item.place.group => {
                    lines.push((end + GROUPS / 2.0, spaces));
                    GROUPS
                }
                Some(last) if last.name => GROUPS,
                _ if item.place.apart && step == 0 => APART,
                _ => GAP,
            };
            places.push(Some((end + gap, spaces)));
            end += gap + size.width;
            last = Some(item);
        }
        (places, lines, end)
    }

    /// The row in a toolbar of this `width`, its items with their words and with their icons of these
    /// sizes.
    fn stand(&self, [words, icons]: [&[Size]; 2], width: f64) -> Stand {
        let of = |worded: Vec<bool>| -> Vec<Size> {
            let each = worded.iter().zip(words.iter().zip(icons));
            each.map(|(worded, (word, icon))| *if *worded { word } else { icon })
                .collect()
        };
        let [words, icons] = self.worded(words, width).map(of);
        let sizes = |step: usize| if step > ICONS { &icons } else { &words };
        let turns = self.items.iter().filter_map(|item| item.goes);
        let last = turns.fold(STEPS, |last, goes| last.max(goes + 1));
        let step = (0..last).find(|step| self.places(sizes(*step), *step).2 + GAP <= width);
        let step = step.unwrap_or(last);
        let (places, lines, end) = self.places(sizes(step), step);
        // Each space takes an equal share of the room left, whole pixels, and the last the rest: what
        // stands after it ends at the right edge.
        let spaces = self
            .items
            .iter()
            .filter(|item| matches!(item.what, What::Space));
        let spaces = spaces.count();
        let room = (width - GAP - end).max(0.0);
        let share = (room / spaces.max(1) as f64).floor();
        let moved = |(x, before): (f64, usize)| match before {
            0 => x,
            before if before == spaces => x + room,
            before => x + share * before as f64,
        };
        Stand {
            step,
            edges: (places.into_iter().map(|place| place.map(moved))).collect(),
            lines: lines.into_iter().map(moved).collect(),
            sizes: sizes(step).clone(),
        }
    }
}

/// What [`Toolbar::places`] says.
type Places = (Vec<Option<(f64, usize)>>, Vec<(f64, usize)>, f64);

/// The row as it stands at a width.
struct Stand {
    step: usize,
    /// The left edge of each item; none of one left out and of a space.
    edges: Vec<Option<f64>>,
    lines: Vec<f64>,
    sizes: Vec<Size>,
}

impl Widget for Toolbar {
    type Action = ToolbarMenu;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let PointerEvent::Down(press) = event else {
            return;
        };
        if !right_press(press) {
            return;
        }
        let at = ctx.local_position(press.state.position);
        let mut items = self.items.iter().zip(&self.boxes);
        let over = items.find(|(_, place)| place.is_some_and(|place| place.contains(at)));
        let over = over.map(|(item, _)| item);
        // A field has the menu of its text.
        if over.is_some_and(|item| matches!(item.what, What::Kept(_))) {
            return;
        }
        let at = ctx.to_window(at);
        ctx.submit_action::<ToolbarMenu>(ToolbarMenu {
            of: over.and_then(|item| item.button),
            at: Rect::from_points(at, at),
            key: false,
        });
        ctx.set_handled();
    }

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
                What::Space => Size::ZERO,
            });
            sizes.collect::<Vec<Size>>()
        });
        let Stand {
            step,
            edges,
            lines,
            sizes,
        } = self.stand([&words, &icons], size.width);
        (self.step, self.lines) = (step, lines);
        let boxes = edges.iter().zip(&sizes);
        let boxes = boxes.map(|(x, size)| Some(Rect::from_origin_size(((*x)?, 0.0), *size)));
        self.boxes = boxes.collect();
        for (index, pod) in self.kept.iter_mut().enumerate() {
            let its = |item: &Item| matches!(item.what, What::Kept(at) if at == index);
            if !self.items.iter().any(its) {
                ctx.set_stashed(pod, true);
            }
        }
        for ((item, size), x) in self.items.iter_mut().zip(sizes).zip(edges) {
            let pod = match &mut item.what {
                What::Own(pod) => pod,
                What::Kept(index) => match self.kept.get_mut(*index) {
                    Some(pod) => pod,
                    None => continue,
                },
                What::Space => continue,
            };
            ctx.set_stashed(pod, x.is_none());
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
            What::Space => None,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// At the right of a list the page field and its count have no turn of their own: they go after all
    /// of the left side, from the first on, and the last never.
    #[test]
    fn the_right_side_goes_after_the_left() {
        let place = Place {
            group: 0,
            apart: false,
            yields: 0,
        };
        let mut items = [
            Item::kept(place, 0).listed(false),
            Item::kept(place, 1).goes_last().listed(true),
            Item::count(place, "of 3").listed(true),
        ];
        Item::take_turns(&mut items);
        let goes = items.map(|item| item.goes);
        assert_eq!(goes, [Some(STEPS), Some(STEPS + 1), None]);
    }

    /// the left edge of each box and of each hairline at widths of the toolbar. A box is
    /// named by its letter and is 20 wide, one in capitals 40; `|` is a divider and `_` a space.
    #[test]
    fn the_spaces_share_the_room() {
        use crate::look::label;

        let stand = |row: &str, width: f64| {
            let last = row.rfind('_').unwrap_or(row.len());
            let (mut items, mut sizes, mut group) = (Vec::new(), Vec::new(), 0);
            for (at, what) in row.char_indices() {
                let place = Place {
                    group,
                    apart: false,
                    yields: 0,
                };
                match what {
                    '|' => group += 1,
                    '_' => {
                        items.push(Item::space());
                        sizes.push(Size::ZERO);
                    }
                    _ => {
                        let item = Item::new(
                            place,
                            What::Own(NewWidget::new(label("")).erased().to_pod()),
                        );
                        items.push(item.listed(at > last));
                        let width = if what.is_uppercase() { 40.0 } else { 20.0 };
                        sizes.push(Size::new(width, 20.0));
                    }
                }
            }
            let toolbar = Toolbar::new(Vec::new(), items, String::new());
            let stand = toolbar.stand([&sizes, &sizes], width);
            (stand
                .edges
                .into_iter()
                .zip(toolbar.items)
                .filter(|(_, item)| !matches!(item.what, What::Space)))
            .map(|(edge, _)| edge.unwrap_or(-1.0))
            .chain(stand.lines)
            .collect::<Vec<f64>>()
        };
        // Between two boxes and at either end 4, a hairline in the middle of 12; the table says -1 for a
        // box left out.
        assert_eq!([GAP, GROUPS], [4.0, 12.0]);
        let table: [(&str, f64, &[f64]); 14] = [
            // One before the last: it ends at the edge.
            ("ab_c", 200.0, &[4.0, 28.0, 176.0]),
            // Two that part three: 200 less 4 x 4 and 60 is 124.
            ("a_b_c", 200.0, &[4.0, 90.0, 176.0]),
            // Two in a row take two shares of three, and the last the odd pixel: 125 is 41, 41 and 43.
            ("a__b_c", 201.0, &[4.0, 110.0, 177.0]),
            // One at the left end; at the right one it changes nothing.
            ("_a", 200.0, &[176.0]),
            ("a_", 200.0, &[4.0]),
            // At both ends: in the middle.
            ("_a_", 200.0, &[90.0]),
            ("a_b_", 200.0, &[4.0, 102.0]),
            // A divider beside a space is not drawn, before it nor after it; one elsewhere is.
            ("a|_b", 200.0, &[4.0, 176.0]),
            ("a_|b|c", 200.0, &[4.0, 144.0, 176.0, 170.0]),
            // The room is nothing at 76, a divider beside it or none.
            ("a_b|_c", 76.0, &[4.0, 28.0, 52.0]),
            // One less: the last before the last space goes, and what stands after it stays at the edge.
            ("a_b_c", 75.0, &[4.0, -1.0, 51.0]),
            ("a_bc", 75.0, &[-1.0, 27.0, 51.0]),
            ("ab_C", 95.0, &[4.0, -1.0, 51.0]),
            // None after the last space: the first stays.
            ("ab_", 51.0, &[4.0, -1.0]),
        ];
        for (row, width, edges) in table {
            assert_eq!(stand(row, width), edges, "{row} at {width}");
        }
    }
}
