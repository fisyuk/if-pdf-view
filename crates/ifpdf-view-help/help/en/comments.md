---
covers: panel:view.comments, cmd:comments.show, cmd:comments.from, cmd:comments.numbers, cmd:comments.list
related: messages, total-ink-coverage
words: comments, annotations, markup, proof corrections, remarks, notes, sticky note, highlight, strikethrough, stamp, replies, review status, accepted, rejected, printing comments
---
# Comments

The {panel:view.comments} drawer lists the comments in a PDF and numbers them on the page.

## How to use

1. Open {panel:view.comments} from the left edge. While View reads the file, the drawer says **Reading comments…**.
2. Read the lines over the list: how many comments are set to print, and whether some could not be read.
3. Click a comment or its text: the page shows its place with a frame round it, and its replies open under it.
4. To go through the comments one by one, choose {menu:comments.show}; after the last comes the first.
5. To hide the numbers and the frame, clear **Numbers on the Page** in the drawer, or choose {menu:comments.numbers}.

## Settings

| Setting | What it does | Values |
|---|---|---|
| Numbers on the Page | Shows the numbers of the comments on the page and the frame round the chosen one. View keeps the choice. | on, off; on at first |

## Good to know

- Each comment has its number, author, text, date, the last status given and by whom, and the number of its replies. In a document of several pages it also has its page. The date and time are those of its writer's time zone.
- Comments are notes, text boxes, lines and shapes, highlights and other text marks, stamps, pencil drawings, attachments, sounds and redaction marks. Links, form fields, printer's marks and watermarks are not. Hidden comments are not listed.
- A comment set to print is drawn with the page: it is in the plates and counts as ink, as in {check:view.coverage}. A comment not set to print is not drawn on the page; its number shows where it is.
- A comment without text shows its kind, such as **Highlight**. Attached files are not opened and sounds are not played.
- The status line says **Comments:** and their number, or **Comments: not read**. It says nothing for a file without comments.
- The list shows 50 comments at a time; the button **… and N more** above or below them shows the next ones. A comment shows its first 300 characters until you choose it.
- The chosen comment shows up to 10,000 characters, with its replies, and up to 50 replies.
- Of a file with very many comments, only the first ones are listed, at most 5,000; the drawer then says so, and the number in the status line ends in "+".
- What could not be read is said over the list, by its number or its pages; it is never shown as a file without comments.
- View only reads comments: it does not add, change or delete them, and it does not read comments kept in a separate file, such as FDF or XFDF.
