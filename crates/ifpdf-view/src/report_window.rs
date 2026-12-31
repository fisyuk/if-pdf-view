//! The Report window: the report's draft as rows of controls, each
//! running its command (`report.edit`, `report.picture`, `report.paste`, `report.retake`,
//! `report.save`, `report.send`, `report.stop`). The session's draft is the one truth: the type, the title and
//! the description stay the widgets they are typed in, set from the draft when it differs (its
//! clearing); the rows under them are made again whenever what they show ([`Model`]) changes.
//! The rows scroll; the terms of sending and the buttons stand under them, always in sight.

use std::cell::Cell;
use std::path::PathBuf;
use std::time::Instant;

use ifpdf_view_commands::log_rows::EVERY;
use ifpdf_view_commands::problem::listener::Lines;
use ifpdf_view_commands::problem::{
    self, Pdf, REPORT_EDIT, REPORT_PASTE, REPORT_PICTURE, REPORT_RETAKE, REPORT_SAVE, REPORT_SEND,
    REPORT_STOP, ReportFile, ReportKind, limits,
};
use ifpdf_view_commands::{Error, Invocation, Language, Session, Text, TextKey, Texts, units};
use masonry::accesskit::{Node, Role};
use masonry::app::RenderRoot;
use masonry::core::{
    AccessCtx, BrushIndex, ChildrenIds, CollectionWidget, ErasedAction, LayoutCtx, MeasureCtx,
    NewWidget, PaintCtx, PropertiesMut, PropertiesRef, RegisterCtx, StyleProperty, StyleSet,
    Update, UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod, WidgetTag, render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Point, Size};
use masonry::layout::{AsUnit, LayoutSize, LenReq, Length, SizeDef};
use masonry::parley::{FontContext, Layout, LayoutContext, OverflowWrap};
use masonry::peniko::{Blob, Color, ImageAlphaType, ImageData, ImageFormat};
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{Background, ContentColor, Gap, LineBreaking, Padding};
use masonry::theme::{self, TEXT_COLOR, ZYNC_800};
use masonry::widgets::{
    Button, ButtonPress, CheckboxToggled, Flex, Image, InsertNewline, Label, SizedBox, TextAction,
};
use serde_json::{Value, json};

use crate::about_window;
use crate::content::{self, SECONDARY};
use crate::frame::HAIRLINE;
use crate::view::Tree;
use crate::widgets::choice::Choice;
use crate::widgets::elided::lay_text;
use crate::widgets::link::Link;
use crate::widgets::scroll::Scroll;
use crate::widgets::text_edit::{TextBox, TextEdit};

/// The window's size in logical pixels, and its least.
pub(crate) const SIZE: (f64, f64) = (CONTENT + 2.0 * MARGIN, 720.0);
pub(crate) const MIN_SIZE: (f64, f64) = (CONTENT + 2.0 * MARGIN, 480.0);
/// The privacy page of the report service, which the window links.
pub(crate) const PRIVACY: &str = "https://report.ifpdf.app/privacy";

/// The margin around the rows, the width of their names, the gap between rows.
const MARGIN: f64 = 24.0;
/// The content's width, however wide the window: each row is as wide, its texts wrapping.
///
const CONTENT: f64 = 560.0;
const NAMES: f64 = 96.0;
const GAP: f64 = 12.0;
/// The description's field height, the thumbnail's width in logical pixels.
const DESCRIPTION: f64 = 112.0;
const THUMBNAIL: f64 = 160.0;
/// The gap between the two paragraphs of the terms.
const PARAGRAPHS: f64 = 8.0;
const TEXT_SIZE: f32 = 13.0;
/// The rows of a program's line at most: the footer does not scroll, so what it takes it takes from
/// the form.
const LINE_ROWS: usize = 2;
/// A file the report service takes at most.
const PDF_MOST: u64 = 2_147_483_648;

const ROOT: WidgetTag<Scroll<Flex>> = WidgetTag::named("report root");
const KIND: WidgetTag<SizedBox> = WidgetTag::named("report kind");
const TITLE: WidgetTag<TextBox> = WidgetTag::named("report title");
const TITLE_AREA: WidgetTag<TextEdit> = WidgetTag::named("report title area");
const DESCRIPTION_AREA: WidgetTag<TextEdit> = WidgetTag::named("report description area");
const DESCRIPTION_FIELD: WidgetTag<TextBox> = WidgetTag::named("report description");
const DESCRIPTION_SCROLL: WidgetTag<Scroll<TextBox>> =
    WidgetTag::named("report description scroll");
const LOWER: WidgetTag<Flex> = WidgetTag::named("report lower");
const FOOTER: WidgetTag<Flex> = WidgetTag::named("report footer");
/// The window's root: the scrolled rows over the footer (a box around them, so that the tests'
/// harness has its own type).
type Root = SizedBox;
const NAME_TAGS: [WidgetTag<Label>; 3] = [
    WidgetTag::named("report type name"),
    WidgetTag::named("report title name"),
    WidgetTag::named("report description name"),
];
const NAME_IDS: [&str; 3] = ["report-type", "report-title", "report-description"];
const KINDS: [(ReportKind, &str); 3] = [
    (ReportKind::Bug, "report-kind-bug"),
    (ReportKind::Feature, "report-kind-feature"),
    (ReportKind::Question, "report-kind-question"),
];

/// The reported window's file as the PDF row names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum File {
    /// No reported window, or none with a document.
    None,
    /// A document from a host.
    Host,
    /// A file on a disk: its name and size.
    Disk { name: String, size: u64 },
}

/// What the window shows of the draft and the session; the rows under the texts are made again
/// when it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Model {
    pub(crate) kind: ReportKind,
    pub(crate) title: String,
    pub(crate) description: String,
    /// The draft is closed to edits.
    pub(crate) busy: bool,
    /// A reported window.
    pub(crate) window: bool,
    pub(crate) snapshot: bool,
    /// The snapshot is taken.
    pub(crate) shot: bool,
    /// The thumbnail's identity, when one is shown.
    pub(crate) thumbnail: Option<u64>,
    pub(crate) file: File,
    pub(crate) attach: bool,
    /// Each picture's name and size.
    pub(crate) pictures: Vec<(String, u64)>,
    /// View can take a picture from the clipboard here: not under X11.
    pub(crate) pastes: bool,
    /// The last refusal of a picture.
    pub(crate) refusal: Option<Error>,
    /// A report service: Send shown.
    pub(crate) service: bool,
    /// The upload page.
    pub(crate) page: &'static str,
    pub(crate) state: problem::State,
    pub(crate) pdf: Pdf,
    /// The report Stop came too late for.
    pub(crate) late: Option<problem::Late>,
    /// The last save's outcome.
    pub(crate) saved: Option<Result<String, Error>>,
    /// The service has the draft as it is: no Send until it changes.
    pub(crate) taken: bool,
    /// The lines of the program built on View, whole as the session gives them.
    pub(crate) lines: Lines,
    pub(crate) language: Language,
}

/// What a control is bound to.
#[derive(Clone, Debug)]
enum Bound {
    /// A command.
    Run(Invocation),
    /// A checkbox, its `report.edit` field.
    Toggle(&'static str),
    /// An address for the browser.
    Browse(String),
    /// The address of a report for the browser: it opens the report, so no error names it.
    Report(String),
    /// Text for the clipboard.
    Copy(String),
}

/// The widgets a change of the program's values alone edits in place ([`in_place`]), by their ids:
/// made again with the rows, they could keep no tag.
#[derive(Clone, Copy, Default)]
struct Kept {
    /// The program's line over the buttons, and the one under the report's.
    before: Option<WidgetId>,
    after: Option<WidgetId>,
    /// The report's link and its Copy Link.
    link: Option<(WidgetId, WidgetId)>,
}

/// The window's own state: its last model, its controls' bindings, the thumbnail shown.
pub(crate) struct State {
    language: Language,
    shown: Option<Model>,
    kinds: Vec<WidgetId>,
    title: WidgetId,
    description: WidgetId,
    bound: Vec<(WidgetId, Bound)>,
    kept: Kept,
    file: Option<(PathBuf, u64)>,
    thumbnail: Option<ImageData>,
    /// The field the caret was in last.
    last: Cell<Option<WidgetId>>,
    /// Send was pressed since the last round: a sending refused at once is never seen busy.
    asked: Cell<bool>,
    /// The field the caret goes back to after a sending that failed or was stopped ([`back`]).
    back: Option<WidgetId>,
    /// A new snapshot asked after the clearing, until one is taken.
    retaken: bool,
    repaint: Option<Instant>,
}

/// What a control asks of the driver.
#[derive(Debug, PartialEq)]
pub(crate) enum Asked {
    /// Run a command.
    Run(Invocation),
    /// Hand an address to the browser; `error` is to tell where none opens.
    Browse { address: String, error: Error },
    /// Put the text on the clipboard.
    Copy(String),
    /// Close the window.
    Close,
}

/// What [`Held`] says: the caret came into the text area of this id.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Came(WidgetId);

/// A field that says when the caret comes into it: a press of Send takes the focus off
/// the field before the sending begins.
struct Held {
    child: WidgetPod<dyn Widget>,
    area: WidgetId,
}

impl Held {
    fn new(child: NewWidget<impl Widget + ?Sized>, area: WidgetId) -> NewWidget<Held> {
        let child = child.erased().to_pod();
        NewWidget::new(Held { child, area })
    }
}

impl Widget for Held {
    type Action = Came;

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(event, Update::ChildFocusChanged(true)) {
            ctx.submit_action::<Came>(Came(self.area));
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.child);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        axis: Axis,
        _: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        ctx.redirect_measurement(&mut self.child, axis, cross_length)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, size: Size) {
        ctx.run_layout(&mut self.child, size);
        ctx.place_child(&mut self.child, Point::ORIGIN);
        ctx.derive_baselines(&self.child);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.child.id()])
    }
}

/// A line of the program's: two rows of it at most, a longer one ending in "…"; a screen
/// reader has it whole. With no words it takes no room, nor does the gap over it.
struct Line {
    text: String,
    gap: f64,
    styles: StyleSet,
    /// The rows as laid out at a width.
    laid: Option<(f64, Layout<BrushIndex>)>,
}

impl Line {
    fn new(text: String, gap: f64) -> Line {
        let mut styles = StyleSet::new(TEXT_SIZE);
        theme::default_text_styles(&mut styles);
        styles.insert(StyleProperty::FontSize(TEXT_SIZE));
        styles.insert(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        Line {
            text,
            gap,
            styles,
            laid: None,
        }
    }

    fn set(this: &mut WidgetMut<'_, Line>, text: String) {
        if this.widget.text != text {
            this.widget.text = text;
            this.widget.laid = None;
            this.ctx.request_layout();
            this.ctx.request_accessibility_update();
        }
    }

    /// Lays the rows out at `width`; the height with the gap.
    fn lay(
        &mut self,
        (font, layout): (&mut FontContext, &mut LayoutContext<BrushIndex>),
        width: f64,
    ) -> f64 {
        if self.text.is_empty() {
            return 0.0;
        }
        if self.laid.as_ref().is_none_or(|(at, _)| *at != width) {
            let broken = width.is_finite().then_some(width as f32);
            let mut lay = |text: &str| lay_text(font, layout, &self.styles, text, broken);
            let mut laid = lay(&self.text);
            if laid.len() > LINE_ROWS {
                // The longest start of the words, at a character boundary, that fits with "…".
                let ends: Vec<usize> = self.text.char_indices().map(|(at, _)| at).collect();
                let (mut low, mut high) = (0, ends.len().saturating_sub(1));
                laid = lay("…");
                while low < high {
                    let mid = (low + high).div_ceil(2);
                    let end = ends.get(mid).copied().unwrap_or_default();
                    let start = self.text.get(..end).unwrap_or_default().trim_end();
                    let tried = lay(&format!("{start}…"));
                    if tried.len() <= LINE_ROWS {
                        laid = tried;
                        low = mid;
                    } else {
                        high = mid - 1;
                    }
                }
            }
            self.laid = Some((width, laid));
        }
        let rows = self.laid.as_ref();
        self.gap + rows.map_or(0.0, |(_, laid)| f64::from(laid.height()))
    }
}

impl Widget for Line {
    type Action = masonry::core::NoAction;

    fn register_children(&mut self, _: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        if axis == Axis::Vertical {
            let width = cross_length.map_or(f64::INFINITY, |width| width.get());
            return self.lay(ctx.text_contexts(), width).px();
        }
        let (font, layout) = ctx.text_contexts();
        let whole = lay_text(font, layout, &self.styles, &self.text, None);
        let whole = f64::from(whole.width()).ceil();
        match len_req {
            LenReq::MinContent => 0.0,
            LenReq::MaxContent => whole,
            LenReq::FitContent(space) => whole.min(space.get()),
        }
        .px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, size: Size) {
        self.lay(ctx.text_contexts(), size.width);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        if let Some((_, laid)) = &self.laid {
            let at = Affine::translate((0.0, self.gap));
            render_text(painter, at, laid, &[TEXT_COLOR.into()], true);
        }
    }

