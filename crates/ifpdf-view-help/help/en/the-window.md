---
covers: cmd:window.toolbar, cmd:window.side, cmd:window.arrangement.reset, cmd:window.new, cmd:window.front, cmd:window.arrange.side, cmd:window.arrange.stacked, cmd:view.link, cmd:view.unlink, cmd:view.link.alone
related: hand-and-magnifier, quality-control, settings
words: interface, layout, toolbar, panels, drawers, sidebar, status bar, workspace, view mode, print view, preview, wireframe, keyboard, new window, two windows, several windows, multiple windows, restart, reopen windows, Window menu, window list, switch windows, single instance, one instance, held key, key repeat, Control-click, menu keys, tooltip, cut text, tree, arrow keys, Tab key, keyboard navigation, keyboard focus, focus ring, accessibility, screen reader, arrange windows, side by side, stacked windows, tile windows, compare two documents, linked windows, link windows, unlink, synchronized scrolling, synchronized zoom, sync views, compare two versions, chain icon, display profile, monitor profile, ICC profile, color management, HDR, sRGB preview, undo, redo, text field, right-click menu, context menu, cut, copy and paste, select all, clipboard, Edit menu
---
# The Window

A document window: the toolbar on top, the drawers on the left, the side panel on the right and the status line at the bottom.

{scene:the-window}

## Parts

1. The toolbar (1): the tools in two blocks, **Navigate** and **Measure**, the zoom field, the page number of a document of two pages or more, the units button and the edge smoothing button. In **Navigate**, buttons switch how the page is shown, {cmd:view.preview} and {cmd:view.wireframe} among them; the pressed one is the window's mode. See {page:wireframe}.
2. A drawer (2): the file information, the page's objects, comments and messages; while {cmd:app.debug} is on, also {panel:view.timing} and {panel:view.debug}. Click an icon on the left edge to open one; opening one closes the other.
3. The tool options bar (3), over the page: the current tool's settings and a hint on how to use it.
4. The side panel (4): the sections {panel:view.navigator}, {panel:view.quality}, {panel:view.inks} and {panel:view.layers}. Fold a section by its header, close it with its ×, and move it up or down with {cmd:window.section.move}.
5. The status line (5): the page, the number of comments, the zoom, what the screen shows, the display profile and the state of the check that is on.

## Display profile

After the preview, the status line tells by which profile you see the colors on the display the window is on. It follows when the window moves to another display or the profile changes. Yellow text means that the colors on the screen are not those of the page, that View cannot tell whether they are, or that the display's mode does not suit a color check.

On Windows and in a GNOME session on Wayland, where the system does not convert colors to the display itself, View does it: it shows the whole window, the page and the interface, through the display's profile, while **Display Profile** on the **Color** tab of {page:settings} is **Use**. The white of the paper is shown as the white of the display. Only what you see changes: ink values, exports, prints and reports stay the same.

| Status line | What it means |
|---|---|
| Display profile: … | The colors are converted to the display by the profile named, by the system or by View. |
| Display profile: …, for … | Linux with several displays: View does not know on which of them the window stands, so it shows the whole window by one profile, that of the display named. |
| Display profile: …, and … more | Windows, with the window across several displays: each part is shown by the profile of its own display, and a display without one stays sRGB. The line names the profile of the display with the larger part and says how many more there are. |
| Display profile from the display's own data | The colors are converted by a profile that nobody chose or measured: the system or the display made it. |
| Colors adjusted to the display by the system | The system adjusts the colors and does not name a profile. |
| Display profile not applied: … | Yellow. The system does not adjust the colors, and View does not apply the profile: **Display Profile** is **Ignore**, or View cannot use the profile. The window is shown as sRGB. For a profile that nobody chose or measured, the line says **the display's own data** in place of a name. |
| No display profile: shown as sRGB | Yellow. The system does not adjust the colors, and there is no display profile View could use. |
| Display profile unknown: shown as sRGB | Yellow. The system does not say whether it adjusts the colors, as in a Remote Desktop session, on some Linux desktops, or on Windows 11 when it gives no profile for the display. |
| Display in HDR mode: not for checking color | Yellow. Do not judge color on this display in this mode. |

