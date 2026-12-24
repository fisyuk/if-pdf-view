//! The Help window: back and forward, the search field and `EN | RU`
//! on top; the contents on the left; the page on the right, in a scroll. One per application:
//! `WindowRequest::Help` makes it or brings it forward, then opens its page. The page's blocks
//! come from the help's model (`ifpdf_view_help::Help::page`); a picture is drawn from its scene
//! by the window's own thread (`help_pictures`), a placeholder of its size standing in meanwhile.
//! Its language is its own: the interface's when it opens, then its `EN | RU`'s, for
//! its life, saved nowhere.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ifpdf_view_commands::{
    HELP_TEXT, HELP_TEXT_SIZE, HelpTextStep, Icon, Invocation, Language, Offer, Platform,
    Registrar, Session, TextKey, Texts, chord_text,
};
use ifpdf_view_help::{Block, Context, Help, Page, Span as Run};
use masonry::accesskit::{self, Node, NodeId, Role};
use masonry::core::{
    AccessCtx, BrushIndex, ChildrenIds, ErasedAction, EventCtx, LayoutCtx, MeasureCtx, NewWidget,
    PaintCtx, PointerButtonEvent, PointerEvent, PropertiesMut, PropertiesRef, RegisterCtx,
    StyleProperty, StyleSet, Widget, WidgetId, WidgetMut, WidgetPod, WidgetTag, render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Circle, Point, Rect, Size, Stroke};
