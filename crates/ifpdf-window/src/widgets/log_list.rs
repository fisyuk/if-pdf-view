//! The Timing Log window's list: our own widget at a
//! fixed row height that lays out and paints only the rows in view, with its own scroll bar and
//! the wheel. It owns the window's rows (`log_rows::LogRows`); the driver formats the rows near
//! the view (their texts need the session's tables), so the widget lays out text it was given.
//! Follow: at the bottom new rows scroll into view; scrolled up the view stays, its top row kept
//! by its number across the rows the ring drops; Pause is Follow off.

use std::collections::HashMap;
use std::ops::Range;

use ifpdf_ui::look;
use ifpdf_ui::look::size::by_text;
use ifpdf_view_commands::log_rows::{LogRows, RowText};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, BrushIndex, ChildrenIds, EventCtx, LayoutCtx, MeasureCtx, PaintCtx, PointerButton,
    PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, ScrollDelta, StyleSet, Widget,
    WidgetId, WidgetMut, render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Rect, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::parley::{FontContext, GenericFamily, Layout, LayoutContext, StyleProperty};
use masonry::peniko::Color;
use masonry::{TextAlign, TextAlignOptions};
use tracing::{Span, trace_span};

/// A row's height.
pub(crate) const ROW: f64 = look::size::TEXT_LINE + 2.0;
/// The scroll bar's width.
const BAR: f64 = 10.0;
/// The rows formatted around the view, so a scroll or a taller window finds their texts.
pub(crate) const MARGIN: usize = 64;

/// The columns' left edges and widths but the last (time, kind, what, lasts); details take
/// the rest.
const TIME: f64 = PAD + by_text(70.0);
const KIND: f64 = PAD + by_text(88.0);
const LASTS: f64 = PAD + by_text(70.0);
pub(crate) const PAD: f64 = look::size::GAP;

const TEXT: Color = look::color::TEXT;
const WHITE: Color = look::color::log::ON_ACTION;
const ACTION: Color = look::color::log::ACTION;
const SLOW: Color = look::color::log::SLOW;
const DETAILS: Color = look::color::NOTE;
const RULE: Color = look::color::log::RULE;
const THUMB: Color = look::color::log::THUMB;

/// The list told the driver its view moved: the rows near it are formatted again.
#[derive(Debug)]
pub(crate) struct Scrolled;

/// The column edges for a width: time, kind, what, lasts, details as `(x, width)`.
pub(crate) fn columns(width: f64) -> [(f64, f64); 5] {
    let rest = (width - BAR - TIME - KIND - LASTS).max(0.0);
    let what = rest * 0.45;
    let details = rest - what;
    let kind = TIME;
    let what_x = kind + KIND;
    let lasts = what_x + what;
    [
        (0.0, TIME),
        (kind, KIND),
        (what_x, what),
        (lasts, LASTS),
        (lasts + LASTS, details),
    ]
}

/// One row laid out: its place, its look, its cells.
struct Laid {
    y: f64,
    action: bool,
    slow: bool,
    cells: Vec<Layout<BrushIndex>>,
}

pub(crate) struct LogList {
    rows: LogRows,
    follow: bool,
    paused: bool,
    /// The number of the row at the top while not following.
    top: Option<u64>,
    size: Size,
    /// The rows' texts near the view, by row number.
    texts: HashMap<u64, RowText>,
    /// The texts are stale: the driver formats them again.
    dirty: bool,
    laid: Vec<Laid>,
    /// The rows laid out at the last layout, by its own count.
    count: usize,
    /// A drag of the scroll bar's thumb: where it began and the start then.
    drag: Option<(f64, usize)>,
    /// The wheel's or the trackpad's part of a row not scrolled yet, kept for the next event.
    wheel: f64,
}

