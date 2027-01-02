# What changed in ifPDF View

Every update of this repository, the newest first; the time is UTC. По-русски: [CHANGELOG.ru.md](CHANGELOG.ru.md).

## 2027-01-02 17:06 · the newest update

**New: Rotate to Angle.** Turn the view of the page by any angle, to level a skewed scan or read slanted artwork: choose View › Rotate to Angle and type the degrees in the options bar. The page stays sharp, the document does not change, and Tape Measure, Size Gauge and Inkspector work on the turned page.

**New: Align by Points.** Two linked files can now be brought together even where the artwork is shifted, of another size, turned by 90° or mirrored: choose Window › Align by Points and click the same one or two places in both, or turn or mirror one file alone with the buttons of the options bar. Swap Files, Blink Files and the Differences tab then compare them in place.

**New: Customize Toolbar.** Put together your own toolbar in Settings › Toolbar: add tools, Quality Control checks and other buttons, take off what you do not need, order them by dragging, add dividers and spaces. Window › Customize Toolbar opens the tab. A right click on the toolbar offers the same and can take off the button under the pointer. Restore Toolbar brings the usual one back.

**Improved: Toolbar.** The units button has left the toolbar, so a narrow window keeps more of the rest: the page number field now stays even in the smallest one. Change the units with View › Switch Units, with the units button in the Pages panel, or with Units on the View tab of Settings.

**Improved: Simulation profile.** View warns in Messages and the status line when the output intent profile is damaged, too large or not an output profile; with no CMYK profile in the PDF, the status line names ISO Coated v2 (built-in). A profile from an extension is named in yellow right after the page number, and if colors may no longer match, a strip over the page offers Use PDF’s Profile.

**Improved: Align by Points.** A small skew, such as that of a scan, is now taken out by the points: choose Window › Align by Points and set both. The options bar has the field Angle, which turns the file shown alone, and each linked file keeps its own angle. Swap Files, Blink Files and the Differences tab compare the pages as they are turned.

**Improved: Comparison Resolution.** In Settings › Tools, choose the resolution two files are compared at on the Differences tab: Auto, 150, 300, 600 or 1200 ppi. A higher value finds smaller differences and takes more time and memory. The new Tools tab also holds Inkspector Resolution, Deeper Zoom and Reticle.

**Fixed: Files Side by Side.** A file that does not open no longer takes a pane away: the pane it came into goes back to the file that was there, and that file is active again if it was before.

**Fixed: Zoom.** After a zoom, a heavy page no longer stays blurred now and then: the sharp picture comes by itself.

**Fixed: Drawers and Side Panel.** When a large part of a drawer or the side panel above the pointer goes away at once, no large blank is left in its place: the panel closes up. What is under the pointer stays where it is as far as the panel can scroll; where it cannot, the panel shows its top.

**Fixed: Keyboard and Screen Readers.** After Enter in a field, Tab now goes on to the next control, and in a narrow window the edge of a drawer or of the side panel follows the pointer as you drag it. A screen reader says why a value or a command was refused, which row is selected and whether a section is open; with it on, on macOS, the arrow keys move through an open list without picking a choice.

**Fixed: Open and Save Dialogs.** On a Mac set to Russian, the system's Open and Save dialogs are now in Russian, not in English. Their language follows macOS, not the language you choose in ifPDF View. So do the items macOS itself adds to the menus, such as Emoji & Symbols.

**Fixed: Values Typed into Fields.** A value typed into a field and not yet entered is now entered before a command from a menu or a hot key, so the command finds what you see. A one-line field keeps your text while its panel changes, and when a button you pressed disappears, the keys pass to the nearest control of the panel.

## 2027-01-01 17:16 · [`868e637dbc7e`](https://github.com/fisyuk/if-pdf-view/commit/868e637dbc7ef28affcb17b11d94d815e896c741)

**New: Files Side by Side.** See two or three tabs of a window at once: choose Window › Files Side by Side or a button in the comparison bar. The files link by themselves and share place, zoom and inks. Press in a pane to make it active: the toolbar and panels act on its file.

**New: New Tab.** Window › New Tab, or the plus in the row of tabs, opens an empty tab, and one file from File › Open, Open Recent or a drop onto the page now replaces the document in the active tab. In Settings › View, Open Files and Open Files from Other Programs set where other files go.

**New: Differences.** Choose Window › Differences for two linked files: a new tab marks where they differ, ink by ink. Red is only in the first file, blue only in the second. The Differences section fades the artwork around the marks and can show them on the files' tabs too.

**Improved: Open.** A page with a compressed image that unpacks to over 1 GB, such as a long roll, can now be drawn: the more memory this computer has, the larger the image may be. The Differences tab now says when a page is too large to compare.

**Improved: Open.** File › Open now opens PDF files over 2 GB, up to a third of this computer's memory, such as long rolls; other open files leave less room. Fit to Window shows a page tens of meters long whole, and zooming in on a very long page stops where the page can still be drawn.

**Improved: Objects.** The document's layers now stand in Objects with the objects placed on them; the Layers section stays for DXF drawings. A click on a layer now selects it and shows its facts below the list; a double click folds it. The new Imposition view shows repeats with their grid, step and gap. A layer the file itself keeps off gets a warning in Messages.

**Improved: Drawers.** For a DXF drawing, the left edge no longer shows icons for Objects and Annotations: they have nothing to show there. Both drawers still open from the Window menu, and a window with several panes keeps the icons while a PDF is in one of them.

**Fixed: Panels.** In a narrow drawer or side panel, a long word on a button, such as a file name in Annotations, is no longer split over two lines when the button itself is wide enough to hold it.

**Fixed: Inks.** Turning the mouse wheel while you hold the button on an ink no longer changes the print order: an ink moves only when you drag it. Where files open in new tabs, one that View cannot open no longer leaves an empty tab, whether you open it in View or from your file manager: the message is in the window that was in front.

**Fixed: Simulation profile.** The Simulation profile no longer comes from an output intent whose CMYK profile is a scanner, display or device link profile: the next output intent is looked at. With no other output intent, ISO Coated v2 (built-in) is used, and Document says “Output intent not used: not an output profile”.

**Fixed: Disk Cache Location.** View no longer waits for a cache next to a PDF, for example on a slow or silent network share: it draws a page while it reads the cached tiles, and takes whichever is ready first. Reading barcodes in a very large area also takes less memory.

**Fixed: Printing method.** In the window that opens from an ink's swatch in the Inks panel, the Printing method list no longer cuts off the bottoms of letters such as g and p. The titles of color pickers are whole too.

**Fixed: Reload.** A value typed in a field and not yet entered is no longer lost when you reload the file from the menu bar on macOS and Windows or by a hot key, close the field's panel from the menu, or change the interface language: it is entered first, as when you leave the field.

**Fixed: Arrow Keys in Settings and Panels.** When you use the arrow keys to change a value in a number field, a choice made of adjoining buttons or a slider that is partly or wholly out of view, Settings or the panel now scrolls to show it.

**Fixed: Keyboard Shortcuts.** Your own shortcuts with F11 or F12, set in Settings › Controls › Keyboard, now run their commands and tools. The two keys themselves no longer tint part of the window blue or disturb its picture.

**Fixed: Patterns, gradients and images.** On pages with transparency, areas filled with a tall tiling pattern no longer lose parts or show wrong ink values as you scroll or zoom. Gradients of shading types 6 and 7 take the colors ISO 32000-2 sets. Some images once cut or left out are drawn. Some layer content shows or hides as the standard says. Without edge smoothing, some straight lines are one pixel thinner, nearer their true width.

## 2026-12-31 18:04 · [`914f33b3b04d`](https://github.com/fisyuk/if-pdf-view/commit/914f33b3b04d9fcd8d85258f5de7a08b1aad82b3)

**Improved: Comparison Bar.** Swap Files and Blink Files in the comparison bar are now icon buttons: two opposite arrows and a split circle. Rest the pointer on a button for its name, its hot key if it has one, and what it does, or on the slider for Blink Speed.

**Improved: Opening a File.** Pages with transparency and images placed at an angle draw faster and take less memory; a heavy one can become sharp in about a third less time. More damaged files open. Some images that came out white because of an error in their ICC color space are now drawn. Gaps between the tiles of a tiling pattern set at an angle are gone; a few can remain where a tile holds an image.

**Fixed: Close Window.** A value typed in a field and not yet entered is no longer lost when you close the window or tab or quit: it is entered first, as when you leave the field. If that leaves unsaved changes, View asks about them before anything closes.

**Fixed: Report a Problem.** One press of Tab now goes from Title to Description. When your network's proxy cannot make the connection for the moment, the messages about a report or an update now name the proxy as the cause. With no document open, Save Report with the File says that there is nothing to attach. In Settings, the keyboard focus is no longer lost when the tab changes.

**Fixed: Gradients made of triangle meshes.** In gradients made of triangle meshes (shading types 4 and 5), every pixel now takes the color that the PDF standard (ISO 32000-2) sets, so at some points the colors and ink values may differ from those shown before. Some errors in the data of such a gradient no longer cut it short: the rest is drawn too.

## 2026-12-30 14:06 · [`140696db86b1`](https://github.com/fisyuk/if-pdf-view/commit/140696db86b1786cf758cfc69fb067d8bb2251da)

**New: Third-Party Licenses.** Help › Third-Party Licenses opens the list of the libraries, fonts and data View is built with, and their licenses, in your system's program for text. The list now comes with the program on macOS, Windows and Linux.

**New: Custom Ink Opacity.** Set how much an ink covers the inks printed before it, from 1 to 99 %, to see what shows through a translucent white: click its swatch in the Inks panel, choose Semi-opaque and type the percent. In Settings › Printing Methods, add your own method or give a method's spot inks a kind or a percent. The PDF does not change.

**New: Tabs in One Window.** Files now open as tabs of one window, each keeping its page, zoom and inks. Drag a tab out to give it a window of its own, or choose Window › Merge All Windows. To open files the former way, set File › Open and Drop to This Window and Files from Other Programs to New Window in Settings.

**New: Swap Files.** Link two tabs of a window with Window › Link With: a comparison bar appears under the tabs. Swap Files shows the other file at the same place; hold its key to see it only while held. Blink Files shows both by turns, the slider in the bar sets the speed. In the Window menu these are Swap Files, Blink Files and Blink Speed; Window › Comparison Bar hides the bar (macOS: View › Hide Comparison Bar).

**Improved: Simulate Seamless Print.** While Barcode is in your hand, the codes read are now outlined in every copy that shows them. In Objects, most rows hidden by a rule over layers are now dimmed, also after you switch its layers or pick another layer configuration.

