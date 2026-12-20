# Rust-переписывание: статус (заморожено)

Дата заморозки: 2026-12-20. Дальнейшая работа идёт над старой версией (Tauri) в основной ветке. Ничего из `rust/`, томов Docker, образов и тестовых контейнеров не удаляется.

## Где остановились
- Этапы 1–5 и 6(а) приняты.
- **6(б) (вкладки, запуск Built-in и OpenSSH, диалоги, Duplicate) сделан, но не принят.**
- Доработки из последнего сообщения пользователя к 6(б) были **уже реализованы в рабочем дереве до команды о заморозке** (отдельно после неё ничего не начиналось). Они не приняты пользователем и не проверены на Windows.
- Описание: `DESIGN.md`, разделы «Этап 6 (а)», «Этап 6 (б)», «Этап 6 (б), доработки после приёмки». План этапов: `DESIGN.md`, раздел 3.

## Открытые доработки 6(б) (из сообщения пользователя) и состояние
| № | Пункт | Состояние в коде |
|---|---|---|
| 1 | CI: пиксели только на Linux/lavapipe, на Windows логика; `--no-fail-fast`; `*.diff.png` и логи как artifacts; коммит этапов 5(е)–6(б) в `rust-ci` | сделано в `.github/workflows/windows-rust.yml` и `tests/common/pixels.rs`; **в Actions не запускалось** |
| 2 | Запоминание вкладок, «серые» вкладки после разблокировки | сделано (`core::saved_tabs`, `Runner::restore/save_step/flush_saved`), тесты `restore_tabs.rs` |
| 3 | «Rename tab» в меню вкладки | сделано (меню + двойной щелчок) |
| 4 | Боковая панель и вкладки слева 1:1 с F20 | сделано, расхождение ≤ 1 px по измерениям; проверено по кадрам dark/light |
| 5 | Кадры C23, C35; окно «Server key has changed» по эталону | сняты и сверены; окно доведено |
| 6 | Duplicate вкладки OpenSSH с контекстом — Этап 7 через SFTP-соединение вкладки | записано в план (`DESIGN.md`, строка Этапа 7) |

Не начато и ждёт пользователя: приёмка 6(б); фикстуры старой программы (`crates/core/tests/fixtures/old_data/`, README рядом; тесты `old_files` пока пропускаются); 6(в) (список хостов/редактирование + слияние `vault.bin` нескольких экземпляров), 6(г), 6(д).

## Что не проверено
- **Windows целиком**: сборка `d256shell.exe` есть (`rust/dist/d256shell.exe`, игнорируется git, ≈16,4 МБ), но на Windows 10 не запускалась. Чек-лист: `rust/docs/WINDOWS_CHECK_6b.md` (вход по мастер-паролю на копии `data\`, Built-in, OpenSSH 8.1 expect, путь с кириллицей, копирование/вставка, Ctrl+Insert, ссылка, Duplicate, память: пустое окно, 1 и 5 вкладок).
- Windows-job в GitHub Actions (логи пользователь пришлёт после push).
- Duplicate на реальном сервере через `App` (автотеста нет), горячие клавиши вкладок, сквозной тест блокировки с закрытием вкладок (покрыт моделью и `restore_tabs.rs`).
- Реальные серверы не использовались (только тестовые контейнеры).

## Результаты последнего полного прогона
fmt OK; clippy `-D warnings` Linux и `x86_64-pc-windows-gnu` чисто; `cargo test --workspace` с `D256_SSH_TESTS=1`: **337 passed, 0 failed**; old_clients на OpenSSH 8.2 и 7.9: 5/5 и 5/5; `cargo deny check` OK; `cargo audit` exit 0; `check-lf` OK; release-сборка Linux и Windows OK.

## Как запускать проверки
Всё только в Docker, на Windows ничего не установлено. Из корня проекта (`I:\Проекты\programs\ssh`), в Git Bash:
```
bash rust/docker/dev.sh cargo fmt --check
bash rust/docker/dev.sh cargo clippy --workspace --all-targets -- -D warnings
bash rust/docker/dev.sh cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings
D256_SSH_TESTS=1 bash rust/docker/dev.sh cargo test --workspace -- --test-threads=1    # переменная — в окружении хоста, не внутри sh -c
D256_SSH_TESTS=1 D256_OLD_SSH=ubuntu2004 bash rust/docker/dev.sh cargo test -p d256-app --test old_clients -- --test-threads=1   # и buster
bash rust/docker/dev.sh cargo deny check
bash rust/docker/dev.sh cargo audit            # код возврата проверять отдельно
bash rust/tools/check-lf.sh
bash rust/docker/dev.sh cargo build --release --target x86_64-pc-windows-gnu -p d256-app
```
- Кадры сравнения: `rust/parity/actual/{dark,light}/` против `rust/parity/reference/`; снимки-базы `crates/app/tests/snapshots/` (обновление: `UPDATE_SNAPSHOTS=1`). Пиксельные тесты работают на Linux; `D256_PIXEL_TESTS=0/1` выключает/включает.
- Фикстура старой программы: мастер-пароль только через `D256_FIXTURE_MASTER` (пробрасывается `dev.sh`).
- Правила: CRLF в `rust/` запрещены (`python` с `newline='\n'`); `cargo audit` в каждом прогоне; реальные серверы не трогать.

## Docker (ничего не чистить)
- Тома: `d256rust-cargo` (кэш cargo, `CARGO_HOME`), `d256rust-target` (`/build/target`, в нём и Windows-таргет). Образ сборки `d256-rust-dev:local`.
- Тестовые sshd: контейнеры `devcontainer-sshd-{password,kbdint,2fa,otherkey,nosftp,key}-1` и `d256-sshd-tools` (образ `d256-sshd-tools:local`); старые клиенты — тома `d256-oldssh-ubuntu2004`, `d256-oldssh-buster`.
- Тома `d256-panel-*`, `d256-valkey-socket` относятся к другим проектам; не трогать.

## Git
- Репозиторий: `github/` (ветка `rust-ci`, пользователь dest1256). Исходники копируются из проекта `scripts/sync-github.sh` (исключает `REWRITE_TO_RUST.md`).
- Push и теги делает только пользователь.
