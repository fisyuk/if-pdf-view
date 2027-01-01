//! The long list of a panel ([`crate::widgets::rows`]), its rows made as View makes them.

use ifpdf_view_commands::{Content, Invocation, Text, Texts, TreeItem};
use masonry::accesskit::{Action, ActionRequest, Role, TreeId};
use masonry::core::keyboard::{Key, NamedKey};
use masonry::core::{NewWidget, PointerButton, TextEvent, WidgetId, WidgetTag};
use masonry::kurbo::Vec2;
use masonry_testing::{TestHarness, assert_render_snapshot};

use crate::content::{Bound, long_row, made};
use crate::testing::{default_property_set, on_ground};
use crate::widgets::icon::Pressed;
use crate::widgets::rows::{Long, Made, Rows};
use crate::widgets::scroll::{Scroll, Told};

const BOX: WidgetTag<Scroll<Rows>> = WidgetTag::named("scroll");
const ROWS: WidgetTag<Rows> = WidgetTag::named("rows");
/// The view, logical pixels.
const VIEW: (u32, u32) = (240, 400);
const COUNT: u32 = 500_000;
const HIGH: f64 = 24.0;

type List = TestHarness<Scroll<Rows>>;

/// The rows of a tree, three levels in turn, or of a plain list; one selected, one late.
struct Shown {
    tree: bool,
    selected: Option<u32>,
    late: Option<u32>,
}

impl Shown {
    fn row(&self, index: u32) -> Made {
        let run = || Invocation::bare("list.act");
        let depth = index % 3;
        let fold = Content::Fold {
            depth,
            folded: (depth < 2).then_some(false),
            run: (depth < 2).then(run),
            label: Text::Plain("Parts".to_string()),
        };
        let label = Content::Label(Text::Plain(format!("Row {}", index + 1)));
        let row = Content::Row {
            items: if self.tree {
                vec![fold, label]
            } else {
                vec![label]
            },
            selected: self.selected == Some(index),
            dimmed: false,
            tooltip: None,
            run: Some(run()),
            context: None,
            tree: self.tree.then_some(TreeItem {
                level: depth + 1,
                expanded: (depth < 2).then_some(true),
                parent: None,
            }),
            hover: None,
            stop: None,
        };
        let row = (self.late != Some(index)).then_some(row);
        let steps = row.is_none();
        // Each of a plain list's is a stop, for the walk by Tab to go on from any.
        made(row, !self.tree, steps)
    }

    /// Brings the rows into the empty places, as the frame does.
    fn fill(&self, harness: &mut List) {
        let texts = Texts::new();
        for index in places(harness) {
            let made = self.row(index);
            if harness.get_widget(ROWS).inner().made(index) != Some(&made) {
                let row = long_row(&texts, index, &made, &mut Vec::<(WidgetId, Bound)>::new());
                harness.edit_widget(ROWS, |mut rows| Rows::fill(&mut rows, index, row, made));
            }
        }
    }
}

fn long(count: u32, height: f64) -> Long {
    Long {
        of: ("a.list".to_string(), "all".to_string()),
        count,
        height,
        apart: false,
    }
}

/// The list in a scroll that tells it, as the drawer's does, its rows in their places.
fn scrolled(shown: &Shown, count: u32, height: f64) -> List {
    let list = long(count, height);
    let rows = NewWidget::new(Rows::new(&list, String::new())).with_tag(ROWS);
    let id = rows.id();
    let mut params = on_ground();
    params.window_size = VIEW.into();
    let root = NewWidget::new(Scroll::new(rows)).with_tag(BOX);
    let mut harness = TestHarness::create_with(default_property_set(), root, params);
    let told: Told =
        |mut rows, view, offset| Rows::told(&mut rows.downcast::<Rows>(), view, offset);
    harness.edit_widget(BOX, |mut scroll| {
        Scroll::tell(&mut scroll, Some((id, told)));
    });
    shown.fill(&mut harness);
    harness
}

fn places(harness: &List) -> Vec<u32> {
    let places = harness.get_widget(ROWS).inner().places();
    places.into_iter().map(|(index, _)| index).collect()
}

