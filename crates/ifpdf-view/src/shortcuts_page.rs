//! The keyboard's part of the tab Controls of the Settings window:
//! the page of the keyboard shortcuts:
//! the field that finds a row by its name or by its keys, over what
//! scrolls, and the rows a key can run with their keys in effect. The page is not made of `Content`:
//! no kind of it is a cell that waits for keys.

use std::sync::Arc;

use ifpdf_ui::look;
use ifpdf_ui::look::size::{self, CORNERS_CELL, by_text};
use ifpdf_view_commands::{
    Chord, Invocation, KEYS_BACK, KEYS_DELETE, KEYS_DUPLICATE, KEYS_EXPORT, KEYS_GIVE, KEYS_IMPORT,
    KEYS_RENAME, KEYS_SET, Key, KeySet, KeysNote, Language, MenuId, Mods, Platform, Refusal, RowId,
    Session, Shortcuts, TextKey, Texts, menu_title,
};
use masonry::accesskit::{Action, Live, Node, Role};
use masonry::core::keyboard::{Code, Key as Logical, KeyState, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, CollectionWidget, ErasedAction, EventCtx, KeyboardEvent,
    LayoutCtx, MeasureCtx, NewWidget, PaintCtx, PointerButton, PointerEvent, PropertiesMut,
    PropertiesRef, RegisterCtx, StyleProperty, TextEvent, Update, UpdateCtx, Widget, WidgetId,
    WidgetMut, WidgetPod,
};
use masonry::imaging::Painter;
use masonry::kurbo::{
    Arc as Turn, Axis, BezPath, Cap, Point, Rect, RoundedRect, Size, Stroke, Vec2,
};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::peniko::Color;
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{ContentColor, Gap, LineBreaking, Padding};
use masonry::widgets::{Flex, Label, TextAction};
use serde_json::json;
use tracing::{Span, trace_span};

use crate::content::run_of;
use crate::frame::Focus;
use crate::settings_window::{BODY, HEAD, SCROLL};
use crate::view::Tree;
use crate::widgets::combo_box::{ComboAct, ComboBox};
use crate::widgets::elided::Elided;
use crate::widgets::menu_bar::Row;
use crate::widgets::ring;
use crate::widgets::scroll::Scroll;
use crate::widgets::text_edit::{TextBox, TextEdit};

/// The layout's colors.
const TEXT: Color = look::color::keys::TEXT;
const GRAY: Color = look::color::CAPTION;
const NONE: Color = look::color::keys::NONE;
const EDGE: Color = look::color::BORDER;
const GROUND: Color = look::color::keys::GROUND;
const OFF_EDGE: Color = look::color::keys::OFF_EDGE;
const OWN: Color = look::color::keys::OWN;
const OWN_EDGE: Color = look::color::keys::OWN_EDGE;
const WAIT: Color = look::color::keys::WAIT;
const WAIT_EDGE: Color = look::color::keys::WAIT_EDGE;
const CHOSEN: Color = look::color::keys::CHOSEN;
const ASK: Color = look::color::keys::ASK;
const HOVER: Color = look::color::keys::HOVER;

const SIDE: f64 = 18.0;
/// The width of a line.
const LINE: f64 = size::LINE.get();
const ROW: f64 = CELL + size::GAP;
const CELL: f64 = size::CELL;
/// The layout's 74 and what the Russian word of a row without keys needs over it, so that the
/// cells stand in one column.
const CELL_LEAST: f64 = 2.0 * CELL_PAD + by_text(62.0);
const CELL_PAD: f64 = 10.0;
const BACK: f64 = size::SERVICE_BUTTON;
const STRIP_OVER: f64 = 2.0;
const STRIP_UNDER: f64 = 10.0;
const CAPTION_OVER: f64 = size::GAP_LARGE;
const CAPTION_UNDER: f64 = size::GAP_SMALL;
/// The room over the text of the search field; under the bar of the sets, whose row stands over that
/// field.
const FIND_PAD: f64 = 5.0;
const SETS_UNDER: f64 = 6.0;

/// ↺ around `center`, drawn, for not every system's font has it: most of a circle, open at the top
/// left, and the head of the arrow there.
fn arrow(center: Point) -> (Turn, BezPath) {
    const RADIUS: f64 = 5.0;
    let from = (-130.0_f64).to_radians();
    let sweep = 290.0_f64.to_radians();
    let turn = Turn::new(center, (RADIUS, RADIUS), from, sweep, 0.0);
    let at = center + Vec2::from_angle(from) * RADIUS;
    let mut head = BezPath::new();
    head.move_to(at + Vec2::new(-3.0, -2.5));
    head.line_to(at + Vec2::new(-2.0, 3.5));
    head.line_to(at + Vec2::new(3.5, 1.0));
    head.close_path();
    (turn, head)
}

/// A button of a row pressed: its cell, or ↺.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeysPressed;

/// The focus of a button of a row, or a strip that came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeysFocus {
    /// The button took it, or the strip came: the window scrolls it into view.
    Came,
    /// The button lost it.
    Went,
    /// The window lost the keys while the button had the focus.
    Away,
}

/// How a button of a row looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Face {
    /// Standard's keys.
    Keys,
    /// The person's own.
    Own,
    /// A row without keys.
    None,
    /// ↺.
    Back,
    /// A cell that waits for keys, or that asks about the keys it shows.
    Waiting,
    /// A button of the bar or of a strip.
    Act,
    /// The same, not to be pressed.
    Off,
}

/// A cell with a row's keys, or its ↺: a click, or Space or Enter while it has the focus, acts.
pub(crate) struct KeysButton {
    label: WidgetPod<Label>,
    text: String,
    /// Its name for a screen reader.
    said: String,
    face: Face,
}

impl KeysButton {
    fn new(text: String, said: String, face: Face) -> KeysButton {
        let label = look::label(text.clone()).accessibility_hidden(true);
        let label = NewWidget::new(label).with_props(ContentColor::new(face.color()));
        KeysButton {
            label: label.to_pod(),
            text,
            said,
            face,
        }
    }

    fn set(this: &mut WidgetMut<'_, KeysButton>, text: &str, said: &str, face: Face) {
        let color = ContentColor::new(face.color());
        let mut label = this.ctx.get_mut(&mut this.widget.label);
        Label::set_text(&mut label, text.to_string());
        label.insert_prop(color);
        drop(label);
        this.widget.text = text.to_string();
        this.widget.said = said.to_string();
        this.widget.face = face;
        this.ctx.request_layout();
        this.ctx.request_render();
    }
}

impl Face {
    fn color(self) -> Color {
        match self {
            Face::Keys => TEXT,
            Face::Own => OWN,
            Face::None => NONE,
            Face::Back => GRAY,
            Face::Waiting => look::color::keys::ON_WAIT,
            Face::Act => TEXT,
            Face::Off => NONE,
        }
    }
}

impl Widget for KeysButton {
    type Action = KeysPressed;

