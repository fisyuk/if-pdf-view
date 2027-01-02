

use std::sync::{Arc, Mutex};

use ifpdf_view_commands::{Control, MenuId, MenuPlace, NumberShown, PickOption, RowId};

use super::super::super::{GAP_SMALL, Ran};
use super::*;

const LONG: &str = "All is still till it is filled";
const SHORT: &str = "At most is";
const TYPED: &str = "Twelve or thirteen, and then as many as there are in the set";
const INKS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

type Shown = fn() -> Content;

fn spoken(text: &str) -> Text {
    Text::Plain(text.to_string())
}

fn does(id: &str) -> Invocation {
    super::super::invocation(id, json!({}))
}

fn pick(longest: &str) -> Control {
    let option = |name: &str| PickOption {
        name: spoken(name),
        note: spoken(""),
        enabled: true,
        run: does("rules.pick"),
    };
    Control::Pick {
        label: spoken("Comparison"),
        options: ["Is", longest].map(option).to_vec(),
        chosen: 1,
    }
}

fn number(label: &str, before: Option<&str>, unit: &str, value: NumberShown) -> Control {
    Control::Number {
        label: spoken(label),
        before: before.map(spoken),
        value,
        unit: spoken(unit),
        decimals: 1,
        range: Some([0.0, 400.0]),
        length: None,
        run: does("rules.set"),
        key: "value".to_string(),
    }
}

fn points() -> Control {
    number("Size", None, "pt", NumberShown::Number(12.5))
}

fn typed() -> Control {
    let value = NumberShown::Text(TYPED.to_string());
    number("Size", Some("from"), "pt", value)
}

fn inks() -> Vec<Control> {
    let ink = |name: &&str| number(name, Some(&name[..1]), "%", NumberShown::Number(100.0));
    let mut inks: Vec<Control> = INKS.iter().map(ink).collect();
    if let Control::Number { before, .. } = &mut inks[3] {
        *before = Some(spoken("K"));
    }
    inks
}

/// A text showing `value`, with a list or without.
fn words(value: &str, listed: bool) -> Control {
    let row = ifpdf_view_commands::EntryRow {
        label: spoken("Cyan"),
        note: None,
        chosen: false,
        run: does("rules.set"),
    };
    Control::Words {
        label: spoken("Ink"),
        value: spoken(value),
        rows: if listed { vec![vec![row]] } else { Vec::new() },
        run: does("rules.set"),
        key: "value".to_string(),
    }
}

/// The controls by themselves in a row.
fn among(controls: Vec<Control>) -> Content {
    row(vec![Content::Controls(controls)])
}

/// The controls in a row `depth` deep in a tree.
fn deep(depth: u32, controls: Vec<Control>) -> Content {
    let fold = Content::Fold {
        depth,
        folded: Some(false),
        run: Some(does("rules.fold")),
        label: spoken("Rule"),
    };
    row(vec![fold, Content::Controls(controls)])
}

/// The places of the controls in their order, a word before one counted with it.
fn places(bench: &Bench) -> Vec<Rect> {
    let fields = bench.state.bound.iter().filter_map(|(_, id, bound)| {
        let is = matches!(
            bound,
            Bound::Pick | Bound::Number { .. } | Bound::Entry { .. }
        );
        is.then_some(*id)
    });
    let drawer = bench.harness.get_widget(DRAWER).id();
    let words = under::<Elided>(bench, drawer).into_iter().filter(|word| {
        let text = bench.harness.get_widget_with_id(*word);
        let text = text.downcast::<Elided>().expect("words").inner().text();
        let text = &**text;
        text == "from" || text.chars().count() == 1 && text != "%"
    });
    let words: Vec<Rect> = words.map(|word| rect(bench, word)).collect();
    fields
        .map(|field| {
            let field = rect(bench, field);
            let before = words.iter().filter(|word| {
                let middle = word.center().y;
                word.x1 <= field.x0 + 0.01
                    && field.x0 - word.x1 <= GAP_SMALL + 0.01
                    && (field.y0..field.y1).contains(&middle)
            });
            before.fold(field, |all, word| all.union(*word))
        })
        .collect()
}

/// What each of them asks for: its width before a text in a wide panel.
fn asked(each: &[fn() -> Content]) -> Vec<f64> {
    let wide = |content: &fn() -> Content| places(&drawn(*content, 480))[0].width();
    each.iter().map(wide).collect()
}



