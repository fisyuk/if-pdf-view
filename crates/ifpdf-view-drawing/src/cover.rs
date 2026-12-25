//! The simple mode's covering: each shown ink's
//! kind, the walk of the shown inks bottom to top, the covering of the inks beneath an Opaque or
//! a Technical ink in proportion to its laid value, the varnish at half strength, the shade of an
//! ink near the substrate, and the substrate with the share of it the covering inks leave
//! uncovered. `light.rs` has the Simulation mode's rule for the Opaque inks and this one for the rest.

use crate::compose::{ShownInk, ShownInks};
use crate::lines::Lines;
use crate::tiles::{Plate, Tile};

/// An ink's kind: how the simple mode shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InkKind {

    #[default]
    Normal,
    /// Covers the inks printed before it (on the back side, after it) by its laid value.
    Opaque,
    /// Not printed (die cut, crease, marks): drawn over all, covers every other shown ink.
    Technical,
    /// Drawn over all at [`VARNISH_STRENGTH`]; covers nothing.
    Varnish,
}

impl InkKind {
    /// The four kinds in the picker's order.
    pub const ALL: [InkKind; 4] = [
        InkKind::Normal,
        InkKind::Opaque,
        InkKind::Technical,
        InkKind::Varnish,
    ];

    /// Whether the kind covers the inks beneath it in the walk.
    pub fn covers(self) -> bool {
        matches!(self, InkKind::Opaque | InkKind::Technical)
    }


    pub fn opacity(self) -> u8 {
        if self.covers() { 255 } else { 0 }
    }

    /// Whether an ink of the kind is shown in the shade near the substrate.
    pub fn shaded(self) -> bool {
        self != InkKind::Normal
    }
}

/// A varnish's strength while two or more inks are shown: half.
pub const VARNISH_STRENGTH: u8 = 128;
/// How near the substrate, on every sRGB channel, an ink's own color is lost on it.
pub const SUBSTRATE_NEAR: u8 = 8;
/// The shade of an ink near the substrate, of 255 of the substrate per channel.
pub const SUBSTRATE_SHADE: u8 = 232;
/// White paper's color: the display's white.
pub const SUBSTRATE_WHITE: [u8; 3] = [255, 255, 255];
/// The side of a clear film's checker cell, in raster pixels: display pixels at the view's ppi.
pub const CHECKER_CELL: u32 = 16;
/// A clear film's light checker cell on every channel, before the film's tint (L* 95).
pub const CHECKER_LIGHT: u8 = 240;
/// A clear film's dark checker cell on every channel, before the film's tint (L* 82).
pub const CHECKER_DARK: u8 = 204;
/// Metallized film's default color, a light gray: a starting point, not a measured
/// film's color.
pub const METALLIZED: [u8; 3] = [192, 192, 192];

/// What the inks are printed on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SubstrateKind {
    /// Opaque, drawn flat in its color; the default.
    #[default]
    Paper,
    /// A checkerboard of [`CHECKER_CELL`] times the film's tint; on the back side the tint
    /// covers the whole print.
    Clear,
    /// Opaque, drawn flat in its color, as paper.
    Metallized,
}

impl SubstrateKind {
    /// The three kinds in the picker's order.
    pub const ALL: [SubstrateKind; 3] = [
        SubstrateKind::Paper,
        SubstrateKind::Clear,
        SubstrateKind::Metallized,
    ];

    /// The kind's default color: white for paper and for a clear film's tint,
    /// [`METALLIZED`] for metallized film.
    pub fn default_color(self) -> [u8; 3] {
        match self {
            SubstrateKind::Paper | SubstrateKind::Clear => SUBSTRATE_WHITE,
            SubstrateKind::Metallized => METALLIZED,
        }
    }
}

/// The substrate a view's composite is laid on: a kind and a color in the display's sRGB,
/// for clear film its tint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Substrate {
    pub kind: SubstrateKind,
    pub color: [u8; 3],
}

impl Default for Substrate {
    /// White paper.
    fn default() -> Substrate {
        Substrate {
            kind: SubstrateKind::Paper,
            color: SUBSTRATE_WHITE,
        }
    }
}

impl Substrate {
    /// Whether laying the substrate is the identity: not clear film, and white.
    pub fn white(&self) -> bool {
        self.kind != SubstrateKind::Clear && self.color == SUBSTRATE_WHITE
    }

