---
covers: cmd:window.toolbar, cmd:window.side, cmd:window.comparison.bar, cmd:window.arrangement.reset, cmd:window.new, cmd:window.tab.new, cmd:window.front, cmd:window.close, cmd:window.close.all, cmd:window.tab.next, cmd:window.tab.previous, cmd:window.tab.swap, cmd:window.tab.blink, cmd:window.tab.move, cmd:window.tab.close.others, cmd:window.panes, cmd:window.pane.close, cmd:window.merge, cmd:window.arrange.side, cmd:window.arrange.stacked, cmd:view.link, cmd:view.unlink, cmd:view.link.alone
related: hand-and-magnifier, quality-control, settings
words: panes, pane, split view, split screen, two files side by side, three files side by side, maximize pane, close pane, tabs, tab, tabbed window, new tab, empty tab, plus button, close tab, close other tabs, switch tabs, next tab, previous tab, Ctrl+Tab, move tab to new window, merge all windows, drag a tab, quit, exit, quitting, close the last window, file deleted, file moved, share disconnected, not found on disk, not kept, interface, layout, toolbar, panels, drawers, sidebar, status bar, workspace, view mode, print view, preview, wireframe, keyboard, new window, two windows, several windows, multiple windows, restart, reopen windows, Window menu, window list, switch windows, single instance, one instance, held key, key repeat, Control-click, menu keys, tooltip, cut text, tree, arrow keys, Tab key, keyboard navigation, keyboard focus, focus ring, menu key, Shift+F10, move the page with arrow keys, resize panel from the keyboard, reorder inks, accessibility, screen reader, arrange windows, side by side, stacked windows, tile windows, compare two documents, linked windows, link windows, linked inks, same inks, unlink, synchronized scrolling, synchronized zoom, sync views, compare two versions, swap files, blink files, blinking, blink speed, flicker, flip between files, A/B comparison, comparison bar, compare bar, chain icon, display profile, monitor profile, ICC profile, color management, HDR, sRGB preview, undo, redo, text field, right-click menu, context menu, cut, copy and paste, select all, clipboard, Edit menu, graphics card, video card, GPU, graphics driver, driver update, driver reset
---
# The Window

A document window: the toolbar on top, the drawers on the left, the side panel on the right and the status line at the bottom.

{scene:the-window}

## Parts

1. The toolbar (1): the tools in two blocks, **Navigate** and **Measure**, the zoom field, the page number of a document of two pages or more and the edge smoothing button. In **Navigate**, buttons switch how the page is shown, {cmd:view.preview} and {cmd:view.wireframe} among them; the pressed one is the mode of the document shown. See {page:wireframe}. {cmd:view.units} switches the units of lengths in every window. You can choose what stands on the toolbar and in which order: {menu:toolbar.customize}, see {page:settings}.
2. A drawer (2): {panel:view.objects}, {panel:view.pages}, {panel:view.document}, {panel:view.ink.details}, {panel:view.fonts}, {panel:view.comments} or {panel:view.messages}; while {cmd:app.debug} is on, also {panel:view.timing} and {panel:view.debug}. Click an icon on the left edge to open one; opening one closes the other. A DXF drawing has no icons for {panel:view.objects} and {panel:view.comments}: see Tabs below.
3. The tool options bar (3), over the page: the current tool's settings and a hint on how to use it.
4. The side panel (4): the sections {panel:view.navigator}, {panel:view.quality} and {panel:view.inks}, and for a DXF drawing {panel:view.layers}. Fold a section by its header, close it with its ×, and move it up or down with {cmd:window.section.move}.
5. The status line (5): the page, a simulation profile that is not the file’s own, the number of annotations, the zoom, what the screen shows, the display profile and the state of the check that is on.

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

## Tabs

Several documents can share one window, each in a tab. The row of tabs stands under the toolbar, or at the top of a window without one, while the window has two tabs or more.

