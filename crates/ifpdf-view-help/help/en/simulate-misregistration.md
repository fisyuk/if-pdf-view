---
covers: check:view.misregistration
related: highlight-overprints, tape-measure, inkspector
words: misregistration, registration, register, out of register, trapping, trap, gaps, white lines, tolerance, shift plates
---
# Simulate Misregistration

Moves the inks apart in random directions, up to a distance you set, so you see the gaps a press's misregistration would open and whether the trapping covers them.

{diagram:misregistration-gap}

{scene:simulate-misregistration}

## How to use

1. In the {panel:view.quality} section, click {check:view.misregistration} (1).
2. Type the greatest distance between any two inks into **Misregistration up to**.
3. Zoom in where two inks meet: a white gap shows where a trap is missing or too narrow. In the picture a gap (2) has opened at the right square, which has no trap; at the left square a trap covers the same shift.
4. Click **Shift Again** to move the inks in new directions; try about ten.
5. Measure a trap with {tool:view.tape}.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Misregistration up to | The greatest distance between any two inks. | 0 to 10 mm, 0.2 at first |

## Good to know

- The distance is between two inks: a registration tolerance of ±0.1 mm per ink is 0.2 here.
- At a small zoom the shift is under a pixel and does not show: zoom in where two inks meet.
- With one ink shown there is nothing to part.
- {tool:view.meter} reads the inks where they are on the screen, shifted.
