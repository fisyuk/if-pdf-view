---
covers: cmd:app.settings, tab:toolbar, cmd:toolbar.customize, cmd:toolbar.place, cmd:toolbar.remove, cmd:toolbar.restore, cmd:app.extensions, cmd:app.extension, cmd:app.method.add, cmd:app.method.kind, cmd:app.method.remove, cmd:app.files.new, cmd:app.files.outside, cmd:app.changed, cmd:app.lineweight, cmd:app.cache.disk.location, cmd:app.keys.set, cmd:app.keys.duplicate, cmd:app.keys.export, cmd:app.keys.import, panel:view.timing, panel:view.debug, cmd:app.display.profile
related: zoom-and-pages, deeper-zoom, inkspector, inks
words: customize toolbar, toolbar buttons, own toolbar, edit toolbar, add button, remove button, divider, separator, space, new tab, tabs, keyboard shortcuts, hot keys, hotkeys, key bindings, custom shortcuts, remap keys, shortcut set, import shortcuts, export shortcuts, share hot keys, ready sets, Prepress Viewer, Prepress Editor, Tool Letters, single-key shortcuts, DXF, background of DXF drawings, preferences, options, settings, language, units, cache, memory, anti-aliasing, edge smoothing, line weight, lineweight, line thickness, thick lines, thin lines, drawing lines, ink opacity, semi-opaque ink, process inks, CMYK in the ink list, simulation, timing log, program log, report a problem, debug, PDF bomb, display size, screen size, ruler, calibrate, DPI, extensions, plug-ins, plugins, add-ons, switch off a tool, hide a tool, hide a panel, turn off a panel, prepare on open, embedded profiles, ICC profiles of CMYK objects, building tiles, tiles, render ahead, prerender, free memory, on close, close document, disk cache, disk space, delete cached tiles, disk cache location, cache next to the file, cache folder, ifpdf-cache, access rights, permissions, two copies, second copy, network drive, shared folder, server, printing methods, ink kind, opaque ink, open files in, files from other programs, file open and drop, drag and drop, open recent, this window, new window, front window, double click, when an open file changes, notify, reload at once, auto reload, mouse wheel, scroll wheel, wheel zoom, turn pages with the wheel, controls, mouse settings, explanation, tooltip, info icon, keyboard layout, German keyboard, French keyboard, AZERTY, QWERTZ, Dvorak, color tab, display profile, monitor profile, color management, proxy, environment variable, HTTPS_PROXY, certificate, check for updates, automatic updates, new version, settings lost, settings reset, settings file, damaged settings, open files, same tab, same window, Tools tab, comparison resolution
---
# Settings

The **Settings** window holds the application's settings in tabs: **View**, **Toolbar**, **Color**, **Tools**, **Controls**, **Log**, **Updates** (where View checks for updates itself), **Memory**, **Printing Methods** and **Extensions**. An extension may add a tab of its own after these, or have its settings open from its row on the **Extensions** tab.

{scene:settings-view}

## How to use

