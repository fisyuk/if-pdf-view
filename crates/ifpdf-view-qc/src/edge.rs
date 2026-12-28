//! Where a line of the Size Gauge catches the artwork's edge:
//! the rule on the page's painted edges as polylines in shown points, in a strip
//! about the pointer's foot whose sizes are logical pixels at the view's zoom.
//!
//!
//!

/// Along the line each way from the foot, logical pixels.
pub const HALF: f64 = 24.0;
/// Across the line each way: the tool's reach.
pub const REACH: f64 = 6.0;
/// The most a piece's two ends differ across the line for it to lie along.
pub const ALONG: f64 = 1.0;
/// Pieces whose places are within it of a place give its strength.
pub const SAME: f64 = 0.5;
/// The least strength of a place caught.
pub const LEAST: f64 = 2.0;
/// The tolerance of the engine's query and of the curves flattened, logical pixels.
pub const TOLERANCE: f64 = 0.25;
/// The work one strip's query may take (the engine's `Query::budget`, shared by the copies of a
/// repeat it meets), after which it gives up and the line goes freely for that move: 8 ms of the
/// engine's reference machine. The unit is the engine's [`ifpdf_geometry::WORK_PER_MS`] a ms (one
/// unit about 10 ns of query work): a count, never a clock, so a page and a strip take the same
/// work on any machine.
///
///
///
///
///
///
///
pub const BUDGET: u64 = 8 * ifpdf_geometry::WORK_PER_MS;
/// The work the questions of a frame's newest move may take together, for all the windows:
/// 5 ms of the engine's reference machine, 16.1 at the
/// worst pace of [`BUDGET`]'s doc, under a frame of 16.7 at 60 Hz. What does not fit goes to a job.
pub const MOVE_BUDGET: u64 = 5 * ifpdf_geometry::WORK_PER_MS;
/// The work one question may take in that job: the engine's own default, about 21 ms.
pub const LATE_BUDGET: u64 = 1 << 21;

/// Where to look: the pointer's foot (shown points), the lines' angle on the shown page
/// (degrees counterclockwise from the level, y down), a logical pixel in shown points.
///
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub foot: [f64; 2],
    pub angle: f64,
    pub pixel: f64,
}

/// The normal of lines at `angle` degrees on the shown page, y down: `(sin a, cos a)`, written
/// exactly at 0 and 90 (the gauge's one normal).
pub fn normal(angle: f64) -> [f64; 2] {
    match angle {
        0.0 => [0.0, 1.0],
        90.0 => [1.0, 0.0],
        _ => {
            let (sin, cos) = angle.to_radians().sin_cos();
            [sin, cos]
        }
    }
}

/// A point as `u` across and `t` along from the foot: `n` the normal, `d = (cos a, −sin a)`.
fn across(strip: &Strip, [x, y]: [f64; 2]) -> (f64, f64) {
    let [sin, cos] = normal(strip.angle);
    let [dx, dy] = [x - strip.foot[0], y - strip.foot[1]];
    (dx * sin + dy * cos, dx * cos - dy * sin)
}

/// The strip's box in shown points, `[left, top, right, bottom]`: `HALF` along, `REACH` and
/// `ALONG` more across.
pub fn strip_box(strip: &Strip) -> [f64; 4] {
    let [sin, cos] = normal(strip.angle);
    let (along, wide) = (HALF * strip.pixel, (REACH + ALONG) * strip.pixel);
    let [fx, fy] = strip.foot;
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for (u, t) in [
        (-wide, -along),
        (-wide, along),
        (wide, -along),
        (wide, along),
    ] {
        let [x, y] = [fx + u * sin + t * cos, fy + u * cos - t * sin];
        out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
    }
    out
}

