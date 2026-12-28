//! The way Curve of Simulate Flexo: real curve files in the test's folder,
//! the stub of `session_tests.rs`.

use ifpdf_view_document::testing::{
    ACV_UNTOUCHED, MADE_ACV, MADE_POINTS, acv_file, amp_file, curve_file, inks_pdf, made_acv,
    made_amp, made_amp_tables, made_csv, made_curve,
};
use serde_json::json;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use ifpdf_view_extension as wire;
use ifpdf_view_qc::{Marks, Of};

use super::RunContext;
use super::breaks::{gated, settle};
use super::flexo::at_a_wake;
use super::inks::{PANTONE, opened, points};
use super::over::{pick, section, shown, state};
use super::{Bench, Folder};
use crate::arrangement::Arrangement;
use crate::{
    BREAK, CURVE_EXTENSIONS, Content, CurveNote, FLEXO, Graph, PanelView, QUALITY, WindowId,
    WindowRequest,
};

/// The tool's note, the (i) of its first number.
const NOTE: &str = "Roughly how the highlights will print; not a proof. An ink printed by offset \
                    loses its highlights here too. Shown without edge smoothing. Not for files \
                    already screened (halftoned).";

/// The lines of the tool's settings in `window`, after its name.
fn tool_lines(bench: &Bench, window: WindowId) -> Vec<String> {
    let lines = section(bench, window);
    let name = lines.iter().position(|line| line == "Simulate Flexo");
    lines[name.expect("the tool's name") + 1..].to_vec()
}

/// The graph of the tool's settings in the window.
fn graph(bench: &Bench) -> Option<Graph> {
    fn find(content: &Content) -> Option<Graph> {
        match content {
            Content::Graph(graph) => Some(graph.clone()),
            Content::List(items) => items.iter().find_map(find),
            Content::Group { content, .. } => find(content),
            _ => None,
        }
    }
    let panel = bench.registrar.find_panel(QUALITY).expect("registered");
    let of = PanelView::new(&bench.session, bench.window).of(QUALITY);
    find(&panel.content(&of))
}

/// The marks of the graph shown, each with its limits.
fn marks(bench: &Bench) -> Vec<[f64; 2]> {
    let graph = graph(bench).expect("a graph");
    let shown = graph.marks.iter().filter(|mark| mark.shown);
    shown.map(|mark| [mark.least, mark.most]).collect()
}

/// A bench with a document open and Simulate Flexo on.
fn flexo_bench(folder: &Folder) -> Bench {
    let stub = gated();
    let mut bench = opened(&stub, folder);
    points(&mut bench);
    bench.run("check.pick", pick(FLEXO, true));
    // The print's own k 1 pass: the page's first picture was a rough one.
    bench.drain(&stub);
    bench
}

/// Loads the curve file at `path` and waits for its read.
fn load(bench: &mut Bench, path: &std::path::Path) {
    bench.run("flexo.curve", json!({ "path": path }));
    settle(bench);
}

/// The code and the arguments of a refusal of `check.dot` at `percent`.
fn dot_refused(bench: &mut Bench, percent: f64) -> String {
    let refused = bench.try_run("check.dot", json!({ "percent": percent }));
    format!("{:?}", refused.expect_err("refused"))
}

