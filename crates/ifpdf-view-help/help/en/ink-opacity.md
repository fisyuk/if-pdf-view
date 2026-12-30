---
covers: cmd:ink.opacity, cmd:method.opacity
related: inks, ink-details, settings
words: own opacity, semi-opaque ink, translucent ink, translucent white, transparent white, weak white, underprint white, white ink, solidity, hiding power, printing method, own method, add method, method opacity
---
# Custom Ink Opacity

Sets how much an ink covers the inks under it, from 1 to 99 %, for one ink of the document or for a printing method, so that you see on the screen what shows through a translucent white.

{diagram:white-over-artwork}

## One ink

1. In {panel:view.inks} click the ink's swatch.
2. Under **Kind** choose **Semi-opaque**: the **Opacity** row gets a field.
3. Type a percent, or step it with {key:Up} and {key:Down}, with Shift by 10. The page shows each step at once.
4. Press **OK** to keep it or **Cancel** to leave the ink as it was.

## A printing method

A printing method gives its kind to the spot inks printed by it: say once how much a screen-printing white or a flexo white covers.

1. Open the **Printing Methods** tab in {page:settings}.
2. To add a method of your own, type its name into **Add Method** and press {key:Enter}.
3. In the method's row choose what it gives its spot inks: **Normal**, **Opaque** or **Semi-opaque**. **Not Set** takes it off.
4. **Semi-opaque** starts at 50 %. Type another percent in the field beside it, or step it with {key:Up} and {key:Down}.

An ink's method is the one the file names, or the one you choose under **Printing method** in the ink's picker. If the file, or the program that opened the document, gives the ink's kind itself, the method the file names changes nothing: choose the method in the ink's picker. The page {page:inks} tells more.

## Good to know

- Any ink takes a percent, a process ink too. An ink that covers nothing is **Normal**, one that covers fully is **Opaque**: choose these under **Kind**.
- An ink's own percent is set while **Ink Opacity**, on the **Color** tab of {page:settings}, is **Simulation**, the choice at first: with this tool on, the **Kind** list then has **Semi-opaque** for every ink. At **Simple** the ink's picker has neither **Semi-opaque** nor the **Opacity** row: your percent is kept, and the ink shows as **Opaque** from 50 % up and as **Normal** below. A method's percent is still set on its tab and counts the same way.
- To go back to what the file or its printing method gives, press **Reset** in the same picker, then **OK**. **Reset** also brings back the printing method the file names and the ink's own color. To go back to the percent of a method you chose yourself, choose that method again under **Printing method** instead.
- Only the screen changes, never the document. The percent of a single ink lasts while the document is open.
- Printing methods and their percents are kept in the settings of the program, not in the document.
