//! The document window with no display: what View's own tests of the window stand on, and by its
//! public methods a program's tests of what its extensions put into the window.
//!

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once};
use std::time::Duration;

pub(crate) use ifpdf_ui::testing::rect_in;
#[cfg(test)]
pub(crate) use ifpdf_ui::testing::{nodes_of, reader};
use ifpdf_view_commands::{
    AppWindow, Button, Chord, Error, Invocation, Key, KeyEvent, Layout, Mods, Registrar, Session,
    Shortcuts, Texts, WindowId, WindowRequest,
};
use ifpdf_view_drawing::{EngineRender, Render};
#[cfg(test)]
use masonry::accesskit::{Node, NodeId, Role};
use masonry::core::keyboard::{Code, Key as Logical, KeyState};
use masonry::core::pointer::{
    PointerButtonEvent, PointerEvent, PointerGesture, PointerGestureEvent, PointerState,
    PointerUpdate,
};
use masonry::core::{
    DefaultProperties, ErasedAction, KeyboardEvent, Modifiers, PointerButton, TextEvent, Widget,
    WidgetId, WidgetRef,
};
use masonry::dpi::PhysicalPosition;
use masonry::kurbo::{Point, Rect, Vec2};
use masonry::peniko::Color;
use masonry_testing::{PRIMARY_MOUSE, TestHarness, TestHarnessParams};
use serde_json::Value;
use tracing::level_filters::LevelFilter;

use crate::App;
use crate::content::Bound;
#[cfg(test)]
use crate::content::{Ran, Read};
use crate::frame::{
    self, Focus as _, FrameRoot, FrameState, SIDE_SCROLL, Spot, frame, input_of, meant_for, refresh,
};
use crate::half_typed;
use crate::inner::fields::gives_text;
use crate::keys::{Presses, TextMenu};
use crate::menu::Platform;
use crate::panel_window::{self, PanelRoot};
use crate::program_log;
use crate::renderer::{by_card, composed};
use crate::settings_window::{self, SettingsRoot};
#[cfg(test)]
use crate::shell::FrameShown;
use crate::shell::groups::Came;
use crate::shell::{Input, OpenFrom, Shell};
use crate::store::Store;
use crate::view;
use crate::view_kinds::ViewBound;
use crate::widgets::amount::{Amount, Typed};
use crate::widgets::combo_box::{ComboBox, ComboList, Listed};
use crate::widgets::picture::PictureView;
use crate::widgets::thumbnails::Grid;
use crate::windows::{KeyRoute, Kind, Route, Windows};

/// The toy of a format that gives a PDF, with remarks about it.
#[cfg(test)]
#[path = "../../ifpdf-view-commands/tests/wrapped/mod.rs"]
pub(crate) mod wrapped;

/// A document window with no display. It stands for a program: an [`App`], registered as the
/// program registers it. The frame is made as on Linux, so its pictures are the same everywhere.
///
/// It never reads or writes what the user has: the settings, the arrangement, the recent files,
/// the tiles kept on the disk, the timing logs and the outside extensions, though the program's
/// id be that of an installed View. What a program keeps on the disk, a bench keeps in a folder of
/// its own under the system's temporary one; it is empty at the start and goes with the bench.
pub struct Bench {
    pub(crate) harness: TestHarness<FrameRoot>,
    pub(crate) shell: Shell,
    pub(crate) window: WindowId,
    pub(crate) state: FrameState,
    /// The panels' own windows, as [`Session::panel_window`] said after the last act.
    panels: Vec<Panel>,
    /// The document windows but this one ([`Bench::go_to`]).
    behind: Vec<Behind>,
    settings: Option<Settings>,
    /// What was asked of the program's window since [`Bench::asked`].
    asked: Vec<WindowRequest>,
    /// Enter and Space pressed and not let go of, of whichever window has the keys.
    presses: Presses,
    /// How long the key of a swap of files is held when it is let go.
    pub(crate) held: Duration,
    /// The type of the widget that acted last.
    acted: Option<&'static str>,
    size: (u32, u32),
    scale: f64,
    /// After the shell, which writes there until it is dropped; none: nothing is kept.
    _folder: Option<Own>,
}

/// A panel's own window with no display, beside the document window's.
struct Panel {
    harness: TestHarness<PanelRoot>,
    state: panel_window::State,
}

/// A document window behind the one the calls go on in: the bench's fields of the same names.
struct Behind {
    harness: TestHarness<FrameRoot>,
    window: WindowId,
    state: FrameState,
    panels: Vec<Panel>,
}

/// The settings window with no display.
struct Settings {
    harness: TestHarness<SettingsRoot>,
    state: settings_window::State,
}

/// The settings window ([`Bench::settings`]) at its size in the program, on the display of the
/// document window. A call panics once it is closed.
pub struct SettingsBench<'a> {
    bench: &'a mut Bench,
}

/// The own window of a panel ([`Bench::panel_window`]), at its first size, on the display of the
/// document window. A call panics once the window is closed.
pub struct PanelBench<'a> {
    bench: &'a mut Bench,
    panel: &'static str,
}

/// The document's area as drawn ([`Bench::surface`]).
pub struct SurfacePicture {
    /// The sides in pixels of the display.
    pub size: [u32; 2],
    /// Three bytes a pixel, row by row.
    pub rgb: Vec<u8>,
    /// Where the page's top left corner stands, in pixels from the area's; off it where the page is
    /// larger than the area.
    pub corner: [f64; 2],
    /// Pixels of the display on an inch of the page.
    pub ppi: f64,
}

/// A widget of a window; gone once what holds it is built anew.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub(crate) widget: WidgetId,
    /// Where it is pressed.
    share: [f64; 2],
    /// The row or the place of the open list `widget` that is meant, not all of it.
    part: Option<Listed>,
}

impl Found {
    #[cfg(test)]
    pub(crate) fn widget(self) -> WidgetId {
        self.widget
    }

    fn new(widget: WidgetId) -> Found {
        let (share, part) = ([0.5, 0.5], None);
        Found {
            widget,
            share,
            part,
        }
    }

    /// The same widget, pressed at a place in shares of its sides, 0, 0 its top left corner; without
    /// this call the middle. Every call of the pointer starts there.
    pub fn at(self, share: [f64; 2]) -> Found {
        Found { share, ..self }
    }
}

/// The calls that are the same in the document window, a panel's own and the settings window.
macro_rules! acts {
    () => {
        /// At the place found, by the primary button. Every call of the pointer panics where the
        /// widget is not what stands there: scrolled out of its panel, or covered.
        #[track_caller]
        pub fn click(&mut self, at: Found) {
            self.click_by(at, Button::Primary, Mods::NONE);
        }

        /// `click` by another button or with keys held.
        #[track_caller]
        pub fn click_by(&mut self, at: Found, button: Button, mods: Mods) {
            let place = self.reach(at);
            self.pressing(true);
            press_at(self.harness(), place, button, mods, 1);
            self.settle();
            self.pressing(false);
        }

        /// A click and a press counted second.
        #[track_caller]
        pub fn double_click(&mut self, at: Found) {
            let place = self.reach(at);
            for count in [1, 2] {
                self.pressing(true);
                press_at(self.harness(), place, Button::Primary, false, count);
                self.settle();
                self.pressing(false);
            }
        }

        /// The pointer moved to the place found, nothing pressed.
        #[track_caller]
        pub fn hover(&mut self, at: Found) {
            self.reach(at);
            self.settle();
        }

        /// From the place found by `by` logical pixels, right and down, in one step.
        #[track_caller]
        pub fn drag(&mut self, from: Found, by: [f64; 2]) {
            let place = self.reach(from);
            drag_from(self.harness(), place, Vec2::new(by[0], by[1]));
            self.settle();
        }

        /// Pressed at the place found, moved by each step in turn and settled after each, so that
        /// what the extension answers stands before the next one; then let go.
        #[track_caller]
        pub fn drag_by(&mut self, from: Found, steps: &[[f64; 2]], button: Button, mods: Mods) {
            let mut place = self.reach(from);
            down_at(self.harness(), place, button, mods, 1);
            for [right, down] in steps {
                place += Vec2::new(*right, *down);
                held_to(self.harness(), place, button, mods);
                self.settle();
            }
            up_at(self.harness(), place, button, mods, 1);
            self.settle();
        }

        /// The button pressed at the place found and held: what a test runs meanwhile, a command
        /// that brings another picture, stands before [`let_go`](Self::let_go). The bench keeps
        /// nothing between the two.
        #[track_caller]
        pub fn hold(&mut self, at: Found, button: Button, mods: Mods) {
            let place = self.reach(at);
            down_at(self.harness(), place, button, mods, 1);
            self.settle();
        }

        /// The button of a [`hold`](Self::hold) let go at the place found, the pointer moved there.
        #[track_caller]
        pub fn let_go(&mut self, at: Found, button: Button, mods: Mods) {
            let place = self.reach_by(at, Some((button, mods)));
            up_at(self.harness(), place, button, mods, 1);
            self.settle();
        }

        /// The wheel turned over the place found: what is under it moves by `by` logical pixels,
        /// so a page moves up by a negative second one.
        #[track_caller]
        pub fn wheel(&mut self, at: Found, by: [f64; 2]) {
            self.reach(at);
            self.harness().mouse_wheel(Vec2::new(by[0], by[1]));
            self.settle();
        }

        /// Two fingers on a trackpad: the factor's change, 0.1 for 10 % larger.
        #[track_caller]
        pub fn pinch(&mut self, at: Found, by: f64) {
            let place = self.reach(at);
            let harness = self.harness();
            let state = mouse(harness, place, None, false, 0);
            harness.process_pointer_event(PointerEvent::Gesture(PointerGestureEvent {
                pointer: PRIMARY_MOUSE,
                gesture: PointerGesture::Pinch(by as f32),
                state,
            }));
            self.settle();
        }

        /// Text, or a key with no modifier, to what has the focus.
        pub fn type_text(&mut self, text: &str) {
            self.harness().keyboard_type_chars(text);
            self.settle();
        }

        pub fn key(&mut self, key: Key) {
            self.key_by(key, Mods::NONE);
        }

        /// `key` with keys held: a chord of the program runs its command, one of a field is the
        /// field's.
        pub fn key_by(&mut self, key: Key, mods: Mods) {
            let (code, logical) = pressed(key, mods.shift);
            for event in strokes(code, &logical, mods) {
                self.key_event(event);
            }
        }

        /// The fields whose list runs `id` with `settings` by a row or a place, from the top down,
        /// the list open or not: a field typed into, as its text area, or a choice.
        pub fn with_list(&self, id: &str, settings: &Value) -> Vec<Found> {
            with_list(self.tree(), id, settings)
        }

        /// Opens the list of the field `at` by its arrow; `find` then gives its rows and places. An
        /// open one stays. Panics where the field has no list or an empty one.
        #[track_caller]
        pub fn open_list(&mut self, at: Found) {
            let (field, open) = arrow_of(self.tree(), at)
                .unwrap_or_else(|| panic!("{} has no list, or an empty one", self.name(at)));
            if !open {
                self.click(field);
            }
        }

        /// How many images a picture has taken since it was built. Each goes to the graphics card
        /// anew; a guest that answers with the image it answered with before adds none.
        pub fn images(&mut self, picture: Found) -> usize {
            let widget = self.harness().get_widget_with_id(picture.widget);
            let picture = widget.downcast::<PictureView>().expect("a picture");
            picture.inner().made
        }

        /// The pointer moved to the place found; where that is. The widget, or one inside it, is
        /// what the toolkit finds there.
        #[track_caller]
        fn reach(&mut self, at: Found) -> Point {
            self.reach_by(at, None)
        }

        /// The same with the button of `held` down.
        #[track_caller]
        fn reach_by(&mut self, at: Found, held: Option<(Button, Mods)>) -> Point {
            let harness = self.harness();
            assert!(
                harness.try_get_widget_with_id(at.widget).is_some(),
                "the widget is gone, what held it is built anew: find it again"
            );
            let sides = sides(harness, at);
            let [across, down] = at.share;
            let place = sides.origin() + Vec2::new(across * sides.width(), down * sides.height());
            match held {
                Some((button, mods)) => held_to(harness, place, button, mods),
                None => harness.mouse_move(place),
            }
            let widget = harness.get_widget_with_id(at.widget);
            // A button whose words may be cut stands in a widget that takes the pointer for it.
            let root = harness.root_widget();
            let under = root.as_dyn().find_widget_under_pointer(place);
            let for_it = under.and_then(crate::content::button_of_bare) == Some(at.widget);
            if !widget.ctx().has_hovered() && !for_it {
                let what = self.name(at);
                panic!("{what} is not what stands at {place}: scrolled out, or covered");
            }
            place
        }
    };
}

/// A folder of a bench's own, deleted with it.
pub(crate) struct Own(PathBuf);