/// `u` of the place caught across the strip (shown points), or none. Every segment
/// of every line is cut to `|t| ≤ HALF`; a piece lies along where its ends differ by at most
/// `ALONG` in `u`, its place the mean of their `u`, its length the difference of their `t`. A
/// place's strength sums the lengths of the pieces whose places are within `SAME` of it; of the
/// places within `REACH` of at least `LEAST`, the nearest to the foot, then the stronger, then the
/// lesser `u`.
pub fn caught(lines: &[Vec<[f64; 2]>], strip: &Strip) -> Option<f64> {
    let pixel = strip.pixel;
    let (half, reach, along, same) = (HALF * pixel, REACH * pixel, ALONG * pixel, SAME * pixel);
    let mut pieces: Vec<(f64, f64)> = Vec::new();
    for line in lines {
        for (&a, &b) in line.iter().zip(line.iter().skip(1)) {
            let ((ua, ta), (ub, tb)) = (across(strip, a), across(strip, b));
            let dt = tb - ta;
            let (s0, s1) = if dt == 0.0 {
                if ta.abs() > half {
                    continue;
                }
                (0.0, 1.0)
            } else {
                let (from, to) = ((-half - ta) / dt, (half - ta) / dt);
                (from.min(to).max(0.0), from.max(to).min(1.0))
            };
            if s0 >= s1 {
                continue;
            }
            let du = ub - ua;
            let (u0, u1) = (ua + s0 * du, ua + s1 * du);
            if (u1 - u0).abs() > along {
                continue;
            }
            let place = (u0 + u1) / 2.0;
            if place.abs() <= reach + same {
                pieces.push((place, ((s1 - s0) * dt).abs()));
            }
        }
    }
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut sums = Vec::with_capacity(pieces.len() + 1);
    sums.push(0.0);
    for (_, length) in &pieces {
        sums.push(sums.last().copied().unwrap_or_default() + length);
    }
    let mut best: Option<(f64, f64)> = None;
    for &(place, _) in &pieces {
        if place.abs() > reach {
            continue;
        }
        let lo = pieces.partition_point(|(other, _)| *other < place - same);
        let hi = pieces.partition_point(|(other, _)| *other <= place + same);
        let sum = |at: usize| sums.get(at).copied().unwrap_or_default();
        let strength = sum(hi) - sum(lo);
        if strength < LEAST * pixel {
            continue;
        }
        let better = best.is_none_or(|(at, was)| {
            let (near, then) = (place.abs(), at.abs());
            near < then || (near == then && (strength > was || (strength == was && place < at)))
        });
        if better {
            best = Some((place, strength));
        }
    }
    best.map(|(place, _)| place)
}


#[cfg(test)]
mod tests {
    use super::*;
    use ifpdf_host::Cancel;
    use ifpdf_view_document::Document;
    use ifpdf_view_document::testing::*;
    use ifpdf_view_drawing::{LayerChoice, Painted, Strokes};

    const LEVEL: Strip = Strip {
        foot: [0.0, 0.0],
        angle: 0.0,
        pixel: 1.0,
    };

    fn level(y: f64, from: f64, to: f64) -> Vec<[f64; 2]> {
        vec![[from, y], [to, y]]
    }

    fn near(found: Option<f64>, meant: f64, within: f64) -> bool {
        found.is_some_and(|found| (found - meant).abs() <= within)
    }

    /// the rule on lines by hand, a pixel of 1.
    #[test]
    fn the_catch_rule() {
        assert_eq!(caught(&[level(3.3, -30.0, 30.0)], &LEVEL), Some(3.3));
        let two = [level(-2.0, -5.0, 5.0), level(4.0, -20.0, 20.0)];
        assert_eq!(
            caught(&two, &LEVEL),
            Some(-2.0),
            "the nearest, not the strongest"
        );
        assert_eq!(caught(&[level(6.0, -30.0, 30.0)], &LEVEL), Some(6.0));
        assert_eq!(caught(&[level(6.4, -30.0, 30.0)], &LEVEL), None);
        assert_eq!(caught(&[vec![[-30.0, -30.0], [30.0, 30.0]]], &LEVEL), None);
        let (dx, dy) = (2.0, 2.0 * 3f64.sqrt());
        let zigzag: Vec<[f64; 2]> = (0..20)
            .map(|k| [-20.0 + dx * f64::from(k), if k % 2 == 0 { 0.0 } else { dy }])
            .collect();
        assert_eq!(caught(&[zigzag], &LEVEL), None, "60° sides 4 long");
        assert_eq!(caught(&[level(3.0, -0.75, 0.75)], &LEVEL), None, "1.5 long");
        let pair = [level(3.0, -0.75, 0.75), level(3.3, -0.75, 0.75)];
        assert_eq!(
            caught(&pair, &LEVEL),
            Some(3.0),
            "two at one place, the nearer"
        );
        // An arc of radius 10 as chords of sagitta 1/4, its bottom 3 below the foot at a quarter
        // of one chord: caught at that chord's mean u.
        let (r, bottom): (f64, f64) = (10.0, 3.0);
        let step = 2.0 * (1.0 - 0.25 / r).acos();
        let first = 90f64.to_radians() - step / 4.0 - 3.0 * step;
        let arc: Vec<[f64; 2]> = (0..8)
            .map(|k| {
                let at = first + step * f64::from(k);
                [r * at.cos(), bottom - r + r * at.sin()]
            })
            .collect();
        let chord = (arc[3][1] + arc[4][1]) / 2.0;
        assert!(
            (bottom - arc[3][1] - 0.06).abs() < 0.01 && (bottom - arc[4][1] - 0.56).abs() < 0.01
        );
        assert!(near(caught(&[arc], &LEVEL), chord, 1e-9), "{chord}");
        // At 24°: a segment at 24° 3 across, caught there; past HALF along, nothing; under a band
        // at 0, nothing.
        let slanted = Strip {
            angle: 24.0,
            ..LEVEL
        };
        let [nx, ny] = normal(24.0);
        let [dx, dy] = [ny, -nx];
        let on = |from: f64, to: f64| {
            vec![
                [3.0 * nx + from * dx, 3.0 * ny + from * dy],
                [3.0 * nx + to * dx, 3.0 * ny + to * dy],
            ]
        };
        assert!(near(caught(&[on(-30.0, 30.0)], &slanted), 3.0, 1e-9));
        assert_eq!(caught(&[on(25.0, 40.0)], &slanted), None, "past HALF");
        assert_eq!(caught(&[on(-30.0, 30.0)], &LEVEL), None);
    }

