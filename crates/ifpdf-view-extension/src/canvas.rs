//! A canvas: a place in which a native program draws its own and takes the pointer and the keys
//! ([`Content::Canvas`](crate::Content::Canvas)), in a panel's section, its drawer or its own window;
//! or a canvas over the page of each document window ("Over the page").
//!
//! The program registers a [`Part`] for the canvas, one for each place it stands in. The part gives
//! layers of things and is asked at every act, on the thread of the windows and before the next
//! picture, so a drag goes through no command and no attendant. It says what a thing is and where;
//! how thick a line is, how large a text and what color the ground of a chosen row has, the base
//! says, by the names [`SizeName`], [`TextRole`] and [`ColorName`].
//!
//! - **A layer that stands still costs nothing.** Answer with the [`Layer::things`] answered before
//!   until they change; a layer moved by the shift of its [`Layer::at`] alone is not drawn anew either.
//! - **What was begun is ended.** Every [`Act::Down`] is followed by [`Act::End`] or [`Act::Cancel`],
//!   also where the canvas goes away under the press. A cancel puts back what the drag did.
//! - **One act, one command.** While a drag goes on the part changes its own picture; its end answers
//!   [`Answer::run`], one step of Undo.
//! - **What is not taken goes on.** A turn of the wheel, a pinch or a key with no use here goes to what
//!   the canvas stands in, if the answer is not [`Answer::taken`].
//! - **What changes from outside** comes by [`Waker::wake`], from any thread: the part is told
//!   [`Act::Woke`] once for the calls before it, or when its place is shown again.
//! - **A structure is written with `..`** and its `Default`: it may get fields. What View makes
//!   ([`Place`], [`Press`], [`Hover`], [`Wheel`], [`Pinch`]) has a `new`, so a program checks its part
//!   without a window.
//!
//! A square that is dragged, put by a command at the end of the drag, and moved by the program's
//! commands from outside:
//!
//! ```
//! use std::sync::{Arc, Mutex};
//! use ifpdf_view_extension::Invocation;
//! use ifpdf_view_extension::canvas::{
//!     Act, Answer, Canvas, ColorName, Layer, Paint, Part, Place, Rect, Thing, Waker,
//! };
//!
//! /// The program's: its command sets `at` and then calls every waker.
//! #[derive(Default)]
//! struct Shared { at: [f64; 2], wakers: Vec<Waker> }
//!
//! struct Square { shared: Arc<Mutex<Shared>>, things: Option<Arc<[Thing]>>, by: [f64; 2] }
//!
//! impl Part for Square {
//!     fn show(&mut self, at: &Place<'_>) -> Canvas {
//!         let mut shared = self.shared.lock().unwrap();
//!         let things = self.things.get_or_insert_with(|| {
//!             shared.wakers.push(at.wake.clone()); // the first `show` of this part
//!             let fill = Some(Paint::Look(ColorName::Current));
//!             Arc::new([Rect { rect: [0.0, 0.0, 40.0, 40.0], fill, ..Rect::default() }.into()])
//!         });
//!         let [x, y] = [shared.at[0] + self.by[0], shared.at[1] + self.by[1]];
//!         let at = [1.0, 0.0, 0.0, 1.0, x, y];
//!         let layer = Layer { at, things: Arc::clone(things), ..Layer::default() };
//!         Canvas { layers: vec![layer], ..Canvas::default() }
//!     }
//!
//!     fn event(&mut self, _: &Place<'_>, act: &Act) -> Answer {
//!         match act {
//!             Act::Down(_) => Answer::taken(),
//!             Act::Step(press) => {
//!                 self.by = [press.at[0] - press.from[0], press.at[1] - press.from[1]];
//!                 Answer::shown()
//!             }
//!             Act::End(_) => {
//!                 let [x, y] = std::mem::take(&mut self.by);
//!                 let mut shared = self.shared.lock().unwrap();
//!                 shared.at = [shared.at[0] + x, shared.at[1] + y];
//!                 let put = Invocation::new("shop.put", serde_json::json!({ "at": shared.at }));
//!                 Answer { run: Some(put), ..Answer::shown() }
//!             }
//!             Act::Cancel(_) => { self.by = [0.0; 2]; Answer::shown() }
//!             Act::Woke => Answer::shown(),
//!             _ => Answer::passed(),
//!         }
//!     }
//! }
//! # use ifpdf_view_extension::canvas::{Look, Press, SizeName, TextRole};
//! # struct Plain;
//! # impl Look for Plain {
//! #     fn size(&self, _: SizeName) -> f64 { 1.0 }
//! #     fn text(&self, _: TextRole, _: &str) -> [f64; 2] { [0.0; 2] }
//! #     fn rgba(&self, _: ColorName) -> [u8; 4] { [0; 4] }
//! # }
//! # let shared = Arc::new(Mutex::new(Shared::default()));
//! # let mut square = Square { shared: Arc::clone(&shared), things: None, by: [0.0; 2] };
//! # let wake = Waker::new(|| {});
//! # let place = Place::new([200.0, 100.0], 2.0, &Plain, &wake);
//! # let at = |square: &mut Square| square.show(&place).layers[0].at;
//! # assert_eq!(at(&mut square), [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
//! # let mut press = Press::new([10.0, 10.0]);
//! # square.event(&place, &Act::Down(press));
//! # press.at = [15.0, 30.0];
//! # square.event(&place, &Act::Step(press));
//! # assert_eq!(at(&mut square)[4..], [5.0, 20.0]);
//! # assert_eq!(square.event(&place, &Act::Cancel(press)).run, None);
//! # assert_eq!(at(&mut square)[4..], [0.0, 0.0]);
//! # square.event(&place, &Act::Step(press));
//! # assert!(square.event(&place, &Act::End(press)).run.is_some());
//! # assert_eq!(at(&mut square)[4..], [5.0, 20.0]);
//! ```
//!
//! # Over the page
//!
//! An extension has one canvas over the page (`Registrar::page_canvas` of `ifpdf-view-commands`), a
//! part for each document window. It lies over the page's picture and under the marks of the tools, and
//! [`Place::page`] says where the page is. The mouse is its own in the [`Canvas::areas`] it names and
//! nowhere else; the wheel, two fingers and the keys stay the page's.
//!
//! - **A layer of the page** ([`Over::Page`]) is in the page's default user space, and View lays it by
//!   the page's place in every frame, before the part is told of it.
//! - **A picture as sharp as the page's** is made in the pixels of [`PageAt::map`], one to a pixel, of
//!   the part of [`PageAt::seen`] it covers, on a thread of the program's own: an act answers at once.
//!   The thread calls the waker, and at [`Act::Woke`] the part shows it with [`PageAt::by_pixels`] of the
//!   place it was made for. Until the next one is there View lays this one by each new place: after a
//!   scroll as sharp as it was, after a zoom or a turn scaled and turned.
//! - **Let the former picture go** as the new one is shown: the images of all windows share the memory
//!   of the graphics card.
//! - **Cover the page or let it through** by what is drawn: nothing, a picture with a clear ground, a
//!   filled [`Rect`] or an opaque picture. Pixels lie over the page by their alpha, in sRGB as the
//!   page's picture, and are mixed in no other way.
//! - **View's tools read the page** and not what lies over it: the densitometer, the ruler, the search
//!   and the lens, which shows the page closer without the program's picture.
//!
//! A picture over the right part of the page, whose border one drags. Each step moves the cut alone:
//!
//! ```
//! # use std::sync::mpsc::channel;
//! use std::sync::{Arc, Mutex, mpsc::Sender};
//! use ifpdf_view_extension::{PointerShape, canvas::*};
//!
//! /// A picture, and the place of the page it was made for.
//! type Drawn = (PageAt, Arc<[Thing]>);
//!
//! /// The program's thread hears `ask`, puts the picture of that place into `drawn` and wakes.
//! struct Curtain {
//!     ask: Sender<(PageAt, Waker)>,
//!     asked: Option<PageAt>,
//!     drawn: Arc<Mutex<Option<Drawn>>>,
//!     border: [f64; 2], // now, and as the press began
//! }
//!
//! impl Part for Curtain {
//!     fn show(&mut self, at: &Place<'_>) -> Canvas {
//!         let Some(page) = at.page else { return Canvas::default() };
//!         if self.asked.replace(page) != Some(page) { self.ask.send((page, at.wake.clone())).unwrap() }
//!         let ([width, height], x, drawn) = (at.size, self.border[0], self.drawn.lock().unwrap());
//!         // One of another page or another file waits for its own.
//!         let own = |(of, _): &&Drawn| (of.document, of.page) == (page.document, page.page);
//!         let layer = drawn.as_ref().filter(own).map(|(of, things)| {
//!             let (at, cut) = (of.by_pixels(), Some([x, 0.0, width, height]));
//!             Layer { over: Over::Page, at, cut, things: Arc::clone(things), ..Layer::default() }
//!         });
//!         let (rect, pointer) = ([x - 4.0, 0.0, x + 4.0, height], PointerShape::EdgeUpright);
//!         let areas = Arc::new([Area { rect, pointer, ..Area::default() }]);
//!         Canvas { layers: layer.into_iter().collect(), areas, ..Canvas::default() }
//!     }
//!
//!     fn event(&mut self, _: &Place<'_>, act: &Act) -> Answer {
//!         match act {
//!             Act::Down(_) => { self.border[1] = self.border[0]; Answer::taken() }
//!             Act::Step(press) | Act::End(press) => {
//!                 self.border[0] = self.border[1] + press.at[0] - press.from[0];
//!                 Answer::shown()
//!             }
//!             Act::Cancel(_) => { self.border[0] = self.border[1]; Answer::shown() }
//!             Act::Placed | Act::Woke => Answer::shown(),
//!             _ => Answer::passed(),
//!         }
//!     }
//! }
//! # struct Plain;
//! # impl Look for Plain {
//! #     fn size(&self, _: SizeName) -> f64 { 1.0 }
//! #     fn text(&self, _: TextRole, _: &str) -> [f64; 2] { [0.0; 2] }
//! #     fn rgba(&self, _: ColorName) -> [u8; 4] { [0; 4] }
//! # }
//! # let (ask, asks) = channel();
//! # let drawn = Arc::new(Mutex::new(None));
//! # let mut part = Curtain { ask, asked: None, drawn: Arc::clone(&drawn), border: [50.0; 2] };
//! # let wake = Waker::new(|| {});
//! # let mut place = Place::new([200.0, 100.0], 2.0, &Plain, &wake);
//! # assert!(part.show(&place).areas.is_empty());
//! # // A page of 300 by 200 points, turned a quarter, 3 pixels to a point.
//! # let (shown, seen) = ([0.0, 0.0, 300.0, 200.0], [10.5, 20.0, 410.5, 220.0]);
//! # let page = PageAt::new(1, 2, shown, [0.0, 3.0, 3.0, 0.0, 40.0, 50.0], seen);
//! # place.page = Some(page);
//! # assert!(part.show(&place).layers.is_empty());
//! # assert_eq!(asks.try_recv().map(|(page, _)| page), Ok(page));
//! # *drawn.lock().unwrap() = Some((page, Arc::default()));
//! # part.event(&place, &Act::Down(Press::new([50.0, 10.0])));
//! # let mut press = Press::new([50.0, 10.0]);
//! # press.at = [70.0, 12.0];
//! # part.event(&place, &Act::End(press));
//! # let canvas = part.show(&place);
//! # assert_eq!(canvas.layers[0].cut, Some([70.0, 0.0, 200.0, 100.0]));
//! # assert_eq!(canvas.areas[0].rect, [66.0, 0.0, 74.0, 100.0]);
//! # assert!(asks.try_recv().is_err());
//! # let near = |a: [f64; 2], b: [f64; 2]| (0..2).all(|n| (a[n] - b[n]).abs() < 1e-9);
//! # // The point (7, 5) of the page is at the pixel (55, 71), 44.5 and 51 from the canvas's corner.
//! # assert!(near(place.from_page([7.0, 5.0]).unwrap(), [22.25, 25.5]));
//! # assert!(near(place.on_page([22.25, 25.5]).unwrap(), [7.0, 5.0]));
//! # let other = PageAt::new(2, 2, shown, page.map, seen);
//! # place.page = Some(other);
//! # assert!(part.show(&place).layers.is_empty());
//! ```
//!
//! Like [`Image`] it is for native programs: nothing here is written or read as JSON.

