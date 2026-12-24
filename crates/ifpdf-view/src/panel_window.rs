//! A panel's own window, of a document window: its commands run in
//! that session window. What it shows is [`Session::window_content`]: a row across the top, a picture
//! ([`PictureView`], the section's own widget), a column at the right and the status line, each only
//! where the panel gives it. Rows are built by [`content::build`] as the Settings window builds its
//! tab. Values that only change their shown texts (a slider's place, the picture) are set in place,
//! so a drag in the picture or along a slider goes on.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use ifpdf_view_commands::log_rows::EVERY;
use ifpdf_view_commands::{
    Chord, Content, Invocation, KeyEvent, MARK_PICKER, NavigatorAct, PanelPicture, Session, Text,
    Texts, WindowContent, WindowId as SessionId,
};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, CollectionWidget, ErasedAction, KeyboardEvent, LayoutCtx,
    MeasureCtx, NewWidget, PaintCtx, PropertiesMut, PropertiesRef, RegisterCtx, Widget, WidgetId,
    WidgetMut, WidgetPod, WidgetTag,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::peniko::Color;
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{Gap, Padding};
use masonry::widgets::{Flex, Label, SizedBox};
use tracing::{Span, trace_span};

use crate::content::{self, Bound};
use crate::frame::{Focus, blank, closing_run, field_chord, show, shows, typed_run};
use crate::shell::Input;
use crate::view::Tree;
use crate::widgets::amount::AmountAct;
use crate::widgets::graph::GraphAct;
use crate::widgets::ink_row::{RowClick, hold_click};
use crate::widgets::picture::PictureView;
use crate::widgets::scroll::Scroll;
use crate::widgets::zoom_field::{ZoomAct, opens_list};

/// The window's first size, logical pixels, and its least.
pub(crate) const SIZE: (f64, f64) = (1000.0, 700.0);
pub(crate) const MIN_SIZE: (f64, f64) = (560.0, 400.0);
/// Its first place: this far right and down of the document window, logical pixels.
pub(crate) const OFFSET: f64 = 40.0;
/// The window's color, the side panel's.
pub(crate) const WINDOW: Color = Color::from_rgb8(0x2a, 0x2a, 0x2a);
/// The column's width, the row's and the status line's height.
const COLUMN: f64 = 280.0;
const TOP: f64 = 36.0;
const STATUS: f64 = 24.0;
/// Between the column's items.
const GAP: f64 = 6.0;

pub(crate) const ROOT: WidgetTag<PanelRoot> = WidgetTag::named("panel window");
pub(crate) const ROW: WidgetTag<SizedBox> = WidgetTag::named("panel row");
pub(crate) const ITEMS: WidgetTag<Flex> = WidgetTag::named("panel column");
pub(crate) const LINE: WidgetTag<Label> = WidgetTag::named("panel status");

/// What the window keeps beside its widgets: its session window and its panel, what it shows and the
/// bindings of its rows.
pub(crate) struct State {
    pub(crate) window: SessionId,
    pub(crate) panel: &'static str,
    /// The picture's widget, and its binding where the panel gives one.
    picture: (WidgetId, Option<Bound>),
    /// What it shows, and in which language.
    shown: Option<WindowContent>,
    language: Option<ifpdf_view_commands::Language>,
    above: Vec<(WidgetId, Bound)>,
    beside: Vec<(WidgetId, Bound)>,
    /// The field typed into that has the focus ([`takes_key`], [`gives_key`]).
    field: Cell<Option<WidgetId>>,
    /// A choice from a list that took the focus, to be scrolled into view ([`into_view`]).
    focused: Cell<Option<WidgetId>>,
    /// The row whose click is held back, shared with [`PanelRoot`].
    clicked: Rc<Cell<Option<WidgetId>>>,
    /// A part held as it is shown differs from what is to be shown ([`wake`]).
    waits: bool,
}

