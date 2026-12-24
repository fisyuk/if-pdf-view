---
covers: panel:view.document, panel:view.pages
related: ink-details, fonts
words: PDF version, PDF/X, output intent, ICC profile, color space, page size, trim box, bleed box, media box, crop box, art box, bleed, boxes
---
# Document and Pages

The {panel:view.document} drawer tells about the file; the {panel:view.pages} drawer tells about the page and its boxes.

## How to use

1. Open {panel:view.document} from the left edge: the file's name and size, its PDF version, its PDF/X claim, its output intents with their conditions and profiles, its color spaces and the profiles of its objects.
2. Unfold a list to see its items; a long list ends with "… and more". {cmd:view.info.whole} shows it whole while this document stays.
3. Open {panel:view.pages}: the page's size, rotation and user unit, its Media, Crop, Bleed, Trim and Art boxes with their sizes, and the bleed margins.
4. Turn on Show boxes on the page to draw the boxes over the page, each in its color: {cmd:view.boxes}.
5. Click a page under All pages to go to it.

## Good to know

- A box the file does not set is shown as the box it falls back to, such as "not set, as Media".
- Sizes follow the units of the window: {cmd:view.units}.
- A part of the file that cannot be read says so in its line; the rest is shown.