use std::sync::Arc;

use crate::{Image, Invocation, KeyEvent, Mods, PointerButton, PointerShape};

/// What a program draws and does in one place. It stays on the thread of the windows; its state is
/// its own, and outlives the place being closed and opened again. A panic in it stops its extension.
pub trait Part {
    /// What stands on the canvas now. Asked at its beginning, when its place is shown again and after
    /// each [`Answer::show`]. A number that is not finite or is out of reach, two layers or two named
    /// parts of one id, and a [`Named`] of a layer that is not there stop the extension.
    fn show(&mut self, at: &Place<'_>) -> Canvas;

    /// Something was done on the canvas, or came to it.
    fn event(&mut self, at: &Place<'_>, act: &Act) -> Answer;
}

/// Where the canvas stands as its part is asked.
#[non_exhaustive]
#[derive(Clone, Copy)]
pub struct Place<'a> {
    /// Logical pixels.
    pub size: [f64; 2],
    /// Display pixels to one of them.
    pub scale: f64,
    pub look: &'a dyn Look,
    /// The keys come here.
    pub focused: bool,
    /// The part's own: a clone of it goes to whatever has news for the part.
    pub wake: &'a Waker,
    /// The page under a canvas that stands over it. None in a panel, and where the boxes of the page
    /// cannot be read.
    pub page: Option<PageAt>,
}

impl<'a> Place<'a> {
    /// Without the focus and with no page.
    pub fn new(size: [f64; 2], scale: f64, look: &'a dyn Look, wake: &'a Waker) -> Place<'a> {
        Place {
            size,
            scale,
            look,
            focused: false,
            wake,
            page: None,
        }
    }