    /// Default user space to shown points, `[a, b, c, d, e, f]`, of `edges_pdf()`'s pages: page 1
    /// and page 2 flipped, page 3 turned by `/Rotate 90`.
    fn shown_of(page: usize) -> [f64; 6] {
        match page {
            1 => [1.0, 0.0, 0.0, -1.0, 0.0, EDGES_PAGE[1]],
            2 => [1.0, 0.0, 0.0, -1.0, 0.0, EDGES_TURNED.0[1]],
            _ => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        }
    }

    fn apply([a, b, c, d, e, f]: [f64; 6], [x, y]: [f64; 2]) -> [f64; 2] {
        [a * x + c * y + e, b * x + d * y + f]
    }

    fn invert([a, b, c, d, e, f]: [f64; 6]) -> [f64; 6] {
        let det = a * d - b * c;
        let [ia, ib, ic, id] = [d / det, -b / det, -c / det, a / det];
        [ia, ib, ic, id, -(ia * e + ic * f), -(ib * e + id * f)]
    }

    /// The work of `gauge_edge` but the session's mapping: the strip's box to the engine through
    /// the inverse of `device`, the lines back to shown points, the rule.
    fn catch(painted: &Painted, device: [f64; 6], strip: &Strip, inks: &[&str]) -> Option<f64> {
        let [left, top, right, bottom] = strip_box(strip);
        catch_in(painted, device, strip, inks, [[left, top], [right, bottom]])
    }

