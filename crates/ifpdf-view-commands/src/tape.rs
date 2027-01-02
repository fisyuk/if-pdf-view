//! The Tape Measure lives in `ifpdf-view-tape`, a built-in
//! extension on View's interface. Here: its registration,
//! the readings' frame of a shown view and the re-exports of its geometry, which the Size Gauge,
//! the Ink Meter and Simulate Seamless Print share.

use crate::extension::PagePoint;
use crate::registry::{CommandId, ToolbarPlace};
use crate::view::View;

#[cfg(test)]
pub use ifpdf_view_tape::angle_of;
pub use ifpdf_view_tape::{Measure, angle_text, end_point, inside};

/// The tape's ε and the shown box's of quality control are one.
const _: () = assert!(ifpdf_view_tape::EPSILON == ifpdf_view_qc::SHOWN_EPSILON);
/// The tape's toolbar group is View's Measure.
const _: () = assert!(ifpdf_view_tape::MEASURE_GROUP == ToolbarPlace::MEASURE);

/// The readings of the line `from`–`to` (`ifpdf_view_tape::measure`), its ends View's points
/// converted at the border of the interface.
pub fn measure(device: [f64; 6], stage: [f64; 4], from: PagePoint, to: PagePoint) -> Measure {
    use crate::guest::page_point;
    ifpdf_view_tape::measure(device, stage, page_point(from), page_point(to))
}

/// The tool's id.
pub const TAPE: &str = ifpdf_view_tape::TAPE;
pub const TAPE_SET: CommandId = CommandId::new(ifpdf_view_tape::TAPE_SET);
pub const TAPE_CLEAR: CommandId = CommandId::new(ifpdf_view_tape::TAPE_CLEAR);
pub const TAPE_SHOW: CommandId = CommandId::new(ifpdf_view_tape::TAPE_SHOW);

/// The page of a shown view with its readings' frame: its device matrix and what the window shows, of
/// the upright page whatever angle it is shown at.
pub(crate) fn frame(view: &View) -> Option<([f64; 6], [f64; 4])> {
    Some((view.page_device()?, view.upright_stage()?))
}

