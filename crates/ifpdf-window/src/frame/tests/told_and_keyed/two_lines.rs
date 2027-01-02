

use ifpdf_view_commands::{PanelPicture, PanelRows};
use ifpdf_view_extension::kinds::{RowLines, Rows};

use super::*;

const NAME: &str = "Herbal tea, 50 g, English and French";
const MORE: &str = "210 × 297 mm, 4 inks, checked an hour ago";

fn two(more: Option<&str>) -> Content {
    Content::TwoLines {
        name: Text::Plain(NAME.to_string()),
        more: more.map(|more| Text::Plain(more.to_string())),
    }
}

fn run_of(id: &str) -> Invocation {
    super::super::invocation(id, json!({}))
}

fn box_of(label: &str) -> Content {
    Content::Toggle {
        label: Text::Plain(label.to_string()),
        on: true,
        run: run_of("test.box"),
        enabled: true,
        hint: None,
    }
}

fn rows_in(bench: &Bench) -> Vec<WidgetId> {
    let row = |(_, id, bound): &(Part, WidgetId, Bound)| {
        matches!(bound, Bound::Row { .. }).then_some(*id)
    };
    bench.state.bound.iter().filter_map(row).collect()
}

/// the heights the interface writes are those of the widget; both lines are cut in a narrow panel,
/// and a reader hears both.
#[test]
fn a_row_is_as_high_as_its_lines() {
    let content = || {
        Content::List(vec![
            row(vec![two(Some(MORE))]),
            row(vec![two(None)]),
            row(vec![Content::Label(Text::Plain("One".to_string()))]),
        ])
    };
    let mut bench = drawn(content, 160);
    let rows = rows_in(&bench);
    let high: Vec<f64> = (rows.iter())
        .map(|row| rect(&bench, *row).height())
        .collect();
    let [one, two] = [RowLines::One, RowLines::Two].map(|lines| {
        let rows = Rows {
            lines,
            ..Rows::new("l", 1)
        };
        match wire::Content::from(rows) {
            wire::Content::Rows { height, .. } => height,
            other => panic!("{other:?}"),
        }
    });
    assert_eq!(high, [two, two, one]);

    let words = under::<Elided>(&bench, rows[0]);
    for (id, whole) in words.iter().zip([NAME, MORE]) {
        assert_eq!(told(&mut bench, *id).as_deref(), Some(whole), "cut");
    }
    let said = super::super::name_of(&mut bench, rows[0]);
    assert_eq!(said.unwrap_or_default(), format!("{NAME} {MORE}"));
}



fn long() -> Content {
    let of = |at: u32| {
        let picture = Content::Picture(PanelPicture {
            panel: "test.drawn".to_string(),
            id: "one for all".to_string(),
            image: None,
            ratio: 0.5,
            name: Text::Plain("Sheet".to_string()),
        });
        let count = Content::Count {
            label: Text::Plain("Copies".to_string()),
            value: "12".to_string(),
            unit: Text::Plain(String::new()),
            run: run_of("test.count"),
            key: "n".to_string(),
        };
        let mark = Content::Mark {
            icon: Icon("M4 4H20V20H4Z"),
            label: Text::Plain("Late".to_string()),
            level: wire::Level::Note,
        };
        let label = if at == 0 { NAME } else { "Print" };
        let items = vec![picture, box_of(label), two(Some(MORE)), count, mark];
        let Content::Row {
            items, selected, ..
        } = row(items)
        else {
            unreachable!()
        };
        Content::Row {
            items,
            selected,
            dimmed: false,
            tooltip: None,
            run: Some(run_of("test.row")),
            context: None,
            tree: None,
            hover: None,
            stop: None,
        }
    };
    Content::Rows(PanelRows {
        panel: "test.drawn".to_string(),
        id: "l".to_string(),
        count: 2,
        height: 42.0,
        apart: false,
        show: None,
        rows: (0..2).map(|at| (at, Some(of(at)))).collect(),
        keys: Vec::new(),
        moved: None,
    })
}

