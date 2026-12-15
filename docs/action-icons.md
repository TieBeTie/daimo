# Действия и их значки (interface-demo-task, пункт 9)

Источник: `main_window::icon_of` и `main_window::connector_action` в `core/crates/app/src`. Значки взяты из Lucide (`core/crates/trayui/icons`), у коннекторов значки их сервисов.

Вызов Codex Apps может передать сервис и действие через точку или двойное подчёркивание. Оба формата проходят через общий разбор и получают значок из одной таблицы сервисов.

| Действие | Инструменты | Значок | Пока выполняется |
|---|---|---|---|
| Чтение файла | read, Read, imageView | открытая книга (book-open) | «Читаю · путь» |
| Правка файла | edit, Write, Edit, MultiEdit, fileChange, draw | карандаш (pencil) | «Правлю · путь» |
| Поиск по файлам | search, Grep, Glob | лупа (search) | «Ищу · шаблон» |
| Поиск в интернете | web_search, WebSearch, webSearch | лупа (search) | «Ищу в интернете · запрос» |
| Чтение страницы | web_fetch, WebFetch | страница (file-text) | «Ищу в интернете · адрес» |
| Команда в оболочке | run, Bash, PowerShell, commandExecution | терминал (terminal) | «Выполняю · команда» |
| Переход | goto | маршрут (route) | — |
| Запись в память | remember | закладка (bookmark), фиолетовый цвет памяти | «Запоминаю» |
| Настройка и режим | set, mode | шестерёнка (settings), у компонентов свои: ухо, наушники, экран, отзыв | — |
| Подсказка и жалоба | hint, complaint | облачко (message-square) | — |
| Live и взгляд на экран | live, look | экран (monitor) | — |
| Ожидание | wait | многоточие (ellipsis) | — |
| Подключение коннектора | connect | чип (cpu) | — |
| Агент | Agent, Task, collabAgentToolCall | гаечный ключ (wrench) | «Поручаю агенту» |
| Gmail | mcp__gmail__…, codex_apps gmail | значок Gmail | «Gmail · действие», контекст раскрывается |
| Календарь | google_calendar, calendar | значок Google Calendar | «Calendar · действие» |
| Drive | google_drive, drive | значок Google Drive | «Drive · действие» |
| Docs | google_docs, docs | значок Google Docs | «Docs · действие» |
| Sheets | google_sheets, sheets | значок Google Sheets | «Sheets · действие» |
| Premiere | adobe_premiere, premiere | значок Premiere | «Premiere · действие» |
| Прочее | любой другой инструмент | гаечный ключ (wrench) | «Выполняю» |
