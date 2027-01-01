





use ifpdf_content::{Flow, Interpreter, Omitted, Operator, Paint, PaintName, Scope, Sink, Span};

use crate::{Composite, OwnColor, Plate, PlatesRequest, ShownInks, Tile, TileKey, WideColor};
use crate::{DrawError, tile_cells, tile_region};

/// The plates of a page and their CMYK equivalents: page 1 Cyan, Magenta, Yellow, Black,
/// "PANTONE 485 C", "Die cut"; page 2 the four and "White"; any other the four.
pub fn page_inks(page: usize) -> Vec<(&'static str, [u16; 4])> {
    let mut inks = vec![
        ("Cyan", [32760, 0, 0, 0]),
        ("Magenta", [0, 32760, 0, 0]),
        ("Yellow", [0, 0, 32760, 0]),
        ("Black", [0, 0, 0, 32760]),
    ];
    match page {
        1 => {
            inks.push(("PANTONE 485 C", [0, 31122, 32760, 0]));
            inks.push(("Die cut", [0, 32760, 0, 0]));
        }
        2 => inks.push(("White", [0, 0, 0, 0])),
        _ => {}
    }
    inks
}

/// The value of plate `index` of `page` at raster pixel (x, y): Cyan 255 − (x mod 256), Magenta
/// 255 − (y mod 256), Yellow 255 − page × 40; Black and each spot 0 but a 24 × 24 square at x 16,
/// y 16 + 32 · i, i its index after Yellow.
pub fn value(page: usize, index: usize, x: u32, y: u32) -> u8 {
    match index {
        0 => 255 - (x % 256) as u8,
        1 => 255 - (y % 256) as u8,
        2 => 255u8.saturating_sub(u8::try_from(page * 40).unwrap_or(255)),
        _ => {
            let top = 16 + 32 * (index as u32 - 3);
            let inside = (16..40).contains(&x) && (top..top + 24).contains(&y);
            if inside { 255 } else { 0 }
        }
    }
}

/// The stub's tiles of a request on a raster of `raster` pixels, keyed by `hash`, at k
/// `request.max_k` within 1–4. A rough request's miss the squares, the stub's fine details.
pub fn plates(
    hash: [u8; 32],
    raster: (u32, u32),
    request: &PlatesRequest,
) -> Result<Vec<Tile>, DrawError> {
    let inks = page_inks(request.page);
    Ok(tile_cells(request.region, raster)?
        .into_iter()
        .map(|(column, row)| {
            let region = tile_region(column, row, raster);
            let plates = inks
                .iter()
                .enumerate()
                .map(|(index, (name, equivalent))| {
                    let mut samples = Vec::with_capacity((region.width * region.height) as usize);
                    for y in region.y..region.y + region.height {
                        for x in region.x..region.x + region.width {
                            let missed = request.rough && index > 2;
                            let value = value(request.page, index, x, y);
                            samples.push(if missed { 0 } else { value });
                        }
                    }
                    Plate::new(*name, Some(*equivalent), samples)
                })
                .collect();
            Tile {
                key: TileKey {
                    hash,
                    options: request.drawn.options(),
                    page: request.page,
                    ppi: request.ppi,
                    k: request.max_k.clamp(1, 4),
                    column,
                    row,
                },
                region,
                plates,
                lines: None,
                ring: None,
                free: false,
            }
        })
        .collect())
}

/// The stub's swatch: white less each CMYK channel's share, ⌊255 · (e + black) / 32760⌋, so
/// Cyan is (0, 255, 255), Magenta (255, 0, 255), Yellow (255, 255, 0), Black (0, 0, 0).
pub fn swatch(equivalent: [u16; 4]) -> [u8; 3] {
    let [c, m, y, k] = equivalent.map(u32::from);
    [c, m, y].map(|e| 255 - u8::try_from((255 * (e + k) / 32760).min(255)).unwrap_or(255))
}

/// The stub's table of an ink by its CMYK: straight to its [`swatch`].
pub fn tints(equivalent: [u16; 4]) -> OwnColor {
    OwnColor::straight(WideColor::from_srgb(swatch(equivalent)))
}