**Improved: Opening a File.** While View reads a large file, you can go on working with the document still shown. A page you turn to shows its picture from Pages, if drawn there, until it turns sharp, while the window shows the file as it is. In documents of millions of pages, Show Whole Media Box, opening another file and closing the window no longer freeze View.

**Improved: Help.** Long help pages, such as What's New, now scroll as lightly as short ones, also at a large text size.

**Improved: Messages.** Not Drawn now tells when a page's content breaks off and the rest is lost. Images are drawn by the PDF standard, so a thin rule saved as an image one pixel wide may show only at a closer zoom; DXF drawings with a solid hatch of thousands of loops draw much faster.

**Improved: Menus, Inks and the Page from the Keyboard.** From the keyboard you can now open the menu of an ink, a layer or the Size Gauge band, change the print order of inks, use every control of the color picker, resize the drawers and side panel and move the page by the arrow keys with any tool. The Window menu of a linked window has Move Linked Window Alone, and a row of Objects reached by the keys outlines its object.

**Improved: Annotations.** The Annotations drawer now also lists the annotations of an FDF or XFDF file that lies beside the PDF under the same name. They follow the PDF's own under the file's name, numbered on; the page shows their numbers, not their shapes.

**Improved: Linked Windows.** Linked windows show the same inks: hide an ink in one, or show it alone, and the others do the same, matching inks by name; Show one ink in black carries over too. A file without the ink shown alone has an empty page. Colors, ink kinds and layers stay each window's own.

**Improved: Quit.** View asks before it quits if a problem report you typed is neither sent nor saved, or if a report or a file is still on its way. A settings file that cannot be read is kept, and a window says where. When the open file is gone, the status line says “Not found on disk”. On Windows, uninstalling asks you to close View first if it is open.

**Improved: Layers.** A click on the name of a group of layers now folds or unfolds it, as its arrow does. In a narrow panel, text no longer runs past the right edge: it wraps or ends in “…”, shown whole when the pointer rests on it, and a control with no room beside its name moves under it.

**Fixed: Windows After a Graphics Card Failure.** When the graphics card stops working, for example when its driver is updated or reset, every window now draws again by itself, with the same document, place, zoom, tools and inks. If the card cannot be started again, a message says so and ifPDF View closes; the next start opens your files where they were.

**Fixed: Very large windows and pages with very many marks.** A window with very many marks over the page, or a very large window with only a few long ones, no longer freezes as you drag or stays empty after a resize. On heavy pages, a diagonal drag now shows a sharp part sooner. With Edge Smoothing on and a Quality Control check's marks shown, the edge you drag into view is drawn with its marks while you are still dragging.

**Fixed: Layers.** After you switch to another tab, long lists in Layers and Objects show the rows of that tab's document at once: names from the previous document no longer stay in them until you scroll.

**Fixed: Software Update.** A new version's download no longer fails at once when the update server or a proxy puts it off for a moment (status 408 or 429): after a short wait it is tried again by itself.

**Fixed: Report a Problem.** When a report has arrived and only its PDF does not go through because of the network, the window gives the reason and no longer advises saving a zip. In Wireframe, when the outlines or the crosses of image frames cannot be shown, the message says which of them is missing.

**Fixed: DXF Drawings.** Zoomed far out, as with a large sheet shown whole, a drawing's lines are now equally thick in windows up to about 4K, and its numbers and arrowheads no longer look ragged there.

**Fixed: Panels.** The button or page under the pointer stays put while a panel changes: press Next in Barcodes again, or click page after page in Pages, and you get what you see. A list leaves no blank between its rows, so a row you click below an open one may move up. A double click no longer hits a neighboring button, and choice buttons too wide for a narrow panel wrap to the next row.

**Fixed: Report a Problem.** The report's snapshot is of the document the report is about, even when another tab is shown: Retake, or ticking Snapshot of the window again, switches to that document first. If the snapshot cannot be taken, the old one stays and the window says so.

**Fixed: Disk Cache.** The cache that View writes next to a PDF now has the PDF’s own access rights, so a folder prepared by someone else no longer opens it to others. On a network share the server still decides who may read it. Two copies of View running at once no longer delete each other’s pieces in the system folder: one uses it, and the other takes it over when that one closes.

**Fixed: Barcodes.** A frame of the Barcode tool now gives far fewer false results: a Pharmacode out of a longer row of strokes, an ITF-14 out of a longer ITF cut by the frame’s edge, a barcode in a fine screen. A code damaged in one spot is more often marked “Looks like a barcode, not read” than given a wrong check digit. An ITF that ends right at the page’s edge is marked the same way.

## 2026-12-29 06:30 · [`e3a7fc832cd7`](https://github.com/fisyuk/if-pdf-view/commit/e3a7fc832cd7b6099853694868aa81b5e3aba052)

**Improved: Large windows turn sharp sooner at 4 × 4 smoothing.** With Edge Smoothing at 4 × 4, the sharp picture in a large window now comes sooner after a zoom, the middle of the view first.

**Improved: Help.** The help pages Highlight Overprints and Simulate Misregistration now show a trap beside a place where it is missing, Size Gauge its band on small text, and Barcodes a wrong check digit. The Annotations drawer, the loupe of Deeper Zoom and Show Whole Media Box now have pictures too.

**Fixed: Zoom.** Thin lines, tables and barcode bars no longer turn soft after you zoom with the mouse wheel, Zoom In, Zoom Out or the Magnifier: except at very small zooms, the page is as sharp as with Fit to Window. With a trackpad or the slider in the Navigator, it sharpens when you pause. A typed or picked percent stays exact.

## 2026-12-29 05:23 · [`e61c12023162`](https://github.com/fisyuk/if-pdf-view/commit/e61c120231629dc4de35e6265d99d3d116953026)

**Improved: Choices and Help Links from the Keyboard.** A choice made of adjoining buttons is one stop of Tab, and the arrow keys choose. After you open a link in Help from the keyboard, a screen reader says the title of the new page, and Back returns to the link. The screen reader also says that a color swatch opens the color picker, and can pick a ready color.

**Improved: Faster black and white and gray scans.** Most black and white and gray scans are now drawn faster, also when you zoom and move around a page, and look the same as before. Some inline images that were missing from pages now appear, and invisible Type 3 text is no longer drawn.

**Improved: DXF Drawings.** A drawing with a solid hatch of many separate loops, such as thousands of stripes, now draws faster as you zoom and move around it.

**Fixed: Save Report.** Help › Save Report without the File no longer saves a report about the wrong document. If the window shows another document, or none, by the time you choose where to save, nothing is saved and the window says so.

## 2026-12-29 05:02 · [`c3de350e2de6`](https://github.com/fisyuk/if-pdf-view/commit/c3de350e2de61610a5a6225f93a3f5c12d07159f)

**Improved: Objects.** The tree in Objects now lists every object: a long list no longer stops at 50 rows, so you can scroll straight to the one you need. In a scrolled tree of Objects or Layers, Tab now comes to a row in view.

**Improved: Report a Problem.** The window of Help › Report a Problem now names all that goes with a report, such as logs from earlier launches and the open file's size, numbers of pages, inks and layers and a number made from its contents. What goes is unchanged. When the sending of the PDF breaks off, Resume and Cancel are in sight at once.

**Fixed: Barcodes.** The open barcode row now stays in the list, selected, when First 8 folds the list. Document no longer calls an output intent profile damaged when the file has too many profiles to read it, and Software Update names a simulation profile from an extension under Not kept.

## 2026-12-29 01:54 · [`8d3ec9778423`](https://github.com/fisyuk/if-pdf-view/commit/8d3ec9778423844925156f16b46d637af66c21d1)

Under the hood only: nothing changes for the user.

## 2026-12-29 01:32 · [`f282f8b8419a`](https://github.com/fisyuk/if-pdf-view/commit/f282f8b8419a8ec7ca6f78a37ba78121a23a0b67)

**Fixed: Text Fields.** In a long text, moving by a character or a word now always moves the cursor, also where a line wraps. On macOS, moving by words crosses line breaks, deleting the word ahead stops at its end, and the cursor also moves by paragraphs. On Windows and Linux, the find field in Settings › Controls now moves by words and to the ends of the text, and deletes by words, as other fields do.

**Fixed: Check for Updates.** In the Linux Flatpak package, View now trusts your company's own certificate, as your system does, when it looks for updates and when it sends a report from Help › Report a Problem.

## 2026-12-28 22:17 · [`c525941b72f2`](https://github.com/fisyuk/if-pdf-view/commit/c525941b72f2ae6b83258ddf28eba6cd724a6527)

**Improved: Barcodes.** Under an open row in Barcodes and Messages, Copy is now an icon of two sheets. It stays at the right end of the same line as the other buttons and no longer drops to a second one.

## 2026-12-28 22:03 · [`a814bb471fa7`](https://github.com/fisyuk/if-pdf-view/commit/a814bb471fa7c04237ef65056eb1e2137852faf4)

Under the hood only: nothing changes for the user.

## 2026-12-28 21:46 · [`4a1ed680e0ac`](https://github.com/fisyuk/if-pdf-view/commit/4a1ed680e0ac34506d98044e2fb0fe000f445aae)

Under the hood only: nothing changes for the user.

## 2026-12-28 21:02 · [`598bf8242dba`](https://github.com/fisyuk/if-pdf-view/commit/598bf8242dbacab1c227f06f832dab07380c27aa)

**Improved: Check for Updates.** View now looks for updates and sends reports from Help › Report a Problem through the proxy set in your system, and also trusts the certificates your system trusts, such as your company's own. If a proxy or a certificate stops it, View says so.

**Fixed: Text Fields.** On macOS, text fields now move the cursor and select by a word and to the ends of the line and of the text with the same keys as other Mac apps. The keys that delete a word are the system's too, and one can delete everything back to the start of the line.

## 2026-12-28 20:48 · [`6cd1e555a257`](https://github.com/fisyuk/if-pdf-view/commit/6cd1e555a257c27335aba1d803a186d9db13ce0b)

**Improved: Messages.** A click on the open row now stays at its object. Under that row, Previous and Next go from one of its objects to another, Zoom In on This Place brings the object nearer, and Copy puts the message on the clipboard.

## 2026-12-28 20:30 · [`fadb6489d7ac`](https://github.com/fisyuk/if-pdf-view/commit/fadb6489d7ace392d63b9e62923695e547758d15)

**Improved: Scans and field text are drawn.** JBIG2 scans with symbol dictionaries, common output of scanners and OCR, now show their picture. Text of form fields and text boxes whose appearance is not saved in the file is drawn at any size, and most characters its font lacks are drawn in another font.

## 2026-12-28 19:37 · [`117c79a14021`](https://github.com/fisyuk/if-pdf-view/commit/117c79a14021b871af4e3fddf8a2664549a6336a)