1. Choose {menu:app.settings} to open the window.
2. Click a tab and change a setting; it takes effect at once and is kept for the next launch.
3. To read what a setting does, point at the round “i” icon after it.
4. For settings that open from an extension's row, click the **Extensions** tab and then **Settings…** in that row.
5. To return to the list, click **‹ Extensions** above the settings.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Interface Language | The language of the menus, panels, windows and this help; the first row of the **View** tab. | **English**, **Русский** |
| Units | The unit of lengths in every window. | **Millimeters**, **Inches**, **Points** |
| Open Files | Where several files opened at once, and files from other programs, open: each in a tab, or each in a window of its own; an empty window takes the first. It does not change where one file from {menu:file.open}, **Open Recent** or a drop onto the page opens: that file replaces the document in the active tab. A file dropped on the row of tabs opens in a tab whatever is set. See {page:opening-a-file}. | **In a New Tab**, **In a New Window**; **In a New Tab** at first |
| Open Files from Other Programs | Where one file opened from outside View goes, as by a double click on it, a drop on the program's icon or another program. **In the Same Tab** or **In the Same Window**: it replaces the document in the window in front. **In a New Tab**: it opens in a tab of the window in front, and that document stays. **In a New Window**: an empty window takes it, the one in front or else the one last used; with none, a new window opens. An empty window takes the file with any choice. The words of this row follow **Open Files**; your choice stays. Several files opened together replace no document: each gets a tab or a window by **Open Files**. Files you select and open together in the Windows file manager are the exception: they arrive one by one, so with **In the Same Tab** or **In the Same Window** each replaces the one before, and the last to arrive stays. See {page:the-window}. | **In the Same Tab**, **In a New Tab**; with windows **In the Same Window**, **In a New Window**; a new tab or window at first |
| When an Open File Changes | What View does when another program saves the file of an open document. **Notify**: a strip over the page offers to reload. **Reload at Once**: the new version appears by itself, at the same place. See {page:opening-a-file}. | **Notify**, **Reload at Once**; **Notify** at first |
| Display Size | How large the display is, so that {cmd:view.zoom.natural} and 100 % show real size. The row names the display, with the size the system reports or the width your ruler gave; a yellow triangle marks a display for which the system gives no usable size, until a ruler gives it. To set the size, press **Calibrate…**, hold a ruler to the line shown under the row, type the length it shows into the field and press {key:Enter}: the line is hidden and the row tells the new size. **Done** hides the line. To return to the size the system reports, press **Calibrate…** again, then **Use the System's Size**. Your size is kept for this display alone, and used again when the window is on it. | a length in millimeters |
| Edge Smoothing | The smoothing of edges, at once in every open window and in new ones; the toolbar's button switches it off and on for one document, and its tooltip names that document's mode. **Off** is the fastest, **4 × 4** the smoothest. It does not act on DXF drawings. | **Off**, **2 × 2**, **4 × 4**; **2 × 2** at first |
| Line Weight in Drawings | How thick the lines of DXF drawings are shown, in screen pixels, the same at every zoom; at once in every open window and in new ones. **Auto** goes by the scale of the display: 2 pixels at 100 %, 4 at 200 %. See {page:opening-a-file}. | **Auto**, 1, 2, 3, 4, 6, 8 pixels; **Auto** at first |
| Process Inks in the List | Which process inks the {panel:view.inks} section lists, at once in every open window and in new ones. **From the File**: only those the file has. **Always All Four**: Cyan, Magenta, Yellow and Black are listed for every file; those it does not have are dimmed as not on the page. See {page:inks}. | **From the File**, **Always All Four**; **From the File** at first |
| Piece Size | The side, in screen pixels, of the square one drawing call asks; **Auto** chooses per page by its measured cost. A choice redraws the view. | **Auto**, or a size in pixels |
| Prepare on Open | **Off**: the page opens without waiting, and its tiles for up to 100 % are drawn in the background while the window rests; once they are done, a zoom from the whole page to 100 % shows the page at once and sharp a little later. **On**: the tiles are drawn before the page opens, so that this zoom is like that from the start; until then the page waits dimmed under **Building tiles…**, and **Open Now** opens it with what is ready. After you switch layers or embedded profiles, the tiles are drawn ahead again. See {page:opening-a-file}. | **On**, **Off**; **Off** at first |
| Inkspector Resolution, ppi | On the **Tools** tab. The resolution {tool:view.meter} reads at (on a DXF drawing, areas alone), and {check:view.coverage} checks the page at with **At Inkspector resolution** on. | 72 to 1200 ppi, 300 at first |
| Comparison Resolution, ppi | On the **Tools** tab. The resolution two files are compared at on the tab **Differences**. **Auto**: 300, less for a very large page. A higher value finds smaller differences and takes more time and memory. If a page is too large for your choice or the computer's memory, the {panel:view.differences} section says at how many ppi it was compared. See {page:differences}. | **Auto**, 150, 300, 600, 1200; **Auto** at first |
| Deeper Zoom | On the **Tools** tab. How many times closer than the view {cmd:tool.deeper} shows. | 2, 4, 8; 4 at first |
| Reticle | On the **Tools** tab. What marks the point in {cmd:tool.deeper}. | **Chevron**, **Crosshair** |
| Display Profile | On the **Color** tab. How every open window shows colors, at once. **Use**: they are converted to the profile of the display a window is on. **Ignore**: they are shown as sRGB, and the status line says so. Where the system converts colors to the display itself, the choice changes nothing; on macOS the row has no choice and says **Applied by the system**. See {page:the-window}. | **Use**, **Ignore**; **Use** at first |
| Embedded CMYK Profiles | On the **Color** tab. How files open. **Use**: a CMYK object whose embedded profile differs from the **Simulation profile** is converted to it. **Ignore**: its ink values stay as in the file. {menu:profiles.used} changes it for one document; files already open stay as they are. See {page:document-and-pages}. | **Use**, **Ignore**; **Use** at first |
| Ink Opacity | On the **Color** tab. How an ink that covers in part is shown, at once in every open window and in new ones. **Simulation**: it covers by its opacity, mixed as light. **Simple**: it covers fully or not at all. See {page:inks}. | **Simulation**, **Simple**; **Simulation** at first |
| Wheel, Shift + Wheel, ⌘ + Wheel (Ctrl + Wheel on Windows and Linux) | In the **Mouse** part of the **Controls** tab. What the mouse wheel does alone, with Shift and with Cmd or Ctrl: move the page up and down, move it left and right, zoom, or turn pages. With Shift and with Cmd or Ctrl the choice can also be **Off**: the wheel then does nothing while that key is held. **Pages** turns the pages while the whole height of the page is in view, and else moves the page up and down. These rows are for a mouse wheel; a trackpad moves the page and zooms with Cmd or Ctrl. On Windows a trackpad follows these rows too, so two fingers zoom at first: to move the page with them, choose **Up and Down** in **Wheel**. On Windows, **Off** in the row with Ctrl may also switch off zooming by pinching on a trackpad. | **Up and Down**, **Left and Right**, **Zoom**, **Pages**, and **Off** with Shift and with Cmd or Ctrl; at first **Zoom**, with Shift **Pages**, with Cmd or Ctrl **Zoom** |
| Timing Log | Keeps a timing log of each file opened, for a report of a problem. The logs stay on this computer until you save or send a report. The log of a file not opened for 30 days is deleted; when all the logs take more than 64 MB, the oldest go. | on, off; on at first |
| Debug | Shows the {panel:view.timing} and {panel:view.debug} drawers in every document window; the switch is {cmd:app.debug}, on the **Log** tab. | on, off |
| Memory Cache | How much memory drawn tiles may take: a page seen before comes back from there at once. **Unlimited** is up to half of this computer's memory; the line under it says how much that is. While a PDF over 2 GB is open, the open files count in that half too, so the tiles get less, but at least 1 GB. When the system runs short of memory, View gives back all but 1 GB at first, then what no window shows. | 512 MB, 1, 2, 4 GB; 8 and 16 GB where that is under half of the memory; **Unlimited** on a computer with more than 8 GB, and there at first, else 1 GB at first |
| Disk Cache | How much disk space drawn tiles may take. A file you closed and open again is drawn from there only with {cmd:app.cache.free.disk} switched off. If you open the same files again and again, switch it off and choose a larger size here: they then show sooner. If you open different files all the time, leave it on. The tiles are kept on the disk compressed without loss. Their number is limited too, so **In use** may stay below the chosen size. **Clear** drops the tiles no window shows, in memory and on the disk. After **Clear**, or a smaller size, many files are deleted a few at a time: quitting does not wait for them, and the rest goes at the next launch. With a cache next to the files, this size counts for each folder by itself. | 1, 4, 16, 64 GB; 4 GB at first |
| Disk Cache Location | Where the disk cache is written. **System Folder**: in the system’s cache folder alone. **Next to the File**: in a folder beside each PDF you open. **Both**: in both places. Choosing **Next to the File** or **Both** switches {cmd:app.cache.free.disk} off. See below. | **System Folder**, **Next to the File**, **Both**; **System Folder** at first |
| On Close | What a closed document leaves in the caches, in two checkboxes. {cmd:app.cache.free}: the memory of its drawn tiles is returned to the system; switched off, they stay, so that the file opened again shows at once; switched on again, it also frees the tiles of the documents closed in the meantime. The document itself is freed either way. {cmd:app.cache.free.disk}: its tiles are deleted from the disk once its last tab or window closes, quitting View included, and the next opening draws the page anew, unless its tiles are still in memory; switched on, it also deletes at once, from the system folder, those of every file not open. What quitting had no time to delete, or a crash left, goes at the next launch. If you open the same files again and again, switch this checkbox off and give **Disk Cache** more space: they then show sooner. If you open different files all the time, leave it on. | on, off; on at first, both |
| Background (settings of DXF Drawings) | What DXF drawings are shown on, at once in every open drawing and in new ones. See {page:opening-a-file}. | **Black**; **White**; **White, Light Lines Darkened**. **Black** at first |
| Printing Methods | What each printing method gives its spot inks on the screen; see below. | **Not Set**, **Normal**, **Opaque**, **Semi-opaque** with 1 to 99 %; **Not Set** at first |
| Extensions | Which tools, checks, viewing modes and panels are in the windows, whether DXF drawings open and whether you can set ink opacity: a switch in each row. | on, off; on at first |

