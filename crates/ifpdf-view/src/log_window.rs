//! The Timing Log window: an application window
//! that shows the timing log line by line. Its root draws the bar (the chips, Pause, Clear,
//! Save… and the last save's end) in one row, or in two when one does not fit (Masonry's `Flex`
//! does not wrap), and the table's header, and lays out the list (`widgets/log_list.rs`) below.
//! The bar's controls are the window's own view state, no commands but Save….

use ifpdf_view_commands::log_rows::{Kind, Row, RowText};
use ifpdf_view_commands::timing::Timing;
use ifpdf_view_commands::{Language, TextKey, Texts};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, BrushIndex, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, NewWidget, PaintCtx,
    PointerButton, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, StyleSet, Widget,
    WidgetId, WidgetMut, WidgetPod, WidgetTag, render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Rect, RoundedRect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::parley::{FontContext, Layout, LayoutContext};
use masonry::peniko::Color;
use masonry::{TextAlign, TextAlignOptions, theme};
use tracing::{Span, trace_span};

use crate::view::Tree;
use crate::widgets::log_list::{LogList, columns};

/// The window's first inner size and its least.
pub(crate) const SIZE: (f64, f64) = (900.0, 480.0);
pub(crate) const MIN_SIZE: (f64, f64) = (560.0, 240.0);

pub(crate) const ROOT: WidgetTag<LogRoot> = WidgetTag::named("log window");
pub(crate) const LIST: WidgetTag<LogList> = WidgetTag::named("log list");

/// A bar row's height, an item's, the header's.
const BAR_ROW: f64 = 34.0;
const ITEM: f64 = 24.0;
const HEADER: f64 = 24.0;
const MARGIN: f64 = 8.0;
const GAP: f64 = 6.0;
const ITEM_PAD: f64 = 10.0;

/// The layout's colors.
const WINDOW: Color = Color::from_rgb8(0x26, 0x26, 0x26);
const TEXT: Color = Color::from_rgb8(0xdd, 0xdd, 0xdd);
const RULE: Color = Color::from_rgb8(0x3a, 0x3a, 0x3a);
const HEADER_TEXT: Color = Color::from_rgb8(0x99, 0x99, 0x99);
const CHIP_BORDER: Color = Color::from_rgb8(0x55, 0x55, 0x55);
const CHIP_ON: Color = Color::from_rgb8(0x3d, 0x5f, 0x9e);
const WHITE: Color = Color::from_rgb8(0xff, 0xff, 0xff);

/// What a click on the bar asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogAct {
    Chip(Kind),
    Pause,
    Clear,
    Save,
}

/// A bar's item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Chip(Kind),
    Pause,
    Clear,
    Save,
    Status,
}

/// The bar's and header's texts in the window's language.
#[derive(Clone, Debug, Default)]
pub(crate) struct BarTexts {
    chips: Vec<String>,
    pause: String,
    resume: String,
    clear: String,
    save: String,
    columns: Vec<String>,
    /// The language of the texts: a change makes them again.
    language: Option<Language>,
}

impl BarTexts {
    pub(crate) fn new(texts: &Texts, language: &Language) -> BarTexts {
        let text = |id: String| {
            texts
                .get(language, &TextKey::message(id.as_str()), &[])
                .unwrap_or(id)
        };
        BarTexts {
            chips: Kind::ALL
                .iter()
                .map(|kind| text(format!("log-kinds-{}", kind.id())))
                .collect(),
            pause: text("log-window-pause".into()),
            resume: text("log-window-resume".into()),
            clear: text("log-window-clear".into()),
            save: text("log-window-save".into()),
            columns: ["time", "kind", "what", "lasts", "details"]
                .iter()
                .map(|column| text(format!("log-column-{column}")))
                .collect(),
            language: Some(language.clone()),
        }
    }
}

pub(crate) struct LogRoot {
    list: WidgetPod<LogList>,
    texts: BarTexts,
    /// The chips on, one bit a kind (as `LogRows`).
    on: Vec<bool>,
    paused: bool,
    /// The front document window's last save's or report's end.
    status: String,
    /// The bar's items laid out: their places and texts.
    items: Vec<(Item, Rect, Layout<BrushIndex>)>,
    header: Vec<Layout<BrushIndex>>,
    /// The bar's rows: one or two.
    bar_rows: usize,
    size: Size,
}

