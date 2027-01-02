//! What View makes of the kinds of declared content that are its own:
//! the widgets, the texts set in place and the blank
//! of each. The builder ([`crate::builder`]) knows none of them by name and is given them ([`KINDS`]).
//!
//! View reads the builder by this module, as `crate::content`: what it hands on, and, of what asks for
//! the own kinds, the same function with View's.

use std::sync::{Arc, LazyLock};

use ifpdf_ui::given::Given;
use ifpdf_ui::look;
use ifpdf_ui::look::size::{
    BUTTON, CELL, GAP, GAP_SMALL, ICON, ICON_STEP, INDENT, TEXT_LINE, by_text, middle,
};
use ifpdf_view_commands::{
    BrailleCell, COPY_ICON, CanvasKey, CellLook, CommandId, Content, INK_PICKER, Icon, Invocation,
    Language, MARK_PICKER, NAVIGATOR, NEXT_ICON, Navigator, Own, PAGE_GO, PREVIOUS_ICON,
    SUBSTRATE_PICKER, SettingNote, Shapes, Text, TextKey, Texts, Thumbnails, ViewKind, ZOOM_IN,
    ZOOM_IN_ICON, ZOOM_OUT, ZOOM_OUT_ICON, zoom_place_name,
};
use masonry::core::{NewWidget, Widget, WidgetId, WidgetMut};
use masonry::kurbo::Axis;
use masonry::layout::AsUnit;
use masonry::properties::types::{CrossAxisAlignment, MainAxisAlignment};
use masonry::properties::{ContentColor, Gap};
use masonry::widgets::{Flex, SizedBox};

use crate::builder;
pub(crate) use crate::builder::*;
use crate::canvas::CanvasView;
use crate::shell::Input;
use crate::shown::{self, Shows};
use crate::widgets::choice::Fill;
use crate::widgets::detail::Lines;
use crate::widgets::elided::Elided;
use crate::widgets::icon::{IconButton, Keys};
use crate::widgets::line::Line;
use crate::widgets::list_row::ListRow;
use crate::widgets::mark::KindMark;
use crate::widgets::navigator::NavigatorView;
use crate::widgets::places::{Places, TurnButtons};
use crate::widgets::rows::Made;
use crate::widgets::ruler::Ruler;
use crate::widgets::slider::Slider;
use crate::widgets::strip::Strip;
use crate::widgets::swatch::Swatch;
use crate::widgets::thumbnails::Grid;
use crate::widgets::values::Meter;

/// The signs on the buttons beside the zoom's slider.
const MINUS: Icon = Icon("M6 12H18");
const PLUS: Icon = Icon("M6 12H18M12 6V18");

/// View's own kinds, for the builder.
pub(crate) static KINDS: Kinds = Kinds {
    build: build_own,
    shows: shows_own,
    show: show_own,
    blank: blank_own,
    said: picker_said,
};

/// [`builder::build`](crate::builder::build) with View's kinds.
pub(crate) fn build(
    texts: &Texts,
    content: &Content,
    row: bool,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    builder::build(texts, &KINDS, content, row, bound)
}

/// [`builder::build_listed`](crate::builder::build_listed) with View's kinds.
pub(crate) fn build_listed(
    texts: &Texts,
    item: &Content,
    details: &Arc<Lines>,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    builder::build_listed(texts, &KINDS, item, details, bound)
}

/// [`builder::build_in_panel`](crate::builder::build_in_panel) with View's kinds.
pub(crate) fn build_in_panel(
    texts: &Texts,
    content: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    builder::build_in_panel(texts, &KINDS, content, bound)
}

/// [`builder::build_in_settings`](crate::builder::build_in_settings) with View's kinds.
pub(crate) fn build_in_settings(
    texts: &Texts,
    row: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    builder::build_in_settings(texts, &KINDS, row, bound)
}

/// [`builder::long_row`](crate::builder::long_row) with View's kinds.
pub(crate) fn long_row(
    texts: &Texts,
    index: u32,
    made: &Made,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    builder::long_row(texts, &KINDS, index, made, bound)
}

