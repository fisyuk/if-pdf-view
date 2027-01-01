//! The pages of a document in small, in the Pages drawer:
//! one widget as high as all the rows, with cells for the rows in view alone and one row more above
//! and below. The drawer's [`Scroll`](ifpdf_ui::scroll::Scroll) tells it of every scroll and layout
//! ([`Grid::told`]); it tells the frame which pages are near and which was pressed ([`Act`]).

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use ifpdf_ui::elided::lay_text;
use ifpdf_ui::icon::{CURRENT, HOVER, INK, path_of};
use ifpdf_ui::look;
use ifpdf_ui::look::color::{HAIRLINE, WARNING, WRONG};
use ifpdf_ui::look::size::{CORNERS_CELL, ICON, LINE_HEIGHT, STROKE, by_small};
use ifpdf_ui::{ring, tip};
use ifpdf_view_commands::{Near, Thumbnails};
use ifpdf_view_drawing::ViewImage;
use ifpdf_view_extension::Level;
use masonry::accesskit::{Action, Node, Role};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ActionCtx, BrushIndex, ChildrenIds, ErasedAction, EventCtx, LayoutCtx,
    MeasureCtx, NewWidget, PaintCtx, PointerButton, PointerEvent, PropertiesMut, PropertiesRef,
    RegisterCtx, StyleSet, TextEvent, Update, UpdateCtx, Widget, WidgetId, WidgetMut, WidgetPod,
    render_text,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Affine, Axis, BezPath, Point, Rect, RoundedRect, Size, Stroke, Vec2};
use masonry::layout::{AsUnit, LenReq, Length};
use masonry::parley::Layout as TextLayout;
use masonry::peniko::Color;
use tracing::{Span, trace_span};

use crate::surface::{PAPER, Piece, piece_rect, pieces};

/// The highlight around a picture, on each side.
const RING: f64 = 4.0;
/// What a row is higher by than its tallest picture: the ring, the number's line, the gap to the
/// next row.
const REST: f64 = RING + END + 7.0;
/// The height of the number's line.
const LINE: f64 = ((FONT * LINE_HEIGHT) as f64).ceil();
/// From the pictures' line down to the numbers' baseline and to the highlight's end.
const NUMBER: f64 = RING + LINE - by_small(3.0);
const END: f64 = RING + LINE + RING;
/// The number's size; a sign's side, how far of it stands over the baseline, the gap before it.
const FONT: f32 = look::size::TEXT_SMALL;
const SIGN: f64 = ICON;
const SIGN_OVER: f64 = (0.75 * SIGN).round();
const GAP: f64 = 3.0;
/// The highest a picture is, in its slot's widths.
const TALL: f64 = 2.0;

/// The color of a sign of `level` under a picture.
const fn level_color(level: Level) -> Color {
    match level {
        Level::Error => WRONG,
        Level::Warning => WARNING,
        Level::Note => INK,
    }
}

/// The width a picture may take where `size` is asked and the cell or the grid is `width` across.
fn slot(size: f64, width: f64) -> f64 {
    size.min(width - 2.0 * RING).max(1.0)
}

/// The picture of a page with the sides `shape` in a slot `across`: as wide as the slot, at most
/// [`TALL`] times as high, a taller page narrower with its shape kept.
fn fitted(shape: [f64; 2], across: f64) -> Size {
    let [width, height] = shape.map(|side| if side > 0.0 { side } else { 1.0 });
    let high = across * height / width;
    let most = TALL * across;
    if high > most {
        Size::new(most * width / height, most)
    } else {
        Size::new(across, high)
    }
}

/// Where the rows of a grid stand.
#[derive(Debug, PartialEq)]
pub struct Geometry {
    /// Cells in a row, a cell's width, the pages in all.
    pub count: usize,
    pub cell: f64,
    pages: usize,
    /// The width a picture may take.
    across: f64,
    /// The top of each row, then the grid's end.
    tops: Rc<Vec<f64>>,
}

impl Geometry {
    pub fn new(shapes: &[[f64; 2]], size: f64, width: f64) -> Geometry {
        let (across, count) = Self::row(size, width);
        let mut top = 0.0;
        let mut tops = Vec::with_capacity(shapes.len().div_ceil(count) + 1);
        tops.push(top);
        for row in shapes.chunks(count) {
            let highest = |high: f64, shape: &[f64; 2]| high.max(fitted(*shape, across).height);
            top += row.iter().fold(0.0, highest) + REST;
            tops.push(top);
        }
        Geometry {
            count,
            cell: width / count as f64,
            pages: shapes.len(),
            across,
            tops: Rc::new(tops),
        }
    }

