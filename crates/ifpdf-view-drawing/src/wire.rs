//! A mode's outlines drawn into a cell:
//! polylines in default user space through the cell's matrix into an 8-bit mask of
//! coverage, a line `width` device pixels wide anti-aliased by its distance from each pixel's
//! center.

/// The mask of `lines` (polylines in default user space) through `matrix` (`[a, b, c, d, e, f]`,
/// default user space to the cell's pixels, the cell's top left at the origin) on a cell of
/// `size` pixels, row by row from the top: each pixel's coverage `clamp(width / 2 + 0.5 − d, 0,
/// 1)` as 0 to 255, `d` the distance from its center to the nearest line, in pixels.
pub fn wire_mask(
    lines: &[Vec<[f64; 2]>],
    matrix: [f64; 6],
    [columns, rows]: [usize; 2],
    width: f64,
) -> Vec<u8> {
    let mut mask = vec![0u8; columns * rows];
    if !width.is_finite() {
        return mask;
    }
    let reach = width / 2.0 + 0.5;
    for line in lines {
        for [p, q] in segments(line, matrix) {
            segment([columns, rows], [p, q], reach, |at, _, [x, y]| {
                let coverage = (reach - x.hypot(y)).clamp(0.0, 1.0);
                let value = (coverage * 255.0).round() as u8;
                if let Some(pixel) = mask.get_mut(at) {
                    *pixel = (*pixel).max(value);
                }
            });
        }
    }
    mask
}

/// The segments of a polyline through `matrix`; of one point, that point twice.
pub(crate) fn segments(
    line: &[[f64; 2]],
    matrix: [f64; 6],
) -> impl Iterator<Item = [[f64; 2]; 2]> + '_ {
    let [a, b, c, d, e, f] = matrix;
    let place = move |[x, y]: [f64; 2]| [a * x + c * y + e, b * x + d * y + f];
    let alone = match line {
        [point] => Some([place(*point); 2]),
        _ => None,
    };
    let pairs = line
        .array_windows()
        .map(move |[p, q]| [place(*p), place(*q)]);
    alone.into_iter().chain(pairs)
}

/// One segment `p`–`q` (pixels) over a cell of `columns` × `rows`: row by row, `each` with the
/// place, the center and the center less the segment's nearest point of the pixels whose centers
/// may lie within `reach` of it.
pub(crate) fn segment(
    [columns, rows]: [usize; 2],
    [p, q]: [[f64; 2]; 2],
    reach: f64,
    mut each: impl FnMut(usize, [f64; 2], [f64; 2]),
) {
    if !p.iter().chain(q.iter()).all(|value| value.is_finite()) {
        return;
    }
    let index = |value: f64, most: usize| value.clamp(-1.0, most as f64) as i64;
    let top = index((p[1].min(q[1]) - reach - 0.5).ceil(), rows);
    let bottom = index((p[1].max(q[1]) + reach - 0.5).floor(), rows);
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let length = dx * dx + dy * dy;
    for row in top.max(0)..=bottom.min(rows as i64 - 1) {
        let cy = row as f64 + 0.5;
        // The part of the segment within the reach of the row's centers, grown by the reach.
        let [t0, t1] = if dy.abs() < 1e-12 {
            [0.0, 1.0]
        } else {
            let [one, two] = [(cy - reach - p[1]) / dy, (cy + reach - p[1]) / dy];
            [one.min(two).max(0.0), one.max(two).min(1.0)]
        };
        let [xa, xb] = [p[0] + t0 * dx, p[0] + t1 * dx];
        let left = index((xa.min(xb) - reach - 0.5).ceil(), columns);
        let right = index((xa.max(xb) + reach - 0.5).floor(), columns);
        for column in left.max(0)..=right.min(columns as i64 - 1) {
            let cx = column as f64 + 0.5;
            let t = if length > 0.0 {
                (((cx - p[0]) * dx + (cy - p[1]) * dy) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let off = [cx - p[0] - t * dx, cy - p[1] - t * dy];
            each(row as usize * columns + column as usize, [cx, cy], off);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The distance from `point` to the segment `p`–`q`.
    fn distance(point: [f64; 2], p: [f64; 2], q: [f64; 2]) -> f64 {
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let t = ((point[0] - p[0]) * dx + (point[1] - p[1]) * dy) / (dx * dx + dy * dy);
        let t = t.clamp(0.0, 1.0);
        (point[0] - p[0] - t * dx).hypot(point[1] - p[1] - t * dy)
    }

    /// each pixel of the mask against the coverage its center's distance to
    /// the lines gives.
    #[test]
    fn a_line_in_the_mask() {
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let cases: [(&str, Vec<[f64; 2]>); 4] = [
            ("level", vec![[3.0, 10.3], [60.0, 10.3]]),
            ("upright", vec![[20.7, 4.0], [20.7, 58.0]]),
            (
                "30°",
                vec![[5.2, 7.9], [5.2 + 50.0 * cos, 7.9 + 50.0 * sin]],
            ),
            (
                "ring",
                vec![[12.4, 30.6], [50.1, 33.2], [41.7, 55.9], [12.4, 30.6]],
            ),
        ];
        for (name, line) in &cases {
            for width in [1.0, 2.0] {
                let mask = wire_mask(
                    std::slice::from_ref(line),
                    [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                    [64, 64],
                    width,
                );
                for (index, value) in mask.iter().enumerate() {
                    let center = [(index % 64) as f64 + 0.5, (index / 64) as f64 + 0.5];
                    let d = (line.windows(2))
                        .map(|pair| distance(center, pair[0], pair[1]))
                        .fold(f64::INFINITY, f64::min);
                    let expected = (width / 2.0 + 0.5 - d).clamp(0.0, 1.0) * 255.0;
                    assert!(
                        (f64::from(*value) - expected).abs() <= 1.0,
                        "{name}, width {width}, pixel {center:?}: {value} for {expected}"
                    );
                }
            }
        }
    }
}