/// the minimum dot of the way Curve starts at the curve's first
/// printing point and goes no lower; another file forgets the one set, the same path read again
/// keeps it, × between or not; each way keeps its own.
#[test]
fn the_minimum_dot_of_a_curve() {
    let folder = Folder::new("134-c3-dot");
    let mut bench = flexo_bench(&folder);
    let made = folder.file("press_a.dgc", &made_curve(3));
    let csv = folder.file("press_b.csv", &made_csv());
    let other = bench.session.open_window();
    let path = folder.file("other.pdf", &inks_pdf());
    bench.run_in(other, "file.open", json!({ "path": path }));
    bench.run_in(other, "check.pick", pick(BREAK, true));
    settle(&mut bench);
    let shared = |bench: &Bench, dot: &str| {
        let lines = section(bench, other);
        let at = lines
            .iter()
            .position(|line| line == &format!("Highlight break under [{dot}] %"));
        lines[at.expect("its number") + 1].clone()
    };
    load(&mut bench, &made);
    assert_eq!(bench.session.minimum_dot(), 31, "the first printing point");
    let by = " The minimum dot goes by the curve press_a.dgc of Simulate Flexo.";
    assert!(shared(&bench, "3.1").ends_with(by), "the other window");
    for percent in [2.0, 0.0] {
        let refused = dot_refused(&mut bench, percent);
        assert!(
            refused.contains("flexo.first") && refused.contains("3.1"),
            "{refused}"
        );
    }
    bench.run_in(other, "check.dot", json!({ "percent": 5.0 }));
    assert_eq!(bench.session.minimum_dot(), 50);
    assert!(tool_lines(&bench, bench.window).contains(&"Minimum dot [5] %".to_string()));
    bench.run("flexo.plates", json!({ "compensated": false }));
    assert_eq!(bench.session.minimum_dot(), 50, "without compensation too");
    load(&mut bench, &csv);
    assert_eq!(bench.session.minimum_dot(), 20, "another file forgets it");
    bench.run("check.dot", json!({ "percent": 5.0 }));
    load(&mut bench, &csv);
    assert_eq!(
        bench.session.minimum_dot(),
        50,
        "the same path read again keeps it"
    );
    remove(&mut bench);
    assert_eq!(bench.session.minimum_dot(), 20, "×: the number of Numbers");
    for tenths in [50, 500] {
        bench.run("check.dot", json!({ "percent": f64::from(tenths) / 10.0 }));
        assert_eq!(bench.session.minimum_dot(), tenths, "in Numbers");
    }
    load(&mut bench, &csv);
    assert_eq!(
        bench.session.minimum_dot(),
        50,
        "the same path loaded again: the curve's own"
    );
}

/// an `.amp` file is known by its extension, in capitals too; its curve is stored
/// and comes back after a restart, and the look after the file says nothing of the untouched one.
#[test]
fn an_amp_after_a_restart() {
    let folder = Folder::new("amp-after-a-restart");
    let mut bench = flexo_bench(&folder);
    let amp = folder.file("PRESS.AMP", &made_amp());
    load(&mut bench, &amp);
    assert_eq!(bench.view().message(), None);
    let stored = bench.session.flexo_curve().expect("a curve").clone();
    assert!(stored.curve.per_ink());
    let kept = serde_json::to_string(bench.session.start_arrangement()).expect("written");

    let stub = gated();
    let mut bench = opened(&stub, &folder);
    let start = Arrangement::from_json(&kept).expect("read").merge(&[]);
    bench.session.set_start_arrangement(start);
    assert_eq!(bench.session.flexo_curve(), Some(&stored));
    points(&mut bench);
    bench.run("check.pick", pick(FLEXO, true));
    bench.drain(&stub);
    settle(&mut bench);
    assert_eq!(bench.session.curve_note(), None, "the look at the start");
    // The look reads the same form: another jump in the file is told.
    let mut tables = made_amp_tables();
    tables[0][240] = 255;
    std::fs::write(&amp, amp_file(&tables)).expect("written");
    bench.session.focus_gained();
    settle(&mut bench);
    assert_eq!(bench.session.curve_note(), Some(CurveNote::Changed));
}

/// The table each ink of the window is printed by, as asked of its composites.
fn tables(bench: &Bench) -> Vec<(String, [u8; 256])> {
    let view = bench.session.view(bench.window).expect("a view");
    let asked = view.treatment.as_deref().and_then(|t| t.print.as_ref());
    let tables = &asked.expect("a print").print.tables;
    let tables = tables.iter().map(|(ink, table)| (ink.clone(), **table));
    tables.collect()
}

