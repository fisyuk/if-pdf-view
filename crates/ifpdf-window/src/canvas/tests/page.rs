//! The checks of a canvas over the page: the page's surface
//! with the widget of a program on it.

use ifpdf_page::over::OverPage;
use ifpdf_page::shown::{Linked, Shown};
use ifpdf_view_commands::{
    Askew, DeeperShown, Mark, Orientation, PageSheet, Popup, Reticle, Shape, Space, Style, Text,
    Tilt, Units,
};
use ifpdf_view_document::testing::boxed_pages_pdf;
use ifpdf_view_drawing::{EngineRender, PageBoxes, Region, ShownBox, ShownRect, ViewImage};
use ifpdf_view_extension::canvas::Over;

use masonry_testing::assert_render_snapshot;

use super::*;
use crate::surface::Surface;
use crate::view::SURFACE;
use crate::view::tests::{File, Stub, three_pages};

/// A program with a canvas over the page and one command, which tells its window to the others.
#[derive(Clone)]
pub(super) struct Cover {
    id: &'static str,
    ran: Ran,
}

/// The windows the command of a [`Cover`] ran for.
pub(super) type Ran = Arc<Mutex<Vec<Option<u64>>>>;

impl wire::Guest for Cover {
    fn declare(&self) -> wire::Declaration {
        let name = format!("{}-name", self.id);
        let run = format!("{}.run", self.id);
        let title = format!(
            "command-{}-run = Lay It\n    .description = Lays it.\n",
            self.id
        );
        wire::Declaration {
            about: wire::About {
                id: self.id.to_string(),
                version: "1.0".to_string(),
                author: "The Shop".to_string(),
                name: name.clone(),
                about: name.clone(),
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: format!("{name} = The Cover\n{title}"),
            }],
            commands: vec![wire::CommandDecl {
                id: run,
                settings: json!({ "type": "object" }),
                output: json!({ "type": "object" }),
                ..wire::CommandDecl::default()
            }],
            ..wire::Declaration::default()
        }
    }

    fn handle(
        &mut self,
        _: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let wire::Request::Run { window, .. } = request else {
            return Ok(wire::Response::Done);
        };
        self.ran.lock().expect("whole").push(window);
        Ok(wire::Response::Output(json!({})))
    }
}

/// A program of the name `id` that lays the canvas of a board over each page, put into `registrar`.
pub(super) fn cover(
    registrar: &mut Registrar,
    id: &'static str,
    board: impl Fn(CanvasAt) -> Board + Send + Sync + 'static,
) -> Ran {
    let own: OwnPart = Box::new(move |registrar| {
        let make = move |at: CanvasAt| Box::new(OnBoard(board(at))) as Box<dyn Part>;
        let name = Text::Key(ifpdf_view_commands::TextKey::message(format!("{id}-name")));
        registrar.page_canvas(name, Box::new(make))
    });
    let ran = Ran::default();
    let guest = Cover {
        id,
        ran: Arc::clone(&ran),
    };
    let guest = Arc::new(move || Box::new(guest.clone()) as Box<dyn wire::Guest>);
    (registrar.guest_module_with(guest, own)).expect("it registers");
    ran
}

/// View with a program that lays the canvas of a board over the page.
fn covered(board: impl Fn(CanvasAt) -> Board + Send + Sync + 'static) -> Registrar {
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).expect("View registers");
    cover(&mut registrar, "cover", board);
    registrar
}

/// The page's surface some way from the left of a window, with a canvas over it or none.
struct Stage {
    harness: TestHarness<Flex>,
    surface: WidgetId,
    over: Vec<OverPage>,
    parts: CanvasParts,
}

impl Stage {
    fn new(board: &Board, left: f64, scale: f64) -> Stage {
        let own = board.clone();
        let registrar = covered(move |_| own.clone());
        let parts = registrar.canvas_parts(Arc::new(|| {}));
        let mut bench = bench_at("Cover", registrar, Arc::new(Stub), (600, 400), 1.0, None);
        let file = File::new("canvas-over-the-page", &three_pages());
        bench.open(file.path());
        let over = bench.shell.shown(bench.window).canvases;
        assert_eq!(over.len(), 1, "a canvas over the page");
        board.take();
        board.order();

        let surface = NewWidget::new(Surface::new(crate::page_ties::makes()));
        let id = surface.id();
        let root = Flex::row()
            .with_fixed(NewWidget::new(SizedBox::empty().width(left.px())))
            .with(surface, 1.0);
        let mut params = TestHarnessParams::default();
        params.window_size = (700, 500).into();
        params.scale_factor = scale;
        Stage {
            harness: TestHarness::create_with(default_property_set(), NewWidget::new(root), params),
            surface: id,
            over,
            parts,
        }
    }

