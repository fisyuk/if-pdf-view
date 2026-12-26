---
covers: panel:view.ink.details
related: inks, document-and-pages
words: ink details, spot color, alternate color space, Lab values, CMYK equivalent, screening, screen angle, screen ruling, lpi, dot shape, halftone, solidity, opacity, print order, printing method
---
# Ink Details

The {panel:view.ink.details} drawer tells what the file says about each ink: its color, screening, solidity (the PDF's number for how opaque the ink is) and place in the print order.

## How to use

1. Open {panel:view.ink.details} (1) from the left edge.
2. Find the ink: each one has a block of its own, and the number at the right of its name is its place in the print order.
3. Read the lines under the name: the ink's kind, where its color on the screen comes from and the pages it is on. More lines stand there when there is something to tell: **Printing method**, **Alternate** (the alternate color), **Definitions** (how many different ones the file holds) and **Solidity**.
4. Where the file sets the screening, read **Angle**, **Ruling** in lpi and **Dot shape** for the current page.

{scene:ink-details}

## Good to know

- A value's source is told beside it: from the file, by the printing method, a default, or changed on the screen.
- When the file defines one ink in different ways, the line says the values differ and none is applied.
- Screening set by objects is not read yet: such a page says **other objects: not set**.
- A process ink (Cyan, Magenta, Yellow, Black) shows its pages like a spot ink; one that no page marks has no such line.
