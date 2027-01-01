# Texts of ifPDF View, Russian. Commands: `command-<id>` (title) with `.description`;
# errors: `error-<code>`.

command-app-quit = Выйти
    .description = Закрыть все окна и завершить работу программы.
command-window-minimize = Свернуть
    .description = Свернуть это окно.
command-window-new = Новое окно
    .description = Открыть ещё одно окно программы.
command-window-arrange-side = Расположить окна рядом
    .description = Разместить окна документов рядом на одном экране, чтобы вместе они заняли его целиком. Свёрнутые окна остаются свёрнутыми, пока на экране есть хотя бы два других.
command-window-arrange-stacked = Расположить окна друг над другом
    .description = Разместить окна документов друг над другом на одном экране, чтобы вместе они заняли его целиком. Свёрнутые окна остаются свёрнутыми, пока на экране есть хотя бы два других.
command-window-close = Закрыть вкладку или окно
    .description = Закрыть этот документ. С последним документом закроется и окно.
command-window-close-all = Закрыть окно со всеми вкладками
    .description = Закрыть окно и все документы в нём.
command-window-tab-new = Новая вкладка
    .description = Открыть пустую вкладку рядом с этим документом или перейти к той, что уже есть в окне.
command-window-tab-next = Следующая вкладка
    .description = Показать следующий документ этого окна.
command-window-tab-previous = Предыдущая вкладка
    .description = Показать предыдущий документ этого окна.
command-window-tab-swap = Сменить файл
    .description = Показать второй из двух файлов в связанных вкладках на том же месте. Если держать клавишу, он виден, пока она нажата.
command-window-tab-blink = Мигать файлами
    .description = Показывать два файла в связанных вкладках по очереди на том же месте.
command-window-tab-differences = Отличия
    .description = Отметить на отдельной вкладке места, где отличаются два файла в связанных вкладках.
command-differences-fading = Приглушение рисунка на вкладке «Отличия»
    .description = Задать в процентах, насколько приглушить рисунок вокруг отметок: 0 — без приглушения, 100 — белый фон.
command-differences-on-files = Отличия на вкладках файлов
    .description = Отмечать отличия и на вкладках самих файлов.
command-window-panes = Файлы рядом
    .description = Показать в окне одну, две или три вкладки сразу.
command-window-pane-close = Убрать поле
    .description = Убрать файл из полей окна. Вкладка останется открытой.
command-window-tab-move = Переместить вкладку
    .description = Открыть этот документ в отдельном окне, перенести в другое окно или на другое место среди вкладок.
command-window-tab-close-others = Закрыть остальные вкладки
    .description = Закрыть все остальные документы этого окна.
command-window-merge = Собрать все окна в одно
    .description = Перенести документы из всех окон в это, каждый в свою вкладку.
command-window-front = Окно — на передний план
    .description = Вывести открытое окно на передний план, в том числе свёрнутое.
command-help-about = О программе
    .description = Показать версию программы, номер сборки и сведения о системе.
command-help-show = Справка { $app }
    .description = Открыть справку по тому, с чем вы сейчас работаете, или указанную страницу справки.
command-help-news = Что нового
    .description = Открыть в справке список изменений по сборкам.
command-help-shortcuts = Горячие клавиши
    .description = Открыть в справке список горячих клавиш, разложенный по меню.
command-help-site = Справка на сайте
    .description = Открыть в браузере справку на сайте: начальную страницу или выбранную.
command-help-licenses = Лицензии сторонних компонентов
    .description = Открыть список библиотек, шрифтов и данных, из которых собрана программа, и их лицензий.

command-file-open = Открыть…
    .description = Открыть с диска PDF или другой файл, который читает View: в новой вкладке, в этом окне или в новом, как задано в настройках на вкладке «Вид».
command-file-recent-clear = Очистить меню
    .description = Очистить список недавних файлов в меню «Файл › Открыть недавние».
menu-open-recent = Открыть недавние
command-file-reload = Обновить
    .description = Заново прочитать файл документа и показать то, что в нём сейчас, на том же месте. Нужно, если файл сохранила другая программа.
changed-on-disk = Файл изменился на диске
changed-failed = Новая версия не открывается: { $reason }
changed-close = Закрыть сообщение
command-view-page-previous = Предыдущая страница
    .description = Перейти к предыдущей странице.
command-view-page-next = Следующая страница
    .description = Перейти к следующей странице.
command-view-page-first = Первая страница
    .description = Перейти к первой странице.
command-view-page-last = Последняя страница
    .description = Перейти к последней странице.
command-view-zoom-fit = По размеру окна
    .description = Уместить в окне всю страницу.
command-view-zoom-natural = Реальный размер
    .description = Показать страницу на этом экране в реальном размере. Размер экрана задаётся в настройках: «{ settings-tab-view }» › «{ command-app-display-size }».
command-view-zoom-pixels = Пиксель в пиксель
    .description = Показать страницу так, чтобы 1/72 дюйма страницы занимала один пиксель экрана.
command-view-zoom-in = Увеличить
    .description = Увеличить изображение в заданное число раз; центр окна остаётся на месте.
command-view-zoom-out = Уменьшить
    .description = Уменьшить изображение в заданное число раз; центр окна остаётся на месте.
command-view-zoom-set = Задать масштаб
    .description = Показать страницу в заданном масштабе, в процентах от реального размера.
command-view-zoom-rect = Увеличить область
    .description = Увеличить указанную область так, чтобы она заняла всё окно.
command-view-zoom-place = Увеличить место
    .description = Показать место страницы крупно в середине окна, а при повторе — вернуть прежний масштаб.
command-view-place-previous = Предыдущий вид
    .description = Вернуться туда, где вы были до этого: к той же странице, масштабу, положению и повороту.
command-view-place-next = Следующий вид
    .description = Перейти обратно к виду, с которого вы вернулись.
command-view-pan = Сдвинуть страницу
    .description = Сдвинуть страницу в окне на заданное расстояние.
command-view-turn-clockwise = Повернуть по часовой стрелке
    .description = Повернуть страницу на экране на 90° по часовой стрелке. Сам документ не меняется.
command-view-turn-counterclockwise = Повернуть против часовой стрелки
    .description = Повернуть страницу на экране на 90° против часовой стрелки. Сам документ не меняется.
command-view-mirror = Зеркально
    .description = Показать страницу в зеркальном отражении слева направо.
command-view-back = Оборотная сторона
    .description = Показать изображение с оборотной стороны материала, как сквозь прозрачную плёнку: в отражении слева направо.
command-view-link = Связать с окном
    .description = Связать это окно с другим, чтобы сдвиг, масштаб, поворот, страница и показанные краски менялись в них вместе, или убрать другое окно из связанных.
command-view-unlink = Отменить связь окна
    .description = Убрать это окно из связанных.
command-view-link-alone = Двигать связанное окно отдельно
    .description = Двигать это окно и менять в нём краски отдельно от остальных связанных. Повторная команда снова связывает окна так, как страницы стоят в эту минуту.
command-view-orientation-reset = Сбросить поворот и отражение
    .description = Показать страницу без поворота и отражения, с лицевой стороны.
command-view-draw-stop = Остановить отрисовку
    .description = Прервать отрисовку страницы, открытие файла и считывание штрихкодов. Отрисовка возобновится, как только изменится масштаб, страница или положение.

command-tool-pick = Выбрать инструмент
    .description = Сделать инструмент текущим в этом окне.
command-tool-deeper = Лупа под курсором
    .description = Показывать место под курсором в лупе всё время, пока выбран инструмент.
command-view-page-go = Перейти к странице
    .description = Перейти к странице с заданным номером; нумерация с 1.
command-window-toolbar = Панель инструментов
    .description = Показать или скрыть панель инструментов.
command-window-comparison-bar = Панель сравнения
    .description = Показать или скрыть панель двух связанных файлов: «Сменить файл», «Мигать файлами» и скорость.
command-window-side = Боковая панель
    .description = Показать или скрыть боковую панель.
command-panel-show = Показать панель
    .description = Показать панель, где бы она ни стояла, или закрыть её. Выдвижная панель открывается, раздел боковой панели открывается и разворачивается.
command-window-drawer = Выдвижная панель
    .description = Открыть или закрыть выдвижную панель; одновременно открыта только одна.
command-window-drawer-shown = Показывать выдвижную панель при этом расположении
    .description = Оставить кнопку выдвижной панели при этом расположении панелей или убрать её; убранная панель закрывается.
command-window-section = Раздел
    .description = Показать или скрыть раздел боковой панели.
command-window-section-fold = Свернуть раздел
    .description = Свернуть раздел боковой панели до заголовка или развернуть его.
command-window-section-move = Переместить раздел
    .description = Переместить раздел боковой панели вверх или вниз на заданное число мест.
command-window-width = Ширина панели
    .description = Задать ширину выдвижной или боковой панели.
command-view-boxes = Рамки страницы
    .description = Показать поверх страницы её рамки (TrimBox, BleedBox и другие), каждую своим цветом.
command-view-media = Показывать MediaBox целиком
    .description = Показать весь MediaBox страницы: с вылетами и метками за пределами CropBox.
command-view-preview = Вид печати
    .description = Показать страницу такой, какой она печатается: со всеми заливками, изображениями и текстом.
command-view-wireframe = Каркас
    .description = Показать только контуры объектов страницы на белом фоне.
command-wireframe-images = Рамки изображений в каркасе
    .description = Показывать в каркасе рамку с крестом на месте каждого растрового изображения, во всех окнах.
command-view-units = Единицы измерения
    .description = Показывать размеры в миллиметрах, дюймах или пунктах, во всех окнах.
command-view-thumbnails-size = Размер миниатюр
    .description = Задать размер миниатюр на панели «Страницы», во всех окнах.
command-help-text-size = Размер текста справки
    .description = Задать размер текста в окне справки, от 100 до 200 %.
command-view-info-whole = Показать список целиком
    .description = Показать длинный список в сведениях о файле полностью, пока документ открыт в этом окне.
command-ink-visible = Показать краску
    .description = Показать или скрыть краску на экране. Остальные краски остаются как есть.
command-ink-alone = Показать только эту краску
    .description = Оставить на экране одну краску, заданную именем или номером в списке. Повтор команды с той же краской возвращает прежний набор красок.
command-ink-alone-next = Следующая краска
    .description = Показать только следующую по списку краску страницы; после последней вернуть прежний набор красок.
command-ink-alone-previous = Предыдущая краска
    .description = Показать только предыдущую по списку краску страницы; перед первой вернуть прежний набор красок.
command-ink-all = Все краски
    .description = Снова показать на экране все краски документа.
command-ink-black = Одну краску показывать чёрным
    .description = Когда на экране осталась одна краска, показывать её оттенками серого, как фотоформу: чем больше краски, тем темнее. Если показаны две краски или больше, параметр не действует.
command-ink-color-rgb = Цвет краски на экране (RGB)
    .description = Показывать краску на экране заданным цветом sRGB. Прежний цвет возвращает команда «{ command-ink-color-reset }». Сам документ не меняется.
command-ink-color-lab = Цвет краски на экране (Lab)
    .description = Показывать краску на экране заданным цветом Lab (D50). Прежний цвет возвращает команда «{ command-ink-color-reset }». Сам документ не меняется.
command-ink-color-reset = Вернуть цвет краски
    .description = Снова показывать краску её собственным цветом.
command-ink-kind = Вид краски
    .description = Показывать краску как обычную, кроющую (закрывает краски, напечатанные раньше), полукроющую (закрывает их на столько процентов, сколько задали вы либо задано в файле, для способа печати или программой, из которой открыт документ), техническую (не печатается, показана поверх всех красок) или лак (показан поверх всех красок полупрозрачным). Сам документ не меняется.
command-ink-method = Способ печати
    .description = Задать для показа на экране, каким способом печатается краска. Сам документ не меняется.
command-ink-opacity = Задать укрывистость краски
    .description = Задать, на сколько процентов краска закрывает напечатанные раньше, от 1 до 99. Сам документ не меняется.
command-method-opacity = Задать укрывистость способа печати
    .description = Задать, на сколько процентов смесевые краски этого способа печати закрывают напечатанные раньше, от 1 до 99. Сам документ не меняется.
command-ink-order-move = Изменить место в порядке наложения
    .description = Переставить краску на другое место в порядке наложения красок, показанном на экране. Сам документ не меняется.
command-meter-point = Замерить точку
    .description = Узнать процент каждой краски в точке страницы по цветоделению: только в ней или в дополнение к уже замеренным точкам. Сам документ не меняется.
command-meter-live = Замер под курсором
    .description = Показывать проценты красок в точке по изображению на экране, пока нажата кнопка мыши; замер не сохраняется.
command-meter-mode = Точки или область
    .description = Выбрать, что замеряет Инкспектор: отдельные точки или область.
command-meter-area = Замерить область
    .description = Узнать средний процент каждой краски и наибольшую сумму красок в прямоугольной области страницы по цветоделению. Сам документ не меняется.
command-meter-clear = Сбросить замер
    .description = Убрать замеренные точки или область.
command-meter-ppi = Разрешение замера
    .description = Задать разрешение в пикселях на дюйм, с которым замеряются точки и области.
command-meter-limit = Лимит суммы красок
    .description = Задать сумму красок в процентах; места, где она больше, будут отмечены.
command-check-pick = Включить проверку
    .description = Включить проверку из раздела «Контроль качества»; включённая раньше выключается.
command-check-dot = Минимальная точка
    .description = Задать в процентах минимальную точку, которая воспроизводится в печати; «{ check-view-break }» отмечает всё, что меньше.
command-break-color = Цвет отметок обрыва в светах
    .description = Выбрать цвет, которым «{ check-view-break }» отмечает слишком мелкую точку.
command-break-fading = Приглушение макета при проверке обрыва в светах
    .description = Задать в процентах, насколько приглушить макет вокруг отметок: 0 — без приглушения, 100 — белый фон.
command-coverage-measured = Сумма красок с разрешением Инкспектора
    .description = Проверять всю страницу с разрешением Инкспектора, а не с разрешением экрана.
command-coverage-color = Цвет отметок суммы красок
    .description = Выбрать цвет, которым «{ check-view-coverage }» отмечает места, где лимит превышен.
command-coverage-fading = Приглушение макета при проверке суммы красок
    .description = Задать в процентах, насколько приглушить макет вокруг отметок: 0 — без приглушения, 100 — белый фон.
command-overlap-color = Цвет отметок оверпринта
    .description = Выбрать цвет, которым «{ check-view-overlap }» отмечает все места, где краски ложатся друг на друга, или только места с заданным в списке числом красок.
command-overlap-add = { check-view-overlap }: добавить число красок
    .description = Отмечать отдельным цветом места, где друг на друга ложится ровно столько красок или, если задано «4+», столько и больше.
command-overlap-number = { check-view-overlap }: изменить число красок
    .description = Задать в строке списка другое число красок; цвет строки не меняется.
command-overlap-show = { check-view-overlap }: показать или скрыть строку
    .description = Показать или скрыть отметки строки списка (значок глаза).
command-overlap-remove = { check-view-overlap }: удалить строку
    .description = Удалить строку из списка.
command-overlap-fading = Приглушение макета при проверке оверпринта
    .description = Задать в процентах, насколько приглушить остальной макет, пока включена проверка «{ check-view-overlap }».
command-flexo-prints = { check-view-flexo }: минимальная точка на оттиске
    .description = Задать в процентах, какой минимальная точка получается на оттиске.
command-flexo-range = { check-view-flexo }: граница растискивания
    .description = Задать тон в процентах, выше которого растискивания в имитации нет.
command-flexo-graph = { check-view-flexo }: график
    .description = Свернуть график или выбрать, какой его участок показан.
command-flexo-way = { check-view-flexo }: по минимальной точке или по кривой
    .description = Выбрать, по каким данным имитировать печать.
command-flexo-curve = { check-view-flexo }: загрузить кривую
    .description = Загрузить кривую печатного процесса из файла.
command-flexo-plates = { check-view-flexo }: печатные формы с компенсацией
    .description = Показать оттиск с печатных форм, изготовленных с компенсацией растискивания из файла или без неё.
command-flexo-ink = { check-view-flexo }: кривая для краски
    .description = Выбрать, по какой кривой из загруженного файла печатать смесевую краску, или печатать её без кривой.
command-misregistration-apart = { check-view-misregistration }: величина неприводки
    .description = Задать наибольший сдвиг между любыми двумя красками.
command-misregistration-again = { check-view-misregistration }: другой вариант сдвига
    .description = Сдвинуть краски на ту же величину, но в других направлениях: случайно или по номеру варианта.
command-barcodes-frame = Считать штрихкоды в рамке
    .description = Считать штрихкоды внутри рамки на странице и оставить рамку на месте.
command-barcodes-clear = Убрать рамку штрихкода
    .description = Убрать рамку штрихкода; если считывание ещё идёт, оно прервётся.
command-barcodes-popups = Подписи штрихкодов на странице
    .description = Показать подписи штрихкодов на странице или убрать их.
command-barcodes-popup = Раскрыть подпись штрихкода
    .description = Раскрыть подпись штрихкода из рамки полностью или свернуть её.
command-barcodes-list-frames = Список штрихкодов
    .description = Вывести штрихкоды, считанные в рамках, с типом и данными каждого.
command-barcodes-show = Показать штрихкод
    .description = Раскрыть строку списка и перейти к первому её штрихкоду, а если она уже раскрыта — к текущему, следующему или предыдущему.
command-barcodes-rows = Показать все штрихкоды
    .description = Показать все строки списка или только первые.
command-barcodes-copy = Копировать данные штрихкода
    .description = Скопировать данные штрихкода в буфер обмена.
command-omitted-show = Перейти к пропущенному объекту
    .description = Перейти к объекту, который не удалось показать, и обвести его место.
command-omitted-list = Список пропущенных объектов
    .description = Вывести объекты страницы, которые не удалось показать, с их местом и причиной, а также технические замечания в исходном виде.
command-omitted-others = Технические замечания
    .description = Показать или скрыть технические замечания на панели «Сообщения».
command-omitted-rows = Показать все строки
    .description = Показать все строки списков на панели «Сообщения» или только первые.
command-repaired-show = Перейти к объекту с ошибкой
    .description = Перейти к объекту, при показе которого исправлена ошибка файла, и обвести его, а если строка уже открыта — к текущему, следующему или предыдущему.
command-repaired-list = Список объектов с ошибками
    .description = Вывести объекты страницы, показанные с исправлением, по видам ошибок, с их местом и причиной.
command-remarks-list = Список сообщений о файле
    .description = Вывести ошибки, предупреждения и замечания о файле в порядке панели «Сообщения», с их местом, на английском языке.
command-remarks-show = Перейти к объекту из раздела «О файле»
    .description = Перейти к объекту, к которому относится ошибка или предупреждение о файле, и обвести его, а если строка уже открыта — к текущему, следующему или предыдущему.
command-notes-show = Перейти к объекту технического замечания
    .description = Перейти к объекту, к которому относится техническое замечание, и обвести его, а если строка уже открыта — к текущему, следующему или предыдущему. Если у объектов замечания есть свои строки, каждый раз — к следующему.
command-messages-copy = Копировать сообщение
    .description = Скопировать в буфер обмена текст открытой строки панели «Сообщения»: страницу, объект и причину.
command-comments-show = Следующая аннотация
    .description = Перейти к месту следующей аннотации или аннотации с заданным номером и выбрать её на панели «Аннотации».
command-comments-from = Показать аннотацию в списке
    .description = Показать ту часть списка на панели «Аннотации», где стоит аннотация с заданным номером.
command-comments-on-page = Аннотации на странице
    .description = Показать или скрыть на странице аннотации, их номера и рамку вокруг выбранной.
command-comments-list = Список аннотаций
    .description = Перечислить аннотации в файле: место, автор, дата, текст, статус и ответы.
command-repeat-on = Имитация бесшовной печати
    .description = Показать страницу вместе с соседними копиями, как она повторяется на полотне при печати с цилиндра.
command-repeat-by = { command-repeat-on }: раппорт
    .description = Выбрать рамку страницы, по краям которой стыкуются копии.
command-repeat-lines = Линии стыка
    .description = Показать или скрыть линии, по которым стыкуются копии.
command-repeat-faults = { command-repeat-on }: ошибки раскладки
    .description = Показать или скрыть отметки в местах, где копии перекрывают друг друга или между ними после высечки остаётся просвет.
command-repeat-color = { command-repeat-on }: цвет линий
    .description = Выбрать цвет линий стыка и отметок ошибок раскладки.
command-repeat-own = { command-repeat-on }: своя рамка
    .description = Повторять страницу по рамке, заданной вручную.
command-repeat-copies = { command-repeat-on }: копии
    .description = Выбрать, с каких сторон стыкуются копии.
command-repeat-trim = { command-repeat-on }: обрезка печатной формы
    .description = Обрезать технологические поля печатной формы перед стыковкой копий.
