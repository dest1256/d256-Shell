# NOTES

Author: dest1256.

## Stages 0–1: decisions and deviations

- The dev container is built and started with `docker compose` from the host (the "Reopen in Container" button is not required):
  `docker compose -f .devcontainer/docker-compose.yml up -d`, commands: `docker compose exec dev …`.
- Images are pinned by digest: `rust:1.99.1-bookworm`, `node:22.23.4-bookworm`, `debian:bookworm-slim`.
- The tools (`cargo-xwin`, `tauri-cli`, `cargo-audit`, `cargo-deny`, `cargo-about --features cli`) are installed in `/opt/tools`
  so that the `CARGO_HOME` volume does not shadow them.
- Tauri: crates.io already has a 3.0 alpha; `tauri = "2"` (the latest 2.x) is used, as the spec requires.
- Files created from the Windows side appear in the container as `root:755`; `chown dev` was run once for the project directories
  (`docker compose exec -u root dev …`). If EACCES appears again, repeat it.
- The user accepted the Microsoft license for the CRT/SDK used by `cargo-xwin`; `XWIN_ACCEPT_LICENSE` is passed only on the command line.

## Known gaps (planned)

- The standard Tauri manifest in the exe **does not contain** `asInvoker`, `PerMonitorV2`, `longPathAware`, `supportedOS` — a custom
  manifest is needed (stage 9, item 13.2). The icon and VERSIONINFO (dest1256) are embedded during cross-compilation — checked with `scripts/inspect-exe.sh`.
- The "no traces outside the program folder" check and running on Windows have not been done yet.
- The data folder error message is currently written to stderr; a native message window comes later.

## Stage 2: vault, server manager

- `vault.bin` format: `SHPV | ver | m,t,p (u32 LE) | salt16 | nonce24 | ciphertext+tag`, the whole header is AAD. The parameters from the
  header are checked against sane limits (protection against a huge `m_cost` in a tampered file).
- The crate APIs were checked against the sources: `chacha20poly1305 0.11` (`Key`/`XNonce` are `hybrid_array::Array`, `from_slice` is deprecated),
  `argon2 0.6`, `getrandom 0.4` (`getrandom::fill`).
- The whole application API is one dispatcher `d256shell_core::service::Service::call(method, params)`. The Tauri layer is a single `api` command.
- **Deviation:** `devbridge` is not a WebSocket but HTTP JSON-RPC (`POST /rpc`) + serving `ui/dist` on the same origin, on `std` only
  (no new dependencies). The terminal (stage 4) needs push — then a WebSocket (dev-only dependency) will be added.
- The host and user name are validated on save (cannot start with `-`, no spaces, no `@`) — protection against option injection into the ssh argv.
- The password is not returned in the server list; it is shown by the "Show" button (`get_password`).
- `cargo audit`: 2 warnings (`proc-macro-error` unmaintained, `glib` unsound) — these are Linux/GTK dependencies of Tauri and are not part of the Windows
  build. To be documented in `DEPENDENCIES.md` at stage 9.
- Not done in stage 2: "Quick connect" and "Test connection" (need SFTP, stage 3); auto-lock on inactivity (stage 8).
- The `d256shell` (Tauri) crate is not built/tested on Linux (no GTK); lint and build go through `cargo xwin` for the Windows target.

## Stage 3: known_hosts, SFTP, explorer (read)

- Dependencies: `russh 0.65` (the repository is now `warp-tech/russh`, formerly Eugeny), `russh-sftp 3.0` (AspectUnk), `tokio`,
  `hmac`/`sha1`/`base64ct` (RustCrypto; needed for hashed known_hosts entries). The APIs were checked against the sources.
- `russh-sftp` handles non-UTF-8 names: names are decoded with replacement (`U+FFFD`), the listing does not break. Such entries are marked
  `name_lossy` and **blocked for all operations** (replacing it with `ssh2` was not required).
- Login policy: `authenticate_none` → method choice: if `password` is available — exactly one attempt (no fallback to keyboard-interactive with the same
  password), otherwise keyboard-interactive: the password is supplied once, the other prompts (2FA, repeated password) go to the user.
  Confirmed by tests against the sshd log (`Failed password` exactly +1).
- Host key: the algorithm order in `russh` is rearranged so that those known from known_hosts come first (as OpenSSH does);
  checked for ed25519/ecdsa/rsa. A changed key is refused before the password is sent; replacing it is a separate action with a double confirmation.
- Interactive questions (host key, password, 2FA) are implemented without push: `connect` blocks, the UI polls `poll_prompts` and replies with `answer_prompt`.
- Test infrastructure: the sshd servers write their log to a shared volume (`/sshlogs`), host keys are regenerated at start (otherwise all containers
  share the same ones — caught by the "key changed" test), `pam_google_authenticator` requires mode 0600 on the secret file.
- `aws-lc-sys` (the `russh` crypto) needs NASM for the Windows target — it was added to the dev image from the Debian repository.
- `cargo audit`: RUSTSEC-2023-0071 (`rsa`, Marvin) — an exception justified in `.cargo/audit.toml` (there are no private RSA operations).
- Stage limitations: no automatic reconnect on a dropped connection (there is a "Reconnect" banner), no write operations (stage 5).

## Stage 4: terminal

- The terminal is the system `ssh.exe` in ConPTY (`portable-pty`), output goes to xterm.js 6 (webgl/fit/unicode11/web-links/search). Bytes go through a `Channel` as is
  (UTF-8 is not reassembled), the queue is limited to 4 MiB with back-pressure; the 50 MB output test passes.
- ssh arguments: `-F none`, security options first, user options by allowlist, then `-p -l -t -- host`; `UserKnownHostsFile` with forward slashes and quotes when there are spaces.
- Password: `SSH_ASKPASS` points to the exe itself (helper mode by `D256SHELL_ASKPASS=1`), exchange over loopback TCP with a token, `SSH_ASKPASS_REQUIRE=force` (OpenSSH ≥ 8.4).
  For old ssh versions — expect mode with strict conditions (≤60 s, once, the user typed nothing, the prompt is at the end of the output and has been quiet for 150 ms).
- A bug found by a test: when the askpass dialog was cancelled, OpenSSH sent empty passwords (3 failed attempts on the server). Now `OnRefuse` kills ssh before the helper answers: 1 question, 1 failed attempt.
- A server without SFTP (error "sender dropped"): the session opens, the terminal works, the file panel explains the reason (`sftp_unavailable`).
- Paste: multi-line/large paste needs confirmation; bracketed paste is preserved. Ctrl+T/W/B with focus in the terminal go to the server, the application uses Ctrl+Shift+T/W/B.
- A test artifact: Playwright `keyboard.type` uses `insertText` for non-ASCII and reorders the input, `keyboard.press` does not know Cyrillic — Cyrillic is checked through paste, emoji through server output. This does not concern the product.
- Not verified on Windows (a manual run is needed): ConPTY, askpass from a GUI exe without a window flash, short 8.3 paths, ssh.exe terminating when the tab is closed.

## Stage 5: write operations, transfers

- Everything goes through SFTP, not a single command on the server (including OpenWrt/dropbear without SFTP: the hint is `opkg install openssh-sftp-server`, a fallback through the shell is deliberately **not** implemented — item 14 of the spec).
- Upload (`sftp/xfer.rs`): `.<name>.d256shell-<rand>.part` in the same folder → size check → permissions and mtime of the old file → replace. A symlink target is written "through" (the link stays a link), a broken link/folder/special file is refused.
  A foreign owner (uid ≠ uid of the home folder: SFTP cannot do "whoami") is a separate user decision ("write in place" / "replace").
- **Deviation:** the `posix-rename@openssh.com` extension is not used (`russh-sftp` does not expose extended requests), the fallback order from the spec is always used:
  original → `.bak`, temporary → target, delete `.bak`, on error restore the original. The window "between" the two renames is short; therefore servers "without posix-rename" need no separate test (the fallback path is the only one and is tested by all write tests). `statvfs`/`hardlink` are not detected (not needed).
