---
covers: panel:view.differences, cmd:window.tab.differences, cmd:differences.fading, cmd:differences.on.files
related: the-window, inks
words: differences, compare, comparison, compare two files, compare two versions, version comparison, proof against revision, diff, changes between versions, red and blue, highlight differences, visual compare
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
| Fade the artwork | Fades the artwork around the marks; 0 keeps its colors, 100 makes a white sheet. At first 85. | 0 to 100 % |
| Highlight on the files’ tabs too | Shows the marks on the tabs of the two files too, each in its own page. At first off. | On or off |

## Good to know

- Inks are compared by name, technical inks among them. An ink that one file alone has is marked whole. The colors and opacities of the inks are not compared.
- A mark says that an ink differs by 1 % or more, more than one pixel from where it lies in the other file. Pages are compared at 300 ppi, very large ones at 150 or 72 ppi. On a computer with little memory this goes for smaller pages too. The section then gives the resolution, **Compared at 150 ppi**: a gap that has closed or a digit changed in small print may be missing among the marks, so check small text by eye.
- A page too large to compare even at 72 ppi, such as a roll 1.6 m wide and 12 m long, is not compared, and the status line says **This page is too large to compare**.
- The pages lie by their trim boxes, so artwork that has moved within them is marked. Where the trim boxes differ in size, the artwork sets the place. To set it yourself, zoom in until the pages no longer fit, choose {cmd:view.link.alone}, move one file into place and link again.
- **The pages may be misaligned** tells you to check the place of the pages. **Some differences are outside this page** tells of a difference that lies off the page shown.
- While the search goes on, the status line says **Looking for differences** and how far it has come; then the marks appear all at once. **No differences in the inks shown** is said only of a page compared whole.
- The tab moves with the two files and follows their layers and inks. It takes no checks, view modes or {cmd:repeat.on}.
- The tab closes when one of the two files closes, leaves the window, is unlinked or gives way to another document. It is not opened again at the next start.
- The tab marks the places only; it does not list or count them.