/// The row in the place `index`.
fn row(harness: &List, index: u32) -> WidgetId {
    let mut places = harness.get_widget(ROWS).inner().places().into_iter();
    let (_, place) = places.find(|(at, _)| *at == index).expect("a place");
    harness.get_widget_with_id(place).children()[0].id()
}

/// The upper and the lower edge of a widget in the view.
fn edges(harness: &List, widget: WidgetId) -> (f64, f64) {
    let widget = harness.get_widget_with_id(widget);
    let box_ = widget.ctx().border_box();
    let rect = widget.ctx().window_transform().transform_rect_bbox(box_);
    (rect.y0, rect.y1)
}

fn to(harness: &mut List, y: f64) {
    harness.edit_widget(BOX, |mut scroll| Scroll::to(&mut scroll, y));
}

fn wheel(harness: &mut List, y: f64) {
    harness.mouse_wheel(Vec2::new(0.0, y));
}

/// of 500,000 rows those in view have places, and one on each side; the last one
/// ends where the list does.
#[test]
fn places_for_the_rows_in_view() {
    let shown = Shown {
        tree: false,
        selected: None,
        late: None,
    };
    let mut harness = scrolled(&shown, COUNT, HIGH);
    let list = f64::from(COUNT) * HIGH;
    let view = f64::from(VIEW.1);
    for y in [0.0, list / 2.0 + 7.0, list] {
        to(&mut harness, y);
        shown.fill(&mut harness);
        let made = places(&harness);
        let (first, last) = (made[0], made[made.len() - 1]);
        assert_eq!(made, (first..=last).collect::<Vec<_>>(), "at {y}");
        let sees = |index: &u32| {
            let (top, bottom) = edges(&harness, row(&harness, *index));
            bottom > 0.0 && top < view
        };
        let seen: Vec<u32> = made.iter().copied().filter(sees).collect();
        let (from, to) = (seen[0], seen[seen.len() - 1]);
        let beside = from.saturating_sub(1)..=(to + 1).min(COUNT - 1);
        assert_eq!(first..=last, beside, "at {y}");
        assert!(edges(&harness, row(&harness, from)).0 <= 0.0, "at {y}");
        assert!(edges(&harness, row(&harness, to)).1 >= view, "at {y}");
    }
    let end = edges(&harness, row(&harness, COUNT - 1)).1;
    assert_eq!(end, view, "the last row ends with the list");
}

/// 2: the focused row and its neighbors stay in a list scrolled to its end, and Tab goes on.
#[test]
fn the_focus_outlives_a_scroll() {
    let shown = Shown {
        tree: false,
        selected: None,
        late: None,
    };
    let mut harness = scrolled(&shown, COUNT, HIGH);
    let focused = row(&harness, 3);
    // The scroll itself, then the rows from the first.
    while harness.focused_widget_id() != Some(focused) {
        harness.press_tab_key(false);
    }
    let end = Key::Named(NamedKey::End);
    harness.process_text_event(TextEvent::key_down(end));
    shown.fill(&mut harness);
    let made = places(&harness);
    assert_eq!(made[..3], [2, 3, 4]);
    assert!(made[3] > COUNT - 30 && made.contains(&(COUNT - 1)));
    assert_eq!(harness.focused_widget_id(), Some(focused));
    harness.press_tab_key(false);
    assert_eq!(harness.focused_widget_id(), Some(row(&harness, 4)));
}

/// 3: a screen reader brings the row under the view into it, and the next places are made; the
/// nodes tell the size of the set and the place in it, and a late one that it is busy.
#[test]
fn a_screen_reader_goes_on_down_the_list() {
    let shown = Shown {
        tree: true,
        selected: None,
        late: Some(5),
    };
    let mut harness = scrolled(&shown, COUNT, HIGH);
    let made = places(&harness);
    let last = made[made.len() - 1];
    let under = row(&harness, last);
    assert!(edges(&harness, under).0 >= f64::from(VIEW.1), "under it");
    harness.process_access_event(ActionRequest {
        action: Action::ScrollIntoView,
        target_tree: TreeId::ROOT,
        target_node: under.into(),
        data: None,
    });
    shown.fill(&mut harness);
    assert!(places(&harness).contains(&(last + 1)));

    harness.redraw();
    let ids = [5, 6].map(|index| row(&harness, index));
    let list = harness.get_widget(ROWS).id();
    let tree = harness.access_tree().state();
    let node = |id: WidgetId| {
        let node = tree.node_by_tree_local_id(id.into(), TreeId::ROOT);
        node.expect("its node")
    };
    assert_eq!(node(list).role(), Role::Tree);
    assert_eq!(node(list).size_of_set(), Some(COUNT as usize));
    let told = ids.map(|id| (node(id).position_in_set(), node(id).is_busy()));
    assert_eq!(told, [(Some(5), true), (Some(6), false)]);
}