    /// As a turn of the program's window: the surface, then the parts of its canvases.
    fn show(&mut self, shown: &Shown) {
        let shown = Shown {
            canvases: self.over.clone(),
            page_document: 1,
            ..shown.clone()
        };
        (self.harness).edit_widget_with_id(self.surface, |mut surface| {
            Surface::set(&mut surface.downcast(), &shown, &Texts::new());
        });
        let canvases = self.canvases();
        let tree = self.harness.render_root();
        tend(
            tree,
            canvases,
            &self.parts,
            Platform::Linux,
            &Pressing::default(),
        );
    }

    fn canvases(&self) -> Vec<WidgetId> {
        let surface = self.harness.get_widget_with_id(self.surface);
        let surface = surface.downcast::<Surface>().expect("the surface");
        surface.inner().canvases().collect()
    }

    fn canvas(&self) -> WidgetId {
        self.canvases()[0]
    }

    /// The window's pixels, and how many are in a row.
    fn pixels(&mut self) -> (Vec<[u8; 4]>, usize) {
        let frame = self.harness.render();
        let row = frame.width() as usize;
        (frame.pixels().map(|pixel| pixel.0).collect(), row)
    }
}

/// The whole pixels that hold all pixels of a kind: left, top, right, bottom.
fn bounds((pixels, row): &(Vec<[u8; 4]>, usize), kind: impl Fn([u8; 4]) -> bool) -> [f64; 4] {
    let mut found = [f64::INFINITY, f64::INFINITY, 0.0, 0.0];
    for at in pixels.iter().enumerate().filter(|(_, own)| kind(**own)) {
        let (x, y) = ((at.0 % row) as f64, (at.0 / row) as f64);
        found = [
            found[0].min(x),
            found[1].min(y),
            found[2].max(x + 1.0),
            found[3].max(y + 1.0),
        ];
    }
    assert!(found[2] > 0.0, "it is there");
    found
}

/// The square both the page and the canvas have on it, in the page's default user space.
const SQUARE: [f64; 4] = [60.0, 70.0, 130.0, 140.0];


#[derive(Clone)]
struct Lies {
    left: f64,
    display: f64,
    ppi: u32,
    /// Added to the place of the page in the surface, logical pixels.
    shift: f64,
    orientation: Orientation,
    sides: [f64; 2],
    /// The page stands on its sheet's bottom row.
    bottom: bool,
    device: [f64; 6],
}

impl Lies {
    fn plain() -> Lies {
        Lies {
            left: 0.0,
            display: 1.0,
            ppi: 108,
            shift: 0.0,
            orientation: Orientation::default(),
            sides: [300.0, 200.0],
            bottom: true,
            device: [1.0, 0.0, 0.0, -1.0, 0.0, 200.0],
        }
    }

    /// The page as the renderer gives it: white, its square red, a pixel by what of it lies in the
    /// square.
    fn shown(&self) -> Shown {
        let to = f64::from(self.ppi) / 72.0;
        let [width, height] = self.sides.map(|side| (side * to).ceil() as u32);
        let region = Region {
            x: 0,
            y: 0,
            width,
            height,
        };
        let field = ifpdf_view_drawing::Field::page((width, height));
        let mut picture = ViewImage::new(1, self.ppi, field, region);
        let down = match self.bottom {
            true => f64::from(height) - self.sides[1] * to,
            false => 0.0,
        };
        let points = Rect::new(SQUARE[0], SQUARE[1], SQUARE[2], SQUARE[3]);
        let points = Affine::new(self.device).transform_rect_bbox(points);
        let red = points.scale_from_origin(to) + Vec2::new(0.0, down);
        for (index, pixel) in picture.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (index as u32 % width, index as u32 / width);
            let own = Rect::from_origin_size((f64::from(x), f64::from(y)), (1.0, 1.0));
            let inside = own.intersect(red).area();
            let other = (255.0 - 255.0 * inside).round() as u8;
            *pixel = [255, other, other, 255];
        }
        Shown {
            document: true,
            pictures: vec![Arc::new(picture)],
            ppi: self.ppi,
            sheet: Some(PageSheet {
                sides: (width, height),
                bottom: self.bottom,
            }),
            scale: to / self.display,
            origin: [20.0 + self.shift, 15.0 + self.shift],
            orientation: self.orientation,
            page: Some(self.sides),
            paper: [255; 3],
            area: (700.0, 500.0, self.display),
            page_number: 1,
            device: Some(self.device),
            ..Shown::default()
        }
    }


    fn within_a_pixel() -> Lies {
        Lies {
            left: 33.3,
            display: 1.25,
            ppi: 135,
            shift: 0.25,
            ..Lies::plain()
        }
    }
}

