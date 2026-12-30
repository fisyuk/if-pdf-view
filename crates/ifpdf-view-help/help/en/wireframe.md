---
covers: cmd:view.wireframe, cmd:wireframe.images
related: the-window, inks, layers
words: wireframe, outlines, outline mode, view mode, paths, vector outlines, image frames, check geometry
---
# Wireframe

Shows only the outlines of the page's objects, on white, so you see how the artwork is built, with what lies under other objects.

{scene:wireframe}

## How to use

1. Click {cmd:view.wireframe} on the toolbar (1), or choose {menu:view.wireframe}.
2. Clear **Image frames** in the options bar (2) to leave the images out.
3. Click {cmd:view.preview} on the toolbar to see the page as it prints again.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Image frames | Draws each image's frame with a cross. Off, images do not show at all. One setting for every window. | on, off |

## Good to know

- Fills and letters show as their outlines, a stroke as the two edges of its painted width, and a very thin stroke as a single line.
- Smooth shadings show their frame, whether **Image frames** is on or off.
- Clipping is applied. White objects and objects covered by others are outlined too.
- Inks and layers you hide leave no outlines.
- Switching from {cmd:view.preview} to {cmd:view.wireframe} turns {cmd:view.boxes} on; you can turn it off again.
- {cmd:view.wireframe} does not run together with {check:view.coverage}, {check:view.break} or {check:view.overlap}: turning one of them on brings back {cmd:view.preview}, and {cmd:view.wireframe} ends the check.
- The mode belongs to the document: a new window opens in {cmd:view.preview}, and a new tab in the mode of the tab it opens beside.
