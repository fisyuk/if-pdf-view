---
covers: panel:view.ink.details
related: inks, document-and-pages
words: ink details, spot color, alternate color space, Lab values, CMYK equivalent, screening, screen angle, screen ruling, lpi, dot shape, halftone, solidity, opacity, print order, printing method
---
# Ink Details

The {panel:view.ink.details} drawer tells what the file says about each ink: its color, screening, solidity (the PDF's number for how opaque the ink is) and place in the print order.

## How to use

1. Open {panel:view.ink.details} from the left edge.
2. Read the file's ink list and print order.
3. Unfold an ink to see its kind, its printing method, if it has one, its alternate color and where it comes from, how many different definitions the file holds, its solidity, its place in the print order and the pages it is on.
4. Under **Screening**, read each page's angle, ruling in lpi and dot shape for that ink.

## Good to know

- A value's source is told beside it: from the file, by the printing method, a default, or changed on the screen.
- When the file defines one ink in different ways, the line says the values differ and none is applied.
- Screening set by objects is not read yet: such a page says **other objects: not set**.
- A process ink (Cyan, Magenta, Yellow, Black) shows its pages like a spot ink; one that no page marks has no such line.