fn lines(asks: &[f64], first: usize, room: f64) -> Vec<Vec<usize>> {
    let fits = |of: &[usize]| {
        let gaps = GAP_SMALL * (of.len() - 1) as f64;
        of.iter().map(|at| asks[*at]).sum::<f64>() + gaps <= room + 0.01
    };
    let all: Vec<usize> = (0..asks.len()).collect();
    if fits(&all) {
        return vec![all];
    }
    let halves = [&all[..first], &all[first..]];
    let each = halves.into_iter().flat_map(|half| match fits(half) {
        true => vec![half.to_vec()],
        false => half.iter().map(|at| vec![*at]).collect(),
    });
    each.collect()
}

/// `content` in the widths where its lines break, `off` of the panel's width beside them: every control is
/// where and as wide as [`lines`] says, and the one at `text` ends where its line does. A number's width is
/// known to a pixel, for its place is drawn at whole ones.
fn breaks(content: Shown, asks: &[f64], first: usize, text: Option<usize>, off: f64) {
    let gaps = |count: usize| GAP_SMALL * (count - 1) as f64;
    let whole = asks.iter().sum::<f64>() + gaps(asks.len());
    let second = asks[first..].iter().sum::<f64>() + gaps(asks.len() - first);
    let mut counts = Vec::new();
    let mut bench = drawn(content, 480);
    for width in [
        (whole + off).ceil() + 1.0,
        (whole + off).ceil() - 1.0,
        (second + off).ceil() - 1.0,
    ] {
        wide(&mut bench, width as u32);
        let room = width - off;
        let places = places(&bench);
        let lines = lines(asks, first, room);
        counts.push(lines.len());
        let left = places.iter().map(|place| place.x0).fold(f64::MAX, f64::min);
        let mut under = f64::MIN;
        for line in &lines {
            let mut x = left;
            for at in line {
                let place = places[*at];
                let others = line.iter().filter(|other| *other != at);
                let others: f64 = others.map(|other| asks[*other] + GAP_SMALL).sum();
                let wide = match text == Some(*at) {
                    true => room - others,
                    false => asks[*at].min(room),
                };
                let what = format!("{at} of {lines:?} in {room}: {place}");
                assert!((place.x0 - x).abs() < 1.01, "{what}, at {x}");
                assert!((place.width() - wide).abs() < 1.01, "{what}, wide {wide}");
                assert!(place.y0 >= under, "{what}, under {under}");
                x = place.x1 + GAP_SMALL;
            }
            let down = line.iter().map(|at| places[*at].y1);
            under = down.fold(f64::MIN, f64::max);
        }
    }
    assert!(
        counts[0] == 1 && counts[1] == 2 && counts[2] > 2,
        "{counts:?}"
    );
}

/// What of a panel's width a text by itself does not get.
fn beside(content: fn() -> Content) -> f64 {
    400.0 - places(&drawn(content, 400))[0].width()
}

