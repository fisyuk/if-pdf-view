---
covers: cmd:file.open, cmd:file.reload, cmd:dxf.background
related: dxf-unit, the-window, messages, settings
words: open, load, open in a new tab, tabs, open in a new window, open files in, several files, multiple files, drag and drop, open with, recent files, prepare on open, building tiles, tiles, render ahead, prerender, pre-render, open now, dxf, DXF drawing, CAD drawing, ASCII DXF, binary DXF, true color, code page, layer names, garbled names, DOS code page, ISO 8859, DXF text, MTEXT, dimensions, block attributes, solid fill, arrowheads, hatches, hatching, hatch pattern, gradient, leaders, line types, linetype, dashed lines, dash-dot, dotted lines, LTSCALE, thin lines, pale lines, line width, line weight, lineweight, line thickness, thick lines, smooth lines, jagged lines, stepped lines, anti-aliasing, background, black background, white background, light lines, Flatpak, Linux, terminal, command line, flatpak override, large file, file too large, over 2 GB, roll, file not found, permission, Copy the Command, file manager, default program, default app, double click, reload, refresh, auto reload, file changed, changed on disk, overwritten file, new version
---
# Opening a File

Open a PDF to view and check it, or a DXF drawing to look at it and measure it.

## How to use

1. Choose {menu:file.open} and pick a PDF or a DXF drawing, or several files at once. Or drag one file or several from the desktop onto the window. A PDF or a DXF drawing can also be opened from your system's file manager: View is in its Open With list, beside your other programs.
2. One file opened from View, also from **Open Recent**, or dropped onto the page takes the place of the document in the active tab; an empty window or tab takes it itself. To keep that document, choose {cmd:window.tab.new} first, or drop the file onto the row of tabs. Several files opened together open in tabs next to each other, the first of them shown, or each in a window of its own when **Open Files** in {page:settings} is **In a New Window**; no open document is replaced. See {page:the-window}.
3. To open a file you opened before, choose **File › Open Recent** and pick it from the list. {cmd:file.recent.clear} at the end of the list empties it.
4. A large file shows its first page at once and grows sharper as it draws. {cmd:view.draw.stop} stops the drawing; the next change of the view draws again. If part of the window is still coarse after a stop, the status line says "Picture not finished, fine details may be missing".

## When the File Changes on Disk

View notices within a few seconds that another program has saved the file of an open document, also on a network drive, and waits until the writing is over. The status line says "Changed on disk" while the version you see is not the one on the disk.

1. Click **Reload** in the strip "The file has changed on disk" over the page. To go on with the version shown, close the strip with the cross: it returns at the next change of the file.
2. Or choose {menu:file.reload} at any time, with the strip or without it.
3. To have new versions shown by themselves, set {cmd:app.changed} to **Reload at Once** in {page:settings}.

- A file in a tab behind the one shown is looked at when you turn to that tab.
- Only one strip stands over the page. Where a profile other than the PDF's own is also to be told of ({page:document-and-pages}), the strip of the changed file comes first.
- After a reload you stay on the same page, at the same place and zoom, with the same rotation, mirroring, tool and panels, and each ink keeps its state by its name. If the new version has fewer pages, its last page is shown. Layers stay as you switched them when the file lists the same layers in the same order; otherwise they are as the file sets them.
- What belongs to the old version is cleared: the measurements of {tool:view.tape} and {tool:view.gauge}, the points of {tool:view.meter} and the frame held on a barcode.
- With **Reload at Once** the new version waits while you hold a mouse button, have a menu, a list or the color picker open, or have a value half typed in a field of the document window or of an extension panel's own window. After 10 seconds of waiting, a strip says that the file has changed; **Reload** there shows the new version.
- A PDF whose end is missing, such as one cut short, is not reloaded by itself: after a few seconds the strip appears, and **Reload** opens what is there.
- If the new version does not open, the strip says "The new version cannot be opened:" and why, and the version you were looking at stays.
- If you choose **Reload** while the file is still being written, the status line says "Waiting for the file…", and the new version comes once it is written. {cmd:view.draw.stop} stops a reload or this wait; a change you stopped is not reloaded by itself.
- A save that leaves the contents as they were changes nothing on the screen.
- A change that keeps both the size of the file and its modification time is not noticed. {menu:file.reload} reads the file in any case.
- View does not compare the old version with the new one.