1. Choose {cmd:window.tab.new}, or click the plus at the end of the row of tabs where the row stands: an empty tab opens beside the one shown.
2. Open a file: it takes the empty tab. Several files opened together need no empty tab: they open in tabs next to each other, the first of them shown.
3. Click a tab to show its document, or choose its name in the **Window** menu. {cmd:window.tab.next} and {cmd:window.tab.previous} step along the row; so does {key:Tab} with Control on macOS and with Ctrl on Windows and Linux, and with Shift as well it goes back.
4. Close a tab with its cross or with {cmd:window.close}. The cross is on the tab shown and on the one under the pointer.
5. To give a tab a window of its own, choose **Move Tab to New Window** in the **Window** menu, or drag the tab out of the window.
6. To bring the documents of all windows into this one, choose {menu:window.merge}.

- Each tab keeps its page, zoom and place, turning and mirroring, inks, layers, view mode and measurements. The toolbar, the panels and drawers, the tool in hand and the check that is on belong to the window: they stay with you as you turn to another tab.
- The icons on the left edge follow the kind of the file shown, not what it holds: a DXF drawing has none for {panel:view.objects} and {panel:view.comments}, while a PDF without annotations keeps both. A drawer that is open as you turn to a drawing stays open, with its icon, until you close it, and the **Window** menu opens it still. In a window of one pane, {cmd:window.tab.swap} and {cmd:window.tab.blink} leave the icons as they are. In a window with several panes, an icon stays while a file in one of the panes has a use for its drawer.
- A document in a view mode other than {cmd:view.preview} keeps its mode, and {check:view.break}, {check:view.coverage} and {check:view.overlap}, which mark the page, are off there. The one you had on is on again in a tab in Preview.
- Where the window has an empty tab already, {cmd:window.tab.new} goes to it and adds none. The command is dimmed in a window without a document. An empty tab shows what an empty window shows, closes as any tab and does not come back at the next start. The first file that would get a tab of its own goes into it, even while another tab is shown.
- A new tab begins with the edge smoothing, page boxes and view mode of the tab it opens beside. The units are the same in every tab and window.
- Drag a tab along the row to move it; {key:Escape} puts it back. On macOS and Windows, a tab let go over another window of View becomes a tab there; let go outside the windows of View, it gets a window of its own; let go over its own page, it stays. On Linux a tab let go outside its window always gets a window of its own: to put it into another window, use **Move Tab to Window** in the **Window** menu.
- A file dropped on the row of tabs opens there in a tab, whatever is set in {page:settings}.
- A right click on a tab, or on macOS a click with Control held, opens a menu with **Close Tab**, {cmd:window.tab.close.others} and **Move Tab to New Window**. A click on a cross with Option on macOS, or Alt on Windows and Linux, closes every other tab.
- When you close the tab shown, the one you had on the screen before it comes back.
- Closing the only document of a window closes the window.
- With several tabs, the **File** menu has **Close Tab** and **Close Window**: the second, {cmd:window.close.all}, closes the window with all its tabs, as the window's own close button does.
- The tabs are equally wide. Where they do not all fit, a button at the right end of the row, with the number of those out of sight, lists all of them. A long name is cut in the middle: rest the pointer on a tab to see the whole name and the folder. Documents with the same name are numbered.
- The same file can be open in two tabs.
- From the keyboard, {key:Tab} comes to the row; the arrow keys move along it, {key:Space} or {key:Enter} shows the tab and {key:Delete} closes it.

## Files Side by Side

Two or three tabs of a window can be seen at once, each in a pane of its own, to read versions against each other or to keep one file in sight while you work on another.

1. Have two documents or more in tabs of one window.
2. Choose {cmd:window.panes} in the **Window** menu, then **Two Files Side by Side** or **Three Files Side by Side**. While the comparison bar is shown, its three buttons do the same.
3. Press in a pane to make it active: the toolbar, the panels, the menus and the hot keys act on its file.
4. To bring another file into the active pane, click its tab.
5. To go back to one file, click **Maximize Pane** in the head of the pane to keep, or choose **One File**.
6. To take one file out, click **Close Pane, Keep Tab** in the head of its pane, or choose {cmd:window.pane.close}: its tab stays open.

