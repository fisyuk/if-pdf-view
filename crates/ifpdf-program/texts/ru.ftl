# The errors `ifpdf-program` raises, Russian: `error-<code>`.

error-text-syntax = Ошибка в файле текстов из { $source } ({ $language }): { $reason }.
error-text-language = Неизвестный код языка: «{ $language }».
error-text-taken = Текст «{ $id }» ({ $language }) из { $second } уже есть в { $first }.
error-job-panicked = Внутренняя ошибка фоновой задачи: { $message }.
error-job-stopped = Фоновая задача остановлена.
error-command-id = Недопустимое имя команды «{ $id }» из { $source }: нужны слова из a–z и 0–9 через точку.
error-command-taken = Команда «{ $id }» из { $second } уже есть в { $first }.
error-command-chord = Сочетание клавиш { $chord } команды «{ $id }» уже занято командой «{ $taken }».
error-command-schema = Неверное описание команды «{ $id }»: { $which } должны быть объектом, а не «{ $type }».
error-keys-refused = Клавиши { $keys } нельзя назначить для «{ $row }».
error-keys-taken = Клавиши { $keys } уже заняты: «{ $taken }».
error-keys-unknown = Нет такой команды, набора или клавиши: «{ $what }».
error-keys-ready = Готовый набор клавиш нельзя переименовать, удалить или экспортировать.
error-keys-read = Не удалось прочитать { $file }: файла нет, или у View нет к нему доступа.
error-keys-large = Файл { $file } слишком велик для набора клавиш.
error-keys-form = { $file } — не набор клавиш, сохранённый в { $app }.
error-keys-newer = Файл { $file } сохранён более новой версией { $app }. Обновите программу, чтобы его импортировать.

# A text typed into a field that it does not take.
error-number-range = «{ $text }» не принято: нужно число от { $least } до { $most }.
error-number-least = «{ $text }» не принято: нужно число не меньше { $least }.
error-number-whole = «{ $text }» не принято: нужно целое число.
error-number-digits = «{ $text }» не принято: знаков после запятой — не больше { $decimals }.
error-number-length = «{ $text }» не принято: нужна длина, число само или с единицей ({ $units }).
error-number-read = «{ $text }» не принято: нужно число.

# What the builder of declared content says by itself.
check-note = Как работает эта проверка
row-hidden = Скрыто
row-selected = выбранная строка
fold-expanded = развёрнуто
fold-collapsed = свёрнуто
inks-keys = { $up } и { $down } передвигают краску. { $menu } открывает её меню.
settings-about = Пояснение к настройке
gauge-unit-mm = мм
gauge-unit-in = дюйм
gauge-unit-pt = пт

# The menus, and the names of the keys.
menu-file = &Файл
menu-edit = &Правка
menu-view = &Вид
menu-document = &Документ
menu-tools = &Инструменты
menu-window = &Окно
menu-help = &Справка
menu-about = О программе { $app }
menu-quit = Завершить { $app }
menu-exit = Выход
keys-my-set = Мой набор
keys-standard = Стандартный
# The name of a command's row with one more hot key of it: "Previous View, second keys".
keys-more = { $name }, { $slot ->
        [second] вторые клавиши
       *[other] клавиши { $slot }
    }
keys-refused-stop = Esc останавливает отрисовку и прерывает любое начатое действие.
keys-refused-minimize = Этими клавишами macOS сворачивает окно.
keys-refused-windows = Этой клавишей управляют окнами View и система.
keys-refused-alt = Эта клавиша показывает лупу под курсором, открывает меню и вводит символы.
keys-refused-editing = Этими клавишами правят текст в полях.
keys-refused-system = Эти клавиши занимает система.
keys-refused-typing = На многих клавиатурах Ctrl+Alt вводит символы.
keys-refused-unknown = View не знает такой клавиши.

# The two settings every program has.
settings-log = Журнал отрисовки:
settings-language = Язык интерфейса:
command-log-keep = Вести журналы отрисовки файлов
    .description = Вести в папке программы журнал отрисовки для каждого открытого файла: он нужен для отчёта о проблеме. В журнале только время и числа, без имён файлов, путей и текста.
