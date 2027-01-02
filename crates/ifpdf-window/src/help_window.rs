//! The Help window: back and forward, the search field and `EN | RU`
//! on top; the contents on the left; the page on the right, in a scroll. One per application:
//! `WindowRequest::Help` makes it or brings it forward, then opens its page. The page's blocks
//! come from the help's model (`ifpdf_view_help::Help::page`); a picture is drawn from its scene
//! by the window's own thread (`help_pictures`), a placeholder of its size standing in meanwhile.
//! With a site of the program's own, a link beside `EN | RU` opens the page shown there, in the
//! window's language.
//! Its language is its own: the interface's when it opens, then its `EN | RU`'s, for
//! its life, saved nowhere.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ifpdf_ui::given::Given;
use ifpdf_ui::look;
use ifpdf_ui::look::color::{FOCUS, LABEL};
use ifpdf_ui::look::size::{self, LINE_HEIGHT, RING_CORNERS, by_service, middle};
use ifpdf_ui::press::right_press;
use ifpdf_view_commands::{
    Chord, HELP_COPY, HELP_SELECT_ALL, HELP_TEXT, HELP_TEXT_SIZE, HelpTextStep, Icon, Invocation,
    Language, Offer, Platform, Registrar, Session, Shortcuts, TextKey, Texts,
};
use ifpdf_view_help::{Block, Context, Help, Page, START, Span as Run};
use masonry::accesskit::{Action, AriaCurrent, Node, Role};
use masonry::app::RenderRoot;
use masonry::core::keyboard::{Key, KeyState, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, AllowRawMut, BrushIndex, ChildrenIds, CursorIcon, ErasedAction,
    EventCtx, KeyboardEvent, LayoutCtx, MeasureCtx, Modifiers, NewWidget, PaintCtx, PointerButton,
    PointerButtonEvent, PointerEvent, PointerState, PointerUpdate, PropertiesMut, PropertiesRef,
    QueryCtx, RegisterCtx, StyleProperty, StyleSet, SubwindowType, TextEvent, Update, UpdateCtx,
    Widget, WidgetId, WidgetMut, WidgetPod, WidgetTag, render_text,
};
use masonry::dpi::LogicalPosition;
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, Circle, Point, Rect, Size, Stroke, Vec2};
use masonry::layout::{AsUnit, LenReq, Length, SizeDef};
use masonry::parley::{
    Affinity, Cluster, Cursor, FontContext, FontWeight, Layout, LayoutContext, LineHeight,
    OverflowWrap, Selection as Bounds,
};
use masonry::peniko::{Brush, Color, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use masonry::properties::{ContentColor, Padding};
use masonry::widgets::{Button, ButtonPress, Label, TextAction};
use masonry::{TextAlign, TextAlignOptions};
use tracing::{Span, trace_span};

use crate::about_window::Link;
use crate::callout::{Detail, Place as Beside, places_always, tenth};
use crate::content::SECONDARY;
use crate::frame::Focus;
use crate::help_pictures::{Asked, Cache, Runner, diagram_scale};
use crate::help_select::{self, Measure, Selection, Spot, Taken, Words};
use crate::scene::Picture;
use crate::settings_window::WINDOW;
use crate::view::Tree;
use crate::widgets::icon::{CURRENT, IconButton, Pressed};
use crate::widgets::menu_bar::{Picked, Row};
use crate::widgets::scroll::{PULL, PULL_MORE, PULL_STEP, ROOM, Scroll};
use crate::widgets::sortable::THRESHOLD;
use crate::widgets::strip;
use crate::widgets::text_edit::{MenuAsked, TextBox, TextEdit};
use crate::widgets::tip::Side;
use crate::widgets::tool_menu::ToolMenu;

/// The window's first size and its least.
pub(crate) const SIZE: (f64, f64) = (1000.0, 700.0);
pub(crate) const MIN_SIZE: (f64, f64) = (720.0, 480.0);

/// The bar on top, its buttons, the gaps between them, the search field's widest.
const BAR: f64 = BUTTON + 2.0 * GAP;
const BUTTON: f64 = size::SERVICE_BUTTON;
const GAP: f64 = size::GAP;
const SEARCH: f64 = 320.0;
/// The room over and beside the text of the search field: a line of it in the middle of a button's
/// height.
const SEARCH_PAD: (f64, f64) = (
    middle(BUTTON, (TEXT_SIZE * LINE_HEIGHT) as f64) - RULE,
    size::GAP,
);
/// The width of a line: the dividers', a frame's.
const RULE: f64 = size::LINE.get();
/// The gap between the buttons of a pair: smaller and larger, EN and RU.
const PAIR: f64 = 2.0;
/// The buttons of the text's size: their icons' side, a letter A with a minus and with a plus.
const ICON: f64 = size::ICON_BAR;
const SMALLER_ICON: Icon = Icon("M3 20L9 5L15 20M5 15H13M16 8H22");
const LARGER_ICON: Icon = Icon("M3 20L9 5L15 20M5 15H13M16 8H22M19 5V11");
/// The contents' column at the text's usual size; [`column`] at any.
const CONTENTS: f64 = by_service(240.0);
/// The margin inside the contents and the page; a level of the contents; a list's indent.
const MARGIN: f64 = 20.0;
const LEVEL: f64 = 14.0;
const INDENT: f64 = 22.0;
/// A note's and a current line's padding; a table cell's.
const PAD: f64 = 6.0;
const CELL: (f64, f64) = (8.0, 5.0);
/// The texts' sizes at 100 %: the page's title, a heading, the rest.
const TITLE_SIZE: f32 = look::size::TITLE;
const HEADING_SIZE: f32 = look::size::HEAD;
const TEXT_SIZE: f32 = look::size::TEXT_SERVICE;
const BADGE_SIZE: f32 = by_service(11.0) as f32;
/// Over a block of the page: a text or a table, a heading, a picture; over each next line of a list.
const BLOCK_OVER: f64 = 10.0;
const HEADING_OVER: f64 = 18.0;
const PICTURE_OVER: f64 = 12.0;
const NEXT_OVER: f64 = 4.0;
/// Over each next hit of the search; over its text, and over a line of the contents.
const HIT_OVER: f64 = 12.0;
const UNDER_TITLE: f64 = 2.0;
/// The line height of the page's texts, of their size (report 1018). The contents, the bar and a
/// callout's number keep the toolkit's.
const PAGE_LINE: f32 = 1.5;
/// A callout's badge: its radius, its white line.
const BADGE: f64 = 10.0;
const BADGE_LINE: f64 = 1.5;
/// A callout's line to its target and the dot it ends with, the dot's radius: the white, on it the
/// blue.
const POINTER: [f64; 2] = [3.5, 1.8];
const DOT: [f64; 2] = [3.2, 2.2];
/// The height of a picture that will not draw.
const UNAVAILABLE: f64 = 80.0;
/// The edge past which a drag scrolls the page is this far inside the box, or in a window on the
/// whole screen nothing would lie past it.
const EDGE: f64 = 2.0;
/// How far an arrow key scrolls the page, as the scroll's own.
const LINE: f64 = 120.0;
/// The narrowest column a page has: that of the least window, beside the bar of its scroll.
pub(crate) const LEAST_COLUMN: f64 = MIN_SIZE.0 - CONTENTS - 2.0 * MARGIN - ROOM;
/// How often the window asks a round while a picture draws.
const POLL: Duration = Duration::from_millis(100);

/// The links' blue (the About window's); the dividers' and a note's ground.
const LINK: Color = look::color::LINK;
const DIVIDER: Color = look::color::help::RULE;
const NOTE: Color = look::color::help::NOTE;
const FRAME: Color = look::color::BORDER;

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
const SEARCH_FIELD: WidgetTag<TextBox> = WidgetTag::named("help search");
const WEB: WidgetTag<Link> = WidgetTag::named("help web");

/// The address on `site` of the help's page for `reference`, as `help.site` takes it: the page the
/// Help window would open for it, the start page with none.
pub(crate) fn site_address(
    help: &Help,
    offer: &Offer,
    site: &str,
    reference: Option<&str>,
    language: &Language,
) -> String {
    let page = reference.map_or_else(|| START.to_string(), |of| help.target(of, offer));
    ifpdf_view_help::site::web_address(site, &page, language.tag())
}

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
    /// Drawing: a placeholder of the scene's room ([`crate::scene::room`]) or of the diagram's size,
    /// logical pixels.
    Drawing(Size),
    /// Drawn: the image, its size in logical pixels, what its callouts point at in those pixels.
    Drawn {
        image: ImageBrush,
        size: Size,
        callouts: Vec<(Rect, Option<ifpdf_view_help::Side>)>,
        /// Where its badges would hide something; of a picture with callouts alone.
        detail: Option<Arc<Detail>>,
    },
    /// The scene or the diagram failed or is missing: "Picture unavailable".
    Unavailable,
}

impl Shown {
    /// `picture`, drawn for `scale` × 100 ([`Asked::scale`]).
    fn drawn(picture: &Picture, scale: u32) -> Shown {
        let scale = f64::from(scale) / 100.0;
        let scale = if scale > 0.0 { scale } else { 1.0 };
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
        let detail = (!picture.callouts.is_empty())
            .then(|| Detail::new(&picture.rgba, picture.width, picture.height, scale))
            .map(Arc::new);
        Shown::Drawn {
            image,
            size,
            callouts: (picture.callouts.iter())
                .map(|target| target.at(scale))
                .collect(),
            detail,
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
        /// The title of a page.
        title: bool,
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

    fn title(mut self) -> Item {
        if let Item::Text { title, .. } = &mut self {
            *title = true;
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
            title: false,
        }
    }
}

/// Which text of the sheet a laid one is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Of {
    /// The item's words, or those of its cell.
    Words { item: usize, cell: usize },
    /// The mark of a list's item.
    Mark { item: usize },
    /// No text of the page: "Picture unavailable".
    Nothing,
}

/// A text laid: which, where, its layout, its links' byte ranges and pages.
struct Laid {
    of: Of,
    at: Point,
    layout: Layout<BrushIndex>,
    links: Vec<(Range<usize>, String)>,
}

impl Laid {
    fn rect(&self) -> Rect {
        let size = (self.layout.width().into(), self.layout.height().into());
        Rect::from_origin_size(self.at, size)
    }

    /// Where in the sheet these bytes of it stand, a box a line.
    fn boxes(&self, bytes: &Range<usize>) -> Vec<Rect> {
        let end = |byte, side| Cursor::from_byte_index(&self.layout, byte, side);
        let start = end(bytes.start, Affinity::Downstream);
        let end = end(bytes.end, Affinity::Upstream);
        let mut boxes = Vec::new();
        Bounds::new(start, end).geometry_with(&self.layout, |line, _| {
            let line = Rect::new(line.x0, line.y0, line.x1, line.y1);
            boxes.push(line + self.at.to_vec2());
        });
        boxes
    }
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
    badges: Vec<(Beside, Badge)>,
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

    /// The item `y` from the top stands in; above it, below it or between two, the next one, with
    /// `false`.
    fn item(&self, y: f64) -> (usize, bool) {
        // The top margin, then the gap above each item and the item, then the bottom margin.
        let stretch = self.edges.partition_point(|edge| *edge <= y).max(1) - 1;
        let inside = stretch >= 2 && stretch % 2 == 0 && stretch + 2 < self.edges.len();
        (stretch.saturating_sub(1) / 2, inside)
    }

    /// How far `place` is from the top.
    fn at(&self, place: Place) -> Option<f64> {
        let from = self.edges.get(place.stretch)?;
        let to = self.edges.get(place.stretch + 1)?;
        Some(from + place.share * (to - from))
    }
}

/// How much of a sheet is painted above what is seen of it and below, a share of the seen part's height.
/// The drawer draws in each frame all that is painted, which asks for a narrow margin; a step past
/// the margin has it painted anew, which asks for a wide one. Half the height takes two steps of the wheel
/// in a window of the usual size, and a frame then has two heights of the window, whatever its size.
const AHEAD: f64 = 0.5;
/// How far a line, a frame or a letter may reach out of its own box.
const INK: f64 = 4.0;

/// A stretch of a sheet from the one height to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Band {
    top: f64,
    bottom: f64,
}

impl Band {
    /// It with the margin above and below in which a scroll needs no painting.
    fn ahead(self) -> Band {
        let more = (self.bottom - self.top) * AHEAD;
        Band {
            top: self.top - more,
            bottom: self.bottom + more,
        }
    }

    fn holds(self, other: Band) -> bool {
        self.top <= other.top && other.bottom <= self.bottom
    }

    /// Whether anything that stands in `rect` may be seen in it.
    fn meets(self, rect: Rect) -> bool {
        rect.y0 - INK < self.bottom && self.top < rect.y1 + INK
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
            .stroke(
                circle,
                &Stroke::new(BADGE_LINE),
                look::color::help::BADGE_EDGE,
            )
            .transform(place)
            .draw();
        let half = |side: f32| -f64::from(side) / 2.0;
        let at = (half(self.number.width()), half(self.number.height()));
        let at = place * Affine::translate(at);
        render_text(painter, at, &self.number, &brushes(), true);
    }
}

/// Paints badges with their lines, all lines under all badges. `at` maps the units of the places,
/// where a badge has its own size, to the painter's.
pub(crate) fn paint_badges<B: Borrow<(Beside, Badge)>>(
    badges: &[B],
    painter: &mut Painter<'_>,
    at: Affine,
) {
    let badges = || badges.iter().map(Borrow::borrow);
    let lines = || {
        let places = badges().map(|(place, _)| place);
        places.filter(|place| place.center != place.end)
    };
    for ((wide, dot), color) in POINTER
        .into_iter()
        .zip(DOT)
        .zip([look::color::help::BADGE_EDGE, CURRENT])
    {
        for place in lines() {
            let line = masonry::kurbo::Line::new(place.center, place.end);
            (painter
                .stroke(line, &Stroke::new(wide), color)
                .transform(at))
            .draw();
            (painter
                .fill(Circle::new(place.end, dot), color)
                .transform(at))
            .draw();
        }
    }
    for (place, badge) in badges() {
        badge.paint(painter, at * Affine::translate(place.center.to_vec2()));
    }
}

/// What a table's column asks for, its cells' padding in: the width of its longest word and of its
/// longest text on one line.
#[derive(Clone, Copy, Default)]
struct Column {
    word: f64,
    text: f64,
}

/// Each table of a sheet: its first row's item and its columns.
type Asks = Vec<(usize, Vec<Column>)>;

/// The widths of a table's columns in `room`. While the longest words fit side by side,
/// each column has its longest word and a share of the rest by how much more text it has; with room
/// for every text on one line, by its text. Else the narrow columns keep their words, and the wide
/// ones, whose words break, are equal.
fn shares(columns: &[Column], room: f64) -> Vec<f64> {
    let sum = |of: fn(&Column) -> f64| columns.iter().map(of).sum::<f64>();
    let (words, texts) = (sum(|column| column.word), sum(|column| column.text));
    if texts <= room {
        let grown = room / texts.max(1.0);
        return columns.iter().map(|column| column.text * grown).collect();
    }
    if words <= room {
        // More than none: some text is longer than its longest word, or the texts would fit.
        let part = (room - words) / (texts - words);
        let share = |column: &Column| column.word + (column.text - column.word) * part;
        return columns.iter().map(share).collect();
    }
    let mut order: Vec<f64> = columns.iter().map(|column| column.word).collect();
    order.sort_by(f64::total_cmp);
    let (mut left, mut count) = (room, order.len());
    for word in order {
        if word * count as f64 > left {
            break;
        }
        left -= word;
        count -= 1;
    }
    let most = left / count.max(1) as f64;
    columns.iter().map(|column| column.word.min(most)).collect()
}

/// The press being held in a sheet.
struct Held {
    /// Where in the window the press fell, and where the pointer is.
    at: Point,
    pointer: Point,
    /// The link it opens when let go, as [`Sheet::link_at`] has it.
    link: Option<(Range<usize>, String)>,
    /// Whether it went [`THRESHOLD`] away: a drag for good, which opens nothing.
    dragged: bool,
}

/// What of a sheet the keys and a screen reader come to one by one.
#[derive(Clone, PartialEq)]
enum What {
    /// The page's title, no stop of Tab: the focus is given to it as a link of the page opens another,
    /// so that a screen reader says where the reader is.
    Title(String),
    Link {
        page: String,
        words: String,
        /// Whether Tab stops at it: at each link of the page, at one line of the contents.
        stop: bool,
        /// In the contents, whether its page is the one shown; none in the page.
        shown: Option<bool>,
    },
    Picture {
        scene: String,
        alt: String,
    },
}

/// The title of the page, its first item, which the contents and the search's hits have not; the links
/// and the pictures of `items`, in their order, each with its number among its kind: the links of the
/// contents, their lines, where `shown` is the page shown.
fn parts(items: &[Item], shown: Option<&str>) -> Vec<(usize, What)> {
    let mut parts = Vec::new();
    if let Some(Item::Text { runs, title, .. }) = items.first()
        && *title
    {
        let words = ifpdf_view_help::spans_text(runs);
        parts.push((0, What::Title(words)));
    }
    let (mut links, mut pictures) = (0, 0);
    for item in items {
        let texts = match item {
            Item::Text { runs, .. } => std::slice::from_ref(runs),
            Item::Row { cells, .. } => cells,
            Item::Picture { scene, alt, .. } => {
                if let Some(alt) = alt.clone() {
                    let scene = scene.clone();
                    parts.push((pictures, What::Picture { scene, alt }));
                }
                pictures += 1;
                continue;
            }
        };
        for run in texts.iter().flatten() {
            let Some(page) = &run.link else { continue };
            let link = What::Link {
                page: page.clone(),
                words: run.text.clone(),
                stop: true,
                shown: shown.map(|shown| shown == page),
            };
            parts.push((links, link));
            links += 1;
        }
    }
    if shown.is_some() {
        let on = |what: &What| {
            matches!(
                what,
                What::Link {
                    shown: Some(true),
                    ..
                }
            )
        };
        let at = parts.iter().position(|(_, what)| on(what)).unwrap_or(0);
        for (n, (_, what)) in parts.iter_mut().enumerate() {
            if let What::Link { stop, .. } = what {
                *stop = n == at;
            }
        }
    }
    parts
}

