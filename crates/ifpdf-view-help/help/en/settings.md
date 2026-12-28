---
covers: cmd:app.settings, cmd:app.extensions, cmd:app.extension, cmd:app.method.add, cmd:app.method.kind, cmd:app.method.remove, cmd:app.files, cmd:app.files.inside, cmd:app.changed, cmd:app.lineweight, cmd:app.cache.disk.location, cmd:app.keys.set, cmd:app.keys.duplicate, cmd:app.keys.export, cmd:app.keys.import, panel:view.timing, panel:view.debug, cmd:app.display.profile
related: zoom-and-pages, deeper-zoom, inkspector, inks
words: keyboard shortcuts, hot keys, hotkeys, key bindings, custom shortcuts, remap keys, shortcut set, import shortcuts, export shortcuts, share hot keys, ready sets, Prepress Viewer, Prepress Editor, Tool Letters, single-key shortcuts, DXF, background of DXF drawings, preferences, options, settings, language, units, cache, memory, anti-aliasing, edge smoothing, line weight, lineweight, line thickness, thick lines, thin lines, drawing lines, ink opacity, semi-opaque ink, process inks, CMYK in the ink list, simulation, timing log, program log, report a problem, debug, PDF bomb, display size, screen size, ruler, calibrate, DPI, extensions, plug-ins, plugins, add-ons, switch off a tool, hide a tool, hide a panel, turn off a panel, prepare on open, embedded profiles, ICC profiles of CMYK objects, building tiles, tiles, render ahead, prerender, free memory, on close, close document, disk cache, disk space, delete cached tiles, disk cache location, cache next to the file, cache folder, ifpdf-cache, network drive, shared folder, server, printing methods, ink kind, opaque ink, open files in, files from other programs, file open and drop, drag and drop, open recent, this window, new window, front window, double click, when an open file changes, notify, reload at once, auto reload, mouse wheel, scroll wheel, wheel zoom, turn pages with the wheel, controls, mouse settings, explanation, tooltip, info icon, keyboard layout, German keyboard, French keyboard, AZERTY, QWERTZ, Dvorak, color tab, display profile, monitor profile, color management, proxy, certificate
---
# Settings

The **Settings** window holds the application's settings in tabs: **View**, **Color**, **Controls**, **Log**, **Updates** (where View checks for updates itself), **Memory**, **Printing Methods** and **Extensions**. The settings of an extension open from its row on the **Extensions** tab.

{scene:settings-view}

## How to use

