//! View's panels: the drawers Objects, Pages,
//! Document, Ink Details and Fonts, Messages and Timing Summary on the left, the sections Inks and
//! Layers on the right; the drawer Debug (`debug.rs`) and the section Quality Control
//! (`quality.rs`) register with them.
//!
//!
//!

use std::collections::HashMap;

use serde_json::{Map, json};

use ifpdf_view_document::{
    Applied, Dot, FileInfo, Layers, Node, Origin, Reading, ScreenLabel, info,
};
use ifpdf_view_drawing::{CHECKER_CELL, PageBoxes, ShownBox, SubstrateKind};
use ifpdf_view_extension::Level;

use crate::Error;
use crate::WindowId;
use crate::error::refused_args;
use crate::extension::{
    Content, Fact, Hover, Invocation, Lead, Panel, PanelSpec, PanelView, PickOption, Registrar,
    Text, TreeItem,
};
use crate::info::{BOXES, InfoState, UNITS};
use crate::inks::{Inks, ShownKind, ValueSource, percent};
use crate::layers::{
    LAYER_ALL, LAYER_ALONE, LAYER_CONFIGURATION, LAYER_FOLD, LAYER_PRINTED, LAYER_VISIBLE,
    ViewLayers, hidden, name, named, path_text,
};
use crate::registry::Icon;
use crate::session::rows::{Walked, own_rows};
use crate::shortcuts::{RowId, Shortcuts};
use crate::texts::TextKey;
use crate::units;
use crate::view::View;

pub const OBJECTS: &str = "view.objects";
pub const PAGES: &str = "view.pages";
pub const MESSAGES: &str = "view.messages";
/// The Document drawer: a guest of `ifpdf-view-browse`, with Fonts.
pub const DOCUMENT: &str = ifpdf_view_browse::DOCUMENT;
pub const INK_DETAILS: &str = "view.ink.details";
pub const FONTS: &str = ifpdf_view_browse::FONTS;
pub const INKS: &str = "view.inks";
pub const LAYERS: &str = "view.layers";

/// The most notes under the tree of Objects; then "… and n more": the Document section's measured
/// cap (`ifpdf_view_browse::TREE_CAP`).
pub const TREE_CAP: usize = ifpdf_view_browse::TREE_CAP;
/// The overlay's colors of the boxes Media, Crop, Bleed, Trim, Art,
/// the Pages drawer's squares the same.
pub const BOX_COLORS: [[u8; 3]; 5] = [
    [0xD0, 0x00, 0xD0],
    [0x00, 0x00, 0x00],
    [0xE0, 0x00, 0x00],
    [0x00, 0x50, 0xFF],
    [0x00, 0xA0, 0x00],
];

