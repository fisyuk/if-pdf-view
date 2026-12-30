//! The window of the question about a document's file:
//! what the file leaves out, the choices with what comes of each, a number, and OK. Each document
//! window has one of its own, over it. What is chosen goes to the session's draft
//! ([`Session::file_question_set`]); OK alone runs something. Everything changes in place, for a press
//! takes the focus from the number first, and by it every line changes under that press.
//!
//! [`Session::file_question_set`]: ifpdf_view_commands::Session::file_question_set

use std::cell::Cell;
use std::rc::Rc;

use ifpdf_view_commands::{
    Error, FileQuestion, Language, Text, TextKey, Texts, WindowId as SessionId,
};
use ifpdf_view_extension::Draft;
use masonry::accesskit::{Action, Node, Role, Toggled};
use masonry::core::keyboard::{Key, KeyState, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ActionCtx, ChildrenIds, CollectionWidget, ErasedAction, EventCtx,
    KeyboardEvent, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PointerButton,
    PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx, StyleProperty, TextEvent, Update,
    UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod, WidgetTag,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LenReq, Length, SizeDef};
use masonry::parley::FontWeight;
use masonry::peniko::Color;
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{ContentColor, Gap, Padding};
use masonry::theme::TEXT_COLOR;
use masonry::widgets::{Button, ButtonPress, Flex, Label, SizedBox};
use tracing::{Span, trace_span};

use crate::content::{self, Numbers, SECONDARY};
use crate::frame::Focus;
use crate::update_window::{GAP, HEAD_SIZE, MARGIN, Spoken, TEXT_SIZE, label};
use crate::view::Tree;
use crate::widgets::amount::{Amount, AmountAct, number, shown};
use crate::widgets::elided::Elided;
use crate::widgets::explain::{Explain, ExplainAct, Explained};
use crate::widgets::icon::CURRENT;
use crate::widgets::ink_row::{InkRow, RowAct, hold_click};
use crate::widgets::ring;
use crate::widgets::scroll::Scroll;

/// The window's size in logical pixels, all of it in sight in both languages with the line of what
/// cannot be, and its least.
pub(crate) const SIZE: (f64, f64) = (430.0, 356.0);
pub(crate) const MIN_SIZE: (f64, f64) = (430.0, 240.0);

/// Beside the words of a row.
const SIDE: f64 = 8.0;
/// The room of the number, its longest in it.
const NUMBER: f64 = 96.0;

const SCROLL: WidgetTag<Scroll<Flex>> = WidgetTag::named("file question scroll");
const BODY: WidgetTag<Flex> = WidgetTag::named("file question body");
const SPOKEN: WidgetTag<Spoken> = WidgetTag::named("file question spoken");
const OK: WidgetTag<Label> = WidgetTag::named("file question ok");

/// What a control asks of the driver.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Asked {
    /// This stands chosen now.
    Draft(Draft),
    /// OK.
    Run,
    /// The word of a text the field does not take.
    Refused(Error),
}

/// The parts of a choice that change.
struct Line {
    choice: WidgetId,
    row: WidgetId,
    size: WidgetId,
}

/// The window's own state.
pub(crate) struct State {
    pub(crate) window: SessionId,
    shown: Option<(Language, FileQuestion)>,
    lines: Vec<Line>,
    number: Option<WidgetId>,
    refused: Option<WidgetId>,
    #[cfg(test)]
    icon: Option<WidgetId>,
    ok: WidgetId,
    /// The icon whose box is open.
    open: Cell<Option<WidgetId>>,
    /// What took the focus, to be scrolled into view.
    focused: Cell<Option<WidgetId>>,
    /// Shared with [`Root`].
    clicked: Rc<Cell<Option<WidgetId>>>,
    /// The question is gone, and the window is about to close.
    pub(crate) ended: bool,
}

