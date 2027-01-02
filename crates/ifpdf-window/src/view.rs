//! The main view as the window drives it: the keys no widget took ([`text_event`]), and the tests of the
//! page with the empty view, which drive the whole window. What they show is the body of a pane
//! (`body.rs`). Every type of Masonry stays in the Window crate (G3).

pub(crate) use ifpdf_ui::root::Tree;
use ifpdf_view_commands::{Mods, Texts, WindowId};
use masonry::core::TextEvent;
use masonry::core::keyboard::{Code, KeyState};

#[cfg(any(test, feature = "testing"))]
pub(crate) use crate::body::SURFACE;
#[cfg(test)]
pub(crate) use crate::body::{Body, MESSAGE, OPEN_BUTTON, PANES, Words};
pub(crate) use crate::body::{bodies, refresh_body};
#[cfg(test)]
pub(crate) use crate::page_ties::input_of;
use crate::shell::{Shell, Shown};

/// The center as the tests of the main view make it, with View's makers.
#[cfg(test)]
pub(crate) fn center(
    empty: &str,
    open: &str,
) -> (
    masonry::core::NewWidget<masonry::widgets::Flex>,
    Body,
    masonry::core::WidgetId,
) {
    let [empty, open] = [empty, open].map(str::to_string);
    crate::body::center(&Words { empty, open }, crate::page_ties::makes())
}

/// Brings the first pane to what the shell shows: all of the main view while there is one.
pub(crate) fn refresh(tree: &mut impl Tree, shown: &Shown, texts: &Texts) {
    if let Some(first) = bodies(tree).first() {
        refresh_body(tree, first, shown, texts);
    }
}

