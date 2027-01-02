//! The document surface: the area's background, the page's
//! placeholder and the shown picture, scaled by the view's level over the picture's own
//! (`ppi / 72`), so an old picture stands scaled until the new one comes. It reports its size and
//! the display scale, and turns pointer events into View's for the active tool. A picture
//! becomes toolkit images once, when it arrives, never per frame: one per cell of its tile grid,
//! so the renderer's image atlas only ever holds tiles.
//!
//! Everything drawn over the page is placed by one [`Placement`]:
//! the view's origin rounded to whole device pixels of the window, then the orientation's
//! map of the page in points or of a raster in its own pixels, so a turned or flipped picture
//! is an exact permutation of its pixels and Pixel for Pixel stays sharp.
//!
//! While shown, the page's declared boxes are stroked over the picture, 1 logical pixel, each in
//! its color, the trim dashed: their points go through the shown
//! picture's raster map × ppi / 72, so they stand on its pixels; with no picture, through the
//! page's map, as the paper. Not clipped to the page. While the pointer is at one of their lines,
//! their names and sizes stand inside them ([`crate::sizes`]).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ifpdf_ui::elided::lay_text;
use ifpdf_ui::icon::path_of;
use ifpdf_ui::look;
use ifpdf_ui::look::color;
use ifpdf_ui::look::size::ROW;
use ifpdf_ui::popup_box::PopupBox;
use ifpdf_view_commands::timing::Paint;
use ifpdf_view_commands::units::in_unit;
use ifpdf_view_commands::{
    Askew, BOX_COLORS, Button, Content, DEEPER_SIDE, DeeperShown, Icon, Invocation, Mark, Mods,
    Orientation, PageSheet, PointerKind, Popup, Reticle, Shape, Sign, Space, Style, SurfacePoint,
    Tag, Text, Texts, Tilt, Units, box_sizes,
};
use ifpdf_view_drawing::{
    PageBoxes, Region, ShownRect, TILE_SIDE, ViewImage, tile_cells, tile_region,
};
use ifpdf_view_extension::Level;
use ifpdf_view_extension::canvas::PageAt;
use masonry::accesskit::{Node, Role};
use masonry::core::{
    AccessCtx, ActionCtx, ChildrenIds, CollectionWidget, ComposeCtx, CursorIcon, ErasedAction,
    EventCtx, LayoutCtx, MeasureCtx, NewWidget, NoAction, PaintCtx, PointerButton,
    PointerButtonEvent, PointerEvent, PropertiesMut, PropertiesRef, QueryCtx, RegisterCtx,
    ScrollDelta, StyleProperty, StyleSet, Update, UpdateCtx, Widget, WidgetId, WidgetMut,
    WidgetPod,
};
use masonry::imaging::{PaintSink, Painter};
use masonry::kurbo::{
    Affine, Axis, BezPath, Cap, Circle, Join, Line, Point, Rect, Shape as _, Size, Stroke, Vec2,
};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length};
use masonry::parley::{FontWeight, OverflowWrap};
use masonry::peniko::{
    Color, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat, ImageQuality,
};
use masonry::properties::types::CrossAxisAlignment;
use masonry::properties::{Gap, LineBreaking};
use masonry::widgets::{Flex, SizedBox};
use tracing::{Span, trace_span};

use crate::act::PageAct;
use crate::chain::{self, Chain};
use crate::look::{Look, icon};
use crate::makes::Makes;
use crate::over::{Above, OverPage, Shared};
use crate::page_sign::{PageSign, Says};
use crate::reticle::{Laid, Marks, Sight, draw, marks};
use crate::shown::{Linked, Shown};
use crate::sizes::{self, SizeLabel};
use crate::tags::{
    MOST, Pointed, Stands, Wanted, covers, places, places_kept, places_pointed, rank,
};
use crate::titles::{Title, Titles};
use crate::words;

/// Logical pixels a line of a wheel moves.
pub(crate) const LINE: f64 = ifpdf_view_commands::WHEEL_NOTCH;
pub const PAPER: Color = color::page::PAPER;

/// The marks' color, `Style::Measure`, and the white under it.
pub(crate) const MEASURE: Color = color::page::MEASURE;
/// The opacity of a selection rectangle's tint of `MEASURE`.
pub(crate) const SELECTION_TINT: f32 = 0.12;
/// The distance of a label's box from its anchor, the room between a box's edge and its rows,
/// the colors of a label's box and of the tool's.
const BESIDE_GAP: f64 = 16.0;
pub const BOX_ROOM: f64 = 4.0;
/// The veil over the page while its window waits for its level, gray `#555` at 62 %;
/// the mark's width and its bar's track and fill. The track is the theme's empty
/// groove, the one `ProgressBar` of the update window stands in: dark, so that 0 % looks empty.
const VEIL: Color = color::page::VEIL;
const MARK_WIDTH: f64 = 300.0;
const MARK_BAR_WIDTH: f64 = 210.0;
const MARK_BAR_HIGH: f64 = 8.0;
const MARK_TRACK: Color = color::page::GROOVE;
const MARK_DONE: Color = color::page::DONE;
/// The boxes over the page are filled by labels and buttons of the interface, which take their colors
/// from the look: the ground under them and its edge are the look's too.
const BESIDE_BACK: Color = look::color::GROUND;
const BESIDE_EDGE: Color = look::color::HAIRLINE;
/// From the area's corner to the tool's box kept there.
pub const CORNER: f64 = 8.0;
/// The widest a box beside a thing found is, its room included.
const TAG_WIDTH: f64 = 260.0;
/// A number's disk: its radius, the width of its white ring, centered on its edge.
const DISK: f64 = 8.0;
const RING: f64 = 1.5;
/// The deeper zoom, logical pixels: the radius of its round
/// box; how far its center stands from the tool's point on each axis, 108 on the diagonal, so that
/// its ring is 18 from it; how far around the point and the pointer it covers nothing; its dark
/// ring and the thin light one inside it.
const LENS: f64 = DEEPER_SIDE / 2.0;
const LENS_OFF: f64 = 108.0 * std::f64::consts::FRAC_1_SQRT_2;
const LENS_CLEAR: f64 = 16.0;
const LENS_RING: f64 = 3.0;
/// The ring lies on the page and not under text: its color is its own, whatever the look's ground is.
const LENS_EDGE: Color = color::page::LENS_EDGE;
const LENS_LIGHT: f32 = 0.75;

/// The digits in the disks, stroked: each in a box 5 wide and 8 high, its top left at 0, 0.
const DIGITS: [Icon; 10] = [
    Icon("M2.5 0C0.9 0 0.5 1.8 0.5 4C0.5 6.2 0.9 8 2.5 8C4.1 8 4.5 6.2 4.5 4C4.5 1.8 4.1 0 2.5 0Z"),
    Icon("M1 1.6L2.9 0V8"),
    Icon("M0.6 2C0.6 0.8 1.4 0 2.5 0C3.7 0 4.4 0.8 4.4 2C4.4 3.8 0.5 5.4 0.5 8H4.6"),
    Icon("M0.7 0H4.2L2.3 3.1C3.7 3.1 4.5 4.1 4.5 5.5C4.5 7 3.6 8 2.3 8C1.3 8 0.7 7.5 0.4 6.7"),
    Icon("M3.6 8V0L0.3 5.6H4.8"),
    Icon(
        "M4.2 0H1.1L0.8 3.5C1.3 3.1 1.8 3 2.4 3C3.7 3 4.5 4 4.5 5.4C4.5 7 3.6 8 2.3 8C1.3 8 0.7 7.5 0.4 6.7",
    ),
    Icon(
        "M3.9 0.6C3.5 0.2 3.1 0 2.6 0C1.2 0 0.5 1.6 0.5 4.4C0.5 7 1.3 8 2.5 8C3.7 8 4.5 7 4.5 5.6C4.5 4.2 3.7 3.3 2.5 3.3C1.4 3.3 0.5 4.2 0.5 5.4",
    ),
    Icon("M0.4 0H4.6L1.9 8"),
    Icon(
        "M2.5 3.7C1.5 3.7 0.8 2.9 0.8 1.9C0.8 0.8 1.5 0 2.5 0C3.5 0 4.2 0.8 4.2 1.9C4.2 2.9 3.5 3.7 2.5 3.7C1.3 3.7 0.5 4.6 0.5 5.8C0.5 7.1 1.3 8 2.5 8C3.7 8 4.5 7.1 4.5 5.8C4.5 4.6 3.7 3.7 2.5 3.7Z",
    ),
    Icon(
        "M1.1 7.4C1.5 7.8 1.9 8 2.4 8C3.8 8 4.5 6.4 4.5 3.6C4.5 1 3.7 0 2.5 0C1.3 0 0.5 1 0.5 2.4C0.5 3.8 1.3 4.7 2.5 4.7C3.6 4.7 4.5 3.8 4.5 2.6",
    ),
];
/// From one digit of a number to the next.
const DIGIT: f64 = 6.0;

/// What the surface measured since the application last took it: its paints
/// of a frame, and its `set`s' time, the pieces they cut with their bytes, and whether what it
/// shows changed (its pictures or their placement).
#[derive(Debug, Default)]
pub struct Counted {
    pub paint: Option<Paint>,
    pub set: Duration,
    pub cut: usize,
    pub cut_bytes: u64,
    /// The bytes of all the pieces it holds, once they changed.
    pub held: Option<u64>,
    pub changed: bool,
}

/// The cell the surface fills and the application reads, both on the interface thread.
pub type Cell = Arc<Mutex<Counted>>;

/// The bytes of one piece's image: [`SLOT`]² pixels of 4 bytes.
const PIECE_BYTES: u64 = 4 * SLOT as u64 * SLOT as u64;

/// What `paint` reads of the view and `set` writes, the pictures aside:
/// compared whole, so `set` asks for a paint when any of it
/// differs, a field added here included. `paint` reads the view through it alone.
#[derive(Clone, Debug, Default, PartialEq)]
struct Painted {
    /// The view's ppi, and the page's sheet at it.
    ppi: u32,
    sheet: Option<PageSheet>,
    /// The page is of lines alone, and the view's picture of it is finer than the window's pixels.
    lines: bool,
    finer: bool,
    scale: f64,
    origin: [f64; 2],
    orientation: Orientation,
    /// The sides of the page as it is shown, and the angle it is shown at with its own.
    page: Option<[f64; 2]>,
    askew: Option<Askew>,
    /// The picture, by its place in the stack, of the page before it got another size, and where it
    /// stands from its place by this page: points of the page as turned.
    apart: Option<(usize, [f64; 2])>,
    paper: [u8; 3],
    /// The page's frame with its copies while it is repeated, points from the page's top left, and
    /// the color of the seam lines while shown.
    stage: Option<[f64; 4]>,
    seams: Option<[u8; 3]>,
    /// Where the seam lines stand, upright then level, points from the page's top left.
    seam_places: [Vec<f64>; 2],
    /// The staggered cut the seam lines follow in place of the frame's edges.
    seam_cut: Option<std::sync::Arc<ifpdf_view_drawing::Cut>>,
    /// The own frame's sides in the hand, drawn from here at once.
    side: Option<([f64; 4], [bool; 4])>,
    /// The sides a press at the pointer would take, drawn three logical pixels wide.
    lit: Option<([f64; 4], [bool; 4])>,
    /// The page's boxes while shown.
    boxes: Option<PageBoxes>,
    /// The name and the size of each declared box of them, at its place in [`BOX_COLORS`].
    sizes: Vec<(usize, String, String)>,
    /// The page shown, its user space to the shown box, the tool's marks.
    page_number: usize,
    device: Option<[f64; 6]>,
    marks: Vec<Mark>,
    /// What each [`Shape::Letter`] of them says, in their order.
    letters: Vec<String>,
    /// The deeper zoom while it is open, its pictures aside as the view's.
    deeper: Option<DeeperShown>,
}

/// Asks for the paint of the surface, and of what it draws over its canvases where it has any: the
/// toolkit would leave that one as it was.
macro_rules! redraw {
    ($surface:expr, $ctx:expr) => {{
        $ctx.request_render();
        if let Some((_, above)) = &mut $surface.above {
            $ctx.get_raw_mut(above).1.request_paint_only();
        }
    }};
}

/// Where the surface stands as it is painted, and the page on it.
struct Standing {
    area: Rect,
    /// Its top left corner in the window, logical pixels.
    place: Point,
    /// The display scale.
    display: f64,
    /// The map of the page's points to the surface.
    overlay: Option<Affine>,
    /// The sheet the pictures fill.
    sheet: Option<Rect>,
    /// The four corners of a page shown at an angle.
    slant: Option<[Point; 4]>,
}

/// A picture with its pieces.
type Cut = (Arc<ViewImage>, Vec<Piece>);

impl Painted {
    /// What the window shows, points from the page's top left: the page of these sides, or its
    /// frame with the copies.
    fn stage(&self, [width, height]: [f64; 2]) -> Rect {
        let page = Rect::new(0.0, 0.0, width, height);
        self.stage.map_or(page, |[left, top, right, bottom]| {
            Rect::new(left, top, right, bottom)
        })
    }

    /// The sides of the page's sheet in points: of `sheet` at `ppi`, else the page's own.
    fn sides(&self, sheet: Option<PageSheet>, ppi: u32) -> Option<[f64; 2]> {
        let per = 72.0 / f64::from(ppi);
        let sheet = sheet.filter(|_| ppi > 0).map(|sheet| sheet.sides);
        sheet
            .map(|(width, height)| [f64::from(width) * per, f64::from(height) * per])
            .or(self.page)
    }

    /// The map of the page's points to the surface: of the paper, the boxes, the marks and their
    /// labels. All of them stand by the present sheet, whatever picture is on top, so nothing moves
    /// when the tiles come.
    fn map(&self, placement: &Placement) -> Option<Affine> {
        self.sides(self.sheet, self.ppi)
            .map(|sides| placement.page(sides))
    }

    /// How far down the page stands on its sheet, in points: the engine's page is on the bottom row of
    /// the sheet its picture is of, whose height is rounded, a format's on the top one.
    fn down(&self) -> f64 {
        self.down_on(self.sheet, self.ppi)
    }

    /// [`Painted::down`] on `sheet` at `ppi`.
    fn down_on(&self, sheet: Option<PageSheet>, ppi: u32) -> f64 {
        let on_bottom = sheet.filter(|sheet| sheet.bottom);
        let sides = on_bottom.and(self.sides(sheet, ppi));
        match (sides, self.page) {
            (Some([_, sheet]), Some([_, page])) => sheet - page,
            _ => 0.0,
        }
    }

    /// The angle the page is shown at.
    fn tilt(&self) -> Tilt {
        self.askew.map_or(Tilt::NONE, |askew| askew.tilt)
    }

    /// `map` of the points of the page as shown as one of the upright page's: its boxes stay the
    /// rectangles they are and turn with it.
    fn upright(&self, map: Affine) -> Affine {
        match self.askew {
            Some(askew) => map * Affine::new(askew.tilt.affine(askew.sides)),
            None => map,
        }
    }

    /// Where the four corners of a page shown at an angle stand on `sheet` at `ppi`; none of an upright
    /// one, whose edges are the sheet's.
    fn slant(
        &self,
        placement: &Placement,
        sheet: Option<PageSheet>,
        ppi: u32,
    ) -> Option<[Point; 4]> {
        let [width, height] = self.askew?.sides;
        let map = placement.page(self.sides(sheet, ppi)?);
        let map = self.upright(map * Affine::translate((0.0, self.down_on(sheet, ppi))));
        Some(corners_by(map, width, height))
    }

    /// The placement on a surface not yet painted, at `display` device pixels per logical pixel.
    fn laid(&self, display: f64) -> Placement {
        Placement::new(self.origin, self.scale, self.orientation, [0.0; 2], display)
    }
}

/// The document surface widget; its children are the box the tool keeps and the box
/// of a mark's label.
pub struct Surface {
    /// What makes the declared content of the boxes over the page.
    makes: Makes,
    /// The pictures shown, bottom first, each made into its pieces once and kept while its
    /// `Arc` stays in the stack.
    pictures: Vec<Cut>,
    painted: Painted,
    /// The sizes' labels of the boxes shown, laid out.
    size_labels: Vec<SizeLabel>,
    /// The lines of the frames as painted last, and the pointer's place over the surface.
    box_lines: Vec<Line>,
    pointer: Option<Point>,
    /// Whether the sizes stand: the pointer is at a frame's line, or was when a button went down.
    sizes_on: bool,
    /// Where each label of the sizes was painted, with its box's place in [`BOX_COLORS`].
    sizes_at: Vec<(usize, Rect)>,
    /// The deeper zoom's own pictures, and where its box stood last: its side of the tool's point,
    /// kept while it can be ([`deeper_place`]), and its top left corner.
    deeper: Vec<Cut>,
    lens: Option<(usize, Point)>,
    /// Its reticle while it is open, made and laid out when it changes.
    reticle: Option<Laid>,
    /// The size and display scale last measured.
    measured: Option<(f64, f64, f64)>,
    /// The tool's box: its rows, what they were made of, its widgets set in place in order, its
    /// place after layout.
    rows: WidgetPod<PopupBox>,
    popup: Option<Popup>,
    popup_texts: Vec<WidgetId>,
    popup_rect: Option<Rect>,
    /// Where the surface's free part begins ([`Surface::free`]).
    free_top: f64,
    /// The first label of the marks: its box, the lines it was built of, its place after layout.
    label: WidgetPod<Inert>,
    label_lines: Option<Vec<Text>>,
    label_rect: Option<Rect>,
    /// The boxes beside what the tool found: what they were built of and in
    /// which language, each box with its thing's index, their bindings, their places kept as
    /// distances from their things' frames with what those depend on.
    tags: Option<Arc<[Tag]>>,
    tags_language: String,
    tag_boxes: Vec<(usize, WidgetPod<TagBox>)>,
    tag_bound: Vec<Runs>,
    /// The places are those of the boxes before, carried over to a series' new ones.
    tag_carried: bool,
    /// The pointer was over one of those boxes as they were made anew: they keep their places as a
    /// series' do.
    tag_over: bool,
    /// Of which tag that box is; the tag whose box lies over its own thing, which it may while the
    /// pointer is on it; and that tag once the pointer has left it, for the next layout to place it
    /// anew.
    tag_on: Option<usize>,
    tag_covers: Option<usize>,
    tag_left: Option<usize>,
    /// Shared with the window's root: the second press of a double click, and where the pointer is.
    titles: Option<Titles>,
    tag_places: Option<(TagsLaid, Vec<Option<Placed>>)>,
    /// The dense sheet: the marks of the things with no box beside them, as
    /// last laid; a short pop-up of each thing, stashed but the one whose mark is under the
    /// pointer; that thing.
    tag_marks: Vec<TagMark>,
    tag_hovers: Vec<WidgetPod<Inert>>,
    hover: Option<usize>,
    /// The signs at the page that stand, the triangle and the wrench, each with its box, what they
    /// were made of and the language of their texts.
    signs: [Option<(Rect, WidgetPod<PageSign>)>; 2],
    signs_shown: [Option<Sign>; 2],
    signs_language: String,
    /// The sign of a linked window with what it says.
    chain: Option<(Linked, WidgetPod<Chain>)>,
    /// The canvases over the page, the lowest first, each with what it was made of; the number of the
    /// document they are told, and where they were told the page is. With any there, what is drawn over
    /// them.
    canvases: Vec<(OverPage, WidgetPod<dyn Widget>)>,
    page_document: u64,
    page_told: Option<PageAt>,
    above: Option<(Shared, WidgetPod<Above>)>,
    /// The buttons seen pressed and not yet released, and the pointer's last point.
    held: Vec<PointerButton>,
    last: Point,
    /// The pointer's look.
    look: Look,
    /// While the window waits for its level: the share done in whole percent
    /// and the language the mark was built in, the mark, its button's binding.
    mark: Option<(u8, String, WidgetPod<TagBox>)>,
    mark_bound: Runs,
    /// What it measured for the timing log, and its paints so far (a piece keeps the paint it
    /// was last drawn in).
    cell: Cell,
    paints: u64,

    #[cfg(test)]
    whole: bool,
    /// Draws every piece, none left out.
    #[cfg(test)]
    every: bool,
    /// Draws the deeper zoom without its reticle.
    #[cfg(any(test, feature = "testing"))]
    pub bare: bool,
    /// The pieces drawn in the last frame, per picture: their cells' parts and rectangles.
    #[cfg(test)]
    drawn: Vec<Vec<(Region, Rect)>>,
    /// The pictures cut into pieces so far.
    #[cfg(test)]
    cuts: usize,
}

/// The acting widgets of a box over the page, and what each runs.
type Runs = Vec<(WidgetId, Option<Invocation>)>;

/// For the tests of this module: every item of a content is an empty box.
#[cfg(test)]
impl Default for Surface {
    fn default() -> Self {
        use crate::makes::Made;
        use crate::over::Lays;
        fn empty(_: &Texts, _: &Content) -> Made {
            Made {
                widget: NewWidget::new(SizedBox::empty()).erased(),
                runs: Vec::new(),
                set: Vec::new(),
            }
        }
        Surface::new(Makes {
            one: empty,
            among: |texts, _| Box::new(move |item| empty(texts, item)),
            again: |_, _, _| None,
            over: Lays {
                make: |_, _| NewWidget::new(SizedBox::empty()).erased(),
                set: |_, _| {},
                place: |_, _| {},
            },
        })
    }
}

impl Surface {
    pub fn new(makes: Makes) -> Self {
        Surface {
            makes,
            pictures: Vec::new(),
            painted: Painted::default(),
            deeper: Vec::new(),
            lens: None,
            reticle: None,
            measured: None,
            rows: NewWidget::new(PopupBox::new()).to_pod(),
            popup: None,
            popup_texts: Vec::new(),
            popup_rect: None,
            free_top: 0.0,
            label: NewWidget::new(Inert::new(NewWidget::new(
                Flex::column().cross_axis_alignment(CrossAxisAlignment::Start),
            )))
            .to_pod(),
            label_lines: None,
            label_rect: None,
            tags: None,
            tags_language: String::new(),
            tag_boxes: Vec::new(),
            tag_bound: Vec::new(),
            tag_carried: false,
            tag_over: false,
            tag_on: None,
            tag_covers: None,
            tag_left: None,
            titles: None,
            tag_places: None,
            tag_marks: Vec::new(),
            tag_hovers: Vec::new(),
            mark: None,
            mark_bound: Vec::new(),
            hover: None,
            signs: [None, None],
            signs_shown: [None, None],
            signs_language: String::new(),
            chain: None,
            canvases: Vec::new(),
            page_document: 0,
            page_told: None,
            above: None,
            size_labels: Vec::new(),
            box_lines: Vec::new(),
            pointer: None,
            sizes_on: false,
            sizes_at: Vec::new(),
            held: Vec::new(),
            last: Point::ZERO,
            look: Look::default(),
            cell: Cell::default(),
            paints: 0,
            #[cfg(test)]
            whole: false,
            #[cfg(test)]
            every: false,
            #[cfg(any(test, feature = "testing"))]
            bare: false,
            #[cfg(test)]
            drawn: Vec::new(),
            #[cfg(test)]
            cuts: 0,
        }
    }

    /// Makes the tool's box of `rows`.
    ///
    ///
    ///
    fn set_rows(
        this: &mut WidgetMut<'_, Self>,
        before: Option<Content>,
        rows: Option<Content>,
        texts: &Texts,
    ) {
        let makes = this.widget.makes;
        if let (Some(before), Some(rows)) = (&before, &rows)
            && let Some(edits) = (makes.again)(texts, before, rows)
            && edits.len() == this.widget.popup_texts.len()
        {
            for (&id, edit) in this.widget.popup_texts.iter().zip(edits) {
                this.ctx.mutate_later(id, edit);
            }
            return;
        }
        // Of the rows left out too: a value set while a row is out is there when it comes back.
        let mut in_place = Vec::new();
        let items = match rows.as_ref() {
            Some(Content::List(items)) => items.as_slice(),
            Some(other) => std::slice::from_ref(other),
            None => &[],
        };
        let of_rows = |item: &Content| match item {
            Content::List(rows) => rows.iter().any(|row| matches!(row, Content::Row { .. })),
            _ => false,
        };
        let first = items.iter().position(of_rows);
        let (mut lines, mut giving) = (Vec::new(), 0..0);
        for (index, item) in items.iter().enumerate() {
            let own = match item {
                Content::List(rows) if first == Some(index) => {
                    giving = lines.len()..lines.len() + rows.len();
                    rows.as_slice()
                }
                _ => std::slice::from_ref(item),
            };
            for item in own {
                let made = (makes.one)(texts, item);
                lines.push(made.widget);
                in_place.extend(made.set);
            }
        }
        let words = (1..=giving.len()).map(|n| {
            let more = Text::Message {
                key: ifpdf_view_commands::TextKey::message("meter-more"),
                args: vec![("n", n.to_string())],
            };
            words::text(texts, &more)
        });
        let words = words.collect();
        let mut rows = this.ctx.get_mut(&mut this.widget.rows);
        PopupBox::set(&mut rows, lines, giving, words);
        drop(rows);
        this.widget.popup_texts = in_place;
    }

    /// The mark over the dimmed page while the window waits for its level: the
    /// text, the share as a bar and in percent, the button running `view.draw.stop`; built again
    /// when the percent or the language changes, gone with the wait.
    fn set_mark(
        this: &mut WidgetMut<'_, Self>,
        preparing: Option<f64>,
        language: &str,
        texts: &Texts,
    ) {
        let percent = preparing.map(|share| (share.clamp(0.0, 1.0) * 100.0).floor() as u8);
        let same = match (&this.widget.mark, percent) {
            (Some((was, tag, _)), Some(now)) => *was == now && tag == language,
            (was, now) => was.is_none() && now.is_none(),
        };
        if same {
            return;
        }
        if let Some((_, _, pod)) = this.widget.mark.take() {
            this.ctx.remove_child(pod);
        }
        this.widget.mark_bound.clear();
        if let Some(percent) = percent {
            let makes = this.widget.makes;
            let key = |name: &str| Text::Key(ifpdf_view_commands::TextKey::message(name));
            let text = (makes.one)(texts, &Content::Middle(key("prepare-mark")));
            let share = look::label(format!("{percent} %"));
            let line = Flex::row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .with(
                    NewWidget::new(Bar(f64::from(percent) / 100.0)).erased(),
                    1.0,
                )
                .with_fixed_spacer(8.0.px())
                .with_fixed(NewWidget::new(share).erased());
            let line = NewWidget::new(line).with_props(Gap::ZERO);
            let now = Content::Button {
                label: key("prepare-now"),
                run: ifpdf_view_commands::Invocation::bare(ifpdf_view_commands::DRAW_STOP.as_str()),
                enabled: true,
                tip: None,
            };
            let button = (makes.one)(texts, &now);
            let column = Flex::column()
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_fixed(text.widget)
                .with_fixed(NewWidget::new(SizedBox::new(line).height(ROW.px())).erased())
                .with_fixed(button.widget);
            this.widget.mark_bound = [text.runs, button.runs].concat();
            let column = NewWidget::new(column).with_props(Gap::ZERO);
            let pod = NewWidget::new(TagBox::new(column, None)).to_pod();
            this.widget.mark = Some((percent, language.to_string(), pod));
        }
        this.ctx.children_changed();
        this.ctx.request_layout();
    }

    /// Builds the boxes beside what the tool found: at most [`MOST`], the first in the order of
    /// the places; a box's row of a label wraps, so that a long content is read whole. And the
    /// short pop-up of every thing, shown while the pointer is on its mark: in an [`Inert`]
    /// wrapper, so that it never takes the pointer from its mark.
    ///
    /// Of one series a thing with the page and corners of one before
    /// keeps that one's box (so a press begun on it), its place and the hover; `same_words` where
    /// its texts are in the language they were built in: another one places every box anew.
    fn set_tags(
        this: &mut WidgetMut<'_, Self>,
        tags: Option<Arc<[Tag]>>,
        same_words: bool,
        texts: &Texts,
    ) {
        let was = this.widget.tags.take();
        let before = was.as_deref().unwrap_or_default();
        let all = tags.as_deref().unwrap_or_default();
        let olds = carried(before, all);
        // Asked of the boxes while they are there: a layout comes before the hover is looked for
        // again. One that no layout has seen yet has none, and the answer is the one before.
        if !this.widget.tag_carried {
            let over = |(index, pod): &mut (usize, WidgetPod<TagBox>)| {
                let over = this.ctx.get_mut(pod).ctx.has_hovered();
                over.then_some(*index)
            };
            this.widget.tag_on = this.widget.tag_boxes.iter_mut().find_map(over);
            this.widget.tag_over = this.widget.tag_on.is_some();
        }
        let over = this.widget.tag_over && same_words;
        let on = this.widget.tag_on.filter(|_| same_words);
        let on = on.and_then(|on| before.get(on)).map(thing);
        this.widget.tag_on = on.and_then(|on| all.iter().position(|tag| thing(tag) == on));
        let (surface, makes) = (this.ctx.widget_id(), this.widget.makes);
        let mut boxes: Vec<_> = std::mem::take(&mut this.widget.tag_boxes)
            .into_iter()
            .zip(std::mem::take(&mut this.widget.tag_bound))
            .enumerate()
            .map(|(at, ((index, pod), bound))| (at, index, Some((pod, bound))))
            .collect();
        for pod in std::mem::take(&mut this.widget.tag_hovers) {
            this.ctx.remove_child(pod);
        }
        // Where the things of the boxes before stood, while the same one is opened by hand.
        let stood = (this.widget.tag_places.take())
            .filter(|_| over || same_words && opened(before) == opened(all));
        let mut stays = vec![None; all.len()];
        if over {
            let place = |(at, of, _): &(usize, usize, _)| Some((before.get(*of).map(thing)?, *at));
            let mut held: Vec<_> = boxes.iter().filter_map(place).collect();
            for (tag, stays) in all.iter().zip(&mut stays) {
                let of = held.iter().position(|(of, _)| *of == thing(tag));
                *stays = of.map(|of| held.swap_remove(of).1);
            }
        }
        let mut places = Vec::new();
        let mut sizes = Vec::new();
        let mut order: Vec<usize> = (0..all.len()).collect();
        order.sort_by_key(|i| all.get(*i).map(|tag| rank(tag.first, tag.wrong)));
        for index in order.into_iter().take(MOST) {
            let Some(tag) = all.get(index) else {
                continue;
            };
            let old = olds.get(index).copied().flatten();
            let kept = (boxes.iter_mut())
                .find(|(_, of, held)| Some(*of) == old && held.is_some())
                .and_then(|(at, _, held)| Some((*at, held.take()?)));
            let (pod, bound, at) = match kept {
                Some((at, (mut pod, mut bound))) => {
                    if !same_words || old.and_then(|old| before.get(old)) != Some(tag) {
                        let mut new = Vec::new();
                        let (column, press) = tag_column(makes, texts, tag, &mut new);
                        // Rows that stay while one of them is pressed keep their bindings.
                        if !TagBox::set(&mut this.ctx.get_mut(&mut pod), column, press) {
                            bound.clear();
                        }
                        bound.append(&mut new);
                    }
                    (pod, bound, Some(at))
                }
                None => {
                    let mut bound = Vec::new();
                    let (column, press) = tag_column(makes, texts, tag, &mut bound);
                    let own = TagBox::new(column, press).of(surface);
                    let pod = NewWidget::new(own).to_pod();
                    (pod, bound, None)
                }
            };
            let at = at.or(stays.get(index).copied().flatten());
            let stood = stood.as_ref().zip(at);
            places.push(stood.and_then(|((_, places), at)| places.get(at).copied().flatten()));
            let size = stood.and_then(|(((.., sizes), _), at)| sizes.get(at).copied());
            sizes.push(size.unwrap_or_default());
            this.widget.tag_boxes.push((index, pod));
            this.widget.tag_bound.push(bound);
        }
        for (_, _, held) in boxes {
            if let Some((pod, _)) = held {
                this.ctx.remove_child(pod);
            }
        }
        for tag in all {
            // Its lines run nothing: a press on it is a press on the page.
            let (column, _) = tag_column(makes, texts, tag, &mut Vec::new());
            let inner = NewWidget::new(TagBox::new(column, None)).erased();
            let wrapper = Flex::column()
                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_fixed(inner);
            let wrapper = NewWidget::new(wrapper).with_props(Gap::ZERO);
            let pod = NewWidget::new(Inert::new(wrapper)).to_pod();
            this.widget.tag_hovers.push(pod);
        }
        this.ctx.children_changed();
        let hover = this.widget.hover;
        this.widget.hover = hover.and_then(|hover| olds.iter().position(|old| *old == Some(hover)));
        this.widget.tag_places = stood.map(|((scale, turn, area, _), _)| {
            let laid = (scale, turn, area, sizes);
            (laid, places)
        });
        this.widget.tag_carried = true;
        this.widget.tags = tags;
        this.widget.tag_marks.clear();
        this.ctx.request_layout();
    }

