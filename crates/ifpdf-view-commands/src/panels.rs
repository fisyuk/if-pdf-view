//! View's panels: the drawers Objects, Pages,
//! Document, Ink Details and Fonts, Messages and Timing Summary on the left, the sections Inks and
//! Layers on the right; the drawer Debug (`debug.rs`) and the section Quality Control
//! (`quality.rs`) register with them.
//! Objects has the layers of the document too, but of a drawing of lines. The file
//! information: the current page's boxes in Pages, the
//! document's in Document, its inks in Ink Details, its fonts in Fonts.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, json};

use ifpdf_view_document::{
    Applied, Document, Dot, FileInfo, Layers, Node, Origin, Reading, ScreenLabel, info,
};
use ifpdf_view_drawing::{CHECKER_CELL, PageBoxes, ShownBox, SubstrateKind};
use ifpdf_view_extension::Level;

use crate::Error;
use crate::WindowId;
use crate::error::refused_args;
use crate::extension::{
    Content, Ends, Fact, Hover, Invocation, Lead, Panel, PanelContext, PanelSpec, PanelView,
    PickOption, Registrar, Text, TreeItem,
};
use crate::info::{BOXES, InfoState, UNITS};
use crate::inks::{Inks, ShownKind, ValueSource, percent};
use crate::layers::{
    LAYER_ALL, LAYER_ALONE, LAYER_CONFIGURATION, LAYER_FOLD, LAYER_PRINTED, LAYER_SELECT,
    LAYER_VISIBLE, OUTSIDE, SEVERAL, ViewLayers, ancestors, hidden, name, named, path_of,
    path_text,
};
use crate::registry::Icon;
use crate::session::objects::{NodeKey, ObjectsView, PageForms, Picked, Seen, folded};
use crate::session::rows::{Walked, own_rows};
use crate::shortcuts::{RowId, Shortcuts};
use crate::texts::TextKey;
use crate::units;
use crate::view::View;
use crate::view_kinds::ViewKind;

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
        let mark = mark.map(|tip| {
            let tooltip = Text::Join(vec![
                tip,
                plain(" ("),
                source_words(source, opacity),
                plain(")"),
            ]);
            Content::from(ViewKind::KindMark { kind, tooltip })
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
    ViewKind::SubstrateRow {
        colors,
        // The kind by its own text, chosen in the message by `kind` (`substrate-<kind>`).
        label: message("inks-substrate", vec![("kind", kind.to_string())]),
        tooltip: key("inks-substrate-tip"),
        run: Invocation {
            id: SUBSTRATE_PICKER.to_string(),
            settings: json!({}),
        },
    }
    .into()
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
/// Our lock: no switch changes the layer, and the program fixed a row of the toolbar.
pub(crate) const LOCK_ICON: Icon = Icon("M6 11H18V21H6ZM8 11V7C8 3 16 3 16 7V11");
/// Our grip: a row that is dragged, by six dots.
pub(crate) const GRIP_ICON: Icon =
    Icon("M9 6H9.1M15 6H15.1M9 12H9.1M15 12H15.1M9 18H9.1M15 18H15.1");
/// Our ring: one of a set.
const RING_ICON: Icon = Icon(
    "M12 5C16 5 19 8 19 12C19 16 16 19 12 19C8 19 5 16 5 12C5 8 8 5 12 5ZM12 9C13.7 9 15 10.3 15 \
     12C15 13.7 13.7 15 12 15C10.3 15 9 13.7 9 12C9 10.3 10.3 9 12 9Z",
);
/// A triangle with an exclamation mark: a barcode's fault, a page drawn with omissions.
pub const WRONG_ICON: Icon = Icon("M12 4L21 20H3ZM12 10V14.5M12 17V17.5");
/// Our "differs" mark: a layer prints otherwise than the file's default view.
const DIFFERS_ICON: Icon = Icon("M12 3L22 20H2ZM12 9V14M12 16V18");
/// A check mark: the view shows the print state.
const CHECK_ICON: Icon = Icon("M5 12.5L10 17.5L19 7");
/// A one in a frame: no other layer is shown.
const ALONE_ICON: Icon = Icon("M4 4H20V20H4ZM9.5 9.5L12.5 7.5V16.5");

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

/// The layers section, of a drawing of lines alone: every other
/// document has its layers in Objects. Their controls
/// ([`layer_controls`]), a hairline and one row per visible node of the tree; built from the file's
/// layers and the view's state only.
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
    let mut rows = Vec::new();
    layer_controls(info, layers, state, &mut rows);
    let of = (cx.session(), cx.window());
    rows.push(own_rows(of, (LAYERS, TREE), false, |walked| {
        Tree::new((layers, state), view.page(), None, walked).rows(&layers.tree, None);
    }));
    Content::List(rows)
}

/// What stands above the layers: the configurations, in a file with more than its default, "As printed"
/// with the "differs" mark, "Show all layers" and a hairline.
fn layer_controls(info: &FileInfo, layers: &Layers, state: &ViewLayers, rows: &mut Vec<Content>) {
    rows.extend(configuration_line(info, state.configuration()));
    rows.push(printed_row(layers, state, &layers.differs()));
    rows.push(Content::Toggle {
        label: key("layers-all"),
        on: state.all(),
        run: run(LAYER_ALL, json!({ "on": !state.all() })),
        enabled: true,
        hint: None,
    });
    rows.push(Content::Rule);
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

/// "As printed": a check mark while the view shows the print state; the "differs" mark while any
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
    let check = if state.printed() {
        Content::Mark {
            icon: CHECK_ICON,
            label: key("layers-printed-mark"),
            level: Level::Note,
        }
    } else {
        empty()
    };
    Content::Row {
        items: vec![
            check,
            Content::Mark {
                icon: PRINTER_ICON,
                label: key("layers-prints"),
                level: Level::Note,
            },
            Content::Label(key("layers-printed")),
            mark,
        ],
        selected: false,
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

/// What a row of a long list of View's own is, for its lasting key: a node of the layer tree by its path,
/// one of the two rows after it, a form, a repeat by its first copy.
#[derive(Hash)]
enum RowOf<'a> {
    Layer(&'a [usize]),
    Last(&'static str),
    Form(NodeKey),
    Repeat(NodeKey),
}

/// The layer tree with the forms of the page under the layers they are placed on, as it is walked once
/// for each refresh.
struct Tree<'a> {
    layers: &'a Layers,
    state: &'a ViewLayers,
    /// The page shown, from 1.
    page: usize,
    /// None in the section on the right.
    forms: Option<&'a FormRows<'a>>,
    /// The items walked past: one that stands in the tree twice has its forms at its first place.
    met: HashSet<usize>,
    /// The place of the nodes walked, and the layers above them, the nearest last.
    path: Vec<usize>,
    above: Vec<usize>,
    walked: &'a mut Walked,
}

impl<'a> Tree<'a> {
    fn new(
        (layers, state): (&'a Layers, &'a ViewLayers),
        page: usize,
        forms: Option<&'a FormRows<'a>>,
        walked: &'a mut Walked,
    ) -> Tree<'a> {
        Tree {
            layers,
            state,
            page,
            forms,
            met: HashSet::new(),
            path: Vec::new(),
            above: Vec::new(),
            walked,
        }
    }

    /// Walks the rows of `nodes`, the children of the row `parent`, their folded nodes' descendants left
    /// out, and makes those asked; under a layer its sublayers, then its forms. Whether a layer of them,
    /// folded or not, is painted on the page.
    fn rows(&mut self, nodes: &[Node], parent: Option<u32>) -> bool {
        let mut any = false;
        for (index, node) in nodes.iter().enumerate() {
            self.path.push(index);
            let forms = self.forms_of(node);
            let inner = !node.children().is_empty() || !forms.is_empty();
            let folded = inner.then(|| self.state.folded(node, &self.path));
            // A node's row stands before its sublayers' and is made after them.
            let slot = self.walked.next(RowOf::Layer(&self.path));
            if let Node::Layer { item, .. } = node {
                self.above.push(*item);
            }
            let below = if folded == Some(true) {
                self.pass(node.children())
            } else {
                self.rows(node.children(), Some(slot.index))
            };
            if let (Some(of), Some(false)) = (self.forms, folded) {
                let (under, depth) = (Some(slot.index), self.depth() + 1);
                of.listed(forms, (under, depth), self.walked);
            }
            if let Node::Layer { .. } = node {
                self.above.pop();
            }
            let here = below || matches!(node, Node::Layer { item, .. } if self.painted(*item));
            any |= here;
            if slot.asked() {
                let row = self.row(node, folded, parent, here, forms.len());
                self.walked.put(slot, row);
            }
            self.path.pop();
        }
        any
    }

    /// The forms under `node`, one walked just now: those of a layer, at its first place in the tree.
    fn forms_of(&mut self, node: &Node) -> &'a [usize] {
        let (Some(forms), Node::Layer { item, .. }) = (self.forms, node) else {
            return &[];
        };
        let layer = self.layers.items.get(*item);
        layer
            .filter(|_| self.met.insert(*item))
            .and_then(|layer| forms.of.groups.layers.get(&layer.id))
            .map_or(&[][..], Vec::as_slice)
    }

    /// The rows after the layers, each only where the page has such forms: those on several layers, and
    /// those outside the layers.
    fn last_rows(&mut self) {
        let Some(of) = self.forms else {
            return;
        };
        let groups = &of.of.groups;
        let several = (SEVERAL, "objects-several", None, &groups.several);
        let outside = (
            OUTSIDE,
            "objects-no-layer",
            Some("objects-no-layer-tip"),
            &groups.outside,
        );
        for ((node, title, tip, forms), folded) in
            [several, outside].into_iter().zip(self.state.last_folded)
        {
            if forms.is_empty() {
                continue;
            }
            let slot = self.walked.next(RowOf::Last(node));
            if slot.asked() {
                let named = match folded {
                    true => "objects-unfold",
                    false => "objects-fold",
                };
                let fold = Content::Fold {
                    depth: 0,
                    folded: Some(folded),
                    run: Some(run(LAYER_FOLD, json!({ "node": node, "folded": !folded }))),
                    label: Text::Join(vec![key(named), plain(" "), key(title)]),
                };
                let tree = TreeItem {
                    level: 1,
                    expanded: Some(!folded),
                    parent: None,
                };
                let count = of.count(forms.len());
                let row = label_row((key(title), tip.map(key)), fold, count, Some(tree));
                self.walked.put(slot, row);
            }
            if !folded {
                of.listed(forms, (Some(slot.index), 1), self.walked);
            }
        }
    }

    fn depth(&self) -> u32 {
        u32::try_from(self.path.len().saturating_sub(1)).unwrap_or(u32::MAX)
    }

    /// The row of `node`, the one walked, under the row `parent`; `here`: a layer of it is painted on
    /// the page; `forms`: how many it has under it.
    fn row(
        &self,
        node: &Node,
        folded: Option<bool>,
        parent: Option<u32>,
        here: bool,
        forms: usize,
    ) -> Content {
        let depth = self.depth();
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
                let of = LayerRow {
                    fold,
                    tree,
                    count: self.forms.and_then(|of| of.count(forms)),
                    selected: self.forms.is_some() && self.state.chosen() == Some(*item),
                    run: self.forms.map(|_| {
                        let layer = self.layers.id_text(*item);
                        run(LAYER_SELECT, json!({ "layer": layer }))
                    }),
                    hover: None,
                    absent: absent(
                        self.layers,
                        self.state,
                        self.page,
                        (*item, here),
                        &self.above,
                    ),
                };
                layer_row(self.layers, self.state, *item, of)
            }
            Node::Label { text, .. } => label_row((plain(text.clone()), None), fold, None, tree),
            Node::Outside { children } => {
                let n = children.len().to_string();
                let title = message("layers-outside", vec![("n", n)]);
                label_row((title, None), fold, None, tree)
            }
        }
    }

    fn painted(&self, item: usize) -> bool {
        self.layers.painted(item, self.page)
    }

    /// Goes past `nodes` and all under them, in a folded one: whether a layer of them is painted on the
    /// page.
    fn pass(&mut self, nodes: &[Node]) -> bool {
        let mut any = false;
        for node in nodes {
            if let Node::Layer { item, .. } = node {
                any |= self.painted(*item);
                self.met.insert(*item);
            }
            any |= self.pass(node.children());
        }
        any
    }
}

