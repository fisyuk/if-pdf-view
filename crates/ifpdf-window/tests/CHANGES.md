# Changes of what a program above is given

A section for each number, the newest first: what was, what is and what to write instead. A program is built on one commit of this repository; the number says whether the next one needs anything of it. The digest of the form stands beside this list, in `form.txt`.

The number is of what `ifpdf_window` has under its own name and of its module `testing`. What a guest declares and answers has a number of its own, in `crates/ifpdf-view-extension/CHANGES.md`. What is hidden from the docs, `for_view` among it, is ifPDF View's alone and may change with every commit.

As a rule this only grows. A type with a default is written with `..`, and a `match` on an enum of it has an arm `_`.

## 0.11

**A person puts together their own toolbar**, of a program above too. It was the program's list or the declarations alone. A program writes nothing for it; what it has to look at:

- Settings has a tab Toolbar with two lists, what is on the toolbar and what is not, and the menu Window has Customize Toolbar…. A program with nothing a toolbar can have has neither, nor Show Toolbar. One that has a tool, a quality control tool or a command with `for_toolbar` and no button had no Show Toolbar; it has all three now, while its window looks as before until a person puts something on.
- `ToolbarSlot::fixed` holds for the person too: they cannot move or take off a fixed entry. What stands between it and its edge they can only take off and put back to its place. What is not held so, they change as they like. Fix what must stay.
- The person's list is kept with the settings under the name of the toolbar, one for `Program::toolbar` and one for each `Program::toolbar_in`. An entry a later version of the program adds comes to it beside its neighbor in the program's list.
- `ToolbarList::SPACE`, the id `space`, is free room in the person's list. In a program's list it has no effect.
- `Spec::for_toolbar` gives a command an icon for the person's toolbar alone: it is offered in Settings and stands on no toolbar until they put it there.
- `Session::toolbar_list` gives the ids in their order from left to right, the person's changes in them, and no longer the `ToolbarList` of the program. Where a program read `left` and `right` of it, it keeps the list it gave itself.
- `Base` has four commands more: `toolbar.place`, `toolbar.remove`, `toolbar.restore` and `toolbar.customize`.
- A right press on the toolbar, on macOS a press with Control too, and the menu key at a button of it open a menu: Remove … from Toolbar, Customize Toolbar… and Hide Toolbar. A press with Control over a button pressed the button.
- The Settings window is wider, 1056 for 880, for the tab; a stored picture of it changes.

## 0.10

**A text typed by half now comes before every command.** A person typed "Cut" over "Knife" and chose a command without Enter: by a key of a character the command read "Cut", by a menu, a function key or a screen reader's press it read "Knife". Now the field's own command runs first on every road, then the person's, and the focus stays in the field. So it is in a panel, in its own window and in the middle of the window, and a text typed in one window of a document comes before a command of its other windows. The items of the Edit menu, and the program's Undo and Redo, take nothing.

A field that Enter alone enters (an `Entry` with `entered`) is no exception in a panel: its command comes without the mark, as at Tab, and now before every command. Keep that text and show it again, or it is gone from the field. In Settings such a field keeps its text, and its command does not come.

A program writes nothing for it. What it may have to look at is a button that waits for a value to be whole. After "abc" in a `Number` the part hears the text before the button's command, so it can hold that back:

```rust
"acme.size" => self.size = typed_of(&settings["value"]), // `Typed::Text` where it is no number
"acme.cut" if matches!(self.size, Typed::Text(_)) => {}  // returns: the field's own message stands
"acme.cut" => self.cut(),
```

A part that refuses in its own words has those in the message's place. An `Amount`, a `Count`, an `Entry` of a length and a `Field` of a number tell the part nothing of a text that is none: its button acts on the value the field had.

**A field of one line stands while it is typed in**, as one of several lines did: an item that appears beside it waits until the typing ends. It waits for nothing where the window shows another page by then: the text runs, and the panel is that of the new page. So a field whose value belongs to a page names that page in its `run`; without it the command takes the page shown by then.

**After a button that disappears by its own press** the focus goes to the nearest control of the panel that stays. Nothing to write.

**A folder for the save dialog.** `WindowRequest::SaveFileIn` is `SaveFile` with `folder`, an absolute path the dialog opens at. Do not ask the disk whether it is there: a folder that is gone refuses nothing.

## 0.9

A page can be shown at an angle. All of it is new; a program that sets no angle writes nothing.

- `Session::look` sets the orientation and the angle of a window's page together. `View::tilt` and `View::askew` give the angle, the second with the sides of the upright page; `View::device` the map from the page's default user space into the page as shown, turned with it.
- `Session::images_unsmoothed` says whether images are drawn there without the smoothing the file asks for, as the status line does.

## 0.8

- `Session::points_snap` says whether the points by which two linked files are aligned snap to edges, a setting kept with the others. Nothing of it was there before. A program without documents links no files and writes nothing.
- **The units are off the toolbar** unless a list names them. They stood at the right edge of every program that gives no list. To have them, name `ToolbarList::UNITS` in the list of `Program::toolbar`; the remarks no longer ask for them in the list or in its `off`. `view.units` with its menu item and its key, the setting and the units buttons of the panels are as they were.

## 0.7

**The toolbar as a list.** A program can say what stands on its toolbar, in which order, from the left and from the right edge, in place of where each button's own declaration puts it. What the list does not name is off the toolbar; its menu item and its key stay. A program that writes nothing is as it was.

