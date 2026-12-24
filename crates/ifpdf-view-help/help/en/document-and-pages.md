---
covers: panel:view.document, panel:view.pages, cmd:view.thumbnails.size, cmd:view.boxes
related: ink-details, fonts
words: PDF version, PDF/X, output intent, ICC profile, color space, page size, trim box, bleed box, media box, crop box, art box, bleed, boxes, box sizes, thumbnails, page pictures, thumbnail size
---
# Document and Pages

The {panel:view.document} drawer tells about the file; the {panel:view.pages} drawer tells about the page and its boxes and shows every page in small.

## How to use

1. Open {panel:view.document} from the left edge: the file's name and size, its PDF version, its PDF/X claim, its output intents with their conditions and profiles, its color spaces and the profiles of its objects.
2. Unfold a list to see its items; a long list ends with "… and more". {cmd:view.info.whole} shows it whole while this document stays.
3. Open {panel:view.pages}: the page's size, rotation and user unit, its Media, Crop, Bleed, Trim and Art boxes with their sizes, and the bleed margins.
4. Turn on Show boxes on the page to draw the boxes over the page, each in its color: {cmd:view.boxes}.
5. Point at a line of any box to read the sizes of the boxes on the page itself.
6. Under All pages, click a page's picture to go to it.
7. Drag the slider beside All pages, {cmd:view.thumbnails.size}, to make the pictures smaller or larger; a row holds as many as fit.

## Settings

| Setting | What it does | Range |
|---|---|---|
| {cmd:view.thumbnails.size} | The width of a page's picture in {panel:view.pages}, one for all documents and kept between starts. | 48 to 202 pixels, 96 at first |

## Good to know

- A box the file does not set is shown as the box it falls back to, such as "not set, as Media".
- Sizes follow the units of the window: {cmd:view.units}.
- The sizes at the boxes come only while the boxes are drawn and the pointer is at one of their lines. They show each drawn box's name and size, as {panel:view.pages} gives them, at the bottom left inside the outer box, and stay in view when that corner is scrolled out of it. Clicks and the wheel go through them to the page.
- A part of the file that cannot be read says so in its line; the rest is shown.
- Under All pages the page in the window is highlighted; the list scrolls to it when the window goes to another page.
- Only the pictures in view are drawn, after the page in the window. Until then, or where a page cannot be drawn or is too large for a small picture, its sheet is white.
- A picture shows its page as the file has it: hiding an ink or a layer, changing an ink's color or turning the view does not change it. It follows {cmd:app.overlay}, as the page in the window does.
- {key:Tab} comes to the slider, where the arrow keys change the size, and then to the pictures, where {key:Enter} or {key:Space} goes to the page.
