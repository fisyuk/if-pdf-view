use std::sync::{Arc, LazyLock};

use ifpdf_view_drawing::{ScreenTable, screen_testing};
use masonry::imaging::record::{Glyph, Scene};
use masonry::imaging::{BlurredRoundedRect, Composite, Painter};
use masonry::kurbo::{Affine, Rect, Stroke};
use masonry::peniko::{
    Blob, Color, Fill, FontData, Gradient, ImageAlphaType, ImageData, ImageFormat, Style,
};
use masonry_winit::app::WindowId;

use super::{Area, KEPT, WHOLE, for_window, forget, screened, take_conversion};
use crate::renderer::Processor;
use crate::renderer::tests::harness_of_t14;

const WIDTH: u32 = 96;
const HEIGHT: u32 = 64;

/// A display with red and green changed over: a color that goes past the table is seen at once.
static SWAPPED: LazyLock<Arc<ScreenTable>> = LazyLock::new(|| {
    let table = ScreenTable::new(&screen_testing::swapped()).expect("a table");
    Arc::new(table.expect("the profile changes colors"))
});

/// `width` × `height` pixels of many colors, some of them seen through and some not seen.
fn picture(width: u32, height: u32) -> ImageData {
    let pixel = |n: u32| {
        let alpha = [255, 255, 128, 0][n as usize / 5 % 4];
        [(n * 7) as u8, (n / 3) as u8, (n * 31) as u8, alpha]
    };
    let pixels: Vec<u8> = (0..width * height).flat_map(pixel).collect();
    ImageData {
        data: Blob::new(Arc::new(pixels)),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width,
        height,
    }
}

/// Every kind of brush there is, in a fill, a stroke, glyphs and a blurred rectangle, its colors by
/// `color`, with `picture` in the middle.
fn scene(color: impl Fn(u8, u8, u8, u8) -> Color, picture: &ImageData) -> Scene {
    let mut scene = Scene::new();
    let mut painter = Painter::new(&mut scene);
    let whole = Rect::new(0.0, 0.0, f64::from(WIDTH), f64::from(HEIGHT));
    painter.fill_rect(whole, color(240, 200, 90, 255));
    let gradient = Gradient::new_linear((0.0, 0.0), (96.0, 0.0))
        .with_stops([color(200, 20, 60, 255), color(0, 90, 250, 128)]);
    painter.fill_rect(Rect::new(4.0, 2.0, 92.0, 12.0), &gradient);
    let outline = Rect::new(4.0, 18.0, 24.0, 38.0);
    (painter.stroke(outline, &Stroke::new(3.0), color(220, 40, 120, 255))).draw();
    painter.draw_image(picture, Affine::translate((30.0, 14.0)));
    painter.blurred_rounded_rect(BlurredRoundedRect {
        transform: Affine::IDENTITY,
        rect: Rect::new(60.0, 40.0, 90.0, 58.0),
        color: color(180, 0, 30, 200),
        radius: 3.0,
        std_dev: 2.0,
        composite: Composite::default(),
    });
    let font = FontData::new(Blob::new(Arc::new(masonry_testing::ROBOTO)), 0);
    let glyphs = [(40, 6.0), (57, 24.0)].map(|(id, x)| Glyph { id, x, y: 56.0 });
    (painter.glyphs(&font, color(10, 160, 40, 255)))
        .font_size(28.0)
        .draw(&Style::Fill(Fill::NonZero), glyphs);
    scene
}

/// The scene's pixels as a window of `areas` shows them.
fn drawn(scene: &Scene, areas: Vec<Area>) -> Vec<u8> {
    let window = WindowId::next();
    let pixels = for_window(window, areas, || {
        screened(&mut scene.clone(), |source| {
            let mut processor = Processor::default();
            (processor.draw(source, WIDTH, HEIGHT)).map(|pixels| pixels.to_vec())
        })
    });
    forget(window);
    pixels.expect("drawn")
}

fn area(rect: [u32; 4], table: Option<&Arc<ScreenTable>>) -> Area {
    let table = table.cloned();
    Area { rect, table }
}

