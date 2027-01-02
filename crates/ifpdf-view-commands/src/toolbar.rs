//! The toolbar as a list: which buttons and fields stand on it, in which order, from which
//! edge. A program gives one, and what it does not name is off the toolbar; that nothing is lost in
//! silence is told by [`Registrar::toolbar_remarks`]. A person changes it, or the usual toolbar written
//! down as a list, by the commands of [`own`].

use super::Session;
use crate::registry::SwitchOf;
use crate::{CommandId, Icon, PAGE_GO, Registrar, Spec, UNITS, ZOOM_SET};

pub use ifpdf_program::own_toolbar::{ToolbarList, ToolbarSlot};

#[path = "toolbar_own.rs"]
pub(crate) mod own;

/// The lists a program gives: the usual one, and those of arrangements by name; and what there is to put
/// on a toolbar.
#[derive(Clone, Debug, Default)]
pub(crate) struct Toolbars {
    given: Vec<(Option<String>, ToolbarList)>,
    /// The usual toolbar written down as a list, for a program that gives none.
    usual: Vec<ToolbarSlot>,
    /// In the order of what is not on the toolbar: that of the usual toolbar, the tools, the quality
    /// control tools as in the palette, the commands with an icon for a person's toolbar, the units.
    table: Vec<Entry>,
}

impl Toolbars {
    fn put(&mut self, arrangement: Option<&str>, list: ToolbarList) {
        self.given.retain(|(of, _)| of.as_deref() != arrangement);
        self.given.push((arrangement.map(str::to_string), list));
    }

    /// The list of this arrangement, else the usual one, and the name it goes by: an empty one for the
    /// usual list.
    fn of<'a>(&'a self, arrangement: Option<&'a str>) -> (&'a str, Option<&'a ToolbarList>) {
        let list = |of: Option<&str>| {
            let mut given = self.given.iter();
            let list = given.find(|(its, _)| its.as_deref() == of);
            list.map(|(_, list)| list)
        };
        match arrangement.and_then(|of| Some((of, list(Some(of))?))) {
            Some((of, own)) => (of, Some(own)),
            None => ("", list(None)),
        }
    }
}

/// An entry there is for a toolbar.
#[derive(Clone, Debug)]
enum Entry {
    /// The button of a command, or those of a switch by their rank.
    Buttons(Vec<(CommandId, Icon)>),
    /// A command without a button of its own, with the icon it has for a person's toolbar.
    Command(CommandId, Icon),
    /// A tool; whether it declares a button.
    Tool(&'static str, Icon, bool),
    /// A quality control tool and the tool it holds, which a list may name instead.
    Check(&'static str, Icon, Option<&'static str>),
    Zoom,
    Page,
    Units,
}

impl Entry {
    /// Every name a list may have for it.
    fn names(&self) -> Vec<&'static str> {
        match self {
            Entry::Buttons(buttons) => buttons.iter().map(|(id, _)| id.as_str()).collect(),
            Entry::Command(id, _) => vec![id.as_str()],
            Entry::Tool(id, ..) => vec![id],
            Entry::Check(id, _, tool) => std::iter::once(*id).chain(*tool).collect(),
            Entry::Zoom => vec![ToolbarList::ZOOM],
            Entry::Page => vec![ToolbarList::PAGE],
            Entry::Units => vec![ToolbarList::UNITS],
        }
    }
}

impl Registrar {
    /// The toolbar of the program: the usual one, or that of an arrangement by name. A second call for the
    /// same one takes the place of the first. Without a list every button stands where its own
    /// declaration puts it, and the units are not there.
    pub fn toolbar(&mut self, arrangement: Option<&str>, list: ToolbarList) {
        self.toolbars.put(arrangement, list);
    }

    /// What the program's lists lose or name in vain, a sentence for each; empty when all is in order.
    /// None refuses the start: each is written to the log there, and a test of the program asks for them,
    /// once every extension has registered. Told of each list are
    ///
    /// - an arrangement nobody declares;
    /// - a name in `left` or `right` that nobody registered, that has nothing to show on a toolbar, that
    ///   stands there already or that is in `off` too;
    /// - a button or a field that is neither in the list nor in its `off`, but for the units, which are
    ///   off where no list names them;
    /// - a command's button off the toolbar, in `off` too, that has neither a menu item nor a key, but for
    ///   the Undo and the Redo of the window, which the Edit menu reaches.
    pub fn toolbar_remarks(&self) -> Vec<String> {
        let (_, table) = self.usual_toolbar();
        let lists = self.toolbars.given.iter();
        lists
            .flat_map(|(of, list)| self.remarks_of(of.as_deref(), list, &table))
            .collect()
    }