/// The page's point under a point of the window in whole pixels of the display, as the part has it.
fn on_page(stage: &mut Stage, board: &Board, at: [f64; 2]) -> [f64; 2] {
    let canvas = stage.canvas();
    let scale = stage.harness.render_root().scale_factor();
    let corner = in_window(&stage.harness, canvas, [0.0, 0.0]);
    let at = [at[0] / scale - corner.x, at[1] / scale - corner.y];
    board.told().asks = Some(at);
    board.change(&mut stage.harness, canvas, |_| {});
    let (point, back) = board.told().answered.take().expect("there is a page");
    assert!((back[0] - at[0]).hypot(back[1] - at[1]) < 1e-6, "{back:?}");
    point
}

/// a layer over the page lies on it in every frame, by whatever way the page is laid: none of the
/// page's square shows beside the program's, for its edges are covered as much by the one as by the
/// other, and round it the picture is the same at each part of a pixel.
#[test]
fn a_layer_lies_on_its_page_in_every_frame() {
    let plain = Lies::plain;
    let quarters = (0..4).map(|quarter| Lies {
        shift: f64::from(quarter) / 4.0,
        ..plain()
    });
    let lies = quarters.chain([
        Lies {
            ppi: 153,
            ..plain()
        },
        Lies {
            orientation: Orientation::default().turned(1).mirror(),
            ..plain()
        },
        // `/Rotate 90`, the box shown from (30, 20) to (230, 320).
        Lies {
            device: [0.0, 1.0, 1.0, 0.0, -20.0, -30.0],
            ..plain()
        },
        Lies {
            sides: [300.0, 200.4],
            device: [1.0, 0.0, 0.0, -1.0, 0.0, 200.4],
            ..plain()
        },
        Lies {
            sides: [300.0, 200.4],
            device: [1.0, 0.0, 0.0, -1.0, 0.0, 200.4],
            bottom: false,
            ..plain()
        },
        Lies::within_a_pixel(),
    ]);
    let square = form::Rect {
        rect: SQUARE,
        fill: Some(Paint::Data([0, 0, 255, 255])),
        ..form::Rect::default()
    };
    let mut stage: Option<(Stage, Board)> = None;
    let mut cuts: Vec<Vec<[u8; 4]>> = Vec::new();
    for (row, lies) in lies.enumerate() {
        // The quarters are one page scrolled, every other row a page of its own.
        let (stage, board) = match &mut stage {
            Some(stage) if row < 4 => stage,
            stage => {
                let board = Board::of(vec![square.into()], PLAIN);
                board.told().canvas.layers[0].over = Over::Page;
                let made = Stage::new(&board, lies.left, lies.display);
                stage.insert((made, board))
            }
        };
        stage.show(&lies.shown());
        let frame = stage.pixels();
        // A pixel the two cover by the same part `a` has 1 - a of red left and its square of green; one
        // where the page's square covers more has less green.
        let shows = (frame.0.iter()).filter(|[red, green, ..]| {
            let left = f64::from(*red) / 255.0;
            f64::from(*green) < 255.0 * left * left - 6.0
        });
        assert_eq!(shows.count(), 0, "the page's square shows in row {row}");
        let [left, top, right, bottom] = bounds(&frame, |[red, _, blue, _]| blue > red);

        let corners = [[left, top], [right, bottom]].map(|at| on_page(stage, board, at));
        let found = [
            corners[0][0].min(corners[1][0]),
            corners[0][1].min(corners[1][1]),
            corners[0][0].max(corners[1][0]),
            corners[0][1].max(corners[1][1]),
        ];
        // The square's edge is within the pixel it was found in.
        let pixel = 72.0 / f64::from(lies.ppi) + 1e-6;
        let near = found.iter().zip(SQUARE).all(|(a, b)| (a - b).abs() < pixel);
        assert!(near, "{found:?} in row {row}");

        if row < 4 {
            let round = |x: usize, y: usize| frame.0[y * frame.1 + x];
            let rows = top as usize - 9..bottom as usize + 9;
            let columns = left as usize - 9..right as usize + 9;
            cuts.push(
                rows.flat_map(|y| columns.clone().map(move |x| round(x, y)))
                    .collect(),
            );
        }
    }
    for cut in &cuts[1..] {
        let pairs = cut.as_flattened().iter().zip(cuts[0].as_flattened());
        let most = pairs.map(|(a, b)| a.abs_diff(*b)).max();
        assert!(most <= Some(2), "it moves against its page by {most:?}");
    }

    // Where the boxes of the page cannot be read nothing lies on it.
    let (mut stage, board) = stage.expect("the last row's");
    let mut shown = Lies::within_a_pixel().shown();
    shown.device = None;
    stage.show(&shown);
    let blue = |[red, _, blue, _]: [u8; 4]| blue > red;
    assert!(!stage.pixels().0.into_iter().any(blue));
    stage.show(&Lies::within_a_pixel().shown());
    assert!(stage.pixels().0.into_iter().any(blue));
    assert_eq!(board.take().len(), 4, "a call and another place, twice");

    // At an angle it is told the rectangle it is told upright: the page's own space does not turn.
    //
    let mut shown = Lies::within_a_pixel().shown();
    let upright = board.told().page.expect("there is a page");
    let sides = shown.page.expect("a page");
    let tilt = Tilt::of(10_000).expect("within 45 degrees");
    let turned = Affine::new(tilt.affine(sides)) * Affine::new(shown.device.expect("its map"));
    shown.askew = Some(Askew { tilt, sides });
    shown.page = Some(tilt.size(sides));
    shown.device = Some(turned.as_coeffs());
    stage.show(&shown);
    stage.pixels();
    let slanted = board.told().page.expect("there is a page");
    assert_ne!(slanted.map, upright.map, "it is turned");
    let near = |(a, b): (f64, f64)| (a - b).abs() < 1e-6;
    let pairs = slanted.shown.into_iter().zip(upright.shown);
    assert!(pairs.clone().all(near), "{slanted:?}, not {upright:?}");
}

