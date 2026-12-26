---
covers: panel:view.objects
related: the-window, tape-measure
words: objects, forms, form XObject, step and repeat, layout, sheet layout, gang run, imposition, grid, copies, group, item, station, nesting, tree
---
# Objects

The {panel:view.objects} drawer lists the forms of the page (Form XObjects: parts kept as one object and placed once or many times, such as the labels on a sheet) as a tree, so you can see how a sheet is built and find any form on the page.

## How to use

1. Open {panel:view.objects} from the left edge. The first line tells the page; the tree appears once the forms are read.
2. Move the pointer over a row: the box of its form is outlined on the page.
3. Click a row to select it. Its box stays outlined while {panel:view.objects} is open and the pointer is on no other row, and its properties show under the tree.
4. Fold or unfold a form's row by its arrow. A group opens at first, unless it is a grid of copies; every other form with forms inside starts folded.
5. Under the properties, click {cmd:objects.show}: the box of the selected form fills the window.
6. When a list is longer than 50 rows, click **… and N more** to show it whole.

## Good to know

- Each row has the form's name and, at the right, its size on the page in the units of the units button. A grid of copies reads **4 × 7, 28 copies** and unfolds to its copies, each marked **3 of 28**.
- A form with no layout data is a **Form** with its size. When a layout program has written its data into the form, a group takes its object's name, else its name, alias or content name, and any other form its name, alias or content name; without a name the row says **Group**, **Item** or **Form**.
- The properties show only what the form has: **Name**, **Alias**, **Content name**, **Position**, **Size**, **Rotation**, **Trim size**, **Bleed**, **Die shape**, **Margins**, **Page**, **Time stamp** and **Source file**. **Position** is measured as {tool:view.tape} measures, from the top left of the page shown, downward. **Rotation** is 0° to 360°, **mirrored** when the form is flipped.
- A value that is read as the file writes it, its meaning not checked yet, shows **not checked** after it.
- Forms that optional content hides are rows too. Rows of one list go in reading order, from the top of their boxes to the left, not in painting order.
- A note under the tree tells what was not read: a form whose data could not be read, a page with too many forms or levels, a text cut short.
- Reading a big sheet takes a moment and can be stopped with {cmd:view.draw.stop}.
- Nothing in the document changes. Clicking the page does not select a form: only rows do.
