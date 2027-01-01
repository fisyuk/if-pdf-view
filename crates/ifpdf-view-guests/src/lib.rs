//! What the built-in extensions share beside the interface: the
//! pure formatting the moved functions use, over the interface's [`Unit`] and [`Text`]. View's
//! core formats by the same functions (`ifpdf-view-commands`, `units.rs`), so a length or a page
//! list reads alike wherever it is shown. And the one stored look of a tool's marks ([`look`]),
//! which every built-in extension that marks places reads and writes alike. And the signs of a caught
//! place ([`signs`]).

#![forbid(unsafe_code)]

pub mod units {
    //! Lengths, areas, sizes, margins, page lists and file sizes, in the unit asked.
    //!

    pub use ifpdf_view_extension::length;
    use ifpdf_view_extension::{MM_PER_POINT, Text, Unit};

    /// The number of a zoom's percent: whole, under 1 % with one digit after the point, which the
    /// texts write by the language's own mark.
    pub fn percent(percent: f64) -> String {
        let tenths = (percent * 10.0).round() / 10.0;
        if tenths < 1.0 {
            format!("{tenths:.1}")
        } else {
            format!("{}", percent.round())
        }
    }

    /// The number of a covered area: Σ v / 255 pixels at `ppi`, each
    /// (1 / ppi)² in²; mm² and pt² with 2 decimals, in² with 3.
    ///
    pub fn covered_number(sum: u64, ppi: u32, unit: Unit) -> String {
        let pixels = sum as f64 / 255.0;
        let side = 1.0 / f64::from(ppi.max(1));
        match unit {
            Unit::Millimeters => format!("{:.2}", pixels * (25.4 * side).powi(2)),
            Unit::Inches => format!("{:.3}", pixels * side.powi(2)),
            Unit::Points => format!("{:.2}", pixels * (72.0 * side).powi(2)),
        }
    }

    /// A covered area with its unit, from the texts of each language (`meter-covered-<u>`):
    /// "645.16 mm²", "1.000 in²", "5184.00 pt²" in English.
    pub fn covered(sum: u64, ppi: u32, unit: Unit) -> Text {
        in_unit(
            "meter-covered",
            unit,
            vec![("a", covered_number(sum, ppi, unit))],
        )
    }

    /// The message `id` in `unit`: the id followed by the unit's short name (`meter-area-mm`), so
    /// each language's texts name the unit.
    pub fn in_unit(id: &str, unit: Unit, args: Vec<(&str, String)>) -> Text {
        Text::message(format!("{id}-{}", unit.short()), args)
    }

    /// A length as [`length`] writes it with `finer` decimals more: a
    /// code's module and bar width one more (mm 3, in 4, pt 3), and a red line whose value and
    /// bound would read alike one more again.
    pub fn length_finer(points: f64, unit: Unit, finer: usize) -> String {
        match unit {
            Unit::Millimeters => format!("{:.*}", 2 + finer, points * MM_PER_POINT),
            Unit::Inches => format!("{:.*}", 3 + finer, points / 72.0),
            Unit::Points => format!("{:.*}", 2 + finer, points),
        }
    }

    /// "210.00 × 297.00 mm" (`length-size-<u>`).
    pub fn size(width: f64, height: f64, unit: Unit) -> Text {
        in_unit(
            "length-size",
            unit,
            vec![("w", length(width, unit)), ("h", length(height, unit))],
        )
    }

    /// The rows of four margins `[left, top, right, bottom]` in points: one, "3.00 mm each side"
    /// (`length-each-<u>`), when the four formatted values agree; else two, "left 3.00 · right
    /// 5.00 mm" and "top 3.00 · bottom 3.00 mm" (`margins-across-<u>`, `margins-down-<u>`).
    pub fn margins(sides: [f64; 4], unit: Unit) -> Vec<Text> {
        let [left, top, right, bottom] = sides.map(|side| length(side, unit));
        if left == top && left == right && left == bottom {
            return vec![in_unit("length-each", unit, vec![("v", left)])];
        }
        vec![
            in_unit(
                "margins-across",
                unit,
                vec![("left", left), ("right", right)],
            ),
            in_unit("margins-down", unit, vec![("top", top), ("bottom", bottom)]),
        ]
    }

    /// The pages of groups of first and last page of a document of `count` pages: "all pages"
    /// when they cover every page (`pages-all`), else "page 2" (`pages-one`) or "pages 1–3, 5"
    /// (`pages-several`); past [`PAGE_RANGES`] ranges, the first of them and "… and n more"
    /// (`info-more`), so a file's list of pages stays short.
    pub fn pages(groups: &[[u32; 2]], count: usize) -> Text {
        let merged = merged(groups);
        if let [[1, last]] = merged.as_slice()
            && usize::try_from(*last).is_ok_and(|last| last >= count)
            && count > 0
        {
            return Text::Key("pages-all".to_string());
        }
        let one = matches!(merged.as_slice(), [[first, last]] if first == last);
        let id = if one { "pages-one" } else { "pages-several" };
        let named = Text::message(id, vec![("list", list(&merged))]);
        more(named, merged.len())
    }