## Toolbar

On the **Toolbar** tab you put together your own toolbar. {menu:toolbar.customize} opens the tab. One toolbar serves all windows: it changes at once and is kept for the next launch.

{scene:settings-toolbar}

1. Drag a row from **Not on the toolbar** into **On the toolbar**; a line shows where it will stand.
2. Drag rows up and down in **On the toolbar** to order them: from top to bottom there is from left to right on the toolbar.
3. Drag a row back into **Not on the toolbar** to take it off.
4. Click **Add Divider** for a line between two groups, or **Add Space** for free room, and drag the new row into place.
5. To return to the toolbar as it was before your changes, click {cmd:toolbar.restore}.

- You can put on the toolbar its usual buttons, any tool or Quality Control check, {cmd:view.page.first}, {cmd:view.page.last}, {cmd:view.orientation.reset}, {cmd:repeat.on}, the **Zoom field**, the **Page field** and the **Units**. Buttons that are one switch, such as the view modes, make one row.
- Several spaces share the free room equally, and what stands after the last one is at the right edge. A divider next to a space, at an end or right after another divider is not drawn.
- From the keyboard, {key:Tab} comes to one row of each list, and {key:Up} and {key:Down} move between rows. While you hold Control and Cmd on macOS, Alt and Shift on Windows, Alt on Linux, they move the row itself, {key:Right} takes it off the toolbar and {key:Left} puts it on.
- The menu of a row, by a right click or the menu key, has **Move Up**, **Move Down** and **Remove from Toolbar** or **Add to Toolbar**.
- A right click on the toolbar, on macOS a click with Control held too, opens a menu: **Remove … from Toolbar** for the button under the pointer, {cmd:toolbar.customize} and **Hide Toolbar**. The menu key at a button of the toolbar opens it as well. The zoom and page fields keep the menu of a text field: take them off on the tab.
- A button you take off stays in its menu and on its hot key. Without the page field you cannot type a page number, and without the zoom field you cannot type or pick a percent.
- After your first change, the names of the blocks **Navigate** and **Measure** are gone from the toolbar.
- What a switched-off extension adds is not shown, and comes back to its place when you switch it on. A button that a later version adds waits in **Not on the toolbar**.
- In a narrow window the spaces shrink first, then buttons leave the toolbar.
- A toolbar with only dividers and spaces takes no room; {menu:toolbar.customize} brings you back to the tab.