command-repeat-overhang = { command-repeat-on }: нахлёст
    .description = Сдвинуть копии ближе друг к другу на заданную величину, чтобы каждая заходила на соседнюю.
command-repeat-stagger = { command-repeat-on }: высечка по контуру
    .description = Вырезать каждую копию по контуру высечки, чтобы соседние копии входили одна в другую.
command-repeat-size = { command-repeat-on }: размер своей рамки
    .description = Задать ширину или высоту своей рамки; её центр остаётся на месте.
command-repeat-ink = { command-repeat-on }: рамка по краске
    .description = Построить рамку по габаритам изображения в этой краске или по его контуру.
command-repeat-step = { command-repeat-on }: шаг
    .description = Задать шаг копий, вырезанных по контуру краски.
command-tape-set = Измерить расстояние
    .description = Провести линию между двумя точками страницы и узнать её длину и угол. Сам документ не меняется.
command-tape-clear = Убрать линию
    .description = Убрать измеренную линию.
command-tape-show = Показания рулетки
    .description = Показывать или скрывать в подписи рулетки ширину, высоту и координаты концов; отсчитывать угол по часовой стрелке или против неё.
command-tape-snap = Привязка рулетки
    .description = Включить или выключить привязку концов рулетки к ближайшим линиям, углам и рамкам страницы.
command-gauge-set = Приложить калибр
    .description = Поставить на страницу полосу между двумя линиями, горизонтальную, вертикальную или под углом, и узнать её размер. Сам документ не меняется.
command-gauge-clear = Убрать калибр
    .description = Убрать полосу калибра со страницы.
command-gauge-show = Настройка калибра
    .description = Выбрать, что измеряет калибр: высоту, ширину или размер под заданным углом; угол можно взять и с макета. Задать размер полосы или оставить его любым.
command-gauge-keep = Сохранить размер
    .description = Добавить размер в список калибра и выбрать его; если размер не указан, берётся измеренный.
command-gauge-name = Назвать размер
    .description = Дать имя размеру из списка калибра по его номеру, считая с 1.
command-gauge-drop = Удалить размер из списка
    .description = Удалить размер из списка калибра по его номеру, считая с 1.
command-gauge-color = Цвет линий калибра
    .description = Выбрать цвет линий калибра.
command-gauge-fading = Приглушение вокруг калибра
    .description = Задать в процентах, насколько приглушить страницу за пределами полосы: 0 — без приглушения, 100 — белый фон.
command-gauge-snap = Привязка к краям
    .description = Включить или выключить привязку линии калибра к ближайшему краю объекта, краю или рамке страницы.
command-gauge-estimate = Оценка кегля
    .description = Показывать или скрывать последнюю строку подписи у полосы меньше дюйма: кегль, которому соответствует её высота.
command-gauge-reset = Сбросить калибр
    .description = Вернуть настройки калибра по умолчанию: высота, любой размер, привязка к краям включена, оценка кегля выключена, синие линии, приглушение 50 %. Сохранённые размеры остаются.
command-gauge-note = Примечание к размеру
    .description = Записать, откуда взят размер из списка калибра, по его номеру, считая с 1.
command-ink-order-reset = Вернуть порядок наложения красок
    .description = Снова показывать краски в том порядке наложения, который задан в документе.
command-layer-visible = Показать слой
    .description = Показать или скрыть слой на экране. Вложенный слой показывается вместе с теми, в которые он вложен. Сам документ не меняется.
command-layer-alone = Показать только этот слой
    .description = Оставить на экране один слой вместе с теми, в которые он вложен, и с вложенными в него. Повтор команды с тем же слоем возвращает прежний набор. Сам документ не меняется.
command-layer-all = Показать все слои
    .description = Показать содержимое всех слоёв сразу, как будто слоёв в документе нет.
command-layer-printed = Слои как в печати
    .description = Снова показать на экране те слои, которые выводятся на печать; если конфигураций слоёв несколько, то по той, что показана.
command-layer-configuration = Конфигурация слоёв
    .description = Показать слои так, как они печатаются в другой конфигурации документа. Номер — место в списке: 1 — конфигурация по умолчанию, дальше остальные по порядку.
command-layer-fold = Свернуть слой
    .description = Свернуть или развернуть слой или группу в списке слоёв.
command-layer-select = Выбрать слой
    .description = Выбрать слой в списке на панели «Объекты» и показать его свойства; если слой не указан, снять выбор.
command-profiles-used = Учитывать встроенные профили объектов CMYK
    .description = Пересчитывать краски объектов CMYK, встроенный профиль которых отличается от профиля печати, или показывать значения красок из файла; без параметра — переключить. Документ не меняется.
command-profiles-used-hint = Только для объектов CMYK, встроенный профиль которых отличается от профиля печати. Остальные объекты CMYK всегда показаны со значениями красок из файла.
command-substrate-kind = Запечатываемый материал
    .description = Показывать краски на бумаге или картоне, на прозрачной или на металлизированной плёнке; цвет материала берётся по умолчанию. Сам документ не меняется.
command-substrate-color-rgb = Цвет материала (RGB)
    .description = Показывать материал, а для прозрачной плёнки её оттенок, заданным цветом sRGB под красками. Сам документ не меняется.
command-substrate-color-lab = Цвет материала (Lab)
    .description = Показывать материал, а для прозрачной плёнки её оттенок, заданным цветом Lab (D50) под красками. Сам документ не меняется.
command-substrate-reset = Вернуть белую бумагу
    .description = Снова показывать краски на белой бумаге.
command-window-section-full = Раздел полностью
    .description = Показать раздел боковой панели полностью или кратко.
command-window-arrangement-reset = Сбросить расположение панелей
    .description = Вернуть панель инструментов, выдвижные панели и боковую панель на исходные места.

tool-view-hand = Рука
    .description = Двигать страницу мышью. Колесо меняет масштаб, двигает страницу или листает документ, как задано в настройках, на вкладке «Управление».
tool-view-meter = Инкспектор
    .description = Замерить краски и их сумму в точках или в области страницы. Щелчок — точка, Shift-щелчок — ещё одна, нажать и вести — замер под курсором; переключатель «Область» — прямоугольник; правый щелчок или Esc — сбросить.
tool-view-magnifier = Масштаб
    .description = Менять масштаб. Обведите область, и она заполнит окно; щелчок увеличивает, правый щелчок уменьшает.
tool-view-tape = Рулетка
    .description = Измерить расстояние и угол между двумя точками страницы: проведите линию или щёлкните в обоих концах. Shift — поворот с шагом 45°, Esc — убрать линию.
tool-view-gauge = Калибр
    .description = Измерить высоту или ширину полосой через всё окно: щёлкните дважды или протяните курсор. Полосу и её линии можно двигать. Выберите готовый размер и прикладывайте полосу к разным надписям. Shift поворачивает её для одного измерения, Esc убирает.
tool-view-barcode = Штрихкод
    .description = Обвести штрихкод рамкой и считать его.

command-objects-highlight = Подсветить объект
    .description = Обвести на странице объект из дерева панели «Объекты»; если объект не указан, снять подсветку.
command-objects-select = Выбрать объект
    .description = Выбрать объект в списке на панели «Объекты» и показать его свойства; если объект не указан, снять выбор.
command-objects-fold = Свернуть объект
    .description = Свернуть или развернуть строку объекта в списке на панели «Объекты».
command-objects-show = Показать на странице
    .description = Увеличить изображение так, чтобы объект, выбранный на панели «Объекты», заполнил окно.
command-objects-view = Вид панели «Объекты»
    .description = Показать на панели «Объекты» структуру страницы или раскладку; если панель закрыта, она откроется.
objects-reading = Чтение объектов…
objects-none = Здесь показаны части, из которых собран лист, например этикетки: каждая хранится в файле как одно целое (Form XObject). На этой странице таких частей нет.
objects-view = Вид
objects-view-structure = Структура
objects-view-imposition = Раскладка
objects-hidden-inside = Скрыто внутри
objects-hidden-inside-tip = Сколько вложенных объектов скрыто вместе со слоем.
imposition-none = Здесь появляются повторы одной вещи по сетке: ряды, шаг, просветы. На этой странице их не найдено.
imposition-grid = Сетка
imposition-grid-tip = Столбцы × ряды.
imposition-copies = Копий
imposition-copy = Копия
imposition-row = ряд { $n }
imposition-step = Шаг
imposition-gap = Просвет
imposition-overlap = Перекрытие
imposition-gap-tip = Расстояние между рамками соседних копий (/BBox объекта); рамка бывает больше обрезного формата.
imposition-across = по горизонтали
imposition-down = по вертикали
imposition-range-mm = { NUMBER($least) }–{ NUMBER($greatest) } мм
imposition-range-in = { NUMBER($least) }–{ NUMBER($greatest) }"
imposition-range-pt = { NUMBER($least) }–{ NUMBER($greatest) } пт
imposition-size = Размер копии
imposition-layers = На слоях
objects-choose = Щёлкните строку: здесь будет, где она лежит и что внутри.
objects-layers = { $number ->
        [one] { $number } слой
        [few] { $number } слоя
       *[many] { $number } слоёв
    }
objects-layers-hidden = скрыто на этой странице: { $number }
objects-layers-hidden-unknown = скрыто: { $number }
objects-several = На нескольких слоях
objects-no-layer = Вне слоёв
objects-no-layer-tip = На странице они стоят вне слоёв, но то, что внутри них, может лежать на слоях.
objects-layers-inside = Слои внутри
objects-layers-inside-tip = По вложенным формам.
objects-by-condition = { $layer }, по условию
objects-group = Группа
objects-item = Элемент
objects-form = Объект
objects-hidden = Скрыто вместе со слоем
objects-fold = Свернуть
objects-unfold = Развернуть
objects-grid = { NUMBER($across) } × { $down }, { $number ->
        [one] { $number } копия
        [few] { $number } копии
       *[many] { $number } копий
    }
objects-copies = { $number ->
        [one] { $number } копия
        [few] { $number } копии
       *[many] { $number } копий
    }
objects-copy = { $n } из { $of }
objects-show = Показать на странице
objects-name = Имя
objects-alias = Псевдоним
objects-content-name = Имя содержимого
objects-object-name = Имя объекта
objects-data = Данные раскладки
objects-position = Положение
objects-at-mm = { NUMBER($x) }; { NUMBER($y) } мм
objects-at-in = { NUMBER($x) }; { NUMBER($y) }"
objects-at-pt = { NUMBER($x) }; { NUMBER($y) } пт
objects-size = Размер
objects-rotation-label = Поворот
objects-rotation = { NUMBER($a) }°
objects-rotation-mirrored = { NUMBER($a) }°, зеркально
objects-trim-size = Обрезной формат
objects-bleed = Вылеты
objects-length-mm = { NUMBER($v) } мм
objects-length-in = { NUMBER($v) }"
objects-length-pt = { NUMBER($v) } пт
objects-die-shape = Контур высечки
objects-margins = Поля
objects-page = Страница
objects-time-stamp = Дата и время
objects-source-file = Исходный файл
objects-grid-count = Копий в раскладке
objects-not-checked = { $value } · не проверено
objects-not-checked-tip = Показано так, как записано в файле; что означает это значение, пока не проверено.
objects-note-unread = Не удалось прочитать данные раскладки объекта { $form }.
objects-note-property = Не прочитано в объекте { $form }:
objects-note-nodes = На странице больше { $n } объектов: остальные не показаны.
objects-note-depth = Вложенность объектов больше { $n } уровней: нижние уровни не показаны.
objects-note-text = Текст объекта { $form } сокращён до { $n } байт:
objects-note-tree = Данных раскладки объекта { $form } слишком много: прочитана только часть.
objects-note-orphan = Объект { $form } (размещение { $n }) вложен в объект, которого нет в списке: показан на верхнем уровне.

panel-view-objects = Объекты
panel-view-pages = Страницы
panel-view-messages = Сообщения
panel-view-navigator = Навигатор
panel-view-quality = Контроль качества
panel-view-document = Документ
panel-view-ink-details = Свойства красок
panel-view-fonts = Шрифты
panel-view-comments = Аннотации
panel-view-inks = Краски
panel-view-differences = { command-window-tab-differences }
panel-view-layers = Слои
differences-only = только в «{ $name }»
differences-fading = Приглушить рисунок
differences-on-files = Подсвечивать и на вкладках файлов
differences-unsure = Возможно, страницы совмещены неверно
differences-beyond = Часть отличий за краем страницы
differences-ppi = Сравнено при { $ppi } ppi
panel-messages-none = Сообщений нет
panel-document-file = Файл
panel-document-page = Страница
info-reading = Чтение сведений о файле…
info-refused = не удалось прочитать: { read-why }
info-none = нет
info-unnamed = без имени
info-more = … и ещё { $n }
info-size = Размер
info-format = Формат
info-page-name = Имя страницы
info-not-in-format = нет в этом формате
info-version = Версия PDF
info-version-header = { $version } (в заголовке { $header })
info-claim = Стандарт PDF/X
info-claim-unrecognized = не распознан: { $value }
info-claims-several = { $names } (указано несколько)
info-intent = Output Intent
info-intents = Output Intent ({ $n })
info-intents-pages = Output Intent отдельных страниц ({ $n })
info-profile = Профиль
info-profile-nodesc = без описания
info-profile-external = внешняя ссылка
info-profile-none = не встроен
info-profile-unread =
    { $why ->
        [complex] встроен, но не удалось прочитать: слишком большой
        [profiles] встроен, но не прочитан: в файле слишком много профилей
       *[other] встроен, но не удалось прочитать: { read-why }
    }
info-registry = Реестр
info-simulation = Профиль печати
info-simulation-own = из Output Intent
info-simulation-built-in = ISO Coated v2 (по умолчанию)
info-simulation-instead = вместо профиля из Output Intent:
info-simulation-instead-unnamed = вместо профиля из Output Intent
info-simulation-instead-built-in = вместо { info-simulation-built-in }
info-unused = Output Intent не использован:
info-unused-no-profile = профиль не встроен
info-unused-external = профиль вне файла
info-unused-space = { $space }, а не CMYK
info-unused-class = не профиль устройства вывода
info-unused-large = профиль слишком большой
info-unused-damaged = профиль повреждён
info-spaces-title = Цветовые пространства
info-spaces = Цветовые пространства ({ $n })
info-profiles-title = Профили объектов
info-profiles = Профили объектов ({ $n })
info-profiles-unread-large = Не прочитан: слишком большой
info-profiles-unread-many = Не прочитаны: слишком много
info-profiles-unread-damaged = Не прочитан: повреждён
info-profiles-unread-unchecked = Не проверены: слишком много
info-profile-converted = Пересчитано
info-profile-may = Может быть пересчитано
info-profile-ignored = Не учитывается
info-icc = ICC { $version }
info-profiles-use = Учитывать встроенные профили объектов CMYK
info-context-annotation = аннотации
info-context-smask = маски прозрачности
info-not-painted = ни на одной
info-ink-equivalent = CMYK { NUMBER($values) } %
info-where-intent = Output Intent
info-where-space = цветовое пространство
info-values-differ = значения различаются, ни одно не применено
info-process-ignored = к триадной краске не применяется
info-unread = Не удалось прочитать страницы: { $list }. Списки неполные.
info-partly = Файл прочитан не полностью
fonts-refused = Не удалось прочитать шрифты: { read-why }
fonts-none = Шрифтов нет
fonts-count-one = Шрифтов: { $n }, не встроено: { $m }
fonts-count = Шрифтов: { $n }, не встроено: { $m }
comments-on-page = Аннотации на странице
comments-page-refused = Аннотации этой страницы нельзя нарисовать: { read-why }
comments-numbers-cut = На странице только первые { $n } номеров.
comments-reading = Аннотации читаются…
comments-none = В этом файле нет аннотаций.
comments-print = { $number ->
        [1] У { $number } аннотации из { $all } стоит отметка «Печатать»: RIP может вывести её на печать. В замеры красок аннотации не входят.
        [one] У { $number } аннотации из { $all } стоит отметка «Печатать»: RIP может вывести их на печать. В замеры красок аннотации не входят.
       *[other] У { $number } аннотаций из { $all } стоит отметка «Печатать»: RIP может вывести их на печать. В замеры красок аннотации не входят.
    }
comments-print-all = { $number ->
        [1] У аннотации стоит отметка «Печатать»: RIP может вывести её на печать. В замеры красок аннотации не входят.
       *[other] У аннотаций стоит отметка «Печатать»: RIP может вывести их на печать. В замеры красок аннотации не входят.
    }
comments-page = стр. { $page }
comments-date = { $day }.{ $month }.{ $year } { $hour }:{ $minute }
comments-status-accepted = Принято
comments-status-rejected = Отклонено
comments-status-canceled = Отменено
comments-status-completed = Выполнено
comments-status-none = Без статуса
comments-replies = Ответов: { $n }
comments-no-author = Без автора
comments-attachment = Вложение: { $name }. Здесь оно не открывается.
comments-sound = Звук. Здесь он не воспроизводится.
comments-cut = Показаны только первые { $n } аннотаций.
comments-unread = Не удалось прочитать аннотаций: { $n }
comments-unread-pages = Не удалось прочитать аннотации на страницах: { $list }
comments-file = Из файла рядом: { $name }
comments-file-version = Сделан для другой сохранённой версии этого PDF.
comments-file-other = Сделан для другого PDF: места могут не совпасть.
comments-file-numbers = На странице только номера этих аннотаций, без самих фигур.
comments-file-repeated = Есть и в PDF или в файле выше, второй раз не показаны: { $n }
comments-file-elsewhere = На страницах, которых в этом PDF нет: { $n }
comments-file-cut = Из этого файла прочитаны только первые аннотации.
comments-file-damaged = Файл повреждён: после байта { $at } ничего не прочитано.
comments-file-large = Не прочитан: файл больше { $mib } МиБ.
comments-file-form = Не прочитан: это не файл FDF или XFDF.
comments-file-encoding = Не прочитан: текст файла не в UTF-8.
comments-file-encrypted = Не прочитан: файл зашифрован.
comments-file-closed = Не прочитан: файл не открывается.
comments-reply-to = Ответ на аннотацию { $n }
comments-file-status = Статус аннотации { $n }
comments-file-statuses = Другие статусы в этом файле: { $n }
comments-kind-note = Заметка
comments-kind-text = Текст
comments-kind-line = Линия
comments-kind-rectangle = Прямоугольник
comments-kind-ellipse = Эллипс
comments-kind-polygon = Многоугольник
comments-kind-polyline = Ломаная
comments-kind-highlight = Выделение цветом
comments-kind-underline = Подчёркивание
comments-kind-squiggly = Волнистое подчёркивание
comments-kind-strikethrough = Зачёркивание
comments-kind-stamp = Штамп
comments-kind-insertion = Вставка
comments-kind-pencil = Карандаш
comments-kind-attachment = Вложение
comments-kind-sound = Звук
comments-kind-redaction = Пометка на удаление
comments-kind-projection = Проекция
font-type = Тип
font-embedded-name = Встроен
font-embedded-no = нет
font-embedded-part = подмножество символов
font-embedded-whole = полностью
font-shown = На экране заменён на
font-pages = Страницы
pages-size = Размер страницы
pages-rotation = Поворот
pages-user-unit = UserUnit
pages-margins = Вылеты
pages-show-boxes = Показывать рамки на странице
pages-title-all = Все страницы
pages-boxes-refused = Не удалось прочитать рамки страницы: { read-why }
box-media = MediaBox
box-crop = CropBox
box-bleed = BleedBox
box-trim = TrimBox
box-art = ArtBox
box-unset-media = не задан (= MediaBox)
box-unset-crop = не задан (= CropBox)
section-more = Подробнее
section-less = Кратко
panel-pages-page = Страница { $n }

menu-file = &Файл
menu-edit = &Правка
menu-view = &Вид
menu-document = &Документ
menu-tools = &Инструменты
menu-window = &Окно
menu-help = &Справка
panel-show-window = Показать в отдельном окне
menu-fold-section = Свернуть раздел
menu-move-section-up = Переместить раздел вверх
menu-move-section-down = Переместить раздел вниз
menu-visible-drawers = Видимые выдвижные панели
menu-about = О программе { $app }
menu-quit = Завершить { $app }
menu-exit = Выход
menu-hide = Скрыть { $app }
menu-hide-others = Скрыть остальные
menu-show-all = Показать все
menu-services = Службы
menu-undo = Отменить
menu-redo = Повторить
menu-cut = Вырезать
menu-copy = Скопировать
menu-paste = Вставить
menu-select-all = Выбрать все
edit-cut = Вырезать
edit-copy = Копировать
edit-paste = Вставить
edit-select-all = Выделить всё
menu-minimize = Свернуть
menu-zoom = Изменить масштаб
menu-bring-all-to-front = Все окна — на передний план
menu-hide-toolbar = Скрыть панель инструментов
menu-show-toolbar = Показать панель инструментов
menu-hide-comparison-bar = Скрыть панель сравнения
menu-show-comparison-bar = Показать панель сравнения
menu-hide-side-panel = Скрыть боковую панель
menu-show-side-panel = Показать боковую панель
frame-tooltip = { $title } ({ $chord })
frame-fold = Свернуть
frame-drawers = Выдвижные панели
frame-close = Закрыть
frame-help = Справка
frame-zoom = Масштаб
frame-zoom-list = Выбрать масштаб
frame-page = Номер страницы
frame-pages = из { $pages }
frame-units = Единицы измерения
frame-units-list = Выбрать единицы
toolbar-navigate = Навигация
toolbar-measure = Измерения