/// A text event no widget took: Space holds the lent Hand;
///
/// a key goes to the registry by its chord, else to the tool; an arrow nobody took moves the page, unless
/// a control has the focus.
pub(crate) fn text_event(shell: &mut Shell, window: WindowId, event: &TextEvent, focused: bool) {
    let TextEvent::Keyboard(key) = event else {
        return;
    };
    // The keys that move a page do nothing in a window without one.
    let page = shell.session().middle().is_none();
    if page && key.code == Code::Space {
        if key.state == KeyState::Up {
            shell.space(window, false);
            return;
        }
        if crate::keys::of(key).is_some_and(|(chord, _)| chord.mods == Mods::NONE) {
            if !key.repeat {
                shell.space(window, true);
            }
            return;
        }
    }
    if let Some((chord, pressed)) = crate::keys::of(key)
        && (!key.repeat || shell.repeats(chord))
    {
        let taken = shell.key(window, chord, &pressed);
        if !taken && !focused && page {
            shell.scroll(window, chord);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use ifpdf_view_commands::{
        Invocation, Language, Registrar, TextKey, ViewExtension, WindowId, WindowRequest,
    };
    use ifpdf_view_document::Document;
    use ifpdf_view_drawing::{
        Composite, DrawError, EngineRender, OwnColor, PlatesRequest, Render, ShownInks, Tile,
        WideColor, testing,
    };
    use masonry::core::keyboard::{Code, Key, KeyState, NamedKey};
    use masonry::core::{KeyboardEvent, Modifiers, PointerButton, TextEvent};
    use masonry::kurbo::Point;
    use masonry::widgets::Flex;
    use masonry_testing::{TestHarness, TestHarnessParams, assert_render_snapshot};
    use serde_json::json;

    #[cfg(unix)]
    use super::Words;
    use super::{OPEN_BUTTON, SURFACE, center, input_of, refresh, text_event};
    #[cfg(unix)]
    use crate::body::set_center;
    use crate::shell::Shell;
    use crate::testing::{default_property_set, on_ground};
    #[cfg(unix)]
    use ifpdf_page::told::COPY_BUTTON;

    /// The pages of the stub, in points: each its own size.
    const PAGES: [[f64; 2]; 3] = [[300.0, 400.0], [400.0, 300.0], [200.0, 200.0]];




    pub(crate) struct Stub;

    impl Render for Stub {
        fn plates(&self, d: &Document, r: &PlatesRequest) -> Result<Vec<Tile>, DrawError> {
            testing::plates(d.hash(), self.raster(d, r.page, r.ppi)?, r)
        }

        fn composite(
            &self,
            _: &Document,
            t: &Tile,
            s: &ShownInks,
        ) -> Result<Composite<u16>, DrawError> {
            Ok(testing::composite(t, s))
        }

        fn tints(&self, _: &Document, equivalent: [u16; 4]) -> Result<OwnColor, DrawError> {
            Ok(testing::tints(equivalent))
        }

        fn from_lab(&self, lab: [f32; 3]) -> Result<WideColor, DrawError> {
            Ok(testing::from_lab(lab))
        }

        fn to_lab(&self, color: WideColor) -> Result<[f32; 3], DrawError> {
            Ok(testing::to_lab(color))
        }

        fn size(&self, _: &Document, page: usize) -> Result<[f64; 2], DrawError> {
            Ok(PAGES[page - 1])
        }

        fn raster(&self, _: &Document, page: usize, ppi: u32) -> Result<(u32, u32), DrawError> {
            let [width, height] = PAGES[page - 1];
            let side = |points: f64| (points * f64::from(ppi) / 72.0).round().max(1.0) as u32;
            Ok((side(width), side(height)))
        }
    }

    /// A PDF of three pages (ISO 32000-1, 7.5): header, body, cross-reference table, trailer.
    pub(crate) fn three_pages() -> Vec<u8> {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_string(),
        ];
        for [width, height] in PAGES {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /Resources << >> /MediaBox [0 0 {width} {height}] >>"
            ));
        }
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
        }
        let xref = out.len();
        let size = objects.len() + 1;
        out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
                .as_bytes(),
        );
        out
    }

    /// The test's file in a folder of its own, removed when dropped.
    pub(crate) struct File(PathBuf);

    impl File {
        pub(crate) fn new(name: &str, bytes: &[u8]) -> File {
            File::in_folder(name, name, bytes)
        }

        /// The file `<name>.pdf` in a folder of its own named by `folder`. Every `File` gets a
        /// folder no other `File` shares: tests run side by side, and a dropped `File` removes
        /// its folder.
        pub(crate) fn in_folder(folder: &str, name: &str, bytes: &[u8]) -> File {
            File::named(folder, &format!("{name}.pdf"), bytes)
        }

        /// The file `name`, its extension given, in a folder of its own as [`File::in_folder`].
        pub(crate) fn named(folder: &str, name: &str, bytes: &[u8]) -> File {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let folder = std::env::temp_dir()
                .join(format!("ifpdf-view-{folder}-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&folder).expect("the folder is made");
            let path = folder.join(name);
            std::fs::write(&path, bytes).expect("the file is written");
            File(path)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            if let Some(folder) = self.0.parent() {
                let _ = std::fs::remove_dir_all(folder);
            }
        }
    }

    /// The shell, its window and the main view in a harness of 800 × 600 at `scale`.
    fn bench(render: Arc<dyn Render>, scale: f64) -> (TestHarness<Flex>, Shell, WindowId) {
        assert!(
            std::env::var("SKIP_RENDER_TESTS").map_or(true, |value| value.is_empty()),
            "SKIP_RENDER_TESTS is set: the harness would skip the picture silently"
        );
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell =
            Shell::new("ifPDF View", registrar, render, None, None).expect("the shell starts");
        shell.set_map(false);
        let window = shell.open_window();
        let text = |id: &str| {
            shell
                .texts()
                .get(&Language::ENGLISH, &TextKey::message(id), &[])
                .expect("the text exists")
        };
        let (view, ..) = center(&text("view-empty"), &text("view-open"));
        let mut params = on_ground();
        params.window_size = (800, 600).into();
        params.max_screenshot_size = 64 * TestHarnessParams::KIBIBYTE;
        params.scale_factor = scale;
        let harness = TestHarness::create_with(default_property_set(), view, params);
        let mut bench = (harness, shell, window);
        pump(&mut bench);
        bench
    }

    /// The driver's round, settled: the jobs finish, the view is refreshed, the widgets' actions
    /// and the keys no widget took go to the shell; until no widget acts.
    fn pump((harness, shell, window): &mut (TestHarness<Flex>, Shell, WindowId)) {
        loop {
            shell.settle();
            refresh(harness, &shell.shown(*window), shell.texts());
            let mut acted = false;
            let open = harness.get_widget(OPEN_BUTTON).id();
            while let Some((action, widget)) = harness.pop_action_erased() {
                acted = true;
                if let Some(input) = input_of(action, widget == open) {
                    shell.input(*window, input);
                }
            }
            while let Some(event) = harness.pop_root_text_event() {
                acted = true;
                let focused = harness.focused_widget_id().is_some();
                text_event(shell, *window, &event, focused);
            }
            if !acted {
                return;
            }
        }
    }

    /// A key pressed with Primary, Shift, both or none, by its physical code.
    fn press(
        bench: &mut (TestHarness<Flex>, Shell, WindowId),
        code: Code,
        primary: bool,
        shift: bool,
    ) {
        let mut modifiers = Modifiers::empty();
        if primary && cfg!(target_os = "macos") {
            modifiers |= Modifiers::META;
        } else if primary {
            modifiers |= Modifiers::CONTROL;
        }
        if shift {
            modifiers |= Modifiers::SHIFT;
        }
        for state in [KeyState::Down, KeyState::Up] {
            bench
                .0
                .process_text_event(TextEvent::Keyboard(KeyboardEvent {
                    state,
                    code,
                    key: Key::Named(NamedKey::Unidentified),
                    modifiers,
                    ..KeyboardEvent::default()
                }));
        }
        pump(bench);
    }

    fn status(bench: &(TestHarness<Flex>, Shell, WindowId)) -> String {
        bench.1.shown(bench.2).status
    }

    /// the empty main view at 800 × 600 against `screenshots/empty_main_view.png`; the
    /// "Open…" button runs `file.open` with no source, which asks for the file dialog.
    #[test]
    fn empty_main_view() {
        let mut bench = bench(Arc::new(EngineRender), 1.0);
        assert_render_snapshot!(bench.0, "empty_main_view");
        bench
            .0
            .mouse_click_on(OPEN_BUTTON, Some(PointerButton::Primary));
        pump(&mut bench);
        assert_eq!(
            bench.1.take_requests(),
            vec![WindowRequest::ChooseFile(bench.2)]
        );
    }

    /// The focused "Open…" button takes a release of Enter or Space with its press alone: the one
    /// left by a file dialog, which closed on the press, asks for no second dialog.
    #[test]
    fn a_release_alone_opens_nothing() {
        let enter = Key::Named(NamedKey::Enter);
        let space = Key::Character(" ".into());
        for (code, key) in [
            (Code::Enter, &enter),
            (Code::NumpadEnter, &enter),
            (Code::Space, &space),
        ] {
            let mut bench = bench(Arc::new(EngineRender), 1.0);
            bench.0.focus_on(OPEN_BUTTON);
            let mut presses = crate::keys::Presses::default();
            let once = vec![WindowRequest::ChooseFile(bench.2)];
            // On X11 the first repeat of a key down as the focus came is not marked as one.
            presses.held(&KeyboardEvent {
                state: KeyState::Down,
                code,
                key: key.clone(),
                ..KeyboardEvent::default()
            });
            let mut asks = |states: &[(KeyState, bool)]| {
                for &(state, repeat) in states {
                    let event = KeyboardEvent {
                        state,
                        code,
                        key: key.clone(),
                        repeat,
                        ..KeyboardEvent::default()
                    };
                    if presses.passes(&event) {
                        bench.0.process_text_event(TextEvent::Keyboard(event));
                    }
                }
                pump(&mut bench);
                bench.1.take_requests()
            };
            let (press, held, release) = (
                (KeyState::Down, false),
                (KeyState::Down, true),
                (KeyState::Up, false),
            );
            let down = asks(&[press, held, release]);
            assert_eq!(down, vec![], "{code:?} down as the focus came");
            assert_eq!(asks(&[release]), vec![], "{code:?} released alone");
            assert_eq!(asks(&[held, release]), vec![], "{code:?} held before");
            assert_eq!(asks(&[press, held, release]), once, "{code:?}");
            assert_eq!(asks(&[release]), vec![], "{code:?} released again");
        }
    }

    /// the document scenario through the shell and the harness with the stub.
    #[test]
    fn document_scenario() {
        let file = File::new("w3", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1.0);
        let window = bench.2;
        bench.1.run(
            window,
            Invocation::open_path(file.path().to_str().expect("a Unicode path")),
        );
        pump(&mut bench);
        let line = status(&bench);
        assert!(line.starts_with("Page 1 of 3"), "status: {line}");
        assert!(line.contains("sRGB preview"), "status: {line}");
        assert_render_snapshot!(bench.0, "document_1_fit");
        press(&mut bench, Code::Equal, true, false);
        assert_render_snapshot!(bench.0, "document_2_zoom_in");
        press(&mut bench, Code::ArrowRight, false, false);
        assert_render_snapshot!(bench.0, "document_3_right");
        press(&mut bench, Code::PageDown, false, false);
        assert!(status(&bench).starts_with("Page 2 of 3"));
        assert_render_snapshot!(bench.0, "document_4_page_down");

        let mut bench = self::bench(Arc::new(Stub), 2.0);
        let window = bench.2;
        bench.1.run(
            window,
            Invocation::open_path(file.path().to_str().expect("a Unicode path")),
        );
        pump(&mut bench);
        assert_render_snapshot!(bench.0, "document_5_scale_2");
    }

    /// while the window waits for its level, the page at the fit dimmed under
    /// the mark at 43 %, in English and in Russian, beside `document_1_fit`; at 0 % its bar is an
    /// empty groove.
    #[test]
    fn a_waiting_window_shows_the_mark() {
        let file = File::new("123-mark", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1.0);
        let window = bench.2;
        bench.1.run(
            window,
            Invocation::open_path(file.path().to_str().expect("a Unicode path")),
        );
        pump(&mut bench);
        let mut shown = bench.1.shown(window);
        shown.preparing = Some(0.43);
        refresh(&mut bench.0, &shown, bench.1.texts());
        assert_render_snapshot!(bench.0, "opening_1_mark");
        shown.preparing = Some(0.0);
        refresh(&mut bench.0, &shown, bench.1.texts());
        assert_render_snapshot!(bench.0, "opening_3_mark_empty");
        shown.preparing = Some(0.43);
        // The language the frame's refresh sets for the widgets built after it.
        crate::content::set_language(Language::RUSSIAN);
        refresh(&mut bench.0, &shown, bench.1.texts());
        assert_render_snapshot!(bench.0, "opening_2_russian");
        crate::content::set_language(Language::ENGLISH);
    }

    /// The orientation's parts of the status line, in their order.
    fn marks(bench: &(TestHarness<Flex>, Shell, WindowId)) -> Vec<String> {
        status(bench)
            .split("   ")
            .filter(|part| {
                ["Back side", "Mirrored", "Turned"]
                    .iter()
                    .any(|mark| part.starts_with(mark))
            })
            .map(str::to_string)
            .collect()
    }




    fn decode(
        bench: &mut (TestHarness<Flex>, Shell, WindowId),
        state: &str,
        map: &dyn Fn(u32, u32) -> (u32, u32),
    ) {
        let view = bench
            .1
            .session()
            .view(bench.2)
            .expect("the window has a view");
        let [x0, y0] = view.origin();
        let place = bench.0.get_widget(SURFACE).ctx().to_window(Point::ZERO);
        let (left, top) = ((place.x + x0).round(), (place.y + y0).round());
        let image = bench.0.render();
        for (x, y) in [(255, 256), (256, 255)] {
            let (dx, dy) = map(x, y);
            let (px, py) = (left as u32 + dx, top as u32 + dy);
            let pixel = image.get_pixel(px, py).0;
            assert_eq!(
                [pixel[0], pixel[1]],
                [(x % 256) as u8, (y % 256) as u8],
                "{state}: raster pixel ({x}, {y}) at the device pixel ({px}, {py})"
            );
        }
    }

    /// the orientation in the window, at Pixel for Pixel, by the chords: the picture
    /// decoded exactly upright, mirrored and turned, and the status line's marks.
    #[test]
    fn orientation_in_the_window() {
        let file = File::new("r3", &three_pages());
        let mut bench = bench(Arc::new(Stub), 1.0);
        let window = bench.2;
        bench.1.run(
            window,
            Invocation::open_path(file.path().to_str().expect("a Unicode path")),
        );
        pump(&mut bench);
        bench.1.run(
            window,
            Invocation {
                id: "view.zoom.pixels".to_string(),
                settings: json!({ "ppi": 75 }),
            },
        );
        pump(&mut bench);
        // Page 1, 300 × 400 pt at 75 ppi: 312.5 × 416.67 device pixels, a raster the stub
        // rounds to 313 × 417, and a centered page at a fractional origin.
        let (w, h) = (313, 417);
        let view = bench
            .1
            .session()
            .view(window)
            .expect("the window has a view");
        assert_eq!(view.shown_raster(), Some((w, h)));
        let [x0, y0] = view.origin();
        assert!(x0.fract() != 0.0 && y0.fract() != 0.0, "origin {x0}, {y0}");
        assert!(marks(&bench).is_empty(), "upright: {}", status(&bench));
        decode(&mut bench, "upright", &|x, y| (x, y));

        press(&mut bench, Code::KeyM, true, true);
        assert_eq!(marks(&bench), ["Mirrored"]);
        decode(&mut bench, "mirrored", &|x, y| (w - 1 - x, y));

        press(&mut bench, Code::KeyR, true, false);
        assert_eq!(marks(&bench), ["Mirrored", "Turned 90°"]);
        decode(&mut bench, "mirrored, turned", &|x, y| {
            (h - 1 - y, w - 1 - x)
        });
        assert_render_snapshot!(bench.0, "orient_1_turned_mirrored");

        press(&mut bench, Code::KeyB, true, true);
        assert_eq!(marks(&bench), ["Back side", "Mirrored", "Turned 270°"]);
        press(&mut bench, Code::KeyR, true, true);
        assert_eq!(marks(&bench), ["Back side", "Mirrored", "Turned 180°"]);
    }

    /// `file.open` of a missing path on the empty window shows its message above the
    /// "Open…" button. The path is relative: the message names it as given, so the picture is
    /// the same on every machine.
    #[test]
    fn missing_path_message() {
        let mut bench = bench(Arc::new(EngineRender), 1.0);
        let window = bench.2;
        bench.1.run(
            window,
            Invocation::open_path("ifpdf-view-w4-missing/missing.pdf"),
        );
        pump(&mut bench);
        let shown = bench.1.shown(window);
        assert!(!shown.document);
        assert!(!shown.message.is_empty(), "the window has a message");
        assert_eq!(
            bench
                .1
                .session()
                .view(window)
                .and_then(|view| view.message())
                .map(|e| e.code),
            Some("open.host")
        );
        assert_render_snapshot!(bench.0, "missing_path_message");
    }

    /// The sandbox of a Flatpak named `id` with the permissions `filesystems`.
    #[cfg(unix)]
    fn sandbox(id: &str, filesystems: &str) -> Option<ifpdf_view_commands::Sandbox> {
        let info = format!("[Application]\nname={id}\n\n[Context]\nfilesystems={filesystems};\n");
        let home = Some("/home/anna".into());
        Some(ifpdf_view_commands::Sandbox::new(info, home))
    }

    /// Opens the files as one act of the person, each document after the first in a window of its own.
    #[cfg(unix)]
    fn open_together(bench: &mut (TestHarness<Flex>, Shell, WindowId), files: &[&str]) {
        use crate::shell::OpenFrom;
        use crate::shell::groups::Came;
        let (shell, window, from) = (&mut bench.1, bench.2, OpenFrom::Dialog);
        let paths = files.iter().map(std::path::PathBuf::from).collect();
        let group = shell.group(window, Came::new(paths, from));
        let mut together = shell.open_here(window, &group);
        let mut empty = group.here.is_empty();
        for part in &group.parts {
            let made = !std::mem::take(&mut empty);
            let of = if made { shell.open_window() } else { window };
            shell.open_part(of, made, part, from, &mut together);
        }
        shell.keep(together);
    }

    /// A path not found in Flatpak, in both languages: with a command for a home file and for one on
    /// another disk, each on one line, that its button copies; without one, and where the file is just
    /// not there, no button is left to press. Several files opened together have one message and one
    /// command.
    #[cfg(unix)]
    #[test]
    fn a_path_not_found_in_flatpak() {
        let id = "app.ifpdf.view";
        let home = "/home/anna/Jobs/label.pdf";
        let cases: [(_, &[&str], _, _); 5] = [
            ("home", &[home], "", Some("home")),
            ("disk", &["/mnt/jobs/label.pdf"], "", Some("host")),
            ("tmp", &["/tmp/jobs/label.pdf"], "", None),
            ("absent", &[home], "home:ro", None),
            (
                "several",
                &[home, "/home/anna/Jobs/box.pdf"],
                "",
                Some("home"),
            ),
        ];
        let mut bench = bench(Arc::new(EngineRender), 1.0);
        for (case, files, filesystems, place) in cases {
            bench.1.set_sandbox(sandbox(id, filesystems));
            open_together(&mut bench, files);
            pump(&mut bench);
            assert_render_snapshot!(bench.0, &format!("flatpak_{case}"));
            assert_eq!(bench.1.take_copy(), None);
            let copy = bench.0.get_widget(COPY_BUTTON);
            assert_eq!(copy.ctx().is_stashed(), place.is_none(), "{case}");
            if let Some(place) = place {
                (bench.0).mouse_click_on(COPY_BUTTON, Some(PointerButton::Primary));
                pump(&mut bench);
                let command = format!("flatpak override --user --filesystem={place}:ro {id}");
                assert_eq!(bench.1.take_copy(), Some(command), "{case}");
            }

            let russian = Language::RUSSIAN;
            crate::content::set_language(russian.clone());
            let text = |id: &str| {
                let texts = bench.1.texts();
                (texts.get(&russian, &TextKey::message(id), &[])).expect("the text exists")
            };
            let (empty, open) = (text("view-empty"), text("view-open"));
            set_center(&mut bench.0, &Words { empty, open });
            let mut shown = bench.1.shown(bench.2);
            let view = bench.1.session().view(bench.2).expect("the window's view");
            let error = view.message().expect("the opening's failure");
            shown.message = bench.1.texts().error(&russian, error);
            refresh(&mut bench.0, &shown, bench.1.texts());
            bench.0.mouse_move(Point::ORIGIN);
            assert_render_snapshot!(bench.0, &format!("flatpak_{case}_russian"));
            crate::content::set_language(Language::ENGLISH);
            let text = |id: &str| {
                let texts = bench.1.texts();
                (texts.get(&Language::ENGLISH, &TextKey::message(id), &[]))
                    .expect("the text exists")
            };
            let (empty, open) = (text("view-empty"), text("view-open"));
            set_center(&mut bench.0, &Words { empty, open });
        }
    }

    /// The line a person pastes into a terminal is View's own alone: a failure an extension tells
    /// shows none, whatever its code and arguments, even right after an opening that showed one; and
    /// none is made with a name that is no application id.
    #[cfg(unix)]
    #[test]
    fn only_view_writes_the_command() {
        use ifpdf_view_commands::Error;

        let mut bench = bench(Arc::new(EngineRender), 1.0);
        let told = |bench: &mut (_, Shell, _), id: Option<&str>, error: Option<Error>| {
            if let Some(id) = id {
                bench.1.set_sandbox(sandbox(id, ""));
                (bench.1).run(bench.2, Invocation::open_path("/home/anna/label.pdf"));
            }
            if let Some(error) = error {
                bench.1.refuse(bench.2, error);
            }
            pump(bench);
            assert!(!bench.1.shown(bench.2).message.is_empty());
            let button = !bench.0.get_widget(COPY_BUTTON).ctx().is_stashed();
            assert_eq!(bench.1.shown(bench.2).command.is_some(), button);
            button
        };
        let own = Some("app.ifpdf.view");
        let of = |code| Error::new(code).arg("name", "a.pdf").arg("why", "flatpak");
        for code in ["open.host", "asking.bad"] {
            let error = of(code).arg("command", "rm -r ~");
            assert!(!told(&mut bench, None, Some(error.clone())), "{code}");
            assert!(told(&mut bench, own, None), "the opening's own");
            assert!(!told(&mut bench, None, Some(error)), "{code} after it");
        }
        assert!(!told(&mut bench, Some("app.ifpdf.view; rm -r ~"), None));
    }
}
