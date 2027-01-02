//! The tool of `view.link.points`: clicks that set the
//! points two linked files are aligned by, drags and arrows that move them, the signs of them on the
//! page and the strip of the tool. It changes nothing but by the commands of `session::linked`, which
//! hold the points; the catching is the Tape Measure's.

use std::sync::Arc;

use ifpdf_view_extension::{Shape as Sign, SnapKind, Style as SignStyle};
use ifpdf_view_guests::signs;
use ifpdf_view_qc::snap::{Place, PlaceKind};
use serde_json::json;

use crate::builtin::TAB_SWAP;
use crate::extension::{
    Aim, Button, Content, Invocation, KeyEvent, Mark, Overlay, PointerEvent, PointerKind,
    PointerShape, ReadsWhen, Registrar, Reply, Shape, Space, Style, Text, Tool, ToolContext,
    ToolGate, ToolRead, ToolSpec, ToolView,
};
use crate::keys::Key;
use crate::points::Off;
use crate::registry::{CommandId, Icon};
use crate::session::linked::{
    LINK_MIRROR, LINK_POINT, LINK_POINTS, LINK_POINTS_CLEAR, LINK_TURN, Letter, Shown,
};
use crate::session::{Session, WindowId};
use crate::texts::TextKey;
use crate::units::{in_unit, length};
use crate::view::{View, apply};
use crate::{Error, Units, shortened};

/// A press and release at most this far apart are a click; a press at most [`GRAB`] from a point takes
/// it. Logical pixels, the Tape Measure's.
const CLICK: f64 = 3.0;
const GRAB: f64 = 6.0;
/// How far off a caught end, corner or crossing can be, points.
const CAUGHT: f64 = 0.02;
/// Half the cross at a point, and the way from it to the middle of its letter, logical pixels.
const ARM: f64 = 5.5;
const TO_LETTER: [f64; 2] = [10.0, -10.0];

/// Two crosses, the sign the points have on the page.
pub const POINTS_ICON: Icon = Icon("M7 2V12M2 7H12M17 12V22M12 17H22");
/// The signs of one file, each with its sheet.
const COUNTERCLOCKWISE_ICON: Icon =
    Icon("M21 10H10V21H21ZM16 5C10 2.5 4.5 6 4.5 13M7.5 10.5L4.5 13.5L1.5 10.5");
const CLOCKWISE_ICON: Icon =
    Icon("M3 10H14V21H3ZM8 5C14 2.5 19.5 6 19.5 13M16.5 10.5L19.5 13.5L22.5 10.5");
const MIRROR_ICON: Icon = Icon(
    "M3 3H21V21H3ZM12 1V5M12 8V10.5M12 13.5V16M12 19V23M9 8.5V15.5L5.5 12ZM15 8.5V15.5L18.5 12Z",
);
const CLEAR_ICON: Icon = Icon("M8 3V13M3 8H13M15 15L21 21M21 15L15 21");

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.tool(Box::new(|| Box::new(PointsTool::default())))?;
    r.reads(
        LINK_POINTS.as_str(),
        &[ToolRead::Geometry],
        Some(Arc::new(Snapping)),
    );
    Ok(())
}

/// The painted lines are read only while a point snaps.
struct Snapping;

impl ReadsWhen for Snapping {
    fn wants(&self, session: &Session, _: WindowId, _: ToolRead) -> bool {
        session.points_snap()
    }
}

fn run(id: CommandId, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

fn distance([x, y]: [f64; 2], [to_x, to_y]: [f64; 2]) -> f64 {
    (x - to_x).hypot(y - to_y)
}

/// Where a place on the surface is caught, asked with the page as it stood then.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept {
    window: WindowId,
    page: usize,
    surface: [f64; 2],
    /// The same place of the page, and a logical pixel there, points.
    free: [f64; 2],
    pixel: f64,
    place: Option<Place>,
}

impl Kept {
    fn of(window: WindowId, view: &View, surface: [f64; 2]) -> Option<Kept> {
        Some(Kept {
            window,
            page: view.page(),
            surface,
            free: view.page_point(surface)?,
            pixel: 1.0 / view.scale(),
            place: None,
        })
    }