view-empty = Документ не открыт.
view-open = Открыть…
# Над командой Flatpak, после которой View видит папку.
view-terminal = Чтобы открывать файлы из терминала, один раз выполните в нём эту команду, затем закройте View и запустите снова:
status-page = Страница { $page } из { $pages }
status-zoom = { NUMBER($percent) } %
status-smoothing-lower = Сглаживание краёв { $now } при этом масштабе
status-smoothing-none = Без сглаживания краёв при этом масштабе
status-omitted = Показано не всё (пропущено объектов: { $number }), см. «Сообщения»
status-omitted-some = Показано не всё, см. «Сообщения»
status-remark-errors = Файл открыт с ошибками ({ $errors }), см. «Сообщения»
status-remark-warnings = Файл открыт с предупреждениями ({ $warnings }), см. «Сообщения»
status-remark-both = Файл открыт с ошибками ({ $errors }) и предупреждениями ({ $warnings }), см. «Сообщения»
status-comments = Аннотаций: { $n }
status-comments-unread = Аннотации: не прочитаны
remarks-title = О файле
remark-error = Ошибка
remark-warning = Предупреждение
remark-note = Примечание
place-at = { $at } из { $count }
place-previous = Предыдущее
place-next = Следующее
place-zoom = Увеличить это место
place-zoom-back = Вернуть прежний масштаб
place-copy = Копировать
place-count = мест: { $number }
remarks-mark = Файл с ошибками
remarks-mark-tip = В файле есть ошибки: они перечислены в «Сообщениях».
remarks-warning-mark = Файл с предупреждениями
remarks-warning-mark-tip = К файлу есть предупреждения: они перечислены в «Сообщениях».
colors-rgb = Объекты RGB в файле CMYK
colors-lab = Объекты Lab в файле CMYK
colors-rgb-group = Объекты CMYK или в градациях серого в группе прозрачности RGB
colors-gray-group = Объекты CMYK в серой группе прозрачности
colors-kind-image = изображения
colors-kind-inline = встроенные в страницу изображения
colors-kind-text = текст
colors-kind-path = заливки и обводки
colors-kind-shading = градиенты
colors-partly = (прочитаны не все страницы)
colors-converted = Значения их красок пересчитаны по профилю { $profile }; в другой программе они могут быть другими.
colors-converted-built-in = Значения их красок пересчитаны по профилю { info-simulation-built-in }; в другой программе они могут быть другими.
colors-converted-unnamed = Значения их красок пересчитаны по профилю из Output Intent; в другой программе они могут быть другими.
intents-differ = Output Intent в файле различаются. Использован:
intents-not-used = { $number ->
        [1] Не использован:
       *[other] Не использованы:
    }
intents-same-name = другой профиль с тем же именем
intents-differ-none = Output Intent в файле различаются, ни один не использован:
intents-built-in = Значения красок даны для { info-simulation-built-in }.
intents-given = Значения красок даны для { $profile }.
profiles-objects-page = На странице
profiles-objects-pages = На страницах
profiles-objects-all = На всех страницах
profiles-have = в объекты CMYK встроен профиль
profiles-converted = Значения их красок пересчитаны по профилю
profiles-uses-page = На странице
profiles-uses-pages = На страницах
profiles-uses-all = На всех страницах
profiles-embedded = используется встроенный профиль CMYK
profiles-embedded-many = используется встроенный профиль CMYK
profiles-colors = Цвета с этим профилем пересчитаны по профилю
profiles-unread = могут быть встроенные профили CMYK, которые не удалось прочитать: они слишком большие, повреждены, или их слишком много. Цвета с ними могут быть пересчитаны.
profiles-black = чистый чёрный стал C { NUMBER($c) } M { NUMBER($m) } Y { NUMBER($y) } K { NUMBER($k) }
profiles-same-name = { $profile } из Output Intent, другому профилю с тем же именем
profiles-same-name-given = { $profile }, другому профилю с тем же именем
profiles-unnamed = из Output Intent
profiles-take-numbers = Показать значения красок из файла
profiles-mark = Страница с пересчитанными цветами CMYK
profiles-mark-tip = Цвета CMYK на этой странице пересчитаны из-за встроенного профиля: он указан в «Сообщениях».
omitted-title = Не показано
omitted-count = объектов: { $number }
omitted-none-short = Нет
omitted-waiting-short = Ожидание…
omitted-undrawn-short = Неизвестно
omitted-note = Объекты, которые не удалось показать в видимой части страницы: по строке на объект, с причиной. Объекты, место которых неизвестно, есть в списке всегда. Плюс после числа означает, что могут быть и другие, их место неизвестно. Щелчок по строке показывает объект; пока панель «Сообщения» открыта, объекты из списка обведены на странице контуром. После щелчка строки остаются на местах, пока вы сами не сдвинете страницу; у бледной строки в окне ничего нет. Исходные сообщения программы об этой странице — в строке «Технические замечания».
omitted-object = Объект { $number } { $generation }
omitted-others = Технические замечания
omitted-unknown = Страница ещё не отрисована.
omitted-none = В видимой части страницы показаны все объекты.
omitted-drawing = Видимая часть страницы ещё отрисовывается.
omitted-left-out = Часть страницы скрыта, поэтому список может быть неполным.
omitted-undrawn = Эта часть страницы не отрисована при этом масштабе, поэтому неизвестно, всё ли на ней показано.
omitted-undrawn-stopped = Эта часть страницы не отрисована при этом масштабе, поэтому неизвестно, всё ли на ней показано. Чтобы отрисовать её, сдвиньте страницу или измените масштаб.
omitted-all = Все { $count }
omitted-first = Первые { $count }
omitted-mark = Показано не всё
omitted-mark-tip = Показано не всё: пропущенные объекты перечислены в «Сообщениях».
omitted-part = Частично
omitted-no-place = Место неизвестно
omitted-hidden = Скрыто
omitted-layer = Слой «{ $name }»
omitted-more = Возможно, есть и другие
omitted-ink = Краска «{ $ink }»
omitted-ink-reason = В файле не задан цвет этой краски, поэтому на экране её не видно. Чтобы её увидеть, выберите ей цвет в разделе «Краски».
omitted-kind-fill = Заливка
omitted-kind-stroke = Обводка
omitted-kind-fill-stroke = Заливка и обводка
omitted-kind-text = Текст
omitted-kind-image = Изображение
omitted-kind-inline-image = Встроенное в страницу изображение
omitted-kind-form = Form XObject
omitted-kind-shading = Градиент
omitted-kind-annotation = Аннотация
omitted-kind-stream = Содержимое страницы
omitted-kind-xobject = XObject
omitted-kind-other = Объект
omitted-reason-operands = Операнды оператора отсутствуют или имеют неверный тип.
omitted-reason-unparsed = Не удалось прочитать операнд оператора.
omitted-reason-misplaced = Оператор стоит в недопустимом месте содержимого страницы.
omitted-reason-font = Нет подходящего шрифта для этого текста.
omitted-reason-font-missing = Шрифт не встроен в файл, и заменить его нечем.
omitted-reason-resource-missing = В файле нет ресурса, на который ссылается содержимое.
omitted-reason-resource-kind = Недопустимый тип объекта.
omitted-reason-external-file = Данные хранятся во внешнем файле: он недоступен или не указан.
omitted-reason-form = Не удалось показать Form XObject: у него нет номера объекта, нет пригодной рамки /BBox, или это не Form XObject.
omitted-reason-form-loop = Form XObject, элемент узора или символ шрифта ссылается сам на себя.
omitted-reason-group = Недопустимое цветовое пространство группы прозрачности.
omitted-reason-image-dict = В описании изображения есть параметр или значение, запрещённые стандартом PDF, или описание неполное.
omitted-reason-image-data = Данные изображения повреждены полностью или частично.
omitted-reason-mask-dropped = Маска прозрачности или маска изображения не применена: объект показан без неё.
omitted-reason-color = Такой цвет или цветовое пространство стандарт PDF запрещает или не описывает.
omitted-reason-shading = Такой градиент стандарт PDF запрещает или не описывает.
omitted-reason-place = Стандарт PDF не допускает здесь такой объект: например, изображение или градиент в символе шрифта типа d1 или в неокрашенном узоре.
omitted-reason-annotation-rect = Рамка аннотации (/Rect) задана неверно: нужны четыре числа.
omitted-reason-annotation-appearance = Не удалось показать аннотацию.
omitted-reason-matrix = После преобразования обводка выходит за допустимые для расчёта размеры.
omitted-reason-cut = Содержимое читается до первой ошибки: всё, что после неё, не показано.
omitted-reason-draft = В черновом режиме такие объекты не показываются.
omitted-reason-limit = Объект пропущен: превышено ограничение программы.
omitted-reason-stream-data = Содержимое страницы повреждено и прочитано не до конца: остальное не показано.
omitted-reason-truncated = Содержимое страницы обрывается внутри операнда, оператора, контура или встроенного изображения: всё, что шло дальше, потеряно.
omitted-reason-pattern = Не удалось построить узор: у его элемента нет номера объекта, шаг равен нулю, или рамка либо матрица заданы не числами.
omitted-reason-unmodeled = Программа пока не умеет показывать такие объекты: в файле объект есть, его не видно только на экране.
status-repaired = Показано с исправлениями (видов ошибок: { $number }), см. «Сообщения»
status-omitted-repaired = Показано не всё (пропущено объектов: { $omitted }), есть исправления (видов ошибок: { $repaired }), см. «Сообщения»
status-omitted-some-repaired = Показано не всё, есть исправления (видов ошибок: { $repaired }), см. «Сообщения»
repaired-title = Исправлено при показе
repaired-count = видов ошибок: { $number }
repaired-note = Объекты, записанные в файле с нарушением стандарта PDF: при показе испорченные данные пропущены или заменены. Сам файл не меняется. По строке на каждую ошибку, с числом затронутых объектов в видимой части страницы. Плюс после числа означает, что могут быть и другие, их место неизвестно. Щелчок по строке показывает один из этих объектов, кнопки под строкой — остальные; открытая строка считает все объекты страницы с этой ошибкой, место которых известно. После щелчка строки остаются на местах, пока вы сами не сдвинете страницу; у бледной строки в окне ничего нет. Пока панель «Сообщения» открыта, они обведены на странице пунктиром; если их больше 25 или известны места не всех, пунктир появляется после щелчка по строке.
repaired-mark = Показано с исправлениями
repaired-mark-tip = Показано с исправлениями: ошибки файла перечислены в «Сообщениях».
omitted-repaired-mark-tip = Показано не всё, есть исправления: подробности в «Сообщениях».
repaired-unplaced = Известны места не всех объектов.
repaired-reason-color-space = Цветовое пространство не учтено или прочитано с исправлением; в другой программе цвет может быть иным.
repaired-reason-color = Цвет не учтён, или в его цветовом пространстве нет обязательного значения; в другой программе цвет может быть иным.
repaired-reason-graphics-state = Один из параметров графики не учтён или прочитан с исправлением; в другой программе объект может выглядеть иначе.
repaired-reason-text-state = Параметр текста, например положение или интервал, не учтён; в другой программе текст может оказаться в другом месте или выглядеть иначе.
repaired-reason-font = Шрифт или его кодировка повреждены или неизвестны; часть букв может быть неверной.
repaired-reason-operands = Операнд записан с нарушением стандарта PDF и прочитан с исправлением.
repaired-reason-misplaced = Объект стоит в недопустимом месте содержимого страницы; другая программа может его пропустить.
repaired-reason-resource-kind = Один из параметров объекта имеет неверный тип и прочитан с исправлением.
repaired-reason-image-dict = Один из параметров изображения прочитан с исправлением.
repaired-reason-image-data = Данные изображения повреждены и восстановлены; часть изображения может быть неверной.
repaired-reason-shading = Данные градиента повреждены, и он показан в той мере, в какой их удалось прочитать, или один из его параметров неверной длины и прочитан с исправлением.
repaired-reason-annotation = В описании вида аннотации нет обязательного параметра, или он повреждён; аннотация всё же показана.
# A number that is a whole text: the language gives it its sign.
number-plain = { NUMBER($value) }
number-percent = { NUMBER($value) } %
number-degrees = { NUMBER($value) }°
length-size-mm = { NUMBER($w) } × { NUMBER($h) } мм
length-size-in = { NUMBER($w) } × { NUMBER($h) }"
length-size-pt = { NUMBER($w) } × { NUMBER($h) } пт
length-each-mm = { NUMBER($v) } мм с каждой стороны
length-each-in = { NUMBER($v) }" с каждой стороны
length-each-pt = { NUMBER($v) } пт с каждой стороны
margins-across-mm = слева { NUMBER($left) } · справа { NUMBER($right) } мм
margins-across-in = слева { NUMBER($left) }" · справа { NUMBER($right) }"
margins-across-pt = слева { NUMBER($left) } · справа { NUMBER($right) } пт
margins-down-mm = сверху { NUMBER($top) } · снизу { NUMBER($bottom) } мм
margins-down-in = сверху { NUMBER($top) }" · снизу { NUMBER($bottom) }"
margins-down-pt = сверху { NUMBER($top) } · снизу { NUMBER($bottom) } пт
units-button-mm = Единицы: мм
units-button-in = Единицы: дюймы
units-button-pt = Единицы: пункты
units-mm = Миллиметры
units-in = Дюймы
units-pt = Пункты
pages-all = все страницы
pages-one = страница { $list }
pages-several = страницы { $list }
size-bytes = { $n } байт
size-kb = { NUMBER($v) } кБ
size-mb = { NUMBER($v) } МБ
size-gb = { NUMBER($v) } ГБ
icc-class-scnr = (устройство ввода)
icc-class-mntr = (монитор)
icc-class-prtr = (устройство вывода)
icc-class-link = (DeviceLink)
icc-class-spac = (цветовое пространство)
icc-class-abst = (абстрактный)
icc-class-nmcl = (именованные цвета)
status-display-unknown = Размер экрана неизвестен
status-preview = Экранный просмотр в sRGB
status-preview-own = Экранный просмотр в sRGB по Output Intent
status-color-hdr = Монитор в режиме HDR: не для проверки цвета
status-color-unknown = Профиль монитора неизвестен: показано как sRGB
status-color-none = Нет профиля монитора: показано как sRGB
status-color-unused = Профиль монитора не применён: { $name }
status-color-shared = Профиль монитора: { $name }, для { $display }
status-color-several = Профиль монитора: { $name }, и ещё { $more }
status-color-system = Цвета под монитор переводит система
status-color-made = Профиль монитора по его собственным данным
status-color-profile = Профиль монитора: { $name }
status-color-own = собственные данные монитора
status-simulation = Профиль печати: { $profile } вместо Output Intent
status-simulation-built-in = Профиль печати: { $profile } вместо { info-simulation-built-in }
status-profiles-ignored = Встроенные профили CMYK не учитываются
status-drawing = Отрисовка…
status-stopped = Отрисовка остановлена
status-unfinished = Страница отрисована не полностью, мелких деталей может не быть видно
status-opening = Открытие…
status-changed = Изменён на диске
status-reloading = Чтение новой версии файла…
status-gone = Не найден на диске
status-waiting-file = Ожидание: файл ещё записывается…
# Two files that blink: before the link.
status-blink-waits = Мигание ждёт «{ $name }»
# Linked windows: after the page and the file's state.
status-linked = Связано: { $name }
status-linked-many = Связано окон: { $count }
status-linked-alone = Связано, двигается отдельно
status-linked-no-page = Страницы { $page } здесь нет
status-linked-before = Перед первой страницей ничего нет
save-done = Сохранено: { $name }
status-back = Оборотная сторона
status-mirrored = Зеркальное отражение
status-turned = Поворот { NUMBER($degrees) }°
status-inks-some = Краски: { $shown } из { $all }
status-inks-alone = Только { $ink }
status-inks-alone-black = Только { $ink }, чёрным
status-inks-recolored = , цвета красок изменены
status-inks-kinds = , виды красок изменены
status-inks-opacity = , укрывистость красок изменена
status-inks-order = , порядок наложения изменён
status-inks-substrate = , материал изменён
status-inks-file = , вид красок из файла
status-inks-host = , вид красок от другой программы
status-inks-method = , вид красок по способу печати
status-layers-configuration = Конфигурация слоёв: { $name }
status-layers-changed = Изменена видимость слоёв: { $changed }
status-layers-alone = Только «{ $layer }»
status-layers-all = Показаны все слои
status-left-out = Часть страницы скрыта
status-coverage = Сумма красок больше { NUMBER($limit) } %
status-coverage-wait = Сумма красок: ещё не проверено
status-coverage-checking = Сумма красок больше { NUMBER($limit) } %: проверка с разрешением { $ppi } ppi, выполнено { NUMBER($n) } %
status-coverage-shown = Сумма красок больше { NUMBER($limit) } %, разрешение { $ppi } ppi
status-coverage-view = Сумма красок больше { NUMBER($limit) } %, разрешение экрана
status-break = Обрыв в светах: точка меньше { NUMBER($dot) } %
status-break-wait = Обрыв в светах: ещё не проверено
status-break-nothing = Обрыв в светах: при минимальной точке меньше 0,8 % отметок нет
status-differences-looking = Поиск отличий: { NUMBER($n) } %
status-differences-none = В показанных красках отличий нет
status-differences-failed = Не удалось сравнить страницу
status-differences-large = Страница слишком велика для сравнения
status-overlap = Оверпринт
status-overlap-wait = Оверпринт: ещё не проверено
status-overlap-few = Оверпринт: показано меньше { $number ->
    [one] { $number } краски
   *[other] { $number } красок
}
status-overlap-closed = Оверпринт: в списке выключены все строки
status-flexo = { check-view-flexo }: минимальная точка { NUMBER($dot) } %, на оттиске { NUMBER($prints) } %
status-flexo-none = { check-view-flexo }: без минимальной точки
status-flexo-wait = { check-view-flexo }: ещё не показана
status-flexo-curve = { check-view-flexo }: по кривой { $file }
status-flexo-plain = , без компенсации
status-flexo-dot = , минимальная точка { NUMBER($dot) } %
status-flexo-nodot = , без минимальной точки
status-flexo-at = , на оттиске { NUMBER($prints) } %
status-misregistration = { check-view-misregistration }: до { NUMBER($d) } { misregistration-unit }
status-misregistration-small = { check-view-misregistration }: до { NUMBER($d) } { misregistration-unit }, в этом масштабе меньше пикселя
status-misregistration-wait = { check-view-misregistration }: ещё не показана
status-repeat = { command-repeat-on }: { $box ->
    [ink] { $shape ->
        [yes] по контуру краски «{ $ink }»
       *[no] по габаритам краски «{ $ink }»
    }
    [bleed] по BleedBox
    [crop] по CropBox
    [media] по MediaBox
    [custom] по своей рамке
   *[trim] по TrimBox
}{ $trim ->
    [yes] , обрезка печатной формы
   *[no] {""}
}{ $overhang ->
    [yes] , нахлёст
   *[no] {""}
}{ $copies ->
    [vertical] , только сверху и снизу
    [horizontal] , только слева и справа
   *[all] {""}
}{ $stagger ->
    [yes] , высечка по контуру
   *[no] {""}
}
status-repeat-wait = { command-repeat-on }: ещё не показана
layers-configuration = Конфигурация
layers-configuration-default = По умолчанию
layers-configuration-unnamed = Конфигурация { $n }
layers-configuration-cut = … и другие, не прочитаны
layers-printed = Слои как в печати
layers-printed-mark = Показано сейчас
layers-differs = Слои, которые при печати включены или выключены не так, как при открытии файла ({ $n }): { $names }.
layers-differs-configuration = Слои, которые при печати включены или выключены не так, как задано в этой конфигурации ({ $n }): { $names }.
layers-none = В этом документе нет слоёв.
layers-info-refused = Не удалось прочитать слои: { read-why }
layers-refused = Не удалось прочитать слои: { read-why }. Показано всё содержимое.
layers-all = Показать все слои
layers-outside = Нет в списке слоёв файла ({ $n })
layers-show = Показать «{ $layer }»
layers-hide = Скрыть «{ $layer }»
layers-shown-locked = { $layer }: заблокирован в файле
layers-prints = Печатается
layers-not-printed = Не печатается
layers-shown = Показан
layers-alone-mark = Показан только этот слой
layers-kept-off = { $number ->
        [1] Не печатается слой:
       *[other] Не печатаются слои:
    }
