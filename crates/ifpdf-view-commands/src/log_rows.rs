





use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::texts::{Language, TextKey, Texts};
use crate::timing::{Event, Timing, Value};

/// The least time between two reads.
pub const EVERY: Duration = Duration::from_millis(250);

/// A row's kind: the chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Actions,
    Engine,
    Compositing,
    Tiles,
    Frames,
    Memory,
    Input,
}

impl Kind {
    /// The chips in the bar's order.
    pub const ALL: [Kind; 7] = [
        Kind::Actions,
        Kind::Engine,
        Kind::Compositing,
        Kind::Tiles,
        Kind::Frames,
        Kind::Memory,
        Kind::Input,
    ];

    /// Its id in the texts' keys (`log-kinds-<id>`, `log-kind-<id>`).
    pub fn id(self) -> &'static str {
        match self {
            Kind::Actions => "actions",
            Kind::Engine => "engine",
            Kind::Compositing => "compositing",
            Kind::Tiles => "tiles",
            Kind::Frames => "frames",
            Kind::Memory => "memory",
            Kind::Input => "input",
        }
    }

    /// Its bit in the chips' mask.
    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Whose rows the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The front document window, followed as the focus moves.
    This,
    /// Every window.
    All,
    /// A named document window, by its `w`.
    Window(u64),
}

/// What a row shows of its event: a `poll` with `resident_mib` gives a second row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Plain,
    Memory,
}

/// A row: its event and the lines that complete it, numbers and keys only.
#[derive(Clone, Debug)]
pub struct Row {
    /// The number of its event in the log (the ring's count).
    n: u64,
    kind: Kind,
    w: Option<u64>,
    event: Arc<Event>,
    shape: Shape,
    /// The later line that completes it in place: an action's `view`, a job's `job.end`.
    end: Option<Arc<Event>>,
    /// The milestones of its action at its `t` after the first.
    more: Vec<Arc<Event>>,
    /// An `action.end`'s action's `t`, while its row was held.
    began: Option<f64>,
}

/// A row's texts, formatted for drawing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowText {
    pub time: String,
    pub kind: String,
    pub what: String,
    pub lasts: String,
    pub details: String,
    /// A row of the Actions kind: drawn on a highlight.
    pub action: bool,
    /// A lasts over 1 s: drawn in orange.
    pub slow: bool,
}

impl Row {
    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn w(&self) -> Option<u64> {
        self.w
    }

    pub fn t(&self) -> f64 {
        self.event.t
    }

    /// The row's lasts in ms; `None` for none, `Some(None)` while it has not ended ("…").
    fn lasts(&self) -> Option<Option<f64>> {
        let event = &*self.event;
        match (event.name, self.shape) {
            (_, Shape::Memory) => None,
            // An ended job whose end has no `job_ms` (a stopped one's) shows none, not "…": the part
            // whose field is absent is left out.
            ("job", _) => match &self.end {
                Some(end) => end.ms("job_ms").map(Some),
                None => Some(None),
            },
            ("job.end", _) => event.ms("job_ms").map(Some),
            ("milestone", _) => event.ms("ms").map(Some),
            ("action.end", _) => self.began.map(|began| Some(event.t - began)),
            ("document", _) => event.ms("hash_ms").map(Some),
            ("need", _) => event.ms("blocked_ms").map(Some),
            ("frame", _) => event.ms("frame_ms").map(Some),
            ("refresh" | "poll", _) => event.ms("ms").map(Some),
            ("pointer", _) => event.ms("handler_ms").map(Some),
            _ => None,
        }
    }

    /// The row's texts in `language`; a key the language's table lacks is added to `missing`
    /// (and shown by English, else by its id).
    pub fn text(&self, texts: &Texts, language: &Language, missing: &mut Vec<String>) -> RowText {
        let mut r = Render {
            texts,
            language,
            missing,
        };
        let lasts = self.lasts();
        RowText {
            time: r.number(self.event.t / 1000.0, 3),
            kind: r.get(&format!("log-kind-{}", self.kind.id()), &[]),
            what: self.what(&mut r),
            lasts: match lasts {
                Some(Some(ms)) => r.duration(ms),
                Some(None) => "…".to_string(),
                None => String::new(),
            },
            details: self.details(&mut r).join(" · "),
            action: self.kind == Kind::Actions,
            slow: matches!(lasts, Some(Some(ms)) if ms > 1000.0),
        }
    }

    fn what(&self, r: &mut Render<'_>) -> String {
        let event = &*self.event;
        let int = |key: &str| event.int(key).map_or(String::new(), |v| v.to_string());
        let text = |key: &str| event.text(key).unwrap_or_default().to_string();
        if self.shape == Shape::Memory {
            let mb = event
                .ms("resident_mib")
                .or(event.int("resident_mib").map(|v| v as f64));
            return r.get("log-row-memory", &[("mb", r.number(mb.unwrap_or(0.0), 1))]);
        }
        match event.name {
            "log" => r.get(
                "log-row-log",
                &[("cores", int("cores")), ("budget", int("budget"))],
            ),
            "threads" => r.get("log-row-threads", &[("interface", text("interface"))]),
            "window" if event.text("state") == Some("open") => r.get("log-row-window-open", &[]),
            "window" => r.get("log-row-window-closed", &[]),
            "action" | "area" => {
                let title = match event.text("command") {
                    Some(command) => r.get(&format!("command-{}", command.replace('.', "-")), &[]),
                    None => r.get("log-row-area", &[]),
                };
                match &self.end {
                    Some(view) => {
                        let zoom = view.ms("zoom").unwrap_or(0.0);
                        let page = view.int("page").map_or(String::new(), |v| v.to_string());
                        let zoom = r.trimmed(zoom, 1);
                        r.get(
                            "log-row-action",
                            &[("command", title), ("zoom", zoom), ("page", page)],
                        )
                    }
                    None => title,
                }
            }
            "milestone" => {
                let mut names = Vec::new();
                for line in std::iter::once(&self.event).chain(&self.more) {
                    let name = line.text("name").unwrap_or_default();
                    // A `sharp` with no `k` (an action that only composites) without "(k )".
                    let key = match (name, line.int("k")) {
                        ("sharp", None) => "log-milestone-sharp-plain".to_string(),
                        _ => format!("log-milestone-{name}"),
                    };
                    let k = line.int("k").map_or(String::new(), |v| v.to_string());
                    names.push(r.get(&key, &[("k", k)]));
                }
                names.join(" · ")
            }
            "action.end" => {
                let outcome = event.text("outcome").unwrap_or_default();
                match outcome {
                    "done" | "overtaken" | "stopped" | "refused" | "closed" => {
                        r.get(&format!("log-end-{outcome}"), &[("by", int("by"))])
                    }
                    other => other.to_string(),
                }
            }
            "refused" => r.get("log-row-refused", &[("code", text("code"))]),
            // A sending's end, one message for each outcome.
            name @ ("report.end" | "report.pdf.end") => {
                let what = if name == "report.end" {
                    "report"
                } else {
                    "pdf"
                };
                r.get(
                    &format!("log-row-{what}-{}", text("outcome")),
                    &[
                        ("number", int("number")),
                        ("status", int("status")),
                        ("error", text("error")),
                        ("reason", text("reason")),
                        ("code", text("code")),
                    ],
                )
            }
            // The wait's end by its cause, one message each, as `action.end`'s.
            "prepared" => match event.text("cause").unwrap_or_default() {
                cause @ ("done" | "capped" | "user" | "closed") => {
                    r.get(&format!("log-row-prepared-{cause}"), &[])
                }
                other => other.to_string(),
            },
            "document" if event.get("code").is_some() => {
                r.get("log-part-failed", &[("code", text("code"))])
            }
            "document" => r.get("log-row-document", &[("pages", int("pages"))]),
            "job" | "job.end" => self.job_what(r),
            "need" => r.get("log-row-need", &[("why", text("why")), ("ppi", int("ppi"))]),
            "placed" => r.get(
                "log-row-placed",
                &[
                    ("pictures", int("pictures")),
                    ("cells", count(event, "cells")),
                    ("k", int("k")),
                ],
            ),
            "frame" => r.get("log-row-frame", &[]),
            "refresh" => r.get("log-row-refresh", &[]),
            "poll" => r.get("log-row-poll", &[]),
            "pressure" => r.get("log-row-pressure", &[("level", text("level"))]),
            "pointer" => r.get(&format!("log-pointer-{}", text("kind")), &[]),
            "dropped" => r.get("log-row-dropped", &[("lines", int("lines"))]),
            // In the Debug drawer's words.
            "renderer" => {
                let by = match event.text("renderer").unwrap_or_default() {
                    by @ ("card" | "processor" | "window") => {
                        r.get(&format!("debug-drawn-{by}"), &[])
                    }
                    other => other.to_string(),
                };
                r.get("log-row-renderer", &[("by", by)])
            }
            other => other.to_string(),
        }
    }