/// a page at 10 degrees with its boxes shown, a mark of its own points and the surround
/// at its corners; then the moment after a step to 20 degrees, when the picture drawn at 10 lies
/// turned under the first tiles drawn at 20. Defects: white corners; seams between slanted pieces;
/// frames and marks left upright or beside what they stand for; the old picture beside the new one.
#[test]
fn a_page_stands_at_an_angle() {
    // The trim box has a line of its own in the page, and lines through it run on from the old
    // picture into the new one.
    let content = "1 0.9 0.6 rg 0 0 300 200 re f 0.1 0.4 0.7 rg 60 70 70 70 re f \
        0.5 w 0.8 0 0 RG 20.25 20.25 259.5 159.5 re S 0.5 w 0 G \
        0 100 m 300 100 l 150 0 m 150 200 l 0 0 m 300 200 l S \
        q 60 0 0 40 190 120 cm BI /W 2 /H 2 /CS /G /BPC 8 /I true ID \x00\x7f\x7f\x00 EI Q";
    let boxes = "/MediaBox [0 0 300 200] /BleedBox [10 10 290 190] /TrimBox [20 20 280 180]";
    let pdf = boxed_pages_pdf(&[(boxes.into(), "<< >>".into(), content.into())]);
    let file = File::new("page-at-an-angle", &pdf);
    let mut registrar = Registrar::new();
    registrar.add(&ViewExtension).expect("View registers");
    let render = Arc::new(EngineRender);
    let mut bench = bench_at("ifPDF View", registrar, render, (600, 480), 1.0, None);
    bench.open(file.path());
    bench.run("view.boxes", json!({}));
    let mark = Mark {
        space: Space::Page(1),
        shape: Shape::Rectangle {
            left: 60.0,
            bottom: 70.0,
            right: 130.0,
            top: 140.0,
        },
        style: Style::Color([204, 0, 204]),
    };
    let turned = |bench: &mut Bench, thousandths: i32| {
        let tilt = Tilt::of(thousandths).expect("within 45 degrees");
        let window = bench.window;
        (bench.shell.session_mut()).look(window, None, |orientation, _| (orientation, tilt));
        bench.settle();
        let mut shown = bench.shell.shown(window);
        assert_eq!(shown.askew.map(|askew| askew.tilt), Some(tilt));
        assert!(shown.pictures.iter().all(|picture| picture.tilt == tilt));
        shown.overlay.push(mark.clone());
        shown
    };
    let show = |bench: &mut Bench, shown: &Shown| {
        (bench.harness).edit_widget(SURFACE, |mut surface| {
            Surface::set(&mut surface, shown, &Texts::new());
        });
    };
    let before = turned(&mut bench, 10_000);
    show(&mut bench, &before);
    assert_render_snapshot!(bench.harness, "angle_1_ten_degrees");

    let mut after = turned(&mut bench, 20_000);
    let [new] = &after.pictures[..] else {
        panic!("one picture of the page at rest");
    };
    // The left half of it came.
    let mut half = ViewImage::clone(new);
    half.region.width /= 2;
    let [row, kept] = [new.region.width, half.region.width].map(|side| side as usize * 4);
    half.rgba = (new.rgba.chunks_exact(row))
        .flat_map(|row| &row[..kept])
        .copied()
        .collect();
    after.pictures = before.pictures.clone();
    after.pictures.push(Arc::new(half));
    show(&mut bench, &after);
    assert_render_snapshot!(bench.harness, "angle_2_first_tiles");
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];

