//! What a program above writes in full today goes on compiling and says what it said, and each name by
//! meaning gives the value of the old one: the old forms here are written as the programs write them,
//! every field and no `..`. A field added to one of these structures, a name taken away or a new value of
//! an enum matched below does not compile here, as it would not there.

use ifpdf_view_extension::kinds::{self, Holds, RowState};
use ifpdf_view_extension::{
    CheckDecl, CheckGroup, Content, EntryRow, Fact, Graph, GraphLine, Hover, Icon, Importance,
    Invocation, Lead, LengthField, Level, Mark, Menu, MenuPlace, OwnWindow, PanelContext,
    PanelDecl, PanelPlace, PickOption, Place, PlacePoint, PointerButton, PointerKind, Popup,
    SettingsPlace, SettingsTabDecl, Shape, ShowRow, Space, Style, SwitchDecl, SwitchPart, Tag,
    Takes, Text, ToolbarPlace, TreeItem, Turn, Unit, WindowContent,
};
use serde_json::json;

fn text(words: &str) -> Text {
    Text::Plain(words.to_string())
}

fn icon() -> Icon {
    Icon("M4 4h16v16H4z".to_string())
}

fn run() -> Invocation {
    Invocation {
        id: "acme.pick".to_string(),
        settings: json!({ "n": 3 }),
    }
}

const BOX: [f64; 4] = [1.0, 2.0, 3.0, 4.0];

#[test]
fn places_by_meaning_are_the_numbers_of_today() {
    assert_eq!(
        PanelDecl {
            id: "acme.list.all".to_string(),
            place: PanelPlace::Drawer(icon()),
            contexts: Vec::new(),
            full_mode: false,
            title: "panel-acme-list-all".to_string(),
            window: None,
        },
        PanelDecl::new("acme.list.all", PanelPlace::Drawer(icon()))
    );
    assert_eq!(
        PanelDecl {
            id: "acme.list".to_string(),
            place: PanelPlace::Side,
            contexts: vec![PanelContext::Asked],
            full_mode: false,
            title: "panel-acme-list".to_string(),
            window: Some(OwnWindow {
                command: "acme.window".to_string(),
            }),
        },
        PanelDecl {
            contexts: vec![PanelContext::Asked],
            window: Some(OwnWindow::new("acme.window")),
            ..PanelDecl::new("acme.list", PanelPlace::Side)
        }
    );
    for (menu, group) in [(Menu::Tools, 20), (Menu::File, 8)] {
        let written = MenuPlace {
            menu,
            group,
            order: 100,
        };
        assert_eq!(written, MenuPlace::mine(menu));
    }
    for (place, group, order, apart) in [
        (ToolbarPlace::navigate(), 1, 1, false),
        (ToolbarPlace::measure(), 2, 2, false),
        (ToolbarPlace::view(), 1, 20, true),
        (ToolbarPlace::mine(), 9, 100, false),
    ] {
        let written = |yields: u8| ToolbarPlace {
            group,
            order,
            apart,
            yields,
        };
        assert_eq!(written(0), place);
        assert_eq!(written(0), place.importance(Importance::Needed));
        assert_eq!(written(2), place.importance(Importance::Usual));
        assert_eq!(written(1), place.importance(Importance::Extra));
    }
    assert_eq!(
        Place {
            point: PlacePoint::Panel,
            id: "acme.list".to_string(),
            after: "navigator".to_string(),
        },
        Place::behind(PlacePoint::Panel, "acme.list", "navigator")
    );
    assert_eq!(SettingsPlace::Page, SettingsPlace::OF_EXTENSION);
    assert_eq!(SettingsPlace::Tab, SettingsPlace::OF_PROGRAM);
    assert_eq!(SettingsPlace::Color, SettingsPlace::OF_COLORS);
}

#[test]
fn windows_by_meaning_have_the_parts_of_today() {
    let label = |words: &str| Content::Label(text(words));
    assert_eq!(
        WindowContent {
            title: text("Window"),
            picture: Some(label("picture")),
            above: Some(label("above")),
            beside: Some(label("beside")),
            status: Some(text("status")),
        },
        WindowContent::new(text("Window"))
            .picture(label("picture"))
            .controls(label("above"))
            .details(Some(label("beside")))
            .state(text("status"))
    );
    assert_eq!(
        WindowContent {
            title: text("Window"),
            picture: None,
            above: None,
            beside: None,
            status: None,
        },
        WindowContent::new(text("Window"))
    );
    let popup = |width: f64| Popup {
        rows: label("rows"),
        width,
        target: BOX,
        clear: vec![BOX],
    };
    assert_eq!(popup(260.0), Popup::short(label("rows"), BOX));
    assert_eq!(popup(352.0), Popup::long(label("rows"), BOX));
}

