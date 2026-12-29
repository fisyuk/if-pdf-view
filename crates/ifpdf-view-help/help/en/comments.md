---
covers: panel:view.comments, cmd:comments.show, cmd:comments.from, cmd:comments.on.page, cmd:comments.list
related: messages, total-ink-coverage, substrate
words: comments, annotations, markup, proof corrections, remarks, notes, sticky note, highlight, strikethrough, stamp, replies, review status, accepted, rejected, printing comments
---
# Comments

The {panel:view.comments} drawer lists the comments in a PDF, and View shows them on the page with their numbers.

{scene:comments}

## How to use

1. Open {panel:view.comments} (1) from the left edge. While View reads the file, the drawer says **Reading comments…**.
2. Read the lines over the list: how many comments are set to print, and whether some could not be read.
3. Click a comment or its text: the page shows its place with a frame round it (2), and its replies open under it.
4. Double-click a comment to bring it nearer: a single click never zooms in.
5. To go through the comments one by one, choose {menu:comments.show}; after the last comes the first.
6. To hide the comments, their numbers and the frame, clear **Comments on the Page** (3) in the drawer, or choose {menu:comments.on.page}.

## Settings

| Setting | What it does | Values |
|---|---|---|
| Comments on the Page | Shows the comments on the page, their numbers and the frame round the chosen one. View keeps the choice. | on, off; on at first |

## Good to know

- Each comment has its number, author, text, date, the last status given and by whom, and the number of its replies. In a document of several pages it also has its page. The date and time are those of its writer's time zone.
- Comments are notes, text boxes, lines and shapes, highlights and other text marks, stamps, pencil drawings, attachments, sounds and redaction marks. Links, form fields, printer's marks and watermarks are not: those set to print stay part of the page. Hidden comments are not listed.
- A comment shows on the page whether it is set to print or not. Replies are not drawn there, nor is a comment that the file marks as not to be shown on screen. Where View cannot draw a comment, its number still shows where it is.
- Comments are no part of the artwork: they are not in the plates, in ink readings such as {check:view.coverage}, in the Quality Control checks, among the objects of the page or in the file information. A spot color that only a stamp uses is not among the inks.
- A RIP that prints annotations prints the comments that are set to print. The drawer says how many there are.
- Switching an ink off or a simulation changes the artwork under the comments, not the comments themselves, so their look is then approximate. For example, a highlight over a solid of its own color goes with that ink, and an opaque comment with all the inks of the artwork under it changes with them.
- On a colored substrate, a comment over bare substrate takes its tint, while an opaque comment over ink keeps its own color. An opaque white comment is then seen only over the artwork.
- The comments themselves do not show while {cmd:repeat.on} or {cmd:view.wireframe} is on.
- In the loupe of {cmd:tool.deeper}, comments are enlarged from what the view shows, so they look softer than the artwork.
- When the comments of a page cannot be drawn, the drawer says why over the list, and the page shows the artwork with the numbers.
- A comment without text shows its kind, such as **Highlight**. Attached files are not opened and sounds are not played.
- The status line says **Comments:** and their number, or **Comments: not read**. It says nothing for a file without comments.
- The list shows 50 comments at a time; the button **… and N more** above or below them shows the next ones. A comment shows its first 300 characters until you choose it.
- The chosen comment shows up to 10,000 characters, with its replies, and up to 50 replies.
- Of a file with very many comments, only the first ones are listed, at most 5,000; the drawer then says so, and the number in the status line ends in "+".
- What could not be read is said over the list, by its number or its pages; it is never shown as a file without comments.
- View only reads comments: it does not add, change or delete them, and it does not read comments kept in a separate file, such as FDF or XFDF.