/// the widths of the controls, counted from what each asks for.
#[test]
fn controls_break_into_lines() {
    let asks = asked(&[
        || Content::Controls(vec![pick(LONG), words("Any", false)]),
        || Content::Controls(vec![pick(SHORT), words("Any", false)]),
        || Content::Controls(vec![points(), words("Any", false)]),
        || Content::Controls(vec![words(LONG, true), words("Any", false)]),
        || Content::Controls(vec![words(TYPED, false), words("Any", false)]),
    ]);
    let [long, short, size, name, free] = asks[..] else {
        unreachable!()
    };
    assert!(short < 144.0, "no more than it needs: {short}");
    assert!(
        name > free,
        "a name is read whole, a free text not: {asks:?}"
    );

    let off = beside(|| among(vec![words("Any", false)]));
    let shown: [(Shown, [f64; 3], Option<usize>); 4] = [
        (
            || among(vec![pick(LONG), pick(SHORT), points()]),
            [long, short, size],
            None,
        ),
        (
            || among(vec![pick(SHORT), pick(LONG), points()]),
            [short, long, size],
            None,
        ),
        (
            || among(vec![pick(LONG), pick(SHORT), words(LONG, true)]),
            [long, short, name],
            Some(2),
        ),
        (
            || among(vec![pick(SHORT), pick(LONG), words(LONG, true)]),
            [short, long, name],
            Some(2),
        ),
    ];
    for (content, asks, text) in shown {
        breaks(content, &asks, 1, text, off);
    }
    let four = places(&drawn(|| Content::Controls(inks()), 480));
    let four: Vec<f64> = four.iter().map(Rect::width).collect();
    breaks(|| among(inks()), &four, 2, None, off);

    // A free text before a choice, by itself in a section, whatever it shows.
    let shown: [Shown; 2] = [
        || Content::Controls(vec![words("Any", false), pick(SHORT)]),
        || Content::Controls(vec![words(TYPED, false), pick(SHORT)]),
    ];
    let off = beside(|| Content::Controls(vec![words("Any", false)]));
    let least = (free + GAP_SMALL + short + off).ceil() as u32;
    for content in shown {
        let mut bench = drawn(content, 400);
        for width in [400, least] {
            wide(&mut bench, width);
            let [text, pick] = places(&bench)[..] else {
                panic!("two controls")
            };
            assert_eq!(text.y0, pick.y0, "{width}: one line");
            assert!((pick.width() - short).abs() < 0.01, "{width}: {pick}");
            assert!(
                (pick.x0 - text.x1 - GAP_SMALL).abs() < 0.01,
                "{text} {pick}"
            );
            let room = f64::from(width) - off;
            assert!((pick.x1 - text.x0 - room).abs() < 0.01, "{text} {pick}");
        }
    }
}



#[test]
fn the_indent_gives_way_to_controls() {
    let edge = places(&drawn(|| deep(0, vec![words("Any", false)]), 160))[0];
    let shown: [Shown; 7] = [
        || deep(8, vec![pick(LONG), pick(SHORT), points()]),
        || deep(8, vec![pick(SHORT), pick(LONG), points()]),
        || deep(8, vec![pick(LONG), pick(SHORT), words(LONG, true)]),
        || deep(8, vec![pick(SHORT), pick(LONG), words(TYPED, true)]),
        || deep(8, vec![pick(SHORT), typed()]),
        || deep(8, vec![words(TYPED, false), pick(SHORT)]),
        || deep(8, inks()),
    ];
    for (at, content) in shown.into_iter().enumerate() {
        let mut bench = drawn(content, 160);
        let places = places(&bench);
        let mut under = f64::MIN;
        for place in &places {
            assert!(place.x1 <= edge.x1 + 0.01, "{at}: {place} past {edge}");
            assert!(place.x0 >= edge.x0 - 0.01, "{at}: {place} before {edge}");
            assert!(place.width() >= 56.0, "{at}: {place}");
            assert!(place.y0 >= under, "{at}: {place}, each on its own line");
            under = place.y1;
        }
        // The unit and the word before the number are whole.
        let drawer = bench.harness.get_widget(DRAWER).id();
        for word in under_words(&bench, drawer) {
            assert_eq!(told(&mut bench, word), None, "{at}: cut");
        }
    }

    let mut bench = drawn(|| deep(1, inks()), 300);
    let named = texts_named(&mut bench.harness);
    assert!(
        INKS.iter().all(|ink| named.contains(&ink.to_string())),
        "{named:?}"
    );
    let heard = nodes_of(&mut bench.harness, &[Role::Label]).into_iter();
    let heard = heard.filter(|(_, node)| !node.is_hidden());
    let heard: Vec<String> = heard
        .filter_map(|(_, node)| node.value().map(str::to_string))
        .collect();
    assert!(heard.contains(&"Navigator".to_string()), "{heard:?}");
    let heard = |word: &str| heard.iter().any(|label| label == word);
    assert!(
        !["C", "M", "Y", "K"].into_iter().any(heard),
        "for the eye alone"
    );
}

/// The units and the words before the fields in the drawer.
fn under_words(bench: &Bench, drawer: WidgetId) -> Vec<WidgetId> {
    let mut words = under::<Elided>(bench, drawer);
    words.retain(|word| {
        let text = bench.harness.get_widget_with_id(*word);
        let text = text.downcast::<Elided>().expect("words").inner().text();
        ["from", "pt", "%", "C", "M", "Y", "K"].contains(&&**text)
    });
    words
}


struct Rule {
    shown: Control,
    taken: Vec<Value>,
    /// Whether `rules.go` is refused.
    shut: bool,
}