    fn accepts_focus(&self) -> bool {
        true
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(down) if down.button == Some(PointerButton::Primary) => {
                ctx.request_focus();
                ctx.capture_pointer();
            }
            PointerEvent::Up(up)
                if up.button == Some(PointerButton::Primary)
                    && ctx.is_active()
                    && ctx.is_hovered() =>
            {
                ctx.submit_action::<KeysPressed>(KeysPressed);
            }
            _ => {}
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if let TextEvent::WindowFocusChange(false) = event {
            ctx.submit_untyped_action(Box::new(KeysFocus::Away));
        }
        if let TextEvent::Keyboard(key) = event
            && key.state.is_up()
            && (matches!(&key.key, Logical::Character(c) if c == " ")
                || key.key == Logical::Named(NamedKey::Enter))
        {
            ctx.submit_action::<KeysPressed>(KeysPressed);
            ctx.set_handled();
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Click {
            ctx.submit_action::<KeysPressed>(KeysPressed);
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(event, Update::HoveredChanged(_) | Update::FocusChanged(_)) {
            ctx.request_render();
        }
        if let Update::FocusChanged(on) = event {
            let focus = if *on {
                KeysFocus::Came
            } else {
                KeysFocus::Went
            };
            ctx.submit_untyped_action(Box::new(focus));
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.label);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match (axis, self.face) {
            (Axis::Vertical, _) => CELL.px(),
            (_, Face::Back) => BACK.px(),
            _ => {
                let auto: LenDef = len_req.into();
                let context = LayoutSize::maybe(axis.cross(), cross_length);
                let text = ctx.compute_length(&mut self.label, auto, context, axis, cross_length);
                (text.get() + 2.0 * CELL_PAD).max(CELL_LEAST).px()
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let text = ctx.compute_size(&mut self.label, SizeDef::fit(size), size.into());
        ctx.run_layout(&mut self.label, text);
        let at = Point::new(
            ((size.width - text.width) / 2.0).max(0.0),
            ((size.height - text.height) / 2.0).max(0.0),
        );
        ctx.place_child(&mut self.label, at);
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let area = ctx.content_box();
        let shape = RoundedRect::from_rect(area.inset(-LINE / 2.0), CORNERS_CELL);
        let (edge, line) = match self.face {
            Face::Keys => (EDGE, Stroke::new(LINE)),
            Face::Own => (OWN_EDGE, Stroke::new(LINE)),
            Face::None => {
                let line = Stroke::new(LINE).with_caps(Cap::Butt);
                (EDGE, line.with_dashes(0.0, [3.0, 3.0]))
            }
            Face::Back => (Color::TRANSPARENT, Stroke::new(LINE)),
            Face::Waiting => (WAIT_EDGE, Stroke::new(LINE)),
            Face::Act => (EDGE, Stroke::new(LINE)),
            Face::Off => (OFF_EDGE, Stroke::new(LINE)),
        };
        let ground = match self.face {
            Face::Waiting => WAIT,
            _ => GROUND,
        };
        if self.face != Face::Back || ctx.is_hovered() {
            painter.fill(shape, ground).draw();
        }
        painter.stroke(shape, &line, edge).draw();
        if self.face == Face::Back {
            let (turn, head) = arrow(shape.rect().center());
            painter
                .stroke(turn, &Stroke::new(size::STROKE), GRAY)
                .draw();
            painter.fill(head, GRAY).draw();
        }
        if ctx.is_focus_target() {
            ring::draw(painter, area);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Button
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.said.clone());
        node.add_action(Action::Click);
        if self.face == Face::Waiting {
            node.set_live(Live::Polite);
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.label.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("KeysButton", id = id.trace())
    }
}

/// A row of the list as it shows.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    id: RowId,
    name: String,
    /// Its keys, as the menus write them.
    keys: Option<String>,
    /// What ↺ brings back, where the keys are not Standard's.
    back: Option<String>,
    /// Why its keys never change.
    fixed: Option<String>,
}

/// The words of a row's two buttons in a language, by the row.
struct Words<'a> {
    texts: &'a Texts,
    language: &'a Language,
}

impl Words<'_> {
    fn say(&self, id: &str, args: &[(&'static str, String)]) -> String {
        let text = self.texts.get(self.language, &TextKey::message(id), args);
        text.unwrap_or_default()
            .replace(['\u{2068}', '\u{2069}'], "")
    }

    /// The cell: its text, its name and its look.
    fn cell(&self, line: &Line) -> (String, String, Face) {
        let row = ("row", line.name.clone());
        match &line.keys {
            None => (
                self.say("keys-set", &[]),
                self.say("keys-cell-none", &[row]),
                Face::None,
            ),
            Some(keys) => {
                let said = self.say("keys-cell", &[row, ("keys", keys.clone())]);
                let own = line.back.is_some();
                (keys.clone(), said, if own { Face::Own } else { Face::Keys })
            }
        }
    }

    /// The name of ↺.
    fn back(&self, line: &Line) -> String {
        let (row, back) = (line.name.clone(), line.back.clone());
        match back.filter(|keys| !keys.is_empty()) {
            Some(keys) => self.say("keys-back", &[("row", row), ("keys", keys)]),
            None => self.say("keys-back-none", &[("row", row)]),
        }
    }
}

/// A row: the name, its cell and the place of ↺.
pub(crate) struct KeysRow {
    name: WidgetPod<Elided>,
    /// The cell, a [`KeysButton`]; of a fixed row its keys alone, the reason in their hint.
    cell: WidgetPod<dyn Widget>,
    back: WidgetPod<KeysButton>,
    /// ↺ shows.
    changed: bool,
    /// What stands under the row that keys are pressed for.
    strip: Option<WidgetPod<Strip>>,
    /// Keys are pressed for the row.
    chosen: bool,
    /// What a screen reader hears of a fixed row: its name with its keys, and why they never change.
    fixed: Option<(String, String)>,
}

impl KeysRow {
    fn new(words: &Words<'_>, line: &Line) -> KeysRow {
        let cell = match &line.fixed {
            Some(reason) => {
                let keys = line.keys.clone().unwrap_or_default();
                NewWidget::new(Elided::told(keys).tip(Some(reason.clone()))).erased()
            }
            None => {
                let (text, said, face) = words.cell(line);
                NewWidget::new(KeysButton::new(text, said, face)).erased()
            }
        };
        let back = KeysButton::new(String::new(), words.back(line), Face::Back);
        KeysRow {
            name: NewWidget::new(Elided::told(line.name.clone())).to_pod(),
            cell: cell.to_pod(),
            back: NewWidget::new(back).to_pod(),
            changed: line.back.is_some(),
            strip: None,
            chosen: false,
            fixed: (line.fixed.clone()).map(|why| (words.cell(line).1, why)),
        }
    }

    /// The row as keys are pressed for it, its cell with `text` said as `said`, `strip` under it;
    /// without them as it was.
    fn wait(
        this: &mut WidgetMut<'_, KeysRow>,
        words: &Words<'_>,
        line: &Line,
        wait: Option<(String, String, Option<NewWidget<Strip>>)>,
    ) {
        if let Some(strip) = this.widget.strip.take() {
            this.ctx.remove_child(strip);
        }
        this.widget.chosen = wait.is_some();
        match wait {
            Some((text, said, strip)) => {
                let mut cell = this.ctx.get_mut(&mut this.widget.cell);
                KeysButton::set(&mut cell.downcast(), &text, &said, Face::Waiting);
                drop(cell);
                this.widget.strip = strip.map(NewWidget::to_pod);
            }
            None => KeysRow::set(this, words, line),
        }
        this.ctx.children_changed();
        this.ctx.request_layout();
        this.ctx.request_render();
    }

    /// Other keys of the same row.
    fn set(this: &mut WidgetMut<'_, KeysRow>, words: &Words<'_>, line: &Line) {
        if line.fixed.is_none() {
            let (text, said, face) = words.cell(line);
            let mut cell = this.ctx.get_mut(&mut this.widget.cell);
            KeysButton::set(&mut cell.downcast(), &text, &said, face);
        }
        let mut back = this.ctx.get_mut(&mut this.widget.back);
        KeysButton::set(&mut back, "", &words.back(line), Face::Back);
        drop(back);
        this.widget.changed = line.back.is_some();
        this.ctx.request_layout();
    }
}

impl Widget for KeysRow {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.name);
        ctx.register_child(&mut self.cell);
        ctx.register_child(&mut self.back);
        if let Some(strip) = &mut self.strip {
            ctx.register_child(strip);
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(
            event,
            Update::HoveredChanged(_) | Update::ChildHoveredChanged(_)
        ) {
            ctx.request_render();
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
                let strip = self.strip.as_mut().map_or(0.0, |strip| {
                    let context = LayoutSize::maybe(Axis::Horizontal, cross_length);
                    let auto = LenDef::MaxContent;
                    ctx.compute_length(strip, auto, context, axis, cross_length)
                        .get()
                });
                (ROW + strip).px()
            }
            (_, LenReq::FitContent(space)) => space,
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        if let Some(strip) = &mut self.strip {
            ctx.run_layout(strip, Size::new(size.width, (size.height - ROW).max(0.0)));
            ctx.place_child(strip, Point::new(0.0, ROW));
        }
        let size = Size::new(size.width, ROW);
        let place = |height: f64| ((size.height - height) / 2.0).max(0.0);
        let right = size.width - BACK;
        let cell = ctx.compute_size(&mut self.cell, SizeDef::fit(size), size.into());
        // Keys alone stand where a cell's text would, in its middle.
        let wide = cell.width.max(CELL_LEAST);
        ctx.run_layout(&mut self.cell, cell);
        let at = Point::new(right - wide + (wide - cell.width) / 2.0, place(cell.height));
        ctx.place_child(&mut self.cell, at);
        ctx.set_stashed(&mut self.back, !self.changed);
        if self.changed {
            ctx.run_layout(&mut self.back, Size::new(BACK, CELL));
            ctx.place_child(&mut self.back, Point::new(right, place(CELL)));
        }
        let room = Size::new((right - wide - CELL_PAD).max(0.0), size.height);
        let name = ctx.compute_size(&mut self.name, SizeDef::fit(room), room.into());
        ctx.run_layout(&mut self.name, Size::new(room.width, name.height));
        ctx.place_child(&mut self.name, Point::new(0.0, place(name.height)));
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        if self.chosen || ctx.has_hovered() {
            let area = ctx.content_box();
            let whole = Rect::new(-SIDE, area.y0, area.x1 + SIDE, area.y1);
            painter.fill_rect(whole, if self.chosen { CHOSEN } else { HOVER });
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Group
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        if let Some((said, why)) = &self.fixed {
            node.set_label(said.clone());
            node.set_description(why.clone());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        let own = [self.name.id(), self.cell.id(), self.back.id()];
        let strip = self.strip.as_ref().map(WidgetPod::id);
        own.into_iter().chain(strip).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("KeysRow", id = id.trace())
    }
}

/// What the window says of the pressed keys, with the buttons that answer it; a screen reader is told
/// it as it comes.
struct Strip {
    line: WidgetPod<Flex>,
    text: String,
}

impl Strip {
    /// A strip that says `text`, and its buttons' ids in the order of `buttons`.
    fn new(text: String, buttons: &[String]) -> (NewWidget<Strip>, Vec<WidgetId>) {
        let label = look::label(text.clone()).accessibility_hidden(true);
        let label =
            NewWidget::new(label).with_props((ContentColor::new(ASK), LineBreaking::WordWrap));
        let mut line = Flex::row().with(label, 1.0);
        let mut ids = Vec::new();
        for button in buttons {
            let button = KeysButton::new(button.clone(), button.clone(), Face::Act);
            let button = NewWidget::new(button);
            ids.push(button.id());
            line = line.with_fixed_spacer(size::GAP.px()).with_fixed(button);
        }
        let line = NewWidget::new(line).with_props(Gap::ZERO).to_pod();
        (NewWidget::new(Strip { line, text }), ids)
    }
}

impl Widget for Strip {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.line);
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(event, Update::WidgetAdded) {
            ctx.submit_untyped_action(Box::new(KeysFocus::Came));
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
        let context = LayoutSize::maybe(axis.cross(), cross_length);
        let line = ctx.compute_length(&mut self.line, len_req.into(), context, axis, cross_length);
        match axis {
            Axis::Horizontal => line,
            Axis::Vertical => (line.get() + STRIP_OVER + STRIP_UNDER).px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let line = Size::new(
            size.width,
            (size.height - STRIP_OVER - STRIP_UNDER).max(0.0),
        );
        ctx.run_layout(&mut self.line, line);
        ctx.place_child(&mut self.line, Point::new(0.0, STRIP_OVER));
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::Status
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_live(Live::Polite);
        node.set_value(self.text.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.line.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Strip", id = id.trace())
    }
}

/// A group's caption, a heading for a screen reader.
struct Caption {
    label: WidgetPod<Label>,
    text: String,
}

impl Caption {
    fn new(text: &str) -> Caption {
        let label = look::label(text.to_string()).accessibility_hidden(true);
        let label = NewWidget::new(label).with_props(ContentColor::new(GRAY));
        Caption {
            label: label.to_pod(),
            text: text.to_string(),
        }
    }
}

impl Widget for Caption {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.label);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let context = LayoutSize::maybe(axis.cross(), cross_length);
        ctx.compute_length(&mut self.label, len_req.into(), context, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.label, size);
        ctx.place_child(&mut self.label, Point::ORIGIN);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::Heading
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.text.clone());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.label.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Caption", id = id.trace())
    }
}

/// The find field as the window needs to know it: whether it has the focus.
pub(crate) struct FindField(WidgetPod<TextBox>);

/// The find field took the focus or lost it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Finding(bool);

impl Widget for FindField {
    type Action = Finding;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.0);
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if let Update::ChildFocusChanged(on) = event {
            ctx.submit_action::<Finding>(Finding(*on));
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
        let context = LayoutSize::maybe(axis.cross(), cross_length);
        ctx.compute_length(&mut self.0, len_req.into(), context, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.0, size);
        ctx.place_child(&mut self.0, Point::ORIGIN);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.0.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("FindField", id = id.trace())
    }
}

/// What the list holds, from the top down.
#[derive(Clone, Debug, PartialEq)]
enum Entry {
    /// A group's caption.
    Caption(String),
    Row(Line),
}

impl Entry {
    /// The same place of the list, whatever keys its row has.
    fn stands_for(&self, other: &Entry) -> bool {
        match (self, other) {
            (Entry::Row(a), Entry::Row(b)) => a.id == b.id && a.name == b.name,
            (a, b) => a == b,
        }
    }
}

/// Which row the keys are pressed for.
#[derive(Clone, Debug, PartialEq)]
enum Mode {
    Nobody,
    /// The next chord is the row's; under it why the last one was refused.
    Waits(RowId, Option<Refusal>),
    /// `keys` belong to `holder`: Use Here takes them from it, by ↺ where `back`.
    Asks {
        row: RowId,
        keys: Chord,
        holder: RowId,
        back: bool,
    },
    /// The chosen set is to be deleted, of this name.
    Deletes(String),
}

impl Mode {
    fn row(&self) -> Option<&RowId> {
        match self {
            Mode::Nobody | Mode::Deletes(_) => None,
            Mode::Waits(row, _) | Mode::Asks { row, .. } => Some(row),
        }
    }
}

/// The page while it shows.
pub(crate) struct Page {
    language: Language,
    /// The field that finds.
    find: WidgetId,
    /// The bar of the sets, with the strip that asks before one is deleted.
    sets: WidgetId,
    keys: Arc<Shortcuts>,
    /// The set in effect is the person's own: a copy not changed yet has the map of its ready set.
    own: bool,
    /// What the find field holds, and what the list was made for.
    query: String,
    listed: String,
    /// The find field has the focus.
    finding: bool,
    entries: Vec<(Entry, WidgetId)>,
    mode: Mode,
    /// The mode the rows show.
    drawn: Mode,
    /// The buttons of the strip that asks: the one that does it, and Cancel.
    asked: Option<[WidgetId; 2]>,
    /// The keys the page took and that are still down: their repeats are its own too, for a chord
    /// just given runs a command, and their releases, for the toolkit's button acts on the release
    /// of Enter and Space.
    down: Vec<Code>,
    /// The one of them pressed last for a row.
    held: Option<Code>,
    /// The name of the chosen set is being changed, in the drop-down's place.
    naming: bool,
    bar: Option<Bar>,
    /// The bar shows the note on a set's file that the session has now.
    noted: bool,
    /// The note is put away: by its OK or a button of the bar.
    put: bool,
}

/// What the bar of the sets was made for.
#[derive(Clone, Debug, PartialEq)]
struct BarShown {
    language: Language,
    sets: Vec<KeySet>,
    /// The id of the set in effect.
    id: String,
    /// The own one in effect; none: a ready one.
    chosen: Option<KeySet>,
    naming: bool,
    /// The name of the set that is asked about.
    deletes: Option<String>,
    /// What is told of a set's file; it waits while a set is named or asked about.
    note: Option<String>,
}

/// The bar of the sets, its widgets by the order Tab takes: the drop-down or the field of the name,
/// Duplicate, Rename…, Delete, Import…, Export….
struct Bar {
    shown: BarShown,
    parts: [WidgetId; 6],
    /// The buttons of its strip that asks.
    asked: Option<[WidgetId; 2]>,
    /// The button of its strip that tells.
    ok: Option<WidgetId>,
}

impl Page {
    /// The name of a set is being typed.
    pub(crate) fn is_naming(&self) -> bool {
        self.naming
    }

    /// Whether the keys go to the page and not to the menus: also until the key that ended a
    /// row's wait is let go, or its repeats would go to the menu that has the keys just given.
    #[cfg(any(target_os = "macos", target_os = "windows", test))]
    pub(crate) fn takes_keys(&self) -> bool {
        self.finding || self.mode.row().is_some() || self.held.is_some()
    }

    /// The note on a set's file shows.
    pub(crate) fn is_noted(&self) -> bool {
        self.noted
    }

    /// Whether the note was put away since the last time this was asked.
    pub(crate) fn take_put(&mut self) -> bool {
        std::mem::take(&mut self.put)
    }
}

/// The words of a note on a set's file, the rows named as the list names them.
pub(crate) fn note_text(
    texts: &Texts,
    language: &Language,
    note: &KeysNote,
    platform: Platform,
    app: &str,
) -> String {
    let words = Words { texts, language };
    let (idle, of, rows) = match note {
        KeysNote::Failed(error) => return texts.error(language, error),
        KeysNote::Idle { idle, of, rows } => (*idle, *of, rows),
    };
    let counts = [("idle", idle.to_string()), ("number", of.to_string())];
    let told = |id: &str, names: String| {
        let of = words.say("keys-idle-of", &counts);
        let args = [("of", of), ("number", idle.to_string()), ("rows", names)];
        words.say(id, &args)
    };
    if rows.is_empty() {
        return told("keys-idle-unknown", String::new());
    }
    let names = rows.iter();
    let names = names.map(|row| row.name(texts, language, platform, app));
    let names = names.collect::<Vec<_>>().join(", ");
    let more = idle.saturating_sub(rows.len());
    let names = match more {
        0 => names,
        _ => words.say(
            "keys-idle-more",
            &[("rows", names), ("more", more.to_string())],
        ),
    };
    told("keys-idle", names)
}

/// The rows that `query` finds, under the captions of their groups: by a part of the name, in any
/// case, or by the keys; and those of `stay`, found by keys they had.
fn entries(
    session: &Session,
    texts: &Texts,
    language: &Language,
    app: &str,
    query: &str,
    stay: &[RowId],
) -> Vec<Entry> {
    let keys = session.shortcuts();
    let platform = keys.platform();
    let shown = |chord| keys.chord_text(chord, platform);
    // Nothing of a ready set is the person's own: no other color of its keys, nothing to bring back.
    let own_set = session.key_set().is_some();
    let words = Words { texts, language };
    let part = query.trim().to_lowercase();
    let mut entries = Vec::new();
    let mut group: Option<Option<MenuId>> = None;
    for row in keys.rows() {
        let name = row.id.name(texts, language, platform, app);
        let own = row.keys.map(shown);
        let by_keys = own.as_ref().is_some_and(|own| own.to_lowercase() == part);
        if !name.to_lowercase().contains(&part) && !by_keys && !stay.contains(&row.id) {
            continue;
        }
        if group != Some(row.group) {
            group = Some(row.group);
            entries.push(Entry::Caption(match row.group {
                Some(menu) => menu_title(texts, language, menu, app),
                None => words.say("help-other", &[]),
            }));
        }
        let back = (row.standard.map(shown)).unwrap_or_default();
        entries.push(Entry::Row(Line {
            id: row.id.clone(),
            name,
            keys: own,
            back: (own_set && row.changed() && row.fixed.is_none()).then_some(back),
            fixed: row.fixed.map(|why| {
                let text = texts.get(language, &why.text(), &[]);
                text.unwrap_or_default()
            }),
        }));
    }
    entries
}

/// The page shown from the session: the bar of the sets, the field that finds and the list. Whether
/// a change of the bar waits for its open list to close.
pub(crate) fn refresh(
    tree: &mut (impl Tree + Focus),
    page: &mut Option<Page>,
    session: &Session,
    texts: &Texts,
    app: &str,
) -> bool {
    refresh_list(tree, page, session, texts, app);
    (page.as_mut()).is_some_and(|page| refresh_bar(tree, page, session, texts, app))
}

/// The bar of the sets, made anew where what it shows changed, the focus at the same place of it. An
/// open list of it stays open: the change waits, which is told.
fn refresh_bar(
    tree: &mut (impl Tree + Focus),
    page: &mut Page,
    session: &Session,
    texts: &Texts,
    app: &str,
) -> bool {
    page.noted = false;
    let (sets, chosen) = (session.key_sets(), session.key_set());
    let id = session.key_set_id();
    let old = page.bar.as_ref().map(|bar| &bar.shown);
    if old.is_some_and(|old| old.id != id) {
        page.naming = false;
        if matches!(page.mode, Mode::Deletes(_)) {
            (page.mode, page.drawn, page.asked) = (Mode::Nobody, Mode::Nobody, None);
        }
    }
    let language = page.language.clone();
    let words = Words {
        texts,
        language: &language,
    };
    let quiet = !page.naming && !matches!(page.mode, Mode::Deletes(_));
    let note = session.keys_note().filter(|_| quiet);
    let shown = BarShown {
        language: language.clone(),
        sets,
        id,
        chosen,
        naming: page.naming,
        deletes: match &page.mode {
            Mode::Deletes(name) => Some(name.clone()),
            _ => None,
        },
        note: note.map(|note| note_text(texts, &language, note, page.keys.platform(), app)),
    };
    if old == Some(&shown) {
        page.noted = shown.note.is_some();
        return false;
    }
    if let Some(bar) = &page.bar
        && bar.shown.language == shown.language
        && tree.edit_id(bar.parts[0], |mut choice| {
            choice.downcast::<ComboBox>().widget.list().is_some()
        }) == Some(true)
    {
        return true;
    }
    let focused = tree.focused();
    let held = page.bar.as_ref().and_then(|bar| {
        let mut parts = bar.parts.iter();
        parts.position(|part| Some(*part) == focused)
    });
    let was_asked = page.bar.as_ref().is_some_and(|bar| {
        let mut asked = bar.asked.iter().flatten();
        asked.any(|button| Some(*button) == focused)
    });
    let was_told = (page.bar.as_ref()).is_some_and(|bar| bar.ok.is_some() && bar.ok == focused);
    let own = shown.chosen.is_some();
    let choice = if shown.naming {
        let given = (shown.chosen.as_ref()).map_or_else(String::new, |set| set.name.clone());
        let name = words.say("keys-sets-name", &[]);
        ComboBox::entry(&name, "", given, Vec::new()).filling()
    } else {
        let (given, rows) = set_rows(&words, &shown, session);
        ComboBox::pick(&words.say("keys-sets", &[]), given, rows)
            .setting()
            .filling()
    };
    let area = choice.text_area();
    let choice = NewWidget::new(choice);
    let button = |id: &str, on: bool| {
        let text = words.say(id, &[]);
        let face = if on { Face::Act } else { Face::Off };
        NewWidget::new(KeysButton::new(text.clone(), text, face)).disabled(!on)
    };
    // By their places in the bar.
    let on = [true, true, own, own, true, own];
    let buttons = [
        button("keys-sets-duplicate", on[1]),
        button("keys-sets-rename", on[2]),
        button("keys-sets-delete", on[3]),
        button("keys-sets-import", on[4]),
        button("keys-sets-export", on[5]),
    ];
    let [duplicate, rename, delete, import, export] = buttons.each_ref().map(NewWidget::id);
    let ids = [choice.id(), duplicate, rename, delete, import, export];
    let label = look::label(words.say("keys-sets-label", &[]));
    let mut parts = vec![
        NewWidget::new(label)
            .with_props(ContentColor::new(GRAY))
            .erased()
            .to_pod(),
        choice.erased().to_pod(),
    ];
    parts.extend(buttons.into_iter().map(|button| button.erased().to_pod()));
    let strip = (shown.deletes.clone()).map(|name| {
        let text = words.say("keys-sets-delete-ask", &[("name", name)]);
        let buttons = ["keys-sets-delete", "keys-cancel"].map(|id| words.say(id, &[]));
        Strip::new(text, &buttons)
    });
    let told = (shown.note.clone()).map(|text| Strip::new(text, &[words.say("picker-ok", &[])]));
    let mut asked = Vec::new();
    let mut ok = None;
    tree.edit_id(page.sets, |mut bar| {
        let mut bar = bar.downcast::<Flex>();
        Flex::clear(&mut bar);
        Flex::add_fixed(&mut bar, NewWidget::new(BarLine { parts }));
        if let Some((strip, ids)) = strip {
            Flex::add_fixed_spacer(&mut bar, CAPTION_UNDER.px());
            Flex::add_fixed(&mut bar, strip);
            asked = ids;
        } else if let Some((strip, ids)) = told {
            Flex::add_fixed_spacer(&mut bar, CAPTION_UNDER.px());
            Flex::add_fixed(&mut bar, strip);
            ok = ids.first().copied();
        }
    });
    let was_naming = page.bar.as_ref().is_some_and(|bar| bar.shown.naming);
    if let [yes, no] = asked[..] {
        page.asked = Some([yes, no]);
        // A set is gone for good: Enter pressed at once keeps it.
        tree.focus(no);
    } else if let Some(area) = area {
        tree.focus_text(area);
    } else if was_naming {
        // Enter and Escape leave the keys nowhere; a click elsewhere has taken them there.
        if focused.is_none() || held == Some(0) {
            tree.focus(ids[0]);
        }
    } else if let Some(at) = held.or(was_asked.then_some(3)).or(was_told.then_some(0)) {
        // Delete goes gray with the set it deleted.
        let part = ids.get(at).filter(|_| on.get(at) == Some(&true));
        tree.focus(*part.unwrap_or(&ids[0]));
    }
    page.noted = shown.note.is_some();
    page.bar = Some(Bar {
        shown,
        parts: ids,
        asked: asked.try_into().ok(),
        ok,
    });
    false
}

/// The words of the chosen set and the rows of the drop-down: the ready sets, then the person's own,
/// each kind under its caption.
fn set_rows(words: &Words<'_>, shown: &BarShown, session: &Session) -> (String, Vec<Row>) {
    let mut given = String::new();
    let mut row = |title: String, id: &str| {
        let checked = id == shown.id;
        if checked {
            given.clone_from(&title);
        }
        Row::Run {
            title,
            chord: String::new(),
            checked: Some(checked),
            run: crate::content::given(Invocation {
                id: KEYS_SET.as_str().to_string(),
                settings: json!({ "id": id }),
            }),
            swatch: None,
        }
    };
    let caption = |id: &str| Row::Gray {
        title: words.say(id, &[]),
        note: String::new(),
    };
    let mut rows = vec![caption("keys-sets-ready")];
    let ready = session.ready_key_sets();
    rows.extend(ready.map(|(id, name)| row(words.say(name, &[]), id)));
    if !shown.sets.is_empty() {
        rows.push(caption("keys-sets-own"));
    }
    rows.extend((shown.sets.iter()).map(|set| row(set.name.clone(), &set.id)));
    (given, rows)
}

/// What a button of the bar runs, or what it opens.
fn act_bar(page: &mut Page, part: usize) -> Option<Invocation> {
    let chosen = page.bar.as_ref()?.shown.chosen.clone();
    match (part, chosen) {
        (1, _) => Some(Invocation::bare(KEYS_DUPLICATE.as_str())),
        (2, Some(_)) => {
            page.naming = true;
            page.mode = Mode::Nobody;
            None
        }
        (3, Some(set)) if set.filled => {
            page.mode = Mode::Deletes(set.name);
            None
        }
        (3, Some(_)) => Some(Invocation::bare(KEYS_DELETE.as_str())),
        (4, _) => Some(Invocation::bare(KEYS_IMPORT.as_str())),
        (5, Some(_)) => Some(Invocation::bare(KEYS_EXPORT.as_str())),
        _ => None,
    }
}

/// What the drop-down asks: a set, or the name typed in its place.
fn act_choice(page: &mut Page, action: &ComboAct) -> Option<Invocation> {
    let name = match action {
        ComboAct::List(run) => return run_of(run).cloned(),
        ComboAct::Entered(name) => Some(name.clone()),
        ComboAct::Left(name) => name.clone(),
        _ => return None,
    };
    let name = name.filter(|_| page.naming);
    page.naming = false;
    name.map(run_rename)
}

fn run_rename(name: String) -> Invocation {
    Invocation {
        id: KEYS_RENAME.as_str().to_string(),
        settings: json!({ "name": name }),
    }
}

/// The field of a shortcut set's name, while one is being named.
pub(crate) fn naming(page: &Page) -> Option<WidgetId> {
    Some(page.bar.as_ref().filter(|bar| bar.shown.naming)?.parts[0])
}

/// The name typed and not taken yet, as at leaving its field; the field's edit ends.
pub(crate) fn take_name(tree: &mut impl Tree, page: &Page) -> Option<Invocation> {
    let field = naming(page)?;
    let name = tree.edit_id(field, |mut field| {
        ComboBox::take(&mut field.downcast::<ComboBox>())
    });
    name.flatten().map(run_rename)
}

/// The bar's two lines: the label and the drop-down over the rest of the width; under them what
/// changes the sets from the left edge and what is done with a file to the right one.
struct BarLine {
    parts: Vec<WidgetPod<dyn Widget>>,
}

impl BarLine {
    const APART: f64 = size::GAP;
    /// The place of the drop-down, the last of the first line.
    const REST: usize = 1;
    /// The place of the first of the parts at the right edge.
    const RIGHT: usize = 5;
}

impl Widget for BarLine {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for part in &mut self.parts {
            ctx.register_child(part);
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
            (Axis::Vertical, _) => (2.0 * CELL + BarLine::APART).px(),
            (_, LenReq::FitContent(space)) => space,
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let mut sizes: Vec<Size> = (self.parts.iter_mut())
            .map(|part| ctx.compute_size(part, SizeDef::fit(size), size.into()))
            .collect();
        let wide =
            |sizes: &[Size]| -> f64 { sizes.iter().map(|part| part.width + BarLine::APART).sum() };
        let label = wide(sizes.get(..BarLine::REST).unwrap_or_default());
        let right = wide(sizes.get(BarLine::RIGHT..).unwrap_or_default()) - BarLine::APART;
        if let Some(rest) = sizes.get_mut(BarLine::REST) {
            rest.width = (size.width - label).max(0.0);
        }
        let (mut x, mut line) = (0.0, 0.0);
        for (at, (part, own)) in self.parts.iter_mut().zip(sizes).enumerate() {
            if at == BarLine::REST + 1 {
                (x, line) = (0.0, CELL + BarLine::APART);
            }
            if at == BarLine::RIGHT {
                x = (size.width - right).max(x);
            }
            ctx.run_layout(part, own);
            let y = line + ((CELL - own.height) / 2.0).max(0.0);
            ctx.place_child(part, Point::new(x, y));
            x += own.width + BarLine::APART;
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        self.parts.iter().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("BarLine", id = id.trace())
    }
}

/// The page made: the bar of the sets and the field that finds, added to the head after its switch.
/// Its widgets are kept by their ids, for the toolkit frees no tag as a widget goes, and they are
/// made again each time the keyboard's part comes.
fn made(tree: &mut impl Tree, words: &Words<'_>, keys: &Arc<Shortcuts>) -> Page {
    let find = words.say("keys-find", &[]);
    let area = TextEdit::new("")
        .named(&find)
        .with_word_wrap(false)
        .with_style(StyleProperty::FontSize(size::TEXT));
    let field = TextBox::new(NewWidget::new(area))
        .with_placeholder(find)
        .with_clip(true);
    let field = field.padded(Padding::from_vh(FIND_PAD.px(), size::TEXT_BOX_PAD.1.px()));
    let find = field.id();
    let field = NewWidget::new(FindField(field.to_pod()));
    let bar = Flex::column().cross_axis_alignment(CrossAxisAlignment::Start);
    let bar = NewWidget::new(bar).with_props((
        Gap::ZERO,
        Padding {
            top: 0.0.px(),
            bottom: SETS_UNDER.px(),
            left: SIDE.px(),
            right: SIDE.px(),
        },
    ));
    let sets = bar.id();
    let row = NewWidget::new(Flex::row().with(field, 1.0)).with_props(Padding {
        top: size::GAP.px(),
        bottom: size::GAP.px(),
        left: SIDE.px(),
        right: SIDE.px(),
    });
    // One child of the head, whose own gap would part them.
    let all = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_fixed(bar)
        .with_fixed(row);
    tree.edit(HEAD, |mut head| {
        Flex::add_fixed(&mut head, NewWidget::new(all).with_props(Gap::ZERO));
    });
    Page {
        language: words.language.clone(),
        find,
        sets,
        keys: Arc::clone(keys),
        own: false,
        query: String::new(),
        listed: String::new(),
        finding: false,
        entries: Vec::new(),
        mode: Mode::Nobody,
        drawn: Mode::Nobody,
        asked: None,
        down: Vec::new(),
        held: None,
        naming: false,
        bar: None,
        noted: false,
        put: false,
    }
}

/// The list shown from the session: made where `page` is none, its list anew where the rows or what
/// finds them changed, else the changed keys set in place.
fn refresh_list(
    tree: &mut (impl Tree + Focus),
    page: &mut Option<Page>,
    session: &Session,
    texts: &Texts,
    app: &str,
) {
    let language = session.language();
    let keys = session.shortcuts();
    let own = session.key_set().is_some();
    let words = Words {
        texts,
        language: &language,
    };
    let fresh = page.is_none();
    let page = match page {
        Some(page) => page,
        None => page.insert(made(tree, &words, keys)),
    };
    if !fresh {
        if page.language != language {
            tree.edit_id(page.find, |mut field| {
                let mut field = field.downcast::<TextBox>();
                let find = words.say("keys-find", &[]);
                TextEdit::set_name(&mut TextBox::text_mut(&mut field), &find);
                TextBox::set_placeholder(&mut field, find);
            });
        } else if Arc::ptr_eq(&page.keys, keys) && page.own == own && page.query == page.listed {
            return draw_mode(tree, page, &words, app);
        }
    }
    // Another set, or keys changed from elsewhere, end the waiting; so does another list.
    page.mode = Mode::Nobody;
    draw_mode(tree, page, &words, app);
    let found = page.query != page.listed;
    // Other keys take no row away: the one just changed was found by its keys.
    let stay: Vec<_> = if found || page.language != language {
        Vec::new()
    } else {
        rows(page).map(|(line, _)| line.id.clone()).collect()
    };
    page.keys = Arc::clone(keys);
    page.own = own;
    page.language.clone_from(&language);
    page.listed.clone_from(&page.query);
    let now = entries(session, texts, &language, app, &page.query, &stay);
    let same = !fresh
        && page.entries.len() == now.len()
        && (page.entries.iter().zip(&now)).all(|((old, _), new)| old.stands_for(new));
    if same {
        for ((old, id), new) in page.entries.iter_mut().zip(now) {
            if let Entry::Row(line) = &new
                && *old != new
            {
                tree.edit_id(*id, |mut row| {
                    KeysRow::set(&mut row.downcast(), &words, line);
                });
            }
            *old = new;
        }
        return;
    }
    let held = focused_row(tree, page);
    page.entries = tree.edit(BODY, |mut body| {
        Flex::clear(&mut body);
        if now.is_empty() {
            let none = look::label(words.say("keys-nothing", &[]));
            let none = NewWidget::new(none).with_props(ContentColor::new(GRAY));
            Flex::add_fixed(&mut body, none);
        }
        let mut shown = Vec::new();
        for entry in now {
            let id = match &entry {
                Entry::Caption(text) => {
                    if !shown.is_empty() {
                        Flex::add_fixed_spacer(&mut body, CAPTION_OVER.px());
                    }
                    let caption = NewWidget::new(Caption::new(text));
                    let id = caption.id();
                    Flex::add_fixed(&mut body, caption);
                    Flex::add_fixed_spacer(&mut body, CAPTION_UNDER.px());
                    id
                }
                Entry::Row(line) => {
                    let row = NewWidget::new(KeysRow::new(&words, line));
                    let id = row.id();
                    Flex::add_fixed(&mut body, row);
                    id
                }
            };
            shown.push((entry, id));
        }
        shown
    });
    if found {
        tree.edit(SCROLL, |mut scroll| Scroll::to_top(&mut scroll));
    }
    if let Some(row) = held
        && let Some(cell) = cell(tree, page, &row)
    {
        tree.focus(cell);
    }
}

/// The row that keys are pressed for, shown as `page.mode` has it; the buttons of a strip that asks
/// take the focus.
fn draw_mode(tree: &mut (impl Tree + Focus), page: &mut Page, words: &Words<'_>, app: &str) {
    if page.mode == page.drawn {
        return;
    }
    let old = std::mem::replace(&mut page.drawn, page.mode.clone());
    page.asked = None;
    let line = |page: &Page, mode: &Mode| {
        let row = mode.row()?;
        let (line, id) = rows(page).find(|(line, _)| line.id == *row)?;
        Some((line.clone(), id))
    };
    if let Some((line, id)) = line(page, &old)
        && old.row() != page.mode.row()
    {
        tree.edit_id(id, |mut row| {
            KeysRow::wait(&mut row.downcast(), words, &line, None);
        });
    }
    let Some((line, id)) = line(page, &page.mode) else {
        return;
    };
    let platform = page.keys.platform();
    let mut asked = Vec::new();
    let row = ("row", line.name.clone());
    let (text, strip) = match &page.mode {
        Mode::Nobody | Mode::Deletes(_) => return,
        Mode::Waits(_, refused) => {
            let strip = refused.map(|why| {
                let text = words.texts.get(words.language, &why.text(), &[]);
                Strip::new(text.unwrap_or_default(), &[]).0
            });
            (words.say("keys-waiting", &[]), strip)
        }
        Mode::Asks { keys, holder, .. } => {
            let keys = page.keys.chord_text(*keys, platform);
            let holder = holder.name(words.texts, words.language, platform, app);
            let text = words.say("keys-taken", &[("keys", keys.clone()), ("taken", holder)]);
            let buttons = ["keys-use", "keys-cancel"].map(|id| words.say(id, &[]));
            let (strip, ids) = Strip::new(text, &buttons);
            asked = ids;
            (keys, Some(strip))
        }
    };
    let said = match &page.mode {
        Mode::Asks { .. } => words.say("keys-cell", &[row, ("keys", text.clone())]),
        _ => words.say("keys-cell-waiting", &[row]),
    };
    tree.edit_id(id, |mut row| {
        KeysRow::wait(&mut row.downcast(), words, &line, Some((text, said, strip)));
    });
    if let [yes, no] = asked[..] {
        page.asked = Some([yes, no]);
        tree.focus(yes);
    }
}

/// What an action says of the focus of the page's buttons.
pub(crate) fn focus_of(action: &ErasedAction) -> Option<KeysFocus> {
    action.downcast_ref::<KeysFocus>().copied()
}

/// The focus of a button changed: the row that keys are pressed for has it, or its strip that asks,
/// or it is over.
pub(crate) fn focus_moved(tree: &mut impl Tree, page: &mut Page, focus: KeysFocus) {
    if focus == KeysFocus::Away {
        page.mode = Mode::Nobody;
        page.down.clear();
        page.held = None;
    }
    if page.mode == Mode::Nobody || page.mode != page.drawn {
        return;
    }
    let focused = tree.focused();
    let own = match (page.asked, page.mode.row()) {
        (Some(buttons), _) => focused.is_some_and(|id| buttons.contains(&id)),
        (None, Some(row)) => focused.is_some() && focused == cell(tree, page, row),
        (None, None) => true,
    };
    if !own {
        page.mode = Mode::Nobody;
    }
}

/// The two buttons of a row's widget.
fn buttons(tree: &mut impl Tree, row: WidgetId) -> Option<[WidgetId; 2]> {
    tree.edit_id(row, |mut row| {
        let row = row.downcast::<KeysRow>();
        [row.widget.cell.id(), row.widget.back.id()]
    })
}

fn rows(page: &Page) -> impl Iterator<Item = (&Line, WidgetId)> {
    (page.entries.iter()).filter_map(|(entry, id)| match entry {
        Entry::Row(line) => Some((line, *id)),
        Entry::Caption(_) => None,
    })
}

/// The cell of the row `id`, if the list shows it.
pub(crate) fn cell(tree: &mut impl Tree, page: &Page, id: &RowId) -> Option<WidgetId> {
    let (_, widget) = rows(page).find(|(line, _)| line.id == *id)?;
    buttons(tree, widget).map(|[cell, _]| cell)
}

/// The row whose button has the focus.
fn focused_row(tree: &mut impl Tree, page: &Page) -> Option<RowId> {
    let focused = tree.focused()?;
    rows(page).find_map(|(line, widget)| {
        let own = buttons(tree, widget)?.contains(&focused);
        own.then(|| line.id.clone())
    })
}

/// What an action of the page's widgets runs.
pub(crate) fn act(
    tree: &mut (impl Tree + Focus),
    page: &mut Page,
    widget: WidgetId,
    action: ErasedAction,
) -> Option<Invocation> {
    if let Some(TextAction::Changed(query)) = action.downcast_ref::<TextAction>() {
        page.query.clone_from(query);
        return None;
    }
    if let Some(Finding(on)) = action.downcast_ref::<Finding>() {
        page.finding = *on;
        return None;
    }
    let part = page.bar.as_ref().and_then(|bar| {
        let mut parts = bar.parts.iter();
        parts.position(|part| *part == widget)
    });
    if let (Some(0), Some(action)) = (part, action.downcast_ref::<ComboAct>()) {
        return act_choice(page, action);
    }
    action.downcast_ref::<KeysPressed>()?;
    if part.is_some() || page.bar.as_ref().is_some_and(|bar| bar.ok == Some(widget)) {
        page.put = true;
        tree.focus(widget);
    }
    if let Some(part) = part {
        return act_bar(page, part);
    }
    if let Some([yes, no]) = page.asked
        && (widget == yes || widget == no)
    {
        let mode = std::mem::replace(&mut page.mode, Mode::Nobody);
        let (row, keys, back) = match mode {
            Mode::Asks {
                row, keys, back, ..
            } => (row, keys, back),
            Mode::Deletes(_) => {
                return (widget == yes).then(|| Invocation::bare(KEYS_DELETE.as_str()));
            }
            Mode::Nobody | Mode::Waits(..) => return None,
        };
        focus_cell(tree, page, &row);
        return (widget == yes).then(|| match back {
            true => run_back(&row, true),
            false => run_give(&row, Some(keys), true),
        });
    }
    let (row, is_back) = rows(page).find_map(|(line, id)| {
        let [cell, back] = buttons(tree, id)?;
        (widget == cell || widget == back).then(|| (line.id.clone(), widget == back))
    })?;
    focus_cell(tree, page, &row);
    if !is_back {
        if page.mode.row() != Some(&row) {
            page.mode = Mode::Waits(row, None);
        }
        return None;
    }
    page.mode = Mode::Nobody;
    let keys = page.keys.row(&row).and_then(|row| row.standard);
    let holder = keys.and_then(|keys| page.keys.taken(&row, keys));
    if let (Some(keys), Some(holder)) = (keys, holder) {
        page.mode = Mode::Asks {
            row,
            keys,
            holder: holder.id.clone(),
            back: true,
        };
        return None;
    }
    Some(run_back(&row, false))
}

fn focus_cell(tree: &mut (impl Tree + Focus), page: &Page, row: &RowId) {
    if let Some(cell) = cell(tree, page, row) {
        tree.focus(cell);
    }
}

fn run_give(row: &RowId, keys: Option<Chord>, take: bool) -> Invocation {
    let keys = keys.map(|keys| keys.to_string()).unwrap_or_default();
    Invocation {
        id: KEYS_GIVE.as_str().to_string(),
        settings: json!({ "row": row, "keys": keys, "take": take }),
    }
}

fn run_back(row: &RowId, take: bool) -> Invocation {
    Invocation {
        id: KEYS_BACK.as_str().to_string(),
        settings: json!({ "row": row, "take": take }),
    }
}

/// A key the page takes before any widget ([`hears`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    Down(Code, Struck),
    Up(Code),
}

/// What a press the page took is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Struck {
    /// A modifier alone, or a repeat.
    Nothing,
    /// A key View has no name for.
    Unknown,
    Chord(Chord),
}

/// Whether the page takes a key of its window before any widget: every one while a row waits, but for
/// those that work the buttons of a strip that asks; in the find field Escape, which empties it, and
/// a chord that finds its row by its keys; and the repeats and the release of every press it took.
pub(crate) fn hears(page: &Page, event: &KeyboardEvent) -> Option<Heard> {
    if event.state == KeyState::Up {
        return page
            .down
            .contains(&event.code)
            .then_some(Heard::Up(event.code));
    }
    // Still held since the page took it, whatever its press ended or gave.
    if event.repeat && page.down.contains(&event.code) {
        return Some(Heard::Down(event.code, Struck::Nothing));
    }
    let chord = crate::keys::of(event).map(|(chord, _)| chord);
    let stroke = match chord {
        _ if event.repeat => Struck::Nothing,
        Some(chord) => Struck::Chord(chord),
        None if is_modifier(event.code) => Struck::Nothing,
        None => Struck::Unknown,
    };
    let takes = match &page.mode {
        Mode::Nobody => {
            page.finding && chord.is_some_and(|chord| finds(chord, page.keys.platform()))
        }
        Mode::Waits(..) => true,
        Mode::Asks { .. } => !chord.is_some_and(works_buttons),
        Mode::Deletes(_) => chord == Some(Chord::new(Mods::NONE, Key::Escape)),
    };
    takes.then_some(Heard::Down(event.code, stroke))
}

/// A chord the find field takes: but for those that edit its text, undo and redo with them.
fn finds(chord: Chord, platform: Platform) -> bool {
    let primary = [Mods::PRIMARY, Mods::PRIMARY.with(Mods::SHIFT)].contains(&chord.mods);
    let edits = match chord.key {
        Key::A | Key::C | Key::V | Key::X => chord.mods == Mods::PRIMARY,
        Key::Z => [Mods::PRIMARY, Mods::PRIMARY.with(Mods::SHIFT)].contains(&chord.mods),
        Key::Y => chord.mods == Mods::PRIMARY && platform == Platform::Windows,
        // The caret goes and deletes by these: with Command on a Mac, with Ctrl on the
        // others.
        Key::Left | Key::Right | Key::Backspace | Key::Delete => primary,
        Key::Up | Key::Down => platform == Platform::MacOs && primary,
        Key::Home | Key::End => platform != Platform::MacOs && primary,
        _ => false,
    };
    let escape = chord == Chord::new(Mods::NONE, Key::Escape);
    !edits && (escape || crate::windows::is_chord(chord))
}

/// Tab, Enter and Space, which work the buttons.
fn works_buttons(chord: Chord) -> bool {
    match chord.key {
        Key::Tab => chord.mods == Mods::NONE || chord.mods == Mods::SHIFT,
        Key::Enter | Key::Space => chord.mods == Mods::NONE,
        _ => false,
    }
}

fn is_modifier(code: Code) -> bool {
    matches!(
        code,
        Code::ShiftLeft
            | Code::ShiftRight
            | Code::ControlLeft
            | Code::ControlRight
            | Code::AltLeft
            | Code::AltRight
            | Code::MetaLeft
            | Code::MetaRight
            | Code::CapsLock
            | Code::NumLock
            | Code::ScrollLock
            | Code::Fn
            | Code::FnLock
    )
}

/// What a key [`hears`] took runs.
pub(crate) fn heard(
    tree: &mut (impl Tree + Focus),
    page: &mut Page,
    heard: Heard,
) -> Option<Invocation> {
    let (code, stroke) = match heard {
        Heard::Up(code) => {
            page.down.retain(|down| *down != code);
            page.held = page.held.filter(|held| *held != code);
            return None;
        }
        Heard::Down(code, stroke) => {
            if !page.down.contains(&code) {
                page.down.push(code);
            }
            (code, stroke)
        }
    };
    if matches!(page.mode, Mode::Deletes(_)) {
        page.mode = Mode::Nobody;
        return None;
    }
    let Some(row) = page.mode.row().cloned() else {
        if let Struck::Chord(chord) = stroke {
            find(tree, page, chord);
        }
        return None;
    };
    let chord = match stroke {
        Struck::Nothing => return None,
        Struck::Unknown => {
            page.mode = Mode::Waits(row.clone(), Some(Refusal::Unknown));
            focus_cell(tree, page, &row);
            return None;
        }
        Struck::Chord(chord) => chord,
    };
    page.held = Some(code);
    focus_cell(tree, page, &row);
    page.mode = Mode::Nobody;
    if chord == Chord::new(Mods::NONE, Key::Escape) {
        return None;
    }
    if chord == Chord::new(Mods::NONE, Key::Backspace) {
        return Some(run_give(&row, None, false));
    }
    if let Some(why) = page.keys.refusal(&row, chord) {
        page.mode = Mode::Waits(row, Some(why));
        return None;
    }
    if let Some(holder) = page.keys.taken(&row, chord) {
        page.mode = Mode::Asks {
            holder: holder.id.clone(),
            row,
            keys: chord,
            back: false,
        };
        return None;
    }
    Some(run_give(&row, Some(chord), false))
}

/// Takes a chord [`finds`] gave: its text stands in the field, or none by Escape.
fn find(tree: &mut impl Tree, page: &mut Page, chord: Chord) {
    let text = match chord.key {
        Key::Escape => String::new(),
        _ => page.keys.chord_text(chord, page.keys.platform()),
    };
    tree.edit_id(page.find, |mut field| {
        let mut field = field.downcast::<TextBox>();
        TextEdit::reset_text(&mut TextBox::text_mut(&mut field), &text);
    });
    page.query = text;
}

/// What a row shows, for a test.
#[cfg(test)]
pub(crate) struct Shown {
    pub(crate) cell: WidgetId,
    /// The text of a cell that waits or asks.
    pub(crate) waits: Option<String>,
    pub(crate) strip: Option<String>,
    /// The button that does what a strip asks.
    pub(crate) asked: Option<WidgetId>,
}

/// The keys of a listed row, and whether ↺ shows; none of a caption.
#[cfg(test)]
pub(crate) type ListedKeys = Option<(Option<String>, bool)>;

#[cfg(test)]
impl Page {
    /// The list as it shows: a caption alone, a row with its keys and what ↺ brings back.
    pub(crate) fn listed(&self) -> Vec<(String, ListedKeys)> {
        (self.entries.iter())
            .map(|(entry, _)| match entry {
                Entry::Caption(text) => (text.clone(), None),
                Entry::Row(line) => {
                    let row = (line.keys.clone(), line.back.is_some());
                    (line.name.clone(), Some(row))
                }
            })
            .collect()
    }

