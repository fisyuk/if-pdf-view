# A key set's file

Settings › Controls › Export… of ifPDF View writes one set of keyboard shortcuts to a file, and Import… reads one. One file serves macOS, Windows and Linux and any keyboard layout. It is JSON in UTF-8 with the extension `.json`.

```json
{
  "format": "ifpdf-view-keys",
  "version": 1,
  "name": "My Set",
  "keys": [
    { "tool": "view.hand", "keys": "H" },
    { "command": "view.turn.clockwise", "keys": "Primary+Shift+K" },
    { "command": "ink.alone", "settings": { "place": 3 }, "keys": "F3" },
    { "command": "view.place.previous", "slot": 2, "keys": "" }
  ]
}
```

## Fields

- `format`: always `ifpdf-view-keys`.
- `version`: a whole number from 1, now 1.
- `name`: the set's name. A reader takes out control characters and those that turn the direction of text, makes runs of space one, and keeps at most 64 characters. Without a name the set gets one from the program.
- `keys`: the list of entries, the differences from the program's own keys, the set Standard. A row that is not listed keeps its Standard keys.

An entry names one row of the list in Settings › Controls, and its keys:

- `command`: a command's id. With it may stand `settings`, an object, for a row that runs the command with settings, and `slot`, a whole number, which tells the rows of one command with the same settings apart; left out, it is 1.
- or `tool`: a tool's id, with it `slot`, as a command's, where the row holds further keys of the tool;
- or `check`: a quality control tool's id;
- `keys`: a chord, or an empty text for a row without keys.

Some rows hold further keys of a command or a tool that has none there in the set Standard: they are listed only while the set has an entry for them, one with an empty `keys` too.

A chord is its modifiers (`Primary`, ⌘ on macOS and Ctrl elsewhere; `Control`, `Alt`, `Shift`) and one key, joined by `+`; the key is named by its place on the US layout, whatever it types on the keyboard in use, by the names of `Key` in `keys.rs`.

## Bounds

- A file of more than 256 KiB, or of more than 1000 entries, is refused.
- An entry whose JSON is over 1 KiB, or that does not read as above, is dropped; the rest of the set is read.
- Of a row given twice the last entry counts. Of two rows with one chord the later one has it.

## What a reader does not know

- Fields it does not know, of the file and of an entry, are passed over and not kept.
- An entry of a row the program does not have, or whose keys the system does not allow, has no effect. It stays in the set and is written again by an export. An entry never runs anything but a row of the program's own list.
- A mark of byte order at the start is passed over.
- A file whose `version` is above the reader's is refused, before anything else in it is judged. The version rises only when an older reader would misread the file; a new field alone does not raise it.