    /// The width a picture may take, and the cells in a row.
    fn row(size: f64, width: f64) -> (f64, usize) {
        let across = slot(size, width);
        let count = (width / (across + 2.0 * RING)).floor() as usize;
        (across, count.max(1))
    }

    /// The geometry of the same shapes at another width, where the rows stand alike: known without
    /// going over the pages.
    fn again(&self, size: f64, width: f64) -> Option<Geometry> {
        let (across, count) = Self::row(size, width);
        (across == self.across && count == self.count).then(|| Geometry {
            count,
            cell: width / count as f64,
            pages: self.pages,
            across,
            tops: Rc::clone(&self.tops),
        })
    }

    fn rows(&self) -> usize {
        self.tops.len().saturating_sub(1)
    }

    pub fn height(&self) -> f64 {
        self.tops.last().copied().unwrap_or_default()
    }

    /// The place of a page, from 1, in the grid: its cell, a row high.
    pub fn place(&self, page: usize) -> Rect {
        let index = page.saturating_sub(1);
        let row = index / self.count;
        let top = |row: usize| self.tops.get(row).copied().unwrap_or(self.height());
        let left = (index % self.count) as f64 * self.cell;
        Rect::new(left, top(row), left + self.cell, top(row + 1))
    }

    /// The first row whose end is under `y`: the one that holds it.
    fn row_at(&self, y: f64) -> usize {
        (self.tops.partition_point(|top| *top <= y)).saturating_sub(1)
    }

    /// The rows that meet the part from `from` to `to`.
    fn rows_in(&self, from: f64, to: f64) -> std::ops::Range<usize> {
        let end = self.tops.partition_point(|top| *top < to).min(self.rows());
        let start = self.row_at(from).min(end);
        start..end
    }

    /// The pages of rows, from 1.
    fn pages(&self, rows: std::ops::Range<usize>) -> std::ops::RangeInclusive<usize> {
        let end = (rows.end * self.count).min(self.pages);
        (rows.start * self.count + 1)..=end
    }
}

/// What the grid gives the frame.
#[derive(Debug)]
pub enum Act {
    /// The page of a cell pressed, and the cell.
    Go {
        page: usize,
        cell: WidgetId,
    },
    Near(Near),
}

/// Where the grid stood in its scroll at its last layout or scroll.
struct Stood {
    geometry: Rc<Geometry>,
    /// The grid's top in the view and in the scroll's content.
    top: f64,
    within: f64,
    /// The view's height.
    view: f64,
}

pub struct Grid {
    shown: Thumbnails,
    /// The tooltip of the signs at the page shown.
    tip: Option<String>,
    /// "Page {n}" around its number, a cell's name.
    name: [String; 2],
    /// The geometry of the last layout.
    geometry: Option<Rc<Geometry>>,
    /// The geometries of the last two widths asked for, for the size and the shapes shown: a layout
    /// measures with the scroll bar's room and without it, and one made anew goes over all pages.
    made: Vec<(f64, Rc<Geometry>)>,
    cells: BTreeMap<usize, WidgetPod<Cell>>,
    /// What the frame was told last.
    told: Option<Near>,
    stood: Option<Stood>,
    /// Where it stood before its geometry or the rows above it changed, until the frame has kept
    /// the place ([`Grid::kept`]).
    before: Option<Stood>,
}

impl Grid {
    pub fn new(shown: Thumbnails, tip: Option<String>, name: [String; 2]) -> Grid {
        Grid {
            shown,
            tip,
            name,
            geometry: None,
            made: Vec::new(),
            cells: BTreeMap::new(),
            told: None,
            stood: None,
            before: None,
        }
    }

    fn at(&mut self, width: f64) -> Rc<Geometry> {
        if let Some((_, made)) = self.made.iter().find(|(at, _)| *at == width) {
            return Rc::clone(made);
        }
        let size = self.shown.size;
        let made = (self.made.iter()).find_map(|(_, made)| made.again(size, width));
        let made = made.unwrap_or_else(|| Geometry::new(&self.shown.shapes.0, size, width));
        let made = Rc::new(made);
        self.made.truncate(1);
        self.made.insert(0, (width, Rc::clone(&made)));
        made
    }