impl LogRoot {
    /// The bar's item `item`'s place, for the tests.
    #[cfg(test)]
    fn place(&self, item: Item) -> Option<Rect> {
        self.items
            .iter()
            .find(|(other, _, _)| *other == item)
            .map(|(_, rect, _)| *rect)
    }

    /// The front document window's last end shown on the bar.
    /// The bar's and header's texts in `language`, made again when it changed;
    /// whether they were.
    pub(crate) fn set_language(
        this: &mut WidgetMut<'_, Self>,
        texts: &Texts,
        language: &Language,
    ) -> bool {
        if this.widget.texts.language.as_ref() == Some(language) {
            return false;
        }
        this.widget.texts = BarTexts::new(texts, language);
        this.ctx.request_layout();
        true
    }

    pub(crate) fn set_status(this: &mut WidgetMut<'_, Self>, status: String) {
        if this.widget.status != status {
            this.widget.status = status;
            this.ctx.request_layout();
        }
    }

    pub(crate) fn chip_on(&self, kind: Kind) -> bool {
        self.on.get(kind as usize).copied().unwrap_or(false)
    }

    pub(crate) fn paused(&self) -> bool {
        self.paused
    }

    fn lay(
        font: &mut FontContext,
        layout: &mut LayoutContext<BrushIndex>,
        text: &str,
    ) -> Layout<BrushIndex> {
        let mut styles = StyleSet::new(theme::TEXT_SIZE_NORMAL);
        theme::default_text_styles(&mut styles);
        let mut builder = layout.ranged_builder(font, text, 1.0, true);
        for style in styles.inner().values() {
            builder.push_default(style.to_owned());
        }
        let mut built = Layout::new();
        builder.build_into(&mut built, text);
        built.break_all_lines(None);
        built.align(TextAlign::Start, TextAlignOptions::default());
        built
    }

    fn top(&self) -> f64 {
        self.bar_rows as f64 * BAR_ROW + HEADER
    }
}

/// The window's root: the bar, the header, the list.
pub(crate) fn root(texts: BarTexts) -> NewWidget<LogRoot> {
    let on = Kind::ALL
        .iter()
        .map(|kind| matches!(kind, Kind::Actions | Kind::Engine))
        .collect();
    NewWidget::new(LogRoot {
        list: NewWidget::new(LogList::new()).with_tag(LIST).to_pod(),
        texts,
        on,
        paused: false,
        status: String::new(),
        items: Vec::new(),
        header: Vec::new(),
        bar_rows: 1,
        size: Size::ZERO,
    })
    .with_tag(ROOT)
}

/// The window refreshed from the log: the new events read at most every 250 ms, the front
/// document window's `w` followed, the rows near the view formatted when they changed, the
/// last end shown; the wake-up a read within the 250 ms asks.
pub(crate) fn refresh(
    tree: &mut impl Tree,
    timing: &Timing,
    texts: &Texts,
    language: &Language,
    (front, status): (Option<u64>, String),
    now: std::time::Instant,
) -> Option<std::time::Instant> {
    let changed = tree.edit(ROOT, |mut root| {
        LogRoot::set_status(&mut root, status);
        LogRoot::set_language(&mut root, texts, language)
    });
    tree.edit(LIST, |mut list| {
        if changed {
            // Every row's texts made again in the new language.
            LogList::edit_rows(&mut list, |_| ());
        }
        let (_, wake) = LogList::read(&mut list, timing, front, now);
        format(&mut list, texts, language);
        wake
    })
}

/// A click on the bar applied to the list: a chip, Pause, Clear; `true` for Save…, which
/// the driver runs as `log.save` in the front document window.
pub(crate) fn act(tree: &mut impl Tree, act: LogAct) -> bool {
    match act {
        LogAct::Chip(kind) => {
            let on = tree.edit(ROOT, |root| root.widget.chip_on(kind));
            tree.edit(LIST, |mut list| {
                LogList::edit_rows(&mut list, |rows| rows.set_on(kind, on));
            });
        }
        LogAct::Pause => {
            let paused = tree.edit(ROOT, |root| root.widget.paused());
            tree.edit(LIST, |mut list| LogList::set_paused(&mut list, paused));
        }
        LogAct::Clear => {
            tree.edit(LIST, |mut list| {
                LogList::edit_rows(&mut list, |rows| rows.clear())
            });
        }
        LogAct::Save => return true,
    }
    false
}