/// Whether a layer of `nodes` or under them is painted on `page`.
fn on_page(layers: &Layers, nodes: &[Node], page: usize) -> bool {
    nodes.iter().any(|node| {
        matches!(node, Node::Layer { item, .. } if layers.painted(*item, page))
            || on_page(layers, node.children(), page)
    })
}

/// Why nothing of a layer is on the page as shown.
pub(crate) enum Absent {
    /// Neither it nor a layer under it is painted there.
    Page(Text),
    /// All it paints there stands under this layer, which is not shown.
    With(Text),
}

/// Why nothing of `item` is on the page as shown:
/// neither it nor a layer under it is painted there (`here`), or all it paints there
/// stands under a layer of `above`, the nearest last, that is not shown. None where the page's
/// paintings are not known whole.
fn absent(
    layers: &Layers,
    state: &ViewLayers,
    page: usize,
    (item, here): (usize, bool),
    above: &[usize],
) -> Option<Absent> {
    if !layers.known(page) {
        return None;
    }
    if !here {
        let page = vec![("page", page.to_string())];
        return Some(Absent::Page(message("inks-not-on-page", page)));
    }
    let hides = |above: &usize| {
        let counts = layers.items.get(*above).is_some_and(|l| l.counts);
        counts
            && *above != item
            && !state.shown(layers, *above)
            && layers.only_under(item, *above, page)
    };
    let above = above.iter().rev().copied().find(hides)?;
    let layer = vec![("layer", name(layers, above))];
    Some(Absent::With(message("layers-hidden-with", layer)))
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

/// A label's row, `title` and its tooltip: no eye and no printer, dimmed as the secondary text.
fn label_row(
    (title, tooltip): (Text, Option<Text>),
    fold: Content,
    count: Option<Text>,
    tree: Option<TreeItem>,
) -> Content {
    let mut items = vec![fold, empty(), empty(), Content::Label(title)];
    items.extend(count.map(cell));
    items.push(empty());
    Content::Row {
        items,
        selected: false,
        dimmed: true,
        tooltip,
        run: None,
        context: None,
        tree,
        hover: None,
        stop: None,
    }
}

/// A word at a row's right end.
fn cell(text: Text) -> Content {
    Content::Cells {
        texts: vec![text],
        original: false,
    }
}

/// What a layer's row is given by the list it stands in.
pub(crate) struct LayerRow {
    pub(crate) fold: Content,
    pub(crate) tree: Option<TreeItem>,
    pub(crate) count: Option<Text>,
    pub(crate) selected: bool,
    /// What a click on it runs; none: it opens or closes it.
    pub(crate) run: Option<Invocation>,
    pub(crate) hover: Option<crate::Hover>,
    pub(crate) absent: Option<Absent>,
}

/// The row of the layer that is the object `layer`, for an extension's list in the place of Structure, whose
/// `of` leaves `absent` to this; an empty one where the file has no such layer.
pub(crate) fn given_layer_row(
    session: &crate::Session,
    window: WindowId,
    layer: [u32; 2],
    of: LayerRow,
) -> Content {
    let layers = session.layers_of(window).and_then(Result::ok);
    let row = (session.view(window).zip(layers)).and_then(|(view, layers)| {
        let item = layers.items.iter().position(|item| item.id == layer)?;
        let (_, absent) = place_of(layers, view.layers(), view.page(), item);
        let of = LayerRow { absent, ..of };
        Some(layer_row(layers, view.layers(), item, of))
    });
    row.unwrap_or_else(|| Content::Row {
        items: Vec::new(),
        selected: false,
        dimmed: false,
        tooltip: None,
        run: None,
        context: None,
        tree: None,
        hover: None,
        stop: None,
    })
}

/// The layers `item` stands under in the tree, the nearest last, and why nothing of it is on `page`.
fn place_of(
    layers: &Layers,
    state: &ViewLayers,
    page: usize,
    item: usize,
) -> (Vec<usize>, Option<Absent>) {
    let path = path_of(&layers.tree, item).unwrap_or_default();
    let mut above = ancestors(&layers.tree, &path);
    above.reverse();
    let below = layers.node(&path).map_or(&[][..], Node::children);
    let here = layers.painted(item, page) || on_page(layers, below, page);
    let absent = absent(layers, state, page, (item, here), &above);
    (above, absent)
}

/// What a layer is, a line each: whether it prints, and the default view where that differs, its
/// processing step, its lock, the others of its set.
fn layer_words(layers: &Layers, state: &ViewLayers, item: usize) -> Vec<Text> {
    let Some(layer) = layers.items.get(item) else {
        return Vec::new();
    };
    let mut prints = vec![key(match (layer.counts, layer.print) {
        (false, _) => "layers-inert",
        (true, true) => "layers-prints",
        (true, false) => "layers-not-printed",
    })];
    if layer.counts && layer.print != layer.default {
        prints.extend([
            plain(", "),
            key(match (state.configuration(), layer.default) {
                (0, true) => "layers-default-on",
                (0, false) => "layers-default-off",
                (_, true) => "layers-default-on-configuration",
                (_, false) => "layers-default-off-configuration",
            }),
        ]);
    }
    let mut words = vec![Text::Join(prints)];
    if let Some(step) = &layer.step {
        words.push(message("layers-step", vec![("step", step.to_string())]));
    }
    if layer.locked {
        words.push(key("layers-locked"));
    }
    words.extend(layer_set(layers, item));
    words
}

/// That `item` is one of a set, with the others of it.
fn layer_set(layers: &Layers, item: usize) -> Option<Text> {
    let others: Vec<String> = layers
        .sets_of(item)
        .flat_map(|set| set.iter().copied())
        .filter(|member| *member != item)
        .map(|member| name(layers, member))
        .collect();
    (!others.is_empty()).then(|| message("layers-set", vec![("others", others.join(", "))]))
}

/// A layer's row, the same in every list: the fold, the eye (none
/// for an inert layer, dimmed for a locked one), the printer while it prints, the name, the count, the
/// mark of one shown alone, the lock or the ring; a right click shows it alone; dimmed, the tooltip saying
/// why, while it is hidden or nothing of it is on the page shown.
fn layer_row(layers: &Layers, state: &ViewLayers, item: usize, of: LayerRow) -> Content {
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
    let set = layer_set(layers, item);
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
    let alone = (!state.all() && state.alone() == Some(item)).then(|| key("layers-alone-mark"));
    let hidden = layer.counts && !on;
    let dimmed = hidden || of.absent.is_some();
    let mut tip = vec![plain(title.clone())];
    let absent = of.absent.map(|(Absent::Page(why) | Absent::With(why))| why);
    let words = (layer_words(layers, state, item).into_iter())
        .chain(alone.clone())
        .chain(hidden.then(|| key("row-hidden")))
        .chain(absent);
    for word in words {
        tip.extend([plain("\n"), word]);
    }
    let mut items = vec![of.fold, eye, printer, Content::Label(plain(title))];
    items.extend(of.count.map(cell));
    items.extend(alone.map(|label| Content::Mark {
        icon: ALONE_ICON,
        label,
        level: Level::Note,
    }));
    items.push(mark);
    Content::Row {
        items,
        selected: of.selected,
        dimmed,
        tooltip: Some(Text::Join(tip)),
        run: of.run,
        context: layer
            .counts
            .then(|| run(LAYER_ALONE, json!({ "layer": id }))),
        tree: of.tree,
        hover: of.hover,
        stop: None,
    }
}

/// The facts of the layer `item`: its path in the tree, whether it shows, then what its row's tooltip
/// says.
fn layer_facts(layers: &Layers, state: &ViewLayers, page: usize, item: usize) -> Vec<Content> {
    let (above, absent) = place_of(layers, state, page, item);
    let names: Vec<String> = (above.iter().chain([&item]))
        .map(|item| name(layers, *item))
        .collect();
    let counts = layers.items.get(item).is_some_and(|layer| layer.counts);
    let (with, page) = match absent {
        Some(Absent::With(why)) => (Some(why), None),
        Some(Absent::Page(why)) => (None, Some(why)),
        None => (None, None),
    };
    let shows = match (counts, state.shown(layers, item)) {
        (false, _) => with,
        (true, true) => Some(with.unwrap_or_else(|| key("layers-shown"))),
        (true, false) => Some(key("row-hidden")),
    };
    let words = (shows.into_iter())
        .chain(layer_words(layers, state, item))
        .chain(page);
    let path = plain(names.join(" / "));
    let mut facts = vec![tipped(path.clone(), path)];
    facts.extend(words.map(Content::Note));
    facts
}

/// Objects: the page it shows with the number of layers, those
/// hidden on it and that the forms are read, which keep their place under both views; then the controls of
/// the layers and one tree, the layers of the document with the forms of the page under those they are
/// placed on; the forms alone where the document has no layers, or keeps them in the section on the right;
/// the stop, the failure's reason or one line for no forms, and the notes; at the foot the facts of the row
/// chosen, a form's with "Show on Page". In the view Imposition the list is of the repeats with their
/// copies, and only the page line tells of the layers. An extension's list may stand in the place of
/// Structure's, its later items at the foot.
fn objects(cx: &PanelView<'_>) -> Content {
    use crate::session::objects::{ListPlace, OBJECTS_VIEW, ObjectsShown};
    let Some(view) = view(cx).filter(|view| view.document().is_some()) else {
        return Content::Label(key("view-empty"));
    };
    let (session, window) = (cx.session(), cx.window());
    let way = session.objects_view(window);
    let structure = way == ObjectsView::Structure;
    // The extension in the place of the list, asked under Structure alone.
    let given = structure.then(|| session.in_structure(window)).flatten();
    let place = session.objects_place(window, given.as_ref().map(|given| given.list.is_some()));
    let info = match info_state(cx, view) {
        Some(InfoState::Ready(info)) => Some(info),
        _ => None,
    };
    let aside = session.layers_aside(window);
    let read = info.filter(|_| !aside);
    let read = read.map(|info| (info, info.configuration(view.layers().configuration())));
    let layers = match &read {
        Some((info, Ok(layers))) if !layers.items.is_empty() => Some((*info, *layers)),
        _ => None,
    };
    let counted = layers.map(|(_, layers)| layers.items.len());
    // Under Imposition the page line alone tells of them.
    let (read, layers) = (read.filter(|_| structure), layers.filter(|_| structure));
    let shown = session.objects_shown(window);
    let option = |view: ObjectsView| {
        let name = match view {
            ObjectsView::Structure => "objects-view-structure",
            ObjectsView::Imposition => "objects-view-imposition",
        };
        let run = objects_run(OBJECTS_VIEW, json!({ "view": view.name() }));
        (key(name), run)
    };
    let switch = Content::Choice {
        label: key("objects-view"),
        options: ObjectsView::ALL.map(option).to_vec(),
        chosen: ObjectsView::ALL.iter().position(|view| *view == way),
    };

    let mut line = vec![message(
        "status-page",
        vec![
            ("page", view.page().to_string()),
            ("pages", view.pages().to_string()),
        ],
    )];
    if let Some(n) = counted {
        let n = vec![("number", n.to_string())];
        line.extend([plain(" · "), message("objects-layers", n)]);
        let (off, known) = session.layers_off_here(window);
        let id = if known {
            "objects-layers-hidden"
        } else {
            "objects-layers-hidden-unknown"
        };
        if off > 0 {
            line.extend([plain(" · "), message(id, vec![("number", off.to_string())])]);
        }
    }
    if matches!(shown, Some(ObjectsShown::Reading)) {
        line.extend([plain(" · "), key("objects-reading")]);
    }
    let head = vec![switch, Content::Whole(Text::Join(line))];
    let mut rows = Vec::new();
    if let Some((info, Err(refused))) = &read {
        let id = match info.report {
            Err(_) => "layers-info-refused",
            Ok(_) => "layers-refused",
        };
        rows.push(Content::Note(message(id, refused_args(refused))));
    }
    if let Some((info, layers)) = layers {
        layer_controls(info, layers, view.layers(), &mut rows);
    }
    if let Some(given) = given {
        rows.extend(given.before);
        if let Some(list) = given.list {
            rows.push(Content::Rows(list));
            return Content::Parts {
                head,
                items: rows,
                foot: given.after,
                ends: Ends::Facts,
            };
        }
    }

    let state = session.objects_state_ref(window);
    let unit = view.units();
    let report = info.and_then(|info| info.report.as_ref().ok());
    let listed = report.map_or(&[][..], |report| report.data.layers.as_slice());
    let hiding = session.shown_layers(window);
    let hides = |node: &ifpdf_view_qc::layout::Node| {
        (hiding.as_ref()).is_some_and(|shown| hidden(&node.oc, listed, shown))
    };
    let (forms, why) = match shown {
        Some(ObjectsShown::Read(forms)) => (Some(forms), None),
        Some(ObjectsShown::Stopped) => (None, Some(error_text(&Error::new("job.stopped")))),
        Some(ObjectsShown::Failed(error)) => (None, Some(error_text(&error))),
        Some(ObjectsShown::Reading) => (None, None),
        None => (None, Some(key("objects-none"))),
    };
    // The former page's hold their places while this one's are read.
    let held = match structure && forms.is_none() {
        true => session.objects_held(window),
        false => None,
    };
    let picked = state.and_then(|state| state.selected);
    let seen = (picked.zip(forms)).and_then(|(picked, forms)| forms.seen(way, picked));
    let selected = seen.and_then(|seen| match seen {
        Seen::Node(node) => Some(Picked {
            key: (node.form, node.placement),
            repeat: false,
        }),
        Seen::Repeat(_) => picked,
    });
    let nothing = PageForms::default();
    let form_rows = FormRows {
        of: forms.or(held.map(|(forms, _)| forms)).unwrap_or(&nothing),
        toggled: match held {
            Some((_, toggled)) => Some(toggled),
            None => state.map(|state| &state.toggled),
        },
        unfolded: state.map(|state| &state.unfolded),
        selected,
        unit,
        hides: &hides,
        late: held.is_some(),
    };
    let of = (session, window);
    if !structure {
        match forms {
            Some(forms) if forms.repeats.repeats.is_empty() => {
                rows.push(Content::Note(key("imposition-none")));
            }
            Some(_) => rows.push(own_rows(of, (OBJECTS, TREE), true, |walked| {
                form_rows.repeats(None, (None, 0), walked);
            })),
            None => {}
        }
    } else if place == ListPlace::Empty {
        // Theirs may still come.
    } else if let Some((_, layers)) = layers {
        rows.push(own_rows(of, (OBJECTS, TREE), true, |walked| {
            let shown = (layers, view.layers());
            let mut tree = Tree::new(shown, view.page(), Some(&form_rows), walked);
            tree.rows(&layers.tree, None);
            tree.last_rows();
        }));
    } else if let Some(forms) = forms.filter(|forms| !forms.layout.roots.is_empty()) {
        let roots = &forms.layout.roots;
        rows.push(own_rows(of, (OBJECTS, TREE), true, |walked| {
            form_rows.rows(roots, (None, 0), walked);
        }));
    }
    let own = place == ListPlace::Own;
    rows.extend(why.filter(|_| own).map(Content::Note));
    if let Some(forms) = forms.filter(|_| own) {
        if structure && forms.layout.roots.is_empty() {
            rows.push(Content::Note(key("objects-none")));
        }
        object_notes(&forms.layout.notes, &mut rows);
    }

    let chosen = view.layers().chosen().zip(layers);
    let show = || Content::Button {
        label: key("objects-show"),
        run: Invocation::bare(crate::session::objects::OBJECTS_SHOW),
        enabled: true,
        tip: None,
    };
    let mut foot = Vec::new();
    if let Some((item, (_, layers))) = chosen {
        foot.extend(layer_facts(layers, view.layers(), view.page(), item));
    } else if let Some((seen, forms)) = seen.zip(forms) {
        match seen {
            Seen::Node(node) => {
                let copy = forms.copy((node.form, node.placement));
                foot.extend(copy.filter(|_| !structure).map(copy_place));
                foot.extend(object_properties(view, node, unit));
                foot.extend(object_layers(node, listed));
                foot.extend(hidden_inside(node, &hides));
            }
            Seen::Repeat(repeat) => foot.extend(repeat_facts(forms, repeat, unit, listed)),
        }
        foot.push(show());
    } else if !own || rows.iter().any(|item| matches!(item, Content::Rows(_))) {
        foot.push(Content::Note(key("objects-choose")));
    }
    Content::Parts {
        head,
        items: rows,
        foot,
        ends: Ends::Facts,
    }
}

/// The facts of a form about the layers: those it is placed on, and those of the forms inside it.
fn object_layers(node: &ifpdf_view_qc::layout::Node, listed: &[info::LayerData]) -> Vec<Content> {
    use ifpdf_view_qc::layout::{layers_inside, layers_on};
    let on = layer_names(layers_on(node, listed), listed);
    let inside = layer_names(layers_inside(node, listed), listed);
    let on = on.map(|on| whole_value("panel-view-layers", on));
    let inside = inside.map(|inside| {
        let tip = key("objects-layers-inside-tip");
        tipped_value(key("objects-layers-inside"), inside, tip)
    });
    on.into_iter().chain(inside).collect()
}

/// How many of the forms inside `node` the layers shown hide, where it is not hidden itself: a closed copy
/// has no rows inside it that could be dimmed.
fn hidden_inside(
    node: &ifpdf_view_qc::layout::Node,
    hides: &dyn Fn(&ifpdf_view_qc::layout::Node) -> bool,
) -> Option<Content> {
    fn walk(
        nodes: &[ifpdf_view_qc::layout::Node],
        hides: &dyn Fn(&ifpdf_view_qc::layout::Node) -> bool,
    ) -> (usize, usize) {
        nodes.iter().fold((0, 0), |(hidden, all), node| {
            let (below, many) = walk(&node.children, hides);
            (hidden + below + usize::from(hides(node)), all + many + 1)
        })
    }
    let (hidden, all) = if hides(node) {
        (0, 0)
    } else {
        walk(&node.children, hides)
    };
    (hidden > 0).then(|| {
        let tip = key("objects-hidden-inside-tip");
        tipped_value(key("objects-hidden-inside"), one_of(hidden, all), tip)
    })
}

/// "3 of 28".
fn one_of(n: usize, of: usize) -> Text {
    message(
        "objects-copy",
        vec![("n", n.to_string()), ("of", of.to_string())],
    )
}

/// The names of the layers `on`, joined; none for none.
fn layer_names(
    on: Vec<ifpdf_view_qc::layout::OnLayer>,
    listed: &[info::LayerData],
) -> Option<Text> {
    let named = |on: &ifpdf_view_qc::layout::OnLayer| {
        let layer = listed.iter().find(|layer| layer.id == on.layer);
        let name = layer.and_then(|layer| layer.name.clone());
        let name = name.unwrap_or_else(|| format!("{} {}", on.layer[0], on.layer[1]));
        match on.condition {
            true => message("objects-by-condition", vec![("layer", name)]),
            false => plain(name),
        }
    };
    let mut words = Vec::new();
    for on in &on {
        if !words.is_empty() {
            words.push(plain(", "));
        }
        words.push(named(on));
    }
    (!words.is_empty()).then_some(Text::Join(words))
}

/// The place of a copy in its repeat: "5 of 9, row 2".
fn copy_place((repeat, place): (&ifpdf_view_qc::layout::Repeat, usize)) -> Content {
    let set = repeat.sets.first();
    let mut words = vec![one_of(place + 1, set.map_or(0, |set| set.copies.len()))];
    // Row by row only in a full lattice, the one that has a step.
    let across = set
        .filter(|set| set.step.iter().any(Option::is_some))
        .and(repeat.across);
    if let Some(row) = across.and_then(|across| place.checked_div(across as usize)) {
        let n = (row + 1).to_string();
        words.extend([plain(", "), message("imposition-row", vec![("n", n)])]);
    }
    value_of("imposition-copy", Text::Join(words))
}

/// The name of one of the things laid on a grid: what its copies share, else the first copy's.
fn repeat_name(forms: &PageForms, set: &ifpdf_view_qc::layout::Copies) -> Text {
    let node = set.copies.first().and_then(|first| forms.node(*first));
    let content = (node.and_then(|node| node.properties.as_ref()))
        .and_then(|properties| properties.content_name.as_ref());
    match (content, node) {
        (Some(content), _) => plain(content.clone()),
        (None, Some(node)) => object_name(node),
        (None, None) => key("objects-form"),
    }
}

/// The facts of a repeat: its name, its grid and copies; the step; the gaps and the size of a copy, those
/// of each of the things that lie over each other where they differ; the layers of them all.
fn repeat_facts(
    forms: &PageForms,
    repeat: &ifpdf_view_qc::layout::Repeat,
    unit: units::Units,
    listed: &[info::LayerData],
) -> Vec<Content> {
    use ifpdf_view_qc::layout::{Copies, OnLayer, Spread, layers_inside, layers_on};
    const AXES: [&str; 2] = ["imposition-across", "imposition-down"];
    // Two numbers that are one in the file but for their rounding.
    let near = |a: f64, b: f64| {
        Spread {
            least: a.min(b),
            greatest: a.max(b),
        }
        .even()
        .is_some()
    };
    let Some(first) = repeat.sets.first() else {
        return Vec::new();
    };
    let mut facts = vec![whole_value("objects-name", repeat_name(forms, first))];
    if let Some((across, down)) = repeat.across.zip(repeat.down) {
        facts.push(tipped_value(
            key("imposition-grid"),
            plain(format!("{across} × {down}")),
            key("imposition-grid-tip"),
        ));
    }
    let copies = plain(first.copies.len().to_string());
    facts.push(value_of("imposition-copies", copies));

    let long = |spread: Spread| match spread.even() {
        Some(even) => {
            let v = vec![("v", units::length(even, unit))];
            units::in_unit("objects-length", unit, v)
        }
        None => {
            let ends = vec![
                ("least", units::length(spread.least, unit)),
                ("greatest", units::length(spread.greatest, unit)),
            ];
            units::in_unit("imposition-range", unit, ends)
        }
    };
    let along = |label: &str, axis: &str| Text::Join(vec![key(label), plain(" "), key(axis)]);
    for (axis, step) in AXES.into_iter().zip(first.step) {
        facts.extend(step.map(|step| Content::Value {
            label: along("imposition-step", axis),
            value: long(step),
        }));
    }

    // Of things whose numbers differ each with its name.
    let each = |same: bool| match same {
        true => vec![(first, None)],
        false => (repeat.sets.iter())
            .map(|set| (set, Some(repeat_name(forms, set))))
            .collect::<Vec<(&Copies, Option<Text>)>>(),
    };
    let said = |name: Option<Text>, value: Text| match name {
        Some(name) => Text::Join(vec![name, plain(": "), value]),
        None => value,
    };
    for (at, axis) in AXES.into_iter().enumerate() {
        let gap = |set: &Copies| set.gap.get(at).copied().flatten();
        let same = repeat.sets.iter().all(|set| match (gap(set), gap(first)) {
            (Some(a), Some(b)) => near(a.least, b.least) && near(a.greatest, b.greatest),
            (a, b) => a == b,
        });
        for (set, name) in each(same) {
            let Some(gap) = gap(set) else { continue };
            let over = gap.greatest < 0.0 && !near(gap.greatest, 0.0);
            let (label, gap) = match over {
                true => {
                    let (least, greatest) = (-gap.greatest, -gap.least);
                    ("imposition-overlap", Spread { least, greatest })
                }
                // Boxes that touch but for the rounding do not overlap.
                false if near(gap.least, 0.0) => ("imposition-gap", Spread { least: 0.0, ..gap }),
                false => ("imposition-gap", gap),
            };
            let value = said(name, long(gap));
            facts.push(tipped_value(
                along(label, axis),
                value,
                key("imposition-gap-tip"),
            ));
        }
    }
    let same =
        (repeat.sets.iter()).all(|set| set.size.iter().zip(&first.size).all(|(a, b)| near(*a, *b)));
    for (set, name) in each(same) {
        let [w, h] = set.size;
        let size = units::size(w, h, unit);
        facts.push(match name {
            None => value_of("imposition-size", size),
            name => whole_value("imposition-size", said(name, size)),
        });
    }

    let mut on: Vec<OnLayer> = Vec::new();
    let nodes = (repeat.sets.iter().flat_map(|set| &set.copies)).filter_map(|of| forms.node(*of));
    for node in nodes {
        for layer in [layers_on(node, listed), layers_inside(node, listed)].concat() {
            if !on.contains(&layer) {
                on.push(layer);
            }
        }
    }
    facts.extend(layer_names(on, listed).map(|on| whole_value("imposition-layers", on)));
    facts
}

/// An Objects command's invocation with its settings.
fn objects_run(id: &str, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

/// The rows of the forms of a page in the tree of Objects.
struct FormRows<'a> {
    of: &'a PageForms,
    /// The nodes whose fold differs from its start.
    toggled: Option<&'a HashSet<NodeKey>>,
    /// The repeats unfolded.
    unfolded: Option<&'a HashSet<NodeKey>>,
    /// The row chosen, as the view shown has it.
    selected: Option<Picked>,
    unit: units::Units,
    /// Whether the layers shown hide a form: its row is dimmed, its tooltip saying so.
    ///
    hides: &'a dyn Fn(&ifpdf_view_qc::layout::Node) -> bool,
    /// The forms are another page's, whose rows only hold their places.
    late: bool,
}

impl FormRows<'_> {
    /// How many forms stand under a row; none for no form, and while the page's are read.
    fn count(&self, forms: usize) -> Option<Text> {
        (forms > 0 && !self.late).then(|| plain(forms.to_string()))
    }

    /// Walks the rows of the forms of the top level at `indexes`, as [`FormRows::rows`]. Those before the
    /// next row asked that have nothing in them are counted and not looked at: a page has tens of
    /// thousands, and the list is walked at each move of the pointer.
    fn listed(&self, indexes: &[usize], under: (Option<u32>, u32), walked: &mut Walked) {
        let mut at = 0;
        while let Some(left) = indexes.get(at..).filter(|left| !left.is_empty()) {
            let bare = left.iter().take(walked.idle());
            let bare = bare.take_while(|index| self.of.bare(**index)).count();
            walked.pass(bare);
            at += bare;
            let node = (indexes.get(at)).and_then(|index| self.of.layout.roots.get(*index));
            if let Some(node) = node {
                self.form(node, (at, indexes.len()), under, walked);
            }
            at += 1;
        }
    }

    /// Walks the rows of `nodes`, the children of the row `parent` (none: the top list), `depth` in, and
    /// makes those asked; a folded node's children left out.
    fn rows(
        &self,
        nodes: &[ifpdf_view_qc::layout::Node],
        under: (Option<u32>, u32),
        walked: &mut Walked,
    ) {
        for (index, node) in nodes.iter().enumerate() {
            self.form(node, (index, nodes.len()), under, walked);
        }
    }

    /// The row of `node`, the one at `index` of `many`, and those under it.
    fn form(
        &self,
        node: &ifpdf_view_qc::layout::Node,
        (index, many): (usize, usize),
        (parent, depth): (Option<u32>, u32),
        walked: &mut Walked,
    ) {
        let of = (node.form, node.placement);
        let slot = walked.next(RowOf::Form(of));
        // Nothing stands under a closed copy. Of a form with nothing in it only its row tells of that.
        let closed = (slot.asked() || !node.children.is_empty())
            .then(|| self.of.closed(node))
            .flatten();
        let opens = closed.is_none() && !node.children.is_empty();
        let folded = opens.then(|| folded(self.toggled, node));
        if slot.asked() && !self.late {
            let tree = TreeItem {
                level: depth + 1,
                expanded: folded.map(|folded| !folded),
                parent,
            };
            let summary = match closed {
                Some(place) => one_of(place.at + 1, place.of),
                None => object_summary(node, (index, many), self.unit),
            };
            let of = Picked {
                key: of,
                repeat: false,
            };
            let dimmed = (self.hides)(node);
            walked.put(slot, self.row(of, object_name(node), tree, summary, dimmed));
        }
        if folded == Some(false) {
            let under = (Some(slot.index), depth + 1);
            self.rows(&node.children, under, walked);
        }
    }

    /// Walks the repeats of Imposition in the copy of another, by the indexes of both, or in none: under
    /// each its copies, folded at the start, and under a copy the repeats in it.
    fn repeats(
        &self,
        copy: Option<(usize, usize)>,
        (parent, depth): (Option<u32>, u32),
        walked: &mut Walked,
    ) {
        for (at, repeat) in self.of.repeats_in(copy) {
            let Some((set, first)) =
                (repeat.sets.first()).and_then(|set| Some((set, *set.copies.first()?)))
            else {
                continue;
            };
            let open = self.unfolded.is_some_and(|of| of.contains(&first));
            let slot = walked.next(RowOf::Repeat(first));
            if slot.asked() {
                let tree = TreeItem {
                    level: depth + 1,
                    expanded: Some(open),
                    parent,
                };
                let of = Picked {
                    key: first,
                    repeat: true,
                };
                let grid = repeat.across.zip(repeat.down);
                let summary = grid_summary(grid, set.copies.len());
                let mut all = repeat.sets.iter().flat_map(|set| &set.copies);
                let dimmed = all.all(|of| self.of.node(*of).is_none_or(|node| (self.hides)(node)));
                let name = repeat_name(self.of, set);
                walked.put(slot, self.row(of, name, tree, summary, dimmed));
            }
            let copies = set.copies.iter().enumerate().filter(|_| open);
            let parent = Some(slot.index);
            for (place, of) in copies {
                let inside = !self.of.repeats_in(Some((at, place))).is_empty();
                let node = self.of.node(*of).filter(|_| inside);
                let folded = node.map(|node| folded(self.toggled, node));
                let slot = walked.next(RowOf::Form(*of));
                if slot.asked()
                    && let Some(node) = self.of.node(*of)
                {
                    let tree = TreeItem {
                        level: depth + 2,
                        expanded: folded.map(|folded| !folded),
                        parent,
                    };
                    let summary = one_of(place + 1, set.copies.len());
                    let dimmed = (self.hides)(node);
                    let of = Picked {
                        key: *of,
                        repeat: false,
                    };
                    walked.put(slot, self.row(of, object_name(node), tree, summary, dimmed));
                }
                if folded == Some(false) {
                    self.repeats(Some((at, place)), (Some(slot.index), depth + 2), walked);
                }
            }
        }
    }

    /// The row of `of`, named `title`.
    fn row(&self, of: Picked, title: Text, tree: TreeItem, summary: Text, dimmed: bool) -> Content {
        object_row(
            of,
            title,
            tree,
            summary,
            (self.selected == Some(of), dimmed),
        )
    }
}