    /// Brings the grid to what the session shows; the same document's.
    pub fn set(this: &mut WidgetMut<'_, Self>, shown: Thumbnails, tip: Option<String>) {
        let old = &this.widget.shown;
        if *old == shown && this.widget.tip == tip {
            return;
        }
        if old.size != shown.size || !Arc::ptr_eq(&old.shapes, &shown.shapes) {
            this.widget.geometry = None;
            this.widget.made.clear();
            this.ctx.request_layout();
        }
        this.widget.shown = shown;
        this.widget.tip = tip;
        let Grid {
            shown, tip, cells, ..
        } = &mut *this.widget;
        for cell in cells.values_mut() {
            Cell::set(&mut this.ctx.get_mut(cell), shown, tip.as_ref());
        }
    }

    /// Told by the scroll of its `view` in the window and its `offset`, after a scroll and after a
    /// layout: makes the cells of the rows in view and one row more on each side, drops the others
    /// but a focused or pressed one, and tells the frame where what is near changed.
    pub fn told(this: &mut WidgetMut<'_, Self>, view: Rect, offset: f64) {
        let origin = this.ctx.window_transform() * Point::ZERO;
        let scale = this.ctx.scale_factor();
        let Some(geometry) = &this.widget.geometry else {
            return;
        };
        let geometry = Rc::clone(geometry);
        let top = origin.y - view.y0;
        let now = Stood {
            geometry: Rc::clone(&geometry),
            top,
            within: top + offset,
            view: view.height(),
        };
        let w = &mut *this.widget;
        let moved = |old: &Stood| {
            // The tops are on whole pixels, the offset is not.
            !Rc::ptr_eq(&old.geometry, &now.geometry) || (old.within - now.within).abs() > 1.0
        };
        if w.before.is_none() && w.stood.as_ref().is_some_and(moved) {
            w.before = w.stood.take();
            // The frame keeps the place at its next refresh, which this asks for.
            w.told = None;
        }
        w.stood = Some(now);

        let rows = geometry.rows_in(-top, -top + view.height());
        let more = rows.start.saturating_sub(1)..(rows.end + 1).min(geometry.rows());
        let near = Near {
            pages: geometry.pages(rows),
            cells: geometry.pages(more),
            scale,
        };
        let mut wanted: std::collections::BTreeSet<usize> = near.cells.clone().collect();
        for (page, cell) in &mut w.cells {
            let cell = this.ctx.get_mut(cell);
            if cell.ctx.has_focus_target() {
                // With its neighbors, so that Tab goes to the next page.
                let last = geometry.pages;
                wanted.extend(page.saturating_sub(1).max(1)..=(page + 1).min(last));
            } else if cell.ctx.is_active() {
                wanted.insert(*page);
            }
        }
        let gone: Vec<usize> = (w.cells.keys().copied())
            .filter(|page| !wanted.contains(page))
            .collect();
        let made: Vec<usize> = (wanted.into_iter())
            .filter(|page| !w.cells.contains_key(page))
            .collect();
        if !gone.is_empty() || !made.is_empty() {
            for page in gone {
                if let Some(cell) = w.cells.remove(&page) {
                    this.ctx.remove_child(cell);
                }
            }
            for page in made {
                let cell = Cell::new(&w.shown, w.tip.as_ref(), &w.name, page);
                w.cells.insert(page, NewWidget::new(cell).to_pod());
            }
            this.ctx.children_changed();
            this.ctx.request_layout();
        }
        if w.told.as_ref() != Some(&near) {
            w.told = Some(near.clone());
            this.ctx.submit_action::<Act>(Act::Near(near));
        }
    }

    /// It is about to move as the pointer leaves the drawer, whose blanks close: no change over it, which
    /// the frame would make up for.
    pub fn settle(this: &mut WidgetMut<'_, Self>) {
        (this.widget.stood, this.widget.before) = (None, None);
    }

    /// The cell of a page, where there is one.
    #[cfg(any(test, feature = "testing"))]
    pub fn cell(&self, page: usize) -> Option<WidgetId> {
        self.cells.get(&page).map(WidgetPod::id)
    }

    /// How many pictures are at hand of the pages it has cells for.
    #[cfg(any(test, feature = "testing"))]
    pub fn pictures(&self) -> usize {
        self.shown.pictures.len()
    }

    /// The sides it has for a page.
    #[cfg(any(test, feature = "testing"))]
    #[allow(clippy::indexing_slicing)]
    pub fn shape(&self, page: usize) -> [f64; 2] {
        self.shown.shapes.0[page - 1]
    }

