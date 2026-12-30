//! The About window: what the program is, which build, and what it runs on, under the
//! icon, then who made it, the name a link to the author's site, and the link to its
//! site; an application window. The same lines, in English,
//! are what Copy puts on the clipboard and, as far as they are of the file alone, what
//! `--version` writes. Copy, Close and the links are the window's own acts, no commands.

use std::time::Instant;

use ifpdf_view_commands::log_rows::EVERY;
use ifpdf_view_commands::timing::Graphics;
use ifpdf_view_commands::updates::MONTHS;
use ifpdf_view_commands::{Language, Session, TextKey, Texts, WindowId, WindowRequest};
use ifpdf_view_drawing::ENGINE_REV;
use masonry::accesskit::{Node, Role};
use masonry::app::RenderRoot;
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{
    AccessCtx, AccessEvent, ChildrenIds, ErasedAction, EventCtx, LayoutCtx, MeasureCtx, NewWidget,
    PaintCtx, PointerButtonEvent, PointerEvent, PropertiesMut, PropertiesRef, PropertySet,
    PropertyStack, RegisterCtx, Selector, StyleProperty, TextEvent, Update, UpdateCtx, Widget,
    WidgetId, WidgetMut, WidgetPod, WidgetTag,
};
use masonry::imaging::Painter;
use masonry::kurbo::{Axis, BezPath, Point, Size, Stroke};
use masonry::layout::{AsUnit, LayoutSize, LenDef, LenReq, Length, SizeDef};
use masonry::parley::{FontWeight, OverflowWrap};
use masonry::peniko::Color;
use masonry::properties::{Background, BorderColor, ContentColor, LineBreaking};
use masonry::theme::{FOCUS_COLOR, TEXT_COLOR};
use masonry::widgets::{Button, ButtonPress, Label};
use tracing::{Span, trace_span};

use crate::content::{self, SECONDARY};
use crate::logo;
use crate::settings_window::WINDOW;
use crate::view::Tree;
use crate::widgets::icon::CURRENT;
use crate::widgets::tip::{self, Side};
use crate::{Author, Build, Identity};

/// The window's first inner size, its least too, with neither the author nor the link: every
/// language's lines stand in it (`size`).
const SIZE: (f64, f64) = (540.0, 380.0);

/// The room kept on each side.
const MARGIN: f64 = 24.0;
/// Where things stand from the top: the icon, the baselines of the three centered lines and of
/// the first row, the buttons with every row on one line.
const LOGO: f64 = 24.0;
/// How much higher everything under the icon stands where the program has none: the name is in its
/// place.
const NO_ICON: f64 = 100.0;
const HEAD: [f64; 3] = [148.0, 177.0, 198.0];
const ROWS: f64 = 234.5;
/// From a row's baseline to the next one's; from the last one's to the buttons.
const ROW: f64 = 23.0;
const UNDER_ROWS: f64 = 28.5;
/// The last row's baseline with four rows, each on one line: nothing under the rows stands
/// higher.
const LAST_ROW: f64 = ROWS + 3.0 * ROW;
/// From the last row's baseline to the first of the author's and the link's lines, from one to
/// the other, from the last to the buttons.
const TO_LINES: f64 = 37.5;
const LINE: f64 = 20.0;
const UNDER_LINES: f64 = 27.0;
/// The link's color; the side of its arrow out of a frame, and the gap before it.
const LINK: Color = Color::from_rgb8(0x8f, 0xb4, 0xf0);
const ARROW: f64 = 9.0;
const ARROW_GAP: f64 = 5.5;
/// The room around the link's text and arrow, across and down, its edge in it.
const LINK_PAD: (f64, f64) = (5.0, 2.0);
/// The least width of the rows' block, the column of its names.
const BLOCK: f64 = 240.0;
const NAMES: f64 = 70.0;
/// A button's height, the gap between the two.
const BUTTON: f64 = 28.0;
const GAP: f64 = 8.0;
/// The sizes of the texts: the name's, the version's, every other's.
const NAME_SIZE: f32 = 22.0;
const VERSION_SIZE: f32 = 16.0;
const TEXT_SIZE: f32 = 13.0;

pub(crate) const ROOT: WidgetTag<AboutRoot> = WidgetTag::named("about root");
const CLOSE: WidgetTag<Button> = WidgetTag::named("about close");
const LINK_BUTTON: WidgetTag<Link> = WidgetTag::named("about link");
const AUTHOR_LINK: WidgetTag<Link> = WidgetTag::named("about author");

/// The day a commit is of: its parts for `about-time`.
pub(crate) struct Date<'a> {
    day: u8,
    month: &'static str,
    year: &'a str,
    time: &'a str,
}

/// The date cut out of `2026-12-17T19:39:45+01:00`: the day with no leading zero, the hour and
/// the minute as they stand; `None` when it is no such text.
pub(crate) fn date(time: &str) -> Option<Date<'_>> {
    fn number(text: &str) -> Option<u8> {
        (text.len() == 2 && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok())?
    }
    let (date, clock) = time.split_once('T')?;
    let (year, rest) = date.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    let (clock, (hour, minute)) = (clock.get(..5)?, clock.get(..5)?.split_once(':')?);
    let month = MONTHS.get(usize::from(number(month)?).checked_sub(1)?)?;
    let day = number(day).filter(|day| (1..=31).contains(day))?;
    let year_reads = year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit());
    let clock_reads = number(hour)? < 24 && number(minute)? < 60;
    (year_reads && clock_reads).then_some(Date {
        day,
        month,
        year,
        time: clock,
    })
}

