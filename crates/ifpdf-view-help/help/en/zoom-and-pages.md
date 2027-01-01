---
covers: panel:view.navigator, cmd:view.zoom.fit, cmd:view.page.next, cmd:view.page.go
related: hand-and-magnifier, document-and-pages, settings
words: blurry lines, soft lines, sharp lines, lower smoothing, zoom, magnification, fit page, actual size, real size, actual size on screen, 100 %, page navigation, thumbnail, overview, go to page, page number, long page, roll, render ahead, prerender, tiles, mouse wheel, turn pages, flip pages, mouse side buttons, back button, forward button
---
# Zoom and Pages

Set how large the page shows, go back to a place looked at before, and move from page to page.

## How to use

1. Type a percent into the zoom field of the toolbar and press {key:Enter}, or open its list: fit, natural size, pixel for pixel and a row of percents.
2. {cmd:view.zoom.in} and {cmd:view.zoom.out} change the zoom around the window's center; {cmd:view.zoom.fit} shows the whole page. The mouse wheel zooms about the point under the pointer.
3. {cmd:view.place.previous} goes back to the place you looked at before, its page, zoom and turn included; {cmd:view.place.next} goes forward again. The side buttons of a mouse do the same.
4. {cmd:view.page.previous}, {cmd:view.page.next}, {cmd:view.page.first} and {cmd:view.page.last} change the page; the {panel:view.pages} drawer shows every page in small to click.
5. To turn pages with the mouse wheel, show the whole height of the page and turn the wheel with Shift held: scroll down for the next page, up for the previous one.
6. To go to a page by its number, type it into the field between the two page arrows of the toolbar and press {key:Enter}; the page count stands after the field.
7. In the {panel:view.navigator} section (1), the frame over the whole page shows the part in the window: drag it to move, drag a rectangle to zoom to it, or turn the wheel over it.

{scene:zoom-and-pages}

## Good to know

- The wheel turns pages when its **Wheel** row is set to **Pages** and the whole height of the page is in view; at first the wheel with Shift is set so. On a taller page it only moves the page up and down: it does not go on to the next page. The **Wheel** rows in {page:settings} set what the wheel does alone, with Shift and with Cmd or Ctrl.
- The zoom field's list also opens from the keyboard: with the cursor in the field, hold Alt (Option on the Mac) and press {key:Down}. The arrows then move through the list, {key:Enter} picks and {key:Escape} closes it.
- The page field is there for a document of two pages or more. A number the document does not have changes nothing: the current page comes back into the field and the status line says why. {key:Escape} drops what you typed. In a narrow window the page count leaves the toolbar before the field does, and the arrows stay.
- A page tens of meters long, such as a roll, fits the window whole, and a zoom under 1 % shows one digit after the point, such as 0.5 %. On a page longer than about 45 m the largest zoom is lower, so that the page is still drawn: the longer the page, the lower it is.
- {cmd:view.zoom.natural} shows the page at its real size on the display the window is on, and 100 % is the same size; every zoom percent counts from it. The size comes from what the system reports for the display: a ruler held to the screen reads what the file says when that size is right; if it is not, set the size under **Display Size** in {page:settings}. When the system reports no usable size, the status line says **Display size unknown**, and pages show as at 72 pixels per inch until you set the size there. {cmd:view.zoom.pixels} gives one display pixel to each pixel of the page at 72 pixels per inch.
- Except at very small zooms, after a zoom with the mouse wheel, {cmd:view.zoom.in}, {cmd:view.zoom.out}, {tool:view.magnifier} or a dragged rectangle, the page is not stretched on the screen: thin lines and barcode bars are as sharp as after {cmd:view.zoom.fit}. So the percent may differ a little from a round number. With a trackpad or the slider in the {panel:view.navigator} section, the zoom is adjusted very slightly when you pause.
- A percent you type or pick and {cmd:view.zoom.natural} stay exact, so thin lines may look a little soft there; one step of zoom in or out makes them sharp. A linked window that keeps a zoom of its own, or stands on a screen with another scaling, may stay a little soft too.
- An image one pixel wide or high, such as a thin rule saved as an image, may not show at a small zoom, where it is narrower than a pixel of the screen: zoom in. A rule drawn as a stroke or a fill does not disappear this way.
- In a tiling pattern set at an angle the steps from tile to tile are whole pixels, so at a small zoom a fine one, such as a hatch, can stand at another angle and look denser or lighter than in print, and change with the zoom. Zoom in to judge its angle.
- When the page's edge is moved into the window, the frame in the {panel:view.navigator} section runs out past the page's picture: it shows where the window stands.
- A view draws in tiles (the squares the page is drawn in): first the screen, quickly and unsmoothed, then sharp; a DXF drawing has no such quick first picture. In a large window the sharp picture may come in parts, the middle first: with **Edge Smoothing** at **4 × 4**, or on a page with many spot colors. A place seen before comes back from memory at once.
- A page you turn to shows its small picture from the {panel:view.pages} drawer, coarse, until the page itself is drawn, where the drawer has drawn that picture. This is so only while the window shows the page as the file has it. With an ink or a layer switched or an ink changed, a substrate, the back side, embedded profiles ignored, {cmd:view.wireframe}, {cmd:repeat.on} or a check that repaints the page, it stays empty until it is drawn: white, or in the color of the substrate.
- When the window rests, View draws ahead, in its free time, the whole page at 100 %, then at twice that, then the other pages, the following ones first, and keeps these tiles in the disk cache. Once they are drawn, a zoom from the whole page to 100 % shows the page at once and sharp a little later, and a zoom in between first shows a picture made from them. A change of the view in any window stops this drawing until the next rest. For a page that fits the window whole at more than 50 %, such as a small label, the first of 200 %, 400 %, 800 % and so on that is at least twice the whole-page zoom takes the place of 100 %. See {page:opening-a-file}.
- {cmd:view.smoothing} switches the smoothing of edges off and on for the document shown, on at the grid chosen in {page:settings}; a choice there applies at once to every open window and to new ones. The lines of a DXF drawing are always smoothed, and the command is not available for it.
- At some zooms a page with very complex graphics cannot be drawn with the smoothing you chose. View then draws it with less, and the status line says **Edge smoothing 2 × 2 at this zoom** or **No edge smoothing at this zoom**. The mark in the {cmd:view.smoothing.set} menu stays at your choice.