## Opening from a Terminal with Flatpak

On Linux, View installed as a Flatpak package has no access to your folders. A file you pick with {menu:file.open}, drag onto the window or open from the file manager opens as usual. A path typed in a terminal does not: View says that the file was not found, or Flatpak does not let View see it. If you work from a terminal, allow View to read your files once:

1. In the window without a document, click **Copy the Command** under the message.
2. Paste the command into a terminal and run it.
3. Close View and start it again.

For a file in your home folder the command is:

flatpak override --user --filesystem=home:ro app.ifpdf.view

For a file elsewhere, such as on another disk, it has host:ro in place of home:ro, and that one command serves every disk. With either, View can read the files and not change them.

- For a file outside your home folder give the whole path, until View has the host:ro permission. With a short path View cannot tell which folder you are in, and offers the command for the home folder, which does not open that file.
- No such command opens a file in /tmp or in a system folder such as /etc: open it with {menu:file.open} or from the file manager.
- When Flatpak keeps View from several files opened together, the message names them all with the same reason, and one command serves them all. If one of them failed for another reason or is in /tmp or a system folder, or if they need different permissions, as a file in your home folder and one on another disk do, the message only names them after “Did not open:”, with no command.
- The command and its button are only in the window without a document. With a document open, take the command from this page.
- When View already has the permission and still does not find the file, it says only that the file was not found: check the path.
- Updates install as before with the permission.
- To take the permission back, run flatpak override --user --reset app.ifpdf.view. It removes every override you set for View.

## DXF Drawings

View opens a DXF drawing, text (ASCII) or binary, as a document of one page. The **DXF Drawings** extension does it, on at first.

1. Choose {menu:file.open} and pick the drawing, drag it onto the window, or open it with View from your system's file manager.
2. Open {panel:view.pages}: the **Art** box has the real size of the drawing's lines, which dimensions, texts, filled solids and hatches do not enlarge. The page holds all that is shown, with a margin round it.
3. Hide or show its layers in {panel:view.layers}; a layer that is off or frozen in the drawing starts hidden.
4. Measure with {tool:view.tape} or {tool:view.gauge}.
5. Read {panel:view.messages} to learn what the drawing does not show.

A drawing is shown on a black background at first. To change it, choose {menu:app.extensions}, click **Settings…** in the row of **DXF Drawings** and pick the **Background**: **Black**; **White**; or **White, Light Lines Darkened**. One choice holds for every drawing and is kept for the next launch. An open drawing changes at once and keeps its zoom, layers and measurements, and with {check:view.misregistration} on, the inks stay moved the same way.