/// The Tape Measure, a guest of the interface registered as the built-in extension `view.tape`.
///
pub(crate) fn guest() -> Box<dyn ifpdf_view_extension::Guest> {
    Box::new(ifpdf_view_tape::Tape::new())
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::Registrar;
    use crate::extension::Content;
    use crate::units::Units;
    use crate::view::apply;

    const PLAIN: [f64; 6] = [1.0, 0.0, 0.0, -1.0, 0.0, 198.43];
    const PLAIN_SIZE: [f64; 2] = [283.46, 198.43];
    /// x' = 2y − 60, y' = 2x − 40: `/Rotate 90` with `/UserUnit 2`.
    const TURNED: [f64; 6] = [0.0, 2.0, 2.0, 0.0, -60.0, -40.0];
    const TURNED_SIZE: [f64; 2] = [200.0, 300.0];
    const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

    /// A page of `size` as its own stage: nothing repeated.
    fn page([w, h]: [f64; 2]) -> [f64; 4] {
        [0.0, 0.0, w, h]
    }

    fn point(x: f64, y: f64) -> PagePoint {
        PagePoint { page: 1, x, y }
    }

    /// The label's flags: sizes, ends, clockwise.
    fn all() -> [bool; 3] {
        [true, true, false]
    }

    /// The label's lines of the tape's (`ifpdf_view_tape::label_lines`), in View's unit.
    fn label_lines(m: &Measure, unit: Units, flags: [bool; 3]) -> Vec<ifpdf_view_extension::Text> {
        ifpdf_view_tape::label_lines(m, crate::guest::unit(unit), flags)
    }

    /// The English lines of `texts`.
    fn english(texts: Vec<ifpdf_view_extension::Text>) -> Vec<String> {
        let mut r = Registrar::new();
        r.add(&crate::ViewExtension).unwrap();
        let texts = texts.into_iter().map(crate::guest::built_in_text);
        let content = Content::List(texts.map(Content::Label).collect());
        crate::panels::lines(r.text_tables(), &content)
            .iter()
            .map(|line| line.trim().to_string())
            .collect()
    }

    /// a negative angle has "−"; one that rounds to 0 has no sign, and −180 is 180, counted
    /// either way.
    #[test]
    fn a_negative_angle() {
        for (angle, text) in [(-32.96, "−32.96"), (-0.001, "0.00"), (-180.0, "180.00")] {
            assert_eq!(angle_text(angle, false), text);
            assert_eq!(angle_text(-angle, true), text);
        }
        assert_eq!(angle_text(180.0, true), "180.00");
    }

    #[test]
    fn the_readings() {

        let (from, to) = (point(10.0, 93.4), point(156.52, 188.42));
        let m = measure(PLAIN, page(PLAIN_SIZE), from, to);
        let (a, b) = (apply(PLAIN, [from.x, from.y]), apply(PLAIN, [to.x, to.y]));
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        assert!((m.distance - dx.hypot(dy)).abs() < 1e-9, "{m:?}");
        assert_eq!(format!("{:.2}", m.distance), "174.63");
        assert!(
            (m.angle - (-dy).atan2(dx).to_degrees()).abs() < 1e-9,
            "{m:?}"
        );
        assert_eq!(format!("{:.2}", m.angle), "32.96");
        assert_eq!(
            [format!("{:.2}", m.width), format!("{:.2}", m.height)],
            ["146.52", "95.02"]
        );
        assert_eq!(
            english(label_lines(&m, Units::Millimeters, all())),
            [
                "Distance 61.61 mm",
                "Angle 32.96°",
                "Width 51.69 mm · Height 33.52 mm",
                "From 3.53, 37.05 mm",
                "To 55.22, 3.53 mm",
            ]
        );
        let plain = [false; 3];
        assert_eq!(
            english(label_lines(&m, Units::Inches, plain))[0],
            "Distance 2.425 in"
        );
        let clockwise = [false, false, true];
        assert_eq!(
            english(label_lines(&m, Units::Millimeters, clockwise))[1],
            "Angle −32.96°"
        );

        // The turned and scaled matrix: a level user segment shows straight down, 100 pt.
        let m = measure(
            TURNED,
            page(TURNED_SIZE),
            point(50.0, 100.0),
            point(100.0, 100.0),
        );
        assert_eq!(
            english(label_lines(&m, Units::Millimeters, all()))[..3],
            [
                "Distance 35.28 mm",
                "Angle −90.00°",
                "Width 0.00 mm · Height 35.28 mm"
            ]
        );
        assert_eq!(
            end_point(TURNED, page(TURNED_SIZE), [140.0, 60.0]),
            Some([50.0, 100.0])
        );
        assert_eq!(
            end_point(TURNED, page(TURNED_SIZE), [250.0, 60.0]),
            Some([50.0, 130.0])
        );

        // The identity: a line pointing left reads 180, never −180.
        let size = [100.0, 100.0];
        let left = measure(IDENTITY, page(size), point(10.0, 0.0), point(0.0, 0.0));
        assert_eq!(left.angle, 180.0);
        let texts: Vec<String> = [
            ((0.0, 0.0), (10.0, 1e-12)),
            ((10.0, 0.0), (0.0, 0.0)),
            ((10.0, 0.0), (0.0, 1e-12)),
        ]
        .into_iter()
        .map(|((x0, y0), (x1, y1))| {
            let m = measure(IDENTITY, page(size), point(x0, y0), point(x1, y1));
            angle_text(m.angle, false)
        })
        .collect();
        assert_eq!(texts, ["0.00", "180.00", "180.00"]);

        // An end 1e-7 pt left of the shown box reads 0.00, not -0.00.
        let ends = [false, true, false];
        let m = measure(PLAIN, page(PLAIN_SIZE), point(-1e-7, 93.4), to);
        let lines = english(label_lines(&m, Units::Millimeters, ends));
        assert!(lines[2].starts_with("From 0.00, "), "{lines:?}");
    }



    #[test]
    fn a_clamped_end_is_inside() {
        let s = 0.7;
        let device = [s, 0.0, 0.0, -s, -s * 0.1, s * (198.43 + 0.1)];
        let size = [s * 283.46, s * 198.43];
        let u = end_point(device, page(size), [size[0], 0.0]).unwrap();
        assert!(apply(device, u)[0] > size[0], "the case overshoots");
        assert!(inside(device, page(size), u));
        let past = end_point(
            device,
            page([size[0] + 1e-3, size[1]]),
            [size[0] + 1e-3, 0.0],
        )
        .unwrap();
        assert!(!inside(device, page(size), past));
        // The exact top edge of a page whose height the engine's `f32` side rounds down.
        let h = 1275.591;
        let size = [907.087, f64::from(h as f32)];
        assert!(size[1] < h, "the case rounds down");
        assert!(inside(
            [1.0, 0.0, 0.0, -1.0, 0.0, size[1]],
            page(size),
            [0.0, h]
        ));
    }
}
