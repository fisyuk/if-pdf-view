---
covers: panel:view.objects, cmd:objects.view
related: layers, the-window, tape-measure
words: objects, forms, form XObject, step and repeat, layout, sheet layout, gang run, imposition, grid, copies, repeats, rows, columns, step, gap, overlap, group, item, station, nesting, tree, structure, layers
---
# Objects

The {panel:view.objects} drawer shows how a page is built: its layers and Form XObjects (parts kept in the file as one thing and placed once or many times, such as the labels on a sheet) as a tree, and its repeats with their grid, step and gap.

{scene:objects}

## How to use

1. Open {panel:view.objects} (1) from the left edge. Its head has the switch **Structure** | **Imposition** and the page number; the tree appears once the objects are read.
2. Move the pointer over the row of an object, or come to it by the keys: the box of the object is outlined on the page.
3. Click a row to select it. Its box (2) stays outlined while {panel:view.objects} is open and the pointer is on no other row, and its facts show at the foot of the drawer. In the picture the copy **10 of 12** is selected.
4. Fold or unfold a row by its arrow or by a double click on it.
5. Under the facts, click {cmd:objects.show} (3): the box of the selected object fills the window.
6. Switch to **Imposition** and click the row of a repeat to read its grid, step and gap; unfold the row to see the copies.

{scene:imposition}

## Good to know

- In **Structure** the layers of the whole document stand first, each with its eye (see {page:layers}), and every object of the page stands under the layer it is placed on. **On several layers** holds the objects placed on more than one, and **Placed outside the layers** those the page places outside any layer; what is inside them may still lie on layers.
- At first a layer with sublayers and a group are open; a layer with objects alone, a grid of copies and every other object with objects inside start folded.
- Each row of an object has its name and, at the right, its size on the page in the units chosen by {cmd:view.units}. A grid of copies, such as the one in the picture, reads **3 × 4, 12 copies** and unfolds to its copies, each marked like **10 of 12**.
- A copy does not unfold where the copies make full rows and columns and together cover a quarter or more of the page, or of the object they stand in: its row says its place, such as **3 of 28**.
- An object with no layout data is a **Form** with its size. When a layout program has written its data into an object, a group takes its **Object name**, else its name, alias or content name, and any other object its name, alias or content name; without a name the row says **Group**, **Item** or **Form**.
- The facts of an object show only what it has: **Name**, **Alias**, **Content name**, **Position**, **Size**, **Rotation**, **Trim size**, **Bleed**, **Die shape**, **Margins**, **Page**, **Time stamp** and **Source file**. **Position** is measured as {tool:view.tape} measures, from the top left of the crop box, downward; left of it or above it, where {cmd:view.media} shows the page, the numbers are negative. **Rotation** is 0° to 360°, **mirrored** when the object is flipped.
- **Layers** names the layers an object is placed on, **Layers inside** those of the objects inside it, and **Hidden inside**, such as **1 of 12**, how many of those the layers shown hide. Layers of text and lines drawn inside an object are not listed.
- A value that is read as the file writes it, its meaning not checked yet, shows **not checked** after it.
- While the layers shown hide an object, its row is dimmed: point at its name to read **Hidden by layers**. A dimmed row works as the others do.
- Some objects show by a rule over layers. Their rows are dimmed by that rule, also after you switch one of those layers or pick another layer configuration. Where the file writes the rule inside the object itself, such a row is not dimmed then. A layer followed by **by a condition** is one such a rule names.
- A repeat in **Imposition** is two or more copies of one thing on a full grid, or an object that holds nothing but copies of one thing. Separate objects with the same content count as one thing. What looks the same but is written in the file another way does not, so a page with no repeat found may still be an imposition.
- Repeats that lie over each other, such as die lines on one layer and the design on another, stand as one. The repeats that cover the most stand first.
- **Step** runs from the lower left corner of a copy to that of its neighbor. **Gap** is between the boxes of neighboring copies (/BBox of the Form XObject), which may be larger than the trim size; where they overlap, it reads **Overlap**. Uneven distances show as the least and the greatest.
- Rows of one list of objects go in reading order, from the top of their boxes to the left, not in painting order.
- A note under the tree tells what was not read: an object whose data could not be read, a page with too many objects or levels, a text cut short.
- The tree also works from the keyboard: see {page:the-window}.
- Reading a big sheet takes a moment and can be stopped with {cmd:view.draw.stop}.
- Nothing in the document changes. Clicking the page does not select an object: only rows do.
- A DXF drawing has no such objects: its layers are in the {panel:view.layers} section, and the left edge has no icon of this drawer for it, though the **Window** menu still opens it.