    fn remarks_of(&self, of: Option<&str>, list: &ToolbarList, table: &[Entry]) -> Vec<String> {
        // Two names of one entry are one; a name nobody has is its own.
        let entry = |id: &str| {
            let mut entries = table.iter();
            let at = entries.position(|entry| entry.names().contains(&id));
            at.ok_or_else(|| id.to_string())
        };
        let toolbar = match of {
            Some(of) => format!("the toolbar of the arrangement `{of}`"),
            None => "the toolbar".to_string(),
        };
        let mut said = Vec::new();
        let mut say = |id: &str, what: &str| said.push(format!("{toolbar}: `{id}` {what}"));
        if let Some(of) = of.filter(|of| self.arrangement_source(of).is_none()) {
            say(of, "is an arrangement nobody declares");
        }
        let off: Vec<_> = list.off.iter().map(|id| entry(id)).collect();
        let mut stand = Vec::new();
        for ToolbarSlot { id, .. } in list.left.iter().chain(&list.right) {
            let entry = entry(id);
            if id == ToolbarList::DIVIDER {
                continue;
            }
            if stand.contains(&entry) {
                say(id, "stands there already, name it once");
                continue;
            }
            if entry.is_err() {
                match self.registered(id) {
                    true => say(id, "declares no button, take it out"),
                    false => say(id, "is nothing registered, take it out"),
                }
            } else if off.contains(&entry) {
                say(id, "stands and is in `off` too, take it out of one");
            }
            stand.push(entry);
        }
        let specs = self.registry().specs();
        let commands = (specs.filter(|spec| spec.toolbar.is_some()))
            .map(|spec| (spec.id.as_str(), self.reached(spec)));
        let tools = (self.tools()).filter(|(_, tool)| tool.toolbar.is_some());
        let fields = [ToolbarList::ZOOM, ToolbarList::PAGE].into_iter();
        let fields = fields.filter(|id| entry(id).is_ok());
        let others = tools.map(|(_, tool)| tool.id).chain(fields);
        // A tool is in a menu always, and a field is View's own.
        let mut missed = Vec::new();
        for (id, reached) in commands.chain(others.map(|id| (id, true))) {
            let entry = entry(id);
            if stand.contains(&entry) {
                continue;
            }
            // Of a switch once.
            if !off.contains(&entry) && !missed.contains(&entry) {
                say(
                    id,
                    "is neither in the list nor in its `off`, name it in one",
                );
                missed.push(entry);
            }
            if !reached {
                say(
                    id,
                    "is off the toolbar with neither a menu item nor a key, nothing else reaches it",
                );
            }
        }
        said
    }

    /// Whether the command, the tool or the quality control tool `id` is registered.
    fn registered(&self, id: &str) -> bool {
        let mut specs = self.registry().specs();
        specs.any(|spec| spec.id.as_str() == id)
            || self.tools().any(|(_, tool)| tool.id == id)
            || self.checks().any(|(_, check)| check.spec().id == id)
    }

    /// The lists given, with the usual toolbar as a list and all there is for one: made once every
    /// extension has registered, of all that is, switched on or not.
    pub(crate) fn toolbars_made(&self) -> Toolbars {
        let (usual, table) = self.usual_toolbar();
        Toolbars {
            usual,
            table,
            ..self.toolbars.clone()
        }
    }