/// A text of the window in `language`; empty when no table has it.
fn text(texts: &Texts, language: &Language, id: &str, args: &[(&'static str, String)]) -> String {
    (texts.get(language, &TextKey::message(id), args)).unwrap_or_default()
}

/// The first 12 digits of a commit's name.
fn digits(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

/// The lines of one column: the name, the version with the build's number, the build's time.
fn head(
    (name, version): (&str, &str),
    build: Option<&Build>,
    texts: &Texts,
    language: &Language,
) -> [String; 3] {
    let version = ("version", version.to_string());
    let (version, time) = match build {
        Some(build) => {
            let number = ("build", build.number.to_string());
            // Made by hand with a time that does not read: the time as it stands.
            let time = date(&build.time).map_or_else(
                || build.time.clone(),
                |date| {
                    let args = [
                        ("day", date.day.to_string()),
                        ("month", date.month.to_string()),
                        ("year", date.year.to_string()),
                        ("time", date.time.to_string()),
                    ];
                    text(texts, language, "about-time", &args)
                },
            );
            (
                text(texts, language, "about-version", &[version, number]),
                time,
            )
        }
        None => (
            text(texts, language, "about-version-alone", &[version]),
            text(texts, language, "about-development", &[]),
        ),
    };
    [name.to_string(), version, time]
}

/// The mark git's `--dirty` puts after a commit whose files were changed.
const CHANGED: &str = "-dirty";

/// The rows of two columns that tell of the file: Source, with the build or git's commit known, and
/// Engine.
fn file_rows(
    build: Option<&Build>,
    source: Option<&str>,
    engine: &str,
    texts: &Texts,
    language: &Language,
) -> Vec<(String, String)> {
    let source = match (build, source) {
        (Some(build), _) => Some(digits(&build.commit).to_string()),
        (None, Some(source)) => Some(match source.strip_suffix(CHANGED) {
            Some(commit) => {
                let args = [("commit", commit.to_string())];
                text(texts, language, "about-source-changed", &args)
            }
            None => source.to_string(),
        }),
        (None, None) => None,
    };
    let source = source.map(|source| ("about-source", source));
    (source
        .into_iter()
        .chain([("about-engine", digits(engine).to_string())]))
    .map(|(id, value)| (text(texts, language, id, &[]), value))
    .collect()
}

/// The author's line in `language`, with an author.
fn author_line(author: Option<&Author>, texts: &Texts, language: &Language) -> Option<String> {
    let name = |author: &Author| ("name", author.name_in(language).to_string());
    author.map(|author| text(texts, language, "about-author", &[name(author)]))
}

/// What stands for the name while the author's line is split around it: a character of the
/// private use area, which no table writes.
const NAME_MARK: &str = "\u{e000}";

/// The author's line in `language` split around the name: the words before it, the name, the
/// words after it, the spaces next to the name left out (the link's own room stands for them).
/// A line with no name has all its words before it.
fn author_parts(author: &Author, texts: &Texts, language: &Language) -> [String; 3] {
    let line = text(
        texts,
        language,
        "about-author",
        &[("name", NAME_MARK.into())],
    );
    let (before, after) = line.split_once(NAME_MARK).unwrap_or((&line, ""));
    let name = author.name_in(language).to_string();
    [
        before.trim_end().to_string(),
        name,
        after.trim_start().to_string(),
    ]
}

/// The last lines of the plain text: the author's in English and the site's address.
fn credits(author: Option<&Author>, site: Option<&str>, texts: &Texts) -> Vec<String> {
    let author = author_line(author, texts, &Language::ENGLISH);
    author.into_iter().chain(site.map(str::to_string)).collect()
}

/// The site's address as the link shows it: no scheme, no closing slash.
fn shown(site: &str) -> &str {
    let bare = ["https://", "http://"]
        .iter()
        .find_map(|scheme| site.strip_prefix(scheme));
    bare.unwrap_or(site).trim_end_matches('/')
}

/// The lines as plain text, `Source: ...` for a row of two columns.
fn written(head: [String; 3], rows: Vec<(String, String)>, credits: Vec<String>) -> String {
    let rows = rows
        .into_iter()
        .map(|(name, value)| format!("{name}: {value}"));
    let lines = head.into_iter().chain(rows).chain(credits);
    lines.collect::<Vec<_>>().join("\n")
}

/// What `--version` writes: the lines that tell of the program's file, in English.
pub(crate) fn of_the_file(identity: &Identity, texts: &Texts) -> String {
    let (language, build) = (Language::ENGLISH, identity.build.as_ref());
    let names = (identity.name.as_str(), identity.version.as_str());
    written(
        head(names, build, texts, &language),
        file_rows(
            build,
            identity.source.as_deref(),
            ENGINE_REV,
            texts,
            &language,
        ),
        credits(identity.author.as_ref(), identity.site, texts),
    )
}

/// What the window shows, the same from its making to its closing.
pub(crate) struct About {
    pub(crate) icon: Option<crate::Icon>,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) build: Option<Build>,
    /// [`Identity::source`], for a program of no build.
    pub(crate) source: Option<String>,
    pub(crate) engine: String,
    pub(crate) system: String,
    pub(crate) graphics: String,
    pub(crate) author: Option<Author>,
    pub(crate) site: Option<&'static str>,
}

impl About {
    /// The running program: the system read now, what draws the windows as the session knows it.
    pub(crate) fn of_the_run(identity: &Identity, graphics: Option<&Graphics>) -> About {
        // The one the running code was built for.
        let processor = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "Apple silicon",
            ("macos", "x86_64") => "Intel",
            (_, "x86_64") => "x64",
            (_, "aarch64") => "Arm64",
            (_, other) => other,
        };
        let drawn = graphics.map(|graphics| {
            let interface = match graphics.backend {
                "metal" => "Metal",
                "vulkan" => "Vulkan",
                "dx12" => "DirectX 12",
                "gl" => "OpenGL",
                other => other,
            };
            format!("{}, {interface}", graphics.adapter)
        });
        About {
            icon: identity.icon,
            name: identity.name.clone(),
            version: identity.version.clone(),
            build: identity.build.clone(),
            source: identity.source.clone(),
            engine: ENGINE_REV.to_string(),
            system: format!("{}, {processor}", crate::platform::system::name()),
            graphics: drawn.unwrap_or_else(|| "—".to_string()),
            author: identity.author.clone(),
            site: identity.site,
        }
    }

    /// The three centered lines, then the rows of two columns, in `language`.
    fn lines(&self, texts: &Texts, language: &Language) -> ([String; 3], Vec<(String, String)>) {
        let (names, build) = (
            (self.name.as_str(), self.version.as_str()),
            self.build.as_ref(),
        );
        let mut rows = file_rows(build, self.source.as_deref(), &self.engine, texts, language);
        for (id, value) in [
            ("about-system", &self.system),
            ("about-graphics", &self.graphics),
        ] {
            rows.push((text(texts, language, id, &[]), value.clone()));
        }
        (head(names, build, texts, language), rows)
    }
}

/// The window's first inner size, its least too: `SIZE` and what the author's and the link's
/// lines take, less the icon's room for a program without one, in every language alike.
pub(crate) fn size(about: &About) -> (f64, f64) {
    let lines = [about.author.is_some(), about.site.is_some()];
    let lines = lines.into_iter().filter(|line| *line).count();
    let under = match lines {
        0 => UNDER_ROWS,
        lines => TO_LINES + LINE * (lines - 1) as f64 + UNDER_LINES,
    };
    let icon = if about.icon.is_some() { 0.0 } else { NO_ICON };
    (SIZE.0, SIZE.1 + under - UNDER_ROWS - icon)
}

/// What Copy puts on the clipboard: every line, in English whatever the interface's language,
/// for it goes into a message to be sent.
pub(crate) fn plain(about: &About, texts: &Texts) -> String {
    let (head, rows) = about.lines(texts, &Language::ENGLISH);
    written(
        head,
        rows,
        credits(about.author.as_ref(), about.site, texts),
    )
}

/// The window's root: the window's color, everything centered on it.
pub(crate) struct AboutRoot {
    logo: Option<WidgetPod<dyn Widget>>,
    /// Whether the icon has its room.
    icon: bool,
    head: [WidgetPod<Label>; 3],
    rows: Vec<(WidgetPod<Label>, WidgetPod<Label>)>,
    author: Option<Credit>,
    link: Option<WidgetPod<Link>>,
    copy: WidgetPod<Button>,
    close: WidgetPod<Button>,
    /// The height its lines are laid out for (`size`); a taller window centers them.
    height: f64,
}

impl AboutRoot {
    /// The texts set in `language`; the values of the rows and the link have none.
    fn set(this: &mut WidgetMut<'_, AboutRoot>, about: &About, texts: &Texts, language: &Language) {
        let (head, rows) = about.lines(texts, language);
        for (label, text) in this.widget.head.iter_mut().zip(head) {
            Label::set_text(&mut this.ctx.get_mut(label), text);
        }
        for ((name, _), (text, _)) in this.widget.rows.iter_mut().zip(rows) {
            Label::set_text(&mut this.ctx.get_mut(name), text);
        }
        match (&mut this.widget.author, about.author.as_ref()) {
            (Some(Credit::Plain(label)), author) => {
                let line = author_line(author, texts, language).unwrap_or_default();
                Label::set_text(&mut this.ctx.get_mut(label), line);
            }
            (Some(Credit::Linked(around, link)), Some(author)) => {
                let [before, name, after] = author_parts(author, texts, language);
                for (label, words) in around.iter_mut().zip([before, after]) {
                    Label::set_text(&mut this.ctx.get_mut(label), words);
                }
                Link::set_text(&mut this.ctx.get_mut(link), name);
            }
            _ => {}
        }
        for (button, id) in [
            (&mut this.widget.copy, "about-copy"),
            (&mut this.widget.close, "about-close"),
        ] {
            let mut button = this.ctx.get_mut(button);
            let mut label = Button::child_mut(&mut button);
            Label::set_text(&mut label.downcast(), text(texts, language, id, &[]));
        }
    }
}

impl Widget for AboutRoot {
    type Action = ();

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        if let Some(logo) = &mut self.logo {
            ctx.register_child(logo);
        }
        for label in &mut self.head {
            ctx.register_child(label);
        }
        for (name, value) in &mut self.rows {
            ctx.register_child(name);
            ctx.register_child(value);
        }
        match &mut self.author {
            Some(Credit::Plain(label)) => ctx.register_child(label),
            Some(Credit::Linked([before, after], link)) => {
                ctx.register_child(before);
                ctx.register_child(link);
                ctx.register_child(after);
            }
            None => {}
        }
        if let Some(link) = &mut self.link {
            ctx.register_child(link);
        }
        ctx.register_child(&mut self.copy);
        ctx.register_child(&mut self.close);
    }

    fn measure(
        &mut self,
        _ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        _axis: Axis,
        len_req: LenReq,
        _cross_length: Option<Length>,
    ) -> Length {
        match len_req {
            LenReq::FitContent(space) => space,
            _ => 0.0.px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let width = (size.width - 2.0 * MARGIN).max(0.0);
        let top = ((size.height - self.height) / 2.0).max(0.0);
        let left = |width: f64| ((size.width - width) / 2.0).max(0.0);
        // A text laid out in `width` at most, with its baselines from its top.
        let lay = |ctx: &mut LayoutCtx<'_>, label: &mut WidgetPod<Label>, width: f64| {
            let room = Size::new(width, size.height);
            let fit = ctx.compute_size(label, SizeDef::fit(room), room.into());
            ctx.run_layout(label, fit);
            (fit.width, ctx.child_layout_baselines(label))
        };
        if let Some(logo) = &mut self.logo {
            ctx.run_layout(logo, Size::new(logo::SIDE, logo::SIDE));
            ctx.place_child(logo, Point::new(left(logo::SIDE), top + LOGO));
        }
        let top = if self.icon { top } else { top - NO_ICON };
        for (label, baseline) in self.head.iter_mut().zip(HEAD) {
            let (wide, (first, _)) = lay(ctx, label, width);
            ctx.place_child(label, Point::new(left(wide), top + baseline - first));
        }

        let mut block = BLOCK;
        let mut laid = Vec::new();
        for (name, value) in &mut self.rows {
            let (_, (name, _)) = lay(ctx, name, NAMES);
            let (wide, (first, last)) = lay(ctx, value, (width - NAMES).max(0.0));
            block = block.max(NAMES + wide);
            laid.push((name, first, last));
        }
        let rows_left = left(block);
        let (mut baseline, mut last_line) = (top + ROWS, top);
        for ((name, value), (name_first, first, last)) in self.rows.iter_mut().zip(laid) {
            ctx.place_child(name, Point::new(rows_left, baseline - name_first));
            ctx.place_child(value, Point::new(rows_left + NAMES, baseline - first));
            last_line = baseline + last - first;
            baseline = last_line + ROW;
        }



        let rows_end = (top + LAST_ROW).max(last_line);
        let (mut baseline, mut lines_end) = (rows_end + TO_LINES, None);
        match &mut self.author {
            Some(Credit::Plain(author)) => {
                let (wide, (first, last)) = lay(ctx, author, width);
                ctx.place_child(author, Point::new(left(wide), baseline - first));
                lines_end = Some(baseline + last - first);
                baseline += last - first + LINE;
            }
            // One line, centered as a whole: the words, the link at once after them, the words.
            Some(Credit::Linked([before, after], link)) => {
                let (before_wide, (before_first, _)) = lay(ctx, before, width);
                let (after_wide, (after_first, _)) = lay(ctx, after, width);
                let room = Size::new((width - before_wide - after_wide).max(0.0), size.height);
                let fit = ctx.compute_size(link, SizeDef::fit(room), room.into());
                ctx.run_layout(link, fit);
                let (first, _) = ctx.child_layout_baselines(link);
                let start = left(before_wide + fit.width + after_wide);
                ctx.place_child(before, Point::new(start, baseline - before_first));
                ctx.place_child(link, Point::new(start + before_wide, baseline - first));
                let end = start + before_wide + fit.width;
                ctx.place_child(after, Point::new(end, baseline - after_first));
                lines_end = Some(baseline);
                baseline += LINE;
            }
            None => {}
        }
        if let Some(link) = &mut self.link {
            let room = Size::new(width, size.height);
            let fit = ctx.compute_size(link, SizeDef::fit(room), room.into());
            ctx.run_layout(link, fit);
            let (first, _) = ctx.child_layout_baselines(link);
            ctx.place_child(link, Point::new(left(fit.width), baseline - first));
            lines_end = Some(baseline);
        }

        let room = Size::new(width, BUTTON);
        let copy = ctx.compute_size(&mut self.copy, SizeDef::fit(room), room.into());
        let close = ctx.compute_size(&mut self.close, SizeDef::fit(room), room.into());
        let left = ((size.width - copy.width - GAP - close.width) / 2.0).max(0.0);
        let down = lines_end.map_or(rows_end + UNDER_ROWS, |end| end + UNDER_LINES);
        let down = down.round();
        ctx.run_layout(&mut self.copy, Size::new(copy.width, BUTTON));
        ctx.place_child(&mut self.copy, Point::new(left, down));
        ctx.run_layout(&mut self.close, Size::new(close.width, BUTTON));
        let left = left + copy.width + GAP;
        ctx.place_child(&mut self.close, Point::new(left, down));
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        painter.fill_rect(ctx.content_box(), WINDOW);
    }

    fn accessibility_role(&self) -> Role {
        Role::GenericContainer
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, _: &mut Node) {}

    fn children_ids(&self) -> ChildrenIds {
        // In the order Tab follows: the author's link, the site's, Copy, Close.
        let rows = (self.rows.iter()).flat_map(|(name, value)| [name.id(), value.id()]);
        let author = match &self.author {
            Some(Credit::Plain(label)) => vec![label.id()],
            Some(Credit::Linked([before, after], link)) => vec![before.id(), link.id(), after.id()],
            None => Vec::new(),
        };
        let link = self.link.as_ref().map(WidgetPod::id);
        (self.logo.iter().map(WidgetPod::id))
            .chain(self.head.iter().map(WidgetPod::id))
            .chain(rows)
            .chain(author)
            .chain(link)
            .chain([self.copy.id(), self.close.id()])
            .collect()
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("AboutRoot", id = id.trace())
    }
}