- The tab in the active pane stays where it is, and the tabs linked with it come beside it first, then those you had on the screen last. A number larger than the number of tabs is dimmed.
- A file that comes into a pane links by itself with the active one and takes its place, zoom and inks; one you put into the active pane takes them from the pane you used last. See Linked Windows below. Two files already linked keep their offset. {cmd:view.unlink} and {cmd:view.link.alone} hold until one of the two comes into a pane again.
- {cmd:view.zoom.fit} is one for linked panes: all take the scale at which the page that needs the smallest one fits.
- The press that makes a pane active also works with the tool in hand. The wheel moves the pane under the pointer, and the linked ones with it, without making it active.
- The numbers in the panels are the active file's. A check that you put on goes to every pane.
- Closing a tab that stands in a pane, or moving it to another window, takes its pane away: no other tab fills it.
- A file that does not open takes no pane away: the pane it came into goes back to the file that was there, which is active again if it was. If you change the panes or their tabs while the file is opening, your change stays.
- Panes are not kept over a restart, as after an update: the window comes back with one pane, the active file in it.

## Two Files at the Same Place

To see by eye what has changed between two versions of a job, show one in place of the other.

1. Open both files in tabs of one window.
2. Link the two tabs: show the same place in both, then choose **Link With** in the **Window** menu and the name of the other document. See Linked Windows below.
3. Choose {cmd:window.tab.swap} in the **Window** menu, or click its button in the comparison bar, which stands under the row of tabs while the tab shown, or a tab in a pane, is linked: the other file is shown at the same place. Where the other file stands in a pane already, that pane becomes active and nothing moves.
4. To look at the other file for a moment, hold the hot key of the command. If you let go after more than about a third of a second, the first file comes back; after a shorter press the other one stays. On macOS, a hot key with Cmd that you give the command yourself only swaps: holding it does not bring the file back.
5. To show the two by turns, choose {cmd:window.tab.blink}, or click its switch in the comparison bar.
6. To set how long each file is shown, from 0.3 to 2 seconds, drag the slider that stands after the four buttons in the comparison bar, with the time beside it, or choose a time under **Blink Speed** in the **Window** menu.
7. To stop, choose {cmd:window.tab.blink} again or press {key:Escape}: the file on the screen stays.

- Both commands are dimmed until the tab shown is linked with another tab of the same window.
- In the comparison bar, the button with two opposite arrows is {cmd:window.tab.swap}, and the one with a circle split in two is {cmd:window.tab.blink}; the third button opens the tab that marks where the two files differ, see {page:differences}; the fourth, with two crosses, is {cmd:view.link.points}, see {page:align-by-points}. Rest the pointer on a button to see its name, its hot key if it has one, and what it does, and on the slider to see **Blink Speed** and the time.
- The comparison bar stands only while the tab shown, or a tab in a pane, is linked so. {cmd:window.comparison.bar} hides and shows it, for all windows and for the next start too; {cmd:window.arrangement.reset} leaves this setting as it is. With the bar hidden, both commands, the hot key and **Blink Speed** work as before.
- With files side by side, the blinking goes on in the active pane. A pane of the other file is taken away for that time and comes back when the blinking ends.
- With three linked tabs or more, the other file is the one you had on the screen before, else the next one in the row.
- The files keep the offset they had when you linked them. While both pages fit the window whole, each is centered on its own, so two sheets with marks on one side only can jump: zoom in. To correct the match by hand, use {cmd:view.link.alone}; blinking goes on. To match them by places you click, see {page:align-by-points}.
- Blinking turns only when both pictures are sharp. While one is not ready, or has no page to match, the status line says **Blinking waits for** and its name.
- Blinking pauses while you hold a mouse button down, have a menu or list open, type in a field, hold a tool by its key or keep the pointer over a drawer or the side panel, and while the window is minimized or, on macOS, covered whole by other windows. Neither a press nor the pointer on the comparison bar pauses it, so you can set the speed while you watch.
- Blinking also ends with {cmd:window.tab.swap}, a turn to another tab or pane, a change of the panes, {cmd:view.unlink}, closing or moving one of the two tabs, or another document opened in one of them.
- While two files blink, the window title names both. A check that you put on goes to both.
- The speed is kept for all windows and the next start. After the row of tabs, {key:Tab} comes to the four buttons and the slider of the comparison bar, then to its three pane buttons; on the slider, {key:Left} and {key:Right} change the time by 0.1 s. With files side by side, {key:Tab} also stops further on at the two buttons in the head of each pane.