    /// The pointer has left the box `own`: one over its own thing goes off it.
    fn box_left(this: &mut WidgetMut<'_, Self>, own: WidgetId) {
        let w = &mut *this.widget;
        let mut boxes = w.tag_boxes.iter();
        let of = boxes.find_map(|(index, pod)| (pod.id() == own).then_some(*index));
        if of.is_some() && w.tag_covers == of {
            w.tag_left = w.tag_covers.take();
            this.ctx.request_layout();
        }
    }

    /// Shares with the window's root what a press on a box's title is told by.
    pub fn share(this: &mut WidgetMut<'_, Self>, titles: Titles) {
        this.widget.titles = Some(titles);
    }

    /// The boxes are laid out anew after a press on a title: whether that of the box at the same thing
    /// is under the pointer.
    fn judge(this: &mut WidgetMut<'_, Self>) {
        let w = &mut *this.widget;
        let Some(titles) = &w.titles else {
            return;
        };
        let (Some(title), at) = ((titles.now)(), (titles.pointer)()) else {
            return;
        };
        let tags = w.tags.as_deref().unwrap_or_default();
        let own = |(index, _): &&mut (usize, WidgetPod<TagBox>)| {
            tags.get(*index).is_some_and(|tag| thing(tag) == title)
        };
        let own = w.tag_boxes.iter_mut().find(own);
        let stands = own.zip(at).is_some_and(|((_, pod), at)| {
            let own = this.ctx.get_mut(pod);
            let at = own.ctx.window_transform().inverse() * at;
            own.widget.runs_at(at, own.ctx.border_box().size())
        });
        if !stands {
            (titles.gone)();
        }
    }

    /// The signs at the page, `shown`: made, moved and removed as their boxes change, what they say
    /// taken again as it changes or in another language.
    fn set_signs(
        this: &mut WidgetMut<'_, Self>,
        shown: &[Option<Sign>; 2],
        language: &str,
        texts: &Texts,
    ) {
        let same_words = *shown == [None, None] || this.widget.signs_language == language;
        if this.widget.signs_shown == *shown && same_words {
            return;
        }
        let place = |sign: &Sign| {
            let [left, top, right, bottom] = sign.at;
            Rect::new(left, top, right, bottom)
        };
        let group = (shown.iter().flatten().map(place)).reduce(|all, one| all.union(one));
        let (surface, look) = (this.ctx.widget_id(), this.widget.look);
        let mut signs = std::mem::take(&mut this.widget.signs);
        for (sign, shown) in signs.iter_mut().zip(shown) {
            let Some(shown) = shown else {
                if let Some((_, pod)) = sign.take() {
                    this.ctx.remove_child(pod);
                }
                continue;
            };
            let at = place(shown);
            let says = Says {
                name: words::text(texts, &shown.name),
                tip: words::text(texts, &shown.tip),
                heading: shown.heading,
            };
            let group = group.unwrap_or(at) - at.origin().to_vec2();
            match sign {
                Some((was, pod)) => {
                    *was = at;
                    PageSign::set(&mut this.ctx.get_mut(pod), says, group);
                }
                None => {
                    let made = NewWidget::new(PageSign::new(surface, says, group, look));
                    *sign = Some((at, made.to_pod()));
                }
            }
        }
        this.widget.signs = signs;
        this.widget.signs_shown = shown.clone();
        this.widget.signs_language = language.to_string();
        this.ctx.children_changed();
        this.ctx.request_layout();
    }

    /// The sign of a linked window, `shown`: made, set and removed.
    fn set_chain(this: &mut WidgetMut<'_, Self>, shown: Option<&Linked>) {
        if this.widget.chain.as_ref().map(|(says, _)| says) == shown {
            return;
        }
        match (this.widget.chain.take(), shown) {
            (Some((_, mut pod)), Some(says)) => {
                Chain::set(&mut this.ctx.get_mut(&mut pod), says.clone());
                this.widget.chain = Some((says.clone(), pod));
                redraw!(this.widget, this.ctx);
                return;
            }
            (Some((_, pod)), None) => this.ctx.remove_child(pod),
            (None, Some(says)) => {
                let made = NewWidget::new(Chain::new(this.ctx.widget_id(), says.clone()));
                this.widget.chain = Some((says.clone(), made.to_pod()));
            }
            (None, None) => {}
        }
        this.ctx.children_changed();
        this.ctx.request_layout();
    }

    /// Where that sign stands: under what the frame lays over the page.
    fn chain_at(&self) -> Rect {
        let corner = Point::new(chain::OFF, self.free_top + chain::OFF);
        Rect::from_origin_size(corner, Size::new(chain::SIDE, chain::SIDE))
    }

    /// Its lower left corner, where its menu opens.
    pub(crate) fn chain_corner(&self) -> [f64; 2] {
        let at = self.chain_at();
        [at.x0, at.y1]
    }

    fn paint_chain(&self, painter: &mut Painter<'_>) {
        if let Some((says, _)) = &self.chain {
            chain::draw(painter, self.chain_at(), says.alone);
        }
    }

    /// The canvases over the page, `shown`: made, set and removed by their keys.
    fn set_canvases(this: &mut WidgetMut<'_, Self>, shown: &[OverPage]) {
        let was = &this.widget.canvases;
        if was.iter().map(|(of, _)| of).eq(shown) {
            return;
        }
        let (lays, surface) = (this.widget.makes.over, this.ctx.widget_id());
        let mut old = std::mem::take(&mut this.widget.canvases);
        for now in shown {
            let stood = old.iter().position(|(of, _)| of.key == now.key);
            let pod = match stood.map(|at| old.remove(at)) {
                Some((was, mut pod)) => {
                    if was != *now {
                        (lays.set)(this.ctx.get_mut(&mut pod), now);
                    }
                    pod
                }
                None => {
                    this.widget.page_told = None;
                    (lays.make)(now, surface).to_pod()
                }
            };
            this.widget.canvases.push((now.clone(), pod));
        }
        for (_, gone) in old {
            this.ctx.remove_child(gone);
        }
        match (this.widget.above.take(), shown.is_empty()) {
            (Some((_, above)), true) => this.ctx.remove_child(above),
            (None, false) => {
                let shared = Shared::default();
                let above = NewWidget::new(Above(Shared::clone(&shared))).to_pod();
                this.widget.above = Some((shared, above));
            }
            (above, _) => this.widget.above = above,
        }
        this.ctx.children_changed();
        this.ctx.request_layout();
    }

    /// The page may lie elsewhere now: its canvases are told in the compose of this turn, in which the
    /// surface has its place in the window.
    fn place_canvases(this: &mut WidgetMut<'_, Self>) {
        if this.widget.canvases.is_empty() {
            return;
        }
        let (place, display) = (this.ctx.to_window(Point::ZERO), this.ctx.scale_factor());
        let size = this.ctx.content_box().size();
        if this.widget.page_at(place, size, display) != this.widget.page_told {
            this.ctx.request_compose();
        }
    }

    /// Where the page lies on a surface of `size` whose top left stands at `place` in the window: by the
    /// placement its picture is drawn with.
    fn page_at(&self, place: Point, size: Size, display: f64) -> Option<PageAt> {
        let painted = &self.painted;
        let (device, [width, height]) = (Affine::new(painted.device?), painted.page?);
        let placement = Placement::new(
            painted.origin,
            painted.scale,
            painted.orientation,
            [place.x, place.y],
            display,
        );
        let map = Affine::scale(display)
            * Affine::translate(place.to_vec2())
            * painted.map(&placement)?
            * Affine::translate((0.0, painted.down()))
            * device;
        // Of a page at an angle the sides of the upright one: in its user space they are straight.
        let (to, [width, height]) = match painted.askew {
            Some(askew) => (painted.upright(Affine::IDENTITY), askew.sides),
            None => (Affine::IDENTITY, [width, height]),
        };
        // A page with no width or a zoom of none has no way back.
        if !(map.determinant().is_normal() && map.is_finite()) {
            return None;
        }
        let whole = Rect::new(0.0, 0.0, width, height);
        let shown = (device.inverse() * to).transform_rect_bbox(whole);
        let seen = Affine::scale(display).transform_rect_bbox(Rect::from_origin_size(place, size));
        Some(PageAt::new(
            self.page_document,
            painted.page_number,
            [shown.x0, shown.y0, shown.x1, shown.y1],
            map.as_coeffs(),
            [seen.x0, seen.y0, seen.x1, seen.y1],
        ))
    }

    /// The surface stands at another place in the window: its picture and the canvases over it are
    /// snapped to whole pixels there, and the toolkit paints and composes no widget that moved and kept
    /// its size.
    pub fn moved(this: &mut WidgetMut<'_, Self>) {
        redraw!(this.widget, this.ctx);
        if !this.widget.canvases.is_empty() {
            this.ctx.request_compose();
        }
    }

    /// The canvases over the page, the lowest first.
    pub fn canvases(&self) -> impl Iterator<Item = WidgetId> {
        self.canvases.iter().map(|(_, pod)| pod.id())
    }

    /// The pointer went off the surface, or off a sign at the page, which is the page's to the tool
    /// and to the short pop-up of a mark: while it is on either, nothing. Else the pop-up goes, and
    /// with no button held a `Leave`, so that what follows the pointer is not drawn at
    /// its last place; with one held the drag goes on to its release.
    pub fn left(this: &mut WidgetMut<'_, Self>) {
        let mut over = this.ctx.is_hovered();
        for (_, pod) in this.widget.signs.iter_mut().flatten() {
            over |= this.ctx.get_mut(pod).ctx.is_hovered();
        }
        if let Some((_, pod)) = &mut this.widget.chain {
            over |= this.ctx.get_mut(pod).ctx.is_hovered();
        }
        for (_, pod) in &mut this.widget.canvases {
            over |= this.ctx.get_mut(pod).ctx.is_hovered();
        }
        if over {
            return;
        }
        Surface::unhover(this);
        this.widget.pointer = None;
        if this.widget.sizes_stale() {
            redraw!(this.widget, this.ctx);
        }
        if this.widget.held.is_empty() {
            let leave = ifpdf_view_commands::PointerEvent {
                kind: PointerKind::Leave,
                button: None,
                mods: Mods::NONE,
                surface: SurfacePoint {
                    x: this.widget.last.x,
                    y: this.widget.last.y,
                },
                page: None,
            };
            (this.ctx).submit_action::<PageAct>(PageAct::Pointer(leave));
        }
    }

    /// The short pop-up of a mark goes. A canvas over the page asks for it as it takes a press, which the
    /// surface does not hear of: with a button held there is none.
    pub fn unhover(this: &mut WidgetMut<'_, Self>) {
        if this.widget.hover.take().is_some() {
            this.ctx.request_layout();
        }
    }

    /// The marks of the dense sheet as last laid.
    #[cfg(any(test, feature = "testing"))]
    pub fn tag_marks(&self) -> &[TagMark] {
        &self.tag_marks
    }

    /// The short pop-up shown beside the mark under the pointer.
    #[cfg(any(test, feature = "testing"))]
    pub fn hovered(&self) -> Option<WidgetId> {
        let index = self.hover?;
        self.tag_marks.iter().find(|mark| mark.index == index)?;
        self.tag_hovers.get(index).map(WidgetPod::id)
    }

    /// The cell the timing log reads.
    pub fn cell(&self) -> Cell {
        Arc::clone(&self.cell)
    }

    /// The place of the first label's box.
    #[cfg(any(test, feature = "testing"))]
    pub fn label_rect(&self) -> Option<Rect> {
        self.label_rect
    }

    /// The place of the tool's pop-up.
    #[cfg(any(test, feature = "testing"))]
    pub fn popup_rect(&self) -> Option<Rect> {
        self.popup_rect
    }

    /// The box of its rows and the widgets of it set in place.
    #[cfg(any(test, feature = "testing"))]
    pub fn popup_parts(&self) -> (WidgetId, &[WidgetId]) {
        (self.rows.id(), &self.popup_texts)
    }

    /// Its paints so far.
    #[cfg(any(test, feature = "testing"))]
    pub fn paints(&self) -> u64 {
        self.paints
    }

    /// The top left corner of the deeper zoom's box, as last drawn.
    #[cfg(any(test, feature = "testing"))]
    pub fn lens(&self) -> Option<Point> {
        self.lens.map(|(_, corner)| corner)
    }

    /// The deeper zoom's reticle, as held.
    #[cfg(any(test, feature = "testing"))]
    pub fn reticle(&self) -> Option<&Laid> {
        self.reticle.as_ref()
    }

    /// The deeper zoom's marks, true to the artwork by the raster it shows: never by the zoom and the
    /// times set, for the ppi is rounded and near the top of the zoom the times are fewer.
    fn marks_of(deeper: &DeeperShown, display: f64, texts: &Texts) -> Marks {
        let scale = f64::from(deeper.ppi) / 25.4 / display;
        // The setting's sight for every tool; a tool's line is drawn over it.
        let sight = match deeper.reticle {
            Reticle::Chevron => Sight::Chevron,
            Reticle::Crosshair => Sight::Crosshair,
        };
        let words = [deeper.units, Units::Points].map(|unit| {
            let word = in_unit("gauge-unit", unit, Vec::new());
            words::text(texts, &word)
        });
        marks(
            scale,
            deeper.units,
            sight,
            deeper.line,
            words.each_ref().map(String::as_str),
        )
    }

    /// Takes what the view shows; the image is made only for a new picture.
    pub fn set(this: &mut WidgetMut<'_, Self>, shown: &Shown, texts: &Texts) {
        let began = Instant::now();
        let old = std::mem::take(&mut this.widget.pictures);
        let same = old.len() == shown.pictures.len()
            && old
                .iter()
                .zip(&shown.pictures)
                .all(|((picture, _), new)| Arc::ptr_eq(picture, new));
        let mut cut = 0;
        #[cfg(test)]
        {
            this.widget.cuts += shown
                .pictures
                .iter()
                .filter(|new| !old.iter().any(|(picture, _)| Arc::ptr_eq(picture, new)))
                .count();
        }
        this.widget.pictures = cut_pictures(&old, &shown.pictures, &mut cut);
        // The deeper zoom's pictures as the view's; the rest of it is compared with what is painted.
        let own = (shown.deeper.as_ref()).map_or(&[][..], |deeper| &deeper.pictures);
        let same_own = this.widget.deeper.len() == own.len()
            && (this.widget.deeper.iter().zip(own))
                .all(|((picture, _), new)| Arc::ptr_eq(picture, new));
        if !same_own {
            this.widget.deeper = cut_pictures(&this.widget.deeper, own, &mut cut);
        }
        let deeper = (shown.deeper.as_ref()).map(|deeper| DeeperShown {
            pictures: Vec::new(),
            ..deeper.clone()
        });
        if deeper.is_none() {
            this.widget.lens = None;
        }
        // The words are the language's, which nothing else here tells: so the marks are made at every
        // call and compared.
        let display = this.ctx.scale_factor();
        let marks = (deeper.as_ref()).map(|deeper| Self::marks_of(deeper, display, texts));
        let same_marks = this.widget.reticle.as_ref().map(Laid::marks) == marks.as_ref();
        if !same_marks {
            let (font, layout) = this.ctx.text_contexts();
            let before = this.widget.reticle.take();
            this.widget.reticle = marks.map(|marks| {
                Laid::new(marks, before.as_ref(), |text, size| {
                    let mut styles = StyleSet::new(size as f32);
                    look::text_styles(&mut styles);
                    styles.insert(StyleProperty::FontWeight(FontWeight::SEMI_BOLD));
                    lay_text(font, layout, &styles, text, None)
                })
            });
        }
        let sizes: Vec<_> = (shown.boxes.iter())
            .flat_map(|boxes| {
                box_sizes(boxes, shown.units)
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, sized)| {
                        let [name, size] = sized?.map(|text| words::text(texts, &text));
                        Some((index, name, size))
                    })
            })
            .collect();
        if sizes != this.widget.painted.sizes {
            let (font, layout) = this.ctx.text_contexts();
            this.widget.size_labels = (sizes.iter())
                .map(|(index, name, size)| SizeLabel::new(font, layout, *index, name, size))
                .collect();
        }
        let apart = shown.apart.as_ref().and_then(|(image, by)| {
            let at = (shown.pictures.iter()).position(|picture| Arc::ptr_eq(picture, image))?;
            Some((at, *by))
        });
        let painted = Painted {
            apart,
            ppi: shown.ppi,
            sheet: shown.sheet,
            lines: shown.lines,
            finer: shown.finer,
            scale: shown.scale,
            origin: shown.origin,
            orientation: shown.orientation,
            page: shown.page,
            askew: shown.askew,
            paper: shown.paper,
            stage: shown.stage,
            seams: shown.seams,
            seam_places: shown.seam_places.clone(),
            seam_cut: shown.seam_cut.clone(),
            side: shown.side,
            lit: shown.lit,
            boxes: shown.boxes,
            sizes,
            page_number: shown.page_number,
            device: shown.device,
            marks: shown.overlay.clone(),
            letters: (shown.overlay.iter())
                .filter_map(|mark| match &mark.shape {
                    Shape::Letter { letter, .. } => {
                        Some(letter.words(Some(texts), &words::language()))
                    }
                    _ => None,
                })
                .collect(),
            deeper,
        };
        let before = std::mem::replace(&mut this.widget.painted, painted);
        if !same || !same_own || !same_marks || before != this.widget.painted {
            redraw!(this.widget, this.ctx);
        }
        Surface::set_canvases(this, &shown.canvases);
        this.widget.page_document = shown.page_document;
        Surface::place_canvases(this);
        let changed = !same
            || before.ppi != shown.ppi
            || before.sheet != shown.sheet
            || before.page != shown.page
            || before.askew != shown.askew
            || before.stage != shown.stage
            || before.scale != shown.scale
            || before.origin != shown.origin
            || before.orientation != shown.orientation
            || before.device != shown.device;
        // Masonry asks for the pointer only in its pointer pass: a new look asks for one, so
        // Space changes the pointer with no move.
        if this.widget.look != shown.look {
            this.widget.look = shown.look;
            this.ctx.request_cursor_icon_change();
            for (_, pod) in this.widget.signs.iter_mut().flatten() {
                PageSign::look(&mut this.ctx.get_mut(pod), shown.look);
            }
        }
        // The label's box is placed in layout from its anchor through the view: lay it out again
        // when only the view moves, as the marks themselves stay the same.
        let moved = before.sheet != shown.sheet
            || before.scale != shown.scale
            || before.origin != shown.origin
            || before.orientation != shown.orientation
            || before.device != shown.device;
        let placed = this.widget.label_lines.is_some() || !this.widget.tag_boxes.is_empty();
        if (moved && placed) || before.marks != shown.overlay {
            this.ctx.request_layout();
        }

        let lines = shown.overlay.iter().find_map(|mark| match &mark.shape {
            Shape::Label { lines, .. } => Some(lines.clone()),
            _ => None,
        });
        if this.widget.label_lines != lines {
            let makes = this.widget.makes;
            let mut inert = this.ctx.get_mut(&mut this.widget.label);
            let mut column = Inert::child(&mut inert);
            Flex::clear(&mut column);
            for line in lines.iter().flatten() {
                let item = Content::Label(line.clone());
                Flex::add_fixed(&mut column, (makes.one)(texts, &item).widget);
            }
            drop(column);
            drop(inert);
            this.widget.label_lines = lines;
            this.ctx.request_layout();
        }
        if this.widget.popup != shown.popup {
            let rows = |popup: &Option<Popup>| popup.as_ref().map(|popup| popup.rows.clone());
            let (before, rows) = (rows(&this.widget.popup), rows(&shown.popup));
            if before != rows {
                Surface::set_rows(this, before, rows, texts);
            }
            this.widget.popup = shown.popup.clone();
            this.ctx.request_layout();
        }
        // The boxes beside what the tool found, built again when they or the language change.
        let language = words::language().tag().to_string();
        Surface::set_mark(this, shown.preparing, &language, texts);
        Surface::set_signs(this, &shown.signs, &language, texts);
        Surface::set_chain(this, shown.linked.as_ref());
        let same_tags = match (&this.widget.tags, &shown.tags) {
            (Some(was), Some(now)) => Arc::ptr_eq(was, now) || was == now,
            (was, now) => was.is_none() && now.is_none(),
        };
        if !same_tags || this.widget.tags_language != language {
            let same_words = this.widget.tags_language == language;
            Surface::set_tags(this, shown.tags.clone(), same_words, texts);
            this.widget.tags_language = language;
        }
        // An area the session lacks (a report lost before the Window took actions) goes again.
        if let Some(measured) = this.widget.measured
            && measured != shown.area
        {
            let (width, height, scale) = measured;
            this.ctx.submit_action::<PageAct>(PageAct::Area {
                width,
                height,
                scale,
            });
        }
        // So does the top of its free part: a document that comes to this surface learns it here.
        if this.widget.free_top != shown.free_top {
            Surface::tell_free_top(this);
        }
        let mut cell = this
            .widget
            .cell
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        cell.set += began.elapsed();
        cell.cut += cut;
        cell.cut_bytes += cut as u64 * PIECE_BYTES;
        if !same || !same_own {
            let cuts = this.widget.pictures.iter().chain(&this.widget.deeper);
            let pieces: usize = cuts.map(|(_, pieces)| pieces.len()).sum();
            cell.held = Some(pieces as u64 * PIECE_BYTES);
        }
        cell.changed |= changed;
    }
}

/// The one placement of what the surface draws over the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The view's origin rounded to whole device pixels of the window, in the surface's logical
    /// pixels.
    pub origin: [f64; 2],
    scale: f64,
    orientation: Orientation,
}

impl Placement {
    /// The placement of a view's `origin`, `scale` and `orientation` on a surface whose top left
    /// stands at `place` in the window (logical pixels), at `display` device pixels per logical
    /// pixel.
    pub fn new(
        origin: [f64; 2],
        scale: f64,
        orientation: Orientation,
        place: [f64; 2],
        display: f64,
    ) -> Placement {
        let display = if display.is_finite() && display > 0.0 {
            display
        } else {
            1.0
        };
        let round =
            |origin: f64, place: f64| ((place + origin) * display).round() / display - place;
        Placement {
            origin: [round(origin[0], place[0]), round(origin[1], place[1])],
            scale,
            orientation,
        }
    }

    /// The map of the page's points (y down from its top left; `size` its sides) to the
    /// surface: for the paper and any overlay in points.
    pub fn page(&self, size: [f64; 2]) -> Affine {
        Affine::translate((self.origin[0], self.origin[1]))
            * Affine::scale(self.scale)
            * Affine::new(self.orientation.affine(size))
    }

    /// The map of the pixels of a region of a page raster at `ppi` turned within `sides`: the
    /// raster's own sides, or for a picture at another ppi the present sheet's at its own.
    pub(crate) fn raster(&self, ppi: u32, sides: [f64; 2], region: Region) -> Affine {
        Affine::translate((self.origin[0], self.origin[1]))
            * Affine::scale(self.scale * 72.0 / f64::from(ppi))
            * Affine::new(self.orientation.affine(sides))
            * Affine::translate((f64::from(region.x), f64::from(region.y)))
    }

    /// The map of the pixels of a region of a picture: its raster stands by its corner on the
    /// page's, about which the view is turned.
    fn picture(&self, picture: &ViewImage, sides: [f64; 2], region: Region) -> Affine {
        let [x, y] = picture.corner.map(|side| side as f64);
        let at = (x + f64::from(region.x), y + f64::from(region.y));
        self.raster(
            picture.ppi,
            sides,
            Region {
                x: 0,
                y: 0,
                ..region
            },
        ) * Affine::translate(at)
    }
}

/// Logical pixels beyond the area an edge is still stroked over, so its ends lie outside.
const MARGIN: f64 = 8.0;

/// The part `[t0, t1]` of the segment `a`–`b` inside `rect` (Liang–Barsky), if any.
/// The lines of a box beside a found thing, and the command of its first line with whether that
/// line is folded: a row of a label wraps, so that a long content is read whole.
fn tag_column(
    makes: Makes,
    texts: &Texts,
    tag: &Tag,
    runs: &mut Runs,
) -> (
    NewWidget<Flex>,
    Option<(ifpdf_view_commands::Invocation, bool)>,
) {
    let items = match &tag.rows {
        Content::List(items) => items.as_slice(),
        other => std::slice::from_ref(other),
    };
    let mut column = Flex::column().cross_axis_alignment(CrossAxisAlignment::Stretch);
    let among = (makes.among)(texts, items);
    let mut press = None;
    for item in items {
        let widget = match item {
            // A content with no space in it breaks too: it is read whole.
            Content::Label(label) => {
                let label = look::label(words::text(texts, label))
                    .with_style(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
                NewWidget::new(label)
                    .with_props(LineBreaking::WordWrap)
                    .erased()
            }
            // The first line among several: as wide as its text; a click on it opens a short
            // pop-up, wherever it is, or closes the open one.
            Content::Row { items, run, .. } => {
                let folded = |item: &Content| {
                    matches!(
                        item,
                        Content::Fold {
                            folded: Some(true),
                            ..
                        }
                    )
                };
                let folded = items.iter().any(folded);
                press = run.clone().map(|run| (run, folded));
                let mut line = Flex::row().cross_axis_alignment(CrossAxisAlignment::Center);
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        line = line.with_fixed_spacer(4.0.px());
                    }
                    let made = (makes.one)(texts, item);
                    runs.extend(made.runs);
                    line = match item {
                        Content::Middle(_) | Content::Label(_) => line.with(made.widget, 1.0),
                        _ => line.with_fixed(made.widget),
                    };
                }
                let line = NewWidget::new(line).with_props(Gap::ZERO);
                NewWidget::new(SizedBox::new(line).height(ROW.px())).erased()
            }
            other => {
                let made = among(other);
                runs.extend(made.runs);
                made.widget
            }
        };
        column = column.with_fixed(widget);
    }
    (NewWidget::new(column).with_props(Gap::ZERO), press)
}

/// Of each tag of `now` the one of `before` it is carried over from: both of a series,
/// of the same page and corners; each of `before` once.
fn carried(before: &[Tag], now: &[Tag]) -> Vec<Option<usize>> {
    let mut taken = vec![false; before.len()];
    let of = |tag: &Tag| {
        if !tag.series {
            return None;
        }
        let at = before.iter().zip(&taken).position(|(old, taken)| {
            !taken && old.series && (old.page, old.corners) == (tag.page, tag.corners)
        })?;
        if let Some(taken) = taken.get_mut(at) {
            *taken = true;
        }
        Some(at)
    };
    now.iter().map(of).collect()
}

/// The thing a tag is of: its page and its corners.
fn thing(tag: &Tag) -> Title {
    (tag.page, tag.corners)
}

/// The things whose box was opened by hand.
fn opened(tags: &[Tag]) -> Vec<Title> {
    tags.iter().filter(|tag| tag.first).map(thing).collect()
}

/// The size of a box beside a found thing: as wide as its text and at most [`TAG_WIDTH`].
fn tag_size(ctx: &mut LayoutCtx<'_>, pod: &mut WidgetPod<impl Widget + ?Sized>) -> Size {
    let width = ctx
        .compute_length(
            pod,
            LenDef::MaxContent,
            LayoutSize::NONE,
            Axis::Horizontal,
            None,
        )
        .get()
        .min(TAG_WIDTH);
    let height = ctx
        .compute_length(
            pod,
            LenDef::MaxContent,
            LayoutSize::NONE,
            Axis::Vertical,
            Some(width.px()),
        )
        .get();
    Size::new(width, height)
}

/// Where a box beside a found thing stands, as a distance from the thing's frame, and whether it
/// is joined to it by a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    offset: Vec2,
    joined: bool,
}

/// The mark of a found thing with no box beside it: the
/// thing's index, the mark's center at the upper right corner of the thing's frame as seen, that
/// frame, its color, whether the thing has a fault, the line to its joined box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagMark {
    pub index: usize,
    pub at: Point,
    pub frame: Rect,
    pub color: Color,
    pub wrong: bool,
    pub line: Option<Line>,
}

impl TagMark {
    /// The square around the mark's disk and ring.
    pub fn disk(&self) -> Rect {
        let half = DISK + RING;
        Rect::new(
            self.at.x - half,
            self.at.y - half,
            self.at.x + half,
            self.at.y + half,
        )
    }

    /// Whether `at` is on the mark.
    fn holds(&self, at: Point) -> bool {
        (at - self.at).hypot() <= DISK + RING
    }
}

/// The line joining a thing's frame to its box: from the point of the frame nearest the box's
/// center to the point of the box nearest the frame's center.
fn joining(frame: Rect, place: Rect) -> Line {
    let nearest = |rect: Rect, to: Point| {
        Point::new(
            to.x.clamp(rect.x0, rect.x1.max(rect.x0)),
            to.y.clamp(rect.y0, rect.y1.max(rect.y0)),
        )
    };
    Line::new(
        nearest(frame, place.center()),
        nearest(place, frame.center()),
    )
}

/// Draws a mark of a found thing with no box beside it: a disk of [`DISK`] in its color, a white
/// ring, and in white "!" where the thing has a fault, else "i".
fn draw_tag_mark(painter: &mut Painter<'_>, mark: &TagMark) {
    let at = mark.at;
    let disk = Circle::new(at, DISK);
    painter.fill(disk, mark.color).draw();
    painter
        .stroke(disk, &Stroke::new(RING), color::page::LIGHT)
        .draw();
    let (stem, dot) = if mark.wrong {
        ((-4.5, 0.5), 3.5)
    } else {
        ((-1.0, 4.5), -3.5)
    };
    let stem = Line::new((at.x, at.y + stem.0), (at.x, at.y + stem.1));
    let stroke = Stroke::new(2.0).with_caps(Cap::Round);
    painter.stroke(stem, &stroke, color::page::LIGHT).draw();
    painter
        .fill(Circle::new((at.x, at.y + dot), 1.2), color::page::LIGHT)
        .draw();
}

fn clip_segment(a: Point, b: Point, rect: Rect) -> Option<(f64, f64)> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let mut range = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, a.x - rect.x0),
        (dx, rect.x1 - a.x),
        (-dy, a.y - rect.y0),
        (dy, rect.y1 - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                range.0 = range.0.max(t);
            } else {
                range.1 = range.1.min(t);
            }
        }
    }
    (range.0 <= range.1).then_some(range)
}

/// The boxes of `boxes` drawn over the page, the declared ones ([`PageBoxes::declared`]) in the
/// order Media, Crop, Bleed, Trim, Art: each its place in [`BOX_COLORS`], its rectangle and its corners by `map`. One whose
/// mapped corners are not finite is not drawn. The one list of the frames' lines, of the
/// pointer's test and of the sizes' labels.
fn drawn_boxes(
    boxes: &PageBoxes,
    map: Affine,
) -> impl Iterator<Item = (usize, ShownRect, [Point; 4])> {
    boxes.declared().filter_map(move |(index, rect)| {
        let corners = [
            (rect.left, rect.top),
            (rect.right, rect.top),
            (rect.right, rect.bottom),
            (rect.left, rect.bottom),
        ]
        .map(|corner| map * Point::from(corner));
        (corners.iter().all(|p| p.is_finite())).then_some((index, rect, corners))
    })
}