/// How far the line around a focused link stands from its words' sides.
const AROUND: f64 = 2.0;

/// A title, a link or a picture of a sheet, over it, where the keys and a screen reader find it. It
/// paints the line around a link with the focus alone, and takes no pointer: presses are the sheet's.
struct Part {
    what: What,
    /// A link's words, a box a line, from its own corner.
    boxes: Vec<Rect>,
}

impl Part {
    /// Its link opened. Another page takes the links of this one away in [`Sheet::set`], the focus
    /// with them: [`act`] gives it to the title of the page opened.
    fn open(&self, ctx: &mut EventCtx<'_>) {
        if let What::Link { page, .. } = &self.what {
            ctx.submit_action::<Open>(Open(page.clone()));
        }
    }
}

impl AllowRawMut for Part {}

impl Widget for Part {
    type Action = Open;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn accepts_focus(&self) -> bool {
        matches!(self.what, What::Link { stop: true, .. })
    }

    /// Enter opens at its release, as a button acts.
    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if let TextEvent::Keyboard(key) = event
            && matches!(self.what, What::Link { .. })
            && key.key == Key::Named(NamedKey::Enter)
            && key.modifiers.is_empty()
        {
            if key.state.is_up() {
                self.open(ctx);
            }
            ctx.set_handled();
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Click {
            self.open(ctx);
            ctx.set_handled();
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        if let Update::FocusChanged(_) = event {
            ctx.request_paint_only();
        }
    }

    fn register_children(&mut self, _: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _: &mut MeasureCtx<'_>,
        _: &PropertiesRef<'_>,
        _: Axis,
        _: LenReq,
        _: Option<Length>,
    ) -> Length {
        Length::ZERO
    }

    fn layout(&mut self, _: &mut LayoutCtx<'_>, _: &PropertiesRef<'_>, _: Size) {}

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        if ctx.is_focus_target() && matches!(self.what, What::Link { .. }) {
            for line in &self.boxes {
                let edge = line.inset(-RULE / 2.0).to_rounded_rect(RING_CORNERS);
                painter.stroke(edge, &Stroke::new(RULE), FOCUS).draw();
            }
        }
    }

    fn accessibility_role(&self) -> Role {
        match self.what {
            What::Title(_) => Role::Heading,
            What::Link { .. } => Role::Link,
            What::Picture { .. } => Role::Image,
        }
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        match &self.what {
            What::Title(words) => node.set_label(words.clone()),
            What::Link { words, shown, .. } => {
                node.set_label(words.clone());
                node.add_action(Action::Click);
                // The toolkit offers it at a stop of Tab alone.
                node.add_action(Action::Focus);
                if *shown == Some(true) {
                    node.set_aria_current(AriaCurrent::Page);
                }
            }
            What::Picture { alt, .. } => node.set_label(alt.clone()),
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("HelpPart", id = id.trace())
    }
}

/// A part of a sheet: what it is, its number among its kind, its widget.
struct Stood {
    what: What,
    nth: usize,
    pod: WidgetPod<Part>,
}

/// A column of texts, table rows and pictures, its links pressed by the pointer; the page and the
/// contents are each one, in a scroll. The page's words are selected too.
pub(crate) struct Sheet {
    items: Vec<Item>,
    /// The words of the page's texts, in the order of reading; of the contents, none.
    texts: Vec<Words>,
    /// What is selected of them: empty after a mere press, none before one on this page.
    selection: Option<Selection>,
    /// Its title, links and pictures, in the items' order. Beside the items, which are built anew at each
    /// show: a widget that changes loses the focus and a screen reader's place.
    parts: Vec<Stood>,
    /// The page shown when they were made.
    page: String,
    /// What a screen reader names it, and its whole text.
    name: String,
    role: Role,
    /// Its texts' line height, of their size; none, the toolkit's.
    line: Option<f32>,
    /// How many times larger than usual its texts and the gaps above them are.
    size: f64,
    laid: Option<Sheet_>,
    /// As laid out at the width before: its scroll asks two at each layout, with its bar and
    /// without.
    spare: Option<Sheet_>,
    /// The places of the badges of these items' pictures: the item, the tenth of the shrink they
    /// hold for, the places in the picture's logical pixels.
    places: Vec<(usize, f64, Vec<Beside>)>,
    /// What each table's columns ask for, its first row before them; with no page laid, none.
    asked: Asks,
    /// Its own height, as laid out.
    tall: f64,
    held: Option<Held>,
    /// The scroll the page stands in; its box in the window and its offset, as it told last.
    scroll: Option<WidgetId>,
    seen: Option<(Rect, f64)>,
    /// What of it the toolkit keeps painted; none before the first painting, and after one of the whole
    /// sheet, which nothing had told what is seen.
    painted: Option<Band>,
}

impl Sheet {
    fn new(name: String, role: Role) -> Sheet {
        Sheet {
            items: Vec::new(),
            texts: Vec::new(),
            selection: None,
            parts: Vec::new(),
            page: String::new(),
            name,
            role,
            line: (role == Role::Document).then_some(PAGE_LINE),
            size: 1.0,
            laid: None,
            spare: None,
            places: Vec::new(),
            asked: Vec::new(),
            tall: 0.0,
            held: None,
            scroll: None,
            seen: None,
            painted: None,
        }
    }

    /// Takes `items`; the selection and the held press go with a page of other texts.
    fn hold(&mut self, items: Vec<Item>) {
        let texts = if self.role == Role::Document {
            words(&items)
        } else {
            Vec::new()
        };
        if self.texts != texts {
            self.selection = None;
            self.held = None;
        }
        self.texts = texts;
        self.items = items;
        self.laid = None;
        self.spare = None;
        self.places.clear();
        self.asked.clear();
    }

    /// The style of a table's texts.
    fn cell(&self, head: bool) -> Style {
        Style {
            size: (f64::from(TEXT_SIZE) * self.size) as f32,
            bold: head,
            brush: TEXT_BRUSH,
            quiet: false,
            line: self.line,
        }
    }

    /// What the columns of every table of the page ask for. A table is a head and the rows after
    /// it, up to the next head or another item.
    fn ask(&self, font: &mut FontContext, cx: &mut LayoutContext<BrushIndex>) -> Asks {
        let mut asked: Asks = Vec::new();
        let mut inside = false;
        for (n, item) in self.items.iter().enumerate() {
            let Item::Row { cells, head, .. } = item else {
                inside = false;
                continue;
            };
            if *head || !inside {
                asked.push((n, Vec::new()));
            }
            inside = true;
            let Some((_, columns)) = asked.last_mut() else {
                continue;
            };
            if columns.len() < cells.len() {
                columns.resize(cells.len(), Column::default());
            }
            for (column, cell) in columns.iter_mut().zip(cells) {
                let (layout, _) = rich(font, cx, cell, self.cell(*head), None);
                let widths = layout.calculate_content_widths();
                // Whole pixels, or a rounding would break the word that sets the width.
                let whole = |width: f32| f64::from(width).ceil() + 2.0 * CELL.0;
                column.word = column.word.max(whole(widths.min));
                column.text = column.text.max(whole(widths.max));
            }
        }
        asked
    }

    /// Shows `items`, `page` the page shown. What the focus is to go to, which only its caller can
    /// give: the line made anew of the page whose line had it, in the contents.
    fn set(
        this: &mut WidgetMut<'_, Sheet>,
        items: Vec<Item>,
        name: String,
        size: f64,
        page: &str,
    ) -> Option<WidgetId> {
        let contents = this.widget.role == Role::Navigation;
        let wanted = parts(&items, contents.then_some(page));
        let links = |what: &&What| matches!(what, What::Link { .. });
        let same = this.widget.page == page
            && (this
                .widget
                .parts
                .iter()
                .map(|part| &part.what)
                .filter(links))
            .eq(wanted.iter().map(|(_, what)| what).filter(links));
        let mut before = std::mem::take(&mut this.widget.parts);
        let mut focused = None;
        for part in &mut before {
            if let What::Link { page, .. } = &part.what
                && this.ctx.get_mut(&mut part.pod).ctx.is_focus_target()
            {
                focused = Some(page.clone());
            }
        }
        let mut goes_to = None;
        for (nth, what) in wanted {
            // The title is the page's, in another language too: a new one tells a screen reader of the
            // move. The links are the same all together or none; of a scene, its n-th picture keeps the
            // n-th's widget.
            let kept = before.iter().position(|part| match (&part.what, &what) {
                (What::Title(_), What::Title(_)) => this.widget.page == page,
                (What::Link { .. }, What::Link { .. }) => same,
                (What::Picture { scene, .. }, What::Picture { scene: of, .. }) => scene == of,
                _ => false,
            });
            let part = match kept.map(|at| before.remove(at)) {
                Some(mut part) => {
                    if part.what != what {
                        let mut own = this.ctx.get_mut(&mut part.pod);
                        own.widget.what = what.clone();
                        own.ctx.request_accessibility_update();
                    }
                    Stood { what, nth, ..part }
                }
                None => {
                    let part = Part {
                        what: what.clone(),
                        boxes: Vec::new(),
                    };
                    let pod = NewWidget::new(part).to_pod();
                    if let What::Link { page, .. } = &what
                        && contents
                        && focused.as_ref() == Some(page)
                    {
                        goes_to = Some(pod.id());
                    }
                    Stood { what, nth, pod }
                }
            };
            this.widget.parts.push(part);
        }
        for part in before {
            this.ctx.remove_child(part.pod);
        }
        this.ctx.children_changed();
        this.widget.page = page.to_string();
        this.widget.hold(items);
        this.widget.name = name;
        this.widget.size = size;
        this.ctx.request_layout();
        this.ctx.request_render();
        this.ctx.request_accessibility_update();
        goes_to
    }

    /// The widgets of its links, in their order.
    fn links(&self) -> impl Iterator<Item = WidgetId> {
        let links = |part: &&Stood| matches!(part.what, What::Link { .. });
        self.parts.iter().filter(links).map(|part| part.pod.id())
    }

    /// The widget of its `nth` link, where that leads to `page`.
    fn link(&self, nth: usize, page: &str) -> Option<WidgetId> {
        let leads = |part: &&Stood| match &part.what {
            What::Link { page: to, .. } => part.nth == nth && to == page,
            _ => false,
        };
        self.parts.iter().find(leads).map(|part| part.pod.id())
    }

    /// The widget of its title.
    fn title(&self) -> Option<WidgetId> {
        let title = |part: &&Stood| matches!(part.what, What::Title(_));
        self.parts.iter().find(title).map(|part| part.pod.id())
    }