## The cache next to a file

With **Disk Cache Location** at **Next to the File** or **Both**, View keeps the cache of a file such as job.pdf in the folder job.pdf.ifpdf-cache beside it. A computer that opens the same file takes the tiles from there instead of drawing them again. Another version of View may draw anew and keep its own beside them.

- On Windows and Linux View reads such a folder whatever the setting. On macOS it reads it only with **Next to the File** or **Both** chosen, for the system may ask for your permission.
- View uses the system folder where it cannot write beside the file or give its files there the PDF’s access rights, where a folder it has just made there shows as another user’s (as on some network shares), or where the server does not answer within 2 seconds. In the Flatpak, a file opened from the Open dialog or the file manager has its cache in the system folder.
- Each file View writes in such a folder gets the access rights that the PDF has when View opens it, so those who may read the PDF may read its tiles, whoever made the folder. Rights of the PDF changed later do not reach the files already there: delete the folder.
- Those who may list the folder see the names in it (the SHA-256 of the PDF, page numbers and resolutions), but no page.
- On Linux, where the PDF has an access list, a folder that View makes is open only to the person who runs it: another person’s View draws its own tiles.
- On a mounted network share the server decides who may read the tiles: they can be open even to someone who may not read the PDF. If that matters, choose the system folder.
- Tiles are looked up in the system folder first, then next to the file, so those written under an earlier choice still serve.
- View does not wait for the folder next to a file: it draws a page while it reads the tiles there, and takes whichever is ready first. So no page waits for a slow or silent share.
- Copy or rename the folder together with its PDF. You can delete it at any time: you lose nothing but time.
- With {cmd:app.cache.free.disk} ticked again, the cache in the folder of an open file is deleted when the file’s last tab or window closes.
- **Clear** also reaches the folders of the open files that View writes to. It deletes nothing in a folder View only reads, but the tiles there are not used until you open the file again. To be rid of them, delete the folder.
- What quitting had no time to delete in a folder next to a file is not deleted at the next launch: View returns to it when you open that file again with **Next to the File** or **Both** chosen.
- When the PDF changes, View deletes the tiles of its old version as it writes the new ones. A folder next to a moved or deleted PDF stays; delete it by hand.
- Whoever can write in the folder decides what View shows: give that right only to those who may change the PDF.

