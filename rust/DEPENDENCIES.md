# DEPENDENCIES.md — зависимости Rust-версии

Статус: **Этап 3** — версии зафиксированы (раздел E) по данным crates.io на 2026-12-19; `Cargo.lock` коммитится. Правила: только crates.io, `Cargo.lock` коммитится, CI — `cargo audit` и `cargo deny check`. Любой крейт, которого нет в разделах A–C, добавляется только после вопроса пользователю.

## A. Крейты из списка REWRITE_TO_RUST.md §2
| Крейт | Зачем | Автор / организация |
|---|---|---|
| eframe (бэкенд glow), egui | окно и интерфейс | Emil Ernerfeldt / emilk (egui) |
| egui_extras (features `svg`, `image`) | значки SVG, таблицы, изображения | то же |
| egui_plot | графики монитора | то же |
| egui_kittest | скриншот-тесты | то же (официальный) |
| tokio | асинхронность | tokio-rs |
| russh (+ `ssh-key` или `russh-keys` — выбрать при Этапе 3 по тому, что реэкспортирует russh) | SSH-клиент | Eugeny |
| russh-sftp | SFTP | AspectUnk / russh |
| alacritty_terminal | VT-парсер, сетка, PTY (`tty`) | Alacritty |
| ropey | буфер редактора | Nathan Vegdahl (cessen) |
| syntect | подсветка | Tristan Hume (trishume) |
| serde, serde_json, toml | конфиги/данные (`toml` — только если понадобится; форматы старой версии — JSON) | dtolnay / toml-rs |
| anyhow, thiserror, tracing, tracing-subscriber | ошибки, журнал | dtolnay / tokio-rs |
| zeroize | зануление секретов | RustCrypto |
| rfd, arboard | системные диалоги, буфер обмена | PolyMeilex / 1Password |

## B. Добавлено решением пользователя (Этап 1)
| Крейт | Зачем | Автор |
|---|---|---|
| ureq (+ rustls) | единственное сетевое исключение: проверка обновлений (HTTPS к api.github.com) | algesten / rustls |
| windows (Windows-only) | OLE drag-out, `IFileOperation` (корзина) — **Этап 10** | Microsoft |
| resvg (через `egui_extras` feature `svg`) | растеризация SVG-значков под DPI | linebender |

## C. Нужны для 1:1 поведения, вне списка ТЗ — **одобрены пользователем (все)**
Это то, что уже использует старое ядро (`crates/core/Cargo.toml`), и без чего vault/known_hosts/кодировки/архивы не прочитать теми же форматами.

| Крейт | Зачем | Автор | Замена без крейта? |
|---|---|---|---|
| argon2 | KDF vault.bin (Argon2id 64 МиБ) | RustCrypto | нет — нужен тот же алгоритм |
| chacha20poly1305 | XChaCha20-Poly1305 vault.bin | RustCrypto | нет |
| sha2, sha1, hmac | отпечатки ключей, хэшированные имена known_hosts (HMAC-SHA1), хэши | RustCrypto | частично приходят транзитивно от russh, но прямое использование нужно явно |
| base64ct | base64 в known_hosts и ключах | RustCrypto | то же |
| getrandom | соль/nonce/id | rust-random | нет |
| flate2, tar | tar.gz при загрузке папки | rust-lang / alexcrichton | нет |
| encoding_rs, chardetng | кодировки редактора (windows-1251, KOI8-R …) и автоопределение | Henri Sivonen (Mozilla) | нет |
| windows-sys (Windows-only) | PDH-счётчики и память локального монитора | Microsoft | можно заменить на `windows` из B, если вы предпочитаете один крейт |
| open (или `webbrowser`) | открытие ссылок терминала в браузере и «показать в папке» | Sebastian Thiel | вручную `ShellExecute`/`xdg-open` — больше unsafe-кода |
| image | загрузка своих значков PNG/JPG/ICO сессий (транзитивно придёт с `egui_extras` feature `image`) | image-rs | — |
| `portable-pty` | **не нужен**, если хватит `alacritty_terminal::tty` для локальных оболочек (ConPTY/pty) | wez | предлагаю не брать |

## D. Решено не брать
`trash` (корзина — через `windows`/`IFileOperation`, решение 8), `tauri`, любые WebView-крейты, `openssl` (только rustls).

## E. Версии (Этап 3)
**В `Cargo.lock` уже сейчас** (Этап 3 использует только UI-стек; остальные крейты добавляются в свои этапы, чтобы не тянуть лишнее):

| Крейт | Версия (Cargo.lock) | Где |
|---|---|---|
| eframe (features: glow, x11, wayland; **без** default_fonts; accesskit — только для Windows, `cfg(windows)`) | 0.38.1 | app |
| egui (без default_fonts) | 0.38.1 | app, theme |
| serde_json (A) | 1.0.157 | core (каталоги i18n) |
| windows-sys (C, только Windows) | 0.101 | core (язык системы `GetUserDefaultLocaleName`), позже PDH |
| Noto Emoji (шрифт, OFL-1.1) | — | assets/fonts, вшит |
| egui_extras (svg) → resvg/usvg | 0.38.1 → resvg 0.50.0 | theme (значки, решение 9) |
| egui_kittest (wgpu, snapshot) → wgpu 30.0.2 | 0.38.1 | app, dev-зависимость (снимки; нужен лишь в тестах) |
| image (транзитивно) | 0.25.10 | — |
| winit (транзитивно) | 0.30.13 | — |