use masonry::layout::{AsUnit, LenReq, Length, SizeDef};
use masonry::parley::{
    Cluster, FontContext, FontWeight, Layout, LayoutContext, LineHeight, OverflowWrap,
};
use masonry::peniko::{Brush, Color, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use masonry::properties::{ContentColor, Padding};
use masonry::theme::{self, TEXT_COLOR};
use masonry::widgets::{Button, ButtonPress, Label, TextAction, TextArea, TextInput};
use masonry::{TextAlign, TextAlignOptions};
use tracing::{Span, trace_span};

use crate::content::SECONDARY;
use crate::help_pictures::{Asked, Cache, Runner};
use crate::scene::Picture;
use crate::settings_window::WINDOW;
use crate::view::Tree;
use crate::widgets::icon::{CURRENT, IconButton, Pressed};
use crate::widgets::scroll::Scroll;
use crate::widgets::tip::Side;

/// The window's first size and its least.
pub(crate) const SIZE: (f64, f64) = (1000.0, 700.0);
pub(crate) const MIN_SIZE: (f64, f64) = (720.0, 480.0);

/// The bar on top, its buttons, the gaps between them, the search field's widest.
const BAR: f64 = 44.0;
const BUTTON: f64 = 28.0;
const GAP: f64 = 8.0;
const SEARCH: f64 = 320.0;
/// The gap between the buttons of a pair: smaller and larger, EN and RU.
const PAIR: f64 = 2.0;
/// The buttons of the text's size: their icons' side, a letter A with a minus and with a plus.
const ICON: f64 = 20.0;
const SMALLER_ICON: Icon = Icon("M3 20L9 5L15 20M5 15H13M16 8H22");
const LARGER_ICON: Icon = Icon("M3 20L9 5L15 20M5 15H13M16 8H22M19 5V11");
/// The contents' column at the text's usual size; [`column`] at any.
const CONTENTS: f64 = 240.0;
/// The margin inside the contents and the page; a level of the contents; a list's indent.
const MARGIN: f64 = 20.0;
const LEVEL: f64 = 14.0;
const INDENT: f64 = 22.0;
/// A note's and a current line's padding; a table cell's.
const PAD: f64 = 6.0;
const CELL: (f64, f64) = (8.0, 5.0);
/// The texts' sizes at 100 %: the page's title, a heading, the rest.
const TITLE_SIZE: f32 = 22.0;
const HEADING_SIZE: f32 = 16.0;
const TEXT_SIZE: f32 = 13.0;
const BADGE_SIZE: f32 = 11.0;
/// The line height of the page's texts, of their size (report 1018). The contents, the bar and a
/// callout's number keep the toolkit's.
const PAGE_LINE: f32 = 1.5;
/// A callout's badge: its radius, its white line.
const BADGE: f64 = 10.0;
const BADGE_LINE: f64 = 1.5;
/// The height of a picture that will not draw.
const UNAVAILABLE: f64 = 80.0;
/// How often the window asks a round while a picture draws.
const POLL: Duration = Duration::from_millis(100);

/// The links' blue (the About window's); the dividers' and a note's ground.
const LINK: Color = Color::from_rgb8(0x8f, 0xb4, 0xf0);
const DIVIDER: Color = Color::from_rgb8(0x3c, 0x3c, 0x3c);
const NOTE: Color = Color::from_rgb8(0x33, 0x39, 0x42);
const FRAME: Color = Color::from_rgb8(0x55, 0x55, 0x55);

/// The texts' brushes, by index: text, link, secondary, the badges' white.
const TEXT_BRUSH: usize = 0;
const LINK_BRUSH: usize = 1;
const SECONDARY_BRUSH: usize = 2;
const WHITE_BRUSH: usize = 3;

pub(crate) const ROOT: WidgetTag<HelpRoot> = WidgetTag::named("help root");
const PAGE: WidgetTag<Sheet> = WidgetTag::named("help page");
const PAGE_SCROLL: WidgetTag<Scroll<Sheet>> = WidgetTag::named("help page scroll");
const CONTENTS_SHEET: WidgetTag<Sheet> = WidgetTag::named("help contents");
const CONTENTS_SCROLL: WidgetTag<Scroll<Sheet>> = WidgetTag::named("help contents scroll");
const BACK: WidgetTag<Button> = WidgetTag::named("help back");
const FORWARD: WidgetTag<Button> = WidgetTag::named("help forward");
const SMALLER: WidgetTag<IconButton> = WidgetTag::named("help text smaller");
const LARGER: WidgetTag<IconButton> = WidgetTag::named("help text larger");
const ENGLISH: WidgetTag<Button> = WidgetTag::named("help english");
const RUSSIAN: WidgetTag<Button> = WidgetTag::named("help russian");
const SEARCH_FIELD: WidgetTag<TextInput> = WidgetTag::named("help search");

/// The width of the contents' column in a window `width` wide, its texts `size` times the usual:
/// wider with them, at most a third of the window.
fn column(size: f64, width: f64) -> f64 {
    let wide = (CONTENTS * (1.0 + (size - 1.0) / 4.0)).round();
    wide.min((width / 3.0).floor()).max(CONTENTS)
}

/// A link of the page or the contents pressed: the page it opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Open(pub String);

/// A picture as the page shows it.
#[derive(Clone)]
pub(crate) enum Shown {
    /// Drawing: a placeholder of the scene's window size, logical pixels.
    Drawing(Size),
    /// Drawn: the image, its size in logical pixels, its callouts in those pixels.
    Drawn {
        image: ImageBrush,
        size: Size,
        callouts: Vec<Point>,
    },
    /// The scene failed or is missing: "Picture unavailable".
    Unavailable,
}

impl Shown {
    fn drawn(picture: &Picture, scale: f64) -> Shown {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let image = ImageBrush::new(ImageData {
            data: picture.rgba.clone().into(),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::Alpha,
            width: picture.width,
            height: picture.height,
        });
        let size = Size::new(
            f64::from(picture.width) / scale,
            f64::from(picture.height) / scale,
        );
        let callouts = (picture.callouts.iter())
            .map(|[x, y]| Point::new(x / scale, y / scale))
            .collect();
        Shown::Drawn {
            image,
            size,
            callouts,
        }
    }
}

/// A line of a sheet: a text, a table's row, or a picture.
#[derive(Clone)]
pub(crate) enum Item {
    Text {
        runs: Vec<Run>,
        size: f32,
        bold: bool,
        /// From the sheet's margin.
        indent: f64,
        /// A list's bullet or number, before the indent.
        marker: Option<String>,
        /// A note's or the current line's ground.
        ground: Option<Color>,
        /// The space above it.
        before: f64,
        brush: usize,
        /// Links drawn as the text (the contents' lines).
        quiet: bool,
    },
    Row {
        cells: Vec<Vec<Run>>,
        head: bool,
        before: f64,
    },
    Picture {
        scene: String,
        /// What a screen reader says of it ([`alt`]), whatever its state; none, no node.
        alt: Option<String>,
        shown: Shown,
        unavailable: String,
        before: f64,
    },
}

impl Item {
    fn bold(mut self) -> Item {
        if let Item::Text { bold, .. } = &mut self {
            *bold = true;
        }
        self
    }

    fn quiet(mut self) -> Item {
        if let Item::Text { quiet, .. } = &mut self {
            *quiet = true;
        }
        self
    }

    fn indent(mut self, by: f64) -> Item {
        if let Item::Text { indent, .. } = &mut self {
            *indent = by;
        }
        self
    }

    fn marker(mut self, mark: Option<String>) -> Item {
        if let Item::Text { marker, .. } = &mut self {
            *marker = mark;
        }
        self
    }

    fn ground(mut self, color: Option<Color>) -> Item {
        if let Item::Text { ground, .. } = &mut self {
            *ground = color;
        }
        self
    }

    fn brush(mut self, index: usize) -> Item {
        if let Item::Text { brush, .. } = &mut self {
            *brush = index;
        }
        self
    }

    fn text(runs: Vec<Run>, size: f32, before: f64) -> Item {
        Item::Text {
            runs,
            size,
            bold: false,
            indent: 0.0,
            marker: None,
            ground: None,
            before,
            brush: TEXT_BRUSH,
            quiet: false,
        }
    }
}

/// A text laid: where, its layout, its links' byte ranges and pages.
struct Laid {
    at: Point,
    layout: Layout<BrushIndex>,
    links: Vec<(Range<usize>, String)>,
}

/// A sheet laid out at a width.
#[derive(Default)]
struct Sheet_ {
    width: f64,
    height: f64,
    /// Where its stretches meet, from the top down: the top margin, then the gap above each item
    /// and the item, then the bottom margin.
    edges: Vec<f64>,
    texts: Vec<Laid>,
    grounds: Vec<(Rect, Color)>,
    rules: Vec<(Point, Point)>,
    frames: Vec<Rect>,
    images: Vec<(ImageBrush, Affine)>,
    /// Every picture's place, whatever its state, in the items' order.
    pictures: Vec<Rect>,
    badges: Vec<(Point, Badge)>,
}

/// A place in a sheet that stays the same at another size of its texts: a stretch between two of
/// [`Sheet_::edges`] and the share of it above the place.
#[derive(Clone, Copy)]
struct Place {
    stretch: usize,
    share: f64,
}

impl Sheet_ {
    /// The place `y` from the top.
    fn place(&self, y: f64) -> Option<Place> {
        let stretch = self
            .edges
            .partition_point(|edge| *edge <= y)
            .checked_sub(1)?;
        let (from, to) = (*self.edges.get(stretch)?, *self.edges.get(stretch + 1)?);
        let share = (y - from) / (to - from);
        Some(Place { stretch, share })
    }

    /// How far `place` is from the top.
    fn at(&self, place: Place) -> Option<f64> {
        let from = self.edges.get(place.stretch)?;
        let to = self.edges.get(place.stretch + 1)?;
        Some(from + place.share * (to - from))
    }
}

/// A callout's badge, a circle with its number: one piece of code for the Help window, which paints
/// it over the picture, and for the export of the help, which paints it into the picture
/// ([`Picture::with_badges`]).
pub(crate) struct Badge {
    number: Layout<BrushIndex>,
}

impl Badge {
    /// How far it reaches from its center, logical pixels.
    pub(crate) const REACH: f64 = BADGE + BADGE_LINE / 2.0;

    pub(crate) fn new(
        font: &mut FontContext,
        cx: &mut LayoutContext<BrushIndex>,
        number: usize,
    ) -> Badge {
        let style = Style {
            size: BADGE_SIZE,
            bold: true,
            brush: WHITE_BRUSH,
            quiet: true,
            line: None,
        };
        let (number, _) = rich(font, cx, &[Run::bold(number.to_string())], style, None);
        Badge { number }
    }

    /// Paints it: `place` puts its center and scales its logical pixels.
    pub(crate) fn paint(&self, painter: &mut Painter<'_>, place: Affine) {
        let circle = Circle::new(Point::ZERO, BADGE);
        painter.fill(circle, CURRENT).transform(place).draw();
        painter
            .stroke(circle, &Stroke::new(BADGE_LINE), Color::WHITE)
            .transform(place)
            .draw();
        let half = |side: f32| -f64::from(side) / 2.0;
        let at = (half(self.number.width()), half(self.number.height()));
        let at = place * Affine::translate(at);
        render_text(painter, at, &self.number, &brushes(), true);
    }
}

/// A column of texts, table rows and pictures, its links pressed by the pointer; the page and the
/// contents are each one, in a scroll.
pub(crate) struct Sheet {
    items: Vec<Item>,
    /// The scene and the accessibility node of every picture, in the items' order. Beside the
    /// items, which are built anew at each show: a node that changes loses a screen reader's place.
    pictures: Vec<(String, NodeId)>,
    /// What a screen reader names it, and its whole text.
    name: String,
    role: Role,
    /// Its texts' line height, of their size; none, the toolkit's.
    line: Option<f32>,
    /// How many times larger than usual its texts and the gaps above them are.
    size: f64,
    laid: Option<Sheet_>,
    /// The link under the press being held, as [`Sheet::link_at`] has it.
    pressed: Option<(Range<usize>, String)>,
}

impl Sheet {
    fn new(name: String, role: Role) -> Sheet {
        Sheet {
            items: Vec::new(),
            pictures: Vec::new(),
            name,
            role,
            line: (role == Role::Document).then_some(PAGE_LINE),
            size: 1.0,
            laid: None,
            pressed: None,
        }
    }

    fn set(this: &mut WidgetMut<'_, Sheet>, items: Vec<Item>, name: String, size: f64) {
        let mut before = std::mem::take(&mut this.widget.pictures);
        this.widget.pictures = (items.iter())
            .filter_map(|item| match item {
                Item::Picture { scene, .. } => Some(scene),
                _ => None,
            })
            .map(|scene| {
                // The first one left of the scene: its n-th picture keeps the n-th's node.
                let kept = before.iter().position(|(of, _)| of == scene);
                let id = kept.map_or_else(AccessCtx::next_node_id, |k| before.remove(k).1);
                (scene.clone(), id)
            })
            .collect();
        this.widget.items = items;
        this.widget.name = name;
        this.widget.size = size;
        this.widget.laid = None;
        this.ctx.request_layout();
        this.ctx.request_render();
        this.ctx.request_accessibility_update();
    }

    /// The sheet laid out at `width`, once per width, content and size.
    fn lay(&mut self, font: &mut FontContext, cx: &mut LayoutContext<BrushIndex>, width: f64) {
        if self.laid.as_ref().is_some_and(|laid| laid.width == width) {
            return;
        }
        let inner = (width - 2.0 * MARGIN).max(40.0);
        let mut sheet = Sheet_ {
            width,
            ..Sheet_::default()
        };
        let grown = |size: f32| (f64::from(size) * self.size) as f32;
        // A list's indent grows with its numbers, a level of the contents does not.
        let indents = if self.role == Role::Document {
            self.size
        } else {
            1.0
        };
        let mut y = MARGIN;
        sheet.edges.extend([0.0, y]);
        for item in &self.items {
            let (Item::Text { before, .. }
            | Item::Row { before, .. }
            | Item::Picture { before, .. }) = item;
            y += before * self.size;
            sheet.edges.push(y);
            match item {
                Item::Text {
                    runs,
                    size,
                    bold,
                    indent,
                    marker,
                    ground,
                    brush,
                    quiet,
                    ..
                } => {
                    let indent = indent * indents;
                    let pad = if ground.is_some() { PAD } else { 0.0 };
                    let x = MARGIN + indent + pad;
                    let room = (inner - indent - 2.0 * pad).max(20.0);
                    let style = Style {
                        size: grown(*size),
                        bold: *bold,
                        brush: *brush,
                        quiet: *quiet,
                        line: self.line,
                    };
                    let (layout, links) = rich(font, cx, runs, style, Some(room));
                    let height = f64::from(layout.height());
                    if let Some(marker) = marker {
                        let marker = [Run::plain(marker.clone())];
                        let (mark, _) = rich(font, cx, &marker, style, None);
                        // On the baseline of the item's first line, whatever fonts the two take.
                        let top = y + pad + baseline(&layout) - baseline(&mark);
                        let at = Point::new(x - f64::from(mark.width()) - PAD, top);
                        sheet.texts.push(Laid {
                            at,
                            layout: mark,
                            links: Vec::new(),
                        });
                    }
                    if let Some(color) = ground {
                        let left = MARGIN + indent;
                        let rect = Rect::new(left, y, MARGIN + inner, y + height + 2.0 * pad);
                        sheet.grounds.push((rect, *color));
                    }
                    sheet.texts.push(Laid {
                        at: Point::new(x, y + pad),
                        layout,
                        links,
                    });
                    y += height + 2.0 * pad;
                }
                Item::Row { cells, head, .. } => {
                    let column = inner / cells.len().max(1) as f64;
                    let style = Style {
                        size: grown(TEXT_SIZE),
                        bold: *head,
                        brush: TEXT_BRUSH,
                        quiet: false,
                        line: self.line,
                    };
                    let mut tallest: f64 = 0.0;
                    for (n, cell) in cells.iter().enumerate() {
                        let room = (column - 2.0 * CELL.0).max(10.0);
                        let (layout, links) = rich(font, cx, cell, style, Some(room));
                        tallest = tallest.max(f64::from(layout.height()));
                        let at = Point::new(MARGIN + n as f64 * column + CELL.0, y + CELL.1);
                        sheet.texts.push(Laid { at, layout, links });
                    }
                    let bottom = y + tallest + 2.0 * CELL.1;
                    if *head {
                        sheet
                            .grounds
                            .push((Rect::new(MARGIN, y, MARGIN + inner, bottom), NOTE));
                    }
                    let rule = (
                        Point::new(MARGIN, bottom),
                        Point::new(MARGIN + inner, bottom),
                    );
                    sheet.rules.push(rule);
                    y = bottom;
                }
                Item::Picture {
                    shown, unavailable, ..
                } => {
                    let top = y;
                    let fit = |size: Size| {
                        let shrink = (inner / size.width.max(1.0)).min(1.0);
                        Size::new(size.width * shrink, size.height * shrink)
                    };
                    let width = match shown {
                        Shown::Drawing(size) => {
                            let size = fit(*size);
                            sheet.frames.push(Rect::from_origin_size((MARGIN, y), size));
                            y += size.height;
                            size.width
                        }
                        Shown::Drawn {
                            image,
                            size,
                            callouts,
                        } => {
                            let shown = fit(*size);
                            let shrink = shown.width / size.width.max(1.0);
                            let pixels = f64::from(image.image.width).max(1.0);
                            let at = Affine::translate((MARGIN, y))
                                * Affine::scale(shown.width / pixels);
                            sheet.images.push((image.clone(), at));
                            for (n, point) in callouts.iter().enumerate() {
                                let center =
                                    Point::new(MARGIN + point.x * shrink, y + point.y * shrink);
                                sheet.badges.push((center, Badge::new(font, cx, n + 1)));
                            }
                            y += shown.height;
                            shown.width
                        }
                        Shown::Unavailable => {
                            let rect = Rect::new(MARGIN, y, MARGIN + inner, y + UNAVAILABLE);
                            sheet.frames.push(rect);
                            let style = Style {
                                size: grown(TEXT_SIZE),
                                bold: false,
                                brush: SECONDARY_BRUSH,
                                quiet: true,
                                line: self.line,
                            };
                            let words = [Run::plain(unavailable.clone())];
                            let (layout, _) = rich(font, cx, &words, style, None);
                            let at = Point::new(
                                rect.center().x - f64::from(layout.width()) / 2.0,
                                rect.center().y - f64::from(layout.height()) / 2.0,
                            );
                            sheet.texts.push(Laid {
                                at,
                                layout,
                                links: Vec::new(),
                            });
                            y += UNAVAILABLE;
                            inner
                        }
                    };
                    let place = Rect::new(MARGIN, top, MARGIN + width, y);
                    sheet.pictures.push(place);
                }
            }
            sheet.edges.push(y);
        }
        sheet.height = y + MARGIN;
        sheet.edges.push(sheet.height);
        self.laid = Some(sheet);
    }

    /// The link under `at`, if one is: its bytes in its text and its page.
    fn link_at(&self, at: Point) -> Option<(Range<usize>, String)> {
        let laid = self.laid.as_ref()?;
        laid.texts.iter().find_map(|text| {
            if text.links.is_empty() {
                return None;
            }
            let x = (at.x - text.at.x) as f32;
            let y = (at.y - text.at.y) as f32;
            // `from_point_exact` is exact across only: above the text it takes the first line,
            // below it the last.
            if !(0.0..text.layout.height()).contains(&y) {
                return None;
            }
            let (cluster, _) = Cluster::from_point_exact(&text.layout, x, y)?;
            let index = cluster.text_range().start;
            (text.links.iter())
                .find(|(range, _)| range.contains(&index))
                .cloned()
        })
    }
}

/// How a text is laid: its size, weight, brush, and whether its links look as links.
#[derive(Clone, Copy)]
struct Style {
    size: f32,
    bold: bool,
    brush: usize,
    quiet: bool,
    /// The line height, of the size; none, the toolkit's.
    line: Option<f32>,
}

/// The baseline of a layout's first line, from its top.
fn baseline(layout: &Layout<BrushIndex>) -> f64 {
    let first = layout.lines().next();
    first.map_or(0.0, |line| f64::from(line.metrics().baseline))
}

/// Runs laid out in `width`: bold runs bold, links blue and underlined (unless quiet); with the
/// links' byte ranges.
fn rich(
    font: &mut FontContext,
    cx: &mut LayoutContext<BrushIndex>,
    runs: &[Run],
    style: Style,
    width: Option<f64>,
) -> (Layout<BrushIndex>, Vec<(Range<usize>, String)>) {
    let text: String = runs.iter().map(|run| run.text.as_str()).collect();
    let mut styles = StyleSet::new(style.size);
    theme::default_text_styles(&mut styles);
    let mut builder = cx.ranged_builder(font, &text, 1.0, true);
    for property in styles.inner().values() {
        builder.push_default(property.to_owned());
    }
    if let Some(line) = style.line {
        let line = LineHeight::FontSizeRelative(line);
        builder.push_default(StyleProperty::LineHeight(line));
    }
    // A word wider than its room breaks, or it would run into the next column.
    builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
    builder.push_default(StyleProperty::Brush(BrushIndex(style.brush)));
    if style.bold {
        builder.push_default(StyleProperty::FontWeight(FontWeight::BOLD));
    }
    let mut links = Vec::new();
    let mut start = 0;
    for run in runs {
        let range = start..start + run.text.len();
        start = range.end;
        if run.bold {
            builder.push(StyleProperty::FontWeight(FontWeight::BOLD), range.clone());
        }
        if let Some(page) = &run.link {
            if !style.quiet {
                builder.push(StyleProperty::Brush(BrushIndex(LINK_BRUSH)), range.clone());
                builder.push(StyleProperty::Underline(true), range.clone());
            }
            links.push((range, page.clone()));
        }
    }
    let mut layout = Layout::new();
    builder.build_into(&mut layout, &text);
    layout.break_all_lines(width.map(|width| width as f32));
    layout.align(TextAlign::Start, TextAlignOptions::default());
    (layout, links)
}

fn brushes() -> [Brush; 4] {
    [
        TEXT_COLOR.into(),
        LINK.into(),
        SECONDARY.into(),
        Color::WHITE.into(),
    ]
}

impl Widget for Sheet {
    type Action = Open;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(down) => {
                let at = ctx.local_position(down.state.position);
                self.pressed = self.link_at(at);
                if self.pressed.is_some() {
                    ctx.capture_pointer();
                }
            }
            PointerEvent::Up(PointerButtonEvent { state, .. }) if ctx.is_active() => {
                // Let go over another link, it opens nothing, as a `Link`.
                let at = ctx.local_position(state.position);
                let pressed = self.pressed.take();
                if let Some(link) = pressed.filter(|link| self.link_at(at).as_ref() == Some(link)) {
                    ctx.submit_action::<Open>(Open(link.1));
                }
            }
            _ => {}
        }
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => (2.0 * MARGIN + 200.0).px(),
            (Axis::Vertical, _) => {
                let width = cross_length.map_or(2.0 * MARGIN + 200.0, Length::get);
                let (font, layout) = ctx.text_contexts();
                self.lay(font, layout, width);
                self.laid.as_ref().map_or(0.0, |laid| laid.height).px()
            }
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (font, layout) = ctx.text_contexts();
        self.lay(font, layout, size.width);
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let Some(laid) = &self.laid else {
            return;
        };
        for (rect, color) in &laid.grounds {
            painter.fill_rect(*rect, *color);
        }
        for (from, to) in &laid.rules {
            let line = masonry::kurbo::Line::new(*from + (0.0, 0.5), *to + (0.0, 0.5));
            painter.stroke(line, &Stroke::new(1.0), DIVIDER).draw();
        }
        for frame in &laid.frames {
            painter
                .stroke(frame.inset(-0.5), &Stroke::new(1.0), FRAME)
                .draw();
        }
        for (image, at) in &laid.images {
            painter.draw_image(image, *at);
        }
        for (center, badge) in &laid.badges {
            badge.paint(painter, Affine::translate(center.to_vec2()));
        }
        let brushes = brushes();
        for text in &laid.texts {
            let at = Affine::translate(text.at.to_vec2());
            render_text(painter, at, &text.layout, &brushes, true);
        }
    }

    fn accessibility_role(&self) -> Role {
        self.role
    }

    fn accessibility(&mut self, ctx: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        let text: Vec<String> = (self.items.iter())
            .filter_map(|item| match item {
                Item::Text { runs, .. } => Some(ifpdf_view_help::spans_text(runs)),
                Item::Row { cells, .. } => Some(
                    (cells.iter())
                        .map(|cell| ifpdf_view_help::spans_text(cell))
                        .collect::<Vec<_>>()
                        .join(" | "),
                ),
                Item::Picture { .. } => None,
            })
            .collect();
        node.set_description(text.join("\n"));
        let alts = self.items.iter().filter_map(|item| match item {
            Item::Picture { alt, .. } => Some(alt),
            _ => None,
        });
        let places = self.laid.iter().flat_map(|laid| &laid.pictures);
        for ((alt, (_, id)), place) in alts.zip(&self.pictures).zip(places) {
            let Some(alt) = alt else {
                continue;
            };
            let mut picture = Node::new(Role::Image);
            picture.set_label(alt.clone());
            picture.set_bounds(accesskit::Rect::new(place.x0, place.y0, place.x1, place.y1));
            node.push_child(*id);
            ctx.tree_update().nodes.push((*id, picture));
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("HelpSheet", id = id.trace())
    }
}