/// The boxes of `boxes` with their names' keys, in the order of [`BOX_COLORS`].
fn named_boxes(boxes: &PageBoxes) -> [(&'static str, ShownBox); 5] {
    [
        ("box-media", boxes.media),
        ("box-crop", boxes.crop),
        ("box-bleed", boxes.bleed),
        ("box-trim", boxes.trim),
        ("box-art", boxes.art),
    ]
}

/// The name and the size in `unit` of each declared box of `boxes`, at its place in
/// [`BOX_COLORS`]: what the Pages drawer's rows and the labels at the frames say.
pub fn box_sizes(boxes: &PageBoxes, unit: units::Units) -> [Option<[Text; 2]>; 5] {
    named_boxes(boxes).map(|(name, shown)| {
        let (width, height) = (shown.rect.width(), shown.rect.height());
        (shown.declared).then(|| [key(name), units::size(width, height, unit)])
    })
}

/// Objects: a tree of boxes.
const OBJECTS_ICON: Icon = Icon("M4 3H10V8H4ZM13 10H20V14H13ZM13 17H20V21H13ZM7 8V19H13M7 12H13");
/// Pages: two sheets.
const PAGES_ICON: Icon = Icon("M9 3H19V17H9ZM5 7V21H15");
/// Ink Details: a drop beside three lines.
const INK_DETAILS_ICON: Icon = Icon(
    "M8 4C10.6 7.4 12.6 9.6 12.6 12.6A4.6 4.6 0 0 1 3.4 12.6C3.4 9.6 5.4 7.4 8 4ZM16 7H21M16 12H21M4 20.5H21",
);
/// Messages: a speech bubble.
const MESSAGES_ICON: Icon = Icon("M4 5H20V16H11L7 20V16H4Z");
/// The timing log: a stopwatch, its face, its hand and its crown.
const TIMING_ICON: Icon = Icon(
    "M12 6C16 6 19 9 19 13C19 17 16 20 12 20C8 20 5 17 5 13C5 9 8 6 12 6ZM12 9V13L15 15M10 3H14\
     M12 3V6",
);
/// The timing log's drawer.
pub const TIMING: &str = "view.timing";
/// The drawer's content is built again at most this often.
const TIMING_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

fn key(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

fn message(id: &str, args: Vec<(&'static str, String)>) -> Text {
    Text::Message {
        key: TextKey::message(id),
        args,
    }
}

/// The view of the panel's window.
fn view<'a>(cx: &'a PanelView<'_>) -> Option<&'a View> {
    cx.session().view(cx.window())
}

/// A panel whose content is a function of its view.
struct Own {
    spec: fn() -> PanelSpec,
    content: fn(&PanelView<'_>) -> Content,
}

impl Panel for Own {
    fn spec(&self) -> PanelSpec {
        (self.spec)()
    }

    fn content(&self, cx: &PanelView<'_>) -> Content {
        (self.content)(cx)
    }
}

/// The settings of a picker's opening: not a command, the Window's:
/// the Window opens the ink's color picker when a swatch's run has this id.
pub const INK_PICKER: &str = "ink.picker";

/// The substrate's picker, as [`INK_PICKER`]: not a command,
/// the Window opens the substrate's picker when a swatch's run has this id.
pub const SUBSTRATE_PICKER: &str = "substrate.picker";

/// A mark's picker, as [`INK_PICKER`]: not a command, the
/// Window opens the picker when a swatch's run has this id. Its settings are the color command's
/// `id` and `settings` without the color; `Session::mark_pick` says what the picker shows by them.
pub const MARK_PICKER: &str = "mark.picker";

/// The keys that show the ink at `place` alone: of its first row that has any.
pub(crate) fn alone_key(keys: &Shortcuts, place: usize) -> Option<String> {
    let row = RowId::Command {
        command: crate::INK_ALONE.as_str().to_string(),
        slot: 1,
        settings: Map::from_iter([("place".to_string(), json!(place))]),
    };
    Some(keys.chord_text(keys.keys_of(&row)?, keys.platform()))
}

/// The hint of the row All inks: its keys and those that show the inks one by one, each part left
/// out where its row has none.
fn all_keys(keys: &Shortcuts) -> Text {
    let of = |id: crate::CommandId| {
        let keys =
            (keys.of_command(id.as_str())).map(|chord| keys.chord_text(chord, keys.platform()));
        keys.unwrap_or_else(|| "none".to_string())
    };
    let steps = [crate::INK_ALONE_NEXT, crate::INK_ALONE_PREVIOUS].map(of);
    let [next, previous] = steps;
    let both = next != "none" && previous != "none";
    let step = if next == "none" { &previous } else { &next }.clone();
    let args = vec![
        ("all", of(crate::INK_ALL)),
        ("both", both.to_string()),
        ("step", step),
        ("previous", previous),
    ];
    message("inks-all-key", args)
}

/// The inks section: the "All inks" row, a row per
/// listed ink in print order (eye, swatch, name), the black toggle.
/// the ink rows sortable by dragging, each kind but
/// Normal its mark right of the name, the swatch the own color unless a display color is set,
/// "Reset print order" while the order is changed. the substrate's row first.
fn inks(cx: &PanelView<'_>) -> Content {
    let Some(view) = view(cx).filter(|view| view.document().is_some()) else {
        return Content::Label(key("view-empty"));
    };
    let inks = view.inks();
    let every = inks.list().iter().all(|ink| inks.is_shown(&ink.name));
    let all = Invocation {
        id: crate::INK_ALL.as_str().to_string(),
        settings: json!({}),
    };
    let (process, spots): (Vec<_>, Vec<_>) = inks.list().iter().partition(|ink| !ink.spot);
    let colors = (process.into_iter().chain(spots))
        .filter_map(|ink| ink.swatch)
        .take(4)
        .collect();
    let mut rows = vec![substrate_row(view)];
    rows.push(Content::Row {
        items: vec![
            Content::Eye {
                label: key("inks-all"),
                on: every,
                run: all.clone(),
                enabled: true,
            },
            Content::Swatches {
                colors,
                label: key("inks-all"),
            },
        ],
        selected: every && inks.alone().is_none(),
        dimmed: false,
        tooltip: Some(all_keys(cx.session().shortcuts())),
        run: Some(all),
        context: None,
        tree: None,
        hover: None,
        stop: None,
    });
    let mut sorted = Vec::new();
    let mut keys = Vec::new();
    for (place, ink) in (1..).zip(inks.list()) {
        let name = ink.name.clone();
        // An eye is open exactly when its ink is shown.
        let shown = inks.is_shown(&name);
        // The display color, else the own color: the shade near the substrate.
        let color = inks.color(&name).map(|color| color.rgb());
        let color = color.or(inks.own_color(&name).0);
        let eye = if shown { "inks-hide" } else { "inks-show" };
        let kind = inks.shown_kind(&name);
        let covers = percent(inks.value(&name, inks.overlay()).1);
        let mark = match kind {
            ShownKind::Normal => None,
            ShownKind::SemiOpaque => Some(message(
                "inks-semi-opaque-tip",
                vec![("percent", covers.to_string())],
            )),
            ShownKind::Opaque => Some(key("inks-opaque-tip")),
            ShownKind::Technical => Some(key("inks-technical-tip")),
            ShownKind::Varnish => Some(key("inks-varnish-tip")),
        };
        // The rule, then the kind's source.
        let (source, opacity) = inks.kind_source(&name);
        let mark = mark.map(|tip| Content::KindMark {
            kind,
            tooltip: Text::Join(vec![
                tip,
                plain(" ("),
                source_words(source, opacity),
                plain(")"),
            ]),
        });
        keys.push(name.clone());
        sorted.push(Content::Row {
            items: [
                Content::Eye {
                    label: message(eye, vec![("ink", name.clone())]),
                    on: shown,
                    run: Invocation {
                        id: crate::INK_VISIBLE.as_str().to_string(),
                        settings: json!({ "ink": name, "on": !shown }),
                    },
                    enabled: true,
                },
                Content::Swatch {
                    color,
                    label: plain(name.clone()),
                    run: Some(Invocation {
                        id: INK_PICKER.to_string(),
                        settings: json!({ "ink": name }),
                    }),
                },
            ]
            .into_iter()
            .chain(mark)
            .collect(),
            selected: inks.alone() == Some(name.as_str()),
            dimmed: !ink.on_page,
            // The one place on macOS that tells the keys of the inks.
            tooltip: Some(if !ink.on_page {
                message("inks-not-on-page", vec![("page", view.page().to_string())])
            } else if let Some(key) = alone_key(cx.session().shortcuts(), place) {
                message("inks-alone-key", vec![("ink", name.clone()), ("key", key)])
            } else {
                plain(name.clone())
            }),
            run: None,
            context: Some(Invocation {
                id: crate::INK_ALONE.as_str().to_string(),
                settings: json!({ "ink": name }),
            }),
            tree: None,
            hover: None,
            stop: None,
        });
    }
    rows.push(Content::Sortable {
        rows: sorted,
        keys,
        run: move_ink,
    });
    rows.push(Content::Toggle {
        label: key("inks-black"),
        on: inks.black(),
        run: Invocation {
            id: crate::INK_BLACK.as_str().to_string(),
            settings: json!({ "on": !inks.black() }),
        },
        enabled: true,
        hint: None,
    });
    if inks.order_changed() {
        rows.push(Content::Button {
            label: key("inks-reset-order"),
            run: Invocation {
                id: crate::INK_ORDER_RESET.as_str().to_string(),
                settings: json!({}),
            },
            enabled: true,
            tip: None,
        });
    }
    Content::List(rows)
}

/// What Ink Details says of the printing method of `ink`: the method's own name, "(changed)"
/// after the user chose it, "Not Set (changed)" where the user put none over the file's.
fn method_words(inks: &Inks, ink: &str) -> Option<Text> {
    let method = inks.method(ink);
    let changed = inks.source_of_method(ink) == ValueSource::Changed;
    let name = match method {
        Some(method) => method.text(),
        None if changed => key("method-not-set"),
        None => return None,
    };
    Some(if changed {
        Text::Join(vec![name, plain(" ("), key("source-changed"), plain(")")])
    } else {
        name
    })
}

/// The words of a value's source: "from the file", "from the host", "default",
/// "changed", "file: values differ", "by the method"; a file's or host's kind from an opacity strictly between 0
/// and 1 with that value.
pub fn source_words(source: ValueSource, opacity: Option<u8>) -> Text {
    let value = opacity
        .filter(|opacity| (1..255).contains(opacity))
        .map(|opacity| decimal(f64::from(opacity) / 255.0, 2));
    match (source, value) {
        (ValueSource::File, Some(value)) => message("source-file-value", vec![("value", value)]),
        (ValueSource::Host, Some(value)) => message("source-host-value", vec![("value", value)]),
        (ValueSource::File, None) => key("source-file"),
        (ValueSource::Host, None) => key("source-host"),
        (ValueSource::Default, _) => key("source-default"),
        (ValueSource::Changed, _) => key("source-changed"),
        (ValueSource::Method, _) => key("source-method"),
        (ValueSource::FileDiffers, _) => key("source-differ"),
    }
}

/// `value` with at most `places` decimals, trailing zeros dropped; a point in every language, and
/// the texts give the language's sign.
fn decimal(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    }
}

/// Ink Details: "Page 2 of 3", the
/// file information's states, then a block an ink in print order, a hairline between two; then a
/// block for each ink of the file information the list leaves out (the separation All). Built at
/// every call, as Document is; never capped.
fn ink_details(cx: &PanelView<'_>) -> Content {
    let Some(view) = view(cx).filter(|view| view.document().is_some()) else {
        return Content::Label(key("view-empty"));
    };
    let inks = view.inks();
    let page = view.page();
    let mut rows = vec![Content::Note(message(
        "status-page",
        vec![
            ("page", page.to_string()),
            ("pages", view.pages().to_string()),
        ],
    ))];
    // While the information is read, where it failed and where its inks are refused: Kind and
    // Color alone.
    let (info, data) = match info_states(info_state(cx, view), &mut rows) {
        Some(info) => match info.inks() {
            Ok(data) => (Some(info), data),
            Err(error) => {
                rows.push(label(message("ink-details-refused", refused_args(error))));
                (None, &[][..])
            }
        },
        None => (None, &[][..]),
    };
    let at = u32::try_from(page).unwrap_or(u32::MAX);
    let count = inks.list().len();
    for (place, ink) in (1..).zip(inks.list()) {
        if place > 1 {
            rows.push(Content::Rule);
        }
        let name = &ink.name;
        let mut lines = vec![line(
            key("picker-kind"),
            key(match inks.shown_kind(name) {
                ShownKind::Normal => "kind-normal",
                ShownKind::Opaque => "kind-opaque",
                ShownKind::SemiOpaque => "kind-semi-opaque",
                ShownKind::Technical => "kind-technical",
                ShownKind::Varnish => "kind-varnish",
            }),
        )];
        lines.extend(info.and_then(|info| step_line(info, name)));
        let color = if inks.color(name).is_some() {
            Some("source-changed")
        } else if ink.swatch.is_none() {
            None
        } else if !ink.spot || inks.shade_shown(name, inks.overlay()).is_some() {
            // A process ink's color and the shade near the substrate are View's own.
            Some("source-default")
        } else {
            Some("source-file")
        };
        let color = color.map(|color| line(key("ink-details-color"), key(color)));
        match info {
            Some(info) => {
                let data = data.iter().find(|data| data.name == *name);
                let process = data.map_or(!ink.spot, |data| data.kind == info::InkKind::Process);
                let facts = InkFacts {
                    info,
                    data,
                    name,
                    process,
                    head: Some((place, count)),
                    at,
                    method: method_words(inks, name),
                };
                facts.lines(color, &mut lines);
            }
            None => lines.extend(color),
        }
        rows.push(Content::Facts {
            lead: Lead::Swatch(
                inks.color(name)
                    .map(|color| color.rgb())
                    .or(inks.own_color(name).0),
            ),
            name: plain(name.clone()),
            warn: false,
            right: Some(message(
                "picker-place",
                vec![("place", place.to_string()), ("count", count.to_string())],
            )),
            lines,
        });
    }
    // The inks of the file information the list leaves out, in the file's order.
    if let Some(info) = info {
        let mut left: Vec<&info::InkData> = (data.iter())
            .filter(|data| inks.list().iter().all(|ink| ink.name != data.name))
            .collect();
        left.sort_by_key(|data| data.order);
        for (index, data) in left.into_iter().enumerate() {
            if count + index > 0 {
                rows.push(Content::Rule);
            }
            let mut lines = vec![line(key("picker-kind"), key("ink-details-all"))];
            lines.extend(step_line(info, &data.name));
            let facts = InkFacts {
                info,
                data: Some(data),
                name: &data.name,
                process: false,
                head: None,
                at,
                method: method_words(inks, &data.name),
            };
            facts.lines(None, &mut lines);
            rows.push(Content::Facts {
                lead: Lead::Bare,
                name: plain(data.name.clone()),
                warn: false,
                right: None,
                lines,
            });
        }
    }
    Content::List(rows)
}

/// The processing steps of `ink`, in the file's words, and whether it is painted outside them too;
/// none for an ink without one.
fn step_line(info: &FileInfo, ink: &str) -> Option<Fact> {
    let of = info.layers().ok()?.ink_steps(ink)?;
    let steps: Vec<String> = of.steps.iter().map(ToString::to_string).collect();
    let steps = steps.join("; ");
    let value = if of.outside {
        message("ink-details-step-partly", vec![("steps", steps)])
    } else {
        plain(steps)
    };
    Some(line(key("ink-details-step"), value))
}

/// A line of a block: `name` and its value.
fn line(name: Text, value: Text) -> Fact {
    Fact::Line {
        name,
        value,
        warn: false,
    }
}

/// A line whose value is in the warning color.
fn warned(name: Text, value: Text) -> Fact {
    Fact::Line {
        name,
        value,
        warn: true,
    }
}

/// A line without a name: its value in the value's column.
fn remark(value: Text, warn: bool) -> Fact {
    Fact::Line {
        name: plain(""),
        value,
        warn,
    }
}

/// What the file says of an ink of Ink Details.
struct InkFacts<'a> {
    info: &'a FileInfo,
    /// The ink's file information, where the file lists it.
    data: Option<&'a info::InkData>,
    name: &'a str,
    /// A process ink: its solidity is not applied.
    process: bool,
    /// What the line Printing method says; `None` for an ink without a method.
    method: Option<Text>,
    /// Its place and the count of View's list; `None` for an ink the list leaves out.
    head: Option<(usize, usize)>,
    /// The page whose screenings are told.
    at: u32,
}

impl InkFacts<'_> {
    /// The lines after Kind, each left out where it has no value: Printing method, `color`,
    /// Alternate, Definitions, the solidities, the ink list's attribute, their remarks, the
    /// places in the print order other than the head's (all where the file's arrays differ) and
    /// their remark, Dropped on, the screenings, Pages.
    fn lines(&self, color: Option<Fact>, lines: &mut Vec<Fact>) {
        let values = self.info.values();
        let file = values.inks.get(self.name);
        let method = self.method.clone();
        lines.extend(method.map(|method| line(key("ink-details-method"), method)));
        lines.extend(color);
        if let Some(data) = self.data {
            if let Some(first) = data.definitions.first() {
                let mut alternate = vec![plain(first.alternate.clone())];
                if let Some(equivalent) = first.equivalent {
                    let values = equivalent
                        .map(|v| format!("{}", (v * 100.0).round()))
                        .join("/");
                    alternate.push(plain("\n"));
                    alternate.push(message("info-ink-equivalent", vec![("values", values)]));
                }
                lines.push(line(key("ink-details-alternate"), Text::Join(alternate)));
            }
            let told = ifpdf_view_document::definitions_told(data);
            if told > 1 {
                lines.push(warned(
                    key("ink-details-definitions"),
                    message(
                        "ink-details-definitions-value",
                        vec![("n", told.to_string())],
                    ),
                ));
            }
        }
        let place = |origin: Origin| {
            key(match origin {
                Origin::Intent => "info-where-intent",
                Origin::Space | Origin::InkList => "info-where-space",
            })
        };
        let readings = file.map_or(&[][..], |file| file.readings.as_slice());
        let mut solidity = false;
        for reading in readings {
            if let Reading::Solidity {
                value,
                from,
                origin,
            } = reading
                && *from != info::HintFrom::Unspecified
            {
                solidity = true;
                lines.push(line(
                    key("ink-details-solidity"),
                    Text::Join(vec![
                        message("number-plain", vec![("value", decimal(*value, 3))]),
                        plain(" · "),
                        place(*origin),
                    ]),
                ));
            }
        }
        for reading in readings {
            if let Reading::InkList { attribute } = reading {
                lines.push(line(key("ink-details-ink-list"), plain(attribute.clone())));
            }
        }
        if file.is_some_and(|file| file.kind == Applied::Differ) {
            lines.push(remark(key("info-values-differ"), true));
        }
        if solidity && self.process {
            lines.push(remark(key("info-process-ignored"), false));
        }
        let differ =
            values.order.order == Applied::Differ && values.order.named.contains(self.name);
        for reading in readings {
            if let Reading::Place {
                place: at,
                count,
                origin,
            } = reading
            {
                let file = [*at, *count].map(|n| usize::try_from(n).ok());
                if differ
                    || self.head.map(|(place, count)| [Some(place), Some(count)]) != Some(file)
                {
                    lines.push(line(
                        key("ink-details-order"),
                        Text::Join(vec![
                            message(
                                "picker-place",
                                vec![("place", at.to_string()), ("count", count.to_string())],
                            ),
                            plain(" · "),
                            place(*origin),
                        ]),
                    ));
                }
            }
        }
        if differ {
            lines.push(remark(key("info-values-differ"), true));
        }
        let Some(data) = self.data else {
            screen_lines(self.info.screens().labels(self.at, self.name), lines);
            return;
        };
        if let Some(dropped) = data.dropped.as_ref().filter(|d| !d.is_empty()) {
            lines.push(line(
                key("ink-details-dropped"),
                units::page_numbers(dropped),
            ));
        }
        screen_lines(self.info.screens().labels(self.at, self.name), lines);
        // By the facts of the ink's row; `All`, which has none, by the paintings.
        let mut inks = self.info.document_inks.iter();
        let painted = match inks.find(|ink| ink.name == self.name) {
            Some(ink) => Some(&ink.visible),
            None => data.painted.as_ref(),
        };
        let painted = match painted {
            Some(painted) if !painted.is_empty() => units::page_numbers(painted),
            _ => key("info-not-painted"),
        };
        lines.push(line(key("ink-details-pages"), painted));
    }
}

/// The file information's states: "Reading the file information…" while it is
/// read, the job's error where it failed, "Pages not read: …" where the engine skipped pages;
/// the information where it is there.
fn info_states<'a>(state: Option<&'a InfoState>, rows: &mut Vec<Content>) -> Option<&'a FileInfo> {
    let info = match state {
        None | Some(InfoState::Reading) => {
            rows.push(label(key("info-reading")));
            return None;
        }
        Some(InfoState::Failed(error)) => {
            rows.push(label(error_text(error)));
            return None;
        }
        Some(InfoState::Ready(info)) => info.as_ref(),
    };
    rows.extend(unread_words(info.unread()).map(label));
    Some(info)
}