1. Choose {menu:app.settings} to open the window.
2. Click a tab and change a setting; it takes effect at once and is kept for the next launch.
3. To read what a setting does, point at the round “i” icon after it.
4. For the settings of an extension, click the **Extensions** tab and then **Settings…** in the extension's row.
5. To return to the list, click **‹ Extensions** above the settings.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Interface Language | The language of the menus, panels, windows and this help; the first row of the **View** tab. | **English**, **Русский** |
| Units | The unit of lengths in every window. | **Millimeters**, **Inches**, **Points** |
| Files from Other Programs | Where a file opened from outside View opens, as by a double click on it, a drop on the program's icon or another program. **New Window**: an empty window takes it, the one in front or else the one last used; with none, a new window opens. Your document stays, and each of several files gets its own window. **Front Window**: a single file replaces the document in the window in front; several files opened together still get a window each, and replace no document. Files you select and open together in the Windows file manager are the exception: they arrive one by one, each replaces the one before, and the last to arrive stays. See {page:the-window}. | **New Window**, **Front Window**; **New Window** at first |
| File › Open and Drop | Where a file opens by {menu:file.open}, **Open Recent** or a drop onto a window. **This Window**: it replaces the document there. **New Window**: the window takes the file if it is empty; else a new window opens beside it and comes to the front. Several files opened together get a window each with either value. See {page:opening-a-file}. | **This Window**, **New Window**; **This Window** at first |
| When an Open File Changes | What View does when another program saves the file of an open document. **Notify**: a strip over the page offers to reload. **Reload at Once**: the new version appears by itself, at the same place. See {page:opening-a-file}. | **Notify**, **Reload at Once**; **Notify** at first |
| Display Size | How large the display is, so that {cmd:view.zoom.natural} and 100 % show real size. The row names the display, with the size the system reports or the width your ruler gave; a yellow triangle marks a display for which the system gives no usable size, until a ruler gives it. To set the size, press **Calibrate…**, hold a ruler to the line shown under the row, type the length it shows into the field and press {key:Enter}: the line is hidden and the row tells the new size. **Done** hides the line. To return to the size the system reports, press **Calibrate…** again, then **Use the System's Size**. Your size is kept for this display alone, and used again when the window is on it. | a length in millimeters |
| Edge Smoothing | The smoothing of edges, at once in every open window and in new ones; the toolbar's button switches it off and on in one window, and its tooltip names the window's mode. **Off** is the fastest, **4 × 4** the smoothest. It does not act on DXF drawings. | **Off**, **2 × 2**, **4 × 4**; **2 × 2** at first |
| Line Weight in Drawings | How thick the lines of DXF drawings are shown, in screen pixels, the same at every zoom; at once in every open window and in new ones. **Auto** goes by the scale of the display: 2 pixels at 100 %, 4 at 200 %. See {page:opening-a-file}. | **Auto**, 1, 2, 3, 4, 6, 8 pixels; **Auto** at first |
| Process Inks in the List | Which process inks the {panel:view.inks} section lists, at once in every open window and in new ones. **From the File**: only those the file has. **Always All Four**: Cyan, Magenta, Yellow and Black are listed for every file; those it does not have are dimmed as not on the page. See {page:inks}. | **From the File**, **Always All Four**; **From the File** at first |
| Piece Size | The side, in screen pixels, of the square one drawing call asks; **Auto** chooses per page by its measured cost. A choice redraws the view. | **Auto**, or a size in pixels |
| Prepare on Open | **Off**: the page opens without waiting, and its tiles for up to 100 % are drawn in the background while the window rests; once they are done, a zoom from the whole page to 100 % shows the page at once and sharp a little later. **On**: the tiles are drawn before the page opens, so that this zoom is like that from the start; until then the page waits dimmed under **Building tiles…**, and **Open Now** opens it with what is ready. After you switch layers or embedded profiles, the tiles are drawn ahead again. See {page:opening-a-file}. | **On**, **Off**; **Off** at first |
| Inkspector Resolution, ppi | The resolution {tool:view.meter} reads at (on a DXF drawing, areas alone), and {check:view.coverage} checks the page at with **At Inkspector resolution** on. | 72 to 1200 ppi, 300 at first |
| Deeper Zoom | How many times closer than the view {cmd:tool.deeper} shows. | 2, 4, 8; 4 at first |
| Reticle | What marks the point in {cmd:tool.deeper}. | **Chevron**, **Crosshair** |
| Display Profile | On the **Color** tab. How every open window shows colors, at once. **Use**: they are converted to the profile of the display a window is on. **Ignore**: they are shown as sRGB, and the status line says so. Where the system converts colors to the display itself, the choice changes nothing; on macOS the row has no choice and says **Applied by the system**. See {page:the-window}. | **Use**, **Ignore**; **Use** at first |
| Embedded CMYK Profiles | On the **Color** tab. How files open. **Use**: a CMYK object whose embedded profile differs from the **Simulation profile** is converted to it. **Ignore**: its ink values stay as in the file. {menu:profiles.used} changes it for one window; files already open stay as they are. See {page:document-and-pages}. | **Use**, **Ignore**; **Use** at first |
| Ink Opacity | On the **Color** tab. How an ink that covers in part is shown, at once in every open window and in new ones. **Simulation**: it covers by its opacity, mixed as light. **Simple**: it covers fully or not at all. See {page:inks}. | **Simulation**, **Simple**; **Simulation** at first |
| Wheel, Shift + Wheel, ⌘ + Wheel (Ctrl + Wheel on Windows and Linux) | In the **Mouse** part of the **Controls** tab. What the mouse wheel does alone, with Shift and with Cmd or Ctrl: move the page up and down, move it left and right, zoom, or turn pages. With Shift and with Cmd or Ctrl the choice can also be **Off**: the wheel then does nothing while that key is held. **Pages** turns the pages while the whole height of the page is in view, and else moves the page up and down. These rows are for a mouse wheel; a trackpad moves the page and zooms with Cmd or Ctrl. On Windows a trackpad follows these rows too, so two fingers zoom at first: to move the page with them, choose **Up and Down** in **Wheel**. On Windows, **Off** in the row with Ctrl may also switch off zooming by pinching on a trackpad. | **Up and Down**, **Left and Right**, **Zoom**, **Pages**, and **Off** with Shift and with Cmd or Ctrl; at first **Zoom**, with Shift **Pages**, with Cmd or Ctrl **Zoom** |
| Timing Log | Keeps a timing log of each file opened, for a report of a problem. | on, off |
| Debug | Shows the {panel:view.timing} and {panel:view.debug} drawers in every document window; the switch is {cmd:app.debug}, on the **Log** tab. | on, off |
| Memory Cache | How much memory drawn pieces may take: a page seen before comes back from there at once. **Unlimited** is up to half of this computer's memory; the line under it says how much that is. When the system runs short of memory, View gives back all but 1 GB at first, then what no window shows. | 512 MB, 1, 2, 4 GB; 8 and 16 GB where that is under half of the memory; **Unlimited** on a computer with more than 8 GB, and there at first, else 1 GB at first |
| Disk Cache | How much disk space drawn pieces may take. A file you closed and open again is drawn from there only with {cmd:app.cache.free.disk} switched off. If you open the same files again and again, switch it off and choose a larger size here: they then show sooner. If you open different files all the time, leave it on. The pieces are kept on the disk compressed without loss. Their number is limited too, so **In use** may stay below the chosen size. **Clear** drops the pieces no window shows, in memory and on the disk. After **Clear**, or a smaller size, many files are deleted a few at a time: quitting does not wait for them, and the rest goes at the next launch. With a cache next to the files, this size counts for each folder by itself. | 1, 4, 16, 64 GB; 4 GB at first |
| Disk Cache Location | Where the disk cache is written. **System Folder**: in the system’s cache folder alone. **Next to the File**: in a folder beside each PDF you open. **Both**: in both places. Choosing **Next to the File** or **Both** switches {cmd:app.cache.free.disk} off. See below. | **System Folder**, **Next to the File**, **Both**; **System Folder** at first |
| On Close | What a closed document leaves in the caches, in two checkboxes. {cmd:app.cache.free}: the memory of its drawn pieces is returned to the system; switched off, they stay, so that the file opened again shows at once; switched on again, it also frees the pieces of the documents closed in the meantime. The document itself is freed either way. {cmd:app.cache.free.disk}: its pieces are deleted from the disk once its last window closes, quitting View included, and the next opening draws the page anew, unless its pieces are still in memory; switched on, it also deletes at once, from the system folder, those of every file not open. What quitting had no time to delete, or a crash left, goes at the next launch. If you open the same files again and again, switch this checkbox off and give **Disk Cache** more space: they then show sooner. If you open different files all the time, leave it on. | on, off; on at first, both |
| Background (settings of DXF Drawings) | What DXF drawings are shown on, at once in every open drawing and in new ones. See {page:opening-a-file}. | **Black**; **White**; **White, Light Lines Darkened**. **Black** at first |
| Printing Methods | What each printing method gives its spot inks on the screen; see below. | **Not Set**, **Normal**, **Opaque**, **Semi-opaque** with 1 to 99 %; **Not Set** at first |
| Extensions | Which tools, checks, viewing modes and panels are in the windows, and whether DXF drawings open: a switch in each row. | on, off; on at first |

