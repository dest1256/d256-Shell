# DATA_FORMATS.md — форматы файлов `data\`, возможности редактора и терминала (Этап 1)

Источник: [paths.rs](../crates/core/src/paths.rs), [vault.rs](../crates/core/src/vault.rs), [settings.rs](../crates/core/src/settings.rs), [known_hosts.rs](../crates/core/src/known_hosts.rs), [logging.rs](../crates/core/src/logging.rs), [terminal.ts](../ui/src/terminal.ts), [editor.ts](../ui/src/editor.ts).
**Важно:** раскладка из REWRITE_TO_RUST.md (`data\keys\<host>`, файл hosts) в реальном проекте не существует. Ключи лежат внутри `vault.bin`.

## 1. Расположение папки данных
1. `D256SHELL_DATA_DIR` (если задана);
2. иначе `data` рядом с exe (портативный режим);
3. Linux, установка из пакета: `$XDG_DATA_HOME/d256shell` или `~/.local/share/d256shell`; `data` рядом с бинарником используется только если существует (tar.gz кладёт такую папку).

| Путь | Что | Постоянный? |
|---|---|---|
| `vault.bin` | шифрованное хранилище | да |
| `vault.bin.bak` / `vault.bin.tmp` / `vault.bin.corrupt` | резерв, временный, битый (после восстановления) | служебные |
| `settings.json` | настройки | да |
| `known_hosts` | известные хосты, формат OpenSSH | да |
| `scripts/` | старые файлы скриптов (мигрируют в хранилище) | устар. |
| `icons/` | импортированные значки | да |
| `staging/` | временное: копии для drag-out, `arch-<id>/`, `keys-<terminal id>/key` (права 600) — очищается при старте и выходе | нет |
| `logs/d256shell.log` (+ `.1`…`.3`) | журнал | да |
| `webview/` | профиль WebView2/WebKit | не нужен в Rust-версии |
| `OpenSSH/` | необязательное место поиска `ssh.exe` | не нужен |
Дополнительно (вне `data\`): `localStorage` WebView с префиксом `d256shell.` — **решение пользователя: старые значения не переносятся, в Rust-версии свой файл `data/ui.json` (см. §9)**.

## 2. `settings.json`
UTF-8 JSON, один объект. Неизвестные поля допускаются и сохраняются? (в старом коде — игнорируются), битый JSON → значения по умолчанию, запись атомарная (tmp + rename). Поля (по умолчанию → ограничения):

| Поле | По умолчанию | Допустимо |
|---|---|---|
| ssh_path | `""` | путь |
| auto_password | `"auto"` | auto / askpass / expect / off |
| font_family | CSS-стек терминала | строка |
| font_size | 14 | 6–48 |
| scheme | `"campbell"` | id схемы |
| cursor_style | `"bar"` | bar / block / underline |
| scrollback | 10000 | 100–1 000 000 |
| right_click | `"copy-paste"` | menu / copy-paste |
| wheel_mode | `"arrows"` | arrows / mouse |
| paste_warn_lines | 2 | число |
| paste_warn_bytes | 5120 | число |
| parallel_transfers | 2 | 1–8 |
| keep_mtime | true | bool |
| drag_out_limit_mb | 200 | 1–4096 |
| editor_limit_mb | 5 | 1–100 |
| auto_lock_minutes | 0 | 0–1440 |
| clone_mode | `"ask"` | ask / auto / view |
| monitor_enabled | true | bool |
| monitor_interval_ms | 2000 | 100–60000 (старое `monitor_interval_sec` мигрирует) |
| language | `"auto"` | auto / en / ru / es / de / fr / pt-BR / zh-CN / ja |
| shell_profiles | [] | ≤100 × `{id, name, program, args[], cwd}` |
| startup_profile | `"home"` | id профиля |
| script_links | [] | пути внешних скриптов |
| script_names | {} | путь → отображаемое имя |
| icons | {} | `"kind:id"` → имя значка |
| tabs_position | `"top"` | top / left |
| check_updates | true | bool |
| monitor_cols | {} | цель → список индикаторов |
| monitor_col_target | `"auto"` | строка |
| confirm_restart | true | bool |
| sftp_log / sftp_trees / sftp_keys | true | bool |
| app_theme | `"dark"` | id темы |
| app_theme_auto / app_theme_match | false | bool |
| restore_tabs / restore_scripts | false | bool |
| saved_tabs | [] | ≤100 объектов `SavedTab` |
| compress_uploads | true | bool |

## 3. `vault.bin`
Бинарный формат ([vault.rs](../crates/core/src/vault.rs)):
```
offset 0  : "SHPV"            (4 байта, magic)
4         : version = 1       (1 байт)
5         : m_cost KiB        (u32 LE)   по умолчанию 65536 (64 MiB)
9         : t_cost            (u32 LE)   по умолчанию 3
13        : p_cost            (u32 LE)   по умолчанию 1
17        : salt              (16 байт)
33        : nonce             (24 байта, XChaCha20)
57        : ciphertext + tag  (tag 16 байт Poly1305)
```
- KDF: Argon2id (ключ 32 байта). Лимиты чтения: m ≤ 1 GiB, t ≤ 20, p ≤ 16.
- AEAD: XChaCha20-Poly1305; AAD = весь заголовок (байты 0..57); nonce новый при каждой записи.
- Запись: `vault.bin.tmp` → fsync → текущий переименовывается в `vault.bin.bak` → tmp → `vault.bin`. Восстановление: проверка `.bak`, битый файл сохраняется как `vault.bin.corrupt`.
- Мастер-пароль ≥ 8 символов; zeroize ключа и открытого текста.

Открытый текст — JSON `VaultData`:
```json
{
 "servers":[{"id","name","host","port","username","password","kind":"ssh|sftp (опущено, если ssh)",
             "initial_dir","ssh_extra_args","key_path","key_passphrase","key_data","created","updated"}],
 "notes":[{"id","title","text","created","updated"}],
 "scripts":[{"name","data":"base64","created","updated"}],
 "folders":[{"id","name","parent":"id?"}],
 "placement":{"server:<id>|profile:<id>|script:<id>|note:<id>":"<folder id>"}
}
```
Новые поля — `serde(default)` и не пишутся, если пусты (совместимость вперёд/назад).

## 4. `known_hosts`
Формат OpenSSH: комментарии, списки хостов через запятую, `[host]:port`, хешированные `|1|salt|hash`, маркеры `@revoked`, `@cert-authority`, шаблоны `*`/`?`, отрицание `!`. Запись не трогает чужие строки; атомарно (tmp + rename). Замена изменившегося ключа — только после двойного подтверждения.

## 5. Журнал `logs/d256shell.log`
Строки `"<unix secs> [INFO|ERROR] message"`, ротация при 1 000 000 байт: `.log` → `.1` → `.2` → `.3`. Пароли и ключи не пишутся.

## 6. Возможности терминала (xterm.js 6) — что должно быть в `alacritty_terminal`-версии
| Возможность | Значение в старом коде |
|---|---|
| Библиотека | `@xterm/xterm` 6 + аддоны fit, search, serialize, unicode11, web-links, webgl (с откатом на DOM) |
| Опции | `allowProposedApi`, `fontFamily`, `fontSize`, `cursorStyle` (bar/block/underline), `cursorBlink:true`, `scrollback`, `theme` (28 схем), `macOptionIsMeta:true`, `convertEol:false` |
| Юникод | версия 11 (`activeVersion '11'`) |
| Ссылки | web-links, открытие во внешнем браузере |
| Поиск | панель: Enter — дальше, Shift+Enter — назад, Esc — закрыть, инкрементальный |
| Копирование | Ctrl+Shift+C; режим `right_click` copy-paste (ПКМ: есть выделение → копировать, иначе вставить) или меню |
| Копирование при выделении | **нет** (в `terminal.ts` нет ни `onSelectionChange`, ни `copyOnSelect`; `getSelection` вызывается только из обработчиков Ctrl+Shift+C и ПКМ — строки 211, 488) |
| Вставка | Ctrl+Shift+V, bracketed paste (`term.paste`), подтверждение при ≥ `paste_warn_lines` строк или > `paste_warn_bytes` (редактируемый диалог, Ctrl+Enter) |
| Масштаб | Ctrl+колесо, Ctrl+`=`/`+`, Ctrl+`-`, Ctrl+`0` (14); 6–48, сохраняется |
| Колесо в alt-screen | при `wheel_mode=arrows` — стрелки вместо мыши |
| Прокрутка | `scrollback` 100–1 000 000 |
| Serialize | предварительное заполнение истории при дублировании терминала |
| Ввод | очередь, сохраняющая порядок; `typeLine`; отслеживание venv/conda для дублирования |
| Закрытие | сообщения «[Session ended, code {0}. Enter reconnects, Esc closes the tab]» |

## 7. Возможности редактора (CodeMirror 6)
Расширения: номера строк, подсветка активной строки и номера, `drawSelection`, история, `indentOnInput`, `bracketMatching`, `highlightSelectionMatches`, `search({top:true})`, перенос строк (переключатель), клавиши: `Mod-s` сохранить, `Mod-h` поиск/замена, `Mod-g` перейти к строке, `indentWithTab`, `searchKeymap`, `historyKeymap`, `defaultKeymap`; режим сравнения `MergeView` при конфликте.
Языки: dockerfile, nginx, shell-семейство, js/ts/jsx/tsx, json/jsonc, yaml, toml, xml/svg/plist/xsl, html/htm/vue, css/scss, py, php, sql, md, properties-подобные (conf cfg ini properties env service socket timer mount target desktop rules).
Тема цветов — из схемы терминала (см. DESIGN.md §3). Размер шрифта и семейство — как у терминала.
Семантика файла: бинарный (NUL) → отказ; BOM; EOL lf/crlf/mixed (в редакторе только `\n`, при сохранении mixed — вопрос); 28 кодировок с определением (пометка «guessed»), строгое круговое правило; лимит `editor_limit_mb`; проверка конфликта (хеш/stat базовой версии); атомарная запись `.name.d256shell-<rand>.part` → замена с откатом через `.bak`; чужой владелец → «Replace / Write in place»; каталог не доступен для записи → «Write in place»; connection_lost → переподключение и один повтор.
Строка состояния: «Line {0}, column {1} · {2}{3} · {4}».

## 8. Что в этих трёх документах не проверено/неточно (честно)
- Раскладка Home-вкладки и экрана «Диспетчер задач» в DESIGN.md §8 описана по структуре кода, пиксельные размеры уточнятся скриншотами Этапа 2.
- Пункт «поведение drag вкладок» выведен чтением кода; на Этапе 2 подтвердить в работающем приложении. («copy-on-select нет» подтверждён grep-ом по `terminal.ts`.)
- Каталоги локализации (7 файлов в `ui/src/locales`) здесь не перепечатаны; в FEATURES.md приведены английские ключи (Приложение А, 829 строк). Тексты ошибок бэкенда (Rust) в Приложение А не вошли — собираются на Этапе 3.

## 9. `data/ui.json` (новый файл Rust-версии; решение пользователя)
Заменяет `localStorage` старой версии. Старые значения **не переносятся**. Формат — JSON, неизвестные поля сохраняются, повреждённый/отсутствующий файл = значения по умолчанию (приложение запускается), запись атомарная (tmp → rename), как у `settings.json`. Поля повторяют ключи старого `pref` (`d256shell.<key>`):

| Поле | Тип | Старый ключ / поведение по умолчанию |
|---|---|---|
| sidebar_width | число px (200–560), по умолчанию 280 | `sidebar-width` |
| sidebar_hidden | bool (только для вкладки Home) | `sidebar-hidden` («1» = скрыт) |
| explorer_width | число px (240–900), по умолчанию 360 | `explorer-width` |
| mon_col | bool | `mon-col` («1» = колонка монитора открыта; по умолчанию закрыта) |
| mon_col_width | число px (260–900), по умолчанию 340 | `mon-col-width` |
| show_hidden | bool, по умолчанию **true** (скрытые файлы показываются) | `show-hidden` («0» = скрывать) |
| sftp_local | строка пути | `sftp-local` — последняя локальная папка SFTP-менеджера |
| folders_open | массив id раскрытых папок | `folders-open` (JSON-массив) |
| update_checked | unix-миллисекунды | `update-checked` — когда последний раз проверяли обновления (не чаще раза в сутки) |
| update_skip | строка версии | `update-skip` — версия, которую пользователь отклонил |
| lang | строка | `lang` — только кэш для синхронного чтения при старте; **источник истины — `language` в `settings.json`** |

## 10. Каталоги переводов (`ui/src/locales/*.ts`) — «те же файлы переводов»
- Файлы: `de, es, fr, ja, pt-BR, ru, zh-CN` (английский — сам ключ; отдельного каталога нет). В каждом **819 строк, 815 записей** (на момент Этапа 1).
- Формат: TypeScript-модуль `const catalog: Record<string,string> = { … }; export default catalog;`, **одна запись на строку**: `  "<ключ>": "<перевод>",` — обе части — валидные JSON-строки (экранирование `\"`, `\\`, `\n`, `\uXXXX`). Первая строка — комментарий `//…`. Поэтому в Rust строка парсится как JSON-пара (`serde_json`, без новых крейтов): отбросить `//`-строки, строки `const`/`export`/`};`, остальные — обернуть в `{…}`.
- Ключ — английский текст; подстановки `{0}`, `{1}`…; ключ с `{n}` работает ещё и как **шаблон** для сообщений, пришедших из ядра (`tm()`: `{n}` → `(.+?)`, флаг `s`, привязка `^…$`).
- Язык: `language` в `settings.json` (`auto` — по языку системы: `pt*`→pt-BR, `zh*`→zh-CN, `ja`, `ru`, `es`, `de`, `fr`, иначе en; неизвестный код → auto). Смена применялась перезагрузкой окна в старой версии; **в Rust-версии — на лету (решение пользователя, принятое отличие)**: все тексты берутся из текущего каталога при каждой отрисовке.
- Копия каталогов кладётся в `rust/assets/locales/` (код только в `./rust/`), `include_str!`; проверка полноты — тест «каждый ключ каталога из Приложений А и Б есть во всех 7 языках» (в старой версии 92 текста бэкенда не имеют перевода в ru — см. Приложение Б FEATURES.md, помечены «[нет в ru]»; это унаследованный пробел, не регрессия).

## 11. «Extra ssh arguments» → russh (решение пользователя)
Поле `extra_args` сервера хранится строкой как раньше (формат vault не меняется). Разбор (токены с кавычками `'…'`/`"…"` без экранирования, как в старом `split_extra`):

| Аргумент | Rust-версия |
|---|---|
| `-p <порт>` | **не принимается** (решение пользователя; порт задаётся в настройках сервера, как в старой версии) → предупреждение, аргумент пропускается |
| `-i <файл>` | ключ для терминала (старая проверка файла: `keyfile::check`) |
| `-J user@host[:port][,…]` | цепочка ProxyJump через промежуточные russh-соединения; **только терминал, SFTP напрямую** (решение пользователя) |
| `-L`, `-R`, `-D` | локальная/удалённая переадресация портов и SOCKS на соединении терминала |
| `-o ServerAliveInterval=N`, `-o ServerAliveCountMax=N` | keepalive соединения терминала (по умолчанию 30 / 4, как раньше) |
| `-o StrictHostKeyChecking=…` | принимается только `yes` (это и так поведение по умолчанию); `no`/`off`/`accept-new`/другое — игнорируется с предупреждением (решение пользователя) |
| всё остальное (`-4 -6 -A -a -C -g -K -k -q -v -X -x -Y -c -m`, прочие `-o`, а также то, что старый код отвергал: `-F -N -T -W -E -S -s -t`, `-o` из чёрного списка) | предупреждение «не поддерживается», аргумент пропускается. Отвергаются как раньше (ошибка, не предупреждение): не-опции (адреса/команды), смешанные связки `-vA`, одиночный `-`, `--`, `-o` без значения, незакрытая кавычка |

Старые правила, сохраняемые как есть: строка не может содержать `\0 \n \r`; не-опции (адреса, команды) отвергаются: «Invalid argument “{0}”: only ssh options are allowed (commands and addresses cannot be set).»; незакрытая кавычка: «Unclosed quote in the extra ssh arguments.»; адрес/пользователь не могут начинаться с `-` или содержать пробелы: «Invalid server address.» / «Invalid user name.».

Из `args.rs` (первоисточник правил, читался целиком): безопасные настройки старого `ssh` всегда ставились **первыми** (`UserKnownHostsFile` = наш `known_hosts`, `GlobalKnownHostsFile=none`, `StrictHostKeyChecking=yes`, `UpdateHostKeys=no`, `NumberOfPasswordPrompts=3`, `ServerAliveInterval=30`, `ServerAliveCountMax=4`; для ключа — `IdentitiesOnly=yes`, `IdentityAgent=none`, `AddKeysToAgent=no`, только выбранный ключ; без ключа — `PubkeyAuthentication=no`, `PreferredAuthentications=keyboard-interactive,password`); агент, `~/.ssh/config` (`-F none`) и системный known_hosts не использовались. В russh-версии эквивалент: никакого агента/конфига, host key только через наш `known_hosts` (тот же формат и те же правила `Match/Unknown/Changed/Revoked`), до 3 запросов пароля на соединение терминала.

## 2a. `settings.v2.json` и устройство настроек (после Этапа 5 (в))
Новый файл рядом с `settings.json` (`data\settings.v2.json`), UTF-8 JSON, запись атомарная (tmp → rename), повреждённый/отсутствующий = значения по умолчанию.
```json
{
  "schema_version": 1,
  "global":  { "engine.terminal": "auto", "engine.sftp": "auto", "engine.monitor": "auto" },
  "folders": { "<folder-id>": { "engine.terminal": "builtin" } },
  "hosts":   { "<host-id>":   { "engine.sftp": "openssh", "font_size": 16 } }
}
```
- Ключи значений: `auto` / `openssh` / `builtin` для `engine.*`; остальные — те же имена и диапазоны, что в §2.
- Слои: default → `global` → цепочка `folders` (ближайшая папка важнее) → `hosts`. Ключ, у которого в реестре нет нужного `scope`, в слое папки/хоста отвергается при чтении (в лог, значение игнорируется).
- Записи удалённых папок/хостов удаляются при сохранении; неизвестные ключи верхнего уровня сохраняются (для откатов между версиями 2.x).
- Секретов в файле нет. Экспорт/импорт настроек — этот же формат (плюс легаси-ключи §2 под `"legacy"`).
- **Старая версия файл не открывает.** `settings.json` старая версия читает с игнорированием неизвестных ключей, но при записи сериализует **только** свою структуру — поэтому новые ключи в `settings.json` не добавляются (см. DESIGN.md «Система настроек»); новая версия пишет `settings.json` через `serde_json::Value`, сохраняя чужие поля.
- Новые поля Legacy-таблицы §2: `ssh_path` (вновь используется: путь к OpenSSH, пусто = автопоиск), `auto_password` (сохраняется как есть).
- `data\cm\` — сокеты ControlMaster (Linux/macOS, права 0700, имена — хэши), не хранит данных; `data\OpenSSH\` — переносимый OpenSSH (как в старой версии).
- `data\known_hosts` — **единый** для обоих движков, формат без изменений (§known_hosts).