## Printing Methods

The **Printing Methods** tab lists View's methods — Offset, Gravure, Flexo, Letterpress, Screen Printing, Inkjet, UV Inkjet, Toner, Liquid Toner and Thermal Transfer — and your own, with the kind each one gives its spot inks. When a method's kind counts is told on the page {page:inks}.

- Each method starts at **Not Set**, so no picture changes until a kind is set for it.
- What was set stays in force. To take a method's kind off, pick **Not Set** from the list in its row. With the tool {page:ink-opacity} switched off on the **Extensions** tab, the rows have no list: press **Reset**. **Remove** takes out a method of your own.
- Methods are added, and their kinds chosen, while {page:ink-opacity} is on, as it is at first. Then type the name of your own method into **Add Method** and press {key:Enter}, and choose what a method brings from the list in its row: **Not Set**, **Normal**, **Opaque** or **Semi-opaque**.
- **Semi-opaque** starts at 50 %; type another percentage, from 1 to 99, into the field beside the list. The percentage is kept, and counts as **Not Set** while the tool is switched off.
- A method that an open document names and the list lacks has a row too. Where kinds can be chosen, it is kept once you choose what it brings.
- The list is kept for the next launch, and {cmd:window.arrangement.reset} leaves it as it is.

## Controls

The **Controls** tab holds what you control the program with, in two parts: **Keyboard**, your own hot keys for commands and tools, and **Mouse**, the three **Wheel** rows described above. The switch at the top of the tab chooses the part and stays in place while the list of keys scrolls. The tab opens with **Keyboard**, and the part you choose is kept until you quit View.