impl Own {
    fn new() -> Own {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let name = format!("ifpdf-view-bench-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        // A process of the same number before this one may have been killed.
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("the bench's folder");
        Own(folder)
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Bench {
    /// The window of a program, a [`Program`](crate::Program) of this crate too, whose middle is a
    /// panel. `size` in logical pixels, on a display of `scale`. Panics with the refusal of the start.
    pub fn new(app: impl Into<App>, size: (u32, u32), scale: f64) -> Bench {
        let app = app.into();
        if let Some(error) = app.refused {
            panic!("the start is refused: {error}");
        }
        let (name, render) = (app.identity.name, Arc::new(EngineRender));
        bench_at(&name, app.registrar, render, size, scale, Some(Own::new()))
    }

    pub fn session(&self) -> &Session {
        self.shell.session()
    }

    pub fn window(&self) -> WindowId {
        self.window
    }

    /// Panics in a window made of parts, as every call here does that needs a page.
    #[track_caller]
    pub fn open(&mut self, file: &Path) {
        self.needs_page();
        let path = file.to_str().expect("a Unicode path");
        self.shell.run(self.window, Invocation::open_path(path));
        self.settle();
    }

    /// Opens `file` in a new tab of the window, as a second file opened there gets one, and turns
    /// to it.
    #[track_caller]
    pub fn open_tab(&mut self, file: &Path) {
        self.needs_page();
        let tab = self.shell.session_mut().open_tab(self.window);
        self.shell.session_mut().turn(tab);
        self.settle();
        self.open(file);
    }

    /// The files of one drop on the window. Of several documents each opens in a window of its own,
    /// the first here if the window is empty.
    pub fn drop_files(&mut self, files: &[PathBuf]) {
        let came = Came::new(files.to_vec(), OpenFrom::Drop);
        let group = self.shell.group(self.window, came);
        let mut together = self.shell.open_here(self.window, &group);
        let mut empty = self.shell.is_empty(self.window);
        for part in &group.parts {
            let (window, made) = match std::mem::take(&mut empty) {
                true => (self.window, false),
                false => (self.shell.open_window(), true),
            };
            let from = OpenFrom::Drop;
            (self.shell).open_part(window, made, part, from, &mut together);
        }
        self.shell.keep(together);
        self.settle();
    }

    pub fn run(&mut self, id: &str, settings: Value) {
        let id = id.to_string();
        let input = Input::Run(Invocation { id, settings });
        self.shell.input(self.window, input);
        self.settle();
    }

    /// What was asked of the program's window since the last question, in order, what the bench does
    /// itself included: it shows the settings window. No dialog opens and no address is browsed; a
    /// test runs the invocation of an [`WindowRequest::OpenFile`] or a [`WindowRequest::SaveFile`]
    /// with a path of its own, as the dialog would.
    pub fn asked(&mut self) -> Vec<WindowRequest> {
        take_asked(self);
        std::mem::take(&mut self.asked)
    }

    /// Another document window, empty, as `window.new` makes it; the calls go on in it.
    pub fn new_window(&mut self) -> WindowId {
        let window = self.shell.open_window();
        let (harness, state) = {
            let session = self.shell.session();
            document_window(self.shell.texts(), session.middle(), self.size, self.scale)
        };
        self.behind.push(Behind {
            harness,
            window,
            state,
            panels: Vec::new(),
        });
        self.go_to(window);
        window
    }

    /// Brings a document window to the front; the calls go on in it.
    #[track_caller]
    pub fn go_to(&mut self, window: WindowId) {
        if window != self.window {
            let at = self.behind.iter().position(|other| other.window == window);
            self.swap(at.expect("a document window of this bench"));
        }
        self.shell.set_front(window);
        self.shell.focus_on(window, None);
        self.shell.focused(window);
        self.settle();
    }

    /// The window `at` of those behind in the place of the one the calls go on in.
    fn swap(&mut self, at: usize) {
        let other = &mut self.behind[at];
        std::mem::swap(&mut self.harness, &mut other.harness);
        std::mem::swap(&mut self.window, &mut other.window);
        std::mem::swap(&mut self.state, &mut other.state);
        std::mem::swap(&mut self.panels, &mut other.panels);
    }

    /// Until no job runs, no command waits and no widget acts. Every call here ends so.
    ///
    /// # Panics
    ///
    /// Where a widget acts at each refresh, as a guest's whose column is made anew each time with
    /// something that acts as it is built: the message names the widget and the last command run.
    pub fn settle(&mut self) {
        // A tab turned holds the session's polls until the window shows it: the driver's round
        // follows the tabs first.
        follow_tabs(self);
        let mut turns = Turns::default();
        apply_by(self, &mut turns);
        pump_by(self, &mut turns);
        self.shell.save_arrangement();
        // What a test then reads of the settings is written.
        let far = std::time::Instant::now() + std::time::Duration::from_secs(60);
        self.shell.finish_arrangement(far);
    }

    /// The widgets that run `id` with `settings`, those of one section from the top down: a
    /// button, a row by its click, a swatch, a field, a slider, a graph by a mark. Where what is
    /// typed or dragged goes in at a key of its own, that key is not compared. A field is found as
    /// its text area, so a click puts the focus into it. Where the list of a field is open and a row
    /// or a place of it runs just this, that one alone: a row out of sight is scrolled to before
    /// the press. A closed choice runs nothing itself: [`Bench::with_list`].
    pub fn find(&self, id: &str, settings: &Value) -> Vec<Found> {
        let middle = self.state.of_middle();
        found(&self.harness, self.bound(&middle), id, settings)
    }

    /// The widgets that run `id` with `settings` as the pointer comes onto them ([`Bench::hover`]),
    /// those of one section from the top down. [`Bench::find`] does not give them for it.
    pub fn find_hover(&self, id: &str, settings: &Value) -> Vec<Found> {
        let middle = self.state.of_middle();
        found_hover(&self.harness, self.bound(&middle), id, settings)
    }

    /// The widgets of the window that act, those of the panel in its middle last.
    fn bound<'a>(
        &'a self,
        middle: &'a [(WidgetId, Bound)],
    ) -> impl Iterator<Item = (WidgetId, &'a Bound)> {
        let own = self.state.bound.iter();
        let own = own.map(|(_, widget, bound)| (*widget, bound));
        own.chain(middle.iter().map(|(widget, bound)| (*widget, bound)))
    }

    /// Where the widget's top left corner stands in the window, logical pixels.
    pub fn place(&self, of: Found) -> [f64; 2] {
        let widget = self.harness.get_widget_with_id(of.widget);
        let place = widget.ctx().window_transform() * Point::ZERO;
        [place.x, place.y]
    }

    #[track_caller]
    fn needs_page(&self) {
        let middle = self.session().middle();
        assert!(
            middle.is_none(),
            "the window has no page: the panel {middle:?} stands in its middle"
        );
    }

    /// The document's area.
    #[track_caller]
    pub fn document(&self) -> Found {
        self.needs_page();
        Found::new(self.harness.get_widget(view::SURFACE).id())
    }

    /// The document's area as the window draws it now. Panics with no document.
    pub fn surface(&mut self) -> SurfacePicture {
        let place = rect(self, self.document().widget);
        let picture = Picture::of(&mut self.harness, place);
        self.surface_of(picture)
    }

    /// The same by the graphics card, without a window. An error where there is no card, or where it
    /// left the frame to the processor.
    pub fn surface_by_card(&mut self) -> Result<SurfacePicture, String> {
        let place = rect(self, self.document().widget);
        let scale = self.harness.render_root().scale_factor();
        let size = self.harness.window_size();
        let (plan, _) = self.harness.redraw();
        let mut scene = composed(&plan, Color::BLACK, scale, size.width, size.height);
        let rgba = by_card(&mut scene, size.width, size.height)?;
        let picture = Picture::cut(&rgba, [size.width, size.height], scale, place);
        Ok(self.surface_of(picture))
    }

    fn surface_of(&mut self, picture: Picture) -> SurfacePicture {
        let place = rect(self, self.document().widget);
        let view = self.session().view(self.window).expect("the window's view");
        let corner = view.area_point([0.0, 0.0]).expect("a page");
        let (scale, ppi) = (view.area().scale, 72.0 * view.level());
        // A picture begins at the whole pixel the place stands in.
        let into = |from: f64, at: f64| (from * scale).fract() + at * scale;
        let corner = [into(place.x0, corner[0]), into(place.y0, corner[1])];
        let Picture { size, rgb } = picture;
        SurfacePicture {
            size,
            rgb,
            corner,
            ppi,
        }
    }

    /// A picture or a canvas of a panel, in its section or drawer or in the middle of the window; it has
    /// no command to be found by.
    /// Panics where none shows.
    #[track_caller]
    pub fn picture(&self, panel: &str, id: &str) -> Found {
        let middle = self.state.of_middle();
        picture_in(self.bound(&middle), panel, id)
    }

    /// The panel's own window; none while it is closed.
    pub fn panel_window(&mut self, panel: &str) -> Option<PanelBench<'_>> {
        let open = self.panels.iter().find(|open| open.state.panel == panel)?;
        let panel = open.state.panel;
        Some(PanelBench { bench: self, panel })
    }

    /// The tree of the panel's own window.
    #[cfg(test)]
    pub(crate) fn own_tree(&mut self, panel: &str) -> &mut masonry::app::RenderRoot {
        let open = self
            .panels
            .iter_mut()
            .find(|open| open.state.panel == panel);
        open.expect("the panel's own window is closed")
            .harness
            .render_root()
    }

    /// The settings window, opened by `app.settings`; none while it is closed.
    pub fn settings(&mut self) -> Option<SettingsBench<'_>> {
        self.settings
            .is_some()
            .then_some(SettingsBench { bench: self })
    }

    acts!();

    /// A key's press or release by the application's road (`app.rs`, `takes_key` and `Signal::Key`):
    /// what the field in use gives away runs as a chord, the rest goes to the widgets.
    pub(crate) fn key_event(&mut self, event: KeyboardEvent) {
        let event = seen(event, self.shell.session().shortcuts().layout());
        if let Some(up) = crate::keys::released(&event)
            && let Some(since) = self.shell.swap_since()
        {
            self.shell.key_up(up, since + self.held);
        }
        if !passes(&mut self.presses, &mut self.harness, &event) {
            return self.settle();
        }
        let repeat = event.repeat;
        let bound = |chord| frame::bound_chord(&self.shell, chord);
        let lent = crate::keys::lent(&self.harness);
        let taken = frame::lent_key(lent, Some(&self.state), &event)
            .unwrap_or_else(|| frame::takes_key(&self.state, &event, bound));
        let moves = frame::moves_focus(&event).then(|| self.harness.focused_widget_id());
        let asks = taken.is_none() && crate::keys::asks_menu(&event, Platform::Linux);
        let taken = if asks {
            let found = crate::keys::menu_key(self.harness.render_root());
            if found == crate::keys::MenuKey::Nothing {
                self.shell.tool_menu(self.window);
            }
            None
        } else {
            taken.or_else(|| give(&mut self.harness, event, &self.shell))
        };
        if let Some((chord, key)) = taken {
            let (tree, state, shell) = (&mut self.harness, &self.state, &mut self.shell);
            let own = frame::run_taken(tree, state, shell, self.window, chord, &key, repeat);
            let (window, runs) = (self.window, !own && (!repeat || self.shell.repeats(chord)));
            let takes =
                runs && half_typed::come_before_key(&self.shell, self.window, chord, repeat);
            self.after_typed(Kind::Document(window), takes, |bench| {
                if runs {
                    bench.shell.key(window, chord, &key);
                }
            });
        }
        self.settle();
        if let Some(before) = moves {
            let root = self.harness.render_root();
            frame::follow(root, before, Some(&self.state.noted));
            self.settle();
        }
    }

    /// `command` of the person's in the window `from`, and before it, where it `takes` that, what is half
    /// typed there and in the other windows of its document, as `Driver::after_typed`.
    fn after_typed(&mut self, from: Kind, takes: bool, command: impl FnOnce(&mut Bench)) {
        if !takes {
            return command(self);
        }
        let session = self.shell.session();
        let own = match from {
            Kind::Panel(_, panel) => Some(panel),
            _ => None,
        };
        let mut texts = Vec::new();
        if let (Kind::App(_), Some(settings)) = (from, &mut self.settings) {
            let Settings { harness, state } = settings;
            texts.extend(settings_window::half_typed(harness, state));
        } else {
            let mut panels = |own: &dyn Fn(&str) -> bool, texts: &mut Vec<Input>| {
                for Panel { harness, state } in &mut self.panels {
                    if own(state.panel) {
                        texts.extend(panel_window::half_typed(harness, state, session));
                    }
                }
            };
            panels(&|panel| own == Some(panel), &mut texts);
            texts.extend(frame::half_typed(&mut self.harness, &self.state, session));
            panels(&|panel| own != Some(panel), &mut texts);
        }
        let window = self.window;
        half_typed::around(self, |bench| &mut bench.shell, window, texts, command);
    }

    /// An item of the system's menu picked, or its key, in the document window or in a panel's own, `from`:
    /// the arm of `Signal::Menu` in `app.rs`.
    #[cfg(test)]
    pub(crate) fn menu(&mut self, from: Option<&'static str>, run: Invocation) {
        let window = self.window;
        let from = from.map_or(Kind::Document(window), |panel| Kind::Panel(window, panel));
        let takes = half_typed::come_before(&self.shell, &run);
        self.after_typed(from, takes, |bench| bench.shell.menu(window, run));
        self.settle();
    }