/// The window's root: the bar's buttons and field, the contents, the page.
pub(crate) struct HelpRoot {
    /// How many times larger than usual the contents' and the page's texts are.
    size: f64,
    back: WidgetPod<Button>,
    forward: WidgetPod<Button>,
    search: WidgetPod<TextInput>,
    smaller: WidgetPod<IconButton>,
    larger: WidgetPod<IconButton>,
    english: WidgetPod<Button>,
    russian: WidgetPod<Button>,
    contents: WidgetPod<Scroll<Sheet>>,
    page: WidgetPod<Scroll<Sheet>>,
}

impl Widget for HelpRoot {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.back);
        ctx.register_child(&mut self.forward);
        ctx.register_child(&mut self.search);
        ctx.register_child(&mut self.smaller);
        ctx.register_child(&mut self.larger);
        ctx.register_child(&mut self.english);
        ctx.register_child(&mut self.russian);
        ctx.register_child(&mut self.contents);
        ctx.register_child(&mut self.page);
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
        let top = (BAR - BUTTON) / 2.0;
        let room = Size::new(size.width, BUTTON);
        let button = |ctx: &mut LayoutCtx<'_>, pod: &mut WidgetPod<Button>, x: f64| {
            let fit = ctx.compute_size(pod, SizeDef::fit(room), room.into());
            ctx.run_layout(pod, Size::new(fit.width, BUTTON));
            ctx.place_child(pod, Point::new(x, top));
            fit.width
        };
        let x = GAP + button(ctx, &mut self.back, GAP) + GAP / 2.0;
        let x = x + button(ctx, &mut self.forward, x) + 2.0 * GAP;
        let fit = |ctx: &mut LayoutCtx<'_>, pod: &mut WidgetPod<Button>| {
            ctx.compute_size(pod, SizeDef::fit(room), room.into()).width
        };
        let russian = fit(ctx, &mut self.russian);
        let english = fit(ctx, &mut self.english);
        let right = size.width - GAP - russian;
        button(ctx, &mut self.russian, right);
        let right = right - PAIR - english;
        button(ctx, &mut self.english, right);
        let larger = right - GAP - BUTTON;
        let right = larger - PAIR - BUTTON;
        for (pod, x) in [(&mut self.smaller, right), (&mut self.larger, larger)] {
            ctx.run_layout(pod, Size::new(BUTTON, BUTTON));
            ctx.place_child(pod, Point::new(x, top));
        }
        let width = (right - 2.0 * GAP - x).clamp(0.0, SEARCH);
        let field = Size::new(width, BUTTON);
        ctx.run_layout(&mut self.search, field);
        ctx.place_child(&mut self.search, Point::new(x, top));
        let height = (size.height - BAR).max(0.0);
        let column = column(self.size, size.width);
        ctx.run_layout(&mut self.contents, Size::new(column, height));
        ctx.place_child(&mut self.contents, Point::new(0.0, BAR));
        let page = Size::new((size.width - column - 1.0).max(0.0), height);
        ctx.run_layout(&mut self.page, page);
        ctx.place_child(&mut self.page, Point::new(column + 1.0, BAR));
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let size = ctx.content_box().size();
        painter.fill_rect(ctx.content_box(), WINDOW);
        let under_bar = Rect::new(0.0, BAR - 1.0, size.width, BAR);
        painter.fill_rect(under_bar, DIVIDER);
        let column = column(self.size, size.width);
        let between = Rect::new(column, BAR, column + 1.0, size.height);
        painter.fill_rect(between, DIVIDER);
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        // In the order Tab follows: back, forward, the search field, smaller, larger, EN, RU.
        ChildrenIds::from_slice(
            &[
                self.back.id(),
                self.forward.id(),
                self.search.id(),
                self.smaller.id(),
                self.larger.id(),
                self.english.id(),
                self.russian.id(),
                self.contents.id(),
                self.page.id(),
            ][..],
        )
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("HelpRoot", id = id.trace())
    }
}