## The cache next to a file

With **Disk Cache Location** at **Next to the File** or **Both**, View keeps the cache of a file such as job.pdf in the folder job.pdf.ifpdf-cache beside it. A computer that opens the same file takes the pieces from there instead of drawing them again. Another version of View may draw anew and keep its own beside them.

- On Windows and Linux View reads such a folder whatever the setting. On macOS it reads it only with **Next to the File** or **Both** chosen, for the system may ask for your permission.
- Where View cannot write beside the file, or the server does not answer within 2 seconds, it uses the system folder. In the Flatpak, a file opened from the Open dialog or the file manager has its cache in the system folder.
- Pieces are looked up next to the file first, then in the system folder, so those written under an earlier choice still serve.
- Copy or rename the folder together with its PDF. You can delete it at any time: you lose nothing but time.
- With {cmd:app.cache.free.disk} ticked again, the cache in the folder of an open file is deleted when the file’s last window closes.
- **Clear** also reaches the folders of the open files that View writes to. It deletes nothing in a folder View only reads, but the pieces there are not used until you open the file again. To be rid of them, delete the folder.
- What quitting had no time to delete in a folder next to a file is not deleted at the next launch: View returns to it when you open that file again with **Next to the File** or **Both** chosen.
- When the PDF changes, View deletes the pieces of its old version as it writes the new ones. A folder next to a moved or deleted PDF stays; delete it by hand.
- Whoever can write in the folder decides what View shows: give that right only to those who may change the PDF.

