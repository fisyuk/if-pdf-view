---
covers: panel:view.comments, cmd:comments.show, cmd:comments.from, cmd:comments.on.page, cmd:comments.list
related: messages, total-ink-coverage, substrate
words: comments, annotations, markup, proof corrections, remarks, notes, sticky note, highlight, strikethrough, stamp, replies, FDF, XFDF, review file, review status, accepted, rejected, printing comments
---
# Comments

The {panel:view.comments} drawer lists the comments in a PDF and in an FDF or XFDF file beside it, and View shows them on the page with their numbers.

{scene:comments}

## How to use

1. If a review came as an FDF or XFDF file, put it in the folder of the PDF under the same name, for example box.pdf and box.xfdf.
2. Open {panel:view.comments} (1) from the left edge. While View reads the file, the drawer says **Reading comments…**.
3. Read the lines over the list: how many comments of the PDF are set to print, and whether some could not be read.
4. Click a comment or its text: the page shows its place with a frame round it (2), and its replies open under it.
5. Double-click a comment to bring it nearer: a single click never zooms in.
6. To go through the comments one by one, choose {menu:comments.show}; after the last comes the first.
7. To hide the comments, their numbers and the frame, clear **Comments on the Page** (3) in the drawer, or choose {menu:comments.on.page}.

## Settings

| Setting | What it does | Values |
|---|---|---|
| Comments on the Page | Shows the comments on the page, their numbers and the frame round the chosen one. View keeps the choice. | on, off; on at first |

## Good to know

- Each comment has its number, author, text, date, the last status given and by whom, and the number of its replies. In a document of several pages it also has its page. The date and time are those of its writer's time zone; a date written in another form than a PDF date is shown as the file has it.
- View looks for the files with the PDF's name and the extension .xfdf or .fdf, and reads both if both are there, XFDF first. A file under another name is not read.
- The comments of such a file follow the PDF's own under a line with **From the file beside it:** and the file's name, numbered on. Where that line is not among the comments shown, a button with the same words over the list leads to it.
- Their shapes are not drawn: the page shows their numbers and the frame round the chosen one. Nothing of the file is printed.
- A comment that is already listed, from the PDF or from the file above, is not listed twice, and a line says how many. It is listed again, with its replies, when the file has a new reply or status for it, or another place, text or attached file. So is a comment that carries no identifier in the file: View cannot tell that it is the same one.
- A comment in the file that answers one of the PDF says **Reply to comment** and its number. A status the file gives to a comment of the PDF is a line under the file's name, **Status of comment** with its number; at most 50 such lines show, and the rest are counted.
- The lines under the file's name also say when the file was made for another saved version of the PDF or for another PDF, when comments are on pages the PDF does not have, and when the file is damaged or cannot be read, such as an encrypted one or one larger than 32 MiB.
- When the file is saved anew or removed, the list follows within a few seconds, without the strip over the page. {menu:file.reload} reads it at once.
- With the Flatpak package, a PDF handed over alone by the system's file dialog comes without the files beside it, and the drawer cannot say so.
- Comments are notes, text boxes, lines and shapes, highlights and other text marks, stamps, pencil drawings, attachments, sounds and redaction marks. Links, form fields, printer's marks and watermarks are not: those set to print stay part of the page. Hidden comments are not listed.
- A comment shows on the page whether it is set to print or not. Replies are not drawn there, nor is a comment that the file marks as not to be shown on screen. Where View cannot draw a comment, its number still shows where it is.
- Comments are no part of the artwork: they are not in the plates, in ink readings such as {check:view.coverage}, in the Quality Control checks, among the objects of the page or in the file information. A spot color that only a stamp uses is not among the inks.
- A RIP that prints annotations prints the PDF's comments that are set to print. The drawer says how many there are.
- Switching an ink off or a simulation changes the artwork under the comments, not the comments themselves, so their look is then approximate. For example, a highlight over a solid of its own color goes with that ink, and an opaque comment with all the inks of the artwork under it changes with them.
- On a colored substrate, a comment over bare substrate takes its tint, while an opaque comment over ink keeps its own color. An opaque white comment is then seen only over the artwork.
- The comments themselves do not show while {cmd:repeat.on} or {cmd:view.wireframe} is on.
- In the loupe of {cmd:tool.deeper}, comments are enlarged from what the view shows, so they look softer than the artwork.
- When the comments of a page cannot be drawn, the drawer says why over the list, and the page shows the artwork with the numbers.
- A comment without text shows its kind, such as **Highlight**. Attached files are not opened and sounds are not played.
- The status line says **Comments:** and their number, those of the files beside the PDF included, or **Comments: not read**. It says nothing where there are no comments.
- The list shows 50 comments at a time; the button **… and N more** above or below them shows the next ones. A comment shows its first 300 characters until you choose it.
- The chosen comment shows up to 10,000 characters, with its replies, and up to 50 replies.
- Of a PDF, FDF or XFDF file with very many comments, only the first ones are listed, at most 5,000 of each; the drawer then says so, and the number in the status line ends in "+".
- What could not be read is said over the list, by its number or its pages; it is never shown as a file without comments.
- View only reads comments: it does not add, change or delete them.
