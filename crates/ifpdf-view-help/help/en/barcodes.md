---
covers: check:view.barcodes, tool:view.barcode, cmd:view.zoom.place
related: inks, quality-control
words: barcode, bar code, EAN-13, EAN-8, UPC-A, UPC-E, ITF-14, Code 128, GS1-128, Code 39, Pharmacode, QR code, Data Matrix, GTIN, SSCC, check digit, quiet zone, scan, verify, find a code, zoom, double click, zoom back, previous barcode, next barcode
---
# Barcodes

Reads the barcodes you frame on the page, each printing ink by itself, and tells each code's type, content and whether its check digit is right.

{scene:barcodes}

## How to use

1. In the {panel:view.quality} section, click the {check:view.barcodes} icon (1). The section opens with **Frame** pressed: {tool:view.barcode} is in your hand.
2. Drag a frame around a code (2). Each code in the frame is read, and its answer opens beside it and in the list.
3. Click a row of the list to open its details (content, check digit and rotation) and see where its code stands: a frame shows round it for a moment.
4. Where the row stands for several equal codes, click **Previous** or **Next** under its details to go from one to another; the count between them, such as 2 of 5, says which one you are at.
5. Click the magnifier under the details, **Zoom In on This Place**, to bring the code nearer. A double click on the row does the same.
6. Click the magnifier again, now **Back to the Zoom Before**, to get back the zoom you had.
7. Click **Copy**, the icon of two sheets at the right under the details, to put the content on the clipboard.
8. Press {key:Escape} to clear the frame.
9. Click the {check:view.barcodes} icon again to close the section and get back the tool you had before.

{scene:barcodes-row}

## Settings

| Setting | What it does | Range |
|---|---|---|
| Pop-ups | Shows the answers beside the codes on the page, or hides them. | on, off |

## Good to know

- Read at any angle: EAN, UPC, ITF, Code 128 with GS1-128 and its parts named, Code 39, Pharmacode, Data Matrix and QR Code. A Pharmacode has no start or stop characters, so both its readings are shown, each with the arrow of its direction.
- A Pharmacode that stands upright or at a quarter turn is not reported where a row of further bars goes on less than 6 mm beside it, so that strokes in a row are not taken for a code. Three or more Pharmacodes that close in one row are not read either. Beside one other Pharmacode, or a barcode that is read, it is read.
- Every printing ink is looked at by itself, hidden ones too, so a code in a spot ink is found. Not found: a code whose bars are a tint under 50 %.
- A frame reads the page with the layers the window shows, so a code on a layer that is off is not found. Where a frame finds nothing and layers are off, its pop-up, or with **Pop-ups** off the list, says **Layers off in this window** with their number, counted over the whole file. Show the layer in {panel:view.objects}, and the frame is read again.
- A code whose check digit or character does not match is wrong: a red outline, its row first with a warning mark, the count in the heading. With several codes in a frame the pop-ups are short: the type and the content, and under them only what is wrong. In the picture below, the check digit of the lower code is 4 and must be 9.

{scene:barcodes-wrong}

- Where the check fails and the code looks damaged in one spot, no wrong check digit is given: the place says **Looks like a barcode, not read**. Damage that turns one character into another still shows as a wrong check digit. In rare cases a damaged code is read as another one, even with a right check digit: compare the content with the job.
- A place that looks like a code and could not be read says so.
- Not every code is found: a damaged one, or a turned one with a module of about 0.8 mm or more or 0.2 mm or less, can be missed with no message. Small turned codes are missed most in a large frame: drag a smaller one around them. Check that each code you expect is in the list.
- A click on a row, or on **Previous** or **Next**, never zooms in. A code already whole in the window stays where it is, however small; one past the window's edge goes to the middle at the same zoom, and one larger than the window is brought farther. The frame round a small code stays large enough to see.
- Equal codes share a row. A closed row opens at the first of them; **Previous** and **Next** go round from one to another. A click on the open row stays on its current code, and a double click brings that one nearer. A row with one code has the magnifier and **Copy** only.
- The magnifier makes the code fill about half the window. Where it already does, or the zoom is at its limit, the button only brings the code to the middle.
- **Back to the Zoom Before** stays through clicks on rows, **Previous** and **Next**, also to a code on another page, and through rotating the view or resizing the window. Any other change of zoom, a page you go to yourself or another file ends it, and the button zooms in again.
- A code is read, not measured: its size, bar height, quiet zone widths and contrast are not checked. This is not a barcode verification, and no grade is given.
- An ITF-14 or a UPC-E whose check digit is right is read even with a rule, a dark ground or the edge of the page within 5 modules of it, and the details in its row and pop-up say **Quiet zone**: **not free**. Where the details do not say so, that says nothing about the zone: the standards ask for wider margins, and other types are not looked at so.
- An ITF, which has no check digit, or an ITF-14 or a UPC-E with a wrong one, is not read where it ends within 5 modules of the edge of the page: the place says **Looks like a barcode, not read**.
- A control character in a content is shown by its name, as ‹GS› for the group separator; **Copy** puts the character itself on the clipboard.
- The status line counts the codes read; with **Pop-ups** off it also tells the state of the frame held, such as **Barcode: none found**, followed by **Layers off in this window** where layers are off.
- With another tool picked, the section and its list stay, and the frame and outlines leave the page; **Frame**, or a click on a row, brings them back.
- The codes read are those inside the frame.
