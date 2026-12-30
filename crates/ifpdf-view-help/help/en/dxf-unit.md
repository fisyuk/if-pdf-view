---
covers: cmd:dxf.unit
related: opening-a-file, messages, tape-measure
words: DXF unit, DXF units, drawing unit, no unit, unitless drawing, wrong size, drawing scale, scale factor, millimeters, centimeters, inches, feet, meters, CAD drawing
---
# DXF Drawing Unit

For a DXF drawing that names no unit, View asks which unit and scale its sizes are in.

{scene:dxf-unit}

## How to use

1. Choose {menu:file.open} and pick the drawing. A small window named after the file stands over the top right corner of the document window and asks **What unit is this drawing in?**
2. Click **Millimeters**, **Centimeters**, **Inches**, **Feet** or **Meters**. Beside each unit stands the size of the drawing in it.
3. If the drawing is written larger or smaller than it is, type the factor in **Scale** and press {key:Enter}: the sizes follow.
4. Click **OK**. The drawing is made anew at that size; where the size changes, the whole page is shown.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Unit | The unit the numbers of the drawing are taken in. | **Millimeters**, **Centimeters**, **Inches**, **Feet**, **Meters**; **Millimeters** at first |
| Scale | Multiplies every size of the drawing. | 0.001 to 1000, up to six decimals; 1 at first |

## Good to know

- The question comes each time such a drawing is opened, the same unchanged file too, and starts at **Millimeters** and 1. The answer is saved nowhere.
- The answer holds while the drawing is open: a reload of the changed file and a change of the background keep the unit and the scale. A new version of the file that names its unit is shown in that unit.
- To leave the question unanswered, press {key:Escape} or close the window: the drawing stays in millimeters. A click on the warning about the unit in {panel:view.messages} brings the question back.
- After **OK** that warning is a note, without the warning triangle, and names the unit and the scale. Click it to change them.
- The window does not block the drawing. To find the factor, leave the drawing in millimeters at scale 1, measure a line of known length with {tool:view.tape}, divide the true length by the measured one, and enter the result with **Millimeters** chosen.
- The size beside a unit is the width and height of the drawing's lines, without the page's margin, in the units of lengths chosen by {cmd:view.units}.
- Several drawings opened together ask one at a time: each asks when you go to its tab or window. The question also waits while you hold a mouse button, have a menu open or have a value half typed.
- Where a unit and scale make the drawing larger than 70 m, or too far from its origin, a line under **Scale** says so, and **OK** does nothing.
- A drawing that is already too large in millimeters does not open, so nothing is asked.
- A drawing that names its unit is not asked about.
