---
covers: panel:view.document, panel:view.pages, cmd:view.thumbnails.size, cmd:view.boxes, cmd:view.media, cmd:profiles.used, cmd:simulation.own
related: ink-details, fonts
words: pages not read, not everything was read, PDF version, PDF/X, output intent, simulation profile, wrong profile, foreign profile, profile of an extension, ICC profile, output profile, device link, color space, page size, trim box, bleed box, media box, crop box, art box, bleed, boxes, whole media box, outside the crop box, printer marks, box sizes, thumbnails, page pictures, thumbnail size, black point compensation, BPC, embedded profile, CMYK profile of an object, embedded CMYK profiles ignored
---
# Document and Pages

The {panel:view.document} drawer tells about the file; the {panel:view.pages} drawer tells about the page and its boxes and shows every page in small.

{scene:pages}

## How to use

1. Open {panel:view.document} from the left edge: the file's name and size, its PDF version, its PDF/X claim (what the file says of itself; View does not check it), its output intents and, under **Output intents of pages**, those of single pages, with their conditions and profiles, its **Simulation profile**, its color spaces and the profiles of its objects.
2. A long list ends with "… and more". {cmd:view.info.whole} shows it whole while this document stays.
3. Open {panel:view.pages} (1): the page's size, rotation and user unit, its **Media**, **Crop**, **Bleed**, **Trim** and **Art** boxes with their sizes, and the bleed margins.
4. Turn on **Show boxes on the page** (2) to draw the boxes over the page, each in its color: {cmd:view.boxes}.
5. Point at a line of any box (3) to read the sizes of the boxes on the page itself.
6. To see the bleed and the marks outside the crop box, choose {menu:view.media}: the window draws the whole media box, and a thin frame shows the crop box where it is smaller. The first picture below shows one page cut at its crop box, at the left, and with the whole media box, at the right.
7. Under **All pages**, click a page's picture to go to it.
8. Drag the slider beside **All pages**, {cmd:view.thumbnails.size}, to make the pictures smaller or larger; a row holds as many as fit.
9. To take the ink values of CMYK objects as the file has them, turn off the checkbox **Use embedded profiles of CMYK objects** under **Profiles of objects** in {panel:view.document}, or use {menu:profiles.used}. In the second picture below the checkbox is on, and the profile under it is marked **Converted**.

{scene:media-box}

{scene:document}

## Settings

| Setting | What it does | Range |
|---|---|---|
| {cmd:view.thumbnails.size} | The width of a page's picture in {panel:view.pages}, one for all documents and kept between starts. | 48 to 202 pixels, 96 at first |
| {cmd:view.media} | On: the window shows the whole media box of the page; off: its crop box. It belongs to one document: a new window has it off, and a new tab takes it from the tab it opens beside. | on, off; off at first |
| {cmd:profiles.used} | On: a CMYK object whose embedded profile differs from the **Simulation profile** is converted to it. Off: its ink values are those in the file. It belongs to one document; how files open is set in {page:settings}. | on, off; on at first |

## Good to know