/// The stub's composite: white, then each shown plane subtracted in its color s (its display
/// color, else its swatch), ⌊v · (255 − s) / 255⌋ per channel, saturating, in sRGB; alone in black, 255 − v.
pub fn composite(tile: &Tile, shown: &ShownInks) -> Composite<u16> {
    if shown.black {
        let name = shown.inks.first().map_or("", |ink| ink.name.as_str());
        return crate::black(tile, name);
    }
    let pixels = (tile.region.width * tile.region.height) as usize;
    let mut rgba = vec![255u8; pixels * 4];
    for ink in &shown.inks {
        let Some(plate) = tile.plate(&ink.name) else {
            continue;
        };
        let color = ink
            .color
            .map(WideColor::srgb)
            .unwrap_or_else(|| swatch(plate.equivalent.unwrap_or_default()));
        for (pixel, v) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(&plate.samples) {
            for (channel, s) in pixel.iter_mut().zip(color) {
                let less = u32::from(*v) * (255 - u32::from(s)) / 255;
                *channel = channel.saturating_sub(u8::try_from(less).unwrap_or(255));
            }
        }
    }
    let word = |[r, g, b, _]: &[u8; 4]| {
        let [r, g, b] = WideColor::from_srgb([*r, *g, *b]).words();
        [r, g, b, u16::MAX]
    };
    let words = rgba.as_chunks::<4>().0.iter().flat_map(word);
    Composite::of(tile, words.collect())
}

/// What `colors` of sRGB, each laid by its share of 255 on a straight line from paper, give over one
/// another on white paper: their product in the wide RGB, rounded once at the end.
pub fn overprinted(colors: &[([u8; 3], u8)]) -> [u8; 3] {
    let mut product = [1.0; 3];
    for (color, share) in colors {
        let words = WideColor::from_srgb(*color).words();
        for (product, word) in product.iter_mut().zip(words) {
            *product *= 1.0 - f64::from(*share) / 255.0 * (1.0 - f64::from(word) / 65535.0);
        }
    }
    WideColor::new(product.map(|value| (value * 65535.0 + 0.5) as u16)).srgb()
}

/// The stub's Lab: an invertible map of its own over the sRGB of a color, L = R / 2.55, a = G − 128,
/// b = B − 128.
pub fn to_lab(color: WideColor) -> [f32; 3] {
    let [r, g, b] = color.srgb().map(f32::from);
    [r / 2.55, g - 128.0, b - 128.0]
}

/// The inverse of [`to_lab`], rounded and clamped.
pub fn from_lab(lab: [f32; 3]) -> WideColor {
    let [l, a, b] = lab;
    let rgb = [l * 2.55, a + 128.0, b + 128.0].map(|v| v.round().clamp(0.0, 255.0) as u8);
    WideColor::from_srgb(rgb)
}

/// Puts into `kept` a value counted as `bytes`, under a key of its own, through the store's
/// `entry`.
pub fn fill_kept(kept: &crate::Kept, bytes: u64) {
    use std::sync::atomic::{AtomicU64, Ordering};
    /// A fill's key.
    #[derive(PartialEq)]
    struct Fill(u64);
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let key = Fill(NEXT.fetch_add(1, Ordering::Relaxed));
    if let Some(kept) = &kept.store {
        let _ = kept.entry(key, || Ok::<_, std::convert::Infallible>(((), bytes)));
    }
}

/// A call of `page` that decodes an image over the engine's limit, the program's turn with it until
/// it is dropped.
pub struct Alone<'a> {
    _alone: Option<crate::large::Alone<'a>>,
}

/// The turn of the program for a call of `page` by `kept`, whose page is marked for it.
pub fn alone(kept: &crate::Kept, page: usize) -> Alone<'_> {
    kept.large.mark(page, u64::MAX);
    let call = crate::large::Call {
        page,
        drawn: &crate::Drawn::default(),
        region: crate::tile_region(0, 0, (1, 1)),
        raster: (1, 1),
    };
    let (turn, counts) = (&crate::large::TURN, || kept.counts());
    let alone = (kept.large).wait(&call, turn, counts, &ifpdf_host::Cancel::new());
    Alone {
        _alone: alone.ok().flatten(),
    }
}

