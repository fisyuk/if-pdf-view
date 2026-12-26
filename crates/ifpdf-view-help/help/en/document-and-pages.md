---
covers: panel:view.document, panel:view.pages, cmd:view.thumbnails.size, cmd:view.boxes
related: ink-details, fonts
words: PDF version, PDF/X, output intent, simulation profile, ICC profile, color space, page size, trim box, bleed box, media box, crop box, art box, bleed, boxes, box sizes, thumbnails, page pictures, thumbnail size, black point compensation, BPC
---
# Document and Pages

The {panel:view.document} drawer tells about the file; the {panel:view.pages} drawer tells about the page and its boxes and shows every page in small.

## How to use

1. Open {panel:view.document} from the left edge: the file's name and size, its PDF version, its PDF/X claim, its output intents with their conditions and profiles, its Simulation profile, its color spaces and the profiles of its objects.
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

- Simulation profile is the CMYK profile that the picture of the page and the ink values go through. View takes the one embedded in the file's output intent, marked “output intent” on the line under its name; of several output intents, a PDF/X one with a CMYK profile goes first. If none is usable, it takes ISO Coated v2 (built-in). A name too long for the drawer ends in "…"; the mark under it stays in view.
- Output intent not used: gives the reason the file's profile is passed over: no embedded profile, profile outside the file, a color space other than CMYK, too large or damaged. A file without an output intent has no such line.
- Through the file's profile, RGB, Lab and ICC-based colors are converted to its printing condition, so their ink values differ from those through ISO Coated v2. An object tagged with that same profile keeps its numbers. DeviceCMYK, DeviceGray and spot values stay as the file has them, with two exceptions where they can differ: DeviceCMYK for which the file sets a DefaultCMYK color space with another profile, and objects inside a transparency group of another color space.
- RGB, Lab and ICC-based colors are converted with black point compensation, so dark shades stay apart, in the ink values and on screen alike. Where the file turns it on or off for an object, the file's choice is used. DeviceCMYK and spot values are not changed by it, but for the two exceptions above.
- With the file's profile the status line says "sRGB preview by the output intent, not color-managed": the screen is still no proof of color.
- There is no switch to another profile. Output intents that PDF 2.0 gives single pages are not read.
- A box the file does not set is shown as the box it falls back to, such as "not set, as Media".
- Sizes follow the units of the window: {cmd:view.units}.
- The sizes at the boxes come only while the boxes are drawn and the pointer is at one of their lines. They show each drawn box's name and size, as {panel:view.pages} gives them, at the bottom left inside the outer box, and stay in view when that corner is scrolled out of it. Clicks and the wheel go through them to the page.
- A part of the file that cannot be read says so in its line; the rest is shown.
- Under All pages the page in the window is highlighted; the list scrolls to it when the window goes to another page.
- Only the pictures in view are drawn, after the page in the window. Until then, or where a page cannot be drawn or is too large for a small picture, its sheet is white.
- A picture shows its page as the file has it: hiding an ink or a layer, changing an ink's color or turning the view does not change it. It follows {cmd:app.overlay}, as the page in the window does.
- {key:Tab} comes to the slider, where the arrow keys change the size, and then to the pictures, where {key:Enter} or {key:Space} goes to the page.