    /// The sheet laid out at `width`, once per width, content and size.
    fn lay(&mut self, font: &mut FontContext, cx: &mut LayoutContext<BrushIndex>, width: f64) {
        if self.laid.as_ref().is_some_and(|laid| laid.width == width) {
            return;
        }
        std::mem::swap(&mut self.laid, &mut self.spare);
        if self.laid.as_ref().is_some_and(|laid| laid.width == width) {
            return;
        }
        if self.asked.is_empty() {
            self.asked = self.ask(font, cx);
        }
        let inner = (width - 2.0 * MARGIN).max(40.0);
        let mut columns: Vec<f64> = Vec::new();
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
        for (n, item) in self.items.iter().enumerate() {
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
                            of: Of::Mark { item: n },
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
                        of: Of::Words { item: n, cell: 0 },
                        at: Point::new(x, y + pad),
                        layout,
                        links,
                    });
                    y += height + 2.0 * pad;
                }
                Item::Row { cells, head, .. } => {
                    if let Some((_, asked)) = self.asked.iter().find(|(first, _)| *first == n) {
                        columns = shares(asked, inner);
                    }
                    let style = self.cell(*head);
                    let mut tallest: f64 = 0.0;
                    let mut x = MARGIN;
                    for (k, (cell, column)) in cells.iter().zip(&columns).enumerate() {
                        let room = (column - 2.0 * CELL.0).max(10.0);
                        let (layout, links) = rich(font, cx, cell, style, Some(room));
                        tallest = tallest.max(f64::from(layout.height()));
                        let at = Point::new(x + CELL.0, y + CELL.1);
                        x += column;
                        let of = Of::Words { item: n, cell: k };
                        sheet.texts.push(Laid {
                            of,
                            at,
                            layout,
                            links,
                        });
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
                            detail,
                        } => {
                            let shown = fit(*size);
                            let shrink = shown.width / size.width.max(1.0);
                            let pixels = f64::from(image.image.width).max(1.0);
                            let at = Affine::translate((MARGIN, y))
                                * Affine::scale(shown.width / pixels);
                            sheet.images.push((image.clone(), at));
                            if let Some(detail) = detail {
                                let tenth = tenth(shrink);
                                let key = |(of, at, _): &&(usize, f64, _)| (*of, *at) == (n, tenth);
                                if self.places.iter().find(key).is_none() {
                                    let found = places_always(detail, callouts, shrink);
                                    self.places.push((n, tenth, found));
                                }
                                let at = |at: Point| {
                                    Point::new(MARGIN + at.x * shrink, y + at.y * shrink)
                                };
                                let found = self.places.iter().find(key);
                                let found = found.into_iter().flat_map(|(_, _, found)| found);
                                for (number, place) in found.enumerate() {
                                    let place = Beside {
                                        center: at(place.center),
                                        end: at(place.end),
                                    };
                                    sheet.badges.push((place, Badge::new(font, cx, number + 1)));
                                }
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
                                of: Of::Nothing,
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

    /// The words of item `item` at `at`, laid: in a table's row the cell of that column.
    fn text_at(&self, item: usize, at: Point) -> Option<&Laid> {
        let laid = self.laid.as_ref()?;
        let texts = (laid.texts.iter())
            .filter(|text| matches!(text.of, Of::Words { item: of, .. } if of == item));
        let mut found = None;
        for text in texts {
            if found.is_none() || text.at.x - CELL.0 <= at.x {
                found = Some(text);
            }
        }
        found
    }

    /// What of the page is under `at` by `measure`; an empty stretch by the character, and between
    /// two texts, where it is the start of the next one; past the last, its end.
    fn under(&self, at: Point, measure: Measure) -> Option<Range<Spot>> {
        let (item, inside) = self.laid.as_ref()?.item(at.y);
        let text = inside.then(|| self.text_at(item, at)).flatten();
        let Some((text, words)) = text.and_then(|text| Some((text, self.words(text)?))) else {
            let next = self.texts.partition_point(|text| text.item < item);
            let spot = match self.texts.get(next) {
                Some(text) => text.spot(0),
                None => self.texts.last()?.spot(usize::MAX),
            };
            return Some(spot..spot);
        };
        let x = (at.x - text.at.x) as f32;
        let last = (text.layout.height() - 0.5).max(0.0);
        let y = ((at.y - text.at.y) as f32).clamp(0.0, last);
        let bytes = match measure {
            Measure::Character => {
                let index = Cursor::from_point(&text.layout, x, y).index();
                index..index
            }
            Measure::Word => Bounds::word_from_point(&text.layout, x, y).text_range(),
            Measure::Whole => 0..usize::MAX,
        };
        Some(words.spot(bytes.start)..words.spot(bytes.end))
    }

    /// The words a laid text shows.
    fn words(&self, text: &Laid) -> Option<&Words> {
        let Of::Words { item, cell } = text.of else {
            return None;
        };
        let place = |text: &Words| (text.item, text.cell);
        let n = self.texts.binary_search_by_key(&(item, cell), place).ok()?;
        self.texts.get(n)
    }

    /// Where in the sheet the pointer is, brought to the nearest edge of the scroll's box: nothing
    /// is selected that was not seen. `None` in no scroll.
    fn inside(&self, pointer: Point) -> Option<Point> {
        let (view, offset) = self.seen?;
        let x = pointer.x.clamp(view.x0, view.x1.max(view.x0));
        let y = pointer.y.clamp(view.y0, (view.y1 - 1.0).max(view.y0));
        Some(Point::new(x - view.x0, y - view.y0 + offset))
    }

    /// The left button pressed on the page, the `count`th time in a row.
    fn press(&mut self, pointer: Point, at: Point, count: u8, shift: bool) {
        if count > 1 && self.selection.is_none() {
            // The first press of the series fell on another page.
            return;
        }
        let measure = match count {
            2 => Measure::Word,
            3 => Measure::Whole,
            _ => Measure::Character,
        };
        let Some(under) = self.under(at, measure) else {
            return;
        };
        let first = measure == Measure::Character;
        let goes_on = match &mut self.selection {
            Some(selection) if first && shift => {
                selection.reach(under);
                true
            }
            selection => {
                *selection = Some(Selection::new(measure, under));
                false
            }
        };
        self.held = Some(Held {
            at: pointer,
            pointer,
            link: self.link_at(at).filter(|_| first && !goes_on),
            dragged: false,
        });
    }

    /// The right button pressed at `at` of the page: on the selection shown it stays, elsewhere nothing
    /// is selected any more, as in a text field.
    fn right_pressed(&mut self, at: Point) {
        if !self.selected().iter().any(|part| part.contains(at)) {
            let under = self.under(at, Measure::Character);
            self.selection = under.map(|under| Selection::new(Measure::Character, under));
        }
    }

    /// Whether there is any text, and any selected: what the lines of the menu ask.
    pub(crate) fn has(&self) -> [bool; 2] {
        [!self.texts.is_empty(), self.copied().is_some()]
    }

    /// The menu asked for by the key: under the first line of the selection in view; without one, where
    /// the page begins, for it shows no caret.
    fn ask_menu(this: &mut WidgetMut<'_, Self>) {
        let view = this.widget.seen.map_or(Rect::ZERO, |(view, _)| view);
        let place = this.ctx.window_transform();
        let boxes = this.widget.selected().into_iter();
        let mut boxes = boxes.map(|part| place.transform_rect_bbox(part));
        let shown = boxes.find(|part| (view.y0..=view.y1).contains(&part.y1));
        let at = shown.map_or(view.origin() + Vec2::new(MARGIN, MARGIN), |part| {
            Point::new(part.x0, part.y1)
        });
        this.ctx.submit_untyped_action(Box::new(MenuAsked(at)));
    }

    /// Opens the menu of `rows` at the point `at` of the window; it has the focus while it is open, and
    /// `back` after it.
    pub(crate) fn open_menu(
        this: &mut WidgetMut<'_, Self>,
        rows: Vec<Row>,
        at: Point,
        back: Option<WidgetId>,
    ) {
        let menu = ToolMenu::of_page(rows, at, this.ctx.widget_id(), back, |mut page, run| {
            Sheet::menu_over(&mut page.downcast(), run);
        });
        let menu = menu.named(this.widget.name.clone());
        let menu = NewWidget::new(menu);
        (this.ctx).create_attached_subwindow(SubwindowType::Other, menu, Point::ZERO);
    }

    /// The menu is over, with the row picked or none.
    pub(crate) fn menu_over(this: &mut WidgetMut<'_, Self>, run: Option<Given>) {
        if let Some(id) = this.ctx.get_attached_subwindow::<ToolMenu>() {
            this.ctx.remove_subwindow(id);
        }
        if let Some(run) = run {
            this.ctx.submit_untyped_action(Box::new(Picked(run)));
        }
    }

    /// The selection goes on to `at`; whether it is another.
    fn reach(&mut self, at: Point) -> bool {
        let Some(measure) = self.selection.as_ref().map(Selection::measure) else {
            return false;
        };
        let under = self.under(at, measure);
        let selection = self.selection.as_mut().zip(under);
        selection.is_some_and(|(selection, under)| selection.reach(under))
    }

    /// How fast the drag scrolls the page down now, logical pixels a second; none with the pointer
    /// not past an edge, or no page left that way.
    fn pull(&self) -> Option<f64> {
        let held = self.held.as_ref().filter(|held| held.dragged)?;
        let (view, offset) = self.seen?;
        let above = view.y0 + EDGE - held.pointer.y;
        let below = held.pointer.y - (view.y1 - EDGE);
        let speed = |past: f64| PULL + PULL_MORE * past;
        if above > 0.0 && offset > 0.0 {
            Some(-speed(above))
        } else if below > 0.0 && offset + view.height() + 0.01 < self.tall {
            Some(speed(below))
        } else {
            None
        }
    }

    /// What of the sheet its scroll shows. `None` in no scroll.
    fn shown(&self) -> Option<Band> {
        let (view, offset) = self.seen?;
        // Past the sheet's end there is nothing to paint.
        Some(Band {
            top: offset,
            bottom: (offset + view.height()).min(self.tall),
        })
    }

    /// Told by the scroll around it of its box and offset, before the frame is painted: what came into
    /// sight unpainted is painted in that frame; a drag goes on over what moved under the pointer,
    /// whoever scrolled it.
    fn told(mut sheet: WidgetMut<'_, dyn Widget>, view: Rect, offset: f64) {
        let mut sheet = sheet.downcast::<Sheet>();
        sheet.widget.seen = Some((view, offset));
        let (shown, painted) = (sheet.widget.shown(), sheet.widget.painted);
        let kept = painted.zip(shown);
        if !kept.is_some_and(|(painted, shown)| painted.holds(shown)) {
            sheet.ctx.request_paint_only();
        }
        let held = sheet.widget.held.as_ref().filter(|held| held.dragged);
        let Some(pointer) = held.map(|held| held.pointer) else {
            return;
        };
        let at = sheet.widget.inside(pointer);
        if at.is_some_and(|at| sheet.widget.reach(at)) {
            sheet.ctx.request_paint_only();
        }
        if sheet.widget.pull().is_some() {
            sheet.ctx.request_anim_frame();
        }
    }

    /// What is taken of the page.
    fn taken(&self) -> Vec<Taken> {
        let selection = self.selection.as_ref();
        selection.map_or_else(Vec::new, |selection| {
            help_select::taken(&self.texts, selection)
        })
    }

    /// The text of the selection; none when it takes nothing.
    fn copied(&self) -> Option<String> {
        let text = help_select::copied(&self.texts, &self.taken());
        (!text.is_empty()).then_some(text)
    }

    /// The boxes the selection is drawn as: of the taken stretches and marks, those that are copied.
    fn selected(&self) -> Vec<Rect> {
        self.selected_in(None)
    }

    /// Those of [`Sheet::selected`] that `band` meets; with none, all.
    fn selected_in(&self, band: Option<Band>) -> Vec<Rect> {
        let meets = |rect: &Rect| band.is_none_or(|band| band.meets(*rect));
        let mut boxes = Vec::new();
        let Some(laid) = &self.laid else {
            return boxes;
        };
        let taken = self.taken();
        let mut taken = taken.iter().peekable();
        for text in &laid.texts {
            let Some(next) = taken.peek() else {
                break;
            };
            match text.of {
                Of::Mark { item } if item == next.item && next.mark => {
                    boxes.extend(Some(text.rect()).filter(meets));
                }
                Of::Words { item, cell } if (item, cell) == (next.item, next.cell) => {
                    if meets(&text.rect()) {
                        boxes.extend(text.boxes(&next.bytes).into_iter().filter(meets));
                    }
                    taken.next();
                }
                _ => {}
            }
        }
        boxes
    }

    /// Paints what `band` meets; with none, the whole sheet.
    fn draw(&self, painter: &mut Painter<'_>, band: Option<Band>) {
        let Some(laid) = &self.laid else {
            return;
        };
        let meets = |rect: Rect| band.is_none_or(|band| band.meets(rect));
        for (rect, color) in laid.grounds.iter().filter(|(rect, _)| meets(*rect)) {
            painter.fill_rect(*rect, *color);
        }
        for rect in self.selected_in(band) {
            painter.fill_rect(rect, CURRENT);
        }
        let rules = laid.rules.iter();
        for (from, to) in rules.filter(|(from, to)| meets(Rect::from_points(*from, *to))) {
            let line =
                masonry::kurbo::Line::new(*from + (0.0, RULE / 2.0), *to + (0.0, RULE / 2.0));
            painter.stroke(line, &Stroke::new(RULE), DIVIDER).draw();
        }
        for frame in laid.frames.iter().filter(|frame| meets(**frame)) {
            painter
                .stroke(frame.inset(-RULE / 2.0), &Stroke::new(RULE), FRAME)
                .draw();
        }
        for (image, at) in &laid.images {
            let size = Size::new(image.image.width.into(), image.image.height.into());
            if meets(at.transform_rect_bbox(size.to_rect())) {
                painter.draw_image(image, *at);
            }
        }
        let badges = laid.badges.iter().filter(|(place, _)| {
            let line = Rect::from_points(place.center, place.end);
            meets(line.inflate(Badge::REACH, Badge::REACH))
        });
        paint_badges(&Vec::from_iter(badges), painter, Affine::IDENTITY);
        let brushes = brushes();
        for text in laid.texts.iter().filter(|text| meets(text.rect())) {
            let at = Affine::translate(text.at.to_vec2());
            render_text(painter, at, &text.layout, &brushes, true);
        }
    }
}

/// The words of the texts of `items`, in the order of reading; a picture has none.
fn words(items: &[Item]) -> Vec<Words> {
    let mut texts = Vec::new();
    for (item, line) in items.iter().enumerate() {
        match line {
            Item::Text { runs, marker, .. } => texts.push(Words {
                item,
                cell: 0,
                words: ifpdf_view_help::spans_text(runs),
                mark: marker.clone(),
            }),
            Item::Row { cells, .. } => {
                texts.extend(cells.iter().enumerate().map(|(cell, runs)| Words {
                    item,
                    cell,
                    words: ifpdf_view_help::spans_text(runs),
                    mark: None,
                }));
            }
            Item::Picture { .. } => {}
        }
    }
    texts
}

/// Where in the window the pointer is, logical pixels.
fn pointer(ctx: &EventCtx<'_>, state: &PointerState) -> Point {
    let LogicalPosition { x, y } = state.position.to_logical(ctx.scale_factor());
    Point::new(x, y)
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
    look::text_styles(&mut styles);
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
        LABEL.into(),
        LINK.into(),
        SECONDARY.into(),
        look::color::ON_CURRENT.into(),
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
        // The left button, or none named, as a touch; the right one is the page's menu alone.
        let left =
            |button: Option<PointerButton>| matches!(button, None | Some(PointerButton::Primary));
        match event {
            PointerEvent::Down(down) if right_press(down) => {
                if self.role == Role::Document && !ctx.is_active() {
                    let pointer = pointer(ctx, &down.state);
                    self.right_pressed(ctx.to_local(pointer));
                    ctx.request_paint_only();
                    ctx.submit_untyped_action(Box::new(MenuAsked(pointer)));
                }
            }
            PointerEvent::Down(down) if left(down.button) => {
                let pointer = pointer(ctx, &down.state);
                let at = ctx.to_local(pointer);
                self.held = None;
                if self.role == Role::Document {
                    let shift = down.state.modifiers.shift();
                    self.press(pointer, at, down.state.count, shift);
                    ctx.request_paint_only();
                } else if let Some(link) = self.link_at(at) {
                    self.held = Some(Held {
                        at: pointer,
                        pointer,
                        link: Some(link),
                        dragged: false,
                    });
                }
                if self.held.is_some() {
                    ctx.capture_pointer();
                }
            }
            PointerEvent::Move(PointerUpdate { current: state, .. })
                if ctx.is_active() && self.role == Role::Document =>
            {
                let pointer = pointer(ctx, state);
                let Some(held) = &mut self.held else {
                    return;
                };
                held.pointer = pointer;
                held.dragged |= (pointer - held.at).hypot() > THRESHOLD;
                if !held.dragged {
                    return;
                }
                let at = self.inside(pointer);
                if self.reach(at.unwrap_or_else(|| ctx.to_local(pointer))) {
                    ctx.request_paint_only();
                }
                if self.pull().is_some() {
                    ctx.request_anim_frame();
                }
            }
            PointerEvent::Up(PointerButtonEvent { button, state, .. })
                if ctx.is_active() && left(*button) =>
            {
                // Let go over another link, it opens nothing, as a `Link`.
                let at = ctx.local_position(state.position);
                let link = (self.held.take())
                    .filter(|held| !held.dragged)
                    .and_then(|held| held.link);
                if let Some(link) = link.filter(|link| self.link_at(at).as_ref() == Some(link)) {
                    ctx.submit_action::<Open>(Open(link.1));
                }
            }
            _ => {}
        }
    }

    /// Up and Down go over the lines of the contents, one stop of Tab.
    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if self.role == Role::Navigation {
            strip::step(ctx, event, Axis::Vertical, &Vec::from_iter(self.links()));
        }
    }

    fn on_anim_frame(
        &mut self,
        ctx: &mut UpdateCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        interval: u64,
    ) {
        let (Some(scroll), Some(speed)) = (self.scroll, self.pull()) else {
            return;
        };
        let by = speed * Duration::from_nanos(interval).as_secs_f64().min(PULL_STEP);
        ctx.mutate_later(scroll, move |mut scroll| {
            Scroll::by(&mut scroll.downcast::<Scroll<Sheet>>(), by);
        });
        ctx.request_anim_frame();
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            // The one time the toolkit tells what a widget stands in.
            Update::WidgetAdded => {
                self.scroll = ctx.nearest_ancestor::<Scroll<Sheet>>().map(|(_, id)| id);
                let own = ctx.widget_id();
                if let Some(scroll) = self.scroll {
                    ctx.mutate_later(scroll, move |mut scroll| {
                        let mut scroll = scroll.downcast::<Scroll<Sheet>>();
                        Scroll::tell(&mut scroll, Some((own, Sheet::told)));
                    });
                }
            }
            // The one end of every held press: let go, the window left, another button let go.
            Update::ActiveChanged(false) => self.held = None,
            _ => {}
        }
    }

    /// A text cursor over a text of the page and during a drag; over a link the arrow, as over a
    /// `Link`.
    fn get_cursor(&self, ctx: &QueryCtx<'_>, pos: Point) -> CursorIcon {
        let at = ctx.to_local(pos);
        let on_text = || {
            let place = self.laid.as_ref().map(|laid| laid.item(at.y));
            place.is_some_and(|(item, inside)| inside && self.text_at(item, at).is_some())
        };
        let dragged = self.held.as_ref().is_some_and(|held| held.dragged);
        let page = self.role == Role::Document;
        if dragged || (page && self.link_at(at).is_none() && on_text()) {
            CursorIcon::Text
        } else {
            CursorIcon::Default
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for part in &mut self.parts {
            ctx.register_child(&mut part.pod);
        }
    }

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
        self.tall = size.height;
        let Some(laid) = &self.laid else {
            return;
        };
        let links = laid.texts.iter().flat_map(|text| {
            let links = text.links.iter();
            links.map(|(bytes, _)| text.boxes(bytes))
        });
        let links = Vec::from_iter(links);
        for part in &mut self.parts {
            let boxes = match part.what {
                What::Title(_) => {
                    let words = laid.texts.iter().filter(|text| match text.of {
                        Of::Words { item, .. } => item == 0,
                        _ => false,
                    });
                    words
                        .flat_map(|text| text.boxes(&(0..usize::MAX)))
                        .collect()
                }
                What::Link { .. } => {
                    let lines = links.get(part.nth).into_iter().flatten();
                    lines.map(|line| line.inflate(AROUND, 0.0)).collect()
                }
                What::Picture { .. } => Vec::from_iter(laid.pictures.get(part.nth).copied()),
            };
            let place = boxes.iter().copied().reduce(|a, b| a.union(b));
            let place = place.unwrap_or(Rect::ZERO);
            let (own, _) = ctx.get_raw_mut(&mut part.pod);
            let inside = boxes.iter().map(|line| *line - place.origin().to_vec2());
            own.boxes = inside.collect();
            ctx.run_layout(&mut part.pod, place.size());
            ctx.place_child(&mut part.pod, place.origin());
        }
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let band = self.shown().map(Band::ahead);
        self.draw(painter, band);
        self.painted = band;
    }

    fn accessibility_role(&self) -> Role {
        self.role
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_label(self.name.clone());
        if self.role == Role::Navigation {
            // Its lines say themselves.
            return;
        }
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
    }

    fn children_ids(&self) -> ChildrenIds {
        self.parts.iter().map(|part| part.pod.id()).collect()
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
    search: WidgetPod<TextBox>,
    smaller: WidgetPod<IconButton>,
    larger: WidgetPod<IconButton>,
    /// The link to the page on the site; none with no site.
    web: Option<WidgetPod<Link>>,
    english: WidgetPod<Button>,
    russian: WidgetPod<Button>,
    contents: WidgetPod<Scroll<Sheet>>,
    /// The sheet in the contents.
    links: WidgetId,
    page: WidgetPod<Scroll<Sheet>>,
}

impl Widget for HelpRoot {
    type Action = ();

    /// A press that opens a page, on a button of the bar or in the contents, leaves no focus
    /// outside the page: the next keys are the page's. Of the buttons a key presses, EN and RU
    /// keep it; Back and Forward give it to the page ([`turn`]).
    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let buttons = [&self.back, &self.forward, &self.english, &self.russian];
        let target = ctx.target();
        let web = self.web.as_ref().is_some_and(|web| web.id() == target);
        let opens = target == self.links || web || buttons.map(WidgetPod::id).contains(&target);
        if matches!(event, PointerEvent::Up(_)) && opens && ctx.has_focus_target() {
            ctx.resign_focus();
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.back);
        ctx.register_child(&mut self.forward);
        ctx.register_child(&mut self.search);
        ctx.register_child(&mut self.smaller);
        ctx.register_child(&mut self.larger);
        if let Some(web) = &mut self.web {
            ctx.register_child(web);
        }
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
        let right = match &mut self.web {
            Some(web) => {
                let fit = ctx.compute_size(web, SizeDef::fit(room), room.into());
                let x = right - GAP - fit.width;
                ctx.run_layout(web, fit);
                ctx.place_child(web, Point::new(x, (BAR - fit.height) / 2.0));
                x
            }
            None => right,
        };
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
        let page = Size::new((size.width - column - RULE).max(0.0), height);
        ctx.run_layout(&mut self.page, page);
        ctx.place_child(&mut self.page, Point::new(column + RULE, BAR));
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let size = ctx.content_box().size();
        painter.fill_rect(ctx.content_box(), WINDOW);
        let under_bar = Rect::new(0.0, BAR - RULE, size.width, BAR);
        painter.fill_rect(under_bar, DIVIDER);
        let column = column(self.size, size.width);
        let between = Rect::new(column, BAR, column + RULE, size.height);
        painter.fill_rect(between, DIVIDER);
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        // In the order Tab follows: back, forward, the search field, smaller, larger, the link
        // to the site, EN, RU.
        let before = [
            self.back.id(),
            self.forward.id(),
            self.search.id(),
            self.smaller.id(),
            self.larger.id(),
        ];
        let after = [
            self.english.id(),
            self.russian.id(),
            self.contents.id(),
            self.page.id(),
        ];
        let web = self.web.as_ref().map(WidgetPod::id);
        let ids: Vec<WidgetId> = before.into_iter().chain(web).chain(after).collect();
        ChildrenIds::from_slice(&ids)
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("HelpRoot", id = id.trace())
    }
}