**Improved: About.** The About window shows ifPDF View's own icon, the one in the Dock and the taskbar.

**Fixed: Document.** The Document drawer no longer says “none embedded” for an output intent whose embedded profile cannot be read: it tells why. A right click on text in the Help window opens a menu with Copy and Select All; on Windows and Linux it and the menu of text fields open from the keyboard too. With a row open in Barcodes only that row looks selected. The color picker's numbers are centered in their fields.

## 2026-12-28 18:53 · [`a6437bf57dcb`](https://github.com/fisyuk/if-pdf-view/commit/a6437bf57dcb3bc9f04bbff05e4258cd08e889eb)

Under the hood only: nothing changes for the user.

## 2026-12-28 18:00 · [`e44221cd5ebc`](https://github.com/fisyuk/if-pdf-view/commit/e44221cd5ebc2f386e5c3cc96c9bdfc4bc5452bb)

**Improved: Report a Problem.** The report window takes a picture from the clipboard, by your system's paste keys or Paste Picture (on Linux, in a Wayland session). A report now holds the program log too, which records View's starts, ends and faults.

## 2026-12-28 17:37 · [`198f20f74ba3`](https://github.com/fisyuk/if-pdf-view/commit/198f20f74ba3ddd80e3b6e601914fab3aee2a99f)

**New: Show Whole Media Box.** View › Show Whole Media Box draws the page's whole media box, with the bleed and the marks outside the crop box, and frames the crop box. The tools and checks work out there too, and Simulate Seamless Print can repeat by a bleed box that reaches past the crop box.

## 2026-12-28 17:16 · [`b7080ca58f13`](https://github.com/fisyuk/if-pdf-view/commit/b7080ca58f13651d84bf5493f5d8e0b58cbbed2c)

**Improved: Right-click menu in text fields.** A right click in any text field, on macOS a click with Control held too, now opens Cut, Copy, Paste and Select All. On Windows and Linux, the Edit menu has the same four commands, for the text field that has the cursor.

## 2026-12-28 16:29 · [`db34498bbb2b`](https://github.com/fisyuk/if-pdf-view/commit/db34498bbb2b09f6334f879e31687ec8fcb31e46)

**Fixed: Size Gauge.** Pointing at live text, the Size Gauge now passes over text whose inks are all hidden in the Inks section and reads shown text under or beside it. An ink at 0 % does not count, so black text is not read with Black hidden.

## 2026-12-28 15:48 · [`718af1026434`](https://github.com/fisyuk/if-pdf-view/commit/718af1026434b397165763816f35a27dbc879f5f)

**Improved: Document.** The Document drawer now lists the output intents of single pages and tells why a profile was not read. There and in Layers, Fonts, Pages and Ink Details, plain words say why something could not be read; Layers also dims missing layers on pages with JPEG 2000 images whose color it can read. Before an update, View also names the layer configuration you picked, which is not kept.

## 2026-12-28 15:39 · [`5499b7c90d99`](https://github.com/fisyuk/if-pdf-view/commit/5499b7c90d99d840f7d907a1dd866cb0be9ab10d)

**Improved: Barcodes.** Under an open row, Previous and Next step through equal codes, and Zoom In on This Place brings the code nearer; pressed again, it returns to the zoom before. A click on the open row now stays on its current code.

## 2026-12-28 14:36 · [`b73b2249d57a`](https://github.com/fisyuk/if-pdf-view/commit/b73b2249d57acf45a7444b1c080d3c6e24b9e15e)

**Improved: Barcodes.** A click on a row in Barcodes, Messages or Annotations, and Next, no longer zoom in, and a bold frame large enough to see marks even a tiny object. To come nearer, double-click the row, now in Messages too.

## 2026-12-28 14:06 · [`b0469bdc2cf2`](https://github.com/fisyuk/if-pdf-view/commit/b0469bdc2cf283b699798c073917d661fae474cc)

**Improved: Panels.** In a narrow drawer or side panel, a value that does not fit beside its name now stands under it, and buttons fill the line. The reason a command was refused now comes first in the status line. In a narrow window, rest the pointer on the tool's name in the options bar to read a cut hint whole. In Settings, long extension names wrap, and the Inkspector Resolution field has a frame.

**Fixed: Quit.** The Quit hot key now works with a list or a menu open, and on Windows and Linux the windows leave the screen at once on quitting. Tool menus and color pickers opened while a drawing is being built stay open. A file chosen for a window closed meanwhile goes to the front window, or the status line says that nothing was done with it. A newly linked window says at once if it has no matching page.

## 2026-12-28 13:36 · [`da0410b1203b`](https://github.com/fisyuk/if-pdf-view/commit/da0410b1203b95998391da4f9c3433fcd55f40f7)

Under the hood only: nothing changes for the user.

## 2026-12-28 13:27 · [`a2297c31731e`](https://github.com/fisyuk/if-pdf-view/commit/a2297c31731e74d2bafd53eca1edaaea3629987f)

**Fixed: Messages.** Under About This File, Messages now says when the file information was not read, or not whole. A refused command's message goes at your next command. After you switch layers or embedded profiles the tiles are again drawn ahead, and after Clear in Settings › Memory so are the tiles for the loupe.

## 2026-12-28 13:13 · [`59f989277dd7`](https://github.com/fisyuk/if-pdf-view/commit/59f989277dd78deda8e7a6b782505cdc99103a01)

**Fixed: Help Window.** On macOS, Edit › Copy and Select All work on a help page. A shortcut of your own with Cmd, Shift and the minus key runs its command, even one with no menu item, and no longer zooms out.

## 2026-12-28 12:47 · [`2371468c824e`](https://github.com/fisyuk/if-pdf-view/commit/2371468c824eaa3f8eee0a6aa6d6457abc7bf0d4)

Under the hood only: nothing changes for the user.

## 2026-12-28 12:36 · [`e4b28dc058a3`](https://github.com/fisyuk/if-pdf-view/commit/e4b28dc058a37667ac63b163c623ec56275ddb33)

**Fixed: Inks.** An ink that a page paints only at 0 % is dimmed there as Not on page, and Ink Details leaves that page out of Pages, as for Cyan, Magenta and Yellow under black CMYK text alone. Some files with transparency groups or gray JPEG 2000 images no longer list inks they do not have. A spot ink found only on a hidden layer now shows its color.

## 2026-12-28 10:54 · [`9088e856c42e`](https://github.com/fisyuk/if-pdf-view/commit/9088e856c42e4bd093b6c107d7825efc17d7ab64)

**Fixed: Barcodes.** An ITF-14 or UPC-E with a right check digit is read with a rule or dark ground close by; its details say Quiet zone: not free. A turned code is listed once, and more damaged turned codes are read. Strokes all of one width are not reported as unread codes. With Pop-ups off, an empty frame's status line also counts the layers off.

## 2026-12-28 10:44 · [`c7274169cde6`](https://github.com/fisyuk/if-pdf-view/commit/c7274169cde676c732f0043814f6f120dff9f00d)

**Fixed: Tape Measure.** Arrow keys that began by moving only the point leave a placed end where it is, a caught end no longer jumps to a page edge while the search is still running, and Size Gauge too catches the edges of a very large page. Simulate Seamless Print stops reading a die line that is no longer needed. On a page whose boxes cannot be read, Wireframe shows a message instead of the unchanged page.

## 2026-12-28 10:20 · [`c2dc630fc849`](https://github.com/fisyuk/if-pdf-view/commit/c2dc630fc8497e80bc80e1cb90480edaf7196196)

**Improved: Lists, Fields and Links for Screen Readers.** A screen reader now says the names and levels of rows in lists and trees, the choices of an open list, the names of toolbars and fields, and the color picker's sliders. Tab now reaches the links of a Help page and the color swatch of a mark, and the Help contents take Up, Down and Enter.

## 2026-12-28 10:10 · [`d199f0d4b2ae`](https://github.com/fisyuk/if-pdf-view/commit/d199f0d4b2aeb38b00c58561aebff2b30a442e9a)

**Improved: Annotations on the Page.** Annotations now show on the page itself, set to print or not, and are left out of the plates, ink readings, Quality Control checks and file information. Show or hide them with View › Annotations on the Page or in the Annotations drawer.

## 2026-12-28 09:36 · [`faa8ce96dd70`](https://github.com/fisyuk/if-pdf-view/commit/faa8ce96dd70939092d4dc4d733e304edb76d81b)

Under the hood only: nothing changes for the user.

## 2026-12-28 09:18 · [`3e0555640a0d`](https://github.com/fisyuk/if-pdf-view/commit/3e0555640a0d496741f7932c55ed03062cda0b77)

Under the hood only: nothing changes for the user.

## 2026-12-28 09:10 · [`f547ef74ad01`](https://github.com/fisyuk/if-pdf-view/commit/f547ef74ad018f535af1df67ea5dbe0cfa879a82)

**Improved: Size Gauge.** Size Gauge lines also snap to the page's edge and to the page boxes shown, and the box over live text adds the x-height and cap height of an embedded font. A sign on a caught end of Tape Measure shows what it has caught: a square for a line end, a diamond for a corner, a cross for a crossing, an hourglass for a line; an end now also catches a page edge it missed on some page sizes, such as A4.

## 2026-12-28 08:59 · [`820c0f21c6df`](https://github.com/fisyuk/if-pdf-view/commit/820c0f21c6df90f99ac09c43ab1e24be4691a333)

**Fixed: Save Report.** Help › Save Report with the File takes only the file the window showed when you chose it. Under Simulate Seamless Print, a click on a barcode or an annotation in the list frames it for a moment in every copy in view, and small overlapping shapes are no longer taken for a die line. Inkspector reads up to the page's edge, and a DXF drawing now fills a solid hatch of many separate loops.

## 2026-12-28 08:32 · [`899c3b682cb9`](https://github.com/fisyuk/if-pdf-view/commit/899c3b682cb963df300dd6ca13a2533a1ab99ca9)

**Improved: Inks.** A color picked for an ink now keeps the way the ink's tints build up, not a straight ramp. Picked colors over other inks, and inks on a colored substrate, are closer to print. The slanted edges of colored shapes are smoother. For the own color of a Normal spot ink, the picker's Lab is that of the color in the file, also outside sRGB.

## 2026-12-28 08:24 · [`8a4776078843`](https://github.com/fisyuk/if-pdf-view/commit/8a4776078843ee69cdd3ae9af4eb99018988ea4c)

**Improved: Undo in Text Fields.** Every text field now takes back what you typed and brings it again, by its keys or, on macOS, by Edit › Undo and Redo. A long text scrolls to keep the cursor in view, and the status line says why a field does not take a text. If you had given a command the keys with Z that now redo typing, it has its keys from the Standard set again.

