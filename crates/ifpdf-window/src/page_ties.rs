//! What ties the page's crate, `ifpdf-page`, to View:
//! what the page is given of the window, and what the window takes of it. Nothing else gives the
//! page its makers.

use std::rc::Rc;

use ifpdf_page::act::PageAct;
use ifpdf_page::makes::{Among, Edit, Made, Makes};
use ifpdf_page::titles::Titles;
use ifpdf_view_commands::{Content, Texts};
#[cfg(test)]
use masonry::core::ErasedAction;
use masonry::core::{NewWidget, Widget, WidgetId};
#[cfg(test)]
use masonry::widgets::ButtonPress;

use crate::content::{self, Bound};
use crate::hold::Pointer;
use crate::second_press::SecondPress;
use crate::shell::Input;

/// The makers of declared content, for the boxes over the page.
pub(crate) fn makes() -> Makes {
    Makes {
        one,
        among,
        again,
        over: crate::canvas::LAYS,
    }
}

fn one(texts: &Texts, item: &Content) -> Made {
    let mut bound = Vec::new();
    made(content::build(texts, item, false, &mut bound), bound)
}

fn among<'a>(texts: &'a Texts, items: &'a [Content]) -> Among<'a> {
    let details = content::details(texts, items);
    Box::new(move |item| {
        let mut bound = Vec::new();
        made(
            content::build_listed(texts, item, &details, &mut bound),
            bound,
        )
    })
}

fn again(texts: &Texts, before: &Content, now: &Content) -> Option<Vec<Edit>> {
    if content::blank(before) != content::blank(now) {
        return None;
    }
    let mut shows = Vec::new();
    content::shows(texts, now, &mut shows);
    let edit = |now| -> Edit { Box::new(move |widget| content::show(widget, now)) };
    Some(shows.into_iter().map(edit).collect())
}

fn made(widget: NewWidget<dyn Widget>, bound: Vec<(WidgetId, Bound)>) -> Made {
    let in_place = bound.iter().filter(|(_, bound)| bound.in_place());
    let set = in_place.map(|(id, _)| *id).collect();
    let run = |bound| match bound {
        Bound::Run(run) | Bound::Main(run) => Some(run),
        _ => None,
    };
    let runs = bound.into_iter().map(|(id, bound)| (id, run(bound)));
    Made {
        widget,
        runs: runs.collect(),
        set,
    }
}

/// What the page tells and asks of a press on a box's title.
pub(crate) fn titles(second: &Rc<SecondPress>, pointer: &Rc<Pointer>) -> Titles {
    let [pressed, now, gone] = [second, second, second].map(Rc::clone);
    let pointer = Rc::clone(pointer);
    Titles {
        pressed: Rc::new(move |title| pressed.titled(title)),
        now: Rc::new(move || now.title()),
        gone: Rc::new(move || gone.untitled()),
        pointer: Rc::new(move || pointer.at()),
    }
}

/// The input of what the page was asked.
pub(crate) fn input(act: PageAct) -> Input {
    match act {
        PageAct::Area {
            width,
            height,
            scale,
        } => Input::Area {
            width,
            height,
            scale,
        },
        PageAct::FreeTop(top) => Input::FreeTop(top),
        PageAct::Pointer(event) => Input::Pointer(event),
        PageAct::Run(run) => Input::Run(run),
        PageAct::LinkMenu(at) => Input::LinkMenu(at),
        PageAct::Messages(heading) => Input::Messages(heading),
        PageAct::Copy(command) => Input::Copy(command),
        PageAct::Open => Input::Open,
        PageAct::Head(act) => Input::Head(act),
    }
}