    /// The numbers alone of the pages of `groups`:
    /// "1–3, 5", every page too; past [`PAGE_RANGES`] ranges, the first of them and
    /// "… and n more" (`info-more`).
    pub fn page_numbers(groups: &[[u32; 2]]) -> Text {
        let merged = merged(groups);
        more(Text::Plain(list(&merged)), merged.len())
    }

    /// The ranges of `groups` sorted, those that touch or overlap joined.
    fn merged(groups: &[[u32; 2]]) -> Vec<[u32; 2]> {
        let mut sorted: Vec<[u32; 2]> = groups.to_vec();
        sorted.sort_unstable();
        let mut merged: Vec<[u32; 2]> = Vec::new();
        for [first, last] in sorted {
            match merged.last_mut() {
                Some(run) if first <= run[1].saturating_add(1) => run[1] = run[1].max(last),
                _ => merged.push([first, last]),
            }
        }
        merged
    }

    /// The first [`PAGE_RANGES`] of `merged`: "1–3, 5".
    fn list(merged: &[[u32; 2]]) -> String {
        merged
            .iter()
            .take(PAGE_RANGES)
            .map(|[first, last]| {
                if first == last {
                    first.to_string()
                } else {
                    format!("{first}–{last}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// `named`, then "… and n more" where `ranges` passes [`PAGE_RANGES`].
    fn more(named: Text, ranges: usize) -> Text {
        match ranges.checked_sub(PAGE_RANGES) {
            Some(more) if more > 0 => Text::Join(vec![
                named,
                Text::Plain(" ".to_string()),
                Text::message("info-more", vec![("n", more.to_string())]),
            ]),
            _ => named,
        }
    }

    /// The most page ranges [`pages`] names.
    pub const PAGE_RANGES: usize = 10;

    /// A file's size: under 1000 bytes "812 bytes"; else one decimal of the largest of kB, MB,
    /// GB by 1000 that keeps the number at least 1 ("1.2 MB").
    pub fn file_size(bytes: u64) -> Text {
        if bytes < 1000 {
            return Text::message("size-bytes", vec![("n", bytes.to_string())]);
        }
        let value = bytes as f64;
        let (id, divisor) = if value >= 1e9 {
            ("size-gb", 1e9)
        } else if value >= 1e6 {
            ("size-mb", 1e6)
        } else {
            ("size-kb", 1e3)
        };
        Text::message(id, vec![("v", format!("{:.1}", value / divisor))])
    }

    /// The short name of an output intent's standard, by its `/S`; another subtype as it is.
    pub fn intent_standard(subtype: &str) -> &str {
        match subtype {
            "GTS_PDFX" => "PDF/X",
            "GTS_PDFA1" => "PDF/A",
            "ISO_PDFE1" => "PDF/E",
            other => other,
        }
    }

    /// An ICC profile class (ICC.1:2022, 7.2.5) in words (`icc-class-<signature>`); any other
    /// as the engine gives it.
    pub fn icc_class(class: &str) -> Text {
        match class {
            "scnr" | "mntr" | "prtr" | "link" | "spac" | "abst" | "nmcl" => {
                Text::Key(format!("icc-class-{class}"))
            }
            other => Text::Plain(other.to_string()),
        }
    }

    /// A substitute font's file name without its extension ("PDFESymbol-Regular.pfa" →
    /// "PDFESymbol-Regular").
    pub fn substitute(file: &str) -> &str {
        file.rsplit_once('.').map_or(file, |(stem, _)| stem)
    }

    /// The names of the arguments these functions give, so a caller holding argument names as
    /// static strings converts them.
    pub const ARGUMENTS: [&str; 10] = [
        "a", "w", "h", "v", "left", "right", "top", "bottom", "list", "n",
    ];
}

pub mod signs {
    //! The signs of what an end or a line caught, the Tape Measure's and the Size Gauge's alike,
    //! in logical pixels of the surface.

    use ifpdf_view_extension::{Mark, Shape, SnapKind, Space, Style};

    /// Half the side of [`square`].
    const HALF: f64 = 3.5;

    /// The square, 7 across, about the surface's place `at`: the handle of an end that stands, and the
    /// sign of a caught end.
    pub fn square([x, y]: [f64; 2], style: Style) -> Mark {
        surface(
            Shape::Rectangle {
                left: x - HALF,
                bottom: y + HALF,
                right: x + HALF,
                top: y - HALF,
            },
            style,
        )
    }

    /// The sign of the caught place `at` of the surface by its kind: a square, a diamond, a diagonal
    /// cross, an hourglass. The cross is two `Line`s: a `Lines` equals only itself, so the overlay
    /// would be new at every look.
    pub fn sign(kind: SnapKind, at: [f64; 2], style: Style) -> Vec<Mark> {
        let to = |[x, y]: [f64; 2]| [at[0] + x, at[1] + y];
        let polygon = |corners: [[f64; 2]; 4]| {
            let corners = corners.map(to).to_vec();
            vec![surface(Shape::Polygon(corners), style)]
        };
        let line = |from: [f64; 2], end: [f64; 2]| surface(Shape::Line(to(from), to(end)), style);
        match kind {
            SnapKind::End => vec![square(at, style)],
            SnapKind::Corner => polygon([[0.0, -5.5], [5.5, 0.0], [0.0, 5.5], [-5.5, 0.0]]),
            SnapKind::Crossing => vec![
                line([-4.5, -4.5], [4.5, 4.5]),
                line([-4.5, 4.5], [4.5, -4.5]),
            ],
            SnapKind::Line => polygon([[-4.5, -5.5], [4.5, -5.5], [-4.5, 5.5], [4.5, 5.5]]),
        }
    }

    fn surface(shape: Shape, style: Style) -> Mark {
        Mark {
            space: Space::Surface,
            shape,
            style,
        }
    }
}

pub mod look {
    //! The look of a tool's marks, the one stored type of the built-in extensions that mark places:
    //! its
    //! color, one of the seven ready ones by its name or any of the display's sRGB as `#rrggbb`,
    //! and its Fading in percent.
    //! The stored names, `color` and `fading`, are read here once;
    //! and the settings' line of the two, the one form of it in every tool.

    use std::borrow::Cow;

    use ifpdf_view_extension::{Content, Invocation, MarkColors, MarkLook, Text};
    use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
    use serde::Deserialize;
    use serde_json::{Map, Value, json};

    /// Fading's least and most in percent: the artwork in its own colors, a
    /// white sheet.
    pub const FADING_RANGE: [u32; 2] = [0, 100];

    /// The ready colors in the order of their squares: the tools' four,
    /// then three more; the first is the default.
    pub const READY: [[u8; 3]; 7] = [
        [220, 0, 0],
        [0, 150, 0],
        [0, 70, 255],
        [230, 0, 200],
        [255, 140, 0],
        [0, 180, 200],
        [130, 80, 0],
    ];

    /// The ready colors' names, stored and in the settings of a command, in [`READY`]'s order.
    pub const NAMES: [&str; 7] = ["red", "green", "blue", "magenta", "orange", "cyan", "brown"];

    /// A Fading asked for, clamped to 0 to 100.
    pub fn clamp_fading(percent: i64) -> u32 {
        let [least, most] = FADING_RANGE;
        percent.clamp(i64::from(least), i64::from(most)) as u32
    }

    /// A ready color by its name, or `#rrggbb` in either case of letters; `None` for other words.
    pub fn read(text: &str) -> Option<[u8; 3]> {
        if let Some((ready, _)) = READY.into_iter().zip(NAMES).find(|(_, name)| *name == text) {
            return Some(ready);
        }
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
        Some([r, g, b])
    }

    /// The name of a ready color.
    fn ready(rgb: [u8; 3]) -> Option<&'static str> {
        let mut named = READY.into_iter().zip(NAMES);
        named.find(|(ready, _)| *ready == rgb).map(|(_, name)| name)
    }

    /// The stored and the settings' form: a ready color's name, else `#rrggbb`.
    pub fn name(rgb: [u8; 3]) -> String {
        let [r, g, b] = rgb;
        ready(rgb).map_or_else(|| format!("#{r:02x}{g:02x}{b:02x}"), String::from)
    }

    /// The color's name for a person: the message `look-<name>` of a ready one, else `#rrggbb`.
    pub fn words(rgb: [u8; 3]) -> Text {
        match ready(rgb) {
            Some(name) => Text::Key(format!("look-{name}")),
            None => Text::Plain(name(rgb)),
        }
    }

    /// The look of a tool's marks: its color and its Fading.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Look {
        pub color: [u8; 3],
        pub fading: u32,
    }

    impl Look {
        /// The look kept in an extension's settings, each value read alone: a color that is
        /// neither a ready one's name nor `#rrggbb` and a Fading that is no whole number are
        /// `default`'s; a Fading is clamped to 0 to 100.
        pub fn read(stored: &Value, default: Look) -> Look {
            let color = stored.get("color").and_then(Value::as_str).and_then(read);
            let fading = stored
                .get("fading")
                .and_then(Value::as_i64)
                .map(clamp_fading);
            Look {
                color: color.unwrap_or(default.color),
                fading: fading.unwrap_or(default.fading),
            }
        }

        /// Writes into `into` what differs from `default`: only a choice is stored.
        pub fn write(self, default: Look, into: &mut Map<String, Value>) {
            if self.color != default.color {
                into.insert("color".to_string(), json!(name(self.color)));
            }
            if self.fading != default.fading {
                into.insert("fading".to_string(), json!(self.fading));
            }
        }

        /// The interface's look of a marking in its one color.
        pub fn marking(self) -> MarkLook {
            MarkLook {
                colors: MarkColors::One(self.color),
                fading: self.fading,
            }
        }
    }

    /// A color written by a command's settings: a ready one's name or `#rrggbb`.
    #[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
    #[serde(try_from = "String")]
    pub struct ColorName(pub [u8; 3]);

    impl TryFrom<String> for ColorName {
        type Error = String;

        fn try_from(text: String) -> Result<ColorName, String> {
            read(&text)
                .map(ColorName)
                .ok_or_else(|| format!("{text} is neither #rrggbb nor one of {NAMES:?}"))
        }
    }

    impl JsonSchema for ColorName {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("MarkColor")
        }

        fn json_schema(_: &mut SchemaGenerator) -> Schema {
            let names = NAMES.join("|");
            json_schema!({ "type": "string", "pattern": format!("^({names}|#[0-9A-Fa-f]{{6}})$") })
        }
    }

    /// The settings of a command that sets a mark's color: `color`, or `r`, `g` and `b` (0 to
    /// 255), as View's picker adds them to the run a pick names.
    ///
    #[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct ColorSettings {
        #[serde(default)]
        pub color: Option<ColorName>,
        #[serde(default)]
        pub r: Option<u8>,
        #[serde(default)]
        pub g: Option<u8>,
        #[serde(default)]
        pub b: Option<u8>,
    }

    impl ColorSettings {
        /// The color asked: by `color`, else by all three of `r`, `g` and `b`; else why not.
        pub fn rgb(&self) -> Result<[u8; 3], String> {
            match (&self.color, self.r, self.g, self.b) {
                (Some(ColorName(rgb)), None, None, None) => Ok(*rgb),
                (None, Some(r), Some(g), Some(b)) => Ok([r, g, b]),
                _ => Err("a color is `color`, or `r`, `g` and `b`".to_string()),
            }
        }
    }

    /// The settings of a command that sets a tool's Fading: percent, clamped to 0 to 100.
    #[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct FadingSettings {
        pub percent: i64,
    }

