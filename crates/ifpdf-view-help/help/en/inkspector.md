---
covers: tool:view.meter
related: total-ink-coverage, simulate-flexo, deeper-zoom, document-and-pages
words: densitometer, eyedropper, color picker, ink values, separation values, percentages, dot percentage, TAC, total area coverage, ink area, ink sum, read point, original values, converted values, embedded profile
---
# Inkspector

{tool:view.meter} reads each ink's value and the total ink coverage at points of the page or over an area.

{scene:inkspector}

## How to use

1. Pick {tool:view.meter} (1). Its options bar shows **What to measure**: **Points** at first.
2. Click a point of the page (2). A box beside the point lists each ink in percent and their total.
3. Shift-click to add more points, up to eight; each is numbered.
4. Hold the button and drag to read on the way; the reading follows the pointer while you hold it.
5. To read an area, choose **Area** under **What to measure**, then drag a rectangle. The box gives the area's size, then each ink's mean value with the area it covers, then three rows of totals: **Ink area**; **Total ink coverage, average**; and **Total ink coverage, max**.
6. Right-click or press {key:Escape} to clear the measurement.

## Settings

| Setting | What it does | Range |
|---|---|---|
| What to measure | **Points** by clicks, or an area by a rectangle. | **Points**, **Area** |
| Inkspector Resolution, ppi | The resolution points and areas are read at (on a DXF drawing, areas alone), on the **Tools** tab of {page:settings}; {check:view.coverage} uses it too, with **At Inkspector resolution** on. | 72 to 1200 ppi, 300 at first |

## Good to know

- A click reads the ink values from the file; dragging with the button held reads them from the picture on the screen.
- On a DXF drawing a point is read as the picture shows it, not at **Inkspector Resolution**, so it is read anew after a zoom or another **Line Weight in Drawings**. An area there is read at **Inkspector Resolution** with the thinnest lines. The loupe does not change what a point reads: see {page:deeper-zoom}.
- The box lists every ink above zero. For points on a page of up to 12 inks, it lists the page's other inks of the {panel:view.inks} section at zero too.
- Where the box is too tall for the window, the inks at the end of the list are left out, and a line **+ n more** says how many. The totals and the notes stay. A taller window shows more inks.
- The ink values of RGB, Lab and ICC-based colors depend on the **Simulation profile**: see {page:document-and-pages}. Under a profile of five, six or seven inks from an extension, they depend on the file's profile or ISO Coated v2 (built-in) instead.
- Click a CMYK object converted by its embedded profile: the box has the columns **Original** and **Converted**, a total for each and a line with the profile. **Original** is the ink values as they are with {cmd:profiles.used} off. With {check:view.flexo} on there is a third column, **Print**.
- Where transparency mixes the colors, there is no column **Original**, and a line says so. With several points there is none either: lines under the table tell which points are converted and by which profile.
- **Original** does not show while you drag, in an area reading, with {check:view.misregistration} on, at a point that {cmd:repeat.on} reads in several places, or while the profiles are ignored.
- With {check:view.flexo} on, the box shows each ink in the file and on the print; with {check:view.misregistration} on, it reads where the inks are on the screen.
- While the layers on the screen are switched from those that print, or {cmd:layer.all} is on, the box says **Layers not as printed**: the values are those of the picture shown. {cmd:layer.printed} brings back the layers that print.
- A layer configuration picked in {panel:view.objects} is no such switch: the values are then those of that configuration, not of the default one the file prints by, and the box does not say so.
- Hold Alt for {cmd:tool.deeper}: see {page:deeper-zoom}.
- **Ink area** adds up the area of every ink, so it can be larger than the area you dragged: two inks at 100 % over the same place count twice. A **Technical** ink, shown in parentheses, is in none of the totals.
- The covered areas are in mm², in² or pt², by the window's units.
- An area too large to read at the **Inkspector Resolution** is read at a lower one, and the box's last line says which. An ordinary reading shows no resolution.
- Nothing in the document changes.
