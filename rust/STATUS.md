# Rust-переписывание: статус

**Разморожено 2026-12-20** (заморозка была в тот же день, коммит `dba2c10`). Старая версия (Tauri) — эталон 1.9.1, влита в ветку `rust-ci` (коммит слияния). Ничего из `rust/`, томов Docker, образов и тестовых контейнеров не удаляется.

## Где остановились
- Этапы 1–5 и 6(а) приняты.
- **6(б) (вкладки, запуск Built-in и OpenSSH, диалоги, Duplicate) и его доработки сделаны, не приняты** — ждут проверки на Windows. Дальше — 6(в) после неё.
- Описание: `DESIGN.md`, разделы «Этап 6 (а)», «Этап 6 (б)», «Этап 6 (б), доработки после приёмки». План этапов: `DESIGN.md`, раздел 3.

## Доработки 6(б): что сделано и как проверено
| № | Пункт | Что сделано | Как проверено (Linux, Docker) | Не проверено |
|---|---|---|---|---|
| 1 | CI: пиксели только на Linux/lavapipe, логика на Windows; `--no-fail-fast`; `*.diff.png` и логи как artifacts | `windows-rust.yml`, `tests/common/pixels.rs` (`D256_PIXEL_TESTS`) | тесты с пикселями идут на Linux; все тесты рабочего дерева зелёные | запуск в GitHub Actions |
| 2 | Запоминание вкладок, «серые» после разблокировки | `core::saved_tabs`, `Page::Lazy`, `Runner::restore/save_step/flush_saved` | `restore_tabs.rs` (4), `tab_ui.rs::a_grey_tab_offers_connect_now`, модульные тесты `saved_tabs` | сквозной сценарий блокировки с реальными серверами |
| 3 | «Rename tab» | пункт меню и двойной щелчок, пустое имя ничего не меняет | `tab_ui.rs::rename_changes_the_title…`; кадр C23 | — |
| 4 | Боковая панель и вкладки слева как F20 | правила `onActivate`, блок «Open tabs» | кадр F20: сверка с эталоном 1.9.1 (раскладка совпадает; 1,46 % / 1,96 % пикселей при допуске 12 % — это сглаживание шрифтов) | Windows-шрифты |
| 5 | Кадры C23, C35; окно «Server key has changed» | C23 доведён (меню 230 px, фон `--chrome-2`, колонка значка 18 px, подсказки 11 px), C35 снят; окно ключа доведено в 6(б) | C23/C35: сняты заново и сверены с эталоном 1.9.1 (полное сравнение пикселей невозможно: в эталоне уже есть проводник/монитор Этапа 7+); H01/H02: 5,5 % и 3,1 % | — |
| 6 | Duplicate вкладки OpenSSH с контекстом — Этап 7 | записано в план (`DESIGN.md`, Этап 7) | — | Duplicate на реальном сервере через `App` |

Принятое отличие: прогресс и ошибка подключения показываются на странице вкладки (G03, а также G01/G06 в светлой теме: в эталоне под диалогом остаётся оверлей «Connecting…», поэтому вуаль двойная).

## Учесть в Rust-версии (из исправления старой версии 1.9.1) — **сделано**
Заголовок окна при большом числе вкладок: `tabs_ui::strip` (+ `ui::titlebar`), описание в `FEATURES.md` (раздел 0) и `DESIGN.md` (доработки 6(б)).
- вкладки сужаются пропорционально до 104 px (Home тоже), потом прокрутка колесом без полосы, стрелки 22×30 по краям, активная вкладка прокручивается в видимое, «+» за видимым концом полосы, свободная зона ≥ 48 px, логотип без сжатия, место под кнопки окна всегда, подсказка с полным заголовком;
- кнопки окна: значки 12 px, «restore» у развёрнутого окна;
- тест `tests/titlebar_many.rs` (4): сужение, геометрия для 3/15/40 вкладок × 1920/1280/800 × обе темы, колесо/стрелка/активная/новая вкладка, и **кадры сравниваются с эталоном 1.9.1** (`parity/reference/titlebar/`, 18 кадров): края активной вкладки и «+» совпадают с эталоном на 0 px во всех 18 случаях;
- эталоны всего набора (`parity/reference/dark|light`, по 132 кадра) пересняты со старой версии 1.9.1 (в 1.9.0 Home-вкладка была уже; прежний набор — в истории git).

## Что не проверено
- **Windows целиком**: сборка `d256shell.exe` есть (`rust/dist/d256shell.exe`, игнорируется git, ≈16,4 МБ), но на Windows 10 не запускалась. Чек-лист: `rust/docs/WINDOWS_CHECK_6b.md` (вход по мастер-паролю на копии `data\`, Built-in, OpenSSH 8.1 expect, путь с кириллицей, копирование/вставка, Ctrl+Insert, ссылка, Duplicate, память: пустое окно, 1 и 5 вкладок).
- Windows-job в GitHub Actions (логи пользователь пришлёт после push).
- Duplicate на реальном сервере через `App` (автотеста нет), горячие клавиши вкладок, сквозной тест блокировки с закрытием вкладок (покрыт моделью и `restore_tabs.rs`).
- Реальные серверы не использовались (только тестовые контейнеры).

## Результаты последнего полного прогона (после разморозки)
fmt OK; clippy `-D warnings` Linux и `x86_64-pc-windows-gnu` чисто; `cargo test --workspace --no-fail-fast` с `D256_SSH_TESTS=1`: **341 passed, 0 failed**; old_clients на OpenSSH 8.2 и 7.9: 5/5 и 5/5; `cargo deny check` OK; `cargo audit` exit 0; `check-lf` OK; release-сборка Linux и Windows OK (`rust/dist/d256shell.exe` ≈ 16,4 МБ, SHA-256 `497cad3d1334185d315298a9d6ae6e64397e739e2454356f304ed3493476d5c4`).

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
- Репозиторий: `github/` (ветка `rust-ci`, пользователь dest1256). Исходники копируются из проекта `scripts/sync-github.sh` (исключает `REWRITE_TO_RUST.md`; `rust/` копируется только в ветку `rust-ci`). Старая версия 1.9.1 влита в `rust-ci` слиянием `main`.
- Push и теги делает только пользователь.
