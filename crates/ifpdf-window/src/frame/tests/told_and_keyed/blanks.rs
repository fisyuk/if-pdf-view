//! No large blank stays over what is under the pointer.

use super::*;

/// What the panels show at a step.
type Made = fn(usize) -> [Content; 2];

/// A window of 1200 by 700 points with the drawer of [`Lines`] open, 360 wide.
fn low(name: &str, lines: Made) -> (Bench, File) {
    let file = File::new(name, &three_pages());
    let mut bench = bench_with(Arc::new(Stub), 1200, 700, &[&Lines(Arc::default(), lines)]);
    open(&mut bench, &file);
    let drawer = json!({ "id": Lines::DRAWER, "open": true });
    super::super::run(&mut bench, WINDOW_DRAWER.as_str(), drawer);
    wide(&mut bench, 360);
    (bench, file)
}

fn step(bench: &mut Bench, to: usize) {
    super::super::run(bench, "test.step", Lines::to(to).settings);
}

fn lines(of: &str, count: usize) -> Vec<Content> {
    let line = |line| Content::Label(plain(&format!("{of} {line}")));
    (0..count).map(line).collect()
}


fn go(bench: &Bench, part: Part) -> Rect {
    let go = Lines::to(99);
    let own = match part {
        Part::Drawer => bench.state.drawer.items.iter().flatten().cloned().collect(),
        _ => {
            let own = bench.state.bound.iter().filter(|(of, _, _)| *of == part);
            own.map(|(_, id, bound)| (*id, bound.clone()))
                .collect::<Vec<_>>()
        }
    };
    let own = own
        .iter()
        .find(|(_, bound)| matches!(bound, Bound::Run(run) if *run == go));
    rect(bench, own.expect("the button").0)
}

/// The blanks of a list, in the window.
fn blanks_of(bench: &Bench, list: WidgetId) -> Vec<[f64; 2]> {
    let top = rect(bench, list).y0;
    let list = bench.harness.get_widget_with_id(list);
    let list = list.downcast::<super::super::super::Listing>();
    let blanks = list.expect("a list").inner().blanks();
    let placed = blanks.into_iter().map(|[y, high]| [top + y, high]);
    placed.collect()
}

fn in_drawer(bench: &Bench) -> Vec<[f64; 2]> {
    blanks_of(
        bench,
        bench.state.drawer.listing.expect("the drawer's list"),
    )
}

fn offset(bench: &Bench, tag: WidgetTag<Scroll<Flex>>) -> f64 {
    bench.harness.get_widget(tag).inner().offset()
}

/// Scrolls so that the button stands in the middle of the view, and brings the pointer onto it.
fn at_button(bench: &mut Bench, part: Part, tag: WidgetTag<Scroll<Flex>>) -> Rect {
    let middle = rect(bench, bench.harness.get_widget(tag).id()).center().y;
    let by = middle - go(bench, part).center().y;
    turn(bench, tag, by.round());
    let at = go(bench, part);
    bench.harness.mouse_move(at.center());
    pump(bench);
    at
}

/// A form of a list that empties, one line or more that stay over it, a list of two lines that come at a
/// press and go, the button, gray meanwhile, and lines under it.
fn form(stay: usize, step: usize) -> [Content; 2] {
    let (found, said) = match step {
        0 => (80, 0),
        1 => (80, 2),
        _ => (0, 0),
    };
    let own = vec![
        Content::List(lines("Stays", stay)),
        Content::List(lines("Found", found)),
        Content::List(lines("Said", said)),
        step_button("Go", 99, step != 1),
        Content::List(lines("Under", 40)),
    ];
    [Content::List(own), Content::Label(plain("Nothing"))]
}

/// A group of 80 lines that is folded, its lines items of the panel's own list.
fn group(stay: usize, step: usize) -> [Content; 2] {
    let mut own = lines("Stays", stay);
    own.push(Content::Label(plain("Group")));
    own.extend(lines("Of it", if step < 2 { 80 } else { 0 }));
    own.push(step_button("Go", 99, true));
    own.extend(lines("Under", 40));
    [Content::List(own), Content::Label(plain("Nothing"))]
}