{scene:settings-controls}

The list in the **Keyboard** part holds everything a key can run, in groups, the tools first. A row has a name, a cell with its keys, or **Set…** where it has none, and, in a set of your own, ↺ where the keys differ from those of the **Standard** set.

1. To find a row, type its name into the field above the list, or press its keys there: a combination with Cmd or Ctrl, or a function key. {key:Escape} empties the field.
2. Click the cell of a row and press the new keys. {key:Escape} leaves the row as it was; {key:Backspace} leaves it without keys.
3. If the keys belong to another row, a line under the row says so. Click **Use Here** to move them, or **Cancel**.
4. To return to the keys of the **Standard** set, click ↺.

The **Set** list above the rows holds the **Ready sets** and, under them, **Your sets**. The ready sets are **Standard** and three more, the first two with keys that users of other prepress programs know:

- **Prepress Viewer**: function keys zoom and choose the {tool:view.hand} and the {tool:view.magnifier}, and Cmd or Ctrl with a digit shows one ink alone. To make room, some commands get other keys than in **Standard**, among them {cmd:view.zoom.natural}, {cmd:view.zoom.pixels}, {cmd:view.turn.clockwise} and, on Windows and Linux, {cmd:window.minimize}.
- **Prepress Editor**: letters for the {tool:view.hand} and the {tool:view.meter}, and more keys for {cmd:view.wireframe}, rotation and the first and last pages. The keys of **Standard** stay.
- **Tool Letters**: a single letter for each of {tool:view.hand}, {tool:view.meter}, {tool:view.tape}, {tool:view.gauge}, {check:view.coverage}, {check:view.break}, {check:view.barcodes}, {check:view.overlap}, {check:view.flexo}, {check:view.misregistration} and {cmd:repeat.on}.

**Duplicate** makes a copy of the chosen set. A ready set does not change: your first change of a key in it creates **My Set** with its keys and switches to it. **Rename…** and **Delete** work on your own sets alone, and **Delete** asks first if the set has changes. The chosen set works at once in every window, in menus, tooltips and help, and at the next launch.

Where a ready set, or your copy of it, gives a command or a tool a second key, that key has a row of its own, such as **Magnifier, second keys**. The list shows such a row only while the chosen set has it.

**Import…** and **Export…**, at the right end of the row of buttons under **Set**, carry a set to another computer or to a colleague. **Export…** saves the chosen set of your own to a JSON file and is dimmed for a ready set. **Import…** adds the set from a file beside your sets and switches to it; a name already taken gets a number.

One file serves macOS, Windows and Linux and any keyboard layout: the keys keep their places on the keyboard, and Cmd on macOS stands for Ctrl on Windows and Linux. The file holds the set's name and the keys that differ from those of **Standard**, and nothing about you or your computer.

After an import, a line under the buttons may say how many of the set's shortcuts do not work on this computer and name the first of their commands. Those shortcuts stay in the set, and an export writes them again. The same line says why an import or an export failed, for example that the file is not a set of keys or was saved by a newer {app:name}. Click **OK** to put the line away.