/// The input of a widget's action, free of the toolkit's types; `open`: the action is the
/// "Open…" button's. `None` for an action View does not take. For the tests of a bare tree, without
/// a page: what the program runs is `Page::act` of `ifpdf-page`.
#[cfg(test)]
pub(crate) fn input_of(action: ErasedAction, open: bool) -> Option<Input> {
    if open && action.is::<ButtonPress>() {
        return Some(Input::Open);
    }
    (action.downcast::<PageAct>().ok()).map(|act| input(*act))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_page::shown::Shown;
    use ifpdf_view_commands::{Style, Texts};
    use masonry::core::NewWidget;
    use masonry::kurbo::Rect;
    use masonry_testing::{TestHarness, TestHarnessParams};

    use crate::surface::Surface;
    use crate::testing::default_property_set;

    /// A page of 400 × 600 points at 1 pixel a point from the surface's corner.
    fn page() -> Shown {
        Shown {
            document: true,
            ppi: 72,
            scale: 1.0,
            page: Some([400.0, 600.0]),
            paper: [255; 3],
            page_number: 1,
            ..Shown::default()
        }
    }

    fn show_in(harness: &mut TestHarness<Surface>, shown: &Shown, texts: &Texts) {
        harness.edit_root_widget(|mut root| Surface::set(&mut root, shown, texts));
        let _ = harness.redraw();
    }

    /// a box higher than the free part of the surface leaves out the rows of its list from the
    /// end and says how many; the head, the total and the note stay whole. Values are set in place in
    /// the rows left out too.
    #[test]
    fn the_box_leaves_out_the_rows_that_do_not_fit() {
        use ifpdf_view_commands::{Content, Popup, Registrar, Text, TextKey, ViewExtension};
        use masonry::core::{Widget, WidgetId, WidgetRef, WindowEvent};
        use masonry::dpi::PhysicalSize;
        use masonry::widgets::Label;

        use crate::surface::{BOX_ROOM, CORNER};
        use ifpdf_ui::elided::Elided;
        use ifpdf_ui::popup_box::PopupBox;

        const INKS: usize = 20;
        const NOTE: &str = "The values are read in the file, not on the print, and at the measurement \
                            resolution of the settings, so they are the same at every zoom.";
        let mut registrar = Registrar::new();
        registrar.add(&ViewExtension).expect("View registers");
        let texts = registrar.text_tables();

        // Ink n is "<name> n" at "<n>.<tenth>".
        let popup = |name: &str, tenth: usize| {
            let plain = |text: String| Text::Plain(text);
            let row = |first: Content, value: String| Content::Row {
                items: vec![
                    first,
                    Content::Cells {
                        texts: vec![plain(value)],
                        original: false,
                    },
                ],
                selected: false,
                dimmed: false,
                tooltip: None,
                run: None,
                context: None,
                tree: None,
                hover: None,
                stop: None,
            };
            let label = |text: &str| Content::Label(plain(text.to_string()));
            let ink = |n: usize| {
                let swatch = Content::Swatch {
                    color: None,
                    label: plain(format!("{name} {n}")),
                    run: None,
                };
                row(swatch, format!("{n}.{tenth}"))
            };
            Popup {
                rows: Content::List(vec![
                    row(label(""), "1".to_string()),
                    Content::List((1..=INKS).map(ink).collect()),
                    Content::Rule,
                    row(label("Total"), "210.0".to_string()),
                    Content::Note(plain(NOTE.to_string())),
                ]),
                width: 236.0,
                target: [100.0, 100.0, 112.0, 112.0],
                clear: vec![[100.0, 100.0, 112.0, 112.0]],
            }
        };
        let shown = |name: &str, tenth: usize| Shown {
            popup: Some(popup(name, tenth)),
            ..page()
        };

        fn said(widget: WidgetRef<'_, dyn Widget>, out: &mut Vec<String>) {
            let label = widget.downcast::<Label>();
            out.extend(label.map(|label| label.inner().text().to_string()));
            let elided = widget.downcast::<Elided>();
            out.extend(elided.map(|label| label.inner().text().to_string()));
            for child in widget.children() {
                said(child, out);
            }
        }
        // What each line on the screen says, with its place; none for a stashed one.
        let line = |harness: &TestHarness<Surface>, id: WidgetId| {
            let widget = harness.get_widget_with_id(id);
            (!widget.ctx().is_stashed()).then(|| {
                let mut out = Vec::new();
                said(harness.get_widget_with_id(id), &mut out);
                let ctx = widget.ctx();
                let place = ctx.window_transform().transform_rect_bbox(ctx.border_box());
                (out.join(" "), place)
            })
        };
        // The number of inks left out and the ids of the box's texts, all else checked.
        let check = |harness: &TestHarness<Surface>, name: &str, tenth: usize, free: Rect| {
            let surface = harness.root_widget();
            let frame = surface.inner().popup_rect().expect("a box");
            assert_eq!(free.union(frame), free, "in the free part");
            let ids = surface.inner().popup_parts().1.to_vec();
            let rows = harness.get_widget_with_id(surface.inner().popup_parts().0);
            let rows = rows.downcast::<PopupBox>().expect("the box");
            let (lines, giving, more) = rows.inner().parts();
            assert_eq!(giving.len(), INKS);
            let mut inks = Vec::new();
            let (mut lowest, mut high) = (frame.y0 + BOX_ROOM, 0.0);
            let mut whole = Vec::new();
            for (index, id) in lines.iter().enumerate() {
                let shown = line(harness, *id);
                if giving.contains(&index) {
                    high = shown.as_ref().map_or(high, |(_, place)| place.height());
                    inks.extend(shown.clone().map(|(text, _)| text));
                } else {
                    whole.push(shown.clone().expect("a line that stays").0);
                }
                // Back to back within the box, the line of the inks left out after the last of them.
                let more = (index + 1 == giving.end)
                    .then(|| line(harness, more))
                    .flatten();
                for (text, place) in shown.into_iter().chain(more) {
                    assert!((place.y0 - lowest).abs() < 0.1, "{text}: {place:?}");
                    lowest = place.y1;
                }
            }
            assert!((frame.y1 - BOX_ROOM - lowest).abs() < 0.1, "no empty strip");
            assert_eq!(whole, [" 1", "", "Total 210.0", NOTE]);
            let kept = inks.len();
            let first = (1..=kept).map(|n| format!("{name} {n} {n}.{tenth}"));
            assert_eq!(inks, first.collect::<Vec<_>>(), "the first of the list");
            let out = INKS - kept;
            let words = (out > 0).then(|| {
                let key = TextKey::message("meter-more");
                texts.get(&crate::content::language(), &key, &[("n", out.to_string())])
            });
            let now = line(harness, more).map(|(text, _)| text);
            assert_eq!(now, words.flatten(), "{out} left out");
            if out > 0 {
                let taller = frame.height() + high;
                assert!(taller > free.height() - CORNER, "one more fits: {taller}");
            }
            (out, ids)
        };
        let resize = |harness: &mut TestHarness<Surface>, height: u32| {
            let size = PhysicalSize::new(400, height);
            harness.process_window_event(WindowEvent::Resize(size));
            let _ = harness.redraw();
            Rect::new(0.0, 0.0, 400.0, f64::from(height))
        };

        let mut params = TestHarnessParams::default();
        params.window_size = (400, 800).into();
        let mut harness = TestHarness::create_with(
            default_property_set(),
            NewWidget::new(Surface::new(super::makes())),
            params,
        );
        show_in(&mut harness, &page(), texts);
        show_in(&mut harness, &shown("Spot", 1), texts);
        // 1: all fit.
        let free = Rect::new(0.0, 0.0, 400.0, 800.0);
        assert_eq!(check(&harness, "Spot", 1, free).0, 0);
        let box_height = |harness: &TestHarness<Surface>| {
            let frame = harness.root_widget().inner().popup_rect();
            frame.expect("a box").height()
        };
        let h = box_height(&harness).ceil() as u32;
        // 2: the lines alone would fit, the box with its room does not.
        let free = resize(&mut harness, h - 4);
        let (second, _) = check(&harness, "Spot", 1, free);
        assert!(second > 0);
        // 3: the number changes while its line stands.
        let free = resize(&mut harness, 356);
        let (third, _) = check(&harness, "Spot", 1, free);
        assert!(third > second, "{third} after {second}");
        // 4: a tool's bar and the strip on the file lie over the top of the surface.
        const COVERED: f64 = 40.0;
        harness.edit_root_widget(|mut surface| Surface::set_free_top(&mut surface, COVERED));
        let _ = harness.redraw();
        let below = |free: Rect| Rect::new(free.x0, COVERED, free.x1, free.y1);
        let free = below(free);
        let (fourth, _) = check(&harness, "Spot", 1, free);
        assert!(fourth > third, "{fourth} after {third}");
        // 5: other names, so the box is built again with as many left out.
        show_in(&mut harness, &shown("Metallic", 1), texts);
        let (fifth, ids) = check(&harness, "Metallic", 1, free);
        assert_eq!(fifth, fourth);
        // 6: other values are set in place, those of the rows left out too.
        show_in(&mut harness, &shown("Metallic", 2), texts);
        assert_eq!(check(&harness, "Metallic", 2, free), (fifth, ids.clone()));
        // 7: every ink is back with its new value.
        let free = below(resize(&mut harness, 800));
        assert_eq!(check(&harness, "Metallic", 2, free), (0, ids));
    }

    /// A guest of one tool, which draws one mark.
    struct Drawing(ifpdf_view_extension::Mark);

    impl ifpdf_view_extension::Guest for Drawing {
        fn declare(&self) -> ifpdf_view_extension::Declaration {
            use ifpdf_view_extension::{Declaration, TextTable, ToolDecl};
            let mut declaration = Declaration {
                tools: vec![ToolDecl {
                    id: "drawing.line".to_string(),
                    ..ToolDecl::default()
                }],
                texts: vec![TextTable {
                    language: "en".to_string(),
                    ftl: "drawing-name = Drawing\ntool-drawing-line = Line\n".to_string(),
                }],
                ..Declaration::default()
            };
            declaration.about.id = "drawing".to_string();
            declaration.about.name = "drawing-name".to_string();
            declaration.about.about = "drawing-name".to_string();
            declaration
        }

        fn handle(
            &mut self,
            _: &mut dyn ifpdf_view_extension::Reach,
            _: ifpdf_view_extension::Request,
        ) -> Result<ifpdf_view_extension::Response, ifpdf_view_extension::Failure> {
            Ok(ifpdf_view_extension::Response::Marks(vec![self.0.clone()]))
        }
    }

    /// the dashed style an outside guest writes in its JSON is View's own, color and all.
    #[test]
    fn a_guests_dashed_line_is_views() {
        use ifpdf_view_commands::{Origin, Overlay, Registrar, Session, ToolView};
        let mark = r#"{
            "space": { "page": 1 },
            "shape": { "line": [[1.0, 2.0], [3.0, 4.0]] },
            "style": { "dashed": [204, 0, 10] }
        }"#;
        let mark = serde_json::from_str(mark).expect("a mark of the interface");
        let mut registrar = Registrar::new();
        registrar
            .guest(Origin::Outside, Box::new(Drawing(mark)))
            .expect("the guest registers");
        let mut session = Session::new(Arc::new(crate::view::tests::Stub));
        registrar
            .give_points(&mut session)
            .expect("the points hold");
        let window = session.open_window();
        let tool = registrar.make_tool("drawing.line").expect("the tool");
        let mut overlay = Overlay::default();
        tool.overlay(&ToolView::new(&session, window), &mut overlay);
        let styles: Vec<Style> = overlay.marks.iter().map(|mark| mark.style).collect();
        assert_eq!(styles, [Style::Dashed([204, 0, 10])]);
    }
}