/// [`builder::short`](crate::builder::short) with View's kinds.
pub(crate) fn short(
    texts: &Texts,
    content: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> Option<NewWidget<dyn Widget>> {
    builder::short(texts, &KINDS, content, bound)
}

/// [`builder::bar_item`](crate::builder::bar_item) with View's kinds.
pub(crate) fn bar_item(
    texts: &Texts,
    item: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    builder::bar_item(texts, &KINDS, item, bound)
}

/// [`builder::status_item`](crate::builder::status_item) with View's kinds.
pub(crate) fn status_item(
    texts: &Texts,
    item: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    builder::status_item(texts, &KINDS, item, bound)
}

/// [`shown::shows`] with View's kinds.
pub(crate) fn shows(texts: &Texts, item: &Content, out: &mut Vec<Shows>) {
    shown::shows(texts, &KINDS, item, out);
}

/// [`shown::show`] with View's kinds.
pub(crate) fn show(widget: WidgetMut<'_, dyn Widget>, now: Shows) {
    shown::show(widget, &KINDS, now);
}

/// [`shown::blank`] with View's kinds.
pub(crate) fn blank(item: &Content) -> Content {
    shown::blank(&KINDS, item)
}

/// Sets the interface's language for the widgets built from now on.
pub(crate) fn set_language(language: Language) {
    // The page is of a crate below and takes it from here.
    ifpdf_page::words::set_language(language.clone());
    builder::set_language(language);
}

/// What a screen reader is told of a color whose press `run` is: that it opens the color picker, where it
/// does.
pub(crate) fn picker_said(texts: &Texts, run: &Invocation) -> Option<String> {
    let opens = [INK_PICKER, SUBSTRATE_PICKER, MARK_PICKER].contains(&&*run.id);
    opens.then(|| text(texts, &Text::Key(TextKey::message("picker-opens"))))
}

/// The name's column and the icon's of a row of the wheel.
const WHEEL_LABEL: f64 = by_text(150.0);
const WHEEL_ICON: f64 = 48.0;

/// A row of the mouse's wheel: its name, the icon of the note in the first row, then the
/// segments over the rest of the width, the last of them over what the others leave, so that those
/// the rows share stand in the same columns.
pub(crate) fn build_wheel_row(
    texts: &Texts,
    row: &Content,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let Content::Setting {
        label,
        control,
        note,
    } = row
    else {
        return build_in_settings(texts, row, bound);
    };
    let Content::Choice {
        label: named,
        options,
        chosen,
    } = control.as_ref()
    else {
        return build_in_settings(texts, row, bound);
    };
    let said = note.as_ref().map(|note| text(texts, note.text()));
    let segments = choice(texts, named, (options, *chosen), (Fill::Last, said), bound);
    let icon = match note {
        Some(SettingNote::About(about)) => {
            let icon = explain(texts, about);
            bound.push((icon.id(), Bound::Explain));
            let line = Flex::row()
                .main_axis_alignment(MainAxisAlignment::Center)
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .with_fixed(icon);
            SizedBox::new(NewWidget::new(line))
        }
        _ => SizedBox::empty(),
    };
    let line = Line::new()
        .close()
        .column(
            setting_label(texts, label, middle(CELL, TEXT_LINE)),
            WHEEL_LABEL,
        )
        .rigid(NewWidget::new(icon.width(WHEEL_ICON.px())))
        .rest(segments);
    NewWidget::new(line).erased()
}

/// What a widget of View's own runs ([`Bound::Own`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ViewBound {
    /// The cross of the strip that tells of the document's file.
    CloseNotice,
    /// The cross of the strip that tells of a profile that is not the file's.
    CloseProfile,
    /// The color picker's input.
    Picker,
    /// A value of the meter's area, its texts set in place; runs nothing.
    Meter,
    /// The navigator's picture or its slider, set in place: the shell turns its act
    /// into a command on the view as it is.
    Navigate,
    /// The pages in small, set in place: a press on one runs this with its number at
    /// `page`.
    Thumbnails(Invocation),
    /// An extension's canvas, by its place, its ratio and name set in place: what it runs is its own.
    Canvas(CanvasKey),
}

impl ViewBound {
    /// Of a widget's binding, where it is one of View's own.
    pub(crate) fn of(bound: &Bound) -> Option<&ViewBound> {
        match bound {
            Bound::Own { of, .. } => of.of(),
            _ => None,
        }
    }

    /// Whether `bound` is an extension's canvas.
    pub(crate) fn is_canvas(bound: &Bound) -> bool {
        matches!(ViewBound::of(bound), Some(ViewBound::Canvas(_)))
    }