/// "Pages not read: 2, 4–5. …" of the pages the engine skipped; none where it read all.
pub(crate) fn unread_words(unread: &[[u32; 2]]) -> Option<Text> {
    let range = |[first, last]: &[u32; 2]| match first == last {
        true => first.to_string(),
        false => format!("{first}–{last}"),
    };
    let list = Vec::from_iter(unread.iter().map(range)).join(", ");
    (!unread.is_empty()).then(|| message("info-unread", vec![("list", list)]))
}

/// The lines of an ink's screenings on the page, none where the file sets none:
/// one screening set for all its objects in the lines Angle, Ruling and Dot shape, or Screening
/// where it has no angle and ruling; else a table, a row a screening, a row "other objects: not
/// set" last where some are under the default.
fn screen_lines(labels: &[ScreenLabel], lines: &mut Vec<Fact>) {
    let set: Vec<&ScreenLabel> = labels
        .iter()
        .filter(|label| **label != ScreenLabel::Default)
        .collect();
    let rest = set.len() < labels.len();
    match set.as_slice() {
        [] => {}
        [ScreenLabel::Lines { ruling, angle, dot }] if !rest => {
            lines.push(line(key("ink-details-angle"), degrees(*angle)));
            lines.push(line(key("ink-details-ruling"), lpi(*ruling)));
            lines.extend((dot.as_ref()).map(|dot| line(key("ink-details-dot"), dot_words(dot))));
        }
        [other] if !rest => lines.push(line(key("ink-details-screening"), screen_word(other))),
        set => {
            let rows = set.iter().map(|label| match label {
                ScreenLabel::Lines { ruling, angle, dot } => vec![
                    degrees(*angle),
                    lpi(*ruling),
                    dot.as_ref().map_or_else(|| plain(""), dot_words),
                ],
                other => vec![screen_word(other)],
            });
            let rest = rest.then(|| vec![key("ink-details-rest")]);
            lines.push(Fact::Table {
                heads: ["ink-details-angle", "ink-details-ruling", "ink-details-dot"]
                    .map(key)
                    .to_vec(),
                rows: rows.chain(rest).collect(),
            });
        }
    }
}

/// An angle to two decimals: "22.5°".
fn degrees(angle: f64) -> Text {
    message(
        "ink-details-angle-value",
        vec![("angle", decimal(angle, 2))],
    )
}

/// A ruling to one decimal, in lines per inch, by the text `ink-details-ruling-value`:
/// "133.3 lpi", "133,3 lpi" in Russian.
fn lpi(ruling: f64) -> Text {
    message(
        "ink-details-ruling-value",
        vec![("ruling", decimal(ruling, 1))],
    )
}

/// A dot as the file names it, or "own dot function".
fn dot_words(dot: &Dot) -> Text {
    match dot {
        Dot::Name(name) => plain(name.as_ref()),
        Dot::Function => key("screen-function"),
    }
}

/// The word of a screening without angle and ruling: threshold, another type, not read.
fn screen_word(label: &ScreenLabel) -> Text {
    match label {
        ScreenLabel::Threshold => key("screen-threshold"),
        ScreenLabel::Type(kind) => message("screen-type", vec![("type", kind.to_string())]),
        ScreenLabel::Unread => key("screen-unread"),
        // Not asked: a screening of lines has its own cells, the default none.
        ScreenLabel::Default => key("screen-default"),
        ScreenLabel::Lines { .. } => key("screen-unread"),
    }
}

/// The substrate's row: "Substrate: <kind>", its swatch the substrate's color, for
/// clear film a 2 × 2 checker of its light and dark cells times the tint, opening its picker.
fn substrate_row(view: &View) -> Content {
    let substrate = view.substrate();
    let (kind, colors) = match substrate.kind {
        SubstrateKind::Paper => ("paper", vec![substrate.color.rgb()]),
        SubstrateKind::Metallized => ("metallized", vec![substrate.color.rgb()]),
        SubstrateKind::Clear => {
            let drawn = substrate.drawn();
            let (light, dark) = (drawn.at(0, 0), drawn.at(CHECKER_CELL, 0));
            ("clear", vec![light, dark, dark, light])
        }
    };
    Content::SubstrateRow {
        colors,
        // The kind by its own text, chosen in the message by `kind` (`substrate-<kind>`).
        label: message("inks-substrate", vec![("kind", kind.to_string())]),
        tooltip: key("inks-substrate-tip"),
        run: Invocation {
            id: SUBSTRATE_PICKER.to_string(),
            settings: json!({}),
        },
    }
}

/// A dropped ink row's command: `ink.order.move` to its place after its removal.
fn move_ink(ink: &str, to: usize) -> Invocation {
    Invocation {
        id: crate::INK_ORDER_MOVE.as_str().to_string(),
        settings: json!({ "ink": ink, "to": to }),
    }
}

/// Our printer: the layer prints.
const PRINTER_ICON: Icon = Icon("M7 9V3H17V9M5 9H19V17H5ZM8 14H16V21H8Z");
/// Our lock: no switch changes the layer.
const LOCK_ICON: Icon = Icon("M6 11H18V21H6ZM8 11V7C8 3 16 3 16 7V11");
/// Our ring: one of a set.
const RING_ICON: Icon = Icon(
    "M12 5C16 5 19 8 19 12C19 16 16 19 12 19C8 19 5 16 5 12C5 8 8 5 12 5ZM12 9C13.7 9 15 10.3 15 \
     12C15 13.7 13.7 15 12 15C10.3 15 9 13.7 9 12C9 10.3 10.3 9 12 9Z",
);
/// A triangle with an exclamation mark: a barcode's fault, a page drawn with omissions.
pub const WRONG_ICON: Icon = Icon("M12 4L21 20H3ZM12 10V14.5M12 17V17.5");
/// Our "differs" mark: a layer prints otherwise than the file's default view.
const DIFFERS_ICON: Icon = Icon("M12 3L22 20H2ZM12 9V14M12 16V18");

fn run(id: crate::CommandId, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

fn empty() -> Content {
    Content::Mark {
        icon: Icon::NONE,
        label: plain(""),
        level: Level::Note,
    }
}

/// The layers section: the configurations, in a file with
/// more than its default, "As printed" with the "differs" mark, a hairline, one row per visible
/// node of the tree (eye, printer, fold, name, lock or ring), "Show all layers"; built from the
/// file's layers and the view's state only.
fn layers(cx: &PanelView<'_>) -> Content {
    let Some(view) = view(cx).filter(|view| view.document().is_some()) else {
        return Content::Label(key("view-empty"));
    };
    let picked = view.layers().configuration();
    let (info, layers) = match info_state(cx, view) {
        None | Some(InfoState::Reading) => return Content::Label(key("info-reading")),
        Some(InfoState::Failed(error)) => return Content::Note(error_text(error)),
        Some(InfoState::Ready(info)) => match info.configuration(picked) {
            // The report refused: drawn as printed, as with the gathering failed.
            Err(refused) if info.report.is_err() => {
                return Content::Note(message("layers-info-refused", refused_args(refused)));
            }
            Err(refused) => {
                return Content::Note(message("layers-refused", refused_args(refused)));
            }
            Ok(layers) if layers.items.is_empty() => return Content::Label(key("layers-none")),
            Ok(layers) => (info, layers),
        },
    };
    let state = view.layers();
    let differs = layers.differs();
    let mut rows = Vec::new();
    rows.extend(configuration_line(info, picked));
    rows.extend([printed_row(layers, state, &differs), Content::Rule]);
    let of = (cx.session(), cx.window());
    rows.push(own_rows(of, (LAYERS, TREE), false, |walked| {
        let mut tree = Tree {
            layers,
            state,
            page: view.page(),
            path: Vec::new(),
            above: Vec::new(),
            walked,
        };
        tree.rows(&layers.tree, None);
    }));
    rows.push(Content::Toggle {
        label: key("layers-all"),
        on: state.all(),
        run: run(LAYER_ALL, json!({ "on": !state.all() })),
        enabled: true,
        hint: None,
    });
    Content::List(rows)
}

/// The line "Configuration", `picked` the one
/// shown: the default first, its own name beside it, then the others, and last that there are more;
/// none in a file without another one.
fn configuration_line(info: &FileInfo, picked: usize) -> Option<Content> {
    let others = info.configurations();
    let cut = info.configurations_cut();
    if others.is_empty() && !cut {
        return None;
    }
    let option = |place: usize, name: Text, note: Text, enabled: bool| PickOption {
        name,
        note,
        enabled,
        run: run(LAYER_CONFIGURATION, json!({ "configuration": place })),
    };
    let own = info.layers().ok().and_then(named).unwrap_or_default();
    let default = key("layers-configuration-default");
    let mut options = vec![option(1, default, plain(own), true)];
    options.extend(others.iter().zip(2..).map(|(layers, place)| {
        let unnamed = || {
            message(
                "layers-configuration-unnamed",
                vec![("n", place.to_string())],
            )
        };
        let name = named(layers).map_or_else(unnamed, plain);
        option(place, name, plain(""), true)
    }));
    let left = info.configurations_left();
    let more = match cut {
        true => Some(key("layers-configuration-cut")),
        false => (left > 0).then(|| message("info-more", vec![("n", left.to_string())])),
    };
    if let Some(more) = more {
        options.push(option(options.len() + 1, more, plain(""), false));
    }
    Some(Content::Pick {
        label: key("layers-configuration"),
        options,
        chosen: picked,
    })
}

/// "As printed": selected while the view shows the print state; the "differs" mark while any
/// layer prints otherwise than the configuration shown has it.
fn printed_row(layers: &Layers, state: &ViewLayers, differs: &[usize]) -> Content {
    let names: Vec<String> = differs.iter().map(|item| name(layers, *item)).collect();
    let text = message(
        match state.configuration() {
            0 => "layers-differs",
            _ => "layers-differs-configuration",
        },
        vec![
            ("n", differs.len().to_string()),
            ("names", names.join(", ")),
        ],
    );
    let mark = if differs.is_empty() {
        empty()
    } else {
        Content::Mark {
            icon: DIFFERS_ICON,
            label: text.clone(),
            level: Level::Note,
        }
    };
    Content::Row {
        items: vec![
            empty(),
            Content::Mark {
                icon: PRINTER_ICON,
                label: key("layers-prints"),
                level: Level::Note,
            },
            Content::Label(key("layers-printed")),
            mark,
        ],
        selected: state.printed(),
        dimmed: false,
        tooltip: (!differs.is_empty()).then_some(text),
        run: Some(run(LAYER_PRINTED, json!({}))),
        context: None,
        tree: None,
        hover: None,
        stop: None,
    }
}

/// The name of the one long list of Layers and of that of Objects, whatever page or document.
pub(crate) const TREE: &str = "tree";

/// The layer tree as it is walked once for each refresh.
struct Tree<'a> {
    layers: &'a Layers,
    state: &'a ViewLayers,
    /// The page shown, from 1.
    page: usize,
    /// The place of the nodes walked, and the layers above them, the nearest last.
    path: Vec<usize>,
    above: Vec<usize>,
    walked: &'a mut Walked,
}

