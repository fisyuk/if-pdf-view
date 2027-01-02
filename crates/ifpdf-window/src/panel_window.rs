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
    Chord, Content, DocumentId, Hands, Invocation, KeyEvent, MARK_PICKER, PanelCanvas,
    PanelPicture, Session, Text, Texts, WindowContent, WindowId as SessionId,
};
use masonry::core::{ErasedAction, KeyboardEvent, NewWidget, WidgetId};
use masonry::widgets::{Label, SizedBox};

use crate::canvas::{CanvasRun, CanvasView};
use crate::content::{self, Around, Bound, Ran, Read, Stood, blank, run_of, show, shows};
use crate::frame::{
    CENTER_MIN, Entered, Focus, LinesOf, Note, another_document, areas, asked_by, closing_run,
    drop_lines, field_chord, first_given, focus_lines, focus_nearest, holds_typed, line_typed,
    lines_focused, lines_given, of_field, step_in, stepped, takes_hands, typed_into, typed_run,
};
use crate::gray;
use crate::hold::{self, Pointer};
use crate::menu::{RowAsked, RowMenu};
use crate::open_picker::OpenPicker;
pub(crate) use crate::panel_root::{ITEMS, LINE, PanelRoot, Parts, ROOT, ROW, Shared, WINDOW};
use crate::picker::{PickerInput, mark_command};
use crate::second_press::{PressedAgain, SecondPress};
use crate::shell::{Input, Shell};
use crate::view::Tree;
use crate::view_kinds::ViewBound;
use crate::widgets::amount::AmountAct;
use crate::widgets::combo_box::ComboAct;
use crate::widgets::graph::GraphAct;
use crate::widgets::list_row::RowAct;
use crate::widgets::listing::Listing;
use crate::widgets::picture::PictureView;
use crate::widgets::slider::Slid;
use crate::widgets::swatch::SwatchPressed;
use crate::widgets::tool_menu::Closed;

/// The window's first size, logical pixels, and its least.
pub(crate) const SIZE: (f64, f64) = (1000.0, 700.0);
pub(crate) const MIN_SIZE: (f64, f64) = (560.0, 400.0);
/// Its first place: this far right and down of the document window, logical pixels.
pub(crate) const OFFSET: f64 = 40.0;
/// The part above the picture among the parts of the window: no panel has this id.
const ABOVE: &str = "above the picture";
/// What the window keeps beside its widgets: its session window and its panel, what it shows and the
/// bindings of its rows.
pub(crate) struct State {
    pub(crate) window: SessionId,
    pub(crate) panel: &'static str,
    /// The picture's widget, and its binding where the panel gives one.
    picture: (WidgetId, Option<Bound>),
    /// The canvas in the picture's place, kept while it does not show: what it shows is its part's, so
    /// another part is another widget.
    canvas: Option<(WidgetId, Bound)>,
    /// The document window the picture was last brought to.
    pictured: SessionId,
    /// The document it showed at the last [`round`]; none before the first.
    document: Option<Option<DocumentId>>,
    /// The page of it.
    page: Option<usize>,
    /// What the last [`round`] brings is of another document than the window showed: a text half typed
    /// in a field of one line holds nothing back ([`holds_typed`]).
    elsewhere: bool,
    /// The fields of several lines the last [`round`] was given ([`first_given`]).
    lines: Vec<LinesOf>,
    /// A text half typed ran as the last [`round`] began: another is to come ([`wake`]).
    ran: bool,
    /// What it shows, and in which language.
    shown: Option<WindowContent>,
    language: Option<ifpdf_view_commands::Language>,
    above: Vec<(WidgetId, Bound)>,
    beside: Vec<(WidgetId, Bound)>,
    /// Where the bindings of each item of the column end among those, the column's list and its scroll.
    ///
    ends: Vec<usize>,
    list: WidgetId,
    /// Where the pointer is, shared with [`PanelRoot`].
    pointer: Rc<Pointer>,
    /// The field typed into that has the focus ([`takes_key`], [`gives_key`]).
    field: Cell<Option<WidgetId>>,
    /// A choice from a list that took the focus, to be scrolled into view ([`into_view`]).
    focused: Cell<Option<WidgetId>>,
    /// The row of a tree an arrow leads to, to be given the focus ([`into_view`]).
    going: Cell<Option<WidgetId>>,
    /// The menu of a row, by the menu key.
    menu: RowMenu,
    /// The control that acted last, until the next [`round`], as the frame's.
    acted: Cell<Option<WidgetId>>,
    /// The row [`round`] gave the focus back to, whose next `Focused` scrolls nothing.
    given_back: Cell<Option<WidgetId>>,
    /// The widget a press gave the focus to, shared with [`PanelRoot`] ([`crate::frame::escaped`]).
    pub(crate) noted: Note,
    /// The row whose click is held back, shared with [`PanelRoot`].
    clicked: Rc<Cell<Option<WidgetId>>>,
    /// The second press of a double click on a row, shared with [`PanelRoot`].
    second: Rc<SecondPress>,
    /// A part held as it is shown differs from what is to be shown ([`wake`]).
    waits: bool,
    /// The color picker, where a swatch of this window opened it.
    picker: OpenPicker,
    /// Of the widgets that act, the field the focus left last, or the one the press on that swatch took
    /// it from, which has it back as the picker closes.
    before: Cell<Option<WidgetId>>,
    /// A press had given that one the focus as the picker opened.
    before_noted: Cell<bool>,
    /// A step of the number of the field in use ran a command ([`step`]): the next refresh that makes
    /// the field anew gives the focus to the one at its place, as a document window's.
    stepped: Cell<bool>,
    /// As [`PanelRoot::framed`].
    framed: bool,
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
    made(window, panel, Shared::default(), false)
}

/// `panel` in the middle of a window whose frame has `shared`; [`stands`] tells it the window.
pub(crate) fn in_frame(panel: &'static str, shared: Shared) -> (NewWidget<PanelRoot>, State) {
    made(SessionId(0), panel, shared, true)
}

fn made(
    window: SessionId,
    panel: &'static str,
    shared: Shared,
    framed: bool,
) -> (NewWidget<PanelRoot>, State) {
    let picture = PictureView::new(&blank_picture(panel), String::new());
    let picture = NewWidget::new(picture);
    let id = picture.id();
    let (root, list) = PanelRoot::new(picture, shared.clone(), framed.then_some(CENTER_MIN));
    let Shared {
        pointer,
        second,
        clicked,
        noted,
    } = shared;
    let state = State {
        window,
        panel,
        picture: (id, None),
        canvas: None,
        pictured: window,
        document: None,
        page: None,
        elsewhere: false,
        lines: Vec::new(),
        ran: false,
        shown: None,
        language: None,
        above: Vec::new(),
        beside: Vec::new(),
        ends: Vec::new(),
        list,
        pointer,
        field: Cell::new(None),
        focused: Cell::new(None),
        going: Cell::new(None),
        given_back: Cell::new(None),
        menu: RowMenu::default(),
        acted: Cell::new(None),
        noted,
        clicked,
        second,
        waits: false,
        picker: OpenPicker::default(),
        before: Cell::new(None),
        before_noted: Cell::new(false),
        stepped: Cell::new(false),
        framed,
    };
    (NewWidget::new(root).with_tag(ROOT), state)
}

/// The window's title as its panel gives it.
pub(crate) fn title(texts: &Texts, content: &WindowContent) -> String {
    content::text(texts, &content.title)
}

