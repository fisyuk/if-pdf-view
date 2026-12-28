//! The live text of a page for the Size Gauge's readout:
//! the engine's `ifpdf_text::page_text`, of which View keeps each run's font, its
//! effective size and its box, and each font's name and whether the file embeds it. The engine's
//! types stay inside; every point is in the page's default user space, in points. A refusal is
//! [`DrawError`]'s with the engine's code; a walk stopped by its cancel flag is
//! [`DrawError::Canceled`].

use ifpdf_host::Cancel;
use ifpdf_text::{AnnotationChoice, Glyph, Height, HeightFrom, Options, PageText, Run, page_text};
use ifpdf_view_document::Document;

use crate::{DrawError, LayerChoice, canceled, engine_of, page_of, refused};

/// The glyphs a page's list may hold: the engine's note puts its default 2^22 at
/// 1.3 GB when every show holds one glyph; a quarter of it held 420 MB while the walk ran on a page
/// made for it; a page over it is refused with
/// `text.limit`.
pub const LETTER_GLYPHS: u64 = 1 << 20;

/// The painted objects of a page that the engine's test of what shows may store
/// (`Options::shown`). With [`SHOWN_POINTS`] it bounds the memory the test adds: at most 377 MB on
/// pages made for it. Over either no glyph is
/// judged, and the page reads whole.
const SHOWN_OBJECTS: u32 = 1 << 18;

/// The points of the page's paths, clips and glyph outlines that the same test may store.
const SHOWN_POINTS: u64 = 1 << 22;

/// A side of a glyph's box shorter than this gives no direction.
const SIDE: f64 = 1e-9;

/// What View keeps of a page's text: its runs in drawing order and their fonts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letters {
    pub runs: Vec<LetterRun>,
    pub fonts: Vec<LetterFont>,
}

/// One text show that paints and has a place, or the stretch of it between two glyphs that are
/// hidden whole: its font (an index in [`Letters::fonts`]), its
/// effective size across the baseline in points, every matrix and `/UserUnit` in it (ISO 32000-2,
/// 9.4.4), and its box along and across the baseline: left-bottom, right-bottom, right-top,
/// left-top as the run reads, default user space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterRun {
    pub font: usize,
    pub size: f64,
    /// The heights of a lower case letter and of a capital, points as `size`, where they are measured
    /// on a letter of the run's own font: neither what its descriptor claims nor a substitute's.
    pub x_height: Option<f64>,
    pub cap_height: Option<f64>,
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
    /// glyphs, without what the engine finds hidden whole.
    pub fn new(
        document: &Document,
        page: usize,
        layers: &LayerChoice,
        cancel: &Cancel,
    ) -> Result<Letters, DrawError> {
        let found = page_of(document, page)?;
        let mut options = Options::default();
        options.annotations = AnnotationChoice::Print;
        options.layers = layers.engine();
        options.limits.glyphs = LETTER_GLYPHS;
        options.shown = true;
        options.limits.geometry.objects = SHOWN_OBJECTS;
        options.limits.geometry.points = SHOWN_POINTS;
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

    /// The bytes the list holds: its runs and the names of its fonts.
    pub fn bytes(&self) -> u64 {
        let names: usize = self.fonts.iter().map(|font| font.name.len()).sum();
        (std::mem::size_of_val(self.runs.as_slice()) + names) as u64
    }

    /// the runs kept, in the engine's order, and every font with its index.
    fn of(text: &PageText) -> Letters {
        let runs = (text.runs.iter())
            .flat_map(|run| {
                let font = text.fonts.get(run.font);
                kept(run, font.is_some_and(|font| font.substitute.is_none()))
            })
            .collect();
        let fonts = (text.fonts.iter())
            .map(|font| LetterFont {
                name: font.plain_name.clone(),
                embedded: font.embedded,
            })
            .collect();
        Letters { runs, fonts }
    }
}

