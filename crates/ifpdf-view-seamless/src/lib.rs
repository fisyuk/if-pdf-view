





#![forbid(unsafe_code)]

use ifpdf_view_extension::{
    About, Answer, BoxFrame, CheckGroup, Content, CutState, Declaration, Failure, FrameBox, Guest,
    Icon, InkFrame, Invocation, LengthField, PickOption, Query, Reach, RepeatEffect,
    RepeatSettings, Request, Response, SwitchDecl, SwitchPart, Text, Unit,
};
use ifpdf_view_guests::units;
use serde_json::{Value, json};

/// The extension's id, and its switch's.
pub const SEAMLESS: &str = "view.seamless";

const REPEAT_ON: &str = "repeat.on";
const REPEAT_BY: &str = "repeat.by";
const REPEAT_LINES: &str = "repeat.lines";
const REPEAT_FAULTS: &str = "repeat.faults";
const REPEAT_COLOR: &str = "repeat.color";
const REPEAT_COPIES: &str = "repeat.copies";
const REPEAT_TRIM: &str = "repeat.trim";
const REPEAT_OVERHANG: &str = "repeat.overhang";
const REPEAT_STAGGER: &str = "repeat.stagger";
const REPEAT_SIZE: &str = "repeat.size";
const REPEAT_INK: &str = "repeat.ink";
const REPEAT_STEP: &str = "repeat.step";
/// View's picker of a mark's color, run with the command that takes it.
const MARK_PICKER: &str = "mark.picker";

/// The icon of Simulate Seamless Print: the page between two halves of its neighbors.
pub const REPEAT_ICON: &str = "M8 5H16V19H8ZM1 5H5V19H1M23 5H19V19H23";

/// The file boxes in the order of `RepeatSettings::boxes`.
const FILE_BOXES: [FrameBox; 4] = [
    FrameBox::Trim,
    FrameBox::Bleed,
    FrameBox::Crop,
    FrameBox::Media,
];

/// The copies' choices: their names and the axes each repeats on (across, down).
const COPIES: [(&str, [bool; 2]); 3] = [
    ("all", [true, true]),
    ("vertical", [false, true]),
    ("horizontal", [true, false]),
];

/// Makes the guest, for its registration.
pub fn guest() -> Box<dyn Guest> {
    Box::new(Seamless)
}

/// The guest: it holds nothing; every answer reads View's repeat.
struct Seamless;

impl Guest for Seamless {
    fn declare(&self) -> Declaration {
        Declaration {
            about: About {
                id: SEAMLESS.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "command-repeat-on".to_string(),
                about: "extension-view-seamless-about".to_string(),
            },
            switches: vec![SwitchDecl {
                id: SEAMLESS.to_string(),
                group: CheckGroup::Simulate,
                icon: Icon(REPEAT_ICON.to_string()),
            }],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        Ok(match request {
            Request::Switch { window, .. } => {
                let effect = repeat(reach, window)?;
                Response::Switch(Some(part(effect.as_ref())))
            }
            Request::SwitchStatus { window, .. } => {
                Response::Note(repeat(reach, window)?.as_ref().and_then(status))
            }
            _ => Response::Done,
        })
    }
}

/// What View computes of the window's repeat.
fn repeat(reach: &mut dyn Reach, window: u64) -> Result<Option<RepeatEffect>, Failure> {
    match reach.ask(Query::Repeat { window })? {
        Answer::Repeat(effect) => Ok(effect),
        _ => Err(Failure::new("extension.answer")),
    }
}

fn key(id: &str) -> Text {
    Text::Key(id.to_string())
}

fn run(id: &str, settings: Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// A unit's name in a command's settings.
fn unit_name(unit: Unit) -> &'static str {
    match unit {
        Unit::Millimeters => "mm",
        Unit::Inches => "in",
        Unit::Points => "pt",
    }
}

/// Micrometers in a unit's one.
fn microns_in(unit: Unit) -> f64 {
    match unit {
        Unit::Millimeters => 1000.0,
        Unit::Inches => 25_400.0,
        Unit::Points => 25_400.0 / 72.0,
    }
}

/// The decimals of an amount in `unit`.
fn amount_decimals(unit: Unit) -> u8 {
    match unit {
        Unit::Inches => 2,
        Unit::Millimeters | Unit::Points => 1,
    }
}

/// The decimals of a frame's side in `unit`, as `units::size` shows a frame.
fn size_decimals(unit: Unit) -> u8 {
    match unit {
        Unit::Inches => 3,
        Unit::Millimeters | Unit::Points => 2,
    }
}

const UNITS: [Unit; 3] = [Unit::Millimeters, Unit::Inches, Unit::Points];

fn box_name(by: FrameBox) -> &'static str {
    match by {
        FrameBox::Trim => "trim",
        FrameBox::Bleed => "bleed",
        FrameBox::Crop => "crop",
        FrameBox::Media => "media",
        FrameBox::Custom => "custom",
        FrameBox::Ink => "ink",
    }
}

