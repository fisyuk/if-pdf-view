//! The color picker in a window's tree: a document window's frame
//! and a panel's own window open, bring up to date and close it by this one code. What it shows is the
//! shell's ([`crate::picker`]), what draws it the widget ([`crate::widgets::picker`]).

use std::cell::Cell;
use std::rc::Rc;

use ifpdf_view_commands::{Platform, Text, TextKey, Texts};
use masonry::core::{FromDynWidget, NewWidget, SubwindowType, Widget, WidgetId, WidgetTag};
use masonry::kurbo::{Point, Rect};

use crate::content;
use crate::picker::{Form, PickerShown};
use crate::view::Tree;
use crate::widgets::picker::{Picker, PickerLive, PickerTexts};

/// The color picker of one window: closed until [`OpenPicker::refresh`] is given one to show.
#[derive(Default)]
pub(crate) struct OpenPicker {
    open: Option<Open>,
    /// Whether the field of an ink's opacity has the focus.
    percent: Rc<Cell<bool>>,
    /// Opened, its first field not yet focused (the subwindow is added after the refresh that makes
    /// it).
    focus: bool,
}

/// What an open one keeps.
struct Open {
    shown: PickerShown,
    /// Its root.
    widget: WidgetId,
    first: Option<WidgetId>,
}

/// A text of the interface by its message's id.
fn text(texts: &Texts, id: &str) -> String {
    content::text(texts, &Text::Key(TextKey::message(id)))
}

/// The texts that change while it is open.
fn live(texts: &Texts, shown: &PickerShown) -> PickerLive {
    let said = |source: &Text| content::text(texts, source);
    let percent = |percent: String| {
        said(&Text::Message {
            key: TextKey::message("picker-opacity-value"),
            args: vec![("percent", percent)],
        })
    };
    PickerLive {
        sources: shown.sources.each_ref().map(said),
        method: said(&shown.method),
        methods: shown.methods.iter().map(said).collect(),
        tip: (shown.entry.as_ref())
            .and_then(|entry| entry.tip.as_ref())
            .map(|tip| (text(texts, "picker-opacity"), said(tip))),
        opacity: match shown.opacity {
            // The unit after the number's field.
            Some(Some(_)) if shown.entry.is_some() => "%".to_string(),
            Some(Some(number)) => percent(number.to_string()),
            // The row stays where it has no number.
            Some(None) => "–".to_string(),
            None => String::new(),
        },
        percents: [shown.hsv[1], shown.hsv[2]]
            .map(|part| percent((100.0 * part).round().to_string())),
    }
}

/// All its texts as it opens.
fn all(texts: &Texts, shown: &PickerShown, platform: Platform) -> PickerTexts {
    let words = ["new", "current", "reset", "cancel", "ok", "rgb", "lab"]
        .map(|word| text(texts, &format!("picker-{word}")));
    // An ink's five kinds, or the substrate's three.
    let (title, kinds) = match &shown.form {
        Form::Mark(pick) => (content::text(texts, &pick.title), Vec::new()),
        Form::Substrate(_) => (
            text(texts, "picker-substrate"),
            ["paper", "clear", "metallized"]
                .map(|kind| text(texts, &format!("substrate-{kind}")))
                .to_vec(),
        ),
        Form::Ink => (
            shown.ink.clone(),
            ["normal", "opaque", "semi-opaque", "technical", "varnish"]
                .map(|kind| text(texts, &format!("kind-{kind}")))
                .to_vec(),
        ),
    };
    let count = shown.count.to_string();
    let places = (1..=shown.count)
        .map(|place| {
            let message = Text::Message {
                key: TextKey::message("picker-place"),
                args: vec![("place", place.to_string()), ("count", count.clone())],
            };
            content::text(texts, &message)
        })
        .collect();
    let (row, ready) = match &shown.form {
        Form::Mark(pick) => {
            let row = text(texts, "picker-ready");
            let names = pick.ready().map(|(name, _)| content::text(texts, &name));
            let names = names.map(|name| format!("{row}: {name}")).collect();
            (row, names)
        }
        _ => (text(texts, "picker-kind"), Vec::new()),
    };
    PickerTexts {
        title,
        words,
        kind: row,
        ready,
        order: text(texts, "picker-order"),
        kinds,
        places,
        ok_first: platform == Platform::Windows,
        method_label: text(texts, "picker-method"),
        opacity_label: text(texts, "picker-opacity"),
        shades: ["hue", "field", "saturation", "value"]
            .map(|shade| text(texts, &format!("picker-{shade}"))),
        live: live(texts, shown),
    }
}

impl OpenPicker {
    /// Its root while it is open.
    pub(crate) fn widget(&self) -> Option<WidgetId> {
        self.open.as_ref().map(|open| open.widget)
    }

    /// Whether its field of an ink's opacity has the focus.
    pub(crate) fn in_percent(&self) -> bool {
        self.percent.get()
    }

    /// Whether its first field is yet to take the focus, at the next refresh: in the application the
    /// subwindow is added only after the one that makes it.
    pub(crate) fn waits(&self) -> bool {
        self.focus && self.open.is_some()
    }

    /// Opened as a subwindow attached to the window's root `root`, brought to `shown`, or closed; its
    /// first field focused, its text selected, once the subwindow is in. `side` is the side panel's
    /// place, which an ink's picker stands beside; `platform` orders its buttons.
    pub(crate) fn refresh<R: Widget + FromDynWidget>(
        &mut self,
        tree: &mut impl Tree,
        root: WidgetTag<R>,
        (texts, platform): (&Texts, Platform),
        shown: Option<&PickerShown>,
        side: &Rc<Cell<Rect>>,
    ) {
        match (&mut self.open, shown) {
            (Some(open), Some(new)) if open.shown.opening == new.opening => {
                if open.shown != *new {
                    // The field in use leaves the Opacity row: the first one takes the
                    // focus.
                    if new.entry.is_none() && self.percent.replace(false) {
                        self.focus = true;
                    }
                    open.shown = new.clone();
                    tree.edit_id(open.widget, |mut picker| {
                        Picker::set(&mut picker.downcast(), new.clone(), live(texts, new))
                    });
                }
            }
            (_, Some(new)) => {
                let (side, percent) = (side.clone(), self.percent.clone());
                let picker = Picker::new(new.clone(), all(texts, new, platform), side, percent);
                let first = picker.first_field();
                let widget = NewWidget::new(picker);
                self.open = Some(Open {
                    shown: new.clone(),
                    widget: widget.id(),
                    first,
                });
                tree.edit(root, |mut root| {
                    root.ctx
                        .create_attached_subwindow(SubwindowType::Other, widget, Point::ZERO);
                });
                self.focus = true;
            }
            (Some(_), None) => self.close(tree, root),
            (None, None) => {}
        }
        let first = self.open.as_ref().and_then(|open| open.first);
        if self.focus && first.is_some_and(|first| tree.focus_text(first)) {
            self.focus = false;
        }
    }

    /// Taken out of the window's tree; the next [`OpenPicker::refresh`] with one to show makes it anew.
    pub(crate) fn close<R: Widget + FromDynWidget>(
        &mut self,
        tree: &mut impl Tree,
        root: WidgetTag<R>,
    ) {
        if self.open.take().is_none() {
            return;
        }
        tree.edit(root, |mut root| {
            if let Some(id) = root.ctx.get_attached_subwindow::<Picker>() {
                root.ctx.remove_subwindow(id);
            }
        });
        self.focus = false;
        self.percent.set(false);
    }
}