    /// The usual toolbar as a list, in the order `Shell::frame` has it in: a divider where a group begins
    /// and before a button that declares itself apart. And the table of what there is.
    fn usual_toolbar(&self) -> (Vec<ToolbarSlot>, Vec<Entry>) {
        let commands = || self.registry().specs();
        let has = |id: CommandId| commands().any(|spec| spec.id == id);
        let buttons = commands().filter_map(|spec| {
            let (place, icon) = spec.toolbar?;
            let entry = Entry::Buttons(vec![(spec.id, icon)]);
            Some((place, spec.switch, spec.rank, entry))
        });
        let tools = self.tools().filter_map(|(_, tool)| {
            let entry = Entry::Tool(tool.id, tool.icon, true);
            Some((tool.toolbar?, None, 0, entry))
        });
        let fields = [
            (ZOOM_SET, crate::ZOOM_FIELD, Entry::Zoom),
            (PAGE_GO, crate::PAGE_FIELD, Entry::Page),
        ];
        let fields = fields.into_iter().filter(|(id, ..)| has(*id));
        let fields = fields.map(|(_, place, entry)| (place, None, 0, entry));
        let mut given: Vec<_> = buttons.chain(tools).chain(fields).collect();
        let mut switches: Vec<SwitchOf> = Vec::new();
        for switch in given.iter().filter_map(|(_, switch, ..)| *switch) {
            if !switches.contains(&switch) {
                switches.push(switch);
            }
        }
        given.sort_by_key(|(place, switch, rank, _)| {
            let of = switch.and_then(|of| switches.iter().position(|each| *each == of));
            (place.group, place.order, of, *rank)
        });
        let (mut usual, mut table) = (Vec::<ToolbarSlot>::new(), Vec::new());
        let (mut group, mut whole) = (None, Vec::<(SwitchOf, usize)>::new());
        for (place, switch, _, entry) in given {
            // A switch is one entry, at the place of its first.
            let first = switch.and_then(|of| whole.iter().find(|(its, _)| *its == of));
            if let Some(Entry::Buttons(all)) = first.and_then(|(_, at)| table.get_mut(*at)) {
                if let Entry::Buttons(more) = entry {
                    all.extend(more);
                }
                continue;
            }
            if group.is_some_and(|group| group != place.group || place.apart) {
                usual.push(ToolbarList::DIVIDER.into());
            }
            group = Some(place.group);
            whole.extend(switch.map(|of| (of, table.len())));
            usual.extend(entry.names().into_iter().take(1).map(ToolbarSlot::from));
            table.push(entry);
        }
        // Two names of one thing are one entry, as in the menu Tools; without an icon its button would
        // be blank.
        let held = |id: &str| self.checks().any(|(_, check)| check.tool() == Some(id));
        let tools = (self.tools()).filter(|(_, tool)| tool.toolbar.is_none() && !held(tool.id));
        let tools = tools.filter_map(|(_, tool)| {
            let command = commands().find(|spec| spec.id.as_str() == tool.id);
            match command {
                Some(spec) if spec.toolbar.is_some() => None,
                Some(spec) => Some(Entry::Command(spec.id, tool.icon)),
                None => Some(Entry::Tool(tool.id, tool.icon, false)),
            }
        });
        let bare = |id: &&str| {
            let tool = |(_, tool): (_, &crate::ToolSpec)| tool.id == *id && tool.toolbar.is_none();
            self.tools().any(tool)
        };
        let checks = self.checks().map(|(_, check)| {
            let spec = check.spec();
            Entry::Check(spec.id, spec.icon, check.tool().filter(bare))
        });
        let own = commands().filter_map(|spec| Some(Entry::Command(spec.id, spec.own_icon()?)));
        let rest: Vec<_> = tools.chain(checks).chain(own).collect();
        for entry in rest {
            let blank = match &entry {
                Entry::Command(_, icon) | Entry::Tool(_, icon, _) | Entry::Check(_, icon, _) => {
                    *icon == Icon::NONE
                }
                _ => false,
            };
            let names = entry.names();
            let known = |its: &Entry| its.names().first() == names.first();
            if !blank && !table.iter().any(known) {
                table.push(entry);
            }
        }
        table.extend(has(UNITS).then_some(Entry::Units));
        (usual, table)
    }

    /// Whether the command runs without its button: by a menu, a key or as the window's Undo or Redo.
    fn reached(&self, spec: &Spec) -> bool {
        let undoes = self.undoes().into_iter().flatten();
        let mut undoes = undoes.map(String::as_str);
        spec.menu.is_some()
            || spec.chord.is_some()
            || !spec.also.is_empty()
            || undoes.any(|id| id == spec.id.as_str())
    }
}