fn of_box(id: &str, by: FrameBox) -> Text {
    Text::message(id, vec![("box", box_name(by).to_string())])
}

fn unit_text(unit: Unit) -> Text {
    Text::message(
        "misregistration-unit",
        vec![("unit", unit_name(unit).to_string())],
    )
}

/// The switch's palette entry, which runs `repeat.on` alone, and its rows while it is on.
fn part(effect: Option<&RepeatEffect>) -> SwitchPart {
    let on = effect.is_some_and(|effect| effect.on);
    SwitchPart {
        label: key("command-repeat-on"),
        on,
        run: run(REPEAT_ON, json!({ "on": !on })),
        note: Some(key("repeat-note")),
        rows: effect.filter(|_| on).map_or_else(Vec::new, lines),
    }
}

/// An amount of the plate trim (`trim`) or Overhang on one axis (`horizontal`), in the window's
/// unit; gray with its reason in its (i) where it is not in effect.
fn amount_line(
    (trim, horizontal): (bool, bool),
    microns: u32,
    why: Option<&str>,
    unit: Unit,
) -> Content {
    let value = f64::from(microns) / microns_in(unit);
    let (id, axis) = if horizontal {
        ("repeat-sides", "horizontal")
    } else {
        ("repeat-ends", "vertical")
    };
    let command = if trim { REPEAT_TRIM } else { REPEAT_OVERHANG };
    Content::Amount {
        label: key(id),
        value,
        decimals: amount_decimals(unit),
        unit: unit_text(unit),
        tip: why.map(key),
        run: run(command, json!({ axis: value, "units": unit_name(unit) })),
        key: axis.to_string(),
        enabled: why.is_none(),
        length: Some(LengthField {
            shown: unit,
            decimals: UNITS.map(amount_decimals),
            key: "units".to_string(),
        }),
        range: None,
        check: None,
    }
}

/// Custom's width (`side` `width`) or height, `points` long, in the window's unit, or the
/// step of By ink…'s shape, gray where `gray` with its reason.
fn size_line(
    command: &str,
    (id, side): (&str, &str),
    points: f64,
    unit: Unit,
    gray: Option<Option<&str>>,
) -> Content {
    let value = points * 25_400.0 / 72.0 / microns_in(unit);
    Content::Amount {
        label: key(id),
        value,
        decimals: size_decimals(unit),
        unit: unit_text(unit),
        tip: gray.flatten().map(key),
        run: run(command, json!({ side: value, "units": unit_name(unit) })),
        key: side.to_string(),
        enabled: gray.is_none(),
        length: Some(LengthField {
            shown: unit,
            decimals: UNITS.map(size_decimals),
            key: "units".to_string(),
        }),
        range: None,
        check: None,
    }
}