**Fixed: Disk Cache.** In Settings › Memory, the explanation of Disk Cache says what the size does, and that files opened again and again open faster with Delete Cached Tiles from Disk on Document Close switched off. In English, the Objects notes and command names say Form XObject instead of form.

## 2026-12-28 07:35 · [`5611b62ba2fc`](https://github.com/fisyuk/if-pdf-view/commit/5611b62ba2fc18a8e54fb016285d3bca03198f1d)

**Fixed: Fonts not embedded.** A page with hundreds of CID fonts that are not embedded is now shown instead of being refused, and so is a page whose spot colors are defined by a very large compressed table. Text in some CID fonts with damaged character widths stands in its place and no longer runs off the page.

## 2026-12-28 06:35 · [`c7180e06aec1`](https://github.com/fisyuk/if-pdf-view/commit/c7180e06aec1e947ed01c7ba9cc804ee7a28abac)

Under the hood only: nothing changes for the user.

## 2026-12-28 06:28 · [`9c89501d8b84`](https://github.com/fisyuk/if-pdf-view/commit/9c89501d8b84b6b01ab47f2caa032ac03efd032f)

**Improved: Memory Cache.** Pages where each area uses only some of the inks, as with many spot inks, now take much less memory, so Memory Cache keeps more pages and zoom levels ready to show at once. The Barcodes check in several open documents takes less memory too. The memory lines in the Timing Log window now also show how much the pictures take.

**Improved: Messages.** In a file for CMYK print, Messages names the kinds of RGB and Lab objects, such as images or text, warns of CMYK or gray objects in an RGB transparency group, of CMYK objects in a gray one and of embedded profiles that could not be read, and gives all pages of a profile used only in groups or spot inks before you open them. Tape Measure snaps to the tip of a sharp corner of a wide line.

## 2026-12-28 06:15 · [`21f63b907957`](https://github.com/fisyuk/if-pdf-view/commit/21f63b907957c1d40025380825a276e4bcb357ee)

**New: Keyboard Shortcut Set.** In Settings › Controls › Keyboard, the Set list has three new ready sets: Prepress Viewer, Prepress Editor and Tool Letters; change a key in one to get your own set with its keys. On macOS and Windows, the commands of Window › Arrange can be given keys too.

## 2026-12-28 06:09 · [`b4d11b654aed`](https://github.com/fisyuk/if-pdf-view/commit/b4d11b654aed90c66f33eb182cacea6ef5b10f42)

Under the hood only: nothing changes for the user.

## 2026-12-28 05:53 · [`d8392ddedd74`](https://github.com/fisyuk/if-pdf-view/commit/d8392ddedd74550dc61d887d813c2208cb54c29c)

**Improved: Help.** Ten more help pages now have a picture of the window, among them Inks, Layers, Messages and Settings. In Quality Control the icon of each check has a number that leads to its name, and Substrate shows one label side by side on paper, clear film and metallized film.

## 2026-12-28 05:38 · [`f1b9bf162072`](https://github.com/fisyuk/if-pdf-view/commit/f1b9bf162072218c6c7bc384c6c9bff3e748a192)

**New: Display Profile.** On Windows and GNOME, where the system does not convert colors to the display, View shows the window through the display's profile; across two displays on Windows, each part through its own. Display Profile on the new Color tab of Settings turns this off. Embedded CMYK Profiles and Ink Opacity move there from the View tab.

**Fixed: Zoom Out.** After you zoom out, the part of the page you were just looking at no longer turns coarse while the sharp picture is being drawn.

## 2026-12-28 05:05 · [`25e3d7b58244`](https://github.com/fisyuk/if-pdf-view/commit/25e3d7b58244479977348ff8be5f065020f38729)

**Fixed: Inks.** A spot ink has the color and the tints that the file gives it, on the page and in Inks: a bright orange that CMYK cannot reach is no longer dulled. The ink's swatch in the list is the color of its solid on white paper.

**Fixed: Drawn with repairs.** Some damaged JPEG images and some CCITT fax images that were left out are now drawn, and Messages lists a damaged JPEG under Repaired. Inks and the warning of RGB objects under About This File now count a printed link or form field that has no appearance of its own; the warning also counts an RGB JPEG 2000 image that names no color space.

## 2026-12-28 04:58 · [`2715103743fc`](https://github.com/fisyuk/if-pdf-view/commit/2715103743fc4c181d45cff25f4afa696fded142)

**Improved: DXF Drawings.** A drawing now shows its hatches, under all else. Zoomed out, a dense one is drawn with a part of its lines and stays light. A gradient, a hatch whose pattern is not in the file or one with too many lines shows its outline alone, and Messages says so. The Tape Measure and the Size Gauge snap to the boundary of a hatch, not to its pattern.

**Improved: Snap to Edges.** With Tape Measure or Size Gauge, the pointer no longer waits over dense artwork while an edge is searched for: where the search takes longer, the snap follows a moment later.

## 2026-12-28 04:34 · [`7e60a2f5faac`](https://github.com/fisyuk/if-pdf-view/commit/7e60a2f5faac3e17074a8cb5c628f3321154ee1e)

**New: Linked Windows.** Window › Link With links document windows: they move, zoom, turn and change pages together, so you can compare files by eye. Click the chain at the upper left corner of the page to move one window alone, and click it again to link it as the pages stand then.

**Improved: Buttons and Swatches from the Keyboard.** Tab now comes to icon buttons and color swatches too. The toolbar and a list such as the inks are one stop each, with the arrow keys moving inside. A white ring shows where you are, panels scroll to it, and Escape gives the keys back to the page.

## 2026-12-28 04:17 · [`c23a1f9c7857`](https://github.com/fisyuk/if-pdf-view/commit/c23a1f9c7857f3b71bdba81cea089ab86ad4f08d)

**Improved: Line Weight in Drawings.** In Settings, on the View tab, choose how thick the lines of DXF drawings are, from 1 to 8 screen pixels at every zoom. Auto, on at first, makes them thicker than before: 2 pixels at 100 % display scale, 4 at 200 %; 1 gives the former thin lines. An Inkspector point on a drawing now reads what the screen shows.

**Fixed: Inks.** The Inks section and the Inkspector list only the inks the file has, process inks too, so an ink's place in the list, by which you pick it from the keyboard, can differ between files; an ink the current page does not use is dimmed as Not on page. To list all four process inks for every file, set Process Inks in the List to Always All Four on the View tab of Settings.

## 2026-12-28 01:23 · [`5943e0707557`](https://github.com/fisyuk/if-pdf-view/commit/5943e0707557443d54a0abe0ad45ef43b1d79079)

**New: Annotations.** The new Annotations drawer on the left lists the annotations in a PDF with authors, dates, texts, statuses and replies, and numbers them on the page; click one to go to its place. It says how many are set to print, and the status line tells how many annotations there are.

**New: Disk Cache Location.** In Settings › Memory, Next to the File or Both keeps the cache beside each PDF, so that another computer opens the same file at once; on macOS, choose this there too. Changing a setting no longer makes the window wait for a slow drive.

## 2026-12-28 01:03 · [`d668839bd077`](https://github.com/fisyuk/if-pdf-view/commit/d668839bd07702456fe0733febc9b12b3b2e5fd2)

**New: Export Shortcut Set.** In Settings › Controls › Keyboard, Export saves your own set of keyboard shortcuts to a file, and Import adds it on another computer with macOS, Windows or Linux, and says if some shortcuts do not work there. On macOS and Windows, save dialogs add a file extension you leave out.

**Improved: Help.** The help has two new pages, Installing ifPDF View and Report a Problem. In its pictures, a number now stands beside the button or part it marks, with a short line, and no longer covers it.

**Improved: Messages.** A file that does not open and a page that cannot be drawn are now explained in plain words; for a file stopped by the PDF bomb protection, the message tells how to open it. The hints of Tape Measure and Size Gauge show how to measure without snapping. On a page without forms, Objects now says what it shows; its button Show on Sheet is now Show on Page.

## 2026-12-28 00:09 · [`f31bb98d3c3a`](https://github.com/fisyuk/if-pdf-view/commit/f31bb98d3c3ae135ec47e35ff51bf31cfd92f61a)

**Fixed: Report a Problem.** Help › Report a Problem no longer keeps a window snapshot left from an earlier report or another document: it takes a new one. Once you have written a title or description or added pictures, the snapshot stays while the window shows the same document, and Retake replaces it.

## 2026-12-27 23:29 · [`3f9bea2f6d4f`](https://github.com/fisyuk/if-pdf-view/commit/3f9bea2f6d4fd322bec3b031f06f239a08a0c17d)

**Improved: DXF Drawings.** A drawing now shows its dimensions, texts, block attributes and filled solids. A DXF holds no fonts, so texts are in similar letters; Chinese, Japanese and Korean characters stay blank.

## 2026-12-27 23:16 · [`ae35ca930fe7`](https://github.com/fisyuk/if-pdf-view/commit/ae35ca930fe776e17a674ef458c0397a677cf01e)

**Improved: Panels.** In a panel, rest the pointer on a value or a name cut short with "…" to read it whole. In a narrow Messages drawer, the details after an object's name go under it. The trees in Layers and Objects work from the keyboard, and a double click folds or unfolds a row. With Reload at Once, a new version waits while a value is half typed in an extension panel's own window.

## 2026-12-27 22:12 · [`6f996e429d90`](https://github.com/fisyuk/if-pdf-view/commit/6f996e429d901ef571410ab9a5ef12a39a27daaa)

**New: Layer Configuration.** A file with several layer configurations has the Configuration list in the Layers section: pick one to see the layers as it prints. Annotations are drawn with their own transparency and blend mode, and Ink Details also finds different definitions of an ink on one page.

## 2026-12-27 21:31 · [`8fe91402d280`](https://github.com/fisyuk/if-pdf-view/commit/8fe91402d28027e4bb91daf9e78f07efa7860638)

**Improved: Overprinting spot inks.** A spot ink printed over other inks now looks like a transparent layer on them instead of a CMYK mix. On average this is closer to print, though a solid spot ink over other solid inks looks darker than on the printed sheet. Ink values and total ink coverage stay the same.

## 2026-12-27 21:27 · [`588664a30f1a`](https://github.com/fisyuk/if-pdf-view/commit/588664a30f1a1cfe29a6cb81267770e76b50075c)

**Improved: Delete Cached Tiles from Disk on Document Close.** This checkbox is now on at first: a closed document's tiles leave the disk, and the first start after the update clears those left from before. The next opening draws the page anew. If you open the same files again and again, switch it off in Settings › Memory and give Disk Cache more space: they then show sooner.

