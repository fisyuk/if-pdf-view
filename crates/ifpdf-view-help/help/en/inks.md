---
covers: panel:view.inks, cmd:ink.alone, cmd:ink.kind, cmd:ink.method, cmd:app.overlay, cmd:app.process
related: ink-opacity, substrate, ink-details, layers, settings
words: process inks, CMYK, not on page, missing ink, separations, plates, spot color, show ink, hide ink, single plate, ink order, print order, ink sequence, printing sequence, opaque ink, ink opacity, semi-opaque ink, translucent ink, spot ink overprint, solidity, simulation, white, varnish, technical ink, printing method, offset, gravure, flexo, screen printing, inkjet, toner, tint, swatch
---
# Inks

The {panel:view.inks} section lists the document's inks in print order and sets how each one shows on the screen.

{scene:inks}

## How to use

1. Click an ink's eye (1) to hide it, and the empty frame in its place to show it again. In the picture Label Green is hidden.
2. Right-click an ink to show it alone; right-click it again to bring back the inks shown before.
3. To show one ink alone, press the digit of its place in the list, {key:Digit1} to {key:Digit9} unless you changed those keys; {cmd:ink.all} (2) brings all inks back, {cmd:ink.alone.next} and {cmd:ink.alone.previous} go one by one.
4. Turn on **Show one ink in black** (3) to see the one ink shown in grays, darker where there is more of it.
5. Click an ink's swatch to open its picker: a display color in RGB or Lab, its kind, its opacity, its printing method and its place in the print order.
6. Drag an ink up or down to change the print order; held near the upper or lower edge of the panel, it scrolls a long list. **Reset print order** brings back the document's order.

## Which inks are listed

The list holds the inks the file has, process and spot inks alike: a file in spot inks alone lists those, without Cyan, Magenta, Yellow and Black. An ink the current page does not use is dimmed, and its tooltip says **Not on page** with the page number. An ink's place in the list, and so its digit, can differ from file to file.

- A file with CMYK colors, those of images too, lists all four process inks, also where one of them is zero everywhere; such an ink is dimmed.
- A page uses an ink only where something gives it more than 0 %. On a page with black CMYK text alone, Cyan, Magenta and Yellow are dimmed, and with CMYK white objects alone all four are. A spot ink at a tint of 0 % is dimmed too.
- An image counts with every ink of its color space, whatever its pixels hold.
- An ink also counts as used where View cannot tell that it gets nothing, as with a color in RGB or Lab other than white, a color in an ICC profile other than the **Simulation profile**, or a blend mode or a transparency group that can turn white into ink.
- The registration color above 0 % puts every process ink, and every spot ink the page names, in use.
- A transparency group in another color space, such as RGB, is converted to the process inks, so the list may hold more of them than the colors of the objects name.
- An ink that only a switched-off layer paints counts as used on the page.
- While View reads the file information, and where it cannot read it or a page, all four process inks are listed.

The **Process Inks in the List** setting, on the **View** tab of {page:settings}, acts in every window at once:

- **From the File**, the choice at first: only the inks the file has.
- **Always All Four**: Cyan, Magenta, Yellow and Black stand first in every file, unless the document's print order or a move of yours puts another ink before them; those it does not have are dimmed as not on the page.

## Ink kinds

| Kind | What the screen shows |
|---|---|
| Normal | The ink multiplied over the inks printed before it. |
| Opaque | The ink hides the inks printed before it, as a white or a metallic. |
| Semi-opaque | The ink covers the inks printed before it in part, by its opacity of 1 to 99 %, as a white of low opacity. |
| Technical | Not printed: drawn over all inks, as a die line. |
| Varnish | Drawn over all inks at half strength. |

## Opacity

Some inks cover only in part: a white of low opacity lets what is under it show through. The **Ink Opacity** setting, on the **Color** tab of {page:settings}, says how every window shows such an ink:

- **Simulation**, the choice at first: an ink covers by its opacity, and the inks mix as light. An ink is **Semi-opaque** from 1 % to 99 %, **Opaque** at 100 % and **Normal** under 1 %.
- **Simple**: an ink covers fully or not at all. It is **Opaque** from 50 % up and **Normal** below; no ink is **Semi-opaque**.

In **Simulation** the picker of an ink has the row **Opacity**. For a **Semi-opaque** ink it shows the percent, in a field where you can type your own while {page:ink-opacity} is on, and where it comes from; for any other kind it shows a dash.