- Lines, arcs, circles, ellipses, polylines, splines, blocks, texts of one line and of many, block attributes, dimensions, filled solids and hatches are shown. Leaders and tables are not, nor are objects of the paper layout or outside the plane of the drawing, or blocks kept in another file.
- A dimension is shown as the drawing file pictures it: View does not make one from the measured points, so a dimension with no picture in the file is not shown. Where the drawing has its fill mode off, solids show as outlines.
- A drawing has nothing for the {panel:view.objects} and {panel:view.comments} drawers, so the left edge has no icons for them: see {page:the-window}.
- Hatches lie under everything else in the drawing. A solid hatch keeps the color of the file on every background, **White, Light Lines Darkened** included; only color 7 turns. The background color of a pattern and the transparency of a hatch are not shown.
- A hatch is shown by its outline alone where the file does not hold its pattern, where it is a gradient or where it has too many lines, and {panel:view.messages} says so. With the fill mode off, every hatch is shown so, with no message.
- Zoomed out, a dense hatch is drawn with only a part of its lines, so that it stays light: they cover no more than about a third of its area, so thicker lines are thinned sooner. A pattern of several directions, such as bricks, may then not look like itself. Zoomed in, every line is there, and {cmd:view.wireframe} shows every line at any zoom.
- {tool:view.tape} and {tool:view.gauge} snap to the boundary of a hatched area, not to the lines of its pattern.
- A DXF names its fonts but does not hold them, so texts are shown in similar letters: a Times font with serifs, a Courier font in letters of one width, any other without serifs, and bold or slanted fonts in the regular weight. {tool:view.gauge} and {panel:view.fonts} name the drawing's own font. Chinese, Japanese and Korean characters stay blank.
- The drawing sets which block attributes are seen: as a rule, all but the invisible ones. A text in several columns is shown as one, vertical writing runs horizontally, and a fill behind a text is not drawn.
- At every zoom a line is as thick as **Line Weight in Drawings** in {page:settings} sets, in screen pixels, and in its own color; slanted lines and curves are smooth. At **Auto**, the first choice, that is 2 pixels on a display at 100 % and 4 at 200 %. {cmd:view.smoothing} is not available for a drawing: its lines are always smoothed.
- Zoomed far out in a very large window, of about 4K (3840 × 2160 pixels) or more, some lines can still look a pixel thicker than others.
- Parallel lines closer than about the line's thickness and a pixel run together, and a circle smaller than the thickness loses its hole: zoom in, or choose a thinner line. Texts, arrowheads, filled solids and the outlines of {cmd:view.wireframe} do not grow with the setting.
- {panel:view.pages} shows thin lines at every choice, and {tool:view.tape}, {tool:view.gauge} and the Quality Control checks do not change with it.
- A line with a true color, set on the line or taken from its layer or block, is shown in it; the others are in the colors of the drawing's color numbers. Color 7 is white on a black background and black on a white one, and a line with a black true color is white on a black background. Other very dark lines are hardly seen on black: choose **White** for them. Texts and solids take their colors the same way. Line weights are not read.
- Dashed, dash-dot and dotted lines are drawn by the drawing's line types, at its line type scale and that of each object. A line begins and ends with a dash, and a circle has no seam. Each segment of a polyline has dashes of its own, unless the drawing runs them along the whole polyline. A line shorter than its pattern is solid. A gap shows what lies below.
- A gap narrower than two screen pixels is not drawn, so zoomed out a dashed line can look solid, and sooner with thicker lines. {cmd:view.wireframe} shows every line whole, and {tool:view.tape} and {tool:view.gauge} measure the whole line, not its dashes.
- Letters and symbols inside line types are not shown, only the dashes. Lines of a type that is not in the file or cannot be read are drawn solid, and where the line types are too large to show, all lines are. {panel:view.messages} says so in each case.
- A black background is part of the page: {tool:view.meter} reads Black 100 % on it, and the substrate color does not show.
- On **White**, light lines, yellow first of all, are hardly seen; white lines, of color 255 or of a white true color, are drawn black.
- On **White, Light Lines Darkened**, light lines are drawn darker than in the file, in the same hue.
- A drawing that names no unit is asked about: a small window asks for its unit and scale, and until you answer it is shown as millimeters. See {page:dxf-unit}.
- A drawing larger than 70 m, or too far from its origin, does not open. Nor does a damaged drawing: the message names the line of the file where it is broken. For a binary DXF it names the byte and advises saving the drawing as an ASCII DXF.
- Layer and block names that are not in UTF-8, as older drawings can have, are read by the code page the drawing names, the Windows, DOS and ISO 8859 code pages among them. They may look garbled where it names none that View knows, or a name does not fit that code page, and {panel:view.messages} then says so. Now and then a very short Chinese, Japanese or Korean name looks garbled too. Where a name writes a character as a code, the character itself is shown.
- With the extension switched off in {page:settings}, a drawing does not open and the **Settings…** button of **DXF Drawings** is dimmed; a drawing already open stays.

## Prepare on Open

{cmd:app.prepare} is off at first: the page opens without waiting, and View draws its tiles for up to 100 % in the background while the window rests. Once they are drawn, a zoom from the whole page to 100 % shows at once, and its edges are smoothed a moment later.

Turn it on when you want that zoom ready from the start, as for a file you zoom into as soon as it opens: View then draws the whole page at 100 % or more before the page opens, and you wait for it.

1. Turn on {cmd:app.prepare} in {page:settings}.
2. Open the file: the page shows whole.
3. If the drawing takes more than a moment, the page dims under "Building tiles…", a bar and the percent done, and the status line says "Opening…".
4. Wait for the page to open, or click **Open Now** or choose {cmd:view.draw.stop} to open it at once with what is ready; the rest is drawn while you look.