## 2026-12-27 19:27 · [`070b0ade46ec`](https://github.com/fisyuk/if-pdf-view/commit/070b0ade46ec8c6dbe03545b4a6e6a29ff31ddc0)

Under the hood only: nothing changes for the user.

## 2026-12-27 18:54 · [`b8276d63bff2`](https://github.com/fisyuk/if-pdf-view/commit/b8276d63bff2ce75417484070d46f9ac745a9b25)

**New: DXF Drawing Unit.** For a DXF drawing that names no unit, a small window over the document asks for the unit and the scale and shows the drawing's size in each unit. Closed without an answer, it opens again from the warning about the unit in Messages.

**Improved: Display profile.** After “sRGB preview”, the status line tells by which profile you see the colors: it names the display profile, or says that it is from the display's own data or that the system adjusts the colors. It is yellow when there is no profile, it is not applied or unknown, or the display is in HDR mode.

## 2026-12-27 18:08 · [`1cd35c426298`](https://github.com/fisyuk/if-pdf-view/commit/1cd35c42629850224a9a82db100fd3b65d82e202)

**Fixed: Keyboard Shortcuts.** Shortcuts now follow your keyboard layout (on Linux, under Wayland): the key marked with the letter or sign that a menu or tooltip shows runs the command, on German or French keyboards too. Your own shortcuts stay on the same keys, and you can now assign the keys ;, ' and \ as well.

**Fixed: Controls.** ifPDF View no longer crashes when you open the Controls tab of the Settings window a second time, for example on coming back from another tab.

## 2026-12-27 15:09 · [`076f5f104db9`](https://github.com/fisyuk/if-pdf-view/commit/076f5f104db9f0d000657d6d9df2a528d7163b4c)

**Improved: Engine Notes.** In Messages, a click on an engine note about a color set by the wrong operator, or about a form XObject with an empty box, frames its objects, one after another; a note that stands for many cases leads to them too. More JPEG 2000 images are drawn, such as ones with transparency or very large ones, and some change in color.

**Improved: Controls.** The Controls tab of the Settings window now has two parts, Keyboard and Mouse, with a switch at the top. Each has the whole tab to itself: the wheel rows no longer take height from the list of keyboard shortcuts.

**Improved: Inkspector.** For points and areas, the box lists every ink above zero, not only the first 12. If the box is too tall for the window, a line "+ n more" stands in place of the last inks, and the totals stay whole.

**Fixed: Report a Problem.** In Help › Report a Problem, a sent report's link that is too long for its line ends in “…”, and Copy Link stays in view. If the browser does not open, the message no longer shows the report's address: it asks you to copy the link and open it yourself.

## 2026-12-27 12:20 · [`94d5abc39872`](https://github.com/fisyuk/if-pdf-view/commit/94d5abc3987218b0d0fc0403a3f86d08b527d487)

**Fixed: Zoom.** After a zoom, the page, frames and measurements no longer jump, and a colored substrate no longer flashes white. View's pointers are sharp on high-resolution Mac displays and full-size on scaled Windows and Linux ones. Simulate Seamless Print frames Messages objects in every copy in view. Tool hints do not cover pop-ups. The Navigator answers the macOS wheel properly and shows a hand on Windows.

## 2026-12-27 12:15 · [`4be0f06c097f`](https://github.com/fisyuk/if-pdf-view/commit/4be0f06c097f7f745cabae6dc46594172eabeb78)

**Improved: DXF Drawings.** While View builds the page of a DXF drawing, the document still shown in the window now redraws after a pan or zoom, and Inkspector and the Barcodes and Total Ink Coverage checks work on it. In other windows, these checks and the pictures in Pages no longer wait for the drawing. The checks also go on in every window while View reloads a drawing that has changed on disk.

**Improved: Pages.** In a document of millions of pages the Pages drawer now opens at once, and its first pictures come about a second after the document. On Windows and Linux, quitting after Clear or lowering Disk Cache no longer waits for the old cache files to be deleted. On every system the next launch deletes what is left.

## 2026-12-27 11:54 · [`777ef1263b4d`](https://github.com/fisyuk/if-pdf-view/commit/777ef1263b4d0ed43529661a716b503c4b045a27)

**Improved: Messages.** Where a stop or a failure has left part of the page not drawn, Messages now says “Not known” instead of “None”. In the status line, the reason a command was refused now comes ahead of the zoom and the check's state; the line also tells when edge smoothing is lowered at the current zoom. Document tells when not everything in the file was read.

**Improved: DXF Drawings.** A binary DXF now opens with File › Open, just as an ASCII DXF of the same drawing does. Stop Drawing, chosen while a large drawing opens, now ends the reading of the file too, so it no longer goes on in the background.

**Fixed: Edge Smoothing.** With View › Edge Smoothing at 2 × 2 or 4 × 4, edges of a single ink, such as black text or a cyan line, are now smoothed like edges of several inks, and lines no longer break where tiles meet. Die lines in a Technical ink on a colored substrate are smooth too. With Ink Opacity at Simple, an opaque ink such as White leaves no dark line where it ends with the ink beneath.

## 2026-12-27 10:48 · [`eea9909192c8`](https://github.com/fisyuk/if-pdf-view/commit/eea9909192c8b13b186582618b9644bf2aabb70f)

**New: Arrange Windows.** On macOS and Windows, Window › Arrange puts the document windows Side by Side or Stacked on one display, and the window you are in stays in front. A document window can also be made smaller than before.

**Improved: Processing step.** Ink Details and a layer's tooltip in Layers name the file's processing step, such as Structural, Cutting. Layers dims a layer with nothing on the page or hidden with the layer above it. The page shows the ink kind picked in Inks before OK, and an ink dragged to the panel's edge scrolls a long list. The Inkspector says when layers are not as printed. Messages follows the layers shown.

**Improved: Barcodes.** Where a frame of the Barcode tool finds no code, its pop-up, or the list with Pop-ups off, now says how many layers are off in the window. A pop-up stays while Barcodes works in another window, and an open row left with fewer codes by other layers shows its first.

**Fixed: Startup Error Message.** When ifPDF View cannot start, for example without a graphics driver, a message now says why and where the details are. On Windows, OK now comes before Cancel, and file dialogs stay over their window. On macOS, a Display Size set by ruler survives a change of system language. On GNOME, the window you pick in the Window menu comes to the front.

## 2026-12-27 10:15 · [`7c49aaa9fb0c`](https://github.com/fisyuk/if-pdf-view/commit/7c49aaa9fb0cdbcab7ac77ff9e5c6feb57c0a89c)

Under the hood only: nothing changes for the user.

## 2026-12-27 07:04 · [`e9da4ba39dba`](https://github.com/fisyuk/if-pdf-view/commit/e9da4ba39dba96942a2a4b0d33d0ad3f8e2ffea8)

**Fixed: Report a Problem.** Help › Report a Problem shows the number and link of a report already out when you pressed Stop. If no number came, pressing Send again with nothing changed does not store the report twice. The window tells you when the PDF being sent can no longer be read. After a failed write, the timing log on disk goes on and notes how many lines were lost; the Timing Log window names every operation in words.

## 2026-12-27 07:00 · [`4b2510a4142a`](https://github.com/fisyuk/if-pdf-view/commit/4b2510a4142a2666759d1b6683a122bb4e05f2bc)

**New: Help on the Web.** The help is now also on the site. In the Help window, On the Web opens the current page in your browser, in the window's language. Help › Help on the Web opens the start page.

**Improved: DXF Drawings.** A drawing's dashed, dash-dot and dotted lines now show as its line types set them, not solid. Layer names of older drawings in DOS or ISO 8859 code pages read right, and a new background keeps the inks where Simulate Misregistration moved them. Messages says when a name or a line type could not be read or fully shown.

**Improved: Barcodes.** A frame of the Barcode tool now finds turned codes far more often, with small and large modules. Two neighbors at the same angle are both read, and a turned code is far less often listed twice or with a wrong rotation. A damaged code, very thin or large, is more often marked “Looks like a barcode, not read”.

**Fixed: Size Gauge.** The Size Gauge no longer gives the font and size of text wholly under a solid fill, such as a white box, or an opaque image. With a band on the page, Deeper Zoom shows where a click puts the line, and a size typed by hand is saved exactly, not rounded. Stop Drawing now also stops the search for edges and the reading of text until the view changes.

**Fixed: Layers.** After Show Layer Alone, a click on an eye leaves the rest of the picture as it is; after Show All Layers, the others stay shown, except locked ones and layers of a set. A sublayer you show brings the layers above it. Point at a layer's name to read whether it prints. An ink of 70 % solidity that the file calls opaque is simulated at 70 %, and Objects dims the forms that layers hide.

**Fixed: Simulate Seamless Print.** Staggered cut and the Shape frame now cut right a label whose window holds a ring or is drawn twice. A new frame leaves no gray beside the copies, the Inkspector reads the pixel shown at a seam, deep zoom is faster with Overhang or a die line, and Timing Log shows the time of Ink shape read.

## 2026-12-27 04:13 · [`8c961781f66d`](https://github.com/fisyuk/if-pdf-view/commit/8c961781f66d64f238e2e1b4d9257e426970151d)

**Improved: Keys and Mouse.** Keys pressed while a menu is open no longer act on the page behind it, and a held hot key repeats only page, view, zoom and ink steps. Most hot keys with Cmd or Ctrl also work from text fields. On macOS, Control-click is a right click; mouse side buttons run Previous View and Next View; on Linux, Alt with a menu's first letter opens it; a Magnifier click that slips up to 10 pixels stays a click.

**Improved: Report a Problem.** Before you send, Help › Report a Problem now states above its buttons what rights you give by sending a report, that your attached files stay yours and what not to send. These terms, Send and Save Zip stay in sight while the fields above them scroll.

**Fixed: Edge Smoothing.** With View › Edge Smoothing at 2 × 2 or 4 × 4, straight horizontal and vertical lines of zero width, and other such lines where the PDF asks for them to be adjusted to the pixels, are drawn on whole pixels. Fit to Window no longer stretches the page's picture slightly: text and edges are sharper there, and no gray strip is left beside these lines.

**Fixed: Hand.** On a heavy page, moving the page after a zoom now shows a coarse picture, not white, until the sharp one arrives. "Drawing" leaves the status line once the window is sharp, and Stop Drawing keeps the sharp parts already drawn.

## 2026-12-27 01:05 · [`e5b1ea071f3a`](https://github.com/fisyuk/if-pdf-view/commit/e5b1ea071f3afd42110a0768605f177fb73c3314)

**Fixed: Open.** On macOS, you can now paste and cut text with the keyboard in the system's Open and Save windows, including the field where you type a path. The menu bar has an Edit menu; its Undo and Redo work in those windows only.

