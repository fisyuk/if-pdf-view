---
covers: tool:view.gauge
related: tape-measure, deeper-zoom
words: caliper, gauge, type size, x-height, cap height, snap to edges, page box, font size, minimum text size, legibility, height, width, live text, font name, hidden text
---
# Size Gauge

{tool:view.gauge} holds a band of a given height or width over the whole view, so you can lay it on one text after another and see what is smaller than the size asked.

{scene:size-gauge}

## How to use

1. Pick {tool:view.gauge} (1). In its options bar, the first button sets **Height** or **Width**, and a click turns it to the other (from an angle, back to **Height**). For a band at a slant, type the degrees in the field beside ∠, or press ∠ to take the angle from the artwork with the next clicks.
2. Click twice on the page or drag: a band appears between two lines (2). For text at a slant, press ∠, click twice along the baseline, then once at the top of the letters.
3. Under **Size**, type a size, choose **Free** to leave it open, or choose a size from the **Sizes** list. The star saves the size in the list.
4. Drag the band or one of its lines onto the next text. In the picture the band is 1.2 mm high: the small letters of the left words fill it, those of the right words end below its upper line, so their x-height is smaller. To measure the other way once, hold Shift while you click or drag a new band: the width instead of the height, or the height instead of the width.
5. To change the color of the lines, click the color swatch left of **Fading**: click a ready color, or type or pick any other and press **OK**. Type the **Fading** in percent beside it. Right-click the band for **Save**, {cmd:gauge.snap}, {cmd:gauge.estimate} and {cmd:gauge.reset}.
6. Press {key:Escape} to clear the band.

{diagram:clicks-at-a-slant}

## Settings

| Setting | What it does | Range |
|---|---|---|
| Height, Width | The first button of the bar: the band's direction; a click turns it to the other, and from an angle to **Height**. | **Height** at first |
| Angle | The ∠ button: clears the band and the field of degrees; the next clicks take the angle, then the height, from the artwork. | — |
| degrees | The field beside ∠: the band's angle in effect, counterclockwise from the level; empty while the angle is taken from the artwork. | degrees |
| Size | The band's size, or **Free**. | a length in the window's units |
| Sizes | Your saved sizes. | **Save**, **Name**, **Remove** |
| Snap to edges | A line under the pointer stops on the nearest edge of the artwork, on the page's edge or on a page box drawn on the page. | on at first |
| Type size estimate | Adds the type size to the label of a band under an inch. | off at first |
| Mark in | The color of the band's lines: the swatch left of **Fading**, which opens the color picker. | any color; blue at first |
| Fading | How pale the page outside the band is: 0 keeps its colors, 100 makes a white sheet. | 0 to 100 %, 50 at first |
| {cmd:gauge.reset} | In the band's menu: returns the options to their defaults; your saved sizes stay. | — |

## Good to know

- To place or move a line freely for a moment, hold Cmd on macOS or Ctrl on Windows and Linux.
- On a page turned with {page:rotate-to-angle}, a band already placed stays on the artwork, and a new one takes its direction as you see it on the screen.
- A small hourglass at the pointer marks a line that has snapped to an edge.
- The ± beside the size tells how exactly the lines could be placed at that zoom. Zoom in and place them again for a smaller one.
- The band's menu also opens from the keyboard, while the page has the keys: by Shift with {key:F10} or the context menu key, on macOS by Control with {key:Enter} (see {page:the-window}).
- The list of the **Size** field also opens from the keyboard: with the cursor in the field, hold Alt (Option on the Mac) and press {key:Down}.
- Write where a saved size of your own is from in its note: **Where it is from**.
- Page boxes catch only while they are drawn: {cmd:view.boxes}, or {cmd:view.media} for the frame of the crop box. With {cmd:repeat.on}, the page's own edge does not catch.
- **Snap to edges** finds the edges of the artwork from the vectors of the file; under **Staggered cut** of {cmd:repeat.on} a line does not snap to the artwork. In a very dense place of the artwork a line may snap a moment after the pointer stops: wait for it before you click or let go of the button.
- If you choose {cmd:view.draw.stop} while the edges and the text of a heavy page are still being read, the lines do not snap to the artwork and the box with the font does not appear until you change the view or pick another tool. Turning {cmd:gauge.snap} off and on brings back the snapping alone.
- Hold Alt for {cmd:tool.deeper}: see {page:deeper-zoom}.
- While no band follows the pointer, point at live text: a box beside it gives the font and the type size in points, and says if the font is not embedded. Under them are **x-height** and **Cap height** in the units of the window ({cmd:view.units}), measured on the letters of the embedded font. A height is left out if the font has no suitable letter for it. Both are left out if the font is not embedded, or if the file does not say which characters its glyphs stand for. Text wholly under a solid fill, for example a white box, or under an opaque image is not read. Under a gradient, a pattern or a transparent object, and on a very complex page, the box may still appear, so it does not prove that the text is visible.
- The box also passes over text whose inks are all hidden in the {panel:view.inks} section, and reads shown text under or beside it. An ink at 0 % does not count, so black text is not read with Black hidden; white text counts by all the inks of its color. The exception is a page that blends transparency in a color space other than DeviceCMYK, such as DeviceRGB: there text in a process ink counts as set in all four. Where only a part of the page blends that way, this is not taken into account, so black text in it may be passed over although it shows. Text in the registration color is read while any ink is shown.

{diagram:heights-of-letters}