    /// Whether `bound` is the grid of the pages in small.
    pub(crate) fn is_grid(bound: &Bound) -> bool {
        matches!(ViewBound::of(bound), Some(ViewBound::Thumbnails(_)))
    }
}

impl From<ViewBound> for Bound {
    fn from(own: ViewBound) -> Bound {
        let (name, in_place, acts) = match &own {
            ViewBound::CloseNotice => ("notice", false, false),
            ViewBound::CloseProfile => ("profile notice", false, false),
            ViewBound::Picker => ("picker", false, false),
            ViewBound::Meter => ("meter", true, false),
            ViewBound::Navigate => ("navigator", true, true),
            ViewBound::Thumbnails(_) => ("thumbnails", true, true),
            ViewBound::Canvas(_) => ("canvas", true, true),
        };
        let (runs, blank) = match &own {
            // Of a page's cell its number is what goes in. The grid moves with the blanks over it: no
            // change that it is to make up for.
            ViewBound::Thumbnails(run) => (
                Some((run.clone(), "page")),
                Some(Close(|mut grid| Grid::settle(&mut grid.downcast()))),
            ),
            _ => (None, None),
        };
        Bound::Own {
            of: Given::new(own),
            name,
            runs,
            in_place,
            acts,
            blank,
        }
    }
}

impl From<Clicked> for Input {
    fn from(clicked: Clicked) -> Input {
        match clicked {
            Clicked::Run(run) => Input::Run(run),
            Clicked::Again { run, fold, even } => Input::Again { run, fold, even },
        }
    }
}