    /// What `input` of a widget in the window `from` gives the shell of `to`; `commands`: the widget is a
    /// control ([`half_typed::come_before_input`]).
    fn give_after(&mut self, from: Kind, to: WindowId, (input, commands): (Input, bool)) {
        let takes = commands && half_typed::come_before_input(&self.shell, &input);
        self.after_typed(from, takes, |bench| bench.shell.input(to, input));
    }

    /// A key no widget of the document window took.
    fn text_event(&mut self, event: &TextEvent) {
        let focused = self.harness.focused_widget_id().is_some();
        let window = self.window;
        let takes = half_typed::come_before_event(&self.shell, window, event);
        self.after_typed(Kind::Document(window), takes, |bench| {
            view::text_event(&mut bench.shell, window, event, focused);
        });
    }

    /// A chord pressed in Settings or in a panel's own window, `from`, by the application's road (`app.rs`,
    /// `app_chord`): whether it closes that window.
    fn app_chord(&mut self, from: Kind, chord: Chord, (key, repeat): (&KeyEvent, bool)) -> bool {
        let mut windows = Windows::new();
        windows.add(0, Kind::Document(self.window));
        windows.focus(0);
        windows.add(1, from);
        let bound = |chord| frame::bound_chord(&self.shell, chord);
        let run = self.shell.session().shortcuts().run_of(chord);
        let (KeyRoute::Command, Some(run)) = (windows.key(1, chord, bound), run) else {
            return false;
        };
        if repeat && !self.shell.repeats(chord) {
            return false;
        }
        match windows.command(1, &run.id) {
            Route::Run(window) => {
                let takes = half_typed::come_before_key(&self.shell, window, chord, repeat);
                self.after_typed(from, takes, |bench| {
                    bench.shell.key(window, chord, key);
                    bench.shell.drop_swap();
                });
                false
            }
            route => {
                let takes = half_typed::come_before_key(&self.shell, self.window, chord, repeat);
                self.after_typed(from, takes, |_| ());
                matches!(route, Route::Close(_))
            }
        }
    }

    /// The keys of `events`, left by the widgets of the window `from`, by [`Bench::app_chord`];
    /// whether one closes it.
    fn app_keys(&mut self, from: Kind, events: Vec<TextEvent>) -> bool {
        events.into_iter().any(|event| {
            let TextEvent::Keyboard(key) = event else {
                return false;
            };
            let (taken, repeat) = (crate::keys::of(&key), key.repeat);
            taken.is_some_and(|(chord, key)| self.app_chord(from, chord, (&key, repeat)))
        })
    }

    /// The commands the window ran since the last question: by a widget, a key, a file or the bench.
    pub fn ran(&mut self) -> Vec<Invocation> {
        std::mem::take(&mut self.shell.ran)
    }

    pub fn message(&self) -> Option<Error> {
        self.session().view(self.window)?.message().cloned()
    }

    /// The window, or a section of the side panel, against `<folder>/screenshots/<name>.png`.
    /// `folder` is the caller's `env!("CARGO_MANIFEST_DIR")`. A section that is not wholly in
    /// sight in the side panel panics: the window is too low for it. A picture that differs, or
    /// has no stored one, panics and leaves `<name>.new.png` beside it;
    /// `MASONRY_TEST_BLESS=1` in the environment writes it.
    #[track_caller]
    pub fn compare(&mut self, folder: &str, name: &str) {
        self.harness.check_render_snapshot(folder, name, false);
    }

    #[track_caller]
    pub fn compare_section(&mut self, panel: &str, folder: &str, name: &str) {
        let side = rect(self, self.harness.get_widget(SIDE_SCROLL).id());
        let root = self.harness.render_root();
        let place = frame::spot_rect(root, &self.state, Spot::Section(panel));
        let place = place.unwrap_or_else(|| panic!("the side panel shows no section `{panel}`"));
        // The toolkit lays out in whole pixels of the display; the rest is the numbers' own.
        assert!(
            side.inflate(0.01, 0.01).contains_rect(place),
            "the section `{panel}` is not wholly in sight, {place:?} of {side:?}: the window is too low"
        );
        let now = Picture::of(&mut self.harness, place);
        now.check(&Path::new(folder).join("screenshots"), name);
    }

    fn pressing(&mut self, down: bool) {
        self.shell.pressing(down);
    }

    fn harness(&mut self) -> &mut TestHarness<FrameRoot> {
        &mut self.harness
    }

    fn tree(&self) -> &TestHarness<FrameRoot> {
        &self.harness
    }

    /// What a widget is, for a refusal to say.
    fn name(&self, at: Found) -> String {
        let bound = self.state.bound.iter();
        let bound = bound.map(|(_, widget, bound)| (*widget, bound));
        named(&self.harness, bound, at).unwrap_or_else(|| "the document".to_string())
    }
}

impl PanelBench<'_> {
    acts!();

    /// As [`Bench::find`], in the row across the top and the column.
    pub fn find(&self, id: &str, settings: &Value) -> Vec<Found> {
        let own = self.own();
        found(&own.harness, own.state.bound(), id, settings)
    }

    /// As [`Bench::find_hover`], in the row across the top and the column: by what the row says it
    /// runs, for in this window the pointer over a row runs nothing.
    pub fn find_hover(&self, id: &str, settings: &Value) -> Vec<Found> {
        let own = self.own();
        found_hover(&own.harness, own.state.bound(), id, settings)
    }

    /// A picture or a canvas of the window. Panics where it shows none of that id.
    #[track_caller]
    pub fn picture(&self, id: &str) -> Found {
        picture_in(self.own().state.bound(), self.panel, id)
    }

    /// The window against `<folder>/screenshots/<name>.png`, as [`Bench::compare`].
    #[track_caller]
    pub fn compare(&mut self, folder: &str, name: &str) {
        self.harness().check_render_snapshot(folder, name, false);
    }

    /// As [`Bench::key_event`]: the key of a list opens that of the field in use. The release after
    /// a press that closed the window comes to nobody.
    pub(crate) fn key_event(&mut self, event: KeyboardEvent) {
        let moves = frame::moves_focus(&event).then(|| self.harness().focused_widget_id());
        self.key_given(event);
        if let Some(before) = moves {
            let (harness, state) = self.parts();
            frame::follow(harness.render_root(), before, Some(&state.noted));
            self.settle();
        }
    }

    fn key_given(&mut self, event: KeyboardEvent) {
        let event = seen(event, self.bench.shell.session().shortcuts().layout());
        let repeat = event.repeat;
        let mut panels = self.bench.panels.iter();
        if event.state == KeyState::Up && !panels.any(|own| own.state.panel == self.panel) {
            return;
        }
        let own = (self.bench.panels.iter_mut()).find(|open| open.state.panel == self.panel);
        let own = own.expect("the panel's own window is closed");
        if !passes(&mut self.bench.presses, &mut own.harness, &event) {
            return self.settle();
        }
        let shell = &mut self.bench.shell;
        let bound = |chord| frame::bound_chord(shell, chord);
        let taken = frame::lent_key(crate::keys::lent(&own.harness), None, &event)
            .unwrap_or_else(|| panel_window::gives_key(&own.state, &event, bound));
        let taken = taken.or_else(|| give(&mut own.harness, event, shell));
        let Some((chord, key)) = taken else {
            let left = left_over(&mut own.harness);
            if self.bench.app_keys(self.kind(), left) {
                let (bench, panel) = (&mut *self.bench, self.panel);
                PanelBench { bench, panel }.close();
            }
            return self.settle();
        };
        if let Some(field) = panel_window::takes_key(&own.state, chord) {
            own.harness.process_access_event(frame::expand(field));
            return self.settle();
        }
        if let Some(run) = panel_window::step(&mut own.harness, &own.state, chord) {
            if let Some(run) = run {
                shell.run(self.bench.window, run);
            }
            return self.settle();
        }
        if (self.bench).app_chord(self.kind(), chord, (&key, repeat)) {
            let (bench, panel) = (&mut *self.bench, self.panel);
            PanelBench { bench, panel }.close();
        }
        self.settle();
    }

    fn kind(&self) -> Kind {
        Kind::Panel(self.bench.window, self.panel)
    }

    /// Its widgets and its state.
    pub(crate) fn parts(&mut self) -> (&mut TestHarness<PanelRoot>, &panel_window::State) {
        let own = (self.bench.panels.iter_mut()).find(|open| open.state.panel == self.panel);
        let own = own.expect("the panel's own window is closed");
        (&mut own.harness, &own.state)
    }

    /// What the window runs as it closes.
    #[cfg(test)]
    pub(crate) fn closing(&mut self) -> Read<Ran> {
        let own = (self.bench.panels.iter_mut()).find(|open| open.state.panel == self.panel);
        let own = own.expect("the panel's own window is closed");
        let session = self.bench.shell.session();
        panel_window::closing(&mut own.harness, &own.state, session)
    }

    /// Closed by the person: the panel shows in its place again.
    pub fn close(self) {
        let window = self.bench.window;
        self.bench.shell.panel_window_closed(window, self.panel);
        self.bench.settle();
    }

    fn own(&self) -> &Panel {
        let own = (self.bench.panels.iter()).find(|open| open.state.panel == self.panel);
        own.expect("the panel's own window is closed")
    }

    fn tree(&self) -> &TestHarness<PanelRoot> {
        &self.own().harness
    }

    fn pressing(&mut self, down: bool) {
        self.bench.shell.pressing(down);
    }

    fn harness(&mut self) -> &mut TestHarness<PanelRoot> {
        let own = (self.bench.panels.iter_mut()).find(|open| open.state.panel == self.panel);
        &mut own.expect("the panel's own window is closed").harness
    }

    fn settle(&mut self) {
        self.bench.settle();
    }

    fn name(&self, at: Found) -> String {
        let own = self.own();
        named(&own.harness, own.state.bound(), at).expect("a widget of this window")
    }
}

impl SettingsBench<'_> {
    acts!();

    /// As [`Bench::find`], in the tab that shows.
    pub fn find(&self, id: &str, settings: &Value) -> Vec<Found> {
        let own = self.own();
        found(&own.harness, own.state.bound(), id, settings)
    }

    /// The button of a tab: `view`, `color`, `tools`, `controls`, `log`, `updates`, `memory`, `methods`,
    /// `extensions`, or the id of a module's that asks to stand in the row. Any other page of a module's settings opens by its button in
    /// `extensions`, which [`SettingsBench::find`] gives by `app.settings` and `{ "tab": id }`; the
    /// button back on the page runs `app.extensions`. Panics where the window has no such tab.
    #[track_caller]
    pub fn tab(&self, id: &str) -> Found {
        let row = self.own().harness.get_widget(settings_window::TABS);
        let button = row.inner().button(id);
        Found::new(button.unwrap_or_else(|| panic!("the settings window has no tab `{id}`")))
    }

    /// What shows of the tab's content against `<folder>/screenshots/<name>.png`, as
    /// [`Bench::compare_section`].
    #[track_caller]
    pub fn compare(&mut self, folder: &str, name: &str) {
        let harness = self.harness();
        let place = rect_in(harness, harness.get_widget(settings_window::SCROLL).id());
        let now = Picture::of(harness, place);
        now.check(&Path::new(folder).join("screenshots"), name);
    }

    /// Its widgets and its state, for a test of its own functions.
    #[cfg(test)]
    pub(crate) fn parts(&mut self) -> (&mut TestHarness<SettingsRoot>, &settings_window::State) {
        let own = self.bench.settings.as_mut();
        let own = own.expect("the settings window is closed");
        (&mut own.harness, &own.state)
    }

    /// After what a test did to [`SettingsBench::parts`] itself.
    #[cfg(test)]
    pub(crate) fn settle_all(&mut self) {
        self.settle();
    }

    /// Closes it as its close button does.
    pub fn close(self) {
        self.bench.settings = None;
        self.bench.shell.settings_shown(None);
        self.bench.settle();
    }

    fn own(&self) -> &Settings {
        let own = self.bench.settings.as_ref();
        own.expect("the settings window is closed")
    }

    fn tree(&self) -> &TestHarness<SettingsRoot> {
        &self.own().harness
    }

    /// As [`PanelBench::key_event`]; a press that closes the window has no release here.
    pub(crate) fn key_event(&mut self, event: KeyboardEvent) {
        let moves = frame::moves_focus(&event).then(|| self.harness().focused_widget_id());
        self.key_given(event);
        if let Some(before) = moves {
            frame::follow(self.harness().render_root(), before, None);
            self.settle();
        }
    }

    fn key_given(&mut self, event: KeyboardEvent) {
        let event = seen(event, self.bench.shell.session().shortcuts().layout());
        let repeat = event.repeat;
        let own = self.bench.settings.as_mut();
        let own = own.expect("the settings window is closed");
        if !passes(&mut self.bench.presses, &mut own.harness, &event) {
            return self.settle();
        }
        let shell = &mut self.bench.shell;
        let lent = frame::lent_key(crate::keys::lent(&own.harness), None, &event);
        let hears = || settings_window::hears(&own.state, &event);
        if let Some(heard) = lent.is_none().then(hears).flatten() {
            let run = settings_window::heard(&mut own.harness, &mut own.state, heard);
            if let Some(run) = run {
                shell.run(self.bench.window, run);
            }
            return self.settle();
        }
        let bound = |chord| frame::bound_chord(shell, chord);
        let taken = lent.unwrap_or_else(|| settings_window::gives_key(&own.state, &event, bound));
        let taken = taken.or_else(|| give(&mut own.harness, event, shell));
        let Some((chord, key)) = taken else {
            let left = left_over(&mut own.harness);
            if self.bench.app_keys(Kind::App(AppWindow::Settings), left) {
                SettingsBench { bench: self.bench }.close();
            }
            return self.settle();
        };
        if let Some(field) = settings_window::takes_key(&own.state, chord) {
            own.harness.process_access_event(frame::expand(field));
            return self.settle();
        }
        if let Some(run) = settings_window::step(&mut own.harness, &own.state, chord) {
            if let Some(run) = run {
                shell.run(self.bench.window, run);
            }
            return self.settle();
        }
        let from = Kind::App(AppWindow::Settings);
        if self.bench.app_chord(from, chord, (&key, repeat)) {
            SettingsBench { bench: self.bench }.close();
        }
        self.settle();
    }

    fn pressing(&mut self, down: bool) {
        self.bench.shell.pressing(down);
    }

    fn harness(&mut self) -> &mut TestHarness<SettingsRoot> {
        let own = self.bench.settings.as_mut();
        &mut own.expect("the settings window is closed").harness
    }

    fn settle(&mut self) {
        self.bench.settle();
    }

    fn name(&self, at: Found) -> String {
        let own = self.own();
        named(&own.harness, own.state.bound(), at).unwrap_or_else(|| "a tab's button".to_string())
    }
}

