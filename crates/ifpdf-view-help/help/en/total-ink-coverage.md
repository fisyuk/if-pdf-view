---
covers: check:view.coverage, cmd:meter.limit, cmd:coverage.measured
related: inkspector, highlight-break, inks
words: TAC, total area coverage, total ink limit, ink limit, maximum ink, ink sum, tone value sum, ink density, 300 %, over-inking
---
# Total Ink Coverage

Marks every place of the page where all inks together are over the limit your press takes.

{scene:total-ink-coverage}

## How to use

1. In the {panel:view.quality} section, click {check:view.coverage} (1).
2. Type the limit into **Total ink coverage over**: the highest sum of all inks, in percent. Press {key:Enter} or {key:Tab}.
3. The places over the limit show in the mark color (2); the rest of the page fades.
4. To change the mark color, click the color swatch left of **Fading**: click a ready color, or type or pick any other and press **OK**.
5. To find thin places without zooming in, turn on **At Inkspector resolution**, under the limit. The whole page is checked; then the marks change to those of the check, all at once.
6. To read the exact sum at a place, pick {tool:view.meter} and click it.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Total ink coverage over | The highest total of all inks at one place. | 0 to 500 %, 300 at first |
| At Inkspector resolution | Checks the whole page shown at the **Inkspector Resolution**, set in {page:settings}, not at the resolution of the view. The row names that resolution in ppi. | On, Off; Off at first |
| Mark in | The color of the places over the limit: the swatch left of **Fading**, which opens the color picker. | any color; red at first |
| Fading | How pale the page around the marks is: 0 keeps its colors, 100 makes a white sheet. | 0 to 100 %, 50 at first |

## Good to know

- Every ink counts but a **Technical** one: white, varnish and hidden inks too. To leave an ink out of the total, set its kind to **Technical** in {panel:view.inks}.
- With **At Inkspector resolution** off, marks are made at the view's resolution: a place under two pixels may show only when you zoom in.
- With it on, a place marked on the whole page is still marked at every zoom. Zoomed in further than the **Inkspector Resolution**, the marks stay as coarse as that resolution; on a very large sheet they may be slightly wider than the place.
- The page is checked while nothing is moving. Scrolling, zooming or a reading with {tool:view.meter} pauses the check, and it goes on with what is left. A large sheet takes long.
- A new limit, mark color, **Fading** or zoom does not check the page again.
- With {cmd:repeat.on}, or when the check was stopped by {cmd:view.draw.stop}, has failed or memory is short, the marks are at view resolution, and the status line says so.
- The limit and **At Inkspector resolution** are one for the whole application: every window uses them, and they are kept for the next launch.
- The status line names the limit while the check is on; with **At Inkspector resolution** on, also the resolution of the marks on screen and how far the check is.
