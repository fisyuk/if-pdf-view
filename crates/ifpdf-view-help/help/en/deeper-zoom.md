---
covers: cmd:tool.deeper
related: inkspector, tape-measure, size-gauge, settings
words: loupe, magnifier, zoom lens, reticle, crosshair, chevron, type size, precise placement, arrow keys, nudge
---
# Deeper Zoom

{cmd:tool.deeper} shows the place under the pointer magnified in a round loupe while you work with {tool:view.meter}, {tool:view.tape} or {tool:view.gauge}.

{scene:deeper-zoom}

## How to use

1. Pick {tool:view.meter}, {tool:view.tape} or {tool:view.gauge}.
2. Hold Alt, or turn on the **Deeper Zoom** button (1) in the options bar to keep the loupe on.
3. Move the pointer (2): the loupe shows the place 2, 4 or 8 times closer than the view, with a reticle at the point. In the picture it shows the trap at the edge of a square.
4. To move the point more finely, press the arrow keys: each press moves it by one pixel of the loupe, and the mouse pointer stays where it is.
5. Click as usual: the point is taken where the reticle is.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Deeper Zoom | How many times closer than the view, on the **Tools** tab of {page:settings}. | 2, 4, 8; 4 at first |
| Reticle | What marks the point: **Chevron**, which also estimates a type size from the cap height, or **Crosshair**. | **Chevron**, **Crosshair** |

## Good to know

- An end, a line or a point near the pointer moves with the arrows: an end of the line of {tool:view.tape}, a line or the whole band of {tool:view.gauge}, a point or a corner of the area of {tool:view.meter}. It moves from its own place, not to the pointer.
- After the first click with {tool:view.tape} or {tool:view.gauge}, the arrows move the second end or line.
- The point stays where the arrows put it while the mouse pointer is within 3 pixels of where it was at the first arrow; a longer move gives the point back to the pointer.
- While you hold Alt for the loupe, Alt with an arrow moves the point; with the **Deeper Zoom** button on instead, {cmd:view.place.previous} and {cmd:view.place.next} keep their hot keys.
- With {tool:view.tape}, snapping does not pull an end off a place the arrows brought it to. While an end snaps, the loupe shows the place it snaps to.
- With {tool:view.tape}, arrows that started away from the ends of the line move only the point, even where it comes close to an end, until you move the mouse or press a mouse button.
- With {tool:view.gauge}, {cmd:gauge.snap} does not pull a line off a place the arrows brought it to, and a line the arrows moved across has the ± of a loupe pixel, finer than the view's.
- With {tool:view.gauge}, while a click would snap a line to an edge, the loupe shows that place, also off a band that is already on the page, and the arrows start from it. Arrows that started there beside the band move only the point, not the band, until you press a mouse button.
- The loupe is drawn from the same tiles (the squares the page is drawn in) as the document, so it shows what the view shows, sharper.
- On a DXF drawing the loupe's lines are as many screen pixels thick as the view's, so beside the magnified drawing they look thinner. {tool:view.meter} reads a point as the view shows it, not the loupe: to read close to a line, zoom in.
- With {tool:view.gauge}, the line of the band is drawn over the reticle you chose; it is open close to the point and breaks where it would cross a number or a unit.
- Near the largest zoom, the loupe magnifies fewer times.
- When the window rests, it draws ahead, in its free time, the tiles the loupe will need, outward from the pointer, and gives way at once whenever the view or the loupe needs to draw. {cmd:app.deeper.map} in the {panel:view.debug} drawer turns this off or on.