    /// A job's what: its kind's text; a `job.end` whose `job` is gone shows its kind's id.
    fn job_what(&self, r: &mut Render<'_>) -> String {
        let event = &*self.event;
        let kind = event.text("kind").unwrap_or_default();
        match kind {
            "plates" | "ground" if event.name == "job" => {
                let pass = event.text("pass").unwrap_or("ground");
                let k = event.int("max_k").map_or(String::new(), |v| v.to_string());
                let pass = r.get(&format!("log-pass-{pass}"), &[("k", k)]);
                let ppi = event.int("ppi").map_or(String::new(), |v| v.to_string());
                r.get(
                    "log-row-plates",
                    &[
                        ("ppi", ppi),
                        ("pass", pass),
                        ("cells", count(event, "cells")),
                    ],
                )
            }
            "composite" if event.name == "job" => {
                r.get("log-row-composite", &[("tiles", count(event, "tiles"))])
            }
            // An end whose `job` line is gone: what the job was asked is not known.
            "plates" | "ground" | "composite" => r.get(&format!("log-row-ended-{kind}"), &[]),
            "opening" | "reload" | "info" | "walk" | "host" | "meter" | "original" | "apply"
            | "around" | "prepare" | "deeper" | "map" | "search" | "coverage" | "differences"
            | "codes" | "die" | "geometry" | "widths" | "letters" | "catch" | "objects"
            | "memberships" | "thumbnail" | "comments" | "comment-layers" => {
                r.get(&format!("log-row-{kind}"), &[])
            }
            // `log-row-frame` is a drawn frame's.
            "frame" => r.get("log-row-barcodes", &[]),

            other => other.to_string(),
        }
    }

    fn details(&self, r: &mut Render<'_>) -> Vec<String> {
        let event = &*self.event;
        let mut parts = Vec::new();
        if self.shape == Shape::Memory {
            let cache = |key| field(event, "cache", key);
            if let (Some(tiles), Some(bytes)) = (cache("tiles"), cache("bytes")) {
                let mb = r.mb(bytes);
                parts.push(r.get(
                    "log-part-tiles",
                    &[("tiles", tiles.to_string()), ("mb", mb)],
                ));
            }
            if let Some(held) = event.int("kept_held") {
                let mb = r.mb(held);
                parts.push(r.get("log-part-stores", &[("mb", mb)]));
            }

            let pictures = ["picture_bytes", "composite_bytes", "window_bytes"];
            let pictures = pictures.map(|key| event.int(key));
            if pictures.iter().any(Option::is_some) {
                let mb = r.mb(pictures.into_iter().flatten().sum());
                parts.push(r.get("log-part-pictures", &[("mb", mb)]));
            }
            return parts;
        }
        match event.name {
            "threads" => {
                if let Some(Value::Codes(classes)) = event.get("workers") {
                    let mut counted: Vec<(&str, usize)> = Vec::new();
                    for class in classes {
                        match counted.iter_mut().find(|(known, _)| known == class) {
                            Some((_, count)) => *count += 1,
                            None => counted.push((class, 1)),
                        }
                    }
                    let counted = counted.iter().map(|(class, n)| format!("{n} × {class}"));
                    parts.push(counted.collect::<Vec<_>>().join(", "));
                }
            }
            "action" | "area" => {
                parts.push(r.get("log-row-started", &[]));
                // The modes the action ran with, from its `view` line.
                if let Some(view) = self.end.as_deref()
                    && let Some(smooth) = view.int("smooth")
                    && let Some(piece) = view.get("piece")
                {
                    let smooth = match smooth {
                        1 => r.get("menu-smoothing-off", &[]),
                        2 => r.get("menu-smoothing-2x2", &[]),
                        _ => r.get("menu-smoothing-4x4", &[]),
                    };
                    let piece = match piece {
                        Value::Code("auto") => r.get("log-part-auto", &[]),
                        _ => view.int("piece").unwrap_or(0).to_string(),
                    };
                    parts.push(r.get("log-part-modes", &[("smooth", smooth), ("piece", piece)]));
                }
            }
            "action.end" => {
                if let Some(calls) = event.int("calls") {
                    parts.push(r.get("log-part-calls", &[("calls", calls.to_string())]));
                }
                push_time(r, &mut parts, event, "engine_ms", "log-part-engine");
                if let Some(frames) = event.int("frames") {
                    parts.push(r.get("log-part-frames", &[("frames", frames.to_string())]));
                }
                push_time(r, &mut parts, event, "log_ms", "log-part-log");
            }
            "document" => {
                if let Some(bytes) = event.int("bytes") {
                    let mb = r.mb(bytes);
                    parts.push(r.get("log-part-size", &[("mb", mb)]));
                }
            }
            "job" | "job.end" => {
                let end = if event.name == "job.end" {
                    Some(event)
                } else {
                    self.end.as_deref()
                };
                if let Some(end) = end {
                    let engine = matches!(
                        end.text("kind"),
                        Some(
                            "plates"
                                | "ground"
                                | "opening"
                                | "info"
                                | "meter"
                                | "search"
                                | "coverage"
                                | "differences"
                        )
                    );
                    parts.extend(job_parts(r, end, engine));
                    if let (Some(inks), Some(layers)) = (end.int("inks"), end.int("layers")) {
                        let args = [("inks", inks.to_string()), ("layers", layers.to_string())];
                        parts.push(r.get("log-part-counts", &args));
                    }
                }
            }
            "need" => {
                if let Some(k) = event.int("max_k") {
                    parts.push(r.get("log-part-k", &[("k", k.to_string())]));
                }
                // The side the call rule chose, or the whole need.
                match (event.text("mark"), event.int("mark")) {
                    (Some("whole"), _) => parts.push(r.get("log-part-whole", &[])),
                    (_, Some(side)) => {
                        parts.push(r.get("log-part-side", &[("side", side.to_string())]));
                    }
                    _ => {}
                }
                if let Some(blocked) = event.text("blocked") {
                    parts.push(r.get("log-part-blocked", &[("blocked", blocked.to_string())]));
                }
            }
            "frame" => {
                push_time(r, &mut parts, event, "paint_ms", "log-part-paint");
                if let Some(pieces) = event.int("pieces") {
                    let fresh = event.int("fresh").unwrap_or(0);
                    let mb = r.mb(event.int("fresh_bytes").unwrap_or(0));
                    parts.push(r.get(
                        "log-part-pieces",
                        &[
                            ("pieces", pieces.to_string()),
                            ("fresh", fresh.to_string()),
                            ("mb", mb),
                        ],
                    ));
                }
                if let Some(Value::Ints(size)) = event.get("atlas")
                    && let [width, height] = size[..]
                {
                    let int = |key: &str| event.int(key).unwrap_or(0).to_string();
                    parts.push(r.get(
                        "log-part-atlas",
                        &[
                            ("width", width.to_string()),
                            ("height", height.to_string()),
                            ("uploads", int("uploads")),
                            ("evicted", int("evicted")),
                        ],
                    ));
                }
            }
            "refresh" => {
                push_time(r, &mut parts, event, "shown_ms", "log-part-shown");
                if let Some(cut) = event.int("cut") {
                    let mb = r.mb(event.int("cut_bytes").unwrap_or(0));
                    parts.push(r.get("log-part-cut", &[("pieces", cut.to_string()), ("mb", mb)]));
                }
            }
            "poll" => {
                if let Some(apply) = event.ms("apply_ms") {
                    let stage = |r: &mut Render<'_>, key| r.duration(event.ms(key).unwrap_or(0.0));
                    let apply = r.duration(apply);
                    let schedule = stage(r, "schedule_ms");
                    let image = stage(r, "image_ms");
                    parts.push(r.get(
                        "log-part-stages",
                        &[("apply", apply), ("schedule", schedule), ("image", image)],
                    ));
                }
                if let Some(bytes) = event.int("placed_bytes") {
                    let mb = r.mb(bytes);
                    parts.push(r.get("log-part-placed", &[("mb", mb)]));
                }
            }
            "pointer" => {
                push_time(r, &mut parts, event, "woke_ms", "log-part-woke");
                if let Some(moves) = event.int("moves") {
                    parts.push(r.get("log-part-moves", &[("moves", moves.to_string())]));
                }
            }
            // A failed upload that Send can resume; one that is over says nothing more.
            "report.pdf.end" => {
                if matches!(event.get("given_up"), Some(Value::Bool(false))) {
                    parts.push(r.get("log-part-resumable", &[]));
                }
            }
            "renderer" => {
                let why = event.text("why").unwrap_or_default();
                let code = match event.int("os_error") {
                    Some(number) => format!("{why} ({number})"),
                    None => why.to_string(),
                };
                parts.push(r.get("log-part-failed", &[("code", code)]));
            }
            _ => {}
        }
        parts
    }
}

