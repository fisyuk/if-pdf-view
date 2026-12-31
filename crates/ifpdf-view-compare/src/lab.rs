//! Color: the difference of two Lab values.

use crate::settings::of_delta;

/// CIEDE2000 (ISO/CIE 11664-6:2022), all weights 1.
pub fn delta_e([l1, a1, b1]: [f64; 3], [l2, a2, b2]: [f64; 3]) -> f64 {
    let seventh = |c: f64| {
        let c = c.powi(7);
        (c / (c + 25f64.powi(7))).sqrt()
    };
    // a* is stretched near the neutral axis.
    let stretch = 1.5 - 0.5 * seventh((a1.hypot(b1) + a2.hypot(b2)) / 2.0);
    let (a1, a2) = (a1 * stretch, a2 * stretch);
    let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
    let hue = |a: f64, b: f64| {
        if a == 0.0 && b == 0.0 {
            0.0
        } else {
            b.atan2(a).to_degrees().rem_euclid(360.0)
        }
    };
    let (h1, h2) = (hue(a1, b1), hue(a2, b2));
    let neutral = c1 * c2 == 0.0;
    let turn = match h2 - h1 {
        _ if neutral => 0.0,
        d if d > 180.0 => d - 360.0,
        d if d < -180.0 => d + 360.0,
        d => d,
    };
    let mean_hue = match h1 + h2 {
        sum if neutral => sum,
        sum if (h1 - h2).abs() <= 180.0 => sum / 2.0,
        sum if sum < 360.0 => (sum + 360.0) / 2.0,
        sum => (sum - 360.0) / 2.0,
    };
    let (light, chroma) = ((l1 + l2) / 2.0, (c1 + c2) / 2.0);
    let wave =
        |weight: f64, times: f64, by: f64| weight * (times * mean_hue + by).to_radians().cos();
    let t = 1.0
        + wave(-0.17, 1.0, -30.0)
        + wave(0.24, 2.0, 0.0)
        + wave(0.32, 3.0, 6.0)
        + wave(-0.20, 4.0, -63.0);
    let off = (light - 50.0).powi(2);
    let by_light = 1.0 + 0.015 * off / (20.0 + off).sqrt();
    let by_chroma = 1.0 + 0.045 * chroma;
    let by_hue = 1.0 + 0.015 * chroma * t;
    let bend = 60.0 * (-((mean_hue - 275.0) / 25.0).powi(2)).exp();
    let cross = -bend.to_radians().sin() * 2.0 * seventh(chroma);
    let dl = (l2 - l1) / by_light;
    let dc = (c2 - c1) / by_chroma;
    let dh = 2.0 * (c1 * c2).sqrt() * (turn / 2.0).to_radians().sin() / by_hue;
    (dl * dl + dc * dc + dh * dh + cross * dc * dh)
        .max(0.0)
        .sqrt()
}

/// A sample of three planes, PCSLAB in 8 bits as ICC.1 encodes it; also a mean of samples.
pub(crate) fn decoded([l, a, b]: [f64; 3]) -> [f64; 3] {
    [l * 100.0 / 255.0, a - 128.0, b - 128.0]
}

/// How far a color of three planes is from paper, as a strength.
pub(crate) fn strength_of_print(color: [u8; 3]) -> u8 {
    const PAPER: [u8; 3] = [255, 128, 128];
    if color == PAPER {
        return 0;
    }
    let [color, paper] = [color, PAPER].map(|c| decoded(c.map(f64::from)));
    of_delta(delta_e(color, paper))
}