    fn accessibility_role(&self) -> Role {
        match self.text.is_empty() {
            true => Role::GenericContainer,
            false => Role::Label,
        }
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        if !self.text.is_empty() {
            node.set_value(self.text.clone());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }
}

/// The gaps of the row of a report's link: before it, and before Copy Link after it.
const LINK_GAPS: (f64, f64) = (24.0, 10.0);

/// The row of a report's private link the browser opens: its name and Copy Link at their own
/// widths, between them the link at its own or, where it is less, at what they leave, the button
/// right after it. The toolkit's row gives a child that narrows its whole share.
struct Status {
    name: WidgetPod<Label>,
    link: WidgetPod<Link>,
    copy: WidgetPod<Button>,
}

impl Widget for Status {
    type Action = masonry::core::NoAction;

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.name);
        ctx.register_child(&mut self.link);
        ctx.register_child(&mut self.copy);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        _: Option<Length>,
    ) -> Length {
        let (own, room) = (LenReq::MaxContent.into(), LayoutSize::default());
        let lengths = [
            ctx.compute_length(&mut self.name, own, room, axis, None),
            ctx.compute_length(&mut self.link, own, room, axis, None),
            ctx.compute_length(&mut self.copy, own, room, axis, None),
        ]
        .map(|length| length.get());
        if axis == Axis::Vertical {
            return lengths.into_iter().fold(0.0, f64::max).px();
        }
        let whole = lengths.iter().sum::<f64>() + LINK_GAPS.0 + LINK_GAPS.1;
        match len_req {
            LenReq::FitContent(space) => whole.min(space.get()),
            LenReq::MinContent | LenReq::MaxContent => whole,
        }
        .px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, size: Size) {
        let (fit, room) = (SizeDef::fit(size), size.into());
        let name = ctx.compute_size(&mut self.name, fit, room);
        let copy = ctx.compute_size(&mut self.copy, fit, room);
        let left = size.width - name.width - copy.width - LINK_GAPS.0 - LINK_GAPS.1;
        let left = SizeDef::fit(Size::new(left.max(0.0), size.height));
        let link = ctx.compute_size(&mut self.link, left, room);
        ctx.run_layout(&mut self.name, name);
        ctx.run_layout(&mut self.link, link);
        ctx.run_layout(&mut self.copy, copy);
        let at = |x: f64, of: Size| Point::new(x, (size.height - of.height) / 2.0);
        ctx.place_child(&mut self.name, at(0.0, name));
        let x = name.width + LINK_GAPS.0;
        ctx.place_child(&mut self.link, at(x, link));
        ctx.place_child(&mut self.copy, at(x + link.width + LINK_GAPS.1, copy));
        ctx.derive_baselines(&self.name);
    }

    fn paint(&mut self, _: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, _: &mut Painter<'_>) {}

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.name.id(), self.link.id(), self.copy.id()])
    }
}

/// The words of a program's `line` as the window shows them, on one line; a blank one is none.
fn words_of(texts: &Texts, language: &Language, line: Option<&Text>) -> String {
    let words = line.map(|line| one_line(&content::text_in(texts, language, line)));
    (words.filter(|words| !words.trim().is_empty())).unwrap_or_default()
}

/// The program's `line` laid with `gap` over it, its id kept in `kept`; with no line, its place.
fn program_line(
    (texts, language): (&Texts, &Language),
    (line, gap): (Option<&Text>, f64),
    kept: &mut Option<WidgetId>,
) -> NewWidget<dyn Widget> {
    let line = NewWidget::new(Line::new(words_of(texts, language, line), gap));
    *kept = Some(line.id());
    line.erased()
}