impl Session {
    /// The registrar's way: the lists the program gives.
    pub(crate) fn set_toolbars(&mut self, toolbars: Toolbars) {
        self.toolbars = toolbars;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::{
        Command, CommandId, Edges, Error, Icon, MenuId, MenuPlace, NoOutput, NoSettings,
        PointerEvent, PointerShape, Reply, RunContext, Tool, ToolContext, ToolSpec, ToolbarPlace,
    };

    /// a list as the settings keep it, an id nobody has in it, comes back as it was.
    #[test]
    fn a_stored_list_comes_back() {
        let stored = json!({
            "left": [{ "id": "app.open" }, { "id": "divider" }, { "id": "acme.later" }],
            "right": [{ "id": "units" }, { "id": "acme.viewing", "fixed": true }],
            "off": ["view.mirror", "acme.gone"]
        });
        let read: ToolbarList = serde_json::from_value(stored.clone()).expect("a list");
        assert_eq!(read.right[1], ToolbarSlot::fixed("acme.viewing"));
        let written: Value = serde_json::to_value(&read).expect("JSON");
        assert_eq!(written, stored);
        let empty: ToolbarList = serde_json::from_value(json!({})).expect("a list");
        assert_eq!(empty, ToolbarList::default());
    }

    /// A command that does nothing, with the spec it is given.
    struct Plain(Spec);

    impl Command for Plain {
        type Settings = NoSettings;
        type Output = NoOutput;

        fn spec(&self) -> Spec {
            self.0.clone()
        }

        fn run(&self, _: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
            Ok(NoOutput {})
        }
    }

    /// A tool that says no place on the toolbar.
    struct Idle;

    impl Tool for Idle {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                id: "test.tool",
                chord: None,
                icon: Icon("M0 0H1"),
                toolbar: None,
                shape: PointerShape::default(),
            }
        }

        fn pointer(&mut self, _: &mut ToolContext<'_>, _: &PointerEvent) -> Reply {
            Reply::Ignored
        }
    }

    /// each row of what is told, and nothing of a list that names all. A tool that declares no button
    /// can be named, for it has an icon.
    #[test]
    fn the_remarks_say_what_is_lost() {
        let mut r = Registrar::new();
        let bare = |id: &'static str| Spec::new(CommandId::new(id));
        let button = |id| bare(id).toolbar(ToolbarPlace::new(1, 0), Icon("M0 0H1"));
        let in_menu = |spec: Spec| spec.menu(MenuPlace::new(MenuId::Tools, 1, 0));
        let of = SwitchOf {
            owner: "test",
            name: "test-views",
        };
        let specs = [
            in_menu(button("test.listed")),
            in_menu(button("test.ready")),
            in_menu(button("test.draft")).one_of(of, 0),
            in_menu(button("test.proof")).one_of(of, 1),
            in_menu(button("test.later")),
            button("test.lost"),
            button("test.undo"),
            bare("test.redo"),
            in_menu(bare("test.bare")),
            Spec::new(PAGE_GO),
            Spec::new(UNITS),
        ];
        for spec in specs {
            r.command(Plain(spec)).expect("the command registers");
        }
        (r.tool(Box::new(|| Box::new(Idle)))).expect("the tool registers");
        r.edges(Edges {
            undo: Some(["test.undo", "test.redo"].map(str::to_string)),
            ..Edges::default()
        });
        let list = |left: &[&str], right: &[&str], off: &[&str]| ToolbarList {
            left: left.iter().map(|id| (*id).into()).collect(),
            right: right.iter().map(|id| (*id).into()).collect(),
            off: off.iter().map(ToString::to_string).collect(),
        };
        let all = ["test.listed", "test.ready", "test.proof", "test.later"];
        let whole = list(&all, &["test.lost"], &["test.undo", "page"]);

        let left = ["test.listed", "divider", "test.ready", "test.draft"];
        let more = ["divider", "test.nobody", "test.bare"];
        let right = ["test.tool", "test.proof", "test.listed"];
        let off = ["test.ready", "test.lost", "test.undo", "test.gone"];
        r.toolbar(None, list(&[&left[..], &more].concat(), &right, &off));
        r.toolbar(Some("test.view"), whole.clone());
        let remarks = r.toolbar_remarks();
        // Of each the list and the id it names.
        let named = remarks.iter().map(|remark| {
            let (list, what) = remark.split_once(": ").expect("a list");
            (list, what.split('`').nth(1).expect("an id"))
        });
        let of_view = "the toolbar of the arrangement `test.view`";
        let usual = [
            "test.ready",
            "test.nobody",
            "test.bare",
            "test.proof",
            "test.listed",
            "test.later",
            "test.lost",
            "page",
        ];
        let usual = usual.map(|id| ("the toolbar", id));
        assert_eq!(
            named.collect::<Vec<_>>(),
            [&usual[..], &[(of_view, "test.view")]].concat()
        );

        r.arrangement("test.view", Vec::new()).expect("its own");
        r.toolbar(None, whole);
        assert_eq!(r.toolbar_remarks(), Vec::<String>::new());
    }
}