/// What the window keeps beside its widgets.
pub(crate) struct State {
    help: &'static Help,
    /// What the program offered at the last look ([`take_offer`]): the index is of it.
    offer: Offer,
    /// The window's own language.
    language: Language,
    /// The size of its text, percent, as the program had it at the last look.
    size: u32,
    platform: Platform,
    app: String,
    since: Option<u32>,
    /// The page shown, the pages behind and ahead of it.
    page: String,
    behind: Vec<String>,
    ahead: Vec<String>,
    /// What the search field holds; its hits stand in place of the page while not empty.
    query: String,
    index: Option<(String, ifpdf_view_help::Index)>,
    /// The display's scale; the pictures' thread, cache and what the page shows of each.
    scale: f64,
    runner: Runner,
    cache: Cache,
    pictures: HashMap<String, Shown>,
    waiting: usize,
    repaint: Option<Instant>,
    /// The bar's buttons: back, forward, EN, RU; those of the text's size.
    buttons: [WidgetId; 4],
    sizes: [(WidgetId, HelpTextStep); 2],
}

/// What the window is made with: the help, who it is, the build the previous opening kept, the
/// system, the pictures' thread and cache.
pub(crate) struct Made {
    pub help: &'static Help,
    pub app: String,
    pub since: Option<u32>,
    pub platform: Platform,
    pub runner: Runner,
    pub cache: Cache,
}

/// A text of the window in `language`; its id when no table has it.
fn text(texts: &Texts, language: &Language, id: &str) -> String {
    (texts.get(language, &TextKey::message(id), &[])).unwrap_or_else(|| id.to_string())
}

fn button(words: String, tag: WidgetTag<Button>) -> WidgetPod<Button> {
    let label = Label::new(words).with_style(StyleProperty::FontSize(TEXT_SIZE));
    let button = Button::new(NewWidget::new(label).with_props(ContentColor::new(TEXT_COLOR)));
    NewWidget::new(button).with_tag(tag).to_pod()
}

/// The title of a step of the text's size with its key, in `language`.
fn step_title(
    texts: &Texts,
    language: &Language,
    platform: Platform,
    step: HelpTextStep,
) -> String {
    let id = match step {
        HelpTextStep::Larger => "help-text-larger",
        HelpTextStep::Smaller => "help-text-smaller",
        HelpTextStep::Usual => "help-text-usual",
    };
    let title = text(texts, language, id);
    let Some(chord) = step.chords().first() else {
        return title;
    };
    let args = [
        ("title", title.clone()),
        ("chord", chord_text(*chord, platform)),
    ];
    let key = TextKey::message("frame-tooltip");
    texts.get(language, &key, &args).unwrap_or(title)
}

/// The window's root in `language`, the interface's. Its page is opened by [`go`].
pub(crate) fn root(
    made: Made,
    texts: &Texts,
    language: Language,
    now: Instant,
) -> (NewWidget<HelpRoot>, State) {
    // One line in the buttons' size, its padding the zoom field's kind: with the defaults its text
    // stood cut at the field's bottom.
    let area = TextArea::new_editable("")
        .with_word_wrap(false)
        .with_style(StyleProperty::FontSize(TEXT_SIZE));
    let search = TextInput::from_text_area(NewWidget::new(area))
        .with_placeholder(text(texts, &language, "help-search"))
        .with_clip(true);
    let search = NewWidget::new(search).with_props(Padding {
        top: 5.0.px(),
        bottom: 5.0.px(),
        left: 8.0.px(),
        right: 8.0.px(),
    });
    // Titled and enabled by [`show`]; made enabled, as [`IconButton::set`] says.
    let icon = |icon, tag| {
        let button = IconButton::new(icon, "", false, BUTTON, ICON);
        let button = NewWidget::new(button.focusable().tip(Side::Under));
        button.with_tag(tag).to_pod()
    };
    let page = Sheet::new(String::new(), Role::Document);
    let contents = Sheet::new(String::new(), Role::Navigation);
    let root = HelpRoot {
        size: 1.0,
        back: button(text(texts, &language, "help-back"), BACK),
        forward: button(text(texts, &language, "help-forward"), FORWARD),
        search: search.with_tag(SEARCH_FIELD).to_pod(),
        smaller: icon(SMALLER_ICON, SMALLER),
        larger: icon(LARGER_ICON, LARGER),
        english: button("EN".to_string(), ENGLISH),
        russian: button("RU".to_string(), RUSSIAN),
        contents: NewWidget::new(Scroll::new(
            NewWidget::new(contents).with_tag(CONTENTS_SHEET),
        ))
        .with_tag(CONTENTS_SCROLL)
        .to_pod(),
        page: NewWidget::new(Scroll::new(NewWidget::new(page).with_tag(PAGE)))
            .with_tag(PAGE_SCROLL)
            .to_pod(),
    };
    let buttons = [&root.back, &root.forward, &root.english, &root.russian].map(WidgetPod::id);
    let sizes = [
        (root.smaller.id(), HelpTextStep::Smaller),
        (root.larger.id(), HelpTextStep::Larger),
    ];
    let state = State {
        buttons,
        sizes,
        help: made.help,
        offer: Offer::default(),
        language,
        size: HELP_TEXT[0],
        platform: made.platform,
        app: made.app,
        since: made.since,
        page: String::new(),
        behind: Vec::new(),
        ahead: Vec::new(),
        query: String::new(),
        index: None,
        scale: 1.0,
        runner: made.runner,
        cache: made.cache,
        pictures: HashMap::new(),
        waiting: 0,
        repaint: Some(now + ifpdf_view_commands::log_rows::EVERY),
    };
    (NewWidget::new(root).with_tag(ROOT), state)
}

fn context<'a>(state: &'a State, registrar: &'a Registrar) -> Context<'a> {
    Context {
        registrar,
        offer: &state.offer,
        language: state.language.clone(),
        platform: state.platform,
        app: &state.app,
        since: state.since,
    }
}

/// Keeps what the program offers now; the search's index goes with another. Whether it is another.
fn take_offer(state: &mut State, session: &Session) -> bool {
    let offer = session.offer();
    if state.offer == offer {
        return false;
    }
    state.offer = offer;
    state.index = None;
    true
}

/// Keeps the text's size the program has now; whether it is another.
fn take_size(state: &mut State, session: &Session) -> bool {
    let size = session.start_arrangement().help_text;
    std::mem::replace(&mut state.size, size) != size
}

/// The window opened at `reference` (a page id or `tool:`, `panel:`, `check:`, `cmd:`, `tab:`) by
/// what the program offers now, its display at `scale`: the page shown, the one before kept behind.
pub(crate) fn go(
    tree: &mut impl Tree,
    state: &mut State,
    session: &Session,
    registrar: &Registrar,
    texts: &Texts,
    reference: &str,
    scale: f64,
) {
    take_offer(state, session);
    take_size(state, session);
    state.scale = scale;
    open(tree, state, registrar, texts, reference);
}

/// The page of `reference` shown by the offer kept, the one before kept behind.
fn open(
    tree: &mut impl Tree,
    state: &mut State,
    registrar: &Registrar,
    texts: &Texts,
    reference: &str,
) {
    let page = state.help.target(reference, &state.offer);
    if !state.page.is_empty() && state.page != page {
        let shown = take_page(state);
        state.behind.push(shown);
        state.ahead.clear();
    }
    state.page = page;
    clear_query(tree, state);
    show(tree, state, registrar, texts, true);
}

fn take_page(state: &mut State) -> String {
    std::mem::take(&mut state.page)
}

fn clear_query(tree: &mut impl Tree, state: &mut State) {
    if !state.query.is_empty() {
        state.query.clear();
        tree.edit(SEARCH_FIELD, |mut input| {
            let mut area = TextInput::text_mut(&mut input);
            TextArea::reset_text(&mut area, "");
        });
    }
}

/// Where the reader is in a scrolled sheet as it is laid now.
fn reading(
    tree: &mut impl Tree,
    sheet: WidgetTag<Sheet>,
    scroll: WidgetTag<Scroll<Sheet>>,
) -> Option<Place> {
    let y = tree.edit(scroll, |scroll| scroll.widget.offset());
    tree.edit(sheet, |sheet| sheet.widget.laid.as_ref()?.place(y))
}

/// The sheet scrolled back to `place`.
fn read_on(
    tree: &mut impl Tree,
    sheet: WidgetTag<Sheet>,
    scroll: WidgetTag<Scroll<Sheet>>,
    place: Option<Place>,
) {
    let y = tree.edit(sheet, |sheet| sheet.widget.laid.as_ref()?.at(place?));
    if let Some(y) = y {
        tree.edit(scroll, |mut scroll| Scroll::to(&mut scroll, y));
    }
}

/// The page or the search's hits shown, the contents with the page marked, the bar's texts in the
/// window's language. `opened`: a page opened or the language switched, its pictures asked anew.
/// At another size of the text the reader's place in the page and in the contents stays.
fn show(
    tree: &mut impl Tree,
    state: &mut State,
    registrar: &Registrar,
    texts: &Texts,
    opened: bool,
) {
    if opened {
        ask_pictures(state, registrar);
    }
    let language = state.language.clone();
    if !state.query.trim().is_empty()
        && state
            .index
            .as_ref()
            .is_none_or(|(of, _)| of != language.tag())
    {
        let index = ifpdf_view_help::Index::new(state.help, &context(state, registrar));
        state.index = Some((language.tag().to_string(), index));
    }
    let cx = context(state, registrar);
    let (items, name) = if state.query.trim().is_empty() {
        let page = state.help.page(&state.page, &cx);
        let name = page.title.clone();
        (
            page_items(state.help, &page, &state.pictures, texts, &language),
            name,
        )
    } else {
        let hits =
            (state.index.as_ref()).map_or_else(Vec::new, |(_, index)| index.find(&state.query));
        (
            hit_items(&hits, texts, &language),
            text(texts, &language, "help-search"),
        )
    };
    let contents = contents_items(state.help, &cx, &state.page);
    let size = f64::from(state.size) / 100.0;
    let resized = tree.edit(ROOT, |root| root.widget.size) != size;
    let mut places = [None, None];
    if resized {
        places = [
            reading(tree, PAGE, PAGE_SCROLL).filter(|_| !opened),
            reading(tree, CONTENTS_SHEET, CONTENTS_SCROLL),
        ];
        tree.edit(ROOT, |mut root| {
            root.widget.size = size;
            root.ctx.request_layout();
            root.ctx.request_render();
        });
    }
    tree.edit(PAGE, |mut sheet| Sheet::set(&mut sheet, items, name, size));
    if opened {
        tree.edit(PAGE_SCROLL, |mut scroll| Scroll::to_top(&mut scroll));
    }
    tree.edit(CONTENTS_SHEET, |mut sheet| {
        Sheet::set(&mut sheet, contents, String::new(), size)
    });
    let [page, contents] = places;
    read_on(tree, PAGE, PAGE_SCROLL, page);
    read_on(tree, CONTENTS_SHEET, CONTENTS_SCROLL, contents);
    let (behind, ahead) = (state.behind.is_empty(), state.ahead.is_empty());
    for (tag, id, disabled) in [
        (BACK, "help-back", behind),
        (FORWARD, "help-forward", ahead),
    ] {
        tree.edit(tag, |mut button| {
            button.ctx.set_disabled(disabled);
            let mut label = Button::child_mut(&mut button);
            Label::set_text(&mut label.downcast(), text(texts, &language, id));
        });
    }
    for (tag, step) in [
        (SMALLER, HelpTextStep::Smaller),
        (LARGER, HelpTextStep::Larger),
    ] {
        let title = step_title(texts, &language, state.platform, step);
        let enabled = step.from(state.size) != state.size;
        tree.edit(tag, |mut button| {
            IconButton::set(&mut button, title, enabled)
        });
    }
    let russian = language.tag() == "ru";
    for (tag, current) in [(ENGLISH, !russian), (RUSSIAN, russian)] {
        tree.edit(tag, |mut button| {
            let color = if current { Color::WHITE } else { SECONDARY };
            let mut label = Button::child_mut(&mut button);
            label.insert_prop(ContentColor::new(color));
        });
    }
    tree.edit(SEARCH_FIELD, |mut input| {
        TextInput::set_placeholder(&mut input, text(texts, &language, "help-search"));
    });
}

