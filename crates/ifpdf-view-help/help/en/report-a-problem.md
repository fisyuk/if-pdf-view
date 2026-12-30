---
covers: cmd:help.report
related: settings, installing
words: report, bug, bug report, feature request, wish, question, feedback, support, contact, send, attach PDF, snapshot, screenshot, pictures, paste a picture, clipboard, program log, crash, zip, upload, privacy, report number, status, quit, log out, shut down, unsent report, lost report, proxy, certificate
---
# Report a Problem

Send a bug, a wish for a feature or a question from View, with a snapshot of the window and, if you choose, your PDF.

## How to use

1. Choose {cmd:help.report} in the document window the report is about. The window opens with the cursor in **Title**.
2. Pick the **Type**: **Bug**, **Feature** or **Question**.
3. Fill in the **Title** and the **Description**.
4. Look at the **Snapshot of the window**. **Retake** takes it again; clear the box to leave it out.
5. To send the file of the window too, tick **Include the PDF**.
6. To add your own pictures from files, use {cmd:report.picture}. **Remove** takes one away.
7. To add a picture you have copied, such as a screenshot, press your system's paste keys or use {cmd:report.paste}.
8. Read the terms above the buttons, then press {cmd:report.send}.
9. Note the number of the report. Follow it by the link under **Its status**, or keep it with **Copy Link**.

## Saving a zip instead

1. Press {cmd:report.save} and choose where to save the file.
2. Upload it on the page that the window then links to.
3. A zip never holds your PDF. If you ticked **Include the PDF** and may share the file, add it on that page yourself.

## Pictures from the clipboard

- The paste keys take a picture wherever the cursor is in the report window. **Paste** in the right-click menu of a text field does it too, and on macOS **Edit** › **Paste** while the cursor is in a text field.
- When the clipboard holds a text, the paste keys put it into the field, even if a picture is there as well: {cmd:report.paste} takes the picture.
- A copied file is not pasted as a picture: add it with {cmd:report.picture}. On macOS and Linux, the paste keys may put the path of the file into the field.
- When {cmd:report.paste} adds no picture, the window says why at its bottom.
- On Linux, pictures are pasted in a Wayland session only.

## The PDF

- **Include the PDF** is off until you tick it. Only you and the people who sort reports see the file.
- It cannot be ticked when no file is open, when the file was not opened from a disk, or when it is over 2 GB.
- It turns off again when the report moves to another window or another document.
- The PDF goes in parts after the report. {cmd:report.stop} ends this for good: the report stays without the PDF.
- If the sending of the PDF breaks off on its own, **Resume** sends the rest and **Cancel** gives the file up. The report itself has arrived, so there is no zip to save.

## Good to know

- Every report also holds View's version, your system, the zoom and size of the window, the timing log since View started and the program log with its lines from earlier launches, without the path of your home folder or your user name. The program log records View's starts, ends and faults, so it shows what happened before a crash. The window links to the page **How reports are kept**.
- With a file open in the window, the report also holds the file's size, its numbers of pages, inks and layers, and a number made from its contents, by which the same file can be recognized.
- The timing log since View started also names, for each file opened in the window, its size, its number of pages and the number made from its contents; if the window the report is about has been closed, it names them for every file opened in any window.
- While {cmd:log.keep} is on, the timing log of this file from earlier launches goes too or, with no file open, the timing log that belongs to no file.
- View sends a report through the proxy your system is set to use, and also trusts the certificates your system trusts, such as your company's own. It does not ask for a proxy's name and password. When the proxy or a certificate stops the report itself, the window says so: save a zip and upload it in your browser.
- {cmd:report.send} needs a title, of up to 200 characters, and a description, of up to 20,000.
- A report takes up to 5 pictures, PNG or JPEG, each up to 10 MB. A saved zip is at most 20 MB: remove a picture or the snapshot if View says it is larger.
- {cmd:report.stop} stops a sending. When the report has already gone out, View waits for the answer and shows its number.
- If no number comes back, press {cmd:report.send} again without changing anything: the report is not stored twice.
- **Resume** is not there once the service has refused the PDF or the time for sending it is over.
- The fields are cleared for the next report once this one is sent and its PDF, if you added it, has arrived, was refused or was given up; the number and link stay in view. If you pressed {cmd:report.stop} and the report had already gone out, your words stay.
- The snapshot is of the document the report is about. When another tab is shown in its window, View switches to that document to take it. If the document is closed, or its page is not drawn within 30 seconds, the old snapshot stays and the report window says so.
- While the report has no title, description or pictures, each {cmd:help.report} takes a new snapshot. After that the snapshot stays while the same window shows the same document; **Retake** replaces it.
- What you typed stays while View runs, also when you close the report window. It is not kept for the next launch.
- When you quit View or close the last document window, View asks first if the report you typed is neither sent nor saved, or if a report or its PDF is not fully sent yet. **Cancel** brings the report back. If you quit all the same, what you typed is lost and the sending stops: the report may not arrive, or stays without its PDF, and the next launch does not go on with it.
- If a zip is still being saved when you quit, View waits for it, and asks only if that takes more than two seconds.
- On Windows and Linux, logging out or shutting down the computer ends View without this question: send or save the report first.
- The reports of timing that the **Help** menu saves as a file are a different thing: see {page:settings}.
