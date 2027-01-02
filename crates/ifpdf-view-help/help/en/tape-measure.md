---
covers: tool:view.tape
related: size-gauge, deeper-zoom, simulate-misregistration
words: ruler, measure distance, length, angle, dimension, tape, trap width, snap to edges, snapping, crease to crease
---
# Tape Measure

{tool:view.tape} measures the distance and the angle between two points of the page.

{scene:tape-measure}

## How to use

1. Pick {tool:view.tape} (1). Its options bar holds **Snap to edges** and the readings to show; a hint stands under it.
2. Drag from one point to the other, or click both ends (2). Near a line or a corner an end snaps to it, and a small sign on the moving end shows what it has caught.
3. Hold Shift to keep the line at steps of 45°; an end then snaps only to a place in that direction.
4. Read the distance and the angle in the label by the line. In the options bar, turn on **Width and height** or **Ends** to see more, and **Clockwise angle** to count the angle the other way.
5. Drag the line with the right mouse button to move it whole: whichever end has the closer place to snap to brings the line there.
6. Press {key:Escape} to clear the line.

{diagram:signs-of-an-end}

{diagram:where-an-end-catches}

## Settings

| Setting | What it does | Range |
|---|---|---|
| Snap to edges | An end stops on a corner, a line end, a crossing or a line of the artwork, on the page's edge or on a page box drawn on the page, the crop box's frame of {cmd:view.media} too. | on at first |
| Width and height | Adds the line's width and height to the label. | off at first |
| Ends | Adds the coordinates of both ends to the label, counted from the top left corner of the crop box, to the right and down; left of it or above it, where {cmd:view.media} shows the page, they are negative. | off at first |
| Clockwise angle | Counts the angle clockwise instead of counterclockwise. | off at first |

## Good to know

- The sign on a caught end is a square on the end of a line, a diamond on a corner, a cross where lines cross and an hourglass on a line. An end that stays in place has a square.
- An end snaps to what is within 6 pixels of the pointer on the screen. A corner, a line end or a crossing wins over a line, unless the line is clearly nearer.
- A line up to 12 pixels wide on the screen catches by its middle, so the distance from one crease to another is exact; a thin dashed line catches in its gaps too. Zoom in until a line is wider, and its sides and corners catch as well, the outer tip of a sharp corner among them. Where View cannot tell a line's width, as with a line scaled more in one direction than the other, that tip may not catch.
- To place or move an end freely for a moment, hold Cmd on macOS or Ctrl on Windows and Linux.
- Page boxes catch only while they are drawn: {cmd:view.boxes}, or {cmd:view.media} for the frame of the crop box. Hidden layers and inks do not catch.
- Snapping finds lines from the vectors of the file: an image catches by its edges, not by what it shows. In a very dense place of the artwork an end may not snap. Where the search takes longer, the end snaps a moment after the pointer stops: wait for it before you click or let go of the button.
- Under **Staggered cut** of {cmd:repeat.on}, an end does not snap to the artwork.
- If you choose {cmd:view.draw.stop} while the edges of a heavy page are still being found, an end does not snap to the artwork until you change the view, pick another tool, or turn **Snap to edges** off and on.
- The line stays when you pick another tool and comes back with {tool:view.tape}.
- Lengths follow the units of the window: {cmd:view.units}.
- Hold Alt for {cmd:tool.deeper} to place an end exactly: see {page:deeper-zoom}.
- With {cmd:repeat.on}, the line measures across the seam, and the page's own edge does not catch.
- On a page turned with {page:rotate-to-angle}, the line stays on the artwork and keeps its length; its angle and **Width and height** are those on the screen, so they show how far off level an edge is.