/// A long part over the pressed button goes, the whole of an item or the lines of a folded group: no blank
/// is left. The button stands to the pixel where there is enough over it to scroll by; else the panel is
/// at its top.
#[test]
fn a_long_part_that_goes_leaves_no_blank() {
    let enough: [(&str, Made); 2] = [
        ("long-item", |step| form(120, step)),
        ("long-group", |step| group(120, step)),
    ];
    let less: [(&str, Made); 2] = [
        ("long-item-top", |step| form(1, step)),
        ("long-group-top", |step| group(1, step)),
    ];
    for (name, content) in enough.into_iter().chain(less) {
        let (mut bench, _file) = low(name, content);
        let was = at_button(&mut bench, Part::Drawer, DRAWER_SCROLL);
        step(&mut bench, 1);
        assert_eq!(go(&bench, Part::Drawer), was, "{name}: two lines came");
        let scrolled = offset(&bench, DRAWER_SCROLL);
        step(&mut bench, 2);
        assert_eq!(in_drawer(&bench), [[0.0; 2]; 0], "{name}");
        let now = offset(&bench, DRAWER_SCROLL);
        if name.ends_with("top") {
            assert_eq!(now, 0.0, "{name}: of {scrolled}");
        } else {
            assert!(now > 0.0 && now < scrolled, "{name}: {now} of {scrolled}");
            assert_eq!(go(&bench, Part::Drawer), was, "{name}");
        }

        // And what lies past the end now is no place to scroll to.
        turn(&mut bench, DRAWER_SCROLL, -100_000.0);
        let view = rect(&bench, bench.harness.get_widget(DRAWER_SCROLL).id());
        let last = label_id(&bench, DRAWER, "Under 39");
        let last = rect(&bench, last);
        assert!(
            last.y1 <= view.y1 && last.y1 > view.y1 - 60.0,
            "{name}: {last}"
        );
    }
}

/// Lines over the button go one after another, in a panel at its top: each leaves its blank and the button
/// stays, up to a fourth of the view; the line that passes it closes them all.
#[test]
fn small_blanks_close_together_at_the_bound() {
    fn less(step: usize) -> [Content; 2] {
        // Each second one, so that the blanks lie apart.
        let line = |line: usize| match line.is_multiple_of(2) && line / 2 < step {
            true => Vec::new(),
            false => lines(&format!("Line {line},"), 2),
        };
        let mut own: Vec<Content> = (0..8).map(|at| Content::List(line(at))).collect();
        own.push(step_button("Go", 99, true));
        own.extend(lines("Under", 40));
        [Content::List(own), Content::Label(plain("Nothing"))]
    }
    let (mut bench, _file) = low("small-blanks", less);
    let was = go(&bench, Part::Drawer);
    bench.harness.mouse_move(was.center());
    pump(&mut bench);
    let view = rect(&bench, bench.harness.get_widget(DRAWER_SCROLL).id());
    let sum = |bench: &Bench| -> f64 { in_drawer(bench).iter().map(|[_, high]| high).sum() };
    let (mut most, mut closed) = (0.0, false);
    for to in 1..=4 {
        step(&mut bench, to);
        let (now, blank) = (go(&bench, Part::Drawer), sum(&bench));
        if blank == 0.0 {
            assert!(was.y0 - now.y0 > view.height() / 4.0, "at {to}: {now}");
            assert_eq!(offset(&bench, DRAWER_SCROLL), 0.0);
            closed = true;
            break;
        }
        assert_eq!(now, was, "at {to}");
        assert!(blank > most && blank <= view.height() / 4.0, "{blank}");
        most = blank;
    }
    assert!(closed && most > 0.0, "{most} of {view}");
}

/// Two lines over the button go: their place is blank and the button stays to the pixel.
#[test]
fn two_lines_that_go_leave_their_place() {
    let (mut bench, _file) = low("two-lines-go", |step| form(120, step.min(1)));
    step(&mut bench, 1);
    let was = at_button(&mut bench, Part::Drawer, DRAWER_SCROLL);
    step(&mut bench, 0);
    assert_eq!(go(&bench, Part::Drawer), was);
    assert_eq!(in_drawer(&bench).len(), 1);
}