impl LogList {
    pub(crate) fn new() -> LogList {
        LogList {
            rows: LogRows::new(),
            follow: true,
            paused: false,
            top: None,
            size: Size::ZERO,
            texts: HashMap::new(),
            dirty: true,
            laid: Vec::new(),
            count: 0,
            drag: None,
            wheel: 0.0,
        }
    }

    #[cfg(test)]
    pub(crate) fn rows(&self) -> &LogRows {
        &self.rows
    }

    /// The rows laid out at the last layout.
    #[cfg(test)]
    pub(crate) fn laid_out(&self) -> usize {
        self.count
    }

    #[cfg(test)]
    pub(crate) fn following(&self) -> bool {
        self.follow
    }

    #[cfg(test)]
    pub(crate) fn paused(&self) -> bool {
        self.paused
    }

    /// The rows the view holds, whole or cut.
    fn visible(&self) -> usize {
        ((self.size.height / ROW).ceil() as usize).max(1)
    }

    fn last_start(&self) -> usize {
        self.rows.shown_len().saturating_sub(self.visible())
    }

    /// The index of the shown row at the top.
    pub(crate) fn start(&self) -> usize {
        let last = self.last_start();
        match (self.follow, self.top) {
            (false, Some(top)) => match self.rows.shown_index(top) {
                Ok(index) | Err(index) => index.min(last),
            },
            _ => last,
        }
    }

    /// The number of the row at the top.
    pub(crate) fn top_number(&self) -> Option<u64> {
        self.rows.shown(self.start()).map(|(number, _)| number)
    }

    /// The rows in view.
    fn range(&self) -> Range<usize> {
        let start = self.start();
        start..(start + self.visible() + 1).min(self.rows.shown_len())
    }

    /// The rows to format: the view and a margin around it.
    pub(crate) fn wanted(&self) -> Range<usize> {
        let range = self.range();
        range.start.saturating_sub(MARGIN)..(range.end + MARGIN).min(self.rows.shown_len())
    }

    /// Moves the top to `start`: at the bottom (not paused) the list follows again.
    fn scroll_to(&mut self, start: usize) {
        let last = self.last_start();
        if start >= last && !self.paused {
            self.follow = true;
            self.top = None;
        } else {
            self.follow = false;
            let start = start.min(last);
            self.top = self.rows.shown(start).map(|(number, _)| number);
        }
    }

    /// Whether the texts must be formatted again.
    pub(crate) fn stale(&self) -> bool {
        self.dirty
            || self.wanted().any(|index| {
                self.rows
                    .shown(index)
                    .is_some_and(|(number, _)| !self.texts.contains_key(&number))
            })
    }

    /// The log's new events read at most every 250 ms, the front followed: the count
    /// read and the wake-up the read asks.
    pub(crate) fn read(
        this: &mut WidgetMut<'_, Self>,
        timing: &ifpdf_view_commands::timing::Timing,
        front: Option<u64>,
        now: std::time::Instant,
    ) -> (usize, Option<std::time::Instant>) {
        let list = &mut *this.widget;
        let before = list.rows.shown_len();
        list.rows.set_front(front);
        let read = list.rows.refresh(timing, now);
        if read > 0 || before != list.rows.shown_len() {
            list.dirty = true;
            this.ctx.request_layout();
        }
        (read, list.rows.take_wake())
    }

    /// The rows read and changed by `f` (the log's read, a chip, the source, Clear): the view
    /// keeps its top row by number.
    pub(crate) fn edit_rows<R>(
        this: &mut WidgetMut<'_, Self>,
        f: impl FnOnce(&mut LogRows) -> R,
    ) -> R {
        let out = f(&mut this.widget.rows);
        this.widget.dirty = true;
        this.ctx.request_layout();
        out
    }