/// The window's root: the row, the picture, the column and the status line, placed.
pub(crate) struct PanelRoot {
    above: WidgetPod<SizedBox>,
    picture: WidgetPod<PictureView>,
    beside: WidgetPod<Scroll<Flex>>,
    status: WidgetPod<SizedBox>,
    parts: Parts,
    /// The row whose click is held back until the field the press leaves has given its text, as a
    /// document window's.
    clicked: Rc<Cell<Option<WidgetId>>>,
}

/// The parts the panel gives.
#[derive(Clone, Copy, PartialEq)]
struct Parts {
    above: bool,
    picture: bool,
    beside: bool,
    status: bool,
}

/// The place of a picture where the panel gives none.
fn blank_picture(panel: &str) -> PanelPicture {
    PanelPicture {
        panel: panel.to_string(),
        id: String::new(),
        image: None,
        ratio: 1.0,
        name: Text::Plain(String::new()),
    }
}

/// The own window's root of `panel`, of `window`; the first [`refresh`] fills it.
pub(crate) fn root(window: SessionId, panel: &'static str) -> (NewWidget<PanelRoot>, State) {
    let picture = PictureView::new(&blank_picture(panel), String::new());
    let picture = NewWidget::new(picture);
    let id = picture.id();
    let above = NewWidget::new(SizedBox::empty())
        .with_tag(ROW)
        .with_props(Padding::from_vh(6.0.px(), 12.0.px()));
    let items = NewWidget::new(Flex::column().cross_axis_alignment(CrossAxisAlignment::Stretch))
        .with_tag(ITEMS)
        .with_props(Padding::from_vh(8.0.px(), 12.0.px()))
        .with_props(Gap::ZERO);
    let line = NewWidget::new(Label::new("")).with_tag(LINE);
    let status =
        NewWidget::new(SizedBox::new(line)).with_props(Padding::from_vh(3.0.px(), 8.0.px()));
    let clicked = Rc::new(Cell::new(None));
    let root = PanelRoot {
        above: above.to_pod(),
        picture: picture.to_pod(),
        beside: NewWidget::new(Scroll::new(items)).to_pod(),
        status: status.to_pod(),
        parts: Parts {
            above: true,
            // Bound to none yet, it has nobody to tell its size.
            picture: false,
            beside: true,
            status: true,
        },
        clicked: clicked.clone(),
    };
    let state = State {
        window,
        panel,
        picture: (id, None),
        shown: None,
        language: None,
        above: Vec::new(),
        beside: Vec::new(),
        field: Cell::new(None),
        focused: Cell::new(None),
        clicked,
        waits: false,
    };
    (NewWidget::new(root).with_tag(ROOT), state)
}

/// The window's title as its panel gives it.
pub(crate) fn title(texts: &Texts, content: &WindowContent) -> String {
    content::text(texts, &content.title)
}