    /// The same question, whatever its answer.
    fn asks(&self, other: &Kept) -> bool {
        Kept {
            place: None,
            ..*self
        } == Kept {
            place: None,
            ..*other
        }
    }
}

/// A press of the primary button.
#[derive(Clone, Copy, Debug)]
struct Press {
    window: WindowId,
    page: usize,
    at: [f64; 2],
    /// The point it took; none where it is to set one.
    took: Option<Took>,
}

/// A point a press takes: a whole one, or with no letter the half one of this file.
#[derive(Clone, Copy, Debug)]
struct Took {
    letter: Option<Letter>,
    /// Where it stands on the surface.
    stands: [f64; 2],
}

/// Where the arrows of the keyboard have put the pointer, and the step.
#[derive(Clone, Copy, Debug)]
struct Nudged {
    at: [f64; 2],
    step: f64,
    /// They began with no point there and move the aim alone.
    alone: bool,
}

/// The tool. What it holds is of one press: the points are the session's.
#[derive(Default)]
struct PointsTool {
    press: Option<Press>,
    kept: Option<Kept>,
    nudged: Option<Nudged>,
}

/// The points of the page shown, and where they stand on the surface.
fn standing(session: &Session, window: WindowId) -> Vec<(Shown, [f64; 2])> {
    let Some(view) = session.view(window) else {
        return Vec::new();
    };
    let points = session.points_shown(window).into_iter();
    let stands = |of: Shown| Some((of, view.area_point(view.untold(of.at))?));
    points.filter_map(stands).collect()
}

