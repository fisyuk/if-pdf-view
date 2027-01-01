//! What happened, in words after its sign: the sign at the first line, the words beside it, wrapped
//! where they are wider than [`MOST`] or than the place. Under them, where a command for a terminal
//! mends it, what the command does, the command and the button that copies it. As wide as the widest
//! of them, so that a column centers them as one.

use ifpdf_ui::look;
use ifpdf_ui::look::size::{ICON, by_text};
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, ErasedAction, LayoutCtx, MeasureCtx, NewWidget, PaintCtx,
    PropertiesMut, PropertiesRef, RegisterCtx, Widget, WidgetId, WidgetMut, WidgetPod, WidgetTag,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::properties::LineBreaking;
use masonry::widgets::{Button, ButtonPress, Label};
use tracing::{Span, trace_span};

use crate::act::PageAct;
use ifpdf_ui::tree::IconMark;

/// The sign, [`IconMark`]'s, with the space after it, that of a sign in Messages.
const SIGN: f64 = ICON + AFTER;
const AFTER: f64 = 6.0;
/// The widest it all is: a longer line of the interface's text is hard to read.
const MOST: f64 = by_text(560.0);
/// Over what the command does, over the command and over its button.
const GAP: f64 = look::size::GAP;

/// The button that copies the command.
pub const COPY_BUTTON: WidgetTag<Button> = WidgetTag::named("told-copy");

pub struct Told {
    sign: WidgetPod<IconMark>,
    words: WidgetPod<Label>,
    /// What the command does. The command's three widgets are stashed while there is none.
    purpose: WidgetPod<Label>,
    /// In one line whatever the width: a line broken within an option would be copied wrong by eye.
    line: WidgetPod<Label>,
    copy: WidgetPod<Button>,
    command: Option<String>,
}

impl Told {
    /// `tagged`: the button has the tag [`COPY_BUTTON`], which may come into a tree but once.
    pub fn new(sign: NewWidget<IconMark>, words: NewWidget<Label>, tagged: bool) -> Told {
        let label = |breaking| NewWidget::new(look::label("")).with_props(breaking);
        let copy = NewWidget::new(Button::new(NewWidget::new(look::label(""))));
        let copy = if tagged {
            copy.with_tag(COPY_BUTTON)
        } else {
            copy
        };
        Told {
            sign: sign.to_pod(),
            words: words.to_pod(),
            purpose: label(LineBreaking::WordWrap).to_pod(),
            line: label(LineBreaking::Clip).to_pod(),
            copy: copy.to_pod(),
            command: None,
        }
    }

    /// The command, or none, under its `purpose`; `copy` names the button.
    pub fn set_command(
        this: &mut WidgetMut<'_, Told>,
        command: Option<&str>,
        (purpose, copy): (String, String),
    ) {
        fn set(label: &mut WidgetMut<'_, Label>, text: String) {
            if label.widget.text().as_ref() != text.as_str() {
                Label::set_text(label, text);
            }
        }
        set(&mut this.ctx.get_mut(&mut this.widget.purpose), purpose);
        let mut button = this.ctx.get_mut(&mut this.widget.copy);
        set(&mut Button::child_mut(&mut button).downcast(), copy);
        drop(button);
        if this.widget.command.as_deref() != command {
            let line = command.unwrap_or_default().to_string();
            set(&mut this.ctx.get_mut(&mut this.widget.line), line);
            this.widget.command = command.map(str::to_string);
            this.ctx.request_layout();
        }
    }
}

/// Lays `child` out at the words' left, `top` down, in at most `room`; its lower edge.
fn under<W: Widget>(
    ctx: &mut LayoutCtx<'_>,
    child: &mut WidgetPod<W>,
    room: Size,
    top: f64,
) -> f64 {
    let size = ctx.compute_size(child, SizeDef::fit(room), room.into());
    ctx.run_layout(child, size);
    ctx.place_child(child, Point::new(SIGN, top));
    top + size.height
}

impl Widget for Told {
    type Action = PageAct;

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        if source == self.copy.id() && action.is::<ButtonPress>() {
            ctx.set_handled();
            if let Some(command) = self.command.clone() {
                ctx.submit_action::<PageAct>(PageAct::Copy(command));
            }
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.sign);
        ctx.register_child(&mut self.words);
        ctx.register_child(&mut self.purpose);
        ctx.register_child(&mut self.line);
        ctx.register_child(&mut self.copy);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let none = LayoutSize::NONE;
        let shown = self.command.is_some();
        if axis == Axis::Vertical {
            // A column asks with its own width, the wider one, and then gives it at most `MOST`.
            let room = cross_length.map(|width| (width.get().min(MOST) - SIGN).max(0.0).px());
            let auto = LenDef::MaxContent;
            let mut height = ctx.compute_length(&mut self.words, auto, none, axis, room);
            if shown {
                let mut under = |more: Length| height = (height.get() + GAP + more.get()).px();
                under(ctx.compute_length(&mut self.purpose, auto, none, axis, room));
                under(ctx.compute_length(&mut self.line, auto, none, axis, None));
                under(ctx.compute_length(&mut self.copy, auto, none, axis, None));
            }
            return height;
        }
        let (auto, most) = match len_req {
            LenReq::MinContent => (LenDef::MinContent, MOST),
            LenReq::MaxContent => (LenDef::MaxContent, MOST),
            LenReq::FitContent(space) => (LenDef::MaxContent, MOST.min(space.get())),
        };
        let mut width = ctx.compute_length(&mut self.words, auto, none, axis, None);
        if shown {
            width = width.max(ctx.compute_length(&mut self.purpose, auto, none, axis, None));
            width = width.max(ctx.compute_length(&mut self.line, auto, none, axis, None));
            width = width.max(ctx.compute_length(&mut self.copy, auto, none, axis, None));
        }
        (SIGN + width.get()).min(most).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.sign, Size::new(ICON, ICON));
        ctx.place_child(&mut self.sign, Point::ORIGIN);
        let shown = self.command.is_some();
        ctx.set_stashed(&mut self.purpose, !shown);
        ctx.set_stashed(&mut self.line, !shown);
        ctx.set_stashed(&mut self.copy, !shown);
        let room = Size::new((size.width - SIGN).max(0.0), size.height);
        let mut top = under(ctx, &mut self.words, room, 0.0);
        if shown {
            top = under(ctx, &mut self.purpose, room, top + GAP);
            top = under(ctx, &mut self.line, room, top + GAP);
            under(ctx, &mut self.copy, room, top + GAP);
        }
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[
            self.sign.id(),
            self.words.id(),
            self.purpose.id(),
            self.line.id(),
            self.copy.id(),
        ])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Told", id = id.trace())
    }
}