/// The page's pictures: those kept shown at once, the others asked of the thread in page order.
fn ask_pictures(state: &mut State, registrar: &Registrar) {
    let cx = context(state, registrar);
    let page = state.help.page(&state.page, &cx);
    let scale = (state.scale * 100.0).round() as u32;
    let mut asked = Vec::new();
    state.pictures.clear();
    for block in &page.blocks {
        let Block::Picture(scene) = block else {
            continue;
        };
        let want = Asked {
            scene: scene.clone(),
            language: state.language.tag().to_string(),
            scale,
        };
        let shown = if let Some(picture) = state.cache.get(&want) {
            Shown::drawn(&picture, state.scale)
        } else {
            match (state.help.scene(scene)).map(ifpdf_view_help::parse_scene) {
                Some(Ok(parsed)) => {
                    asked.push(want);
                    let (width, height) = parsed.window;
                    Shown::Drawing(Size::new(f64::from(width), f64::from(height)))
                }
                _ => Shown::Unavailable,
            }
        };
        state.pictures.insert(scene.clone(), shown);
    }
    state.waiting = asked.len();
    state.runner.open(asked);
}

/// What a screen reader says of `scene`'s picture: its `alt` in the window's language, if it has
/// one; what the page shows, `unavailable`, where the scene is missing or does not parse.
fn alt(help: &Help, scene: &str, language: &Language, unavailable: &str) -> Option<String> {
    match help.scene(scene).map(ifpdf_view_help::parse_scene) {
        Some(Ok(parsed)) if language.tag() == "ru" => parsed.alt_ru,
        Some(Ok(parsed)) => parsed.alt_en,
        _ => Some(unavailable.to_string()),
    }
}

/// The page's blocks as a sheet's lines: the title, "Not translated yet" over a fallback, the
/// blocks, the pages under it, the related ones.
fn page_items(
    help: &Help,
    page: &Page,
    pictures: &HashMap<String, Shown>,
    texts: &Texts,
    language: &Language,
) -> Vec<Item> {
    let mut items = vec![Item::text(vec![Run::plain(page.title.clone())], TITLE_SIZE, 0.0).bold()];
    let note = |runs: Vec<Run>| Item::text(runs, TEXT_SIZE, 10.0).ground(Some(NOTE));
    if page.fallback {
        items.push(note(vec![Run::plain(text(
            texts,
            language,
            "help-not-translated",
        ))]));
    }
    let unavailable = text(texts, language, "help-picture-unavailable");
    for block in &page.blocks {
        match block {
            Block::Heading(runs) => items.push(Item::text(runs.clone(), HEADING_SIZE, 18.0).bold()),
            Block::Paragraph(runs) => items.push(Item::text(runs.clone(), TEXT_SIZE, 10.0)),
            Block::List {
                ordered,
                items: lines,
            } => {
                for (n, runs) in lines.iter().enumerate() {
                    let marker = if *ordered {
                        format!("{}.", n + 1)
                    } else {
                        "•".to_string()
                    };
                    items.push(
                        Item::text(runs.clone(), TEXT_SIZE, if n == 0 { 10.0 } else { 4.0 })
                            .indent(INDENT)
                            .marker(Some(marker)),
                    );
                }
            }
            Block::Table { heads, rows } => {
                items.push(Item::Row {
                    cells: heads.clone(),
                    head: true,
                    before: 10.0,
                });
                for row in rows {
                    items.push(Item::Row {
                        cells: row.clone(),
                        head: false,
                        before: 0.0,
                    });
                }
            }
            Block::Note(runs) => items.push(note(runs.clone())),
            Block::Picture(scene) => items.push(Item::Picture {
                scene: scene.clone(),
                alt: alt(help, scene, language, &unavailable),
                shown: pictures.get(scene).cloned().unwrap_or(Shown::Unavailable),
                unavailable: unavailable.clone(),
                before: 12.0,
            }),
        }
    }
    let links = |items: &mut Vec<Item>, pages: &[(String, String)]| {
        for (n, (id, title)) in pages.iter().enumerate() {
            items.push(
                Item::text(
                    vec![Run::link(title.clone(), id.clone())],
                    TEXT_SIZE,
                    if n == 0 { 10.0 } else { 4.0 },
                )
                .indent(INDENT)
                .marker(Some("•".to_string())),
            );
        }
    };
    links(&mut items, &page.children);
    if !page.related.is_empty() {
        items.push(
            Item::text(
                vec![Run::plain(text(texts, language, "help-related"))],
                HEADING_SIZE,
                18.0,
            )
            .bold(),
        );
        links(&mut items, &page.related);
    }
    items
}

/// The search's hits as a sheet's lines: each its page's title as a link, then its text.
fn hit_items(hits: &[ifpdf_view_help::Hit], texts: &Texts, language: &Language) -> Vec<Item> {
    if hits.is_empty() {
        return vec![
            Item::text(
                vec![Run::plain(text(texts, language, "help-no-results"))],
                TEXT_SIZE,
                0.0,
            )
            .brush(SECONDARY_BRUSH),
        ];
    }
    let mut items = Vec::new();
    for (n, hit) in hits.iter().enumerate() {
        let title = vec![Run::link(hit.title.clone(), hit.page.clone())];
        items.push(Item::text(
            title,
            TEXT_SIZE,
            if n == 0 { 0.0 } else { 12.0 },
        ));
        items.push(
            Item::text(vec![Run::plain(hit.text.clone())], TEXT_SIZE, 2.0).brush(SECONDARY_BRUSH),
        );
    }
    items
}

/// The contents as a sheet's lines, each a link, a level indented, the page shown marked.
fn contents_items(help: &Help, cx: &Context<'_>, current: &str) -> Vec<Item> {
    (help.contents().iter())
        .map(|(depth, id)| {
            Item::text(
                vec![Run::link(help.title(id, cx), id.clone())],
                TEXT_SIZE,
                2.0,
            )
            .indent(*depth as f64 * LEVEL)
            .ground((id == current).then_some(CURRENT))
            .quiet()
        })
        .collect()
}

/// The window made, focused or fronted at `now`: one repaint asked, as the About window's.
pub(crate) fn fronted(state: &mut State, now: Instant) {
    state.repaint = Some(now + ifpdf_view_commands::log_rows::EVERY);
}

/// The pictures drawn since the last round shown and kept, the page shown again where the program
/// offers another than before or has another size of the text; the repaint asked once due.
pub(crate) fn refresh(
    tree: &mut impl Tree,
    state: &mut State,
    session: &Session,
    registrar: &Registrar,
    texts: &Texts,
    now: Instant,
) {
    let drawn = state.runner.take();
    let other = take_offer(state, session) | take_size(state, session);
    let other = other && !state.page.is_empty();
    if other || !drawn.is_empty() {
        for (asked, result) in drawn {
            state.waiting = state.waiting.saturating_sub(1);
            let shown = match result {
                Ok(picture) => {
                    let picture = Arc::new(picture);
                    let shown = Shown::drawn(&picture, state.scale);
                    state.cache.put(asked.clone(), picture);
                    shown
                }
                Err(error) => {
                    tracing::warn!(scene = asked.scene, error, "a help picture was not drawn");
                    Shown::Unavailable
                }
            };
            state.pictures.insert(asked.scene, shown);
        }
        show(tree, state, registrar, texts, false);
    }
    if state.repaint.is_some_and(|at| at <= now) {
        state.repaint = None;
        tree.edit(ROOT, |mut root| root.ctx.request_render());
    }
}