impl Settings {
    fn new(session: &Session, scale: f64) -> Settings {
        let (root, state) = settings_window::root(std::time::Instant::now());
        let (wide, high) = settings_window::size(session);
        let mut params = TestHarnessParams::default();
        params.window_size = (wide as u32, high as u32).into();
        params.scale_factor = scale;
        params.background_color = settings_window::WINDOW;
        params.max_screenshot_size = 256 * TestHarnessParams::KIBIBYTE;
        let harness = TestHarness::create_with(default_property_set(), root, params);
        Settings { harness, state }
    }
}

impl Panel {
    fn new(window: WindowId, panel: &'static str, scale: f64) -> Panel {
        let (root, state) = panel_window::root(window, panel);
        let (wide, high) = panel_window::SIZE;
        let mut params = TestHarnessParams::default();
        params.window_size = (wide as u32, high as u32).into();
        params.scale_factor = scale;
        params.background_color = panel_window::WINDOW;
        params.max_screenshot_size = 512 * TestHarnessParams::KIBIBYTE;
        let harness = TestHarness::create_with(default_property_set(), root, params);
        Panel { harness, state }
    }
}

/// The toolkit's theme for a harness, once the process has View's own subscriber: a harness made
/// with none set sets the toolkit's, which leaves a log in the temporary folder
/// ([`program_log::to_stderr`]). Every harness of the tests takes its theme here.
pub(crate) fn default_property_set() -> DefaultProperties {
    static SUBSCRIBER: Once = Once::new();
    SUBSCRIBER.call_once(|| {
        // The level of `masonry::app::try_init_test_tracing`.
        let (subscriber, fault) = program_log::to_stderr(LevelFilter::WARN);
        // One set before stays.
        let _ = tracing::subscriber::set_global_default(subscriber);
        if let Some(fault) = fault {
            tracing::error!(error = %fault, "RUST_LOG is not read whole");
        }
    });
    ifpdf_ui::look::properties()
}

/// The parameters of a bench of what has no ground of its own: the program gives the window that of the
/// look, and the toolkit's own is equal to it by chance alone.
pub(crate) fn on_ground() -> TestHarnessParams {
    TestHarnessParams::default().with_background(ifpdf_ui::look::color::GROUND)
}

/// A document window's frame with no display, made for Linux, `size` logical pixels on a display of
/// `scale`; `panel` in its middle, none: the page.
fn document_window(
    texts: &Texts,
    panel: Option<&'static str>,
    size: (u32, u32),
    scale: f64,
) -> (TestHarness<FrameRoot>, FrameState) {
    let (root, state) = frame(texts, Platform::Linux, panel);
    let mut params = on_ground();
    params.window_size = size.into();
    params.scale_factor = scale;
    params.max_screenshot_size = 256 * TestHarnessParams::KIBIBYTE;
    let harness = TestHarness::create_with(default_property_set(), root, params);
    (harness, state)
}

/// A key as the windows see it: `app.rs` (`window_event`) makes it the key of its sign by `layout`,
/// and gives a field's chord of another alphabet its Latin letter, before anything else.
pub(crate) fn seen(mut event: KeyboardEvent, layout: &Layout) -> KeyboardEvent {
    let own = Presses::default().own(&event, layout);
    event.code = own.code;
    if let Some(sign) = own.sign {
        event.key = Logical::Character(sign.to_string());
    }
    if let Some(letter) = crate::keys::latin(&event, Platform::current()) {
        event.key = Logical::Character(letter.into());
    }
    event
}

/// Whether the widgets are to get the key, by the application's [`Presses`].
fn passes<R: Widget>(
    presses: &mut Presses,
    harness: &mut TestHarness<R>,
    event: &KeyboardEvent,
) -> bool {
    let passes = presses.passes(event);
    if crate::keys::at_press(&*harness.render_root()).takes(event) {
        presses.over(event);
    }
    passes
}

/// A key no field in use gave away, by the application's road (`app.rs`, `window_event`): the chord
/// of it to run ([`frame::fate`]), or it goes to the widgets.
pub(crate) fn give<R: Widget>(
    harness: &mut TestHarness<R>,
    event: KeyboardEvent,
    shell: &Shell,
) -> Option<(Chord, KeyEvent)> {
    let command = frame::command_of(shell, &event);
    let platform = shell.session().shortcuts().platform();
    // The windows of the tests are Linux's, whatever system runs them.
    if crate::keys::asks_menu(&event, Platform::Linux) {
        crate::keys::menu_key(harness.render_root());
        return None;
    }
    let in_text = || crate::keys::in_text(&*harness.render_root());
    match frame::fate(&event, command.as_deref(), platform, in_text) {
        frame::Fate::Runs(chord, key) => return Some((chord, key)),
        frame::Fate::Dropped => {}
        frame::Fate::Widgets => {
            let mut event = event;
            if frame::debugs(&event) {
                event.key = Logical::Named(masonry::core::keyboard::NamedKey::Unidentified);
            }
            harness.process_text_event(TextEvent::Keyboard(event));
        }
    }
    None
}

/// An action of a text field's menu done as `Driver::of_text` does it, but for the clipboard: no test reads
/// the system's, so Paste is always lit and pastes nothing. Any other action comes back.
pub(crate) fn text_menu<R: Widget>(
    harness: &mut TestHarness<R>,
    shell: &Shell,
    (widget, action): (WidgetId, ErasedAction),
) -> Option<ErasedAction> {
    let root = harness.render_root();
    match TextMenu::of(&action) {
        None => return Some(action),
        Some(TextMenu::Asked(at)) => {
            let platform = shell.session().shortcuts().platform();
            crate::menu::open_on_text(root, (widget, at), true, shell, platform);
        }
        Some(TextMenu::Shown) => {
            root.focus(widget);
        }
        Some(TextMenu::Picked(edit)) => {
            crate::keys::take_back(root);
            crate::keys::edit(root, edit, || None);
        }
    }
    None
}

/// The events no widget of the window took.
fn left_over<R: Widget>(harness: &mut TestHarness<R>) -> Vec<TextEvent> {
    std::iter::from_fn(|| harness.pop_root_text_event()).collect()
}

/// The fields with a list, or that could have one, that show in a window.
fn fields<R: Widget>(harness: &TestHarness<R>) -> Vec<WidgetRef<'_, ComboBox>> {
    let (mut under, mut fields) = (vec![harness.root_widget().as_dyn()], Vec::new());
    while let Some(widget) = under.pop() {
        if widget.ctx().is_stashed() {
            continue;
        }
        under.extend(widget.children());
        fields.extend(widget.downcast::<ComboBox>());
    }
    fields
}

fn runs_just(run: &Invocation, id: &str, settings: &Value) -> bool {
    run.id == id && run.settings == *settings
}

/// The parts of a field's list, open or not, each with what a click on it runs.
pub(crate) fn listed(field: &ComboBox) -> Vec<(Listed, Invocation)> {
    let parts = field.listed().into_iter();
    let run = |(part, run)| Some((part, crate::content::run_of(&run)?.clone()));
    parts.filter_map(run).collect()
}

/// The row or the place of an open list that runs just this.
fn in_open_list<R: Widget>(harness: &TestHarness<R>, id: &str, settings: &Value) -> Option<Found> {
    fields(harness).into_iter().find_map(|field| {
        let list = field.inner().list()?;
        let mut parts = listed(field.inner()).into_iter();
        let (part, _) = parts.find(|(_, run)| runs_just(run, id, settings))?;
        Some(Found {
            part: Some(part),
            ..Found::new(list)
        })
    })
}

/// The fields whose list has a row or a place that runs just this, from the top down.
fn with_list<R: Widget>(harness: &TestHarness<R>, id: &str, settings: &Value) -> Vec<Found> {
    let fields = fields(harness).into_iter().filter(|field| {
        let mut parts = listed(field.inner()).into_iter();
        parts.any(|(_, run)| runs_just(&run, id, settings))
    });
    let fields = fields.map(|field| field.inner().text_area().unwrap_or(field.id()));
    from_the_top(harness, fields.map(Found::new).collect())
}

/// The arrow of the field `at`, by itself or by its text area, and whether its list is open; none
/// where it has no list or an empty one.
fn arrow_of<R: Widget>(harness: &TestHarness<R>, at: Found) -> Option<(Found, bool)> {
    let is = |field: &WidgetRef<'_, ComboBox>| {
        field.id() == at.widget || field.inner().text_area() == Some(at.widget)
    };
    let field = fields(harness).into_iter().find(is)?;
    let arrow = (field.inner().arrow()).filter(|_| !listed(field.inner()).is_empty())?;
    Some((
        Found::new(field.id()).at(arrow),
        field.inner().list().is_some(),
    ))
}

/// Where the widget found stands in the window; a part of a list after the list is scrolled to it.
fn sides<R: Widget>(harness: &mut TestHarness<R>, at: Found) -> Rect {
    let Some(part) = at.part else {
        return rect_in(harness, at.widget);
    };
    harness.edit_widget_with_id(at.widget, |mut list| {
        ComboList::scroll_to(&mut list.downcast::<ComboList>(), part);
    });
    let list = harness.get_widget_with_id(at.widget);
    let part = (list.downcast::<ComboList>()).and_then(|list| list.inner().listed(part));
    let part = part.expect("the list has other rows now: find it again");
    list.ctx().window_transform().transform_rect_bbox(part)
}

fn from_the_top<R: Widget>(harness: &TestHarness<R>, mut found: Vec<Found>) -> Vec<Found> {
    let corner = |at: &Found| rect_in(harness, at.widget).origin();
    found.sort_by(|a, b| {
        let (a, b) = (corner(a), corner(b));
        a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
    });
    found
}

/// The row of an open list that runs just this, or the widgets of `bound` that run `id` with
/// `settings`, from the top down.
fn found<'a, R: Widget>(
    harness: &TestHarness<R>,
    bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
    id: &str,
    settings: &Value,
) -> Vec<Found> {
    let runs = |bound: &Bound| {
        let same = |(run, key): (&Invocation, Option<&str>)| {
            run.id == id && without(&run.settings, key) == without(settings, key)
        };
        bound.runs().into_iter().any(same)
    };
    if let Some(row) = in_open_list(harness, id, settings) {
        return vec![row];
    }
    let found = bound
        .filter(|(_, bound)| runs(bound))
        .filter_map(|(widget, bound)| match bound {
            bound if ViewBound::is_grid(bound) => {
                let page = settings.get("page")?.as_u64()?;
                let grid = harness.get_widget_with_id(widget).downcast::<Grid>()?;
                grid.inner().cell(page as usize).map(Found::new)
            }
            _ => Some(Found::new(acting(harness, widget, bound))),
        });
    from_the_top(harness, found.collect())
}

/// The widgets of `bound` that run just this as the pointer comes onto them, from the top down.
fn found_hover<'a, R: Widget>(
    harness: &TestHarness<R>,
    bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
    id: &str,
    settings: &Value,
) -> Vec<Found> {
    let found = bound
        .filter(|(_, bound)| hovers(bound).is_some_and(|run| runs_just(run, id, settings)))
        .map(|(widget, _)| Found::new(widget));
    from_the_top(harness, found.collect())
}