## More Than One Window

1. Choose {menu:window.new}: an empty window opens in front of the one you were in.
2. In it, choose {menu:file.open} and pick a file, or drag one from the desktop onto the window.
3. To go to another window, choose the name of one of its documents at the end of the **Window** menu.
4. Close a window with its own close button, or with {cmd:window.close.all}. Closing the last document window ends View.

- A file opened from outside View, as by a double click, goes to the View that is running: at first it opens in a new tab of the window in front, which comes forward. To have it replace the document there, set **Open Files from Other Programs** to **In the Same Tab** in {page:settings}; to have it open in a window of its own, set **Open Files** to **In a New Window**.
- On Windows and Linux, starting View again while it runs brings the window in front forward; with **Open Files** and **Open Files from Other Programs** both at **In a New Window**, it shows an empty window.
- One file from {menu:file.open}, **Open Recent** or a drop onto the page replaces the document shown; several files chosen at once open each in a tab or a window of its own, by **Open Files**. See {page:opening-a-file}.
- Each window has its own tabs, panels and tool in hand, and each document its own page and zoom. Menus, hot keys and the toolbar act on the document shown in the window in front, with files side by side on the one in the active pane.
- On Windows and Linux, the **Window** menu lists up to nine open documents, a line between those of one window and the next, with a check mark on the one whose menu it is. Choosing a document shows its tab and brings its window forward, a minimized one too. Documents with the same name are numbered, and a very long name is cut in the middle. On macOS the system keeps its own list of windows there, and View adds the tabs of the window in front, where it has several.
- A new window is as large as the one you were in, a little lower and to the side where the screen has room. When that one is maximized or in full screen, the new one gets the usual size instead. On Linux with Wayland the system chooses its place.
- A new window starts with the panels as you last arranged them, in whichever window that was.
- Before it ends, View asks if a problem report you typed is neither sent nor saved, if a report or its PDF is not fully sent yet, or if a file is still being saved. It does so when you choose {cmd:app.quit} and when you close the last document window. **Cancel** keeps View open. If you quit all the same, the typed report is lost, the sending stops and the file is not written; an older file of that name stays as it was. See {page:report-a-problem}.
- A value typed into a field and not yet entered is entered when you close the window or its tab, or choose {cmd:app.quit}, as when you leave the field; a text that is no value of the field is dropped. If that leaves unsaved changes, View asks about them before anything closes. View also enters such a value before a command you give by a button, a hot key or a menu, such as {cmd:file.reload}, so the command finds what you see in the field; **Cut**, **Copy**, **Paste**, **Select All**, **Undo** and **Redo** act on the text itself and enter nothing. A name typed into **Add Method** in **Settings** waits for {key:Enter}: see {page:settings}. View enters a value too when you change the interface language, and when turning the page changes the panel around the field. On macOS, logging out while such a value waits is called off once: View enters it and, with nothing to ask about, quits by itself; then log out again. On Windows and Linux, logging out or shutting down the computer ends View without entering such a value: leave the field first.
- When View restarts or closes to install an update, every window with a file opens again with its size, its tabs in their order and the one shown, their files, pages and zoom, maximized or in full screen if it was, and the window that was in front is in front again. It also gets its place back, except on Linux with Wayland, where the system chooses it. An empty window does not come back.
- Rotation, mirroring and the back side come back too. What you set by hand does not: hidden inks, kinds of inks, layers you switched, the substrate and the points of {tool:view.meter}. Nor does a simulation profile from an extension. A problem report you typed and neither sent nor saved is lost, and so is the PDF of a sent report that is not fully sent yet. The update window lists all this under **Not kept**. The windows come back if you start View again within seven days.
- A message names the files that are no longer there. If a file from the file manager starts View then, it follows **Open Files from Other Programs**: with **In a New Tab** it opens in a tab of the window in front, with **In a New Window** it takes the place of no file that comes back, and with **In the Same Tab** or **In the Same Window** it opens instead of the file in the window in front.