/// When the window asks a round with no event of its own: while a picture draws, and its repaint.
pub(crate) fn wake(state: &State, now: Instant) -> Option<Instant> {
    let poll = (state.waiting > 0).then(|| now + POLL);
    match (poll, state.repaint) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The window's title in its language.
pub(crate) fn title(state: &State, texts: &Texts) -> String {
    let key = TextKey::command_title(ifpdf_view_commands::HELP_SHOW);
    let app = ("app", state.app.clone());
    texts
        .get(&state.language, &key, &[app])
        .unwrap_or_else(|| state.app.clone())
}

/// What sets the text's size a `step` on; none at an end of the range.
pub(crate) fn ask_size(state: &State, step: HelpTextStep) -> Option<Invocation> {
    let percent = step.from(state.size);
    (percent != state.size).then(|| Invocation {
        id: HELP_TEXT_SIZE.as_str().to_string(),
        settings: serde_json::json!({ "percent": percent }),
    })
}

/// A press or a typed key of the window's own: back, forward, `EN | RU`, a link, the search; the
/// command a button of the text's size asks for.
pub(crate) fn act(
    tree: &mut impl Tree,
    state: &mut State,
    registrar: &Registrar,
    texts: &Texts,
    (widget, action): (WidgetId, &ErasedAction),
) -> Option<Invocation> {
    if action.is::<Pressed>() {
        let (_, step) = state.sizes.iter().find(|(id, _)| *id == widget)?;
        return ask_size(state, *step);
    }
    if let Some(TextAction::Changed(query)) = action.downcast_ref::<TextAction>() {
        state.query = query.clone();
        show(tree, state, registrar, texts, false);
        return None;
    }
    if let Some(Open(page)) = action.downcast_ref::<Open>() {
        let page = page.clone();
        open(tree, state, registrar, texts, &page);
        return None;
    }
    if !action.is::<ButtonPress>() {
        return None;
    }
    let [back, forward, english, russian] = state.buttons;
    if widget == back {
        if let Some(page) = state.behind.pop() {
            let shown = std::mem::replace(&mut state.page, page);
            state.ahead.push(shown);
            clear_query(tree, state);
            show(tree, state, registrar, texts, true);
        }
    } else if widget == forward {
        if let Some(page) = state.ahead.pop() {
            let shown = std::mem::replace(&mut state.page, page);
            state.behind.push(shown);
            clear_query(tree, state);
            show(tree, state, registrar, texts, true);
        }
    } else {
        let tag = if widget == english {
            "en"
        } else if widget == russian {
            "ru"
        } else {
            return None;
        };
        if state.language.tag() != tag {
            state.language = Language::new(tag);
            show(tree, state, registrar, texts, true);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use ifpdf_view_commands::{
        HELP_TEXT_SIZE, Invocation, Language, Platform, Registrar, ViewExtension,
    };
    use ifpdf_view_help::{Help, Span as Run};
    use masonry::accesskit::{Role, TreeId};
    use masonry::core::{
        BrushIndex, ErasedAction, FromDynWidget, NewWidget, PointerButton, Widget, WidgetMut,
        WidgetTag,
    };
    use masonry::kurbo::{Point, Rect, Vec2};
    use masonry::parley::{Affinity, Cursor, Layout, Selection};
    use masonry::theme::default_property_set;
    use masonry::widgets::ButtonPress;
    use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};

    use super::{
        BACK, CELL, CONTENTS_SCROLL, CONTENTS_SHEET, ENGLISH, FORWARD, HEADING_SIZE, HelpRoot,
        INDENT, Item, LARGER, MARGIN, Made, Open, PAGE, PAGE_SCROLL, RUSSIAN, SEARCH_FIELD,
        SMALLER, Sheet, Shown, State, TEXT_SIZE, act, baseline, go, refresh, root, show, text,
    };
    use crate::help_pictures::{Asked, Cache, Runner};
    use crate::scene::Picture;
    use crate::settings_window::WINDOW;
    use crate::shell::Shell;
    use crate::view::tests::Stub;
    use crate::widgets::icon::{IconButton, Pressed};
    use crate::widgets::scroll::Scroll;

    impl crate::view::Tree for TestHarness<HelpRoot> {
        fn edit<W: Widget + FromDynWidget + ?Sized, R>(
            &mut self,
            tag: WidgetTag<W>,
            f: impl FnOnce(WidgetMut<'_, W>) -> R,
        ) -> R {
            self.edit_widget(tag, f)
        }
    }

    /// The fixture tree of `tests/fixtures/help`: a page of every block kind and a page under it.
    fn fixture() -> &'static Help {
        let files: [(&str, &[u8]); 4] = [
            (
                "contents.txt",
                include_bytes!("../tests/fixtures/help/contents.txt"),
            ),
            (
                "en/blocks.md",
                include_bytes!("../tests/fixtures/help/en/blocks.md"),
            ),
            (
                "en/second.md",
                include_bytes!("../tests/fixtures/help/en/second.md"),
            ),
            (
                "scenes/two-callouts.txt",
                include_bytes!("../tests/fixtures/help/scenes/two-callouts.txt"),
            ),
        ];
        Box::leak(Box::new(Help::new(&files, &[])))
    }

    /// A picture of 320 × 180 at scale 1: gray, a darker box, two callouts.
    fn picture() -> Picture {
        let (width, height) = (320_u32, 180_u32);
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let inside = (40..280).contains(&x) && (30..120).contains(&y);
                let tone = if inside { 0x90 } else { 0xd8 };
                rgba.extend_from_slice(&[tone, tone, tone, 0xff]);
            }
        }
        Picture {
            width,
            height,
            rgba,
            callouts: vec![[40.0, 30.0], [250.0, 150.0]],
        }
    }

    /// the page of every block kind, English, Linux, 900 × 600; its picture kept, so its
    /// two callouts' badges stand at their points.
    #[test]
    fn help_1_page() {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let mut cache = Cache::new(None, None);
        let asked = Asked {
            scene: "two-callouts".to_string(),
            language: "en".to_string(),
            scale: 100,
        };
        cache.put(asked, Arc::new(picture()));
        let made = Made {
            help: fixture(),
            app: "ifPDF View".to_string(),
            since: None,
            platform: Platform::Linux,
            runner: Runner::new(Box::new(|_, _| Err("not drawn in the test".to_string()))),
            cache,
        };
        let english = Language::new("en");
        crate::content::set_language(english.clone());
        let (root, mut state) = root(made, shell.texts(), english, Instant::now());
        let mut params = TestHarnessParams::default();
        params.window_size = (900, 600).into();
        params.background_color = WINDOW;
        params.max_screenshot_size = 64 * TestHarnessParams::KIBIBYTE;
        let mut harness = TestHarness::create_with(default_property_set(), root, params);
        let (registrar, texts) = (shell.registrar(), shell.texts());
        go(
            &mut harness,
            &mut state,
            shell.session(),
            registrar,
            texts,
            "tool:view.hand",
            1.0,
        );
        assert_eq!(state.page, "blocks", "the page covering the tool");
        assert_render_snapshot!(harness, "help_1_page");
    }

    /// The window of `help` in English, `size` logical pixels, not opened at a page yet; the
    /// fixture's picture is kept, so nothing is asked of the pictures' thread.
    fn window(
        shell: &Shell,
        help: &'static Help,
        size: (u32, u32),
    ) -> (TestHarness<HelpRoot>, State) {
        let mut cache = Cache::new(None, None);
        let asked = Asked {
            scene: "two-callouts".to_string(),
            language: "en".to_string(),
            scale: 100,
        };
        cache.put(asked, Arc::new(picture()));
        let made = Made {
            help,
            app: "ifPDF View".to_string(),
            since: None,
            platform: Platform::Linux,
            runner: Runner::new(Box::new(|_, _| Err("not drawn in the test".to_string()))),
            cache,
        };
        let english = Language::new("en");
        crate::content::set_language(english.clone());
        let (root, state) = root(made, shell.texts(), english, Instant::now());
        let harness = TestHarness::create_with_size(default_property_set(), root, size);
        (harness, state)
    }

    fn shell() -> Shell {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None).expect("the shell starts")
    }

    /// The text's size set by its command, then a round.
    fn resize(
        shell: &mut Shell,
        (harness, state): (&mut TestHarness<HelpRoot>, &mut State),
        percent: u32,
    ) {
        let window = shell.open_window();
        let run = Invocation {
            id: HELP_TEXT_SIZE.as_str().to_string(),
            settings: serde_json::json!({ "percent": percent }),
        };
        shell.run(window, run);
        let (registrar, texts) = (shell.registrar(), shell.texts());
        let now = Instant::now();
        refresh(harness, state, shell.session(), registrar, texts, now);
    }

    /// The font sizes a layout's runs are laid at, each once.
    fn fonts(layout: &Layout<BrushIndex>) -> Vec<f32> {
        let runs = layout.lines().flat_map(|line| {
            let sizes: Vec<f32> = line.runs().map(|run| run.font_size()).collect();
            sizes
        });
        let mut sizes: Vec<f32> = runs.collect();
        sizes.dedup();
        sizes
    }

    /// at 200 % every text of the page and the contents is laid at twice its
    /// size, a table's cells and "Picture unavailable" too, and a list's indent is twice as wide; the
    /// bar, a callout's number and a level of the contents stay. Back at 100 % the page is laid as
    /// it was.
    #[test]
    fn a_larger_text_is_larger_everywhere() {
        let mut shell = shell();
        let (mut harness, mut state) = window(&shell, fixture(), (1000, 700));
        let (registrar, texts) = (shell.registrar(), shell.texts());
        go(
            &mut harness,
            &mut state,
            shell.session(),
            registrar,
            texts,
            "blocks",
            1.0,
        );
        // Each text of a sheet: its left edge, its height, its font sizes.
        type Text = (f64, f32, Vec<f32>);
        let laid = |harness: &mut TestHarness<HelpRoot>, tag| -> (Vec<Text>, Vec<Vec<f32>>) {
            harness.edit_widget(tag, |sheet: WidgetMut<'_, Sheet>| {
                let laid = sheet.widget.laid.as_ref().expect("the sheet is laid out");
                let texts = (laid.texts.iter())
                    .map(|text| (text.at.x, text.layout.height(), fonts(&text.layout)))
                    .collect();
                let badges = laid.badges.iter().map(|(_, badge)| fonts(&badge.number));
                (texts, badges.collect())
            })
        };
        let bar = |harness: &TestHarness<HelpRoot>| {
            [BACK, FORWARD, ENGLISH, RUSSIAN]
                .map(|tag| harness.get_widget(tag).ctx().border_box().size())
        };
        // The page's list: the title, a paragraph and a heading stand before its first mark.
        const ITEM: usize = 4;
        let twice = |texts: &[Text]| -> Vec<Vec<f32>> {
            let sizes = texts.iter().map(|(_, _, sizes)| sizes);
            sizes.map(|s| s.iter().map(|s| s * 2.0).collect()).collect()
        };
        let sizes = |texts: &[Text]| -> Vec<Vec<f32>> {
            texts.iter().map(|(_, _, sizes)| sizes.clone()).collect()
        };
        let lefts = |texts: &[Text]| -> Vec<f64> { texts.iter().map(|(x, _, _)| *x).collect() };

        for unavailable in [false, true] {
            if unavailable {
                (state.pictures).insert("two-callouts".to_string(), Shown::Unavailable);
                let (registrar, texts) = (shell.registrar(), shell.texts());
                show(&mut harness, &mut state, registrar, texts, false);
            }
            let (page, badges) = laid(&mut harness, PAGE);
            let (names, _) = laid(&mut harness, CONTENTS_SHEET);
            let buttons = bar(&harness);
            assert_eq!(badges.len(), if unavailable { 0 } else { 2 });

            resize(&mut shell, (&mut harness, &mut state), 200);
            let (larger, larger_badges) = laid(&mut harness, PAGE);
            assert_eq!(sizes(&larger), twice(&page), "the page's texts");
            let indent = |texts: &[Text]| texts[ITEM].0 - MARGIN;
            assert_eq!((indent(&page), indent(&larger)), (INDENT, 2.0 * INDENT));
            assert_eq!(larger_badges, badges, "the callouts' numbers");
            let (larger, _) = laid(&mut harness, CONTENTS_SHEET);
            assert_eq!(sizes(&larger), twice(&names), "the contents' names");
            assert_eq!(lefts(&larger), lefts(&names), "the contents' levels");
            assert_eq!(bar(&harness), buttons, "the bar");

            resize(&mut shell, (&mut harness, &mut state), 100);
            assert_eq!(laid(&mut harness, PAGE).0, page, "back at 100 %");
        }
    }

    /// at another size the page and the contents stay at what stood at the
    /// top, and a page not scrolled stays so.
    #[test]
    fn a_larger_text_keeps_the_readers_place() {
        let mut shell = shell();
        // Wide enough for the contents to grow with the text, too low for a sheet to come to its end.
        let (mut harness, mut state) = window(&shell, Help::builtin(), (1000, 300));
        let (registrar, texts) = (shell.registrar(), shell.texts());
        go(
            &mut harness,
            &mut state,
            shell.session(),
            registrar,
            texts,
            ifpdf_view_help::KEYBOARD_SHORTCUTS,
            1.0,
        );
        // How far under the box's top an item's own top is.
        let under = |harness: &mut TestHarness<HelpRoot>, (sheet, scroll), item: usize| -> f64 {
            let offset =
                harness.edit_widget(scroll, |s: WidgetMut<'_, Scroll<Sheet>>| s.widget.offset());
            harness.edit_widget(sheet, |sheet: WidgetMut<'_, Sheet>| {
                let laid = sheet.widget.laid.as_ref().expect("the sheet is laid out");
                // The two margins' edges, then two of each item: its top and its bottom.
                laid.edges[2 + 2 * item] - offset
            })
        };
        let page = (PAGE, PAGE_SCROLL);
        let contents = (CONTENTS_SHEET, CONTENTS_SCROLL);
        let unmoved = under(&mut harness, page, 0);
        resize(&mut shell, (&mut harness, &mut state), 200);
        assert_eq!(under(&mut harness, page, 0), unmoved, "not scrolled");
        resize(&mut shell, (&mut harness, &mut state), 100);

        let headings: Vec<usize> = harness.edit_widget(PAGE, |sheet| {
            (sheet.widget.items.iter().enumerate())
                .filter(
                    |(_, item)| matches!(item, Item::Text { size, .. } if *size == HEADING_SIZE),
                )
                .map(|(n, _)| n)
                .collect()
        });
        let heading = headings[headings.len() / 2];
        for (at, item) in [(page, heading), (contents, 10)] {
            let down = under(&mut harness, at, item);
            harness.edit_widget(at.1, |mut scroll| Scroll::by(&mut scroll, down));
            assert!(under(&mut harness, at, item).abs() < 0.01, "scrolled to it");
        }
        for percent in [150, 200, 100] {
            resize(&mut shell, (&mut harness, &mut state), percent);
            for (at, item) in [(page, heading), (contents, 10)] {
                let under = under(&mut harness, at, item);
                assert!(under.abs() < 0.01, "item {item} at {percent} %: {under}");
            }
        }
    }

    /// a word wider than its column breaks and does not run into the next.
    #[test]
    fn a_word_wider_than_its_column_breaks() {
        let cells = ["Overprinting", "PANTONE", "misregistration", "Trim"];
        let mut sheet = Sheet::new("table".to_string(), Role::Document);
        sheet.items = vec![Item::Row {
            cells: cells.map(|word| vec![Run::plain(word)]).to_vec(),
            head: false,
            before: 0.0,
        }];
        let root = NewWidget::new(sheet);
        let harness = TestHarness::create_with_size(default_property_set(), root, (320, 200));
        let root = harness.root_widget();
        let laid = root.inner().laid.as_ref().expect("the sheet is laid out");
        let room = (320.0 - 2.0 * MARGIN) / 4.0 - 2.0 * CELL.0;
        let lines: Vec<usize> = laid.texts.iter().map(|text| text.layout.len()).collect();
        assert!(
            lines[2] > 1 && lines[3] == 1,
            "lines of each word: {lines:?}"
        );
        for text in &laid.texts {
            for line in text.layout.lines() {
                let wide = f64::from(line.metrics().advance);
                assert!(wide <= room, "{wide} in {room}");
            }
        }
    }

    /// a press of a button of the text's size asks for the next step its way, none
    /// at an end; its title is in the window's language; Tab finds it once it is enabled, though the
    /// window opened with it disabled.
    #[test]
    fn the_buttons_of_the_texts_size() {
        let mut shell = shell();
        let (mut harness, mut state) = window(&shell, fixture(), (1000, 700));
        let (registrar, texts) = (shell.registrar(), shell.texts());
        go(
            &mut harness,
            &mut state,
            shell.session(),
            registrar,
            texts,
            "blocks",
            1.0,
        );
        // The size a press asks for; none, nothing.
        let press = |shell: &Shell,
                     harness: &mut TestHarness<HelpRoot>,
                     state: &mut State,
                     tag: WidgetTag<IconButton>| {
            harness.mouse_click_on(tag, Some(PointerButton::Primary));
            let (pressed, widget) = harness.pop_action::<Pressed>()?;
            let action: ErasedAction = Box::new(pressed);
            let (registrar, texts) = (shell.registrar(), shell.texts());
            let run = act(harness, state, registrar, texts, (widget, &action))?;
            assert_eq!(run.id, HELP_TEXT_SIZE.as_str());
            run.settings["percent"].as_u64()
        };
        let focused = |harness: &TestHarness<HelpRoot>| harness.focused_widget().map(|w| w.id());
        assert_eq!(press(&shell, &mut harness, &mut state, SMALLER), None);
        let larger = press(&shell, &mut harness, &mut state, LARGER);
        assert_eq!(larger, Some(110));

        resize(&mut shell, (&mut harness, &mut state), 110);
        let [smaller, english] = [
            harness.get_widget(SMALLER).id(),
            harness.get_widget(ENGLISH).id(),
        ];
        harness.mouse_move_to_unchecked(SEARCH_FIELD);
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        harness.press_tab_key(false);
        assert_eq!(focused(&harness), Some(smaller), "Tab from the field");
        assert_eq!(press(&shell, &mut harness, &mut state, SMALLER), Some(100));

        resize(&mut shell, (&mut harness, &mut state), 200);
        assert_eq!(press(&shell, &mut harness, &mut state, LARGER), None);
        harness.focus_on(SMALLER);
        harness.press_tab_key(false);
        assert_eq!(focused(&harness), Some(english), "Tab over the disabled");

        let names = |harness: &mut TestHarness<HelpRoot>| {
            harness.redraw();
            [SMALLER, LARGER].map(|tag| {
                let id = harness.get_widget(tag).id();
                let tree = harness.access_tree().state();
                let node = tree.node_by_tree_local_id(id.into(), TreeId::ROOT);
                node.expect("the button's node").label()
            })
        };
        let of = |language: &str| {
            let title = |id| text(shell.texts(), &Language::new(language), id);
            [
                ("help-text-smaller", "Ctrl+-"),
                ("help-text-larger", "Ctrl+="),
            ]
            .map(|(id, key)| Some(format!("{} ({key})", title(id))))
        };
        assert_eq!(names(&mut harness), of("en"));
        let russian: ErasedAction = Box::new(ButtonPress { button: None });
        let button = (state.buttons[3], &russian);
        let (registrar, texts) = (shell.registrar(), shell.texts());
        act(&mut harness, &mut state, registrar, texts, button);
        assert_eq!(names(&mut harness), of("ru"));
    }

    /// a page's picture is one image under the sheet, named by
    /// its scene's `alt` in the window's language, the same node while it draws, drawn, and after
    /// a press of RU.
    #[test]
    fn a_picture_is_an_image_named_by_its_scene() {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let made = Made {
            help: fixture(),
            app: "ifPDF View".to_string(),
            since: None,
            platform: Platform::Linux,
            runner: Runner::new(Box::new(|_, _| Err("not drawn in the test".to_string()))),
            cache: Cache::new(None, None),
        };
        let english = Language::new("en");
        crate::content::set_language(english.clone());
        let (root, mut state) = root(made, shell.texts(), english, Instant::now());
        let mut harness = TestHarness::create_with_size(default_property_set(), root, (900, 600));
        let (registrar, texts) = (shell.registrar(), shell.texts());
        // The one image of the sheet: its node, its name, its size.
        let image = |harness: &mut TestHarness<HelpRoot>| {
            harness.redraw();
            let sheet = harness.get_widget(PAGE).id();
            let tree = harness.access_tree().state();
            let sheet = tree.node_by_tree_local_id(sheet.into(), TreeId::ROOT);
            let images: Vec<_> = (sheet.expect("the sheet's node").children())
                .map(|node| {
                    assert_eq!(node.role(), Role::Image);
                    let bounds = node.raw_bounds().expect("its place");
                    (node.id(), node.label(), bounds.size())
                })
                .collect();
            assert_eq!(images.len(), 1, "{images:?}");
            images.into_iter().next().expect("one")
        };
        let scene = fixture().scene("two-callouts").expect("the scene");
        let scene = ifpdf_view_help::parse_scene(scene).expect("it parses");

        let session = shell.session();
        go(
            &mut harness,
            &mut state,
            session,
            registrar,
            texts,
            "blocks",
            1.0,
        );
        assert!(matches!(state.pictures["two-callouts"], Shown::Drawing(_)));
        let (id, name, _) = image(&mut harness);
        assert_eq!(name, scene.alt_en);

        let drawn = Shown::drawn(&picture(), 1.0);
        state.pictures.insert("two-callouts".to_string(), drawn);
        show(&mut harness, &mut state, registrar, texts, false);
        let (of, name, size) = image(&mut harness);
        assert_eq!((of, name), (id, scene.alt_en), "drawn");
        assert_eq!((size.width, size.height), (320.0, 180.0), "its own size");

        let press: ErasedAction = Box::new(ButtonPress { button: None });
        let russian = state.buttons[3];
        act(
            &mut harness,
            &mut state,
            registrar,
            texts,
            (russian, &press),
        );
        let (of, name, _) = image(&mut harness);
        assert_eq!((of, name), (id, scene.alt_ru), "in Russian");
    }

    const NUMBERS: &[u8] = b"---\ncovers: tool:view.tape\nextension: acme.numbers\n---\n\
        # Numbers\n\nText.\n";
    const NEWS: &[u8] = b"---\nkind: new\n---\n\n## en: Numbers\n\nQuuxes are counted.\n\n\
        ## ru: Numbers\n\nQuuxes are counted.\n";
    const ENTRY: &str = "ACME-1.md";

    /// What the page's sheet says, a text a line.
    fn said(harness: &mut TestHarness<HelpRoot>) -> Vec<String> {
        let words = |runs: &[Run]| ifpdf_view_help::spans_text(runs);
        harness.edit_widget(PAGE, |sheet| {
            (sheet.widget.items.iter())
                .filter_map(|item| match item {
                    Item::Text { runs, .. } => Some(words(runs)),
                    _ => None,
                })
                .collect()
        })
    }

    /// the window goes by what the program offers now. Open at What's New, the entry
    /// left out goes at the refresh after, the scroll as it was; with the same offer nothing is built
    /// anew. The first page of a window just made is chosen by the session's, and a page opened after
    /// another offer leaves no index of the one before.
    #[test]
    fn the_window_follows_the_offer() {
        use crate::testing::acme;
        let (registrar, provider) = acme::registrar();
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let added = ifpdf_view_help::Added {
            by: "acme",
            pages: &[
                ("en/numbers.md", NUMBERS),
                ("ru/numbers.md", b"# Numbers\n\nText.\n"),
            ],
            entries: &[(ENTRY, NEWS, 4_000_000_000, "2026-12-22")],
            contents: &[(None, "numbers\n")],
        };
        let help: &'static Help = Box::leak(Box::new(Help::joined(&[added]).expect("it joins")));
        let window = |shell: &Shell| {
            let made = Made {
                help,
                app: "ifPDF View".to_string(),
                since: None,
                platform: Platform::Linux,
                runner: Runner::new(Box::new(|_, _| Err("not drawn in the test".to_string()))),
                cache: Cache::new(None, None),
            };
            let english = Language::new("en");
            crate::content::set_language(english.clone());
            let (root, state) = root(made, shell.texts(), english, Instant::now());
            let harness = TestHarness::create_with_size(default_property_set(), root, (900, 600));
            (harness, state)
        };
        type Window = (TestHarness<HelpRoot>, State);
        let open = |shell: &Shell, (harness, state): &mut Window, page: &str| {
            let (registrar, texts) = (shell.registrar(), shell.texts());
            go(harness, state, shell.session(), registrar, texts, page, 1.0);
        };
        let round = |shell: &Shell, (harness, state): &mut Window| {
            let (registrar, texts) = (shell.registrar(), shell.texts());
            refresh(
                harness,
                state,
                shell.session(),
                registrar,
                texts,
                Instant::now(),
            );
        };
        // The search's hits; the field left empty again.
        let find = |shell: &Shell, (harness, state): &mut Window, query: &str| {
            let (registrar, texts) = (shell.registrar(), shell.texts());
            let mut typed = |query: &str| {
                state.query = query.to_string();
                show(harness, state, registrar, texts, false);
                said(harness)
            };
            let hits = typed(query);
            typed("");
            hits
        };
        let has = |lines: &[String]| lines.iter().any(|line| line.contains("Quuxes"));

        let mut first = window(&shell);
        open(&shell, &mut first, "tool:view.tape");
        assert_eq!(first.1.page, "numbers", "the module's page");
        open(&shell, &mut first, "whats-new");
        first.0.mouse_move(Point::new(600.0, 300.0));
        first.0.mouse_wheel(Vec2::new(0.0, -200.0));
        let top = |window: &mut Window| {
            let mut top = 0.0;
            window.0.edit_widget(PAGE, |sheet| {
                top = sheet.ctx.to_window(Point::ORIGIN).y;
            });
            top
        };
        let scrolled = top(&mut first);
        assert!(scrolled < 0.0, "scrolled: {scrolled}");
        assert!(has(&said(&mut first.0)));

        provider.say(acme::Says {
            unlisted: vec![ENTRY],
            pages_of_view: vec![acme::ID],
            ..Default::default()
        });
        shell.poll();
        round(&shell, &mut first);
        assert!(!has(&said(&mut first.0)), "gone from the open page");
        assert_eq!(top(&mut first), scrolled, "the page stands where it stood");
        let mark = vec![Item::text(vec![Run::plain("a mark")], TEXT_SIZE, 0.0)];
        first.0.edit_widget(PAGE, |mut sheet| {
            Sheet::set(&mut sheet, mark, String::new(), 1.0);
        });
        round(&shell, &mut first);
        assert_eq!(said(&mut first.0), ["a mark"], "nothing built anew");

        let mut second = window(&shell);
        open(&shell, &mut second, "tool:view.tape");
        assert_eq!(second.1.page, "tape-measure", "View's page");

        provider.say(acme::Says::default());
        shell.poll();
        open(&shell, &mut second, "whats-new");
        assert!(has(&find(&shell, &mut second, "quuxes")));
        provider.say(acme::Says {
            unlisted: vec![ENTRY],
            ..Default::default()
        });
        shell.poll();
        open(&shell, &mut second, "start");
        round(&shell, &mut second);
        assert!(
            !has(&find(&shell, &mut second, "quuxes")),
            "an index before it"
        );
    }

    /// Report 1018: a list's number and its bullet stand on the baseline of their item's first
    /// line, a line of one or the first of several.
    #[test]
    fn a_marker_stands_on_its_items_baseline() {
        let long = "Every ink of the page, its name and its color, is in the panel Inks.";
        let item = |words: &str, marker: &str| {
            Item::text(vec![Run::plain(words)], TEXT_SIZE, 4.0)
                .indent(INDENT)
                .marker(Some(marker.to_string()))
        };
        let mut sheet = Sheet::new("lists".to_string(), Role::Document);
        sheet.items = vec![item("Inks", "1."), item(long, "2."), item(long, "•")];
        let root = NewWidget::new(sheet);
        let harness = TestHarness::create_with_size(default_property_set(), root, (320, 200));
        let root = harness.root_widget();
        let laid = root.inner().laid.as_ref().expect("the sheet is laid out");
        // A marker is laid before its item.
        let lines: Vec<usize> = (laid.texts.chunks(2))
            .map(|pair| pair[1].layout.len())
            .collect();
        assert_eq!(lines, [1, 2, 2], "lines of each item");
        for pair in laid.texts.chunks(2) {
            let [mark, words] = [0, 1].map(|n| pair[n].at.y + baseline(&pair[n].layout));
            assert!((mark - words).abs() < 0.01, "{mark} beside {words}");
        }
    }

    /// a link opens its page where it stands and nowhere else. Two links stand one under
    /// the other, one in each line of a wrapped paragraph; a link's place is the layout's own
    /// selection of its words.
    #[test]
    fn a_link_is_where_it_stands() {
        let words = " of the page, its name and its color, is in the panel ";
        let mut sheet = Sheet::new("links".to_string(), Role::Document);
        sheet.items = vec![
            Item::text(
                vec![Run::link("Tape Measure", "tape-measure")],
                TEXT_SIZE,
                0.0,
            ),
            Item::text(vec![Run::link("Start", "start")], TEXT_SIZE, 12.0),
            Item::text(
                vec![
                    Run::link("Every ink", "ink"),
                    Run::plain(words),
                    Run::link("Inks", "inks"),
                ],
                TEXT_SIZE,
                12.0,
            ),
        ];
        let root = NewWidget::new(sheet);
        let mut harness = TestHarness::create_with_size(default_property_set(), root, (320, 200));
        let root = harness.root_widget();
        let sheet = root.inner();
        let laid = sheet.laid.as_ref().expect("the sheet is laid out");
        let (places, lines): (Vec<Rect>, Vec<(usize, usize)>) = (laid.texts.iter())
            .flat_map(|text| text.links.iter().map(move |link| (text, &link.0)))
            .map(|(text, range)| {
                let layout = &text.layout;
                let [start, end] = [range.start, range.end]
                    .map(|index| Cursor::from_byte_index(layout, index, Affinity::Downstream));
                let (words, line) = Selection::new(start, end).geometry(layout)[0];
                let place = Rect::new(words.x0, words.y0, words.x1, words.y1);
                (place + text.at.to_vec2(), (line + 1, layout.len()))
            })
            .unzip();
        assert_eq!(
            lines,
            [(1, 1), (1, 1), (1, 2), (2, 2)],
            "each link's line, of how many"
        );
        let [upper, lower, first, inks] = [places[0], places[1], places[2], places[3]];
        let x = lower.center().x;
        assert!((upper.x0..upper.x1).contains(&x), "the two overlap across");
        let points = [
            ("the upper link", upper.center(), Some("tape-measure")),
            ("the lower link", lower.center(), Some("start")),
            ("the first line's link", first.center(), Some("ink")),
            ("the second line's link", inks.center(), Some("inks")),
            ("above the first", Point::new(x, upper.y0 / 2.0), None),
            ("between", Point::new(x, upper.y1.midpoint(lower.y0)), None),
            (
                "below the last",
                Point::new(inks.center().x, inks.y1.midpoint(laid.height)),
                None,
            ),
        ];
        let found = points.map(|(what, at, _)| (what, sheet.link_at(at).map(|link| link.1)));
        let expected = points.map(|(what, _, page)| (what, page.map(str::to_string)));
        assert_eq!(found, expected);

        // pressed on one link and let go over another, neither opens; over itself, it does.
        for (pressed, released, page) in [
            (upper, lower, None),
            (lower, upper, None),
            (lower, lower, Some("start")),
        ] {
            harness.mouse_move(pressed.center());
            harness.mouse_button_press(Some(PointerButton::Primary));
            harness.mouse_move(released.center());
            harness.mouse_button_release(Some(PointerButton::Primary));
            let opened = harness.pop_action::<Open>().map(|(Open(page), _)| page);
            assert_eq!(opened.as_deref(), page, "{pressed:?} to {released:?}");
        }
    }
}
