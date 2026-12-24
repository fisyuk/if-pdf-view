---
covers: cmd:file.open
related: the-window, messages, settings
words: open, load, drag and drop, open with, recent files, prepare on open, building tiles, tiles, render ahead, prerender, pre-render, open now, dxf, DXF drawing, CAD drawing, ASCII DXF, binary DXF
---
# Opening a File

Open a PDF to view and check it, or a DXF drawing to look at it and measure it.

## How to use

1. Choose {menu:file.open} and pick a PDF or a DXF drawing. Or drag the file from the desktop onto the window. A PDF can also be opened with View from your system's file manager.
2. The file replaces the document the window shows. To keep both, open {cmd:window.new} first.
3. To open a file you opened before, choose File › Open Recent and pick it from the list. {cmd:file.recent.clear} at the end of the list empties it.
4. A large file shows its first page at once and grows sharper as it draws. {cmd:view.draw.stop} stops the drawing; the next change of the view draws again.

## DXF Drawings

View opens a DXF drawing in the text (ASCII) form as a document of one page. The DXF Drawings extension does it, on at first.

1. Choose {menu:file.open} and pick the drawing, or drag it onto the window.
2. Open {panel:view.pages}: the Art box has the real size of the drawing, and the page adds a margin round it.
3. Hide or show its layers in {panel:view.layers}; a layer that is off or frozen in the drawing starts hidden.
4. Measure with {tool:view.tape} or {tool:view.gauge}.
5. Read {panel:view.messages} to learn what the drawing does not show.

- Lines, arcs, circles, ellipses, polylines, splines and blocks are shown. Text, dimensions and hatches are not, nor are objects of the paper layout or outside the plane of the drawing, or blocks kept in another file.
- The lines are very thin at every zoom, in the colors of the drawing's color numbers, with color 7 white. Line weights and true colors are not read, and dashed lines are drawn solid.
- The black ground is part of the page: {tool:view.meter} reads Black 100 % on it, and the substrate color does not show.
- A drawing that names no unit is taken as millimeters, and a warning says so.
- A binary DXF does not open: save the drawing as an ASCII DXF. A drawing larger than 70 m, or too far from its origin, does not open either.
- Layer names that are not in UTF-8, as older drawings can have, may show garbled.
- With the extension switched off in {page:settings}, a drawing does not open; one already open stays.

## Prepare on Open

When {cmd:app.prepare} is on in {page:settings}, as it is at first, View draws the whole page at 100 % or more before the page opens, so that every zoom from the whole page to 100 % then shows at once.

1. Open the file: the page shows whole.
2. If the drawing takes more than a moment, the page dims under "Building tiles…", a bar and the percent done, and the status line says "Opening…".
3. Wait for the page to open, or click Open Now or choose {cmd:view.draw.stop} to open it at once with what is ready.

## Good to know

- Open Recent lists the last ten files you opened, the newest first, and keeps them between launches. A file that fails to open is not added. If a listed file was moved or deleted, it stays in the list, and choosing it gives a message. The menu shows only when the list is not empty.
- View never writes to the file it shows.
- A file that cannot be opened gives a message in {panel:view.messages}, never a crash.
- While a page waits for its tiles, a command that changes the view or acts on the page through a tool is refused with a message, and clicks and drags on the page do nothing. The menus, {page:settings}, other windows and closing the window work.
- When {cmd:app.prepare} is off, the page opens sooner, and the same tiles are drawn while the window rests.
- The tiles are kept in the disk cache. The tiles drawn ahead for one document take at most half of Disk Cache; when a large page fills that half, it opens with what is ready.