    /// The page's point, in its default user space, under a point of an act. It may lie past the page.
    pub fn on_page(&self, at: [f64; 2]) -> Option<[f64; 2]> {
        let page = self.page?;
        let [left, top, ..] = page.seen;
        let pixel = [left + at[0] * self.scale, top + at[1] * self.scale];
        Some(mapped(page.by_pixels(), pixel))
    }

    /// Where a point of the page's default user space is, as the points of an act are told.
    pub fn from_page(&self, point: [f64; 2]) -> Option<[f64; 2]> {
        let page = self.page?;
        let ([left, top, ..], [x, y]) = (page.seen, mapped(page.map, point));
        Some([(x - left) / self.scale, (y - top) / self.scale])
    }
}

/// Where the page lies on the screen under a canvas over it.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageAt {
    /// Another number: a document came into the window, another one or the same made anew. It says
    /// nothing else, and is not the number a query gives.
    pub document: u64,
    /// From 1, as in [`PagePoint`](crate::PagePoint).
    pub page: usize,
    /// The box the page is shown by, in its default user space: left, bottom, right, top.
    pub shown: [f64; 4],
    /// From the page's default user space to pixels of the display, counted from the top left of the
    /// window, y down: x' = a·x + c·y + e, y' = b·x + d·y + f. It has an inverse. The page's own picture
    /// stands on whole ones of these pixels.
    pub map: [f64; 6],
    /// The canvas in the same pixels: left, top, right, bottom. It may begin within a pixel.
    pub seen: [f64; 4],
}