- A spot ink takes its opacity from the solidity the file gives (the PDF's number for an ink's opacity), from the program that opened the document in View, or from its printing method (see below). Any ink may also have a percent of your own, set with {page:ink-opacity}.
- Where the file also calls such an ink opaque or normal, the solidity counts: an ink of 70 % called opaque is **Semi-opaque** at 70 % in **Simulation**. A technical ink or a varnish named so by the file keeps that kind. Where the word and the number disagree, as opaque at 30 % or varnish at 70 %, neither is applied.
- In **Simulation** the **Kind** list has **Semi-opaque** for every ink while {page:ink-opacity} is on, as it is at first; switched off, only for an ink that the file or that program gives 1 to 99 %.
- **Opaque** picked for an ink that the file or that program gives 1 to 99 % covers fully, at 100 %. **Semi-opaque** picked again, or **Reset**, brings back the percent of the file or that program.
- A **Semi-opaque** ink has a mark of its own in the list; point at the mark to read the percent.
- In **Simulation** the tints and edges of an **Opaque** or **Semi-opaque** ink are mixed as light too, at 100 % as well, so a tint of white over a dark color looks lighter than in **Simple**.
- A white on white paper is drawn in light gray, so that you see it: the lower the opacity, the paler the gray.
- {check:view.barcodes} reads the inks as in **Simple**, whatever the setting.

## Printing methods

One job may be printed by several methods at once. An ink's method is the one the file names for it, or the one you choose under **Printing method** in its picker: **Not Set**, one of View's methods or one of your own. **Printing Methods…** at the end of that list opens their tab in {page:settings}, where each method is **Not Set**, **Normal**, **Opaque** or **Semi-opaque** with a percentage.

A method that is **Normal**, **Opaque** or **Semi-opaque** gives that kind to its spot inks:

- A method you choose in the picker goes over the kind the file or that program gives. It shows its kind at once, also over a kind you set before, and a **Semi-opaque** method's percentage goes over a percentage of your own.
- The method the file names counts only where neither the file nor that program says the ink's kind.
- A kind or a percentage you set yourself after that goes over the method.
- A method's **Semi-opaque** counts only while {page:ink-opacity} is on, and is **Not Set** otherwise. With **Ink Opacity** at **Simple** it shows as **Opaque** from 50 % up and **Normal** below.
- A process ink keeps its kind, and so does an ink that is **Technical** or **Varnish**, whether the file, that program or you made it so.

## Good to know

- A **Normal** spot ink over other inks is multiplied over them as a transparent ink; the process inks go to the screen together, through the **Simulation profile**.
- That overprint is an estimate. A solid spot ink over other solid inks looks darker than in print, and some mixes differ in hue: orange over cyan or green shows green, where print gives brown.
- A spot ink has on the page the color and the tints that the file gives it, until you choose another color in its picker. Its swatch in the list is the color of its solid on white paper; where pages define the ink differently, the swatch follows the current page. Until a page with the ink has been shown, the swatch, and with it the Lab values in the picker, is the closest CMYK color.
- Under a profile of five, six or seven inks from an extension, a **Normal** spot ink named as one of the profile's inks beyond Cyan, Magenta, Yellow and Black is shown as that ink, with its color and tints in place of the file's: see {page:document-and-pages}.
- A color you choose keeps the ink's own tints: they build up from paper to solid as the ink's do, not on a straight line. An ink too light to show how its tints build up takes that from Black.
- For the own color of a **Normal** spot ink, the Lab values in its picker are those of the color the file gives, also outside sRGB, where the swatch only comes close to it. Those of a process ink come from the **Simulation profile**. Lab values you type are kept when you switch to RGB and back without changing the color.
- Nothing in the document changes: the colors, kinds, printing methods and order are those of the screen alone. The status line tells when the colors, kinds or order differ from the file; {panel:view.ink.details} marks a method you changed.
- While the picker is open, the page shows the color, kind and opacity that **OK** would keep, also those a printing method or **Reset** brings. A new place in the print order shows only after **OK**.
- While the page shows the marks or the simulation of a check, outlines or seamless print, a change to or from **Technical** shows only after **OK**.
- A method you choose for an ink lasts while the document is open; the list of methods is kept for the next launch.
- Point at a long ink name to read it whole.
- {cmd:ink.all} shows every ink again.
- Windows linked with each other show the same inks: see {page:the-window}.
- With the keys on an ink's row, {key:Up} and {key:Down} move the ink up or down the print order while you hold Control and Cmd on macOS, Alt and Shift on Windows, Alt on Linux. A screen reader says the ink's new place.
- The menu key opens the row's menu: {cmd:ink.alone}, **Move Up** and **Move Down**; the top ink has no **Move Up**, the bottom one no **Move Down**.
- The list also works from the keyboard, and so does the picker: see {page:the-window}.