/// A program with one rule, a number or a text and a choice beside it, in a drawer.
#[derive(Clone)]
struct Rules(Arc<Mutex<Rule>>);

#[derive(Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
struct Given {
    value: Value,
}

/// A command of the program's: the first keeps what was typed, the other notes that it ran.
struct Takes(Rules, &'static str);

const RULES: &str = "rules.all";

impl Command for Takes {
    type Settings = Given;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        let spec = Spec::new(CommandId::new(self.1));
        match self.1 {
            // Keys are given to a command of a menu alone.
            "rules.go" => spec.menu(MenuPlace::new(MenuId::Tools, 9, 9)),
            _ => spec,
        }
    }

    fn run(&self, _: &mut RunContext<'_>, given: Given) -> Result<NoOutput, Error> {
        let mut rule = self.0.0.lock().unwrap();
        if self.1 != "rules.set" {
            rule.taken.push(json!(self.1));
            return match rule.shut {
                true => Err(Error::new("rules.shut")),
                false => Ok(NoOutput {}),
            };
        }
        match &mut rule.shown {
            Control::Number { value, .. } => {
                *value = match &given.value {
                    Value::String(text) => NumberShown::Text(text.clone()),
                    number => NumberShown::Number(number.as_f64().expect("a number")),
                }
            }
            Control::Words { value, .. } => *value = spoken(given.value.as_str().expect("a text")),
            Control::Pick { .. } => unreachable!(),
        }
        rule.taken.push(given.value);
        Ok(NoOutput {})
    }
}

impl Panel for Rules {
    fn spec(&self) -> PanelSpec {
        PanelSpec::drawer(RULES, Icon("M4 4H20V20H4Z"))
    }

    fn content(&self, _: &PanelView<'_>) -> Content {
        let shown = self.0.lock().unwrap().shown.clone();
        let go = Content::Button {
            label: spoken("Go"),
            run: does("rules.go"),
            enabled: true,
            tip: None,
        };
        Content::List(vec![deep(1, vec![shown, pick(SHORT)]), go])
    }
}

impl Extension for Rules {
    fn name(&self) -> &'static str {
        "rules"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        for id in ["rules.set", "rules.pick", "rules.fold", "rules.go"] {
            r.command(Takes(self.clone(), id))?;
        }
        r.panel(Box::new(self.clone()))?;
        r.texts(
            Language::ENGLISH,
            "panel-rules-all = Rules\ncommand-rules-set = Set\ncommand-rules-pick = Pick\n\
             command-rules-fold = Fold\ncommand-rules-go = Go\n",
        )
    }
}

impl Rules {
    fn of(shown: Control) -> Rules {
        let rule = Rule {
            shown,
            taken: Vec::new(),
            shut: false,
        };
        Rules(Arc::new(Mutex::new(rule)))
    }

    fn taken(&self) -> Vec<Value> {
        std::mem::take(&mut self.0.lock().unwrap().taken)
    }
}

/// The program with its drawer open.
fn ruled(shown: Control) -> (Bench, Rules) {
    let rules = Rules::of(shown);
    let mut bench = bench_with(Arc::new(Stub), 1200, 750, &[&rules]);
    super::super::run(&mut bench, WINDOW_DRAWER.as_str(), drawer(true));
    pump(&mut bench);
    (bench, rules)
}

fn drawer(open: bool) -> Value {
    json!({ "id": RULES, "open": open })
}

/// The text's own widget of the field of the rule.
fn field(bench: &Bench) -> WidgetId {
    let field = bench.state.bound.iter().find_map(|(_, id, bound)| {
        let field = bench.harness.get_widget_with_id(*id);
        match bound {
            Bound::Number { .. } => Some(field.downcast::<Amount>()?.inner().area()),
            Bound::Entry { .. } => field.downcast::<ComboBox>()?.inner().text_area(),
            _ => None,
        }
    });
    field.expect("the field of the rule")
}

fn shows(bench: &Bench) -> String {
    let text = bench.harness.get_widget_with_id(field(bench));
    let text = text.downcast::<crate::widgets::text_edit::TextEdit>();
    text.expect("a text").inner().text()
}

/// Types `text` in the rule's field in place of what it shows.
fn types(bench: &mut Bench, text: &str) {
    let field = field(bench);
    click(bench, field);
    super::super::chord(bench, Code::KeyA, "a", super::super::primary());
    type_text(bench, text);
}