    fn catch_in(
        painted: &Painted,
        device: [f64; 6],
        strip: &Strip,
        inks: &[&str],
        [[left, top], [right, bottom]]: [[f64; 2]; 2],
    ) -> Option<f64> {
        let back = invert(device);
        let corners =
            [[left, top], [right, top], [left, bottom], [right, bottom]].map(|p| apply(back, p));
        let area = corners.iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |[x0, y0, x1, y1], [x, y]| [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)],
        );
        let mut left = BUDGET;
        let edges = painted
            .edges(
                area,
                TOLERANCE * strip.pixel,
                Strokes::Outline,
                inks,
                &mut left,
                None,
            )
            .unwrap()
            .unwrap();
        let lines: Vec<Vec<[f64; 2]>> = edges
            .into_iter()
            .map(|edge| edge.points.into_iter().map(|p| apply(device, p)).collect())
            .collect();
        caught(&lines, strip)
    }

    const INKS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

    /// `Painted` and `caught` over `edges_pdf()`, at 300 ppi and scale 1 unless said.
    #[test]
    fn edges_of_the_measuring_page() {
        let document = Document::open(edges_pdf()).unwrap();
        let cancel = Cancel::new();
        let walk = |page: usize, layers: &LayerChoice| {
            Painted::new(&document, page, layers, &cancel).unwrap()
        };
        let painted = walk(1, &LayerChoice::Document);
        let device = shown_of(1);
        let pixel = 72.0 / 300.0;
        let below = |at: [f64; 2], by: f64, pixel: f64| Strip {
            foot: apply(device, [at[0], at[1] - by * pixel]),
            angle: 0.0,
            pixel,
        };
        // The lone "x": the foot 4 pixels below its baseline, under it.
        let [x, y] = EDGES_X;
        let foot = [x + 1.7, y];
        assert!(near(
            catch(&painted, device, &below(foot, 4.0, pixel), &INKS),
            -4.0 * pixel,
            0.01
        ));
        // The disc asked over its whole box, its bottom from 3 pixels below.
        let ([cx, cy], r) = EDGES_DISC;
        let strip = below([cx, cy - r], 3.0, pixel);
        let whole = [
            apply(device, [cx - r - 1.0, cy + r + 1.0]),
            apply(device, [cx + r + 1.0, cy - r - 1.0]),
        ];
        assert!(near(
            catch_in(&painted, device, &strip, &INKS, whole),
            -3.0 * pixel,
            pixel / 2.0
        ));
        // The picture and each fade's middle: nothing.
        let at = |p: [f64; 2]| Strip {
            foot: apply(device, p),
            angle: 0.0,
            pixel,
        };
        assert_eq!(
            catch(&painted, device, &at([80.0, 64.0]), &INKS),
            None,
            "the picture"
        );
        for [x0, y0, x1, y1] in EDGES_FADES {
            let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
            assert_eq!(catch(&painted, device, &at(middle), &INKS), None, "a fade");
        }
        // From 4 pixels below over "nox": black, the tint, the white text on the picture.
        for [x, y] in [EDGES_BLACK, EDGES_TINT, EDGES_WHITE] {
            let strip = below([x + 3.0, y], 4.0, pixel);
            assert!(
                near(
                    catch(&painted, device, &strip, &INKS),
                    -4.0 * pixel,
                    pixel / 2.0
                ),
                "{y}"
            );
        }
        // The M+Y text by its inks; the Cyan panel's top edge.
        let [x, y] = EDGES_MY;
        let my = below([x + 3.0, y], 4.0, pixel);
        assert_eq!(
            catch(&painted, device, &my, &["Cyan", "Black"]),
            None,
            "M+Y, C and K shown"
        );
        let top = EDGES_PANEL[3];
        let above = Strip {
            foot: apply(device, [80.0, top + 4.0 * pixel]),
            angle: 0.0,
            pixel,
        };
        assert!(near(
            catch(&painted, device, &above, &["Cyan", "Black"]),
            4.0 * pixel,
            1e-6
        ));
        let some = ["Cyan", "Yellow", "Black"];
        assert!(
            near(
                catch(&painted, device, &my, &some),
                -4.0 * pixel,
                pixel / 2.0
            ),
            "Yellow"
        );
        // The rule of 0.04 mm: a hairline at 75 ppi (the engine's reach of a round join, half the
        // width times √2, at most half the tolerance), two sides at 600.
        let ([from, to], y, width) = EDGES_RULE;
        let middle = (from + to) / 2.0;
        let coarse = 72.0 / 75.0;
        assert!(width / 2.0 * std::f64::consts::SQRT_2 <= TOLERANCE * coarse / 2.0);
        let strip = below([middle, y], 4.0, coarse);
        assert!(
            near(catch(&painted, device, &strip, &INKS), -4.0 * coarse, 1e-6),
            "75 ppi"
        );
        let fine = 72.0 / 600.0;
        let strip = below([middle, y], 4.0, fine);
        let side = -4.0 * fine + width / 2.0;
        assert!(
            near(catch(&painted, device, &strip, &INKS), side, 1e-3),
            "600 ppi"
        );
        // The layer's line: caught, and not with its group off.
        let [x, y] = EDGES_LAYER;
        let strip = below([x + 3.0, y], 4.0, pixel);
        assert!(near(
            catch(&painted, device, &strip, &INKS),
            -4.0 * pixel,
            pixel / 2.0
        ));
        let off = walk(1, &LayerChoice::States(vec![(EDGES_GROUP, false)]));
        assert_eq!(catch(&off, device, &strip, &INKS), None, "the group off");
        // Page 2 under a band at 24°: the lone "x"'s turned baseline.
        let turned = walk(2, &LayerChoice::Document);
        let (size, degrees) = EDGES_TURNED;
        let device = shown_of(2);
        let turn = edges_turn(size, degrees);
        let foot = apply(
            device,
            apply(turn, [EDGES_X[0] + 1.7, EDGES_X[1] - 4.0 * pixel]),
        );
        let strip = Strip {
            foot,
            angle: degrees,
            pixel,
        };
        assert!(
            near(catch(&turned, device, &strip, &INKS), -4.0 * pixel, 0.01),
            "page 2"
        );
        // Page 3 under a band at 90: that baseline seen upright.
        let rotated = walk(3, &LayerChoice::Document);
        let device = shown_of(3);
        let foot = apply(device, [EDGES_X[0] + 1.7, EDGES_X[1] - 4.0 * pixel]);
        let strip = Strip {
            foot,
            angle: 90.0,
            pixel,
        };
        assert!(
            near(catch(&rotated, device, &strip, &INKS), 4.0 * pixel, 0.01),
            "page 3"
        );
    }
}