/// The picture or the canvas `id` of `panel` in `bound`.
#[track_caller]
fn picture_in<'a>(
    mut bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
    panel: &str,
    id: &str,
) -> Found {
    let is = |bound: &Bound| match bound {
        Bound::Picture { panel: of, id: own } => of == panel && own == id,
        bound => match ViewBound::of(bound) {
            Some(ViewBound::Canvas(key)) => (key.panel(), key.id()) == (panel, id),
            _ => false,
        },
    };
    let picture = bound.find(|(_, bound)| is(bound));
    let (widget, _) = picture.unwrap_or_else(|| panic!("no picture `{id}` of `{panel}` shows"));
    Found::new(widget)
}

/// What the widget found is by its binding in `bound`.
fn named<'a, R: Widget>(
    harness: &TestHarness<R>,
    mut bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
    at: Found,
) -> Option<String> {
    if at.part.is_some() {
        return Some("a row of an open list".to_string());
    }
    let (_, bound) = bound.find(|(widget, bound)| acting(harness, *widget, bound) == at.widget)?;
    if let Bound::Pick = bound {
        return Some("a choice".to_string());
    }
    if let Bound::Picture { panel, id } = bound {
        return Some(format!("the picture `{id}` of `{panel}`"));
    }
    if let Some(ViewBound::Canvas(key)) = ViewBound::of(bound) {
        return Some(format!("the canvas `{}` of `{}`", key.id(), key.panel()));
    }
    let own = bound.runs().into_iter().next().map(|(run, _)| run);
    let run = own.or_else(|| hovers(bound))?;
    Some(format!(
        "the widget that runs `{}` with {}",
        run.id, run.settings
    ))
}

/// The widget of a binding that takes the click: a field's text area, for a field is bound by its
/// whole line, whose center may be its name.
fn acting<R: Widget>(harness: &TestHarness<R>, widget: WidgetId, bound: &Bound) -> WidgetId {
    let whole = harness.get_widget_with_id(widget);
    let area = match bound {
        Bound::Amount { .. } | Bound::Number { .. } | Bound::Count { .. } => {
            whole.downcast::<Amount>().map(|field| field.inner().area())
        }
        Bound::Field { .. } => whole.downcast::<Typed>().map(|field| field.inner().area()),
        Bound::Entry { .. } => whole
            .downcast::<ComboBox>()
            .and_then(|field| field.inner().text_area()),
        _ => None,
    };
    area.unwrap_or(widget)
}

/// What a widget runs as the pointer comes onto it.
fn hovers(bound: &Bound) -> Option<&Invocation> {
    match bound {
        Bound::Row {
            hover: Some(hover), ..
        } => Some(&hover.enter),
        _ => None,
    }
}

/// `settings` with nothing at `key`.
fn without(settings: &Value, key: Option<&str>) -> Value {
    let mut settings = settings.clone();
    if let (Some(all), Some(key)) = (settings.as_object_mut(), key) {
        all.remove(key);
    }
    settings
}

/// A key as the system gives it: its place on the US layout and what it types or is named there.
fn pressed(key: Key, shift: bool) -> (Code, Logical) {
    let name = format!("{key:?}");
    let name = match key {
        Key::Left | Key::Right | Key::Up | Key::Down => format!("Arrow{name}"),
        _ if name.len() == 1 => format!("Key{name}"),
        _ => name,
    };
    let typed = match key {
        Key::Space => " ".to_string(),
        _ => (Shortcuts::default().key_text(key, Platform::Linux)).to_lowercase(),
    };
    let logical = if typed.chars().count() == 1 {
        Logical::Character(if shift { shifted(&typed) } else { typed })
    } else {
        Logical::Named(name.parse().expect("a key's name"))
    };
    (name.parse().expect("a key's code"), logical)
}

/// The text of a chord on the US layout, as the menus of `platform` show it.
#[cfg(test)]
pub(crate) fn chord_text(chord: Chord, platform: Platform) -> String {
    Shortcuts::default().chord_text(chord, platform)
}

// What the keys of [`Layout::keys`] type alone.
#[cfg(test)]
pub(crate) const GERMAN: &str =
    "q w e r t z u i o p a s d f g h j k l y x c v b n m ß ´ ü + , . - ö ä #";
#[cfg(test)]
pub(crate) const FRENCH: &str =
    "a z e r t y u i o p q s d f g h j k l w x c v b n , ) - ^ $ ; : = m ù `";
#[cfg(test)]
pub(crate) const DVORAK: &str =
    "' , . p y f g c r l a o e u i d h t n ; q j k x b m [ ] / = w v z s - \\";
#[cfg(test)]
pub(crate) const TURKISH: &str =
    "q w e r t y u ı o p a s d f g h j k l z x c v b n m * - ğ ü ö ç . ş i ,";

/// The layout whose keys type the signs of a table: `alone`, and those of `primary` with Primary.
#[cfg(test)]
pub(crate) fn layout_of(alone: &str, primary: &str) -> Layout {
    Layout::read(|key, held| {
        let at = Layout::keys().position(|one| one == key)?;
        let table = if held { primary } else { alone };
        table.split(' ').nth(at)?.chars().next()
    })
}

/// A press of a chord and its release, as the window system gives them.
#[cfg(test)]
pub(crate) fn chord_strokes(chord: Chord) -> [KeyboardEvent; 2] {
    let (code, logical) = pressed(chord.key, chord.mods.shift);
    strokes(code, &logical, chord.mods)
}

/// The keys held while the mouse or another key acts, as the window system tells them.
#[derive(Clone, Copy)]
pub(crate) struct Held(Modifiers);

impl From<Mods> for Held {
    /// The other way round than [`crate::keys::mods`].
    fn from(mods: Mods) -> Held {
        let (primary, control) = if cfg!(target_os = "macos") {
            (Modifiers::META, Modifiers::CONTROL)
        } else {
            (Modifiers::CONTROL, Modifiers::META)
        };
        let mods = [
            (mods.primary, primary),
            (mods.control, control),
            (mods.alt, Modifiers::ALT),
            (mods.shift, Modifiers::SHIFT),
        ];
        let held = mods.into_iter().filter(|(held, _)| *held);
        Held(held.fold(Modifiers::default(), |all, (_, one)| all | one))
    }
}

/// Shift or nothing, which is all this crate's own tests hold beside the mouse.
impl From<bool> for Held {
    fn from(shift: bool) -> Held {
        Held::from(if shift { Mods::SHIFT } else { Mods::NONE })
    }
}

/// What a key that types `typed` types with Shift on the US layout.
fn shifted(typed: &str) -> String {
    let mut signs = "0123456789-=[],./;'\\"
        .chars()
        .zip(")!@#$%^&*(_+{}<>?:\"|".chars());
    let sign = signs.find(|(plain, _)| typed.starts_with(*plain));
    sign.map_or_else(|| typed.to_uppercase(), |(_, sign)| sign.to_string())
}

/// A picture of a section, without its opacity.
#[derive(PartialEq)]
pub(crate) struct Picture {
    size: [u32; 2],
    rgb: Vec<u8>,
}

impl Picture {
    /// What stands in `place` of a window.
    pub(crate) fn of<R: Widget>(harness: &mut TestHarness<R>, place: Rect) -> Picture {
        let scale = harness.render_root().scale_factor();
        let picture = harness.render();
        let size = [picture.width(), picture.height()];
        Picture::cut(picture.as_raw(), size, scale, place)
    }

    /// The place's part of a window's pixels, RGBA.
    fn cut(rgba: &[u8], size: [u32; 2], scale: f64, place: Rect) -> Picture {
        let [wide, high] = size.map(|side| side as usize);
        let pixels = |from: f64, to: f64, most: usize| {
            let [from, to] = [(from * scale).floor(), (to * scale).ceil()];
            (from.max(0.0) as usize)..(to as usize).min(most)
        };
        let (columns, rows) = (
            pixels(place.x0, place.x1, wide),
            pixels(place.y0, place.y1, high),
        );
        let mut now = Picture {
            size: [columns.len() as u32, rows.len() as u32],
            rgb: Vec::with_capacity(3 * columns.len() * rows.len()),
        };
        for row in rows {
            let line = &rgba[4 * (row * wide + columns.start)..][..4 * columns.len()];
            let line = line.as_chunks::<4>().0.iter().flat_map(|pixel| &pixel[..3]);
            now.rgb.extend(line);
        }
        now
    }

    /// Against `<folder>/<name>.png`, by the rules of the harness's own check.
    #[track_caller]
    pub(crate) fn check(&self, folder: &Path, name: &str) {
        let file = |end: &str| folder.join(format!("{name}{end}"));
        let (stored, new) = (file(".png"), file(".new.png"));
        let before = Picture::read(&stored);
        let same = before.as_ref() == Some(self);
        let bless = std::env::var_os("MASONRY_TEST_BLESS").is_some_and(|value| !value.is_empty());
        std::fs::create_dir_all(folder).expect("the pictures' folder");
        if !same && !bless {
            self.write(&new);
            let why = match before {
                Some(_) => "differs from the stored one",
                None => "has no stored one",
            };
            panic!("the picture `{name}` {why}: see {}", new.display());
        }
        if !same {
            self.write(&stored);
        }
        let _ = std::fs::remove_file(new);
    }

    /// `None`: no such file.
    fn read(file: &Path) -> Option<Picture> {
        let bytes = std::fs::read(file).ok()?;
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().expect("a stored PNG");
        let mut data = vec![0; reader.output_buffer_size().expect("its size")];
        let info = reader.next_frame(&mut data).expect("its picture");
        let samples = info.color_type.samples();
        let pixels = data[..info.buffer_size()].chunks_exact(samples);
        // An optimizer may have left the gray alone.
        let rgb = pixels.flat_map(|pixel| match pixel {
            [gray] | [gray, _] => [*gray; 3],
            pixel => [pixel[0], pixel[1], pixel[2]],
        });
        Some(Picture {
            size: [info.width, info.height],
            rgb: rgb.collect(),
        })
    }

    fn write(&self, file: &Path) {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.size[0], self.size[1]);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("a picture's head");
        writer.write_image_data(&self.rgb).expect("its pixels");
        writer.finish().expect("its end");
        std::fs::write(file, bytes).expect("the picture is written");
    }
}

/// The shell of `registrar`, its window and the frame in a harness of `size` logical pixels on a
/// display of `scale`, the frame made for Linux; what a program keeps on the disk, in `folder`.
pub(crate) fn bench_at(
    name: &str,
    registrar: Registrar,
    render: Arc<dyn Render>,
    size: (u32, u32),
    scale: f64,
    folder: Option<Own>,
) -> Bench {
    assert!(
        std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
        "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
    );
    let at = |inside: &str| folder.as_ref().map(|own| own.0.join(inside));
    let store = at("settings").map(|folder| Store::at(&folder));
    let mut shell = Shell::new(name, registrar, render, None, store).expect("the shell starts");
    if folder.is_some() {
        shell.set_tile_folder(at("tiles").as_deref());
        shell.set_log_folder(at("logs"));
        shell.set_recent_file(at("recent.json"));
    }
    shell.set_map(false);
    shell.set_platform(Platform::Linux);
    let window = shell.open_window();
    let (harness, state) = document_window(shell.texts(), shell.session().middle(), size, scale);
    let mut bench = Bench {
        harness,
        shell,
        window,
        state,
        panels: Vec::new(),
        behind: Vec::new(),
        settings: None,
        asked: Vec::new(),
        acted: None,
        presses: Presses::default(),
        held: Duration::ZERO,
        size,
        scale,
        _folder: folder,
    };
    let pointer = bench.state.pointer();
    bench.shell.watch_pointer(bench.window, pointer);
    pump(&mut bench);
    bench
}

/// The application's round (`app.rs`, `on_action`): one widget's action at a time, its input
/// given to the shell and the frame refreshed before the next; the root's text events after;
/// until no widget acts.
#[cfg(test)]
pub(crate) fn apply(bench: &mut Bench) {
    apply_by(bench, &mut Turns::default());
}

/// [`apply`], its turns counted in `turns`.
fn apply_by(bench: &mut Bench, turns: &mut Turns) {
    loop {
        let mut acted = false;
        if let Some((action, widget)) = bench.harness.pop_action_erased() {
            acted = true;
            if act_on(bench, (action, widget)) {
                follow_tabs(bench);
            }
        } else {
            while let Some(event) = bench.harness.pop_root_text_event() {
                acted = true;
                bench.text_event(&event);
            }
        }
        aimed(bench);
        bench.shell.settle();
        let (window, state) = (bench.window, &mut bench.state);
        frame::refresh_middle(&mut bench.harness, &mut bench.shell, window, state);
        let (mut data, ran) = frame::to_show(
            &mut bench.harness,
            &mut bench.shell,
            window,
            state,
            Platform::Linux,
        );
        acted |= ran;
        frame::light(&mut bench.harness, &mut data, &mut bench.state);
        let left = refresh(
            &mut bench.harness,
            bench.shell.texts(),
            &data,
            &mut bench.state,
        );
        frame::tend_canvases(&mut bench.harness, &bench.state, &bench.shell);
        if let Some(leave) = left {
            acted = true;
            bench.shell.input(bench.window, Input::Hover(leave));
        }
        if !acted {
            return;
        }
        turns.count(bench);
    }
}