    /// The front's substrate color at raster pixel (`x`, `y`): the color, or on clear film the
    /// checker cell there times the tint, ⌊(cell · c + 127) / 255⌋.
    pub fn at(&self, x: u32, y: u32) -> [u8; 3] {
        match self.kind {
            SubstrateKind::Clear => tinted(checker(x, y), self.color),
            SubstrateKind::Paper | SubstrateKind::Metallized => self.color,
        }
    }
}

/// The untinted checker cell at raster pixel (`x`, `y`), anchored at the raster's (0, 0): dark
/// where `x / 16 + y / 16` is odd.
pub(crate) fn checker(x: u32, y: u32) -> u8 {
    if (x / CHECKER_CELL + y / CHECKER_CELL) % 2 == 1 {
        CHECKER_DARK
    } else {
        CHECKER_LIGHT
    }
}

/// A checker cell times a tint, per channel: ⌊(cell · c + 127) / 255⌋.
pub(crate) fn tinted(cell: u8, tint: [u8; 3]) -> [u8; 3] {
    tint.map(|c| {
        let out = (u32::from(cell) * u32::from(c) + 127) / 255;
        u8::try_from(out).unwrap_or(u8::MAX)
    })
}

/// The shade an Opaque, Technical or Varnish ink of own color `own` is shown in on `substrate`:
/// `Some` when `own` lies within [`SUBSTRATE_NEAR`] of it on every channel.
pub fn shade(own: [u8; 3], substrate: [u8; 3]) -> Option<[u8; 3]> {
    let near = own
        .iter()
        .zip(substrate)
        .all(|(own, substrate)| own.abs_diff(substrate) <= SUBSTRATE_NEAR);
    near.then(|| {
        substrate.map(|s| {
            let shade = (u32::from(s) * u32::from(SUBSTRATE_SHADE) + 127) / 255;
            u8::try_from(shade).unwrap_or(u8::MAX)
        })
    })
}

/// The shown planes of one tile, covered: the tile's key and region with only the shown
/// inks' plates, each changed plate replaced, and on a substrate other than white paper the
/// share of it left uncovered. It lends its tile and never gives it away, so a covered
/// plane never reaches the tile cache or the tile store.
#[derive(Debug)]
pub struct Covered {
    tile: Tile,
    share: Option<Vec<u8>>,
}

impl Covered {
    /// The covered tile, for `Render::composite` and `apply_trial`.
    pub fn tile(&self) -> &Tile {
        &self.tile
    }

    /// The share u of the substrate left uncovered, per sample: ⌊(P + 127) / 255⌋ of the walk's
    /// product P over the laid covering inks; `None`: 255 everywhere.
    pub fn share(&self) -> Option<&[u8]> {
        self.share.as_deref()
    }

    /// Only the planes of `names`: the trial's fold planes, each with the ground's value under the
    /// lines; the shares kept.
    pub fn keep(self, names: &[&str]) -> Covered {
        let held = |plate: &&Plate| names.contains(&plate.name.as_str());
        let grounds = (self.tile.plates.iter().filter(held))
            .map(|plate| self.tile.ground(&plate.name))
            .collect();
        let Tile {
            key,
            region,
            plates,
            lines,
        } = self.tile;
        let plates = plates.into_iter().filter(|plate| held(&plate)).collect();
        let lines = lines.map(|lines| Lines {
            share: lines.share,
            ground: grounds,
        });
        Covered {
            tile: Tile {
                key,
                region,
                plates,
                lines,
            },
            share: self.share,
        }
    }
}

/// One ink of the walk: its plate in the tile, whether laid (not all 0), its changed samples.
struct Step<'a> {
    name: &'a str,
    kind: InkKind,
    plate: Option<&'a Plate>,
    laid: bool,
    changed: Option<Vec<u8>>,
}

/// The 255² of the product's start: the whole of the substrate uncovered.
const WHOLE: u32 = 65025;






