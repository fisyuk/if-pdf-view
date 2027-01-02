---
covers: panel:view.messages
related: opening-a-file, dxf-unit
words: messages, not known, errors, warnings, problems, log, broken file, not drawn, omissions, left out, repaired, repairs, wrench, warning triangle, about this file, find object, zoom, double click, previous, next, copy a message, clipboard, engine notes, locate, highlight, frame, blinking, RGB in CMYK, Lab objects, output intent, color conversion, embedded profile, converted CMYK, transparency group, blending, CMYK in RGB group, gray in RGB group, pure black in four inks, wrong color operator, empty bounding box, BBox
---
# Messages

The {panel:view.messages} drawer says why a file did not open, why a page could not be drawn or why a command was refused.

{scene:messages}

## How to use

1. Open {panel:view.messages} (1) from the left edge when something did not happen as expected.
2. Read the message. With none, the drawer says "No messages".
3. Under **About This File**, read the errors and warnings about the file, and its notes.
4. Under **Not Drawn** (2), read what the engine left out of the part of the page the window shows: a row per object, and why.
5. Under **Repaired** (4), read what the engine drew with a repair: a row per defect, with the kinds of its objects, their number and why.
6. Click a row, or the text under it, to go to its object: a frame round it (5) blinks three times and then stays. A click on the open row stays at the same object.
7. Where a row stands for several objects, click **Previous** or **Next** under the open row to go from one to another; the count between them, such as 2 of 5, says which one you are at.
8. Click the magnifier under the row, **Zoom In on This Place**, to bring the object nearer, and click it again, now **Back to the Zoom Before**, to get back the zoom you had. A double click on a row brings its object nearer too.
9. Click **Copy** (3), the icon of two sheets at the right under the open row, to put the message on the clipboard: one line of text with the page, the object and the reason.
10. Open **Engine notes**, the last row of the drawer, to read what the engine said of the page: its own words, unchanged, with their number. It is there only when the engine said something, and is closed at first.
11. Click a note, or the row over it, to go to what it is about and frame it. The open row of a note has the same buttons.

## Good to know

