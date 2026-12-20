# FEATURES.md — полный перечень функций d256 Shell 1.9.0 (Этап 1; раздел 0 дополнен по версии 1.9.1)

Источник — старый код (`ui/src/*.ts`, `crates/core/src/*`, `src-tauri/src/main.rs`). Каждый пункт — чекбокс; отмечается, когда поведение воспроизведено в `./rust/` и проверено паритетным тестом.
Ссылки на файл:строку относятся к старому коду (относительно корня проекта). Полный каталог текстов (829 строк `t(...)`) — в конце, Приложение А.

## 0. Окно и запуск
- [ ] Заголовок «d256 Shell», начальный размер 1200×780, минимум 760×460, идентификатор `com.dest1256.d256shell` — [tauri.conf.json](../src-tauri/tauri.conf.json)
- [ ] Windows: без системной рамки, своя полоса заголовка 40 px, кнопки свернуть/развернуть/закрыть 46×32, область перетаскивания — [titlebar.ts](../ui/src/titlebar.ts)
- [ ] Linux: системная рамка (определение по userAgent) — [titlebar.ts](../ui/src/titlebar.ts)
- [x] Заголовок окна при большом числе вкладок (версия 1.9.1) — [titlebar.ts](../ui/src/titlebar.ts), [style.css](../ui/src/style.css) (`.brand`, `.tabs-wrap`, `.tabs`, `.tab`, `.tab-arrow`, `.tab-add`, `.drag`, `.caption`), тест [titlebar.spec.ts](../e2e/tests/titlebar.spec.ts):
  - логотип «d256 Shell» не сжимается и не переносится (`flex: none; white-space: nowrap`); место под кнопки окна 3×46 px зарезервировано всегда, вкладки под них не заезжают;
  - вкладки сначала сужаются пропорционально ширине (`flex: 0 1 auto`) до минимума **104 px** (у Home тоже; шире 220 px вкладка не бывает), между вкладками 1 px; в минимальной вкладке остаются значок, точка состояния, начало заголовка с многоточием и крестик;
  - потом полоса прокручивается **колесом мыши** (вниз — вправо; боковое колесо тоже) без полосы прокрутки; на краю, где есть что показать, появляется **стрелка** 22×30 px (щелчок — на 200 px, плавно); стрелка слева видна при прокрутке > 1 px, справа — пока справа есть скрытое;
  - **активная вкладка** всегда в видимой области: при переключении, при открытии новой и при запуске (запас 10 px, чтобы были видны скруглённые «уши»); при изменении размера окна прокрутка только ограничивается;
  - **«+»** (34×30, отступ слева 4 px) стоит сразу за видимой частью полосы и не уезжает за край;
  - всегда остаётся свободная область **не уже 48 px** для перетаскивания окна (двойной щелчок по ней — развернуть);
  - полный заголовок вкладки — всплывающая подсказка (`title`); при вкладках слева полоса и «+» скрыты;
  - кнопки окна: значки 12 px, у развёрнутого окна «развернуть» меняется на «восстановить».
