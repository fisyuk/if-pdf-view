---
covers: tool:view.gauge
related: tape-measure, deeper-zoom
words: caliper, gauge, type size, x-height, font size, minimum text size, legibility, height, width, live text, font name, hidden text
---
# Size Gauge

{tool:view.gauge} holds a band of a given height or width over the whole view, so you can lay it on one text after another and see what is smaller than the size asked.

{scene:size-gauge}

## How to use

1. Pick {tool:view.gauge} (1). In its options bar, the first button sets **Height** or **Width**, and a click turns it to the other (from an angle, back to **Height**). For a band at a slant, type the degrees in the field beside ∠, or press ∠ to take the angle from the artwork with the next clicks.
2. Click twice on the page or drag: a band appears between two lines (2). For text at a slant, press ∠, click twice along the baseline, then once at the top of the letters.
3. Under **Size**, type a size, choose **Free** to leave it open, or choose a size from the **Sizes** list. The star saves the size in the list.
4. Drag the band or one of its lines onto the next text. To measure the other way once, hold Shift while you click or drag a new band: the width instead of the height, or the height instead of the width.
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
| Snap to edges | A line under the pointer stops on the nearest edge of the artwork. | on at first |
| Type size estimate | Adds the type size to the label of a band under an inch. | off at first |
| Mark in | The color of the band's lines: the swatch left of **Fading**, which opens the color picker. | any color; blue at first |
| Fading | How pale the page outside the band is: 0 keeps its colors, 100 makes a white sheet. | 0 to 100 %, 50 at first |
| {cmd:gauge.reset} | In the band's menu: returns the options to their defaults; your saved sizes stay. | — |

## Good to know

- To place or move a line freely for a moment, hold Cmd on macOS or Ctrl on Windows and Linux.
- The ± beside the size tells how exactly the lines could be placed at that zoom. Zoom in and place them again for a smaller one.
- The list of the **Size** field also opens from the keyboard: with the cursor in the field, hold Alt (Option on the Mac) and press {key:Down}.
- While no band follows the pointer, point at live text: a box beside it gives the font and the type size in points, and says if the font is not embedded. Text wholly under a solid fill, for example a white box, or under an opaque image is not read. Under a gradient, a pattern or a transparent object, and on a very complex page, the box may still appear, so it does not prove that the text is visible.
- Write where a saved size of your own is from in its note: **Where it is from**.
- **Snap to edges** finds the edges from the vectors of the file; under **Staggered cut** of {cmd:repeat.on} it does not snap. In a very dense place of the artwork a line may snap a moment after the pointer stops: wait for it before you click or let go of the button.
- If you choose {cmd:view.draw.stop} while the edges and the text of a heavy page are still being read, the lines do not snap and the box with the font does not appear until you change the view or pick another tool. Turning {cmd:gauge.snap} off and on brings back the snapping alone.
- Hold Alt for {cmd:tool.deeper}: see {page:deeper-zoom}.