impl Tree<'_> {
    /// Walks the rows of `nodes`, the children of the row `parent`, their folded nodes' descendants left
    /// out, and makes those asked. Whether a layer of them, folded or not, is painted on the page.
    fn rows(&mut self, nodes: &[Node], parent: Option<u32>) -> bool {
        let mut any = false;
        for (index, node) in nodes.iter().enumerate() {
            self.path.push(index);
            let folded = (!node.children().is_empty()).then(|| self.state.folded(&self.path));
            // A node's row stands before its sublayers' and is made after them.
            let slot = self.walked.next();
            if let Node::Layer { item, .. } = node {
                self.above.push(*item);
            }
            let below = if folded == Some(true) {
                self.on_page(node.children())
            } else {
                self.rows(node.children(), Some(slot.index))
            };
            if let Node::Layer { .. } = node {
                self.above.pop();
            }
            let here = below || matches!(node, Node::Layer { item, .. } if self.painted(*item));
            any |= here;
            if slot.asked() {
                let row = self.row(node, folded, parent, here);
                self.walked.put(slot, row);
            }
            self.path.pop();
        }
        any
    }

    /// The row of `node`, the one walked, under the row `parent`; `here`: a layer of it is painted on
    /// the page.
    fn row(&self, node: &Node, folded: Option<bool>, parent: Option<u32>, here: bool) -> Content {
        let depth = u32::try_from(self.path.len().saturating_sub(1)).unwrap_or(u32::MAX);
        let fold = Content::Fold {
            depth,
            folded,
            run: folded.map(|folded| {
                run(
                    LAYER_FOLD,
                    json!({ "node": path_text(&self.path), "folded": !folded }),
                )
            }),
            label: folded.map_or_else(|| plain(""), |folded| fold_name(self.layers, node, folded)),
        };
        let tree = Some(TreeItem {
            level: depth + 1,
            expanded: folded.map(|folded| !folded),
            parent,
        });
        match node {
            Node::Layer { item, .. } => {
                let absent = self.absent(*item, here);
                layer_row(self.layers, self.state, *item, fold, tree, absent)
            }
            Node::Label { text, .. } => label_row(plain(text.clone()), fold, tree),
            Node::Outside { children } => {
                let n = children.len().to_string();
                label_row(message("layers-outside", vec![("n", n)]), fold, tree)
            }
        }
    }

    fn painted(&self, item: usize) -> bool {
        self.layers.painted(item, self.page)
    }

    /// Whether a layer of `nodes` or under them is painted on the page.
    fn on_page(&self, nodes: &[Node]) -> bool {
        nodes.iter().any(|node| {
            matches!(node, Node::Layer { item, .. } if self.painted(*item))
                || self.on_page(node.children())
        })
    }

    /// Why nothing of `item` is on the page as shown:
    /// neither it nor a layer under it is painted there (`here`), or all it paints there
    /// stands under a layer above it, the nearest named, that is not shown. None where the page's
    /// paintings are not known whole.
    fn absent(&self, item: usize, here: bool) -> Option<Text> {
        if !self.layers.known(self.page) {
            return None;
        }
        if !here {
            let page = vec![("page", self.page.to_string())];
            return Some(message("inks-not-on-page", page));
        }
        let hides = |above: &usize| {
            let counts = self.layers.items.get(*above).is_some_and(|l| l.counts);
            counts
                && *above != item
                && !self.state.shown(self.layers, *above)
                && self.layers.only_under(item, *above, self.page)
        };
        let above = self.above.iter().rev().copied().find(hides)?;
        let layer = vec![("layer", name(self.layers, above))];
        Some(message("layers-hidden-with", layer))
    }
}

/// The fold triangle's accessible name: "Fold <name>", or "Unfold <name>" while folded; the
/// group of the layers outside the file's list by its own text.
fn fold_name(layers: &Layers, node: &Node, folded: bool) -> Text {
    let id = if folded {
        "layers-unfold"
    } else {
        "layers-fold"
    };
    match node {
        Node::Layer { item, .. } => message(id, vec![("layer", name(layers, *item))]),
        Node::Label { text, .. } => message(id, vec![("layer", text.clone())]),
        Node::Outside { .. } => key(if folded {
            "layers-unfold-outside"
        } else {
            "layers-fold-outside"
        }),
    }
}

/// A label's row: no eye and no printer, dimmed as the secondary text.
fn label_row(text: Text, fold: Content, tree: Option<TreeItem>) -> Content {
    Content::Row {
        items: vec![empty(), empty(), fold, Content::Label(text), empty()],
        selected: false,
        dimmed: true,
        tooltip: None,
        run: None,
        context: None,
        tree,
        hover: None,
        stop: None,
    }
}

/// A layer's row: the eye (none for an inert layer, dimmed for a locked one), the printer
/// while it prints, the fold, the name, the lock or the ring; a right click shows it alone; dimmed,
/// `absent` saying why, while nothing of it is on the page shown.
fn layer_row(
    layers: &Layers,
    state: &ViewLayers,
    item: usize,
    fold: Content,
    tree: Option<TreeItem>,
    absent: Option<Text>,
) -> Content {
    let Some(layer) = layers.items.get(item) else {
        return empty();
    };
    let title = name(layers, item);
    let id = layers.id_text(item);
    let on = state.shown(layers, item);
    let eye = if layer.counts {
        Content::Eye {
            label: message(
                if on { "layers-hide" } else { "layers-show" },
                vec![("layer", title.clone())],
            ),
            on,
            run: run(LAYER_VISIBLE, json!({ "layer": id, "on": !on })),
            enabled: !layer.locked,
        }
    } else {
        empty()
    };
    let prints = layer.print || !layer.counts;
    let printer = Content::Mark {
        icon: if prints { PRINTER_ICON } else { Icon::NONE },
        label: key(if prints {
            "layers-prints"
        } else {
            "layers-not-printed"
        }),
        level: Level::Note,
    };
    let others: Vec<String> = layers
        .sets_of(item)
        .flat_map(|set| set.iter().copied())
        .filter(|member| *member != item)
        .map(|member| name(layers, member))
        .collect();
    let set =
        (!others.is_empty()).then(|| message("layers-set", vec![("others", others.join(", "))]));
    let mark = match (&set, layer.locked) {
        (_, true) => Content::Mark {
            icon: LOCK_ICON,
            label: key("layers-locked"),
            level: Level::Note,
        },
        (Some(set), false) => Content::Mark {
            icon: RING_ICON,
            label: set.clone(),
            level: Level::Note,
        },
        (None, false) => empty(),
    };
    let line = || plain("\n");
    let mut tip = vec![plain(title.clone()), line()];
    tip.push(key(match (layer.counts, layer.print) {
        (false, _) => "layers-inert",
        (true, true) => "layers-prints",
        (true, false) => "layers-not-printed",
    }));
    if layer.counts && layer.print != layer.default {
        tip.extend([
            plain(", "),
            key(match (state.configuration(), layer.default) {
                (0, true) => "layers-default-on",
                (0, false) => "layers-default-off",
                (_, true) => "layers-default-on-configuration",
                (_, false) => "layers-default-off-configuration",
            }),
        ]);
    }
    if let Some(step) = &layer.step {
        let step = message("layers-step", vec![("step", step.to_string())]);
        tip.extend([line(), step]);
    }
    if layer.locked {
        tip.extend([line(), key("layers-locked")]);
    }
    if let Some(set) = set {
        tip.extend([line(), set]);
    }
    let dimmed = absent.is_some();
    if let Some(absent) = absent {
        tip.extend([line(), absent]);
    }
    Content::Row {
        items: vec![eye, printer, fold, Content::Label(plain(title)), mark],
        selected: !state.all() && state.alone() == Some(item),
        dimmed,
        tooltip: Some(Text::Join(tip)),
        run: None,
        context: layer
            .counts
            .then(|| run(LAYER_ALONE, json!({ "layer": id }))),
        tree,
        hover: None,
        stop: None,
    }
}