/// The section over the pointer's gets much shorter: it is not kept high, and the panel scrolls by what it
/// lost.
#[test]
fn a_section_that_gets_much_shorter_leaves_no_blank() {
    fn sections(step: usize) -> [Content; 2] {
        let count = [150, 148, 60][step];
        let mut own = vec![step_button("Go", 99, true)];
        own.extend(lines("Under", 60));
        [Content::List(lines("Over", count)), Content::List(own)]
    }
    let (mut bench, _file) = low("section-blank", sections);
    let was = at_button(&mut bench, Part::Sections, SIDE_SCROLL);
    let high = |bench: &Bench| {
        let shown = bench.state.last.as_ref().expect("a frame").sections.iter();
        let mut own = shown.zip(&bench.state.sections);
        let own = own.find(|(section, _)| section.id == Lines::PANELS[0]);
        let body = own.expect("the section").1.body.expect("its box");
        rect(bench, body).height()
    };
    let tall = high(&bench);
    step(&mut bench, 1);
    assert_eq!((go(&bench, Part::Sections), high(&bench)), (was, tall));
    step(&mut bench, 2);
    assert_eq!(go(&bench, Part::Sections), was);
    assert!(high(&bench) < tall / 2.0, "{} of {tall}", high(&bench));
    assert!(offset(&bench, SIDE_SCROLL) > 0.0);
}

/// Lines that came while the button was held leave nothing once the pointer is off the panel: those that go
/// then leave no blank, which nothing would close.
#[test]
fn nothing_is_held_once_the_pointer_has_left() {
    let said = |step: usize| {
        let mut own = vec![Content::List(lines("Said", [2, 4, 0][step]))];
        own.push(step_button("Go", 99, true));
        own.extend(lines("Under", 60));
        [Content::List(own), Content::Label(plain("Nothing"))]
    };
    let (mut bench, _file) = low("left-and-gone", said);
    let was = go(&bench, Part::Drawer);
    bench.harness.mouse_move(was.center());
    step(&mut bench, 1);
    assert_eq!(go(&bench, Part::Drawer), was);
    bench.harness.mouse_move(Point::new(700.0, 400.0));
    pump(&mut bench);
    step(&mut bench, 2);
    assert_eq!(in_drawer(&bench), [[0.0; 2]; 0]);
}

/// A button that went up from under the still pointer is brought back to its place by the scroll alone, as
/// far as what comes over it again gives room, and only where no other control stands under the pointer now.
#[test]
fn what_went_up_comes_back_by_the_scroll_alone() {
    /// Six lines over the button go, one comes, then all are back. Under it are some lines and `last`, which
    /// comes to stand where the button stood.
    fn said(step: usize, last: Content) -> [Content; 2] {
        let mut own = vec![Content::List(lines("Said", [6, 0, 1, 6][step]))];
        own.push(step_button("Go", 99, true));
        own.push(Content::List(lines("Between", 4)));
        own.push(last);
        own.extend(lines("Under", 60));
        [Content::List(own), Content::Label(plain("Nothing"))]
    }
    let other = |bench: &Bench| {
        let run = Lines::to(98);
        let mut own = bench.state.drawer.items.iter().flatten();
        let own = own.find(|(_, bound)| matches!(bound, Bound::Run(of) if *of == run));
        own.map(|(id, _)| rect(bench, *id))
    };
    let cases: [(&str, Made); 2] = [
        ("went-up-note", |step| {
            said(step, Content::Label(plain("Note")))
        }),
        ("went-up-button", |step| {
            said(step, step_button("Other", 98, true))
        }),
    ];
    for (name, content) in cases {
        let (mut bench, _file) = low(name, content);
        let was = go(&bench, Part::Drawer);
        bench.harness.mouse_move(was.center());
        pump(&mut bench);
        step(&mut bench, 1);
        let up = go(&bench, Part::Drawer);
        assert_eq!((in_drawer(&bench), up.y0 < was.y0), (Vec::new(), true));
        let under = other(&bench);
        if let Some(under) = under {
            assert!(under.contains(was.center()), "{name}: {under} at {was}");
        }
        step(&mut bench, 2);
        let now = go(&bench, Part::Drawer);
        if under.is_some() {
            assert_eq!(other(&bench), under, "{name}");
            assert!((now.y0 - up.y0).abs() < 1.0, "{name}: {now} for {up}");
            continue;
        }
        assert_eq!(in_drawer(&bench), [[0.0; 2]; 0], "{name}");
        assert!(now.y0 > up.y0 && now.y0 < was.y0, "{name}: {now}");
        step(&mut bench, 3);
        assert_eq!(go(&bench, Part::Drawer), was, "{name}");
        assert_eq!(in_drawer(&bench), [[0.0; 2]; 0], "{name}");
    }
}