    /// The field that finds.
    #[cfg(test)]
    pub(crate) fn find(&self) -> WidgetId {
        self.find
    }

    /// The widgets of its list.
    pub(crate) fn widgets(&self) -> impl Iterator<Item = WidgetId> {
        self.entries.iter().map(|(_, id)| *id)
    }

    /// The bar's drop-down or its field of the name, Duplicate, Rename…, Delete, Import…, Export….
    pub(crate) fn bar(&self) -> [WidgetId; 6] {
        self.bar.as_ref().expect("the bar").parts
    }

    /// The words of the note on a set's file and its OK.
    pub(crate) fn told(&self) -> Option<(String, WidgetId)> {
        let bar = self.bar.as_ref().expect("the bar");
        bar.shown.note.clone().zip(bar.ok)
    }

    /// The widget of the row `id`.
    pub(crate) fn widget(&self, id: &RowId) -> WidgetId {
        let row = rows(self).find(|(line, _)| line.id == *id);
        row.expect("a row").1
    }

    /// The buttons of the strip that asks.
    pub(crate) fn asked(&self) -> Option<[WidgetId; 2]> {
        self.asked
    }

    /// What the row `id` shows.
    pub(crate) fn shown(&self, tree: &mut impl Tree, id: &RowId) -> Shown {
        let (_, widget) = rows(self).find(|(line, _)| line.id == *id).expect("a row");
        let shown = tree.edit_id(widget, |mut row| {
            let mut row = row.downcast::<KeysRow>();
            let cell = row.widget.cell.id();
            let strip = match &mut row.widget.strip {
                Some(strip) => Some(row.ctx.get_mut(strip).widget.text.clone()),
                None => None,
            };
            let mut of_cell = row.ctx.get_mut(&mut row.widget.cell);
            let of_cell = of_cell.downcast::<KeysButton>();
            let waits = of_cell.widget.face == Face::Waiting;
            Shown {
                cell,
                waits: waits.then(|| of_cell.widget.text.clone()),
                strip,
                asked: self.asked.map(|[yes, _]| yes),
            }
        });
        shown.expect("it stands")
    }

    /// ↺ of the row `id`.
    pub(crate) fn back(&self, tree: &mut impl Tree, id: &RowId) -> WidgetId {
        let (_, widget) = rows(self).find(|(line, _)| line.id == *id).expect("a row");
        buttons(tree, widget).expect("it stands")[1]
    }
}
