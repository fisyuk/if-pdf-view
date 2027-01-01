//! The two fields of the page in the tool bar: the zoom, typed or picked of a list, and the number of the
//! page. The frame asks the middle for them: a middle with no page has none.

use ifpdf_ui::root::Tree;
use ifpdf_view_commands::{Invocation, PAGE_GO, Shortcuts, Text, Texts, ZOOM_SET};
use masonry::core::{ErasedAction, NewWidget, Widget, WidgetId, WidgetTag};
use serde_json::json;

use crate::content::{self, Numbers, Read, run_of};
use crate::frame::{FrameState, TOOLBAR, asked_by, key};
use crate::menu::{Platform, bar_rows};
use crate::shell::{FrameShown, Input, PageShown};
use crate::widgets::combo_box::{ComboAct, ComboBox, HEIGHT, parse};

pub(crate) const ZOOM: WidgetTag<ComboBox> = WidgetTag::named("zoom");
pub(crate) const PAGE: WidgetTag<ComboBox> = WidgetTag::named("page number");

/// The ids of the two fields.
#[derive(Clone, Copy)]
pub(crate) struct Fields {
    pub(crate) zoom: WidgetId,
    pub(crate) page: WidgetId,
}

impl Fields {
    /// The fields made, in the order the tool bar is given them.
    pub(crate) fn new(texts: &Texts) -> (Vec<NewWidget<dyn Widget>>, Fields) {
        let text = |id: &str| content::text(texts, &Text::Key(key(id)));
        let top = ifpdf_ui::look::size::middle(TOOLBAR, HEIGHT);
        let zoom = ComboBox::new(&text("frame-zoom"), &text("frame-zoom-list"), top);
        let zoom = NewWidget::new(zoom).with_tag(ZOOM);
        let page = NewWidget::new(ComboBox::page(&text("frame-page"), top)).with_tag(PAGE);
        let fields = Fields {
            zoom: zoom.id(),
            page: page.id(),
        };
        (vec![zoom.erased(), page.erased()], fields)
    }

    pub(crate) fn ids(self) -> [WidgetId; 2] {
        [self.zoom, self.page]
    }

    /// The names of the fields set again: the language changed.
    pub(crate) fn set_names(self, tree: &mut impl Tree, texts: &Texts) {
        let text = |id: &str| content::text(texts, &Text::Key(key(id)));
        tree.edit(ZOOM, |mut field| {
            ComboBox::set_names(&mut field, &text("frame-zoom"), &text("frame-zoom-list"));
        });
        tree.edit(PAGE, |mut field| {
            ComboBox::set_names(&mut field, &text("frame-page"), "");
        });
    }

    /// The fields brought from what the frame showed `last` to `shown`; `renamed`: the keys in the
    /// list are others.
    pub(crate) fn refresh(
        self,
        tree: &mut impl Tree,
        last: Option<&FrameShown>,
        shown: &FrameShown,
        (keys, platform): (&Shortcuts, Platform),
        renamed: bool,
    ) {
        let changed = |part: &dyn Fn(&FrameShown) -> bool| last.is_none_or(part);
        if renamed || changed(&|last| last.zoom != shown.zoom) {
            let text = last
                .is_none_or(|last| last.zoom.text != shown.zoom.text)
                .then(|| shown.zoom.text.clone());
            let rows = bar_rows(&shown.zoom.list, keys, platform);
            tree.edit(ZOOM, |mut field| {
                if let Some(text) = text {
                    ComboBox::set_text(&mut field, &text);
                }
                ComboBox::set_list(&mut field, rows);
            });
        }
        if changed(&|last| last.page != shown.page) {
            // Another page or another document drops an edit: it is of the page shown before.
            let at = |page: &PageShown| (page.document, page.page);
            let page = shown.page;
            let moved = changed(&|last| at(&last.page) != at(&page));
            tree.edit(PAGE, |mut field| {
                ComboBox::set_digits(&mut field, page.pages);
                if moved {
                    ComboBox::set_text(&mut field, &page.page.to_string());
                }
            });
        }
    }

    /// The action of the toolbar's zoom field or page field, `field`: Enter and leaving with a typed
    /// text run the field's command where the text is a value of it ([`Fields::run`]); Escape runs
    /// nothing; a row of the list runs its invocation.
    pub(crate) fn input(
        self,
        state: &FrameState,
        field: WidgetId,
        action: ErasedAction,
    ) -> Option<Input> {
        let act = action.downcast::<ComboAct>().ok()?;
        match *act {
            ComboAct::Focused => {
                state.field.set(Some(field));
                None
            }
            ComboAct::Left(text) => {
                state.left(field);
                self.typed(state, field, pages_of(state), &text?)
            }
            ComboAct::Escape | ComboAct::Pressed => None,
            ComboAct::Entered(text) => asked_by(self.run(field, pages_of(state), &text)),
            ComboAct::List(run) => run_of(&run).cloned().map(Input::Run),
        }
    }

    /// What a text typed into `field`, the toolbar's zoom field or its page field, runs in a document of
    /// `pages`.
    pub(crate) fn run(self, field: WidgetId, pages: Option<usize>, text: &str) -> Read {
        if text.trim().is_empty() {
            Ok(None)
        } else if field == self.page {
            pages.map_or(Ok(None), |pages| page_run(pages, text))
        } else {
            zoom_run(text)
        }
    }

    /// The text left in `field`, one of the toolbar's two, or taken from it with a chord.
    ///
    pub(crate) fn typed(
        self,
        state: &FrameState,
        field: WidgetId,
        pages: Option<usize>,
        text: &str,
    ) -> Option<Input> {
        let input = asked_by(self.run(field, pages, text))?;
        if matches!(input, Input::Run(_)) {
            state.typed.set(true);
        }
        Some(input)
    }
}

/// The pages of the document the frame shows.
pub(crate) fn pages_of(state: &FrameState) -> Option<usize> {
    state.last.as_ref().map(|model| model.page.pages)
}

/// `view.page.go` with a typed page: a whole number from 1 to the document's `pages`.
fn page_run(pages: usize, text: &str) -> Read {
    let settings = Invocation {
        id: PAGE_GO.as_str().to_string(),
        settings: json!({}),
    };
    let range = Some([1.0, pages as f64]);
    content::amount(settings, "page".to_string(), (0, None), range, text)
}

/// `view.zoom.set` with a typed percentage, where it parses.
fn zoom_run(text: &str) -> Read {
    let takes = Numbers {
        decimals: 2,
        // The least of two digits after the point that is above 0.
        least: Some(0.01),
        sign: Some('%'),
        ..Numbers::default()
    };
    let percent = parse(text).ok_or_else(|| content::refused(text, takes))?;
    Ok(Some(Invocation {
        id: ZOOM_SET.as_str().to_string(),
        settings: json!({ "percent": percent }),
    }))
}
