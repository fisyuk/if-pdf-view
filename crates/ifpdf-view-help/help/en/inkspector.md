---
covers: tool:view.meter
related: total-ink-coverage, simulate-flexo, deeper-zoom
words: densitometer, eyedropper, color picker, ink values, separation values, percentages, dot percentage, TAC, total area coverage, ink area, ink sum, read point
---
# Inkspector

{tool:view.meter} reads each ink's value and the total ink coverage at points of the page or over an area.

{scene:inkspector}

## How to use

1. Pick {tool:view.meter} (1). Its options bar shows What to measure: Points at first.
2. Click a point of the page (2). A box beside the point lists each ink in percent and their total.
3. Shift-click to add more points, up to eight; each is numbered.
4. Hold the button and drag to read on the way; the reading follows the pointer while you hold it.
5. To read an area, choose Area under What to measure, then drag a rectangle. The box gives the area's size, then each ink's mean value with the area it covers, then three rows of totals: Ink area; Total ink coverage, average; and Total ink coverage, max.
6. Right-click or press {key:Escape} to clear the measurement.

## Settings

| Setting | What it does | Range |
|---|---|---|
| What to measure | Points by clicks, or an area by a rectangle. | Points, Area |
| Inkspector Resolution, ppi | The resolution points and areas are read at, in {page:settings}; {check:view.coverage} uses it too, with At Inkspector resolution on. | 72 to 1200 ppi, 300 at first |

## Good to know

- A click reads the inks from the file's plates; dragging with the button held reads the picture on the screen.
- The ink values of RGB, Lab and ICC-based colors depend on the Simulation profile: see {page:document-and-pages}.
- With {check:view.flexo} on, the box shows each ink in the file and on the print; with {check:view.misregistration} on, it reads where the inks are on the screen.
- Hold Alt for {cmd:tool.deeper}: see {page:deeper-zoom}.
- Ink area adds up the area of every ink, so it can be larger than the area you dragged: two inks at 100 % over the same place count twice. A Technical ink, shown in parentheses, is in none of the totals.
- The covered areas are in mm², in² or pt², by the window's units.
- An area too large to read at the Inkspector Resolution is read at a lower one, and the box's last line says which. An ordinary reading shows no resolution.
- Nothing in the document changes.