/// The widget of a kind of View's own, each widget of it that acts bound by its id to what it runs; of
/// a kind View does not know, nothing.
fn build_own(
    texts: &Texts,
    own: &Own,
    bound: &mut Vec<(WidgetId, Bound)>,
) -> NewWidget<dyn Widget> {
    let Some(kind) = ViewKind::of(own) else {
        return NewWidget::new(SizedBox::empty()).erased();
    };
    match kind {
        ViewKind::Navigator(page) => {
            let name = text(texts, &Text::Key(TextKey::panel_title(NAVIGATOR)));
            let page = NewWidget::new(NavigatorView::new(page.clone(), name));
            bound.push((page.id(), ViewBound::Navigate.into()));
            page.erased()
        }
        ViewKind::Thumbnails(pages) => {
            // The name around the number: the grid says it of a page as its cell is made.
            const NUMBER: &str = "\u{fffc}";
            let name = Text::Message {
                key: TextKey::message("panel-pages-page"),
                args: vec![("n", NUMBER.to_string())],
            };
            let name = text(texts, &name);
            let (before, after) = name.split_once(NUMBER).unwrap_or((&name, ""));
            let name = [before, after].map(str::to_string);
            let tip = pages.signs.as_ref().map(|signs| text(texts, &signs.tip));
            let grid = NewWidget::new(Grid::new(pages.clone(), tip, name));
            let run = Invocation::bare(PAGE_GO.as_str());
            bound.push((grid.id(), ViewBound::Thumbnails(run).into()));
            grid.erased()
        }
        ViewKind::ZoomRow { at, text: zoom } => {
            let mut button = |id: CommandId, icon, keys| {
                let name = text(texts, &Text::Key(TextKey::command_title(id)));
                let button = IconButton::new(icon, &name, false, BUTTON, ICON_STEP).keys(keys);
                let button = NewWidget::new(button);
                bound.push((button.id(), Bound::Run(Invocation::bare(id.as_str()))));
                button
            };
            let minus = button(ZOOM_OUT, MINUS, Keys::Stop);
            let plus = button(ZOOM_IN, PLUS, Keys::Arrows);
            let stops = vec![minus.id(), plus.id()];
            let percent = text(texts, zoom);
            let name = text(texts, &Text::Key(TextKey::message("frame-zoom")));
            let slider = Slider::new(*at, name.clone(), percent.clone());
            let slider = NewWidget::new(slider);
            bound.push((slider.id(), ViewBound::Navigate.into()));
            let label = NewWidget::new(Elided::told(percent).open().ended());
            bound.push((label.id(), Bound::Note));
            let row = Line::new()
                .gap(GAP_SMALL)
                .rigid(minus)
                .rest(slider)
                .rigid(plus);
            let row = NewWidget::new(row.column(label, PERCENT));
            let row = NewWidget::new(Strip::new(row, Axis::Horizontal, stops, name));
            NewWidget::new(SizedBox::new(row).height(BUTTON.px())).erased()
        }
        ViewKind::Canvas(shown) => {
            let canvas = NewWidget::new(CanvasView::new(shown, text(texts, &shown.name)));
            bound.push((canvas.id(), ViewBound::Canvas(shown.key).into()));
            canvas.erased()
        }
        ViewKind::Meter { text: shown, area } => {
            let area = area.as_ref().map(|area| text(texts, area));
            let meter = NewWidget::new(Meter::new(text(texts, shown), area));
            bound.push((meter.id(), ViewBound::Meter.into()));
            meter.erased()
        }
        ViewKind::Ruler {
            length,
            room,
            caption,
        } => {
            let caption = NewWidget::new(
                Elided::told(text(texts, caption))
                    .open()
                    .color(SETTING_NOTE),
            );
            let ruler = Ruler::new(*length, SETTING_VALUES, *room, caption);
            NewWidget::new(ruler).erased()
        }
        ViewKind::Braille { label, cells } => {
            let letters = cells.iter().map(|cell| {
                let color = match cell.look {
                    CellLook::Letter => look::color::LABEL,
                    CellLook::Sign => SECONDARY,
                    CellLook::Unknown | CellLook::Unsure => WRONG,
                };
                NewWidget::new(look::label(cell.under.clone())).with_props(ContentColor::new(color))
            });
            let wrong =
                |cell: &BrailleCell| matches!(cell.look, CellLook::Unknown | CellLook::Unsure);
            let dots = (cells.iter())
                .map(|cell| (cell.dots, wrong(cell), cell.framed))
                .collect();
            let line = crate::widgets::braille::BrailleLine::new(
                text(texts, label),
                dots,
                letters.collect(),
                look::color::LABEL,
                WRONG,
            );
            NewWidget::new(line).erased()
        }
        ViewKind::Places {
            depth,
            turn,
            zoom,
            near,
            right,
            copy,
        } => {
            let right = right.iter().map(|button| low(texts, button, bound));
            let right = right.collect();
            let mut press = |icon: Icon, name: &str, run: &Invocation| {
                let name = text(texts, &Text::Key(TextKey::message(name)));
                let button = IconButton::new(icon, &name, false, BUTTON, ICON).keys(Keys::Stop);
                let button = NewWidget::new(button);
                bound.push((button.id(), Bound::Run(run.clone())));
                button
            };
            let turn = turn.as_ref().map(|turn| TurnButtons {
                previous: press(PREVIOUS_ICON, "place-previous", &turn.previous),
                count: NewWidget::new(Elided::new(text(texts, &turn.note())).color(SECONDARY)),
                widest: turn.widest().iter().map(|note| text(texts, note)).collect(),
                next: press(NEXT_ICON, "place-next", &turn.next),
            });
            let icon = if *near { ZOOM_OUT_ICON } else { ZOOM_IN_ICON };
            let zoom = press(icon, zoom_place_name(*near), zoom);
            let copy = (copy.as_ref()).map(|run| press(COPY_ICON, "place-copy", run));
            let indent = INDENT * f64::from(*depth);
            NewWidget::new(Places::new(indent, turn, zoom, right, copy)).erased()
        }
        ViewKind::KindMark { kind, tooltip } => {
            NewWidget::new(KindMark::new(*kind, text(texts, tooltip))).erased()
        }
        ViewKind::SubstrateRow {
            colors,
            label,
            tooltip,
            run,
        } => {
            let label = text(texts, label);
            let square = Swatch::named(&label, colors, Keys::Stop);
            let square = NewWidget::new(square.opening(picker_said(texts, run)));
            bound.push((square.id(), Bound::Swatch(run.clone())));
            // The row's tooltip is its name's: the toolkit never asks the row.
            let tip = Some(text(texts, tooltip));
            // The eye's room empty and the gap after it: the swatch stands where an ink row's does.
            let said = said_of(tip.as_deref(), Some(&label));
            let (named, name) = swatch(square, label, GAP, tip);
            let line = Flex::row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .with_fixed_spacer((BUTTON + GAP_SMALL).px())
                .with(named, 1.0);
            let row = ListRow::new(
                NewWidget::new(line).with_props(Gap::ZERO).erased(),
                false,
                false,
                true,
                said,
            );
            let row = NewWidget::new(row.named(vec![name]));
            bound.push((
                row.id(),
                Bound::Row {
                    run: None,
                    context: None,
                    hover: None,
                    tree: None,
                    eye: None,
                    fold: None,
                    under: false,
                },
            ));
            row.erased()
        }
    }
}