/// A row in the tree of Objects: that of a form, or of a repeat.
fn object_row(
    of: Picked,
    title: Text,
    tree: TreeItem,
    summary: Text,
    (selected, dimmed): (bool, bool),
) -> Content {
    use crate::session::objects::{OBJECTS_FOLD, OBJECTS_HIGHLIGHT, OBJECTS_SELECT};
    let (form, placement) = of.key;
    let of = match of.repeat {
        true => json!({ "form": form, "placement": placement, "repeat": true }),
        false => json!({ "form": form, "placement": placement }),
    };
    let folded = tree.expanded.map(|expanded| !expanded);
    let fold = Content::Fold {
        depth: tree.level.saturating_sub(1),
        folded,
        run: folded.map(|folded| {
            let mut settings = of.clone();
            if let Some(settings) = settings.as_object_mut() {
                settings.insert("folded".to_string(), json!(!folded));
            }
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
        items: vec![fold, Content::Label(title), cell(summary)],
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
        return grid_summary(grid.across.zip(grid.down), grid.copies as usize);
    }
    if node.kind == ifpdf_view_qc::layout::Kind::Copy {
        let (index, of) = place;
        return one_of(index + 1, of);
    }
    let [w, h] = node.size();
    units::size(w, h, unit)
}

/// "4 × 7, 28 copies", or "28 copies" without its columns and rows.
fn grid_summary(grid: Option<(u32, u32)>, copies: usize) -> Text {
    let copies = copies.to_string();
    match grid {
        Some((across, down)) => message(
            "objects-grid",
            vec![
                ("across", across.to_string()),
                ("down", down.to_string()),
                ("number", copies),
            ],
        ),
        None => message("objects-copies", vec![("number", copies)]),
    }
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
    if let Some(device) = view.device() {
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
    tipped(Text::Join(vec![label, plain(VALUE_GAP), value]), tip)
}

/// A line elided at its end, with a tooltip.
fn tipped(line: Text, tip: Text) -> Content {
    Content::Row {
        items: vec![Content::Label(line)],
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
        rows.push(ViewKind::Thumbnails(pages).into());
    }
    Content::List(rows)
}

/// The frame's order of View's own panels, whichever extension registers each: a built-in
/// extension registers after the core, its panels keep their places ([`Registrar::panel`]).
pub(crate) const ORDER: [&str; 14] = [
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
    // What only one of two files compared has, by the inks shown.
    crate::session::differences::DIFFERENCES,
    LAYERS,
];

/// The drawers of [`ORDER`] that have nothing to show in a file of the kind of `document`, by the
/// kind and never by what the file holds: the page of a drawing of lines has no forms and no
/// comments, and pages an extension draws have no fonts either.
pub(crate) fn nothing_in(document: &Document) -> &'static [&'static str] {
    if document.format().is_some() {
        &[OBJECTS, FONTS, ifpdf_view_browse::COMMENTS]
    } else if document.made().is_some_and(|made| made.lines) {
        &[OBJECTS, ifpdf_view_browse::COMMENTS]
    } else {
        &[]
    }
}

/// Registers the core's panels, drawers, then sections, each at its place of [`ORDER`]; the
/// Document, Fonts and Navigator ones are the built-in extensions'.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    crate::session::objects::register(r)?;
    register_log(r)?;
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
            spec: || PanelSpec::side(LAYERS).when(PanelContext::Drawing),
            content: layers,
        },
    ];
    for panel in panels {
        r.panel(Box::new(panel))?;
    }
    r.panel(Box::new(crate::session::differences::Section))?;
    r.panel(Box::new(TimingPanel::default()))?;
    r.panel(crate::session::debug::panel())?;
    r.panel(crate::session::quality::panel())
}

