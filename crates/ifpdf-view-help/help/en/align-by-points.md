---
covers: tool:view.link.points, cmd:view.link.points, cmd:view.link.point, cmd:view.link.points.clear, cmd:view.link.turn, cmd:view.link.mirror
related: the-window, differences, tape-measure
words: align by points, align, alignment, align two files, align views, anchor points, reference points, register two files, overlay, point A, point B, shifted artwork, other size, scaled artwork, turned file, mirrored file, upside down, compare two versions, move one file, match two files, angle, deskew, straighten, skewed scan
---
# Align by Points

Bring two linked files together by places you click in both, when their artwork stands elsewhere on the page, is of another size, is turned, even by a small angle, or is mirrored.

## How to use

1. Link the two files, in tabs of one window or in two windows: see {page:the-window}.
2. Choose {menu:view.link.points}, or click the button with two crosses in the comparison bar. The options bar tells what to do next.
3. In one file, click a place that both files have, such as a corner. This is point A.
4. Go to the other file: choose {cmd:window.tab.swap}, press in the other pane, or go to the other window. In a pane, the press that makes it active sets the point at once.
5. Click the same place there. The file you clicked last stays, and the other one comes to it.
6. For artwork of another size, or a turned, skewed or mirrored file, set point B the same way, far from point A.
7. To correct a point, drag it.
8. Compare with {cmd:window.tab.swap}, {cmd:window.tab.blink} or {menu:window.tab.differences}.

## Settings

| Setting | What it does | Range |
|---|---|---|
| Snap to edges | A point stops on a corner, a line end, a crossing or a line of the artwork, as an end does with {tool:view.tape}. To place a point freely for a moment, hold Cmd on macOS or Ctrl on Windows and Linux. | on at first |
| **Angle** | Turns the file shown alone, on the screen. The arrow keys in the field step it by 0.1°, with Shift by 1°. | −360 to 360° |

## Good to know

- Point A alone moves the file without scaling it. Point B adds the size, the turn and, in most directions, a mirror. Where the two distances from A to B differ by no more than the clicks can be off, the size stays 100 %.
- A mirrored file is not told by the points where B lies level with A, straight above or below it, or at 45°: it may come out upside down. Click {cmd:view.link.mirror} once; the points stay.
- At a click only the second file turns or mirrors: the one that stands later in the row of tabs, or the window opened later. The other keeps the way it stands. Files already aligned with the second one turn with it.
- With both points set, the second file is turned by what the points show, a small angle too, to a thousandth of a degree, and A and B lie on each other. An angle smaller than the clicks can tell is not applied.
- An angle you gave by hand, or one the files already had, stays where both points agree with it. Each point you set or move afterwards checks it again.
- The options bar says by what angle the second file’s artwork is turned. The field **Angle** says how the file shown is turned on the screen, so the two can be opposite.
- A file that cannot be turned to an angle, such as a DXF drawing or a file with {cmd:repeat.on} on, takes the quarter turn alone, and the options bar says how far off each point is.
- In a file askew by more than 10°, the points can now and then tell the mirroring wrong: click {cmd:view.link.mirror} once.
- Set point B far from point A. Where it is too near, the options bar says so and no point is set. The artwork in one file can be up to 20 times as large as in the other.
- The buttons with a sheet in their icons turn or mirror this file alone: **Rotate This File Counterclockwise**, **Rotate This File Clockwise** and {cmd:view.link.mirror}. The rotate and mirror buttons of the toolbar act on all linked files, and the angles stay. Where your quarter turn or typed angle does not agree with point B, the files are aligned by point A alone, and the options bar says how far off point B is. {cmd:view.link.mirror} keeps both points: the file is turned to suit them, and a second click brings it back. In a file that cannot be turned, a mirror that does not agree with point B leaves point A alone in force.
- {cmd:view.orientation.reset} takes the quarter turns and the mirroring off the linked files and sets the angle of the file shown to 0. Files aligned with it by two points that both hold turn with it; the others keep their angles.
- {cmd:view.link.points.clear} takes both points away, and the files stand as before the first one. {key:Escape} takes away a point that is set in one file only.
- The points show only while the tool is in hand. Another tool leaves the files aligned. {cmd:window.tab.blink} puts the tool away.
- While {cmd:tool.deeper} shows a point, the arrow keys move it.
- The points are of one pair of pages and hold for all pages. On another page, a click begins a new point A.
- The points go when you unlink or close one of the files, open another document in its place, or move one file with {cmd:view.link.alone} and link again. They are not kept for the next start.
- Aligned files zoom to fit and center together, so at {cmd:view.zoom.fit} they can be a little smaller than alone. With {cmd:repeat.on} on in one of them, they have no common fit and center, and choosing {cmd:view.link.alone} twice at {cmd:view.zoom.fit} ends the points.
- With three linked files or more, a file shows the points of one pair: its own with the file it was aligned with last.
- Where the artwork is of another size, the second file is as a rule drawn stretched rather than pixel for pixel.
- While one linked file is at an angle, an image that asks to be smoothed when enlarged is drawn without smoothing in all of them, and the status line says **Images unsmoothed**.