/// Objects: the page it shows ("Page n of m", none with no document), then by the
/// reading of its forms: "Reading the forms…", the stop, the failure's reason, one line for no
/// forms, else the tree, the notes and the selected node's properties
/// with "Show on Page".
fn objects(cx: &PanelView<'_>) -> Content {
    use crate::session::objects::ObjectsShown;
    let Some(view) = view(cx).filter(|view| view.document().is_some()) else {
        return Content::Label(key("view-empty"));
    };
    let mut rows = vec![Content::Label(message(
        "status-page",
        vec![
            ("page", view.page().to_string()),
            ("pages", view.pages().to_string()),
        ],
    ))];
    let (session, window) = (cx.session(), cx.window());
    let layout = match session.objects_shown(window) {
        None => {
            rows.push(Content::Note(key("objects-none")));
            return Content::List(rows);
        }
        Some(ObjectsShown::Reading) => {
            rows.push(Content::Label(key("objects-reading")));
            return Content::List(rows);
        }
        Some(ObjectsShown::Stopped) => {
            rows.push(Content::Note(error_text(&Error::new("job.stopped"))));
            return Content::List(rows);
        }
        Some(ObjectsShown::Failed(error)) => {
            rows.push(Content::Note(error_text(&error)));
            return Content::List(rows);
        }
        Some(ObjectsShown::Read { layout }) => layout,
    };
    if layout.roots.is_empty() {
        rows.push(Content::Note(key("objects-none")));
    }
    let state = session.objects_state_ref(window);
    let unit = view.units();
    let report = match info_state(cx, view) {
        Some(InfoState::Ready(info)) => info.report.as_ref().ok(),
        _ => None,
    };
    let listed = report.map_or(&[][..], |report| report.data.layers.as_slice());
    let layers = session.shown_layers(window);
    let hides = |node: &ifpdf_view_qc::layout::Node| {
        (layers.as_ref()).is_some_and(|shown| hidden(&node.oc, listed, shown))
    };
    if !layout.roots.is_empty() {
        let list = own_rows((session, window), (OBJECTS, TREE), true, |walked| {
            object_rows(&layout.roots, None, 0, state, unit, &hides, walked);
        });
        rows.push(list);
    }
    object_notes(&layout.notes, &mut rows);
    let selected = state.and_then(|state| state.selected);
    let node = selected.and_then(|key| crate::session::objects::find(&layout.roots, key));
    if let Some(node) = node {
        rows.push(Content::Rule);
        rows.extend(object_properties(view, node, unit));
        rows.push(Content::Button {
            label: key("objects-show"),
            run: Invocation::bare(crate::session::objects::OBJECTS_SHOW),
            enabled: true,
            tip: None,
        });
    }
    Content::List(rows)
}

/// An Objects command's invocation with its settings.
fn objects_run(id: &str, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// Walks the rows of `nodes`, the children of the row `parent` (none: the top list), `depth` in, and
/// makes those asked; a folded node's children left out; one whose form the layers shown
/// hide, by `hides`, dimmed, its tooltip saying so.
fn object_rows(
    nodes: &[ifpdf_view_qc::layout::Node],
    parent: Option<u32>,
    depth: u32,
    state: Option<&crate::session::objects::TreeState>,
    unit: units::Units,
    hides: &dyn Fn(&ifpdf_view_qc::layout::Node) -> bool,
    walked: &mut Walked,
) {
    for (index, node) in nodes.iter().enumerate() {
        let folded = (!node.children.is_empty())
            .then(|| state.map_or_else(|| default_folded(node), |state| state.folded(node)));
        let slot = walked.next();
        if slot.asked() {
            let tree = TreeItem {
                level: depth + 1,
                expanded: folded.map(|folded| !folded),
                parent,
            };
            let summary = object_summary(node, (index, nodes.len()), unit);
            let selected =
                state.is_some_and(|state| state.selected == Some((node.form, node.placement)));
            walked.put(slot, object_row(node, tree, summary, selected, hides(node)));
        }
        if folded == Some(false) {
            let under = Some(slot.index);
            object_rows(&node.children, under, depth + 1, state, unit, hides, walked);
        }
    }
}

/// The row of `node` in the tree of Objects.
fn object_row(
    node: &ifpdf_view_qc::layout::Node,
    tree: TreeItem,
    summary: Text,
    selected: bool,
    dimmed: bool,
) -> Content {
    use crate::session::objects::{OBJECTS_FOLD, OBJECTS_HIGHLIGHT, OBJECTS_SELECT};
    let of = json!({ "form": node.form, "placement": node.placement });
    let title = object_name(node);
    let folded = tree.expanded.map(|expanded| !expanded);
    let fold = Content::Fold {
        depth: tree.level.saturating_sub(1),
        folded,
        run: folded.map(|folded| {
            let settings =
                json!({ "form": node.form, "placement": node.placement, "folded": !folded });
            objects_run(OBJECTS_FOLD, settings)
        }),
        label: folded.map_or_else(
            || plain(""),
            |folded| {
                let text = if folded {
                    "objects-unfold"
                } else {
                    "objects-fold"
                };
                Text::Join(vec![key(text), plain(" "), title.clone()])
            },
        ),
    };
    // The name whole where the drawer cuts it.
    let mut tooltip = vec![title.clone()];
    if dimmed {
        tooltip.extend([plain("\n"), key("objects-hidden")]);
    }
    Content::Row {
        items: vec![
            fold,
            Content::Label(title),
            Content::Cells {
                texts: vec![summary],
                original: false,
            },
        ],
        selected,
        dimmed,
        tooltip: Some(Text::Join(tooltip)),
        run: Some(objects_run(OBJECTS_SELECT, of.clone())),
        context: None,
        tree: Some(tree),
        hover: Some(Hover {
            enter: objects_run(OBJECTS_HIGHLIGHT, of),
            leave: Invocation::bare(OBJECTS_HIGHLIGHT),
        }),
        stop: None,
    }
}

/// A node's fold with no tree state yet: a group that is not a grid open, any other folded.
fn default_folded(node: &ifpdf_view_qc::layout::Node) -> bool {
    crate::session::objects::TreeState::default().folded(node)
}

/// A row's name: the name the data gives, else the kind; a copy "Item" with data,
/// "Form" without.
fn object_name(node: &ifpdf_view_qc::layout::Node) -> Text {
    use ifpdf_view_qc::layout::Kind;
    if let Some(name) = &node.name {
        return plain(name.clone());
    }
    key(match node.kind {
        Kind::Group => "objects-group",
        Kind::Item => "objects-item",
        Kind::Copy if node.properties.is_some() => "objects-item",
        Kind::Copy | Kind::Form => "objects-form",
    })
}

/// A row's right: a grid's "4 × 7, 28 copies" or "28 copies", a copy's "3 of 28" by its `place`
/// among its siblings, the grid's copies in reading order, any other node's size on the page.
fn object_summary(
    node: &ifpdf_view_qc::layout::Node,
    place: (usize, usize),
    unit: units::Units,
) -> Text {
    if let Some(grid) = &node.grid {
        let copies = grid.copies.to_string();
        return match (grid.across, grid.down) {
            (Some(across), Some(down)) => message(
                "objects-grid",
                vec![
                    ("across", across.to_string()),
                    ("down", down.to_string()),
                    ("number", copies),
                ],
            ),
            _ => message("objects-copies", vec![("number", copies)]),
        };
    }
    if node.kind == ifpdf_view_qc::layout::Kind::Copy {
        let (index, of) = place;
        return message(
            "objects-copy",
            vec![("n", (index + 1).to_string()), ("of", of.to_string())],
        );
    }
    let [w, h] = node.size();
    units::size(w, h, unit)
}

/// The parts of the page not read, a note each, the first `TREE_CAP`.
fn object_notes(notes: &[ifpdf_view_qc::layout::LayoutNote], rows: &mut Vec<Content>) {
    use ifpdf_view_qc::layout::{Bound, LayoutNote, MAX_DEPTH, MAX_NODES, MAX_TEXT};
    let form = |[n, g]: [u32; 2]| format!("{n} {g}");
    for note in notes.iter().take(TREE_CAP) {
        let text = match *note {
            LayoutNote::FormUnread(f) => message("objects-note-unread", vec![("form", form(f))]),
            LayoutNote::PropertyUnread { form: f, property } => Text::Join(vec![
                message("objects-note-property", vec![("form", form(f))]),
                plain(" "),
                key(property_key(property)),
            ]),
            LayoutNote::Bound(Bound::Nodes) => {
                message("objects-note-nodes", vec![("n", MAX_NODES.to_string())])
            }
            LayoutNote::Bound(Bound::Depth) => {
                message("objects-note-depth", vec![("n", MAX_DEPTH.to_string())])
            }
            LayoutNote::Bound(Bound::Text { form: f, property }) => Text::Join(vec![
                message(
                    "objects-note-text",
                    vec![("form", form(f)), ("n", MAX_TEXT.to_string())],
                ),
                plain(" "),
                key(property_key(property)),
            ]),
            LayoutNote::Bound(Bound::Tree(f)) => {
                message("objects-note-tree", vec![("form", form(f))])
            }
            LayoutNote::Orphan { form: f, placement } => message(
                "objects-note-orphan",
                vec![("form", form(f)), ("n", placement.to_string())],
            ),
        };
        rows.push(Content::Note(text));
    }
    if notes.len() > TREE_CAP {
        let n = (notes.len() - TREE_CAP).to_string();
        rows.push(Content::Note(message("info-more", vec![("n", n)])));
    }
}

/// A property's name in the window.
fn property_key(property: ifpdf_view_qc::layout::Property) -> &'static str {
    use ifpdf_view_qc::layout::Property;
    match property {
        Property::Data => "objects-data",
        Property::Name => "objects-name",
        Property::Alias => "objects-alias",
        Property::ContentName => "objects-content-name",
        Property::ObjectName => "objects-object-name",
        Property::TrimSize => "objects-trim-size",
        Property::Margins => "objects-margins",
        Property::Bleed => "objects-bleed",
        Property::DieShape => "objects-die-shape",
        Property::Page => "objects-page",
        Property::TimeStamp => "objects-time-stamp",
        Property::SourceFile => "objects-source-file",
        Property::GridCount => "objects-grid-count",
    }
}