impl PageAt {
    pub fn new(
        document: u64,
        page: usize,
        shown: [f64; 4],
        map: [f64; 6],
        seen: [f64; 4],
    ) -> PageAt {
        PageAt {
            document,
            page,
            shown,
            map,
            seen,
        }
    }

    /// The inverse of [`PageAt::map`]: the [`Layer::at`] of what was made in these pixels, on a layer
    /// of the page.
    pub fn by_pixels(&self) -> [f64; 6] {
        let [a, b, c, d, e, f] = self.map;
        let by = a * d - b * c;
        [
            d / by,
            -b / by,
            -c / by,
            a / by,
            (c * f - d * e) / by,
            (b * e - a * f) / by,
        ]
    }
}

fn mapped([a, b, c, d, e, f]: [f64; 6], [x, y]: [f64; 2]) -> [f64; 2] {
    [a * x + c * y + e, b * x + d * y + f]
}

/// What the names of the look stand for now.
pub trait Look {
    /// Logical pixels.
    fn size(&self, of: SizeName) -> f64;

    /// The sides a text takes when drawn, logical pixels.
    fn text(&self, role: TextRole, text: &str) -> [f64; 2];

    /// For pixels the part makes itself, and nothing else.
    fn rgba(&self, color: ColorName) -> [u8; 4];
}

/// What a color is for.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorName {
    /// The ground the canvas stands on; over the page the gray round it.
    Ground,
    /// A thing a step lighter than that ground.
    Tile,
    /// Between two parts.
    Line,
    /// Round a thing.
    Border,
    /// The main text.
    Text,
    /// What stands behind the main text.
    Secondary,
    /// What is out of use.
    Off,
    /// The line of a sign.
    Ink,
    /// The ground of the chosen one of several, and what is drawn on it.
    Chosen,
    OnChosen,
    /// What is in the hand or open, and what is drawn on it.
    Current,
    OnCurrent,
    /// A value warned of, and a wrong one.
    Warning,
    Wrong,
    /// The line a dragged thing is caught by.
    Guide,
}

