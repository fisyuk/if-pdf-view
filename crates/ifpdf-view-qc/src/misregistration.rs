//! How far and which way each ink stands from its place when the inks do not meet.
//! Any two inks stand at most D apart, so each goes D / 2; the
//! way comes from the document, the number of the try and the ink's name alone, so it depends on no
//! other ink and on no zoom. The plates are moved by `ifpdf_view_drawing::moved`.

use ifpdf_view_document::{Tilt, sha256};

/// The distance D in micrometers: the default, the most.
pub const APART: [u32; 2] = [200, 10_000];

/// Micrometers in an inch, twice: a pixel at `ppi` is 25400 / ppi, and an ink goes D / 2.
const TWO_INCHES: u64 = 50_800;

/// One try: the distance, the document and the number its ways are drawn from, and the angle the page
/// is shown at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Apart {
    /// D, the greatest distance between any two inks, in micrometers.
    pub microns: u32,
    /// The hash of the file the document is of: one file's first ways are not every file's, and a
    /// document made anew from it keeps them.
    pub document: [u8; 32],
    pub seed: u32,
    /// The inks are shifted on the sheet, so the way of each turns with the page.
    pub tilt: Tilt,
}

impl Apart {
    /// D / 2 in whole pixels, rounded down: ⌊microns · ppi / 50800⌋. At 0 no ink moves; from 1 on
    /// every ink does.
    pub fn reach(&self, ppi: u32) -> u32 {
        u32::try_from(self.length(ppi) / TWO_INCHES).unwrap_or(u32::MAX)
    }

    /// D / 2 at `ppi` in parts of [`TWO_INCHES`] to a pixel.
    fn length(&self, ppi: u32) -> u64 {
        u64::from(self.microns) * u64::from(ppi)
    }

    /// The way of the ink `name` on the upright page, radians: the first 8 bytes of SHA-256 over the
    /// file's hash, the seed and the name, as a part of the full turn.
    fn way(&self, name: &str) -> f64 {
        let mut bytes = self.document.to_vec();
        bytes.extend_from_slice(&self.seed.to_be_bytes());
        bytes.extend_from_slice(name.as_bytes());
        let hash = sha256(&bytes);
        let mut head = [0; 8];
        head.copy_from_slice(hash.get(..8).unwrap_or(&[0; 8]));
        u64::from_be_bytes(head) as f64 / 2f64.powi(64) * std::f64::consts::TAU
    }

    /// Where an ink stands from its place at `ppi`, whole pixels right and down of the page as it is
    /// shown, turned by its angle: the pixel nearest
    /// to the true place among those no further than D / 2, so that no two inks ever stand more
    /// than D apart.
    pub fn offset(&self, ink: &str, ppi: u32) -> [i32; 2] {
        let length = self.length(ppi);
        let far = length as f64 / TWO_INCHES as f64;
        let way = self.way(ink) + self.tilt.degrees().to_radians();
        let (down, right) = way.sin_cos();
        let (x, y) = (far * right, far * down);
        let within = |[x, y]: [i64; 2]| {
            let [x, y, unit, length] =
                [x.into(), y.into(), TWO_INCHES.into(), length.into()].map(i128::unsigned_abs);
            (x * x + y * y) * unit * unit <= length * length
        };
        let off = |[i, j]: [i64; 2]| (i as f64 - x).hypot(j as f64 - y);
        // The true place is on the circle, and a whole pixel inside it lies within two of it.
        let around = |at: f64| {
            let near = at.floor() as i64;
            near - 1..=near + 2
        };
        around(x)
            .flat_map(|i| around(y).map(move |j| [i, j]))
            .filter(|at| within(*at))
            .min_by(|one, other| off(*one).total_cmp(&off(*other)))
            .map_or([0, 0], |at| {
                at.map(|v| i32::try_from(v).unwrap_or_default())
            })
    }
}