/// `words` on one line, for the title: each run of line breaks and tabs is one space.
fn one_line(words: &str) -> String {
    let breaks = |c: char| matches!(c, '\t'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let mut line = String::with_capacity(words.len());
    let mut after = false;
    for c in words.chars() {
        let broken = breaks(c);
        if !broken {
            line.push(c);
        } else if !after {
            line.push(' ');
        }
        after = broken;
    }
    line
}

/// How many bytes of `new` stand after the caret, where a text was put into `old`: what the two
/// have in common at the end, nothing where all of `old` stands before it.
fn after_caret(old: &str, new: &str) -> usize {
    if new.starts_with(old) {
        return 0;
    }
    let pairs = old.chars().rev().zip(new.chars().rev());
    let same = pairs.take_while(|(old, new)| old == new);
    same.map(|(c, _)| c.len_utf8()).sum()
}

fn say(texts: &Texts, language: &Language, id: &str, args: &[(&'static str, String)]) -> String {
    (texts.get(language, &TextKey::message(id), args)).unwrap_or_default()
}

/// A wrapping label of `color`; of the text's own color, the theme's, which a disabled control
/// dims (a color set on the label would win over it).
fn label(text: String, color: Color) -> NewWidget<Label> {
    let text = Label::new(text)
        .with_style(StyleProperty::FontSize(TEXT_SIZE))
        .with_style(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
    let label = NewWidget::new(text).with_props(LineBreaking::WordWrap);
    match color == TEXT_COLOR {
        true => label,
        false => label.with_props(ContentColor::new(color)),
    }
}

/// A button of `text`; not `enabled`, disabled on the panel's ground, as the checkboxes
/// (`content::checkbox`).
fn button(text: String, enabled: bool) -> NewWidget<Button> {
    let text = Label::new(text).with_style(StyleProperty::FontSize(TEXT_SIZE));
    let button = Button::new(NewWidget::new(text));
    match enabled {
        true => NewWidget::new(button),
        false => NewWidget::new(button)
            .disabled(true)
            .with_props(Background::Color(ZYNC_800)),
    }
}

fn edit(field: &str, value: Value) -> Invocation {
    let mut settings = serde_json::Map::new();
    settings.insert(field.to_string(), value);
    Invocation {
        id: REPORT_EDIT.as_str().to_string(),
        settings: Value::Object(settings),
    }
}

fn bare(id: &str) -> Invocation {
    Invocation::bare(id)
}

/// The draft's kind as the choice's index.
fn kind_index(kind: ReportKind) -> usize {
    KINDS.iter().position(|(k, _)| *k == kind).unwrap_or(0)
}

/// The choice of the type in `language`, `chosen` marked; its segments' ids.
fn choice(texts: &Texts, language: &Language, chosen: ReportKind) -> (Choice, Vec<WidgetId>) {
    let options: Vec<String> = (KINDS.iter())
        .map(|(_, id)| say(texts, language, id, &[]))
        .collect();
    let name = say(texts, language, "report-type", &[]);
    Choice::new(&name, &options, Some(kind_index(chosen)))
}

/// A row: its name in the names' column, then its content taking the rest.
fn row(name: NewWidget<Label>, content: NewWidget<impl Widget + ?Sized>) -> NewWidget<Flex> {
    let name = SizedBox::new(name).width(NAMES.px());
    let row = Flex::row()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .with_fixed(NewWidget::new(name))
        .with(content, 1.0);
    NewWidget::new(row)
}

/// A button of `text` added to `row`, bound to `run`.
fn add_button(
    row: Flex,
    (text, enabled): (String, bool),
    run: Bound,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> Flex {
    let button = button(text, enabled);
    bound.push((button.id(), run));
    row.with_fixed(button)
}

/// A line of `words`, then the link to `address`, bound to it.
fn linked(
    words: String,
    address: String,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let link = NewWidget::new(about_window::Link::new(&address, address.clone()));
    bound.push((link.id(), Bound::Browse(address)));
    let line = Flex::row()
        .with_fixed(label(words, SECONDARY))
        .with_fixed_spacer(4.px())
        .with_fixed(link);
    NewWidget::new(line).erased()
}

/// The window's root at its first model, in the interface's language. Made at `now`, it asks
/// its repaint (`fronted`).
pub(crate) fn root(model: &Model, texts: &Texts, now: Instant) -> (NewWidget<Root>, State) {
    let language = model.language.clone();
    let names = NAME_IDS.map(|id| say(texts, &language, id, &[]));
    let [_, title_said, description_said] = names.clone();
    let [type_name, title_name, description_name] = names.map(|name| label(name, SECONDARY));
    let (kinds, ids) = choice(texts, &language, model.kind);
    let kind = NewWidget::new(SizedBox::new(NewWidget::new(kinds))).with_tag(KIND);
    let style = StyleProperty::FontSize(TEXT_SIZE);
    let title = TextEdit::new(&model.title)
        .named(&title_said)
        .with_style(style.clone());
    let title = NewWidget::new(title).with_tag(TITLE_AREA);
    let title_id = title.id();
    let title = TextBox::new(title).boxed().with_tag(TITLE);
    let description = TextEdit::new(&model.description)
        .named(&description_said)
        .with_style(style)
        .with_word_wrap(true)
        .with_insert_newline(InsertNewline::OnEnter);
    let description = NewWidget::new(description).with_tag(DESCRIPTION_AREA);
    let description_id = description.id();
    let description = TextBox::new(description)
        .boxed()
        .with_tag(DESCRIPTION_FIELD);
    let description =
        NewWidget::new(Scroll::new(description).of_field()).with_tag(DESCRIPTION_SCROLL);
    let description = SizedBox::new(description).height(DESCRIPTION.px());
    let lower = NewWidget::new(Flex::column().cross_axis_alignment(CrossAxisAlignment::Stretch))
        .with_tag(LOWER)
        .with_props(Gap::ZERO);
    let body = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_fixed(row(type_name.with_tag(NAME_TAGS[0]), kind))
        .with_fixed_spacer(GAP.px())
        .with_fixed(row(
            title_name.with_tag(NAME_TAGS[1]),
            Held::new(title, title_id),
        ))
        .with_fixed_spacer(GAP.px())
        .with_fixed(row(
            description_name.with_tag(NAME_TAGS[2]),
            Held::new(NewWidget::new(description), description_id),
        ))
        .with_fixed_spacer(GAP.px())
        .with_fixed(lower);
    let body = NewWidget::new(body).with_props((padding(MARGIN, GAP), Gap::ZERO));
    let body = NewWidget::new(Scroll::new(body).at_most(SIZE.0)).with_tag(ROOT);
    let footer = NewWidget::new(Flex::column().cross_axis_alignment(CrossAxisAlignment::Stretch))
        .with_tag(FOOTER)
        .with_props((padding(0.0, MARGIN), Gap::ZERO));
    let footer = SizedBox::new(footer).width(SIZE.0.px());
    let root = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .with(body, 1.0)
        .with_fixed(NewWidget::new(footer));
    let mut state = State {
        language,
        shown: None,
        kinds: ids,
        title: title_id,
        description: description_id,
        bound: Vec::new(),
        kept: Kept::default(),
        file: None,
        thumbnail: None,
        last: Cell::new(None),
        asked: Cell::new(false),
        back: None,
        retaken: false,
        repaint: None,
    };
    fronted(&mut state, now);
    let root = NewWidget::new(root).with_props(Gap::ZERO);
    (NewWidget::new(SizedBox::new(root)), state)
}

/// The window's margin at the sides, `top` above and `bottom` below.
fn padding(top: f64, bottom: f64) -> Padding {
    Padding {
        top: top.px(),
        bottom: bottom.px(),
        left: MARGIN.px(),
        right: MARGIN.px(),
    }
}

/// The thumbnail of the report's snapshot as the window shows it: straight-alpha RGBA.
pub(crate) fn thumbnail(width: u32, height: u32, rgba: Vec<u8>) -> ImageData {
    ImageData {
        data: Blob::from(rgba),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width,
        height,
    }
}

/// What the window shows now: the draft, the reported window's file (its size read when its
/// path is not `known`'s), the service, the page (the application's `site` when the session
/// names none), whether View `pastes` pictures here, and `thumbnail`, the snapshot's.
pub(crate) fn model(
    session: &Session,
    known: &mut Option<(PathBuf, u64)>,
    (site, pastes): (Option<&'static str>, bool),
    thumbnail: Option<&ImageData>,
) -> Model {
    let draft = session.report_draft();
    let file = match session.report_file() {
        ReportFile::NoWindow | ReportFile::NoDocument => File::None,
        ReportFile::Host => File::Host,
        ReportFile::Path(path) => {
            let size = match known {
                Some((known, size)) if *known == path => *size,
                _ => std::fs::metadata(&path).map_or(0, |meta| meta.len()),
            };
            let name = path.file_name().unwrap_or_default();
            let name = name.to_string_lossy().into_owned();
            *known = Some((path, size));
            File::Disk { name, size }
        }
    };
    Model {
        kind: draft.kind,
        title: draft.title.clone(),
        description: draft.description.clone(),
        busy: draft.busy(),
        window: !matches!(session.report_file(), ReportFile::NoWindow),
        snapshot: draft.snapshot,
        shot: draft.shot.is_some(),
        thumbnail: thumbnail.map(|thumbnail| thumbnail.data.id()),
        file,
        attach: draft.attach,
        pictures: (draft.pictures.iter())
            .map(|picture| (picture.name.clone(), picture.bytes.len() as u64))
            .collect(),
        pastes,
        refusal: draft.refusal.clone(),
        service: session.report_service().is_some(),
        page: session.report_page().or(site).unwrap_or_default(),
        state: draft.state.clone(),
        pdf: draft.pdf.clone(),
        late: draft.late.clone(),
        saved: draft.saved.clone(),
        taken: draft.taken(),
        lines: session.report_lines(),
        language: session.language(),
    }
}

/// The window refreshed from the session (`model`, then `show`): the run it asks, if any.
pub(crate) fn refresh(
    tree: &mut impl Tree,
    state: &mut State,
    (session, here): (&Session, (Option<&'static str>, bool)),
    thumbnail: Option<&ImageData>,
    texts: &Texts,
) -> Option<Invocation> {
    let model = model(session, &mut state.file, here, thumbnail);
    show(tree, state, model, thumbnail, texts)
}

/// The window shown as `model`, with `thumbnail`: its texts at a change of language, the type
/// and the words when the draft's differ, the rows under them when anything shown changed.
/// After the clearing (Sent with the PDF settled) a new snapshot is asked once: the run it
/// gives back.
pub(crate) fn show(
    tree: &mut impl Tree,
    state: &mut State,
    model: Model,
    thumbnail: Option<&ImageData>,
    texts: &Texts,
) -> Option<Invocation> {
    state.thumbnail = thumbnail.cloned();
    let language = model.language.clone();
    if state.language != language {
        for (tag, id) in NAME_TAGS.into_iter().zip(NAME_IDS) {
            let text = say(texts, &language, id, &[]);
            tree.edit(tag, |mut name| Label::set_text(&mut name, text));
        }
        for (tag, id) in [TITLE_AREA, DESCRIPTION_AREA]
            .into_iter()
            .zip(&NAME_IDS[1..])
        {
            let text = say(texts, &language, id, &[]);
            tree.edit(tag, |mut area| TextEdit::set_name(&mut area, &text));
        }
        let (kinds, ids) = choice(texts, &language, model.kind);
        tree.edit(KIND, |mut kind| {
            SizedBox::set_child(&mut kind, NewWidget::new(kinds));
        });
        state.kinds = ids;
        state.language = language.clone();
        state.shown = None;
    }
    let shown = state.shown.as_ref();
    if shown.is_none_or(|shown| shown.kind != model.kind) {
        let chosen = Some(kind_index(model.kind));
        tree.edit(KIND, |mut kind| {
            if let Some(mut choice) = SizedBox::child_mut(&mut kind) {
                Choice::set_chosen(&mut choice.downcast::<Choice>(), chosen);
            }
        });
    }
    for (tag, words, titles) in [
        (TITLE, &model.title, true),
        (DESCRIPTION_FIELD, &model.description, false),
    ] {
        tree.edit(tag, |mut input| {
            input.ctx.set_disabled(model.busy);
            let mut area = TextBox::text_mut(&mut input);
            let typed = area.widget.text();
            if typed != *words {
                TextEdit::reset_text(&mut area, words);
                // The title pasted in lines, now in one: the caret stays after what was pasted.
                let old = (state.shown.as_ref()).map_or("", |shown| shown.title.as_str());
                if titles && one_line(&typed) == *words {
                    let at = words.len().saturating_sub(after_caret(old, &typed));
                    TextEdit::select_byte_range(&mut area, at, at);
                }
            }
        });
    }
    tree.edit(KIND, |mut kind| kind.ctx.set_disabled(model.busy));
    let shown = state.shown.as_ref().filter(|shown| **shown != model);
    if shown.is_some_and(|shown| programs_alone(shown, &model)) {
        in_place(tree, state, &model, texts);
    } else if state.shown.as_ref() != Some(&model) {
        let mut bound = Vec::new();
        let mut kept = Kept::default();
        let thumbnail = state.thumbnail.as_ref();
        let (rows, footer) = lower(&model, thumbnail, texts, (&mut bound, &mut kept));
        for (tag, rows) in [(LOWER, rows), (FOOTER, footer)] {
            tree.edit(tag, |mut column| {
                Flex::clear(&mut column);
                for row in rows {
                    Flex::add_fixed(&mut column, row);
                }
            });
        }
        state.bound = bound;
        state.kept = kept;
    }
    // The form came back after a report was sent: the caret is in Title again.
    if cleared(&model) && state.shown.as_ref().is_some_and(|shown| !cleared(shown)) {
        caret(tree, state);
    }
    let cleared = cleared(&model);
    let sent = state.asked.take() || state.shown.as_ref().is_some_and(|shown| shown.busy);
    if sent && !cleared && !model.busy {
        state.back = Some(state.last.get().unwrap_or(state.description));
    }
    let retake = cleared && !model.shot && model.snapshot && model.window && !state.retaken;
    state.retaken = (state.retaken || retake) && !model.shot;
    state.shown = Some(model);
    retake.then(|| bare(REPORT_RETAKE.as_str()))
}

/// The number and the link of the report `model` shows, where it is the browser's.
fn report_link(model: &mut Model) -> Option<(u64, &mut String)> {
    match (&mut model.state, &mut model.late) {
        (
            problem::State::Sent {
                number,
                link,
                opens: true,
            },
            _,
        ) => Some((*number, link)),
        (_, Some(late)) if late.opens => Some((late.number, &mut late.link)),
        _ => None,
    }
}

/// Whether `new` differs from `old` by the program's values alone: its lines, and the address in
/// the link's place of the same report. They come at any moment, so they make no control anew: a
/// press or the focus on one would be lost.
fn programs_alone(old: &Model, new: &Model) -> bool {
    let mut old = old.clone();
    let mut new = new.clone();
    old.lines.clone_from(&new.lines);
    if let (Some((was, link)), Some((is, address))) = (report_link(&mut old), report_link(&mut new))
        && was == is
    {
        link.clone_from(address);
    }
    old == new
}

/// The program's values of `model` put into the widgets that show them ([`Kept`]).
fn in_place(tree: &mut impl Tree, state: &mut State, model: &Model, texts: &Texts) {
    let Kept {
        before,
        after,
        link,
    } = state.kept;
    for (id, line) in [(before, &model.lines.before), (after, &model.lines.after)] {
        if let Some(id) = id {
            let words = words_of(texts, &model.language, line.as_ref());
            tree.edit_id(id, |mut line| Line::set(&mut line.downcast(), words));
        }
    }
    let mut model = model.clone();
    if let (Some((link, copy)), Some((_, address))) = (link, report_link(&mut model)) {
        tree.edit_id(link, |mut link| {
            Link::set(&mut link.downcast(), address.clone(), address.clone());
        });
        for (id, bound) in &mut state.bound {
            match bound {
                Bound::Report(old) if *id == link => old.clone_from(address),
                Bound::Copy(old) if *id == copy => old.clone_from(address),
                _ => {}
            }
        }
    }
}

/// Whether the draft was cleared for the next report: sent, with its PDF settled.
fn cleared(model: &Model) -> bool {
    matches!(model.state, problem::State::Sent { .. }) && !model.busy
}

/// The caret in Title at the end of its words, nothing selected, so that a key or a paste adds to
/// them: at the window's opening and where the form comes back.
pub(crate) fn caret(tree: &mut impl Tree, state: &State) {
    if tree.focus_text(state.title) {
        // The words set again leave the caret at their end, nothing selected.
        tree.edit(TITLE_AREA, |mut area| {
            let words = area.widget.text();
            TextEdit::reset_text(&mut area, &words);
        });
    }
}

/// After a sending that failed, was refused or was stopped, the caret back in the field it was in, at its place
/// there; at the end of the description if it was in none. The fields are closed while it goes on.
pub(crate) fn back(root: &mut RenderRoot, state: &mut State) {
    if let Some(field) = state.back.take() {
        let _ = root.focus_on(Some(field));
        if state.last.get().is_none() {
            root.edit_widget_with_tag(DESCRIPTION_AREA, |mut area| {
                let end = area.widget.text().len();
                TextEdit::select_byte_range(&mut area, end, end);
            });
        }
    }
}

/// The row of a report's private link: the browser's when it `opens`, else plain text, and Copy
/// Link.
fn status(
    (link, opens): (&String, bool),
    texts: &Texts,
    language: &Language,
    (bound, kept): (&mut Vec<(WidgetId, Bound)>, &mut Kept),
) -> NewWidget<dyn Widget> {
    let say = |id: &str| say(texts, language, id, &[]);
    let name = label(say("report-status"), TEXT_COLOR);
    let copy = button(say("report-copy-link"), true);
    bound.push((copy.id(), Bound::Copy(link.clone())));
    if !opens {
        kept.link = None;
        let status = Flex::row()
            .with_fixed(name)
            .with_fixed_spacer(4.px())
            .with(label(link.clone(), TEXT_COLOR), 1.0)
            .with_fixed(copy);
        return NewWidget::new(status).erased();
    }
    let shown = Link::new(link.clone(), link.clone()).with_size(TEXT_SIZE);
    // As the About window's link has it.
    let shown = NewWidget::new(shown).with_props(Padding::from_vh(2.px(), 5.px()));
    bound.push((shown.id(), Bound::Report(link.clone())));
    kept.link = Some((shown.id(), copy.id()));
    let status = Status {
        name: name.to_pod(),
        link: shown.to_pod(),
        copy: copy.to_pod(),
    };
    NewWidget::new(status).erased()
}

/// The rows of a column of the window.
type Rows = Vec<NewWidget<dyn Widget>>;

/// The rows under the texts and those of the footer, made for `model`; each control's binding
/// into `bound`, the ids of what the program's values change into `kept`.
fn lower(
    model: &Model,
    thumbnail: Option<&ImageData>,
    texts: &Texts,
    (bound, kept): (&mut Vec<(WidgetId, Bound)>, &mut Kept),
) -> (Rows, Rows) {
    let language = &model.language;
    let say = |id: &str, args: &[(&'static str, String)]| say(texts, language, id, args);
    let size = |bytes: u64| content::text_in(texts, language, &units::file_size(bytes));
    let stopping = model.state == problem::State::Stopping;
    let sending = stopping || model.state == problem::State::Sending;
    let open = !model.busy && !sending;
    let mut rows: Vec<NewWidget<dyn Widget>> = Vec::new();

    // The snapshot: its checkbox, the thumbnail either way, Retake.
    let check = content::checkbox(
        model.snapshot,
        label(say("report-snapshot", &[]), TEXT_COLOR),
        model.window && open,
    );
    let mut toggles = vec![(check.id(), Bound::Toggle("snapshot"))];
    let mut left = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .with_fixed(check);
    if !model.window {
        left = left.with_fixed(label(say("report-no-window", &[]), SECONDARY));
    }
    let picture: NewWidget<dyn Widget> = match thumbnail.filter(|_| model.shot) {
        Some(data) => {
            let high = THUMBNAIL * f64::from(data.height) / f64::from(data.width.max(1));
            let image = Image::new(data.clone()).with_alt_text(say("report-snapshot", &[]));
            let image = SizedBox::new(NewWidget::new(image));
            NewWidget::new(image.width(THUMBNAIL.px()).height(high.px())).erased()
        }
        None => NewWidget::new(SizedBox::empty().width(THUMBNAIL.px()).height(1.px())).erased(),
    };
    let shot = Flex::row()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .with(NewWidget::new(left).with_props(Gap::new(4.px())), 1.0)
        .with_fixed(picture)
        .with_fixed_spacer(GAP.px());
    let shot = add_button(
        shot,
        (say("report-retake", &[]), model.window && open),
        Bound::Run(bare(REPORT_RETAKE.as_str())),
        bound,
    );
    rows.push(NewWidget::new(shot).erased());
    rows.push(NewWidget::new(SizedBox::empty().height(GAP.px())).erased());

    // The PDF and its note.
    let (text, usable) = match &model.file {
        File::None => (say("report-pdf-none", &[]), false),
        File::Host => (say("report-pdf-host", &[]), false),
        File::Disk { name, size: bytes } if model.service && *bytes > PDF_MOST => {
            (say("report-pdf-large", &[("name", name.clone())]), false)
        }
        File::Disk { name, size: bytes } => (
            say(
                "report-pdf",
                &[("name", name.clone()), ("size", size(*bytes))],
            ),
            true,
        ),
    };
    let check = content::checkbox(model.attach, label(text, TEXT_COLOR), usable && open);
    toggles.push((check.id(), Bound::Toggle("attach")));
    bound.extend(toggles);
    rows.push(NewWidget::new(Flex::row().with_fixed(check)).erased());
    let note = label(say("report-pdf-note", &[]), SECONDARY);
    let note = NewWidget::new(Flex::row().with_fixed_spacer(24.px()).with(note, 1.0));
    rows.push(note.erased());
    rows.push(NewWidget::new(SizedBox::empty().height(GAP.px())).erased());

    // The pictures, each with its remove; under them Add Pictures… and Paste Picture, for beside the
    // list the two leave no room for a name.
    let mut list = Flex::column().cross_axis_alignment(CrossAxisAlignment::Start);
    if model.pictures.is_empty() {
        list = list.with_fixed(label(say("report-pictures-none", &[]), TEXT_COLOR));
    }
    for (n, (name, bytes)) in model.pictures.iter().enumerate() {
        let text = say(
            "report-picture",
            &[("name", name.clone()), ("size", size(*bytes))],
        );
        let line = Flex::row().with(label(text, TEXT_COLOR), 1.0);
        let line = add_button(
            line.with_fixed_spacer(8.px()),
            (say("report-remove", &[]), open),
            Bound::Run(edit("drop", json!(n + 1))),
            bound,
        );
        list = list.with_fixed(NewWidget::new(line));
    }
    let more = open && model.pictures.len() < limits::PICTURES;
    let mut buttons = add_button(
        Flex::row(),
        (say("report-add-pictures", &[]), more),
        Bound::Run(bare(REPORT_PICTURE.as_str())),
        bound,
    );
    if model.pastes {
        buttons = add_button(
            buttons.with_fixed_spacer(8.px()),
            (say("report-paste-picture", &[]), more),
            Bound::Run(bare(REPORT_PASTE.as_str())),
            bound,
        );
    }
    let pictures = Flex::column()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .with_fixed(NewWidget::new(list))
        .with_fixed(NewWidget::new(buttons));
    let name = label(say("report-pictures", &[]), SECONDARY);
    rows.push(row(name, NewWidget::new(pictures)).erased());
    rows.push(NewWidget::new(SizedBox::empty().height(GAP.px())).erased());

    // What else goes, the privacy page, the upload line. A sent report's lines come over them, in
    // sight at once in the window as it opens: the line of what goes is long.
    let over = rows.len();
    let mut told: Rows = Vec::new();
    rows.push(linked(
        say("report-privacy", &[]),
        PRIVACY.to_string(),
        bound,
    ));
    // With a service, only once a Send failed or the zip is saved.
    let by_hand =
        matches!(model.state, problem::State::Failed(_)) || matches!(model.saved, Some(Ok(_)));
    let upload = ((!model.service || by_hand) && !model.page.is_empty())
        .then(|| linked(say("report-upload", &[]), model.page.to_string(), bound));
    // The lines of a saving and of a sending under way or failed are not scrolled: they stand
    // in the footer, in sight wherever the rows stand. A sent report's stay in the rows.
    let mut lines: Rows = Vec::new();
    match upload {
        Some(upload) if by_hand => {
            lines.push(upload);
            lines.push(NewWidget::new(SizedBox::empty().height(GAP.px())).erased());
        }
        upload => rows.extend(upload),
    }
    // The long line last: the short links over it stay in sight.
    rows.push(label(say("report-note", &[]), SECONDARY).erased());
    rows.push(NewWidget::new(SizedBox::empty().height(GAP.px())).erased());

    // The report Stop came too late for stays in sight whatever comes after it.
    if let Some(late) = &model.late {
        let line = say(
            "report-sent-stopped",
            &[("number", late.number.to_string())],
        );
        lines.push(label(line, TEXT_COLOR).erased());
        let after = (model.lines.after.as_ref(), 0.0);
        lines.push(program_line((texts, language), after, &mut kept.after));
        let link = (&late.link, late.opens);
        lines.push(status(link, texts, language, (bound, kept)));
        if model.pdf == Pdf::Canceled {
            lines.push(label(say("report-pdf-canceled", &[]), TEXT_COLOR).erased());
        }
    }

    // The state's lines.
    let reason = |error: &Error| texts.error(language, error);
    // The report has its number: only its PDF is left to send, and no zip takes its place.
    let pdf_reason = |error: &Error| match error.code {
        "report.network" => say("report-pdf-network", &error.args),
        _ => reason(error),
    };
    match &model.state {
        problem::State::Idle => {}
        problem::State::Sending => {
            lines.push(label(say("report-sending", &[]), TEXT_COLOR).erased());
        }
        problem::State::Stopping => {
            lines.push(label(say("report-stopping", &[]), TEXT_COLOR).erased());
        }
        problem::State::Failed(error) => {
            // Whether an unanswered report was sent nobody knows.
            let line = match error.code {
                "report.unanswered" => reason(error),
                _ => say("report-failed", &[("reason", reason(error))]),
            };
            lines.push(label(line, TEXT_COLOR).erased());
        }
        problem::State::Sent {
            number,
            link,
            opens,
        } => {
            let line = say("report-sent", &[("number", number.to_string())]);
            told.push(label(line, TEXT_COLOR).erased());
            let after = (model.lines.after.as_ref(), 0.0);
            told.push(program_line((texts, language), after, &mut kept.after));
            told.push(status((link, *opens), texts, language, (bound, kept)));
            let (line, buttons): (Option<String>, Vec<(&str, &str)>) = match &model.pdf {
                Pdf::None => (None, Vec::new()),
                Pdf::Uploading { part, parts } => {
                    let args = [("part", part.to_string()), ("parts", parts.to_string())];
                    let line = say("report-pdf-uploading", &args);
                    (Some(line), vec![("report-stop", REPORT_STOP.as_str())])
                }
                Pdf::Interrupted {
                    received,
                    parts,
                    error,
                } => {
                    let part = (received + 1).min(*parts);
                    let args = [
                        ("part", part.to_string()),
                        ("parts", parts.to_string()),
                        ("reason", pdf_reason(error)),
                    ];
                    let line = say("report-pdf-interrupted", &args);
                    let buttons = vec![
                        ("report-resume", REPORT_SEND.as_str()),
                        ("report-cancel", REPORT_STOP.as_str()),
                    ];
                    (Some(line), buttons)
                }
                Pdf::Received => (Some(say("report-pdf-received", &[])), Vec::new()),
                Pdf::Canceled => (Some(say("report-pdf-canceled", &[])), Vec::new()),
                Pdf::Failed(error) => {
                    let line = say("report-pdf-failed", &[("reason", pdf_reason(error))]);
                    (Some(line), Vec::new())
                }
            };
            if let Some(line) = line {
                let mut pdf = Flex::row().with(label(line, TEXT_COLOR), 1.0);
                for (text, command) in buttons {
                    pdf = add_button(
                        pdf.with_fixed_spacer(8.px()),
                        (say(text, &[]), true),
                        Bound::Run(bare(command)),
                        bound,
                    );
                }
                told.push(NewWidget::new(pdf).erased());
            }
        }
    }

    if !told.is_empty() {
        told.push(NewWidget::new(SizedBox::empty().height(GAP.px())).erased());
        rows.splice(over..over, told);
    }

    // The last save, under the state's line: it says nothing of the sending. A refusal of a picture
    // stands in its place, so that the footer grows no higher.
    match (&model.refusal, &model.saved) {
        (Some(error), _) | (None, Some(Err(error))) => {
            lines.push(label(reason(error), TEXT_COLOR).erased());
        }
        (None, Some(Ok(name))) => {
            lines.push(label(say("save-done", &[("name", name.clone())]), TEXT_COLOR).erased());
            if let (true, File::Disk { name, .. }) = (model.attach, &model.file) {
                let line = say("report-saved-pdf", &[("name", name.clone())]);
                lines.push(label(line, TEXT_COLOR).erased());
            }
        }
        (None, None) => {}
    }

    // The footer: the state's lines, the terms of sending until the report is sent,
    // the buttons.
    let mut footer = lines;
    if !footer.is_empty() {
        footer.push(NewWidget::new(SizedBox::empty().height(GAP.px())).erased());
    }
    if !matches!(model.state, problem::State::Sent { .. }) {
        let line = SizedBox::empty().height(1.px());
        let line = NewWidget::new(line).with_props(Background::Color(HAIRLINE));
        footer.push(line.erased());
        footer.push(NewWidget::new(SizedBox::empty().height(GAP.px())).erased());
        footer.push(label(say("report-terms-rights", &[]), SECONDARY).erased());
        footer.push(NewWidget::new(SizedBox::empty().height(PARAGRAPHS.px())).erased());
        footer.push(label(say("report-terms-data", &[]), SECONDARY).erased());
        // The program's word before a sending: only where there is one to come, by the service,
        // of a draft it has not already.
        if model.service && !model.taken {
            let before = (model.lines.before.as_ref(), GAP);
            footer.push(program_line((texts, language), before, &mut kept.before));
        }
        footer.push(NewWidget::new(SizedBox::empty().height(GAP.px())).erased());
    }

    // Save Zip… and Send, or Stop while sending; a stop asked already cannot be asked again.
    let words = !model.title.trim().is_empty() && !model.description.trim().is_empty();
    let mut buttons = Flex::row();
    buttons = match (model.service && !words && !sending).then(|| say("report-needed", &[])) {
        Some(needed) => buttons.with(label(needed, SECONDARY), 1.0),
        None => buttons.with_spacer(1.0),
    };
    buttons = add_button(
        buttons,
        (say("report-save", &[]), !sending),
        Bound::Run(bare(REPORT_SAVE.as_str())),
        bound,
    );
    if model.service {
        let (text, command, enabled) = if sending && !stopping {
            ("report-stop", REPORT_STOP.as_str(), true)
        } else {
            let enabled = words && open && !model.taken;
            ("report-send", REPORT_SEND.as_str(), enabled)
        };
        buttons = add_button(
            buttons.with_fixed_spacer(GAP.px()),
            (say(text, &[]), enabled),
            Bound::Run(bare(command)),
            bound,
        );
    }
    footer.push(NewWidget::new(buttons).erased());
    (rows, footer)
}

/// The window made, focused or fronted at `now`: one repaint asked `EVERY` later (as the About
/// window's).
pub(crate) fn fronted(state: &mut State, now: Instant) {
    state.repaint = Some(now + EVERY);
}

/// The window's repaint asked once it is due at `now` (`fronted`).
pub(crate) fn repaint(tree: &mut impl Tree, state: &mut State, now: Instant) {
    if state.repaint.is_some_and(|at| at <= now) {
        state.repaint = None;
        tree.edit(ROOT, |mut root| root.ctx.request_render());
    }
}

/// When the window asks a round with no event of its own: its repaint (`fronted`).
pub(crate) fn wake(state: &State) -> Option<Instant> {
    state.repaint
}

/// The window's title in `language`.
pub(crate) fn title(texts: &Texts, language: &Language) -> String {
    say(texts, language, "report-window-title", &[])
}

/// A control's action: the type's segments, the texts' edits and the checkboxes run
/// `report.edit`; a button its command, its link or its copy; Escape in a text closes the
/// window.
pub(crate) fn act(state: &State, (widget, action): (WidgetId, &ErasedAction)) -> Option<Asked> {
    if let Some(Came(field)) = action.downcast_ref::<Came>() {
        state.last.set(Some(*field));
        return None;
    }
    if let Some(text) = action.downcast_ref::<TextAction>() {
        let field = match widget {
            id if id == state.title => "title",
            id if id == state.description => "description",
            _ => return None,
        };
        return match text {
            TextAction::Changed(words) if field == "title" => {
                Some(Asked::Run(edit(field, json!(one_line(words)))))
            }
            TextAction::Changed(words) => Some(Asked::Run(edit(field, json!(words)))),
            TextAction::Entered(_) => None,
            // The text area's Escape (its third action, named in Masonry's spelling).
            _ => Some(Asked::Close),
        };
    }
    let chosen = state.kinds.iter().zip(KINDS).find(|(id, _)| **id == widget);
    if let Some((_, (kind, _))) = chosen {
        return action
            .is::<ButtonPress>()
            .then(|| Asked::Run(edit("kind", json!(kind))));
    }
    let bound = state.bound.iter().find(|(id, _)| *id == widget);
    match (bound.map(|(_, bound)| bound), action) {
        (Some(Bound::Toggle(field)), action) => {
            let on = action.downcast_ref::<CheckboxToggled>()?.0;
            Some(Asked::Run(edit(field, json!(on))))
        }
        (Some(bound), action) if action.is::<ButtonPress>() => match bound {
            Bound::Run(run) => {
                state.asked.set(run.id == REPORT_SEND.as_str());
                Some(Asked::Run(run.clone()))
            }
            Bound::Browse(address) => Some(Asked::Browse {
                address: address.clone(),
                error: crate::app::not_browsed(address),
            }),
            Bound::Report(address) => Some(Asked::Browse {
                address: address.clone(),
                error: Error::new("browser.report"),
            }),
            Bound::Copy(text) => Some(Asked::Copy(text.clone())),
            Bound::Toggle(_) => None,
        },
        _ => None,
    }
}

/// What `report.json` says of the program as the About window knows it: the version
/// with the build's number and the commit's 12 digits, or with the commit git told, the system
/// and its version, then the architecture.
pub(crate) fn facts(about: &crate::about_window::About) -> (String, String) {
    let version = match &about.build {
        Some(build) => {
            let commit: String = build.commit.chars().take(12).collect();
            format!("{} ({}, {commit})", about.version, build.number)
        }
        None => match &about.source {
            Some(source) => format!("{} ({source})", about.version),
            None => about.version.clone(),
        },
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };
    (
        version,
        format!("{}, {arch}", crate::platform::system::name()),
    )
}

#[cfg(test)]
mod tests {
    use crate::widgets::elided::Elided;
    use std::time::Instant;

    use ifpdf_view_commands::problem::listener::{Lines, Listener};
    use ifpdf_view_commands::problem::{Late, Pdf, ReportKind, State as Sending};
    use ifpdf_view_commands::{
        Error, Invocation, Language, Layout, Registrar, Session, Text, Texts, ViewExtension,
    };
    use masonry::accesskit::{Action, ActionRequest, TreeId};
    use masonry::core::keyboard::{Code, Key, KeyState, NamedKey};
    use masonry::core::{
        FromDynWidget, KeyboardEvent, Modifiers, PointerButton, TextEvent, Widget, WidgetId,
        WidgetMut, WidgetRef, WidgetTag,
    };
    use masonry::kurbo::{Rect, Vec2};
    use masonry::peniko::ImageData;
    use masonry::widgets::{Button, Label};
    use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};
    use serde_json::{Value, json};

    use super::{
        Asked, Bound, DESCRIPTION_AREA, DESCRIPTION_FIELD, DESCRIPTION_SCROLL, File, Line,
        MIN_SIZE, Model, NAME_IDS, ROOT, Root, SIZE, State, TITLE_AREA, act, root, show, thumbnail,
    };
    use crate::settings_window::WINDOW;
    use crate::testing::{default_property_set, texts_named};
    use crate::widgets::link::Link;
    use crate::widgets::scroll::clear_of_bar;
    use crate::widgets::text_edit::TextEdit;

    const LINK: &str = "https://report.ifpdf.app/r/1003-k7x2";
    /// A link as long as a real one, a key of 128 bits at its end.
    const LONG: &str = "https://report.ifpdf.app/r/1003-k7x2k7x2k7x2k7x2k7x2k7";

    /// A line of the program's of far over two rows.
    fn long(what: &str) -> String {
        format!("{what}: a line of the program that goes on and on. ").repeat(12)
    }

    fn plain(words: &str) -> Option<Text> {
        Some(Text::Plain(words.to_string()))
    }

    fn registrar() -> Registrar {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        registrar
    }

    /// A synthetic thumbnail: 160 × 100, a gradient from blue to orange under a white band.
    fn picture() -> ImageData {
        let (width, height) = (160u32, 100u32);
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let t = (x * 255 / (width - 1)) as u8;
                let band = (40..60).contains(&y);
                let pixel = if band {
                    [255, 255, 255, 255]
                } else {
                    [t, 96, 255 - t, 255]
                };
                rgba.extend_from_slice(&pixel);
            }
        }
        thumbnail(width, height, rgba)
    }



    fn full(language: Language, shot: &ImageData) -> Model {
        Model {
            kind: ReportKind::Bug,
            title: "Пустой список красок у файла с Pantone".to_string(),
            description: "Открыл файл, панель красок пуста, хотя в файле две плашки.".to_string(),
            busy: false,
            window: true,
            snapshot: true,
            shot: true,
            thumbnail: Some(shot.data.id()),
            file: File::Disk {
                name: "label-42.pdf".to_string(),
                size: 18_400_000,
            },
            attach: false,
            pictures: vec![
                ("detail.png".to_string(), 240_000),
                ("screen.jpg".to_string(), 1_250_000),
            ],
            pastes: true,
            refusal: None,
            service: true,
            page: "https://ifpdf.app",
            state: Sending::Idle,
            pdf: Pdf::None,
            late: None,
            saved: None,
            taken: false,
            lines: Lines::default(),
            language,
        }
    }


    fn sent(language: Language, shot: &ImageData, opens: bool) -> Model {
        Model {
            busy: true,
            attach: true,
            state: Sending::Sent {
                number: 1003,
                link: LINK.to_string(),
                opens,
            },
            pdf: Pdf::Interrupted {
                received: 1,
                parts: 3,
                error: Error::new("report.network").arg("reason", "timeout"),
            },
            ..full(language, shot)
        }
    }


    fn bare(language: Language) -> Model {
        Model {
            title: String::new(),
            description: String::new(),
            window: false,
            shot: false,
            thumbnail: None,
            file: File::None,
            pictures: Vec::new(),
            service: false,
            ..full(language, &picture())
        }
    }

    impl crate::view::Tree for TestHarness<Root> {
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
            (self.render_root().has_widget(id)).then(|| self.edit_widget_with_id(id, f))
        }

        fn focus_text(&mut self, id: WidgetId) -> bool {
            crate::view::Tree::focus_text(self.render_root(), id)
        }
    }

    struct Bench {
        harness: TestHarness<Root>,
        state: State,
    }

    /// The window shown as `model` with `shot`, at its size.
    fn bench(model: Model, shot: Option<&ImageData>) -> Bench {
        sized(model, shot, 1.0)
    }

    /// The same, the window `times` as wide.
    fn sized(model: Model, shot: Option<&ImageData>, times: f64) -> Bench {
        high(model, shot, (SIZE.0 * times, SIZE.1))
    }

    /// The same, the window of the size given.
    fn high(model: Model, shot: Option<&ImageData>, (width, height): (f64, f64)) -> Bench {
        let registrar = registrar();
        crate::content::set_language(model.language.clone());
        let texts = registrar.text_tables();
        let (root, mut state) = root(&model, texts, Instant::now());
        let mut params = TestHarnessParams::default();
        params.window_size = (width as u32, height as u32).into();
        params.background_color = WINDOW;
        params.max_screenshot_size = 96 * TestHarnessParams::KIBIBYTE;
        let mut harness = TestHarness::create_with(default_property_set(), root, params);
        let asked = show(&mut harness, &mut state, model, shot, texts);
        assert_eq!(asked, None, "no snapshot asked");
        Bench { harness, state }
    }

    /// the window in Russian, which is longer and wraps: (a) a service, a reported window
    /// with its thumbnail, the PDF row with its name and size, two pictures; (b) Sent, with the
    /// number, the link and Copy Link, the PDF stopped at part 2 of 3 with Resume and Cancel;
    /// (c) no service, no reported window, no document: the rows disabled, the upload line, no
    /// Send.
    #[test]
    fn the_report_window() {
        let shot = picture();
        let mut first = bench(full(Language::RUSSIAN, &shot), Some(&shot));
        assert_render_snapshot!(first.harness, "report_window_1_draft");
        let mut second = bench(sent(Language::RUSSIAN, &shot, true), Some(&shot));
        assert_render_snapshot!(second.harness, "report_window_2_sent");
        let mut third = bench(bare(Language::RUSSIAN), None);
        assert_render_snapshot!(third.harness, "report_window_3_bare");
        // a program's line before a sending; its line after it, and its own address.
        let model = Model {
            lines: Lines {
                before: plain(
                    "Строка программы перед отправкой отчёта, над кнопками окна. Она может занять и две строки, как эта.",
                ),
                after: None,
            },
            ..full(Language::RUSSIAN, &shot)
        };
        let mut fifth = bench(model, Some(&shot));
        assert_render_snapshot!(fifth.harness, "report_window_5_line_before");
        let model = Model {
            state: Sending::Sent {
                number: 1003,
                link: "https://ifpdf.app/r/1003".to_string(),
                opens: true,
            },
            lines: Lines {
                before: None,
                after: plain("Строка программы об отправленном отчёте."),
            },
            ..sent(Language::RUSSIAN, &shot, true)
        };
        let mut sixth = bench(model, Some(&shot));
        assert_render_snapshot!(sixth.harness, "report_window_6_line_after");
    }

    /// the window at its least size with three pictures after a sending that failed, in
    /// the longer language.
    #[test]
    fn the_report_window_at_its_least() {
        let shot = picture();
        let registrar = registrar();
        let mut bench = failed(Language::RUSSIAN, &shot, registrar.text_tables());
        assert_render_snapshot!(bench.harness, "report_window_4_least");
    }

    /// The window at its least size with the fullest draft, its sending just failed.
    fn failed(language: Language, shot: &ImageData, texts: &Texts) -> Bench {
        let failed = fullest(language, shot);
        let idle = Model {
            state: Sending::Idle,
            ..failed.clone()
        };
        let mut bench = high(idle, Some(shot), MIN_SIZE);
        let _ = show(
            &mut bench.harness,
            &mut bench.state,
            failed,
            Some(shot),
            texts,
        );
        bench
    }

    /// The full draft with three pictures and a sending that failed.
    fn fullest(language: Language, shot: &ImageData) -> Model {
        let mut model = Model {
            state: Sending::Failed(Error::new("report.network").arg("reason", "timeout")),
            ..full(language, shot)
        };
        model.pictures.push(("proof.png".to_string(), 310_000));
        model
    }

    /// Every label of the window in the order of its tree, with its box; a line of the program's
    /// whole, an empty one passed over.
    fn labels(bench: &Bench) -> Vec<(String, Rect)> {
        fn walk(widget: WidgetRef<'_, dyn Widget>, found: &mut Vec<(String, Rect)>) {
            if let Some(label) = widget.downcast::<Label>() {
                let text = label.inner().text().to_string();
                found.push((text, widget.ctx().bounding_box()));
            }
            if let Some(line) = widget.downcast::<Line>()
                && !line.inner().text.is_empty()
            {
                let text = line.inner().text.clone();
                found.push((text, widget.ctx().bounding_box()));
            }
            if let Some(link) = widget.downcast::<Link>() {
                let text = link.inner().text().to_string();
                found.push((text, widget.ctx().bounding_box()));
            }
            for child in widget.children() {
                walk(child, found);
            }
        }
        let mut found = Vec::new();
        let root = bench.harness.root_widget().id();
        walk(bench.harness.get_widget_with_id(root), &mut found);
        found
    }

    /// the terms of sending stand whole under the scrolled rows and over the buttons, read
    /// before them, at the least size with the fullest contents and in every state up to Sent, with
    /// a service and without; after it they are gone. a program's line before stands
    /// between them and the buttons where a sending may come, its line after in sight of a report
    /// Stop came too late for; both take two rows at most, so the form keeps its room.
    #[test]
    fn the_terms_stand_beside_send() {
        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        for language in [Language::ENGLISH, Language::RUSSIAN] {
            let terms = ["report-terms-rights", "report-terms-data"]
                .map(|id| super::say(texts, &language, id, &[]));
            let save = super::say(texts, &language, "report-save", &[]);
            let lines = Lines {
                before: plain(&long("Before")),
                after: plain(&long("After")),
            };
            let fullest = Model {
                lines: lines.clone(),
                ..fullest(language.clone(), &shot)
            };
            let sending = Model {
                busy: true,
                state: Sending::Sending,
                ..fullest.clone()
            };
            let by_hand = Model {
                service: false,
                ..fullest.clone()
            };
            let idle = Model {
                state: Sending::Idle,
                ..fullest.clone()
            };
            let saved = Model {
                state: Sending::Idle,
                saved: Some(Ok("report.zip".to_string())),
                ..fullest.clone()
            };
            // The fullest footer: the number of a stopped sending, its PDF canceled, the zip saved.
            let late = Model {
                attach: true,
                pdf: Pdf::Canceled,
                late: Some(Late {
                    number: 1003,
                    link: LONG.to_string(),
                    opens: true,
                }),
                ..saved.clone()
            };
            let taken = Model {
                taken: true,
                ..late.clone()
            };
            for model in [idle, fullest, sending, saved, by_hand, late, taken] {
                let state = (model.state.clone(), model.late.is_some(), model.taken);
                let before = model.service && !model.taken;
                let after = model.late.is_some();
                let bench = high(model, Some(&shot), MIN_SIZE);
                let found = labels(&bench);
                let at = |text: &String| {
                    let at = found.iter().position(|(label, _)| label == text);
                    at.unwrap_or_else(|| panic!("{state:?}: no {text}"))
                };
                let (first, second, button) = (at(&terms[0]), at(&terms[1]), at(&save));
                assert!(
                    first < second && second < button,
                    "{state:?}: the order read"
                );
                let scrolled = bench.harness.get_widget(ROOT).ctx().bounding_box();
                let boxes = [first, second, button].map(|at| found[at].1);
                for place in boxes {
                    assert!(place.y0 >= scrolled.y1, "{state:?}: {place} is scrolled");
                    assert!(place.y1 <= MIN_SIZE.1, "{state:?}: {place} is cut");
                    assert!(place.x1 <= MIN_SIZE.0, "{state:?}: {place} is cut");
                }
                assert!(boxes[0].y1 <= boxes[1].y0 && boxes[1].y1 <= boxes[2].y0);
                for (what, shown) in [("Before", before), ("After", after)] {
                    let line = found.iter().position(|(label, _)| *label == long(what));
                    assert_eq!(line.is_some(), shown, "{state:?}: {what}");
                    let Some(at) = line else { continue };
                    let place = found[at].1;
                    assert!(
                        place.y0 >= scrolled.y1 && place.y1 <= boxes[2].y0,
                        "{state:?}: {what} at {place}"
                    );
                    if what == "Before" {
                        assert!(second < at && at < button, "{state:?}: the order read");
                        assert!(place.y0 >= boxes[1].y1, "{state:?}: {place}");
                    }
                }
                let title = bench.harness.get_widget(super::TITLE).ctx().bounding_box();
                assert!(
                    scrolled.height() >= title.height(),
                    "{state:?}: {scrolled} is left for the rows"
                );
            }
            let sent = Model {
                lines,
                ..sent(language.clone(), &shot, true)
            };
            let sent = high(sent, Some(&shot), MIN_SIZE);
            let found = labels(&sent);
            assert!(
                !(found.iter()).any(|(label, _)| terms.contains(label) || *label == long("Before")),
                "sent"
            );
            assert!(found.iter().any(|(label, _)| *label == long("After")));
        }
    }

    /// the line that names all that goes stands whole at the window's least size, in both
    /// languages: wrapped within the column, with no row over its end.
    #[test]
    fn the_note_of_what_goes_stands_whole() {
        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        for language in [Language::ENGLISH, Language::RUSSIAN] {
            let note = super::say(texts, &language, "report-note", &[]);
            let bench = high(full(language, &shot), Some(&shot), MIN_SIZE);
            let found = labels(&bench);
            let (_, place) = (found.iter().find(|(label, _)| *label == note)).expect("the line");
            let title = bench.harness.get_widget(super::TITLE).id();
            let column = box_of(&bench, title).x1;
            assert!(place.x1 <= column, "{place} passes the column at {column}");
            let lines = place.height() / f64::from(super::TEXT_SIZE);
            assert!(lines > 3.0, "{place} holds {lines} lines");
            crate::testing::rows_apart(&bench.harness, super::LOWER);
        }
    }

    /// the number of a sent report, its link and its Copy Link are in sight whole in the
    /// window as it opens, with the fullest rows over them, however long the line of what goes is.
    #[test]
    fn a_sent_report_is_told_in_sight() {
        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        for language in [Language::ENGLISH, Language::RUSSIAN] {
            let bench = bench(sent(language.clone(), &shot, true), Some(&shot));
            let edge = bench.harness.get_widget(ROOT).ctx().bounding_box().y1;
            let number = [("number", "1003".to_string())];
            let line = super::say(texts, &language, "report-sent", &number);
            let copy = super::say(texts, &language, "report-copy-link", &[]);
            let found = labels(&bench);
            for text in [line, copy] {
                let place = found.iter().find(|(label, _)| *label == text);
                let (_, place) = place.unwrap_or_else(|| panic!("no {text}: {found:?}"));
                assert!(place.y1 <= edge, "{text}: {place} is under {edge}");
            }
        }
    }

    /// the line of a sending that failed and the upload line are in sight whole, in a window
    /// that saw it fail and in one opened after it; so is a picture's refusal, in the place of the
    /// last save's line. The rows stay where they were.
    #[test]
    fn a_failures_line_is_in_sight() {
        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        let error = Error::new("report.network").arg("reason", "timeout");
        let reason = texts.error(&Language::ENGLISH, &error);
        let failure = super::say(
            texts,
            &Language::ENGLISH,
            "report-failed",
            &[("reason", reason)],
        );
        let upload = super::say(texts, &Language::ENGLISH, "report-upload", &[]);
        let seen = failed(Language::ENGLISH, &shot, texts);
        let opened = high(fullest(Language::ENGLISH, &shot), Some(&shot), MIN_SIZE);
        let refusal = Error::new("report.picture").arg("reason", "none");
        let refused = texts.error(&Language::ENGLISH, &refusal);
        let model = Model {
            refusal: Some(refusal),
            saved: Some(Ok("report.zip".to_string())),
            ..fullest(Language::ENGLISH, &shot)
        };
        let pasted = high(model, Some(&shot), MIN_SIZE);
        let both = vec![&failure, &upload];
        let three = vec![&failure, &upload, &refused];
        for (bench, lines) in [(seen, both.clone()), (opened, both), (pasted, three)] {
            let edge = bench.harness.get_widget(ROOT).ctx().bounding_box().y1;
            let found = labels(&bench);
            for line in lines {
                let found = found.iter().find(|(text, _)| text == line);
                let place = found.expect("the line").1;
                assert!(
                    place.y0 >= edge && place.y1 <= MIN_SIZE.1,
                    "{line}: {place}"
                );
            }
            assert_eq!(bench.harness.get_widget(ROOT).inner().offset(), 0.0);
        }
    }

    /// A report that has its number and lost only its PDF: each reason has a sentence of its own,
    /// and none advises the zip, which is for a report that did not arrive.
    #[test]
    fn a_lost_pdf_advises_no_zip() {
        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        let reasons = [
            "proxy-password",
            "proxy",
            "proxy-later",
            "certificate",
            "timeout",
        ];
        for language in [Language::ENGLISH, Language::RUSSIAN] {
            let mut said = Vec::new();
            for reason in reasons {
                let error = Error::new("report.network").arg("reason", reason);
                let interrupted = Pdf::Interrupted {
                    received: 1,
                    parts: 3,
                    error: error.clone(),
                };
                for (id, pdf) in [
                    ("report-pdf-interrupted", interrupted),
                    ("report-pdf-failed", Pdf::Failed(error)),
                ] {
                    let args = [("part", "2"), ("parts", "3"), ("reason", "")];
                    let args = args.map(|(name, value)| (name, value.to_string()));
                    let start = super::say(texts, &language, id, &args);
                    let model = Model {
                        pdf,
                        ..sent(language.clone(), &shot, true)
                    };
                    let found = labels(&bench(model, Some(&shot)));
                    let line = found.iter().find_map(|(text, _)| text.strip_prefix(&start));
                    let why = line
                        .unwrap_or_else(|| panic!("no line {start}"))
                        .to_string();
                    assert!(!why.is_empty() && !why.contains("zip"), "{start}{why}");
                    said.push(why);
                }
            }
            // Both lines give a reason alike, and no two reasons read the same.
            assert!(said.chunks(2).all(|pair| pair[0] == pair[1]), "{said:?}");
            said.dedup();
            assert_eq!(said.len(), 5, "{said:?}");
            // The general sentence shows its reason: no other of them is told by it.
            let general = said.pop().expect("the timeout's");
            for (why, reason) in said.iter().zip(reasons) {
                assert_ne!(*why, general.replace("timeout", reason));
            }
        }
    }

    /// what the program gives comes at any moment, so it makes no control anew: the focus
    /// stays, on Send and on Copy Link, which then give the address the program put in the link's
    /// place, as the link does; the link is laid out anew. The session's lines are the model's.
    #[test]
    fn a_programs_line_makes_no_control_anew() {
        let render = std::sync::Arc::new(ifpdf_view_drawing::EngineRender);
        let mut session = Session::new(render);
        let (listener, _receiver) = Listener::new();
        listener.before(plain("Before"));
        let wake = std::sync::Arc::new(|| {});
        session.set_report_listener(Some(listener), None, wake);
        let lines = super::model(&session, &mut None, (None, true), None).lines;
        assert_eq!((lines.before, lines.after), (plain("Before"), None));

        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        let ids = |bench: &Bench| -> Vec<WidgetId> {
            bench.state.bound.iter().map(|(id, _)| *id).collect()
        };
        let reads =
            |bench: &Bench, words: &str| labels(bench).iter().any(|(label, _)| label == words);
        let idle = full(Language::ENGLISH, &shot);
        let sent = sent(Language::ENGLISH, &shot, true);
        for (model, text) in [(idle, "Send"), (sent, "Copy Link")] {
            let mut bench = bench(model.clone(), Some(&shot));
            let control = named(&bench, text);
            bench.harness.render_root().focus_on(Some(control));
            let made = ids(&bench);
            for line in [Some("One"), Some("Two"), None] {
                let lines = Lines {
                    before: line.and_then(plain),
                    after: line.and_then(plain),
                };
                let model = Model {
                    lines,
                    ..model.clone()
                };
                let Bench { harness, state } = &mut bench;
                let _ = show(harness, state, model, Some(&shot), texts);
                assert_eq!(ids(&bench), made, "{text}: {line:?}");
                assert_eq!(bench.harness.focused_widget_id(), Some(control), "{text}");
                for words in ["One", "Two"] {
                    assert_eq!(reads(&bench, words), line == Some(words), "{text}: {words}");
                }
            }
            let Sending::Sent { number, opens, .. } = model.state else {
                continue;
            };
            let (link, _) = bench.state.kept.link.expect("the link");
            let wide = box_of(&bench, link).width();
            let own = "https://ifpdf.app/r/9".to_string();
            let model = Model {
                state: Sending::Sent {
                    number,
                    link: own.clone(),
                    opens,
                },
                ..model
            };
            let Bench { harness, state } = &mut bench;
            let _ = show(harness, state, model, Some(&shot), texts);
            assert_eq!(ids(&bench), made, "another address");
            assert_eq!(bench.harness.focused_widget_id(), Some(control));
            assert!(box_of(&bench, link).width() < wide, "the shorter address");
            click(&mut bench, control);
            assert_eq!(acted(&mut bench), Some(Asked::Copy(own.clone())));
            click(&mut bench, link);
            assert_eq!(
                acted(&mut bench),
                browses(&own, Error::new("browser.report"))
            );
        }
    }

    /// in a window wider than the content a text that wraps has the room of its lines: no row
    /// lies on the next one.
    #[test]
    fn a_wide_window_keeps_the_rows_apart() {
        let shot = picture();
        let bench = sized(full(Language::ENGLISH, &shot), Some(&shot), 1.4);
        crate::testing::rows_apart(&bench.harness, super::LOWER);
    }

    /// The control whose label reads `text`: a button, a checkbox or a link of the window.
    fn named(bench: &Bench, text: &str) -> WidgetId {
        let found = bench.state.bound.iter().find(|(id, _)| {
            let widget = bench.harness.get_widget_with_id(*id);
            let mut labels = widget.children();
            labels.push(widget);
            labels.iter().any(|label| {
                (label.downcast::<Label>()).is_some_and(|label| &**label.inner().text() == text)
                    || (label.downcast::<Link>()).is_some_and(|link| link.inner().text() == text)
            })
        });
        found.unwrap_or_else(|| panic!("no control reads {text}")).0
    }

    /// A screen reader's click on `id`.
    fn click(bench: &mut Bench, id: WidgetId) {
        bench.harness.process_access_event(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: id.to_raw().into(),
            data: None,
        });
    }

    /// The actions taken to the window as the driver takes them; the last one's answer.
    fn acted(bench: &mut Bench) -> Option<Asked> {
        let mut asked = None;
        while let Some((action, widget)) = bench.harness.pop_action_erased() {
            asked = act(&bench.state, (widget, &action));
        }
        asked
    }

    fn run(id: &str, settings: Value) -> Option<Asked> {
        Some(Asked::Run(Invocation {
            id: id.to_string(),
            settings,
        }))
    }

    fn browses(address: &str, error: Error) -> Option<Asked> {
        let address = address.to_string();
        Some(Asked::Browse { address, error })
    }

    /// A press of `text`'s key with Primary, by the road of `app.rs`.
    fn chord(bench: &mut Bench, text: &str, code: Code) {
        let modifiers = if cfg!(target_os = "macos") {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        };
        let press = KeyboardEvent {
            state: KeyState::Down,
            key: Key::Character(text.into()),
            code,
            modifiers,
            ..KeyboardEvent::default()
        };
        let event = TextEvent::Keyboard(crate::testing::seen(press, &Layout::default()));
        bench.harness.process_text_event(event);
    }

    /// the window opens with the caret in Title, at the end of the words and with nothing
    /// selected, over an empty draft and a kept one; under a Russian layout Primary with A and X
    /// acts there. Defects: a paste or a first key that goes nowhere, or that erases a kept title.
    #[test]
    fn the_window_opens_in_title() {
        let shot = picture();
        for kept in ["", "Inks"] {
            let model = Model {
                title: kept.to_string(),
                ..full(Language::ENGLISH, &shot)
            };
            let mut bench = bench(model, Some(&shot));
            super::caret(bench.harness.render_root(), &bench.state);
            assert_eq!(bench.harness.focused_widget_id(), Some(bench.state.title));
            bench.harness.keyboard_type_chars("!");
            let typed = json!({ "title": format!("{kept}!") });
            assert_eq!(acted(&mut bench), run("report.edit", typed));
            chord(&mut bench, "ф", Code::KeyA);
            chord(&mut bench, "ч", Code::KeyX);
            let cut = json!({ "title": "" });
            assert_eq!(acted(&mut bench), run("report.edit", cut));
        }
    }

    /// one Tab from Title is in the description, which takes the letters typed; Shift and Tab
    /// lead back. Defect: the scroll around the field is a stop of its own, and the letters are lost.
    #[test]
    fn a_tab_from_title_is_in_the_description() {
        let mut bench = bench(bare(Language::ENGLISH), None);
        super::caret(bench.harness.render_root(), &bench.state);
        bench.harness.press_tab_key(false);
        let description = Some(bench.state.description);
        assert_eq!(bench.harness.focused_widget_id(), description);
        acted(&mut bench);
        bench.harness.keyboard_type_chars("!");
        let typed = json!({ "description": "!" });
        assert_eq!(acted(&mut bench), run("report.edit", typed));
        bench.harness.press_tab_key(true);
        assert_eq!(bench.harness.focused_widget_id(), Some(bench.state.title));
    }

    /// the form come back after a report was sent has the caret in Title again, once: a
    /// later round leaves the caret where it was put.
    #[test]
    fn a_sent_reports_form_comes_back_in_title() {
        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        let sending = Model {
            busy: true,
            state: Sending::Sending,
            ..full(Language::ENGLISH, &shot)
        };
        let mut bench = bench(sending, Some(&shot));
        let cleared = Model {
            title: String::new(),
            description: String::new(),
            busy: false,
            ..sent(Language::ENGLISH, &shot, true)
        };
        for field in [bench.state.title, bench.state.description] {
            let _ = show(
                &mut bench.harness,
                &mut bench.state,
                cleared.clone(),
                Some(&shot),
                texts,
            );
            assert_eq!(bench.harness.focused_widget_id(), Some(field));
            bench.harness.focus_on(DESCRIPTION_AREA);
        }
        for language in [Language::ENGLISH, Language::RUSSIAN] {
            let [_, title, description] = NAME_IDS.map(|id| super::say(texts, &language, id, &[]));
            let model = Model {
                language,
                ..cleared.clone()
            };
            let _ = show(
                &mut bench.harness,
                &mut bench.state,
                model,
                Some(&shot),
                texts,
            );
            assert_eq!(texts_named(&mut bench.harness), [title, description]);
        }
    }




    #[test]
    fn a_failed_sending_gives_the_caret_back() {
        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        let idle = Model {
            title: "Inks".to_string(),
            description: "None".to_string(),
            ..full(Language::ENGLISH, &shot)
        };
        let failed = Sending::Failed(Error::new("report.network"));
        let cases = [
            (
                Some(TITLE_AREA),
                vec![(true, Sending::Sending), (false, failed.clone())],
                json!({ "title": "I!nks" }),
            ),
            (
                Some(DESCRIPTION_AREA),
                vec![(true, Sending::Sending), (false, Sending::Idle)],
                json!({ "description": "N!one" }),
            ),
            (
                None,
                vec![(true, Sending::Sending), (false, failed)],
                json!({ "description": "None!" }),
            ),
            // Refused before anything connects: never busy.
            (
                Some(TITLE_AREA),
                vec![(false, Sending::Idle)],
                json!({ "title": "I!nks" }),
            ),
        ];
        for (tag, rounds, typed) in cases {
            let mut bench = bench(idle.clone(), Some(&shot));
            if let Some(tag) = tag {
                bench.harness.focus_on(tag);
                bench.harness.edit_widget(tag, |mut area| {
                    TextEdit::select_byte_range(&mut area, 1, 1);
                });
                let _ = acted(&mut bench);
            }
            let send = named(&bench, "Send");
            let place = bench.harness.get_widget_with_id(send).ctx().bounding_box();
            bench.harness.mouse_move(place.center());
            bench
                .harness
                .mouse_button_press(Some(PointerButton::Primary));
            bench
                .harness
                .mouse_button_release(Some(PointerButton::Primary));
            assert_eq!(acted(&mut bench), run("report.send", json!({})));
            for (busy, state) in rounds {
                let model = Model {
                    busy,
                    state,
                    ..idle.clone()
                };
                let Bench { harness, state } = &mut bench;
                let _ = show(harness, state, model, Some(&shot), texts);
                super::back(harness.render_root(), state);
            }
            bench.harness.keyboard_type_chars("!");
            assert_eq!(acted(&mut bench), run("report.edit", typed));
        }
    }

    /// a text pasted into the title in lines comes in as one, the caret
    /// after it; Return there still does nothing.
    #[test]
    fn a_title_is_one_line() {
        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        for (at, title) in [(4, "Inks a b c!"), (0, " a b c!Inks"), (2, "In a b c!ks")] {
            let mut model = Model {
                title: "Inks".to_string(),
                ..full(Language::ENGLISH, &shot)
            };
            let mut bench = bench(model.clone(), Some(&shot));
            bench.harness.focus_on(TITLE_AREA);
            bench.harness.edit_widget(TITLE_AREA, |mut area| {
                TextEdit::select_byte_range(&mut area, at, at);
            });
            let pasted = TextEvent::ClipboardPaste("\na\r\n\tb\u{2028}c".to_string());
            bench.harness.process_text_event(pasted);
            let line = title.replace('!', "");
            assert_eq!(
                acted(&mut bench),
                run("report.edit", json!({ "title": line }))
            );
            model.title = line;
            let _ = show(
                &mut bench.harness,
                &mut bench.state,
                model,
                Some(&shot),
                texts,
            );
            bench
                .harness
                .process_text_event(TextEvent::Keyboard(KeyboardEvent {
                    state: KeyState::Down,
                    key: Key::Named(NamedKey::Enter),
                    code: Code::Enter,
                    ..KeyboardEvent::default()
                }));
            assert_eq!(acted(&mut bench), None, "Return");
            bench.harness.keyboard_type_chars("!");
            assert_eq!(
                acted(&mut bench),
                run("report.edit", json!({ "title": title }))
            );
        }
    }

    /// each control runs its command with its settings; Send disabled without a title or a
    /// description; Escape in a text closes the window; a link the service's own origin does
    /// not name asks no browser.
    #[test]
    fn each_control_runs_its_command() {
        let shot = picture();
        let empty = Model {
            title: String::new(),
            description: String::new(),
            ..full(Language::ENGLISH, &shot)
        };
        let mut bench = bench(empty, Some(&shot));
        for (text, kind) in [
            ("Feature", "feature"),
            ("Question", "question"),
            ("Bug", "bug"),
        ] {
            let segment = bench.state.kinds[["Bug", "Feature", "Question"]
                .iter()
                .position(|name| *name == text)
                .expect("a kind")];
            let reads = (bench.harness.get_widget_with_id(segment).children())
                .iter()
                .any(|label| {
                    (label.downcast::<Elided>())
                        .is_some_and(|label| &**label.inner().text() == text)
                });
            assert!(reads, "the segment reads {text}");
            click(&mut bench, segment);
            assert_eq!(
                acted(&mut bench),
                run("report.edit", json!({ "kind": kind }))
            );
        }
        let cases = [
            (
                "Snapshot of the window",
                "report.edit",
                json!({ "snapshot": false }),
            ),
            (
                "Include the PDF: label-42.pdf, 18.4 MB",
                "report.edit",
                json!({ "attach": true }),
            ),
            ("Retake", "report.retake", json!({})),
            ("Add Pictures…", "report.picture", json!({})),
            ("Paste Picture", "report.paste", json!({})),
            ("Save Zip…", "report.save", json!({})),
        ];
        for (text, id, settings) in cases {
            let control = named(&bench, text);
            click(&mut bench, control);
            assert_eq!(acted(&mut bench), run(id, settings), "{text}");
        }
        // Each picture's Remove drops its own.
        let removes: Vec<WidgetId> = (bench.state.bound.iter())
            .filter(|(id, _)| {
                let widget = bench.harness.get_widget_with_id(*id);
                widget.downcast::<Button>().is_some()
                    && widget.children().iter().any(|label| {
                        (label.downcast::<Label>())
                            .is_some_and(|label| &**label.inner().text() == "Remove")
                    })
            })
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(removes.len(), 2);
        for (n, remove) in removes.into_iter().enumerate() {
            click(&mut bench, remove);
            assert_eq!(
                acted(&mut bench),
                run("report.edit", json!({ "drop": n + 1 }))
            );
        }
        // Send waits for the words.
        let send = named(&bench, "Send");
        assert!(bench.harness.get_widget_with_id(send).ctx().is_disabled());
        click(&mut bench, send);
        assert_eq!(acted(&mut bench), None, "a disabled Send runs nothing");
        bench.harness.focus_on(TITLE_AREA);
        bench.harness.keyboard_type_chars("Inks");
        assert_eq!(
            acted(&mut bench),
            run("report.edit", json!({ "title": "Inks" }))
        );
        bench.harness.focus_on(DESCRIPTION_AREA);
        bench.harness.keyboard_type_chars("None");
        let typed = json!({ "description": "None" });
        assert_eq!(acted(&mut bench), run("report.edit", typed));
        let registrar = registrar();
        let texts = registrar.text_tables();
        let words = Model {
            title: "Inks".to_string(),
            description: "None".to_string(),
            ..full(Language::ENGLISH, &shot)
        };
        show(
            &mut bench.harness,
            &mut bench.state,
            words,
            Some(&shot),
            texts,
        );
        let send = named(&bench, "Send");
        click(&mut bench, send);
        assert_eq!(acted(&mut bench), run("report.send", json!({})));
        // Escape in a text closes the window.
        bench.harness.focus_on(TITLE_AREA);
        bench
            .harness
            .process_text_event(TextEvent::Keyboard(KeyboardEvent {
                state: KeyState::Down,
                key: Key::Named(NamedKey::Escape),
                code: Code::Escape,
                ..KeyboardEvent::default()
            }));
        assert_eq!(acted(&mut bench), Some(Asked::Close));
        // Where View takes no picture from the clipboard there is no button for it.
        let without = Model {
            pastes: false,
            ..full(Language::ENGLISH, &shot)
        };
        let without = sized(without, Some(&shot), 1.0);
        let pastes = |(_, bound): &(WidgetId, Bound)| matches!(bound, Bound::Run(run) if run.id == "report.paste");
        assert!(!without.state.bound.iter().any(pastes));
        // While sending: Stop.
        let sending = Model {
            state: Sending::Sending,
            ..full(Language::ENGLISH, &shot)
        };
        show(
            &mut bench.harness,
            &mut bench.state,
            sending,
            Some(&shot),
            texts,
        );
        let stop = named(&bench, "Stop");
        click(&mut bench, stop);
        assert_eq!(acted(&mut bench), run("report.stop", json!({})));
        // Saved with a service: the upload line names the page.
        let saved = Model {
            saved: Some(Ok("report.zip".to_string())),
            ..full(Language::ENGLISH, &shot)
        };
        let page = saved.page;
        show(
            &mut bench.harness,
            &mut bench.state,
            saved,
            Some(&shot),
            texts,
        );
        named(&bench, page);
        // Sent, the PDF interrupted: Resume, Cancel, Copy Link, the link to the browser.
        let interrupted = sent(Language::ENGLISH, &shot, true);
        show(
            &mut bench.harness,
            &mut bench.state,
            interrupted,
            Some(&shot),
            texts,
        );
        for (text, id) in [("Resume", "report.send"), ("Cancel", "report.stop")] {
            let control = named(&bench, text);
            click(&mut bench, control);
            assert_eq!(acted(&mut bench), run(id, json!({})), "{text}");
        }
        let copy = named(&bench, "Copy Link");
        click(&mut bench, copy);
        assert_eq!(acted(&mut bench), Some(Asked::Copy(LINK.to_string())));
        let link = named(&bench, LINK);
        click(&mut bench, link);
        let report = Error::new("browser.report");
        assert_eq!(acted(&mut bench), browses(LINK, report), "no address told");
        let privacy = named(&bench, super::PRIVACY);
        click(&mut bench, privacy);
        let open = Error::new("browser.open").arg("address", super::PRIVACY);
        assert_eq!(acted(&mut bench), browses(super::PRIVACY, open));
        // A link of another origin is plain text: no browser.
        let foreign = sent(Language::ENGLISH, &shot, false);
        show(
            &mut bench.harness,
            &mut bench.state,
            foreign,
            Some(&shot),
            texts,
        );
        let browsed = (bench.state.bound.iter())
            .any(|(_, bound)| matches!(bound, Bound::Browse(at) | Bound::Report(at) if at == LINK));
        assert!(!browsed, "a link that does not open asks no browser");
    }

    /// The window of a sending stopped: while its answer is awaited no Stop and nothing to send or
    /// save; the number that came after it stays over whatever comes next, with its link, and Send
    /// waits for a change; a save's lines stand by themselves, a failed one's without "Not sent",
    /// which an unanswered report has not either.
    #[test]
    fn a_stopped_sending_keeps_its_number() {
        let shot = picture();
        let registrar = registrar();
        let texts = registrar.text_tables();
        let say = |id: &str, args: &[(&'static str, String)]| {
            super::say(texts, &Language::ENGLISH, id, args)
        };
        let full = || full(Language::ENGLISH, &shot);
        let page = full().page.to_string();
        let number = say("report-sent-stopped", &[("number", "1003".to_string())]);
        let canceled = say("report-pdf-canceled", &[]);
        let done = say("save-done", &[("name", "report.zip".to_string())]);
        let stopping = say("report-stopping", &[]);
        let refused = Error::new("report.write").arg("reason", "StorageFull");
        let unanswered = Error::new("report.unanswered").arg("reason", "500");
        let failed = |error: &Error| texts.error(&Language::ENGLISH, error);
        let late = |saved, taken| Model {
            late: Some(Late {
                number: 1003,
                link: LINK.to_string(),
                opens: true,
            }),
            pdf: Pdf::Canceled,
            saved,
            taken,
            ..full()
        };
        let saved = Some(Ok("report.zip".to_string()));
        // The model, the lines from the top down, whether Send and Save Zip… are enabled.
        let cases = [
            (
                Model {
                    busy: true,
                    state: Sending::Stopping,
                    ..full()
                },
                vec![stopping.clone()],
                (false, false),
            ),
            (
                late(None, true),
                vec![number.clone(), LINK.to_string(), canceled.clone()],
                (false, true),
            ),
            (late(None, false), vec![number.clone()], (true, true)),
            (
                Model {
                    state: Sending::Failed(unanswered.clone()),
                    ..late(saved.clone(), false)
                },
                vec![
                    page.clone(),
                    number.clone(),
                    LINK.to_string(),
                    canceled.clone(),
                    failed(&unanswered),
                    done.clone(),
                ],
                (true, true),
            ),
            (
                late(saved, true),
                vec![page.clone(), number.clone(), done.clone()],
                (false, true),
            ),
            (
                late(Some(Err(refused.clone())), true),
                vec![number.clone(), failed(&refused)],
                (false, true),
            ),
        ];
        let own = [&number, &done, &stopping, &page].map(String::clone);
        for (model, lines, (send, save)) in cases {
            let what = format!("{:?}, {:?}, {}", model.state, model.saved, model.taken);
            let bench = bench(model, Some(&shot));
            let found: Vec<String> = labels(&bench).into_iter().map(|(text, _)| text).collect();
            let places = (lines.iter()).map(|line| found.iter().position(|text| text == line));
            let places: Vec<usize> = places
                .collect::<Option<_>>()
                .unwrap_or_else(|| panic!("{what}: {lines:?} in {found:?}"));
            assert!(places.is_sorted(), "{what}: {places:?}");
            for line in own.iter().filter(|line| !lines.contains(line)) {
                assert!(!found.contains(line), "{what}: {line}");
            }
            assert!(
                !found.iter().any(|text| text.starts_with("Not sent")),
                "{what}"
            );
            assert!(!found.contains(&"Stop".to_string()), "{what}: no Stop");
            for (text, on) in [("Send", send), ("Save Zip…", save)] {
                let button = bench.harness.get_widget_with_id(named(&bench, text));
                assert_eq!(!button.ctx().is_disabled(), on, "{what}: {text}");
            }
        }
    }

    /// A window of 480 points in height with `lines` lines of description: its rows go below its edge.
    fn low(lines: usize) -> Bench {
        let shot = picture();
        let description = vec!["A line of the description"; lines].join("\n");
        let model = Model {
            description,
            ..full(Language::ENGLISH, &shot)
        };
        high(model, Some(&shot), (SIZE.0, MIN_SIZE.1))
    }

    fn box_of(bench: &Bench, id: WidgetId) -> Rect {
        bench.harness.get_widget_with_id(id).ctx().bounding_box()
    }

    /// a short description fills its box, with no bar; a long one and the window's rows end
    /// before their bars.
    #[test]
    fn nothing_lies_under_a_bar() {
        let short = low(1);
        let ids = |bench: &Bench| {
            let field = bench.harness.get_widget(DESCRIPTION_FIELD).id();
            (field, bench.harness.get_widget(DESCRIPTION_SCROLL).id())
        };
        let (field, scroll) = ids(&short);
        assert_eq!(box_of(&short, field), box_of(&short, scroll));
        let long = low(20);
        clear_of_bar(&long.harness, DESCRIPTION_SCROLL);
        clear_of_bar(&long.harness, ROOT);
        let (field, scroll) = ids(&long);
        assert_eq!(box_of(&long, scroll).height(), super::DESCRIPTION);
        assert!(box_of(&long, field).height() > super::DESCRIPTION);
    }

    /// a sent report's link and Copy Link, the row wider in Russian, stay in the column beside
    /// the window's bar. a link with no room there ends in "…", its tooltip whole, one that
    /// has it is whole; the focus on it is seen.
    #[test]
    fn a_sent_reports_row_stays_in_its_column() {
        in_its_column(LONG, true);
        in_its_column(LINK, false);
    }

    /// The row of a sent report with `link`, `cut` or whole.
    fn in_its_column(link: &str, cut: bool) {
        let shot = picture();
        let mut model = sent(Language::RUSSIAN, &shot, true);
        if let Sending::Sent { link: shown, .. } = &mut model.state {
            *shown = link.to_string();
        }
        let mut bench = high(model, Some(&shot), (SIZE.0, MIN_SIZE.1));
        clear_of_bar(&bench.harness, ROOT);
        let title = bench.harness.get_widget(super::TITLE).id();
        let column = box_of(&bench, title).x1;
        let buttons = bench.harness.get_widget(ROOT).ctx().bounding_box().y1;
        // The footer's buttons stand under the bar's box, at the window's margin.
        let scrolled =
            (bench.state.bound.iter()).filter(|(id, _)| box_of(&bench, *id).y0 < buttons);
        for (id, bound) in scrolled {
            let right = box_of(&bench, *id).x1;
            assert!(
                right <= column,
                "{bound:?} ends at {right}, the column at {column}"
            );
        }
        let (id, _) = bench.state.kept.link.expect("the link");
        {
            let widget = bench.harness.get_widget_with_id(id);
            let shown = widget.downcast::<Link>().expect("a link").inner();
            assert_eq!((shown.is_cut(), shown.tip()), (cut, link));
        }
        if !cut {
            // In sight first, so that the focus alone changes the pixels of the link's box.
            bench.harness.process_access_event(ActionRequest {
                action: Action::ScrollIntoView,
                target_tree: TreeId::ROOT,
                target_node: id.to_raw().into(),
                data: None,
            });
            let place = box_of(&bench, id);
            let pixels = |bench: &mut Bench| -> Vec<[u8; 4]> {
                let image = bench.harness.render();
                let inside = image
                    .enumerate_pixels()
                    .filter(|(x, y, _)| place.contains((f64::from(*x) + 0.5, f64::from(*y) + 0.5)));
                inside.map(|(_, _, pixel)| pixel.0).collect()
            };
            let before = pixels(&mut bench);
            bench.harness.render_root().focus_on(Some(id));
            assert!(
                before != pixels(&mut bench),
                "the focus on the link is seen"
            );
        }
    }

    /// the wheel over the description scrolls it to its end, then the window; a control below
    /// the edge comes into sight when a screen reader asks.
    #[test]
    fn the_description_scrolls_then_the_window() {
        let mut bench = low(20);
        let at = |bench: &Bench| {
            let own = bench
                .harness
                .get_widget(DESCRIPTION_SCROLL)
                .inner()
                .offset();
            (own, bench.harness.get_widget(ROOT).inner().offset())
        };
        let field = bench.harness.get_widget(DESCRIPTION_FIELD).id();
        let end = box_of(&bench, field).height() - super::DESCRIPTION;
        let scroll = bench.harness.get_widget(DESCRIPTION_SCROLL).id();
        bench.harness.mouse_move(box_of(&bench, scroll).center());
        bench.harness.mouse_wheel(Vec2::new(0.0, -10.0));
        assert_eq!(at(&bench), (10.0, 0.0));
        bench.harness.mouse_wheel(Vec2::new(0.0, -10_000.0));
        assert_eq!(at(&bench), (end, 0.0), "its end first");
        bench.harness.mouse_wheel(Vec2::new(0.0, -10.0));
        assert_eq!(at(&bench), (end, 10.0), "then the window");

        let mut bench = low(1);
        let privacy = named(&bench, super::PRIVACY);
        let edge = bench.harness.get_widget(ROOT).ctx().bounding_box().y1;
        assert!(box_of(&bench, privacy).y1 > edge, "below the edge");
        bench.harness.process_access_event(ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: privacy.to_raw().into(),
            data: None,
        });
        assert!(box_of(&bench, privacy).y1 <= edge, "in sight");
    }

    /// a letter typed past the description's lower edge scrolls the description to its
    /// line and, in a low window, the window to the description; so does the caret sent to its start,
    /// and so does the focus coming by Tab. A press scrolls nothing.
    #[test]
    fn the_caret_is_in_view() {
        use masonry::core::keyboard::NamedKey;

        use crate::widgets::scroll::Scroll;

        // The caret's line, the description's box and the window's, all in the window; the offsets.
        let stands = |bench: &Bench| {
            let area = bench.harness.get_widget(DESCRIPTION_AREA);
            let text = area.inner().text();
            let (at, size) = bench.harness.ime_rect();
            let line = (at.y, at.y + size.height);
            let own = bench.harness.get_widget(DESCRIPTION_SCROLL);
            let window = bench.harness.get_widget(ROOT);
            let boxes = [own.ctx().bounding_box(), window.ctx().bounding_box()];
            (
                text,
                line,
                boxes,
                [own.inner().offset(), window.inner().offset()],
            )
        };
        let in_view = |bench: &Bench, act: &str| {
            let (_, line, [own, window], offsets) = stands(bench);
            let (top, bottom) = line;
            assert!(
                own.y0 <= top && bottom <= own.y1,
                "{act}: {line:?} in {own:?}, {offsets:?}"
            );
            assert!(
                window.y0 <= own.y0 && own.y1 <= window.y1,
                "{act}: {own:?} in {window:?}"
            );
        };
        let mut bench = low(20);
        let away = |bench: &mut Bench| {
            bench
                .harness
                .edit_widget(ROOT, |mut scroll| Scroll::to(&mut scroll, 1e6));
            let (_, _, [own, window], _) = stands(bench);
            assert!(own.y0 < window.y0, "the description is out of view");
        };
        bench.harness.focus_on(DESCRIPTION_AREA);
        bench.harness.edit_widget(DESCRIPTION_AREA, |mut area| {
            let end = area.widget.text().len();
            TextEdit::select_byte_range(&mut area, end, end);
        });
        away(&mut bench);
        let paste = |text: &str| TextEvent::ClipboardPaste(text.to_string());
        bench.harness.process_text_event(paste("\nand on"));
        in_view(&bench, "typed at the end");
        let (text, _, _, [own, _]) = stands(&bench);
        assert!(text.ends_with("and on") && own > 0.0, "{own}");
        away(&mut bench);
        let start = KeyboardEvent {
            state: KeyState::Down,
            key: Key::Named(NamedKey::Home),
            modifiers: if cfg!(target_os = "macos") {
                Modifiers::META
            } else {
                Modifiers::CONTROL
            },
            ..KeyboardEvent::default()
        };
        bench.harness.process_text_event(TextEvent::Keyboard(start));
        in_view(&bench, "sent to the start");
        away(&mut bench);
        // As the window does where Tab brought the focus.
        let area = bench.harness.get_widget(DESCRIPTION_AREA).id();
        let shown = crate::frame::asked(Action::ScrollIntoView, area);
        bench.harness.process_access_event(shown);
        in_view(&bench, "the focus by Tab");
        let offsets = stands(&bench).3;
        let place = box_of(&bench, area).origin() + Vec2::new(40.0, 50.0);
        bench.harness.mouse_move(place);
        bench
            .harness
            .mouse_button_press(Some(masonry::core::PointerButton::Primary));
        assert_eq!(stands(&bench).3, offsets, "a press");
    }
}