/// The window brought to `shown`: the picture set in place; the row and the column set in place where
/// only their shown texts changed, else built again; the status line. A part with a row whose click is
/// yet to come, or with a control a pointer press holds, stays as shown,
/// so that the control acts at its release; the next refresh compares with what the screen has.
pub(crate) fn refresh(
    tree: &mut impl Tree,
    state: &mut State,
    session: &Session,
    texts: &Texts,
    mut shown: WindowContent,
) {
    let clicked = state.clicked.get();
    let pressed = tree.pressed();
    let held = |bound: &[(WidgetId, Bound)]| {
        (bound.iter())
            .any(|(id, bound)| Some(*id) == clicked || Some(*id) == pressed && bound.holds())
    };
    state.waits = false;
    if let Some(last) = &state.shown {
        for (bound, shown, last) in [
            (&state.above, &mut shown.above, &last.above),
            (&state.beside, &mut shown.beside, &last.beside),
        ] {
            if held(bound) && shown != last {
                shown.clone_from(last);
                state.waits = true;
            }
        }
    }
    let parts = Parts {
        above: shown.above.is_some(),
        picture: shown.picture.is_some(),
        beside: shown.beside.is_some(),
        status: shown.status.is_some(),
    };
    let blank = blank_picture(state.panel);
    let picture = shown.picture.as_ref().unwrap_or(&blank);
    let name = content::text(texts, &picture.name);
    let bound = (shown.picture.as_ref()).map(|picture| Bound::Picture {
        panel: picture.panel.clone(),
        id: picture.id.clone(),
    });
    let another = bound.is_some() && bound != state.picture.1;
    // In one edit, so another picture is told the size of its place among the parts there are now.
    tree.edit(ROOT, |mut root| {
        PanelRoot::set_parts(&mut root, parts);
        let mut view = root.ctx.get_mut(&mut root.widget.picture);
        if another {
            PictureView::renew(&mut view);
        }
        PictureView::set(&mut view, picture, name);
    });
    state.picture.1 = bound;
    // Another language builds every row again: their texts are keys, equal in either.
    let language = session.language();
    content::set_language(language.clone());
    let last = state
        .shown
        .take()
        .filter(|_| state.language.as_ref() == Some(&language));
    state.language = Some(language);
    let last = last.as_ref();
    let none = Content::List(Vec::new());
    let above = shown.above.as_ref().unwrap_or(&none);
    let old = last.map(|last| last.above.as_ref().unwrap_or(&none));
    if !in_place(tree, &state.above, texts, old, above) {
        let mut bound = Vec::new();
        let built = content::build(texts, above, false, &mut bound);
        tree.edit(ROW, |mut row| SizedBox::set_child(&mut row, built));
        state.above = bound;
    }
    let beside = shown.beside.as_ref().unwrap_or(&none);
    let old = last.map(|last| last.beside.as_ref().unwrap_or(&none));
    if !in_place(tree, &state.beside, texts, old, beside) {
        let items = match beside {
            Content::List(items) => items.as_slice(),
            other => std::slice::from_ref(other),
        };
        let mut bound = Vec::new();
        tree.edit(ITEMS, |mut list| {
            Flex::clear(&mut list);
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    Flex::add_fixed_spacer(&mut list, GAP.px());
                }
                Flex::add_fixed(&mut list, content::build(texts, item, false, &mut bound));
            }
        });
        state.beside = bound;
    }
    if last.is_none_or(|last| last.status != shown.status) {
        let status = shown.status.as_ref();
        let text = status.map_or_else(String::new, |status| content::text(texts, status));
        tree.edit(LINE, |mut line| Label::set_text(&mut line, text));
    }
    if clicked.is_some_and(|row| state.bound().all(|(id, _)| id != row)) {
        state.clicked.set(None);
    }
    state.shown = Some(shown);
    // A row built anew took its field with it, which tells nothing then.
    let field = state.field.get();
    let there = |field: &WidgetId| state.bound().any(|(id, _)| id == *field);
    state.field.set(field.filter(there));
}

/// When the window is to be refreshed with no event, as [`crate::frame::wake`]: a press let go off its
/// control runs nothing that would refresh it.
pub(crate) fn wake(state: &State, now: Instant) -> Option<Instant> {
    state.waits.then(|| now + EVERY)
}

/// The shown texts of `old` changed to `new` set in place; `false`
/// where the widgets themselves differ.
fn in_place(
    tree: &mut impl Tree,
    bound: &[(WidgetId, Bound)],
    texts: &Texts,
    old: Option<&Content>,
    new: &Content,
) -> bool {
    let Some(old) = old else {
        return false;
    };
    if blank(old) != blank(new) {
        return false;
    }
    let ids: Vec<WidgetId> = (bound.iter())
        .filter(|(_, b)| b.in_place())
        .map(|(id, _)| *id)
        .collect();
    let mut now = Vec::new();
    shows(texts, new, &mut now);
    if ids.len() != now.len() {
        return false;
    }
    for (id, now) in ids.into_iter().zip(now) {
        tree.edit_id(id, |widget| show(widget, now));
    }
    true
}

