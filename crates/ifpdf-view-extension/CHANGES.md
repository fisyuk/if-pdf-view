# Changes of the interface for extensions

A section for each number of `INTERFACE`, the newest first: what was, what is and what to write instead. An extension is built against one number; before 1.0 View takes no other. What changed before the first section here is in the comments of the crate.

The promise behind it, in short (the crate's first page has it whole): a name that stands goes on standing and means what it meant; `Declaration`, `CommandDecl`, `ToolDecl`, `PanelFace` and the structures of `kinds` and `canvas` may get fields, so write them with `..` or by their function; an enum that is `#[non_exhaustive]` may get values and `Content` new kinds, so end a `match` on one with `_`.

## 0.56

The main button of a panel may stand beside a gray one. An extension that wants no such pair has nothing to do.

- **`Content::Line` with a `Content::MainButton` and a `Content::Button`**, in either order, stands wherever a main button may: in a panel, in the `head` or the `foot` of a `Pinned`, in a panel's own window, in a `Content::Group`. Both are as wide as their words, side by side from the left; where the panel is too narrow for that, one under the other, each as wide as its content. Alone the main button is as wide as the panel's content, as before.
- **Beside anything else it stops the extension**, as it does in a row, in a tool's options and in the status line. There is still one to a panel.

A button whose command is gray is now drawn off by View: a `Content::Button`, a `MainButton` and a `Press`, also of `tool.pick` and `check.pick` for a tool or a check that is gray. Nothing is to be written for it.

In a column of tabs a panel has no title line: its content begins right under the tabs, with the help button beside them. Its title is read in the tooltip of its tab.

## 0.55

A page can be shown turned by any angle. An extension that only maps places onto the screen by `Shows`, and draws marks in the page's own space, has nothing to do.

**What to write, or it does not build.** `Shows` has one more field: whoever writes one out in full, in a test as a rule, adds `tilt: None`, an upright page. In the JSON it is `null` there, and may be left out of what is read; all else an extension is told of an upright page is as it was. `FormatDecl` has one more as well: whoever declares a format adds `turns: false`, which says what stood before, and whoever takes `Request::Draw` apart ends the pattern with `..`.

- **`Shows::tilt`** is the angle, in degrees clockwise, and the two sides of the upright page. `device`, `stage` and `turn` are then those of the turned page, and `stage` is the box about it: a point inside it may lie past the page's edge, in a corner.
- **Who tests, holds or cuts a point by `stage`, sets a mapped one against what is told of the upright page (`Boxes`, `Held::home`), or reads a size off mapped corners, does it in the frame of the upright page.** Write `shows.sheet()` for `shows.stage`, `shows.page_device()` for `shows.device`, and take the point in by `shows.upright(point)` and out by `shows.tilted(point)`. Of an upright page all four give back what they have, to the last bit. A direction seen at a degrees counterclockwise stands at a + `degrees` in that frame.
- **A change of the angle** is told by `Request::Frame`, as another frame of a repeat is.
- **What is read from the file stays as it is upright**: areas, boxes, a finder's frame at home, rasters. A point under the pointer is read from the picture as it is seen. The crate's first page says it under "A page shown at an angle".
- **A page of a format of the extension's own** can be turned where its declaration says **`FormatDecl::turns`**: its reader then draws a page at any angle. `Request::Draw` has **`turn`** for it, degrees clockwise, −45 to 45; the raster is that of the box about the turned page, and the comment of `Draw` has the two formulas, its sides and where a point of the page lies in it. Of an upright page `turn` is 0, as where it is absent, and another number comes to no format that does not say `turns`: in its files the command that turns a page is gray.

## 0.54

How two linked pages lie on each other: of any size, and by how many points they were brought together. An extension that does not read or write a `LinkPair` has nothing to do.

**What to write, or it does not build.** `LinkPair` has two more fields: whoever writes one out in full adds `size: 1.0` and `points: 0`, which say what stood before. In the settings of `view.link` both may be left out.

- **`size`** is how much larger the other window's page is on this one's. A shown point of the other's page is mirrored, turned, **made `size` times as far from the page's corner**, then moved by `shift`. View aligns two files by points, and where their artwork is of another size this is not 1: an extension that draws by the pair and leaves it out draws at a wrong place. In a pair given to `view.link` it is 0.05 to 20; what is outside is refused.
- **`zoom`** stays the ratio of the two windows' zooms. The artwork is as large on the screen in both where it is 1 over `size`.
- **`points`** is how many whole points the two files lie on each other by now: 0, 1 or 2; 1 also where both are set and the place holds by A alone, 0 once the files are moved off them and for every link made another way. It is read only: in the settings it is taken and disregarded, so an answer can be given back as it is. Where the points stand is not told. A change of the count is told by `Request::Linked`, as any change of the link, also where the page does not move.

## 0.53

New kinds of content for a panel. An extension that wants none of them has nothing to do, but for two things: a literal `kinds::Rows` takes `..` over `Rows::new`, and a picture among the items of a `Row` in a short list, which was taken until now, stops the extension.

**A head and a foot that stay.** `Content::Pinned(kinds::Pinned { head, body, foot })` is the whole answer for a panel at `PanelPlace::Drawer`, `Source` or `Work`: the list in `body` scrolls, the head over it and the foot under it stay. `body` holds what the items of a `Content::List` do, the one long list among them; `head` and `foot` hold anything a panel does but a long list. Anywhere else it stops the extension.

- **The heights.** Each end is as high as its content: the head at most half of the column, the foot at most half of what the head leaves. What is higher scrolls within itself. The title of the panel with its help button is the first line of the head and scrolls with it there.
- **Over a new answer** the list keeps its scroll, and what did not change in the head and the foot is not made anew: a filter keeps its focus and its half typed text as the total beside it changes. Give the head and the foot **the same number of items each time**, a button off rather than gone: with another number they go to their top.
- **Answer with `Pinned` always**, with words in `body` where there is nothing to list: a change between it and a `List` builds the panel anew.
- A filter in the head is a `kinds::Entry` that takes words: it runs at Enter and as the focus leaves it.

**A second line in a row.** `Content::TwoLines(kinds::TwoLines)`, written over `TwoLines::new(name)`: an item of a `Row`, the name and under it `more` in gray, each cut with "…". Without `more` the name stands at the middle of the same height. A screen reader hears the name, then the line under it.

- **In a long list the list says it**: `kinds::Rows` has the field `lines`, `RowLines::One` by default, `RowLines::Two` for rows of 42. `TwoLines` in a list of `One` stops the extension, for its words would be cut in half. A short list needs nothing.
- **Beside it** a `Toggle` whose label is the same as the `name` draws its box alone, and a screen reader still hears the label; a `Count` has its own width and not half of the row; a `Note` is cut and never goes under the name.

**A picture in a row of a long list.** `Content::Picture` among the items of a `Row` that answers `Request::Rows`: as high as the words of the row, as wide as its `ratio` says. It is still: a press on it is the row's, `Request::Picture` tells nothing of it, and its `id` may repeat. Give a small image, and the same one until it changes. In a row of a short list, or deeper in a row, as in a `Line`, it stops the extension.

**The main button of a panel.** `Content::MainButton(kinds::MainButton)`, written over `MainButton::new(label, run)`: what one opens the panel for, blue and as wide as the panel's content. `Content::Button` stays as it is, gray.

- **One to a panel.** A second one stops the extension, also in a closed group: two main ones are none.
- It is an item of its own, in a panel, in the `head` or the `foot` of a `Pinned`, in a panel's own window, in a `Content::Group`. In a row, a `Line`, a tool's options or the status line it stops the extension.
- **While there is nothing to do, or the work goes on, leave it there with `enabled: false`**, with other words if you like: it changes in place and keeps the focus. Enter in a field of the panel does not press it.

**A choice, a number and a text side by side.** `Content::Controls(kinds::Controls { controls })` holds controls that belong together, each a `kinds::Control`: `Pick`, `Number`, `Words`, written over their `new`. They stand on one line where all fit whole, else on two, else each on its own. By itself in a panel, in a `Content::Group`, or as an item of a `Row` of a short list, of a tree too; anywhere else, in a row of a long list among them, and with no control it stops the extension.

- **A label is heard and not drawn.** `Number::before` is a short word drawn before the field, "C" or "from", and is not heard: say it in the `label` too.
- **A number typed by half reaches the command.** At `key` stands a number, or the text itself as a string where it is no number, is outside `range`, or is empty. So the command's `settings` schema names both types at `key`: `{ "type": ["number", "string"] }`. Keep the text, answer with `Typed::Text`, and take the rule for not finished. View tells the person why; a text shown already runs nothing anew.
- **Of a `length`** the unit stands at the unit's key beside a number. Beside a text that key is as `run` has it: the text holds the unit too.
- `Words` takes any text, an empty one too. With `rows` it has a list, and a row of it runs its own.

## 0.52

A native extension lays its own picture on the page in the document window, with a border one moves by the mouse. Nothing that stood changed: an extension builds without one line changed, a canvas in a panel too.

**The canvas over the page.** `Registrar::page_canvas(name, make)` of `ifpdf-view-commands` registers the part that draws it, one for each extension, in its own part; `make` is called for each document window. The module `canvas`, "Over the page", has the form and an example.

- `Place::page` says where the page is, `Act::Placed` that it is elsewhere; `Place::on_page` and `Place::from_page` take a point to the page and back. In a panel there is no page.
- `Layer::over` with `Over::Page` binds a layer to the page, `Layer::cut` shows a part of a layer; `Canvas::areas` names where the mouse is the canvas's. The last two work in a panel too: an area gives its shape of the pointer there.
- A `match` on `Act` that ends with `_`, and a `Canvas` and a `Layer` written with `..`, as the crate's first page asks, build as they are.

**If you have a tool.** Where a canvas lies over the page and its area is under the pointer, a press is the canvas's, unless it would take hold of something of the tool's. Without a word from the tool its pointer says so: a hand, the arrows of a move and those of an edge. A tool whose pointer does not tell this, or that has something begun that is ended by a press anywhere, declares `ToolDecl::claims` and answers `Request::Claims` by `Response::Claims`.

## 0.51

A panel one works in says one short word of itself and whether it is read in a wide column. An extension with no arrangement of its own has nothing to do but for a literal `PanelFace`, below.

**An arrangement with a panel `Work` looks otherwise, with nothing to write.** Where an arrangement you declare (`Declaration::arrangements`) has at least one panel `PanelPlace::Work`, whichever extension's, its drawers stand at the right of the page from now on, as tabs with words, and one of them is always open. The icons at the left are not there. Before it every arrangement had them. Every other arrangement and View's own window stay as they were.

**The face of a panel.** `PanelFace` has two fields more, both left out of the JSON where there is nothing to say:

- `word`: a message of your own texts, one short word for the tab; without it the tab has the panel's title. A key with no message in your English table refuses the extension.
- `wide: true`: a table or a picture, read in a wide column. How wide it is is View's, and then the person's.

**What to write, or it does not build.** A literal `PanelFace { icon }` needs `..Default::default()`. `PanelFace::new(icon)` stays; write over it with `..`.

**To look at in such an arrangement.**

- `panel.show` with `shown: false` shuts nothing of the panel that stands, for one always does. Open another one in its place.
- A panel that waits for its tool stays kept when another tool is taken: the first of the others stands till then.
- Nobody opens the first panel for you to begin with, and you need not: the first one offered stands.

**With several files in a window** `Request::Panel` may be asked for a file whose own `Offered` is no: the panel stays for the file beside it, and nothing moves as the person goes from one to the other. Answer with what there is to say of that file, or with nothing. For the tab Differences itself you are asked neither; there the panel stands empty.

## 0.49

Two things are new, and nothing that stood has changed: an extension that wants neither has nothing to do.

**A list in Objects.** The layers of the document stand in the drawer `view.objects` now, above the objects of the page, and no longer in the side panel; only a drawing of lines made by an extension keeps them there. `PanelPlace::Structure` puts a panel's content into that drawer's view Structure, in place of View's own list: see "The list of Structure" in the crate's document. One panel in the program may have it, of a built-in extension or a module. `panel.show` with its id opens the drawer on that view.

**The row of a layer.** `Content::LayerRow { layer, fold, count, selected, run, hover, tree }` is View's own row of a layer, with its eye, printer, name, marks and menu, good in the rows of that place alone. Do not draw a layer's row yourself there.

**To look at.** A layer chosen by a click is the command `layer.select`; the eye is worked by Space, no longer by Enter. A copy of a repeat with full rows and columns is a row that does not unfold in View's list, and `objects.select` of an object inside one chooses the copy; `objects.view` with `{ "view": "imposition" }` shows such repeats.

## 0.48

The extension of a format reads the files beside the opened one, and a document of pages is described anew without its file read again. An extension with no format of its own changes nothing. One with a format adds the fields below, and looks and acts the same.

**What to write, or it does not build.**

- `Request::Describe` has one more field, `answer`: what the last `Effect::RemakeFile` of the document gave. One that gives no answers writes `Request::Describe { format, length, .. }`.
- `Sheets` has one more field, `about`, and `Sheet` one more, `anchor`: `about: None` and `anchor: [0.0; 2]` say what stood before. Their JSON may leave both out.

**Files beside the opened one.** In `Describe`, `Query::FilesBeside` lists the files of the same folder that have the format's endings, and `Query::FileOf` tells the length and the time of one; in `Make`, `Query::FileNamed` finds one by its exact name. `Reach::read` reads it by its number, and fails with `GONE`, `CHANGED` or `REFUSED` where it cannot, which ends no call. No path is told and no link followed.

**A file added by hand.** `Effect::AddFile` asks the person for one more file by the system's dialog, `Effect::RemoveFile` takes it away: the document is described anew with it.

**Described anew.** `Effect::RemakeFile` may come from a format that gives pages too. The instances that stand are asked again, the picture shown stays until the new one is whole, and `Sheet::anchor` holds its place on the screen where the page changes its size. `Query::About` gives back what `Sheets::about` said.

## 0.47

A native extension draws its own in a place of its panel and takes the pointer and the keys there. Nothing that stood changed: an extension builds without one line changed.

**The canvas.** `Content::Canvas { id, ratio, name }` stands where a `Content::Picture` may: in a section, a drawer and, by `WindowContent::picture`, in a panel's own window. `Registrar::canvas(panel, id, make)` of `ifpdf-view-commands` registers the part that draws it, in the own part of the extension (`Registrar::guest_module_with`). The module `canvas` has the form and an example.

**If you drag over a `Content::Picture`.** The picture stays as it is, and a picture that only shows needs nothing more. A program that drags gains by going over:

- A drag always ends. Where the pointer is taken away from a picture in a press, the extension is not told and goes on with a drag that is over; a canvas is told `Act::Cancel`, also where its drawer or its window closes under the press.
- The wheel goes on. A picture takes every turn of the wheel; a canvas takes those its part has a use for, and with the others the panel scrolls.
- A step of a drag is answered in its own event, with no command and no new image, and the texts, lines and states are in View's own look.

## 0.46

An extension says what a thing is, and where it stands and how it looks is View's. Everything that stood goes on standing: an extension builds without one line changed and looks and acts the same. Go over when you touch a place anyway; old and new stand side by side in one file.

**Panels.** `PanelPlace` has three values more, each with a `PanelFace` in place of an `Icon`.

- `PanelPlace::Drawer(icon)` said a side and a form. It stays. Write `PanelPlace::Source(PanelFace::new(icon))` for a list one picks from, `PanelPlace::Work(PanelFace::new(icon))` for a panel one works in for a while. A long list (`Content::Rows`) is good in both.
- `PanelPlace::Side` said a side. It stays. Write `PanelPlace::Detail(PanelFace::default())` for what there is to say of the thing chosen and what one sets of it.
- A `PanelDecl` was written in full. It still may be. `PanelDecl { contexts, ..PanelDecl::new(id, place) }` says what differs; `OwnWindow::new(command)` is its window.
- `PanelPlace`, `PanelContext` and `PlacePoint` are `#[non_exhaustive]` now. A `match` on one of them without `_` no longer compiles: add `_`. With none, nothing to do.

**Panels brought before the person.** The commands `window.drawer`, `window.side`, `window.section` and `window.section.fold` stay. `panel.show` with `{ "id": …, "shown": true or false }` does it whatever the form of the panel, and a second call changes nothing. In place of reading the arrangement, `Session::in_sight(window, id)` of `ifpdf-view-commands` says whether the panel is before the person.

**Places.** The numbers stay, each with a name beside it that holds the number:

- `MenuPlace { menu, group, order }` in a group of your own: `MenuPlace::mine(menu)`. For a place among View's own groups there is no new name.
- `ToolbarPlace { group, order, apart, yields }`: `ToolbarPlace::navigate()`, `measure()`, `view()` or `mine()`, each with `.importance(…)` in place of `yields`.
- `Place { point, id, after }`: `Place::behind(point, id, after)`.
- `SettingsPlace::Page`, `Tab`, `Color`: `SettingsPlace::OF_EXTENSION`, `OF_PROGRAM`, `OF_COLORS`.

**Windows and pop-ups.**

- `WindowContent { above, beside, status, … }`: `WindowContent::new(title)` with `.picture(…)`, `.controls(…)`, `.details(…)`, `.state(…)`.
- `Popup { width: 260.0, … }` and `{ width: 352.0, … }`: `Popup::short(rows, target)` and `Popup::long(rows, target)`.

**Kinds of content.** The module `kinds` has a structure for each kind that named a side, a width or paleness; it turns into the kind by `.into()`, and the JSON is that of the kind. The kinds themselves stay as they were.

| Was and stays | By its meaning |
|---|---|
| `Content::Row { dimmed, … }` | `kinds::Row { state: RowState::…, … }` |
| `Content::Heading { right, button, … }` | `kinds::Heading { count, action, … }` |
| `Content::Places { right, … }` | `kinds::Places { actions, … }` |
| `Content::Facts { right, … }` | `kinds::Facts { count, … }` |
| `Content::Group { side, … }` | `kinds::Group { control, … }` |
| `Content::Bar { last, under, … }` | `kinds::Bar { extra, more, … }` |
| `Content::Entry { wide, … }` | `kinds::Entry { holds: Holds::…, … }` |
| `Content::Rows { height: 24.0, … }` | `kinds::Rows::new(id, count)` |
| `Content::Middle(text)` | `kinds::nothing(text)`, `kinds::coded(text)` |

**Functions.** `SettingsTabDecl`, `CheckDecl`, `SwitchDecl`, `SwitchPart`, `Invocation`, `Mark`, `Tag`, `Turn`, `ShowRow`, `TreeItem`, `Hover`, `LengthField`, `PickOption`, `EntryRow`, `Graph` and `GraphLine` have a `new` with what each cannot be without. Written in full they stay right: nothing to do.

**Comments put right, nothing to do.** `Content::Middle` is a text cut in its middle where it does not fit, not a gray line in the middle of its place. `depth` is a number of levels, not of pixels: in `Fold` the level of its row, 0 for one at the top of its list; in `Buttons` and `Places` how many levels in their line stands, that of the row, or one more where it stands under the row's text.