/// The strokes of each declared box of `boxes` by `map` (page points to the surface), in the
/// order Media, Crop, Bleed, Trim, Art: 1 logical pixel, the trim dashed 4 on 4 off from its top
/// left corner in page points along its top edge. Each edge is stroked only within the visible
/// `area` and a margin, the dash's phase carried along the whole outline and kept below one
/// period, so a box of any size costs the same. A box whose mapped
/// corners are not finite is skipped, and so is an edge whose length, clipped ends or dash phase
/// are not: every stroke
/// is finite.
pub fn box_strokes(boxes: &PageBoxes, map: Affine, area: Rect) -> Vec<(Line, Stroke, Color)> {
    let visible = area.inflate(MARGIN, MARGIN);
    let mut strokes = Vec::new();
    for (index, _, corners) in drawn_boxes(boxes, map) {
        let [r, g, b] = BOX_COLORS.get(index).copied().unwrap_or_default();
        let color = Color::from_rgb8(r, g, b);
        let mut run = 0.0_f64;
        for (at, start) in corners.iter().enumerate() {
            let end = corners.get((at + 1) % 4).copied().unwrap_or(*start);
            let length = start.distance(end);
            if !length.is_finite() {
                continue;
            }
            if let Some((t0, t1)) = clip_segment(*start, end, visible) {
                let phase = (run + t0 * length).rem_euclid(8.0);
                let line = Line::new(start.lerp(end, t0), start.lerp(end, t1));
                if phase.is_finite() && line.p0.is_finite() && line.p1.is_finite() {
                    let stroke = if index == 3 {
                        Stroke::new(1.0).with_dashes(phase, [4.0, 4.0])
                    } else {
                        Stroke::new(1.0)
                    };
                    strokes.push((line, stroke, color));
                }
            }
            run = (run + length).rem_euclid(8.0);
        }
    }
    strokes
}

/// The map of a mark's space to the surface: the page shown's by its `device` then `map`, a copy's
/// moved between the two, the surface's as it is; `None` for another page or while either map is
/// missing.
fn mark_map(
    mark: &Mark,
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
) -> Option<Affine> {
    match mark.space {
        Space::Page(n) if n == page => Some(map? * Affine::new(device?)),
        Space::Copy { page: n, by } if n == page => {
            Some(map? * Affine::translate((by[0], by[1])) * Affine::new(device?))
        }
        Space::Page(_) | Space::Copy { .. } => None,
        Space::Surface => Some(Affine::IDENTITY),
    }
}

/// The labels of a tool's marks: each anchor `at` by its mark's map, the side away
/// from `from` (the signs of the mapped `at − from` per axis, 0 counting as +1) and the lines; a
/// label whose anchor is not inside `area` is dropped.
pub fn mark_labels(
    marks: &[Mark],
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    area: Rect,
) -> Vec<(Point, [f64; 2], &[Text])> {
    let mut labels = Vec::new();
    for mark in marks {
        let Shape::Label { at, from, lines } = &mark.shape else {
            continue;
        };
        let Some(to) = mark_map(mark, page, device, map) else {
            continue;
        };
        let (at, from) = (
            to * Point::new(at[0], at[1]),
            to * Point::new(from[0], from[1]),
        );
        if !at.is_finite() || !area.contains(at) {
            continue;
        }
        let sign = |d: f64| if d < 0.0 { -1.0 } else { 1.0 };
        labels.push((
            at,
            [sign(at.x - from.x), sign(at.y - from.y)],
            lines.as_slice(),
        ));
    }
    labels
}

/// A selection rectangle: a `Space::Surface` rectangle of `Style::Selection`,
/// painted by [`crisp_rect`], not by [`mark_strokes`].
fn selection(mark: &Mark) -> Option<Rect> {
    match (mark.space, &mark.shape, mark.style) {
        (
            Space::Surface,
            Shape::Rectangle {
                left,
                bottom,
                right,
                top,
            },
            Style::Selection,
        ) => Some(Rect::new(*left, *top, *right, *bottom)),
        _ => None,
    }
}

/// A frame's inner side as it is drawn: an upright rectangle on whole device pixels, or the
/// corners of a turned code moved outward.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Framed {
    Upright(Rect),
    Turned([Point; 4]),
}

/// Corners as a closed line.
fn closed(corners: impl IntoIterator<Item = Point>) -> BezPath {
    let mut path = BezPath::new();
    for (at, corner) in corners.into_iter().enumerate() {
        match at {
            0 => path.move_to(corner),
            _ => path.line_to(corner),
        }
    }
    path.close_path();
    path
}

/// The corners of a rectangle, from its top left one along its top side.
const fn corners(rect: Rect) -> [Point; 4] {
    [
        Point::new(rect.x0, rect.y0),
        Point::new(rect.x1, rect.y0),
        Point::new(rect.x1, rect.y1),
        Point::new(rect.x0, rect.y1),
    ]
}

/// The sides of corners, each from a corner to the next.
const fn sides([a, b, c, d]: [Point; 4]) -> [(Point, Point); 4] {
    [(a, b), (b, c), (c, d), (d, a)]
}

/// The corners of a convex quadrilateral with each side moved `by` outward, along its normal: a
/// corner moves by the sum of its two sides' normals over one and their dot product.
fn outward(corners: [Point; 4], by: f64) -> [Point; 4] {
    let center = corners
        .iter()
        .fold(Point::ZERO, |sum, corner| sum + corner.to_vec2() / 4.0);
    let [n0, n1, n2, n3] = sides(corners).map(|(from, to)| {
        let along = (to - from).normalize();
        let normal = Vec2::new(along.y, -along.x);
        if normal.dot(from.midpoint(to) - center) < 0.0 {
            -normal
        } else {
            normal
        }
    });
    let moved = |corner: Point, before: Vec2, after: Vec2| {
        corner + (before + after) * (by / (1.0 + before.dot(after)))
    };
    let [a, b, c, d] = corners;
    [
        moved(a, n3, n0),
        moved(b, n0, n1),
        moved(c, n1, n2),
        moved(d, n2, n3),
    ]
}

/// Whether every side of corners on the device runs along an axis: an upright rectangle.
fn upright(corners: [Point; 4]) -> bool {
    sides(corners)
        .iter()
        .all(|(from, to)| (from.x - to.x).abs() < 1e-6 || (from.y - to.y).abs() < 1e-6)
}

/// The frames of the marks on the surface: the inner side of
/// the strokes, the width of the one in the mark's color, on whole device pixels at display
/// `scale` where upright, the colors, and whether that stroke is dashed; only those
/// that reach into `area`. A frame whose corners are not an upright rectangle on the device goes
/// through them, its sides moved outward. The whole frame of a level ([`Style::Sign`]) is in `area`
/// where its object is, to within a pixel: its sides are moved in.
fn mark_frames(
    marks: &[Mark],
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    (area, scale): (Rect, f64),
) -> Vec<(Framed, f64, Hues, bool)> {
    let round = |v: f64| (v * scale).round() / scale;
    let frame = |mark: &Mark| {
        let Shape::Frame { corners, strong } = &mark.shape else {
            return None;
        };
        let own = |[r, g, b]: [u8; 3]| Hues {
            stroke: Color::from_rgb8(r, g, b),
            round: color::page::LIGHT,
            band: None,
        };
        let (hues, dashed) = match mark.style {
            Style::Color(color) => (own(color), false),
            Style::Dashed(color) => (own(color), true),
            Style::Sign(level) => level_hues(level),
            _ => return None,
        };
        let width = round(if *strong { 3.0 } else { 1.0 }).max(1.0 / scale);
        let map = mark_map(mark, page, device, map)?;
        let points = corners.map(|[x, y]| map * Point::new(x, y));
        let [a, b_, c, d] = points;
        let rect = Rect::from_points(a, c).union(Rect::from_points(b_, d));
        // A level's frame of an object wholly in the area is wholly there: the area its inner side
        // keeps to, on whole device pixels.
        let within = matches!(mark.style, Style::Sign(_)) && {
            let area = area.inflate(1.0, 1.0);
            area.union(rect) == area
        };
        let out = width + 1.0_f64.max(1.0 / scale);
        let kept = Rect::new(
            ((area.x0 + out) * scale).ceil() / scale,
            ((area.y0 + out) * scale).ceil() / scale,
            ((area.x1 - out) * scale).floor() / scale,
            ((area.y1 - out) * scale).floor() / scale,
        );
        let small = rect.width().max(rect.height()) < FRAME_LEAST;
        // The bold frame of a level leads the eye to a place shown, which may be a few pixels: the page
        // does not come nearer to it.
        let bold = *strong && matches!(mark.style, Style::Sign(_));
        let least = if bold { BOLD_LEAST } else { FRAME_LEAST };
        let framed = if small || upright(points) {
            let rect = if small {
                Rect::from_center_size(rect.center(), (least, least))
            } else {
                let out = rect.inflate(FRAME_OUT, FRAME_OUT);
                match bold {
                    true => {
                        let sides = [out.width(), out.height()].map(|side| side.max(least));
                        Rect::from_center_size(out.center(), (sides[0], sides[1]))
                    }
                    false => out,
                }
            };
            let rect = Rect::new(
                round(rect.x0),
                round(rect.y0),
                round(rect.x1),
                round(rect.y1),
            );
            Framed::Upright(match within {
                true => Rect::new(
                    rect.x0.max(kept.x0).min(kept.x1 - least),
                    rect.y0.max(kept.y0).min(kept.y1 - least),
                    rect.x1.min(kept.x1).max(kept.x0 + least),
                    rect.y1.min(kept.y1).max(kept.y0 + least),
                ),
                false => rect,
            })
        } else {
            // Never a level's: its sides run along the page's, and a page turns by quarters.
            Framed::Turned(outward(points, FRAME_OUT))
        };
        let reach = match framed {
            Framed::Upright(rect) => rect,
            Framed::Turned([a, b_, c, d]) => {
                Rect::from_points(a, c).union(Rect::from_points(b_, d))
            }
        };
        let near = rect.is_finite() && reach.overlaps(area.inflate(4.0, 4.0));
        near.then_some((framed, width, hues, dashed))
    };
    marks.iter().filter_map(frame).collect()
}

/// The colors of a frame.
#[derive(Clone, Copy, Debug)]
struct Hues {
    stroke: Color,
    /// The line round the stroke.
    round: Color,
    /// What a dashed stroke lies on.
    band: Option<Color>,
}

/// The look of the frame of a level, and whether it is dashed: an error's is
/// solid, a warning's dashed over a dark band, for yellow has no contrast to white; so the two differ
/// not by color alone.
fn level_hues(level: Level) -> (Hues, bool) {
    let (stroke, round) = level_colors(level);
    let dashed = level != Level::Error;
    let band = dashed.then_some(round);
    let hues = Hues {
        stroke,
        round,
        band,
    };
    (hues, dashed)
}

/// Draws a frame of [`mark_frames`]: the line round it, then its stroke, a dashed one over its band.
fn draw_frame(
    painter: &mut Painter<'_>,
    (inner, width, hues, dashed): (Framed, f64, Hues, bool),
    (area, scale): (Rect, f64),
) {
    let round = 1.0_f64.max(1.0 / scale);
    let around = (width + round / 2.0, round, hues.round, false);
    let band = (hues.band).map(|band| (width / 2.0, width, band, false));
    let stroke = (width / 2.0, width, hues.stroke, dashed);
    for (out, width, color, dashed) in [Some(around), band, Some(stroke)].into_iter().flatten() {
        if dashed {
            let outline = match inner {
                Framed::Upright(rect) => corners(rect.inflate(out, out)),
                Framed::Turned(corners) => outward(corners, out),
            };
            for (line, stroke) in frame_dashes(outline, width, area) {
                painter.stroke(&line, &stroke, color).draw();
            }
            continue;
        }
        let stroke = Stroke::new(width).with_join(Join::Miter);
        match inner {
            Framed::Upright(rect) => {
                painter
                    .stroke(rect.inflate(out, out), &stroke, color)
                    .draw();
            }
            Framed::Turned(corners) => {
                let line = closed(outward(corners, out));
                painter.stroke(&line, &stroke, color).draw();
            }
        }
    }
}

/// The dashes of a frame, 4 logical pixels on and 3 off.
const FRAME_DASHES: [f64; 2] = [4.0, 3.0];

/// The dashed stroke of `width` along the closed outline of `corners`, from the first of them: the
/// parts of the outline within `area` and a margin, each with its stroke. The outline is cut
/// before it is dashed, the dash's phase carried along the whole of it and kept below one period,
/// as [`box_strokes`] does: a background far past the page is not cut into millions of dashes. A
/// side whose length is not finite is skipped.
fn frame_dashes(corners: [Point; 4], width: f64, area: Rect) -> Vec<(BezPath, Stroke)> {
    let visible = area.inflate(MARGIN, MARGIN);
    let period: f64 = FRAME_DASHES.iter().sum();
    // Each part with the length of the outline before it.
    let mut parts: Vec<(BezPath, f64)> = Vec::new();
    // The outline goes on from the part before: its side ended at a corner in sight.
    let mut joined = false;
    let mut whole = true;
    let mut run = 0.0_f64;
    for (start, end) in sides(corners) {
        let length = start.distance(end);
        let clipped = clip_segment(start, end, visible).filter(|_| length.is_finite());
        whole &= clipped == Some((0.0, 1.0));
        if let Some((t0, t1)) = clipped {
            if !(joined && t0 == 0.0) {
                let mut path = BezPath::new();
                path.move_to(start.lerp(end, t0));
                parts.push((path, (run + t0 * length).rem_euclid(period)));
            }
            if let Some((path, _)) = parts.last_mut() {
                path.line_to(start.lerp(end, t1));
            }
        }
        joined = clipped.is_some_and(|(_, t1)| t1 == 1.0);
        if length.is_finite() {
            run = (run + length).rem_euclid(period);
        }
    }
    if whole && let Some((path, _)) = parts.first_mut() {
        path.close_path();
    }
    let stroke = |phase| {
        Stroke::new(width)
            .with_join(Join::Miter)
            .with_caps(Cap::Butt)
            .with_dashes(phase, FRAME_DASHES)
    };
    (parts.into_iter())
        .map(|(path, phase)| (path, stroke(phase)))
        .collect()
}

/// A frame stands this far outside its thing, and is a square of this side around a small one.
const FRAME_OUT: f64 = 2.0;
const FRAME_LEAST: f64 = 8.0;
/// The least side of the bold frame of a level, about the middle of its thing.
const BOLD_LEAST: f64 = 28.0;

/// A rectangle's stroke on whole device pixels at display `scale`: the sides rounded
/// to device pixels, n = max(1, round(scale)) device pixels of stroke laid inside them. Returns
/// the stroke's centerline, n / 2 device pixels inside each rounded side, and its width n /
/// scale; the white stroke under it is three times as wide on the same centerline, and the fill
/// is the rounded rectangle. A side thinner than the stroke is one stroke thick: the centerline
/// is a line there, never an inverted rectangle, which the renderer refuses with the whole frame.
pub(crate) fn crisp_rect(rect: Rect, scale: f64) -> (Rect, f64) {
    let n = scale.round().max(1.0);
    // The centerline's two places of a side, in logical units. In device pixels the rounded
    // places and halves of `n` are exact and at least `n` apart, and one division keeps their
    // order, so the first is never past the second.
    let side = |from: f64, to: f64| {
        let low = (from * scale).round();
        let high = (to * scale).round().max(low + n);
        ((low + n / 2.0) / scale, (high - n / 2.0) / scale)
    };
    let (x0, x1) = side(rect.x0, rect.x1);
    let (y0, y1) = side(rect.y0, rect.y1);
    (Rect::new(x0, y0, x1, y1), n / scale)
}

/// A band as it is drawn.
#[derive(Debug, Default, PartialEq)]
struct BandParts {
    /// What fades the page: all of it but the band; with one line alone nothing.
    faded: Vec<Rect>,
    /// The strokes in the user's color, and the white ones beyond them.
    color: Vec<Rect>,
    white: Vec<Rect>,
}

/// A band on whole device pixels, n = max(1, round(scale)) of them to a stroke, between the places
/// `from` and `to` across the lines: the band begins exactly there, one pixel thick at the least; the
/// color's stroke lies outside it and the white one beyond that. A lone line has the color in the
/// middle and white on both sides. The lines go from edge to edge of `area`; `page` alone is faded.
fn band_parts(
    from: f64,
    to: Option<f64>,
    upright: bool,
    page: Rect,
    area: Rect,
    scale: f64,
) -> BandParts {
    let n = scale.round().max(1.0);
    // A rectangle between two places in device pixels, across the lines, and two along them.
    let rect = |a: f64, b: f64, [c, d]: [f64; 2]| {
        let (a, b) = (a / scale, b / scale);
        let rect = if upright {
            Rect::new(a, c, b, d)
        } else {
            Rect::new(c, a, d, b)
        };
        rect.intersect(area)
    };
    let sides = |of: Rect, along: bool| {
        if along == upright {
            [of.y0, of.y1]
        } else {
            [of.x0, of.x1]
        }
    };
    let whole = sides(area, true);
    let stroke = |a: f64| rect(a, a + n, whole);
    let mut parts = match to {
        None => {
            let at = (from * scale - n / 2.0).round();
            BandParts {
                faded: Vec::new(),
                color: vec![stroke(at)],
                white: vec![stroke(at - n), stroke(at + n)],
            }
        }
        Some(to) => {
            let low = (from.min(to) * scale).round();
            let high = (from.max(to) * scale).round().max(low + 1.0);
            let (along, [first, last]) = (sides(page, true), sides(page, false));
            let (first, last) = (first * scale, last * scale);
            BandParts {
                faded: vec![
                    rect(first, low.min(last), along),
                    rect(high.max(first), last, along),
                ],
                color: vec![stroke(low - n), stroke(high)],
                white: vec![stroke(low - 2.0 * n), stroke(high + n)],
            }
        }
    };
    for rects in [&mut parts.faded, &mut parts.color, &mut parts.white] {
        rects.retain(|rect| rect.width() > 0.0 && rect.height() > 0.0);
    }
    parts
}

/// A band as it is drawn: level or upright on whole device pixels, else slanted.
#[derive(Debug, PartialEq)]
enum Band {
    Whole(BandParts),
    Slant(SlantParts),
}

/// A part of a band: what is faded, the strokes in the user's color, the white ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Faded,
    Color,
    White,
}

impl Band {
    /// Fills a part, the places of the window's pixels taken back by `window`.
    fn fill(&self, painter: &mut Painter<'_>, part: Part, window: Vec2, color: Color) {
        match self {
            Band::Whole(parts) => {
                let rects = match part {
                    Part::Faded => &parts.faded,
                    Part::Color => &parts.color,
                    Part::White => &parts.white,
                };
                for rect in rects {
                    painter.fill(*rect - window, color).draw();
                }
            }
            Band::Slant(parts) => {
                let polygons = match part {
                    Part::Faded => &parts.faded,
                    Part::Color => &parts.color,
                    Part::White => &parts.white,
                };
                for polygon in polygons {
                    let mut path = BezPath::new();
                    for (n, at) in polygon.iter().enumerate() {
                        if n == 0 {
                            path.move_to(*at - window);
                        } else {
                            path.line_to(*at - window);
                        }
                    }
                    path.close_path();
                    painter.fill(path, color).draw();
                }
            }
        }
    }
}

/// A slanted band as it is drawn: convex polygons, filled
/// smoothed.
#[derive(Debug, Default, PartialEq)]
struct SlantParts {
    /// What fades the page: all of it but the band; with one line alone nothing.
    faded: Vec<Vec<Point>>,
    /// The strokes in the user's color, and the white ones beyond them.
    color: Vec<Vec<Point>>,
    white: Vec<Vec<Point>>,
}

/// A band at `angle` degrees as seen, counterclockwise from the level, through the places `from`
/// and `to`, as [`band_parts`] draws a level one but not on whole pixels: the band, one device pixel
/// thick at the least, lies between the two lines; the color's stroke of each, n = max(1,
/// round(scale)) device pixels wide, outside it, the white one beyond that. A lone line has the
/// color in the middle and white on both sides. The strokes go from edge to edge of `area`; `page`
/// alone is faded, cut by the two half planes outside the band.
fn slant_parts(
    from: Point,
    to: Option<Point>,
    angle: f64,
    page: Rect,
    area: Rect,
    scale: f64,
) -> SlantParts {
    let width = scale.round().max(1.0) / scale;
    let (sin, cos) = angle.to_radians().sin_cos();
    // The lines' normal, y down: a place across them is a point's product with it.
    let normal = Vec2::new(sin, cos);
    let across = |at: Point| at.to_vec2().dot(normal);
    // What of `of` lies between two places across the lines.
    let between = |of: Rect, low: f64, high: f64| {
        let corners = [
            Point::new(of.x0, of.y0),
            Point::new(of.x1, of.y0),
            Point::new(of.x1, of.y1),
            Point::new(of.x0, of.y1),
        ];
        let above = cut(&corners, |at| across(at) - low);
        cut(&above, |at| high - across(at))
    };
    let strip = |low: f64, high: f64| between(area, low, high);
    let mut parts = match to {
        None => {
            let at = across(from);
            let half = width / 2.0;
            SlantParts {
                faded: Vec::new(),
                color: vec![strip(at - half, at + half)],
                white: vec![
                    strip(at - half - width, at - half),
                    strip(at + half, at + half + width),
                ],
            }
        }
        Some(to) => {
            let (a, b) = (across(from), across(to));
            let low = a.min(b);
            let high = a.max(b).max(low + 1.0 / scale);
            let sheet = page.intersect(area);
            SlantParts {
                faded: vec![
                    between(sheet, f64::NEG_INFINITY, low),
                    between(sheet, high, f64::INFINITY),
                ],
                color: vec![strip(low - width, low), strip(high, high + width)],
                white: vec![
                    strip(low - 2.0 * width, low - width),
                    strip(high + width, high + 2.0 * width),
                ],
            }
        }
    };
    for polygons in [&mut parts.faded, &mut parts.color, &mut parts.white] {
        polygons.retain(|polygon| polygon_area(polygon) > 0.0);
    }
    parts
}

/// A convex polygon cut to where `by` is 0 or more; one not finite there keeps or drops it whole.
fn cut(polygon: &[Point], by: impl Fn(Point) -> f64) -> Vec<Point> {
    let mut kept = Vec::with_capacity(polygon.len() + 1);
    let nexts = polygon.iter().cycle().skip(1);
    for (&at, &next) in polygon.iter().zip(nexts) {
        let (here, there) = (by(at), by(next));
        if here >= 0.0 {
            kept.push(at);
        }
        if (here >= 0.0) != (there >= 0.0) && here.is_finite() && there.is_finite() {
            kept.push(at.lerp(next, here / (here - there)));
        }
    }
    kept
}

/// The area of a polygon, by its corners in order.
fn polygon_area(polygon: &[Point]) -> f64 {
    let nexts = polygon.iter().cycle().skip(1);
    let twice: f64 = (polygon.iter().zip(nexts))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum();
    twice.abs() / 2.0
}

/// The corners of a box of these sides by `map`.
pub(crate) fn corners_by(map: Affine, width: f64, height: f64) -> [Point; 4] {
    [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)].map(|at| map * Point::from(at))
}

/// The outline of a slanted page where it shows in `area`: however large the page is, no coordinate of
/// it is. None where a corner is not finite.
fn page_outline(slant: &[Point; 4], area: Rect) -> Option<BezPath> {
    if !slant.iter().all(|at| at.is_finite()) {
        return None;
    }
    let near = area.inflate(MARGIN, MARGIN);
    let kept = cut(slant, |at| at.x - near.x0);
    let kept = cut(&kept, |at| near.x1 - at.x);
    let kept = cut(&kept, |at| at.y - near.y0);
    Some(closed(cut(&kept, |at| near.y1 - at.y)))
}

/// Paints what of `area` lies off a page shown at an angle as what is around a page: the box about it
/// has four corners that are no page, and the pictures are white there.
///
pub(crate) fn paint_off_page(painter: &mut Painter<'_>, slant: &[Point; 4], area: Rect) {
    let Some(page) = page_outline(slant, area) else {
        return;
    };
    let mut off = area.inflate(2.0 * MARGIN, 2.0 * MARGIN).to_path(0.1);
    off.extend(page);
    painter.push_fill_clip(area);
    painter
        .fill(off, color::page::GROUND)
        .fill_rule(Fill::EvenOdd)
        .draw();
    painter.pop_clip();
}

/// The handles of the marks on the surface: each middle and its
/// color; only those that reach into `area`.
fn mark_rings(
    marks: &[Mark],
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    area: Rect,
) -> Vec<(Point, Color)> {
    let near = area.inflate(RING_WHITE, RING_WHITE);
    let ring = |mark: &Mark| {
        let (Shape::Ring { at }, Style::Color([r, g, b])) = (&mark.shape, mark.style) else {
            return None;
        };
        let at = mark_map(mark, page, device, map)? * Point::new(at[0], at[1]);
        (at.is_finite() && near.contains(at)).then_some((at, Color::from_rgb8(r, g, b)))
    };
    marks.iter().filter_map(ring).collect()
}

/// A handle's ring: the middle of its edge, the edge's width, and the outer side of its white.
const RING_MIDDLE: f64 = 4.0;
const RING_EDGE: f64 = 2.0;
const RING_WHITE: f64 = 6.0;

/// Draws a handle: a disk of white, and the ring in its color over it.
fn draw_ring(painter: &mut Painter<'_>, at: Point, color: Color) {
    painter
        .fill(Circle::new(at, RING_WHITE), color::page::LIGHT)
        .draw();
    painter
        .stroke(Circle::new(at, RING_MIDDLE), &Stroke::new(RING_EDGE), color)
        .draw();
}

/// The seam lines' places in the view's points, upright then level, as `map` shows them, upright
/// then level on the surface: a place turned a quarter is a line of the other kind.
pub(crate) fn places_on(map: Affine, [uprights, levels]: &[Vec<f64>; 2]) -> [Vec<f64>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    let mut put = |a: Point, b: Point| {
        if (a.x - b.x).abs() <= (a.y - b.y).abs() {
            out[0].push(a.x);
        } else {
            out[1].push(a.y);
        }
    };
    for x in uprights {
        put(map * Point::new(*x, 0.0), map * Point::new(*x, 1.0));
    }
    for y in levels {
        put(map * Point::new(0.0, *y), map * Point::new(1.0, *y));
    }
    out
}

/// The seam lines: at `places` on the surface, upright
/// then level, each across all of `stage`, one logical pixel thick at every zoom, on whole device
/// pixels; `window` is the surface's place in the window.
pub(crate) fn seam_lines(
    stage: Rect,
    places: &[Vec<f64>; 2],
    (window, display): (Vec2, f64),
) -> Vec<Rect> {
    lines_of(stage, places, (window, display), 1.0)
}

/// [`seam_lines`] `wide` logical pixels thick.
fn lines_of(
    stage: Rect,
    [uprights, levels]: &[Vec<f64>; 2],
    (window, display): (Vec2, f64),
    wide: f64,
) -> Vec<Rect> {
    let device = device_pixel(display);
    let n = (wide / device).round().max(1.0);
    // The line's two sides about `at`, whole device pixels of the window.
    let about = |at: f64, window: f64| {
        let first = ((at + window) / device - n / 2.0).round();
        [first, first + n].map(|side| side * device - window)
    };
    let upright = |x: f64| {
        let [x0, x1] = about(x, window.x);
        Rect::new(x0, stage.y0, x1, stage.y1)
    };
    let level = |y: f64| {
        let [y0, y1] = about(y, window.y);
        Rect::new(stage.x0, y0, stage.x1, y1)
    };
    let lines = uprights.iter().map(|x| upright(*x));
    lines.chain(levels.iter().map(|y| level(*y))).collect()
}

/// The seam lines along a staggered cut: its outline edges,
/// not its holes, through `map`, one logical pixel thick at every zoom; a level or an upright one
/// on whole device pixels as [`seam_lines`]' are, a slanted one as a stroke of that width.
pub(crate) fn cut_lines(
    cut: &ifpdf_view_drawing::Cut,
    map: Affine,
    (window, display): (Vec2, f64),
) -> (Vec<Rect>, Vec<Line>) {
    let device = device_pixel(display);
    let n = (1.0 / device).round().max(1.0);
    let about = |at: f64, window: f64| {
        let first = ((at + window) / device - n / 2.0).round();
        [first, first + n].map(|side| side * device - window)
    };
    // Half the width past each end, so two edges meet at a corner with no notch.
    let half = n * device / 2.0;
    let (mut rects, mut lines) = (Vec::new(), Vec::new());
    for edge in cut.edges().iter().filter(|edge| edge.outline) {
        let [a, b] = [edge.a, edge.b].map(|[x, y]| map * Point::new(x, y));
        if (a.y - b.y).abs() < 1e-9 {
            let [y0, y1] = about(a.y, window.y);
            rects.push(Rect::new(a.x.min(b.x) - half, y0, a.x.max(b.x) + half, y1));
        } else if (a.x - b.x).abs() < 1e-9 {
            let [x0, x1] = about(a.x, window.x);
            rects.push(Rect::new(x0, a.y.min(b.y) - half, x1, a.y.max(b.y) + half));
        } else {
            lines.push(Line::new(a, b));
        }
    }
    (rects, lines)
}

/// Paints [`cut_lines`] in `color`, a slanted edge stroked as wide as a level one is.
pub(crate) fn paint_cut_lines(
    painter: &mut Painter<'_>,
    cut: &ifpdf_view_drawing::Cut,
    map: Affine,
    (window, display): (Vec2, f64),
    color: Color,
) {
    let (rects, lines) = cut_lines(cut, map, (window, display));
    for rect in rects {
        painter.fill(rect, color).draw();
    }
    let width = (1.0 / device_pixel(display)).round().max(1.0) * device_pixel(display);
    for line in lines {
        painter.stroke(line, &Stroke::new(width), color).draw();
    }
}

/// The segments of a tool's marks on the surface: a `Space::Page` mark of the page
/// shown by its `device` then `map` (the map the boxes are stroked by), a `Space::Surface` one as
/// it is; clipped as the boxes are. A `Polygon` is a closed outline; a `Label` and a `Number`
/// are not strokes; a `Lines` is [`mark_paths`]', a `Rectangle` or a `Polygon` in a color of
/// its own [`mark_squares`]'.
pub fn mark_strokes(
    marks: &[Mark],
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    area: Rect,
) -> Vec<Line> {
    let colored =
        |mark: &&Mark| selection(mark).is_some() || square(mark).is_some() || sign(mark).is_some();
    let marks = marks.iter().filter(|mark| !colored(mark));
    marks
        .flat_map(|mark| outline(mark, page, device, map, area))
        .collect()
}

/// The paths of the marks of many segments ([`Shape::Lines`]) in the palette's styles, as
/// [`mark_strokes`] gives the rest of these.
fn mark_paths(
    marks: &[Mark],
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    area: Rect,
) -> Vec<BezPath> {
    let marks = marks.iter().filter(|mark| square(mark).is_none());
    marks
        .filter_map(|mark| lines_path(mark, page, device, map, area))
        .collect()
}