/// What of View's own kinds is set in place ([`Shows::Own`]).
#[derive(Debug, PartialEq)]
enum ViewShows {
    /// A meter's percent and covered area.
    Meter(String, Option<String>),
    Navigator(Navigator),
    /// The pages in small, with the tooltip of the signs at the one shown.
    Thumbnails(Thumbnails, Option<String>),
    /// The ratio and the name of an extension's canvas.
    Canvas(f64, String),
}

impl From<ViewShows> for Shows {
    fn from(own: ViewShows) -> Shows {
        Shows::Own(Given::new(own))
    }
}

/// Sets in place what [`shows_own`] tells.
fn show_own(mut widget: WidgetMut<'_, dyn Widget>, now: &Given) {
    match now.of::<ViewShows>() {
        Some(ViewShows::Meter(text, area)) => {
            Meter::set(&mut widget.downcast::<Meter>(), text.clone(), area.clone());
        }
        Some(ViewShows::Navigator(now)) => {
            NavigatorView::set(&mut widget.downcast::<NavigatorView>(), now.clone());
        }
        Some(ViewShows::Thumbnails(now, tip)) => {
            Grid::set(&mut widget.downcast::<Grid>(), now.clone(), tip.clone());
        }
        Some(ViewShows::Canvas(ratio, name)) => {
            CanvasView::set(&mut widget.downcast::<CanvasView>(), *ratio, name.clone());
        }
        None => {}
    }
}

/// What `own` shows that is set in place ([`crate::shown::shows`]), in the order its widgets are made.
fn shows_own(texts: &Texts, own: &Own, out: &mut Vec<Shows>) {
    match ViewKind::of(own) {
        Some(ViewKind::Meter { text: shown, area }) => out.push(
            ViewShows::Meter(
                text(texts, shown),
                area.as_ref().map(|area| text(texts, area)),
            )
            .into(),
        ),
        Some(ViewKind::Navigator(page)) => out.push(ViewShows::Navigator(page.clone()).into()),
        Some(ViewKind::Thumbnails(pages)) => {
            let tip = pages.signs.as_ref();
            let tip = tip.map(|signs| text(texts, &signs.tip));
            out.push(ViewShows::Thumbnails(pages.clone(), tip).into());
        }
        Some(ViewKind::ZoomRow { at, text: zoom }) => {
            let zoom = text(texts, zoom);
            out.push(Shows::Slider(*at, zoom.clone()));
            out.push(Shows::Note(zoom));
        }
        Some(ViewKind::Canvas(shown)) => {
            let name = text(texts, &shown.name);
            out.push(ViewShows::Canvas(shown.ratio, name).into());
        }
        Some(
            ViewKind::Places { .. }
            | ViewKind::Ruler { .. }
            | ViewKind::Braille { .. }
            | ViewKind::KindMark { .. }
            | ViewKind::SubstrateRow { .. },
        )
        | None => {}
    }
}

/// `own` with what is set in place blanked ([`crate::shown::blank`]).
fn blank_own(own: &Own) -> Own {
    let none = || Text::Plain(String::new());
    let Some(kind) = ViewKind::of(own) else {
        return own.clone();
    };
    let mut kind = kind.clone();
    match &mut kind {
        ViewKind::Meter { text, area } => {
            *text = none();
            if let Some(area) = area {
                *area = none();
            }
        }
        ViewKind::Navigator(page) => *page = Navigator::default(),
        // Another document's pages are another grid; the shapes are compared by pointer.
        ViewKind::Thumbnails(pages) => {
            static NONE: LazyLock<Arc<Shapes>> = LazyLock::new(|| Arc::new(Shapes(Vec::new())));
            pages.shapes = Arc::clone(&NONE);
            (pages.size, pages.page, pages.signs) = (0.0, 0, None);
            pages.pictures.clear();
        }
        ViewKind::ZoomRow { at, text } => (*at, *text) = (0.0, none()),
        // Its place is what its widget is.
        ViewKind::Canvas(shown) => (shown.ratio, shown.name) = (0.0, none()),
        ViewKind::Places { .. }
        | ViewKind::Ruler { .. }
        | ViewKind::Braille { .. }
        | ViewKind::KindMark { .. }
        | ViewKind::SubstrateRow { .. } => {}
    }
    Own::new(kind, own.stands())
}