/// a scene through a display's table is the scene of the converted
/// colors, and a report's picture asked for meanwhile stays as it is. Defects: a brush that goes past
/// the table, and a report in the colors of one display.
#[test]
fn every_brush_goes_through_the_table() {
    let table = &*SWAPPED;
    let own = picture(37, 29);
    let mut converted = own.data.data().to_vec();
    table.pixels(&mut converted, 37);
    let converted = ImageData {
        data: Blob::new(Arc::new(converted)),
        ..own.clone()
    };
    let through = |r, g, b, a| {
        let [r, g, b] = table.color([r, g, b].map(|v| f32::from(v) / 255.0));
        Color::new([r, g, b, f32::from(a) / 255.0])
    };
    let whole = WHOLE;
    let own = scene(Color::from_rgba8, &own);
    let got = drawn(&own, vec![area(whole, Some(table))]);
    let today = drawn(&own, vec![]);
    assert!(got != today, "the table changed nothing");
    assert!(got == drawn(&scene(through, &converted), vec![]));

    let shot = || {
        let mut harness = harness_of_t14(100, 70, 1.0);
        let mut processor = Processor::default();
        crate::renderer::snapshot(harness.render_root(), Color::WHITE, &mut processor)
            .expect("drawn")
    };
    let within = for_window(WindowId::next(), vec![area(whole, Some(table))], shot);
    assert!(within == shot());
}

/// a window's images are converted once, whatever other windows draw meanwhile, and nothing stays
/// of a source that is gone or of a window that is. Defects: a conversion at each step of a pan or at
/// each frame of windows that move together, and memory that grows.
#[test]
fn an_image_is_converted_once_and_not_kept_for_long() {
    let [one, other] = [(); 2].map(|()| WindowId::next());
    let whole = vec![area(WHOLE, Some(&SWAPPED))];
    let converted = |window, scene: &mut Scene| {
        for_window(window, whole.clone(), || screened(scene, |_| ()));
        take_conversion().expect("areas in force").bytes
    };
    let kept = |window| KEPT.with_borrow(|kept| kept.get(&window).map(|copies| copies.of.len()));

    // Large enough for more than one thread.
    let image = picture(600, 300);
    let bytes = image.data.len();
    let mut first = scene(Color::from_rgba8, &image);
    let mut second = scene(Color::from_rgba8, &picture(8, 8));
    assert_eq!(converted(one, &mut first), bytes);
    let of_other: Vec<_> = (0..10).map(|_| converted(other, &mut second)).collect();
    assert_eq!(of_other, [256, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(converted(one, &mut first), 0);
    assert_eq!(kept(one), Some(1));

    drop((first, image));
    assert_eq!(converted(one, &mut Scene::new()), 0);
    assert_eq!(kept(one), Some(0), "a copy without its source");
    forget(other);
    assert_eq!(kept(other), None);
}





#[test]
fn each_side_of_a_border_is_its_display_s() {
    let scene = scene(Color::from_rgba8, &picture(37, 29));
    let border = 47;
    let right = [border, 0, WIDTH, HEIGHT];
    let (plain, colored) = (None, Some(&*SWAPPED));
    let step = |(one, other): (&u8, &u8)| one.abs_diff(*other) <= 1;
    for (of_left, of_right) in [(colored, plain), (plain, colored)] {
        let both = drawn(&scene, vec![area(WHOLE, of_left), area(right, of_right)]);
        let [left, right] = [of_left, of_right].map(|of| drawn(&scene, vec![area(WHOLE, of)]));
        let (row, cut) = (4 * WIDTH as usize, 4 * border as usize);
        let sides = left.chunks_exact(row).zip(right.chunks_exact(row));
        for (both, (left, right)) in both.chunks_exact(row).zip(sides) {
            assert!(both[..cut] == left[..cut] && both[cut + 4..] == right[cut + 4..]);
            let along = cut..cut + 4;
            assert!(both[along.clone()].iter().zip(&right[along]).all(step));
        }
    }
}