**Версии на момент Этапа 3 для будущих этапов** (`cargo info`, не в lock до своего этапа): egui_plot 0.39.0 (Э9), tokio 1.54.2, russh 0.66.2, russh-sftp 4.0.0 (старое ядро — 3.0, API мог измениться; проверить на Э4/Э7), ssh-key 0.7.0, alacritty_terminal 0.26.0 (Э5), ropey: стабильная 1.x (в crates.io как «последняя» показана 2.0.0-beta.1 — **брать 1.x**, Э8), syntect 5.3.0, serde 1.0.230, serde_json 1.0.157, toml 1.2.3, anyhow 1.0.105, thiserror 2.0.21, tracing 0.1.45, tracing-subscriber 0.3.24, zeroize 1.9.2, rfd 0.18.0, arboard 3.7.0, ureq 3.6.0, argon2 0.6.0, chacha20poly1305 0.11.0, sha2 0.11.3, sha1 0.11.0, hmac 0.13.0, base64ct 1.8.3, getrandom 0.4.4, flate2 1.1.11, tar 0.4.47, encoding_rs 0.8.44, chardetng 1.0.0, open 5.4.5, windows / windows-sys 0.101.0 (Э10).
Замечание: argon2/chacha20poly1305/sha2/hmac новых мажорных версий (0.6/0.11/0.11/0.13) — на Этапе 4 сверить с форматом vault.bin старого ядра (версии старого `Cargo.toml` другие) тестом чтения реального файла.

## F. Инструменты сборки (только в Docker-образе `rust/docker/Dockerfile`)
Rust 1.99.1 (образ `rust:1.99.1-bookworm` по digest), `gcc-mingw-w64-x86-64-posix` + `binutils-mingw-w64` (пакеты Debian), цель `x86_64-pc-windows-gnu`, `cargo-audit` 0.23.0, `cargo-deny` 0.22.3 (`cargo install --locked`), Mesa lavapipe (`mesa-vulkan-drivers`, программный Vulkan для снимков egui_kittest), Xvfb, ImageMagick (`compare` — попиксельное сравнение), шрифты `fonts-noto-core` и `fonts-jetbrains-mono` (только чтобы взять файлы OFL в `rust/assets/fonts/`).


## Правило: игнорирование advisories (решение пользователя после Этапа 3)

- В `.cargo/audit.toml` игнорируются только конкретные RUSTSEC-ID (сейчас RUSTSEC-2026-0370/0371/0372: zbus/zvariant «unmaintained», только в lock-файле, в сборки не входят), никогда крейты целиком.
- Список пересматривается при каждом обновлении зависимостей: проверить `cargo tree -i <крейт>` для обоих таргетов, убрать записи, которые больше не нужны.


## Этап 4: добавленные зависимости

| Крейт | Версия | Где | Зачем |
|---|---|---|---|
| russh (A) | 0.66.2 (старое ядро — 0.65.0; API для подключения/авторизации совместим) | ssh | SSH-клиент |
| tokio (A) | 1.54.2 (rt-multi-thread, net, time, sync, macros, io-util, fs) | ssh | async |
| serde (A) | 1.0.230 | core | настройки, vault |
| argon2 / chacha20poly1305 / sha2 / sha1 / hmac / base64ct / getrandom / zeroize (C, одобрены) | 0.6.0 / 0.11.0 / 0.11.3 / 0.11.0 / 0.13.0 / 1.8.3 / 0.4.4 / 1.9.2 | core | vault.bin (Argon2id + XChaCha20-Poly1305), known_hosts (hashed hosts), очистка секретов |

## Этап 5 (а): добавленные зависимости

| Крейт | Версия | Где | Зачем |
|---|---|---|---|
| alacritty_terminal (A) | 0.26.0 (тянет vte 0.15, regex-automata, parking_lot и др.) | term | эмулятор терминала (сетка, парсер escape-последовательностей, scrollback); PTY/event_loop самого крейта не используются — канал даёт russh |

## Этап 5 (в): добавленные зависимости
- `open` 5.4.5 (раздел C, одобрен) — открытие ссылок терминала в браузере; только http/https, без shell (`crates/app/src/links.rs`). `cargo deny` и `cargo audit` — зелёные.

## Этап 5 (г)–(д)

Новых crates нет. Изменения связей: `d256-ssh` → `zeroize`, `getrandom` (были в workspace, раздел A–C); `d256-app` → `d256-ssh` (обычная зависимость, режим askpass), dev: `hmac`, `sha1`, `zeroize` (TOTP в тесте 2FA). `alacritty_terminal::tty`/`event_loop` теперь используются (раньше — только эмулятор): дочерний `polling`, `libc`, `rustix`/`signal-hook` приходят транзитивно уже существовавшего `alacritty_terminal` (см. `cargo deny` — зелёный).

Доработки (д): `d256-term` → `d256-core` (обычная зависимость, `expect`) и `zeroize`; `d256-ssh` на Windows → `windows-sys` (feature `Win32_Storage_FileSystem`, `GetShortPathNameW`, один `unsafe` с комментарием; `windows-sys` уже в списке). Новых crates нет.

**Этап 5 (е):** `d256-ssh` → `russh-sftp 4.0.0` (из списка A; только чтение `/proc` для дублирования терминала, остальное — Этап 7); `windows-sys` получает features `Win32_NetworkManagement_IpHelper`, `Win32_Networking_WinSock` (`GetExtendedTcpTable`). Остальные crates без изменений.