/// What a size is for.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeName {
    /// The height of a row.
    Row,
    /// Between two things of a row.
    Gap,
    /// Between two things that are one.
    GapSmall,
    /// From the edge of a panel to what it holds.
    Margin,
    /// The side of a sign.
    Icon,
    /// The radius of a corner.
    Corners,
    /// The width of a thin line.
    Hair,
    /// The width of the line round what is held or chosen.
    Strong,
}

/// What a text is.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextRole {
    #[default]
    Body,
    /// A smaller text beside or under the main one.
    Caption,
    /// Over a group of things.
    Heading,
    /// Of the whole.
    Title,
}

/// How a thing one can act on stands. The focus is beside it ([`Ground::focus`], [`Named::focus`]):
/// the chosen row is often the one with the focus.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Rest,
    /// The pointer is over it.
    Over,
    Pressed,
    Chosen,
    /// Nothing can be done with it now.
    Off,
}

/// What stands on the canvas.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Canvas {
    /// The part's own number of this state; a press brings back the one that was on the screen
    /// ([`Press::seen`]).
    pub mark: u64,
    /// The lowest first; their ids differ.
    pub layers: Vec<Layer>,
    /// What a screen reader finds here, and what an act tells by its id; of two under the pointer the
    /// later. Answer with the `Arc` answered before until they change.
    pub named: Arc<[Named]>,
    /// Of a canvas in a panel, outside its areas. Over the page each area says its own.
    pub pointer: PointerShape,
    /// Where the mouse is the canvas's over the page, whatever tool is in the hand; of two under the
    /// pointer the later. Everywhere else, and where something of View's own is to be taken hold of, it
    /// is the page's. In a panel, where the mouse is the canvas's everywhere, an area gives its shape of
    /// the pointer alone.
    pub areas: Arc<[Area]>,
}

/// A rectangle of the canvas with the mouse of its own ([`Canvas::areas`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    /// Left, top, right, bottom, in logical pixels from the canvas's top left, whatever the page does;
    /// the wrong way round it is put in order.
    pub rect: [f64; 4],
    /// Over it, and in a press that began in it.
    pub pointer: PointerShape,
}

/// What a layer lies on.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Over {
    /// The canvas: it stands still as the page moves.
    #[default]
    Canvas,
    /// The page: it goes with it in every frame. Where there is no page, in a panel too, the layer is
    /// not drawn.
    Page,
}

/// Things that move together.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: u32,
    /// Its own transform: x' = a·x + c·y + e, y' = b·x + d·y + f, into logical pixels from the
    /// canvas's top left; on a layer of the page into the page's default user space, which View lays by
    /// the present [`PageAt::map`].
    pub at: [f64; 6],
    /// Answer with the `Arc` answered before until the content changes: it is what tells the base
    /// that nothing has to be drawn anew.
    pub things: Arc<[Thing]>,
    pub over: Over,
    /// Nothing of the layer is drawn outside it: left, top, right, bottom, in logical pixels from the
    /// canvas's top left whatever the layer lies on, each side taken to a whole pixel of the display;
    /// the wrong way round it is put in order. Moved, it asks no new image; but the layer is recorded
    /// anew as its cut or its transform on the screen changes, which one picture hardly feels and
    /// thousands of outlines do.
    pub cut: Option<[f64; 4]>,
}

/// Empty, where the canvas is: six zeros would draw nothing and say nothing.
impl Default for Layer {
    fn default() -> Layer {
        Layer {
            id: 0,
            at: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            things: Arc::default(),
            over: Over::Canvas,
            cut: None,
        }
    }
}

/// One thing of a layer, drawn over those before it. Points, rectangles and images follow the
/// layer's transform; the width of a line, the size of a text and the radius of a corner do not,
/// and a text stands upright. Each kind is a structure that turns into it by `.into()`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    Rect(Rect),
    Path(Path),
    Picture(Picture),
    Text(Text),
    Ground(Ground),
}

impl From<Rect> for Thing {
    fn from(rect: Rect) -> Thing {
        Thing::Rect(rect)
    }
}

impl From<Path> for Thing {
    fn from(path: Path) -> Thing {
        Thing::Path(path)
    }
}

