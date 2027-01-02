# d256 Shell

**A portable SSH client for Windows and Linux, and an app for Android** — terminal · SFTP file browser · editor · task manager

![Windows](https://img.shields.io/badge/Windows-0078D6?logo=windows&logoColor=white)
![Linux](https://img.shields.io/badge/Linux-FCC624?logo=linux&logoColor=black)
![Tauri](https://img.shields.io/badge/Tauri-24C8DB?logo=tauri&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-000000?logo=rust&logoColor=white)
![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0--only-blue.svg)

d256 Shell puts everything you need to work with servers into a single window styled like Windows Terminal, with a MobaXterm-like panel layout: the server's file tree on the left, the terminal on the right, and live load statistics at the bottom. No installation required: all data is stored next to the program in the `data` folder and protected by a master password.

![Terminal with its live duplicate side by side](docs/screenshots/terminal-split.png)

## Features

### Terminal

- **Tabs:** drag them to reorder, in the strip or in the list on the left, or use Ctrl+Shift+PageUp / PageDown.
- The real system `ssh` running in a pseudo-console (ConPTY / PTY), rendered with xterm.js and WebGL; a **built-in client** can be used instead (when there is no system `ssh`, or by choice for a folder or a server). Files and the monitor have the same choice.
- **Jump hosts** (`-J a,b` / `ProxyJump`) for the terminal, the files and the monitor; the saved password of a server is never given to a jump host.
- The password is supplied automatically via `SSH_ASKPASS` — no typing, and it never appears on the command line. A wrong password is tried exactly once.
- 2FA and any other server prompts are shown in a dialog.
- Paste with a warning for multi-line text, search in output, clickable links, font zoom, tabs, color schemes.
- **Terminal duplication** (`Ctrl+Shift+D`): a second live shell opens on the right and replays the current directory, virtual environment (venv/conda), `su` login and the running program (`btop`, `tail -f …`). Commands are shown and confirmed before being sent.

### Key and password authentication

- Passwords are stored in an encrypted vault (Argon2id + XChaCha20-Poly1305).
- Private key login (ed25519, RSA, ECDSA; OpenSSH and PEM formats) with an optional passphrase.

<p align="center"><img src="docs/screenshots/key-login.png" alt="Server form with key-based login" width="420"></p>

### File browser (SFTP)

- Virtualized list (10,000+ files), a `..` entry, breadcrumbs, sorting, hidden files.
- Create, rename, copy, cut, paste, delete (with object count), permissions (including recursive).
- **Properties** and folder sizes: `Space` or the properties window counts a folder in the background — the exact number of bytes, and the number of files and folders inside where the folder was walked.
- Upload and download files and folders through a transfer queue: progress, speed, cancel, retry, conflict prompts.
- Safe writes: temporary file → size check → replace. If the connection drops, the original stays untouched.
- Drag and drop: from Explorer into the panel, within the panel (move), and from the panel out.

![File browser](docs/screenshots/explorer.png)

### Built-in editor

- CodeMirror 6: syntax highlighting, find and replace, go to line. `Ctrl+S` saves straight to the server.
- Preserves BOM, line endings (LF/CRLF) and a missing trailing newline byte for byte.
- Any encoding (Windows-1251, KOI8-R, UTF-16, Shift_JIS, GBK …): auto-detection, manual selection, saving in the chosen encoding (conversion). Characters that don't exist in the target encoding are never lost — the save is refused instead.
- If the file changed on the server, a diff is shown and you choose what to do.

![Save conflict dialog](docs/screenshots/conflict.png)

### Local terminals, scripts and notes

One window for everything command-line. The left column switches between **Sessions** (SSH), **Terminals**, **Scripts** and **Notes**.

- **Terminals:** local shells open in tabs next to the SSH sessions. Windows PowerShell, PowerShell 7, Command Prompt, WSL distributions and Git Bash are found automatically on Windows; bash, zsh, fish and the others from `/etc/shells` on Linux. Add your own profiles (program, arguments, start folder); one shell can open at start. A local tab also shows the file explorer of this computer on its left (create, rename, copy, delete, open a text file in the built-in editor).
- **Scripts:** `.bat`, `.cmd`, `.ps1` and `.sh` files, edited in the built-in editor. Write a script there (it is stored encrypted in the vault, and you can choose the encoding, like for any text file) or drop a file onto the section: then only a **link** is stored and the file is never copied or changed by the list. A moved file is shown grey (“file not found”) and can be re-linked. **Run** opens a terminal tab with the right shell; nothing runs without a click.
- **Notes:** any number of notes with any titles, saved automatically in the encrypted vault together with the passwords.
- **Icons:** every session, shell, script and note can have its own icon (a built-in glyph or your own image). Tabs can also be shown on the left (Settings → Tabs).

![Scripts](docs/screenshots/scripts.png)

![Notes](docs/screenshots/notes.png)

### A private key inside the vault

In the server form the private key can be pasted or loaded from a file: its text is stored encrypted in the vault, the file is not needed any more. A terminal gets a private copy in the staging folder of the program, removed when the terminal closes.

### Themes, remembered tabs, archives

**15 program themes** and **29 terminal colour schemes** (Settings → Appearance) with a live preview, a follow-the-system mode and a mode that takes the program colours from the terminal scheme. **Settings per folder and server:** the colour scheme (for example a red one for a “Production” folder), font, history, cursor, transfer options and monitor interval can be set for a folder or one server, each value shows where it is inherited from; search in Settings, reset by setting or section, export and import with a preview. **Remember the tabs** like a browser: SSH sessions, SFTP managers (with the open files), notes and scripts come back at the next start; a server connects when you open its tab. A **folder or many files** from the SFTP manager can be sent as one `tar.gz` and unpacked by a command typed into your own terminal (you see and confirm it).

### SFTP manager

A tab with **two panes**: this computer (tree of the drives and folders) and the server (tree and list with the owner of every file). **F5** copies to the other pane, **F6** moves, **F7** new folder, **F8** delete, **F2** rename, **F3 / F4** the built-in editor, **F9** the terminal, **Tab** switches the pane; the status log, the folder trees and the function key bar can be hidden. Compare the two folders, filter by name, watch the transfer queue (queued / failed / successful). Deleting on your own computer goes to the recycle bin.

### Load of this computer

Local terminals get the same bar as SSH sessions, for your own computer: processor, memory, disks, network and the **video card** (3D and CUDA load, video memory, temperature, power; from the Windows performance counters and, if present, `nvidia-smi`), plus the processor temperature and the busiest processes (for example the `python` of ComfyUI). A column to the right of any terminal, local or SSH, shows the same data next to your work; a click on the bar opens “Performance” in the “Task Manager” tab. The column has a target selector (this computer or any connected server, so you can work on a server and watch your own PC) and ticks for the indicators (for example RAM + CUDA + 3D only); both are remembered. All tabs of one computer or server share one monitor.

![Monitor bar of this computer](docs/screenshots/local-monitor-bar.png)

![Monitor column](docs/screenshots/monitor-column.png)

### Task manager

The “Task Manager” tab of a session, “Simple | Advanced”: this computer (local session) or the server (SSH session). It opens on **Performance**, the graphs; the view and the tab are remembered for each server. The **simple** view groups them into Applications, Background and System; the **advanced** one (Ctrl+E) has a tree or a table, column sets and graphs. Search, colours by load, and from the menu of a process: end, end the tree, suspend, priority, processor cores, and on Linux signals and `nice`, each with a confirmation and a check that the number still belongs to the same process. No `sudo`; on Windows what needs more rights goes through the UAC prompt, one action at a time.

In the advanced view a panel under the list, and a window of its own on a double click, show everything of one process: general facts, graphs, threads, modules, open files, connections, memory, environment variables (secrets hidden until asked for) and permissions. The **Network** and **Disk** tabs show who listens or is connected and who reads and writes, and two buttons answer “Who uses a port” and “Who holds a file”.

![Task manager, simple view](docs/screenshots/tasks-simple.png)

![Advanced view with the panel of one process](docs/screenshots/tasks-panel.png)

**Services** (Windows, systemd, `/etc/init.d` scripts and procd on OpenWrt) can be started, stopped and restarted, on Windows also switched between automatic, manual and disabled. **Startup** entries are switched off and on again, never removed, on Windows the same way Task Manager does it. **Users** shows what each takes, and **Fewer details** leaves only the applications. Every change asks first; for what the login, the network or the firewall depends on, a box has to be ticked as well. On a Linux server changes need root.

![Services of a server](docs/screenshots/tasks-services.png)

### Who uses it

Right-click a file or folder in the file panel or the SFTP manager, or press the button on the message of a delete or rename that failed: the processes that hold it (for a folder, anything inside), their users and how (open, working folder, running from there, loaded). Show a process in the task manager, close its program, end it by force, and try again. What d256 Shell itself holds is named with its tab. On a Linux server the reason of a refusal is told too: rights, `chattr +i`, a mount point, a read-only file system. Without root or administrator rights the list can be incomplete, and the window says so.

![Who uses a folder](docs/screenshots/who-uses.png)

### Languages

English, Русский, Español, Deutsch, Français, Português (Brasil), 简体中文 and 日本語. The default follows the system language; change it in Settings → Language.

### Server load

A status bar under the terminal (CPU, RAM, swap, load average, network, uptime and sparklines) plus “Performance” in the task manager, with charts, per-core and per-disk load. Data is read from `/proc` and `/sys` over SFTP, without commands on the server, with one exception: the figures of an **NVIDIA video card** come from one `nvidia-smi` per connection, which runs only while they are on screen (“Performance”, or a column or bar you added the card to; in the bar it is off by default). AMD and Intel cards are read from `/sys`. What the disks have read and written since the connection is counted too (for this computer: since the program started), with the average speed and a “Reset to zero”; partitions, LVM and RAID are not counted twice. The graphs show the last minute. A missed reading leaves the last figures on screen, dimmed; when the server stays silent or the connection breaks, the program says so instead of showing old figures.

A **Networks** page lists every network of the machine with its state, addresses and speed; virtual and Docker networks are kept off the side list by default, and you can group, hide and rename them. The total speed counts each byte once. The same page works for this computer.

![Performance of a server](docs/screenshots/monitor.png)

## Android

The same program on a phone or a tablet (Android 7 or newer with Android System WebView 110 or newer; arm64 and x86_64): the same core and interface, arranged for touch. Only the built-in SSH client; no local terminal. Terminal with a row of keys a phone keyboard lacks, files through the system chooser and “Share”, editor, the task manager of a server, jump hosts and keys, export and import of servers with the computer, fingerprint unlock (off by default), and “This phone”: what Android tells about the phone itself and, with “Usage access” turned on, about the apps. Sessions stay connected in the background behind a notification.

The app is not in the releases yet: CI offers a **test build** (artifact `d256Shell-android` of the `build` run): “d256 Shell Test”, package `com.dest1256.d256shell.test`, signed with a test key that is public in this repository — a newer test build installs over an older one, and so could anyone else’s build signed with that key: install only builds you took from here, and keep nothing in it you cannot lose. To build it yourself: `bash scripts/android.sh bash scripts/build-android.sh`.

## Security

| | |
|---|---|
| **Host keys** | Always verified. A changed key means refusal; replacing it requires an explicit double confirmation. |
| **Passwords** | Never written to logs, `ssh` arguments or environment variables (only a one-time askpass token is passed). |
| **Server** | No `sudo`. Files and the monitor work over SFTP, the terminal is your own shell. The program runs commands of its own for the task manager (processes, services, ending a process), SMART of disks, “Who uses it”, folder sizes and NVIDIA video cards: [every one of them, with when it runs](docs/COMMANDS.md). “Allow running commands on servers” (general, or for one server) turns all of them off. |
| **Network** | SSH to your servers, plus one optional HTTPS request to `api.github.com` at start to see whether a newer release exists (Settings → Updates; nothing about you is sent, nothing is downloaded or installed by itself). No telemetry. |
| **Dependencies** | crates.io and npm only, pinned versions; `cargo audit`, `cargo deny` and `npm audit` report no issues. |
| **UI** | Fully bundled into the program — no CDNs or remote fonts, strict CSP. |

## Installation

Prebuilt packages are available on the [Releases](../../releases) page.

### Which file to choose

Take the processor of your computer first: **x64** (Intel and AMD, almost every PC) or **ARM64** (Snapdragon laptops, Raspberry Pi 4/5 with a 64-bit system, ARM servers). Windows says it in Settings → System → About (“System type”), Linux with `uname -m` (`x86_64` is x64, `aarch64` is ARM64).

| System | x64 | ARM64 |
|---|---|---|
| Windows 10 / 11 | `d256Shell.zip` | `d256Shell-arm64.zip` (Windows 11) |
| Ubuntu / Debian | `d256shell_1.12.0_amd64.deb` | `d256shell_1.12.0_arm64.deb` |
| Arch | `PKGBUILD` | `PKGBUILD-aarch64` |
| Any Linux, portable | `d256shell-1.12.0-linux-x86_64.tar.gz` | `d256shell-1.12.0-linux-aarch64.tar.gz` |

The update check offers the file that matches the copy you run.

### Windows 10 / 11

1. Extract `d256Shell.zip` (ARM64: `d256Shell-arm64.zip`) into any folder you have write access to.
2. Run `d256Shell.exe`. Requires WebView2 (included in Windows 11). The OpenSSH client of Windows (Settings → Optional features) is used for the terminal when installed; without it the built-in client is used.
3. Verify the SHA-256 against `SHA256SUMS-windows.txt` (ARM64: `SHA256SUMS-windows-arm64.txt`; Linux: `SHA256SUMS.txt`, ARM64 `SHA256SUMS-linux-arm64.txt`).

### Ubuntu / Debian

```bash
sudo apt install ./d256shell_1.12.0_amd64.deb   # ARM64: _arm64.deb
```

### Arch Linux

Put `PKGBUILD`, `d256shell-1.12.0-linux-x86_64.tar.gz`, `d256shell.desktop` and `LICENSE` in one folder, then run (ARM64: `PKGBUILD-aarch64` with the `aarch64` archive, `makepkg -p PKGBUILD-aarch64 -si`):

```bash
makepkg -si
```

### Portable (any Linux)

```bash
tar xzf d256shell-1.12.0-linux-x86_64.tar.gz && ./d256shell/d256shell   # ARM64: -linux-aarch64
```

Requires WebKitGTK 4.1, GTK 3 and OpenSSH. The binary is built on Ubuntu 22.04 (glibc ≥ 2.34) and tested by installing on clean Ubuntu 22.04, 24.04 and Arch.

### Where data is stored

If there is a `data` folder next to the program, it is used (portable mode — the whole profile can be moved by copying it). For the Linux package, data lives in `~/.local/share/d256shell`. A different folder can be set with `D256SHELL_DATA_DIR`.

## Building from source

Everything is built and tested in Docker — nothing needs to be installed on the host.

```bash
bash scripts/check-all.sh                            # starts the containers; lint, tests, e2e, dependency audit
bash scripts/check-fast.sh                           # the quick part of it
bash scripts/dev.sh bash scripts/make-dist.sh        # Windows: d256Shell.exe and zip
cd .devcontainer
docker compose --profile linux run --rm linux bash scripts/build-linux.sh   # Linux: tar.gz, deb, PKGBUILD
```

**Layout:** `crates/core` (all the logic), `crates/devbridge` (HTTP bridge for e2e), `src-tauri` (window and commands), `ui` (TypeScript + Vite), `e2e` (Playwright), `test-server` (test sshd image), `packaging` (Linux), `scripts`.

The first start builds the dev image (15–20 minutes), later ones reuse it. The number of parallel jobs follows the memory of the machine; to set it: `D256_CPUS=3 D256_MEMORY=6g D256_JOBS=3 E2E_WORKERS=2` before the command, or as lines of `.devcontainer/.env`.

Tests only ever run against the project's own test servers in containers, never against real ones. Details and design decisions: [NOTES.md](NOTES.md); dependencies: [DEPENDENCIES.md](DEPENDENCIES.md).

## Versioning and releases

Versions follow `MAJOR.MINOR.PATCH` ([Semantic Versioning](https://semver.org)): patch — bug fixes, minor — new features without breaking compatibility, major — breaking changes. History is in [CHANGELOG.md](CHANGELOG.md). A release is made by pushing a `v<version>` tag: GitHub Actions builds the Windows and Linux packages and attaches them to the Releases page.

## Known limitations

- **Windows, a terminal through the system OpenSSH:** `ssh.exe` occasionally hangs: nothing appears. It is seen mostly through a jump host, where both logins are accepted first and where it happens without the program’s password helper too; it has been seen, rarely, without a jump host as well. The cause is not found. Close the tab and open it again, or choose the built-in client for the folder or the server. Through a jump host “Automatic” already does: with nothing but `-J` in the additional arguments of the server (and no global ones) the terminal is the built-in client.
- PuTTY key files (`.ppk`) are not supported — export them to OpenSSH format.
- The task manager on a server that runs no commands only shows processes. It has no per-process network traffic.
- The monitor and terminal duplication require a Linux server with SFTP; on OpenWrt the `openssh-sftp-server` package is needed.
- Copying between different servers is not available yet; no SSH agent or hardware key support.
- Notes are stored in `vault.bin`: older versions (before 1.1) ignore them and would drop them when they save the vault, so use 1.1 or newer everywhere the same `data` folder is used.
- The size of a folder is counted with `du` on the server only by the built-in client. With the system OpenSSH the folder is walked over SFTP: slower, and the figure is the sum of the file sizes, not the space on the disk.
- “This computer” on Windows: a video adapter whose name cannot be obtained is shown as “GPU 1”.
- Executables are not code-signed, so Windows SmartScreen may show a warning.

## License

Copyright © 2026 dest1256.

Released under the [GNU General Public License version 3](LICENSE) (`GPL-3.0-only`) with the additional terms under section 7 in [NOTICE](NOTICE): keep the attribution of the original author, mark modified versions as changed, and the name and icon of d256 Shell are not licensed. It comes without any warranty. See also [CONTRIBUTING](CONTRIBUTING.md).

Versions up to and including 1.10.2 are available under the [MIT License](LICENSES/MIT-old.txt); 1.10.3 and later are GPL-3.0.

Third-party libraries are distributed under their own licenses, all compatible with GPL-3.0; the full list is in the app under **Settings → About → Library licenses** and in `THIRD-PARTY.txt` of every build.

## Acknowledgements

Developed by dest1256 with the assistance of [Claude](https://claude.ai) by Anthropic.