/// The rows near the view formatted again, if they are stale.
pub(crate) fn format(list: &mut WidgetMut<'_, LogList>, texts: &Texts, language: &Language) {
    if list.widget.stale() {
        let row_text = |row: &Row| -> RowText { row.text(texts, language, &mut Vec::new()) };
        LogList::set_texts(list, row_text);
    }
}

impl Widget for LogRoot {
    type Action = LogAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        if let PointerEvent::Down(down) = event
            && down.button == Some(PointerButton::Primary)
        {
            let at = ctx.local_position(down.state.position);
            let hit = self.items.iter().find(|(_, rect, _)| rect.contains(at));
            let act = match hit.map(|(item, _, _)| *item) {
                Some(Item::Chip(kind)) => LogAct::Chip(kind),
                Some(Item::Pause) => LogAct::Pause,
                Some(Item::Clear) => LogAct::Clear,
                Some(Item::Save) => LogAct::Save,
                Some(Item::Status) | None => return,
            };
            match act {
                LogAct::Chip(kind) => {
                    if let Some(on) = self.on.get_mut(kind as usize) {
                        *on = !*on;
                    }
                }
                LogAct::Pause => self.paused = !self.paused,
                LogAct::Clear | LogAct::Save => {}
            }
            ctx.request_layout();
            ctx.submit_action::<LogAct>(act);
            ctx.set_handled();
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.list);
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
        self.size = size;
        let (font, layout) = ctx.text_contexts();
        let texts = &self.texts;
        let mut chips = Vec::new();
        for (kind, text) in Kind::ALL.iter().zip(&texts.chips) {
            chips.push((Item::Chip(*kind), Self::lay(font, layout, text)));
        }
        let pause = if self.paused {
            &texts.resume
        } else {
            &texts.pause
        };
        let mut rest = vec![
            (Item::Pause, Self::lay(font, layout, pause)),
            (Item::Clear, Self::lay(font, layout, &texts.clear)),
            (Item::Save, Self::lay(font, layout, &texts.save)),
        ];
        if !self.status.is_empty() {
            rest.push((Item::Status, Self::lay(font, layout, &self.status)));
        }
        let width_of = |(item, text): &(Item, Layout<BrushIndex>)| {
            let pad = if *item == Item::Status { 0.0 } else { ITEM_PAD };
            f64::from(text.width()) + 2.0 * pad
        };
        let group = |items: &[(Item, Layout<BrushIndex>)]| {
            items.iter().map(width_of).sum::<f64>() + GAP * items.len().saturating_sub(1) as f64
        };
        let (chips_width, rest_width) = (group(&chips), group(&rest));
        // One row when the chips and the rest fit beside each other, else two.
        self.bar_rows = if MARGIN * 2.0 + chips_width + GAP * 3.0 + rest_width <= size.width {
            1
        } else {
            2
        };
        let mut items = Vec::new();
        let mut place = |row: usize, from: f64, list: Vec<(Item, Layout<BrushIndex>)>| {
            let mut x = from;
            let y = row as f64 * BAR_ROW + (BAR_ROW - ITEM) / 2.0;
            for entry in list {
                let width = width_of(&entry);
                items.push((entry.0, Rect::new(x, y, x + width, y + ITEM), entry.1));
                x += width + GAP;
            }
        };
        place(0, MARGIN, chips);
        let rest_row = self.bar_rows - 1;
        place(rest_row, size.width - MARGIN - rest_width, rest);
        self.items = items;
        self.header = texts
            .columns
            .iter()
            .map(|text| Self::lay(font, layout, text))
            .collect();
        let top = self.top();
        let list = Size::new(size.width, (size.height - top).max(0.0));
        ctx.run_layout(&mut self.list, list);
        ctx.place_child(&mut self.list, (0.0, top).into());
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let size = self.size;
        painter.fill_rect(size.to_rect(), WINDOW);
        for (item, rect, text) in &self.items {
            let on = match item {
                Item::Chip(kind) => self.chip_on(*kind),
                _ => false,
            };
            let mut color = TEXT;
            if *item != Item::Status {
                let shape = RoundedRect::from_rect(*rect, ITEM / 2.0);
                if on {
                    painter.fill(shape, CHIP_ON).draw();
                    color = WHITE;
                }
                painter.stroke(shape, &Stroke::new(1.0), CHIP_BORDER).draw();
            }
            let pad = if *item == Item::Status { 0.0 } else { ITEM_PAD };
            let y = rect.y0 + (rect.height() - f64::from(text.height())) / 2.0;
            render_text(
                painter,
                Affine::translate((rect.x0 + pad, y)),
                text,
                &[color.into()],
                true,
            );
        }
        let bar = self.bar_rows as f64 * BAR_ROW;
        let rule = |painter: &mut Painter<'_>, y: f64| {
            painter.fill_rect(Rect::new(0.0, y - 1.0, size.width, y), RULE);
        };
        rule(painter, bar);
        let header = self.header.iter().zip(columns(size.width)).enumerate();
        for (column, (text, (x, width))) in header {
            let y = bar + (HEADER - f64::from(text.height())) / 2.0;
            // The time and lasts right-aligned, as their rows.
            let left = if column == 0 || column == 3 {
                x + width - 4.0 - f64::from(text.width())
            } else {
                x + 4.0
            };
            render_text(
                painter,
                Affine::translate((left, y)),
                text,
                &[HEADER_TEXT.into()],
                true,
            );
        }
        rule(painter, self.top());
    }

    fn accessibility_role(&self) -> Role {
        Role::Group
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        _node: &mut Node,
    ) {
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.list.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("LogRoot", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_view_commands::log_rows::Kind;
    use ifpdf_view_commands::timing::{Event, Value};
    use ifpdf_view_commands::{Language, Registrar, ViewExtension};
    use masonry::core::{FromDynWidget, PointerButton, Widget, WidgetId, WidgetMut, WidgetTag};
    use masonry::theme::default_property_set;
    use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};

    use super::{BarTexts, Item, LIST, LogAct, LogRoot, ROOT, act, format, root};
    use crate::widgets::log_list::LogList;

    impl crate::view::Tree for TestHarness<LogRoot> {
        fn edit<W: Widget + FromDynWidget + ?Sized, R>(
            &mut self,
            tag: WidgetTag<W>,
            f: impl FnOnce(WidgetMut<'_, W>) -> R,
        ) -> R {
            self.edit_widget(tag, f)
        }

        fn edit_id<R>(
            &mut self,
            id: WidgetId,
            f: impl FnOnce(WidgetMut<'_, dyn Widget>) -> R,
        ) -> Option<R> {
            self.try_get_widget_with_id(id)?;
            Some(self.edit_widget_with_id(id, f))
        }
    }

    fn event(t: f64, name: &'static str, fields: Vec<(&'static str, Value)>) -> Arc<Event> {
        Arc::new(Event { t, name, fields })
    }

    /// The events of a window's zooms: per zoom its action and view, a pass asked, a plates
    /// job and its end, pictures placed, a milestone, the action's end; the fourth job slow.
    fn events() -> Vec<Arc<Event>> {
        let int = |v: u64| Value::Int(v as i64);
        let mut events = Vec::new();
        for a in 0..12_u64 {
            let t = 1000.0 * a as f64;
            let w = || ("w", int(1));
            let zoom = 100.0 * f64::from(1 << (a % 4));
            events.push(event(
                t,
                "action",
                vec![
                    w(),
                    ("a", int(a)),
                    ("command", Value::Text("view.zoom.in".into())),
                ],
            ));
            events.push(event(
                t + 1.0,
                "view",
                vec![
                    w(),
                    ("a", int(a)),
                    ("page", int(1)),
                    ("zoom", Value::Num(zoom)),
                ],
            ));
            events.push(event(
                t + 2.0,
                "need",
                vec![
                    w(),
                    ("a", int(a)),
                    ("why", Value::Code("zoom")),
                    ("ppi", int(288)),
                ],
            ));
            events.push(event(
                t + 3.0,
                "job",
                vec![
                    w(),
                    ("a", int(a)),
                    ("id", int(a)),
                    ("kind", Value::Code("plates")),
                    ("pass", Value::Code("quick")),
                    ("ppi", int(288)),
                    ("cells", int(6)),
                ],
            ));
            let job_ms = if a == 10 { 1250.0 } else { 84.5 };
            events.push(event(
                t + 90.0,
                "job.end",
                vec![
                    w(),
                    ("a", int(a)),
                    ("id", int(a)),
                    ("kind", Value::Code("plates")),
                    ("outcome", Value::Code("finished")),
                    ("job_ms", Value::Ms(job_ms)),
                    ("threads", int(4)),
                    ("threads_busy", int(4)),
                    ("engine_ms", Value::Ms(80.0)),
                ],
            ));
            events.push(event(
                t + 91.0,
                "placed",
                vec![
                    w(),
                    ("a", int(a)),
                    ("pictures", int(6)),
                    ("cells", int(6)),
                    ("k", int(1)),
                ],
            ));
            events.push(event(
                t + 92.0,
                "milestone",
                vec![
                    w(),
                    ("a", int(a)),
                    ("name", Value::Code("screen")),
                    ("ms", Value::Ms(92.0)),
                    ("k", int(1)),
                ],
            ));
            events.push(event(
                t + 95.0,
                "action.end",
                vec![
                    w(),
                    ("a", int(a)),
                    ("outcome", Value::Code("done")),
                    ("calls", int(1)),
                    ("engine_ms", Value::Ms(80.0)),
                    ("frames", int(3)),
                    ("log_ms", Value::Ms(0.1)),
                ],
            ));
        }
        events
    }

    fn harness(width: u32, texts: &ifpdf_view_commands::Texts) -> TestHarness<LogRoot> {
        let mut params = TestHarnessParams::default();
        params.window_size = (width, 480).into();
        params.max_screenshot_size = 160 * 1024;
        let bar = BarTexts::new(texts, &Language::RUSSIAN);
        let mut harness = TestHarness::create_with(default_property_set(), root(bar), params);
        harness.edit_widget(LIST, |mut list| {
            LogList::edit_rows(&mut list, |rows| {
                rows.set_front(Some(1));
                rows.take(0, events());
            });
            format(&mut list, texts, &Language::RUSSIAN);
        });
        harness
    }

    /// Save… inside the window, and no item of the bar over another (a bar of one row too
    /// narrow for it would put its right group over the chips).
    fn save_inside(harness: &TestHarness<LogRoot>, width: f64) -> bool {
        let root = harness.get_widget(ROOT);
        let save = root.inner().place(Item::Save);
        let places: Vec<_> = root
            .inner()
            .items
            .iter()
            .map(|(_, rect, _)| *rect)
            .collect();
        let apart = places.iter().enumerate().all(|(i, a)| {
            places
                .iter()
                .skip(i + 1)
                .all(|b| a.intersect(*b).area() <= 0.0)
        });
        apart && save.is_some_and(|save| save.x1 <= width && save.x0 >= 0.0)
    }

    /// the window's picture in Russian at 900 × 480: the bar with Actions and Engine on,
    /// the header, the action rows highlighted, a slow lasts in orange, the last row at the
    /// bottom; Save… inside the window at 900 and at 560 (two rows); a click on Tiles shows the
    /// `need` and `placed` rows.
    #[test]
    fn log_window_picture() {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let texts = registrar.text_tables();
        let mut harness = harness(900, texts);
        assert_render_snapshot!(harness, "log_window_1");
        assert!(save_inside(&harness, 900.0), "Save… inside at 900");
        let narrow = harness_narrow(texts);
        assert!(save_inside(&narrow, 560.0), "Save… inside at 560");

        let shown =
            |harness: &TestHarness<LogRoot>| harness.get_widget(LIST).inner().rows().shown_len();
        let before = shown(&harness);
        let tiles = harness
            .get_widget(ROOT)
            .inner()
            .place(Item::Chip(Kind::Tiles))
            .expect("the Tiles chip");
        harness.mouse_move(tiles.center());
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        let (clicked, _) = harness.pop_action::<LogAct>().expect("a chip's action");
        assert_eq!(clicked, LogAct::Chip(Kind::Tiles));
        assert!(!act(&mut harness, clicked));
        assert_eq!(shown(&harness), before + 2 * 12, "the need and placed rows");
    }

    fn harness_narrow(texts: &ifpdf_view_commands::Texts) -> TestHarness<LogRoot> {
        harness(560, texts)
    }
}
