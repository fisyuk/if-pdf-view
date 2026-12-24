---
covers: panel:view.inks, cmd:ink.alone, cmd:ink.kind, cmd:ink.method
related: substrate, ink-details, layers, settings
words: separations, plates, spot color, show ink, hide ink, single plate, ink order, print order, opaque ink, white, varnish, technical ink, printing method, offset, gravure, flexo, screen printing, inkjet, toner
---
# Inks

The {panel:view.inks} section lists the document's inks in print order and sets how each one shows on the screen.

## How to use

1. Click an ink's eye to hide or show it.
2. Right-click an ink to show it alone; right-click it again to bring back the inks shown before.
3. Press {key:Digit1} to {key:Digit9} to show the ink of that place alone, {key:Digit0} for all inks, {key:Period} and {key:Comma} to go one by one: {cmd:ink.alone.next}, {cmd:ink.alone.previous}.
4. Turn on Show one ink in black to see the one ink shown as a gray film, darker where more ink.
5. Click an ink's swatch to open its picker: a display color in RGB or Lab, its kind, its printing method and its place in the print order.
6. Drag an ink up or down to change the print order; Reset print order brings back the document's order.

## Ink kinds

| Kind | What the screen shows |
|---|---|
| Normal | The ink multiplied over the inks printed before it. |
| Opaque | The ink hides the inks printed before it, as a white or a metallic. |
| Technical | Not printed: drawn over all inks, as a die line. |
| Varnish | Drawn over all inks at half strength. |

## Printing methods

One job may be printed by several methods at once. An ink's method is the one the file names for it, or the one you choose under Printing method in its picker: Not Set, one of View's methods or one of your own. Manage Printing Methods… at the end of that list opens their tab in {page:settings}, where each method is Not Set, Normal or Opaque.

A method that is Normal or Opaque gives that kind to its spot inks:

- A method you choose in the picker goes over the kind the file or the host gives. It shows its kind at once, also over a kind you set before.
- The method the file names counts only where neither the file nor the host says the ink's kind.
- A kind you set yourself after that goes over the method.
- A process ink keeps its kind, and so does an ink that is Technical or Varnish, whether the file, the host or you made it so.

## Good to know

- Nothing in the document changes: the colors, kinds, printing methods and order are those of the screen alone. The status line tells when the colors, kinds or order differ from the file; {panel:view.ink.details} marks a method you changed.
- A method you choose for an ink lasts while the document is open; the list of methods is kept for the next launch.
- An ink the current page does not use is marked "Not on page".
- Point at a long ink name to read it whole.
- {cmd:ink.all} shows every ink again.