## Arrange Windows

On macOS and Windows, View can place the document windows on one display, side by side or one above the other.

1. Have two document windows or more. A tab gets a window of its own by **Move Tab to New Window** in the **Window** menu.
2. Go to a window on the display where you want them.
3. Choose {cmd:window.arrange.side} or {cmd:window.arrange.stacked}. In the **Window** menu they are **Side by Side** and **Stacked**, under **Arrange**.

- The windows share the display, leaving the system's bars free, such as the menu bar, the Dock or the taskbar. Document windows on other displays come there too. A window with several tabs takes one place.
- **Side by Side** makes columns, **Stacked** makes rows. When not every window can have a column or a row of its own, several windows share one. Where the windows cannot be made small enough to fit, they overlap.
- The windows keep the order in which they stand on the screen, so choosing the same command again moves nothing. To swap two windows, drag one past the other and choose the command again.
- The window you were in keeps the focus and stays in front. The others come right under it, above the windows of other programs.
- A minimized window stays minimized while two other document windows are on the screen. With fewer than two, the minimized ones come back and take part.
- A window in full screen or on another desktop takes no part. If that leaves fewer than two windows to arrange, nothing moves. Only document windows move: the **Help** window, for one, stays where it is.
- With only one document window open, both commands are dimmed.
- On Linux there are no such commands.

## Linked Windows

Linked document windows move, zoom, turn and change pages together and show the same inks, so you can compare two files, such as two versions of a label, by eye.

In this part a window stands for the document it shows: two tabs of one window are linked and move alone as two windows do.

1. Open the files, in tabs of one window or each in a window of its own. On macOS and Windows, {cmd:window.arrange.side} puts two windows next to each other.
2. In each document, go to the page and bring the spot that corresponds to the middle. With two different files, also turn them until they look alike.
3. In one of them, choose **Link With** in the **Window** menu, then the name of the other document. Nothing moves at that moment.
4. Move, zoom, turn or change the page in either: the other follows.
5. To correct how the two match, click the chain at the upper left corner of the page, or choose {cmd:view.link.alone} in the **Window** menu. This window now moves alone, and its inks change on their own.
6. Move it into place and click the chain again: the windows are linked as they stand then. Where the artwork is shifted, of another size, turned or mirrored, {page:align-by-points} does it by clicks.
7. To take a window out of the link, choose **Unlink** in the **Window** menu.

- Each window keeps what it had at the linking: the difference in page numbers (page 3 linked with page 5 goes on as 4 with 6), the ratio of the zooms, the offset on the page and its own angle of {cmd:view.turn.to}, which turns one document alone.
- Pan, zoom, turning, mirroring, the back side and {cmd:view.place.previous} and {cmd:view.place.next} all carry over. Linking does not carry over layers, view modes, checks, tools, panels or {cmd:tool.deeper}.
- Inks carry over too: hide or show an ink in one window, show one alone, bring them all back or change **Show one ink in black** in the {panel:view.inks} section, and the others do the same, matching inks by name.
- An ink that only one of the files has is hidden while another ink is shown alone. Where a file lacks the ink shown alone, its page is empty and every eye in its {panel:view.inks} section is off; click an eye there, or choose {cmd:ink.all}, to bring inks back.
- Linking, also by the chain after a window moved alone, changes no inks: the next change of which inks show in one window makes those the files share alike. A command that changes nothing in its own window changes nothing in the others, and a window that moves alone neither gives its inks nor takes theirs.
- Display colors, ink kinds, opacity, printing methods and print order stay each document's own.
- The chain is there only while the window is linked: in color while it moves with the others, gray and broken while it moves alone. Rest the pointer on it to see what it is linked with. A right click on it opens the rows of **Link With**, **Unlink** and {cmd:view.link.alone}, which is checked while this window moves alone and is in the **Window** menu too.
- The status line names the linked window, or says how many are linked. **No page 4 here** means that this file has no page to match the other's; the window stays where it is until there is one. Where the matching page would come before this file's first, the line says **No page before the first**.
- Where a window cannot go as far, at the edge of its page or at its largest or smallest zoom, it stops as near as it can and matches again when it can.
- While the window you move shows its whole page across or down, the others keep their own places in that direction.
- To link more than two windows, choose another name in **Link With**. Linked windows are checked there; choosing a checked one takes it out.
- The window you move, or change the inks in, is drawn first; the others follow and turn sharp after it.
- Closing a document or opening another one in its place ends its link. A file read again after it changed on disk stays linked. Links are not restored when View starts again.
- A window without a document is not listed; nor, with {cmd:app.prepare} on, is one still waiting for its page.
- Linked documents in tabs of one window show the same place as you turn from one to the other, a way to compare two versions.
- Linking works on Windows, macOS and Linux.