/// what stands beside two lines in a row of a long list, and whose a press is.
#[test]
fn the_name_is_said_once_and_the_row_keeps_its_press() {
    let mut bench = drawn(long, 400);
    let rows = rows_in(&bench);
    let went = |bench: &mut Bench, at: Point| {
        bench.harness.mouse_move(at);
        bench
            .harness
            .mouse_button_press(Some(PointerButton::Primary));
        bench
            .harness
            .mouse_button_release(Some(PointerButton::Primary));
        pump(bench);
        let ran = super::super::ran(bench).into_iter();
        ran.map(|run| run.id).collect::<Vec<_>>()
    };
    for (row, whole) in [(rows[0], false), (rows[1], true)] {
        let area = rect(&bench, row);
        assert_eq!(area.height(), 42.0);
        let check = under::<masonry::widgets::Checkbox>(&bench, row)[0];
        let wide = rect(&bench, check).width();
        assert_eq!(wide > 30.0, whole, "the words of the box: {wide}");
        let label = if whole { "Print" } else { NAME };
        assert_eq!(
            super::super::name_of(&mut bench, check).as_deref(),
            Some(label)
        );
        let number = under::<crate::widgets::amount::Amount>(&bench, row)[0];
        // By half of the row the two would be as wide as each other.
        let number = rect(&bench, number).width();
        let lines = under::<ifpdf_ui::two_lines::TwoLines>(&bench, row)[0];
        let words = rect(&bench, lines).width();
        assert!(
            words > 2.0 * number,
            "the number has its own width: {words}, {number}"
        );

        let picture = rect(
            &bench,
            under::<crate::inner::picture::PictureView>(&bench, row)[0],
        );
        assert_eq!((picture.width(), picture.height()), (72.0, 36.0));
        let more = rect(&bench, under::<Elided>(&bench, lines)[1]);
        assert_eq!(went(&mut bench, picture.center()), ["test.row"]);
        assert_eq!(went(&mut bench, more.center()), ["test.row"]);
        let at = rect(&bench, check);
        let at = Point::new(at.x0 + 8.0, at.center().y);
        assert_eq!(went(&mut bench, at), ["test.box"], "the box alone");
        if whole {
            let words = Point::new(rect(&bench, check).x1 - 4.0, at.y);
            assert_eq!(went(&mut bench, words), ["test.box"], "by its words too");
        }
    }
}

/// Two rows of two lines that can be chosen, the first of them chosen.
fn chosen_of_two() -> Content {
    let of = |first: bool| {
        let mut row = row(vec![two(Some(MORE))]);
        if let Content::Row { selected, run, .. } = &mut row {
            (*selected, *run) = (first, Some(run_of("test.row")));
        }
        row
    };
    Content::List(vec![of(true), of(false)])
}

/// A row that can be chosen says whether it is. On macOS the chosen one alone says so, by its role's
/// words too: the others would be pressed as the reader comes to them, and it says no "selected" of a
/// row.
#[test]
fn a_row_says_whether_it_is_chosen() {
    let mut bench = drawn(chosen_of_two, 300);
    let rows = rows_in(&bench);
    bench.harness.redraw();
    let state = bench.harness.access_tree().state();
    let told = rows.iter().map(|row| {
        let node = state.node_by_tree_local_id((*row).into(), masonry::accesskit::TreeId::ROOT);
        let data = node.expect("a node").data();
        (data.is_selected(), data.role_description().is_some())
    });
    let mac = cfg!(target_os = "macos");
    let other = (!mac).then_some(false);
    assert_eq!(Vec::from_iter(told), [(Some(true), mac), (other, false)]);
}

/// The second line can be read on the ground of the chosen row, 4.5 to 1 at least
/// (https://www.w3.org/TR/WCAG22/#contrast-minimum), and stays the quieter of the two.
#[test]
fn the_second_line_of_the_chosen_row_can_be_read() {
    let mut bench = drawn(chosen_of_two, 400);
    let row = rows_in(&bench)[0];
    let lines = under::<Elided>(&bench, row);
    let shown = bench.harness.render();
    let light = |x: u32, y: u32| {
        let [r, g, b, _] = shown.get_pixel(x, y).0.map(|one| {
            let one = f64::from(one) / 255.0;
            match one {
                ..=0.04045 => one / 12.92,
                _ => ((one + 0.055) / 1.055).powf(2.4),
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let brightest = |line: WidgetId| {
        let at = rect(&bench, line);
        let across = at.x0.ceil() as u32..at.x1 as u32;
        let down = at.y0.ceil() as u32..at.y1 as u32;
        let all = down.flat_map(|y| across.clone().map(move |x| (x, y)));
        all.map(|(x, y)| light(x, y)).fold(0.0, f64::max)
    };
    let [name, more] = [lines[0], lines[1]].map(brightest);
    let at = rect(&bench, row);
    let ground = light(at.x1 as u32 - 2, at.y0 as u32 + 2);
    let contrast = |text: f64| (text + 0.05) / (ground + 0.05);
    assert!(contrast(more) >= 4.5, "{}", contrast(more));
    assert!(name > more, "{name} {more}");
}