layers-kept-off-name = «{ $layer }»
layers-kept-off-why = { $number ->
        [1] Так задано в самом файле, и здесь он не показан.
       *[other] Так задано в самом файле, и здесь они не показаны.
    }
layers-kept-off-open = Открыть «Объекты»
layers-kept-off-mark = Показаны не все слои
layers-kept-off-mark-tip = Показаны не все слои: те, что выключены в самом файле, перечислены в «Сообщениях».
layers-locked = Заблокирован в файле
layers-inert = Всегда виден и печатается: видимость этого слоя не переключается
layers-default-on = по умолчанию в файле включён
layers-default-off = по умолчанию в файле выключен
layers-default-on-configuration = в этой конфигурации включён
layers-default-off-configuration = в этой конфигурации выключен
layers-step = Технологическая операция: { $step }
layers-hidden-with = Скрыт вместе со слоем «{ $layer }»
layers-set = Один из группы: если его показать, скроются { $others }
layers-fold = Свернуть «{ $layer }»
layers-unfold = Развернуть «{ $layer }»
layers-fold-outside = Свернуть слои, которых нет в списке слоёв файла
layers-unfold-outside = Развернуть слои, которых нет в списке слоёв файла
inks-all = Все краски
inks-alone-key = { $ink } · клавиша { $key }: только она
inks-all-key = Все краски{ $all ->
        [none] {""}
       *[other] : клавиша { $all }
    }{ $step ->
        [none] {""}
       *[other] { $both ->
            [true] . По одной: клавиши «{ $step }» и «{ $previous }»
           *[other] . По одной: клавиша «{ $step }»
        }
    }
inks-hide = Скрыть «{ $ink }»
inks-show = Показать «{ $ink }»
inks-not-on-page = Нет на странице { $page }
inks-black = Одну краску показывать чёрным
ink-moved = { $ink }, { $place } из { $count }
meter-hint = Щелчок: точка · Shift-щелчок: ещё одна · Нажать и вести: замер под курсором · Правый щелчок: сброс
meter-hint-area = Перетаскивание: область · Правый щелчок: сброс
meter-hint-deeper = Щелчок: точка · Shift-щелчок: ещё одна · Нажать и вести: замер под курсором · Alt: лупа
meter-hint-area-deeper = Перетаскивание: область · Alt: лупа
meter-mode = Что замерять
meter-mode-points = Точки
meter-mode-area = Область
meter-covered-mm = { NUMBER($a) } мм²
meter-covered-in = { NUMBER($a) } дюйм²
meter-covered-pt = { NUMBER($a) } пт²
meter-total-short = Сумма, %
meter-total-area-short = Площадь запечатки
meter-total-mean-short = Сумма красок, средняя
meter-total-max-short = Сумма красок, максимум
meter-area-mm = Область { NUMBER($w) } × { NUMBER($h) } мм
meter-area-in = Область { NUMBER($w) } × { NUMBER($h) }"
meter-area-pt = Область { NUMBER($w) } × { NUMBER($h) } пт
meter-capped-ppi = Замер с разрешением { $ppi } ppi: область слишком велика для { $set } ppi
meter-more = + ещё { $n }
meter-file = Файл
meter-print = Оттиск
meter-file-only = Есть в файле, но не на оттиске
meter-moved = Со сдвигом красок, как на экране
meter-layers = Слои не как в печати
meter-original = Исходные
meter-converted-short = Пересчёт
meter-converted = Пересчитано по встроенному профилю объекта:
meter-converted-unnamed = Пересчитано по встроенному профилю объекта
meter-converted-file = Пересчитано по встроенному профилю из файла:
meter-converted-mixed = Пересчитано с учётом встроенных профилей CMYK. Цвета здесь смешаны прозрачностью, поэтому исходных значений нет.
meter-converted-mixed-short = Пересчитано с учётом встроенных профилей CMYK
check-group-find = Поиск
check-group-simulate = Имитация
check-view-coverage = Сумма красок
    .menu = Сумма красок
coverage-over = Сумма красок больше
over-note = Проверка с разрешением экрана, { $ppi } ppi: места мельче двух пикселей могут быть видны только при увеличении.
coverage-measured = С разрешением Инкспектора, { $ppi } ppi
coverage-note-checking = Проверка всей страницы с разрешением { $ppi } ppi: выполнено { NUMBER($n) } %. Пока она идёт, отметки показаны с разрешением экрана, { $view } ppi.
coverage-note-shown = Вся страница проверена с разрешением { $ppi } ppi.
coverage-note-not = С разрешением { $ppi } ppi страница не проверена. Отметки показаны с разрешением экрана, { $view } ppi: места мельче двух пикселей могут быть видны только при увеличении.
coverage-note-repeat = Пока включена проверка «{ command-repeat-on }», отметки показаны с разрешением экрана, { $view } ppi.
check-view-barcodes = Штрихкоды
    .menu = Штрихкоды
codes-wait = Ожидание…
codes-percent = { NUMBER($n) } %
codes-stopped = { NUMBER($n) } %, остановлено
codes-count = { $number ->
        [one] { $number } код
        [few] { $number } кода
       *[many] { $number } кодов
    }
codes-failed = Не закончено из-за ошибки
codes-wrong = , с ошибками: { $n }
codes-stop = Остановить
codes-find = Найти на странице
codes-page = Страница { $page }
codes-unread = Похоже на штрихкод, не считывается
codes-all = Все { $n }
codes-first = Первые { $n }
codes-copy = Копировать
codes-reading = Считывание…
codes-none-frame = Штрихкод не найден
codes-layers-off = Скрыто слоёв в этом окне: { $n }
codes-frame = Рамка
codes-popups = Подписи на странице
codes-page-pick = Сразу вся страница
code-content = Данные
code-more = … и ещё { $n } символов
code-digit = Контр.{ "\u00A0" }цифра
code-right = верна
code-wrong = { $found }, а нужно { $expected }
code-character = Контр.{ "\u00A0" }знак
code-no-scan = неверен: код не считывается
code-fault = Ошибка
code-parts = Составные части
code-cut = обрывается на «{ $text }»
code-ink = Краска
code-hidden = { " " }(скрыта)
code-quiet = Свободная зона
code-quiet-taken = занята
code-turned = Повёрнут
gs1-00 = Код транспортной упаковки (SSCC)
gs1-01 = Номер товара (GTIN)
gs1-10 = Номер партии
gs1-11 = Дата изготовления
gs1-13 = Дата упаковки
gs1-15 = Лучше использовать до
gs1-16 = Реализовать до
gs1-17 = Годен до
gs1-21 = Серийный номер
gs1-30 = Количество
gs1-310 = Масса нетто, кг
gs1-400 = Номер заказа покупателя
status-frame-wait = Штрихкод: ожидание…
status-frame-reading = Штрихкод: считывание…
status-frame-none = Штрихкод: не найден
status-frame-unread = Штрихкод: похоже на код, не считывается
status-codes = Штрихкоды: { $number }
status-codes-wrong = , с ошибками: { $n }
status-codes-unread = , не считано мест: { $number }
check-view-break = Обрыв в светах
    .menu = Обрыв в светах
break-dot = Точка меньше
look-color = Цвет отметки
look-red = Красный
look-green = Зелёный
look-blue = Синий
look-magenta = Пурпурный
look-orange = Оранжевый
look-cyan = Голубой
look-brown = Коричневый
look-fading = Приглушение
mode-images = Рамки изображений
break-note = Проверка с разрешением экрана, { $ppi } ppi, без сглаживания краёв. Когда лист виден целиком, тонкая полоска может остаться незамеченной: увеличьте изображение. Тон меньше 0,4 % или отличающийся от минимальной точки меньше чем на 0,4 % может быть не отмечен.
break-wait = Видимая часть страницы ещё не проверена.
check-view-overlap = Оверпринт
    .menu = Оверпринт
overlap-note = Проверка с разрешением экрана, { $ppi } ppi, без сглаживания краёв. Линия в один пиксель может оказаться просто стыком объектов с оверпринтом или узким зазором между ними. Увеличьте изображение: настоящее наложение станет шире, и его можно измерить инструментом «{ tool-view-tape }». Внутри растровых изображений полоска тоньше пикселя может остаться незамеченной. Тон меньше 0,4 % не учитывается.
overlap-note-number = В пикселе учитываются краски всех объектов, края которых на него попадают. Поэтому на границе двух участков может появиться линия в один пиксель с завышенным числом красок, а в узком треппинге рядом с ещё одной краской может быть учтена и она. Внутри растровых изображений и в мелком тексте, наоборот, краска может быть пропущена. Увеличьте изображение, чтобы увидеть точнее.
overlap-any = Любое число красок
overlap-unit = { $number ->
        [one] краска
        [few] краски
       *[many] красок
    }
overlap-add = Добавить число красок
overlap-number = Число красок
overlap-remove = Удалить строку
overlap-show = Отмечать эти места
overlap-hide = Не отмечать эти места
overlap-picker = { check-view-overlap.menu }: { $number } { $number ->
        [one] краска
        [few] краски
       *[many] красок
    }
overlap-picker-any = { check-view-overlap.menu }: любое число красок
coverage-picker = { check-view-coverage.menu }
break-picker = { check-view-break.menu }
gauge-picker = { tool-view-gauge }
repeat-picker = { command-repeat-on }: линии стыка
check-view-flexo = Имитация флексопечати
    .menu = { check-view-flexo }
flexo-dot = Минимальная точка
flexo-prints = На оттиске
flexo-range = Граница растискивания
flexo-graph = График
flexo-graph-name = Тон на оттиске в зависимости от тона в файле
flexo-light = 0–20 %
flexo-whole = 0–100 %
flexo-file = в файле
flexo-print = на оттиске
flexo-holds = Действует на все показанные краски, которые печатаются.
flexo-note = Примерный вид светов на оттиске, это не цветопроба. Краски, которые печатаются офсетом, здесь тоже теряют света. Показано без сглаживания краёв. Не подходит для уже растрированных файлов.
flexo-load = Загрузить кривую…
flexo-nofile = кривая не загружена
flexo-remove = Удалить кривую
flexo-reading = чтение { $file }…
flexo-wanted = Нужна кривая самого печатного процесса, а не кривая компенсации для печатных форм.
flexo-compensated = Формы с компенсацией
flexo-weakens = Эта кривая в основном уменьшает тон. Возможно, это кривая компенсации для печатных форм или в файле записан прирост, а не тон на оттиске?
flexo-newer = Возможно, файл записан в более новой версии формата, чем поддерживает View. Проверьте кривую по графику.
flexo-changed = Файл изменился после загрузки.
flexo-again = Загрузить заново
flexo-gone = Файла на прежнем месте нет. Действует ранее загруженная кривая.
flexo-common = Общая
flexo-none = Без кривой
flexo-past = В файле есть ещё кривая для канала после Black. View не знает, для какой она краски, и не применяет её.
break-curve = Минимальная точка взята из кривой { $file }, загруженной в проверке «{ check-view-flexo }».
break-curve-inks = Если по своей кривой краска начинает печататься с более плотного тона, она отмечается до этого тона.
check-view-misregistration = Имитация неприводки
    .menu = { check-view-misregistration }
misregistration-apart = Неприводка до
misregistration-unit = { $unit ->
    [in] "
    [pt] пт
   *[mm] мм
}
misregistration-between = { $unit ->
    [in] Между двумя красками: при допуске ±0,004" на краску укажите 0,008.
    [pt] Между двумя красками: при допуске ±0,28 пт на краску укажите 0,57.
   *[mm] Между двумя красками: при допуске ±0,1 мм на краску укажите 0,2.
}
misregistration-again = Другой вариант
misregistration-several = просмотрите с десяток вариантов
misregistration-measure = Ширину треппинга измерьте инструментом «{ tool-view-tape }».
misregistration-small = При этом масштабе сдвиг меньше пикселя: увеличьте место стыка красок.
misregistration-one = Показана только одна краска: неприводку не увидеть.
repeat-note = Просвет меньше одного-двух пикселей экрана не виден: увеличьте место стыка.
repeat-by = Раппорт
repeat-box = { $box ->
    [bleed] BleedBox
    [crop] CropBox
    [media] MediaBox
    [custom] Своя рамка
    [ink] По краске…
   *[trim] TrimBox
}
repeat-drag = перетащите стороны
repeat-file-box = Рамка из файла
repeat-width = Ширина
repeat-height = Высота
repeat-drag-hint = Перетащите стороны рамки в окне.
repeat-copies = Копии
repeat-copy = { $copies ->
    [vertical] Сверху и снизу
    [horizontal] Слева и справа
   *[all] Со всех сторон
}
repeat-trim = Обрезка печатной формы
repeat-overhang = Нахлёст
repeat-sides = Слева и справа
repeat-ends = Сверху и снизу
repeat-too-large = Больше, чем допускает рамка: здесь форма не обрезана.
repeat-one-way = С этой стороны копии не стыкуются.
repeat-trimmed = С этой стороны печатные формы обрезаны и стоят встык.
repeat-absent = нет в файле
repeat-outside = выходит за CropBox
repeat-stagger = Высечка по контуру
repeat-die = Контур высечки
repeat-die-none = Нет технической краски: в разделе «{ panel-view-inks }» выберите для краски с контуром высечки вид «Техническая».
repeat-die-reading = Чтение контура высечки…
repeat-die-open = В краске «{ $ink }» на этой странице нет замкнутого контура: копии не вырезаны.
repeat-die-failed = Не удалось прочитать контур высечки: { $reason }
repeat-lines = Линии стыка
repeat-faults = Ошибки раскладки
repeat-ink = Краска
repeat-ink-use = Рамка
repeat-ink-box = По габаритам
repeat-ink-shape = По контуру
repeat-step-width = Шаг по ширине
repeat-step-height = Шаг по высоте
repeat-ink-reading = Чтение краски «{ $ink }»…
repeat-ink-empty = В краске «{ $ink }» на этой странице нет ничего размером от 1 мм.
repeat-ink-outside = Краска «{ $ink }» здесь выходит за CropBox.
repeat-ink-open = В краске «{ $ink }» на этой странице нет замкнутого контура: копии стыкуются по габаритам.
repeat-ink-failed = Не удалось прочитать краску «{ $ink }»: { $reason }
magnifier-hint = Перетаскивание: увеличить область · Щелчок: увеличить · Правый щелчок: уменьшить · Пробел или средняя кнопка: Рука
tape-hint = Два щелчка · Правая кнопка: сдвиг · Shift: 45° · { $key }: без привязки · Esc: сброс
tape-hint-deeper = Два щелчка · Правая кнопка: сдвиг · Shift: 45° · { $key }: без привязки · Alt: лупа
tape-snap = Привязка к краям
tape-sizes = Ширина и высота
tape-ends = Координаты концов
tape-clockwise = Угол по часовой стрелке
tape-distance-mm = Расстояние { NUMBER($d) } мм
tape-distance-in = Расстояние { NUMBER($d) }"
tape-distance-pt = Расстояние { NUMBER($d) } пт
tape-angle = Угол { NUMBER($a) }°
tape-size-mm = Ширина { NUMBER($w) } мм · Высота { NUMBER($h) } мм
tape-size-in = Ширина { NUMBER($w) }" · Высота { NUMBER($h) }"
tape-size-pt = Ширина { NUMBER($w) } пт · Высота { NUMBER($h) } пт
tape-from-mm = От { NUMBER($x) }; { NUMBER($y) } мм
tape-from-in = От { NUMBER($x) }; { NUMBER($y) }"
tape-from-pt = От { NUMBER($x) }; { NUMBER($y) } пт
tape-to-mm = До { NUMBER($x) }; { NUMBER($y) } мм
tape-to-in = До { NUMBER($x) }; { NUMBER($y) }"
tape-to-pt = До { NUMBER($x) }; { NUMBER($y) } пт
gauge-direction-height = Высота (щелчок — ширина)
gauge-direction-width = Ширина (щелчок — высота)
gauge-height = Высота
gauge-width = Ширина
gauge-angle = Угол
gauge-degrees = градусы
gauge-size = Размер
gauge-sizes = Размеры
gauge-free = Любой
gauge-snap = Привязка к краям
gauge-estimate = Оценка кегля
gauge-hint = Два щелчка или перетаскивание · Shift: поворот · { $key }: без привязки
gauge-hint-deeper = Два щелчка · Shift: поворот · { $key }: без привязки · Alt: лупа
gauge-hint-angle = Два щелчка вдоль строки, третий — высота
gauge-hint-angle-deeper = Два щелчка вдоль строки, третий — высота · Alt: лупа
gauge-larger = Больше страницы
gauge-size-mm = { NUMBER($d) } мм
gauge-size-in = { NUMBER($d) }"
gauge-size-pt = { NUMBER($d) } пт
gauge-keep-mm = Сохранить { NUMBER($d) } мм
gauge-keep-in = Сохранить { NUMBER($d) }"
gauge-keep-pt = Сохранить { NUMBER($d) } пт
gauge-name = Имя
gauge-remove = Удалить
gauge-height-mm = Высота { NUMBER($d) } мм
gauge-height-in = Высота { NUMBER($d) }"
gauge-height-pt = Высота { NUMBER($d) } пт
gauge-height-near-mm = Высота { NUMBER($d) } ± { NUMBER($e) } мм
gauge-height-near-in = Высота { NUMBER($d) } ± { NUMBER($e) }"
gauge-height-near-pt = Высота { NUMBER($d) } ± { NUMBER($e) } пт
gauge-width-mm = Ширина { NUMBER($d) } мм
gauge-width-in = Ширина { NUMBER($d) }"
gauge-width-pt = Ширина { NUMBER($d) } пт
gauge-width-near-mm = Ширина { NUMBER($d) } ± { NUMBER($e) } мм
gauge-width-near-in = Ширина { NUMBER($d) } ± { NUMBER($e) }"
gauge-width-near-pt = Ширина { NUMBER($d) } ± { NUMBER($e) } пт
gauge-slant-mm = Размер { NUMBER($d) } мм
gauge-slant-in = Размер { NUMBER($d) }"
gauge-slant-pt = Размер { NUMBER($d) } пт
gauge-slant-near-mm = Размер { NUMBER($d) } ± { NUMBER($e) } мм
gauge-slant-near-in = Размер { NUMBER($d) } ± { NUMBER($e) }"
gauge-slant-near-pt = Размер { NUMBER($d) } ± { NUMBER($e) } пт
gauge-at-mm = { NUMBER($d) } мм под углом { NUMBER($a) }°
gauge-at-in = { NUMBER($d) }" под углом { NUMBER($a) }°
gauge-at-pt = { NUMBER($d) } пт под углом { NUMBER($a) }°
gauge-fraction = { NUMBER($d) }"
gauge-fraction-mm = { NUMBER($d) }" · { NUMBER($m) } мм
gauge-note = Откуда взят размер
# `$font` stands first: a font without a name is `gauge-font-unnamed` followed by the message with
# `$font` empty.
gauge-letter = { $font }, { NUMBER($size) } пт
gauge-letter-loose = { $font } (не встроен), { NUMBER($size) } пт
gauge-x-height-mm = Высота строчных { NUMBER($d) } мм
gauge-x-height-in = Высота строчных { NUMBER($d) }"
gauge-x-height-pt = Высота строчных { NUMBER($d) } пт
gauge-cap-height-mm = Высота прописных { NUMBER($d) } мм
gauge-cap-height-in = Высота прописных { NUMBER($d) }"
gauge-cap-height-pt = Высота прописных { NUMBER($d) } пт
gauge-font-unnamed = шрифт без имени
gauge-type-both = Кегль ≈ { NUMBER($c) } пт по прописным, { NUMBER($x) } пт по строчным
gauge-type-x = Кегль ≈ { NUMBER($x) } пт по строчным
inks-opaque-tip = Кроющая: закрывает краски, напечатанные раньше
inks-semi-opaque-tip = Полукроющая, { NUMBER($percent) } %: закрывает краски, напечатанные раньше, на { NUMBER($percent) } %
inks-technical-tip = Техническая: не печатается, показана поверх всех красок
inks-varnish-tip = Лак: показан поверх всех красок полупрозрачным
inks-reset-order = Вернуть порядок наложения
ink-details-method = Способ печати
ink-details-step = Технологическая операция
ink-details-step-partly = { $steps }; есть и вне операций
ink-details-alternate = Альтернативный цвет
ink-details-definitions = Описания в файле
ink-details-definitions-value = разных: { $n }
ink-details-solidity = Укрывистость
ink-details-ink-list = Список красок
ink-details-order = Порядок наложения
ink-details-dropped = Не показана на страницах
ink-details-all = все краски
ink-details-refused = Не удалось прочитать краски файла: { read-why }
ink-details-color = Цвет
ink-details-screening = Растрирование
ink-details-angle = Угол растра
ink-details-ruling = Линиатура
ink-details-dot = Форма растровой точки
ink-details-pages = Страницы
ink-details-rest = остальные объекты: не задано
ink-details-ruling-value = { NUMBER($ruling) } lpi
ink-details-angle-value = { NUMBER($angle) }°
screen-default = по умолчанию
screen-threshold = растр по пороговой матрице
screen-type = растр типа { $type }
screen-function = форма точки задана функцией
screen-unread = не прочитан
source-file = из файла
source-file-value = из файла, { NUMBER($value) }
source-host = от другой программы
source-host-value = от другой программы, { NUMBER($value) }
source-default = по умолчанию
source-changed = изменено
source-differ = в файле значения различаются
source-method = по способу печати
method-not-set = Не задан
method-brings-not-set = Не задано
picker-new = Новый
picker-current = Текущий
picker-reset = Сбросить
picker-cancel = Отмена
picker-ok = ОК
picker-rgb = RGB
picker-lab = Lab
picker-field = Насыщенность и яркость
picker-saturation = Насыщенность
picker-value = Яркость
picker-hue = Цветовой тон
picker-kind = Вид краски
picker-order = Наложение
picker-opacity = Укрывистость
picker-opacity-value = { NUMBER($percent) } %
ink-opacity-range = От 1 до 99 %. Если краска ничего не закрывает, выберите вид «Обычная», если закрывает всё — «Кроющая».
picker-method = Способ печати
picker-manage-methods = Способы печати…
picker-ready = Готовые цвета
picker-opens = Открывает окно выбора цвета
picker-earlier = Наложить раньше
picker-later = Наложить позже
picker-place = { $place } из { $count }
kind-normal = Обычная
kind-opaque = Кроющая
kind-semi-opaque = Полукроющая
kind-technical = Техническая
kind-varnish = Лак
inks-substrate = Материал: { $kind ->
    [clear] { substrate-clear }
    [metallized] { substrate-metallized }
   *[paper] { substrate-paper }
}
inks-substrate-tip = Запечатываемый материал
substrate-paper = Бумага или картон
substrate-clear = Прозрачная плёнка
substrate-metallized = Металлизированная плёнка
picker-substrate = Материал

