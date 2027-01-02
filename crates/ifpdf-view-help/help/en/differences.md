---
covers: panel:view.differences, cmd:window.tab.differences, cmd:differences.fading, cmd:differences.on.files, cmd:differences.ppi
related: the-window, align-by-points, inks, settings
words: differences, compare, comparison, compare two files, compare two versions, version comparison, proof against revision, diff, changes between versions, red and blue, highlight differences, visual compare, comparison resolution, ppi
---
# Differences

The tab **Differences** marks where two linked files of a window differ, ink by ink, so that you also find what the eye does not, such as yellow gone from under black.

## How to use

1. Open both files in tabs of one window and link them: show them side by side with {cmd:window.panes}, or link them with **Link With** in the **Window** menu. See {page:the-window}.
2. Choose {menu:window.tab.differences}, or click the third button of the comparison bar. The tab **Differences** opens with the page of the second file, the one that stands later in the row of tabs.
3. Read the marks: red is what only the first file has, blue is what only the second file has. The {panel:view.differences} section names the file of each color.
4. To compare only some inks, hide the others in the {panel:view.inks} section.
5. To leave the tab, choose {cmd:window.tab.differences} again, or click its button once more: the tab stays in the row.

## Settings

The {panel:view.differences} section stands on the tab, and on the tabs of the two files while the tab **Differences** is in the row.

| Setting | What it does | Range |
|---|---|---|
| Comparison Resolution, ppi | The resolution the two files are compared at, on the **Tools** tab of {page:settings}. A higher value finds smaller differences and takes more time and memory. | **Auto**, 150, 300, 600, 1200; **Auto** at first |
| Fade the artwork | Fades the artwork around the marks; 0 keeps its colors, 100 makes a white sheet. At first 85. | 0 to 100 % |
| Highlight on the files’ tabs too | Shows the marks on the tabs of the two files too, each in its own page. At first off. | On or off |

## Good to know

- Inks are compared by name, technical inks among them. An ink that one file alone has is marked whole. The colors and opacities of the inks are not compared. Where one file has more Cyan and the other more Yellow, the mark belongs to the file that has more of the ink that changed most.
- A mark says that an ink differs by 1 % or more, more than one pixel from where it lies in the other file. Pages are compared at the **Comparison Resolution**: **Auto** is 300 ppi, and 150 or 72 ppi for a very large page. A page too large for your choice or for the computer's memory is compared at a lower resolution. Where that is under 300 ppi or under your choice, the section says at how many, as in **Compared at 150 ppi**. At a low resolution a gap that has closed or a digit changed in small print may be missing among the marks, so check small text by eye.
- A page too large to compare even at 72 ppi, such as a roll 1.6 m wide and 12 m long, is not compared, and the status line says **This page is too large to compare**.
- The pages lie by their trim boxes, so artwork that has moved within them is marked. Where the trim boxes differ in size, or a page is turned to an angle, the artwork sets the place. To set it yourself, zoom in until the pages no longer fit, choose {cmd:view.link.alone}, move one file into place and link again, or set it by points: see {page:align-by-points}.
- Files aligned by points are compared by the place the points give, a mirrored file as its mirror image. Artwork of another size is compared at a resolution that fits, such as 287 ppi. Where none does, or a file that cannot be turned is left at too large an angle, nothing is marked and the section says why: **No marks: set both points on corners, far apart**, **No marks at this size of the artwork** or **No marks: the artwork is turned by** an angle.
- The pages are compared as they are shown, each at its angle, and the tab is turned as the second file is. The angles are set on the tabs of the two files, see {page:align-by-points}. While a file is at an angle, images that ask to be smoothed are drawn without smoothing here too.
- Beyond the edge of a page turned to an angle there is nothing, so a page printed up to its edge has thin marks along it though nothing changed: at 0.3°, up to about 2.6 mm deep on a sheet of 1 m.
- **The pages may be misaligned** tells you to check the place of the pages. It always stands where artwork of another size is compared with no points, as after you moved one file by hand: set the points again. **Some differences are outside this page** tells of a difference that lies off the page shown.
- While the search goes on, the status line says **Looking for differences** and how far it has come; then the marks appear all at once. **No differences in the inks shown** is said only of a page compared whole. A look at the tab of one of the two files does not make the search start over, unless the computer is short of memory.
- The tab moves with the two files and follows their layers and inks. It takes no checks, view modes or {cmd:repeat.on}.
- The tab closes when one of the two files closes, leaves the window, is unlinked or gives way to another document. It is not opened again at the next start.
- The tab marks the places only; it does not list or count them.