/// The author's line: the whole line as text, with no site of the author's; with one, the words
/// before and after the name as text and the name a link to it.
enum Credit {
    Plain(WidgetPod<Label>),
    Linked([WidgetPod<Label>; 2], WidgetPod<Link>),
}

/// A link: its text underlined (the site's address, or the author's name), then the small arrow
/// out of a frame. It works as a button does, by the pointer, Return or Space with the focus, and
/// a screen reader's click; its tooltip is the whole address in the box of every tooltip of the
/// application. A widget of its own, for the toolkit's button keeps the pointer from its content,
/// and its own tooltip has no ground in View's properties.
pub(crate) struct Link {
    address: String,
    text: WidgetPod<Label>,
    /// Where the arrow's frame begins, from the link's top left.
    arrow: Point,
}

impl Link {
    /// A link showing `text`, its tooltip and its accessible address `address`.
    ///
    pub(crate) fn new(text: &str, address: impl Into<String>) -> Link {
        let text = Label::new(text)
            .with_style(StyleProperty::FontSize(TEXT_SIZE))
            .with_style(StyleProperty::Underline(true));
        let text = NewWidget::new(text).with_props(ContentColor::new(LINK));
        Link {
            address: address.into(),
            text: text.to_pod(),
            arrow: Point::ORIGIN,
        }
    }