/// The window's root with nothing in it yet: the first [`round`] fills it.
pub(crate) fn root(window: SessionId) -> (NewWidget<Root>, State) {
    let body = Flex::column().cross_axis_alignment(CrossAxisAlignment::Stretch);
    let body = NewWidget::new(body)
        .with_tag(BODY)
        .with_props(Gap::new(GAP.px()));
    let text = Label::new("").with_style(StyleProperty::FontSize(TEXT_SIZE));
    let ok = NewWidget::new(Button::new(NewWidget::new(text).with_tag(OK)));
    let ok_id = ok.id();
    let inner = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with(NewWidget::new(Scroll::new(body)).with_tag(SCROLL), 1.0)
        .with_fixed(NewWidget::new(Spoken(String::new())).with_tag(SPOKEN))
        .with_fixed(NewWidget::new(Flex::row().with_spacer(1.0).with_fixed(ok)));
    let inner = NewWidget::new(inner).with_props((Padding::all(MARGIN.px()), Gap::new(GAP.px())));
    let clicked = Rc::new(Cell::new(None));
    let root = Root {
        child: inner.to_pod(),
        clicked: Rc::clone(&clicked),
    };
    let state = State {
        window,
        shown: None,
        lines: Vec::new(),
        number: None,
        refused: None,
        #[cfg(test)]
        icon: None,
        ok: ok_id,
        open: Cell::new(None),
        focused: Cell::new(None),
        clicked,
        ended: false,
    };
    (NewWidget::new(root), state)
}

/// The window brought to `question`; made anew only as its lines are others, the first time the
/// focus on what stands chosen.
pub(crate) fn round(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    question: FileQuestion,
    (texts, language): (&Texts, Language),
) {
    let shape = |(language, question): &(Language, FileQuestion)| {
        let names: Vec<_> = (question.choices.iter())
            .map(|(name, _)| name.clone())
            .collect();
        let number = question.number.as_ref();
        let number = number.map(|number| (number.label.clone(), number.about.clone()));
        let words = (question.title.clone(), question.note.clone());
        (language.clone(), words, names, number)
    };
    let new = (language, question);
    let same = (state.shown.as_ref()).is_some_and(|shown| shape(shown) == shape(&new));
    if !same {
        build(tree, state, &new.1, texts);
    } else if state.shown.as_ref() != Some(&new) {
        change(tree, state, &new.1, texts);
    }
    if state.shown.is_none()
        && let Some(line) = state.lines.get(new.1.chosen)
    {
        tree.focus(line.choice);
    }
    state.shown = Some(new);
}

/// The lines of `question` made.
fn build(tree: &mut impl Tree, state: &mut State, question: &FileQuestion, texts: &Texts) {
    let say = |text: &Text| content::text(texts, text);
    let head = say(&question.title);
    let title = (HEAD_SIZE, FontWeight::SEMI_BOLD);
    let mut body = vec![label(&head, title, TEXT_COLOR).erased()];
    let mut spoken = vec![head];
    if let Some(note) = &question.note {
        spoken.push(say(note));
        body.push(gray(&say(note)).erased());
    }

    state.lines.clear();
    let mut rows = Flex::column().cross_axis_alignment(CrossAxisAlignment::Stretch);
    for (at, (name, size)) in question.choices.iter().enumerate() {
        let (name, size) = (say(name), size.as_ref().map(&say).unwrap_or_default());
        let chosen = at == question.chosen;
        let words = gray(&size).with_props(ContentColor::new(size_color(chosen)));
        let words_id = words.id();
        let line = Flex::row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .with(NewWidget::new(Elided::new(name.clone())), 1.0)
            .with_fixed(words);
        let line = NewWidget::new(line).with_props((
            Gap::new(SIDE.px()),
            Padding::from_vh(Length::ZERO, SIDE.px()),
        ));
        let row = NewWidget::new(InkRow::new(line.erased(), false, false, false, None));
        let row_id = row.id();
        let choice = NewWidget::new(Choice {
            row: row.to_pod(),
            chosen,
            name,
            size,
        });
        state.lines.push(Line {
            choice: choice.id(),
            row: row_id,
            size: words_id,
        });
        rows = rows.with_fixed(choice);
    }
    body.push(NewWidget::new(rows).with_props(Gap::ZERO).erased());

    state.number = None;
    state.open.set(None);
    if let Some(asked) = &question.number {
        let name = say(&asked.label);
        let field = Amount::new(
            name.clone(),
            None,
            (asked.value, asked.decimals),
            String::new(),
            true,
        );
        let field = NewWidget::new(field.within(asked.range, asked.decimals).bare());
        state.number = Some(field.id());
        let field = NewWidget::new(SizedBox::new(field).width(NUMBER.px()));
        let field = match &asked.about {
            Some(about) => {
                let icon = content::explain(texts, about);
                #[cfg(test)]
                {
                    state.icon = Some(icon.id());
                }
                NewWidget::new(Explained::new(field.erased(), icon, None)).erased()
            }
            None => field.erased(),
        };
        let name = Label::new(name).with_style(StyleProperty::FontSize(TEXT_SIZE));
        let line = Flex::row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .with_fixed(NewWidget::new(name))
            .with_fixed(field)
            .with_spacer(1.0);
        let line = NewWidget::new(line).with_props(Gap::new(SIDE.px()));
        body.push(line.erased());
    }

    state.refused = None;
    if let Some(why) = &question.refused {
        let line = refusal(&say(why));
        state.refused = Some(line.id());
        body.push(line.erased());
    }
    tree.edit(BODY, |mut flex| {
        Flex::clear(&mut flex);
        for widget in body {
            Flex::add_fixed(&mut flex, widget);
        }
    });
    let ok = say(&Text::Key(TextKey::message("picker-ok")));
    tree.edit(OK, |mut label| Label::set_text(&mut label, ok));
    tree.edit(SPOKEN, |mut told| {
        told.widget.0 = spoken.join("\n");
        told.ctx.request_accessibility_update();
    });
}