impl State {
    /// The window's widgets that act, each with its binding.
    pub(crate) fn bound(&self) -> impl Iterator<Item = (WidgetId, &Bound)> {
        let picture = (self.picture.1.iter()).map(|bound| (self.picture.0, bound));
        let rows = self.above.iter().chain(&self.beside);
        picture.chain(rows.map(|(widget, bound)| (*widget, bound)))
    }
}

/// The field whose list a key opens before the window's widgets see it, as
/// [`crate::settings_window::takes_key`].
pub(crate) fn takes_key(state: &State, chord: Chord) -> Option<WidgetId> {
    let entry = |field: &WidgetId| {
        let mut bound = state.bound();
        bound.any(|(id, bound)| id == *field && matches!(bound, Bound::Entry { .. }))
    };
    let field = state.field.get().filter(|_| opens_list(chord));
    field.filter(entry)
}

/// A key the window's field in use gives away before the window's widgets see it, as
/// [`crate::settings_window::gives_key`].
pub(crate) fn gives_key(
    state: &State,
    event: &KeyboardEvent,
    bound: impl Fn(Chord) -> bool,
) -> Option<(Chord, KeyEvent)> {
    state.field.get()?;
    (crate::keys::of(event).filter(|(chord, _)| takes_key(state, *chord).is_some()))
        .or_else(|| field_chord(event, bound))
}

/// What the window runs as it closes, as [`crate::settings_window::closing`]; nothing where it closes
/// because the panel's extension was switched off or stopped: the refusal would be of something
/// nobody did.
pub(crate) fn closing(
    tree: &mut impl Tree,
    state: &State,
    session: &Session,
) -> Option<Invocation> {
    let run = closing_run(tree, state.bound())?;
    session.panel_runs(state.panel).then_some(run)
}

/// The choice that took the focus scrolled into view, as [`crate::frame::into_view`].
pub(crate) fn into_view(tree: &mut impl Focus, state: &State) {
    if let Some(widget) = state.focused.take() {
        tree.show_widget(widget);
    }
}