/// The selected node's properties, each only when present: Name, Alias, Content
/// name; Position and Size with the Tape Measure's origin and axes (the shown box's top left, y
/// down), Rotation; then the layout data, a value not checked marked so with its tooltip.
fn object_properties(
    view: &View,
    node: &ifpdf_view_qc::layout::Node,
    unit: units::Units,
) -> Vec<Content> {
    use ifpdf_view_qc::layout::{Bleed, keys};
    let mut rows = Vec::new();
    let data = node.properties.as_ref();
    let texts = [
        ("objects-name", data.and_then(|p| p.name.as_ref())),
        ("objects-alias", data.and_then(|p| p.alias.as_ref())),
        (
            "objects-content-name",
            data.and_then(|p| p.content_name.as_ref()),
        ),
    ];
    for (label, text) in texts {
        if let Some(text) = text {
            rows.push(whole_value(label, plain(text.clone())));
        }
    }
    if let Some((device, _)) = crate::tape::frame(view) {
        let shown = node
            .corners
            .map(|corner| crate::view::apply(device, corner));
        let left = shown.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
        let top = shown.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        // From the crop box's corner, whichever area of the page is shown.
        let [left, top] = view.told([left, top]);
        let at = vec![
            ("x", units::coordinate(left, unit)),
            ("y", units::coordinate(top, unit)),
        ];
        rows.push(value_of(
            "objects-position",
            units::in_unit("objects-at", unit, at),
        ));
    }
    let [w, h] = node.size();
    rows.push(value_of("objects-size", units::size(w, h, unit)));
    let (degrees, mirrored) = node.rotation();
    let angle = vec![("a", format!("{degrees:.2}"))];
    let id = if mirrored {
        "objects-rotation-mirrored"
    } else {
        "objects-rotation"
    };
    rows.push(value_of("objects-rotation-label", message(id, angle)));
    let Some(data) = data else {
        return rows;
    };
    if let Some([w, h]) = data.trim_size {
        rows.push(value_of("objects-trim-size", units::size(w, h, unit)));
    }
    match data.bleed {
        Some(Bleed::Mm(mm)) => {
            let points = mm * ifpdf_view_shapes::POINTS_PER_MM;
            let v = vec![("v", units::length(points, unit))];
            rows.push(value_of(
                "objects-bleed",
                units::in_unit("objects-length", unit, v),
            ));
        }
        Some(Bleed::Raw(n)) => rows.push(not_checked("objects-bleed", n.to_string())),
        None => {}
    }
    match data.die_shape.as_deref() {
        Some(keys::DIE_TRIM) => {
            rows.push(value_of("objects-die-shape", key("objects-trim-size")));
        }
        Some(shape) => rows.push(not_checked("objects-die-shape", shape.to_string())),
        None => {}
    }
    if let Some(margins) = &data.margins {
        let written = margins
            .iter()
            .map(|number| written(&number.text))
            .collect::<Vec<_>>()
            .join(", ");
        rows.push(not_checked("objects-margins", written));
    }
    if let Some(page) = data.page {
        rows.push(not_checked("objects-page", page.to_string()));
    }
    if let Some(stamp) = data.time_stamp {
        rows.push(not_checked("objects-time-stamp", stamp.to_string()));
    }
    if let Some(file) = &data.source_file {
        rows.push(whole_value("objects-source-file", plain(file.clone())));
    }
    rows
}

/// A typed number's digits as written, its type letter and `#` left out.
fn written(text: &str) -> &str {
    text.split_once('#').map_or(text, |(_, number)| number)
}

/// A label and its value.
fn value_of(label: &str, value: Text) -> Content {
    Content::Value {
        label: key(label),
        value,
    }
}

/// A value whose meaning is not checked: "<value> · not checked", its tooltip
/// saying so.
fn not_checked(label: &str, value: String) -> Content {
    tipped_value(
        key(label),
        message("objects-not-checked", vec![("value", value)]),
        key("objects-not-checked-tip"),
    )
}

/// Messages: the window's last message; with a document, then the remarks about its file, a made
/// PDF's maker's or View's own warnings of the colors it
/// converts, that its information was not read, or not whole, then
/// those of the embedded profiles of CMYK objects with their button,
/// what the engine left out of the part of the page the
/// window shows and what it repaired there; with
/// neither, "No messages".
pub(crate) fn messages(cx: &PanelView<'_>) -> Content {
    let mut rows = Vec::new();
    if let Some(error) = view(cx).and_then(View::message) {
        rows.push(Content::Whole(error_text(error)));
    }
    let turn = cx.session().remark_turn(cx.window());
    let near = cx.session().zoomed_in(cx.window());
    let (remarks, profiles) = cx.session().listed_remarks(cx.window());
    rows.extend(crate::remarks::messages(&remarks, turn, near));
    if profiles {
        rows.push(crate::remarks::numbers_button());
    }
    match cx.session().omitted(cx.window()) {
        Some(omitted) => {
            let repaired = cx.session().repaired(cx.window());
            rows.extend(crate::session::omitted::messages(
                &omitted,
                repaired.as_deref(),
                &cx.session().notes_lead(cx.window(), &omitted),
            ));
        }
        None if rows.is_empty() => rows.push(Content::Label(key("panel-messages-none"))),
        None => {}
    }
    Content::List(rows)
}

/// The state of the file information of the view's document.
fn info_state<'a>(cx: &'a PanelView<'_>, view: &View) -> Option<&'a InfoState> {
    view.document().and_then(|id| cx.session().file_info(id))
}

fn plain(text: impl Into<String>) -> Text {
    Text::Plain(text.into())
}

fn value(label: &str, value: Text) -> Content {
    Content::Value {
        label: key(label),
        value,
    }
}

fn label(text: Text) -> Content {
    Content::Label(text)
}

/// An error's own text.
pub(crate) fn error_text(error: &Error) -> Text {
    Text::Message {
        key: TextKey::error(error.code),
        args: error.args.clone(),
    }
}



fn tipped_value(label: Text, value: Text, tip: Text) -> Content {
    Content::Row {
        items: vec![Content::Label(Text::Join(vec![
            label,
            plain(VALUE_GAP),
            value,
        ]))],
        selected: false,
        dimmed: false,
        tooltip: Some(tip),
        run: None,
        context: None,
        tree: None,
        hover: None,
        stop: None,
    }
}

/// Between a tipped row's label and its value: about a value row's 12 pixels.
const VALUE_GAP: &str = "   ";

/// A label and its value, the whole value its tooltip: a value a file gives, or one that may not
/// fit the drawer's width.
///
fn whole_value(label: &str, value: Text) -> Content {
    tipped_value(key(label), value.clone(), value)
}

/// The rows of the current page's boxes in the window's unit.
fn box_rows(view: &View, boxes: &PageBoxes, rows: &mut Vec<Content>) {
    let unit = view.units();
    let crop = boxes.crop.rect;
    rows.push(value(
        "pages-size",
        units::size(crop.width(), crop.height(), unit),
    ));
    if boxes.rotate != 0 {
        rows.push(value("pages-rotation", plain(format!("{}°", boxes.rotate))));
    }
    if boxes.user_unit != 1.0 {
        rows.push(value(
            "pages-user-unit",
            message("number-plain", vec![("value", boxes.user_unit.to_string())]),
        ));
    }
    units_button(view, rows);
    let named = named_boxes(boxes).into_iter().zip(box_sizes(boxes, unit));
    for (index, ((name, _), sized)) in named.enumerate() {
        if let Some([label, size]) = sized {
            rows.push(Content::Swatch {
                color: Some(BOX_COLORS.get(index).copied().unwrap_or_default()),
                run: None,
                label: Text::Join(vec![label, plain(" · "), size]),
            });
        } else {
            let unset = if name == "box-crop" {
                "box-unset-media"
            } else {
                "box-unset-crop"
            };
            rows.push(label(Text::Join(vec![key(name), plain(" · "), key(unset)])));
        }
    }
    if boxes.bleed.declared && boxes.trim.declared {
        let (bleed, trim) = (boxes.bleed.rect, boxes.trim.rect);
        let sides = [
            trim.left - bleed.left,
            trim.top - bleed.top,
            bleed.right - trim.right,
            bleed.bottom - trim.bottom,
        ];
        let mut margins = units::margins(sides, unit);
        if margins.len() == 1 {
            rows.push(value("pages-margins", margins.remove(0)));
        } else {
            rows.push(label(key("pages-margins")));
            rows.extend(margins.into_iter().map(label));
        }
    }
}

fn units_button(view: &View, rows: &mut Vec<Content>) {
    rows.push(Content::Button {
        label: key(&format!("units-button-{}", view.units().short())),
        run: Invocation {
            id: UNITS.as_str().to_string(),
            settings: json!({}),
        },
        enabled: true,
        tip: None,
    });
}

/// Pages: the current page, its size, unit and boxes, the boxes' toggle; then every page in small, a
/// click on one shows it. Every page gives the same five items, its own rows in one of them,
/// so that another page makes that one alone anew and never the grid.
fn pages(cx: &PanelView<'_>) -> Content {
    let Some(view) = view(cx).filter(|view| view.document().is_some()) else {
        return Content::List(Vec::new());
    };
    let mut own = Vec::new();
    match view.page_boxes() {
        Some(Ok(boxes)) => box_rows(view, boxes, &mut own),
        Some(Err(error)) => {
            let arg = |name| error.get(name).unwrap_or_default().to_string();
            let args = vec![("reason", arg("message")), ("why", arg("why"))];
            own.push(label(message("pages-boxes-refused", args)));
            units_button(view, &mut own);
        }
        None => units_button(view, &mut own),
    }
    let mut rows = vec![
        label(message(
            "status-page",
            vec![
                ("page", view.page().to_string()),
                ("pages", view.pages().to_string()),
            ],
        )),
        Content::List(own),
        Content::Toggle {
            label: key("pages-show-boxes"),
            on: view.boxes_shown(),
            run: Invocation {
                id: BOXES.as_str().to_string(),
                settings: json!({}),
            },
            enabled: true,
            hint: None,
        },
    ];
    if let Some(pages) = cx.session().thumbnails(cx.window()) {
        let [_, least, most] = crate::THUMBNAIL_SIZE;
        let rail = Content::Rail {
            label: Text::Key(TextKey::command_title(crate::THUMBNAILS_SIZE)),
            text: Text::Plain(format!("{} px", pages.size)),
            at: (pages.size / least).ln() / (most / least).ln(),
            run: Invocation {
                id: crate::THUMBNAILS_SIZE.as_str().to_string(),
                settings: json!({}),
            },
            key: "size".to_string(),
            range: [least, most],
        };
        let title = label(key("pages-title-all"));
        rows.push(Content::Line(Box::new(title), Box::new(rail)));
        rows.push(Content::Thumbnails(pages));
    }
    Content::List(rows)
}

/// The frame's order of View's own panels, whichever extension registers each: a built-in
/// extension registers after the core, its panels keep their places ([`Registrar::panel`]).
pub(crate) const ORDER: [&str; 13] = [
    OBJECTS,
    PAGES,
    DOCUMENT,
    INK_DETAILS,
    FONTS,
    ifpdf_view_browse::COMMENTS,
    MESSAGES,
    // The timing log's drawer beside Messages, then the Debug drawer.
    TIMING,
    crate::session::debug::DEBUG,
    crate::navigator::NAVIGATOR,
    // The Quality Control section over the inks it reads.
    crate::session::quality::QUALITY,
    INKS,
    LAYERS,
];

/// Registers the core's panels, drawers, then sections, each at its place of [`ORDER`]; the
/// Document, Fonts and Navigator ones are the built-in extensions'.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    crate::session::objects::register(r)?;
    r.command(crate::timing::SaveLog)?;
    r.command(crate::timing::KeepLogs)?;
    r.command(crate::timing::ShowLog)?;
    r.command(crate::timing::Report)?;
    let panels = [
        Own {
            spec: || PanelSpec::drawer(OBJECTS, OBJECTS_ICON),
            content: objects,
        },
        Own {
            spec: || PanelSpec::drawer(PAGES, PAGES_ICON),
            content: pages,
        },
        Own {
            spec: || PanelSpec::drawer(INK_DETAILS, INK_DETAILS_ICON),
            content: ink_details,
        },
        Own {
            spec: || PanelSpec::drawer(MESSAGES, MESSAGES_ICON),
            content: messages,
        },
        Own {
            spec: || PanelSpec::side(INKS),
            content: inks,
        },
        Own {
            spec: || PanelSpec::side(LAYERS),
            content: layers,
        },
    ];
    for panel in panels {
        r.panel(Box::new(panel))?;
    }
    r.panel(Box::new(TimingPanel::default()))?;
    r.panel(crate::session::debug::panel())?;
    r.panel(crate::session::quality::panel())
}