On Windows the line is also yellow when another display under the window is in one of these yellow states. Elsewhere, a window across two displays tells of one of them.

## More Than One Window

1. Choose {menu:window.new}: an empty window opens in front of the one you were in.
2. In it, choose {menu:file.open} and pick a file, or drag one from the desktop onto the window.
3. To go to another window, choose its name at the end of the **Window** menu.
4. Close a window with {cmd:window.close}. Closing the last one ends View.

- A file opened from outside View, as by a double click, goes to the View that is running: it takes an empty window or a new one, which comes to the front. To have it replace the document in the window in front instead, set **Files from Other Programs** to **Front Window** in {page:settings}.
- On Windows and Linux, starting View again while it runs shows an empty window; with **Front Window**, it brings the window in front forward.
- To have {menu:file.open}, **Open Recent** and a drop onto a window keep the document and open a new window, set **File › Open and Drop** to **New Window** in {page:settings}.
- Each window has its own document, page, zoom, tool and panels, and the same file can be open in two of them. Menus, hot keys and the toolbar act on the window in front.
- On Windows and Linux, the **Window** menu lists up to nine open windows in the order they were opened, with a check mark on the one whose menu it is; a minimized window comes back when you choose it. Windows with the same name are numbered, and a very long name is cut in the middle. On macOS the system keeps its own list there.
- A new window is as large as the one you were in, a little lower and to the side where the screen has room. When that one is maximized or in full screen, the new one gets the usual size instead. On Linux with Wayland the system chooses its place.
- A new window starts with the panels as you last arranged them, in whichever window that was.
- When View restarts or closes to install an update, every window with a file opens again with its size, its file, page and zoom, maximized or in full screen if it was, and the window that was in front is in front again. It also gets its place back, except on Linux with Wayland, where the system chooses it. An empty window does not come back.
- A message names the files that are no longer there. If a file from the file manager starts View then, it follows **Files from Other Programs**: with **New Window** it takes the place of no file that comes back, and with **Front Window** it opens instead of the file in the window in front.

## Arrange Windows

On macOS and Windows, View can place the document windows on one display, side by side or one above the other.

1. Open two documents or more, each in a window of its own.
2. Go to a window on the display where you want them.
3. Choose {cmd:window.arrange.side} or {cmd:window.arrange.stacked}. In the **Window** menu they are **Side by Side** and **Stacked**, under **Arrange**.

- The windows share the display, leaving the system's bars free, such as the menu bar, the Dock or the taskbar. Document windows on other displays come there too.
- **Side by Side** makes columns, **Stacked** makes rows. When not every window can have a column or a row of its own, several windows share one. Where the windows cannot be made small enough to fit, they overlap.
- The windows keep the order in which they stand on the screen, so choosing the same command again moves nothing. To swap two windows, drag one past the other and choose the command again.
- The window you were in keeps the focus and stays in front. The others come right under it, above the windows of other programs.
- A minimized window stays minimized while two other document windows are on the screen. With fewer than two, the minimized ones come back and take part.
- A window in full screen or on another desktop takes no part. If that leaves fewer than two windows to arrange, nothing moves. Only document windows move: the **Help** window, for one, stays where it is.
- With only one document window open, both commands are dimmed.
- On Linux there are no such commands.

## Linked Windows

Linked document windows move, zoom, turn and change pages together, so you can compare two files, such as two versions of a label, by eye.

1. Open the files, each in a window of its own. On macOS and Windows, {cmd:window.arrange.side} puts the windows next to each other.
2. In each window, go to the page and bring the spot that corresponds to the middle. With two different files, also turn them until they look alike.
3. In one window, choose **Link With** in the **Window** menu, then the name of the other window. Nothing moves at that moment.
4. Move, zoom, turn or change the page in either window: the other follows.
5. To correct how the two match, click the chain at the upper left corner of the page. This window now moves alone.
6. Move it into place and click the chain again: the windows are linked as they stand then.
7. To take a window out of the link, choose **Unlink** in the **Window** menu.

