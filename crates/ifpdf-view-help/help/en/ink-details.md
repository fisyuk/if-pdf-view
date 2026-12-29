---
covers: panel:view.ink.details
related: inks, document-and-pages
words: ink details, spot color, alternate color space, Lab values, CMYK equivalent, screening, screen angle, screen ruling, lpi, dot shape, halftone, solidity, opacity, print order, printing method, processing step, ISO 19593-1, die line, cutting, creasing
---
# Ink Details

The {panel:view.ink.details} drawer tells what the file says about each ink: its color, screening, solidity (the PDF's number for how opaque the ink is) and place in the print order.

## How to use

1. Open {panel:view.ink.details} (1) from the left edge.
2. Find the ink: each one has a block of its own, and the number at the right of its name is its place in the print order.
3. Read the lines under the name: the ink's kind, where its color on the screen comes from and the pages it is on. More lines stand there when there is something to tell, such as **Processing step**, **Printing method**, **Alternate** (the alternate color), **Definitions** (how many different ones the file holds) and **Solidity**.
4. Where the file sets the screening, read **Angle**, **Ruling** in lpi and **Dot shape** for the current page.

{scene:ink-details}

## Good to know

- **Processing step** (ISO 19593-1) is there for an ink painted on a layer the file gives a step, in the file's own words: the group, then the type, several steps parted by a semicolon. All pages count, and layers that do not print too. An ink painted outside such layers as well has **also outside any step** at the end of the line.
- A value's source is told beside it: from the file, by the printing method, a default, or changed on the screen.
- **Definitions** appears only where the file's definitions of an ink differ, two on one page included. An ink's part in a DeviceN mix counts only where it gives the ink a noticeably different color.
- When the file defines one ink in different ways, the line says the values differ and none is applied.
- Screening set by objects is not read yet: such a page says **other objects: not set**.
- **Ink list** is there where the file's metadata lists its inks with their kinds in a form View reads, and this ink is in it: the line gives the kind in the file's own word.
- **Dropped on** is rare, in a file with very many spot inks: it names the pages where this ink gets no separation of its own.
- **Pages** names the pages where the ink gets more than 0 %, or where View cannot tell that it gets nothing; hidden layers and the registration color do not count. A process ink (Cyan, Magenta, Yellow, Black) shows its pages like a spot ink. Where no page gives an ink anything, the line says **not painted** or is not there.