## Printing Methods

The **Printing Methods** tab lists View's methods — Offset, Gravure, Flexo, Letterpress, Screen Printing, Inkjet, UV Inkjet, Toner, Liquid Toner and Thermal Transfer — and your own, with the kind each one gives its spot inks. When a method's kind counts is told on the page {page:inks}.

- Each method starts at **Not Set**, so no picture changes until a kind is set for it.
- What was set stays in force. To take a method's kind off, pick **Not Set** from the list in its row or, where the row has no list, press **Reset**. **Remove** takes out a method of your own.
- Methods are added, and their kinds chosen, when an extension lets you. Then type the name of your own method into **Add Method** and press {key:Enter}, and choose what a method brings from the list in its row: **Not Set**, **Normal**, **Opaque** or **Semi-opaque**.
- **Semi-opaque** starts at 50 %; type another percentage, from 1 to 99, into the field beside the list. The percentage is kept, and counts as **Not Set** while no extension lets you set it.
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

After an import, a line under the buttons may say how many of the set's shortcuts do not work on this computer and name the first of their commands. Those shortcuts stay in the set, and an export writes them again. The same line says why an import or an export failed, for example that the file is not a set of keys or was saved by a newer ifPDF View. Click **OK** to put the line away.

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

On the **Updates** tab, **Check for Updates** chooses **Automatically**, once a day, or **Only When I Ask**; **Check Now** checks at once. A new version is installed when you say so.

View reaches the update address through the proxy your system is set to use, and also trusts the certificates your system trusts, such as your company's own. It does not ask for a proxy's name and password, so a proxy that requires them may stop the check; View then says why.

## Extensions

{menu:app.extensions} opens the **Settings** window at its **Extensions** tab. Each row has a name, a line on what it does and a switch:

- the tools {tool:view.meter}, {tool:view.tape}, {tool:view.gauge} and {tool:view.magnifier};
- the checks {check:view.coverage}, {check:view.break}, {check:view.barcodes}, {check:view.overlap}, {check:view.flexo}, {check:view.misregistration} and {cmd:repeat.on};
- the viewing mode {page:wireframe};
- the panels {panel:view.navigator}, {panel:view.document} and {panel:view.comments};
- DXF drawings: {page:opening-a-file}.

Some rows have one switch for two functions: {check:view.barcodes} with its frame tool; {panel:view.document} and {panel:view.fonts}.

- The row of an extension with settings of its own, such as **DXF Drawings**, also has the button **Settings…**, and the settings open in place of the list. **‹ Extensions**, or a click on the **Extensions** tab, brings the list back where you left it. An extension with several pages of settings has a button for each, named after the page.
- The button **Settings…** is dimmed while its extension is off.
- What you switch off leaves every window at once: its menu items, its toolbar button, its icon in {panel:view.quality}, its section or drawer, and its keys.
- A tool switched off while in your hand gives way to the {tool:view.hand}; a check switched off while on turns off; a window in a viewing mode you switch off goes back to {cmd:view.preview}.
- Switched on again, it is back where it stood; a check or a viewing mode does not turn on by itself.
- The switches are kept for the next launch, and {cmd:window.arrangement.reset} leaves them as they are.
- An extension that stops on a failure stays stopped until View is closed. Its row here says so, warns that unsaved work in it may be lost and gives the reason. A message in the window says the same, for some extensions only when you next use them. If this repeats, switch it off.

