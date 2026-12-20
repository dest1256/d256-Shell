# d256 Shell — Rust rewrite (version 2.0.0)

A native copy of the Tauri application in the parent folder: one executable, no WebView. Work goes by stages of `../REWRITE_TO_RUST.md`
(done: 1 inventory, 2 reference screenshots, 3 skeleton). The old application is not touched.

## Build and test (Docker only)
```
bash rust/docker/dev.sh build                 # once: the image d256-rust-dev:local (Rust 1.99.1, mingw-w64, Mesa lavapipe, Xvfb, ImageMagick)
bash rust/docker/dev.sh cargo fmt --all --check
bash rust/docker/dev.sh cargo clippy --workspace --all-targets --locked -- -D warnings
bash rust/docker/dev.sh cargo test --workspace --locked
bash rust/docker/dev.sh cargo audit            # in EVERY run of the checks (with cargo deny check)
bash rust/docker/dev.sh bash build.sh         # release builds for Linux and Windows -> rust/dist/
```
`.devcontainer/devcontainer.json` opens the same image in VS Code. Cargo registry and `target` live in the Docker volumes
`d256rust-cargo` and `d256rust-target` — used by `dev.sh` and `rust/.devcontainer`; the cargo registry volume `d256rust-cargo` is shared with the root `.devcontainer` (the old Tauri app), whose target is its own volume `d256tauri-target` (`CARGO_PROFILE_DEV_DEBUG=line-tables-only`). `cargo clean` empties the target; `[profile.dev] debug = "line-tables-only"` keeps it small.

## Parity with the old UI
`cargo test -p d256-app --test parity` renders the window with `egui_kittest` (1280x800) into `parity/actual/<theme>/`;
`bash rust/docker/dev.sh bash parity/compare.sh` compares it with `parity/reference/<theme>/` (references of the old UI, see
`parity/README.md`) and writes `parity/diff/` plus `parity/diff/summary.md`. A regression baseline is kept in
`crates/app/tests/snapshots/` (`UPDATE_SNAPSHOTS=1` refreshes it).

## Layout
`crates/theme` (tokens, 15 themes, 28 terminal schemes, fonts, icons — generated data: `python rust/tools/gen_theme_data.py`),
`crates/app` (window), stubs `core`, `ssh`, `sftp`, `term`, `editor`, `monitor` (filled in later stages).
Fonts: Noto Sans and JetBrains Mono (SIL OFL 1.1) in `assets/fonts/`.

## Интеграционные тесты SSH (Этап 4)

Только против тестовых контейнеров `devcontainer-sshd-*` (никаких реальных серверов):

    D256_SSH_TESTS=1 bash rust/docker/dev.sh cargo test -p d256-ssh -- --test-threads=1

`D256_SSH_TESTS=1` подключает контейнер к сети `devcontainer_default` и монтирует тома `devcontainer_testkeys`/`devcontainer_sshlogs` (только чтение). `--test-threads=1` нужен: тесты считают строки в журналах sshd. Без переменной тесты пропускаются.