- A broken file or a page View cannot draw gives a message.
- A click on a row, or on **Previous** or **Next**, never zooms in. It does not move the page when the object is already whole in the window, however small; an object past the window's edge goes to the middle at the same zoom, and one larger than the window is brought farther. The bold frame of the object shown stays large enough to see, even where the object is tiny.
- The frames are solid red for errors and **Not Drawn**, dashed yellow on dark for warnings and **Repaired**. They are on the page only while the drawer is open.
- While {cmd:repeat.on} is on, an object is framed in every copy of the page that shows it in the window.
- In **Engine notes**, a note about a layer, or about a rule over layers, frames one box round what is visible of its content on the page; the row of a layer gives its name, with the object number in the tooltip. A note about a form XObject goes to its places on the page; **Previous** and **Next** go from one to another.
- A note about objects written against the rules but listed under neither **Not Drawn** nor **Repaired**, such as a color set by the wrong operator or a form XObject with an empty box, frames those objects in dashed yellow; **Previous** and **Next** go from one to another. Its row names their kinds, such as **Fill**, **Text** or **Form XObject**, with the number of the content stream in the tooltip.
- A note that stands for many cases, ending in "(more such cases: …)", leads to every object the engine lists for this message, those of the earlier cases with notes of their own too, so the total in its row may be larger than the number in the note. A plus after the total, such as "1 of 128+", says that there may be more.
- A note marked with a warning triangle or a wrench leads to its objects under **Not Drawn** or **Repaired** and selects their row, with the frame of that list. Each click on such a note goes to the next of these objects, and the buttons stand under their row, not under the note. The other frames a note sets are dashed yellow, and no note is framed before a click.
- A note's row with nothing to show says why: **Waiting…** while the page or the file information is being read, **Hidden** where the layers shown hide the layer's content or the form XObject, **Place unknown** in other cases, such as a note that has no objects to frame and is about neither a layer nor a form XObject. A note that names no object and has no mark is only read.
- Closing **Engine notes** removes the frame of a note that has no warning triangle or wrench.
- With reduced motion on in the system settings, the frame does not blink.
- A row under **About This File** leads to an object only where the message has a place on a page. One with several objects says how many, such as "3 places". The open row has the same buttons; a row that leads to no object has none.
- The row about the unit of a DXF drawing that names none leads to no object: a click opens the window that asks for the unit. See {page:dxf-unit}.
- In a file for CMYK print, **About This File** warns of RGB objects, of Lab objects and of output intents that differ, as soon as the file information is read. A file counts as one for CMYK print when it has an output intent with a CMYK profile, a color space of four components, or a painted spot or registration color.
- In any PDF, **About This File** warns when the output intent is not used because its profile is damaged, too large or not an output profile, or the file has too many profiles: **Output intent not used:**, the reason and the profile the page is previewed with. Where an extension gives another profile and colors may no longer match, it warns **Previewed with** that profile, **not this PDF’s** profile. See {page:document-and-pages}.
- The warnings of RGB and Lab objects name the profile their ink values are converted to and, in a file of several pages, the pages; another program may give other values. Gray, spot inks with an RGB or Lab alternate and colors used only in a soft mask do not count. No warning says that the file breaks a standard.
- A while after the file opens, when its pages have been read, these two warnings also name the kinds of the objects with their pages: images, inline images, text, fills and strokes, shadings. With more than two different lists of pages, all the kinds stand first and then all the pages. Where a page could not be read, a warning gives its pages alone.
- When the pages have been read, such a file also gets warnings of CMYK or gray objects in an RGB transparency group, and of CMYK objects in a gray transparency group, with their pages: the colors pass through the group's color space, so their ink values are converted. Spot inks do not count.
- While {cmd:profiles.used} is on, **About This File** also warns of CMYK objects with an embedded profile other than the **Simulation profile**: the pages, the profile, the profile their ink values are converted to and, where it is known, what pure black becomes. **Take Their Numbers as They Are**, under these warnings, turns {cmd:profiles.used} off.
- In a file for CMYK print, a profile that only a transparency group, the alternate of a spot ink or a JPEG 2000 image uses is also told with all its pages once they have been read, before you look at them. Where embedded profiles could not be read, being too large, too many or damaged, one more warning names the pages.
- A file that an extension turned into a PDF, such as a DXF drawing, gets no warnings of RGB objects, Lab objects, transparency groups or output intents. It has the extension's own messages and, where such profiles are in it, the warnings of embedded profiles.
- Output intents differ when they embed different profiles or, without profiles, name different conditions. The warning names the one in use and the others, three at most by name; when none is in use, the ink values are for ISO Coated v2 (built-in).
- Warnings about the file also put a yellow triangle at the page's corner, red where the file has an error or something is not drawn. The status line gives the numbers of errors and warnings about the file; warnings of embedded profiles are not counted.
- A layer that the file itself keeps off (not printing in the file's default configuration, and not shown) gets a warning under **About This File** that names it, with the button **Open Objects**, and a yellow triangle on a page that paints it. Showing the layer takes the warning away. The status line does not count it, and a layer you switched off yourself gets no such warning; nor does a DXF drawing.
- After a click the rows of **Not Drawn** and **Repaired** stay where they are until you move the page yourself; a dimmed row has nothing in the window.
- A note under **About This File** says when the file information could not be read, or not whole: pages not read, for example, or an output intent. Such a note puts no triangle on the page and is not counted in the status line.
- The message of a refused command stays until your next command for the same document.
- The message of a save that failed goes once a later save of the same document succeeds; the status line then tells the name of the saved file.
- A page with an object the engine does not draw yet is drawn without it. Its row says the object is in the file and only the screen lacks it; it is not a fault of the file.
- Where a page's content stream ends in the middle of an operator, a path or an inline image, a row under **Not Drawn** says so: what followed is lost.
- **Not Drawn** lists only what the window shows, and always an object whose place is unknown. Zoom away from an object and its row goes; pan onto it and it returns.
- **None** is said only of a part of the page that has been drawn. Where {cmd:view.draw.stop}, or a page that cannot be drawn, leaves some of what the window shows not drawn at this zoom, **Not known** stands in place of the number under **Not Drawn** and **Repaired**: objects may be missing there, and a number that does stand counts only those known. After a stop, move the page or change the zoom to draw it.
- A plus after the number beside **Not Drawn** says that there may be more objects, whose places are unknown: the engine lists only the first 1,024 it leaves out at a time and counts the rest. A row **There may be more** stands for them. Where the window shows none of the listed objects, **Place unknown** stands instead of the number.
- **Repaired** holds objects the file gives against the standard: the engine skipped or replaced what is broken and drew them. The file itself is not changed. The list is there while the part of the page the window shows has a repair, and always for one whose place is unknown.
- A plus after the number in a row under **Repaired** or **About This File** says that there may be more objects, whose places are unknown.
- While the drawer is open, the objects of a row are framed before any click. Those of a **Repaired** row or of a message about the file are framed only after a click where more than 25 of them are in the window or not all their places are known.
- A row whose object has no known place moves and frames nothing.
- An object that is not drawn at all is listed under **Not Drawn** alone.
- The warning triangle at the page's corner is red for an error of the file or for what is not drawn, wholly or in part, and yellow for warnings about the file alone. A yellow wrench stands for what is drawn with a repair. Rest the pointer on a sign to read what it says; a screen reader finds the two as buttons.
- A click on the triangle opens {panel:view.messages} at **About This File** where the file has an error, else at **Not Drawn** where something is not drawn, else at **About This File**; one on the wrench at **Repaired**, also when the drawer is open and scrolled elsewhere.
- The same signs, as red and yellow outlines, mark the page in {panel:view.pages} and stand at the rows of the drawer, and the status line counts the repairs by defect.