    /// How far the drawer is to be scrolled so that one page keeps its height in the view, asked
    /// once after the grid's geometry or the rows above it changed: the page shown if it was in
    /// view, else the first page in view.
    ///
    /// `held`: with the pointer over the drawer what is above the grid is made up for already,
    /// and only a change of the grid's own is left.
    pub fn kept(&mut self, held: bool) -> Option<f64> {
        let before = self.before.take()?;
        let now = self.stood.as_ref()?;
        if held && Rc::ptr_eq(&before.geometry, &now.geometry) {
            return None;
        }
        let top = |stood: &Stood, page| stood.top + stood.geometry.place(page).y0;
        let rows = (before.geometry).rows_in(-before.top, -before.top + before.view);
        let pages = before.geometry.pages(rows);
        let page = if pages.contains(&self.shown.page) {
            self.shown.page
        } else {
            *pages.start()
        };
        if pages.is_empty() {
            return None;
        }
        Some(top(now, page) - top(&before, page))
    }

    /// The document and the page shown, and the least scroll that brings that page's whole cell
    /// into view, 0 where it is there.
    pub fn shown_page(&self) -> Option<((ifpdf_view_commands::DocumentId, usize), f64)> {
        let now = self.stood.as_ref()?;
        let place = now.geometry.place(self.shown.page);
        let (from, to) = (now.top + place.y0, now.top + place.y1);
        let by = if from < 0.0 || place.height() > now.view {
            from
        } else {
            (to - now.view).max(0.0)
        };
        Some(((self.shown.document, self.shown.page), by))
    }
}

impl Widget for Grid {
    type Action = Act;