## Good to know

- {cmd:window.toolbar} and {cmd:window.side} hide and show the toolbar and the side panel; {cmd:window.arrangement.reset} brings everything back to its first places and keeps your own toolbar.
- The **Window** menu also shows and hides each section of the side panel, and its check marks follow what is on the screen. Choose a section there while the panel is hidden: the panel comes back with that section, and the others are as you left them.
- When the window is too narrow for the whole toolbar, some buttons leave it. On the usual toolbar these are the ones that turn and mirror the page, show its back side and switch the view mode. Their commands stay in the **View** menu.
- To change the width of a drawer or of the side panel, drag its edge next to the page: the edge follows the pointer and stops at the least and the greatest width. Press {key:Escape} while the mouse button is still held to get the former width back.
- {key:Tab} also comes to that edge: after the last control of a drawer, and before the first one of the side panel. {key:Left} and {key:Right} then move it by 16 pixels, {key:Home} gives the panel its least width and {key:End} its greatest.
- While no control has the keys, the arrow keys move the page with every tool, toward the side the arrow points to: a press moves it by 40 pixels, and with Shift almost by the whole height or width of the area that shows the page. They turn no pages.
- The menu key opens a menu at what has the keys. It is Shift with {key:F10} or the context menu key on Windows and Linux, and Control with {key:Enter} on macOS; from macOS 15 it is the system's own shortcut for the context menu, if you changed it. On the row of an ink or a layer the menu has {cmd:ink.alone} or {cmd:layer.alone}, checked while the row is shown alone, and for an ink also **Move Up** and **Move Down**. At a button of the toolbar it is the menu of the toolbar, see {page:settings}. While the page has the keys, it is the menu of what the tool holds, such as the band of {tool:view.gauge}. Where there is no menu, the key does nothing.
- While the pointer is over a drawer, the side panel or a panel in its own window, what is under it stays where it is when the panel changes: where lines came above it, the panel scrolls, and where lines went, their place stays blank until the pointer leaves the panel. Blanks in sight that would together take more than a quarter of the panel's visible height are not left: they all close at once, and what is under the pointer stays where it is as far as the panel can scroll; where it cannot, the panel shows its top. A list is different: it leaves no blank between its rows, so a row you click below an open one may move up. Within the open row, its buttons stay put when the text above them gets shorter, so **Next** in {check:view.barcodes} can be pressed again without moving the mouse. With several codes in a frame, a pop-up opened by its title usually keeps that title under the pointer, even if it then covers part of its code; once the pointer leaves the pop-up, it moves off the code. The second press of a double click does nothing if the button or pop-up title pressed first is no longer under the pointer. In **Settings**, a page that gets shorter does not move down under the pointer.
- The arrangement of the panels and their widths is kept between launches.
- When the file of the open document has been deleted or moved, or its disk or share cannot be reached, the status line says **Not found on disk** after a few seconds. The page stays on the screen. The words go once the file is back; if it is another version by then, it is a change like any other: see {page:opening-a-file}.
- A status line too long for the window ends in "…": rest the pointer on it to read the whole line.
- In a narrow panel, a value or a control that does not fit beside its name stands under it. A line of text, a value, a name in a row, the words of a button or a title cut short with "…" shows whole when the pointer rests on it. A choice made of adjoining buttons that is wider than its panel goes on in the next row.
- In a narrow window the hint over the page may be cut short with "…": rest the pointer on the tool's name in the options bar to read it whole.
- The "?" button on a section header, a drawer's title line and, where there is room, the options bar opens its help page.
- A choice from a list in the side panel, a drawer or the options bar also works from the keyboard. {key:Tab} comes to it; {key:Space}, {key:Enter}, {key:Down} or {key:Up} opens the list; {key:Down} and {key:Up} mark a row, {key:Enter} picks it and {key:Escape} closes the list. {key:Escape} on the closed choice leaves it.
- {key:Tab} also comes to buttons and color swatches. {key:Space} or {key:Enter} presses a button; on a swatch it opens the color picker. A white ring shows which control has the keys, and a panel scrolls to a control that {key:Tab} or an arrow key reaches out of view. A number field, a choice made of adjoining buttons or a slider that is partly or wholly out of view also comes into view when you press an arrow key on it. When the button you press disappears and none of its kind takes its place, the keys pass to the nearest control of the same panel.
- A choice made of adjoining buttons, such as the one between the two parts of the **Controls** tab in **Settings**, is one stop of {key:Tab}: it comes to the chosen option, else to the first. The arrow keys move over the options, from the last to the first too, and choose as they go; {key:Space} or {key:Enter} presses the option the white ring is on.
- A group of icon buttons, such as the toolbar, the drawer icons on the left edge or the buttons of a section header, is one stop of {key:Tab}. {key:Left} and {key:Right} move inside the group; among the drawer icons, {key:Up} and {key:Down}. A choice of colors is one stop too: the arrow keys move over the colors, {key:Space} or {key:Enter} picks one.
- A list of rows in a panel or a drawer, such as {panel:view.inks}, the codes of {check:view.barcodes} or {panel:view.messages}, is one stop: {key:Tab} comes to the selected row, else to the first. {key:Down} and {key:Up} move between rows, and {key:Enter} or {key:Space} does what a click does; on the row of an ink it shows or hides the ink. {key:Right} goes to the buttons and the swatch inside a row, {key:Left} back to the row. The order of the inks changes from the keyboard too: see {page:inks}.
- {key:Tab} does not go through a tree, as in {panel:view.layers} and {panel:view.objects}, row by row: it comes to the selected row if that row is in view, else to the first row in view. {key:Down} and {key:Up} move between rows, {key:Right} unfolds a row or goes to the first row inside it, {key:Left} folds it or goes to the row it is in. On an object, {key:Enter} or {key:Space} does what a click does; on a heading, it folds or unfolds the row. On a layer in {panel:view.objects}, {key:Enter} selects it and {key:Space} shows or hides it. In {panel:view.layers}, both show or hide a layer, and fold or unfold one that is locked by the file or always shows. A row of {panel:view.objects} that you come to by the keys outlines its object, as under the pointer.
- A screen reader says each row of a list or a tree by its name, and in a tree its level too. A row of a tree whose eye is off is also told as **Hidden**.
- A screen reader also says the rows of an open list and which one is in effect, the names of groups of icon buttons and of text fields, and in the color picker the sliders **Hue**, **Saturation** and **Value**, which it can set. On Windows and Linux, at a choice made of adjoining buttons it also says the place of each option and how many there are. It says that a color swatch opens the color picker, where it does, and in the picker of a mark's color it finds the **Ready colors** as one group and can press any of them.
- In the menu of a row, of the band, of a text field or of a help page, a screen reader says the name of the menu and its rows; except in a text field's, it also says which row is marked.
- In a text field, Cmd or Ctrl with {key:Z} takes back what you typed, a step at a time, and with Shift as well brings it again; on Windows, Ctrl with {key:Y} brings it again too. On macOS, **Undo** and **Redo** of the **Edit** menu do the same. A long text scrolls so that the cursor stays in view.
- In a text field, the keys that move the cursor and delete are those of your system. A word at a time: Option with {key:Left} or {key:Right} on macOS, Ctrl with them on Windows and Linux. To the ends of the line: {key:Home} and {key:End}, or on macOS Cmd with {key:Left} or {key:Right}. To the ends of the text: Cmd with {key:Up} or {key:Down} on macOS, Ctrl with {key:Home} or {key:End} on Windows and Linux. In a text of several lines on macOS, Option with {key:Up} or {key:Down} goes to the start or the end of the paragraph. With Shift as well, the same keys select the text. {key:Backspace} or {key:Delete} with Option (on Windows and Linux, Ctrl) deletes a word, and on macOS Cmd with {key:Backspace} deletes back to the start of the line.
- A right click in a text field, in any window, opens a menu with **Cut**, **Copy**, **Paste** and **Select All**; on macOS, a click with Control held does too. From the keyboard it opens at the cursor: by Shift with {key:F10} or the context menu key on Windows and Linux, by Control with {key:Enter} on macOS. In a field that already has the cursor, a right click on the selected text keeps the selection, and elsewhere it moves the cursor there. {key:Escape} or a click outside closes the menu, and what you typed stays.
- What cannot be done is dimmed in this menu: **Cut** and **Copy** without selected text, **Paste** while the clipboard holds no text (in the **Report a Problem** window, neither a text nor a picture or a file), **Select All** in an empty field. On Linux **Paste** is never dimmed.
- On Windows and Linux the **Edit** menu has the same four lines. They are lit while a text field has the cursor, with or without selected text, and dimmed elsewhere.
- When View refuses a command, or a field does not take what you typed, such as a letter in a number field or a page the document does not have, the reason stands first in the status line. It stays until your next command for that document.
- After {key:Tab} or an arrow key has taken you to a control, {key:Escape} gives the keys back to the page; the next {key:Escape} acts on the page.
- An open list stays inside the window: near the right edge it moves left, and where it does not fit under its field it opens over it if there is more room there, and scrolls if it is still too long.
- A tool's settings that do not fit into one row of the options bar go on in the next row.
- While a menu or a field's list is open, the keys it does not use do nothing: nothing runs on the page behind it. The one exception is {cmd:app.quit}: its hot key, with Cmd or Ctrl or on a function key, quits View from there too.
- In the color picker {key:Tab} comes to every control: the fields, RGB or Lab, the kind of an ink, its opacity, printing method and place in the print order, the ready colors, **Reset**, **Cancel** and **OK**. {key:Left} and {key:Right} choose between RGB and Lab, {key:Up} and {key:Down} change the place in the print order, and among the ready colors the arrow keys move and {key:Space} picks. {key:Enter} presses **Reset** or **Cancel** when one of them has the keys, and is **OK** anywhere else.
- While the color picker is open, {key:Escape} closes it, and of the other keys, apart from those it uses itself, only hot keys with Cmd or Ctrl or with a function key run.
- Holding a hot key repeats only these commands: {cmd:view.page.previous}, {cmd:view.page.next}, {cmd:view.zoom.in}, {cmd:view.zoom.out}, {cmd:view.place.previous}, {cmd:view.place.next}, {cmd:ink.alone.next} and {cmd:ink.alone.previous}. Any other command runs once a press.
- On Linux, Alt with the first letter of a menu's name opens that menu, from a text field too.
- On macOS, a click with Control held on the page does what a right click does, with every tool.
- When the graphics card stops working, for example when its driver is updated or reset, View draws every window again by itself, with the same document, place, zoom, tools and inks. On Windows, the windows may stop responding for a few seconds. On Linux with GNOME, the window switcher may then show extra entries with an icon alone, until View is started again.
- If the card stops three times within a minute, the processor draws the windows until View is started again.
- If the card cannot be started again, or stops five times within a minute, a message says so and View closes. A start within a week opens the windows with a file again, as after an update.
