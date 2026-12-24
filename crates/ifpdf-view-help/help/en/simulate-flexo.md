---
covers: check:view.flexo, cmd:flexo.curve
related: highlight-break, inkspector
words: flexo, flexography, dot gain, tone value increase, TVI, minimum dot, highlight, bump curve, print curve, CSV curve, plate compensation, flexo highlights
---
# Simulate Flexo

Shows roughly how the highlights will come out on a flexo press: ink weaker than the minimum dot is gone, the minimum dot prints larger, and the gain falls away up to a level you set.

{scene:simulate-flexo}

## How to use

1. In the {panel:view.quality} section, click {check:view.flexo} (1).
2. Type the Minimum dot, what it Prints at and Gain up to. The highlights of the page change at once (2), and the graph shows the ink on the print by the ink in the file.
3. Or drag the handles on the graph. Switch the graph between 0–20 % and 0–100 %, or fold it.
4. To print by your press's own curve, click Load Curve… and choose its file. The loaded curve shows on the same graph.
5. Pick {tool:view.meter} and click a place: it shows each ink in the file and on the print.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Minimum dot | The weakest dot that prints; any weaker ink is gone. The same as in {check:view.break}. | 0, or 0.4 to 50 %; 2 at first |
| Prints at | What the minimum dot comes out as on the print. | from the minimum dot to under Gain up to; 5 at first |
| Gain up to | The percent up to which the print strengthens the highlights. | over Prints at, to 100 %; 50 at first |
| Compensated plates | With a curve that holds the plates' compensation: the print of plates made with it, or without it. | on, off |
| Graph | The part of the curve the graph shows. | 0–20 %, 0–100 % |

## Good to know

- It is a rough picture of the highlights, not a proof. It holds for every printing ink shown, so an ink printed by offset loses its highlights here too.
- The page is shown without edge smoothing. Do not use it on files already made of halftone dots.
- Take the curve of the printing itself, not the one that corrects the plates. View warns when a curve mostly weakens the ink.
- A curve file is one View knows from curve software, or CSV or text with two numbers on each line: the percent in the file, 0 to 100, and on the print, 0 to 105. Curves in XML are not read.
- When the curve's file changes, Read Again takes it again; Remove Curve goes back to the numbers.