#[test]
fn kinds_by_meaning_are_the_kinds_of_today() {
    let label = |words: &str| Content::Label(text(words));
    let tree = TreeItem {
        level: 2,
        expanded: None,
        parent: None,
    };
    for (state, dimmed) in [(RowState::Usual, false), (RowState::Done, true)] {
        assert_eq!(
            Content::Row {
                items: vec![label("item")],
                selected: true,
                dimmed,
                tooltip: Some(text("tooltip")),
                run: Some(run()),
                context: Some(Invocation::new("acme.menu", json!({}))),
                tree: Some(tree),
                hover: Some(Hover {
                    enter: run(),
                    leave: Invocation::new("acme.leave", json!({})),
                }),
            },
            kinds::Row {
                items: vec![label("item")],
                selected: true,
                state,
                tooltip: Some(text("tooltip")),
                run: Some(run()),
                context: Some(Invocation::new("acme.menu", json!({}))),
                tree: Some(TreeItem::new(2)),
                hover: Some(Hover::new(run(), Invocation::new("acme.leave", json!({})))),
            }
            .into()
        );
    }
    assert_eq!(
        Content::Heading {
            text: text("Heading"),
            tip: None,
            right: Some(text("12")),
            button: Some((text("Show all"), run())),
        },
        kinds::Heading {
            count: Some(text("12")),
            action: Some((text("Show all"), run())),
            ..kinds::Heading::new(text("Heading"))
        }
        .into()
    );
    assert_eq!(
        Content::Places {
            depth: 0,
            turn: None,
            page: 4,
            rect: BOX,
            right: vec![(text("Mend"), run())],
            copy: None,
        },
        kinds::Places {
            actions: vec![(text("Mend"), run())],
            ..kinds::Places::new(4, BOX)
        }
        .into()
    );
    let line = Fact::Line {
        name: text("Size"),
        value: text("12 pt"),
        warn: false,
    };
    assert_eq!(
        Content::Facts {
            lead: Lead::Bare,
            name: text("Font"),
            warn: false,
            right: Some(text("3")),
            lines: vec![line.clone()],
        },
        kinds::Facts {
            count: Some(text("3")),
            lines: vec![line],
            ..kinds::Facts::new(text("Font"))
        }
        .into()
    );
    assert_eq!(
        Content::Group {
            title: text("Group"),
            folded: false,
            run: run(),
            side: Some(Box::new(label("side"))),
            content: Box::new(label("content")),
        },
        kinds::Group {
            control: Some(label("side")),
            ..kinds::Group::new(text("Group"), run(), label("content"))
        }
        .into()
    );
    assert_eq!(
        Content::Bar {
            needed: vec![label("needed")],
            last: Some(Box::new(label("last"))),
            under: vec![label("under")],
        },
        kinds::Bar {
            needed: vec![label("needed")],
            extra: Some(label("last")),
            more: vec![label("under")],
        }
        .into()
    );
    for (holds, wide) in [(Holds::Short, false), (Holds::Long, true)] {
        assert_eq!(
            Content::Entry {
                label: text("Entry"),
                list: text("Entry"),
                value: text(""),
                takes: Takes::Words,
                rows: Vec::new(),
                tabs: None,
                run: run(),
                key: "text".to_string(),
                wide,
                entered: None,
                focus: false,
            },
            kinds::Entry {
                holds,
                ..kinds::Entry::new(text("Entry"), Takes::Words, "text", run())
            }
            .into()
        );
    }
    assert_eq!(
        Content::Rows {
            id: "all".to_string(),
            count: 7,
            height: 24.0,
            show: Some(ShowRow {
                row: 3,
                request: 1,
                place: None,
            }),
        },
        kinds::Rows {
            show: Some(ShowRow::new(3, 1)),
            ..kinds::Rows::new("all", 7)
        }
        .into()
    );
    assert_eq!(Content::Middle(text("None")), kinds::nothing(text("None")));
    assert_eq!(Content::Middle(text("Code")), kinds::coded(text("Code")));
}