/// A duration field's part, when the event has it.
fn push_time(r: &mut Render<'_>, parts: &mut Vec<String>, of: &Event, key: &str, text: &str) {
    if let Some(ms) = of.ms(key) {
        let time = r.duration(ms);
        parts.push(r.get(text, &[("time", time)]));
    }
}

/// A job's details from its `job.end`: its outcome unless finished, threads, then the
/// engine's (engine, queued, found, kept) or the compositing's (queued).
fn job_parts(r: &mut Render<'_>, end: &Event, engine: bool) -> Vec<String> {
    let mut parts = Vec::new();
    match end.text("outcome") {
        Some("stopped") => parts.push(r.get("log-part-stopped", &[])),
        Some("stale") => parts.push(r.get("log-part-stale", &[])),
        Some("failed") => {
            let code = end.text("code").unwrap_or_default().to_string();
            parts.push(r.get("log-part-failed", &[("code", code)]));
        }
        _ => {}
    }
    if let Some(threads) = end.int("threads") {
        let busy = end.int("threads_busy").unwrap_or(0).to_string();
        parts.push(r.get(
            "log-part-threads",
            &[("threads", threads.to_string()), ("busy", busy)],
        ));
    }
    if engine && let Some(ms) = end.ms("engine_ms") {
        let time = r.duration(ms);
        parts.push(r.get("log-part-engine", &[("time", time)]));
    }
    if let Some(ms) = end.ms("queue_ms") {
        let time = r.duration(ms);
        parts.push(r.get("log-part-queued", &[("time", time)]));
    }
    if engine {
        let found = [end.int("memory"), end.int("disk")];
        if found.iter().any(Option::is_some) {
            let tiles: i64 = found.iter().flatten().sum();
            parts.push(r.get("log-part-found", &[("tiles", tiles.to_string())]));
        }
        if let Some(kept) = end.int("kept") {
            parts.push(r.get("log-part-kept", &[("tiles", kept.to_string())]));
        }
    }
    parts
}

/// A count field: an integer, or the length of a list of cells or numbers.
fn count(event: &Event, key: &str) -> String {
    match event.get(key) {
        Some(Value::Int(value)) => value.to_string(),
        Some(Value::Cells(cells)) => cells.len().to_string(),
        Some(Value::Ints(values)) => values.len().to_string(),
        _ => String::new(),
    }
}

/// An integer inside a field of fields (the poll's `cache`).
fn field(event: &Event, outer: &str, key: &str) -> Option<i64> {
    let Some(Value::Fields(fields)) = event.get(outer) else {
        return None;
    };
    fields.iter().find_map(|(k, v)| match v {
        Value::Int(value) if *k == key => Some(*value),
        _ => None,
    })
}

/// Formats texts in a language, noting the keys its table lacks.
struct Render<'a> {
    texts: &'a Texts,
    language: &'a Language,
    missing: &'a mut Vec<String>,
}

impl Render<'_> {
    fn get(&mut self, key: &str, args: &[(&'static str, String)]) -> String {
        let key = TextKey::message(key);
        if !self.texts.has(self.language, &key) {
            self.missing
                .push(format!("{}: {}", self.language.tag(), key.id));
        }
        self.texts
            .get(self.language, &key, args)
            .unwrap_or_else(|| key.id.clone())
    }

    /// A number with `places` decimals in the language's form.
    fn number(&self, value: f64, places: usize) -> String {
        number(value, places, self.language)
    }

    /// As [`Render::number`], its trailing zeros dropped (a zoom's percent).
    fn trimmed(&self, value: f64, places: usize) -> String {
        let text = format!("{value:.places$}");
        let text = if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.')
        } else {
            &text
        };
        self.language.numbers(text)
    }

    /// A duration: under 0.1 s in ms with one decimal, else in seconds with two.
    fn duration(&mut self, ms: f64) -> String {
        if ms < 100.0 {
            let value = self.number(ms, 1);
            self.get("log-ms", &[("value", value)])
        } else {
            let value = self.number(ms / 1000.0, 2);
            self.get("log-s", &[("value", value)])
        }
    }

    /// Bytes in MB (2^20) with one decimal.
    fn mb(&self, bytes: i64) -> String {
        self.number(bytes as f64 / f64::from(1 << 20), 1)
    }
}