/// The widget of the choice beside the field.
fn choice(bench: &Bench) -> WidgetId {
    let pick =
        |(_, id, bound): &(Part, WidgetId, Bound)| matches!(bound, Bound::Pick).then_some(*id);
    bench.state.bound.iter().find_map(pick).expect("the choice")
}

fn said(bench: &Bench) -> Option<&'static str> {
    super::super::message(bench)
}

/// a number typed by half reaches the program and comes back, and the person is told why.
#[test]
fn a_number_typed_by_half_comes_back() {
    let (mut bench, rules) = ruled(points());
    types(&mut bench, "4 1");
    tab(&mut bench, false);
    assert_eq!(rules.taken(), [json!("4 1")]);
    assert_eq!(said(&bench), Some("number.read"), "told");
    assert_eq!(shows(&bench), "4 1");
    assert_eq!(bench.harness.focused_widget_id(), Some(choice(&bench)));

    tab(&mut bench, true);
    assert_eq!(rules.taken(), Vec::<Value>::new(), "nothing new is typed");
    types(&mut bench, "41");
    testing::key(&mut bench, Code::Enter, &Logical::Named(NamedKey::Enter));
    pump(&mut bench);
    assert_eq!(rules.taken(), [json!(41)]);
    assert_eq!((said(&bench), shows(&bench)), (None, "41".to_string()));

    // By a chord: the text, the chord's command, then the word, where that was not itself refused.
    let (mut bench, rules) = ruled(points());
    let go = RowId::command("rules.go");
    crate::shortcuts_tests::give(&mut bench, &go, "Primary+Shift+K");
    for (shut, text, word) in [(false, "4 1", "number.read"), (true, "4 4", "rules.shut")] {
        rules.0.lock().unwrap().shut = shut;
        types(&mut bench, text);
        let before = bench.shell.refusals();
        let held = super::super::primary() | Modifiers::SHIFT;
        super::super::chord(&mut bench, Code::KeyK, "K", held);
        pump(&mut bench);
        assert_eq!(rules.taken(), [json!(text), json!("rules.go")]);
        assert_eq!(said(&bench), Some(word));
        assert_eq!(bench.shell.refusals(), before + 1, "{word} alone is told");
    }

    // The same by the menu and by the button under it, pressed by the mouse and by a reader.
    for road in ["menu", "mouse", "reader"] {
        let (mut bench, rules) = ruled(points());
        for (shut, text, word) in [(false, "4 1", "number.read"), (true, "4 4", "rules.shut")] {
            rules.0.lock().unwrap().shut = shut;
            types(&mut bench, text);
            let before = bench.shell.refusals();
            let go = bench.find("rules.go", &json!({}))[0];
            match road {
                "menu" => bench.menu(None, does("rules.go")),
                "mouse" => bench.click(go),
                _ => {
                    acme::ask(&mut bench.harness, go.widget, Action::Click);
                    pump(&mut bench);
                }
            }
            assert_eq!(rules.taken(), [json!(text), json!("rules.go")], "{road}");
            assert_eq!(said(&bench), Some(word), "{road}");
            assert_eq!(shows(&bench), text, "{road}");
            // A press of the mouse leaves the field as Tab does, which tells its own word.
            let told = if road == "mouse" && shut { 2 } else { 1 };
            assert_eq!(bench.shell.refusals(), before + told, "{road}: {word}");
        }
    }

    // The drawer closed by the menu's command.
    let (mut bench, rules) = ruled(points());
    types(&mut bench, "4 3");
    let close = super::super::invocation(WINDOW_DRAWER.as_str(), drawer(false));
    bench.shell.menu(bench.window, close);
    pump(&mut bench);
    assert_eq!(rules.taken(), [json!("4 3")]);
    assert_eq!(said(&bench), Some("number.read"), "the drawer closed");

    // The window closed, and a panel's own.
    let (mut bench, rules) = ruled(points());
    types(&mut bench, "4 2");
    let Bench {
        harness,
        state,
        shell,
        window,
        ..
    } = &mut bench;
    assert!(super::super::super::take_closing(
        harness, state, shell, *window
    ));
    assert_eq!(rules.taken(), [json!("4 2")]);

    let size = wire::kinds::Number {
        unit: wire::Text::Plain("pt".to_string()),
        ..wire::kinds::Number::new(
            wire::Text::Plain("Size".to_string()),
            wire::kinds::Typed::Number(12.0),
            "value",
            wire::Invocation::new("rules.set", json!({})),
        )
    };
    let controls = vec![wire::kinds::Control::Number(size)];
    let beside = acme::Beside::default();
    *beside.lock().unwrap() = Some(vec![wire::kinds::Controls { controls }.into()]);
    let (mut registrar, _) = acme::registrar_with(Default::default(), beside);
    let rules = Rules::of(points());
    registrar.add(&rules).expect("it registers");
    let mut bench = testing::bench_at("Acme", registrar, Arc::new(Stub), (1200, 1000), 1.0, None);
    bench.run(acme::WINDOW, json!({}));
    let mut own = bench.panel_window(acme::PANEL).expect("it is open");
    let at = own.find("rules.set", &json!({}))[0];
    own.click(at);
    own.key(crate::Key::End);
    own.type_text(" 2");
    let ran: Option<Ran> = own.closing().expect("it goes to the command");
    let ran = ran.expect("a text typed");
    assert_eq!(ran.run.settings["value"], json!("12 2"));
    assert!(ran.told.is_some());
}

