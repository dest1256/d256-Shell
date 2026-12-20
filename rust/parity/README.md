# parity/ — эталон старого интерфейса (Этап 2)

- `reference/dark/`, `reference/light/` — по 132 снимка (1280×800) каждого экрана и состояния старого UI; описания: `reference/manifest-<тема>.md` и `.json`.
- `sheets/` — контактные листы (4×3, 12 снимков с подписями): `dark-01..11.png`, `light-01..11.png`; строятся `make-sheets.sh`.
- `capture/capture.spec.ts` + `capture/determinism.ts` — сценарий Playwright; `run-reference.sh` — запуск в dev-контейнере (старое ядро за devbridge + только тестовые sshd-контейнеры):

  `docker exec devcontainer-dev-1 bash -lc 'cd /workspaces/shellport && bash rust/parity/run-reference.sh both'`

  `KEEP=1` не стирает прежние снимки (часть тестов: `--grep "(B|G)\. "`). После запуска: `bash rust/parity/make-sheets.sh`.

## Эталон = старая версия 1.9.1 (в git не хранится)
**Эталонные PNG (`reference/`, а также `actual/`, `diff/`, `sheets/`) не хранятся в git** (они в `.gitignore`). Пересобрать эталон одной командой, из корня проекта в Git Bash (нужен dev-контейнер старой версии, собранный из `.devcontainer/Dockerfile`, и тестовые sshd; ~8 минут):

`bash rust/parity/rebuild-reference.sh`

Она собирает devbridge старой версии, снимает все кадры обеих тем (`run-reference.sh`) и кадры заголовка. Дальше: `cargo test -p d256-app --test parity --test titlebar_many` (кадры Rust в `actual/`), `bash rust/docker/dev.sh bash parity/compare.sh` (сравнение), `make-sheets.sh` (листы). Без эталона тесты пропускают сравнение с ним, остальное работает.

Весь набор пересъёмлен со старой версии **1.9.1** (2026-12-20): в 1.9.1 изменился заголовок окна (вкладки до 104 px, прокрутка, «+» за полосой). Отдельные кадры заголовка при многих вкладках: `reference/titlebar/<тема>-<ширина>-<N>tabs.png` (N = Home + 3/15/40 вкладок; 1920/1280/800; обе темы), снимает `e2e/tests/titlebar.spec.ts` (`TB_PHASE=ref TB_ASSERT=0`); Rust-версия снимает свои в `actual/titlebar/`, тест `titlebar_many.rs` сверяет края активной вкладки и «+».

## Шрифты
Эталон снят в контейнере с **Noto Sans** (вместо Segoe UI Variable) и **JetBrains Mono** (вместо Cascadia Mono/Consolas) — теми же шрифтами, что запасные в Rust-версии. Шрифты установлены в образе dev-контейнера старой версии (`.devcontainer/Dockerfile`: пакеты `fonts-noto-core fonts-jetbrains-mono fonts-noto-cjk`, CJK — только чтобы ja/zh-CN не были «квадратиками»; `.devcontainer/fonts-local.conf` сопоставляет им имена Windows-шрифтов). Ручной шаг не нужен; `rebuild-reference.sh` останавливается, если Noto Sans в образе нет (без него кадры снимаются на DejaVu и логотип шире на 11 px). Windows-шрифты проверяются вручную на Этапе 10.

## Детерминированность
Зафиксировано: часовой пояс UTC и время браузера (`2026-03-15 10:30 UTC`, `page.clock.setFixedTime`); приглашение на сервере `tester@sshd:~/…$` (`~/.bash_aliases`), `.hushlogin`; `uname` заменён константой; даты файлов на сервере и в локальных папках — `2026-01-15 10:00` (`touch -d` / `utimes`); локальные папки с постоянными путями `/home/dev/refdata/*`; ответы монитора (`monitor_sample`, `local_monitor_sample`) подменены синтетическими значениями (CPU 37 %, память 6/14,9 ГБ, сеть 1,2 МБ/с, uptime 12 д, 4 ядра, `sda`, `eth0`, процессы) через `page.route`, поэтому формы графиков истории зависят от числа тиков.

## Маски при сравнении (то, что зафиксировать нельзя)
- Графики монитора (длина истории зависит от времени съёмки) — маскировать область графиков.
- Локальное дерево/список `/home/dev` (E03–E08, D*: соседние папки, содержимое домашней папки контейнера) — маскировать списки.
- G08 (сервер без SFTP): `Last login … from <IP>` и имя хоста контейнера (у этого sshd нет нашего PS1) — маскировать две строки терминала.
- F07 (Безопасность): путь и версия системного `ssh` контейнера — маскировать блок «SYSTEM SSH».
- D10–D13: время загрузки `bundle-….tar.gz` на сервере (реальное время сервера) — маскировать столбец «Modified» у этого файла.
- Фингерпринты ключей хоста тестовых контейнеров (G01, G09, H01) стабильны, пока контейнеры не пересозданы.
- Тосты живут 8 с (как в старом UI): в B14 и G04 тост виден по существу состояния; в остальных кадрах он дожидается исчезновения.

## Что известно про сам старый UI (не дефекты съёмки)
- В светлой теме сфокусированное поле ввода получает фон `#1f1f1f` (жёстко в `style.css`: `input:focus`) — на снимках чёрные поля. Для Rust-версии решение (повторять 1:1 или поправить — как задокументированное отличие) нужно принять на этапе компонентов.
- В светлой теме окно «вставить несколько строк» (C22) почти нечитаемо (светлый текст на светлом фоне).
- Блок «Terminal colour scheme» в настройках внешнего вида ниже видимой части диалога (F03/F09 показывают заголовок/поиск; список — F12).

## Оговорки
Нативные окна ОС (выбор файлов, drag-out, корзина), реальный GPU, PDH, WebView2 не покрыты (допущено; ручная проверка на Этапе 10). Выбор файлов показан текстовым полем (так ведёт себя старый UI вне Tauri).

## Бенчмарк старого терминала (xterm.js)

`bench/old-yes.spec.ts` + `bench/run-old-bench.sh` (запуск в старом dev-контейнере: `docker exec -u dev devcontainer-dev-1 bash /workspaces/shellport/rust/parity/bench/run-old-bench.sh`): тот же `yes | head -c 50000000` и `cat` файла 50 МБ в старом приложении (Chromium + системный ssh в PTY через devbridge) против `sshd-password`; печатает время и CPU всех процессов контейнера.

## Профиль новой версии

`rust/tools/profile-yes.sh` (образ с perf: `docker build -t d256-rust-dev-perf:local -f rust/docker/Dockerfile.perf rust/docker`; запуск: `D256_IMAGE=d256-rust-dev-perf:local D256_SSH_TESTS=1 D256_DOCKER_EXTRA="--security-opt seccomp=unconfined --cap-add SYS_ADMIN" bash rust/docker/dev.sh bash /work/rust/tools/profile-yes.sh`).
