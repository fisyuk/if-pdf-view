---
covers: check:view.overlap
related: simulate-misregistration, tape-measure, inks
words: overprint, overprinting, trapping, trap, spread, choke, ink overlap, knockout, multiple inks, overprint preview
---
# Highlight Overprints

Marks the places where inks lie over each other, so every overprint and every trap of the page shows at once. Colors mixed of several inks and color images are marked too.

{diagram:overprint-and-trap}

{scene:highlight-overprints}

## How to use

1. In the {panel:view.quality} section, click {check:view.overlap} (1).
2. The places where any number of inks lie over each other show in the mark color; the rest of the page fades. In the picture an outline marks the trap around the left square (2); the right square has no trap, so nothing is marked there.
3. Click **Add a number of inks** to add a row, and type its number: the row marks the places of exactly so many inks, such as 2 or 3. With a + after the number it marks that many and more: **4+** is four and more. Each row has a color of its own.
4. Click a row's eye to stop marking its places, and the empty frame in its place to mark them again; click its color to choose any other.
5. Zoom in on a trap and measure its width with {tool:view.tape}.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Any number of inks | The first row: every place of two or more inks. | on, off |
| Number of inks | A row's number of inks; its color stays when the number changes. | 2 to 999; with + after it, as **4+**, that many and more |
| Fading | How much the rest of the artwork fades. | 0 to 100 %, 75 at first |

## Good to know

- Only the inks shown are checked, **Technical** ones never: hide inks one by one to find which one makes a mark. Over a white underprint the whole print is marked: hide the white in {panel:view.inks} to see where the other inks overprint.
- The page is checked at the view's resolution, without edge smoothing. A line one pixel wide may be only a place where two shapes meet or a narrow gap between them: zoom in, and a real overlap grows wider.
- A pixel counts the ink of every shape that touches it, so a narrow line between two places may take the color of a greater number. Inside images and small letters a pixel may count fewer. Zoom in to tell.
- Ink under 0.4 % does not count.
