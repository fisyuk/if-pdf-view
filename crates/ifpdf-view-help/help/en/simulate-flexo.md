---
covers: check:view.flexo, cmd:flexo.curve, cmd:flexo.ink
related: highlight-break, inkspector
words: flexo, flexography, dot gain, tone value increase, TVI, minimum dot, highlight, bump curve, print curve, CSV curve, ACV, AMP, hand-drawn curve, curves per ink, spot ink curve, plate compensation, flexo highlights
---
# Simulate Flexo

Shows roughly how the highlights will come out on a flexo press: tints below the minimum dot drop out, the minimum dot prints larger, and the dot gain (TVI) falls away up to a tone value you set.

The light end of two vignettes, on the left as in the file, on the right with a **Minimum dot** of 5 % that **Prints at** 12 %:

{scene:flexo-off-and-on}

{scene:simulate-flexo}

## How to use

1. In the {panel:view.quality} section, click {check:view.flexo} (1).
2. Type the **Minimum dot**, what it **Prints at** and **Gain up to**. The highlights of the page change at once (2), and the graph shows the ink on the print by the ink in the file.
3. Or drag the handles on the graph. Switch the graph between 0–20 % and 0–100 %, or fold it.
4. To print by your press's own curve, click **Load Curve…** and choose its file. The loaded curve shows on the same graph. In the picture below the file has a common curve and one for each process ink.
5. With an .acv or .amp file, choose a curve for each spot ink in the list by its name under the graph.
6. With such a file, point at a curve's name under the graph to see its line over the others.
7. Pick {tool:view.meter} and click a place: it shows each ink in the file and on the print.

{scene:load-curve}

{diagram:flexo-numbers}

## Settings

| Setting | What it does | Range |
|---|---|---|
| Minimum dot | The smallest dot that holds and prints; tints below it drop out. The same as in {check:view.break}. | 0, or 0.4 to 50 %; 2 at first |
| Prints at | What the minimum dot comes out as on the print. | from the minimum dot to under **Gain up to**; 5 at first |
| Gain up to | The percent up to which highlight dot gain is added. | over **Prints at**, to 100 %; 50 at first |
| Compensated plates | With a curve that holds the plates' compensation: the print of plates made with it, or without it. | on, off |
| A spot ink's curve | With an .acv or .amp file: which of its curves the spot ink prints by. View keeps the choice by the ink's name, for other files too. | **Common**, **None**, Cyan, Magenta, Yellow, Black; **Common** at first |
| Graph | The part of the curve the graph shows. | 0–20 %, 0–100 % |

## Good to know

- It is a rough picture of the highlights, not a proof. It holds for every printing ink shown, so an ink printed by offset loses its highlights here too.
- The page is shown without edge smoothing. Do not use it on files already screened (halftoned).
- Take the press curve, the tone on the print against the tone in the file, not the compensation curve that goes into the plates. View warns when a curve mostly lowers the tone values.
- With an .acv or .amp file, the inks named Cyan, Magenta, Yellow and Black print each by its own curve and then by the common one. A spot ink set to one of them prints as that ink does; one set to **None** prints as in the file, but the minimum dot and **Prints at** still hold for it.
- With such a file an ink's tint drops out below the minimum dot or below the point where its own curve starts to print, whichever is higher. The minimum dot cannot be set lower than the earliest point at which any of the file's curves prints.
- An .acv or .amp file names neither its color mode nor its inks: View takes its curves as the common one, Cyan, Magenta, Yellow and Black, in this order, so save it from a CMYK picture. A curve after these five is left out, with a note.
- An .amp file with one curve holds the common one alone; with exactly three, they are Cyan, Magenta and Yellow, with no common one.
- A curve file is one View knows from curve software, an .acv file (version 4 or 5 of that format) of curves saved in an image editor, an .amp file of curves drawn by hand there, or CSV or text with two numbers on each line: the percent in the file, 0 to 100, and on the print, 0 to 105; over 100 counts as 100. Curves in XML are not read.
- A curve drawn by hand is exact in .amp and smoothed in .acv: load the .amp file. View knows it by its extension.
- When the curve's file changes, **Read Again** takes it again; **Remove Curve** goes back to the numbers.