/// The Comments drawer: the built-in extension `view.comments`, a guest.
pub(crate) fn comments() -> Box<dyn ifpdf_view_extension::Guest> {
    Box::new(ifpdf_view_browse::CommentsDrawer::new())
}

/// The Document and Fonts drawers: the built-in extension `view.document`, a guest;
/// `view.boxes` and `view.info.whole` stay the core's (`info::register`).
pub(crate) fn document() -> Box<dyn ifpdf_view_extension::Guest> {
    Box::new(ifpdf_view_browse::Document::new())
}

/// The Timing Summary drawer, shown with the setting Show Debug Panel alone: its
/// content kept per window and built again only when the window's summaries or last save changed and
/// 250 ms passed since the last build. Content kept while the log moved asks the window's loop to
/// wake when those 250 ms end.
#[derive(Default)]
struct TimingPanel {
    kept: std::sync::Mutex<HashMap<WindowId, (u64, std::time::Instant, Content)>>,
}

impl Panel for TimingPanel {
    fn spec(&self) -> PanelSpec {
        PanelSpec::drawer(TIMING, TIMING_ICON).debug_only()
    }

    fn content(&self, cx: &PanelView<'_>) -> Content {
        let window = cx.window();
        let generation = cx.session().timing().generation(window);
        let now = std::time::Instant::now();
        let mut kept = self
            .kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((built, at, content)) = kept.get(&window)
            && (*built == generation || now.duration_since(*at) < TIMING_EVERY)
        {
            if *built != generation {
                cx.session().timing().ask_wake(*at + TIMING_EVERY);
            }
            return content.clone();
        }
        let content = timing(cx);
        let open = cx.session().windows();
        kept.retain(|kept, _| open.contains(kept));
        kept.insert(window, (generation, now, content.clone()));
        content
    }
}

/// Seconds with two decimals, from ms; "—" for a milestone not met, "…" while the action may
/// still meet it.
fn seconds(ms: Option<f64>, open: bool) -> String {
    match ms {
        Some(ms) => format!("{:.2}", ms / 1000.0),
        None if open => "…".to_string(),
        None => "—".to_string(),
    }
}

/// The Timing Summary drawer's content: the intro, the window's last actions newest
/// first (a run of overtaken actions of one command one row with its count and the last one's
/// times), the end of the window's last save or report after the intro. The log reads in its
/// window.
pub(crate) fn timing(cx: &PanelView<'_>) -> Content {
    let window = cx.window();
    let rows = cx.session().timing().summaries(window);
    let mut items = vec![label(key("panel-timing-intro"))];
    // The window's last save's or report's end, right after the intro: the drawer
    // neither scrolls nor clips, so below up to 50 actions it was out of sight.
    match cx.session().last_save(window) {
        Some(Ok(name)) => items.push(label(Text::Message {
            key: TextKey::message("save-done"),
            args: vec![("name", name.clone())],
        })),
        Some(Err(error)) => items.push(label(Text::Message {
            key: TextKey::error(error.code),
            args: error.args.clone(),
        })),
        None => {}
    }
    if rows.is_empty() {
        items.push(label(key("panel-timing-none")));
    }
    let mut index = 0;
    while let Some(row) = rows.get(index) {
        let mut count = 1;
        while rows
            .get(index + count)
            .is_some_and(|older| older.command == row.command && older.outcome == Some("overtaken"))
        {
            count += 1;
        }
        index += count;
        let open = row.outcome.is_none();
        items.push(label(action_line(row)));
        items.push(label(Text::Join(vec![
            message(
                "panel-timing-times",
                vec![
                    ("first", seconds(row.first, open)),
                    ("screen", seconds(row.screen, open)),
                    ("sharp", seconds(row.sharp, open)),
                    ("shown", seconds(row.shown, open)),
                ],
            ),
            message("panel-timing-seconds", vec![("value", String::new())]),
        ])));
        if count > 1 {
            items.push(label(message(
                "panel-timing-repeated",
                vec![("count", count.to_string())],
            )));
        } else if row.outcome == Some("overtaken") {
            items.push(label(key("panel-timing-overtaken")));
        }
    }
    Content::List(items)
}

/// An action row's line: the command's title (an area action's own), then the message with
/// an empty `$command` it starts with; the Debug drawer's first readout too.
pub(crate) fn action_line(row: &crate::timing::Summary) -> Text {
    let title = match &row.command {
        Some(command) => TextKey::message(format!("command-{}", command.replace('.', "-"))),
        None => TextKey::message("panel-timing-area"),
    };
    Text::Join(vec![
        Text::Key(title),
        message(
            "panel-timing-action",
            vec![
                ("command", String::new()),
                ("zoom", decimal(row.zoom, 1)),
                ("page", row.page.to_string()),
            ],
        ),
    ])
}