/// The window brought to what its session window shows, the color picker opened from it too; its title
/// now. The picker is closed as Cancel once no row has the swatch that opened it; closed, it leaves the
/// focus where it was.
pub(crate) fn round(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    shell: &mut Shell,
) -> String {
    let (window, panel) = (state.window, state.panel);
    let (another, turned) = typed_under(tree, state, shell);
    let mut content = shell.session().window_content(window, panel);
    Content::mark_all(content.above.iter_mut().chain(&mut content.beside));
    // Of another page than the one it was typed on, what stands beside the field is not held back: the
    // text runs as its leaving runs it, and its command may change what there is to show.
    if turned
        && line_goes(tree, state, &content)
        && let Some(input) = half_typed(tree, state, shell.session())
    {
        shell.input(window, input);
        state.ran = true;
        content = shell.session().window_content(window, panel);
    }
    let (session, texts) = (shell.session(), shell.texts());
    state.second.brought(session.brought_by(window));
    let title = title(texts, &content);
    let mut given = Vec::new();
    for part in content.above.iter().chain(&content.beside) {
        lines_given(panel, part, &mut given);
    }
    let language = session.language();
    // A window that was not there gave nothing: a field in one that opens is given first there.
    let goes_on = !another && state.language.as_ref().is_none_or(|was| *was == language);
    if state.language.as_ref() != Some(&language) {
        // Its texts are of the language it opened in.
        state.picker.close(tree, ROOT);
    }
    let all = |state: &State| Vec::from_iter(state.bound().map(|(id, bound)| (id, bound.clone())));
    let old = all(state);
    let place = |id: WidgetId| Some((id, Stood::of(&old, id, false)?));
    let field = (state.stepped.get()).then(|| place(state.field.get()?));
    let focused = tree.focused().and_then(place);
    let lines = lines_focused(tree, panel, &old);
    // A row clicked, which has no focus, as the frame's.
    let clicked = (state.acted.get().filter(|_| focused.is_none())).and_then(place);
    let clicked = clicked.filter(|(_, stood)| stood.of_row());
    // A field that Enter took the text of, as the frame's.
    if focused.is_some() {
        state.pointer.enter(None);
    }
    let entered = (state.pointer.entered()).and_then(|field| Entered::of(&old, field, false));
    let before = state.before.get().and_then(place);
    let menu = state.menu.row().and_then(place);
    refresh(tree, state, session, texts, content);
    shell.tend_canvases(tree, canvases(state));
    let new = all(state);
    let acted = state.acted.take();
    // Before its own press took it away.
    let around = (focused.as_ref().filter(|(id, _)| acted == Some(*id)))
        .and_then(|(id, _)| Around::of(&old, *id));
    let now = |(id, stood): &(WidgetId, Stood)| match new.iter().any(|(own, _)| own == id) {
        true => Some(*id),
        false => stood.find(&new, acted == Some(*id)),
    };
    // A part held as it was shown is made anew by a later refresh, which the mark waits for.
    if !state.waits {
        state.stepped.set(false);
        if let Some(place) = field.flatten() {
            let own = now(&place).filter(|own| *own != place.0);
            refocus(tree, state, own);
        }
    }
    // A control keeps the keys when it is made anew by its own command, or as a job ends.
    //
    if let Some(place) = focused {
        let own = now(&place);
        if let Some(own) = own.filter(|own| *own != place.0) {
            state.given_back.set(Some(own));
            tree.give(own);
        } else if let Some(around) = around.filter(|_| own.is_none()) {
            state.given_back.set(focus_nearest(tree, &around, &new));
        }
        if own != Some(place.0) && state.noted.get() == Some(place.0) {
            state.noted.set(tree.focused());
        }
    }
    // A field of several lines made anew keeps the focus.
    if let Some((area, field)) = lines
        && tree.look(area, |_| ()).is_none()
        && let Some(own) = field.among(panel, &new)
    {
        focus_lines(tree, own);
    }
    if let Some(place) = clicked.filter(|_| tree.focused().is_none())
        && let Some(row) = now(&place).filter(|row| *row != place.0)
    {
        state.given_back.set(Some(row));
        tree.anchor(row);
    }
    if let Some(entered) = entered.filter(|_| tree.focused().is_none()) {
        let now = entered.follow(tree, &new);
        state.pointer.enter(now);
    }
    // Its row may be built anew: a text typed or a color picked is shown so.
    state.before.set(before.as_ref().and_then(now));
    state.menu.follows(menu.as_ref().and_then(now));
    state.menu.refresh(tree, ROOT, shell.texts());
    let own = |command: &Invocation| {
        let opens = |bound: &Bound| matches!(bound, Bound::Swatch(run) if mark_command(run).as_ref() == Some(command));
        state.bound().any(|(_, bound)| opens(bound))
    };
    let picker = shell.own_picker(window, panel);
    if picker.is_some_and(|shown| !shown.own.as_ref().is_some_and(|by| own(&by.command))) {
        shell.cancel_own_picker(window, panel);
    }
    let picker = shell.own_picker(window, panel);
    let open = state.picker.widget().is_some();
    let of = (shell.texts(), shell.session().shortcuts().platform());
    (state.picker).refresh(tree, ROOT, of, picker, &Rc::default());
    if open && state.picker.widget().is_none() {
        let before = state.before.take();
        let own = (state.bound()).find(|(id, _)| Some(*id) == before);
        if let Some(own) = own.map(|(id, bound)| (id, bound.clone())) {
            let area = areas(tree, std::slice::from_ref(&own)).first().copied();
            tree.focus(area.unwrap_or(own.0));
        }
        let noted = state.before_noted.take();
        state.noted.set(tree.focused().filter(|_| noted));
    }
    // One just called up, last of all, as the frame's.
    if let Some(field) = first_given(given, &mut state.lines, goes_on)
        && !state.waits
        && hands(tree, state) == Hands::Off
        && let Some(own) = field.among(panel, &new)
        && focus_lines(tree, own)
    {
        tree.show_widget(own.0);
    }
    title
}

/// What a text half typed comes to as the window is brought to what it is to show, as the frame's;
/// whether that is of another tab or document than the window showed, and whether of another
/// page of the same.
fn typed_under(tree: &mut impl Tree, state: &mut State, shell: &mut Shell) -> (bool, bool) {
    state.ran = false;
    let session = shell.session();
    let view = session.view(state.window);
    let (document, page) = (
        view.and_then(|view| view.document()),
        view.map(|view| view.page()),
    );
    let before = state.document.replace(document);
    let turned = std::mem::replace(&mut state.page, page) != page;
    let another = state.pictured != state.window
        || before.is_some_and(|before| another_document(session, before, document));
    let runs = session.panel_runs(state.panel);
    if runs && another {
        drop_lines(tree, state.bound());
    } else if !runs || (state.language.as_ref()).is_some_and(|was| *was != session.language()) {
        state.ran = leave(tree, state, shell);
    }
    state.elsewhere = another;
    (another, turned && !another)
}

/// What is typed in the window runs in the one it was typed for, where that is still open; whether it
/// did.
fn leave(tree: &mut impl Tree, state: &State, shell: &mut Shell) -> bool {
    // A text the field does not take goes untold, as at the window's close.
    let run = closing(tree, state, shell.session()).ok().flatten();
    let run = run.filter(|_| shell.session().view(state.window).is_some());
    let ran = run.is_some();
    if let Some(run) = run {
        shell.input(state.window, Input::Run(run.run));
    }
    ran
}

/// The window follows its row to the tab of `now`: what is typed runs in the one before.
pub(crate) fn turned(tree: &mut impl Tree, state: &mut State, shell: &mut Shell, now: SessionId) {
    if state.window != now {
        leave(tree, state, shell);
        state.window = now;
    }
}

/// The panel in the middle shows `window`: the first it is brought to, or the tab its row turned to.
pub(crate) fn stands(tree: &mut impl Tree, state: &mut State, shell: &mut Shell, now: SessionId) {
    if state.shown.is_none() {
        (state.window, state.pictured) = (now, now);
    }
    turned(tree, state, shell, now);
}

/// The focus given to the field `own`, at the place of one that is gone, made anew.
fn refocus(tree: &mut impl Tree, state: &State, own: Option<WidgetId>) {
    let own = (state.bound()).find(|(id, _)| Some(*id) == own);
    let Some(own) = own.map(|(id, bound)| (id, bound.clone())) else {
        return;
    };
    if let Some(area) = areas(tree, std::slice::from_ref(&own)).first() {
        tree.focus_text(*area);
        state.field.set(Some(own.0));
    }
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
    Content::mark_all(shown.above.iter_mut().chain(&mut shown.beside));
    gray::dim(session, shown.above.iter_mut().chain(&mut shown.beside));
    let clicked = state.clicked.get();
    let pressed = content::pressed(tree);
    let held = |bound: &[(WidgetId, Bound)]| {
        (bound.iter())
            .any(|(id, bound)| Some(*id) == clicked || Some(*id) == pressed && bound.holds())
    };
    // In a frame the row may be another part's.
    let own_click = clicked.filter(|row| state.bound().any(|(id, _)| id == *row));
    state.waits = false;
    if let Some(last) = &state.shown {
        for (bound, shown, last) in [
            (&state.above, &mut shown.above, &last.above),
            (&state.beside, &mut shown.beside, &last.beside),
        ] {
            if shown == last {
                continue;
            }
            let held = held(bound);
            // A text half typed keeps its field too; whatever ends the typing
            // brings a round.
            if held
                || holds_typed(tree, bound, state.elsewhere)
                    && last.as_ref().map(blank) != shown.as_ref().map(blank)
            {
                shown.clone_from(last);
                state.waits |= held;
            }
        }
    }
    let parts = Parts {
        above: shown.above.is_some(),
        picture: shown.picture.is_some(),
        canvas: shown.canvas.is_some(),
        beside: shown.beside.is_some(),
        status: shown.status.is_some() && !state.framed,
    };
    let blank = blank_picture(state.panel);
    let picture = shown.picture.as_ref().unwrap_or(&blank);
    let name = content::text(texts, &picture.name);
    let bound = (shown.picture.as_ref()).map(|picture| Bound::Picture {
        panel: picture.panel.clone(),
        id: picture.id.clone(),
    });
    let another = bound.is_some() && bound != state.picture.1;
    // A turn to another tab: the sizes given by the pictures that stay in their places were for the
    // one before. From here each counts as given what the new one has for that place, if anything.
    let turned = std::mem::replace(&mut state.pictured, state.window) != state.window;
    let window = state.window;
    let has = |bound: &Bound| match bound {
        Bound::Picture { panel, id } => session.picture_size_at(window, panel, id, true),
        _ => None,
    };
    if turned {
        for (id, bound) in state.above.iter().chain(&state.beside) {
            if matches!(bound, Bound::Picture { .. }) {
                tree.edit_id(*id, |mut view| {
                    PictureView::turned_to(&mut view.downcast(), has(bound));
                });
            }
        }
    }
    // In one edit, so another picture is told the size of its place among the parts there are now.
    tree.edit(ROOT, |mut root| {
        PanelRoot::set_parts(&mut root, parts);
        let mut view = root.ctx.get_mut(&mut root.widget.picture);
        if another {
            PictureView::renew(&mut view);
        }
        if turned {
            PictureView::turned_to(&mut view, bound.as_ref().and_then(has));
        }
        PictureView::set(&mut view, picture, name);
    });
    state.picture.1 = bound;
    set_canvas(tree, state, texts, shown.canvas.as_ref(), turned);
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
    let title = title(texts, &shown);
    let _titled = content::titled(&title);
    let control = (last.filter(|_| !state.waits)).and_then(|last| {
        let beside = last.beside.as_ref().unwrap_or(&none);
        let panels = [state.over(), state.column(beside)];
        hold::control(tree, &panels, state.second.control()?)
    });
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
    let before = (old.filter(|old| *old != beside && state.pointer.over().is_some()))
        .map(|old| hold::before(tree, &state.pointer, &[state.column(old)]));
    if !in_place(tree, &state.beside, texts, old, beside) {
        let (mut bound, mut ends) = (Vec::new(), Vec::new());
        let mut build = |item| {
            let widget = content::listed(item, content::build(texts, item, false, &mut bound));
            ends.push(bound.len());
            widget
        };
        let items = items_of(beside).iter().map(&mut build).collect();
        tree.edit(ITEMS, |mut list| Listing::set_all(&mut list, items));
        (state.beside, state.ends) = (bound, ends);
    }
    if last.is_none_or(|last| last.title != shown.title) {
        tree.edit(ITEMS, |mut list| Listing::set_name(&mut list, &title));
    }
    if last.is_none_or(|last| last.status != shown.status) {
        let status = shown.status.as_ref();
        let text = status.map_or_else(String::new, |status| content::text(texts, status));
        tree.edit(LINE, |mut line| Label::set_text(&mut line, text));
    }
    if let Some(before) = before {
        hold::after(tree, &state.pointer, before, &[state.column(beside)]);
    }
    if let Some(control) = control {
        let panels = [state.over(), state.column(beside)];
        let now = control.under(tree, &state.pointer, &panels);
        state.second.stands(now);
    }
    if own_click.is_some_and(|row| state.bound().all(|(id, _)| id != row)) {
        state.clicked.set(None);
    }
    state.shown = Some(shown);
    // The places are the new tab's by now: each picture tells its size where the tab lacks it.
    if turned {
        let bound = state.bound();
        for (id, _) in bound.filter(|(_, bound)| matches!(bound, Bound::Picture { .. })) {
            tree.edit_id(id, |mut view| PictureView::tell(&mut view.downcast()));
        }
    }
    // A row built anew took its field with it, which tells nothing then.
    let field = state.field.get();
    let there = |field: &WidgetId| state.bound().any(|(id, _)| id == *field);
    state.field.set(field.filter(there));
}