impl From<Picture> for Thing {
    fn from(picture: Picture) -> Thing {
        Thing::Picture(picture)
    }
}

impl From<Text> for Thing {
    fn from(text: Text) -> Thing {
        Thing::Text(text)
    }
}

impl From<Ground> for Thing {
    fn from(ground: Ground) -> Thing {
        Thing::Ground(ground)
    }
}

/// A rectangle: filled, outlined or both; with neither nothing is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left, top, right, bottom; the wrong way round it is put in order.
    pub rect: [f64; 4],
    /// With the corners of the look ([`SizeName::Corners`]).
    pub round: bool,
    pub fill: Option<Paint>,
    pub line: Option<Line>,
}

/// An outline: filled by the non-zero rule, drawn as a line or both; with neither nothing is seen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub steps: Arc<[Step]>,
    pub fill: Option<Paint>,
    pub line: Option<Line>,
}

/// A step of an outline, as a PDF's path has them.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move([f64; 2]),
    Line([f64; 2]),
    /// The two points that draw it, then its end.
    Curve([f64; 2], [f64; 2], [f64; 2]),
    Close,
}

/// An image stretched to a rectangle. Its alpha is straight, and however it is turned no rim of the
/// color its clear ground hides comes round it. Mirrored it is by [`Layer::at`] alone.
///
/// Over the page an image is kept in squares of 256 pixels, each of which takes the same room on the
/// graphics card however little of it the image fills. That room is the page's too, and what finds none is
/// not drawn: many small marks are one [`Image`] laid many times, or outlines, not an image each.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub image: Arc<Image>,
    /// Left, top, right, bottom; the wrong way round it is put in order.
    pub rect: [f64; 4],
}

impl Picture {
    pub fn new(image: Arc<Image>, rect: [f64; 4]) -> Picture {
        Picture { image, rect }
    }
}

/// One line of text whose corner `from` stands at the point.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub at: [f64; 2],
    pub from: Corner,
    pub text: String,
    pub role: TextRole,
    pub paint: Paint,
}

/// The ground of a thing of the base's own look, painted by the base as its own are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ground {
    /// Left, top, right, bottom; the wrong way round it is put in order.
    pub rect: [f64; 4],
    pub of: GroundOf,
    pub state: State,
    /// The arrows are at it: the base draws its ring.
    pub focus: bool,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroundOf {
    #[default]
    Row,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Middle,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Look(ColorName),
    /// The color is the thing itself, an ink for one: RGBA, straight alpha, sRGB.
    Data([u8; 4]),
}

/// The main text's.
impl Default for Paint {
    fn default() -> Paint {
        Paint::Look(ColorName::Text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub paint: Paint,
    pub wide: SizeName,
    pub dashed: bool,
}

/// A thin one between two parts.
impl Default for Line {
    fn default() -> Line {
        Line {
            paint: Paint::Look(ColorName::Line),
            wide: SizeName::Hair,
            dashed: false,
        }
    }
}

/// A part of a layer with a name: a screen reader finds it, and an act on it tells its id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Named {
    /// Their ids differ over the whole canvas.
    pub id: u32,
    /// The layer it goes with ([`Layer::id`]).
    pub layer: u32,
    /// In the layer's numbers.
    pub rect: [f64; 4],
    pub role: Role,
    pub name: String,
    pub state: State,
    /// The arrows are at it, so the reader says it while the canvas has the focus. One at most.
    pub focus: bool,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Button,
    Row,
    Image,
}

/// What was done on the canvas, or came to it. A point is in logical pixels from the canvas's top
/// left, whatever the page does; [`Place::on_page`] takes it to the page.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// A button went down; until [`Act::End`] or [`Act::Cancel`] every move comes here. Over the page
    /// the primary one alone, in an area.
    Down(Press),
    /// A move with the button held, or other modifiers with the pointer at rest.
    Step(Press),
    /// The button was let go.
    End(Press),
    /// The pointer was taken away in a press, or the canvas went away under it, or over the page Escape
    /// was pressed: what the press did is to go back. [`Answer::run`] is not done.
    Cancel(Press),
    /// The second press of a double click and each quick one after it, in place of an [`Act::Down`]. No
    /// end of it comes, and until the button is let go a move comes as [`Act::Over`]. Never told over the
    /// page: there every press is an [`Act::Down`].
    Double(Press),
    /// A move outside a press that began with [`Act::Down`], or other modifiers with the pointer at
    /// rest.
    Over(Hover),
    /// The pointer left, or the canvas went away under it.
    Leave,
    /// Never told over the page, which goes by it: [`Act::Placed`] comes.
    Wheel(Wheel),
    /// As [`Act::Wheel`].
    Pinch(Pinch),
    /// A key, while the canvas has the focus. Take those the part has a use for and no others: one not
    /// taken goes on to the shortcuts of the window, and one taken never reaches them. The arrows are
    /// `Left`, `Right`, `Up` and `Down`. Tab never comes: it goes out of the canvas. Never told over the
    /// page: the keys stay with the document.
    Key(KeyEvent),
    /// The keys come here from now on, or no longer. Never told over the page.
    Focus(bool),
    /// The canvas has another size, or the display another scale.
    Sized,
    /// [`Waker::wake`] was called, once or several times.
    Woke,
    /// A screen reader presses a named part; never one that is [`State::Off`].
    Named(u32),
    /// [`Place::page`] is another: the page was scrolled, zoomed or turned, is another one, or cannot be
    /// read. Once for all that changed in a turn, after the layers of the page lie by it. An
    /// [`Act::Sized`] may come beside it, in either order.
    Placed,
}

