

use std::sync::{Arc, Mutex};

use ifpdf_ui::look::size::{BUTTON_PAD, LINE};
use ifpdf_view_commands::HELP_SHOW;
use ifpdf_view_extension::kinds;

use super::super::super::{
    DRAWER_FOOT_SCROLL, DRAWER_HEAD_SCROLL, DRAWER_SCROLL, PANEL_MARGIN, Spot, spot_rect,
};
use super::*;
use crate::widgets::text_edit::TextEdit;

/// What the panel shows.
#[derive(Default)]
struct Pinned {
    head: Vec<wire::Content>,
    keys: Vec<u64>,
    foot: Vec<wire::Content>,
}

/// A module with a drawer of three parts.
struct Pins(Arc<Mutex<Pinned>>);

const PINS: &str = "pins.list";

fn go() -> wire::Invocation {
    wire::Invocation::new("pins.go", json!({}))
}

fn line(text: &str) -> wire::Content {
    wire::Content::Note(words(text))
}

fn lines(of: &str, count: usize) -> Vec<wire::Content> {
    (1..=count).map(|n| line(&format!("{of} {n}"))).collect()
}

fn button(enabled: bool) -> wire::Content {
    wire::Content::Button {
        label: words("Go"),
        run: go(),
        enabled,
        tip: None,
    }
}

fn filter() -> wire::Content {
    let run = wire::Invocation::new("pins.filter", json!({ "text": "" }));
    kinds::Entry::new(words("Filter"), wire::Takes::Words, "text", run).into()
}

impl wire::Guest for Pins {
    fn declare(&self) -> wire::Declaration {
        let command = |id: &str, settings| wire::CommandDecl {
            id: id.to_string(),
            settings: json!({ "type": "object", "properties": settings }),
            output: json!({ "type": "object" }),
            ..Default::default()
        };
        wire::Declaration {
            about: wire::About {
                id: "pins".to_string(),
                version: "1.0".to_string(),
                name: "pins-name".to_string(),
                about: "pins-name".to_string(),
                ..Default::default()
            },
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: "pins-name = Pins\npanel-pins-list = Pins\ncommand-pins-go = Go\n\
                      command-pins-filter = Filter\n"
                    .to_string(),
            }],
            commands: vec![
                command("pins.go", json!({})),
                command("pins.filter", json!({ "text": { "type": "string" } })),
            ],
            panels: vec![wire::PanelDecl::new(
                PINS,
                wire::PanelPlace::Drawer(wire::Icon("M4 4h16v16H4z".to_string())),
            )],
            ..Default::default()
        }
    }

    fn handle(
        &mut self,
        _reach: &mut dyn wire::Reach,
        request: wire::Request,
    ) -> Result<wire::Response, wire::Failure> {
        let shown = self.0.lock().unwrap();
        let row = |key: &u64| wire::KeyedRow {
            key: *key,
            row: Some(
                kinds::Row {
                    items: vec![wire::Content::Label(words(&key.to_string()))],
                    run: Some(go()),
                    tree: Some(wire::TreeItem {
                        level: 1,
                        expanded: None,
                        parent: None,
                    }),
                    ..Default::default()
                }
                .into(),
            ),
        };
        Ok(match request {
            wire::Request::Panel { .. } => {
                let list = kinds::Rows::new("all", shown.keys.len() as u32);
                let pinned = kinds::Pinned {
                    head: shown.head.clone(),
                    body: vec![list.into()],
                    foot: shown.foot.clone(),
                };
                wire::Response::Content(Some(pinned.into()))
            }
            wire::Request::Rows { from, to, .. } => {
                let asked = &shown.keys[from as usize..to as usize];
                wire::Response::KeyedRows(asked.iter().map(row).collect())
            }
            wire::Request::RowsAt { keys, .. } => {
                let at = |key| shown.keys.iter().position(|own| *own == key);
                let at = |key| at(key).map(|at| at as u32);
                wire::Response::RowsAt(keys.into_iter().map(at).collect())
            }
            wire::Request::Run { .. } => wire::Response::Output(json!({})),
            _ => wire::Response::Done,
        })
    }
}