    /// View's command that opens the picker of a mark's color (`ifpdf-view-commands`, `panels.rs`,
    /// `MARK_PICKER`): its settings are the color's command and that command's settings but the color.
    const MARK_PICKER: &str = "mark.picker";

    fn run(id: &str, settings: Value) -> Invocation {
        Invocation {
            id: id.to_string(),
            settings,
        }
    }

    /// A mark's color among a tool's settings: the swatch of `color`, none
    /// ringed, named for a screen reader by `label` and the color's words; a click opens View's picker
    /// for `command`.
    pub fn swatch(label: Text, color: [u8; 3], command: Invocation) -> Content {
        let picker = run(
            MARK_PICKER,
            json!({ "id": command.id, "settings": command.settings }),
        );
        Content::Colors {
            label,
            before: None,
            options: vec![(words(color), color, picker)],
            chosen: usize::MAX,
        }
    }

    /// A tool's Fading in percent and the command that sets it, the one form of Fading in every tool
    /// that fades the page: whole percents, 0 to 100.
    pub fn fading_line(fading: u32, set: &str) -> Content {
        Content::Amount {
            label: Text::Key("look-fading".to_string()),
            value: f64::from(fading),
            decimals: 0,
            unit: Text::Plain("%".to_string()),
            tip: None,
            run: run(set, json!({ "percent": fading })),
            key: "percent".to_string(),
            enabled: true,
            length: None,
            range: None,
            check: None,
        }
    }

    /// The line of a tool's settings that every tool with marks takes: the color of
    /// its marks, its one swatch, and its Fading.
    pub fn look_line(look: Look, color: &str, fading: &str) -> Content {
        let colors = swatch(
            Text::Key("look-color".to_string()),
            look.color,
            run(color, json!({})),
        );
        Content::Line(Box::new(colors), Box::new(fading_line(look.fading, fading)))
    }
}

#[cfg(test)]
mod tests {
    use super::units::percent;

    /// Defects: the digit of a long page's zoom rounded away; "1.0".
    #[test]
    fn a_percent_under_one_has_a_digit() {
        assert_eq!([0.48, 0.96, 157.3].map(percent), ["0.5", "1", "157"]);
    }
}