/// A press and what came of it.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    /// Now, past the canvas's edge as well.
    pub at: [f64; 2],
    /// Where it was pressed.
    pub from: [f64; 2],
    /// It went further than a click's shake.
    pub dragged: bool,
    pub button: PointerButton,
    /// As they are now.
    pub mods: Mods,
    /// The named part under the press.
    pub on: Option<u32>,
    /// [`Canvas::mark`] of what was on the screen at the press.
    pub seen: u64,
}

impl Press {
    /// The primary button pressed at a point, with no modifier and on no named part.
    pub fn new(at: [f64; 2]) -> Press {
        Press {
            at,
            from: at,
            dragged: false,
            button: PointerButton::Primary,
            mods: Mods::default(),
            on: None,
            seen: 0,
        }
    }
}

/// The pointer over the canvas, outside a press that began with [`Act::Down`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hover {
    pub at: [f64; 2],
    /// The named part under it.
    pub on: Option<u32>,
    pub mods: Mods,
}

impl Hover {
    /// Over no named part, with no modifier.
    pub fn new(at: [f64; 2]) -> Hover {
        Hover {
            at,
            on: None,
            mods: Mods::default(),
        }
    }
}

/// A turn of the wheel, or two fingers on a trackpad.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    pub at: [f64; 2],
    /// How far what is under the pointer is to go, logical pixels.
    pub by: [f64; 2],
    pub mods: Mods,
}

impl Wheel {
    /// With no modifier.
    pub fn new(at: [f64; 2], by: [f64; 2]) -> Wheel {
        Wheel {
            at,
            by,
            mods: Mods::default(),
        }
    }
}

/// Two fingers that go apart or together.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinch {
    pub at: [f64; 2],
    /// The factor's change, 0.1 for 10 % larger.
    pub by: f64,
    pub mods: Mods,
}

impl Pinch {
    /// With no modifier.
    pub fn new(at: [f64; 2], by: f64) -> Pinch {
        Pinch {
            at,
            by,
            mods: Mods::default(),
        }
    }
}

/// What the part did with an act.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    /// False for a turn of the wheel, a pinch or a key leaves it to what the canvas stands in.
    pub taken: bool,
    /// Something changed: [`Part::show`] is to be asked.
    pub show: bool,
    /// One command, which goes the way of a pressed button's: one step of Undo, and a refusal is said
    /// where those are.
    pub run: Option<Invocation>,
}

impl Answer {
    /// It had no use for the act.
    pub fn passed() -> Answer {
        Answer::default()
    }

    /// It took the act, and nothing is to be shown.
    pub fn taken() -> Answer {
        Answer {
            taken: true,
            ..Answer::default()
        }
    }

    /// It took the act, and the canvas changed.
    pub fn shown() -> Answer {
        Answer {
            taken: true,
            show: true,
            run: None,
        }
    }
}

/// "I have something new", said from any thread: the part is told [`Act::Woke`] on the windows' one.
/// Several calls before it make one, and a call while the canvas is not shown is kept until it is.
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    /// What `wake` does: View's own rings its windows, a check's counts the calls.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Waker {
        Waker(Arc::new(wake))
    }

    pub fn wake(&self) {
        (self.0)();
    }
}