impl Extension for Pins {
    fn name(&self) -> &'static str {
        "pins-host"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        let of = Arc::clone(&self.0);
        r.guest_module(Arc::new(move || Box::new(Pins(Arc::clone(&of)))))
    }
}

/// The least window with the drawer open.
fn pinned(shown: Pinned) -> (Bench, Arc<Mutex<Pinned>>) {
    pinned_in(643, shown)
}

/// A window so wide with the drawer open.
fn pinned_in(width: u32, shown: Pinned) -> (Bench, Arc<Mutex<Pinned>>) {
    let shown = Arc::new(Mutex::new(shown));
    let pins = Pins(Arc::clone(&shown));
    let mut bench = bench_with(Arc::new(Stub), width, 464, &[&pins]);
    let open = json!({ "id": PINS, "open": true });
    super::super::run(&mut bench, WINDOW_DRAWER.as_str(), open);
    pump(&mut bench);
    (bench, shown)
}

fn offset(bench: &Bench, tag: WidgetTag<Scroll<Flex>>) -> f64 {
    bench.harness.get_widget(tag).inner().offset()
}

fn place(bench: &Bench, tag: WidgetTag<Scroll<Flex>>) -> Rect {
    rect(bench, bench.harness.get_widget(tag).id())
}

/// a job's end with a list scrolled to its middle and a foot scrolled too.
#[test]
fn a_new_total_moves_nothing() {
    let foot = |on| [vec![button(on)], lines("Foot", 14)].concat();
    let (mut bench, shown) = pinned(Pinned {
        head: vec![line("5,000 found"), filter()],
        keys: (0..5000).collect(),
        foot: foot(true),
    });
    turn(&mut bench, DRAWER_SCROLL, -60_000.0);
    turn(&mut bench, DRAWER_FOOT_SCROLL, -40.0);
    let foot_at = offset(&bench, DRAWER_FOOT_SCROLL);
    assert!(foot_at > 20.0, "{foot_at}");

    let field = (bench.state.bound.iter())
        .find_map(|(_, id, bound)| matches!(bound, Bound::Entry { .. }).then_some(*id))
        .expect("the filter");
    let field = bench.harness.get_widget_with_id(field);
    let area = field.downcast::<ComboBox>().unwrap().inner().area();
    click(&mut bench, area);
    type_text(&mut bench, "tri");

    let middle = |bench: &Bench| {
        let rows = in_view(bench, Part::Drawer, 24.0);
        let (name, id) = &rows[0];
        (name.clone(), rect(bench, *id).y0)
    };
    let read = middle(&bench);
    assert!(read.0.parse::<u64>().unwrap() > 1000, "{read:?}");
    {
        let mut shown = shown.lock().unwrap();
        shown.head[0] = line("4,300 found");
        shown.keys.drain(100..800);
        shown.foot = foot(false);
    }
    pump(&mut bench);

    assert!(
        labels_under(&bench, bench.harness.get_widget(DRAWER_HEAD_SCROLL).id())
            .contains(&"4,300 found".to_string())
    );
    assert_eq!(bench.harness.focused_widget_id(), Some(area), "the filter");
    let typed = bench.harness.get_widget_with_id(area);
    let typed = typed.downcast::<TextEdit>().unwrap().inner().text();
    assert_eq!(typed, "tri");
    assert_eq!(middle(&bench), read, "the row being read");
    assert_eq!(offset(&bench, DRAWER_FOOT_SCROLL), foot_at, "the foot");
}