## 2026-12-27 00:08 · [`6724476e8ce5`](https://github.com/fisyuk/if-pdf-view/commit/6724476e8ce5cf395b8f5547e3e57da573615686)

**Improved: Settings.** What a setting does now shows under a round “i” icon after it, on every tab of the Settings window: point at the icon or click it. The rows stand closer together, so more settings are in view at once.

**Improved: Engine Notes.** In Messages, a click on an engine note about a layer, a form XObject or an object listed under Not Drawn or Repaired frames it on the page. A note about a layer names the layer. Where there is no place to show, the row says why, such as “Hidden” or “Place unknown”.

## 2026-12-26 22:44 · [`fb607f264f65`](https://github.com/fisyuk/if-pdf-view/commit/fb607f264f65866a94ef7fb3d39d77d77b7ccf34)

Under the hood only: nothing changes for the user.

## 2026-12-26 20:56 · [`5803870b713c`](https://github.com/fisyuk/if-pdf-view/commit/5803870b713c11f4dc8f9d5740f27b8e55b69337)

**Improved: Mouse Wheel.** In Settings › Controls, the wheel with Shift and with Cmd or Ctrl can now be set to Off: turning it with that key held does nothing. On Windows, Off in the row with Ctrl may also switch off zooming by pinching on a trackpad.

## 2026-12-26 20:53 · [`8d32fe721694`](https://github.com/fisyuk/if-pdf-view/commit/8d32fe7216943b2ec0538cd8675f79b646123725)

**New: File › Open and Drop.** A file from File › Open, Open Recent or a drop onto a window can now open in a new window, and your document stays: choose New Window in Settings › View, row File › Open and Drop. The row Open Files In is now called Files from Other Programs.

## 2026-12-26 20:26 · [`d8bc59aec4fb`](https://github.com/fisyuk/if-pdf-view/commit/d8bc59aec4fb6d1e23e93f22c8fa931c52bfa3f2)

Under the hood only: nothing changes for the user.

## 2026-12-26 19:38 · [`fb9ea0ca71a3`](https://github.com/fisyuk/if-pdf-view/commit/fb9ea0ca71a39c0b6dae2f522a0c29c7e44e15e8)

**Improved: Barcodes.** A click on a row of the list now keeps the zoom, so you see where the code stands on the page, and a frame shows round it for a moment. The zoom changes only for a code too small to see or larger than the window. A double click brings the code nearer. These rows and those of Messages also work from the keyboard.

## 2026-12-26 19:36 · [`58ca5f486015`](https://github.com/fisyuk/if-pdf-view/commit/58ca5f48601546772d1a74c54e1f24c5688763e5)

**Improved: Mouse Wheel.** The wheel alone zooms, and with Shift turns pages while the whole height of the page is in view. The Wheel rows, with the new choice Pages, are now in Settings › Controls, with the keyboard shortcuts. For the old way, set Wheel to Up and Down and Shift + Wheel to Left and Right. On macOS the wheel now zooms in full steps, as on Windows. On Windows a trackpad follows these rows too.

## 2026-12-26 18:44 · [`797e5ec734eb`](https://github.com/fisyuk/if-pdf-view/commit/797e5ec734eb9beb6a2142e3e486426e2d8f7ac1)

**New: PDF Bomb Protection.** Most files of millions of pages or objects now open, though such a file can take gigabytes of memory. With Show Debug Panel on, PDF Bomb Protection can also be turned off in the Debug drawer; then a broken or harmful file can take all the memory.

**Improved: Prepare on Open.** Files open without the wait under Building tiles, and a heavy page can show about a second sooner: Prepare on Open is now off at first, even if it was on before. To have a zoom to 100 % ready before the page opens, turn it on in Settings › View.

**Fixed: Edge Smoothing.** With View › Edge Smoothing at 2 × 2 or 4 × 4, lines of zero width and, where the PDF asks for it, other lines thinner than a pixel are no longer pale: they are one pixel wide and as strong as with smoothing off. A line on the border of two pixels shows lighter, two pixels wide.

## 2026-12-26 17:03 · [`155ae5583f0d`](https://github.com/fisyuk/if-pdf-view/commit/155ae5583f0df7e6d9a98660e15ffc0b44bbdbdf)

**New: Use Embedded Profiles of CMYK Objects.** Messages now warns of CMYK objects converted by their own embedded profile, the Inkspector shows their Original and Converted values, and the Document drawer marks each such profile Converted or Ignored. To take the ink values as in the file, turn this off in the View menu or the Document drawer; in Settings, Embedded CMYK Profiles sets how files open.

**Fixed: Images with a soft mask.** On a page that sets its own default CMYK or RGB color space, an image with a soft mask is now drawn whole. Before, some or all of it could be missing, with no word of it in Messages. Extremely thin vertical lines no longer disappear.

## 2026-12-26 16:10 · [`e8b1933fc607`](https://github.com/fisyuk/if-pdf-view/commit/e8b1933fc6072562723600696e2bd3c63b5d2610)

**Improved: Ink Details in Russian.** In the Russian interface the Ink Details drawer has a name of its own. Before, it had the same name as the Inks section.

## 2026-12-26 15:28 · [`77ca7e04e1a6`](https://github.com/fisyuk/if-pdf-view/commit/77ca7e04e1a666d11079f711ef62d583b63ee66f)

**New: When an Open File Changes.** View notices when another program saves an open file: a strip over the page offers Reload, and you stay on the same page at the same zoom. To get new versions by themselves, choose Reload at Once in Settings › View. File › Reload reads the file again at any time.

## 2026-12-26 15:10 · [`763423026405`](https://github.com/fisyuk/if-pdf-view/commit/763423026405c21a693894089972853a83c9455d)

Under the hood only: nothing changes for the user.

## 2026-12-26 14:38 · [`793159541b7f`](https://github.com/fisyuk/if-pdf-view/commit/793159541b7f3229dd98e017cdc0f09c2bca6289)

Under the hood only: nothing changes for the user.

## 2026-12-26 13:03 · [`2dd590abf3d2`](https://github.com/fisyuk/if-pdf-view/commit/2dd590abf3d23265403863a8ccf899f0bf75b1a5)

**Improved: Messages.** Under About This File, Messages warns of RGB or Lab objects and of differing output intents in a CMYK file. RGB, Lab and ICC-based colors are now converted with black point compensation, unless the file turns it off: dark shades stay apart, and ink values change.

## 2026-12-26 12:24 · [`d72c09ac0f99`](https://github.com/fisyuk/if-pdf-view/commit/d72c09ac0f993b8e44e19a3db59e5dce3d7306e5)

**New: Keyboard Shortcuts.** Give commands and tools your own hot keys under Keyboard Shortcuts on the Controls tab of the Settings window, and keep several sets of them. The chosen set works at once in every window, in menus, tooltips and help.

## 2026-12-26 09:49 · [`6c11d1711a73`](https://github.com/fisyuk/if-pdf-view/commit/6c11d1711a733528fb8d20d86f8161bba7aa7592)

**Fixed: Software Update.** In Software Update and Report a Problem, the scroll bar no longer covers the ends of lines or fields. On Windows, a letter pressed with Alt, as when you open a menu, is no longer typed into a text field.

## 2026-12-26 09:00 · [`3c4503c7c3e4`](https://github.com/fisyuk/if-pdf-view/commit/3c4503c7c3e4e6d278f1422a2a9338d253430a30)

Under the hood only: nothing changes for the user.

## 2026-12-26 08:23 · [`8c0d71316e12`](https://github.com/fisyuk/if-pdf-view/commit/8c0d71316e12d583d0ed44a570b46014ee0b8f60)

**Improved: DXF Drawings.** Your system's file manager now offers View in its Open With list for a DXF drawing, beside your other programs, as for a PDF. A drawing opened that way goes to the View already running and follows the Open Files In setting.

## 2026-12-26 08:20 · [`8c6b07225745`](https://github.com/fisyuk/if-pdf-view/commit/8c6b07225745d5a33d1826072910c8495662e986)

**New: Bring Window to Front.** On Windows and Linux, the Window menu now lists the open windows to switch to, minimized ones too; on GNOME with Wayland, click the notification that appears. In ifPDF View Help, the keyboard scrolls the page at once and table columns fit their content. In Report a Problem, the title stays on one line, and you can type on after a failed sending.

## 2026-12-26 08:14 · [`7e23477378fd`](https://github.com/fisyuk/if-pdf-view/commit/7e23477378fdfa47c3719f41dc8cdcd2ba202bde)

**Improved: Edge Smoothing.** A heavy page viewed at deep zoom can now become sharp even sooner: with View › Edge Smoothing at 2 × 2, the default, up to 1.4 times as fast as in the previous build.

## 2026-12-26 07:52 · [`b76b2f452ec3`](https://github.com/fisyuk/if-pdf-view/commit/b76b2f452ec33e98b69067e815f38b3c88727c0c)

**Improved: Inks.** In Inks, Layers and Highlight Overprints, the eye is now larger and solid, in a thin frame. A hidden item has an empty frame instead of a crossed-out eye, so you tell shown from hidden at a glance. Click the frame to show it again.

## 2026-12-26 06:42 · [`d9d58a7ce3c8`](https://github.com/fisyuk/if-pdf-view/commit/d9d58a7ce3c861f418ef7dc2e1ecb19ee1ee445b)

**Fixed: Document.** The mark “output intent” now stands on its own line under the Simulation profile name, so a long name no longer hides it. In Flatpak, when View is not allowed to see several files opened together, the message now says why, and a window without a document offers Copy the Command. Tape Measure writes a negative angle with a minus sign, not a hyphen.

## 2026-12-26 05:51 · [`4db6eb5f7d49`](https://github.com/fisyuk/if-pdf-view/commit/4db6eb5f7d493970891b2d39ce08b000d1b911f3)

**Improved: Delete Cached Tiles from Disk on Document Close.** This new checkbox in Settings › Memory, off at first, deletes a document's tiles from the disk once its last window closes or you quit ifPDF View; turned on, it also deletes those of all files not open. The next opening draws the page anew. The other checkbox is now Free Cached Tiles from Memory on Document Close.

## 2026-12-26 04:42 · [`64c8727cd290`](https://github.com/fisyuk/if-pdf-view/commit/64c8727cd2903dd6c28ec8ec257d171e08f3e4ea)

**Improved: Disk Cache.** Drawn pieces are kept on the disk compressed without loss: the same files take several times less space, so a cache of the same size holds more documents for reopening. In Settings, on the Memory tab, In use shows a size under 1 GB in MB.

## 2026-12-26 03:01 · [`623b2e5f86cd`](https://github.com/fisyuk/if-pdf-view/commit/623b2e5f86cd1ebf5771ce8827cac5570b488917)