/// a picture made in the pixels of the map, drawn by its slots, stays pixel for pixel as the page is scrolled, and on
/// its place of the page as it is zoomed.
#[test]
fn a_picture_made_by_the_map_stays_sharp() {
    let board = Board::new(Canvas::default());
    let lies = Lies::within_a_pixel();
    let mut stage = Stage::new(&board, lies.left, lies.display);
    let mut shown = lies.shown();
    // Nothing of the page is black or green.
    shown.pictures.clear();
    stage.show(&shown);

    // 261 by 259 pixels, black and white by turns, with a green one at two corners: more than one of
    // the page's slots both ways.
    let size = [261_u32, 259];
    let page = board.told().page.expect("there is a page");
    let green = [0, 255, 0, 255];
    let pixels = (0..size[0] * size[1]).flat_map(|at| match at {
        0 => green,
        at if at + 1 == size[0] * size[1] => green,
        at if at % 2 == 0 => BLACK,
        _ => WHITE,
    });
    let pixels: Vec<u8> = pixels.collect();
    let image = wire::Image::new(size[0], size[1], Arc::new(pixels)).expect("an image");
    let [x, y] = [page.seen[0] + 90.0, page.seen[1] + 70.0].map(f64::round);
    let rect = [x, y, x + f64::from(size[0]), y + f64::from(size[1])];
    let canvas = stage.canvas();
    board.change(&mut stage.harness, canvas, |canvas| {
        canvas.layers = vec![Layer {
            id: 1,
            over: Over::Page,
            at: page.by_pixels(),
            things: [Picture::new(image, rect).into()].into(),
            ..Layer::default()
        }];
    });
    counted();
    let is_green = |[red, green, _, _]: [u8; 4]| green > red.saturating_add(120);
    let sharp = |stage: &mut Stage| {
        let frame = stage.pixels();
        let at = bounds(&frame, is_green);
        assert_eq!([at[2] - at[0], at[3] - at[1]], size.map(f64::from));
        for index in 1..size[0] * size[1] - 1 {
            let (x, y) = (index % size[0], index / size[0]);
            let at = (at[1] as u32 + y) as usize * frame.1 + (at[0] as u32 + x) as usize;
            let wanted = if index % 2 == 0 { BLACK } else { WHITE };
            let off = frame.0[at].iter().zip(wanted).map(|(a, b)| a.abs_diff(b));
            assert!(off.max() <= Some(1), "{:?} at {x}, {y}", frame.0[at]);
        }
        at
    };
    let stood = sharp(&mut stage);
    assert_eq!(stood, rect);
    shown.origin[1] += 7.25;
    shown.origin[0] -= 7.25;
    stage.show(&shown);
    let moved = sharp(&mut stage);
    assert!((stood[1] + 9.0..stood[1] + 10.5).contains(&moved[1]));
    assert!((stood[0] - 9.5..stood[0] - 8.0).contains(&moved[0]));
    let once = Counted {
        recorded: [(1, 1)].into(),
        images: 0,
    };
    assert_eq!(counted(), once);

    // Recorded anew with its slots out of sight, it is whole as the page comes back.
    shown.origin[0] -= 300.0;
    stage.show(&shown);
    board.change(&mut stage.harness, canvas, |canvas| {
        canvas.layers[0].things = canvas.layers[0].things.to_vec().into();
    });
    stage.pixels();
    shown.origin[0] += 300.0;
    stage.show(&shown);
    assert_eq!(sharp(&mut stage), moved);

    let corners = |stage: &mut Stage| {
        let frame = stage.pixels();
        let at = bounds(&frame, is_green);
        [[at[0], at[1]], [at[2], at[3]]].map(|at| on_page(stage, &board, at))
    };
    let before = corners(&mut stage);
    shown.scale *= 1.5;
    shown.ppi = shown.ppi * 3 / 2;
    shown.sheet = None;
    stage.show(&shown);
    let after = corners(&mut stage);
    let pixel = 72.0 / f64::from(shown.ppi) + 1e-6;
    let (before, after) = (before.as_flattened(), after.as_flattened());
    let near = before.iter().zip(after).all(|(a, b)| (a - b).abs() < pixel);
    assert!(near, "{before:?}, {after:?}");
}