/// how high the head and the foot are in the least window, and how the head scrolls.
#[test]
fn the_list_keeps_a_quarter() {
    let keys: Vec<u64> = (0..5000).collect();
    let (mut bench, shown) = pinned(Pinned {
        head: lines("Head", 15),
        keys: keys.clone(),
        foot: lines("Foot", 15),
    });
    let [head, list, foot] =
        [DRAWER_HEAD_SCROLL, DRAWER_SCROLL, DRAWER_FOOT_SCROLL].map(|tag| place(&bench, tag));
    let column = foot.y1 - head.y0;
    let gap = masonry::theme::DEFAULT_GAP.get();
    assert!(list.height() >= column / 4.0 - gap, "{list} of {column}");
    assert!(list.y0 >= head.y1 && list.y1 <= foot.y0);
    assert!(
        head.height() > 100.0 && foot.height() > 60.0,
        "{head} {foot}"
    );

    // By the keys from the title's "?", and the scroll itself is no stop.
    let help = bench.state.drawer.header.iter();
    let mut help =
        help.filter(|(_, bound)| matches!(bound, Bound::Run(run) if run.id == HELP_SHOW.as_str()));
    let title = help.next().expect("the title's \"?\"").0;
    let scroll = bench.harness.get_widget(DRAWER_HEAD_SCROLL).id();
    assert!(
        !bench
            .harness
            .get_widget(DRAWER_HEAD_SCROLL)
            .inner()
            .accepts_focus()
    );
    focus(&mut bench, title);
    named(&mut bench, NamedKey::PageDown);
    assert!(offset(&bench, DRAWER_HEAD_SCROLL) > 20.0, "by the keys");
    turn(&mut bench, DRAWER_HEAD_SCROLL, 1e4);
    turn(&mut bench, DRAWER_HEAD_SCROLL, -1e4);
    assert!(offset(&bench, DRAWER_HEAD_SCROLL) > 20.0);
    let root = bench.harness.render_root();
    let seen = spot_rect(root, &bench.state, Spot::Drawer(PINS)).expect("the drawer");
    assert_eq!(seen, head.union(foot), "what is seen");
    assert_ne!(Some(scroll), bench.harness.focused_widget_id());

    *shown.lock().unwrap() = Pinned {
        head: lines("Head", 1),
        keys: keys.clone(),
        foot: vec![button(true)],
    };
    pump(&mut bench);
    let foot = place(&bench, DRAWER_FOOT_SCROLL);
    let push = (bench.state.drawer.foot.iter().flatten())
        .next()
        .expect("the button");
    let push = rect(&bench, push.0);
    assert_eq!(foot.height(), push.height() + 2.0 * PANEL_MARGIN);
    assert_eq!(offset(&bench, DRAWER_HEAD_SCROLL), 0.0, "another count");

    *shown.lock().unwrap() = Pinned {
        head: lines("Head", 1),
        keys,
        foot: vec![],
    };
    pump(&mut bench);
    let list = place(&bench, DRAWER_SCROLL);
    assert_eq!(list.y1, foot.y1, "no foot, no place for one");
    let root = bench.harness.render_root();
    let seen = spot_rect(root, &bench.state, Spot::Drawer(PINS)).expect("the drawer");
    assert_eq!(seen.y1, list.y1, "what is seen ends with the list");
}

/// A field of several lines called up in a head has the focus it asks for, and a text half typed in it
/// stays over an answer that would build the head anew.
#[test]
fn a_remark_in_a_head_is_kept() {
    let (mut bench, shown) = pinned(Pinned {
        head: lines("Head", 1),
        keys: (0..9).collect(),
        foot: vec![button(true)],
    });
    let remark = || wire::Content::Lines {
        label: words("Remark"),
        value: String::new(),
        run: wire::Invocation::new("pins.filter", json!({ "text": "" })),
        key: "text".to_string(),
        focus: true,
    };
    shown.lock().unwrap().head.push(remark());
    pump(&mut bench);
    let area = bench.harness.focused_widget_id().expect("the field");
    let text = |bench: &Bench| {
        let area = bench.harness.get_widget_with_id(area);
        area.downcast::<TextEdit>().map(|area| area.inner().text())
    };
    assert_eq!(text(&bench).as_deref(), Some(""), "the focus it asks for");

    type_text(&mut bench, "abc");
    shown.lock().unwrap().head = [lines("Head", 2), vec![remark()]].concat();
    pump(&mut bench);
    assert_eq!(bench.harness.focused_widget_id(), Some(area));
    assert_eq!(text(&bench).as_deref(), Some("abc"));
}

