---
covers: panel:view.objects
related: the-window, tape-measure
words: objects, forms, form XObject, step and repeat, layout, sheet layout, gang run, imposition, grid, copies, group, item, station, nesting, tree
---
# Objects

The {panel:view.objects} drawer lists the page's Form XObjects (parts kept in the file as one thing and placed once or many times, such as the labels on a sheet) as a tree, so you can see how a sheet is built and find any of these objects on the page.

{scene:objects}

## How to use

1. Open {panel:view.objects} (1) from the left edge. The first line tells the page; the tree appears once the objects are read.
2. Move the pointer over a row, or come to it by the keys: the box of its object is outlined on the page.
3. Click a row to select it. Its box (2) stays outlined while {panel:view.objects} is open and the pointer is on no other row, and its properties show under the tree. In the picture the copy **10 of 12** is selected.
4. Fold or unfold an object's row by its arrow or by a double click on the row. A group opens at first, unless it is a grid of copies; every other object with objects inside starts folded.
5. Under the properties, click {cmd:objects.show} (3): the box of the selected object fills the window.

## Good to know

- Each row has the object's name and, at the right, its size on the page in the units of the units button. A grid of copies, such as the one in the picture, reads **3 × 4, 12 copies** and unfolds to its copies, each marked like **10 of 12**.
- An object with no layout data is a **Form** with its size. When a layout program has written its data into an object, a group takes its **Object name**, else its name, alias or content name, and any other object its name, alias or content name; without a name the row says **Group**, **Item** or **Form**.
- The properties show only what the object has: **Name**, **Alias**, **Content name**, **Position**, **Size**, **Rotation**, **Trim size**, **Bleed**, **Die shape**, **Margins**, **Page**, **Time stamp** and **Source file**. **Position** is measured as {tool:view.tape} measures, from the top left of the crop box, downward; left of it or above it, where {cmd:view.media} shows the page, the numbers are negative. **Rotation** is 0° to 360°, **mirrored** when the object is flipped.
- A value that is read as the file writes it, its meaning not checked yet, shows **not checked** after it.
- Objects on hidden layers are rows too. While the layers shown hide an object, its row is dimmed: point at its name to read **Hidden by layers**. A dimmed row works as the others do.
- Some objects show by a rule over layers. Their rows are dimmed by that rule, also after you switch one of those layers or pick another layer configuration. Where the file writes the rule inside the object itself, such a row is not dimmed then.
- Rows of one list go in reading order, from the top of their boxes to the left, not in painting order.
- A note under the tree tells what was not read: an object whose data could not be read, a page with too many objects or levels, a text cut short.
- The tree also works from the keyboard: see {page:the-window}.
- Reading a big sheet takes a moment and can be stopped with {cmd:view.draw.stop}.
- Nothing in the document changes. Clicking the page does not select an object: only rows do.
