//! The body of a pane, the empty view or the page over each other, and the center with the panes: how
//! each is built and brought to what a document shows. The empty view has a line of text, the last
//! message after the red triangle of an error, with the command for a terminal that mends it, and the
//! "Open…" button.

use ifpdf_ui::look;
use ifpdf_ui::look::color::WRONG;
use ifpdf_ui::root::{Tree, edit_as};
use ifpdf_ui::tree::IconMark;
use ifpdf_view_commands::{Icon, Text, TextKey, Texts, WRONG_ICON};
use masonry::core::{NewWidget, Widget, WidgetId, WidgetTag};
use masonry::layout::AsUnit;
use masonry::properties::types::{CrossAxisAlignment, MainAxisAlignment};
use masonry::properties::{LineBreaking, Padding};
use masonry::widgets::{Button, Flex, IndexedStack, Label};

use crate::makes::Makes;
use crate::panes::Panes;
use crate::shown::Shown;
use crate::surface::{Cell, Surface};
use crate::told::Told;
use crate::words::text;

/// The room beside the message, for a window narrower than it.
const BESIDE: f64 = 2.0 * look::size::GAP;

const STACK: WidgetTag<IndexedStack> = WidgetTag::named("main-stack");
pub const PANES: WidgetTag<Panes> = WidgetTag::named("panes");
pub const SURFACE: WidgetTag<Surface> = WidgetTag::named("surface");
pub const MESSAGE: WidgetTag<Label> = WidgetTag::named("message");
/// The message with all that stands beside it and under it.
const TOLD: WidgetTag<Told> = WidgetTag::named("told");
/// The triangle before the message; empty while there is none.
const MESSAGE_SIGN: WidgetTag<IconMark> = WidgetTag::named("message-sign");
pub const OPEN_BUTTON: WidgetTag<Button> = WidgetTag::named("open");
const EMPTY_TEXT: WidgetTag<Label> = WidgetTag::named("empty-text");

/// The words of the empty view: its line and its button.
#[derive(Clone, Debug)]
pub struct Words {
    pub empty: String,
    pub open: String,
}

/// The widgets of one pane's body: the empty view or the page over each other. The tags stand on the
/// first body alone, for the toolkit keeps the tag of a removed widget.
#[derive(Clone, Debug)]
pub struct Body {
    stack: WidgetId,
    pub surface: WidgetId,
    message: WidgetId,
    sign: WidgetId,
    pub told: WidgetId,
    empty: WidgetId,
    /// The "Open…" button of the empty view.
    pub open: WidgetId,
    /// What the surface measured for the timing log.
    pub cell: Cell,
}

/// The body of a pane: a stack of the empty view and the surface; `first`, the one with the tags.
pub fn body(words: &Words, makes: Makes, first: bool) -> (NewWidget<IndexedStack>, Body) {
    fn tagged<W: Widget>(widget: NewWidget<W>, tag: WidgetTag<W>, first: bool) -> NewWidget<W> {
        if first { widget.with_tag(tag) } else { widget }
    }
    let button = NewWidget::new(Button::new(NewWidget::new(look::label(words.open.clone()))));
    let button = tagged(button, OPEN_BUTTON, first);
    // In the form of an error about the file in Messages.
    let sign = IconMark::new(Icon::NONE, String::new(), WRONG);
    let sign = tagged(NewWidget::new(sign), MESSAGE_SIGN, first);
    let message = tagged(NewWidget::new(look::label("")), MESSAGE, first);
    let empty = tagged(
        NewWidget::new(look::label(words.empty.clone())),
        EMPTY_TEXT,
        first,
    );
    let surface = Surface::new(makes);
    let surface = tagged(NewWidget::new(surface), SURFACE, first);
    let cell = surface.widget.cell();
    let (open, sign_id, message_id) = (button.id(), sign.id(), message.id());
    let (empty_id, surface_id) = (empty.id(), surface.id());
    let message = message.with_props(LineBreaking::WordWrap);
    let told = tagged(NewWidget::new(Told::new(sign, message, first)), TOLD, first);
    let told_id = told.id();
    let empty_view = Flex::column()
        .main_axis_alignment(MainAxisAlignment::Center)
        .with_fixed(empty)
        .with_fixed(told.with_props(Padding::from_vh(0.0.px(), BESIDE.px())))
        .with_fixed(button);
    let stack = IndexedStack::new()
        .with(NewWidget::new(empty_view))
        .with(surface)
        .with_active_child(0);
    let stack = tagged(NewWidget::new(stack), STACK, first);
    let body = Body {
        stack: stack.id(),
        surface: surface_id,
        message: message_id,
        sign: sign_id,
        told: told_id,
        empty: empty_id,
        open,
        cell,
    };
    (stack, body)
}

/// The main view's center, with the widgets of its one body so far and its panes' own id; the frame holds the options bar above it
/// and the status line.
pub fn center(words: &Words, makes: Makes) -> (NewWidget<Flex>, Body, WidgetId) {
    let (first, ids) = body(words, makes, true);
    let panes = NewWidget::new(Panes::new(first, ids.clone())).with_tag(PANES);
    let id = panes.id();
    let center = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with(panes, 1.0);
    (NewWidget::new(center), ids, id)
}

/// The bodies of the panes, from the left.
pub fn bodies(tree: &mut impl Tree) -> Vec<Body> {
    tree.edit(PANES, |panes| panes.widget.bodies())
}

/// The empty view's line and its "Open…" button set again in every pane: a language change.
///
pub fn set_center(tree: &mut impl Tree, words: &Words) {
    for body in bodies(tree) {
        edit_as::<Label>(tree, body.empty, |label| {
            Label::set_text(label, words.empty.clone());
        });
        edit_as::<Button>(tree, body.open, |button| {
            let mut child = Button::child_mut(button);
            Label::set_text(&mut child.downcast::<Label>(), words.open.clone());
        });
    }
}

/// Brings the body of a pane to what the shell shows of its document.
pub fn refresh_body(tree: &mut impl Tree, body: &Body, shown: &Shown, texts: &Texts) {
    let index = usize::from(shown.document);
    edit_as::<IndexedStack>(tree, body.stack, |stack| {
        if stack.widget.active_child() != index {
            IndexedStack::set_active_child(stack, index);
        }
    });
    edit_as::<Surface>(tree, body.surface, |surface| {
        Surface::set(surface, shown, texts);
    });
    edit_as::<Label>(tree, body.message, |label| {
        if label.widget.text().as_ref() != shown.message.as_str() {
            Label::set_text(label, shown.message.clone());
        }
    });
    let (icon, name) = if shown.message.is_empty() {
        (Icon::NONE, String::new())
    } else {
        let name = Text::Key(TextKey::message("remark-error"));
        (WRONG_ICON, text(texts, &name))
    };
    edit_as::<IconMark>(tree, body.sign, |sign| IconMark::set(sign, icon, name));
    let word = |id: &str| text(texts, &Text::Key(TextKey::message(id)));
    let around = (word("view-terminal"), word("update-copy"));
    edit_as::<Told>(tree, body.told, |told| {
        Told::set_command(told, shown.command.as_deref(), around);
    });
}