/// The point a press at `at` takes, the nearest within [`GRAB`]; the half one of two at one place.
fn grabbed(session: &Session, window: WindowId, at: [f64; 2]) -> Option<Took> {
    let points = standing(session, window).into_iter().rev();
    let near = points.map(|(of, stands)| (distance(stands, at), of, stands));
    let (_, of, stands) =
        (near.filter(|(far, ..)| *far <= GRAB)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(Took {
        letter: of.whole.then_some(of.letter),
        stands,
    })
}

impl PointsTool {
    /// The press going on, while the page under it is the one it was made on.
    fn pressed(&self, window: WindowId, view: &View) -> Option<Press> {
        self.press
            .filter(|press| press.window == window && press.page == view.page())
    }

    /// Whether the pointer at `at` is still where `press` was made, but for a click's shake; a place
    /// an arrow brought is meant.
    fn clicks(&self, press: &Press, at: [f64; 2]) -> bool {
        let way = distance(press.at, at);
        match self.nudged {
            Some(nudged) if nudged.at == at => way < nudged.step / 2.0,
            _ => way <= CLICK,
        }
    }

    /// Whether a point at `at` would be caught: nothing is taken there, or the one taken is moved.
    fn sets(&self, session: &Session, window: WindowId, view: &View, at: [f64; 2]) -> bool {
        match self.pressed(window, view) {
            Some(press) if press.took.is_some() => !self.clicks(&press, at),
            _ => view.user_point(at).is_some() && grabbed(session, window, at).is_none(),
        }
    }

    /// Asks what the place under the pointer is caught by, where a point would be put there.
    fn ask(&mut self, session: &Session, window: WindowId, e: &PointerEvent) {
        let at = [e.surface.x, e.surface.y];
        let kept = session.view(window).and_then(|view| {
            let asked = Kept::of(window, view, at);
            asked.filter(|_| self.sets(session, window, view, at))
        });
        let Some(mut asked) = kept else {
            self.kept = None;
            return;
        };
        if e.kind != PointerKind::Move && self.kept.is_some_and(|kept| kept.asks(&asked)) {
            return;
        }
        let nudged = self.nudged.is_some_and(|nudged| nudged.at == at);
        if !e.mods.primary && session.points_snap() && !nudged {
            asked.place = session.snap_place(window, asked.free, None);
        }
        self.kept = Some(asked);
    }

    /// The place a point put at `at` gets, points of the page shown, and how far off it can be; what
    /// is caught, with its sign.
    fn place(&self, window: WindowId, view: &View, at: [f64; 2]) -> Option<([f64; 2], f64)> {
        let free = Kept::of(window, view, at)?;
        let caught = self.caught(window, view, at);
        let error = match caught.map(|place| place.kind) {
            Some(PlaceKind::End | PlaceKind::Corner | PlaceKind::Crossing) => CAUGHT,
            Some(PlaceKind::Line) | None => free.pixel,
        };
        let place = caught.map_or(free.free, |place| place.at);
        // On the page, or as far beside it as the window shows its copies. At an angle the page is held to
        // by its own edges and not by the box about it.
        let [left, top, right, bottom] = view.upright_stage()?;
        let [x, y] = view.upright_point(place)?;
        if (left..=right).contains(&x) && (top..=bottom).contains(&y) {
            return Some((place, error));
        }
        let held = [x.clamp(left, right), y.clamp(top, bottom)];
        let place =
            (view.askew()).map_or(held, |askew| apply(askew.tilt.affine(askew.sides), held));
        Some((place, error))
    }

    fn caught(&self, window: WindowId, view: &View, at: [f64; 2]) -> Option<Place> {
        let asked = Kept::of(window, view, at)?;
        self.kept.filter(|kept| kept.asks(&asked))?.place
    }

    /// The command that puts the point `letter`, or the half one, at `at` of the surface.
    fn put(
        &self,
        window: WindowId,
        view: &View,
        letter: Option<Letter>,
        at: [f64; 2],
    ) -> Option<Invocation> {
        let (place, error) = self.place(window, view, at)?;
        let (page, at) = (view.page(), view.told(place));
        let settings = match letter {
            Some(letter) => json!({ "page": page, "at": at, "error": error, "letter": letter }),
            None => json!({ "page": page, "at": at, "error": error }),
        };
        Some(run(LINK_POINT, settings))
    }

    fn release(&mut self, session: &Session, window: WindowId, at: [f64; 2]) -> Reply {
        let Some(press) = self.press.take() else {
            return Reply::Ignored;
        };
        let view = session.view(window);
        let Some(view) = view.filter(|view| press.window == window && press.page == view.page())
        else {
            return Reply::Handled;
        };
        let clicks = self.clicks(&press, at);
        let put = match press.took {
            // A click sets a point where it was pressed: the place its sign showed.
            None if clicks => {
                let kept = self.kept.take();
                self.kept = kept.filter(|kept| kept.surface == press.at);
                self.put(window, view, None, press.at)
            }
            Some(took) if !clicks => self.put(window, view, took.letter, at),
            _ => None,
        };
        self.kept = None;
        put.map_or(Reply::Handled, Reply::Run)
    }

    /// An arrow's step while the deeper zoom shows the point: the point at the pointer
    /// goes by the step; one that is caught goes from there; else the pointer goes alone.
    fn nudge(
        &mut self,
        session: &Session,
        window: WindowId,
        at: [f64; 2],
        by: ([f64; 2], bool),
    ) -> Reply {
        let ([dx, dy], takes) = by;
        let Some(view) = session.view(window) else {
            return Reply::Ignored;
        };
        let step = dx.abs().max(dy.abs());
        let alone = self
            .nudged
            .is_some_and(|nudged| nudged.alone && nudged.at == at);
        let took = (takes && !alone && self.press.is_none()).then(|| grabbed(session, window, at));
        let took = took.flatten();
        let caught = || view.area_point(self.caught(window, view, at)?.at);
        let from = took.map(|took| took.stands).or_else(caught);
        let to = from.map_or([at[0] + dx, at[1] + dy], |[x, y]| [x + dx, y + dy]);
        if from.is_some() && view.user_point(to).is_none() {
            return Reply::Handled;
        }
        self.kept = None;
        self.nudged = Some(Nudged {
            at: to,
            step,
            alone: took.is_none() && self.press.is_none(),
        });
        match (took, from) {
            (Some(took), _) => Reply::Nudged {
                at: to,
                run: self.put(window, view, took.letter, to),
            },
            (None, Some(_)) => Reply::Nudged { at: to, run: None },
            (None, None) => Reply::Ignored,
        }
    }

    /// The signs on the page: each point, and what a point put now is caught by.
    fn signs(&self, session: &Session, window: WindowId) -> Option<Vec<Mark>> {
        let view = session.view(window)?;
        let pointer = view.pointer_at().map(|(at, _)| at);
        let press = self.pressed(window, view);
        let moved = press
            .zip(pointer)
            .filter(|(press, at)| !self.clicks(press, *at));
        let moved = moved.and_then(|(press, at)| Some((press.took?, at)));
        let mut marks = Vec::new();
        for (of, mut stands) in standing(session, window) {
            if let Some((_, at)) =
                moved.filter(|(took, _)| took.letter == of.whole.then_some(of.letter))
            {
                let (place, _) = self.place(window, view, at)?;
                stands = view.area_point(place)?;
            }
            marks.extend(signs_of(&of, stands));
        }
        if let Some(caught) = pointer.and_then(|at| self.caught(window, view, at)) {
            let kind = match caught.kind {
                PlaceKind::End => SnapKind::End,
                PlaceKind::Corner => SnapKind::Corner,
                PlaceKind::Crossing => SnapKind::Crossing,
                PlaceKind::Line => SnapKind::Line,
            };
            let signs = signs::sign(kind, view.area_point(caught.at)?, SignStyle::Measure);
            marks.extend(
                signs
                    .into_iter()
                    .filter_map(|sign| surface(shape_of(sign.shape)?)),
            );
        }
        Some(marks)
    }
}

fn surface(shape: Shape) -> Option<Mark> {
    Some(Mark {
        space: Space::Surface,
        shape,
        style: Style::Measure,
    })
}

/// The shapes a sign has, as the page draws them.
fn shape_of(sign: Sign) -> Option<Shape> {
    match sign {
        Sign::Line(from, to) => Some(Shape::Line(from, to)),
        Sign::Polygon(corners) => Some(Shape::Polygon(corners)),
        Sign::Rectangle {
            left,
            bottom,
            right,
            top,
        } => Some(Shape::Rectangle {
            left,
            bottom,
            right,
            top,
        }),
        _ => None,
    }
}

/// A point's cross at `at` of the surface and its letter beside it.
fn signs_of(of: &Shown, at: [f64; 2]) -> impl Iterator<Item = Mark> {
    let [x, y] = at;
    let letter = Shape::Letter {
        at: [x + TO_LETTER[0], y + TO_LETTER[1]],
        letter: Text::Key(TextKey::message(letter_key(of.letter))),
        whole: of.whole,
    };
    let shapes = [
        Shape::Line([x - ARM, y], [x + ARM, y]),
        Shape::Line([x, y - ARM], [x, y + ARM]),
        letter,
    ];
    shapes.into_iter().filter_map(surface)
}

fn letter_key(letter: Letter) -> &'static str {
    match letter {
        Letter::A => "points-letter-a",
        Letter::B => "points-letter-b",
    }
}

