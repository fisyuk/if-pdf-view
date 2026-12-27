//! The unit and the scale of a drawing that names no unit: what is
//! asked about it, and what the person answers. Pure: nothing here reads a drawing or keeps an
//! answer.

use ifpdf_view_extension::{
    Draft, FileChoice, FileNumber, FileQuestion, Invocation, Text, Unit as Shown,
};
use ifpdf_view_guests::units;
use ifpdf_view_shapes::geom::Bbox;
use ifpdf_view_shapes::model::{MAX_COORDINATE, POINTS_PER_MM};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::DxfUnit;
use crate::page::SIDE_MAX;

/// The command that sets the unit and the scale of the drawing in the window.
pub(crate) const UNIT: &str = "dxf.unit";
/// The scales taken, and their decimals: from 0.1 up a line of 800 mm is right within 0.004 mm.
const SCALES: [f64; 2] = [0.001, 1000.0];
const DECIMALS: u8 = 6;

/// A unit a drawing may be answered to be in, in the order they are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) enum Unit {
    #[serde(rename = "mm")]
    Millimeters,
    #[serde(rename = "cm")]
    Centimeters,
    #[serde(rename = "in")]
    Inches,
    #[serde(rename = "ft")]
    Feet,
    #[serde(rename = "m")]
    Meters,
}

const UNITS: [Unit; 5] = [
    Unit::Millimeters,
    Unit::Centimeters,
    Unit::Inches,
    Unit::Feet,
    Unit::Meters,
];

impl Unit {
    pub(crate) fn of_drawing(self) -> DxfUnit {
        match self {
            Unit::Millimeters => DxfUnit::Millimeters,
            Unit::Centimeters => DxfUnit::Centimeters,
            Unit::Inches => DxfUnit::Inches,
            Unit::Feet => DxfUnit::Feet,
            Unit::Meters => DxfUnit::Meters,
        }
    }

    /// Its short name, in settings and in the ids of texts.
    pub(crate) fn short(self) -> &'static str {
        match self {
            Unit::Millimeters => "mm",
            Unit::Centimeters => "cm",
            Unit::Inches => "in",
            Unit::Feet => "ft",
            Unit::Meters => "m",
        }
    }
}

fn one() -> f64 {
    1.0
}

/// The person's answer about a drawing, and the settings of [`UNIT`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Answer {
    pub(crate) unit: Unit,
    /// Multiplies every size of the drawing: 0.001 to 1000.
    #[serde(default = "one")]
    pub(crate) scale: f64,
}

/// What an unanswered drawing is taken as.
const UNANSWERED: Answer = Answer {
    unit: Unit::Millimeters,
    scale: 1.0,
};

impl Answer {
    /// It with its scale as the field writes it; none where the scale is not one that is taken.
    pub(crate) fn taken(self) -> Option<Answer> {
        let [least, most] = SCALES;
        let parts = 10f64.powi(i32::from(DECIMALS));
        (least..=most).contains(&self.scale).then(|| Answer {
            scale: (self.scale * parts).round() / parts,
            ..self
        })
    }

    /// Points in a drawing unit.
    fn factor(self) -> f64 {
        self.unit.of_drawing().millimeters() * self.scale * POINTS_PER_MM
    }

    /// The scale with a point and no zeros at its end; none where it is 1.
    pub(crate) fn scale_told(self) -> Option<String> {
        let told = format!("{:.*}", usize::from(DECIMALS), self.scale);
        let told = told.trim_end_matches('0').trim_end_matches('.');
        (told != "1").then(|| told.to_string())
    }
}

/// What is asked about a drawing that names no unit: kept by View with the open document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct About {
    /// Its width and height, drawing units: the box of its lines, without the page's margin.
    size: [f64; 2],
    /// The most points a drawing unit may have for the drawing to have a page; none where the
    /// drawing has no size and bounds nothing.
    most: Option<f64>,
    /// What it was made by; none while it is unanswered.
    answer: Option<Answer>,
}

impl About {
    /// Of a drawing whose lines take the box `b`, points, as made by `answer`.
    pub(crate) fn new(b: &Bbox, answer: Option<Answer>) -> About {
        let factor = answer.unwrap_or(UNANSWERED).factor();
        let size = [(b.x1 - b.x0) / factor, (b.y1 - b.y0) / factor];
        let far = [b.x0, b.y0, b.x1, b.y1]
            .iter()
            .fold(0.0, |far: f64, at| far.max(at.abs()));
        let bounds = [
            (SIDE_MAX, size[0].max(size[1])),
            (MAX_COORDINATE, far / factor),
        ];
        let most = (bounds.iter())
            .filter(|(_, length)| *length > 0.0)
            .map(|(most, length)| most / length)
            .filter(|most| most.is_finite())
            .reduce(f64::min);
        About { size, most, answer }
    }

    /// Whether the drawing would have no page by `answer`.
    pub(crate) fn too_large(&self, answer: Answer) -> bool {
        self.most.is_some_and(|most| answer.factor() > most)
    }

    /// The question for what the person has chosen so far, its sizes in `shown`.
    pub(crate) fn question(&self, draft: Option<Draft>, shown: Shown) -> FileQuestion {
        let key = |key: &str| Text::Key(key.to_string());
        let before = self.answer.unwrap_or(UNANSWERED);
        let now = draft.map_or(before, |draft| Answer {
            unit: UNITS.get(draft.chosen).copied().unwrap_or(before.unit),
            scale: draft.number.unwrap_or(before.scale),
        });
        let [width, height] = self.size;
        let too_large = self.too_large(now);
        FileQuestion {
            title: key("dxf-unit-title"),
            note: Some(key("dxf-unit-unsaid")),
            choices: (UNITS.iter())
                .map(|&unit| {
                    let factor = Answer { unit, ..now }.factor();
                    FileChoice {
                        label: key(&format!("dxf-unit-{}", unit.short())),
                        result: Some(units::size(width * factor, height * factor, shown)),
                    }
                })
                .collect(),
            chosen: UNITS.iter().position(|unit| *unit == now.unit).unwrap_or(0),
            number: Some(FileNumber {
                label: key("dxf-unit-scale"),
                value: now.scale,
                decimals: DECIMALS,
                range: SCALES,
                about: Some(key("dxf-unit-scale-about")),
            }),
            refused: too_large.then(|| key("error-dxf-unit-large")),
            run: (!too_large).then(|| Invocation {
                id: UNIT.to_string(),
                settings: json!(now),
            }),
        }
    }
}
