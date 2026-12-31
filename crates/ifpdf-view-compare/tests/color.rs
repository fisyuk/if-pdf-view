//! The test of a pixel by color: three planes, Lab as ICC.1 encodes PCSLAB in 8 bits.

use ifpdf_view_compare::{Kernel, delta_e, of_delta};

type Color = [u8; 3];

const PAPER: Color = [255, 128, 128];
const INK: Color = [102, 180, 90];
/// The tested pixels, across and down.
const SIZE: (usize, usize) = (12, 9);
/// 2 Delta E.
const FLOOR: u8 = 4;

/// The strengths and the count `forgiven` of two pages, each the color of a pixel by its column and row; those of the
/// margin are under 0 or past [`SIZE`].
fn tested(
    tolerance: u32,
    floor: u8,
    a: impl Fn(i64, i64) -> Color,
    b: impl Fn(i64, i64) -> Color,
) -> (Option<Vec<u8>>, u32) {
    let mut kernel = Kernel::new(tolerance).unwrap();
    let m = kernel.margin() as i64;
    let (w, h) = (SIZE.0 as i64, SIZE.1 as i64);
    let planes = |page: &dyn Fn(i64, i64) -> Color| {
        [0, 1, 2].map(|n| -> Vec<u8> {
            (-m..h + m)
                .flat_map(|y| (-m..w + m).map(move |x| (x, y)))
                .map(|(x, y)| page(x, y)[n])
                .collect()
        })
    };
    let (a, b) = (planes(&a), planes(&b));
    let [a, b] = [&a, &b].map(|page| page.each_ref().map(Vec::as_slice));
    let tested = kernel.test_color(a, b, SIZE, floor).unwrap();
    (tested.strengths.map(<[u8]>::to_vec), tested.forgiven)
}

/// The Delta E of two colors, in half steps.
fn apart(one: Color, other: Color) -> u8 {
    let lab = |[l, a, b]: Color| {
        [
            f64::from(l) * 100.0 / 255.0,
            f64::from(a) - 128.0,
            f64::from(b) - 128.0,
        ]
    };
    of_delta(delta_e(lab(one), lab(other)))
}

/// Two flat pages differ everywhere by the Delta E of their colors, in half steps.
#[test]
fn the_strength_is_the_difference_of_the_two_colors() {
    let all = SIZE.0 * SIZE.1;
    for (one, other) in [
        (PAPER, INK),
        ([120, 140, 100], [131, 140, 100]),
        ([120, 140, 100], [120, 149, 100]),
        ([120, 140, 100], [120, 140, 111]),
    ] {
        let strength = apart(one, other);
        assert!(strength >= FLOOR);
        for tolerance in 0..=2 {
            let of = |floor| tested(tolerance, floor, |_, _| one, |_, _| other);
            assert_eq!(of(strength), (Some(vec![strength; all]), 0));
            // Under the floor it is neither a difference nor a forgiven one.
            assert_eq!(of(strength + 1), (None, 0));
        }
    }
    // Two grays of L* 40 and 60: at the mean 50 the weight of lightness is 1, so the Delta E is 20.
    let gray = |l| move |_, _| [l, 128, 128];
    let (strengths, _) = tested(1, FLOOR, gray(102), gray(153));
    assert_eq!(strengths, Some(vec![40; all]));
}

/// An edge of ink that lies `by` pixels further on the second page: no difference up to the tolerance. A pixel more, and
/// the first and the last pixel of the strip between the two edges have nothing like them near on the other page.
#[test]
fn a_color_near_the_pixel_forgives_as_far_as_the_tolerance() {
    let from = 5;
    for tolerance in 0..=2 {
        for by in 0..=tolerance + 1 {
            for down in [false, true] {
                let edge = |to: i64| {
                    move |x: i64, y: i64| {
                        if (if down { y } else { x }) < to {
                            INK
                        } else {
                            PAPER
                        }
                    }
                };
                let (reach, by) = (i64::from(tolerance), i64::from(by));
                let (strengths, forgiven) = tested(tolerance, FLOOR, edge(from), edge(from + by));
                let along = |n: usize| (if down { n / SIZE.0 } else { n % SIZE.0 }) as i64 - from;
                let strengths = strengths.unwrap_or(vec![0; SIZE.0 * SIZE.1]);
                let mut between = 0;
                for (n, &strength) in strengths.iter().enumerate() {
                    let at = along(n);
                    between += u32::from((0..by).contains(&at));
                    let differs = by > reach && (at == 0 || at == reach);
                    assert_eq!(
                        strength >= FLOOR,
                        differs,
                        "tolerance {tolerance}, by {by}, down {down}, pixel {n}"
                    );
                }
                // Every pixel of the strip has two colors: it is told or it is forgiven.
                let told = strengths.iter().filter(|&&s| s >= FLOOR).count() as u32;
                assert_eq!(told + forgiven, between);
            }
        }
    }
}

/// A stroke a pixel wide, on the second page half on each of two pixels: no pixel there has its color, the mean has.
#[test]
fn what_is_forgiven_is_counted() {
    let half = [178, 154, 109];
    let one = |x: i64, _| if x == 5 { INK } else { PAPER };
    let two = |x: i64, _| if x == 5 || x == 6 { half } else { PAPER };
    let rows = SIZE.1 as u32;
    assert_eq!(tested(1, FLOOR, one, two), (None, 2 * rows));
    let (strengths, forgiven) = tested(0, FLOOR, one, two);
    let differ = strengths.unwrap().iter().filter(|&&s| s >= FLOOR).count();
    assert_eq!((differ as u32, forgiven), (2 * rows, 0));

    // An edge a pixel further: its strip counts while the two colors differ by the floor or more.
    let edge = |to: i64| move |x: i64, _| if x < to { INK } else { PAPER };
    let of = |floor| tested(1, floor, edge(5), edge(6));
    let floor = apart(INK, PAPER);
    assert_eq!((of(floor), of(floor + 1)), ((None, rows), (None, 0)));
}