    /// The texts of the rows near the view, formatted by the driver: after a scroll only the
    /// rows that have none; after the rows changed (a read completes rows in place) all.
    pub(crate) fn set_texts(
        this: &mut WidgetMut<'_, Self>,
        format: impl Fn(&ifpdf_view_commands::log_rows::Row) -> RowText,
    ) {
        let list = &mut *this.widget;
        let mut made = if list.dirty {
            HashMap::new()
        } else {
            std::mem::take(&mut list.texts)
        };
        let mut texts = HashMap::new();
        for index in list.wanted() {
            if let Some((number, row)) = list.rows.shown(index) {
                let text = made.remove(&number).unwrap_or_else(|| format(row));
                texts.insert(number, text);
            }
        }
        list.texts = texts;
        list.dirty = false;
        this.ctx.request_layout();
    }

    /// Pause: Follow off, the view kept; Resume: to the bottom, following.
    pub(crate) fn set_paused(this: &mut WidgetMut<'_, Self>, paused: bool) {
        let list = &mut *this.widget;
        if paused {
            let top = list.top_number();
            list.paused = true;
            list.follow = false;
            list.top = top;
        } else {
            list.paused = false;
            list.follow = true;
            list.top = None;
        }
        list.dirty = true;
        this.ctx.request_layout();
    }

    /// PageUp, PageDown, Home and End; whether the key was the list's.
    pub(crate) fn key(this: &mut WidgetMut<'_, Self>, key: ifpdf_view_commands::Key) -> bool {
        use ifpdf_view_commands::Key;
        let list = &mut *this.widget;
        let page = list.visible().saturating_sub(1).max(1);
        let start = list.start();
        let to = match key {
            Key::PageUp => start.saturating_sub(page),
            Key::PageDown => start + page,
            Key::Home => 0,
            Key::End => list.last_start(),
            _ => return false,
        };
        list.scroll_to(to);
        this.ctx.request_layout();
        this.ctx.submit_action::<Scrolled>(Scrolled);
        true
    }

    fn lay(
        font: &mut FontContext,
        layout: &mut LayoutContext<BrushIndex>,
        text: &str,
        monospace: bool,
    ) -> Layout<BrushIndex> {
        let mut styles = StyleSet::new(look::size::TEXT);
        look::text_styles(&mut styles);
        let mut builder = layout.ranged_builder(font, text, 1.0, true);
        for style in styles.inner().values() {
            builder.push_default(style.to_owned());
        }
        if monospace {
            builder.push_default(StyleProperty::from(GenericFamily::Monospace));
        }
        let mut built = Layout::new();
        builder.build_into(&mut built, text);
        built.break_all_lines(None);
        built.align(TextAlign::Start, TextAlignOptions::default());
        built
    }

    /// The scroll bar's thumb: its top and height.
    fn thumb(&self) -> (f64, f64) {
        let len = self.rows.shown_len().max(1) as f64;
        let height = self.size.height;
        let thumb = (height * self.visible() as f64 / len).clamp(20.0_f64.min(height), height);
        let last = self.last_start();
        let at = if last == 0 {
            0.0
        } else {
            (height - thumb) * self.start() as f64 / last as f64
        };
        (at, thumb)
    }
}