Under the hood only: nothing changes for the user.

## 2026-12-26 02:50 · [`e5f2e6889e19`](https://github.com/fisyuk/if-pdf-view/commit/e5f2e6889e19051086c9d5508234abaf5157c9e8)

**Improved: Open.** File › Open and a drop onto a window now take several files: each document opens in a window of its own, and no open document is replaced. The same holds for several files opened from outside View when Open Files In is set to Front Window. More than ten documents are asked about first, and a message names the files that did not open.

## 2026-12-26 02:06 · [`3b761b851a20`](https://github.com/fisyuk/if-pdf-view/commit/3b761b851a208bfd275b60088b6d1c7d5738727f)

**Improved: Opening a File.** A file View cannot find or read now gets the reason in words after a red triangle, with no error code. In the Linux Flatpak package, when Flatpak does not let View see a file named in a terminal, the window without a document offers, where it helps, a command and Copy the Command: run it once, then start View again.

## 2026-12-26 01:23 · [`232501e19687`](https://github.com/fisyuk/if-pdf-view/commit/232501e19687f2a4065e3f2e91630fc2ef8e56e2)

Under the hood only: nothing changes for the user.

## 2026-12-26 00:14 · [`aa5db80bc4e2`](https://github.com/fisyuk/if-pdf-view/commit/aa5db80bc4e2cbb45cf5deab2c63cc6e5a2b54de)

**Improved: Simulation profile.** The picture of a file with a CMYK profile in its output intent, and the ink values of its RGB, Lab and ICC-based colors, now go through that profile instead of the built-in ISO Coated v2. The Document drawer names the Simulation profile in use and, if the file's own profile cannot be used, says why.

## 2026-12-25 23:12 · [`790b478c2b74`](https://github.com/fisyuk/if-pdf-view/commit/790b478c2b74c3684b3cc8af3b7dba6aa7268348)

**Improved: Edge Smoothing.** A heavy page viewed at deep zoom can become sharp sooner: with View › Edge Smoothing at 2 × 2, the default, up to 1.4 times as fast, and at 4 × 4 more than twice as fast.

## 2026-12-25 22:49 · [`937b18c11f8b`](https://github.com/fisyuk/if-pdf-view/commit/937b18c11f8bd7ef19f84f608cd7e18c0562ace0)

**Improved: Open Files In.** On Windows and Linux, a file opened from outside View, as by a double click, now goes to the View already running instead of starting another one. It takes an empty window or a new one; to replace the document in the window in front, choose Front Window in Settings › View, row Open Files In.

## 2026-12-25 22:39 · [`2931b40c08e8`](https://github.com/fisyuk/if-pdf-view/commit/2931b40c08e8676d7f3615fefbc7d39a2d25580e)

**Fixed: Size Gauge.** In the tool's fields, letters that reach below the line, such as g, p and y, show whole.

## 2026-12-25 21:37 · [`5b4219693d78`](https://github.com/fisyuk/if-pdf-view/commit/5b4219693d785d57d12fdfc1bf6267f52658804d)

Under the hood only: nothing changes for the user.

## 2026-12-25 20:25 · [`16ebac0be60e`](https://github.com/fisyuk/if-pdf-view/commit/16ebac0be60efd531b2ea207c3b2c11d617d3b94)

**Improved: Open Files In.** On macOS, a file opened from outside View, as by a double click, now takes an empty window or a new one, and your document stays. Several files each get a window of their own. To replace the document as before, choose Front Window in Settings › View, row Open Files In.

## 2026-12-25 19:30 · [`d080144f47d1`](https://github.com/fisyuk/if-pdf-view/commit/d080144f47d1e8483bba17648bb2a3e2551ea568)

**Improved: Opening a File.** A page with large opaque images placed at an angle now draws faster, in some cases almost twice as fast.

## 2026-12-25 18:55 · [`f503ae4668e2`](https://github.com/fisyuk/if-pdf-view/commit/f503ae4668e2b34365a1ad6c67763ea5d8568656)

**Fixed: Color Picker.** The color picker shows the words New and Current in full, and no longer loses the first digit you type right after it opens. When it closes, the cursor returns to the field it was in before. The Substrate picker no longer stays open when you open another file.

## 2026-12-25 18:18 · [`1540f9de5f32`](https://github.com/fisyuk/if-pdf-view/commit/1540f9de5f320eaa6719f6856c9ef62deeb8d0a0)

Under the hood only: nothing changes for the user.

## 2026-12-25 16:29 · [`636bd94cb0d8`](https://github.com/fisyuk/if-pdf-view/commit/636bd94cb0d84f9d3f34c7a4f9ffafc0bd6d561d)

**Improved: Software Update.** After an update, every window with a file opens again with its size, place, page and zoom, not only the window in front. On Linux with Wayland the system chooses the places. On Windows, Enter in the file dialog of an empty window's Open button no longer opens a second dialog.

## 2026-12-25 15:57 · [`8ac61d0c91a9`](https://github.com/fisyuk/if-pdf-view/commit/8ac61d0c91a94f2af732182bce8bd8cd33364e50)

Under the hood only: nothing changes for the user.

## 2026-12-25 14:48 · [`7bbcc1b5fa3d`](https://github.com/fisyuk/if-pdf-view/commit/7bbcc1b5fa3d441683059f69b806b934a1f3bdbb)

**New: New Window.** Window › New Window opens another document window with its own file, page, zoom, tool and panels. You can now look at two files at once, or at two places of one file. Menus and hot keys act on the window in front.

## 2026-12-25 12:43 · [`f508c7b2d561`](https://github.com/fisyuk/if-pdf-view/commit/f508c7b2d561761f97d5af6a60955d844653ee27)

**Improved: Display Size.** Display Size now takes one row on the View tab of Settings; the Calibrate button shows the line to hold a ruler to, and the line is hidden again once the measured length is taken. A yellow triangle marks a display whose size the system does not give.

## 2026-12-25 12:09 · [`88837681c2f0`](https://github.com/fisyuk/if-pdf-view/commit/88837681c2f06644870d6ccfdeda20413d22163c)

**Improved: Settings.** An extension's settings now open with the Settings button in its row on the Extensions tab: the background of DXF drawings is there, and the DXF tab is gone. The interface language is chosen in the first row of the View tab.

## 2026-12-25 11:20 · [`dabf484f50ba`](https://github.com/fisyuk/if-pdf-view/commit/dabf484f50ba151a57ab59fa37b6a59b2ea98250)

**Improved: DXF Drawings.** A drawing's slanted lines and curves are now smooth, without steps. At every zoom and on every background the lines stay thin, 1.25 screen pixels wide.

## 2026-12-25 11:04 · [`a2f875522914`](https://github.com/fisyuk/if-pdf-view/commit/a2f87552291443e1d74d69c64272fdac54f8e68b)

**Fixed: Magnifier.** Dragging out a frame straight across or straight down, with the Magnifier or in the Navigator, no longer freezes the window on Windows: the flat frame shows, and the view zooms as usual. Should a window stop getting new pictures from the graphics card, it now recovers without being resized.

## 2026-12-25 10:34 · [`df222348d65a`](https://github.com/fisyuk/if-pdf-view/commit/df222348d65a3f64b716324a62fc19a5d7be5685)

**Improved: Simulate Flexo.** Load Curve now reads .amp files too: a curve drawn by hand in an image editor is exact in .amp and smoothed in .acv. As with .acv, you can choose a curve for each spot ink under the graph.

## 2026-12-25 09:37 · [`14b167c31526`](https://github.com/fisyuk/if-pdf-view/commit/14b167c3152681ec761d069693e63a8bba71f120)

**Improved: Opening a File.** A page with large images placed at an angle in a transparency group with an ICC color space now opens in seconds instead of minutes. On other pages, images with a soft mask placed at an angle draw faster too.

## 2026-12-25 08:49 · [`4fc1f2f13629`](https://github.com/fisyuk/if-pdf-view/commit/4fc1f2f136293d3d9c1098d273178da4a3cd00c3)

**Improved: Prepare on Open.** Preparing a heavy page on opening often takes about a third less time, and the percent starts to rise much sooner. The page now dims under Building tiles only once it is on the screen, not while it is still empty. It may open a moment before its edge smoothing is done.

## 2026-12-25 05:04 · [`8a51bce643fa`](https://github.com/fisyuk/if-pdf-view/commit/8a51bce643fa2d08860a1846ca7f72ae44ddf96e)

**Fixed: DXF Drawings.** A drawing's lines are no longer pale: at every zoom and on all three backgrounds they show in their full color, one screen pixel wide. Slanted lines and curves look stepped, as Edge Smoothing is not available for a drawing.

## 2026-12-25 03:25 · [`87e6b3dd14fe`](https://github.com/fisyuk/if-pdf-view/commit/87e6b3dd14fe6bb474d8cf278e0c44ea845ca54e)

**Improved: DXF Drawings.** The Layers section and Messages now show a drawing's layer and block names in its own language, in older drawings too, by the code page the drawing names; a character written as a code, such as \U+0416, shows as the character itself. A line with a true color is now shown in that color.

## 2026-12-25 03:11 · [`ec6674b1b6b5`](https://github.com/fisyuk/if-pdf-view/commit/ec6674b1b6b52f3c1a428a45a68812e2a9914951)

Under the hood only: nothing changes for the user.

## 2026-12-25 03:00 · [`6d9ccc067f4c`](https://github.com/fisyuk/if-pdf-view/commit/6d9ccc067f4c1ba8d44e4f770504ef8d3f9e174d)

**Fixed: Prepare on Open.** While a page is being prepared, the bar under Building tiles looks empty at 0 %: the part not yet done is dark and stands clearly apart from the blue of the done part.

## 2026-12-25 02:19 · [`ee28cd596537`](https://github.com/fisyuk/if-pdf-view/commit/ee28cd596537c98b8f781463c04584628dd0ecbe)

**New: Background of DXF Drawings.** In Settings, on the new DXF tab, Background sets what drawings are shown on: Black; White; or White, Light Lines Darkened. Open drawings change at once and keep their zoom, layers and measurements.

## 2026-12-25 01:35 · [`04d99613f7ee`](https://github.com/fisyuk/if-pdf-view/commit/04d99613f7ee94cf2e98220c67faa1da75a11955)

**Fixed: Side Panel and Drawers.** The edge of the side panel or of a drawer now follows the pointer while you drag it, and the panel and the document take the new width with it. Until you release the mouse button, the drag can still be canceled.

## 2026-12-25 01:26 · [`857b322d2303`](https://github.com/fisyuk/if-pdf-view/commit/857b322d2303655297e5e605018aae91ed03d036)