/// The repeat's lines of the Quality Control section, while it is on, under the tool's
/// settings or the icons: the frame (a box, Custom and its size, or By ink… and its ink, its box
/// or shape and the shape's step), the copies, Staggered cut but under the shape, the plate trim
/// on a file's box with no cut and Overhang but under the shape, with their amounts while on, the
/// seam lines.
fn lines(effect: &RepeatEffect) -> Vec<Content> {
    let Some(settings) = effect.settings.as_ref() else {
        return Vec::new();
    };
    let unit = settings.unit;
    let mut lines = Vec::new();
    let by = settings.by;
    let custom = settings.own;
    let by_ink = settings.ink && !custom;
    let chosen = if custom {
        FrameBox::Custom
    } else if by_ink {
        FrameBox::Ink
    } else {
        settings.boxed
    };
    let option = |(one, frame): (FrameBox, &BoxFrame)| {
        let note = match frame {
            BoxFrame::Frame([left, top, right, bottom]) => {
                units::size(right - left, bottom - top, unit)
            }
            BoxFrame::Unfit(why) => key(&format!("repeat-{why}")),
            BoxFrame::Absent => Text::Plain(String::new()),
        };
        PickOption {
            name: of_box("repeat-box", one),
            note,
            enabled: !matches!(frame, BoxFrame::Unfit(_)),
            run: run(REPEAT_BY, json!({ "frame": box_name(one) })),
        }
    };
    let own = PickOption {
        name: of_box("repeat-box", FrameBox::Custom),
        note: key("repeat-drag"),
        enabled: true,
        run: run(REPEAT_BY, json!({ "frame": "custom" })),
    };
    let inked = PickOption {
        name: of_box("repeat-box", FrameBox::Ink),
        note: Text::Plain(String::new()),
        enabled: !settings.frame_inks.is_empty(),
        run: run(REPEAT_BY, json!({ "frame": "ink" })),
    };
    let mut boxes = FILE_BOXES.iter().chain([&FrameBox::Custom, &FrameBox::Ink]);
    lines.push(Content::Pick {
        label: key("repeat-by"),
        options: (FILE_BOXES.into_iter().zip(&settings.boxes).map(option))
            .chain([own, inked])
            .collect(),
        chosen: boxes.position(|one| *one == chosen).unwrap_or_default(),
    });
    if custom {
        // Custom's width and height, set about the frame's middle; its place by the mouse alone.
        let [left, top, right, bottom] = effect.frame;
        let [width, height] = [right - left, bottom - top];
        lines.push(size_line(
            REPEAT_SIZE,
            ("repeat-width", "width"),
            width,
            unit,
            None,
        ));
        lines.push(size_line(
            REPEAT_SIZE,
            ("repeat-height", "height"),
            height,
            unit,
            None,
        ));
        lines.push(Content::Line(
            Box::new(Content::Note(key("repeat-drag-hint"))),
            Box::new(Content::Button {
                label: key("repeat-file-box"),
                run: run(REPEAT_BY, json!({ "frame": box_name(by) })),
                enabled: true,
                tip: None,
            }),
        ));
    }
    // By ink…: the ink, its box or its shape, the shape's step, and why it is not in effect.
    let shape = by_ink && settings.shape;
    if by_ink {
        lines.extend(ink_lines(effect, settings, unit));
    }
    let copy = |(name, _): &(&str, [bool; 2])| PickOption {
        name: Text::message("repeat-copy", vec![("copies", (*name).to_string())]),
        note: Text::Plain(String::new()),
        enabled: true,
        run: run(REPEAT_COPIES, json!({ "copies": name })),
    };
    lines.push(Content::Pick {
        label: key("repeat-copies"),
        options: COPIES.iter().map(copy).collect(),
        chosen: (COPIES.iter())
            .position(|(_, axes)| *axes == settings.copies)
            .unwrap_or_default(),
    });
    let inks = &settings.die_inks;
    let stagger = effect.die.clone();
    // Under the shape the cut is the shape's: no Staggered cut.
    if !shape {
        lines.push(Content::Toggle {
            label: key("repeat-stagger"),
            on: stagger.is_some(),
            run: run(REPEAT_STAGGER, json!({ "on": stagger.is_none() })),
            enabled: !inks.is_empty(),
        });
    }
    if inks.is_empty() && !shape {
        lines.push(Content::Note(key("repeat-die-none")));
    }
    if let Some((ink, state)) = &stagger {
        let option = |name: &String| PickOption {
            name: Text::Plain(name.clone()),
            note: Text::Plain(String::new()),
            enabled: true,
            run: run(REPEAT_STAGGER, json!({ "on": true, "ink": name })),
        };
        lines.push(Content::Pick {
            label: key("repeat-die"),
            options: inks.iter().map(option).collect(),
            chosen: inks.iter().position(|one| one == ink).unwrap_or_default(),
        });
        let note = match state {
            CutState::Cut => None,
            CutState::Reading => Some(key("repeat-die-reading")),
            CutState::Open => Some(Text::message("repeat-die-open", vec![("ink", ink.clone())])),
            CutState::Failed(why) => Some(Text::message(
                "repeat-die-failed",
                vec![("reason", why.clone())],
            )),
        };
        lines.extend(note.map(Content::Note));
    }
    let amounts = [
        (true, settings.trim, &effect.trim_why),
        (false, settings.overhang, &effect.overhang_why),
    ];
    // While Custom has a frame of its own, kept or in the hand, the plate trim's lines are not
    // shown; before, Custom is the box with its trim, and they act on it.
    let kept = custom && (effect.held.is_some() || effect.own.is_some());
    // The plate trim trims a file's box: not under the cut, nor By ink…. Overhang
    // moves the copies under the cut too, but not under the shape, whose step is set apart.
    //
    let hidden = |trim: bool| {
        if trim {
            kept || by_ink || stagger.is_some()
        } else {
            shape
        }
    };
    for (trim, on, why) in amounts.into_iter().filter(|(trim, ..)| !hidden(*trim)) {
        let (id, command) = if trim {
            ("repeat-trim", REPEAT_TRIM)
        } else {
            ("repeat-overhang", REPEAT_OVERHANG)
        };
        lines.push(Content::Toggle {
            label: key(id),
            on: on.is_some(),
            run: run(command, json!({ "on": on.is_none() })),
            enabled: true,
        });
        if let Some([sideways, upright]) = on {
            let [x_why, y_why] = why;
            lines.push(amount_line((trim, true), sideways, x_why.as_deref(), unit));
            lines.push(amount_line((trim, false), upright, y_why.as_deref(), unit));
        }
    }
    // The checkbox, then the lines' one swatch, enabled with the lines off:
    // the faults take its color.
    let shown = settings.lines;
    let switch = Content::Toggle {
        label: key("repeat-lines"),
        on: shown,
        run: run(REPEAT_LINES, json!({ "on": !shown })),
        enabled: true,
    };
    let (words, rgb) = settings.color.clone();
    lines.push(Content::Colors {
        label: key("repeat-lines"),
        before: Some(Box::new(switch)),
        options: vec![(
            words,
            rgb,
            run(
                MARK_PICKER,
                json!({ "id": REPEAT_COLOR, "settings": json!({}) }),
            ),
        )],
        chosen: usize::MAX,
    });
    // The layout's faults apart from the lines, where a fault can be marked: elsewhere the
    // copies meet edge to edge. By the settings, so the line does not wait for a die.
    if settings.overhang.is_some() || stagger.is_some() || shape {
        let faults = settings.faults;
        lines.push(Content::Toggle {
            label: key("repeat-faults"),
            on: faults,
            run: run(REPEAT_FAULTS, json!({ "on": !faults })),
            enabled: true,
        });
    }
    lines
}

