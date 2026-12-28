---
covers: panel:view.quality, cmd:check.pick
related: total-ink-coverage, highlight-break, simulate-flexo, settings
words: quality control, QC, preflight, checks, inspection, proofing tools
---
# Quality Control

The {panel:view.quality} section of the side panel holds the checks: tools that mark the places of a page that will print badly, or show the page as the press will print it.

{scene:quality-control}

## How to use

1. In the {panel:view.quality} section, click a check's icon to turn it on; click it again to turn it off. The checks are also in the **Tools** menu; turned on from there, a check opens the side panel on {panel:view.quality}.
2. Set the check's numbers under the icons; the page shows the result at once.
3. Read the check's state in the status line, and its limits under **What this check sees**.

## The checks

The numbers are those of the icons in the picture.

- Find: {page:total-ink-coverage} (1), {page:highlight-break} (2), {page:barcodes} (3), {page:highlight-overprints} (4).
- Simulate: {page:simulate-flexo} (5), {page:simulate-misregistration} (6), {page:simulate-seamless-print} (7).

## Good to know

- At most one check is on at a time, and none turns on by itself.
- The "?" on the section's header opens the page of the check that is on.
- {check:view.barcodes} holds its frame tool: opening it puts the tool in your hand, and closing it, or turning another check on, gives back the tool you had before. With another tool picked, the section stays open and its frame and outlines leave the page.
- A check switched off under {menu:app.extensions} is not in the section or the **Tools** menu until you switch it on there again; {page:settings} tells more.