/// The canvas of the window brought to `shown`: the same part keeps its widget, put away while none
/// shows; another part, or another tab without one (`turned`), ends it.
fn set_canvas(
    tree: &mut impl Tree,
    state: &mut State,
    texts: &Texts,
    shown: Option<&PanelCanvas>,
    turned: bool,
) {
    let now = shown.map(|shown| {
        (
            Bound::from(ViewBound::Canvas(shown.key)),
            content::text(texts, &shown.name),
        )
    });
    let same = match (&state.canvas, &now) {
        (Some((_, was)), Some((now, _))) => was == now,
        (Some(_), None) => !turned,
        (None, now) => now.is_none(),
    };
    if !same {
        let canvas = (shown.zip(now.as_ref())).map(|(shown, (_, name))| {
            NewWidget::new(CanvasView::new(shown, name.clone())).erased()
        });
        let id = canvas.as_ref().map(NewWidget::id);
        tree.edit(ROOT, |mut root| PanelRoot::set_canvas(&mut root, canvas));
        state.canvas = id.zip(now.map(|(bound, _)| bound));
    } else if let (Some((id, _)), Some((_, name)), Some(shown)) = (&state.canvas, now, shown) {
        tree.edit_id(*id, |mut canvas| {
            CanvasView::set(&mut canvas.downcast(), shown.ratio, name);
        });
    }
}

/// The canvas of the window, if it has one.
pub(crate) fn canvases(state: &State) -> Option<WidgetId> {
    state.canvas.as_ref().map(|(id, _)| *id)
}

/// When the window is to be refreshed with no event, as [`crate::frame::wake`]: a press let go off its
/// control runs nothing that would refresh it. At once where the color picker's first field is yet to
/// take the focus: nothing else brings a round before the first key, which would go nowhere.
pub(crate) fn wake(state: &State, now: Instant) -> Option<Instant> {
    let focus = (state.picker.waits() || state.ran).then_some(now);
    focus.or_else(|| state.waits.then(|| now + EVERY))
}

/// Whether a text is half typed in a field of one line in whose place the window would put another widget as
/// it shows `content`.
fn line_goes(tree: &impl Tree, state: &State, content: &WindowContent) -> bool {
    state.shown.as_ref().is_some_and(|last| {
        [
            (&state.above, &last.above, &content.above),
            (&state.beside, &last.beside, &content.beside),
        ]
        .into_iter()
        .any(|(bound, last, now)| {
            last.as_ref().map(blank) != now.as_ref().map(blank) && line_typed(tree, bound)
        })
    })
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

/// The items of the column.
fn items_of(beside: &Content) -> &[Content] {
    match beside {
        Content::List(items) => items,
        other => std::slice::from_ref(other),
    }
}

impl State {
    /// The part above the picture, for a second press to know its control.
    fn over(&self) -> hold::Panel<'_, '_> {
        hold::Panel {
            id: ABOVE,
            end: None,
            folded: false,
            head: &[],
            shown: &[],
            items: vec![&self.above],
            list: None,
            body: None,
            whole: None,
        }
    }

    /// The column that shows `beside`, for what is under the pointer in it to stay.
    fn column<'a>(&self, beside: &'a Content) -> hold::Panel<'_, 'a> {
        let begins = [0].into_iter().chain(self.ends.iter().copied());
        let items = begins.zip(&self.ends);
        hold::Panel {
            id: self.panel,
            end: None,
            folded: false,
            head: &[],
            shown: items_of(beside),
            items: (items.map(|(from, to)| self.beside.get(from..*to)))
                .map(Option::unwrap_or_default)
                .collect(),
            list: Some(self.list),
            body: None,
            whole: None,
        }
    }

    /// The window's widgets that act, each with its binding.
    pub(crate) fn bound(&self) -> impl Iterator<Item = (WidgetId, &Bound)> {
        let picture = (self.picture.1.iter()).map(|bound| (self.picture.0, bound));
        let rows = self.above.iter().chain(&self.beside);
        let canvas = self.canvas.iter();
        let others = canvas.chain(rows).map(|(widget, bound)| (*widget, bound));
        picture.chain(others)
    }

    /// What it shows; none before the first [`round`].
    pub(crate) fn shown(&self) -> Option<&WindowContent> {
        self.shown.as_ref()
    }

    /// Whether a field typed into has the focus.
    pub(crate) fn in_use(&self) -> bool {
        self.field.get().is_some()
    }

    /// Whether the menu of a row is open, or asked for.
    pub(crate) fn menu_open(&self) -> bool {
        self.menu.row().is_some()
    }

    /// The focus left the field `widget`.
    fn left(&self, widget: WidgetId) {
        self.field
            .set(self.field.get().filter(|field| *field != widget));
        self.before.set(Some(widget));
    }
}

/// The field whose list a key opens before the window's widgets see it, as
/// [`crate::settings_window::takes_key`].
pub(crate) fn takes_key(state: &State, chord: Chord) -> Option<WidgetId> {
    let entry = |field: &WidgetId| {
        let mut bound = state.bound();
        bound.any(|(id, bound)| id == *field && matches!(bound, Bound::Entry { .. }))
    };
    let field = state.field.get().filter(|_| crate::keys::opens_list(chord));
    field.filter(entry)
}

/// A key the window's field in use gives away before the window's widgets see it, as
/// [`crate::settings_window::gives_key`].
pub(crate) fn gives_key(
    state: &State,
    event: &KeyboardEvent,
    bound: impl Fn(Chord) -> bool,
) -> Option<(Chord, KeyEvent)> {
    if let Some(turns) = crate::frame::turns_tab(event, &bound) {
        return Some(turns);
    }
    state.field.get()?;
    (crate::keys::of(event).filter(|(chord, _)| takes_key(state, *chord).is_some()))
        .or_else(|| stepped(of_field(state.bound(), state.field.get()), event))
        .or_else(|| field_chord(event, bound, ifpdf_ui::press::Platform::current()))
}

/// What a step of the number of the field in use runs, by [`step_in`].
pub(crate) fn step(
    tree: &mut impl Tree,
    state: &State,
    chord: Chord,
) -> Option<Option<Invocation>> {
    let run = step_in(tree, state.bound(), state.field.get(), chord)?;
    if run.is_some() {
        state.stepped.set(true);
    }
    Some(run)
}

/// What the window runs as it closes, as [`crate::settings_window::closing`]; nothing where it closes
/// because the panel's extension was switched off or stopped: the refusal would be of something
/// nobody did.
pub(crate) fn closing(tree: &mut impl Tree, state: &State, session: &Session) -> Read<Ran> {
    let run = closing_run(tree, state.bound())?;
    Ok(run.filter(|_| session.panel_runs(state.panel)))
}

/// What is half typed in the window, before a command of the person's ([`crate::half_typed`]); nothing where
/// the panel's extension is switched off or stopped, as in [`closing`].
pub(crate) fn half_typed(tree: &mut impl Tree, state: &State, session: &Session) -> Option<Input> {
    let read = crate::fields::half_typed(tree, state.bound());
    asked_by(read).filter(|_| session.panel_runs(state.panel))
}

/// Whether what `widget` of the window gives as `input` is a control's command, which what is half typed
/// comes before: of a canvas it is not. `text`: a field's own ([`fields::gives_text`]).
pub(crate) fn commands(state: &State, widget: WidgetId, text: bool, input: &Input) -> bool {
    let canvas = state
        .bound()
        .any(|(id, bound)| id == widget && ViewBound::is_canvas(bound));
    !text && !canvas && !matches!(input, Input::Hover(_))
}

/// Whether a field of the window is typed into.
#[cfg(target_os = "macos")]
pub(crate) fn typing(tree: &impl Tree, state: &State) -> bool {
    state.bound().any(|(id, _)| typed_into(tree, id))
}

/// What the hands do in the window, by the rule of [`crate::frame::hands`].
pub(crate) fn hands(tree: &impl Tree, state: &State) -> Hands {
    if content::pressed(tree).is_some() {
        Hands::Pressing
    } else if busy(tree, state) {
        Hands::Busy
    } else {
        Hands::Off
    }
}

/// Whether a text is half typed in the window, or a menu or the color picker is open there.
pub(crate) fn busy(tree: &impl Tree, state: &State) -> bool {
    let mut fields = state.bound().filter(|(_, bound)| takes_hands(bound));
    let lent = crate::keys::lent(tree).is_some();
    (lent || state.menu_open() || state.picker.widget().is_some())
        || fields.any(|(id, _)| typed_into(tree, id))
}

/// The row of a tree an arrow leads to given the focus, and what took the focus scrolled into view, as
/// [`crate::frame::into_view`].
pub(crate) fn into_view(tree: &mut impl Focus, state: &State) {
    if let Some(row) = state.going.take() {
        tree.focus(row);
    }
    if let Some(widget) = state.focused.take() {
        tree.show_widget(widget);
    }
}

/// What a widget's action asks of the shell, in the session window: a picture's acts, and the kinds
/// of content of a panel as [`crate::frame::input_of`] has them in a section, but for a row's hover; a
/// swatch opens the color picker in this window, under itself, and what the picker does.
pub(crate) fn act(state: &State, widget: WidgetId, action: ErasedAction) -> Option<Input> {
    let input = asked_of(state, widget, action);
    let runs = input.as_ref().is_some_and(Input::runs);
    if runs {
        state.acted.set(Some(widget));
    }
    if runs || matches!(input, Some(Input::Again { .. })) {
        state.second.acted(widget);
    }
    input
}