/// A `Polygon` in `Style::Color`: the Size Gauge's sign that says a line stands on an edge;
/// a `Rectangle` in it, and a `Line` or a `Lines` in `Style::Color` or
/// `Style::Dashed`: an extension's own. Its color, and whether it is dashed.
fn square(mark: &Mark) -> Option<(Color, bool)> {
    match (&mark.shape, mark.style) {
        (
            Shape::Rectangle { .. } | Shape::Polygon(_) | Shape::Line(..) | Shape::Lines(_),
            Style::Color([r, g, b]),
        ) => Some((Color::from_rgb8(r, g, b), false)),
        (Shape::Line(..) | Shape::Lines(_), Style::Dashed([r, g, b])) => {
            Some((Color::from_rgb8(r, g, b), true))
        }
        _ => None,
    }
}

/// A mark of a sign at the page: its own color, and that of its edge and of
/// the mark on it, which differ in lightness from it: the page and the ground have any color.
fn sign(mark: &Mark) -> Option<(Color, Color)> {
    let Style::Sign(level) = mark.style else {
        return None;
    };
    Some(level_colors(level))
}

/// The color of a level at the page and the one round it.
fn level_colors(level: Level) -> (Color, Color) {
    match level {
        Level::Error => (color::page::ERROR, color::page::ERROR_EDGE),
        Level::Warning | Level::Note => (color::page::WARNING, color::page::WARNING_EDGE),
    }
}

/// Draws the signs at the page: a filled outline with an edge of 1 inside it, so that a sign keeps
/// to its box, and the lines on it, 2 wide.
fn draw_signs(painter: &mut Painter<'_>, marks: &[Mark]) {
    for (mark, (color, edge)) in marks.iter().filter_map(|mark| Some((mark, sign(mark)?))) {
        match &mark.shape {
            Shape::Polygon(points) => {
                let line = closed(points.iter().map(|[x, y]| Point::new(*x, *y)));
                painter.fill(&line, color).draw();
                painter.push_fill_clip(&line);
                painter.stroke(&line, &Stroke::new(2.0), edge).draw();
                painter.pop_clip();
            }
            Shape::Line(from, to) => {
                let line = Line::new(Point::from((from[0], from[1])), (to[0], to[1]));
                let stroke = Stroke::new(2.0).with_caps(Cap::Butt);
                painter.stroke(line, &stroke, edge).draw();
            }
            _ => {}
        }
    }
}

/// What is stroked of a mark: its segments one by one, or all those of a [`Shape::Lines`] as one
/// path, so that no segment's white lies over another's color.
enum Strokes {
    Each(Vec<Line>),
    One(BezPath),
}

impl Strokes {
    fn draw(&self, painter: &mut Painter<'_>, stroke: &Stroke, color: Color) {
        match self {
            Strokes::Each(lines) => {
                for line in lines {
                    painter.stroke(*line, stroke, color).draw();
                }
            }
            Strokes::One(path) => painter.stroke(path, stroke, color).draw(),
        }
    }
}

/// What is stroked of each `Rectangle`, `Polygon`, `Line` or `Lines` in a color of its own, with that color
/// and whether it is dashed (4 logical pixels on, 3 off), as [`mark_strokes`] and [`mark_paths`]
/// give the rest.
fn mark_squares(
    marks: &[Mark],
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    area: Rect,
) -> Vec<(Strokes, Color, bool)> {
    let colored = marks.iter().filter_map(|mark| Some((mark, square(mark)?)));
    colored
        .map(|(mark, (color, dashed))| {
            let strokes = match lines_path(mark, page, device, map, area) {
                Some(path) => Strokes::One(path),
                None => Strokes::Each(outline(mark, page, device, map, area)),
            };
            (strokes, color, dashed)
        })
        .collect()
}

/// The one path of a [`Shape::Lines`] on the surface: each segment cut as a `Line`'s and begun by
/// a move, so its dash begins anew. `None` for another shape, and where nothing of it shows.
fn lines_path(
    mark: &Mark,
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    area: Rect,
) -> Option<BezPath> {
    let Shape::Lines(lines) = &mark.shape else {
        return None;
    };
    let to = mark_map(mark, page, device, map)?;
    let visible = area.inflate(MARGIN, MARGIN);
    let mut path = BezPath::new();
    for &[[ax, ay], [bx, by]] in lines.segments() {
        if let Some(line) = cut_line(to * Point::new(ax, ay), to * Point::new(bx, by), visible) {
            path.move_to(line.p0);
            path.line_to(line.p1);
        }
    }
    (!path.is_empty()).then_some(path)
}

/// The part of a segment inside `visible`, when there is one and every number of it is finite.
fn cut_line(start: Point, end: Point, visible: Rect) -> Option<Line> {
    if !start.is_finite() || !end.is_finite() {
        return None;
    }
    let (t0, t1) = clip_segment(start, end, visible)?;
    let line = Line::new(start.lerp(end, t0), start.lerp(end, t1));
    (line.p0.is_finite() && line.p1.is_finite()).then_some(line)
}

/// The segments of one mark, as [`mark_strokes`] gives them.
fn outline(
    mark: &Mark,
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    area: Rect,
) -> Vec<Line> {
    let visible = area.inflate(MARGIN, MARGIN);
    let Some(to) = mark_map(mark, page, device, map) else {
        return Vec::new();
    };
    let points: Vec<[f64; 2]> = match &mark.shape {
        Shape::Line(a, b) => vec![*a, *b],
        Shape::Rectangle {
            left,
            bottom,
            right,
            top,
        } => vec![
            [*left, *bottom],
            [*right, *bottom],
            [*right, *top],
            [*left, *top],
            [*left, *bottom],
        ],
        Shape::Polygon(points) if points.len() >= 2 => {
            points.iter().chain(points.first()).copied().collect()
        }
        _ => return Vec::new(),
    };
    let points: Vec<Point> = points.iter().map(|&[x, y]| to * Point::new(x, y)).collect();
    (points.iter().zip(points.iter().skip(1)))
        .filter_map(|(start, end)| cut_line(*start, *end, visible))
        .collect()
}

/// The place of a box beside an anchor: on the preferred `side` per axis
/// (+1 after the anchor, −1 before it), flipped to the other side where it would cross the area's
/// edge, kept inside the area.
pub fn beside_place(anchor: [f64; 2], side: [f64; 2], size: Size, area: Size) -> Point {
    let along = |at: f64, side: f64, extent: f64, room: f64| {
        let after = at + BESIDE_GAP;
        let before = at - BESIDE_GAP - extent;
        let place = if side >= 0.0 {
            if after + extent <= room {
                after
            } else {
                before
            }
        } else if before >= 0.0 {
            before
        } else {
            after
        };
        place.min(room - extent).max(0.0)
    };
    Point::new(
        along(anchor[0], side[0], size.width, area.width),
        along(anchor[1], side[1], size.height, area.height),
    )
}

/// The place of a tool's box of `size` by its `target` in the free `area`, the part of
/// the surface with nothing laid over it, the target cut to it: below right of the
/// target, below left, above right, above left, else [`CORNER`] from the area's top right, top left,
/// bottom right or bottom left corner; the first that lies in the area and covers none of `clear`,
/// else the one in the area that covers least. A box with no such place, as one larger than the
/// area, stands at the area's top left.
pub(crate) fn popup_place(target: Rect, clear: &[Rect], size: Size, area: Rect) -> Point {
    let cut = |v: f64, least: f64, most: f64| v.max(least).min(most);
    let target = Rect::new(
        cut(target.x0, area.x0, area.x1),
        cut(target.y0, area.y0, area.y1),
        cut(target.x1, area.x0, area.x1),
        cut(target.y1, area.y0, area.y1),
    );
    let (left, above) = (target.x0 - size.width, target.y0 - size.height);
    let (near, top) = (area.x0 + CORNER, area.y0 + CORNER);
    let (right, bottom) = (
        area.x1 - size.width - CORNER,
        area.y1 - size.height - CORNER,
    );
    let places = [
        (target.x1, target.y1),
        (left, target.y1),
        (target.x1, above),
        (left, above),
        (right, top),
        (near, top),
        (right, bottom),
        (near, bottom),
    ];
    let mut best: Option<(f64, Point)> = None;
    for (x, y) in places {
        let place = Rect::from_origin_size((x, y), size);
        if !(x >= area.x0 && y >= area.y0 && place.x1 <= area.x1 && place.y1 <= area.y1) {
            continue;
        }
        let covers = clear.iter().filter(|clear| meets(place, **clear));
        let covers: f64 = covers.map(|clear| place.intersect(*clear).area()).sum();
        if best.is_none_or(|(least, _)| covers < least) {
            best = Some((covers, place.origin()));
        }
    }
    best.map_or(area.origin(), |(_, place)| place)
}

/// The place of the deeper zoom's round box in an area: its side and its center. Below
/// right of the tool's point `aim`, below left, above right, above left, else [`CORNER`] from the
/// area's top right, top left, bottom right or bottom left corner; of those that lie in the area
/// and are clear of the point and of the `pointer`, the first that covers least of `clear`, the
/// tool's label and pop-up. It keeps its side `kept` while that one is of them, a corner only where
/// no side of the point is. `None`: no place is clear, so there is no box.
pub(crate) fn deeper_place(
    aim: Point,
    pointer: Option<Point>,
    clear: &[Rect],
    kept: Option<usize>,
    area: Size,
) -> Option<(usize, Point)> {
    const SIDES: usize = 4;
    let near = CORNER + LENS;
    let (right, bottom) = (area.width - near, area.height - near);
    let places = [
        (aim.x + LENS_OFF, aim.y + LENS_OFF),
        (aim.x - LENS_OFF, aim.y + LENS_OFF),
        (aim.x + LENS_OFF, aim.y - LENS_OFF),
        (aim.x - LENS_OFF, aim.y - LENS_OFF),
        (right, near),
        (near, near),
        (right, bottom),
        (near, bottom),
    ];
    let within = Rect::from_origin_size(Point::ZERO, area).inset(-LENS);
    let free = |center: Point| {
        let off = |target: Point| center.distance(target) >= LENS + LENS_CLEAR;
        (within.x0..=within.x1).contains(&center.x)
            && (within.y0..=within.y1).contains(&center.y)
            && off(aim)
            && pointer.is_none_or(off)
    };
    let mut found: Vec<(usize, Point, f64)> = (places.into_iter().map(Point::from).enumerate())
        .filter(|(_, center)| free(*center))
        .map(|(side, center)| {
            let covers = clear.iter().map(|rect| lens_over(center, *rect)).sum();
            (side, center, covers)
        })
        .collect();
    let least = (found.iter()).fold(f64::INFINITY, |least, (_, _, covers)| least.min(*covers));
    found.retain(|(_, _, covers)| *covers <= least);
    let first = *found.first()?;
    let stays = |(side, ..): &&(usize, Point, f64)| {
        Some(*side) == kept && (*side < SIDES || first.0 >= SIDES)
    };
    let (side, center, _) = found.iter().find(stays).copied().unwrap_or(first);
    Some((side, center))
}

/// How much of `rect` the deeper zoom's box around `center` covers, by columns; nothing only where
/// the two do not meet.
fn lens_over(center: Point, rect: Rect) -> f64 {
    const COLUMNS: u32 = 32;
    let nearest = Point::new(
        center.x.max(rect.x0).min(rect.x1),
        center.y.max(rect.y0).min(rect.y1),
    );
    if center.distance(nearest) >= LENS {
        return 0.0;
    }
    let (from, to) = (rect.x0.max(center.x - LENS), rect.x1.min(center.x + LENS));
    let step = (to - from) / f64::from(COLUMNS);
    let column = |index: u32| {
        let x = from + step * (f64::from(index) + 0.5) - center.x;
        let half = (LENS * LENS - x * x).max(0.0).sqrt();
        (rect.y1.min(center.y + half) - rect.y0.max(center.y - half)).max(0.0) * step
    };
    (0..COLUMNS).map(column).sum::<f64>().max(f64::MIN_POSITIVE)
}

/// The numbers of a tool's marks: each disk's center by its mark's map; one whose
/// disk lies outside `area` is dropped.
fn mark_numbers(
    marks: &[Mark],
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    area: Rect,
) -> Vec<(Point, u16, Color)> {
    let number = |mark: &Mark| match mark.shape {
        Shape::Number { at, n } => {
            let at = mark_map(mark, page, device, map)? * Point::new(at[0], at[1]);
            let near = area.inflate(DISK + wider(n) + RING, DISK + RING);
            let color = match mark.style {
                Style::Color([r, g, b]) => Color::from_rgb8(r, g, b),
                _ => MEASURE,
            };
            (at.is_finite() && near.contains(at)).then_some((at, n, color))
        }
        _ => None,
    };
    marks.iter().filter_map(number).collect()
}



fn wider(n: u16) -> f64 {
    let past = n.checked_ilog10().unwrap_or(0).saturating_sub(1);
    DIGIT / 2.0 * f64::from(past)
}


fn draw_number(painter: &mut Painter<'_>, at: Point, n: u16, color: Color) {
    let ring = Stroke::new(RING);
    let past = wider(n);
    if past > 0.0 {
        let capsule = Rect::from_center_size(at, (2.0 * (DISK + past), 2.0 * DISK));
        let capsule = capsule.to_rounded_rect(DISK);
        painter.fill(capsule, color).draw();
        painter.stroke(capsule, &ring, color::page::LIGHT).draw();
    } else {
        let disk = Circle::new(at, DISK);
        painter.fill(disk, color).draw();
        painter.stroke(disk, &ring, color::page::LIGHT).draw();
    }
    let digits = n.to_string();
    let width = DIGIT * digits.len() as f64 - 1.0;
    let corner = Affine::translate(at.to_vec2()) * Affine::translate((-width / 2.0, -4.0));
    for (index, digit) in digits.bytes().enumerate() {
        let icon = DIGITS.get(usize::from(digit.saturating_sub(b'0')));
        if let Some(path) = icon.and_then(|icon| path_of(*icon)) {
            let place = corner * Affine::translate((DIGIT * index as f64, 0.0));
            painter
                .stroke(place * path, &ring, color::page::LIGHT)
                .draw();
        }
    }
}

/// The letters of the points two files are aligned by, as [`mark_numbers`] gives the numbers: each
/// disk's center, the letter's strokes and whether its point is whole. `said`: the letters in the
/// language of the window, in the marks' order.
fn mark_letters(
    marks: &[Mark],
    said: &[String],
    page: usize,
    device: Option<[f64; 6]>,
    map: Option<Affine>,
    area: Rect,
) -> Vec<(Point, Icon, bool)> {
    let letters = marks.iter().filter_map(|mark| match mark.shape {
        Shape::Letter { at, whole, .. } => Some((mark, at, whole)),
        _ => None,
    });
    let near = area.inflate(DISK + RING, DISK + RING);
    (letters.zip(said))
        .filter_map(|((mark, at, whole), said)| {
            let at = mark_map(mark, page, device, map)? * Point::new(at[0], at[1]);
            let letter = letter_of(said)?;
            (at.is_finite() && near.contains(at)).then_some((at, letter, whole))
        })
        .collect()
}

/// The strokes of a point's letter, in a digit's box.
fn letter_of(said: &str) -> Option<Icon> {
    match said {
        "A" | "А" => Some(Icon("M0.1 8L2.5 0L4.9 8M0.9 5.4H4.1")),
        "B" => Some(Icon(
            "M2.5 3.8C3.6 3.8 4.2 2.9 4.2 1.9C4.2 0.8 3.6 0 2.5 0H0.6V8H2.7C4 8 4.6 7 4.6 5.9C4.6 4.7 4 3.8 2.7 3.8H0.6",
        )),
        "Б" => Some(Icon(
            "M4.3 0H0.6V8H2.7C4 8 4.6 7 4.6 5.7C4.6 4.4 4 3.5 2.7 3.5H0.6",
        )),
        _ => None,
    }
}

/// Draws a point's letter: white on a filled disk, or on a white one in the disk's color while the
/// point is set in one file alone.
fn draw_letter(painter: &mut Painter<'_>, at: Point, letter: Icon, whole: bool) {
    let ring = Stroke::new(RING);
    let (under, over) = match whole {
        true => (MEASURE, color::page::LIGHT),
        false => (color::page::LIGHT, MEASURE),
    };
    let disk = Circle::new(at, DISK);
    painter.fill(disk, under).draw();
    painter.stroke(disk, &ring, over).draw();
    if let Some(path) = path_of(letter) {
        let corner = Affine::translate((at.x - 2.5, at.y - 4.0));
        painter.stroke(corner * path, &ring, over).draw();
    }
}

/// Strokes [`box_strokes`] and gives their lines.
fn stroke_boxes(
    painter: &mut Painter<'_>,
    boxes: &PageBoxes,
    map: Affine,
    area: Rect,
) -> Vec<Line> {
    (box_strokes(boxes, map, area).into_iter())
        .map(|(line, stroke, color)| {
            painter.stroke(line, &stroke, color).draw();
            line
        })
        .collect()
}

/// A piece of a picture as the surface draws it: the picture's part of one cell of
/// its raster's tile grid, a toolkit image of that part with an apron of [`APRON`] pixels of its
/// neighbors within the picture, so that a scaled piece is sampled as the whole picture is.
#[derive(Clone)]
pub struct Piece {
    /// The part of the cell the piece fills, raster pixels.
    pub own: Region,
    /// The raster pixel at the image's top left, the apron included.
    pub at: (u32, u32),
    pub image: ImageBrush,
    /// The surface's paint it was last drawn in, 0 for none.
    last: u64,
}

impl Piece {
    /// All the piece's image holds of a picture of `region`, its apron too, raster pixels.
    fn whole(&self, region: Region) -> Rect {
        let end = |own: u32, side: u32, most: u32| f64::from((own + side + APRON).min(most));
        Rect::new(
            f64::from(self.at.0),
            f64::from(self.at.1),
            end(self.own.x, self.own.width, region.x + region.width),
            end(self.own.y, self.own.height, region.y + region.height),
        )
    }
}

/// Raster pixels of its neighbors a piece's image holds on each inner side.
const APRON: u32 = 1;

/// The sides of every piece's image: a cell with its border on both sides.
const SLOT: u32 = TILE_SIDE + 2 * APRON;

/// The picture's pieces: one copy of its pixels in all.
pub fn pieces(picture: &ViewImage) -> Vec<Piece> {
    pieces_of(picture.region, picture.raster, &picture.rgba)
}

/// The pieces of `region` of a raster of these sides, whose pixels are `rgba`, 4 bytes each.
pub fn pieces_of(region: Region, raster: (u32, u32), rgba: &[u8]) -> Vec<Piece> {
    let Ok(cells) = tile_cells(region, raster) else {
        return Vec::new();
    };
    let (right, bottom) = (region.x + region.width, region.y + region.height);
    cells
        .into_iter()
        .filter_map(|(column, row)| {
            let cell = tile_region(column, row, raster);
            let x0 = cell.x.max(region.x);
            let y0 = cell.y.max(region.y);
            let x1 = (cell.x + cell.width).min(right);
            let y1 = (cell.y + cell.height).min(bottom);
            if x0 >= x1 || y0 >= y1 {
                return None;
            }
            let (ax0, ay0) = (
                x0.saturating_sub(APRON).max(region.x),
                y0.saturating_sub(APRON).max(region.y),
            );
            let (ax1, ay1) = ((x1 + APRON).min(right), (y1 + APRON).min(bottom));
            let (width, height) = (ax1 - ax0, ay1 - ay0);
            // Every image goes out at one size, its last column and row repeated to the right
            // and below as the renderer's edge would repeat them: the atlas then holds places of
            // one size, which a freed one always fits.
            let slot = SLOT as usize * 4;
            let mut data = Vec::with_capacity(slot * SLOT as usize);
            let stride = region.width as usize * 4;
            for y in ay0..ay1 {
                let start = (y - region.y) as usize * stride + (ax0 - region.x) as usize * 4;
                let row = rgba.get(start..start + width as usize * 4)?;
                data.extend_from_slice(row);
                let last: [u8; 4] = row.get(row.len().checked_sub(4)?..)?.try_into().ok()?;
                for _ in width..SLOT {
                    data.extend_from_slice(&last);
                }
            }
            let last = data.get(data.len().checked_sub(slot)?..)?.to_vec();
            for _ in height..SLOT {
                data.extend_from_slice(&last);
            }
            Some(Piece {
                own: Region {
                    x: x0,
                    y: y0,
                    width: x1 - x0,
                    height: y1 - y0,
                },
                at: (ax0, ay0),
                image: ImageBrush::new(ImageData {
                    data: data.into(),
                    format: ImageFormat::Rgba8,
                    alpha_type: ImageAlphaType::Alpha,
                    width: SLOT,
                    height: SLOT,
                }),
                last: 0,
            })
        })
        .collect()
}

/// `new` with their pieces: those of `old` where the picture is the same one, else cut now and
/// counted in `cut`.
fn cut_pictures(old: &[Cut], new: &[Arc<ViewImage>], cut: &mut usize) -> Vec<Cut> {
    let made = |new: &Arc<ViewImage>| {
        let kept = old.iter().find(|(picture, _)| Arc::ptr_eq(picture, new));
        kept.cloned().unwrap_or_else(|| {
            let made = pieces(new);
            *cut += made.len();
            (new.clone(), made)
        })
    };
    new.iter().map(made).collect()
}

/// How a stack of pictures is drawn: the view's over the area, the deeper zoom's in its box.
struct Stack<'a> {
    painted: &'a Painted,
    placement: Placement,
    /// The placement of the page that one picture is still of, by its place ([`Painted::apart`]).
    apart: Option<(usize, Placement)>,
    /// The ppi whose pictures lie by their raster, and the page's sheet at it, which one at
    /// another ppi lies by.
    ppi: u32,
    sheet: Option<PageSheet>,
    /// A picture of that ppi is shown pixel for pixel.
    exact: bool,
    /// What it is clipped to, and where a piece has to meet it to be drawn.
    area: Rect,
    shows: Rect,
    /// The surface's top left in the window, device pixels per logical one, the surface's paint.
    place: Point,
    display: f64,
    paint: u64,
    #[cfg(test)]
    whole: bool,
    #[cfg(test)]
    every: bool,
}

impl Stack<'_> {
    /// A picture's sides, its map from its raster to the surface and its clip: at another ppi
    /// than the stack's (the ground, an old ppi's image) by the stack's sheet, clipped to the
    /// paper; else by its raster, clipped to the area.
    ///
    /// The engine stands the page on the bottom row of a raster whose height is rounded: so the
    /// rows of a picture at another ppi go down to the sheet's bottom row, before the view is
    /// turned. The page of a format's file stands on the top row, and they stay.
    ///
    /// A picture of the page before it got another size lies by its own sides where that page stood.
    ///
    /// One of another angle than the page's lies turned by what is between the two, clipped to the
    /// paper.
    fn map(&self, index: usize, picture: &ViewImage) -> (Affine, Rect) {
        if let Some(turned) = self.turned(picture) {
            return turned;
        }
        let own = [f64::from(picture.sheet.0), f64::from(picture.sheet.1)];
        let apart = self.apart.as_ref().filter(|(of, _)| *of == index);
        let by_sheet = picture.ppi != self.ppi && apart.is_none();
        let sheet = by_sheet.then(|| self.painted.sides(self.sheet, self.ppi));
        let (sides, down, clip) = match sheet.flatten() {
            Some(sheet) => {
                let sides = sheet.map(|side| side * f64::from(picture.ppi) / 72.0);
                let bottom = self.sheet.is_some_and(|sheet| sheet.bottom);
                let down = if bottom { sides[1] - own[1] } else { 0.0 };
                let paper =
                    (self.placement.page(sheet)).transform_rect_bbox(self.painted.stage(sheet));
                (sides, down, paper.intersect(self.area))
            }
            None => (own, 0.0, self.area),
        };
        let origin = Region {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
        let placement = apart.map_or(&self.placement, |(_, placement)| placement);
        let map = placement.picture(picture, sides, origin);
        (map * Affine::translate((0.0, down)), clip)
    }

    /// The map and the clip of a picture drawn at another angle than the page is shown at: back to the
    /// upright page by its own, then by the page's. None for one of the page's own angle.
    fn turned(&self, picture: &ViewImage) -> Option<(Affine, Rect)> {
        let (painted, tilt) = (self.painted, self.painted.tilt());
        if picture.tilt == tilt || picture.ppi == 0 {
            return None;
        }
        let own = painted.askew.map(|askew| askew.sides).or(painted.page)?;
        let sheet = painted.sides(self.sheet, self.ppi)?;
        let per = 72.0 / f64::from(picture.ppi);
        let bottom = self.sheet.is_some_and(|sheet| sheet.bottom);
        let was = match bottom {
            true => f64::from(picture.sheet.1) * per - picture.tilt.size(own)[1],
            false => 0.0,
        };
        let [x, y] = picture.corner.map(|side| side as f64);
        let page = self.placement.page(sheet);
        let map = page
            * Affine::translate((0.0, painted.down_on(self.sheet, self.ppi)))
            * Affine::new(tilt.affine(own))
            * Affine::new(picture.tilt.affine(own)).inverse()
            * Affine::translate((0.0, -was))
            * Affine::scale(per)
            * Affine::translate((x, y));
        let paper = page.transform_rect_bbox(painted.stage(sheet));
        Some((map, paper.intersect(self.area)))
    }

    /// Draws the pictures, bottom first. Only what shows is drawn: a piece meeting
    /// `shows` and not wholly under the pictures above, each opaque over its region, their area
    /// shrunk by 1 device pixel, so a fractional placement opens no seam. A picture of another angle
    /// covers nothing, and its pieces, slanted, overlap by their aprons in place of meeting on whole
    /// pixels.
    fn draw(
        &self,
        painter: &mut Painter<'_>,
        pictures: &mut [&mut Cut],
        #[cfg(test)] drawn: &mut Vec<Vec<(Region, Rect)>>,
    ) -> Paint {
        let mut counted = Paint::default();
        let device = device_pixel(self.display);
        let maps: Vec<_> = (pictures.iter().enumerate())
            .map(|(index, picture)| self.map(index, &picture.0))
            .collect();
        let covers: Vec<Option<Rect>> = (pictures.iter().zip(&maps))
            .map(|(picture, (map, clip))| {
                let region = picture.0.region;
                (picture.0.ppi > 0 && picture.0.tilt == self.painted.tilt()).then(|| {
                    map.transform_rect_bbox(Rect::new(
                        f64::from(region.x),
                        f64::from(region.y),
                        f64::from(region.x + region.width),
                        f64::from(region.y + region.height),
                    ))
                    .intersect(*clip)
                })
            })
            .collect();
        #[cfg(test)]
        {
            *drawn = vec![Vec::new(); pictures.len()];
        }
        for (index, (cut, (map, clip))) in pictures.iter_mut().zip(maps).enumerate() {
            let (picture, pieces) = &mut **cut;
            if picture.ppi == 0 {
                continue;
            }
            counted.pictures += 1;
            let above: Vec<Rect> = covers.iter().skip(index + 1).flatten().copied().collect();
            // The brush of a piece goes by the map of its rectangle, from the piece's corner.
            let from = |x: u32, y: u32| map * Affine::translate((f64::from(x), f64::from(y)));
            // A picture of lines at the stack's own ppi is not over the window's pixels but where the
            // view says so (`View::finer`): each shows the nearest of it, where a mix would leave a
            // line between two at half its strength. A finer one is shrunk smoothly, its lines being
            // thicker by as much; one of another ppi is stretched far and stays smooth.
            let slanted = picture.ppi > 0 && picture.tilt != self.painted.tilt();
            let nearest = self.exact && picture.ppi == self.ppi && !slanted;
            painter.push_fill_clip(clip);
            #[cfg(test)]
            if self.whole {
                let at = from(picture.region.x, picture.region.y);
                painter.draw_image(&whole_image(picture), at);
                painter.pop_clip();
                continue;
            }
            for piece in pieces {
                let whole = piece.whole(picture.region);
                let rect = match slanted {
                    true => map.transform_rect_bbox(whole),
                    false => piece_rect(map, piece.own, picture.raster, self.place, self.display),
                };
                let hidden =
                    !meets(rect, self.shows) || covered(rect.inflate(device, device), &above);
                #[cfg(test)]
                let hidden = hidden && !self.every;
                if hidden {
                    counted.culled += 1;
                    continue;
                }
                counted.pieces += 1;
                // Fresh: drawn neither in the surface's previous paint nor before in
                // this one, as a piece of the view's is in the deeper zoom too.
                if piece.last + 1 < self.paint {
                    counted.fresh += 1;
                    counted.fresh_bytes += PIECE_BYTES;
                }
                piece.last = self.paint;
                #[cfg(test)]
                if let Some(drawn) = drawn.get_mut(index) {
                    drawn.push((piece.own, rect));
                }
                let image = match nearest {
                    true => piece.image.as_ref().with_quality(ImageQuality::Low),
                    false => piece.image.as_ref(),
                };
                if slanted {
                    let at = Affine::translate(whole.origin().to_vec2());
                    painter
                        .fill(whole, image)
                        .transform(map)
                        .brush_transform(Some(at))
                        .draw();
                    continue;
                }
                painter
                    .fill(rect, image)
                    .brush_transform(Some(from(piece.at.0, piece.at.1)))
                    .draw();
            }
            painter.pop_clip();
        }
        counted
    }
}

/// The picture as one toolkit image, as the surface drew it before its pieces.
#[cfg(test)]
fn whole_image(picture: &ViewImage) -> ImageBrush {
    ImageBrush::new(ImageData {
        data: picture.rgba.clone().into(),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width: picture.region.width,
        height: picture.region.height,
    })
}

/// A device pixel's side at a `display` scale, logical pixels.
fn device_pixel(display: f64) -> f64 {
    if display.is_finite() && display > 0.0 {
        1.0 / display
    } else {
        1.0
    }
}

/// Whether two rectangles share some area.
fn meets(a: Rect, b: Rect) -> bool {
    a.x0.max(b.x0) < a.x1.min(b.x1) && a.y0.max(b.y0) < a.y1.min(b.y1)
}

/// Whether `rect` lies wholly within the union of `above`: what of it no rectangle of `above`
/// covers, cut out in turn, is nothing.
fn covered(rect: Rect, above: &[Rect]) -> bool {
    let mut left = vec![rect];
    for cover in above {
        let mut next = Vec::with_capacity(left.len());
        for part in left {
            if !meets(part, *cover) {
                next.push(part);
                continue;
            }
            let (x0, y0) = (part.x0.max(cover.x0), part.y0.max(cover.y0));
            let (x1, y1) = (part.x1.min(cover.x1), part.y1.min(cover.y1));
            if part.y0 < y0 {
                next.push(Rect::new(part.x0, part.y0, part.x1, y0));
            }
            if y1 < part.y1 {
                next.push(Rect::new(part.x0, y1, part.x1, part.y1));
            }
            if part.x0 < x0 {
                next.push(Rect::new(part.x0, y0, x0, y1));
            }
            if x1 < part.x1 {
                next.push(Rect::new(x1, y0, part.x1, y1));
            }
        }
        left = next;
        if left.is_empty() {
            return true;
        }
    }
    left.is_empty()
}

/// The surface rectangle a piece fills under `map` (the picture's raster to the surface): its
/// sides on the raster's own edges stay where the map puts them, as one image's would; its inner
/// sides go to whole device pixels (`place` the surface's top left in the window, `display`
/// device pixels per logical pixel), so that neighbor pieces meet with no seam and every device
/// pixel is one piece's.
pub fn piece_rect(
    map: Affine,
    own: Region,
    raster: (u32, u32),
    place: Point,
    display: f64,
) -> Rect {
    let corners = |x0: u32, y0: u32, x1: u32, y1: u32| {
        let rect = Rect::new(f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1));
        map.transform_rect_bbox(rect)
    };
    let rect = corners(own.x, own.y, own.x + own.width, own.y + own.height);
    let whole = corners(0, 0, raster.0, raster.1);
    let display = if display.is_finite() && display > 0.0 {
        display
    } else {
        1.0
    };
    let snap = |value: f64, edge: f64, place: f64| {
        if (value - edge).abs() < 1e-9 {
            value
        } else {
            ((place + value) * display).round() / display - place
        }
    };
    Rect::new(
        snap(rect.x0, whole.x0, place.x),
        snap(rect.y0, whole.y0, place.y),
        snap(rect.x1, whole.x1, place.x),
        snap(rect.y1, whole.y1, place.y),
    )
}