pub fn cover(tile: &Tile, shown: &ShownInks) -> Option<Covered> {
    if shown.black {
        return None;
    }
    let substrate = !shown.substrate.white();
    let several = shown.inks.len() >= 2;
    if !several && !substrate {
        return None;
    }
    for ink in &shown.inks {
        // An Opaque ink of the Simulation mode has its own.
        debug_assert!(
            ink.kind == InkKind::Opaque || ink.opacity == ink.kind.opacity(),
            "{}: the opacity of its kind",
            ink.name
        );
    }
    let mut steps: Vec<Step<'_>> = walk(shown)
        .into_iter()
        .map(|ink| {
            let (name, kind) = (ink.name.as_str(), ink.kind);
            let plate = tile.plate(name);
            let laid = plate.is_some_and(|plate| plate.samples.iter().any(|v| *v != 0));
            Step {
                name,
                kind,
                plate,
                laid,
                changed: None,
            }
        })
        .collect();
    // The topmost laid covering ink with a laid ink beneath it: the planes under it change.
    let mut top = None;
    let mut beneath = false;
    for (at, step) in steps.iter().enumerate() {
        if step.kind.covers() && step.laid && beneath {
            top = Some(at);
        }
        beneath |= step.laid;
    }
    // One ink shown keeps its plane unscaled, a varnish too.
    let varnished = |step: &Step<'_>| several && step.kind == InkKind::Varnish && step.laid;
    // On a substrate, the share wanted while any covering ink is laid, the bottom one included.
    let shared = substrate
        && steps
            .iter()
            .any(|step| step.kind.covers() && step.laid && step.plate.is_some());
    if top.is_none() && !shared && !steps.iter().any(varnished) {
        return None;
    }
    let tracked = top.is_some() || shared;
    let pixels = tile.plates.first().map_or(0, |plate| plate.samples.len());
    let mut product = vec![WHOLE; if tracked { pixels } else { 0 }];
    let mut passed = false;
    for (at, step) in steps.iter_mut().enumerate().rev() {
        let Some(plate) = step.plate else {
            continue;
        };
        let scaled = varnished(step);
        if scaled || (passed && step.laid) {
            let mut samples = plate.samples.clone();
            if scaled {
                for v in &mut samples {
                    *v = strength(*v);
                }
            }
            if passed {
                for (v, p) in samples.iter_mut().zip(&product) {
                    *v = covered(*v, *p);
                }
            }
            step.changed = Some(samples);
        }
        if tracked && step.kind.covers() && step.laid && (at > 0 || shared) {
            for (p, v) in product.iter_mut().zip(&plate.samples) {
                *p = (*p * (255 - u32::from(*v)) + 127) / 255;
            }
            passed = true;
        }
    }
    let share = shared.then(|| {
        product
            .iter()
            .map(|p| u8::try_from((p + 127) / 255).unwrap_or(u8::MAX))
            .collect()
    });
    let mut plates = Vec::with_capacity(shown.inks.len());
    for plate in &tile.plates {
        let Some(step) = steps.iter_mut().find(|step| step.name == plate.name) else {
            continue;
        };
        plates.push(Plate {
            name: plate.name.clone(),
            equivalent: plate.equivalent,
            samples: step.changed.take().unwrap_or_else(|| plate.samples.clone()),
        });
    }
    // The ground is covered as a tile of its own: its values stay.
    let lines = tile.lines.as_ref().map(|lines| Lines {
        share: lines.share.clone(),
        ground: plates.iter().map(|p| tile.ground(&p.name)).collect(),
    });
    Some(Covered {
        tile: Tile {
            key: tile.key,
            region: tile.region,
            plates,
            lines,
        },
        share,
    })
}

/// The walk bottom to top: the Normal and Opaque inks in print order (reversed on the
/// back side), then the Varnish inks, then the Technical inks, each in print order.
pub(crate) fn walk(shown: &ShownInks) -> Vec<&ShownInk> {
    let mut printed: Vec<&ShownInk> = shown
        .inks
        .iter()
        .filter(|ink| matches!(ink.kind, InkKind::Normal | InkKind::Opaque))
        .collect();
    if shown.back {
        printed.reverse();
    }
    for kind in [InkKind::Varnish, InkKind::Technical] {
        printed.extend(shown.inks.iter().filter(|ink| ink.kind == kind));
    }
    printed
}

/// A varnish's laid value at [`VARNISH_STRENGTH`]: ⌊(v · 128 + 127) / 255⌋.
fn strength(v: u8) -> u8 {
    let out = (u32::from(v) * u32::from(VARNISH_STRENGTH) + 127) / 255;
    u8::try_from(out).unwrap_or(u8::MAX)
}