/// By ink…'s lines: the ink, the frame as its box or its shape, the shape's step, and the
/// note while neither is in effect.
fn ink_lines(effect: &RepeatEffect, settings: &RepeatSettings, unit: Unit) -> Vec<Content> {
    let mut lines = Vec::new();
    let inks = &settings.frame_inks;
    let (ink, state) =
        (effect.ink.clone()).map_or((None, None), |(ink, state)| (Some(ink), Some(state)));
    let option = |name: &String| PickOption {
        name: Text::Plain(name.clone()),
        note: Text::Plain(String::new()),
        enabled: true,
        run: run(REPEAT_INK, json!({ "ink": name })),
    };
    lines.push(Content::Pick {
        label: key("repeat-ink"),
        options: inks.iter().map(option).collect(),
        chosen: (inks.iter())
            .position(|one| Some(one) == ink.as_ref())
            .unwrap_or_default(),
    });
    let shape = settings.shape;
    let using = |(id, shape): (&str, bool)| PickOption {
        name: key(id),
        note: Text::Plain(String::new()),
        enabled: true,
        run: run(REPEAT_INK, json!({ "shape": shape })),
    };
    lines.push(Content::Pick {
        label: key("repeat-ink-use"),
        options: [("repeat-ink-box", false), ("repeat-ink-shape", true)]
            .map(using)
            .into(),
        chosen: usize::from(shape),
    });
    if shape {
        // The step in effect; gray while the shape is not, or on an axis that does not repeat.
        let shaped = state == Some(InkFrame::Shape);
        let gray = |repeats: bool| {
            if !repeats {
                Some(Some("repeat-one-way"))
            } else {
                (!shaped).then_some(None)
            }
        };
        let fields = [
            ("repeat-step-width", "width"),
            ("repeat-step-height", "height"),
        ];
        for ((field, step), repeats) in fields.into_iter().zip(effect.step).zip(effect.repeats) {
            lines.push(size_line(REPEAT_STEP, field, step, unit, gray(repeats)));
        }
    }
    let named = ink.unwrap_or_default();
    let note = match state {
        Some(InkFrame::Reading) => Some(("repeat-ink-reading", None)),
        Some(InkFrame::Empty) => Some(("repeat-ink-empty", None)),
        Some(InkFrame::Outside) => Some(("repeat-ink-outside", None)),
        Some(InkFrame::Open) => Some(("repeat-ink-open", None)),
        Some(InkFrame::Failed(why)) => Some(("repeat-ink-failed", Some(why))),
        Some(InkFrame::Frame | InkFrame::Shape) | None => None,
    };
    lines.extend(note.map(|(id, why)| {
        let mut args = vec![("ink", named.clone())];
        args.extend(why.map(|why| ("reason", why)));
        Content::Note(Text::message(id, args))
    }));
    lines
}

