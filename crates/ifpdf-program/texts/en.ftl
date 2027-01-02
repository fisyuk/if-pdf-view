# The errors `ifpdf-program` raises, English: `error-<code>`.

error-text-syntax = A text table of { $source } ({ $language }) does not parse: { $reason }.
error-text-language = “{ $language }” is not a language tag.
error-text-taken = The text “{ $id }” ({ $language }) of { $second } is already brought by { $first }.
error-job-panicked = A background task failed inside: { $message }.
error-job-stopped = A background task was stopped.
error-command-id = The command id “{ $id }” of { $source } is not words of a–z and 0–9 joined by dots.
error-command-taken = The command “{ $id }” of { $second } is already registered by { $first }.
error-command-chord = The hot key { $chord } of “{ $id }” is already taken by “{ $taken }”.
error-command-schema = The { $which } of the command “{ $id }” are not described as an object (“{ $type }”).
error-keys-refused = The keys { $keys } cannot be given to “{ $row }”.
error-keys-taken = The keys { $keys } belong to “{ $taken }”.
error-keys-unknown = There is no command, set or key “{ $what }”.
error-keys-ready = A ready set of keys is not renamed, deleted or exported.
error-keys-read = { $file } cannot be read: it is not there, or View may not open it.
error-keys-large = { $file } is too large for a set of keys.
error-keys-form = { $file } is not a set of keys saved by { $app }.
error-keys-newer = { $file } was saved by a newer { $app }. Update the program to import it.

# A text typed into a field that it does not take.
error-number-range = “{ $text }” is not taken: a number from { $least } to { $most } is needed.
error-number-least = “{ $text }” is not taken: a number of { $least } or more is needed.
error-number-whole = “{ $text }” is not taken: a whole number is needed.
error-number-digits = “{ $text }” is not taken: no more digits after the point than { $decimals }.
error-number-length = “{ $text }” is not taken: a length is needed, a number alone or with its unit ({ $units }).
error-number-read = “{ $text }” is not taken: a number is needed.

# What the builder of declared content says by itself.
check-note = What this check sees
row-hidden = Hidden
row-selected = selected row
fold-expanded = expanded
fold-collapsed = collapsed
inks-keys = { $up } and { $down } move an ink. { $menu } opens its menu.
settings-about = About this setting
gauge-unit-mm = mm
gauge-unit-in = in
gauge-unit-pt = pt

# The menus, and the names of the keys.
menu-file = &File
menu-edit = &Edit
menu-view = &View
menu-document = &Document
menu-tools = &Tools
menu-window = &Window
menu-help = &Help
menu-about = About { $app }
menu-quit = Quit { $app }
menu-exit = Exit
keys-my-set = My Set
keys-standard = Standard
# The name of a command's row with one more hot key of it: "Previous View, second keys".
keys-more = { $name }, { $slot ->
        [second] second keys
       *[other] keys { $slot }
    }
keys-refused-stop = Esc stops drawing and ends whatever is going on.
keys-refused-minimize = macOS minimizes a window with these keys.
keys-refused-windows = View and the system work the windows with this key.
keys-refused-alt = This key shows the Deeper Zoom, opens the menus and types characters.
keys-refused-editing = These keys edit text in fields.
keys-refused-system = These keys belong to the system.
keys-refused-typing = On many keyboards Ctrl+Alt types characters.
keys-refused-unknown = View does not know this key.

# The two settings every program has.
settings-log = Timing Log:
settings-language = Interface Language:
command-log-keep = Keep Timing Logs of Files
    .description = Keep a timing log of each opened file in the application's folder, for a report of a problem. It holds times and numbers: no names, paths or text of the files.