- Leftovers (`.part`/`.bak` that could not be removed because of a dropped connection) are remembered in the session and deleted at the next connection to the same server (`Hub::connect` takes the list from old sessions).
- Recursion: upload follows local symlinks with loop protection (canonical paths), download does not enter remote symlinks to folders, symlinks to files are read. Name conflict **inside** a folder: the user's choice for the top level ("replace"/"skip"/"keep both" applies to all nested files) — a separate question is not asked for each nested file.
- Deletion: count before confirmation, `lstat` recursion, a hard refusal for `/`, an empty path, the home folder and everything containing it, and system roots; it stops at the first error with a report.
- Names: download refuses to create local names that are invalid on Windows (`:`, `\`, `CON`, trailing dot/space …) — skipped with a report. Non-UTF-8 names are blocked for all operations (and skipped in recursions).
- Transfer queue: `parallel_transfers` in parallel (2 by default), progress/speed/cancel/retry; a retry after a drop goes through a new session; the SFTP reconnect happens at the next explorer operation (one automatic retry) and on Ctrl+S.
- chmod: a dialog with rwx and an octal field, recursive only by checkbox, separately "files / folders", symlinks are not touched.
- A 512 MB test: `scripts/test-big.sh` (the default suite uses 96 MB, SHA-256 streamed).

## Stage 6: editor

- A server tab has a strip "Terminal | file1 ● | file2…" (shown when at least one file is open). CodeMirror 6, colors come from the selected terminal scheme.
- Opening: the limit from the settings (5 MB), NUL bytes or non-UTF-8 — refused with an offer to download, the BOM and the line ending type are remembered, the "base version" is SHA-256, size, mtime, mode, uid. Mixed line endings — LF/CRLF is asked at the first save.
  The editor always sees `\n`; the backend restores CRLF and the BOM (unit tests for a byte-exact round trip, including an empty file and a missing final newline).
- Saving: re-read and compare the hash → "File changed on the server" (show the diff `@codemirror/merge` / overwrite / cancel), "deleted" → create again, a foreign owner or an inaccessible folder → an offer of an "in place" write (explaining that it is not atomic), no permission → a message with the user name; the content is not lost, the ● marker stays. A new file is created only at the first save, an existing name is not overwritten.
- Closing a file tab / session / window with unsaved changes asks for confirmation.
- Not done (optional in the spec): "open in an external editor".

## Stage 7: drag and drop

- Inside the panel — on pointer events (HTML5 DnD does not work in WebView2 when the Tauri file drop is on): the target is a folder in the list or a path segment, with the confirmation "Move N items to …?" and "don't ask in this session". Verified by e2e.
- From Explorer into the panel: the Tauri `onDragDropEvent`; the coordinates are physical → divided by `devicePixelRatio`, the folder under the cursor is looked up (and highlighted). **Not verified on Windows** (a manual test at 100% and 150% is needed).
- From the panel to Explorer: outside the panel the files are downloaded to `data\staging\<rand>\` (the "don't release the button" overlay, cancel on release, limit from the settings, 200 MB by default), then a native drag with the `drag` crate. Staging is removed 120 s after the drop (Explorer may still be copying) and at startup. **Not verified on Windows.**

## Stage 8: polish

- Settings: transfers (parallelism, mtime), drag-out and editor limits, auto-lock on inactivity (off by default; does not trigger with an unsaved file), "About" (version, author dest1256, offline library licenses — `scripts/gen-licenses.mjs`: `cargo about` + npm).
- Renaming a tab — double click. Wheel in btop/htop/mc: arrows by default (ConPTY + `ssh.exe` lose mouse reports), switchable in the settings.
- Not done (optional): a light theme. Auto-lock is not covered by an automatic test (the minimum interval is a minute).

## Stage 9: results

- `deny.toml` (graph for the Windows target only): advisories/bans/licenses/sources — ok; `cargo audit` and `npm audit` (ui and e2e) — 0 vulnerabilities; the RUSTSEC-2023-0071 exception is documented.
- exe manifest: `asInvoker`, `PerMonitorV2`, long paths, Windows 10/11, UTF-8; version info (ProductName/CompanyName/LegalCopyright/description) — dest1256; no UPX and no obfuscation; `strip`.
- `scripts/run-win-tests.ps1` (run by the user): metadata, manifest, Defender (`MpCmdRun`), starting from a folder with spaces and Cyrillic, startup time, memory, traces outside the folder, askpass mode, `ssh.exe` login through SSH_ASKPASS to a local test server.
- **Deviation:** separate test exes with a real ConPTY (`cargo xwin test --no-run`) are not built — the terminal tests use a unix PTY and run in the container; Windows behavior (ConPTY, askpass from a GUI exe, 8.3 paths, closing ssh.exe) is checked with the manual checklist from the README.
- The Defender and VirusTotal results are entered in this file by the user after running `run-win-tests.ps1` (we do not upload files to third-party services).
- Known limitations: copying between different servers is unavailable; no digital signature (the `signtool` slot in CI is off); no auto-installing updates and no telemetry (an optional check for a newer release exists since 1.2.0, see below).

## Server monitor (after stage 9)

- The bottom line under the terminal: numbers first, after a gap — mini charts (CPU, RAM, network); a click opens the "Monitor" tab (history charts of ~5 minutes, per-core load, memory/swap, network, load average, processes, machine information).
- **No commands on the server (item 14 of the spec):** the values are read as ordinary files `/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, `/proc/uptime`, `/proc/net/dev` (+ once per session `/proc/cpuinfo`, `/etc/os-release`, hostname) over SFTP. The UI computes percentages and speeds from two samples (`crates/core/src/monitor.rs` — the parser, unit and integration tests).
- Limitations: Linux is required (on OpenWrt/dropbear without SFTP, or on non-Linux, a line with an explanation is shown), disk space (`statvfs`) is not shown — the SFTP extension is not available in `russh-sftp`. Polling runs only while the tab is visible and the window is not minimized; the interval and switching on are in the settings.
- Disks: `/proc/diskstats` (only whole physical devices: no partitions, loop/ram/sr; devices without a single operation are hidden). From two samples read/write (sector = 512 B), IOPS, queue and busy time (`ms_doing_io`, like `%util` in iostat) are calculated; the "Monitor" tab has a total chart and a row for each disk. The bottom line has no disks.

## The ".." row and the terminal snapshot

- Explorer: above all folders there is always a ".." row (except at the root): double click/Enter goes one level up, files can be dropped on it (move to the parent). It is not a real entry: it takes no part in copying, deleting, Ctrl+A and counters.
- "Duplicate" (button and Ctrl+Shift+D): to the right of the terminal (full height, the border can be dragged) a **live copy** opens — a second `ssh` process on the same server. At the top it shows the screen and scrollback of the source terminal (with colors, `@xterm/addon-serialize`), below a separator and a new shell into which the working folder, the virtual environment and the running program (btop, `tail -f`, …) are **replayed**.
  How this is found out without commands on the server: the terminal's shell is located by the client port in `SSH_CONNECTION`/`SSH_CLIENT` of its environment (the local `ssh` port is taken from the OS TCP table: `GetExtendedTcpTable` on Windows, `/proc/net/tcp` on Linux), then `/proc/<pid>/{stat,cwd,cmdline,environ}` are read over SFTP: the shell's folder, the foreground program (the terminal's process group) and its `VIRTUAL_ENV`/`CONDA_*`. For an idle shell, venv activation is not visible in `/proc` (the environment changes only in the shell's memory), so `source …/activate`, `conda activate`, `deactivate` typed in the terminal are additionally remembered (only if the line was typed completely by hand, without Tab/arrows).
  **Deviation from item 14 of the spec (at the user's direct request):** commands are typed into the copy automatically. Protection: before that they are shown in a window and are editable (`Settings → Terminal duplication`: "ask" — the default, "immediately" or "output only"), and they are typed only after the new shell has printed its prompt and while the user has typed nothing themself. The state of the running program is not copied — it starts anew; SFTP and a Linux server are required (on OpenWrt/dropbear it works if dropbear sets `SSH_CONNECTION`/`SSH_CLIENT`). Closing the copy asks for confirmation.
- Fixed: xterm replies to shell queries (BusyBox ash asks for the cursor position at start) arrive through `onData` and were previously counted as "the user started typing" — commands were not typed into the copy. Now only real key presses, paste and IME input (an 80 ms window) count as user input. For full-screen programs (btop, htop, mc, vim, tmux …) showing the earlier output at the top is off by default (a switch in the duplication dialog): their screen is a snapshot of one moment and looks like garbage in the copy's scrollback.
- Nested shells (`su - user`, `sudo -i`, `bash`): from the process table (`/proc/*/stat`) a chain is built from the login shell to the foreground program; the inner shell and the command that started it (`su - comfyui`) go first into the copy's plan, then `cd` into the inner shell's folder, venv activation and the program. This works without a password if the login is as root (`su`/`sudo` from root). As a regular user `su`/`sudo`/`ssh` will ask for a password, so **only** the login line is typed into the copy, the rest (folder, venv, program) is shown in the window and typed by hand after the password — nothing is typed "into a password prompt". For an idle inner shell the venv is not visible in `/proc`, so remembering what was typed works (`cd ~/App && source .venv/bin/activate` in one line is understood; a `cd` before activation is saved together with it, since the script path is usually relative). Another user's folder is read only with the ptrace right (root on a regular server; Docker lacks it — the test accounts for that).
- State detection is faster (first `stat` of all processes, the environment is read only for session leaders with a terminal), a notification is shown, the wait is limited to 25 s, any error is not hidden: the copy opens without commands, with an explanation. Between the launch lines there is a "terminal quiet for 400 ms" pause.
- The test sshd with a password allows root login (tests only) — to check `su - user` without a password.

## Linux port (Ubuntu, Arch)

- The code is shared: on Linux the terminal uses the same `portable-pty` (PTY instead of ConPTY) and the system `ssh`; askpass, expect mode, terminal duplication, the monitor, SFTP — unchanged (the integration and terminal tests run on Linux anyway).
- Differences: (1) **data folder** — a portable `data` next to the binary if it exists, otherwise XDG (`~/.local/share/d256shell`), because the package is installed in `/usr/bin` (no write access); `D256SHELL_DATA_DIR` still takes priority. Windows is unchanged. (2) **window frame** — on Linux it is the system one (`decorations(true)`), our own minimize/close buttons are hidden (`NATIVE_FRAME`); a frameless GTK window has no borders for resizing. (3) **drag-out** — the `drag` crate for GTK accepts a `gtk::ApplicationWindow` (`window.gtk_window()`), for Windows a window handle. (4) **download names** — the strict Windows name rules apply only on Windows (`windows_name_ok`), on Linux anything the remote side allows is fine except `/` and NUL. (5) the "ssh not found" error text is Linux-specific, with install commands.
- Build: `Dockerfile.linux` on Ubuntu 22.04 (the image is pinned by digest; the Rust and Node toolchains are copied from the same official images as the main dev image), `scripts/build-linux.sh` → tar.gz, deb (built by `dpkg-deb`), PKGBUILD with the ready tar.gz. The binary needs glibc ≥ 2.34 and WebKitGTK 4.1. The `custom-protocol` feature was added to `src-tauri` (embedding the UI in a plain `cargo build --release`).
- Verified: clippy (`scripts/clippy-linux.sh`), installing the deb into clean Ubuntu 22.04 and 24.04, building and installing the PKGBUILD in a clean Arch (`makepkg`, `pacman -U`), running on a virtual display: the window appears, the data folder is created in XDG, screenshots `e2e/screenshots/{ubuntu-22.04,ubuntu-24.04,arch}.png`.
- **Not verified** (there is no real desktop in the container): operation under Wayland/X11 with a window manager, system file pickers, dragging from/to a file manager, the WebKitGTK clipboard, WebGL in xterm on various drivers (for rendering problems — `WEBKIT_DISABLE_DMABUF_RENDERER=1`). AppImage and Flatpak are not built (they need third-party downloaders at build time; postponed under the supply-chain rules).

## Private key login

- The server stores **only the path** to the key file (`key_path`) and, if the user wants, the passphrase (`key_passphrase`, inside the same encrypted vault; wiped when removed from memory). The key itself is not copied anywhere. Clearing the "Use a private key" checkbox removes the path and the saved passphrase.
- Terminal: `-i <path> -o PubkeyAuthentication=yes -o IdentitiesOnly=yes -o IdentityAgent=none -o AddKeysToAgent=no -o PreferredAuthentications=publickey,keyboard-interactive,password`; without a key the behavior is as before (`PubkeyAuthentication=no`, no "foreign" keys). The path is passed as a separate argument (spaces need no quotes). The file is checked before ssh starts (no file / `.ppk` / a public `.pub` — a clear message).
- The passphrase in the terminal reaches askpass as "Enter passphrase for key …": the saved one is supplied **once**, after that the question goes to the user (masked input), as with the password; the passphrase and the password are not confused.
- SFTP (russh): the key is tried first (RSA — with the best hash the server supports); an encrypted key is decrypted locally, up to three passphrase questions without a single login attempt on the server; if the key is rejected — "The server did not accept the key", and with a saved password (or on partial success, key + 2FA code) the login continues under the earlier policy: exactly one password attempt.
- Not supported: `.ppk` (export to OpenSSH is needed), the SSH agent, certificates (`*-cert.pub`), hardware keys (FIDO).
- Tests: the test sshd `sshd-key` (port 2226, keys are generated at start into the shared volume `/testkeys`: ed25519, RSA, RSA-PEM, ECDSA, a key with the passphrase `keypass`, an unauthorized key, a `.ppk` file); integration (`key_login`), terminal (a real `ssh -i` + askpass), e2e (`keys.spec.ts`).

## Encodings in the editor

- Previously a non-UTF-8 file did not open ("The file cannot be opened in the editor"). Now all encodings of the WHATWG standard are supported (the `encoding_rs`, `chardetng` crates): UTF-8/16, Windows-125x, KOI8-R/U, CP866, ISO-8859-x, Mac, Shift_JIS, EUC-JP/KR, GBK, GB18030, Big5 (the choice list is `ui/src/encodings.ts`, the same as `sftp/codec.rs`).
- Opening: BOM → valid UTF-8 → auto-detection (`chardetng`; the status bar says "detected automatically"). The encoding button at the bottom right: "Reopen with this encoding" (if the guess was wrong) and "Save with this" (conversion; a BOM checkbox for Unicode). If the file cannot be decoded automatically, a choice of encoding is offered on opening.
- **Data safety:** a file is opened in an encoding only if writing the unchanged text back gives the same bytes (otherwise a refusal, "choose another encoding"); invalid bytes are not replaced by "�"; a character that does not exist in the selected encoding (for example `ß` in Windows-1251) is named in the error on saving and nothing is written. Null bytes still mean a binary file (except UTF-16 with a BOM or manually selected UTF-16).
- Auto-detection is a heuristic: for short files it can be wrong (for example KOI8-R/Windows-1251) — hence the manual choice. UTF-32 is not supported.

## "Monitor" tab in the style of the Windows 10 task manager

- On the left a list of resources with live mini charts (CPU, Memory, each disk, each network interface), on the right the details of the selected one — like the Performance tab: CPU (a chart per logical core or a total one, utilization, speed in GHz, threads, uptime d:hh:mm:ss, load), Memory (chart, a "used / cache / free" bar, available, cached, swap), Disk (active time, average response time, read/write speeds with a dashed line for writes, capacity/type HDD-SSD/model, IOPS, queue), Network (receive/send in bit/s, state, link speed, MAC, total received/sent). The chart window is 60 seconds.
- Sources (read-only files over SFTP, no commands): `/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, `/proc/uptime`, `/proc/net/dev`, `/proc/diskstats`, `/proc/cpuinfo` (frequency), once `/sys/block/<disk>/{size,queue/rotational,device/model}` and `/sys/class/net/<interface>/{speed,operstate,address}`.
- Not available (impossible over SFTP without commands): GPU, the adapter's IP address, the number of processes, the base frequency and cache sizes of the CPU. "Threads" is the number of tasks from `/proc/loadavg`. In virtual machines and containers `/sys` may hold no data about disks and network cards: then the corresponding fields show "—".
- Refresh rate: the "Refresh rate" list at the bottom of the "Monitor" tab (pause, 1/2/5/10/30 s); the value is saved in `settings.json` (`monitor_interval_sec`, the same field in Settings, range 1–60 s) and applied immediately. The chart window is always 60 seconds (the number of points depends on the rate).
- Fixed: the device information (model, capacity and type of a disk, network card speed, CPU model) arrives in the first sample, but the tab read it from the last one and showed "—"; it is also read later when a disk or interface appears later (idle disks are hidden in the first sample).
- The refresh rate is given in **milliseconds** (`monitor_interval_ms`, 100–60000; an old value in seconds from an old `settings.json` is migrated automatically). The list on the "Monitor" tab: pause, 250 ms … 30 s and "Custom rate…" (a field in ms, from 100). The actual pace is limited by network latency: the next poll starts after the previous reply, so 100 ms is unreachable on a slow link — the charts simply update as often as the server answers. The history keeps up to 700 points (a minute at 100 ms).

## Release 1.0.0 and the rename

- The project was renamed **d256 Shell** (formerly Shellport): the window, titles, "About", exe version info (ProductName `d256 Shell`), packages. File names without spaces: `d256Shell.exe`, `d256Shell.zip`, Linux `d256shell` (`d256shell-1.0.0-linux-x86_64.tar.gz`, `d256shell_1.0.0_amd64.deb`); identifier `com.dest1256.d256shell`; crates `d256shell`, `d256shell-core`, `d256shell-devbridge`; environment variables `D256SHELL_*` (`D256SHELL_DATA_DIR` …); the temporary file suffix on the server `.d256shell-<rand>.part`; the Linux XDG folder `~/.local/share/d256shell`.
- The data format did not change (`vault.bin`, `known_hosts`, `settings.json`), so the `data` folder from pre-release builds can be used as is. Only small UI settings in the WebView (panel positions etc.: their `localStorage` key is now `d256shell.*`) are not carried over.
- The internal dev container path `/workspaces/shellport` was left on purpose: changing it would require a full rebuild of the Docker image, and it does not affect the product.
- Version 1.0.0 (the single source is `Cargo.toml`); the rules and the bump script are in `VERSIONING.md`, `scripts/bump-version.sh`; the log is `CHANGELOG.md`; a GitHub release is the tag `v<version>` (workflow `release.yml`, **never run**: only the syntax and the pinned action SHAs were checked).

## 1.0.1

- The confirmation dialog for pasting into the terminal (multi-line or large text) contains an editable `textarea`: the edited text is pasted, `Ctrl+Enter` pastes, empty text = cancel. The warning and the line and character counters update while editing.
- The procedure for publishing an update: `RELEASING.md`.

## 1.0.2: MIT license and English

- The project is distributed under the MIT license (`LICENSE`, © 2026 dest1256), instead of the previously adopted "private" `COPYRIGHT` notice. Metadata: `license = "MIT"` in `Cargo.toml` and the crates, `"license": "MIT"` in `package.json`, `license=('MIT')` in `PKGBUILD`. The license is placed in the packages (tar.gz, `/usr/share/doc/d256shell/copyright` in the deb, `/usr/share/licenses` in Arch). MIT requires users to keep the copyright notice and the license text; third-party library licenses stay under their own terms (the list is in "About").
- Before publishing it was checked that the repository contains no secrets: the test credentials (`tester/testpass`, the `test-server` keys) are used only in the isolated Docker test containers.
- The whole program and repository were translated to English: UI, messages from the core, tests, scripts, documentation. Dates and numbers use `en-US`. The Russian words that the program must recognize in server prompts (for example the password prompt of a Russian-localized server) were deliberately kept in `prompt.rs` and `terminal/expect.rs`, and Cyrillic test data (file names, text in other encodings) was kept as test input.

## 1.1.0: languages, local shells, scripts, notes, icons

- **Translation:** `ui/src/i18n.ts` — `t('English text', args…)`, English text is the key, `{0}` placeholders; catalogs in `ui/src/locales/<code>.ts` (ru, es, de, fr, pt-BR, zh-CN, ja; a missing entry falls back to English). The language is read synchronously from `localStorage` (cache of `settings.language`) before the UI is built, so a change is applied by reloading the page. `auto` follows `navigator.language`. Messages from the core stay English in Rust and are translated by the UI: `ApiError` passes the message through `tm()`, which matches catalog keys with `{0}` placeholders as patterns (the keys are the Rust format strings with arguments numbered by position). `scripts/check-i18n.mjs` (in `check-all.sh`) fails when a `t('…')` key is missing from a catalog or its placeholders differ. The translations were written by the author of this change (no professional review): technical terms are fine, wording may be improved by native speakers. The Playwright config uses `en-US`; `language.spec.ts` covers switching and auto-detection.
- **Local shells:** `crates/core/src/localshell.rs`. Windows: PowerShell 5, PowerShell 7, `ComSpec`, WSL distributions (`wsl.exe -l -q`, UTF-16LE, 4 s timeout, no distribution is started), Git Bash; Unix: `$SHELL` first, then `/etc/shells`. The detection takes an injectable `Probe`, so the Windows logic is unit-tested on Linux; real Windows behavior (ConPTY with these programs, `wsl.exe` output) is **not verified**. Local terminals reuse `TermSession` (new `cwd` option) and the terminal stream; they have no SSH session (`ssh_session` is empty), so duplication, monitor and explorer do not apply.
- **Scripts:** own scripts are files in `data/scripts` (names are validated: no folders, `.bat/.cmd/.ps1/.sh` only, never overwritten); links are paths in `settings.script_links` and the file is never created, copied or deleted by the program. Read/write go through the same codec as the remote editor (encoding, BOM, line endings kept byte for byte); writes are temp file + rename. Run: `.bat/.cmd` → `cmd /K`, `.ps1` → `powershell -NoExit -File` (PowerShell 7 preferred), `.sh` → bash (Git Bash on Windows), in the script's folder; each opens a terminal tab. The execution policy is not bypassed. Dropping files uses the same Tauri drag-drop event as the explorer (desktop app only: a browser gives no paths, e2e uses the “Add link…” prompt).
- **Notes:** `VaultData.notes` in `vault.bin` (`#[serde(default)]`), encrypted with the rest. **Compatibility:** 1.1.0 opens older vaults; older versions ignore `notes` and drop them on their next save.
- **Icons:** `settings.icons` (`"server:<id>"`, `"profile:<id>"`, `"script:<id>"`, `"note:<id>"` → built-in glyph name or an imported file in `data/icons`; only plain file names written by `icon_import`, ≤ 1 MB, png/svg/jpg/webp/ico/gif). Vertical tabs: `settings.tabs_position = "left"` renders the open tabs in the side panel and hides the title-bar strip.
- Behavior change: after the active tab is closed the home tab is activated properly, so the side panel is shown again.
- Tests: 6 new integration tests (`local_features.rs`), 5 unit tests (`localshell.rs`) + 1 (settings), 8 new e2e tests (`language.spec.ts`, `local.spec.ts`).

## 1.1.1: local explorer

- `crates/core/src/localfs.rs` is the SFTP explorer's twin for this computer (`lfs_list`, `lfs` with mkdir/touch/rename/count/move/copy/delete); the UI's `Explorer` has a `local` flag and routes `listDir`/`fs` through `lfsList`/`lfs`. Paths cross the API as `/`-separated on every platform; on Windows they start with the drive (`/C:/Users/me`) and `/` lists the drives (conversion functions are unit-tested on Linux with Windows-style strings; the Windows file system code itself is **not verified** on a real Windows). Rules as remote: no overwriting, “(copy)” names, never into itself, links not followed, drive root/home/system folders refused.
- A text file opens in `ScriptPane` with id `file:<path>`: `script_read`/`script_write` accept it (same codec), but `script_delete`/`script_run` refuse it (a test guards this).
- Not in the first version: the terminal does not follow the explorer's folder (and vice versa), no chmod/transfers/drag-out, no drag-in from the file manager.

## 1.1.2: scripts as launchers

- Script click = run: `openRunTab` looks for a tab with the same `runKey` whose state is not `off` and activates it, otherwise drops an ended one and starts a new run; "Run a copy" always starts a new tab. `settings.script_names` maps a script id to the shown name (trimmed, <= 100 chars, empty entries dropped); `retitle` updates open tabs. The left rail: a click on the active section calls `toggleSidebar`, on another one `showSection`.
- Local terminal tabs own a `PaneSet` (terminal pane + one pane per file opened from the local explorer, `f:<path>`), the same structure as an SSH tab; their `dirty()` and `dispose()` go through it. `closeTab` asks whenever `tab.state` is not `off` (a running SSH session or local shell) or something is unsaved. Terminals section: `ondblclick` opens.

## 1.2.0: scripts in the vault, encodings

- `VaultData.scripts` (`VaultScript { name, data (base64 of the exact bytes), created, updated }`, `#[serde(default)]`): own scripts (`own:<name>`, unique case-insensitively) live there; links and files from the local explorer still go to disk. `script_read` takes an optional forced `encoding` and returns `guessed`; decode failures use the codes `binary`, `encoding` (unknown name) and `bad_encoding` (the UI then opens the encoding picker). `script_write` converts with `codec::encode` (EOL, BOM, encoding from the UI).
- Running an own script: `script_run` writes the bytes to `staging/run-<id>/<name>` (0700 on Unix), runs it with the home folder as cwd and gives `Hub::local_open` the folder as `cleanup`; `term_close` removes it. This plain copy exists only while the terminal is open (a crash leaves it until the next start, when `staging` is emptied).
- Migration (`migrate_plain_scripts`): on `scripts_list`, plain files in `data/scripts` are added to the vault, the vault is saved, then the files are removed; collisions get ` (2)`… suffixes. Compatibility is the same as for notes (older versions drop the field on their next save).

- **Update check (1.2.0):** `ui/src/updates.ts`. The only network access outside SSH, made by the UI with `fetch` (the core stays network-free): `GET https://api.github.com/repos/dest1256/d256-Shell/releases/latest` (the endpoint skips drafts and pre-releases), 8 s timeout, no credentials, at most once per 24 h (`localStorage` `update-checked`), a dismissed version is remembered (`update-skip`); setting `check_updates` (default on). The CSP `connect-src` lists `https://api.github.com`. Only a `https://github.com/dest1256/d256-Shell/` URL is ever opened. No download or installation: the user installs a new version by hand from the release. Tests mock GitHub with Playwright routes (`updates.spec.ts`).

## 1.3.0: monitor of this computer, video card, processes, column

- `crates/core/src/localmon.rs` (`LocalMonitor`, held by the service; `local_monitor_sample`) gives the shape of the server monitor (`monitor.rs`: cumulative counters the UI turns into rates) plus `gpus`, `cpu_temp`, `procs`. Linux reads `/proc`, `/sys` (same parser as the SFTP monitor), hwmon for the temperature, `/proc/<pid>/stat` for processes (CPU share computed from the previous call), AMD cards from sysfs. Windows (`localmon_win.rs`, `windows-sys`, PDH with English counter names): rate counters (% processor time, bytes/s, % disk time ...) are **integrated into cumulative counters** so the UI code is shared; GPU engines (`GPU Engine(*)\Utilization Percentage`, instance `pid_N_luid_…_phys_0_eng_E_engtype_T`) are summed per engine over processes and the busiest engine of a type wins (`gpu_engines`); CUDA is the `Compute` engine; adapters are paired with `nvidia-smi` cards by the closeness of used video memory (`merge_gpus`). `nvidia-smi` (`--query-gpu=…`, `--query-compute-apps=…`) is run with a 4 s limit at most once a second; when missing it is not retried for a minute. **Not verified on a real Windows machine**: only `cargo xwin` compilation and the pure helpers (unit tests) were checked; the PDH array calls follow the documented size-negotiation protocol.
- UI: `MonitorSource(…, local)` calls `local_monitor_sample`; `Point.gpus/cpuTemp`; `MonitorBar` shows GPU items and has the column button; `MonitorDetail(src, compact)` is the column (chips on top via CSS `.tm-compact`); `monitorColumn()` in `shell.ts` adds it (width and visibility remembered in `localStorage`) to SSH and local tabs. Tests: `localmonitor.spec.ts` (a stand-in `nvidia-smi` script through `D256SHELL_NVIDIA_SMI`), `local_features.rs`, unit tests in `localmon.rs`.

## 1.4.0: monitors shared per target, column with chosen indicators

- `monitor.ts`: `monitors` registry. A target is `local`, `server:<id>` (a quick connection: `adhoc:<tab>`). A tab `register`s its connection for a server (`sessions`), bars / columns / panes `watch` a target (`watchers`, each with a visibility function). One `MonitorSource` per target, created lazily by the first `watch`; it polls while any watcher is visible and a session exists, and uses the first registered session. When the last session of a server is withdrawn the source stops (and is removed when nobody watches it); `local` is never removed. The old per-tab `mon.stop()` is gone: tabs only release their watch.
- `moncol.ts` (`MonitorColumn`): target selector + indicator picker + tiles (reconciled by id, not rebuilt every sample). Tile ids: `cpu`, `mem`, `gpu3d:<id>`, `cuda:<id>`, `vram:<id>`, `gputemp:<id>`, `cputemp`, `disk:<name>`, `net`, `procs`. Settings: `monitor_cols` (target -> ticked indicator keys; missing = default set; limits applied in `Settings::sanitized`) and `monitor_col_target` (`auto` or a target key). A ticked indicator the target cannot give (e.g. CUDA on Linux) stays in the list and is simply not drawn.
- Known limit: if the tab whose session is used is disconnected while another tab of the same server is open, the shared source keeps asking through the first registered session until that tab reconnects or closes; each tab reconnect pushes a fresh session id for its own tab only.

## 1.4.1: fewer requests for the server monitor, shared connection

- `SftpConnection::light()`: a second SFTP channel of the same SSH connection with `max_concurrent_reads = 1`. russh-sftp's `File` reads ahead `max_concurrent_reads` (16) requests once it knows the chunk size; for a `/proc` file of a few hundred bytes that is about 16 extra EOF replies per file. `read_small` (also used by the terminal duplication) and the monitor use the light channel; it falls back to the main channel when the server refuses a second one (`MaxSessions`).
- `MonState` (per connection, behind a tokio mutex): the open `File`s of `/proc/stat`, `meminfo`, `loadavg`, `uptime`, `net/dev`, `diskstats`, `cpuinfo`. A sample does `seek(0)` + read to EOF on each wanted one in parallel (`tokio::join!`, no new dependency); an empty or failed read means a stale handle and is replaced by a fresh open. `Want` (cpu, mem, load, uptime, net, disks) comes from the UI (`monitor_sample` param `want`; absent = everything); the UI sends the union over the visible watchers (`monitors.watch(key, active, parts)`). `cpu_mhz` is cached and refreshed every 10th sample. A server is "unavailable" only when none of the wanted files could be read.
- `Hub::connect`: `shared_connection` reuses a live `SftpConnection` of the same saved server (same server id, host, port, user, key file and the same password) for a new session id, so the tab does not log in again; `disconnect` already closed the connection only for the last owner (`Arc::try_unwrap`). A quick connection (no server id) and a different password always log in. Tests: `monitor.rs` (files are not reopened, parts), `service_flow.rs` (sharing, closing the first tab, a wrong password is not shared), `localmonitor.spec.ts` (the `want` lists on the wire).
- Not measured on a real network: the request counts are derived from the library code and the sizes of the files, not from a packet capture.

## 1.4.2: CUDA is the Cuda engine

- `gpu_engines` keeps `Cuda` (engtype_Cuda) and `Compute` (engtype_Compute_N, DirectCompute) apart, as the Task Manager does; the UI's CUDA figure is `engines.Cuda`, or 0 when the Windows counters are present but no process has a Cuda engine instance. Checked against the Task Manager only by the user's screenshots, not on real hardware here.

## 1.5.0: owner column

- SFTP v3 returns only `uid`/`gid` (`owner`/`group` were always `None`: checked against the test sshd); russh-sftp's `read_dir` drops the `longname` (which OpenSSH fills with names resolved by the server), so `SftpConnection::name_owners` reads `/etc/passwd` and `/etc/group` through the light channel, caches the maps in `Names` and reloads them at most once a minute when a listed id is missing. NSS-only accounts (LDAP, SSSD) stay numbers. UI: `ownerText()` (name, else the number), sort key `owner`, class `has-owner` on remote explorers (the local one has no owner data).

## 1.5.1: no browser menu

- `main.ts`: a document-level `contextmenu` listener cancels the web view's menu unless something else already handled the event (`defaultPrevented`), the target is an input / textarea / editor, or the terminal is set to the native menu. F5 / Ctrl+R are cancelled when nobody handled them. Programmatic reloads (language change) are unaffected.

## 1.5.2: per-card video indicators

- Column keys: a card is `kind:id` (`gpu3d:0`, `vram:1`; kinds gpu3d, cuda, vram, gputemp); the plain kind means the first card (`s.gpus[0]`: nvidia-smi cards come first, unpaired Windows adapters after them). Ids are indexes in the order of the sample, so they are stable for a given set of cards but not a hardware identity; if the order of the cards changes (a card appears / disappears) a saved `kind:id` may point to another card. The popover lists only the cards that can give the indicator (CUDA: Windows counters; temperature: nvidia-smi).

## 1.5.3: tab menu and restart

- `TerminalView.restart()`: stop the stream, `term_close` the backend terminal (a script's staging folder is removed by it), reset the screen and `start()` again (a `gen` counter makes data / exit events of the old terminal harmless). The SSH tab restarts only its terminal: `start()` uses the session id of the tab, the explorer and panes are not touched. `Tab.restart` / `Tab.duplicate` are set for local and SSH tabs; `popupMenu` (dom.ts) is the shared context menu; Titlebar `onContext`, the side list of tabs has the same menu. Setting `confirm_restart` (default true).

## 1.6.0: SFTP manager

- `ui/src/sftpmgr.ts`: `SftpManager` (a `PaneSet`: the "files" pane and one pane per open file), two compact `Explorer`s (`hooks.compact`: no action bar / breadcrumbs / own transfer panel, the status line is the selection summary, `onCopy/onMove/onTransfer/onLog/onListed/onFocus`), `FolderTree` (lazy, one shared read per node, `reveal(path)` follows the list), `QueuePanel` (polls `transfer_list` for the sessions of the tab), `StatusLog`. A transfer between the panes is `startTransfer` (upload: local OS paths -> remote folder; download: remote paths -> OS path of the local folder; `osPath()` turns `/C:/x` into `C:\x`); a move waits for the job (`TransferPanel.wait`) and deletes the originals only when it is `done` with nothing skipped. Compare is done in the browser from the two listings (size, then mtime with 2 s tolerance); rows get `mark-only/newer/diff`.
- The tab owns its session (`connectFlow` with the options of the SSH tab, `Tab.connect`); a saved server shares the live connection since 1.4.1, so there is no second login.
- `localfs::trash_entry` (op `trash` of `lfs`): Windows `SHFileOperationW` with `FOF_ALLOWUNDO` (feature `Win32_UI_Shell` of windows-sys; compile-checked only), elsewhere the freedesktop.org trash (`files/` + `info/*.trashinfo`, UTC time, copy + remove across volumes). The local explorer uses it for Delete too.
- Settings: `sftp_log`, `sftp_trees`, `sftp_keys`. The settings dialog groups the same fields in tabs (all stay in one form, saved together).

## 1.6.1: SFTP-only connections

- `Server.kind` ("ssh" | "sftp", serde default "ssh", skipped when "ssh" so vaults of sessions stay byte-compatible in shape); `ServerView.kind`; `save_server` takes `kind` only for a new server (an edit keeps the kind). UI: rail section `sftp` (`SectionName`), its own list / home page in `shell.ts`, `serverForm(existing, kind)` hides the ssh arguments, `connectServer` opens the manager for a `sftp` server (`openSftpManager(..., sftpOnly)`), the toolbar "+" follows the open section.

## 1.7.0: themes, remembered tabs, archive upload

- `ui/src/themes.ts`: `APP_THEMES` (id, dark, 8 colours); `themeVars` derives the CSS variables (`--term-bg` is the page background of the program, historically named; `--chrome`, `--chrome-2`, `--side`, `--fg`, `--muted`, `--faint`, `--accent(-fg/-soft/-mid)`, `--line`, `--hover`, `--press`, `--danger`, `--ok`, `--warn`); `effectiveTheme` (chosen / system via `prefers-color-scheme` / from the terminal scheme) and `applyTheme` (called at start, on every settings change, on a system change, and for the preview in the Settings dialog). style.css lost its hard-coded dark greys (menus, log, queue, tints) for these variables. Settings: `app_theme`, `app_theme_auto`, `app_theme_match`. Terminal schemes: `schemes.ts` (28).
- Remembered tabs (`shell.ts`): `Tab.saved()` gives a `SavedTab`; `snapshotTabs` (+ script / note tabs by id) is written to `settings.saved_tabs` (debounced 400 ms on every tab change plus a 3 s tick for folders and open files; not while locking). `restoreTabs` runs after the server list is loaded; a `lazyTab` placeholder connects on its first `onShow` (`connectFlow`, then `openSession` / `openSftpManager` with the saved folder and files) and the real tab takes its place. `restore_tabs` false clears `saved_tabs`.
- `crates/core/src/archive.rs`: `pack` walks the items itself (names relative to the item, `uid/gid 0`, real mode on Unix, 0644 / 0755 on Windows, links only on Unix), gzip level 6; `archive_name` keeps the name to `[A-Za-z0-9._-]` (it ends in a shell command). Service `archive_create` (UI paths in, staging `arch-<id>/` out); the UI deletes the folder with `stage_clear` after the upload (the staging folder is also emptied at start and exit). `SftpManager.uploadArchive`: offer (`lfs count`: a folder or 20+ files and `terminalFor()`) -> pack -> upload (`startTransfer`, `TransferPanel.wait`) -> dialog with the command -> `TerminalView.typeLine` of the SSH tab of the same saved server. No command is ever run by the core on a server.

## 1.8.0: a private key inside the vault

- `Server.key_data` (vault, serde default, skipped when empty, zeroized on drop): the text of the key. `ServerView.has_key_data` tells the UI; the text never leaves the core. `ServerInput.key_data`: `None` keeps, `Some("")` removes, text replaces (checked by `keyfile::check_text` before the vault is touched); a `key_path` empties it. `key_read` (service) reads a key file for the form (checked, at most 64 KiB) and returns its text; it is stored only when the form is saved. `connect` takes `key_data` (a pasted key being tested) over the saved key; `ConnectArgs.key_data` / `SessionInfo.key_data` (also compared for a shared connection) / `KeyAuth.data` (`load_key` uses `decode_secret_key`; the passphrase question says “stored in the vault”).
- The terminal: `ssh -i <file>` needs a file, so `keyfile::stage` writes the key to `<data>/staging/keys-<term id>/key` (the folder of the program, never the system temp; `0700` folder and `0600` file on Unix; on Windows `icacls` leaves access to the current user only, because OpenSSH refuses a key others can read) and hands the folder to `TermEntry.cleanup` (removed in `term_close`); `KeyDirGuard` removes it when `term_open` fails before that. `sweep(staging)` runs at exit (`RunEvent::Exit`); the staging folder is emptied at every start. Not verified on a real Windows: `icacls` and OpenSSH check.

## 1.9.0: folders, pane drag and drop, owner, scripts restore

- Folders: `vault::Folder{id,name,parent}`, `VaultData.folders` and `placement` (item key -> folder id; keys `server:`/`profile:`/`script:`/`note:`; serde default, skipped when empty). `service/folders.rs`: `folders_get`, `folder_save`, `folder_delete` (lifts children and items to the parent), `folder_move` (loop / depth check), `folder_place` (empty folder takes out). UI: `ui/src/folders.ts` (tree, `attachItemDrag`, `decorateRows`, `registerSpring`); pointer-event drag (HTML5 DnD does not work with Tauri file drop), drop targets are `data-drop-folder`.
- Pane drag: `Explorer.byEl`, hook `onCrossDrop`, class `.drop-target`; `SftpManager.transfer(move, drop?)`.
- Owner: SFTP `setstat` v3 with uid/gid; russh-sftp writes a missing one as 0, so `chown_tree` reads the current ids and fills the missing one. Names come from `/etc/passwd` and `/etc/group` read as plain files (`conn::resolve_ids`, `id_lists`); hub `fs_op` ops `owners` and `chown`. Symlinks are skipped.
- Scripts restore: `settings.restore_scripts` (default false); `SavedTab.kind` `'run'`; restored scripts are started once, finished ones are not.

## 1.10.3: GPL-3.0-only

- The license changed from MIT to GPL-3.0-only with additional terms under section 7 (7b attribution, 7c modified versions, 7e name and icon), see `LICENSE` and `NOTICE`. Versions up to and including 1.10.2 were published under MIT (`LICENSES/MIT-old.txt`). Before the change the history was checked: every commit is by dest1256, no pull requests.
- `LICENSE` is the unchanged text from https://ftp.gnu.org/gnu/Licenses/gpl-3.0.txt. `THIRD-PARTY.txt` in the builds is `ui/src/licenses.txt` (`scripts/gen-licenses.mjs`; texts that no package manager knows are in `packaging/third-party/`).
- The WebView2 loader is linked statically from the binary `WebView2LoaderStatic.lib` of the Microsoft SDK (BSD-3-Clause, no source).

## 1.10.4: order of the indicators, ARM64

- Order: `monitor_order` (column) and `monitor_side_order` (list of the "Monitor" tab) in `settings.json`, a list of keys per target, apart from `monitor_cols` (what is ticked); empty = default. Merge of saved and present keys: `ui/src/reorder.ts`. A Windows disk is keyed by its number (the letters change). Dragging uses pointer events: by the comment in `explorer.ts` the HTML5 drag does not work while Tauri's file drop is on, so the dialog of the bottom bar and the own groups of the Networks page, which use it, need a check on Windows.
- ARM64: `.github/workflows/arm64.yml`. The lock file of `ui/` lists only the x86_64 native packages of TypeScript, rolldown and lightningcss; the ARM64 ones are added at the same versions. Windows ARM64 needs clang-cl (aws-lc-sys). Linux packages are built in the Ubuntu 22.04 image (same glibc floor as x86_64). `ci-test` in the compose file runs the core, integration and terminal tests on the machine's own processor.
- Network order: kept in the arrangement of the target (`networks` in settings.v2.json: `order`, `groupOrder`, `sort`), one for the page "Networks" and the list of the monitor tab (`NetStore` in ui/src/nets.ts). The column has one total network tile: only the names in its tooltip follow the order. A sort by figures is taken again after 5 s, never while an element with `data-netlist` is under the mouse.
- Drag and drop: the HTML5 kind does not work in the window on Windows while Tauri's file drop is on; use ui/src/reorder.ts (check-all.sh refuses `dragstart`). The editor's own drag of selected text (CodeMirror) has the same limit and is left as it is.
- ARM processors: names from "CPU implementer"/"CPU part" (crates/core/src/cpuid.rs), frequency from cpufreq; the test cpuinfo texts are written after the format, not captured from devices.
- CI (arm64.yml) goes on after a failed step and uploads the logs as `logs-*` artifacts.
- Dev container: the service has `pull_policy: build`; the old ssh clients are on the volume d256tauri-oldssh.
- ConPTY: portable-pty creates it with `PSEUDOCONSOLE_INHERIT_CURSOR`, so conhost sends `ESC[6n` first and shows nothing of the process until it is answered. xterm.js answers; every other reader of a `TermSession` has to (tests/harness does). These answers do not count as typing (`is_terminal_report`). `e2e/window-terminal.mjs` (CI) checks a terminal through ssh.exe in the window of the built program, on x64 and ARM64.
- Win32-OpenSSH 9.5 cannot start an `SSH_ASKPASS` program whose path has non-ASCII letters; it can find it by name in `PATH` (`askpass::askpass_env`). The working directory of the process is not searched.
- windows_ssh: what the sshd of Windows does differently from a Linux one is compared with `ssh.exe` alone (`plain_ssh`): the exit code of `exit 7`, and `ssh -J` beside the two jump tests.
- Windows, terminal through a jump host: “Automatic” takes the built-in client (one login instead of two) when the arguments of the server are only `-J` and the global ones are empty (`jump_terminal_is_builtin`; the built-in client reads jump hosts from the arguments of the server only, a global `-J` is not applied by it, here as in 1.10.3). If the built-in client could not agree with the server, the system ssh still takes over. Windows’ OpenSSH sometimes hangs through a hop (CI on 8965c3e: `ssh -J` alone, both logins accepted, then nothing). The tests of the system ssh through a hop (`ssh -J` alone and “System OpenSSH” of the program) report exactly that (`KNOWN-HANG`, a warning of the run) and pass; any other failure of theirs blocks, and so does the “Automatic” one. All of them run 5 times in a row on CI.
- CI ends with `scripts/ci/test-summary.sh`: what failed, from the logs; in GitHub Actions also as annotations (readable without signing in, so passwords and paths are taken out).
- `e2e/window-terminal.mjs` does not get a page yet: with WebView2 159 the port given by `--remote-debugging-port` is not listening, although the argument reaches `msedgewebview2` (seen on Windows 10, not elevated). An elevated program (the CI runners) reads such overrides from HKLM only, not from the environment or HKCU. Its CI step is `continue-on-error`.
- One-off failure of the Linux ARM64 CI job, cause not found (CI on 8965c3e, run 52119948653, job `linux`, step 4 “Tests of the core, terminal, monitor of this computer”, exit code 1; the end of the log was green: `sftp_ops`, `sftp_xfer`, terminal 61 of 61, so a suite before them failed; its name is not known, the log was not saved here). It passed on 8e726e4 and on a2d85b9; the same job passed locally on x64 and the unit tests 20 times. If it comes again, the annotations of the run name the test (`scripts/ci/test-summary.sh`).

## 1.10.5: moving tabs

- `ui/src/tabdrag.ts`: pointer events (not HTML5 drag, see 1.10.4), `transform` while dragging, the array `tabs` of `shell.ts` changes on release only. Tab contents are never re-created or moved in the DOM; only the headers are drawn again. The order is the order of `saved_tabs`, so it is kept only with “restore tabs”, and 1.10.4 reads it as it is.
- Ctrl+Shift+PageUp / PageDown are caught in the capture phase: xterm would scroll a page with them (as with Shift+PageUp, which stays).

## 1.10.5: `ssh.exe -W` left behind, the hang

- **Orphans.** The program ended only the `ssh` it had started. Reproduced on Windows 10 with its `ssh.exe` against the test containers: `ssh -J` without a console (as files and the monitor run it) to a host behind the hop that takes the TCP connection and says nothing; after the parent is killed, `ssh -W` stays. A terminal (ConPTY) did not leave one in the same test: closing the pseudo-console ends it. Now every `ssh` is put into a job object (`core/src/proctree.rs`, `KILL_ON_JOB_CLOSE`), so the tree ends on close and when the program dies. It is assigned right after the start, not created suspended: a child started in that instant would escape, and `ssh` reads its configuration and connects first. Local shells are not put into a job: what the user starts there outlives the tab.
- **The hang: not found, deferred** (one attempt). 150 logins without a hop and 150 through one (`-J`), `ssh.exe` on ConPTY through `TermSession`, key login, Windows 10 to OpenSSH of Debian in the test container: all reached the shell and ran a command (slowest 0.2 s and 0.5 s). So it did not show against a Linux server here. Where it does show (CI: Windows' `ssh.exe` to Windows' OpenSSH server, through a hop, also without askpass) the server, `ssh.exe` and our ConPTY code are all still in the chain; which of them is at fault is not told apart. Reports without a hop come from real use; no trace of one is available. Next step, if it matters: `-vvv` from a stuck session on a real machine, and the same `ssh.exe` in a plain console window.

## 1.10.6: frozen graphs

- Four causes, all there since 1.0.0; each has a test in `e2e/tests/barfresh.spec.ts`. (1) The bar drew all of `history` (700 points) into a spark of about 50 px: the column and the pane use `windowOf` (a minute), now the bar does too. (2) `monitor_unavailable` stopped the source for good, also for a server that had answered before and was silent for a moment; the core says `monitor_no_answer` now and the window stops only when the first sample gets it (no `/proc`). A monitor `ssh` that cannot be started again still stops it: retrying would mean logins every 2 seconds with a saved password. (3) With an error the old figures stayed: now `stale` dims them from the first miss, and `error` comes after max(10 s, 3 intervals) counted from the first unanswered request (pauses of the polling do not count), at once for a break (`connection_lost`, `no_session`, `monitor_unavailable`, no sample yet). (4) One processor: `taskmgr.ts` drew into a canvas that was not on the page.
- The built-in client does not reconnect by itself; `onRestart` of the terminal does it for the monitor and the files. Without Enter it says “Connection to the server lost.”.
- A test of a graph: `expectMoving` fails when the picture is the same for 10 s while samples come.
- Server video cards are read by `nvidia-smi -l 2`: with a monitor interval under 2 s a figure is written several times over. Left as it is.

## 1.10.7: read and written since the connection

- The core gives raw counters only (`core/src/diskio.rs`, calls `disk_io` / `local_disk_io`): `/proc/diskstats` in sectors of 512 bytes with `boot_id`, or `IOCTL_DISK_PERFORMANCE` in bytes. `disk_io` uses the connection the monitor already has and never starts one (engine OpenSSH: nothing until the monitor's `ssh` runs). The window subtracts (`ui/src/diskio.ts`, one `DiskSession` per target): every 3 s while a monitor of the target is on screen, every 30 s otherwise, only while the monitor is switched on in Settings.
- A counter that went back adds nothing, except a 32-bit sector counter that can only have run over (less than 1 TB between two readings). “Since the server started” is the raw counter: on such a router it is what is left after the overflows.
- Counted into the totals: whole disks but `dm-`, `md`, `zd`, `bcache`, `drbd`. A card counts the devices in `Card::devices` (a volume: its own device; btrfs: its partitions; ZFS and network shares: unknown). On Windows a drive letter shows the whole disk under it, so two letters of one disk show the same figures.

## The known hang in the Windows tests (after 1.10.6)

- `windows_ssh.rs` only: every terminal on `ssh.exe` to the sshd of Windows. The hang is told by all of: the server logged the accepted login (two through a hop), `ssh.exe` alive, nothing on the terminal. The test is then run again, at most twice; three in a row or anything else is red. Each one is a `KNOWN-HANG` warning with the run's count and three answers from the server: PTY asked, shell asked, session started, plus the shells under `sshd`; the log of the step has the lines `sshd.log` got since the start of that `ssh` and the processes with their console hosts. The tests against Linux servers (`terminal.rs`) have no such rule.
- Reading the answers: no `pty-req`/`shell` in the log with a silent client points at the client (`ssh.exe` or our ConPTY); both asked and no shell process points at the server; a shell running and nothing shown points at the server's console host or the way back.

## 1.11.0, stage 1: task manager, processes

- Core: `tasks.rs` (Linux parsing, scripts, actions), `tasks_remote.rs` (server), `tasks_local.rs` and `tasks_win.rs` (this computer). Window: `monpane.ts`, `taskview.ts`, `taskgrid.ts`, `tasks.ts`. Demo: `mockups/task-manager.html`.
- A server is read by one shell that waits for requests (`t`, `f`), so nothing runs between polls and it ends with the channel. Over SFTP (no commands) the list is every 5 s.
- Linux default engine is the system `ssh`: commands go over its ControlMaster with `ControlMaster=no`, `ProxyCommand=false`, `BatchMode=yes`, so no login can happen. Windows with the monitor engine set to OpenSSH: view only.
- A process is (pid, start time) everywhere; both the script and the Windows code compare the start before acting.
- Not in stage 1: “Restart”, properties and the lower panel, “who holds” and port search, services, autostart, users, the “Less” mode.
- Measured (test container, 32 cores, 1006 processes, 1 s): reading command 1.3 % of one core, sshd 0.9 %, program 1.2 %; first list 516 ms. The container has no `/proc/<pid>/io`, so the cost with disk columns is not measured. Window (headless Chromium, 1000 mocked rows): 1.6–1.8 %. Windows, 285 processes: 0.54 % of one core.

## 1.11.0, stage 2: who uses it

- Core: `holders.rs` (the Linux scripts and their parsing), `holders_run.rs` (server, SFTP fallback, this computer), `holders_win.rs`; window: `holders.ts`, `taskask.ts` (the confirmation and action, shared with the task manager).
- Linux: a file is compared by device and inode (`[ -ef ]`, the inode column of `maps`), a folder by path. A server and this computer run the same scripts. Over SFTP only links are read, by path, and no reason is told.
- Windows: a file is asked of the Restart Manager; a folder by the handle list (a worker that hangs on a handle is left behind after 400 ms), the working folder from the PEB, modules. The whole search has 20 s.
- The tab of a holder: its parents include the shell that `term_context` finds for a terminal of the same server, or the child of a local terminal.
- Measured: server with 1000 processes, under 1 s (200 holders); Windows host, a folder or a file about 1.2 s.

## 1.11.0, stage 3: properties, network, disks

- `procinfo.rs`: one parser for the three sources of Linux (script ops `d`, `c`, `w` of the reading command; SFTP; this computer). `procinfo_win.rs`: direct calls. Window: `procdetail.ts`, tabs and windows in `taskview.ts`.
- A page is asked for only while on screen, every 2 s. No file column on Windows: it would take a search through all handles.
- Measured (1012 processes, 32 cores, list every 1 s): reading command 2.0 % of one core; with Network 2.6 %, Disk 2.4 %, Files of the panel 2.4 %; program 1.9 %.
- Not done from the demo: the crosshair (“find the process of a window”) is in no stage.

## 1.11.0, stage 4: services, startup, users, "fewer details"

- `services.rs` (one script and its parsers for systemd and init.d, on a server and here), `services_win.rs` (service manager, Run keys, Startup folders, `StartupApproved`), helper jobs in `tasks_win.rs`. Window: `tasklists.ts`.
- Not done: "Disconnect session" of the demo (needs administrator rights and a second kind of helper action), "Startup impact" (Windows has no simple source), startup tasks of Store apps, desktop autostart of a local Linux, the Publisher of an entry (its place is shown instead).
- Test servers have neither systemd nor procd: the integration tests put a `systemctl`, a `ubus` and a tree of their own in front.
- A temporary Windows service needs administrator rights: the test for it is `#[ignore]` and run by hand.

## 1.11.0: the monitor is a tab of the task manager

- `monpane.ts` holds only “Simple | Advanced”; `taskview.ts` owns the tabs, with `MonitorDetail` as the page “Performance” (hidden by visibility, so its graphs and scrolling stay). `TaskSource` asks for nothing while it is looked at.
- The view and tabs are kept per server in `taskview:<target>`; the choice of 1.10 (`monview:<target>`) is read once, when there is no new one. The graphs under the terminal always open “Performance” (asked so), so the remembered tab is not what they open.
- The pane keeps the id `monitor` (test ids, `panes.active`).

## 1.11.0: short (8.3) names on Windows

- The working folder, program and modules of a process come as they were given to it, `RUNNER~1` included; handles name the long form. `tasks_win::long_path` (`GetLongPathNameW`, asked only for a path with a `~`) is applied where such paths are read, and `holders_win` compares and shows the long form only.
- Short names can be off for a disk (they are on `E:` of the development computer and on for `C:`): a `TEMP` there does not show this. The tests take the short name themselves and say when there is none.
- A working folder reached through a junction is still found as “open” (by its handle), not as “working folder”.

## 1.11.0: input and output where the kernel counts them, and where it does not

- `/proc/<pid>/io` is there only with I/O accounting (the kernel of Docker/WSL2 has none), and a login reads it only for its own processes. No figure is `None`, never 0: "—" in the table, a gap in a graph, hidden columns when nobody has a figure.
- A test must not take this from the machine it was written on: the integration test asks the server under test about the very process it checks. `/proc/self/io` over SFTP is no measure: the SFTP server is not dumpable, so its own `/proc` files of mode 0400 are closed to it.
- Rates are differences, so the first sample has none for anybody. The "Disk" page gives no reason for empty figures until the second one (`TaskSource.measured`).

## 1.11.1: the page of one disk

- `smart.rs`: figures over the life of a disk from `smartctl`, then `nvme` (NVMe only), then `udisks2`; each missing figure from the next. Windows: `windisk::life`.
- Units. NVMe: data units of 512 000 bytes. Device Statistics: logical sectors of the disk. Attributes 241/242: only where the name says the unit (`…_32MiB`, `…_GiB`) or it is `Total_LBAs_*` on a Samsung SSD or a Seagate hard disk; anything else gives no number. Attribute 9 counts only as `Power_On_Hours`.
- `udisks2` gives no raw values: `libatasmart` computes 241/242 as units of 32 MiB, so the bytes of a SATA disk are not taken from it, only its hours. NVMe is whole there (bytes).
- Windows without administrator: the NVMe log and the Device Statistics of SATA answer (checked on Windows 10 with three NVMe and two SATA disks); the SMART attributes do not (error 5), so a SATA disk without Device Statistics gives "—".
- A sleeping disk: `smartctl -n standby`; on Windows `GetDevicePowerState` (it knows what the power manager did, not a timer inside the drive).
- 0 hours beside written data (seen on an ST12000NM0127) is not believed.
- `fill.ts`: the percentage of a disk and the colour of a bar (four colours of the theme, mixed between 50, 75, 90 and 100 %).

## 1.11.0: what of the demo is not done (accepted, left as it is)

- Simple view, Processes: no “Network” column (no system tells the traffic of a process without administrator rights).
- Properties on Windows: the “Service” of a process is not named (it is on Linux); open files have no handle numbers.
- Properties, Memory: no video memory line (the list has the VRAM column).
- Users: no “Disconnect session”.
- Startup: no “Startup impact” and no publisher (the place of the entry is shown); no startup tasks of Store apps; no desktop autostart of a local Linux.
- The crosshair (“find the process of a window”).
- “Restart” of a process: decided against.

## 1.11.2: checks and releases
- `scripts/dev.sh` (host) keeps the sum of the Dockerfile as a label of the dev image and builds it only when the sum differs. `docker build --cgroup-parent` must not be used to limit the build: it is a part of the cache key of BuildKit, and `docker compose up` then builds everything again. Limits are set on the container.
- Every clone uses the same compose project (`devcontainer`): a check started in another clone makes the dev container again with that folder; the volumes stay.
- `node_modules` of `ui/` is a volume and outlives the clone: `scripts/npm.sh` compares the lock file it was installed from.
- `sshd-silent`: a listening socket with a full queue, so the kernel drops every SYN. An address nobody has is no substitute: some networks answer “unreachable” at once.
- `/proc/<pid>/cmdline` of a fresh process is that of its parent, or empty, until `exec` is done: `ssh_cmdline` of the test harness waits for it.
- `scripts/ci/release-lib.sh` holds the conditions of a release for both `release.sh` and `release.yml`.

## 1.12.0: what was added to the task manager of the computer

- Finding by window: no hook is set. The page asks when the button goes down; the core waits (30 s at most) for the
  button to come up and takes the window under the cursor; for a Store app, the child window of another process.
- Publisher: "CompanyName" of the version information of the program in the command line. A shortcut (`.lnk`) of a
  Startup folder is not looked into: no publisher.
- Store startup tasks: declared in `AppxManifest.xml` of an installed package; on or off is `State` under
  `AppModel\SystemAppData\<family>\<task>` (2 on, 1 off, 3 and 4 a policy's: not changeable). A task Windows has not
  noted there yet is not listed.
- Desktop autostart (XDG): only `~/.config/autostart` is written; an entry of `/etc/xdg` is switched off by a copy there
  with `Hidden=true`. `OnlyShowIn` is not looked at.
- The crosshair, the publisher, Store apps, desktop autostart and "Disconnect session" of the lists above are done.