```rust
let list = |right: Vec<ToolbarSlot>| ToolbarList {
    left: vec!["acme.open".into(), ToolbarList::DIVIDER.into(), "acme.turn".into()],
    right,
    off: vec!["acme.mirror".to_string()],
};
let program = program
    // The switch, by any of its commands, is the last thing at the right edge.
    .toolbar(list(vec![ToolbarSlot::fixed("acme.sheet")]))
    // Another one while this arrangement of the panels is in effect.
    .toolbar_in("acme.proof", list(vec!["acme.zoomed".into(), ToolbarSlot::fixed("acme.sheet")]));
```

- A name is the id of a command or a tool, or `ToolbarList::ZOOM`, `PAGE`, `UNITS`, `DIVIDER`. A switch is named by one of its commands: take one that is always there, for the switch of the modes `view.preview`.
- `Program::toolbar_remarks` says what a list loses or names in vain. Hold it in a test of the program, with all its extensions: `assert_eq!(program.toolbar_remarks(), Vec::<String>::new())`. The start writes the same sentences to the log and is refused by none.
- Without `page` in the list no page number can be typed in the window, for no menu item takes one. Of a program that shows documents the remarks ask for `page` in the list or in `off`.
- What is at the right edge stays there in a narrow window, and the left side gives way. The doc comment of `Program::toolbar` has the rule.
- `Registrar::toolbar`, `Registrar::toolbar_remarks` and `Session::toolbar_list` are what these stand on.

## 0.6

**File › Open Recent** in a program without documents. It was built and then dropped, for its rows ran a command such a program does not have. Now a program that says which files opened has it. It writes four things:

- `Window::files(command, endings)` with the ending of its own files among them; it has that call already. A row of the list runs this command with `path`, an array of its one file, as a drop of the file does.
- In its attendant, `cx.file_opened(path)`, the new call of `Attending`, when a file has opened or was saved under a new name; not for a file added to an open job or document, whose row would add it to whichever is open by then.
- Its command of files asks the disk for nothing, for a command runs on the window's thread, and a disk that is away would hold it: it keeps the paths, and a job looks at the files or reads them. In `ended`, `cx.take_back(window, "open.host")`, then for each file `cx.file_opened(path)` or `cx.refuse(window, Error::new("open.host").arg("name", …).arg("why", "not-found"))`. A window shows one message, so of several missing files the last one is named.
- Its opening command at `MenuPlace::new(MenuId::File, 0, 0)`: Open Recent stands at (0, 1), right after it.

The rest comes by itself: ten files, the newest first, folders in the titles where two share a name, `recent.json` in the program's own folder, two running copies that lose nothing, and Clear Menu. A program that writes none of this is as it was.

## 0.5

- `Session::comparison_ppi` says the resolution two files are compared at, a setting kept with the others. A program without documents compares nothing and writes nothing.
- **The Settings window.** The rows of `meter.ppi`, `app.deeper` and `app.deeper.reticle` moved from the tab `view` to the new tab `tools`. The window is 880 wide where it was 760, and 1010 where it was 860, in a program without documents too: a picture of it that a program keeps changes, so make it anew.

## 0.4

- `Session::simulation_status` answers the words of the status line with whether they stand on yellow (`text`, `warns`); it answered the words alone. Write `.text` where the words were taken. `profile_strip` and `close_profile_strip` are of the strip that says a print simulation is not by the file's own profile, and `set_free_top` is how much of the page's area lies under the strips. The window calls all four itself: a program without documents has no simulation and writes nothing.

## 0.3

- `Session::not_begun` says of a window that the file brought to it was refused before its opening began; the window then closes as one whose file did not open. The window calls it itself: a program above writes nothing.

## 0.2

- **The bench** holds more than Shift: `click_by`, `drag_by`, `hold`, `let_go` and `key_by` take `Mods` where they took `shift: bool`. Write `Mods::NONE` for `false` and `Mods::SHIFT` for `true`; `Mods::PRIMARY` is Command on macOS and Ctrl elsewhere, and `with` joins two.
- `Button`, which these calls take, is among what `ifpdf_window` has under its own name.
- `let_go` moves the pointer with the button held, as a mouse does: a canvas takes a move without the button for its release.
- **A canvas** ends a drag when the pointer comes back with the button up, so a test of its own that sends a move during a press gives it with the button, as `drag_by` does.
- `Registrar::page_canvas` puts a canvas over the page of a program that shows documents; a program without them has no page and writes nothing.
- **Where a file opens** is asked of a `Session` by `files_new` and `files_outside`, which took the place of `files_in` and `files_inside`. A program without documents never asked.
- `Session` also says which drawers a window has and how wide they are (`column`, `drawer_width`, `drawers_at_hand`, `drawers_offered`, `open_drawer`, `stands_among`), whether its tab is empty (`is_empty`, `empty_tab`) and what stands over its page (`page_canvases`, `page_document`).

## 0.1

The first number: nothing stood before it.

- **The start.** `Program::new(Identity)`, then `extension`, `window`, and `run`; `parameter`, `updates`, `with_reclaim` and `identity` beside them.
- **The window.** `Window::of(panel)` with the panel in its middle; `files(command, endings)`, the files dropped or handed over, all of one act in one run; `undo(undo, redo)`, the two lines of the Edit menu, a text field first; `state(panel)`, what stands at the right end of the status line.
- **The program's own part.** `Extension` and `Registrar`, `Attendant` with its `Turn`, jobs and `News`; `Attendant::closing` with `Closing`, `News::Closing` and `Attending::stay` for what is not put away yet; `Availability` with `Gray` and `AbsentRow` for commands that cannot run now.
- **The bench**, `testing::Bench`, with the feature `testing`.