- Some keys cannot be given, and the row says why: {key:Escape}, {key:Tab}, {key:Space}, {key:Enter}, {key:Backspace}, the arrows and F10, Alt (Option) without Cmd or Ctrl, the keys that edit text in fields and those the system takes. A combination the **Standard** set already uses can be given, except the keys of {cmd:view.draw.stop} and, on macOS, of {cmd:window.minimize}: these commands keep their keys, and no other row can have them. On Windows and Linux, Ctrl+Alt with a character is refused too.
- The macOS menu bar shows only shortcuts with Cmd. Other keys, such as a single letter given to a tool, still work and show in tooltips and help.
- A hot key names the letter or sign marked on your keyboard: on a German or French keyboard too, press the key marked so. Menus, tooltips, help and this tab follow when you switch the keyboard layout.
- Where your layout types a sign of the **Standard** set only with Shift or another key held, or not at all, the command takes a key with another sign, and that sign is shown.
- Under a layout of another alphabet, such as Russian, the keys stay in their places on the US keyboard and are named so. Digits and function keys always stay in their places.
- Your own keys stay where you put them on the keyboard, and only their names follow the layout. If a key of the **Standard** set then falls on one of yours, yours wins, and that command has no keys until you give it some.
- On Linux the layout is followed in a Wayland session. Under X11 keys work and are named by their places on the US keyboard.
- The rows of an extension that is off are not shown, and their keys are free; they come back with the extension.
- {cmd:window.arrangement.reset} keeps your sets.

## Updates

On the **Updates** tab, **Check for Updates** chooses **Automatically** or **Only When I Ask**; **Check Now** checks at once. With **Automatically**, View checks once a day and also downloads the new version it finds, unless that version comes with a message for you to read first or Flatpak brings it. A new version is installed only when you say so.

View asks once whether to check automatically. Until you choose, it checks nothing by itself; if you close that window without an answer, **Only When I Ask** is chosen.

View reaches the update address through the proxy your system is set to use, or through the one named in an environment variable such as HTTPS_PROXY, which goes first. It also trusts the certificates your system trusts, such as your company's own. It does not ask for a proxy's name and password, so a proxy that requires them may stop the check; View then says why.

## Extensions

{menu:app.extensions} opens the **Settings** window at its **Extensions** tab. Each row has a name, a line on what it does and a switch:

- the tools {tool:view.meter}, {tool:view.tape}, {tool:view.gauge} and {tool:view.magnifier};
- the checks {check:view.coverage}, {check:view.break}, {check:view.barcodes}, {check:view.overlap}, {check:view.flexo}, {check:view.misregistration} and {cmd:repeat.on};
- the viewing mode {page:wireframe};
- the panels {panel:view.navigator}, {panel:view.document} and {panel:view.comments};
- DXF drawings: {page:opening-a-file};
- your own ink opacity and printing methods: {page:ink-opacity}.

Some rows have one switch for two functions: {check:view.barcodes} with its frame tool; {panel:view.document} and {panel:view.fonts}.

- The row of an extension with settings that have no tab of their own, such as **DXF Drawings**, also has the button **Settings…**, and the settings open in place of the list. **‹ Extensions**, or a click on the **Extensions** tab, brings the list back where you left it. An extension with several pages of settings has a button for each, named after the page.
- The button **Settings…** is dimmed while its extension is off.
- What you switch off leaves every window at once: its menu items, its toolbar button, its icon in {panel:view.quality}, its section or drawer, and its keys.
- A tool switched off while in your hand gives way to the {tool:view.hand}; a check switched off while on turns off; a viewing mode you switch off gives way to {cmd:view.preview}.
- Switched on again, it is back where it stood; a check or a viewing mode does not turn on by itself.
- The switches are kept for the next launch, and {cmd:window.arrangement.reset} leaves them as they are.
- An extension that stops on a failure stays stopped until View is closed. Its row here says so, warns that unsaved work in it may be lost and gives the reason. A message in the window says the same, for some extensions only when you next use them. If this repeats, switch it off.

## Timings and reports