/// A number with `places` decimals in `language`'s form: a decimal comma in Russian.
pub fn number(value: f64, places: usize, language: &Language) -> String {
    language.numbers(&format!("{value:.places$}"))
}

/// The window's rows.
pub struct LogRows {
    rows: VecDeque<Row>,
    /// The number of the first row in `rows`; rows are numbered in order.
    first: u64,
    /// The rows the chips and the source let through, by number, in order.
    shown: VecDeque<u64>,
    /// The chips on, one bit a kind.
    on: u8,
    source: Source,
    /// The front document window's `w`.
    front: Option<u64>,
    /// The number of the next event to read.
    next: u64,
    read_at: Option<Instant>,
    wake: Option<Instant>,
    /// The rows completed in place by a later line, by number: actions and areas by `(w, a)`,
    /// jobs by id, an action's last milestone row by `(w, a)` with its `t`.
    actions: HashMap<(u64, u64), u64>,
    jobs: HashMap<u64, u64>,
    milestones: HashMap<(u64, u64), (f64, u64)>,
}

impl Default for LogRows {
    fn default() -> LogRows {
        LogRows::new()
    }
}

impl LogRows {
    /// No rows; Actions and Engine on, "This Window".
    pub fn new() -> LogRows {
        let on = Kind::Actions.bit() | Kind::Engine.bit();
        LogRows {
            rows: VecDeque::new(),
            first: 0,
            shown: VecDeque::new(),
            on,
            source: Source::This,
            front: None,
            next: 0,
            read_at: None,
            wake: None,
            actions: HashMap::new(),
            jobs: HashMap::new(),
            milestones: HashMap::new(),
        }
    }

    /// Reads the events not read yet, at most every [`EVERY`]: the count taken from the log.
    /// Within it, a new event asks a wake-up at the end of the 250 ms; none asks none.
    pub fn refresh(&mut self, timing: &Timing, now: Instant) -> usize {
        let fresh = timing.pushed() > self.next;
        if let Some(at) = self.read_at
            && now.saturating_duration_since(at) < EVERY
        {
            if fresh {
                self.wake = Some(at + EVERY);
            }
            return 0;
        }
        if !fresh {
            return 0;
        }
        self.read_at = Some(now);
        self.read(timing)
    }

    /// The wake-up asked since the last call.
    pub fn take_wake(&mut self) -> Option<Instant> {
        self.wake.take()
    }

    /// Reads every event not read yet: the count taken from the log.
    pub fn read(&mut self, timing: &Timing) -> usize {
        let (events, oldest) = timing.since(self.next);
        let count = events.len();
        self.take(oldest, events);
        count
    }

    /// Takes the events after those read, the ring's oldest being `oldest`: the rows of older
    /// events dropped first.
    pub fn take(&mut self, oldest: u64, events: Vec<Arc<Event>>) {
        self.drop_before(oldest);
        let from = self.next.max(oldest);
        for (offset, event) in events.into_iter().enumerate() {
            self.add_event(from + offset as u64, event);
        }
    }

    /// Drops the rows of events older than `oldest`, their map entries with them.
    fn drop_before(&mut self, oldest: u64) {
        let mut dropped = false;
        while self.rows.front().is_some_and(|row| row.n < oldest) {
            self.rows.pop_front();
            self.first += 1;
            dropped = true;
        }
        if !dropped {
            return;
        }
        let first = self.first;
        while self.shown.front().is_some_and(|&number| number < first) {
            self.shown.pop_front();
        }
        self.actions.retain(|_, number| *number >= first);
        self.jobs.retain(|_, number| *number >= first);
        self.milestones.retain(|_, (_, number)| *number >= first);
    }

    fn row_mut(&mut self, number: u64) -> Option<&mut Row> {
        let index = usize::try_from(number.checked_sub(self.first)?).ok()?;
        self.rows.get_mut(index)
    }

    fn add_event(&mut self, n: u64, event: Arc<Event>) {
        self.next = n + 1;
        let id = |key| event.int(key).and_then(|v| u64::try_from(v).ok());
        let (w, a) = (id("w"), id("a"));
        let action = w.zip(a);
        match event.name {
            "view" => {
                if let Some(number) = action.and_then(|key| self.actions.get(&key).copied())
                    && let Some(row) = self.row_mut(number)
                {
                    row.end = Some(event);
                }
            }
            "job.end" => {
                if let Some(number) = id("id").and_then(|job| self.jobs.remove(&job))
                    && let Some(row) = self.row_mut(number)
                {
                    row.end = Some(event);
                    return;
                }
                let kind = job_kind(event.text("kind"));
                self.add(n, kind, event, Shape::Plain, None);
            }
            "job" => {
                let job = id("id");
                let number = self.add(n, job_kind(event.text("kind")), event, Shape::Plain, None);
                if let Some(job) = job {
                    self.jobs.insert(job, number);
                }
            }
            "milestone" => {
                if let Some(key) = action
                    && let Some(&(t, number)) = self.milestones.get(&key)
                    && t == event.t
                    && let Some(row) = self.row_mut(number)
                {
                    row.more.push(event);
                    return;
                }
                let t = event.t;
                let number = self.add(n, Kind::Actions, event, Shape::Plain, None);
                if let Some(key) = action {
                    self.milestones.insert(key, (t, number));
                }
            }
            "action" | "area" => {
                if event.name == "area" && a.is_none() {
                    return;
                }
                let number = self.add(n, Kind::Actions, event, Shape::Plain, None);
                if let Some(key) = action {
                    self.actions.insert(key, number);
                }
            }
            "action.end" => {
                let began = action
                    .and_then(|key| self.actions.remove(&key))
                    .and_then(|number| self.row_mut(number).map(|row| row.t()));
                if let Some(key) = action {
                    self.milestones.remove(&key);
                }
                self.add(n, Kind::Actions, event, Shape::Plain, began);
            }
            "poll" => {
                let memory = event.get("resident_mib").is_some();
                self.add(n, Kind::Frames, Arc::clone(&event), Shape::Plain, None);
                if memory {
                    self.add(n, Kind::Memory, event, Shape::Memory, None);
                }
            }
            name => {
                let kind = match name {
                    "log" | "window" | "refused" | "prepared" | "document" | "dropped"
                    | "renderer" | "report.end" | "report.pdf.end" => Kind::Actions,
                    "threads" => Kind::Engine,
                    "need" | "placed" => Kind::Tiles,
                    "frame" | "refresh" => Kind::Frames,
                    "pressure" => Kind::Memory,
                    "pointer" => Kind::Input,
                    _ => return,
                };
                self.add(n, kind, event, Shape::Plain, None);
            }
        }
    }