/// The most turns of one settling in which a widget acts. The greatest count in the suite was 11,
/// in `the_tab_lists_and_finds`.
const TURNS: u32 = 1_000;

/// The turns of one settling in which a widget acted.
#[derive(Default)]
struct Turns(u32);

impl Turns {
    /// Counts one more; past [`TURNS`] the settling would have no end.
    fn count(&mut self, bench: &Bench) {
        self.0 += 1;
        if self.0 <= TURNS {
            return;
        }
        let widget = bench.acted.unwrap_or("none of the window");
        let run = bench.shell.ran.last();
        let run = run.map_or("none".to_string(), |run| {
            format!("{} {}", run.id, run.settings)
        });
        panic!("a widget acts at each refresh: {widget}, last run {run}");
    }
}

/// The short type name of `widget`; none where it is gone.
fn type_of<R: Widget>(harness: &TestHarness<R>, widget: WidgetId) -> Option<&'static str> {
    let widget = harness.try_get_widget_with_id(widget)?;
    Some(widget.short_type_name())
}

/// The driver's round, settled, until no widget acts.
pub(crate) fn pump(bench: &mut Bench) {
    pump_by(bench, &mut Turns::default());
}

/// [`pump`], its turns counted in `turns`.
fn pump_by(bench: &mut Bench, turns: &mut Turns) {
    loop {
        follow_tabs(bench);
        aimed(bench);
        bench.shell.settle();
        follow_tabs(bench);
        take_asked(bench);
        // Every window's widgets: what one's act changed is to stand in the others.
        let mut acted = round(bench) | own_windows(bench);
        for at in 0..bench.behind.len() {
            bench.swap(at);
            acted |= round(bench) | own_windows(bench);
            bench.swap(at);
        }
        if !settings_round(bench) && !acted {
            return;
        }
        turns.count(bench);
    }
}

/// Gives a widget's action to the shell, to the document of the pane it came from, which a press makes
/// the active one first. Whether it was an input.
pub(crate) fn act_on(bench: &mut Bench, (action, widget): (ErasedAction, WidgetId)) -> bool {
    bench.acted = type_of(&bench.harness, widget);
    let text = crate::keys::focused_text(&bench.harness).is_some();
    if let Some(TextMenu::Picked(edit)) = TextMenu::of(&action).filter(|_| !text)
        && bench.shell.undo(bench.window, edit)
    {
        return true;
    }
    let own = text_menu(&mut bench.harness, &bench.shell, (widget, action));
    let meant = own
        .as_ref()
        .map(|action| meant_for(&bench.state, widget, action, bench.window));
    let input = own.and_then(|action| {
        let text = gives_text(&action);
        let input = input_of(&bench.state, widget, action)?;
        let commands = frame::commands(&bench.state, widget, text, &input);
        Some((input, commands))
    });
    frame::into_view(&mut bench.harness, &bench.state);
    let Some((input, (pane, other))) = input.zip(meant) else {
        return false;
    };
    if other && input.0.activates() {
        bench.shell.press_in(bench.window, pane);
        follow_tabs(bench);
    }
    bench.give_after(Kind::Document(bench.window), pane, input);
    true
}

/// The aim of each pane's document.
fn aimed(bench: &mut Bench) {
    for pane in bench.shell.session().panes(bench.window).to_vec() {
        bench.shell.aimed(pane);
    }
}

/// The window shows the document its row does by now, as the driver brings it about.
fn follow_tabs(bench: &mut Bench) {
    let now = bench.shell.session().shown_tab(bench.window);
    let other = |now: &WindowId| {
        *now != bench.window || frame::panes_differ(&bench.state, &bench.shell, *now)
    };
    if let Some(now) = now.filter(other) {
        let was = std::mem::replace(&mut bench.window, now);
        if was != now {
            bench.shell.turned_from(was);
        }
        let (root, state) = (&mut bench.harness, &mut bench.state);
        frame::turned(root, state, &mut bench.shell, (was, now), None);
        for own in &mut bench.panels {
            panel_window::turned(&mut own.harness, &mut own.state, &mut bench.shell, now);
        }
        bench.shell.refreshed();
    }
}

/// What the commands asked of the program's window, kept for [`Bench::asked`]; the settings window
/// made where it is asked to show.
fn take_asked(bench: &mut Bench) {
    for request in bench.shell.take_requests() {
        if request == WindowRequest::Show(AppWindow::Settings) {
            let scale = bench.scale;
            bench
                .settings
                .get_or_insert_with(|| Settings::new(bench.shell.session(), scale));
        }
        bench.asked.push(request);
    }
}

/// The application's round of the settings window (`app.rs`, `app_action` and `refresh_apps`): one
/// widget's action, then the window refreshed. Whether a widget acted or another tab shows, whose
/// news an attendant is yet to have.
fn settings_round(bench: &mut Bench) -> bool {
    let Some(own) = &mut bench.settings else {
        return false;
    };
    let action = own.harness.pop_action_erased();
    let acted = action.is_some();
    if let Some((action, widget)) = action {
        bench.acted = type_of(&own.harness, widget);
        let action = text_menu(&mut own.harness, &bench.shell, (widget, action));
        let input = action.and_then(|action| {
            let text = gives_text(&action);
            let input = settings_window::act(&mut own.harness, &mut own.state, widget, action);
            input.zip(Some(!text))
        });
        settings_window::into_view(own.harness.render_root(), &mut own.state);
        if let Some(input) = input {
            bench.give_after(Kind::App(AppWindow::Settings), bench.window, input);
        }
    }
    let Some(own) = &mut bench.settings else {
        return acted;
    };
    let shown = bench.shell.session().settings_shown();
    settings_window::round(&mut own.harness, &mut own.state, &mut bench.shell);
    acted || bench.shell.session().settings_shown() != shown
}

/// The panels' own windows as the session has them: one widget's action given to the shell, as the
/// application gives it before any window changes; then the windows made or dropped, each brought to
/// what its guest shows, for the application refreshes every window before the next action. Whether a
/// widget acted, one of a window as it is now where none had.
fn own_windows(bench: &mut Bench) -> bool {
    let acted = panel_action(bench);
    let (window, scale) = (bench.window, bench.scale);
    let session = bench.shell.session();
    let open = |panel: &str| session.panel_window(window, panel);
    (bench.panels).retain(|own| open(own.state.panel));
    for spec in session.panels().iter().filter(|spec| open(spec.id)) {
        if !bench.panels.iter().any(|own| own.state.panel == spec.id) {
            bench.panels.push(Panel::new(window, spec.id, scale));
        }
    }
    let mut came = false;
    for Panel { harness, state } in &mut bench.panels {
        panel_window::round(harness, state, &mut bench.shell);
        let hands = panel_window::hands(harness, state);
        came |= bench.shell.hands(window, Some(state.panel), hands);
    }
    acted || came || panel_action(bench)
}

/// The next action of a widget of the panels' own windows given to the shell; whether there was one.
fn panel_action(bench: &mut Bench) -> bool {
    let window = bench.window;
    let acted = bench.panels.iter_mut().find_map(|own| {
        let (action, widget) = own.harness.pop_action_erased()?;
        bench.acted = type_of(&own.harness, widget);
        let action = text_menu(&mut own.harness, &bench.shell, (widget, action));
        let input = action.and_then(|action| {
            let text = gives_text(&action);
            let input = panel_window::act(&own.state, widget, action)?;
            let commands = panel_window::commands(&own.state, widget, text, &input);
            Some((input, commands))
        });
        panel_window::into_view(own.harness.render_root(), &own.state);
        Some((input, own.state.panel))
    });
    let Some((input, panel)) = acted else {
        return false;
    };
    if let Some(input) = input {
        bench.give_after(Kind::Panel(window, panel), window, input);
    }
    true
}

/// What the session shows brought to the widgets, and what they ask to the session; whether a
/// widget acted.
pub(crate) fn round(bench: &mut Bench) -> bool {
    if let Some(text) = bench.shell.take_copy() {
        frame::copy(&mut bench.harness, text);
    }
    let (window, state) = (bench.window, &mut bench.state);
    frame::refresh_middle(&mut bench.harness, &mut bench.shell, window, state);
    let (mut data, ran) = frame::to_show(
        &mut bench.harness,
        &mut bench.shell,
        window,
        state,
        Platform::Linux,
    );
    frame::light(&mut bench.harness, &mut data, &mut bench.state);
    let left = refresh(
        &mut bench.harness,
        bench.shell.texts(),
        &data,
        &mut bench.state,
    );
    frame::tend_canvases(&mut bench.harness, &bench.state, &bench.shell);
    let hands = frame::hands(&bench.harness, &bench.state);
    let mut acted = bench.shell.hands(bench.window, None, hands) || ran;
    // As the application: a row under the pointer that went away runs its `leave`.
    if let Some(leave) = left {
        acted = true;
        bench.shell.input(bench.window, Input::Hover(leave));
    }
    while let Some((action, widget)) = bench.harness.pop_action_erased() {
        acted = true;
        act_on(bench, (action, widget));
    }
    while let Some(event) = bench.harness.pop_root_text_event() {
        acted = true;
        bench.text_event(&event);
    }
    acted
}

#[cfg(test)]
pub(crate) fn data(bench: &Bench) -> FrameShown {
    bench.shell.frame(bench.window, Platform::Linux)
}

/// A widget's rectangle in the window.
pub(crate) fn rect(bench: &Bench, widget: WidgetId) -> Rect {
    rect_in(&bench.harness, widget)
}

/// The rows of a column stand one under another, the last line of every text in a row over the next
/// row's top, and some text among them has lines: a label given too little height draws its
/// lines out of its box.
#[cfg(test)]
pub(crate) fn rows_apart<R: Widget>(
    harness: &TestHarness<R>,
    column: masonry::core::WidgetTag<masonry::widgets::Flex>,
) {
    use masonry::widgets::Label;

    fn lowest(row: WidgetRef<'_, dyn Widget>, wraps: &mut bool) -> f64 {
        let mut low = f64::NEG_INFINITY;
        if row.downcast::<Label>().is_some() {
            let own = row.ctx().border_box();
            let own = row.ctx().window_transform().transform_rect_bbox(own);
            let last = row.ctx().last_baseline();
            *wraps |= last > row.ctx().first_baseline();
            low = own.y0 + last;
        }
        let under = row.children().into_iter().map(|row| lowest(row, wraps));
        under.fold(low, f64::max)
    }
    let rows = harness.get_widget(column).children();
    let mut wraps = false;
    let mut above = f64::NEG_INFINITY;
    for row in rows {
        let own = rect_in(harness, row.id());
        assert!(
            above <= own.y0,
            "a row ends at {above}, the next begins at {}",
            own.y0
        );
        above = lowest(row, &mut wraps).max(own.y1);
    }
    assert!(wraps, "a text of more lines than one");
}

/// The names a screen reader says of the texts typed into in the window; each has one.
#[cfg(test)]
pub(crate) fn texts_named<R: Widget>(harness: &mut TestHarness<R>) -> Vec<String> {
    let texts = nodes_of(harness, &[Role::TextInput, Role::MultilineTextInput]);
    let name = |(_, node): (_, Node)| node.label().unwrap_or_default().to_string();
    let names: Vec<String> = texts.into_iter().map(name).collect();
    assert!(names.iter().all(|name| !name.is_empty()), "{names:?}");
    names
}

/// The words of the texts in the window, as a screen reader has them.
#[cfg(test)]
pub(crate) fn labels<R: Widget>(harness: &mut TestHarness<R>) -> Vec<String> {
    let texts = nodes_of(harness, &[Role::Label]).into_iter();
    texts
        .filter_map(|(_, node)| node.value().or(node.label()).map(str::to_string))
        .collect()
}

/// The rows of the open list for a screen reader: the node, the name and whether it is the chosen one.
#[cfg(test)]
pub(crate) fn options<R: Widget>(
    harness: &mut TestHarness<R>,
) -> Vec<(NodeId, String, Option<bool>)> {
    let rows = nodes_of(harness, &[Role::ListBoxOption]).into_iter();
    rows.map(|(id, node)| {
        let name = node.label().unwrap_or_default().to_string();
        (id, name, node.is_selected())
    })
    .collect()
}

/// A click on the widget's center.
#[cfg(test)]
pub(crate) fn press(bench: &mut Bench, widget: WidgetId) {
    let center = rect(bench, widget).center();
    bench.harness.mouse_move(center);
    press_at(&mut bench.harness, center, Button::Primary, false, 1);
}

/// The mouse at `at`, logical pixels, with `held` down, its press the `count`th in a row.
fn mouse<R: Widget>(
    harness: &mut TestHarness<R>,
    at: Point,
    held: Option<Button>,
    mods: impl Into<Held>,
    count: u8,
) -> PointerState {
    let scale_factor = harness.render_root().scale_factor();
    let mut state = PointerState {
        position: PhysicalPosition::new(at.x * scale_factor, at.y * scale_factor),
        scale_factor,
        count,
        modifiers: mods.into().0,
        ..PointerState::default()
    };
    if let Some(button) = held {
        state.buttons.insert(toolkits(button));
    }
    state
}