/// the main button in a foot runs its command once and keeps the focus while it is off; Enter in a
/// field beside it is not its press.
#[test]
fn the_main_button_keeps_the_focus() {
    let main = |label: &str, enabled| -> wire::Content {
        kinds::MainButton {
            enabled,
            ..kinds::MainButton::new(words(label), go())
        }
        .into()
    };
    let (mut bench, shown) = pinned(Pinned {
        head: vec![filter()],
        keys: (0..9).collect(),
        foot: vec![main("Check", true)],
    });
    let bound = |bench: &Bench, is: fn(&Bound) -> bool| {
        let mut all = bench.state.bound.iter();
        all.find_map(|(_, id, bound)| is(bound).then_some(*id))
    };
    let button = bound(&bench, |bound| matches!(bound, Bound::Main(_))).expect("the button");
    let went = |bench: &mut Bench| {
        let ran = ran(bench).into_iter();
        ran.filter(|run| run.id == "pins.go").count()
    };
    let foot = place(&bench, DRAWER_FOOT_SCROLL);
    let wide = rect(&bench, button);
    assert_eq!(
        (wide.x0, wide.x1),
        (foot.x0 + PANEL_MARGIN, foot.x1 - PANEL_MARGIN)
    );
    went(&mut bench);

    click(&mut bench, button);
    assert_eq!(went(&mut bench), 1);
    for (label, enabled) in [("Checking…", false), ("Check", true)] {
        shown.lock().unwrap().foot = vec![main(label, enabled)];
        pump(&mut bench);
        assert_eq!(bench.harness.focused_widget_id(), Some(button), "{label}");
        testing::key(&mut bench, Code::Enter, &Logical::Named(NamedKey::Enter));
        pump(&mut bench);
        assert_eq!(went(&mut bench), usize::from(enabled), "{label}");
    }

    let field = bound(&bench, |bound| matches!(bound, Bound::Entry { .. })).expect("the filter");
    let field = bench.harness.get_widget_with_id(field);
    let area = field.downcast::<ComboBox>().unwrap().inner().area();
    click(&mut bench, area);
    type_text(&mut bench, "tri");
    testing::key(&mut bench, Code::Enter, &Logical::Named(NamedKey::Enter));
    pump(&mut bench);
    assert_eq!(went(&mut bench), 0, "Enter in the filter");
}