- Each window keeps what it had at the linking: the difference in page numbers (page 3 linked with page 5 goes on as 4 with 6), the ratio of the zooms and the offset on the page.
- Pan, zoom, turning, mirroring, the back side and {cmd:view.place.previous} and {cmd:view.place.next} all carry over. Inks, layers, view modes, checks, tools, panels and {cmd:tool.deeper} stay each window's own.
- The chain is there only while the window is linked: in color while it moves with the others, gray and broken while it moves alone. Rest the pointer on it to see what it is linked with. A right click on it opens the rows of **Link With** and **Unlink**.
- The status line names the linked window, or says how many are linked. **No page 4 here** means that this file has no page to match the other's; the window stays where it is until there is one.
- Where a window cannot go as far, at the edge of its page or at its largest or smallest zoom, it stops as near as it can and matches again when it can.
- While the window you move shows its whole page across or down, the others keep their own places in that direction.
- To link more than two windows, choose another name in **Link With**. Linked windows are checked there; choosing a checked one takes it out.
- The window you move is drawn first; the others follow and turn sharp after it.
- Closing a window or opening another document in it ends its link. A file read again after it changed on disk stays linked. Links are not restored when View starts again.
- A window without a document is not listed; nor, with {cmd:app.prepare} on, is one still waiting for its page.
- Linking works on Windows, macOS and Linux.

## Good to know