fn asked_of(state: &State, widget: WidgetId, action: ErasedAction) -> Option<Input> {
    if let Some(PressedAgain(run)) = action.downcast_ref() {
        return Some(Input::Again {
            run: run.clone(),
            fold: None,
            even: false,
        });
    }
    if state.picker.widget() == Some(widget) {
        return Some(Input::Picker(*action.downcast::<PickerInput>().ok()?));
    }
    if let Some(Closed(run)) = action.downcast_ref() {
        // The row has the focus again, and is told as one an arrow leads to.
        state.going.set(state.menu.closed());
        return run.as_ref().and_then(run_of).cloned().map(Input::Run);
    }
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
        bound if ViewBound::is_canvas(&bound) => {
            let CanvasRun(run) = *action.downcast().ok()?;
            Some(Input::Run(run))
        }
        Bound::Run(run) | Bound::Main(run) | Bound::Twice { run, .. } => Some(Input::Run(run)),
        Bound::Slide(run, key, max) => {
            let Slid(at) = *action.downcast().ok()?;
            content::with_number(run, key, at * max).map(Input::Run)
        }
        Bound::Rail(run, key, range) => {
            let Slid(at) = *action.downcast().ok()?;
            content::railed(run, key, range, at).map(Input::Run)
        }
        Bound::Graph(marks) => {
            let act = action.downcast::<GraphAct>().ok()?;
            let (run, key) = marks.into_iter().nth(act.mark)?;
            content::with_number(run, key, act.percent).map(Input::Run)
        }
        Bound::Amount { .. } | Bound::Number { .. } | Bound::Count { .. } | Bound::Field { .. } => {
            match *action.downcast::<AmountAct>().ok()? {
                AmountAct::Entered(text) => {
                    state.pointer.enter(Some(widget));
                    asked_by(typed_run(bound, &text, false))
                }
                AmountAct::Left(text) => {
                    state.left(widget);
                    asked_by(typed_run(bound, &text?, true))
                }
                AmountAct::Focused => {
                    state.field.set(Some(widget));
                    None
                }
            }
        }
        Bound::Entry { .. } => match *action.downcast::<ComboAct>().ok()? {
            ComboAct::Entered(text) => {
                state.pointer.enter(Some(widget));
                asked_by(typed_run(bound, &text, false))
            }
            ComboAct::Left(text) => {
                state.left(widget);
                asked_by(typed_run(bound, &text?, true))
            }
            ComboAct::List(run) => run_of(&run).cloned().map(Input::Run),
            ComboAct::Focused => {
                state.field.set(Some(widget));
                None
            }
            ComboAct::Escape | ComboAct::Pressed => None,
        },
        Bound::Pick => match *action.downcast::<ComboAct>().ok()? {
            ComboAct::List(run) => run_of(&run).cloned().map(Input::Run),
            ComboAct::Focused => {
                if state.given_back.take() != Some(widget) {
                    state.focused.set(Some(widget));
                }
                None
            }
            _ => None,
        },
        Bound::Split(face) => match *action.downcast::<ComboAct>().ok()? {
            ComboAct::List(run) => run_of(&run).cloned().map(Input::Run),
            ComboAct::Pressed => Some(Input::Run(face)),
            _ => None,
        },
        Bound::Row {
            run,
            context,
            tree,
            eye,
            fold,
            ..
        } => {
            let click = match *action.downcast::<RowAct>().ok()? {
                RowAct::Click(click) => click,
                RowAct::Focused => {
                    if state.given_back.take() != Some(widget) {
                        state.focused.set(Some(widget));
                    }
                    return None;
                }
                RowAct::Hover(_) | RowAct::Left => return None,
                RowAct::Menu(of, selected) => {
                    state.menu.ask(RowAsked {
                        row: widget,
                        of,
                        context: context?,
                        selected,
                    });
                    return None;
                }
                RowAct::Step(step) => {
                    let bound: Vec<_> = state.bound().collect();
                    return match content::step_among(&bound, widget, step)? {
                        Ok(row) => {
                            state.going.set(Some(row));
                            None
                        }
                        Err(fold) => Some(Input::Run(fold)),
                    };
                }
            };
            state.clicked.set(None);
            let secondary = click.secondary || (click.control && cfg!(target_os = "macos"));
            // One with no context answers a right click as a left one.
            let context = context.filter(|_| secondary);
            (state.second).clicked(run.as_ref().filter(|_| context.is_none()));
            match context {
                Some(context) => Some(Input::Run(context)),
                None => content::clicked(click, run, tree, (eye, fold)).map(Input::from),
            }
        }
        Bound::Swatch(run) if run.id == MARK_PICKER => {
            let pressed = action.downcast::<SwatchPressed>().ok()?;
            // Where that is no widget that acts, it is the text area of the field left by the press.
            let own = (pressed.focused).filter(|own| state.bound().any(|(id, _)| id == *own));
            let left = state.before.get().filter(|_| pressed.focused.is_some());
            state.before.set(own.or(left));
            let noted = own.is_some() && state.noted.get() == own;
            state.before_noted.set(noted);
            Some(Input::Picker(PickerInput::OpenMark {
                command: mark_command(&run)?,
                top: pressed.top,
                corner: Some([pressed.corner.x, pressed.corner.y]),
                panel: Some(state.panel),
            }))
        }
        Bound::Swatch(run) => Some(Input::Run(run)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_view_commands::{
        Button, Content, Invocation, Key, MARK_PICKER, WindowId as SessionId,
    };
    use masonry::core::keyboard::{Code, Key as Logical, NamedKey};
    use masonry::core::{KeyboardEvent, Modifiers, PointerButton, Widget, WidgetId, WindowEvent};
    use masonry::dpi::PhysicalSize;
    use masonry::kurbo::{Rect, Size};
    use masonry_testing::TestHarness;
    use serde_json::json;

    use super::{Hands, MIN_SIZE, areas, gives_key, hands, takes_key};
    use crate::content::Bound;
    use crate::menu::Platform;
    use crate::open_picker::OpenPicker;
    use crate::picker::PickerInput;
    use crate::shell::Input;
    use crate::testing::acme::{self, alt_down, listed, state};
    use crate::testing::{Bench, bench_at, press_at};
    use crate::widgets::picker::Picker;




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
    fn a_row_in_a_panels_own_window() {
        use crate::testing::acme::{Beside, LIST, Says, registrar_with};
        use ifpdf_view_extension as wire;

        let rows = |ons: &[bool]| {
            let row = |on: &bool| wire::Content::Row {
                items: vec![wire::Content::Label(wire::Text::Plain(on.to_string()))],
                selected: false,
                dimmed: false,
                tooltip: None,
                run: Some(wire::Invocation {
                    id: LIST.to_string(),
                    settings: listed(*on).settings,
                }),
                context: None,
                tree: None,
                hover: None,
            };
            Some(ons.iter().map(row).collect::<Vec<_>>())
        };
        let beside = Beside::default();
        *beside.lock().expect("whole") = rows(&[true, false]);
        let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        let row = |bench: &mut Bench, on: bool| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (_, shown) = own.parts();
            let of = |bound: &Bound| matches!(bound, Bound::Row { run: Some(run), .. } if *run == listed(on));
            let row = shown.beside.iter().find(|(_, bound)| of(bound));
            row.expect("a row").0
        };
        let [stop, pressed] = [true, false].map(|on| row(&mut bench, on));
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let (harness, _) = own.parts();
        // One stop of the list, its first row; an arrow goes on.
        for _ in 0..9 {
            if harness.focused_widget_id() != Some(stop) {
                harness.press_tab_key(false);
            }
        }
        own.key(Key::Down);
        assert_eq!(own.parts().0.focused_widget_id(), Some(pressed));
        *beside.lock().expect("whole") = rows(&[true, true, false]);
        own.key(Key::Enter);
        assert_eq!(bench.ran(), [listed(false)]);
        let anew = row(&mut bench, false);
        assert_ne!(anew, pressed, "the list is made anew");
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        assert_eq!(own.parts().0.focused_widget_id(), Some(anew));

        for leads in [true, false] {
            *beside.lock().expect("whole") = rows(&[false, true]);
            bench.settle();
            let first = row(&mut bench, false);
            *beside.lock().expect("whole") = rows(&[true, false]);
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, _) = own.parts();
            let at = harness
                .get_widget_with_id(first)
                .ctx()
                .bounding_box()
                .center();
            harness.mouse_move(at);
            press_at(harness, at, Button::Primary, false, 1);
            bench.settle();
            assert_eq!(bench.ran(), [listed(false)]);
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, shown) = own.parts();
            // Only a built-in extension's command shows a place: said here for one.
            shown.second.brought(leads.then(|| listed(false)).as_ref());
            press_at(harness, at, Button::Primary, false, 2);
            let again = std::iter::from_fn(|| harness.pop_action_erased())
                .filter_map(|(action, widget)| super::act(shown, widget, action));
            let again = Vec::from_iter(again);
            // Else the other row, now in its place, is not pressed.
            let own = match again.as_slice() {
                [Input::Again { run, .. }] => leads && *run == listed(false),
                other => !leads && other.is_empty(),
            };
            assert!(own, "{leads}: {again:?}");
        }
    }



    #[test]
    fn a_button_stays_under_the_pointer_in_a_panels_own_window() {
        use crate::testing::acme::{Beside, LIST, Says, registrar_with};
        use ifpdf_view_extension as wire;

        let under = |lines: usize| {
            let line = |line| wire::Content::Label(wire::Text::Plain(format!("Line {line}")));
            let mut own = Vec::from_iter((0..lines).map(line));
            own.push(wire::Content::Button {
                label: wire::Text::Plain("Next".to_string()),
                run: wire::Invocation {
                    id: LIST.to_string(),
                    settings: listed(true).settings,
                },
                enabled: true,
                tip: None,
            });
            Some(own)
        };
        let beside = Beside::default();
        *beside.lock().expect("whole") = under(4);
        let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        let next = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, shown) = own.parts();
            let of = |(_, bound): &&(WidgetId, Bound)| matches!(bound, Bound::Run(_));
            let (widget, _) = shown.beside.iter().find(of).expect("the button");
            crate::testing::rect_in(harness, *widget)
        };
        let was = next(&mut bench);
        for lines in [3, 1] {
            *beside.lock().expect("whole") = under(lines);
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            press_at(own.parts().0, was.center(), Button::Primary, false, 1);
            bench.settle();
            assert_eq!(bench.ran(), [listed(true)]);
            assert_eq!(next(&mut bench), was, "{lines} lines");
        }
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let leave = masonry::core::PointerEvent::Leave(masonry_testing::PRIMARY_MOUSE);
        own.parts().0.process_pointer_event(leave);
        assert!(next(&mut bench).y0 < was.y0, "right under its line");
    }



    #[test]
    fn rows_close_up_in_a_panels_own_window() {
        use crate::testing::acme::{Beside, LIST, Says, registrar_with};
        use ifpdf_view_extension as wire;

        // Three rows, and under the open one lines and a button.
        let rows = |open: usize| {
            let text = |text: &str| wire::Text::Plain(text.to_string());
            let run = |on| wire::Invocation {
                id: LIST.to_string(),
                settings: listed(on).settings,
            };
            let mut own = Vec::new();
            for (at, on) in [false, false, true].into_iter().enumerate() {
                own.push(wire::Content::Row {
                    items: vec![wire::Content::Label(text(&format!("Row {at}")))],
                    selected: at == open,
                    dimmed: false,
                    tooltip: None,
                    run: Some(run(on)),
                    context: None,
                    tree: None,
                    hover: None,
                });
                if at == open {
                    own.extend((0..3).map(|_| wire::Content::Label(text("Line"))));
                    own.push(wire::Content::Button {
                        label: text("Zoom"),
                        run: run(false),
                        enabled: true,
                        tip: None,
                    });
                }
            }
            Some(own)
        };
        let beside = Beside::default();
        *beside.lock().expect("whole") = rows(0);
        let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        let found = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, shown) = own.parts();
            let row = |(id, bound): &(WidgetId, Bound)| {
                let row = matches!(bound, Bound::Row { under: false, .. });
                row.then(|| crate::testing::rect_in(harness, *id))
            };
            Vec::from_iter(shown.beside.iter().filter_map(row))
        };
        let was = found(&mut bench);
        *beside.lock().expect("whole") = rows(2);
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        press_at(own.parts().0, was[2].center(), Button::Primary, false, 1);
        bench.settle();
        assert_eq!(bench.ran(), [listed(true)]);
        let under = found(&mut bench);
        assert!(under[2].y0 < was[2].y0, "the lines went");
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let leave = masonry::core::PointerEvent::Leave(masonry_testing::PRIMARY_MOUSE);
        own.parts().0.process_pointer_event(leave);
        assert_eq!(found(&mut bench), under);
    }

    /// a control above the picture that goes at its press leaves the second press of a double
    /// click to nothing, be it another control above that comes under the pointer or a row of the
    /// column; a click later acts there.
    #[test]
    fn a_second_press_above_a_picture_hits_no_neighbor() {
        use crate::testing::acme::{Above, Beside, LIST, Says, registrar_of};
        use ifpdf_view_extension as wire;

        let plain = |text: &str| wire::Text::Plain(text.to_string());
        let run = |on| wire::Invocation {
            id: LIST.to_string(),
            settings: listed(on).settings,
        };
        let button = |on: bool| wire::Content::Button {
            label: plain("Close"),
            run: run(on),
            enabled: true,
            tip: None,
        };
        let row = wire::Content::Row {
            items: vec![wire::Content::Label(plain("Row"))],
            selected: false,
            dimmed: false,
            tooltip: None,
            run: Some(run(false)),
            context: None,
            tree: None,
            hover: None,
        };
        let bar = |needed| wire::Content::Bar {
            needed,
            last: None,
            under: Vec::new(),
        };
        // The second of a line stands at the right edge, over the column.
        let title = Box::new(wire::Content::Label(plain("Title")));
        let over = wire::Content::Line(title, Box::new(button(true)));
        for (name, before, after) in [
            (
                "a control above",
                bar(vec![button(true), button(false)]),
                Some(bar(vec![button(false)])),
            ),
            ("a row of the column", over, None),
        ] {
            let above: Above = Arc::new(std::sync::Mutex::new(Some(before)));
            let beside = Beside::default();
            *beside.lock().expect("whole") = Some(vec![row.clone()]);
            let (registrar, _) = registrar_of(Says::default(), Arc::clone(&above), beside);
            let render = Arc::new(crate::view::tests::Stub);
            let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
            bench.run(acme::WINDOW, json!({}));
            bench.ran();
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, shown) = own.parts();
            let goes = |(_, bound): &&(WidgetId, Bound)| matches!(bound, Bound::Run(run) if *run == listed(true));
            let (goes, _) = shown.above.iter().find(goes).expect("the control");
            let at = crate::testing::rect_in(harness, *goes).center();
            *above.lock().expect("whole") = after;
            for (count, runs) in [
                (1, vec![listed(true)]),
                (2, vec![]),
                (1, vec![listed(false)]),
            ] {
                let mut own = bench.panel_window(acme::PANEL).expect("it is open");
                press_at(own.parts().0, at, Button::Primary, false, count);
                bench.settle();
                assert_eq!(bench.ran(), runs, "{name}, press {count}");
            }
        }
    }



    #[test]
    fn a_button_in_a_panels_own_window_is_no_row() {
        use crate::testing::acme::{Beside, LIST, Says, registrar_with};
        use ifpdf_view_extension as wire;

        let run = || wire::Invocation {
            id: LIST.to_string(),
            settings: listed(true).settings,
        };
        let row = wire::Content::Row {
            items: vec![wire::Content::Label(wire::Text::Plain("Row".to_string()))],
            selected: false,
            dimmed: false,
            tooltip: None,
            run: Some(run()),
            context: None,
            tree: None,
            hover: None,
        };
        let next = wire::Content::Button {
            label: wire::Text::Plain("Next".to_string()),
            run: run(),
            enabled: true,
            tip: None,
        };
        let beside = Beside::default();
        *beside.lock().expect("whole") = Some(vec![row, next]);
        let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        for (button, count) in [(false, 1), (true, 1), (true, 2)] {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, shown) = own.parts();
            let of = |bound: &Bound| match bound {
                Bound::Row { .. } => !button,
                Bound::Run(_) => button,
                _ => false,
            };
            let widget = shown.beside.iter().find(|(_, bound)| of(bound));
            let (widget, _) = widget.expect("the control");
            let at = crate::testing::rect_in(harness, *widget).center();
            harness.mouse_move(at);
            press_at(harness, at, Button::Primary, false, count);
            let asked = std::iter::from_fn(|| harness.pop_action_erased())
                .filter_map(|(action, widget)| super::act(shown, widget, action));
            let asked = Vec::from_iter(asked);
            assert!(
                matches!(asked.as_slice(), [Input::Run(run)] if *run == listed(true)),
                "button {button}, press {count}: {asked:?}"
            );
            // Only a built-in extension's command shows a place: said here for one.
            shown.second.brought(Some(&listed(true)));
        }
    }




    #[test]
    fn a_control_made_anew_keeps_the_keys() {
        use crate::testing::acme::{Beside, LIST, PAINT, Says, registrar_with};
        use ifpdf_view_extension as wire;

        let plain = |text: &str| wire::Text::Plain(text.to_string());
        let runs = |on: bool| wire::Invocation {
            id: LIST.to_string(),
            settings: listed(on).settings,
        };
        let content = |on: bool, enabled: bool| {
            let button = |name: &str, n: usize, enabled: bool| wire::Content::Button {
                label: plain(name),
                run: wire::Invocation {
                    id: PAINT.to_string(),
                    settings: json!({ "n": n, "r": 0, "g": 0, "b": 0 }),
                },
                enabled,
                tip: None,
            };
            let options = vec![(plain("Off"), runs(false)), (plain("On"), runs(true))];
            let choice = wire::Content::Choice {
                label: plain("Choice"),
                options,
                chosen: Some(usize::from(on)),
            };
            let own = button("Own", usize::from(on), enabled);
            Some(vec![choice, own, button("Last", 7, true)])
        };
        let beside = Beside::default();
        *beside.lock().expect("whole") = content(false, true);
        let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        // The choice, its segments and the buttons, and which of them has the focus.
        let at = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, shown) = own.parts();
            let acts =
                |(_, bound): &&(WidgetId, Bound)| matches!(bound, Bound::Choice | Bound::Run(_));
            let ids: Vec<WidgetId> = (shown.beside.iter().filter(acts))
                .map(|(id, _)| *id)
                .collect();
            let focused = harness.focused_widget_id();
            let at = ids.iter().position(|id| Some(*id) == focused);
            (ids, at)
        };
        let key = |bench: &mut Bench, key: Key| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            own.key(key);
        };
        for (place, on, press) in [(3, true, Key::Space), (0, false, Key::Right)] {
            for _ in 0..9 {
                if at(&mut bench).1 != Some(place) {
                    key(&mut bench, Key::Tab);
                }
            }
            let (old, focused) = at(&mut bench);
            assert_eq!(focused, Some(place));
            *beside.lock().expect("whole") = content(on, true);
            bench.ran();
            key(&mut bench, press);
            let ran = bench.ran();
            assert_eq!(ran.len(), 1, "{place}: {ran:?}");
            let (new, focused) = at(&mut bench);
            assert_ne!(new, old, "{place}: made anew");
            assert_eq!(focused, Some(place), "{place}");
        }
        for _ in 0..9 {
            if at(&mut bench).1 != Some(3) {
                key(&mut bench, Key::Tab);
            }
        }
        *beside.lock().expect("whole") = content(true, false);
        key(&mut bench, Key::Space);
        assert_eq!(at(&mut bench).1, None, "gray");
        key(&mut bench, Key::Tab);
        assert_eq!(at(&mut bench).1, Some(4), "the one after it");
    }


    #[test]
    fn what_tab_reaches_is_in_view() {
        use crate::testing::acme::{Beside, PAINT, Says, registrar_with};
        use ifpdf_view_extension as wire;

        let plain = |text: &str| wire::Text::Plain(text.to_string());
        let mut content: Vec<_> = (0..60)
            .map(|_| wire::Content::Label(plain("Line")))
            .collect();
        content.push(wire::Content::Toggle {
            label: plain("Last"),
            on: false,
            run: wire::Invocation {
                id: PAINT.to_string(),
                settings: json!({ "n": 1, "r": 0, "g": 0, "b": 0 }),
            },
            enabled: true,
        });
        let beside = Beside::default();
        *beside.lock().expect("whole") = Some(content);
        let (registrar, _) = registrar_with(Says::default(), beside);
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let seen = |own: &mut crate::testing::PanelBench<'_>| {
            let (harness, state) = own.parts();
            let runs = |(_, bound): &&(WidgetId, Bound)| matches!(bound, Bound::Run(_));
            let (check, _) = state.beside.iter().find(runs).expect("the checkbox");
            let place = crate::testing::rect_in(harness, *check);
            let within = place.y0 >= 0.0 && place.y1 <= super::SIZE.1;
            (harness.focused_widget_id() == Some(*check), within)
        };
        assert_eq!(seen(&mut own), (false, false), "under the fold");
        for _ in 0..9 {
            if !seen(&mut own).0 {
                own.key(Key::Tab);
            }
        }
        assert_eq!(seen(&mut own), (true, true));
    }



    #[test]
    fn the_keys_of_a_tree_in_a_panels_own_window() {
        use crate::testing::acme::{Beside, LIST, PAINT, Says, registrar_with};
        use ifpdf_view_extension as wire;

        let run = |id: &str, settings| wire::Invocation {
            id: id.to_string(),
            settings,
        };
        let plain = |text: &str| wire::Text::Plain(text.to_string());
        let paint = |n: usize| json!({ "n": n, "r": 0, "g": 0, "b": 0 });
        // `First` and `Second`, two leaves under the open second.
        let tree = |second_open: bool| {
            let row = |name: &str, open: Option<bool>| {
                let fold = wire::Content::Fold {
                    depth: u32::from(open.is_none()),
                    folded: open.map(|open| !open),
                    run: open.map(|open| run(LIST, listed(!open).settings)),
                    label: plain(name),
                };
                wire::Content::Row {
                    items: vec![fold, wire::Content::Label(plain(name))],
                    selected: false,
                    dimmed: false,
                    tooltip: None,
                    run: None,
                    context: Some(run(PAINT, paint(name.len()))),
                    tree: Some(wire::TreeItem {
                        level: 1 + u32::from(open.is_none()),
                        expanded: open,
                        parent: None,
                    }),
                    hover: None,
                }
            };
            let mut rows = vec![row("First", Some(true)), row("Second", Some(second_open))];
            rows.extend(second_open.then(|| row("Leaf", None)));
            rows.extend(second_open.then(|| row("Another", None)));
            Some(rows)
        };
        let beside = Beside::default();
        *beside.lock().expect("whole") = tree(true);
        let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        // The rows of the tree and the one with the focus, by its place.
        let at = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, shown) = own.parts();
            let rows = shown
                .beside
                .iter()
                .filter(|(_, bound)| matches!(bound, Bound::Row { .. }));
            let rows: Vec<WidgetId> = rows.map(|(id, _)| *id).collect();
            let focused = harness.focused_widget_id();
            (rows.len(), rows.iter().position(|id| Some(*id) == focused))
        };
        let key = |bench: &mut Bench, key: Key| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            own.key(key);
        };
        for _ in 0..9 {
            if at(&mut bench).1.is_none() {
                key(&mut bench, Key::Tab);
            }
        }
        assert_eq!(at(&mut bench), (4, Some(0)));
        key(&mut bench, Key::Down);
        assert_eq!(at(&mut bench), (4, Some(1)));
        assert_eq!(bench.ran(), []);
        // the menu key at the row, whose menu opens by it in this window; Escape and a
        // choice give the focus back to it.
        for picks in [false, true] {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            own.key_event(KeyboardEvent {
                key: Logical::Named(NamedKey::ContextMenu),
                ..Default::default()
            });
            let (harness, shown) = own.parts();
            let row = shown.menu.row().expect("a row's menu");
            let row = crate::testing::rect_in(harness, row);
            let menu = harness.focused_widget_id().expect("it has the keys");
            let menu = harness.get_widget_with_id(menu);
            let menu = menu
                .downcast::<crate::widgets::tool_menu::ToolMenu>()
                .expect("a menu")
                .inner()
                .seen();
            assert!((menu[0].0.y0 - row.y1).abs() <= 1.0, "{menu:?} by {row:?}");
            if picks {
                key(&mut bench, Key::Down);
                key(&mut bench, Key::Enter);
                let paint = Invocation {
                    id: PAINT.to_string(),
                    settings: paint("Second".len()),
                };
                assert_eq!(bench.ran(), [paint]);
            } else {
                key(&mut bench, Key::Escape);
                assert_eq!(bench.ran(), []);
            }
            assert_eq!(at(&mut bench), (4, Some(1)), "the focus on the row again");
        }
        *beside.lock().expect("whole") = tree(false);
        key(&mut bench, Key::Left);
        assert_eq!(bench.ran(), [listed(false)]);
        assert_eq!(at(&mut bench), (2, Some(1)));
        // the same with the branch opened anew, two rows then under it.
        *beside.lock().expect("whole") = tree(true);
        key(&mut bench, Key::Right);
        assert_eq!(bench.ran(), [listed(true)]);
        assert_eq!(at(&mut bench), (4, Some(1)));
        *beside.lock().expect("whole") = tree(false);
        key(&mut bench, Key::Left);
        assert_eq!(at(&mut bench), (2, Some(1)));
    }

    /// a number half typed in a panel's own window holds back a new version of its
    /// document's file, though the document's window loses the focus only after it; the version comes
    /// as the field is left, and as the window is closed.
    #[test]
    fn hands_in_a_panels_own_window_hold_back_a_new_version() {
        use std::time::{Duration, Instant};

        use crate::view::Tree;
        use crate::view::tests::{File, three_pages};
        use ifpdf_view_commands::{FileStatus, Periods};

        let pages = |count: usize| {
            let page = ("<< >>".to_string(), b"0 0 10 10 re f".to_vec());
            ifpdf_view_document::testing::pages_pdf(400.0, 500.0, &vec![page; count])
        };
        for closes in [false, true] {
            let beside = acme::Beside::default();
            *beside.lock().expect("whole") = Some(vec![acme::number()]);
            let (registrar, _) = acme::registrar_with(acme::Says::default(), beside);
            let render = Arc::new(crate::view::tests::Stub);
            let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
            let file = File::new("hands-in-a-panels-window", &three_pages());
            bench.open(file.path());
            bench.run("app.changed", json!({ "do": "reload" }));
            let quick = Duration::from_millis(5);
            bench.shell.session_mut().watch_files(Periods {
                idle: quick,
                close: quick,
                short: 4 * quick,
                long: 4 * quick,
            });
            let window = bench.window();
            bench.go_to(window);
            bench.run(acme::WINDOW, json!({}));
            // The system may tell of the one's focus before the other's is lost.
            bench.shell.focus_on(window, Some(acme::PANEL));
            bench.shell.focus_lost(window);
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            // The menu of the field holds it back too, with nothing typed.
            let field = own.find(acme::LIST, &json!({}))[0];
            own.click_by(
                field,
                ifpdf_view_commands::Button::Secondary,
                ifpdf_view_commands::Mods::NONE,
            );
            let (harness, shown) = own.parts();
            assert_eq!(hands(harness, shown), Hands::Busy);
            own.key(Key::Escape);
            let (harness, shown) = own.parts();
            assert_eq!(hands(harness, shown), Hands::Off);
            let area = areas(harness, &shown.beside)
                .first()
                .copied()
                .expect("a field");
            assert!(harness.focus_text(area));
            harness.keyboard_type_chars("5");
            assert_eq!(hands(harness, shown), Hands::Busy);
            bench.settle();

            let shown = |bench: &Bench| {
                let view = bench.session().view(window);
                view.expect("a view").pages()
            };
            let until = |bench: &mut Bench, what: &str, done: &dyn Fn(&Bench) -> bool| {
                let start = Instant::now();
                while !done(bench) {
                    bench.settle();
                    let now = (shown(bench), bench.session().file_status(window));
                    assert!(start.elapsed() < Duration::from_secs(60), "{what}: {now:?}");
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            std::fs::write(file.path(), pages(2)).expect("the file is written");
            until(&mut bench, "the change is told", &|bench| {
                bench.session().file_status(window) == Some(FileStatus::Changed)
            });
            for _ in 0..20 {
                bench.settle();
            }
            assert_eq!(shown(&bench), 3, "it waits");
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            if closes {
                own.close();
            } else {
                own.key(Key::Tab);
            }
            until(&mut bench, "the version comes", &|bench| shown(bench) == 2);
        }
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
        assert_eq!(
            Vec::from_iter(own.closing().expect("a value").map(|ran| ran.run)),
            left
        );
        typed(&mut bench);
        let off = ifpdf_view_commands::Invocation {
            id: "app.extension".to_string(),
            settings: json!({ "id": acme::ID, "on": false }),
        };
        (bench.shell.try_run(bench.window, off)).expect("it is switched off");
        let mut own = bench.panel_window(acme::PANEL).expect("not closed yet");
        assert_eq!(own.closing(), Ok(None));
    }

    /// in a panel's own window a field called up by a button that has the focus takes it,
    /// the caret behind the text; with an item more it has it still, and a text half typed stands. That
    /// runs in the window it was typed for as another tab is shown, and in its own as the language
    /// changes.
    #[test]
    fn a_field_of_several_lines_in_a_panels_own_window() {
        use crate::testing::acme::{Beside, PAINT, Says, registrar_with, swatch};
        use crate::widgets::amount::Typed;
        use crate::widgets::text_edit::TextEdit;
        use ifpdf_view_extension as wire;

        let plain = |text: &str| wire::Text::Plain(text.to_string());
        // A text that ran is seen by the color of the swatch 0 in the window it ran in.
        let ran = [7, 8, 9];
        let lines = || wire::Content::Lines {
            label: plain("Remark"),
            value: "one".to_string(),
            run: wire::Invocation {
                id: PAINT.to_string(),
                settings: paint(0, ran).settings,
            },
            key: "text".to_string(),
            focus: true,
        };
        let button = |n: usize| wire::Content::Button {
            label: plain("Button"),
            run: wire::Invocation {
                id: PAINT.to_string(),
                settings: paint(n, [0; 3]).settings,
            },
            enabled: true,
            tip: None,
        };
        let shows = |beside: &Beside, items: Vec<wire::Content>| {
            *beside.lock().expect("whole") = Some(items);
        };
        // The text area of the field with the text in it, and the widget that has the focus.
        let at = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (harness, state) = own.parts();
            let is = |bound: &Bound| matches!(bound, Bound::Field { many: true, .. });
            let field = (state.beside.iter()).find_map(|(id, bound)| is(bound).then_some(*id));
            let area = field.map(|field| {
                let field = harness.get_widget_with_id(field);
                let area = field.downcast::<Typed>().expect("a field").inner().area();
                let text = harness.get_widget_with_id(area);
                let text = text.downcast::<TextEdit>().expect("a text").inner().text();
                (area, text)
            });
            (area, harness.focused_widget_id())
        };
        let opened = || {
            let beside = Beside::default();
            shows(&beside, vec![swatch(0), button(5)]);
            let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
            let render = Arc::new(crate::view::tests::Stub);
            let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
            bench.run(acme::WINDOW, json!({}));
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let (_, state) = own.parts();
            let is = |bound: &Bound| matches!(bound, Bound::Run(run) if *run == paint(5, [0; 3]));
            let caller = (state.beside.iter()).find_map(|(id, bound)| is(bound).then_some(*id));
            let (harness, _) = own.parts();
            assert!(harness.render_root().focus_on(caller));
            shows(&beside, vec![swatch(0), button(5), lines()]);
            own.key(Key::Space);
            (bench, beside)
        };

        let (mut bench, beside) = opened();
        let (field, focused) = at(&mut bench);
        let (called, _) = field.expect("the field");
        assert_eq!(focused, Some(called), "called up");
        shows(&beside, vec![swatch(0), button(6), button(5), lines()]);
        bench.settle();
        let (field, focused) = at(&mut bench);
        let (area, _) = field.expect("the field");
        assert_ne!(area, called, "made anew");
        assert_eq!(focused, Some(area), "it has the focus still");
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        own.type_text("X");
        shows(&beside, vec![swatch(0), button(5), lines()]);
        bench.settle();
        let typed = (Some((area, "oneX".to_string())), Some(area));
        assert_eq!(at(&mut bench), typed, "half typed");

        let one = bench.window();
        assert_eq!(color(&bench, one, 0), acme::BLUE);
        let two = bench.shell.session_mut().open_tab(one);
        assert!(bench.shell.session_mut().turn(two));
        bench.settle();
        assert_eq!(bench.window(), two);
        let colors = [one, two].map(|window| color(&bench, window, 0));
        assert_eq!(colors, [ran, acme::BLUE], "the window it was typed for");
        let (field, _) = at(&mut bench);
        assert_eq!(field.expect("the field").1, "one");

        let (mut bench, _) = opened();
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        own.type_text("X");
        assert_eq!(color(&bench, bench.window(), 0), acme::BLUE);
        bench.run("app.language", json!({ "language": "ru" }));
        assert_eq!(color(&bench, bench.window(), 0), ran, "the language");
    }

    /// after Enter in a number of a panel's own window, whose column its command makes anew, Tab
    /// goes on from it.
    #[test]
    fn tab_goes_on_from_a_number_enter_left() {
        use crate::testing::acme::{Beside, LIST, Says, registrar_with};
        use ifpdf_view_extension as wire;

        let plain = |text: &str| wire::Text::Plain(text.to_string());
        let run = |settings| wire::Invocation {
            id: LIST.to_string(),
            settings,
        };
        let column = |values: [&str; 2]| {
            let number = |(at, value): (usize, &str)| wire::Content::Count {
                label: plain("Numbers"),
                value: value.to_string(),
                unit: plain(""),
                run: run(json!({ "at": at })),
                key: "on".to_string(),
            };
            let button = wire::Content::Button {
                label: plain("Go"),
                run: run(json!({ "go": true })),
                enabled: true,
                tip: None,
            };
            let numbers = values.into_iter().enumerate().map(number);
            Some(numbers.chain([button]).collect())
        };
        let beside = Beside::default();
        *beside.lock().expect("whole") = column(["1", "2"]);
        let (registrar, _) = registrar_with(Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        bench.run(acme::WINDOW, json!({}));
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let second = own.find(LIST, &json!({ "at": 1 }))[0];
        own.click(second);
        own.type_text("5");
        *beside.lock().expect("whole") = column(["1", "25"]);
        own.key(Key::Enter);
        assert_ne!(
            own.find(LIST, &json!({ "at": 1 }))[0].widget(),
            second.widget()
        );
        own.key(Key::Tab);
        let button = own.find(LIST, &json!({ "go": true }))[0].widget();
        assert_eq!(own.parts().0.focused_widget_id(), Some(button));
    }

    /// in a panel's own window a button pressed after a number was typed runs at its
    /// release, though the number changed the column it stands in; let go off it, it runs nothing and
    /// the column asks for a round and shows what it waited for.
    #[test]
    fn a_press_outlives_a_change_of_a_panels_own_window() {
        use crate::testing::acme::{Beside, LIST, Says, registrar_with};
        use ifpdf_view_extension as wire;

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
                tip: None,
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
            let words = button.children()[0].downcast::<crate::widgets::elided::Elided>();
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

        for column in [None, Some(vec![acme::number()])] {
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

    /// A bench whose panel is in its own window, the swatches `0..count` in its column.
    fn swatches(count: usize) -> (Bench, acme::Beside) {
        let beside = acme::Beside::default();
        *beside.lock().expect("whole") = Some((0..count).map(acme::swatch).collect());
        let (registrar, _) = acme::registrar_with(acme::Says::default(), Arc::clone(&beside));
        let render = Arc::new(crate::view::tests::Stub);
        let mut bench: Bench = bench_at("Acme", registrar, render, (900, 600), 1.0, None);
        // On Windows the picker has OK before Cancel.
        bench.shell.session_mut().set_platform(Platform::Linux);
        bench.run(acme::WINDOW, json!({}));
        bench.ran();
        (bench, beside)
    }

    /// The panel's own window at `size`.
    fn sized(bench: &mut Bench, size: Size) {
        let size = PhysicalSize::new(size.width as u32, size.height as u32);
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        (own.parts().0).process_window_event(WindowEvent::Resize(size));
        bench.settle();
    }

    /// The place of the swatch `n` in the panel's own window.
    fn place(bench: &mut Bench, n: usize) -> Rect {
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let swatch = own.find(MARK_PICKER, &acme::picks(n))[0];
        let swatch = own.parts().0.get_widget_with_id(swatch.widget());
        let whole = swatch.ctx().border_box();
        swatch.ctx().window_transform().transform_rect_bbox(whole)
    }

    /// The swatch `n` of the panel's own window pressed.
    fn press(bench: &mut Bench, n: usize) {
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let swatch = own.find(MARK_PICKER, &acme::picks(n))[0];
        own.click(swatch);
    }

    /// The box of the color picker `open` in the tree of its window.
    fn boxed<R: Widget>(harness: &TestHarness<R>, open: &OpenPicker) -> Option<Rect> {
        let widget = harness.get_widget_with_id(open.widget()?);
        let picker = widget.downcast::<Picker>().expect("a picker");
        let picker = picker.inner();
        Some(Rect::from_origin_size(picker.origin(), picker.size()))
    }

    /// The boxes of the color picker in the document window and in the panel's own.
    fn boxes(bench: &mut Bench) -> [Option<Rect>; 2] {
        let document = boxed(&bench.harness, &bench.state.picker);
        let own = bench.panel_window(acme::PANEL).and_then(|mut own| {
            let (harness, shown) = own.parts();
            boxed(harness, &shown.picker)
        });
        [document, own]
    }

    /// The box of the color picker in the panel's own window; the document's has none meanwhile.
    fn open(bench: &mut Bench) -> Option<Rect> {
        let [document, own] = boxes(bench);
        assert_eq!(document, None, "in the document window");
        own
    }

    /// A left click in the open picker's box, at a place of its own.
    fn in_picker(bench: &mut Bench, (x, y): (f64, f64)) {
        let at = open(bench).expect("the picker is open").origin() + (x, y);
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        let (harness, _) = own.parts();
        harness.mouse_move(at);
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        bench.settle();
    }

    /// The middles of the buttons, in a mark's picker.
    const CANCEL: (f64, f64) = (206.0, 334.0);
    const OK: (f64, f64) = (276.0, 334.0);

    /// The color the panel's own window of `window` has at the swatch `n`.
    fn color(bench: &Bench, window: SessionId, n: usize) -> [u8; 3] {
        let content = bench.session().window_content(window, acme::PANEL);
        let Some(Content::List(rows)) = content.beside else {
            panic!("a column");
        };
        let Content::Colors { options, .. } = &rows[n] else {
            panic!("a swatch: {:?}", rows[n]);
        };
        options[0].1
    }

    /// What the picker runs for the swatch `n` given `color`.
    fn paint(n: usize, [r, g, b]: [u8; 3]) -> Invocation {
        Invocation {
            id: acme::PAINT.to_string(),
            settings: json!({ "n": n, "r": r, "g": g, "b": b }),
        }
    }

    /// The color picker opens in the panel's own window, under the swatch pressed; where the window
    /// has no room there, over it, else moved in; never over an edge, in the least window too.
    #[test]
    fn the_picker_stands_by_the_swatch_in_a_panels_own_window() {
        let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
        let (mut bench, _) = swatches(40);
        let swatch = place(&mut bench, 0);
        press(&mut bench, 0);
        let picker = open(&mut bench).expect("the picker is open");
        assert!(near(picker.y0, swatch.y1), "{picker:?} under {swatch:?}");
        in_picker(&mut bench, CANCEL);
        assert_eq!(open(&mut bench), None);

        let least = Size::from(MIN_SIZE);
        sized(&mut bench, least);
        let room = least.to_rect().inset(-4.0);
        let seen = |at: &(usize, Rect)| at.1.y1 <= least.height;
        let rows: Vec<_> = (0..40).map(|n| (n, place(&mut bench, n))).collect();
        let (mut over, mut between) = (0, 0);
        for (n, swatch) in rows.into_iter().take_while(seen) {
            press(&mut bench, n);
            let picker = open(&mut bench).expect("the picker is open");
            let said = format!("{picker:?} by {swatch:?}");
            assert_eq!(picker.intersect(room), picker, "{said}");
            assert!(near(picker.x1, room.x1), "moved in: {said}");
            if swatch.y1 + picker.height() <= room.y1 {
                assert!(near(picker.y0, swatch.y1), "under: {said}");
            } else if swatch.y0 - picker.height() >= room.y0 {
                over += 1;
                assert!(near(picker.y1, swatch.y0), "over: {said}");
            } else {
                between += 1;
                assert!(near(picker.y1, room.y1), "moved in: {said}");
            }
            in_picker(&mut bench, CANCEL);
        }
        assert!(over > 0 && between > 0, "{over} over, {between} between");
        assert_eq!(bench.ran(), []);
    }

    /// Space on a swatch of a panel's own window opens the picker under it, as a click does;
    /// a color taken makes the swatch anew, and the focus is on it as the picker closes.
    #[test]
    fn a_swatch_by_its_key() {
        let (mut bench, _) = swatches(3);
        press(&mut bench, 1);
        let by_click = open(&mut bench).expect("the picker is open");
        in_picker(&mut bench, CANCEL);
        let swatch = |bench: &mut Bench| {
            let own = bench.panel_window(acme::PANEL).expect("it is open");
            own.find(MARK_PICKER, &acme::picks(1))[0].widget()
        };
        let old = swatch(&mut bench);
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        assert!(crate::frame::Focus::focus(own.parts().0, old));
        own.key(Key::Space);
        bench.settle();
        assert_eq!(open(&mut bench), Some(by_click));
        (bench.panel_window(acme::PANEL).expect("it is open")).type_text("116");
        (bench.panel_window(acme::PANEL).expect("it is open")).key(Key::Enter);
        assert_eq!(open(&mut bench), None);
        let new = swatch(&mut bench);
        assert_ne!(new, old, "made anew");
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        assert_eq!(own.parts().0.focused_widget_id(), Some(new));
    }

    /// In a panel's own window the picker's keys and buttons do as in the document's: Tab goes round
    /// its fields, digits go to them, Enter and OK take the color, Escape and Cancel leave it; no key
    /// runs anything else, and the focus is where it was: nowhere, or in the field the press on the
    /// swatch took it from, though a color taken builds its row anew.
    #[test]
    fn the_pickers_keys_and_buttons_in_a_panels_own_window() {
        let (mut bench, beside) = swatches(2);
        let rows = vec![acme::swatch(0), acme::swatch(1), acme::number()];
        *beside.lock().expect("whole") = Some(rows);
        bench.settle();
        let window = bench.window();
        let [_, g, b] = acme::BLUE;
        let key = |bench: &mut Bench, key: Key| {
            (bench.panel_window(acme::PANEL).expect("it is open")).key(key);
        };
        let focused = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            own.parts().0.focused_widget_id()
        };
        let digits = |bench: &mut Bench, text: &str| {
            (bench.panel_window(acme::PANEL).expect("it is open")).type_text(text);
        };
        // The text area of the number's field, as the column has it now.
        let field = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let row = own.find(acme::LIST, &json!({}))[0].widget();
            let bound = Vec::from_iter(own.parts().1.bound().map(|(id, b)| (id, b.clone())));
            let at = bound.iter().position(|(id, _)| *id == row);
            let at = at.unwrap_or(bound.len() - 1);
            areas(own.parts().0, &bound[at..=at])[0]
        };
        let number = |bench: &mut Bench| {
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            let number = own.find(acme::LIST, &json!({}))[0];
            own.click(number);
        };
        number(&mut bench);
        key(&mut bench, Key::Escape);
        press(&mut bench, 1);
        key(&mut bench, Key::Escape);
        let now = (open(&mut bench), focused(&mut bench));
        assert_eq!(now, (None, None), "the field had given it up");

        number(&mut bench);
        let before = focused(&mut bench);
        assert_eq!(before, Some(field(&mut bench)));
        press(&mut bench, 1);
        let first = focused(&mut bench);
        assert_ne!(first, before, "its first field");
        digits(&mut bench, "116");
        let mut round = vec![first];
        // The fields, the switch, the ready colors, Cancel and OK.
        for _ in 0..7 {
            key(&mut bench, Key::Tab);
            round.push(focused(&mut bench));
        }
        assert!(round[1] != first && round[2] != first && round[1] != round[2]);
        assert_eq!(round[7], first, "Tab once round");
        assert_eq!(bench.ran(), []);
        key(&mut bench, Key::Enter);
        let now = (open(&mut bench), focused(&mut bench));
        assert_eq!(now, (None, Some(field(&mut bench))));
        assert_eq!(bench.ran(), [paint(1, [116, g, b])], "Enter");
        assert_eq!(color(&bench, window, 1), [116, g, b]);
        assert_eq!(color(&bench, window, 0), acme::BLUE);

        press(&mut bench, 0);
        digits(&mut bench, "7");
        key(&mut bench, Key::Escape);
        let now = (open(&mut bench), focused(&mut bench));
        assert_eq!(now, (None, Some(field(&mut bench))));
        assert_eq!(bench.ran(), [], "Escape");

        press(&mut bench, 0);
        digits(&mut bench, "7");
        in_picker(&mut bench, CANCEL);
        assert_eq!((open(&mut bench), bench.ran()), (None, vec![]), "Cancel");
        assert_eq!(focused(&mut bench), Some(field(&mut bench)));

        press(&mut bench, 0);
        digits(&mut bench, "7");
        in_picker(&mut bench, OK);
        let now = (open(&mut bench), focused(&mut bench));
        assert_eq!(now, (None, Some(field(&mut bench))));
        assert_eq!(bench.ran(), [paint(0, [7, g, b])], "OK");
        assert_eq!(color(&bench, window, 0), [7, g, b]);
    }

    /// The picker of a panel's own window closes, no color taken, with that window, with its panel's
    /// extension, with the document window and with the row of its swatch; another row's going leaves
    /// it.
    #[test]
    fn the_picker_goes_with_its_swatch_and_its_window() {
        let opened = || {
            let (mut bench, beside) = swatches(2);
            press(&mut bench, 1);
            in_picker(&mut bench, (112.0, 116.0));
            assert!(open(&mut bench).is_some(), "it is open");
            (bench, beside)
        };
        let gone = |bench: &mut Bench, how: &str| {
            assert_eq!(open(bench), None, "{how}");
            let window = bench.window();
            assert_eq!(bench.shell.own_picker(window, acme::PANEL), None, "{how}");
            let ran = bench.ran();
            assert!(ran.iter().all(|run| run.id != acme::PAINT), "{how}");
        };

        let (mut bench, _) = opened();
        (bench.panel_window(acme::PANEL).expect("it is open")).close();
        gone(&mut bench, "closed by the person");
        bench.run(acme::WINDOW, json!({}));
        assert!(bench.panel_window(acme::PANEL).is_some(), "open again");
        gone(&mut bench, "and it stays closed");

        let (mut bench, _) = opened();
        bench.run(acme::WINDOW, json!({}));
        assert!(bench.panel_window(acme::PANEL).is_none(), "put back");
        gone(&mut bench, "the panel put back");

        let (mut bench, _) = opened();
        bench.run("app.extension", json!({ "id": acme::ID, "on": false }));
        assert!(bench.panel_window(acme::PANEL).is_none(), "off");
        gone(&mut bench, "its extension off");

        let (mut bench, beside) = opened();
        *beside.lock().expect("whole") = Some(vec![acme::swatch(1)]);
        bench.settle();
        assert!(open(&mut bench).is_some(), "another row went");
        *beside.lock().expect("whole") = Some(vec![acme::swatch(0)]);
        bench.settle();
        gone(&mut bench, "its row went");

        let (mut bench, _) = opened();
        let window = bench.window();
        bench.shell.close_window(window);
        assert_eq!(bench.shell.own_picker(window, acme::PANEL), None);
        assert!((bench.ran().iter()).all(|run| run.id != acme::PAINT));
    }

    /// One picker for a document window and its panels' own: open in either, it lets none open in the
    /// other.
    #[test]
    fn one_picker_for_a_document_window_and_its_panels() {
        let (mut bench, _) = swatches(2);
        let window = bench.window();
        let of_document = || {
            Input::Picker(PickerInput::OpenMark {
                command: Invocation {
                    id: acme::PAINT.to_string(),
                    settings: json!({ "n": 0 }),
                },
                top: 40.0,
                corner: None,
                panel: None,
            })
        };
        press(&mut bench, 1);
        let picker = open(&mut bench);
        assert!(picker.is_some());
        // Open in the panel's window, it holds back no ink key of the document's.
        bench.key(Key::Digit0);
        assert!(bench.ran().iter().any(|run| run.id == "ink.all"));
        bench.shell.input(window, of_document());
        bench.settle();
        assert_eq!(open(&mut bench), picker, "still the first");
        in_picker(&mut bench, CANCEL);

        bench.shell.input(window, of_document());
        bench.settle();
        let picker = boxes(&mut bench);
        assert!(matches!(picker, [Some(_), None]), "{picker:?}");
        bench.key(Key::Digit0);
        assert_eq!(bench.ran(), []);
        press(&mut bench, 1);
        assert_eq!(boxes(&mut bench), picker, "still the first");
    }

    /// With two document windows, each with the panel's own window and a picker open in it, a color
    /// goes to the document of the panel it was picked in, whichever was in front last.
    #[test]
    fn a_color_goes_to_the_panels_own_document() {
        let (mut bench, _) = swatches(1);
        let first = bench.window();
        press(&mut bench, 0);
        let second = bench.new_window();
        bench.run(acme::WINDOW, json!({}));
        assert!(bench.panel_window(acme::PANEL).is_some());
        press(&mut bench, 0);
        let pick = |bench: &mut Bench, window: SessionId, front: SessionId, red: u8| {
            bench.go_to(window);
            bench.shell.set_front(front);
            bench.shell.focused(front);
            assert!(open(bench).is_some(), "each has its own");
            let mut own = bench.panel_window(acme::PANEL).expect("it is open");
            own.type_text(&red.to_string());
            own.key(Key::Enter);
        };
        let [_, g, b] = acme::BLUE;
        pick(&mut bench, first, second, 7);
        assert_eq!(color(&bench, first, 0), [7, g, b]);
        assert_eq!(color(&bench, second, 0), acme::BLUE);
        pick(&mut bench, second, first, 9);
        assert_eq!(color(&bench, first, 0), [7, g, b]);
        assert_eq!(color(&bench, second, 0), [9, g, b]);
    }

    /// The panel's own window with the picker open, in English and Russian.
    #[test]
    fn a_picture_of_the_picker_in_a_panels_own_window() {
        let (mut bench, _) = swatches(6);
        press(&mut bench, 1);
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        own.compare(env!("CARGO_MANIFEST_DIR"), "panel_window_1_picker");
        bench.run("app.language", json!({ "language": "ru" }));
        let mut own = bench.panel_window(acme::PANEL).expect("it is open");
        own.compare(env!("CARGO_MANIFEST_DIR"), "panel_window_2_picker_russian");
    }
}