pub fn mods(modifiers: masonry::core::Modifiers) -> Mods {
    let (primary, control) = if cfg!(target_os = "macos") {
        (modifiers.meta(), modifiers.ctrl())
    } else {
        (modifiers.ctrl(), modifiers.meta())
    };
    Mods {
        primary,
        shift: modifiers.shift(),
        alt: modifiers.alt(),
        control,
    }
}

fn button(button: Option<PointerButton>) -> Option<Button> {
    match button? {
        PointerButton::Primary => Some(Button::Primary),
        PointerButton::Secondary => Some(Button::Secondary),
        PointerButton::Auxiliary => Some(Button::Middle),
        _ => None,
    }
}

impl Surface {
    /// Where the page it draws stands on it.
    #[cfg(any(test, feature = "testing"))]
    pub fn origin(&self) -> [f64; 2] {
        self.painted.origin
    }

    /// The area it told last: its width, its height and the scale of the display.
    pub fn measured(&self) -> Option<(f64, f64, f64)> {
        self.measured
    }

    /// Takes how far down the frame lays a tool's bar and the strip on the file over the surface.
    ///
    pub fn set_free_top(this: &mut WidgetMut<'_, Self>, top: f64) {
        if this.widget.free_top != top {
            this.widget.free_top = top;
            this.ctx.request_layout();
            Surface::tell_free_top(this);
        }
    }

    /// Tells the session where the free part begins: the signs at the page stand below.
    fn tell_free_top(this: &mut WidgetMut<'_, Self>) {
        let top = PageAct::FreeTop(this.widget.free_top);
        this.ctx.submit_action::<PageAct>(top);
    }

    /// The part of the surface of `size` with nothing laid over it: where a tool's box stands.
    fn free(&self, size: Size) -> Rect {
        Rect::new(0.0, self.free_top.min(size.height), size.width, size.height)
    }

    /// The map of the page's points to the surface as last measured.
    fn points_map(&self) -> Option<Affine> {
        let display = self.measured.map_or(1.0, |(_, _, display)| display);
        self.painted.map(&self.painted.laid(display))
    }

    /// The map of points of the page `page`, from 1, to the surface, while it is the one shown.
    fn page_map(&self, page: usize) -> Option<Affine> {
        if page != self.painted.page_number {
            return None;
        }
        Some(self.points_map()? * Affine::new(self.painted.device?))
    }

    /// Whether the pointer's place changed what should stand of the sizes. While a button is held
    /// they neither come nor go.
    fn sizes_stale(&self) -> bool {
        let near = (self.pointer).is_some_and(|at| sizes::near(&self.box_lines, at));
        self.held.is_empty() && near != self.sizes_on
    }

    /// Paints the sizes of the frames drawn by `map` while they stand.
    fn paint_sizes(&mut self, painter: &mut Painter<'_>, map: Option<Affine>, area: Rect) {
        if self.sizes_stale() {
            self.sizes_on = !self.sizes_on;
        }
        self.sizes_at.clear();
        let (true, Some(boxes), Some(map)) = (self.sizes_on, &self.painted.boxes, map) else {
            return;
        };
        let drawn: Vec<_> = drawn_boxes(boxes, map).collect();
        let mut points = drawn.iter().flat_map(|(_, _, corners)| corners);
        let Some(first) = points.next() else {
            return;
        };
        let frame = points.fold(Rect::from_points(*first, *first), |r, p| r.union_pt(*p));
        let labels: Vec<_> = (self.size_labels.iter())
            .filter(|label| drawn.iter().any(|(index, _, _)| *index == label.index))
            .collect();
        let plates: Vec<_> = labels.iter().map(|label| label.plate()).collect();
        painter.push_fill_clip(area);
        for (label, plate) in labels.iter().zip(sizes::places(frame, &plates, area)) {
            sizes::draw(painter, label, plate);
            self.sizes_at.push((label.index, plate));
        }
        painter.pop_clip();
    }

    /// The labels of the sizes as painted last: each one's plate, name and size.
    #[cfg(any(test, feature = "testing"))]
    pub fn sizes_shown(&self) -> Vec<(Rect, &str, &str)> {
        (self.sizes_at.iter())
            .filter_map(|(at, plate)| {
                let (_, name, size) = self.painted.sizes.iter().find(|(i, _, _)| i == at)?;
                Some((*plate, name.as_str(), size.as_str()))
            })
            .collect()
    }

    /// The thing whose mark is under `at`, the one drawn last first.
    fn mark_at(&self, at: Point) -> Option<usize> {
        let mark = self.tag_marks.iter().rev().find(|mark| mark.holds(at));
        mark.map(|mark| mark.index)
    }

    /// Shows the short pop-up of the thing `hover`'s mark, or none.
    fn hover_at(&mut self, ctx: &mut EventCtx<'_>, hover: Option<usize>) {
        if self.hover != hover {
            self.hover = hover;
            ctx.request_layout();
        }
    }

    /// Lays the boxes beside what the tool found out, each as wide as its text and at most
    /// [`TAG_WIDTH`], and places them by [`places`]. Their places are kept as distances from
    /// their things' frames while the answer, the zoom, the turn, the area and the boxes' sizes
    /// stay: a scroll moves them with the page.
    fn layout_tags(&mut self, ctx: &mut LayoutCtx<'_>, size: Size) {
        let mut sizes = Vec::with_capacity(self.tag_boxes.len());
        for (_, pod) in &mut self.tag_boxes {
            let box_size = tag_size(ctx, pod);
            ctx.run_layout(pod, box_size);
            sizes.push(box_size);
        }
        let all = self.tags.as_deref().unwrap_or_default();
        let frame = |tag: &Tag| {
            let map = self.page_map(tag.page)?;
            let points = tag.corners.map(|[x, y]| map * Point::new(x, y));
            let first = Rect::from_points(points[0], points[0]);
            let around = points.iter().fold(first, |r, p| r.union_pt(*p));
            around.is_finite().then_some(around)
        };
        let frames: Vec<Option<Rect>> = all.iter().map(frame).collect();
        let around: Vec<Option<Rect>> = (self.tag_boxes.iter())
            .map(|(index, _)| frames.get(*index).copied().flatten())
            .collect();
        let laid: TagsLaid = (
            self.painted.scale,
            self.painted.orientation,
            size,
            sizes.clone(),
        );
        let carried = std::mem::take(&mut self.tag_carried);
        let left = std::mem::take(&mut self.tag_left).filter(|_| !carried);
        let anew = carried
            || left.is_some()
            || self.tag_places.as_ref().is_none_or(|(was, _)| *was != laid);
        if anew {
            // The places of a series' boxes as they stood, while the zoom, the turn and the
            // area do, and any boxes' with the pointer over one: none where they are all
            // placed anew.
            let over = carried && self.tag_over;
            let on = self.tag_on.take().filter(|_| over);
            let series = over
                || left.is_some()
                || (self.tag_boxes.iter())
                    .all(|(index, _)| all.get(*index).is_some_and(|tag| tag.series));
            let stood = (self.tag_places.take())
                .filter(|(was, _)| series && (was.0, was.1, was.2) == (laid.0, laid.1, laid.2));
            let built: Vec<usize> = self.tag_boxes.iter().map(|(index, _)| *index).collect();
            let others: Vec<Rect> = (frames.iter().enumerate())
                .filter(|(index, _)| !built.contains(index))
                .filter_map(|(_, frame)| *frame)
                .collect();
            let mut wanted = Vec::new();
            let mut of = Vec::new();
            let mut before = Vec::new();
            for ((at, (index, _)), around) in self.tag_boxes.iter().enumerate().zip(&around) {
                let (Some(around), Some(tag)) = (around, all.get(*index)) else {
                    continue;
                };
                wanted.push(Wanted {
                    around: *around,
                    size: sizes.get(at).copied().unwrap_or_default(),
                    wrong: tag.wrong,
                    first: tag.first,
                });
                of.push(at);
                // Its place goes.
                if left == Some(*index) {
                    before.push(None);
                    continue;
                }
                before.push(stood.as_ref().and_then(|((.., sizes), places)| {
                    let placed = places.get(at).copied().flatten()?;
                    let size = sizes.get(at).copied()?;
                    let place = Rect::from_origin_size(around.origin() + placed.offset, size);
                    Some((place, size, placed.joined))
                }));
            }
            let area = Rect::from_origin_size(Point::ZERO, size);
            let box_of = |tag: usize| of.iter().position(|at| built.get(*at) == Some(&tag));
            let pointed =
                (on.and_then(box_of).map(Pointed::On)).or(left.and_then(box_of).map(Pointed::Left));
            let stands = match pointed {
                Some(pointed) => places_pointed(&wanted, &before, &others, area, pointed),
                None if before.iter().any(Option::is_some) => {
                    places_kept(&wanted, &before, &others, area)
                }
                None => places(&wanted, &others, area),
            };
            self.tag_covers = on.filter(|on| {
                let own = box_of(*on).and_then(|at| wanted.get(at).zip(stands.get(at)));
                own.is_some_and(|(wanted, stands)| match stands {
                    Stands::Beside(place) | Stands::Joined(place) => covers(*place, wanted.around),
                    Stands::Mark => false,
                })
            });
            let mut kept = vec![None; self.tag_boxes.len()];
            for (at, stands) in of.into_iter().zip(stands) {
                let (place, joined) = match stands {
                    Stands::Beside(place) => (place, false),
                    Stands::Joined(place) => (place, true),
                    Stands::Mark => continue,
                };
                if let Some(Some(around)) = around.get(at)
                    && let Some(slot) = kept.get_mut(at)
                {
                    *slot = Some(Placed {
                        offset: place.origin() - around.origin(),
                        joined,
                    });
                }
            }
            self.tag_places = Some((laid, kept));
        }
        let kept = self.tag_places.as_ref().map(|(_, kept)| kept.as_slice());
        let placed = |at: usize| kept.and_then(|kept| kept.get(at).copied().flatten());
        for (at, (_, pod)) in self.tag_boxes.iter_mut().enumerate() {
            let size = sizes.get(at).copied().unwrap_or_default();
            let place = match (placed(at), around.get(at).copied().flatten()) {
                (Some(placed), Some(around)) => Some(around.origin() + placed.offset),
                _ => None,
            };
            let at = place.unwrap_or(Point::new(-size.width - 100.0, -size.height - 100.0));
            ctx.place_child(pod, at);
        }
        // The marks: of the things whose box has no place, is joined to them, or is not built.
        let mut marks = Vec::new();
        for (index, (tag, frame)) in all.iter().zip(&frames).enumerate() {
            let Some(frame) = *frame else {
                continue;
            };
            let built = self.tag_boxes.iter().position(|(i, _)| *i == index);
            let line = match built.map(|at| (at, placed(at))) {
                Some((_, Some(Placed { joined: false, .. }))) => continue,
                Some((at, Some(Placed { offset, .. }))) => {
                    let size = sizes.get(at).copied().unwrap_or_default();
                    let place = Rect::from_origin_size(frame.origin() + offset, size);
                    Some(joining(frame, place))
                }
                _ => None,
            };
            let [r, g, b] = tag.color;
            marks.push(TagMark {
                index,
                at: Point::new(frame.x1, frame.y0),
                frame,
                color: Color::from_rgb8(r, g, b),
                wrong: tag.wrong,
                line,
            });
        }
        // The short pop-up of the mark under the pointer beside it, the others stashed.
        let area = self.free(size);
        for (index, pod) in self.tag_hovers.iter_mut().enumerate() {
            let hovered = self.hover.filter(|hover| *hover == index);
            let mark = hovered.and_then(|index| marks.iter().find(|mark| mark.index == index));
            ctx.set_stashed(pod, mark.is_none());
            let Some(mark) = mark else {
                continue;
            };
            let size = tag_size(ctx, pod);
            ctx.run_layout(pod, size);
            let at = popup_place(mark.disk(), &[mark.frame], size, area);
            ctx.place_child(pod, at);
        }
        self.tag_marks = marks;
        if anew
            && let Some(titles) = &self.titles
            && (titles.now)().is_some()
        {
            ctx.mutate_self_later(|mut this| Surface::judge(&mut this.downcast::<Surface>()));
        }
    }

    /// Lays the label's box out at its max-content width beside the first label `mark_labels`
    /// keeps, when it is the one built; else off the surface.
    fn layout_label(&mut self, ctx: &mut LayoutCtx<'_>, size: Size) {
        let width = ctx
            .compute_length(
                &mut self.label,
                LenDef::MaxContent,
                LayoutSize::NONE,
                Axis::Horizontal,
                None,
            )
            .get();
        let height = ctx
            .compute_length(
                &mut self.label,
                LenDef::MaxContent,
                LayoutSize::NONE,
                Axis::Vertical,
                Some(width.px()),
            )
            .get();
        ctx.run_layout(&mut self.label, Size::new(width, height));
        let map = self.points_map();
        let area = Rect::from_origin_size(Point::ZERO, size);
        let labels = mark_labels(
            &self.painted.marks,
            self.painted.page_number,
            self.painted.device,
            map,
            area,
        );
        let at = match labels.first() {
            Some((anchor, side, lines))
                if height > 0.0 && self.label_lines.as_deref() == Some(*lines) =>
            {
                let outer = Size::new(width + 2.0 * BOX_ROOM, height + 2.0 * BOX_ROOM);
                let at = beside_place([anchor.x, anchor.y], *side, outer, size);
                self.label_rect = Some(Rect::from_origin_size(at, outer));
                Point::new(at.x + BOX_ROOM, at.y + BOX_ROOM)
            }
            _ => {
                self.label_rect = None;
                Point::new(-width - 100.0, -height - 100.0)
            }
        };
        ctx.place_child(&mut self.label, at);
    }

    /// Draws the deeper zoom's box where [`deeper_place`] puts it, clear of the label and the
    /// pop-up as they stand in this frame: the view's pictures closer, its own over them, the reticle
    /// on the tool's point, the ring. Its corner lies on a whole device pixel, and so does each pixel
    /// of its own pictures.
    fn paint_deeper(&mut self, painter: &mut Painter<'_>, area: Rect, place: Point, display: f64) {
        let began = Instant::now();
        let Some(deeper) = &self.painted.deeper else {
            return;
        };
        let kept = self.lens.map(|(side, _)| side);
        let clear: Vec<Rect> = [self.label_rect, self.popup_rect]
            .into_iter()
            .flatten()
            .collect();
        let point = |[x, y]: [f64; 2]| Point::new(x, y);
        let found = deeper_place(
            point(deeper.at),
            deeper.pointer.map(point),
            &clear,
            kept,
            area.size(),
        );
        let device = device_pixel(display);
        self.lens = found.map(|(side, center)| {
            let whole = |at: f64, place: f64| ((place + at) / device).round() * device - place;
            let corner = Point::new(
                whole(center.x - LENS, place.x),
                whole(center.y - LENS, place.y),
            );
            (side, corner)
        });
        let Some((_, corner)) = self.lens else {
            return;
        };
        let at = |[x, y]: [f64; 2]| corner + Vec2::new(x, y) * device;
        let origin = at(deeper.corner.map(|side| side as f64));
        let round = |radius: f64| Circle::new(corner + Vec2::new(LENS, LENS), radius);
        let bounds = Rect::from_origin_size(corner, Size::new(DEEPER_SIDE, DEEPER_SIDE));
        let scale = f64::from(deeper.ppi) / 72.0 * device;
        let placed = |[x, y]: [f64; 2]| Placement {
            origin: [origin.x + x * scale, origin.y + y * scale],
            scale,
            orientation: self.painted.orientation,
        };
        let stack = Stack {
            painted: &self.painted,
            placement: placed([0.0; 2]),
            apart: self.painted.apart.map(|(index, by)| (index, placed(by))),
            ppi: deeper.ppi,
            sheet: deeper.sheet,
            exact: self.painted.lines,
            area: bounds,
            shows: bounds,
            place,
            display,
            paint: self.paints,
            #[cfg(test)]
            whole: false,
            #[cfg(test)]
            every: false,
        };
        // Cut in the middle of the dark ring, so that no color shows along its outer edge.
        let dark = LENS - LENS_RING / 2.0;
        let cut = round(dark).bounding_box().to_rounded_rect(dark);
        painter.push_fill_clip(cut);
        painter.fill(bounds, color::page::GROUND).draw();
        let counted = stack.draw(
            painter,
            &mut (self.pictures.iter_mut())
                .chain(&mut self.deeper)
                .collect::<Vec<_>>(),
            #[cfg(test)]
            &mut Vec::new(),
        );
        let slant = (self.painted).slant(&placed([0.0; 2]), deeper.sheet, deeper.ppi);
        if let Some(slant) = slant {
            paint_off_page(painter, &slant, bounds);
        }
        let reticle = self.reticle.as_ref();
        #[cfg(any(test, feature = "testing"))]
        let reticle = reticle.filter(|_| !self.bare);
        if let Some(reticle) = reticle {
            let to = Affine::translate(at(deeper.aim).to_vec2());
            draw(painter, to, place, display, reticle, MEASURE);
        }
        painter.pop_clip();
        painter
            .stroke(round(dark), &Stroke::new(LENS_RING), LENS_EDGE)
            .draw();
        let light = round(LENS - LENS_RING - 0.5);
        let white = color::page::LIGHT.with_alpha(LENS_LIGHT);
        painter.stroke(light, &Stroke::new(1.0), white).draw();
        let mut cell = self.cell.lock().unwrap_or_else(PoisonError::into_inner);
        let sum = cell.paint.get_or_insert_default();
        sum.ms += began.elapsed();
        sum.pieces += counted.pieces;
        sum.culled += counted.culled;
        sum.fresh += counted.fresh;
        sum.fresh_bytes += counted.fresh_bytes;
    }

    /// Draws the ground, the paper and the pictures; gives what the rest is drawn by.
    fn paint_page(&mut self, ctx: &PaintCtx<'_>, painter: &mut Painter<'_>) -> Standing {
        let began = Instant::now();
        self.paints += 1;
        let paint = self.paints;
        let area = ctx.content_box();
        painter.fill(area, color::page::GROUND).draw();
        let place = ctx.to_window(Point::ZERO);
        // Rounded after the way apart, so that the picture keeps to the very pixels it had.
        let placed = |[x, y]: [f64; 2]| {
            let (origin, scale) = (self.painted.origin, self.painted.scale);
            Placement::new(
                [origin[0] + x * scale, origin[1] + y * scale],
                scale,
                self.painted.orientation,
                [place.x, place.y],
                ctx.scale_factor(),
            )
        };
        let placement = placed([0.0; 2]);
        let sides = self.painted.sides(self.painted.sheet, self.painted.ppi);
        let overlay = self.painted.map(&placement);
        let slant = (self.painted).slant(&placement, self.painted.sheet, self.painted.ppi);
        // The sheet the pictures fill: the paper before them, and what the marks' bands fade.
        let sheet = (overlay.zip(sides))
            .map(|(map, sides)| map.transform_rect_bbox(self.painted.stage(sides)));
        if let Some(paper) = sheet {
            let [r, g, b] = self.painted.paper;
            let color = Color::from_rgb8(r, g, b);
            match slant.map(|slant| page_outline(&slant, area)) {
                Some(Some(page)) => {
                    painter.push_fill_clip(area);
                    painter.fill(page, color).draw();
                    painter.pop_clip();
                }
                Some(None) => {}
                None => painter.fill(paper.intersect(area), color).draw(),
            }
        }
        let display = ctx.scale_factor();
        let stack = Stack {
            painted: &self.painted,
            placement,
            apart: self.painted.apart.map(|(index, by)| (index, placed(by))),
            ppi: self.painted.ppi,
            sheet: self.painted.sheet,
            exact: self.painted.lines && !self.painted.finer,
            area,
            shows: area.inflate(MARGIN, MARGIN),
            place,
            display,
            paint,
            #[cfg(test)]
            whole: self.whole,
            #[cfg(test)]
            every: self.every,
        };
        let mut counted = stack.draw(
            painter,
            &mut self.pictures.iter_mut().collect::<Vec<_>>(),
            #[cfg(test)]
            &mut self.drawn,
        );
        if let Some(slant) = slant {
            paint_off_page(painter, &slant, area);
        }
        counted.ms = began.elapsed();
        {
            let mut cell = self.cell.lock().unwrap_or_else(PoisonError::into_inner);
            let sum = cell.paint.get_or_insert_default();
            sum.ms += counted.ms;
            sum.pieces += counted.pieces;
            sum.culled += counted.culled;
            sum.fresh += counted.fresh;
            sum.fresh_bytes += counted.fresh_bytes;
            sum.pictures = counted.pictures;
        }
        Standing {
            area,
            place,
            display,
            overlay,
            sheet,
            slant,
        }
    }

    /// Draws all else of the surface, over the pictures and under its children.
    fn paint_over(&mut self, standing: &Standing, painter: &mut Painter<'_>) {
        let Standing {
            area,
            place,
            display,
            overlay,
            sheet,
            slant,
        } = *standing;
        // The bands of the marks: what is faded lies right over the pictures, on the sheet they fill,
        // and no picture is made again for it.
        let window = place.to_vec2();
        let bands: Vec<(Band, f32, Color)> = (self.painted.marks.iter())
            .filter_map(|mark| {
                let Shape::Band {
                    from,
                    to,
                    angle,
                    fading,
                } = &mark.shape
                else {
                    return None;
                };
                let (page, device) = (self.painted.page_number, self.painted.device);
                let map = mark_map(mark, page, device, overlay)?;
                let scale = 1.0 / device_pixel(display);
                let angle = angle.rem_euclid(180.0);
                let parts = if angle == 0.0 || angle == 90.0 {
                    let upright = angle == 90.0;
                    let across = |[x, y]: [f64; 2]| {
                        let at = map * Point::new(x, y) + window;
                        let at = if upright { at.x } else { at.y };
                        at.is_finite().then_some(at)
                    };
                    let to = match to {
                        Some(to) => Some(across(*to)?),
                        None => None,
                    };
                    Band::Whole(band_parts(
                        across(*from)?,
                        to,
                        upright,
                        sheet? + window,
                        area + window,
                        scale,
                    ))
                } else {
                    let place = |[x, y]: [f64; 2]| {
                        let at = map * Point::new(x, y) + window;
                        at.is_finite().then_some(at)
                    };
                    let to = match to {
                        Some(to) => Some(place(*to)?),
                        None => None,
                    };
                    let (sheet, area) = (sheet? + window, area + window);
                    Band::Slant(slant_parts(place(*from)?, to, angle, sheet, area, scale))
                };
                let color = match mark.style {
                    Style::Color([r, g, b]) => Color::from_rgb8(r, g, b),
                    _ => MEASURE,
                };
                let fading = f32::from((*fading).min(100)) / 100.0;
                Some((parts, fading, color))
            })
            .collect();
        painter.push_fill_clip(area);
        // Not off a page shown at an angle: there what is around the page stays as it is.
        let page = slant.and_then(|slant| page_outline(&slant, area));
        if let Some(page) = &page {
            painter.push_fill_clip(page);
        }
        for (parts, fading, _) in &bands {
            let faded = color::page::LIGHT.with_alpha(*fading);
            parts.fill(painter, Part::Faded, window, faded);
        }
        if page.is_some() {
            painter.pop_clip();
        }
        painter.pop_clip();
        self.box_lines.clear();
        let framed = overlay.map(|map| self.painted.upright(map));
        if let (Some(boxes), Some(map)) = (&self.painted.boxes, framed) {
            painter.push_fill_clip(area);
            self.box_lines = stroke_boxes(painter, boxes, map, area);
            painter.pop_clip();
        }
        let (stage, seams) = (self.painted.stage, self.painted.seams);
        if let (Some([left, top, right, bottom]), Some([r, g, b]), Some(map)) =
            (stage, seams, overlay)
        {
            // The lines stand where the picture's rows do.
            let map = map * Affine::translate((0.0, self.painted.down()));
            let places = places_on(map, &self.painted.seam_places);
            let stage = map.transform_rect_bbox(Rect::new(left, top, right, bottom));
            painter.push_fill_clip(area);
            let color = Color::from_rgb8(r, g, b);
            if let Some(cut) = &self.painted.seam_cut {
                paint_cut_lines(painter, cut, map, (window, display), color);
            } else {
                for line in seam_lines(stage, &places, (window, display)) {
                    painter.fill(line, color).draw();
                }
            }
            // The sides in the hand stand under the pointer before their frame's picture comes;
            // the sides a press would take are lit, three logical pixels wide.
            let sides = [(self.painted.side, 1.0), (self.painted.lit, 3.0)];
            for (([left, top, right, bottom], taken), wide) in sides
                .into_iter()
                .filter_map(|(sides, wide)| Some((sides?, wide)))
            {
                let held = map.transform_rect_bbox(Rect::new(left, top, right, bottom));
                let edges = [vec![held.x0, held.x1], vec![held.y0, held.y1]];
                let lines = lines_of(stage, &edges, (window, display), wide);
                let by_side = [taken[0], taken[2], taken[1], taken[3]];
                for (line, _) in lines.into_iter().zip(by_side).filter(|(_, taken)| *taken) {
                    painter.fill(line, Color::from_rgb8(r, g, b)).draw();
                }
            }
            painter.pop_clip();
        }
        if !self.painted.marks.is_empty() {
            let lines = mark_strokes(
                &self.painted.marks,
                self.painted.page_number,
                self.painted.device,
                overlay,
                area,
            );
            painter.push_fill_clip(area);
            let scale = display;
            for (parts, _, color) in &bands {
                parts.fill(painter, Part::White, window, color::page::LIGHT);
                parts.fill(painter, Part::Color, window, *color);
            }
            for (at, color) in mark_rings(
                &self.painted.marks,
                self.painted.page_number,
                self.painted.device,
                overlay,
                area,
            ) {
                draw_ring(painter, at, color);
            }
            let frames = mark_frames(
                &self.painted.marks,
                self.painted.page_number,
                self.painted.device,
                overlay,
                (area, scale),
            );
            for frame in frames {
                draw_frame(painter, frame, (area, scale));
            }
            for rect in self.painted.marks.iter().filter_map(selection) {
                let (line, width) = crisp_rect(rect.abs(), scale);
                let fill = line.inflate(width / 2.0, width / 2.0);
                painter
                    .fill(fill, MEASURE.with_alpha(SELECTION_TINT))
                    .draw();
                let stroke = |width: f64| Stroke::new(width).with_join(Join::Miter);
                painter
                    .stroke(line, &stroke(3.0 * width), color::page::LIGHT)
                    .draw();
                painter.stroke(line, &stroke(width), MEASURE).draw();
            }
            let paths = mark_paths(
                &self.painted.marks,
                self.painted.page_number,
                self.painted.device,
                overlay,
                area,
            );
            for (width, color) in [(3.0, color::page::LIGHT), (1.0, MEASURE)] {
                let stroke = Stroke::new(width);
                for line in &lines {
                    painter.stroke(*line, &stroke, color).draw();
                }
                for path in &paths {
                    painter.stroke(path, &stroke, color).draw();
                }
            }
            // the square in the gauge's color.
            let squares = mark_squares(
                &self.painted.marks,
                self.painted.page_number,
                self.painted.device,
                overlay,
                area,
            );
            for (strokes, color, dashed) in &squares {
                strokes.draw(painter, &Stroke::new(3.0), color::page::LIGHT);
                let stroke = if *dashed {
                    Stroke::new(1.0).with_dashes(0.0, [4.0, 3.0])
                } else {
                    Stroke::new(1.0)
                };
                strokes.draw(painter, &stroke, *color);
            }
            let numbers = mark_numbers(
                &self.painted.marks,
                self.painted.page_number,
                self.painted.device,
                overlay,
                area,
            );
            for (at, n, color) in numbers {
                draw_number(painter, at, n, color);
            }
            let letters = mark_letters(
                &self.painted.marks,
                &self.painted.letters,
                self.painted.page_number,
                self.painted.device,
                overlay,
                area,
            );
            for (at, letter, whole) in letters {
                draw_letter(painter, at, letter, whole);
            }
            // The dense sheet: the lines to the joined boxes, then the marks.
            let near = area.inflate(DISK + RING, DISK + RING);
            for mark in &self.tag_marks {
                if let Some(line) = mark.line {
                    painter.stroke(line, &Stroke::new(1.0), mark.color).draw();
                }
            }
            for mark in self.tag_marks.iter().filter(|mark| near.contains(mark.at)) {
                draw_tag_mark(painter, mark);
            }
            draw_signs(painter, &self.painted.marks);
            painter.pop_clip();
        }
        self.paint_chain(painter);
        // Over the marks, as the page's signs are, and under the deeper zoom.
        self.paint_sizes(painter, framed, area);
        self.paint_deeper(painter, area, place, display);
        // The veil over the page while the window waits for its level, the mark over it.
        if self.mark.is_some() {
            painter.fill(area, VEIL).draw();
            draw_signs(painter, &self.painted.marks);
            self.paint_chain(painter);
        }
        for rect in [self.label_rect, self.popup_rect].into_iter().flatten() {
            painter.fill(rect, BESIDE_BACK).draw();
            painter
                .stroke(rect.inset(-0.5), &Stroke::new(1.0), BESIDE_EDGE)
                .draw();
        }
    }
}

impl Widget for Surface {
    type Action = PageAct;

