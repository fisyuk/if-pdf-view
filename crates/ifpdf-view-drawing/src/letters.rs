//! The live text of a page for the Size Gauge's readout:
//! the engine's `ifpdf_text::page_text`, of which View keeps each run's font, its
//! effective size and its box, and each font's name and whether the file embeds it. The engine's
//! types stay inside; every point is in the page's default user space, in points. A refusal is
//! [`DrawError`]'s with the engine's code; a walk stopped by its cancel flag is
//! [`DrawError::Canceled`].

use ifpdf_host::Cancel;
use ifpdf_text::{Options, PageText, Run, page_text};
use ifpdf_view_document::Document;

use crate::{DrawError, LayerChoice, canceled, engine_of, page_of, refused};

/// The glyphs a page's list may hold: the engine's note puts its default 2^22 at
/// 1.3 GB when every show holds one glyph, so a quarter of it holds about 330 MB while the walk
/// runs; a page over it is refused with `text.limit`.
pub const LETTER_GLYPHS: u64 = 1 << 20;

/// A side of a glyph's box shorter than this gives no direction.
const SIDE: f64 = 1e-9;

/// What View keeps of a page's text: its runs in drawing order and their fonts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letters {
    pub runs: Vec<LetterRun>,
    pub fonts: Vec<LetterFont>,
}

/// One text show that paints and has a place: its font (an index in [`Letters::fonts`]), its
/// effective size across the baseline in points, every matrix and `/UserUnit` in it (ISO 32000-2,
/// 9.4.4), and its box along and across the baseline: left-bottom, right-bottom, right-top,
/// left-top as the run reads, default user space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterRun {
    pub font: usize,
    pub size: f64,
    pub corners: [[f64; 2]; 4],
}

/// A font of the runs: its name as the file gives it, without a subset prefix (empty when the file
/// names none), and whether the file embeds its program.
#[derive(Clone, Debug, PartialEq)]
pub struct LetterFont {
    pub name: String,
    pub embedded: bool,
}

impl Letters {
    /// The text of `page` (numbered as [`crate::EngineRender`] asks the engine) of `document`
    /// under `layers`, the annotations as the pictures draw them, at most [`LETTER_GLYPHS`]
    /// glyphs.
    pub fn new(
        document: &Document,
        page: usize,
        layers: &LayerChoice,
        cancel: &Cancel,
    ) -> Result<Letters, DrawError> {
        let found = page_of(document, page)?;
        let mut options = Options::default();
        options.annotations = true;
        options.layers = layers.engine();
        options.limits.glyphs = LETTER_GLYPHS;
        options.cancel = cancel.clone();
        let text = page_text(engine_of(document)?, &found, &options).map_err(|error| {
            if canceled(cancel) {
                DrawError::Canceled
            } else {
                refused(error.code(), error)
            }
        })?;
        Ok(Letters::of(&text))
    }

    /// the runs kept, in the engine's order, and every font with its index.
    fn of(text: &PageText) -> Letters {
        let runs = text.runs.iter().filter_map(kept).collect();
        let fonts = (text.fonts.iter())
            .map(|font| LetterFont {
                name: font.plain_name.clone(),
                embedded: font.embedded,
            })
            .collect();
        Letters { runs, fonts }
    }
}

/// A run as View keeps it; none for one that paints nothing (mode 3), one of a tiling pattern
/// (its place repeats over an area the list does not give), one whose size is not finite and one
/// with no glyph box that gives directions (Type 3, `Tz 0`, `Tf 0`).
fn kept(run: &Run) -> Option<LetterRun> {
    if run.invisible() || run.pattern.is_some() || !run.size.height.is_finite() {
        return None;
    }
    let quads: Vec<[[f64; 2]; 4]> = (run.glyphs.iter())
        .filter_map(|glyph| glyph.quad)
        .filter(|quad| quad.iter().flatten().all(|v| v.is_finite()))
        .collect();
    Some(LetterRun {
        font: run.font,
        size: run.size.height,
        corners: boxed(&quads)?,
    })
}

/// The directions of a glyph's box: along the baseline (left-bottom to right-bottom) and across
/// it (left-bottom to left-top), each of length 1, with its corner; none where a side is shorter
/// than [`SIDE`] or the two are parallel.
fn directions(quad: &[[f64; 2]; 4]) -> Option<([f64; 2], [f64; 2], [f64; 2])> {
    let [o, along, _, across] = *quad;
    let unit = |[x, y]: [f64; 2]| {
        let [dx, dy] = [x - o[0], y - o[1]];
        let length = dx.hypot(dy);
        (length > SIDE).then(|| [dx / length, dy / length])
    };
    let (u, v) = (unit(along)?, unit(across)?);
    let turn = cross(u, v);
    (turn.abs() > SIDE).then_some((o, u, v))
}

fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// The box of `quads` along and across the baseline, the directions of the first quad that gives
/// them ([`directions`]): its four corners in the quads' order.
fn boxed(quads: &[[[f64; 2]; 4]]) -> Option<[[f64; 2]; 4]> {
    let (o, u, v) = quads.iter().find_map(directions)?;
    let turn = cross(u, v);
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for [x, y] in quads.iter().flatten() {
        let p = [x - o[0], y - o[1]];
        let st = [cross(p, v) / turn, cross(u, p) / turn];
        for ((low, high), value) in low.iter_mut().zip(high.iter_mut()).zip(st) {
            *low = low.min(value);
            *high = high.max(value);
        }
    }
    let at = |s: f64, t: f64| [o[0] + s * u[0] + t * v[0], o[1] + s * u[1] + t * v[1]];
    Some([
        at(low[0], low[1]),
        at(high[0], low[1]),
        at(high[0], high[1]),
        at(low[0], high[1]),
    ])
}

#[cfg(test)]
mod tests {
    use ifpdf_view_document::testing::{LETTERS_SLANT, letters_pdf};

    use super::*;

    /// what View keeps of `letters_pdf()`'s text, through the engine.
    #[test]
    fn letters_of_a_page() {
        let began = std::time::Instant::now();
        let document = Document::open(letters_pdf()).expect("letters_pdf opens");
        let cancel = Cancel::new();
        let letters = Letters::new(&document, 1, &LayerChoice::Document, &cancel).expect("a list");
        // The engine's own list, for its angles, modes and glyph boxes.
        let page = page_of(&document, 1).expect("the page");
        let text = page_text(
            document.engine().expect("a PDF"),
            &page,
            &Options::default(),
        )
        .expect("a list");
        let shown: Vec<&str> = text.runs.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(shown, ["Type", "slant", "hidden", "under", "on top"]);
        // "hidden" (mode 3) is left out; the order stays, "on top" after "under".
        assert_eq!(letters.runs.len(), 4, "{:?}", letters.runs);
        let [kind, slant, under, on_top] = [0, 1, 2, 3].map(|index| letters.runs[index]);
        assert!((under.size - 10.0).abs() < 1e-9 && (on_top.size - 6.0).abs() < 1e-9);
        // "Type": `Tf 4` under `cm 2 0 0 2` is 8 high; `Tz 50` makes it 4 wide, not the size.
        assert!((kind.size - 8.0).abs() < 1e-9, "{}", kind.size);
        assert!((text.runs[0].size.width - 4.0).abs() < 1e-9);
        let font = &letters.fonts[kind.font];
        assert_eq!((font.name.as_str(), font.embedded), ("Helvetica", false));
        // "slant": its box turned 30° in default user space, though the page turned by
        // `/Rotate 90` gives its run another angle.
        assert!(
            (text.runs[1].angle - 30.0).abs() > 1.0,
            "{}",
            text.runs[1].angle
        );
        let [a, b, _, d] = slant.corners;
        let angle = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
        assert!((angle - 30.0).abs() < 1e-6, "{angle}");
        let up = (d[1] - a[1]).atan2(d[0] - a[0]).to_degrees();
        assert!((up - 120.0).abs() < 1e-6, "{up}");
        // Its left-bottom as it reads: at the first glyph's start, below the baseline's origin
        // by no more than a descender.
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let from = [a[0] - LETTERS_SLANT[0], a[1] - LETTERS_SLANT[1]];
        let (s, t) = (
            from[0] * cos + from[1] * sin,
            -from[0] * sin + from[1] * cos,
        );
        assert!(s.abs() < 1.0 && (-3.0..=0.0).contains(&t), "{s}, {t}");
        // It holds every corner of every glyph's box.
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let height = (d[0] - a[0]).hypot(d[1] - a[1]);
        for quad in text.runs[1].glyphs.iter().filter_map(|glyph| glyph.quad) {
            for [x, y] in quad {
                let p = [x - a[0], y - a[1]];
                let (s, t) = (p[0] * cos + p[1] * sin, -p[0] * sin + p[1] * cos);
                assert!((-1e-9..=length + 1e-9).contains(&s), "{s} of {length}");
                assert!((-1e-9..=height + 1e-9).contains(&t), "{t} of {height}");
            }
        }
        eprintln!("the letters of a page took {:?}", began.elapsed());
    }
}