impl Tool for PointsTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            id: LINK_POINTS.as_str(),
            chord: None,
            icon: POINTS_ICON,
            toolbar: None,
            shape: PointerShape::Cross,
        }
    }

    fn gate(&self) -> Option<ToolGate> {
        Some(Arc::new(|session, window| {
            session.command_available(window, LINK_POINTS.as_str())
        }))
    }

    fn pointer(&mut self, cx: &mut ToolContext<'_>, e: &PointerEvent) -> Reply {
        let (session, window) = (cx.session(), cx.window());
        let at = [e.surface.x, e.surface.y];
        if let PointerKind::Nudge { dx, dy, takes } = e.kind {
            return self.nudge(session, window, at, ([dx, dy], takes));
        }
        if let PointerKind::Wheel { .. } = e.kind {
            return crate::viewing::wheel(cx, e);
        }
        if self.nudged.is_some_and(|nudged| nudged.at != at) {
            self.nudged = None;
        }
        let primary = e.button == Some(Button::Primary);
        match e.kind {
            PointerKind::Down if primary => {
                self.press = None;
                self.ask(session, window, e);
                let Some(view) = session.view(window) else {
                    return Reply::Ignored;
                };
                let took = grabbed(session, window, at);
                if took.is_none() && view.user_point(at).is_none() {
                    return Reply::Ignored;
                }
                self.press = Some(Press {
                    window,
                    page: view.page(),
                    at,
                    took,
                });
                Reply::Handled
            }
            PointerKind::Move => {
                // What a press is to set stays caught as it was pressed.
                let waits = self
                    .press
                    .is_some_and(|press| press.took.is_none() && self.clicks(&press, at));
                if !waits {
                    self.ask(session, window, e);
                }
                Reply::Handled
            }
            PointerKind::Up if primary => {
                if self.press.is_some_and(|press| press.took.is_some()) {
                    self.ask(session, window, e);
                }
                self.release(session, window, at)
            }
            PointerKind::Leave => {
                (self.press, self.kept) = (None, None);
                Reply::Handled
            }
            _ => Reply::Ignored,
        }
    }

    /// Esc takes a point set in one file and in no other yet.
    fn key(&mut self, cx: &mut ToolContext<'_>, e: &KeyEvent) -> Reply {
        if e.key == Key::Escape && cx.session().half_point(cx.window()) {
            return Reply::Run(run(LINK_POINTS_CLEAR, json!({ "half": true })));
        }
        Reply::Ignored
    }

    fn shape(&self, cx: &ToolView<'_>) -> PointerShape {
        let (session, window) = (cx.session(), cx.window());
        let pointer = session.view(window).and_then(View::pointer_at);
        let over = pointer.is_some_and(|(at, _)| grabbed(session, window, at).is_some());
        let taken = self.press.is_some_and(|press| press.took.is_some());
        match taken || self.press.is_none() && over {
            true => PointerShape::Move,
            false => PointerShape::Cross,
        }
    }

    fn overlay(&self, cx: &ToolView<'_>, out: &mut Overlay) {
        let signs = self.signs(cx.session(), cx.window());
        (signs.into_iter().flatten()).for_each(|mark| out.push(mark));
    }

    fn options(&self, cx: &ToolView<'_>) -> Option<Content> {
        Some(strip(cx.session(), cx.window()))
    }

    fn aim(&self, cx: &ToolView<'_>) -> Aim {
        let (session, window) = (cx.session(), cx.window());
        let aimed = || {
            let view = session.view(window)?;
            let (at, _) = view.pointer_at()?;
            let took = match self.pressed(window, view) {
                Some(press) => press.took.filter(|_| self.clicks(&press, at)),
                None => grabbed(session, window, at),
            };
            if let Some(took) = took {
                return view.user_point(took.stands);
            }
            let (place, _) = self.place(window, view, at)?;
            view.user_point(at)
                .and_then(|_| view.user_point(view.area_point(place)?))
        };
        aimed().map_or(Aim::Away, |point| Aim::At { point, line: None })
    }
}