/// A run as View keeps it, one for each stretch of its glyphs that show ([`hidden`]); none for one
/// that paints nothing (mode 3), one of a tiling pattern (its place repeats over an area the list
/// does not give), one whose size is not finite and a stretch with no glyph box that gives
/// directions (Type 3, `Tz 0`, `Tf 0`, a space). `own`: the engine draws with the run's own font.
fn kept(run: &Run, own: bool) -> impl Iterator<Item = LetterRun> + '_ {
    let [x_height, cap_height] = [run.x_height, run.cap_height].map(|height: Option<Height>| {
        height
            .filter(|height| own && matches!(height.from, HeightFrom::Outline(_)))
            .map(|height| height.points)
            .filter(|points| points.is_finite() && *points > 0.0)
    });
    let keeps = !run.invisible() && run.pattern.is_none() && run.size.height.is_finite();
    let stretches = run.glyphs.split(hidden);
    stretches.filter(move |_| keeps).filter_map(move |glyphs| {
        let quads: Vec<[[f64; 2]; 4]> = (glyphs.iter())
            .filter_map(|glyph| glyph.quad)
            .filter(|quad| quad.iter().flatten().all(|v| v.is_finite()))
            .collect();
        Some(LetterRun {
            font: run.font,
            size: run.size.height,
            x_height,
            cap_height,
            corners: boxed(&quads)?,
        })
    })
}

/// Whether nothing of a glyph shows: a share of exactly 0, the only one that is certain, for the
/// area judged is a box never smaller than the ink. One not judged, as one with no box (a space),
/// and an unsure one show.
fn hidden(glyph: &Glyph) -> bool {
    glyph.shown.is_some_and(|shown| shown.share == 0.0)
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
    use ifpdf_view_document::testing::{
        HIDDEN_LETTERS_BOX, LETTERS_SLANT, heights_pdf, hidden_letters_pdf, letters_pdf,
    };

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
        // Drawn with a substitute, whose letters are not the named font's.
        assert_eq!((kind.x_height, kind.cap_height), (None, None));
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

    /// of `hidden_letters_pdf()` what shows is kept, a
    /// run cut where hidden glyphs stand; with the engine's test off none is judged, and all is kept.
    #[test]
    fn letters_that_show() {
        let document = Document::open(hidden_letters_pdf()).expect("hidden_letters_pdf opens");
        let page = page_of(&document, 1).expect("the page");
        let engine = document.engine().expect("a PDF");
        let all = Letters::of(&page_text(engine, &page, &Options::default()).expect("a list"));
        let sizes = |letters: &Letters| -> Vec<f64> {
            letters.runs.iter().map(|run| run.size.round()).collect()
        };
        assert_eq!(sizes(&all), [10.0, 6.0, 8.0, 8.0], "every show");

        let shown = Letters::new(&document, 1, &LayerChoice::Document, &Cancel::new());
        let shown = shown.expect("a list");
        assert_eq!(sizes(&shown), [6.0, 8.0, 8.0, 8.0], "{:?}", shown.runs);
        assert_eq!(shown.runs[0], all.runs[1], "over the box");
        // Along the line, from `[a, b, ..]`: "left" before the white box, "right" after it.
        let ends = |run: &LetterRun| [run.corners[0][0], run.corners[1][0]];
        let ([from, to], line) = (HIDDEN_LETTERS_BOX, ends(&all.runs[2]));
        let (left, right) = (ends(&shown.runs[1]), ends(&shown.runs[2]));
        assert!(
            (left[0] - line[0]).abs() < 1e-9 && left[1] < from,
            "{left:?}"
        );
        assert!(
            right[0] > to && (right[1] - line[1]).abs() < 1e-9,
            "{right:?}"
        );
        assert_eq!(shown.runs[3], all.runs[3], "half covered, whole");
    }



    #[test]
    fn letters_that_measure() {
        let document = Document::open(heights_pdf()).expect("heights_pdf opens");
        let letters = Letters::new(&document, 1, &LayerChoice::Document, &Cancel::new());
        let letters = letters.expect("a list");
        let [both, small] = letters.runs.as_slice() else {
            panic!("two runs: {:?}", letters.runs)
        };
        let is = |found: Option<f64>, meant: f64| found.is_some_and(|h| (h - meant).abs() < 1e-9);
        assert!(
            is(both.x_height, 5.0) && is(both.cap_height, 7.0),
            "{both:?}"
        );
        assert!(is(small.x_height, 5.0), "{small:?}");
        assert_eq!(small.cap_height, None, "claimed alone");
    }
}