## Timings and reports

- The {panel:view.timing} drawer, there only while {cmd:app.debug} is on, lists the latest actions in the window, newest first, with the time to the first picture, a covered screen and a sharp view.
- {cmd:log.window} shows the timing log line by line, with a filter by kind; {cmd:log.save} saves it as a file, never over a file open in View.
- The timing log also notes how each sending from the {cmd:help.report} window ended, for the report and for its PDF, and why when it failed. These lines hold none of the report's words and no email address.
- When {cmd:log.report} or {cmd:log.save} succeeds, the status line says "Saved:" and the name of the file until your next command. A save that fails gives a message instead, and that message goes once a later save succeeds.
- {cmd:log.report} saves a report of a problem as one zip file: the timing logs and a description of the system, with a copy of the file only when you ask for it. That copy is of the file the window showed when you chose the command: if the window shows another file, or none, by the time you pick where to save, the report is not saved. If the file is too large to go into a zip, save the report without it.
- The timing logs hold times and numbers: no names, paths or text of your files.
- View also keeps a program log of its start, its end and its faults, whether **Timing Log** is on or off. It holds no names of your files and no text from them. A report sent or saved from the {cmd:help.report} window includes it; the zip that {cmd:log.report} saves does not. When View cannot start, its message tells where this log is.
- The {panel:view.debug} drawer gives quick settings for testing: the edge smoothing of this window, the piece size, the ring drawn around the view at rest and its order, the **Deeper Zoom Map**, the protection against PDF bombs, and the last action's times.
- **PDF Bomb Protection, all windows**, in the {panel:view.debug} drawer, is on at first: View refuses a file whose structure declares or unpacks to far more than its length accounts for, so that a small broken or harmful file cannot take all the memory. Most files of millions of pages or objects open with it on, though such a file can take gigabytes of memory. If View refuses a sound file for going beyond these bounds, choose **Off** and open the file again.
- The choice is kept for the next launch and acts at the next opening or reload; documents already open do not change. While {cmd:app.debug} is off, the protection is on. {cmd:app.debug.defaults} turns it on again. Some bounds stay even when it is off, such as the one on how deeply objects nest, so View still refuses some files.

## Good to know

- The “i” icon also opens its explanation when {key:Tab} brings you to it. A click holds the explanation open until the next click, {key:Escape}, a turn of the wheel, your move to another control or the opening of another explanation; {key:Escape} then closes the explanation alone, not the window.
- On the **Controls** tab, one icon in the **Wheel** row of the **Mouse** part explains all three rows of the wheel. On the **Printing Methods** tab, the icon stands at the end of the line at the top.
- What depends on the current state stays in sight, with no icon: the memory and disk in use, what **Unlimited** stands for, and that an open document names a printing method. While you measure the display with a ruler, the instruction under the field stays in sight too.
- A number or a length typed in a field is applied when the window closes, as when you leave the field; a text that is no value of the field is dropped. While the window is open, such a text is named with the reason in the status line of the front document window. A name typed into **Add Method**, where the tab has that field, is added only by {key:Enter}.
- {cmd:window.close} and most other hot keys with Cmd or Ctrl work with the cursor in a field; copy, cut, paste, select all, undo, redo and the keys that move the cursor and delete stay with the field. The find field in the **Keyboard** part of the **Controls** tab is different: it takes the other hot keys with Cmd or Ctrl, {cmd:window.close} included, to find their row. The exception is macOS: there Cmd with the arrows, {key:Backspace} or {key:Delete} moves the cursor and deletes in this field too, while on Windows and Linux Ctrl with these keys finds a row.