/// The status line's part of Simulate Seamless Print, of the picture shown and not of what was
/// just asked; none while the window repeats nothing.
fn status(effect: &RepeatEffect) -> Option<Text> {
    let repeat = effect.shown.as_ref()?;
    if !repeat.drawn {
        return Some(key("status-repeat-wait"));
    }
    let yes = |on: bool| if on { "yes" } else { "no" }.to_string();
    // The copies overlap on an axis that repeats: the step shorter than the frame's side.
    let ([left, top, right, bottom], [x, y]) = (repeat.frame, repeat.step);
    let [across, down] = repeat.repeats;
    let lends = (across && x < right - left) || (down && y < bottom - top);
    let copies = match repeat.repeats {
        [false, true] => "vertical",
        [true, false] => "horizontal",
        _ => "all",
    };
    let (ink, shaped) = match &effect.ink {
        Some((ink, state)) => (ink.clone(), *state == InkFrame::Shape),
        None => (String::new(), false),
    };
    let stagger = (effect.die.as_ref()).is_some_and(|(_, state)| *state == CutState::Cut);
    Some(Text::message(
        "status-repeat",
        vec![
            ("box", box_name(effect.by).to_string()),
            ("ink", ink),
            ("shape", yes(shaped)),
            ("trim", yes(effect.trimmed.contains(&true))),
            ("overhang", yes(lends)),
            ("copies", copies.to_string()),
            ("stagger", yes(stagger && repeat.cut)),
        ],
    ))
}