- [ ] GUI-подсистема, фатальные ошибки — нативный MessageBox — [main.rs](../src-tauri/src/main.rs)
- [ ] Очистка `staging/` при старте и выходе — [paths.rs](../crates/core/src/paths.rs)
- [ ] Один экземпляр данных: папка `data` рядом с exe / `D256SHELL_DATA_DIR` / Linux-пакет `~/.local/share/d256shell` — [paths.rs](../crates/core/src/paths.rs)
- [ ] Блокировка F5 и Ctrl+R (перезагрузка страницы) — [main.ts](../ui/src/main.ts) (в Rust-версии неактуально, но F5 в проводнике должен обновлять)
- [ ] Контекстное меню браузера заблокировано, кроме полей ввода/редактора/терминала в режиме «menu» — [main.ts](../ui/src/main.ts)
- [ ] Закрытие окна при несохранённых изменениях редактора — подтверждение — [shell.ts:1219-1226](../ui/src/shell.ts#L1219)
- [ ] Автоблокировка через N минут простоя (0 = выкл), никогда при несохранённых изменениях — [shell.ts:1229](../ui/src/shell.ts#L1229)
- [ ] Горячие точки drag-out (перетаскивание файлов из окна в Проводник) — `drag_out` в [main.rs](../src-tauri/src/main.rs)
- [ ] Перетаскивание файлов из Проводника в окно = загрузка — [explorer.ts](../ui/src/explorer.ts)
- [ ] Проверка обновлений (GitHub `dest1256/d256-Shell`, latest release, таймаут 8 с, раз в сутки, «пропустить версию») — [updates.ts](../ui/src/updates.ts)

## 1. Экраны входа
- [ ] «Create a master password» (мин. 8 символов, подтверждение) — [main.ts](../ui/src/main.ts)
- [ ] «Master password» (разблокировка), ошибка неверного пароля, ограничение на повторы — [main.ts](../ui/src/main.ts)
- [ ] Кнопка восстановления из резервной копии (`vault.bin.bak`) — [main.ts](../ui/src/main.ts)
- [ ] Сообщения vault_corrupt / vault_missing / locked — [vault.rs](../crates/core/src/vault.rs)
- [ ] Смена мастер-пароля (диалог) — [dialogs.ts](../ui/src/dialogs.ts)
- [ ] Кнопка «Lock» на панели — [shell.ts](../ui/src/shell.ts)

## 2. Главное окно (shell.ts)
- [ ] Вкладки (положение top/left, настройка `tabs_position`), закрепление «Home», перетаскивание порядка? (уточнить на Этапе 2) — [shell.ts:522](../ui/src/shell.ts#L522)
- [ ] Типы вкладок: Home, SSH-терминал, локальный терминал, SFTP-менеджер (две панели), редактор файла, монитор (диспетчер задач), скрипт, заметка
- [ ] Левая рейка 44 px: сессии, терминалы, скрипты, заметки, SFTP, папки — [shell.ts](../ui/src/shell.ts)
- [ ] Боковая панель: ширина 280 (200–560), сворачивание (Ctrl+B), разделитель 5 px, сохранение в prefs
- [ ] Панель инструментов: Session / Connect / Panel / Duplicate / SFTP | Master password / Settings | Lock
- [ ] Быстрое подключение `user@host[:port]` — [shell.ts:839](../ui/src/shell.ts#L839)
- [ ] Строка состояния 24 px
- [ ] Запоминание вкладок (`restore_tabs`, `saved_tabs`, `SavedTab`): терминалы сделаны в 6(б), остальные виды и скрипты (`restore_scripts`) — Этап 8
- [ ] Подтверждение перезапуска терминала (`confirm_restart`)
- [ ] Горячие клавиши ([shell.ts:1198-1215](../ui/src/shell.ts#L1198)):
  - [ ] Ctrl+Tab / Ctrl+Shift+Tab — переключение вкладок (везде, в т.ч. в терминале)
  - [ ] Ctrl+B — сайдбар, Ctrl+T — новая вкладка, Ctrl+W — закрыть, Ctrl+D — дублировать: вне терминала с Ctrl, в терминале только с Ctrl+Shift
  - [ ] Ctrl+Shift+R — перезапуск терминала
- [ ] Дублирование терминала: чтение `/proc` через SFTP (cwd, foreground, env VIRTUAL_ENV/CONDA, вложенные su/sudo) — [clone.ts](../ui/src/clone.ts), [context.rs](../crates/core/src/context.rs); режимы `clone_mode` ask/auto/view
- [ ] Строгая очерёдность стартовых строк (тишина 500 мс, макс 12 с, пауза 400 мс) — [terminal.ts](../ui/src/terminal.ts)

## 3. Сессии (серверы) и подключение
- [ ] Список серверов (SSH и SFTP-only `kind`), форма сервера: name, host, port, username, password, initial_dir, ssh_extra_args, key_path, key_passphrase, key_data — [dialogs.ts](../ui/src/dialogs.ts)
- [ ] Импорт ключа из файла в хранилище; ключ-файл для терминала пишется в `staging/keys-<id>/key` (права 600) — [terminal/ssh.rs](../crates/core/src/terminal/ssh.rs)
- [ ] Подключение: overlay прогресса — [connect.ts](../ui/src/connect.ts)
- [ ] Диалог нового хоста (отпечаток, «Trust & continue»), диалог смены ключа (danger, двойное подтверждение), revoked — [connect.ts](../ui/src/connect.ts), [known_hosts.rs](../crates/core/src/known_hosts.rs)
- [ ] Ввод пароля/2FA (опрос подсказок каждые 200 мс), «Update the saved server password», повтор при неверном пароле (до 3)
- [ ] Диалог ошибки с «Details»
- [ ] Порядок аутентификации: none → публичный ключ → пароль (одна попытка) → keyboard-interactive до 8 раундов — [sftp/conn.rs](../crates/core/src/sftp/conn.rs), [prompt.rs](../crates/core/src/prompt.rs)
- [ ] Keepalive 30 с × 4; инициализация SFTP 15 с
- [ ] Коды ошибок (timeout, network, host_key_changed/revoked/rejected, auth_failed, auth_cancelled, key_error, key_rejected, no_auth_method, protocol, sftp_unavailable, connection_lost, no_session …) и их тексты

## 4. Терминал (xterm.js 6) — см. DATA_FORMATS.md §«Терминал»
- [ ] Старый терминал: системный `ssh` в PTY + SSH_ASKPASS/expect. **В Rust: russh-канал + alacritty_terminal, пароль из vault нативно — см. «Принятые решения» и §13.2** — [terminal/*](../crates/core/src/terminal)
- [ ] Локальные оболочки: PowerShell, PowerShell 7, cmd, WSL-дистрибутивы, Git Bash; Unix: $SHELL + /etc/shells; профили пользователя (`shell_profiles`, до 100), `startup_profile` — [localshell.rs](../crates/core/src/localshell.rs), [sections.ts](../ui/src/sections.ts)
- [ ] Поиск (Ctrl+Shift+F; Enter / Shift+Enter / Esc, инкрементальный) — [terminal.ts:170](../ui/src/terminal.ts#L170)
- [ ] Копирование/вставка: Ctrl+Shift+C / Ctrl+Shift+V; правая кнопка: `copy-paste` (копировать выделение / вставить) или `menu` — [terminal.ts:486](../ui/src/terminal.ts#L486)
- [ ] Масштаб: Ctrl+колесо, Ctrl+= / Ctrl+- / Ctrl+0 (6–48, сохраняется в настройки) — [terminal.ts:222,503](../ui/src/terminal.ts#L222)
- [ ] Колесо мыши → стрелки в alt-screen (`wheel_mode`)
- [ ] Предупреждение при вставке (≥ `paste_warn_lines` строк или > `paste_warn_bytes`), редактируемый диалог, Ctrl+Enter — [terminal.ts:72](../ui/src/terminal.ts#L72)
- [ ] Bracketed paste
- [ ] Конец сеанса: «[Session ended, code {0}. Enter reconnects, Esc closes the tab]»; ошибка запуска: «Enter retries, Esc closes the tab»
- [ ] Ссылки (web-links) открываются в браузере
- [ ] Unicode 11 ширины, курсор bar/block/underline с миганием, scrollback 100–1 000 000, 28 цветовых схем
- [ ] Ввод через очередь (порядок), `typeLine`, отслеживание venv/conda

## 5. SFTP-проводник (explorer.ts, explorer-extra.ts)
- [ ] Виртуализированный список, строка 26 px, столбцы Name/(Owner)/Size/Modified/Mode, сортировка (папки первыми), строка `..`
- [ ] Скрытые файлы (показ по умолчанию, переключатель), хлебные крошки, поле пути (Enter/Esc)
- [ ] Клавиатура: стрелки, Home/End, PageUp/Down, Shift-выделение, Insert, Ctrl+A/C/X/V, Ctrl+N / Ctrl+Shift+N, F2, F5, Delete, Backspace, Enter, type-ahead (900 мс) в менеджере — [explorer.ts:486-560](../ui/src/explorer.ts#L486)
- [ ] Контекстные меню строки и пустой области (метки и подсказки клавиш — Приложение А) — [explorer.ts:754-800](../ui/src/explorer.ts#L754)
- [ ] Переименование (выделение без расширения), удаление (счётчик; локально — в корзину, на сервере — навсегда), создание файла/папки
- [ ] chmod (диалог, рекурсивно: файлы/папки/оба, симлинки не трогать), chown/chgrp (диалог с подсказками имён из `/etc/passwd`,`/etc/group`, рекурсивно) — [explorer-extra.ts](../ui/src/explorer-extra.ts)
- [ ] Свойства, копировать путь, вставка в папку, копии «name (copy)», «name (3)»
- [ ] Перетаскивание внутри панели = перемещение с подтверждением «Move?» + «не спрашивать в этой сессии»; между панелями; drag-out; drop из Проводника
- [ ] Баннеры: потеря соединения, SFTP недоступен; строка состояния
- [ ] Блокировка операций над не-UTF-8 именами (`name_lossy`)

## 6. SFTP-менеджер двух панелей (sftpmgr.ts)
- [ ] Две панели (локальная/удалённая), деревья папок (28 % высоты), фильтр, цветовое сравнение only/newer/diff (допуск mtime 2 с)
- [ ] Журнал (500 строк, 76 px), панель F-клавиш (F2 Rename, F3 View, F4 Edit, F5 Copy, F6 Move, F7 New folder, F8 Delete, F9 Terminal, Alt+X) — [sftpmgr.ts:301-308](../ui/src/sftpmgr.ts#L301)
- [ ] Tab переключает панель
- [ ] Очередь передач (вкладки Queued / Failed / Successful, повтор, отмена, очистка), параллельность `parallel_transfers` 1–8 — [transfers.ts](../ui/src/transfers.ts), [xfer.rs](../crates/core/src/xfer.rs)
- [ ] Вопросы о конфликтах: Skip / Keep both / Replace(Merge), «Apply to all»
- [ ] Передача: temp `.name.d256shell-<rand>.part`, проверка размера, замена с откатом через `.bak`, чанк 128 КиБ, MAX_DEPTH 64, `keep_mtime`, `compress_uploads`
- [ ] Предложение архива (папка или ≥ 20 файлов; tar.gz; команда распаковки печатается в терминал пользователя после подтверждения)
- [ ] Перемещение = копирование, затем удаление оригиналов, только если всё дошло
- [ ] Восстановление состояния вкладки

## 7. Редактор (CodeMirror 6) — см. DATA_FORMATS.md §«Редактор»
- [ ] Открытие/сохранение удалённых файлов через SFTP (`edit_open`/`edit_save`), атомарная запись
- [ ] Бинарный файл (NUL) → отказ/«open anyway»; лимит `editor_limit_mb`; BOM; EOL (lf/crlf/mixed → вопрос при сохранении)
- [ ] 28 кодировок, определение, пометка «guessed», строгое круговое правило — [encodings.ts](../ui/src/encodings.ts), [codec.rs](../crates/core/src/sftp/codec.rs)
- [ ] Конфликт (изменён на сервере) → diff MergeView; файл удалён → пересоздать; чужой владелец / каталог не доступен для записи → «Write in place»; connection_lost → переподключение и повтор один раз
- [ ] Ctrl+S, Ctrl+H, Ctrl+G; перенос строк; строка состояния «Line {0}, column {1} · {2}{3} · {4}»
- [ ] Локальные скрипты и заметки (ScriptPane/NotePane): автосохранение заметок 700 мс — [localedit.ts](../ui/src/localedit.ts)

## 8. Монитор (monitor.ts, moncol.ts, taskmgr.ts)
- [ ] Выборки через SFTP-чтение `/proc`, `/sys` (команды на сервере не выполняются; **на движке OpenSSH — долгоживущий цикл на сервере, см. «Решения после Этапа 5 (в)»**); локальный: PDH (Windows), nvidia-smi, /proc,/sys (Linux)
- [ ] Мини-панель 28 px: CPU, RAM, Swap, Load, CPU temp, GPU 3D/CUDA/VRAM/temp·power, Network, Uptime + 5 sparkline
- [ ] Колонка монитора (ширина 260–900, по умолчанию 340), выбор индикаторов (cpu, mem, gpu3d, cuda, vram, gputemp, cputemp, disk, net, procs), `monitor_cols`, `monitor_col_target`
- [ ] Вкладка в стиле «Диспетчера задач»: CPU по ядрам/общий, память, диски, интерфейсы, GPU, процессы; частота 250 мс…30 с, пауза, своя 100–60000
- [ ] Опрос только пока видно; история ≤ 700 точек; общий монитор на цель (`local`, `server:<id>`, `adhoc:<tab>`)

## 9. Скрипты, заметки, папки, значки
- [ ] Скрипты (.bat/.cmd/.ps1/.sh): свои в хранилище, ссылки по пути, drop-зона, «locate missing file», переименование через `script_names`, запуск в терминале с нужной оболочкой — [sections.ts](../ui/src/sections.ts), [service/local.rs](../crates/core/src/service/local.rs)
- [ ] Миграция старых `scripts/` в хранилище (сообщение «Scripts moved into the encrypted vault: {0}»)
- [ ] Заметки (список, автосохранение)
- [ ] Папки (вложенные, произвольное содержимое), перенос перетаскиванием, `placement` — [folders.ts](../ui/src/folders.ts)
- [ ] Значки: 20 встроенных глифов + импорт изображений — [iconkit.ts](../ui/src/iconkit.ts), [icons.ts](../ui/src/icons.ts)

## 10. Настройки (dialogs.ts, settings.ts)
Вкладки General / Appearance / Terminal / Files and SFTP / Monitor / Security / About. Все поля `settings.json` — в DATA_FORMATS.md §2.
- [ ] Язык (auto + 8 языков), 15 тем приложения, авто-светлая/тёмная, «взять тему из схемы терминала», 28 схем, шрифт/размер, курсор, scrollback, правая кнопка, колесо, лимиты вставки, параллельность, mtime, лимит drag-out, лимит редактора, автоблокировка, `clone_mode`, монитор вкл/интервал, `sftp_log/trees/keys`, `check_updates`, `confirm_restart`, `restore_tabs`, `restore_scripts`, `compress_uploads`, путь ssh и режим автопароля (`auto_password`)
- [ ] О программе: © 2026 dest1256, MIT, лицензии библиотек ([about.ts](../ui/src/about.ts), `ui/src/licenses.txt`)

## 11. Локализация
- [ ] 8 языков: en, ru, es, de, fr, pt-BR, zh-CN, ja; ключи — английский текст, 705 ключей интерфейса; «auto» берёт язык системы — [i18n.ts](../ui/src/i18n.ts), [locales/](../ui/src/locales)

## 12. Журнал и безопасность
- [ ] `logs/d256shell.log` с ротацией 1 000 000 байт (.1…​.3), формат `"<unix secs> [INFO|ERROR] msg"`, без паролей — [logging.rs](../crates/core/src/logging.rs)
- [ ] Argon2id + XChaCha20-Poly1305, zeroize, пароли не в argv/логах/ошибках
- [ ] Известные хосты в формате OpenSSH — не трогать чужие строки, атомарная запись

## 13. Поведения, найденные при чтении hub.rs, sftp/conn.rs, context.rs, clone.ts и e2e-тестов (дополнение)

Источники: [hub.rs](../crates/core/src/hub.rs), [sftp/conn.rs](../crates/core/src/sftp/conn.rs), [terminal/context.rs](../crates/core/src/terminal/context.rs), [clone.ts](../ui/src/clone.ts), [e2e/tests/](../e2e/tests) (21 файл, ~3990 строк; прочитаны целиком terminal, restore, tabmenu, snapshot, v19 и hub/conn/context/localport/clone; остальные — по заголовкам тестов и ожидаемым текстам).

### 13.1 Подключение и сессии (hub.rs, conn.rs)
- [ ] Порядок входа: TCP (таймаут 15 с) → handshake (сторожевой таймер 15 с **не считает время ожидания пользователя**, `WaitGuard`) → `none`-аутентификация → ключ (если задан) → пароль / keyboard-interactive → SFTP-подсистема (ответ ждём до 15 с).
- [ ] Политика пароля: **ровно одна** автоматическая попытка с сохранённым паролем; неверный пароль не повторяется сам (fail2ban); любой дальнейший/необычный запрос (2FA, второй запрос пароля) уходит пользователю. В keyboard-interactive до 8 раундов; сохранённый пароль подставляется один раз в запрос класса «Password».
- [ ] Ключ: сначала `none`, затем `publickey`; если у сервера нет `publickey` — «The server does not accept key login (the publickey method is disabled).»; зашифрованный ключ: сохранённая парольная фраза, затем до 3 запросов пользователю («Passphrase for the key {label}:»), 4 раунда; «partial success» (ключ + второй фактор) допускается; ключ отвергнут без пароля → `key_rejected`.
- [ ] Порядок алгоритмов ключа хоста: типы, уже записанные в known_hosts для этого хоста, идут первыми (иначе ложное «ключ изменился»).
- [ ] Keepalive 30 с, до 4 пропусков; `TCP_NODELAY`.
- [ ] Проверка ключа хоста: Match / Unknown (вопрос пользователю, запись в known_hosts) / Changed (отказ, `details` с отпечатком и известными типами; замена только явным действием `replace_host_key`, UI спрашивает дважды) / Revoked (`@revoked`) / сертификаты хоста не поддерживаются.
- [ ] Вопросы пользователю: очередь `Prompts` (`poll_prompts(attempt)` / `answer_prompt(id, accept|value)`), таймаут вопроса 300 с (→ отмена), `cancel(attempt)` снимает все вопросы попытки. **В Rust-версии** это может быть обычный канал в UI-поток без опроса, но поведение (одновременные вопросы, отмена, таймаут 300 с) сохранить.
- [ ] Общее соединение: вторая вкладка того же сохранённого сервера с теми же host/port/user/ключом/паролем **использует то же соединение SFTP** (без второго входа и второго кода 2FA); сравнение по `server_id`.
- [ ] Незавершённые временные файлы (`stale`) мёртвой сессии того же host/port/user переходят в новую сессию и чистятся ею.
- [ ] SFTP недоступен (отключён/запрещён, dropbear/OpenWrt): вход считается успешным, терминал работает, панель файлов показывает объяснение (`sftp-unavailable`), окно ошибки не открывается; текст подсказывает `opkg install openssh-sftp-server`.
- [ ] Второй («лёгкий») SFTP-канал `light()`: для мелких чтений (/proc, /sys, контекст терминала) — по одному запросу за раз; при отказе сервера открыть второй канал — откат на основной.
- [ ] Имена владельцев: SFTP v3 отдаёт только числа → `/etc/passwd` и `/etc/group` читаются как обычные файлы; перечитываются не чаще раза в минуту и только если id не найден (принудительно — не чаще раза в 2 с); LDAP-пользователи остаются числами.
- [ ] Операции проводника: mkdir, touch, rename, chmod (рекурсивно, отдельно файлы/папки), chown (имя или число, рекурсивно; «This server has no user/group “x”. Type another name or a number.»), count (папки/файлы), move/copy/delete **с продолжением после ошибки по каждому элементу** (`done` + `errors[{path,message}]`); при потере связи — `connection_lost`.
- [ ] `transfer_plan`: какие из путей конфликтуют с целью (upload — удалённая сторона, download — локальная) → `{path, name, exists, is_dir}`.
- [ ] Редактор: `edit_open` (`new` — файл создаётся при первом сохранении, лимит МБ, кодировка), `edit_save` (BOM, EOL, кодировка, `base` для обнаружения конфликта, `force`, `allow_foreign`, `in_place`); при потере связи сообщение «…The editor content is kept in the window; reconnect and press Ctrl+S again.»
- [ ] Монитор: выборка из `/proc` по SFTP, `ms` — время запроса; нет /proc → `monitor_unavailable`.
- [ ] `disconnect`: отмена передач сессии, закрытие её терминалов, закрытие SFTP только если на него больше никто не ссылается (`Arc::try_unwrap`).
- [ ] `update_server_password`: новый пароль применяется ко всем открытым сессиям этого сервера (переподключение терминала).
- [ ] Ключ из vault для терминала: **расшифрованная копия пишется в staging-папку программы** (не в системный temp), удаляется при закрытии терминала или при ошибке открытия (`KeyDirGuard`).

### 13.2 Терминал и дублирование (clone.ts, context.rs, localport.rs)
- [ ] **Один терминал = своё TCP-подключение/вход** (в старой версии — отдельный процесс `ssh`; второй код 2FA запрашивается заново). В Rust-версии это нужно сохранить (отдельное russh-соединение на терминал), иначе у всех терминалов один клиентский порт и «дублирование» не отличит оболочки.
- [ ] «Определение оболочки терминала» без запуска команд: клиентский порт соединения терминала (в старой версии — `GetExtendedTcpTable`/`/proc/net/tcp` по pid ssh; **в Rust — локальный порт собственного сокета, проще**) ищется в `SSH_CONNECTION`/`SSH_CLIENT` у лидеров сессий с tty в `/proc/*/environ` (stat — по 48 штук, environ — по 32; берётся наименьший pid).
- [ ] Далее: `cwd` внутренней оболочки (`readlink /proc/<pid>/cwd`, без « (deleted)»), foreground-группа (`tpgid`), цепочка `su/sudo/bash` (launcher + inner shell), argv программы переднего плана, переменные `VIRTUAL_ENV`, `VIRTUAL_ENV_PROMPT`, `CONDA_DEFAULT_ENV`, `CONDA_PREFIX`, `PYENV_VERSION`, root-ли пользователь (Uid в status).
- [ ] План дублирования (`buildPlan`): `cd <cwd>` → активация venv (`. <venv>/bin/activate`, `conda activate X`, либо то, что пользователь вводил в этом терминале — `envCommands`) → команда переднего плана (если это не оболочка); при вложенной оболочке впереди `launcher` (`su - user`): для root остаётся полный список, для обычного пользователя после пароля остальное вводится вручную (в список попадает только launcher). Кавычки POSIX (`shq`).
- [ ] Список «полноэкранных» программ (по умолчанию «показывать прежний вывод» выключено): btop, bpytop, htop, top, atop, glances, nmon, iotop, iftop, nvtop, ncdu, mc, vim, vi, nvim, nano, less, more, man, tmux, screen, watch, emacs.
- [ ] Диалог дублирования (`clone-dialog`): краткое «Found on the server: …» (folder / venv / conda / login / running), редактируемый список команд (по строке), «Show the earlier terminal output on top», «Do not ask again», кнопки Cancel / «Output only, no commands» / Duplicate. Режим `clone_mode`: `ask` / `auto` (сразу, без диалога; при ошибке тост «Copy without commands: …») / `view` (только вывод). Ожидание контекста — не более 25 с, тост «Finding out what is going on in the terminal…».
- [ ] Копия — вторая **живая** оболочка справа (`side-col`, до нескольких копий, закрытие с подтверждением); команды печатаются в новую оболочку после приглашения; ответы терминала на запросы оболочки (ESC[6n, как у BusyBox ash) не должны отменять ввод команд; исходный терминал и копия независимы.
- [ ] Перезапуск терминала SSH-вкладки: новая оболочка на том же соединении, файлы и проводник остаются; диалог «The files and the explorer stay…».

### 13.3 Вкладки (restore.spec, tabmenu.spec, v19.spec)
- [ ] Запоминание вкладок (`restore_tabs`, `saved_tabs`): пишется в `settings.json` с задержкой (debounce) во время работы; виды: `ssh` (title, dir, files[], active), `sftp`, `note`, `run` (запущенный скрипт; `restore_scripts` — запускать ли заново), без паролей/секретов; порядок вкладок сохраняется.
- [ ] После запуска: активная вкладка подключается сразу, остальные — «серые» (`lazy-tab`) и подключаются при открытии или по «Connect now»; удалённый сервер пропускается; несостоявшееся подключение оставляет серую вкладку с повтором; «чистый старт» (`restore_tabs=false`) стирает записанное.
- [ ] Меню вкладки (правая кнопка): Restart (Ctrl+Shift+R; если программа работает — спрашивает, `confirm_restart`, «не спрашивать» → `false`; завершённая — без вопроса; запускается **новая версия файла скрипта**, экран очищается, та же вкладка), Duplicate, Close others, Close tabs to the right (отключены, если нечего закрывать; каждая работающая вкладка подтверждается); у вкладки Home меню нет; системное меню браузера не показывается.
- [ ] Состояние вкладки: `data-state` ok / off / (connecting) — индикатор у заголовка.
- [ ] Папки (v19): создание, вложенность, drag-and-drop элементов (сервер, скрипт, заметка) мышью с «задержкой над кнопкой Folders — раздел открывается», перетаскивание папки в пустое место = в корень, двойной клик открывает элемент (сервер подключается), раскрытое состояние папок запоминается, удаление папки ничего не удаляет (элементы поднимаются), некорректные запросы отклоняются.
- [ ] Перетаскивание между панелями SFTP-менеджера = копирование (как F5), исходник остаётся.
- [ ] Диалог владельца: подсказки имён с сервера (`owner-users/owner-groups`), «Give a user or a group», рекурсивная смена, ошибка «no group» как alert.

### 13.4 Терминал: поведение, закреплённое тестами
- [ ] Ctrl+C уходит на сервер как `^C`; Ctrl+B/Ctrl+W внутри терминала идут на сервер, в приложение — только Ctrl+Shift+B (боковая панель в SSH-вкладке скрыта автоматически).
- [ ] Размер терминала доходит до сервера (`stty size`); поток UTF-8 без потерь (scrollback 10 000 строк в тесте).
- [ ] Вставка: многострочная и очень длинная (≥ порога) — окно подтверждения «Paste N lines», счётчик следует за правкой текста, Ctrl+Enter — вставить сразу, пустой текст = отмена; bracketed paste — оболочка не выполняет вставленное без Enter.
- [ ] Колесо мыши в alt-screen с включённым mouse tracking отправляет стрелки (`^[[A`/`^[[B`, по 3 за шаг).
- [ ] Окончание: «Session ended, code N», Enter — переподключение в той же вкладке, Esc — закрыть вкладку без подтверждения.
- [ ] Строка `..` вверху списка проводника (кроме корня) — переход на уровень вверх; Delete на ней ничего не делает.
- [ ] Виртуализированный список: 10 000 файлов, «Objects: 10000».

### 13.5 Прочее, что подтверждают e2e-тесты и что уже есть выше
Кодировки редактора (windows-1251/KOI8-R/UTF-8, перечитать, конвертировать при сохранении, символ вне кодировки не теряется), язык «auto» следует языку системы, сообщения ядра переводятся (**через `tm()` — сопоставление английского текста ошибки с ключами каталога по шаблону `{0}`; в Rust-версии тексты ошибок бэкенда должны совпадать с ключами каталога дословно — см. Приложение Б**), темы с предпросмотром и «Cancel возвращает сохранённую», 28 схем терминала с поиском, архив папки в tar.gz для загрузки (вопрос «one by one / do not offer again»), локальная корзина в SFTP-менеджере, локальный монитор (GPU/диски/Температура, ticks), монитор сервера (только видимые части), обновления (новая версия объявляется, не ставится; «Check now», «latest version»), «Wrong master password», повреждённый `vault.bin` → восстановление из `.bak`.

## 14. Дополнения по построчному чтению всех 21 e2e-файла (после первого раунда)

Прочитаны построчно: все `e2e/tests/*.spec.ts`, `helpers.ts`, `fixtures.ts`, `playwright.config.ts`, `args.rs` (весь). Ниже — то, что не было отражено выше или было неточно.

### 14.1 Вход, список, форма сервера
- [ ] Мастер-пароль: ≥ 8 символов, повтор должен совпасть («do not match»), «Wrong master password» при входе и при смене; в `vault.bin` нет открытого текста (ни пароля, ни хоста); после смены пароля `.bak` хранит версию **до** смены; повреждённый `vault.bin` → сообщение «damaged» + кнопка «restore» (из `.bak`).
- [ ] Форма: имя/хост/пользователь/порт/пароль (глаз показывает пароль), «Test connection» (спрашивает ключ хоста; «Connection successful»; сессия не остаётся открытой; форма остаётся), хост вида `-oProxyCommand=evil` → «Invalid server address», поиск в списке («Nothing found»), копия сервера (`dup`), удаление с подтверждением, пометка «· key» у серверов с ключом, строка вида `user@host:port`.
- [ ] Быстрое подключение `user@host` (строка `quick`): неверный адрес → alert с `user@host`; затем вопрос ключа хоста и пароля.
- [ ] Отмена подключения к недоступному серверу (`connecting` + `connect-cancel`); неверный сохранённый пароль → диалог (`wrong-password`, «сохранить» отмечен по умолчанию, новый пароль сохраняется в vault); 2FA: код запрашивается при входе SFTP и **ещё раз** при входе терминала.
- [ ] Ключи: путь к файлу или текст в форму (хранится в vault, больше не показывается: `key-stored-note`, `has_key_data`, список не содержит `PRIVATE KEY`), `key_read` проверяет файл (`.ppk` → «PuTTY», `.pub` → «public», чужой ключ → «did not accept the private key», мусор → «not a private key»), passphrase: сохранённая не спрашивается, несохранённая — диалог «Key passphrase» с маскированным полем, дважды (SFTP и терминал).
- [ ] SFTP-only соединения (`kind: "sftp"`): отдельный раздел рейки `rail-sftp`, форма «New/Edit SFTP connection» без поля аргументов, не показываются среди сессий, открываются в менеджере без терминала; F9 → «This is an SFTP-only connection: it has no terminal.»; «+» в панели создаёт соединение того раздела, который открыт.

### 14.2 Проводник
- [ ] Столбцы: имя, владелец (только SFTP; подсказка `user:group`), размер, дата, права; заголовки сортируются (▲/▼); папки всегда первыми; числовая («natural») сортировка (`f10000` последний); строка `..`; адресная строка, Backspace, «домой», «вверх»; скрытые файлы показываются по умолчанию (`hidden-toggle`); имена не в UTF-8 помечены (`.lossy`) и не открываются (alert «…UTF-8»); симлинк на папку открывается с канонизацией пути; «No access rights» — путь не меняется.
- [ ] Операции: новая папка/файл (файл создаётся только при первом сохранении в редакторе; существующее имя → «already exists»), переименование F2, копирование/вырезание/вставка Ctrl+C/X/V с суффиксами « (copy)», « (copy 2)», контекстное меню (New folder, Paste into folder, Permissions…, Owner and group…), chmod из октального поля (показывает `-rw-------`), удаление с подтверждением и числом объектов («3 folders»), перетаскивание внутри панели в папку с подтверждением (`move-confirm` с путём назначения, подсветка `drop-target`).
- [ ] Передачи: выбор файлов (диалог ОС), очередь (`xfer-row`, состояния), конфликт: Replace / Skip / Keep both («name (1).ext»), временные файлы загрузки `.d256shell-*` удаляются, папки вверх/вниз рекурсивно.
- [ ] Редактор: CRLF сохраняется (индикатор), точка «не сохранено», Ctrl+S, конфликт «файл изменился снаружи» с окном различий (merge-вид слева/справа) → отмена или «save anyway»; закрытие с несохранёнными — вопрос; бинарный файл — отказ («binary»); два файла рядом как панели вкладки; кодировки: автоопределение windows-1251 («detected automatically»), повторное чтение в другой кодировке, «save as» другая кодировка/BOM, символ вне кодировки → ошибка «cannot be written in the encoding» и **ничего не записывается**.

### 14.3 Локальные разделы
- [ ] Терминалы: список профилей (`profile-item`), двойной щелчок открывает, редактор профилей (`profiles-edit`: имя/программа), закрытие работающей оболочки — подтверждение; автозапуск оболочки при старте (`startup_profile` вида `auto:…`), вкладки слева (`tabs_position=left`, `vtab-*`, колонка `open-tabs`).
- [ ] Локальный проводник слева от локального терминала (без загрузки/скачивания и без столбца владельца), файл открывается панелью рядом с терминалом, Delete — подтверждение, Ctrl+C/V с « (copy)».
- [ ] Скрипты: создать (имя + расширение из списка), редактор с сохранением Ctrl+S (статус «Saved»), **собственные скрипты хранятся зашифрованно в vault, не файлом в `data/scripts`**; ссылки на файлы (`sc-link`, значок 🔗, файл не копируется; пропал — серая строка «file not found», удаление ссылки не трогает файл); переименование (`script_names`, под именем показывается имя файла); одиночный клик выделяет, двойной запускает, повторный запуск переключает на уже работающую вкладку, «run copy» запускает вторую, «edit» только открывает редактор; выбор кодировки/BOM/EOL (сохраняются в vault).
- [ ] Заметки: любое название, автосохранение (статус «Saved»), шифруются в vault (в `vault.bin` нет открытого текста), удаление с подтверждением, «No notes yet».
- [ ] Значки: встроенные (например `bolt`) или свой файл (копируется в `data/icons/`, `<name>.png`, показывается как картинка), сброс; запоминаются в `settings.icons`.
- [ ] Рейка: клик по активной иконке сворачивает/разворачивает панель, по другой — переключает и разворачивает; панель скрывается в SSH-вкладке и возвращается на Home; Ctrl+B / кнопка Panel; разделитель меняет ширину; окно 800×500 не ломает раскладку; горизонтального скролла нет.

### 14.4 Монитор (подробно)
- [ ] Полоса под терминалом: числа слева (`mon-cpu`, `mon-mem` «NN% … of …», `mon-net` с «↓»), мини-графики справа через зазор; терминал не перекрывается; клик открывает вкладку «Монитор» (как «Производительность» в диспетчере задач): список ресурсов слева (cpu, mem, disk-*, net-*, gpu-*, procs), справа — детали (графики по ядрам, использование, скорость, потоки, время работы `d:hh:mm:ss`, модель процессора; память: полоса used/cache/free; диск: активное время, ответ (ms), чтение/запись, ёмкость/тип HDD|SSD/модель из `/sys`; сеть: отправка/приём в bit/s).
- [ ] Частота: «pause» останавливает, 1000/2000/5000 мс, «custom» мс (минимум 100: ошибка с «100», допустимое применяется), сохраняется в `monitor_interval_ms`; интерфейс не виснет при 100 мс.
- [ ] Серверу запрашиваются только видимые части (`want`: `cpu, load, mem, net, uptime` для полосы; без ограничения для полной вкладки); два таба одного сервера делят один монитор (числа сразу); закрытие последнего убирает сервер из списка целей; сервер без SFTP — «no SFTP» (`mon-off`).
- [ ] Локальный монитор: полоса под локальным терминалом, видеокарта через `nvidia-smi` (путь можно подменить переменной `D256SHELL_NVIDIA_SMI`; нет — GPU не предлагается), колонка `mon-col` (свёрнута по умолчанию, ширина разделителем, список плиток `cpu, mem, gpu3d:N, vram:N, cuda, net …`, выбор галочками `mon-pick-*`, «по умолчанию»), `monitor_cols[local|…]`, цель колонки `monitor_col_target` = `auto` / `local`, несколько видеокарт по отдельности.

### 14.5 Настройки, темы, обновления, прочее
- [ ] Диалог настроек: вкладки General, Appearance, Terminal, Files and SFTP, Monitor, Security, About; заголовок, вкладки и кнопки неподвижны, прокручивается только тело; окно всегда помещается в экран (проверено для 1200×800 и 760×520); Save/Cancel (Cancel откатывает предпросмотр темы/схемы).
- [ ] Темы: 15 карточек, клик — мгновенный предпросмотр (`--chrome`: по умолчанию `#202020`, nord `#3b4252`, light `#f3f3f3`; в светлой `--term-bg #ffffff`); «брать цвета из схемы терминала» (`theme_match`: `--term-bg` схемы, `--accent` её синий); «следовать системе» (`app_theme_auto`: светлая система → светлая тема; тёмная → выбранная тёмная), 28 схем с поиском («solarized» → 2, «light» находит One Half Light, Gruvbox Light, GitHub Light, Catppuccin Latte), применение к открытому терминалу.
- [ ] Прочие поля: `parallel_transfers`, `drag_out_limit_mb`, `editor_limit_mb`, `auto_lock_minutes`, `keep_mtime`, `compress_uploads`, `sftp_log`, `sftp_trees`, `sftp_keys`, `clone_mode`, `confirm_restart`, `restore_tabs`, `restore_scripts`, `update checks`; «About»: автор `dest1256`, версия, список лицензий библиотек (в Rust-версии — лицензии **Rust-зависимостей и шрифтов**; тест старой версии искал `serde`, `@codemirror/state`, «MIT License»); переименование вкладки двойным щелчком.
- [ ] Обновления: один запрос `GET https://api.github.com/repos/dest1256/d256-Shell/releases/latest` (поля `tag_name`, `html_url`) не чаще раза в сутки (`update_checked`), отключается галочкой (тогда запросов нет), баннер с версией и ссылкой на страницу релиза этого репозитория, «hide» запоминает отклонённую версию; тот же/старый релиз — тишина, «Check now» → «You have the latest version (X)»; сеть недоступна — не ошибка при старте, «Could not check for updates» при ручной проверке; **никогда не устанавливает**.
- [ ] Тестовые подсказки старого UI (`data-testid`) полезны как стабильные идентификаторы для egui_kittest-тестов на Этапе 3+: сохранить в `rust/parity/testids.md` (на Этапе 2).

---

## Принятые решения по Этапу 1 (пользователь; второй раунд ответов учтён)
00. **Номер версии Rust-версии — 2.0.0** (ставится в `rust/Cargo.toml` на Этапе 3; старое приложение остаётся 1.9.0, его файлы версий не трогаем).
0. **Крейты из раздела C DEPENDENCIES.md одобрены все** (argon2, chacha20poly1305, sha2/sha1/hmac, base64ct, getrandom, flate2, tar, encoding_rs, chardetng, windows-sys, open, image).
1. **Терминал**: `russh` + `alacritty_terminal`; **отдельное SSH-соединение на каждый терминал, как в старой версии**; автопароль из vault нативной аутентификацией (askpass/expect убираются); «ssh path» и проверка версии OpenSSH убираются; «Extra ssh arguments» остаётся строкой и разбирается: `-i`, `-J` (ProxyJump, **только терминал, SFTP напрямую** как раньше), `-L`/`-R`/`-D`, `-o ServerAliveInterval/ServerAliveCountMax`, `-o StrictHostKeyChecking=yes` (значения `no`/`off`/`accept-new` игнорируются с предупреждением). **`-p` не принимается** (порт — в настройках сервера, как в старой версии). Все остальные неподдерживаемые флаги и `-o` → предупреждение, аргумент пропускается.
2. **Данные**: читаем настоящие `vault.bin`, `settings.json`, `known_hosts`; `keys\<host>` из ТЗ игнорируем. Поля `ssh_path` и `auto_password` в `settings.json` сохраняются при записи как есть (неизвестные/устаревшие поля не теряются), но в интерфейсе скрыты.
3. **UI-настройки**: новый файл `data/ui.json`; перенос из localStorage не делаем.
4. **Шрифты**: системные Segoe UI (Variable) / Cascadia Mono / Consolas, запасные встроенные Noto Sans и JetBrains Mono (OFL) — лицензии добавить в About/`THIRD_PARTY`.
5. **Редактор/терминал**: отличия syntect и ширин эмодзи приняты.
6. **Локализация**: **смена языка на лету, без перезапуска (принятое отличие от старой версии, где окно перезагружалось)**; все 8 языков, **те же файлы переводов** (`ui/src/locales/*.ts` → в Rust читать без новых зависимостей: см. DATA_FORMATS.md §10), без новых крейтов.
7. **Проверка обновлений**: `ureq` + `rustls` (в DEPENDENCIES.md).
8. **Drag-out и корзина**: Windows — крейт `windows` (OLE, `IFileOperation`); Linux — только если без сложного кода, иначе пометить отличием. **Перенесено в Этап 10.**
9. **Значки**: растеризация SVG через `resvg` (feature `svg` у `egui_extras`) при старте под текущий DPI, кэш текстур, перерастеризация при смене масштаба.

---

## Приложение А. Каталог текстов интерфейса (автоматически из вызовов `t(...)`)

Каждая строка — английский ключ локализации; ссылка ведёт на первое место использования. Пункт отмечается, когда текст воспроизведён 1:1 во всех 8 языках (каталоги в `ui/src/locales/`).


### ui/src/about.ts (8)

- [ ] [about.ts:13](../ui/src/about.ts#L13) — Open-source library licences
- [ ] [about.ts:15](../ui/src/about.ts#L15) — Close
- [ ] [about.ts:26](../ui/src/about.ts#L26) — Portable SSH client for Windows and Linux: terminal, SFTP file explorer and built-in editor. Data is stored in the data folder next to the program (in Linux, when installed from a package, in ~/.local/share/d256shell).
- [ ] [about.ts:27](../ui/src/about.ts#L27) — Version
- [ ] [about.ts:28](../ui/src/about.ts#L28) — Author
- [ ] [about.ts:29](../ui/src/about.ts#L29) — License
- [ ] [about.ts:29](../ui/src/about.ts#L29) — © 2026 dest1256. MIT License: free to use, copy and modify as long as the copyright notice is kept.
- [ ] [about.ts:30](../ui/src/about.ts#L30) — Library licences

### ui/src/clone.ts (20)

- [ ] [clone.ts:36](../ui/src/clone.ts#L36) — login: {0}
- [ ] [clone.ts:39](../ui/src/clone.ts#L39) — folder {0}
- [ ] [clone.ts:44](../ui/src/clone.ts#L44) — venv {0}
- [ ] [clone.ts:47](../ui/src/clone.ts#L47) — conda {0}
- [ ] [clone.ts:50](../ui/src/clone.ts#L50) — the environment you activated in this terminal
- [ ] [clone.ts:57](../ui/src/clone.ts#L57) — running: {0}
- [ ] [clone.ts:64](../ui/src/clone.ts#L64) — next (folder, environment, program) are typed manually after the password
- [ ] [clone.ts:86](../ui/src/clone.ts#L86) — Found on the server: {0}.
- [ ] [clone.ts:87](../ui/src/clone.ts#L87) — The shell was found: it is at the prompt in the home folder, nothing to repeat.
- [ ] [clone.ts:88](../ui/src/clone.ts#L88) — Could not determine the state of the terminal: {0}
- [ ] [clone.ts:92](../ui/src/clone.ts#L92) — Duplicate terminal
- [ ] [clone.ts:94](../ui/src/clone.ts#L94) — These commands will be typed into the copy, one per line. You can change or remove them. The state of the running program (its internal data) is not copied: it will start again.
- [ ] [clone.ts:96](../ui/src/clone.ts#L96) — Show the earlier terminal output on top
- [ ] [clone.ts:97](../ui/src/clone.ts#L97) — Do not ask again (can be restored in Settings)
- [ ] [clone.ts:101](../ui/src/clone.ts#L101) — Cancel
- [ ] [clone.ts:102](../ui/src/clone.ts#L102) — Output only, no commands
- [ ] [clone.ts:103](../ui/src/clone.ts#L103) — Duplicate
- [ ] [clone.ts:125](../ui/src/clone.ts#L125) — Finding out what is going on in the terminal…
- [ ] [clone.ts:128](../ui/src/clone.ts#L128) — the server takes too long to respond
- [ ] [clone.ts:132](../ui/src/clone.ts#L132) — Copy without commands: {0}

### ui/src/connect.ts (33)

- [ ] [connect.ts:32](../ui/src/connect.ts#L32) — Cancel
- [ ] [connect.ts:48](../ui/src/connect.ts#L48) — New server: check the key
- [ ] [connect.ts:49](../ui/src/connect.ts#L49) — You are connecting to {0}:{1} for the first time. Compare the key fingerprint with the one the server administrator gave you.
- [ ] [connect.ts:50](../ui/src/connect.ts#L50) — Key type
- [ ] [connect.ts:51](../ui/src/connect.ts#L51) — Fingerprint
- [ ] [connect.ts:56](../ui/src/connect.ts#L56) — Trust and connect
- [ ] [connect.ts:79](../ui/src/connect.ts#L79) — Key passphrase
- [ ] [connect.ts:79](../ui/src/connect.ts#L79) — Password required
- [ ] [connect.ts:79](../ui/src/connect.ts#L79) — Input required
- [ ] [connect.ts:80](../ui/src/connect.ts#L80) — The saved passphrase was not accepted.
- [ ] [connect.ts:80](../ui/src/connect.ts#L80) — The saved password was not accepted. Repeated attempts are not made automatically.
- [ ] [connect.ts:83](../ui/src/connect.ts#L83) — Update the saved server password
- [ ] [connect.ts:88](../ui/src/connect.ts#L88) — Continue
- [ ] [connect.ts:146](../ui/src/connect.ts#L146) — ⚠ The server key has changed!
- [ ] [connect.ts:147](../ui/src/connect.ts#L147) — A man-in-the-middle attack is possible. The connection was NOT made, the password was not sent.
- [ ] [connect.ts:148](../ui/src/connect.ts#L148) — Server
- [ ] [connect.ts:149](../ui/src/connect.ts#L149) — New key
- [ ] [connect.ts:150](../ui/src/connect.ts#L150) — Previously known types
- [ ] [connect.ts:151](../ui/src/connect.ts#L151) — If you are sure the server key was changed on purpose (reinstall, migration), you can replace it. Otherwise close the window and contact the administrator.
- [ ] [connect.ts:155](../ui/src/connect.ts#L155) — Close
- [ ] [connect.ts:156](../ui/src/connect.ts#L156) — Replace key…
- [ ] [connect.ts:162](../ui/src/connect.ts#L162) — Replace the saved server key?
- [ ] [connect.ts:163](../ui/src/connect.ts#L163) — Old key for {0}:{1} will be removed from known_hosts and the new one ({2}) will become trusted. This action cannot be undone.
- [ ] [connect.ts:164](../ui/src/connect.ts#L164) — Yes, replace the key
- [ ] [connect.ts:179](../ui/src/connect.ts#L179) — Wrong password
- [ ] [connect.ts:180](../ui/src/connect.ts#L180) — The server rejected the saved password. To avoid locking the account, it was not retried automatically. Enter the password manually.
- [ ] [connect.ts:182](../ui/src/connect.ts#L182) — Save this password after a successful login
- [ ] [connect.ts:187](../ui/src/connect.ts#L187) — Connect
- [ ] [connect.ts:204](../ui/src/connect.ts#L204) — Details
- [ ] [connect.ts:217](../ui/src/connect.ts#L217) — Connecting to {0}…
- [ ] [connect.ts:237](../ui/src/connect.ts#L237) — Could not connect
- [ ] [connect.ts:252](../ui/src/connect.ts#L252) — Server key revoked
- [ ] [connect.ts:252](../ui/src/connect.ts#L252) — Key login failed

### ui/src/dialogs.ts (121)

- [ ] [dialogs.ts:28](../ui/src/dialogs.ts#L28) — •••••••• (do not change)
- [ ] [dialogs.ts:42](../ui/src/dialogs.ts#L42) — Hide
- [ ] [dialogs.ts:42](../ui/src/dialogs.ts#L42) — Show
- [ ] [dialogs.ts:50](../ui/src/dialogs.ts#L50) — Private key file (id_ed25519, id_rsa, *.pem)
- [ ] [dialogs.ts:51](../ui/src/dialogs.ts#L51) — Key passphrase (optional)
- [ ] [dialogs.ts:53](../ui/src/dialogs.ts#L53) — A key is stored in the vault (encrypted). Paste another one to replace it.
- [ ] [dialogs.ts:53](../ui/src/dialogs.ts#L53) — …or paste the private key here (-----BEGIN … PRIVATE KEY-----)
- [ ] [dialogs.ts:54](../ui/src/dialogs.ts#L54) — The key is kept inside the program, encrypted with the vault.
- [ ] [dialogs.ts:69](../ui/src/dialogs.ts#L69) — Browse…
- [ ] [dialogs.ts:70](../ui/src/dialogs.ts#L70) — Read the key from a file and keep it inside the program, encrypted in the vault
- [ ] [dialogs.ts:82](../ui/src/dialogs.ts#L82) — Load into the vault…
- [ ] [dialogs.ts:83](../ui/src/dialogs.ts#L83) — The file stays where it is. Or take the key into the program:
- [ ] [dialogs.ts:83](../ui/src/dialogs.ts#L83) — PuTTY files (.ppk) are not supported: export the key to OpenSSH format. The password, if given, is used only if the server rejects the key.
- [ ] [dialogs.ts:116](../ui/src/dialogs.ts#L116) — Edit SFTP connection
- [ ] [dialogs.ts:116](../ui/src/dialogs.ts#L116) — New SFTP connection
- [ ] [dialogs.ts:116](../ui/src/dialogs.ts#L116) — Edit server
- [ ] [dialogs.ts:116](../ui/src/dialogs.ts#L116) — New server
- [ ] [dialogs.ts:117](../ui/src/dialogs.ts#L117) — Name
- [ ] [dialogs.ts:118](../ui/src/dialogs.ts#L118) — Address
- [ ] [dialogs.ts:118](../ui/src/dialogs.ts#L118) — Port
- [ ] [dialogs.ts:119](../ui/src/dialogs.ts#L119) — User
- [ ] [dialogs.ts:120](../ui/src/dialogs.ts#L120) — Password
- [ ] [dialogs.ts:121](../ui/src/dialogs.ts#L121) — Use a private key
- [ ] [dialogs.ts:123](../ui/src/dialogs.ts#L123) — Start folder (optional)
- [ ] [dialogs.ts:124](../ui/src/dialogs.ts#L124) — Extra ssh arguments (optional)
- [ ] [dialogs.ts:125](../ui/src/dialogs.ts#L125) — Files only: no terminal is opened for this connection.
- [ ] [dialogs.ts:136](../ui/src/dialogs.ts#L136) — Check the SFTP login without opening a terminal
- [ ] [dialogs.ts:142](../ui/src/dialogs.ts#L142) — Fill in the address, port and user.
- [ ] [dialogs.ts:147](../ui/src/dialogs.ts#L147) — Connection successful: {0}@{1}
- [ ] [dialogs.ts:150](../ui/src/dialogs.ts#L150) — Test connection
- [ ] [dialogs.ts:152](../ui/src/dialogs.ts#L152) — Cancel
- [ ] [dialogs.ts:153](../ui/src/dialogs.ts#L153) — Save
- [ ] [dialogs.ts:163](../ui/src/dialogs.ts#L163) — Current master password
- [ ] [dialogs.ts:164](../ui/src/dialogs.ts#L164) — New master password
- [ ] [dialogs.ts:165](../ui/src/dialogs.ts#L165) — Repeat the new password
- [ ] [dialogs.ts:171](../ui/src/dialogs.ts#L171) — The passwords do not match.
- [ ] [dialogs.ts:174](../ui/src/dialogs.ts#L174) — Master password changed.
- [ ] [dialogs.ts:181](../ui/src/dialogs.ts#L181) — Change master password
- [ ] [dialogs.ts:190](../ui/src/dialogs.ts#L190) — Edit
- [ ] [dialogs.ts:197](../ui/src/dialogs.ts#L197) — Automatic (askpass for ssh 8.4+, otherwise careful typing into the terminal)
- [ ] [dialogs.ts:198](../ui/src/dialogs.ts#L198) — Only askpass (SSH_ASKPASS)
- [ ] [dialogs.ts:199](../ui/src/dialogs.ts#L199) — Only careful typing into the terminal (for old ssh)
- [ ] [dialogs.ts:200](../ui/src/dialogs.ts#L200) — Do not fill in the password automatically
- [ ] [dialogs.ts:215](../ui/src/dialogs.ts#L215) — System default
- [ ] [dialogs.ts:217](../ui/src/dialogs.ts#L217) — Top
- [ ] [dialogs.ts:217](../ui/src/dialogs.ts#L217) — Left (vertical)
- [ ] [dialogs.ts:218](../ui/src/dialogs.ts#L218) — Home
- [ ] [dialogs.ts:220](../ui/src/dialogs.ts#L220) — empty: detect automatically
- [ ] [dialogs.ts:245](../ui/src/dialogs.ts#L245) — Search: dark, light, nord, solarized …
- [ ] [dialogs.ts:257](../ui/src/dialogs.ts#L257) — light
- [ ] [dialogs.ts:257](../ui/src/dialogs.ts#L257) — dark
- [ ] [dialogs.ts:268](../ui/src/dialogs.ts#L268) — Bar
- [ ] [dialogs.ts:268](../ui/src/dialogs.ts#L268) — Block
- [ ] [dialogs.ts:268](../ui/src/dialogs.ts#L268) — Underline
- [ ] [dialogs.ts:269](../ui/src/dialogs.ts#L269) — Copy the selection / paste
- [ ] [dialogs.ts:269](../ui/src/dialogs.ts#L269) — Browser context menu
- [ ] [dialogs.ts:270](../ui/src/dialogs.ts#L270) — Up/down arrows (btop, htop, mc)
- [ ] [dialogs.ts:270](../ui/src/dialogs.ts#L270) — Mouse events (tmux, vim with mouse)
- [ ] [dialogs.ts:271](../ui/src/dialogs.ts#L271) — Show the commands and ask
- [ ] [dialogs.ts:271](../ui/src/dialogs.ts#L271) — Repeat the folder, environment and program at once
- [ ] [dialogs.ts:271](../ui/src/dialogs.ts#L271) — Output only, no commands
- [ ] [dialogs.ts:286](../ui/src/dialogs.ts#L286) — Checking…
- [ ] [dialogs.ts:289](../ui/src/dialogs.ts#L289) — You have the latest version ({0}).
- [ ] [dialogs.ts:290](../ui/src/dialogs.ts#L290) — Could not check for updates: {0}
- [ ] [dialogs.ts:291](../ui/src/dialogs.ts#L291) — Version {0} is available.
- [ ] [dialogs.ts:291](../ui/src/dialogs.ts#L291) — Release page
- [ ] [dialogs.ts:292](../ui/src/dialogs.ts#L292) — Check now
- [ ] [dialogs.ts:318](../ui/src/dialogs.ts#L318) — careful typing into the terminal
- [ ] [dialogs.ts:319](../ui/src/dialogs.ts#L319) — ssh not found: {0}
- [ ] [dialogs.ts:324](../ui/src/dialogs.ts#L324) — General
- [ ] [dialogs.ts:324](../ui/src/dialogs.ts#L324) — Appearance
- [ ] [dialogs.ts:324](../ui/src/dialogs.ts#L324) — Terminal
- [ ] [dialogs.ts:324](../ui/src/dialogs.ts#L324) — Files and SFTP
- [ ] [dialogs.ts:324](../ui/src/dialogs.ts#L324) — Monitor
- [ ] [dialogs.ts:324](../ui/src/dialogs.ts#L324) — Security
- [ ] [dialogs.ts:324](../ui/src/dialogs.ts#L324) — About
- [ ] [dialogs.ts:391](../ui/src/dialogs.ts#L391) — Settings
- [ ] [dialogs.ts:398](../ui/src/dialogs.ts#L398) — Language
- [ ] [dialogs.ts:399](../ui/src/dialogs.ts#L399) — Tabs and start
- [ ] [dialogs.ts:400](../ui/src/dialogs.ts#L400) — Tabs
- [ ] [dialogs.ts:400](../ui/src/dialogs.ts#L400) — Open at start
- [ ] [dialogs.ts:401](../ui/src/dialogs.ts#L401) — At start
- [ ] [dialogs.ts:402](../ui/src/dialogs.ts#L402) — Start with a clean slate
- [ ] [dialogs.ts:403](../ui/src/dialogs.ts#L403) — Remember the tabs, like a browser
- [ ] [dialogs.ts:404](../ui/src/dialogs.ts#L404) — Remembered: SSH sessions and SFTP managers (the folder and the open files), notes and scripts. A server is connected to when you open its tab, not all at once. Local terminals are never started by themselves.
- [ ] [dialogs.ts:405](../ui/src/dialogs.ts#L405) — Start again the scripts that were running
- [ ] [dialogs.ts:406](../ui/src/dialogs.ts#L406) — The scripts (.bat, .ps1, .sh …) that were running when the program was closed are started again at the next start, in the order of their tabs. A script that had finished is not started. Only your own scripts are run, never anything else.
- [ ] [dialogs.ts:407](../ui/src/dialogs.ts#L407) — Ask before restarting a running tab
- [ ] [dialogs.ts:408](../ui/src/dialogs.ts#L408) — Updates
- [ ] [dialogs.ts:409](../ui/src/dialogs.ts#L409) — Check for updates at start
- [ ] [dialogs.ts:410](../ui/src/dialogs.ts#L410) — One request to GitHub (api.github.com) when the program starts; nothing about you is sent. Updates are never installed by themselves.
- [ ] [dialogs.ts:415](../ui/src/dialogs.ts#L415) — Program theme
- [ ] [dialogs.ts:416](../ui/src/dialogs.ts#L416) — Follow the system (light by day, dark by night)
- [ ] [dialogs.ts:418](../ui/src/dialogs.ts#L418) — Terminal colour scheme
- [ ] [dialogs.ts:421](../ui/src/dialogs.ts#L421) — Take the program theme from the terminal scheme
- [ ] [dialogs.ts:422](../ui/src/dialogs.ts#L422) — The tabs, the panels and the accent follow the colours of the chosen scheme.
- [ ] [dialogs.ts:426](../ui/src/dialogs.ts#L426) — Cursor
- [ ] [dialogs.ts:427](../ui/src/dialogs.ts#L427) — Font size
- [ ] [dialogs.ts:427](../ui/src/dialogs.ts#L427) — Scrollback lines
- [ ] [dialogs.ts:428](../ui/src/dialogs.ts#L428) — Font
- [ ] [dialogs.ts:429](../ui/src/dialogs.ts#L429) — Right mouse button
- [ ] [dialogs.ts:430](../ui/src/dialogs.ts#L430) — Wheel in full-screen programs
- [ ] [dialogs.ts:431](../ui/src/dialogs.ts#L431) — Duplicate terminal (Ctrl+Shift+D)
- [ ] [dialogs.ts:435](../ui/src/dialogs.ts#L435) — SFTP manager
- [ ] [dialogs.ts:436](../ui/src/dialogs.ts#L436) — Show the status log
- [ ] [dialogs.ts:437](../ui/src/dialogs.ts#L437) — Show the folder trees
- [ ] [dialogs.ts:438](../ui/src/dialogs.ts#L438) — Show the function key bar (F2 … F9)
- [ ] [dialogs.ts:439](../ui/src/dialogs.ts#L439) — Transfers and editor
- [ ] [dialogs.ts:440](../ui/src/dialogs.ts#L440) — Parallel transfers
- [ ] [dialogs.ts:440](../ui/src/dialogs.ts#L440) — Drag-out limit, MB
- [ ] [dialogs.ts:441](../ui/src/dialogs.ts#L441) — File size limit in the editor, MB
- [ ] [dialogs.ts:442](../ui/src/dialogs.ts#L442) — Keep the modification time of files on transfer
- [ ] [dialogs.ts:443](../ui/src/dialogs.ts#L443) — Offer to compress folders and many files into one tar.gz before sending
- [ ] [dialogs.ts:447](../ui/src/dialogs.ts#L447) — Show server load under the terminal (reads /proc over SFTP, no commands are run)
- [ ] [dialogs.ts:448](../ui/src/dialogs.ts#L448) — Refresh interval, ms (from 100)
- [ ] [dialogs.ts:452](../ui/src/dialogs.ts#L452) — System ssh
- [ ] [dialogs.ts:454](../ui/src/dialogs.ts#L454) — Path to ssh (ssh.exe on Windows)
- [ ] [dialogs.ts:455](../ui/src/dialogs.ts#L455) — Fill in the password automatically
- [ ] [dialogs.ts:456](../ui/src/dialogs.ts#L456) — Vault
- [ ] [dialogs.ts:457](../ui/src/dialogs.ts#L457) — Auto-lock, minutes (0 = off)
- [ ] [dialogs.ts:459](../ui/src/dialogs.ts#L459) — Portable SSH client for Windows and Linux: terminal, SFTP file explorer and built-in editor. Data is stored in the data folder next to the program (in Linux, when installed from a package, in ~/.local/share/d256shell).

### ui/src/dom.ts (2)

- [ ] [dom.ts:50](../ui/src/dom.ts#L50) — Cancel
- [ ] [dom.ts:63](../ui/src/dom.ts#L63) — Details

### ui/src/editor-goto.ts (2)

- [ ] [editor-goto.ts:8](../ui/src/editor-goto.ts#L8) — Go to line
- [ ] [editor-goto.ts:8](../ui/src/editor-goto.ts#L8) — Line number (1–{0})

### ui/src/editor.ts (44)

- [ ] [editor.ts:120](../ui/src/editor.ts#L120) — File encoding: reread, or save in another one
- [ ] [editor.ts:134](../ui/src/editor.ts#L134) — Wrap lines
- [ ] [editor.ts:134](../ui/src/editor.ts#L134) — Wrap
- [ ] [editor.ts:145](../ui/src/editor.ts#L145) — Find and replace (Ctrl+F / Ctrl+H)
- [ ] [editor.ts:146](../ui/src/editor.ts#L146) — Save to the server (Ctrl+S)
- [ ] [editor.ts:146](../ui/src/editor.ts#L146) — Save
- [ ] [editor.ts:162](../ui/src/editor.ts#L162) — New file: it will be created on the first save
- [ ] [editor.ts:163](../ui/src/editor.ts#L163) — The file has mixed line endings: when saving you will choose LF or CRLF.
- [ ] [editor.ts:164](../ui/src/editor.ts#L164) — The encoding was detected automatically: {0}. If the text is wrong, choose the encoding at the bottom right.
- [ ] [editor.ts:224](../ui/src/editor.ts#L224) — Modified
- [ ] [editor.ts:231](../ui/src/editor.ts#L231) — Line {0}, column {1} · {2}{3} · {4}
- [ ] [editor.ts:231](../ui/src/editor.ts#L231) — BOM
- [ ] [editor.ts:245](../ui/src/editor.ts#L245) — Mixed line endings
- [ ] [editor.ts:246](../ui/src/editor.ts#L246) — The file has both LF and CRLF. All lines will be saved in one style. Which one to choose?
- [ ] [editor.ts:247](../ui/src/editor.ts#L247) — Cancel
- [ ] [editor.ts:247](../ui/src/editor.ts#L247) — LF (Linux)
- [ ] [editor.ts:247](../ui/src/editor.ts#L247) — CRLF (Windows)
- [ ] [editor.ts:260](../ui/src/editor.ts#L260) — Saving…
- [ ] [editor.ts:269](../ui/src/editor.ts#L269) — Saved
- [ ] [editor.ts:290](../ui/src/editor.ts#L290) — Connection lost. The content is kept in the editor; reconnect and press Ctrl+S again.
- [ ] [editor.ts:297](../ui/src/editor.ts#L297) — Not saved: the file changed on the server
- [ ] [editor.ts:305](../ui/src/editor.ts#L305) — The file was deleted on the server
- [ ] [editor.ts:306](../ui/src/editor.ts#L306) — “{0}” no longer exists. Create it again with the current content?
- [ ] [editor.ts:307](../ui/src/editor.ts#L307) — Create again
- [ ] [editor.ts:319](../ui/src/editor.ts#L319) — A file of another user
- [ ] [editor.ts:319](../ui/src/editor.ts#L319) — The folder is not writable
- [ ] [editor.ts:321](../ui/src/editor.ts#L321) — Write in place
- [ ] [editor.ts:325](../ui/src/editor.ts#L325) — Not saved
- [ ] [editor.ts:335](../ui/src/editor.ts#L335) — Error: {0}
- [ ] [editor.ts:346](../ui/src/editor.ts#L346) — The file on the server is too large to show differences.
- [ ] [editor.ts:355](../ui/src/editor.ts#L355) — The file changed on the server
- [ ] [editor.ts:356](../ui/src/editor.ts#L356) — Since the file was opened it has changed on the server. Left: the version on the server, right: yours.
- [ ] [editor.ts:362](../ui/src/editor.ts#L362) — Show differences
- [ ] [editor.ts:363](../ui/src/editor.ts#L363) — Overwrite anyway
- [ ] [editor.ts:377](../ui/src/editor.ts#L377) — Write a BOM (byte order mark)
- [ ] [editor.ts:387](../ui/src/editor.ts#L387) — Unsaved changes will be lost. Reread the file?
- [ ] [editor.ts:392](../ui/src/editor.ts#L392) — Reread in this encoding
- [ ] [editor.ts:407](../ui/src/editor.ts#L407) — The file will be saved in the encoding {0}
- [ ] [editor.ts:411](../ui/src/editor.ts#L411) — Save as this
- [ ] [editor.ts:416](../ui/src/editor.ts#L416) — Encoding
- [ ] [editor.ts:417](../ui/src/editor.ts#L417) — Now: {0}. “Reread” decodes the file from the server again (if the text is shown as garbage). “Save as” writes the current text in the chosen encoding: this converts the file.
- [ ] [editor.ts:437](../ui/src/editor.ts#L437) — The file was reread in the encoding {0}
- [ ] [editor.ts:456](../ui/src/editor.ts#L456) — Choose an encoding
- [ ] [editor.ts:459](../ui/src/editor.ts#L459) — Open

### ui/src/encodings.ts (28)

- [ ] [encodings.ts:4](../ui/src/encodings.ts#L4) — Unicode (UTF-8)
- [ ] [encodings.ts:5](../ui/src/encodings.ts#L5) — Unicode (UTF-16 LE, as in Windows)
- [ ] [encodings.ts:6](../ui/src/encodings.ts#L6) — Unicode (UTF-16 BE)
- [ ] [encodings.ts:7](../ui/src/encodings.ts#L7) — Cyrillic (Windows-1251)
- [ ] [encodings.ts:8](../ui/src/encodings.ts#L8) — Cyrillic (KOI8-R)
- [ ] [encodings.ts:9](../ui/src/encodings.ts#L9) — Cyrillic (KOI8-U)
- [ ] [encodings.ts:10](../ui/src/encodings.ts#L10) — Cyrillic (DOS, CP866)
- [ ] [encodings.ts:11](../ui/src/encodings.ts#L11) — Cyrillic (ISO 8859-5)
- [ ] [encodings.ts:12](../ui/src/encodings.ts#L12) — Cyrillic (Mac)
- [ ] [encodings.ts:13](../ui/src/encodings.ts#L13) — Western Europe (Windows-1252 / Latin-1)
- [ ] [encodings.ts:14](../ui/src/encodings.ts#L14) — Western Europe (Latin-9)
- [ ] [encodings.ts:15](../ui/src/encodings.ts#L15) — Central Europe (Windows-1250)
- [ ] [encodings.ts:16](../ui/src/encodings.ts#L16) — Central Europe (ISO 8859-2)
- [ ] [encodings.ts:17](../ui/src/encodings.ts#L17) — Greek (Windows-1253)
- [ ] [encodings.ts:18](../ui/src/encodings.ts#L18) — Turkish (Windows-1254)
- [ ] [encodings.ts:19](../ui/src/encodings.ts#L19) — Hebrew (Windows-1255)
- [ ] [encodings.ts:20](../ui/src/encodings.ts#L20) — Arabic (Windows-1256)
- [ ] [encodings.ts:21](../ui/src/encodings.ts#L21) — Baltic (Windows-1257)
- [ ] [encodings.ts:22](../ui/src/encodings.ts#L22) — Vietnamese (Windows-1258)
- [ ] [encodings.ts:23](../ui/src/encodings.ts#L23) — Thai (Windows-874)
- [ ] [encodings.ts:24](../ui/src/encodings.ts#L24) — Japanese (Shift_JIS)
- [ ] [encodings.ts:25](../ui/src/encodings.ts#L25) — Japanese (EUC-JP)
- [ ] [encodings.ts:26](../ui/src/encodings.ts#L26) — Japanese (ISO-2022-JP)
- [ ] [encodings.ts:27](../ui/src/encodings.ts#L27) — Chinese Simplified (GBK)
- [ ] [encodings.ts:28](../ui/src/encodings.ts#L28) — Chinese (GB18030)
- [ ] [encodings.ts:29](../ui/src/encodings.ts#L29) — Chinese Traditional (Big5)
- [ ] [encodings.ts:30](../ui/src/encodings.ts#L30) — Korean (EUC-KR)
- [ ] [encodings.ts:31](../ui/src/encodings.ts#L31) — Western Europe (Mac Roman)

### ui/src/explorer-extra.ts (31)

- [ ] [explorer-extra.ts:20](../ui/src/explorer-extra.ts#L20) — Read
- [ ] [explorer-extra.ts:20](../ui/src/explorer-extra.ts#L20) — Write
- [ ] [explorer-extra.ts:20](../ui/src/explorer-extra.ts#L20) — Running
- [ ] [explorer-extra.ts:21](../ui/src/explorer-extra.ts#L21) — Owner
- [ ] [explorer-extra.ts:21](../ui/src/explorer-extra.ts#L21) — Group
- [ ] [explorer-extra.ts:21](../ui/src/explorer-extra.ts#L21) — Others
- [ ] [explorer-extra.ts:44](../ui/src/explorer-extra.ts#L44) — files and folders
- [ ] [explorer-extra.ts:59](../ui/src/explorer-extra.ts#L59) — Permissions: {0}
- [ ] [explorer-extra.ts:61](../ui/src/explorer-extra.ts#L61) — Octal value
- [ ] [explorer-extra.ts:63](../ui/src/explorer-extra.ts#L63) — Apply recursively (symbolic links are not touched)
- [ ] [explorer-extra.ts:63](../ui/src/explorer-extra.ts#L63) — Apply
- [ ] [explorer-extra.ts:65](../ui/src/explorer-extra.ts#L65) — Cancel
- [ ] [explorer-extra.ts:91](../ui/src/explorer-extra.ts#L91) — Give a user, a group or both.
- [ ] [explorer-extra.ts:95](../ui/src/explorer-extra.ts#L95) — Owner and group: {0}
- [ ] [explorer-extra.ts:98](../ui/src/explorer-extra.ts#L98) — Owner (user)
- [ ] [explorer-extra.ts:100](../ui/src/explorer-extra.ts#L100) — A name or a number. An empty field leaves it as it is. Names are taken from the server; the right to change the owner is usually only root’s.
- [ ] [explorer-extra.ts:101](../ui/src/explorer-extra.ts#L101) — Include everything inside the folders (symbolic links are not touched)
- [ ] [explorer-extra.ts:110](../ui/src/explorer-extra.ts#L110) — Folder
- [ ] [explorer-extra.ts:110](../ui/src/explorer-extra.ts#L110) — Link to a folder
- [ ] [explorer-extra.ts:110](../ui/src/explorer-extra.ts#L110) — Symbolic link
- [ ] [explorer-extra.ts:110](../ui/src/explorer-extra.ts#L110) — File
- [ ] [explorer-extra.ts:110](../ui/src/explorer-extra.ts#L110) — Special file
- [ ] [explorer-extra.ts:115](../ui/src/explorer-extra.ts#L115) — Properties
- [ ] [explorer-extra.ts:116](../ui/src/explorer-extra.ts#L116) — Name
- [ ] [explorer-extra.ts:117](../ui/src/explorer-extra.ts#L117) — Path
- [ ] [explorer-extra.ts:118](../ui/src/explorer-extra.ts#L118) — Type
- [ ] [explorer-extra.ts:119](../ui/src/explorer-extra.ts#L119) — Size
- [ ] [explorer-extra.ts:119](../ui/src/explorer-extra.ts#L119) — {0} bytes
- [ ] [explorer-extra.ts:120](../ui/src/explorer-extra.ts#L120) — Permissions
- [ ] [explorer-extra.ts:123](../ui/src/explorer-extra.ts#L123) — Modified
- [ ] [explorer-extra.ts:124](../ui/src/explorer-extra.ts#L124) — Close

### ui/src/explorer.ts (83)

- [ ] [explorer.ts:110](../ui/src/explorer.ts#L110) — Path
- [ ] [explorer.ts:141](../ui/src/explorer.ts#L141) — File panel unavailable
- [ ] [explorer.ts:152](../ui/src/explorer.ts#L152) — Show hidden files
- [ ] [explorer.ts:162](../ui/src/explorer.ts#L162) — Name
- [ ] [explorer.ts:162](../ui/src/explorer.ts#L162) — Owner
- [ ] [explorer.ts:162](../ui/src/explorer.ts#L162) — Size
- [ ] [explorer.ts:162](../ui/src/explorer.ts#L162) — Modified
- [ ] [explorer.ts:162](../ui/src/explorer.ts#L162) — Permissions
- [ ] [explorer.ts:189](../ui/src/explorer.ts#L189) — Up (Backspace)
- [ ] [explorer.ts:190](../ui/src/explorer.ts#L190) — Home folder
- [ ] [explorer.ts:191](../ui/src/explorer.ts#L191) — Refresh (F5)
- [ ] [explorer.ts:198](../ui/src/explorer.ts#L198) — New folder (Ctrl+Shift+N)
- [ ] [explorer.ts:199](../ui/src/explorer.ts#L199) — New file (Ctrl+N)
- [ ] [explorer.ts:200](../ui/src/explorer.ts#L200) — Upload files to the server…
- [ ] [explorer.ts:201](../ui/src/explorer.ts#L201) — Download selected…
- [ ] [explorer.ts:283](../ui/src/explorer.ts#L283) — Reading the directory “{0}”…
- [ ] [explorer.ts:299](../ui/src/explorer.ts#L299) — The listing of “{0}” is complete: {1} objects
- [ ] [explorer.ts:308](../ui/src/explorer.ts#L308) — Could not read “{0}”: {1}
- [ ] [explorer.ts:319](../ui/src/explorer.ts#L319) — Connection to the server lost.
- [ ] [explorer.ts:319](../ui/src/explorer.ts#L319) — Reconnect
- [ ] [explorer.ts:362](../ui/src/explorer.ts#L362) — Selected: {0} of {1} bytes · files: {2} of {3} · folders: {4} of {5}
- [ ] [explorer.ts:367](../ui/src/explorer.ts#L367) — Objects: {0}
- [ ] [explorer.ts:368](../ui/src/explorer.ts#L368) —  (hidden: {0})
- [ ] [explorer.ts:370](../ui/src/explorer.ts#L370) —  · selected: {0}
- [ ] [explorer.ts:404](../ui/src/explorer.ts#L404) — One level up (Backspace)
- [ ] [explorer.ts:404](../ui/src/explorer.ts#L404) — The name contains bytes that are not UTF-8. Operations on such a file are unavailable.
- [ ] [explorer.ts:426](../ui/src/explorer.ts#L426) — non-UTF-8 name
- [ ] [explorer.ts:463](../ui/src/explorer.ts#L463) — The file name contains bytes that are not UTF-8: operations on it are unavailable so that another file is not affected.
- [ ] [explorer.ts:467](../ui/src/explorer.ts#L467) — The link points to nothing (a broken link).
- [ ] [explorer.ts:566](../ui/src/explorer.ts#L566) — The name contains bytes that are not UTF-8: operations on such a file are unavailable.
- [ ] [explorer.ts:601](../ui/src/explorer.ts#L601) — {0}: errors {1} of {2}. “{3}”: {4}
- [ ] [explorer.ts:605](../ui/src/explorer.ts#L605) — New folder
- [ ] [explorer.ts:605](../ui/src/explorer.ts#L605) — Folder name
- [ ] [explorer.ts:612](../ui/src/explorer.ts#L612) — New file
- [ ] [explorer.ts:612](../ui/src/explorer.ts#L612) — File name
- [ ] [explorer.ts:612](../ui/src/explorer.ts#L612) — Create
- [ ] [explorer.ts:615](../ui/src/explorer.ts#L615) — Invalid file name.
- [ ] [explorer.ts:624](../ui/src/explorer.ts#L624) — Rename
- [ ] [explorer.ts:624](../ui/src/explorer.ts#L624) — New name
- [ ] [explorer.ts:640](../ui/src/explorer.ts#L640) — Delete?
- [ ] [explorer.ts:640](../ui/src/explorer.ts#L640) — Delete
- [ ] [explorer.ts:643](../ui/src/explorer.ts#L643) — Deleting
- [ ] [explorer.ts:644](../ui/src/explorer.ts#L644) — Moved to the trash: {0} objects
- [ ] [explorer.ts:644](../ui/src/explorer.ts#L644) — Deleted on the server: {0} objects
- [ ] [explorer.ts:653](../ui/src/explorer.ts#L653) — Cut: {0}. Open the destination folder and paste (Ctrl+V).
- [ ] [explorer.ts:653](../ui/src/explorer.ts#L653) — Copied: {0}. Open the destination folder and paste (Ctrl+V).
- [ ] [explorer.ts:660](../ui/src/explorer.ts#L660) — Copying between different servers is not available yet.
- [ ] [explorer.ts:666](../ui/src/explorer.ts#L666) — Moving
- [ ] [explorer.ts:666](../ui/src/explorer.ts#L666) — Copying
- [ ] [explorer.ts:680](../ui/src/explorer.ts#L680) — Permissions changed: {0}.
- [ ] [explorer.ts:690](../ui/src/explorer.ts#L690) — {0} objects
- [ ] [explorer.ts:696](../ui/src/explorer.ts#L696) — Owner changed: {0}.
- [ ] [explorer.ts:707](../ui/src/explorer.ts#L707) — Path copied.
- [ ] [explorer.ts:751](../ui/src/explorer.ts#L751) — Open
- [ ] [explorer.ts:752](../ui/src/explorer.ts#L752) — Edit
- [ ] [explorer.ts:754](../ui/src/explorer.ts#L754) — Copy to the other pane
- [ ] [explorer.ts:755](../ui/src/explorer.ts#L755) — Move to the other pane
- [ ] [explorer.ts:757](../ui/src/explorer.ts#L757) — Download…
- [ ] [explorer.ts:758](../ui/src/explorer.ts#L758) — Upload here…
- [ ] [explorer.ts:761](../ui/src/explorer.ts#L761) — Copy
- [ ] [explorer.ts:762](../ui/src/explorer.ts#L762) — Cut
- [ ] [explorer.ts:763](../ui/src/explorer.ts#L763) — Paste into folder
- [ ] [explorer.ts:766](../ui/src/explorer.ts#L766) — Permissions…
- [ ] [explorer.ts:767](../ui/src/explorer.ts#L767) — Owner and group…
- [ ] [explorer.ts:768](../ui/src/explorer.ts#L768) — Copy path
- [ ] [explorer.ts:769](../ui/src/explorer.ts#L769) — Properties
- [ ] [explorer.ts:775](../ui/src/explorer.ts#L775) — Upload files…
- [ ] [explorer.ts:776](../ui/src/explorer.ts#L776) — Upload folder…
- [ ] [explorer.ts:777](../ui/src/explorer.ts#L777) — Paste
- [ ] [explorer.ts:780](../ui/src/explorer.ts#L780) — Refresh
- [ ] [explorer.ts:806](../ui/src/explorer.ts#L806) — Uploaded
- [ ] [explorer.ts:806](../ui/src/explorer.ts#L806) — Downloaded
- [ ] [explorer.ts:806](../ui/src/explorer.ts#L806) —  (files: {0})
- [ ] [explorer.ts:834](../ui/src/explorer.ts#L834) — Select files or folders to download.
- [ ] [explorer.ts:1001](../ui/src/explorer.ts#L1001) — Move?
- [ ] [explorer.ts:1002](../ui/src/explorer.ts#L1002) — Move “{0}” to {1}?
- [ ] [explorer.ts:1002](../ui/src/explorer.ts#L1002) — Move objects ({0}) to {1}?
- [ ] [explorer.ts:1003](../ui/src/explorer.ts#L1003) — Do not ask again in this session
- [ ] [explorer.ts:1004](../ui/src/explorer.ts#L1004) — Cancel
- [ ] [explorer.ts:1004](../ui/src/explorer.ts#L1004) — Move
- [ ] [explorer.ts:1024](../ui/src/explorer.ts#L1024) — Preparing files…
- [ ] [explorer.ts:1025](../ui/src/explorer.ts#L1025) — Preparing… do not release the mouse button
- [ ] [explorer.ts:1044](../ui/src/explorer.ts#L1044) — Could not prepare the files.

### ui/src/folders.ts (28)

- [ ] [folders.ts:90](../ui/src/folders.ts#L90) — Put in a folder…
- [ ] [folders.ts:138](../ui/src/folders.ts#L138) — Terminal
- [ ] [folders.ts:142](../ui/src/folders.ts#L142) — Script
- [ ] [folders.ts:142](../ui/src/folders.ts#L142) — The file was not found: {0}
- [ ] [folders.ts:146](../ui/src/folders.ts#L146) — Note
- [ ] [folders.ts:176](../ui/src/folders.ts#L176) — New subfolder
- [ ] [folders.ts:176](../ui/src/folders.ts#L176) — New folder
- [ ] [folders.ts:176](../ui/src/folders.ts#L176) — Folder name
- [ ] [folders.ts:176](../ui/src/folders.ts#L176) — Create
- [ ] [folders.ts:190](../ui/src/folders.ts#L190) — Rename
- [ ] [folders.ts:201](../ui/src/folders.ts#L201) — Delete folder?
- [ ] [folders.ts:201](../ui/src/folders.ts#L201) — “{0}” will be deleted. What is inside stays: it moves up one level, nothing else is deleted.
- [ ] [folders.ts:201](../ui/src/folders.ts#L201) — Delete
- [ ] [folders.ts:235](../ui/src/folders.ts#L235) — no folder
- [ ] [folders.ts:256](../ui/src/folders.ts#L256) — New folder…
- [ ] [folders.ts:260](../ui/src/folders.ts#L260) — Put in a folder
- [ ] [folders.ts:261](../ui/src/folders.ts#L261) — Folder
- [ ] [folders.ts:262](../ui/src/folders.ts#L262) — Cancel
- [ ] [folders.ts:262](../ui/src/folders.ts#L262) — OK
- [ ] [folders.ts:307](../ui/src/folders.ts#L307) — Collapse
- [ ] [folders.ts:307](../ui/src/folders.ts#L307) — Expand
- [ ] [folders.ts:309](../ui/src/folders.ts#L309) — Items: {0}
- [ ] [folders.ts:310](../ui/src/folders.ts#L310) — Rename (F2)
- [ ] [folders.ts:310](../ui/src/folders.ts#L310) — Delete (Del)
- [ ] [folders.ts:338](../ui/src/folders.ts#L338) — Take out of the folder
- [ ] [folders.ts:347](../ui/src/folders.ts#L347) — No folders yet. Create one, then drag servers, scripts, terminals and notes into it, or use the folder button of an item.
- [ ] [folders.ts:384](../ui/src/folders.ts#L384) — Folders
- [ ] [folders.ts:392](../ui/src/folders.ts#L392) — Folders hold anything: servers, SFTP connections, terminals, scripts and notes together. Drag an item onto a folder, or use the folder button of an item. Double-click an item to open it.

### ui/src/i18n.ts (1)

- [ ] [i18n.ts:1](../ui/src/i18n.ts#L1) — Save

### ui/src/iconkit.ts (4)

- [ ] [iconkit.ts:46](../ui/src/iconkit.ts#L46) — Choose an icon
- [ ] [iconkit.ts:59](../ui/src/iconkit.ts#L59) — Image file…
- [ ] [iconkit.ts:60](../ui/src/iconkit.ts#L60) — Default
- [ ] [iconkit.ts:61](../ui/src/iconkit.ts#L61) — Cancel

### ui/src/localedit.ts (27)

- [ ] [localedit.ts:51](../ui/src/localedit.ts#L51) — File encoding: reread, or save in another one
- [ ] [localedit.ts:65](../ui/src/localedit.ts#L65) — link
- [ ] [localedit.ts:65](../ui/src/localedit.ts#L65) — my script
- [ ] [localedit.ts:65](../ui/src/localedit.ts#L65) — encrypted
- [ ] [localedit.ts:67](../ui/src/localedit.ts#L67) — Find and replace (Ctrl+F / Ctrl+H)
- [ ] [localedit.ts:68](../ui/src/localedit.ts#L68) — Save (Ctrl+S)
- [ ] [localedit.ts:68](../ui/src/localedit.ts#L68) — Save
- [ ] [localedit.ts:69](../ui/src/localedit.ts#L69) — Run in a new terminal tab
- [ ] [localedit.ts:69](../ui/src/localedit.ts#L69) — Run
- [ ] [localedit.ts:120](../ui/src/localedit.ts#L120) — The encoding was detected automatically: {0}. If the text is wrong, choose the encoding at the bottom right.
- [ ] [localedit.ts:125](../ui/src/localedit.ts#L125) — BOM
- [ ] [localedit.ts:137](../ui/src/localedit.ts#L137) — Write a BOM (byte order mark)
- [ ] [localedit.ts:144](../ui/src/localedit.ts#L144) — Encoding
- [ ] [localedit.ts:145](../ui/src/localedit.ts#L145) — Now: {0}. “Reread” decodes the file again (if the text is shown as garbage). “Save as” writes the current text in the chosen encoding: this converts the file.
- [ ] [localedit.ts:151](../ui/src/localedit.ts#L151) — Cancel
- [ ] [localedit.ts:153](../ui/src/localedit.ts#L153) — Unsaved changes will be lost. Reread the file?
- [ ] [localedit.ts:156](../ui/src/localedit.ts#L156) — Reread in this encoding
- [ ] [localedit.ts:162](../ui/src/localedit.ts#L162) — The file will be saved in the encoding {0}
- [ ] [localedit.ts:164](../ui/src/localedit.ts#L164) — Save as this
- [ ] [localedit.ts:178](../ui/src/localedit.ts#L178) — The file was reread in the encoding {0}
- [ ] [localedit.ts:192](../ui/src/localedit.ts#L192) — Modified
- [ ] [localedit.ts:200](../ui/src/localedit.ts#L200) — Not saved
- [ ] [localedit.ts:206](../ui/src/localedit.ts#L206) — Saved
- [ ] [localedit.ts:221](../ui/src/localedit.ts#L221) — Note title
- [ ] [localedit.ts:240](../ui/src/localedit.ts#L240) — Delete note
- [ ] [localedit.ts:243](../ui/src/localedit.ts#L243) — Encrypted in the vault
- [ ] [localedit.ts:284](../ui/src/localedit.ts#L284) — Untitled

### ui/src/main.ts (13)

- [ ] [main.ts:33](../ui/src/main.ts#L33) — Master password (at least 8 characters)
- [ ] [main.ts:34](../ui/src/main.ts#L34) — Repeat the master password
- [ ] [main.ts:38](../ui/src/main.ts#L38) — The passwords do not match.
- [ ] [main.ts:54](../ui/src/main.ts#L54) — Create a master password
- [ ] [main.ts:55](../ui/src/main.ts#L55) — It encrypts the passwords of your servers. The data folder can be moved to another computer.
- [ ] [main.ts:56](../ui/src/main.ts#L56) — The master password cannot be recovered: if you forget it, the saved passwords will be lost.
- [ ] [main.ts:60](../ui/src/main.ts#L60) — Create vault
- [ ] [main.ts:71](../ui/src/main.ts#L71) — Master password
- [ ] [main.ts:85](../ui/src/main.ts#L85) — The vault was restored from the backup.
- [ ] [main.ts:92](../ui/src/main.ts#L92) — Restore from the backup (vault.bin.bak)
- [ ] [main.ts:115](../ui/src/main.ts#L115) — Enter the master password to open the vault.
- [ ] [main.ts:118](../ui/src/main.ts#L118) — Unlock
- [ ] [main.ts:139](../ui/src/main.ts#L139) — Start error: {0}

### ui/src/moncol.ts (16)

- [ ] [moncol.ts:30](../ui/src/moncol.ts#L30) — Memory
- [ ] [moncol.ts:30](../ui/src/moncol.ts#L30) — GPU 3D
- [ ] [moncol.ts:30](../ui/src/moncol.ts#L30) — Video memory
- [ ] [moncol.ts:30](../ui/src/moncol.ts#L30) — GPU temperature
- [ ] [moncol.ts:30](../ui/src/moncol.ts#L30) — CPU temp.
- [ ] [moncol.ts:30](../ui/src/moncol.ts#L30) — Disks
- [ ] [moncol.ts:30](../ui/src/moncol.ts#L30) — Network
- [ ] [moncol.ts:30](../ui/src/moncol.ts#L30) — Processes
- [ ] [moncol.ts:67](../ui/src/moncol.ts#L67) — Disk {0} ({1})
- [ ] [moncol.ts:115](../ui/src/moncol.ts#L115) — What the column monitors
- [ ] [moncol.ts:131](../ui/src/moncol.ts#L131) — Indicators on the monitor
- [ ] [moncol.ts:240](../ui/src/moncol.ts#L240) — Default set
- [ ] [moncol.ts:273](../ui/src/moncol.ts#L273) — Collecting data…
- [ ] [moncol.ts:288](../ui/src/moncol.ts#L288) — Nothing is chosen: use the button above to pick the indicators.
- [ ] [moncol.ts:298](../ui/src/moncol.ts#L298) — Name
- [ ] [moncol.ts:298](../ui/src/moncol.ts#L298) — VRAM

### ui/src/monitor.ts (17)

- [ ] [monitor.ts:160](../ui/src/monitor.ts#L160) — {0} h {1} min
- [ ] [monitor.ts:160](../ui/src/monitor.ts#L160) — {0} min
- [ ] [monitor.ts:395](../ui/src/monitor.ts#L395) — This computer
- [ ] [monitor.ts:498](../ui/src/monitor.ts#L498) — Processor load
- [ ] [monitor.ts:499](../ui/src/monitor.ts#L499) — Memory
- [ ] [monitor.ts:500](../ui/src/monitor.ts#L500) — Network
- [ ] [monitor.ts:501](../ui/src/monitor.ts#L501) — GPU
- [ ] [monitor.ts:502](../ui/src/monitor.ts#L502) — Video memory
- [ ] [monitor.ts:514](../ui/src/monitor.ts#L514) — Click to open the detailed monitor
- [ ] [monitor.ts:556](../ui/src/monitor.ts#L556) — Collecting data…
- [ ] [monitor.ts:565](../ui/src/monitor.ts#L565) — Swap
- [ ] [monitor.ts:566](../ui/src/monitor.ts#L566) — Load
- [ ] [monitor.ts:567](../ui/src/monitor.ts#L567) — CPU temp.
- [ ] [monitor.ts:570](../ui/src/monitor.ts#L570) — Uptime
- [ ] [monitor.ts:586](../ui/src/monitor.ts#L586) — Monitor column on the right
- [ ] [monitor.ts:593](../ui/src/monitor.ts#L593) — GPU 3D
- [ ] [monitor.ts:595](../ui/src/monitor.ts#L595) — VRAM

### ui/src/native.ts (5)

- [ ] [native.ts:16](../ui/src/native.ts#L16) — Upload files
- [ ] [native.ts:16](../ui/src/native.ts#L16) — Choose a folder
- [ ] [native.ts:16](../ui/src/native.ts#L16) — Local paths (separated by \|)
- [ ] [native.ts:16](../ui/src/native.ts#L16) — Local folder
- [ ] [native.ts:24](../ui/src/native.ts#L24) — Dragging out only works in the app.

### ui/src/panes.ts (3)

- [ ] [panes.ts:1](../ui/src/panes.ts#L1) — Terminal
- [ ] [panes.ts:108](../ui/src/panes.ts#L108) — There are unsaved changes
- [ ] [panes.ts:110](../ui/src/panes.ts#L110) — Close

### ui/src/sections.ts (51)

- [ ] [sections.ts:74](../ui/src/sections.ts#L74) — No shells were found on this computer. Add your own profile.
- [ ] [sections.ts:83](../ui/src/sections.ts#L83) — opens at start
- [ ] [sections.ts:87](../ui/src/sections.ts#L87) — Do not open at start
- [ ] [sections.ts:87](../ui/src/sections.ts#L87) — Open at start
- [ ] [sections.ts:88](../ui/src/sections.ts#L88) — Change icon…
- [ ] [sections.ts:116](../ui/src/sections.ts#L116) — Terminals
- [ ] [sections.ts:117](../ui/src/sections.ts#L117) — My profiles…
- [ ] [sections.ts:124](../ui/src/sections.ts#L124) — Local shells: PowerShell, cmd, WSL, bash and your own programs open in tabs next to the SSH sessions.
- [ ] [sections.ts:146](../ui/src/sections.ts#L146) — Name
- [ ] [sections.ts:147](../ui/src/sections.ts#L147) — Program (full path or name)
- [ ] [sections.ts:148](../ui/src/sections.ts#L148) — Arguments
- [ ] [sections.ts:149](../ui/src/sections.ts#L149) — Start folder
- [ ] [sections.ts:150](../ui/src/sections.ts#L150) — Remove
- [ ] [sections.ts:154](../ui/src/sections.ts#L154) — No profiles of your own yet.
- [ ] [sections.ts:161](../ui/src/sections.ts#L161) — My shell profiles
- [ ] [sections.ts:162](../ui/src/sections.ts#L162) — Any program that works in a console: python, a Docker shell, ssh to a jump host, a custom script.
- [ ] [sections.ts:167](../ui/src/sections.ts#L167) — Add profile
- [ ] [sections.ts:168](../ui/src/sections.ts#L168) — Cancel
- [ ] [sections.ts:169](../ui/src/sections.ts#L169) — Save
- [ ] [sections.ts:192](../ui/src/sections.ts#L192) — Only .bat, .cmd, .ps1 and .sh files can be added. Skipped: {0}
- [ ] [sections.ts:209](../ui/src/sections.ts#L209) — New script
- [ ] [sections.ts:210](../ui/src/sections.ts#L210) — File name
- [ ] [sections.ts:211](../ui/src/sections.ts#L211) — It is stored encrypted in the vault.
- [ ] [sections.ts:212](../ui/src/sections.ts#L212) — Create
- [ ] [sections.ts:241](../ui/src/sections.ts#L241) — Delete script?
- [ ] [sections.ts:241](../ui/src/sections.ts#L241) — “{0}” will be deleted from the vault.
- [ ] [sections.ts:241](../ui/src/sections.ts#L241) — Delete
- [ ] [sections.ts:260](../ui/src/sections.ts#L260) — file not found
- [ ] [sections.ts:261](../ui/src/sections.ts#L261) — my script
- [ ] [sections.ts:261](../ui/src/sections.ts#L261) — encrypted
- [ ] [sections.ts:266](../ui/src/sections.ts#L266) — Rename
- [ ] [sections.ts:283](../ui/src/sections.ts#L283) — Mine
- [ ] [sections.ts:286](../ui/src/sections.ts#L286) — The file was not found: {0}
- [ ] [sections.ts:295](../ui/src/sections.ts#L295) — Edit the script
- [ ] [sections.ts:295](../ui/src/sections.ts#L295) — Locate the file…
- [ ] [sections.ts:296](../ui/src/sections.ts#L296) — Run a copy in a new tab
- [ ] [sections.ts:299](../ui/src/sections.ts#L299) — Remove from the list
- [ ] [sections.ts:304](../ui/src/sections.ts#L304) — Links: the files stay where they are
- [ ] [sections.ts:306](../ui/src/sections.ts#L306) — No scripts yet. Create one or drop a file here.
- [ ] [sections.ts:325](../ui/src/sections.ts#L325) — Scripts moved into the encrypted vault: {0}
- [ ] [sections.ts:332](../ui/src/sections.ts#L332) — Drop .bat / .ps1 / .sh files here
- [ ] [sections.ts:332](../ui/src/sections.ts#L332) — only a link is saved, the file is not copied
- [ ] [sections.ts:336](../ui/src/sections.ts#L336) — Scripts
- [ ] [sections.ts:341](../ui/src/sections.ts#L341) — Add a link to a script file
- [ ] [sections.ts:341](../ui/src/sections.ts#L341) — Add link…
- [ ] [sections.ts:350](../ui/src/sections.ts#L350) — Write a script here, or drop a file: only a link to it is stored. “Run” opens a terminal tab with the right shell.
- [ ] [sections.ts:376](../ui/src/sections.ts#L376) — Delete note?
- [ ] [sections.ts:390](../ui/src/sections.ts#L390) — No notes yet. They are stored encrypted in the vault.
- [ ] [sections.ts:433](../ui/src/sections.ts#L433) — Notes
- [ ] [sections.ts:434](../ui/src/sections.ts#L434) — New note
- [ ] [sections.ts:441](../ui/src/sections.ts#L441) — Notes are encrypted in the vault together with your passwords. Name them as you like.

### ui/src/sftpmgr.ts (80)

- [ ] [sftpmgr.ts:34](../ui/src/sftpmgr.ts#L34) — Status
- [ ] [sftpmgr.ts:181](../ui/src/sftpmgr.ts#L181) — Cancel all
- [ ] [sftpmgr.ts:182](../ui/src/sftpmgr.ts#L182) — Clear finished
- [ ] [sftpmgr.ts:202](../ui/src/sftpmgr.ts#L202) — Transfer started: {0}
- [ ] [sftpmgr.ts:203](../ui/src/sftpmgr.ts#L203) — Transfer finished: {0}
- [ ] [sftpmgr.ts:204](../ui/src/sftpmgr.ts#L204) — Transfer failed: {0}: {1}
- [ ] [sftpmgr.ts:205](../ui/src/sftpmgr.ts#L205) — Transfer cancelled: {0}
- [ ] [sftpmgr.ts:232](../ui/src/sftpmgr.ts#L232) — Queued files
- [ ] [sftpmgr.ts:232](../ui/src/sftpmgr.ts#L232) — Failed transfers
- [ ] [sftpmgr.ts:232](../ui/src/sftpmgr.ts#L232) — Successful transfers
- [ ] [sftpmgr.ts:239](../ui/src/sftpmgr.ts#L239) — Name
- [ ] [sftpmgr.ts:239](../ui/src/sftpmgr.ts#L239) — Direction
- [ ] [sftpmgr.ts:239](../ui/src/sftpmgr.ts#L239) — Destination
- [ ] [sftpmgr.ts:239](../ui/src/sftpmgr.ts#L239) — Size
- [ ] [sftpmgr.ts:242](../ui/src/sftpmgr.ts#L242) — Nothing here.
- [ ] [sftpmgr.ts:251](../ui/src/sftpmgr.ts#L251) — Queued
- [ ] [sftpmgr.ts:252](../ui/src/sftpmgr.ts#L252) — Done, skipped: {0}
- [ ] [sftpmgr.ts:252](../ui/src/sftpmgr.ts#L252) — Done
- [ ] [sftpmgr.ts:253](../ui/src/sftpmgr.ts#L253) — Cancelled
- [ ] [sftpmgr.ts:253](../ui/src/sftpmgr.ts#L253) — Error
- [ ] [sftpmgr.ts:256](../ui/src/sftpmgr.ts#L256) — Retry
- [ ] [sftpmgr.ts:258](../ui/src/sftpmgr.ts#L258) — Cancel
- [ ] [sftpmgr.ts:263](../ui/src/sftpmgr.ts#L263) — to the server
- [ ] [sftpmgr.ts:263](../ui/src/sftpmgr.ts#L263) — to this computer
- [ ] [sftpmgr.ts:301](../ui/src/sftpmgr.ts#L301) — View
- [ ] [sftpmgr.ts:302](../ui/src/sftpmgr.ts#L302) — Edit
- [ ] [sftpmgr.ts:303](../ui/src/sftpmgr.ts#L303) — Copy
- [ ] [sftpmgr.ts:304](../ui/src/sftpmgr.ts#L304) — Move
- [ ] [sftpmgr.ts:305](../ui/src/sftpmgr.ts#L305) — New folder
- [ ] [sftpmgr.ts:306](../ui/src/sftpmgr.ts#L306) — Delete
- [ ] [sftpmgr.ts:307](../ui/src/sftpmgr.ts#L307) — Rename
- [ ] [sftpmgr.ts:308](../ui/src/sftpmgr.ts#L308) — Terminal
- [ ] [sftpmgr.ts:309](../ui/src/sftpmgr.ts#L309) — Close tab
- [ ] [sftpmgr.ts:342](../ui/src/sftpmgr.ts#L342) — Compare
- [ ] [sftpmgr.ts:343](../ui/src/sftpmgr.ts#L343) — Filter
- [ ] [sftpmgr.ts:344](../ui/src/sftpmgr.ts#L344) — Log
- [ ] [sftpmgr.ts:345](../ui/src/sftpmgr.ts#L345) — Trees
- [ ] [sftpmgr.ts:350](../ui/src/sftpmgr.ts#L350) — Refresh
- [ ] [sftpmgr.ts:364](../ui/src/sftpmgr.ts#L364) — Files
- [ ] [sftpmgr.ts:369](../ui/src/sftpmgr.ts#L369) — SFTP session open
- [ ] [sftpmgr.ts:410](../ui/src/sftpmgr.ts#L410) — This computer
- [ ] [sftpmgr.ts:417](../ui/src/sftpmgr.ts#L417) — Filter by name…
- [ ] [sftpmgr.ts:431](../ui/src/sftpmgr.ts#L431) — Local site:
- [ ] [sftpmgr.ts:431](../ui/src/sftpmgr.ts#L431) — Remote site:
- [ ] [sftpmgr.ts:472](../ui/src/sftpmgr.ts#L472) — Reconnected
- [ ] [sftpmgr.ts:534](../ui/src/sftpmgr.ts#L534) — The folders are compared: {0} differ, {1} exist on one side only
- [ ] [sftpmgr.ts:568](../ui/src/sftpmgr.ts#L568) — Select a file first.
- [ ] [sftpmgr.ts:599](../ui/src/sftpmgr.ts#L599) — Select files or folders first.
- [ ] [sftpmgr.ts:601](../ui/src/sftpmgr.ts#L601) — {0} objects
- [ ] [sftpmgr.ts:603](../ui/src/sftpmgr.ts#L603) — Move?
- [ ] [sftpmgr.ts:603](../ui/src/sftpmgr.ts#L603) — {0} will be copied to the server and then moved to the trash here.
- [ ] [sftpmgr.ts:603](../ui/src/sftpmgr.ts#L603) — {0} will be copied to this computer and then deleted on the server.
- [ ] [sftpmgr.ts:614](../ui/src/sftpmgr.ts#L614) — Queued for upload: {0}
- [ ] [sftpmgr.ts:614](../ui/src/sftpmgr.ts#L614) — Queued for download: {0}
- [ ] [sftpmgr.ts:620](../ui/src/sftpmgr.ts#L620) — Not everything was copied: the originals stay
- [ ] [sftpmgr.ts:623](../ui/src/sftpmgr.ts#L623) — Some originals could not be deleted
- [ ] [sftpmgr.ts:623](../ui/src/sftpmgr.ts#L623) — The originals are deleted
- [ ] [sftpmgr.ts:651](../ui/src/sftpmgr.ts#L651) — Compress before sending?
- [ ] [sftpmgr.ts:652](../ui/src/sftpmgr.ts#L652) — Folders: {0}, files: {1}.
- [ ] [sftpmgr.ts:653](../ui/src/sftpmgr.ts#L653) — They can be packed into one tar.gz on this computer, sent as a single file and unpacked by a command typed into the terminal of this server (you see it and confirm it). Thousands of small files go much faster this way.
- [ ] [sftpmgr.ts:654](../ui/src/sftpmgr.ts#L654) — Do not offer again (it can be switched on in Settings)
- [ ] [sftpmgr.ts:655](../ui/src/sftpmgr.ts#L655) — Send the files one by one
- [ ] [sftpmgr.ts:655](../ui/src/sftpmgr.ts#L655) — Compress and send
- [ ] [sftpmgr.ts:665](../ui/src/sftpmgr.ts#L665) — Compressing…
- [ ] [sftpmgr.ts:665](../ui/src/sftpmgr.ts#L665) — Packing the selection into one archive. This can take a while.
- [ ] [sftpmgr.ts:672](../ui/src/sftpmgr.ts#L672) — Could not pack: {0}
- [ ] [sftpmgr.ts:677](../ui/src/sftpmgr.ts#L677) — Compressed: {0} files, {1} → {2}
- [ ] [sftpmgr.ts:691](../ui/src/sftpmgr.ts#L691) — The archive was not uploaded
- [ ] [sftpmgr.ts:700](../ui/src/sftpmgr.ts#L700) — The archive is on the server
- [ ] [sftpmgr.ts:701](../ui/src/sftpmgr.ts#L701) — “{0}” ({1}) was uploaded to {2}. This command is typed into the terminal of the server to unpack it (make sure the terminal is at the prompt):
- [ ] [sftpmgr.ts:703](../ui/src/sftpmgr.ts#L703) — Leave the archive
- [ ] [sftpmgr.ts:703](../ui/src/sftpmgr.ts#L703) — Type it in the terminal
- [ ] [sftpmgr.ts:706](../ui/src/sftpmgr.ts#L706) — Archive left on the server: {0}
- [ ] [sftpmgr.ts:708](../ui/src/sftpmgr.ts#L708) — The terminal of this server is not open: type the command yourself.
- [ ] [sftpmgr.ts:710](../ui/src/sftpmgr.ts#L710) — The unpack command was typed into the terminal
- [ ] [sftpmgr.ts:729](../ui/src/sftpmgr.ts#L729) — Close without saving?
- [ ] [sftpmgr.ts:729](../ui/src/sftpmgr.ts#L729) — “{0}” has unsaved changes. They will be lost.
- [ ] [sftpmgr.ts:729](../ui/src/sftpmgr.ts#L729) — Close
- [ ] [sftpmgr.ts:761](../ui/src/sftpmgr.ts#L761) — The file cannot be opened in the editor
- [ ] [sftpmgr.ts:761](../ui/src/sftpmgr.ts#L761) — Download…

### ui/src/shell.ts (95)

- [ ] [shell.ts:101](../ui/src/shell.ts#L101) — Search sessions
- [ ] [shell.ts:102](../ui/src/shell.ts#L102) — user@host:port: quick connect
- [ ] [shell.ts:102](../ui/src/shell.ts#L102) — Quick connect
- [ ] [shell.ts:140](../ui/src/shell.ts#L140) — Home
- [ ] [shell.ts:153](../ui/src/shell.ts#L153) — Connected: {0}
- [ ] [shell.ts:169](../ui/src/shell.ts#L169) — Rename tab
- [ ] [shell.ts:169](../ui/src/shell.ts#L169) — Name
- [ ] [shell.ts:185](../ui/src/shell.ts#L185) — Restart “{0}”?
- [ ] [shell.ts:186](../ui/src/shell.ts#L186) — The program running in it will be stopped and started again.
- [ ] [shell.ts:186](../ui/src/shell.ts#L186) — The terminal will be opened again: the programs running in it are interrupted. The files and the explorer stay.
- [ ] [shell.ts:187](../ui/src/shell.ts#L187) — Don't ask again
- [ ] [shell.ts:188](../ui/src/shell.ts#L188) — Cancel
- [ ] [shell.ts:188](../ui/src/shell.ts#L188) — Restart
- [ ] [shell.ts:212](../ui/src/shell.ts#L212) — Duplicate
- [ ] [shell.ts:213](../ui/src/shell.ts#L213) — Rename
- [ ] [shell.ts:214](../ui/src/shell.ts#L214) — SFTP manager
- [ ] [shell.ts:216](../ui/src/shell.ts#L216) — Close tab
- [ ] [shell.ts:217](../ui/src/shell.ts#L217) — Close other tabs
- [ ] [shell.ts:218](../ui/src/shell.ts#L218) — Close tabs to the right
- [ ] [shell.ts:225](../ui/src/shell.ts#L225) — There are UNSAVED changes in open files, they will be lost.
- [ ] [shell.ts:226](../ui/src/shell.ts#L226) — Close the tab?
- [ ] [shell.ts:226](../ui/src/shell.ts#L226) — Close the session?
- [ ] [shell.ts:226](../ui/src/shell.ts#L226) — The programs running in “{0}” will be interrupted.{1}
- [ ] [shell.ts:226](../ui/src/shell.ts#L226) — Connection to “{0}” will be closed and the programs running in it will be interrupted.{1}
- [ ] [shell.ts:226](../ui/src/shell.ts#L226) — Close
- [ ] [shell.ts:359](../ui/src/shell.ts#L359) — Monitor
- [ ] [shell.ts:361](../ui/src/shell.ts#L361) — Terminal
- [ ] [shell.ts:395](../ui/src/shell.ts#L395) — Close without saving?
- [ ] [shell.ts:395](../ui/src/shell.ts#L395) — “{0}” has unsaved changes. They will be lost.
- [ ] [shell.ts:463](../ui/src/shell.ts#L463) — Untitled
- [ ] [shell.ts:483](../ui/src/shell.ts#L483) — Delete note?
- [ ] [shell.ts:483](../ui/src/shell.ts#L483) — “{0}” will be deleted from the vault.
- [ ] [shell.ts:483](../ui/src/shell.ts#L483) — Delete
- [ ] [shell.ts:517](../ui/src/shell.ts#L517) — Open tabs
- [ ] [shell.ts:558](../ui/src/shell.ts#L558) — Monitoring is unavailable: the server has no SFTP
- [ ] [shell.ts:593](../ui/src/shell.ts#L593) — Copy without commands: {0}
- [ ] [shell.ts:598](../ui/src/shell.ts#L598) — copy of the terminal from {0}: below is a new shell on the same server
- [ ] [shell.ts:609](../ui/src/shell.ts#L609) — Copy {0}
- [ ] [shell.ts:620](../ui/src/shell.ts#L620) — Close the terminal copy?
- [ ] [shell.ts:620](../ui/src/shell.ts#L620) — The connection of this copy will be closed and the programs running in it will be interrupted.
- [ ] [shell.ts:723](../ui/src/shell.ts#L723) — The file cannot be opened in the editor
- [ ] [shell.ts:723](../ui/src/shell.ts#L723) — Download…
- [ ] [shell.ts:763](../ui/src/shell.ts#L763) — SFTP · {0}
- [ ] [shell.ts:787](../ui/src/shell.ts#L787) — No shells were found on this computer. Add your own profile.
- [ ] [shell.ts:791](../ui/src/shell.ts#L791) — This is an SFTP-only connection: it has no terminal.
- [ ] [shell.ts:818](../ui/src/shell.ts#L818) — Select a server in the list or open an SSH tab first.
- [ ] [shell.ts:831](../ui/src/shell.ts#L831) — Enter the address as user@host or user@host:port.
- [ ] [shell.ts:847](../ui/src/shell.ts#L847) — Sessions: {0}
- [ ] [shell.ts:857](../ui/src/shell.ts#L857) — Delete server?
- [ ] [shell.ts:857](../ui/src/shell.ts#L857) — “{0}” and the saved password will be deleted.
- [ ] [shell.ts:863](../ui/src/shell.ts#L863) — Lock the vault?
- [ ] [shell.ts:863](../ui/src/shell.ts#L863) — The open sessions will be closed and the programs running in them will be interrupted.
- [ ] [shell.ts:863](../ui/src/shell.ts#L863) — Lock
- [ ] [shell.ts:899](../ui/src/shell.ts#L899) — · key
- [ ] [shell.ts:903](../ui/src/shell.ts#L903) — Open (Enter)
- [ ] [shell.ts:903](../ui/src/shell.ts#L903) — Connect (Enter)
- [ ] [shell.ts:904](../ui/src/shell.ts#L904) — Edit (F2)
- [ ] [shell.ts:906](../ui/src/shell.ts#L906) — Change icon…
- [ ] [shell.ts:907](../ui/src/shell.ts#L907) — Delete (Del)
- [ ] [shell.ts:920](../ui/src/shell.ts#L920) — Nothing found.
- [ ] [shell.ts:920](../ui/src/shell.ts#L920) — No sessions yet. Click Session on the toolbar.
- [ ] [shell.ts:922](../ui/src/shell.ts#L922) — No SFTP connections yet. Click “New SFTP connection”.
- [ ] [shell.ts:932](../ui/src/shell.ts#L932) — SFTP connections
- [ ] [shell.ts:932](../ui/src/shell.ts#L932) — Files only: no terminal is opened for these connections. The password is kept in the encrypted vault.
- [ ] [shell.ts:932](../ui/src/shell.ts#L932) — New SFTP connection
- [ ] [shell.ts:935](../ui/src/shell.ts#L935) — Your SFTP connections will appear here.
- [ ] [shell.ts:958](../ui/src/shell.ts#L958) — Welcome to d256 Shell
- [ ] [shell.ts:959](../ui/src/shell.ts#L959) — Portable SSH client: terminal, file explorer and editor in one window.
- [ ] [shell.ts:960](../ui/src/shell.ts#L960) — New session
- [ ] [shell.ts:962](../ui/src/shell.ts#L962) — Sessions
- [ ] [shell.ts:966](../ui/src/shell.ts#L966) — Your servers will appear here. Add the first one: its password will be kept in the encrypted vault.
- [ ] [shell.ts:993](../ui/src/shell.ts#L993) — Open an SSH tab: its terminal is duplicated.
- [ ] [shell.ts:1003](../ui/src/shell.ts#L1003) — Session
- [ ] [shell.ts:1004](../ui/src/shell.ts#L1004) — Connect
- [ ] [shell.ts:1007](../ui/src/shell.ts#L1007) — Select a session in the list on the left.
- [ ] [shell.ts:1009](../ui/src/shell.ts#L1009) — Panel
- [ ] [shell.ts:1011](../ui/src/shell.ts#L1011) — SFTP
- [ ] [shell.ts:1013](../ui/src/shell.ts#L1013) — Master password
- [ ] [shell.ts:1014](../ui/src/shell.ts#L1014) — Settings
- [ ] [shell.ts:1021](../ui/src/shell.ts#L1021) — Sections
- [ ] [shell.ts:1028](../ui/src/shell.ts#L1028) — Terminals
- [ ] [shell.ts:1029](../ui/src/shell.ts#L1029) — Scripts
- [ ] [shell.ts:1030](../ui/src/shell.ts#L1030) — Notes
- [ ] [shell.ts:1032](../ui/src/shell.ts#L1032) — Folders
- [ ] [shell.ts:1098](../ui/src/shell.ts#L1098) — Vault unlocked
- [ ] [shell.ts:1103](../ui/src/shell.ts#L1103) — d256 Shell {0}
- [ ] [shell.ts:1112](../ui/src/shell.ts#L1112) — It was open when the program was closed. It connects when you open it.
- [ ] [shell.ts:1113](../ui/src/shell.ts#L1113) — Connect now
- [ ] [shell.ts:1121](../ui/src/shell.ts#L1121) — {0} is not connected yet
- [ ] [shell.ts:1142](../ui/src/shell.ts#L1142) — The connection was not made.
- [ ] [shell.ts:1251](../ui/src/shell.ts#L1251) — Close d256 Shell?
- [ ] [shell.ts:1251](../ui/src/shell.ts#L1251) — There are unsaved changes in open files. They will be lost.
- [ ] [shell.ts:1273](../ui/src/shell.ts#L1273) — Update {0} is available
- [ ] [shell.ts:1274](../ui/src/shell.ts#L1274) — Release page
- [ ] [shell.ts:1275](../ui/src/shell.ts#L1275) — Hide

### ui/src/taskmgr.ts (74)

- [ ] [taskmgr.ts:1](../ui/src/taskmgr.ts#L1) — Monitor
- [ ] [taskmgr.ts:58](../ui/src/taskmgr.ts#L58) — One combined chart instead of one per core
- [ ] [taskmgr.ts:58](../ui/src/taskmgr.ts#L58) — Total load
- [ ] [taskmgr.ts:61](../ui/src/taskmgr.ts#L61) — Usage
- [ ] [taskmgr.ts:62](../ui/src/taskmgr.ts#L62) — Speed
- [ ] [taskmgr.ts:63](../ui/src/taskmgr.ts#L63) — Threads (tasks)
- [ ] [taskmgr.ts:64](../ui/src/taskmgr.ts#L64) — Uptime
- [ ] [taskmgr.ts:65](../ui/src/taskmgr.ts#L65) — CPU temp.
- [ ] [taskmgr.ts:68](../ui/src/taskmgr.ts#L68) — Logical processors
- [ ] [taskmgr.ts:69](../ui/src/taskmgr.ts#L69) — Load over 1 / 5 / 15 min
- [ ] [taskmgr.ts:70](../ui/src/taskmgr.ts#L70) — Running now
- [ ] [taskmgr.ts:89](../ui/src/taskmgr.ts#L89) — % used over {0} s
- [ ] [taskmgr.ts:106](../ui/src/taskmgr.ts#L106) — Logical processor {0}
- [ ] [taskmgr.ts:118](../ui/src/taskmgr.ts#L118) — Memory
- [ ] [taskmgr.ts:119](../ui/src/taskmgr.ts#L119) — Memory usage
- [ ] [taskmgr.ts:121](../ui/src/taskmgr.ts#L121) — Used
- [ ] [taskmgr.ts:121](../ui/src/taskmgr.ts#L121) — Cache and buffers
- [ ] [taskmgr.ts:121](../ui/src/taskmgr.ts#L121) — Free
- [ ] [taskmgr.ts:124](../ui/src/taskmgr.ts#L124) — Available
- [ ] [taskmgr.ts:125](../ui/src/taskmgr.ts#L125) — Cached
- [ ] [taskmgr.ts:128](../ui/src/taskmgr.ts#L128) — Total
- [ ] [taskmgr.ts:129](../ui/src/taskmgr.ts#L129) — Swap used
- [ ] [taskmgr.ts:130](../ui/src/taskmgr.ts#L130) — Swap total
- [ ] [taskmgr.ts:137](../ui/src/taskmgr.ts#L137) — Memory layout: used, cache, free
- [ ] [taskmgr.ts:169](../ui/src/taskmgr.ts#L169) — Disk {0}
- [ ] [taskmgr.ts:170](../ui/src/taskmgr.ts#L170) — Active time
- [ ] [taskmgr.ts:171](../ui/src/taskmgr.ts#L171) — Disk transfer rate (solid: read, dashed: write)
- [ ] [taskmgr.ts:173](../ui/src/taskmgr.ts#L173) — Average response time
- [ ] [taskmgr.ts:174](../ui/src/taskmgr.ts#L174) — Read speed
- [ ] [taskmgr.ts:175](../ui/src/taskmgr.ts#L175) — Write speed
- [ ] [taskmgr.ts:178](../ui/src/taskmgr.ts#L178) — Capacity
- [ ] [taskmgr.ts:179](../ui/src/taskmgr.ts#L179) — Type
- [ ] [taskmgr.ts:180](../ui/src/taskmgr.ts#L180) — Model
- [ ] [taskmgr.ts:181](../ui/src/taskmgr.ts#L181) — Operations per second (r / w)
- [ ] [taskmgr.ts:182](../ui/src/taskmgr.ts#L182) — Request queue
- [ ] [taskmgr.ts:216](../ui/src/taskmgr.ts#L216) — Throughput (solid: receive, dashed: send)
- [ ] [taskmgr.ts:217](../ui/src/taskmgr.ts#L217) — Send
- [ ] [taskmgr.ts:219](../ui/src/taskmgr.ts#L219) — Receive
- [ ] [taskmgr.ts:221](../ui/src/taskmgr.ts#L221) — Adapter
- [ ] [taskmgr.ts:222](../ui/src/taskmgr.ts#L222) — State
- [ ] [taskmgr.ts:223](../ui/src/taskmgr.ts#L223) — Link speed
- [ ] [taskmgr.ts:224](../ui/src/taskmgr.ts#L224) — MAC address
- [ ] [taskmgr.ts:225](../ui/src/taskmgr.ts#L225) — Total received
- [ ] [taskmgr.ts:226](../ui/src/taskmgr.ts#L226) — Total sent
- [ ] [taskmgr.ts:237](../ui/src/taskmgr.ts#L237) — Gbit/s
- [ ] [taskmgr.ts:237](../ui/src/taskmgr.ts#L237) — Mbit/s
- [ ] [taskmgr.ts:245](../ui/src/taskmgr.ts#L245) — {0} Mbit/s
- [ ] [taskmgr.ts:260](../ui/src/taskmgr.ts#L260) — Engines: 3D, CUDA (Compute), Copy
- [ ] [taskmgr.ts:261](../ui/src/taskmgr.ts#L261) — Video memory (VRAM)
- [ ] [taskmgr.ts:262](../ui/src/taskmgr.ts#L262) — Temperature
- [ ] [taskmgr.ts:265](../ui/src/taskmgr.ts#L265) — Copy
- [ ] [taskmgr.ts:266](../ui/src/taskmgr.ts#L266) — Video engine
- [ ] [taskmgr.ts:267](../ui/src/taskmgr.ts#L267) — VRAM
- [ ] [taskmgr.ts:269](../ui/src/taskmgr.ts#L269) — Power
- [ ] [taskmgr.ts:270](../ui/src/taskmgr.ts#L270) — Fan
- [ ] [taskmgr.ts:272](../ui/src/taskmgr.ts#L272) — Clock
- [ ] [taskmgr.ts:273](../ui/src/taskmgr.ts#L273) — Power limit
- [ ] [taskmgr.ts:274](../ui/src/taskmgr.ts#L274) — Overall load
- [ ] [taskmgr.ts:309](../ui/src/taskmgr.ts#L309) — Processes
- [ ] [taskmgr.ts:315](../ui/src/taskmgr.ts#L315) — The busiest processes: processor, video card and memory.
- [ ] [taskmgr.ts:316](../ui/src/taskmgr.ts#L316) — Name
- [ ] [taskmgr.ts:338](../ui/src/taskmgr.ts#L338) — Nothing is busy right now.
- [ ] [taskmgr.ts:365](../ui/src/taskmgr.ts#L365) — {0} ms
- [ ] [taskmgr.ts:365](../ui/src/taskmgr.ts#L365) — 1 second
- [ ] [taskmgr.ts:365](../ui/src/taskmgr.ts#L365) — {0} seconds
- [ ] [taskmgr.ts:366](../ui/src/taskmgr.ts#L366) — How often to refresh the charts
- [ ] [taskmgr.ts:367](../ui/src/taskmgr.ts#L367) — Pause
- [ ] [taskmgr.ts:368](../ui/src/taskmgr.ts#L368) — Every: {0}
- [ ] [taskmgr.ts:369](../ui/src/taskmgr.ts#L369) — Custom rate…
- [ ] [taskmgr.ts:370](../ui/src/taskmgr.ts#L370) — Interval in milliseconds, from 100 to 60000
- [ ] [taskmgr.ts:401](../ui/src/taskmgr.ts#L401) — From 100 to 60000 ms
- [ ] [taskmgr.ts:409](../ui/src/taskmgr.ts#L409) — Refresh rate
- [ ] [taskmgr.ts:435](../ui/src/taskmgr.ts#L435) — Disk {0} ({1})
- [ ] [taskmgr.ts:464](../ui/src/taskmgr.ts#L464) — Collecting data… (a second sample is needed, it takes a couple of seconds)

### ui/src/terminal.ts (15)

- [ ] [terminal.ts:57](../ui/src/terminal.ts#L57) — {0} chars
- [ ] [terminal.ts:61](../ui/src/terminal.ts#L61) — Pasted text
- [ ] [terminal.ts:63](../ui/src/terminal.ts#L63) — Paste {0} lines?
- [ ] [terminal.ts:63](../ui/src/terminal.ts#L63) — Paste a large fragment?
- [ ] [terminal.ts:64](../ui/src/terminal.ts#L64) — The pasted text may run as commands ({0}). It can be edited.
- [ ] [terminal.ts:68](../ui/src/terminal.ts#L68) — Paste text?
- [ ] [terminal.ts:84](../ui/src/terminal.ts#L84) — Cancel
- [ ] [terminal.ts:84](../ui/src/terminal.ts#L84) — Paste
- [ ] [terminal.ts:159](../ui/src/terminal.ts#L159) — Search in the output
- [ ] [terminal.ts:164](../ui/src/terminal.ts#L164) — Previous (Shift+Enter)
- [ ] [terminal.ts:165](../ui/src/terminal.ts#L165) — Next (Enter)
- [ ] [terminal.ts:166](../ui/src/terminal.ts#L166) — Close (Esc)
- [ ] [terminal.ts:216](../ui/src/terminal.ts#L216) — Could not read the clipboard.
- [ ] [terminal.ts:290](../ui/src/terminal.ts#L290) — Enter retries, Esc closes the tab
- [ ] [terminal.ts:322](../ui/src/terminal.ts#L322) — Session ended, code {0}. Enter reconnects, Esc closes the tab

### ui/src/themes.ts (1)

- [ ] [themes.ts:35](../ui/src/themes.ts#L35) — High contrast

### ui/src/transfers.ts (24)

- [ ] [transfers.ts:29](../ui/src/transfers.ts#L29) — The folder already exists
- [ ] [transfers.ts:29](../ui/src/transfers.ts#L29) — The file already exists
- [ ] [transfers.ts:30](../ui/src/transfers.ts#L30) — “{0}” already exists {1}.
- [ ] [transfers.ts:31](../ui/src/transfers.ts#L31) — The contents of the folders will be merged; for files with the same name the chosen action applies.
- [ ] [transfers.ts:32](../ui/src/transfers.ts#L32) — Apply to all
- [ ] [transfers.ts:33](../ui/src/transfers.ts#L33) — Cancel
- [ ] [transfers.ts:33](../ui/src/transfers.ts#L33) — Skip
- [ ] [transfers.ts:33](../ui/src/transfers.ts#L33) — Keep both
- [ ] [transfers.ts:33](../ui/src/transfers.ts#L33) — Merge and replace
- [ ] [transfers.ts:33](../ui/src/transfers.ts#L33) — Replace
- [ ] [transfers.ts:55](../ui/src/transfers.ts#L55) — on the server
- [ ] [transfers.ts:55](../ui/src/transfers.ts#L55) — in the selected folder
- [ ] [transfers.ts:65](../ui/src/transfers.ts#L65) — Everything was skipped: nothing to transfer.
- [ ] [transfers.ts:134](../ui/src/transfers.ts#L134) — The file belongs to another user
- [ ] [transfers.ts:135](../ui/src/transfers.ts#L135) — “{0}”: with a normal (atomic) replacement the file owner will change to you. You can write straight into the existing file (not atomic: the file may be damaged if the connection drops) or replace the file and change its owner.
- [ ] [transfers.ts:141](../ui/src/transfers.ts#L141) — Write in place
- [ ] [transfers.ts:159](../ui/src/transfers.ts#L159) — Transfers · active: {0}
- [ ] [transfers.ts:159](../ui/src/transfers.ts#L159) — Transfers
- [ ] [transfers.ts:160](../ui/src/transfers.ts#L160) — Clear finished
- [ ] [transfers.ts:161](../ui/src/transfers.ts#L161) — Maximize
- [ ] [transfers.ts:161](../ui/src/transfers.ts#L161) — Minimize
- [ ] [transfers.ts:177](../ui/src/transfers.ts#L177) — Retry
- [ ] [transfers.ts:182](../ui/src/transfers.ts#L182) — Skipped: {0} (hover to see)
- [ ] [transfers.ts:199](../ui/src/transfers.ts#L199) — Transfer not found.

### ui/src/updates.ts (3)

- [ ] [updates.ts:40](../ui/src/updates.ts#L40) — No release was found.
- [ ] [updates.ts:43](../ui/src/updates.ts#L43) — Unexpected answer from GitHub.
- [ ] [updates.ts:49](../ui/src/updates.ts#L49) — no answer in 8 seconds

---

## Приложение Б. Тексты бэкенда (Rust-ядро) — полный разбор, без эвристики по регистру

**Метод.** (1) Разобраны **все** строковые литералы длиной ≥ 6 с буквами из `crates/core/src`, `crates/devbridge/src`, `src-tauri/src` (код до `#[cfg(test)]`): 1182 литерала. (2) Интерфейс переводит **любое** сообщение ядра функцией `tm()` ([i18n.ts](../ui/src/i18n.ts#L69)): точное совпадение с ключом каталога либо ключ с `{n}` как шаблон; `ApiError` вызывает её в конструкторе ([api/index.ts:13](../ui/src/api/index.ts#L13)), задачи передач/монитора — явно (`tm(job.error)` в transfers.ts:180, sftpmgr.ts:204/253, explorer.ts:1044, dialogs.ts:319). (3) Литерал считается переводимым, если он (после замены `{имя}`→`{0}`, `{1}`…) есть среди ключей любого из 7 каталогов. (4) Обратная проверка: ключи каталога ru, которых нет в `ui/src/*.ts` дословно, — 115 шт.; 104 из них найдены среди литералов Rust (Б.1), остальные 11 — тексты UI, собранные в TS из нескольких строк/шаблонов (Б.4).

**Правило для Rust-версии:** английский текст сообщения — это ключ перевода; менять его нельзя без правки всех 7 каталогов; сообщение с подстановками должно давать ту же форму `{0}`, `{1}` в том же порядке.

### Б.1 Сообщения ядра, которые есть в каталогах и переводятся (200 вхождений)
#### crates/core/src/archive.rs
- [ ] [archive.rs:69](../crates/core/src/archive.rs#L69) — Nesting is too deep.

#### crates/core/src/hub.rs
- [ ] [hub.rs:341](../crates/core/src/hub.rs#L341) — Connection cancelled.
- [ ] [hub.rs:440](../crates/core/src/hub.rs#L440) — The request is already closed.
- [ ] [hub.rs:463](../crates/core/src/hub.rs#L463) — There is no key to replace. Connect again.
- [ ] [hub.rs:467](../crates/core/src/hub.rs#L467) — Could not update known_hosts: {0}
- [ ] [hub.rs:474](../crates/core/src/hub.rs#L474) — The session is closed.
- [ ] [hub.rs:480](../crates/core/src/hub.rs#L480) — SFTP is unavailable.
- [ ] [hub.rs:495](../crates/core/src/hub.rs#L495) — Connection to the server lost.
- [ ] [hub.rs:519](../crates/core/src/hub.rs#L519) — A parameter is missing {0}.
- [ ] [hub.rs:557](../crates/core/src/hub.rs#L557) — Invalid permissions.
- [ ] [hub.rs:637](../crates/core/src/hub.rs#L637) — Unknown operation: {0}
- [ ] [hub.rs:736](../crates/core/src/hub.rs#L736) — Connection to the server lost. The editor content is kept in the window; reconnect and press Ctrl+S again.
- [ ] [hub.rs:762](../crates/core/src/hub.rs#L762) — Monitoring is unavailable: the server does not provide /proc (Linux is required).
- [ ] [hub.rs:864](../crates/core/src/hub.rs#L864) — Could not start askpass: {0}
- [ ] [hub.rs:967](../crates/core/src/hub.rs#L967) — The terminal is closed.
- [ ] [hub.rs:978](../crates/core/src/hub.rs#L978) — Could not write to the terminal: {0}
- [ ] [hub.rs:1005](../crates/core/src/hub.rs#L1005) — The terminal is not running.
- [ ] [hub.rs:1008](../crates/core/src/hub.rs#L1008) — Could not determine the connection port of the terminal.

#### crates/core/src/keyfile.rs
- [ ] [keyfile.rs:32](../crates/core/src/keyfile.rs#L32) — No private key file specified.
- [ ] [keyfile.rs:35](../crates/core/src/keyfile.rs#L35) — Private key file not found: {0}
- [ ] [keyfile.rs:41](../crates/core/src/keyfile.rs#L41) — Could not read the key {0}: {1}
- [ ] [keyfile.rs:48](../crates/core/src/keyfile.rs#L48) — File {0} is in PuTTY format (.ppk): it is not supported. Convert it to OpenSSH format (PuTTYgen: Conversions → Export OpenSSH key, or `puttygen key.ppk -O private-openssh -o key`).
- [ ] [keyfile.rs:54](../crates/core/src/keyfile.rs#L54) — {0} is a public key (.pub). A PRIVATE key file is needed.

#### crates/core/src/localfs.rs
- [ ] [localfs.rs:24](../crates/core/src/localfs.rs#L24) — Invalid path: {0}
- [ ] [localfs.rs:168](../crates/core/src/localfs.rs#L168) — No such file or folder.
- [ ] [localfs.rs:169](../crates/core/src/localfs.rs#L169) — No access rights.
- [ ] [localfs.rs:170](../crates/core/src/localfs.rs#L170) — Error: {0}
- [ ] [localfs.rs:193](../crates/core/src/localfs.rs#L193) — Invalid name.
- [ ] [localfs.rs:213](../crates/core/src/localfs.rs#L213) — “{0}” already exists.
- [ ] [localfs.rs:264](../crates/core/src/localfs.rs#L264) — {0} (copy {1}){2}
- [ ] [localfs.rs:270](../crates/core/src/localfs.rs#L270) — Could not find a free name.
- [ ] [localfs.rs:283](../crates/core/src/localfs.rs#L283) — A folder cannot be moved into itself.
- [ ] [localfs.rs:289](../crates/core/src/localfs.rs#L289) — “{0}” already exists in the destination folder.
- [ ] [localfs.rs:303](../crates/core/src/localfs.rs#L303) — Nesting is too deep.
- [ ] [localfs.rs:334](../crates/core/src/localfs.rs#L334) — Special files cannot be copied.
- [ ] [localfs.rs:341](../crates/core/src/localfs.rs#L341) — A folder cannot be copied into itself.
- [ ] [localfs.rs:394](../crates/core/src/localfs.rs#L394) — “{0}” is a home folder or its parent: such things can only be deleted by hand in a terminal.
- [ ] [localfs.rs:468](../crates/core/src/localfs.rs#L468) — Invalid path.

#### crates/core/src/monitor.rs
- [ ] [monitor.rs:85](../crates/core/src/monitor.rs#L85) — Cached

#### crates/core/src/paths.rs
- [ ] [paths.rs:17](../crates/core/src/paths.rs#L17) — Could not determine the program folder.

#### crates/core/src/service.rs
- [ ] [service.rs:144](../crates/core/src/service.rs#L144) — Invalid server address.
- [ ] [service.rs:147](../crates/core/src/service.rs#L147) — Invalid user name.
- [ ] [service.rs:152](../crates/core/src/service.rs#L152) — The port must be from 1 to 65535.
- [ ] [service.rs:160](../crates/core/src/service.rs#L160) — Specify the server name.
- [ ] [service.rs:252](../crates/core/src/service.rs#L252) — Missing parameter session_id
- [ ] [service.rs:294](../crates/core/src/service.rs#L294) — Invalid settings: {0}
- [ ] [service.rs:297](../crates/core/src/service.rs#L297) — Could not save the settings: {0}
- [ ] [service.rs:330](../crates/core/src/service.rs#L330) — Missing parameter {0}
- [ ] [service.rs:339](../crates/core/src/service.rs#L339) — The master password must be at least 8 characters long.
- [ ] [service.rs:551](../crates/core/src/service.rs#L551) — Invalid input data.
- [ ] [service.rs:587](../crates/core/src/service.rs#L587) — Missing parameter id
- [ ] [service.rs:634](../crates/core/src/service.rs#L634) — Unknown method: {0}
- [ ] [service.rs:693](../crates/core/src/service.rs#L693) — Unknown transfer kind.
- [ ] [service.rs:715](../crates/core/src/service.rs#L715) — Missing parameter items
- [ ] [service.rs:733](../crates/core/src/service.rs#L733) — Nothing to transfer.
- [ ] [service.rs:783](../crates/core/src/service.rs#L783) — This transfer cannot be retried.
- [ ] [service.rs:822](../crates/core/src/service.rs#L822) — Missing parameter attempt
- [ ] [service.rs:842](../crates/core/src/service.rs#L842) — Server not found.
- [ ] [service.rs:922](../crates/core/src/service.rs#L922) — Internal error (mutex).
- [ ] [service.rs:932](../crates/core/src/service.rs#L932) — The vault is locked.

#### crates/core/src/service/folders.rs
- [ ] [folders.rs:266](../crates/core/src/service/folders.rs#L266) — A folder cannot be moved into itself.

#### crates/core/src/service/local.rs
- [ ] [local.rs:36](../crates/core/src/service/local.rs#L36) — Invalid file name.
- [ ] [local.rs:264](../crates/core/src/service/local.rs#L264) — Missing parameter id
- [ ] [local.rs:301](../crates/core/src/service/local.rs#L301) — Unknown encoding “{0}”.
- [ ] [local.rs:308](../crates/core/src/service/local.rs#L308) — Character “{0}” (U+{1}) cannot be written in the encoding {2}. Remove it or choose another encoding (for example, UTF-8).
- [ ] [local.rs:359](../crates/core/src/service/local.rs#L359) — “{0}” already exists.
- [ ] [local.rs:510](../crates/core/src/service/local.rs#L510) — Missing parameter {0}
- [ ] [local.rs:568](../crates/core/src/service/local.rs#L568) — Unknown operation: {0}
- [ ] [local.rs:660](../crates/core/src/service/local.rs#L660) — Untitled

#### crates/core/src/sftp/codec.rs
- [ ] [codec.rs:33](../crates/core/src/sftp/codec.rs#L33) — Unicode (UTF-8)
- [ ] [codec.rs:34](../crates/core/src/sftp/codec.rs#L34) — Unicode (UTF-16 LE, as in Windows)
- [ ] [codec.rs:35](../crates/core/src/sftp/codec.rs#L35) — Unicode (UTF-16 BE)
- [ ] [codec.rs:36](../crates/core/src/sftp/codec.rs#L36) — Cyrillic (Windows-1251)
- [ ] [codec.rs:37](../crates/core/src/sftp/codec.rs#L37) — Cyrillic (KOI8-R)
- [ ] [codec.rs:38](../crates/core/src/sftp/codec.rs#L38) — Cyrillic (KOI8-U)
- [ ] [codec.rs:39](../crates/core/src/sftp/codec.rs#L39) — Cyrillic (DOS, CP866)
- [ ] [codec.rs:40](../crates/core/src/sftp/codec.rs#L40) — Cyrillic (ISO 8859-5)
- [ ] [codec.rs:41](../crates/core/src/sftp/codec.rs#L41) — Cyrillic (Mac)
- [ ] [codec.rs:42](../crates/core/src/sftp/codec.rs#L42) — Western Europe (Windows-1252 / Latin-1)
- [ ] [codec.rs:43](../crates/core/src/sftp/codec.rs#L43) — Western Europe (Latin-9)
- [ ] [codec.rs:44](../crates/core/src/sftp/codec.rs#L44) — Central Europe (Windows-1250)
- [ ] [codec.rs:45](../crates/core/src/sftp/codec.rs#L45) — Central Europe (ISO 8859-2)
- [ ] [codec.rs:46](../crates/core/src/sftp/codec.rs#L46) — Greek (Windows-1253)
- [ ] [codec.rs:47](../crates/core/src/sftp/codec.rs#L47) — Turkish (Windows-1254)
- [ ] [codec.rs:48](../crates/core/src/sftp/codec.rs#L48) — Hebrew (Windows-1255)
- [ ] [codec.rs:49](../crates/core/src/sftp/codec.rs#L49) — Arabic (Windows-1256)
- [ ] [codec.rs:50](../crates/core/src/sftp/codec.rs#L50) — Baltic (Windows-1257)
- [ ] [codec.rs:51](../crates/core/src/sftp/codec.rs#L51) — Vietnamese (Windows-1258)
- [ ] [codec.rs:52](../crates/core/src/sftp/codec.rs#L52) — Thai (Windows-874)
- [ ] [codec.rs:53](../crates/core/src/sftp/codec.rs#L53) — Japanese (Shift_JIS)
- [ ] [codec.rs:54](../crates/core/src/sftp/codec.rs#L54) — Japanese (EUC-JP)
- [ ] [codec.rs:55](../crates/core/src/sftp/codec.rs#L55) — Japanese (ISO-2022-JP)
- [ ] [codec.rs:56](../crates/core/src/sftp/codec.rs#L56) — Chinese Simplified (GBK)
- [ ] [codec.rs:57](../crates/core/src/sftp/codec.rs#L57) — Chinese (GB18030)
- [ ] [codec.rs:58](../crates/core/src/sftp/codec.rs#L58) — Chinese Traditional (Big5)
- [ ] [codec.rs:59](../crates/core/src/sftp/codec.rs#L59) — Korean (EUC-KR)
- [ ] [codec.rs:60](../crates/core/src/sftp/codec.rs#L60) — Western Europe (Mac Roman)
- [ ] [codec.rs:180](../crates/core/src/sftp/codec.rs#L180) — The file is binary (it has null bytes): the editor does not open it. Download the file.
- [ ] [codec.rs:181](../crates/core/src/sftp/codec.rs#L181) — Unknown encoding “{0}”.
- [ ] [codec.rs:182](../crates/core/src/sftp/codec.rs#L182) — The file has bytes that are invalid in the encoding {0}. Choose another encoding (the list is at the bottom right).
- [ ] [codec.rs:183](../crates/core/src/sftp/codec.rs#L183) — The file cannot be edited safely as {0}: after saving some of the bytes would change. Choose another encoding.

#### crates/core/src/sftp/conn.rs
- [ ] [conn.rs:126](../crates/core/src/sftp/conn.rs#L126) — The server does not respond (timeout exceeded).
- [ ] [conn.rs:127](../crates/core/src/sftp/conn.rs#L127) — Could not connect: {0}
- [ ] [conn.rs:130](../crates/core/src/sftp/conn.rs#L130) — WARNING: the server key {0} changed! A man-in-the-middle attack is possible. The connection was not made.
- [ ] [conn.rs:133](../crates/core/src/sftp/conn.rs#L133) — Server key {0} revoked (@revoked). The connection was not made.
- [ ] [conn.rs:134](../crates/core/src/sftp/conn.rs#L134) — The server key was not accepted. The connection was cancelled.
- [ ] [conn.rs:135](../crates/core/src/sftp/conn.rs#L135) — Wrong password (or login is not allowed for this user).
- [ ] [conn.rs:136](../crates/core/src/sftp/conn.rs#L136) — Login failed: the credentials were rejected.
- [ ] [conn.rs:137](../crates/core/src/sftp/conn.rs#L137) — Login cancelled.
- [ ] [conn.rs:139](../crates/core/src/sftp/conn.rs#L139) — The server did not accept the private key. Check that the matching public key is added to ~/.ssh/authorized_keys of this user on the server.
- [ ] [conn.rs:140](../crates/core/src/sftp/conn.rs#L140) — The server does not support password login (available: {0}).
- [ ] [conn.rs:141](../crates/core/src/sftp/conn.rs#L141) — SSH protocol error: {0}
- [ ] [conn.rs:644](../crates/core/src/sftp/conn.rs#L644) — The server did not provide SFTP: the subsystem is disabled or forbidden for this user ({0}). The terminal works, the file panel is unavailable. SFTP is not available on OpenWrt (dropbear) by default: run “opkg update && opkg install openssh-sftp-server” in the terminal and reconnect.
- [ ] [conn.rs:654](../crates/core/src/sftp/conn.rs#L654) — No such file or folder.
- [ ] [conn.rs:655](../crates/core/src/sftp/conn.rs#L655) — No access rights.
- [ ] [conn.rs:657](../crates/core/src/sftp/conn.rs#L657) — Connection to the server lost.
- [ ] [conn.rs:659](../crates/core/src/sftp/conn.rs#L659) — Server error: {0}
- [ ] [conn.rs:661](../crates/core/src/sftp/conn.rs#L661) — SFTP error: {0}
- [ ] [conn.rs:689](../crates/core/src/sftp/conn.rs#L689) — The server does not accept key login (the publickey method is disabled).
- [ ] [conn.rs:728](../crates/core/src/sftp/conn.rs#L728) — Password for {0}@{1}:
- [ ] [conn.rs:833](../crates/core/src/sftp/conn.rs#L833) — Could not read the key {0}: {1}. OpenSSH and PEM keys are supported (RSA, ECDSA, Ed25519).
- [ ] [conn.rs:850](../crates/core/src/sftp/conn.rs#L850) — Passphrase for the key {0}:
- [ ] [conn.rs:861](../crates/core/src/sftp/conn.rs#L861) — Wrong passphrase for the key {0}.

#### crates/core/src/sftp/edit.rs
- [ ] [edit.rs:209](../crates/core/src/sftp/edit.rs#L209) — {0}: no write permission for user {1}.
- [ ] [edit.rs:226](../crates/core/src/sftp/edit.rs#L226) — Invalid path.
- [ ] [edit.rs:237](../crates/core/src/sftp/edit.rs#L237) — “{0}” already exists.
- [ ] [edit.rs:251](../crates/core/src/sftp/edit.rs#L251) — This is not a regular file.
- [ ] [edit.rs:258](../crates/core/src/sftp/edit.rs#L258) — The file is too large for the editor ({0} MB, limit {1} MB). Download it.
- [ ] [edit.rs:338](../crates/core/src/sftp/edit.rs#L338) — Character “{0}” (U+{1}) cannot be written in the encoding {2}. Remove it or choose another encoding (for example, UTF-8).
- [ ] [edit.rs:358](../crates/core/src/sftp/edit.rs#L358) — The file was deleted on the server. Create it again?
- [ ] [edit.rs:364](../crates/core/src/sftp/edit.rs#L364) — A file with this name has appeared on the server: it will not be overwritten.
- [ ] [edit.rs:387](../crates/core/src/sftp/edit.rs#L387) — The file changed on the server since it was opened.
- [ ] [edit.rs:412](../crates/core/src/sftp/edit.rs#L412) — The file belongs to another user: an atomic replacement will change the owner. Write in place (not atomic) or cancel?
- [ ] [edit.rs:423](../crates/core/src/sftp/edit.rs#L423) — Cannot write to the folder of the file for user {0}, so a safe (atomic) replacement is impossible. You can write in place: this is not atomic and the file may be damaged if the connection drops.
- [ ] [edit.rs:431](../crates/core/src/sftp/edit.rs#L431) — The file already exists and was not overwritten.

#### crates/core/src/sftp/ops.rs
- [ ] [ops.rs:14](../crates/core/src/sftp/ops.rs#L14) — Invalid path: {0}
- [ ] [ops.rs:53](../crates/core/src/sftp/ops.rs#L53) — Operation on “{0}” is forbidden.
- [ ] [ops.rs:74](../crates/core/src/sftp/ops.rs#L74) — Invalid name.
- [ ] [ops.rs:78](../crates/core/src/sftp/ops.rs#L78) — “{0}” already exists.
- [ ] [ops.rs:127](../crates/core/src/sftp/ops.rs#L127) — A folder cannot be moved into itself.
- [ ] [ops.rs:136](../crates/core/src/sftp/ops.rs#L136) — “{0}” already exists in the destination folder.
- [ ] [ops.rs:156](../crates/core/src/sftp/ops.rs#L156) — {0} (copy {1}){2}
- [ ] [ops.rs:162](../crates/core/src/sftp/ops.rs#L162) — Could not find a free name.
- [ ] [ops.rs:174](../crates/core/src/sftp/ops.rs#L174) — A folder cannot be copied into itself.
- [ ] [ops.rs:189](../crates/core/src/sftp/ops.rs#L189) — Nesting is too deep.
- [ ] [ops.rs:240](../crates/core/src/sftp/ops.rs#L240) — Special files cannot be copied.
- [ ] [ops.rs:252](../crates/core/src/sftp/ops.rs#L252) — “{0}” is a home folder or its parent: such things can only be deleted by hand in a terminal.
- [ ] [ops.rs:273](../crates/core/src/sftp/ops.rs#L273) — “{0}” contains a file with a non-UTF-8 name; delete it in the terminal.
- [ ] [ops.rs:328](../crates/core/src/sftp/ops.rs#L328) — Invalid permissions.
- [ ] [ops.rs:396](../crates/core/src/sftp/ops.rs#L396) — Give a user, a group or both.

#### crates/core/src/sftp/xfer.rs
- [ ] [xfer.rs:40](../crates/core/src/sftp/xfer.rs#L40) — No access rights.
- [ ] [xfer.rs:41](../crates/core/src/sftp/xfer.rs#L41) — The file already exists.
- [ ] [xfer.rs:43](../crates/core/src/sftp/xfer.rs#L43) — The file belongs to another user: replacing it will change the owner.
- [ ] [xfer.rs:216](../crates/core/src/sftp/xfer.rs#L216) — Could not find a free name.
- [ ] [xfer.rs:277](../crates/core/src/sftp/xfer.rs#L277) — Invalid path: {0}
- [ ] [xfer.rs:531](../crates/core/src/sftp/xfer.rs#L531) — Nesting is too deep.
- [ ] [xfer.rs:590](../crates/core/src/sftp/xfer.rs#L590) — {0}: already exists

#### crates/core/src/terminal/args.rs
- [ ] [args.rs:184](../crates/core/src/terminal/args.rs#L184) — Invalid server address.
- [ ] [args.rs:190](../crates/core/src/terminal/args.rs#L190) — Invalid user name.

#### crates/core/src/terminal/context.rs
- [ ] [context.rs:150](../crates/core/src/terminal/context.rs#L150) — The server does not provide /proc (Linux is required).
- [ ] [context.rs:203](../crates/core/src/terminal/context.rs#L203) — The shell of this terminal was not found on the server (no SSH_CONNECTION/SSH_CLIENT in the process environment).

#### crates/core/src/transfers.rs
- [ ] [transfers.rs:280](../crates/core/src/transfers.rs#L280) — Too much data to drag ({0} MB, limit {1} MB): use “Download…”.
- [ ] [transfers.rs:304](../crates/core/src/transfers.rs#L304) — {0}: invalid name
- [ ] [transfers.rs:345](../crates/core/src/transfers.rs#L345) — {0}: already exists

#### crates/core/src/vault.rs
- [ ] [vault.rs:51](../crates/core/src/vault.rs#L51) — The vault file was not found, but there is a backup (vault.bin.bak).
- [ ] [vault.rs:54](../crates/core/src/vault.rs#L54) — The vault was not found.
- [ ] [vault.rs:55](../crates/core/src/vault.rs#L55) — The vault file is damaged ({0}).
- [ ] [vault.rs:57](../crates/core/src/vault.rs#L57) — Unsupported vault format version: {0}.
- [ ] [vault.rs:61](../crates/core/src/vault.rs#L61) — Wrong master password, or the vault file was changed or damaged.
- [ ] [vault.rs:63](../crates/core/src/vault.rs#L63) — Error accessing the vault file: {0}

### Б.2 Тексты ядра с пробелами, которых **нет** ни в одном каталоге (210 шт.; не журнал)

Часть — реальные пользовательские сообщения, остающиеся английскими при любом языке (унаследованный пробел старой версии, например тексты проверки ключа в `keyfile.rs`); часть — не тексты для людей (форматы файлов, пути счётчиков, внутренние имена). Решение «переводить ли» принимает пользователь, по умолчанию в Rust-версии поведение сохраняется (остаются английскими).

#### crates/core/src/archive.rs
- [ ] [archive.rs:71](../crates/core/src/archive.rs#L71) — {0}: {1}
- [ ] [archive.rs:124](../crates/core/src/archive.rs#L124) — Cannot pack {0}

#### crates/core/src/hub.rs
- [ ] [hub.rs:225](../crates/core/src/hub.rs#L225) — tokio runtime
- [ ] [hub.rs:823](../crates/core/src/hub.rs#L823) — Could not prepare the key: {0}

#### crates/core/src/keyfile.rs
- [ ] [keyfile.rs:52](../crates/core/src/keyfile.rs#L52) — PUBLIC KEY
- [ ] [keyfile.rs:70](../crates/core/src/keyfile.rs#L70) — The private key is empty.
- [ ] [keyfile.rs:73](../crates/core/src/keyfile.rs#L73) — This is not a private key file: it is too large.
- [ ] [keyfile.rs:76](../crates/core/src/keyfile.rs#L76) — This key is in PuTTY format (.ppk): it is not supported. Convert it to OpenSSH format (PuTTYgen: Conversions → Export OpenSSH key).
- [ ] [keyfile.rs:79](../crates/core/src/keyfile.rs#L79) — This is a public key (.pub). A PRIVATE key is needed.
- [ ] [keyfile.rs:81](../crates/core/src/keyfile.rs#L81) — -----BEGIN 
- [ ] [keyfile.rs:81](../crates/core/src/keyfile.rs#L81) — PRIVATE KEY-----
- [ ] [keyfile.rs:83](../crates/core/src/keyfile.rs#L83) — This is not a private key: it must start with “-----BEGIN … PRIVATE KEY-----”.

#### crates/core/src/known_hosts.rs
- [ ] [known_hosts.rs:265](../crates/core/src/known_hosts.rs#L265) — {0} {1} {2}\\n
- [ ] [known_hosts.rs:271](../crates/core/src/known_hosts.rs#L271) — hmac key

#### crates/core/src/localfs.rs
- [ ] [localfs.rs:262](../crates/core/src/localfs.rs#L262) — {0} (copy){1}
- [ ] [localfs.rs:377](../crates/core/src/localfs.rs#L377) — program files
- [ ] [localfs.rs:378](../crates/core/src/localfs.rs#L378) — program files (x86)
- [ ] [localfs.rs:438](../crates/core/src/localfs.rs#L438) — Could not move it to the recycle bin.
- [ ] [localfs.rs:455](../crates/core/src/localfs.rs#L455) — There is no trash folder for this user.
- [ ] [localfs.rs:484](../crates/core/src/localfs.rs#L484) — [Trash Info]\\nPath={0}\\nDeletionDate={1}\\n

#### crates/core/src/localmon.rs
- [ ] [localmon.rs:220](../crates/core/src/localmon.rs#L220) — GPU {0}

#### crates/core/src/localmon_win.rs
- [ ] [localmon_win.rs:83](../crates/core/src/localmon_win.rs#L83) — \Processor(*)\% Processor Time
- [ ] [localmon_win.rs:84](../crates/core/src/localmon_win.rs#L84) — \Processor Information(_Total)\Processor Frequency
- [ ] [localmon_win.rs:85](../crates/core/src/localmon_win.rs#L85) — \PhysicalDisk(*)\% Disk Time
- [ ] [localmon_win.rs:86](../crates/core/src/localmon_win.rs#L86) — \PhysicalDisk(*)\Disk Read Bytes/sec
- [ ] [localmon_win.rs:87](../crates/core/src/localmon_win.rs#L87) — \PhysicalDisk(*)\Disk Write Bytes/sec
- [ ] [localmon_win.rs:88](../crates/core/src/localmon_win.rs#L88) — \PhysicalDisk(*)\Disk Reads/sec
- [ ] [localmon_win.rs:89](../crates/core/src/localmon_win.rs#L89) — \PhysicalDisk(*)\Disk Writes/sec
- [ ] [localmon_win.rs:90](../crates/core/src/localmon_win.rs#L90) — \PhysicalDisk(*)\Avg. Disk sec/Read
- [ ] [localmon_win.rs:91](../crates/core/src/localmon_win.rs#L91) — \PhysicalDisk(*)\Avg. Disk sec/Write
- [ ] [localmon_win.rs:92](../crates/core/src/localmon_win.rs#L92) — \PhysicalDisk(*)\Current Disk Queue Length
- [ ] [localmon_win.rs:93](../crates/core/src/localmon_win.rs#L93) — \Network Interface(*)\Bytes Received/sec
- [ ] [localmon_win.rs:94](../crates/core/src/localmon_win.rs#L94) — \Network Interface(*)\Bytes Sent/sec
- [ ] [localmon_win.rs:95](../crates/core/src/localmon_win.rs#L95) — \Network Interface(*)\Current Bandwidth
- [ ] [localmon_win.rs:96](../crates/core/src/localmon_win.rs#L96) — \GPU Engine(*)\Utilization Percentage
- [ ] [localmon_win.rs:97](../crates/core/src/localmon_win.rs#L97) — \GPU Adapter Memory(*)\Dedicated Usage
- [ ] [localmon_win.rs:98](../crates/core/src/localmon_win.rs#L98) — \GPU Process Memory(*)\Dedicated Usage
- [ ] [localmon_win.rs:99](../crates/core/src/localmon_win.rs#L99) — \Thermal Zone Information(*)\Temperature
- [ ] [localmon_win.rs:100](../crates/core/src/localmon_win.rs#L100) — \Process(*)\% Processor Time
- [ ] [localmon_win.rs:101](../crates/core/src/localmon_win.rs#L101) — \Process(*)\ID Process
- [ ] [localmon_win.rs:102](../crates/core/src/localmon_win.rs#L102) — \Process(*)\Working Set - Private
- [ ] [localmon_win.rs:376](../crates/core/src/localmon_win.rs#L376) — HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion

#### crates/core/src/localshell.rs
- [ ] [localshell.rs:67](../crates/core/src/localshell.rs#L67) — C:\Program Files
- [ ] [localshell.rs:74](../crates/core/src/localshell.rs#L74) — Windows PowerShell
- [ ] [localshell.rs:85](../crates/core/src/localshell.rs#L85) — PowerShell 7
- [ ] [localshell.rs:89](../crates/core/src/localshell.rs#L89) — Command Prompt
- [ ] [localshell.rs:113](../crates/core/src/localshell.rs#L113) — Git Bash
- [ ] [localshell.rs:240](../crates/core/src/localshell.rs#L240) — Batch files (.bat) run only on Windows.
- [ ] [localshell.rs:242](../crates/core/src/localshell.rs#L242) — cmd.exe was not found.
- [ ] [localshell.rs:248](../crates/core/src/localshell.rs#L248) — PowerShell was not found.
- [ ] [localshell.rs:262](../crates/core/src/localshell.rs#L262) — Shell scripts (.sh) need Git Bash on Windows (WSL scripts: open a WSL terminal and run the file there).
- [ ] [localshell.rs:271](../crates/core/src/localshell.rs#L271) — No shell was found.
- [ ] [localshell.rs:275](../crates/core/src/localshell.rs#L275) — Files of type “.{0}” cannot be run.

#### crates/core/src/logging.rs
- [ ] [logging.rs:53](../crates/core/src/logging.rs#L53) — {0} [{1}] {2}\\n

#### crates/core/src/monitor.rs
- [ ] [monitor.rs:206](../crates/core/src/monitor.rs#L206) — cpu MHz
- [ ] [monitor.rs:252](../crates/core/src/monitor.rs#L252) — model name

#### crates/core/src/paths.rs
- [ ] [paths.rs:20](../crates/core/src/paths.rs#L20) — The data folder is not writable: {0}\\nMove the program to a folder where you have write access (not Program Files), or set the data folder with D256SHELL_DATA_DIR.\\nDetails: {1}

#### crates/core/src/prompt.rs
- [ ] [prompt.rs:21](../crates/core/src/prompt.rs#L21) — new password
- [ ] [prompt.rs:36](../crates/core/src/prompt.rs#L36) — 's password
- [ ] [prompt.rs:44](../crates/core/src/prompt.rs#L44) — password for 
- [ ] [prompt.rs:46](../crates/core/src/prompt.rs#L46) —  password

#### crates/core/src/service.rs
- [ ] [service.rs:204](../crates/core/src/service.rs#L204) — ssh.exe not found. Install the Windows OpenSSH client or set the path in Settings (or put a portable OpenSSH in the data folder\OpenSSH).
- [ ] [service.rs:206](../crates/core/src/service.rs#L206) — ssh not found. Install the OpenSSH client (Ubuntu: sudo apt install openssh-client; Arch: sudo pacman -S openssh) or set the path in Settings.
- [ ] [service.rs:394](../crates/core/src/service.rs#L394) — This is not a private key file: it is too large.
- [ ] [service.rs:398](../crates/core/src/service.rs#L398) — Could not read the key: {0}
- [ ] [service.rs:493](../crates/core/src/service.rs#L493) — {0} (copy)

#### crates/core/src/service/folders.rs
- [ ] [folders.rs:70](../crates/core/src/service/folders.rs#L70) — The folder needs a name.
- [ ] [folders.rs:73](../crates/core/src/service/folders.rs#L73) — The folder name is too long.
- [ ] [folders.rs:228](../crates/core/src/service/folders.rs#L228) — Unknown item.
- [ ] [folders.rs:265](../crates/core/src/service/folders.rs#L265) — The folder was not found.
- [ ] [folders.rs:267](../crates/core/src/service/folders.rs#L267) — The folders are nested too deep.
- [ ] [folders.rs:268](../crates/core/src/service/folders.rs#L268) — There are too many folders or items in folders.

#### crates/core/src/service/local.rs
- [ ] [local.rs:41](../crates/core/src/service/local.rs#L41) — A script file name must end with .bat, .cmd, .ps1 or .sh.
- [ ] [local.rs:48](../crates/core/src/service/local.rs#L48) — {0}: {1}
- [ ] [local.rs:88](../crates/core/src/service/local.rs#L88) — The start folder does not exist: {0}
- [ ] [local.rs:108](../crates/core/src/service/local.rs#L108) — Missing parameter profile_id
- [ ] [local.rs:114](../crates/core/src/service/local.rs#L114) — The shell was not found on this computer.
- [ ] [local.rs:135](../crates/core/src/service/local.rs#L135) — The script is not in the list.
- [ ] [local.rs:139](../crates/core/src/service/local.rs#L139) — Unknown script.
- [ ] [local.rs:186](../crates/core/src/service/local.rs#L186) — {0} ({1})
- [ ] [local.rs:239](../crates/core/src/service/local.rs#L239) — The script was not found.
- [ ] [local.rs:243](../crates/core/src/service/local.rs#L243) — The file is too large for the editor.
- [ ] [local.rs:249](../crates/core/src/service/local.rs#L249) — Could not read the file
- [ ] [local.rs:293](../crates/core/src/service/local.rs#L293) — Missing parameter text
- [ ] [local.rs:329](../crates/core/src/service/local.rs#L329) — Could not write the file
- [ ] [local.rs:417](../crates/core/src/service/local.rs#L417) — Choose an existing .bat, .cmd, .ps1 or .sh file.
- [ ] [local.rs:444](../crates/core/src/service/local.rs#L444) — Could not prepare the script
- [ ] [local.rs:459](../crates/core/src/service/local.rs#L459) — The script file was not found.
- [ ] [local.rs:585](../crates/core/src/service/local.rs#L585) — Nothing to pack.
- [ ] [local.rs:636](../crates/core/src/service/local.rs#L636) — The note was not found.
- [ ] [local.rs:654](../crates/core/src/service/local.rs#L654) — The note title is too long.
- [ ] [local.rs:657](../crates/core/src/service/local.rs#L657) — The note is too large.
- [ ] [local.rs:710](../crates/core/src/service/local.rs#L710) — Choose a png, svg, jpg, webp, ico or gif image.
- [ ] [local.rs:713](../crates/core/src/service/local.rs#L713) — Could not read the image
- [ ] [local.rs:717](../crates/core/src/service/local.rs#L717) — The image is too large (limit 1 MB).
- [ ] [local.rs:724](../crates/core/src/service/local.rs#L724) — Could not create the icons folder
- [ ] [local.rs:725](../crates/core/src/service/local.rs#L725) — Could not save the icon
- [ ] [local.rs:736](../crates/core/src/service/local.rs#L736) — Invalid icon.
- [ ] [local.rs:739](../crates/core/src/service/local.rs#L739) — Could not read the icon
- [ ] [local.rs:756](../crates/core/src/service/local.rs#L756) — Could not save the settings

#### crates/core/src/settings.rs
- [ ] [settings.rs:103](../crates/core/src/settings.rs#L103) — 'Cascadia Mono', Consolas, 'Courier New', monospace

#### crates/core/src/sftp/conn.rs
- [ ] [conn.rs:194](../crates/core/src/sftp/conn.rs#L194) — host certificates are not supported
- [ ] [conn.rs:199](../crates/core/src/sftp/conn.rs#L199) — cannot encode host key
- [ ] [conn.rs:219](../crates/core/src/sftp/conn.rs#L219) — known_hosts: {0}
- [ ] [conn.rs:248](../crates/core/src/sftp/conn.rs#L248) — could not write known_hosts: {0}
- [ ] [conn.rs:371](../crates/core/src/sftp/conn.rs#L371) — the server rejected the sftp subsystem request
- [ ] [conn.rs:375](../crates/core/src/sftp/conn.rs#L375) — the server closed the channel
- [ ] [conn.rs:376](../crates/core/src/sftp/conn.rs#L376) — no reply to the sftp subsystem request
- [ ] [conn.rs:584](../crates/core/src/sftp/conn.rs#L584) — “{0}” is not a valid number.
- [ ] [conn.rs:599](../crates/core/src/sftp/conn.rs#L599) — This server has no {0} “{1}”. Type another name or a number.
- [ ] [conn.rs:793](../crates/core/src/sftp/conn.rs#L793) — too many authentication requests
- [ ] [conn.rs:815](../crates/core/src/sftp/conn.rs#L815) — stored in the vault

#### crates/core/src/sftp/edit.rs
- [ ] [edit.rs:204](../crates/core/src/sftp/edit.rs#L204) — Read: {0}

#### crates/core/src/sftp/ops.rs
- [ ] [ops.rs:154](../crates/core/src/sftp/ops.rs#L154) — {0} (copy){1}
- [ ] [ops.rs:425](../crates/core/src/sftp/ops.rs#L425) — The server does not tell the current owner of {0}: give both a user and a group.

#### crates/core/src/sftp/xfer.rs
- [ ] [xfer.rs:68](../crates/core/src/sftp/xfer.rs#L68) — {0}: {1}
- [ ] [xfer.rs:135](../crates/core/src/sftp/xfer.rs#L135) — {0} ({1})
- [ ] [xfer.rs:254](../crates/core/src/sftp/xfer.rs#L254) — The symbolic link points to nothing.
- [ ] [xfer.rs:286](../crates/core/src/sftp/xfer.rs#L286) — The target is not a regular file (a folder or a special file): the write was cancelled.
- [ ] [xfer.rs:315](../crates/core/src/sftp/xfer.rs#L315) — The file size after writing did not match; the file on the server may be damaged, save again.
- [ ] [xfer.rs:354](../crates/core/src/sftp/xfer.rs#L354) —  The original was saved as “{0}”.
- [ ] [xfer.rs:394](../crates/core/src/sftp/xfer.rs#L394) — Size on the server ({0}) did not match the local one ({1}): the transfer was cancelled, the original is untouched.
- [ ] [xfer.rs:447](../crates/core/src/sftp/xfer.rs#L447) — Invalid name: {0}
- [ ] [xfer.rs:468](../crates/core/src/sftp/xfer.rs#L468) — {0}: not a regular file.
- [ ] [xfer.rs:536](../crates/core/src/sftp/xfer.rs#L536) — {0}: link loop
- [ ] [xfer.rs:552](../crates/core/src/sftp/xfer.rs#L552) — “{0}” on the server is not a folder.
- [ ] [xfer.rs:572](../crates/core/src/sftp/xfer.rs#L572) — {0}: unavailable
- [ ] [xfer.rs:577](../crates/core/src/sftp/xfer.rs#L577) — {0}: invalid name for a server
- [ ] [xfer.rs:613](../crates/core/src/sftp/xfer.rs#L613) — Name “{0}” cannot be used as a file name on Windows.
- [ ] [xfer.rs:627](../crates/core/src/sftp/xfer.rs#L627) — “{0}” is not a regular file.
- [ ] [xfer.rs:644](../crates/core/src/sftp/xfer.rs#L644) — File size ({0}) did not match the server one ({1}): the file was not saved.
- [ ] [xfer.rs:731](../crates/core/src/sftp/xfer.rs#L731) — {0}: invalid name on Windows
- [ ] [xfer.rs:744](../crates/core/src/sftp/xfer.rs#L744) — {0}/{1}: non-UTF-8 name
- [ ] [xfer.rs:754](../crates/core/src/sftp/xfer.rs#L754) — {0}: a link to a folder (not followed)
- [ ] [xfer.rs:759](../crates/core/src/sftp/xfer.rs#L759) — {0}: broken link
- [ ] [xfer.rs:764](../crates/core/src/sftp/xfer.rs#L764) — {0}: special file

#### crates/core/src/terminal/args.rs
- [ ] [args.rs:35](../crates/core/src/terminal/args.rs#L35) — The path to known_hosts contains invalid characters.
- [ ] [args.rs:71](../crates/core/src/terminal/args.rs#L71) — Unclosed quote in the extra ssh arguments.
- [ ] [args.rs:114](../crates/core/src/terminal/args.rs#L114) — Empty -o option.
- [ ] [args.rs:118](../crates/core/src/terminal/args.rs#L118) — Option “{0}” is forbidden: it weakens the server key check or changes the behaviour of the terminal.
- [ ] [args.rs:132](../crates/core/src/terminal/args.rs#L132) — Invalid characters in the extra ssh arguments.
- [ ] [args.rs:136](../crates/core/src/terminal/args.rs#L136) — Invalid argument “{0}”: only ssh options are allowed (commands and addresses cannot be set).
- [ ] [args.rs:141](../crates/core/src/terminal/args.rs#L141) — A single “-” is not allowed.
- [ ] [args.rs:149](../crates/core/src/terminal/args.rs#L149) — An option must follow -o.
- [ ] [args.rs:162](../crates/core/src/terminal/args.rs#L162) — After -{0} a value is required.
- [ ] [args.rs:174](../crates/core/src/terminal/args.rs#L174) — Option -{0} is not supported in extra arguments (the terminal allows -o, -L, -R, -D, -J, -i, -c, -m and -4 -6 -A -a -C -g -K -k -q -v -X -x -Y).

#### crates/core/src/terminal/context.rs
- [ ] [context.rs:226](../crates/core/src/terminal/context.rs#L226) —  (deleted)

#### crates/core/src/terminal/expect.rs
- [ ] [expect.rs:60](../crates/core/src/terminal/expect.rs#L60) — new password
- [ ] [expect.rs:85](../crates/core/src/terminal/expect.rs#L85) — 's password:

#### crates/core/src/terminal/session.rs
- [ ] [session.rs:73](../crates/core/src/terminal/session.rs#L73) — could not create the pseudo-terminal: {0}
- [ ] [session.rs:88](../crates/core/src/terminal/session.rs#L88) — could not start {0}: {1}
- [ ] [session.rs:95](../crates/core/src/terminal/session.rs#L95) — PTY: {0}
- [ ] [session.rs:211](../crates/core/src/terminal/session.rs#L211) — session closed
- [ ] [session.rs:303](../crates/core/src/terminal/session.rs#L303) — echo hello; exit 3
- [ ] [session.rs:311](../crates/core/src/terminal/session.rs#L311) — read x; echo got:$x
- [ ] [session.rs:324](../crates/core/src/terminal/session.rs#L324) — sleep 0.5; stty size
- [ ] [session.rs:336](../crates/core/src/terminal/session.rs#L336) — sleep 60
- [ ] [session.rs:347](../crates/core/src/terminal/session.rs#L347) — process {0} survived close()
- [ ] [session.rs:352](../crates/core/src/terminal/session.rs#L352) — printf 'ключ-✓-🙂\\\n'
- [ ] [session.rs:360](../crates/core/src/terminal/session.rs#L360) — head -c 20000000 /dev/zero | tr '\0' 'a'
- [ ] [session.rs:369](../crates/core/src/terminal/session.rs#L369) — too slow
- [ ] [session.rs:380](../crates/core/src/terminal/session.rs#L380) — stty -echo; printf "user@h's password: "; read -r a; echo "first:$a"; printf "user@h's password: "; read -t 1 b; echo "second:[$b]"
- [ ] [session.rs:393](../crates/core/src/terminal/session.rs#L393) — typed again at the second prompt: {0}
- [ ] [session.rs:398](../crates/core/src/terminal/session.rs#L398) — typed more than once: {0}
- [ ] [session.rs:408](../crates/core/src/terminal/session.rs#L408) — sleep 0.3; printf "Password: "; sleep 1.5; echo done

#### crates/core/src/terminal/ssh.rs
- [ ] [ssh.rs:79](../crates/core/src/terminal/ssh.rs#L79) — could not start {0}: {1}
- [ ] [ssh.rs:86](../crates/core/src/terminal/ssh.rs#L86) — could not determine the ssh version: {0}

#### crates/core/src/transfers.rs
- [ ] [transfers.rs:95](../crates/core/src/transfers.rs#L95) — {0} plus {1}

#### crates/core/src/vault.rs
- [ ] [vault.rs:235](../crates/core/src/vault.rs#L235) — RNG: {0}
- [ ] [vault.rs:245](../crates/core/src/vault.rs#L245) — KDF params: {0}
- [ ] [vault.rs:249](../crates/core/src/vault.rs#L249) — KDF: {0}
- [ ] [vault.rs:282](../crates/core/src/vault.rs#L282) — simulated crash after tmp written
- [ ] [vault.rs:288](../crates/core/src/vault.rs#L288) — simulated crash after backup rename
- [ ] [vault.rs:302](../crates/core/src/vault.rs#L302) — the file already exists
- [ ] [vault.rs:356](../crates/core/src/vault.rs#L356) — invalid header
- [ ] [vault.rs:361](../crates/core/src/vault.rs#L361) — 4 bytes
- [ ] [vault.rs:373](../crates/core/src/vault.rs#L373) — invalid KDF parameters
- [ ] [vault.rs:392](../crates/core/src/vault.rs#L392) — content: {0}

#### crates/devbridge/src/main.rs
- [ ] [main.rs:13](../crates/devbridge/src/main.rs#L13) — HTTP/1.1 {0}\r\\nContent-Type: {1}\r\\nContent-Length: {2}\r\\nCache-Control: no-store\r\\nConnection: close\r\\n\r\\n
- [ ] [main.rs:22](../crates/devbridge/src/main.rs#L22) — text/html; charset=utf-8
- [ ] [main.rs:23](../crates/devbridge/src/main.rs#L23) — text/javascript; charset=utf-8
- [ ] [main.rs:24](../crates/devbridge/src/main.rs#L24) — text/css; charset=utf-8
- [ ] [main.rs:53](../crates/devbridge/src/main.rs#L53) — 413 Payload Too Large
- [ ] [main.rs:53](../crates/devbridge/src/main.rs#L53) — too large
- [ ] [main.rs:97](../crates/devbridge/src/main.rs#L97) — 404 Not Found
- [ ] [main.rs:97](../crates/devbridge/src/main.rs#L97) — not found
- [ ] [main.rs:108](../crates/devbridge/src/main.rs#L108) — devbridge requires D256SHELL_DATA_DIR (it must never touch a real data folder)
- [ ] [main.rs:118](../crates/devbridge/src/main.rs#L118) — devbridge listening on http://127.0.0.1:{0}

#### src-tauri/src/main.rs
- [ ] [main.rs:81](../src-tauri/src/main.rs#L81) — Invalid path for dragging.
- [ ] [main.rs:86](../src-tauri/src/main.rs#L86) — Nothing to drag.
- [ ] [main.rs:117](../src-tauri/src/main.rs#L117) — Could not start the drag: {0}
- [ ] [main.rs:133](../src-tauri/src/main.rs#L133) — d256 Shell
- [ ] [main.rs:177](../src-tauri/src/main.rs#L177) — error while running d256 Shell

### Б.3 Что в разбор не выведено (и почему)

- 769 однословных литералов без пробелов (имена полей JSON, коды ошибок вроде `connection_lost`, имена методов RPC, пути, расширения) — это не тексты для людей; коды ошибок перечислены в §3 и §13.1.
- 4 литерала в вызовах журнала (в журнал пишутся по-английски, не переводятся).

### Б.4 Ключи каталога без литерала в Rust и без дословного вхождения в TS (собираются в UI из частей)

- \n… plus {0}
- Colour scheme
- Found: {0}\n{1}\nAuto password: {2}
- It is saved as a file in the data folder (data/scripts).
- Moved to the trash: {0}.\n\n{1}
- Permanently deleted on the server: {0}.\n\n{1}
- Remembered: SSH sessions and SFTP managers (the folder and the open files), notes and scripts. A server is connected to when you open its tab, not all at once. Local terminals and script runs are neve
- Server monitor
- The data folder is not writable: {0}\nMove the program to a folder where you have write access (not Program Files), or set the data folder with D256SHELL_DATA_DIR.\nDetails: {1}
- {0}\n\nDownload “{1}”?
- “{0}” will be deleted from the data folder.


## Принятые решения после приёмки Этапа 3 (пользователь)

- **Светлая тема: ошибки старой версии исправляются, а не копируются.** (1) Фон поля ввода в фокусе в старом CSS был жёстко `#1f1f1f` и на светлой теме становился почти чёрным; так же жёстко были заданы тёмные оттенки hover/active кнопок и полей. В Rust для тёмных тем остаются те же значения, для светлых оттенки считаются из темы (`field_focus` = фон страницы, `button_hover/active`, `field_hover` — смесь с цветом текста, подчёркивание `rgba(0,0,0,.45)`). (2) Текст в окне правки вставки (C22) в старом CSS был принудительно `#e6e6e6` и не читался на светлой теме; в Rust цвет `paste_fg` = обычный цвет текста темы (для тёмных `#e6e6e6`, как было). Покрыто тестом `light_theme_has_no_dark_leftovers`; эталонные снимки светлой темы по этим состояниям отличаются от старых намеренно.
- **egui умеет** межбуквенный интервал, тени, анимации и перенос тулбара — реализованы (см. DESIGN.md, «Исправление после приёмки Этапа 3»).
- **Шрифты:** `default_fonts` egui выключены; эмодзи — вшитый Noto Emoji (OFL); Ubuntu-font-1.0 убрана из `deny.toml`.
- **accesskit** — только для Windows (`[target.'cfg(windows)'.dependencies]`), на Linux его нет.
- **i18n до Этапа 6:** модуль `d256_core::i18n`, смена языка на лету; существующие надписи переведены через `t()`.
- **ropey 1.x** — подтверждено.

- **План Этапа 10 (дополнение):** подгрузка системных CJK-шрифтов (ja/zh) — на Windows (Yu Gothic / Microsoft YaHei) и на Linux (fontconfig, Noto CJK); не вшиваются.

## Решения после приёмки Этапа 5 (в): архитектура подключения и настроек (пользователь)
Подробности — DESIGN.md «Изменение архитектуры подключения»; формат — DATA_FORMATS.md §2a.
- **Движок по компонентам** (терминал / SFTP / монитор): Auto / System OpenSSH / Built-in (russh); уровни глобально → папка → хост. **Пересматривает** решения Этапа 1: п.1 («ssh path и проверка версии OpenSSH убираются», «askpass/expect убираются») — возвращаются как часть движка OpenSSH (`ssh_path`, проверка версии ≥ 8.4, askpass-мост); п.2 (`ssh_path`, `auto_password` «скрыты») — `ssh_path` снова в интерфейсе; «`-J` только терминал» — теперь для всех компонентов, где движок умеет.
- SFTP через OpenSSH: `ssh -s sftp` на пайпах + `russh-sftp`; монитор через OpenSSH: один долгоживущий ssh с циклом на сервере (**отличие от старой версии**, где команд на сервере не запускалось; Built-in = паритет).
- Auto: OpenSSH при успешной проверке, иначе Built-in; при 2FA SFTP и монитор по умолчанию Built-in. ControlMaster на Linux (сокет в `data/cm/`), на Windows его нет (описано в настройках).
- Один `data\known_hosts`, одинаковые диалоги (preflight ключей + askpass-мост); вкладка показывает движки.
- Реестр настроек как данные, экран настроек из реестра, слои default→global→folder→host, live-apply, валидация, `schema_version` + миграции, импорт/экспорт. Новые ключи только в `settings.v2.json` (старая версия теряет неизвестные ключи `settings.json` при записи — проверено). Новая кастомизация — Этап 12 (2.1), сейчас только архитектура и перенос существующих настроек.
- Обновлённый план этапов — DESIGN.md §3 этого раздела: 5(г) args/-J/-L/-R/-D, 5(д) OpenSSH-движок терминала, 5(е) дублирование/clone_mode, 5(ж) ядро реестра, далее 6–11, 12 = 2.1.