/// The names of the paints of `page` in their order, a `Do` before what it draws, by a walk set as a
/// drawing's own (the rustdoc of `ifpdf_content::PaintName`).
pub fn paint_names(document: &ifpdf_view_document::Document, page: usize) -> Vec<PaintName> {
    let options = ifpdf_content::Options {
        annotations: ifpdf_content::AnnotationChoice::WithoutMarkup,
        ..Default::default()
    };
    let (Ok(page), Ok(engine)) = (crate::page_of(document, page), crate::engine_of(document))
    else {
        return Vec::new();
    };
    let layers = engine.layers_ignored();
    let mut interpreter = Interpreter::with_layers(engine, layers, options);
    interpreter.set_gs_reading(true);
    interpreter.set_viewer_appearances(true);
    let mut names = Names::default();
    let _ = interpreter.run(&page, &mut names);
    names.names
}

/// The sink of [`paint_names`].
#[derive(Default)]
struct Names {
    annotation: Option<usize>,
    /// The last operator, where it is a `Do`.
    last: Option<Span>,
    within: Vec<Span>,
    /// For each open part, whether a `Do` opened it.
    open: Vec<bool>,
    names: Vec<PaintName>,
}

impl Names {
    fn keep(&mut self, operator: Option<Span>) {
        let name = operator.map(|operator| PaintName {
            annotation: self.annotation,
            within: self.within.clone(),
            operator,
        });
        // An operator that fills and strokes has one name, and so has the `Do` of an image.
        if name.as_ref() != self.names.last() {
            self.names.extend(name);
        }
    }
}

impl Sink for Names {
    fn omitted(&mut self, _: Omitted) {}

    fn operator(&mut self, operator: &Operator<'_>) -> Flow {
        self.last = (operator.name == b"Do").then_some(operator.span);
        self.keep(self.last);
        Flow::Continue
    }

    fn paint(&mut self, paint: &Paint<'_>) -> Flow {
        self.keep(paint.spans.last().copied());
        Flow::Continue
    }

    fn enter(&mut self, scope: &Scope<'_>) -> Flow {
        let opened = self.last.take();
        match scope {
            // What is painted inside one goes with the paint that uses it.
            Scope::Pattern { .. } | Scope::Glyph { .. } | Scope::SoftMask { .. } => {
                self.open.push(false);
                return Flow::Skip;
            }
            Scope::Annotation { annotation, .. } => {
                self.annotation = Some(annotation.index);
                self.open.push(false);
            }
            _ => {
                self.within.extend(opened);
                self.open.push(opened.is_some());
            }
        }
        Flow::Continue
    }

    fn leave(&mut self, scope: &Scope<'_>) {
        if self.open.pop() == Some(true) {
            self.within.pop();
        }
        if matches!(scope, Scope::Annotation { .. }) {
            self.annotation = None;
        }
    }
}

/// The resources and the content of a page of 100 × 100 points: a square of Cyan from (10, 10) to
/// (60, 60), and over its corner one of the ink "Spot" from (40, 40) to (90, 90), which is all that
/// follows `/S cs`. They overprint: both inks lie at (50, 50).
pub fn overlap_page() -> (String, Vec<u8>) {
    let resources = "<< /ColorSpace << /S [/Separation /Spot /DeviceCMYK << /FunctionType 2 /Domain \
                     [0 1] /C0 [0 0 0 0] /C1 [0 0.5 1 0] /N 1 >>] >> /ExtGState << /O << /OP true \
                     /op true /OPM 1 >> >> >>";
    let content = b"/O gs 1 0 0 0 k 10 10 50 50 re f /S cs 1 scn 40 40 50 50 re f".to_vec();
    (resources.to_string(), content)
}




pub fn covered_page() -> Vec<u8> {
    let resources = "<< /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>";
    let content = b"3 w 20 10 m 20 90 l S 1 w 20 20 60 60 re S \
        BT /F 24 Tf 110 40 Td (Word) Tj ET 1 g 105 30 80 40 re f";
    let page = (resources.to_string(), content.to_vec());
    ifpdf_view_document::testing::pages_pdf(200.0, 100.0, &[page])
}