impl Widget for LogList {
    type Action = Scrolled;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Scroll(scroll) => {
                let rows = match scroll.delta {
                    ScrollDelta::LineDelta(_, y) => -f64::from(y) * 3.0,
                    ScrollDelta::PageDelta(_, y) => -f64::from(y) * self.visible() as f64,
                    // ui-events' pixels are physical; the rows are logical.
                    ScrollDelta::PixelDelta(position) => -position.y / ctx.scale_factor() / ROW,
                };
                // A trackpad's small steps add up: the part of a row is kept for the next
                // event, dropped when the direction turns.
                if self.wheel * rows < 0.0 {
                    self.wheel = 0.0;
                }
                self.wheel += rows;
                let whole = self.wheel.trunc();
                self.wheel -= whole;
                let rows = whole as i64;
                if rows != 0 {
                    let start = self.start() as i64 + rows;
                    self.scroll_to(usize::try_from(start.max(0)).unwrap_or(0));
                    ctx.request_layout();
                    ctx.submit_action::<Scrolled>(Scrolled);
                }
                ctx.set_handled();
            }
            PointerEvent::Down(down) if down.button == Some(PointerButton::Primary) => {
                let at = ctx.local_position(down.state.position);
                if at.x < self.size.width - BAR {
                    return;
                }
                let (top, thumb) = self.thumb();
                if at.y < top || at.y > top + thumb {
                    let last = self.last_start() as f64;
                    let along = ((at.y - thumb / 2.0) / (self.size.height - thumb).max(1.0))
                        .clamp(0.0, 1.0);
                    self.scroll_to((along * last).round() as usize);
                }
                self.drag = Some((at.y, self.start()));
                ctx.capture_pointer();
                ctx.request_layout();
                ctx.submit_action::<Scrolled>(Scrolled);
                ctx.set_handled();
            }
            PointerEvent::Move(moved) => {
                if let Some((from, start)) = self.drag {
                    let y = ctx.local_position(moved.current.position).y;
                    let (_, thumb) = self.thumb();
                    let last = self.last_start() as f64;
                    let rows = (y - from) / (self.size.height - thumb).max(1.0) * last;
                    let to = (start as f64 + rows).round().max(0.0) as usize;
                    self.scroll_to(to);
                    ctx.request_layout();
                    ctx.submit_action::<Scrolled>(Scrolled);
                    ctx.set_handled();
                }
            }
            PointerEvent::Up(_) | PointerEvent::Cancel(_) => self.drag = None,
            _ => {}
        }
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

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
        let range = self.range();
        let start = range.start;
        // Following, the last row sits on the bottom edge.
        let offset = if self.start() == self.last_start() && self.rows.shown_len() >= self.visible()
        {
            size.height - (self.rows.shown_len() - start) as f64 * ROW
        } else {
            0.0
        };
        let (font, layout) = ctx.text_contexts();
        let mut laid = Vec::new();
        for index in range {
            let Some((number, _)) = self.rows.shown(index) else {
                break;
            };
            let y = offset + (index - start) as f64 * ROW;
            let Some(text) = self.texts.get(&number) else {
                laid.push(Laid {
                    y,
                    action: false,
                    slow: false,
                    cells: Vec::new(),
                });
                continue;
            };
            // The time and lasts in the monospace family, so their digits line up.
            let cells = [
                (&text.time, true),
                (&text.kind, false),
                (&text.what, false),
                (&text.lasts, true),
                (&text.details, false),
            ];
            let cells = cells
                .iter()
                .map(|(text, mono)| Self::lay(font, layout, text, *mono))
                .collect();
            laid.push(Laid {
                y,
                action: text.action,
                slow: text.slow,
                cells,
            });
        }
        self.count = laid.len();
        self.laid = laid;
        ctx.set_clip_path(size.to_rect());
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let width = self.size.width;
        let columns = columns(width);
        for row in &self.laid {
            if row.action {
                painter.fill_rect(Rect::new(0.0, row.y, width - BAR, row.y + ROW), ACTION);
            }
            for (column, (cell, (x, cell_width))) in row.cells.iter().zip(columns).enumerate() {
                let color = match column {
                    3 if row.slow => SLOW,
                    4 => DETAILS,
                    _ if row.action => WHITE,
                    _ => TEXT,
                };
                let height = f64::from(cell.height());
                let y = row.y + ((ROW - height) / 2.0).max(0.0);
                // The time and lasts right-aligned.
                let left = if column == 0 || column == 3 {
                    x + cell_width - PAD / 2.0 - f64::from(cell.width())
                } else {
                    x + PAD / 2.0
                };
                let clip = Rect::new(x, row.y, x + cell_width - PAD / 2.0, row.y + ROW);
                painter.push_fill_clip(clip);
                render_text(
                    painter,
                    Affine::translate((left, y)),
                    cell,
                    &[color.into()],
                    true,
                );
                painter.pop_clip();
            }
        }
        // The scroll bar.
        let track = Rect::new(width - BAR, 0.0, width, self.size.height);
        painter.fill_rect(track, RULE);
        if self.rows.shown_len() > self.visible() {
            let (at, thumb) = self.thumb();
            let thumb = Rect::new(width - BAR + 2.0, at, width - 2.0, at + thumb);
            painter.fill_rect(thumb, THUMB);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Log
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        _node: &mut Node,
    ) {
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("LogList", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_view_commands::timing::{Event, Value};
    use ifpdf_view_commands::{Key, Language, Registrar, ViewExtension};
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::{LogList, ROW};
    use crate::testing::default_property_set;

    /// Action rows (`refused`, no window) numbered from `from`.
    fn rows(from: u64, count: u64) -> Vec<Arc<Event>> {
        (from..from + count)
            .map(|n| {
                Arc::new(Event {
                    t: n as f64,
                    name: "refused",
                    fields: vec![("code", Value::Code("page.range"))],
                })
            })
            .collect()
    }





    #[test]
    fn the_list_bounds() {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let texts = registrar.text_tables();
        let mut params = TestHarnessParams::default();
        params.window_size = (900, 480).into();
        let list = masonry::core::NewWidget::new(LogList::new());
        let mut harness = TestHarness::create_with(default_property_set(), list, params);
        let format = |list: &mut masonry::core::WidgetMut<'_, LogList>| {
            if list.widget.stale() {
                LogList::set_texts(list, |row| {
                    row.text(texts, &Language::ENGLISH, &mut Vec::new())
                });
            }
        };
        harness.edit_root_widget(|mut list| {
            LogList::edit_rows(&mut list, |rows| rows.take(0, self::rows(0, 32_768)));
            format(&mut list);
        });
        let _ = harness.render();
        let visible = (480.0 / ROW) as usize;
        let laid = harness.root_widget().inner().laid_out();
        assert!(laid > 0 && laid <= visible + 2, "laid out {laid} rows");

        // Not following, row r at the top.
        harness.edit_root_widget(|mut list| {
            LogList::key(&mut list, Key::Home);
            for _ in 0..10 {
                LogList::key(&mut list, Key::PageDown);
            }
        });
        let top = |harness: &TestHarness<LogList>| harness.root_widget().inner().top_number();
        let r = top(&harness).expect("a top row");
        assert!(!harness.root_widget().inner().following());
        harness.edit_root_widget(|mut list| {
            LogList::edit_rows(&mut list, |rows| rows.take(r - 5, rows_after(32_768, 5)));
        });
        assert_eq!(top(&harness), Some(r), "r kept at the top across the drop");
        harness.edit_root_widget(|mut list| {
            LogList::edit_rows(&mut list, |rows| rows.take(r + 7, rows_after(32_773, 12)));
        });
        assert_eq!(
            top(&harness),
            Some(r + 7),
            "r dropped: the oldest kept row on top"
        );

        // Pause keeps the top while rows come; Resume shows the last row.
        harness.edit_root_widget(|mut list| {
            LogList::key(&mut list, Key::End);
            LogList::set_paused(&mut list, true);
        });
        let paused = top(&harness);
        assert!(harness.root_widget().inner().paused());
        harness.edit_root_widget(|mut list| {
            LogList::edit_rows(&mut list, |rows| rows.take(r + 7, rows_after(32_785, 40)));
        });
        assert_eq!(top(&harness), paused, "Pause: the top unchanged");
        harness.edit_root_widget(|mut list| LogList::set_paused(&mut list, false));
        let list = harness.root_widget().inner();
        let last = list.rows().shown_len() - 1;
        assert!(list.following());
        assert!(
            list.start() + visible > last,
            "Resume: the last row in view"
        );
    }

    fn rows_after(from: u64, count: u64) -> Vec<Arc<Event>> {
        rows(from, count)
    }
}