/// a picture laid to a border and cut there: left of it every pixel is the page's, right of it
/// the picture's, the image is handed over once, and nothing beside is recorded anew.
#[test]
fn a_cut_stands_between_two_pixels() {
    let green = [0, 200, 0, 255];
    let image = wire::Image::new(8, 8, Arc::new(green.repeat(64))).expect("an image");
    let lies = Lies::within_a_pixel();
    let mut shown = lies.shown();
    shown.pictures.clear();
    let whole = [0.0, 0.0, 300.0, 200.0];
    let outlines = (0..400).map(|at| {
        let path = Path {
            steps: [
                Step::Move([10.0, 10.0]),
                Step::Line([20.0, 10.0 + f64::from(at) / 10.0]),
            ]
            .into(),
            line: Some(Line {
                paint: Paint::Data(RED),
                ..Line::default()
            }),
            ..Path::default()
        };
        Thing::from(path)
    });
    let layer = |id, things: Vec<Thing>| Layer {
        id,
        over: Over::Page,
        things: things.into(),
        ..Layer::default()
    };
    let board = Board::new(Canvas {
        layers: vec![
            layer(1, vec![Picture::new(image, whole).into()]),
            layer(2, outlines.collect()),
        ],
        ..Canvas::default()
    });
    let mut stage = Stage::new(&board, lies.left, lies.display);
    counted();
    stage.show(&shown);
    stage.pixels();
    let first = counted();
    assert_eq!((first.images, first.recorded[&2]), (1, 1));

    let canvas = stage.canvas();
    let corner = in_window(&stage.harness, canvas, [0.0, 0.0]);
    for step in 0..20 {
        let border = 300.0 - 7.3 * f64::from(step);
        board.change(&mut stage.harness, canvas, |canvas| {
            canvas.layers[0].cut = Some([border, 0.0, 1000.0, 1000.0]);
        });
        let (pixels, row) = stage.pixels();
        let edge = ((corner.x + border) * lies.display).round() as usize;
        let line = &pixels[150 * row..151 * row];
        let page = 100..edge;
        assert!(line[page].iter().all(|pixel| *pixel == WHITE), "{border}");
        assert!(
            line[edge..600].iter().all(|pixel| *pixel == green),
            "{border}"
        );
    }
    let cut = Counted {
        recorded: [(1, 20)].into(),
        images: 0,
    };
    assert_eq!(counted(), cut);
}