    fn set_text(this: &mut WidgetMut<'_, Link>, text: String) {
        Label::set_text(&mut this.ctx.get_mut(&mut this.widget.text), text);
    }

    /// The link shows `text` and leads to `address` from now.
    pub(crate) fn set(this: &mut WidgetMut<'_, Link>, text: String, address: String) {
        this.widget.address = address;
        Link::set_text(this, text);
        this.ctx.request_accessibility_update();
    }
}

impl Widget for Link {
    type Action = ButtonPress;

    fn on_pointer_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &PointerEvent,
    ) {
        match event {
            PointerEvent::Down(..) => {
                ctx.request_focus();
                ctx.capture_pointer();
                ctx.request_paint_only();
            }
            PointerEvent::Up(PointerButtonEvent { button, .. }) => {
                if ctx.is_active() && ctx.is_hovered() {
                    ctx.submit_action::<Self::Action>(ButtonPress { button: *button });
                }
                ctx.request_paint_only();
            }
            _ => {}
        }
    }

    fn on_text_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &TextEvent,
    ) {
        if let TextEvent::Keyboard(key) = event
            && key.state.is_up()
            && (matches!(&key.key, Key::Character(c) if c == " ")
                || key.key == Key::Named(NamedKey::Enter))
        {
            ctx.submit_action::<Self::Action>(ButtonPress { button: None });
        }
    }

    fn on_access_event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        _props: &mut PropertiesMut<'_>,
        event: &AccessEvent,
    ) {
        if event.action == masonry::accesskit::Action::Click {
            ctx.submit_action::<Self::Action>(ButtonPress { button: None });
        }
    }

    fn update(&mut self, ctx: &mut UpdateCtx<'_>, _props: &mut PropertiesMut<'_>, event: &Update) {
        match event {
            Update::TooltipRequested(_) => {
                let group = ctx.content_box();
                tip::show_beside(ctx, &self.address, Side::Under, group);
            }
            Update::FocusChanged(_) => ctx.request_paint_only(),
            _ => {}
        }
    }

    fn register_children(&mut self, ctx: &mut RegisterCtx<'_>) {
        ctx.register_child(&mut self.text);
    }

    fn measure(
        &mut self,
        ctx: &mut MeasureCtx<'_>,
        _props: &PropertiesRef<'_>,
        axis: Axis,
        len_req: LenReq,
        cross_length: Option<Length>,
    ) -> Length {
        let auto: LenDef = len_req.into();
        let context = LayoutSize::maybe(axis.cross(), cross_length);
        let text = ctx.compute_length(&mut self.text, auto, context, axis, cross_length);
        match axis {
            Axis::Horizontal => (text.get() + ARROW_GAP + ARROW + 2.0 * LINK_PAD.0).px(),
            Axis::Vertical => (text.get() + 2.0 * LINK_PAD.1).px(),
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx<'_>, _props: &PropertiesRef<'_>, size: Size) {
        let (across, down) = LINK_PAD;
        let room = Size::new(
            (size.width - ARROW_GAP - ARROW - 2.0 * across).max(0.0),
            (size.height - 2.0 * down).max(0.0),
        );
        let text = ctx.compute_size(&mut self.text, SizeDef::fit(room), room.into());
        ctx.run_layout(&mut self.text, text);
        ctx.place_child(&mut self.text, Point::new(across, down));
        ctx.derive_baselines(&self.text);

        let (first, _) = ctx.child_layout_baselines(&self.text);
        self.arrow = Point::new(across + text.width + ARROW_GAP, down + first - 8.0);
    }

    fn paint(
        &mut self,
        ctx: &mut PaintCtx<'_>,
        _props: &PropertiesRef<'_>,
        painter: &mut Painter<'_>,
    ) {
        // The frame open at its top right, the arrow's head there and its shaft into the frame.
        let (x, y) = (self.arrow.x, self.arrow.y);
        let mut arrow = BezPath::new();
        for line in [
            &[(3.5, 0.5), (0.5, 0.5), (0.5, 8.5), (8.5, 8.5), (8.5, 5.5)][..],
            &[(5.5, 0.5), (8.5, 0.5), (8.5, 3.5)],
            &[(8.5, 0.5), (4.0, 5.0)],
        ] {
            for (index, &(dx, dy)) in line.iter().enumerate() {
                let point = Point::new(x + dx, y + dy);
                if index == 0 {
                    arrow.move_to(point);
                } else {
                    arrow.line_to(point);
                }
            }
        }
        painter.stroke(arrow, &Stroke::new(1.0), LINK).draw();
        // The focus as a button shows it: an edge of the focus's color.
        if ctx.is_focus_target() {
            let edge = ctx.border_box().inset(-0.5).to_rounded_rect(6.0);
            painter.stroke(edge, &Stroke::new(1.0), FOCUS_COLOR).draw();
        }
    }

    fn accessibility_role(&self) -> Role {
        Role::Link
    }

    fn accessibility(&mut self, _: &mut AccessCtx<'_>, _: &PropertiesRef<'_>, node: &mut Node) {
        node.add_action(masonry::accesskit::Action::Click);
        node.set_url(self.address.as_str());
    }

    fn children_ids(&self) -> ChildrenIds {
        ChildrenIds::from_slice(&[self.text.id()])
    }

    fn propagates_pointer_interaction(&self) -> bool {
        false
    }

    fn accepts_tooltips(&self) -> bool {
        true
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn make_trace_span(&self, id: WidgetId) -> Span {
        trace_span!("AboutLink", id = id.trace())
    }
}

/// What the window keeps beside its widgets: what it shows, in which language, its buttons and
/// its links with their addresses, when it repaints with no change of its own.
pub(crate) struct State {
    about: About,
    language: Language,
    copy: WidgetId,
    close: WidgetId,
    links: Vec<(WidgetId, &'static str)>,
    repaint: Option<Instant>,
}

/// The window's root in the interface's language. Made at `now`, it asks its repaint
/// (`fronted`); once it is in its window, `dress` gives Close its look.
pub(crate) fn root(about: About, texts: &Texts, now: Instant) -> (NewWidget<AboutRoot>, State) {
    let language = content::language();
    let (head, rows) = about.lines(texts, &language);
    let label = |text: String, size: f32, color: Color| {
        NewWidget::new(Label::new(text).with_style(StyleProperty::FontSize(size)))
            .with_props((LineBreaking::WordWrap, ContentColor::new(color)))
    };
    let button = |id: &str, color: Color| {
        let text = Label::new(text(texts, &language, id, &[]));
        let text = text.with_style(StyleProperty::FontSize(TEXT_SIZE));
        Button::new(NewWidget::new(text).with_props(ContentColor::new(color)))
    };
    let [name, version, time] = head;
    let bold = StyleProperty::FontWeight(FontWeight::BOLD);
    let name = Label::new(name)
        .with_style(StyleProperty::FontSize(NAME_SIZE))
        .with_style(bold);
    let name = NewWidget::new(name).with_props(LineBreaking::WordWrap);
    let rows = rows.into_iter().map(|(name, value)| {
        // A card's name may be one long word: it breaks anywhere.
        let value = Label::new(value)
            .with_style(StyleProperty::FontSize(TEXT_SIZE))
            .with_style(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        let value = NewWidget::new(value).with_props(LineBreaking::WordWrap);
        (label(name, TEXT_SIZE, SECONDARY).to_pod(), value.to_pod())
    });
    // In the rows' values' color.
    let author = about.author.as_ref().map(|author| match author.site {
        Some(site) => {
            let [before, name, after] = author_parts(author, texts, &language);
            let words = [before, after].map(|words| label(words, TEXT_SIZE, TEXT_COLOR).to_pod());
            let link = NewWidget::new(Link::new(&name, site)).with_tag(AUTHOR_LINK);
            Credit::Linked(words, link.to_pod())
        }
        None => {
            let line = author_line(Some(author), texts, &language).unwrap_or_default();
            Credit::Plain(label(line, TEXT_SIZE, TEXT_COLOR).to_pod())
        }
    });
    let link = (about.site).map(|site| NewWidget::new(Link::new(shown(site), site)));
    let link = link.map(|link| link.with_tag(LINK_BUTTON).to_pod());
    let root = AboutRoot {
        logo: about.icon.and_then(|icon| logo::widget(icon.0)),
        icon: about.icon.is_some(),
        head: [
            name.to_pod(),
            label(version, VERSION_SIZE, TEXT_COLOR).to_pod(),
            label(time, TEXT_SIZE, SECONDARY).to_pod(),
        ],
        rows: rows.collect(),
        author,
        link,
        copy: NewWidget::new(button("about-copy", TEXT_COLOR)).to_pod(),
        close: NewWidget::new(button("about-close", Color::WHITE))
            .with_tag(CLOSE)
            .to_pod(),
        height: size(&about).1,
    };
    let author_site = about.author.as_ref().and_then(|author| author.site);
    let author_link = match &root.author {
        Some(Credit::Linked(_, link)) => author_site.map(|site| (link.id(), site)),
        _ => None,
    };
    let site_link = (root.link.as_ref()).zip(about.site);
    let site_link = site_link.map(|(link, site)| (link.id(), site));
    let links = author_link.into_iter().chain(site_link).collect();
    let mut state = State {
        copy: root.copy.id(),
        close: root.close.id(),
        links,
        about,
        language,
        repaint: None,
    };
    fronted(&mut state, now);
    (NewWidget::new(root).with_tag(ROOT), state)
}

/// Close's look, the main button's: its ground, and its edge seen with the focus alone, then as
/// every button's. A stack of its own, for a property set on the button itself would win over
/// the focus's too; the stack is the window's, so it is given once the root is in its window.
pub(crate) fn dress(window: &mut RenderRoot) {
    let mut stack = PropertyStack::new();
    let rest = PropertySet::new()
        .with(Background::Color(CURRENT))
        .with(BorderColor { color: CURRENT });
    stack.push_layer(Selector::new(), rest);
    let focused = Selector::new().with_focused(true);
    stack.push_layer(focused, BorderColor { color: FOCUS_COLOR });
    let stack = window.insert_property_stack(stack);
    window.edit_widget_with_tag(CLOSE, |mut close| close.ctx.set_property_stack(stack));
}

/// The window made, focused or fronted at `now`: one repaint asked `EVERY` later, with no change
/// of its own, as the Settings window's.
///
pub(crate) fn fronted(state: &mut State, now: Instant) {
    state.repaint = Some(now + EVERY);
}

/// The window's repaint asked once it is due at `now` (`fronted`).
pub(crate) fn repaint(tree: &mut impl Tree, state: &mut State, now: Instant) {
    if state.repaint.is_some_and(|at| at <= now) {
        state.repaint = None;
        tree.edit(ROOT, |mut root| root.ctx.request_render());
    }
}

/// When the window asks a round with no event of its own: its repaint (`fronted`).
pub(crate) fn wake(state: &State) -> Option<Instant> {
    state.repaint
}

/// The window's title in `language`, the menu row's words.
pub(crate) fn title(state: &State, texts: &Texts, language: &Language) -> String {
    let app = ("app", state.about.name.clone());
    text(texts, language, "menu-about", &[app])
}

/// The window refreshed from the session: its texts made again at a change of language.
pub(crate) fn refresh(tree: &mut impl Tree, state: &mut State, session: &Session, texts: &Texts) {
    let language = session.language();
    if state.language != language {
        tree.edit(ROOT, |mut root| {
            AboutRoot::set(&mut root, &state.about, texts, &language);
        });
        state.language = language;
    }
}

/// What a press of the window's own asks of the driver.
#[derive(Debug, PartialEq)]
pub(crate) enum Asked {
    /// Close the window.
    Close,
    /// A request as a command's.
    Request(WindowRequest),
    /// Put the text on the clipboard.
    Copy(String),
}

/// A button pressed, what it asks of the driver: Copy to put the lines on the clipboard, Close, a
/// link to hand its address to the browser, a failure told in `front`, the front document window
/// (none: nothing is asked).
pub(crate) fn act(
    state: &State,
    texts: &Texts,
    (widget, action): (WidgetId, &ErasedAction),
    front: Option<WindowId>,
) -> Option<Asked> {
    if !action.is::<ButtonPress>() {
        return None;
    }
    if widget == state.copy {
        return Some(Asked::Copy(plain(&state.about, texts)));
    }
    if widget == state.close {
        return Some(Asked::Close);
    }
    let link = state.links.iter().find(|(link, _)| *link == widget);
    let address = link.map(|(_, address)| address.to_string())?;
    let browse = |window| Asked::Request(WindowRequest::Browse { window, address });
    front.map(browse)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use ifpdf_view_commands::{
        Invocation, Language, Registrar, ViewExtension, WindowId, WindowRequest,
    };
    use ifpdf_view_drawing::ENGINE_REV;
    use masonry::core::keyboard::{Code, Key, KeyState, NamedKey};
    use masonry::core::{
        FromDynWidget, KeyboardEvent, PointerButton, TextEvent, Widget, WidgetMut, WidgetTag,
    };
    use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};
    use serde_json::json;

    use super::{
        AUTHOR_LINK, About, AboutRoot, Asked, CLOSE, LINK_BUTTON, LOGO, State, act, dress, head,
        of_the_file, refresh, root, size,
    };
    use crate::settings_window::WINDOW;
    use crate::shell::Shell;
    use crate::testing::default_property_set;
    use crate::view::tests::Stub;
    use crate::{App, Build, Icon, Identity, RunError};

    /// The invented program's lines, in English, then View's author and site.
    const LINES: [&str; 9] = [
        "ifPDF View",
        "Version 9.8.7, build 1234",
        "7 December 2026, 19:39",
        "Source: 0123456789ab",
        "Engine: ba9876543210",
        "System: Some System 12.3, Some Processor",
        "Graphics: Some Card 4000, Some Interface",
        "Created by Ilya Fisyuk",
        "https://ifpdf.app",
    ];

    fn build() -> Option<Build> {
        Build::read(
            Some("1234"),
            Some("0123456789abcdef0123456789abcdef01234567"),
            Some("2026-12-07T19:39:45+01:00"),
        )
    }

    fn about(build: Option<Build>) -> About {
        About {
            icon: Identity::view().icon,
            name: "ifPDF View".to_string(),
            version: "9.8.7".to_string(),
            build,
            source: None,
            engine: "ba9876543210fedcba9876543210fedcba987654".to_string(),
            system: "Some System 12.3, Some Processor".to_string(),
            graphics: "Some Card 4000, Some Interface".to_string(),
            author: Identity::view().author,
            site: Identity::view().site,
        }
    }

    fn registrar() -> Registrar {
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        registrar
    }

    impl crate::view::Tree for TestHarness<AboutRoot> {
        fn edit<W: Widget + FromDynWidget + ?Sized, R>(
            &mut self,
            tag: WidgetTag<W>,
            f: impl FnOnce(WidgetMut<'_, W>) -> R,
        ) -> R {
            self.edit_widget(tag, f)
        }
    }

    /// A shell with one empty window and the About window at its size, opened in English.
    struct Bench {
        harness: TestHarness<AboutRoot>,
        shell: Shell,
        window: WindowId,
        state: State,
    }

    fn bench(about: About) -> Bench {
        let mut shell = Shell::new("ifPDF View", registrar(), Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        crate::content::set_language(shell.session().language());
        let (width, height) = size(&about);
        let (root, state) = root(about, shell.texts(), Instant::now());
        let mut params = TestHarnessParams::default();
        params.window_size = (width as u32, height as u32).into();
        params.background_color = WINDOW;
        params.max_screenshot_size = 32 * TestHarnessParams::KIBIBYTE;
        let mut harness = TestHarness::create_with(default_property_set(), root, params);
        dress(harness.render_root());
        Bench {
            harness,
            shell,
            window,
            state,
        }
    }

    /// The interface's language changed with the window open, then the driver's round.
    fn russian(bench: &mut Bench) {
        let run = Invocation {
            id: "app.language".to_string(),
            settings: json!({ "language": "ru" }),
        };
        bench.shell.run(bench.window, run);
        bench.shell.settle();
        let (session, texts) = (bench.shell.session(), bench.shell.texts());
        refresh(&mut bench.harness, &mut bench.state, session, texts);
    }

    /// the window in English; in Russian after a change of language in the open window, a
    /// card's name of two lines, the focus on Close after four Tabs (the author's link, the
    /// site's, Copy, Close), Close inside the window.
    #[test]
    fn the_about_window() {
        let mut first = bench(about(build()));
        assert_render_snapshot!(first.harness, "about_1_english");
        let mut second = bench(About {
            graphics: "Some Graphics Card With a Name of Many Words, 4000 of the Newest Series, \
                       Some Interface"
                .to_string(),
            ..about(build())
        });
        russian(&mut second);
        for _ in 0..4 {
            second.harness.press_tab_key(false);
        }
        assert_render_snapshot!(second.harness, "about_2_russian");
        let close = second.harness.get_widget(CLOSE);
        let ends = (close.ctx().window_transform()).transform_rect_bbox(close.ctx().border_box());
        let height = size(&about(build())).1;
        assert!(ends.y1 <= height, "Close ends at {} of {height}", ends.y1);
    }

    /// The PNG of a red square of `width` × `height`.
    fn png(width: u32, height: u32) -> &'static [u8] {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, width, height);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().expect("the header");
        let pixels = [255, 0, 0].repeat((width * height) as usize);
        writer.write_image_data(&pixels).expect("the pixels");
        writer.finish().expect("the file");
        file.leak()
    }

    /// the window of a program shows its own PNG, View's shows the logo, and that of a
    /// program without an icon neither, with the name in its place. An icon that is not a square PNG
    /// of the sides allowed refuses the start.
    #[test]
    fn a_program_shows_its_own_icon_or_none() {
        // The kinds of the icon's widgets, and where the name begins from the top.
        let shown = |icon: Option<Icon>| {
            let about = About {
                icon,
                ..about(build())
            };
            let bench = bench(about);
            let root = bench.harness.root_widget();
            let kinds: Vec<&str> = (root.children().iter())
                .map(|child| child.short_type_name())
                .filter(|kind| *kind != "Label" && *kind != "Link" && *kind != "Button")
                .collect();
            let name = &root.inner().head[0];
            let name = bench.harness.get_widget_with_id(name.id());
            (
                kinds.join(" "),
                name.ctx().window_transform().translation().y,
            )
        };
        let (view, under) = shown(Identity::view().icon);
        assert_eq!(view, "Logo");
        assert_eq!(shown(Some(Icon::png(png(176, 176)))), ("Own".into(), under));
        let (none, top) = shown(None);
        assert_eq!(none, "");
        assert!((LOGO - 4.0..LOGO + 8.0).contains(&top), "the name at {top}");

        for (file, reason) in [
            (&b"GIF89a, and what follows it"[..], "is no PNG"),
            (png(200, 180), "is 200 × 180 pixels, not square"),
            (png(175, 175), "has 175 pixels a side, not 176 to 1024"),
        ] {
            let mut identity = Identity::new("acme-proof", "Acme Proof", "1.2.3");
            identity.icon = Some(Icon::png(file));
            let launch = App::new(identity).launch([].into_iter(), &mut Vec::new());
            let Some(RunError::Start(error)) = launch.err() else {
                panic!("no refusal: {reason}");
            };
            let told = ["id", "reason"].map(|arg| error.get(arg).unwrap_or_default());
            assert_eq!((error.code, told[0]), ("extension.failed", "acme-proof"));
            assert!(told[1].ends_with(reason), "{}", told[1]);
        }
    }

    /// Return pressed and released on what has the focus.
    fn enter(bench: &mut Bench) {
        for state in [KeyState::Down, KeyState::Up] {
            bench
                .harness
                .process_text_event(TextEvent::Keyboard(KeyboardEvent {
                    state,
                    key: Key::Named(NamedKey::Enter),
                    code: Code::Enter,
                    ..KeyboardEvent::default()
                }));
        }
    }

    /// The one action of a press, taken to the window as the driver takes it.
    fn acted(bench: &mut Bench) -> Option<Asked> {
        let (action, widget) = bench.harness.pop_action_erased().expect("a button acts");
        assert!(bench.harness.pop_action_erased().is_none(), "one action");
        let (texts, front) = (bench.shell.texts(), Some(bench.window));
        act(&bench.state, texts, (widget, &action), front)
    }

    /// Return pressed and released on Copy copies the lines in English from the Russian
    /// window and leaves it open; with no build, a development build and no Source; with neither
    /// an author nor a site, neither line.
    #[test]
    fn copy_gives_the_lines_in_english() {
        let bare = About {
            author: None,
            site: None,
            ..about(None)
        };
        let lines = [
            &[LINES[0], "Version 9.8.7", "Development build"],
            &LINES[4..7],
        ];
        for (about, lines, tabs) in [
            (about(build()), LINES.to_vec(), 3),
            (bare, lines.concat(), 1),
        ] {
            let mut bench = bench(about);
            russian(&mut bench);
            for _ in 0..tabs {
                bench.harness.press_tab_key(false);
            }
            enter(&mut bench);
            assert_eq!(acted(&mut bench), Some(Asked::Copy(lines.join("\n"))));
        }
    }

    /// The request to hand `address` to the browser, a failure told in the bench's window.
    fn browse(bench: &Bench, address: &'static str) -> Option<Asked> {
        let window = bench.window;
        let address = address.to_string();
        Some(Asked::Request(WindowRequest::Browse { window, address }))
    }

    /// Each link of View's window clicked, and worked by Return with the focus, which the first
    /// Tab gives the author's name and the second the site's: each time one request, to hand the
    /// link's own address to the browser, a failure told in the
    /// front window.
    #[test]
    fn the_links_ask_the_browser() {
        let links = [
            (AUTHOR_LINK, "https://fisyuk.com", 1),
            (LINK_BUTTON, "https://ifpdf.app", 2),
        ];
        for (tag, address, tabs) in links {
            let mut clicked = bench(about(build()));
            (clicked.harness).mouse_click_on(tag, Some(PointerButton::Primary));
            assert_eq!(acted(&mut clicked), browse(&clicked, address));
            let mut keyed = bench(about(build()));
            for _ in 0..tabs {
                keyed.harness.press_tab_key(false);
            }
            enter(&mut keyed);
            assert_eq!(acted(&mut keyed), browse(&keyed, address));
        }
    }

    /// An author with no site of its own: the name is text, no link, and the first Tab goes to
    /// the site's link.
    #[test]
    fn a_name_with_no_site_is_text() {
        let mut about = about(build());
        if let Some(author) = &mut about.author {
            author.site = None;
        }
        let mut bench = bench(about);
        let render = bench.harness.render_root();
        assert!(render.get_widget_with_tag(AUTHOR_LINK).is_none());
        bench.harness.press_tab_key(false);
        enter(&mut bench);
        assert_eq!(acted(&mut bench), browse(&bench, "https://ifpdf.app"));
    }

    /// `--version` writes the lines of the file, the engine's the one compiled in, then
    /// View's author and site; with no build, a development build and no Source; an identity with
    /// neither author nor site, neither line.
    #[test]
    fn the_file_tells_its_version() {
        let registrar = registrar();
        let mut identity = Identity::new("view", "ifPDF View", "9.8.7");
        let engine = format!("Engine: {}", &ENGINE_REV[..12]);
        let unknown = of_the_file(&identity, registrar.text_tables());
        let expected = [LINES[0], "Version 9.8.7", "Development build", &engine];
        assert_eq!(unknown, expected.join("\n"));
        identity.build = build();
        let known = of_the_file(&identity, registrar.text_tables());
        let expected = [LINES[0], LINES[1], LINES[2], LINES[3], &engine];
        assert_eq!(known, expected.join("\n"));
        let view = Identity::view();
        (identity.author, identity.site) = (view.author, view.site);
        let credited = of_the_file(&identity, registrar.text_tables());
        let expected = [&expected[..], &LINES[7..]].concat();
        assert_eq!(credited, expected.join("\n"));
    }

    /// the build's date names its own month by its own word, in both languages; a month
    /// passed as its number, or a key misspelled, would fall to December, the tables' default.
    #[test]
    fn each_month_is_named() {
        let registrar = registrar();
        for (language, january) in [
            (Language::ENGLISH, "7 January 2026, 09:05"),
            (Language::RUSSIAN, "7 января 2026, 09:05"),
        ] {
            let dates: Vec<String> = (1..=12)
                .map(|month| {
                    let time = format!("2026-{month:02}-07T09:05:00+01:00");
                    let build = Build::read(Some("1"), Some("0123456789ab"), Some(&time));
                    let build = build.expect("a build");
                    let [_, _, date] =
                        head(("x", "1"), Some(&build), registrar.text_tables(), &language);
                    date
                })
                .collect();
            assert_eq!(dates[0], january);
            let distinct: std::collections::BTreeSet<&String> = dates.iter().collect();
            assert_eq!(distinct.len(), 12, "{dates:?}");
        }
    }
}