error-command-id = Недопустимое имя команды «{ $id }» из { $source }: нужны слова из a–z и 0–9 через точку.
error-command-taken = Команда «{ $id }» из { $second } уже есть в { $first }.
error-command-chord = Сочетание клавиш { $chord } команды «{ $id }» уже занято командой «{ $taken }».
error-command-schema = Неверное описание команды «{ $id }»: { $which } должны быть объектом, а не «{ $type }».
error-command-unknown = Команды «{ $id }» нет.
error-command-settings = Команда «{ $id }» не приняла параметры: { $reason }.
error-command-output = Не удалось передать результат команды «{ $id }»: { $reason }.
error-command-panicked = Внутренняя ошибка команды «{ $id }»: { $message }.
error-command-window = Для команды «{ $id }» нужно открытое окно.
error-command-reserved = Сочетание клавиш { $chord } команды «{ $id }» занято системными меню.
error-keys-refused = Клавиши { $keys } нельзя назначить для «{ $row }».
error-keys-taken = Клавиши { $keys } уже заняты: «{ $taken }».
error-keys-unknown = Нет такой команды, набора или клавиши: «{ $what }».
error-keys-ready = Готовый набор клавиш нельзя переименовать, удалить или экспортировать.
error-keys-read = Не удалось прочитать { $file }: файла нет, или у View нет к нему доступа.
error-keys-large = Файл { $file } слишком велик для набора клавиш.
error-keys-form = { $file } — не набор клавиш, сохранённый в { $app }.
error-keys-newer = Файл { $file } сохранён более новой версией { $app }. Обновите программу, чтобы его импортировать.
error-keys-write = { $reason ->
    [Kept] { save-kept }
   *[other] Не удалось сохранить набор клавиш: { $reason }
}
error-panel-unknown = Панели «{ $id }» нет.
error-tool-unknown = Инструмента «{ $id }» нет.
error-tool-unavailable = Инструмент «{ $id }» сейчас недоступен.
error-command-unavailable = Команда «{ $id }» сейчас недоступна.
error-tool-gate = Расширение «{ $source }» задаёт условие доступности для инструмента «{ $id }», которого в нём нет.
error-check-unknown = Проверки «{ $id }» в разделе «Контроль качества» нет.
error-arrangement-read = Не удалось прочитать сохранённое расположение панелей: { $reason }.
error-panel-context = Панель «{ $panel }» из { $source } открывается вместе с инструментом «{ $context }», а его нет ни в одном расширении.
error-panel-place = Панель «{ $panel }» из { $source } не может занять место списка на панели «Объекты»: оно одно на всю программу, и отдельно установленным расширениям его занимать нельзя.
error-point-name = Недопустимое имя «{ $name }» ({ $point }) из { $source }: нужны слова из a–z и 0–9 через точку.
error-point-taken = Имя «{ $name }» ({ $point }) из { $second } уже занято в { $first }.
error-extension-taken = Расширение с именем «{ $name }» уже есть.
error-extension-off = Расширение «{ $id }» выключено.
error-extension-unavailable = { $reason }
error-extension-stopped = Расширение «{ $id }» остановлено, несохранённые данные в нём могли быть потеряны. Если это повторится, выключите его в настройках, на вкладке «Расширения». Причина: { $reason }
error-attendant-stopped = «{ $id }» не работает до перезапуска программы: { $reason }
error-extension-outside = Расширение «{ $id }» использует имя «{ $name }», на которое не имеет права.
error-extension-failed = Ошибка расширения «{ $id }»: { $reason }.
error-format-failed = Не удалось прочитать файл в формате «{ $format }»: { $reason }.
error-format-differs = При повторном чтении в документе оказались другие страницы или краски. Обновите документ.
error-beside-changed = Файл «{ $name }» изменился после открытия документа. Обновите документ.
error-beside-kind = Файл «{ $name }» не относится к формату «{ $format }».
error-beside-many = В одном документе может быть не больше { $number } файлов.
error-beside-open = Файл «{ $name }» уже открыт в этом документе.
error-beside-refused = Не удалось прочитать файл «{ $name }»: { $reason }.
error-format-pdf =
    { $why ->
        [damaged] Не удалось открыть PDF, созданный из файла «{ $name }» (формат «{ $format }»): { pdf-why-damaged }.
        [encrypted] Не удалось открыть PDF, созданный из файла «{ $name }» (формат «{ $format }»): { pdf-why-encrypted }.
        [bomb] Не удалось открыть PDF, созданный из файла «{ $name }» (формат «{ $format }»): { pdf-why-bomb }. { pdf-why-bomb-advice }
        [large] Не удалось открыть PDF, созданный из файла «{ $name }» (формат «{ $format }»): { pdf-why-large }.
       *[unsupported] Не удалось открыть PDF, созданный из файла «{ $name }» (формат «{ $format }»): { pdf-why-unsupported }.
    }
error-frame-stopped = Считывание остановлено: рамка считана не полностью.
error-open-host =
    { $why ->
        [not-found] Файл «{ $name }» не найден.
        [flatpak] Файл «{ $name }» не найден, или Flatpak не даёт View его увидеть. Откройте файл через «{ view-open }» или из файлового менеджера.
        [changed] Файл «{ $name }» изменился, пока View его читал. Откройте его ещё раз.
        [expired] У View больше нет доступа к файлу «{ $name }». Откройте его ещё раз из той программы, из которой открывали.
        [refused] Программа, из которой открыт файл «{ $name }», не передала его: { $message }.
        [io] Не удалось прочитать файл «{ $name }»: { $message }.
       *[other] Не удалось прочитать файл «{ $name }».
    }
error-open-pdf =
    { $why ->
        [damaged] Не удалось открыть «{ $name }»: { pdf-why-damaged }.
        [encrypted] Не удалось открыть «{ $name }»: { pdf-why-encrypted }.
        [bomb] Не удалось открыть «{ $name }»: { pdf-why-bomb }. { pdf-why-bomb-advice }
        [large] Не удалось открыть «{ $name }»: { pdf-why-large }.
        [memory] Не удалось открыть «{ $name }»: { pdf-why-memory }.
        [memory-beside] Не удалось открыть «{ $name }»: { pdf-why-memory-beside }.
       *[unsupported] Не удалось открыть «{ $name }»: { pdf-why-unsupported }.
    }
pdf-why-damaged = файл повреждён, или это не PDF
pdf-why-encrypted = файл зашифрован, а такие файлы пока не поддерживаются
pdf-why-unsupported = в файле есть то, что пока не поддерживается
pdf-why-bomb = файл не укладывается в ограничения защиты от PDF-бомб
pdf-why-large = файл слишком большой или слишком сложный
pdf-why-memory = файл слишком большой, этому компьютеру не хватит памяти
pdf-why-memory-beside = пока открыты другие файлы, этому компьютеру не хватит памяти
read-why =
    { $why ->
        [feature] в файле есть то, что пока не поддерживается
        [damaged] данные повреждены
        [complex] файл слишком большой или слишком сложный
        [objects] список объектов не составлен
       *[other] { $reason }
    }
pdf-why-bomb-advice = Если вы доверяете файлу, отключите защиту на панели «{ panel-view-debug }» (её включает флажок «{ command-app-debug }» в настройках, на вкладке «{ settings-tab-log }»), откройте файл ещё раз и снова включите защиту.
error-structure-read = Не удалось прочитать страницу: { read-why }.
error-file-reveal = Не удалось показать файл в файловом менеджере. Файл: { $path }
error-licenses-open = Не удалось открыть список лицензий. Файл: { $path }
error-window-closed = Документ закрыт, поэтому с файлом «{ $name }» ничего не сделано.
error-window-closed-several = Документ закрыт, поэтому с выбранными для него файлами ({ $number }) ничего не сделано.
error-window-another = Файл «{ $name }» выбран для документа, который в этом окне уже не открыт, поэтому ничего не сделано.
error-window-another-several = Файлы ({ $number }) выбраны для документа, который в этом окне уже не открыт, поэтому ничего не сделано.
error-page-picture = Не удалось создать изображение страницы: { $reason }.
error-save-open = Не сохранено: файл { $name } открыт в { $app }. Выберите другое имя.
# Последний шаг сохранения не удался, новый файл оставлен: { $name } — нужное имя, { $file } — имя оставленного файла, { $kind } — причина от системы.
save-kept = Не удалось сохранить файл под именем «{ $name }»: { $kind }. Всё сохранённое — в той же папке, в файле «{ $file }»: переименуйте его в «{ $name }».
error-open-empty = В документе «{ $name }» нет страниц.
error-open-command = Файл «{ $name }» можно открыть, только если он лежит в папке на этом компьютере.
error-open-path = Не удалось открыть «{ $path }»: в имени есть недопустимые символы.
# { $what }: чего не хватает в режиме просмотра на показанной странице; без него — сама страница.
error-draw-page =
    { $what ->
        [outlines]
            { $why ->
                [feature] Эта версия программы не может показать контуры объектов: { $message }.
                [damaged] Не удалось показать контуры объектов: данные страницы повреждены.
                [complex] Не удалось показать контуры объектов: страница слишком большая или слишком сложная.
               *[other] Не удалось показать контуры объектов: { $message }.
            }
        [crosses]
            { $why ->
                [complex] Рамки изображений показаны без крестов: страница слишком большая или слишком сложная.
               *[other] Рамки изображений показаны без крестов: рассчитать кресты не удалось.
            }
       *[page]
            { $why ->
                [feature] Эта версия программы не может показать страницу: { $message }.
                [damaged] Не удалось показать страницу: её данные повреждены.
                [complex] Не удалось показать страницу: она слишком большая или слишком сложная.
               *[other] Не удалось показать страницу: { $message }.
            }
    }
error-draw-empty = На странице нечего показать: { $message }.
error-info-read = Не удалось прочитать сведения о файле: { read-why }.
error-comments-read = Не удалось прочитать аннотации: { read-why }.
error-comments-reading = Аннотации ещё читаются.
error-comments-none = { comments-none }
error-comments-number = В этом файле нет аннотации { $n }.
error-view-empty = { view-empty }
error-ink-unknown = В документе нет краски «{ $ink }».
error-ink-semi-refused = Краску «{ $ink }» нельзя показать полукроющей: ни в файле, ни в способе печати, ни у программы, из которой открыт документ, для неё не задана укрывистость от 1 до 99 %.
error-method-refused = Такое изменение в списке способов печати невозможно.
error-method-unknown = В списке нет способа печати «{ $method }».
error-ink-lab-refused = Не удалось показать цвет Lab краски «{ $ink }»: он не пересчитывается в цвет экрана.
error-layer-unknown = Слоя «{ $layer }» в документе нет, или слои ещё не прочитаны.
error-layer-locked = Слой «{ $layer }» заблокирован в файле: его видимость изменить нельзя.
error-layer-configuration = В документе нет конфигурации слоёв { $n }, или его слои ещё не прочитаны.
error-layer-inert = Слой «{ $layer }» всегда виден и печатается: его видимость не переключается.
error-profiles-none = В файле нет объектов CMYK со встроенным профилем, который отличается от профиля печати.
error-profiles-reading = Профили этого файла ещё неизвестны: файл читается.
error-substrate-lab-refused = Не удалось показать цвет Lab материала: он не пересчитывается в цвет экрана.
error-flexo-prints = Значение «{ flexo-prints }» должно быть не меньше { NUMBER($least) } % (это минимальная точка) и не больше { NUMBER($most) } %: оно должно быть ниже, чем «{ flexo-range }».
error-flexo-range = Значение «{ flexo-range }» должно быть от { NUMBER($least) } % (выше, чем «{ flexo-prints }») до 100 %.
error-areas-points = В областях { $points } точек. Можно не больше { $most }.
error-overlap-inks = Число красок должно быть от 2 до 999; «4+» — это четыре и больше.
error-overlap-twice = В списке уже есть строка «{ $inks }».
error-overlap-none = В списке нет строки «{ $inks }».
error-flexo-none = Сейчас это значение ни на что не влияет: минимальная точка равна 0 или не меньше, чем «{ flexo-range }».
error-flexo-read = Не удалось прочитать { $file }: файла нет, или у View нет к нему доступа.
error-flexo-form = Формат файла { $file } не распознан, и это не текст в UTF-8. Сохраните кривую как CSV в UTF-8.
error-flexo-xml = { $file }: кривые в XML не поддерживаются. Сохраните кривую как CSV.
error-flexo-short = { $file } записан в старом кратком формате, который View пока не поддерживает. Запишите точки кривой в файл CSV.
error-flexo-line = { $file }, строка { $line }: нужны два числа — тон в файле от 0 до 100 % и тон на оттиске от 0 до 105 %.
error-flexo-columns = { $file }, строка { $line }: больше двух столбцов. Кривая одна для всех красок: оставьте только тон в файле и тон на оттиске.
error-flexo-fractions = { $file }: нужны проценты от 0 до 100, а не доли единицы.
error-flexo-damaged = Файл { $file } повреждён: не удалось прочитать точки кривой.
error-flexo-points = В кривой { $file } нет точек, кроме 0 и 100 %.
error-flexo-many = В кривой { $file } больше 1001 точки.
error-flexo-nothing = По кривой { $file } до 50 % ничего не печатается.
error-flexo-first = По кривой { $file } тон ниже { NUMBER($least) } % не печатается: минимальная точка не может быть меньше.
error-flexo-at = Значение «{ flexo-prints }» должно быть от 0,1 до 99,9 %.
error-flexo-own = Краска { $ink } печатается по своей кривой, другую для неё выбрать нельзя.
error-misregistration-apart = Значение «{ misregistration-apart }» должно быть от 0 до { NUMBER($most) } { misregistration-unit }.
error-barcodes-page = В этом документе нет страницы { $page }.
error-barcodes-row = В списке штрихкодов нет строки { $row }.
error-omitted-object = На странице { $page } нет пропущенного объекта с номером { $at }.
error-repaired-defect = На странице { $page } нет исправления с номером { $at }.
error-remarks-place = Для сообщения о файле с номером { $at } место на странице не указано.
error-notes-place = Для технического замечания { $at } на странице { $page } место неизвестно.
error-messages-place = Места с номером { $place } нет, всего мест: { $count }.
error-barcodes-frame-large = Рамка слишком велика. Обведите область поменьше.
error-barcodes-outside = Рамка за пределами страницы.
error-repeat-off = Линии стыка видны, только когда включена проверка «{ command-repeat-on }».
error-repeat-frame = Эту рамку нельзя взять за раппорт: { $reason ->
    [absent] { repeat-absent }
   *[outside] { repeat-outside }
}.
error-repeat-amount = { $what ->
    [overhang] { repeat-overhang }
   *[trim] { repeat-trim }
}: 0 или от { NUMBER($least) } до { NUMBER($most) }{ $unit ->
    [in] "
    [pt] {" "}пт
   *[mm] {" "}мм
}.
error-repeat-die = Краска { $ink } в этом документе не техническая.
error-repeat-die-none = В документе нет технической краски с контуром высечки.
error-repeat-own = Своя рамка должна лежать внутри { $area ->
    [media] MediaBox
   *[crop] CropBox
}, каждая её сторона — не меньше { NUMBER($least) }{ $unit ->
    [in] "
    [pt] {" "}пт
   *[mm] {" "}мм
}.
error-repeat-ink = Краски «{ $ink }» в этом документе нет.
error-repeat-step = { $what ->
    [height] { repeat-step-height }
   *[width] { repeat-step-width }
}: от { NUMBER($least) } до { NUMBER($most) }{ $unit ->
    [in] "
    [pt] {" "}пт
   *[mm] {" "}мм
} для этого контура.
error-repeat-no-shape = На этой странице рамка не построена по контуру краски «{ $ink }».
error-meter-outside = Точка или область за пределами страницы.
error-meter-full = Одновременно можно замерить не больше { $n } точек; щелчок без Shift начинает заново.
error-tape-outside = Конец линии за пределами страницы.
error-gauge-outside = Полоса за пределами страницы.
error-dxf-not = Это не чертёж DXF.
error-dxf-broken = Чертёж повреждён: строка { $line } файла.
error-dxf-broken-at = Чертёж повреждён: байт { $byte } файла. Сохраните чертёж как текстовый (ASCII) DXF.
error-dxf-large = В чертеже слишком много объектов, его файл слишком велик для View или в нём есть имя длиннее 255 знаков.
error-dxf-far = Чертёж больше 70 м или лежит слишком далеко от начала координат.
error-dxf-far-unit = В чертеже не указана единица. В миллиметрах он больше 70 м или лежит слишком далеко от начала координат.
error-dxf-unit = В этом окне нет чертежа DXF без единицы измерения.
error-dxf-unit-large = С такой единицей и масштабом чертёж больше 70 м или лежит слишком далеко от начала координат.
error-dxf-empty = В чертеже нет линий, которые View может показать.

## The built-in printing methods.

method-offset = Офсетная
method-gravure = Глубокая
method-flexo = Флексографская
method-letterpress = Высокая
method-screen = Трафаретная
method-inkjet = Струйная
method-uv-inkjet = УФ-струйная
method-toner = Электрофотографическая, сухой тонер
method-liquid-toner = Электрофотографическая, жидкий тонер
method-thermal-transfer = Термотрансферная

## The timing log

command-log-save = Сохранить журнал отрисовки…
    .description = Сохранить журнал отрисовки с момента запуска программы в файл, по строке на событие: для чтения и сравнения.
command-log-keep = Вести журналы отрисовки файлов
    .description = Вести в папке программы журнал отрисовки для каждого открытого файла: он нужен для отчёта о проблеме. В журнале только время и числа, без имён файлов, путей и текста.
command-log-report = Сохранить отчёт…
    .description = Сохранить отчёт в одном файле zip: журнал отрисовки файла из этого окна и журнал с момента запуска программы, сведения о системе и, по желанию, копия файла.