- **Simulation profile** is the CMYK profile that the picture of the page and the ink values go through. View takes the one embedded in the file's output intent, marked “output intent” on the line under its name; of several output intents, a PDF/X one with a usable profile goes first. A usable profile is a CMYK output profile: that of a scanner, a display or a device link is passed over. If none is usable, it takes ISO Coated v2 (built-in). A name too long for the drawer ends in "…"; the mark under it stays in view.
- **Output intent not used**: gives the reason the file's profile is passed over: no embedded profile, profile outside the file, a color space other than CMYK, not an output profile, too large or damaged. A file without an output intent has no such line. Nor is there one when the output intent's profile is not read because the file has too many profiles: the intent's **Profile** line says so.
- The **Profile** line of an output intent tells a missing profile from one that cannot be read. **none embedded** means the file embeds none. **embedded, but could not be read** is followed by the cause: too large, the data is damaged, or a part of PDF that is not supported yet. Where the file has too many profiles, the line says **embedded, but not read: the file has too many profiles**. The intents of single pages say the same.
- Through the file's profile, RGB, Lab and ICC-based colors are converted to its printing condition, so their ink values differ from those through ISO Coated v2. An object tagged with that same profile keeps its numbers. A CMYK object with another embedded profile is converted too, while {cmd:profiles.used} is on. DeviceCMYK, DeviceGray and spot values stay as the file has them, with two exceptions where they can differ: DeviceCMYK for which the file sets a DefaultCMYK color space with another profile, and objects inside a transparency group of another color space.
- RGB, Lab and ICC-based colors are converted with black point compensation, so dark shades stay apart, in the ink values and on screen alike. Where the file turns it on or off for an object, the file's choice is used. DeviceCMYK and spot values are not changed by it, but for the two exceptions above.
- {cmd:profiles.used} is there when the file has a CMYK object with an embedded profile other than the **Simulation profile**. It acts on the picture of the page, its separations, total ink coverage and {tool:view.meter} alike; the file does not change. Pictures of pages in {panel:view.pages} always use the profiles.
- Under **Profiles of objects** each profile has its name and, under it, **Converted** or **Ignored** with its pages. A profile that is not CMYK, or is the **Simulation profile** itself, has neither word. Embedded profiles that could not be read or were not checked stand there as one row for each cause, with its pages: **Not read: too large**, **Not read: too many profiles**, **Not read: damaged** or **Not checked: too many profiles**. Such a row says **May be converted** while the profiles are used, and **Ignored** while they are ignored.
- While the profiles are ignored, the status line says "Embedded CMYK profiles ignored" in yellow. An ignored profile leaves the object as DeviceCMYK, overprint mode 1 included, so more than the ink values may change.
- With the file's profile the status line says "sRGB preview by the output intent": the screen is still no proof of color.
- View itself takes no profile but the file's output intent or ISO Coated v2 (built-in), and has no switch to another. Where an extension gives another CMYK profile, that one is used instead. The output intents that PDF 2.0 gives single pages are listed with their pages, but neither the picture nor the ink values go through them.
- When the output intent's profile is damaged, too large or not an output profile, or the file has too many profiles, View warns of it: under **About This File** in {panel:view.messages}, and in the status line, in yellow right after the page number, with **Output intent not used:** and the reason. Where a PDF has no CMYK profile of its own, the status line says **Simulation profile: ISO Coated v2 (built-in)**, not in yellow.
- A profile that an extension gives in place of the file's own is named in yellow right after the page number: **Simulation profile:**, its name and **in place of the output intent**, or **in place of ISO Coated v2 (built-in)** where the file has no usable profile. Why the file’s own output intent is not used is then told under **About This File** alone.
- Where colors may no longer match under that profile, a strip over the page says **Previewed with** its name, **not this PDF’s** profile, and **About This File** tells more. It needs a usable profile in the file and, besides, RGB, Lab or gray with a profile, an RGB or gray transparency group that converts colors, or, while {cmd:profiles.used} is on, a CMYK object with another embedded profile. A file of CMYK, DeviceGray and spot inks alone gets no such strip, nor does a profile of five, six or seven inks.
- {cmd:simulation.own} in that strip takes the extension's profile back from the document; it is gray while another profile is being read. A profile given for the files you open stays, so the next file opens with it. The cross closes the strip until another profile is given or the file is opened anew; the warning and the status line stay.
- While two files blink, there is no such strip. On the **Differences** tab it is about the second file.
- An extension can also give a profile of five, six or seven inks. Only the picture of the page goes through it. Ink values, total ink coverage and warnings are still worked out by the file's profile or ISO Coated v2 (built-in). What the help says about converting to the **Simulation profile** or comparing with it holds for that one too, not for the extension's. The file's Cyan, Magenta, Yellow and Black go to the same inks of the extension's profile. A **Normal** spot ink named as one of its other inks, such as Orange, is shown as that ink unless you chose a color for it. Other spot inks are laid over the result. A profile is not taken if neither the names nor the colors of its inks tell which are Cyan, Magenta, Yellow and Black.
- With {cmd:view.media} on, the tools, the checks and {cmd:repeat.on} work outside the crop box too, and a percentage of the area counts all that is shown.
- The switch changes neither the sizes in {panel:view.pages} nor what {panel:view.document} tells. Coordinates are still counted from the top left corner of the crop box, so a point left of it or above it is negative.
- At the turn of the switch the open annotation closes and the barcodes found are cleared. Turning it off also removes a line of {tool:view.tape} or a band of {tool:view.gauge} that ends outside the crop box, and the points of {tool:view.meter} out there.
- A page whose crop box is as large as its media box looks the same either way.
- In a document of more than 4,096 pages, {cmd:view.media} chosen before the boxes of all pages are read takes effect once they are; the window goes on working meanwhile.
- Each document has its own switch, linked ones too: they stay on the same place of the page whichever area each of them shows.
- A box the file does not set is shown as the box it falls back to, such as "not set, as Media".
- Sizes follow the units of the window: {cmd:view.units}.
- The sizes at the boxes come only while a box is drawn, the crop box's frame of {cmd:view.media} too, and the pointer is at one of its lines. They show each drawn box's name and size, as {panel:view.pages} gives them, at the bottom left inside the outer box, and stay in view when that corner is scrolled out of it. Clicks and the wheel go through them to the page.
- A part of the file that cannot be read says so in its line, with the reason; the rest is shown.
- Where something in the file could not be read, a line in {panel:view.document} says "The file was not read in full", or names the pages not read. Rest the pointer on that line to see why, in the engine's own words: first what it said of the parts it refused, then its other messages, ten at most, and how many more there are.
- Under **All pages** the page in the window is highlighted; the list scrolls to it when the window goes to another page.
- Only the pictures in view are drawn, after the page in the window. Until then, or where a page cannot be drawn or is too large for a small picture, its place stays white.
- In a document of more than 4,096 pages the drawer opens before the sizes of all pages are read. Until they are, each page after the 4,096th is taken to have the size of the 4,096th and has no picture; then the list stays where it was.
- Where reading the file information, shown in {panel:view.document}, takes more than a second, the pictures do not wait and show every ink as **Normal**. If the file then gives an ink another kind, they are drawn again.
- A picture shows its page as the file has it: hiding an ink or a layer, changing an ink's color or turning the view does not change it. With {cmd:view.media} on, it shows the whole media box. It follows {cmd:app.overlay}, as the page in the window does.
- {key:Tab} comes to the slider, where the arrow keys change the size, and then to the pictures, where {key:Enter} or {key:Space} goes to the page.