- The {panel:view.timing} drawer, there only while {cmd:app.debug} is on, lists the latest actions on the document shown, newest first, with the time to the first picture, a covered screen and a sharp view.
- {cmd:log.window} shows the timing log line by line, with a filter by kind; {cmd:log.save} saves it as a file, never over a file open in View.
- The timing log also notes how each sending from the {cmd:help.report} window ended, for the report and for its PDF, and why when it failed. These lines hold none of the report's words and no email address.
- When {cmd:log.report} or {cmd:log.save} succeeds, the status line says "Saved:" and the name of the file until your next command. A save that fails gives a message instead, and that message goes once a later save succeeds.
- {cmd:log.report} saves a report of a problem as one zip file: the timing logs and a description of the system, with a copy of the file only when you ask for it. The report is of the document shown when you chose the command. If by the time you pick where to save that document has been closed, or another file has taken its place, nothing is saved and a window says so. The same file reloaded or opened again counts as the same document. If the file is too large to go into a zip, save the report without it.
- The timing logs hold times and numbers: no names, paths or text of your files. One of the numbers is made from the contents of the file, so the same file can be recognized by it.
- View also keeps a program log of its start, its end and its faults, whether **Timing Log** is on or off. It holds no names of your files and no text from them. A report sent or saved from the {cmd:help.report} window includes it; the zip that {cmd:log.report} saves does not. When View cannot start, its message tells where this log is.
- The {panel:view.debug} drawer gives quick settings for testing: the edge smoothing of the document shown, the piece size, the ring drawn around the view at rest and its order, the **Deeper Zoom Map**, the protection against PDF bombs, and the last action's times.
- **PDF Bomb Protection, all windows**, in the {panel:view.debug} drawer, is on at first: View refuses a file whose structure declares or unpacks to far more than its length accounts for, so that a small broken or harmful file cannot take all the memory. Most files of millions of pages or objects open with it on, though such a file can take gigabytes of memory. If View refuses a sound file for going beyond these bounds, choose **Off** and open the file again.
- The choice is kept for the next launch and acts at the next opening or reload; documents already open do not change. While {cmd:app.debug} is off, the protection is on. {cmd:app.debug.defaults} turns it on again. Some bounds stay even when it is off, such as the one on how deeply objects nest, so View still refuses some files.

## Good to know

- When two copies of View run at once, only the first uses the disk cache in the system folder. Until it closes, the other keeps its drawn tiles in memory and next to files alone, draws no pages ahead for a file unless it writes a cache next to it, and **In use** counts memory alone unless it writes a cache next to a file. After that it takes the system folder over by itself.
- If View cannot read the file that holds its settings, or a newer version of View saved it, View starts with the settings, key sets and panels of the first launch. A window says why and where the old file is: it is kept in the same folder under another name. If View cannot open or rename the old file, it leaves it as it is, and what you change before you quit is not kept; the next launch tries to read it again.
- The “i” icon also opens its explanation when {key:Tab} brings you to it. A click holds the explanation open until the next click, {key:Escape}, a turn of the wheel, your move to another control or the opening of another explanation; {key:Escape} then closes the explanation alone, not the window.
- On the **Controls** tab, one icon in the **Wheel** row of the **Mouse** part explains all three rows of the wheel. On the **Printing Methods** tab, the icon stands at the end of the line at the top.
- What depends on the current state stays in sight, with no icon: the memory and disk in use, what **Unlimited** stands for, and that an open document names a printing method. While you measure the display with a ruler, the instruction under the field stays in sight too.
- A number or a length typed in a field is applied when the window closes, as when you leave the field; a text that is no value of the field is dropped. While the window is open, such a text is named with the reason in the status line of the front document window. A name typed into **Add Method**, where the tab has that field, is added only by {key:Enter}; a command you give by a hot key or a menu leaves it in the field.
- {cmd:window.close} and most other hot keys with Cmd or Ctrl work with the cursor in a field; copy, cut, paste, select all, undo, redo and the keys that move the cursor and delete stay with the field. The find field in the **Keyboard** part of the **Controls** tab is different: it takes the other hot keys with Cmd or Ctrl, {cmd:window.close} included, to find their row.