panel-view-timing = Время отрисовки
panel-timing-intro = Последние действия в этом окне, новые сверху. Время отсчитано от начала действия.
panel-timing-none = Действий пока нет
panel-timing-action = { $command } · { NUMBER($zoom) } % · стр. { $page }
panel-timing-area = Изменён размер области просмотра
panel-timing-times = первый фрагмент { NUMBER($first) } · всё окно { NUMBER($screen) } · чётко { NUMBER($sharp) } · на экране { NUMBER($shown) }
panel-timing-seconds = { NUMBER($value) } с
panel-timing-repeated = повторов: { $count }
panel-timing-overtaken = прервано следующим действием
menu-report-without = Сохранить отчёт без файла…
menu-report-with = Сохранить отчёт с файлом…
error-log-write = { $reason ->
    [Kept] { save-kept }
   *[other] Не удалось сохранить журнал отрисовки: { $reason }
}
error-report-write = { $reason ->
    [Kept] { save-kept }
    [TooLarge] Отчёт не сохранён: файл слишком велик для архива zip. Сохраните отчёт без файла.
   *[other] Не удалось сохранить отчёт: { $reason }
}
error-report-attach = { $reason ->
    [changed] Отчёт не сохранён: файл, который нужно было приложить, в этом окне уже не открыт.
    [empty] Приложить нечего: документ не открыт.
   *[disk] Этот файл нельзя приложить: он открыт не с диска.
}
error-report-picture = { $reason ->
    [count] В отчёт можно добавить не больше { $limit } изображений.
    [size] Файл «{ $name }» не добавлен: он больше { $limit } байт.
    [read] Не удалось прочитать файл «{ $name }».
    [none] Не удалось вставить: в буфере обмена нет изображения.
    [file] В буфере обмена файл: добавьте его кнопкой «Добавить изображения…».
    [paste] Не удалось прочитать изображение из буфера обмена.
    [pixels] Изображение не добавлено: в нём больше { $limit } пикселей.
    [late] Изображение не добавлено: отправка началась раньше, чем оно пришло.
   *[kind] Файл «{ $name }» не добавлен: это не изображение PNG или JPEG.
}
error-report-snapshot = Снимок окна не сделан: документ закрыт или его страница не отрисовалась вовремя.
error-report-large = Размер отчёта — { $size } байт, а страница загрузки принимает не больше { $limit }: уберите изображение или снимок окна.
error-report-service = В этой сборке отправка отчётов отключена: сохраните отчёт как zip и загрузите его на сайте.
error-report-field = { $field ->
    [title] Длина заголовка — от 1 до { $limit } знаков.
   *[description] Длина описания — от 1 до { $limit } знаков.
}
# { $retry }: единица { $number } или `later` без числа.
report-retry = { $retry ->
    [seconds] Попробуйте снова через { $number ->
        [one] { $number } секунду
        [few] { $number } секунды
       *[many] { $number } секунд
    }
    [minutes] Попробуйте снова через { $number ->
        [one] { $number } минуту
        [few] { $number } минуты
       *[many] { $number } минут
    }
    [hours] Попробуйте снова через { $number ->
        [one] { $number } час
        [few] { $number } часа
       *[many] { $number } часов
    }
   *[later] Попробуйте снова позже
}
error-report-refused = Сервер не принял отчёт: { $status } { $error } { $field }. { $message }{ $retry ->
    [none] {""}
   *[other] {" "}{ report-retry } или сохраните отчёт как zip и загрузите его на сайте.
}
error-report-room = отчёт получен, но на сервере сейчас нет места для PDF.
error-report-upload = отчёт получен, но PDF сервер не принял: { $status } { $error }. { $message }{ $retry ->
    [none] {""}
   *[other] {" "}{ report-retry }.
}
error-view-preparing = Страница ещё готовится; Esc — показать её сразу.
error-report-pdf = не удаётся прочитать PDF ({ $reason }). Возможно, после отправки отчёта файл переместили или изменили.
error-report-network = { $reason ->
    [proxy-password] Прокси-сервер вашей сети не пропустил подключение: он требует имя пользователя и пароль. Сохраните отчёт как zip и загрузите его на сайте.
    [proxy] Прокси-сервер вашей сети не пропустил подключение. Сохраните отчёт как zip и загрузите его на сайте.
    [proxy-later] Прокси-сервер вашей сети сейчас не может установить соединение: попробуйте снова или сохраните отчёт как zip и загрузите его на сайте.
    [certificate] Этот компьютер не доверяет сертификату, который получен при подключении к серверу отчётов. Сохраните отчёт как zip и загрузите его на сайте.
   *[other] Сервер отчётов недоступен ({ $reason }): попробуйте снова или сохраните отчёт как zip и загрузите его на сайте.
}
error-report-unanswered = { $keyed ->
    [no] Сервер не сообщил номер отчёта ({ $reason }). Возможно, отчёт уже получен: после повторной отправки их может стать два.
   *[yes] Сервер не сообщил номер отчёта ({ $reason }). Возможно, отчёт уже получен. Нажмите «Отправить» ещё раз, ничего не меняя: второго отчёта не будет.
}
error-update-state = Команда «{ $id }» сейчас неприменима.
error-update-network = Нет подключения к сети.
error-update-answer = Сервер обновлений прислал непонятный ответ.
error-update-proxy-password = Прокси-сервер вашей сети не пропустил { $app }: он требует имя пользователя и пароль.
error-update-proxy = Прокси-сервер вашей сети не пропустил { $app }.
error-update-proxy-later = Прокси-сервер вашей сети сейчас не может установить соединение. Повторите попытку позже.
error-update-certificate = Этот компьютер не доверяет сертификату, который получен при подключении к серверу обновлений.
error-update-signature = У обновления нет действительной подписи. { $app } не стал его устанавливать.
error-update-older = Сервер предлагает версию старее установленной. { $app } не стал её устанавливать.
error-update-checksum = Файл дважды скачался с повреждениями.
error-update-space = Недостаточно места на диске: нужно { NUMBER($size) } МБ.
error-update-folder = У { $app } нет прав на запись в собственную папку.
error-update-format = Вышла новая версия, но обновиться до неё с этой нельзя. Скачайте новую версию там же, где скачали эту.
error-update-changed = Скачанный файл на диске изменился, и { $app } его удалил.
error-update-open = Сообщение системы: { $words }
error-update-package = В пакете не та программа, что указана в описании, или она не запускается на этом компьютере. Пакет не использован.
# { $kind }: система, для которой пакет.
error-update-exchange = { $kind ->
    [macos] macOS не разрешила { $app } заменить себя. Дайте разрешение в Системных настройках: «Конфиденциальность и безопасность» › «Управление приложениями».
   *[other] Система не разрешила программе заменить себя: { $words }
}
error-update-installed = Установщик завершил работу, но новая версия не установлена.
error-update-start = Новая версия не запустилась.
error-update-refused = Windows не разрешила запустить новую версию.
error-update-still-open = Программа ещё была открыта, поэтому ничего не изменилось.
error-update-interrupted = Установка прервана.
# { $command }: команда для терминала.
error-update-denied = Система не разрешает программе { $app } обновлять себя. Чтобы система спросила снова, выполните эту команду в терминале и нажмите «Повторить»: { $command }
error-reopen-gone = Не удалось открыть снова: { $files }
error-open-several = Не удалось открыть: { $files }
error-open-several-flatpak = Файлы не найдены, или Flatpak не даёт View их увидеть: { $files }. Откройте их через «{ view-open }» или из файлового менеджера.
error-drop-unread = Не удалось прочитать перетащенные файлы.
error-browser-open = Не удалось открыть браузер. Адрес: { $address }
error-browser-site = Не удалось открыть браузер. Адрес начинается с { $site }
error-browser-report = Не удалось открыть браузер. В окне «{ report-window-title }» нажмите «{ report-copy-link }» и откройте ссылку сами.
error-clipboard-refused = Не удалось скопировать: системный буфер обмена не принял текст.
error-clipboard-unread = Не удалось вставить: в буфере обмена нет текста.

## Report a Problem

command-help-report = Сообщить о проблеме…
    .description = Открыть окно отчёта о проблеме с журналами, снимком окна и вашими изображениями. Отчёт можно отправить или сохранить в файл и загрузить на сайте. PDF прикладывается, только если вы установите флажок.
command-report-edit = Изменить отчёт
    .description = Задать тип, заголовок и описание отчёта, выбрать, прикладывать ли PDF и снимок окна, или убрать изображение.
command-report-retake = Сделать снимок заново
    .description = Заново сделать снимок окна, о котором отчёт.
command-report-picture = Добавить изображения…
    .description = Добавить к отчёту своё изображение PNG или JPEG.
command-report-paste = Вставить изображение
    .description = Добавить к отчёту изображение из буфера обмена.
command-report-save = Сохранить zip…
    .description = Сохранить отчёт в файл zip, чтобы загрузить его на сайте.
command-report-send = Отправить
    .description = Отправить отчёт на сервер или продолжить прерванную отправку файла.
command-report-stop = Остановить
    .description = Остановить отправку отчёта или отменить отправку файла.

## The Timing Log window

command-log-window = Журнал отрисовки
    .description = Показать журнал отрисовки построчно в отдельном окне, с отбором по типу событий.
log-window-title = Журнал отрисовки — { $source }
log-window-this = Это окно
log-window-all = Все окна
log-window-pause = Пауза
log-window-resume = Продолжить
log-window-clear = Очистить
log-window-save = Сохранить…
log-column-time = время, с
log-column-kind = тип
log-column-what = событие
log-column-lasts = длительность
log-column-details = подробности
log-kinds-actions = Действия
log-kinds-engine = Движок
log-kinds-compositing = Сведение
log-kinds-tiles = Фрагменты
log-kinds-frames = Кадры
log-kinds-memory = Память
log-kinds-input = Ввод
log-kind-actions = действие
log-kind-engine = движок
log-kind-compositing = сведение
log-kind-tiles = фрагменты
log-kind-frames = кадр
log-kind-memory = память
log-kind-input = ввод
log-row-started = начато
log-row-action = { $command }: { NUMBER($zoom) } %, стр. { $page }
log-row-area = Изменён размер области просмотра
log-milestone-first = первое изображение
log-milestone-screen = окно заполнено
log-milestone-sharp = чётко полностью (k { $k })
log-milestone-sharp-plain = чётко полностью
log-milestone-settled = отрисовка окончена
log-milestone-shown-first = первое изображение на экране
log-milestone-shown-screen = заполненное окно на экране
log-milestone-shown-sharp = чёткое изображение на экране
log-end-done = готово
log-end-overtaken = прервано действием { $by }
log-end-stopped = остановлено
log-end-refused = отклонено
log-end-closed = окно закрыто
log-row-refused = отклонено: { $code }
log-row-report-sent = отчёт { $number } отправлен
log-row-report-refused = сервер не принял отчёт: { $status } { $error }
log-row-report-network = отчёт не отправлен, сервер отчётов недоступен: { $reason }
log-row-report-unanswered = отчёт отправлен, номер от сервера не пришёл: { $reason }
log-row-report-failed = отчёт не отправлен: { $code }
log-row-report-stopped = отправка отчёта остановлена
log-row-pdf-complete = PDF к отчёту { $number } отправлен
log-row-pdf-refused = сервер не принял PDF к отчёту { $number }: { $status } { $error }
log-row-pdf-network = PDF к отчёту { $number } не отправлен, сервер отчётов недоступен: { $reason }
log-row-pdf-failed = PDF к отчёту { $number } не отправлен: { $code }
log-row-pdf-canceled = отправка PDF к отчёту { $number } отменена
log-row-prepared-done = фрагменты готовы
log-row-prepared-capped = фрагменты готовы до половины объёма «Кэш на диске», считая до сжатия
log-row-prepared-user = страница открыта до готовности фрагментов
log-row-prepared-closed = окно закрыто до готовности фрагментов
log-row-document = файл открыт: страниц { $pages }
log-row-window-open = окно документа открыто
log-row-window-closed = окно документа закрыто
log-row-log = журнал начат: ядер { $cores } · потоков { $budget }
log-row-threads = классы потоков: интерфейс { $interface }
log-row-dropped = строк не записано на диск: { $lines }
log-row-renderer = отрисовку окон теперь выполняет { $by }
log-row-plates = краски { $ppi } ppi · { $pass } · фрагментов { $cells }
log-pass-quick = экран
log-pass-full = чётко (k { $k })
log-pass-ground = грубый уровень
log-row-opening = открытие файла
log-row-info = сведения о файле
log-row-walk = виды объектов для предупреждений о цвете
log-row-comments = аннотации файла
log-row-comment-layers = аннотации поверх страницы
log-row-meter = Инкспектор
log-row-search = Поиск
log-row-coverage = Сумма красок страницы
log-row-differences = сравнение двух страниц
log-row-codes = Считывание штрихкодов
log-row-die = Чтение контура краски
log-row-composite = сведение · фрагментов { $tiles }
log-row-apply = изменение применено
log-row-reload = обновление файла
log-row-host = описания красок от другой программы
log-row-original = Инкспектор без встроенных профилей
log-row-around = фрагменты вокруг видимой области
log-row-prepare = фрагменты страницы заранее
log-row-deeper = фрагменты для лупы
log-row-map = фрагменты для лупы заранее
log-row-barcodes = считывание штрихкодов в рамке
log-row-geometry = контуры страницы для калибра
log-row-widths = толщина обводок для рулетки
log-row-letters = текст страницы для калибра
log-row-catch = поиск края под указателем
log-row-objects = чтение объектов страницы
log-row-memberships = поиск объектов, скрытых слоями
log-row-thumbnail = миниатюра страницы
log-row-ended-plates = краски страницы
log-row-ended-ground = грубый уровень страницы
log-row-ended-composite = сведение красок
log-row-need = запрошен проход: { $why } · { $ppi } ppi
log-row-placed = размещено: изображений { $pictures } · фрагментов { $cells } · k { $k }
log-row-frame = кадр
log-row-refresh = изображение обновлено
log-row-poll = опрос
log-row-memory = память { NUMBER($mb) } МБ
log-row-pressure = нехватка памяти: { $level }
log-pointer-down = нажатие
log-pointer-move = движение
log-pointer-up = отпускание
log-pointer-wheel = шаг колеса
log-part-stopped = остановлено
log-part-stale = больше не нужно
log-part-failed = ошибка: { $code }
log-part-threads = потоков { $threads }, занято { $busy }
log-part-engine = движок { $time }
log-part-queued = в очереди { $time }
log-part-found = найдено { $tiles }
log-part-kept = оставлено { $tiles }
log-part-counts = красок { $inks } · слоёв { $layers }
log-part-calls = вызовов { $calls }
log-part-frames = кадров { $frames }
log-part-log = журнал { $time }
log-part-k = k { $k }
log-part-modes = { $smooth } · фрагменты { $piece }
log-part-auto = авто
log-part-side = фрагменты { $side }
log-part-whole = целиком
log-part-blocked = ожидание: { $blocked }
log-part-paint = отрисовка { $time }
log-part-pieces = фрагментов { $pieces } · новых { $fresh } ({ NUMBER($mb) } МБ)
log-part-atlas = атлас { NUMBER($width) } × { $height } · загрузок { $uploads } · вытеснено { $evicted }
log-part-shown = вывод на экран { $time }
log-part-cut = разрезано на { $pieces } ({ NUMBER($mb) } МБ)
log-part-stages = применение { $apply } · планирование { $schedule } · изображение { $image }
log-part-placed = размещено { NUMBER($mb) } МБ
log-part-tiles = фрагментов { $tiles } ({ NUMBER($mb) } МБ)
log-part-stores = хранилища { NUMBER($mb) } МБ
log-part-pictures = картинки { NUMBER($mb) } МБ
log-part-woke = после пробуждения { $time }
log-part-moves = движений без кнопки { $moves }
log-part-resumable = отправку можно продолжить
log-part-size = { NUMBER($mb) } МБ
log-ms = { NUMBER($value) } мс
log-s = { NUMBER($value) } с

## Edge smoothing

command-view-smoothing = Сглаживать края
    .description = Сглаживать края объектов на страницах этого документа так, как выбрано в настройках, или показывать их без сглаживания. Сами настройки не меняются.
command-view-smoothing-set = Сглаживание краёв
    .description = Задать сглаживание краёв на страницах этого документа: выключено, 2 × 2 или 4 × 4 отсчёта на пиксель.
# Window › Arrange.
menu-arrange = Расположить окна
menu-arrange-side = Рядом
menu-arrange-stacked = Друг над другом
# The menu of a row, by the menu key.
row-move-up = Переместить вверх
row-move-down = Переместить вниз
# Linked windows: the menu, the sign on the page.
menu-link-with = Связать с окном
menu-blink-speed = Скорость мигания
panes-one = Один файл
panes-two = Два файла рядом
panes-three = Три файла рядом
pane-alone = На всё окно
pane-close = Убрать поле, вкладка останется
menu-blink-every = Раз в { NUMBER($seconds) } с
title-blink = { $one } / { $two }
menu-unlink = Отменить связь
tabs-name = Документы
tabs-close = Закрыть { $name }
tabs-all = Все вкладки
compare-speed-tip = { menu-blink-speed }: { compare-seconds }
compare-seconds = { NUMBER($seconds) } с
menu-close-tab = Закрыть вкладку
menu-close-window = Закрыть окно
menu-tab-new-window = Вынести вкладку в новое окно
menu-tab-to-window = Перенести вкладку в окно
sign-link = Связанные окна
sign-link-tip = Связано с окном { $name }. Щёлкните, чтобы двигать это окно отдельно
sign-link-tip-many = Связано с другими окнами: { $count }. Щёлкните, чтобы двигать это окно отдельно
sign-link-tip-alone = Двигается отдельно. Щёлкните, чтобы снова связать с окном { $name }
sign-link-tip-alone-many = Двигается отдельно. Щёлкните, чтобы снова связать с остальными окнами
menu-edge-smoothing = Сглаживание краёв
menu-smoothing-off = Выкл
menu-smoothing-2x2 = 2 × 2
menu-smoothing-4x4 = 4 × 4
# The toolbar's Smooth Edges tooltip: the window's mode.
smoothing-tip = { menu-edge-smoothing }: { $mode }

## The application's settings

command-app-smoothing = Сглаживание краёв для всех окон
    .description = Задать сглаживание краёв сразу во всех открытых окнах и в новых.
command-app-piece = Размер фрагмента
    .description = Задать сторону квадратного фрагмента, который отрисовывается за один раз.
command-app-prepare = Подготовка при открытии
    .description = Выбрать, отрисовывать ли страницу для масштаба 100 % или крупнее ещё до того, как она появится на экране.
command-app-profiles = Встроенные профили CMYK при открытии
    .description = Как открываются файлы: с учётом встроенных профилей объектов CMYK или со значениями красок из файла.
command-app-overlay = Укрывистость красок
    .description = Выбрать, как во всех окнах показывать полукроющую краску: она закрывает нижние краски на заданный процент или, упрощённо, полностью либо совсем не закрывает.
command-app-process = Триадные краски в списке
    .description = Показывать в списке все четыре триадные краски у любого файла или только те краски, которые в нём есть.
command-app-lineweight = Толщина линий в чертежах
    .description = Задать, с какой толщиной в пикселях экрана показывать линии чертежей.
command-app-method-add = Добавить способ печати
    .description = Добавить свой способ в список способов печати View.
command-app-method-kind = Вид краски для способа печати
    .description = Выбрать, показывать ли краски этого способа печати обычными или кроющими, если их вид больше нигде не задан.
command-app-method-remove = Удалить способ печати
    .description = Удалить свой способ из списка способов печати View.
command-app-language = Язык интерфейса
    .description = Задать язык меню, панелей и окон.
command-app-display-size = Размер экрана
    .description = Задать размер экрана по длине нарисованной линии, измеренной линейкой; если длина не указана, снова берётся размер, который сообщает система.
command-app-display-profile = Профиль монитора
    .description = Показывать цвета с учётом профиля монитора или как sRGB. Если цвета под монитор переводит сама система, ничего не меняет.
command-app-deeper = Кратность лупы
    .description = Задать, во сколько раз лупа под курсором увеличивает изображение в окне.
command-app-deeper-reticle = Прицел лупы
    .description = Выбрать, чем отмечена точка в лупе: шевроном со шкалой кеглей или перекрестием.
command-app-cache-memory = Кэш в памяти
    .description = Задать, сколько памяти может занимать кэш отрисованных страниц.
command-app-cache-disk = Кэш на диске
    .description = Задать, сколько места на диске может занимать кэш отрисованных страниц.
command-app-cache-disk-location = Где кэш на диске
    .description = Выбрать, где хранить кэш на диске: в системной папке, в папке рядом с каждым PDF или и там и там.
command-app-cache-clear = Очистить кэш
    .description = Удалить из памяти и с диска отрисованные фрагменты, которых сейчас нет ни в одном окне.
command-app-cache-free = Очищать кэш в памяти при закрытии документа
    .description = Удалять из памяти отрисованные фрагменты документа, когда закрыта его последняя вкладка или окно.
command-app-cache-free-disk = Очищать кэш на диске при закрытии документа
    .description = Удалять с диска отрисованные фрагменты документа, когда закрыта его последняя вкладка или окно.

## The Settings window