/// What `question` has otherwise than the window shows, in the widgets there are.
fn change(tree: &mut impl Tree, state: &mut State, question: &FileQuestion, texts: &Texts) {
    for (at, (line, (_, size))) in state.lines.iter().zip(&question.choices).enumerate() {
        let size = (size.as_ref()).map(|size| content::text(texts, size));
        let (size, chosen) = (size.unwrap_or_default(), at == question.chosen);
        let words = size.clone();
        tree.edit_id(line.size, |mut label| {
            label.insert_prop(ContentColor::new(size_color(chosen)));
            Label::set_text(&mut label.downcast(), words);
        });
        tree.edit_id(line.choice, |mut choice| {
            Choice::set(&mut choice.downcast(), chosen, size);
        });
    }
    if let (Some(field), Some(asked)) = (state.number, &question.number) {
        let given = shown(asked.value, asked.decimals);
        tree.edit_id(field, |mut field| {
            Amount::set_given(&mut field.downcast(), &given);
        });
    }
    let why = question
        .refused
        .as_ref()
        .map(|why| content::text(texts, why));
    match (state.refused, why) {
        (Some(line), Some(why)) => {
            tree.edit_id(line, |mut line| {
                Label::set_text(&mut line.downcast(), why);
            });
        }
        // The last line of the body: nothing over it moves.
        (None, Some(why)) => {
            let line = refusal(&why);
            state.refused = Some(line.id());
            tree.edit(BODY, |mut body| Flex::add_fixed(&mut body, line));
        }
        (Some(_), None) => {
            state.refused = None;
            tree.edit(BODY, |mut body| {
                let last = body.widget.len() - 1;
                Flex::remove(&mut body, last);
            });
        }
        (None, None) => {}
    }
}

/// The color of a choice's size: gray is hard to read on the blue of what stands chosen.
fn size_color(chosen: bool) -> Color {
    if chosen { TEXT_COLOR } else { SECONDARY }
}

fn gray(text: &str) -> NewWidget<Label> {
    label(text, (TEXT_SIZE, FontWeight::NORMAL), SECONDARY)
}

fn refusal(text: &str) -> NewWidget<Label> {
    label(text, (TEXT_SIZE, FontWeight::NORMAL), TEXT_COLOR)
}