/// what the surface draws over a canvas is drawn anew whenever what lies under it is: with an
/// empty canvas there every picture is the one without it.
#[test]
fn an_empty_canvas_changes_no_picture() {
    let board = Board::new(Canvas::default());
    let mut stages = [(); 2].map(|()| Stage::new(&board, 0.0, 1.0));
    stages[1].over.clear();
    let mut same = |what: &str, act: &mut dyn FnMut(&mut Stage)| {
        let [with, without] = &mut stages;
        let frames = [with, without].map(|stage| {
            act(stage);
            stage.pixels().0
        });
        assert!(frames[0] == frames[1], "{what}");
    };
    let page = Lies::plain().shown();
    let mut show = |what: &str, shown: &Shown| same(what, &mut |stage| stage.show(shown));
    show("the page", &page);

    let mark = |shape| Mark {
        space: Space::Surface,
        shape,
        style: Style::Color([204, 0, 0]),
    };
    let frame = Shape::Rectangle {
        left: 100.5,
        bottom: 200.5,
        right: 180.5,
        top: 120.5,
    };
    let label = Shape::Label {
        at: [200.0, 150.0],
        from: [150.0, 120.0],
        lines: vec![Text::Plain("12.5 mm".to_string())],
    };
    let text = |text: &str| Text::Plain(text.to_string());
    let popup = Popup {
        rows: Content::Label(text("Cyan 40")),
        width: 120.0,
        target: [100.0, 100.0, 112.0, 112.0],
        clear: vec![[100.0, 100.0, 112.0, 112.0]],
    };
    for (what, shown) in [
        (
            "a mark comes",
            Shown {
                overlay: vec![mark(frame)],
                ..page.clone()
            },
        ),
        ("a mark goes", page.clone()),
        (
            "a label",
            Shown {
                overlay: vec![mark(label)],
                ..page.clone()
            },
        ),
        (
            "a box of a tool",
            Shown {
                popup: Some(popup),
                ..page.clone()
            },
        ),
        ("they go", page.clone()),
        (
            "the veil",
            Shown {
                preparing: Some(0.4),
                ..page.clone()
            },
        ),
        ("the veil goes", page.clone()),
    ] {
        show(what, &shown);
    }

    let side = ([0.0, 0.0, 300.0, 200.0], [true, false, false, false]);
    let seams = Shown {
        seams: Some([0, 160, 0]),
        seam_places: [vec![0.0, 300.0], vec![0.0, 200.0]],
        stage: Some([-50.0, -20.0, 350.0, 220.0]),
        ..page.clone()
    };
    show("seam lines", &seams);
    show(
        "a side under the pointer",
        &Shown {
            lit: Some(side),
            ..seams.clone()
        },
    );
    show(
        "a side held",
        &Shown {
            side: Some(side),
            ..seams.clone()
        },
    );
    show("no side", &seams);

    let lens = DeeperShown {
        ppi: 864,
        times: 8,
        sheet: None,
        corner: [-600, -600],
        aim: [60.5, 60.5],
        at: [170.0, 160.0],
        pointer: None,
        line: None,
        units: Units::Millimeters,
        reticle: Reticle::Crosshair,
        pictures: Vec::new(),
    };
    show(
        "the lens",
        &Shown {
            deeper: Some(lens),
            ..page.clone()
        },
    );
    show("the lens goes", &page);
    for (what, alone) in [("linked files", false), ("one alone", true)] {
        let linked = Linked {
            alone,
            name: "Linked".to_string(),
            tip: "Linked".to_string(),
        };
        show(
            what,
            &Shown {
                linked: Some(linked),
                ..page.clone()
            },
        );
    }
    show("linked no more", &page);

    // The sizes of the boxes stand with the pointer at a line of one.
    let rect = |declared, [left, top, right, bottom]: [f64; 4]| ShownBox {
        rect: ShownRect {
            left,
            top,
            right,
            bottom,
        },
        declared,
    };
    let media = rect(false, [0.0, 0.0, 300.0, 200.0]);
    let boxes = PageBoxes {
        media,
        crop: media,
        bleed: media,
        trim: rect(true, [40.0, 40.0, 260.0, 160.0]),
        art: media,
        shown: media.rect,
        rotate: 0,
        user_unit: 1.0,
        device: Lies::plain().device,
    };
    show(
        "the boxes",
        &Shown {
            boxes: Some(boxes),
            ..page.clone()
        },
    );
    let at_line = Point::new(20.0 + 40.0 * 1.5, 150.0);
    same("no sizes", &mut |stage| {
        stage.harness.mouse_move(Point::new(300.0, 160.0))
    });
    same("the sizes", &mut |stage| stage.harness.mouse_move(at_line));
    same("the sizes go", &mut |stage| {
        stage.harness.mouse_move(Point::new(300.0, 160.0))
    });
    same("the sizes again", &mut |stage| {
        stage.harness.mouse_move(at_line)
    });
    same("the pointer is taken away", &mut |stage| {
        let cancel = PointerEvent::Cancel(PRIMARY_MOUSE);
        stage.harness.process_pointer_event(cancel);
    });
}