#[test]
fn what_a_function_makes_is_what_was_written_in_full() {
    assert_eq!(
        SettingsTabDecl {
            id: "acme.settings".to_string(),
            title: "settings-acme".to_string(),
            place: SettingsPlace::Page,
        },
        SettingsTabDecl::new("acme.settings", "settings-acme")
    );
    assert_eq!(
        CheckDecl {
            id: "acme.check".to_string(),
            group: CheckGroup::Find,
            icon: icon(),
            tool: None,
        },
        CheckDecl::new("acme.check", CheckGroup::Find, icon())
    );
    assert_eq!(
        SwitchDecl {
            id: "acme.switch".to_string(),
            group: CheckGroup::Simulate,
            icon: icon(),
        },
        SwitchDecl::new("acme.switch", CheckGroup::Simulate, icon())
    );
    assert_eq!(
        SwitchPart {
            label: text("Switch"),
            on: true,
            run: run(),
            note: None,
            rows: Vec::new(),
        },
        SwitchPart::new(text("Switch"), true, run())
    );
    assert_eq!(run(), Invocation::new("acme.pick", json!({ "n": 3 })));
    let shape = || Shape::Line([0.0, 1.0], [2.0, 3.0]);
    assert_eq!(
        Mark {
            space: Space::Page(2),
            shape: shape(),
            style: Style::Guide,
        },
        Mark::new(Space::Page(2), shape(), Style::Guide)
    );
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    assert_eq!(
        Tag {
            corners,
            page: 2,
            rows: Content::Rule,
            color: [1, 2, 3],
            wrong: false,
            first: false,
        },
        Tag::new(corners, 2, Content::Rule, [1, 2, 3])
    );
    let other = || Invocation::new("acme.next", json!({}));
    assert_eq!(
        Turn {
            at: 2,
            count: 5,
            previous: run(),
            next: other(),
        },
        Turn::new(2, 5, run(), other())
    );
    assert_eq!(
        LengthField {
            shown: Unit::Inches,
            decimals: [2, 3, 1],
            key: "unit".to_string(),
        },
        LengthField::new(Unit::Inches, [2, 3, 1], "unit")
    );
    assert_eq!(
        PickOption {
            name: text("Option"),
            note: text(""),
            enabled: true,
            run: run(),
        },
        PickOption::new(text("Option"), run())
    );
    assert_eq!(
        EntryRow {
            label: text("Row"),
            note: None,
            chosen: false,
            run: run(),
        },
        EntryRow::new(text("Row"), run())
    );
    assert_eq!(
        Graph {
            label: text("Graph"),
            axes: [text("Across"), text("Up")],
            most: 100.0,
            line: Vec::new(),
            marks: Vec::new(),
            dots: Vec::new(),
            lines: Vec::new(),
        },
        Graph::new(text("Graph"), [text("Across"), text("Up")], 100.0)
    );
    assert_eq!(
        GraphLine {
            name: text("Line"),
            color: [4, 5, 6],
            at: vec![[0.0, 1.0]],
        },
        GraphLine::new(text("Line"), [4, 5, 6], vec![[0.0, 1.0]])
    );
}

/// The enums a program above matches without `_`: a new value does not compile here. Nothing of this
/// runs.
#[allow(dead_code)]
fn matched(
    level: Level,
    unit: Unit,
    text: &Text,
    style: Style,
    space: Space,
    kind: PointerKind,
    button: PointerButton,
) {
    match level {
        Level::Note | Level::Warning | Level::Error => {}
    }
    match unit {
        Unit::Millimeters | Unit::Inches | Unit::Points => {}
    }
    match text {
        Text::Key(_) | Text::Message { .. } | Text::Plain(_) | Text::Join(_) => {}
    }
    match style {
        Style::Guide | Style::Measure | Style::Selection | Style::Warning => {}
        Style::Color(_) | Style::Dashed(_) => {}
    }
    match space {
        Space::Page(_) | Space::Surface => {}
    }
    match kind {
        PointerKind::Down | PointerKind::Move | PointerKind::Up | PointerKind::Leave => {}
        PointerKind::Wheel { .. } | PointerKind::Nudge { .. } => {}
    }
    match button {
        PointerButton::Primary | PointerButton::Secondary | PointerButton::Middle => {}
    }
}