/// The strip under the comparison bar: the switch of the snapping, this file turned by a quarter, to an
/// angle or mirrored, Remove Points, and under them what to do next or how the two stand (9).
fn strip(session: &Session, window: WindowId) -> Content {
    let snaps = session.points_snap();
    let press = |icon: Icon, label: &str, run: Invocation, on: bool| Content::Press {
        icon,
        label: Text::Key(TextKey::message(label)),
        enabled: session.command_available(window, &run.id),
        run,
        on,
    };
    let mirrored = (session.view(window)).is_some_and(|view| view.orientation().mirrored());
    let quarters = [
        Content::Toggle {
            label: Text::Key(TextKey::message("points-snap")),
            on: snaps,
            run: run(LINK_POINTS, json!({ "snap": !snaps })),
            enabled: true,
            hint: None,
        },
        press(
            COUNTERCLOCKWISE_ICON,
            "points-counterclockwise",
            run(LINK_TURN, json!({ "quarters": -1 })),
            false,
        ),
        press(
            CLOCKWISE_ICON,
            "points-clockwise",
            run(LINK_TURN, json!({ "quarters": 1 })),
            false,
        ),
    ];
    let rest = [
        press(
            MIRROR_ICON,
            "points-mirror",
            run(LINK_MIRROR, json!({ "mirrored": !mirrored })),
            mirrored,
        ),
        press(
            CLEAR_ICON,
            "points-clear",
            run(LINK_POINTS_CLEAR, json!({})),
            false,
        ),
    ];
    Content::Bar {
        needed: (quarters.into_iter())
            .chain(crate::viewing::angle(session, window))
            .chain(rest)
            .collect(),
        last: None,
        under: vec![Content::Label(line(session, window))],
    }
}