/// by the made `.acv` a spot ink prints as every ink by a file of its common
/// curve alone, a process ink by its own; after `flexo.ink` as the ink chosen, or as the file from
/// the minimum dot up; a process ink takes no other. One curve is for all whatever was chosen, and
/// the choice is there again with the file.
#[test]
fn each_ink_by_its_curve() {
    let folder = Folder::new("each-ink-by-its-curve");
    let mut bench = flexo_bench(&folder);
    let acv = folder.file("press.acv", &made_acv(4));
    let common = folder.file("common.acv", &acv_file(4, &MADE_ACV[..1]));
    let csv = folder.file("press_b.csv", &made_csv());
    let of = |bench: &Bench, name: &str| {
        let found = tables(bench).into_iter().find(|(ink, _)| ink == name);
        found.expect("an ink that prints").1
    };
    let same = |bench: &Bench, what: &str| {
        let all = tables(bench);
        assert!(all.iter().all(|(_, table)| *table == all[0].1), "{what}");
        all[0].1
    };
    load(&mut bench, &common);
    bench.run("check.dot", json!({ "percent": 5 }));
    settle(&mut bench);
    let alone = same(&bench, "a file of the common curve alone");
    load(&mut bench, &acv);
    bench.run("check.dot", json!({ "percent": 5 }));
    settle(&mut bench);
    let own = ["Cyan", "Magenta", "Yellow", "Black"].map(|ink| of(&bench, ink));
    assert!(own.iter().all(|table| *table != alone));
    assert_eq!(of(&bench, PANTONE), alone, "the common curve");

    let choose = |bench: &mut Bench, curve: &str| {
        bench.run("flexo.ink", json!({ "ink": PANTONE, "curve": curve }));
        settle(bench);
        of(bench, PANTONE)
    };
    assert_eq!(choose(&mut bench, "none"), {
        let mut file = std::array::from_fn(|v| v as u8);
        file[..usize::from(ifpdf_view_qc::dot(50))].fill(0);
        file
    });
    assert_eq!(choose(&mut bench, "cyan"), own[0]);
    let process = json!({ "ink": "Cyan", "curve": "black" });
    let refused = bench.try_run("flexo.ink", process).expect_err("refused");
    assert_eq!(refused.code, "flexo.own");
    load(&mut bench, &csv);
    same(&bench, "one curve for all");
    load(&mut bench, &acv);
    assert_eq!(
        of(&bench, PANTONE),
        of(&bench, "Cyan"),
        "the choice is kept"
    );
}

/// the minimum dot starts at the least first printing point of the file's
/// curves and goes no lower: by the common curve every ink prints from ink 26 of 255, 10.2 %, by
/// Cyan's over it from 17, 6.7 % (16 gives 0.24 % on the print, 17 gives 0.66). Highlight Break
/// marks each ink under its own number, and says so where the one number marks nothing.
#[test]
fn the_dot_of_the_earliest_ink() {
    let folder = Folder::new("dot-of-the-earliest-ink");
    let mut bench = flexo_bench(&folder);
    let late: &[[u16; 2]] = &[[0, 0], [230, 255]];
    let sooner: &[[u16; 2]] = &[[0, 0], [250, 240]];
    let one = folder.file("sooner.acv", &acv_file(4, &[late, sooner]));
    load(&mut bench, &one);
    assert_eq!(bench.session.minimum_dot(), 67);
    let refused = dot_refused(&mut bench, 6.6);
    assert!(
        refused.contains("flexo.first") && refused.contains("6.7"),
        "{refused}"
    );

    let two = folder.file("later.acv", &acv_file(4, &[ACV_UNTOUCHED, late]));
    load(&mut bench, &two);
    bench.run("check.dot", json!({ "percent": 0.4 }));
    bench.run("check.pick", pick(BREAK, true));
    settle(&mut bench);
    let view = bench.session.view(bench.window).expect("a view");
    let asked = view.treatment.as_deref().and_then(|t| t.marking.as_ref());
    let Marks::Weak(weak) = &asked.expect("a marking").marks else {
        panic!("the marks of another tool");
    };
    let under = |name: &str| {
        weak.inks
            .iter()
            .find(|(ink, _)| ink == name)
            .expect("asked")
            .1
    };
    assert_eq!(
        ["Cyan", "Magenta"].map(under),
        [102, 4].map(|t| Some(ifpdf_view_qc::dot(t)))
    );
    let status = state(&bench, bench.window).1;
    assert_eq!(status.as_deref(), Some("Highlight break under 0.4 %"));
}