/// the main button beside a gray one, before it or after it: each as wide as its words and as
/// far apart as two gray ones; where they do not fit, one under the other and as wide as the column; and
/// a press on it is not lost as the gray one goes off under it.
#[test]
fn the_main_button_stands_beside_a_gray_one() {
    let gray = |enabled| wire::Content::Button {
        label: words("Ignore them"),
        run: wire::Invocation::new("pins.filter", json!({ "text": "" })),
        enabled,
        tip: None,
    };
    let main = || wire::Content::from(kinds::MainButton::new(words("Check the file"), go()));
    let line = |one, other| vec![wire::Content::Line(Box::new(one), Box::new(other))];
    let foot = line(gray(true), gray(true));
    let (mut bench, shown) = pinned_in(
        1000,
        Pinned {
            foot,
            ..Pinned::default()
        },
    );
    let wide = |bench: &mut Bench, width: f64| {
        let settings = json!({ "place": "drawer", "width": width });
        super::super::run(bench, WINDOW_WIDTH.as_str(), settings);
        pump(bench);
        let foot = place(bench, DRAWER_FOOT_SCROLL);
        (foot.x0 + PANEL_MARGIN, foot.x1 - PANEL_MARGIN)
    };
    // The two in their order, the main one in front or behind.
    let two = |bench: &Bench| -> Vec<(WidgetId, bool)> {
        let all = bench.state.bound.iter();
        let foot = all.filter(|(_, _, bound)| match bound {
            Bound::Main(_) => true,
            Bound::Run(run) => run.id == "pins.filter",
            _ => false,
        });
        foot.map(|(_, id, bound)| (*id, matches!(bound, Bound::Main(_))))
            .collect()
    };
    let places = |bench: &Bench| -> Vec<Rect> {
        let ids = two(bench).into_iter();
        ids.map(|(id, _)| rect(bench, id)).collect()
    };
    wide(&mut bench, 320.0);
    let grays = places(&bench);
    let apart = grays[1].x0 - grays[0].x1;
    assert_eq!(grays[0].y0, grays[1].y0, "two gray ones on one line");

    for (first, foot) in [
        (true, line(main(), gray(true))),
        (false, line(gray(true), main())),
    ] {
        shown.lock().unwrap().foot = foot;
        let (left, _) = wide(&mut bench, 320.0);
        let [one, other] = two(&bench)[..] else {
            panic!("two buttons");
        };
        assert_eq!((one.1, other.1), (first, !first));
        let own = if first { one.0 } else { other.0 };
        let stand = places(&bench);
        assert_eq!(stand[0].x0, left, "main first: {first}");
        assert_eq!(stand[1].x0 - stand[0].x1, apart, "main first: {first}");
        let words = bench.harness.get_widget_with_id(own).children()[0].id();
        let around = 2.0 * (BUTTON_PAD.1 + LINE.get());
        let room = rect(&bench, own).width() - rect(&bench, words).width();
        assert_eq!(room, around, "main first: {first}: as wide as its words");

        let column = wide(&mut bench, 160.0);
        let stand = places(&bench);
        for own in &stand {
            assert_eq!((own.x0, own.x1), column, "main first: {first}");
        }
        assert!(stand[0].y1 < stand[1].y0, "main first: {first}");
    }

    wide(&mut bench, 320.0);
    let of = |bench: &Bench| two(bench).into_iter().find(|(_, main)| *main);
    let (own, _) = of(&bench).expect("the main button");
    bench.harness.mouse_move(rect(&bench, own).center());
    pump(&mut bench);
    ran(&mut bench);
    let primary = Some(PointerButton::Primary);
    bench.harness.mouse_button_press(primary);
    shown.lock().unwrap().foot = line(gray(false), main());
    pump(&mut bench);
    bench.harness.mouse_button_release(primary);
    // As the application: the press is the shell's before the next refresh.
    let press = bench.harness.pop_action_erased().expect("the press");
    testing::act_on(&mut bench, press);
    pump(&mut bench);
    let went = ran(&mut bench).into_iter();
    assert_eq!(went.filter(|run| run.id == "pins.go").count(), 1);
    let (now, _) = of(&bench).expect("the main button");
    assert_ne!(now, own, "the line is made anew");
}

/// The line over a foot goes from the panel's side to the line of its boundary, on either side of it.
#[test]
fn the_line_over_the_foot_meets_the_boundary() {
    let (strip, _shown) = pinned(Pinned {
        foot: vec![button(true)],
        ..Pinned::default()
    });
    let (mut column, _file) = super::super::arranged::with_a_column("foot-line");
    let objects = json!({ "id": ifpdf_view_commands::OBJECTS, "open": true });
    super::super::run(&mut column, WINDOW_DRAWER.as_str(), objects);
    pump(&mut column);
    for (mut bench, name) in [(strip, "a drawer"), (column, "a column")] {
        let foot = place(&bench, DRAWER_FOOT_SCROLL);
        let edge = rect(&bench, super::super::boundary(&bench, "drawer"));
        let shown = bench.harness.render();
        let line = super::super::super::HAIRLINE.to_rgba8();
        let lined =
            |x: u32, y: f64| shown.get_pixel(x, y as u32).0[..3] == [line.r, line.g, line.b];
        let (left, right) = (edge.x0 as u32, edge.x1 as u32);
        let border = (left..right).find(|x| lined(*x, foot.y0 + 5.0));
        let border = border.expect("the line of the boundary");
        let over = (foot.x0 as u32).min(border)..=(foot.x1 as u32 - 1).max(border);
        let gaps: Vec<u32> = over.clone().filter(|x| !lined(*x, foot.y0)).collect();
        assert_eq!(gaps, [0_u32; 0], "{name}: {over:?}");
        let past = if border < foot.x0 as u32 {
            border - 1
        } else {
            border + 1
        };
        assert!(!lined(past, foot.y0), "{name}: not past it");
    }
}