/// A number with at most two decimals and no more than it needs.
fn short(number: f64) -> String {
    let text = format!("{number:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A small angle left over as it is told: in tenths, and under one of them in hundredths.
pub(crate) fn degrees_told(degrees: f64) -> String {
    match (degrees * 10.0).round() / 10.0 {
        0.0 => short(degrees),
        tenths => short(tenths),
    }
}

/// The line of the strip by what is set.
fn line(session: &Session, window: WindowId) -> Text {
    let names = session.numbered(|name| shortened(name.unwrap_or_default()));
    let name = |of: WindowId| {
        let mut named = names.iter().filter(|(id, _)| *id == of);
        named
            .next()
            .map(|(_, name)| name.clone())
            .unwrap_or_default()
    };
    let say = |id: String, args: Vec<(&'static str, String)>| match args.is_empty() {
        true => Text::Key(TextKey::message(id)),
        false => Text::Message {
            key: TextKey::message(id),
            args,
        },
    };
    let others = session.linked_with(window);
    let other = match others.as_slice() {
        [other] => Some(name(*other)),
        _ => None,
    };
    // In the one other file by its name, in one of several with none.
    let there = |id: &str, mut args: Vec<(&'static str, String)>| match &other {
        Some(other) => {
            args.push(("name", other.clone()));
            say(id.to_string(), args)
        }
        None => say(format!("{id}-many"), args),
    };
    let shown = session.points_told(window);
    if let Some((half, near)) = shown.half {
        let letter = letter_key(half.letter).trim_start_matches("points-letter-");
        if near {
            return say("points-near".to_string(), Vec::new());
        }
        if !half.here {
            return say(format!("points-{letter}-here"), Vec::new());
        }
        let hidden = others
            .iter()
            .any(|other| session.hidden_behind(window, *other));
        let keys = session.shortcuts();
        let key = (keys.of_command(TAB_SWAP.as_str())).filter(|_| hidden);
        let key = key.map(|chord| keys.chord_text(chord, keys.platform()));
        return match key {
            Some(key) => there(&format!("points-{letter}-half-press"), vec![("key", key)]),
            None => there(&format!("points-{letter}-half"), Vec::new()),
        };
    }
    let Some(points) = shown.points else {
        return there("points-none", Vec::new());
    };
    if points.b.is_none() {
        return say("points-a".to_string(), Vec::new());
    }
    match points.off() {
        Some(Off::ByA(far)) => {
            let unit = session.units();
            let far = length(far, unit);
            // A length from 10 on needs no parts.
            let whole = far
                .parse::<f64>()
                .ok()
                .filter(|far| *far >= 10.0 && unit != Units::Inches);
            let far = whole.map_or(far, |far| format!("{far:.0}"));
            in_unit("points-by-a", unit, vec![("d", far)])
        }
        Some(Off::Askew { degrees, each }) => {
            let unit = session.units();
            in_unit(
                "points-askew",
                unit,
                vec![("a", degrees_told(degrees)), ("d", length(each, unit))],
            )
        }
        None => {
            let [first, second] = points.files;
            // How the second file's artwork lies to the first's.
            let (size, turn) = (1.0 / points.stand.size, points.stand.turn.undone());
            let mut id = "points-both".to_string();
            let mut args = Vec::new();
            if points.stand.size != 1.0 {
                id.push_str("-size");
                args.push(("percent", short(size * 100.0)));
                args.push(("first", name(first)));
            }
            let turned = points.turned_by();
            if turned != "0" {
                id.push_str("-turn");
                args.push(("a", turned));
            }
            if turn.mirrored() {
                id.push_str("-mirror");
            }
            if !args.is_empty() || turn.mirrored() {
                args.push(("name", name(second)));
            }
            say(id, args)
        }
    }
}