settings-title = Настройки
settings-tab-view = Вид
settings-tab-color = Цвет
settings-tab-controls = Управление
settings-tab-log = Журнал
settings-tab-updates = Обновления
settings-tab-memory = Память
settings-tab-methods = Способы печати
settings-tab-extensions = Расширения
settings-tab-dxf = DXF
settings-methods = Способы печати и вид краски для каждого из них.
settings-note-methods = Действует, если вид краски не задали ни вы, ни файл, ни программа, из которой открыт документ. Способ печати, выбранный для краски вручную, важнее указанного в файле.
settings-add-method = Добавить способ:
settings-add-method-hint = Название способа
settings-method-remove = Удалить
settings-note-method-named = Способ печати назван в открытом документе. Он останется в списке, если выбрать для него вид краски.
settings-note-method-shown = Способ печати назван в открытом документе.
settings-note-extensions = Выключенный инструмент сразу исчезает из меню и всех панелей.
settings-extensions-other = Другие расширения
settings-extension-stopped = Расширение остановлено до перезапуска программы, несохранённые данные в нём могли быть потеряны. Причина: { $reason }
settings-units = Единицы измерения:
command-app-files-new = Открывать файлы
    .description = Выбрать, где открывать несколько файлов сразу и файлы из других программ: каждый в новой вкладке или в новом окне.
settings-files-new = Открывать файлы:
settings-files-new-tab = В новой вкладке
settings-files-new-window = В новом окне
settings-note-files-new = Действует, когда вы открываете сразу несколько файлов, и для файлов из других программ. Один файл, открытый командой «Файл › Открыть», из меню «Открыть недавние» или перетаскиванием на страницу, заменит документ в активной вкладке.
command-app-files-outside = Открывать файлы из других программ
    .description = Выбрать, где открывать файл, который вы открываете не из самой программы: вместо активного документа или рядом с ним, в новой вкладке или в новом окне.
settings-files-outside = Открывать файлы из других программ:
settings-files-outside-same-tab = В той же вкладке
settings-files-outside-new-tab = В новой вкладке
settings-files-outside-same-window = В том же окне
settings-files-outside-new-window = В новом окне
settings-note-files-outside-tab = Для одного файла, который вы открываете не из самой программы. В той же вкладке: файл заменит документ в активной вкладке. В новой вкладке: этот документ останется открытым.
settings-note-files-outside-window = Для одного файла, который вы открываете не из самой программы. В том же окне: файл заменит документ в активном окне. В новом окне: этот документ останется открытым.
command-app-changed = Если открытый файл изменился
    .description = Выбрать, что делать, когда другая программа сохранила открытый файл: предложить обновить документ или сразу показать новую версию.
settings-changed = Если открытый файл изменился:
settings-changed-notify = Уведомлять
settings-changed-reload = Обновлять сразу
settings-note-changed = Пока вы смотрите файл, его может сохранить другая программа. Уведомлять: над страницей появится сообщение с кнопкой «{ command-file-reload }». Обновлять сразу: новая версия появится сама, на том же месте.
settings-display = Размер экрана:
settings-display-system = { $name }: { NUMBER($width) } × { NUMBER($height) } мм, по данным системы
settings-display-ruler = { $name }: ширина { NUMBER($width) } мм, измерена линейкой
settings-display-unknown = { $name }: система не сообщает верный размер, принято 72 пикселя на дюйм
settings-display-none = Не удалось определить экран этого окна.
settings-display-calibrate = Измерить…
settings-display-done = Готово
settings-display-line = { NUMBER($length) } мм
settings-display-measured = Длина линии по линейке
settings-display-reset = Взять размер из системы
settings-smoothing = Сглаживание краёв:
settings-line-weight = Толщина линий в чертежах:
settings-line-weight-pixels = { $number ->
        [one] { $number } пиксель
        [few] { $number } пикселя
       *[many] { $number } пикселей
    }
settings-overlay = Укрывистость красок:
settings-overlay-simulation = Имитация
settings-overlay-simple = Упрощённо
settings-process = Триадные краски в списке:
settings-process-file = Из файла
settings-process-all = Всегда все четыре
settings-piece = Размер фрагмента:
settings-prepare = Подготовка при открытии:
settings-prepare-on = Вкл
settings-prepare-off = Выкл
settings-display-profile = Профиль монитора:
settings-display-profile-on = Учитывать
settings-display-profile-off = Не учитывать
settings-display-profile-system = Учитывает система
settings-profiles = Встроенные профили CMYK:
settings-profiles-on = Учитывать
settings-profiles-off = Не учитывать
prepare-mark = Подготовка страницы…
prepare-now = Показать сейчас
settings-ppi = Разрешение Инкспектора, ppi:
settings-deeper = Лупа под курсором:
deeper-zoom-note = Во сколько раз крупнее, чем в окне
settings-reticle = Прицел:
reticle-chevron = Шеврон
reticle-crosshair = Перекрестие
reticle-note = По шеврону можно прикинуть и кегль: по высоте прописной буквы
command-app-keys-set = Набор горячих клавиш
    .description = Выбрать набор горячих клавиш для всех окон.
command-app-keys-duplicate = Дублировать набор клавиш
    .description = Сделать копию выбранного набора горячих клавиш и перейти на неё.
command-app-keys-rename = Переименовать набор клавиш
    .description = Дать своему набору горячих клавиш другое название.
command-app-keys-delete = Удалить набор клавиш
    .description = Удалить свой набор горячих клавиш и вернуться к стандартному.
command-app-keys-give = Изменить горячую клавишу
    .description = Назначить команде или инструменту другие клавиши или убрать их.
command-app-keys-back = Вернуть горячую клавишу
    .description = Вернуть команде или инструменту исходные клавиши.
command-app-keys-export = Экспортировать набор клавиш
    .description = Сохранить свой набор горячих клавиш в файл.
command-app-keys-import = Импортировать набор клавиш
    .description = Добавить набор горячих клавиш из файла и перейти на него.
keys-my-set = Мой набор
keys-standard = Стандартный
keys-prepress-viewer = Вьюер препресса
keys-prepress-editor = Редактор препресса
keys-tool-letters = Буквы инструментов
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
# The bar of the sets, over the list.
keys-sets-label = Набор:
keys-sets = Набор клавиш
keys-sets-ready = Готовые наборы
keys-sets-own = Ваши наборы
keys-sets-duplicate = Дублировать
keys-sets-rename = Переименовать…
keys-sets-delete = Удалить
keys-sets-import = Импорт…
keys-sets-export = Экспорт…
keys-sets-delete-ask = Удалить «{ $name }»?
keys-sets-name = Название набора
# After an import: the keys of the set without effect here, of how many, and the commands they are
# for.
keys-idle-of = { $idle } из { $number } { $number ->
        [one] сочетания
       *[other] сочетаний
    }
keys-idle = { $number ->
        [one] Здесь не работает
       *[other] Здесь не работают
    } { $of }: { $rows }
keys-idle-more = { $rows } и ещё { $more }
keys-idle-unknown = { $of } { $number ->
        [one] относится к команде, которой
       *[other] относятся к командам, которых
    } в этой программе нет
keys-find = Найдите команду или нажмите её клавиши
keys-nothing = Нет команды с таким названием или с такими клавишами.
keys-set = Задать…
keys-waiting = Нажмите клавиши…
keys-cell-waiting = { $row }, нажмите клавиши
# Under the row that is given another command's keys.
keys-taken = Клавиши { $keys } уже заняты: «{ $taken }».
keys-use = Забрать сюда
keys-cancel = Отмена
# What a screen reader calls a row's cell with its keys, and its button that brings the first ones back.
keys-cell = { $row }, { $keys }
keys-cell-none = { $row }, без клавиш
keys-back = { $row }, вернуть { $keys }
keys-back-none = { $row }, вернуть как было, без клавиш
command-app-wheel = Колесо мыши
    .description = Задать, что делает колесо мыши без клавиш, с Shift и с ⌘ или Ctrl: двигает страницу вверх и вниз, влево и вправо, меняет масштаб или листает страницы; с нажатой клавишей можно выбрать и «Выкл».
settings-mouse = Мышь
settings-keys = Клавиатура
settings-wheel = Колесо:
settings-wheel-shift = Shift + колесо:
settings-wheel-primary = { $key } + колесо:
settings-wheel-up-down = Вверх и вниз
settings-wheel-left-right = Влево и вправо
settings-wheel-zoom = Масштаб
settings-wheel-pages = Страницы
settings-wheel-off = Выкл
settings-note-wheel = Действует для колеса мыши. При выборе «Страницы» колесо листает документ, если страница видна по высоте целиком, а иначе двигает её вверх и вниз. Трекпад всегда двигает страницу, а с { $key } меняет масштаб; в Windows и для него действуют эти настройки.
deeper-zoom-tip = Лупа под курсором: показывает место под курсором крупнее. Можно просто удерживать Alt. Стрелки сдвигают точку
settings-log = Журнал отрисовки:
settings-language = Язык интерфейса:
settings-memory = Кэш в памяти:
settings-disk = Кэш на диске:
settings-disk-location = Где кэш на диске:
settings-disk-location-system = Системная папка
settings-disk-location-beside = Рядом с файлом
settings-disk-location-both = И там и там
settings-close = Очистка при закрытии:
settings-auto = Авто
settings-mb = { NUMBER($n) } МБ
settings-gb = { NUMBER($n) } ГБ
settings-unlimited = Без ограничения
settings-clear = Очистить
settings-note-display = Приложите к линии линейку, введите измеренную длину и нажмите Enter. После этого «Реальный размер» и масштаб 100 % покажут страницу на этом экране в точном размере. Значение запоминается только для этого экрана.
settings-note-display-profile = Действует сразу во всех открытых окнах. Учитывать: цвета пересчитываются в профиль монитора, на котором стоит окно. Не учитывать: цвета показываются как sRGB, об этом говорит строка состояния. Если цвета под монитор переводит сама система, выбор ничего не меняет.
settings-note-smoothing = Действует сразу во всех открытых окнах и в новых. Выкл: края ступенчатые, отрисовка самая быстрая. 2 × 2: края гладкие, отсчётов вчетверо меньше, чем при 4 × 4. 4 × 4: самые гладкие края.
settings-note-line-weight = Действует сразу во всех открытых окнах и в новых. Толщина линий в чертежах DXF и других форматов, в пикселях экрана: она одинакова при любом масштабе страницы. «Авто» берёт масштаб экрана из настроек системы: при 100 % линия в 2 пикселя, при 200 % в 4. Близкие толстые линии при мелком масштабе сливаются.
settings-note-overlay = Действует сразу во всех открытых окнах и в новых. Имитация: полукроющая краска закрывает нижние на заданный процент. Упрощённо: закрывает полностью или не закрывает совсем.
settings-note-process = Действует сразу во всех открытых окнах и в новых. Из файла: в списке только те краски, которые есть в файле. Всегда все четыре: Cyan, Magenta, Yellow и Black есть в списке у любого файла; те, которых в файле нет, помечены «Нет на странице».
settings-note-prepare = Страница заранее отрисовывается целиком и для масштаба 100 %, поэтому при увеличении до 100 % она видна сразу, а чёткой становится чуть позже. Esc показывает страницу сразу, не дожидаясь. Выкл: страница появляется раньше, но отрисовывается уже при просмотре.
settings-note-profiles = Как открываются файлы. Учитывать: краски объектов CMYK, встроенный профиль которых отличается от профиля печати, пересчитываются. Не учитывать: значения красок остаются как в файле. Для отдельного документа это меняется в меню «Вид», уже открытые файлы остаются как есть.
settings-note-piece = Сторона квадратного фрагмента в пикселях экрана, который отрисовывается за один раз. «Авто» подбирает её для каждой страницы по времени отрисовки. После изменения страница в окне отрисовывается заново.
settings-note-unlimited = Без ограничения кэш занимает не больше половины памяти этого компьютера: { NUMBER($n) } ГБ
settings-note-disk = Сколько места на диске могут занять отрисованные фрагменты. Файлы, которые вы открываете снова и снова, будут открываться быстрее, если выключить флажок «{ command-app-cache-free-disk }».
settings-note-disk-location = «Рядом с файлом» — в папке рядом с каждым открытым PDF: тогда и на другом компьютере этот файл откроется сразу. Если записать туда нельзя, кэш хранится в системной папке. Размер, выбранный выше, действует для каждой папки отдельно.
settings-note-disk-location-flatpak = { settings-note-disk-location } Во Flatpak рядом с файлом, открытым через окно выбора или файловый менеджер, записать нельзя: его кэш остаётся в системной папке.
settings-note-free-on-close = Вкл: память, занятая кэшем документа, освобождается, как только он закрыт.
settings-note-free-disk-on-close = Вкл: кэш документа удаляется с диска, как только он закрыт; кэш закрытых раньше файлов тоже удаляется, но только из системной папки. При следующем открытии страница отрисуется заново.
settings-in-use = Занято: { NUMBER($memory) } { $memory-unit ->
        [mb] МБ
       *[gb] ГБ
    } в памяти, { NUMBER($disk) } { $disk-unit ->
        [mb] МБ
       *[gb] ГБ
    } на диске.
settings-in-use-memory = Занято: { NUMBER($memory) } { $memory-unit ->
        [mb] МБ
       *[gb] ГБ
    } в памяти, кэша на диске нет.
command-app-settings = Настройки…
    .description = Показать настройки программы.
command-app-extensions = Расширения…
    .description = Показать расширения, каждое со своим выключателем.
command-app-extension = Включить или выключить расширение
    .description = Включить или выключить расширение.
extension-view-tape-about = Измеряет расстояние и угол между двумя точками страницы.
extension-view-meter-about = Показывает процент каждой краски и сумму красок в точке или в области.
extension-view-gauge-about = Измеряет высоту или ширину полосой через всё окно.
extension-view-barcodes-frame-about = Считывает штрихкод, обведённый рамкой на странице: показывает его тип, данные и контрольную цифру.
extension-view-coverage-about = Отмечает места, где сумма красок больше заданного лимита.
extension-view-overlap-about = Отмечает места, где краски ложатся друг на друга.
extension-view-break-about = Отмечает тон меньше минимальной точки, которая воспроизводится в печати.
extension-view-flexo-about = Показывает примерный вид страницы после флексопечати.
extension-view-misregistration-about = Показывает страницу с неприводкой: краски сдвинуты относительно друг друга.
extension-view-seamless-about = Показывает страницу вместе с её копиями, как при печати с цилиндра или встык.
extension-view-modes-about = Показывает только контуры объектов страницы на белом фоне.
extension-view-magnifier-about = Увеличивает обведённую область; щелчок увеличивает, правый щелчок уменьшает.
extension-view-navigator-about = Показывает всю страницу и отмечает рамкой часть, видимую в окне; рамку можно двигать, а масштаб — менять.
extension-view-document-about = Показывает сведения о документе и его шрифты.
extension-view-comments-about = Показывает список аннотаций в файле, а на странице — сами аннотации с номерами.
extension-view-dxf = Чертежи DXF
extension-view-dxf-about = Открывает чертежи DXF в реальном размере, с их цветами и слоями.
extension-view-opacity = Укрывистость краски
extension-view-opacity-about = Позволяет самому задать, на сколько процентов краска закрывает нижние, от 1 до 99: для одной краски или для способа печати. Можно добавить и свои способы печати.

## The background of DXF drawings

command-dxf-background = Фон чертежей DXF
    .description = Выбрать, на каком фоне показывать чертежи DXF: на чёрном, на белом или на белом, где светлые линии темнее, чем в файле.
dxf-background = Фон:
dxf-background-black = Чёрный
dxf-background-white = Белый
dxf-background-darkened = Белый, светлые линии темнее
dxf-background-note = Действует сразу во всех открытых чертежах и в новых. На белом фоне плохо видны светлые линии, например жёлтые; в третьем варианте они темнее, чем в файле. Чёрный фон — часть страницы, поэтому Инкспектор показывает на нём Black 100 %.

## The unit of a DXF drawing that names none

command-dxf-unit = Единица чертежа DXF
    .description = Задать единицу и масштаб чертежа DXF в этом окне, если в самом чертеже единица не указана.
dxf-unit-title = В каких единицах этот чертёж?
dxf-unit-unsaid = В файле это не указано.
dxf-unit-mm = Миллиметры
dxf-unit-cm = Сантиметры
dxf-unit-in = Дюймы
dxf-unit-ft = Футы
dxf-unit-m = Метры
dxf-unit-scale = Масштаб:
dxf-unit-scale-about = Умножает все размеры чертежа: некоторые программы записывают чертёж больше или меньше настоящего, и такой множитель не равен ни одной единице. Чтобы найти его, измерьте линию известной длины, пока чертёж показан в миллиметрах с масштабом 1, разделите настоящую длину на измеренную и введите результат, выбрав миллиметры.

## What a DXF drawing does not show

remark-dxf-unit = Единица измерения в чертеже не указана: размеры приняты за миллиметры.
remark-dxf-unit-taken =
    Единица измерения в чертеже не указана: по вашему выбору размеры приняты за { $unit ->
         [mm] миллиметры
         [cm] сантиметры
         [in] дюймы
         [ft] футы
        *[m] метры
    }.
remark-dxf-unit-scaled =
    Единица измерения в чертеже не указана: по вашему выбору размеры приняты за { $unit ->
         [mm] миллиметры
         [cm] сантиметры
         [in] дюймы
         [ft] футы
        *[m] метры
    } с масштабом { NUMBER($scale) }.
remark-dxf-skipped = Не показано: { $entity } ({ $count }).
remark-dxf-plane = Не показаны объекты вне плоскости чертежа: { $count }.
remark-dxf-splines = Не показаны сплайны, которые нельзя построить: { $count }.
remark-dxf-external = Блок «{ $name }» лежит в другом файле и не показан.
remark-dxf-missing = Блока «{ $name }» нет в файле, он не показан.
remark-dxf-cycle = Блок «{ $name }» вставлен сам в себя или слишком глубоко и показан не целиком.
remark-dxf-names = Часть имён не удалось прочитать в кодировке файла: они могут выглядеть искажёнными.
remark-dxf-type-unread = Типа линий «{ $name }» нет в файле, или его не удалось прочитать: такие линии показаны сплошными.
remark-dxf-type-unread-more = Ещё типов линий, которых нет в файле или которые не удалось прочитать: { $count }. Такие линии показаны сплошными.
remark-dxf-type-symbols = Не показаны буквы и символы внутри типов линий.
remark-dxf-types-large = Типы линий этого чертежа слишком большие, показать их нельзя: все линии показаны сплошными.
remark-dxf-paper = Не показаны объекты листа, например рамка и штамп: { $count }.
remark-dxf-zero = Пропущены линии нулевой длины: { $count }.
remark-dxf-letters = Тексты чертежа показаны похожим шрифтом: DXF называет свои шрифты, но не содержит их.
remark-dxf-letters-missing = Символы, для которых нет букв, оставлены пустыми: { $count }.
remark-dxf-dimensions = Размеры, изображения которых нет в файле, не показаны: { $count }.
remark-dxf-hatches-outline = Штриховки, узора или цветов которых нет в файле, показаны только контуром: { $count }.
remark-dxf-hatches-many = Штриховки, в которых слишком много линий для одного чертежа, показаны только контуром: { $count }.
remark-dxf-aside = Не показаны тексты, размеры, заливки и штриховки, которые повреждены, лежат слишком далеко или которых слишком много: { $count }.

## The debug panel

command-app-debug = Показывать панель отладки
    .description = Показывать в каждом окне документа выдвижные панели «{ panel-view-timing }» и «{ panel-view-debug }»: время последних действий и быстрые настройки для проверки программы.
panel-view-debug = Отладка
settings-debug = Отладка:
settings-note-debug = Две выдвижные панели в каждом окне документа: «{ panel-view-timing }» показывает время последних действий, «{ panel-view-debug }» — быстрые настройки и время последнего действия.
debug-smoothing = Сглаживание, это окно
debug-piece = Размер фрагмента, все окна
debug-keep-logs = Вести журналы отрисовки
debug-last = Последнее действие
debug-first = Первый фрагмент: { $time }
debug-screen = Всё окно: { $time }
debug-sharp = Чётко: { $time }
debug-calls = Вызовов: { $calls } · движок, всего { $time }
debug-pieces = Фрагментов: { $pieces }
debug-pass-quick = всё окно { $mark }
debug-pass-full = чётко { $mark }
debug-probing = замер
command-app-around = Запас вокруг видимой области
    .description = Задать запас вокруг видимой области, который каждое окно отрисовывает в фоне: без запаса, только в сторону последнего сдвига, полэкрана или экран.
command-app-around-order = Порядок фоновой отрисовки
    .description = Задать, что каждое окно отрисовывает в фоне первым: по времени отрисовки, сначала запас вокруг или сначала чёткое изображение.
command-app-debug-defaults = По умолчанию
    .description = Вернуть во всех окнах значения по умолчанию: размер фрагмента, запас вокруг видимой области, порядок фоновой отрисовки, подготовку для лупы и защиту от PDF-бомб.
command-app-deeper-map = Подготовка для лупы
    .description = Выбрать, отрисовывать ли в каждом окне заранее, в фоне, фрагменты, которые понадобятся лупе под курсором.