/// The English lines of a panel's content, for the tests: a value "label: value", a square
/// "# label", a group "> title" or "v title" then its content, a button "[label]", a toggle
/// "[x] label" or "[ ] label", disabled "[x-] label" or "[ -] label", a palette's group its name, its tool "<*> name" on or "<-> name"
/// off, an entry "label [value]" with its rows "* label | note", an amount "label [value] unit", disabled "label (-value-) unit", its checkbox's mark before it, and its tip "(i) tip" after it, a cut label with its control under it, a count in a row "label [value] unit", an icon that is a button "[label]", a choice of colors "label: name, (chosen name), name", a tree's nodes
/// indented by two spaces a level.
#[cfg(test)]
pub(crate) fn lines(texts: &crate::Texts, content: &Content) -> Vec<String> {
    fn text(texts: &crate::Texts, text: &Text) -> String {
        let english = crate::Language::ENGLISH;
        match text {
            Text::Key(key) => texts.get(&english, key, &[]),
            Text::Message { key, args } => texts.get(&english, key, args),
            Text::Plain(plain) => Some(plain.clone()),
            Text::Join(parts) => Some(parts.iter().map(|part| text_of(texts, part)).collect()),
        }
        .unwrap_or_else(|| panic!("no English text for {text:?}"))
    }
    fn text_of(texts: &crate::Texts, t: &Text) -> String {
        text(texts, t)
    }
    /// A checkbox's mark: "[x] " or "[ ] ", disabled "[x-] " or "[ -] ".
    fn checkbox(on: bool, enabled: bool) -> &'static str {
        match (on, enabled) {
            (true, true) => "[x] ",
            (false, true) => "[ ] ",
            (true, false) => "[x-] ",
            (false, false) => "[ -] ",
        }
    }
    fn walk(texts: &crate::Texts, content: &Content, indent: usize, out: &mut Vec<String>) {
        let pad = " ".repeat(indent);
        match content {
            Content::Label(label) => out.push(format!("{pad}{}", text(texts, label))),
            Content::Value { label, value } => {
                out.push(format!(
                    "{pad}{}: {}",
                    text(texts, label),
                    text(texts, value)
                ));
            }
            Content::Button { label, .. } => out.push(format!("{pad}[{}]", text(texts, label))),
            Content::Thumbnails(pages) => out.extend((1..=pages.shapes.0.len()).map(|page| {
                let label = message("panel-pages-page", vec![("n", page.to_string())]);
                format!("{pad}[{}]", text(texts, &label))
            })),
            Content::Tool { label, on, .. } => {
                let pressed = if *on { "(*)" } else { "( )" };
                out.push(format!("{pad}{pressed} {}", text(texts, label)));
            }
            Content::Link { label, tip, .. } => {
                let (label, tip) = (text(texts, label), text(texts, tip));
                out.push(format!("{pad}<{label}> {tip}"));
            }
            Content::Bar {
                needed,
                last,
                under,
            } => {
                for item in needed.iter().chain(last.as_deref()) {
                    walk(texts, item, indent, out);
                }
                for item in under {
                    walk(texts, item, indent + 2, out);
                }
            }
            Content::Toggle {
                label, on, enabled, ..
            } => {
                let mark = checkbox(*on, *enabled);
                out.push(format!("{pad}{mark}{}", text(texts, label)));
            }
            Content::Choice {
                label,
                options,
                chosen,
            } => {
                let chosen = chosen.and_then(|index| options.get(index));
                let chosen = chosen.map(|(name, _)| format!(": ({})", text(texts, name)));
                let label = text(texts, label);
                out.push(format!("{pad}{label}{}", chosen.unwrap_or_default()));
            }
            Content::Explained { text: line, about } => {
                let [line, about] = [line, about].map(|of| text(texts, of));
                out.push(format!("{pad}{line} (i) {about}"));
            }
            Content::Field { label, .. }
            | Content::Lines { label, .. }
            | Content::Setting { label, .. } => out.push(format!("{pad}{}", text(texts, label))),
            Content::Entry {
                label,
                value,
                rows,
                tabs,
                ..
            } => {
                let (label, value) = (text(texts, label), text(texts, value));
                out.push(format!("{pad}{label} [{value}]"));
                // The places, the chosen one in brackets, then its rows: a group of their own.
                let places = tabs.iter().map(|tabs| {
                    let place = |(index, tab): (usize, &crate::EntryTab)| {
                        let name = text(texts, &tab.label);
                        if index == tabs.chosen {
                            format!("[{name}]")
                        } else {
                            name
                        }
                    };
                    let places = tabs.tabs.iter().enumerate().map(place);
                    let line = places.collect::<Vec<_>>().join(" | ");
                    (line, tabs.tabs[tabs.chosen].rows.as_slice())
                });
                let places: Vec<_> = places.collect();
                let groups = rows.iter().map(|group| (None, group.as_slice()));
                let groups = groups.chain(places.iter().map(|(line, rows)| (Some(line), *rows)));
                for (index, (line, group)) in groups.enumerate() {
                    if index > 0 {
                        out.push(format!("{pad}  ----"));
                    }
                    if let Some(line) = line {
                        out.push(format!("{pad}  {line}"));
                    }
                    for row in group {
                        let mark = if row.chosen { "*" } else { "-" };
                        let note = row.note.as_ref().map(|note| text(texts, note));
                        let note = note.map(|note| format!(" | {note}")).unwrap_or_default();
                        out.push(format!("{pad}  {mark} {}{note}", text(texts, &row.label)));
                    }
                }
            }
            Content::Palette(groups) => {
                for group in groups {
                    out.push(format!("{pad}{}", text(texts, &group.label)));
                    for tool in &group.items {
                        let mark = if tool.on { "*" } else { "-" };
                        out.push(format!("{pad}<{mark}> {}", text(texts, &tool.label)));
                    }
                }
            }
            Content::Navigator(page) => out.push(format!("{pad}[page] {:?}", page.sides)),
            Content::ZoomRow { text: zoom, .. } => {
                out.push(format!("{pad}- + {}", text(texts, zoom)));
            }
            Content::Picture(p) => {
                let sides = p
                    .image
                    .as_ref()
                    .map(|image| [image.width(), image.height()]);
                out.push(format!("{pad}[picture {}] {sides:?}", p.id));
            }
            Content::Slider { text: at, ends, .. } => {
                let [a, b] = ends.each_ref().map(|(name, _)| text(texts, name));
                out.push(format!("{pad}[{a}] [{b}] {}", text(texts, at)));
            }
            Content::Rail { text: at, .. } => out.push(format!("{pad}[{}]", text(texts, at))),
            Content::Stepped { amount, .. } => walk(texts, amount, indent, out),
            Content::Line(first, second) => {
                walk(texts, first, indent, out);
                walk(texts, second, indent, out);
            }
            Content::Amount {
                label,
                value,
                unit,
                tip,
                enabled,
                check,
                ..
            } => {
                let [from, to] = if *enabled { ["[", "]"] } else { ["(-", "-)"] };
                let check = check.as_ref();
                let check = check.map(|(on, run)| checkbox(*on, run.is_some()));
                out.push(format!(
                    "{pad}{}{} {from}{value}{to} {}",
                    check.unwrap_or_default(),
                    text(texts, label),
                    text(texts, unit)
                ));
                out.extend(
                    tip.iter()
                        .map(|tip| format!("{pad}(i) {}", text(texts, tip))),
                );
            }
            Content::Count {
                label, value, unit, ..
            } => out.push(format!(
                "{pad}{} [{value}] {}",
                text(texts, label),
                text(texts, unit)
            )),
            Content::Press { label, .. } => out.push(format!("{pad}[{}]", text(texts, label))),
            Content::Pick {
                label,
                options,
                chosen,
            } => {
                let names = options.iter().enumerate().map(|(index, one)| {
                    let [name, note] = [&one.name, &one.note].map(|of| text(texts, of));
                    let name = match (index == *chosen, one.enabled) {
                        (true, _) => format!("({name})"),
                        (_, true) => name,
                        _ => format!("-{name}-"),
                    };
                    format!("{name} {note}").trim_end().to_string()
                });
                let names = names.collect::<Vec<_>>().join(", ");
                out.push(format!("{pad}{}: {names}", text(texts, label)));
            }
            Content::Colors {
                label,
                before,
                options,
                chosen,
            } => {
                if let Some(before) = before {
                    walk(texts, before, indent, out);
                }
                let names = options.iter().enumerate().map(|(index, (name, ..))| {
                    let name = text(texts, name);
                    if index == *chosen {
                        format!("({name})")
                    } else {
                        name
                    }
                });
                let names = names.collect::<Vec<_>>().join(", ");
                out.push(format!("{pad}{}: {names}", text(texts, label)));
            }
            Content::List(items) => {
                for item in items {
                    walk(texts, item, indent, out);
                }
            }
            Content::Tree(nodes) => {
                for node in nodes {
                    walk(texts, &node.content, indent, out);
                    walk(
                        texts,
                        &Content::Tree(node.children.clone()),
                        indent + 2,
                        out,
                    );
                }
            }
            Content::Rows(list) => {
                for (_, row) in &list.rows {
                    match row {
                        Some(row) => walk(texts, row, indent, out),
                        None => out.push(format!("{pad}(late)")),
                    }
                }
            }
            Content::Swatch { label, .. } => out.push(format!("{pad}# {}", text(texts, label))),
            Content::SubstrateRow { label, .. } => {
                out.push(format!("{pad}#- {}", text(texts, label)));
            }
            Content::Row {
                items, selected, ..
            } => {
                let mark = if *selected { "*" } else { "-" };
                out.push(format!("{pad}{mark}"));
                for item in items {
                    walk(texts, item, indent + 2, out);
                }
            }
            Content::Eye {
                label, on, enabled, ..
            } => {
                let mark = match (*on, *enabled) {
                    (true, true) => "o",
                    (false, true) => "/",
                    (true, false) => "o-",
                    (false, false) => "/-",
                };
                out.push(format!("{pad}({mark}) {}", text(texts, label)));
            }
            Content::Fold { depth, folded, .. } => {
                let mark = match folded {
                    Some(true) => ">",
                    Some(false) => "v",
                    None => " ",
                };
                out.push(format!("{pad}{}{mark}", "  ".repeat(*depth as usize)));
            }
            Content::Mark { icon, label, .. } => {
                if *icon != Icon::NONE {
                    out.push(format!("{pad}[{}]", text(texts, label)));
                }
            }
            Content::Swatches { label, .. } => {
                out.push(format!("{pad}## {}", text(texts, label)));
            }
            Content::Meter { text: shown, area } => match area {
                Some(area) => out.push(format!(
                    "{pad}| {} {}",
                    text(texts, area),
                    text(texts, shown)
                )),
                None => out.push(format!("{pad}| {}", text(texts, shown))),
            },
            Content::Cells { texts: cells, .. } => {
                let cells: Vec<String> = cells.iter().map(|cell| text(texts, cell)).collect();
                out.push(format!("{pad}| {}", cells.join(" ")));
            }
            Content::Rule => out.push(format!("{pad}----")),
            Content::Ruler {
                length, caption, ..
            } => {
                out.push(format!("{pad}|-{length:.2}-| {}", text(texts, caption)));
            }
            Content::Braille { label, cells } => {
                // The cells as Unicode braille, an unknown or unsure one in brackets.
                let cells: String = (cells.iter())
                    .map(|cell| {
                        let shown = char::from_u32(0x2800 + u32::from(cell.dots & 0x3f));
                        let shown = shown.unwrap_or('\u{2800}');
                        match cell.look {
                            crate::CellLook::Unknown | crate::CellLook::Unsure => {
                                format!("[{shown}]")
                            }
                            _ => shown.to_string(),
                        }
                    })
                    .collect();
                out.push(format!("{pad}{cells} {}", text(texts, label)));
            }
            Content::Part { text: name, mark } => {
                let mark = mark
                    .as_ref()
                    .map(|(_, tip)| format!(" [{}]", text(texts, tip)));
                let mark = mark.unwrap_or_default();
                out.push(format!("{pad}-- {} --{mark}", text(texts, name)));
            }
            Content::Heading {
                text: name,
                tip,
                right,
                button,
            } => {
                let mut line = format!("{pad}{}", text(texts, name));
                if let Some(right) = right {
                    line.push_str(&format!(" | {}", text(texts, right)));
                }
                if let Some((label, _)) = button {
                    line.push_str(&format!(" [{}]", text(texts, label)));
                }
                out.push(line);
                if let Some(tip) = tip {
                    out.push(format!("{pad}(i) {}", text(texts, tip)));
                }
            }
            Content::Middle(label) | Content::Name(label) => {
                out.push(format!("{pad}{}", text(texts, label)));
            }
            Content::Tipped { label, remove, .. } => {
                out.push(format!("{pad}{}", text(texts, label)));
                if let Some(remove) = remove {
                    walk(texts, remove, indent, out);
                }
            }
            Content::Detail { name, value, wrong } => {
                let mark = if *wrong { " !" } else { "" };
                let (name, value) = (text(texts, name), text(texts, value));
                out.push(format!("{pad}{name}: {value}{mark}"));
            }
            Content::Buttons {
                depth,
                first,
                second,
            } => {
                let buttons = [first].into_iter().chain(second);
                let buttons = buttons.map(|(label, _)| format!("[{}]", text(texts, label)));
                let indent = "  ".repeat(usize::from(*depth));
                let buttons: Vec<String> = buttons.collect();
                out.push(format!("{pad}{indent}{}", buttons.join(" ")));
            }
            Content::Places {
                depth,
                turn,
                near,
                right,
                copy,
                ..
            } => {
                let word = |key| format!("[{}]", text(texts, &Text::Key(TextKey::message(key))));
                let turn = turn.iter().flat_map(|turn| {
                    [
                        word("place-previous"),
                        text(texts, &turn.note()),
                        word("place-next"),
                    ]
                });
                let zoom = word(crate::viewing::zoom_place_name(*near));
                let right = right
                    .iter()
                    .map(|(label, _)| format!("[{}]", text(texts, label)));
                let copy = copy.iter().map(|_| word("place-copy"));
                let buttons: Vec<String> = turn.chain([zoom]).chain(right).chain(copy).collect();
                let indent = "  ".repeat(usize::from(*depth));
                out.push(format!("{pad}{indent}{}", buttons.join(" ")));
            }
            Content::Under { text, .. } => walk(texts, text, indent, out),
            Content::Note(note) | Content::Whole(note) => {
                out.push(format!("{pad}{}", text(texts, note)));
            }
            Content::Warning(note) => out.push(format!("{pad}! {}", text(texts, note))),
            Content::KindMark { tooltip, .. } => {
                out.push(format!("{pad}~ {}", text(texts, tooltip)));
            }
            Content::Facts {
                name,
                warn,
                right,
                lines,
                ..
            } => {
                let mark = |warn: bool| if warn { "! " } else { "" };
                let head = format!("{pad}# {}{}", mark(*warn), text(texts, name));
                out.push(match right {
                    Some(right) => format!("{head} | {}", text(texts, right)),
                    None => head,
                });
                for line in lines {
                    match line {
                        Fact::Line { name, value, warn } => {
                            let (name, value) = (text(texts, name), text(texts, value));
                            let mark = mark(*warn);
                            out.push(if name.is_empty() {
                                format!("{pad}  {mark}{value}")
                            } else {
                                format!("{pad}  {name}: {mark}{value}")
                            });
                        }
                        Fact::Table { heads, rows } => {
                            let heads: Vec<String> = heads.iter().map(|t| text(texts, t)).collect();
                            out.push(format!("{pad}  {}", heads.join(" | ")));
                            for row in rows {
                                let row: Vec<String> = row.iter().map(|t| text(texts, t)).collect();
                                out.push(format!("{pad}  -- {}", row.join(" | ")));
                            }
                        }
                    }
                }
            }
            Content::Sortable { rows, .. } => {
                for row in rows {
                    walk(texts, row, indent, out);
                }
            }
            Content::Group {
                title,
                folded,
                side,
                content,
                ..
            } => {
                let mark = if *folded { ">" } else { "v" };
                out.push(format!("{pad}{mark} {}", text(texts, title)));
                for item in side.iter().chain([content]) {
                    walk(texts, item, indent + 2, out);
                }
            }
            Content::Graph(graph) => {
                let dots = match graph.dots.len() {
                    0 => String::new(),
                    count => format!(", {count} dots"),
                };
                let names =
                    (graph.lines.iter()).map(|line| format!(", {}", text(texts, &line.name)));
                out.push(format!(
                    "{pad}/ {}, 0 to {}{dots}{}",
                    text(texts, &graph.label),
                    graph.most,
                    names.collect::<String>()
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(texts, content, 0, &mut out);
    out
}
