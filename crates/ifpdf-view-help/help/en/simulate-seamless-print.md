---
covers: cmd:repeat.on, cmd:repeat.lines, cmd:repeat.stagger, cmd:repeat.faults, cmd:repeat.size, cmd:repeat.ink, cmd:repeat.step
related: opening-a-file, inks, tape-measure
words: seamless, step and repeat, repeat, wallpaper, continuous pattern, cylinder, sleeve, gravure, flexo, seam, tiling, staggered cut, nesting, labels, die line, plate trim, overhang, layout faults, frame by ink, custom frame, continuous printing, repeat length, stepped and repeated
---
# Simulate Seamless Print

Shows the page among copies of itself, edge to edge, as it prints round a cylinder, or stepped and repeated, so you see whether the pattern meets at the seams.

{scene:simulate-seamless-print}

## How to use

1. Choose {menu:repeat.on}, or click its icon (1) in the {panel:view.quality} section.
2. Under **Repeat by**, choose the box whose edges meet: **Trim box** at first, or **Bleed box**, **Crop box**, **Media box**, **Custom** for a frame of your own, or **By ink…** for a frame taken from an ink.
3. Under **Copies**, choose **All around**, **Left and right**, or **Above and below** for a roll that repeats one way.
4. The seam lines show where the copies meet (2); {cmd:repeat.lines} hides or shows them.

## A frame of your own or from an ink

1. With **Custom**, drag the frame's sides in the window, or type its **Width** and **Height**, which are set about the frame's middle. **File's Box** goes back to a box of the file.
2. With **By ink…**, choose the ink under **Ink** (technical inks come first), then **Bounding box** or **Shape** under **Frame**.
3. With **Shape**, the copies are cut by the ink's outline. In **Step width** and **Step height**, set the step from the start of one copy to the start of the next; at the shape's own width or height the copies touch.

{diagram:box-or-shape}

## Trim, overhang and staggered cut

1. Turn on **Plate trim** to cut the plate's technical margins before the copies meet, or **Overhang** to step the copies closer by the amount, so that each overlaps its neighbor; each by side: **Left and right**, **Top and bottom**.
2. Turn on **Staggered cut** to cut each copy by a die line with interlocking steps; choose the die line's ink under **Die line**.

{diagram:trim-and-overhang}

{diagram:staggered-cut}

## Settings

| Setting | What it does | Range |
|---|---|---|
| Repeat by | The box whose edges meet. | **Trim box**, **Bleed box**, **Crop box**, **Media box**, **Custom**, **By ink…** |
| Width, Height | The size of **Custom**'s frame, set about its middle. | 5 mm or more each way, inside the crop box, or inside the media box with {cmd:view.media} on |
| Ink, Frame | With **By ink…**, the ink the frame is taken from, and whether its box or its shape is used. | **Bounding box**, **Shape** |
| Step width, Step height | With **Shape**, the step from the start of one copy to the start of the next; at the shape's own width or height the copies touch. | from half the shape's side to twice it |
| Copies | The sides the copies meet on. | **All around**, **Left and right**, **Above and below** |
| Plate trim | How much of the plate's margin is cut, by side. | 0, or 1 to 50 mm; 2 at first |
| Overhang | How much closer the copies step, so that each overlaps its neighbor. | 0, or 1 to 50 mm; 2 at first |
| Staggered cut | Cut by a die line of a technical ink. | on, off |
| Seam lines | The lines where the copies meet; beside the checkbox, one swatch opens the color picker for their color. | on, off; any color, red at first |
| Layout faults | Marks where two copies draw at one place and, in a paler tint, where a cut leaves a gap, in the color of the seam lines. | on, off; on at first |

## Good to know

- It cannot be turned on while the page stands at an angle (see {page:rotate-to-angle}): {cmd:view.orientation.reset} first.
- A gap narrower than one or two screen pixels shows only when you zoom in on the seam.
- A box that reaches past the crop box, such as a bleed box out among the marks, can be chosen only while {cmd:view.media} is on; see {page:document-and-pages}.
- The die line's ink must be marked **Technical** in the {panel:view.inks} section. With **Staggered cut**, **Plate trim** gives way to it; **Overhang** acts under the cut too.
- An outline round the whole sheet, drawn in the die line's ink, is left out of the cut only where a carton on the sheet has a window or a line from edge to edge, such as a crease, and the cartons take more than half of the sheet. Otherwise it is read as the die line itself, and the cartons as its windows.
- A label whose window takes more than half of it, with a closed shape inside the window, such as a ring or the window drawn twice, is read as a sheet: the copies are cut along the window, not the label's edge.
- **Overhang** does nothing on a side where the plate is trimmed or where the copies do not meet.
- **Plate trim** is not there with a frame of your own or with **By ink…**. With **Shape** there is neither **Overhang** nor **Staggered cut**.
- **Layout faults** shows only while **Overhang** or **Staggered cut** is on, or with **Shape** chosen. It is apart from the seam lines and takes their color from the same swatch.
- Where the ink has no closed shape on the page, the page repeats by the ink's box, and a line says so.
- A click on an annotation in {panel:view.comments}, or on a code in the list of {check:view.barcodes}, frames its place for a moment in every copy that shows it in the window.
- While {tool:view.barcode} is in your hand, the codes read are outlined in every copy that shows them. An annotation's frame and number, the outline of an object picked in {panel:view.objects} and the page boxes stand once, on the page itself.
- {tool:view.tape}, {tool:view.meter} and {panel:view.navigator} work across the seam.
