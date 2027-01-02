---
covers: tool:view.turn.to, cmd:view.turn.to
related: rotate-mirror-back-side, align-by-points, tape-measure
words: rotate, angle, deskew, straighten, skew, skewed scan, slanted artwork, level, rotate view
---
# Rotate to Angle

Turns the view of the page by any angle, to level a skewed scan or to read artwork laid out on a slant; the document does not change.

{scene:rotate-to-angle}

## How to use

1. Choose {menu:view.turn.to}. The options bar shows the field **Angle** (1).
2. Type the angle in degrees, clockwise, and press {key:Enter}.
3. To find an angle by steps, keep the cursor in the field and press {key:Up} or {key:Down}: 0.1° a step, 1° with Shift.
4. Drag the page to move it, as with {tool:view.hand}.
5. Click {cmd:view.orientation.reset} (2) to stand the page upright again. It also takes off mirroring and the back side.
6. Press {key:Escape} to go back to {tool:view.hand}: the angle stays.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Angle | How far the view is turned, clockwise from the upright page. | −360 to 360°; 0 at first |

## Good to know

- The status line says how far the view is turned (3), quarter turns included.
- After a step the picture turns at once and becomes sharp a moment later.
- The angle stays when you go to another page, and when a new version of the file comes in. Another document opens upright.
- {tool:view.tape}, {tool:view.gauge}, {tool:view.meter} and {tool:view.barcode} work on the turned page, and snapping finds the artwork there. What you have set on the artwork stays on it when the angle changes.
- A point is read from the picture on the screen. An area reading, {check:view.coverage}, {check:view.break} and {check:view.overlap} read the page upright, so the angle does not change their numbers.
- The picture in {panel:view.navigator} turns with the page; the page thumbnails stay upright.
- An image that asks to be smoothed when enlarged is drawn without smoothing on a turned page, and the status line says **Images unsmoothed**. While one linked file is at an angle, this holds for all of them.
- Each linked file keeps its own angle, and the field turns the file shown alone. {cmd:view.turn.clockwise} and the other quarter turns and mirroring act on all linked files, and the angles stay. To take a small angle out by clicking the same places in both files, see {page:align-by-points}.
- The page cannot be turned to an angle while {cmd:repeat.on} is on, on the **Differences** tab or in a DXF drawing.
