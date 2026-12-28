---
covers: check:view.break, cmd:check.dot
related: simulate-flexo, total-ink-coverage, inks
words: minimum dot, highlight dot, dot loss, break-off, fade-out, vignette break, gradient break, smallest printable dot, flexo highlights, weak ink, drop out, hard edge
---
# Highlight Break

Marks the places where an ink's tint is below the minimum dot, the smallest dot your press holds and prints: there the tint will drop out on the print and leave a hard edge.

{diagram:vignette-break}

{scene:highlight-break}

## How to use

1. In the {panel:view.quality} section, click {check:view.break} (1).
2. Type your press's minimum dot into **Highlight break under**, in percent.
3. The places with a tint below the minimum dot show in the mark color (2); the rest of the page fades.
4. To change the mark color, click the color swatch left of **Fading**: click a ready color, or type or pick any other and press **OK**.
5. Zoom in on a vignette's light end or a thin strip to be sure: see Good to know.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Highlight break under | The minimum dot: the tints of every ink below it are marked. Under 0.8 % nothing is marked, except with an .acv or .amp curve (see Good to know). | 0, or 0.4 to 50 %; 2 at first |
| Mark in | The color of the marks: the swatch left of **Fading**, which opens the color picker. | any color; red at first |
| Fading | How pale the page around the marks is: 0 keeps its colors, 100 makes a white sheet. | 0 to 100 %, 75 at first |

## Good to know

- Only the inks shown are checked, **Technical** ones never: hide inks one by one to find which one makes a mark.
- The page is checked at the view's resolution, without edge smoothing. On a whole sheet a thin strip may be missed: zoom in to be sure.
- A tint under 0.4 %, or one below the minimum dot by less than 0.4 %, may not be marked.
- The minimum dot is the same as in {check:view.flexo}. With a curve loaded there, the minimum dot goes by the curve.
- With an .acv or .amp file there, an ink whose own curve prints only from a percent above the minimum dot is marked up to that percent, and one whose curve never prints is marked wherever it is.