/// A step between two pages, kept at the one shown.
struct Step {
    /// The page at its other end.
    page: String,
    /// The link of the page left by which it was made, with the keys or a screen reader: its number among
    /// that page's links, and the page it leads to. Back gives it the focus again.
    link: Option<(usize, String)>,
}

/// What the window keeps beside its widgets.
pub(crate) struct State {
    help: &'static Help,
    /// What the program offered at the last look ([`take_offer`]): the index is of it.
    offer: Offer,
    /// The keys the page shows: another `Arc` is another offer.
    keys: Arc<Shortcuts>,
    /// The window's own language.
    language: Language,
    /// The size of its text, percent, as the program had it at the last look.
    size: u32,
    platform: Platform,
    app: String,
    since: Option<u32>,
    /// The program's site and the link to it in the bar.
    site: Option<(&'static str, WidgetId)>,
    /// The page shown, the steps behind and ahead of it.
    page: String,
    behind: Vec<Step>,
    ahead: Vec<Step>,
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
    /// The program's site ([`crate::Identity::site`]); none: no link to the help there.
    pub site: Option<&'static str>,
    pub platform: Platform,
    pub runner: Runner,
    pub cache: Cache,
}

/// A text of the window in `language`; its id when no table has it.
fn text(texts: &Texts, language: &Language, id: &str) -> String {
    (texts.get(language, &TextKey::message(id), &[])).unwrap_or_else(|| id.to_string())
}

fn button(words: String, tag: WidgetTag<Button>) -> WidgetPod<Button> {
    let label = look::label(words).with_style(StyleProperty::FontSize(TEXT_SIZE));
    let button = Button::new(NewWidget::new(label).with_props(ContentColor::new(LABEL)));
    NewWidget::new(button).with_tag(tag).to_pod()
}

/// The title of a step of the text's size with its key, in `language`.
fn step_title(
    texts: &Texts,
    language: &Language,
    (keys, platform): (&Shortcuts, Platform),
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
        ("chord", keys.chord_text(*chord, platform)),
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
    let find = text(texts, &language, "help-search");
    let area = TextEdit::new("")
        .named(&find)
        .with_word_wrap(false)
        .with_style(StyleProperty::FontSize(TEXT_SIZE));
    let search = TextBox::new(NewWidget::new(area))
        .with_placeholder(find)
        .with_clip(true);
    let search = search.padded(Padding {
        top: SEARCH_PAD.0.px(),
        bottom: SEARCH_PAD.0.px(),
        left: SEARCH_PAD.1.px(),
        right: SEARCH_PAD.1.px(),
    });
    // Titled and enabled by [`show`]; made enabled, as [`IconButton::set`] says.
    let icon = |icon, tag| {
        let button = IconButton::new(icon, "", false, BUTTON, ICON);
        let button = NewWidget::new(button.focusable().tip(Side::Under));
        button.with_tag(tag).to_pod()
    };
    let page = Sheet::new(String::new(), Role::Document);
    let contents = Sheet::new(String::new(), Role::Navigation);
    let contents = NewWidget::new(contents).with_tag(CONTENTS_SHEET);
    let web = made.site.map(|site| {
        let start = ifpdf_view_help::site::web_address(site, START, language.tag());
        let link = Link::new(&text(texts, &language, "help-web"), start);
        NewWidget::new(link).with_tag(WEB).to_pod()
    });
    let root = HelpRoot {
        size: 1.0,
        back: button(text(texts, &language, "help-back"), BACK),
        forward: button(text(texts, &language, "help-forward"), FORWARD),
        search: search.with_tag(SEARCH_FIELD).to_pod(),
        smaller: icon(SMALLER_ICON, SMALLER),
        larger: icon(LARGER_ICON, LARGER),
        web,
        english: button("EN".to_string(), ENGLISH),
        russian: button("RU".to_string(), RUSSIAN),
        links: contents.id(),
        contents: NewWidget::new(Scroll::new(contents))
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
    let site = made.site.zip(root.web.as_ref().map(WidgetPod::id));
    let state = State {
        site,
        buttons,
        sizes,
        help: made.help,
        offer: Offer::default(),
        keys: Arc::default(),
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
        keys: &state.keys,
        language: state.language.clone(),
        platform: state.platform,
        app: &state.app,
        since: state.since,
    }
}

/// Keeps what the program offers now, and by which keys; the search's index goes with another.
/// Whether it is another.
fn take_offer(state: &mut State, session: &Session) -> bool {
    let offer = session.offer();
    let keys = session.shortcuts();
    if state.offer == offer && Arc::ptr_eq(&state.keys, keys) {
        return false;
    }
    state.offer = offer;
    state.keys = Arc::clone(keys);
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
    tree: &mut (impl Tree + Focus),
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
    open(tree, state, registrar, texts, (reference, None));
}

/// The page of `reference` shown by the offer kept, the one before kept behind with the link of it that
/// asked.
fn open(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    registrar: &Registrar,
    texts: &Texts,
    (reference, link): (&str, Option<usize>),
) {
    let page = state.help.target(reference, &state.offer);
    if !state.page.is_empty() && state.page != page {
        let step = Step {
            page: take_page(state),
            link: link.map(|nth| (nth, reference.to_string())),
        };
        state.behind.push(step);
        state.ahead.clear();
    }
    state.page = page;
    clear_query(tree, state);
    show(tree, state, registrar, texts, true);
}

fn take_page(state: &mut State) -> String {
    std::mem::take(&mut state.page)
}

/// Back or, where not `back`, Forward, by a key or a screen reader where `key`: the focus is then on the
/// link the page was left by, brought into view, or on the title. After the mouse it is nowhere, and the
/// next keys scroll the page.
fn turn(
    tree: &mut (impl Tree + Focus),
    state: &mut State,
    registrar: &Registrar,
    texts: &Texts,
    (back, key): (bool, bool),
) {
    let from = if back {
        &mut state.behind
    } else {
        &mut state.ahead
    };
    let Some(Step { page, link }) = from.pop() else {
        return;
    };
    let step = Step {
        page: std::mem::replace(&mut state.page, page),
        link: link.clone(),
    };
    let to = if back {
        &mut state.ahead
    } else {
        &mut state.behind
    };
    to.push(step);
    clear_query(tree, state);
    show(tree, state, registrar, texts, true);
    if !key {
        return;
    }
    let link = link.filter(|_| back);
    let link = link.and_then(|(nth, page)| tree.edit(PAGE, |sheet| sheet.widget.link(nth, &page)));
    match link {
        Some(link) if tree.focus(link) => tree.show_widget(link),
        _ => focus_title(tree),
    }
}

/// The focus on the title of the page shown, which a screen reader then says.
fn focus_title(tree: &mut (impl Tree + Focus)) {
    if let Some(title) = tree.edit(PAGE, |sheet| sheet.widget.title()) {
        tree.focus(title);
    }
}

fn clear_query(tree: &mut impl Tree, state: &mut State) {
    if !state.query.is_empty() {
        state.query.clear();
        tree.edit(SEARCH_FIELD, |mut input| {
            let mut area = TextBox::text_mut(&mut input);
            TextEdit::reset_text(&mut area, "");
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
    tree: &mut (impl Tree + Focus),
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
    let page = &state.page;
    tree.edit(PAGE, |mut sheet| {
        Sheet::set(&mut sheet, items, name, size, page)
    });
    if opened {
        tree.edit(PAGE_SCROLL, |mut scroll| Scroll::to_top(&mut scroll));
    }
    let line = tree.edit(CONTENTS_SHEET, |mut sheet| {
        Sheet::set(&mut sheet, contents, String::new(), size, page)
    });
    if let Some(line) = line {
        tree.focus(line);
    }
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
        let title = step_title(texts, &language, (&state.keys, state.platform), step);
        let enabled = step.from(state.size) != state.size;
        tree.edit(tag, |mut button| {
            IconButton::set(&mut button, title, enabled)
        });
    }
    if let Some((site, _)) = state.site {
        let page = Some(state.page.as_str());
        let address = site_address(state.help, &state.offer, site, page, &language);
        let words = text(texts, &language, "help-web");
        tree.edit(WEB, |mut link| Link::set(&mut link, words, address));
    }
    let russian = language.tag() == "ru";
    for (tag, current) in [(ENGLISH, !russian), (RUSSIAN, russian)] {
        tree.edit(tag, |mut button| {
            let color = if current { look::color::LIT } else { SECONDARY };
            let mut label = Button::child_mut(&mut button);
            label.insert_prop(ContentColor::new(color));
        });
    }
    tree.edit(SEARCH_FIELD, |mut input| {
        let find = text(texts, &language, "help-search");
        TextEdit::set_name(&mut TextBox::text_mut(&mut input), &find);
        TextBox::set_placeholder(&mut input, find);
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
        let language = state.language.tag();
        let (scene, scale, size) = match block {
            Block::Picture(scene) => {
                let parsed = (state.help.scene(scene)).map(ifpdf_view_help::parse_scene);
                let size = parsed.and_then(Result::ok);
                let size = size.map(|parsed| crate::scene::room(&parsed));
                (scene, scale, size)
            }
            Block::Diagram(id) => {
                let drawing = (state.help.diagram(id)).map(|diagram| diagram.drawing(language));
                let size =
                    drawing.map(|drawing| (f64::from(drawing.width), f64::from(drawing.height)));
                (id, diagram_scale(state.scale), size)
            }
            _ => continue,
        };
        let want = Asked {
            scene: scene.clone(),
            language: language.to_string(),
            scale,
        };
        let shown = if let Some(picture) = state.cache.get(&want) {
            Shown::drawn(&picture, want.scale)
        } else if let Some((width, height)) = size {
            asked.push(want);
            Shown::Drawing(Size::new(width, height))
        } else {
            Shown::Unavailable
        };
        state.pictures.insert(scene.clone(), shown);
    }
    state.waiting = asked.len();
    state.runner.open(asked);
}

/// What a screen reader says of the picture of `scene`, a scene or a diagram: its `alt` in the
/// window's language, if it has one; what the page shows, `unavailable`, where it is missing or the
/// scene does not parse.
fn alt(help: &Help, scene: &str, language: &Language, unavailable: &str) -> Option<String> {
    if let Some(diagram) = help.diagram(scene) {
        return Some(diagram.drawing(language.tag()).alt.clone());
    }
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
    let title = Item::text(vec![Run::plain(page.title.clone())], TITLE_SIZE, 0.0);
    let mut items = vec![title.bold().title()];
    let note = |runs: Vec<Run>| Item::text(runs, TEXT_SIZE, BLOCK_OVER).ground(Some(NOTE));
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
            Block::Heading(runs) => {
                items.push(Item::text(runs.clone(), HEADING_SIZE, HEADING_OVER).bold())
            }
            Block::Paragraph(runs) => items.push(Item::text(runs.clone(), TEXT_SIZE, BLOCK_OVER)),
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
                        Item::text(
                            runs.clone(),
                            TEXT_SIZE,
                            if n == 0 { BLOCK_OVER } else { NEXT_OVER },
                        )
                        .indent(INDENT)
                        .marker(Some(marker)),
                    );
                }
            }
            Block::Table { heads, rows } => {
                items.push(Item::Row {
                    cells: heads.clone(),
                    head: true,
                    before: BLOCK_OVER,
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
            Block::Picture(scene) | Block::Diagram(scene) => items.push(Item::Picture {
                scene: scene.clone(),
                alt: alt(help, scene, language, &unavailable),
                shown: pictures.get(scene).cloned().unwrap_or(Shown::Unavailable),
                unavailable: unavailable.clone(),
                before: PICTURE_OVER,
            }),
        }
    }
    let links = |items: &mut Vec<Item>, pages: &[(String, String)]| {
        for (n, (id, title)) in pages.iter().enumerate() {
            items.push(
                Item::text(
                    vec![Run::link(title.clone(), id.clone())],
                    TEXT_SIZE,
                    if n == 0 { BLOCK_OVER } else { NEXT_OVER },
                )
                .indent(INDENT)
                .marker(Some("•".to_string())),
            );
        }
    };
    // The pages under it that are all among the related are told there, once.
    if !(page.children.iter()).all(|under| page.related.contains(under)) {
        links(&mut items, &page.children);
    }
    if !page.related.is_empty() {
        items.push(
            Item::text(
                vec![Run::plain(text(texts, language, "help-related"))],
                HEADING_SIZE,
                HEADING_OVER,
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
            if n == 0 { 0.0 } else { HIT_OVER },
        ));
        items.push(
            Item::text(vec![Run::plain(hit.text.clone())], TEXT_SIZE, UNDER_TITLE)
                .brush(SECONDARY_BRUSH),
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
                UNDER_TITLE,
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
    tree: &mut (impl Tree + Focus),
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
                    let shown = Shown::drawn(&picture, asked.scale);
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

/// The address the link to the site opens, if `action` of `widget` is its press: that of the page
/// shown, in the window's language.
pub(crate) fn web(state: &State, (widget, action): (WidgetId, &ErasedAction)) -> Option<String> {
    let (site, link) = state.site?;
    let pressed = widget == link && action.is::<ButtonPress>();
    pressed.then(|| {
        let page = Some(state.page.as_str());
        site_address(state.help, &state.offer, site, page, &state.language)
    })
}

/// What a key of the window's own ([`key`]) asks further.
pub(crate) struct Own {
    /// The text to put on the clipboard.
    pub copy: Option<String>,
}

/// How far `event` scrolls the page: down and up by a page of it or by a line, to its
/// start and end; none for any other key.
fn scrolls(event: &KeyboardEvent, page: f64) -> Option<f64> {
    let shift = event.modifiers == Modifiers::SHIFT;
    if event.state != KeyState::Down || !(event.modifiers.is_empty() || shift) {
        return None;
    }
    match &event.key {
        Key::Character(text) if text == " " => Some(if shift { -page } else { page }),
        Key::Named(NamedKey::PageDown) => Some(page),
        Key::Named(NamedKey::PageUp) => Some(-page),
        Key::Named(NamedKey::ArrowDown) => Some(LINE),
        Key::Named(NamedKey::ArrowUp) => Some(-LINE),
        Key::Named(NamedKey::Home) => Some(f64::MIN),
        Key::Named(NamedKey::End) => Some(f64::MAX),
        _ => None,
    }
}

/// The page scrolled by a key no widget took, its title or one of its links with the focus too, unless the contents
/// have it, whose scroll it is then at the end too, or a text field has; Space is also the button's that
/// has it. Whether the key is one that scrolls.
fn scroll(root: &mut RenderRoot, event: &KeyboardEvent) -> bool {
    let own =
        |tag: WidgetTag<Scroll<Sheet>>| (root.get_widget_with_tag(tag)).map(|scroll| scroll.id());
    let focused = root.focused_widget();
    let space = matches!(event.key, Key::Character(_));
    let on_part = |tag: WidgetTag<Sheet>| {
        let sheet = root.get_widget_with_tag(tag);
        sheet.is_some_and(|sheet| {
            let mut parts = sheet.inner().parts.iter();
            parts.any(|part| focused == Some(part.pod.id()))
        })
    };
    let page = focused.is_none() || focused == own(PAGE_SCROLL) || on_part(PAGE);
    let contents =
        focused.is_some_and(|id| own(CONTENTS_SCROLL) == Some(id)) || on_part(CONTENTS_SHEET);
    if (space && !page) || contents {
        return false;
    }
    root.edit_widget_with_tag(PAGE_SCROLL, |mut page| {
        let by = scrolls(event, page.ctx.border_box().height());
        if let Some(by) = by {
            Scroll::by(&mut page, by);
        }
        by.is_some()
    })
}

/// A key press that no widget of the window took: the page scrolled ([`scroll`]), all of it
/// selected, or the text of the selection given to be copied; none for any other, and while a text
/// field has the keys, also when it lets one go by, as when an input method composes. A held key
/// copies once, as in a field.
pub(crate) fn key(root: &mut RenderRoot, event: &KeyboardEvent) -> Option<Own> {
    if crate::keys::focused_text(root).is_some() {
        return None;
    }
    if scroll(root, event) {
        return Some(Own { copy: None });
    }
    let chord = Chord::new(
        crate::keys::mods(event.modifiers),
        crate::keys::letter(event, Platform::current())?,
    );
    let copy = match chord {
        HELP_SELECT_ALL => {
            root.edit_widget_with_tag(PAGE, |mut sheet| {
                sheet.widget.selection = help_select::all(&sheet.widget.texts);
                sheet.ctx.request_paint_only();
            });
            None
        }
        HELP_COPY if event.repeat => None,
        HELP_COPY => root.edit_widget_with_tag(PAGE, |sheet| sheet.widget.copied()),
        _ => return None,
    };
    Some(Own { copy })
}

/// The text Copy of a menu takes of the page ([`edits`]).
pub(crate) fn copied(root: &RenderRoot) -> Option<String> {
    let page = root.get_widget_with_tag(PAGE);
    let page = page.filter(|_| crate::keys::focused_text(root).is_none());
    page.and_then(|page| page.inner().copied())
}

/// Asks for the menu of the page, by the key; whether the window has a page.
pub(crate) fn ask_menu(root: &mut RenderRoot) -> bool {
    let page = root.get_widget_with_tag(PAGE).is_some();
    if page {
        root.edit_widget_with_tag(PAGE, |mut page| Sheet::ask_menu(&mut page));
    }
    page
}

/// Whether Copy and Select All of the Edit menu do something to the help page: the page selected any
/// time, for each has its title, and the selection copied when it gives something ([`key`]). Neither
/// where no page is, and while a text field has the keys.
pub(crate) fn edits(root: &RenderRoot) -> [bool; 2] {
    let page = root.get_widget_with_tag(PAGE).is_some();
    let page = page && crate::keys::focused_text(root).is_none();
    [copied(root).is_some(), page]
}

/// A press or a typed key of the window's own: back, forward, `EN | RU`, a link, the search; the
/// command a button of the text's size asks for.
pub(crate) fn act(
    tree: &mut (impl Tree + Focus),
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
        // A sheet's own is a press of the mouse, which leaves the focus nowhere; a part's is a
        // key's or a screen reader's.
        let sheets = [PAGE, CONTENTS_SHEET];
        let by_mouse = sheets.map(|sheet| tree.edit(sheet, |sheet| sheet.ctx.widget_id()));
        let by_mouse = by_mouse.contains(&widget);
        let link = tree.edit(PAGE, |sheet| {
            sheet.widget.links().position(|link| link == widget)
        });
        // A line of the contents with the focus keeps it: a reader hears it anew, as the current page.
        let keeps = link.is_none() && tree.focused() == Some(widget);
        // A hit is no link of the page.
        let of_page = link.filter(|_| state.query.trim().is_empty());
        open(tree, state, registrar, texts, (&page, of_page));
        if !by_mouse && !keeps {
            focus_title(tree);
        }
        return None;
    }
    let press = action.downcast_ref::<ButtonPress>()?;
    let key = press.button.is_none();
    let [back, forward, english, russian] = state.buttons;
    if widget == back || widget == forward {
        turn(tree, state, registrar, texts, (widget == back, key));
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
        Button, HELP_TEXT_SIZE, Invocation, Language, Offer, Platform, Registrar, ViewExtension,
    };
    use ifpdf_view_help::{Help, Span as Run};
    use masonry::accesskit::{Action, ActionRequest, AriaCurrent, Node, Role, TreeId};
    use masonry::app::VisualLayerKind;
    use masonry::core::keyboard::{Code, Key as Logical, KeyState, NamedKey};
    use masonry::core::{
        BrushIndex, ErasedAction, KeyboardEvent, Modifiers, NewWidget, PointerButton, TextEvent,
        Widget, WidgetMut, WidgetTag, WindowEvent,
    };
    use masonry::dpi::PhysicalSize;
    use masonry::imaging::record::{Command, Draw, Scene};
    use masonry::imaging::{PaintSink, Painter};
    use masonry::kurbo::{Point, Rect, Shape, Size, Vec2};
    use masonry::parley::{Affinity, Cursor, Layout, Selection};
    use masonry::widgets::ButtonPress;
    use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};
    use serde_json::{Value, json};

    use super::{
        BACK, BAR, Badge, CELL, CONTENTS_SCROLL, CONTENTS_SHEET, ENGLISH, FORWARD, HEADING_SIZE,
        HelpRoot, INDENT, Item, LARGER, MARGIN, Made, Of, Open, PAGE, PAGE_SCROLL, RUSSIAN,
        SEARCH_FIELD, SMALLER, Sheet, Shown, State, TEXT_SIZE, WEB, act, baseline, edits, go, key,
        refresh, root, show, site_address, text, web,
    };
    use crate::callout::Target;
    use crate::help_pictures::{Asked, Cache, Runner};
    use crate::keys::{Edit, edit};
    use crate::scene::Picture;
    use crate::settings_window::WINDOW;
    use crate::shell::Shell;
    use crate::testing::{
        default_property_set, down_at, give, nodes_of, press_at, reader, rect_in, text_menu,
        texts_named, up_at,
    };
    use crate::view::tests::Stub;
    use crate::widgets::icon::{IconButton, Pressed};
    use crate::widgets::scroll::Scroll;
    use crate::widgets::tool_menu::ToolMenu;

    /// The site the test windows have.
    const SITE: &str = "https://ifpdf.app";

    /// The fixture tree of `tests/fixtures/help`: a page of every block kind and a page under it.
    fn fixture() -> &'static Help {
        let files: [(&str, &[u8]); 8] = [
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
            (
                "scenes/settings.txt",
                include_bytes!("../tests/fixtures/help/scenes/settings.txt"),
            ),
            (
                "diagrams/gap.en.webp",
                include_bytes!("../tests/fixtures/help/diagrams/gap.en.webp"),
            ),
            (
                "diagrams/gap.ru.webp",
                include_bytes!("../tests/fixtures/help/diagrams/gap.ru.webp"),
            ),
            (
                "diagrams/gap.txt",
                include_bytes!("../tests/fixtures/help/diagrams/gap.txt"),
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
            callouts: [[26.0, 16.0, 54.0, 44.0], [236.0, 136.0, 264.0, 164.0]]
                .map(|rect| Target { rect, side: None })
                .to_vec(),
        }
    }

    /// The page of every block kind, English, Linux, 900 × 600; its picture kept, so its two
    /// callouts' badges stand beside their targets.
    fn pictured() -> TestHarness<HelpRoot> {
        pictured_with().1
    }

    /// [`pictured`], with the program and the window's state.
    fn pictured_with() -> (Shell, TestHarness<HelpRoot>, State) {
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
            site: Some(SITE),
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
        (shell, harness, state)
    }

    /// the page as it opens.
    #[test]
    fn help_1_page() {
        let mut harness = pictured();
        assert_render_snapshot!(harness, "help_1_page");
    }

    /// a selection from the paragraph to the note, its ground over the head's
    /// and the note's and under the texts, a list's marks in it.
    #[test]
    fn help_2_selected() {
        let mut harness = pictured();
        let note = items(&mut harness, |item| {
            matches!(
                item,
                Item::Text {
                    ground: Some(_),
                    ..
                }
            )
        })[0];
        select(&mut harness, (1, 0, 0), (note, 0, usize::MAX));
        assert_render_snapshot!(harness, "help_2_selected");
    }

    /// The window of `help` in English, `size` logical pixels, not opened at a page yet; the
    /// fixture's picture is kept, so nothing is asked of the pictures' thread.
    fn window(
        shell: &Shell,
        help: &'static Help,
        size: (u32, u32),
    ) -> (TestHarness<HelpRoot>, State) {
        window_of(shell, help, size, Some(SITE))
    }

    /// [`window`] of a program with `site`.
    fn window_of(
        shell: &Shell,
        help: &'static Help,
        size: (u32, u32),
        site: Option<&'static str>,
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
            site,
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

    /// The window of the fixture at its page of every block kind.
    fn blocks(shell: &Shell, size: (u32, u32)) -> (TestHarness<HelpRoot>, State) {
        let (mut harness, mut state) = window(shell, fixture(), size);
        let (registrar, texts) = (shell.registrar(), shell.texts());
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
        (harness, state)
    }

    /// The page's items that are `such`.
    fn items(harness: &mut TestHarness<HelpRoot>, such: impl Fn(&Item) -> bool) -> Vec<usize> {
        harness.edit_widget(PAGE, |sheet| {
            let items = sheet.widget.items.iter().enumerate();
            items
                .filter(|(_, item)| such(item))
                .map(|(n, _)| n)
                .collect()
        })
    }

    /// The words of a text of the page.
    fn words_of(harness: &mut TestHarness<HelpRoot>, item: usize, cell: usize) -> String {
        harness.edit_widget(PAGE, |sheet| {
            let mut texts = sheet.widget.texts.iter();
            let text = texts.find(|text| (text.item, text.cell) == (item, cell));
            text.expect("a text there").words.clone()
        })
    }

    /// Where in the window the cursor stands before byte `byte` of a text of the page (item, cell,
    /// byte), by the layout's own geometry.
    fn point(
        harness: &mut TestHarness<HelpRoot>,
        (item, cell, byte): (usize, usize, usize),
    ) -> Point {
        harness.edit_widget(PAGE, |sheet| {
            let laid = sheet.widget.laid.as_ref().expect("the sheet is laid out");
            let mut texts = laid.texts.iter();
            let text = texts.find(|text| text.of == Of::Words { item, cell });
            let text = text.expect("a text there");
            let cursor = Cursor::from_byte_index(&text.layout, byte, Affinity::Downstream);
            let line = cursor.geometry(&text.layout, 0.0);
            let at = Point::new(line.x0, line.y0.midpoint(line.y1));
            sheet.ctx.to_window(at + text.at.to_vec2())
        })
    }

    /// The left button pressed at one place of the page, dragged to another and let go.
    fn select(
        harness: &mut TestHarness<HelpRoot>,
        from: (usize, usize, usize),
        to: (usize, usize, usize),
    ) {
        let (from, to) = (point(harness, from), point(harness, to));
        harness.mouse_move(from);
        down_at(harness, from, Button::Primary, false, 1);
        harness.mouse_move(to);
        up_at(harness, to, Button::Primary, false, 1);
    }

    /// What Copy would give.
    fn copied(harness: &mut TestHarness<HelpRoot>) -> Option<String> {
        harness.edit_widget(PAGE, |sheet| sheet.widget.copied())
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

        // A column that shrinks the picture: its badges, which keep their size, stand off their
        // targets still, by the least gap as shown.
        let (mut harness, mut state) = window(&shell, fixture(), (500, 700));
        let (registrar, texts) = (shell.registrar(), shell.texts());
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
        harness.edit_widget(PAGE, |sheet: WidgetMut<'_, Sheet>| {
            let laid = sheet.widget.laid.as_ref().expect("the sheet is laid out");
            let (shown, targets) = (laid.pictures[0], picture().callouts);
            let shrink = shown.width() / 320.0;
            assert!((0.6..0.7).contains(&shrink), "{shrink}");
            assert_eq!(laid.badges.len(), targets.len());
            for ((place, _), target) in laid.badges.iter().zip(targets) {
                let [x0, y0, x1, y1] = target.rect.map(|edge| edge * shrink);
                let target = Rect::new(x0, y0, x1, y1) + shown.origin().to_vec2();
                let near = Point::new(
                    place.center.x.clamp(target.x0, target.x1),
                    place.center.y.clamp(target.y0, target.y1),
                );
                let gap = place.center.distance(near) - Badge::REACH;
                assert!(gap >= 8.0, "{gap}");
            }
        });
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
        sheet.hold(vec![Item::Row {
            cells: cells.map(|word| vec![Run::plain(word)]).to_vec(),
            head: false,
            before: 0.0,
        }]);
        let root = NewWidget::new(sheet);
        let harness = TestHarness::create_with_size(default_property_set(), root, (320, 200));
        let root = harness.root_widget();
        let laid = root.inner().laid.as_ref().expect("the sheet is laid out");
        let edges = laid.texts.iter().skip(1).map(|text| text.at.x);
        let edges: Vec<f64> = edges.chain([320.0 - MARGIN + CELL.0]).collect();
        let lines: Vec<usize> = laid.texts.iter().map(|text| text.layout.len()).collect();
        assert!(
            lines[2] > 1 && lines[3] == 1,
            "lines of each word: {lines:?}"
        );
        for (text, next) in laid.texts.iter().zip(edges) {
            let room = next - text.at.x - 2.0 * CELL.0;
            for line in text.layout.lines() {
                let wide = f64::from(line.metrics().advance);
                assert!(wide <= room, "{wide} in {room}");
            }
        }
    }

    /// a table's columns go by what stands in them. Where the longest words fit
    /// side by side none breaks, the column of more text is the wider, and every row has the same
    /// columns, which fill the sheet; a table after another text has its own.
    #[test]
    fn a_tables_columns_go_by_their_content() {
        let long = "What every printed ink covers, taken over the whole page at once";
        let table = [
            ["Misregistration", "What it does", "Range"],
            ["Trim", long, "Simulation"],
        ];
        let row = |(n, cells): (usize, [&str; 3])| Item::Row {
            cells: cells.map(|words| vec![Run::plain(words)]).to_vec(),
            head: n == 0,
            before: 0.0,
        };
        let mut items: Vec<Item> = table.into_iter().enumerate().map(row).collect();
        items.push(Item::text(vec![Run::plain("Between")], TEXT_SIZE, 0.0));
        items.push(row((0, ["A", "B", long])));
        for size in [1.0, 2.0] {
            let width = (380.0 * size) as u32;
            let mut sheet = Sheet::new("table".to_string(), Role::Document);
            sheet.size = size;
            sheet.hold(items.clone());
            let root = NewWidget::new(sheet);
            let harness = TestHarness::create_with_size(default_property_set(), root, (width, 900));
            let root = harness.root_widget();
            let laid = root.inner().laid.as_ref().expect("the sheet is laid out");
            for (text, words) in laid.texts.iter().zip(&root.inner().texts) {
                for line in text.layout.lines() {
                    let end = line.text_range().end;
                    let whole = end == words.words.len() || words.words[..end].ends_with(' ');
                    assert!(whole, "{:?} broken at {end}, size {size}", words.words);
                }
            }
            let lefts: Vec<f64> = laid.texts.iter().map(|text| text.at.x).collect();
            assert_eq!(lefts[..3], lefts[3..6], "the rows' columns");
            let right = f64::from(width) - MARGIN + CELL.0;
            let wide = [lefts[1] - lefts[0], lefts[2] - lefts[1], right - lefts[2]];
            assert!(wide[1] > wide[0] && wide[1] > wide[2], "{wide:?}");
            assert_ne!(lefts[..3], lefts[7..], "the other table's");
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
        let [smaller, web] = [
            harness.get_widget(SMALLER).id(),
            harness.get_widget(WEB).id(),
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
        assert_eq!(focused(&harness), Some(web), "Tab over the disabled");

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
        let search =
            |language: &str| [text(shell.texts(), &Language::new(language), "help-search")];
        assert_eq!(texts_named(&mut harness), search("en"));
        let russian: ErasedAction = Box::new(ButtonPress { button: None });
        let button = (state.buttons[3], &russian);
        let (registrar, texts) = (shell.registrar(), shell.texts());
        act(&mut harness, &mut state, registrar, texts, button);
        assert_eq!(names(&mut harness), of("ru"));
        assert_eq!(texts_named(&mut harness), search("ru"));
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
            site: Some(SITE),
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
                .filter(|node| node.role() == Role::Image)
                .map(|node| {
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

        let drawn = Shown::drawn(&picture(), 100);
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

    /// A diagram stands in the page at one size on any display, its room kept from its header while
    /// it is decoded; the display's scale chooses the pixels alone. So does a scene of the Settings
    /// window, whose room is that window's, not the scene's.
    #[test]
    fn a_diagram_keeps_its_room() {
        let shell = shell();
        let (registrar, texts, session) = (shell.registrar(), shell.texts(), shell.session());
        for (scale, pixels) in [(1.25, 120), (3.0, 240)] {
            let (mut harness, mut state) = window(&shell, fixture(), (900, 600));
            state.runner = Runner::new(Box::new(|asked, cancel| {
                let Some(text) = fixture().scene(&asked.scene) else {
                    return crate::app::help_picture(fixture(), asked, cancel);
                };
                let scene = ifpdf_view_help::parse_scene(text).expect("the scene parses");
                let look = crate::scene::Look {
                    language: ifpdf_view_commands::Language::new(&asked.language),
                    scale: f64::from(asked.scale) / 100.0,
                };
                crate::scene::draw_scene(&scene, &[], Arc::new(Stub), &look, cancel)
                    .map_err(|error| error.to_string())
            }));
            go(
                &mut harness,
                &mut state,
                session,
                registrar,
                texts,
                "second",
                scale,
            );
            let [room, kept] = ["gap", "settings"].map(|id| match state.pictures[id] {
                Shown::Drawing(room) => room,
                _ => panic!("{id} is not drawn yet"),
            });
            let start = crate::hang_tests::start();
            while state.waiting > 0 {
                start.check("the pictures come");
                std::thread::sleep(std::time::Duration::from_millis(5));
                let now = Instant::now();
                refresh(&mut harness, &mut state, session, registrar, texts, now);
            }
            let Shown::Drawn { image, size, .. } = &state.pictures["gap"] else {
                panic!("it is not drawn at {scale}");
            };
            assert_eq!((room, *size), (Size::new(120.0, 80.0), room), "at {scale}");
            assert_eq!(image.image.width, pixels, "at {scale}");
            let Shown::Drawn { size, .. } = &state.pictures["settings"] else {
                panic!("the settings are not drawn at {scale}");
            };
            let off = (size.width - kept.width)
                .abs()
                .max((size.height - kept.height).abs());
            assert!(off <= 1.0 / scale, "{kept} kept, {size} drawn at {scale}");
        }
    }

    const NUMBERS: &[u8] = b"---\ncovers: tool:view.tape\nextension: acme.numbers\n---\n\
        # Numbers\n\nText.\n";
    /// The title of [`crate::testing::acme::WINDOW`], which All Commands alone lists.
    const BOARD: &str = "Board Window";

    /// What the page's sheet says, a text a line.
    fn said(harness: &mut TestHarness<HelpRoot>) -> Vec<String> {
        let words = |runs: &[Run]| ifpdf_view_help::spans_text(runs);
        harness.edit_widget(PAGE, |sheet| {
            (sheet.widget.items.iter())
                .filter_map(|item| match item {
                    Item::Text { runs, .. } => Some(words(runs)),
                    Item::Row { cells, .. } => Some(
                        cells
                            .iter()
                            .map(|cell| words(cell))
                            .collect::<Vec<_>>()
                            .join(" "),
                    ),
                    _ => None,
                })
                .collect()
        })
    }

    /// the window goes by what the program offers now. Open at All Commands, the
    /// command left out goes at the refresh after, the scroll as it was; with the same offer nothing
    /// is built anew. The first page of a window just made is chosen by the session's, and a page
    /// opened after another offer leaves no index of the one before.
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
            entries: &[],
            contents: &[(None, "numbers\n")],
            diagrams: &[],
        };
        let help: &'static Help = Box::leak(Box::new(Help::joined(&[added]).expect("it joins")));
        let window = |shell: &Shell| {
            let made = Made {
                help,
                app: "ifPDF View".to_string(),
                since: None,
                site: Some(SITE),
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
        let has = |lines: &[String]| lines.iter().any(|line| line.contains(BOARD));

        let mut first = window(&shell);
        open(&shell, &mut first, "tool:view.tape");
        assert_eq!(first.1.page, "numbers", "the module's page");
        open(&shell, &mut first, ifpdf_view_help::ALL_COMMANDS);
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
            withheld: vec![acme::WINDOW],
            pages_of_view: vec![acme::ID],
            ..Default::default()
        });
        shell.poll();
        round(&shell, &mut first);
        assert!(!has(&said(&mut first.0)), "gone from the open page");
        assert_eq!(top(&mut first), scrolled, "the page stands where it stood");
        let mark = vec![Item::text(vec![Run::plain("a mark")], TEXT_SIZE, 0.0)];
        first.0.edit_widget(PAGE, |mut sheet| {
            Sheet::set(&mut sheet, mark, String::new(), 1.0, "start");
        });
        round(&shell, &mut first);
        assert_eq!(said(&mut first.0), ["a mark"], "nothing built anew");

        let mut second = window(&shell);
        open(&shell, &mut second, "tool:view.tape");
        assert_eq!(second.1.page, "tape-measure", "View's page");

        provider.say(acme::Says::default());
        shell.poll();
        open(&shell, &mut second, ifpdf_view_help::ALL_COMMANDS);
        assert!(has(&find(&shell, &mut second, "board window")));
        provider.say(acme::Says {
            withheld: vec![acme::WINDOW],
            ..Default::default()
        });
        shell.poll();
        open(&shell, &mut second, "start");
        round(&shell, &mut second);
        assert!(
            !has(&find(&shell, &mut second, "board window")),
            "an index before it"
        );

        // The keys in effect are of the offer.
        let session = shell.open_window();
        let keys = |shell: &mut Shell, id: &str, settings: Value| {
            let id = id.to_string();
            shell.run(session, Invocation { id, settings });
        };
        let row = json!({ "command": "view.turn.clockwise" });
        let given = json!({ "row": row, "keys": "Primary+Shift+F7" });
        keys(&mut shell, "app.keys.give", given);
        keys(&mut shell, "app.keys.set", json!({ "id": "standard" }));
        let page = ifpdf_view_help::KEYBOARD_SHORTCUTS;
        open(&shell, &mut second, page);
        let title = said(&mut second.0)[0].clone();
        let found = |shell: &Shell, window: &mut Window, keys: &str| {
            find(shell, window, keys).contains(&title)
        };
        let shows = |(harness, _): &mut Window, keys: &str| {
            harness.edit_widget(PAGE, |sheet| {
                (sheet.widget.items.iter()).any(|item| match item {
                    Item::Row { cells, .. } => cells.iter().flatten().any(|run| run.text == keys),
                    _ => false,
                })
            })
        };
        assert!(!found(&shell, &mut second, "F7"));
        second.0.mouse_move(Point::new(600.0, 300.0));
        second.0.mouse_wheel(Vec2::new(0.0, -300.0));
        let scrolled = top(&mut second);
        assert!(scrolled < 0.0, "scrolled: {scrolled}");
        assert!(shows(&mut second, "Ctrl+R") && !shows(&mut second, "Ctrl+Shift+F7"));

        keys(&mut shell, "app.keys.set", json!({ "id": "1" }));
        round(&shell, &mut second);
        assert_eq!(top(&mut second), scrolled, "the page stands where it stood");
        assert!(shows(&mut second, "Ctrl+Shift+F7") && !shows(&mut second, "Ctrl+R"));
        assert!(found(&shell, &mut second, "F7"));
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
        sheet.hold(vec![item("Inks", "1."), item(long, "2."), item(long, "•")]);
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
        sheet.hold(vec![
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
        ]);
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

        // up to 4 px from its press a link opens; a drag opens nothing, also
        // when it comes back, nor does a press with Shift, which takes up to the link.
        let selected = |harness: &mut TestHarness<Sheet>| {
            harness.edit_root_widget(|sheet| sheet.widget.copied())
        };
        let opened = |harness: &mut TestHarness<Sheet>| {
            harness.pop_action::<Open>().map(|(Open(page), _)| page)
        };
        let start = lower.center();
        for (away, let_go, page) in [(3.0, 3.0, Some("start")), (6.0, 0.0, None)] {
            harness.mouse_move(start);
            down_at(&mut harness, start, Button::Primary, false, 1);
            harness.mouse_move(start + (away, 0.0));
            let end = start + (let_go, 0.0);
            harness.mouse_move(end);
            up_at(&mut harness, end, Button::Primary, false, 1);
            assert_eq!(opened(&mut harness).as_deref(), page, "{away} px away");
        }
        let before = Point::new(upper.x0, upper.center().y);
        let end = Point::new(lower.x1, start.y);
        press_at(&mut harness, before, Button::Primary, false, 1);
        press_at(&mut harness, end - (1.0, 0.0), Button::Primary, true, 1);
        assert_eq!(
            selected(&mut harness).as_deref(),
            Some("Tape Measure\nStart")
        );
        let _ = opened(&mut harness);
        press_at(&mut harness, start, Button::Primary, true, 1);
        assert_eq!(opened(&mut harness), None, "with Shift");

        // A later press of a series whose first opened another page finds no selection there.
        harness.edit_root_widget(|mut sheet| {
            let link = Item::text(vec![Run::link("Another page", "another")], TEXT_SIZE, 0.0);
            Sheet::set(&mut sheet, vec![link], String::new(), 1.0, "another");
        });
        let link = upper.center();
        for count in [2, 4] {
            press_at(&mut harness, link, Button::Primary, false, count);
            let after = (opened(&mut harness), selected(&mut harness));
            assert_eq!(after, (None, None), "press {count}");
        }
        press_at(&mut harness, link, Button::Primary, false, 1);
        assert_eq!(opened(&mut harness).as_deref(), Some("another"));
    }

    /// what a press and a drag take, by the places of the layout.
    #[test]
    fn a_press_and_a_drag_select() {
        let shell = shell();
        let (mut harness, _state) = blocks(&shell, (1000, 1000));
        let harness = &mut harness;
        let paragraph = words_of(harness, 1, 0);
        let rows = items(harness, |item| {
            matches!(item, Item::Row { head: false, .. })
        });
        let cell = words_of(harness, rows[0], 1);
        select(harness, (1, 0, 2), (rows[0], 1, 3));
        let text = copied(harness).expect("a selection");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], &paragraph[2..]);
        let first = words_of(harness, rows[0], 0);
        assert_eq!(lines[lines.len() - 1], format!("{first}\t{}", &cell[..3]));

        // The word "paragraph", from a place in it; the whole of it by a third press.
        let press = |harness: &mut TestHarness<HelpRoot>, byte, shift, count| {
            let at = point(harness, (1, 0, byte));
            harness.mouse_move(at);
            press_at(harness, at, Button::Primary, shift, count);
            copied(harness)
        };
        let word = 2..11;
        assert_eq!(&paragraph[word.clone()], "paragraph");
        assert_eq!(press(harness, 5, false, 1), None);
        assert_eq!(press(harness, 5, false, 2).as_deref(), Some("paragraph"));
        assert_eq!(
            press(harness, 0, true, 1).as_deref(),
            Some(&paragraph[..11])
        );
        assert_eq!(press(harness, 5, false, 3), Some(paragraph.clone()));
        assert_eq!(press(harness, 5, false, 1), None);
        let on = press(harness, 20, true, 1);
        assert_eq!(on.as_deref(), Some(&paragraph[5..20]), "after a click");

        // The middle button leaves the selection, and the right one ends a drag when let go.
        let at = point(harness, (rows[0], 0, 0));
        press_at(harness, at, Button::Middle, false, 1);
        assert_eq!(copied(harness), on);
        let [from, to, then] = [2, 11, 20].map(|byte| point(harness, (1, 0, byte)));
        down_at(harness, from, Button::Primary, false, 1);
        harness.mouse_move(to);
        press_at(harness, to, Button::Secondary, false, 1);
        harness.mouse_move(then);
        assert_eq!(copied(harness).as_deref(), Some("paragraph"));

        // Between the paragraph and the heading under it.
        let [low, high] = [(1, 0, paragraph.len()), (2, 0, 0)].map(|place| point(harness, place));
        let gap = Point::new(low.x, low.y.midpoint(high.y));
        for count in [1, 2, 3] {
            press_at(harness, gap, Button::Primary, false, count);
            assert_eq!(copied(harness), None, "press {count} in a gap");
        }
    }

    /// the selection and a drag in progress stay at another size of the text
    /// and when a picture becomes "Picture unavailable"; another page has none.
    #[test]
    fn a_selection_is_of_the_words() {
        let mut shell = shell();
        let (mut harness, mut state) = blocks(&shell, (1000, 2000));
        let last = *items(&mut harness, |_| true).last().expect("items");
        let end = words_of(&mut harness, last, 0).len();
        let [from, to] = [(1, 0, 2), (last, 0, end)].map(|place| point(&mut harness, place));
        harness.mouse_move(from);
        down_at(&mut harness, from, Button::Primary, false, 1);
        harness.mouse_move(to);
        let text = copied(&mut harness).expect("a selection");
        assert!(text.ends_with(&words_of(&mut harness, last, 0)), "{text}");
        let boxes = |harness: &mut TestHarness<HelpRoot>| {
            harness.edit_widget(PAGE, |sheet| sheet.widget.selected().last().copied())
        };

        (state.pictures).insert("two-callouts".to_string(), Shown::Unavailable);
        let (registrar, texts) = (shell.registrar(), shell.texts());
        show(&mut harness, &mut state, registrar, texts, false);
        // The drag goes on from where the page moved to, and back over the same place.
        let short = point(&mut harness, (last, 0, end - 1));
        harness.mouse_move(short);
        assert_ne!(copied(&mut harness).as_ref(), Some(&text), "the drag stays");
        let to = point(&mut harness, (last, 0, end));
        harness.mouse_move(to);
        assert_eq!(copied(&mut harness).as_ref(), Some(&text));
        up_at(&mut harness, to, Button::Primary, false, 1);
        resize(&mut shell, (&mut harness, &mut state), 200);
        assert_eq!(copied(&mut harness).as_ref(), Some(&text), "at 200 %");
        let to = point(&mut harness, (last, 0, 0));
        let drawn = boxes(&mut harness).expect("it is drawn");
        let top = harness.edit_widget(PAGE, |sheet| sheet.ctx.to_local(to));
        assert!(
            (drawn.y0..drawn.y1).contains(&top.y),
            "{drawn:?} at {top:?}"
        );

        let (registrar, texts) = (shell.registrar(), shell.texts());
        go(
            &mut harness,
            &mut state,
            shell.session(),
            registrar,
            texts,
            "second",
            1.0,
        );
        assert_eq!(copied(&mut harness), None, "another page");
    }

    /// Primary alone with A and with C, by the character or the key's place,
    /// when no text field has the keys.
    #[test]
    fn the_keys_of_the_page() {
        let shell = shell();
        let (mut harness, _state) = blocks(&shell, (1000, 1000));
        let primary = if cfg!(target_os = "macos") {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        };
        // Whether the key is the window's own, and the text it copies.
        let press =
            |harness: &mut TestHarness<HelpRoot>, (text, code): (&str, Code), modifiers, repeat| {
                let event = KeyboardEvent {
                    state: KeyState::Down,
                    key: Logical::Character(text.into()),
                    code,
                    modifiers,
                    repeat,
                    ..KeyboardEvent::default()
                };
                key(harness.render_root(), &event).map(|own| own.copy)
            };
        let (a, c) = (("a", Code::KeyA), ("c", Code::KeyC));
        let title = words_of(&mut harness, 0, 0);
        for (a, c) in [(a, c), (("ф", Code::KeyA), ("с", Code::KeyC))] {
            let at = point(&mut harness, (0, 0, 0));
            press_at(&mut harness, at, Button::Primary, false, 1);
            let nothing = press(&mut harness, c, primary, false);
            assert_eq!(nothing, Some(None), "after a click");
            assert_eq!(press(&mut harness, a, primary, false), Some(None));
            let text = press(&mut harness, c, primary, false).flatten();
            let text = text.expect("the page");
            assert!(text.starts_with(&format!("{title}\nA paragraph")), "{text}");
            assert_eq!(press(&mut harness, c, primary, true), Some(None), "held");
        }
        let shift = primary | Modifiers::SHIFT;
        assert_eq!(press(&mut harness, ("A", Code::KeyA), shift, false), None);

        harness.mouse_move_to_unchecked(SEARCH_FIELD);
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        for of in [a, c] {
            assert_eq!(press(&mut harness, of, primary, false), None, "the field's");
        }
        let at = point(&mut harness, (0, 0, 0));
        harness.mouse_move(at);
        press_at(&mut harness, at, Button::Primary, false, 1);
        assert_eq!(press(&mut harness, a, primary, false), Some(None));
    }

    /// Copy and Select All of the Edit menu are lit over the page when they do something, and a
    /// click does what their keys do. Defects: an item lit that does nothing, or dark where its key acts.
    #[test]
    fn the_edit_menu_over_the_page() {
        let shell = shell();
        let (mut harness, _state) = blocks(&shell, (1000, 1000));
        let done = |harness: &mut TestHarness<HelpRoot>, item| {
            let done = edit(harness.render_root(), item, || {
                panic!("the clipboard is read")
            });
            // Has the harness hear what went to the clipboard.
            harness.edit_root_widget(|_| ());
            done
        };
        assert_eq!(edits(harness.render_root()), [false, true], "at first");
        assert!(done(&mut harness, Edit::SelectAll));
        assert_eq!(edits(harness.render_root()), [true, true], "all of it");
        assert!(done(&mut harness, Edit::Copy));
        let page = copied(&mut harness).expect("the page");
        assert_eq!(harness.clipboard_contents(), page);
        for item in [Edit::Cut, Edit::Paste] {
            assert!(!done(&mut harness, item), "{item:?}");
        }

        let at = point(&mut harness, (0, 0, 0));
        press_at(&mut harness, at, Button::Primary, false, 1);
        harness.mouse_move_to_unchecked(SEARCH_FIELD);
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        assert_eq!(edits(harness.render_root()), [false; 2], "the field's");
        assert!(done(&mut harness, Edit::SelectAll));
        assert_eq!(copied(&mut harness), None, "the field's own text");
    }

    /// The rounds of the window's texts, as the driver gives them; what else a widget asked for.
    fn rounds(harness: &mut TestHarness<HelpRoot>, shell: &Shell) -> Vec<String> {
        let mut others = Vec::new();
        loop {
            // The harness hears what the root asks for: a menu's window, a copy.
            harness.edit_root_widget(|_| ());
            let Some((action, widget)) = harness.pop_action_erased() else {
                return others;
            };
            if let Some(other) = text_menu(harness, shell, (widget, action)) {
                others.push(format!("{other:?}"));
            }
        }
    }

    /// The open menu of the help page or of the search field: its lines and its corner in the window.
    fn menu_open(harness: &mut TestHarness<HelpRoot>) -> Option<(Vec<(String, bool)>, Point)> {
        let lent = crate::keys::lent(&*harness.render_root())?;
        let crate::widgets::text_edit::Borrower::Menu(id) = lent else {
            panic!("{lent:?}");
        };
        let menu = harness.get_widget_with_id(id);
        let menu = menu.downcast::<ToolMenu>().expect("the menu").inner();
        let lines = menu.lines().into_iter();
        let lines = lines.map(|(title, on)| (title.to_string(), on)).collect();
        Some((lines, menu.seen()[0].0.origin()))
    }

    /// Picks the row `title` of the open menu with the pointer.
    fn pick(harness: &mut TestHarness<HelpRoot>, shell: &Shell, title: &str) {
        let id = harness.focused_widget_id().expect("the menu's focus");
        let menu = harness.get_widget_with_id(id);
        let menu = menu.downcast::<ToolMenu>().expect("the menu").inner();
        let row = menu.row_middle(title).expect("the row");
        harness.mouse_move(row);
        press_at(harness, row, Button::Primary, false, 1);
        assert!(rounds(harness, shell).is_empty(), "{title}");
        assert_eq!(menu_open(harness), None, "{title}");
    }

    /// A page with a link in its second paragraph, in a window of its own.
    fn linked(shell: &Shell) -> (TestHarness<HelpRoot>, State) {
        let one = "# One\n\nThe first words of it.\n\nSee {page:two} for more.\n";
        let files: [(&str, &[u8]); 3] = [
            ("contents.txt", b"one\ntwo\n"),
            ("en/one.md", one.as_bytes()),
            ("en/two.md", b"# Two\n\nWords.\n"),
        ];
        let help = Box::leak(Box::new(Help::new(&files, &[])));
        let (mut harness, mut state) = window(shell, help, (900, 500));
        let (registrar, texts, session) = (shell.registrar(), shell.texts(), shell.session());
        go(
            &mut harness,
            &mut state,
            session,
            registrar,
            texts,
            "one",
            1.0,
        );
        (harness, state)
    }

    fn page_lines(copy: bool) -> Vec<(String, bool)> {
        vec![("Copy".to_string(), copy), ("Select All".to_string(), true)]
    }

    /// The menu of the right button on the page, and of a click with Control on
    /// macOS: on the selection it stays, elsewhere nothing is selected; a link is not followed; the
    /// rows do what their keys do.
    #[test]
    fn the_menu_of_the_page() {
        let shell = shell();
        let (mut harness, _state) = linked(&shell);
        let harness = &mut harness;
        let right = |harness: &mut TestHarness<HelpRoot>, at: Point| {
            harness.mouse_move(at);
            press_at(harness, at, Button::Secondary, false, 1);
            rounds(harness, &shell)
        };
        // Inside "first" of the paragraph and inside the link after "See ".
        let (word, link) = (point(harness, (1, 0, 6)), point(harness, (2, 0, 6)));
        let link_there = |sheet: &Sheet, at| sheet.link_at(at).is_some();
        let found = harness.edit_widget(PAGE, |sheet| {
            let place = sheet.ctx.window_transform().inverse();
            [word, link].map(|at| link_there(sheet.widget, place * at))
        });
        assert_eq!(found, [false, true], "a word and a link");

        for at in [word, link] {
            assert_eq!(right(harness, at), [""; 0], "nothing is followed");
            let (lines, corner) = menu_open(harness).expect("the menu");
            assert_eq!(lines, page_lines(false));
            assert!((corner - at).hypot() <= 1.0, "{corner:?} at {at:?}");
            let _ = harness.process_text_event(TextEvent::Keyboard(press_of(NamedKey::Escape)));
            assert_eq!(rounds(harness, &shell), [""; 0]);
            assert_eq!(menu_open(harness), None, "closed at Escape");
        }

        // A word by a double click: kept by a press on it, and copied.
        harness.mouse_move(word);
        press_at(harness, word, Button::Primary, false, 2);
        rounds(harness, &shell);
        assert_eq!(copied(harness).as_deref(), Some("first"));
        right(harness, word);
        assert_eq!(menu_open(harness).expect("the menu").0, page_lines(true));
        pick(harness, &shell, "Copy");
        assert_eq!(harness.clipboard_contents(), "first");
        assert_eq!(copied(harness).as_deref(), Some("first"), "still selected");

        // Beside it.
        right(harness, link);
        assert_eq!(menu_open(harness).expect("the menu").0, page_lines(false));
        assert_eq!(copied(harness), None);
        pick(harness, &shell, "Select All");
        let all = copied(harness).expect("the page");
        assert!(
            all.starts_with("One") && all.ends_with("for more."),
            "{all}"
        );

        #[cfg(target_os = "macos")]
        {
            use masonry::core::{PointerEvent, PointerState};
            let state = PointerState {
                position: masonry::dpi::PhysicalPosition::new(link.x, link.y),
                modifiers: Modifiers::CONTROL,
                ..PointerState::default()
            };
            let event = masonry::core::PointerButtonEvent {
                pointer: masonry_testing::PRIMARY_MOUSE,
                button: Some(PointerButton::Primary),
                state,
            };
            harness.process_pointer_event(PointerEvent::Down(event.clone()));
            harness.process_pointer_event(PointerEvent::Up(event));
            assert_eq!(rounds(harness, &shell), [""; 0], "Control+click");
            assert!(menu_open(harness).is_some(), "Control+click");
        }
    }

    fn press_of(key: NamedKey) -> KeyboardEvent {
        let code = match key {
            NamedKey::Escape => Code::Escape,
            NamedKey::F10 => Code::F10,
            NamedKey::ContextMenu => Code::ContextMenu,
            _ => Code::Unidentified,
        };
        KeyboardEvent {
            key: Logical::Named(key),
            code,
            ..KeyboardEvent::default()
        }
    }

    /// Shift+F10 and the context menu key, by the road of the window's keys: the
    /// menu of the field with the focus at its caret, else the page's, by its selection or at its start;
    /// the focus goes back to who had it. No such key on macOS.
    #[test]
    fn the_menu_by_its_key() {
        let shell = shell();
        let (mut harness, _state) = linked(&shell);
        let harness = &mut harness;
        let shifted = KeyboardEvent {
            modifiers: Modifiers::SHIFT,
            ..press_of(NamedKey::F10)
        };
        let keys = [shifted, press_of(NamedKey::ContextMenu)];
        for key in &keys {
            let asks = |platform| crate::keys::asks_menu(key, platform);
            assert!(asks(Platform::Windows) && asks(Platform::Linux) && !asks(Platform::MacOs));
        }
        assert!(!crate::keys::asks_menu(
            &press_of(NamedKey::F10),
            Platform::Linux
        ));
        let view = harness.get_widget(PAGE_SCROLL).id();
        let view = rect_in(harness, view);
        let field = harness.get_widget(SEARCH_FIELD).id();
        let field = rect_in(harness, field);
        let word = point(harness, (1, 0, 6));
        for (n, key) in keys.iter().enumerate() {
            let give = |harness: &mut TestHarness<HelpRoot>, key: &KeyboardEvent| {
                assert_eq!(give(harness, key.clone(), &shell), None);
                assert_eq!(rounds(harness, &shell), [""; 0]);
            };
            let escape = press_of(NamedKey::Escape);
            // A link has the focus, nothing is selected.
            harness.mouse_move(word);
            press_at(harness, word, Button::Primary, false, 1);
            harness.focus_on(PAGE_SCROLL);
            typed(harness, &Logical::Named(NamedKey::Tab), Modifiers::empty());
            let link = harness.focused_widget_id();
            assert_eq!(reader(harness), (Role::Link, "Two".to_string()));
            give(harness, key);
            let (lines, corner) = menu_open(harness).expect("the menu");
            assert_eq!(lines, page_lines(false), "{n}");
            assert!(view.contains(corner) && corner.y < word.y, "{corner:?}");
            // The key again does nothing: the menu has the keys.
            give(harness, key);
            assert_eq!(menu_open(harness).expect("the menu").1, corner, "{n}");
            give(harness, &escape);
            assert_eq!(menu_open(harness), None, "{n}");
            assert_eq!(
                harness.focused_widget_id(),
                link,
                "{n}: the focus goes back"
            );

            harness.mouse_move(word);
            for count in [1, 2] {
                press_at(harness, word, Button::Primary, false, count);
            }
            rounds(harness, &shell);
            give(harness, key);
            let (lines, corner) = menu_open(harness).expect("the menu");
            assert_eq!(lines, page_lines(true), "{n}");
            assert!(corner.y > word.y && corner.x < word.x, "{corner:?}");
            assert!((corner - word).hypot() < 30.0, "{corner:?} by {word:?}");
            give(harness, &escape);

            // The search field, its caret after what is typed.
            harness.mouse_move(field.center());
            press_at(harness, field.center(), Button::Primary, false, 1);
            let mut corners = Vec::new();
            for more in ["", "mmmm"] {
                harness.keyboard_type_chars(more);
                harness.edit_root_widget(|_| ());
                while harness.pop_action_erased().is_some() {}
                give(harness, key);
                let (lines, corner) = menu_open(harness).expect("the field's menu");
                let titles: Vec<&str> = lines.iter().map(|line| line.0.as_str()).collect();
                assert_eq!(titles, ["Cut", "Copy", "Paste", "Select All"], "{n}");
                assert!(field.center().y < corner.y && corner.y <= field.y1 + 1.0);
                corners.push(corner.x);
                give(harness, &escape);
                assert!(crate::keys::in_text(&*harness.render_root()), "{n}");
            }
            assert!(
                corners[0] + 10.0 < corners[1],
                "{corners:?}: with the caret"
            );
        }
    }

    /// The page's offset after `key`, given as the driver gives it: to the widgets, then to the
    /// window, what Tab or an arrow reached brought into view.
    fn typed(harness: &mut TestHarness<HelpRoot>, name: &Logical, modifiers: Modifiers) -> f64 {
        for state in [KeyState::Down, KeyState::Up] {
            let event = KeyboardEvent {
                state,
                key: name.clone(),
                modifiers,
                ..KeyboardEvent::default()
            };
            let before = harness.focused_widget_id();
            let handled = harness.process_text_event(TextEvent::Keyboard(event.clone()));
            if !handled.is_handled() {
                let _ = key(harness.render_root(), &event);
            }
            if crate::frame::moves_focus(&event) {
                crate::frame::follow(harness.render_root(), before, None);
            }
        }
        harness.edit_widget(PAGE_SCROLL, |scroll| scroll.widget.offset())
    }

    /// Tab stops at the links of the page and Enter opens them, the focus then on the
    /// title of the page opened, whence Back brings it to the link again and Forward to the title,
    /// kept while a picture draws and the page scrolled by its keys; the contents are one stop, their lines gone
    /// over by the arrows, and their keys never scroll the page. A press on a link takes no focus.
    #[test]
    fn links_by_the_keys() {
        let page = |title: &str, link: &str| {
            let list = "- A line.\n".repeat(20);
            format!(
                "---\ncovers: tool:view.{link}\n---\n# {title}\n\nGo to {{page:{link}}}.\n\n\
                 {{scene:two-callouts}}\n\n{list}\nThen to {{page:three}}.\n"
            )
        };
        let [one, two, three] = [("One", "two"), ("Two", "one"), ("Three", "one")]
            .map(|(title, link)| page(title, link));
        let scene = include_bytes!("../tests/fixtures/help/scenes/two-callouts.txt");
        let files: [(&str, &[u8]); 5] = [
            ("contents.txt", b"one\n  two\nthree\n"),
            ("en/one.md", one.as_bytes()),
            ("en/two.md", two.as_bytes()),
            ("en/three.md", three.as_bytes()),
            ("scenes/two-callouts.txt", scene),
        ];
        let help = Box::leak(Box::new(Help::new(&files, &[])));
        let shell = shell();
        let (registrar, texts, session) = (shell.registrar(), shell.texts(), shell.session());
        let (mut harness, mut state) = window(&shell, help, (900, 300));
        let harness = &mut harness;
        go(harness, &mut state, session, registrar, texts, "one", 1.0);
        let on = |harness: &mut TestHarness<HelpRoot>, name: NamedKey| {
            typed(harness, &Logical::Named(name), Modifiers::empty())
        };
        let link = |name: &str| (Role::Link, name.to_string());
        let title = |name: &str| (Role::Heading, name.to_string());
        let opened = |harness: &mut TestHarness<HelpRoot>, state: &mut State| {
            let (action, id) = harness.pop_action_erased().expect("a page opened");
            act(harness, state, registrar, texts, (id, &action));
            state.page.clone()
        };
        let draw = |harness: &mut TestHarness<HelpRoot>, state: &mut State| {
            let drawn = Shown::drawn(&self::picture(), 100);
            state.pictures.insert("two-callouts".to_string(), drawn);
            show(harness, state, registrar, texts, false);
        };

        harness.focus_on(PAGE_SCROLL);
        on(harness, NamedKey::Tab);
        assert_eq!(reader(harness), link("Two"));
        let space = Logical::Character(" ".into());
        for down in [Logical::Named(NamedKey::PageDown), space.clone()] {
            assert!(typed(harness, &down, Modifiers::empty()) > 0.0, "{down:?}");
            assert_eq!(on(harness, NamedKey::Home), 0.0);
        }
        assert_eq!(reader(harness), link("Two"), "the keys scroll alone");
        assert!(
            on(harness, NamedKey::Tab) > 0.0,
            "the last link comes into view"
        );
        assert_eq!(reader(harness), link("Three"));
        let (picture, _) = nodes_of(harness, &[Role::Image])[0].clone();
        let asked = ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: picture,
            data: None,
        };
        let before = on(harness, NamedKey::End);
        harness.process_access_event(asked);
        let after = harness.edit_widget(PAGE_SCROLL, |scroll| scroll.widget.offset());
        assert!(after < before, "the picture is above: {after}");

        // Enter on a link of the page: a reader hears the new page's title, the keys are that page's,
        // whose first link is next.
        on(harness, NamedKey::Enter);
        assert_eq!(opened(harness, &mut state), "three");
        assert_eq!(reader(harness), title("Three"));
        let focused = harness.render();
        harness.render_root().focus_on(None);
        assert!(focused == harness.render(), "no frame around the title");
        super::focus_title(harness);
        assert_eq!(reader(harness), title("Three"));
        draw(harness, &mut state);
        assert_eq!(reader(harness), title("Three"), "a picture drawn meanwhile");
        for down in [Logical::Named(NamedKey::PageDown), space.clone()] {
            assert!(typed(harness, &down, Modifiers::empty()) > 0.0, "{down:?}");
            assert_eq!(on(harness, NamedKey::Home), 0.0);
        }
        on(harness, NamedKey::Tab);
        assert_eq!(reader(harness), link("One"));

        // Back by its key: the link the page was left by, the last one, in view; Forward: the title; and
        // Back once more.
        for (button, page, heard) in [
            (BACK, "one", link("Three")),
            (FORWARD, "three", title("Three")),
            (BACK, "one", link("Three")),
        ] {
            harness.focus_on(button);
            on(harness, NamedKey::Enter);
            assert_eq!(opened(harness, &mut state), page);
            assert_eq!(reader(harness), heard, "{page}");
            let scrolled = harness.edit_widget(PAGE_SCROLL, |scroll| scroll.widget.offset());
            assert_eq!(scrolled > 0.0, page == "one", "{page}: {scrolled}");
        }
        // By the mouse: no focus, on either.
        for (button, page) in [(FORWARD, "three"), (BACK, "one"), (FORWARD, "three")] {
            let at = harness.get_widget(button).ctx().bounding_box().center();
            harness.mouse_move(at);
            press_at(harness, at, Button::Primary, false, 1);
            assert_eq!(opened(harness, &mut state), page);
            assert_eq!(harness.focused_widget_id(), None, "{page}");
        }

        // The contents: the line of the page shown, its neighbors by the arrows, no page scrolled.
        let current = |harness: &mut TestHarness<HelpRoot>| -> Vec<String> {
            let links = nodes_of(harness, &[Role::Link]).into_iter();
            let current = links.filter(|(_, node)| node.aria_current() == Some(AriaCurrent::Page));
            let name = |(_, node): (_, Node)| node.label().unwrap_or_default().to_string();
            current.map(name).collect()
        };
        assert_eq!(current(harness), ["Three"]);
        let nodes = nodes_of(harness, &[Role::Navigation]);
        assert_eq!(nodes[0].1.description(), None, "its lines say themselves");
        harness.focus_on(CONTENTS_SCROLL);
        on(harness, NamedKey::Tab);
        assert_eq!(reader(harness), link("Three"));
        on(harness, NamedKey::ArrowUp);
        assert_eq!(reader(harness), link("Two"));
        for name in [NamedKey::End, NamedKey::End, NamedKey::PageDown] {
            assert_eq!(on(harness, name), 0.0, "{name:?} is the contents'");
        }
        assert_eq!(typed(harness, &space, Modifiers::empty()), 0.0, "Space");
        on(harness, NamedKey::Enter);
        assert_eq!(opened(harness, &mut state), "two");
        assert_eq!(reader(harness), link("Two"), "the focus stays on the line");
        assert_eq!(current(harness), ["Two"]);
        on(harness, NamedKey::Tab);
        let scroll = harness.get_widget(PAGE_SCROLL).id();
        assert_eq!(harness.focused_widget_id(), Some(scroll), "one stop");

        // A press on a link opens it, the focus not taken; a picture drawn leaves the focus.
        on(harness, NamedKey::Tab);
        assert_eq!(reader(harness), link("One"));
        draw(harness, &mut state);
        assert_eq!(reader(harness), link("One"), "a picture drawn meanwhile");
        let at = harness.edit_widget(PAGE, |sheet| {
            let laid = sheet.widget.laid.as_ref().expect("laid out");
            let link = laid.texts.iter().find(|text| !text.links.is_empty());
            let link = link.expect("a link");
            sheet
                .ctx
                .to_window(link.boxes(&link.links[0].0)[0].center())
        });
        harness.render_root().focus_on(None);
        harness.mouse_move(at);
        press_at(harness, at, Button::Primary, false, 1);
        assert_eq!(harness.focused_widget_id(), None);
        let page = harness.pop_action::<Open>().map(|(Open(page), _)| page);
        assert_eq!(page.as_deref(), Some("one"));
    }

    /// with no Tab first the keys scroll the page, after it opens, after one is
    /// chosen, and after a press on it; in the search field they are the field's.
    #[test]
    fn the_keys_scroll_the_page_at_once() {
        // Each key moves the page its way, from its start and back there.
        fn scrolls(harness: &mut TestHarness<HelpRoot>, when: &str) {
            let space = Logical::Character(" ".into());
            let none = Modifiers::empty();
            let named = Logical::Named;
            for (down, up, back) in [
                (named(NamedKey::PageDown), named(NamedKey::PageUp), none),
                (space.clone(), space, Modifiers::SHIFT),
                (named(NamedKey::ArrowDown), named(NamedKey::ArrowUp), none),
                (named(NamedKey::End), named(NamedKey::Home), none),
            ] {
                let there = typed(harness, &down, none);
                assert!(there > 0.0, "{down:?} {when}");
                assert_eq!(typed(harness, &up, back), 0.0, "{up:?} {when}");
            }
        }
        fn click(harness: &mut TestHarness<HelpRoot>, at: Point) {
            harness.mouse_move(at);
            press_at(harness, at, Button::Primary, false, 1);
        }

        let shell = shell();
        let (mut harness, mut state) = blocks(&shell, (1000, 300));
        let harness = &mut harness;
        scrolls(harness, "after it opens");

        // In the field, then after a press on the page.
        harness.mouse_move_to_unchecked(SEARCH_FIELD);
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        for name in [NamedKey::PageDown, NamedKey::ArrowDown, NamedKey::End] {
            let there = typed(harness, &Logical::Named(name), Modifiers::empty());
            assert_eq!(there, 0.0, "{name:?} in the field");
        }
        let space = Logical::Character(" ".into());
        assert_eq!(typed(harness, &space, Modifiers::empty()), 0.0);
        let at = point(harness, (0, 0, 0));
        click(harness, at);
        scrolls(harness, "after a press on the page");

        // The contents had the keys, by Tab; a link there, then a button of the bar opens a page.
        let mut open = |harness: &mut TestHarness<HelpRoot>| {
            let (action, id) = harness.pop_action_erased().expect("a press");
            act(
                harness,
                &mut state,
                shell.registrar(),
                shell.texts(),
                (id, &action),
            );
        };
        harness.focus_on(CONTENTS_SCROLL);
        let link = harness.edit_widget(CONTENTS_SHEET, |sheet| {
            let laid = sheet
                .widget
                .laid
                .as_ref()
                .expect("the contents are laid out");
            let mut texts = laid.texts.iter().filter(|text| !text.links.is_empty());
            let text = texts.next().expect("a page in the contents");
            sheet.ctx.to_window(text.at + Vec2::new(4.0, 4.0))
        });
        click(harness, link);
        open(harness);
        scrolls(harness, "after a page is chosen");
        let russian = harness.get_widget(RUSSIAN).ctx().bounding_box().center();
        click(harness, russian);
        open(harness);
        scrolls(harness, "after a button of the bar");
    }

    /// a drag past the box's edge scrolls the page with the pointer at rest,
    /// the selection's end going on in what is shown; the wheel moves it too; let go, nothing does.
    #[test]
    fn a_drag_past_the_edge_scrolls() {
        let shell = shell();
        let (mut harness, _state) = blocks(&shell, (1000, 300));
        let harness = &mut harness;
        // The offset, how much is copied, and whether the last line taken is one of those shown.
        let now = |harness: &mut TestHarness<HelpRoot>| {
            let offset = harness.edit_widget(PAGE_SCROLL, |scroll| scroll.widget.offset());
            let boxes = harness.edit_widget(PAGE, |sheet| sheet.widget.selected());
            let copied = copied(harness).map_or(0, |text| text.len());
            let height = 300.0 - BAR;
            let shown = offset..offset + height;
            let last = boxes.last().is_none_or(|line| shown.contains(&line.y0));
            assert!(last, "{boxes:?} in {shown:?}");
            (offset, copied)
        };
        let from = point(harness, (1, 0, 2));
        harness.mouse_move(from);
        down_at(harness, from, Button::Primary, false, 1);
        harness.mouse_move(Point::new(from.x + 200.0, 310.0));
        let (top, seen) = now(harness);
        assert_eq!(top, 0.0);
        harness.animate_ms(0);
        harness.animate_ms(20);
        // 12 px past the edge, which is 2 px inside the box.
        let (offset, _) = now(harness);
        assert!(
            (offset - (200.0 + 10.0 * 12.0) * 0.02).abs() < 0.01,
            "{offset}"
        );
        // Not so far as the picture, over which an end stays at the note's.
        for _ in 0..2 {
            harness.animate_ms(50);
        }
        let (scrolled, more) = now(harness);
        assert!(scrolled > offset && more > seen, "{scrolled}, {more}");
        harness.mouse_wheel(Vec2::new(0.0, -60.0));
        let wheeled = now(harness);
        assert!(wheeled.0 > scrolled && wheeled.1 > more, "{wheeled:?}");
        let past = Point::new(from.x + 200.0, 310.0);
        up_at(harness, past, Button::Primary, false, 1);
        harness.animate_ms(50);
        assert_eq!(now(harness), wheeled, "let go");
        // Another button let go ends a drag too: no letting go of the left one comes after it.
        harness.edit_widget(PAGE_SCROLL, |mut scroll| Scroll::to_top(&mut scroll));
        harness.mouse_move(from);
        down_at(harness, from, Button::Primary, false, 1);
        harness.mouse_move(past);
        harness.animate_ms(0);
        let held = now(harness);
        press_at(harness, past, Button::Secondary, false, 1);
        harness.animate_ms(50);
        assert_eq!(now(harness), held, "the other button let go");

        harness.edit_widget(PAGE_SCROLL, |mut scroll| Scroll::to_top(&mut scroll));
        let from = point(harness, (1, 0, 11));
        harness.mouse_move(from);
        down_at(harness, from, Button::Primary, false, 1);
        harness.mouse_move(Point::new(from.x, 1.0));
        let title = words_of(harness, 0, 0);
        assert_eq!(copied(harness), Some(format!("{title}\nA paragraph")));
        // Held above the box of a page scrolled down.
        harness.edit_widget(PAGE_SCROLL, |mut scroll| Scroll::to(&mut scroll, 60.0));
        harness.animate_ms(0);
        harness.animate_ms(20);
        let offset = harness.edit_widget(PAGE_SCROLL, |scroll| scroll.widget.offset());
        assert!(offset < 60.0, "{offset}");
    }

    /// A help of `sections` sections of every kind of block on its page `long`, a link at the end, and of
    /// as many pages under it in the contents.
    fn long(sections: usize) -> &'static Help {
        let mut contents = "long\n".to_string();
        let mut page = "# Long\n".to_string();
        let mut pages = Vec::new();
        for n in 0..sections {
            contents += &format!("  p{n}\n");
            pages.push((format!("en/p{n}.md"), format!("# Page {n}\n\nText {n}.\n")));
            page += &format!(
                "\n## Heading {n}\n\nA paragraph {n} with **bold words**.\n\n- An item {n}.\n\n\
                 | Name | What it does |\n|---|---|\n| One | Row {n} |\n\n> A note {n}.\n\n\
                 {{scene:two-callouts}}\n"
            );
        }
        page += "\nThe end, and {page:p0}.\n";
        pages.push(("en/long.md".to_string(), page));
        pages.push(("contents.txt".to_string(), contents));
        let scene = include_str!("../tests/fixtures/help/scenes/two-callouts.txt");
        pages.push(("scenes/two-callouts.txt".to_string(), scene.to_string()));
        let files = pages.iter().map(|(name, text)| (&**name, text.as_bytes()));
        Box::leak(Box::new(Help::new(&Vec::from_iter(files), &[])))
    }

    /// The window of [`long`] at its long page.
    fn long_window(shell: &Shell, sections: usize) -> (TestHarness<HelpRoot>, State) {
        let (mut harness, mut state) = window(shell, long(sections), (1000, 500));
        let (registrar, texts) = (shell.registrar(), shell.texts());
        let session = shell.session();
        go(
            &mut harness,
            &mut state,
            session,
            registrar,
            texts,
            "long",
            1.0,
        );
        (harness, state)
    }

    fn draws(scene: &Scene) -> impl Iterator<Item = &Draw> {
        scene.commands().iter().filter_map(|command| match command {
            Command::Draw(id) => Some(scene.draw_op(*id)),
            _ => None,
        })
    }

    /// What the next frame gives to the painter.
    fn frame(harness: &mut TestHarness<HelpRoot>) -> Vec<Draw> {
        let (plan, _) = harness.redraw();
        let scenes = plan.layers.iter().filter_map(|layer| match &layer.kind {
            VisualLayerKind::Scene(scene) => Some(scene),
            _ => None,
        });
        scenes.flat_map(draws).cloned().collect()
    }

    /// From where to where a draw stands in the window, top to bottom; a text by its glyphs' baselines.
    fn stands(draw: &Draw) -> (f64, f64) {
        let rect = match draw {
            Draw::Fill {
                transform, shape, ..
            }
            | Draw::Stroke {
                transform, shape, ..
            } => transform.transform_rect_bbox(shape.to_path(0.1).bounding_box()),
            Draw::GlyphRun(run) => {
                let points = run.glyphs.iter().map(|glyph| {
                    let at = run.transform * Point::new(glyph.x.into(), glyph.y.into());
                    Rect::from_points(at, at)
                });
                points.reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO)
            }
            Draw::BlurredRoundedRect(_) => unreachable!("no sheet has one"),
        };
        (rect.y0, rect.y1)
    }

    /// The next frame has all of both sheets that stands in their seen parts: the whole sheet painted aside
    /// says what that is.
    fn all_seen_is_painted(harness: &mut TestHarness<HelpRoot>, when: &str) {
        let frame = frame(harness);
        for (sheet, scroll) in [(PAGE, PAGE_SCROLL), (CONTENTS_SHEET, CONTENTS_SCROLL)] {
            let view = harness.get_widget(scroll).ctx().bounding_box();
            let whole = harness.edit_widget(sheet, |sheet| {
                let (mut own, mut whole) = (Scene::new(), Scene::new());
                let sink: &mut dyn PaintSink = &mut own;
                sheet.widget.draw(&mut Painter::new(sink), None);
                whole.append_transformed(&own, sheet.ctx.window_transform());
                whole
            });
            let mut seen = 0;
            for draw in draws(&whole) {
                let (top, bottom) = stands(draw);
                if top < view.y1 && view.y0 < bottom.max(top + 0.01) {
                    assert!(frame.contains(draw), "{when}: not painted: {draw:?}");
                    seen += 1;
                }
            }
            assert!(seen > 0, "{when}: nothing in {view:?}");
        }
    }

    /// what a frame gives to the painter is of the window, not of the page: ten times the page and
    /// the contents, everything selected, ask for no more.
    #[test]
    fn a_longer_page_paints_no_more() {
        let shell = shell();
        // Some 38 lines of the contents fill what is painted of them: 20 sections are too few.
        let [short, long] = [40, 400].map(|sections| {
            let (mut harness, _state) = long_window(&shell, sections);
            assert!(edit(harness.render_root(), Edit::SelectAll, || None));
            let tall = harness.edit_widget(PAGE, |sheet| sheet.widget.tall);
            (tall, frame(&mut harness).len())
        });
        assert!(long.0 > 9.0 * short.0, "{short:?}, {long:?}");
        assert_eq!(long.1, short.1);
    }

    /// whatever comes into sight is painted in the same frame, by each way it comes.
    #[test]
    fn what_comes_into_sight_is_painted() {
        let mut shell = shell();
        let (mut harness, mut state) = long_window(&shell, 40);
        let harness = &mut harness;
        let key = |harness: &mut TestHarness<HelpRoot>, name: NamedKey| {
            typed(harness, &Logical::Named(name), Modifiers::empty())
        };
        all_seen_is_painted(harness, "the page opened");

        for (over, scroll) in [(700.0, PAGE_SCROLL), (100.0, CONTENTS_SCROLL)] {
            harness.mouse_move(Point::new(over, 250.0));
            for step in [-120.0, -120.0, -120.0, -400.0, -100.0, 300.0] {
                harness.mouse_wheel(Vec2::new(0.0, step));
                all_seen_is_painted(harness, "the wheel");
            }
            assert!(harness.edit_widget(scroll, |scroll| scroll.widget.offset()) > 0.0);
        }

        let bar = harness.edit_widget(PAGE_SCROLL, |scroll| {
            let thumb = scroll.widget.thumb().expect("a bar");
            scroll.ctx.to_window(thumb.center())
        });
        harness.mouse_move(bar);
        down_at(harness, bar, Button::Primary, false, 1);
        for y in [300.0, 200.0] {
            let to = Point::new(bar.x, y);
            harness.mouse_move(to);
            all_seen_is_painted(harness, "the bar");
        }
        up_at(harness, Point::new(bar.x, 200.0), Button::Primary, false, 1);

        for name in [
            NamedKey::Home,
            NamedKey::PageDown,
            NamedKey::PageDown,
            NamedKey::ArrowDown,
            NamedKey::End,
            NamedKey::PageUp,
            NamedKey::Home,
            NamedKey::Tab,
        ] {
            let there = key(harness, name);
            assert_eq!(there > 0.0, name != NamedKey::Home, "{name:?}");
            all_seen_is_painted(harness, &format!("{name:?}"));
        }

        // The link at the end, which Tab came to: the page it opens, Back to it, Forward.
        let mut acts = |harness: &mut TestHarness<HelpRoot>, shell: &Shell, when: &str| {
            let mut last = Some(harness.pop_action_erased().expect(when));
            while let Some((action, id)) = last {
                let (registrar, texts) = (shell.registrar(), shell.texts());
                act(harness, &mut state, registrar, texts, (id, &action));
                last = harness.pop_action_erased();
            }
            all_seen_is_painted(harness, when);
        };
        key(harness, NamedKey::Enter);
        acts(harness, &shell, "another page");
        for (tag, when) in [(BACK, "Back"), (FORWARD, "Forward"), (BACK, "Back again")] {
            harness.focus_on(tag);
            key(harness, NamedKey::Enter);
            acts(harness, &shell, when);
        }
        let offset = harness.edit_widget(PAGE_SCROLL, |scroll| scroll.widget.offset());
        assert!(offset > 0.0, "Back brought the link into view");

        // The finds of a search, and what is under them.
        harness.mouse_move_to_unchecked(SEARCH_FIELD);
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        harness.keyboard_type_chars("text");
        acts(harness, &shell, "a search");
        harness.edit_widget(PAGE_SCROLL, |mut scroll| Scroll::by(&mut scroll, 900.0));
        all_seen_is_painted(harness, "down the finds");
        let russian = harness.get_widget(RUSSIAN).ctx().bounding_box().center();
        harness.mouse_move(russian);
        press_at(harness, russian, Button::Primary, false, 1);
        acts(harness, &shell, "another language");

        let (registrar, texts) = (shell.registrar(), shell.texts());
        let session = shell.session();
        go(harness, &mut state, session, registrar, texts, "long", 1.0);
        harness.edit_widget(PAGE_SCROLL, |mut scroll| Scroll::by(&mut scroll, 3000.0));
        all_seen_is_painted(harness, "the page again");
        for percent in [200, 100] {
            resize(&mut shell, (harness, &mut state), percent);
            all_seen_is_painted(harness, "another text size");
        }
        for (width, height) in [(1000, 1400), (720, 1400), (1100, 480)] {
            harness.process_window_event(WindowEvent::Resize(PhysicalSize::new(width, height)));
            all_seen_is_painted(harness, "another size of the window");
        }

        let from = Point::new(600.0, 300.0);
        harness.mouse_move(from);
        down_at(harness, from, Button::Primary, false, 1);
        harness.mouse_move(Point::new(600.0, 520.0));
        let before = harness.edit_widget(PAGE_SCROLL, |scroll| scroll.widget.offset());
        harness.animate_ms(0);
        for _ in 0..20 {
            harness.animate_ms(50);
            all_seen_is_painted(harness, "a drag past the edge");
        }
        let after = harness.edit_widget(PAGE_SCROLL, |scroll| scroll.widget.offset());
        assert!(after > before + 480.0, "{before}, {after}");
    }

    /// a step inside the margin asks for no painting, one past it does. Each painting is around
    /// what is seen at its time, so the same stretch painted is no painting.
    #[test]
    fn a_step_inside_the_margin_paints_nothing() {
        let shell = shell();
        let (mut harness, _state) = long_window(&shell, 80);
        let harness = &mut harness;
        for (over, sheet) in [(700.0, PAGE), (100.0, CONTENTS_SHEET)] {
            harness.mouse_move(Point::new(over, 250.0));
            let mut step = |by: f64| {
                harness.mouse_wheel(Vec2::new(0.0, -by));
                harness.redraw();
                let painted = harness.edit_widget(sheet, |sheet| sheet.widget.painted);
                painted.expect("told what is seen")
            };
            let first = step(400.0);
            let margin = (first.bottom - first.top) / 4.0;
            for by in [margin * 0.6, margin * 0.3, -margin * 1.8] {
                assert_eq!(step(by), first, "{by}");
            }
            assert_ne!(step(-margin * 0.2), first);
        }
    }

    /// The action of a press on the widget of `tag`, and whose it is.
    fn pressed<W: Widget>(
        harness: &mut TestHarness<HelpRoot>,
        tag: WidgetTag<W>,
    ) -> (ErasedAction, masonry::core::WidgetId) {
        let at = harness.get_widget(tag).ctx().bounding_box().center();
        harness.mouse_move(at);
        press_at(harness, at, Button::Primary, false, 1);
        harness.pop_action_erased().expect("a press")
    }

    /// a press of the link to the site asks for the page shown in the window's language,
    /// not the interface's, which stays English.
    #[test]
    fn the_link_to_the_site_asks_in_the_windows_language() {
        let shell = shell();
        let (mut harness, mut state) = blocks(&shell, (1000, 700));
        let (registrar, texts) = (shell.registrar(), shell.texts());
        let (action, id) = pressed(&mut harness, RUSSIAN);
        act(&mut harness, &mut state, registrar, texts, (id, &action));
        let (action, id) = pressed(&mut harness, WEB);
        assert_eq!(
            web(&state, (id, &action)).as_deref(),
            Some("https://ifpdf.app/ru/view/help/blocks")
        );
        assert_eq!(shell.session().language().tag(), "en");
    }

    /// the bar with the link to the site, the window in Russian.
    #[test]
    fn help_3_russian() {
        let (shell, mut harness, mut state) = pictured_with();
        let (registrar, texts) = (shell.registrar(), shell.texts());
        let (action, id) = pressed(&mut harness, RUSSIAN);
        act(&mut harness, &mut state, registrar, texts, (id, &action));
        harness.mouse_move((0.0, 599.0));
        assert_render_snapshot!(harness, "help_3_russian");
    }

    /// a program without a site has no link in the bar, so nothing to press.
    #[test]
    fn no_site_no_link_to_it() {
        let shell = shell();
        let (mut harness, state) = window_of(&shell, fixture(), (1000, 700), None);
        assert!(harness.render_root().get_widget_with_tag(WEB).is_none());
        assert!(state.site.is_none());
    }

    /// `help.site` takes a page as `help.show` does: one the help has not opens the start
    /// page, as the Help window does with it.
    #[test]
    fn a_page_the_help_has_not_is_the_start_page_on_the_site() {
        let help = Help::builtin();
        let (offer, english) = (Offer::default(), Language::new("en"));
        let address = |of| site_address(help, &offer, SITE, of, &english);
        assert_eq!(help.target("no-such-page", &offer), ifpdf_view_help::START);
        assert_eq!(address(Some("no-such-page")), address(None));
    }
}