fn toolkits(button: Button) -> PointerButton {
    match button {
        Button::Primary => PointerButton::Primary,
        Button::Secondary => PointerButton::Secondary,
        Button::Middle => PointerButton::Auxiliary,
    }
}

fn button_event(button: Button, state: PointerState) -> PointerButtonEvent {
    PointerButtonEvent {
        pointer: PRIMARY_MOUSE,
        button: Some(toolkits(button)),
        state,
    }
}

/// A press at `at`, where the pointer is, and its release.
pub(crate) fn press_at<R: Widget>(
    harness: &mut TestHarness<R>,
    at: Point,
    button: Button,
    mods: impl Into<Held>,
    count: u8,
) {
    let mods = mods.into();
    down_at(harness, at, button, mods, count);
    up_at(harness, at, button, mods, count);
}

/// A button's press at `at`, where the pointer is.
pub(crate) fn down_at<R: Widget>(
    harness: &mut TestHarness<R>,
    at: Point,
    button: Button,
    mods: impl Into<Held>,
    count: u8,
) {
    let down = mouse(harness, at, Some(button), mods, count);
    harness.process_pointer_event(PointerEvent::Down(button_event(button, down)));
    let root = harness.render_root();
    let own = (root.get_widget_with_tag(frame::ROOT)).map(|root| root.inner().noted.clone());
    let own = own.or_else(|| {
        let root = root.get_widget_with_tag(panel_window::ROOT)?;
        Some(root.inner().noted.clone())
    });
    if let Some(noted) = own {
        frame::note(root, &noted);
    }
}

/// The pointer moved to `at` with the button down: a move without it says that the button went up where
/// nobody was told.
pub(crate) fn held_to<R: Widget>(
    harness: &mut TestHarness<R>,
    at: Point,
    button: Button,
    mods: impl Into<Held>,
) {
    let current = mouse(harness, at, Some(button), mods, 1);
    harness.process_pointer_event(PointerEvent::Move(PointerUpdate {
        pointer: PRIMARY_MOUSE,
        current,
        coalesced: Vec::new(),
        predicted: Vec::new(),
    }));
}

/// Its release.
pub(crate) fn up_at<R: Widget>(
    harness: &mut TestHarness<R>,
    at: Point,
    button: Button,
    mods: impl Into<Held>,
    count: u8,
) {
    let up = mouse(harness, at, None, mods, count);
    harness.process_pointer_event(PointerEvent::Up(button_event(button, up)));
}

/// A drag from the widget's center by `by` logical pixels.
#[cfg(test)]
pub(crate) fn drag(bench: &mut Bench, widget: WidgetId, by: Vec2) {
    let center = rect(bench, widget).center();
    bench.harness.mouse_move(center);
    drag_from(&mut bench.harness, center, by);
}

/// A drag by the primary button from `at`, where the pointer is, in one step.
pub(crate) fn drag_from<R: Widget>(harness: &mut TestHarness<R>, at: Point, by: Vec2) {
    harness.mouse_button_press(Some(PointerButton::Primary));
    harness.mouse_move(at + by);
    harness.mouse_button_release(Some(PointerButton::Primary));
}

/// A key pressed and released with no modifier: its physical code and what it types or is named.
#[cfg(test)]
pub(crate) fn key(bench: &mut Bench, code: Code, logical: &Logical) {
    for event in strokes(code, logical, Mods::NONE) {
        bench.key_event(event);
    }
}

/// A key's press and its release.
fn strokes(code: Code, logical: &Logical, mods: Mods) -> [KeyboardEvent; 2] {
    let Held(modifiers) = mods.into();
    [KeyState::Down, KeyState::Up].map(|state| KeyboardEvent {
        state,
        code,
        key: logical.clone(),
        modifiers,
        ..KeyboardEvent::default()
    })
}

/// A made-up module for this crate's own tests: `acme.numbers` with a tool, commands with keys and
/// places in the menus, a panel with a window of its own and a tab of the Settings window, and who
/// says what the program leaves out of it.
#[cfg(test)]
pub(crate) mod acme {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    pub(crate) use ifpdf_ui::testing::ask;
    use ifpdf_view_commands::{
        AbsentRow, Attendant, Attending, Availability, Chord, Invocation, Key, Mods, Registrar,
        Turn, Unavailable, ViewExtension, WindowId, WindowRequest,
    };
    use ifpdf_view_extension as wire;
    use masonry::accesskit::{Action, NodeId, TreeId};
    use masonry::core::keyboard::{Code, Key as Logical};
    use masonry::core::{KeyboardEvent, Modifiers, Widget, WidgetId};
    use masonry_testing::TestHarness;
    use serde_json::{Value, json};

    use crate::widgets::combo_box::ComboBox;

    pub(crate) const ID: &str = "acme.numbers";
    pub(crate) const PANEL: &str = "acme.board";
    /// The command with a menu place and a key ([`chord`]).
    pub(crate) const LIST: &str = "acme.list";
    /// The command of the panel's own window.
    pub(crate) const WINDOW: &str = "acme.window";
    pub(crate) const TOOL: &str = "acme.count";
    /// The drawer of a module that gives a row of a long list ([`Gives::row`]).
    pub(crate) const ROWS: &str = "acme.rows";
    /// A tool no test takes in hand.
    pub(crate) const SPARE: &str = "acme.spare";
    /// The quality control tool of a module that has one ([`Gives::check`]).
    pub(crate) const CHECK: &str = "acme.check";
    /// The command that takes the color of one of the swatches ([`swatch`]) in its window.
    pub(crate) const PAINT: &str = "acme.paint";

    const TEXTS: &str = "acme-name = Numbers
acme-about = Counts
acme-tab = Numbers
panel-acme-board = Board
panel-acme-rows = Rows
tool-acme-count = Count
tool-acme-spare = Spare
check-acme-check = Number Check
    .menu = Number Check
    .description = Checks the numbers.
command-acme-list = List
    .description = Lists the numbers.
command-acme-window = Board Window
    .description = Shows the board in its own window.
command-acme-paint = Paint
    .description = Paints a number.
";

    const MODS: Mods = Mods {
        primary: true,
        shift: true,
        alt: true,
        control: false,
    };

    /// The key of [`LIST`].
    pub(crate) fn chord() -> Chord {
        Chord::new(MODS, Key::F8)
    }

    /// [`LIST`] with `on`: what the rows of every list of the module run, the first `true`.
    pub(crate) fn listed(on: bool) -> Invocation {
        Invocation {
            id: LIST.to_string(),
            settings: json!({ "on": on }),
        }
    }

    /// A field typed into, with a list of two rows or with none.
    fn field(list: bool) -> wire::Content {
        let text = |text: &str| wire::Text::Plain(text.to_string());
        let run = |settings| wire::Invocation {
            id: LIST.to_string(),
            settings,
        };
        let row = |on: bool| wire::EntryRow {
            label: text(if on { "On" } else { "Off" }),
            note: None,
            chosen: on,
            run: run(listed(on).settings),
        };
        wire::Content::Entry {
            label: text("Numbers"),
            list: text("Numbers"),
            value: text("12"),
            takes: wire::Takes::Words,
            rows: Vec::from_iter(list.then(|| vec![row(true), row(false)])),
            tabs: None,
            run: run(json!({})),
            key: "on".to_string(),
            wide: false,
            entered: None,
            focus: false,
        }
    }

    /// A number's field, which runs [`LIST`].
    pub(crate) fn number() -> wire::Content {
        let text = |text: &str| wire::Text::Plain(text.to_string());
        wire::Content::Count {
            label: text("Numbers"),
            value: "12".to_string(),
            unit: text(""),
            run: wire::Invocation {
                id: LIST.to_string(),
                settings: json!({}),
            },
            key: "on".to_string(),
        }
    }

    /// The color of a swatch nobody painted.
    pub(crate) const BLUE: [u8; 3] = [0, 70, 255];

    /// What the swatch `n` runs: View's color picker for [`PAINT`].
    pub(crate) fn picks(n: usize) -> Value {
        json!({ "id": PAINT, "settings": { "n": n } })
    }

    /// The swatch `n`, for the column of the panel's own window; the guest gives it the color picked
    /// in that window.
    pub(crate) fn swatch(n: usize) -> wire::Content {
        let run = wire::Invocation {
            id: ifpdf_view_commands::MARK_PICKER.to_string(),
            settings: picks(n),
        };
        wire::Content::Colors {
            label: wire::Text::Plain(format!("Number {n}")),
            before: None,
            options: vec![(wire::Text::Plain("Color".to_string()), BLUE, run)],
            chosen: 0,
        }
    }

    /// What a screen reader is told of the field `id`: whether its list is open, and which of
    /// expanding, collapsing and pressing it takes.
    pub(crate) fn told<R: Widget>(
        harness: &mut TestHarness<R>,
        id: WidgetId,
    ) -> (Option<bool>, [bool; 3]) {
        harness.redraw();
        let tree = harness.access_tree();
        let node = (tree.state()).node_by_tree_local_id(NodeId::from(id), TreeId::ROOT);
        let node = node.expect("an accessibility node");
        let data = node.data();
        let takes = [Action::Expand, Action::Collapse, Action::Click];
        (
            data.is_expanded(),
            takes.map(|action| data.supports_action(action)),
        )
    }

    /// What a screen reader hears of the choice `id`: its value, and whether its list is open.
    pub(crate) fn heard<R: Widget>(harness: &mut TestHarness<R>, id: WidgetId) -> (String, bool) {
        let (open, _) = told(harness, id);
        let tree = harness.access_tree();
        let node = (tree.state()).node_by_tree_local_id(NodeId::from(id), TreeId::ROOT);
        let value = node.expect("a node").value().expect("a value");
        (value, open.expect("a state"))
    }

    /// Whether the list of the field `id` is open, and whether a text is half typed in it.
    pub(crate) fn state<R: Widget>(harness: &TestHarness<R>, id: WidgetId) -> (bool, bool) {
        let field = harness.get_widget_with_id(id);
        let field = field.downcast::<ComboBox>().expect("a field");
        (field.inner().list().is_some(), field.inner().typing())
    }

    /// Alt+Down, that opens a field's list.
    pub(crate) fn alt_down() -> Chord {
        let alt = Mods {
            alt: true,
            ..Mods::NONE
        };
        Chord::new(alt, Key::Down)
    }

    /// A press of `text`'s key with Primary held.
    pub(crate) fn primary(code: Code, text: &str) -> KeyboardEvent {
        KeyboardEvent {
            code,
            key: Logical::Character(text.into()),
            modifiers: if cfg!(target_os = "macos") {
                Modifiers::META
            } else {
                Modifiers::CONTROL
            },
            ..KeyboardEvent::default()
        }
    }

    /// The guest; the own window of its panel is asked for by its command and opened by its
    /// attendant.
    struct Numbers {
        asked: Asked,
        above: Above,
        beside: Beside,
        gives: Arc<Mutex<Gives>>,
        /// The colors picked: of the swatch in the document window.
        painted: BTreeMap<(u64, u64), [u8; 3]>,
    }

    /// The document window whose own window of the panel is asked for.
    type Asked = Arc<Mutex<Option<u64>>>;

    /// The row across the top of the panel's own window, where a test gives one.
    pub(crate) type Above = Arc<Mutex<Option<wire::Content>>>;

    /// The column of the panel's own window, where a test gives one.
    pub(crate) type Beside = Arc<Mutex<Option<Vec<wire::Content>>>>;

    /// What a test gives the module's other places in place of its own.
    #[derive(Default)]
    pub(crate) struct Gives {
        pub(crate) panel: Option<wire::Content>,
        /// Each row of a long list in the drawer [`ROWS`], which is there with it alone.
        pub(crate) row: Option<wire::Content>,
        pub(crate) options: Option<wire::Content>,
        pub(crate) tags: Vec<wire::Tag>,
        pub(crate) page: Option<wire::Content>,
        /// Whether it has the quality control tool [`CHECK`].
        pub(crate) check: bool,
    }

    struct Opens(Asked);

    impl Attendant for Opens {
        fn turn(&mut self, cx: &mut Attending<'_>) -> Turn {
            if let Some(window) = self.0.lock().expect("no panic held it").take() {
                let window = WindowId(window);
                // Asked for again, it puts the panel back.
                let (panel, on) = (PANEL, !cx.session().panel_window(window, PANEL));
                cx.request(WindowRequest::PanelWindow { window, panel, on });
            }
            Turn::default()
        }
    }