/// What the guests ask on the path of every frame is converted once and shared: the
/// curve loaded, whose prints are the curve's own at each tenth of a percent, until another is
/// loaded; the facts of each document's file information, two windows' in turns.
#[test]
fn what_the_guests_ask_is_made_once() {
    let folder = Folder::new("182-shared");
    let mut bench = flexo_bench(&folder);
    let made = folder.file("press_a.dgc", &made_curve(3));
    let csv = folder.file("press_b.csv", &made_csv());
    let curve = |bench: &Bench| match bench.session.answer_for_test(wire::Query::Press) {
        wire::Answer::Press(press) => press.curve.expect("a curve"),
        other => panic!("the press: {other:?}"),
    };
    load(&mut bench, &made);
    let first = curve(&bench);
    assert!(Arc::ptr_eq(&first, &curve(&bench)), "the curve shared");
    let own = &bench.session.flexo_curve().expect("a curve").curve;
    assert_eq!(first.prints.len(), 1001);
    for (i, print) in first.prints.iter().enumerate() {
        let tint = i as f64 / 10.0;
        let expected = [false, true].map(|compensated| own.on_print(Of::Common, tint, compensated));
        assert_eq!(*print, expected, "{tint} %");
    }
    load(&mut bench, &csv);
    let second = curve(&bench);
    assert_eq!(
        (&*first.name, &*second.name),
        ("press_a.dgc", "press_b.csv")
    );
    assert!(Arc::ptr_eq(&second, &curve(&bench)));

    let other = bench.session.open_window();
    let path = folder.file("other.pdf", &inks_pdf());
    bench.run_in(other, "file.open", json!({ "path": path }));
    settle(&mut bench);
    bench.session.settle(&bench.jobs);
    let facts = |window: WindowId| {
        let query = wire::Query::Info { window: window.0 };
        match bench.session.answer_for_test(query) {
            wire::Answer::Info(Some(wire::Info::Ready(facts))) => facts,
            other => panic!("the file information: {other:?}"),
        }
    };
    let turns = [bench.window, other, bench.window, other].map(facts);
    assert!(Arc::ptr_eq(&turns[0], &turns[2]) && Arc::ptr_eq(&turns[1], &turns[3]));
    assert!(!Arc::ptr_eq(&turns[0], &turns[1]), "each its own");
}