/// a text refused and typed again is told again, by Enter and by Tab, though another command took
/// the word away in between; one nobody touched since is not, when the focus only passes through.
#[test]
fn a_text_refused_twice_is_told_twice() {
    for enters in [true, false] {
        let (mut bench, rules) = ruled(points());
        for again in [false, true] {
            types(&mut bench, "4 1");
            if enters {
                testing::key(&mut bench, Code::Enter, &Logical::Named(NamedKey::Enter));
                pump(&mut bench);
            } else {
                tab(&mut bench, false);
            }
            let what = format!("Enter {enters}, again {again}");
            assert_eq!(said(&bench), Some("number.read"), "{what}");
            assert_eq!(shows(&bench), "4 1", "{what}");
            super::super::run(&mut bench, "rules.go", json!({}));
            pump(&mut bench);
            assert_eq!(said(&bench), None, "{what}: another command");
        }
        rules.taken();
        let field = field(&bench);
        click(&mut bench, field);
        tab(&mut bench, false);
        assert_eq!((said(&bench), rules.taken()), (None, Vec::new()), "passed");
    }
}

/// a refusal is told to a screen reader, each one anew: a live node says its words, and its
/// name changes, which alone the systems announce.
#[test]
fn a_refusal_is_heard() {
    let (mut bench, _rules) = ruled(points());
    let heard = |bench: &mut Bench| {
        bench.harness.redraw();
        let id = bench.harness.get_widget(super::super::super::SPOKEN).id();
        let state = bench.harness.access_tree().state();
        let node = state.node_by_tree_local_id(id.into(), masonry::accesskit::TreeId::ROOT);
        let data = node.expect("a node").data();
        assert_eq!(data.live(), Some(masonry::accesskit::Live::Polite));
        data.label().unwrap_or_default().to_string()
    };
    let mut before = heard(&mut bench);
    assert_eq!(before, "", "nothing to say");
    for (text, clears) in [
        ("4 1", false),
        ("4 1", true),
        ("4 1", false),
        ("4 2", false),
    ] {
        types(&mut bench, text);
        testing::key(&mut bench, Code::Enter, &Logical::Named(NamedKey::Enter));
        pump(&mut bench);
        let words = heard(&mut bench);
        assert!(words.contains(text), "{words:?}");
        assert_ne!(words, before, "told anew");
        before = words;
        if clears {
            super::super::run(&mut bench, "rules.go", json!({}));
            pump(&mut bench);
            before = heard(&mut bench);
            assert_eq!(before, "", "it holds no more");
        }
    }
}