    /// Adds a row: its number.
    fn add(
        &mut self,
        n: u64,
        kind: Kind,
        event: Arc<Event>,
        shape: Shape,
        began: Option<f64>,
    ) -> u64 {
        let w = event.int("w").and_then(|v| u64::try_from(v).ok());
        let row = Row {
            n,
            kind,
            w,
            event,
            shape,
            end: None,
            more: Vec::new(),
            began,
        };
        let number = self.first + self.rows.len() as u64;
        if self.passes(&row) {
            self.shown.push_back(number);
        }
        self.rows.push_back(row);
        number
    }

    fn passes(&self, row: &Row) -> bool {
        self.on(row.kind)
            && match self.source {
                Source::All => true,
                Source::This => row.w.is_none() || row.w == self.front,
                Source::Window(w) => row.w.is_none() || row.w == Some(w),
            }
    }

    /// The shown index built again: one pass over the rows.
    fn rebuild(&mut self) {
        let first = self.first;
        let shown: VecDeque<u64> = (self.rows.iter().enumerate())
            .filter(|(_, row)| self.passes(row))
            .map(|(index, _)| first + index as u64)
            .collect();
        self.shown = shown;
    }

    pub fn on(&self, kind: Kind) -> bool {
        self.on & kind.bit() != 0
    }

    /// A chip turned on or off: rows of every kind are kept, so a kind turned on shows its
    /// earlier rows.
    pub fn set_on(&mut self, kind: Kind, on: bool) {
        if self.on(kind) != on {
            self.on ^= kind.bit();
            self.rebuild();
        }
    }

    pub fn source(&self) -> Source {
        self.source
    }

    pub fn set_source(&mut self, source: Source) {
        if self.source != source {
            self.source = source;
            self.rebuild();
        }
    }

    /// The front document window's `w`, followed under "This Window".
    pub fn set_front(&mut self, front: Option<u64>) {
        if self.front != front {
            self.front = front;
            if self.source == Source::This {
                self.rebuild();
            }
        }
    }

    /// A document window closed: a source naming it goes back to "This Window".
    pub fn window_closed(&mut self, w: u64) {
        if self.source == Source::Window(w) {
            self.set_source(Source::This);
        }
    }

    /// Clear: the window's rows go; the log keeps every event.
    pub fn clear(&mut self) {
        self.first += self.rows.len() as u64;
        self.rows.clear();
        self.shown.clear();
        self.actions.clear();
        self.jobs.clear();
        self.milestones.clear();
    }

    /// The rows the chips and the source let through.
    pub fn shown_len(&self) -> usize {
        self.shown.len()
    }

    /// The `index`-th shown row and its number.
    pub fn shown(&self, index: usize) -> Option<(u64, &Row)> {
        let number = *self.shown.get(index)?;
        let row = self.rows.get(usize::try_from(number - self.first).ok()?)?;
        Some((number, row))
    }

    /// The index of a shown row by its number, or where it would be.
    pub fn shown_index(&self, number: u64) -> Result<usize, usize> {
        self.shown.binary_search(&number)
    }

    /// The rows held, of every kind.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The entries of the maps that complete rows in place.
    pub fn completing(&self) -> usize {
        self.actions.len() + self.jobs.len() + self.milestones.len()
    }

    /// The numbers of the oldest and the newest event the rows hold.
    pub fn events_held(&self) -> Option<(u64, u64)> {
        Some((self.rows.front()?.n, self.rows.back()?.n))
    }
}