/// a look after the file at each focus says nothing of the same curve, "changed" of
/// another, whose print waits for Read Again, and "no longer there" of a file removed; a command's
/// read takes the place of a look on its way, which a refused file leaves due.
#[test]
fn the_look_after_the_file() {
    let folder = Folder::new("134-c3-look");
    let mut bench = flexo_bench(&folder);
    let made = folder.file("press_a.dgc", &made_curve(2));
    load(&mut bench, &made);
    let look = |bench: &mut Bench| {
        bench.session.focus_gained();
        settle(bench);
        bench.session.curve_note()
    };
    std::fs::write(&made, made_curve(3)).expect("written");
    assert_eq!(look(&mut bench), None, "version 3, not 2: the same curve");
    let shown = bench.session.flexo();
    let mut other = MADE_POINTS;
    other[1] = [12.4, 20.0];
    std::fs::write(&made, curve_file(&other, &[], 3)).expect("written");
    assert_eq!(look(&mut bench), Some(CurveNote::Changed));
    assert_eq!(bench.session.flexo(), shown, "the print waits");
    load(&mut bench, &made);
    assert_eq!(bench.session.curve_note(), None, "Read Again");
    assert_ne!(bench.session.flexo(), shown);
    std::fs::remove_file(&made).expect("removed");
    assert_eq!(look(&mut bench), Some(CurveNote::Gone));
    // A look begun on the removed file, another file loaded before its poll.
    let csv = folder.file("press_b.csv", &made_csv());
    bench.session.focus_gained();
    bench.session.poll(&bench.jobs);
    assert!(bench.session.busy(), "the look runs");
    load(&mut bench, &csv);
    assert_eq!(bench.session.curve_note(), None, "no note");
    // A look on its way, a refused file in its place: the poll that refuses it looks again.
    bench.session.focus_gained();
    bench.session.poll(&bench.jobs);
    assert!(bench.session.busy(), "the look runs");
    let none = csv.with_file_name("none.csv");
    bench.run("flexo.curve", json!({ "path": none }));
    while bench.session.curve_reading().is_some() {
        bench.session.poll(&bench.jobs);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(bench.session.busy(), "a new look");
}

/// The items of the tool's settings, from its name to the end of its list.
fn items(bench: &Bench) -> Vec<Content> {
    let panel = bench.registrar.find_panel(QUALITY).expect("registered");
    let of = PanelView::new(&bench.session, bench.window).of(QUALITY);
    let Content::List(items) = panel.content(&of) else {
        panic!("a list");
    };
    let title = Content::Label(crate::Text::Key(crate::TextKey::check_title(FLEXO)));
    let name = items
        .iter()
        .position(|item| *item == title)
        .expect("the name");
    let rest = items[name..]
        .iter()
        .take_while(|item| **item != Content::Rule);
    rest.cloned().collect()
}

/// The kind of each item of the tool's settings.
fn kinds(bench: &Bench) -> Vec<std::mem::Discriminant<Content>> {
    items(bench).iter().map(std::mem::discriminant).collect()
}

/// What Load Curve… runs, the item after the name.
fn load_curve(bench: &Bench) -> crate::Invocation {
    match &items(bench)[1] {
        Content::Button { run, .. } => run.clone(),
        other => panic!("Load Curve…: {other:?}"),
    }
}

/// Runs the × of the curve's line, the item after Load Curve….
fn remove(bench: &mut Bench) {
    let run = match &items(bench)[2] {
        Content::Tipped {
            remove: Some(remove),
            ..
        } => match &**remove {
            Content::Press { run, .. } => run.clone(),
            other => panic!("the ×: {other:?}"),
        },
        other => panic!("the curve's line: {other:?}"),
    };
    bench.run(&run.id, run.settings);
}

/// Runs what a click on the enabled checkbox of the item at `at` runs: the plates' `Toggle` or
/// Prints at's checkbox.
fn click(bench: &mut Bench, at: usize) {
    let run = match &items(bench)[at] {
        Content::Toggle {
            run, enabled: true, ..
        }
        | Content::Amount {
            check: Some((_, Some(run))),
            ..
        } => run.clone(),
        other => panic!("an enabled checkbox: {other:?}"),
    };
    bench.run(&run.id, run.settings);
}






#[test]
fn the_states_of_the_section() {
    let folder = Folder::new("134-p1-states");
    let mut bench = flexo_bench(&folder);
    let w = bench.window;
    let made = folder.file("press_a.dgc", &made_curve(3));
    let csv = folder.file("press_b.csv", &made_csv());
    let says = |bench: &Bench, of: &str| {
        let status = Some(format!("Simulate Flexo: {of}"));
        assert_eq!(state(bench, w), (Some(FLEXO), status), "the status line");
    };
    let first = kinds(&bench);
    let seen = |bench: &Bench, want: &[String], what: &str| {
        assert_eq!(tool_lines(bench, w), want, "{what}");
        assert_eq!(kinds(bench), first, "{what}: the items and their kinds");
    };
    let graph_lines = |dots: &str| {
        [
            "v Graph".to_string(),
            "  Graph: (0–20 %)".to_string(),
            format!("  / Ink on the print by ink in the file, 0 to 20{dots}"),
        ]
    };
    let note = format!(
        "(i) {NOTE} Take the curve of the printing itself, not the one that corrects the plates."
    );
    // The lines from the curve's line on: `file` and its ×, then `rest`, the plates, the minimum
    // dot, Prints at and Gain up to, the graph with `dots`, and the notes last.
    let lines = |file: &str, rest: [&str; 4], dots: &str, notes: &[&str]| -> Vec<String> {
        let removed = file != "no curve loaded";
        let mut lines = vec!["[Load Curve…]".to_string(), file.to_string()];
        lines.extend(removed.then(|| "[Remove Curve]".to_string()));
        lines.extend([rest[0], rest[1]].map(String::from));
        lines.push(note.clone());
        lines.extend([rest[2], rest[3]].map(String::from));
        lines.extend(graph_lines(dots));
        lines.push("Holds for every printing ink shown.".to_string());
        lines.extend(notes.iter().map(|note| note.to_string()));
        lines
    };
    let numbers = "numbers, minimum dot 2 %, prints at 5 %";
    let none = [
        "[ -] Compensated plates",
        "Minimum dot [2] %",
        "[x-] Prints at [5] %",
        "Gain up to [50] %",
    ];
    let one = lines("no curve loaded", none, "", &[]);
    seen(&bench, &one, "1. no curve");
    says(&bench, numbers);
    let image = shown(&bench);
    bench.run("flexo.way", json!({ "way": "curve" }));
    settle(&mut bench);
    seen(&bench, &one, "1. the way Curve stored, no curve");
    says(&bench, numbers);

    let asks = load_curve(&bench);
    let mut cx = RunContext::new(&mut bench.session, Some(w), &bench.jobs);
    let registry = bench.registrar.registry();
    registry
        .run_json(&mut cx, &asks.id, asks.settings)
        .expect("runs");
    let asked = cx
        .take_requests()
        .into_iter()
        .find_map(|request| match request {
            WindowRequest::OpenFile { extensions, .. } => Some(extensions),
            _ => None,
        });
    assert_eq!(asked, Some(&CURVE_EXTENSIONS[..]), "1. the dialog at once");
    settle(&mut bench);
    assert!(*shown(&bench) == *image, "1. the image unchanged");

    bench.run("flexo.curve", json!({ "path": made }));
    seen(
        &bench,
        &lines("reading press_a.dgc…", none, "", &[]),
        "2. reading",
    );
    says(&bench, numbers);
    remove(&mut bench);
    settle(&mut bench);
    seen(&bench, &one, "× before the poll: 1");
    assert_eq!(bench.session.flexo_curve(), None, "nothing stored");
    says(&bench, numbers);

    load(&mut bench, &made);
    let three = [
        "[x] Compensated plates",
        "Minimum dot [3.1] %",
        "[ ] Prints at (-5-) %",
        "Gain up to (-50-) %",
    ];
    seen(
        &bench,
        &lines("press_a.dgc", three, "", &[]),
        "3. the made file",
    );
    says(&bench, "curve press_a.dgc, minimum dot 3.1 %");
    assert_eq!(marks(&bench), [[3.1, 20.0]]);
    assert!(*shown(&bench) != *image, "3. the curve's print");

    click(&mut bench, 3);
    settle(&mut bench);
    let mut four = three;
    four[..2].copy_from_slice(&["[ ] Compensated plates", "Minimum dot [2] %"]);
    seen(
        &bench,
        &lines("press_a.dgc", four, ", 2 dots", &[]),
        "4. without",
    );
    let plain = "curve press_a.dgc, without compensation, minimum dot 2 %";
    says(&bench, plain);
    assert_eq!(marks(&bench), [[0.0, 20.0]], "by the points");
    click(&mut bench, 5);
    settle(&mut bench);
    four[2] = "[x] Prints at [5] %";
    let want = lines("press_a.dgc", four, ", 2 dots", &[]);
    seen(&bench, &want, "4. Prints at on");
    says(&bench, &format!("{plain}, prints at 5 %"));
    let at_2 = graph(&bench).expect("a graph").marks[1].least;
    assert!((at_2 - 2.88).abs() < 0.02, "the curve's own value: {at_2}");
    assert_eq!(marks(&bench), [[0.0, 20.0], [at_2, 20.0]]);

    load(&mut bench, &csv);
    let mut five = four;
    five[0] = "[ -] Compensated plates";
    let want = lines("press_b.csv", five, ", 6 dots", &[]);
    seen(&bench, &want, "5. the made CSV");
    let at = "curve press_b.csv, minimum dot 2 %, prints at 5 %";
    says(&bench, at);

    // 5a. A curve per ink: the same items but the ninth, the spot inks' rows, none for
    // a process ink or a Technical one; the graph's lines, none over 0 before its ink prints.
    let by_csv = items(&bench);
    let acv = folder.file("press_e.acv", &made_acv(4));
    bench.run("ink.kind", json!({ "ink": "Die cut", "kind": "technical" }));
    load(&mut bench, &acv);
    let of_acv = kinds(&bench);
    let differ = (0..first.len()).filter(|at| of_acv.get(*at) != first.get(*at));
    assert_eq!(
        (of_acv.len(), differ.collect()),
        (first.len(), vec![8]),
        "{of_acv:?}"
    );
    let mut own = five;
    own[1] = "Minimum dot [2.4] %";
    let mut per_ink = lines(
        "press_e.acv",
        own,
        ", Cyan, Magenta, Yellow, Black, Common",
        &[],
    );
    let rows = ["PANTONE 485 C", "White"].map(|ink| {
        let curves = "(Common), None, Cyan, Magenta, Yellow, Black";
        [format!("# {ink}"), format!("{ink}: {curves}")]
    });
    per_ink.splice(per_ink.len() - 1.., rows.concat());
    assert_eq!(tool_lines(&bench, w), per_ink, "5a. a curve per ink");
    says(
        &bench,
        "curve press_e.acv, minimum dot 2.4 %, prints at 5 %",
    );
    let curve = &bench.session.flexo_curve().expect("a curve").curve;
    let of = Of::PROCESS.into_iter().chain([Of::Common]);
    let drawn = graph(&bench).expect("a graph");
    assert!(drawn.line.is_empty() && drawn.dots.is_empty());
    for (line, of) in drawn.lines.iter().zip(of) {
        let first = f64::from(curve.first(of, false)) / 10.0;
        let printed = line.at.iter().filter(|at| at[1] > 0.0).map(|at| at[0]);
        let from = printed.fold(f64::INFINITY, f64::min);
        let prints = if first <= 20.0 { first } else { f64::INFINITY };
        assert_eq!(from, prints, "{:?}", line.name);
    }
    // Prints at from the lowest print at the minimum dot, 5 %, of the curves that print there.
    bench.run("check.dot", json!({ "percent": 5 }));
    settle(&mut bench);
    let curve = &bench.session.flexo_curve().expect("a curve").curve;
    let there = (Of::PROCESS.into_iter().chain([Of::Common]))
        .filter(|of| curve.first(*of, false) <= 50)
        .map(|of| curve.on_print(of, 5.0, false));
    let there: Vec<f64> = there.collect();
    assert!((2..5).contains(&there.len()), "some, not all: {there:?}");
    let lowest = there.into_iter().fold(f64::INFINITY, f64::min);
    assert_eq!(marks(&bench)[1][0], lowest, "5a. Prints at");
    // A sixth curve that is not a straight line is left out, and the section says so.
    let six = [&MADE_ACV[..], &[&[[0, 0], [230, 255]]]].concat();
    let six = folder.file("press_f.acv", &acv_file(4, &six));
    load(&mut bench, &six);
    let past = "! The file also has a curve for a channel after Black. View does not know its ink \
                and leaves the curve out.";
    assert!(tool_lines(&bench, w).contains(&past.to_string()), "5a. six");
    bench.run("ink.kind", json!({ "ink": "Die cut", "kind": "normal" }));
    load(&mut bench, &csv);
    assert_eq!(items(&bench), by_csv, "5. the CSV again");
    let read = shown(&bench);
    // A refused file: the reason, the former lines, the former image.
    let columns = folder.file("three.csv", b"1;3;4\n50;70;71\n");
    load(&mut bench, &columns);
    let message = bench.view().message().map(|error| format!("{error:?}"));
    let message = message.expect("the reason");
    assert!(message.contains("flexo.columns") && message.contains("three.csv"));
    seen(&bench, &want, "8. as before it");
    says(&bench, at);
    assert!(*shown(&bench) == *read, "8. the former image");

    let exchanged = String::from_utf8(made_csv()).expect("text");
    let exchanged = exchanged.lines().skip(1).map(|line| {
        let (x, y) = line.split_once(';').expect("two columns");
        format!("{y};{x}\n")
    });
    let weak = folder.file("press_d.csv", exchanged.collect::<String>().as_bytes());
    load(&mut bench, &weak);
    assert_eq!(
        bench.view().message(),
        None,
        "a command of the tool succeeded"
    );
    let weakens = "! This curve mostly lowers the tone values. Is it the plates’ compensation \
                   curve, or the gain alone?";
    let dots = ", 6 dots";
    seen(
        &bench,
        &lines("press_d.csv", five, dots, &[weakens]),
        "6. weakens",
    );
    says(&bench, "curve press_d.csv, minimum dot 2 %, prints at 5 %");
    let newer = folder.file("press_c.dgc", &made_curve(4));
    load(&mut bench, &newer);
    let newer_note = "! This file may be newer than View can read. Check the curve by eye.";
    let want = lines("press_c.dgc", four, ", 2 dots", &[newer_note]);
    seen(&bench, &want, "6. newer");
    let by_c = "curve press_c.dgc, without compensation";
    says(&bench, &format!("{by_c}, minimum dot 2 %, prints at 5 %"));

    // The file rewritten, a look as `the_look_after_the_file` runs one: changed.
    let mut other = MADE_POINTS;
    other[1] = [12.4, 20.0];
    std::fs::write(&newer, curve_file(&other, &[], 4)).expect("written");
    bench.session.focus_gained();
    settle(&mut bench);
    let changed = [
        newer_note,
        "! The file has changed since it was read.",
        "[Read Again]",
    ];
    let want = lines("press_c.dgc", four, ", 2 dots", &changed);
    seen(&bench, &want, "7. changed");
    says(&bench, &format!("{by_c}, minimum dot 2 %, prints at 5 %"));

    bench.run("check.dot", json!({ "percent": 0 }));
    settle(&mut bench);
    let mut nine = four;
    nine[1..3].copy_from_slice(&["Minimum dot [0] %", "[x] Prints at (-5-) %"]);
    seen(
        &bench,
        &lines("press_c.dgc", nine, ", 2 dots", &changed),
        "9. dot 0",
    );
    says(&bench, &format!("{by_c}, no minimum dot"));
    assert_eq!(marks(&bench), [[0.0, 20.0]], "its mark gone");

    remove(&mut bench);
    settle(&mut bench);
    seen(&bench, &one, "12. removed by ×");
    says(&bench, numbers);
    assert!(*shown(&bench) == *image, "12. the image of the numbers");
    assert!(
        bench.session.flexo_curve().is_some(),
        "the curve stays stored"
    );
}

/// the file read, a poll at the read's wake alone gives the new image: the read is applied
/// before the pictures are asked.
#[test]
fn the_last_result_comes_by_itself() {
    let folder = Folder::new("134-c3-last");
    let stub = gated();
    let mut bench = opened(&stub, &folder);
    points(&mut bench);
    bench.run("check.pick", pick(FLEXO, true));
    bench.drain(&stub);
    let before = shown(&bench);
    let csv = folder.file("press_b.csv", &made_csv());
    let mut woken = bench.woken.load(Ordering::SeqCst);
    bench.run("flexo.curve", json!({ "path": csv }));
    while bench.session.busy() {
        woken = at_a_wake(&mut bench, &stub, woken);
    }
    assert!(*shown(&bench) != *before, "the curve's print");
    let says = "Simulate Flexo: curve press_b.csv, minimum dot 2 %";
    assert_eq!(state(&bench, bench.window).1.as_deref(), Some(says));
}