/// What a control's action asks for, by the question shown.
pub(crate) fn act(state: &State, widget: WidgetId, action: &ErasedAction) -> Option<Asked> {
    let (_, question) = state.shown.as_ref()?;
    let value = question.number.as_ref().map(|number| number.value);
    if let Some(act) = action.downcast_ref::<RowAct>() {
        let mut lines = state.lines.iter();
        let chosen = lines.position(|line| line.choice == widget || line.row == widget)?;
        return match act {
            RowAct::Click(click) => {
                state.clicked.set(None);
                let number = value;
                (!click.secondary).then_some(Asked::Draft(Draft { chosen, number }))
            }
            RowAct::Focused => {
                state.focused.set(Some(widget));
                None
            }
            // No row here tells its hover, is of a tree or has a menu.
            RowAct::Hover(_) | RowAct::Left | RowAct::Step(_) | RowAct::Menu(..) => None,
        };
    }
    if let Some(act) = action.downcast_ref::<AmountAct>() {
        let typed = match act {
            AmountAct::Focused => {
                state.focused.set(Some(widget));
                None
            }
            AmountAct::Left(typed) => typed.as_ref(),
            AmountAct::Entered(typed) => Some(typed),
        }?;
        let asked = question.number.as_ref()?;
        let [least, most] = asked.range;
        if typed.trim().is_empty() {
            return None;
        }
        let number = number(typed, asked.decimals);
        let number = number.filter(|number| (least..=most).contains(number));
        let takes = Numbers {
            decimals: asked.decimals,
            range: Some(asked.range),
            ..Numbers::default()
        };
        return Some(match number {
            Some(_) => Asked::Draft(Draft {
                chosen: question.chosen,
                number,
            }),
            None => Asked::Refused(content::refused(typed, takes)),
        });
    }
    if let Some(act) = action.downcast_ref::<ExplainAct>() {
        match act {
            ExplainAct::Came => state.focused.set(Some(widget)),
            ExplainAct::Open(open) => state.open.set(open.then_some(widget)),
        }
        return None;
    }
    (action.is::<ButtonPress>() && widget == state.ok).then_some(Asked::Run)
}

/// What took the focus scrolled into view, as [`crate::frame::into_view`].
pub(crate) fn into_view(tree: &mut impl Focus, state: &State) {
    if let Some(widget) = state.focused.take() {
        tree.show_widget(widget);
    }
}

/// Whether the window takes the key before its widgets: Escape with the box of the icon open, which
/// shuts the box alone ([`shut`]).
pub(crate) fn hears(state: &State, event: &KeyboardEvent) -> bool {
    state.open.get().is_some()
        && event.key == Key::Named(NamedKey::Escape)
        && event.state == KeyState::Down
}

/// Shuts the box of the icon.
pub(crate) fn shut(tree: &mut impl Tree, state: &State) {
    if let Some(icon) = state.open.take() {
        tree.edit_id(icon, |mut icon| Explain::shut(&mut icon.downcast()));
    }
}

/// The root: a row's click after the number the press takes the focus from ([`hold_click`]).
pub(crate) struct Root {
    child: WidgetPod<Flex>,
    clicked: Rc<Cell<Option<WidgetId>>>,
}

impl Widget for Root {
    type Action = NoAction;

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
        ctx.register_child(&mut self.child);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        ctx.redirect_measurement(&mut self.child, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.child, size);
        ctx.place_child(&mut self.child, Point::ORIGIN);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.child.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("FileQuestionRoot", id = id.trace())
    }
}

/// A choice: the row of its name and size, and what of it changes while the row stands, whether it
/// is chosen. It is a stop of Tab; Enter, Space and a screen reader's press choose it.
struct Choice {
    row: WidgetPod<InkRow>,
    chosen: bool,
    name: String,
    size: String,
}

impl Choice {
    fn set(this: &mut WidgetMut<'_, Self>, chosen: bool, size: String) {
        if this.widget.chosen != chosen {
            this.widget.chosen = chosen;
            this.ctx.request_render();
        }
        this.widget.size = size;
        this.ctx.request_accessibility_update();
    }
}

impl Widget for Choice {
    type Action = RowAct;