    /// What a box beside a found thing runs goes to the program above as a [`PageAct`]; the focus a
    /// press gave its button goes, so that the keys stay with the document.
    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        let bound = self.tag_bound.iter().flatten().chain(&self.mark_bound);
        let run = match bound.into_iter().find(|(id, _)| *id == source) {
            Some((_, run)) => run.clone(),
            None => match action.downcast_ref::<TagPress>() {
                Some(TagPress(run)) => {
                    let own = self.tag_boxes.iter().find(|(_, pod)| pod.id() == source);
                    let tag = own.and_then(|(index, _)| self.tags.as_deref()?.get(*index));
                    if let (Some(titles), Some(tag)) = (&self.titles, tag) {
                        (titles.pressed)(thing(tag));
                    }
                    Some(run.clone())
                }
                None => return,
            },
        };
        ctx.set_handled();
        if ctx.has_focus_target() {
            ctx.resign_focus();
        }
        if let Some(run) = run {
            ctx.submit_action::<PageAct>(PageAct::Run(run));
        }
    }

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let scale = ctx.scale_factor();
        let submit = |ctx: &mut EventCtx<'_>, kind, button, mods, at: Point| {
            let event = ifpdf_view_commands::PointerEvent {
                kind,
                button,
                mods,
                surface: SurfacePoint { x: at.x, y: at.y },
                page: None,
            };
            ctx.submit_action::<PageAct>(PageAct::Pointer(event));
        };
        // Masonry's cancel: a `Leave`, the buttons forgotten.
        if let PointerEvent::Cancel(_) = event {
            self.held.clear();
            self.pointer = None;
            if self.sizes_stale() {
                redraw!(self, ctx);
            }
            self.hover_at(ctx, None);
            submit(ctx, PointerKind::Leave, None, Mods::NONE, self.last);
            ctx.set_handled();
            return;
        }
        let released = match event {
            PointerEvent::Up(e) => e.button,
            _ => None,
        };
        let (kind, pressed, state) = match event {
            PointerEvent::Down(e) => {
                ctx.capture_pointer();
                (PointerKind::Down, button(e.button), &e.state)
            }
            PointerEvent::Up(e) => (PointerKind::Up, button(e.button), &e.state),
            PointerEvent::Move(e) => (PointerKind::Move, None, &e.current),
            PointerEvent::Scroll(e) => {
                // A wheel's steps come in lines (pages, which winit never gives, with them); a
                // trackpad's in pixels.
                let (dx, dy, lines) = match e.delta {
                    ScrollDelta::LineDelta(x, y) => {
                        (f64::from(x) * LINE, f64::from(y) * LINE, true)
                    }
                    ScrollDelta::PixelDelta(p) => (p.x / scale, p.y / scale, false),
                    ScrollDelta::PageDelta(x, y) => (
                        f64::from(x) * ctx.content_box().width(),
                        f64::from(y) * ctx.content_box().height(),
                        true,
                    ),
                };
                (PointerKind::Wheel { dx, dy, lines }, None, &e.state)
            }
            _ => return,
        };
        let at = ctx.local_position(state.position);
        self.last = at;
        let mods = mods(state.modifiers);
        // A release this surface missed (Masonry gives up the capture at any button's release):
        // a button seen pressed that the state no longer holds is released here first.
        let lost: Vec<PointerButton> = self
            .held
            .iter()
            .copied()
            .filter(|b| !state.buttons.contains(*b) && released != Some(*b))
            .collect();
        for b in lost {
            self.held.retain(|held| *held != b);
            submit(ctx, PointerKind::Up, button(Some(b)), mods, at);
        }
        match event {
            PointerEvent::Down(e) => self
                .held
                .extend(e.button.filter(|b| !self.held.contains(b))),
            PointerEvent::Up(e) => self.held.retain(|held| Some(*held) != e.button),
            _ => {}
        }
        // The sizes at the frames come and go by a paint of the surface alone.
        self.pointer = ctx.content_box().contains(at).then_some(at);
        if self.sizes_stale() {
            redraw!(self, ctx);
        }
        // The short pop-up of the mark under the pointer, none while a button is held: no call
        // of the tool for it.
        let hover = self.held.is_empty().then(|| self.mark_at(at)).flatten();
        self.hover_at(ctx, hover);
        submit(ctx, kind, pressed, mods, at);
        // A drag that ends off the surface: Masonry said "not hovered" during it.
        if released.is_some() && self.held.is_empty() && !ctx.content_box().contains(at) {
            submit(ctx, PointerKind::Leave, None, mods, at);
        }
        ctx.set_handled();
    }

    /// The pointer went off the surface itself: where to is known once the pass that says so is
    /// over ([`Surface::left`]).
    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(event, Update::HoveredChanged(false)) {
            ctx.mutate_self_later(|mut surface| Surface::left(&mut surface.downcast()));
        }
    }

    /// The boxes beside what the tool found take the pointer; the tool's box and
    /// the label's are [`Inert`]: the pointer keeps the tool's look over them, and a press on them
    /// is a press on the page under them.
    fn propagates_pointer_interaction(&self) -> bool {
        true
    }

    fn get_cursor(&self, _ctx: &QueryCtx<'_>, _pos: Point) -> CursorIcon {
        icon(self.look)
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for (_, pod) in &mut self.canvases {
            ctx.register_child(pod);
        }
        if let Some((_, pod)) = &mut self.above {
            ctx.register_child(pod);
        }
        ctx.register_child(&mut self.rows);
        ctx.register_child(&mut self.label);
        // Before the boxes beside what the tool found: one over a sign has the pointer first.
        for (_, pod) in self.signs.iter_mut().flatten() {
            ctx.register_child(pod);
        }
        if let Some((_, pod)) = &mut self.chain {
            ctx.register_child(pod);
        }
        for (_, pod) in &mut self.tag_boxes {
            ctx.register_child(pod);
        }
        for pod in &mut self.tag_hovers {
            ctx.register_child(pod);
        }
        if let Some((_, _, pod)) = &mut self.mark {
            ctx.register_child(pod);
        }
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
        for (_, pod) in &mut self.canvases {
            ctx.run_layout(pod, size);
            ctx.place_child(pod, Point::ZERO);
        }
        if let Some((_, pod)) = &mut self.above {
            ctx.run_layout(pod, size);
            ctx.place_child(pod, Point::ZERO);
            ctx.get_raw_mut(pod).1.request_paint_only();
        }
        // The label first: the pop-up stands clear of it.
        self.layout_label(ctx, size);
        let width = self.popup.as_ref().map_or(0.0, |popup| popup.width);
        let width = (width.min(size.width) - 2.0 * BOX_ROOM).max(0.0);
        // The part of the surface with nothing laid over it.
        let free = self.free(size);
        let mut high = |auto: LenDef| {
            let (none, width) = (LayoutSize::NONE, Some(width.px()));
            let height = ctx.compute_length(&mut self.rows, auto, none, Axis::Vertical, width);
            height.get()
        };
        let mut height = high(LenDef::MaxContent);
        // Too high for it with all its rows: as many as leave it a corner of the free part.
        if height + 2.0 * BOX_ROOM > free.height() {
            let space = (free.height() - CORNER - 2.0 * BOX_ROOM).max(0.0);
            height = high(LenDef::FitContent(space.px()));
        }
        ctx.run_layout(&mut self.rows, Size::new(width, height));
        let at = match &self.popup {
            Some(popup) if height > 0.0 => {
                let outer = Size::new(width + 2.0 * BOX_ROOM, height + 2.0 * BOX_ROOM);
                let rect = |[l, t, r, b]: [f64; 4]| Rect::new(l, t, r, b);
                let clear: Vec<Rect> = (popup.clear.iter().copied().map(rect))
                    .chain(self.label_rect)
                    .collect();
                let at = popup_place(rect(popup.target), &clear, outer, free);
                self.popup_rect = Some(Rect::from_origin_size(at, outer));
                Point::new(at.x + BOX_ROOM, at.y + BOX_ROOM)
            }
            _ => {
                self.popup_rect = None;
                Point::new(-width - 100.0, -height - 100.0)
            }
        };
        ctx.place_child(&mut self.rows, at);
        for (at, pod) in self.signs.iter_mut().flatten() {
            ctx.run_layout(pod, at.size());
            ctx.place_child(pod, at.origin());
        }
        let at = self.chain_at();
        if let Some((_, pod)) = &mut self.chain {
            ctx.run_layout(pod, at.size());
            ctx.place_child(pod, at.origin());
        }
        self.layout_tags(ctx, size);
        // The mark in the middle of the page area.
        if let Some((_, _, pod)) = &mut self.mark {
            let width = MARK_WIDTH.min(size.width);
            let height = ctx
                .compute_length(
                    pod,
                    LenDef::MaxContent,
                    LayoutSize::NONE,
                    Axis::Vertical,
                    Some(width.px()),
                )
                .get();
            ctx.run_layout(pod, Size::new(width, height));
            let at = Point::new((size.width - width) / 2.0, (size.height - height) / 2.0);
            ctx.place_child(pod, at.round());
        }
        // A box placed beside a thing out of sight draws nothing over the panels around.
        ctx.set_clip_path(Rect::from_origin_size(Point::ZERO, size));
    }

    fn compose(&mut self, ctx: &mut ComposeCtx<'_>) {
        let size = ctx.content_box().size();
        let now = (size.width, size.height, ctx.scale_factor());
        if self.measured != Some(now) && size.width > 0.0 && size.height > 0.0 {
            self.measured = Some(now);
            ctx.submit_action::<PageAct>(PageAct::Area {
                width: now.0,
                height: now.1,
                scale: now.2,
            });
        }
        if self.canvases.is_empty() {
            return;
        }
        let page = self.page_at(ctx.to_window(Point::ZERO), size, now.2);
        if std::mem::replace(&mut self.page_told, page) != page {
            let place = self.makes.over.place;
            for (_, pod) in &mut self.canvases {
                ctx.mutate_child_later(pod, move |canvas| place(canvas, page));
            }
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let standing = self.paint_page(ctx, painter);
        let Some(shared) = self.above.as_ref().map(|(shared, _)| Shared::clone(shared)) else {
            return self.paint_over(&standing, painter);
        };
        let mut scene = shared.borrow_mut();
        scene.clear();
        let scene: &mut dyn PaintSink = &mut *scene;
        self.paint_over(&standing, &mut Painter::new(scene));
    }

    fn accessibility_role(&self) -> Role {
        Role::Image
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        _node: &mut Node,
    ) {
    }

    fn children_ids(&self) -> ChildrenIds {
        let mut ids: ChildrenIds = self.canvases().collect();
        ids.extend(self.above.iter().map(|(_, pod)| pod.id()));
        ids.push(self.rows.id());
        ids.push(self.label.id());
        for (_, pod) in self.signs.iter().flatten() {
            ids.push(pod.id());
        }
        if let Some((_, pod)) = &self.chain {
            ids.push(pod.id());
        }
        for (_, pod) in &self.tag_boxes {
            ids.push(pod.id());
        }
        for pod in &self.tag_hovers {
            ids.push(pod.id());
        }
        if let Some((_, _, pod)) = &self.mark {
            ids.push(pod.id());
        }
        ids
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Surface", id = id.trace())
    }
}

/// What the places of the boxes beside the found things depend on, beside the answer: the zoom,
/// the turn, the area and the boxes' sizes (so the language too).
type TagsLaid = (f64, Orientation, Size, Vec<Size>);

/// The mark's bar: the share done, 0 to 1, filled from the left over its track, 8
/// logical pixels high with round ends, centered in its row.
struct Bar(f64);

impl Widget for Bar {
    type Action = ();

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match axis {
            Axis::Horizontal => MARK_BAR_WIDTH.px(),
            Axis::Vertical => MARK_BAR_HIGH.px(),
        }
    }

    fn layout(&mut self, _ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {}

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let size = ctx.content_box().size();
        let radius = MARK_BAR_HIGH / 2.0;
        let track = Rect::from_origin_size(Point::ZERO, size).to_rounded_rect(radius);
        painter.fill(track, MARK_TRACK).draw();
        let done = Rect::new(0.0, 0.0, size.width * self.0.clamp(0.0, 1.0), size.height);
        if done.width() > 0.0 {
            painter.fill(done.to_rounded_rect(radius), MARK_DONE).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::ProgressIndicator
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.set_numeric_value(self.0 * 100.0);
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Bar", id = id.trace())
    }
}

/// A box that neither takes the pointer nor passes it on: what it holds is seen,
/// and the pointer goes to the page under it.
pub(crate) struct Inert {
    child: WidgetPod<Flex>,
}

impl Inert {
    fn new(child: NewWidget<Flex>) -> Self {
        Inert {
            child: child.to_pod(),
        }
    }

    fn child<'t>(this: &'t mut WidgetMut<'_, Self>) -> WidgetMut<'t, Flex> {
        this.ctx.get_mut(&mut this.widget.child)
    }
}

impl Widget for Inert {
    type Action = NoAction;

    fn accepts_pointer_interaction(&self) -> bool {
        false
    }

    fn propagates_pointer_interaction(&self) -> bool {
        false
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
        trace_span!("Inert", id = id.trace())
    }
}

/// A click on a box beside a found thing that runs its line's command.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TagPress(pub ifpdf_view_commands::Invocation);

/// A box beside a thing a tool found, in the look of a label's box. It takes
/// the primary button and the moves, so that a press on it begins no frame; the wheel and
/// the other buttons go on to the page under it. A click runs its first line's command: on the
/// whole box where it is folded (a short pop-up opens), else on that line (the open one closes).
pub(crate) struct TagBox {
    child: WidgetPod<Flex>,
    press: Option<(ifpdf_view_commands::Invocation, bool)>,
    pressed: bool,
    /// Rows that came while a widget in the box held the pointer: put in at its release.
    later: Option<Column>,
    /// The surface it is on, told as the pointer leaves it; none of a short pop-up of a
    /// mark.
    surface: Option<WidgetId>,
}

/// A box's rows and the command its press runs.
type Column = (
    NewWidget<Flex>,
    Option<(ifpdf_view_commands::Invocation, bool)>,
);

impl TagBox {
    fn new(child: NewWidget<Flex>, press: Option<(ifpdf_view_commands::Invocation, bool)>) -> Self {
        TagBox {
            child: child.to_pod(),
            press,
            pressed: false,
            later: None,
            surface: None,
        }
    }

    fn of(mut self, surface: WidgetId) -> Self {
        self.surface = Some(surface);
        self
    }

    /// Other rows in the same box: a press begun on the box goes on. One begun on a
    /// widget in it, a button, would go with its row, so the rows wait for its release: whether
    /// the old ones stay for now.
    fn set(
        this: &mut WidgetMut<'_, Self>,
        child: NewWidget<Flex>,
        press: Option<(ifpdf_view_commands::Invocation, bool)>,
    ) -> bool {
        if this.ctx.has_active() && !this.ctx.is_active() {
            this.widget.later = Some((child, press));
            return true;
        }
        this.widget.later = None;
        let old = std::mem::replace(&mut this.widget.child, child.to_pod());
        this.ctx.remove_child(old);
        this.widget.press = press;
        this.ctx.children_changed();
        this.ctx.request_layout();
        false
    }

    /// Whether a point of the box, in its own coordinates, runs its command.
    fn runs_at(&self, at: Point, size: Size) -> bool {
        let inside = Rect::from_origin_size(Point::ZERO, size).contains(at);
        match &self.press {
            Some((_, true)) => inside,
            Some((_, false)) => inside && at.y < BOX_ROOM + ROW,
            None => false,
        }
    }
}

impl Widget for TagBox {
    type Action = TagPress;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        let primary =
            |button: Option<PointerButton>| matches!(button, None | Some(PointerButton::Primary));
        // On macOS a press with Control is a right one, which is the surface's.
        let right =
            |e: &PointerButtonEvent| cfg!(target_os = "macos") && mods(e.state.modifiers).control;
        let size = ctx.content_box().size();
        match event {
            PointerEvent::Down(e) if primary(e.button) && !right(e) => {
                let at = ctx.local_position(e.state.position);
                self.pressed = self.runs_at(at, size);
                if self.pressed {
                    ctx.capture_pointer();
                }
                ctx.set_handled();
            }
            PointerEvent::Up(e) if primary(e.button) => {
                let at = ctx.local_position(e.state.position);
                if std::mem::take(&mut self.pressed)
                    && self.runs_at(at, size)
                    && let Some((run, _)) = &self.press
                {
                    ctx.submit_action::<TagPress>(TagPress(run.clone()));
                }
                ctx.set_handled();
            }
            PointerEvent::Move(_) => ctx.set_handled(),
            _ => {}
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _: &mut PropertiesMut<'_>, event: &Update) {
        if matches!(event, Update::ChildHoveredChanged(false))
            && let Some(surface) = self.surface
        {
            let own = ctx.widget_id();
            ctx.mutate_later(surface, move |mut surface| {
                Surface::box_left(&mut surface.downcast(), own);
            });
        }
        if matches!(event, Update::ChildActiveChanged(false)) && self.later.is_some() {
            ctx.mutate_self_later(|mut this| {
                let mut this = this.downcast::<Self>();
                if let Some((child, press)) = this.widget.later.take() {
                    TagBox::set(&mut this, child, press);
                }
            });
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.child);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let room = (2.0 * BOX_ROOM).px();
        let cross = cross_length.map(|cross| cross.saturating_sub(room));
        let inner = ctx.compute_length(
            &mut self.child,
            len_req.reduce(room).into(),
            LayoutSize::NONE,
            axis,
            cross,
        );
        (inner.get() + room.get()).px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let inner = Size::new(
            (size.width - 2.0 * BOX_ROOM).max(0.0),
            (size.height - 2.0 * BOX_ROOM).max(0.0),
        );
        ctx.run_layout(&mut self.child, inner);
        ctx.place_child(&mut self.child, Point::new(BOX_ROOM, BOX_ROOM));
        // A content too long for a line, with no room to break it, stays inside.
        ctx.set_clip_path(Rect::from_origin_size(Point::ZERO, size).inflate(1.0, 1.0));
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_>, _: &PropertiesRef<'_>, painter: &mut Painter<'_>) {
        let rect = Rect::from_origin_size(Point::ZERO, ctx.content_box().size());
        painter.fill(rect, BESIDE_BACK).draw();
        painter
            .stroke(rect.inset(-0.5), &Stroke::new(1.0), BESIDE_EDGE)
            .draw();
    }