    fn on_action(
        &mut self,
        ctx: &mut ActionCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        action: &ErasedAction,
        source: WidgetId,
    ) {
        let Some(act) = action.downcast_ref::<CellAct>() else {
            return;
        };
        ctx.set_handled();
        let page =
            (self.cells.iter()).find_map(|(page, cell)| (cell.id() == source).then_some(*page));
        let Some(page) = page else { return };
        match act {
            CellAct::Pressed => ctx.submit_action::<Act>(Act::Go { page, cell: source }),
            CellAct::Focused => {
                if let Some(geometry) = &self.geometry {
                    ctx.request_scroll_to(geometry.place(page));
                }
            }
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        for cell in self.cells.values_mut() {
            ctx.register_child(cell);
        }
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        match (axis, len_req) {
            (Axis::Horizontal, LenReq::FitContent(space)) => space,
            (Axis::Horizontal, _) => (2.0 * RING).px(),
            // Without a width there is no telling the height, and going over all pages for it is not
            // worth it: a column asks so for its own width alone, which no height changes.
            (Axis::Vertical, _) => cross_length.map_or(0.0.px(), |width| {
                let geometry = self.at(width.get());
                geometry.height().px()
            }),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let geometry = self.at(size.width);
        for (page, cell) in &mut self.cells {
            let place = geometry.place(*page);
            ctx.run_layout(cell, place.size());
            ctx.place_child(cell, place.origin());
        }
        self.geometry = Some(geometry);
    }

    fn paint(
        &mut self,
        _ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        _painter: &mut Painter<'_>,
    ) {
    }

    fn accessibility_role(&self) -> Role {
        Role::Group
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_size_of_set(self.shown.shapes.0.len());
    }

    fn children_ids(&self) -> ChildrenIds {
        self.cells.values().map(WidgetPod::id).collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Grid", id = id.trace())
    }
}

/// What a cell gives the grid.
#[derive(Debug)]
pub(crate) enum CellAct {
    Pressed,
    /// The focus came to it.
    Focused,
}

/// A page of the grid: its picture on a sheet of its shape, its number and signs under it.
pub(crate) struct Cell {
    page: usize,
    name: String,
    shape: [f64; 2],
    /// The width asked for a picture.
    size: f64,
    current: bool,
    /// The signs at it: what their tooltip says, their icons in their colors.
    tip: Option<String>,
    paths: Vec<(BezPath, Color)>,
    picture: Option<(Arc<ViewImage>, Vec<Piece>)>,
    number: Option<TextLayout<BrushIndex>>,
}

impl Cell {
    fn new(
        shown: &Thumbnails,
        tip: Option<&String>,
        [before, after]: &[String; 2],
        page: usize,
    ) -> Cell {
        let mut cell = Cell {
            page,
            name: format!("{before}{page}{after}"),
            shape: [1.0; 2],
            size: 0.0,
            current: false,
            tip: None,
            paths: Vec::new(),
            picture: None,
            number: None,
        };
        cell.bring(shown, tip);
        cell
    }

    /// Brings it to what the grid shows; whether it changed.
    fn bring(&mut self, shown: &Thumbnails, tip: Option<&String>) -> bool {
        let current = shown.page == self.page;
        let tip = tip.filter(|_| current);
        let picture = (shown.pictures.iter())
            .find_map(|(page, picture)| (*page == self.page).then_some(picture));
        let same = match (&self.picture, picture) {
            (Some((old, _)), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        // The true shape may come after the cell.
        let shape = (shown.shapes.0.get(self.page - 1)).copied();
        let shape = shape.unwrap_or([1.0; 2]);
        let changed = !same
            || (self.shape, self.size, self.current) != (shape, shown.size, current)
            || self.tip.as_ref() != tip;
        if !same {
            self.picture = picture.map(|picture| (Arc::clone(picture), pieces(picture)));
        }
        if self.tip.as_ref() != tip {
            let marks = (shown.signs.iter().filter(|_| current)).flat_map(|signs| &signs.marks);
            // A sentence of the tooltip for each cause: with the same one the colors are the same.
            self.paths = marks
                .filter_map(|(icon, _, level)| Some((path_of(*icon)?, level_color(*level))))
                .collect();
            self.tip = tip.cloned();
        }
        (self.shape, self.size, self.current) = (shape, shown.size, current);
        changed
    }

    fn set(this: &mut WidgetMut<'_, Self>, shown: &Thumbnails, tip: Option<&String>) {
        if this.widget.bring(shown, tip) {
            this.ctx.request_render();
        }
    }

    /// The sheet in a cell of `size`: on the pictures' line, in the middle.
    fn sheet(&self, size: Size) -> Rect {
        let sheet = fitted(self.shape, slot(self.size, size.width));
        let left = (size.width - sheet.width) / 2.0;
        let base = size.height - (REST - RING);
        Rect::new(left, base - sheet.height, left + sheet.width, base)
    }

    /// The place of the number and the signs right of it, across, in a cell of `size`: the number
    /// in the middle, moved left where the signs would leave the cell.
    fn line(&self, size: Size) -> (f64, f64) {
        let number = (self.number.as_ref()).map_or(0.0, |number| f64::from(number.width()));
        let all = number + self.paths.len() as f64 * (GAP + SIGN);
        let left = (size.width - number) / 2.0;
        let left = left.min(size.width - RING - all).max(0.0);
        (left, left + all)
    }

    /// The highlight around the picture, the number and the signs.
    fn around(&self, size: Size) -> Rect {
        let sheet = self.sheet(size);
        let (left, right) = self.line(size);
        Rect::new(
            (sheet.x0.min(left) - RING).max(0.0),
            sheet.y0 - RING,
            (sheet.x1.max(right) + RING).min(size.width),
            sheet.y1 + END,
        )
    }
}

impl Widget for Cell {
    type Action = CellAct;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            // No focus asked: the keys stay with the document.
            PointerEvent::Down(e) if e.button == Some(PointerButton::Primary) => {
                ctx.capture_pointer();
            }
            PointerEvent::Up(e)
                if e.button == Some(PointerButton::Primary)
                    && ctx.is_active()
                    && ctx.is_hovered() =>
            {
                ctx.submit_action::<CellAct>(CellAct::Pressed);
            }
            _ => {}
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if let TextEvent::Keyboard(key) = event
            && (matches!(&key.key, Key::Character(c) if c == " ")
                || key.key == Key::Named(NamedKey::Enter))
        {
            if key.state.is_up() {
                ctx.submit_action::<CellAct>(CellAct::Pressed);
            }
            ctx.set_handled();
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == Action::Click {
            ctx.submit_action::<CellAct>(CellAct::Pressed);
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_tooltips(&self) -> bool {
        self.tip.is_some()
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::HoveredChanged(_) => ctx.request_render(),
            Update::TooltipRequested(at) => {
                if let Some(says) = &self.tip {
                    tip::show(ctx, says, *at);
                }
            }
            Update::FocusChanged(on) => {
                if *on {
                    ctx.submit_action::<CellAct>(CellAct::Focused);
                }
                ctx.request_render();
            }
            _ => {}
        }
    }

    fn register_children(&mut self, _ctx: &mut RegisterCtx<'_>) {}

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        _len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        // Its place is the grid's to give.
        0.0.px()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, _size: Size) {
        if self.number.is_none() {
            let mut styles = StyleSet::new(FONT);
            look::text_styles(&mut styles);
            styles.insert(masonry::parley::StyleProperty::FontSize(FONT));
            let (font, layout) = ctx.text_contexts();
            let number = self.page.to_string();
            self.number = Some(lay_text(font, layout, &styles, &number, None));
        }
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        let size = ctx.content_box().size();
        let (window, scale) = (ctx.to_window(Point::ZERO), ctx.scale_factor());
        let around = self.around(size);
        if self.current || ctx.is_hovered() {
            let color = if self.current { CURRENT } else { HOVER };
            let back = RoundedRect::from_rect(around, CORNERS_CELL);
            painter.fill(back, color).draw();
        }
        // On whole device pixels, at least one a side.
        let sheet = {
            let at = |value: f64, from: f64| ((from + value) * scale).round() / scale - from;
            let sheet = self.sheet(size);
            let (x0, y0) = (at(sheet.x0, window.x), at(sheet.y0, window.y));
            let least = |length: f64| (length * scale).round().max(1.0) / scale;
            Rect::new(
                x0,
                y0,
                x0 + least(sheet.width()),
                y0 + least(sheet.height()),
            )
        };
        painter.fill(sheet, PAPER).draw();
        if let Some((picture, pieces)) = &self.picture {
            let raster = picture.raster;
            let map = Affine::translate(sheet.origin().to_vec2())
                * Affine::scale_non_uniform(
                    sheet.width() / f64::from(raster.0),
                    sheet.height() / f64::from(raster.1),
                );
            for piece in pieces {
                let rect = piece_rect(map, piece.own, raster, window, scale);
                let at = Vec2::new(f64::from(piece.at.0), f64::from(piece.at.1));
                painter
                    .fill(rect, &piece.image)
                    .brush_transform(Some(map * Affine::translate(at)))
                    .draw();
            }
        }
        let edge = 1.0 / scale;
        painter
            .stroke(sheet.inset(edge / 2.0), &Stroke::new(edge), HAIRLINE)
            .draw();
        let (left, _) = self.line(size);
        if let Some(number) = &self.number {
            let baseline = number
                .get(0)
                .map_or(0.0, |line| f64::from(line.metrics().baseline));
            let at = Vec2::new(left, sheet.y1 + NUMBER - baseline);
            render_text(painter, Affine::translate(at), number, &[INK.into()], true);
            let mut x = left + f64::from(number.width());
            for (path, color) in &self.paths {
                let at = Affine::translate((x + GAP, sheet.y1 + NUMBER - SIGN_OVER));
                let icon = at * Affine::scale(SIGN / 24.0) * path.clone();
                painter.stroke(icon, &Stroke::new(STROKE), *color).draw();
                x += GAP + SIGN;
            }
        }
        if ctx.is_focus_target() {
            ring::draw(painter, around);
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Button
    }

    fn accessibility(
        &mut self,
        _ctx: &mut AccessCtx<'_>,
        _props: &PropertiesRef<'_>,
        node: &mut Node,
    ) {
        node.set_label(self.name.clone());
        node.set_position_in_set(self.page - 1);
        node.add_action(Action::Click);
        node.set_selected(self.current);
        if let Some(tip) = &self.tip {
            node.set_description(tip.clone());
        }
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::new()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("Cell", id = id.trace())
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_ui::scroll::{Scroll, Told};
    use ifpdf_ui::testing::properties;
    use ifpdf_view_commands::{DocumentId, Shapes};
    use masonry::core::WidgetTag;
    use masonry_testing::{TestHarness, TestHarnessParams};

    use super::*;

    const A4: [f64; 2] = [595.0, 842.0];
    const BOX: WidgetTag<Scroll<Grid>> = WidgetTag::named("scroll");
    const GRID: WidgetTag<Grid> = WidgetTag::named("grid");
    /// The view, logical pixels: 400 high.
    const VIEW: (u32, u32) = (240, 400);




    #[test]
    fn rows_by_width_size_and_shape() {
        let counts = [
            (48.0, [2, 2, 3, 3, 8, 8]),
            (96.0, [1, 1, 2, 2, 4, 4]),
            (202.0, [1, 1, 1, 1, 2, 2]),
        ];
        // A label of 1:5 among A4 pages.
        let mut shapes = vec![A4; 41];
        shapes[1] = [100.0, 500.0];
        for (size, counts) in counts {
            let widths = [130.0, 140.0, 210.0, 220.0, 450.0, 460.0];
            let mut before: Option<Geometry> = None;
            for (width, count) in widths.into_iter().zip(counts) {
                let what = format!("{size} in {width}");
                let geometry = Geometry::new(&shapes, size, width);
                assert_eq!(geometry.count, count, "{what}");
                let again = before.and_then(|before| before.again(size, width));
                assert!(again.is_none_or(|again| again == geometry), "{what}");
                let across = slot(size, width);
                assert!(across + 2.0 * RING <= geometry.cell, "{what}");
                assert!(geometry.place(count).x1 <= width + 1e-9, "{what}");
                let long = fitted(shapes[1], across);
                assert_eq!(long.height, 2.0 * across, "{what}");
                assert!((long.width * 5.0 - long.height).abs() < 1e-9, "{what}");
                let high = geometry.place(2).height() - REST;
                assert!((high - long.height).abs() < 1e-9, "{what}");
                assert_eq!(geometry.place(shapes.len()).y1, geometry.height(), "{what}");
                for page in 1..=shapes.len() {
                    let place = geometry.place(page);
                    let holds = |y: f64| geometry.pages(geometry.rows_in(y, y + 0.1));
                    assert!(holds(place.y0).contains(&page), "{what}, page {page}");
                    let last = holds(place.y1 - 0.2);
                    assert!(last.contains(&page), "{what}, page {page}");
                    assert!(last.count() <= count, "{what}, page {page}");
                }
                before = Some(geometry);
            }
        }
    }

    fn thousand(size: f64, page: usize) -> Thumbnails {
        Thumbnails {
            document: DocumentId(1),
            shapes: Arc::new(Shapes(vec![A4; 1000])),
            size,
            page,
            signs: None,
            pictures: Vec::new(),
        }
    }

    /// The grid in a scroll that tells it, as the drawer's does.
    fn scrolled(shown: Thumbnails) -> TestHarness<Scroll<Grid>> {
        let name = ["Page ", ""].map(str::to_string);
        let grid = NewWidget::new(Grid::new(shown, None, name)).with_tag(GRID);
        let id = grid.id();
        let mut params = TestHarnessParams::default();
        params.window_size = VIEW.into();
        let root = NewWidget::new(Scroll::new(grid)).with_tag(BOX);
        let mut harness = TestHarness::create_with(properties(), root, params);
        let told: Told =
            |mut grid, view, offset| Grid::told(&mut grid.downcast::<Grid>(), view, offset);
        harness.edit_widget(BOX, |mut scroll| {
            Scroll::tell(&mut scroll, Some((id, told)));
        });
        harness
    }

    fn cells(harness: &TestHarness<Scroll<Grid>>) -> Vec<usize> {
        harness
            .get_widget(GRID)
            .inner()
            .cells
            .keys()
            .copied()
            .collect()
    }

    /// The top of a page's cell in the window.
    fn top(harness: &TestHarness<Scroll<Grid>>, page: usize) -> f64 {
        let cell = harness.get_widget(GRID).inner().cell(page).expect("a cell");
        let cell = harness.get_widget_with_id(cell);
        (cell.ctx().window_transform() * Point::ZERO).y
    }

    fn act(harness: &mut TestHarness<Scroll<Grid>>) -> Option<usize> {
        let acts = std::iter::from_fn(|| harness.pop_action::<Act>()).collect::<Vec<_>>();
        acts.into_iter().find_map(|(act, _)| match act {
            Act::Go { page, .. } => Some(page),
            Act::Near(_) => None,
        })
    }

    /// of a thousand pages only the rows in view have cells, and one row more on each side,
    /// also after a scroll; the focus keeps its cell, and Tab goes on from it.
    #[test]
    fn cells_for_the_rows_in_view() {
        let mut harness = scrolled(thousand(96.0, 1));
        let near = |harness: &TestHarness<Scroll<Grid>>| {
            let told = harness.get_widget(GRID).inner().told.clone();
            told.expect("told of the view")
        };
        // Two in a row, each row higher than a quarter of the view.
        assert_eq!(*near(&harness).pages.start(), 1);
        assert!(cells(&harness).len() <= 10, "{:?}", cells(&harness));

        // The scroll itself, page 1, page 2.
        for _ in 0..3 {
            harness.press_tab_key(false);
        }
        let focused = harness.focused_widget_id();
        assert_eq!(focused, harness.get_widget(GRID).inner().cell(2));

        let height = harness.get_widget(GRID).ctx().border_box().height();
        harness.mouse_move((60.0, 200.0));
        harness.mouse_wheel(Vec2::new(0.0, -height / 2.0));
        let near = near(&harness);
        assert!(near.pages.contains(&500), "{near:?}");
        let made = cells(&harness);
        for page in near.pages.clone() {
            let (top, high) = (top(&harness, page), f64::from(VIEW.1));
            assert!(made.contains(&page) && top < high, "page {page} at {top}");
        }
        let (first, last) = (*near.pages.start(), *near.pages.end());
        let kept = 1..=3;
        let wanted = first - 2..=last + 2;
        let foreign: Vec<_> = (made.iter())
            .filter(|page| !kept.contains(*page) && !wanted.contains(*page))
            .collect();
        assert!(foreign.is_empty(), "{foreign:?} of {near:?}");

        assert_eq!(harness.focused_widget_id(), focused, "the focus stays");
        harness.press_tab_key(false);
        let three = harness.get_widget(GRID).inner().cell(3);
        assert_eq!(harness.focused_widget_id(), three, "Tab goes on");
        let place = top(&harness, 3);
        assert!(
            (0.0..f64::from(VIEW.1)).contains(&place),
            "and into view: {place}"
        );

        let first = *harness
            .get_widget(GRID)
            .inner()
            .told
            .as_ref()
            .expect("told")
            .pages
            .start();
        let cell = harness
            .get_widget(GRID)
            .inner()
            .cell(first + 2)
            .expect("a cell");
        act(&mut harness);
        let place = harness.get_widget_with_id(cell);
        let place = place.ctx().window_transform() * Point::new(50.0, 50.0);
        harness.mouse_move(place);
        harness.mouse_button_press(Some(PointerButton::Primary));
        harness.mouse_button_release(Some(PointerButton::Primary));
        assert_eq!(act(&mut harness), Some(first + 2));
    }

    /// the size from one end to the other, then other shapes of the first 500 pages: a
    /// page stays at its height, the one shown where it is in view, else the first in view.
    #[test]
    fn the_size_keeps_the_place() {
        for shown in [500, 1] {
            let start = thousand(96.0, shown);
            let mut harness = scrolled(start.clone());
            let place = harness
                .get_widget(GRID)
                .inner()
                .geometry
                .as_ref()
                .map(|g| g.place(500));
            let row = place.expect("laid out");
            // Page 500 in the second row of the view, the first one cut.
            harness.edit_widget(BOX, |mut scroll| {
                Scroll::to(&mut scroll, row.y0 - row.height() - 20.0 + 50.0);
            });
            let across = [595.0, 400.0];
            let mut others = start.shapes.0.clone();
            others[..500].fill(across);
            // So little that the cell of the page stays.
            let mut near = others.clone();
            near[496..501].fill([595.0, 420.0]);
            let [others, near] = [others, near].map(|shapes| Arc::new(Shapes(shapes)));
            let steps = [
                (48.0, &start.shapes),
                (202.0, &start.shapes),
                (202.0, &others),
                (202.0, &near),
            ];
            for (size, shapes) in steps {
                let told = harness.get_widget(GRID).inner().told.clone().expect("told");
                let first = *told.pages.start();
                let page = if shown == 500 { 500 } else { first };
                assert!(told.pages.contains(&page));
                let before = top(&harness, page);
                let next = Thumbnails {
                    size,
                    shapes: Arc::clone(shapes),
                    ..start.clone()
                };
                harness.edit_widget(GRID, |mut grid| Grid::set(&mut grid, next, None));
                let by = harness.edit_widget(GRID, |grid| grid.widget.kept(false));
                harness.edit_widget(BOX, |mut scroll| {
                    Scroll::by(&mut scroll, by.unwrap_or_default());
                });
                let after = top(&harness, page);
                assert!(
                    (after - before).abs() <= 1.0,
                    "{size}: page {page}, {before} to {after}"
                );
                let cell = harness.get_widget(GRID).inner().cell(page).expect("a cell");
                let cell = harness.get_widget_with_id(cell);
                let cell = cell.downcast::<Cell>().expect("a cell");
                let sheet = cell.inner().sheet(cell.ctx().border_box().size());
                let [width, height] = shapes.0[page - 1];
                let ratio = sheet.height() / sheet.width() - height / width;
                assert!(
                    ratio.abs() < 1e-9,
                    "{size}: the sheet of page {page}, {sheet:?}"
                );
                let above = sheet.y0 - RING;
                assert!(above.abs() <= 1.0, "{size}: page {page}, {above} above it");
            }
        }
    }
}