/// Registers the commands of the log.
pub(crate) fn register_log(r: &mut Registrar) -> Result<(), Error> {
    r.command(crate::timing::SaveLog)?;
    r.command(crate::timing::KeepLogs)?;
    r.command(crate::timing::ShowLog)?;
    r.command(crate::timing::Report)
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
    /// The same of a kind of View's own.
    fn walk_own(texts: &crate::Texts, own: &crate::Own, pad: &str, out: &mut Vec<String>) {
        match ViewKind::of(own).expect("a kind of View's") {
            ViewKind::Thumbnails(pages) => out.extend((1..=pages.shapes.0.len()).map(|page| {
                let label = message("panel-pages-page", vec![("n", page.to_string())]);
                format!("{pad}[{}]", text(texts, &label))
            })),
            ViewKind::Navigator(page) => out.push(format!("{pad}[page] {:?}", page.sides)),
            ViewKind::ZoomRow { text: zoom, .. } => {
                out.push(format!("{pad}- + {}", text(texts, zoom)));
            }
            ViewKind::Canvas(p) => out.push(format!("{pad}[canvas {}]", p.id)),
            ViewKind::SubstrateRow { label, .. } => {
                out.push(format!("{pad}#- {}", text(texts, label)));
            }
            ViewKind::Meter { text: shown, area } => match area {
                Some(area) => out.push(format!(
                    "{pad}| {} {}",
                    text(texts, area),
                    text(texts, shown)
                )),
                None => out.push(format!("{pad}| {}", text(texts, shown))),
            },
            ViewKind::Ruler {
                length, caption, ..
            } => {
                out.push(format!("{pad}|-{length:.2}-| {}", text(texts, caption)));
            }
            ViewKind::Braille { label, cells } => {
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
            ViewKind::Places {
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
            ViewKind::KindMark { tooltip, .. } => {
                out.push(format!("{pad}~ {}", text(texts, tooltip)));
            }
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
            Content::TwoLines { name, more } => {
                let more = more.iter().map(|more| format!(" / {}", text(texts, more)));
                out.push(format!(
                    "{pad}{}{}",
                    text(texts, name),
                    more.collect::<String>()
                ));
            }
            Content::Controls(controls) => {
                let shown = controls.iter().map(|control| match control {
                    crate::Control::Pick {
                        label,
                        options,
                        chosen,
                    } => {
                        let chosen = options.get(*chosen).map(|one| text(texts, &one.name));
                        format!("{}: ({})", text(texts, label), chosen.unwrap_or_default())
                    }
                    crate::Control::Number {
                        label, value, unit, ..
                    } => {
                        let value = match value {
                            crate::NumberShown::Number(number) => number.to_string(),
                            crate::NumberShown::Text(text) => text.clone(),
                        };
                        format!("{} [{value}] {}", text(texts, label), text(texts, unit))
                    }
                    crate::Control::Words { label, value, .. } => {
                        format!("{} [{}]", text(texts, label), text(texts, value))
                    }
                });
                out.push(format!("{pad}{}", Vec::from_iter(shown).join(" | ")));
            }
            Content::Button { label, .. } | Content::MainButton { label, .. } => {
                out.push(format!("{pad}[{}]", text(texts, label)));
            }
            Content::Tool { label, on, .. } => {
                let pressed = if *on { "(*)" } else { "( )" };
                out.push(format!("{pad}{pressed} {}", text(texts, label)));
            }
            Content::Parts {
                head, items, foot, ..
            } => {
                for item in [head, items, foot].into_iter().flatten() {
                    walk(texts, item, indent, out);
                }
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
            Content::Cells { texts: cells, .. } => {
                let cells: Vec<String> = cells.iter().map(|cell| text(texts, cell)).collect();
                out.push(format!("{pad}| {}", cells.join(" ")));
            }
            Content::Rule => out.push(format!("{pad}----")),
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
            Content::Under { text, .. } => walk(texts, text, indent, out),
            Content::Own(own) => walk_own(texts, own, &pad, out),
            Content::Note(note) | Content::Whole(note) => {
                out.push(format!("{pad}{}", text(texts, note)));
            }
            Content::Warning(note) => out.push(format!("{pad}! {}", text(texts, note))),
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
