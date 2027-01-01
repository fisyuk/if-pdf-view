# Changes of the interface for extensions

A section for each number of `INTERFACE`, the newest first: what was, what is and what to write instead. An extension is built against one number; before 1.0 View takes no other. What changed before the first section here is in the comments of the crate.

The promise behind it, in short (the crate's first page has it whole): a name that stands goes on standing and means what it meant; `Declaration`, `CommandDecl`, `ToolDecl`, `PanelFace` and the structures of `kinds` and `canvas` may get fields, so write them with `..` or by their function; an enum that is `#[non_exhaustive]` may get values and `Content` new kinds, so end a `match` on one with `_`.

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