/// What a widget's action asks of the shell, in the session window: a picture's acts, and the kinds
/// of content of a panel as [`crate::frame::input_of`] has them in a section, but for a row's hover; a
/// swatch opens the color picker in the document window.
pub(crate) fn act(state: &State, widget: WidgetId, action: ErasedAction) -> Option<Input> {
    let bound = (state.bound())
        .find(|(id, _)| *id == widget)
        .map(|(_, bound)| bound.clone())?;
    match bound {
        Bound::Picture { panel, id } => Some(Input::Picture {
            panel,
            id,
            own_window: true,
            done: *action.downcast().ok()?,
        }),
        Bound::Run(run) | Bound::Twice { run, .. } => Some(Input::Run(run)),
        Bound::Slide(run, key, max) => match *action.downcast::<NavigatorAct>().ok()? {
            NavigatorAct::Slide(at) => content::with_number(run, key, at * max).map(Input::Run),
            _ => None,
        },
        Bound::Rail(run, key, range) => match *action.downcast::<NavigatorAct>().ok()? {
            NavigatorAct::Slide(at) => content::railed(run, key, range, at).map(Input::Run),
            _ => None,
        },
        Bound::Graph(marks) => {
            let act = action.downcast::<GraphAct>().ok()?;
            let (run, key) = marks.into_iter().nth(act.mark)?;
            content::with_number(run, key, act.percent).map(Input::Run)
        }
        Bound::Amount { .. } | Bound::Count { .. } | Bound::Field { .. } => {
            match *action.downcast::<AmountAct>().ok()? {
                AmountAct::Entered(text) => typed_run(bound, &text, false),
                AmountAct::Left(text) => {
                    state
                        .field
                        .set(state.field.get().filter(|field| *field != widget));
                    typed_run(bound, &text?, true)
                }
                AmountAct::Focused => {
                    state.field.set(Some(widget));
                    None
                }
            }
            .map(Input::Run)
        }
        Bound::Entry { .. } => match *action.downcast::<ZoomAct>().ok()? {
            ZoomAct::Entered(text) => typed_run(bound, &text, false),
            ZoomAct::Left(text) => {
                state
                    .field
                    .set(state.field.get().filter(|field| *field != widget));
                typed_run(bound, &text?, true)
            }
            ZoomAct::List(run) => Some(run),
            ZoomAct::Focused => {
                state.field.set(Some(widget));
                None
            }
            ZoomAct::Escape | ZoomAct::Pressed => None,
        }
        .map(Input::Run),
        Bound::Pick => match *action.downcast::<ZoomAct>().ok()? {
            ZoomAct::List(run) => Some(Input::Run(run)),
            ZoomAct::Focused => {
                state.focused.set(Some(widget));
                None
            }
            _ => None,
        },
        Bound::Split(face) => match *action.downcast::<ZoomAct>().ok()? {
            ZoomAct::List(run) => Some(Input::Run(run)),
            ZoomAct::Pressed => Some(Input::Run(face)),
            _ => None,
        },
        Bound::Row { run, context, .. } => {
            let click = action.downcast::<RowClick>().ok()?;
            if click.hover.is_some() {
                return None;
            }
            state.clicked.set(None);
            let secondary = click.secondary || (click.control && cfg!(target_os = "macos"));
            // One with no context answers a right click as a left one.
            context.filter(|_| secondary).or(run).map(Input::Run)
        }
        Bound::Swatch(run) if run.id == MARK_PICKER => {
            let command = crate::picker::mark_command(&run)?;
            Some(Input::Picker(crate::picker::PickerInput::OpenMark {
                command,
                top: 0.0,
                corner: None,
            }))
        }
        Bound::Swatch(run) => Some(Input::Run(run)),
        _ => None,
    }
}

impl PanelRoot {
    /// Gives the places of the parts left out to the others.
    fn set_parts(this: &mut WidgetMut<'_, Self>, parts: Parts) {
        if this.widget.parts != parts {
            this.widget.parts = parts;
            this.ctx.request_layout();
        }
    }
}

