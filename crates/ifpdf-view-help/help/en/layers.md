---
covers: panel:view.layers
related: inks
words: layers, optional content, OCG, show layer, hide layer, print layer, versions, language versions
---
# Layers

The {panel:view.layers} section shows the document's layers as a tree, each with an eye for the screen and a printer for print, and lets you show or hide them.

## How to use

1. Click a layer's eye to hide it on the screen, and the empty frame in its place to show it again.
2. Right-click a layer to show it alone, with the layers above and under it; right-click it again to bring back the layers shown before.
3. Fold or unfold a group of layers by its arrow.
4. Click As printed to show the layers as the document prints them: {cmd:layer.printed}.
5. Turn on Show all layers to draw every layer's content, as if the document had no layers: {cmd:layer.all}.

## Good to know

- A note under the tree names the layers that print otherwise than the file's default view.
- A layer locked by the file does not change. A layer whose intent is not the document's is always drawn and printed.
- Some layers are one of a set: showing one hides the others.
- Nothing in the document changes; the status line tells how many layers differ.
- Content tied to layers by a visibility expression shows and hides as the expression says.
