---
covers: cmd:repeat.on, cmd:repeat.lines, cmd:repeat.stagger
related: opening-a-file, inks, tape-measure
words: seamless, step and repeat, repeat, wallpaper, continuous pattern, cylinder, sleeve, gravure, flexo, seam, tiling, staggered cut, nesting, labels, die line, plate trim, overhang
---
# Simulate Seamless Print

Shows the page among copies of itself, edge to edge, as it prints round a cylinder or step and repeat, so you see whether the pattern meets at the seams.

{scene:simulate-seamless-print}

## How to use

1. Choose {menu:repeat.on}, or click its icon (1) in the {panel:view.quality} section.
2. Under Repeat by, choose the box whose edges meet: Trim box at first, or Bleed box, Crop box, Media box, or Custom to drag the sides of a frame of your own.
3. Under Copies, choose All around, Left and right, or Above and below for a roll that repeats one way.
4. Turn on Plate trim to cut the plate's technical margins before the copies meet, or Overhang to lay artwork that reaches past the frame onto its neighbor's empty place, each by side: Left and right, Top and bottom.
5. Turn on Staggered cut to cut each copy by a die line in steps that lock into each other; choose the die line's ink under Die line.
6. The seam lines show where the copies meet (2); {cmd:repeat.lines} hides or shows them.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Repeat by | The box whose edges meet. | Trim box, Bleed box, Crop box, Media box, Custom |
| Copies | The sides the copies meet on. | All around, Left and right, Above and below |
| Plate trim | How much of the plate's margin is cut, by side. | 0, or 1 to 50 mm; 2 at first |
| Overhang | How far artwork past the frame may reach onto the neighbor. | 0, or 1 to 50 mm; 2 at first |
| Staggered cut | Cut by a die line of a technical ink. | on, off |
| Seam lines | The lines where the copies meet; beside the checkbox, one swatch opens the color picker for their color. | on, off; any color, red at first |

## Good to know

- A gap narrower than one or two screen pixels shows only when you zoom in on the seam.
- The die line's ink must be marked Technical in the {panel:view.inks} section; with a staggered cut, Plate trim and Overhang give way to it.
- {tool:view.tape}, {tool:view.meter} and {panel:view.navigator} work across the seam.