command-app-guard = Защита от PDF-бомб
    .description = Выбрать, действуют ли при открытии файла ограничения, защищающие от PDF-бомб.
debug-guard = Защита от PDF-бомб, все окна
debug-guard-off = Выкл
debug-guard-on = Вкл
debug-guard-note = Выключена: испорченный или вредоносный файл может занять всю память.
debug-around = Запас вокруг видимой области, все окна
debug-around-off = Выкл
debug-around-ahead = Вперёд
debug-around-half = ½
debug-around-one = 1
debug-rest-order = Порядок фоновой отрисовки, все окна
debug-rest-auto = Авто
debug-rest-ring = Запас
debug-rest-sharp = Чётко
debug-map = Подготовка для лупы, все окна
debug-map-off = Выкл
debug-map-on = Вкл
debug-around-served = Последний сдвиг: фрагментов из запаса { $served } / { $new }
debug-around-work = Запас, отрисовка в фоне: вызовов { $calls } · { $time }
debug-drawn = Отрисовка: { $by }
debug-drawn-card = видеокарта
debug-drawn-processor = процессор
debug-drawn-window = процессор, прямо в окно
debug-adapter = Видеокарта: { $adapter }

## The About window; `$month` is a word, for a text matches no number

about-version = Версия { $version }, сборка { $build }
about-version-alone = Версия { $version }
about-development = Сборка для разработки
about-time = { $month ->
     [january] { $day } января { $year }, { $time }
     [february] { $day } февраля { $year }, { $time }
     [march] { $day } марта { $year }, { $time }
     [april] { $day } апреля { $year }, { $time }
     [may] { $day } мая { $year }, { $time }
     [june] { $day } июня { $year }, { $time }
     [july] { $day } июля { $year }, { $time }
     [august] { $day } августа { $year }, { $time }
     [september] { $day } сентября { $year }, { $time }
     [october] { $day } октября { $year }, { $time }
     [november] { $day } ноября { $year }, { $time }
    *[december] { $day } декабря { $year }, { $time }
    }
about-source = Ревизия
about-source-changed = { $commit }, с изменёнными файлами
about-engine = Движок
about-system = Система
about-graphics = Графика
about-copy = Копировать
about-close = Закрыть
about-author = Автор: { $name }
help-keyboard-shortcuts = Горячие клавиши
help-all-commands = Все команды
help-whats-new = Что нового
help-not-translated = Перевода пока нет
help-picture-unavailable = Изображение недоступно
help-no-page = Нет страницы { $id }
help-related = См. также
help-other = Другие
help-column-command = Команда
help-column-tool = Инструмент
help-column-key = Клавиши
help-column-description = Описание
help-column-menu = Меню
help-keys-point = Сдвинуть точку на один пиксель лупы, пока лупа видна
help-keys-help = Окно справки
help-news-since = Новое с прошлого запуска { $app }: { $number } { $number ->
        [one] изменение
        [few] изменения
       *[many] изменений
    }
help-news-build = Сборка { $build }, { $date }
help-news-undated = Ещё не вошло в сборку
help-news-first-preview = Первая предварительная версия
help-news-new = Новое
help-news-improved = Улучшено
help-news-fixed = Исправлено
help-learn-more = Подробнее
help-back = Назад
help-web = На сайте
help-forward = Вперёд
help-text-larger = Увеличить текст
help-text-smaller = Уменьшить текст
help-text-usual = Обычный размер текста
help-select-all = Выделить всё
help-copy = Копировать
help-search = Поиск в справке
help-no-results = Ничего не найдено

## The Report window

report-window-title = Сообщить о проблеме
report-type = Тип
report-kind-bug = Ошибка
report-kind-feature = Пожелание
report-kind-question = Вопрос
report-title = Заголовок
report-description = Описание
report-snapshot = Снимок окна
report-retake = Сделать заново
report-no-window = Нет открытого документа
report-pdf = Приложить PDF: { $name }, { $size }
report-pdf-none = Приложить PDF: файл не открыт
report-pdf-host = Приложить PDF: этот файл открыт не с диска
report-pdf-large = Приложить PDF: { $name }, больше 2 ГБ, сервер столько не принимает
report-pdf-note = Его увидите только вы и те, кто разбирает отчёты.
report-pictures = Изображения
report-pictures-none = Нет
report-picture = { $name }, { $size }
report-remove = Убрать
report-add-pictures = Добавить изображения…
report-paste-picture = Вставить изображение
report-note = Кроме того, в отчёт войдут версия программы, сведения о системе, масштаб просмотра и размер окна, журнал отрисовки с момента запуска и журнал программы с записями прежних запусков, без пути к вашей домашней папке и вашего имени пользователя. Если в окне открыт файл, войдут и его размер, число страниц, красок и слоёв и число, вычисленное по его содержимому: по нему можно узнать тот же файл. В журнале отрисовки с момента запуска есть также размер, число страниц и вычисленное по содержимому число каждого файла, который открывали в этом окне, а если окно, о котором отчёт, уже закрыто, — каждого файла, который открывали в любом окне. Если включена настройка «Вести журналы отрисовки файлов», войдёт и журнал отрисовки этого файла за прежние запуски, а если файл не открыт — журнал отрисовки, не относящийся ни к одному файлу.
report-privacy = Как хранятся отчёты:
report-upload = Чтобы отправить отчёт, загрузите сохранённый zip на странице
report-terms-rights = Отправляя, вы даёте нам действующее во всём мире, бессрочное, безотзывное и бесплатное право использовать ваше сообщение и любую идею в нём и встраивать их в наши продукты. Прав на наши продукты это вам не даёт. Приложенные файлы остаются вашими: присылайте только то, чем вправе делиться. Они нужны нам только для работы над вашим сообщением, и после его закрытия мы их удаляем.
report-terms-data = Не присылайте пароли, документы, удостоверяющие личность, и другие личные данные, ни свои, ни чужие. Мы не проверяем, что в ваших файлах, и особой защиты им не даём: за то, что вы прислали, отвечаете вы. Если мы найдём такие данные, можем сразу их удалить.
report-save = Сохранить zip…
report-send = Отправить
report-stop = Остановить
report-resume = Продолжить
report-cancel = Отмена
report-copy-link = Скопировать ссылку
report-needed = Чтобы отправить отчёт, заполните заголовок и описание.
report-sending = Отправка…
report-stopping = Отправка останавливается. Отчёт уже ушёл, ждём ответа сервера…
report-sent = Отправлено: отчёт { $number }.
report-sent-stopped = Остановить не удалось: отчёт уже на сервере, номер { $number }.
report-status = Состояние отчёта:
report-pdf-uploading = Отправка PDF: часть { $part } из { $parts }.
report-pdf-interrupted = Отправка PDF прервалась на части { $part } из { $parts }: { $reason }
# Причина в двух строках о PDF, который не ушёл, хотя сам отчёт получен.
report-pdf-network = { $reason ->
    [proxy-password] прокси-сервер вашей сети требует имя пользователя и пароль.
    [proxy] прокси-сервер вашей сети не пропустил подключение.
    [proxy-later] прокси-сервер вашей сети сейчас не может установить соединение.
    [certificate] этот компьютер не доверяет сертификату, который получен при подключении к серверу отчётов.
   *[other] сервер отчётов недоступен ({ $reason }).
}
report-pdf-received = PDF получен.
report-pdf-canceled = PDF не отправлен.
report-pdf-failed = PDF не отправлен: { $reason }
report-failed = Не отправлено: { $reason }
report-saved-pdf = Если файлом { $name } можно поделиться, добавьте его на странице загрузки сами.

## The question before many windows open

open-many-title = { $number ->
    [one] Открыть { $number } документ?
    [few] Открыть { $number } документа?
   *[other] Открыть { $number } документов?
}
open-many-text = Каждый откроется в своём окне.
open-many-text-tabs = Каждый откроется в своей вкладке.
open-many-cancel = Отмена
open-many-open = Открыть
quit-title = Завершить { $app }?
quit-yes = Завершить
exit-title = Выйти из { $app }?
exit-yes = Выйти
quit-report = Набранный отчёт о проблеме не отправлен и не сохранён. Он пропадёт.
quit-sending = Отчёт ещё отправляется. Он может не дойти.
quit-pdf = PDF к отчёту отправлен не полностью. Отчёт останется без него.
quit-file = Файл ещё сохраняется. Он не будет записан.

## Unsaved work, before its document goes. The number is 2 or more.
unsaved-title = Сохранить изменения в «{ $name }»?
unsaved-titles = { $number ->
    [one] Сохранить изменения в { $number } документе?
   *[other] Сохранить изменения в { $number } документах?
}
# What it is stands in the words of an extension: "3 notes".
unsaved-what = Не сохранено: { $what }.
# The last line of a list of documents.
unsaved-more = и ещё { $number }
unsaved-save = Сохранить
unsaved-save-all = Сохранить все
unsaved-drop = Не сохранять
close-title = Закрыть «{ $name }»?
close-yes = Закрыть
close-writing = Документ ещё записывается. Он закроется, когда запись закончится.
quit-writing = Документ ещё записывается. { $app } закроется, когда запись закончится.

## The settings file the start does not take; the file's path stands under the text.
settings-unread = Не удалось прочитать файл настроек
settings-newer = Настройки сохранены более новой версией { $app }
settings-aside = Настройки, наборы клавиш и расположение панелей теперь как при первом запуске. Старый файл сохранён:
settings-stuck = Настройки, наборы клавиш и расположение панелей теперь как при первом запуске. Новые изменения не сохранятся, чтобы старый файл остался как есть:

## The updates.
update-sends = { $app } не передаёт никаких сведений о вас и ваших файлах.
# { $version }, { $build }: найденная сборка; { $have }, { $running }: запущенная; { $same } равно
# "yes", пока версии совпадают: тогда рядом с версией стоит и номер сборки.
update-new = { $same ->
    [yes] { $version } (сборка { $build })
   *[no] { $version }
    }
update-have = { $same ->
    [yes] сборка { $running }
   *[no] { $have }
    }
update-day = { $month ->
    [january] { $day } января { $year }
    [february] { $day } февраля { $year }
    [march] { $day } марта { $year }
    [april] { $day } апреля { $year }
    [may] { $day } мая { $year }
    [june] { $day } июня { $year }
    [july] { $day } июля { $year }
    [august] { $day } августа { $year }
    [september] { $day } сентября { $year }
    [october] { $day } октября { $year }
    [november] { $day } ноября { $year }
   *[december] { $day } декабря { $year }
    }
update-title = Обновление программы
update-checking = Проверка обновлений…
update-current = У вас последняя версия
update-current-more = Версия { $have }, сборка { $running }. Последняя версия вышла { update-day }.
update-available = Вышла версия { update-new }
update-available-more = У вас { update-have }. Вышла { update-day }, { NUMBER($size) } МБ.
update-news = Что нового
update-unread = Не удалось прочитать описание этой версии. Без него { $app } ничего не устанавливает.
update-unknown = { $app } ещё не проверил обновления
update-unfit = Для вашего варианта установки новая версия ещё не вышла.
update-needs = Для версии { update-new } нужна система { $needs } или новее. У вас { $system }.
update-downloading = Скачивание версии { update-new }
update-progress = { $held } из { NUMBER($size) } МБ
update-paused = Пауза
update-broken = Соединение прервано. Повтор через { $number ->
    [one] { $number } секунду.
    [few] { $number } секунды.
   *[other] { $number } секунд.
}
update-unavailable = Сервер обновлений временно недоступен. Повтор через { $number ->
    [one] { $number } секунду.
    [few] { $number } секунды.
   *[other] { $number } секунд.
}
update-proxy-later = Прокси-сервер вашей сети сейчас не может установить соединение. Повтор через { $number ->
    [one] { $number } секунду.
    [few] { $number } секунды.
   *[other] { $number } секунд.
}
update-busy = Это обновление уже устанавливает другая запущенная копия { $app }.
update-downloaded = Версия { update-new } скачана
update-check-failed = Не удалось проверить обновления
update-download-failed = Не удалось скачать версию { update-new }
update-in-place = Ваша версия { $have } осталась на месте.
update-stop = Остановить
update-close = Закрыть
update-later = Позже
update-download = Скачать
update-again = Повторить
update-try-now = Повторить сейчас
update-cancel = Отменить
update-pause = Пауза
update-continue = Продолжить
update-show = Показать файл
# { $kind }: система, для которой пакет.
update-step-first = { $kind ->
    [macos] { $app } закроется, откроется образ диска.
    [windows] { $app } закроется, откроется установщик.
    [archive] { $app } закроется, откроется архив.
   *[linux] { $app } закроется, пакет откроется в центре приложений.
    }
update-step-second = { $kind ->
    [macos] Перетащите { $app } в «Программы» и нажмите «Заменить».
    [windows] Нажмите «Установить» (Install), потом «Готово» (Finish).
    [archive] Распакуйте папку поверх той, где сейчас лежит { $app }.
   *[linux] Нажмите «Установить» в центре приложений. Если его нет, скопируйте команду ниже, вставьте её в терминал, закройте { $app } и нажмите в терминале Enter.
    }
update-step-third = { $kind ->
    [windows] { $app } запустится и снова откроет ваши файлы.
   *[other] Запустите { $app }: ваши файлы откроются снова.
}
update-install = { $kind ->
    [macos] Закрыть { $app } и открыть образ
    [windows] Закрыть { $app } и открыть установщик
    [archive] Закрыть { $app } и открыть архив
   *[linux] Закрыть { $app } и открыть пакет
    }
update-open-failed = { $kind ->
    [macos] Не удалось открыть образ диска
    [windows] Не удалось запустить установщик
    [archive] Не удалось открыть архив
   *[linux] Не удалось открыть пакет
}
# Программа заменяет себя сама.
update-ready = Версия { update-new } готова к установке
update-ready-more = { $app } закроется, обновится и снова откроет те же файлы.
update-ready-lost = { $app } закроется, обновится и запустится снова. Что не восстановится, указано ниже.
update-restart = Перезапустить и обновить
update-stop-update = Остановить и обновить
update-install-failed = Не удалось установить обновление
update-in-place-open = Ваша версия { $have } осталась на месте, файлы открыты.
# { $old }: прежняя версия; { $path }: где она лежит.
update-not-back = Вернуть версию { $old } не удалось. Она лежит в { $path }.
# Систему просят, и ставит она.
update-system = Обновить
update-system-more = Система сама скачает и установит новую версию. { $app } можно не закрывать.
update-system-asks = Система может один раз спросить, можно ли программе { $app } обновлять себя.
update-installing = Установка версии { update-new }
update-installed = Версия { update-new } установлена
update-installed-more = Новая версия запустится при следующем открытии { $app }. Если перезапустить сейчас, те же файлы откроются снова.
update-installed-lost = Новая версия запустится при следующем открытии { $app }. Если перезапустить сейчас, не восстановится то, что указано ниже.
update-start-again = Перезапустить
update-not-yet = В репозитории этой версии ещё нет. Повторите через несколько минут.
update-in-front = Оставьте это окно поверх других и ещё раз нажмите «{ update-system }».
update-answer-first = Сначала ответьте на вопрос системы, затем снова нажмите «{ update-system }».
update-by-hand = Установить вручную
# Почему эта копия не может заменить себя.
update-hand-moved = macOS запускает эту копию из своей служебной папки: программу не перенесли в «Программы». Поэтому она не может обновить себя сама.
update-hand-image = { $app } запущен с образа диска и не может обновить себя сам.
update-hand-download = На этот раз установите обновление вручную: эта копия скачана из интернета. Следующие версии установятся сами.
update-hand-network = { $app } лежит на сетевом диске, и им могут пользоваться другие.
update-hand-locks = Программа не может блокировать файлы в папке своего кэша, поэтому не может обновить себя сама.
update-hand-installer = Эта копия установлена без установщика, поэтому не может обновить себя сама.
update-hand-folder = У программы нет прав на запись в папку, где она лежит, поэтому она не может обновить себя сама.
update-hand-others = В папке программы лежат посторонние файлы, поэтому она не может обновить себя сама.
update-hand-permissions = Новой версии нужны разрешения, которых нет у установленной, поэтому установите её вручную.
update-hand-another = В репозитории оказалась не та сборка, что подписана. Установите подписанную вручную.
update-copy = Скопировать команду
update-file = Проверка файла…
update-lost = Не сохранится:
update-lost-kinds = { $number ->
    [one] { $number } вид красок, заданный вручную
    [few] { $number } вида красок, заданные вручную
   *[other] { $number } видов красок, заданных вручную
    }
update-lost-hidden = { $number ->
    [one] { $number } скрытая краска
    [few] { $number } скрытые краски
   *[other] { $number } скрытых красок
    }
update-lost-configuration = конфигурация слоёв «{ $name }»
update-lost-layers = { $number ->
    [one] { $number } слой с изменённой видимостью
    [few] { $number } слоя с изменённой видимостью
   *[other] { $number } слоёв с изменённой видимостью
    }
update-lost-left-out = { $number ->
    [one] { $number } страница со скрытой частью
    [few] { $number } страницы со скрытыми частями
   *[other] { $number } страниц со скрытыми частями
    }
update-lost-substrate = материал, заданный вручную
# The name of the extension follows it.
update-lost-profile = профиль печати «{ $profile }» из расширения
update-lost-points = { $number ->
    [one] { $number } замеренная точка
    [few] { $number } замеренные точки
   *[other] { $number } замеренных точек
    }
update-lost-host = открыт другой программой, снова не откроется
# What it is follows, in the words of an extension.
update-lost-unsaved = не сохранено:
update-lost-report = набранный отчёт о проблеме
update-lost-pdf = PDF к отправленному отчёту: он отправлен не полностью
update-work-writing = Документ ещё записывается.
update-work-report = Отчёт ещё отправляется.
update-work-file = Файл ещё сохраняется.
update-wait = Подождать
update-stop-work = Остановить и закрыть { $app }
update-copies = Запущена ещё одна копия { $app }. Сначала закройте её окна, иначе программу не заменить. Её файлы сами снова не откроются.
update-no-opener = Система не смогла открыть пакет. Скопируйте команду, вставьте её в терминал, закройте { $app } и нажмите в терминале Enter.
update-only-close = Закрыть { $app }
update-checks = Проверять обновления:
update-checks-auto = Автоматически
update-checks-manual = Только по запросу
update-checks-note = Раз в день. Новая версия скачивается сама, а устанавливается только с вашего согласия.
update-checks-note-system = Раз в день. Новая версия устанавливается только с вашего согласия.
update-question = Проверять обновления автоматически?
update-question-where = Это можно изменить в настройках.
update-question-yes = Проверять автоматически
status-update = Версия { update-new } готова к установке
menu-update = Обновить до { update-new }…
update-last = Последняя проверка:
update-last-at = { update-day }, { $time }.
update-last-never = Ещё не было.
update-last-current = У вас последняя версия.
update-last-available = Вышла версия { update-new }.
update-last-needs = Для версии { update-new } нужна система { $needs } или новее.
update-last-unfit = Для вашего варианта установки новой версии пока нет.
update-last-person = Проверить обновления автоматически не удалось: нужно ваше участие. Нажмите «{ update-check-now }».
update-last-failed = Не удалось проверить обновления.
update-check-now = Проверить сейчас
command-app-update-check = Проверить обновления…
    .description = Проверить, не вышла ли новая версия программы.
command-app-update-download = Скачать обновление
    .description = Скачать новую версию или продолжить скачивание.
command-app-update-pause = Приостановить скачивание
    .description = Приостановить скачивание новой версии и сохранить скачанное.
command-app-update-cancel = Отменить обновление
    .description = Остановить проверку обновлений или отменить скачивание и удалить скачанное.
command-app-update-checks = Автоматическая проверка обновлений
    .description = Выбрать, проверять ли обновления автоматически раз в день.
command-app-update-install = Установить обновление
    .description = Проверить скачанный установщик, закрыть программу и запустить его.

# Программа не запустилась или осталась без видеокарты: окно сообщения или уведомление.
start-failed = Не удалось запустить { $program }
start-no-driver = { $system ->
    [linux] Не найден графический драйвер. Установите драйвер Vulkan для вашей видеокарты и запустите { $program } ещё раз.
   *[other] Не найден графический драйвер, который подходит для { $program }. Установите или обновите драйвер видеокарты.
}
start-graphics = Не удалось запустить графику: { $detail }
start-log = Подробности в файле { $path }
lost-title = Пришлось закрыть { $program }
lost-graphics = { $kept ->
    [yes] Видеокарта перестала работать, и запустить её снова не удалось. Запустите { $program } ещё раз: файлы откроются на прежних местах. Если это повторится, перезагрузите компьютер или обновите драйвер видеокарты.
   *[no] Видеокарта перестала работать, и запустить её снова не удалось. Если это повторится, перезагрузите компьютер или обновите драйвер видеокарты.
}