#[cfg(test)]
mod tests {
    use ifpdf_view_commands::{
        Content, Icon, Invocation, Language, Registrar, Text, TextKey, ViewExtension, angle_text,
    };
    use ifpdf_view_extension::Level;
    use masonry::core::{NewWidget, PointerButton};
    use masonry::widgets::Align;
    use masonry_testing::TestHarness;

    use super::{build, degrees};
    use crate::testing::default_property_set;
    use crate::widgets::icon::Pressed;

    /// a shown and a hidden thing have one frame in one place, the eye only of the shown one
    /// in it; a row with no eye has no frame; the empty cell takes a click as the full one.
    #[test]
    fn a_hidden_thing_has_an_empty_cell() {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let plain = |text: &str| Text::Plain(text.to_string());
        // The row's first 24 × 24, the frame apart from the 16 × 16 in it; whether a click presses.
        let cell = |first: Content| {
            let row = Content::Row {
                items: vec![first, Content::Label(plain("Cyan"))],
                selected: false,
                dimmed: false,
                tooltip: None,
                run: None,
                context: None,
                tree: None,
                hover: None,
                stop: None,
            };
            let row = build(registrar.text_tables(), &row, false, &mut Vec::new());
            let row = NewWidget::new(Align::left(row));
            let theme = default_property_set();
            let mut harness = TestHarness::create_with_size(theme, row, (100, 24));
            let picture = harness.render();
            let places = (0..24).flat_map(|y| (0..24).map(move |x| (x, y)));
            let (inside, frame): (Vec<_>, Vec<_>) =
                places.partition(|(x, y)| (4..20).contains(x) && (4..20).contains(y));
            let pixels = |places: Vec<(u32, u32)>| -> Vec<[u8; 4]> {
                (places.iter().map(|&(x, y)| picture.get_pixel(x, y).0)).collect()
            };
            let (frame, inside) = (pixels(frame), pixels(inside));
            harness.mouse_move((12.0, 12.0));
            harness.mouse_button_press(Some(PointerButton::Primary));
            harness.mouse_button_release(Some(PointerButton::Primary));
            let actions = std::iter::from_fn(|| harness.pop_action_erased());
            let pressed = actions.filter(|(action, _)| action.is::<Pressed>()).count();
            (frame, inside, pressed)
        };
        let eye = |on: bool| Content::Eye {
            label: plain("Cyan"),
            on,
            run: Invocation {
                id: "test.count".to_string(),
                settings: serde_json::json!({}),
            },
            enabled: true,
        };
        let (shown, hidden) = (cell(eye(true)), cell(eye(false)));
        let none = cell(Content::Mark {
            icon: Icon::NONE,
            label: plain(""),
            level: Level::Note,
        });
        assert_eq!(shown.0, hidden.0, "one frame");
        assert_ne!(hidden.0, none.0, "no frame where there is no eye");
        let ground = none.0[0];
        assert!(none.0.iter().chain(&none.1).all(|pixel| *pixel == ground));
        assert_eq!(hidden.1, none.1, "nothing in the frame");
        assert_ne!(shown.1, hidden.1, "the eye in it");
        assert_eq!([shown.2, hidden.2, none.2], [1, 1, 0], "the presses");
    }

    /// the field of degrees reads back the text it shows of an angle, in both languages.
    #[test]
    fn an_angle_shown_is_read_back() {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let key = TextKey::message("number-degrees");
        for language in [Language::ENGLISH, Language::RUSSIAN] {
            for angle in [-179.99, -32.96, 0.0, 32.96, 180.0] {
                let value = [("value", angle_text(angle, false))];
                let shown = registrar.text_tables().get(&language, &key, &value);
                let shown = shown.expect("a text");
                assert_eq!(degrees(&shown), Some(angle), "{shown}");
            }
        }
    }
}
