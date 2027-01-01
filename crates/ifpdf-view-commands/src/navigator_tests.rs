//! What the navigator's acts do to the view: each act's command run as the
//! shell runs it, the view read again.

use super::{Bench, Folder, Stub, pdf};
use crate::{Content, MAX_LEVEL, NAVIGATOR, NavigatorAct, PanelView, ViewKind, Zoom};

/// A bench of 800 × 600 at display scale 1 with one page of `sides` open and drawn.
fn opened(folder: &Folder, sides: [f64; 2]) -> Bench {
    let mut bench = Bench::new(Stub::new(sides, false), 2);
    bench.session.set_area(bench.window, 800.0, 600.0, 1.0);
    bench.open(&folder.file("a.pdf", &pdf(&[[600, 400]])));
    bench.session.settle(&bench.jobs);
    bench
}

/// Runs an act on the view as it is; whether it ran a command.
fn act(bench: &mut Bench, act: NavigatorAct) -> bool {
    let run = act.invocation(bench.view());
    if let Some(run) = &run {
        bench.run(&run.id, run.settings.clone());
    }
    run.is_some()
}

/// The shown point at the middle of the window.
fn middle(bench: &Bench) -> [f64; 2] {
    let (view, [x, y]) = (bench.view(), bench.view().origin());
    [(400.0 - x) / view.scale(), (300.0 - y) / view.scale()]
}

/// The frame and the slider's place, as the section shows them.
fn shown(bench: &Bench) -> ([f64; 4], f64) {
    let mut panels = bench.registrar.panels();
    let panel = panels.find(|(_, panel)| panel.spec().id == NAVIGATOR);
    let cx = PanelView::new(&bench.session, bench.window);
    let content = panel.expect("the navigator").1.content(&cx);
    let Content::List(items) = content else {
        panic!("a list: {content:?}");
    };
    let own = |item: &'_ Content| match item {
        Content::Own(own) => ViewKind::of(own).cloned(),
        _ => None,
    };
    let kinds: Vec<_> = items.iter().map(own).collect();
    match &kinds[..] {
        [
            Some(ViewKind::Navigator(drawn)),
            Some(ViewKind::ZoomRow { at, .. }),
        ] => (drawn.frame.expect("a frame"), *at),
        _ => panic!("the picture and the zoom row: {items:?}"),
    }
}

fn near(a: &[f64], b: &[f64], what: &str) {
    let off = a.iter().zip(b).any(|(a, b)| (a - b).abs() > 1e-6);
    assert!(a.len() == b.len() && !off, "{what}: {a:?}, not {b:?}");
}


#[test]
fn the_acts_move_the_view() {
    use NavigatorAct::{Center, Rect, Slide, Wheel};
    let folder = Folder::new("145-t-n3");
    let mut bench = opened(&folder, [600.0, 400.0]);
    bench.run("view.turn.clockwise", serde_json::json!({}));
    bench.run("view.mirror", serde_json::json!({}));
    let set = serde_json::json!({ "scale": 4.0 });
    bench.run("view.zoom.set", set);

    // The place asked is the window's middle; for a point off the page the nearest one on it.
    assert!(act(&mut bench, Center([150.0, 450.0])));
    near(&middle(&bench), &[150.0, 450.0], "the middle");
    near(
        &shown(&bench).0,
        &[50.0, 375.0, 250.0, 525.0],
        "800 × 600 at 4 about it",
    );
    assert!(
        !act(&mut bench, Center([150.0, 450.0])),
        "nothing to change"
    );
    assert!(act(&mut bench, Center([-50.0, 2.0])));
    near(&middle(&bench), &[0.0, 2.0], "the page's edge");
    near(
        &shown(&bench).0,
        &[-100.0, -73.0, 100.0, 77.0],
        "the window's own extent, past the edge too",
    );

    // A rectangle wholly outside the window, cut to the page: its width is the tighter side.
    assert!(act(&mut bench, Rect([360.0, 500.0, 440.0, 520.0])));
    near(&middle(&bench), &[380.0, 510.0], "its middle");
    let frame = shown(&bench).0;
    near(&[frame[0], frame[2]], &[360.0, 400.0], "its sides");
    assert!(frame[1] < 500.0 && frame[3] > 520.0, "all of it: {frame:?}");
    assert!(
        !act(&mut bench, Rect([500.0, 700.0, 520.0, 710.0])),
        "off the page"
    );

    // The wheel, up is in, about the middle; as far back is the same zoom.
    act(&mut bench, Center([200.0, 300.0]));
    let before = bench.view().scale();
    assert!(act(&mut bench, Wheel(40.0)));
    assert!(bench.view().scale() > before, "up is in");
    let ppi = 72.0 * bench.view().level();
    assert!((ppi - ppi.round()).abs() < 1e-6, "a whole ppi: {ppi}");
    near(&middle(&bench), &[200.0, 300.0], "the middle stays");
    act(&mut bench, Wheel(-40.0));
    near(&[bench.view().scale()], &[before], "back");

    // The slider: equal steps are equal ratios from Fit to the limit.
    let mut scales = Vec::new();
    for at in [1.0, 0.5, 0.0] {
        assert!(act(&mut bench, Slide(at)), "{at}");
        near(&[shown(&bench).1], &[at], "the knob where it was put");
        scales.push(bench.view().scale());
    }
    near(&[scales[0]], &[MAX_LEVEL], "the right end");
    near(&[scales[1] / scales[2]], &[scales[0] / scales[1]], "a half");
    assert_eq!(bench.view().zoom(), Zoom::Fit, "the left end");
    assert!(!act(&mut bench, Slide(0.0)), "at Fit already");

    // A page whose Fit is the limit: the slider has nowhere to go.
    let mut bench = opened(&folder, [5.0, 5.0]);
    assert_eq!(bench.view().level(), MAX_LEVEL);
    assert_eq!(shown(&bench).1, 0.0);
    assert!(!act(&mut bench, Slide(0.5)));
    assert!(!act(&mut bench, Wheel(40.0)), "no further in");
}