    fn accepts_focus(&self) -> bool {
        true
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        // The row under it says the click.
        if let PointerEvent::Down(press) = event
            && press.button == Some(PointerButton::Primary)
        {
            ctx.request_focus();
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        // At the key's release, as a button.
        if let TextEvent::Keyboard(key) = event
            && (matches!(&key.key, Key::Character(c) if c == " ")
                || key.key == Key::Named(NamedKey::Enter))
        {
            if key.state == KeyState::Up {
                ctx.submit_action::<RowAct>(RowAct::Click(Default::default()));
            }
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
            ctx.submit_action::<RowAct>(RowAct::Click(Default::default()));
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        if let Update::FocusChanged(on) = event {
            ctx.request_render();
            if *on {
                ctx.submit_action::<RowAct>(RowAct::Focused);
            }
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.row);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        ctx.redirect_measurement(&mut self.row, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let row = ctx.compute_size(&mut self.row, SizeDef::fit(size), size.into());
        ctx.run_layout(&mut self.row, row);
        ctx.place_child(&mut self.row, Point::ORIGIN);
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        if self.chosen {
            painter.fill(ctx.content_box(), CURRENT).draw();
        }
    }

    fn post_paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        if ctx.is_focus_target() {
            ring::draw(painter, ctx.content_box());
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::RadioButton
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(format!("{}, {}", self.name, self.size));
        node.set_toggled(Toggled::from(self.chosen));
        node.add_action(Action::Click);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.row.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Choice", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ifpdf_view_commands::{FileQuestion, Invocation};
    use masonry::accesskit::Action;
    use masonry::core::{FromDynWidget, PointerButton, Widget, WidgetId, WidgetMut, WidgetTag};
    use masonry_testing::{TestHarness, TestHarnessParams};
    use serde_json::json;

    use super::{Asked, Root, SIZE, State, act, root, round};
    use crate::frame::{self, Focus};
    use crate::testing::{Bench, default_property_set, texts_named};
    use crate::view::Tree;
    use crate::widgets::amount::Amount;
    use crate::{App, Identity};

    impl Tree for TestHarness<Root> {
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

    impl Focus for TestHarness<Root> {
        fn focus(&mut self, id: WidgetId) -> bool {
            self.render_root().focus(id)
        }

        fn open_list(&mut self, _: WidgetId) {}

        fn show_widget(&mut self, id: WidgetId) {
            self.process_access_event(frame::asked(Action::ScrollIntoView, id));
        }
    }

    /// The window of the question about a drawing of 400 by 316 with no unit, beside the document
    /// window's bench.
    struct Own {
        bench: Bench,
        harness: TestHarness<Root>,
        state: State,
        /// What OK ran.
        ran: Vec<Invocation>,
        folder: PathBuf,
    }

    impl Drop for Own {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    impl Own {
        fn new(name: &str) -> Own {
            let process = std::process::id();
            let folder = std::env::temp_dir().join(format!("ifpdf-view-question-{process}-{name}"));
            std::fs::create_dir_all(&folder).expect("a scratch folder");
            let file = folder.join("bracket.dxf");
            let pairs = "0 SECTION,2 ENTITIES,0 LINE,8 0,10 0,20 0,11 400,21 316,0 ENDSEC,0 EOF";
            let pairs = pairs
                .split(',')
                .map(|pair| pair.replacen(' ', "\n", 1) + "\n");
            std::fs::write(&file, pairs.collect::<String>()).expect("the drawing");
            let mut bench = Bench::new(App::new(Identity::view()), (900, 600), 1.0);
            bench.open(&file);
            let (root, state) = root(bench.window());
            let mut params = TestHarnessParams::default();
            params.window_size = (SIZE.0 as u32, SIZE.1 as u32).into();
            params.background_color = crate::panel_window::WINDOW;
            params.max_screenshot_size = 512 * TestHarnessParams::KIBIBYTE;
            let harness = TestHarness::create_with(default_property_set(), root, params);
            let mut own = Own {
                bench,
                harness,
                state,
                ran: Vec::new(),
                folder,
            };
            own.round();
            own.acted();
            own
        }

        fn question(&mut self) -> FileQuestion {
            let window = self.bench.window();
            let session = self.bench.shell.session_mut();
            session.file_question(window).expect("it is open")
        }

        fn round(&mut self) {
            let question = self.question();
            let shell = &self.bench.shell;
            let of = (shell.texts(), shell.session().language());
            round(&mut self.harness, &mut self.state, question, of);
        }

        /// The rounds of the application after an event: an action at a time.
        fn acted(&mut self) {
            while let Some((action, widget)) = self.harness.pop_action_erased() {
                let window = self.bench.window();
                let session = self.bench.shell.session_mut();
                match act(&self.state, widget, &action) {
                    Some(Asked::Draft(draft)) => session.file_question_set(window, draft),
                    Some(Asked::Run) => self.ran.extend(session.file_question_run(window)),
                    Some(Asked::Refused(error)) => session.refuse(window, error),
                    None => {}
                }
                self.round();
            }
        }

        fn press(&mut self, widget: WidgetId) {
            let place = self.harness.get_widget_with_id(widget);
            let place = (place.ctx().window_transform())
                .transform_rect_bbox(place.ctx().border_box())
                .center();
            self.harness.mouse_move(place);
            self.harness
                .mouse_button_press(Some(PointerButton::Primary));
            self.acted();
            self.harness
                .mouse_button_release(Some(PointerButton::Primary));
            self.acted();
        }

        fn type_scale(&mut self, text: &str) {
            let field = self.state.number.expect("the scale");
            let field = self.harness.get_widget_with_id(field);
            let area = field.downcast::<Amount>().expect("a number").inner().area();
            self.press(area);
            self.harness.keyboard_type_chars(text);
            self.acted();
        }

        fn row(&self, at: usize) -> WidgetId {
            self.state.lines[at].row
        }

        /// What stands chosen, and the scale.
        fn drafted(&mut self) -> (usize, f64) {
            let question = self.question();
            (question.chosen, question.number.expect("the scale").value)
        }

        fn language(&mut self, language: &str) {
            self.bench
                .run("app.language", json!({ "language": language }));
            self.round();
        }
    }

    /// the press that takes the focus from the scale does what it is of too. Defect: the
    /// widget is built anew under the press, by the new sizes.
    #[test]
    fn a_press_after_typing_counts() {
        let mut own = Own::new("press");
        assert_eq!(texts_named(&mut own.harness).len(), 1);
        own.type_scale("0.5");
        own.press(own.row(2));
        assert_eq!(own.drafted(), (2, 0.5));
        own.type_scale("2");
        own.press(own.state.ok);
        let scaled = Invocation {
            id: "dxf.unit".to_string(),
            settings: json!({ "unit": "in", "scale": 2.0 }),
        };
        assert_eq!(own.ran, [scaled]);
        // Out of the range: the scale before stands.
        own.type_scale("5000");
        own.press(own.row(0));
        assert_eq!(own.drafted(), (0, 2.0));
    }



    #[test]
    fn a_focus_brings_the_question_of_its_window() {
        let mut own = Own::new("focus");
        let window = own.bench.window();
        assert!(own.bench.shell.focused(window));
        own.bench.shell.session_mut().file_question_closed(window);
        assert!(!own.bench.shell.focused(window));
    }

    /// The window as it opens, with a unit too large and the box of the scale's icon open, in English
    /// and Russian.
    #[test]
    fn a_picture_of_the_question_about_a_file() {
        let folder = env!("CARGO_MANIFEST_DIR");
        for (language, end) in [("en", ""), ("ru", "_russian")] {
            let mut own = Own::new(&format!("picture-{language}"));
            own.language(language);
            let compare = |own: &mut Own, name: &str| {
                let name = format!("file_question_{name}{end}");
                own.harness.check_render_snapshot(folder, &name, false);
            };
            compare(&mut own, "1_opened");
            own.press(own.row(4));
            compare(&mut own, "2_refused");
            own.press(own.row(0));
            let icon = own.state.icon.expect("the icon");
            own.press(icon);
            compare(&mut own, "3_about");
        }
    }
}
