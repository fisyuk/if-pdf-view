---
covers: panel:view.layers
related: inks
words: layers, optional content, OCG, layer configuration, configurations, show layer, hide layer, print layer, versions, language versions, processing step, ISO 19593-1, die line, dimmed layer
---
# Layers

The {panel:view.layers} section shows the document's layers as a tree, each with a box for the screen, with an eye in it while the layer is shown, and a printer for print, and lets you show or hide them.

{scene:layers}

## How to use

1. Click a layer's eye (1) to hide it on the screen, and the empty frame in its place to show it again.
2. Right-click a layer to show it alone, with the group it is in and the layers inside it; right-click it again to bring back the layers shown before.
3. Fold or unfold a group of layers by its arrow or by a click on its name.
4. In a file with several layer configurations, pick one in the **Configuration** list above **As printed** to show the layers as it prints them.
5. Click **As printed** (2) to bring back the layers as the configuration shown prints them.
6. Turn on {cmd:layer.all} (3) to draw every layer's content, as if the document had no layers.

## Good to know

- A mark at the right of **As printed** appears when some layers print otherwise than the file's default view has them; its tooltip names them.
- The **Configuration** list is there only when the file has other configurations besides its default. The first row is **Default**, with its name from the file at the right, if it has one. The others go by their names, or by **Configuration** and their place in the list. The list holds the default and up to 1,000 others. Where some of the file's configurations were not read at all, it ends with **… and more, not read**.
- A file opens with its default configuration. A pick holds for this document only and changes nothing in the file, which still prints by its default.
- A pick drops the layers you switched. While the configuration shown is not the default, the status line has **Layer configuration** with its name or number, and the mark on **As printed** and the tooltips compare print with that configuration's default view.
- A name too long for an open list ends with an ellipsis: rest the pointer on it to read it whole.
- The tree also works from the keyboard: see {page:the-window}. There the menu key on a layer's row opens a menu with {cmd:layer.alone}.
- A layer locked by the file does not change. Some layers always show and print, because the file gives them a purpose (Intent) other than viewing (View).
- Point at a layer's name to read whether it prints, how the file's default view has it if that differs, whether the file locks it, and which layers of its set it hides.
- Some layers are one of a set: showing one hides the others.
- Where the file gives a layer a processing step (ISO 19593-1), its tooltip has the line **Processing step** in the file's own words, such as Structural, Cutting.
- A layer with nothing on the page shown is dimmed, and its tooltip says **Not on page** with the page number. A layer with a sublayer on the page is not dimmed for that.
- A sublayer is also dimmed while a layer above it is hidden and everything the sublayer paints on this page belongs to that layer too: its tooltip says **Hidden with** and that layer's name. Its eye still tells and switches the sublayer's own state.
- No layer is dimmed where View cannot tell for sure, as on a page it could not read in full, or, from the first page with a JPEG 2000 image whose color it could not read, on every page with a JPEG 2000 image.
- Showing a sublayer also shows the layers above it in the tree. A layer above stays as it is when it is locked, always shown, or one of a set in which another layer is shown. Hiding a layer leaves the layers above and under it as they are.
- A click on an eye after a layer was shown alone changes only that layer; the rest stays as you see it, and a second right click no longer brings back the layers shown before.
- A click on an eye with {cmd:layer.all} on turns it off and changes that layer. The others stay shown, but locked layers and layers that are one of a set go back to the state they had before. A right click with it on shows that layer alone, even one that was already alone before.
- Nothing in the document changes; the status line tells how many layers differ.
- Content that depends on several layers shows and hides by a rule written in the file.