impl Widget for PanelRoot {
    type Action = ();

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        hold_click(&self.clicked, ctx, action, source);
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.above);
        ctx.register_child(&mut self.picture);
        ctx.register_child(&mut self.beside);
        ctx.register_child(&mut self.status);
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
        let parts = self.parts;
        ctx.set_stashed(&mut self.above, !parts.above);
        ctx.set_stashed(&mut self.picture, !parts.picture);
        ctx.set_stashed(&mut self.beside, !parts.beside);
        ctx.set_stashed(&mut self.status, !parts.status);
        let top = if parts.above { TOP } else { 0.0 };
        let status = if parts.status { STATUS } else { 0.0 };
        let middle = (size.height - top - status).max(0.0);
        let column = match parts {
            Parts { beside: false, .. } => 0.0,
            Parts { picture: false, .. } => size.width,
            _ => COLUMN.min(size.width),
        };
        let picture = (size.width - column).max(0.0);
        if parts.above {
            ctx.run_layout(&mut self.above, Size::new(size.width, top));
            ctx.place_child(&mut self.above, Point::ORIGIN);
        }
        if parts.picture {
            ctx.run_layout(&mut self.picture, Size::new(picture, middle));
            ctx.place_child(&mut self.picture, Point::new(0.0, top));
        }
        if parts.beside {
            ctx.run_layout(&mut self.beside, Size::new(column, middle));
            ctx.place_child(&mut self.beside, Point::new(picture, top));
        }
        if parts.status {
            ctx.run_layout(&mut self.status, Size::new(size.width, status));
            ctx.place_child(&mut self.status, Point::new(0.0, top + middle));
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        painter.fill_rect(ctx.content_box(), WINDOW);
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[
            self.above.id(),
            self.picture.id(),
            self.beside.id(),
            self.status.id(),
        ])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("PanelRoot", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_view_commands::Key;
    use masonry::core::keyboard::{Code, Key as Logical, NamedKey};
    use masonry::core::{KeyboardEvent, Modifiers, WidgetId};
    use serde_json::json;

    use super::{gives_key, takes_key};
    use crate::content::Bound;
    use crate::testing::acme::{self, alt_down, listed, state};
    use crate::testing::{Bench, bench_at};




    #[test]
    fn a_list_opens_by_its_key_in_a_panels_own_window() {
        let (registrar, _) = acme::registrar();
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let row = listed(false);
        let area = own.with_list(&row.id, &row.settings)[0];
        own.click(area);
        own.type_text("5");
        let (harness, shown) = own.parts();
        let field = takes_key(shown, alt_down()).expect("the field in use");
        assert_eq!(state(harness, field), (false, true));
        own.key_event(KeyboardEvent {
            code: Code::ArrowDown,
            key: Logical::Named(NamedKey::ArrowDown),
            modifiers: Modifiers::ALT,
            ..KeyboardEvent::default()
        });
        own.key(Key::Down);
        let (harness, shown) = own.parts();
        assert_eq!(state(harness, field), (true, false));
        assert_eq!(takes_key(shown, alt_down()), None, "the list has the keys");
        own.key(Key::Enter);
        let (harness, shown) = own.parts();
        assert_eq!(state(harness, field), (false, false));
        assert_eq!(takes_key(shown, alt_down()), None, "it is left");
        assert_eq!(harness.focused_widget_id(), None);
        assert_eq!(bench.ran(), [row]);
    }





    #[test]
    fn a_choice_with_a_note_in_a_panels_own_window() {
        use crate::testing::acme::{Beside, LIST, Says, registrar_with};
        use ifpdf_view_extension as wire;

        let column = |chosen: usize, note: &str| {
            let plain = |text: &str| wire::Text::Plain(text.to_string());
            let option = |on: bool| wire::PickOption {
                name: plain(if on { "On" } else { "Off" }),
                note: plain(""),
                enabled: true,
                run: wire::Invocation {
                    id: LIST.to_string(),
                    settings: listed(on).settings,
                },
            };
            let choice = wire::Content::Pick {
                label: plain("Numbers"),
                options: vec![option(true), option(false)],
                chosen,
            };
            let lines = (0..40).map(|n| wire::Content::Label(plain(&format!("Line {n}"))));
            let setting = wire::Content::Setting {
                label: plain("Numbers"),
                control: Box::new(choice),
                note: Some(plain(note)),
            };
            Some(lines.chain([setting]).collect::<Vec<_>>())
        };
        let beside = Beside::default();
        *beside.lock().expect("whole") = column(0, "First");
        let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        // The choice, its note, and how the choice stands to the window's column.
        let ids = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (_, shown) = own.parts();
            let find = |of: Bound| shown.beside.iter().find(|(_, bound)| *bound == of);
            let [pick, note] = [Bound::Pick, Bound::Note].map(|of| find(of).expect("bound").0);
            (pick, note)
        };
        let words = |bench: &mut Bench| {
            let (pick, note) = ids(bench);
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, _) = own.parts();
            let label = harness.get_widget_with_id(note);
            let label = label.downcast::<masonry::widgets::Label>().expect("a note");
            let note = label.inner().text().to_string();
            (acme::heard(harness, pick).0, note)
        };
        let two = |a: &str, b: &str| (a.to_string(), b.to_string());
        let in_view = |bench: &mut Bench, id: WidgetId| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, _) = own.parts();
            let parent = |id: WidgetId| {
                let widget = harness.get_widget_with_id(id);
                widget.ctx().bounding_box()
            };
            let window = parent(harness.root_id());
            let field = parent(id);
            field.y0 >= window.y0 && field.y1 <= window.y1
        };
        let (pick, _) = ids(&mut bench);
        assert!(!in_view(&mut bench, pick), "under the fold");
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let (harness, _) = own.parts();
        for _ in 0..9 {
            if harness.focused_widget_id() != Some(pick) {
                harness.press_tab_key(false);
            }
        }
        assert_eq!(harness.focused_widget_id(), Some(pick));
        bench.settle();
        assert!(in_view(&mut bench, pick), "in view");
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        own.key(Key::Space);
        assert_eq!(state(own.parts().0, pick), (true, false));
        own.key(Key::Down);
        own.key(Key::Enter);
        assert_eq!(bench.ran(), [listed(false)]);
        *beside.lock().expect("whole") = column(1, "Second");
        bench.settle();
        assert_eq!(words(&mut bench), two("Off", "Second"));
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        assert_eq!(own.parts().0.focused_widget_id(), Some(pick), "it stays");

        own.key(Key::Space);
        *beside.lock().expect("whole") = column(1, "Third");
        bench.settle();
        assert_eq!(words(&mut bench), two("Off", "Third"));
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        assert_eq!(state(own.parts().0, pick), (true, false), "still open");
    }



    #[test]
    fn a_typed_number_is_taken_as_a_panels_own_window_closes() {
        let row = listed(false);
        let typed = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let area = own.with_list(&row.id, &row.settings)[0];
            own.click(area);
            own.type_text("5");
        };
        let opened = || {
            let (registrar, _) = acme::registrar();
            let render = Arc::new(crate::view::tests::Stub);
            let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
            bench.run(acme::WINDOW, json!({}));
            bench.ran();
            typed(&mut bench);
            bench
        };
        let mut tabbed = opened();
        let mut own = tabbed.panel_window(acme::PANEL).expect("it is open");
        own.key(Key::Tab);
        let left = tabbed.ran();
        assert_eq!(left.len(), 1, "a value");

        let mut bench = opened();
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        assert_eq!(Vec::from_iter(own.closing()), left);
        typed(&mut bench);
        let off = ifpdf_view_commands::Invocation {
            id: "app.extension".to_string(),
            settings: json!({ "id": acme::ID, "on": false }),
        };
        (bench.shell.try_run(bench.window, off)).expect("it is switched off");
        let mut own = bench.panel_window(acme::PANEL).expect("not closed yet");
        assert_eq!(own.closing(), None);
    }

    /// in a panel's own window a button pressed after a number was typed runs at its
    /// release, though the number changed the column it stands in; let go off it, it runs nothing and
    /// the column asks for a round and shows what it waited for.
    #[test]
    fn a_press_outlives_a_change_of_a_panels_own_window() {
        use crate::testing::acme::{Beside, LIST, Says, registrar_with};
        use ifpdf_view_extension as wire;
        use masonry::core::PointerButton;

        // Not the number's key in its settings, by which the bench finds the number.
        let go = ifpdf_view_commands::Invocation {
            id: LIST.to_string(),
            settings: json!({ "go": true }),
        };
        let column = |shown: &str| {
            let plain = |text: &str| wire::Text::Plain(text.to_string());
            let run = |settings| wire::Invocation {
                id: LIST.to_string(),
                settings,
            };
            let number = wire::Content::Count {
                label: plain("Numbers"),
                value: "12".to_string(),
                unit: plain(""),
                run: run(json!({})),
                key: "on".to_string(),
            };
            let button = wire::Content::Button {
                label: plain(shown),
                run: run(go.settings.clone()),
                enabled: true,
            };
            Some(vec![number, button])
        };
        let beside = Beside::default();
        *beside.lock().expect("whole") = column("Before");
        let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        let now = std::time::Instant::now();
        let waits = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            super::wake(own.parts().1, now).is_some()
        };
        // The words on the button.
        let says = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let button = own.find(LIST, &go.settings)[0].widget();
            let button = own.parts().0.get_widget_with_id(button);
            let words = button.children()[0].downcast::<masonry::widgets::Label>();
            words.expect("a label").inner().text().to_string()
        };
        // A number typed, then the button pressed: the number's command changes the column.
        let press = |bench: &mut Bench, then: &str| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let field = own.find(LIST, &json!({}))[0];
            let button = own.find(LIST, &go.settings)[0].widget();
            own.click(field);
            own.type_text("5");
            let (harness, _) = own.parts();
            *beside.lock().expect("whole") = column(then);
            let place = harness.get_widget_with_id(button);
            let own = place.ctx().border_box();
            let at = place.ctx().window_transform().transform_rect_bbox(own);
            harness.mouse_move(at.center());
            harness.mouse_button_press(Some(PointerButton::Primary));
            bench.settle();
        };
        let release = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, _) = own.parts();
            harness.mouse_button_release(Some(PointerButton::Primary));
            bench.settle();
        };

        press(&mut bench, "After");
        assert_eq!(
            (says(&mut bench).as_str(), waits(&mut bench)),
            ("Before", true)
        );
        let number = bench.ran();
        assert_eq!(number.len(), 1, "{number:?}");
        assert_ne!(number, std::slice::from_ref(&go));
        release(&mut bench);
        assert_eq!(bench.ran(), std::slice::from_ref(&go));
        assert_eq!(
            (says(&mut bench).as_str(), waits(&mut bench)),
            ("After", false)
        );

        press(&mut bench, "Last");
        assert_eq!(bench.ran(), number);
        assert_eq!(
            (says(&mut bench).as_str(), waits(&mut bench)),
            ("After", true)
        );
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        own.parts()
            .0
            .mouse_move(masonry::kurbo::Point::new(5.0, 590.0));
        release(&mut bench);
        assert_eq!(bench.ran(), []);
        assert_eq!(
            (says(&mut bench).as_str(), waits(&mut bench)),
            ("Last", false)
        );
    }




    #[test]
    fn a_chord_from_a_field_of_a_panels_own_window() {
        use crate::testing::acme::{Beside, LIST, Says, primary, registrar_with};
        use ifpdf_view_extension as wire;

        let plain = |text: &str| wire::Text::Plain(text.to_string());
        let number = wire::Content::Count {
            label: plain("Numbers"),
            value: "12".to_string(),
            unit: plain(""),
            run: wire::Invocation {
                id: LIST.to_string(),
                settings: json!({}),
            },
            key: "on".to_string(),
        };
        for column in [None, Some(vec![number])] {
            let typed = || {
                let beside: Beside = Arc::default();
                beside.lock().expect("whole").clone_from(&column);
                let (registrar, _) = registrar_with(Says::default(), beside);
                let render = Arc::new(crate::view::tests::Stub);
                let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
                bench.run(acme::WINDOW, json!({}));
                bench.ran();
                let mut own = bench.panel_window(acme::PANEL).expect("it is open");
                let row = listed(false);
                let field = if column.is_some() {
                    own.find(LIST, &json!({}))[0]
                } else {
                    own.with_list(&row.id, &row.settings)[0]
                };
                own.click(field);
                own.type_text("5");
                bench
            };
            let mut tabbed = typed();
            let mut own = tabbed.panel_window(acme::PANEL).expect("it is open");
            own.key(Key::Tab);
            let left = tabbed.ran();
            assert_eq!(left.len(), 1, "a value");

            let mut bench = typed();
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (_, shown) = own.parts();
            let cut = primary(Code::KeyX, "x");
            assert_eq!(gives_key(shown, &cut, |_| true), None, "the field's own");
            own.key_event(primary(Code::KeyW, "w"));
            assert_eq!(bench.ran(), left);
            assert!(bench.panel_window(acme::PANEL).is_none(), "closed");
        }
    }
}