- {cmd:window.toolbar} and {cmd:window.side} hide and show the toolbar and the side panel; {cmd:window.arrangement.reset} brings everything back to its first places.
- When the window is too narrow for the whole toolbar, the buttons that turn and mirror the page, show its back side and switch the view mode leave it. Their commands stay in the **View** menu.
- To change the width of a drawer or of the side panel, drag its edge next to the page: the edge follows the pointer and stops at the least and the greatest width. Press {key:Escape} while the mouse button is still held to get the former width back.
- The arrangement of the panels and their widths is kept between launches.
- A status line too long for the window ends in "…": rest the pointer on it to read the whole line.
- In a narrow panel, a value that does not fit beside its name stands under it. A line of text, a value, a name in a row or a title cut short with "…" shows whole when the pointer rests on it.
- In a narrow window the hint over the page may be cut short with "…": rest the pointer on the tool's name in the options bar to read it whole.
- The "?" button on a section header, a drawer's title line and, where there is room, the options bar opens its help page.
- A choice from a list in the side panel, a drawer or the options bar also works from the keyboard. {key:Tab} comes to it; {key:Space}, {key:Enter}, {key:Down} or {key:Up} opens the list; {key:Down} and {key:Up} mark a row, {key:Enter} picks it and {key:Escape} closes the list. {key:Escape} on the closed choice leaves it.
- {key:Tab} also comes to buttons and color swatches. {key:Space} or {key:Enter} presses a button; on a swatch it opens the color picker. A white ring shows which control has the keys, and a panel scrolls to a control that {key:Tab} or an arrow key reaches out of view.
- A choice made of adjoining buttons, such as the one between the two parts of the **Controls** tab in **Settings**, is one stop of {key:Tab}: it comes to the chosen option, else to the first. The arrow keys move over the options, from the last to the first too, and choose as they go; {key:Space} or {key:Enter} presses the option the white ring is on.
- A group of icon buttons, such as the toolbar, the drawer icons on the left edge or the buttons of a section header, is one stop of {key:Tab}. {key:Left} and {key:Right} move inside the group; among the drawer icons, {key:Up} and {key:Down}. A choice of colors is one stop too: the arrow keys move over the colors, {key:Space} or {key:Enter} picks one.
- A list of rows in a panel or a drawer, such as {panel:view.inks}, the codes of {check:view.barcodes} or {panel:view.messages}, is one stop: {key:Tab} comes to the selected row, else to the first. {key:Down} and {key:Up} move between rows, and {key:Enter} or {key:Space} does what a click does; on the row of an ink it shows or hides the ink. {key:Right} goes to the buttons and the swatch inside a row, {key:Left} back to the row.
- {key:Tab} does not go through a tree, as in {panel:view.layers} and {panel:view.objects}, row by row: it comes to the selected row if that row is in view, else to the first row in view. {key:Down} and {key:Up} move between rows, {key:Right} unfolds a row or goes to the first row inside it, {key:Left} folds it or goes to the row it is in. On an object, {key:Enter} or {key:Space} does what a click does; on a layer, it shows or hides the layer; on a heading in {panel:view.layers}, a layer locked by the file or one that always shows, it folds or unfolds the row.
- A screen reader says each row of a list or a tree by its name, and in a tree its level too. A row of a tree whose eye is off is also told as **Hidden**.
- A screen reader also says the rows of an open list and which one is in effect, the names of groups of icon buttons and of text fields, and in the color picker the sliders **Hue**, **Saturation** and **Value**, which it can set. On Windows and Linux, at a choice made of adjoining buttons it also says the place of each option and how many there are. It says that a color swatch opens the color picker, where it does, and in the picker of a mark's color it finds the **Ready colors** as one group and can press any of them.
- In a text field, Cmd or Ctrl with {key:Z} takes back what you typed, a step at a time, and with Shift as well brings it again; on Windows, Ctrl with {key:Y} brings it again too. On macOS, **Undo** and **Redo** of the **Edit** menu do the same. A long text scrolls so that the cursor stays in view.
- In a text field, the keys that move the cursor and delete are those of your system. A word at a time: Option with {key:Left} or {key:Right} on macOS, Ctrl with them on Windows and Linux. To the ends of the line: {key:Home} and {key:End}, or on macOS Cmd with {key:Left} or {key:Right}. To the ends of the text: Cmd with {key:Up} or {key:Down} on macOS, Ctrl with {key:Home} or {key:End} on Windows and Linux. In a text of several lines on macOS, Option with {key:Up} or {key:Down} goes to the start or the end of the paragraph. With Shift as well, the same keys select the text. {key:Backspace} or {key:Delete} with Option (on Windows and Linux, Ctrl) deletes a word, and on macOS Cmd with {key:Backspace} deletes back to the start of the line.
- A right click in a text field, in any window, opens a menu with **Cut**, **Copy**, **Paste** and **Select All**; on macOS, a click with Control held does too. On Windows and Linux, Shift with {key:F10} or the context menu key opens it at the cursor. In a field that already has the cursor, a right click on the selected text keeps the selection, and elsewhere it moves the cursor there. {key:Escape} or a click outside closes the menu, and what you typed stays.
- What cannot be done is dimmed in this menu: **Cut** and **Copy** without selected text, **Paste** while the clipboard holds no text (in the **Report a Problem** window, neither a text nor a picture or a file), **Select All** in an empty field. On Linux **Paste** is never dimmed.
- On Windows and Linux the **Edit** menu has the same four lines. They are lit while a text field has the cursor, with or without selected text, and dimmed elsewhere.
- When View refuses a command, or a field does not take what you typed, such as a letter in a number field or a page the document does not have, the reason stands first in the status line, until your next command in that window.
- After {key:Tab} or an arrow key has taken you to a control, {key:Escape} gives the keys back to the page; the next {key:Escape} acts on the page.
- An open list stays inside the window: near the right edge it moves left, and where it does not fit under its field it opens over it if there is more room there, and scrolls if it is still too long.
- A tool's settings that do not fit into one row of the options bar go on in the next row.
- While a menu or a field's list is open, the keys it does not use do nothing: nothing runs on the page behind it. The one exception is {cmd:app.quit}: its hot key, with Cmd or Ctrl or on a function key, quits View from there too.
- While the color picker is open, {key:Escape} closes it, and of the other keys only hot keys with Cmd or Ctrl or with a function key run.
- Holding a hot key repeats only these commands: {cmd:view.page.previous}, {cmd:view.page.next}, {cmd:view.zoom.in}, {cmd:view.zoom.out}, {cmd:view.place.previous}, {cmd:view.place.next}, {cmd:ink.alone.next} and {cmd:ink.alone.previous}. Any other command runs once a press.
- On Linux, Alt with the first letter of a menu's name opens that menu, from a text field too.
- On macOS, a click with Control held on the page does what a right click does, with every tool.