    fn accessibility_role(&self) -> Role {
        Role::Group
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.child.id()])
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("TagBox", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_view_commands::{
        DeeperShown, Lines, Mark, Orientation, PageSheet, Reticle, Shape, Space, Style, Texts,
        Units,
    };
    use ifpdf_view_drawing::{Region, ViewImage};
    use masonry::core::{NewWidget, PointerButton};
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::{Placement, Rect, Surface, band_parts, polygon_area, slant_parts};
    use crate::shown::Shown;
    use ifpdf_ui::testing::properties;

    /// A picture of one color over `region` of a raster at `ppi`.
    fn flat(ppi: u32, raster: (u32, u32), region: Region, rgb: [u8; 3]) -> Arc<ViewImage> {
        let mut image = ViewImage::new(1, ppi, ifpdf_view_drawing::Field::page(raster), region);
        for pixel in image.rgba.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        Arc::new(image)
    }

    /// a `Rectangle` in `Style::Color` on a white page: its edge in that
    /// color, not in the tape's, white beyond it and inside it.
    ///
    #[test]
    fn a_caught_square() {
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );
        let raster = (400, 300);
        let region = Region {
            x: 0,
            y: 0,
            width: raster.0,
            height: raster.1,
        };
        let white = flat(72, raster, region, [255, 255, 255]);
        let color = [204, 0, 0];
        // 7 across about (300, 200): its sides on the middles of whole pixels.
        let square = Mark {
            space: Space::Surface,
            shape: Shape::Rectangle {
                left: 296.5,
                bottom: 203.5,
                right: 303.5,
                top: 196.5,
            },
            style: Style::Color(color),
        };
        // The hourglass of `signs::sign` about the same place, 9 by 11.
        let [left, top, right, bottom] = [295.5, 194.5, 304.5, 205.5];
        let sign = Mark {
            space: Space::Surface,
            shape: Shape::Polygon(vec![
                [left, top],
                [right, top],
                [left, bottom],
                [right, bottom],
            ]),
            style: Style::Color(color),
        };
        let mut params = TestHarnessParams::default();
        params.window_size = (600, 400).into();
        let mut harness =
            TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
        let mut shown = Shown {
            document: true,
            pictures: vec![white],
            ppi: 72,
            scale: 1.0,
            origin: [50.0, 50.0],
            page: Some([400.0, 300.0]),
            paper: [255; 3],
            area: (600.0, 400.0, 1.0),
            page_number: 1,
            overlay: vec![square],
            ..Shown::default()
        };
        harness.edit_root_widget(|mut root| Surface::set(&mut root, &shown, &Texts::new()));
        let frame = harness.render();
        let rgb = |x: u32, y: u32| -> [u8; 3] {
            let pixel = frame.get_pixel(x, y).0;
            [pixel[0], pixel[1], pixel[2]]
        };
        // The left side's line covers 296 to 297, the column 296 of pixels.
        for (x, y) in [(296, 200), (303, 200), (300, 196), (300, 203)] {
            assert_eq!(rgb(x, y), color, "the edge at ({x}, {y})");
        }
        for (x, y) in [(294, 200), (306, 200), (300, 194), (300, 206), (300, 200)] {
            assert_eq!(rgb(x, y), [255, 255, 255], "white at ({x}, {y})");
        }
        shown.overlay = vec![sign];
        harness.edit_root_widget(|mut root| Surface::set(&mut root, &shown, &Texts::new()));
        let frame = harness.render();
        let rgb = |x: u32, y: u32| -> [u8; 3] {
            let pixel = frame.get_pixel(x, y).0;
            [pixel[0], pixel[1], pixel[2]]
        };
        // Its two level sides, on whole pixels as well; its other two cross in the middle.
        for (x, y) in [(300, 194), (300, 205)] {
            assert_eq!(rgb(x, y), color, "the sign's edge at ({x}, {y})");
        }
        for (x, y) in [(296, 200), (303, 200), (300, 192), (300, 207)] {
            assert_eq!(rgb(x, y), [255, 255, 255], "white at ({x}, {y})");
        }
    }



    #[test]
    fn a_number_has_its_marks_color_and_room_for_its_digits() {
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );
        let raster = (400, 300);
        let region = Region {
            x: 0,
            y: 0,
            width: raster.0,
            height: raster.1,
        };
        let white = flat(72, raster, region, [255, 255, 255]);
        let at = [300.0, 200.0];
        let drawn = |shape: Shape, style: Style| {
            let number = Mark {
                space: Space::Surface,
                shape,
                style,
            };
            let mut params = TestHarnessParams::default();
            params.window_size = (600, 400).into();
            let mut harness =
                TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
            let shown = Shown {
                document: true,
                pictures: vec![white.clone()],
                ppi: 72,
                scale: 1.0,
                origin: [50.0, 50.0],
                page: Some([400.0, 300.0]),
                paper: [255; 3],
                area: (600.0, 400.0, 1.0),
                page_number: 1,
                overlay: vec![number],
                ..Shown::default()
            };
            harness.edit_root_widget(|mut root| Surface::set(&mut root, &shown, &Texts::new()));
            let frame = harness.render();
            assert_eq!(frame.width(), 600);
            frame.pixels().map(|pixel| pixel.0).collect::<Vec<_>>()
        };
        let picture = |n: u16, style: Style| drawn(Shape::Number { at, n }, style);
        // The pixels of `color` in the row through the disk's upper part, over the digits.
        let columns = |frame: &[[u8; 4]], color: [u8; 3]| {
            let row = &frame[194 * 600..195 * 600];
            row.iter().filter(|pixel| pixel[..3] == color).count()
        };
        let violet = [0x7A, 0x4F, 0xB5];
        let blue = [0, 102, 204];
        let points = picture(42, Style::Measure);
        assert_eq!(points, picture(42, Style::Color(blue)));
        let two = picture(42, Style::Color(violet));
        assert_eq!(columns(&two, blue), 0);
        assert!(columns(&two, violet) > 0);
        let thousand = picture(1_000, Style::Color(violet));
        assert_eq!(columns(&thousand, violet), columns(&two, violet) + 2 * 6);

        // A point's letter: a whole one on the same disk, a half one on a white one with
        // an edge; the Russian А is drawn as A, Б is not B, and every letter is seen.
        let letter = |said: &str, whole: bool| {
            let letter = ifpdf_view_commands::Text::Plain(said.to_string());
            drawn(Shape::Letter { at, letter, whole }, Style::Measure)
        };
        assert_eq!(columns(&letter("A", true), blue), columns(&points, blue));
        let over = letter("A", false)[194 * 600 + 300];
        assert_eq!(
            over[..3],
            [255; 3],
            "a half one's disk is white over its letter"
        );
        for whole in [true, false] {
            let [a, russian, b, second, none] =
                ["A", "А", "B", "Б", ""].map(|said| letter(said, whole));
            assert_eq!(a, russian);
            assert!(a != b && a != second && b != second);
            assert!([a, b, second].iter().all(|drawn| *drawn != none));
        }
    }

    /// at each display scale, a band level and upright, its places between
    /// device pixels: nothing drawn meets the band, the color's strokes touch it from outside, the
    /// white ones those; what is faded and the band make up the page, the gray around it left alone.
    #[test]
    fn a_band_on_whole_pixels() {
        let (page, area) = (
            Rect::new(100.0, 50.0, 500.0, 350.0),
            Rect::new(40.0, 20.0, 600.0, 400.0),
        );
        for (scale, n) in [(1.0, 1.0), (1.5, 2.0), (2.0, 2.0)] {
            for upright in [false, true] {
                let of = |rect: &Rect| {
                    if upright {
                        [rect.x0 * scale, rect.x1 * scale]
                    } else {
                        [rect.y0 * scale, rect.y1 * scale]
                    }
                };
                let ends = |rects: &[Rect]| -> Vec<[f64; 2]> { rects.iter().map(of).collect() };
                for (from, to, thin) in [
                    (200.3, 243.6, false),
                    (243.6, 200.3, false),
                    (200.1, 200.2, true),
                ] {
                    let at = format!("scale {scale}, upright {upright}, {from}");
                    let parts = band_parts(from, Some(to), upright, page, area, scale);
                    let [low, high] = [parts.color[0], parts.color[1]].map(|rect| of(&rect));
                    let (low, high) = (low[1], high[0]);
                    let [round_low, round_high] =
                        [from.min(to), from.max(to)].map(|v| (v * scale).round());
                    assert!((low - round_low).abs() < 1e-9, "{at}: begins at the place");
                    let end = if thin { low + 1.0 } else { round_high };
                    assert!((high - end).abs() < 1e-9, "{at}: {low} {high}");
                    for (rects, [a, b]) in [(&parts.color, [0.0, n]), (&parts.white, [n, 2.0 * n])]
                    {
                        let expected = [[low - b, low - a], [high + a, high + b]];
                        for (got, want) in ends(rects).iter().zip(expected) {
                            assert!(
                                (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
                                "{at}: {got:?} {want:?}"
                            );
                        }
                    }
                    let thick = (high - low) / scale;
                    let length = if upright { page.height() } else { page.width() };
                    let faded: f64 = parts.faded.iter().map(|rect| rect.area()).sum();
                    assert!((faded + thick * length - page.area()).abs() < 1e-6, "{at}");
                    for rect in &parts.faded {
                        let [a, b] = of(rect);
                        assert!(
                            b <= low + 1e-9 || a >= high - 1e-9,
                            "{at}: the band is faded"
                        );
                        assert_eq!(rect.union(page), page, "{at}: the gray is faded");
                    }
                }
                let line = band_parts(200.3, None, upright, page, area, scale);
                assert_eq!(
                    (line.faded.len(), line.color.len(), line.white.len()),
                    (0, 1, 2)
                );
                let (color, white) = (of(&line.color[0]), ends(&line.white));
                assert!((color[1] - color[0] - n).abs() < 1e-9);
                assert!(
                    (white[0][1] - color[0]).abs() < 1e-9 && (white[1][0] - color[1]).abs() < 1e-9
                );
                assert!((color[0] + n / 2.0 - 200.3 * scale).abs() <= 0.5 + 1e-9);
            }
        }
        // Scrolled away from the band, the whole page is faded.
        let away = band_parts(-300.0, Some(-200.0), false, page, area, 1.0);
        assert_eq!(away.faded, [page]);
        assert!(away.color.is_empty() && away.white.is_empty());
    }

    /// at each display scale, a band at 24 and at 156 degrees: what is
    /// faded and the band make up the sheet, point by point and by areas, and no faded point is
    /// inside the band; the color's strips n device pixels wide just outside it, the white ones
    /// beyond, along the whole area; a lone line; scrolled away, the sheet faded whole.
    #[test]
    fn a_slanted_band() {
        use masonry::kurbo::{Point, Vec2};
        let (page, area) = (
            Rect::new(100.0, 50.0, 500.0, 350.0),
            Rect::new(40.0, 20.0, 600.0, 400.0),
        );
        // Whether a point is inside a convex polygon, on either winding.
        let inside = |polygon: &[Point], at: Point| {
            let sides = (0..polygon.len()).map(|n| {
                let (a, b) = (polygon[n], polygon[(n + 1) % polygon.len()]);
                (b - a).cross(at - a)
            });
            let sides: Vec<f64> = sides.collect();
            sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0)
        };
        for (scale, n) in [(1.0, 1.0), (1.5, 2.0), (2.0, 2.0)] {
            let width = n / scale;
            for angle in [24.0_f64, 156.0] {
                let (sin, cos) = angle.to_radians().sin_cos();
                let normal = Vec2::new(sin, cos);
                let across = |at: Point| at.to_vec2().dot(normal);
                // Every polygon's extent across the lines.
                let extent = |polygon: &Vec<Point>| {
                    let places = polygon.iter().map(|at| across(*at));
                    places.fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], v| {
                        [a.min(v), b.max(v)]
                    })
                };
                let near = |got: [f64; 2], want: [f64; 2]| {
                    (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9
                };
                for (from, to) in [
                    (Point::new(250.3, 180.7), Point::new(300.9, 240.1)),
                    (Point::new(300.9, 240.1), Point::new(250.3, 180.7)),
                    (Point::new(250.3, 180.7), Point::new(250.4, 180.7)),
                ] {
                    let at = format!("scale {scale}, {angle}, {from:?} {to:?}");
                    let parts = slant_parts(from, Some(to), angle, page, area, scale);
                    let low = across(from).min(across(to));
                    let high = across(from).max(across(to)).max(low + 1.0 / scale);
                    assert_eq!(
                        (parts.color.len(), parts.white.len()),
                        (2, 2),
                        "{at}: two strokes"
                    );
                    let strips = [
                        (&parts.color[0], [low - width, low]),
                        (&parts.color[1], [high, high + width]),
                        (&parts.white[0], [low - 2.0 * width, low - width]),
                        (&parts.white[1], [high + width, high + 2.0 * width]),
                    ];
                    for (strip, want) in strips {
                        assert!(near(extent(strip), want), "{at}: {strip:?} {want:?}");
                        for point in strip {
                            assert!(area.inflate(1e-9, 1e-9).contains(*point), "{at}");
                        }
                        // From edge to edge: the strip meets two opposite sides of the area.
                        let on = |v: f64, side: f64| (v - side).abs() < 1e-9;
                        let sides = |of: fn(&Point) -> f64| {
                            (strip.iter().map(of))
                                .fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], v| {
                                    [a.min(v), b.max(v)]
                                })
                        };
                        let (xs, ys) = (sides(|p| p.x), sides(|p| p.y));
                        let (xe, ye) = ((area.x0, area.x1), (area.y0, area.y1));
                        let across_x = on(xs[0], xe.0) && on(xs[1], xe.1);
                        let across_y = on(ys[0], ye.0) && on(ys[1], ye.1);
                        assert!(across_x || across_y, "{at}: {xs:?} {ys:?}");
                    }
                    // The band's area in the page, column by column: each a piece of a line.
                    let columns = 4000;
                    let band: f64 = (0..columns)
                        .map(|i| {
                            let dx = page.width() / f64::from(columns);
                            let x = page.x0 + (f64::from(i) + 0.5) * dx;
                            let [a, b] = [low, high].map(|v| (v - x * sin) / cos);
                            let (a, b) = (a.min(b).max(page.y0), a.max(b).min(page.y1));
                            (b - a).max(0.0) * dx
                        })
                        .sum();
                    let faded: f64 = parts.faded.iter().map(|p| polygon_area(p)).sum();
                    assert!(
                        (faded + band - page.area()).abs() < 0.1,
                        "{at}: {faded} and {band}"
                    );
                    // Point by point on a grid: faded outside the band, not inside it.
                    for i in 0..200 {
                        for j in 0..150 {
                            let point = Point::new(
                                page.x0 + (f64::from(i) + 0.37) * page.width() / 200.0,
                                page.y0 + (f64::from(j) + 0.61) * page.height() / 150.0,
                            );
                            let v = across(point);
                            let is_faded = parts.faded.iter().any(|p| inside(p, point));
                            if v > low + 1e-9 && v < high - 1e-9 {
                                assert!(!is_faded, "{at}: {point:?} in the band is faded");
                            } else if v < low - 1e-9 || v > high + 1e-9 {
                                assert!(is_faded, "{at}: {point:?} outside it is not");
                            }
                        }
                    }
                    for point in [Point::new(70.0, 30.0), Point::new(580.0, 390.0)] {
                        let is_faded = parts.faded.iter().any(|p| inside(p, point));
                        assert!(!is_faded, "{at}: the gray is faded");
                    }
                }
                let line = slant_parts(Point::new(250.3, 180.7), None, angle, page, area, scale);
                assert_eq!(
                    (line.faded.len(), line.color.len(), line.white.len()),
                    (0, 1, 2)
                );
                let at = across(Point::new(250.3, 180.7));
                let half = width / 2.0;
                assert!(near(extent(&line.color[0]), [at - half, at + half]));
                assert!(near(extent(&line.white[0]), [at - half - width, at - half]));
                assert!(near(extent(&line.white[1]), [at + half, at + half + width]));
                // Scrolled away from the band, the whole sheet is faded.
                let far = Point::new(40.0, 20.0) - normal * 1000.0;
                let far = if across(far) > across(Point::new(40.0, 400.0)) {
                    far
                } else {
                    Point::new(40.0, 400.0) - normal * 1000.0
                };
                let away = slant_parts(far, Some(far - normal * 50.0), angle, page, area, scale);
                assert_eq!(away.faded.len(), 1, "{angle}");
                assert!((polygon_area(&away.faded[0]) - page.area()).abs() < 1e-6);
                assert!(away.color.is_empty() && away.white.is_empty());
            }
        }
    }

    /// turned by 90°, a page grows at the left and the top, and the view moves so that
    /// its anchor stays: the picture of the page before keeps its very pixels, and lies under the
    /// first picture of the new page, which lies by its own.
    #[test]
    fn the_picture_of_the_page_before_stays() {
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );
        let whole = |(width, height): (u32, u32)| Region {
            x: 0,
            y: 0,
            width,
            height,
        };
        let (mark, field) = ([204, 0, 0], [0, 160, 0]);
        let mut old = ViewImage::new(
            1,
            72,
            ifpdf_view_drawing::Field::page((200, 120)),
            whole((200, 120)),
        );
        for (at, pixel) in (0u32..).zip(old.rgba.as_chunks_mut::<4>().0) {
            let (x, y) = (at % 200, at / 200);
            let marked = (20..40).contains(&x) && (30..40).contains(&y);
            let [r, g, b] = if marked { mark } else { field };
            *pixel = [r, g, b, 255];
        }
        let old = Arc::new(old);
        let mut params = TestHarnessParams::default();
        params.window_size = (500, 400).into();
        let mut harness =
            TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
        let orientation = Orientation::default().turned(1);
        // At 90° a point (x, y) of a page of the height h stands at (h - y, x).
        let before = Shown {
            document: true,
            pictures: vec![Arc::clone(&old)],
            ppi: 72,
            scale: 1.0,
            origin: [100.0, 50.0],
            orientation,
            page: Some([200.0, 120.0]),
            paper: [255; 3],
            area: (500.0, 400.0, 1.0),
            page_number: 1,
            ..Shown::default()
        };
        let mut render = |shown: &Shown| {
            harness.edit_root_widget(|mut root| Surface::set(&mut root, shown, &Texts::new()));
            harness.render()
        };
        let first = render(&before);
        // Grown by 30 points at the left and 20 at the top: the anchor (0, 0) stood at (120, 0) of the
        // turned page, and (30, 20) stands at (140 - 20, 30).
        let after = Shown {
            apart: Some((Arc::clone(&old), [0.0, 30.0])),
            origin: [100.0, 20.0],
            page: Some([230.0, 140.0]),
            ..before.clone()
        };
        let second = render(&after);
        let (mut marks, mut others) = (0, 0);
        for y in 50..250 {
            for x in 100..220 {
                let pixel = first.get_pixel(x, y);
                assert_eq!(pixel, second.get_pixel(x, y), "at ({x}, {y})");
                marks += usize::from(pixel.0[..3] == mark);
                others += usize::from(pixel.0[..3] == field);
            }
        }
        assert_eq!((marks, others), (20 * 10, 200 * 120 - 20 * 10));
        assert_eq!(second.get_pixel(160, 30).0[..3], [255; 3], "the page grown");
        let new = flat(72, (230, 140), whole((230, 140)), [0, 0, 255]);
        let third = render(&Shown {
            pictures: vec![old, new],
            ..after
        });
        for (x, y) in [(101, 21), (160, 30), (238, 248), (101, 248)] {
            assert_eq!(third.get_pixel(x, y).0[..3], [0, 0, 255], "at ({x}, {y})");
        }
    }

    /// the surface draws its pictures bottom first, each by its own ppi; a
    /// picture at another ppi than the view's by the page's sides, clipped to the paper.
    #[test]
    fn the_stack_on_the_surface() {
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );
        let (a, b, c) = ([0, 0, 255], [0, 160, 0], [255, 0, 0]);
        // A page of 801 × 601 pt at the view's 72 ppi; the ground at 4 ppi: a raster of
        // ⌈44.5⌉ × ⌈33.4⌉, each of its pixels 18 device pixels, its last column past the page.
        let (page, view_ppi, ground_ppi) = ([801.0, 601.0], 72, 4);
        let per = 72.0 / f64::from(ground_ppi);
        let raster = (801, 601);
        let ground_raster = ((page[0] / per).ceil() as u32, (page[1] / per).ceil() as u32);
        let overshoot = (f64::from(ground_raster.0) * per - page[0]).round() as u32;
        let column = per as u32;
        assert!(column >= overshoot && overshoot >= 2, "w ≥ o ≥ 2");
        let whole = |(width, height): (u32, u32)| Region {
            x: 0,
            y: 0,
            width,
            height,
        };
        let ground = flat(ground_ppi, ground_raster, whole(ground_raster), a);
        let cells = [(0, 0), (1, 0), (0, 1), (1, 1)];
        let tiles: Vec<Arc<ViewImage>> = cells
            .iter()
            .map(|&(x, y)| {
                let region = ifpdf_view_drawing::tile_region(x, y, raster);
                flat(view_ppi, raster, region, b)
            })
            .collect();
        let t = tiles[0].region;
        let origin = [100.0, 50.0];
        let mut params = TestHarnessParams::default();
        params.window_size = (1200, 750).into();
        let mut harness =
            TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
        let mut render = |pictures: Vec<Arc<ViewImage>>, orientation: Orientation| {
            let shown = Shown {
                document: true,
                pictures,
                ppi: view_ppi,
                scale: 1.0,
                origin,
                orientation,
                page: Some(page),
                paper: [255; 3],
                area: (1200.0, 750.0, 1.0),
                page_number: 1,
                ..Shown::default()
            };
            harness.edit_root_widget(|mut root| Surface::set(&mut root, &shown, &Texts::new()));
            harness.render()
        };
        let front = Orientation::default();
        let without_t: Vec<_> = [ground.clone()]
            .into_iter()
            .chain(tiles[1..].iter().cloned())
            .collect();
        let all: Vec<_> = [ground.clone()]
            .into_iter()
            .chain(tiles.iter().cloned())
            .collect();
        let first = render(without_t, front);
        let alone = render(vec![ground.clone()], front);
        let every = render(all, front);
        let bare = render(tiles.clone(), front);
        let (left, top) = (origin[0] as u32, origin[1] as u32);
        let inside_t = |x: u32, y: u32| {
            x >= left + t.x + 2
                && x < left + t.x + t.width - 2
                && y >= top + t.y + 2
                && y < top + t.y + t.height - 2
        };
        let near_t = |x: u32, y: u32| {
            x + 2 >= left + t.x
                && x < left + t.x + t.width + 2
                && y + 2 >= top + t.y
                && y < top + t.y + t.height + 2
        };
        let (right, bottom) = (left + raster.0, top + raster.1);
        for y in top + 2..bottom - 2 {
            for x in left + 2..right - 2 {
                if inside_t(x, y) {
                    assert_eq!(
                        first.get_pixel(x, y),
                        alone.get_pixel(x, y),
                        "the ground in T at ({x}, {y})"
                    );
                    assert_ne!(
                        first.get_pixel(x, y).0[..3],
                        [255, 255, 255],
                        "no paper in T"
                    );
                } else if !near_t(x, y) {
                    assert_eq!(
                        first.get_pixel(x, y),
                        every.get_pixel(x, y),
                        "the tiles at ({x}, {y})"
                    );
                }
            }
        }
        // The ground's last column overshoots the page's right edge: clipped to the paper.
        for y in top + 2..bottom - 2 {
            for x in right..right + overshoot {
                assert_eq!(
                    every.get_pixel(x, y),
                    bare.get_pixel(x, y),
                    "the strip at ({x}, {y})"
                );
            }
        }
        // Turned 180°, the ground's column 0 ends at the page's right edge.
        let mut striped = (*ground).clone();
        for (index, pixel) in striped.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if index % ground_raster.0 as usize == 0 {
                pixel.copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        let turned = render(vec![Arc::new(striped)], front.turned(2));
        let x = right - column + overshoot / 2;
        let pixel = turned.get_pixel(x, (top + bottom) / 2).0;
        let distance = |rgb: [u8; 3]| -> i32 {
            (0..3)
                .map(|i| (i32::from(pixel[i]) - i32::from(rgb[i])).abs())
                .sum()
        };
        assert!(distance(c) < distance(a), "column 0 at {x}: {pixel:?}");
    }

    /// a page with no picture yet has its substrate's color, not a white sheet that
    /// flashes: in the document area and in the Navigator.
    #[test]
    fn the_paper_has_the_substrates_color() {
        use crate::navigator::NavigatorView;
        let kraft = [196, 154, 108];
        let shown = Shown {
            document: true,
            ppi: 72,
            scale: 1.0,
            origin: [50.0; 2],
            page: Some([400.0, 300.0]),
            paper: kraft,
            page_number: 1,
            ..Shown::default()
        };
        let frame = surface_of(&shown, (600, 400)).render();
        assert_eq!(frame.get_pixel(250, 200).0[..3], kraft);
        let drawn = ifpdf_view_commands::Navigator {
            paper: kraft,
            sides: Some([400.0, 300.0]),
            ..ifpdf_view_commands::Navigator::default()
        };
        let mut params = TestHarnessParams::default();
        params.window_size = (260, 138).into();
        let view = NewWidget::new(NavigatorView::new(drawn, "Navigator".to_string()));
        let mut harness = TestHarness::create_with(properties(), view, params);
        let frame = harness.render();
        assert_eq!(frame.get_pixel(130, 69).0[..3], kraft);
    }

    /// A page raster of `sides` at `ppi`, blue above the row `edge` and red from it down.
    fn halves(ppi: u32, sides: (u32, u32), edge: u32) -> Arc<ViewImage> {
        let whole = Region {
            x: 0,
            y: 0,
            width: sides.0,
            height: sides.1,
        };
        let mut picture = (*flat(ppi, sides, whole, [0, 0, 255])).clone();
        let below = (edge * sides.0) as usize;
        for pixel in &mut picture.rgba.as_chunks_mut::<4>().0[below..] {
            pixel.copy_from_slice(&[255, 0, 0, 255]);
        }
        Arc::new(picture)
    }

    /// Where the colors of a run of pixels go from blue to red, or back: pixels from its start, to
    /// the part a smooth scaling gives.
    fn turning(run: &[[u8; 4]]) -> f64 {
        let red = |pixel: &[u8; 4]| f64::from(pixel[0]) - f64::from(pixel[2]);
        let turns = |pair: &&[[u8; 4]; 2]| (red(&pair[0]) < 0.0) != (red(&pair[1]) < 0.0);
        let mut at = run
            .array_windows::<2>()
            .enumerate()
            .filter(|(_, p)| turns(p));
        let (Some((n, [a, b])), None) = (at.next(), at.next()) else {
            panic!("one edge in the run");
        };
        n as f64 + 0.5 + red(a).abs() / (red(a).abs() + red(b).abs())
    }

    fn sheet(sides: (u32, u32), bottom: bool) -> Option<PageSheet> {
        Some(PageSheet { sides, bottom })
    }

    /// the engine's page stands on the bottom row of a raster of a rounded height, so
    /// a picture of the ppi before a zoom lies by that row: on a page of 100 × 150.4 pt an edge
    /// 50 pt over its bottom is 402 rows from the top at 288 ppi, in the old picture as in the sharp
    /// one, however the view is turned. A page of a format's file stands on the top row: its edge
    /// 100 pt from the top is at 400 in both.
    #[test]
    fn an_old_picture_lies_as_the_sharp_one() {
        let (old, sharp) = ((100, 150), (400, 602));
        let origin = 20;
        let side = 700;
        let edge = |picture: Arc<ViewImage>, bottom: bool, turns: i8| {
            let orientation = Orientation::default().turned(turns);
            let shown = Shown {
                document: true,
                pictures: vec![picture],
                ppi: 288,
                sheet: sheet(sharp, bottom),
                scale: 4.0,
                origin: [f64::from(origin); 2],
                orientation,
                page: Some([100.0, 150.4]),
                paper: [255; 3],
                page_number: 1,
                ..Shown::default()
            };
            let frame = surface_of(&shown, (side, side)).render();
            // Along the page's height, clear of its ends.
            let run: Vec<[u8; 4]> = (origin + 10..origin + 590)
                .map(|along| match turns % 2 {
                    0 => frame.get_pixel(origin + 200, along).0,
                    _ => frame.get_pixel(along, origin + 200).0,
                })
                .collect();
            10.0 + turning(&run)
        };
        for (turns, at) in [(0, 402.0), (2, 200.0), (1, 200.0)] {
            let (before, after) = (
                edge(halves(72, old, 100), true, turns),
                edge(halves(288, sharp, 402), true, turns),
            );
            assert!((after - at).abs() < 0.01, "turned {turns}: {after}");
            assert!((before - at).abs() < 0.1, "turned {turns}: {before}");
        }
        let format = edge(halves(72, old, 100), false, 0);
        assert!((format - 400.0).abs() < 0.1, "a format's page: {format}");
    }

    /// the seam lines stand where the picture's rows do: on the same page a level seam
    /// 50 pt from its top is 198.4 below the top of the sheet of 150 rows at a scale of 4 where the
    /// engine drew the page, whose top is 0.4 pt over it, and 200 where a format's file did, each on
    /// a whole device pixel.
    #[test]
    fn a_seam_line_stands_by_the_pages_own_row() {
        const LINE: [u8; 3] = [255, 0, 255];
        let line = |bottom: bool| {
            let shown = Shown {
                document: true,
                ppi: 72,
                sheet: sheet((100, 150), bottom),
                scale: 4.0,
                origin: [20.0; 2],
                page: Some([100.0, 150.4]),
                paper: [255; 3],
                stage: Some([0.0, 0.0, 100.0, 150.4]),
                seams: Some(LINE),
                seam_places: [Vec::new(), vec![50.0]],
                page_number: 1,
                ..Shown::default()
            };
            let frame = surface_of(&shown, (700, 700)).render();
            (0..700)
                .filter(|y| frame.get_pixel(220, *y).0[..3] == LINE)
                .collect::<Vec<u32>>()
        };
        assert_eq!(line(true), [20 + 198]);
        assert_eq!(line(false), [20 + 200]);
    }

    /// the same page in the Deeper Zoom, from 72 to 576 ppi: the edge of the view's own
    /// picture is on the row of the box's, 803 from the page's top.
    #[test]
    fn the_views_picture_lies_as_the_deeper_zooms() {
        let deep = (800, 1203);
        let middle = 90;
        let edge = |own: Vec<Arc<ViewImage>>| {
            let shown = Shown {
                document: true,
                pictures: vec![halves(72, (100, 150), 100)],
                ppi: 72,
                sheet: sheet((100, 150), true),
                scale: 1.0,
                origin: [20.0; 2],
                page: Some([100.0, 150.4]),
                paper: [255; 3],
                page_number: 1,
                deeper: Some(DeeperShown {
                    ppi: 576,
                    times: 8,
                    sheet: sheet(deep, true),
                    corner: [middle - 400, middle - 803],
                    aim: [middle as f64 + 0.5; 2],
                    at: [70.0, 120.0],
                    pointer: None,
                    line: None,
                    units: Units::Millimeters,
                    reticle: Reticle::Crosshair,
                    pictures: own,
                }),
                ..Shown::default()
            };
            let mut harness = surface_of(&shown, (600, 600));
            harness.edit_root_widget(|mut root| {
                root.widget.bare = true;
                root.ctx.request_render();
            });
            let frame = harness.render();
            let (_, corner) = harness.root_widget().inner().lens.expect("the box stands");
            let (x, y) = (corner.x as u32 + middle as u32, corner.y as u32);
            let run: Vec<[u8; 4]> = (20..160).map(|row| frame.get_pixel(x, y + row).0).collect();
            20.0 + turning(&run) - middle as f64
        };
        let own = edge(vec![halves(576, deep, 803)]);
        assert!(own.abs() < 0.01, "the box's own picture: {own}");
        let stretched = edge(Vec::new());
        assert!(stretched.abs() < 0.1, "the view's picture: {stretched}");
    }








    #[test]
    fn the_boxes_on_a_turned_load() {
        use ifpdf_view_drawing::{PageBoxes, ShownBox, ShownRect};
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );
        let page = [595.3, 841.9];
        let (view_ppi, top_ppi) = (150_u32, 101_u32);
        let per = f64::from(top_ppi) / 72.0;
        let raster_at = |ppi: u32| page.map(|side| (side * f64::from(ppi) / 72.0).ceil() as u32);
        let ([w, h], [sheet_w, sheet_h]) = (raster_at(top_ppi), raster_at(view_ppi));
        let (raster, present) = ((w, h), (sheet_w, sheet_h));
        let column = 800_u32;
        let edge = (f64::from(column) + 0.5) / per;
        let whole = |(width, height): (u32, u32)| Region {
            x: 0,
            y: 0,
            width,
            height,
        };
        let plain = flat(top_ppi, raster, whole(raster), [255, 255, 255]);
        let sharp = flat(view_ppi, present, whole(present), [255, 255, 255]);
        let mut marked = (*plain).clone();
        for (index, pixel) in marked.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if index % raster.0 as usize == column as usize {
                pixel.copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        let rect = |declared: bool, [left, top, right, bottom]: [f64; 4]| ShownBox {
            rect: ShownRect {
                left,
                top,
                right,
                bottom,
            },
            declared,
        };
        let media = rect(false, [0.0, 0.0, page[0], page[1]]);
        let boxes = PageBoxes {
            media,
            crop: media,
            bleed: media,
            trim: rect(true, [20.0, 20.0, edge, 820.0]),
            art: media,
            shown: media.rect,
            rotate: 0,
            user_unit: 1.0,
            device: [1.0, 0.0, 0.0, -1.0, 0.0, page[1]],
        };
        let (origin, scale, size) = ([20.0, 20.0], f64::from(view_ppi) / 72.0, (1800, 1300));
        let turned = Orientation::default().turned(-1);
        let mut params = TestHarnessParams::default();
        params.window_size = size.into();
        let mut harness =
            TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
        let mut render = |picture: Arc<ViewImage>, boxes: Option<PageBoxes>| {
            let shown = Shown {
                document: true,
                pictures: vec![picture],
                ppi: view_ppi,
                sheet: sheet(present, true),
                scale,
                origin,
                orientation: turned,
                page: Some(page),
                paper: [255; 3],
                area: (f64::from(size.0), f64::from(size.1), 1.0),
                page_number: 1,
                boxes,
                ..Shown::default()
            };
            harness.edit_root_widget(|mut root| Surface::set(&mut root, &shown, &Texts::new()));
            harness.render()
        };
        let mark = render(Arc::new(marked), None);
        let stroked = render(plain, Some(boxes));
        let settled = render(sharp, Some(boxes));
        // The edge's line on the surface, and the darkness-weighted center across it near the
        // middle of the page (the trim's dashes run along it, so 120 pixels along hold both).
        let map = Placement::new(origin, scale, turned, [0.0, 0.0], 1.0).page(page);
        let (a, b) = (
            map * super::Point::new(edge, 300.0),
            map * super::Point::new(edge, 540.0),
        );
        let across_x = (b.x - a.x).abs() < (b.y - a.y).abs();
        let middle = a.midpoint(b);
        let center = |pixel_at: &dyn Fn(u32, u32) -> [u8; 4]| {
            let (mut sum, mut weight) = (0.0, 0.0);
            for along in -60..60 {
                for off in -12..=12 {
                    let (x, y) = if across_x {
                        (middle.x as i64 + off, middle.y as i64 + along)
                    } else {
                        (middle.x as i64 + along, middle.y as i64 + off)
                    };
                    let pixel = pixel_at(x as u32, y as u32);
                    let w = 765.0 - pixel[..3].iter().map(|c| f64::from(*c)).sum::<f64>();
                    let at = if across_x { x } else { y } as f64 + 0.5;
                    sum += w * at;
                    weight += w;
                }
            }
            assert!(weight > 0.0, "a line near the edge");
            sum / weight
        };
        let marked_at = center(&|x, y| mark.get_pixel(x, y).0);
        let stroked_at = center(&|x, y| stroked.get_pixel(x, y).0);
        assert!(
            (marked_at - stroked_at).abs() <= 0.5,
            "the trim's edge at {stroked_at}, the picture's column at {marked_at}"
        );
        let settled_at = center(&|x, y| settled.get_pixel(x, y).0);
        assert!(
            (settled_at - stroked_at).abs() < 1e-9,
            "the trim's edge at {settled_at} on the sharp picture, at {stroked_at} before it"
        );
    }

    /// A page of 400 × 600 points at 1 pixel a point from `origin`, its media and trim boxes
    /// declared, the trim 20 inside; a bleed box not declared, 60 inside.
    fn framed(origin: [f64; 2]) -> Shown {
        use ifpdf_view_drawing::{PageBoxes, ShownBox, ShownRect};
        let inset = |declared: bool, by: f64| ShownBox {
            rect: ShownRect {
                left: by,
                top: by,
                right: 400.0 - by,
                bottom: 600.0 - by,
            },
            declared,
        };
        let media = inset(true, 0.0);
        Shown {
            document: true,
            ppi: 72,
            scale: 1.0,
            origin,
            page: Some([400.0, 600.0]),
            paper: [255; 3],
            page_number: 1,
            boxes: Some(PageBoxes {
                media,
                crop: inset(false, 0.0),
                bleed: inset(false, 60.0),
                trim: inset(true, 20.0),
                art: inset(false, 0.0),
                shown: inset(false, 0.0).rect,
                rotate: 0,
                user_unit: 1.0,
                device: [1.0, 0.0, 0.0, -1.0, 0.0, 600.0],
            }),
            ..Shown::default()
        }
    }

    /// The surface alone in a window of `size`, showing `shown`.
    fn surface_of(shown: &Shown, size: (u32, u32)) -> TestHarness<Surface> {
        let mut params = TestHarnessParams::default();
        params.window_size = size.into();
        let mut harness =
            TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
        show(&mut harness, shown);
        harness
    }

    fn show(harness: &mut TestHarness<Surface>, shown: &Shown) {
        show_in(harness, shown, &Texts::new());
    }

    /// The same with the words of `texts`.
    fn show_in(harness: &mut TestHarness<Surface>, shown: &Shown, texts: &Texts) {
        harness.edit_root_widget(|mut root| Surface::set(&mut root, shown, texts));
        let _ = harness.redraw();
    }

    /// The plates of the sizes painted after the pointer came to (`x`, `y`).
    fn plates_at(harness: &mut TestHarness<Surface>, x: f64, y: f64) -> Vec<Rect> {
        harness.mouse_move(super::Point::new(x, y));
        plates(harness)
    }

    fn plates(harness: &mut TestHarness<Surface>) -> Vec<Rect> {
        let _ = harness.redraw();
        let surface = harness.root_widget();
        let shown = surface.inner().sizes_shown();
        shown.iter().map(|(plate, _, _)| *plate).collect()
    }

    /// the sizes stand while the pointer is within 6 pixels of a
    /// drawn box's line, one label per drawn box; not at 8, not at the line of a box not declared,
    /// not without the frames, not with the pointer out of the area; and a held button keeps them
    /// as they are.
    #[test]
    fn the_sizes_come_at_a_frames_line() {
        let shown = framed([100.0, 50.0]);
        let mut harness = surface_of(&shown, (800, 700));
        // The media's left line stands at 100, the trim's at 120, the bleed's at 160.
        assert_eq!(
            plates_at(&mut harness, 95.0, 300.0).len(),
            2,
            "5 from a line"
        );
        assert_eq!(
            plates_at(&mut harness, 92.0, 300.0).len(),
            0,
            "8 from a line"
        );
        assert_eq!(
            plates_at(&mut harness, 160.0, 300.0).len(),
            0,
            "not declared"
        );
        assert_eq!(
            plates_at(&mut harness, 125.0, 300.0).len(),
            2,
            "5 from the trim"
        );
        assert_eq!(
            plates_at(&mut harness, 900.0, 300.0).len(),
            0,
            "out of the area"
        );

        show(
            &mut harness,
            &Shown {
                boxes: None,
                ..framed([100.0, 50.0])
            },
        );
        assert_eq!(plates_at(&mut harness, 100.0, 300.0).len(), 0, "frames off");
        show(&mut harness, &shown);

        plates_at(&mut harness, 300.0, 300.0);
        harness.mouse_button_press(Some(PointerButton::Primary));
        assert_eq!(
            plates_at(&mut harness, 100.0, 300.0).len(),
            0,
            "held: none comes"
        );
        harness.mouse_button_release(Some(PointerButton::Primary));
        assert_eq!(plates(&mut harness).len(), 2, "released at the line");
        harness.mouse_button_press(Some(PointerButton::Primary));
        assert_eq!(
            plates_at(&mut harness, 300.0, 300.0).len(),
            2,
            "held: none goes"
        );
        harness.mouse_button_release(Some(PointerButton::Primary));
        assert_eq!(plates(&mut harness).len(), 0, "released away");
    }

    /// the row stands 6 inside the bottom left of the outermost frame as the
    /// screen shows the page, or 6 inside the area where that corner is out of it; too wide a row
    /// goes on in a line above.
    #[test]
    fn the_sizes_stand_inside_the_frame_and_the_area() {
        // The first label's left and bottom, the pointer brought to (x, y) on a line.
        let corner = |shown: &Shown, x: f64, y: f64| {
            let mut harness = surface_of(shown, (800, 700));
            let plates = plates_at(&mut harness, x, y);
            (plates[0].x0, plates[0].y1)
        };
        // The whole page seen: its left at 100, its bottom at 650.
        assert_eq!(corner(&framed([100.0, 50.0]), 100.0, 300.0), (106.0, 644.0));
        // The bottom out of the area, 700 high.
        assert_eq!(
            corner(&framed([100.0, 400.0]), 100.0, 500.0),
            (106.0, 694.0)
        );
        // The left out of the area: its right line at 200.
        assert_eq!(corner(&framed([-200.0, 50.0]), 200.0, 300.0), (6.0, 644.0));
        // A quarter turn: 600 wide and 400 high on the screen.
        let turned = Shown {
            orientation: Orientation::default().turned(1),
            ..framed([100.0, 50.0])
        };
        assert_eq!(corner(&turned, 100.0, 300.0), (106.0, 444.0));

        // A window narrower than the two labels.
        let mut harness = surface_of(&framed([10.0, 50.0]), (300, 700));
        let plates = plates_at(&mut harness, 10.0, 300.0);
        let [first, second] = plates[..] else {
            panic!("two labels: {plates:?}");
        };
        assert_eq!(first.y1, 644.0);
        assert_eq!((second.x0, second.y1), (first.x0, first.y0 - 4.0), "above");
        for plate in plates {
            assert!(
                plate.x0 >= 6.0 && plate.x1 <= 294.0,
                "{plate:?} in the area"
            );
        }
    }

    /// The pieces' test: one settled view drawn by its
    /// pieces and as the whole image on the same renderer, a picture of a need's region (its left
    /// side on a half cell, as `view::asked` snaps it, and left of the area as a margin is) over
    /// 3 × 2 cells, its pixels alternating
    /// in every channel so that a neighbor's pixel shows. At a whole level (the raster's pixels on
    /// device pixels) the two are byte-identical; at a fractional level (fit, where 72 · level is
    /// not whole) the renderer samples each run in f32 from its start, and every channel stays
    /// within 2 levels.
    #[test]
    fn pieces_draw_the_whole_image() {
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );


        let side = ifpdf_view_drawing::TILE_SIDE;
        let raster = (1300 * side / 512, 700 * side / 512);
        let region = Region {
            x: side / 2,
            y: 0,
            width: raster.0 - side / 2,
            height: raster.1,
        };
        assert_eq!(
            ifpdf_view_drawing::tile_cells(region, raster).map(|c| c.len()),
            Ok(6),
            "3 × 2 cells"
        );
        let mut picture = ViewImage::new(1, 0, ifpdf_view_drawing::Field::page(raster), region);
        for (index, pixel) in picture.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = region.x as usize + index % region.width as usize;
            let y = index / region.width as usize;
            let on = |v: usize| if v.is_multiple_of(2) { 0 } else { 255 };
            pixel.copy_from_slice(&[on(x), on(y), on(x + y), 255]);
        }
        let mut params = TestHarnessParams::default();
        params.window_size = (1200, 750).into();
        let mut harness =
            TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
        let mut render = |ppi: u32, scale: f64, whole: bool| {
            let shown = Shown {
                document: true,
                pictures: vec![Arc::new({
                    let mut picture = picture.clone();
                    picture.ppi = ppi;
                    picture
                })],
                ppi,
                scale,
                origin: [-300.0, 20.0],
                page: Some([
                    f64::from(raster.0) * 72.0 / f64::from(ppi),
                    f64::from(raster.1) * 72.0 / f64::from(ppi),
                ]),
                area: (1200.0, 750.0, 1.0),
                page_number: 1,
                ..Shown::default()
            };
            harness.edit_root_widget(|mut root| {
                root.widget.whole = whole;
                Surface::set(&mut root, &shown, &Texts::new());
            });
            harness.render()
        };
        // A whole level: 72 ppi at 1 logical pixel a point, display scale 1.
        let (pieces, whole) = (render(72, 1.0, false), render(72, 1.0, true));
        assert!(
            pieces.pixels().zip(whole.pixels()).all(|(a, b)| a == b),
            "byte-identical at a whole level"
        );
        // A fractional level, as a fit: 72 × 0.7125 = 51.3, drawn at 51 ppi.
        let (pieces, whole) = (render(51, 0.7125, false), render(51, 0.7125, true));
        let most = pieces
            .pixels()
            .zip(whole.pixels())
            .flat_map(|(a, b)| (0..4).map(move |i| a.0[i].abs_diff(b.0[i])))
            .max();
        assert!(
            most <= Some(2),
            "within 2 levels at a fractional level: {most:?}"
        );
    }

    /// fresh pieces. A picture of 4 × 2 visible pieces: the first frame draws 8,
    /// all fresh, with 8 × 4 × `SLOT`² bytes; the same frame again none fresh; a pan that takes
    /// the first two columns (4 pieces) out of the area, and the pan back: the frame bringing
    /// them back has 4 fresh.
    #[test]
    fn fresh_pieces_are_those_not_drawn_in_the_previous_frame() {
        use super::{PIECE_BYTES, SLOT};
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );
        assert_eq!(PIECE_BYTES, 4 * u64::from(SLOT) * u64::from(SLOT));
        let raster: (u32, u32) = (1024, 512);
        let mut params = TestHarnessParams::default();
        params.window_size = (1600, 750).into();
        let mut harness =
            TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
        let whole = Region {
            x: 0,
            y: 0,
            width: raster.0,
            height: raster.1,
        };
        let pictures = vec![flat(72, raster, whole, [255, 0, 0])];
        let mut frame = |origin: [f64; 2]| {
            let shown = Shown {
                document: true,
                pictures: pictures.clone(),
                ppi: 72,
                scale: 1.0,
                origin,
                page: Some([f64::from(raster.0), f64::from(raster.1)]),
                paper: [255; 3],
                area: (1600.0, 750.0, 1.0),
                page_number: 1,
                ..Shown::default()
            };
            harness.edit_root_widget(|mut root| {
                Surface::set(&mut root, &shown, &Texts::new());
                root.ctx.request_render();
            });
            let _ = harness.render();
            harness.edit_root_widget(|root| {
                root.widget
                    .cell
                    .lock()
                    .expect("the cell")
                    .paint
                    .take()
                    .expect("the surface painted")
            })
        };
        let first = frame([0.0, 0.0]);
        assert_eq!((first.pieces, first.fresh), (8, 8), "{first:?}");
        assert_eq!(first.fresh_bytes, 8 * PIECE_BYTES);
        let again = frame([0.0, 0.0]);
        assert_eq!((again.pieces, again.fresh), (8, 0), "{again:?}");
        let out = frame([-600.0, 0.0]);
        assert_eq!((out.pieces, out.culled, out.fresh), (4, 4, 0), "{out:?}");
        let back = frame([0.0, 0.0]);
        assert_eq!((back.pieces, back.fresh), (8, 4), "{back:?}");
        assert_eq!(back.fresh_bytes, 4 * PIECE_BYTES);
    }

    /// only what shows is drawn. A stack of a ground, an old image and a partial
    /// over the left of the area (3 × 3 cells), at a whole level and at a fractional one where
    /// the raster's bottom edge falls between device pixels: the frame is the one drawn with
    /// every piece, byte for byte; no drawn piece of the old image lies wholly under the
    /// partial's area shrunk by 1 device pixel or outside the area with its margin. A pan draws
    /// the pieces it brings in, with no new cut. At the whole level a cell's edge falls one
    /// pixel inside the area's right side (the origin 63 + 6 · 256 = 1599).
    #[test]
    fn only_what_shows_is_drawn() {
        use ifpdf_view_drawing::{TILE_SIDE, tile_region};
        use masonry::kurbo::Rect;
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );
        let raster: (u32, u32) = (1900, 700);
        let area = Rect::new(0.0, 0.0, 1600.0, 750.0);
        let mut params = TestHarnessParams::default();
        params.window_size = (1600, 750).into();
        let mut harness =
            TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
        for (ppi, scale) in [(72, 1.0), (51, 0.7125)] {
            let ground_ppi = ppi / 3;
            let whole = |raster: (u32, u32)| Region {
                x: 0,
                y: 0,
                width: raster.0,
                height: raster.1,
            };
            let ground_raster = (raster.0.div_ceil(3), raster.1.div_ceil(3));
            let mut pictures = vec![
                flat(ground_ppi, ground_raster, whole(ground_raster), [0, 0, 255]),
                flat(ppi, raster, whole(raster), [255, 0, 0]),
            ];
            for row in 0..3 {
                for column in 0..3 {
                    let cell = tile_region(column, row, raster);
                    pictures.push(flat(ppi, raster, cell, [0, 255, 0]));
                }
            }
            let mut render = |origin: [f64; 2], every: bool| {
                let shown = Shown {
                    document: true,
                    pictures: pictures.clone(),
                    ppi,
                    scale,
                    origin,
                    page: Some([
                        f64::from(raster.0) * 72.0 / f64::from(ppi),
                        f64::from(raster.1) * 72.0 / f64::from(ppi),
                    ]),
                    area: (1600.0, 750.0, 1.0),
                    page_number: 1,
                    ..Shown::default()
                };
                harness.edit_root_widget(|mut root| {
                    root.widget.every = every;
                    Surface::set(&mut root, &shown, &Texts::new());
                    root.ctx.request_render();
                });
                let frame = harness.render();
                let (drawn, cuts) =
                    harness.edit_root_widget(|root| (root.widget.drawn.clone(), root.widget.cuts));
                (frame, drawn, cuts)
            };
            let at = format!("ppi {ppi}");
            let (every, _, _) = render([63.0, 20.0], true);
            let (frame, drawn, cuts) = render([63.0, 20.0], false);
            assert!(
                frame.pixels().zip(every.pixels()).all(|(a, b)| a == b),
                "{at}: the frame of every piece"
            );
            let partial = drawn[2..]
                .iter()
                .flatten()
                .map(|(_, rect)| *rect)
                .reduce(|a, b| a.union(b))
                .expect("the partial is drawn");
            let shrunk = partial.inflate(-1.0, -1.0);
            let shows = area.inflate(8.0, 8.0);
            for (own, rect) in &drawn[1] {
                assert!(
                    !(rect.x0 >= shrunk.x0
                        && rect.y0 >= shrunk.y0
                        && rect.x1 <= shrunk.x1
                        && rect.y1 <= shrunk.y1),
                    "{at}: {own:?} lies under the partial"
                );
                assert!(
                    rect.x0 < shows.x1 && rect.x1 > shows.x0 && rect.y0 < shows.y1,
                    "{at}: {own:?} lies outside the area"
                );
            }
            // A pan by 363 pixels brings column 7 of the old image in.
            let last = |drawn: &[Vec<(Region, Rect)>]| {
                drawn[1].iter().any(|(own, _)| own.x == 7 * TILE_SIDE)
            };
            assert!(!last(&drawn), "{at}: column 7 lies outside before the pan");
            let (_, drawn, after) = render([-300.0, 20.0], false);
            assert!(last(&drawn), "{at}: the pan draws column 7");
            assert_eq!(after, cuts, "{at}: with no new cut");
        }
    }

    /// the tool's box lies inside the surface and covers none of the points:
    /// by the last one, at a corner when every place there covers another point; by an area that
    /// fills the surface or a target outside it, inside; larger than the surface, at its top left.
    #[test]
    fn the_tools_box_finds_its_place() {
        use super::{meets, popup_place};
        use masonry::kurbo::{Point, Rect, Size};
        let area = Rect::new(0.0, 0.0, 880.0, 626.0);
        let about = |x: f64, y: f64| Rect::new(x - 22.0, y - 22.0, x + 22.0, y + 22.0);
        let placed = |target: Rect, clear: &[Rect], size: Size| {
            let place = Rect::from_origin_size(popup_place(target, clear, size, area), size);
            assert!(
                place.x0 >= 0.0 && place.y0 >= 0.0 && place.x1 <= 880.0 && place.y1 <= 626.0,
                "{target:?}: {place:?} inside"
            );
            place
        };
        let size = Size::new(212.0, 300.0);
        for (column, row) in (0..81).map(|i| (f64::from(i % 9), f64::from(i / 9))) {
            let point = about(880.0 * column / 8.0, 626.0 * row / 8.0);
            let place = placed(point, &[point], size);
            assert!(!meets(place, point), "{point:?}: {place:?} off the point");
        }

        // A point in the way of each of the four places by the last one, at the middle.
        let last = about(440.0, 313.0);
        let others = [
            (560.0, 380.0),
            (320.0, 380.0),
            (560.0, 246.0),
            (320.0, 246.0),
        ];
        let mut clear: Vec<Rect> = others.iter().map(|(x, y)| about(*x, *y)).collect();
        clear.push(last);
        let size = Size::new(212.0, 100.0);
        let place = placed(last, &clear, size);
        assert!(clear.iter().all(|clear| !meets(place, *clear)), "{place:?}");
        assert_eq!(place.origin(), Point::new(880.0 - 212.0 - 8.0, 8.0));

        let whole = Rect::new(-6.0, -6.0, 886.0, 632.0);
        placed(whole, &[whole], size);
        let outside = about(2000.0, -500.0);
        placed(outside, &[outside], size);
        let large = popup_place(last, &clear, Size::new(900.0, 700.0), area);
        assert_eq!(large, Point::ZERO);

        // under what lies over the page, 40 down, every place is; a box higher than
        // what is left stands at that line.
        let free = Rect::new(0.0, 40.0, 880.0, 626.0);
        let size = Size::new(212.0, 300.0);
        for (column, row) in (0..81).map(|i| (f64::from(i % 9), f64::from(i / 9))) {
            let point = about(880.0 * column / 8.0, 626.0 * row / 8.0);
            for clear in [&[point][..], &[]] {
                let place = Rect::from_origin_size(popup_place(point, clear, size, free), size);
                assert_eq!(
                    free.union(place),
                    free,
                    "{point:?}: {place:?} in the free area"
                );
            }
        }
        let large = popup_place(last, &clear, Size::new(212.0, 600.0), free);
        assert_eq!(large, Point::new(0.0, 40.0));
    }

    /// the deeper zoom's box lies inside the area, clear of the point, the pointer,
    /// the label and the pop-up; keeps its side along a path there and back; is not shown where no
    /// place is clear of the point; and covers least where none is clear of a pop-up.
    #[test]
    fn the_place_of_the_box() {
        use super::{LENS, LENS_CLEAR, beside_place, deeper_place};
        use masonry::kurbo::{Point, Rect, Size};
        let area = Size::new(880.0, 626.0);
        let apart = |center: Point, rect: Rect| {
            let nearest = Point::new(
                center.x.clamp(rect.x0, rect.x1),
                center.y.clamp(rect.y0, rect.y1),
            );
            center.distance(nearest) - LENS
        };
        for (column, row) in (0..17 * 13).map(|i| (f64::from(i % 17), f64::from(i / 17))) {
            let aim = Point::new(880.0 * column / 16.0, 626.0 * row / 12.0);
            let pointer = aim + (9.0, -24.0);
            let size = Size::new(180.0, 60.0);
            let label = beside_place([aim.x, aim.y], [1.0, 1.0], size, area);
            let label = Rect::from_origin_size(label, size);
            let popup = Rect::new(660.0, 8.0, 872.0, 308.0);
            let (_, at) = deeper_place(aim, Some(pointer), &[label, popup], None, area)
                .expect("the area has room");
            let edges = [at.x, at.y, area.width - at.x, area.height - at.y];
            assert!(edges.iter().all(|edge| *edge >= LENS), "{aim:?}: {at:?}");
            for target in [aim, pointer] {
                let apart = at.distance(target) - LENS;
                assert!(apart >= LENS_CLEAR, "{aim:?}: {at:?} by {target:?}");
            }
            for rect in [label, popup] {
                assert!(apart(at, rect) >= 0.0, "{aim:?}: {at:?} over {rect:?}");
            }
        }

        // There through the middle and back, then down: one side until it no longer fits, then the
        // one taken there, the whole way back too.
        let mut kept = None;
        let mut walk = |from: (f64, f64), to: (f64, f64)| -> Vec<(i8, i8)> {
            let mut sides = Vec::new();
            for step in 0..=200 {
                let part = f64::from(step) / 200.0;
                let aim = Point::from(from).lerp(to.into(), part);
                let (side, at) = deeper_place(aim, None, &[], kept, area).expect("room");
                kept = Some(side);
                let side = ((at.x - aim.x).signum() as i8, (at.y - aim.y).signum() as i8);
                if sides.last() != Some(&side) {
                    sides.push(side);
                }
            }
            sides
        };
        assert_eq!(walk((200.0, 200.0), (860.0, 200.0)), [(1, 1), (-1, 1)]);
        assert_eq!(walk((860.0, 200.0), (200.0, 200.0)), [(-1, 1)]);
        assert_eq!(walk((200.0, 200.0), (200.0, 610.0)), [(-1, 1), (1, -1)]);
        assert_eq!(walk((200.0, 610.0), (200.0, 200.0)), [(1, -1)]);

        let small = Size::new(300.0, 300.0);
        let at = |aim: (f64, f64)| deeper_place(aim.into(), None, &[], None, small);
        assert_eq!(at((150.0, 150.0)), None, "nowhere clear of the middle");
        assert!(at((20.0, 20.0)).is_some(), "by its corner");

        // A pop-up over all of the area but its bottom: the least of it, counted by pixels.
        let area = Size::new(400.0, 400.0);
        let aim = Point::new(200.0, 200.0);
        let popup = Rect::new(0.0, 0.0, 400.0, 230.0);
        let under = |at: Point| {
            let pixels = (0..400 * 230).map(|i| (f64::from(i % 400), f64::from(i / 400)));
            let pixels = pixels.map(|(x, y)| Point::new(x + 0.5, y + 0.5));
            pixels.filter(|pixel| pixel.distance(at) < LENS).count()
        };
        let (_, at) = deeper_place(aim, None, &[popup], None, area).expect("room");
        assert!(
            at.distance(aim) >= LENS + LENS_CLEAR,
            "{at:?} over the point"
        );
        let sides = [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];
        let beside = sides.map(|(x, y)| aim + (x * super::LENS_OFF, y * super::LENS_OFF));
        let least = beside.into_iter().map(under).min().expect("four sides");
        assert!(under(at) <= least, "{at:?}: {} over {least}", under(at));
    }






    #[test]
    fn the_box_beside_stays_inside() {
        use super::beside_place;
        use masonry::kurbo::{Point, Rect, Size};
        let area = Size::new(800.0, 600.0);
        let size = Size::new(280.0, 200.0);
        for pointer in [[5.0, 5.0], [795.0, 5.0], [5.0, 595.0], [795.0, 595.0]] {
            let at = beside_place(pointer, [1.0, 1.0], size, area);
            let rect = Rect::from_origin_size(at, size);
            assert!(
                rect.x0 >= 0.0 && rect.y0 >= 0.0 && rect.x1 <= area.width && rect.y1 <= area.height,
                "{pointer:?}: {rect:?} inside"
            );
            assert!(
                !rect.contains(Point::new(pointer[0], pointer[1])),
                "{pointer:?}: {rect:?} off the pointer"
            );
        }
    }

    #[test]
    fn origin_on_whole_device_pixels() {
        let place = 0.5;
        for display in [1.25, 1.5] {
            for origin in [10.1, 10.2] {
                let placement = Placement::new(
                    [origin, origin],
                    1.0,
                    Orientation::default(),
                    [place, place],
                    display,
                );
                let unrounded = (place + origin) * display;
                for rounded in placement.origin.map(|x| (place + x) * display) {
                    assert!(
                        (rounded - rounded.round()).abs() < 1e-9,
                        "display {display}, origin {origin}: {rounded} is not whole"
                    );
                    assert!(
                        (rounded - unrounded).abs() <= 0.5,
                        "display {display}, origin {origin}: {rounded} against {unrounded}"
                    );
                }
            }
        }
    }

    /// the selection's strokes lie on whole device pixels at scales 1, 1.5 and 2
    /// (n = 1, 2, 2), the blue n device pixels wide, the rounded rectangle within one device
    /// pixel of the given one.
    #[test]
    fn crisp_rect_on_whole_pixels() {
        let rect = masonry::kurbo::Rect::new(10.3, 20.7, 200.6, 120.2);
        for (scale, n) in [(1.0_f64, 1.0_f64), (1.5, 2.0), (2.0, 2.0)] {
            let (line, width) = super::crisp_rect(rect, scale);
            assert!((width * scale - n).abs() < 1e-9, "scale {scale}: {width}");
            let whole = |v: f64| ((v * scale) - (v * scale).round()).abs() < 1e-9;
            for half in [width / 2.0, 3.0 * width / 2.0] {
                // kurbo's `inset` by a positive number grows the rectangle.
                for edge in [line.inflate(half, half), line.inset(-half)] {
                    for v in [edge.x0, edge.y0, edge.x1, edge.y1] {
                        assert!(whole(v), "scale {scale}: an edge at {v}");
                    }
                }
            }
            let rounded = line.inflate(width / 2.0, width / 2.0);
            let sides = [
                (rounded.x0, rect.x0),
                (rounded.y0, rect.y0),
                (rounded.x1, rect.x1),
                (rounded.y1, rect.y1),
            ];
            for (got, given) in sides {
                assert!(
                    (got - given).abs() * scale <= 1.0,
                    "scale {scale}: {got} for {given}"
                );
            }
        }
    }

    /// A frame with a side of nothing, of less than the stroke or of the stroke alone is never
    /// inverted, lies on whole device pixels and is at least the stroke thick.
    #[test]
    fn crisp_rect_of_a_flat_rectangle() {
        for scale in [1.0_f64, 1.25, 1.5, 2.0, 3.0] {
            let n = scale.round();
            let sides = [0.0, 0.3 * n / scale, n / scale, 200.0];
            for at in [0.0, 10.3, 20.7, 100.5, 1234.567] {
                for (width, height) in sides.iter().flat_map(|w| sides.map(|h| (*w, h))) {
                    let rect =
                        masonry::kurbo::Rect::new(at, at + 0.4, at + width, at + 0.4 + height);
                    let (line, stroke) = super::crisp_rect(rect, scale);
                    let what = format!("scale {scale}, {rect:?}: {line:?}");
                    assert!(line.x0 <= line.x1 && line.y0 <= line.y1, "{what}");
                    let outer = line.inflate(stroke / 2.0, stroke / 2.0);
                    for v in [outer.x0, outer.y0, outer.x1, outer.y1] {
                        assert!((v * scale - (v * scale).round()).abs() < 1e-9, "{what}");
                    }
                    for side in [outer.width(), outer.height()] {
                        assert!(side * scale >= n - 1e-9, "{what}");
                    }
                    // A side of nothing: the centerline is a line there.
                    assert!(width != 0.0 || line.x0 == line.x1, "{what}");
                    assert!(height != 0.0 || line.y0 == line.y1, "{what}");
                }
            }
        }
    }



    fn marked(window: (u32, u32)) -> (TestHarness<Surface>, Shown) {
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );
        let mut params = TestHarnessParams::default();
        params.window_size = window.into();
        let harness =
            TestHarness::create_with(properties(), NewWidget::new(Surface::default()), params);
        let shown = Shown {
            document: true,
            ppi: 72,
            scale: 1.7,
            origin: [50.0, -100.0],
            orientation: Orientation::default().turned(1),
            page: Some([400.0, 300.0]),
            paper: [255; 3],
            area: (f64::from(window.0), f64::from(window.1), 1.0),
            page_number: 1,
            device: Some([1.0, 0.0, 0.0, -1.0, 0.0, 300.0]),
            ..Shown::default()
        };
        (harness, shown)
    }

    /// The marks of `segments` on page 1 in `style`: one `Lines`, and a `Line` for each.
    fn both_ways(segments: &[[[f64; 2]; 2]], style: Style) -> [Vec<Mark>; 2] {
        let mark = |shape| Mark {
            space: Space::Page(1),
            shape,
            style,
        };
        let one = Shape::Lines(Lines::new(segments.to_vec()));
        let each = segments.iter().map(|&[a, b]| mark(Shape::Line(a, b)));
        [vec![mark(one)], each.collect()]
    }

    /// segments apart, aslant, from a part of a dash to past the window, give
    /// the same picture as one `Lines` and as `Line`s, solid and dashed.
    #[test]
    fn lines_look_as_their_segments_do() {
        let (mut harness, shown) = marked((600, 400));
        let mut render = |overlay: Vec<Mark>| {
            let shown = Shown {
                overlay,
                ..shown.clone()
            };
            harness.edit_root_widget(|mut root| Surface::set(&mut root, &shown, &Texts::new()));
            harness.render()
        };
        let bare = render(Vec::new());
        let lengths = [0.4, 2.0, 7.3, 60.0, 150.0, 900.0];
        let (sin, cos) = 0.3_f64.sin_cos();
        let segments: Vec<_> = (0_u32..)
            .zip(lengths)
            .map(|(n, length)| {
                let (x, y) = (100.0, 20.0 + 25.0 * f64::from(n));
                [[x, y], [x + length * cos, y + length * sin]]
            })
            .collect();
        for style in [Style::Measure, Style::Dashed([204, 0, 0])] {
            let [one, each] = both_ways(&segments, style).map(&mut render);
            assert!(one != bare, "{style:?}: drawn");
            assert!(one == each, "{style:?}: one mark as many");
        }
    }

    /// a dashed frame is cut to the area before it is dashed. One of 10^7 points around
    /// the page gives lines inside the area and its margin alone; one whose lower side crosses the
    /// area has there the dashes the whole outline has. Defect: a frame dashed before it is cut,
    /// which takes seconds a picture and all the memory; a dash begun anew at the area's edge,
    /// which would crawl as the page moves.
    #[test]
    fn a_dashed_frame_is_cut_before_it_is_dashed() {
        use super::{FRAME_DASHES, Framed, MARGIN, closed, corners, frame_dashes, mark_frames};
        use masonry::kurbo::{Affine, BezPath, Line, PathSeg, Shape as _, dash, segments};
        let area = Rect::new(0.0, 0.0, 400.0, 300.0);
        // The page of 100 by 100 points at scale 1 in the middle of the area.
        let map = Affine::translate((150.0, 100.0));
        let outline = |[left, bottom, right, top]: [f64; 4]| {
            let mark = Mark {
                space: Space::Page(1),
                shape: Shape::Frame {
                    corners: [[left, bottom], [right, bottom], [right, top], [left, top]],
                    strong: false,
                },
                style: Style::Dashed([214, 107, 0]),
            };
            let device = Some([1.0, 0.0, 0.0, -1.0, 0.0, 100.0]);
            let frames = mark_frames(&[mark], 1, device, Some(map), (area, 1.0));
            let [(Framed::Upright(rect), width, _, true)] = frames[..] else {
                panic!("one dashed frame: {frames:?}");
            };
            (corners(rect.inflate(width / 2.0, width / 2.0)), width)
        };
        let far = 1e7;
        for bounds in [[-far, -far, far, far], [-far, 50.0, far, far]] {
            let (corners, width) = outline(bounds);
            let near = area.inflate(MARGIN + 1.0, MARGIN + 1.0);
            for (path, _) in frame_dashes(corners, width, area) {
                assert!(near.union(path.bounding_box()) == near, "{path:?}");
            }
        }

        let dashes = |path: &BezPath, phase: f64| {
            let mut lines: Vec<Line> = Vec::new();
            for segment in segments(dash(path.elements().iter().copied(), phase, &FRAME_DASHES)) {
                if let PathSeg::Line(line) = segment {
                    lines.push(line);
                }
            }
            lines.retain(|line| area.contains(line.p0) && area.contains(line.p1));
            lines
        };
        let (corners, width) = outline([-1003.0, 50.0, 1004.0, 1005.0]);
        let whole = dashes(&closed(corners), 0.0);
        let cut: Vec<Line> = (frame_dashes(corners, width, area).iter())
            .flat_map(|(path, stroke)| dashes(path, stroke.dash_offset))
            .collect();
        assert_eq!(whole.len(), cut.len());
        assert!(whole.len() > 50, "the side crosses the area: {whole:?}");
        for (a, b) in whole.iter().zip(&cut) {
            let apart = a.p0.distance(b.p0).max(a.p1.distance(b.p1));
            assert!(apart < 1e-6, "{a:?} and {b:?}");
        }
    }

    /// a copy's offset is in shown points. On a page turned by `/Rotate 90`, whose shown
    /// x is the user space's y, a frame in the space of a copy 30 across and 7 down is drawn as the
    /// frame of the page whose corners go by that, 7 along the user space's x and 30 along its y.
    #[test]
    fn a_copy_of_a_frame_stands_by_its_offset() {
        use super::mark_frames;
        use masonry::kurbo::Affine;
        let area = Rect::new(0.0, 0.0, 400.0, 300.0);
        let map = Affine::translate((40.0, 20.0)) * Affine::scale(2.0);
        let device = Some([0.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
        let frames = |space: Space, [x, y]: [f64; 2]| {
            let (left, bottom, right, top) = (10.0 + x, 20.0 + y, 50.0 + x, 30.0 + y);
            let mark = Mark {
                space,
                shape: Shape::Frame {
                    corners: [[left, bottom], [right, bottom], [right, top], [left, top]],
                    strong: false,
                },
                style: Style::Color([204, 0, 0]),
            };
            let frames = mark_frames(&[mark], 1, device, Some(map), (area, 1.0));
            assert_eq!(frames.len(), 1, "in the area");
            format!("{frames:?}")
        };
        let by = [30.0, 7.0];
        let copy = frames(Space::Copy { page: 1, by }, [0.0; 2]);
        assert_eq!(copy, frames(Space::Page(1), [7.0, 30.0]));
    }

    /// the bold frame of an object as large as the area is wholly in it, its
    /// strokes and the line round them; that of an object larger than the area goes round the object,
    /// past the edges. Defect: a frame outside the window, so that a click seems to do nothing.
    #[test]
    fn the_frame_of_an_object_in_the_window_is_in_the_window() {
        use super::{Framed, mark_frames};
        use ifpdf_view_extension::Level;
        use masonry::kurbo::Affine;
        let area = Rect::new(0.0, 0.0, 400.0, 300.0);
        // The outer edge of the frame of an object, its bounds in the area's own pixels.
        let outer = |level, bounds: Rect| {
            let (x0, x1) = (bounds.x0, bounds.x1);
            let (bottom, top) = (300.0 - bounds.y1, 300.0 - bounds.y0);
            let mark = Mark {
                space: Space::Page(1),
                shape: Shape::Frame {
                    corners: [[x0, bottom], [x1, bottom], [x1, top], [x0, top]],
                    strong: true,
                },
                style: Style::Sign(level),
            };
            let device = Some([1.0, 0.0, 0.0, -1.0, 0.0, 300.0]);
            let frames = mark_frames(&[mark], 1, device, Some(Affine::IDENTITY), (area, 1.0));
            let [(Framed::Upright(rect), width, _, _)] = frames[..] else {
                panic!("one frame: {frames:?}");
            };
            rect.inflate(width + 1.0, width + 1.0)
        };
        for level in [Level::Error, Level::Warning] {
            let whole = outer(level, area);
            assert!(area.union(whole) == area, "{whole:?} in {area:?}");
            let larger = Rect::new(-50.0, -50.0, 450.0, 350.0);
            let past = outer(level, larger);
            assert!(past.union(larger) == past, "{past:?} round {larger:?}");
        }
    }

    /// the bold frame of a level has a least size on the screen, about the middle
    /// of its object, each side by itself, on a page as it stands, turned by a quarter and mirrored; at
    /// the area's edge it is whole in the area. No other frame has it. Defects: a frame of a few pixels
    /// round a small object; a long low one of no height; one half past the edge.
    #[test]
    fn the_bold_frame_of_a_small_object_has_a_least_size() {
        use super::{BOLD_LEAST, FRAME_OUT, Framed, mark_frames};
        use ifpdf_view_extension::Level;
        use masonry::kurbo::{Affine, Point, Size};
        let area = Rect::new(0.0, 0.0, 400.0, 300.0);
        // The page of 400 by 300 points as shown, at 1 pixel a point: as it stands, turned, mirrored.
        let upright = ([1.0, 0.0, 0.0, -1.0, 0.0, 300.0], Affine::IDENTITY);
        let turned = ([0.0, 1.0, 1.0, 0.0, 0.0, 0.0], Affine::IDENTITY);
        let mirrored = (upright.0, Affine::new([-1.0, 0.0, 0.0, 1.0, 400.0, 0.0]));
        let framed = |(device, map): ([f64; 6], Affine), on: Rect, (strong, style)| {
            let [a, b, c, d, e, f] = device;
            let back = (map * Affine::new([a, b, c, d, e, f])).inverse();
            let corner = |x: f64, y: f64| {
                let at = back * Point::new(x, y);
                [at.x, at.y]
            };
            let corners = [
                corner(on.x0, on.y1),
                corner(on.x1, on.y1),
                corner(on.x1, on.y0),
                corner(on.x0, on.y0),
            ];
            let mark = Mark {
                space: Space::Page(1),
                shape: Shape::Frame { corners, strong },
                style,
            };
            let frames = mark_frames(&[mark], 1, Some(device), Some(map), (area, 1.0));
            let [(Framed::Upright(rect), ..)] = frames[..] else {
                panic!("one frame: {frames:?}");
            };
            rect
        };
        let bold = (true, Style::Sign(Level::Warning));
        let least = |side: f64| (side + 2.0 * FRAME_OUT).max(BOLD_LEAST);
        for page in [upright, turned, mirrored] {
            for (width, height) in [
                (0.0, 0.0),
                (4.0, 4.0),
                (100.0, 4.0),
                (4.0, 100.0),
                (60.0, 50.0),
            ] {
                let size = Size::new(width, height);
                let on = Rect::from_center_size((120.0, 200.0), size);
                let rect = framed(page, on, bold);
                assert_eq!(rect.center(), on.center(), "{size:?}");
                let sides = Size::new(least(width), least(height));
                assert_eq!(rect.size(), sides, "{size:?}");
            }
            let edge = framed(page, Rect::new(1.0, 295.0, 5.0, 299.0), bold);
            assert!(area.contains_rect(edge), "{edge:?}");
            let sides = edge.size();
            assert!(
                sides.width >= BOLD_LEAST && sides.height >= BOLD_LEAST,
                "{edge:?}"
            );
            for other in [(false, bold.1), (true, Style::Color([255, 0, 0]))] {
                let on = Rect::new(118.0, 198.0, 122.0, 202.0);
                assert!(framed(page, on, other).size().height < BOLD_LEAST);
            }
        }
    }

    /// two segments of one `Lines` that cross on the middles of whole pixels: no pixel of either
    /// is cut by the white of the other.
    #[test]
    fn lines_that_cross_cut_no_color() {
        let (mut harness, shown) = marked((600, 400));
        let lines = Lines::new(vec![
            [[100.5, 200.5], [300.5, 200.5]],
            [[200.5, 100.5], [200.5, 300.5]],
        ]);
        let shown = Shown {
            overlay: vec![Mark {
                space: Space::Surface,
                shape: Shape::Lines(lines),
                style: Style::Measure,
            }],
            ..shown
        };
        harness.edit_root_widget(|mut root| Surface::set(&mut root, &shown, &Texts::new()));
        let frame = harness.render();
        for along in 101..300 {
            for (x, y) in [(along, 200), (200, along)] {
                assert_eq!(frame.get_pixel(x, y).0, [0, 102, 204, 255], "({x}, {y})");
            }
        }
    }

    /// a refresh with the same `Lines` in a new list of marks asks for no paint, and the surface
    /// holds the extension's own value, no copy.
    #[test]
    fn the_same_lines_ask_for_no_paint() {
        let (mut harness, shown) = marked((600, 400));
        let [marks, _] = both_ways(&[[[100.0, 20.0], [160.0, 90.0]]], Style::Measure);
        let mut paints = || {
            let shown = Shown {
                overlay: marks.clone(),
                ..shown.clone()
            };
            harness.edit_root_widget(|mut root| Surface::set(&mut root, &shown, &Texts::new()));
            let _ = harness.redraw();
            let surface = harness.root_widget();
            assert!(surface.inner().painted.marks == marks, "the same value");
            surface.inner().paints()
        };
        let first = paints();
        assert_eq!(paints(), first, "painted again");
    }

    /// what 30 000 segments cost the interface thread at a move of
    /// the page, as one `Lines` and as `Line`s: `Surface::set` and the scene, and beside them the
    /// picture by the tests' renderer. Run in a release build with `--ignored`.
    #[test]
    #[ignore = "a timing, run in a release build"]
    fn lines_time() {
        use std::time::Instant;
        const FRAMES: u32 = 21;
        let (mut harness, shown) = marked((1200, 750));
        // 200 × 150 of them over the page, all inside the window.
        let segments: Vec<_> = (0..30_000_u32)
            .map(|n| {
                let (x, y) = (2.0 * f64::from(n % 200), 2.0 * f64::from(n / 200));
                [[x, y], [x + 1.5, y + 1.0]]
            })
            .collect();
        for style in [Style::Measure, Style::Dashed([204, 0, 0])] {
            for (what, overlay) in ["one Lines", "30 000 Line"]
                .into_iter()
                .zip(both_ways(&segments, style))
            {
                let mut shown = Shown {
                    scale: 1.0,
                    overlay,
                    ..shown.clone()
                };
                let (mut share, mut whole) = (Vec::new(), Vec::new());
                for frame in 0..FRAMES {
                    shown.origin = [f64::from(frame), 100.0];
                    let start = Instant::now();
                    harness.edit_root_widget(|mut root| {
                        Surface::set(&mut root, &shown, &Texts::new());
                    });
                    let _ = harness.redraw();
                    share.push(start.elapsed().as_secs_f64() * 1000.0);
                    if frame % 7 == 0 {
                        let start = Instant::now();
                        let _ = harness.render();
                        whole.push(start.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                for (part, mut times) in [("set and scene", share), ("picture", whole)] {
                    times.sort_by(f64::total_cmp);
                    let (median, most) = (times[times.len() / 2], times[times.len() - 1]);
                    println!("{style:?}, {what}, {part}: median {median:.2} ms, most {most:.2} ms");
                }
            }
        }
    }
}