- A file that opens in a tab behind the one shown is prepared when you first turn to it.

## Good to know

- **Open Recent** lists the last ten files you opened, the newest first, and keeps them between launches. A file that fails to open is not added. If a listed file was moved or deleted, it stays in the list, and choosing it gives a message. The menu shows only when the list is not empty.
- On a Mac, the system's Open and Save dialogs and the items macOS itself adds to the menus follow the language of macOS, English or Russian, and not {cmd:app.language} in {page:settings}.
- A file opened from your system's file manager goes to the View that is running: at first it opens in a new tab of the window in front, and your document stays. To have it replace that document, set **Open Files from Other Programs** to **In the Same Tab** in {page:settings}; to have it open in a window of its own, set **Open Files** to **In a New Window**.
- A file that does not open leaves no new tab behind: the message is in the window in front. Of several files that open each in a window of its own, one that does not open leaves no window either. One file from another program that was to open in a new window leaves that window there, empty, with the message in it. A file that the check or a command of the window takes when dropped on its page, such as a curve file, still goes to that window.
- Where View is the only program for DXF drawings, a double click on a drawing opens it in View; Windows may first ask which program to use.
- On macOS, while you have chosen no default program for DXF drawings, opening one with View from the file manager can make View the default, even with another program for them installed.
- On Windows, after View is installed beside another program for DXF drawings, a double click on a drawing can make the system ask which program to use.
- On Linux, with no default program chosen for DXF drawings, a double click can open them in View, even where another program opened them before. To keep that program, make it the default.
- On Windows and Linux, when the running View does not answer, as when it hangs, the file opens after a few seconds in another View, in a window of its own.
- A View run as administrator on Windows takes no files from the file manager: they open in another View.
- Before more than ten documents open at once, View asks, for example “Open 11 documents?”. **Open** opens them all; **Cancel** or {key:Escape} opens none of them.
- When some of the files opened together do not open, a message in the window in front names them after “Did not open:”. When just one file fails to open, the message gives the reason, as for a file opened alone. With Flatpak the message for several files can differ, as described above.
- While {check:view.flexo} is on, a curve file dropped together with documents goes to it, and the documents open as they do without the curve.
- When a file takes the place of the document in a window, as one file from {menu:file.open} does, you can go on working with that document while View reads a large PDF or builds the page of a drawing: pan and zoom it, read it with {tool:view.meter} and check it with {check:view.barcodes} and {check:view.coverage}. A tool's menu or a color picker of a mark or of the substrate that you open during this time stays open until the new document comes; one open before closes when the opening begins. {cmd:view.draw.stop} stops both the opening and the drawing of the document shown.
- A PDF opens when it is at most a third of this computer's memory: about 5 GB with 16 GB. A PDF of up to 2 GB opens on any computer, whatever else is open. Over 2 GB, other open files count against that third: when the message says that the file is too large while the other files are open, close them. A new version of an open file is reloaded however many other files are open, if by itself it is within that limit.
- A page with a compressed image of over 1 GB unpacked, such as a long roll saved as one image, is drawn when the image is within a limit that goes by this computer's memory: the more memory, the larger the image may be. Above the limit the page cannot be drawn, and the message says that it is too large or too complex. An image saved as a progressive JPEG is an exception: from about 0.5 GB unpacked it may not be drawn, however much memory this computer has. Save such an image as a baseline JPEG or with lossless compression.
- Opening, viewing and checking a file never writes to it.
- A file that cannot be opened gives a message in {panel:view.messages}.
- While a page waits for its tiles, a command that changes the view or acts on the page through a tool is refused with a message, and clicks and drags on the page do nothing. The menus, {page:settings}, other tabs and windows and closing the window work.
- The tiles are kept in the disk cache, compressed without loss. The tiles drawn ahead for one document take at most half of **Disk Cache**, counted before compression; when a large page fills that half, it opens with what is ready. When the document's last tab or window closes, its tiles are deleted from the disk, unless {cmd:app.cache.free.disk} is switched off in {page:settings}.