/// 4: a button pressed in a row acts at its release, though the row was far out of view meanwhile.
#[test]
fn a_press_outlives_a_scroll() {
    let shown = Shown {
        tree: true,
        selected: None,
        late: None,
    };
    let mut harness = scrolled(&shown, COUNT, HIGH);
    let (top, bottom) = edges(&harness, row(&harness, 3));
    // The triangle of a row at the first level.
    harness.mouse_move((8.0, (top + bottom) / 2.0));
    harness.mouse_button_press(Some(PointerButton::Primary));
    for by in [-100.0 * HIGH, 100.0 * HIGH] {
        wheel(&mut harness, by);
        shown.fill(&mut harness);
    }
    harness.mouse_button_release(Some(PointerButton::Primary));
    let mut acts = std::iter::from_fn(|| harness.pop_action_erased());
    assert!(acts.any(|(act, _)| act.downcast::<Pressed>().is_ok()));
}

/// rows 32 high at three levels, one selected, one late, the bar in the middle.
#[test]
fn rows_late_and_tall() {
    let (count, height) = (101, 32.0);
    let shown = Shown {
        tree: true,
        selected: Some(48),
        late: Some(50),
    };
    let mut harness = scrolled(&shown, count, height);
    to(
        &mut harness,
        (f64::from(count) * height - f64::from(VIEW.1)) / 2.0,
    );
    shown.fill(&mut harness);
    assert_render_snapshot!(harness, "rows_late_and_tall");
}

/// scrolled up, its new places blank yet, the row being read is the first whole
/// in view whose key is known, else the first in view with one. the rows held keep their
/// widgets at their new indexes, and the scroll goes with them.
#[test]
fn the_row_being_read_has_a_key() {
    let shown = Shown {
        tree: false,
        selected: None,
        late: None,
    };
    let learned = |scrolled_to: f64| {
        let mut harness = scrolled(&shown, COUNT, HIGH);
        to(&mut harness, scrolled_to);
        shown.fill(&mut harness);
        let made = places(&harness);
        let keys = made.iter().map(|at| (*at, Some(u64::from(*at) + 7)));
        let keys = keys.collect();
        harness.edit_widget(ROWS, |mut rows| Rows::learn(&mut rows, keys));
        (harness, made[0])
    };
    let read = |harness: &List| {
        let held = harness.get_widget(ROWS).inner().held(None, None, true);
        held.expect("a list with keys").read
    };
    let middle = 1_000.0 * HIGH;
    let (mut harness, first) = learned(middle);
    for (above, what) in [(5.0 * HIGH, "whole"), (f64::from(VIEW.1) - 10.0, "cut")] {
        to(&mut harness, f64::from(first) * HIGH - above);
        assert!(places(&harness)[0] < first, "{what}: blank ones above it");
        assert_eq!(read(&harness), Some(first), "{what}");
    }

    let (mut harness, first) = learned(middle + 7.0);
    let stood = |harness: &List, index| {
        let row = row(harness, index);
        (row, edges(harness, row))
    };
    let before = stood(&harness, first + 3);
    let list = long(COUNT + 40, HIGH);
    harness.edit_widget(BOX, |mut scroll| Scroll::moves(&mut scroll, 40.0 * HIGH));
    harness.edit_widget(ROWS, |mut rows| {
        Rows::follow(&mut rows, &list, |was| Some(was + 40));
    });
    assert_eq!(stood(&harness, first + 43), before);
    harness.redraw();
    let tree = harness.access_tree().state();
    let node = tree.node_by_tree_local_id(before.0.into(), TreeId::ROOT);
    let node = node.expect("its node");
    assert_eq!(node.position_in_set(), Some(first as usize + 43));
}