/// A job's row kind by its kind.
fn job_kind(kind: Option<&str>) -> Kind {
    match kind {
        Some("composite" | "apply") => Kind::Compositing,
        _ => Kind::Engine,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::{EVERY, Kind, LogRows, Source};
    use crate::texts::{Language, Texts};
    use crate::timing::{Event, Timing, Value};
    use crate::{Registrar, ViewExtension};

    fn registrar() -> Registrar {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        registrar
    }

    fn at(t: f64, event: Event) -> Arc<Event> {
        let mut event = event;
        event.t = t;
        Arc::new(event)
    }

    /// Every chip on, every window: the rows as they are made.
    fn all() -> LogRows {
        let mut rows = LogRows::new();
        for kind in Kind::ALL {
            rows.set_on(kind, true);
        }
        rows.set_source(Source::All);
        rows
    }


    fn table() -> Vec<(Arc<Event>, Option<Kind>)> {
        let w = |name| Event::new(name).with("w", 1_u64);
        let wa = |name| w(name).with("a", 1_u64);
        let mut table = vec![
            (
                at(
                    1.0,
                    Event::new("log").with("cores", 8_u64).with("budget", 6_u64),
                ),
                Some(Kind::Actions),
            ),
            (
                at(
                    2.0,
                    Event::new("threads")
                        .with("interface", "user-interactive")
                        .with(
                            "workers",
                            Value::Codes(vec!["default", "utility", "default"]),
                        ),
                ),
                Some(Kind::Engine),
            ),
            (
                at(3.0, w("window").with("state", "open")),
                Some(Kind::Actions),
            ),
            (
                at(3.5, w("window").with("state", "closed")),
                Some(Kind::Actions),
            ),
            (
                at(
                    4.0,
                    wa("action").with("command", Value::Text("view.zoom.in".into())),
                ),
                Some(Kind::Actions),
            ),
            (
                at(
                    4.1,
                    wa("view")
                        .with("page", 1_u64)
                        .with("zoom", Value::Num(400.0)),
                ),
                None,
            ),
            (
                at(5.0, w("area").with("a", 2_u64).with("width", 800_u64)),
                Some(Kind::Actions),
            ),
            (
                at(
                    6.0,
                    wa("milestone")
                        .with("name", "sharp")
                        .with("ms", Value::Ms(2.0))
                        .with("k", 2_u64),
                ),
                Some(Kind::Actions),
            ),
            (
                at(
                    7.0,
                    wa("action.end")
                        .with("outcome", "overtaken")
                        .with("by", 2_u64)
                        .with("calls", 3_u64)
                        .with("engine_ms", Value::Ms(40.0))
                        .with("frames", 4_u64)
                        .with("log_ms", Value::Ms(0.2)),
                ),
                Some(Kind::Actions),
            ),
            (
                at(8.0, wa("refused").with("code", "page.range")),
                Some(Kind::Actions),
            ),
            (
                at(
                    9.0,
                    wa("document")
                        .with("pages", 3_u64)
                        .with("bytes", 3_u64 << 20)
                        .with("hash_ms", Value::Ms(12.0)),
                ),
                Some(Kind::Actions),
            ),
            (
                at(9.5, wa("document").with("code", "file.damaged")),
                Some(Kind::Actions),
            ),
            (
                at(
                    10.0,
                    wa("job")
                        .with("id", 1_u64)
                        .with("kind", "plates")
                        .with("pass", "full")
                        .with("ppi", 300_u64)
                        .with("max_k", 2_u64)
                        .with("cells", Value::Cells(vec![(0, 0), (1, 0)])),
                ),
                Some(Kind::Engine),
            ),
            (
                at(
                    11.0,
                    wa("job.end")
                        .with("id", 1_u64)
                        .with("kind", "plates")
                        .with("outcome", "failed")
                        .with("code", "engine.render")
                        .with("queue_ms", Value::Ms(1.0))
                        .with("job_ms", Value::Ms(250.0))
                        .with("threads", 4_u64)
                        .with("threads_busy", 3_u64)
                        .with("engine_ms", Value::Ms(200.0))
                        .with("memory", 1_u64)
                        .with("disk", 2_u64)
                        .with("kept", 2_u64),
                ),
                None,
            ),
            (
                at(
                    12.0,
                    wa("job")
                        .with("id", 2_u64)
                        .with("kind", "ground")
                        .with("pass", "ground"),
                ),
                Some(Kind::Engine),
            ),
            (
                at(
                    12.1,
                    wa("job")
                        .with("id", 3_u64)
                        .with("kind", "plates")
                        .with("pass", "quick"),
                ),
                Some(Kind::Engine),
            ),
            (
                at(12.2, wa("job").with("id", 4_u64).with("kind", "opening")),
                Some(Kind::Engine),
            ),
            (
                at(12.3, wa("job").with("id", 5_u64).with("kind", "info")),
                Some(Kind::Engine),
            ),
            (
                at(
                    12.35,
                    wa("job.end")
                        .with("id", 5_u64)
                        .with("kind", "info")
                        .with("outcome", "finished")
                        .with("inks", 5_u64)
                        .with("layers", 0_u64),
                ),
                None,
            ),
            (
                at(12.4, wa("job").with("id", 6_u64).with("kind", "meter")),
                Some(Kind::Engine),
            ),
            (
                at(
                    12.5,
                    wa("job")
                        .with("id", 7_u64)
                        .with("kind", "composite")
                        .with("tiles", 9_u64),
                ),
                Some(Kind::Compositing),
            ),
            (
                at(12.6, wa("job").with("id", 8_u64).with("kind", "apply")),
                Some(Kind::Compositing),
            ),
            (
                at(
                    13.0,
                    wa("need")
                        .with("why", "zoom")
                        .with("ppi", 300_u64)
                        .with("max_k", 2_u64)
                        .with("blocked", "composite")
                        .with("blocked_ms", Value::Ms(3.0)),
                ),
                Some(Kind::Tiles),
            ),
            (
                at(
                    14.0,
                    wa("placed")
                        .with("pictures", 2_u64)
                        .with("cells", 6_u64)
                        .with("k", 1_u64),
                ),
                Some(Kind::Tiles),
            ),
            (
                at(
                    15.0,
                    wa("frame")
                        .with("frame_ms", Value::Ms(16.4))
                        .with("paint_ms", Value::Ms(4.0))
                        .with("pieces", 12_u64)
                        .with("fresh", 2_u64)
                        .with("fresh_bytes", 1_u64 << 20)
                        .with("atlas", (4096_u32, 2048_u32))
                        .with("uploads", 2_u64)
                        .with("evicted", 0_u64),
                ),
                Some(Kind::Frames),
            ),
            (
                at(
                    16.0,
                    w("refresh")
                        .with("ms", Value::Ms(1.0))
                        .with("shown_ms", Value::Ms(0.5))
                        .with("cut", 3_u64)
                        .with("cut_bytes", 1_u64 << 20),
                ),
                Some(Kind::Frames),
            ),
            (
                at(
                    17.0,
                    Event::new("poll")
                        .with("ms", Value::Ms(2.0))
                        .with("apply_ms", Value::Ms(0.5))
                        .with("schedule_ms", Value::Ms(0.5))
                        .with("image_ms", Value::Ms(0.5))
                        .with("placed_bytes", 1_u64 << 20)
                        .with(
                            "cache",
                            Value::Fields(vec![
                                ("tiles", 10_u64.into()),
                                ("bytes", (1_u64 << 21).into()),
                            ]),
                        )
                        .with("kept_held", 1_u64 << 20)
                        .with("resident_mib", 512_u64),
                ),
                Some(Kind::Frames),
            ),
            (
                at(18.0, Event::new("pressure").with("level", "warning")),
                Some(Kind::Memory),
            ),
            (
                at(
                    19.0,
                    wa("pointer")
                        .with("kind", "move")
                        .with("handler_ms", Value::Ms(0.3))
                        .with("woke_ms", Value::Ms(0.1))
                        .with("moves", 2_u64),
                ),
                Some(Kind::Input),
            ),
            (
                at(19.1, wa("pointer").with("kind", "down")),
                Some(Kind::Input),
            ),
            (
                at(19.2, wa("pointer").with("kind", "up")),
                Some(Kind::Input),
            ),
            (
                at(19.3, wa("pointer").with("kind", "wheel")),
                Some(Kind::Input),
            ),
            (
                at(20.0, Event::new("dropped").with("lines", 7_u64)),
                Some(Kind::Actions),
            ),
            (
                at(
                    20.1,
                    Event::new("renderer")
                        .with("renderer", "processor")
                        .with("was", "window")
                        .with("why", "SetDIBitsToDevice")
                        .with("os_error", 8_u64),
                ),
                Some(Kind::Actions),
            ),
        ];
        // The keys formed at run time: each other milestone name and end outcome, each
        // at its own `t`, one row each.
        let names = [
            "first",
            "screen",
            "settled",
            "shown-first",
            "shown-screen",
            "shown-sharp",
        ];
        for (i, name) in names.into_iter().enumerate() {
            let milestone = wa("milestone")
                .with("name", name)
                .with("ms", Value::Ms(1.0));
            table.push((at(21.0 + i as f64, milestone), Some(Kind::Actions)));
        }
        for (i, outcome) in ["done", "stopped", "refused", "closed"]
            .into_iter()
            .enumerate()
        {
            let end = wa("action.end").with("outcome", outcome);
            table.push((at(31.0 + i as f64, end), Some(Kind::Actions)));
        }
        for (i, outcome) in [
            "sent",
            "refused",
            "network",
            "unanswered",
            "failed",
            "stopped",
        ]
        .into_iter()
        .enumerate()
        {
            let end = Event::new("report.end").with("outcome", outcome);
            table.push((at(41.0 + i as f64, end), Some(Kind::Actions)));
        }
        // An upload that failed says whether it was given up: only the network's here was not.
        for (i, (outcome, given_up)) in [
            ("complete", None),
            ("refused", Some(true)),
            ("network", Some(false)),
            ("failed", Some(true)),
            ("canceled", None),
        ]
        .into_iter()
        .enumerate()
        {
            let mut end = Event::new("report.pdf.end").with("outcome", outcome);
            if let Some(given_up) = given_up {
                end = end.with("given_up", given_up);
            }
            table.push((at(51.0 + i as f64, end), Some(Kind::Actions)));
        }
        table
    }

    /// Every kind of job has its own words in both languages, asked and ended, and ended with its
    /// `job` line gone; an extension's kind shows as it is.
    #[test]
    fn every_job_has_its_words() {
        let kinds = (crate::Session::job_kinds().into_iter())
            // The jobs with no window, which the session keeps apart.
            .chain(["info", "walk", "thumbnail", "comments"]);
        let registrar = registrar();
        let texts = registrar.text_tables();
        let words = |events: Vec<Event>, language: &Language| {
            let mut rows = all();
            rows.take(0, events.into_iter().map(|event| at(1.0, event)).collect());
            shown_texts(&rows, texts, language).remove(0).what
        };
        let line = |name, kind| Event::new(name).with("id", 9_u64).with("kind", kind);
        for kind in kinds {
            for language in [Language::ENGLISH, Language::RUSSIAN] {
                for name in ["job", "job.end"] {
                    let what = words(vec![line(name, kind)], &language);
                    assert!(what != kind && !what.is_empty(), "{name} {kind}: {what}");
                }
            }
        }
        let own = words(vec![line("job", "misreg")], &Language::RUSSIAN);
        assert_eq!(own, "misreg", "an extension's");
    }

    fn shown_texts(rows: &LogRows, texts: &Texts, language: &Language) -> Vec<super::RowText> {
        let mut missing = Vec::new();
        let out = (0..rows.shown_len())
            .map(|index| {
                rows.shown(index)
                    .expect("a row")
                    .1
                    .text(texts, language, &mut missing)
            })
            .collect();
        assert_eq!(missing, Vec::<String>::new(), "every key found");
        out
    }



    #[test]
    fn the_modes_and_the_mark() {
        let registrar = registrar();
        let texts = registrar.text_tables();
        let wa = |name| Event::new(name).with("w", 1_u64).with("a", 1_u64);
        let mut rows = all();
        rows.take(
            0,
            vec![
                at(
                    1.0,
                    wa("action").with("command", Value::Text("view.zoom.in".into())),
                ),
                at(
                    1.1,
                    wa("view")
                        .with("page", 1_u64)
                        .with("zoom", Value::Num(400.0))
                        .with("smooth", 2_u64)
                        .with("piece", 512_u64),
                ),
                at(
                    2.0,
                    wa("need")
                        .with("why", "zoom")
                        .with("ppi", 300_u64)
                        .with("max_k", 2_u64)
                        .with("mark", "whole"),
                ),
            ],
        );
        for (language, modes, whole) in [
            (Language::ENGLISH, "2 × 2 · pieces 512", "whole"),
            (Language::RUSSIAN, "2 × 2 · фрагменты 512", "целиком"),
        ] {
            let shown = shown_texts(&rows, texts, &language);
            assert!(shown[0].details.contains(modes), "{:?}", shown[0]);
            assert!(shown[1].details.contains(whole), "{:?}", shown[1]);
        }
    }



    #[test]
    fn the_memory_row_sums_the_pictures() {
        let registrar = registrar();
        let texts = registrar.text_tables();
        let poll = || {
            Event::new("poll")
                .with("kept_held", 1_u64 << 20)
                .with("resident_mib", 512_u64)
        };
        // Powers of two: a part left out or counted twice gives another sum.
        let now = poll()
            .with("composite_bytes", 1_u64 << 20)
            .with("picture_bytes", 2_u64 << 20)
            .with("window_bytes", 4_u64 << 20);
        let details = |event: Event| {
            let mut rows = all();
            rows.take(0, vec![at(1.0, event)]);
            let memory = (0..rows.shown_len())
                .position(|index| rows.shown(index).expect("a row").1.kind() == Kind::Memory);
            shown_texts(&rows, texts, &Language::ENGLISH).swap_remove(memory.expect("a memory row"))
        };
        assert_eq!(details(now).details, "stores 1.0 MB · pictures 7.0 MB");
        assert_eq!(details(poll()).details, "stores 1.0 MB");
    }



    #[test]
    fn rows() {
        let registrar = registrar();
        let texts = registrar.text_tables();
        // One event of each line: its row under its kind, every key found in both languages.
        for (event, kind) in table() {
            let mut rows = all();
            rows.set_front(Some(1));
            if event.name == "view" || event.name == "job.end" {
                continue;
            }
            rows.take(0, vec![Arc::clone(&event)]);
            let kinds: Vec<Kind> = (0..rows.shown_len())
                .map(|index| rows.shown(index).expect("a row").1.kind())
                .collect();
            let expected: Vec<Kind> = match event.name {
                "poll" => vec![Kind::Frames, Kind::Memory],
                _ => kind.into_iter().collect(),
            };
            assert_eq!(kinds, expected, "{}", event.name);
            for language in [Language::ENGLISH, Language::RUSSIAN] {
                let _ = shown_texts(&rows, texts, &language);
            }
        }
        // The whole table at once: `view` and `job.end` complete their rows, none of their own.
        let mut rows = all();
        let table = table();
        let made = table.iter().filter(|(_, kind)| kind.is_some()).count() + 1;
        rows.take(0, table.into_iter().map(|(event, _)| event).collect());
        assert_eq!(
            rows.len(),
            made,
            "the poll's two rows, no row of `view` or `job.end`"
        );
        for language in [Language::ENGLISH, Language::RUSSIAN] {
            let shown = shown_texts(&rows, texts, &language);
            assert!(shown.iter().all(|row| !row.what.is_empty()));
        }
        let english = shown_texts(&rows, texts, &Language::ENGLISH);
        assert_eq!(english[4].what, "Zoom In: 400 %, p. 1", "the action's view");
        assert!(english[4].action);
        let plates = english
            .iter()
            .find(|row| row.what.starts_with("plates"))
            .expect("plates");
        assert_eq!(plates.what, "plates 300 ppi · sharp (k 2) · tiles 2");
        assert_eq!(plates.lasts, "0.25 s", "its job.end's job_ms");
        assert!(
            plates
                .details
                .starts_with("failed: engine.render · threads 4, busy 3")
        );
        let details = |what: &str| {
            let row = english.iter().find(|row| row.what.starts_with(what));
            &row.expect("the row").details
        };
        assert_eq!(details("thread classes"), "2 × default, 1 × utility");
        assert_eq!(details("file information"), "inks 5 · layers 0");
        let renderer = english
            .iter()
            .find(|row| row.what == "windows now drawn by the processor")
            .expect("the renderer's change");
        assert_eq!(renderer.details, "failed: SetDIBitsToDevice (8)");
        let resumable = english.iter().filter(|row| row.details == "can be resumed");
        assert_eq!(resumable.count(), 1, "the upload not given up");

        // A job's lasts "…" until its `job.end`; milestones of one action at one `t` one row.
        let mut rows = all();
        let job = at(
            1.0,
            Event::new("job").with("id", 9_u64).with("kind", "opening"),
        );
        rows.take(0, vec![job]);
        let lasts = |rows: &LogRows| {
            shown_texts(rows, texts, &Language::ENGLISH)[0]
                .lasts
                .clone()
        };
        assert_eq!(lasts(&rows), "…");
        let end = Event::new("job.end")
            .with("id", 9_u64)
            .with("kind", "opening")
            .with("outcome", "finished")
            .with("job_ms", Value::Ms(620.0));
        rows.take(0, vec![at(700.0, end)]);
        assert_eq!(lasts(&rows), "0.62 s");
        assert_eq!(rows.len(), 1);
        // An end with no `job_ms`: ended, no lasts, not "…".
        let mut bare = all();
        let job = Event::new("job").with("id", 9_u64).with("kind", "opening");
        let end = Event::new("job.end")
            .with("id", 9_u64)
            .with("kind", "opening")
            .with("outcome", "finished");
        bare.take(0, vec![at(1.0, job), at(60.0, end)]);
        assert_eq!(lasts(&bare), "");
        let milestone = |t, name| {
            at(
                t,
                Event::new("milestone")
                    .with("w", 1_u64)
                    .with("a", 5_u64)
                    .with("name", name)
                    .with("ms", Value::Ms(t))
                    .with("k", 1_u64),
            )
        };
        rows.take(
            0,
            vec![milestone(800.0, "first"), milestone(800.0, "screen")],
        );
        rows.take(0, vec![milestone(900.0, "sharp")]);
        let english = shown_texts(&rows, texts, &Language::ENGLISH);
        assert_eq!(
            english[1].what, "first picture · screen covered",
            "one row at one t"
        );
        assert_eq!(
            english[2].what, "all sharp (k 1)",
            "another row at another t"
        );
        // A `sharp` with no `k`: no empty "(k )".
        let mut plain = all();
        let sharp = Event::new("milestone")
            .with("w", 1_u64)
            .with("a", 6_u64)
            .with("name", "sharp")
            .with("ms", Value::Ms(30.0));
        plain.take(0, vec![at(30.0, sharp)]);
        for (language, what) in [
            (Language::ENGLISH, "all sharp"),
            (Language::RUSSIAN, "чётко полностью"),
        ] {
            assert_eq!(shown_texts(&plain, texts, &language)[0].what, what);
        }
        // Slow over 1 s: 1,000.5 ms slow, 999 ms not.
        rows.take(
            0,
            vec![
                milestone(1000.5, "settled"),
                milestone(1999.0, "shown-first"),
            ],
        );
        let slow = |rows: &LogRows| {
            let english = shown_texts(rows, texts, &Language::ENGLISH);
            english.iter().map(|row| row.slow).collect::<Vec<_>>()
        };
        assert_eq!(slow(&rows)[3..], [true, true]);
        let mut fast = all();
        fast.take(0, vec![milestone(999.0, "first")]);
        assert_eq!(slow(&fast), [false]);

        // At the opening Actions and Engine on; Tiles turned on shows a `need` read before.
        let mut rows = LogRows::new();
        rows.set_front(Some(1));
        assert!(
            Kind::ALL
                .iter()
                .all(|kind| rows.on(*kind) == matches!(kind, Kind::Actions | Kind::Engine))
        );
        let need = at(1.0, Event::new("need").with("w", 1_u64).with("why", "zoom"));
        rows.take(0, vec![need]);
        assert_eq!(rows.shown_len(), 0, "Tiles off");
        rows.set_on(Kind::Tiles, true);
        assert_eq!(rows.shown_len(), 1, "Tiles on shows the need read before");


        let mut rows = LogRows::new();
        rows.set_on(Kind::Frames, true);
        let action = |t, w: u64| {
            at(
                t,
                Event::new("action")
                    .with("w", w)
                    .with("a", w)
                    .with("command", Value::Text("view.fit".into())),
            )
        };
        let poll = at(3.0, Event::new("poll").with("ms", Value::Ms(1.0)));
        rows.take(0, vec![action(1.0, 1), action(2.0, 2), poll]);
        let names = |rows: &LogRows| {
            (0..rows.shown_len())
                .map(|index| {
                    let row = rows.shown(index).expect("a row").1;
                    (row.event.name, row.w())
                })
                .collect::<Vec<_>>()
        };
        rows.set_front(Some(1));
        assert_eq!(
            names(&rows),
            [("action", Some(1)), ("poll", None)],
            "This Window on D1"
        );
        rows.set_front(Some(2));
        assert_eq!(
            names(&rows),
            [("action", Some(2)), ("poll", None)],
            "the front followed"
        );
        rows.set_source(Source::All);
        assert_eq!(rows.shown_len(), 3, "All Windows");
        rows.set_source(Source::Window(1));
        rows.window_closed(1);
        assert_eq!(rows.source(), Source::This, "a named window closed");

        // Clear: no rows; the log and a snapshot keep every event.
        let mut timing = Timing::new();
        for _ in 0..5 {
            timing.push(Event::new("pressure").with("level", "normal"));
        }
        let mut rows = all();
        rows.read(&timing);
        assert_eq!(rows.len(), 5);
        rows.clear();
        assert_eq!((rows.len(), rows.shown_len()), (0, 0));
        assert_eq!(timing.events().len(), 5);
        assert_eq!(timing.snapshot().events().len(), 5);

        // The language's number form.
        let mut rows = all();
        rows.take(
            0,
            vec![
                at(
                    12_031.0,
                    Event::new("frame").with("frame_ms", Value::Ms(16.4)),
                ),
                at(12_032.0, Event::new("poll").with("ms", Value::Ms(620.0))),
            ],
        );
        let russian = shown_texts(&rows, texts, &Language::RUSSIAN);
        assert_eq!(russian[0].time, "12,031");
        assert_eq!(russian[0].lasts, "16,4 мс");
        assert_eq!(russian[1].lasts, "0,62 с");
        let english = shown_texts(&rows, texts, &Language::ENGLISH);
        assert_eq!(
            (english[0].time.as_str(), english[1].lasts.as_str()),
            ("12.031", "0.62 s")
        );
    }



    #[test]
    fn bounds_and_cost() {
        let mut timing = Timing::new();
        let mut rows = all();
        let mut pushed = 0_u64;
        let mut push = |timing: &mut Timing, count: u64| {
            for _ in 0..count {
                let i = pushed;
                pushed += 1;
                let event = match i % 4 {
                    0 => Event::new("action").with("w", 1_u64).with("a", i),
                    1 => Event::new("job")
                        .with("w", 1_u64)
                        .with("id", i)
                        .with("kind", "plates"),
                    2 => Event::new("milestone")
                        .with("w", 1_u64)
                        .with("a", i - 2)
                        .with("name", "first"),
                    _ => Event::new("poll").with("ms", Value::Ms(1.0)),
                };
                timing.push(event);
            }
        };
        // Eight reads of 10,000: three events in four make a map entry, so maps never pruned
        // hold 60,000 entries past the ring's 32,768 rows.
        for _ in 0..8 {
            push(&mut timing, 10_000);
            rows.read(&timing);
            let (_, oldest) = timing.since(u64::MAX);
            let (first, last) = rows.events_held().expect("rows");
            assert!(first >= oldest, "no event older than the ring's oldest");
            assert_eq!(last, timing.pushed() - 1, "the newest kept");
            assert!(
                rows.completing() <= rows.len(),
                "the maps bounded by the rows"
            );
        }
        push(&mut timing, 10);
        assert_eq!(rows.read(&timing), 10, "a read takes only the new events");

        let start = Instant::now();
        let mut rows = all();
        assert!(rows.refresh(&timing, start) > 0);
        push(&mut timing, 1);
        let soon = start + Duration::from_millis(100);
        assert_eq!(rows.refresh(&timing, soon), 0, "within 250 ms none read");
        assert_eq!(
            rows.take_wake(),
            Some(start + EVERY),
            "a wake-up at the 250 ms' end"
        );
        assert_eq!(rows.refresh(&timing, start + EVERY), 1);
        let later = start + EVERY + Duration::from_millis(10);
        assert_eq!(rows.refresh(&timing, later), 0);
        assert_eq!(rows.take_wake(), None, "no new event, no wake-up");
    }
}
