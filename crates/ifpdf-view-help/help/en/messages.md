---
covers: panel:view.messages
related: opening-a-file
words: messages, errors, warnings, problems, log, broken file, not drawn, omissions, left out, repaired, repairs, wrench, warning triangle
---
# Messages

The {panel:view.messages} drawer shows the window's last message: why a file did not open, why a page could not be drawn or why a command was refused.

## How to use

1. Open {panel:view.messages} from the left edge when something did not happen as expected.
2. Read the message. With none, the drawer says "No messages".
3. Under "Not Drawn", read what the engine left out of the part of the page the window shows: a row per object, and why.
4. Click a row to show the object; while the drawer is open, the objects of the rows are outlined on the page in solid red.
5. Under "Repaired", read what the engine drew with a repair: a row per defect, with the kinds of its objects, their number and why.
6. Click a row under "Repaired" to bring the objects of the defect into the window, in bold dashed orange outlines.
7. Open Engine notes, the last row of the drawer, to read what the engine said of the page: its own words, unchanged, with their number. It is there only when the engine said something, and is closed at first.

## Good to know

- A broken file or a page View cannot draw gives a message, never a crash.
- The message of a save that failed goes once a later save in the window succeeds; the status line then tells the name of the saved file.
- A page with an object the engine does not draw yet is drawn without it. Its row says the object is in the file and only the screen lacks it; it is not a fault of the file.
- "Not Drawn" lists only what the window shows, and always an object whose place is unknown. Zoom away from an object and its row goes; pan onto it and it returns.
- A plus after the number beside "Not Drawn" says that there may be more objects, whose places are unknown: the engine lists only the first 1,024 it leaves out at a time and counts the rest. A row "There may be more" stands for them. Where the window shows none of the listed objects, "Place unknown" stands instead of the number.
- "Repaired" holds objects the file gives against the standard: the engine skipped or replaced what is broken and drew them. The file itself is not changed. The list is there while the part of the page the window shows has a repair, and always for one whose place is unknown.
- A plus after a row's number says that there may be more objects, whose places are unknown.
- While the drawer is open, the objects of a "Repaired" row are outlined with a dashed line. Where there are more than 25 of them, or not all their places are known, they are outlined only after a click on the row.
- An object that is not drawn at all is listed under "Not Drawn" alone.
- A red warning triangle at the page's corner stands for what is not drawn, wholly or in part, a yellow wrench for what is drawn with a repair. Rest the pointer on a sign to read what it says; a screen reader finds the two as buttons.
- A click on the triangle opens {panel:view.messages} at "Not Drawn", one on the wrench at "Repaired", also when the drawer is open and scrolled elsewhere.
- The same signs, as red and yellow outlines, mark the page in {panel:view.pages} and stand at the rows of the drawer, and the status line counts the repairs by defect.