    impl wire::Guest for Numbers {
        fn declare(&self) -> wire::Declaration {
            // One text of its own in Russian: what is not told of a change of language is seen by it.
            let table = |language: &str| wire::TextTable {
                language: language.to_string(),
                ftl: match language {
                    "ru" => TEXTS.replacen("Numbers", "Числа", 1),
                    _ => TEXTS.to_string(),
                },
            };
            let chord = |key: &str| {
                Some(wire::Chord {
                    mods: wire::Mods {
                        primary: MODS.primary,
                        shift: MODS.shift,
                        alt: MODS.alt,
                        control: MODS.control,
                    },
                    key: key.to_string(),
                })
            };
            let command = |id: &str, key: &str, order: u16| wire::CommandDecl {
                id: id.to_string(),
                settings: json!({
                    "type": "object",
                    "properties": { "on": { "type": "boolean" } },
                }),
                output: json!({ "type": "object" }),
                menu: Some(wire::MenuPlace {
                    menu: wire::Menu::Tools,
                    group: 90,
                    order,
                }),
                chord: chord(key),
                ..Default::default()
            };
            let whole = json!({ "type": "integer" });
            let paint = wire::CommandDecl {
                id: PAINT.to_string(),
                settings: json!({
                    "type": "object",
                    "properties": {
                        "n": whole, "r": whole, "g": whole, "b": whole,
                        "text": { "type": "string" },
                    },
                }),
                output: json!({ "type": "object" }),
                ..Default::default()
            };
            let gives = self.gives.lock().expect("no panic held it");
            let rows = gives.row.iter().map(|_| {
                let icon = wire::Icon("M4 4h16v16H4z".to_string());
                wire::PanelDecl::new(ROWS, wire::PanelPlace::Drawer(icon))
            });
            let check =
                || wire::CheckDecl::new(CHECK, wire::CheckGroup::Find, wire::Icon::default());
            wire::Declaration {
                about: wire::About {
                    id: ID.to_string(),
                    version: "1.0".to_string(),
                    author: "Acme".to_string(),
                    name: "acme-name".to_string(),
                    about: "acme-about".to_string(),
                },
                texts: vec![table("en"), table("ru")],
                commands: vec![command(LIST, "F8", 1), command(WINDOW, "F9", 2), paint],
                tools: [TOOL, SPARE]
                    .map(|id| wire::ToolDecl {
                        id: id.to_string(),
                        ..Default::default()
                    })
                    .into(),
                panels: std::iter::once(wire::PanelDecl {
                    id: PANEL.to_string(),
                    place: wire::PanelPlace::Side,
                    contexts: Vec::new(),
                    full_mode: false,
                    title: "panel-acme-board".to_string(),
                    window: Some(wire::OwnWindow {
                        command: WINDOW.to_string(),
                    }),
                })
                .chain(rows)
                .collect(),
                checks: Vec::from_iter(gives.check.then(check)),
                settings_tabs: vec![wire::SettingsTabDecl {
                    id: ID.to_string(),
                    title: "acme-tab".to_string(),
                    place: wire::SettingsPlace::Page,
                }],
                ..Default::default()
            }
        }

        fn handle(
            &mut self,
            _reach: &mut dyn wire::Reach,
            request: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            use wire::{Content, Request, Response, Text};
            let lines = |content: Vec<Content>| Response::Content(Some(Content::List(content)));
            let gives = self.gives.lock().expect("no panic held it");
            let given = match &request {
                Request::Panel { panel, .. } if panel == ROWS => {
                    return Ok(lines(vec![wire::kinds::Rows::new("long", 1).into()]));
                }
                Request::Panel { .. } => &gives.panel,
                Request::Options { .. } => &gives.options,
                Request::SettingsTab { .. } => &gives.page,
                _ => &None,
            };
            if given.is_some() {
                return Ok(Response::Content(given.clone()));
            }
            Ok(match request {
                Request::Rows { from, to, .. } => {
                    Response::Rows((from..to).map(|_| gives.row.clone()).collect())
                }
                Request::Run {
                    window,
                    command,
                    settings,
                } => {
                    if command == WINDOW {
                        *self.asked.lock().expect("no panic held it") = window;
                    }
                    if let (PAINT, Some(window)) = (command.as_str(), window) {
                        let of = |key: &str| settings[key].as_u64().expect("a number");
                        let color = ["r", "g", "b"].map(|key| of(key) as u8);
                        self.painted.insert((window, of("n")), color);
                    }
                    Response::Output(json!({}))
                }
                Request::Pick { command, settings } if command == PAINT => {
                    Response::Reply(wire::Reply::Pick {
                        title: Text::Plain(format!("Number {}", settings["n"])),
                        color: BLUE,
                        run: wire::Invocation {
                            id: PAINT.to_string(),
                            settings,
                        },
                    })
                }
                Request::Panel { .. } => lines(vec![
                    Content::Label(Text::Key("acme-about".to_string())),
                    field(true),
                ]),
                Request::Options { .. } => lines(vec![field(true), field(false)]),
                Request::Overlay { .. } => Response::Marks(Vec::new()),
                Request::Popup { .. } => Response::Popup(None),
                Request::Menu { .. } => Response::Menu(None),
                Request::Tags { .. } => Response::Tags(gives.tags.clone()),
                Request::Shape { .. } => Response::Shape(wire::PointerShape::Cross),
                Request::SettingsTab { .. } => {
                    let option = |on: bool| wire::PickOption {
                        name: Text::Plain(if on { "On" } else { "Off" }.to_string()),
                        note: Text::Plain(String::new()),
                        enabled: true,
                        run: wire::Invocation {
                            id: LIST.to_string(),
                            settings: listed(on).settings,
                        },
                    };
                    let choice = Content::Pick {
                        label: Text::Plain("Numbers".to_string()),
                        options: vec![option(true), option(false)],
                        chosen: 0,
                    };
                    let choice = Content::Setting {
                        label: Text::Plain("Numbers".to_string()),
                        control: Box::new(choice),
                        note: None,
                    };
                    lines(vec![field(true), choice])
                }
                Request::Window { window, .. } => Response::Window(Box::new(wire::WindowContent {
                    title: Text::Key("acme-name".to_string()),
                    picture: Some(Content::Picture {
                        id: "board".to_string(),
                        image: None,
                        ratio: 1.0,
                        name: Text::Key("acme-name".to_string()),
                    }),
                    above: self.above.lock().expect("no panic held it").clone(),
                    beside: Some(Content::List({
                        let given = self.beside.lock().expect("no panic held it");
                        let mut given = given.clone().unwrap_or_else(|| vec![field(true)]);
                        for content in &mut given {
                            let Content::Colors { options, .. } = content else {
                                continue;
                            };
                            let n = options[0].2.settings["settings"]["n"].as_u64();
                            let painted = n.and_then(|n| self.painted.get(&(window, n)));
                            options[0].1 = painted.copied().unwrap_or(options[0].1);
                        }
                        given
                    })),
                    status: None,
                })),
                _ => Response::Done,
            })
        }
    }

    /// What the program says of the module now.
    #[derive(Default)]
    pub(crate) struct Says {
        pub(crate) withheld: Vec<&'static str>,
        pub(crate) pages_of_view: Vec<&'static str>,
        /// The built-in extensions it names as it registers.
        pub(crate) built_in: Vec<&'static str>,
        pub(crate) unavailable: Vec<&'static str>,
        pub(crate) gray: Vec<ifpdf_view_commands::Gray>,
    }

    /// Why it says an extension cannot be used.
    pub(crate) const WHY: &str = "Ask the board";

    /// Who says it, at the test's word.
    #[derive(Default)]
    pub(crate) struct Provider(Mutex<Says>, AtomicU64);

    impl Provider {
        pub(crate) fn saying(says: Says) -> Arc<Provider> {
            Arc::new(Provider(Mutex::new(says), AtomicU64::new(0)))
        }

        pub(crate) fn say(&self, says: Says) {
            *self.0.lock().expect("no panic held it") = says;
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Availability for Provider {
        fn unavailable(&self, id: &str) -> Option<Unavailable> {
            let says = self.0.lock().expect("no panic held it");
            says.unavailable.contains(&id).then(|| Unavailable {
                reason: ifpdf_view_commands::Text::Plain(WHY.to_string()),
                more: None,
                action: Some(ifpdf_view_commands::Action {
                    label: ifpdf_view_commands::Text::Plain("Show the List".to_string()),
                    run: listed(true),
                }),
            })
        }

        fn built_in(&self) -> Vec<&'static str> {
            self.0.lock().expect("no panic held it").built_in.clone()
        }

        fn absent(&self) -> Vec<AbsentRow> {
            Vec::new()
        }

        fn withheld(&self) -> Vec<&'static str> {
            self.0.lock().expect("no panic held it").withheld.clone()
        }

        fn gray(&self) -> Vec<ifpdf_view_commands::Gray> {
            self.0.lock().expect("no panic held it").gray.clone()
        }

        fn pages_of_view(&self) -> Vec<&'static str> {
            let says = self.0.lock().expect("no panic held it");
            says.pages_of_view.clone()
        }

        fn revision(&self) -> u64 {
            self.1.load(Ordering::SeqCst)
        }
    }

    /// View with the module and its provider.
    pub(crate) fn registrar() -> (Registrar, Arc<Provider>) {
        registrar_saying(Says::default())
    }

    /// [`registrar`], its provider saying `says` from the start.
    pub(crate) fn registrar_saying(says: Says) -> (Registrar, Arc<Provider>) {
        registrar_with(says, Beside::default())
    }

    /// [`registrar_saying`], `beside` the column of its panel's own window.
    pub(crate) fn registrar_with(says: Says, beside: Beside) -> (Registrar, Arc<Provider>) {
        registrar_of(says, Above::default(), beside)
    }

    /// [`registrar_with`], `above` the row across the top of that window.
    pub(crate) fn registrar_of(
        says: Says,
        above: Above,
        beside: Beside,
    ) -> (Registrar, Arc<Provider>) {
        registrar_giving(says, above, beside, Arc::default())
    }

    /// [`registrar_of`], `gives` what its other places show.
    pub(crate) fn registrar_giving(
        says: Says,
        above: Above,
        beside: Beside,
        gives: Arc<Mutex<Gives>>,
    ) -> (Registrar, Arc<Provider>) {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let asked = Asked::default();
        let opens = Opens(Arc::clone(&asked));
        let make = Arc::new(move || {
            Box::new(Numbers {
                asked: Arc::clone(&asked),
                above: Arc::clone(&above),
                beside: Arc::clone(&beside),
                gives: Arc::clone(&gives),
                painted: BTreeMap::new(),
            }) as Box<dyn wire::Guest>
        });
        let own = Box::new(move |r: &mut _| Registrar::attendant(r, Box::new(opens)));
        (registrar.guest_module_with(make, own)).expect("the module registers");
        let provider = Provider::saying(says);
        (registrar.availability(provider.clone())).expect("the first");
        (registrar, provider)
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_view_commands::{Registrar, ViewExtension};
    use ifpdf_view_extension as wire;
    use serde_json::json;

    use super::*;

    /// A guest whose panel is another at each asking, with a picture, which tells its size as it is
    /// built.
    /// Its picture changes at each answer once its command has run.
    #[derive(Default)]
    struct Restless(u32, bool);

    impl wire::Guest for Restless {
        fn declare(&self) -> wire::Declaration {
            wire::Declaration {
                about: wire::About {
                    id: "acme.restless".to_string(),
                    version: "1.0".to_string(),
                    author: "Acme".to_string(),
                    name: "restless-name".to_string(),
                    about: "restless-name".to_string(),
                },
                texts: ["en", "ru"]
                    .map(|language| wire::TextTable {
                        language: language.to_string(),
                        ftl: "restless-name = Restless\npanel-restless-board = Board\n\
                              command-restless-start = Start\n    .description = Starts.\n"
                            .to_string(),
                    })
                    .into(),
                panels: vec![wire::PanelDecl {
                    id: "restless.board".to_string(),
                    place: wire::PanelPlace::Side,
                    contexts: Vec::new(),
                    full_mode: false,
                    title: "panel-restless-board".to_string(),
                    window: None,
                }],
                commands: vec![wire::CommandDecl {
                    id: "restless.start".to_string(),
                    settings: json!({ "type": "object", "properties": {} }),
                    output: json!({ "type": "object" }),
                    ..Default::default()
                }],
                ..Default::default()
            }
        }

        fn handle(
            &mut self,
            _reach: &mut dyn wire::Reach,
            request: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            Ok(match request {
                wire::Request::Run { .. } => {
                    self.1 = true;
                    wire::Response::Output(json!({}))
                }
                wire::Request::Panel { .. } => {
                    self.0 += u32::from(self.1);
                    let picture = wire::Content::Picture {
                        id: format!("board-{}", self.0),
                        image: None,
                        ratio: 1.0,
                        name: wire::Text::Key("restless-name".to_string()),
                    };
                    wire::Response::Content(Some(wire::Content::List(vec![picture])))
                }
                _ => wire::Response::Done,
            })
        }
    }

    /// A module's author sees which widget keeps the bench from its rest, not a test that hangs.
    #[test]
    #[should_panic(
        expected = "a widget acts at each refresh: PictureView, last run restless.start {}"
    )]
    fn a_widget_that_acts_at_each_refresh_ends_the_settling() {
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let make = Arc::new(|| Box::new(Restless::default()) as Box<dyn wire::Guest>);
        registrar.guest_module(make).expect("the module registers");
        let mut bench = bench_at(
            "ifPDF View",
            registrar,
            Arc::new(EngineRender),
            (900, 600),
            1.0,
            None,
        );
        bench.run("restless.start", json!({}));
    }
}