Under the hood only: nothing changes for the user.

## 2026-12-25 00:54 · [`a0cf408d23b9`](https://github.com/fisyuk/if-pdf-view/commit/a0cf408d23b90530527cdb276479184030b0f6bc)

**Improved: Messages.** A click on a row of Not Drawn or Repaired, or on an error or a warning about the file that has a place on a page, goes to one object and frames it, blinking; the next click on the row goes to the next one. The page moves only when the object is partly or wholly out of view, too small or too large. Frames are red for errors and objects not drawn, dashed yellow for warnings and repairs.

## 2026-12-24 23:25 · [`55e20c9832b1`](https://github.com/fisyuk/if-pdf-view/commit/55e20c9832b15b83ec23da7d4e98761c805c1a8b)

**New: DXF Drawings.** File › Open and a drop onto the window now take ASCII DXF drawings. A drawing opens at its real size on a black ground, in its own colors, with its layers in the Layers section, ready for the Tape Measure and the Size Gauge. Messages tells what is not shown, such as text and hatches.

## 2026-12-24 23:00 · [`a892a8dc85cb`](https://github.com/fisyuk/if-pdf-view/commit/a892a8dc85cba912ae94c6af0f521ebbc0d2788e)

**Improved: Tape Measure.** Both ends of the line now snap to corners, crossings and lines of the artwork, to the page's edge and to the page boxes drawn on it. A thin line catches by its middle, so crease-to-crease distances read exactly. Snap to edges in the options bar turns snapping off.

## 2026-12-24 21:39 · [`51a7fefc251a`](https://github.com/fisyuk/if-pdf-view/commit/51a7fefc251a22d341df064179935cedd7cd0482)

Under the hood only: nothing changes for the user.

## 2026-12-24 20:44 · [`af38f25ae4a6`](https://github.com/fisyuk/if-pdf-view/commit/af38f25ae4a681a1a67697b93f822f0a847b42c4)

**Improved: Not Drawn.** The color of a sign now tells how bad it is: the triangle for objects not drawn is red, the wrench for repairs yellow. At the page's corner both signs are filled; in Messages and Pages they are colored outlines.

## 2026-12-24 20:37 · [`064dff307afb`](https://github.com/fisyuk/if-pdf-view/commit/064dff307afb6227b631b2416bedafcc99cb8231)

**Fixed: Settings.** In the Russian interface, long names of settings now wrap in their column and can be read in full: the two toner methods on the Printing Methods tab and Inkspector Resolution on the View tab.

## 2026-12-24 19:48 · [`fa10cb9e27e7`](https://github.com/fisyuk/if-pdf-view/commit/fa10cb9e27e76a18ad46fbfdb6bef5a358410b8e)

**Improved: Page Boxes.** With Show boxes on the page turned on, point at a line of any box: the name and size of every box drawn appear at the bottom left, inside the outer box. The Pages drawer does not have to be open.

## 2026-12-24 19:26 · [`b0026641dfd7`](https://github.com/fisyuk/if-pdf-view/commit/b0026641dfd71ac4afb994b2295d81819739f6ca)

**Fixed: Report a Problem.** The window of Help › Report a Problem now opens with the cursor in Title, so you can type or paste at once. In every text field, the keyboard shortcuts for select all, copy, cut and paste now also work with a keyboard layout of another alphabet, such as Russian.

## 2026-12-24 19:03 · [`2ecb816335bd`](https://github.com/fisyuk/if-pdf-view/commit/2ecb816335bd87236fdeb26af3a2de2f9b4ca0de)

**Improved: Printing Methods.** The Printing Methods tab of Settings lists the kind each method gives its spot inks. Methods are added there and their kinds chosen, Semi-opaque with a percentage too, when an extension lets you; what was set before stays in force and can be undone.

## 2026-12-24 18:11 · [`957693dc0e8e`](https://github.com/fisyuk/if-pdf-view/commit/957693dc0e8e8ad993df516dce7682b1381decd1)

**Improved: ifPDF View Help.** In the Help window you can now select the text of a page or of the search results with the pointer and copy it, or select the whole page from the keyboard. A double-click takes a word, a triple-click a paragraph; copied lists keep their marks, and tabs separate the cells of a table.

## 2026-12-24 18:09 · [`7b8300467a5b`](https://github.com/fisyuk/if-pdf-view/commit/7b8300467a5b3b65dbcde4aa916c9d88cbf2102d)

Under the hood only: nothing changes for the user.

## 2026-12-24 17:04 · [`10d7093b2652`](https://github.com/fisyuk/if-pdf-view/commit/10d7093b2652bbdc7dfc6d69077c6eee4e1a5a32)

**New: Help Text Size.** The size of the text in the Help window can be changed, from 100 to 200 %, with the Larger text and Smaller text buttons at its top or with the keys of Zoom In, Zoom Out and Fit to Window, which there no longer act on the document. The size is kept.

## 2026-12-24 16:15 · [`ca065781a52e`](https://github.com/fisyuk/if-pdf-view/commit/ca065781a52e28c539ffbcdce9206f614870a42f)

**Fixed: Decimal comma in Russian.** With Russian as the interface language, numbers in panels, pop-ups, number fields and on the sight of Deeper Zoom have a decimal comma, and two coordinates are parted by a semicolon. A number field still takes a comma or a point. The tooltip of the Substrate row in Inks no longer describes the back side wrongly for clear film.

## 2026-12-24 16:05 · [`33d45bb6d152`](https://github.com/fisyuk/if-pdf-view/commit/33d45bb6d15212006261240b05384f21fba5b866)

**Improved: Timing Log.** The Timing Log window now shows how each Send from Help › Report a Problem ended, for the report and for its PDF, and why when it did not go through, with the report's number once it has one. These lines hold none of your report's words and no email address.

## 2026-12-24 15:39 · [`badb24bad1d2`](https://github.com/fisyuk/if-pdf-view/commit/badb24bad1d26e4c0931661394a6438185e0ce51)

**Improved: ifPDF View Help.** Help pages and search results are easier to read: their lines now stand further apart, with a line height of 1.5 times the text size.

## 2026-12-24 15:10 · [`e8ef7621daa3`](https://github.com/fisyuk/if-pdf-view/commit/e8ef7621daa39fd9ebae726ca273dfaf4df4ad1c)

Under the hood only: nothing changes for the user.

## 2026-12-24 15:00 · [`2a5c3656368d`](https://github.com/fisyuk/if-pdf-view/commit/2a5c3656368d3a5619da1d79682c240a2618000d)

**Improved: Simulate Flexo.** Load Curve now reads .acv files: Cyan, Magenta, Yellow and Black each print by their own curve and the common one, and the graph shows all five. Under it, choose a curve for each spot ink, or None. Highlight Break also marks an ink too weak for its own curve to print.

## 2026-12-24 13:54 · [`855709620951`](https://github.com/fisyuk/if-pdf-view/commit/85570962095115e2dceea56f5cd1f38650266380)

**Improved: Inkspector.** When you measure an area, the box now gives three totals in rows of their own: Ink area; Total ink coverage, average; and Total ink coverage, max. Ink area adds up all the inks, so a place with two inks counts twice.

## 2026-12-24 12:58 · [`590217b00252`](https://github.com/fisyuk/if-pdf-view/commit/590217b00252252ed3b9e810196e370e23a9f909)

Under the hood only: nothing changes for the user.

## 2026-12-24 12:08 · [`fa13b42b8199`](https://github.com/fisyuk/if-pdf-view/commit/fa13b42b8199e1da0bc43184839c15e81ff6d0a0)

**Improved: Russian interface and help.** The Russian texts of the program and of Help are written anew, in the terms printers use. Only the Russian changes: every command works as before.

## 2026-12-24 11:37 · [`80838f439c10`](https://github.com/fisyuk/if-pdf-view/commit/80838f439c1013eecffc9a267073226eee530710)

**Fixed: Engine notes.** In Messages, the text under Engine notes now takes the whole width of the drawer and reads well in a narrow one too, and the number of notes is no longer cut off. A note's marks and object stand over its text, and the page number is no longer repeated in each row.

## 2026-12-24 10:37 · [`1285f098f32d`](https://github.com/fisyuk/if-pdf-view/commit/1285f098f32da7832fe845ce0bab06fd1157532b)

**Fixed: Simulate Seamless Print.** The marks of Layout faults now stay on the page while you try a display color for an ink in its picker in the Inks panel.

## 2026-12-24 09:29 · [`39999f8ef484`](https://github.com/fisyuk/if-pdf-view/commit/39999f8ef484cb683d8d06058becd34ac50687a2)

**Improved: Pages.** The Pages drawer shows a small picture of every page with its number in place of the list of buttons; click a picture to go to the page. The slider beside All pages sets the size of the pictures.

## 2026-12-24 09:07 · [`63fb9237a113`](https://github.com/fisyuk/if-pdf-view/commit/63fb9237a113e233f2d8cf0d995cb498f9a0948a)

Under the hood only: nothing changes for the user.

## 2026-12-24 08:33 · [`16cb1a5b2022`](https://github.com/fisyuk/if-pdf-view/commit/16cb1a5b2022fe6d9f29b3b2e14674c1a1fc420e)

**Improved: Ink Opacity.** A spot ink that the file or the host gives an opacity of 1 to 99 % is now Semi-opaque: it covers the inks below by that much, and its picker in Inks shows the number. Tints of opaque and semi-opaque inks over a dark color look lighter, mixed as light. In Settings › View, Ink Opacity set to Simple shows inks covering fully or not at all.

## 2026-12-24 07:58 · [`94586388284f`](https://github.com/fisyuk/if-pdf-view/commit/94586388284f3134f76f9cd7e8a4015983234ee2)

**Improved: Page Number.** The page number now stands in the middle of its field on the toolbar, also while you type a new one. In a long document a short number no longer sits at the left edge of a wide field.

## 2026-12-24 07:33 · [`2ce53857e923`](https://github.com/fisyuk/if-pdf-view/commit/2ce53857e9232cfeeaed84fd5b47fd9ff9e62326)

**Fixed: ifPDF View opens on macOS older than 26.** ifPDF View needs macOS 11 or later. It asked for macOS 26 before, and macOS refused to open it on most Intel Macs, which cannot be updated that far.

## 2026-12-24 07:17 · [`d490df380708`](https://github.com/fisyuk/if-pdf-view/commit/d490df380708f243e6d50427667de6744bb2104d)

Under the hood only: nothing changes for the user.

## 2026-12-24 06:32 · [`fce57d587068`](https://github.com/fisyuk/if-pdf-view/commit/fce57d587068327a1a472018a1e59e09c39b3d21)

The first publication. What the program could do by then is in the program itself: Help › What's New.