/// A value under the product `p` of the covering inks above it: ⌊(v · p + 32512) / 65025⌋.
pub(crate) fn covered(v: u8, p: u32) -> u8 {
    let out = (u32::from(v) * p + 32512) / WHOLE;
    u8::try_from(out).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::Overlay;
    use crate::tiles::TileKey;
    use crate::{PREVIEW_OPTIONS, Region};

    /// A tile of 4 samples of the plates `(name, samples)`, in this order; "White" of
    /// equivalent 0, the others of Black's.
    fn tile(plates: &[(&str, [u8; 4])]) -> Tile {
        Tile {
            key: TileKey {
                hash: [0; 32],
                options: PREVIEW_OPTIONS,
                page: 1,
                ppi: 72,
                k: 1,
                column: 0,
                row: 0,
            },
            region: Region {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            plates: plates
                .iter()
                .map(|(name, samples)| Plate {
                    name: (*name).to_string(),
                    equivalent: Some(if *name == "White" {
                        [0; 4]
                    } else {
                        [0, 0, 0, 32760]
                    }),
                    samples: samples.to_vec(),
                })
                .collect(),
            lines: None,
        }
    }

    /// The shown inks `(name, kind)` in print order.
    fn shown(inks: &[(&str, InkKind)], back: bool) -> ShownInks {
        ShownInks {
            inks: inks
                .iter()
                .map(|(name, kind)| ShownInk {
                    name: (*name).to_string(),
                    color: None,
                    kind: *kind,
                    opacity: kind.opacity(),
                })
                .collect(),
            black: false,
            back,
            substrate: Substrate::default(),
            overlay: Overlay::Simple,
        }
    }

    fn samples(covered: &Covered, name: &str) -> Vec<u8> {
        covered
            .tile()
            .plate(name)
            .map(|plate| plate.samples.clone())
            .unwrap_or_default()
    }

    use InkKind::{Normal, Opaque, Technical, Varnish};


    #[test]
    fn cover_by_kind_and_order() {
        // (a) A then B, B Opaque.
        let t = tile(&[("A", [200, 200, 200, 0]), ("B", [255, 128, 0, 255])]);
        let c = cover(&t, &shown(&[("A", Normal), ("B", Opaque)], false)).expect("(a) covers");
        assert_eq!(samples(&c, "A"), [0, 100, 200, 0], "(a) A under B");
        assert_eq!(samples(&c, "B"), [255, 128, 0, 255], "(a) B unchanged");
        assert!(
            cover(&t, &shown(&[("A", Normal), ("B", Normal)], false)).is_none(),
            "(a) B Normal: nothing changes"
        );
        // (b) the print order, not the tile's.
        let t = tile(&[
            ("Magenta", [255; 4]),
            ("Bronze", [255; 4]),
            ("Cyan", [255; 4]),
        ]);
        let list = [("Cyan", Normal), ("Bronze", Opaque), ("Magenta", Normal)];
        let c = cover(&t, &shown(&list, false)).expect("(b) covers");
        assert_eq!(samples(&c, "Cyan"), [0; 4], "(b) Cyan under Bronze");
        assert_eq!(samples(&c, "Bronze"), [255; 4], "(b) Bronze");
        assert_eq!(samples(&c, "Magenta"), [255; 4], "(b) Magenta over Bronze");
        // (c) each covering ink counts with its own laid value.
        let t = tile(&[("B", [200; 4]), ("M", [128; 4]), ("T", [128; 4])]);
        let list = [("B", Normal), ("M", Opaque), ("T", Opaque)];
        let c = cover(&t, &shown(&list, false)).expect("(c) covers");
        assert_eq!(samples(&c, "M"), [64; 4], "(c) M under T");
        assert_eq!(
            samples(&c, "B"),
            [50; 4],
            "(c) B under M and T, by their laid values"
        );
        // (d) a white covers as any ink; an Opaque name the tile lacks covers nothing.
        let t = tile(&[("Black", [255; 4]), ("White", [255; 4])]);
        let c =
            cover(&t, &shown(&[("Black", Normal), ("White", Opaque)], false)).expect("(d) covers");
        assert_eq!(samples(&c, "Black"), [0; 4], "(d) Black under White");
        let list = [("Black", Normal), ("Gold", Opaque)];
        assert!(cover(&t, &shown(&list, false)).is_none(), "(d) Gold absent");
        // (e) nothing to cover; the back side.
        let t = tile(&[("A", [255, 128, 0, 255]), ("B", [200, 200, 200, 0])]);
        let list = [("A", Normal), ("B", Normal)];
        assert!(
            cover(&t, &shown(&list, false)).is_none(),
            "(e) no covering ink"
        );
        let zero = tile(&[("A", [200; 4]), ("B", [0; 4])]);
        let list = [("A", Normal), ("B", Opaque)];
        assert!(cover(&zero, &shown(&list, false)).is_none(), "(e) B all 0");
        let list = [("A", Opaque), ("B", Normal)];
        assert!(
            cover(&t, &shown(&list, false)).is_none(),
            "(e) A printed first"
        );
        let c = cover(&t, &shown(&list, true)).expect("(e) back side covers");
        assert_eq!(
            samples(&c, "B"),
            [0, 100, 200, 0],
            "(e) B under A on the back"
        );
        assert_eq!(samples(&c, "A"), [255, 128, 0, 255], "(e) A unchanged");
        // (g) Technical over all, in print order, on both sides.
        let t = tile(&[
            ("B", [200, 200, 200, 200]),
            ("O", [255, 0, 0, 0]),
            ("D", [255, 255, 128, 0]),
            ("E", [255, 0, 0, 0]),
        ]);
        let front = [
            ("D", Technical),
            ("B", Normal),
            ("O", Opaque),
            ("E", Technical),
        ];
        let back = [
            ("B", Normal),
            ("O", Opaque),
            ("D", Technical),
            ("E", Technical),
        ];
        for (list, side) in [(&front, false), (&back, true)] {
            let c = cover(&t, &shown(list, side)).expect("(g) covers");
            assert_eq!(samples(&c, "B"), [0, 0, 100, 200], "(g) B, back {side}");
            assert_eq!(samples(&c, "O"), [0; 4], "(g) O, back {side}");
            assert_eq!(samples(&c, "D"), [0, 255, 128, 0], "(g) D, back {side}");
            assert_eq!(samples(&c, "E"), [255, 0, 0, 0], "(g) E, back {side}");
        }
        // (h) a varnish over the printed inks, under the technical ones, at half strength.
        let t = tile(&[
            ("V", [255, 200, 0, 255]),
            ("A", [100; 4]),
            ("O", [255, 255, 0, 0]),
            ("D", [0, 0, 0, 255]),
        ]);
        let list = [
            ("V", Varnish),
            ("A", Normal),
            ("O", Opaque),
            ("D", Technical),
        ];
        let c = cover(&t, &shown(&list, false)).expect("(h) covers");
        assert_eq!(samples(&c, "V"), [128, 100, 0, 0], "(h) V");
        assert_eq!(samples(&c, "A"), [0, 0, 100, 0], "(h) A");
        assert_eq!(samples(&c, "O"), [255, 255, 0, 0], "(h) O");
        assert_eq!(samples(&c, "D"), [0, 0, 0, 255], "(h) D");
        let alone = shown(&[("V", Varnish)], false);
        assert!(cover(&t, &alone).is_none(), "(h) V alone");
    }



    #[test]
    #[ignore = "release only: cargo test --release -p ifpdf-view-drawing -- --ignored cover_speed"]
    fn cover_speed() {
        let side = 512usize;
        let mut plates = Vec::with_capacity(68);
        let mut names = Vec::with_capacity(68);
        let mut seed = 0x2545_f491_u32;
        for index in 0..68 {
            let name = format!("P{index:02}");
            let samples: Vec<u8> = if index == 67 {
                vec![255; side * side]
            } else {
                (0..side * side)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        (seed >> 24) as u8
                    })
                    .collect()
            };
            plates.push(Plate {
                name: name.clone(),
                equivalent: Some([0; 4]),
                samples,
            });
            names.push(name);
        }
        let mut t = tile(&[]);
        t.region.width = side as u32;
        t.region.height = side as u32;
        t.plates = plates;
        let kinds: Vec<(&str, InkKind)> = names
            .iter()
            .enumerate()
            .map(|(index, name)| (name.as_str(), if index == 67 { Opaque } else { Normal }))
            .collect();
        let list = shown(&kinds, false);
        let started = std::time::Instant::now();
        for _ in 0..48 {
            let covered = cover(&t, &list).expect("covers");
            std::hint::black_box(covered);
        }
        let took = started.elapsed();
        // The time is the speed run's, not this test's: a note only.
        eprintln!("48 covers of a 68-plane tile in {took:?}");
    }

    /// The shown inks of `shown` on `substrate`.
    fn on(shown: ShownInks, substrate: Substrate) -> ShownInks {
        ShownInks { substrate, ..shown }
    }

    /// the share of the substrate left uncovered, on kraft.
    #[test]
    fn the_share_in_cover() {
        let kraft = Substrate {
            kind: SubstrateKind::Paper,
            color: [190, 150, 105],
        };
        let share = |covered: &Covered| covered.share().map(<[u8]>::to_vec);
        // (a) Cyan under White.
        let t = tile(&[("Cyan", [200; 4]), ("White", [255, 128, 0, 255])]);
        let list = shown(&[("Cyan", Normal), ("White", Opaque)], false);
        let c = cover(&t, &on(list.clone(), kraft)).expect("(a) covers");
        assert_eq!(
            samples(&c, "Cyan"),
            [0, 100, 200, 0],
            "(a) Cyan under White"
        );
        assert_eq!(samples(&c, "White"), [255, 128, 0, 255], "(a) White");
        assert_eq!(share(&c), Some(vec![0, 127, 255, 0]), "(a) the share");

        let c = cover(&t, &list).expect("(e) covers on white paper");
        assert_eq!(
            samples(&c, "Cyan"),
            [0, 100, 200, 0],
            "(e) Cyan under White"
        );
        assert_eq!(share(&c), None, "(e) no share on white paper");
        // (b) Cyan all 0 under White.
        let zero = tile(&[("Cyan", [0; 4]), ("White", [255, 128, 0, 255])]);
        assert!(cover(&zero, &list).is_none(), "(b) nothing changes");
        let c = cover(&zero, &on(list, kraft)).expect("(b) covers on kraft");
        assert_eq!(samples(&c, "Cyan"), [0; 4], "(b) Cyan unchanged");
        assert_eq!(
            samples(&c, "White"),
            [255, 128, 0, 255],
            "(b) White unchanged"
        );
        assert_eq!(share(&c), Some(vec![0, 127, 255, 0]), "(b) the share");
        // (c) T over O, each by its own laid value: 255 · (127 / 255)² = 63.25.
        let t = tile(&[("O", [128; 4]), ("T", [128; 4])]);
        let list = shown(&[("O", Opaque), ("T", Technical)], false);
        let c = cover(&t, &on(list, kraft)).expect("(c) covers");
        assert_eq!(samples(&c, "O"), [64; 4], "(c) O under T");
        assert_eq!(share(&c), Some(vec![63; 4]), "(c) the share");
        // (d) White alone, in its color and in black.
        let t = tile(&[("White", [255, 128, 0, 255])]);
        let alone = shown(&[("White", Opaque)], false);
        let c = cover(&t, &on(alone.clone(), kraft)).expect("(d) covers alone");
        assert_eq!(
            samples(&c, "White"),
            [255, 128, 0, 255],
            "(d) White unchanged"
        );
        assert_eq!(share(&c), Some(vec![0, 127, 255, 0]), "(d) the share");
        let black = ShownInks {
            black: true,
            ..on(alone.clone(), kraft)
        };
        assert!(cover(&t, &black).is_none(), "(d) alone in black");
        assert!(cover(&t, &alone).is_none(), "(e) alone on white paper");
        // (f) a varnish alone keeps its plane.
        let t = tile(&[("V", [200; 4])]);
        let varnish = on(shown(&[("V", Varnish)], false), kraft);
        assert!(cover(&t, &varnish).is_none(), "(f) a varnish alone");
    }

    /// the shade near the substrate.
    #[test]
    fn shade_near_the_substrate() {
        let white = SUBSTRATE_WHITE;
        assert_eq!(shade([255, 255, 255], white), Some([232, 232, 232]));
        assert_eq!(shade([247, 250, 255], white), Some([232, 232, 232]));
        assert_eq!(shade([246, 255, 255], white), None);
        assert_eq!(
            shade([205, 145, 100], [200, 150, 100]),
            Some([182, 136, 91])
        );
    }
}