/// after Enter in a field, whose command makes its panel anew, and so does a later answer, Tab
/// goes to the stop after it and Shift+Tab to the one before.
#[test]
fn tab_goes_on_from_a_field_enter_left() {
    for (control, text) in [(points(), "41"), (words("Black", true), "Cya")] {
        for (later, back) in [(false, false), (false, true), (true, false)] {
            let what = format!("{text}, {later}, {back}");
            let (mut bench, rules) = ruled(control.clone());
            let was = field(&bench);
            click(&mut bench, was);
            tab(&mut bench, back);
            let stop = |bench: &Bench| {
                let focused = bench.harness.focused_widget_id();
                let at = |(_, id, _): &(Part, WidgetId, Bound)| Some(*id) == focused;
                bench.state.bound.iter().position(at)
            };
            let beside = stop(&bench);
            assert!(beside.is_some(), "{what}");

            types(&mut bench, text);
            testing::key(&mut bench, Code::Enter, &Logical::Named(NamedKey::Enter));
            pump(&mut bench);
            if later {
                let of = match &control {
                    Control::Words { .. } => words("Magenta", true),
                    _ => number("Size", None, "pt", NumberShown::Number(7.0)),
                };
                rules.0.lock().unwrap().shown = of;
                pump(&mut bench);
            }
            assert_ne!(field(&bench), was, "{what}: made anew");
            assert_eq!(bench.harness.focused_widget_id(), None, "{what}");
            tab(&mut bench, back);
            assert_eq!(stop(&bench), beside, "{what}");
        }
    }
}


#[test]
fn words_beside_a_choice_are_taken() {
    let (mut bench, rules) = ruled(words("Black", true));
    types(&mut bench, "Cya");
    tab(&mut bench, false);
    assert_eq!(rules.taken(), [json!("Cya")]);
    assert_eq!((said(&bench), shows(&bench)), (None, "Cya".to_string()));
    assert_eq!(bench.harness.focused_widget_id(), Some(choice(&bench)));
}

/// Two groups, one of them folded, and a row led by a fold.
fn folds() -> Content {
    let group = |folded: bool| Content::Group {
        title: spoken(if folded { "Folded" } else { "Open" }),
        folded,
        run: does("rules.fold"),
        side: None,
        content: Box::new(Content::Label(spoken("Inside"))),
    };
    let fold = Content::Fold {
        depth: 0,
        folded: Some(true),
        run: Some(does("rules.fold")),
        label: spoken("Folded too"),
    };
    let rule = row(vec![fold, Content::Controls(vec![pick("Is not")])]);
    Content::List(vec![group(false), group(true), rule])
}

/// A fold says whether it is open and offers the other of Expand and Collapse, and only that one
/// presses it, as in a row of a tree: the header of a section, and the folds inside a panel.
#[test]
fn a_fold_says_whether_it_is_open() {
    use masonry::accesskit::Action;
    let mut bench = drawn(folds, 400);
    let run = |bound: &Bound| match bound {
        Bound::Run(run) => Some(run.id.clone()),
        _ => None,
    };
    let of = |bench: &Bench, id: &str| -> Vec<WidgetId> {
        let bound = bench.state.bound.iter();
        let bound = bound.filter(|(_, _, bound)| run(bound).as_deref() == Some(id));
        bound.map(|(_, widget, _)| *widget).collect()
    };
    let told = |bench: &mut Bench, fold: WidgetId| {
        let node = super::super::node_of(bench, fold);
        let offers = [Action::Expand, Action::Collapse].map(|act| node.supports_action(act));
        // macOS is told it in a word, the value: no other state of a fold comes to a reader there.
        let word = cfg!(target_os = "macos").then_some(match node.is_expanded() {
            Some(true) => "expanded",
            _ => "collapsed",
        });
        assert_eq!(node.value(), word);
        (node.is_expanded(), offers)
    };
    let (open, folded) = ((Some(true), [false, true]), (Some(false), [true, false]));
    let inside = of(&bench, "rules.fold");
    assert_eq!(inside.len(), 3);
    for (fold, meant) in inside.into_iter().zip([open, folded, folded]) {
        assert_eq!(told(&mut bench, fold), meant);
        for action in [Action::Expand, Action::Collapse] {
            super::super::asks(&mut bench, action, fold);
            let offered = meant.1[usize::from(action == Action::Collapse)];
            let ran = super::super::ran(&mut bench);
            assert_eq!(ran.len(), usize::from(offered), "{action:?}");
        }
    }

    let header = ifpdf_view_commands::SECTION_FOLD.as_str();
    for (meant, action) in [(open, Action::Collapse), (folded, Action::Expand)] {
        let fold = of(&bench, header)[0];
        assert_eq!(told(&mut bench, fold), meant);
        super::super::asks(&mut bench, action, fold);
    }
    let fold = of(&bench, header)[0];
    assert_eq!(told(&mut bench, fold), open);
}
